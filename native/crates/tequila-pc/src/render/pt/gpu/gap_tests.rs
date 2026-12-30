//! Pixels whose own sample has nothing to say in some of the frames.
use super::steady_tests::{SIZE, half_covered, painted};
use super::*;
use crate::render::pt::config::Params;
use crate::render::testgpu::{Gpu, committed};

/// What `camera::Lens` below makes of a depth of 1/2.
const DISTANCE: f32 = 1.0 / 0.51;

fn heap_of(device: &ID3D12Device) -> ID3D12DescriptorHeap {
    unsafe {
        device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: 32,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        })
    }
    .unwrap()
}

fn frame_of(params: &Params, index: u32, standalone: Option<camera::NearSphere>) -> Frame<'_> {
    Frame {
        lane: Lane::Indirect,
        lens: camera::Lens {
            rays: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            depth: [1., 1., 0.01],
            inv_size: [1. / 32.; 2],
            jitter: [0.; 2],
            depth_inverted: true,
        },
        size: SIZE,
        to_sun: [0., 0., 1.],
        sun_color: [0.; 3],
        bound: 0,
        index,
        seconds: 0.,
        params,
        shifts: Default::default(),
        near_radius: 250.,
        eye: None,
        standalone,
    }
}

/// The halves of a texture, row after row.
fn halves(gpu: &Gpu, texture: &ID3D12Resource, format: DXGI_FORMAT, size: [u32; 2], channels: usize) -> Vec<u16> {
    let read = committed(&gpu.device, D3D12_HEAP_TYPE_READBACK, 8192, D3D12_RESOURCE_FLAG_NONE);
    gpu.copy_rows(texture, &read, format, size, 256, false);
    let mut p = std::ptr::null_mut();
    unsafe {
        read.Map(0, None, Some(&mut p)).unwrap();
        let rows = std::slice::from_raw_parts(p.cast::<u16>(), 4096).chunks_exact(128).take(size[1] as usize);
        let all = rows.flat_map(|row| row[..size[0] as usize * channels].to_vec()).collect();
        read.Unmap(0, Some(&D3D12_RANGE::default()));
        all
    }
}

/// The normal of the picture leans away from the surface's own, so some of the rays about it would start below the surface.
#[test]
fn half_size_occlusion_is_not_forgotten_below_the_surface() {
    let Some(gpu) = Gpu::get() else { return };
    let device = &gpu.device;
    if supported(device).is_err() {
        return;
    }
    let format = Lane::Indirect.format();
    let depth = painted(&gpu, DXGI_FORMAT_R32_FLOAT, &0.5f32.to_le_bytes());
    let leaning = painted(&gpu, DXGI_FORMAT_R8G8B8A8_UNORM, &[128, 255, 255, 191]); // (1, 0, -1)
    let stock = painted(&gpu, format, &[0, 60, 0, 60, 0, 60, 0, 60]);
    let heap = heap_of(device);
    let step = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };
    let cpu = |n: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: unsafe { heap.GetCPUDescriptorHandleForHeapStart() }.ptr + (n * step) as usize,
    };
    let card = |n: u32| Handle {
        ptr: unsafe { heap.GetGPUDescriptorHandleForHeapStart() }.ptr + u64::from(n * step),
    };
    let [tlas, _blas] = half_covered(&gpu);
    let positions = uav(device, 4096).unwrap();
    let scene = Scene {
        roots: [unsafe { tlas.GetGPUVirtualAddress() }; 2],
        positions: [unsafe { positions.GetGPUVirtualAddress() }; 3],
        flags: 0,
    };
    let reads = [(&depth, DXGI_FORMAT_R32_FLOAT), (&leaning, DXGI_FORMAT_R8G8B8A8_UNORM), (&stock, format)];
    let out = passes::texture(device, SIZE, format).unwrap();
    let mut slot = Slot::new(device, Lane::Indirect, SIZE).unwrap();
    slot.opt = false; // so that each frame counts anew
    let target = slot.target(device, &reads, &out).unwrap();
    write_views(device, reads, (&target, format), cpu);
    let params = Params::default();
    let mut pool = Pool::default();
    let mut before: Option<Vec<u16>> = None;
    let (mut hits, mut skipped, mut kept) = (0, 0, 0);
    // A pixel's ray is a new one every four frames.
    for index in 100..132 {
        let frame = frame_of(&params, index, Some(camera::NearSphere::of_live(Some(250.))));
        gpu.run(|list| {
            unsafe { list.SetDescriptorHeaps(&[Some(heap.clone())]) };
            reads.iter().for_each(|(t, _)| turn(list, t, Is::Home, Is::Read));
            turn(list, &target, Is::Home, Is::Written);
            record_half(&mut pool, device, list, &frame, &mut slot, 0, scene, cpu, card).unwrap();
            reads.iter().for_each(|(t, _)| turn(list, t, Is::Read, Is::Home));
            turn(list, &target, Is::Written, Is::Home);
            slot.finish(list, &target, &out);
        });
        let counts = gpu.read_buffer(&slot.stats, 0, 64);
        let count = |i: usize| u32::from_le_bytes(counts[4 * i..4 * i + 4].try_into().unwrap());
        hits += count(0);
        skipped += count(3);
        let half = pool.halves[0].as_ref().unwrap();
        let now = halves(&gpu, &half.textures[half.parity], DXGI_FORMAT_R16G16_FLOAT, half.size, 2);
        if let Some(before) = &before {
            for (at, (was, is)) in before.iter().zip(&now).enumerate().step_by(2) {
                // (0x2000 is 1/128. One sample takes away half of it at the most.)
                if *was > 0x2000 {
                    kept += 1;
                    assert!(*is > 0x1800, "frame {index}, sample {}: {was:#x} became {is:#x}", at / 2);
                }
            }
        }
        before = Some(now);
    }
    assert!(hits > 0 && skipped > 0 && kept > 0, "the scene shows nothing: {hits} {skipped} {kept}");
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// The last program of the reservoirs, with the traced samples at some distance from the pixels' surface.
#[test]
fn reservoirs_light_what_no_sample_lies_on() {
    let Some(gpu) = Gpu::get() else { return };
    let device = &gpu.device;
    if supported(device).is_err() {
        return;
    }
    let format = Lane::Indirect.format();
    let depth = painted(&gpu, DXGI_FORMAT_R32_FLOAT, &0.5f32.to_le_bytes());
    let facing = painted(&gpu, DXGI_FORMAT_R8G8B8A8_UNORM, &[128, 255, 255, 255]);
    let stock = painted(&gpu, format, &[0, 52, 0, 52, 0, 52, 0, 60]); // RGB = 1/4
    let heap = heap_of(device);
    let step = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };
    let cpu = |n: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: unsafe { heap.GetCPUDescriptorHandleForHeapStart() }.ptr + (n * step) as usize,
    };
    let card = |n: u32| Handle {
        ptr: unsafe { heap.GetGPUDescriptorHandleForHeapStart() }.ptr + u64::from(n * step),
    };
    let [tlas, _blas] = half_covered(&gpu);
    let spare = uav(device, 4096).unwrap();
    let spare = unsafe { spare.GetGPUVirtualAddress() };
    let scene = Scene { roots: [unsafe { tlas.GetGPUVirtualAddress() }; 2], positions: [spare; 3], flags: 0 };
    let reads = [(&depth, DXGI_FORMAT_R32_FLOAT), (&facing, DXGI_FORMAT_R8G8B8A8_UNORM), (&stock, format)];
    let out = passes::texture(device, SIZE, format).unwrap();
    let mut slot = Slot::new(device, Lane::Indirect, SIZE).unwrap();
    let target = slot.target(device, &reads, &out).unwrap();
    write_views(device, reads, (&target, format), cpu);
    let (_, code) = reuse::live_shaders().find(|(name, _)| *name == "pt_reuse_write_r").unwrap();
    slot.programs = vec![Arc::new(make_pass(device, code).unwrap())];
    // An exposure of one, and nothing else of the scene.
    let exposure = Mapped::new(device, 256).unwrap();
    unsafe {
        (exposure.cpu as *mut [f32; 3]).write([1.0; 3]);
        (slot.upload.cpu as *mut u8).add(256).cast::<scene::PtSceneMetaCbv>().write_unaligned(scene::PtSceneMetaCbv {
            scene_flags: scene::PT_SCENE_FLAG_EXPOSURE_BOUND,
            ..Default::default()
        });
    }
    const BLOCKS: usize = 16 * 16;
    let samples = uav(device, (BLOCKS * size_of::<reservoir::GiReservoir>()) as u64).unwrap();
    let light = uav(device, 4 * BLOCKS as u64).unwrap();
    let params = Params::default();
    // The picture's red with samples (metres behind the surface, light) in every other column of blocks each.
    let picture = |index: u32, columns: [(f32, u32); 2]| -> Vec<u16> {
        let (mut stored, mut lights) = (Vec::new(), Vec::new());
        for block in 0..BLOCKS {
            let (behind, bits) = columns[block % 2];
            let sample = [0, 0, 0, 0, 0, 0, 0, (DISTANCE + behind).to_bits()];
            stored.extend(sample.iter().flat_map(|word: &u32| word.to_le_bytes()));
            lights.extend(bits.to_le_bytes());
        }
        gpu.write_buffer(&samples, 0, &stored);
        gpu.write_buffer(&light, 0, &lights);
        let mut addresses = [spare; 8];
        addresses[1] = unsafe { samples.GetGPUVirtualAddress() };
        addresses[7] = unsafe { light.GetGPUVirtualAddress() };
        let prepared = Prepared {
            words: frame_of(&params, index, None).words(),
            sun: [slot.upload.va; 8],
            bindless: [slot.upload.va, slot.upload.va, slot.upload.va, exposure.va],
            bounce: [Handle::default(); 10],
            reuse: Some(reuse::Work { programs: vec![(8, [4, 4, 1])], addresses }),
            shader: 8,
        };
        gpu.run(|list| {
            unsafe { list.SetDescriptorHeaps(&[Some(heap.clone())]) };
            reads.iter().for_each(|(t, _)| turn(list, t, Is::Home, Is::Read));
            turn(list, &target, Is::Home, Is::Written);
            prepared.encode(list, &slot, scene, [0, 1, 2, 3].map(card));
            reads.iter().for_each(|(t, _)| turn(list, t, Is::Read, Is::Home));
            turn(list, &target, Is::Written, Is::Home);
            slot.finish(list, &target, &out);
        });
        halves(&gpu, &out, format, SIZE, 4).into_iter().step_by(4).collect()
    };
    // Shared exponent: 256 * 2^(e - 24) in each colour, of which the program makes 64 times as much.
    let shared = |e: u32| e << 27 | 256 << 18 | 256 << 9 | 256;
    let (half, one) = (shared(9), shared(10));
    // How far from the plane a sample still counts as the surface's own.
    let limit = 0.015 * DISTANCE;
    const STOCK: u16 = 0x3400;
    for index in 0..4 {
        for (what, columns, wanted) in [
            ("on the surface", [(0.0, half); 2], 0x3800),
            ("a little behind it", [(2.0 * limit, half); 2], 0x3800),
            ("far behind it", [(9.0 * limit, half); 2], STOCK),
            ("on it, and others behind", [(0.0, half), (2.0 * limit, one)], 0x3800),
        ] {
            let red = picture(index, columns);
            // (The card may round down.)
            assert!(red.iter().all(|&v| v.abs_diff(wanted) <= 1), "{what}, frame {index}: {:#x?}", &red[..32]);
        }
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}
