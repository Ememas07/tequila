//! The clouds before the sun that lights what an indirect ray hits.
use super::steady_tests::{SIZE, bright_probe, half_covered, one_triangle, painted};
use super::*;
use crate::render::pt::config::Params;
use crate::render::testgpu::{Gpu, committed};
use windows::core::Interface;

/// The air between the sun and the ground, which the bounce multiplies its light by: four values (halves) from the ground up.
fn air_of(gpu: &Gpu, at: D3D12_CPU_DESCRIPTOR_HANDLE, values: [u16; 4]) -> ID3D12Resource {
    let format = DXGI_FORMAT_R16G16B16A16_FLOAT;
    let desc = D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE1D,
        Width: 4,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    };
    let properties = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut air: Option<ID3D12Resource> = None;
    unsafe {
        gpu.device
            .cast::<ID3D12Device10>()
            .unwrap()
            .CreateCommittedResource3(
                &properties,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_BARRIER_LAYOUT_COMMON,
                None,
                None,
                None,
                &mut air,
            )
            .unwrap();
    }
    let air = air.unwrap();
    let upload = Mapped::new(&gpu.device, 256).unwrap();
    unsafe { (upload.cpu as *mut [u16; 16]).write(std::array::from_fn(|i| values[i / 4])) };
    gpu.copy_rows(&air, &upload.resource, format, [4, 1], 256, true);
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE1D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture1D: D3D12_TEX1D_SRV { MipLevels: 1, ..Default::default() },
        },
    };
    unsafe { gpu.device.CreateShaderResourceView(&air, Some(&desc), at) };
    air
}

/// The bounced sun is the title's: `cloud * (1 - share * (1 - cloud))` with `bounce_sun_clouds`, and without
/// it the second factor alone, as before.
#[test]
fn the_bounced_sun_is_dimmed_by_the_clouds() {
    let Some(gpu) = Gpu::get() else { return };
    let device = &gpu.device;
    if supported(device).is_err() {
        return;
    }
    let format = Lane::Indirect.format();
    let depth = painted(&gpu, DXGI_FORMAT_R32_FLOAT, &0.5f32.to_le_bytes());
    let facing = painted(&gpu, DXGI_FORMAT_R8G8B8A8_UNORM, &[128, 255, 255, 255]);
    let atlas = painted(&gpu, DXGI_FORMAT_R32_FLOAT, &100f32.to_le_bytes());
    let stock = painted(&gpu, format, &[0, 52, 0, 52, 0, 52, 0, 60]); // RGB = 1/4
    let ty = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    let heap: ID3D12DescriptorHeap = unsafe {
        device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: ty,
            NumDescriptors: 32,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        })
    }
    .unwrap();
    let step = unsafe { device.GetDescriptorHandleIncrementSize(ty) };
    let cpu = |n: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: unsafe { heap.GetCPUDescriptorHandleForHeapStart() }.ptr + (n * step) as usize,
    };
    let card = |n: u32| Handle {
        ptr: unsafe { heap.GetGPUDescriptorHandleForHeapStart() }.ptr + u64::from(n * step),
    };
    let bounce = std::array::from_fn(|i| {
        null_srv(device, i, cpu(i as u32 + 8));
        card(i as u32 + 8)
    });
    let _probe = bright_probe(device, cpu);
    write_srv(device, &atlas, DXGI_FORMAT_R32_FLOAT, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, cpu(11));
    let clouds = Mapped::new(device, 1024).unwrap();
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_SRV {
                NumElements: 256,
                Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                ..Default::default()
            },
        },
    };
    unsafe { device.CreateShaderResourceView(&clouds.resource, Some(&desc), cpu(8 + 9)) };
    let [tlas, _blas] = half_covered(&gpu);
    let pool = uav(device, 4096).unwrap();
    let scene = Scene {
        roots: [unsafe { tlas.GetGPUVirtualAddress() }; 2],
        positions: [unsafe { pool.GetGPUVirtualAddress() }; 3],
        flags: 0,
    };
    let reads = [(&depth, DXGI_FORMAT_R32_FLOAT), (&facing, DXGI_FORMAT_R8G8B8A8_UNORM), (&stock, format)];
    let out = passes::texture(device, SIZE, format).unwrap();
    let read = committed(device, D3D12_HEAP_TYPE_READBACK, 8192, D3D12_RESOURCE_FLAG_NONE);
    let mut slot = Slot::new(device, Lane::Indirect, SIZE).unwrap();
    let target = slot.target(device, &reads, &out).unwrap();
    write_views(device, reads, (&target, format), cpu);
    slot.programs = vec![Arc::new(make_pass(device, LIVE_SHADERS[3].1).unwrap())];
    let params = Params { gi_bounce_strength: 0.75, ..Default::default() };
    let eye_height = std::cell::Cell::new(0f32);
    // The picture's red with a sun of that power behind clouds (share, value).
    let picture_in = |scene: Scene, more: u32, sun: f32, behind: Option<[f32; 2]>, cover: bool| -> Vec<u16> {
        let [share, value] = behind.unwrap_or([f32::NAN; 2]);
        unsafe {
            let words = std::slice::from_raw_parts_mut(clouds.cpu as *mut f32, 256);
            words[0x114 / 4] = share;
            words[0x244 / 4] = value;
        }
        let frame = Frame {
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
            sun_color: [sun; 3],
            bound: camera::IC_BOUND
                | camera::BOUNCE_SUN
                | more
                | if behind.is_some() { camera::SUN_CLOUDS_BOUND } else { 0 }
                | if cover { camera::SUN_CLOUDS_COVER } else { 0 },
            index: 1007,
            seconds: 0.,
            params: &params,
            shifts: Default::default(),
            near_radius: 250.,
            eye: None,
            standalone: None,
        };
        let mut words = frame.words();
        words[43] = eye_height.get().to_bits();
        let prepared = Prepared {
            words,
            sun: [slot.upload.va; 8],
            bindless: [0; 4],
            bounce,
            reuse: None,
            shader: 3,
        };
        gpu.run(|list| {
            unsafe { list.SetDescriptorHeaps(&[Some(heap.clone())]) };
            let read = reads.map(|r| r.0).into_iter().chain([&atlas]);
            read.clone().for_each(|t| turn(list, t, Is::Home, Is::Read));
            turn(list, &target, Is::Home, Is::Written);
            prepared.encode(list, &slot, scene, [0, 1, 2, 3].map(card));
            read.for_each(|t| turn(list, t, Is::Read, Is::Home));
            turn(list, &target, Is::Written, Is::Home);
            slot.finish(list, &target, &out);
        });
        gpu.copy_rows(&out, &read, format, SIZE, 256, false);
        let mut p = std::ptr::null_mut();
        unsafe {
            read.Map(0, None, Some(&mut p)).unwrap();
            let red = std::slice::from_raw_parts(p.cast::<u16>(), 4096).iter().step_by(4).copied().collect();
            read.Unmap(0, Some(&D3D12_RANGE::default()));
            red
        }
    };
    let picture = |sun, behind, cover| picture_in(scene, 0, sun, behind, cover);
    let light = |picture: &[u16]| {
        let half = |&v: &u16| f32::from_bits((u32::from(v) << 13) + (112 << 23));
        picture.iter().map(half).sum::<f32>() / picture.len() as f32
    };
    const SUN: f32 = 4.0;
    let dark = picture(0.0, None, false);
    // Without the air of the title's, where it is not bound, this program shows no sun at all.
    assert!(picture(SUN, None, false) == dark, "no air, and yet a sun");
    // With `bounce_air` it takes the air for clear.
    let without = picture_in(scene, camera::SUN_AIR_CLEAR, SUN, None, false);
    let _air = air_of(&gpu, cpu(8 + 6), [0x3c00; 4]);
    let open = picture(SUN, None, false);
    let (none, all) = (light(&dark), light(&open));
    assert!(all > none + 0.05, "the sun does not show: {none} {all}");
    assert!(without == open, "air that is not bound is not as clear air");
    // Something far up the sun's ray that only the far scene has, and then the same in a scene that is not bound.
    let [tower, _tower] = one_triangle(&gpu, [[-90., -90., 400.], [90., -90., 400.], [0., 90., 400.]], 0xff);
    let shaded = Scene { roots: [scene.roots[0], unsafe { tower.GetGPUVirtualAddress() }], ..scene };
    assert!(picture_in(shaded, camera::FAR_BOUND, SUN, None, false) == dark, "the sun shines through what is far");
    assert!(picture_in(shaded, 0, SUN, None, false) == open);
    for value in [1.0f32, 0.5, 0.2, 0.05] {
        for share in [0.0f32, 0.5, 1.0] {
            let kept = 1.0 - share * (1.0 - value);
            let [was, is] = [false, true].map(|cover| picture(SUN, Some([share, value]), cover));
            for (what, picture, wanted) in [("before", &was, kept), ("repaired", &is, value * kept)] {
                let got = (light(picture) - none) / (all - none);
                println!("cloud {value} share {share} {what}: {got:.4}, wanted {wanted:.4}");
                assert!((got - wanted).abs() < 0.004, "cloud {value} share {share} {what}: {got}, not {wanted}");
            }
            if value == 1.0 {
                assert!(was == is && is == open, "a clear sky changes nothing (share {share})");
            }
        }
    }
    // What cannot be read lights nothing, either way.
    for cover in [false, true] {
        assert!(picture(SUN, Some([f32::NAN, 0.5]), cover) == dark);
        assert!(picture(SUN, Some([0.5, f32::NAN]), cover) == dark);
    }
    // The air is read at the height of what is lit, as the title does. Here it is thicker the lower that is: 0, 1/3, 2/3, 1.
    let _rising = air_of(&gpu, cpu(8 + 6), [0, 0x3555, 0x3955, 0x3c00]);
    for height in [-50.0f32, 100.0, 500.0, 3000.0, 20000.0] {
        eye_height.set(height);
        // (What the rays hit is 1.4 before the eye, which looks along the axis of the height.)
        let u = (0.000125 * (height + 1.4).max(0.0)).sqrt().sqrt();
        let wanted = (4.0 * u - 0.5).clamp(0.0, 3.0) / 3.0;
        let got = (light(&picture(SUN, None, false)) - none) / (all - none);
        println!("height {height}: {got:.4}, wanted {wanted:.4}");
        assert!((got - wanted).abs() < 0.006, "height {height}: {got}, not {wanted}");
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}
