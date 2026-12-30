//! What the sun's rays of a distant surface may hit.
use super::steady_tests::{SIZE, one_triangle, painted};
use super::*;
use crate::render::pt::config::Params;
use crate::render::testgpu::{Gpu, committed};

/// A wall that faces the sun, `away` metres from the camera, with one thing `over` metres before it.
struct Case {
    away: f32,
    over: f32,
    mask: u8,
    /// How far to the side of where the camera looks, for each metre ahead.
    aside: f32,
    /// The thing covers one half of what is before the wall, with its edge in the middle.
    half: bool,
    /// In the far scene, behind the end of the near one, and not in the near scene.
    far: bool,
}

#[test]
fn a_distant_wall_asks_what_the_title_asks() {
    let Some(gpu) = Gpu::get() else { return };
    let device = &gpu.device;
    if supported(device).is_err() {
        return;
    }
    let depth = painted(&gpu, DXGI_FORMAT_R32_FLOAT, &0.5f32.to_le_bytes());
    let facing = painted(&gpu, DXGI_FORMAT_R8G8B8A8_UNORM, &[128, 0x00, 0x08, 0x80]); // along +z
    let stock = painted(&gpu, DXGI_FORMAT_R8_UNORM, &[255]);
    let cloudy = painted(&gpu, DXGI_FORMAT_R8_UNORM, &[128]);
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
    let pool = uav(device, 4096).unwrap();
    let reads_of = |stock| [
        (&depth, DXGI_FORMAT_R32_FLOAT),
        (&facing, DXGI_FORMAT_R8G8B8A8_UNORM),
        (stock, DXGI_FORMAT_R8_UNORM),
    ];
    let reads = reads_of(&stock);
    let out = passes::texture(device, SIZE, DXGI_FORMAT_R8_UNORM).unwrap();
    let read = committed(device, D3D12_HEAP_TYPE_READBACK, 8192, D3D12_RESOURCE_FLAG_NONE);
    let mut slot = Slot::new(device, Lane::Sun, SIZE).unwrap();
    let target = slot.target(device, &reads, &out).unwrap();
    write_views(device, reads, (&target, DXGI_FORMAT_R8_UNORM), cpu);
    slot.programs = vec![Arc::new(make_pass(device, LIVE_SHADERS[0].1).unwrap())];
    // Numbers for a map of the clouds that are none.
    let broken = Mapped::new(device, 1024).unwrap();
    unsafe { std::ptr::write_bytes(broken.cpu as *mut u8, 0xff, 1024) };
    // The mask on the wall. With `params.sun_clouds` there is no map of them, or with `bad` one with such numbers.
    let mask_under = |reads: [(&ID3D12Resource, DXGI_FORMAT); 3], bad: bool, case: &Case, params: Params| -> Vec<u8> {
        write_views(device, reads, (&target, DXGI_FORMAT_R8_UNORM), cpu);
        let z = case.away + case.over;
        let x = case.aside * case.away;
        let thing = if case.half {
            [[x, -90., z], [x, 90., z], [x + 90., 0., z]]
        } else {
            [[x - 90., -90., z], [x + 90., -90., z], [x, 90., z]]
        };
        let [there, _a] = one_triangle(&gpu, thing, case.mask);
        let [nothing, _b] = one_triangle(&gpu, [[900., 900., -900.], [901., 900., -900.], [900., 901., -900.]], 0xff);
        let at = |scene: &ID3D12Resource| unsafe { scene.GetGPUVirtualAddress() };
        let scene = Scene {
            roots: if case.far { [at(&nothing), at(&there)] } else { [at(&there), at(&nothing)] },
            positions: [unsafe { pool.GetGPUVirtualAddress() }; 3],
            flags: 0,
        };
        let frame = Frame {
            lane: Lane::Sun,
            lens: camera::Lens {
                rays: [[0.001, 0., 0.], [0., 0.001, 0.], [case.aside, 0., 1.]],
                depth: [case.away * 0.51, 1., 0.01],
                inv_size: [1. / 32.; 2],
                jitter: [0.; 2],
                depth_inverted: true,
            },
            size: SIZE,
            to_sun: [0., 0., 1.],
            sun_color: [0.; 3],
            bound: camera::FAR_BOUND,
            index: 120,
            seconds: 0.,
            params: &params,
            shifts: Default::default(),
            near_radius: 250.,
            eye: None,
            standalone: None,
        };
        let mut words = frame.words();
        sun_choices(&params, &mut words);
        let mut sun = [slot.upload.va; 8];
        if bad {
            words[47] |= 8;
            words[53] = 1;
            sun[6..].fill(broken.va);
        }
        if case.far {
            // The near scene ends right behind the wall, with no fade before it.
            words[44] = (case.away + 0.9).to_bits();
            words[45] = (case.away + 1.0).to_bits();
        }
        let prepared = Prepared {
            words,
            sun,
            bindless: [0; 4],
            bounce,
            reuse: None,
            shader: 0,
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
        gpu.copy_rows(&out, &read, DXGI_FORMAT_R8_UNORM, SIZE, 256, false);
        let mut p = std::ptr::null_mut();
        unsafe {
            read.Map(0, None, Some(&mut p)).unwrap();
            let rows = std::slice::from_raw_parts(p.cast::<u8>(), 8192).chunks_exact(256);
            let mask = rows.flat_map(|row| &row[..32]).copied().collect();
            read.Unmap(0, Some(&D3D12_RANGE::default()));
            mask
        }
    };
    // How lit the wall is, from 0 to 1.
    let mean = |mask: Vec<u8>| mask.iter().map(|&v| f32::from(v) / 255.0).sum::<f32>() / 1024.0;
    let lit = |case: &Case, params| mean(mask_under(reads, false, case, params));
    // The rule and the gap are off unless asked for.
    let before = Params::default();
    let now = Params { sun_far_gap: true, sun_far_rule: 100.0, ..before };
    let near = |away, over, mask| Case { away, over, mask, aside: 0., half: false, far: false };
    let far = |away, over| Case { far: true, ..near(away, over, 0xff) };
    for (what, case, was, is) in [
        ("a small thing close by", near(50., 5., 0x40), 0., 0.),
        ("a small thing far away", near(160., 5., 0x40), 0., 1.),
        ("a building far away", near(160., 5., 0x20), 0., 0.),
        ("a building far away, of the other kind", near(160., 5., 0x80), 0., 0.),
        ("a wall's own stand-in", far(205., 3.), 0., 1.),
        ("a stand-in farther off", far(205., 20.), 0., 0.),
    ] {
        let got = [before, now].map(|params| lit(&case, params));
        println!("{what}: {got:?}, wanted {:?}", [was, is]);
        assert!((got[0] - was).abs() < 0.01 && (got[1] - is).abs() < 0.01, "{what}: {got:?}");
    }
    assert!(lit(&near(160., 5., 0x40), Params::default()) < 0.01, "by default a small thing far away throws its shadow");
    assert!(lit(&far(205., 3.), Params::default()) < 0.01, "and so does a stand-in close to its wall");
    // The two others that are off by themselves.
    let building = near(160., 5., 0x20);
    assert!(lit(&building, Params { sun_near_gap: 8.0, ..now }) > 0.99, "within the gap");
    assert!(lit(&near(160., 12., 0x20), Params { sun_near_gap: 8.0, ..now }) < 0.01, "beyond the gap");
    assert!(lit(&building, Params { sun_reach: 150.0, ..now }) > 0.99, "past the reach the title's stands");
    assert!(lit(&near(100., 5., 0x20), Params { sun_reach: 150.0, ..now }) < 0.01, "within the reach");
    // The rule goes by the distance and not by the depth: a wall 105 m away at the side is 84 m deep.
    let aside = |away, over, mask| Case { aside: 0.75, ..near(away, over, mask) };
    assert!(lit(&near(84., 5., 0x40), now) < 0.01, "a wall 84 m away");
    assert!(lit(&aside(84., 5., 0x40), now) > 0.99, "a wall 105 m away, at the side");
    assert!(lit(&aside(70., 5., 0x40), now) < 0.01, "a wall 87.5 m away, at the side");
    assert!(lit(&aside(112., 7., 0x20), Params { sun_near_gap: 8.0, ..now }) > 0.99, "the whole gap at 140 m");
    // With every kind of thing past the rule.
    assert!(lit(&near(160., 5., 0x40), Params { sun_far_all: true, ..now }) < 0.01, "a small thing far away");
    // The hair shells, a kind of their own, throw a shadow only if they are asked for, by the near rule and past the far one.
    let shells = Params { sun_hair_shells: true, ..before };
    for away in [5., 50.] {
        assert!(lit(&near(away, 1., 0x01), before) > 0.99, "a hair shell, {away} m away");
        assert!(lit(&near(away, 1., 0x01), shells) < 0.01, "a hair shell that is asked for, {away} m away");
        for mask in [0x04, 0x20, 0x40, 0x80, 0x81] {
            for params in [before, shells] {
                assert!(lit(&near(away, 1., mask), params) < 0.01, "kind {mask:#x}, {away} m away");
            }
        }
    }
    assert!(lit(&near(160., 5., 0x01), Params { sun_far_all: true, ..now }) > 0.99, "a hair shell far away");
    // With the cloud map lost, the title's mask dims what the rays find open and lights nothing.
    let (open, half) = (near(160., 5., 0x40), 128.0 / 255.0);
    let under = |sun_clouds, case: &Case| mean(mask_under(reads_of(&cloudy), false, case, Params { sun_clouds, ..now }));
    assert!((under(true, &open) - half).abs() < 0.01, "{}", under(true, &open));
    assert!(under(false, &open) > 0.99);
    assert!(under(true, &building) < 0.01);
    let bad = mean(mask_under(reads_of(&cloudy), true, &open, now));
    assert!((bad - half).abs() < 0.01, "a map with bad numbers: {bad}");
    // In a half shadow the darker of the two counts, not both.
    let edge = Case { half: true, ..near(5., 5., 0x20) };
    let wide = Params { sun_radius_deg: 3.0, ..now };
    let mask = mask_under(reads_of(&cloudy), false, &edge, wide);
    assert!(mask.iter().all(|&v| v == 0 || v.abs_diff(128) <= 1), "{mask:?}");
    assert!(mask.contains(&0) && mask.iter().any(|&v| v != 0));
    // A block's rays are even together only with `sun_even = 1`. All three find the same light.
    for (sun_even, even) in [(Even::No, false), (Even::Blocks, true), (Even::Frames, false)] {
        let mask = mask_under(reads, false, &edge, Params { sun_even, ..wide });
        let mut blocks = [0f32; 16];
        for (i, &v) in mask.iter().enumerate() {
            blocks[i / 256 * 4 + i % 32 / 8] += (f32::from(v) / 255.0).powi(2) / 64.0;
        }
        let all = blocks.iter().sum::<f32>() / 16.0;
        let off = (blocks.iter().map(|b| (b - all).powi(2)).sum::<f32>() / 16.0).sqrt();
        println!("{sun_even:?}: {all:.3}, blocks off by {off:.4}");
        assert!((all - 0.5).abs() < 0.03, "{sun_even:?}: {all}");
        assert!(if even { off < 0.018 } else { off > 0.022 }, "{sun_even:?}: {off}");
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}
