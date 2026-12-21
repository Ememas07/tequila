//! Streamline recovery adapted from larp-more-better v0.8.0 (GPL-3.0-or-later).
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering::{Acquire, Release}};
use std::time::{Duration, Instant};

use super::held;

const STALL_WATCHDOG_FRAMES: u32 = 60;
const REARM_COOLDOWN: Duration = Duration::from_secs(2);
const MOST_FUTILE_REARMS: u32 = 3;
static MENU_FG_PAUSE: AtomicBool = AtomicBool::new(false);

/// Native Pause/Map/Settings without live preview, in addition to Tequila’s F10 menu.
pub fn set_menu_fg_pause(paused: bool) {
    MENU_FG_PAUSE.store(paused, Release);
}

pub fn menu_fg_pause_active() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    (MENU_FG_PAUSE.load(Acquire) || crate::overlay::menu_shown())
        && *ON.get_or_init(|| crate::renderopt::enabled_by_default("LARP_MENU_FG_PAUSE"))
}

#[derive(Default)]
pub(super) struct Recovery {
    unfocused: bool,
    pending: bool,
    stalls: u32,
    tries: u32,
    last: Option<Instant>,
}

pub(super) static RECOVERY: Mutex<Recovery> = Mutex::new(Recovery {
    unfocused: false, pending: false, stalls: 0, tries: 0, last: None,
});

impl Recovery {
    /// Observe focus before any early exit. Only a successful tagged
    /// re-arm consumes the edge, even across a run of untagged presents.
    pub(super) fn focus(&mut self, focused: bool) -> bool {
        if !focused {
            self.stalls = 0;
        } else if self.unfocused {
            self.pending = true;
            self.tries = 0;
            self.last = None;
        }
        self.unfocused = !focused;
        focused && self.pending
    }

    pub(super) fn rearmed(&mut self, now: Instant) {
        self.pending = false;
        self.stalls = 0;
        self.last = Some(now);
    }

    pub(super) fn pause(&mut self) {
        self.stalls = 0;
    }

    pub(super) fn stalled(&mut self, shown: u32, status: u32, now: Instant) -> bool {
        if self.unfocused || self.pending {
            self.stalls = 0;
            return false;
        }
        if shown > 1 {
            self.stalls = 0;
            self.tries = 0;
            return false;
        }
        // Keep Tequila's recovery after persistent SDK query failures and
        // its longer cooldown when all three attempts have been exhausted.
        if self.tries >= MOST_FUTILE_REARMS {
            if self.last.is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(15)) {
                return false;
            }
            self.tries = 0;
        }
        if status != 0 && status != u32::MAX {
            self.stalls = 0;
            return false;
        }
        self.stalls = self.stalls.saturating_add(1);
        if self.stalls >= STALL_WATCHDOG_FRAMES
            && self.last.is_none_or(|at| now.saturating_duration_since(at) >= REARM_COOLDOWN)
        {
            self.tries += 1;
            self.rearmed(now);
            return true;
        }
        false
    }
}

/// The SDK owns the plugin's allocations. Leave short pauses on the
/// cached retain path and explicitly free only a departed generator.
/// Wait for pre-switch submissions and cancel if DLSS-G is reselected.
static RELEASE_AFTER: Mutex<Option<u64>> = Mutex::new(None);

pub(super) fn leaving() {
    *held(&RELEASE_AFTER) = Some(crate::host::submissions().0);
}

pub(super) fn release_if_idle(selected: bool, side_idle: bool) {
    let mut pending = held(&RELEASE_AFTER);
    if selected {
        *pending = None;
    }
    let Some(sent) = *pending else { return };
    if !side_idle || crate::host::submissions().1 < sent {
        return;
    }
    *pending = None;
    drop(pending);
    if crate::streamline::active() && !free_resources() {
        tracing::warn!("Streamline could not release DLSS-G resources");
    }
}

fn free_resources() -> bool {
    use windows::core::GUID;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    // sl::ViewportHandle for the same viewport used by streamline::dlssg.
    #[repr(C)]
    struct Viewport {
        next: *mut std::ffi::c_void,
        kind: GUID,
        version: usize,
        value: u32,
    }
    let viewport = Viewport {
        next: std::ptr::null_mut(),
        kind: GUID::from_u128(0x171b6435_9b3c_4fc8_9994_fbe52569aaa4),
        version: 1,
        value: 0,
    };
    const FEATURE_DLSS_G: u32 = 1000;
    type Free = unsafe extern "C" fn(u32, *const Viewport) -> i32;
    // SAFETY: Streamline keeps the verified interposer loaded for the run.
    // Resolve only the SDK export, passing a live version-1 viewport.
    unsafe {
        let module = GetModuleHandleW(windows::core::w!("sl.interposer.dll").as_ptr());
        if module.is_null() {
            return false;
        }
        let Some(raw) = GetProcAddress(module, c"slFreeResources".as_ptr().cast()) else { return false };
        let free = std::mem::transmute::<unsafe extern "system" fn() -> isize, Free>(raw);
        free(FEATURE_DLSS_G, &viewport) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_limits_retries_then_recovers_after_a_cooldown() {
        let mut r = Recovery::default();
        let mut now = Instant::now();
        for _ in 0..3 {
            for _ in 0..59 { assert!(!r.stalled(1, 0, now)); }
            assert!(r.stalled(1, 0, now));
            now += REARM_COOLDOWN;
        }
        for _ in 0..100 { assert!(!r.stalled(1, 0, now)); }
        now += Duration::from_secs(15);
        for _ in 0..59 { assert!(!r.stalled(1, u32::MAX, now)); }
        assert!(r.stalled(1, u32::MAX, now));
    }

    #[test]
    fn focus_rearm_survives_untagged_frames() {
        let mut r = Recovery::default();
        assert!(!r.focus(true));
        assert!(!r.focus(false));
        assert!(r.focus(true));
        r.pause();
        assert!(r.focus(true));
        r.rearmed(Instant::now());
        assert!(!r.focus(true));
    }

    #[test]
    fn watchdog_counts_consecutive_focused_frames_with_cooldown() {
        let mut r = Recovery::default();
        let now = Instant::now();
        r.focus(false);
        for _ in 0..100 { assert!(!r.stalled(1, 0, now)); }
        assert!(r.focus(true));
        r.rearmed(now);
        for _ in 0..60 { assert!(!r.stalled(1, 0, now)); }
        let now = now + REARM_COOLDOWN;
        assert!(!r.stalled(1, 1, now));
        for _ in 0..59 { assert!(!r.stalled(1, 0, now)); }
        assert!(r.stalled(1, 0, now));
        assert!(!r.stalled(2, 0, now));
        assert_eq!(r.tries, 0);
    }
}
