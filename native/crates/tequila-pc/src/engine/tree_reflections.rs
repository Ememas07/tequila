//! Trees keep their meshes farther into the ray-traced reflections (`LARP_RT_TREE_DISTANCE`), and whole batches of them too (`LARP_MIRROR_TREES`).
//!
//! The scene the rays are traced in has its own distance at which a tree is replaced by its flat stand-in: the distance of the tree's kind, times
//! the tree's own scale and never less than once (`0x0326_49b9`: `vmovss xmm2, [1.0]`, then `vmaxss` with the scale and `vmulss` with the kind's
//! distance). Nearer than that the scene has the tree's mesh, beyond it the stand-in, which is two crossed cards of coarse squares. A ray stops at
//! such a square whether the tree's picture has leaves there or not, and where it has none the reflection gets the colour of a ray that hit nothing.
//! In a sharp reflection (a window, a parked car's glass) that is a tree made of blocks, from a few tens of metres on.
//!
//! Here the least factor is 2, 3 or 4 instead of 1, one of the title's own constants, so a tree's mesh stays in the ray-traced scene two to four
//! times as far and its stand-in begins where the mesh ends. Nothing else of the scene changes: not what the picture itself draws, and not which
//! objects other than trees the rays find. `LARP_RT_TREE_DISTANCE=0` (or `1`, `off`) keeps the title's distance.
//!
//! Before that a batch of trees has a test of its own: where all of it looks smaller than 10 degrees (`way * tan(10°) > size`, past 5.7 times its
//! size) it is one body of stand-ins, however far each tree's own distance is set. Here the walk multiplies the way by `tan(10°) / times`, a number of
//! ours, in the place of the tangent on its stack (`0x0326_5cda`), so a batch stays real trees `LARP_MIRROR_TREES` times as far: 4 unless told, 1 to
//! 16; 1 or `off` is the title's own, as `LARP_RT_TREE_DISTANCE=0` is unless told. That place is in the walk that `rt_gather` writes again. It knows
//! this instruction: it compares the walk as if the title's stood there, and reads our number itself.
//!
//! The batch patch (`BATCH` and what goes with it) is ported from NEAT's `mirror_trees.rs` (122096f):
//
// NEAT by clemthohere - https://github.com/clemthohere/NEAT-Full-Path-Tracing | https://git.gtahub.st/clemthohere/NEAT-Full-Path-Tracing
// Copyright (C) 2026 clemthohere. GPL-3.0-or-later, with the attribution term in NOTICE.md (GPLv3 section 7b). Keep this notice.
// (The file ported from is headed https://github.com/clemthohere/NEAT-Xbox-compatibility-layer.)
use super::image;

/// The load of the least factor, `vmovss xmm2, dword ptr [rip + 0x02d6_2517]` (the title's 1.0 at `0x05fc_6ed8`), and what follows it: the
/// scale's copy, the larger of both, the product with the kind's distance and the load of the scene's own limit.
const LOAD: usize = 0x0326_49b9;
const STOCK: [u8; 8] = [0xc5, 0xfa, 0x10, 0x15, 0x17, 0x25, 0xd6, 0x02];
const AFTER: [u8; 16] = [0xc5, 0xf8, 0x28, 0xc3, 0xc5, 0xea, 0x5f, 0xd3, 0xc5, 0xf2, 0x59, 0xca, 0xc5, 0xfa, 0x10, 0x96];

/// `vmulss xmm0, xmm0, dword ptr [rsp + 0x24c]`: the way to a batch of trees times the tangent of the 10 degrees.
const BATCH: usize = 0x0326_5cda;
const BATCH_IS: [u8; 9] = [0xc5, 0xfa, 0x59, 0x84, 0x24, 0x4c, 0x02, 0x00, 0x00];
/// `vmulss xmm0, xmm0, dword ptr [rip + d]`, up to its displacement.
const BATCH_OURS: [u8; 4] = [0xc5, 0xfa, 0x59, 0x05];
/// So many times as far as in the title a batch stays real, unless told.
const BATCH_TIMES: f32 = 4.0;
/// (From 6.7 times on the title has no stand-ins left to show: nothing is in the scene past 38 times its size.)
const BATCH_FARTHEST: f32 = 16.0;

/// How many times as far as in the title a batch of trees stays real ones; `None`: as the title has it. `stock`: each tree keeps the title's distance.
fn batch_choice(raw: Option<&str>, stock: bool) -> Option<f32> {
    let Some(raw) = raw else {
        return (!stock).then_some(BATCH_TIMES);
    };
    let times = match raw.trim().to_ascii_lowercase().as_str() {
        "" | "on" | "true" | "yes" => BATCH_TIMES,
        "0" | "off" | "false" | "no" | "stock" => 1.0,
        number => number.parse().ok().filter(|n| (1.0..=BATCH_FARTHEST).contains(n)).unwrap_or_else(|| {
            tracing::warn!("ray tracing: ignoring unknown LARP_MIRROR_TREES={raw:?}; using {BATCH_TIMES} (a number from 1 to {BATCH_FARTHEST})");
            BATCH_TIMES
        }),
    };
    (times > 1.0).then_some(times)
}

/// The instruction at `at` with its number read from `to` and not from the stack: eight bytes and a `nop`. `None`: `to` is out of its reach.
pub(super) fn batch_load(at: usize, to: usize) -> Option<[u8; 9]> {
    let away = i32::try_from(to as i64 - (at as i64 + 8)).ok()?;
    let mut load = [0x90; 9];
    load[..4].copy_from_slice(&BATCH_OURS);
    load[4..8].copy_from_slice(&away.to_le_bytes());
    Some(load)
}

/// Has the walk read `tan(10°) / times` for a batch of trees.
///
/// # Safety
/// As [`install`], for the program of its build.
unsafe fn put_batches(base: usize, times: f32) -> Result<(), String> {
    if !image::matches(base, BATCH, &BATCH_IS) {
        return Err(format!("other code at title+{BATCH:#x}"));
    }
    let number = larp_loader::near_data(base + BATCH, 4).map_err(|e| e.to_string())?;
    let load = batch_load(base + BATCH, number).ok_or("no room near its code")?;
    // SAFETY: four bytes of ours, which nothing reads yet.
    unsafe { (number as *mut f32).write(10f32.to_radians().tan() / times) };
    // SAFETY: by contract; the bytes are the ones just compared, ours are as long and write the same register.
    unsafe { larp_loader::patch(base + BATCH, &BATCH_IS, &load) }.map_err(|e| e.to_string())
}

/// How many times the title's distance, at least.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Times {
    Two,
    Three,
    Four,
}

impl Times {
    const fn factor(self) -> f32 {
        match self {
            Times::Two => 2.0,
            Times::Three => 3.0,
            Times::Four => 4.0,
        }
    }

    /// One of the title's own constants with that value.
    const fn constant(self) -> usize {
        match self {
            Times::Two => 0x0620_34c4,
            Times::Three => 0x0614_f808,
            Times::Four => 0x05fc_6f88,
        }
    }

    /// The load of that constant in the place of [`STOCK`].
    fn load(self) -> [u8; 8] {
        let mut load = STOCK;
        load[4..].copy_from_slice(&((self.constant() - (LOAD + 8)) as u32).to_le_bytes());
        load
    }
}

fn choice(raw: Option<&str>) -> Option<Times> {
    let Some(raw) = raw else {
        return Some(Times::Four);
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "on" | "true" | "yes" | "4" => Some(Times::Four),
        "3" => Some(Times::Three),
        "2" => Some(Times::Two),
        "0" | "1" | "off" | "false" | "no" | "stock" => None,
        _ => {
            tracing::warn!("ray tracing: ignoring unknown LARP_RT_TREE_DISTANCE={raw:?}; using 4");
            Some(Times::Four)
        }
    }
}

/// # Safety
/// The program of the build `hash` is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(hash: &str, base: usize) -> bool {
    let times = choice(std::env::var("LARP_RT_TREE_DISTANCE").ok().as_deref());
    if hash == image::BUILD
        && let Some(batches) = batch_choice(std::env::var("LARP_MIRROR_TREES").ok().as_deref(), times.is_none())
    {
        // SAFETY: by contract.
        match unsafe { put_batches(base, batches) } {
            Ok(()) => tracing::info!("ray tracing: batches of trees stay real {batches} times as far (LARP_MIRROR_TREES=1: the title's distance)"),
            Err(why) => tracing::warn!("ray tracing: batches of trees become stand-ins where the title has them: {why}"),
        }
    }
    let Some(times) = times else {
        tracing::info!("ray tracing: trees keep the title's distance to their flat stand-ins (LARP_RT_TREE_DISTANCE)");
        return false;
    };
    if hash != image::BUILD {
        return false;
    }
    let (load, constant) = (times.load(), times.factor().to_le_bytes());
    if !image::matches(base, LOAD, &STOCK) || !image::matches(base, LOAD + 8, &AFTER) || !image::matches(base, times.constant(), &constant) {
        tracing::warn!("ray tracing: trees keep the title's distance to their flat stand-ins, other code at title+{LOAD:#x}");
        return false;
    }
    // SAFETY: by contract; the bytes are the ones just compared.
    match unsafe { larp_loader::patch(base + LOAD, &STOCK, &load) } {
        Ok(()) => {
            tracing::info!(
                "ray tracing: trees keep their meshes {} times as far in reflections (LARP_RT_TREE_DISTANCE=0: the title's distance)",
                times.factor()
            );
            true
        }
        Err(why) => {
            tracing::warn!("ray tracing: trees keep the title's distance to their flat stand-ins: {why}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_four_unless_told() {
        assert_eq!(choice(None), Some(Times::Four));
        assert_eq!(choice(Some("")), Some(Times::Four));
        assert_eq!(choice(Some(" 4 ")), Some(Times::Four));
        assert_eq!(choice(Some("3")), Some(Times::Three));
        assert_eq!(choice(Some("2")), Some(Times::Two));
        for off in ["0", "1", "off", "OFF", "false", "no", "stock"] {
            assert_eq!(choice(Some(off)), None, "{off}");
        }
        assert_eq!(choice(Some("far")), Some(Times::Four));
    }

    /// Each load is the stock one with another constant, and reads that constant from where the instruction ends.
    #[test]
    fn each_load_reads_its_constant() {
        let stock = u32::from_le_bytes(STOCK[4..].try_into().unwrap()) as usize;
        assert_eq!(LOAD + 8 + stock, 0x05fc_6ed8);
        for times in [Times::Two, Times::Three, Times::Four] {
            let load = times.load();
            assert_eq!(load[..4], STOCK[..4]);
            assert_eq!(LOAD + 8 + u32::from_le_bytes(load[4..].try_into().unwrap()) as usize, times.constant());
        }
    }

    #[test]
    fn a_batch_stays_real_four_times_as_far_unless_told() {
        assert_eq!(batch_choice(None, false), Some(4.0));
        assert_eq!(batch_choice(None, true), None, "the title's distances are asked for");
        assert_eq!(batch_choice(Some(" 2.5 "), true), Some(2.5));
        assert_eq!(batch_choice(Some(""), false), Some(4.0));
        for off in ["1", "0", "off", "Stock"] {
            assert_eq!(batch_choice(Some(off), false), None, "{off}");
        }
        for unknown in ["17", "0.5", "NaN", "far"] {
            assert_eq!(batch_choice(Some(unknown), false), Some(4.0), "{unknown}");
        }
    }

    /// Our instruction is as long as the title's and reads its number where it is.
    #[test]
    fn the_batch_load_reads_our_number() {
        let load = batch_load(0x1000, 0x2000).unwrap();
        assert_eq!((&load[..4], load[8]), (&BATCH_OURS[..], 0x90));
        assert_eq!(0x1008 + i32::from_le_bytes(load[4..8].try_into().unwrap()) as usize, 0x2000);
        assert_eq!(batch_load(0, 1 << 32), None);
    }

    /// In the game's program: the place is as expected, each constant has its value, and the change is made once.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_programs_load_is_replaced() {
        let base = super::super::program_tests::lay_out().base;
        assert!(image::matches(base, LOAD, &STOCK) && image::matches(base, LOAD + 8, &AFTER));
        assert!(image::matches(base, BATCH, &BATCH_IS));
        for times in [Times::Two, Times::Three, Times::Four] {
            assert!(image::matches(base, times.constant(), &times.factor().to_le_bytes()), "{times:?}");
        }
        // SAFETY: nothing of the image runs.
        assert!(!unsafe { install("another build", base) });
        assert!(image::matches(base, LOAD, &STOCK) && image::matches(base, BATCH, &BATCH_IS));
        // SAFETY: the same.
        assert!(unsafe { install(image::BUILD, base) });
        assert!(image::matches(base, LOAD, &Times::Four.load()) && image::matches(base, BATCH, &BATCH_OURS));
        // SAFETY: the same.
        assert!(!unsafe { install(image::BUILD, base) });
    }
}
