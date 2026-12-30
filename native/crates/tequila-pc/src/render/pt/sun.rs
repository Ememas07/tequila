// Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
pub fn needed() -> bool {
    super::switches::pt_sun_enabled()
}

pub const MAIN_DEPTH_ENTRY: u32 = 37;

pub(super) const CLOUD_BUF_MIN_BYTES: u64 = 588;
pub(super) const CLOUD_PROJ_MIN_BYTES: u64 = 576;

// Tiled sun shadow passes (CS_ShadowRenderTiledCascades and CS_ShadowRenderTiledMisc)
// always run on Series X / Series S and bind the global cloud shadow map (table 0, entry 39),
// cloud parameters (table 0, entry 9), and camera-relative cloud projection (table 1, entry 7).
const TILED_HASHES: [u64; 6] = [
    0x191ecaed66eea3b1,
    0x65de113e23fa4fdd,
    0x804b342cb4b9d1e9,
    0x922e1d0ee1e19a85,
    0xab5455fc6abb804f,
    0xbe6ce5d849d51127,
];

const HASHES: [u64; 28] = [
    0x1250dc0656b3c091,
    0x17829ac71aab4e8d,
    0x221925bf9ed4e06e,
    0x22f3f0f74693bff9,
    0x43ce3255529b200a,
    0x534b3645dd344ab2,
    0x693d1d787d4a22eb,
    0x7ec122fc9eedf367,
    0x813783478ebb80e6,
    0x881646f629ed5b13,
    0x9701445db7a7e2f9,
    0x9ad3577822ed8af2,
    0xa0544eac81df1fc8,
    0xa1b20bc47e3c9597,
    0xa41f0b553a07e79d,
    0xa96bb7e19625fc8d,
    0xafeea48bbb9913ad,
    0xb1e1f8b58b12a8bb,
    0xba263b6ab4b6d619,
    0xc2d3fdeffa839418,
    0xd4c32d1ea3b676be,
    0xd50c03da6d935d87,
    0xe8c962358d862e3f,
    0xe9c39e7efe3c508d,
    0xf656e96a62bb116b,
    0xfb515ca95d694c18,
    0xff6a098566877642,
    0xffd9788ba9fec033,
];

pub fn trace(hash: &str) -> Option<&str> {
    let key = u64::from_str_radix(hash, 16).ok()?;
    HASHES.binary_search(&key).ok().map(|_| hash)
}

use crate::render::{
    engine::Pipe,
    frames, hooks,
    recorder::{Recorder, Renderer},
    records::Says,
    textures::Tex,
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

// Where the title's sun shadow traces that apply the clouds themselves bind the camera-relative cloud
// projection in table 1. The map (39) and the parameters (9) are in the same place of table 0 in all.
// The distant traces are in neither list: they bind no clouds and keep those a main trace left.

// RT sun shadow variants whose cloud projection CBV is bound at table 1, entry 13 (+416).
const CLOUD_PROJ_ENTRY_13: [u64; 10] = [
    0x43ce3255529b200a,
    0x881646f629ed5b13,
    0x9701445db7a7e2f9,
    0x9ad3577822ed8af2,
    0xa96bb7e19625fc8d,
    0xb1e1f8b58b12a8bb,
    0xc2d3fdeffa839418,
    0xd50c03da6d935d87,
    0xe9c39e7efe3c508d,
    0xf656e96a62bb116b,
];

/// Whether the tiled passes' clouds of frame `world` serve better than those a trace captured in frame
/// `own`. A camera-relative projection is only right for its own frame's camera.
fn takes_world(now: u64, own: Option<u64>, world: u64) -> bool {
    now.abs_diff(world) <= 2 && own.is_none_or(|own| now.abs_diff(own) > 1 || world > own)
}

// RT sun shadow variants whose cloud projection CBV is bound at table 1, entry 15 (+480).
const CLOUD_PROJ_ENTRY_15: [u64; 10] = [
    0x1250dc0656b3c091,
    0x221925bf9ed4e06e,
    0x22f3f0f74693bff9,
    0x534b3645dd344ab2,
    0x693d1d787d4a22eb,
    0x7ec122fc9eedf367,
    0x813783478ebb80e6,
    0xa41f0b553a07e79d,
    0xfb515ca95d694c18,
    0xffd9788ba9fec033,
];

/// The title's programs that light what a ray hits. All show the sun's air by height, a Texture1D that
/// CS_DirectionalLightTransmittanceLUT writes, at the same place of table 0.
const AIR_HASHES: [u64; 7] = [
    0x29dc558346584906,
    0x2fe078146e7045ff,
    0x5a51983c7d66607b,
    0xa53a7977fe762268,
    0xb80cd30e37e3fa05,
    0xba8d7e9186d13c60,
    0xbe14e72d86362031,
];
const AIR_ENTRY: u32 = 83;
/// How many frames the slot serves after one of them was seen: they need not all run in each frame, and a sun that
/// comes and goes would flicker. What the slot shows is looked at anew each time.
const AIR_FRAMES: u64 = 120;
/// `D3D12_SRV_DIMENSION_TEXTURE1D`
const ONE_DIMENSION: u32 = 2;

fn cloud_proj_entry(hash: u64) -> Option<u32> {
    if CLOUD_PROJ_ENTRY_13.binary_search(&hash).is_ok() {
        Some(13)
    } else if CLOUD_PROJ_ENTRY_15.binary_search(&hash).is_ok() {
        Some(15)
    } else {
        None
    }
}

#[derive(Default, Clone, Copy)]
struct CloudInputs {
    buffers: [(u64, u64); 2],
    texture: u32,
    bounce9: u32,
}

/// Why a frame's sun mask has no usable map of the clouds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(usize)]
pub(super) enum Gap {
    /// No sun trace of the title's was seen for this depth.
    #[default]
    Uncaptured,
    /// One was, but it and those before it bind no clouds.
    Cloudless,
    /// The clouds are of a frame too long ago.
    Expired,
    /// The slot shows no texture (now).
    NotShown,
    /// The texture is one the pass has in use already.
    InUse,
    /// The slot is not one of a texture that is there.
    BadSlot,
    /// The numbers beside the map are fewer than the program reads.
    Short,
    /// The numbers have no memory behind them.
    Unbacked,
}

impl Gap {
    const ALL: [Self; 8] = [
        Self::Uncaptured,
        Self::Cloudless,
        Self::Expired,
        Self::NotShown,
        Self::InUse,
        Self::BadSlot,
        Self::Short,
        Self::Unbacked,
    ];
}

#[derive(Default, Clone, Copy)]
pub(super) struct Inputs {
    /// The title's sun trace they are from.
    pub program: u64,
    /// Why there is no `cloud_texture`, where there is none.
    pub cloud_gap: Gap,
    pub buffers: [(u64, u64); 4],
    pub textures: [u32; 3],
    pub cloud_buffers: [(u64, u64); 2],
    pub cloud_texture: u32,
    /// The clouds are those of the tiled passes, and not of the trace.
    pub cloud_from_tiled: bool,
    /// The frame they were captured in, which carrying them on does not renew.
    pub cloud_frame: u64,
    pub bounce: [u32; 10],
}
static INPUTS: Mutex<[Option<(u32, u64, Inputs)>; 2]> = Mutex::new([None; 2]);
static WORLD_CLOUDS: Mutex<Option<(u64, CloudInputs)>> = Mutex::new(None);
static IC: Mutex<Option<(u64, [u32; 4])>> = Mutex::new(None);
static AIR: Mutex<Option<(u64, u32)>> = Mutex::new(None);

/// Capture only the verified compute programs. Never alter the title dispatch.
/// # Safety
/// Immediately after the dispatch on its recording thread, like Recorder::says.
pub(in crate::render) unsafe fn capture(rec: &mut Recorder, pipe: Pipe) {
    let Some(hash) = rec.hashes()[0] else { return };
    let cache = hash == 0xb957ea3d24638c72;
    let tiled = TILED_HASHES.binary_search(&hash).is_ok();
    let air = AIR_HASHES.binary_search(&hash).is_ok();
    if !cache && !tiled && !air && HASHES.binary_search(&hash).is_err() {
        return;
    }
    // (The bounced light reads the cache, the air and the clouds too, with or without the sun's rays.)
    if !super::live_inputs_needed() {
        return;
    }
    let r = rec.renderer();
    let slot = |rec: &mut Recorder, table, entry| {
        // SAFETY: the current table remains valid for this call.
        unsafe { rec.record_at(pipe, table, entry) }
            .and_then(hooks::pt_slot)
            .map(|s| r.views.of(s))
            .unwrap_or_default()
    };
    if cache {
        let slots = [20, 22, 8, 65].map(|entry| slot(rec, 0, entry));
        *IC.lock().unwrap_or_else(|e| e.into_inner()) = Some((frames::now(), slots));
        return;
    }
    if air {
        let slot = slot(rec, 0, AIR_ENTRY);
        if slot != 0 {
            *AIR.lock().unwrap_or_else(|e| e.into_inner()) = Some((frames::now(), slot));
        }
        // These two have the light elsewhere.
        if matches!(hash, 0x29dc558346584906 | 0xb80cd30e37e3fa05) {
            return;
        }
        // SAFETY: as for the slots.
        let (light, scale) = unsafe { (rec.bytes_at(pipe, 1, 1), rec.bytes_at(pipe, 0, 26)) };
        if let (Some(light), Some(scale)) = (light, scale) {
            tell_title_sun(&r, light, scale);
        }
        return;
    }
    if tiled {
        // SAFETY: as for the slots.
        if let Some(place) = unsafe { rec.bytes_at(pipe, 1, 9) } {
            tell_cloud_origin(&r, place);
        }
        let cloud_buf = unsafe { rec.bytes_at(pipe, 0, 9) };
        let cloud_proj = unsafe { rec.bytes_at(pipe, 1, 7) };
        let cloud_tex = slot(rec, 0, 39);
        let bounce9 = slot(rec, 0, 9);
        if let (Some(buf), Some(proj)) = (cloud_buf, cloud_proj)
            && buf.1 >= CLOUD_BUF_MIN_BYTES
            && proj.1 >= CLOUD_PROJ_MIN_BYTES
            && cloud_tex != 0
        {
            *WORLD_CLOUDS.lock().unwrap_or_else(|e| e.into_inner()) = Some((
                frames::now(),
                CloudInputs {
                    buffers: [buf, proj],
                    texture: cloud_tex,
                    bounce9,
                },
            ));
        }
        return;
    }
    let Some(Says::Shader { resource, .. }) = (unsafe { rec.says(pipe, 0, MAIN_DEPTH_ENTRY) }) else {
        return;
    };
    let Some(depth) = r.textures.get(resource.object) else {
        return;
    };
    let now = frames::now();
    let mut slots = INPUTS.lock().unwrap_or_else(|e| e.into_inner());
    let at = slots
        .iter()
        .position(|x| x.is_some_and(|(id, _, _)| id == depth.id))
        .unwrap_or_else(|| usize::from(slots[1].map(|s| s.1) < slots[0].map(|s| s.1)));
    let prev = slots[at]
        .filter(|(id, frame, _)| *id == depth.id && now.abs_diff(*frame) <= 1)
        .map(|(_, _, inputs)| inputs);
    let mut inputs = Inputs { program: hash, ..Default::default() };
    for (i, entry) in [70, 10, 1, 21].into_iter().enumerate() {
        if let Some((address, bytes)) = unsafe { rec.bytes_at(pipe, 0, entry) } {
            inputs.buffers[i] = (address, bytes);
        }
    }
    inputs.textures = [45, 43, 25].map(|entry| slot(rec, 0, entry));
    if let Some(proj_entry) = cloud_proj_entry(hash) {
        let cloud_buf = unsafe { rec.bytes_at(pipe, 0, 9) };
        let cloud_proj = unsafe { rec.bytes_at(pipe, 1, proj_entry) };
        let cloud_tex = slot(rec, 0, 39);
        if let (Some(buf), Some(proj)) = (cloud_buf, cloud_proj)
            && cloud_tex != 0
        {
            if buf.1 >= CLOUD_BUF_MIN_BYTES && proj.1 >= CLOUD_PROJ_MIN_BYTES {
                inputs.cloud_buffers = [buf, proj];
                inputs.cloud_texture = cloud_tex;
                inputs.cloud_frame = now;
            } else {
                inputs.cloud_gap = Gap::Short;
            }
        }
        let bounce9 = slot(rec, 0, 9);
        if bounce9 != 0 {
            inputs.bounce[9] = bounce9;
        }
    }
    if inputs.cloud_texture == 0
        && let Some(prev) = prev
    {
        inputs.cloud_buffers = prev.cloud_buffers;
        inputs.cloud_texture = prev.cloud_texture;
        inputs.cloud_frame = prev.cloud_frame;
        if inputs.bounce[9] == 0 {
            inputs.bounce[9] = prev.bounce[9];
        }
    }
    slots[at] = Some((depth.id, now, inputs));
}

pub(super) fn for_depth(r: &Renderer, depth: u32, used: &mut Vec<Arc<Tex>>) -> Inputs {
    let now = frames::now();
    let mut live = INPUTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .flatten()
        .find(|(id, frame, _)| *id == depth && now.abs_diff(*frame) <= 1)
        .map(|v| v.2)
        .unwrap_or_default();
    if live.program != 0 && live.cloud_gap == Gap::Uncaptured {
        live.cloud_gap = Gap::Cloudless;
    }
    let own = (live.cloud_texture != 0).then_some(live.cloud_frame);
    if let Some((frame, clouds)) = *WORLD_CLOUDS.lock().unwrap_or_else(|e| e.into_inner())
        && takes_world(now, own, frame)
    {
        live.cloud_buffers = clouds.buffers;
        live.cloud_texture = clouds.texture;
        live.cloud_from_tiled = true;
        if clouds.bounce9 != 0 {
            live.bounce[9] = clouds.bounce9;
        }
    } else if own.is_some_and(|own| now.abs_diff(own) > 1) {
        live.cloud_texture = 0;
        live.cloud_gap = Gap::Expired;
        live.bounce[9] = 0;
    }
    if let Some((frame, ic)) = *IC.lock().unwrap_or_else(|e| e.into_inner())
        && now.abs_diff(frame) <= 4
    {
        live.bounce[..4].copy_from_slice(&ic);
    }
    if let Some((frame, air)) = *AIR.lock().unwrap_or_else(|e| e.into_inner())
        && now.abs_diff(frame) <= AIR_FRAMES
    {
        live.bounce[6] = air;
    }
    let surfaces = used.len();
    let clouds = live.textures.len();
    let air = clouds + 2;
    let [_, _, _, atlas, _, _, air_slot, ..] = &mut live.bounce;
    for (i, slot) in live
        .textures
        .iter_mut()
        .chain([&mut live.cloud_texture, atlas, air_slot])
        .enumerate()
    {
        if *slot == 0 {
            continue;
        }
        let Some((_, words, tex)) = r.views.texture_shown(*slot) else {
            *slot = 0;
            if i == clouds {
                live.cloud_gap = Gap::NotShown;
            }
            continue;
        };
        // The table of the slots knows no Texture1D, so this is the air's check. One of ours is also brought to be read.
        if i == air && (words[1] != ONE_DIMENSION || tex.is_none()) {
            *slot = 0;
            continue;
        }
        if let Some(tex) = tex {
            if used.iter().take(surfaces).any(|t| t.id == tex.id) {
                *slot = 0;
                if i == clouds {
                    live.cloud_gap = Gap::InUse;
                }
                continue;
            }
            if !used.iter().any(|t| t.id == tex.id) {
                used.push(tex);
            }
        }
    }
    live
}

pub fn has_cache() -> bool {
    IC.lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|(f, slots)| frames::now().abs_diff(f) <= 4 && !slots.contains(&0))
}

/// Counts the frames whose sun mask wanted the clouds and had no usable map of them.
#[derive(Default)]
struct Gaps {
    frames: u32,
    missing: [u32; Gap::ALL.len()],
    told: Option<Instant>,
}

impl Gaps {
    const PAUSE: Duration = Duration::from_secs(30);

    /// How many frames lacked the map for each reason, and of how many, when it is time to tell.
    fn frame(&mut self, now: Instant, missing: Option<Gap>) -> Option<([u32; Gap::ALL.len()], u32)> {
        self.frames = self.frames.saturating_add(1);
        if let Some(why) = missing {
            let count = &mut self.missing[why as usize];
            *count = count.saturating_add(1);
        }
        if self.missing.iter().all(|&n| n == 0) || self.told.is_some_and(|told| now.duration_since(told) < Self::PAUSE) {
            return None;
        }
        self.told = Some(now);
        Some((std::mem::take(&mut self.missing), std::mem::take(&mut self.frames)))
    }
}

/// The reasons that occurred, each with its number of frames.
fn reasons(missing: &[u32]) -> String {
    let there = Gap::ALL.iter().zip(missing).filter(|&(_, &n)| n != 0);
    there.map(|(why, n)| format!("{why:?} {n}")).collect::<Vec<_>>().join(", ")
}

/// `program` is the title's sun trace of this frame, 0 if none was seen.
pub(super) fn tell_gaps(missing: Option<Gap>, program: u64) {
    static GAPS: Mutex<Option<Gaps>> = Mutex::new(None);
    let mut gaps = GAPS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((missing, frames)) = gaps.get_or_insert_default().frame(Instant::now(), missing) {
        let why = reasons(&missing);
        let missing: u32 = missing.iter().sum();
        tracing::info!(missing, frames, why, last_program = format_args!("{program:016x}"), "Native PT: the sun mask had no usable cloud map, so the title's own mask gave the clouds");
    }
}

/// The clouds' share (0x114), their value outside the map (0x244) and the sun's colour, told when they
/// have changed, and not more often than every few seconds.
#[derive(Default)]
struct Told {
    looked: Option<Instant>,
    last: Option<[f32; 5]>,
}

impl Told {
    const PAUSE: Duration = Duration::from_secs(5);

    fn due(&mut self, now: Instant) -> bool {
        let due = self.looked.is_none_or(|at| now.duration_since(at) >= Self::PAUSE);
        if due {
            self.looked = Some(now);
        }
        due
    }

    fn news(&mut self, is: [f32; 5]) -> bool {
        let same = |(was, is): (&f32, &f32)| {
            was.to_bits() == is.to_bits() || (was - is).abs() <= 0.02 * was.abs().max(is.abs()).max(0.05)
        };
        let news = !self.last.is_some_and(|last| last.iter().zip(&is).all(same));
        if news {
            self.last = Some(is);
        }
        news
    }
}

pub(super) fn tell_light(r: &Renderer, frame: &super::Frame<'_>, live: &Inputs) {
    static TOLD: Mutex<Option<Told>> = Mutex::new(None);
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let told = told.get_or_insert_default();
    let (at, bytes) = live.cloud_buffers[0];
    if live.cloud_texture == 0 || bytes < 0x248 || !told.due(Instant::now()) {
        return;
    }
    let at = r.space.title_address(at);
    let read = |offset| {
        let mut word = [0u8; 4];
        // SAFETY: the word has room for its four bytes. They are only for people to look at.
        unsafe { r.space.read(at + offset, word.as_mut_ptr(), 4) }.then(|| f32::from_le_bytes(word))
    };
    let (Some(share), Some(outside)) = (read(0x114), read(0x244)) else {
        return;
    };
    let [red, green, blue] = frame.sun_color;
    if told.news([share, outside, red, green, blue]) {
        tracing::info!(
            share,
            outside,
            sun = ?frame.sun_color,
            bounce_sun_clouds = frame.params.bounce_sun_clouds,
            "Native PT: clouds before the sun"
        );
    }
}

/// Numbers of the title's constants, only for people to look at. `None`: they are not there.
fn floats<const N: usize>(r: &Renderer, (at, bytes): (u64, u64), offset: u64) -> Option<[f32; N]> {
    let mut found = [0f32; N];
    let len = size_of_val(&found) as u64;
    if bytes < offset + len {
        return None;
    }
    let at = r.space.title_address(at) + offset;
    // SAFETY: `found` has room for them, and any bits are a number.
    unsafe { r.space.read(at, found.as_mut_ptr().cast(), len) }.then_some(found)
}

/// The title's own sun for what its rays hit (5a51983c7d66607b), to compare with `sun` of `tell_light`.
fn tell_title_sun(r: &Renderer, light: (u64, u64), scale: (u64, u64)) {
    static TOLD: Mutex<Option<Told>> = Mutex::new(None);
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let told = told.get_or_insert_default();
    if !told.due(Instant::now()) {
        return;
    }
    if let (Some(rgb), Some([scale])) = (floats::<3>(r, light, 316), floats::<1>(r, scale, 180))
        && told.news([rgb[0], rgb[1], rgb[2], scale, 0.0])
    {
        tracing::info!(?rgb, scale, "Native PT: the title's sun for what its rays hit");
    }
}

/// What the tiled sun passes add to a pixel's place before they look up the clouds (191ecaed66eea3b1).
/// The sun's program takes it for nothing (`CloudCover` in pt_sun_shadow.hlsl).
fn tell_cloud_origin(r: &Renderer, place: (u64, u64)) {
    static TOLD: Mutex<Option<Told>> = Mutex::new(None);
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let told = told.get_or_insert_default();
    if !told.due(Instant::now()) {
        return;
    }
    if let Some(origin @ [x, y, z]) = floats::<3>(r, place, 48)
        && told.news([x, y, z, 0.0, 0.0])
    {
        tracing::info!(?origin, "Native PT: origin of the clouds' projection, expected to be zero");
    }
}

pub(super) fn reset() {
    *INPUTS.lock().unwrap_or_else(|e| e.into_inner()) = [None; 2];
    *WORLD_CLOUDS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *IC.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *AIR.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trace_shows_its_clouds_where_it_binds_them() {
        for list in [&TILED_HASHES[..], &HASHES, &CLOUD_PROJ_ENTRY_13, &CLOUD_PROJ_ENTRY_15] {
            assert!(list.windows(2).all(|pair| pair[0] < pair[1]));
        }
        // All 20 of the two lists are among the traces, and none is in both.
        let of = |entry| HASHES.iter().filter(|&&h| cloud_proj_entry(h) == entry).count();
        assert_eq!([of(Some(15)), of(Some(13)), of(None)], [10, 10, 8]);
        assert_eq!(cloud_proj_entry(0x1250dc0656b3c091), Some(15)); // RTShadowTrace32TemporalHQ_Tiled
        assert_eq!(cloud_proj_entry(0x43ce3255529b200a), Some(13)); // RTShadowTrace32TemporalHQ
        for distant in [0x17829ac71aab4e8d, 0xa1b20bc47e3c9597, 0xafeea48bbb9913ad, 0xe8c962358d862e3f] {
            assert_eq!(cloud_proj_entry(distant), None);
        }
    }

    #[test]
    fn the_air_is_taken_from_programs_of_its_own() {
        assert!(AIR_HASHES.windows(2).all(|pair| pair[0] < pair[1]));
        for hash in AIR_HASHES {
            assert!(HASHES.binary_search(&hash).is_err() && TILED_HASHES.binary_search(&hash).is_err());
            assert_ne!(hash, 0xb957ea3d24638c72);
        }
        assert_eq!(ONE_DIMENSION, windows::Win32::Graphics::Direct3D12::D3D12_SRV_DIMENSION_TEXTURE1D.0 as u32);
    }

    #[test]
    fn clouds_carried_from_frame_to_frame_grow_old() {
        assert!(takes_world(9, None, 9) && takes_world(9, None, 7));
        assert!(!takes_world(9, None, 6), "too old itself");
        assert!(!takes_world(9, Some(9), 9), "the trace's own are as new");
        assert!(takes_world(9, Some(8), 9), "last frame's camera");
        assert!(!takes_world(9, Some(8), 8));
        assert!(takes_world(9, Some(5), 7), "nobody captured the trace's anew");
    }

    #[test]
    fn frames_without_a_cloud_map_are_told_now_and_then() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut gaps = Gaps::default();
        let mut frame = |seconds, why| gaps.frame(at(seconds), why).map(|(missing, frames)| (reasons(&missing), frames));
        assert_eq!(frame(0, None), None);
        assert_eq!(frame(1, Some(Gap::Cloudless)), Some(("Cloudless 1".into(), 2)));
        assert_eq!(frame(2, Some(Gap::Unbacked)), None);
        assert_eq!(frame(3, Some(Gap::Uncaptured)), None);
        assert_eq!(frame(31, None), Some(("Uncaptured 1, Unbacked 1".into(), 3)), "the last ones are not lost");
        assert_eq!(frame(90, None), None, "nothing to tell");
        assert!(Gap::ALL.iter().enumerate().all(|(i, &why)| why as usize == i));
    }

    #[test]
    fn the_clouds_are_told_when_they_change() {
        let start = Instant::now();
        let mut told = Told::default();
        assert!(told.due(start) && !told.due(start + Duration::from_secs(4)));
        assert!(told.due(start + Duration::from_secs(5)));
        assert!(told.news([0.5, 0.2, 9.0, 8.0, 7.0]));
        assert!(!told.news([0.5, 0.2005, 9.1, 8.0, 7.0]));
        assert!(told.news([0.5, 0.25, 9.0, 8.0, 7.0]));
        assert!(told.news([f32::NAN, 0.25, 9.0, 8.0, 7.0]));
        assert!(!told.news([f32::NAN, 0.25, 9.0, 8.0, 7.0]));
    }
}
