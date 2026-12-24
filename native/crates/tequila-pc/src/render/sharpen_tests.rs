//! AMD's two programs on the card: a step gets steeper, a plain picture stays as it is.
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::testgpu::{Gpu, committed};
use super::*;

const SIZE: [u32; 2] = [32, 16];
const PITCH: u32 = 256;

#[test]
fn a_step_gets_steeper_and_a_plain_picture_stays() {
    let Some(gpu) = Gpu::get() else { return };
    // (0.25, 0.5 and 1 as halves; a step in the middle of the upper rows, all the same in the lower ones.)
    let (low, high, one) = (0x3400u16, 0x3800u16, 0x3C00u16);
    let bytes: Vec<u8> = (0..SIZE[1])
        .flat_map(|y| {
            let row = (0..PITCH / 8).flat_map(move |x| {
                let v = if y < 8 && x >= 16 { high } else { low };
                [v, v, v, one]
            });
            row.flat_map(u16::to_le_bytes)
        })
        .collect();
    let upload = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&upload, 0, &bytes);
    let [from, to] = [(); 2].map(|_| texture(&gpu.device, SIZE, DXGI_FORMAT_R16G16B16A16_FLOAT).unwrap());
    gpu.copy_rows(&from, &upload, DXGI_FORMAT_R16G16B16A16_FLOAT, SIZE, PITCH, true);
    let mut all = Vec::new();
    for n in [0, 1, 2, 3, TILE] {
        let mut pass = Pass::new(&gpu.device, PROGRAMS[n], 4, 1, 1).unwrap();
        gpu.run(|l| {
            turn(l, &from, Is::Home, Is::Read);
            turn(l, &to, Is::Home, Is::Written);
            let constants = constants(if n == 2 || n == 3 { Kind::Cas } else { Kind::Rcas }, 1.0, SIZE, n % 2 == 1);
            pass.run(&gpu.device, l, &constants, &[Some((&from, DXGI_FORMAT_R16G16B16A16_FLOAT))], &[(&to, DXGI_FORMAT_R16G16B16A16_FLOAT)], SIZE.map(|s| s.div_ceil(8)));
            turn(l, &from, Is::Read, Is::Home);
            turn(l, &to, Is::Written, Is::Home);
        });
        let back = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
        gpu.copy_rows(&to, &back, DXGI_FORMAT_R16G16B16A16_FLOAT, SIZE, PITCH, false);
        let got = gpu.read_buffer(&back, 0, bytes.len() as u64);
        let at = |x: u32, y: u32| {
            let i = (y * PITCH + 8 * x) as usize;
            u16::from_le_bytes([got[i], got[i + 1]])
        };
        // (Halves above nought are in the order of their bits; the last of them may differ by the way through [0, 1].)
        assert!(at(15, 4) + 8 < low && at(16, 4) > high + 8, "program {n}: {:#x} {:#x}", at(15, 4), at(16, 4));
        assert!(at(4, 12).abs_diff(low) <= 2 && at(24, 4).abs_diff(high) <= 2, "program {n}: {:#x} {:#x}", at(4, 12), at(24, 4));
        // (Only the picture itself: what lies past its 32 pixels in a row is nobody's.)
        all.push((0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y))).map(|(x, y)| at(x, y)).collect::<Vec<_>>());
    }
    // RCAS for light makes the same picture whether each pixel reads its neighbours or the group reads them once.
    assert_eq!(all[1], all[4]);
    assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
}

/// The classic version's program, as it makes it when it starts: its own text through Windows' compiler (`crates/larp-gpu/src/sharpen.rs`, `source`).
fn classics(hdr: bool, cas: bool, tile: bool) -> Vec<u8> {
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::core::s;
    let file = include_str!("../../../../../crates/larp-gpu/src/sharpen.rs").replace("\r\n", "\n");
    let body = file.split_once("const SHADER_BODY: &str = r#\"").unwrap().1.split_once("\"#;").unwrap().0;
    let text = format!("#define SHARPEN_HDR {}\n#define SHARPEN_CAS {}\n#define SHARPEN_RCAS_TILE {}\n{body}", u8::from(hdr), u8::from(cas), u8::from(tile));
    let mut code = None;
    // SAFETY: the text lives through the call, and what it makes is ours.
    unsafe {
        D3DCompile(text.as_ptr().cast(), text.len(), s!("larp"), None, None, s!("main"), s!("cs_5_1"), 0, 0, &mut code, None).unwrap();
        let code = code.unwrap();
        std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()).to_vec()
    }
}

/// Our RCAS and CAS and the classic version's make the same picture of the same one: noise, slopes and hard edges, dark and bright.
#[test]
fn the_picture_is_the_classic_versions() {
    let Some(gpu) = Gpu::get() else { return };
    let (size, pitch) = ([256u32, 128], 256 * 8);
    let format = DXGI_FORMAT_R16G16B16A16_FLOAT;
    for (n, kind, hdr) in [(0, Kind::Rcas, false), (1, Kind::Rcas, true), (TILE, Kind::Rcas, true), (2, Kind::Cas, false), (3, Kind::Cas, true)] {
        let mut state = 0x9E37_79B9u32;
        let mut bytes = Vec::new();
        for y in 0..size[1] {
            for x in 0..size[0] {
                for channel in 0..4u32 {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    // Halves above nought by their bits: up to 1, and for light up to 8.
                    let (most, noise) = (if hdr { 0x4800 } else { 0x3C00 }, state >> 16);
                    let half = match (channel, y / 32) {
                        (3, _) => 0x3C00,
                        (_, 0) => noise % most,
                        (_, 1) => most * x / size[0],
                        (_, 2) => if (x / 5 + y / 3 + channel) % 2 == 0 { most } else { 0x2000 },
                        _ => most * (x + y) / 512 + noise % 64,
                    };
                    bytes.extend_from_slice(&(half as u16).to_le_bytes());
                }
            }
        }
        let upload = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&upload, 0, &bytes);
        let [from, to] = [(); 2].map(|_| texture(&gpu.device, size, format).unwrap());
        gpu.copy_rows(&from, &upload, format, size, pitch, true);
        for strength in [0.2, 0.5, 1.0] {
            let made = [PROGRAMS[n].to_vec(), classics(hdr, kind == Kind::Cas, n == TILE)].map(|program| {
                let mut pass = Pass::new(&gpu.device, &program, 4, 1, 1).unwrap();
                gpu.run(|l| {
                    turn(l, &from, Is::Home, Is::Read);
                    turn(l, &to, Is::Home, Is::Written);
                    pass.run(&gpu.device, l, &constants(kind, strength, size, hdr), &[Some((&from, format))], &[(&to, format)], size.map(|s| s.div_ceil(8)));
                    turn(l, &from, Is::Read, Is::Home);
                    turn(l, &to, Is::Written, Is::Home);
                });
                let back = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
                gpu.copy_rows(&to, &back, format, size, pitch, false);
                gpu.read_buffer(&back, 0, bytes.len() as u64).chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>()
            });
            let apart = made[0].iter().zip(&made[1]).map(|(a, b)| a.abs_diff(*b));
            let (most, many) = (apart.clone().max().unwrap(), apart.filter(|&d| d != 0).count());
            let changed = made[0].iter().zip(bytes.chunks_exact(2)).filter(|(a, b)| a.to_le_bytes() != **b).count();
            println!("{kind:?} program {n} hdr={hdr} strength={strength}: {many} of {} numbers differ, by {most} steps of a half at the most; {changed} were changed by it", made[0].len());
            assert!(changed > made[0].len() / 4, "it does something");
            assert_eq!(many, 0, "{kind:?} hdr={hdr} strength={strength}: up to {most} steps");
        }
    }
}

#[test]
fn a_strength_is_what_each_program_takes_for_it() {
    assert_eq!([Kind::Rcas, Kind::Cas].map(|kind| constants(kind, 0.5, SIZE, false)), [(); 2].map(|_| vec![32, 16, 0.5f32.to_bits(), 0]));
    assert_eq!([(Kind::Rcas, true, true), (Kind::Rcas, false, true), (Kind::Cas, true, true), (Kind::Rcas, true, false)].map(|(k, h, t)| which(k, h, t)), [TILE, 0, 3, 1]);
    let nis = of_nis(0.5, SIZE, false);
    assert_eq!((f32::from_bits(nis[8]), &nis[18..]), (0.4, &[0, 0, 32, 16, 0, 0, 31, 15, 0, 0][..]));
}
