//! The effects on the title's sound buses (`LARP_SOUND_EFFECTS`).
//!
//! A bus has 36 places for effects (an echo, a filter). Some are put there for good; others come and go, and one may be
//! taken off and put back. The title's orders for them are made for 30 pictures a second: with many more, an order to
//! free an effect can come before one that still uses it. A bus then had an effect whose memory was given back
//! (the title ended in its sound, very rarely), or lost the one it keeps for good, and its echo until the next start.
//!
//! Each effect is followed here: one that lasts is taken off but never freed, and one that was freed is not put back,
//! so that the bus is without it.
//!
//! Off unless `LARP_SOUND_EFFECTS=1`: an effect that comes to a bus by a way not seen here would be left out, and how often
//! the title's orders really come in the wrong order is not known. The log counts both cases. All else goes on to the
//! title's own functions, and so does everything if not all three could be put in: half of them would leave effects out
//! that are there.
//!
//! From Mandy (6bbf8219, `apps/leonida/src/sound_effects.rs`), which has it after Coroq (1.6.0), both GPL-3.0-or-later. The
//! bytes are written out here, and that a half set does nothing is ours.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::engine::title_code::{self, Site};

/// Set to have it.
const SWITCH: &str = "LARP_SOUND_EFFECTS";

/// `(bus, place, frees)`: the effect of a place is taken off, and freed if it says so. (A detour takes the first
/// [`TAKES`] bytes of each: whole instructions without a relative operand.)
const TAKES_OFF: Site = Site {
    at: 0x7_ACD0,
    bytes: &[
        0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x83, 0xFA, 0x23, 0x7F, 0x79, 0x48, 0x63, 0xFA, 0x48, 0x89, 0xCE, 0x48, 0x8B, 0x8C,
        0xF9, 0x08, 0x05, 0x00, 0x00, 0x48, 0x85, 0xC9, 0x74, 0x66, 0x45, 0x84, 0xC0, 0x74, 0x4A, 0x48, 0x8B, 0x01, 0xFF, 0x50,
        0x20, 0x84, 0xC0, 0x74,
    ],
};
/// `(bus, place, effect, channels, begins)`: an effect is put there, begun first if it is new.
const PUTS: Site = Site {
    at: 0x7_BAA0,
    bytes: &[
        0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x83, 0xFA, 0x23, 0x7F, 0x6A, 0x4C, 0x89, 0xC6, 0x4D, 0x85, 0xC0,
        0x74, 0x62, 0x80, 0x7C, 0x24, 0x70, 0x00, 0x89, 0xD3, 0x48, 0x89, 0xCF, 0x74, 0x41, 0x8B, 0x05, 0x64, 0xD0,
    ],
};
/// `(bus, place, effect, channels)`: one is put there that stays.
const PUTS_FOR_GOOD: Site = Site {
    at: 0x196_B920,
    bytes: &[
        0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x83, 0xB9, 0xCC, 0x07, 0x00, 0x00, 0x00, 0x75, 0x31, 0x8B, 0x05, 0xF5,
        0xD1, 0x49, 0x05,
    ],
};
/// More of the last, behind a word of the thread's block: it says `begins` and calls the one before.
const BEGINS: Site = Site {
    at: 0x196_B940,
    bytes: &[
        0x49, 0x8B, 0x04, 0xC2, 0x80, 0xB8, 0x08, 0x00, 0x00, 0x00, 0x00, 0x74, 0x1F, 0x44, 0x89, 0xC8, 0x4C, 0x8D, 0x4C, 0x24,
        0x30, 0xC6, 0x44, 0x24, 0x20, 0x01, 0x49, 0x89, 0x01, 0xE8, 0x3E, 0x01, 0x71, 0xFE, 0x90, 0x48, 0x83, 0xC4, 0x38, 0x5B,
        0x5D, 0x5F, 0x5E, 0xC3,
    ],
};
const SITES: [&Site; 4] = [&TAKES_OFF, &PUTS, &PUTS_FOR_GOOD, &BEGINS];
/// Of [`TAKES_OFF`], [`PUTS`] and [`PUTS_FOR_GOOD`].
const TAKES: [usize; 3] = [6, 5, 8];

/// The places of a bus, and where they begin in it.
const PLACES: usize = 36;
const EFFECTS: usize = 0x508;

/// The three functions as they were.
static THE_TITLES: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
/// All three are in place. Until then, and if one was refused, those that are only pass on what they are given.
static FOLLOWS: AtomicBool = AtomicBool::new(false);
/// How many times one that lasts was kept, and one that was freed left out.
static DID: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The effects there are: those that last, and those taken off a bus that may come back.
#[derive(Default)]
struct Alive {
    lasting: BTreeSet<usize>,
    aside: BTreeSet<usize>,
}

static ALIVE: Mutex<Alive> = Mutex::new(Alive { lasting: BTreeSet::new(), aside: BTreeSet::new() });

impl Alive {
    /// `effect` is taken off a bus; `frees`: the title means to free it. Whether it may.
    fn taken_off(&mut self, effect: usize, frees: bool) -> bool {
        let lasts = self.lasting.contains(&effect);
        if !frees && !lasts {
            self.aside.insert(effect);
        }
        frees && !lasts
    }

    /// `effect` is put on a bus, new if it `begins`. Whether there still is such a one.
    fn put(&mut self, effect: usize, begins: bool) -> bool {
        let aside = self.aside.remove(&effect);
        begins || aside || self.lasting.contains(&effect)
    }
}

fn alive<R>(f: impl FnOnce(&mut Alive) -> R) -> R {
    f(&mut ALIVE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Counted, and said at the first, the second, the fourth and so on.
fn did(which: usize, what: &str) {
    let times = DID[which].fetch_add(1, Ordering::Relaxed) + 1;
    if times.is_power_of_two() {
        tracing::info!("the engine: sound effects: {what}; {times} so far (LARP_SOUND_EFFECTS)");
    }
}

extern "system" fn takes_off(bus: usize, place: i32, frees: u8) {
    let follows = FOLLOWS.load(Ordering::Acquire);
    let at = usize::try_from(place).ok().filter(|&p| follows && p < PLACES).map(|p| bus + EFFECTS + 8 * p);
    // SAFETY: a place of the title's own bus, which its function reads next.
    let effect = at.map_or(0, |at| unsafe { (at as *const usize).read_volatile() });
    let may = effect == 0 || alive(|a| a.taken_off(effect, frees != 0));
    if frees != 0 && !may {
        did(0, "one that stays on its bus was to be freed, and was kept");
    }
    // SAFETY: what the detour stored before this could be reached: the function as it was, of this signature.
    let title: extern "system" fn(usize, i32, u8) = unsafe { std::mem::transmute(THE_TITLES[0].load(Ordering::Acquire)) };
    title(bus, place, if may { frees } else { 0 });
}

extern "system" fn puts(bus: usize, place: i32, effect: usize, channels: usize, begins: u8) {
    let there = effect == 0 || !FOLLOWS.load(Ordering::Acquire) || alive(|a| a.put(effect, begins != 0));
    if !there {
        did(1, "one that was freed was to be put on a bus, and was left out");
    }
    // SAFETY: as in `takes_off`. (With no effect the title's function does nothing.)
    let title: extern "system" fn(usize, i32, usize, usize, u8) = unsafe { std::mem::transmute(THE_TITLES[1].load(Ordering::Acquire)) };
    title(bus, place, if there { effect } else { 0 }, channels, begins);
}

extern "system" fn puts_for_good(bus: usize, place: i32, effect: usize, channels: u32) {
    if effect != 0 && FOLLOWS.load(Ordering::Acquire) {
        alive(|a| a.lasting.insert(effect));
    }
    // SAFETY: as in `takes_off`.
    let title: extern "system" fn(usize, i32, usize, u32) = unsafe { std::mem::transmute(THE_TITLES[2].load(Ordering::Acquire)) };
    title(bus, place, effect, channels);
}

/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract.
    unsafe { title_code::compare(base, &SITES) }?;
    for (site, takes, hook, title) in [
        (&PUTS_FOR_GOOD, TAKES[2], puts_for_good as *const () as usize, &THE_TITLES[2]),
        (&TAKES_OFF, TAKES[0], takes_off as *const () as usize, &THE_TITLES[0]),
        (&PUTS, TAKES[1], puts as *const () as usize, &THE_TITLES[1]),
    ] {
        // SAFETY: functions of this image, compared above, of the same signatures; whole instructions, no relative operand.
        unsafe { larp_loader::detour(base + site.at, &site.bytes[..takes], &[], hook, title) }.map_err(|e| format!("+{:#x}: {e}", site.at))?;
    }
    FOLLOWS.store(true, Ordering::Release);
    Ok(())
}

/// Whether it is asked for.
pub(super) fn wanted() -> bool {
    larp_core::switch::on(SWITCH)
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    if !wanted() {
        tracing::info!("the engine: effects on sound buses: as the game has them ({SWITCH}=1 follows them)");
        return;
    }
    title_code::guard(
        SWITCH,
        "effects on sound buses are followed, none is freed while its bus keeps it",
        "they stay as the game has them",
        // SAFETY: the mapped program of the build, before any thread of the game runs.
        || unsafe { place(base) },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_lasts_is_never_freed_and_one_that_was_freed_does_not_come_back() {
        let mut a = Alive::default();
        // One that comes and goes: put there, taken off, put back, freed.
        assert!(a.put(0x10, true));
        assert!(!a.taken_off(0x10, false), "only taken off");
        assert!(a.put(0x10, false), "it may come back");
        assert!(a.taken_off(0x10, true), "freed");
        assert!(!a.put(0x10, false), "gone");
        // Its memory is another's now.
        assert!(a.put(0x10, true));
        // One that lasts.
        a.lasting.insert(0x20);
        assert!(!a.taken_off(0x20, true));
        assert!(a.put(0x20, false) && !a.taken_off(0x20, false) && a.put(0x20, false));
        assert!(a.aside.is_empty());
    }

    /// What the title's functions were given in the end.
    static GIVEN: Mutex<Vec<(&str, usize, usize)>> = Mutex::new(Vec::new());

    extern "system" fn title_takes_off(_bus: usize, place: i32, frees: u8) {
        GIVEN.lock().unwrap().push(("off", place as usize, usize::from(frees)));
    }
    extern "system" fn title_puts(_bus: usize, _place: i32, effect: usize, _channels: usize, begins: u8) {
        GIVEN.lock().unwrap().push(("on", effect, usize::from(begins)));
    }
    extern "system" fn title_puts_for_good(bus: usize, place: i32, effect: usize, channels: u32) {
        GIVEN.lock().unwrap().push(("for good", effect, channels as usize));
        // (As the title's own does, through the hook.)
        puts(bus, place, effect, 0, 1);
    }

    /// The three hooks over made-up functions: with all in place, and as a half set, which changes nothing.
    #[test]
    fn a_half_set_passes_everything_on() {
        for (title, own) in THE_TITLES.iter().zip([title_takes_off as *const () as usize, title_puts as *const () as usize, title_puts_for_good as *const () as usize]) {
            title.store(own, Ordering::Release);
        }
        let mut bus = [0usize; EFFECTS / 8 + PLACES];
        (bus[EFFECTS / 8], bus[EFFECTS / 8 + 1]) = (0x20, 0x10);
        let bus = bus.as_ptr() as usize;
        for follows in [false, true] {
            FOLLOWS.store(follows, Ordering::Release);
            GIVEN.lock().unwrap().clear();
            puts_for_good(bus, 0, 0x20, 2);
            takes_off(bus, 0, 1); // one that lasts
            puts(bus, 1, 0x10, 0, 1);
            takes_off(bus, 1, 1); // one that comes and goes
            puts(bus, 1, 0x10, 0, 0); // and is not there any more
            takes_off(bus, 99, 1); // no such place: the title's to refuse
            let (kept, gone) = if follows { (0, 0) } else { (1, 0x10) };
            assert_eq!(
                *GIVEN.lock().unwrap(),
                [("for good", 0x20, 2), ("on", 0x20, 1), ("off", 0, kept), ("on", 0x10, 1), ("off", 1, 1), ("on", gone, 0), ("off", 99, 1)],
                "{follows}"
            );
        }
        FOLLOWS.store(false, Ordering::Release);
    }

    #[test]
    fn other_code_is_left_as_it_is() {
        title_code::image::Image::new(&SITES).refuses_other_code(&SITES, place);
    }
}
