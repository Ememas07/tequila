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

#[test]
fn a_strength_is_what_each_program_takes_for_it() {
    assert_eq!([Kind::Rcas, Kind::Cas].map(|kind| constants(kind, 0.5, SIZE, false)), [(); 2].map(|_| vec![32, 16, 0.5f32.to_bits(), 0]));
    assert_eq!([(Kind::Rcas, true, true), (Kind::Rcas, false, true), (Kind::Cas, true, true), (Kind::Rcas, true, false)].map(|(k, h, t)| which(k, h, t)), [TILE, 0, 3, 1]);
    let nis = of_nis(0.5, SIZE, false);
    assert_eq!((f32::from_bits(nis[8]), &nis[18..]), (0.4, &[0, 0, 32, 16, 0, 0, 31, 15, 0, 0][..]));
}
