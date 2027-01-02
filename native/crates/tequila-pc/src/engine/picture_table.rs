//! The picture is not set up from a table of light that is half made. `LARP_PICTURE_TABLE=0` leaves it as the game has it.
//!
//! What a frame is to look like is in one table of numbers (title+0xab48d40, 0x16c0 bytes). Two jobs make it anew for every frame: the first writes what
//! the hour, the weather and the place ask for (+0x5dcc20), the second lays over it what changes it for a while (+0x494c90). A copy of the finished
//! table is made for the frame that is drawn (+0x229b00).
//!
//! The job that sets up the last step over the picture (+0x162dda0: bloom, the curve, and how much darker and brighter parts of the picture are made
//! than they are) reads the table itself, in 156 places, and does not say that it does. Nothing makes it wait, and between the two jobs it takes numbers
//! of a half made table: for one frame dark parts are brighter and bright ones darker, over the whole picture.
//!
//! Its 156 reads go to a table of ours, which is filled from the finished copy right before the first of them. That one is a frame older at most.
//!
//! The color filter (`color_filter`) is not lost by this: it changes the color temperature and tint (+0x11c4 and +0x11cc in the table), which this job
//! does not read. The function that does read them still reads the engine's own table.
//!
//! From Cobalt 1.0.0, by way of bloody-native (https://git.gtahub.st/bloodyguy/bloody-native, GPL-3.0-or-later).
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

const SWITCH: &str = "LARP_PICTURE_TABLE";
const WHAT: &str = "the picture set up from the finished table of light";

/// The table, the finished copy, and how many bytes that has.
const TABLE: usize = 0xAB4_8D40;
const COPY: usize = 0xAB4_A400;
const SIZE: usize = 0x16C0;
/// The last call before the first of the reads: every way to them leads over it.
const CALL: (usize, [u8; 5]) = (0x162_EF8D, [0xE8, 0x8E, 0xCE, 0x2B, 0x01]);
const CALLS: usize = 0x28E_BE20;
/// How much deeper the dark is than its surroundings, and how much brighter the light: what one sees of it.
const SEEN: [usize; 2] = [810, 811];

static BASE: AtomicUsize = AtomicUsize::new(0);
static OURS: AtomicUsize = AtomicUsize::new(0);
static ENGINES: AtomicUsize = AtomicUsize::new(0);
/// How often the table was filled, and how often the engine's own was another than the finished one in what one sees.
static FILLED: AtomicU64 = AtomicU64::new(0);
static HALF_MADE: AtomicU64 = AtomicU64::new(0);

fn differ(a: f32, b: f32) -> bool {
    (a - b).abs() > 0.01 * a.abs().max(b.abs()).max(1e-3)
}

extern "system" fn fill() {
    let (base, ours) = (BASE.load(Relaxed), OURS.load(Relaxed));
    // SAFETY: the engine's two tables, which are there as long as the program, and ours, of the same size. (Somebody may be writing the first one: that
    // is what this is about. Its bytes are numbers whatever they are.)
    unsafe {
        let at = |table: usize, i: usize| ((base + table + 4 * i) as *const f32).read_volatile();
        // (Before the first frame was handed over nothing is in the copy.)
        let empty = (0..16).chain(SEEN).all(|i| at(COPY, i).to_bits() == 0);
        let n = FILLED.fetch_add(1, Relaxed) + 1;
        if !empty && SEEN.iter().any(|&i| differ(at(TABLE, i), at(COPY, i))) {
            let half = HALF_MADE.fetch_add(1, Relaxed) + 1;
            if half <= 20 || half.is_power_of_two() {
                let [a, b] = SEEN.map(|i| (at(TABLE, i), at(COPY, i)));
                tracing::info!("the picture's numbers: another table than the finished one, for the {half}. time of {n}: {} for {}, {} for {}", a.0, a.1, b.0, b.1);
            }
        }
        let from = if empty { TABLE } else { COPY };
        std::ptr::copy_nonoverlapping((base + from) as *const u8, ours as *mut u8, SIZE);
    }
}

/// In place of [`CALL`]: ours is filled, and it goes on to the function the call named with what that was given (RCX and XMM1).
#[unsafe(naked)]
extern "system" fn call() {
    core::arch::naked_asm!(
        "push rcx",
        "sub rsp, 0x30",
        "vmovups [rsp + 0x20], xmm1",
        "call {fill}",
        "vmovups xmm1, [rsp + 0x20]",
        "add rsp, 0x30",
        "pop rcx",
        "jmp qword ptr [rip + {engines}]",
        fill = sym fill,
        engines = sym ENGINES
    )
}

/// One of [`READS`]: where the instruction is, at which of its bytes the distance stands, how long it is, and where in the table it reads.
type Read = (usize, usize, usize, usize);

/// The distance that leads the instruction of `read` to its number in a table at `table`.
fn distance(&(at, _, long, offset): &Read, base: usize, table: usize) -> Option<[u8; 4]> {
    let from = (base + at + long) as i64;
    i32::try_from((table + offset) as i64 - from).ok().map(i32::to_le_bytes)
}

/// Redirects the call and all the reads, or none of them. Whether they are in.
///
/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
unsafe fn put(base: usize) -> Result<bool, String> {
    let Ok(block) = larp_loader::near_data(base + CALL.0, SIZE + 64) else {
        tracing::warn!("the engine: {WHAT}: left out: no room for a table near the code");
        return Ok(false);
    };
    // (As the engine's lies: some reads want 16 bytes or more in one piece.)
    let ours = block.next_multiple_of(64) + TABLE % 64;
    let distances = |table: usize| READS.iter().map(|read| distance(read, base, table)).collect::<Option<Vec<_>>>();
    let (Some(was), Some(new)) = (distances(base + TABLE), distances(ours)) else {
        tracing::warn!("the engine: {WHAT}: left out: our table is out of the code's reach");
        return Ok(false);
    };
    let (at, named) = CALL;
    let places: Vec<(usize, &[u8])> =
        std::iter::once((at, &named[..])).chain(READS.iter().zip(&was).map(|(read, was)| (read.0 + read.1, &was[..]))).collect();
    BASE.store(base, Relaxed);
    OURS.store(ours, Relaxed);
    ENGINES.store(base + CALLS, Relaxed);
    let write = |n: usize| {
        let (rva, old) = places[n];
        let done = match n.checked_sub(1) {
            // SAFETY: nothing runs; ours goes on to the function the call named, and fills the table before anybody reads it.
            None => unsafe { larp_loader::call_site(base + rva, &named, call as *const () as usize) },
            // SAFETY: nothing runs; only the instruction's distance changes.
            Some(read) => unsafe { larp_loader::patch(base + rva, old, &new[read]) },
        };
        done.map_err(|e| e.to_string())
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

/// The reads of the table.
const READS: [Read; 156] = [
    (0x162EFA7, 4, 8, 0xBA8),
    (0x162EFB7, 4, 8, 0xA38),
    (0x162EFBF, 4, 8, 0xAA4),
    (0x162EFD9, 5, 10, 0xBAC),
    (0x162EFE3, 4, 8, 0xAA8),
    (0x162EFEE, 4, 8, 0xBB0),
    (0x162EFFA, 4, 8, 0xBB8),
    (0x162F01B, 4, 8, 0xA9C),
    (0x162F04C, 4, 8, 0xAAC),
    (0x162F070, 4, 8, 0xA20),
    (0x162F09E, 4, 8, 0xA28),
    (0x162F0CD, 4, 8, 0xA18),
    (0x162F0E1, 4, 8, 0x14B0),
    (0x162F0ED, 4, 8, 0xB94),
    (0x162F11A, 4, 8, 0xA3C),
    (0x162F14B, 4, 8, 0xB90),
    (0x162F175, 4, 8, 0xB8C),
    (0x162F197, 5, 9, 0xB88),
    (0x162F1A4, 4, 8, 0xBA0),
    (0x162F1C6, 4, 8, 0xB98),
    (0x162F846, 4, 8, 0xA98),
    (0x162F9AA, 4, 8, 0xAC0),
    (0x162F9B2, 5, 9, 0xAF8),
    (0x162F9C7, 4, 8, 0xAE0),
    (0x162F9CF, 5, 9, 0xB00),
    (0x162F9D8, 4, 8, 0xAE8),
    (0x162F9FE, 4, 8, 0xABC),
    (0x162FA0F, 5, 10, 0xAE4),
    (0x162FA19, 5, 9, 0xAFC),
    (0x162FA2A, 4, 8, 0xACC),
    (0x162FA36, 4, 8, 0xAC8),
    (0x162FA47, 4, 8, 0xAD4),
    (0x162FA55, 5, 9, 0xB50),
    (0x162FA66, 4, 8, 0xAD8),
    (0x162FA72, 5, 9, 0xB58),
    (0x162FA8A, 4, 8, 0xB40),
    (0x162FA9A, 4, 8, 0xAF0),
    (0x162FAA2, 4, 8, 0xAEC),
    (0x162FAAF, 5, 10, 0xB04),
    (0x162FAB9, 4, 8, 0xB14),
    (0x162FAC9, 4, 8, 0xB08),
    (0x162FADB, 4, 9, 0xB0C),
    (0x162FAF1, 4, 8, 0xB18),
    (0x162FAFD, 4, 8, 0xB38),
    (0x162FB0E, 5, 10, 0xB3C),
    (0x162FB18, 5, 9, 0xB54),
    (0x162FB29, 4, 8, 0xB24),
    (0x162FB35, 4, 8, 0xB20),
    (0x162FB46, 4, 8, 0xB2C),
    (0x162FB5C, 4, 8, 0xB30),
    (0x162FB7F, 4, 8, 0xB48),
    (0x162FB87, 4, 8, 0xB44),
    (0x162FB94, 5, 10, 0xB5C),
    (0x162FB9E, 4, 8, 0xCD0),
    (0x162FBA6, 5, 10, 0xCD4),
    (0x162FBB8, 4, 8, 0xB60),
    (0x162FBC6, 4, 9, 0xB64),
    (0x162FBDC, 4, 8, 0xB80),
    (0x162FBEC, 4, 8, 0xCD8),
    (0x162FC00, 4, 8, 0xCE0),
    (0x162FC0E, 4, 8, 0xCE8),
    (0x162FC16, 4, 8, 0xCCC),
    (0x162FC2E, 4, 8, 0xDB0),
    (0x162FC97, 4, 8, 0xA54),
    (0x162FCAB, 4, 8, 0xA58),
    (0x162FCB3, 4, 8, 0xA5C),
    (0x162FD02, 4, 8, 0xDB8),
    (0x162FD27, 4, 8, 0xDD4),
    (0x162FD40, 4, 8, 0xDBC),
    (0x162FD50, 4, 8, 0xDCC),
    (0x162FD60, 4, 8, 0xDD8),
    (0x162FD6C, 4, 8, 0xDDC),
    (0x162FD85, 4, 8, 0xDE0),
    (0x162FD95, 4, 8, 0xDE4),
    (0x162FDA5, 4, 8, 0xDF4),
    (0x162FDB5, 4, 8, 0xDFC),
    (0x162FDC5, 4, 8, 0x10C0),
    (0x162FDD1, 4, 8, 0x10C4),
    (0x162FDEC, 4, 8, 0x10D0),
    (0x162FDF8, 4, 8, 0x10CC),
    (0x162FE0B, 4, 8, 0x10D4),
    (0x162FE21, 4, 8, 0x10E4),
    (0x162FE3E, 4, 8, 0x10E8),
    (0x162FE4E, 4, 8, 0x10EC),
    (0x162FE6D, 4, 8, 0x110C),
    (0x162FE7D, 4, 8, 0x111C),
    (0x162FE8D, 4, 8, 0x1120),
    (0x162FE99, 4, 8, 0x1124),
    (0x162FEB0, 4, 8, 0x1128),
    (0x162FEC5, 4, 8, 0x1130),
    (0x162FEDA, 4, 8, 0xA68),
    (0x162FEE2, 5, 10, 0xA78),
    (0x162FEEC, 4, 8, 0xA60),
    (0x162FF0B, 4, 8, 0xA7C),
    (0x162FF1B, 4, 8, 0xA94),
    (0x162FF27, 4, 8, 0xA80),
    (0x162FF3E, 4, 8, 0xA88),
    (0x162FF4C, 4, 8, 0xA8C),
    (0x163037C, 4, 8, 0xCFC),
    (0x16303B1, 4, 8, 0xCF0),
    (0x16303B9, 4, 8, 0xD0C),
    (0x16303D8, 4, 8, 0xCF8),
    (0x16303EC, 4, 8, 0xD00),
    (0x16303F4, 4, 8, 0xD04),
    (0xE82182, 4, 8, 0xCC8),
    (0xE821AE, 4, 8, 0xC6C),
    (0xE821B6, 4, 8, 0xC68),
    (0xE821C6, 4, 8, 0xBD8),
    (0xE821DA, 4, 8, 0xBDC),
    (0xE821EE, 4, 8, 0xCC4),
    (0xE821FE, 4, 8, 0xC00),
    (0xE8220E, 4, 8, 0xC7C),
    (0xE8221E, 4, 8, 0xC80),
    (0xE8222E, 4, 8, 0xC84),
    (0xE8223E, 4, 8, 0xC88),
    (0xE8224E, 4, 8, 0xC8C),
    (0xE8225E, 4, 8, 0xC90),
    (0xE8226E, 4, 8, 0xC94),
    (0xE8227E, 4, 8, 0xC98),
    (0xE8228E, 4, 8, 0xC9C),
    (0xE8229E, 4, 8, 0xCA0),
    (0xE822AE, 4, 8, 0xBC0),
    (0xE822BE, 4, 8, 0xCC0),
    (0xE822CE, 4, 8, 0xC78),
    (0xE822E1, 4, 8, 0xBFC),
    (0xE822F4, 4, 8, 0xDAC),
    (0xE82307, 4, 8, 0xC70),
    (0xE82317, 4, 8, 0xC74),
    (0xE82327, 4, 8, 0xC18),
    (0xE82334, 4, 8, 0xC1C),
    (0xE82341, 4, 8, 0xC28),
    (0xE8234E, 4, 8, 0xC2C),
    (0xE8235B, 4, 8, 0xC38),
    (0xE82368, 4, 8, 0xC3C),
    (0xE82375, 4, 8, 0xC48),
    (0xE82382, 4, 8, 0xC4C),
    (0xE82399, 4, 8, 0xC50),
    (0xE823A6, 4, 8, 0xC54),
    (0xE823B3, 4, 8, 0xC58),
    (0xE823C0, 4, 8, 0xC5C),
    (0xE823D0, 4, 8, 0xC60),
    (0xE823DD, 4, 8, 0xC64),
    (0xE8244C, 5, 10, 0xD5C),
    (0xE82461, 4, 8, 0xD74),
    (0xE8246F, 4, 8, 0xD78),
    (0xE8247D, 4, 8, 0xD7C),
    (0xE8248B, 4, 8, 0xD80),
    (0xE82499, 4, 8, 0xD84),
    (0xE824A7, 4, 8, 0xD88),
    (0xE824B5, 4, 8, 0xD8C),
    (0xE824CA, 5, 10, 0xD8C),
    (0xE824E8, 4, 8, 0xCA4),
    (0xE82504, 4, 8, 0xCA8),
    (0xE82514, 4, 8, 0xCAC),
    (0xE82524, 4, 8, 0xCB0),
    (0xE82534, 4, 8, 0xCB4),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_goes_where_it_is_said_to() {
        let away = i32::from_le_bytes([CALL.1[1], CALL.1[2], CALL.1[3], CALL.1[4]]);
        assert_eq!((CALL.0 + 5).wrapping_add_signed(away as isize), CALLS);
    }

    #[test]
    fn the_reads_lie_in_the_table_and_behind_each_other() {
        assert!(READS.iter().all(|r| r.1 + 4 <= r.2 && r.3 + 32 <= SIZE && r.3 % 4 == 0));
        let mut sorted: Vec<_> = READS.iter().map(|r| r.0).collect();
        sorted.sort_unstable();
        assert!(sorted.windows(2).all(|w| w[1] - w[0] >= 8));
        for i in SEEN {
            assert!(READS.iter().any(|r| r.3 == 4 * i), "{i}");
        }
    }

    /// Color temperature and tint, which the color filter changes in the engine's table. (A read takes 32 bytes at the most.)
    #[test]
    fn the_color_filters_numbers_are_not_among_the_reads() {
        for at in [0x11C4, 0x11CC] {
            assert!(READS.iter().all(|r| r.3 + 32 <= at || r.3 >= at + 4), "{at:#x}");
        }
    }

    #[test]
    fn a_distance_leads_to_the_number() {
        let read = (0x100, 4, 8, 0x20);
        assert_eq!(distance(&read, 0x1000, 0x5000), Some((0x5020i32 - 0x1108).to_le_bytes()));
        assert_eq!(distance(&read, 0x1000, 1 << 40), None);
    }

    #[test]
    fn a_hair_is_no_difference() {
        assert!(!differ(0.5, 0.502) && differ(0.5, 0.6) && differ(0.0, 0.1) && !differ(0.0, 0.0));
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_program_has_this_code() {
        let laid = crate::engine::program_tests::lay_out();
        // SAFETY: the program of this build, of which nothing ever runs.
        assert_eq!(unsafe { put(laid.base) }, Ok(true));
    }
}
