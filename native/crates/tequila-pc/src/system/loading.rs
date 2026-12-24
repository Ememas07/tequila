//! Hand the title's loading tick between its main and render threads. Adapted from Tequila classic's
//! crates/larp-hle/src/modules/waits.rs (GPL-3.0-or-later, including the high-resolution timer from
//! larp-more-better v0.7.0). Only the main image's loading polls, until the first world frame.
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use windows_sys::Win32::Foundation::{GetLastError, HANDLE, SetLastError, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::*;

use super::{imports, program};

const MAIN: usize = 0;
const RENDER: usize = 1;
const STREAM: usize = 2;

/// Return RVAs in the supported build. Both sides check their own condition again after waking.
fn poll(place: usize, ms: u32) -> Option<usize> {
    match (place, ms) {
        (0x23c_f729, 1) => Some(MAIN),
        (0x12_073e, 2) => Some(RENDER),
        (0x1e1_011f | 0x1e1_018f | 0x1e1_01d7 | 0x1e1_0287 | 0x1c8_2ba3 | 0x1c8_2c00, 1) => Some(STREAM),
        _ => None,
    }
}

fn micros(raw: Option<&str>) -> u32 {
    match raw.and_then(|v| v.trim().parse().ok()) {
        None => 800,
        Some(0) => 1000,
        Some(us) => us.min(1000),
    }
}

struct Loading {
    us: u32,
    events: Option<[OwnedHandle; 2]>,
}

static LOADING: OnceLock<Loading> = OnceLock::new();

fn owned(handle: HANDLE) -> Option<OwnedHandle> {
    // SAFETY: only called for handles just created here.
    (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn pair() -> Option<[OwnedHandle; 2]> {
    // SAFETY: unnamed auto-reset events with default security.
    let event = || owned(unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) });
    Some([event()?, event()?])
}

thread_local! {
    // SAFETY: unnamed thread-owned timer with SYNCHRONIZE and TIMER_MODIFY_STATE.
    static TIMER: Option<OwnedHandle> = owned(unsafe {
        CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, 0x0010_0002)
    });
}

impl Loading {
    /// Some(true) on a hand-over, Some(false) on the deadline, None to use Windows' ordinary Sleep.
    fn wait(&self, side: usize) -> Option<bool> {
        let us = if side == RENDER { 2000 } else { self.us };
        TIMER.try_with(|timer| {
            let timer = timer.as_ref()?.as_raw_handle();
            let mut handles = [timer, std::ptr::null_mut()];
            // SAFETY: all handles live through the wait. The thread owns its timer and resets it on every use.
            unsafe {
                if SetWaitableTimer(timer, &(-10 * i64::from(us)), 0, None, std::ptr::null(), 0) == 0 {
                    return None;
                }
                let mut count = 1;
                if side != STREAM && let Some(events) = &self.events {
                    SetEvent(events[1 - side].as_raw_handle());
                    handles = [events[side].as_raw_handle(), timer];
                    count = 2;
                }
                let status = WaitForMultipleObjects(count, handles.as_ptr(), 0, INFINITE);
                if count == 2 && status == WAIT_OBJECT_0 {
                    CancelWaitableTimer(timer);
                    Some(true)
                } else {
                    (status == WAIT_OBJECT_0 + count - 1).then_some(false)
                }
            }
        }).ok().flatten()
    }
}

/// The return address is still on the caller's stack.
#[unsafe(naked)]
extern "system" fn sleep(_ms: u32) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym from)
}

extern "system" fn from(ms: u32, caller: usize) {
    if !crate::render::frames::world_drawn()
        && let Some(side) = poll(caller.wrapping_sub(super::base()), ms)
        && let Some(loading) = LOADING.get()
    {
        // SAFETY: only the calling thread's error and id.
        let saved = unsafe { GetLastError() };
        let began = Instant::now();
        let answer = loading.wait(side);
        if answer.is_none() {
            // SAFETY: the original request, including on PCs without a high-resolution timer.
            unsafe { Sleep(ms) };
        }
        let stat = &STATS[side];
        stat.time.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        stat.calls.fetch_add(1, Relaxed);
        if answer == Some(true) {
            stat.woken.fetch_add(1, Relaxed);
        }
        // SAFETY: as above.
        unsafe {
            stat.thread.store(GetCurrentThreadId(), Relaxed);
            SetLastError(saved);
        }
        return;
    }
    // SAFETY: unchanged Windows call.
    unsafe { Sleep(ms) };
}

struct Stats {
    thread: AtomicU32,
    calls: AtomicU64,
    woken: AtomicU64,
    time: AtomicU64,
}

static STATS: [Stats; 3] = [const {
    Stats { thread: AtomicU32::new(0), calls: AtomicU64::new(0), woken: AtomicU64::new(0), time: AtomicU64::new(0) }
}; 3];

pub(crate) fn report() {
    for (what, s) in ["main awaiting render", "render awaiting main", "main awaiting streaming"].into_iter().zip(&STATS) {
        tracing::info!(thread = s.thread.load(Relaxed), calls = s.calls.load(Relaxed), woken = s.woken.load(Relaxed),
            ms = s.time.load(Relaxed) / 1000, "loading polls before first world frame: {what}");
    }
}

/// # Safety
/// The supported title image is mapped at `base` and none of its code has run.
pub(super) unsafe fn install(base: usize, info: &larp_pe::ImageInfo) {
    if std::env::var("LARP_SHORT_SLEEP_HIRES").is_ok_and(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")) {
        return;
    }
    for module in &info.imports {
        let dll = module.dll.to_ascii_lowercase();
        if !dll.starts_with("api-ms-win-core-synch-") && !matches!(dll.as_str(), "kernel32.dll" | "kernelbase.dll") {
            continue;
        }
        for entry in &module.entries {
            if entry.symbol.to_string() != "Sleep" {
                continue;
            }
            let slot = entry.iat_slot_rva;
            // SAFETY: check the exact Windows address in the title's IAT before changing it. Leave an existing hook intact.
            let there = unsafe { crate::title::get::<usize>(base + slot as usize) };
            if program::of_windows(&dll, &entry.symbol) != Some(there) {
                continue;
            }
            let us = micros(std::env::var("LARP_LOAD_POLL_US").ok().as_deref());
            let events = if std::env::var("LARP_LOAD_HAND_OVER").is_ok_and(|v| v.trim() == "0") { None } else { pair() };
            let hand_over = events.is_some();
            let _ = LOADING.set(Loading { us, events });
            // SAFETY: verified Sleep slot, same ABI. The movie library and other modules retain their own imports.
            match unsafe { imports::fill(base, &[(slot, sleep as *const () as usize)]) } {
                Ok(()) => tracing::info!(us, hand_over, "loading polls: title Sleep"),
                Err(why) => tracing::warn!(why, "loading polls: Windows Sleep unchanged"),
            }
            return;
        }
    }
    tracing::info!("loading polls: no unmodified Sleep slot");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_loading_calls_with_their_own_delays() {
        for (place, ms, side) in [(0x23c_f729, 1, MAIN), (0x12_073e, 2, RENDER), (0x1e1_0287, 1, STREAM)] {
            assert_eq!(poll(place, ms), Some(side));
            assert_eq!(poll(place + 1, ms), None);
            assert_eq!(poll(place, 3 - ms), None);
            assert_eq!(poll(place, 0), None);
        }
        assert_eq!(poll(0x1e9_51bb, 2), None);
        assert_eq!([None, Some("0"), Some(" 400 "), Some("1200")].map(micros), [800, 1000, 400, 1000]);
    }

    #[test]
    fn another_sleep_hook_is_left_alone() {
        use larp_pe::{ImageInfo, ImportEntry, ImportModule, ImportSymbol};

        let dll = "api-ms-win-core-synch-l1-2-0.dll";
        let symbol = ImportSymbol::Name { name: "Sleep".into(), hint: 0 };
        let original = program::of_windows(dll, &symbol).unwrap();
        let entries = vec![ImportEntry { symbol, iat_slot_rva: 0 }];
        let info = ImageInfo { size_of_image: 8, imports: vec![ImportModule { dll: dll.into(), entries }], ..ImageInfo::default() };
        let mut slot = original + 1;
        // SAFETY: the test's one slot, deliberately changed before installation.
        unsafe { install(&raw mut slot as usize, &info) };
        assert_eq!(slot, original + 1);
        if std::env::var_os("LARP_SHORT_SLEEP_HIRES").is_none() {
            slot = original;
            // SAFETY: the same slot with the Windows address this time.
            unsafe { install(&raw mut slot as usize, &info) };
            assert_eq!(slot, sleep as *const () as usize);
        }
    }

    #[test]
    fn a_post_wakes_the_other_side_only_once() {
        let loading = Loading { us: 800, events: Some(pair().unwrap()) };
        if loading.wait(MAIN).is_none() {
            return;
        }
        assert_eq!(loading.wait(STREAM), Some(false));
        assert_eq!(loading.wait(RENDER), Some(true));
        assert_eq!(loading.wait(MAIN), Some(true));
        assert_eq!(loading.wait(MAIN), Some(false));
    }
}
