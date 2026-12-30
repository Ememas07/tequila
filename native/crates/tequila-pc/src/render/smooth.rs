// SPDX-License-Identifier: GPL-3.0-or-later
// PengVIn 0.3.3 (868b0c8, external/fog), adapted for Direct3D 12 by TrustNo1 in Darner (3392ea7e).
//! Optional fog and smoke filter after the engine's reconstruction dispatch.
//! Off and Current switch live. Improved replaces a pipeline at startup. If a resource is missing,
//! the engine's result stays intact and the log records the first failure.
//! Before the engine chooses the rays of glass, double glass gets one direction ([`panes`]).
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};

use super::engine::Pipe;
use super::recorder::Recorder;
use super::textures::Tex;

mod fog;
mod panes;

const OFF: u8 = 0;
const CURRENT: u8 = 1;
const IMPROVED: u8 = 2;
const FELL_BACK: u8 = 3;
const IMPROVED_OFF_PENDING: u8 = 4;

// The row holds the player's choice for next time. The dispatch hook must
// follow the actual program, including after a driver or binding fallback.
struct Fog(AtomicU8);

impl Fog {
    fn select(&self, choice: &str) {
        self.0.store(match choice { "1" => CURRENT, "2" => IMPROVED, _ => OFF }, Relaxed);
    }

    fn live(&self, choice: &str) {
        // A pipeline can fall back on another thread as F1 changes. Keep
        // the pending Off choice and the active program in the same atomic.
        let _ = self.0.try_update(Relaxed, Relaxed, |mode| match mode {
            IMPROVED | IMPROVED_OFF_PENDING => Some(if choice == "0" { IMPROVED_OFF_PENDING } else { IMPROVED }),
            _ if choice == "2" => None,
            _ => Some(if choice == "1" { CURRENT } else { OFF }),
        });
    }

    fn current(&self) -> bool {
        matches!(self.0.load(Relaxed), CURRENT | FELL_BACK)
    }

    fn improved(&self) -> bool {
        matches!(self.0.load(Relaxed), IMPROVED | IMPROVED_OFF_PENDING)
    }

    fn fallback(&self) -> Option<&'static str> {
        self.0.try_update(Relaxed, Relaxed, |mode| match mode {
            IMPROVED => Some(FELL_BACK),
            IMPROVED_OFF_PENDING => Some(OFF),
            _ => None,
        }).ok().map(|was| if was == IMPROVED_OFF_PENDING { "Off" } else { "Current" })
    }
}

static FOG: Fog = Fog(AtomicU8::new(OFF));

/// Only these two call sites can enter Improved, before any pipelines are made.
pub(super) fn begin(choice: &str) {
    FOG.select(choice);
}

/// F1 still saves all three choices, even when the active shader has to stay.
pub(crate) fn ask_fog(choice: &str) {
    FOG.live(choice);
}

pub(crate) fn choice() -> &'static str {
    match FOG.0.load(Relaxed) { IMPROVED | IMPROVED_OFF_PENDING => "2", CURRENT | FELL_BACK => "1", _ => "0" }
}

pub(crate) fn improved() -> bool {
    FOG.improved()
}

pub(super) fn fallback(why: &str) {
    if let Some(mode) = FOG.fallback() {
        tracing::warn!("fog and smoke: {mode} (Improved unavailable: {why})");
    }
}

/// Ask the final pack so that overlays, title overrides and incompatible packs
/// all take the same path. This also works when preparation was skipped.
pub(super) fn announce(pack: &super::pack::Pack) {
    if improved() {
        if !pack.find(super::renewed::FOG, super::desc::Stage::Compute).is_some_and(|p| super::renewed::is_fog(&p.code)) {
            fallback("requires the matching NVIDIA shader and samplers, without an override");
        }
    } else if FOG.current() {
        tracing::info!("fog and smoke: Current");
    } else {
        tracing::info!("fog and smoke: Off");
    }
}

/// A cached alternate can win before the driver even sees the new code.
pub(super) fn loaded(new: bool) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if new {
        ONCE.call_once(|| tracing::info!("fog and smoke: Improved (577248728544d74b)"));
    } else {
        fallback("the driver selected the pack shader");
    }
}

pub(crate) fn unavailable(next: &str) -> bool {
    next == "2" && FOG.0.load(Relaxed) == FELL_BACK
}

pub(crate) fn pending(next: &str) -> bool {
    (next == "2") != improved() && !unavailable(next)
}

#[test]
fn fog_only_runs_the_two_rounds_with_current() {
    let fog = Fog(AtomicU8::new(OFF));
    for (mode, expected) in [("0", OFF), ("1", CURRENT), ("2", IMPROVED), ("unknown", OFF)] {
        fog.select(mode);
        assert_eq!((fog.current(), fog.improved()), (expected == CURRENT, expected == IMPROVED));
    }
    fog.live("1");
    fog.live("2");
    assert!(fog.current(), "Improved is queued until restart");
    fog.live("0");
    assert!(!fog.current() && !fog.improved());
    fog.select("2");
    for next in ["0", "1", "2"] {
        fog.live(next);
        assert!(fog.improved() && !fog.current(), "a live change cannot stack the filters");
    }
    assert_eq!(fog.fallback(), Some("Current"));
    assert_eq!(fog.fallback(), None, "exactly one fallback");
    fog.live("2");
    assert!(fog.current() && !fog.improved());
    fog.live("0");
    assert!(!fog.current() && !fog.improved());
}

#[test]
fn fog_fallback_obeys_the_last_live_choice() {
    let fog = Fog(AtomicU8::new(OFF));
    for (last, current) in [("0", false), ("1", true), ("2", true)] {
        fog.select("2");
        fog.live("0");
        fog.live(last);
        assert!(fog.improved() && !fog.current(), "keep Improved until the pipeline changes");
        assert_eq!(fog.fallback(), Some(if current { "Current" } else { "Off" }));
        assert_eq!(fog.fallback(), None);
        assert!(!fog.improved());
        assert_eq!(fog.current(), current, "last choice {last}");
        fog.live("1");
        assert!(fog.current());
        fog.live("0");
        assert!(!fog.current());
    }
}

fn held<T>(lock: &'static Mutex<T>) -> MutexGuard<'static, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

fn size(tex: &Tex) -> [u32; 2] {
    [tex.title.width as u32, tex.title.height]
}

/// Says once that it went well, and once why it did not.
fn said(once: &AtomicU8, what: &str, done: Result<(), String>) {
    match done {
        Ok(()) if once.fetch_or(1, Relaxed) & 1 == 0 => tracing::info!("{what}: filtered"),
        Err(why) if once.fetch_or(2, Relaxed) & 2 == 0 => tracing::warn!("{what}: left as the game made it: {why}"),
        _ => {}
    }
}

impl Recorder {
    /// Before a dispatch: ours may have to go before that step of the engine's. Whether the list that was open may have ended.
    ///
    /// # Safety
    /// As [`Recorder::dispatch`], with the program known and nothing of the dispatch in the list yet.
    #[inline]
    pub(super) unsafe fn smooth_before(&mut self, pipe: Pipe) -> bool {
        // (That it went well [`panes`] says itself, once there is such glass.)
        static SAID: AtomicU8 = AtomicU8::new(1);
        if !self.hashes()[0].is_some_and(panes::before) || !super::rr::switches::now().glass_panes {
            return false;
        }
        // SAFETY: the caller's.
        said(&SAID, "double glass", unsafe { self.one_picture_in_double_glass(pipe) });
        true
    }

    /// Run only after a program that finishes reconstructing the fog.
    ///
    /// # Safety
    /// Called at the end of [`Recorder::dispatch`], while its bindings are current.
    /// The filter may end the recorder's current list.
    #[inline]
    pub(super) unsafe fn smooth(&mut self, pipe: Pipe) {
        static SAID: AtomicU8 = AtomicU8::new(0);
        if !FOG.current() {
            return;
        }
        let Some(moved) = self.hashes()[0].and_then(fog::after) else { return };
        // SAFETY: the dispatch has just run and its bindings are still current.
        said(&SAID, "fog and smoke", unsafe { self.even_fog(pipe, moved) });
    }
}

#[cfg(test)]
#[path = "smooth_tests.rs"]
pub(crate) mod tests;
