//! `LARP_RT_DISTANT_FULL` (off unless `1`): the sun's shadows of far things by rays, for every pixel in every frame.
//!
//! The engine has two programs for each of the two kinds of tiles: one traces every pixel, the other one of each 2 x 2, another one with each frame,
//! and takes the rest from the frames before. In mode [`QUARTER_RATE`] some tiles get the first and the others the second. A shadow as thin as a
//! pixel or two is then found in one frame and missed in the next. Here all tiles get the first. The engine goes over four lists of tiles, and what it adds to the
//! number of the pass for two of them is the answer of [`CHOOSE`], whose only call this stands in for.
//!
//! The engine asks in every frame, so [`set_full`] counts from the next one on. The number changes only where all is as it is known: the mode, lists
//! of tiles, the four programs in their order, and both programs that trace every pixel ready to run. Else the engine's own answer stays. In any case
//! the log says which mode the engine runs in: it follows from the settings, and in the modes from 5 on this changes nothing.
//!
//! From larp-more-better (`apps/larp/src/native/rt_distant.rs`, GPL-3.0-or-later).
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, AtomicUsize, Ordering::*};

use super::image;
use crate::render::rt_distant::{State, program, request};
use crate::title::get;

/// `(mode, whether it goes by lists of tiles)`: which of a list's programs. Its only call.
const CHOOSE: usize = 0x328_3FC0;
const CHOOSE_CALL: (usize, [u8; 5]) = (0x15C_D1CB, [0xe8, 0xf0, 0x6d, 0xcb, 0x01]);
/// The shadows' own object, which the function with the call is given, and the lists of tiles.
const MANAGER: usize = 0x8FD_C570;
const TILE_LISTS: usize = 0x8D7_AAD0;

/// Of the shadows' object: the mode, the effect and the number of the technique for tiles.
const MODE_AT: usize = 0x8;
const EFFECT: usize = 0x240;
const TECHNIQUE: usize = 0x309;
/// Of an effect: its programs, techniques and passes.
const EFFECT_TABLES: [usize; 3] = [0xC60, 0xC68, 0xC70];
/// Of a pass: how large it is, and where the number of its program stands.
const PASS_BYTES: usize = 24;
const PASS_PROGRAM: usize = 5;
/// Of a program: what the engine has made of it, and the pipeline object.
const PROGRAM_BITS: usize = 0x50;
const PROGRAM_OBJECT: usize = 0x120;
/// Of the lists of tiles: whether there are any.
const TILES_LIVE: usize = 0x108;

/// What must be there as well: how the function with the call reads all of the above, and what [`CHOOSE`] does.
const GUARDS: &[(usize, &[u8])] = &[
    (CHOOSE, &[0x31, 0xc0, 0x83, 0xf9, 0x05, 0x0f, 0x9c, 0xc0, 0x0f, 0x9c, 0x02, 0x8d, 0x44, 0x81, 0xfb, 0xc3]),
    // The function is called with the shadows' object, and keeps it in rsi.
    (0x15C_CD6F, &[0x48, 0x8b, 0x0d, 0xfa, 0xf7, 0xa0, 0x07, 0xe8, 0x45, 0x00, 0x00, 0x00]),
    (
        0x15C_CDC0,
        &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x78, 0x8a, 0x59, 0x1c, 0x48, 0x89, 0xce],
    ),
    // The mode is what it asks with.
    (0x15C_D1BF, &[0x44, 0x8b, 0x7e, 0x08, 0x48, 0x8d, 0x54, 0x24, 0x3f, 0x44, 0x89, 0xf9]),
    // It keeps the answer, and looks for the lists of tiles.
    (
        0x15C_D1D0,
        &[
            0x89, 0x44, 0x24, 0x40, 0x48, 0x8b, 0x05, 0xf5, 0xd8, 0x7a, 0x07, 0x89, 0x6c, 0x24, 0x6c, 0x48, 0x85, 0xc0, 0x0f, 0x84, 0xca, 0x02, 0x00, 0x00,
            0x80, 0xb8, 0x08, 0x01, 0x00, 0x00, 0x01,
        ],
    ),
    // Four turns: passes 0, answer, 2 and 2 + answer, over the lists 19, 18, 21 and 20.
    (0x15C_D248, &[0xbb, 0x0f, 0x09, 0x00, 0x00]),
    (
        0x15C_D264,
        &[
            0x44, 0x89, 0xf0, 0x83, 0xe0, 0x01, 0x41, 0x89, 0xc5, 0x83, 0xf0, 0x13, 0x41, 0xf7, 0xdd, 0x44, 0x23, 0x6c, 0x24, 0x40, 0x89, 0x44, 0x24, 0x38,
            0x41, 0x83, 0xfe, 0x01, 0x74, 0x18, 0x83, 0xc0, 0x02, 0x41, 0x83, 0xc5, 0x02, 0x89, 0x44, 0x24, 0x38, 0xeb, 0x0b, 0xc7, 0x44, 0x24, 0x38, 0x13,
            0x00, 0x00, 0x00, 0x45, 0x31, 0xed,
        ],
    ),
    // From the technique to the program of a pass.
    (
        0x15C_D2D9,
        &[
            0x48, 0x8b, 0x86, 0x40, 0x02, 0x00, 0x00, 0x0f, 0xb6, 0x8e, 0x09, 0x03, 0x00, 0x00, 0x48, 0x8b, 0x90, 0x68, 0x0c, 0x00, 0x00, 0x4c, 0x8b, 0x80,
            0x70, 0x0c, 0x00, 0x00, 0xc4, 0xe2, 0x60, 0xf7, 0x0c, 0x8a, 0x44, 0x01, 0xe9, 0x48, 0x8d, 0x0c, 0x49, 0x49, 0x8d, 0x0c, 0xc8, 0x48, 0x89, 0x8f,
            0x98, 0x22, 0x01, 0x00, 0x48, 0x8b, 0x80, 0x60, 0x0c, 0x00, 0x00, 0x0f, 0xb6, 0x49, 0x05,
        ],
    ),
];

const QUARTER_RATE: i32 = 2;
const QUARTER_RATE_ANSWER: u32 = 1;
const FULL_RATE_ANSWER: u32 = 0;
/// The programs of the technique's four passes; those of these two trace every pixel.
const PROGRAMS: [u64; 4] = [0xa1b2_0bc4_7e3c_9597, 0x1782_9ac7_1aab_4e8d, 0xe8c9_6235_8d86_2e3f, 0xafee_a48b_bb99_13ad];
const FULL_RATE_PASSES: [usize; 2] = [0, 2];

static BASE: AtomicUsize = AtomicUsize::new(0);
/// What `LARP_RT_DISTANT_FULL` says.
static ASKED: AtomicBool = AtomicBool::new(false);
/// What was said while the game runs, which goes before it: [`UNSAID`], or 0 or 1.
static SAID_SINCE: AtomicU8 = AtomicU8::new(UNSAID);
const UNSAID: u8 = 2;
/// The mode the engine asked with last.
static MODE: AtomicI32 = AtomicI32::new(i32::MIN);
/// What was said last.
static SAID: Mutex<Option<(Choice, Option<[u64; 4]>)>> = Mutex::new(None);
static LINES: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    /// Every pixel.
    Full,
    // For the others the engine's own answer stays.
    Off,
    NotQuarterRate,
    NotTiled,
    OtherPrograms,
    Making,
    Failed,
    LeftOut,
}

fn choose(mode: i32, answer: u32, tiled: bool, programs: Option<[u64; 4]>, full: bool, request: impl Fn(u64) -> State) -> Choice {
    if !full {
        return Choice::Off;
    }
    if mode != QUARTER_RATE || answer != QUARTER_RATE_ANSWER {
        return Choice::NotQuarterRate;
    }
    if !tiled {
        return Choice::NotTiled;
    }
    if programs != Some(PROGRAMS) {
        return Choice::OtherPrograms;
    }
    // (Both are asked for in the first frame that wants them.)
    let states = FULL_RATE_PASSES.map(|pass| request(PROGRAMS[pass]));
    if states.contains(&State::LeftOut) {
        Choice::LeftOut
    } else if states.contains(&State::Failed) {
        Choice::Failed
    } else if states.contains(&State::Making) {
        Choice::Making
    } else {
        Choice::Full
    }
}

/// # Safety
/// `lists` is 0 or the engine's lists of tiles.
unsafe fn tiled(lists: usize) -> bool {
    // SAFETY: by contract.
    lists != 0 && unsafe { get::<u8>(lists + TILES_LIVE) } == 1
}

/// The pipeline objects of the four passes the engine goes through next.
///
/// # Safety
/// `manager` is 0 or the shadows' object, while the engine records its passes in this mode.
unsafe fn objects(manager: usize, mode: i32) -> Option<[usize; 4]> {
    // SAFETY: by contract; read as the engine reads them right after its question ([`GUARDS`]), and as the recorder does at a dispatch.
    unsafe {
        if manager == 0 || get::<i32>(manager + MODE_AT) != mode {
            return None;
        }
        let effect = get::<usize>(manager + EFFECT);
        let technique = get::<u8>(manager + TECHNIQUE);
        if effect == 0 || technique == 0xff {
            return None;
        }
        let tables = EFFECT_TABLES.map(|at| get::<usize>(effect + at));
        if tables.contains(&0) {
            return None;
        }
        let [programs, techniques, passes] = tables;
        let packed = get::<u32>(techniques + 4 * usize::from(technique));
        if packed >> 24 < PROGRAMS.len() as u32 {
            return None;
        }
        let first = passes + PASS_BYTES * (packed >> 15 & 0x1ff) as usize;
        let mut found = [0; 4];
        for (i, object) in found.iter_mut().enumerate() {
            let program = get::<usize>(programs + 8 * usize::from(get::<u8>(first + PASS_BYTES * i + PASS_PROGRAM)));
            // (A program whose pipeline the engine has not made yet has another number in the object's place.)
            if program == 0 || get::<u64>(program + PROGRAM_BITS) >> 56 & 3 == 2 {
                return None;
            }
            *object = get(program + PROGRAM_OBJECT);
            if *object == 0 {
                return None;
            }
        }
        Some(found)
    }
}

/// Whether there is still room in the log for a line of ours.
fn may_say() -> bool {
    const MOST: u32 = 200;
    LINES.load(Relaxed) < MOST && LINES.fetch_add(1, Relaxed) < MOST
}

fn say(choice: Choice, programs: Option<[u64; 4]>) {
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    // (While it is off from the start there is nothing to say.)
    if *said == Some((choice, programs)) || said.is_none() && choice == Choice::Off {
        return;
    }
    *said = Some((choice, programs));
    drop(said);
    if !may_say() {
        return;
    }
    let why = match choice {
        Choice::Full => return tracing::info!("ray tracing: the sun's far shadows: every pixel in every frame"),
        Choice::Off => "it is switched off",
        Choice::NotQuarterRate => "the engine's mode is another one",
        Choice::NotTiled => "there are no lists of tiles",
        Choice::OtherPrograms => {
            let names = programs.map(|all| all.map(|hash| format!("{hash:016x}")).join(", "));
            tracing::warn!("ray tracing: the sun's far shadows stay as the engine has them: other programs ({})", names.as_deref().unwrap_or("not all are there"));
            return;
        }
        Choice::Making => "the programs for every pixel are still being made",
        Choice::Failed => "a program for every pixel cannot be made",
        Choice::LeftOut => "the player leaves them out",
    };
    tracing::info!("ray tracing: the sun's far shadows stay as the engine has them: {why}");
}

fn say_mode(mode: i32, answer: u32) {
    if MODE.swap(mode, Relaxed) == mode || !may_say() {
        return;
    }
    let rate = if mode == QUARTER_RATE { "one pixel of four in a frame" } else { "not the one that traces one pixel of four, so LARP_RT_DISTANT_FULL changes nothing" };
    tracing::info!("ray tracing: the sun's far shadows run in the engine's mode {mode} (answer {answer}): {rate}");
}

/// In place of the engine's call of [`CHOOSE`].
///
/// # Safety
/// Called there alone, in the program [`install`] was given.
unsafe extern "system" fn chosen(mode: i32, by_tiles: *mut u8) -> u32 {
    // SAFETY: the function whose call came here, with its own arguments; then the engine's variables, which it reads next itself.
    unsafe {
        let base = BASE.load(Acquire);
        let engines: unsafe extern "system" fn(i32, *mut u8) -> u32 = std::mem::transmute(base + CHOOSE);
        let answer = engines(mode, by_tiles);
        say_mode(mode, answer);
        let full = full(ASKED.load(Relaxed), SAID_SINCE.load(Relaxed));
        let (mut tiles, mut programs) = (false, None);
        if full && mode == QUARTER_RATE {
            tiles = tiled(get(base + TILE_LISTS));
            if tiles && let Some(objects) = objects(get(base + MANAGER), mode) {
                if let [Some(a), Some(b), Some(c), Some(d)] = objects.map(|object| program(object)) {
                    programs = Some([a, b, c, d]);
                }
            }
        }
        let choice = choose(mode, answer, tiles, programs, full, request);
        say(choice, programs);
        if choice == Choice::Full { FULL_RATE_ANSWER } else { answer }
    }
}

/// Every pixel, or as the engine has it, from the next frame on. None: as `LARP_RT_DISTANT_FULL` says. (At any time, before [`install`] too, and as
/// often as one likes.)
pub(crate) fn set_full(on: Option<bool>) {
    SAID_SINCE.store(on.map_or(UNSAID, u8::from), Relaxed);
}

fn full(asked: bool, since: u8) -> bool {
    if since == UNSAID { asked } else { since == 1 }
}

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(hash: &str, base: usize) {
    if hash != image::BUILD {
        return;
    }
    let (at, call) = CHOOSE_CALL;
    let mut places = GUARDS.iter().copied().chain([(at, &call[..])]);
    if let Some((rva, _)) = places.find(|(rva, code)| !image::matches(base, *rva, code)) {
        tracing::warn!("ray tracing: the sun's far shadows stay as the engine has them, other code at title+{rva:#x}");
        return;
    }
    BASE.store(base, Release);
    let asked = larp_core::switch::on("LARP_RT_DISTANT_FULL");
    ASKED.store(asked, Relaxed);
    // SAFETY: by contract; `chosen` takes what the function it stands in for takes.
    if let Err(why) = unsafe { larp_loader::call_site(base + at, &call, chosen as *const () as usize) } {
        tracing::warn!("ray tracing: the sun's far shadows stay as the engine has them, title+{at:#x}: {why}");
        return;
    }
    tracing::info!("ray tracing: the sun's far shadows can be traced for every pixel (LARP_RT_DISTANT_FULL): {}", if asked { "on" } else { "off" });
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: fn(u64) -> State = |_| State::Ready;

    /// Where the 32-bit displacement at `field` of `place` leads to; `end`: how far the instruction goes.
    fn leads(place: usize, field: usize, end: usize) -> usize {
        let code = GUARDS.iter().find(|(rva, _)| *rva == place).unwrap().1;
        (place + end).wrapping_add_signed(i32::from_le_bytes(code[field..field + 4].try_into().unwrap()) as isize)
    }

    #[test]
    fn the_places_are_those_the_engines_code_names() {
        let (at, call) = CHOOSE_CALL;
        assert_eq!(call[0], 0xe8);
        assert_eq!((at + 5).wrapping_add_signed(i32::from_le_bytes(call[1..].try_into().unwrap()) as isize), CHOOSE);
        assert_eq!(leads(0x15C_CD6F, 3, 7), MANAGER);
        assert_eq!(leads(0x15C_CD6F, 8, 12), 0x15C_CDC0);
        assert_eq!(leads(0x15C_D1D0, 7, 11), TILE_LISTS);
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_program_has_all_of_it() {
        let laid = super::super::program_tests::lay_out();
        let (at, call) = CHOOSE_CALL;
        for (rva, code) in GUARDS.iter().copied().chain([(at, &call[..])]) {
            assert!(image::matches(laid.base, rva, code), "title+{rva:#x}");
        }
    }

    #[test]
    fn only_a_known_quarter_rate_becomes_the_full_rate() {
        let programs = Some(PROGRAMS);
        let choice = |mode, answer, tiled, programs| choose(mode, answer, tiled, programs, true, READY);
        assert_eq!(choice(2, 1, true, programs), Choice::Full);
        for (mode, answer) in [(0, u32::MAX), (1, 0), (2, 0), (3, 2), (4, 3), (5, 0), (6, 1), (7, 2)] {
            assert_eq!(choice(mode, answer, true, programs), Choice::NotQuarterRate, "{mode}");
        }
        assert_eq!(choice(2, 1, false, programs), Choice::NotTiled);
        assert_eq!(choice(2, 1, true, None), Choice::OtherPrograms);
        for (a, b) in [(0, 1), (0, 2), (2, 3)] {
            let mut swapped = PROGRAMS;
            swapped.swap(a, b);
            assert_eq!(choice(2, 1, true, Some(swapped)), Choice::OtherPrograms);
        }
    }

    #[test]
    fn what_is_said_while_the_game_runs_goes_before_the_variable() {
        for asked in [false, true] {
            let now = || full(asked, SAID_SINCE.load(Relaxed));
            assert_eq!(now(), asked);
            for on in [true, false] {
                set_full(Some(on));
                assert_eq!(now(), on);
            }
            set_full(None);
            assert_eq!(now(), asked);
        }
    }

    #[test]
    fn both_programs_are_asked_for_and_nothing_is_while_it_is_off() {
        let asked = std::cell::RefCell::new(Vec::new());
        let choice = |programs, full| {
            choose(2, 1, true, programs, full, |hash| {
                asked.borrow_mut().push(hash);
                State::Making
            })
        };
        assert_eq!(choice(Some(PROGRAMS), true), Choice::Making);
        assert_eq!(*asked.borrow(), [PROGRAMS[0], PROGRAMS[2]]);
        asked.borrow_mut().clear();
        assert_eq!(choice(None, true), Choice::OtherPrograms);
        assert_eq!(choice(Some(PROGRAMS), false), Choice::Off);
        assert!(asked.borrow().is_empty());
    }

    #[test]
    fn it_waits_until_both_are_there() {
        use State::*;
        for (states, expected) in [
            ([Ready, Ready], Choice::Full),
            ([Making, Ready], Choice::Making),
            ([Ready, Making], Choice::Making),
            ([Failed, Ready], Choice::Failed),
            ([Making, Failed], Choice::Failed),
            ([LeftOut, LeftOut], Choice::LeftOut),
        ] {
            let state = |hash| if hash == PROGRAMS[0] { states[0] } else { states[1] };
            assert_eq!(choose(2, 1, true, Some(PROGRAMS), true, state), expected, "{states:?}");
        }
    }

    struct Memory(Vec<u64>);

    impl Memory {
        fn new() -> Self {
            Self(vec![0; 0x200])
        }

        fn at(&self) -> usize {
            self.0.as_ptr() as usize
        }

        fn put<T: Copy>(&mut self, at: usize, value: T) {
            assert!(at + size_of::<T>() <= self.0.len() * 8);
            // SAFETY: inside, as just looked at.
            unsafe { self.0.as_mut_ptr().cast::<u8>().add(at).cast::<T>().write_unaligned(value) };
        }
    }

    #[test]
    fn the_passes_are_found_as_the_engine_finds_them() {
        let mut programs: [Memory; 4] = std::array::from_fn(|_| Memory::new());
        let [mut manager, mut effect, mut techniques, mut passes, mut table] = std::array::from_fn(|_| Memory::new());
        for (i, program) in programs.iter_mut().enumerate() {
            program.put(PROGRAM_OBJECT, 0x1000 * (i + 1));
            passes.put(PASS_BYTES * (6 + i) + PASS_PROGRAM, 9 - i as u8);
            table.put(8 * (9 - i), program.at());
        }
        techniques.put(4 * 3, 4u32 << 24 | 6 << 15 | 0x7fff);
        effect.put(0xC60, table.at());
        effect.put(0xC68, techniques.at());
        effect.put(0xC70, passes.at());
        manager.put(MODE_AT, 2i32);
        manager.put(EFFECT, effect.at());
        manager.put(TECHNIQUE, 3u8);
        let all = Some([0x1000, 0x2000, 0x3000, 0x4000]);
        // SAFETY: laid out just now.
        let found = |manager: &Memory, mode| unsafe { objects(manager.at(), mode) };
        assert_eq!(found(&manager, 2), all);
        assert_eq!(found(&manager, 1), None);
        // SAFETY: nothing is read there.
        assert_eq!(unsafe { objects(0, 2) }, None);
        for (at, there) in [(0xC60, table.at()), (0xC68, techniques.at()), (0xC70, passes.at())] {
            effect.put(at, 0usize);
            assert_eq!(found(&manager, 2), None, "{at:#x}");
            effect.put(at, there);
        }
        manager.put(TECHNIQUE, 0xffu8);
        assert_eq!(found(&manager, 2), None);
        manager.put(TECHNIQUE, 3u8);
        techniques.put(4 * 3, 3u32 << 24 | 6 << 15);
        assert_eq!(found(&manager, 2), None);
        techniques.put(4 * 3, 4u32 << 24 | 6 << 15);
        programs[2].put(PROGRAM_BITS, 2u64 << 56);
        assert_eq!(found(&manager, 2), None);
        programs[2].put(PROGRAM_BITS, 1u64 << 56);
        assert_eq!(found(&manager, 2), all);
        programs[1].put(PROGRAM_OBJECT, 0usize);
        assert_eq!(found(&manager, 2), None);
    }

    #[test]
    fn only_live_lists_count() {
        let mut lists = Memory::new();
        // SAFETY: nothing is read at 0, and the other is laid out here.
        let live = |at| unsafe { tiled(at) };
        assert!(!live(0) && !live(lists.at()));
        lists.put(TILES_LIVE, 1u8);
        assert!(live(lists.at()));
    }
}
