use std::sync::Arc;

use super::super::dlssg::Work;
use super::super::generate::{Copies, Inputs, Lie, tests::*, turn};
use super::super::passes::texture;
use super::super::testgpu::{Gpu, committed};
use super::*;

fn plain() -> For {
    For::of([3840, 2160], DXGI_FORMAT_R10G10B10A2_UNORM, &SAID_LARGE, false)
}

#[test]
fn a_context_is_made_for_what_the_frames_are_like() {
    assert_eq!((plain().marks, plain().render), (DEPTH_INVERTED, [1280, 720]));
    let other = super::super::generate::Said { inverted: false, vectors_jittered: true, vectors_size: [3840, 2160], ..SAID_LARGE };
    assert_eq!(For::of([3840, 2160], DXGI_FORMAT_R10G10B10A2_UNORM, &other, true).marks, VECTORS_AT_OUTPUT | VECTORS_JITTERED | BRIGHT);
}

#[test]
fn the_library_is_only_asked_for_what_fits() {
    assert_eq!(plain().unfit(), None);
    for (of, what) in [
        (For { size: [0, 2160], ..plain() }, "a size of nothing"),
        (For { render: [3841, 720], ..plain() }, "more is drawn than shown"),
        (For { format: DXGI_FORMAT_BC1_UNORM, ..plain() }, "the library has no name for the picture's format"),
    ] {
        assert_eq!(of.unfit().as_deref(), Some(what));
    }
    let (full, drawn) = ([3840, 2160], [1280, 720]);
    let fits = |render, textures| plain().does_not_fit(render, textures).is_none();
    assert!(fits(drawn, [drawn, drawn, full, full]) && fits([1000, 700], [drawn, [1920, 1080], full, full]));
    for (render, textures) in [
        ([1281, 720], [[1920, 1080], [1920, 1080], full, full]),
        (drawn, [[1279, 720], drawn, full, full]),
        (drawn, [drawn, [1280, 719], full, full]),
        (drawn, [drawn, drawn, [3839, 2160], full]),
        (drawn, [drawn, drawn, full, drawn]),
        ([0, 720], [drawn, drawn, full, full]),
    ] {
        assert!(!fits(render, textures), "{render:?} {textures:?}");
    }
}

#[test]
fn what_cannot_be_made_is_tried_as_fsr_3() {
    let offered = [(9, "4.0.0"), (7, "3.1.6"), (5, "3.1.5")].map(|(id, name)| (id, name.to_owned()));
    assert_eq!(tried(&offered), [None, Some(7), Some(5)]);
    assert_eq!(tried(&offered[..1]), [None]);
}

/// Alone in its process, with `LARP_FSR_PATH` for the folder with AMD's files: the library is the process's.
#[test]
#[ignore = "needs a card and AMD's files"]
fn the_library_makes_a_picture_half_way() {
    let gpu = Gpu::get().expect("a card");
    fsr::install(&gpu.device);
    assert!(fsr::library().is_some(), "no library in LARP_FSR_PATH");
    let (size, render) = ([1280, 720], [1280, 720]);
    let format = DXGI_FORMAT_R8G8B8A8_UNORM;
    let of = |size, format| texture(&gpu.device, size, format).unwrap();
    let copies = Arc::new(Copies::for_tests(of(render, DXGI_FORMAT_R32_FLOAT), of(render, DXGI_FORMAT_R16G16_FLOAT)));
    let mut context = Context::new(&gpu.device, For::of(size, format, &SAID_LARGE, false)).expect("a context");
    let (picture, into) = (of(size, format), [of(size, format)]);
    // A white bar that goes forty points to the right each frame; what moves says so.
    let bar = |x: u32| move |px: u32, _: u32| if (x..x + 80).contains(&px) { 0xffff_ffffu32 } else { 0xff00_0000 };
    let moved = move |x: u32| move |px: u32, _: u32| if (x..x + 80).contains(&px) { half(-40.0) } else { 0 };
    for n in 0..6u32 {
        let x = 200 + 40 * n;
        fill(&gpu, &picture, format, bar(x));
        fill(&gpu, &copies.vectors, DXGI_FORMAT_R16G16_FLOAT, moved(x));
        fill(&gpu, &copies.depth, DXGI_FORMAT_R32_FLOAT, move |px, _| if (x..x + 80).contains(&px) { 0.5f32.to_bits() } else { 0.1f32.to_bits() });
        let inputs = Inputs { copies: copies.clone(), moves: true, said: SAID_LARGE, view: None, consumed: Default::default() };
        let view = view_at(0.0);
        let work = Work { picture: &picture, into: &into, inputs: &inputs, view: &view, earlier: &view, reset: n == 0, bright: false, field: None };
        let mut done = Err(String::new());
        // SAFETY: an open list; all live until it has run.
        gpu.run(|l| done = unsafe { context.record(l, &work, 16.6) });
        done.expect("a picture");
        let row = middle_row(&gpu, &into[0], format);
        let white: Vec<usize> = (0..1280).filter(|&px| row[4 * px] > 128).collect();
        println!("{n}: the bar is at {x}; between it is at {:?}..{:?}", white.first(), white.last());
        if n > 1 {
            // Half way: twenty points before where it is now.
            let first = *white.first().expect("a bar") as i32;
            assert!((first - (x as i32 - 20)).abs() <= 4, "{first} for {}", x - 20);
        }
    }
    // (But that the helpers here run lists with nothing but a texture's turn.)
    let said: Vec<_> = gpu.complaints().into_iter().filter(|s| !s.contains("only Barrier commands")).collect();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

#[test]
#[ignore = "requires the NoExcuse-FG runtime beside the GPU test binary"]
fn mfg_live_multiplier_positions() {
    use super::super::{dlssg, mfg3};
    let gpu = Gpu::get().expect("a D3D12 card");
    let api = mfg3::api(&gpu.device).unwrap();
    let (size, render) = if std::env::var_os("MFG_PROBE_1440").is_some() {
        ([2560u32, 1440u32], [1712u32, 960u32])
    } else {
        ([1280, 720], [1280, 720])
    };
    let upload = |tex: &ID3D12Resource, fmt, dims: [u32; 2], value: &dyn Fn(u32) -> u32| {
        let pitch = (dims[0] * 4).next_multiple_of(256);
        let row: Vec<u8> = (0..pitch / 4).flat_map(|x| value(x).to_le_bytes()).collect();
        let data = row.repeat(dims[1] as usize);
        let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, data.len() as u64, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&buffer, 0, &data);
        gpu.run(|l| unsafe { turn(l, &[tex], Lie::Home, Lie::CopiedInto) });
        gpu.copy_rows(tex, &buffer, fmt, dims, pitch, true);
        gpu.run(|l| unsafe { turn(l, &[tex], Lie::CopiedInto, Lie::Home) });
    };
    let format = DXGI_FORMAT_R8G8B8A8_UNORM;
    let of = |fmt| texture(&gpu.device, size, fmt).unwrap();
    let copies = Arc::new(Copies::for_tests(texture(&gpu.device, render, DXGI_FORMAT_R32_FLOAT).unwrap(), texture(&gpu.device, render, DXGI_FORMAT_R16G16_FLOAT).unwrap()));
    let (picture, outputs) = (of(format), [(); 5].map(|_| of(format)));
    let mut feature = Err(String::new());
    gpu.run(|l| feature = dlssg::Feature::with_api(l, dlssg::For { size, format, render }, api, true));
    let feature = feature.expect("MFG provider creation");
    let view = view_at(0.0);
    let inputs = Inputs { copies: copies.clone(), moves: true, said: super::super::generate::Said { render, vectors_size: render, ..SAID_LARGE }, view: None, consumed: Default::default() };
    let frames = if size[0] == 2560 && std::env::var_os("MFG_LONG").is_some() { 48u32 } else { 10u32 };
    let mut valid = true;
    for multiplier in [3u32, 4, 5, 6, 3] {
        let mut ordered = 0;
        let mut worst = 0;
        let mut good = 0;
        let into = &outputs[..multiplier as usize - 1];
        for n in 0..frames {
            let x = 200 + 36 * n;
            let bar = x..x + 80;
            upload(&picture, format, size, &|px| if bar.contains(&px) { u32::MAX } else { 0xff00_0000 });
            let visible = |px: u32| bar.contains(&((px * 2 + 1) * size[0] / (render[0] * 2)));
            upload(&copies.vectors, DXGI_FORMAT_R16G16_FLOAT, render, &|px| if visible(px) { half(-36.0 * render[0] as f32 / size[0] as f32) } else { 0 });
            upload(&copies.depth, DXGI_FORMAT_R32_FLOAT, render, &|px| if visible(px) { 0.5f32.to_bits() } else { 0.1f32.to_bits() });
            let work = Work { picture: &picture, into, inputs: &inputs, view: &view, earlier: &view, reset: n == 0, bright: false, field: None };
            let reads = [&picture, &copies.depth, &copies.vectors];
            let writes = into.iter().collect::<Vec<_>>();
            // SAFETY: all resources live through synchronous execution and are restored to their original layout.
            gpu.run(|l| unsafe {
                turn(l, &reads, Lie::Home, Lie::Read);
                turn(l, &writes, Lie::Home, Lie::Written);
                feature.record(l, &work).unwrap();
                turn(l, &writes, Lie::Written, Lie::Home);
                turn(l, &reads, Lie::Read, Lie::Home);
            });
            let spans = writes.into_iter().map(|t| {
                let pitch = size[0] * 4;
                let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch * size[1]), D3D12_RESOURCE_FLAG_NONE);
                gpu.copy_rows(t, &buffer, format, size, pitch, false);
                let row = gpu.read_buffer(&buffer, u64::from(pitch * size[1] / 2), u64::from(pitch));
                let mut pixels = row.chunks_exact(4);
                let left = pixels.clone().position(|rgba| rgba[0] > 128).unwrap_or(0) as u32;
                let right = pixels.rposition(|rgba| rgba[0] > 128).unwrap_or(0) as u32;
                (left, right)
            }).collect::<Vec<_>>();
            let edges: Vec<u32> = spans.iter().map(|(left,right)| (left + right).saturating_sub(79) / 2).collect();
            let expected = (1..multiplier).map(|i| x - 36 + i * 36 / multiplier).collect::<Vec<_>>();
            if n > 0 {
                if edges[0] > x - 36 && edges.windows(2).all(|p| p[0] < p[1]) && *edges.last().unwrap() < x { ordered += 1; }
                worst = worst.max(edges.iter().zip(&expected).map(|(a,b)| a.abs_diff(*b)).max().unwrap());
            }
            if n >= 2 && edges.iter().zip(&expected).all(|(got, want)| got.abs_diff(*want) <= 5) { good += 1; }
            if n < 4 || n == frames - 1 { println!("{multiplier}x real {x}, spans {spans:?}, centers minus half width {edges:?}, expected {expected:?}"); }
        }
        println!("{multiplier}x: {good}/{} within 5 px, {ordered}/{} in order, worst {worst}px", frames - 2, frames - 1);
        valid &= good == frames - 2 && ordered == frames - 1;
    }
    let warnings: Vec<_> = gpu.complaints().into_iter().filter(|s| !s.contains("only Barrier commands")).collect();
    assert!(warnings.is_empty(), "{}", warnings.join(" | "));
    drop(feature);
    println!("MFG feature and parameters released.");
    assert!(valid, "generated position or order outside tolerance");
}

/// A movement along x alone, as two halves of a float each.
pub(in super::super) fn half(x: f32) -> u32 {
    let bits = x.to_bits();
    let (sign, exponent, rest) = (bits >> 16 & 0x8000, (bits >> 23 & 0xff) as i32 - 112, bits >> 13 & 0x3ff);
    sign | (exponent as u32) << 10 | rest
}

const PITCH: u32 = 1280 * 4;

/// Every texel of a texture of 1280 to 720 with four bytes each.
pub(in super::super) fn fill(gpu: &Gpu, texture: &ID3D12Resource, format: DXGI_FORMAT, texel: impl Fn(u32, u32) -> u32) {
    let bytes: Vec<u8> = (0..720).flat_map(|y| (0..1280).map(move |x| (x, y))).flat_map(|(x, y)| texel(x, y).to_le_bytes()).collect();
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&buffer, 0, &bytes);
    // SAFETY: open lists; the texture lives.
    let turned = |from, to| gpu.run(|l| unsafe { turn(l, &[texture], from, to) });
    turned(Lie::Home, Lie::CopiedInto);
    gpu.copy_rows(texture, &buffer, format, [1280, 720], PITCH, true);
    turned(Lie::CopiedInto, Lie::Home);
}

pub(in super::super) fn middle_row(gpu: &Gpu, texture: &ID3D12Resource, format: DXGI_FORMAT) -> Vec<u8> {
    let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(PITCH) * 720, D3D12_RESOURCE_FLAG_NONE);
    gpu.copy_rows(texture, &buffer, format, [1280, 720], PITCH, false);
    gpu.read_buffer(&buffer, u64::from(PITCH) * 360, u64::from(PITCH))
}
