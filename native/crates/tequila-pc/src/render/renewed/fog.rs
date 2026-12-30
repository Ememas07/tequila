// SPDX-License-Identifier: GPL-3.0-or-later
//! Synthetic comparisons for CS_ApplyCombinedDeferred. No pack or game data.
use std::path::PathBuf;
use std::process::Command;

use super::{FOG_LIGHT, declared, group, in_its_place};
use super::super::desc::{Pipeline, Stage};
use super::super::{pack, smooth};
use super::super::bindings::tests::{COMPUTE, Data};

/// Compile the unchanged variant and the reference at test time. Only the
/// production Improved shader is embedded in the renderer.
fn compile(defines: &[&str]) -> Vec<u8> {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../shaders/replace/577248728544d74b.compute.hlsl");
    let file = std::env::temp_dir().join(format!("fog-{}-{}.dxil", std::process::id(), defines.len()));
    let mut dxc = Command::new(std::env::var_os("DXC").unwrap_or_else(|| "dxc.exe".into()));
    dxc.args(["-nologo", "-T", "cs_6_6", "-E", "main", "-HV", "2021", "-O3", "-Qstrip_reflect"]);
    if !defines.is_empty() {
        dxc.arg("-Qstrip_debug");
    }
    for define in defines {
        dxc.args(["-D", define]);
    }
    let report = dxc.arg("-Fo").arg(&file).arg(source).output().expect("set DXC to dxc.exe");
    assert!(report.status.success(), "{}", String::from_utf8_lossy(&report.stderr));
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(file).unwrap();
    bytes
}

#[test]
#[ignore = "CPU only, requires DXC 1.9.2602.17"]
fn fog_rebuild_and_interface() {
    let old = compile(&[]);
    let new = compile(&["IMPROVED_FOG=1"]);
    assert_eq!(old[4..20], 0xaf62c803_4d943c39_e7ecbf48_f5410bde_u128.to_be_bytes(), "the ordinary shader changed");
    assert_eq!(new.len(), FOG_LIGHT.len());
    assert!(new == FOG_LIGHT, "rebuild the tracked Improved program");
    assert_ne!(new[4..20], old[4..20]);
    assert_eq!(declared(&old), declared(&new));
    assert_eq!(group(&old), group(&new));
    assert!(in_its_place(Stage::Compute, &old, FOG_LIGHT).is_some());
}

// Synthetic metadata for the registers in the four replacement sidecars.
// A second hash uses the same unmodified shader to expose unrelated misses.
fn fixture(old: &[u8], nvidia: bool, enabled: bool, compatible: bool) -> pack::Pack {
    let mut data = Data::of(COMPUTE).with_words(8);
    data.roots = [vec![128, 129], vec![128, 129, 130, 131, 252], vec![]];
    data.cbvs = vec![[128, 0, 101], [129, 1, 7]];
    data.raw_srvs = vec![[128, 1, 0, 84], [129, 0, 6, 16], [130, 0, 8, 600], [131, 0, 9, 1524]];
    data.srvs = vec![
        [0, 0, 1, 11], [1, 0, 16, 11], [2, 1, 3, 2], [3, 1, 2, 2], [4, 1, 4, 2], [5, 0, 75, 7],
        [6, 0, 38, 4], [7, 0, 69, 2], [8, 0, 78, 4], [9, 0, 71, 130], [10, 1, 1, 2], [11, 1, 5, 2],
    ];
    data.bundle = 12;
    data.uavs = vec![[0, 1, 6, 2]];
    data.static_samplers = [if compatible { 0x15 } else { 0 }, 0].map(|f| [f, 3, 3, 3, 0, 1, 1, 0, 0, 12f32.to_bits()]).to_vec();
    let mut p = pack::tests::pack("fog-composite", &[
        (7, 3, 0, data.written(), old.to_vec()), (super::FOG, 3, 0, data.written(), old.to_vec()),
    ]);
    pack::tests::native(&mut p, nvidia, enabled);
    p
}

#[test]
#[ignore = "CPU only, needs DXC and a separate process for startup choices"]
fn fog_selection() {
    let old = compile(&[]);
    let choice = |mode| {
        smooth::begin(mode);
        assert!(super::told().contains(&("LARP_FOG_FILTER", mode)));
        let pack = fixture(&old, true, true, true);
        smooth::announce(&pack);
        assert_eq!(smooth::choice(), mode);
        let code = pack.program(super::FOG, Stage::Compute).unwrap().code;
        assert_eq!(pack.code_len(super::FOG, Stage::Compute), Some(code.len()));
        assert_eq!(&*pack.program(7, Stage::Compute).unwrap().code, &old); // independent control
        assert_eq!(super::is_fog(&code), mode == "2");
        if mode == "2" {
            assert_eq!(&*pack.alternate(super::FOG, Stage::Compute, &code).unwrap(), &old);
        } else {
            assert_eq!(&*code, &old);
        }
        super::named()
    };
    let [off, current, improved] = ["0", "1", "2"].map(choice);
    assert_eq!(off, current);
    assert_ne!(current, improved);
    for (nvidia, enabled, compatible, swap) in [
        (false, true, true, false), (true, false, true, false), (true, true, false, false), (true, true, true, true),
    ] {
        smooth::begin("2");
        let pack = fixture(&old, nvidia, enabled, compatible)
            .with_others(swap.then(|| std::env::temp_dir().join("fog-test-no-swaps")));
        smooth::announce(&pack);
        assert_eq!(smooth::choice(), "1");
        assert!(smooth::unavailable("2") && !smooth::pending("2"));
        assert_eq!(&*pack.program(super::FOG, Stage::Compute).unwrap().code, &old);
        smooth::ask_fog("0");
        assert_eq!(smooth::choice(), "0");
        assert!(smooth::pending("2"));
    }
}

use std::mem::ManuallyDrop;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use super::super::testgpu::{Gpu, committed};
use super::super::smooth::tests::{Current, light as pack_light, red as unpack};

type Size = [u32; 2];
type Colour = [f32; 4];

fn bytes(words: &[u32]) -> &[u8] {
    // SAFETY: all bytes of the words are initialized. The slice borrows them.
    unsafe { std::slice::from_raw_parts(words.as_ptr().cast(), size_of_val(words)) }
}

fn buffer(gpu: &Gpu, words: &[u32]) -> ID3D12Resource {
    let data = bytes(words);
    let b = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, (data.len() as u64).next_multiple_of(256), D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&b, 0, data);
    b
}

// The same registers and static samplers as the replacement, with independent
// test resources. Only the material mask uses the directly indexed heap.
fn root(gpu: &Gpu) -> ID3D12RootSignature {
    let ranges = [(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 12, 0), (D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 1, 12)].map(|(kind, count, index)| D3D12_DESCRIPTOR_RANGE {
        RangeType: kind, NumDescriptors: count, BaseShaderRegister: 0, RegisterSpace: 2, OffsetInDescriptorsFromTableStart: index,
    });
    let all = |kind, what| D3D12_ROOT_PARAMETER { ParameterType: kind, Anonymous: what, ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL };
    let mut params = vec![all(
        D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 8 } },
    )];
    for reg in [128, 129, 128, 129, 130, 131, 252] {
        let kind = if params.len() < 3 { D3D12_ROOT_PARAMETER_TYPE_CBV } else { D3D12_ROOT_PARAMETER_TYPE_SRV };
        params.push(all(kind, D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: reg, RegisterSpace: 1 } }));
    }
    let table = D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 2, pDescriptorRanges: ranges.as_ptr() };
    params.push(all(D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE, D3D12_ROOT_PARAMETER_0 { DescriptorTable: table }));
    let samplers = [0, 1].map(|slot| D3D12_STATIC_SAMPLER_DESC {
        Filter: if slot == 0 { D3D12_FILTER_MIN_MAG_MIP_LINEAR } else { D3D12_FILTER_MIN_MAG_MIP_POINT },
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP, AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP, AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        MaxAnisotropy: 1, ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER, MaxLOD: 12.0, ShaderRegister: slot, ..Default::default()
    });
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32, pParameters: params.as_ptr(), NumStaticSamplers: 2, pStaticSamplers: samplers.as_ptr(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED,
    };
    let mut blob = None;
    // SAFETY: ranges, parameters, samplers and blob outlive the synchronous calls.
    unsafe {
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let b = blob.unwrap();
        gpu.device.CreateRootSignature(0, std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())).unwrap()
    }
}

struct Image {
    texture: ID3D12Resource,
    size: Size,
    format: DXGI_FORMAT,
    words: usize,
}

impl Image {
    fn new(gpu: &Gpu, slot: usize, size: Size, format: DXGI_FORMAT) -> Self {
        let words = match format {
            DXGI_FORMAT_R32G32B32A32_FLOAT => 4,
            DXGI_FORMAT_R16G16B16A16_FLOAT => 2,
            _ => 1,
        };
        let volume = matches!(slot, 6 | 8);
        let mut desc = D3D12_RESOURCE_DESC {
            Dimension: if volume { D3D12_RESOURCE_DIMENSION_TEXTURE3D } else { D3D12_RESOURCE_DIMENSION_TEXTURE2D },
            Width: size[0].into(), Height: size[1], DepthOrArraySize: if slot == 5 { 2 } else { 1 },
            MipLevels: 1, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS, ..Default::default()
        };
        if slot == 12 {
            desc.Flags |= D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        }
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut texture = None;
        // SAFETY: plain creation of one texture. Each copy and draw completes before the next.
        unsafe { gpu.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut texture) }.unwrap();
        Self { texture: texture.unwrap(), size, format, words }
    }

    fn fill<const N: usize>(&self, gpu: &Gpu, pixel: impl Fn(u32, u32) -> [u32; N]) {
        assert_eq!(N, self.words);
        let pitch = (self.size[0] as usize * N).next_multiple_of(64);
        let mut data = vec![0; pitch * self.size[1] as usize];
        for y in 0..self.size[1] {
            for x in 0..self.size[0] {
                let at = y as usize * pitch + x as usize * N;
                data[at..at + N].copy_from_slice(&pixel(x, y));
            }
        }
        gpu.copy_rows(&self.texture, &buffer(gpu, &data), self.format, self.size, pitch as u32 * 4, true);
    }
}

struct Scene<'a> {
    gpu: &'a Gpu,
    signature: ID3D12RootSignature,
    heap: ID3D12DescriptorHeap,
    buffers: Vec<ID3D12Resource>,
    images: Vec<Image>, // t2..t11, u0
    size: Size,
}

impl<'a> Scene<'a> {
    fn new(gpu: &'a Gpu, size: Size, packed: bool) -> Self {
        let small = size.map(|d| d / 2);
        let [w, h] = size.map(|d| d as f32);
        let mut main = [[0.0f32; 4]; 185];
        main[26][2] = 5.0; // view distance = 5 / (1 - d)
        main[27] = [2.0 / w, 2.0 / h, w / 2.0, h / 2.0];
        main[79] = [1.0, 3.0, 0.0, 0.0];
        main[80][0] = 3.0;
        main[145][3] = 5.0;
        let mut view = [0f32; 24];
        view[2] = 5.0;
        view[14] = 1000.0;
        [view[19], view[20]] = [1.0 / w, 1.0 / h];
        let mut frame = [0u32; 384];
        [frame[225], frame[226]] = [size[0], size[1].div_ceil(16)];
        frame[380] = 5;
        let buffers = vec![
            buffer(gpu, &main.iter().flatten().map(|v| v.to_bits()).collect::<Vec<_>>()),
            buffer(gpu, &[0; 52]), buffer(gpu, &view.map(f32::to_bits)),
            buffer(gpu, &[1.25f32.to_bits(), 0.75f32.to_bits()]), buffer(gpu, &[0; 152]), buffer(gpu, &frame), buffer(gpu, &[0; 32]),
        ];
        let rgba = DXGI_FORMAT_R32G32B32A32_FLOAT;
        let r = DXGI_FORMAT_R32_FLOAT;
        let formats = [
            (small, if packed { DXGI_FORMAT_R10G10B10A2_UNORM } else { rgba }),
            (small, if packed { DXGI_FORMAT_R9G9B9E5_SHAREDEXP } else { rgba }),
            (small, r), ([64, 64], r), ([1, 1], rgba), ([1, 1], rgba), ([1, 1], rgba),
            ([size[0], size[1].div_ceil(16)], DXGI_FORMAT_R32_UINT), (size, r), (size, r),
            (size, if packed { DXGI_FORMAT_R16G16B16A16_FLOAT } else { rgba }),
        ];
        let images: Vec<_> = formats.into_iter().enumerate().map(|(i, (s, f))| Image::new(gpu, i + 2, s, f)).collect();

        // SAFETY: the table contains twelve SRVs and one UAV. The heap,
        // descriptors and resources live through every synchronous dispatch.
        let heap = unsafe {
            let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
            let desc = D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind, NumDescriptors: 13, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, NodeMask: 0,
            };
            let heap: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&desc).unwrap();
            let stride = gpu.device.GetDescriptorHandleIncrementSize(kind) as usize;
            let at = |i| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + i * stride };
            let raw = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS, ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Buffer: D3D12_BUFFER_SRV {
                    NumElements: 32, Flags: D3D12_BUFFER_SRV_FLAG_RAW, ..Default::default()
                } },
            };
            for i in 0..2 {
                gpu.device.CreateShaderResourceView(&buffers[6], Some(&raw), at(i));
            }
            for (i, image) in images[..10].iter().enumerate() {
                gpu.device.CreateShaderResourceView(&image.texture, None, at(i + 2));
            }
            gpu.device.CreateUnorderedAccessView(&images[10].texture, None, None, at(12));
            heap
        };
        let scene = Self { gpu, size, buffers, images, heap, signature: root(gpu) };
        scene.tex(5).fill(gpu, |x, y| [(((x * 37 + y * 83) % 251) as f32 / 251.0).to_bits()]);
        scene.tex(6).fill(gpu, |_, _| [0.375f32.to_bits(); 4]);
        scene.tex(7).fill(gpu, |_, _| [0; 4]);
        scene.tex(8).fill(gpu, |_, _| [0.75f32.to_bits(); 4]);
        // Exercise both halves, including the second depth test.
        scene.tex(9).fill(gpu, |_, _| [0xaaaa]);
        scene.tex(11).fill(gpu, |_, _| [0]);
        scene
    }

    fn tex(&self, i: usize) -> &Image {
        &self.images[i - 2]
    }

    fn pipeline(&self, code: &[u8]) -> ID3D12PipelineState {
        let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: ManuallyDrop::new(Some(self.signature.clone())),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        // SAFETY: the code and root signature outlive pipeline creation.
        unsafe {
            let made = self.gpu.device.CreateComputePipelineState(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            made.unwrap()
        }
    }

    fn bind(&self, list: &ID3D12GraphicsCommandList7, pipeline: &ID3D12PipelineState) {
        // SAFETY: descriptors and parameters match root(), and the resources
        // remain owned by this scene until completion on the same queue.
        unsafe {
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&self.signature);
            list.SetPipelineState(pipeline);
            list.SetComputeRoot32BitConstants(0, 8, [0u32; 8].as_ptr().cast(), 0);
            for (i, b) in self.buffers.iter().enumerate() {
                if i < 2 {
                    list.SetComputeRootConstantBufferView(i as u32 + 1, b.GetGPUVirtualAddress());
                } else {
                    list.SetComputeRootShaderResourceView(i as u32 + 1, b.GetGPUVirtualAddress());
                }
            }
            list.SetComputeRootDescriptorTable(8, self.heap.GetGPUDescriptorHandleForHeapStart());
        }
    }

    fn read(&self, pipeline: &ID3D12PipelineState) -> Vec<u8> {
        let output = self.tex(12);
        let pitch = self.size[0] * output.words as u32 * 4;
        assert_eq!(pitch % 256, 0);
        if output.words == 2 {
            output.fill(self.gpu, |_, _| [0x3400_3400; 2]); // four halves equal to 0.25
        } else {
            output.fill(self.gpu, |_, _| [0.25f32.to_bits(); 4]);
        }
        self.gpu.run(|list| {
            self.bind(list, pipeline);
            // SAFETY: each group covers an 8x8 tile.
            unsafe { list.Dispatch(self.size[0] / 8, self.size[1] / 8, 1) };
        });
        let n = u64::from(pitch) * u64::from(self.size[1]);
        let b = committed(&self.gpu.device, D3D12_HEAP_TYPE_DEFAULT, n, D3D12_RESOURCE_FLAG_NONE);
        self.gpu.copy_rows(&output.texture, &b, output.format, self.size, pitch, false);
        self.gpu.read_buffer(&b, 0, n)
    }

    fn draw(&self, pipeline: &ID3D12PipelineState) -> Vec<Colour> {
        assert_eq!(self.tex(12).words, 4);
        self.read(pipeline).chunks_exact(16).map(|pixel| {
            std::array::from_fn(|i| f32::from_le_bytes(pixel[i * 4..][..4].try_into().unwrap()))
        }).collect()
    }
}

// All pixels and all four channels, including alpha and the four screen edges.
fn difference(a: &[Colour], b: &[Colour]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().flatten().zip(b.iter().flatten()).fold(0.0f32, |m, (x, y)| {
        assert!(x.is_finite() && y.is_finite());
        m.max((x - y).abs())
    })
}

fn bits(colour: Colour) -> [u32; 4] {
    colour.map(f32::to_bits)
}

#[test]
#[ignore = "synthetic Direct3D 12 readback, requires permission, a closed game and DXC"]
fn fog_reconstruction() {
    const W: u32 = 128;
    const H: u32 = 64;
    let gpu = Gpu::get().expect("Direct3D 12");
    let s = Scene::new(&gpu, [W, H], false);
    let plain = compile(&[]);
    let reference = compile(&["IMPROVED_FOG=1", "FOG_FORCE_FULL=1"]);
    let old = s.pipeline(&plain);
    let new = s.pipeline(FOG_LIGHT);
    let full = s.pipeline(&reference);
    let draw = |pipeline| s.draw(pipeline);
    let light = |f: &dyn Fn(u32, u32) -> f32| s.tex(3).fill(&gpu, |x, y| bits([f(x, y); 4]));
    let depth = |z: &dyn Fn(f32) -> f32| {
        s.tex(4).fill(&gpu, |x, _| [z(x as f32 + 0.5).to_bits()]);
        s.tex(10).fill(&gpu, |x, _| [(1.0 - 5.0 / z((x as f32 + 0.5) * 0.5)).to_bits()]);
    };
    let red = |v: &Colour| (v[0] - 0.125) / 0.9375; // remove background transmission and exposure
    let clear = || s.tex(2).fill(&gpu, |_, _| bits([0.5, 0.5, 0.5, 1.0]));
    let same = || assert!(difference(&draw(&old), &draw(&new)) < 0.00001);
    clear();
    depth(&|_| 10.0);
    light(&|_, _| 1.0);
    same();

    // Move the newly lit quarter to each position in a 2x2 block. Only the
    // interior has all neighbours. At the outer rim both paths clamp.
    for phase in 0..4 {
        let pattern = |x: u32, y: u32| if (x & 1) + 2 * (y & 1) == phase { 2.5 } else { 0.5 };
        light(&pattern);
        let (a, b, reference) = (draw(&old), draw(&new), draw(&full));
        let error = |frame: &[Colour], margin| {
            let mut worst = 0.0f32;
            for y in margin..H - margin {
                for x in margin..W - margin {
                    worst = worst.max((red(&frame[(y * W + x) as usize]) - 1.0).abs());
                }
            }
            worst
        };
        // Compare Current's actual packed light. Keep transmission constant
        // across all three composites so it contributes no quantization bias.
        let current = Current::new(&gpu, [W / 2, H / 2], pattern, |_, _| 10.0);
        gpu.run(|list| current.run(&gpu, list));
        let filtered = current.light(&gpu);
        light(&|x, y| unpack(filtered[y as usize][x as usize]));
        let c = draw(&old);
        // Leave room for both rounds of Current plus the old jitter.
        let [off, current, improved] = [&a, &c, &b].map(|f| error(f, 12));
        println!("phase {phase}, error Off={off} Current={current} Improved={improved}, nine/full {}", difference(&b, &reference));
        assert!(current < off && off > 0.25 && error(&b, 6) < 0.005);
        assert!(difference(&b, &reference) < 0.006);
    }

    // Move a sharp edge through a full-history beam, independent of any
    // silhouette. Compare the 10%-90% transition in output pixels.
    for start in [30, 31, 32, 33] {
        let beam = |x: u32, _: u32| if x < start { 0.5 } else { 2.5 };
        light(&beam);
        let b = draw(&new);
        assert!(difference(&b, &draw(&full)) < 0.004);
        let current = Current::new(&gpu, [W / 2, H / 2], beam, |_, _| 10.0);
        gpu.run(|list| current.run(&gpu, list));
        let filtered = current.light(&gpu);
        light(&|x, y| unpack(filtered[y as usize][x as usize]));
        let width = |image: &[Colour]| image.iter().map(red).filter(|v| (0.7..2.3).contains(v)).count() as f32 / H as f32;
        let (a, b) = (width(&draw(&old)), width(&b));
        println!("beam at {start}, transition in pixels Current={a} Improved={b}");
        assert!(b > 0.0 && b < a);
    }

    // Move one fog texel per frame through all sixteen noise phases.
    // Compare the same positions relative to the light, in all rows.
    let mut previous: Option<Vec<Colour>> = None;
    let mut movement = 0.0f32;
    for frame in 0u32..16 {
        gpu.write_buffer(&s.buffers[5], 1520, &frame.to_le_bytes());
        let start = 20 + frame;
        light(&|x, _| if x < start { 0.5 } else { 2.5 });
        let pixels = draw(&new);
        let centre = (2 * start) as usize;
        let profile = pixels.chunks_exact(W as usize).flat_map(|row| row[centre-12..centre+12].iter().copied()).collect::<Vec<_>>();
        if let Some(last) = &previous {
            movement = movement.max(difference(last, &profile));
        }
        previous = Some(profile);
    }
    println!("aligned moving beam, maximum change {movement}");
    assert!(movement < 0.001);
    gpu.write_buffer(&s.buffers[5], 1520, &5u32.to_le_bytes());

    // Both sides of a silhouette. Even the last pixel before the edge must
    // stay dark. The sloped light should meet the edge without a bright line.
    depth(&|x| if x < 32.0 { 10.0 } else { 30.0 });
    light(&|x, _| if x < 32 { 0.25 } else { 16.0 });
    for (i, v) in draw(&new).iter().enumerate() {
        let want = if i % (W as usize) < 64 { 0.25 } else { 16.0 };
        assert!((red(v) - want).abs() < 0.0001, "crossed a depth edge at {i}");
    }
    light(&|x, _| 1.0 + 0.02 * (x as f32 + 0.5));
    let frame = draw(&new);
    for x in 60..68 {
        let want = 1.0 + 0.02 * (x as f32 + 0.5) / 2.0;
        assert!((red(&frame[x]) - want).abs() < 0.01, "edge line at {x}: {} vs {want}", red(&frame[x]));
    }

    // Current's close silhouette case. Double both distances to keep
    // the foreground away from this fixture's sky marker at depth 5.
    for back in [5.15, 5.2, 5.4, 6.0, 8.0] {
        depth(&|x| if x < 32.0 { 2.0 * back } else { 10.0 });
        light(&|x, _| if x < 32 { 4.0 } else { 0.01 });
        let frame = draw(&new);
        println!("depth step {back} to 5, edge {:.6} {:.6}", red(&frame[63]), red(&frame[64]));
        for (i, value) in frame.iter().enumerate() {
            let want = if i % (W as usize) < 64 { 4.0 } else { 0.01 };
            assert!((red(value) - want).abs() < 0.0001, "beam leak at {i}, depth {back}");
        }
        light(&|_, _| 0.0);
        s.tex(2).fill(&gpu, |x, _| bits([if x < 32 { 0.75 } else { 0.25 }, 0.5, 0.5, 1.0]));
        let t = draw(&new);
        assert!((t[63][0] * 4.0 - 0.75).abs() < 0.0001 && (t[64][0] * 4.0 - 0.25).abs() < 0.0001);
        clear();
    }

    // Only five depth matches on a one-texel pole. Each bright row is
    // genuine new light, even when just two of them enter the window.
    for wide in 1..=3 {
        depth(&|x| if (30.0..30.0 + wide as f32).contains(&x) { 10.0 } else { 40.0 });
        for dim in [0.004, 0.01, 0.1, 0.5] {
            light(&|_, y| if y & 1 == 0 { 2.0 } else { dim });
            let pole = draw(&new);
            let want = (2.0 + dim) * 0.5;
            for y in 6..H - 6 {
                for x in 60..60 + 2 * wide {
                    let got = red(&pole[(y * W + x) as usize]);
                    assert!((got - want).abs() < 0.0001, "pole {wide}, dim {dim}, ({x},{y}): {got} vs {want}");
                }
            }
        }
    }

    // Perspective slope. The light is affine over a surface whose inverse
    // depth changes each pixel. The quick read agrees even on the boundary.
    depth(&|x| 5.0 / (0.7 - x * 0.006));
    light(&|x, _| 1.0 + 0.02 * (x as f32 + 0.5));
    let ramp = draw(&new);
    assert!(difference(&ramp, &draw(&full)) < 0.001);
    for x in 6..W as usize - 6 {
        let want = 1.0 + 0.01 * (x as f32 + 0.5);
        assert!((red(&ramp[x]) - want).abs() < 0.001);
    }

    depth(&|_| 10.0);
    // Sweep one glaring texel through the depth cutoff in 0.05% steps.
    // It must fade out, including where its fit falls below 0.1.
    let spot = |x, y| (x, y) == (30, 15);
    light(&|x, y| if spot(x, y) { 60000.0 } else { 1.0 });
    let mut last = 1.313;
    for step in 0..=42 {
        let offset = step as f32 * 0.0005;
        s.tex(4).fill(&gpu, |x, y| [(if spot(x, y) { 10.0 * (1.0 + offset) } else { 10.0 }).to_bits()]);
        let frame = draw(&new);
        assert!(frame.iter().all(|v| red(v) >= 0.9999));
        let peak = frame.iter().map(red).fold(0.0f32, f32::max);
        assert!(peak <= last + 0.0001, "glare at {offset}: {last} -> {peak}");
        if (36..=39).contains(&step) {
            println!("glare at {offset}: {peak}");
            assert!(peak > 1.0 && peak < 1.04);
        }
        last = peak;
    }
    assert!((last - 1.0).abs() < 0.0001);

    depth(&|_| 10.0);
    // A highlight can be six times the background after bilinear
    // interpolation even though a single contributor is much brighter.
    for glare in [6.0, 7.0, 9.0, 15.0, 20.0, 40.0, 125.0, 130.0] {
        light(&|x, y| if (x, y) == (29, 15) { glare } else { 1.0 });
        let a = draw(&new);
        let b = draw(&full);
        let peak = a.iter().map(red).fold(0.0f32, f32::max);
        println!("glare {glare}, max {peak}, nine/full {}", difference(&a, &b));
        assert!(peak <= 1.313 && difference(&a, &b) < 0.003);
    }
    for count in 1..=2 {
        light(&|x, y| if y == 16 && (30..30 + count).contains(&x) { 60000.0 } else { 1.0 });
        let peak = |a: &[Colour]| a.iter().map(red).fold(0.0f32, f32::max);
        let (a, b) = (draw(&old), draw(&new));
        println!("{count} glaring samples, peak {} -> {}", peak(&a), peak(&b));
        assert!(peak(&a) > 1000.0 && peak(&b) <= 1.626);
        assert!(difference(&b, &draw(&full)) < 0.0001);
    }
    s.tex(3).fill(&gpu, |x, y| if (x, y) == (24, 19) { bits([f32::NAN, f32::INFINITY, -1.0, 0.0]) } else { bits([1.0; 4]) });
    s.tex(4).fill(&gpu, |x, y| [if (x, y) == (10, 8) { f32::NAN } else { 10.0f32 }.to_bits()]);
    let finite = draw(&new);
    assert!(finite.iter().flatten().all(|v| v.is_finite() && (0.1..1.1).contains(v)));

    // Incomplete history retains the old jitter of transmission. A complete
    // history reconstructs it with position weights. No in-scatter this time.
    depth(&|_| 10.0);
    light(&|_, _| 0.0);
    for alpha in [0.0, 2.0 / 3.0, 1.0] {
        s.tex(2).fill(&gpu, |x, _| bits([(x & 1) as f32, 0.5, 0.5, alpha]));
        if alpha < 1.0 {
            same();
        } else {
            let b = draw(&new);
            assert!(difference(&draw(&old), &b) > 0.01);
            for x in 2..W as usize - 2 {
                let expected = if matches!(x % 4, 1 | 0) { 0.25 } else { 0.75 };
                assert!((4.0 * b[x][0] - expected).abs() < 0.0011);
            }
        }
    }

    // Whole sky, far surface, volume fallback, and a nearer second depth.
    s.tex(3).fill(&gpu, |x, y| bits([0.2 * (x % 7) as f32, 0.1 * (y % 9) as f32, 0.75, 1.0]));
    for (d, z) in [(0.0f32, 10.0f32), (0.999, 2000.0), (0.5, 80.0)] {
        s.tex(10).fill(&gpu, |_, _| [d.to_bits()]);
        s.tex(4).fill(&gpu, |_, _| [z.to_bits()]);
        let (a, b) = (draw(&old), draw(&new));
        assert!(a.iter().all(|p| p.iter().all(|c| c.is_finite())));
        assert!(a.iter().any(|p| p[0] != 0.25), "empty control at {d}");
        assert!(a.iter().zip(&b).all(|(&l, &r)| bits(l) == bits(r)), "changed sky or fallback at {d}");
    }
    // Also hit the sky sphere. With dy = -1 the first intersection is
    // at distance 1 instead of the miss distance 10 in the case above.
    gpu.write_buffer(&s.buffers[2], 48, &(-1.0f32).to_le_bytes());
    s.tex(10).fill(&gpu, |_, _| [0]);
    s.tex(4).fill(&gpu, |_, _| [1.0f32.to_bits()]);
    let (a, b) = (draw(&old), draw(&new));
    assert!(a.iter().any(|p| p[0] != a[0][0]), "sky control must contain structure");
    assert!(a.iter().zip(&b).all(|(&l, &r)| bits(l) == bits(r)), "changed sky on a sphere hit");
    gpu.write_buffer(&s.buffers[2], 48, &0u32.to_le_bytes());

    // Sky can share a wave with geometry. Exercise the two paths together.
    s.tex(4).fill(&gpu, |_, _| [10.0f32.to_bits()]);
    s.tex(10).fill(&gpu, |x, _| [if x % 8 < 3 { 0.0f32 } else { 0.5 }.to_bits()]);
    let (a, b) = (draw(&old), draw(&new));
    assert!(difference(&a, &b) > 0.1);
    for i in (0..a.len()).filter(|i| i % 8 < 3) {
        assert_eq!(bits(a[i]), bits(b[i]), "sky in a mixed wave {i}");
    }
    depth(&|_| 10.0);
    s.tex(11).fill(&gpu, |_, _| [0.99f32.to_bits()]);
    for row in draw(&new).chunks_exact(W as usize).skip(1).step_by(2) {
        assert!(row.iter().all(|&pixel| pixel == [0.25; 4]));
    }

    // Repeat with R9G9B9E5 light, R10G10B10A2 transmission and a half-float
    // target. Compare every channel in units of the last representable bit.
    let packed = Scene::new(&gpu, [W, H], true);
    let [original, improved, reference] = [plain.as_slice(), FOG_LIGHT, reference.as_slice()].map(|code| packed.pipeline(code));
    packed.tex(2).fill(&gpu, |_, _| [0xe0080200]);
    packed.tex(4).fill(&gpu, |_, _| [10.0f32.to_bits()]);
    packed.tex(10).fill(&gpu, |_, _| [0.5f32.to_bits()]);
    packed.tex(3).fill(&gpu, |_, _| [pack_light(1.0)]);
    assert_eq!(packed.read(&original), packed.read(&improved));
    let word = |v: &[u8]| u16::from_le_bytes([v[0], v[1]]);
    for phase in 0..4 {
        packed.tex(3).fill(&gpu, |x, y| [pack_light(if (x & 1) + 2 * (y & 1) == phase { 2.5 } else { 0.5 })]);
        let (fast, full) = (packed.read(&improved), packed.read(&reference));
        let max = fast.chunks_exact(2).zip(full.chunks_exact(2)).map(|(u, v)| word(u).abs_diff(word(v))).max().unwrap();
        println!("packed phase {phase}, nine/full {max} half-float steps");
        assert!(max <= 4);
        for (i, pixel) in fast.chunks_exact(8).enumerate() {
            let (x, y) = (i as u32 % W, i as u32 / W);
            if (6..W - 6).contains(&x) && (6..H - 6).contains(&y) {
                // (0.25 * 512/1023) + 0.9375, rounded to half precision.
                assert!(word(pixel).abs_diff(0x3c40) <= 2);
            }
        }
    }
    packed.tex(10).fill(&gpu, |_, _| [0]);
    assert_eq!(packed.read(&original), packed.read(&improved), "packed sky");
    super::super::smooth::tests::clean(&gpu);
}

// GPU queue timestamps. Upload, compilation, readback and the CPU waits fall
// outside the interval. A UAV barrier separates writes to the same target.
fn time(gpu: &Gpu, draw: impl Fn(&ID3D12GraphicsCommandList7)) -> f64 {
    // Current records four passes per iteration. Stay below its 64 sets
    // of descriptors until gpu.run has waited for the fence.
    const N: u32 = 12;
    let mut marks: Option<ID3D12QueryHeap> = None;
    let data = committed(&gpu.device, D3D12_HEAP_TYPE_READBACK, 16, D3D12_RESOURCE_FLAG_NONE);
    // SAFETY: the heap has two slots and data holds both u64 results.
    // gpu.run waits on its fence before we map or release either object.
    unsafe {
        gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut marks).unwrap();
        let marks = marks.unwrap();
        gpu.run(|list| {
            list.EndQuery(&marks, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            for _ in 0..N {
                draw(list);
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }]);
            }
            list.EndQuery(&marks, D3D12_QUERY_TYPE_TIMESTAMP, 1);
            list.ResolveQueryData(&marks, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &data, 0);
        });
        let mut p = std::ptr::null_mut();
        data.Map(0, None, Some(&mut p)).unwrap();
        let [from, to] = *p.cast::<[u64; 2]>();
        data.Unmap(0, None);
        assert!(to > from);
        1000.0 * (to - from) as f64 / gpu.queue.GetTimestampFrequency().unwrap() as f64 / f64::from(N)
    }
}

#[test]
#[ignore = "synthetic Direct3D 12 timing up to 4K, requires permission, a closed game and DXC"]
fn fog_time() {
    let gpu = Gpu::get().expect("Direct3D 12");
    // SAFETY: query the actual adapter used by this test.
    unsafe {
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory4};
        let factory: IDXGIFactory4 = CreateDXGIFactory1().unwrap();
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(gpu.device.GetAdapterLuid()).unwrap();
        let name = adapter.GetDesc1().unwrap().Description;
        println!("GPU {}", String::from_utf16_lossy(&name).trim_end_matches(char::from(0)));
    }
    let old = compile(&[]);
    for size in [[1920, 1080], [1920, 1088], [2560, 1440], [3840, 2160]] {
        let s = Scene::new(&gpu, size, true);
        let pipelines = [s.pipeline(&old), s.pipeline(FOG_LIGHT)];
        // R10G10B10A2, R9G9B9E5 and a half-float composite target.
        s.tex(2).fill(&gpu, |_, _| [0xe0080200]);
        s.tex(3).fill(&gpu, |x, y| {
            let m = if (x | y) & 1 == 0 { 320 } else { 128 };
            [(16 << 27) | (m << 18) | (m << 9) | m]
        });
        s.tex(12).fill(&gpu, |_, _| [0; 2]);
        for edges in [false, true] {
            let z = |x: u32, y: u32| if edges && ((x / 5) ^ (y / 7)) & 1 != 0 { 30.0f32 } else { 10.0 };
            s.tex(4).fill(&gpu, |x, y| [z(x, y).to_bits()]);
            s.tex(10).fill(&gpu, |x, y| [(1.0 - 5.0 / z(x / 2, y / 2)).to_bits()]);
            let current = Current::new(&gpu, size.map(|s| s / 2), |x, y| if (x | y) & 1 == 0 { 1.25 } else { 0.5 }, z);
            let mut ms = [Vec::new(), Vec::new(), Vec::new()];
            for round in 0..11 {
                for i in (0..3).map(|i| (i + round) % 3) {
                    let elapsed = time(&gpu, |list| {
                        if i == 2 {
                            current.run(&gpu, list);
                            return;
                        }
                        s.bind(list, &pipelines[i]);
                        // SAFETY: each group covers an 8x8 tile.
                        unsafe { list.Dispatch(size[0] / 8, size[1] / 8, 1) };
                    });
                    if round >= 2 {
                        ms[i].push(elapsed);
                    }
                }
            }
            let [a, b, extra] = ms.map(|mut v| { v.sort_by(f64::total_cmp); v[4] });
            println!("{size:?} edges={edges} old={a:.4} improved={b:.4} rounds={extra:.4} ms, delta vs old={:.4}, vs old+rounds={:.4}", b - a, b - a - extra);
        }
    }
    super::super::smooth::tests::clean(&gpu);
}

#[test]
#[ignore = "isolated Direct3D 12 pipeline cache, requires permission, a closed game and DXC"]
fn fog_pipelines() {
    use std::sync::Arc;
    use std::time::Duration;
    use super::super::{broken::Broken, compiled::{self, Compiled}, pipelines::{Missing, Pipelines, Scan}};

    let gpu = Gpu::get().expect("Direct3D 12");
    let old = compile(&[]);
    let dir = compiled::tests::folder("fog-pipelines");
    let head = compiled::card(&gpu.device).unwrap();
    let open_in = |dir: &std::path::Path, mode, threads| {
        smooth::begin(mode);
        let pack = Arc::new(fixture(&old, true, true, true));
        smooth::announce(&pack);
        let cache = Compiled::open(dir, head).unwrap();
        Pipelines::with(&gpu.device, pack, threads, Some(cache)).unwrap()
    };
    let [fog, other] = [super::FOG, 7].map(|hash| Pipeline::compute(hash, 0));
    // A temporary shortage must not leave a persistent alternate, even
    // after a successful retry, closing the cache and reopening it.
    let short = compiled::tests::folder("fog-shortage");
    super::super::pipelines::tests::fog_shortage(open_in(&short, "2", 0), &fog);
    {
        let p = open_in(&short, "2", 1);
        assert_eq!(p.missing(&fog, false).unwrap().0, Missing::Nothing);
        assert!(p.get(&fog, false).wait(Duration::from_secs(20)).is_some());
        assert_eq!(smooth::choice(), "2");
    }

    let open = |mode, threads| open_in(&dir, mode, threads);
    let mut names = vec![];
    for (mode, wanted) in [("1", [true, true]), ("0", [false, false]), ("2", [true, false]), ("1", [false, false])] {
        let mut pipelines = open(mode, 0);
        let scan = Scan::default();
        for (p, missing) in [&fog, &other].into_iter().zip(wanted) {
            let (what, key) = pipelines.missing(p, false).unwrap();
            assert_eq!(what, if missing { Missing::Whole } else { Missing::Nothing });
            let job = scan.check(&pipelines, p, false).unwrap();
            assert_eq!(job.as_ref().map(|j| j.name), missing.then_some(key));
            if let Some(job) = job {
                assert!(job.keep(&pipelines, p, false).unwrap());
            }
            assert_eq!(pipelines.missing(p, false).unwrap().0, Missing::Nothing);
            names.push(key);
        }
        assert!(pipelines.finish_writes());
        println!("mode {mode}: new pipelines {wanted:?}");
    }
    assert!(names.iter().skip(1).step_by(2).all(|&n| n == names[1]));
    assert!(names[0] == names[2] && names[0] == names[6] && names[0] != names[4]);

    super::super::pipelines::tests::fog_recreated(&open("2", 0), &fog);

    // Simulate refusal via the renderer's real local skip list. Never give
    // the driver invalid bytecode. The original must be usable on retry
    // and the next time when the alternate is already in the cache.
    for (trial, expected) in ["2", "1", "1", "0"].into_iter().enumerate() {
        let mut p = open("2", 1);
        if trial == 1 {
            let broken = Broken::open(&dir, &head);
            broken.add(names[4], "synthetic refusal");
            p = p.without(Some(broken));
        }
        if trial == 3 {
            smooth::ask_fog("0");
            assert!(smooth::pending("0"));
        }
        let made = p.get(&fog, false);
        assert!(made.wait(Duration::from_secs(20)).is_some(), "{:?}", made.failed());
        assert_eq!(smooth::choice(), expected);
        assert!(!smooth::pending(expected));
    }
    let broken = Broken::open(&dir, &head);
    broken.add(names[0], "ordinary shader also refused");
    let pipelines = open("2", 1).without(Some(broken));
    let made = pipelines.get(&fog, false);
    assert!(made.wait(Duration::from_secs(20)).is_none() && made.failed().is_some(), "must respect both skip lists");
    super::super::smooth::tests::clean(&gpu);
}
