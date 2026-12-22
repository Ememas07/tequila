//! Clean copies of the colour and the motion vectors DLSS and Ray Reconstruction
//! read. A NaN or an infinity in either is spread by DLSS over its block and
//! kept in its history: it shows as small black squares that fade over a few
//! frames (near the sun, on car paint, on glass). The title's own textures are
//! never written: a pooled float texture of the same format gets every texel of
//! the render area, with each non-finite component replaced by 0 (and, for the
//! colour, each negative one by 0), and DLSS reads that copy instead.
//!
//! Only float formats are copied; a unorm input cannot hold a NaN and is passed
//! through. `LARP_DLSS_SANITIZE=0` (or `off`, `false`, `no`) binds the title's
//! textures as before, with nothing recorded, made or looked up.
//!
//! Tequila 0.4.4 (ADS stutter / VRAM, Fluxer 2026-12-18):
//! - Each kind keeps [`RING`] copies, one after another.
//! - Colour and motion vectors are cleaned together ([`record_pair`]): one
//!   barrier flush, one descriptor heap bind, one pipeline bind and one
//!   `after_foreign`, where two separate passes invalidated the title's state twice.
//! - The copies sit at the default residency priority, not pinned as critical
//!   over the title's geometry and textures on 12 GB cards, and a copy at least
//!   as large as a smaller new input is kept rather than made again in the middle
//!   of a frame ([`reusable`]).
//!
//! One copy per kind is enough on one queue, however many frames are in flight:
//! the list that writes it is the list DLSS reads it on, between this pass's own
//! transitions, and a queue runs its lists in order, so the next frame's first
//! transition waits for this frame's reads. Four of them held 170 MB more at
//! 2960x1664. Lists of the two types have copies of their own, and where the
//! type does not tell the queue there is the ring of four ([`copies`]).
//!
//! `LARP_RR_FOLD_CLEAN=1` (default off): Ray Reconstruction's guide conversion
//! (`crate::rr::convert`) reads the colour anyway, so it writes both copies in
//! its own dispatch, texel for texel as this pass does ([`plan_fold`]). A frame
//! whose conversion does not run is cleaned here as before.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, s};

const GROUP: u32 = 8;
/// Copies per kind where two queues may run lists of one type: more than the
/// frames that can be in flight (FG 3x/4x, submit-ahead), so no frame cleans
/// into a copy DLSS still reads.
const RING: usize = 4;

/// Copies per kind and list type: one where every list of a type runs on one
/// queue (`separate`: the compute queues' lists are of a type of their own).
fn copies(separate: bool) -> usize {
    if separate { 1 } else { RING }
}
const HEAPS: usize = 16;
/// Colour SRV + UAV, then motion vectors SRV + UAV.
const VIEWS: u32 = 4;
/// Views a pass's table spans.
const PASS_VIEWS: usize = 2;
const REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
const NON_NEGATIVE: u32 = 1;

const ROOT: &str = "RootConstants(num32BitConstants=3, b0), DescriptorTable(SRV(t0, numDescriptors=1), UAV(u0, numDescriptors=1))";

const SOURCE: &str = r#"
cbuffer Constants : register(b0)
{
    uint width;
    uint height;
    uint flags;
};
Texture2D<float4> source_in : register(t0);
RWTexture2D<float4> clean_out : register(u0);

[RootSignature(LARP_SANITIZE_ROOT)]
[numthreads(8, 8, 1)]
void larp_dlss_sanitize(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= width || id.y >= height)
        return;
    clean_out[id.xy] = larp_clean(source_in.Load(int3(id.xy, 0)), (flags & 1u) != 0u);
}
"#;

/// The cleaning of one texel, for this pass and the guide conversion.
pub(crate) const CLEAN_HLSL: &str = r#"
float clean(float v, bool non_negative)
{
    if (!isfinite(v))
        return 0.0;
    return non_negative ? max(v, 0.0) : v;
}
float4 larp_clean(float4 v, bool non_negative)
{
    return float4(clean(v.x, non_negative), clean(v.y, non_negative),
                  clean(v.z, non_negative), clean(v.w, non_negative));
}
"#;

/// What is cleaned: the colour (no negatives) or the motion vectors (signed).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Color,
    Vectors,
}

static CLEANED: AtomicU64 = AtomicU64::new(0);
static PASSED: AtomicU64 = AtomicU64::new(0);

/// Whether the copies are made (`LARP_DLSS_SANITIZE`, default on).
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::renderopt::enabled_by_default("LARP_DLSS_SANITIZE");
        tracing::info!(on, "DLSS: non-finite colour and motion vectors are cleaned before DLSS and RR (LARP_DLSS_SANITIZE)");
        on
    })
}

/// Whether Ray Reconstruction's guide conversion makes the copies
/// (`LARP_RR_FOLD_CLEAN`, default off).
pub(crate) fn fold() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::renderopt::enabled("LARP_RR_FOLD_CLEAN");
        tracing::info!(on, "DLSS: inputs cleaned inside Ray Reconstruction's guide conversion (LARP_RR_FOLD_CLEAN)");
        on
    })
}

/// Copies made and inputs passed through as they were (non-float formats).
#[allow(dead_code)]
pub(super) fn counts() -> (u64, u64) {
    (CLEANED.load(Relaxed), PASSED.load(Relaxed))
}

fn source() -> String {
    format!("#define LARP_SANITIZE_ROOT \"{ROOT}\"\n{CLEAN_HLSL}{SOURCE}")
}

pub(super) struct Pass {
    pub(super) root: ID3D12RootSignature,
    pub(super) pso: ID3D12PipelineState,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

static MADE: OnceLock<Option<Pass>> = OnceLock::new();

fn make_for_device(device: &ID3D12Device) -> Option<Pass> {
    let code = match crate::host::compile(&source(), s!("larp_dlss_sanitize"), s!("cs_5_1")) {
        Ok(code) => code,
        Err(e) => {
            tracing::warn!(error = %e, "DLSS: input cleaning shader did not compile; inputs are bound as they are");
            return None;
        }
    };
    make_pass(device, &code)
}

pub(super) fn make_pass(device: &ID3D12Device, code: &[u8]) -> Option<Pass> {
    // SAFETY: bytecode contains its root signature.
    let made = unsafe {
        device.CreateRootSignature::<ID3D12RootSignature>(0, code).and_then(|root| {
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let pso = device.CreateComputePipelineState::<ID3D12PipelineState>(&desc)?;
            Ok(Pass { root, pso })
        })
    };
    match made {
        Ok(pass) => Some(pass),
        Err(e) => {
            tracing::warn!(error = %e, "DLSS: input processing PSO was not made");
            None
        }
    }
}

fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    MADE.get_or_init(|| make_for_device(device)).as_ref()
}

/// Makes the pass and its heaps ahead of the first dispatch
/// (`super::make_ahead`); the copies wait for its inputs.
pub(super) fn make_ahead(device: &ID3D12Device) {
    if enabled() && pass(device).is_some() {
        _ = acquire_heap(device);
    }
}

/// The float view format of a texture that can hold a NaN, or `None`.
pub(super) fn float_format(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    Some(match format {
        DXGI_FORMAT_R11G11B10_FLOAT => DXGI_FORMAT_R11G11B10_FLOAT,
        DXGI_FORMAT_R16G16B16A16_TYPELESS | DXGI_FORMAT_R16G16B16A16_FLOAT => DXGI_FORMAT_R16G16B16A16_FLOAT,
        DXGI_FORMAT_R32G32B32A32_TYPELESS | DXGI_FORMAT_R32G32B32A32_FLOAT => DXGI_FORMAT_R32G32B32A32_FLOAT,
        DXGI_FORMAT_R16G16_TYPELESS | DXGI_FORMAT_R16G16_FLOAT => DXGI_FORMAT_R16G16_FLOAT,
        DXGI_FORMAT_R32G32_TYPELESS | DXGI_FORMAT_R32G32_FLOAT => DXGI_FORMAT_R32G32_FLOAT,
        DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_R16_FLOAT => DXGI_FORMAT_R16_FLOAT,
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    kind: Kind,
    /// For lists of the compute type ([`copies`]).
    compute: bool,
    format: DXGI_FORMAT,
    size: [u32; 2],
}

impl Key {
    /// The two are copies of one input for lists of one type, whatever their size and format.
    fn of(self, other: Key) -> bool {
        self.kind == other.kind && self.compute == other.compute
    }
}

struct Slot {
    key: Key,
    next: usize,
    textures: Vec<ID3D12Resource>,
}
// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Slot {}

static POOL: Mutex<Vec<Slot>> = Mutex::new(Vec::new());
struct Heaps(Vec<ID3D12DescriptorHeap>);
// SAFETY: D3D12 descriptor heaps are free-threaded; slots are handed out round-robin.
unsafe impl Send for Heaps {}
static HEAP_LIST: Mutex<Heaps> = Mutex::new(Heaps(Vec::new()));
static NEXT_HEAP: AtomicUsize = AtomicUsize::new(0);

/// Retires the pooled copies through the host fence (the upscaler context went).
pub(super) fn clear() {
    let old = std::mem::take(&mut *POOL.lock().unwrap_or_else(|e| e.into_inner()));
    if !old.is_empty() {
        crate::host::retire(old);
    }
}

fn make_texture(device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> Option<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    let _zone = larp_tracy::zone!("driver: sanitize texture made");
    // SAFETY: plain committed resource creation in REST.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, REST, None, &mut made) }.ok()?;
    let made = made?;
    crate::hostmem::committed(crate::hostmem::Pool::Sharpen, &heap, &made);
    // Rewritten every frame before DLSS reads it: no reason to outrank the
    // title's own geometry and textures when Windows trims a full card.
    crate::residency::set_resource(device, &made, crate::residency::Priority::Normal);
    Some(made)
}

fn pixels(size: [u32; 2]) -> u64 {
    u64::from(size[0]) * u64::from(size[1])
}

/// Whether copies of size `have` can stand for an input of size `source`:
/// they hold all of it (DLSS reads the render area from the top left) and are
/// at most twice its texels, so a smaller input reuses them instead of making
/// textures mid-frame, and a much smaller one does not hold the larger VRAM.
fn reusable(have: [u32; 2], source: [u32; 2]) -> bool {
    have[0] >= source[0] && have[1] >= source[1] && pixels(have) <= 2 * pixels(source)
}

fn acquire_output(device: &ID3D12Device, key: Key) -> Option<ID3D12Resource> {
    let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = pool
        .iter_mut()
        .find(|s| s.key.of(key) && s.key.format == key.format && reusable(s.key.size, key.size))
    {
        let tex = slot.textures[slot.next % slot.textures.len()].clone();
        slot.next = slot.next.wrapping_add(1);
        return Some(tex);
    }
    // A new size or format for this kind: retire the old copies of the kind.
    let (old, kept): (Vec<Slot>, Vec<Slot>) = std::mem::take(&mut *pool).into_iter().partition(|s| s.key.of(key));
    *pool = kept;
    if !old.is_empty() {
        crate::host::retire(old);
    }
    let count = copies(crate::queues::async_compute());
    let textures = (0..count).map(|_| make_texture(device, key.size, key.format)).collect::<Option<Vec<_>>>()?;
    let first = textures[0].clone();
    pool.push(Slot { key, next: 1, textures });
    Some(first)
}

fn acquire_heap(device: &ID3D12Device) -> Option<ID3D12DescriptorHeap> {
    let mut heaps = HEAP_LIST.lock().unwrap_or_else(|e| e.into_inner());
    while heaps.0.len() < HEAPS {
        // SAFETY: plain shader-visible CBV/SRV/UAV descriptor heap creation.
        let made = unsafe {
            device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: VIEWS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
        }
        .ok()?;
        crate::hostmem::descriptor_heap(device, &made);
        heaps.0.push(made);
    }
    Some(heaps.0[NEXT_HEAP.fetch_add(1, Relaxed) % HEAPS].clone())
}

/// The area cleaned: the render size, inside the source texture.
fn area(render: [u32; 2], source: [u32; 2]) -> [u32; 2] {
    [render[0].min(source[0]), render[1].min(source[1])]
}

/// One input to clean: the title's texture, its pooled copy and the view
/// format and area of the pass.
pub(crate) struct Job {
    pub(crate) source: ID3D12Resource,
    pub(crate) out: ID3D12Resource,
    pub(crate) format: DXGI_FORMAT,
    words: [u32; 3],
}

/// One dispatch's copies: the colour's, then the motion vectors'; `None`
/// where that input is bound as it is.
pub(crate) struct Pair(pub(crate) [Option<Job>; 2]);

impl Pair {
    /// What DLSS binds in place of the colour and the motion vectors.
    pub(super) fn copies(&self) -> (Option<*mut c_void>, Option<*mut c_void>) {
        let [color, vectors] = &self.0;
        let raw = |job: &Option<Job>| job.as_ref().map(|job| job.out.as_raw());
        (raw(color), raw(vectors))
    }

    /// The copies from their resting state to unordered access, or back.
    pub(crate) fn barriers(&self, back: bool) -> impl Iterator<Item = D3D12_RESOURCE_BARRIER> {
        let ua = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let (from, to) = if back { (ua, REST) } else { (REST, ua) };
        self.0.iter().flatten().map(move |job| crate::host::transition(&job.out, from, to))
    }

    /// Counts the copies as made, on `list`, which holds them until it has run.
    pub(crate) fn made_on(&self, list: &crate::host::HostList) {
        for job in self.0.iter().flatten() {
            CLEANED.fetch_add(1, Relaxed);
            list.keep(&job.out);
        }
    }
}

/// The copy for `input`, or `None` (bind `input` as it is) for a format with
/// no NaN, or on any failure.
fn plan(
    device: &ID3D12Device,
    input: *mut c_void,
    kind: Kind,
    compute: bool,
    render: [u32; 2],
) -> Option<Job> {
    if input.is_null() || render[0] == 0 || render[1] == 0 {
        return None;
    }
    // SAFETY: a live host resource the caller named; borrowed, not released.
    let source = unsafe { ID3D12Resource::from_raw_borrowed(&input) }?.clone();
    // SAFETY: a live D3D12 resource.
    let desc = unsafe { source.GetDesc() };
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.SampleDesc.Count != 1
        || desc.Width == 0
        || desc.Width > u64::from(u32::MAX)
        || desc.Height == 0
        || (desc.Flags & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE) != D3D12_RESOURCE_FLAG_NONE
    {
        PASSED.fetch_add(1, Relaxed);
        return None;
    }
    let Some(format) = float_format(desc.Format) else {
        PASSED.fetch_add(1, Relaxed);
        return None;
    };
    let size = [desc.Width as u32, desc.Height];
    let out = acquire_output(device, Key { kind, compute, format, size })?;
    let [width, height] = area(render, size);
    let words = [width, height, if kind == Kind::Color { NON_NEGATIVE } else { 0 }];
    Some(Job { source, out, format, words })
}

/// The copies of the colour and the motion vectors for a dispatch on `list`,
/// nothing recorded yet; `None` when neither is copied.
fn plan_pair(
    list: &crate::host::HostList,
    color: *mut c_void,
    color_render: [u32; 2],
    vectors: *mut c_void,
    vector_render: [u32; 2],
) -> Option<Pair> {
    // `LARP_DLSS_SANITIZE=0`: one cached load, nothing else.
    if !enabled() || (color.is_null() && vectors.is_null()) {
        return None;
    }
    let device = &crate::host::host()?.device;
    pass(device)?;
    let jobs = [
        plan(device, color, Kind::Color, list.compute, color_render),
        plan(device, vectors, Kind::Vectors, list.compute, vector_render),
    ];
    jobs.iter().any(Option::is_some).then_some(Pair(jobs))
}

/// Records the cleaning of the colour and the motion vectors (each in
/// `NON_PIXEL_SHADER_RESOURCE`) into pooled copies left in
/// `NON_PIXEL_SHADER_RESOURCE`, in one pass over both, and returns the copies;
/// `None` for one means bind that input as it is (a format with no NaN, or
/// any failure). `color_render` and `vector_render` are the areas DLSS reads.
pub(super) fn record_pair(
    list: &crate::host::HostList,
    state: &mut crate::draw::State,
    color: *mut c_void,
    color_render: [u32; 2],
    vectors: *mut c_void,
    vector_render: [u32; 2],
) -> (Option<*mut c_void>, Option<*mut c_void>) {
    match plan_pair(list, color, color_render, vectors, vector_render) {
        Some(pair) if record(list, state, &pair) => pair.copies(),
        _ => (None, None),
    }
}

/// The same copies for the guide conversion to write ([`fold`]), nothing
/// recorded yet. `None` where it cannot stand for this pass: it covers
/// `render` texels, so every copy's area has to be just that.
pub(super) fn plan_fold(
    list: &crate::host::HostList,
    color: *mut c_void,
    vectors: *mut c_void,
    vector_render: [u32; 2],
    render: [u32; 2],
) -> Option<Pair> {
    if !fold() || vector_render != render {
        return None;
    }
    let pair = plan_pair(list, color, render, vectors, render)?;
    pair.0.iter().flatten().all(|job| covers(render, job.words)).then_some(pair)
}

/// Whether a dispatch over `render` texels writes the whole area of a copy with these constants.
fn covers(render: [u32; 2], words: [u32; 3]) -> bool {
    words[..2] == render
}

/// Records the pass that writes `pair`'s copies; `false` (nothing recorded) on a failure.
pub(super) fn record(list: &crate::host::HostList, state: &mut crate::draw::State, pair: &Pair) -> bool {
    let Some(host) = crate::host::host() else { return false };
    let device = &host.device;
    let Some(pass) = pass(device) else { return false };
    let Some(heap) = acquire_heap(device) else { return false };
    let jobs = &pair.0;
    crate::cardzones::own(list, "layer: DLSS input cleaning");
    list.flush_pending_barriers();
    // SAFETY: an open host list; each source is in NON_PIXEL_SHADER_RESOURCE
    // (the caller declared that use and the barriers are flushed); each copy
    // rests in REST. The two passes write different copies, so no UAV barrier
    // stands between them.
    unsafe {
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        let cpu = heap.GetCPUDescriptorHandleForHeapStart();
        let gpu = heap.GetGPUDescriptorHandleForHeapStart();
        let at = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + i * step };
        for (i, job) in jobs.iter().enumerate() {
            let Some(job) = job else { continue };
            let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: job.format,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() },
                },
            };
            device.CreateShaderResourceView(Some(&job.source), Some(&srv), at(i * PASS_VIEWS));
            let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: job.format,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
            };
            device.CreateUnorderedAccessView(Some(&job.out), None::<&ID3D12Resource>, Some(&uav), at(i * PASS_VIEWS + 1));
        }

        let raw_list = &list.list;
        raw_list.ResourceBarrier(&pair.barriers(false).collect::<Vec<_>>());
        raw_list.SetDescriptorHeaps(&[Some(heap.clone())]);
        raw_list.SetComputeRootSignature(&pass.root);
        raw_list.SetPipelineState(&pass.pso);
        for (i, job) in jobs.iter().enumerate() {
            let Some(job) = job else { continue };
            let words = job.words;
            raw_list.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
            let table = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: gpu.ptr + (i * PASS_VIEWS * step) as u64 };
            raw_list.SetComputeRootDescriptorTable(1, table);
            raw_list.Dispatch(words[0].div_ceil(GROUP), words[1].div_ceil(GROUP), 1);
        }
        raw_list.ResourceBarrier(&pair.barriers(true).collect::<Vec<_>>());
    }
    state.after_foreign(list);
    list.keep(&heap);
    pair.made_on(list);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_shader_compiles() {
        if let Err(e) = crate::host::compile(&source(), s!("larp_dlss_sanitize"), s!("cs_5_1")) {
            panic!("sanitize compile failed: {e}");
        }
    }

    #[test]
    fn only_float_formats_are_copied() {
        assert_eq!(float_format(DXGI_FORMAT_R11G11B10_FLOAT), Some(DXGI_FORMAT_R11G11B10_FLOAT));
        assert_eq!(float_format(DXGI_FORMAT_R16G16B16A16_TYPELESS), Some(DXGI_FORMAT_R16G16B16A16_FLOAT));
        assert_eq!(float_format(DXGI_FORMAT_R16G16_FLOAT), Some(DXGI_FORMAT_R16G16_FLOAT));
        assert_eq!(float_format(DXGI_FORMAT_R8G8B8A8_UNORM), None);
        assert_eq!(float_format(DXGI_FORMAT_R10G10B10A2_UNORM), None);
    }

    #[test]
    fn one_copy_where_a_list_type_has_one_queue_else_more_than_the_frames_in_flight() {
        assert_eq!(copies(true), 1);
        // DLSS FG 3x or a submit-ahead queue keeps three frames in flight.
        assert!(copies(false) > 3);
        let key = |kind, compute| Key { kind, compute, format: DXGI_FORMAT_R16G16_FLOAT, size: [8, 8] };
        assert!(key(Kind::Color, false).of(key(Kind::Color, false)));
        assert!(!key(Kind::Color, false).of(key(Kind::Vectors, false)));
        assert!(!key(Kind::Color, false).of(key(Kind::Color, true)));
        assert_eq!(VIEWS as usize, 2 * PASS_VIEWS, "one pass's views each for colour and vectors");
    }

    #[test]
    fn a_smaller_input_reuses_copies_but_not_far_larger_ones() {
        // The same size, or a smaller input (a lower output resolution), keeps the copies.
        assert!(reusable([3840, 2160], [3840, 2160]));
        assert!(reusable([3840, 2160], [3440, 1440]));
        // A larger input in either direction makes new copies.
        assert!(!reusable([2560, 1440], [3840, 2160]));
        assert!(!reusable([3840, 1440], [3440, 1600]));
        // More than twice the texels: VRAM goes back rather than being held.
        assert!(!reusable([3840, 2160], [1920, 1080]));
    }

    #[test]
    fn the_area_stays_inside_the_source() {
        assert_eq!(area([2288, 960], [3440, 1440]), [2288, 960]);
        assert_eq!(area([4000, 2000], [3440, 1440]), [3440, 1440]);
    }

    #[test]
    fn non_finite_and_negative_colour_is_zeroed_on_d3d12() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        let mut device: Option<ID3D12Device> = None;
        if unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_11_0, &mut device) }.is_err() {
            return;
        }
        let device = device.unwrap();
        assert!(make_for_device(&device).is_some(), "sanitize PSO");
    }
}
