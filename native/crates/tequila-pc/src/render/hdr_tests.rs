//! The game's programs with the new RenoDX in them, beside the usual ones, on the same made-up inputs. They are the game's: a pack made from its files
//! (`TEQUILA_RENO4_TEST_PACK`). `TEQUILA_WARP=1`: on the software device.
use std::collections::BTreeMap;
use std::mem::{ManuallyDrop, transmute_copy};

use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;

use super::super::desc::Stage;
use super::super::hdr_hooks;
use super::super::pack::Pack;
use super::super::pipelines::tests::{chosen_device, compiled};
use super::super::plan::{Plan, Source, StagePlan, TableView, WordsAt};
use super::super::rootsig;
use super::super::testgpu::{Gpu, committed};
use super::*;

/// What puts the picture together, for an upscaled one and for one that is not; both hand-written in the usual form.
const COMPOSITES: [u64; 2] = [0x7c64_9c42_2f62_08e4, 0x6318_f669_e4f1_7d65];
/// The histograms of the local exposure, hand-written too.
const GRID: u64 = 0xfd46_5200_3220_8bed;
const TEXEL: u32 = 8;
const NOTHING: [f32; 4] = [0.0; 4];

fn test_pack(new: bool) -> Option<Pack> {
    let Some(path) = std::env::var_os("TEQUILA_RENO4_TEST_PACK") else {
        eprintln!("skipped: no pack (TEQUILA_RENO4_TEST_PACK)");
        return None;
    };
    let pack = Pack::open(std::path::Path::new(&path)).unwrap().with_reno4(new);
    assert_eq!(pack.has_reno4(), new, "the pack has no form 87 of both LUT programs");
    Some(pack)
}

/// To sixteen bits, nearest; NaN and the infinities stay.
fn half(v: f32) -> u16 {
    let sign = ((v.to_bits() >> 16) & 0x8000) as u16;
    let a = v.abs();
    sign | if a.is_nan() {
        0x7e00
    } else if a >= 65520.0 {
        0x7c00
    } else if a < 6.103_515_6e-5 {
        (a * 16_777_216.0).round() as u16
    } else {
        let up = f32::from_bits(a.to_bits() + 0x1000);
        ((up.to_bits() >> 13) - (112 << 10)) as u16
    }
}

fn unhalf(h: u16) -> f32 {
    let (e, m) = (i32::from(h >> 10 & 31), f32::from(h & 1023) / 1024.0);
    let v = match e {
        0 => m * 2f32.powi(-14),
        31 if m == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + m) * 2f32.powi(e - 15),
    };
    if h >> 15 == 1 { -v } else { v }
}

/// A texture of four halves a texel, with its shape as the binding data numbers them.
struct Picture {
    shape: u8,
    resource: ID3D12Resource,
}

struct Bench {
    gpu: Gpu,
    pictures: BTreeMap<(u8, u32), Picture>,
    /// Constants and raw buffers.
    bytes: BTreeMap<(u8, u32), ID3D12Resource>,
    /// Typed buffers of four floats.
    typed: BTreeMap<(u8, u32), ID3D12Resource>,
    out: Option<ID3D12Resource>,
    heap: ID3D12DescriptorHeap,
    /// Samplers for the programs that name one by its number: all are the same.
    samplers: ID3D12DescriptorHeap,
    layer: ID3D12Resource,
    /// For programs that find their views by the words of a table ([`Bench::by_words`]): the words, and what all of its records but the output are.
    named: Option<[ID3D12Resource; 2]>,
}

/// Where in the bench's heap the views are that a program finds by itself: the four of every signature, the records, the output.
const SYSTEM: u32 = 240;
const RECORDS: u32 = 244;
const OUTPUT: u32 = 245;

fn upload(gpu: &Gpu, bytes: &[u8]) -> ID3D12Resource {
    let to = committed(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, (bytes.len() as u64).next_multiple_of(256), D3D12_RESOURCE_FLAG_NONE);
    refill(&to, bytes);
    to
}

fn refill(to: &ID3D12Resource, bytes: &[u8]) {
    let mut p = std::ptr::null_mut();
    // SAFETY: upload memory at least this long, which no running list reads.
    unsafe {
        to.Map(0, None, Some(&mut p)).unwrap();
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast(), bytes.len());
        to.Unmap(0, None);
    }
}

fn floats(all: &[f32]) -> Vec<u8> {
    all.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn made(gpu: &Gpu, dimension: D3D12_RESOURCE_DIMENSION, [w, h, d]: [u32; 3], format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: dimension,
        Width: w.into(),
        Height: h,
        DepthOrArraySize: d as u16,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    // SAFETY: a plain creation.
    unsafe { gpu.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.unwrap();
    made.unwrap()
}

fn turn(l: &ID3D12GraphicsCommandList7, of: &ID3D12Resource, from: D3D12_RESOURCE_STATES, to: D3D12_RESOURCE_STATES) {
    let change = D3D12_RESOURCE_TRANSITION_BARRIER {
        // SAFETY: a borrowed pointer nobody releases.
        pResource: unsafe { transmute_copy(of) },
        Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
        StateBefore: from,
        StateAfter: to,
    };
    let barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 { Transition: ManuallyDrop::new(change) },
    };
    // SAFETY: an open list, and a resource that outlives it.
    unsafe { l.ResourceBarrier(&[barrier]) };
}

fn rows(format: DXGI_FORMAT, [w, h, d]: [u32; 3], texel: u32, at: u64) -> D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
    D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
        Offset: at,
        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: w, Height: h, Depth: d, RowPitch: (w * texel).next_multiple_of(256) },
    }
}

fn placed(of: &ID3D12Resource, rows: D3D12_PLACED_SUBRESOURCE_FOOTPRINT) -> D3D12_TEXTURE_COPY_LOCATION {
    // SAFETY: a borrowed pointer nobody releases.
    D3D12_TEXTURE_COPY_LOCATION { pResource: unsafe { transmute_copy(of) }, Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: rows } }
}

fn part(of: &ID3D12Resource, n: u32) -> D3D12_TEXTURE_COPY_LOCATION {
    // SAFETY: a borrowed pointer nobody releases.
    D3D12_TEXTURE_COPY_LOCATION { pResource: unsafe { transmute_copy(of) }, Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: n } }
}

impl Bench {
    fn new() -> Bench {
        let device = chosen_device(false);
        // SAFETY: plain creations.
        let (queue, heap) = unsafe {
            (
                device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap(),
                device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                        NumDescriptors: 256,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        ..Default::default()
                    })
                    .unwrap(),
            )
        };
        const SAMPLERS: u32 = 2048;
        // SAFETY: a plain creation, and samplers in all of its places.
        let samplers = unsafe {
            let kind = D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER;
            let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: SAMPLERS, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, ..Default::default() };
            let samplers: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&desc).unwrap();
            let clamp = D3D12_TEXTURE_ADDRESS_MODE_CLAMP;
            let linear = D3D12_SAMPLER_DESC { Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR, AddressU: clamp, AddressV: clamp, AddressW: clamp, MaxLOD: 16.0, ..Default::default() };
            for n in 0..SAMPLERS {
                let to = samplers.GetCPUDescriptorHandleForHeapStart().ptr + (n * device.GetDescriptorHandleIncrementSize(kind)) as usize;
                device.CreateSampler(&linear, D3D12_CPU_DESCRIPTOR_HANDLE { ptr: to });
            }
            samplers
        };
        let gpu = Gpu { device, queue };
        let layer = upload(&gpu, &[0; 256]);
        Bench { gpu, pictures: BTreeMap::new(), bytes: BTreeMap::new(), typed: BTreeMap::new(), out: None, heap, samplers, layer, named: None }
    }

    /// `shape`: 1, 2, 4 for so many dimensions (4: three), 7 for an array of two.
    fn picture(&mut self, at: (u8, u32), shape: u8, size: [u32; 3], texel: impl Fn(u32, u32, u32) -> [f32; 4]) {
        let [w, h, d] = size;
        let dimension = match shape {
            1 => D3D12_RESOURCE_DIMENSION_TEXTURE1D,
            2 | 7 => D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            4 => D3D12_RESOURCE_DIMENSION_TEXTURE3D,
            _ => panic!("shape {shape}"),
        };
        let format = DXGI_FORMAT_R16G16B16A16_FLOAT;
        let to = made(&self.gpu, dimension, size, format, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST);
        let pitch = (w * TEXEL).next_multiple_of(256) as usize;
        let mut bytes = vec![0u8; pitch * (h * d) as usize];
        for (n, row) in bytes.chunks_mut(pitch).enumerate() {
            let (y, z) = (n as u32 % h, n as u32 / h);
            for x in 0..w {
                let t: Vec<u8> = texel(x, y, z).iter().flat_map(|&v| half(v).to_le_bytes()).collect();
                row[(x * TEXEL) as usize..][..TEXEL as usize].copy_from_slice(&t);
            }
        }
        let from = upload(&self.gpu, &bytes);
        self.gpu.run(|l| {
            let (parts, depth) = if shape == 7 { (d, 1) } else { (1, d) };
            for n in 0..parts {
                let of = rows(format, [w, h, depth], TEXEL, u64::from(n) * (pitch as u64) * u64::from(h));
                // SAFETY: rows inside the buffer, which lives until the list has run.
                unsafe { l.CopyTextureRegion(&part(&to, n), 0, 0, 0, &placed(&from, of), None) };
            }
            turn(l, &to, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE);
        });
        self.pictures.insert(at, Picture { shape, resource: to });
    }

    /// Everything the plan asks for, onto an open list. `first`: where its descriptors go in the heap; the end of them.
    fn bind(&self, l: &ID3D12GraphicsCommandList7, plan: &Plan, of: &StagePlan, mut first: u32) -> u32 {
        let compute = of.stage == Stage::Compute;
        let address = |at: (u8, u32)| {
            let of = self.bytes.get(&at).unwrap_or_else(|| panic!("nothing for the buffer at {at:?}"));
            // SAFETY: a live buffer.
            unsafe { of.GetGPUVirtualAddress() }
        };
        assert!(plan.system.is_none() || self.named.is_some());
        assert!(of.structures.is_empty() && of.samplers.is_empty());
        assert!(of.root_cbvs.is_empty() && of.root_srvs.is_empty() && of.root_uavs.is_empty());
        // SAFETY: an open list whose signature is the plan's; all that is bound lives as long as the bench.
        unsafe {
            if let Some(words) = &of.words {
                // (Every buffer begins at a multiple of 16: no shifts. Nobody looks into a table by its word: there is no shared view.)
                assert!(words.from.iter().all(|w| matches!(w.1, Source::Table { .. } | Source::Zero | Source::RawShifts)), "{:?}", words.from);
                let WordsAt::Constants { param } = words.at else { panic!("words behind an address") };
                let none = vec![0u32; words.count as usize];
                if compute { l.SetComputeRoot32BitConstants(param, words.count, none.as_ptr().cast(), 0) } else { l.SetGraphicsRoot32BitConstants(param, words.count, none.as_ptr().cast(), 0) }
            }
            let constants = of.cbvs.iter().map(|c| (c.param, address((c.slot, c.entry)))).chain(plan.reno4.map(|param| (param, self.layer.GetGPUVirtualAddress())));
            for (param, at) in constants {
                if compute { l.SetComputeRootConstantBufferView(param, at) } else { l.SetGraphicsRootConstantBufferView(param, at) }
            }
            for s in &of.raw_srvs {
                let at = address((s.slot, s.entry));
                if compute { l.SetComputeRootShaderResourceView(s.param, at) } else { l.SetGraphicsRootShaderResourceView(s.param, at) }
            }
            let step = self.gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            if let Some(param) = plan.system {
                let at = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.heap.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(SYSTEM * step) };
                if compute { l.SetComputeRootDescriptorTable(param, at) } else { l.SetGraphicsRootDescriptorTable(param, at) }
            }
            let place = |n: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.heap.GetCPUDescriptorHandleForHeapStart().ptr + (n * step) as usize };
            for (run, written) in of.srvs.iter().map(|r| (r, false)).chain(of.uavs.iter().map(|r| (r, true))) {
                for (n, view) in &run.views {
                    if written { self.target(place(first + n)) } else { self.view(view, place(first + n)) }
                }
                let at = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.heap.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(first * step) };
                if compute { l.SetComputeRootDescriptorTable(run.param, at) } else { l.SetGraphicsRootDescriptorTable(run.param, at) }
                first += run.count;
            }
        }
        first
    }

    /// The table a program looks into by its words: every entry names `records`, but `output` the texture that is written.
    fn by_words(&mut self, records: &[u8], output: u32) {
        let mut words = [RECORDS; 256];
        words[output as usize] = OUTPUT;
        let words = upload(&self.gpu, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
        let records = upload(&self.gpu, records);
        let none = self.bytes.entry((255, 0)).or_insert_with(|| upload(&self.gpu, &[0; 4096])).clone();
        // SAFETY: views of live buffers, and of the output, in this heap's own places.
        unsafe {
            let step = self.gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            let place = |n: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.heap.GetCPUDescriptorHandleForHeapStart().ptr + (n * step) as usize };
            for (n, of) in [(SYSTEM, &words), (SYSTEM + 1, &none), (SYSTEM + 2, &none), (SYSTEM + 3, &none), (RECORDS, &records)] {
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV { NumElements: (of.GetDesc().Width / 4) as u32, Flags: D3D12_BUFFER_SRV_FLAG_RAW, ..Default::default() },
                    },
                };
                self.gpu.device.CreateShaderResourceView(of, Some(&desc), place(n));
            }
            self.target(place(OUTPUT));
        }
        self.named = Some([words, records]);
    }

    /// Something for all that the plan asks for: noise in the pictures, `words` in the buffers.
    fn anything(&mut self, plan: &Plan, words: &[u8]) {
        let of = &plan.stages[0];
        for at in of.cbvs.iter().map(|c| (c.slot, c.entry)).chain(of.raw_srvs.iter().map(|s| (s.slot, s.entry))) {
            self.bytes.insert(at, upload(&self.gpu, words));
        }
        for (_, view) in of.srvs.iter().flat_map(|run| &run.views) {
            let (at, shape) = ((view.slot, view.entry), view.shape & 63);
            let noise = move |x: u32, y: u32, z: u32| [3, 5, 7, 11].map(|k| ((x * 73 + y * 151 + z * 31 + x * y * k + at.1 * 13) % 251) as f32 / 250.0);
            match shape {
                10 => _ = self.typed.insert(at, upload(&self.gpu, &floats(&[0.5; 16]))),
                1 => self.picture(at, shape, [32, 1, 1], noise),
                4 => self.picture(at, shape, [32; 3], noise),
                _ => self.picture(at, shape, [32, 32, if shape == 7 { 4 } else { 1 }], noise),
            }
        }
    }

    fn target(&self, at: D3D12_CPU_DESCRIPTOR_HANDLE) {
        // SAFETY: a view of all of a live texture that may be written.
        unsafe { self.gpu.device.CreateUnorderedAccessView(self.out.as_ref().unwrap(), None, None, at) };
    }

    fn view(&self, view: &TableView, at: D3D12_CPU_DESCRIPTOR_HANDLE) {
        let place = (view.slot, view.entry);
        if view.shape & 63 == 10 {
            let of = &self.typed[&place];
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Buffer: D3D12_BUFFER_SRV { NumElements: 4, ..Default::default() } },
            };
            // SAFETY: four elements of a live buffer of as many.
            return unsafe { self.gpu.device.CreateShaderResourceView(of, Some(&desc), at) };
        }
        let of = self.pictures.get(&place).unwrap_or_else(|| panic!("nothing for the picture at {place:?}"));
        assert_eq!(of.shape, view.shape & 63, "the picture at {place:?}");
        let mut desc = D3D12_SHADER_RESOURCE_VIEW_DESC { Format: DXGI_FORMAT_R16G16B16A16_FLOAT, Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, ..Default::default() };
        (desc.ViewDimension, desc.Anonymous) = match of.shape {
            1 => (D3D12_SRV_DIMENSION_TEXTURE1D, D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture1D: D3D12_TEX1D_SRV { MipLevels: 1, ..Default::default() } }),
            2 => (D3D12_SRV_DIMENSION_TEXTURE2D, D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } }),
            4 => (D3D12_SRV_DIMENSION_TEXTURE3D, D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture3D: D3D12_TEX3D_SRV { MipLevels: 1, ..Default::default() } }),
            _ => (
                D3D12_SRV_DIMENSION_TEXTURE2DARRAY,
                D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2DArray: D3D12_TEX2D_ARRAY_SRV { MipLevels: 1, ArraySize: u32::MAX, ..Default::default() } },
            ),
        };
        // SAFETY: a view of a live texture of this shape.
        unsafe { self.gpu.device.CreateShaderResourceView(&of.resource, Some(&desc), at) };
    }

    /// Runs `f` `times` over and says how many milliseconds of the card's one took.
    fn timed(&self, times: u32, f: impl Fn(&ID3D12GraphicsCommandList7)) -> f64 {
        // SAFETY: plain creations, and queries of a heap of two.
        unsafe {
            let mut heap: Option<ID3D12QueryHeap> = None;
            self.gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut heap).unwrap();
            let heap = heap.unwrap();
            let to = committed(&self.gpu.device, D3D12_HEAP_TYPE_READBACK, 16, D3D12_RESOURCE_FLAG_NONE);
            self.gpu.run(|l| {
                l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                for _ in 0..times {
                    f(l);
                }
                l.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                l.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &to, 0);
            });
            let mut p = std::ptr::null_mut();
            to.Map(0, None, Some(&mut p)).unwrap();
            let [from, until] = p.cast::<[u64; 2]>().read();
            (until - from) as f64 * 1000.0 / self.gpu.queue.GetTimestampFrequency().unwrap() as f64 / f64::from(times)
        }
    }

    /// A texture's bytes, row behind row without gaps.
    fn read(&self, of: &ID3D12Resource, size: [u32; 3], format: DXGI_FORMAT, texel: u32, state: D3D12_RESOURCE_STATES) -> Vec<u8> {
        let rows = rows(format, size, texel, 0);
        let (pitch, all) = (rows.Footprint.RowPitch as usize, size[1] * size[2]);
        let to = committed(&self.gpu.device, D3D12_HEAP_TYPE_READBACK, pitch as u64 * u64::from(all), D3D12_RESOURCE_FLAG_NONE);
        self.gpu.run(|l| {
            turn(l, of, state, D3D12_RESOURCE_STATE_COPY_SOURCE);
            // SAFETY: a buffer for all the rows, which lives until the list has run.
            unsafe { l.CopyTextureRegion(&placed(&to, rows), 0, 0, 0, &part(of, 0), None) };
            turn(l, of, D3D12_RESOURCE_STATE_COPY_SOURCE, state);
        });
        let mut p = std::ptr::null_mut();
        // SAFETY: read-back memory of this length, written by a list that has run.
        let bytes = unsafe {
            to.Map(0, None, Some(&mut p)).unwrap();
            std::slice::from_raw_parts(p.cast::<u8>(), pitch * all as usize)
        };
        bytes.chunks(pitch).flat_map(|row| &row[..(size[0] * texel) as usize]).copied().collect()
    }
}

/// The program and all it takes to run it.
struct Run {
    signature: ID3D12RootSignature,
    plan: Plan,
    pipeline: ID3D12PipelineState,
}

/// One triangle over the whole picture, with what the title's vertex program hands on: where, and the exposure (1).
const OVER_ALL: &str = "
    struct Out { float4 at : SV_Position; float4 uv : TEXCOORD0; float ev : TEXCOORD1; };
    Out main(uint i : SV_VertexID) {
        Out o;
        float2 p = float2(i & 1, i >> 1) * 2.0;
        o.at = float4(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
        o.uv = float4(p, 1.0, 0.0);
        o.ev = 0.0;
        return o;
    }";

/// A vertex program for one triangle over the whole picture that hands on all that the pixel program `code` takes, by its input signature (ISG1).
fn over_all(code: &[u8]) -> String {
    let word = |of: &[u8], at: usize| u32::from_le_bytes(of[at..at + 4].try_into().unwrap());
    let parts = (0..word(code, 28) as usize).map(|n| word(code, 32 + 4 * n) as usize);
    let at = parts.into_iter().find(|&at| &code[at..at + 4] == b"ISG1").expect("an input signature") + 8;
    let part = &code[at..];
    /// SV_ClipDistance, after none and SV_Position.
    const CLIP: u32 = 2;
    let (mut fields, mut sets, mut next) = (String::new(), String::new(), 0);
    let mut all: Vec<_> = (0..word(part, 0) as usize).map(|n| &part[8 + 32 * n..]).filter(|of| word(of, 12) <= CLIP && word(of, 20) < 32).collect();
    // In the order of their places (four to a register); what the program leaves out of its vertex program's is filled up.
    let place = |of: &[u8]| 4 * word(of, 20) + of[24].trailing_zeros();
    all.sort_by_key(|of| place(of));
    for (n, of) in all.into_iter().enumerate() {
        while next < place(of) {
            let count = (4 - next % 4).min(place(of) - next);
            fields += &format!("float{count} none{next} : NONE{next}; ");
            sets += &format!("o.none{next} = 0.0; ");
            next += count;
        }
        next += of[24].count_ones();
        let name: String = part[word(of, 4) as usize..].iter().take_while(|&&c| c != 0).map(|&c| c as char).collect();
        let (index, mask) = (word(of, 8), of[24]);
        let kind = ["float", "uint", "int", "float"][word(of, 16).min(3) as usize];
        if word(of, 12) == 1 {
            fields += "float4 at : SV_Position; ";
            sets += "o.at = float4(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0); ";
        } else if word(of, 12) == CLIP {
            fields += &format!("float{} clip{index} : SV_ClipDistance{index}; ", mask.count_ones());
            sets += &format!("o.clip{index} = 1.0; ");
        } else {
            let count = mask.count_ones();
            let flat = if kind == "float" { "" } else { "nointerpolation " };
            fields += &format!("{flat}{kind}{count} v{n} : {name}{index}; ");
            sets += &format!("o.v{n} = ({kind}{count})float4(p, 1.0, 1.0){}; ", &".xyzw"[..=count as usize]);
        }
    }
    format!("struct Out {{ {fields} }}; Out main(uint i : SV_VertexID) {{ Out o; float2 p = float2(i & 1, i >> 1) * 2.0; {sets} return o; }}")
}

fn runs(gpu: &Gpu, pack: &Pack, hash: u64, stage: Stage, format: DXGI_FORMAT) -> Run {
    runs_behind(gpu, pack, hash, stage, format, |_| OVER_ALL.into())
}

fn runs_behind(gpu: &Gpu, pack: &Pack, hash: u64, stage: Stage, format: DXGI_FORMAT, vertex: impl Fn(&[u8]) -> String) -> Run {
    let program = pack.program(hash, stage).unwrap();
    let rootsig::Signature { bytes, plan } = rootsig::build(&[(stage, &program.bindings)], false).unwrap();
    let code = |c: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: c.as_ptr().cast(), BytecodeLength: c.len() };
    // SAFETY: descriptions that live for the calls.
    unsafe {
        let signature: ID3D12RootSignature = gpu.device.CreateRootSignature(0, &bytes).unwrap();
        let mut held = ManuallyDrop::new(Some(signature.clone()));
        let made = if stage == Stage::Compute {
            gpu.device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC { pRootSignature: transmute_copy(&held), CS: code(&program.code), ..Default::default() })
        } else {
            let source = vertex(&program.code);
            let over = compiled("vs_6_0", &source).expect("dxc");
            let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: transmute_copy(&held),
                VS: code(&over),
                PS: code(&program.code),
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            desc.RTVFormats[0] = format;
            desc.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
            gpu.device.CreateGraphicsPipelineState(&desc)
        };
        ManuallyDrop::drop(&mut held);
        let pipeline = made.unwrap_or_else(|e| panic!("{hash:016x}: {e}; {}", gpu.complaints().join(" | ")));
        Run { signature, plan, pipeline }
    }
}

/// How the made-up picture is spoilt.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Spoilt {
    No,
    /// One texel in some is NaN, an infinity, negative or the largest there is, in the picture.
    Picture,
    /// ... in the bloom,
    Bloom,
    /// ... in what the local exposure goes by.
    Exposure,
}

const BAD: [f32; 5] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, 65504.0];

/// `was` or one that is spoilt, of a few texels far apart: one channel, or all.
fn spoil(on: bool, x: u32, y: u32, was: [f32; 4]) -> [f32; 4] {
    if !on || !x.is_multiple_of(16) || !y.is_multiple_of(8) {
        return was;
    }
    let (n, bad) = ((x / 16 + 4 * (y / 8)) as usize, |n: usize| BAD[n % BAD.len()]);
    if n / BAD.len() % 2 == 0 { [bad(n), was[1], was[2], was[3]] } else { [bad(n); 4] }
}

/// The inputs of the composites. `more`: with the optional steps that go by constants (vignettes, the coloured shadows).
fn composite(b: &mut Bench, size: [u32; 2], spoilt: Spoilt, more: bool) {
    let [w, h] = size;
    let mut c = [NOTHING; 85];
    c[0] = [0.0, 0.0, 0.1, 0.0];
    c[4] = [0.05, 0.001, 0.0, 0.0];
    c[24] = [1.0 / 1023.0; 4];
    // Both ramps: one everywhere.
    c[41] = [1.0, 1.0, 1.0, 0.0];
    c[42] = [1.0, 1.0, 1.0, 0.5];
    c[43] = [1.0, 1.0, 1.0, 0.0];
    c[44] = [2.0, 2.0, 0.0, 0.0];
    c[45] = [0.0, 1.0, 1.0, 1.0];
    c[46] = [0.0, 1.0, 1.0, 1.0];
    c[47] = [0.5, 1.0, 1.0, 1.0];
    c[48] = [0.0, 2.0, 2.0, 0.0];
    c[49] = [0.0, 0.0, 0.5, 0.5];
    c[60] = [1.0, 0.8, 0.9, 1.0];
    c[61] = [0.5, 0.0, 0.0, 0.0];
    c[81] = [0.0, 1.0, 0.0, 1.0];
    c[82] = [0.18, 0.0, 32.0, 0.0];
    if more {
        c[5] = [0.2, 0.3, 0.0, 0.0];
        // Two vignettes, of the middle of the picture on.
        c[33] = [0.5, 0.5, 1.0, 1.0];
        c[34] = [0.1, 0.0, 0.0, 0.5];
        c[35] = [1.0, 0.0, 0.0, 1.0];
        c[36] = [0.0, 0.0, 0.0, 1.0];
        c[37] = [0.5, 0.5, 1.0, 1.0];
        c[38] = [0.5, 0.5, 0.5, 0.5];
        c[39] = [1.0, 0.0, 0.0, 1.0];
        c[40] = [0.0, 0.0, 0.0, 1.0];
        c[69] = [0.3, 0.4, 0.6, 0.5];
        c[70] = [0.5, 0.0, 0.0, 0.0];
        c[81][3] = 1.1;
        c[82][1] = 1.0;
    }
    b.bytes.insert((1, 42), upload(&b.gpu, &floats(c.as_flattened())));
    // (For a screen in HDR.)
    let mut display = [NOTHING; 4];
    display[0][3] = f32::from_bits(1);
    b.bytes.insert((1, 40), upload(&b.gpu, &floats(display.as_flattened())));
    let mut camera = [NOTHING; 5];
    camera[4] = [1.0, 1.0, 0.0, 0.0];
    b.bytes.insert((1, 41), upload(&b.gpu, &floats(camera.as_flattened())));
    b.bytes.insert((1, 3), upload(&b.gpu, &[0; 64]));
    b.bytes.insert((0, 6), upload(&b.gpu, &[0; 1536]));
    b.bytes.insert((0, 4), upload(&b.gpu, &floats(&[1.0; 4])));
    for entry in [0, 1] {
        b.typed.insert((1, entry), upload(&b.gpu, &floats(&[0.5; 16])));
    }
    let noise = |x: u32, y: u32, z: u32| [((x * 73 + y * 151 + z * 31 + x * y) % 256) as f32 / 255.0; 4];
    b.picture((0, 21), 7, [64, 64, 32], noise);
    b.picture((1, 4), 2, [8, 1, 1], |x, _, _| if x == 4 { [1.0, 0.0001, 100.0, 1.0] } else { [1.0; 4] });
    for entry in [5, 14, 22] {
        b.picture((1, entry), 1, [32, 1, 1], |x, _, _| [x as f32 / 31.0; 4]);
    }
    // Tables of colours: what goes in comes out.
    for entry in [6, 18, 24, 31] {
        b.picture((1, entry), 4, [32; 3], |x, y, z| [x as f32 / 31.0, y as f32 / 31.0, z as f32 / 31.0, 1.0]);
    }
    // Light from nought to some 200 (the brightest at the right), of every hue.
    let light = move |x: u32, y: u32, w: u32, h: u32| {
        let bright = 2f32.powf(x as f32 / w as f32 * 16.0 - 8.0);
        let hue = y as f32 / h as f32 * std::f32::consts::TAU;
        [0.0, 2.1, 4.2, 0.0].map(|at: f32| bright * (0.55 + 0.45 * (hue + at).cos()))
    };
    b.picture((1, 38), 2, [w, h, 1], |x, y, _| spoil(spoilt == Spoilt::Picture, x, y, light(x, y, w, h)));
    let small = [(w / 4).max(1), (h / 4).max(1), 1];
    b.picture((1, 39), 2, small, |x, y, _| spoil(spoilt == Spoilt::Bloom, x, y, light(x, y, small[0], small[1])));
    b.picture((1, 29), 2, small, |x, y, _| spoil(spoilt == Spoilt::Exposure, x, y, [-2.0; 4]));
    b.picture((1, 37), 4, [small[0].min(64), small[1].min(64), 32], |x, y, _| spoil(spoilt == Spoilt::Exposure, x, y, [-2.0, 1.0, 0.0, 0.0]));
    for entry in [8, 10, 32, 33, 35, 36] {
        b.picture((1, entry), 2, small, |x, y, _| if entry == 10 { NOTHING } else { light(x, y, small[0], small[1]) });
    }
}

struct Canvas {
    size: [u32; 2],
    format: DXGI_FORMAT,
    target: ID3D12Resource,
    views: ID3D12DescriptorHeap,
}

impl Canvas {
    fn new(b: &Bench, [w, h]: [u32; 2], format: DXGI_FORMAT) -> Canvas {
        let target = made(&b.gpu, D3D12_RESOURCE_DIMENSION_TEXTURE2D, [w, h, 1], format, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_STATE_RENDER_TARGET);
        // SAFETY: a heap of one view, of a live target.
        unsafe {
            let views: ID3D12DescriptorHeap = b.gpu.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() }).unwrap();
            b.gpu.device.CreateRenderTargetView(&target, None, views.GetCPUDescriptorHandleForHeapStart());
            Canvas { size: [w, h], format, target, views }
        }
    }

    fn draw(&self, b: &Bench, l: &ID3D12GraphicsCommandList7, run: &Run) {
        let [w, h] = self.size;
        // SAFETY: an open list; everything named lives until it has run.
        unsafe {
            l.SetDescriptorHeaps(&[Some(b.heap.clone()), Some(b.samplers.clone())]);
            l.SetGraphicsRootSignature(&run.signature);
            l.SetPipelineState(&run.pipeline);
            b.bind(l, &run.plan, &run.plan.stages[0], 0);
            l.OMSetRenderTargets(1, Some(&self.views.GetCPUDescriptorHandleForHeapStart()), false, None);
            l.RSSetViewports(&[D3D12_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]);
            l.RSSetScissorRects(&[RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 }]);
            l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            l.DrawInstanced(3, 1, 0, 0);
        }
    }

    fn pixels(&self, b: &Bench, run: &Run) -> Vec<[f32; 4]> {
        assert_eq!(self.format, DXGI_FORMAT_R32G32B32A32_FLOAT);
        b.gpu.run(|l| self.draw(b, l, run));
        let bytes = b.read(&self.target, [self.size[0], self.size[1], 1], self.format, 16, D3D12_RESOURCE_STATE_RENDER_TARGET);
        bytes.chunks(16).map(|t| std::array::from_fn(|i| f32::from_le_bytes(t[4 * i..4 * i + 4].try_into().unwrap()))).collect()
    }
}

/// The tone mappers of the menu, by their number, and none: RenoDX is off, as where HDR went.
const MAPPERS: [Option<u32>; 6] = [None, Some(0), Some(1), Some(2), Some(3), Some(4)];

fn calibrated(mapper: Option<u32>) -> [u32; 36] {
    let mut words = layer_words(mapper.is_some(), 1000.0, 203.0, 203.0);
    if let Some(mapper) = mapper {
        words[0] = (mapper as f32).to_bits();
    }
    words
}

fn layer(b: &Bench, mapper: Option<u32>) {
    refill(&b.layer, &calibrated(mapper).iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
}

/// How far two pictures are apart, at most and on average, over the colours; and how many pixels of the second are no number.
fn compared(a: &[[f32; 4]], b: &[[f32; 4]]) -> (f32, f32, usize) {
    let (mut most, mut sum, mut n, mut odd) = (0f32, 0f32, 0u32, 0);
    for (a, b) in a.iter().zip(b) {
        if b[..3].iter().any(|v| !v.is_finite()) {
            odd += 1;
            continue;
        }
        for (a, b) in a[..3].iter().zip(b) {
            let far = (a - b).abs();
            (most, sum, n) = (most.max(far), sum + far, n + 1);
        }
    }
    (most, sum / n.max(1) as f32, odd)
}

/// NaN, infinities and negative light in what the game hands to its last step make no pixel that is no number, whatever the mapper; and where RenoDX
/// is off its programs draw what the usual ones do.
#[test]
#[ignore = "needs a pack with the new RenoDX (`TEQUILA_RENO4_TEST_PACK`), and dxc"]
fn the_new_composites_show_numbers_alone() {
    let (Some(old), Some(new)) = (test_pack(false), test_pack(true)) else { return };
    let mut b = Bench::new();
    const SIZE: [u32; 2] = [256, 64];
    let canvas = Canvas::new(&b, SIZE, DXGI_FORMAT_R32G32B32A32_FLOAT);
    let mut wrong = Vec::new();
    let programs = COMPOSITES.map(|hash| (hash, [&old, &new].map(|pack| runs(&b.gpu, pack, hash, Stage::Pixel, canvas.format))));
    for more in [false, true] {
        for spoilt in [Spoilt::No, Spoilt::Picture, Spoilt::Bloom, Spoilt::Exposure] {
            composite(&mut b, SIZE, spoilt, more);
            for (hash, [usual, joined]) in &programs {
                layer(&b, None);
                let was = canvas.pixels(&b, usual);
                let odd = compared(&was, &was).2;
                println!("{hash:016x} {spoilt:?} more {more}: the usual one: {odd} pixels are no numbers, the brightest {}", was.iter().flat_map(|p| &p[..3]).fold(0f32, |a, &v| a.max(v)));
                for mapper in MAPPERS {
                    layer(&b, mapper);
                    let is = canvas.pixels(&b, joined);
                    let (most, mean, odd) = compared(&was, &is);
                    println!("  mapper {mapper:?}: {odd} pixels are no numbers; from the usual one {most} at most, {mean} on average");
                    if odd != 0 {
                        wrong.push(format!("{hash:016x} {spoilt:?} more {more} mapper {mapper:?}: {odd}"));
                    }
                    if mapper.is_none() && spoilt == Spoilt::No {
                        assert!(most < 0.002, "{hash:016x}: without RenoDX it is another picture: {most}");
                    }
                }
            }
        }
    }
    let said = b.gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
    assert!(wrong.is_empty(), "pixels that are no numbers: {wrong:#?}");
}

/// The inputs of the histograms, for a picture of `size`.
fn histograms(b: &mut Bench, size: [u32; 2], spoilt: bool) -> [u32; 3] {
    let [w, h] = size;
    let mut c = [NOTHING; 16];
    c[5] = [1.0, 1.0, 1.0, 0.0];
    c[6] = [1.0, 1.0, 1.0, 0.5];
    c[7] = [1.0, 1.0, 1.0, 0.0];
    c[8] = [2.0, 2.0, 0.0, 0.0];
    c[9] = [0.0, 1.0, 1.0, 1.0];
    c[10] = [0.0, 1.0, 1.0, 1.0];
    c[11] = [0.5, 1.0, 1.0, 1.0];
    c[12] = [0.0, 2.0, 2.0, 0.0];
    c[13] = [0.0, 0.0, 0.5, 0.5];
    c[15] = [1.0 / w as f32, 1.0 / h as f32, f32::from_bits(w), f32::from_bits(h)];
    b.bytes.insert((1, 4), upload(&b.gpu, &floats(c.as_flattened())));
    b.bytes.insert((0, 4), upload(&b.gpu, &floats(&[1.0; 4])));
    b.picture((1, 0), 2, [8, 1, 1], |x, _, _| if x == 4 { [1.0, 0.0001, 100.0, 1.0] } else { [1.0; 4] });
    let light = |x: u32, y: u32| [2f32.powf((x * 7 + y * 3) as f32 % 97.0 / 97.0 * 14.0 - 8.0); 4];
    b.picture((1, 1), 2, [w, h, 1], |x, y, _| spoil(spoilt, x, y, light(x, y)));
    b.picture((1, 2), 2, [w, h, 1], |x, y, _| light(x, y));
    let grid = [w.div_ceil(64), h.div_ceil(64), 32];
    b.out = Some(made(&b.gpu, D3D12_RESOURCE_DIMENSION_TEXTURE3D, grid, DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
    grid
}

fn dispatch(b: &Bench, l: &ID3D12GraphicsCommandList7, run: &Run, [x, y, _]: [u32; 3]) {
    // SAFETY: an open list; everything named lives until it has run.
    unsafe {
        l.SetDescriptorHeaps(&[Some(b.heap.clone()), Some(b.samplers.clone())]);
        l.SetComputeRootSignature(&run.signature);
        l.SetPipelineState(&run.pipeline);
        b.bind(l, &run.plan, &run.plan.stages[0], 0);
        l.Dispatch(x, y, 1);
        let all = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
        l.ResourceBarrier(&[all]);
    }
}

/// The histograms of the local exposure: the same for both, and numbers alone. (On a card: the software device does not take the programs.)
#[test]
#[ignore = "needs a pack with the new RenoDX (`TEQUILA_RENO4_TEST_PACK`), and dxc"]
fn the_new_histograms_are_numbers_alone() {
    let (Some(old), Some(new)) = (test_pack(false), test_pack(true)) else { return };
    let mut b = Bench::new();
    let [usual, joined] = [&old, &new].map(|pack| runs(&b.gpu, pack, GRID, Stage::Compute, DXGI_FORMAT_UNKNOWN));
    let mut wrong = Vec::new();
    for spoilt in [false, true] {
        let grid = histograms(&mut b, [256, 128], spoilt);
        let result = |b: &Bench, run: &Run| -> Vec<[f32; 4]> {
            b.gpu.run(|l| dispatch(b, l, run, grid));
            let bytes = b.read(b.out.as_ref().unwrap(), grid, DXGI_FORMAT_R16G16B16A16_FLOAT, TEXEL, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            bytes.chunks(8).map(|t| std::array::from_fn(|i| unhalf(u16::from_le_bytes([t[2 * i], t[2 * i + 1]])))).collect()
        };
        layer(&b, None);
        let was = result(&b, &usual);
        assert!(was.iter().map(|t| t[1]).sum::<f32>() > 1000.0, "the usual one counts pixels");
        println!("spoilt {spoilt}: the usual one: {} texels are no numbers", compared(&was, &was).2);
        for mapper in MAPPERS {
            layer(&b, mapper);
            let is = result(&b, &joined);
            let (most, mean, odd) = compared(&was, &is);
            println!("  mapper {mapper:?}: {odd} texels are no numbers; from the usual one {most} at most, {mean} on average");
            if odd != 0 {
                wrong.push(format!("spoilt {spoilt} mapper {mapper:?}: {odd}"));
            }
            assert!(spoilt || mapper.is_some() || most < 1.0, "without RenoDX they are others: {most}");
        }
    }
    let said = b.gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
    assert!(wrong.is_empty(), "texels that are no numbers: {wrong:#?}");
}

/// What the programs take of the card's time at 3840x2160, in turns.
#[test]
#[ignore = "times the card (`TEQUILA_RENO4_TEST_PACK`), and needs dxc"]
fn what_the_new_programs_cost() {
    let (Some(old), Some(new)) = (test_pack(false), test_pack(true)) else { return };
    let mut b = Bench::new();
    const SIZE: [u32; 2] = [3840, 2160];
    let canvas = Canvas::new(&b, SIZE, DXGI_FORMAT_R10G10B10A2_UNORM);
    composite(&mut b, SIZE, Spoilt::No, false);
    layer(&b, Some(2));
    let say = |name: String, b: &Bench, f: &dyn Fn(&ID3D12GraphicsCommandList7, usize)| {
        let mut all = [Vec::new(), Vec::new()];
        for _ in 0..9 {
            for (n, times) in all.iter_mut().enumerate() {
                times.push(b.timed(20, |l| f(l, n)));
            }
        }
        let [usual, joined] = all.map(|mut t| {
            t.sort_by(f64::total_cmp);
            (t[t.len() / 2], t[0], t[t.len() - 1])
        });
        println!("{name}: usual {:.3} ms ({:.3} to {:.3}), with RenoDX {:.3} ms ({:.3} to {:.3})", usual.0, usual.1, usual.2, joined.0, joined.1, joined.2);
    };
    for hash in COMPOSITES {
        let both = [&old, &new].map(|pack| runs(&b.gpu, pack, hash, Stage::Pixel, canvas.format));
        say(format!("{hash:016x}"), &b, &|l, n| canvas.draw(&b, l, &both[n]));
    }
    let both = [&old, &new].map(|pack| runs(&b.gpu, pack, GRID, Stage::Compute, DXGI_FORMAT_UNKNOWN));
    let grid = histograms(&mut b, SIZE, false);
    say(format!("{GRID:016x}"), &b, &|l, n| dispatch(&b, l, &both[n], grid));
}

/// Texels of a picture that are not the same number in both (or no number in one alone), and by how much at most, of what they are.
fn other(a: &[[f32; 4]], b: &[[f32; 4]]) -> (usize, f32) {
    let far = |a: f32, b: f32| if a == b || a.is_nan() && b.is_nan() { 0.0 } else if a.is_finite() && b.is_finite() { (a - b).abs() / a.abs().max(1.0) } else { f32::INFINITY };
    let all = a.iter().zip(b).map(|(a, b)| a.iter().zip(b).map(|(&a, &b)| far(a, b)).fold(0f32, f32::max));
    all.fold((0, 0.0), |(n, most), d| (n + usize::from(d > 0.001), most.max(d)))
}

/// Where RenoDX is off (SDR, HDR10, a window that refused HDR) every one of its programs makes what the usual one makes of the same inputs, whatever
/// those are. The three that are hand-written in the usual form have the tests above.
#[test]
#[ignore = "needs a pack with the new RenoDX (`TEQUILA_RENO4_TEST_PACK`), and dxc; for the software device (`TEQUILA_WARP=1`)"]
fn without_renodx_its_programs_do_as_the_usual_ones() {
    let (Some(old), Some(new)) = (test_pack(false), test_pack(true)) else { return };
    // (Made-up constants may make a long loop: not on the card somebody looks at.)
    assert!(std::env::var("TEQUILA_WARP").is_ok_and(|v| v != "0"), "TEQUILA_WARP=1");
    let mut b = Bench::new();
    const SIZE: [u32; 2] = [32, 32];
    let canvas = Canvas::new(&b, SIZE, DXGI_FORMAT_R32G32B32A32_FLOAT);
    let fractions: Vec<u8> = floats(&(0..16384).map(|i| [0.5, 1.0, 0.25, 2.0, 0.0, 0.75, 1.5][i % 7]).collect::<Vec<_>>());
    let ones: Vec<u8> = (0..16384u32).flat_map(|i| if i % 4 == 3 { 1u32 } else { 1f32.to_bits() }.to_le_bytes()).collect();
    // (Footage is graded where a white over 1 is set.)
    let twos: Vec<u8> = floats(&[2.0; 16384]);
    let (mut wrong, mut same, mut still, mut absent) = (Vec::new(), 0, Vec::new(), Vec::new());
    for hash in hdr_hooks::all().filter(|h| hdr_hooks::accepts(*h, Stage::Pixel) && !COMPOSITES.contains(h) && !hdr_hooks::CALIBRATION.contains(h)) {
        if new.program(hash, Stage::Pixel).is_err() {
            absent.push(format!("{hash:016x}"));
            continue;
        }
        let [usual, joined] = [&old, &new].map(|pack| runs_behind(&b.gpu, pack, hash, Stage::Pixel, canvas.format, over_all));
        assert!(usual.plan.reno4.is_none() && joined.plan.reno4.is_some());
        let mut moved = false;
        for words in [&fractions, &ones, &twos] {
            (b.pictures, b.bytes, b.typed) = Default::default();
            b.anything(&usual.plan, words);
            b.anything(&joined.plan, words);
            layer(&b, None);
            let (was, is) = (canvas.pixels(&b, &usual), canvas.pixels(&b, &joined));
            let (n, most) = other(&was, &is);
            if n != 0 {
                wrong.push(format!("{hash:016x}: {n} pixels, by {most}"));
            }
            layer(&b, Some(2));
            moved |= other(&was, &canvas.pixels(&b, &joined)).0 != 0;
        }
        same += 1;
        if !moved {
            still.push(format!("{hash:016x}"));
        }
    }
    println!("{same} programs looked at, not in the pack: {absent:?}; with RenoDX on, these inputs change nothing in {}: {still:?}", still.len());
    let said = b.gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
    assert!(wrong.is_empty(), "{} are others: {wrong:#?}", wrong.len());
    // (Else the inputs say nothing: what RenoDX does would not be reached.)
    assert!(same > 0 && still.len() * 10 < same);
}

/// The game's constants for its two programs that make the tables of colours, as far as RenoDX reads them: ACES' own numbers.
fn tables() -> Vec<u8> {
    let mut c = [0f32; 1024];
    c[0] = 1.0 / 63.0;
    // The gamut compression: limits, thresholds, power.
    c[4..11].copy_from_slice(&[1.147, 1.264, 1.312, 0.815, 0.803, 0.88, 1.2]);
    // The surround's gamma, the saturation.
    c[72] = 0.9811;
    c[77] = 0.93;
    floats(&c)
}

/// The two programs that make the tables of colours, which do the tone mapping: numbers alone; grey gets brighter with the light, begins at black and
/// stays under the peak; and it goes by the scene's white.
#[test]
#[ignore = "needs a pack with the new RenoDX (`TEQUILA_RENO4_TEST_PACK`)"]
fn the_new_tables_of_colours_rise_to_the_peak() {
    let Some(new) = test_pack(true) else { return };
    let mut b = Bench::new();
    const EDGE: [u32; 3] = [64; 3];
    b.out = Some(made(&b.gpu, D3D12_RESOURCE_DIMENSION_TEXTURE3D, EDGE, DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
    let mut wrong = Vec::new();
    for &hash in hdr_hooks::LUT_BAKERS {
        let run = runs(&b.gpu, &new, hash, Stage::Compute, DXGI_FORMAT_UNKNOWN);
        let &[(1, output)] = &run.plan.slot_entries[..] else { panic!("{:?}", run.plan.slot_entries) };
        b.by_words(&tables(), output);
        let ramp = |mapper: u32, peak: f32, white: f32| -> (Vec<f32>, usize, f32) {
            let mut words = calibrated(Some(mapper));
            (words[1], words[2]) = (peak.to_bits(), white.to_bits());
            refill(&b.layer, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
            // (As many groups as there could be: what is written beside the picture is lost.)
            b.gpu.run(|l| {
                // SAFETY: an open list; everything named lives until it has run.
                unsafe {
                    l.SetDescriptorHeaps(&[Some(b.heap.clone()), Some(b.samplers.clone())]);
                    l.SetComputeRootSignature(&run.signature);
                    l.SetPipelineState(&run.pipeline);
                    b.bind(l, &run.plan, &run.plan.stages[0], 0);
                    l.Dispatch(16, 16, 64);
                }
            });
            let bytes = b.read(b.out.as_ref().unwrap(), EDGE, DXGI_FORMAT_R16G16B16A16_FLOAT, TEXEL, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let all: Vec<[f32; 3]> = bytes.chunks(8).map(|t| std::array::from_fn(|i| unhalf(u16::from_le_bytes([t[2 * i], t[2 * i + 1]])))).collect();
            let odd = all.iter().filter(|t| t.iter().any(|v| !v.is_finite())).count();
            let most = all.iter().flatten().fold(0f32, |a, &v| a.max(v));
            ((0..64).map(|i| all[i * (1 + 64 + 64 * 64)].iter().sum::<f32>() / 3.0).collect(), odd, most)
        };
        for mapper in 1..=4 {
            for (peak, white) in [(1000.0, 203.0), (1500.0, 203.0), (600.0, 100.0)] {
                let (grey, odd, most) = ramp(mapper, peak, white);
                let some: Vec<_> = (0..64).step_by(7).map(|i| grey[i]).collect();
                println!("{hash:016x} mapper {mapper}, peak {peak}, white {white}: {odd} are no numbers, the most {most}, grey {some:?}");
                let rises = grey.windows(2).all(|w| w[1] >= w[0] * 0.999);
                if odd != 0 || !rises || grey[63] < white * 0.5 || most > peak * 1.01 || grey[0] > 1.0 {
                    wrong.push(format!("{hash:016x} mapper {mapper} peak {peak} white {white}: odd {odd} rises {rises} most {most} from {} to {}", grey[0], grey[63]));
                }
            }
        }
    }
    let said = b.gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
    assert!(wrong.is_empty(), "{wrong:#?}");
}
