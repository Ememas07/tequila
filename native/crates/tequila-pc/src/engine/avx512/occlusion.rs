//! The engine's occlusion culling on the processor (`CPreScanGraph`): big near things are drawn into a small depth picture, and what lies behind them
//! is left out of the frame. Four functions, from the vertices of a mesh to the depth of a tile, each to the last bit as the engine's own:
//!
//! - `+0x4de9760` transforms a mesh's vertices and sorts its triangles into 4 x 3 tiles. The setup of a triangle is part of the loop, not a call.
//! - `+0x4de98b0` is that setup for one triangle (the clipped meshes still call it): all 12 tiles are tested in one register.
//! - `+0x52836e0` draws small triangles: a row of 16 depths at once.
//! - `+0x5283bf0` draws large ones: all 16 parts of a tile are tested in one register, rows of 32 depths take two, and nothing is kept on the stack.
//!
//! From larp-more-better v0.9.1 (`crates/larp-recomp/src/occlusion.rs`, GPL-3.0-or-later). Not here: its versions for AVX2 outside the tests (the
//! engine's own functions are AVX2 already).
use std::arch::x86_64::*;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use super::tally::ThreadTally;
use super::{Kernel, Whole};

/// Image RVA of `OCC_TransformAndBinMesh` (`0x144de9760 - 0x140000000`).
pub(super) const OCC_TRANSFORM_AND_BIN_MESH_RVA: usize = 0x4de_9760;
/// Image RVA of `OCC_SetupAndBinTriangle` (`0x144de98b0 - 0x140000000`).
pub(super) const OCC_SETUP_AND_BIN_TRIANGLE_RVA: usize = 0x4de_98b0;
/// Image RVA of `OCC_RasterizeSmallTriangles` (`0x1452836e0 - 0x140000000`).
pub(super) const OCC_RASTERIZE_SMALL_RVA: usize = 0x528_36e0;
/// Image RVA of `OCC_RasterizeLargeTriangles` (`0x145283bf0 - 0x140000000`).
pub(super) const OCC_RASTERIZE_LARGE_RVA: usize = 0x528_3bf0;

/// Guest RVA of the near-plane clipped mesh path invoked by `+0x4de9760` when `clip_flag != 0`.
const OCC_CLIP_AND_BIN_MESH_RVA: usize = 0x4de_a190;

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

const MESHES: usize = 0;
const TRIS_BINNED: usize = 1;
const TILE_WRITES: usize = 2;
const LARGE_SUBTILES: usize = 3;
const DEPTH_BLOCKS_WRITTEN: usize = 4;
const DEPTH_BLOCKS_SKIPPED: usize = 5;

static TALLY: ThreadTally<6> = ThreadTally::new();

/// What the replaced functions did since the start, over all threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct OcclusionCounts {
    pub meshes: u64,
    pub tris_binned: u64,
    pub tile_writes: u64,
    pub large_subtiles: u64,
    pub depth_blocks_written: u64,
    pub depth_blocks_skipped: u64,
}

/// Sums the per-thread counts.
pub(super) fn counts() -> OcclusionCounts {
    let totals = TALLY.totals();
    OcclusionCounts {
        meshes: totals[MESHES],
        tris_binned: totals[TRIS_BINNED],
        tile_writes: totals[TILE_WRITES],
        large_subtiles: totals[LARGE_SUBTILES],
        depth_blocks_written: totals[DEPTH_BLOCKS_WRITTEN],
        depth_blocks_skipped: totals[DEPTH_BLOCKS_SKIPPED],
    }
}

fn count_direct_triangle(tiles_hit: u32) -> u64 {
    if tiles_hit == 0 {
        return 0;
    }
    TALLY.add([(TRIS_BINNED, 1), (TILE_WRITES, u64::from(tiles_hit))]);
    1
}

fn count_large_blocks(subtiles: u64, blocks: u64, written: u64) {
    if subtiles != 0 {
        TALLY.add([
            (LARGE_SUBTILES, subtiles),
            (DEPTH_BLOCKS_WRITTEN, written),
            (DEPTH_BLOCKS_SKIPPED, blocks - written),
        ]);
    }
}

type ClipAndBinMeshFn =
    unsafe extern "win64" fn(*mut u8, *const [f32; 4], *const u8, i32, i32, *mut u8, i32) -> i32;

/// 16-byte aligned 4-float vector for transformed vertex staging.
#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct AlignedVec4([f32; 4]);

/// `CPreScanGraph` byte offsets verified from `+0x4de9760` and `+0x4de98b0`.
const GRAPH_COUNTS_LARGE_OFF: usize = 0x00;
const GRAPH_COUNTS_SMALL_OFF: usize = 0x30;
const GRAPH_MATRIX_OFF: usize = 0x60;
#[cfg(test)]
const GRAPH_Z_SCALE_OFF: usize = 0xcc; // matrix + 0x6c
const GRAPH_Z_THRESH_OFF: usize = 0xf0;
const GRAPH_FLAGS_OFF: usize = 0xf4;
const GRAPH_TRI_COUNT_OFF: usize = 0xf8;
const GRAPH_TILE_LISTS_OFF: usize = 0xfc;
const GRAPH_TILE_STRIDE: usize = 0xe00;
const GRAPH_TRI_BUFFER_OFF: usize = 0xa900;
const MAX_BATCH_TRIS: i32 = 0x700;

/// Exact 2-step Newton-Raphson reciprocal matching retail `vrcpps` + `vfmsub` + `vfnmadd`:
/// ```text
/// r0 = vrcpps(x)
/// e0 = r0 * x - 1.0
/// r1 = -(e0 * r0) + r0
/// e1 = x * r1 - 1.0
/// r2 = -(e1 * r1) + r1
/// ```
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn rcp_nr2_ps(x: __m128, one: __m128) -> __m128 {
    // Keep the signs of propagated NaNs identical to the retail NR steps.
    // Negating an operand before an ordinary FMA can flip the payload sign.
    let mut result = x;
    unsafe {
        core::arch::asm!(
            "vrcpps {r}, {x}",
            "vmovaps {tmp}, {r}",
            "vfmsub213ps {tmp}, {x}, {one}",
            "vfnmadd132ps {tmp}, {r}, {r}",
            "vfmsub213ps {x}, {tmp}, {one}",
            "vfnmadd132ps {x}, {tmp}, {tmp}",
            x = inout(xmm_reg) result,
            one = in(xmm_reg) one,
            r = out(xmm_reg) _,
            tmp = out(xmm_reg) _,
            options(nomem, nostack)
        );
    }
    result
}
#[inline]
#[target_feature(enable = "avx512f")]
fn kept_out_of_loop_hoisting(mut value: __m512) -> __m512 {
    unsafe {
        core::arch::asm!("/* {0} */", inout(zmm_reg) value, options(nomem, nostack, preserves_flags));
    }
    value
}

// LLVM may contract fmsub as fmadd(a, b, -c) in debug builds. Flipping
// the sign of a NaN addend changes the stored triangle payload. Pin the
// retail instruction and operand order at +0x4de9b3a and +0x4de9b4d.
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn slope_numerator(mut a: __m128, b: __m128, c: __m128) -> __m128 {
    unsafe {
        core::arch::asm!(
            "vfmsub213ps {a}, {b}, {c}",
            a = inout(xmm_reg) a,
            b = in(xmm_reg) b,
            c = in(xmm_reg) c,
            options(nomem, nostack)
        );
    }
    a
}

/// 4-wide batched vertex transform (`+0x4dea0f0` clean-room equivalent).
/// Uses a single 128-bit `vrcpps` + 2-step NR across 4 `w` values at a time so
/// every output lane is 0-ULP bit-identical to the scalar-loop retail `0x4dea0f0`.
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn transform_vertices(
    mat_ptr: *const u8,
    verts_in: *const [f32; 4],
    verts_out: *mut AlignedVec4,
    vert_count: i32,
) {
    if vert_count <= 0 {
        return;
    }
    let count = vert_count as usize;
    let r0 = unsafe { _mm_loadu_ps(mat_ptr.cast()) };
    let r1 = unsafe { _mm_loadu_ps(mat_ptr.add(0x10).cast()) };
    let r2 = unsafe { _mm_loadu_ps(mat_ptr.add(0x20).cast()) };
    let r3 = unsafe { _mm_loadu_ps(mat_ptr.add(0x30).cast()) };
    let z_scale = unsafe { _mm_broadcast_ss(&*(mat_ptr.add(0x6c) as *const f32)) };
    let one = _mm_set1_ps(1.0);

    let mut i = 0usize;
    while i + 4 <= count {
        let p0 = unsafe {
            let vp = verts_in.add(i) as *const f32;
            let x = _mm_broadcast_ss(&*vp);
            let y = _mm_broadcast_ss(&*vp.add(1));
            let z = _mm_broadcast_ss(&*vp.add(2));
            _mm_fmadd_ps(z, r2, _mm_fmadd_ps(y, r1, _mm_fmadd_ps(x, r0, r3)))
        };
        let p1 = unsafe {
            let vp = verts_in.add(i + 1) as *const f32;
            let x = _mm_broadcast_ss(&*vp);
            let y = _mm_broadcast_ss(&*vp.add(1));
            let z = _mm_broadcast_ss(&*vp.add(2));
            _mm_fmadd_ps(z, r2, _mm_fmadd_ps(y, r1, _mm_fmadd_ps(x, r0, r3)))
        };
        let p2 = unsafe {
            let vp = verts_in.add(i + 2) as *const f32;
            let x = _mm_broadcast_ss(&*vp);
            let y = _mm_broadcast_ss(&*vp.add(1));
            let z = _mm_broadcast_ss(&*vp.add(2));
            _mm_fmadd_ps(z, r2, _mm_fmadd_ps(y, r1, _mm_fmadd_ps(x, r0, r3)))
        };
        let p3 = unsafe {
            let vp = verts_in.add(i + 3) as *const f32;
            let x = _mm_broadcast_ss(&*vp);
            let y = _mm_broadcast_ss(&*vp.add(1));
            let z = _mm_broadcast_ss(&*vp.add(2));
            _mm_fmadd_ps(z, r2, _mm_fmadd_ps(y, r1, _mm_fmadd_ps(x, r0, r3)))
        };

        // Pack [p0.w, p1.w, p2.w, p3.w] into one XMM for a single 4-lane vrcpps + 2x NR.
        let w01 = _mm_unpackhi_ps(p0, p1); // [p0.z, p1.z, p0.w, p1.w]
        let w23 = _mm_unpackhi_ps(p2, p3); // [p2.z, p3.z, p2.w, p3.w]
        let ws = _mm_movehl_ps(w23, w01); // [p0.w, p1.w, p2.w, p3.w]
        let inv_ws = unsafe { rcp_nr2_ps(ws, one) };

        let iw0 = _mm_shuffle_ps::<0x00>(inv_ws, inv_ws);
        let iw1 = _mm_shuffle_ps::<0x55>(inv_ws, inv_ws);
        let iw2 = _mm_shuffle_ps::<0xaa>(inv_ws, inv_ws);
        let iw3 = _mm_shuffle_ps::<0xff>(inv_ws, inv_ws);

        let o0 = _mm_blend_ps::<0x04>(_mm_mul_ps(iw0, p0), _mm_mul_ps(p0, z_scale));
        let o1 = _mm_blend_ps::<0x04>(_mm_mul_ps(iw1, p1), _mm_mul_ps(p1, z_scale));
        let o2 = _mm_blend_ps::<0x04>(_mm_mul_ps(iw2, p2), _mm_mul_ps(p2, z_scale));
        let o3 = _mm_blend_ps::<0x04>(_mm_mul_ps(iw3, p3), _mm_mul_ps(p3, z_scale));

        unsafe {
            _mm_store_ps(verts_out.add(i).cast(), o0);
            _mm_store_ps(verts_out.add(i + 1).cast(), o1);
            _mm_store_ps(verts_out.add(i + 2).cast(), o2);
            _mm_store_ps(verts_out.add(i + 3).cast(), o3);
        }
        i += 4;
    }

    while i < count {
        unsafe {
            let vp = verts_in.add(i) as *const f32;
            let x = _mm_broadcast_ss(&*vp);
            let y = _mm_broadcast_ss(&*vp.add(1));
            let z = _mm_broadcast_ss(&*vp.add(2));
            let p = _mm_fmadd_ps(z, r2, _mm_fmadd_ps(y, r1, _mm_fmadd_ps(x, r0, r3)));
            let w = _mm_shuffle_ps::<0xff>(p, p);
            let inv_w = rcp_nr2_ps(w, one);
            let out = _mm_blend_ps::<0x04>(_mm_mul_ps(inv_w, p), _mm_mul_ps(p, z_scale));
            _mm_store_ps(verts_out.add(i).cast(), out);
        }
        i += 1;
    }
}

/// Inlined exact pixel-coverage test (`+0x4de9f00`) — AVX2+FMA version.
#[cfg(test)]
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn has_pixel_coverage_avx2(c: __m128, a: __m128, b: __m128, bbox: __m128) -> bool {
    let two = _mm_set1_ps(2.0);
    // Exact retail check at +0x4de9f31: vshufps(bbox, bbox, 0xfe) - bbox <= 2.0 on lanes 0..1.
    let diff = _mm_sub_ps(_mm_shuffle_ps::<0xfe>(bbox, bbox), bbox);
    let cmp = _mm_cmp_ps::<_CMP_LE_OS>(diff, two);
    if (!_mm_movemask_ps(cmp) & 3) != 0 {
        return true;
    }

    let sub_y = _mm_set_ps(0.5, 0.5, 0.0, 0.0);
    let sub_x = _mm_set_ps(0.5, 0.0, 0.5, 0.0);
    let sign = _mm_set1_ps(-0.0);
    let sign256 = _mm256_set1_ps(-0.0);

    let a0 = _mm_shuffle_ps::<0x00>(a, a);
    let a1 = _mm_shuffle_ps::<0x55>(a, a);
    let a2 = _mm_shuffle_ps::<0xaa>(a, a);
    let b0 = _mm_shuffle_ps::<0x00>(b, b);
    let b1 = _mm_shuffle_ps::<0x55>(b, b);
    let b2 = _mm_shuffle_ps::<0xaa>(b, b);

    let off0_128 = _mm_fnmadd_ps(sub_x, b0, _mm_mul_ps(a0, sub_y));
    let off1_128 = _mm_fnmadd_ps(sub_x, b1, _mm_mul_ps(a1, sub_y));
    let off2_128 = _mm_fnmadd_ps(sub_x, b2, _mm_mul_ps(a2, sub_y));

    let mut off0 = _mm256_set_m128(off0_128, off0_128);
    let mut off1 = _mm256_set_m128(off1_128, off1_128);
    let mut off2 = _mm256_set_m128(off2_128, off2_128);

    let neg_b_128 = _mm_xor_ps(b, sign);
    let neg_b = _mm256_set_m128(neg_b_128, neg_b_128);

    let bx = _mm_shuffle_ps::<0x00>(bbox, bbox);
    let by = _mm_shuffle_ps::<0xaa>(bbox, bbox);
    let base_128 = _mm_fnmadd_ps(b, bx, _mm_fmadd_ps(by, a, c));
    let base = _mm256_set_m128(base_128, base_128);
    let q01 = _mm256_fmadd_ps(
        neg_b,
        _mm256_set_ps(1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0),
        base,
    );

    let e0 = _mm256_shuffle_ps::<0x00>(q01, q01);
    let e1 = _mm256_shuffle_ps::<0x55>(q01, q01);
    let e2 = _mm256_shuffle_ps::<0xaa>(q01, q01);

    // Row 0
    let m0 = _mm256_cmp_ps::<_CMP_LT_OS>(_mm256_xor_ps(off0, sign256), e0);
    let m1 = _mm256_cmp_ps::<_CMP_LT_OS>(_mm256_xor_ps(off1, sign256), e1);
    let m2 = _mm256_cmp_ps::<_CMP_LT_OS>(_mm256_xor_ps(off2, sign256), e2);
    if _mm256_testz_ps(_mm256_and_ps(m1, m2), m0) == 0 {
        return true;
    }

    let neg_a = _mm_xor_ps(a, sign);
    let da0 = _mm256_broadcastss_ps(neg_a);
    let da1 = _mm256_broadcastss_ps(_mm_shuffle_ps::<0x55>(neg_a, neg_a));
    let da2 = _mm256_broadcastss_ps(_mm_shuffle_ps::<0xaa>(neg_a, neg_a));

    // Row 1
    off0 = _mm256_sub_ps(da0, off0);
    off1 = _mm256_sub_ps(da1, off1);
    off2 = _mm256_sub_ps(da2, off2);
    let m0 = _mm256_cmp_ps::<_CMP_LT_OS>(off0, e0);
    let m1 = _mm256_cmp_ps::<_CMP_LT_OS>(off1, e1);
    let m2 = _mm256_cmp_ps::<_CMP_LT_OS>(off2, e2);
    if _mm256_testz_ps(_mm256_and_ps(m1, m2), m0) == 0 {
        return true;
    }

    // Row 2
    off0 = _mm256_add_ps(off0, da0);
    off1 = _mm256_add_ps(off1, da1);
    off2 = _mm256_add_ps(off2, da2);
    let m0 = _mm256_cmp_ps::<_CMP_LT_OS>(off0, e0);
    let m1 = _mm256_cmp_ps::<_CMP_LT_OS>(off1, e1);
    let m2 = _mm256_cmp_ps::<_CMP_LT_OS>(off2, e2);
    if _mm256_testz_ps(_mm256_and_ps(m1, m2), m0) == 0 {
        return true;
    }

    // Row 3
    off0 = _mm256_add_ps(off0, da0);
    off1 = _mm256_add_ps(off1, da1);
    off2 = _mm256_add_ps(off2, da2);
    let m0 = _mm256_cmp_ps::<_CMP_LT_OS>(off0, e0);
    let m1 = _mm256_cmp_ps::<_CMP_LT_OS>(off1, e1);
    let m2 = _mm256_cmp_ps::<_CMP_LT_OS>(off2, e2);
    _mm256_testz_ps(_mm256_and_ps(m1, m2), m0) == 0
}

/// Inlined exact pixel-coverage test (`+0x4de9f00`) — AVX-512 (`avx512f`) version.
/// Evaluates 2 rows (16 subpixel samples) per ZMM iteration via opmasks.
#[target_feature(enable = "avx512f")]
#[inline]
unsafe fn has_pixel_coverage_avx512(c: __m128, a: __m128, b: __m128, bbox: __m128) -> bool {
    let two = _mm_set1_ps(2.0);
    let diff = _mm_sub_ps(_mm_shuffle_ps::<0xfe>(bbox, bbox), bbox);
    let cmp = _mm_cmp_ps::<_CMP_LE_OS>(diff, two);
    if (!_mm_movemask_ps(cmp) & 3) != 0 {
        return true;
    }

    let sub_y = _mm_set_ps(0.5, 0.5, 0.0, 0.0);
    let sub_x = _mm_set_ps(0.5, 0.0, 0.5, 0.0);
    let sign = _mm_set1_ps(-0.0);

    let a0 = _mm_shuffle_ps::<0x00>(a, a);
    let a1 = _mm_shuffle_ps::<0x55>(a, a);
    let a2 = _mm_shuffle_ps::<0xaa>(a, a);
    let b0 = _mm_shuffle_ps::<0x00>(b, b);
    let b1 = _mm_shuffle_ps::<0x55>(b, b);
    let b2 = _mm_shuffle_ps::<0xaa>(b, b);

    let off0 = _mm_fnmadd_ps(sub_x, b0, _mm_mul_ps(a0, sub_y));
    let off1 = _mm_fnmadd_ps(sub_x, b1, _mm_mul_ps(a1, sub_y));
    let off2 = _mm_fnmadd_ps(sub_x, b2, _mm_mul_ps(a2, sub_y));

    let neg_b = _mm_xor_ps(b, sign);
    let bx = _mm_shuffle_ps::<0x00>(bbox, bbox);
    let by = _mm_shuffle_ps::<0xaa>(bbox, bbox);
    let base = _mm_fnmadd_ps(b, bx, _mm_fmadd_ps(by, a, c));

    // q01 repeated in low 8 and high 8 lanes: [q0, q1, q0, q1] -> 16 samples = 2 rows x 2 quads.
    let z_base = _mm512_broadcast_f32x4(base);
    let z_neg_b = _mm512_broadcast_f32x4(neg_b);
    let z_q = _mm512_fmadd_ps(
        z_neg_b,
        _mm512_set_ps(
            1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0,
        ),
        z_base,
    );
    let e0 = _mm512_permute_ps::<0x00>(z_q);
    let e1 = _mm512_permute_ps::<0x55>(z_q);
    let e2 = _mm512_permute_ps::<0xaa>(z_q);

    let neg_a = _mm_xor_ps(a, sign);
    let da0 = _mm_shuffle_ps::<0x00>(neg_a, neg_a);
    let da1 = _mm_shuffle_ps::<0x55>(neg_a, neg_a);
    let da2 = _mm_shuffle_ps::<0xaa>(neg_a, neg_a);

    // Pack row 0 (lanes 0..7) and row 1 (lanes 8..15).
    let r0_0 = _mm_xor_ps(off0, sign);
    let r0_1 = _mm_xor_ps(off1, sign);
    let r0_2 = _mm_xor_ps(off2, sign);
    let r1_0 = _mm_sub_ps(da0, off0);
    let r1_1 = _mm_sub_ps(da1, off1);
    let r1_2 = _mm_sub_ps(da2, off2);

    let t0_01 = unsafe { pack_two_rows_512(r0_0, r1_0) };
    let t1_01 = unsafe { pack_two_rows_512(r0_1, r1_1) };
    let t2_01 = unsafe { pack_two_rows_512(r0_2, r1_2) };

    let k01 = _mm512_cmp_ps_mask::<_CMP_LT_OS>(t0_01, e0);
    let k01 = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(k01, t1_01, e1);
    let k01 = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(k01, t2_01, e2);
    if k01 != 0 {
        return true;
    }

    // Pack row 2 (lanes 0..7) and row 3 (lanes 8..15).
    let r2_0 = _mm_add_ps(r1_0, da0);
    let r2_1 = _mm_add_ps(r1_1, da1);
    let r2_2 = _mm_add_ps(r1_2, da2);
    let r3_0 = _mm_add_ps(r2_0, da0);
    let r3_1 = _mm_add_ps(r2_1, da1);
    let r3_2 = _mm_add_ps(r2_2, da2);

    let t0_23 = unsafe { pack_two_rows_512(r2_0, r3_0) };
    let t1_23 = unsafe { pack_two_rows_512(r2_1, r3_1) };
    let t2_23 = unsafe { pack_two_rows_512(r2_2, r3_2) };

    let k23 = _mm512_cmp_ps_mask::<_CMP_LT_OS>(t0_23, e0);
    let k23 = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(k23, t1_23, e1);
    let k23 = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(k23, t2_23, e2);
    k23 != 0
}

/// Builds `[a, a, b, b]` (16 floats) from two 128-bit quads using `avx512f` only.
#[target_feature(enable = "avx512f")]
#[inline]
unsafe fn pack_two_rows_512(a: __m128, b: __m128) -> __m512 {
    let z = _mm512_broadcast_f32x4(a);
    let z = _mm512_insertf32x4::<2>(z, b);
    _mm512_insertf32x4::<3>(z, b)
}

/// Core triangle setup + 4x3 tile binning (`+0x4de98b0`) — AVX2+FMA version.
#[cfg(test)]
macro_rules! setup_and_bin_triangle_avx2 {
    ($graph:expr, $v0:expr, $v1:expr, $v2:expr, $tri_out_base:expr, $local_tri_idx:expr, $base_tri_idx:expr) => {{
        let graph: *mut u8 = $graph;
        let v0: __m128 = $v0;
        let v1: __m128 = $v1;
        let v2: __m128 = $v2;
        let tri_out_base: *mut u8 = $tri_out_base;
        let local_tri_idx: i32 = $local_tri_idx;
        let base_tri_idx: i32 = $base_tri_idx;
        'bin: {
            let zero = _mm_setzero_ps();
            let t0 = _mm_unpacklo_ps(v0, v2); // [x0, x2, y0, y2]
            let t1 = _mm_unpacklo_ps(v1, zero); // [x1,  0, y1,  0]
            let xs = _mm_unpacklo_ps(t0, t1); // [x0, x1, x2,  0]
            let ys = _mm_unpackhi_ps(t0, t1); // [y0, y1, y2,  0]

            let dx = _mm_sub_ps(xs, _mm_shuffle_ps::<0xc9>(xs, xs)); // [x0-x1, x1-x2, x2-x0, 0]
            let dy = _mm_sub_ps(ys, _mm_shuffle_ps::<0xc9>(ys, ys)); // [y0-y1, y1-y2, y2-y0, 0]

            let dy0 = _mm_shuffle_ps::<0x00>(dy, dy);
            let dx2 = _mm_shuffle_ps::<0xaa>(dx, dx);
            let dy2 = _mm_shuffle_ps::<0xaa>(dy, dy);
            let dx0 = _mm_shuffle_ps::<0x00>(dx, dx);
            // area = (x0-x1)*(y2-y0) - (y0-y1)*(x2-x0)
            let area = _mm_fmsub_ps(dx0, dy2, _mm_mul_ps(dy0, dx2));
            let area_nle = _mm_cmp_ps::<_CMP_NLE_US>(area, zero);
            if _mm_testz_ps(area_nle, area_nle) != 0 {
                break 'bin 0u32;
            }

            let flags = unsafe { (graph.add(GRAPH_FLAGS_OFF) as *const u32).read() };
            let vmin = _mm_min_ps(_mm_min_ps(v0, v1), v2);
            let floor_min = _mm_round_ps::<0x01>(vmin);
            let vmax = _mm_max_ps(_mm_max_ps(v0, v1), v2);
            let extent = _mm_sub_ps(vmax, floor_min);
            let size_v = _mm_max_ss(extent, _mm_movehdup_ps(extent));
            let size = _mm_cvtss_f32(size_v);

            // Retail: `vucomiss 4.0, size; adc esi, -1` -> small iff `4.0 >= size` (not NaN).
            let is_small = 4.0_f32 >= size;

            // Retail: `vucomiss 2.0, size; jb setup` -> tiny-cull iff `2.0 >= size` (not NaN).
            let is_tiny = 2.0_f32 >= size;
            if is_tiny {
                if flags & 1 != 0 {
                    let z_thresh = unsafe { (graph.add(GRAPH_Z_THRESH_OFF) as *const f32).read() };
                    let z0 = _mm_cvtss_f32(_mm_castpd_ps(_mm_shuffle_pd::<1>(
                        _mm_castps_pd(v0),
                        _mm_castps_pd(v0),
                    )));
                    let z1 = _mm_cvtss_f32(_mm_castpd_ps(_mm_shuffle_pd::<1>(
                        _mm_castps_pd(v1),
                        _mm_castps_pd(v1),
                    )));
                    let z2 = _mm_cvtss_f32(_mm_castpd_ps(_mm_shuffle_pd::<1>(
                        _mm_castps_pd(v2),
                        _mm_castps_pd(v2),
                    )));
                    if z0 > z_thresh && z1 > z_thresh && z2 > z_thresh {
                        break 'bin 0u32;
                    }
                }
                if flags & 2 != 0 {
                    let half = _mm_set1_ps(0.5);
                    let r0 = _mm_round_ps::<0x03>(_mm_add_ps(half, v0));
                    let r1 = _mm_round_ps::<0x03>(_mm_add_ps(v1, half));
                    if (!_mm_movemask_ps(_mm_cmp_ps::<_CMP_EQ_OQ>(r0, r1)) & 3) == 0 {
                        let r2 = _mm_round_ps::<0x03>(_mm_add_ps(half, v2));
                        if (!_mm_movemask_ps(_mm_cmp_ps::<_CMP_EQ_OQ>(r2, r1)) & 3) == 0 {
                            break 'bin 0u32;
                        }
                    }
                }
            }

            let one = _mm_set1_ps(1.0);
            let sign = _mm_set1_ps(-0.0);

            // Collect [z0, z1, z2, 0] and compute 1/z via exact retail vrcpps + 2x NR.
            let zs = _mm_unpacklo_ps(_mm_unpackhi_ps(v0, v2), _mm_unpackhi_ps(v1, zero));
            let inv_z = unsafe { rcp_nr2_ps(zs, one) };

            let dz = _mm_sub_ps(inv_z, _mm_shuffle_ps::<0xc9>(inv_z, inv_z));
            let dz0 = _mm_shuffle_ps::<0x00>(dz, dz);
            let dz2 = _mm_shuffle_ps::<0xaa>(dz, dz);

            let num_x = unsafe { slope_numerator(dy0, dz2, _mm_mul_ps(dy2, dz0)) };
            let num_y = unsafe { slope_numerator(dx2, dz0, _mm_mul_ps(dz2, dx0)) };

            let inv_area = unsafe { rcp_nr2_ps(area, one) };
            let dz_dx = _mm_mul_ps(inv_area, num_x);
            let dz_dy = _mm_mul_ps(inv_area, num_y);

            let v0x = _mm_shuffle_ps::<0x00>(v0, v0);
            let v0y = _mm_shuffle_ps::<0x55>(v0, v0);
            let z_base = _mm_fmadd_ps(
                dz_dy,
                v0y,
                _mm_fmadd_ps(dz_dx, v0x, _mm_shuffle_ps::<0x00>(inv_z, inv_z)),
            );

            let edge_c = _mm_fnmadd_ps(ys, dx, _mm_mul_ps(dy, xs));

            let tri_c = _mm_insert_ps::<0x30>(edge_c, z_base);
            let neg_dz_dy = _mm_xor_ps(sign, _mm_shuffle_ps::<0x00>(dz_dy, dz_dy));
            let tri_a = _mm_blend_ps::<0x08>(dx, neg_dz_dy);
            let tri_b = _mm_insert_ps::<0x30>(dy, dz_dx);
            let tri_bbox = _mm_unpacklo_ps(floor_min, vmax);

            if is_tiny
                && (flags & 4 != 0)
                && !unsafe { has_pixel_coverage_avx2(tri_c, tri_a, tri_b, tri_bbox) }
            {
                break 'bin 0u32;
            }

            // 4x3 tile binning test (+0x4de9bf0..+0x4de9dc0)
            let area_ok = _mm_cmp_ps::<_CMP_LT_OS>(_mm_xor_ps(area, sign), area);

            let c32 = _mm_set1_ps(32.0);
            let c24 = _mm_set1_ps(24.0);
            let corner_x = _mm_and_ps(_mm_cmp_ps::<_CMP_LT_OS>(tri_b, zero), c32);
            let corner_y = _mm_and_ps(_mm_cmp_ps::<_CMP_NLT_US>(tri_a, zero), c24);
            let step_y24 = _mm_mul_ps(tri_a, c24);
            let base_e = _mm_fmsub_ps(tri_b, corner_x, _mm_mul_ps(tri_a, corner_y));

            let col_x_lo = _mm_set_ps(96.0, 64.0, 32.0, 0.0);
            let col_x_hi = _mm_set_ps(128.0, 96.0, 64.0, 32.0);

            let rhs_e0 = _mm_fnmadd_ps(
                col_x_lo,
                _mm_shuffle_ps::<0x00>(tri_b, tri_b),
                _mm_shuffle_ps::<0x00>(tri_c, tri_c),
            );
            let rhs_e1 = _mm_fnmadd_ps(
                col_x_lo,
                _mm_shuffle_ps::<0x55>(tri_b, tri_b),
                _mm_shuffle_ps::<0x55>(tri_c, tri_c),
            );
            let rhs_e2 = _mm_fnmadd_ps(
                col_x_lo,
                _mm_shuffle_ps::<0xaa>(tri_b, tri_b),
                _mm_shuffle_ps::<0xaa>(tri_c, tri_c),
            );

            let col_ok = _mm_and_ps(
                _mm_and_ps(
                    _mm_cmp_ps::<_CMP_LT_OS>(col_x_lo, _mm_shuffle_ps::<0x00>(vmax, vmax)),
                    _mm_cmp_ps::<_CMP_LT_OS>(_mm_shuffle_ps::<0x00>(floor_min, floor_min), col_x_hi),
                ),
                area_ok,
            );

            let min_y_s = _mm_movehdup_ps(floor_min);
            let max_y_s = _mm_movehdup_ps(vmax);

            // Row 0: y in [0, 24)
            let r0_s = _mm_and_ps(
                _mm_cmp_ps::<_CMP_LT_OS>(min_y_s, _mm_set_ss(24.0)),
                _mm_cmp_ps::<_CMP_LT_OS>(zero, max_y_s),
            );
            let r0_ok = _mm_shuffle_ps::<0x00>(r0_s, r0_s);
            let hit_r0 = _mm_and_ps(
                _mm_and_ps(
                    _mm_and_ps(
                        _mm_cmp_ps::<_CMP_LT_OS>(_mm_shuffle_ps::<0x00>(base_e, base_e), rhs_e0),
                        _mm_cmp_ps::<_CMP_LT_OS>(_mm_shuffle_ps::<0x55>(base_e, base_e), rhs_e1),
                    ),
                    _mm_and_ps(
                        _mm_cmp_ps::<_CMP_LT_OS>(_mm_shuffle_ps::<0xaa>(base_e, base_e), rhs_e2),
                        col_ok,
                    ),
                ),
                r0_ok,
            );

            // Row 1: y in [24, 48)
            let lhs1 = _mm_sub_ps(base_e, step_y24);
            let r1_s = _mm_and_ps(
                _mm_cmp_ps::<_CMP_LT_OS>(min_y_s, _mm_set_ss(48.0)),
                _mm_cmp_ps::<_CMP_LT_OS>(_mm_set_ss(24.0), max_y_s),
            );
            let r1_ok = _mm_shuffle_ps::<0x00>(r1_s, r1_s);
            let hit_r1 = _mm_and_ps(
                _mm_and_ps(
                    _mm_and_ps(
                        _mm_cmp_ps::<_CMP_LT_OS>(_mm_shuffle_ps::<0x00>(lhs1, lhs1), rhs_e0),
                        _mm_cmp_ps::<_CMP_LT_OS>(_mm_shuffle_ps::<0x55>(lhs1, lhs1), rhs_e1),
                    ),
                    _mm_and_ps(
                        _mm_cmp_ps::<_CMP_LT_OS>(_mm_shuffle_ps::<0xaa>(lhs1, lhs1), rhs_e2),
                        col_ok,
                    ),
                ),
                r1_ok,
            );

            // Row 2: y in [48, 72)
            let lhs2 = _mm_sub_ps(lhs1, step_y24);
            let r2_s = _mm_and_ps(
                _mm_cmp_ps::<_CMP_LT_OS>(min_y_s, _mm_set_ss(72.0)),
                _mm_cmp_ps::<_CMP_LT_OS>(_mm_set_ss(48.0), max_y_s),
            );
            let r2_ok = _mm_shuffle_ps::<0x00>(r2_s, r2_s);
            let hit_r2 = _mm_and_ps(
                _mm_and_ps(
                    _mm_and_ps(
                        _mm_cmp_ps::<_CMP_LT_OS>(_mm_shuffle_ps::<0x00>(lhs2, lhs2), rhs_e0),
                        _mm_cmp_ps::<_CMP_LT_OS>(_mm_shuffle_ps::<0x55>(lhs2, lhs2), rhs_e1),
                    ),
                    _mm_and_ps(
                        _mm_cmp_ps::<_CMP_LT_OS>(_mm_shuffle_ps::<0xaa>(lhs2, lhs2), rhs_e2),
                        col_ok,
                    ),
                ),
                r2_ok,
            );

            let k_tiles = (_mm_movemask_ps(hit_r0) as u32)
                | ((_mm_movemask_ps(hit_r1) as u32) << 4)
                | ((_mm_movemask_ps(hit_r2) as u32) << 8);
            if k_tiles == 0 {
                break 'bin 0u32;
            }

            // Write 64-byte triangle payload and scatter only to the hit tiles in `k_tiles`.
            // The sole rasterizer caller reads only `0..counts_large[t]` and `(counts_small[t]+1)..0x700`,
            // so skipping untouched tiles eliminates 9-11 dead writes + 16B->4B STLF stalls per triangle.
            let dst = unsafe { tri_out_base.offset((local_tri_idx as isize) << 6) };
            unsafe {
                _mm_storeu_ps(dst.cast(), tri_c);
                _mm_storeu_ps(dst.add(0x10).cast(), tri_a);
                _mm_storeu_ps(dst.add(0x20).cast(), tri_b);
                _mm_storeu_ps(dst.add(0x30).cast(), tri_bbox);
            }

            let tri_id = local_tri_idx.wrapping_add(base_tri_idx) as u16;
            let (counts_off, step): (usize, i32) = if is_small {
                (GRAPH_COUNTS_SMALL_OFF, -1)
            } else {
                (GRAPH_COUNTS_LARGE_OFF, 1)
            };
            let counts_ptr = unsafe { graph.add(counts_off) as *mut i32 };
            let tiles_hit = k_tiles.count_ones();
            let mut mask = k_tiles;
            while mask != 0 {
                let t = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                unsafe {
                    let count_ptr = counts_ptr.add(t);
                    let slot = count_ptr.read();
                    count_ptr.write(slot.wrapping_add(step));
                    let list_base =
                        graph.add(GRAPH_TILE_LISTS_OFF + t * GRAPH_TILE_STRIDE) as *mut u16;
                    list_base.offset(slot as isize).write(tri_id);
                }
            }
            tiles_hit
        }
    }};
}

/// Core triangle setup + 4x3 tile binning (`+0x4de98b0`) — AVX-512 (`avx512f`) version.
/// Evaluates all 12 tiles (3 rows x 4 cols) in a single 512-bit ZMM pass; only
/// the counters and lists of the tiles that are hit are written.
macro_rules! setup_and_bin_triangle_avx512 {
    ($graph:expr, $v0:expr, $v1:expr, $v2:expr, $tri_out_base:expr, $local_tri_idx:expr, $base_tri_idx:expr) => {{
        let graph: *mut u8 = $graph;
        let v0: __m128 = $v0;
        let v1: __m128 = $v1;
        let v2: __m128 = $v2;
        let tri_out_base: *mut u8 = $tri_out_base;
        let local_tri_idx: i32 = $local_tri_idx;
        let base_tri_idx: i32 = $base_tri_idx;
        'bin: {
    let zero = _mm_setzero_ps();
    let t0 = _mm_unpacklo_ps(v0, v2);
    let t1 = _mm_unpacklo_ps(v1, zero);
    let xs = _mm_unpacklo_ps(t0, t1);
    let ys = _mm_unpackhi_ps(t0, t1);

    let dx = _mm_sub_ps(xs, _mm_shuffle_ps::<0xc9>(xs, xs));
    let dy = _mm_sub_ps(ys, _mm_shuffle_ps::<0xc9>(ys, ys));

    let dy0 = _mm_shuffle_ps::<0x00>(dy, dy);
    let dx2 = _mm_shuffle_ps::<0xaa>(dx, dx);
    let dy2 = _mm_shuffle_ps::<0xaa>(dy, dy);
    let dx0 = _mm_shuffle_ps::<0x00>(dx, dx);
    let area = _mm_fmsub_ps(dx0, dy2, _mm_mul_ps(dy0, dx2));
    let area_nle = _mm_cmp_ps::<_CMP_NLE_US>(area, zero);
    if _mm_testz_ps(area_nle, area_nle) != 0 {
        break 'bin 0u32;
    }

    let flags = unsafe { (graph.add(GRAPH_FLAGS_OFF) as *const u32).read() };
    let vmin = _mm_min_ps(_mm_min_ps(v0, v1), v2);
    let floor_min = _mm_round_ps::<0x01>(vmin);
    let vmax = _mm_max_ps(_mm_max_ps(v0, v1), v2);
    let extent = _mm_sub_ps(vmax, floor_min);
    let size_v = _mm_max_ss(extent, _mm_movehdup_ps(extent));
    let size = _mm_cvtss_f32(size_v);

    let is_small = 4.0_f32 >= size;
    let is_tiny = 2.0_f32 >= size;
    if is_tiny {
        if flags & 1 != 0 {
            let z_thresh = unsafe { (graph.add(GRAPH_Z_THRESH_OFF) as *const f32).read() };
            let z0 = _mm_cvtss_f32(_mm_castpd_ps(_mm_shuffle_pd::<1>(_mm_castps_pd(v0), _mm_castps_pd(v0))));
            let z1 = _mm_cvtss_f32(_mm_castpd_ps(_mm_shuffle_pd::<1>(_mm_castps_pd(v1), _mm_castps_pd(v1))));
            let z2 = _mm_cvtss_f32(_mm_castpd_ps(_mm_shuffle_pd::<1>(_mm_castps_pd(v2), _mm_castps_pd(v2))));
            if z0 > z_thresh && z1 > z_thresh && z2 > z_thresh {
                break 'bin 0u32;
            }
        }
        if flags & 2 != 0 {
            let half = _mm_set1_ps(0.5);
            let r0 = _mm_round_ps::<0x03>(_mm_add_ps(half, v0));
            let r1 = _mm_round_ps::<0x03>(_mm_add_ps(v1, half));
            if (!_mm_movemask_ps(_mm_cmp_ps::<_CMP_EQ_OQ>(r0, r1)) & 3) == 0 {
                let r2 = _mm_round_ps::<0x03>(_mm_add_ps(half, v2));
                if (!_mm_movemask_ps(_mm_cmp_ps::<_CMP_EQ_OQ>(r2, r1)) & 3) == 0 {
                    break 'bin 0u32;
                }
            }
        }
    }

    let one = _mm_set1_ps(1.0);
    let sign = _mm_set1_ps(-0.0);

    // Keep exact retail 12-bit `vrcpps` + 2-step NR for 0-ULP parity!
    let zs = _mm_unpacklo_ps(_mm_unpackhi_ps(v0, v2), _mm_unpackhi_ps(v1, zero));
    let inv_z = unsafe { rcp_nr2_ps(zs, one) };

    let dz = _mm_sub_ps(inv_z, _mm_shuffle_ps::<0xc9>(inv_z, inv_z));
    let dz0 = _mm_shuffle_ps::<0x00>(dz, dz);
    let dz2 = _mm_shuffle_ps::<0xaa>(dz, dz);

    let num_x = unsafe { slope_numerator(dy0, dz2, _mm_mul_ps(dy2, dz0)) };
    let num_y = unsafe { slope_numerator(dx2, dz0, _mm_mul_ps(dz2, dx0)) };

    let inv_area = unsafe { rcp_nr2_ps(area, one) };
    let dz_dx = _mm_mul_ps(inv_area, num_x);
    let dz_dy = _mm_mul_ps(inv_area, num_y);

    let v0x = _mm_shuffle_ps::<0x00>(v0, v0);
    let v0y = _mm_shuffle_ps::<0x55>(v0, v0);
    let z_base = _mm_fmadd_ps(
        dz_dy,
        v0y,
        _mm_fmadd_ps(dz_dx, v0x, _mm_shuffle_ps::<0x00>(inv_z, inv_z)),
    );

    let edge_c = _mm_fnmadd_ps(ys, dx, _mm_mul_ps(dy, xs));

    let tri_c = _mm_insert_ps::<0x30>(edge_c, z_base);
    let neg_dz_dy = _mm_xor_ps(sign, _mm_shuffle_ps::<0x00>(dz_dy, dz_dy));
    let tri_a = _mm_blend_ps::<0x08>(dx, neg_dz_dy);
    let tri_b = _mm_insert_ps::<0x30>(dy, dz_dx);
    let tri_bbox = _mm_unpacklo_ps(floor_min, vmax);

    if is_tiny && (flags & 4 != 0) && !unsafe { has_pixel_coverage_avx512(tri_c, tri_a, tri_b, tri_bbox) } {
        break 'bin 0u32;
    }

    // Filter NaN / non-positive area (retail `vcmpltps(-area, area)`).
    let area_f = _mm_cvtss_f32(area);
    if !(-area_f < area_f) {
        break 'bin 0u32;
    }

    // Single-ZMM 12-tile overlap test (3 rows x 4 cols in lanes 0..11, mask 0x0FFF).
    let c32 = _mm_set1_ps(32.0);
    let c24 = _mm_set1_ps(24.0);
    let corner_x = _mm_and_ps(_mm_cmp_ps::<_CMP_LT_OS>(tri_b, zero), c32);
    let corner_y = _mm_and_ps(_mm_cmp_ps::<_CMP_NLT_US>(tri_a, zero), c24);
    let step_y24 = _mm_mul_ps(tri_a, c24);
    let lhs0 = _mm_fmsub_ps(tri_b, corner_x, _mm_mul_ps(tri_a, corner_y));
    let lhs1 = _mm_sub_ps(lhs0, step_y24);
    let lhs2 = _mm_sub_ps(lhs1, step_y24);

    let col_x_lo = _mm_set_ps(96.0, 64.0, 32.0, 0.0);
    let col_x_hi = _mm_set_ps(128.0, 96.0, 64.0, 32.0);

    let rhs_e0_128 = _mm_fnmadd_ps(col_x_lo, _mm_shuffle_ps::<0x00>(tri_b, tri_b), _mm_shuffle_ps::<0x00>(tri_c, tri_c));
    let rhs_e1_128 = _mm_fnmadd_ps(col_x_lo, _mm_shuffle_ps::<0x55>(tri_b, tri_b), _mm_shuffle_ps::<0x55>(tri_c, tri_c));
    let rhs_e2_128 = _mm_fnmadd_ps(col_x_lo, _mm_shuffle_ps::<0xaa>(tri_b, tri_b), _mm_shuffle_ps::<0xaa>(tri_c, tri_c));

    let col_ok4 = (_mm_movemask_ps(_mm_and_ps(
        _mm_cmp_ps::<_CMP_LT_OS>(col_x_lo, _mm_shuffle_ps::<0x00>(vmax, vmax)),
        _mm_cmp_ps::<_CMP_LT_OS>(_mm_shuffle_ps::<0x00>(floor_min, floor_min), col_x_hi),
    )) & 0x0f) as u16;
    let col_mask12 = col_ok4 | (col_ok4 << 4) | (col_ok4 << 8);

    let min_y_4 = _mm_shuffle_ps::<0x55>(floor_min, floor_min);
    let max_y_4 = _mm_shuffle_ps::<0x55>(vmax, vmax);
    let row_y_lo = _mm_set_ps(0.0, 48.0, 24.0, 0.0);
    let row_y_hi = _mm_set_ps(0.0, 72.0, 48.0, 24.0);
    let row_ok3 = _mm_movemask_ps(_mm_and_ps(
        _mm_cmp_ps::<_CMP_LT_OS>(min_y_4, row_y_hi),
        _mm_cmp_ps::<_CMP_LT_OS>(row_y_lo, max_y_4),
    )) & 0x07;
    let row_mask12 = (if row_ok3 & 1 != 0 { 0x000f_u16 } else { 0 })
        | (if row_ok3 & 2 != 0 { 0x00f0_u16 } else { 0 })
        | (if row_ok3 & 4 != 0 { 0x0f00_u16 } else { 0 });

    let bbox_mask12 = col_mask12 & row_mask12;
    if bbox_mask12 == 0 {
        break 'bin 0u32;
    }

    // Pack [lhs0, lhs1, lhs2, 0] into ZMM and broadcast each edge within its 128-bit row lane.
    let mut z_lhs = _mm512_broadcast_f32x4(lhs0);
    z_lhs = _mm512_insertf32x4::<1>(z_lhs, lhs1);
    z_lhs = _mm512_insertf32x4::<2>(z_lhs, lhs2);

    let k_tiles = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(
        bbox_mask12,
        _mm512_permute_ps::<0x00>(z_lhs),
        _mm512_broadcast_f32x4(rhs_e0_128),
    );
    let k_tiles = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(
        k_tiles,
        _mm512_permute_ps::<0x55>(z_lhs),
        _mm512_broadcast_f32x4(rhs_e1_128),
    );
    let k_tiles = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(
        k_tiles,
        _mm512_permute_ps::<0xaa>(z_lhs),
        _mm512_broadcast_f32x4(rhs_e2_128),
    );
    if k_tiles == 0 {
        break 'bin 0u32;
    }

    let dst = unsafe { tri_out_base.offset((local_tri_idx as isize) << 6) };
    unsafe {
        _mm_storeu_ps(dst.cast(), tri_c);
        _mm_storeu_ps(dst.add(0x10).cast(), tri_a);
        _mm_storeu_ps(dst.add(0x20).cast(), tri_b);
        _mm_storeu_ps(dst.add(0x30).cast(), tri_bbox);
    }

    let tri_id = local_tri_idx.wrapping_add(base_tri_idx) as u16;
    let (counts_off, step): (usize, i32) = if is_small {
        (GRAPH_COUNTS_SMALL_OFF, -1)
    } else {
        (GRAPH_COUNTS_LARGE_OFF, 1)
    };
    let counts_ptr = unsafe { graph.add(counts_off) as *mut i32 };
    let tiles_hit = k_tiles.count_ones();
    let mut mask = k_tiles as u32;
    while mask != 0 {
        let t = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        unsafe {
            let count_ptr = counts_ptr.add(t);
            let slot = count_ptr.read();
            count_ptr.write(slot.wrapping_add(step));
            let list_base = graph.add(GRAPH_TILE_LISTS_OFF + t * GRAPH_TILE_STRIDE) as *mut u16;
            list_base.offset(slot as isize).write(tri_id);
        }
    }
    tiles_hit
        }
    }};
}

type TransformAndBinMeshFn =
    unsafe extern "win64" fn(*mut u8, *const [f32; 4], *const u8, i32, i32, i32);

const LAST_OPEN_TRI: i32 = 0x6fd;
const STACK_VERTS: usize = 256;
const TILES: usize = 12;

unsafe fn triangles_from(graph: *mut u8, base_tri_idx: i32) -> *mut u8 {
    unsafe {
        graph
            .add(GRAPH_TRI_BUFFER_OFF)
            .offset((base_tri_idx as isize) << 6)
    }
}

unsafe fn add_triangles(graph: *mut u8, added: i32) {
    unsafe {
        let p = graph.add(GRAPH_TRI_COUNT_OFF) as *mut i32;
        p.write(p.read().wrapping_add(added));
    }
}

unsafe fn net_tile_entries(graph: *const u8) -> i32 {
    let sum = |counts_off: usize| {
        let counts = unsafe { graph.add(counts_off).cast::<[i32; TILES]>().read() };
        counts.into_iter().fold(0i32, i32::wrapping_add)
    };
    sum(GRAPH_COUNTS_LARGE_OFF).wrapping_sub(sum(GRAPH_COUNTS_SMALL_OFF))
}

#[inline(never)]
unsafe extern "win64" fn clip_and_bin_mesh(
    graph: *mut u8,
    verts_in: *const [f32; 4],
    indices: *const u8,
    index_count: i32,
    vert_count: i32,
    base_tri_idx: i32,
) {
    let img = IMAGE_BASE.load(Relaxed);
    if img == 0 {
        return;
    }
    unsafe {
        let clip_fn: ClipAndBinMeshFn = std::mem::transmute(img + OCC_CLIP_AND_BIN_MESH_RVA);
        let added = clip_fn(
            graph,
            verts_in,
            indices,
            index_count,
            vert_count,
            triangles_from(graph, base_tri_idx),
            base_tri_idx,
        );
        add_triangles(graph, added);
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
unsafe fn dispatch_mesh(
    graph: *mut u8,
    verts_in: *const [f32; 4],
    indices: *const u8,
    index_count: i32,
    vert_count: i32,
    clip_flag: u8,
    on_stack: TransformAndBinMeshFn,
    on_heap: TransformAndBinMeshFn,
) {
    unsafe {
        let base_tri_idx = (graph.add(GRAPH_TRI_COUNT_OFF) as *const i32).read();
        if base_tri_idx > LAST_OPEN_TRI {
            return;
        }
        if clip_flag != 0 {
            clip_and_bin_mesh(
                graph,
                verts_in,
                indices,
                index_count,
                vert_count,
                base_tri_idx,
            );
            return;
        }
        if index_count <= 0 {
            return;
        }
        if vert_count <= STACK_VERTS as i32 {
            on_stack(
                graph,
                verts_in,
                indices,
                index_count,
                vert_count,
                base_tri_idx,
            );
        } else {
            on_heap(
                graph,
                verts_in,
                indices,
                index_count,
                vert_count,
                base_tri_idx,
            );
        }
    }
}

/// `OCC_TransformAndBinMesh` (`+0x4de9760`) — AVX2+FMA implementation.
#[cfg(test)]
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn occ_transform_and_bin_mesh_avx2(
    graph: *mut u8,
    verts_in: *const [f32; 4],
    indices: *const u8,
    index_count: i32,
    vert_count: i32,
    base_tri_idx: i32,
    verts_out_ptr: *mut AlignedVec4,
) {
    let tri_out_base = unsafe { triangles_from(graph, base_tri_idx) };
    unsafe {
        transform_vertices(
            graph.add(GRAPH_MATRIX_OFF),
            verts_in,
            verts_out_ptr,
            vert_count,
        );
    }

    let limit = (index_count as u32) as usize;
    let mut rbx = 3usize;
    let mut emitted = 0i32;
    let tiles_before = unsafe { net_tile_entries(graph) };
    loop {
        let v0 = unsafe {
            let idx = indices.add(rbx - 3).read() as usize;
            _mm_load_ps(verts_out_ptr.add(idx).cast())
        };
        let v1 = unsafe {
            let idx = indices.add(rbx - 2).read() as usize;
            _mm_load_ps(verts_out_ptr.add(idx).cast())
        };
        let v2 = unsafe {
            let idx = indices.add(rbx - 1).read() as usize;
            _mm_load_ps(verts_out_ptr.add(idx).cast())
        };
        let tiles_hit =
            setup_and_bin_triangle_avx2!(graph, v0, v1, v2, tri_out_base, emitted, base_tri_idx);
        emitted = emitted.wrapping_add(i32::from(tiles_hit != 0));
        if rbx >= limit {
            break;
        }
        rbx += 3;
        if emitted.wrapping_add(base_tri_idx) >= MAX_BATCH_TRIS {
            break;
        }
    }

    unsafe { add_triangles(graph, emitted) };
    let tile_writes = unsafe { net_tile_entries(graph) }.wrapping_sub(tiles_before);
    TALLY.add([
        (MESHES, 1),
        (TRIS_BINNED, emitted as u64),
        (TILE_WRITES, tile_writes as u64),
    ]);
}
#[cfg(test)]
#[target_feature(enable = "avx2,fma")]
#[inline(never)]
unsafe extern "win64" fn occ_transform_and_bin_mesh_avx2_stack(
    graph: *mut u8,
    verts_in: *const [f32; 4],
    indices: *const u8,
    index_count: i32,
    vert_count: i32,
    base_tri_idx: i32,
) {
    let mut verts = std::mem::MaybeUninit::<[AlignedVec4; STACK_VERTS]>::uninit();
    unsafe {
        occ_transform_and_bin_mesh_avx2(
            graph,
            verts_in,
            indices,
            index_count,
            vert_count,
            base_tri_idx,
            verts.as_mut_ptr().cast(),
        );
    }
}
#[cfg(test)]
#[target_feature(enable = "avx2,fma")]
#[cold]
#[inline(never)]
unsafe extern "win64" fn occ_transform_and_bin_mesh_avx2_heap(
    graph: *mut u8,
    verts_in: *const [f32; 4],
    indices: *const u8,
    index_count: i32,
    vert_count: i32,
    base_tri_idx: i32,
) {
    let mut verts = vec![AlignedVec4::default(); vert_count as usize];
    unsafe {
        occ_transform_and_bin_mesh_avx2(
            graph,
            verts_in,
            indices,
            index_count,
            vert_count,
            base_tri_idx,
            verts.as_mut_ptr(),
        );
    }
}

/// `OCC_TransformAndBinMesh` (`+0x4de9760`) — AVX-512 (`avx512f`) implementation.
#[target_feature(enable = "avx512f")]
#[inline]
unsafe fn occ_transform_and_bin_mesh_avx512(
    graph: *mut u8,
    verts_in: *const [f32; 4],
    indices: *const u8,
    index_count: i32,
    vert_count: i32,
    base_tri_idx: i32,
    verts_out_ptr: *mut AlignedVec4,
) {
    let tri_out_base = unsafe { triangles_from(graph, base_tri_idx) };
    unsafe {
        transform_vertices(
            graph.add(GRAPH_MATRIX_OFF),
            verts_in,
            verts_out_ptr,
            vert_count,
        );
    }

    let limit = (index_count as u32) as usize;
    let mut rbx = 3usize;
    let mut emitted = 0i32;
    let tiles_before = unsafe { net_tile_entries(graph) };
    loop {
        let v0 = unsafe {
            let idx = indices.add(rbx - 3).read() as usize;
            _mm_load_ps(verts_out_ptr.add(idx).cast())
        };
        let v1 = unsafe {
            let idx = indices.add(rbx - 2).read() as usize;
            _mm_load_ps(verts_out_ptr.add(idx).cast())
        };
        let v2 = unsafe {
            let idx = indices.add(rbx - 1).read() as usize;
            _mm_load_ps(verts_out_ptr.add(idx).cast())
        };
        let tiles_hit =
            setup_and_bin_triangle_avx512!(graph, v0, v1, v2, tri_out_base, emitted, base_tri_idx);
        emitted = emitted.wrapping_add(i32::from(tiles_hit != 0));
        if rbx >= limit {
            break;
        }
        rbx += 3;
        if emitted.wrapping_add(base_tri_idx) >= MAX_BATCH_TRIS {
            break;
        }
    }

    unsafe { add_triangles(graph, emitted) };
    let tile_writes = unsafe { net_tile_entries(graph) }.wrapping_sub(tiles_before);
    TALLY.add([
        (MESHES, 1),
        (TRIS_BINNED, emitted as u64),
        (TILE_WRITES, tile_writes as u64),
    ]);
}
#[target_feature(enable = "avx512f")]
#[inline(never)]
unsafe extern "win64" fn occ_transform_and_bin_mesh_avx512_stack(
    graph: *mut u8,
    verts_in: *const [f32; 4],
    indices: *const u8,
    index_count: i32,
    vert_count: i32,
    base_tri_idx: i32,
) {
    let mut verts = std::mem::MaybeUninit::<[AlignedVec4; STACK_VERTS]>::uninit();
    unsafe {
        occ_transform_and_bin_mesh_avx512(
            graph,
            verts_in,
            indices,
            index_count,
            vert_count,
            base_tri_idx,
            verts.as_mut_ptr().cast(),
        );
    }
}
#[target_feature(enable = "avx512f")]
#[cold]
#[inline(never)]
unsafe extern "win64" fn occ_transform_and_bin_mesh_avx512_heap(
    graph: *mut u8,
    verts_in: *const [f32; 4],
    indices: *const u8,
    index_count: i32,
    vert_count: i32,
    base_tri_idx: i32,
) {
    let mut verts = vec![AlignedVec4::default(); vert_count as usize];
    unsafe {
        occ_transform_and_bin_mesh_avx512(
            graph,
            verts_in,
            indices,
            index_count,
            vert_count,
            base_tri_idx,
            verts.as_mut_ptr(),
        );
    }
}

/// `OCC_RasterizeSmallTriangles` (`+0x52836e0`) — AVX-512 (`avx512f`) implementation.
/// Processes all 4 quads (16 floats = 1 cache line) per row in a single 512-bit ZMM
/// with opmask `{k}{z}` folded directly into `vaddps`/`vsubps` and zero stack spills.
#[target_feature(enable = "avx512f")]
unsafe fn occ_rasterize_small_avx512(
    tri_indices: *const u16,
    tri_count: u32,
    tri_data: *const u8,
    depth_tile: *mut f32,
    tile_origin: *const [f32; 4],
) {
    if tri_count == 0 {
        return;
    }
    let orig = unsafe { _mm_loadu_ps(tile_origin.cast()) };
    let tile_xy = _mm_permute_ps::<0x50>(orig);
    let tile_xy_max = _mm_add_ps(tile_xy, _mm_set_ps(20.0, 20.0, 28.0, 28.0));

    let sub_y = _mm_set_ps(0.5, 0.5, 0.0, 0.0);
    let sub_x = _mm_set_ps(0.5, 0.0, 0.5, 0.0);
    let sign = _mm_set1_ps(-0.0);
    let q0123_mul = _mm512_set_ps(
        3.0, 3.0, 3.0, 3.0, 2.0, 2.0, 2.0, 2.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0,
    );

    for i in 0..(tri_count as usize) {
        let tri_idx = unsafe { tri_indices.add(i).read() as usize };
        let tp = unsafe { tri_data.add(tri_idx << 6) };

        let c = unsafe { _mm_loadu_ps(tp.cast()) };
        let a = unsafe { _mm_loadu_ps(tp.add(0x10).cast()) };
        let b = unsafe { _mm_loadu_ps(tp.add(0x20).cast()) };
        let bbox = unsafe { _mm_loadu_ps(tp.add(0x30).cast()) };

        let off0_128 = _mm_fnmadd_ps(
            sub_x,
            _mm_shuffle_ps::<0x00>(b, b),
            _mm_mul_ps(sub_y, _mm_shuffle_ps::<0x00>(a, a)),
        );
        let off1_128 = _mm_fnmadd_ps(
            sub_x,
            _mm_shuffle_ps::<0x55>(b, b),
            _mm_mul_ps(sub_y, _mm_shuffle_ps::<0x55>(a, a)),
        );
        let off2_128 = _mm_fnmadd_ps(
            sub_x,
            _mm_shuffle_ps::<0xaa>(b, b),
            _mm_mul_ps(sub_y, _mm_shuffle_ps::<0xaa>(a, a)),
        );
        let offz_128 = _mm_fnmadd_ps(
            sub_x,
            _mm_shuffle_ps::<0xff>(b, b),
            _mm_mul_ps(sub_y, _mm_shuffle_ps::<0xff>(a, a)),
        );

        let clamped = _mm_min_ps(_mm_max_ps(bbox, tile_xy), tile_xy_max);
        let offs_i = _mm_cvttps_epi32(_mm_sub_ps(clamped, tile_xy));
        let x_off = _mm_cvtsi128_si32(offs_i) as isize;
        let y_off_shifted = (_mm_extract_epi32::<2>(offs_i).wrapping_shl(5)) as isize;
        let row0_ptr = unsafe { depth_tile.offset((x_off << 2) + (y_off_shifted << 2)) };

        let bx = _mm_shuffle_ps::<0x00>(clamped, clamped);
        let by = _mm_shuffle_ps::<0xaa>(clamped, clamped);
        let base_128 = _mm_fnmadd_ps(b, bx, _mm_fmadd_ps(by, a, c));
        let neg_b_128 = _mm_xor_ps(sign, b);

        // Single 512-bit FMA across all 4 horizontal quads [0, 1, 2, 3].
        let q0123 = _mm512_fmadd_ps(
            _mm512_broadcast_f32x4(neg_b_128),
            q0123_mul,
            _mm512_broadcast_f32x4(base_128),
        );
        let e0 = _mm512_permute_ps::<0x00>(q0123);
        let e1 = _mm512_permute_ps::<0x55>(q0123);
        let e2 = _mm512_permute_ps::<0xaa>(q0123);
        let zz = _mm512_permute_ps::<0xff>(q0123);

        // Row 0 (+0x000)
        {
            let t0 = _mm512_broadcast_f32x4(_mm_xor_ps(sign, off0_128));
            let t1 = _mm512_broadcast_f32x4(_mm_xor_ps(sign, off1_128));
            let t2 = _mm512_broadcast_f32x4(_mm_xor_ps(sign, off2_128));
            let k = _mm512_cmp_ps_mask::<_CMP_LT_OS>(t0, e0);
            let k = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(k, t1, e1);
            let k = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(k, t2, e2);
            let d = _mm512_maskz_add_ps(k, zz, _mm512_broadcast_f32x4(offz_128));
            unsafe {
                let old = _mm512_loadu_ps(row0_ptr);
                _mm512_storeu_ps(row0_ptr, _mm512_max_ps(old, d));
            }
        }

        let neg_a = _mm_xor_ps(sign, a);
        let da0_128 = _mm_shuffle_ps::<0x00>(neg_a, neg_a);
        let da1_128 = _mm_shuffle_ps::<0x55>(neg_a, neg_a);
        let da2_128 = _mm_shuffle_ps::<0xaa>(neg_a, neg_a);
        let da3_128 = _mm_shuffle_ps::<0xff>(neg_a, neg_a);

        // Broadcast row-1 offsets and per-row deltas to 512-bit once; step directly in ZMM.
        let mut t0 = _mm512_broadcast_f32x4(_mm_sub_ps(da0_128, off0_128));
        let mut t1 = _mm512_broadcast_f32x4(_mm_sub_ps(da1_128, off1_128));
        let mut t2 = _mm512_broadcast_f32x4(_mm_sub_ps(da2_128, off2_128));
        let mut tz = _mm512_broadcast_f32x4(_mm_sub_ps(da3_128, offz_128));
        let da0 = _mm512_broadcast_f32x4(da0_128);
        let da1 = _mm512_broadcast_f32x4(da1_128);
        let da2 = _mm512_broadcast_f32x4(da2_128);
        let da3 = _mm512_broadcast_f32x4(da3_128);

        // Rows 1, 2, 3 (+128, +256, +384 floats)
        for row in 1..4usize {
            let k = _mm512_cmp_ps_mask::<_CMP_LT_OS>(t0, e0);
            let k = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(k, t1, e1);
            let k = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(k, t2, e2);
            let d = _mm512_maskz_sub_ps(k, zz, tz);
            unsafe {
                let p = row0_ptr.add(row * 128);
                let old = _mm512_loadu_ps(p);
                _mm512_storeu_ps(p, _mm512_max_ps(old, d));
            }
            if row < 3 {
                t0 = _mm512_add_ps(t0, da0);
                t1 = _mm512_add_ps(da1, t1);
                t2 = _mm512_add_ps(t2, da2);
                tz = _mm512_add_ps(tz, da3);
            }
        }
    }
}

/// `OCC_RasterizeLargeTriangles` (`+0x5283bf0`) — AVX2+FMA implementation.
/// Eliminates the retail 1.8 KiB stack frame, 60-insn `vpextrd` subtile compaction,
/// using a bitmask of active subtiles and reusing row offsets across them.
#[cfg(test)]
#[target_feature(enable = "avx2,fma")]
unsafe fn occ_rasterize_large_avx2(
    tri_indices: *const u16,
    tri_count: i32,
    tri_data: *const u8,
    depth_tile: *mut f32,
    tile_origin: *const [f32; 4],
) {
    if tri_count <= 0 {
        return;
    }
    let orig = unsafe { _mm_loadu_ps(tile_origin.cast()) };
    let tile_x = _mm_shuffle_ps::<0x00>(orig, orig);
    let tile_y = _mm_shuffle_ps::<0x55>(orig, orig);

    let sub_x_base = _mm_add_ps(tile_x, _mm_set_ps(0.5, 0.0, 0.5, 0.0));
    let sub_y_neg = _mm_sub_ps(_mm_set_ps(-0.5, -0.5, -0.0, -0.0), tile_y);

    let sub_x_lo = _mm_add_ps(tile_x, _mm_set_ps(24.0, 16.0, 8.0, 0.0));
    let sub_x_hi = _mm_add_ps(tile_x, _mm_set_ps(32.0, 24.0, 16.0, 8.0));
    let sub_y_lo = _mm_add_ps(tile_y, _mm_set_ps(18.0, 12.0, 6.0, 0.0));
    let sub_y_hi = _mm_add_ps(tile_y, _mm_set_ps(24.0, 18.0, 12.0, 6.0));

    let sign = _mm_set1_ps(-0.0);
    let eight = _mm_set1_ps(8.0);
    let six = _mm_set1_ps(6.0);
    let col_offs256 = _mm256_set_ps(24.0, 16.0, 8.0, 0.0, 24.0, 16.0, 8.0, 0.0);
    let r01_mul = _mm256_set_ps(-1.0, -1.0, -1.0, -1.0, -0.0, -0.0, -0.0, -0.0);
    let r23_mul = _mm256_set_ps(-3.0, -3.0, -3.0, -3.0, -2.0, -2.0, -2.0, -2.0);
    let q01_mul = _mm256_set_ps(1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    let q23_mul = _mm256_set_ps(3.0, 3.0, 3.0, 3.0, 2.0, 2.0, 2.0, 2.0);
    let q45_mul = _mm256_set_ps(5.0, 5.0, 5.0, 5.0, 4.0, 4.0, 4.0, 4.0);
    let q67_mul = _mm256_set_ps(7.0, 7.0, 7.0, 7.0, 6.0, 6.0, 6.0, 6.0);

    let mut subtiles = 0u64;
    let mut written = 0u64;
    for i in 0..(tri_count as usize) {
        let tri_idx = unsafe { tri_indices.add(i).read() as usize };
        let tp = unsafe { tri_data.add(tri_idx << 6) };

        let c = unsafe { _mm_loadu_ps(tp.cast()) };
        let a = unsafe { _mm_loadu_ps(tp.add(0x10).cast()) };
        let b = unsafe { _mm_loadu_ps(tp.add(0x20).cast()) };
        let bbox = unsafe { _mm_loadu_ps(tp.add(0x30).cast()) };

        let min_x = _mm_shuffle_ps::<0x00>(bbox, bbox);
        let max_x = _mm_shuffle_ps::<0x55>(bbox, bbox);
        let min_y = _mm_shuffle_ps::<0xaa>(bbox, bbox);
        let max_y = _mm_shuffle_ps::<0xff>(bbox, bbox);

        let col_ok4 = (_mm_movemask_ps(_mm_and_ps(
            _mm_cmp_ps::<_CMP_LT_OS>(min_x, sub_x_hi),
            _mm_cmp_ps::<_CMP_LT_OS>(sub_x_lo, max_x),
        )) & 0x0f) as u16;
        let row_ok4 = _mm_movemask_ps(_mm_and_ps(
            _mm_cmp_ps::<_CMP_LT_OS>(min_y, sub_y_hi),
            _mm_cmp_ps::<_CMP_LT_OS>(sub_y_lo, max_y),
        )) & 0x0f;
        // Spread the row bits into nibble positions and intersect the
        // resulting 4x4 mask with the repeated column mask.
        let rows = (row_ok4 | (row_ok4 << 6)) & 0x0303;
        let rows = ((rows | (rows << 3)) & 0x1111) as u16;
        let bbox_mask16 = col_ok4.wrapping_mul(0x1111) & (rows * 15);
        if bbox_mask16 == 0 {
            continue;
        }

        let neg_b = _mm_xor_ps(sign, b);
        let neg_a = _mm_xor_ps(sign, a);
        let corner_x = _mm_and_ps(_mm_cmp_ps::<_CMP_LT_OS>(b, neg_b), eight);
        let corner_y = _mm_and_ps(_mm_cmp_ps::<_CMP_NLT_US>(a, neg_a), six);

        let mut corner_e = _mm_mul_ps(b, tile_x);
        corner_e = _mm_fnmadd_ps(a, tile_y, corner_e);
        corner_e = _mm_fnmadd_ps(a, corner_y, corner_e);
        corner_e = _mm_fmadd_ps(b, corner_x, corner_e);

        let step6a = _mm_mul_ps(six, a);
        let step6a256 = _mm256_set_m128(step6a, step6a);
        let ce256 = _mm256_set_m128(corner_e, corner_e);
        let rows01 = _mm256_fmadd_ps(step6a256, r01_mul, ce256);
        let rows23 = _mm256_fmadd_ps(step6a256, r23_mul, ce256);

        let rhs0 = _mm256_fmadd_ps(
            col_offs256,
            _mm256_broadcastss_ps(neg_b),
            _mm256_broadcastss_ps(c),
        );
        let rhs1 = _mm256_fmadd_ps(
            col_offs256,
            _mm256_broadcastss_ps(_mm_shuffle_ps::<0x55>(neg_b, neg_b)),
            _mm256_broadcastss_ps(_mm_shuffle_ps::<0x55>(c, c)),
        );
        let rhs2 = _mm256_fmadd_ps(
            col_offs256,
            _mm256_broadcastss_ps(_mm_shuffle_ps::<0xaa>(neg_b, neg_b)),
            _mm256_broadcastss_ps(_mm_shuffle_ps::<0xaa>(c, c)),
        );

        let hit01 = _mm256_movemask_ps(_mm256_and_ps(
            _mm256_and_ps(
                _mm256_cmp_ps::<_CMP_LT_OS>(_mm256_shuffle_ps::<0x00>(rows01, rows01), rhs0),
                _mm256_cmp_ps::<_CMP_LT_OS>(_mm256_shuffle_ps::<0x55>(rows01, rows01), rhs1),
            ),
            _mm256_cmp_ps::<_CMP_LT_OS>(_mm256_shuffle_ps::<0xaa>(rows01, rows01), rhs2),
        )) as u16;
        let hit23 = _mm256_movemask_ps(_mm256_and_ps(
            _mm256_and_ps(
                _mm256_cmp_ps::<_CMP_LT_OS>(_mm256_shuffle_ps::<0x00>(rows23, rows23), rhs0),
                _mm256_cmp_ps::<_CMP_LT_OS>(_mm256_shuffle_ps::<0x55>(rows23, rows23), rhs1),
            ),
            _mm256_cmp_ps::<_CMP_LT_OS>(_mm256_shuffle_ps::<0xaa>(rows23, rows23), rhs2),
        )) as u16;

        let mut active_mask = (hit01 | (hit23 << 8)) & bbox_mask16;
        if active_mask == 0 {
            continue;
        }
        subtiles += u64::from(active_mask.count_ones());

        // Compute row-0 subpixel quad offsets and per-row increments once per triangle.
        let r0_e0 = _mm_fmadd_ps(
            sub_y_neg,
            _mm_shuffle_ps::<0x00>(a, a),
            _mm_mul_ps(sub_x_base, _mm_shuffle_ps::<0x00>(b, b)),
        );
        let r0_e1 = _mm_fmadd_ps(
            sub_y_neg,
            _mm_shuffle_ps::<0x55>(a, a),
            _mm_mul_ps(sub_x_base, _mm_shuffle_ps::<0x55>(b, b)),
        );
        let r0_e2 = _mm_fmadd_ps(
            sub_y_neg,
            _mm_shuffle_ps::<0xaa>(a, a),
            _mm_mul_ps(sub_x_base, _mm_shuffle_ps::<0xaa>(b, b)),
        );
        let r0_zz = _mm_fmadd_ps(
            sub_y_neg,
            _mm_shuffle_ps::<0xff>(a, a),
            _mm_mul_ps(sub_x_base, _mm_shuffle_ps::<0xff>(b, b)),
        );

        let da0 = _mm_shuffle_ps::<0x00>(neg_a, neg_a);
        let da1 = _mm_shuffle_ps::<0x55>(neg_a, neg_a);
        let da2 = _mm_shuffle_ps::<0xaa>(neg_a, neg_a);
        let da3 = _mm_shuffle_ps::<0xff>(neg_a, neg_a);

        // These offsets are shared by every pair of quads in every
        // active subtile. Keep the original successive rounding per row.
        let zero = _mm256_setzero_ps();
        let mut offsets = [(zero, zero, zero, zero); 6];
        let mut e0 = r0_e0;
        let mut e1 = r0_e1;
        let mut e2 = r0_e2;
        let mut zz = r0_zz;
        for (row, offset) in offsets.iter_mut().enumerate() {
            *offset = (
                _mm256_set_m128(e0, e0),
                _mm256_set_m128(e1, e1),
                _mm256_set_m128(e2, e2),
                _mm256_set_m128(zz, zz),
            );
            if row < 5 {
                e0 = _mm_add_ps(e0, da0);
                e1 = _mm_add_ps(e1, da1);
                e2 = _mm_add_ps(e2, da2);
                zz = _mm_add_ps(zz, da3);
            }
        }
        let neg_b256 = _mm256_set_m128(neg_b, neg_b);

        while active_mask != 0 {
            let sub = active_mask.trailing_zeros() as usize;
            active_mask &= active_mask - 1;
            let sx = sub & 3;
            let sy = sub >> 2;

            let sub_ox = _mm_set1_ps((sx * 8) as f32);
            let sub_oy = _mm_set1_ps((sy * 6) as f32);
            let sub_base_128 = _mm_fnmadd_ps(sub_ox, b, _mm_fmadd_ps(a, sub_oy, c));
            let sub_base = _mm256_set_m128(sub_base_128, sub_base_128);

            let sub_ptr = unsafe { depth_tile.add(sy * 768 + sx * 32) };
            // Finish a pair of quads before creating the next pair's
            // edge vectors so their live ranges do not overlap.
            for (chunk, mult) in [q01_mul, q23_mul, q45_mul, q67_mul].into_iter().enumerate() {
                let q = _mm256_fmadd_ps(neg_b256, mult, sub_base);
                let e0 = _mm256_shuffle_ps::<0>(q, q);
                let e1 = _mm256_shuffle_ps::<0x55>(q, q);
                let e2 = _mm256_shuffle_ps::<0xaa>(q, q);
                let zz = _mm256_shuffle_ps::<0xff>(q, q);
                for (row, &(t0, t1, t2, tz)) in offsets.iter().enumerate() {
                    let m = _mm256_and_ps(
                        _mm256_and_ps(
                            _mm256_cmp_ps::<_CMP_LT_OS>(t0, e0),
                            _mm256_cmp_ps::<_CMP_LT_OS>(t1, e1),
                        ),
                        _mm256_cmp_ps::<_CMP_LT_OS>(t2, e2),
                    );
                    if _mm256_testz_ps(m, m) == 0 {
                        let d = _mm256_and_ps(m, _mm256_sub_ps(zz, tz));
                        let p = unsafe { sub_ptr.add(row * 128 + chunk * 8) };
                        let old = unsafe { _mm256_loadu_ps(p) };
                        unsafe { _mm256_storeu_ps(p, _mm256_max_ps(old, d)) };
                        written += 1;
                    }
                }
            }
        }
    }
    count_large_blocks(subtiles, subtiles * 24, written);
}

/// `OCC_RasterizeLargeTriangles` (`+0x5283bf0`) — AVX-512 (`avx512f`) implementation.
/// - Single 512-bit ZMM evaluates all 16 (4x4) sub-tiles into a `u16` opmask.
#[target_feature(enable = "avx512f")]
unsafe fn occ_rasterize_large_avx512(
    tri_indices: *const u16,
    tri_count: i32,
    tri_data: *const u8,
    depth_tile: *mut f32,
    tile_origin: *const [f32; 4],
) {
    if tri_count <= 0 {
        return;
    }
    let orig = unsafe { _mm_loadu_ps(tile_origin.cast()) };
    let tile_x = _mm_shuffle_ps::<0x00>(orig, orig);
    let tile_y = _mm_shuffle_ps::<0x55>(orig, orig);

    let sub_x_base = _mm_add_ps(tile_x, _mm_set_ps(0.5, 0.0, 0.5, 0.0));
    let sub_y_neg = _mm_sub_ps(_mm_set_ps(-0.5, -0.5, -0.0, -0.0), tile_y);

    let sub_x_lo = _mm_add_ps(tile_x, _mm_set_ps(24.0, 16.0, 8.0, 0.0));
    let sub_x_hi = _mm_add_ps(tile_x, _mm_set_ps(32.0, 24.0, 16.0, 8.0));
    let sub_y_lo = _mm_add_ps(tile_y, _mm_set_ps(18.0, 12.0, 6.0, 0.0));
    let sub_y_hi = _mm_add_ps(tile_y, _mm_set_ps(24.0, 18.0, 12.0, 6.0));

    let sign = _mm_set1_ps(-0.0);
    let eight = _mm_set1_ps(8.0);
    let six = _mm_set1_ps(6.0);
    let col_offs512 = _mm512_broadcast_f32x4(_mm_set_ps(24.0, 16.0, 8.0, 0.0));
    let r0123_mul = _mm512_set_ps(
        -3.0, -3.0, -3.0, -3.0, -2.0, -2.0, -2.0, -2.0, -1.0, -1.0, -1.0, -1.0, -0.0, -0.0, -0.0,
        -0.0,
    );
    let q0123_mul = _mm512_set_ps(
        3.0, 3.0, 3.0, 3.0, 2.0, 2.0, 2.0, 2.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0,
    );
    let q4567_mul = _mm512_set_ps(
        7.0, 7.0, 7.0, 7.0, 6.0, 6.0, 6.0, 6.0, 5.0, 5.0, 5.0, 5.0, 4.0, 4.0, 4.0, 4.0,
    );

    let mut subtiles = 0u64;
    let mut written = 0u64;
    for i in 0..(tri_count as usize) {
        let tri_idx = unsafe { tri_indices.add(i).read() as usize };
        let tp = unsafe { tri_data.add(tri_idx << 6) };

        let c = unsafe { _mm_loadu_ps(tp.cast()) };
        let a = unsafe { _mm_loadu_ps(tp.add(0x10).cast()) };
        let b = unsafe { _mm_loadu_ps(tp.add(0x20).cast()) };
        let bbox = unsafe { _mm_loadu_ps(tp.add(0x30).cast()) };

        let min_x = _mm_shuffle_ps::<0x00>(bbox, bbox);
        let max_x = _mm_shuffle_ps::<0x55>(bbox, bbox);
        let min_y = _mm_shuffle_ps::<0xaa>(bbox, bbox);
        let max_y = _mm_shuffle_ps::<0xff>(bbox, bbox);

        let col_ok4 = (_mm_movemask_ps(_mm_and_ps(
            _mm_cmp_ps::<_CMP_LT_OS>(min_x, sub_x_hi),
            _mm_cmp_ps::<_CMP_LT_OS>(sub_x_lo, max_x),
        )) & 0x0f) as u16;
        let row_ok4 = _mm_movemask_ps(_mm_and_ps(
            _mm_cmp_ps::<_CMP_LT_OS>(min_y, sub_y_hi),
            _mm_cmp_ps::<_CMP_LT_OS>(sub_y_lo, max_y),
        )) & 0x0f;
        let bbox_mask16 = (col_ok4 | (col_ok4 << 4) | (col_ok4 << 8) | (col_ok4 << 12))
            & ((if row_ok4 & 1 != 0 { 0x000f_u16 } else { 0 })
                | (if row_ok4 & 2 != 0 { 0x00f0_u16 } else { 0 })
                | (if row_ok4 & 4 != 0 { 0x0f00_u16 } else { 0 })
                | (if row_ok4 & 8 != 0 { 0xf000_u16 } else { 0 }));
        if bbox_mask16 == 0 {
            continue;
        }

        let neg_b = _mm_xor_ps(sign, b);
        let neg_a = _mm_xor_ps(sign, a);
        let corner_x = _mm_and_ps(_mm_cmp_ps::<_CMP_LT_OS>(b, neg_b), eight);
        let corner_y = _mm_and_ps(_mm_cmp_ps::<_CMP_NLT_US>(a, neg_a), six);

        let mut corner_e = _mm_mul_ps(b, tile_x);
        corner_e = _mm_fnmadd_ps(a, tile_y, corner_e);
        corner_e = _mm_fnmadd_ps(a, corner_y, corner_e);
        corner_e = _mm_fmadd_ps(b, corner_x, corner_e);

        let rows0123 = _mm512_fmadd_ps(
            _mm512_broadcast_f32x4(_mm_mul_ps(six, a)),
            r0123_mul,
            _mm512_broadcast_f32x4(corner_e),
        );

        let rhs0 = _mm512_fmadd_ps(
            col_offs512,
            _mm512_broadcast_f32x4(_mm_shuffle_ps::<0x00>(neg_b, neg_b)),
            _mm512_broadcast_f32x4(_mm_shuffle_ps::<0x00>(c, c)),
        );
        let rhs1 = _mm512_fmadd_ps(
            col_offs512,
            _mm512_broadcast_f32x4(_mm_shuffle_ps::<0x55>(neg_b, neg_b)),
            _mm512_broadcast_f32x4(_mm_shuffle_ps::<0x55>(c, c)),
        );
        let rhs2 = _mm512_fmadd_ps(
            col_offs512,
            _mm512_broadcast_f32x4(_mm_shuffle_ps::<0xaa>(neg_b, neg_b)),
            _mm512_broadcast_f32x4(_mm_shuffle_ps::<0xaa>(c, c)),
        );

        let active_mask = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(
            bbox_mask16,
            _mm512_permute_ps::<0x00>(rows0123),
            rhs0,
        );
        let active_mask = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(
            active_mask,
            _mm512_permute_ps::<0x55>(rows0123),
            rhs1,
        );
        let mut active_mask = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(
            active_mask,
            _mm512_permute_ps::<0xaa>(rows0123),
            rhs2,
        );
        if active_mask == 0 {
            continue;
        }
        subtiles += u64::from(active_mask.count_ones());

        let r0_e0 = _mm512_broadcast_f32x4(_mm_fmadd_ps(
            sub_y_neg,
            _mm_shuffle_ps::<0x00>(a, a),
            _mm_mul_ps(sub_x_base, _mm_shuffle_ps::<0x00>(b, b)),
        ));
        let r0_e1 = _mm512_broadcast_f32x4(_mm_fmadd_ps(
            sub_y_neg,
            _mm_shuffle_ps::<0x55>(a, a),
            _mm_mul_ps(sub_x_base, _mm_shuffle_ps::<0x55>(b, b)),
        ));
        let r0_e2 = _mm512_broadcast_f32x4(_mm_fmadd_ps(
            sub_y_neg,
            _mm_shuffle_ps::<0xaa>(a, a),
            _mm_mul_ps(sub_x_base, _mm_shuffle_ps::<0xaa>(b, b)),
        ));
        let r0_zz = _mm512_broadcast_f32x4(_mm_fmadd_ps(
            sub_y_neg,
            _mm_shuffle_ps::<0xff>(a, a),
            _mm_mul_ps(sub_x_base, _mm_shuffle_ps::<0xff>(b, b)),
        ));

        let da0 = _mm512_broadcast_f32x4(_mm_shuffle_ps::<0x00>(neg_a, neg_a));
        let da1 = _mm512_broadcast_f32x4(_mm_shuffle_ps::<0x55>(neg_a, neg_a));
        let da2 = _mm512_broadcast_f32x4(_mm_shuffle_ps::<0xaa>(neg_a, neg_a));
        let da3 = _mm512_broadcast_f32x4(_mm_shuffle_ps::<0xff>(neg_a, neg_a));

        let neg_b512 = _mm512_broadcast_f32x4(neg_b);

        while active_mask != 0 {
            let sub = active_mask.trailing_zeros() as usize;
            active_mask &= active_mask - 1;
            let sx = sub & 3;
            let sy = sub >> 2;

            let sub_ox = _mm_set1_ps((sx * 8) as f32);
            let sub_oy = _mm_set1_ps((sy * 6) as f32);
            let sub_base_128 = _mm_fnmadd_ps(sub_ox, b, _mm_fmadd_ps(a, sub_oy, c));
            let sub_base = _mm512_broadcast_f32x4(sub_base_128);

            let q_lo = _mm512_fmadd_ps(neg_b512, q0123_mul, sub_base);
            let q_hi = _mm512_fmadd_ps(neg_b512, q4567_mul, sub_base);
            let sub_ptr = unsafe { depth_tile.add(sy * 768 + sx * 32) };

            for (half, q) in [q_lo, q_hi].into_iter().enumerate() {
                let e0 = _mm512_permute_ps::<0x00>(q);
                let e1 = _mm512_permute_ps::<0x55>(q);
                let e2 = _mm512_permute_ps::<0xaa>(q);
                let zz = _mm512_permute_ps::<0xff>(q);
                let mut re0 = r0_e0;
                let mut re1 = r0_e1;
                let mut re2 = r0_e2;
                let mut rzz = kept_out_of_loop_hoisting(r0_zz);

                for row in 0..6usize {
                    let k = _mm512_cmp_ps_mask::<_CMP_LT_OS>(re0, e0);
                    let k = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(k, re1, e1);
                    let k = _mm512_mask_cmp_ps_mask::<_CMP_LT_OS>(k, re2, e2);
                    // (Written without a hit too, as the engine does: that makes a nought of what is no number.)
                    let d = _mm512_maskz_sub_ps(k, zz, rzz);
                    unsafe {
                        let p = sub_ptr.add(row * 128 + half * 16);
                        _mm512_storeu_ps(p, _mm512_max_ps(_mm512_loadu_ps(p), d));
                    }
                    written += u64::from(k != 0);
                    if row < 5 {
                        re0 = _mm512_add_ps(re0, da0);
                        re1 = _mm512_add_ps(re1, da1);
                        re2 = _mm512_add_ps(re2, da2);
                        rzz = _mm512_add_ps(rzz, da3);
                    }
                }
            }
        }
    }
    count_large_blocks(subtiles, subtiles * 12, written);
}

// The functions the engine calls instead of its own.
#[target_feature(enable = "avx512f")]
unsafe extern "win64" fn entry_transform_and_bin_mesh_avx512(
    graph: *mut u8,
    verts_in: *const [f32; 4],
    indices: *const u8,
    index_count: i32,
    vert_count: i32,
    clip_flag: u8,
) {
    unsafe {
        dispatch_mesh(
            graph,
            verts_in,
            indices,
            index_count,
            vert_count,
            clip_flag,
            occ_transform_and_bin_mesh_avx512_stack,
            occ_transform_and_bin_mesh_avx512_heap,
        );
    }
}
#[cfg(test)]
#[target_feature(enable = "avx2,fma")]
unsafe extern "win64" fn entry_transform_and_bin_mesh_avx2(
    graph: *mut u8,
    verts_in: *const [f32; 4],
    indices: *const u8,
    index_count: i32,
    vert_count: i32,
    clip_flag: u8,
) {
    unsafe {
        dispatch_mesh(
            graph,
            verts_in,
            indices,
            index_count,
            vert_count,
            clip_flag,
            occ_transform_and_bin_mesh_avx2_stack,
            occ_transform_and_bin_mesh_avx2_heap,
        );
    }
}
#[target_feature(enable = "avx512f")]
unsafe extern "win64" fn entry_setup_and_bin_triangle_avx512(
    graph: *mut u8,
    v0_ptr: *const [f32; 4],
    v1_ptr: *const [f32; 4],
    v2_ptr: *const [f32; 4],
    tri_out_base: *mut u8,
    local_tri_idx: i32,
    base_tri_idx: i32,
) -> u64 {
    let (v0, v1, v2) = unsafe {
        (
            _mm_loadu_ps(v0_ptr.cast()),
            _mm_loadu_ps(v1_ptr.cast()),
            _mm_loadu_ps(v2_ptr.cast()),
        )
    };
    let tiles_hit = setup_and_bin_triangle_avx512!(
        graph,
        v0,
        v1,
        v2,
        tri_out_base,
        local_tri_idx,
        base_tri_idx
    );
    count_direct_triangle(tiles_hit)
}
#[cfg(test)]
#[target_feature(enable = "avx2,fma")]
unsafe extern "win64" fn entry_setup_and_bin_triangle_avx2(
    graph: *mut u8,
    v0_ptr: *const [f32; 4],
    v1_ptr: *const [f32; 4],
    v2_ptr: *const [f32; 4],
    tri_out_base: *mut u8,
    local_tri_idx: i32,
    base_tri_idx: i32,
) -> u64 {
    let (v0, v1, v2) = unsafe {
        (
            _mm_loadu_ps(v0_ptr.cast()),
            _mm_loadu_ps(v1_ptr.cast()),
            _mm_loadu_ps(v2_ptr.cast()),
        )
    };
    let tiles_hit =
        setup_and_bin_triangle_avx2!(graph, v0, v1, v2, tri_out_base, local_tri_idx, base_tri_idx);
    count_direct_triangle(tiles_hit)
}
#[target_feature(enable = "avx512f")]
unsafe extern "win64" fn entry_rasterize_small_avx512(
    tri_indices: *const u16,
    tri_count: u32,
    tri_data: *const u8,
    depth_tile: *mut f32,
    tile_origin: *const [f32; 4],
) {
    unsafe {
        occ_rasterize_small_avx512(tri_indices, tri_count, tri_data, depth_tile, tile_origin);
    }
}
#[target_feature(enable = "avx512f")]
unsafe extern "win64" fn entry_rasterize_large_avx512(
    tri_indices: *const u16,
    tri_count: i32,
    tri_data: *const u8,
    depth_tile: *mut f32,
    tile_origin: *const [f32; 4],
) {
    unsafe {
        occ_rasterize_large_avx512(tri_indices, tri_count, tri_data, depth_tile, tile_origin);
    }
}
#[cfg(test)]
#[target_feature(enable = "avx2,fma")]
unsafe extern "win64" fn entry_rasterize_large_avx2(
    tri_indices: *const u16,
    tri_count: i32,
    tri_data: *const u8,
    depth_tile: *mut f32,
    tile_origin: *const [f32; 4],
) {
    unsafe {
        occ_rasterize_large_avx2(tri_indices, tri_count, tri_data, depth_tile, tile_origin);
    }
}

pub(super) const KERNELS: [Kernel; 4] = [
    Kernel {
        what: "occlusion: a mesh into tiles",
        whole: Whole {
            rva: OCC_TRANSFORM_AND_BIN_MESH_RVA,
            bytes: 332,
            hash: "9aa3fde8af3ee4078e61a9a4fcc93b40f03626511953e5289f3013a6c29a4d9a",
        },
        ours: || entry_transform_and_bin_mesh_avx512 as *const () as usize,
    },
    Kernel {
        what: "occlusion: a triangle into tiles",
        whole: Whole {
            rva: OCC_SETUP_AND_BIN_TRIANGLE_RVA,
            bytes: 1611,
            hash: "6e1603a0c1ac700a31ffadc94a979ad812c18e33edf528c830f9dc290369f19d",
        },
        ours: || entry_setup_and_bin_triangle_avx512 as *const () as usize,
    },
    Kernel {
        what: "occlusion: small triangles",
        whole: Whole {
            rva: OCC_RASTERIZE_SMALL_RVA,
            bytes: 1287,
            hash: "2c1513fe106d87684cff0f0fd1d89b337a91724190962615d2a794e794b12137",
        },
        ours: || entry_rasterize_small_avx512 as *const () as usize,
    },
    Kernel {
        what: "occlusion: large triangles",
        whole: Whole {
            rva: OCC_RASTERIZE_LARGE_RVA,
            bytes: 4414,
            hash: "73263aaed5c41f4b8d9f0796634450607b31e940b2962b97b11b0659e7e9c4e0",
        },
        ours: || entry_rasterize_large_avx512 as *const () as usize,
    },
];

/// Where the program lies, for the engine's own way with a mesh that has to be clipped.
pub(super) fn set_image_base(base: usize) {
    IMAGE_BASE.store(base, Relaxed);
}

#[cfg(test)]
#[path = "occlusion_tests.rs"]
mod tests;
