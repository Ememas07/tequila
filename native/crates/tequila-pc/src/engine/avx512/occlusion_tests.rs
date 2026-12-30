//! The four functions beside each other, and beside the engine's own (`TEQUILA_TEST_PROGRAM`).
use super::super::tests::{engine, race, replaced};
use super::*;

macro_rules! ours {
    ($name:ident = $entry:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)?) => {
        fn $name($($arg: $ty),*) $(-> $ret)? {
            // SAFETY: the tests ask for the processor first and pass memory of their own that is large enough.
            unsafe { $entry($($arg),*) }
        }
    };
}
ours!(mesh = entry_transform_and_bin_mesh_avx512(graph: *mut u8, verts: *const [f32; 4], indices: *const u8, index_count: i32, vert_count: i32, clip: u8));
ours!(setup = entry_setup_and_bin_triangle_avx512(graph: *mut u8, a: *const [f32; 4], b: *const [f32; 4], c: *const [f32; 4], out: *mut u8, local: i32, base: i32) -> u64);
ours!(small = entry_rasterize_small_avx512(ids: *const u16, count: u32, tris: *const u8, depth: *mut f32, origin: *const [f32; 4]));
ours!(large = entry_rasterize_large_avx512(ids: *const u16, count: i32, tris: *const u8, depth: *mut f32, origin: *const [f32; 4]));

/// Total byte size of a `CPreScanGraph` instance covering header + 12 tile lists + 0x700 tris.
const GRAPH_BYTES: usize = GRAPH_TRI_BUFFER_OFF + (MAX_BATCH_TRIS as usize) * 64 + 0x40;

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 16) as u32
    }
    fn f32_range(&mut self, lo: f32, hi: f32) -> f32 {
        let u = (self.next_u32() as f32) / (u32::MAX as f32);
        lo + u * (hi - lo)
    }
}

fn init_graph(buf: &mut [u8], flags: u32, z_thresh: f32) {
    buf.fill(0);
    // Initialize counts_small[0..12] = 0x6ff (grows down from top of 0x700-entry tile list).
    for t in 0..12usize {
        let off = GRAPH_COUNTS_SMALL_OFF + t * 4;
        buf[off..off + 4].copy_from_slice(&0x6ff_i32.to_le_bytes());
    }
    buf[GRAPH_Z_THRESH_OFF..GRAPH_Z_THRESH_OFF + 4].copy_from_slice(&z_thresh.to_le_bytes());
    buf[GRAPH_FLAGS_OFF..GRAPH_FLAGS_OFF + 4].copy_from_slice(&flags.to_le_bytes());
}

fn write_matrix(buf: &mut [u8], mat: [[f32; 4]; 4], z_scale: f32) {
    for r in 0..4 {
        for c in 0..4 {
            let off = GRAPH_MATRIX_OFF + (r * 4 + c) * 4;
            buf[off..off + 4].copy_from_slice(&mat[r][c].to_le_bytes());
        }
    }
    buf[GRAPH_Z_SCALE_OFF..GRAPH_Z_SCALE_OFF + 4].copy_from_slice(&z_scale.to_le_bytes());
}

#[test]
fn synthetic_setup_bin_and_rasterize_smoke() {
    if !super::super::has_avx512() {
        return;
    }
    let mut graph = vec![0u8; GRAPH_BYTES];
    init_graph(&mut graph, 0x7, 100.0);

    // Large front-facing triangle in tile (0,0) covering x in [2..20], y in [2..16].
    let v0 = [2.0f32, 2.0, 2.0, 1.0];
    let v1 = [10.0f32, 16.0, 2.0, 1.0];
    let v2 = [20.0f32, 2.0, 2.0, 1.0];
    let tri_buf = unsafe { graph.as_mut_ptr().add(GRAPH_TRI_BUFFER_OFF) };
    let res = setup(graph.as_mut_ptr(), &v0, &v1, &v2, tri_buf, 0, 0);
    assert_eq!(res, 1, "front-facing large triangle must be binned");
    let cnt0 = i32::from_le_bytes(graph[0..4].try_into().unwrap());
    assert_eq!(cnt0, 1, "tile 0 large count must increment");

    let mut depth = vec![0.0f32; 3072];
    let tile_origin = [0.0f32, 0.0, 0.0, 0.0];
    let indices = [0u16];
    large(
        indices.as_ptr(),
        1,
        unsafe { graph.as_ptr().add(GRAPH_TRI_BUFFER_OFF) },
        depth.as_mut_ptr(),
        &tile_origin,
    );
    let written = depth.iter().filter(|&&d| d > 0.0).count();
    assert!(
        written > 50,
        "expected rasterized pixels > 50, got {written}"
    );
    // Verify written depth matches ~1/z = 0.5.
    for &d in &depth {
        if d > 0.0 {
            assert!((d - 0.5).abs() < 1e-4, "unexpected depth {d}");
        }
    }

    // Small front-facing triangle (extent <= 4.0) goes to small list (counts_small decrements from 0x6ff).
    let sv0 = [5.0f32, 5.0, 1.25, 1.0];
    let sv1 = [6.5f32, 8.0, 1.25, 1.0];
    let sv2 = [8.0f32, 5.0, 1.25, 1.0];
    let sres = setup(graph.as_mut_ptr(), &sv0, &sv1, &sv2, tri_buf, 1, 0);
    assert_eq!(sres, 1, "front-facing small triangle must be binned");
    let scnt0 = i32::from_le_bytes(
        graph[GRAPH_COUNTS_SMALL_OFF..GRAPH_COUNTS_SMALL_OFF + 4]
            .try_into()
            .unwrap(),
    );
    assert_eq!(
        scnt0, 0x6fe,
        "tile 0 small count must decrement from 0x6ff to 0x6fe"
    );

    let mut depth_s = vec![0.0f32; 3072];
    let sindices = [1u16];
    small(
        sindices.as_ptr(),
        1,
        unsafe { graph.as_ptr().add(GRAPH_TRI_BUFFER_OFF) },
        depth_s.as_mut_ptr(),
        &tile_origin,
    );
    let swritten = depth_s.iter().filter(|&&d| d > 0.0).count();
    assert!(
        swritten > 5,
        "expected small rasterized pixels > 5, got {swritten}"
    );
    for &d in &depth_s {
        if d > 0.0 {
            assert!((d - 0.8).abs() < 1e-4, "unexpected small depth {d}");
        }
    }
}

#[test]
fn synthetic_transform_and_bin_mesh_cap_and_cull() {
    if !super::super::has_avx512() {
        return;
    }
    let mut graph = vec![0u8; GRAPH_BYTES];
    init_graph(&mut graph, 0x7, 50.0);
    // Identity-like projection: x' = x, y' = y, z' = z * 1.0, w' = 1.0.
    write_matrix(
        &mut graph,
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        1.0,
    );
    let verts = [
        [4.0f32, 4.0, 2.0, 1.0],
        [20.0, 4.0, 2.0, 1.0],
        [12.0, 18.0, 2.0, 1.0],
        // Back-facing / degenerate vertices
        [4.0, 4.0, 2.0, 1.0],
        [12.0, 18.0, 2.0, 1.0],
        [20.0, 4.0, 2.0, 1.0],
    ];
    let indices: [u8; 6] = [0, 1, 2, 3, 4, 5];
    mesh(
        graph.as_mut_ptr(),
        verts.as_ptr(),
        indices.as_ptr(),
        6,
        6,
        0,
    );
    let emitted = i32::from_le_bytes(
        graph[GRAPH_TRI_COUNT_OFF..GRAPH_TRI_COUNT_OFF + 4]
            .try_into()
            .unwrap(),
    );
    assert_eq!(emitted, 1, "only front-facing triangle should be emitted");

    // Verify base_tri_idx > 0x6fd early-out.
    graph[GRAPH_TRI_COUNT_OFF..GRAPH_TRI_COUNT_OFF + 4].copy_from_slice(&0x6fe_i32.to_le_bytes());
    mesh(
        graph.as_mut_ptr(),
        verts.as_ptr(),
        indices.as_ptr(),
        6,
        6,
        0,
    );
    let after_cap = i32::from_le_bytes(
        graph[GRAPH_TRI_COUNT_OFF..GRAPH_TRI_COUNT_OFF + 4]
            .try_into()
            .unwrap(),
    );
    assert_eq!(after_cap, 0x6fe, "must early-out when tri_count > 0x6fd");
}
fn mesh_entries() -> Vec<unsafe extern "win64" fn(*mut u8, *const [f32; 4], *const u8, i32, i32, u8)>
{
    let mut entries: Vec<
        unsafe extern "win64" fn(*mut u8, *const [f32; 4], *const u8, i32, i32, u8),
    > = Vec::new();
    if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
        entries.push(entry_transform_and_bin_mesh_avx2);
        if std::arch::is_x86_feature_detected!("avx512f") {
            entries.push(entry_transform_and_bin_mesh_avx512);
        }
    }
    entries
}

fn random_mesh(rng: &mut Rng, vert_count: usize) -> (Vec<u8>, Vec<[f32; 4]>, Vec<u8>) {
    let mut graph = vec![0u8; GRAPH_BYTES];
    init_graph(&mut graph, 0x7, 50.0);
    write_matrix(
        &mut graph,
        [
            [26.0, 0.0, 0.0, 0.0],
            [0.0, 18.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.1],
            [64.0, 36.0, 2.0, 1.0],
        ],
        1.0,
    );
    let verts = (0..vert_count)
        .map(|_| {
            [
                rng.f32_range(-2.2, 2.2),
                rng.f32_range(-2.2, 2.2),
                rng.f32_range(0.5, 8.0),
                1.0,
            ]
        })
        .collect();
    let indices = (0..288).map(|_| rng.next_u32() as u8).collect();
    (graph, verts, indices)
}
#[test]
fn heap_and_stack_vertices_bin_the_same_mesh() {
    let mut rng = Rng::new(0x57AC_4EA9_2026_1223);
    for entry in mesh_entries() {
        for _ in 0..50 {
            let (start, verts, indices) = random_mesh(&mut rng, 4096);
            let run = |vert_count: i32| {
                let mut graph = start.clone();
                unsafe {
                    entry(
                        graph.as_mut_ptr(),
                        verts.as_ptr(),
                        indices.as_ptr(),
                        288,
                        vert_count,
                        0,
                    )
                };
                graph
            };
            let on_stack = run(STACK_VERTS as i32);
            assert_ne!(on_stack, start);
            assert!(run(STACK_VERTS as i32 + 1) == on_stack);
            assert!(run(4096) == on_stack);
        }
    }
}
#[test]
fn meshes_without_room_or_indices_leave_the_graph_alone() {
    let mut rng = Rng::new(0xEA41_E817_2026_1223);
    for entry in mesh_entries() {
        let (mut graph, verts, indices) = random_mesh(&mut rng, 300);
        for (tri_count, index_count) in [(LAST_OPEN_TRI + 1, 288), (0, 0), (0, -3)] {
            graph[GRAPH_TRI_COUNT_OFF..GRAPH_TRI_COUNT_OFF + 4]
                .copy_from_slice(&tri_count.to_le_bytes());
            let before = graph.clone();
            for vert_count in [0, 256, 300] {
                unsafe {
                    entry(
                        graph.as_mut_ptr(),
                        verts.as_ptr(),
                        indices.as_ptr(),
                        index_count,
                        vert_count,
                        0,
                    )
                };
                assert!(
                    graph == before,
                    "tri_count {tri_count} index_count {index_count}"
                );
            }
        }
        let last = LAST_OPEN_TRI.to_le_bytes();
        graph[GRAPH_TRI_COUNT_OFF..GRAPH_TRI_COUNT_OFF + 4].copy_from_slice(&last);
        unsafe {
            entry(
                graph.as_mut_ptr(),
                verts.as_ptr(),
                indices.as_ptr(),
                288,
                256,
                0,
            )
        };
        assert_ne!(graph[GRAPH_TRI_COUNT_OFF..GRAPH_TRI_COUNT_OFF + 4], last);
    }
}
#[test]
fn counts_match_the_work_the_graph_and_depth_show() {
    const ALONE: &str = "LARP_TEST_OCCLUSION_COUNTS_ALONE";
    if std::env::var_os(ALONE).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "engine::avx512::occlusion::tests::counts_match_the_work_the_graph_and_depth_show",
            ])
            .env(ALONE, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let mut rng = Rng::new(0xC0C0_7A11_2026_1223);
    let mut want = counts();
    assert_eq!(
        (want.meshes, want.tris_binned, want.large_subtiles),
        (0, 0, 0)
    );
    for entry in mesh_entries() {
        let is_avx2 = entry as usize == entry_transform_and_bin_mesh_avx2 as *const () as usize;
        let floats = if is_avx2 { 8 } else { 16 };
        let (start, verts, indices) = random_mesh(&mut rng, 300);
        let mut graph = start.clone();
        for vert_count in [256, 300] {
            graph.copy_from_slice(&start);
            unsafe {
                entry(
                    graph.as_mut_ptr(),
                    verts.as_ptr(),
                    indices.as_ptr(),
                    288,
                    vert_count,
                    0,
                )
            };
            let word = |at: usize| i32::from_le_bytes(graph[at..at + 4].try_into().unwrap());
            want.meshes += 1;
            want.tris_binned += word(GRAPH_TRI_COUNT_OFF) as u64;
            for tile in 0..TILES {
                want.tile_writes += word(GRAPH_COUNTS_LARGE_OFF + tile * 4) as u64;
                want.tile_writes += (0x6ff - word(GRAPH_COUNTS_SMALL_OFF + tile * 4)) as u64;
            }
        }
        let written_before = want.depth_blocks_written;
        for id in 0..i32::from_le_bytes(graph[0..4].try_into().unwrap()) as usize {
            let at = GRAPH_TILE_LISTS_OFF + id * 2;
            let tri = u16::from_le_bytes(graph[at..at + 2].try_into().unwrap());
            let mut depth = vec![0.0f32; 3072];
            let tris = unsafe { graph.as_ptr().add(GRAPH_TRI_BUFFER_OFF) };
            let rasterize = if is_avx2 {
                entry_rasterize_large_avx2
            } else {
                entry_rasterize_large_avx512
            };
            unsafe { rasterize(&tri, 1, tris, depth.as_mut_ptr(), &[0.0; 4]) };
            want.depth_blocks_written += depth
                .chunks(floats)
                .filter(|block| block.iter().any(|&d| d != 0.0))
                .count() as u64;
        }
        let got = counts();
        let new_subtiles = got.large_subtiles - want.large_subtiles;
        assert!(new_subtiles > 0);
        want.large_subtiles = got.large_subtiles;
        want.depth_blocks_skipped +=
            new_subtiles * (192 / floats as u64) - (want.depth_blocks_written - written_before);
        assert_eq!(got, want);
    }
    assert!(want.tile_writes > want.tris_binned && want.depth_blocks_written > 0);
}

#[test]
fn sparse_bin_and_large_rasterize_bit_exact_avx512_vs_avx2() {
    if !(std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma"))
    {
        return;
    }
    let has_512 = std::arch::is_x86_feature_detected!("avx512f");

    fn assert_active_graph_eq(a: &[u8], b: &[u8], tri_count_check: usize, ctx: &str) {
        assert_eq!(
            a[..GRAPH_TILE_LISTS_OFF],
            b[..GRAPH_TILE_LISTS_OFF],
            "{ctx}: header mismatch"
        );
        for t in 0..12usize {
            let c_large = i32::from_le_bytes(a[t * 4..t * 4 + 4].try_into().unwrap());
            let c_small = i32::from_le_bytes(
                a[GRAPH_COUNTS_SMALL_OFF + t * 4..GRAPH_COUNTS_SMALL_OFF + t * 4 + 4]
                    .try_into()
                    .unwrap(),
            );
            let base = GRAPH_TILE_LISTS_OFF + t * GRAPH_TILE_STRIDE;
            let large_len = (c_large.clamp(0, MAX_BATCH_TRIS) as usize) * 2;
            assert_eq!(
                a[base..base + large_len],
                b[base..base + large_len],
                "{ctx}: tile {t} active large list mismatch (count={c_large})"
            );
            let small_start = ((c_small + 1).clamp(0, MAX_BATCH_TRIS) as usize) * 2;
            let small_end = (MAX_BATCH_TRIS as usize) * 2;
            assert_eq!(
                a[base + small_start..base + small_end],
                b[base + small_start..base + small_end],
                "{ctx}: tile {t} active small list mismatch (count={c_small})"
            );
        }
        if tri_count_check > 0 {
            let end = GRAPH_TRI_BUFFER_OFF + tri_count_check * 64;
            assert_eq!(
                a[GRAPH_TRI_BUFFER_OFF..end],
                b[GRAPH_TRI_BUFFER_OFF..end],
                "{ctx}: emitted triangle payload mismatch"
            );
        }
    }

    // 1. Verify sparse tile scatter: active slices match across AVX-512 vs AVX2 AND
    //    unhit tiles keep sentinel 0xDEAD at `list[t][counts[t]]` (zero wasted writes).
    let mut rng = Rng::new(0x5A1E_5120_2026_1223);
    let mut g_avx2 = vec![0u8; GRAPH_BYTES];
    let mut g_512 = vec![0u8; GRAPH_BYTES];
    let sentinel: u16 = 0xDEAD;
    let mut binned = 0usize;
    let mut untouched_slots_verified = 0usize;

    for case in 0..2_000usize {
        let flags = (case % 8) as u32;
        let z_thresh = if case % 5 == 0 {
            0.5
        } else {
            rng.f32_range(-2.0, 50.0)
        };
        init_graph(&mut g_avx2, flags, z_thresh);
        // Seed every tile list slot 0 and 0x6ff with sentinel 0xDEAD.
        for t in 0..12usize {
            let base = GRAPH_TILE_LISTS_OFF + t * GRAPH_TILE_STRIDE;
            g_avx2[base..base + 2].copy_from_slice(&sentinel.to_le_bytes());
            let top = base + 0x6ff * 2;
            g_avx2[top..top + 2].copy_from_slice(&sentinel.to_le_bytes());
        }
        g_512.copy_from_slice(&g_avx2);

        let (v0, v1, v2) = match case % 5 {
            0 => {
                let x = rng.f32_range(1.0, 120.0);
                let y = rng.f32_range(1.0, 64.0);
                let s = rng.f32_range(0.5, 3.8);
                (
                    AlignedVec4([x, y, rng.f32_range(0.2, 20.0), 1.0]),
                    AlignedVec4([x, y + s, rng.f32_range(0.2, 20.0), 1.0]),
                    AlignedVec4([x + s, y, rng.f32_range(0.2, 20.0), 1.0]),
                )
            }
            1 => {
                let specials = [0.0f32, -0.0, f32::NAN, f32::INFINITY, 32.0, 24.0, -5.0];
                let mut p = || specials[(rng.next_u32() as usize) % specials.len()];
                (
                    AlignedVec4([p(), p(), p(), 1.0]),
                    AlignedVec4([p(), p(), p(), 1.0]),
                    AlignedVec4([p(), p(), p(), 1.0]),
                )
            }
            _ => {
                let x = rng.f32_range(-10.0, 120.0);
                let y = rng.f32_range(-10.0, 64.0);
                let s = rng.f32_range(4.0, 28.0);
                (
                    AlignedVec4([x, y, rng.f32_range(0.2, 20.0), 1.0]),
                    AlignedVec4([
                        x + rng.f32_range(-4.0, 8.0),
                        y + s,
                        rng.f32_range(0.2, 20.0),
                        1.0,
                    ]),
                    AlignedVec4([
                        x + s,
                        y + rng.f32_range(-4.0, 8.0),
                        rng.f32_range(0.2, 20.0),
                        1.0,
                    ]),
                )
            }
        };

        let out2 = unsafe { g_avx2.as_mut_ptr().add(GRAPH_TRI_BUFFER_OFF) };
        let r2 = unsafe {
            entry_setup_and_bin_triangle_avx2(g_avx2.as_mut_ptr(), &v0.0, &v1.0, &v2.0, out2, 0, 7)
        };
        if has_512 {
            let out5 = unsafe { g_512.as_mut_ptr().add(GRAPH_TRI_BUFFER_OFF) };
            let r5 = unsafe {
                entry_setup_and_bin_triangle_avx512(
                    g_512.as_mut_ptr(),
                    &v0.0,
                    &v1.0,
                    &v2.0,
                    out5,
                    0,
                    7,
                )
            };
            assert_eq!(r5, r2, "case {case}: AVX-512 vs AVX2 return mismatch");
            assert_active_graph_eq(&g_512, &g_avx2, r2 as usize, &format!("setup case {case}"));
            // Exact byte match too because both AVX-512 and AVX2 now only touch hit tiles.
            assert_eq!(
                g_512, g_avx2,
                "case {case}: full graph mismatch between AVX-512 and AVX2"
            );
        }
        if r2 != 0 {
            binned += 1;
            for t in 0..12usize {
                let c_large = i32::from_le_bytes(g_avx2[t * 4..t * 4 + 4].try_into().unwrap());
                let c_small = i32::from_le_bytes(
                    g_avx2[GRAPH_COUNTS_SMALL_OFF + t * 4..GRAPH_COUNTS_SMALL_OFF + t * 4 + 4]
                        .try_into()
                        .unwrap(),
                );
                let base = GRAPH_TILE_LISTS_OFF + t * GRAPH_TILE_STRIDE;
                if c_large == 0 {
                    let got = u16::from_le_bytes(g_avx2[base..base + 2].try_into().unwrap());
                    assert_eq!(
                        got, sentinel,
                        "case {case} tile {t}: unhit large slot was clobbered"
                    );
                    untouched_slots_verified += 1;
                }
                if c_small == 0x6ff {
                    let top = base + 0x6ff * 2;
                    let got = u16::from_le_bytes(g_avx2[top..top + 2].try_into().unwrap());
                    assert_eq!(
                        got, sentinel,
                        "case {case} tile {t}: unhit small slot was clobbered"
                    );
                }
            }
        }
    }
    assert!(binned > 300, "expected >300 binned triangles, got {binned}");
    assert!(untouched_slots_verified > 2000);

    // 2. Verify large rasterizer: AVX-512 beside AVX2, over depths of 0 and more.
    init_graph(&mut g_avx2, 0x7, 100.0);
    let mut tri_buf = vec![0u8; 256 * 64];
    let mut l_ids = Vec::new();
    let mut k = 0i32;
    while l_ids.len() < 96 && k < 256 {
        let v0 = AlignedVec4([
            rng.f32_range(-2.0, 28.0),
            rng.f32_range(-2.0, 20.0),
            rng.f32_range(0.2, 8.0),
            1.0,
        ]);
        let v1 = AlignedVec4([
            v0.0[0] + rng.f32_range(-2.0, 10.0),
            v0.0[1] + rng.f32_range(4.5, 16.0),
            rng.f32_range(0.2, 8.0),
            1.0,
        ]);
        let v2 = AlignedVec4([
            v0.0[0] + rng.f32_range(4.5, 16.0),
            v0.0[1] + rng.f32_range(-2.0, 8.0),
            rng.f32_range(0.2, 8.0),
            1.0,
        ]);
        if unsafe {
            entry_setup_and_bin_triangle_avx2(
                g_avx2.as_mut_ptr(),
                &v0.0,
                &v1.0,
                &v2.0,
                tri_buf.as_mut_ptr(),
                k,
                0,
            )
        } != 0
        {
            let cnt_large = i32::from_le_bytes(g_avx2[0..4].try_into().unwrap());
            if cnt_large > l_ids.len() as i32 {
                l_ids.push(k as u16);
            }
            k += 1;
        }
    }
    assert!(l_ids.len() >= 32);

    let tile0 = [0.0f32; 4];
    for init_mode in 0..3usize {
        let mut depth_init = vec![0.0f32; 3072];
        for d in &mut depth_init {
            *d = match init_mode {
                0 => 1.0, // Exact retail `0x145283505` / `0x1452836a0` clear value
                1 => 0.0,
                _ => rng.f32_range(0.0, 2.0),
            };
        }
        let mut d_avx2 = depth_init.clone();
        unsafe {
            occ_rasterize_large_avx2(
                l_ids.as_ptr(),
                l_ids.len() as i32,
                tri_buf.as_ptr(),
                d_avx2.as_mut_ptr(),
                &tile0,
            );
        }
        if has_512 {
            let mut d_512 = depth_init.clone();
            unsafe {
                occ_rasterize_large_avx512(
                    l_ids.as_ptr(),
                    l_ids.len() as i32,
                    tri_buf.as_ptr(),
                    d_512.as_mut_ptr(),
                    &tile0,
                );
            }
            for (i, (&a, &b)) in d_512.iter().zip(&d_avx2).enumerate() {
                assert_eq!(
                    a.to_bits(),
                    b.to_bits(),
                    "large rasterize init_mode={init_mode} float[{i}]: avx512={a} ({:#010x}) vs avx2={b} ({:#010x})",
                    a.to_bits(),
                    b.to_bits(),
                );
            }
        }
    }
}

/// All of a graph that anything reads. (The engine's setup leaves the number of a triangle behind the end of the lists of tiles it does not hit.)
fn same_as_the_engine(g: &[u8], engine: &[u8], what: &str) {
    let i32_at = |at: usize| i32::from_le_bytes(engine[at..at + 4].try_into().unwrap());
    let same = |from: usize, to: usize, part: &str| {
        assert_eq!(g[from..to], engine[from..to], "{what}: {part}")
    };
    same(0, GRAPH_TILE_LISTS_OFF, "counts");
    for t in 0..12 {
        let list = GRAPH_TILE_LISTS_OFF + t * GRAPH_TILE_STRIDE;
        same(
            list,
            list + i32_at(t * 4).clamp(0, MAX_BATCH_TRIS) as usize * 2,
            "large",
        );
        let first = (i32_at(GRAPH_COUNTS_SMALL_OFF + t * 4) + 1).clamp(0, MAX_BATCH_TRIS) as usize;
        same(
            list + first * 2,
            list + MAX_BATCH_TRIS as usize * 2,
            "small",
        );
    }
    let triangles = i32_at(GRAPH_TRI_COUNT_OFF).clamp(0, MAX_BATCH_TRIS) as usize;
    same(
        GRAPH_TRI_BUFFER_OFF,
        GRAPH_TRI_BUFFER_OFF + triangles * 64,
        "triangles",
    );
}

fn assert_f32_bits_eq(got: &[f32], exp: &[f32], ctx: &str) {
    assert_eq!(got.len(), exp.len(), "{ctx}: len mismatch");
    for (i, (&g, &e)) in got.iter().zip(exp.iter()).enumerate() {
        let gb = g.to_bits();
        let eb = e.to_bits();
        if gb != eb {
            panic!(
                "{ctx}: bit mismatch at float[{i}]: rust={g} ({gb:#010x}) vs retail={e} ({eb:#010x})"
            );
        }
    }
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn the_engine_draws_the_same() {
    if !super::super::has_avx512() {
        return;
    }
    let retail = engine();
    set_image_base(retail.base);

    type FnSmall = unsafe extern "win64" fn(*const u16, u32, *const u8, *mut f32, *const [f32; 4]);
    type FnLarge = unsafe extern "win64" fn(*const u16, i32, *const u8, *mut f32, *const [f32; 4]);
    type FnSetup = unsafe extern "win64" fn(
        *mut u8,
        *const [f32; 4],
        *const [f32; 4],
        *const [f32; 4],
        *mut u8,
        i32,
        i32,
    ) -> u64;
    type FnMesh = unsafe extern "win64" fn(*mut u8, *const [f32; 4], *const u8, i32, i32, u8);

    let retail_small: FnSmall = unsafe { retail.function(OCC_RASTERIZE_SMALL_RVA) };
    let retail_large: FnLarge = unsafe { retail.function(OCC_RASTERIZE_LARGE_RVA) };
    let retail_setup: FnSetup = unsafe { retail.function(OCC_SETUP_AND_BIN_TRIANGLE_RVA) };
    let retail_mesh: FnMesh = unsafe { retail.function(OCC_TRANSFORM_AND_BIN_MESH_RVA) };

    let (mesh, setup): (FnMesh, FnSetup) = (
        entry_transform_and_bin_mesh_avx512,
        entry_setup_and_bin_triangle_avx512,
    );
    let (small, large): (FnSmall, FnLarge) =
        (entry_rasterize_small_avx512, entry_rasterize_large_avx512);

    let mut rng = Rng::new(0xC0DE_5120_2026_1219);
    let mut g_ref = vec![0u8; GRAPH_BYTES];
    let mut g_tst = vec![0u8; GRAPH_BYTES];

    // -----------------------------------------------------------------
    // 1. Differential Fuzz: `0x4de98b0` (Setup & Bin Triangle) — 6,000 cases
    //    Covers large, small, tiny (flags 0..7), degenerate, backface,
    //    clipped/OOB, negative z/w, NaN, Inf, -0.0, exact tile borders!
    // -----------------------------------------------------------------
    let mut setup_binned = 0usize;
    for case in 0..6000usize {
        let flags = (case % 8) as u32;
        let z_thresh = if case % 5 == 0 {
            0.5
        } else {
            rng.f32_range(-5.0, 50.0)
        };
        init_graph(&mut g_ref, flags, z_thresh);
        init_graph(&mut g_tst, flags, z_thresh);

        let (v0, v1, v2) = match case % 20 {
            0 => {
                // Tiny triangle (extent <= 2.0) to hit +0x4de9f00 pixel-coverage test.
                let x = rng.f32_range(-2.0, 128.0);
                let y = rng.f32_range(-2.0, 72.0);
                (
                    [x, y, rng.f32_range(0.1, 100.0), 1.0],
                    [
                        x + rng.f32_range(0.0, 1.9),
                        y + rng.f32_range(-0.5, 1.9),
                        rng.f32_range(0.1, 100.0),
                        1.0,
                    ],
                    [
                        x + rng.f32_range(-0.5, 1.9),
                        y + rng.f32_range(0.0, 1.9),
                        rng.f32_range(0.1, 100.0),
                        1.0,
                    ],
                )
            }
            1 => {
                // Small triangle (extent in 1.5..4.5) crossing the 4.0 boundary.
                let x = rng.f32_range(-4.0, 130.0);
                let y = rng.f32_range(-4.0, 74.0);
                (
                    [x, y, rng.f32_range(0.2, 20.0), 1.0],
                    [
                        x + rng.f32_range(0.0, 4.5),
                        y + rng.f32_range(-1.0, 4.5),
                        rng.f32_range(0.2, 20.0),
                        1.0,
                    ],
                    [
                        x + rng.f32_range(-1.0, 4.5),
                        y + rng.f32_range(0.0, 4.5),
                        rng.f32_range(0.2, 20.0),
                        1.0,
                    ],
                )
            }
            2 => {
                // Degenerate / zero-area / collinear.
                let x = rng.f32_range(0.0, 120.0);
                let y = rng.f32_range(0.0, 70.0);
                (
                    [x, y, 2.0, 1.0],
                    [x + 5.0, y + 5.0, 2.0, 1.0],
                    [x + 10.0, y + 10.0, 2.0, 1.0],
                )
            }
            3 => {
                // Exact NaN / Inf / -0.0 / negative z stress.
                let specials = [
                    0.0f32,
                    -0.0,
                    f32::NAN,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    32.0,
                    24.0,
                    -5.0,
                    128.0,
                ];
                let pick = |r: &mut Rng| specials[(r.next_u32() as usize) % specials.len()];
                (
                    [pick(&mut rng), pick(&mut rng), pick(&mut rng), 1.0],
                    [pick(&mut rng), pick(&mut rng), pick(&mut rng), 1.0],
                    [pick(&mut rng), pick(&mut rng), pick(&mut rng), 1.0],
                )
            }
            _ => (
                [
                    rng.f32_range(-20.0, 148.0),
                    rng.f32_range(-20.0, 92.0),
                    rng.f32_range(0.05, 50.0),
                    1.0,
                ],
                [
                    rng.f32_range(-20.0, 148.0),
                    rng.f32_range(-20.0, 92.0),
                    rng.f32_range(0.05, 50.0),
                    1.0,
                ],
                [
                    rng.f32_range(-20.0, 148.0),
                    rng.f32_range(-20.0, 92.0),
                    rng.f32_range(0.05, 50.0),
                    1.0,
                ],
            ),
        };

        let local_idx = (case % 32) as i32;
        let base_idx = ((case / 32) % 64) as i32;
        let out_ref = unsafe { g_ref.as_mut_ptr().add(GRAPH_TRI_BUFFER_OFF) };
        let out_tst = unsafe { g_tst.as_mut_ptr().add(GRAPH_TRI_BUFFER_OFF) };

        let r_ref = unsafe {
            retail_setup(
                g_ref.as_mut_ptr(),
                &AlignedVec4(v0).0,
                &AlignedVec4(v1).0,
                &AlignedVec4(v2).0,
                out_ref,
                local_idx,
                base_idx,
            )
        };
        let r_tst = unsafe {
            setup(
                g_tst.as_mut_ptr(),
                &AlignedVec4(v0).0,
                &AlignedVec4(v1).0,
                &AlignedVec4(v2).0,
                out_tst,
                local_idx,
                base_idx,
            )
        };
        assert_eq!(r_tst, r_ref, "0x4de98b0 return mismatch on case {case}");
        assert_eq!(
            g_tst[..GRAPH_TILE_LISTS_OFF],
            g_ref[..GRAPH_TILE_LISTS_OFF],
            "0x4de98b0 case {case} (flags={flags}) header mismatch"
        );
        for t in 0..12usize {
            let c_l = i32::from_le_bytes(g_ref[t * 4..t * 4 + 4].try_into().unwrap())
                .clamp(0, MAX_BATCH_TRIS) as usize;
            let c_s = i32::from_le_bytes(
                g_ref[GRAPH_COUNTS_SMALL_OFF + t * 4..GRAPH_COUNTS_SMALL_OFF + t * 4 + 4]
                    .try_into()
                    .unwrap(),
            );
            let base = GRAPH_TILE_LISTS_OFF + t * GRAPH_TILE_STRIDE;
            assert_eq!(
                g_tst[base..base + c_l * 2],
                g_ref[base..base + c_l * 2],
                "0x4de98b0 case {case} tile {t} large list mismatch"
            );
            let s0 = ((c_s + 1).clamp(0, MAX_BATCH_TRIS) as usize) * 2;
            let s1 = (MAX_BATCH_TRIS as usize) * 2;
            assert_eq!(
                g_tst[base + s0..base + s1],
                g_ref[base + s0..base + s1],
                "0x4de98b0 case {case} tile {t} small list mismatch"
            );
        }
        if r_ref != 0 {
            let tri_off = GRAPH_TRI_BUFFER_OFF + (local_idx as usize) * 64;
            assert_eq!(
                g_tst[tri_off..tri_off + 64],
                g_ref[tri_off..tri_off + 64],
                "0x4de98b0 case {case} tri payload mismatch"
            );
        }
        if r_ref != 0 {
            setup_binned += 1;
        }
    }
    println!("[oracle] 0x4de98b0: 6000/6000 bit-exact (binned={setup_binned})");

    // -----------------------------------------------------------------
    // 2. Differential Fuzz: `0x4de9760` (Transform & Bin Mesh) — 400 meshes
    //    Covers multi-triangle meshes, 0x700 cap, base > 0x6fd, index_count <= 0,
    //    non-multiple-of-3 index counts, odd vertex counts, and every other one clipped.
    // -----------------------------------------------------------------
    let mut mesh_total_emitted = 0usize;
    let mut clipped = 0usize;
    let mut g_game = vec![0u8; GRAPH_BYTES];
    // Where the engine's clipping keeps the corners it cuts: two places that a graph points to.
    let mut corners = [
        vec![AlignedVec4::default(); 0x4000],
        vec![AlignedVec4::default(); 0x4000],
    ];
    let corners = corners.each_mut().map(|c| c.as_mut_ptr() as u64);
    for case in 0..400usize {
        let flags = (case % 8) as u32;
        init_graph(&mut g_ref, flags, 50.0);
        init_graph(&mut g_tst, flags, 50.0);

        for g in [&mut g_ref, &mut g_tst] {
            for (i, at) in corners.iter().enumerate() {
                g[0x26900 + i * 8..][..8].copy_from_slice(&at.to_le_bytes());
            }
        }

        // Random viewport-like projection matrix.
        let mat = [
            [
                rng.f32_range(10.0, 40.0),
                rng.f32_range(-5.0, 5.0),
                0.0,
                rng.f32_range(-0.02, 0.02),
            ],
            [
                rng.f32_range(-5.0, 5.0),
                rng.f32_range(10.0, 30.0),
                0.0,
                rng.f32_range(-0.02, 0.02),
            ],
            [0.0, 0.0, rng.f32_range(0.5, 2.0), rng.f32_range(0.05, 0.2)],
            [
                rng.f32_range(10.0, 110.0),
                rng.f32_range(5.0, 65.0),
                rng.f32_range(1.0, 10.0),
                rng.f32_range(1.0, 3.0),
            ],
        ];
        let z_scale = rng.f32_range(0.5, 2.0);
        write_matrix(&mut g_ref, mat, z_scale);
        write_matrix(&mut g_tst, mat, z_scale);

        let base_cnt: i32 = match case {
            0 => 0x6fe,
            1 => 0x6fd,
            2 => 0x6f8,
            _ => (case % 16) as i32,
        };
        g_ref[GRAPH_TRI_COUNT_OFF..GRAPH_TRI_COUNT_OFF + 4]
            .copy_from_slice(&base_cnt.to_le_bytes());
        g_tst[GRAPH_TRI_COUNT_OFF..GRAPH_TRI_COUNT_OFF + 4]
            .copy_from_slice(&base_cnt.to_le_bytes());
        g_game.copy_from_slice(&g_tst);

        let vcount: i32 = match case {
            3 => 0,
            4 => 1,
            5 => 3,
            6 => 5,
            _ => 3 + ((rng.next_u32() % 90) as i32),
        };
        let mut verts = vec![[0.0f32; 4]; vcount.max(1) as usize];
        for v in &mut verts {
            *v = [
                rng.f32_range(-2.5, 2.5),
                rng.f32_range(-2.5, 2.5),
                // (Before and behind the eye.)
                rng.f32_range(if case % 4 == 1 { -40.0 } else { 0.2 }, 8.0),
                1.0,
            ];
        }

        let icount: i32 = match case {
            3 => 0,
            4 => -3,
            5 => 2, // tests rbx=3 >= limit=2 (1 triangle!)
            _ => 3 * (1 + ((rng.next_u32() % 45) as i32)),
        };
        let mut indices = vec![0u8; (icount.max(3) + 3) as usize];
        let vmax_idx = (vcount.max(1) as u32).min(256);
        for idx in &mut indices {
            *idx = (rng.next_u32() % vmax_idx) as u8;
        }

        let clip_flag = (case % 2) as u8;
        unsafe {
            retail_mesh(
                g_ref.as_mut_ptr(),
                verts.as_ptr(),
                indices.as_ptr(),
                icount,
                vcount,
                clip_flag,
            );
        }
        unsafe {
            mesh(
                g_tst.as_mut_ptr(),
                verts.as_ptr(),
                indices.as_ptr(),
                icount,
                vcount,
                clip_flag,
            )
        };
        clipped += usize::from(
            clip_flag != 0
                && g_ref[GRAPH_TRI_COUNT_OFF..GRAPH_TRI_COUNT_OFF + 4] != base_cnt.to_le_bytes(),
        );
        // In the game the engine's clipping then calls our setup.
        // SAFETY: the same function, replaced, and a graph of the test's own.
        unsafe {
            set_image_base(replaced().base);
            let mesh: FnMesh = replaced().function(OCC_TRANSFORM_AND_BIN_MESH_RVA);
            mesh(
                g_game.as_mut_ptr(),
                verts.as_ptr(),
                indices.as_ptr(),
                icount,
                vcount,
                clip_flag,
            );
            set_image_base(retail.base);
        }
        for (g, what) in [(&g_tst, "ours"), (&g_game, "replaced")] {
            same_as_the_engine(
                g,
                &g_ref,
                &format!("0x4de9760 {what}, mesh {case} (clip={clip_flag})"),
            );
        }
        let after = i32::from_le_bytes(
            g_ref[GRAPH_TRI_COUNT_OFF..GRAPH_TRI_COUNT_OFF + 4]
                .try_into()
                .unwrap(),
        );
        mesh_total_emitted += (after - base_cnt).max(0) as usize;
    }
    assert!(clipped > 100, "{clipped} meshes were clipped");
    println!(
        "[oracle] {clipped} clipped meshes; 0x4de9760: 400/400 bit-exact (total emitted={mesh_total_emitted})"
    );

    // -----------------------------------------------------------------
    // 3. Differential Fuzz: `0x5283bf0` (Large Rasterizer) & `0x52836e0` (Small Rasterizer)
    //    1,000 randomized multi-triangle tiles each + edge-case tiles (NaN, -0.0, negative depth)!
    // -----------------------------------------------------------------
    let mut large_tris_tested = 0usize;
    let mut small_tris_tested = 0usize;
    // The retail kernels use aligned SIMD loads, including VMOVAPS on
    // caller-provided vertices and depth rows even in a debug build.
    #[repr(align(64))]
    struct Depth([f32; 3072]);
    let mut depth_ref = Depth([0.0; 3072]);
    let depth_ref = &mut depth_ref.0[..];
    let mut depth_tst = Depth([0.0; 3072]);
    let depth_tst = &mut depth_tst.0[..];

    for round in 0..1000usize {
        init_graph(&mut g_ref, 0x7, 100.0);
        let tx = ((round % 4) * 32) as f32;
        let ty = (((round / 4) % 3) * 24) as f32;
        let tile_origin = [tx, ty, tx, tx];

        // Generate 24 triangles via retail setup (both small and large) overlapping this tile.
        let mut tri_buf = vec![0u8; 64 * 64];
        let mut large_ids = Vec::new();
        let mut small_ids = Vec::new();
        for k in 0..24i32 {
            let is_small_gen = k % 2 == 0;
            let span = if is_small_gen { 3.5 } else { 30.0 };
            let x = tx + rng.f32_range(-4.0, 34.0);
            let y = ty + rng.f32_range(-4.0, 26.0);
            let v0 = [x, y, rng.f32_range(0.2, 20.0), 1.0];
            let v1 = [
                x + rng.f32_range(0.2, span),
                y + rng.f32_range(-2.0, span),
                rng.f32_range(0.2, 20.0),
                1.0,
            ];
            let v2 = [
                x + rng.f32_range(-2.0, span),
                y + rng.f32_range(0.2, span),
                rng.f32_range(0.2, 20.0),
                1.0,
            ];
            let emitted = unsafe {
                retail_setup(
                    g_ref.as_mut_ptr(),
                    &AlignedVec4(v0).0,
                    &AlignedVec4(v1).0,
                    &AlignedVec4(v2).0,
                    tri_buf.as_mut_ptr(),
                    k,
                    0,
                )
            };
            if emitted != 0 {
                if is_small_gen {
                    small_ids.push(k as u16);
                } else {
                    large_ids.push(k as u16);
                }
            }
        }

        // Initialize depth buffer with normal, negative, -0.0, or NaN values on stress rounds.
        for (j, d) in depth_ref.iter_mut().enumerate() {
            *d = match round % 10 {
                0 => -0.0,
                1 => {
                    if j % 17 == 0 {
                        f32::NAN
                    } else if j % 7 == 0 {
                        -1.5
                    } else {
                        0.0
                    }
                }
                2 => rng.f32_range(0.0, 1.0),
                _ => 0.0,
            };
        }
        depth_tst.copy_from_slice(&depth_ref);

        if !large_ids.is_empty() {
            unsafe {
                retail_large(
                    large_ids.as_ptr(),
                    large_ids.len() as i32,
                    tri_buf.as_ptr(),
                    depth_ref.as_mut_ptr(),
                    &tile_origin,
                );
            }
            unsafe {
                large(
                    large_ids.as_ptr(),
                    large_ids.len() as i32,
                    tri_buf.as_ptr(),
                    depth_tst.as_mut_ptr(),
                    &tile_origin,
                )
            };
            assert_f32_bits_eq(&depth_tst, &depth_ref, &format!("0x5283bf0 round {round}"));
            large_tris_tested += large_ids.len();
        }

        if !small_ids.is_empty() {
            unsafe {
                retail_small(
                    small_ids.as_ptr(),
                    small_ids.len() as u32,
                    tri_buf.as_ptr(),
                    depth_ref.as_mut_ptr(),
                    &tile_origin,
                );
            }
            unsafe {
                small(
                    small_ids.as_ptr(),
                    small_ids.len() as u32,
                    tri_buf.as_ptr(),
                    depth_tst.as_mut_ptr(),
                    &tile_origin,
                )
            };
            assert_f32_bits_eq(&depth_tst, &depth_ref, &format!("0x52836e0 round {round}"));
            small_tris_tested += small_ids.len();
        }
    }
    // Also test tri_count <= 0 for 0x5283bf0.
    depth_tst.copy_from_slice(&depth_ref);
    unsafe {
        retail_large(
            std::ptr::null(),
            0,
            std::ptr::null(),
            depth_ref.as_mut_ptr(),
            &[0.0; 4],
        );
    }
    unsafe {
        large(
            std::ptr::null(),
            0,
            std::ptr::null(),
            depth_tst.as_mut_ptr(),
            &[0.0; 4],
        )
    };
    assert_f32_bits_eq(&depth_tst, &depth_ref, "0x5283bf0 count=0");

    println!(
        "[oracle] 0x5283bf0: 1000/1000 tiles bit-exact ({large_tris_tested} tris); 0x52836e0: 1000/1000 tiles bit-exact ({small_tris_tested} tris)"
    );
}

#[test]
#[ignore = "a measurement; needs the game's program (TEQUILA_TEST_PROGRAM), --release"]
fn race_the_engine_at_drawing() {
    if !super::super::has_avx512() {
        return;
    }
    type FnRaster = unsafe extern "win64" fn(*const u16, i32, *const u8, *mut f32, *const [f32; 4]);
    type FnSetup = unsafe extern "win64" fn(
        *mut u8,
        *const [f32; 4],
        *const [f32; 4],
        *const [f32; 4],
        *mut u8,
        i32,
        i32,
    ) -> u64;
    type FnMesh = unsafe extern "win64" fn(*mut u8, *const [f32; 4], *const u8, i32, i32, u8);
    // SAFETY: the engine's functions of these places. (A count of 32 bits is passed the same with and without a sign.)
    let (retail_small, retail_large, retail_setup, retail_mesh, small, large, mesh): (
        FnRaster,
        FnRaster,
        FnSetup,
        FnMesh,
        FnRaster,
        FnRaster,
        FnMesh,
    ) = unsafe {
        let e = engine();
        set_image_base(e.base);
        (
            e.function(OCC_RASTERIZE_SMALL_RVA),
            e.function(OCC_RASTERIZE_LARGE_RVA),
            e.function(OCC_SETUP_AND_BIN_TRIANGLE_RVA),
            e.function(OCC_TRANSFORM_AND_BIN_MESH_RVA),
            replaced().function(OCC_RASTERIZE_SMALL_RVA),
            replaced().function(OCC_RASTERIZE_LARGE_RVA),
            replaced().function(OCC_TRANSFORM_AND_BIN_MESH_RVA),
        )
    };
    let mut rng = Rng::new(0xC0DE_5120_2026_1219);
    let mut g_ref = vec![0u8; GRAPH_BYTES];
    let mut aligned_verts = [AlignedVec4::default(); 64];
    let b_verts = &mut aligned_verts;
    for AlignedVec4(v) in b_verts.iter_mut() {
        *v = [
            rng.f32_range(-2.0, 2.0),
            rng.f32_range(-2.0, 2.0),
            rng.f32_range(0.5, 6.0),
            1.0,
        ];
    }
    let mut b_indices = [0u8; 288];
    for idx in &mut b_indices {
        *idx = (rng.next_u32() % 64) as u8;
    }
    let b_mat = [
        [30.0, 0.0, 0.0, 0.0],
        [0.0, 22.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.1],
        [64.0, 36.0, 2.0, 1.5],
    ];

    fn reset_counts(buf: &mut [u8]) {
        buf[0..0x30].fill(0);
        for t in 0..12usize {
            let off = GRAPH_COUNTS_SMALL_OFF + t * 4;
            buf[off..off + 4].copy_from_slice(&0x6ff_i32.to_le_bytes());
        }
        buf[GRAPH_TRI_COUNT_OFF..GRAPH_TRI_COUNT_OFF + 4].copy_from_slice(&0i32.to_le_bytes());
    }
    for (triangles, scale) in [(4, 1.0f32), (12, 1.0), (96, 1.0), (96, 0.2), (96, 0.05)] {
        let mut mat = b_mat;
        mat[0][0] *= scale;
        mat[1][1] *= scale;
        init_graph(&mut g_ref, 0x7, 100.0);
        write_matrix(&mut g_ref, mat, 1.0);
        let graph = std::cell::RefCell::new(&mut g_ref);
        let run = |f: FnMesh| {
            let mut g = graph.borrow_mut();
            for _ in 0..16 {
                reset_counts(&mut g);
                // SAFETY: a graph and a mesh of the test's own.
                unsafe {
                    f(
                        g.as_mut_ptr(),
                        b_verts.as_ptr().cast(),
                        b_indices.as_ptr(),
                        triangles * 3,
                        64,
                        0,
                    )
                };
            }
            i32::from_le_bytes(
                g[GRAPH_TRI_COUNT_OFF..GRAPH_TRI_COUNT_OFF + 4]
                    .try_into()
                    .unwrap(),
            ) as u32
        };
        race(
            &format!("mesh of {triangles} triangles, scale {scale}"),
            16,
            || run(retail_mesh),
            || run(mesh),
        );
    }
    init_graph(&mut g_ref, 0x7, 100.0);
    let mut tri_buf = vec![0u8; 256 * 64];
    let mut l_ids = Vec::new();
    let mut s_ids = Vec::new();
    let mut k = 0i32;
    while l_ids.len() < 128 && k < 256 {
        let v0 = [
            rng.f32_range(0.0, 24.0),
            rng.f32_range(0.0, 18.0),
            rng.f32_range(0.5, 10.0),
            1.0,
        ];
        let v1 = [
            v0[0] + rng.f32_range(6.0, 16.0),
            v0[1] + rng.f32_range(-2.0, 6.0),
            rng.f32_range(0.5, 10.0),
            1.0,
        ];
        let v2 = [
            v0[0] + rng.f32_range(0.0, 10.0),
            v0[1] + rng.f32_range(6.0, 14.0),
            rng.f32_range(0.5, 10.0),
            1.0,
        ];
        if unsafe {
            retail_setup(
                g_ref.as_mut_ptr(),
                &AlignedVec4(v0).0,
                &AlignedVec4(v1).0,
                &AlignedVec4(v2).0,
                tri_buf.as_mut_ptr(),
                k,
                0,
            )
        } != 0
        {
            l_ids.push(k as u16);
            k += 1;
        }
    }
    while s_ids.len() < 128 && k < 256 {
        let v0 = [
            rng.f32_range(1.0, 26.0),
            rng.f32_range(1.0, 18.0),
            rng.f32_range(0.5, 10.0),
            1.0,
        ];
        let v1 = [
            v0[0] + rng.f32_range(1.5, 3.5),
            v0[1] + rng.f32_range(0.0, 1.5),
            rng.f32_range(0.5, 10.0),
            1.0,
        ];
        let v2 = [
            v0[0] + rng.f32_range(0.0, 2.0),
            v0[1] + rng.f32_range(1.5, 3.5),
            rng.f32_range(0.5, 10.0),
            1.0,
        ];
        if unsafe {
            retail_setup(
                g_ref.as_mut_ptr(),
                &AlignedVec4(v0).0,
                &AlignedVec4(v1).0,
                &AlignedVec4(v2).0,
                tri_buf.as_mut_ptr(),
                k,
                0,
            )
        } != 0
        {
            s_ids.push(k as u16);
            k += 1;
        }
    }
    #[repr(align(64))]
    struct Depth([f32; 3072]);
    let depth = std::cell::RefCell::new(Depth([1.0; 3072]));
    let run = |f: FnRaster, ids: &[u16]| {
        let mut d = depth.borrow_mut();
        for _ in 0..8 {
            d.0.fill(1.0);
            // SAFETY: triangles and depths of the test's own.
            unsafe {
                f(
                    ids.as_ptr(),
                    ids.len() as i32,
                    tri_buf.as_ptr(),
                    d.0.as_mut_ptr(),
                    &[0.0; 4],
                )
            };
        }
        d.0.iter().fold(0u32, |sum, d| {
            sum.wrapping_mul(31).wrapping_add(d.to_bits())
        })
    };
    for n in [1, 8, 64] {
        race(
            &format!("{n} large triangles"),
            8,
            || run(retail_large, &l_ids[..n]),
            || run(large, &l_ids[..n]),
        );
        race(
            &format!("{n} small triangles"),
            8,
            || run(retail_small, &s_ids[..n]),
            || run(small, &s_ids[..n]),
        );
    }
}
