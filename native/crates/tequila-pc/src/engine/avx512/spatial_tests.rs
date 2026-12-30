use super::super::has_avx512;
use super::super::tests::{Rng, engine, race, replaced};
use super::*;

type Cull = unsafe extern "win64" fn(
    *mut u32,
    *mut f32,
    u32,
    *const SpatialGrid,
    u32,
    u32,
    *const [f32; 3],
) -> u32;
type Advance = unsafe extern "win64" fn(*mut u8) -> *mut u8;

fn cull(
    ids: *mut u32,
    d2: *mut f32,
    first: u32,
    grid: &SpatialGrid,
    start: u32,
    end: u32,
    center: &[f32; 3],
) -> u32 {
    // SAFETY: the tests ask for the processor first; memory of their own.
    unsafe { radius_cull(ids, d2, first, grid, start, end, center) }
}

fn nearest_by_hand(
    ids: &mut Vec<u32>,
    d2s: &mut Vec<f32>,
    grid: &SpatialGrid,
    start: u32,
    end: u32,
    center: [f32; 3],
) {
    for i in start * 8..(end * 8).min(grid.count as u32) {
        // SAFETY: within the test's arrays.
        let [x, y, z, range] =
            [grid.xs, grid.ys, grid.zs, grid.r_sq].map(|a| unsafe { a.add(i as usize).read() });
        let (dx, dy, dz) = (x - center[0], y - center[1], z - center[2]);
        let d2 = dz.mul_add(dz, dy.mul_add(dy, dx * dx));
        if d2 <= range {
            ids.push(i);
            d2s.push(d2);
        }
    }
}

#[test]
fn what_is_near_is_found_and_nothing_else_written() {
    if !has_avx512() {
        return;
    }
    let mut rng = Rng(0x2026_1228);
    for case in 0..5000 {
        let count = 16 + rng.next() as usize % 100;
        let mut world = World::new(&mut rng, count, 50);
        // On the very edge, no number at all, and at the point itself with no range.
        let edge = rng.next() as usize % count;
        for (a, v) in world.arrays.iter_mut().zip([4.0, 2.0, 3.0, 25.0]) {
            a[edge / 16].0[edge % 16] = v;
        }
        world.arrays[case % 4][0].0[case % 16] = f32::NAN;
        let grid = world.grid(case % 2);
        let chunks = (grid.count as u32).div_ceil(8);
        let (start, end) = (rng.next() % (chunks + 1), rng.next() % (chunks + 1));
        let center = if case % 7 == 0 {
            [0.0; 3]
        } else {
            [1.0, -2.0, 3.0]
        };
        let (mut ids, mut d2s) = (vec![0xDEAD_BEEF; 3], vec![-1.0; 3]);
        nearest_by_hand(&mut ids, &mut d2s, &grid, start, end, center);
        let (mut a, mut b) = (vec![0xDEAD_BEEFu32; count + 16], vec![-1.0f32; count + 16]);
        let n = cull(
            a.as_mut_ptr(),
            b.as_mut_ptr(),
            3,
            &grid,
            start,
            end,
            &center,
        ) as usize;
        assert_eq!(a[..n], ids, "case {case}: {start}..{end}");
        assert_eq!(b[..n], d2s, "case {case}: {start}..{end}");
        assert!(a[n..].iter().all(|&x| x == 0xDEAD_BEEF) && b[n..].iter().all(|&x| x == -1.0));
    }
}

#[test]
fn advance_bitset_scan_matches_bit_by_bit_across_word_and_tail_boundaries() {
    let mut bits = vec![0u8; 32]; // 256 bits
    let set_positions = [0u32, 1, 7, 8, 63, 64, 65, 130, 199, 250, 255];
    for &p in &set_positions {
        bits[(p >> 3) as usize] |= 1u8 << (p & 7);
    }
    let mut got = Vec::new();
    let mut cur = 0u32;
    while let Some(next) = unsafe { advance_bitset_scan(bits.as_ptr(), cur, 256) } {
        got.push(next);
        cur = next + 1;
    }
    assert_eq!(got, set_positions);

    // Truncated limit excludes bits >= limit.
    assert_eq!(
        unsafe { advance_bitset_scan(bits.as_ptr(), 131, 200) },
        Some(199)
    );
    assert_eq!(
        unsafe { advance_bitset_scan(bits.as_ptr(), 200, 250) },
        None
    );
}

#[repr(align(64))]
#[derive(Clone, Copy)]
struct Block([f32; 16]);

struct World {
    arrays: [Vec<Block>; 4],
    count: usize,
}

impl World {
    /// `near`: about how many of a hundred are within their range of the middle.
    fn new(rng: &mut Rng, count: usize, near: u32) -> Self {
        let mut arrays = [0; 4].map(|_| vec![Block([0.0; 16]); count.div_ceil(16) + 1]);
        for i in 0..count {
            let here = rng.next() % 100 < near;
            for a in &mut arrays[..3] {
                a[i / 16].0[i % 16] = rng.between(-100.0, 100.0);
            }
            arrays[3][i / 16].0[i % 16] = if here {
                40_000.0
            } else {
                rng.between(0.0, 60.0)
            };
        }
        Self { arrays, count }
    }
    /// `skew`: whole eights the arrays begin later, as the engine aligns them to 32 bytes only.
    fn grid(&self, skew: usize) -> SpatialGrid {
        let [xs, ys, zs, r_sq] =
            [0, 1, 2, 3].map(|i| self.arrays[i].as_ptr().cast::<f32>().wrapping_add(skew * 8));
        SpatialGrid {
            count: (self.count - skew * 8) as i32,
            _pad: 0,
            xs,
            ys,
            zs,
            r_sq,
        }
    }
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn the_engine_leaves_out_the_same() {
    if !has_avx512() {
        return;
    }
    // SAFETY: the engine's function, which needs nothing but what it is given.
    let theirs: Cull = unsafe { engine().function(RADIUS_CULL_RVA) };
    let mut rng = Rng(0x54C0_3E02_0261_2280);
    let (mut all, mut kept) = (0, 0);
    for case in 0..20_000 {
        let count = 16 + rng.next() as usize % 300;
        let mut world = World::new(&mut rng, count, [0, 5, 50, 95, 100][case % 5]);
        if case % 3 == 0 {
            for _ in 0..8 {
                let odd = [
                    f32::NAN,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    -0.0,
                    0.0,
                    -1.0,
                    f32::MIN_POSITIVE / 4.0,
                    f32::MAX,
                ][rng.next() as usize % 8];
                let (a, i) = (rng.next() as usize % 4, rng.next() as usize % count);
                world.arrays[a][i / 16].0[i % 16] = odd;
            }
        }
        let grid = world.grid(case % 2);
        let chunks = (grid.count as u32).div_ceil(8);
        let start = rng.next() % (chunks + 1);
        let end = rng.next() % (chunks + 1);
        let center = [0; 3].map(|_| rng.between(-60.0, 60.0));
        let first = rng.next() % 5;
        let mut a = (vec![0xDEAD_BEEFu32; count + 32], vec![-1.0f32; count + 32]);
        let mut b = a.clone();
        // SAFETY: memory of the test's own, with room for the eight that the engine's writes past the last.
        let (n, m) = unsafe {
            (
                theirs(
                    a.0.as_mut_ptr(),
                    a.1.as_mut_ptr(),
                    first,
                    &grid,
                    start,
                    end,
                    &center,
                ),
                radius_cull(
                    b.0.as_mut_ptr(),
                    b.1.as_mut_ptr(),
                    first,
                    &grid,
                    start,
                    end,
                    &center,
                ),
            )
        };
        assert_eq!(n, m, "case {case}: {start}..{end} of {}", grid.count);
        let n = n as usize;
        assert_eq!(a.0[..n], b.0[..n], "case {case}");
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&a.1[..n]), bits(&b.1[..n]), "case {case}");
        assert!(
            b.0[n..].iter().all(|&x| x == 0xDEAD_BEEF) && b.1[n..].iter().all(|&x| x == -1.0),
            "case {case}: past the last"
        );
        all += end.saturating_sub(start) as usize * 8;
        kept += n - first as usize;
    }
    assert!(kept > all / 10 && kept < all, "{kept} of {all}");
}

/// What the iterator reads of a grid, and the function table its bits are asked through.
struct Walk {
    grid: [u64; 14],
    table: Box<[usize; 32]>,
    bits: Vec<u8>,
}

impl Walk {
    fn new(bits: Vec<u8>, limit: u32, ask: usize) -> Self {
        let mut table = Box::new([0usize; 32]);
        table[0xF0 / 8] = ask;
        let mut grid = [0u64; 14];
        grid[0] = table.as_ptr() as u64;
        grid[1] = 0x25 << 32;
        grid[2] = u64::from(limit);
        grid[12] = bits.as_ptr() as u64;
        Self { grid, table, bits }
    }
    fn all(&self, f: Advance) -> Vec<u32> {
        assert_ne!(self.table[0xF0 / 8], 0);
        let mut iter = [self.grid.as_ptr() as u64, 0xFFFF_FFFF | 0xABCD << 32];
        let mut seen = Vec::new();
        loop {
            // SAFETY: an iterator and a grid of the test's own.
            assert_eq!(
                unsafe { f(iter.as_mut_ptr().cast()) },
                iter.as_mut_ptr().cast()
            );
            if iter[0] == 0 {
                assert_eq!(iter[1], 0xFFFF_FFFF);
                return seen;
            }
            assert_eq!(iter[1] >> 32, 0xABCD);
            seen.push(iter[1] as u32);
        }
    }
}

fn bits(rng: &mut Rng, count: u32, of_a_thousand: u32) -> Vec<u8> {
    let mut bits = vec![0u8; (count as usize).div_ceil(8)];
    for i in 0..count {
        bits[i as usize / 8] |= u8::from(rng.next() % 1000 < of_a_thousand) << (i % 8);
    }
    bits
}

/// A question that is none of the engine's two.
unsafe extern "win64" fn other(grid: *const u8, handle: u32) -> u8 {
    assert_eq!(handle >> 22, 0x25);
    // SAFETY: the test's grid.
    let bits = unsafe { grid.add(0x60).cast::<*const u8>().read() };
    let i = handle & 0x3F_FFFF;
    // SAFETY: within the test's bits.
    unsafe { bits.add(i as usize / 8).read() >> (i % 8) & 1 }
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn the_engine_walks_to_the_same_places() {
    let base = engine().base;
    set_image_base(base);
    // SAFETY: the engine's function, which needs nothing but what it is given.
    let theirs: Advance = unsafe { engine().function(ADVANCE_GRID_RVA) };
    let mut rng = Rng(0x4EAA_7602_0261_2280);
    let mut seen = 0;
    for case in 0..6000 {
        let limit = rng.next() % 700;
        let ask = [
            base + BITSET_VTABLE_FN_A_RVA,
            base + BITSET_VTABLE_FN_B_RVA,
            other as *const () as usize,
        ][case % 3];
        let walk = Walk::new(
            bits(&mut rng, limit, [0, 5, 100, 600, 1000][case % 5]),
            limit,
            ask,
        );
        let theirs = walk.all(theirs);
        assert_eq!(walk.all(advance_grid), theirs, "case {case}, {limit}");
        seen += theirs.len();
    }
    assert!(seen > 100_000);
    // Past the 4,194,303 places a handle can name: the last of them is never one, and then the bits begin anew.
    let mut many = vec![0u8; 0x40_0000 / 8];
    for i in [0usize, 9, 0x3F_FFFE, 0x3F_FFFF] {
        many[i / 8] |= 1 << (i % 8);
    }
    let walk = Walk::new(many, 0x40_0010, base + BITSET_VTABLE_FN_A_RVA);
    assert_eq!(walk.bits.len(), 0x8_0000);
    let places = walk.all(theirs);
    assert_eq!(places, [0, 9, 0x3F_FFFE, 0x40_0000, 0x40_0009]);
    assert_eq!(walk.all(advance_grid), places);
    let mut walk = walk;
    walk.bits[0x7_FFFF] = 0x80;
    let places = walk.all(theirs);
    assert_eq!(places, [0, 9, 0x40_0000, 0x40_0009]);
    assert_eq!(walk.all(advance_grid), places);
}

#[test]
#[ignore = "a measurement; needs the game's program (TEQUILA_TEST_PROGRAM), --release"]
fn race_the_engine_through_the_world() {
    if !has_avx512() {
        return;
    }
    let base = engine().base;
    set_image_base(base);
    // SAFETY: as in the tests above.
    let (theirs, walk_theirs): (Cull, Advance) = unsafe {
        (
            engine().function(RADIUS_CULL_RVA),
            engine().function(ADVANCE_GRID_RVA),
        )
    };
    // SAFETY: the same functions, replaced.
    let (ours, walk_ours): (Cull, Advance) = unsafe {
        (
            replaced().function(RADIUS_CULL_RVA),
            replaced().function(ADVANCE_GRID_RVA),
        )
    };
    let mut rng = Rng(5);
    for (count, near) in [
        (8, 20),
        (16, 20),
        (64, 20),
        (256, 2),
        (256, 20),
        (256, 80),
        (4096, 2),
        (4096, 20),
        (4096, 80),
    ] {
        for skew in [0, 1] {
            let world = World::new(&mut rng, count + 8, near);
            let grid = world.grid(skew);
            let (mut ids, mut d2) = (vec![0u32; count + 64], vec![0f32; count + 64]);
            let (ids, d2) = (ids.as_mut_ptr(), d2.as_mut_ptr());
            // SAFETY: as above.
            let run = |f: Cull| {
                (0..64)
                    .map(|i| unsafe {
                        f(
                            ids,
                            d2,
                            0,
                            &grid,
                            0,
                            count as u32 / 8,
                            &[i as f32, 0.0, 0.0],
                        )
                    })
                    .fold(0u32, u32::wrapping_add)
            };
            let what = format!(
                "cull {count}, {near}% near, {}",
                if skew == 0 {
                    "on 64 bytes"
                } else {
                    "on 32 bytes"
                }
            );
            race(&what, 64, || run(theirs), || run(ours));
        }
    }
    for (limit, taken) in [
        (64, 900),
        (1024, 900),
        (1024, 500),
        (1024, 100),
        (16384, 10),
    ] {
        let walk = Walk::new(
            bits(&mut rng, limit, taken),
            limit,
            base + BITSET_VTABLE_FN_A_RVA,
        );
        let steps = walk.all(walk_theirs).len() + 1;
        let run = |f: Advance| {
            let mut iter = [walk.grid.as_ptr() as u64, 0xFFFF_FFFF];
            let mut n = 0u32;
            while iter[0] != 0 {
                // SAFETY: as above.
                unsafe { f(iter.as_mut_ptr().cast()) };
                n = n.wrapping_add(iter[1] as u32);
            }
            n
        };
        race(
            &format!("next of {limit} places, {}% taken", f64::from(taken) / 10.0),
            steps,
            || run(walk_theirs),
            || run(walk_ours),
        );
    }
}
