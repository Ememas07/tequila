//! Shallow water goes by the clock (`LARP_WATER_STEP`: `game` or 0, a step of the engine's in every frame, as it was; `whole`, steps of the engine's
//! length, thirty times a second).
//!
//! Waves at a beach and rings around things in shallow water are worked out by the card, one step in every frame, and each step is a thirtieth of a
//! second whatever the frame took (+0xAA2A00: a number in the code, and once more as an argument). That is right at 30 frames a second and too fast at any
//! higher rate. The foam on the same water goes by the frame's own time already. Here a step is as long as the time since the last one, and never longer
//! than the engine's. How often the step is divided the engine works out from its length (+0xAA2D40).
//!
//! From LarpSandwich Native by MochaMishu (GPL-3.0-or-later), v0.2.1-beta (b598945), `engine/water_step.rs`.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use super::patch_pair::SavedPatch;

/// A step of the engine's, in seconds.
const ENGINES: f32 = 1.0 / 30.0;
/// The call that has all waters take their step, once a frame; and in it for each water, those that are told how long it is: in `xmm3`, and by the address
/// in `r9`. Each with the function it calls.
const ALL: (usize, [u8; 5], usize) = (0x0262_66F3, [0xE8, 0xF8, 0x1F, 0x85, 0x00], 0x02E7_86F0);
const BEGINS: (usize, [u8; 5], usize) = (0x00AA_2A63, [0xE8, 0x88, 0xAA, 0xDE, 0xFF], 0x0088_D4F0);
const STEPS: (usize, [u8; 5], usize) = (0x00AA_2A9A, [0xE8, 0xA1, 0x02, 0x00, 0x00], 0x00AA_2D40);

static STEP: AtomicU32 = AtomicU32::new(ENGINES.to_bits());
static WHOLE: AtomicBool = AtomicBool::new(false);
static ORIGINALS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static CLOCK: Mutex<Clock> = Mutex::new(Clock { last: None, owed: 0.0 });

/// Time that has gone by and was not stepped yet.
struct Clock {
    last: Option<Instant>,
    owed: f32,
}

impl Clock {
    /// `gone` seconds later: how long the next step is. What is more than a step of the engine's is forgotten, as it is there.
    fn next(&mut self, gone: f32) -> f32 {
        self.owed = (self.owed + gone).min(ENGINES);
        std::mem::take(&mut self.owed).max(0.001)
    }

    /// The same, thirty times a second and not in every frame.
    fn next_whole(&mut self, gone: f32) -> Option<f32> {
        self.owed = (self.owed + gone).min(2.0 * ENGINES);
        (self.owed >= ENGINES).then(|| {
            self.owed -= ENGINES;
            ENGINES
        })
    }
}

extern "system" fn all(waters: usize, list: usize) {
    let now = Instant::now();
    let step = {
        let mut clock = CLOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let gone = clock.last.replace(now).map_or(ENGINES, |last| (now - last).as_secs_f32());
        if WHOLE.load(Relaxed) { clock.next_whole(gone) } else { Some(clock.next(gone)) }
    };
    let Some(step) = step else { return };
    STEP.store(step.to_bits(), Relaxed);
    // SAFETY: the engine's function, with its own arguments.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize, usize)>(ORIGINALS[0].load(Relaxed))(waters, list) }
}

#[unsafe(naked)]
extern "system" fn begins() {
    core::arch::naked_asm!("vmovss xmm3, dword ptr [rip + {step}]", "jmp qword ptr [rip + {next} + 8]", step = sym STEP, next = sym ORIGINALS)
}

#[unsafe(naked)]
extern "system" fn steps() {
    core::arch::naked_asm!("mov eax, dword ptr [rip + {step}]", "mov dword ptr [r9], eax", "jmp qword ptr [rip + {next} + 16]", step = sym STEP, next = sym ORIGINALS)
}

/// All three calls, or none. An error only if one could not be put back.
///
/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
unsafe fn put_in(base: usize) -> Result<bool, String> {
    let calls = [ALL, BEGINS, STEPS];
    for (at, is, _) in calls {
        if !super::image::matches(base, at, &is) {
            tracing::warn!("the engine: shallow water steps a thirtieth of a second a frame: another code at +{at:#x}");
            return Ok(false);
        }
    }
    let ours = [all as *const () as usize, begins as *const () as usize, steps as *const () as usize];
    for (i, (at, is, to)) in calls.into_iter().enumerate() {
        ORIGINALS[i].store(base + to, Relaxed);
        // SAFETY: by contract; compared just now.
        if let Err(why) = unsafe { larp_loader::call_site(base + at, &is, ours[i]) } {
            for (at, is, _) in &calls[..i] {
                // SAFETY: a call of ours by now, which nobody runs yet.
                unsafe { SavedPatch { addr: base + at, orig: is.to_vec() }.restore() }?;
            }
            tracing::warn!("the engine: shallow water steps a thirtieth of a second a frame: {why}");
            return Ok(false);
        }
    }
    Ok(true)
}

/// What `LARP_WATER_STEP` asks for: nothing changed, or whether steps are the engine's in length.
fn wanted(said: Option<&str>) -> Option<bool> {
    match said.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no" | "game") => None,
        Some("whole") => Some(true),
        _ => Some(false),
    }
}

/// # Safety
/// As [`put_in`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let Some(whole) = wanted(std::env::var("LARP_WATER_STEP").ok().as_deref()) else {
        tracing::info!("the engine: shallow water steps a thirtieth of a second a frame (LARP_WATER_STEP)");
        return Ok(());
    };
    WHOLE.store(whole, Relaxed);
    // SAFETY: by contract.
    if unsafe { put_in(base) }? {
        tracing::info!("the engine: shallow water goes by the clock");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_of_water_takes_a_second_at_any_rate() {
        for fps in [30.0f32, 48.0, 60.0, 144.0] {
            let (mut c, mut w) = (Clock { last: None, owed: 0.0 }, Clock { last: None, owed: 0.0 });
            let frames = (10.0 * fps) as u32;
            let by_time: f32 = (0..frames).map(|_| c.next(1.0 / fps)).sum();
            let whole: f32 = (0..frames).filter_map(|_| w.next_whole(1.0 / fps)).sum();
            assert!((by_time - 10.0).abs() < 0.05, "{fps}: {by_time}");
            assert!((whole - 10.0).abs() < 0.1, "{fps}: {whole}");
        }
    }

    #[test]
    fn a_long_frame_takes_no_longer_step_than_the_engines() {
        let mut c = Clock { last: None, owed: 0.0 };
        assert_eq!(c.next(0.5), ENGINES);
        assert!(c.next(0.01) <= 0.0101);
    }

    #[test]
    fn the_calls_are_those_of_the_functions_they_go_on_to() {
        for (at, is, to) in [ALL, BEGINS, STEPS] {
            let by = i32::from_le_bytes(is[1..].try_into().unwrap());
            assert_eq!((is[0], (at + 5).wrapping_add_signed(by as isize)), (0xE8, to));
        }
        assert_eq!([None, Some("1"), Some("whole"), Some(" Game "), Some("0")].map(wanted), [Some(false), Some(false), Some(true), None, None]);
    }

    /// The two that say how long a step is change nothing else a function is called with.
    #[test]
    fn a_step_is_told_in_the_register_and_at_the_address() {
        static SEEN: Mutex<Vec<(usize, usize, u32, f32)>> = Mutex::new(Vec::new());
        extern "system" fn begun(a: usize, b: usize, c: u32, step: f32) {
            SEEN.lock().unwrap().push((a, b, c, step));
        }
        extern "system" fn stepped(a: usize, b: usize, c: u32, step: *const f32) {
            // SAFETY: the test's own number.
            SEEN.lock().unwrap().push((a, b, c, unsafe { *step }));
        }
        let before = [ORIGINALS[1].swap(begun as *const () as usize, Relaxed), ORIGINALS[2].swap(stepped as *const () as usize, Relaxed)];
        let step = STEP.swap(0.0125f32.to_bits(), Relaxed);
        let mut engines = ENGINES;
        // SAFETY: both go on to the functions above, with the same arguments.
        unsafe {
            std::mem::transmute::<*const (), extern "system" fn(usize, usize, u32, f32)>(begins as *const ())(1, 2, 3, ENGINES);
            std::mem::transmute::<*const (), extern "system" fn(usize, usize, u32, *mut f32)>(steps as *const ())(4, 5, 6, &mut engines);
        }
        STEP.store(step, Relaxed);
        ORIGINALS[1].store(before[0], Relaxed);
        ORIGINALS[2].store(before[1], Relaxed);
        assert_eq!(*SEEN.lock().unwrap(), [(1, 2, 3, 0.0125), (4, 5, 6, 0.0125)]);
    }
}
