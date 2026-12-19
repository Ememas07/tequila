//! The title's `Sleep`, passed to the host with the call's place in the
//! title noted for the frame's waits (`larp_gpu::framewaits`): its
//! polls sleep where its render thread ends a frame and where one of its
//! pools has run out, and only the place tells those apart.
//!
//! LARP_WAIT_SPIN_US opts into short non-alertable single-object polling.
//! LARP_AUDIO_PACER_HIRES=0 restores native Sleep at the two audio sites.
//! LARP_SHORT_SLEEP_HIRES=1 opts into high-resolution waitable timers for Sleep(1..=2).
//! LARP_CS_SPIN_FLOOR enables bounded probes for low-spin title locks.
// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later
#![allow(non_snake_case)]

use std::hint::spin_loop;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    WaitForSingleObject as host_wait_for_single_object,
    WaitForSingleObjectEx as host_wait_for_single_object_ex,
};

use super::apu::workers;
use crate::{HleModule, hle_export, runtime};

/// `Sleep(ms)`: the return address is the place, and it is on the stack
/// only here, before any frame of ours.
#[unsafe(naked)]
extern "system" fn Sleep(_ms: u32) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym sleep_from::<false>)
}

// Choose the entry point when registering imports. Regular Sleep calls
// skip producer timing. Only the two short pacer calls look up a timer.
#[unsafe(naked)]
extern "system" fn timed_Sleep(_ms: u32) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym sleep_from::<true>)
}

/// `Sleep(ms)` called from `caller`.
extern "system" fn sleep_from<const TIMED: bool>(ms: u32, caller: usize) {
    // An offset past the image's end is a caller above the title, and
    // reads as one.
    let place = runtime::main_image()
        .and_then(|base| caller.checked_sub(base))
        .unwrap_or(0);
    let sleep = || {
        let use_hires = (audio_pacer_wait(place, ms) && audio_pacer_hires_enabled())
            || (short_sleep_hires_enabled() && short_sleep_hires_wait(ms));
        if !use_hires || !sleep_audio_pacer(ms) {
            // SAFETY: unchanged host wait, including unsupported timer hosts.
            unsafe { windows_sys::Win32::System::Threading::Sleep(ms) };
        }
    };
    larp_gpu::framewaits::title_sleep(place, ms, || {
        if TIMED {
            workers::timed_sleep(place, ms, sleep);
        } else {
            sleep();
        }
    });
}

/// Only these two return addresses call the title's Sleep import thunk from
/// audio pacing code. Keep render polling, Sleep(0), and long waits native.
fn audio_pacer_wait(place: usize, ms: u32) -> bool {
    matches!(place, 0x1e9_51bb | 0x43a_e2ad) && (1..=10).contains(&ms)
}

fn audio_pacer_hires_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("LARP_AUDIO_PACER_HIRES")
            .ok()
            .is_none_or(|s| s.trim() != "0")
    })
}

fn parse_short_sleep_hires(raw: Option<&str>) -> bool {
    raw.is_some_and(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes"))
}

fn short_sleep_hires_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        let on = parse_short_sleep_hires(std::env::var("LARP_SHORT_SLEEP_HIRES").ok().as_deref());
        if on {
            tracing::info!("opt-in high-resolution waitable timer enabled for Sleep(1..=2)");
        }
        on
    })
}

/// Optional high-resolution timer scope: only `Sleep(1)` and `Sleep(2)`.
/// Never alters `Sleep(0)` or longer frame-pacing/idle sleeps.
fn short_sleep_hires_wait(ms: u32) -> bool {
    (1..=2).contains(&ms)
}

// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (PR #219).
// Coordinator: GPU residency.rs owns PAGING_EVENT and needs the same TLS OwnedHandle lifetime.
// The TLS owner closes its timer on thread exit, including early wait failures.
struct PacerTimer(OwnedHandle);

impl PacerTimer {
    fn open() -> Option<Self> {
        use windows_sys::Win32::System::Threading::{
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW,
        };
        if !audio_pacer_hires_enabled() && !short_sleep_hires_enabled() {
            return None;
        }
        // SYNCHRONIZE | TIMER_MODIFY_STATE. The unnamed timer auto-resets.
        // SAFETY: default security attributes and no name.
        let timer = unsafe {
            CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                0x0010_0002,
            )
        };
        // Construct the owner only on success. Eager then_some would drop
        // a null handle when the host lacks high-resolution timers.
        // SAFETY: a successful CreateWaitableTimerExW transfers one handle.
        (!timer.is_null()).then(|| Self(unsafe { OwnedHandle::from_raw_handle(timer) }))
    }

    fn wait(&self, ms: u32) -> bool {
        use windows_sys::Win32::System::Threading::{INFINITE, SetWaitableTimer};
        let due = -i64::from(ms) * 10_000;
        let timer = self.0.as_raw_handle();
        // SAFETY: the calling thread owns this handle. Negative due times
        // are relative, in 100 ns units. The wait never polls or spins.
        unsafe {
            SetWaitableTimer(timer, &due, 0, None, std::ptr::null(), 0) != 0
                && host_wait_for_single_object(timer, INFINITE) == 0
        }
    }
}

thread_local! {
    static PACER_TIMER: Option<PacerTimer> = PacerTimer::open();
}

fn sleep_audio_pacer(ms: u32) -> bool {
    // Timer creation and arming may change the thread's Win32 error.
    let saved = unsafe { windows_sys::Win32::Foundation::GetLastError() };
    let waited = PACER_TIMER
        .try_with(|timer| timer.as_ref().is_some_and(|timer| timer.wait(ms)))
        .unwrap_or(false);
    unsafe { windows_sys::Win32::Foundation::SetLastError(saved) };
    waited
}

#[cfg(test)]
#[test]
fn only_short_audio_pacer_calls_use_the_precise_wait() {
    for place in [0x1e9_51bb, 0x43a_e2ad] {
        assert!(audio_pacer_wait(place, 1));
        assert!(audio_pacer_wait(place, 10));
        assert!(!audio_pacer_wait(place, 0));
        assert!(!audio_pacer_wait(place, 11));
        assert!(!audio_pacer_wait(place, u32::MAX));
        assert!(!audio_pacer_wait(place + 1, 1));
    }
    assert!(!audio_pacer_wait(0x43c_4140, 4));
}

// Coordinator: add LARP_PATCH_INSERTQ, LARP_AUDIO_PACER_HIRES, LARP_WAIT_SPIN_US and LARP_CS_SPIN_FLOOR to manifest.rs RUNTIME_ONLY.
// Keep this host override out of the HLE export table so a denied DLL stays denied.
pub mod spin_floor {
    //! Optional spin before a title critical section's normal blocking enter.
    //! The process keeps the title's requested initialization count and flags.

    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
    use windows_sys::Win32::System::Threading::{
        CRITICAL_SECTION, EnterCriticalSection, GetCurrentProcess, GetProcessAffinityMask,
        TryEnterCriticalSection,
    };

    // The eight busy SysDependency workers, title-main, and one render or
    // housekeeping thread. Reserve eight recorders during overlap.
    const UPDATE_RESERVE: u32 = 10;
    const MAX_FLOOR: u32 = 16_384;
    static FLOOR: AtomicU32 = AtomicU32::new(0);
    static AVAILABLE: AtomicU32 = AtomicU32::new(0);
    const RECORDERS: u32 = 8;
    static TRACKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    pub(super) fn configure() {
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(configure_once);
    }

    fn configure_once() {
        let Some(raw) = std::env::var_os("LARP_CS_SPIN_FLOOR") else {
            return;
        };
        let Some(floor) = raw
            .to_str()
            .and_then(|value| value.trim().parse::<u32>().ok())
            .filter(|&value| value <= MAX_FLOOR)
        else {
            tracing::warn!(value = %raw.to_string_lossy(), "LARP_CS_SPIN_FLOOR requires an integer from 0 through {MAX_FLOOR}");
            return;
        };
        if floor == 0 {
            return;
        }
        let (mut mask, mut system) = (0, 0);
        // SAFETY: both outputs are writable masks for this process.
        if unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut mask, &mut system) } == 0 {
            return;
        }
        // Tequila already accounts for the fast-core / L3-domain restriction.
        let logical = mask
            .count_ones()
            .min(crate::modules::placement::effective_title_threads() as u32);
        AVAILABLE.store(logical, Relaxed);
        let floor = larp_core::thread_policy::pause_calibrated_spins(floor);
        FLOOR.store(floor, Relaxed);
        larp_core::phase::enable_run_phases_tracking();
        tracing::info!(
            floor,
            logical_processors = logical,
            "title critical-section spin floor configured"
        );
    }

    fn allowed(
        floor: u32,
        original: u32,
        available: u32,
        recorders: u32,
        render_active: bool,
    ) -> u32 {
        if original <= 1
            && available > UPDATE_RESERVE.saturating_add(if render_active { recorders } else { 0 })
        {
            floor
        } else {
            0
        }
    }

    /// Extra probes for a guest lock with an original spin setting of zero or one.
    fn budget(original: u32) -> u32 {
        let floor = FLOOR.load(Relaxed);
        if floor == 0 || original > 1 {
            return 0;
        }
        // Tequila's run_phases detour is build-dependent. Reserve all eight
        // recorders until we actually observe that detour on this title.
        let rendering = larp_core::phase::in_run_phases();
        let tracked = TRACKING.load(Relaxed);
        if rendering && !tracked {
            TRACKING.store(true, Relaxed);
        }
        allowed(
            floor,
            original,
            AVAILABLE.load(Relaxed),
            RECORDERS,
            !tracked || rendering,
        )
    }

    // Coordinator: in HleResolver::resolve's successful host arm use modules::waits::spin_floor::enter_override(dll, symbol).unwrap_or(address).
    /// Apply only after HostPolicy permits the underlying import, preserving host provenance.
    pub fn enter_override(dll: &str, symbol: &larp_pe::ImportSymbol) -> Option<usize> {
        if FLOOR.load(Relaxed) == 0 {
            return None;
        }
        let larp_pe::ImportSymbol::Name { name, .. } = symbol else {
            return None;
        };
        if name != "EnterCriticalSection" {
            return None;
        }
        let dll = dll.to_ascii_lowercase();
        (matches!(dll.as_str(), "kernel32.dll" | "kernelbase.dll")
            || dll.starts_with("api-ms-win-core-synch-"))
        .then_some(enter as *const () as usize)
    }

    unsafe extern "system" fn enter(lock: *mut CRITICAL_SECTION) {
        // Windows publishes SpinCount in the CRITICAL_SECTION layout. Only use
        // raw zero and one, leaving platform-specific flags and dynamic counts
        // to Windows. TryEnterCriticalSection preserves recursive acquisition.
        // SAFETY: the caller passes an initialized, naturally aligned critical section.
        let original = unsafe {
            std::sync::atomic::AtomicUsize::from_ptr(&raw mut (*lock).SpinCount).load(Relaxed)
        };
        let probes = budget(u32::try_from(original).unwrap_or(u32::MAX));
        if probes != 0 {
            let last_error = unsafe { GetLastError() };
            // One initial try catches uncontended and recursive entry. Only
            // poll the Windows owner field after contention, leaving the owner
            // free to write its cache line and release the section.
            let owner =
                unsafe { std::sync::atomic::AtomicPtr::from_ptr(&raw mut (*lock).OwningThread) };
            if unsafe { TryEnterCriticalSection(lock) } != 0 {
                unsafe { SetLastError(last_error) };
                return;
            }
            for _ in 0..probes {
                if owner.load(Relaxed).is_null() && unsafe { TryEnterCriticalSection(lock) } != 0 {
                    unsafe { SetLastError(last_error) };
                    return;
                }
                std::hint::spin_loop();
            }
            unsafe { SetLastError(last_error) };
        }
        unsafe { EnterCriticalSection(lock) };
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn enter_override_respects_host_policy_and_guest_recursion() {
            configure();
            use crate::{HleResolver, HostPolicy, ImportResolver, Provenance, Resolution};
            use larp_pe::ImportSymbol;
            use windows_sys::Win32::System::Threading::{
                DeleteCriticalSection, InitializeCriticalSectionAndSpinCount, LeaveCriticalSection,
            };

            let symbol = ImportSymbol::Name {
                hint: 0,
                name: "EnterCriticalSection".into(),
            };
            let denied = HleResolver::new(HostPolicy::none());
            assert!(matches!(
                denied.resolve("kernel32.dll", &symbol),
                Resolution::Missing
            ));
            let resolver = HleResolver::default();
            let Resolution::Found {
                address,
                provenance: Provenance::Host,
            } = resolver.resolve("KERNEL32.DLL", &symbol)
            else {
                panic!("missing host critical section");
            };
            let enabled = FLOOR.load(Relaxed) != 0;
            let replacement = enter_override("KERNEL32.DLL", &symbol);
            assert_eq!(replacement.is_some(), enabled);
            assert_eq!(
                replacement.unwrap_or(address) == enter as *const () as usize,
                enabled
            );
            assert_eq!(
                enter_override("api-ms-win-core-synch-l1-2-0.dll", &symbol).is_some(),
                enabled
            );
            assert!(enter_override("other.dll", &symbol).is_none());
            assert!(enter_override("kernelbase.dll", &ImportSymbol::Ordinal(1)).is_none());

            // SAFETY: this thread initializes, recursively enters and balances
            // both acquisitions before destroying its private critical section.
            unsafe {
                let mut lock = CRITICAL_SECTION::default();
                assert_ne!(InitializeCriticalSectionAndSpinCount(&raw mut lock, 0), 0);
                let original = lock.SpinCount;
                enter(&raw mut lock);
                enter(&raw mut lock);
                assert_eq!(lock.RecursionCount, 2);
                assert_eq!(lock.SpinCount, original);
                LeaveCriticalSection(&raw mut lock);
                LeaveCriticalSection(&raw mut lock);
                DeleteCriticalSection(&raw mut lock);
            }
        }

        #[test]
        fn floor_respects_guest_setting_and_recorder_headroom() {
            assert_eq!(allowed(1500, 0, 16, 8, false), 1500);
            assert_eq!(allowed(1500, 1, 16, 5, true), 1500);
            assert_eq!(allowed(1500, 0, 16, 6, true), 0);
            assert_eq!(allowed(1500, 0, 10, 1, false), 0);
            assert_eq!(allowed(1500, 2, 24, 8, false), 0);
            assert_eq!(allowed(0, 0, 16, 1, true), 0);
        }
    }
}

/// Maximum spin window accepted from the environment. Longer windows
/// have already shown diminishing returns and can steal time from workers.
const MAX_WAIT_SPIN_US: u32 = 200;

/// Poll cadence while the title's wait is in its short spin window.
const WAIT_POLL_INTERVAL: Duration = Duration::from_micros(1);

/// Parse the opt-in spin window, keeping malformed values and unset values off.
fn parse_wait_spin_us(raw: Option<&str>) -> u32 {
    raw.and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(0)
        .min(MAX_WAIT_SPIN_US)
}

/// The spin window is fixed at module initialization, before title imports are resolved.
fn wait_spin_us() -> u32 {
    static SPIN_US: OnceLock<u32> = OnceLock::new();
    *SPIN_US.get_or_init(|| {
        let raw = std::env::var("LARP_WAIT_SPIN_US").ok();
        let requested = raw
            .as_deref()
            .and_then(|value| value.trim().parse::<u32>().ok());
        let spin_us = parse_wait_spin_us(raw.as_deref());

        if let Some(requested) = requested {
            if requested > MAX_WAIT_SPIN_US {
                tracing::warn!(
                    requested_us = requested,
                    max_us = MAX_WAIT_SPIN_US,
                    "LARP_WAIT_SPIN_US was clamped"
                );
            }
        } else if raw.is_some() {
            tracing::warn!("invalid LARP_WAIT_SPIN_US; wait polling remains disabled");
        }

        if spin_us != 0 {
            tracing::info!(
                spin_us,
                "opt-in title wait polling enabled (non-alertable single-object waits)"
            );
        }
        spin_us
    })
}

/// Poll a waitable object briefly before making the requested blocking wait.
///
/// A zero-timeout wait is not a peek: if the object is signaled, the call
/// performs the normal acquisition/auto-reset and that result belongs to
/// the caller. Only WAIT_TIMEOUT is safe to retry. If the object is signaled
/// after the last poll, it remains signaled for the final blocking wait.
///
/// A finite timeout can be extended by the spin window plus one in-flight poll;
/// INFINITE remains infinite because internal WAIT_TIMEOUT results are never returned.
#[inline]
fn wait_with_spin(timeout_ms: u32, spin_us: u32, mut wait: impl FnMut(u32) -> u32) -> u32 {
    if timeout_ms == 0 || spin_us == 0 {
        return wait(timeout_ms);
    }

    let mut now = Instant::now();
    let deadline = now + Duration::from_micros(u64::from(spin_us));
    let mut first_poll = true;
    loop {
        if !first_poll && now >= deadline {
            break;
        }
        first_poll = false;

        let result = wait(0);
        if result != WAIT_TIMEOUT {
            return result;
        }

        now = Instant::now();
        if now >= deadline {
            break;
        }

        let next_poll = now + WAIT_POLL_INTERVAL;
        while {
            now = Instant::now();
            now < next_poll && now < deadline
        } {
            spin_loop();
        }
    }

    wait(timeout_ms)
}

/// Alertable waits are passed straight through so APC delivery remains exactly
/// the host API's responsibility.
#[inline]
fn wait_ex_with_spin(
    timeout_ms: u32,
    spin_us: u32,
    alertable: i32,
    mut wait: impl FnMut(u32, i32) -> u32,
) -> u32 {
    if alertable != 0 {
        return wait(timeout_ms, alertable);
    }

    wait_with_spin(timeout_ms, spin_us, |timeout| wait(timeout, alertable))
}

/// The title's WaitForSingleObject, with the optional poll-before-block path.
extern "system" fn WaitForSingleObject(handle: HANDLE, timeout_ms: u32) -> u32 {
    wait_with_spin(timeout_ms, wait_spin_us(), |timeout| unsafe {
        host_wait_for_single_object(handle, timeout)
    })
}

/// The title's WaitForSingleObjectEx; alertable waits are never polled.
extern "system" fn WaitForSingleObjectEx(handle: HANDLE, timeout_ms: u32, alertable: i32) -> u32 {
    wait_ex_with_spin(
        timeout_ms,
        wait_spin_us(),
        alertable,
        |timeout, alertable| unsafe { host_wait_for_single_object_ex(handle, timeout, alertable) },
    )
}

pub(crate) fn module() -> HleModule {
    // Registry construction runs once before the first host import lookup.
    spin_floor::configure();
    let mut export = hle_export!(Sleep);
    if workers::timing_enabled() {
        export.address = timed_Sleep as *const () as usize;
    }
    let mut exports = vec![export];
    // Do not install wait hooks at all unless explicitly enabled. The default
    // path therefore adds no per-wait branch or atomic read.
    if wait_spin_us() != 0 {
        exports.push(hle_export!(WaitForSingleObject));
        exports.push(hle_export!(WaitForSingleObjectEx));
    }

    HleModule {
        name: "waits",
        dlls: &["kernel32.dll", "kernelbase.dll", "api-ms-win-core-synch-*"],
        exports,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, ReleaseMutex, SetEvent,
    };

    #[test]
    fn short_sleep_hires_is_opt_in_and_scoped_to_one_and_two_ms() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("typo")] {
            assert!(!parse_short_sleep_hires(off), "{off:?}");
        }
        for on in ["1", " true ", "ON", "yes"] {
            assert!(parse_short_sleep_hires(Some(on)), "{on}");
        }
        assert!(short_sleep_hires_wait(1));
        assert!(short_sleep_hires_wait(2));
        for ms in [0, 3, 10, 13, 16, u32::MAX] {
            assert!(!short_sleep_hires_wait(ms), "{ms}");
        }
    }

    #[test]
    fn thread_local_pacer_preserves_last_error_even_on_fallback() {
        use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
        std::thread::spawn(|| {
            for error in [123, 456] {
                // SAFETY: read and write this test thread's own error slot.
                unsafe { SetLastError(error) };
                let _ = sleep_audio_pacer(1);
                assert_eq!(unsafe { GetLastError() }, error);
            }
        })
        .join()
        .unwrap();
    }

    #[test]
    fn wait_hooks_are_opt_in_and_preserve_the_selected_sleep_entry() {
        let module = module();
        let enabled = parse_wait_spin_us(std::env::var("LARP_WAIT_SPIN_US").ok().as_deref()) != 0;
        for name in ["WaitForSingleObject", "WaitForSingleObjectEx"] {
            assert_eq!(module.exports.iter().any(|e| e.name == name), enabled);
        }
        let sleep = module.exports.iter().find(|e| e.name == "Sleep").unwrap();
        let expected = if workers::timing_enabled() {
            timed_Sleep
        } else {
            Sleep
        };
        assert_eq!(sleep.address, expected as *const () as usize);
    }

    #[test]
    fn spin_setting_is_off_by_default_and_bounded() {
        assert_eq!(parse_wait_spin_us(None), 0);
        assert_eq!(parse_wait_spin_us(Some("0")), 0);
        assert_eq!(parse_wait_spin_us(Some(" 50 ")), 50);
        assert_eq!(parse_wait_spin_us(Some("200")), 200);
        assert_eq!(parse_wait_spin_us(Some("201")), MAX_WAIT_SPIN_US);
        assert_eq!(parse_wait_spin_us(Some("not-a-number")), 0);
    }

    #[test]
    fn signaled_poll_result_is_returned_without_a_second_wait() {
        let mut calls = Vec::new();
        let result = wait_with_spin(100, 50, |timeout| {
            calls.push(timeout);
            WAIT_OBJECT_0
        });

        assert_eq!(result, WAIT_OBJECT_0);
        assert_eq!(calls, [0]);
    }

    #[test]
    fn zero_timeout_is_not_extended_by_the_spin_window() {
        let mut calls = Vec::new();
        let result = wait_with_spin(0, 50, |timeout| {
            calls.push(timeout);
            WAIT_TIMEOUT
        });

        assert_eq!(result, WAIT_TIMEOUT);
        assert_eq!(calls, [0]);
    }

    #[test]
    fn disabled_spin_uses_the_original_timeout_once() {
        let mut calls = Vec::new();
        let result = wait_with_spin(17, 0, |timeout| {
            calls.push(timeout);
            WAIT_TIMEOUT
        });

        assert_eq!(result, WAIT_TIMEOUT);
        assert_eq!(calls, [17]);
    }

    #[test]
    fn final_wait_keeps_the_callers_original_timeout() {
        for original_timeout in [17, u32::MAX] {
            let mut calls = Vec::new();
            let result = wait_with_spin(original_timeout, 1, |timeout| {
                calls.push(timeout);
                if timeout == 0 {
                    WAIT_TIMEOUT
                } else {
                    WAIT_OBJECT_0
                }
            });

            assert_eq!(result, WAIT_OBJECT_0);
            assert_eq!(calls.first(), Some(&0));
            assert_eq!(calls.last(), Some(&original_timeout));
        }
    }

    #[test]
    fn non_timeout_statuses_are_returned_without_retrying() {
        for status in [0x80, u32::MAX] {
            let mut calls = 0;
            let result = wait_with_spin(17, 50, |_| {
                calls += 1;
                status
            });

            assert_eq!(result, status);
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn alertable_waits_bypass_polling() {
        let mut calls = Vec::new();
        let result = wait_ex_with_spin(17, 50, 1, |timeout, alertable| {
            calls.push((timeout, alertable));
            WAIT_TIMEOUT
        });

        assert_eq!(result, WAIT_TIMEOUT);
        assert_eq!(calls, [(17, 1)]);
    }

    #[test]
    fn auto_reset_event_poll_consumes_the_signal_exactly_once() {
        // SAFETY: create and close an event owned by this test.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        assert!(!event.is_null());
        // SAFETY: event is valid and owned by this test.
        assert_ne!(unsafe { SetEvent(event) }, 0);

        let result = wait_ex_with_spin(u32::MAX, 50, 0, |timeout, alertable| unsafe {
            host_wait_for_single_object_ex(event, timeout, alertable)
        });
        assert_eq!(result, WAIT_OBJECT_0);

        // The successful poll was the caller's wait and consumed the auto-reset
        // signal; it must not be consumed a second time.
        // SAFETY: event remains valid until CloseHandle below.
        assert_eq!(
            unsafe { host_wait_for_single_object(event, 0) },
            WAIT_TIMEOUT
        );
        // SAFETY: close the handle created above.
        assert_ne!(unsafe { CloseHandle(event) }, 0);
    }

    #[test]
    fn abandoned_mutex_result_is_returned_and_ownership_is_granted_once() {
        // SAFETY: create and close a mutex owned by this test.
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, std::ptr::null()) };
        assert!(!mutex.is_null());

        let mutex_handle = mutex as usize;
        let owner = std::thread::spawn(move || {
            // SAFETY: the parent keeps the mutex handle open until this thread joins.
            assert_eq!(
                unsafe { host_wait_for_single_object(mutex_handle as HANDLE, u32::MAX) },
                WAIT_OBJECT_0
            );
            // Exiting while owning the mutex deliberately makes it abandoned.
        });
        owner.join().expect("mutex owner thread");

        let mut calls = Vec::new();
        let result = wait_ex_with_spin(1_000, 50, 0, |timeout, alertable| {
            calls.push(timeout);
            // SAFETY: the mutex remains valid and is not owned by another thread.
            unsafe { host_wait_for_single_object_ex(mutex, timeout, alertable) }
        });

        assert_eq!(result, 0x80); // WAIT_ABANDONED_0
        assert_eq!(calls, [0]);
        // SAFETY: WAIT_ABANDONED granted ownership to this thread.
        assert_ne!(unsafe { ReleaseMutex(mutex) }, 0);
        // SAFETY: close the mutex created above.
        assert_ne!(unsafe { CloseHandle(mutex) }, 0);
    }

    #[test]
    fn signal_after_the_spin_window_is_seen_by_the_final_wait() {
        // SAFETY: create an event shared with the signaling test thread.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        assert!(!event.is_null());

        let signal_handle = event as usize;
        let signaler = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            // SAFETY: the parent keeps the event alive until this thread joins.
            assert_ne!(unsafe { SetEvent(signal_handle as HANDLE) }, 0);
        });

        let result = wait_ex_with_spin(1_000, 50, 0, |timeout, alertable| unsafe {
            host_wait_for_single_object_ex(event, timeout, alertable)
        });
        assert_eq!(result, WAIT_OBJECT_0);
        signaler.join().expect("event signaler thread");

        // SAFETY: close the handle created above after the signaler has joined.
        assert_ne!(unsafe { CloseHandle(event) }, 0);
    }
}
