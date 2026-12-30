// NEAT by clemthohere - https://github.com/clemthohere/NEAT-Xbox-compatibility-layer
// Copyright (C) 2026 clemthohere. GPL-3.0-or-later, with the attribution term in NOTICE.md (GPLv3 section 7b). Keep this notice.
//! `LARP_MIRROR_TREES=<times>` (4 unless set; 1 is the title's own, 16 the most): up to how many times as far trees are real ones for rays.
//!
//! The scene that rays go through has a tree twice: its model, and from some way off a stand-in, a card for the sun and a solid body that mirrors
//! show. The function that makes the list (title+0x3261FD0) chooses by two tests, both by the distance from the camera:
//!
//! * a batch of trees as a whole: stand-ins where it looks smaller than 10 degrees, `way * tan(10°) > size`;
//! * each tree: a stand-in past `far * max(1, scale)`, where `far` is a number of its kind.
//!
//! Neither has a fade, a tolerance or a memory of the frame before, so where a tree stands just that far away, the sway of the camera changes it back
//! and forth between leaves and a plain body in a reflection, and between leaves and one card in its shadow. The picture itself still has a real tree
//! there. Both tests read a constant. Here they read two numbers of ours in its place. That moves the change to where a tree is small in a
//! mirror; it does not take it away. A batch changes so many times as far away. A single tree does at `far * max(times, scale)`: one of scale 1 or less
//! that many times as far, a larger one less than that, and one whose scale is `times` or more just where the title has it.
//!
//! A tree is in the scene as the one or the other, so there are not more things in it. But the engine keeps only the largest real tree of each 5 m by
//! 5 m nearby and does not do so with stand-ins: where trees stand close, a small one can be gone that had a stand-in ([`super::pt_plants`] has them
//! all). A real tree whose structure is not loaded is not there for rays at all, where a stand-in would have been. And rays go through more leaves.
//! It is on with 4 all the same: NEAT has that, and dd-drs measured it in the game (recompdev/tequila #382, the second test alone): real trees in a
//! window instead of blocks, and no slower. `LARP_MIRROR_TREES=1` goes back, if something is missing in shadows or mirrors.
//!
//! From NEAT's `engine/mirror_trees.rs` (`058ecaa`, `c2216d0`); the way back after half a change is Tequila's.
use super::image;

/// `vmulss xmm0, xmm0, [rsp+24Ch]`: the way to a batch, times the tangent of the 10 degrees.
const BATCH: usize = 0x0326_5CDA;
const BATCH_IS: [u8; 9] = [0xC5, 0xFA, 0x59, 0x84, 0x24, 0x4C, 0x02, 0x00, 0x00];
/// `vmovss xmm2, [rip+..]`: the least a tree's scale counts for, 1.
const TREE: usize = 0x0326_49B9;
const TREE_IS: [u8; 8] = [0xC5, 0xFA, 0x10, 0x15, 0x17, 0x25, 0xD6, 0x02];
/// Both as we have them, up to where their number is: `vmulss xmm0, xmm0, [rip+..]` and `vmovss xmm2, [rip+..]`.
const BATCH_OURS: [u8; 4] = [0xC5, 0xFA, 0x59, 0x05];
const TREE_OURS: [u8; 4] = [0xC5, 0xFA, 0x10, 0x15];
const NOP: u8 = 0x90;

/// So many times as far as in the title when nobody names a number. (By NEAT's measure in one window: twice left one stand-in, four times had real
/// trees only, and no frame got slower.) Real trees have to be in the card's memory for rays.
const UNSET: f32 = 4.0;
const FARTHEST: f32 = 16.0;

/// `8` bytes of an instruction at `at` that reads its number `to`.
fn reads(ours: [u8; 4], at: usize, to: usize) -> Option<[u8; 8]> {
    let away = i32::try_from(to as i64 - (at as i64 + 8)).ok()?;
    let mut new = [0; 8];
    new[..4].copy_from_slice(&ours);
    new[4..].copy_from_slice(&away.to_le_bytes());
    Some(new)
}

/// The two numbers for so many times as far: for a batch, for a tree.
pub(super) fn numbers(times: f32) -> [f32; 2] {
    [10f32.to_radians().tan() / times, times]
}

/// The program's own code at the first of the two places, for [`super::rt_gather`], which compares all around it.
pub(super) const STOCK: (usize, [u8; 9]) = (BATCH, BATCH_IS);

/// Where the numbers for a batch and for a tree are, if both places of the program at `base` are exactly as [`put`] leaves them. One of the two alone,
/// other instructions, or numbers that do not belong together are somebody else's: nothing.
pub(super) fn followed(base: usize) -> Option<[usize; 2]> {
    let (mut batch, mut tree) = ([0; 9], [0; 8]);
    if !image::read(base + BATCH, &mut batch) || !image::read(base + TREE, &mut tree) || batch[8] != NOP {
        return None;
    }
    let away = i32::from_le_bytes([batch[4], batch[5], batch[6], batch[7]]);
    let at = (base + BATCH + 8).checked_add_signed(away as isize)?;
    let ours = (reads(BATCH_OURS, base + BATCH, at)?, reads(TREE_OURS, base + TREE, at.checked_add(4)?)?);
    if batch[..8] != ours.0 || tree != ours.1 {
        return None;
    }
    let mut both = [0; 8];
    if !image::read(at, &mut both) {
        return None;
    }
    let [a, b, c, d, e, f, g, h] = both;
    let [first, times] = [f32::from_le_bytes([a, b, c, d]), f32::from_le_bytes([e, f, g, h])];
    ((1.0..=FARTHEST).contains(&times) && first.to_bits() == numbers(times)[0].to_bits()).then_some([at, at + 4])
}

/// So many times, as somebody wrote it.
fn times(value: &str) -> Option<f32> {
    match value.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" | "stock" => Some(1.0),
        n => n.parse().ok().filter(|n| (1.0..=FARTHEST).contains(n)),
    }
}

/// What was written under this name, or else under the one 0.8.2 of the testing branch has for the same (`LARP_RT_TREE_DISTANCE`).
fn said(ours: Option<String>, other: Option<String>) -> Option<String> {
    let there = |value: &String| !value.trim().is_empty();
    ours.filter(there).or(other.filter(there))
}

fn wanted(value: Option<&str>) -> f32 {
    let Some(value) = value.filter(|v| !v.trim().is_empty()) else { return UNSET };
    times(value).unwrap_or_else(|| {
        tracing::warn!("mirrors: LARP_MIRROR_TREES={value:?} is no number from 1 to {FARTHEST}, taking {UNSET}");
        UNSET
    })
}

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(hash: &str, base: usize) -> Result<(), String> {
    let times = wanted(said(std::env::var("LARP_MIRROR_TREES").ok(), std::env::var("LARP_RT_TREE_DISTANCE").ok()).as_deref());
    if hash != image::BUILD || times == 1.0 {
        return Ok(());
    }
    // SAFETY: by contract.
    unsafe { put(base, times) }
}

/// Has the engine read numbers of ours. An error is only what must stop the start: half a change that could not be taken back.
///
/// # Safety
/// As [`install`].
pub(super) unsafe fn put(base: usize, times: f32) -> Result<(), String> {
    let stays = |why: &str| {
        tracing::warn!("mirrors: far trees stay as the title has them: {why}");
        Ok(())
    };
    if !image::matches(base, BATCH, &BATCH_IS) || !image::matches(base, TREE, &TREE_IS) {
        return stays("its code is another");
    }
    let at = match larp_loader::near_data(base + TREE, 8) {
        Ok(at) => at,
        Err(why) => return stays(&why.to_string()),
    };
    let (Some(batch), Some(tree)) = (reads(BATCH_OURS, base + BATCH, at), reads(TREE_OURS, base + TREE, at + 4)) else {
        return stays("no room near its code");
    };
    let mut nine = [NOP; 9];
    nine[..8].copy_from_slice(&batch);
    // SAFETY: by contract; both are whole instructions, compared by `patch` too, and ours have the same registers and flags. The numbers, eight
    // aligned bytes of ours that nobody frees, are there before anything reads them.
    unsafe {
        (at as *mut [f32; 2]).write(numbers(times));
        if let Err(why) = larp_loader::patch(base + TREE, &TREE_IS, &tree) {
            return stays(&why.to_string());
        }
        if let Err(why) = larp_loader::patch(base + BATCH, &BATCH_IS, &nine) {
            larp_loader::patch(base + TREE, &tree, &TREE_IS).map_err(|e| format!("mirrors: half a change, {why}; not taken back, {e}"))?;
            return stays(&why.to_string());
        }
    }
    tracing::info!("mirrors: trees are real up to {times} times as far as in the title (LARP_MIRROR_TREES)");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instruction_reads_the_number_it_is_given() {
        // The title's own, made by the same rule from where its 1 is.
        assert_eq!(reads(TREE_OURS, TREE, 0x05FC_6ED8), Some(TREE_IS));
        assert_eq!(reads(BATCH_OURS, 0x1000, 0x1000), Some([0xC5, 0xFA, 0x59, 0x05, 0xF8, 0xFF, 0xFF, 0xFF]));
        assert_eq!(reads(BATCH_OURS, 0, 1 << 32), None);
    }

    #[test]
    fn once_as_far_is_the_titles_own() {
        let [batch, tree] = numbers(1.0);
        assert!((batch - 0.176_327).abs() < 1e-6 && tree == 1.0);
        let [twice, _] = numbers(2.0);
        assert!((1.0 / twice - 11.3426).abs() < 1e-3);
    }

    #[test]
    fn what_somebody_wrote_goes_before_what_is_there_unasked() {
        assert_eq!(wanted(None), 4.0, "as NEAT has it unless somebody asks");
        assert_eq!(times(" 2.5 "), Some(2.5));
        assert_eq!([times("0"), times("off"), times("1")], [Some(1.0); 3]);
        for no in ["", "0.5", "17", "NaN", "far"] {
            assert_eq!(times(no), None, "{no}");
        }
        for (value, is) in [(None, UNSET), (Some(""), UNSET), (Some("1"), 1.0), (Some("8"), 8.0), (Some("far"), UNSET)] {
            assert_eq!(wanted(value), is, "{value:?}");
        }
        let two = |a: Option<&str>, b: Option<&str>| wanted(said(a.map(str::to_owned), b.map(str::to_owned)).as_deref());
        assert_eq!([two(None, Some("2")), two(Some("8"), Some("2")), two(Some(" "), Some("off")), two(None, None)], [2.0, 8.0, 1.0, UNSET]);
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_engine_reads_our_numbers_and_nothing_else_changes() {
        let base = super::super::program_tests::lay_out().base;
        let own = super::super::program_tests::lay_out().base;
        // The number the two instructions had: 1, and a place on the stack.
        // SAFETY: images of the test's own, of which nothing runs.
        unsafe {
            assert_eq!(((base + 0x05FC_6ED8) as *const f32).read(), 1.0);
            // Other code at the second place: neither is touched.
            let other = (base + BATCH) as *mut u8;
            other.write(0xCC);
            put(base, 4.0).unwrap();
            assert!(image::matches(base, TREE, &TREE_IS));
            other.write(BATCH_IS[0]);
            assert_eq!(followed(base), None);
            put(base, 4.0).unwrap();
            let [first, second] = followed(base).unwrap();
            assert_eq!([(first as *const f32).read(), (second as *const f32).read()], numbers(4.0));
            let read = |at: usize, len: usize| {
                let to = ((base + at + 4) as *const i32).read_unaligned();
                assert!(len == 8 || ((base + at + 8) as *const u8).read() == NOP);
                ((base + at + 8).wrapping_add_signed(to as isize) as *const f32).read()
            };
            assert_eq!([read(BATCH, 9), read(TREE, 8)], numbers(4.0));
            // (The function around both, which has no addresses of its own in it.)
            let code = |base: usize| std::slice::from_raw_parts((base + 0x0326_1FD0) as *const u8, 0x4100);
            let changed: Vec<_> = (0..0x4100).filter(|&i| code(base)[i] != code(own)[i]).map(|i| 0x0326_1FD0 + i).collect();
            assert!(changed.iter().all(|at| (BATCH..BATCH + 9).contains(at) || (TREE..TREE + 8).contains(at)), "{changed:x?}");
        }
    }
}
