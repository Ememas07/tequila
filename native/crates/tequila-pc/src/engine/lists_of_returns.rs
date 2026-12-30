//! Room in the title's two lists of what a frame gives back (`LARP_LISTS_OF_RETURNS`).
//!
//! What a frame no longer draws is given back at its end: the title writes its number into one of two lists and empties them two frames later. One
//! list is for the pool of 48-byte records alone, the other is shared by 24 small pools, among them the one [`super::record32`] makes larger. Each
//! has room for 40,000 a frame and nothing looks whether it is full. The first cannot get more than its pool has, 40,000 at most. The shared one can:
//! one pool of 40,000 and a few of any other are enough. What is too much goes over the counts behind the list, and the title then empties as many
//! places as the nonsense there says.
//!
//! Here the two lie in memory of ours with room for 262,144 a frame. Eight instructions say where they are and how long a frame's part is; all are
//! compared first and they change together, or not at all: with half of them a number would be written to one place and looked for in another.
//!
//! On by default. With `LARP_LISTS_OF_RETURNS=0`, or where the code is another, the title keeps its own lists, and `record32` leaves its pool alone.
//!
//! From Mandy (`apps/leonida/src/lists_of_returns.rs`, OreoFR, commit fb18efa, GPL-3.0-or-later), which names Coroq 1.6.0 as where it was found.
use std::sync::atomic::{AtomicBool, Ordering::*};

use super::patch_pair::SavedPatch;
use super::title_code::{self, Site};

const SWITCH: &str = "LARP_LISTS_OF_RETURNS";

/// The numbers a frame's part has room for in the title, and here.
const BUILT: usize = 40_000;
const ROOM: usize = 1 << 18;

/// The bytes of a frame's part: how many it has room for (which nothing reads), a count (which nothing reads either), and four bytes for each number.
const fn part(room: usize) -> usize {
    8 + 4 * room
}
/// One list: a part for each of two frames.
const LIST: usize = 2 * part(ROOM);

/// Every instruction changed has three bytes that say what it does and four of a number.
const LONG: usize = 7;

/// Where the title has the two: the one the 24 pools share, and the 48-byte records'.
const FIRST: [usize; 2] = [0x8F2_3D30, 0x8F7_1F50];
/// `lea r64, [rip + list]`, for who writes and for who empties it.
const LEADS: [[Site; 2]; 2] = [
    [
        Site { at: 0xB_44B5, bytes: &[0x4C, 0x8D, 0x0D, 0x74, 0xF8, 0xE6, 0x08] },
        Site { at: 0x524_4DC6, bytes: &[0x48, 0x8D, 0x3D, 0x63, 0xEF, 0xCD, 0x03] },
    ],
    [
        Site { at: 0xB_4485, bytes: &[0x4C, 0x8D, 0x05, 0xC4, 0xDA, 0xEB, 0x08] },
        Site { at: 0x524_4EA3, bytes: &[0x48, 0x8D, 0x35, 0xA6, 0xD0, 0xD2, 0x03] },
    ],
];
/// `imul r64, r64, part`: which frame's part.
const PARTS: [Site; 4] = [
    Site { at: 0xB_44D3, bytes: &[0x4D, 0x69, 0xC0, 0x08, 0x71, 0x02, 0x00] },
    Site { at: 0x524_4DE6, bytes: &[0x48, 0x69, 0xC0, 0x08, 0x71, 0x02, 0x00] },
    Site { at: 0xB_449A, bytes: &[0x48, 0x69, 0xD2, 0x08, 0x71, 0x02, 0x00] },
    Site { at: 0x524_4EBD, bytes: &[0x48, 0x69, 0xC0, 0x08, 0x71, 0x02, 0x00] },
];

static IN_PLACE: AtomicBool = AtomicBool::new(false);

/// Whether the lists have the larger room: only then may a pool that shares one of them grow.
pub(super) fn in_place() -> bool {
    IN_PLACE.load(Acquire)
}

fn sites() -> [&'static Site; 8] {
    let [[a, b], [c, d]] = &LEADS;
    let [e, f, g, h] = &PARTS;
    [a, b, c, d, e, f, g, h]
}

/// What stands at each of [`sites`] for lists that begin at `ours`; none where they are out of an instruction's reach.
fn changes(base: usize, ours: usize) -> Option<Vec<(&'static Site, [u8; LONG])>> {
    let with = |site: &'static Site, number: i32| {
        let mut new: [u8; LONG] = site.bytes.try_into().expect("seven bytes each");
        new[3..].copy_from_slice(&number.to_le_bytes());
        (site, new)
    };
    let mut all = Vec::new();
    for (leads, ours) in LEADS.iter().zip([ours, ours + LIST]) {
        for site in leads {
            all.push(with(site, i32::try_from(ours as i64 - (base + site.at + LONG) as i64).ok()?));
        }
    }
    all.extend(PARTS.iter().map(|site| with(site, part(ROOM) as i32)));
    Some(all)
}

/// Why the lists are not in place.
#[derive(Debug)]
enum Not {
    /// The title is as it was.
    LeftOut(String),
    /// Some of the eight are changed and could not be changed back: the title must not run.
    Half(String),
}

/// Writes all of `all` with `write`, or puts back what was written.
///
/// # Safety
/// The sites are compared and nothing runs their code; `write` changes the bytes it is given or none.
unsafe fn write_all(
    base: usize,
    all: &[(&'static Site, [u8; LONG])],
    mut write: impl FnMut(usize, &[u8], &[u8]) -> Result<(), String>,
) -> Result<(), Not> {
    for (n, (site, new)) in all.iter().enumerate() {
        let Err(why) = write(base + site.at, site.bytes, new) else { continue };
        for (site, _) in &all[..n] {
            let saved = SavedPatch { addr: base + site.at, orig: site.bytes.to_vec() };
            // SAFETY: by contract: bytes written just now, which nobody runs.
            unsafe { saved.restore() }.map_err(|e| Not::Half(format!("{why}; and what was changed before does not go back: {e}")))?;
        }
        return Err(Not::LeftOut(why));
    }
    Ok(())
}

/// # Safety
/// `base` is where the program of this build is mapped, and nothing of it runs yet.
unsafe fn place(base: usize) -> Result<(), Not> {
    // SAFETY: by contract; before any memory is asked for.
    unsafe { title_code::compare(base, &sites()) }.map_err(Not::LeftOut)?;
    let ours = larp_loader::near_data(base + FIRST[0], 2 * LIST).map_err(|e| Not::LeftOut(e.to_string()))?;
    let all = changes(base, ours).ok_or_else(|| Not::LeftOut("our memory is out of reach".into()))?;
    for n in 0..4 {
        // SAFETY: memory of ours, of four parts. (The title writes the same at the head of its own.)
        unsafe { ((ours + n * part(ROOM)) as *mut u32).write(ROOM as u32) };
    }
    // SAFETY: compared just now: whole instructions, each of which stays what it is but for its number.
    unsafe { write_all(base, &all, |at, old, new| larp_loader::patch(at, old, new).map_err(|e| e.to_string())) }
}

/// An error only where the title can no longer run as it was. Comes before what makes the pools larger.
///
/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if !super::enabled(SWITCH) {
        tracing::info!("the engine: the lists of what a frame gives back: of {BUILT}, as the game has them ({SWITCH})");
        return Ok(());
    }
    // SAFETY: by contract.
    match unsafe { place(base) } {
        Ok(()) => {
            IN_PLACE.store(true, Release);
            tracing::info!("the engine: the lists of what a frame gives back: room for {ROOM} each, not {BUILT}");
        }
        Err(Not::LeftOut(why)) => tracing::warn!("the engine: the lists of what a frame gives back: left out: {why}; they stay at {BUILT}"),
        Err(Not::Half(why)) => return Err(format!("the engine: the lists of what a frame gives back: {why}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;
    use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic};

    fn number(code: &[u8]) -> i32 {
        i32::from_le_bytes(code[3..].try_into().unwrap())
    }

    #[test]
    fn the_eight_lead_to_ours_after() {
        let (base, ours) = (0x1_4000_0000, 0x1_5000_0000);
        let all = changes(base, ours).unwrap();
        assert_eq!(all.len(), 8);
        for (n, (site, new)) in all.iter().enumerate() {
            let one = |code: &[u8]| -> Instruction { Decoder::with_ip(64, code, (base + site.at) as u64, DecoderOptions::NONE).decode() };
            let (old, new) = (one(site.bytes), one(new));
            assert!(old.len() == LONG && new.len() == LONG && old.op0_register() == new.op0_register() && old.mnemonic() == new.mnemonic());
            if n < 4 {
                assert_eq!(new.mnemonic(), Mnemonic::Lea);
                assert_eq!(old.ip_rel_memory_address(), (base + FIRST[n / 2]) as u64);
                assert_eq!(new.ip_rel_memory_address(), (ours + n / 2 * LIST) as u64);
            } else {
                assert_eq!(new.mnemonic(), Mnemonic::Imul);
                assert_eq!((old.immediate32to64(), new.immediate32to64()), (part(BUILT) as i64, part(ROOM) as i64));
            }
        }
    }

    #[test]
    fn a_list_that_is_full_ends_where_the_next_begins() {
        assert_eq!(FIRST[0] + 2 * part(BUILT) + 0x10, FIRST[1], "(the counts of the first lie between)");
        assert_eq!((part(ROOM), LIST), (0x10_0008, 0x20_0010));
        assert!(changes(0, 1 << 40).is_none(), "out of reach");
    }

    unsafe fn placed(base: usize) -> Result<(), String> {
        // SAFETY: by contract.
        unsafe { place(base) }.map_err(|why| match why {
            Not::LeftOut(why) => why,
            Not::Half(why) => panic!("{why}"),
        })
    }

    #[test]
    fn other_code_at_any_of_the_eight_changes_nothing() {
        Image::new(&sites()).refuses_other_code(&sites(), placed);
    }

    #[test]
    fn a_write_that_is_refused_puts_the_others_back() {
        for refused in 0..8 {
            let image = Image::new(&sites());
            let all = changes(image.base, image.base + 0x900_0000).unwrap();
            let mut n = 0;
            // SAFETY: the test's own image, which nothing runs.
            let why = unsafe {
                write_all(image.base, &all, |at, old, new| {
                    n += 1;
                    if n > refused { Err("refused".into()) } else { larp_loader::patch(at, old, new).map_err(|e| e.to_string()) }
                })
            };
            assert!(matches!(why, Err(Not::LeftOut(why)) if why == "refused"));
            for site in sites() {
                assert_eq!(image.read(site.at, LONG), site.bytes, "+{:#x} after {refused}", site.at);
            }
        }
    }

    /// The title's two functions that write into the lists, run: more numbers than it had room for, in both frames' parts.
    #[test]
    fn more_than_the_title_has_room_for_go_into_ours_alone() {
        #[rustfmt::skip]
        const RECORDS: &[u8] = &[
            0xB8, 1, 0, 0, 0, 0x4C, 0x8D, 0x05, 0xC4, 0xDA, 0xEB, 0x08, 0xF0, 0x0F, 0xC1, 0x05, 0xE4, 0xBC, 0xF0, 0x08, 0x8B, 0x15, 0xD6, 0xBC, 0xF0, 0x08,
            0x48, 0x69, 0xD2, 0x08, 0x71, 0x02, 0x00, 0x49, 0x01, 0xD0, 0x41, 0x89, 0x4C, 0x80, 0x08, 0xC3,
        ];
        #[rustfmt::skip]
        const POOLS: &[u8] = &[
            0xB8, 1, 0, 0, 0, 0x4C, 0x8D, 0x0D, 0x74, 0xF8, 0xE6, 0x08, 0x0F, 0xB6, 0xC9, 0xC1, 0xE2, 0x08, 0xF0, 0x0F, 0xC1, 0x05, 0xAA, 0xBC, 0xF0, 0x08,
            0x09, 0xCA, 0x44, 0x8B, 0x05, 0x9D, 0xBC, 0xF0, 0x08, 0x4D, 0x69, 0xC0, 0x08, 0x71, 0x02, 0x00, 0x4D, 0x01, 0xC1, 0x41, 0x89, 0x54, 0x81, 0x08, 0xC3,
        ];
        /// Which frame's part, and the counts of the shared list and of the records'.
        const STATE: usize = 0x8FC_0170;
        const MORE: u32 = 50_000;
        let image = Image::new(&sites());
        image.write(0xB_4480, RECORDS);
        image.write(0xB_44B0, POOLS);
        // (All of the title's own lists, so that a number that still went there would be seen and not end the test.)
        image.write(FIRST[0], &vec![0; STATE + 16 - FIRST[0]]);
        // SAFETY: the test's own image.
        unsafe { placed(image.base) }.unwrap();
        let now = |site: &Site| image.base + site.at + LONG;
        let ours = LEADS.each_ref().map(|[write, empty]| {
            let to = |site: &Site| now(site).wrapping_add_signed(number(&image.read(site.at, LONG)) as isize);
            assert_eq!(to(write), to(empty), "who writes and who empties");
            to(write)
        });
        assert_eq!(ours[1], ours[0] + LIST);
        // SAFETY: the title's functions with their signatures, in the image above.
        let (records, pools) = unsafe {
            (
                std::mem::transmute::<usize, extern "system" fn(u32)>(image.base + 0xB_4480),
                std::mem::transmute::<usize, extern "system" fn(u32, u32)>(image.base + 0xB_44B0),
            )
        };
        for frame in 0..2u32 {
            image.write(STATE, &[frame.to_le_bytes(), [0; 4], [0; 4]].concat());
            for n in 0..MORE {
                records(n + 7);
                pools(9, n);
            }
            assert_eq!(image.read(STATE, 12), [frame.to_le_bytes(), MORE.to_le_bytes(), MORE.to_le_bytes()].concat());
        }
        assert!(image.read(FIRST[0], STATE - FIRST[0]).iter().all(|&b| b == 0), "the title's own lists");
        for frame in 0..2 {
            for (list, says) in [(ours[0], (|n| n << 8 | 9) as fn(u32) -> u32), (ours[1], |n| n + 7)] {
                // SAFETY: the memory `place` made.
                let there = unsafe { std::slice::from_raw_parts((list + frame * part(ROOM)) as *const u32, 2 + ROOM) };
                assert_eq!(there[..2], [ROOM as u32, 0]);
                assert!(there[2..].iter().zip(0..).all(|(&is, n)| is == if n < MORE { says(n) } else { 0 }));
            }
        }
    }
}
