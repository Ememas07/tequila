//! The camera's constants, which of what was told fits a picture, and the program that makes the guides, on the card.
use super::super::testgpu::{Gpu, committed};
use super::super::textures::Textures;
use super::super::passes::{Is, texture, turn_batch};
use super::*;

#[test]
fn a_successful_raw_resolve_wins_over_late_reports_from_parallel_lists() {
    let raw = Backoff::new(3);
    assert_eq!(raw.fail(10, true, Some(1)), None);
    assert_eq!(raw.fail(20, true, Some(2)), None);
    assert!(!raw.reset(Some(1))); // Late success cannot erase frame 2.
    assert_eq!(raw.failed(), 2);
    assert!(!raw.reset(Some(2)));
    for frame in [2, 1, 2] {
        assert_eq!(raw.fail(21, true, Some(frame)), None);
    }
    assert_eq!(raw.failed(), 0);
    assert_eq!(raw.fail(30, true, Some(3)), None);
    assert_eq!(raw.failed(), 1);
    assert!(!raw.reset(Some(4)));
    assert_eq!(raw.fail(41, true, Some(4)), None);
    assert_eq!(raw.failed(), 0);
}

#[test]
fn repeated_raw_pauses_expire_independently_of_rr_and_success_restores_the_short_retry() {
    let raw = Backoff::new(2);
    let rr = Backoff::new(30);
    let mut ms = 0;
    let mut frame = 0;
    for (attempt, seconds) in [10, 30, 60, 60, 10].into_iter().enumerate() {
        assert_eq!(raw.fail(ms, true, Some(frame)), None);
        assert_eq!(raw.fail(ms + 16, true, Some(frame + 1)), Some(seconds));
        assert!(!raw.permanent());
        assert!(!raw.reset(Some(frame))); // An older list finishes during the pause.
        let retry = ms + 16 + seconds * 1000;
        assert!(raw.waiting(|| retry - 1));
        assert_eq!(raw.fail(retry - 1, true, Some(frame + 2)), None);
        assert_eq!(raw.failed(), 0);
        assert!(!rr.waiting(|| retry - 1));
        assert!(!raw.waiting(|| retry));
        ms = retry;
        frame += 2 + seconds * 60;
        if attempt == 3 {
            assert!(raw.reset(Some(frame)));
            assert!(!raw.reset(Some(frame + 1)));
            frame += 2;
        }
    }
}

#[test]
fn a_small_card_has_no_room_for_it_beside_generated_pictures() {
    const GIB: u64 = 1 << 30;
    let first = |room, generates, short| no_room(room, generates, short, false, 5, 0);
    assert_eq!([first(8 * GIB, true, false), first(8 * GIB, false, true), first(8 * GIB, false, false)], [(true, 5), (true, 5), (false, 0)]);
    assert_eq!([first(NEEDS_CARD, true, true), first(0, true, true)], [(false, 0); 2]);
    // It stays away for a while.
    assert_eq!(no_room(8 * GIB, false, false, true, 15_004, 5), (true, 5));
    assert_eq!(no_room(8 * GIB, false, false, true, 15_005, 5), (false, 5));
}

const DUSK_BUDGET: u64 = 7400 << 20;

fn dusk(p: &mut Pressure, now: u64, used_mib: u64) -> bool {
    let used = used_mib << 20;
    let short = DUSK_BUDGET.saturating_sub(used) < 768 << 20;
    p.update(DUSK_BUDGET, false, short, now, || Some([used, DUSK_BUDGET]))
}

#[test]
fn dusk_on_8gb_stays_on_sr_for_a_minute_then_recovers_with_real_headroom() {
    for guard in [true, false] {
        let mut p = Pressure::new(guard);
        let (mut sr, mut fallbacks, mut recoveries) = (false, 0, 0);
        // Feed the allocation back into the next sample. Recreating RR costs the
        // same 668 MiB that switching to SR freed in the Wave 28 Dusk trace.
        for now in (0..=60_000).step_by(50) {
            let next = dusk(&mut p, now, if sr { 6262 } else { 6930 });
            if next != sr {
                if next {
                    fallbacks += 1;
                } else {
                    recoveries += 1;
                }
                sr = next;
            }
        }
        if guard {
            assert_eq!((fallbacks, recoveries, p.trips), (1, 0, 0));
            assert!(sr);
            assert!(!dusk(&mut p, 60_050, 5500));
            assert!(!dusk(&mut p, 60_100, 5500 + 668));
        } else {
            assert!(recoveries > 1 && fallbacks > 1, "rollback must reproduce the loop");
            assert_eq!(p.trips, 0);
        }
    }
}

#[test]
fn recovery_needs_a_fresh_budget_and_the_full_rr_margin() {
    let mut p = Pressure::new(true);
    assert!(!dusk(&mut p, 0, 6930));
    assert!(dusk(&mut p, 250, 6930));
    assert!(p.update(DUSK_BUDGET, false, false, 2249, || panic!("still cooling down")));
    let free = 1536 << 20;
    for sample in [None, Some([0, 0]), Some([DUSK_BUDGET + 1, DUSK_BUDGET]), Some([DUSK_BUDGET - free + 1, DUSK_BUDGET])] {
        assert!(p.update(DUSK_BUDGET, false, false, 2250, || sample));
    }
    assert!(!p.update(DUSK_BUDGET, false, false, 2250, || Some([DUSK_BUDGET - free, DUSK_BUDGET])));
    assert!(!p.update(DUSK_BUDGET, false, false, 2251, || panic!("already recovered")));
}

#[test]
fn rapid_reentry_escalates_once_per_fallback_and_a_stable_minute_resets_it() {
    let mut p = Pressure::new(true);
    let mut now = 0;
    for (trips, delay) in [(0, 2_000), (1, 15_000), (2, 60_000), (3, 300_000), (3, 300_000)] {
        assert!(!dusk(&mut p, now, 6930));
        assert!(dusk(&mut p, now + 250, 6930));
        assert!(dusk(&mut p, now + 300, 6930));
        assert_eq!(p.trips, trips);
        let retry = now + 300 + delay;
        assert!(dusk(&mut p, retry - 1, 5500));
        assert!(!dusk(&mut p, retry, 5500));
        now = retry + 50;
    }
    let recovered = now - 50;
    assert!(!dusk(&mut p, recovered + 59_999, 5500));
    assert_eq!(p.trips, 3);
    assert!(!dusk(&mut p, recovered + 60_000, 5500));
    assert_eq!(p.trips, 0);
    assert!(!dusk(&mut p, recovered + 60_050, 6930));
    assert!(dusk(&mut p, recovered + 60_300, 6930));
    assert!(!dusk(&mut p, recovered + 62_300, 5500));
}

#[test]
fn late_fallback_does_not_escalate_and_manual_retry_still_needs_room() {
    let mut p = Pressure::new(true);
    assert!(!dusk(&mut p, 0, 6930));
    assert!(dusk(&mut p, 250, 6930));
    assert!(!dusk(&mut p, 2250, 5500));
    assert!(!dusk(&mut p, 32_001, 6930));
    assert!(dusk(&mut p, 32_251, 6930));
    assert_eq!(p.trips, 0);
    assert!(!dusk(&mut p, 34_251, 5500));
    assert!(!dusk(&mut p, 34_300, 6930));
    assert!(dusk(&mut p, 34_550, 6930));
    assert_eq!(p.trips, 1);
    p.reset_trips(35_000);
    assert_eq!(p.trips, 0);
    assert!(dusk(&mut p, 37_000, 6262));
    assert!(!dusk(&mut p, 37_050, 5500));
}

const PITCH: u32 = 256;
const SIZE: [u32; 2] = [32, 16];

/// A camera's constants: turned about the vertical axis, moved by parts of a pixel.
pub(super) fn constants(angle: f32, jitter: [f32; 2], near: f32) -> [u8; VIEW] {
    let (s, c) = angle.sin_cos();
    let mut words = [0f32; VIEW / 4];
    let turned = [[c, 0.0, s, 0.0], [0.0, 1.0, 0.0, 0.0], [-s, 0.0, c, 0.0], [0.0, 0.0, 0.0, 1.0]];
    for (r, row) in turned.iter().enumerate() {
        for (k, v) in row.iter().enumerate() {
            words[4 * r + k] = *v;
            words[32 + 4 * k + r] = *v;
        }
    }
    (words[16], words[21]) = (1.5, 2.5);
    (words[24], words[25], words[27], words[30]) = (jitter[0], jitter[1], -1.0, near);
    words[48..51].copy_from_slice(&[-10.0, -20.0, -30.0]);
    let mut bytes = [0; VIEW];
    bytes.chunks_exact_mut(4).zip(words).for_each(|(b, w)| b.copy_from_slice(&w.to_le_bytes()));
    bytes
}

#[test]
fn a_camera_is_known_by_its_constants() {
    let view = View::of(&constants(0.5, [0.01, -0.02], 0.1)).unwrap();
    assert_eq!((view.eye, view.jitter), ([10.0, 20.0, 30.0], [0.01, -0.02]));
    assert_eq!((view.projection[2], view.projection[3]), ([0.0, 0.0, 0.0, -1.0], [0.0, 0.0, 0.1, 0.0]));
    // Where it is comes out as nought.
    let m = view.of_world();
    let at: Vec<f32> = (0..3).map(|c| (0..3).map(|r| view.eye[r] * m[r][c]).sum::<f32>() + m[3][c]).collect();
    assert!(at.iter().all(|v| v.abs() < 1e-4), "{at:?}");
    // Its moves, in pixels: x the other way round.
    assert!(view.moved([-0.01 * 0.5 * 200.0, -0.02 * 0.5 * 100.0], [200, 100]) && !view.moved([1.0, 1.0], [200, 100]));
    for broken in [0, 16, 27, 32] {
        let mut bytes = constants(0.5, [0.0; 2], 0.1);
        bytes[4 * broken..4 * broken + 4].copy_from_slice(&7f32.to_le_bytes());
        assert_eq!(View::of(&bytes).is_none(), broken != 16, "word {broken}");
    }
    assert_eq!(View::of(&[0; VIEW]), None);
}

/// Textures as the engine has them; `flags`: a target, depth, written by shaders.
pub(super) fn made(all: &Textures, object: usize, [width, height]: [u32; 2], format: u32, flags: u32) -> Arc<Tex> {
    all.of(object, &[3, 0, 0, 0, width, 0, height, 1 | 1 << 16, format, 1, 0, 0, flags, 0]).unwrap()
}

fn fill(gpu: &Gpu, tex: &Tex, format: DXGI_FORMAT, bytes: usize, texel: impl Fn(u32, u32) -> u32) {
    let mut rows = vec![0u8; (PITCH * SIZE[1]) as usize];
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            let at = (y * PITCH) as usize + x as usize * bytes;
            rows[at..at + bytes].copy_from_slice(&texel(x, y).to_le_bytes()[..bytes]);
        }
    }
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, rows.len() as u64, D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&buffer, 0, &rows);
    gpu.copy_rows(&tex.resource, &buffer, format, SIZE, PITCH, true);
}

pub(super) fn half(h: u16) -> f32 {
    let (e, m) = (i32::from(h >> 10 & 31), f32::from(h & 0x3ff));
    let v = if e == 0 { m * 2f32.powi(-24) } else { (1024.0 + m) * 2f32.powi(e - 25) };
    if h >> 15 != 0 { -v } else { v }
}

/// What the engine let go is freed a few frames later, whoever was told of it: no list may be begun with it any more, however lately it was told.
/// What the engine still has is never kept back.
#[test]
fn what_the_engine_let_go_is_in_no_picture() {
    let gpu = crate::render::testgpu::warp();
    let all = Textures::new(&gpu.device).unwrap();
    let surfaces = |size| [0x100usize, 0x200, 0x300].map(|o| made(&all, o, size, 28, 5));
    let (depth, vectors) = (made(&all, 0x400, SIZE, 20, 2), made(&all, 0x500, SIZE, 34, 5));
    let wanted = Wanted { render: SIZE, jitter: [0.0; 2], depth: &depth, vectors: &vectors, hdr: true, vectors_at_output: false };
    let mut told = Told::default();
    let tell = |told: &mut Told, frame, of: &[Arc<Tex>; 3]| {
        told.surfaces.clear();
        told.surfaces.push_back(Surfaces { frame, depth: depth.id, size: SIZE, textures: of.each_ref().map(Arc::downgrade), others: [0; 3] });
    };
    let first = surfaces(SIZE);
    tell(&mut told, 100, &first);
    // Frames go by, others go, and the engine asks for the same ones again: they stay.
    for frame in 100..=100 + FRESH {
        _ = made(&all, 0x600, SIZE, 28, 5);
        all.let_go(0x600, 0);
        all.frame();
        assert!(surfaces(SIZE).iter().zip(&first).all(|(a, b)| Arc::ptr_eq(a, b)));
        assert!(look(&told, &wanted, frame).is_ok());
    }
    // One goes. (`Arc`s of it are still about, as in the frames until it is freed.)
    all.let_go(0x200, 0);
    let gone = look(&told, &wanted, 101).err().unwrap();
    assert!(gone.why.contains("surfaces are gone") && gone.since.is_none());
    assert!(first.each_ref().map(|t| Tex::in_books(&Arc::downgrade(t)).is_some()) == [true, false, true]);
    // The next draw into them tells of the new one, before that frame's picture.
    let second = surfaces(SIZE);
    assert!(!Arc::ptr_eq(&first[1], &second[1]));
    tell(&mut told, 101, &second);
    assert!(look(&told, &wanted, 101).is_ok());
    // Another size at the same objects lets the ones before go too.
    let other = surfaces([64, 64]);
    assert!(look(&told, &wanted, 101).is_err());
    assert!(other.iter().all(|t| Tex::in_books(&Arc::downgrade(t)).is_some()));
}

#[test]
fn what_was_told_becomes_the_guides_of_the_picture_it_fits() {
    let Some(gpu) = Gpu::get() else { return };
    let all = Textures::new(&gpu.device).unwrap();
    let [colour, facing, head_on] = [0x100usize, 0x200, 0x300].map(|o| made(&all, o, SIZE, 28, 5));
    let (depth, vectors) = (made(&all, 0x400, SIZE, 20, 2), made(&all, 0x500, SIZE, 34, 5));
    let half_size = SIZE.map(|s| s / 2);
    let far = made(&all, 0x600, half_size, 10, 5);
    let (light, through) = (made(&all, 0x700, SIZE, 61, 5), made(&all, 0x800, SIZE, 61, 5));
    let view = View::of(&constants(0.0, [0.0; 2], 0.1)).unwrap();
    let wanted = Wanted { render: SIZE, jitter: [0.0; 2], depth: &depth, vectors: &vectors, hdr: true, vectors_at_output: false };

    // The more is told, the later it fails.
    let mut told = Told::default();
    let why = |told: &Told, w: &Wanted, now| look(told, w, now).err().map(|m| m.why).unwrap_or_default();
    assert!(why(&told, &wanted, 100).contains("surfaces are not found"));
    let weak = |t: &Arc<Tex>| Arc::downgrade(t);
    told.surfaces.push_back(Surfaces { frame: 100, depth: depth.id, size: SIZE, textures: [weak(&colour), weak(&facing), weak(&head_on)], others: [0; 3] });
    // (Without a camera it goes on.)
    assert!(look(&told, &wanted, 100).is_ok_and(|f| f.view.is_none() && f.mirrored.is_none()));
    let other = View { jitter: [0.5, 0.5], ..view };
    for (frame, view) in [(99, view), (100, other)] {
        told.cameras.push_back(Camera { frame, depth: depth.id, size: SIZE, drawn: true, view });
    }
    crate::render::rr_hit::tests::keep(Some((&far.resource, DXGI_FORMAT_R16G16B16A16_FLOAT, half_size)), depth.id, 100);
    let late = look(&told, &wanted, 100 + FRESH + 1).err().unwrap();
    assert!(late.why.contains("no surfaces") && late.since == Some(FRESH + 1));
    assert!(why(&told, &Wanted { hdr: false, ..wanted }, 100).contains("light"));
    // (Of a frame long ago it does not count.)
    assert!(look(&told, &wanted, 105).is_ok_and(|f| f.mirrored.is_none()));
    let mut found = look(&told, &wanted, 100).unwrap();
    let nothing = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
    found.nothing = unsafe { nothing.GetGPUVirtualAddress() };
    // The camera that moved the picture so, not the last one.
    assert!(found.view == Some(view) && found.textures().count() == 3 && found.mirrored.is_some());

    // A jitter match from an older frame can guide shading but cannot drive motion.
    assert!(found.current.is_none());
    told.cameras.push_back(Camera { frame: 100, depth: depth.id, size: SIZE, drawn: false, view });
    let mut next = look(&told, &wanted, 100).unwrap();
    assert_eq!(next.current, Some(view));
    for (at, render, scale) in [(98, SIZE, [1.; 2]), (99, half_size, [1.; 2]), (99, SIZE, [0., 1.])] {
        next.previous(Some((at, render, view)), 100, SIZE, scale);
        assert!(next.previous.is_none());
    }

    // Along (1, 0, 0): the lower twelve bits are x. (Red: how smooth.) A sky in the first row; a surface of its own kind in the last.
    fill(&gpu, &colour, DXGI_FORMAT_R8G8B8A8_UNORM, 4, |_, y| match y {
        0 => 0,
        15 => 0x1300_00ff,
        _ => 0xff00_00ff,
    });
    fill(&gpu, &facing, DXGI_FORMAT_R8G8B8A8_UNORM, 4, |x, y| match (x, y) {
        (_, 0) => 0,
        (24.., _) => (0x800 << 12 | 0xfff) << 8 | 0x40,
        (16.., _) => (0x800 << 12 | 0xfff) << 8 | 0x20,
        _ => (0x800 << 12 | 0xfff) << 8 | 0xc0,
    });
    fill(&gpu, &head_on, DXGI_FORMAT_R8G8B8A8_UNORM, 4, |_, y| if y == 0 { 0 } else { 0xff40_4080 });
    // Ten metres everywhere, thirty beyond a step in depth; one that is no number.
    let distance = |x: u32, y: u32| if x >= 6 { 30.0 } else if (x, y) == (1, 4) { f32::NAN } else { -10.0 };
    let rows: Vec<u8> = (0..half_size[1])
        .flat_map(|y| {
            let mut row: Vec<u8> = (0..half_size[0]).flat_map(|x| [number(distance(x, y)), 0, 0, 0]).flat_map(u16::to_le_bytes).collect();
            row.resize(PITCH as usize, 0);
            row
        })
        .collect();
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, rows.len() as u64, D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&buffer, 0, &rows);
    gpu.copy_rows(&far.resource, &buffer, DXGI_FORMAT_R16G16B16A16_FLOAT, half_size, PITCH, true);
    fill(&gpu, &depth, DXGI_FORMAT_R32_TYPELESS, 4, |x, _| if x < 12 { 0.01f32 } else { 0.001 }.to_bits());
    fill(&gpu, &light, DXGI_FORMAT_R8_UNORM, 1, |x, _| if x < 4 { 51 } else { 0 });
    fill(&gpu, &through, DXGI_FORMAT_R8_UNORM, 1, |_, y| if y < 4 { 102 } else { 0 });
    let color = made(&all, 0x900, SIZE, 26, 5);
    let beside = Beside { color: &color, masks: [Some(&light), Some(&through)], planes: [1000.0, 0.1], inverted: true };
    let mut guides = None;
    gpu.run(|l| guides = Some(super::guides(&gpu.device, l, &found, SIZE, &beside).unwrap()));
    let read = |t: &ID3D12Resource, format: DXGI_FORMAT, bytes: u32| {
        let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, (PITCH * SIZE[1]).into(), D3D12_RESOURCE_FLAG_NONE);
        gpu.copy_rows(t, &buffer, format, SIZE, PITCH, false);
        let rows = gpu.read_buffer(&buffer, 0, (PITCH * SIZE[1]).into());
        move |x: u32, y: u32| -> Vec<f32> {
            let at = (y * PITCH + x * bytes) as usize;
            rows[at..at + bytes as usize].chunks_exact(2).map(|b| half(u16::from_le_bytes([b[0], b[1]]))).collect()
        }
    };
    let near = |a: &[f32], b: &[f32]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2e-3);
    let Guides { surfaces: [colours, mirrors, faces, hits], mask } = guides.unwrap();
    let (colours, mirrors, faces) = (read(&colours, FORMATS[0], 8), read(&mirrors, FORMATS[1], 8), read(&faces, FORMATS[2], 8));
    let hits = read(&hits, FORMATS[3], 2);
    assert!(near(&colours(5, 0), &[0.5, 0.5, 0.5, 1.0]) && near(&mirrors(5, 0), &[0.0, 0.0, 0.0, 1.0]) && near(&faces(5, 0), &[0.0; 4]) && hits(5, 0)[0] == 64.0);
    assert!(near(&colours(5, 5), &[1.0, 0.0, 0.0, 1.0]), "{:?}", colours(5, 5));
    assert!(near(&faces(5, 5), &[1.0, 0.0, 0.0, 1.0 - 192.0 / 255.0]), "{:?}", faces(5, 5));
    // Coloured as the engine has it, but grey for what has no colour of its own there.
    let (m, grey) = (mirrors(5, 5), mirrors(5, 15));
    assert!(m[0] > m[1] && m[1] == m[2] && m[1] > 0.0 && m[0] < 1.0, "{m:?}");
    assert!(grey[0] == grey[1] && grey[1] == grey[2] && (grey[0] - m[0]).abs() < 0.1, "{grey:?} {m:?}");
    // An ordinary material uses VK #4684 exactly once, with 1 - gloss for
    // linear roughness. Compare the integrated RGB at NoV = 0.5 for two finishes.
    let mut paint = look(&told, &wanted, 100).unwrap();
    paint.nothing = found.nothing;
    paint.view = None;
    let mut finishes = None;
    gpu.run(|l| finishes = Some(super::guides(&gpu.device, l, &paint, SIZE, &beside).unwrap()));
    let finishes = finishes.unwrap();
    let paint_spec = read(finishes.surfaces[1], FORMATS[1], 8);
    let paint_normal = read(finishes.surfaces[2], FORMATS[2], 8);
    assert!(near(&paint_spec(24, 5), &[0.29229, 0.08649, 0.08649, 1.0]));
    assert!(near(&paint_normal(24, 5), &[1.0, 0.0, 0.0, 1.0 - 64.0 / 255.0]));
    assert!(paint_spec(5, 5)[0] > paint_spec(24, 5)[0]);
    // What lies around it of the same surface, not what is behind the step, nor the one that is no number; nothing where it is rough.
    let all = [hits(5, 5)[0], hits(3, 9)[0], hits(11, 9)[0], hits(13, 9)[0], hits(20, 9)[0]];
    assert!(all.iter().zip([10.0, 10.0, 10.0, 30.0, 64.0]).all(|(a, b)| (a - b).abs() < 0.05), "{all:?}");
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, (PITCH * SIZE[1]).into(), D3D12_RESOURCE_FLAG_NONE);
    gpu.copy_rows(&mask.unwrap(), &buffer, DXGI_FORMAT_R8_UNORM, SIZE, PITCH, false);
    let mask = gpu.read_buffer(&buffer, 0, (PITCH * SIZE[1]).into());
    assert_eq!([(0, 0), (0, 8), (8, 0), (8, 8)].map(|(x, y)| mask[(y * PITCH + x) as usize]), [102, 51, 102, 0]);
    // Compare the actual pixels, including the clean motion and the raw normal-to-hit
    // dependency. A compute queue runs the same preparation as a direct queue.
    fill(&gpu, &vectors, DXGI_FORMAT_R16G16_FLOAT, 4, |x, _| if x == 1 { 0x3c00_7e00 } else { 0xbc00_3c00 });
    fill(&gpu, &color, DXGI_FORMAT_R11G11B10_FLOAT, 4, |x, _| if x == 2 { 0xffff_ffff } else { 0x781e_03c0 });
    let capture = |raw: bool, joint: bool| {
        let mut clean = None;
        let depth_view = (&depth.resource, DXGI_FORMAT(depth.view_format(0, false, 0).unwrap() as i32));
        let distance = raw.then(|| crate::render::raw::Distance::test_untraced(&gpu.device, depth_view, SIZE));
        let mut record = |list: &ID3D12GraphicsCommandList7| {
            let batch = Batch::new(list);
            if !joint {
                clean = Some(dlss_inputs::clean(&gpu.device, &batch, [(&color, SIZE), (&vectors, SIZE)]));
            }
            guides_in(&gpu.device, &batch, &found, SIZE, &beside, distance.clone(), joint.then_some((&vectors, &mut clean))).unwrap();
            let complaints = gpu.complaints();
            assert!(complaints.is_empty(), "raw={raw}, joint={joint}: {complaints:?}");
        };
        if joint {
            // SAFETY: the allocator and all textures stay through execution.
            unsafe {
                let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
                let allocator: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(kind).unwrap();
                let list: ID3D12GraphicsCommandList7 = gpu.device.CreateCommandList(0, kind, &allocator, None).unwrap();
                record(&list);
                list.Close().unwrap();
                gpu.execute_beside(&list);
            }
        } else {
            gpu.run(record);
        }
        let clean = clean.unwrap();
        let copies = clean.iter().zip([DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R16G16_FLOAT]).filter_map(|(t, f)| Some((t.as_ref()?, f)));
        found.guides.get().unwrap().iter().zip(FORMATS).chain(copies).map(|(tex, format)| {
            gpu.copy_rows(tex, &buffer, format, SIZE, PITCH, false);
            let bytes = gpu.read_buffer(&buffer, 0, (PITCH * SIZE[1]).into());
            let width = SIZE[0] as usize * match format {
                DXGI_FORMAT_R16G16B16A16_FLOAT => 8,
                DXGI_FORMAT_R16_FLOAT => 2,
                DXGI_FORMAT_R8_UNORM => 1,
                _ => 4,
            };
            bytes.chunks_exact(PITCH as usize).flat_map(|row| &row[..width]).copied().collect::<Vec<_>>()
        }).collect::<Vec<_>>()
    };
    for raw in [false, true] {
        let original = capture(raw, false);
        if dlss_inputs::says("LARP_DLSS_SANITIZE") {
            assert_eq!(original.len(), 7);
        }
        let prepared = capture(raw, dlss_inputs::joint_guides());
        assert_eq!(original.len(), prepared.len());
        for (index, (before, after)) in original.iter().zip(prepared).enumerate() {
            assert!(*before == after, "raw={raw}, output {index} differs");
        }
    }
    if Masks::now() == Masks::None {
        let unmasked = Beside { masks: [None, None], ..beside };
        let fresh = look(&told, &wanted, 100).unwrap();
        gpu.run(|list| assert!(super::guides(&gpu.device, list, &fresh, SIZE, &unmasked).unwrap().mask.is_none()));
        // SAFETY: a query of a texture still held by fresh.
        let desc = unsafe { fresh.guides.get().unwrap()[4].GetDesc() };
        assert_eq!([desc.Width as u32, desc.Height], if dlss_inputs::rr_gpu_opt() { [1, 1] } else { SIZE });
    }
    crate::render::rr_hit::tests::keep(None, 0, 0);
    let complaints = gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

/// What [`Kind::MirrorDepth`] has becomes how far the ray went: the depth of the surface comes off, by the camera's own projection.
#[test]
fn the_depth_of_a_mirrored_point_becomes_the_distance_from_its_surface() {
    use crate::render::rr_hit::{Kind, tests};
    let Some(gpu) = Gpu::get() else { return };
    let all = Textures::new(&gpu.device).unwrap();
    let [colour, facing, head_on] = [0x100usize, 0x200, 0x300].map(|o| made(&all, o, SIZE, 28, 5));
    let (depth, vectors, color) = (made(&all, 0x400, SIZE, 20, 2), made(&all, 0x500, SIZE, 34, 5), made(&all, 0x900, SIZE, 26, 5));
    let deep = made(&all, 0x600, SIZE, 41, 5);
    let view = View::of(&constants(0.0, [0.0; 2], 0.1)).unwrap();
    let wanted = Wanted { render: SIZE, jitter: [0.0; 2], depth: &depth, vectors: &vectors, hdr: true, vectors_at_output: false };
    let mut told = Told::default();
    let weak = |t: &Arc<Tex>| Arc::downgrade(t);
    told.surfaces.push_back(Surfaces { frame: 100, depth: depth.id, size: SIZE, textures: [weak(&colour), weak(&facing), weak(&head_on)], others: [0; 3] });
    told.cameras.push_back(Camera { frame: 100, depth: depth.id, size: SIZE, drawn: true, view });
    fill(&gpu, &colour, DXGI_FORMAT_R8G8B8A8_UNORM, 4, |_, _| 0x0040_4040);
    fill(&gpu, &head_on, DXGI_FORMAT_R8G8B8A8_UNORM, 4, |_, _| 0xff40_4040);
    fill(&gpu, &color, DXGI_FORMAT_R11G11B10_FLOAT, 4, |_, _| 0);
    // Five metres away.
    fill(&gpu, &depth, DXGI_FORMAT_R32_TYPELESS, 4, |_, _| 0.02f32.to_bits());
    // A point twelve metres deep, with and without a ray of this frame; none; one beyond all. Below: what is nearer than the surface is no mirrored thing.
    fill(&gpu, &deep, DXGI_FORMAT_R32_FLOAT, 4, |x, y| match (x, y) {
        (_, 8..) => 3.0f32,
        (0..8, _) => 12.0,
        (8..16, _) => -12.0,
        (16..24, _) => 0.0,
        _ => 70000.0,
    }.to_bits());
    let beside = Beside { color: &color, masks: [None, None], planes: [1000.0, 0.1], inverted: true };
    let nothing = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
    let show = |kind, smooth: u32, inverted| {
        fill(&gpu, &facing, DXGI_FORMAT_R8G8B8A8_UNORM, 4, |_, _| (0x800 << 12 | 0x800) << 8 | smooth);
        tests::keep_as(Some((&deep.resource, DXGI_FORMAT_R32_FLOAT, SIZE)), kind, depth.id, 100);
        let mut found = look(&told, &wanted, 100).unwrap();
        // SAFETY: a buffer that is there.
        found.nothing = unsafe { nothing.GetGPUVirtualAddress() };
        let beside = Beside { inverted, ..beside };
        gpu.run(|l| drop(super::guides(&gpu.device, l, &found, SIZE, &beside).unwrap()));
        let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, (PITCH * SIZE[1]).into(), D3D12_RESOURCE_FLAG_NONE);
        gpu.copy_rows(&found.guides.get().unwrap()[3], &buffer, FORMATS[3], SIZE, PITCH, false);
        let rows = gpu.read_buffer(&buffer, 0, (PITCH * SIZE[1]).into());
        [(3, 3), (12, 3), (20, 3), (28, 3), (12, 12)].map(|(x, y)| {
            let at = (y * PITCH + 2 * x) as usize;
            half(u16::from_le_bytes([rows[at], rows[at + 1]]))
        })
    };
    let near = |a: [f32; 5], b: [f32; 5]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
    let shown = show(Kind::MirrorDepth, 0xe0, true);
    assert!(near(shown, [7.0, 7.0, 64.0, 64.0, 64.0]), "{shown:?}");
    // The same numbers of a program that has distances.
    let shown = show(Kind::Distance, 0xe0, true);
    assert!(near(shown, [12.0, 12.0, 64.0, 64.0, 3.0]), "{shown:?}");
    // On what is rough it counts for as little as ever.
    let shown = show(Kind::MirrorDepth, 0x20, true);
    assert_eq!(shown, [64.0; 5]);
    tests::keep(None, 0, 0);
    let complaints = gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

/// Relief finer than a pixel is told as rougher, and nothing else is changed by it.
#[test]
fn relief_is_told_as_rougher_and_a_flat_wall_as_it_is() {
    let Some(gpu) = Gpu::get() else { return };
    let device = &gpu.device;
    ahead(device).unwrap();
    let all = Textures::new(device).unwrap();
    let [colour, facing, rough, head_on] = [0x100usize, 0x200, 0x250, 0x300].map(|o| made(&all, o, SIZE, 28, 5));
    let [depth, far] = [0x400, 0x600].map(|o| made(&all, o, SIZE, 41, 5));
    let color = made(&all, 0x900, SIZE, 26, 5);
    fill(&gpu, &head_on, DXGI_FORMAT_R8G8B8A8_UNORM, 4, |_, _| 0xff40_4040);
    fill(&gpu, &color, DXGI_FORMAT_R11G11B10_FLOAT, 4, |_, _| 0);
    fill(&gpu, &far, DXGI_FORMAT_R32_FLOAT, 4, |_, _| 10f32.to_bits());
    let guides = FORMATS.map(|f| texture(device, SIZE, f).unwrap());
    let nothing = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
    let nothing = unsafe { nothing.GetGPUVirtualAddress() };
    let mut view = View::of(&constants(0.0, [0.0; 2], 0.1)).unwrap();
    // (A pixel is as small as one of a real picture.)
    (view.projection[0][0], view.projection[1][1]) = (40.0, 40.0);
    let plain = DXGI_FORMAT_R8G8B8A8_UNORM;
    let run = |flags: u32, view: Option<&View>| {
        let reads = [
            Some((&colour.resource, plain)),
            Some((&facing.resource, plain)),
            Some((if flags & ROUGH_IN_NORMAL != 0 { &facing.resource } else { &rough.resource }, plain)),
            Some((&head_on.resource, plain)),
            Some((&far.resource, DXGI_FORMAT_R32_FLOAT)),
            Some((&color.resource, DXGI_FORMAT_R11G11B10_FLOAT)),
            Some((&depth.resource, DXGI_FORMAT_R32_FLOAT)).filter(|_| flags & HAS_DEPTH != 0),
            None, None, None, None, None, None, None,
        ];
        let w = words(SIZE, view, flags | HAS_DISTANCE | DEPTH_INVERTED, SIZE, [0.1, 1000.0]);
        let writes = [0, 1, 2, 3, 4].map(|i| (&guides[i], FORMATS[i]));
        gpu.run(|list| {
            turn_batch(list, &guides.each_ref().map(|g| (g, Is::Home, Is::Written)));
            held(&PASS).as_mut().unwrap().run_with(device, &Batch::new(list), &w, &reads, &writes, &[nothing; 2], SIZE.map(|n| n.div_ceil(8)));
            turn_batch(list, &guides.each_ref().map(|g| (g, Is::Written, Is::Home)));
        });
        let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, (PITCH * SIZE[1]).into(), D3D12_RESOURCE_FLAG_NONE);
        [(0, 8), (1, 8), (2, 8), (3, 2)].map(|(i, bytes)| {
            gpu.copy_rows(&guides[i], &buffer, FORMATS[i], SIZE, PITCH, false);
            let rows = gpu.read_buffer(&buffer, 0, (PITCH * SIZE[1]).into());
            rows.chunks_exact(PITCH as usize).flat_map(|row| row[..(SIZE[0] * bytes) as usize].to_vec()).collect::<Vec<u8>>()
        })
    };
    // Which way it faces by how far it is tilted to the side.
    let tilted = |by: i32| (0x800 << 12 | (0x800 + by) as u32) << 8;
    let mark = |kind: u32| kind << 24 | 0x40_4040;
    let set = |smooth: u32, normal: &dyn Fn(u32, u32) -> i32, metres: &dyn Fn(u32, u32) -> f32, kind: u32| {
        fill(&gpu, &colour, plain, 4, |x, y| if metres(x, y) == 0.0 { 0 } else { mark(kind) });
        fill(&gpu, &facing, plain, 4, |x, y| if metres(x, y) == 0.0 { 0 } else { tilted(normal(x, y)) | smooth });
        fill(&gpu, &head_on, plain, 4, |x, y| if metres(x, y) == 0.0 { 0 } else { 0xff40_4040 });
        fill(&gpu, &rough, plain, 4, |_, _| smooth);
        fill(&gpu, &depth, DXGI_FORMAT_R32_FLOAT, 4, |x, y| {
            let z = metres(x, y);
            if z == 0.0 { 0 } else { ((100.0 / z - 0.1) / 999.9).to_bits() }
        });
    };
    const HERE: u32 = HAS_DEPTH | ROUGH_IN_NORMAL;
    let stripes = |x: u32, _: u32| if x % 2 == 0 { 0x180 } else { -0x180 };
    let five = |_: u32, _: u32| 5.0f32;
    let roughness = |out: &[Vec<u8>; 4]| out[2].chunks_exact(8).map(|t| half(u16::from_le_bytes([t[6], t[7]]))).collect::<Vec<_>>();

    // A flat wall, also one that is seen aslant; two walls one behind the other that face different ways; one with the sky in holes of it.
    let flat = |_: u32, _: u32| 0;
    let aslant = |_: u32, _: u32| 0x500;
    let sides = |x: u32, _: u32| if x < 16 { 0x180 } else { -0x180 };
    let step = |x: u32, _: u32| if x < 16 { 5.0f32 } else { 10.0 };
    let holes = |x: u32, y: u32| if y == 0 || (x + y) % 5 == 0 { 0.0f32 } else { 5.0 };
    let cases: [(&dyn Fn(u32, u32) -> i32, &dyn Fn(u32, u32) -> f32); 4] = [(&flat, &five), (&aslant, &five), (&sides, &step), (&flat, &holes)];
    for (n, (normal, metres)) in cases.into_iter().enumerate() {
        set(0xe0, normal, metres, 0);
        assert!(run(HERE, Some(&view)) == run(HERE | STEADY_ROUGH, Some(&view)), "case {n}");
    }

    // Ridges as wide as a pixel.
    for smooth in [230u32, 140, 95] {
        set(smooth, &stripes, &five, 0);
        let (before, after) = (run(HERE, Some(&view)), run(HERE | STEADY_ROUGH, Some(&view)));
        let (was, is) = (roughness(&before), roughness(&after));
        assert!(is.iter().zip(&was).all(|(is, was)| is >= was && is - was < 0.1), "{smooth}: never smoother, nor much rougher");
        if smooth > 100 {
            // (At the edge of the picture a pixel has fewer beside it, and less relief to tell of.)
            let inside = |i: &usize| (1..SIZE[0] as usize - 1).contains(&(i % SIZE[0] as usize)) && (1..SIZE[1] as usize - 1).contains(&(i / SIZE[0] as usize));
            let least = (0..is.len()).filter(inside).map(|i| is[i] - was[i]).fold(f32::MAX, f32::min);
            assert!(least > 5e-4, "{smooth}: only {least} rougher than {}", was[40]);
            // (Of the smoothest the change is less than a step of sixteen bits.)
            assert!(smooth > 200 || before[1] != after[1], "what is mirrored head on goes with it");
        }
        // The way it faces, its colour, and how far mirrored light went: by the roughness it has.
        let ways = |out: &[Vec<u8>; 4]| out[2].chunks_exact(8).flat_map(|t| t[..6].to_vec()).collect::<Vec<_>>();
        assert!(ways(&before) == ways(&after) && before[0] == after[0] && before[3] == after[3]);
        // Roughness in a texture of its own.
        assert!(run(HAS_DEPTH | STEADY_ROUGH, Some(&view)) == after);
        // Without depth or a camera there is no telling what is one surface.
        assert!(run(ROUGH_IN_NORMAL | STEADY_ROUGH, Some(&view)) == run(ROUGH_IN_NORMAL, Some(&view)));
        assert!(run(HERE | STEADY_ROUGH, None) == run(HERE, None));
    }
    // Skin, hair, cloth, and the kind with a scale of its own.
    for kind in [6, 19, 21, 22] {
        set(230, &stripes, &five, kind);
        assert!(run(HERE, Some(&view)) == run(HERE | STEADY_ROUGH, Some(&view)), "kind {kind}");
    }
    let complaints = gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

#[test]
fn each_view_keeps_its_own_and_one_that_is_gone_is_let_go() {
    let mut views: Views<u32, char> = Views::new();
    let of = |v: &mut Views<u32, char>, depth| v.of(depth).and_then(|c| c.current.as_ref()).map(|(key, t)| (*key, **t));
    views.place(7, 1, true).install(1, 'a');
    assert!(views.another(7, 1).is_none(), "the same again is no other");
    assert_eq!(views.another(8, 1), Some((&1, Some(1))));
    views.place(8, 1, true).install(2, 'b');
    assert_eq!((of(&mut views, 7), of(&mut views, 8), of(&mut views, 9)), (Some((1, 'a')), Some((2, 'b')), None));
    assert!(views.another(7, 2).is_none(), "nothing yet in this frame");
    // The picture goes on, the phone is put away.
    let mut gone = Vec::new();
    for frame in 2..=2 + u64::from(VIEW_WARM) {
        assert!(views.place(7, frame, true).acquire(|_| true).is_some());
        gone.extend(views.poll(true, false, |_| true));
    }
    assert_eq!(gone, [Arc::new('b')]);
    assert!(of(&mut views, 7).is_some() && of(&mut views, 8).is_none() && views.slots.len() == 1);

    // A new depth in place of one of long ago takes its textures; of one of just now it does not.
    for (depth, frame) in [(1, 1000), (2, 1001), (3, 1002)] {
        views.place(depth, frame, true);
    }
    let mut views: Views<u32, char> = Views::new();
    for (depth, letter) in [(1, 'a'), (2, 'b'), (3, 'c')] {
        views.place(depth, 100 + u64::from(depth), true).install(depth, letter);
    }
    assert!(views.place(4, 101 + VIEW_FRESH, true).current.is_none(), "it may still be asked for");
    views.place(4, 101 + VIEW_FRESH, true).install(4, 'd');
    assert_eq!(views.place(5, 200, true).acquire(|k| *k == 2).as_deref(), Some(&'b'));
    assert!(of(&mut views, 2).is_none());

    // Switched off, all of them share one, as before.
    let mut views: Views<u32, char> = Views::new();
    views.place(7, 1, false).install(1, 'a');
    assert_eq!(views.place(8, 1, false).acquire(|_| true).as_deref(), Some(&'a'));
    assert!(views.slots.len() == 1 && of(&mut views, 7).is_none());
}

/// A number of sixteen bits (those that are ordinary, and none).
pub(super) fn number(v: f32) -> u16 {
    if v.is_nan() {
        return 0x7e00;
    }
    let bits = v.to_bits();
    (bits >> 16 & 0x8000) as u16 | (((bits >> 23 & 0xff) as i32 - 112) as u16) << 10 | (bits >> 13 & 0x3ff) as u16
}

#[test]
fn the_engine_s_filters_stay_unless_the_variable_leaves_them_out() {
    assert_eq!(["", "1", "0", " Reflections "].map(left_out), [[false; 2], [false; 2], [true; 2], [true, false]]);
    assert_eq!([near_and_far([1000.0, 0.1]), near_and_far([0.0, 1.0]), near_and_far([0.1, f32::INFINITY])], [Some([0.1, 1000.0]), None, None]);
}
