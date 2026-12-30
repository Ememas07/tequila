//! Which cells of the water's volumes a group of pixels writes (`cells_of` in `shaders/replace/water_transmission.hlsli`), and what is taken for a
//! number there: the functions as they stand in the program, on Windows' software card.
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_1;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::s;

use super::passes::{Is, Pass, texture, turn};
use super::testgpu::{Gpu, committed};

const OURS: &str = include_str!("../../../../../shaders/replace/water_transmission.hlsli");
const NATIVE: &str = include_str!("../../../../../shaders/native/6f225b641c5b0708.compute.hlsl");

/// Pixels of the half size picture and cells, across or down.
const SIZES: [[u32; 2]; 12] = [[960, 160], [540, 90], [1280, 214], [720, 120], [1920, 320], [1707, 285], [853, 143], [1280, 160], [1080, 180], [480, 80], [640, 107], [1280, 40]];
/// One pixel's own cell, where a group has none: the last size, whose cells are wider than a group.
const WIDE: usize = 11;
const NUMBERS: [(u32, bool); 9] = [(0, true), (0x8000_0000, true), (1, true), (0x3F80_0000, true), (0xFF7F_FFFF, true), (0x7F80_0000, false), (0xFF80_0000, false), (0x7FC0_0000, false), (0xFF80_0001, false)];
const SIZE: [u32; 2] = [1920, 16];

/// A function of the program, from its first word on.
fn function(text: &str, first: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let at = text.find(first).unwrap();
    let of = &text[at..];
    let end = if of.lines().next().unwrap().ends_with('}') { of.find('\n').unwrap() } else { of.find("\n}\n").unwrap() + 2 };
    of[..end].to_owned()
}

fn program() -> Vec<u8> {
    let [cells, number] = ["uint2 cells_of(", "bool3 is_number("].map(|f| {
        let ours = function(OURS, f);
        assert_eq!(ours, function(NATIVE, f), "both programs have the same");
        ours
    });
    let sizes = SIZES.map(|[p, c]| format!("uint2({p}, {c})")).join(", ");
    let numbers = NUMBERS.map(|(n, _)| format!("{n}u")).join(", ");
    let text = format!(
        "RWTexture2D<uint2> made : register(u0);
        static const uint2 SIZES[{}] = {{ {sizes} }};
        static const uint NUMBERS[{}] = {{ {numbers} }};
        cbuffer Asked : register(b0) {{ uint nought; }};
        {number}
        {cells}
        [numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID) {{
            if (id.y < {}) {{
                uint2 size = SIZES[id.y];
                float one = 1.0f / float(size.x);
                made[id.xy] = cells_of(id.x, one, float(size.y), uint(float(size.y) * ((float(id.x) + 0.5f) * one)));
            }} else if (id.x < {}) {{
                bool3 is = is_number(asfloat(uint3(NUMBERS[id.x] | nought, nought, NUMBERS[id.x] | nought)));
                made[id.xy] = uint2(is.x && is.z, is.y);
            }}
        }}",
        SIZES.len(),
        NUMBERS.len(),
        SIZES.len(),
        NUMBERS.len()
    );
    let (mut code, mut said) = (None, None);
    // SAFETY: the text lives through the call, and what it makes is ours.
    unsafe {
        let went = D3DCompile(text.as_ptr().cast(), text.len(), s!("cells"), None, None, s!("main"), s!("cs_5_1"), 0, 0, &mut code, Some(&mut said));
        let bytes = |b: &windows::Win32::Graphics::Direct3D::ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()).to_vec();
        assert!(went.is_ok(), "{}", said.as_ref().map(|b| String::from_utf8_lossy(&bytes(b)).into_owned()).unwrap_or_default());
        bytes(&code.unwrap())
    }
}

fn warp() -> Option<Gpu> {
    // SAFETY: plain creations.
    unsafe {
        let adapter: IDXGIAdapter1 = CreateDXGIFactory1::<IDXGIFactory4>().ok()?.EnumWarpAdapter().ok()?;
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_1, &mut device).ok()?;
        let device = device?;
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).ok()?;
        Some(Gpu { device, queue })
    }
}

#[test]
fn every_cell_of_the_waters_volume_has_one_group_that_writes_it() {
    const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32G32_UINT;
    let code = program();
    let Some(gpu) = warp() else { eprintln!("skipped: no software card"); return };
    let pitch = SIZE[0] * 8;
    let to = texture(&gpu.device, SIZE, FORMAT).unwrap();
    let mut pass = Pass::new(&gpu.device, &code, 1, 1, 1).unwrap();
    gpu.run(|l| {
        turn(l, &to, Is::Home, Is::Written);
        pass.run(&gpu.device, l, &[0], &[None], &[(&to, FORMAT)], SIZE.map(|s| s.div_ceil(8)));
        turn(l, &to, Is::Written, Is::Home);
    });
    let bytes = u64::from(pitch * SIZE[1]);
    let back = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE);
    gpu.copy_rows(&to, &back, FORMAT, SIZE, pitch, false);
    let got = gpu.read_buffer(&back, 0, bytes);
    let at = |x: u32, y: usize| {
        let i = y * pitch as usize + 8 * x as usize;
        [0, 4].map(|n| u32::from_le_bytes(*got[i + n..].first_chunk().unwrap()))
    };
    for (y, [pixels, cells]) in SIZES.into_iter().enumerate().filter(|(y, _)| *y != WIDE) {
        let mut written = vec![0u32; cells as usize + 2];
        for group in 0..pixels.div_ceil(8) {
            let [from, last] = at(8 * group, y);
            assert!(from <= last && last - from < 2, "{pixels} pixels, {cells} cells, group {group}: {from} to {last}");
            (from..=last).for_each(|cell| written[cell as usize] += 1);
            // Whichever pixel of the group is chosen.
            assert!(pixels / cells >= 8 || (1..8).all(|n| 8 * group + n >= pixels || at(8 * group + n, y) == [from, last]));
        }
        assert!(written[..cells as usize].iter().all(|n| *n == 1), "{pixels} pixels, {cells} cells: {written:?}");
    }
    // Cells wider than a group: one with no cell's middle writes the pixel's own, and no cell is left out.
    let [pixels, cells] = SIZES[WIDE];
    let all: std::collections::BTreeSet<u32> = (0..pixels).map(|x| { let [from, last] = at(x, WIDE); assert_eq!([from, last], [x * cells / pixels; 2]); from }).collect();
    assert_eq!(all.len(), cells as usize);
    for (x, (bits, is)) in (0..).zip(NUMBERS) {
        assert_eq!(at(x, SIZES.len()), [u32::from(is), 1], "{bits:#x}");
    }
    assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
}
