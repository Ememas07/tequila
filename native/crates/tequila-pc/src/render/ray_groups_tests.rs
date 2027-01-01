use super::*;
use crate::render::testgpu::{Gpu, committed};

/// Tables as the engine makes them: counts of rays, and the program of each material.
struct Made {
    counts: Vec<u32>,
    starts: Vec<u32>,
    groups: Vec<u32>,
    rows: Vec<u16>,
    materials: Vec<u32>,
    program: Vec<u32>,
}

fn made(counts: &[u32], programs: u32) -> Made {
    let places = counts.len();
    let program: Vec<u32> = (0..places).map(|i| if i + 2 >= places { programs - (places - i) as u32 } else { i as u32 * 7 % (programs - 2) }).collect();
    // (The runs of 64 places come in any order.)
    let (mut starts, mut next) = (vec![0; places], 0);
    for run in (0..places.div_ceil(64)).rev() {
        for i in run * 64..places.min(run * 64 + 64) {
            starts[i] = next;
            next += counts[i];
        }
    }
    let mut groups = vec![0u32; programs as usize * 8];
    let mut rows = vec![0xeeee_u16; places * programs as usize + 1];
    for (i, &n) in counts.iter().enumerate().filter(|(_, n)| **n != 0) {
        let p = program[i] as usize;
        rows[p * places + groups[p * 8 + 1] as usize] = i as u16;
        groups[p * 8] = groups[p * 8].max(n.div_ceil(32));
        groups[p * 8 + 1] += 1;
        groups[p * 8 + 2] = 1;
    }
    let mut materials = vec![0u32; places * 29];
    program.iter().enumerate().for_each(|(i, p)| materials[i * 29] = p << 22 | 0x3_ffff);
    Made { counts: counts.to_vec(), starts, groups, rows, materials, program }
}

/// What the programs then shade: for each, the groups of rays, each by its first ray and how many.
fn shaded(m: &Made) -> (Vec<Vec<(u32, u32)>>, u32) {
    let (places, mut sent) = (m.counts.len(), 0);
    let all = m.groups.chunks(8).enumerate().map(|(p, g)| {
        sent += g[0] * g[1];
        let mut groups = Vec::new();
        for y in 0..g[1] as usize {
            let place = m.rows[p * places + y] as usize;
            groups.extend((0..g[0]).filter(|x| x * 32 < m.counts[place]).map(|x| (m.starts[place] + x * 32, (m.counts[place] - x * 32).min(32))));
        }
        groups.sort_unstable();
        groups
    });
    (all.collect(), sent)
}

fn words(bytes: Vec<u8>) -> Vec<u32> {
    bytes.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}

fn cut(gpu: &Gpu, ours: &Programs, m: &Made, turn: usize) -> Made {
    let buffer = |bytes: Vec<u8>| {
        let to = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len().next_multiple_of(4) as u64, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        gpu.write_buffer(&to, 0, &bytes);
        to
    };
    let of = |w: &[u32]| buffer(w.iter().flat_map(|w| w.to_le_bytes()).collect());
    let [counts, starts, groups, materials] = [&m.counts, &m.starts, &m.groups, &m.materials].map(|w| of(w));
    let rows = buffer(m.rows.iter().flat_map(|w| w.to_le_bytes()).collect());
    // SAFETY: an open list and buffers that stay until it has run.
    gpu.run(|list| unsafe {
        let tables = Tables {
            materials: materials.GetGPUVirtualAddress(),
            groups: groups.GetGPUVirtualAddress(),
            counts: counts.GetGPUVirtualAddress(),
            starts: starts.GetGPUVirtualAddress(),
            rows: rows.GetGPUVirtualAddress(),
            places: m.counts.len() as u32,
            programs: (m.groups.len() / 8) as u32,
        };
        ours.record(list, &tables, PIECE, turn);
    });
    let read = |b: &ID3D12Resource, n: usize| words(gpu.read_buffer(b, 0, 4 * n as u64));
    let rows = read(&rows, m.rows.len().div_ceil(2)).into_iter().flat_map(|w| [w as u16, (w >> 16) as u16]).take(m.rows.len()).collect();
    Made {
        counts: read(&counts, m.counts.len()),
        starts: read(&starts, m.counts.len()),
        groups: read(&groups, m.groups.len()),
        rows,
        materials: m.materials.clone(),
        program: m.program.clone(),
    }
}

#[test]
fn every_ray_stays_in_its_group_and_with_its_program() {
    let Some(gpu) = Gpu::get() else { return };
    let ours = Programs::new(&gpu.device).expect("our programs");
    let mut seed = 0x9e37_79b9_u32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    // (Places, programs, one in so many has rays, one of those in so many has a great many.)
    for (turn, (places, programs, some, many)) in [(16_385, 361, 12, 40), (16_386, 363, 90, 6), (300, 9, 3, 4), (130, 5, 1, 2), (64, 4, 2, 1), (5, 3, 1, 1)].into_iter().enumerate() {
        let counts: Vec<u32> = (0..places)
            .map(|_| match (random() % some, random() % many) {
                (0, 0) => 1 + random() % 40_000,
                (0, _) => 1 + random() % 200,
                _ => 0,
            })
            .collect();
        let before = made(&counts, programs);
        let after = cut(&gpu, &ours, &before, turn);
        let ((was, sent), (is, sends)) = (shaded(&before), shaded(&after));
        assert!(was == is, "{places} places, {programs} programs: other groups of rays");
        // (A row that is hardly longer than a piece becomes two of a whole piece.)
        let used = counts.iter().filter(|n| **n != 0).count() as u32;
        assert!(sends <= sent + (PIECE - 1) * used, "{sends} groups instead of {sent}");
        let full: usize = was.iter().map(Vec::len).sum();
        println!("{places} places: {sent} groups before, {sends} now, {full} have rays");
        if places > 10_000 {
            let widest = after.groups.chunks(8).map(|g| g[0]).max().unwrap();
            assert!(widest <= PIECE && sends <= full as u32 + PIECE * used);
        }
    }
    let complaints = gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

#[test]
fn nothing_is_sent_where_there_are_no_rays() {
    let Some(gpu) = Gpu::get() else { return };
    let ours = Programs::new(&gpu.device).expect("our programs");
    let after = cut(&gpu, &ours, &made(&[0; 200], 6), 0);
    assert!(after.groups.iter().all(|n| *n == 0) && after.counts.iter().all(|n| *n == 0));
}

#[test]
fn only_tables_as_we_know_them_are_cut() {
    let b = |len| Bytes { title: 0x1000, va: 0x1000, len };
    let of = |rows| Use { starts: b(0x10004), groups: b(0x2d20), rows: b(rows), materials: b(116 * 16_384) };
    assert_eq!(sizes(&of(0xb4_82d2), &b(0x10004)), Some([16_385, 361]));
    assert_eq!(sizes(&of(0xb4_82d0), &b(0x10004)), None);
    assert_eq!(sizes(&of(0xb4_82d2), &b(0x10008)), None);
    assert!(follows(Some(OFFSETS)) && SORTERS.iter().all(|s| follows(Some(s.0))) && !follows(Some(1)) && !follows(None));
}
