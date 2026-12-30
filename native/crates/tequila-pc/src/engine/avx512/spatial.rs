//! The engine's culling by distance: which of many things, laid out as arrays of x, y, z and squared range, lie within their range of a point
//! (`+0x54c03e0`), and the walk over the taken places of the grid that holds them (`+0x4eaa760`, called from 67 places).
//!
//! From larp-more-better v0.9.1 (`crates/larp-recomp/src/spatial.rs`, GPL-3.0-or-later). Another way than there: what is found is compressed in a
//! register and not on its way to memory.
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use super::{Kernel, Whole};

const RADIUS_CULL_RVA: usize = 0x54c_03e0;
const ADVANCE_GRID_RVA: usize = 0x4ea_a760;
/// The engine's two functions that only ask a bit whether a place is taken: for these the bits are read here.
const BITSET_VTABLE_FN_A_RVA: usize = 0x5ea_fc40;
const BITSET_VTABLE_FN_B_RVA: usize = 0x23c_73d0;

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

pub(super) fn set_image_base(base: usize) {
    IMAGE_BASE.store(base, Relaxed);
}

pub(super) const KERNELS: [Kernel; 2] = [
    Kernel {
        what: "culling by distance",
        whole: Whole {
            rva: RADIUS_CULL_RVA,
            bytes: 327,
            hash: "bdded1a826987723709702497ffe21d968cc6ca0d314df0a7274915fc8c48f83",
        },
        ours: || radius_cull as *const () as usize,
    },
    Kernel {
        what: "the next place of the grid",
        whole: Whole {
            rva: ADVANCE_GRID_RVA,
            bytes: 177,
            hash: "6388181ca0edced8bd6d8768555c2a2aaeb993942adbc467a6cf703d6ccd8b37",
        },
        ours: || advance_grid as *const () as usize,
    },
];

/// The engine's arrays, padded to whole blocks of 8.
#[repr(C)]
struct SpatialGrid {
    count: i32,
    _pad: u32,
    xs: *const f32,
    ys: *const f32,
    zs: *const f32,
    r_sq: *const f32,
}

/// In the place of `+0x54c03e0`: 16 things at a time, and the last 8 alone if their number is odd.
///
/// # Safety
/// The engine's own call, on a processor with AVX-512: the arrays reach to `end_chunk` eights, and there is room for all that can be found.
#[target_feature(enable = "avx512f")]
unsafe extern "win64" fn radius_cull(
    out_indices: *mut u32,
    out_dist_sq: *mut f32,
    dst_base_idx: u32,
    grid: *const SpatialGrid,
    start_chunk: u32,
    end_chunk: u32,
    center: *const [f32; 3],
) -> u32 {
    use std::arch::x86_64::*;

    if start_chunk >= end_chunk {
        return dst_base_idx;
    }
    // SAFETY: by contract, for all of it.
    unsafe {
        let SpatialGrid {
            count,
            xs,
            ys,
            zs,
            r_sq,
            ..
        } = grid.read();
        let [cx, cy, cz] = center.read_unaligned().map(|c| _mm512_set1_ps(c));
        let count = _mm512_set1_epi32(count);
        let mut ids = _mm512_add_epi32(
            _mm512_set1_epi32(start_chunk.wrapping_mul(8) as i32),
            _mm512_set_epi32(15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0),
        );
        let mut out = dst_base_idx;
        // (Lanes past `of` are noughts, which a range of nought would let in.)
        let mut block = |x, y, z, range, ids, of: u16| {
            let (dx, dy, dz) = (
                _mm512_sub_ps(x, cx),
                _mm512_sub_ps(y, cy),
                _mm512_sub_ps(z, cz),
            );
            let d2 = _mm512_fmadd_ps(dz, dz, _mm512_fmadd_ps(dy, dy, _mm512_mul_ps(dx, dx)));
            let found = _mm512_cmp_ps_mask::<_CMP_LE_OQ>(d2, range)
                & _mm512_cmpgt_epi32_mask(count, ids)
                & of;
            if found != 0 {
                // Compressed in a register and stored under a mask: straight to memory it is slower on Zen 5 too. Nothing past the last one found
                // is written; the engine's own leaves up to eight that mean nothing there.
                let n = found.count_ones();
                let first = (u32::from(u16::MAX) >> (16 - n)) as u16;
                _mm512_mask_storeu_epi32(
                    out_indices.add(out as usize).cast(),
                    first,
                    _mm512_maskz_compress_epi32(found, ids),
                );
                _mm512_mask_storeu_ps(
                    out_dist_sq.add(out as usize),
                    first,
                    _mm512_maskz_compress_ps(found, d2),
                );
                out = out.wrapping_add(n);
            }
        };
        let mut at = start_chunk as usize * 8;
        let end = end_chunk as usize * 8;
        while end - at >= 16 {
            let [x, y, z, range] = [xs, ys, zs, r_sq].map(|a| _mm512_loadu_ps(a.add(at)));
            block(x, y, z, range, ids, u16::MAX);
            ids = _mm512_add_epi32(ids, _mm512_set1_epi32(16));
            at += 16;
        }
        if at < end {
            let [x, y, z, range] =
                [xs, ys, zs, r_sq].map(|a| _mm512_zextps256_ps512(_mm256_loadu_ps(a.add(at))));
            block(x, y, z, range, ids, 0xFF);
        }
        out
    }
}

type SpatialGridCheckFn = unsafe extern "win64" fn(*const u8, u32) -> u8;

/// Fast 64-bit `trailing_zeros()` bitset scan used by `CULL_AdvanceSpatialGridIterator`
/// for the inline occupancy bitset path (`vtable[+0xf0]` is `0x145eafc40` or `0x1423c73d0`).
#[inline]
unsafe fn advance_bitset_scan(bitset: *const u8, mut idx: u32, limit: u32) -> Option<u32> {
    while idx < limit {
        let masked = idx & 0x3f_ffff;
        if masked == 0x3f_ffff {
            idx = idx.wrapping_add(1);
            continue;
        }
        // Scan up to the end of this 4M-element chunk or `limit`, whichever comes first.
        let chunk_rem = 0x3f_ffff - masked;
        let run_end = idx.saturating_add(chunk_rem).min(limit);
        let max_masked_exclusive = (run_end - idx) + masked;
        let last_valid_byte = ((max_masked_exclusive - 1) >> 3) as usize;

        let mut cur_bit = masked as usize;
        let end_bit = max_masked_exclusive as usize;
        while cur_bit < end_bit {
            let byte_idx = cur_bit >> 3;
            let bit_in_byte = cur_bit & 7;
            // Read 8 bytes via `u64` whenever 8 full bytes lie within `[0..=last_valid_byte]`.
            if byte_idx + 7 <= last_valid_byte {
                // SAFETY: `byte_idx + 7 <= last_valid_byte` guarantees all 8 bytes are in bounds.
                let word =
                    unsafe { (bitset.add(byte_idx) as *const u64).read_unaligned() } >> bit_in_byte;
                if word != 0 {
                    let found_bit = cur_bit + word.trailing_zeros() as usize;
                    if found_bit < end_bit {
                        return Some(idx + (found_bit as u32 - masked));
                    }
                    break;
                }
                cur_bit += 64 - bit_in_byte;
            } else {
                // SAFETY: `byte_idx <= last_valid_byte`.
                let b = unsafe { bitset.add(byte_idx).read() } >> bit_in_byte;
                if b != 0 {
                    let found_bit = cur_bit + b.trailing_zeros() as usize;
                    if found_bit < end_bit {
                        return Some(idx + (found_bit as u32 - masked));
                    }
                    break;
                }
                cur_bit += 8 - bit_in_byte;
            }
        }
        idx = run_end;
    }
    None
}

/// In the place of `+0x4eaa760`: the bits are read 64 at a time and not one by one.
///
/// Gives the iterator back, as the engine's own does on every way out.
///
/// # Safety
/// The engine's own call.
unsafe extern "win64" fn advance_grid(iter: *mut u8) -> *mut u8 {
    let base = IMAGE_BASE.load(Relaxed);
    let fast_a = base + BITSET_VTABLE_FN_A_RVA;
    let fast_b = base + BITSET_VTABLE_FN_B_RVA;
    // SAFETY: verified instruction-by-instruction against `+0x4eaa760`.
    unsafe {
        let grid = (iter as *const *const u8).read();
        let limit = (grid.add(0x10) as *const u32).read();
        let next_idx = (iter.add(0x08) as *const u32).read().wrapping_add(1);
        if next_idx >= limit {
            (iter as *mut u64).write(0);
            (iter.add(0x08) as *mut u64).write(0xffff_ffffu64);
            return iter;
        }
        let vtable = (grid as *const *const usize).read();
        let check_fn_addr = vtable.add(0xf0 / 8).read();
        if check_fn_addr == fast_a || check_fn_addr == fast_b {
            let bitset = (grid.add(0x60) as *const *const u8).read();
            // Most often the very next one is taken: no words then.
            let masked = next_idx & 0x3f_ffff;
            if masked != 0x3f_ffff
                && bitset.add((masked >> 3) as usize).read() >> (masked & 7) & 1 != 0
            {
                (iter.add(0x08) as *mut u32).write(next_idx);
                return iter;
            }
            if let Some(found) = advance_bitset_scan(bitset, next_idx, limit) {
                (iter.add(0x08) as *mut u32).write(found);
            } else {
                (iter as *mut u64).write(0);
                (iter.add(0x08) as *mut u64).write(0xffff_ffffu64);
            }
            return iter;
        }

        let check_fn: SpatialGridCheckFn = std::mem::transmute(check_fn_addr);
        let mut idx = next_idx;
        loop {
            (iter.add(0x08) as *mut u32).write(idx);
            let cur_grid = (iter as *const *const u8).read();
            let cur_limit = (cur_grid.add(0x10) as *const u32).read();
            if idx >= cur_limit {
                (iter as *mut u64).write(0);
                (iter.add(0x08) as *mut u64).write(0xffff_ffffu64);
                return iter;
            }
            let handle =
                (((cur_grid.add(0x0c) as *const u32).read() & 0x3f) << 22) | (idx & 0x3f_ffff);
            if check_fn(cur_grid, handle) != 0 {
                return iter;
            }
            idx = (iter.add(0x08) as *const u32).read().wrapping_add(1);
        }
    }
}

#[cfg(test)]
#[path = "spatial_tests.rs"]
mod tests;
