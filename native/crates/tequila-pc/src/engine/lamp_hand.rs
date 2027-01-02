//! The city's lamps are handed to the card once their lists are finished. Only with `LARP_LAMP_HAND=1`: the cause is not confirmed, and the threads
//! involved can wait, each wait [`LONGEST`] at the most.
//!
//! The lamps in sight (see `hidden_lamps`) are written down for the card by several jobs (+0x35d16c0 one kind, +0x35d1720 the other, in parts), which
//! count them in 16 numbers (+0x8d33820). A last job holds those against the room there is (+0x35d1840), and another thread hands them over by those
//! numbers (+0x35cded0). Numbers and room are set anew once a frame (+0xb68f20).
//!
//! In recordings of play all of those lamps are gone for one frame, nine times in 169 frames, while the lists the jobs read are whole. A guess: now and
//! then they are handed over while the numbers are set anew, for this frame or already the next, and nothing keeps the two threads apart.
//!
//! With the switch, setting anew and handing over wait for one another, and a hand-over that finds the lists begun but not finished waits for the last
//! job. Then each goes on as the game would. If the last job does not come in time, nobody waits for it again until it does. Nothing of the game's data
//! is written. Lamps missing from finished lists are left alone, and the log says so with all that is known: then the guess was wrong.
//!
//! From Cobalt 1.0.0, by way of bloody-native (https://git.gtahub.st/bloodyguy/bloody-native, GPL-3.0-or-later).
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::{AcqRel, Acquire, Relaxed, Release}};
use std::time::{Duration, Instant};

const SWITCH: &str = "LARP_LAMP_HAND";
const WHAT: &str = "the city's lamps handed over once their lists are finished";

/// The question the hand-over begins with: are there such lamps at all? And where it asks.
const WANTED: usize = 0x82_C660;
const HANDS: (usize, [u8; 5]) = (0x35C_DEDB, [0xE8, 0x80, 0xE7, 0x25, 0xFD]);
/// The whole hand-over, and who calls it.
const HAND: usize = 0x35C_DED0;
const HANDED: (usize, [u8; 5]) = (0x15B_675C, [0xE8, 0x6F, 0x77, 0x01, 0x02]);
/// Numbers and room are set anew, and who calls it.
const ANEW: usize = 0xB6_8F20;
const ANEWS: (usize, [u8; 5]) = (0xB6_8F14, [0xE8, 0x07, 0, 0, 0]);
/// The last job, and who calls it.
const LAST: usize = 0x35D_1840;
const LASTS: (usize, [u8; 5]) = (0x3D9_6694, [0xE8, 0xA7, 0xB1, 0x83, 0xFF]);
/// The job for the second list, one a frame, and who calls it.
const JOB: usize = 0x35D_16C0;
const JOBS: (usize, [u8; 5]) = (0x3D9_6574, [0xE8, 0x47, 0xB1, 0x83, 0xFF]);
/// What the jobs have written, by kind and shape.
const WRITTEN: usize = 0x8D3_3820;
/// How long the first two lists are.
const LISTS: [usize; 2] = [0x898_228C, 0x8AB_AA94];

/// So long is waited at the most.
const LONGEST: Duration = Duration::from_millis(4);

static BASE: AtomicUsize = AtomicUsize::new(0);
/// How often the lists were begun, and which of those is finished.
static BEGUN: AtomicU64 = AtomicU64::new(0);
static FINISHED: AtomicU64 = AtomicU64::new(0);
/// The last job came since somebody waited for it in vain.
static COMES: AtomicBool = AtomicBool::new(true);
/// Somebody hands the lists over, or sets them anew.
static BUSY: AtomicBool = AtomicBool::new(false);
/// How often the one gave up waiting for the other.
static GAVE_UP: AtomicU64 = AtomicU64::new(0);
/// Whether there were to be lamps at the last hand-over.
static WERE_WANTED: AtomicBool = AtomicBool::new(false);
/// How many lamps were handed over last.
static BEFORE: AtomicU32 = AtomicU32::new(0);
/// The lists as the last job for the second one found them.
static FOUND: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// How often the log was told of a hand-over.
static TIMES: AtomicU64 = AtomicU64::new(0);

/// Next to nothing against what there was.
fn missing(now: u32, before: u32) -> bool {
    before >= 40 && now < before / 8
}

fn number(at: usize) -> u32 {
    // SAFETY: an aligned number in the data of the program that is mapped there; the engine's jobs change it as one, too.
    unsafe { &*((BASE.load(Relaxed) + at) as *const AtomicU32) }.load(Relaxed)
}

fn written() -> u32 {
    (0..16).fold(0, |sum, i| sum.saturating_add(number(WRITTEN + 4 * i)))
}

extern "system" fn job() {
    FOUND.iter().zip(LISTS).for_each(|(f, at)| f.store(number(at), Relaxed));
    // SAFETY: the engine's function, which takes nothing, where the engine calls it.
    unsafe { std::mem::transmute::<usize, extern "system" fn()>(BASE.load(Relaxed) + JOB)() }
}

/// Waits until `done`, but not for longer than [`LONGEST`]: whether it was.
fn wait(mut done: impl FnMut() -> bool) -> bool {
    let mut since = None;
    while !done() {
        if since.get_or_insert_with(Instant::now).elapsed() >= LONGEST {
            return false;
        }
        std::thread::yield_now();
    }
    true
}

/// Runs one of the engine's functions, and `then`, with the lists to itself (without, if they are not free in time).
fn alone(function: usize, then: impl FnOnce()) {
    let ours = wait(|| BUSY.compare_exchange(false, true, AcqRel, Relaxed).is_ok());
    if !ours {
        GAVE_UP.fetch_add(1, Relaxed);
    }
    // SAFETY: a function of the engine's, which takes nothing, where the engine calls it.
    unsafe { std::mem::transmute::<usize, extern "system" fn()>(BASE.load(Relaxed) + function)() };
    then();
    if ours {
        BUSY.store(false, Release);
    }
}

extern "system" fn hand() {
    alone(HAND, || ());
}

extern "system" fn anew() {
    // (Told before anybody else comes in: from here on the lists are not whole.)
    alone(ANEW, || _ = BEGUN.fetch_add(1, Release));
}

extern "system" fn last() {
    // SAFETY: the engine's function, which takes nothing, where the engine calls it.
    unsafe { std::mem::transmute::<usize, extern "system" fn()>(BASE.load(Relaxed) + LAST)() };
    FINISHED.store(BEGUN.load(Acquire), Release);
    COMES.store(true, Relaxed);
}

extern "system" fn hands() -> u8 {
    // SAFETY: the engine's function, which takes nothing and gives a yes or no, where the engine calls it.
    let wanted = unsafe { std::mem::transmute::<usize, extern "system" fn() -> u8>(BASE.load(Relaxed) + WANTED)() };
    let were = WERE_WANTED.swap(wanted != 0, Relaxed);
    let before = BEFORE.load(Relaxed);
    let whole = || FINISHED.load(Acquire) == BEGUN.load(Acquire);
    let (first, begun) = (written(), !whole());
    let mut waited = Duration::ZERO;
    if wanted != 0 && begun && before >= 40 && COMES.load(Relaxed) {
        let since = Instant::now();
        if !wait(whole) {
            COMES.store(false, Relaxed);
        }
        waited = since.elapsed();
    }
    let now = written();
    if wanted != 0 {
        BEFORE.store(now, Relaxed);
    }
    if (wanted != 0 && missing(first, before)) || !waited.is_zero() || (wanted == 0 && were && before >= 40) {
        let n = TIMES.fetch_add(1, Relaxed) + 1;
        if n <= 60 || n.is_power_of_two() {
            let (found, lists) = (FOUND.each_ref().map(|f| f.load(Relaxed)), LISTS.map(number));
            tracing::info!(
                before, first, now, wanted, begun, waited_us = waited.as_micros() as u64, gave_up = GAVE_UP.load(Relaxed), ?found, ?lists, frame = crate::render::frames::now(),
                "the city's lamps were missing or waited for as they were handed to the card, for the {n}. time"
            );
        }
    }
    wanted
}

/// Redirects all five calls, or none of them. Whether they are in.
///
/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
unsafe fn put(base: usize) -> Result<bool, String> {
    let sites = [(HANDS, hands as *const () as usize), (LASTS, last as *const () as usize), (JOBS, job as *const () as usize), (ANEWS, anew as *const () as usize), (HANDED, hand as *const () as usize)];
    let places: Vec<(usize, &[u8])> = sites.iter().map(|((at, named), _)| (*at, &named[..])).collect();
    BASE.store(base, Relaxed);
    let write = |n: usize| {
        let ((at, named), ours) = &sites[n];
        // SAFETY: nothing runs; each of ours takes and gives what the function the call named does.
        unsafe { larp_loader::call_site(base + at, named, *ours) }.map_err(|e| e.to_string())
    };
    // SAFETY: by contract; `write` changes the bytes of its place alone.
    unsafe { super::all_or_none(base, WHAT, &places, write) }
}

/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if !larp_core::switch::on(SWITCH) {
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
    fn the_calls_go_where_they_should() {
        for ((at, call), to) in [(HANDS, WANTED), (LASTS, LAST), (JOBS, JOB), (ANEWS, ANEW), (HANDED, HAND)] {
            let away = i32::from_le_bytes([call[1], call[2], call[3], call[4]]);
            assert_eq!((call[0], (at + 5).wrapping_add_signed(away as isize)), (0xE8, to), "+{at:#x}");
        }
    }

    #[test]
    fn nobody_waits_for_ever() {
        let since = Instant::now();
        assert!(!wait(|| false) && since.elapsed() >= LONGEST);
        let mut n = 0;
        assert!(wait(|| {
            n += 1;
            n > 3
        }));
    }

    #[test]
    fn few_lamps_are_none_that_are_missing() {
        assert_eq!([(0, 400), (49, 400), (50, 400), (0, 39), (0, 0), (500, 400)].map(|(now, before)| missing(now, before)), [true, true, false, false, false, false]);
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_program_has_this_code() {
        let laid = crate::engine::program_tests::lay_out();
        // SAFETY: the program of this build, of which nothing ever runs.
        assert_eq!(unsafe { put(laid.base) }, Ok(true));
    }
}
