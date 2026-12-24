//! Two things of the engine's settings that do not come by themselves, both seen to once a frame, where the engine asks whether its settings are to
//! change. As Tequila does them in `larp-hle` `settings.rs` (the first one after larp-more-better v0.8.1, GPL-3.0-or-later).
//!
//! * **How far things keep their detail**: the engine puts a number of its own over the one its settings gave it, so that alone the grass moved.
//!   Ours is put back ([`hold_distance`]).
//! * **The first picture in HDR** is sometimes too dark, because the engine missed its first HDR settings; giving it the same ones again changes
//!   nothing. So after two seconds of the world the black level goes one step on for a moment, and back ([`Step`]). `LARP_HDR_REFRESH=0`: not.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicUsize, Ordering::*};

/// Where the engine's number for the distance is (nought: not known), what it is to be (an `f32`'s bits; nought: the engine's own), what we put
/// there last, and the engine's own that this stands for.
static AT: AtomicUsize = AtomicUsize::new(0);
static WANT: AtomicU32 = AtomicU32::new(0);
static PUT: AtomicU32 = AtomicU32::new(0);
static OWN: AtomicU32 = AtomicU32::new(0);

/// # Safety
/// `at` is the engine's number, an aligned `f32` of its image that stays mapped.
pub(super) unsafe fn distance_is_at(at: usize) {
    AT.store(at, Release);
}

pub(super) fn want_distance(distance: Option<f64>) {
    WANT.store(distance.map_or(0, |v| (v as f32).to_bits()), Relaxed);
}

/// What to write (none: nothing), and the engine's own from here on.
fn step(want: u32, now: u32, put: u32, own: u32) -> (Option<u32>, u32) {
    let own = if now != 0 && now != put { now } else { own };
    if want != 0 {
        ((now != want).then_some(want), own)
    } else {
        ((put != 0 && now == put && own != 0 && own != now).then_some(own), own)
    }
}

pub(super) fn hold_distance() {
    let (want, put, at) = (WANT.load(Relaxed), PUT.load(Relaxed), AT.load(Acquire));
    if (want == 0 && put == 0) || at == 0 {
        return;
    }
    let at = at as *mut u32;
    // SAFETY: the engine's number ([`distance_is_at`]), which it reads and writes whole.
    let now = unsafe { at.read_volatile() };
    let (write, own) = step(want, now, put, OWN.load(Relaxed));
    OWN.store(own, Relaxed);
    if let Some(back) = write {
        // SAFETY: as above.
        unsafe { at.write_volatile(back) };
        static SAID: AtomicU32 = AtomicU32::new(0);
        if SAID.fetch_add(1, Relaxed) < 8 {
            tracing::info!("settings: how far things keep their detail is {} again (it stood at {})", f32::from_bits(back), f32::from_bits(now));
        }
    }
    PUT.store(want, Relaxed);
}

/// Where the moment with another black level stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(super) enum Step {
    /// It has not come yet.
    Waits,
    /// The engine was given the level one step off.
    Given,
    Done,
}

static STEP: AtomicU8 = AtomicU8::new(Step::Waits as u8);
static FROM: AtomicU32 = AtomicU32::new(0);

pub(super) fn step_is() -> Step {
    match STEP.load(Acquire) {
        0 => Step::Waits,
        1 => Step::Given,
        _ => Step::Done,
    }
}

pub(super) fn step_goes(to: Step) {
    STEP.store(to as u8, Release);
}

/// The level beside this one, of 0 to 100.
fn beside(level: u32) -> u32 {
    if level < 100 { level + 1 } else { level - 1 }
}

/// The step begins from this level: the one to give.
pub(super) fn off(level: u32) -> u32 {
    FROM.store(level, Relaxed);
    beside(level)
}

/// The engine has this level by now: the one to give back, unless somebody changed it or it never took ours.
pub(super) fn back(level: u32) -> Option<u32> {
    let from = FROM.load(Relaxed);
    (level == beside(from)).then_some(from)
}

/// While the step is under way the level in a block stays as it was given.
pub(super) fn keeps(level: f64) -> bool {
    step_is() == Step::Given && level == f64::from(beside(FROM.load(Relaxed)))
}

pub(super) fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| !std::env::var("LARP_HDR_REFRESH").is_ok_and(|v| ["0", "off", "false", "no"].contains(&v.trim().to_ascii_lowercase().as_str())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ours_goes_over_the_engines_own_and_that_comes_back() {
        let [own, other, ours] = [1.0f32, 0.8, 2.0].map(f32::to_bits);
        assert_eq!(step(ours, own, 0, 0), (Some(ours), own));
        assert_eq!(step(ours, ours, ours, own), (None, own));
        // The engine put another of its own there.
        assert_eq!(step(ours, other, ours, own), (Some(ours), other));
        // Nothing is asked for any more.
        assert_eq!(step(0, ours, ours, other), (Some(other), other));
        assert_eq!(step(0, own, 0, 0), (None, own));
    }

    #[test]
    fn the_level_goes_one_step_and_back_unless_somebody_changed_it() {
        assert_eq!((beside(0), beside(50), beside(100)), (1, 51, 99));
        assert_eq!(off(50), 51);
        assert_eq!([back(51), back(50), back(70)], [Some(50), None, None]);
    }
}
