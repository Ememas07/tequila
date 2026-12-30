// SPDX-License-Identifier: GPL-3.0-or-later
// PengVIn 0.3.3 (868b0c8, external/fog), adapted for Direct3D 12 by TrustNo1 in Darner (3392ea7e).
//! GPU readback of the fog filter's light and transmittance.
use std::sync::Arc;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::super::testgpu::{Gpu, committed};
use super::super::textures::{Tex, Textures, UNORDERED};
use super::*;

/// The passes and the menu switch are shared across tests.
pub(crate) static ONE: Mutex<()> = Mutex::new(());

/// A debug run must exercise the GPU and check its unfiltered diagnostics.
pub(in crate::render) fn available<T>(fixture: Option<T>) -> Option<T> {
    if std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1") {
        assert!(fixture.is_some(), "fog tests require a D3D12 device and DXC");
    }
    fixture
}

pub(in crate::render) fn clean(gpu: &Gpu) {
    if std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1") {
        gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer");
    }
    let complaints = gpu.complaints();
    assert!(complaints.is_empty(), "{}", complaints.join(" | "));
}

const PITCH: u32 = 1024;

fn made(all: &Textures, object: usize, [width, height]: [u32; 2], format: u32) -> Arc<Tex> {
    all.of(object, &[3, 0, 0, 0, width, 0, height, 1 | 1 << 16, format, 1, 0, 0, UNORDERED, 0]).unwrap()
}

fn fill(gpu: &Gpu, tex: &Tex, texel: impl Fn(u32, u32) -> u32) {
    let [width, height] = size(tex);
    let pitch = (width * 4).next_multiple_of(256);
    let mut rows = vec![0u8; (pitch * height) as usize];
    for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
        let at = (y * pitch + 4 * x) as usize;
        rows[at..at + 4].copy_from_slice(&texel(x, y).to_le_bytes());
    }
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, rows.len() as u64, D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&buffer, 0, &rows);
    gpu.copy_rows(&tex.resource, &buffer, DXGI_FORMAT(tex.format as i32), [width, height], pitch, true);
}

fn texels(gpu: &Gpu, tex: &Tex) -> Vec<Vec<u32>> {
    let [width, height] = size(tex);
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, (PITCH * height).into(), D3D12_RESOURCE_FLAG_NONE);
    gpu.copy_rows(&tex.resource, &buffer, DXGI_FORMAT(tex.format as i32), [width, height], PITCH, false);
    let rows = gpu.read_buffer(&buffer, 0, (PITCH * height).into());
    let word = |x: u32, y: u32| u32::from_le_bytes(rows[(y * PITCH + 4 * x) as usize..][..4].try_into().unwrap());
    (0..height).map(|y| (0..width).map(|x| word(x, y)).collect()).collect()
}

/// Decode the red channel of an R9G9B9E5 sample.
pub(in crate::render) fn red(word: u32) -> f32 {
    (word & 511) as f32 * 2f32.powi((word >> 27) as i32 - 24)
}

pub(in crate::render) fn light(v: f32) -> u32 {
    let e = v.log2().floor() as i32 + 1;
    let m = (v / 2f32.powi(e - 9)).round() as u32;
    m | m << 9 | m << 18 | ((e + 15) as u32) << 27
}

/// The actual two rounds, on the same synthetic input as the new composite.
pub(in crate::render) struct Current {
    images: [Arc<Tex>; 3],
    _all: Textures,
    _one: MutexGuard<'static, ()>,
}

impl Current {
    pub(in crate::render) fn new(gpu: &Gpu, size: [u32; 2], value: impl Fn(u32, u32) -> f32, z: impl Fn(u32, u32) -> f32) -> Self {
        let _one = held(&ONE);
        let all = Textures::new(&gpu.device).unwrap();
        let images = [(0x100, 42), (0x200, 24), (0x300, 41)].map(|(o, f)| made(&all, o, size, f));
        fill(gpu, &images[0], |x, y| light(value(x, y)));
        fill(gpu, &images[1], |_, _| 0xe0080200);
        fill(gpu, &images[2], |x, y| z(x, y).to_bits());
        Self { images, _all: all, _one }
    }

    pub(in crate::render) fn run(&self, gpu: &Gpu, list: &ID3D12GraphicsCommandList7) {
        let [lit, clear, depth] = &self.images;
        fog::record(&gpu.device, list, lit, clear, depth, |_| true).unwrap();
    }

    pub(in crate::render) fn light(&self, gpu: &Gpu) -> Vec<Vec<u32>> {
        assert!(size(&self.images[0])[0] * 4 <= PITCH);
        texels(gpu, &self.images[0])
    }
}

#[test]
fn a_pattern_of_four_points_in_fog_is_evened_out_and_edges_stay() {
    let _one = held(&ONE);
    let Some(gpu) = available(Gpu::get()) else { return };
    let all = Textures::new(&gpu.device).unwrap();
    const SIZE: [u32; 2] = [60, 34];
    let [lit, clear, depth] = [(0x100, 42), (0x200, 24), (0x300, 41)].map(|(o, f)| made(&all, o, SIZE, f));
    assert!(fog::fits(&lit, &clear, &depth).is_ok());
    assert!(fog::fits(&lit, &clear, &lit).is_err());
    assert!(fog::fits(&lit, &depth, &clear).is_err_and(|why| why.contains("formats")));
    assert!(fog::fits(&lit, &clear, &made(&all, 0x400, [30, 17], 41)).is_err_and(|why| why.contains("[30, 17]")));
    assert_eq!([0x982f_3ccc_d5c0_4294, 0xdb96_7f7b_25eb_a39a, 0xe1a4_af1d_3785_a7ab, 0xd997_8c76_c746_d809].map(fog::after), [Some(1), Some(0), Some(0), None]);

    // Every fourth row and column is four times as bright. A dark foreground object starts at x = 32.
    let new = |x: u32, y: u32| x % 4 == 1 || y % 4 == 2;
    let near = |x: u32| x >= 32;
    fill(&gpu, &lit, |x, y| if near(x) { light(0.001) } else { light(if new(x, y) { 4.0 } else { 1.0 }) });
    // The top two bits store the engine's confidence.
    fill(&gpu, &clear, |x, y| if near(x) { 0 } else { [800, 400][usize::from(new(x, y))] } | (x % 4) << 30);
    fill(&gpu, &depth, |x, _| if near(x) { 2f32 } else { 50.0 }.to_bits());
    gpu.run(|list| fog::record(&gpu.device, list, &lit, &clear, &depth, |_| true).unwrap());
    let (after, through) = (texels(&gpu, &lit), texels(&gpu, &clear));
    // The mean of four by four points, of which seven are new.
    let mean = (9.0 + 7.0 * 4.0) / 16.0;
    // (At the picture's border the first round repeats the last point, and the second carries that two further in.)
    for (x, y) in (4..SIZE[1] - 4).flat_map(|y| (4..30).map(move |x| (x, y))) {
        let (v, c) = (red(after[y as usize][x as usize]), through[y as usize][x as usize]);
        assert!((v - mean).abs() < 0.02, "{x} {y}: {v}, not {mean}");
        assert!(((c & 1023) as f32 - (9.0 * 800.0 + 7.0 * 400.0) / 16.0).abs() < 2.0, "{x} {y}: {}", c & 1023);
        assert_eq!(c >> 30, x % 4, "{x} {y}");
    }
    // Nothing of it comes over the edge, on either side.
    for row in &after {
        assert!(red(row[31]) > 0.9 && (32..SIZE[0] as usize).all(|x| red(row[x]) < 0.0011), "{} beside {}", red(row[31]), red(row[32]));
    }
    // What is even stays as it is, to the bit.
    fill(&gpu, &lit, |_, _| light(0.75));
    fill(&gpu, &depth, |_, _| 0f32.to_bits());
    gpu.run(|list| fog::record(&gpu.device, list, &lit, &clear, &depth, |_| true).unwrap());
    assert!(texels(&gpu, &lit).iter().flatten().all(|w| *w == light(0.75)));
    clean(&gpu);
}

/// Bands four points wide come again every eight: one round leaves them 0.375 from their mean, the second 0.219.
#[test]
fn a_second_round_smooths_the_blocks_the_first_leaves() {
    let _one = held(&ONE);
    let Some(gpu) = available(Gpu::get()) else { return };
    let all = Textures::new(&gpu.device).unwrap();
    const SIZE: [u32; 2] = [64, 16];
    let [lit, clear, depth] = [(0x500, 42), (0x600, 24), (0x700, 41)].map(|(o, f)| made(&all, o, SIZE, f));
    fill(&gpu, &lit, |x, _| light(if (x / 4) % 2 == 0 { 1.0 } else { 2.0 }));
    fill(&gpu, &clear, |_, _| 1023);
    fill(&gpu, &depth, |_, _| 50f32.to_bits());
    gpu.run(|list| fog::record(&gpu.device, list, &lit, &clear, &depth, |_| true).unwrap());
    let after = texels(&gpu, &lit);
    let most = after.iter().flat_map(|row| &row[4..60]).map(|w| (red(*w) - 1.5).abs()).fold(0.0, f32::max);
    assert!((0.2..0.24).contains(&most), "{most} from the mean");
    clean(&gpu);
}

/// 8% apart: inside the old tenth, outside the new fiftieth.
#[test]
fn a_beam_close_behind_a_person_stays_behind_them() {
    let _one = held(&ONE);
    let Some(gpu) = available(Gpu::get()) else { return };
    let all = Textures::new(&gpu.device).unwrap();
    const SIZE: [u32; 2] = [64, 16];
    let [lit, clear, depth] = [(0x800, 42), (0x900, 24), (0xa00, 41)].map(|(o, f)| made(&all, o, SIZE, f));
    let behind = |x: u32| x < 32;
    fill(&gpu, &lit, |x, _| light(if behind(x) { 4.0 } else { 0.01 }));
    fill(&gpu, &clear, |_, _| 1023);
    fill(&gpu, &depth, |x, _| if behind(x) { 5.4f32 } else { 5.0 }.to_bits());
    gpu.run(|list| fog::record(&gpu.device, list, &lit, &clear, &depth, |_| true).unwrap());
    for row in texels(&gpu, &lit) {
        assert!((0..32).all(|x| red(row[x]) > 3.99) && (32..64).all(|x| red(row[x]) < 0.0101), "{} beside {}", red(row[31]), red(row[32]));
    }
    clean(&gpu);
}

// ---- Double glass --------------------------------------------------------------------------------------------------------------------------

#[test]
fn looks_are_only_read_or_reused_once_their_lists_are_through() {
    let _one = held(&ONE);
    let Some(gpu) = available(Gpu::get()) else { return };
    panes::forget();
    let all = Textures::new(&gpu.device).unwrap();
    let size = [24, 16];
    let layer = made(&all, 0x9000, size, 17);
    let [a, b] = [0.4f32, 0.409].map(|by| direction([by.sin(), 0.3, -by.cos()]));
    let mut rows = vec![0u8; (PITCH * size[1]) as usize];
    for y in 0..size[1] {
        for x in 0..size[0] {
            let i = (PITCH * y + 8 * x) as usize;
            rows[i..i + 4].copy_from_slice(&if (x + y) % 2 == 0 { a } else { b }.to_le_bytes());
            rows[i + 4..i + 8].copy_from_slice(&0.01f32.to_le_bytes());
        }
    }
    let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, rows.len() as u64, D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&from, 0, &rows);
    gpu.copy_rows(&layer.resource, &from, DXGI_FORMAT(layer.format as i32), size, PITCH, true);
    let done = |there| gpu.run(|list| panes::record(&gpu.device, list, &layer, there, |_| false).unwrap());
    // The device finishes each look, but hold back the completion notification.
    for _ in 0..panes::FLIGHTS {
        assert_eq!(panes::completed(|_| false), Some(false));
        done(false);
    }
    assert_eq!(panes::completed(|_| false), None, "no room for a look, and nothing else to do");
    assert_eq!(panes::completed(|_| true), Some(true));
    let first = panes::seen().0;
    assert!(first >= panes::FLIGHTS as u32);
    gpu.run(|list| panes::record(&gpu.device, list, &layer, false, |_| true).unwrap());
    assert_eq!(panes::completed(|_| true), Some(true));
    let second = panes::seen().0;
    assert!((1..=6).contains(&(second - first)), "only the new points count");
    // Now there is glass, and again no look comes back: only as many as fit are recorded, but the panes get one direction each time.
    let texel = |bytes: &[u8], x: u32, y: u32| u32::from_le_bytes(bytes[(PITCH * y + 8 * x) as usize..][..4].try_into().unwrap());
    let to = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, rows.len() as u64, D3D12_RESOURCE_FLAG_NONE);
    let format = DXGI_FORMAT(layer.format as i32);
    for i in 0..3 * panes::FLIGHTS as u64 {
        gpu.copy_rows(&layer.resource, &from, format, size, PITCH, true);
        assert_eq!(panes::completed(|_| false), Some(true), "picture {i}");
        done(true);
        assert_eq!(panes::evened(), i + 1);
        gpu.copy_rows(&layer.resource, &to, format, size, PITCH, false);
        let now = gpu.read_buffer(&to, 0, rows.len() as u64);
        assert_ne!(texel(&rows, 8, 8), texel(&rows, 9, 8));
        assert_eq!(texel(&now, 8, 8), texel(&now, 9, 8), "picture {i}: the panes keep two directions");
    }
    assert_eq!(panes::flying(), panes::FLIGHTS);
    assert!((1..=6 * panes::FLIGHTS as u32).contains(&(panes::seen().0 - second)), "only looks that were recorded count");
    // Another recorder took the last spot after this one asked, and there is none: nothing is recorded.
    panes::forget();
    (0..panes::FLIGHTS + 1).for_each(|_| done(false));
    assert_eq!((panes::flying(), panes::evened()), (panes::FLIGHTS, 0));
    panes::forget();
    clean(&gpu);
}

/// The engine's word for a direction, in two numbers of 12 bits.
pub(in crate::render) fn direction(d: [f32; 3]) -> u32 {
    let sum = d.iter().map(|v| v.abs()).sum::<f32>();
    let [x, y] = [d[0], d[1]].map(|v| ((v / sum + 1.0) * 0.5 * 4095.0).round() as u32);
    x | y << 12
}

/// No double glass was ever seen, on any device.
pub(in crate::render) fn no_double_glass_yet() {
    panes::forget();
}

/// What a piece of glass is after two frames (the first only finds what there is), and how many points the looks at it found.
fn after_two_frames(gpu: &Gpu, all: &Textures, size: [u32; 2], of: &dyn Fn(u32, u32) -> (u32, f32)) -> (Vec<(u32, f32)>, u32) {
    let layer = made(all, 0x1000 + size[0] as usize, size, 17);
    assert!(panes::fits(&layer).is_ok() && panes::fits(&made(all, 0x2000 + size[0] as usize, size, 41)).is_err());
    let format = DXGI_FORMAT(layer.format as i32);
    let rows: Vec<u8> = (0..size[1])
        .flat_map(|y| {
            let mut row: Vec<u8> = (0..size[0]).map(|x| of(x, y)).flat_map(|(way, depth)| [way.to_le_bytes(), depth.to_le_bytes()].concat()).collect();
            row.resize(PITCH as usize, 0);
            row
        })
        .collect();
    let [from, back] = [(); 2].map(|()| committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, rows.len() as u64, D3D12_RESOURCE_FLAG_NONE));
    gpu.write_buffer(&from, 0, &rows);
    let before = panes::seen().0;
    for _ in 0..2 {
        gpu.copy_rows(&layer.resource, &from, format, size, PITCH, true);
        let there = panes::there().expect("its programs");
        gpu.run(|list| panes::record(&gpu.device, list, &layer, there, |_| true).unwrap());
    }
    gpu.copy_rows(&layer.resource, &back, format, size, PITCH, false);
    let bytes = gpu.read_buffer(&back, 0, rows.len() as u64);
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let texel = |x: u32, y: u32| (y * PITCH + 8 * x) as usize;
    let is = (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| texel(x, y))).map(|at| (word(at), f32::from_bits(word(at + 4)))).collect();
    (is, panes::seen().0.wrapping_sub(before))
}

#[test]
fn two_panes_of_double_glass_get_one_direction_and_other_glass_keeps_its_own() {
    let _one = held(&ONE);
    let Some(gpu) = available(Gpu::get()) else { return };
    let all = Textures::new(&gpu.device).unwrap();
    const SIZE: [u32; 2] = [60, 34];
    // Half a degree apart, with a mark above the direction.
    let turned = |by: f32| direction([by.sin(), 0.3, -by.cos()]) | 0x4000_0000;
    let [front, behind] = [turned(0.4), turned(0.409)];
    let chess = |x: u32, y: u32| (x + y) % 2 == 0;
    let quarter = |x: u32, y: u32| x % 2 == 0 && y % 2 == 1;
    let inside = |x: u32, y: u32| (4..56).contains(&x) && (4..30).contains(&y);
    // First probe offset (4, 4), second (7, 7). At x = 55 the quarter pattern lacks the opposite neighbour.
    let ways: [(&dyn Fn(u32, u32) -> bool, u32); 3] = [(&chess, 27 + 21), (&quarter, 21 + 18), (&|x, y| !quarter(x, y), 21 + 18)];
    for (n, (is_front, points)) in ways.into_iter().enumerate() {
        let of = |x: u32, y: u32| match (inside(x, y), is_front(x, y)) {
            (false, _) => (0, 0.0),
            (_, true) => (front, 0.01098),
            _ => (behind | 0x0300_0000, 0.01097),
        };
        for size in [SIZE, [40, 24]] {
            panes::forget();
            if size != SIZE {
                // (A larger view had some first: its texture serves the smaller one too.)
                after_two_frames(&gpu, &all, SIZE, &of);
            }
            let (after, found) = after_two_frames(&gpu, &all, size, &of);
            assert!(size != SIZE || found == points, "way {n}: {found} points in two looks");
            assert!(found > 0, "way {n}");
            assert_eq!(panes::seen().1, Some(SIZE), "one texture for both views");
            let mut seen = std::collections::BTreeSet::new();
            for (i, &(way, depth)) in after.iter().enumerate() {
                let (x, y) = (i as u32 % size[0], i as u32 / size[0]);
                let was = of(x, y);
                assert_eq!((way >> 24, depth), (was.0 >> 24, was.1), "marks and depth stay: way {n}, {x} {y}");
                // (At the edge a point may have nothing to both sides.)
                if (5..size[0].min(56) - 1).contains(&x) && (5..size[1].min(30) - 1).contains(&y) {
                    seen.insert(way & 0xff_ffff);
                }
            }
            assert!(seen.len() == 1 && [front, behind].iter().any(|w| seen.contains(&(w & 0xff_ffff))), "way {n}: {seen:x?}");
        }
    }
    let others: [(&str, &dyn Fn(u32, u32) -> (u32, f32)); 5] = [
        ("no glass", &|_, _| (0, 0.0)),
        ("one pane", &|_, _| (front, 0.01)),
        ("a bent pane", &|x, y| (0x40_0000 + ((0x700 + 4 * y) << 12) + 0x600 + 6 * x, 0.01)),
        ("panes far behind each other", &|x, y| if chess(x, y) { (front, 0.01) } else { (behind, 0.008) }),
        ("panes that face different ways", &|x, y| if chess(x, y) { (front, 0.01) } else { (turned(0.9), 0.01) }),
    ];
    for (what, of) in others {
        panes::forget();
        let (after, found) = after_two_frames(&gpu, &all, SIZE, of);
        assert!(found == 0 && after.iter().enumerate().all(|(i, &is)| is == of(i as u32 % SIZE[0], i as u32 / SIZE[0])), "{what}");
        assert_eq!(panes::seen().1, None, "nothing is made for {what}");
    }
    panes::forget();
    clean(&gpu);
}

#[test]
fn narrow_double_glass_is_found_between_the_first_looks_points() {
    let _one = held(&ONE);
    let Some(gpu) = available(Gpu::get()) else { return };
    let all = Textures::new(&gpu.device).unwrap();
    let [a, b] = [0.4f32, 0.409].map(|by| direction([by.sin(), 0.3, -by.cos()]) | 0x4000_0000);
    for vertical in [true, false] {
        for start in 6..14u32 {
            panes::forget();
            let glass = |x: u32, y: u32| {
                if (start..start + 5).contains(&if vertical { x } else { y }) {
                    (if (x + y) % 2 == 0 { a } else { b }, 0.01)
                } else {
                    (0, 0.0)
                }
            };
            for _ in 0..4 {
                after_two_frames(&gpu, &all, [24, 24], &glass);
            }
            assert!(panes::seen().0 > 0, "vertical {vertical}, start {start}");
            let (after, _) = after_two_frames(&gpu, &all, [24, 24], &glass);
            let at = |x: u32, y: u32| (if vertical { y * 24 + x } else { x * 24 + y }) as usize;
            for y in 1..23 {
                assert_eq!(after[at(start - 1, y)], (0, 0.0));
                for x in start + 1..start + 4 {
                    assert_eq!(after[at(x, y)], after[at(start + 1, 1)]);
                }
            }
        }
    }
    panes::forget();
    clean(&gpu);
}

#[test]
fn diagonal_double_glass_is_found_on_both_slopes_at_any_offset() {
    let _one = held(&ONE);
    let Some(gpu) = available(Gpu::get()) else { return };
    let all = Textures::new(&gpu.device).unwrap();
    let [a, b] = [0.4f32, 0.409].map(|by| direction([by.sin(), 0.3, -by.cos()]) | 0x4000_0000);
    let mut missed = Vec::new();
    for slope in [-1, 1] {
        for offset in -4..4 {
            panes::forget();
            // Only the centre of a three-pixel stripe has two opposite neighbours.
            let centre = |y: u32| 12 + slope * (y as i32 - 12) + offset;
            let glass = |x: u32, y: u32| match (x as i32 - centre(y)).abs() {
                0 => (a, 0.01),
                1 => (b, 0.01),
                _ => (0, 0.0),
            };
            for _ in 0..8 {
                after_two_frames(&gpu, &all, [24, 24], &glass);
            }
            if panes::seen().0 == 0 {
                missed.push((slope, offset));
                continue;
            }
            let (after, _) = after_two_frames(&gpu, &all, [24, 24], &glass);
            let middle = (12 * 24 + centre(12)) as usize;
            assert_eq!(after[middle - 2], (0, 0.0));
            assert_eq!(after[middle], after[middle + 1]);
            assert_ne!(after[middle].0, 0);
        }
    }
    panes::forget();
    clean(&gpu);
    assert!(missed.is_empty(), "missed slopes and offsets {missed:?}");
}
