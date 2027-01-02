//! Lamps of the city do not go out for a frame because something seems to stand before them. `LARP_LAMPS_STAY=0` leaves it as the game has it.
//!
//! The city's own lamps come in sets, each with a box round it and one round each of its cells. Every frame those boxes are looked at (+0x54870e0, and
//! +0x545b0f0 for the other kind of sets): are they in the picture, and are they hidden behind houses (+0x4dd42b0, against a small picture of big things
//! that the processor draws itself)? What is hidden is left out, and none of its lamps light anything in that frame.
//!
//! That small picture is coarse, and a sign on a wall lies all but in the wall. One "hidden" for one frame makes a whole sign go dark in it, and the wall
//! round it.
//!
//! At the four places where those two functions ask, a box that was in sight a moment ago ([`KEPT`] frames) still counts as in sight. A few more lamps
//! are looked at for a moment as one walks round a corner; none is missing for it.
//!
//! From Cobalt 1.0.0, by way of bloody-native (https://git.gtahub.st/bloodyguy/bloody-native, GPL-3.0-or-later).
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

const SWITCH: &str = "LARP_LAMPS_STAY";
const WHAT: &str = "the city's lamps kept lit while hidden for a moment only";

/// Whether a box is hidden: `(its greatest corner, its least, the camera)`, each four numbers.
const HIDDEN: usize = 0x4DD_42B0;
const HIDDEN_IS: [u8; 9] = [0x56, 0x48, 0x83, 0xEC, 0x70, 0xC5, 0xF8, 0x29, 0x7C];
/// Who asks that for lamps: for a set and for a cell of it, of both kinds of sets.
const ASKS: [(usize, [u8; 5]); 4] = [
    (0x548_75A5, [0xE8, 0x06, 0xCD, 0x94, 0xFF]),
    (0x548_78A3, [0xE8, 0x08, 0xCA, 0x94, 0xFF]),
    (0x545_B466, [0xE8, 0x45, 0x8E, 0x97, 0xFF]),
    (0x545_B662, [0xE8, 0x49, 0x8C, 0x97, 0xFF]),
];

/// For so many frames after it was last in sight a box counts as in sight. (A sign was dark for one to four at a time.)
const KEPT: u32 = 12;

/// When a box was last in sight: 32 bits by which it is known, and the frame. Boxes that fall together have [`WAYS`] places, and one more takes that of
/// whoever is out of sight the longest.
const PLACES: usize = 1 << 16;
const WAYS: usize = 4;
static SEEN: [AtomicU64; PLACES] = [const { AtomicU64::new(0) }; PLACES];
static BASE: AtomicUsize = AtomicUsize::new(0);
/// How often one was kept.
static KEEPS: AtomicU64 = AtomicU64::new(0);

/// By what a box is known.
fn mark(most: [u32; 3], least: [u32; 3]) -> u64 {
    most.into_iter().chain(least).fold(0xCBF2_9CE4_8422_2325, |hash: u64, n| {
        let hash = (hash ^ u64::from(n)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        hash ^ (hash >> 29)
    })
}

/// Whether a box is hidden now, if the engine says `hidden`. Whether it was kept, too.
fn settled(places: &[AtomicU64], ways: usize, mark: u64, frame: u32, hidden: bool) -> (bool, bool) {
    let first = mark as usize % (places.len() / ways) * ways;
    let together = &places[first..first + ways];
    let known = mark & 0xFFFF_FFFF_0000_0000;
    let own = together.iter().find(|place| {
        let was = place.load(Relaxed);
        was != 0 && was & 0xFFFF_FFFF_0000_0000 == known
    });
    if !hidden {
        // (0 is nobody's.)
        let since = |place: &&AtomicU64| match place.load(Relaxed) {
            0 => u32::MAX,
            was => (frame.wrapping_sub(was as u32) as i32).max(0) as u32,
        };
        if let Some(place) = own.or_else(|| together.iter().max_by_key(since)) {
            place.store(known | u64::from(frame), Relaxed);
        }
        return (false, false);
    }
    // (Another thread may be a frame ahead: what it has just seen is in sight, not out of it for ever.)
    let kept = own.is_some_and(|place| frame.wrapping_sub(place.load(Relaxed) as u32) as i32 <= KEPT as i32);
    (!kept, kept)
}

type Hidden = extern "system" fn(*const [u32; 4], *const [u32; 4], usize) -> u8;

/// In place of [`HIDDEN`] where [`ASKS`] call it.
extern "system" fn hidden(most: *const [u32; 4], least: *const [u32; 4], camera: usize) -> u8 {
    // SAFETY: the engine's function with its own arguments, and the two corners it has just written down for it.
    let (says, [a, b, c, _], [d, e, f, _]) = unsafe {
        let engines = std::mem::transmute::<usize, Hidden>(BASE.load(Relaxed) + HIDDEN);
        let corners = (most.read(), least.read());
        (engines(most, least, camera), corners.0, corners.1)
    };
    let (hidden, kept) = settled(&SEEN, WAYS, mark([a, b, c], [d, e, f]), crate::render::frames::now() as u32, says != 0);
    if kept {
        let n = KEEPS.fetch_add(1, Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::info!("the city's lamps: some that were hidden for a moment stayed lit, for the {n}. time");
        }
    }
    u8::from(hidden)
}

/// Redirects all four questions, or none of them. Whether they are in.
///
/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
unsafe fn put(base: usize) -> Result<bool, String> {
    if !super::image::matches(base, HIDDEN, &HIDDEN_IS) {
        tracing::warn!("the engine: {WHAT}: left out: other code at +{HIDDEN:#x}");
        return Ok(false);
    }
    let asks = ASKS;
    let places: Vec<(usize, &[u8])> = asks.iter().map(|(at, named)| (*at, &named[..])).collect();
    BASE.store(base, Relaxed);
    let write = |n: usize| {
        let (at, named) = &asks[n];
        // SAFETY: nothing runs; ours takes and gives what the function the call named does.
        unsafe { larp_loader::call_site(base + at, named, hidden as *const () as usize) }.map_err(|e| e.to_string())
    };
    // SAFETY: by contract; `write` changes the bytes of its place alone.
    unsafe { super::all_or_none(base, WHAT, &places, write) }
}

/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if !super::enabled(SWITCH) {
        tracing::info!("the engine: {WHAT}: left as the game has it ({SWITCH})");
        return Ok(());
    }
    // SAFETY: by contract.
    if unsafe { put(base) }? {
        tracing::info!("the engine: {WHAT}: in place ({SWITCH})");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calls_go_to_the_question() {
        for (at, call) in ASKS {
            let away = i32::from_le_bytes([call[1], call[2], call[3], call[4]]);
            assert_eq!((call[0], (at + 5).wrapping_add_signed(away as isize)), (0xE8, HIDDEN), "+{at:#x}");
        }
    }

    #[test]
    fn hidden_for_a_moment_is_not_hidden() {
        let places = [const { AtomicU64::new(0) }; 8];
        let (one, other) = (mark([1, 2, 3], [0, 0, 0]), mark([1, 2, 4], [0, 0, 0]));
        assert_ne!(one >> 32, other >> 32);
        assert_eq!(settled(&places, 1, one, 100, true), (true, false), "never in sight");
        assert_eq!(settled(&places, 1, one, 101, false), (false, false));
        assert_eq!(settled(&places, 1, one, 102, true), (false, true));
        assert_eq!(settled(&places, 1, one, 100, true), (false, true), "seen by a thread that is a frame ahead");
        assert_eq!(settled(&places, 1, one, 101 + KEPT, true), (false, true));
        assert_eq!(settled(&places, 1, one, 102 + KEPT, true), (true, false), "hidden for good");
        let same_place = (other & !7) | (one & 7);
        assert_eq!(settled(&places, 1, same_place, 102, true), (true, false), "another box's place");
    }

    /// Boxes that fall together do not take each other's place, up to four of them; a fifth takes that of the one out of sight the longest.
    #[test]
    fn boxes_that_fall_together_are_all_known() {
        let boxes: [u64; 5] = std::array::from_fn(|n| (n as u64 + 1) << 32 | 5);
        for (ways, kept) in [(1, 1), (WAYS, 4)] {
            let places = [const { AtomicU64::new(0) }; 16];
            for frame in 100..110 {
                boxes[..4].iter().for_each(|&b| assert_eq!(settled(&places, ways, b, frame, false), (false, false)));
            }
            assert_eq!(boxes[..4].iter().filter(|&&b| settled(&places, ways, b, 110, true).1).count(), kept, "{ways}");
        }
        let places = [const { AtomicU64::new(0) }; 16];
        for (n, &b) in boxes.iter().enumerate() {
            settled(&places, WAYS, b, 100 + n as u32, false);
        }
        assert_eq!(boxes.map(|b| settled(&places, WAYS, b, 105, true).1), [false, true, true, true, true]);
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_program_has_this_code() {
        let laid = crate::engine::program_tests::lay_out();
        // SAFETY: the program of this build, of which nothing ever runs.
        assert_eq!(unsafe { put(laid.base) }, Ok(true));
    }
}
