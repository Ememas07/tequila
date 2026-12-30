//! VK v0.9.2 (GPL-3.0-or-later). Snapshot the water prepass and the two
//! reflection resolves on the direct queue, before their storage is reused.
//! Native table entries are 32 bytes (eight of VK's dwords).
use super::*;
use super::super::passes::{Seen, turn_pair};
use super::switches::Distance;

const PREPASS: [u64; 2] = [0x0494_59e0_c78e_0d50, 0x1127_6d0c_8bbe_180a];
const RESOLVE: u64 = 0x9a33_a94e_2820_9a2f;
const FALLBACK: u64 = 0x441c_0b39_40dd_fa2d;
const SURFACE: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const GRID: DXGI_FORMAT = DXGI_FORMAT_R32G32B32A32_FLOAT;
const METRES: DXGI_FORMAT = DXGI_FORMAT_R16_FLOAT;
const VECTORS: DXGI_FORMAT = DXGI_FORMAT_R16G16_FLOAT;

const KEEP_WATER: u32 = 1 << 13;
const WATER: u32 = 1 << 14;
const KEEP_RAYS: u32 = 1 << 15;
const SCENE_RAYS: u32 = 1 << 16;
const WATER_RAYS: u32 = 1 << 17;
const MOTION: u32 = 1 << 18;
const OBJECTS: u32 = 1 << 19;
/// Where panes have guides of their own, and their depth (`rr_glass.rs`).
const GLASS: u32 = 1 << 20;
/// While rays are kept: a number below nought is a distance too (`MIRROR` says so as well).
const UNSIGNED: u32 = 1 << 24;

/// For so many frames a snapshot still counts, as the older copy does (`rr_hit.rs`): a picture may be recorded before what is kept for it. The card has
/// the right one by then, or says by its stamp how old it is. `RAYS_AGE` of the program.
const AGE: u64 = 4;

fn water() -> bool {
    switches::now().water
}

/// The new distances of solid things. (Water has no older copy: its own are taken with either.)
fn rays() -> bool {
    switches::now().hit_distance == Distance::New
}

pub(super) fn motion() -> bool {
    switches::now().motion()
}

type Pair = [ID3D12Resource; 2];
type Pool = Cache<[u32; 2], Pair>;

#[derive(Clone, Copy, PartialEq)]
struct Picture {
    frame: u64,
    depth: u32,
    render: [u32; 2],
}

impl Picture {
    /// How many frames lie between them, if this may still stand for `other`.
    fn apart(&self, other: &Picture) -> Option<u64> {
        let frames = self.frame.abs_diff(other.frame);
        (self.depth == other.depth && self.render == other.render && frames <= AGE).then_some(frames)
    }
}

struct Prepass {
    picture: Picture,
    source: Option<Weak<Tex>>,
    turn: u32,
    ready: bool,
    resolved: Option<bool>, // true for the primary resolve, false for the fallback
}

#[derive(Default)]
struct Pending {
    view: Option<Picture>,
    /// Of each view the last one kept.
    scenes: Vec<Picture>,
    water: Option<Prepass>,
    ambiguous: Option<u64>,
    turn: u32,
}

impl Pending {
    /// The last scene kept for a picture like this one.
    fn scene(&self, picture: &Picture) -> Option<u64> {
        self.scenes.iter().find(|s| s.depth == picture.depth)?.apart(picture)
    }

    /// What is kept of the view with this depth now, or that nothing is. The others keep theirs.
    fn keep_scene(&mut self, depth: u32, frame: u64, kept: Option<Picture>) {
        self.scenes.retain(|s| s.depth != depth && s.frame.abs_diff(frame) <= AGE);
        self.scenes.extend(kept);
    }

    fn begin(&mut self, picture: Picture, source: Option<Weak<Tex>>) -> Option<u32> {
        if self.water.as_ref().is_some_and(|w| w.picture.frame == picture.frame) {
            self.water = None;
            self.ambiguous = Some(picture.frame);
        }
        if self.ambiguous == Some(picture.frame) {
            return None;
        }
        self.turn = (self.turn + 1) & 3;
        self.water = Some(Prepass { picture, source, turn: self.turn, ready: false, resolved: None });
        Some(self.turn)
    }
}

static PENDING: LazyLock<Mutex<Pending>> = LazyLock::new(Default::default);
static SURFACES_KEPT: Mutex<Pool> = Mutex::new(Cache::new());
static SCENE: Mutex<Views<[u32; 2], Pair>> = Mutex::new(Views::new());
static WET: Mutex<Pool> = Mutex::new(Cache::new());
static MOVEMENT: Mutex<Cache<[u32; 2], ID3D12Resource>> = Mutex::new(Cache::new());

pub(super) fn poll(retire: bool, pressure: bool, through: impl Fn(Instant) -> bool) {
    for pool in [&SURFACES_KEPT, &WET] {
        let done = held(pool).poll(retire, pressure, &through);
        drop(done);
    }
    let done = held(&SCENE).poll(retire, pressure, &through);
    drop(done);
    let done = held(&MOVEMENT).poll(retire, pressure, through);
    drop(done);
}

// Each lease spans recording, including the overlapping NGX list. GPU stamps
// reject a writer more than AGE frames old, or a later one, whatever the CPU matched.
#[derive(Default)]
pub(super) struct Snapshots {
    surface: Option<Arc<Pair>>,
    scene: Option<Arc<Pair>>,
    wet: Option<Arc<Pair>>,
    turn: u32,
    stamp: u32,
    /// The scene's was recorded for another frame than this.
    late: bool,
}

fn stamp(frame: u64) -> u32 {
    (frame % 0xff_ffff) as u32 + 1 // exactly representable as float
}

pub(super) fn take(w: &Wanted, frame: u64) -> Snapshots {
    let picture = Picture { frame, depth: w.depth.id, render: w.render };
    let mut pending = held(&PENDING);
    pending.view = Some(picture);
    let mut result = Snapshots { stamp: stamp(frame), ..Default::default() };
    // (It stays: the next picture may come before its own.)
    if rays() && let Some(frames) = pending.scene(&picture) {
        result.scene = held(&SCENE).of(picture.depth).and_then(|c| c.acquire(|s| *s == w.render));
        result.late = frames != 0;
    }
    if let Some(pre) = pending.water.take().filter(|p| p.picture == picture && p.ready) {
        result.turn = pre.turn;
        result.surface = held(&SURFACES_KEPT).acquire(|s| *s == w.render);
        if pre.resolved.is_some() {
            result.wet = held(&WET).acquire(|s| *s == w.render);
        }
    }
    result
}

fn pair(device: &ID3D12Device, pool: &'static Mutex<Pool>, render: [u32; 2], surface: bool) -> Option<Arc<Pair>> {
    pair_in(device, &mut held(pool), render, surface)
}

fn pair_in(device: &ID3D12Device, cache: &mut Pool, render: [u32; 2], surface: bool) -> Option<Arc<Pair>> {
    if let Some(lease) = cache.acquire(|s| *s == render) {
        return Some(lease);
    }
    let make = |size, format| texture(device, size, format).ok();
    let pair = if surface {
        [make(render, SURFACE)?, make(render, DXGI_FORMAT_R32_FLOAT)?]
    } else {
        [make([1, 1], GRID)?, make(render, METRES)?]
    };
    Some(cache.install(render, pair))
}

// The auxiliary modes write u0 and optionally u3. Unused UAV slots must
// still have descriptors in Native's fixed table. No additional scratch.
fn auxiliary(device: &ID3D12Device, batch: &Batch, words: &[u32; WORDS], reads: &[Option<Seen>; READS as usize],
    first: Seen, other: Option<Seen>, buffers: [u64; 2]) -> Option<()> {
    let mut slot = held(&PASS);
    let pass = slot.as_mut()?;
    let outputs = [Some(first.0), other.map(|s| s.0)];
    let mut writes = [first; 5];
    writes[3] = other.unwrap_or(first);
    turn_pair(batch.list, outputs, Is::Home, Is::Written);
    pass.run_with(device, batch, words, reads, &writes, &buffers, [words[0], words[1]].map(|n| n.div_ceil(8)));
    turn_pair(batch.list, outputs, Is::Written, Is::Home);
    Some(())
}

impl Recorder {
    // SAFETY: as for tell_of_rays. Accept only a whole 2D view of plane and mip zero.
    unsafe fn reflection_view(&mut self, pipe: Pipe, slot: u8, entry: u32, write: bool) -> Option<(Arc<Tex>, DXGI_FORMAT)> {
        let (object, desc) = match unsafe { self.says(pipe, slot, entry) }? {
            Says::Shader { resource, desc } if !write => (resource.object, desc),
            Says::Unordered { resource, desc } if write => (resource.object, desc),
            _ => return None,
        };
        let tex = self.shared().textures.get(object)?;
        let (v, part) = tex.view(desc.as_ref(), write)?;
        let channels = if v[0] == 28 { 0xfff } else { 7 };
        let swizzled = !write && (v[2] ^ D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING) & channels != 0;
        if swizzled || v[1] != D3D12_SRV_DIMENSION_TEXTURE2D.0 as u32 || part.first_mip != 0 || part.plane != 0 || tex.title.samples > 1 || tex.title.depth != 1 {
            return None;
        }
        Some((tex, DXGI_FORMAT(v[0] as i32)))
    }

    unsafe fn capture_water(&mut self, pipe: Pipe) -> Option<()> {
        let r = self.shared();
        let frame = r.space.frames();
        // SAFETY: the prepass has just used these descriptors.
        let (surface, sf) = unsafe { self.reflection_view(pipe, 1, 9, false) }?;
        let (depth, df) = unsafe { self.reflection_view(pipe, 1, 3, false) }?;
        let render = size(&surface);
        if sf != SURFACE || !matches!(df.0, 21 | 41 | 56) || size(&depth) != render {
            return None;
        }
        let view = held(&PENDING).view.filter(|v| v.render == render && frame.saturating_sub(v.frame) <= FRESH)?;
        let scene = unsafe { self.reflection_view(pipe, DEPTH.0, DEPTH.1, false) };
        let picture = Picture { frame, render, depth: scene.map_or(view.depth, |s| s.0.id) };
        let source = unsafe { self.reflection_view(pipe, 1, 15, true) }
            .filter(|s| s.1 == VECTORS).map(|s| Arc::downgrade(&s.0));
        let turn = held(&PENDING).begin(picture, source)?;
        let kept = pair(&r.device, &SURFACES_KEPT, render, true)?;
        let mut constants = words(render, None, KEEP_WATER, [0; 2], [0.0; 2]);
        constants[21] = turn;
        let mut inputs = [None; READS as usize];
        inputs[9] = Some((&surface.resource, sf));
        inputs[10] = Some((&depth.resource, df));
        let mut recorded = None;
        // SAFETY: both sources are visited on this list and the cache retains the destinations.
        unsafe {
            self.aside_at(&[surface.clone(), depth.clone()], &[], |list| {
                recorded = auxiliary(&r.device, &Batch::new(list), &constants, &inputs,
                    (&kept[0], SURFACE), Some((&kept[1], DXGI_FORMAT_R32_FLOAT)), [r.nothing.va; 2]);
            }).then_some(())?;
        }
        recorded?;
        let mut pending = held(&PENDING);
        pending.water.as_mut().filter(|p| p.picture == picture && p.turn == turn)?.ready = true;
        Some(())
    }

    unsafe fn capture_rays(&mut self, pipe: Pipe, hash: u64) -> Option<()> {
        let r = self.shared();
        let frame = r.space.frames();
        let solid = super::super::rr_hit::resolve_of(hash);
        let scene = solid.is_some();
        let mirror = solid.is_some_and(|s| s.1 == super::super::rr_hit::Kind::MirrorDepth);
        // SAFETY: the resolve has just used these entries. On water only
        // accept the prepass UAV itself, wherever the resolve reads it.
        let (picture, from, format) = if let Some((entry, _)) = solid {
            let (depth, _) = unsafe { self.reflection_view(pipe, DEPTH.0, DEPTH.1, false) }?;
            let (from, format) = unsafe { self.reflection_view(pipe, 1, entry, false) }?;
            (Picture { frame, render: size(&depth), depth: depth.id }, from, format)
        } else {
            let (picture, source) = {
                let pending = held(&PENDING);
                let pre = pending.water.as_ref().filter(|p| p.picture.frame == frame && p.ready && p.resolved != Some(true))?;
                (pre.picture, Tex::in_books(pre.source.as_ref()?)?)
            };
            let (from, format) = (0..16).filter_map(|i| unsafe { self.reflection_view(pipe, 1, i, false) })
                .find(|(tex, f)| Arc::ptr_eq(tex, &source) && *f == VECTORS)?;
            (picture, from, format)
        };
        if !matches!(format.0, 10 | 34 | 41 | 54) && !(scene && super::super::rr_hit::formats(hash).contains(&(format.0 as u32))) {
            return None;
        }
        let va = if mirror {
            // One for each pixel: its size is not asked for.
            if size(&from).iter().zip(picture.render).any(|(s, r)| *s < r) {
                return None;
            }
            r.nothing.va
        } else {
            let (address, len) = unsafe { self.bytes_at(pipe, 0, 129) }?;
            if len < 8 || address & 3 != 0 || !r.space.backed(address, 8) {
                return None;
            }
            r.space.va(address)
        };
        if va == 0 {
            return None;
        }
        let kept = if scene {
            pair_in(&r.device, held(&SCENE).place(picture.depth, frame, switches::now().view_captures), picture.render, false)?
        } else {
            pair(&r.device, &WET, picture.render, false)?
        };
        let kind = if mirror { MIRROR } else if scene && hash != super::super::rr_hit::RESOLVE { UNSIGNED } else { 0 };
        let mut constants = words(picture.render, None, KEEP_RAYS | kind, size(&from), [0.0; 2]);
        constants[20] = stamp(frame);
        let mut inputs = [None; READS as usize];
        inputs[4] = Some((&from.resource, format));
        let mut recorded = None;
        // SAFETY: same constant range as the title, checked above. The lease covers recording.
        unsafe {
            self.aside_at(std::slice::from_ref(&from), &[], |list| {
                recorded = auxiliary(&r.device, &Batch::new(list), &constants, &inputs,
                    (&kept[0], GRID), Some((&kept[1], METRES)), [va; 2]);
            }).then_some(())?;
        }
        recorded?;
        if scene {
            let there = super::super::rr_hit::keep(picture.depth, hash, frame, || held(&PENDING).keep_scene(picture.depth, frame, Some(picture)));
            return there.then_some(());
        } else {
            held(&PENDING).water.as_mut().filter(|p| p.picture == picture)?.resolved = Some(hash == RESOLVE);
        }
        Some(())
    }

    pub(super) unsafe fn capture_reflections(&mut self, pipe: Pipe, hash: u64) -> bool {
        let scene = super::super::rr_hit::resolve_of(hash).is_some();
        let wanted = || if scene { rays() } else { water() && (PREPASS.contains(&hash) || switches::now().hit_distance != Distance::Off) };
        if pipe != Pipe::Compute || !super::super::dlss::has_dlss() || !super::super::rr::on() || super::super::raw::goes() || !wanted() {
            return false;
        }
        let r = self.shared();
        watch(r);
        if ahead(&r.device).is_err() {
            return false;
        }
        // SAFETY: immediately behind the identified dispatch.
        unsafe {
            if PREPASS.contains(&hash) {
                self.capture_water(pipe).is_some()
            } else {
                self.capture_rays(pipe, hash).is_some()
            }
        }
    }
}

/// The view with this depth has no scene now. Those of others stay.
pub(super) fn forget(depth: u32, frame: u64) {
    held(&PENDING).keep_scene(depth, frame, None);
}

pub(super) fn water_pass(hash: u64) -> bool {
    PREPASS.contains(&hash) || matches!(hash, RESOLVE | FALLBACK)
}

impl Snapshots {
    pub(super) fn bind<'a>(&'a self, reads: &mut [Option<Seen<'a>>; READS as usize], constants: &mut [u32; WORDS]) {
        constants[20] = self.stamp;
        constants[21] = self.turn;
        if let Some(scene) = &self.scene {
            reads[4] = Some((&scene[1], METRES));
            reads[12] = Some((&scene[0], GRID));
            constants[15] |= SCENE_RAYS;
        }
        if let Some(surface) = &self.surface
            && reads[6].is_some() && constants[15] & DEPTH_INVERTED != 0
        {
            reads[9] = Some((&surface[0], SURFACE));
            reads[10] = Some((&surface[1], DXGI_FORMAT_R32_FLOAT));
            constants[15] |= WATER;
            if let Some(wet) = &self.wet {
                reads[11] = Some((&wet[1], METRES));
                reads[13] = Some((&wet[0], GRID));
                constants[15] |= WATER_RAYS;
            }
        }
    }
}

/// What pictures went without, since the log last said so.
#[derive(Default)]
struct Counts {
    pictures: u64,
    said: bool,
    /// No distances at all; those of another frame; no camera of this very frame; none of the frame before; no motion for whatever reason.
    without: [u64; 5],
}

impl Counts {
    const OFTEN: u64 = 3600;

    /// Another picture. The first round is always told, a later one only if something was missing.
    /// With it, whether not one of them had distances: then something is wrong and not merely late.
    fn add(&mut self, missing: [bool; 5]) -> Option<(bool, String)> {
        self.pictures += 1;
        self.without.iter_mut().zip(missing).for_each(|(n, missing)| *n += u64::from(missing));
        if self.pictures < Self::OFTEN {
            return None;
        }
        let Counts { pictures, said, without } = std::mem::replace(self, Counts { said: true, ..Counts::default() });
        let [none, late, camera, before, motion] = without;
        (!said || without != [0; 5]).then(|| (none == pictures, format!(
            "of {pictures} pictures {none} had no distances of mirrored light, {late} those recorded for another frame; of those that were to have its \
             motion {motion} had none ({camera} without a camera of their frame, {before} without one of the frame before)"
        )))
    }
}

/// The guides of a picture without raw rays are recorded.
pub(super) fn count(found: &Found) {
    static COUNTS: Mutex<Counts> = Mutex::new(Counts { pictures: 0, said: false, without: [0; 5] });
    let now = switches::now();
    if now.hit_distance == Distance::Off {
        return;
    }
    let (scene, moves) = (&found.snapshots.scene, now.motion());
    let missing = [
        scene.is_none() && found.mirrored.is_none(),
        scene.is_some() && found.snapshots.late,
        moves && found.current.is_none(),
        moves && found.previous.is_none(),
        moves && found.motion.get().is_none(),
    ];
    let line = held(&COUNTS).add(missing);
    match line {
        Some((true, line)) => tracing::warn!("Ray Reconstruction: {line}; it takes all that mirrors for as far away as can be"),
        Some((false, line)) => tracing::info!("Ray Reconstruction: {line}"),
        None => {}
    }
}

// Subtract the eyes before projection. The world coordinates can be kilometres apart from the origin.
fn relative(current: &View, old: &View) -> [[f32; 4]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| {
        let x = if j == 3 { current.eye[k] - old.eye[k] } else { current.back[j][k] };
        old.back[i][k] * x
    }).sum()))
}

/// `panes`: the depth of glass where the guides are those of glass, or 0.
pub(super) fn record_motion<'a>(device: &ID3D12Device, batch: &Batch, found: &'a Found, mut constants: [u32; WORDS],
    mut reads: [Option<Seen<'a>>; READS as usize], guides: &'a Made5, panes: Option<&'a ID3D12Resource>) -> Option<Arc<ID3D12Resource>> {
    if let Some(panes) = panes {
        constants[15] |= GLASS;
        reads[7] = Some((panes, DXGI_FORMAT_R32_FLOAT));
    }
    let render = [constants[0], constants[1]];
    let inputs = (|| {
        let (old, scale) = found.previous?;
        let current = found.current.as_ref()?;
        let format = DXGI_FORMAT(found.vectors.view_format(0, false, 0)? as i32);
        if constants[15] & (SCENE_RAYS | WATER_RAYS | GLASS) == 0 || constants[15] & DEPTH_INVERTED == 0
            || reads[6].is_none() || !matches!(format.0, 16 | 34) || found.vectors.title.samples > 1
            || found.vectors.title.depth != 1 || current.projection[3][2] <= 0.0 {
            return None;
        }
        Some((current, old, scale, format))
    })();
    // Keep the current list even on reset, water-only or missing-hit frames.
    // Only an opaque trace with usable cameras can consume pairs.
    let cameras = inputs.as_ref().filter(|_| constants[15] & SCENE_RAYS != 0).map(|(now, old, ..)| (*now, old));
    let objects = found.objects.as_ref().and_then(|input| input.advance(batch.list, cameras));
    let (current, old, scale, format) = inputs?;
    let mut cache = held(&MOVEMENT);
    let lease = match cache.acquire(|s| *s == render) {
        Some(lease) => lease,
        None => cache.install(render, texture(device, render, VECTORS).ok()?),
    };
    drop(cache);
    constants[15] |= MOTION;
    if objects.is_some() {
        constants[15] |= OBJECTS;
    }
    constants[22..24].copy_from_slice(&scale.map(f32::to_bits));
    constants[24..28].copy_from_slice(&[old.projection[0][0], old.projection[1][1], current.projection[2][2], current.projection[3][2]].map(f32::to_bits));
    for (row, dst) in relative(current, &old).iter().zip(constants[28..].chunks_exact_mut(4)) {
        dst.copy_from_slice(&row.map(f32::to_bits));
    }
    reads[0] = Some((&found.vectors.resource, format));
    reads[1] = Some((&guides[2], FORMATS[2]));
    reads[4] = Some((&guides[3], FORMATS[3]));
    auxiliary(device, batch, &constants, &reads, (&lease, VECTORS), None, objects.unwrap_or([found.nothing; 2]))?;
    Some(lease)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::{Gpu, committed};

    #[test]
    fn two_water_views_cancel_each_other_until_the_next_frame() {
        let mut pending = Pending::default();
        let mut picture = Picture { frame: 125, depth: 7, render: [1280, 720] };
        let first = pending.begin(picture, None).unwrap();
        assert_eq!(pending.begin(picture, None), None);
        assert!(pending.water.is_none());
        assert_eq!(pending.begin(picture, None), None);
        picture.frame += 1;
        assert_ne!(pending.begin(picture, None).unwrap(), first);
    }

    #[test]
    fn a_snapshot_stands_for_a_few_frames_of_the_same_picture_alone() {
        let kept = Picture { frame: 100, depth: 7, render: [1280, 720] };
        let of = |frame| kept.apart(&Picture { frame, ..kept });
        assert_eq!([99, 100, 101, 104, 105].map(of), [Some(1), Some(0), Some(1), Some(4), None]);
        assert_eq!(kept.apart(&Picture { depth: 8, ..kept }), None);
        assert_eq!(kept.apart(&Picture { render: [1920, 1080], ..kept }), None);
    }

    #[test]
    fn the_log_hears_what_pictures_went_without() {
        let mut counts = Counts::default();
        let mut round = |missing| (0..Counts::OFTEN).filter_map(|i| counts.add([i == 5 && missing; 5])).inspect(|told| assert!(!told.0)).map(|told| told.1).collect::<Vec<_>>();
        assert!(round(false)[0].contains("3600 pictures 0 had"), "the first round is told");
        assert!(round(false).is_empty());
        let told = round(true);
        assert!(told.len() == 1 && told[0].contains("3600 pictures 1 had") && told[0].contains("motion 1 had none (1 without"), "{told:?}");
        assert!(round(false).is_empty(), "each round counts for itself");
        let told: Vec<_> = (0..Counts::OFTEN).filter_map(|_| counts.add([true, false, false, false, false])).collect();
        assert!(told.len() == 1 && told[0].0 && told[0].1.contains("3600 pictures 3600 had"), "not one had any: {told:?}");
    }

    #[test]
    fn the_scene_of_another_view_takes_nothing_from_the_picture() {
        let of = |frame, depth, render| Picture { frame, depth, render };
        let (main, mirror) = (of(100, 7, [1280, 720]), of(100, 8, [512, 256]));
        let mut pending = Pending::default();
        pending.keep_scene(7, 100, Some(main));
        pending.keep_scene(8, 100, Some(mirror));
        assert_eq!((pending.scene(&main), pending.scene(&mirror)), (Some(0), Some(0)));
        pending.keep_scene(8, 101, None);
        assert_eq!((pending.scene(&main), pending.scene(&mirror)), (Some(0), None), "its failure is its own");
        pending.keep_scene(8, 101 + AGE, Some(mirror));
        assert_eq!(pending.scenes.len(), 1, "what is too old goes");
    }

    #[test]
    fn water_visibility_signed_half_grid_and_virtual_motion_on_the_card() {
        let Some(gpu) = Gpu::get() else { return };
        let device = &gpu.device;
        ahead(device).unwrap();
        let size = [8, 2];
        let make = |f| texture(device, size, f).unwrap();
        let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, 512, D3D12_RESOURCE_FLAG_NONE);
        let input = |format, data: &[u8]| {
            let t = make(format);
            let mut row = data.to_vec();
            row.resize(256, 0);
            gpu.write_buffer(&buffer, 0, &row.repeat(2));
            gpu.copy_rows(&t, &buffer, format, size, 256, true);
            t
        };
        let floats = |data: [f32; 8]| input(DXGI_FORMAT_R32_FLOAT, &data.map(f32::to_le_bytes).concat());
        let scene = floats([0.5; 8]);
        let depths = floats([1., 0.25, 1., 0., f32::NAN, 1., 1., 1.]);
        let mut water = [[255, 15, 128, 0xc8]; 8];
        water[5][3] = 0xc0; // high bits alone are not a surface
        water[6] = [0, 0, 0, 8];
        let surface = input(SURFACE, &water.concat());
        let normal = input(SURFACE, &[[255, 0, 8, 128]; 8].concat());
        let specular = input(SURFACE, &[[128, 64, 255, 0]; 8].concat());
        let glass = input(DXGI_FORMAT_R8_UNORM, &[255, 0, 0, 255, 0, 0, 0, 0]);
        let mut motion = [[0, 0xb8, 0, 0]; 8]; // -0.5 in X on a static surface
        motion[5] = [0, 0x44, 0, 0]; // +4 on a moving surface
        let vectors = input(VECTORS, &motion.concat());
        let rays = [floats([3., 0., -3., 4., 99., 99., 99., 99.]), floats([6., 0., 5., -1., 99., 99., 99., 99.])];
        let grid = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&grid, 0, &[4f32, 1.].map(f32::to_le_bytes).concat());
        let va = unsafe { grid.GetGPUVirtualAddress() };
        let surface_copy = Arc::new([make(SURFACE), make(DXGI_FORMAT_R32_FLOAT)]);
        let [dry, wet] = [(); 2].map(|_| Arc::new([texture(device, [1, 1], GRID).unwrap(), make(METRES)]));
        let mut snapshots = Snapshots { surface: Some(surface_copy.clone()), scene: Some(dry.clone()), wet: Some(wet.clone()), turn: 2, stamp: 23, late: false };
        let guides = FORMATS.map(make);
        let movement = make(VECTORS);
        gpu.run(|list| {
            let batch = Batch::new(list);
            let mut reads = [None; READS as usize];
            reads[9] = Some((&surface, SURFACE));
            reads[10] = Some((&depths, DXGI_FORMAT_R32_FLOAT));
            let mut capture = words(size, None, KEEP_WATER, size, [0.; 2]);
            capture[21] = snapshots.turn;
            auxiliary(device, &batch, &capture, &reads, (&surface_copy[0], SURFACE), Some((&surface_copy[1], DXGI_FORMAT_R32_FLOAT)), [va; 2]).unwrap();
            capture[15] = KEEP_RAYS;
            capture[20] = snapshots.stamp;
            for (source, result) in rays.iter().zip([&dry, &wet]) {
                reads[4] = Some((source, DXGI_FORMAT_R32_FLOAT));
                auxiliary(device, &batch, &capture, &reads, (&result[0], GRID), Some((&result[1], METRES)), [va; 2]).unwrap();
            }
        });
        let run = |snapshots: &Snapshots, objects: Option<[u64; 2]>| gpu.run(|list| {
            let batch = Batch::new(list);
            let mut reads = [None; READS as usize];
            reads[1] = Some((&normal, SURFACE));
            reads[3] = Some((&specular, SURFACE));
            reads[6] = Some((&scene, DXGI_FORMAT_R32_FLOAT));
            reads[8] = Some((&glass, DXGI_FORMAT_R8_UNORM));
            let mut w = words(size, None, HAS_DEPTH | DEPTH_INVERTED | ROUGH_IN_NORMAL, size, [1., 100.]);
            snapshots.bind(&mut reads, &mut w);
            let writes = [0, 1, 2, 3, 4].map(|i| (&guides[i], FORMATS[i]));
            turn_batch(list, &guides.each_ref().map(|g| (g, Is::Home, Is::Written)));
            held(&PASS).as_mut().unwrap().run_with(device, &batch, &w, &reads, &writes, &[va; 2], [1, 1]);
            turn_batch(list, &guides.each_ref().map(|g| (g, Is::Written, Is::Home)));
            reads[0] = Some((&vectors, VECTORS));
            reads[1] = Some(writes[2]);
            reads[4] = Some(writes[3]);
            w[15] |= MOTION;
            if objects.is_some() { w[15] |= OBJECTS; }
            for i in [4, 9, 14] { w[i] = 1f32.to_bits(); }
            w[7] = 1f32.to_bits();
            w[11] = 1f32.to_bits();
            w[22..28].copy_from_slice(&[-2f32, 1., 1., 1., 0., 1.].map(f32::to_bits));
            w[28..].copy_from_slice(&[1f32,0.,0.,0.5, 0.,1.,0.,0., 0.,0.,1.,0.].map(f32::to_bits));
            auxiliary(device, &batch, &w, &reads, (&movement, VECTORS), None, objects.unwrap_or([va; 2])).unwrap();
        });
        let read = |tex, format, stride: u64| {
            gpu.copy_rows(tex, &buffer, format, size, 256, false);
            let row = gpu.read_buffer(&buffer, 0, 8 * stride);
            row.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>()
        };
        run(&snapshots, None);
        let hits = || read(&guides[3], METRES, 2);
        assert_eq!(hits(), [0x4600, 0x4200, 0x4600, 0x4200, 0x7bff, 0x7bff, 0x4400, 0x7bff]);
        let normals = read(&guides[2], FORMATS[2], 8);
        // OCT24 has no exact midpoint (2047.5). The major axis can land
        // one FP16 step below unity after normalization and UAV conversion.
        assert!((0x3bff..=0x3c00).contains(&normals[0])); // +X in the low twelve bits
        assert!(normals[3].abs_diff(0x3010) <= 1); // 8 / 63
        assert!((0x3bff..=0x3c00).contains(&normals[6])); // occluded, opaque +Z
        assert_eq!(normals[7], 0);
        let motion = read(&movement, VECTORS, 4);
        assert!((0xb000..0xb400).contains(&motion[0]), "{motion:x?}"); // water despite glass
        assert!((0xb200..0xb800).contains(&motion[2]), "{motion:x?}"); // glossy road
        assert_eq!(motion[6], 0xb800); // glass
        assert_eq!(motion[10], 0x4400); // moving object
        // Two compact records. The second moves +0.5 along X, so the
        // glossy road gets twice the camera-only motion. Water, glass,
        // a moving surface, a far hit and an out-of-range index do not.
        let make_buffer = |words: &[u32]| {
            let b = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
            gpu.write_buffer(&b, 0, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
            b
        };
        let mut records = [0; 4 + 2 * 12];
        records[0] = 2;
        records[4 + 12 + 3] = 0.5f32.to_bits();
        let pairs = make_buffer(&records);
        let mut hit_words = [[0, 1 << 17, 0x8000_0000]; 16];
        hit_words[6][1] = 2 << 17;
        let trace = make_buffer(&hit_words.concat());
        // SAFETY: both buffers live past the synchronous readback.
        let addresses = unsafe { [trace.GetGPUVirtualAddress(), pairs.GetGPUVirtualAddress()] };
        run(&snapshots, Some(addresses));
        let moved = read(&movement, VECTORS, 4);
        assert!(moved[2].abs_diff(motion[2] + 0x400) <= 2, "{moved:x?} vs {motion:x?}");
        for i in [0, 2, 3, 4, 5, 6, 7] {
            assert_eq!(moved[2 * i], motion[2 * i]);
        }
        hit_words[1][2] |= 0x2000_0000;
        gpu.write_buffer(&trace, 0, &hit_words.iter().flatten().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
        run(&snapshots, Some(addresses));
        assert_eq!(read(&movement, VECTORS, 4), motion);
        snapshots.turn = 3;
        run(&snapshots, None);
        assert_eq!(hits()[0], 0x4200);
        // Recorded before its own snapshot was: the one of a few frames ago
        // still counts. An older or a later one is none, and what has no ray
        // is as far away as it always was, on water too.
        let few = [0x4200, 0x4200, 0x4200, 0x4200, 0x7bff, 0x7bff, 0x4400, 0x4400];
        snapshots.stamp = 23 + AGE as u32;
        run(&snapshots, None);
        assert_eq!(hits(), few);
        snapshots.turn = 2;
        for stamp in [23 + AGE as u32 + 1, 22] {
            snapshots.stamp = stamp;
            run(&snapshots, None);
            assert_eq!(hits(), [0x5400; 8]);
        }
        // Pixels without a ray take a neighbour's only from their own surface:
        // here both of the neighbours lie nearer than the two in the middle.
        (snapshots.stamp, snapshots.turn) = (23, 3);
        let mut row = [0.9f32, 0.9, 0.5, 0.5, 0.9, 0.9, 0.5, 0.5].map(f32::to_le_bytes).concat();
        row.resize(256, 0);
        gpu.write_buffer(&buffer, 0, &row.repeat(2));
        gpu.copy_rows(&scene, &buffer, DXGI_FORMAT_R32_FLOAT, size, 256, true);
        run(&snapshots, None);
        assert_eq!(hits(), [0x4200, 0x4200, 0x5400, 0x5400, 0x7bff, 0x7bff, 0x4400, 0x4400]);
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "{complaints:?}");
    }

    /// The rays of full reflections: how deep the mirrored point lies, or a distance whose sign says nothing.
    #[test]
    fn a_mirrored_point_s_depth_is_kept_and_becomes_a_distance_on_the_card() {
        let Some(gpu) = Gpu::get() else { return };
        let device = &gpu.device;
        ahead(device).unwrap();
        let size = [8, 2];
        let make = |f| texture(device, size, f).unwrap();
        let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, 512, D3D12_RESOURCE_FLAG_NONE);
        let input = |format, data: &[u8]| {
            let t = make(format);
            let mut row = data.to_vec();
            row.resize(256, 0);
            gpu.write_buffer(&buffer, 0, &row.repeat(2));
            gpu.copy_rows(&t, &buffer, format, size, 256, true);
            t
        };
        let floats = |data: [f32; 8]| input(DXGI_FORMAT_R32_FLOAT, &data.map(f32::to_le_bytes).concat());
        // Five metres away; the points seven behind it, but for one that is nearer than the surface.
        let scene = floats([0.02; 8]);
        let deep = floats([12., -12., 0., 12., 0., 0., 0., 3.]);
        let normal = input(SURFACE, &[[255, 0, 8, 128]; 8].concat());
        let specular = input(SURFACE, &[[128, 64, 255, 0]; 8].concat());
        // (What the engine says of the size: only a program that has distances is asked for it.)
        let grid = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&grid, 0, &[8f32, 2.].map(f32::to_le_bytes).concat());
        let nothing = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&nothing, 0, &[0; 256]);
        // SAFETY: both live past every run.
        let [said, nothing] = unsafe { [grid.GetGPUVirtualAddress(), nothing.GetGPUVirtualAddress()] };
        let guides = FORMATS.map(make);
        let show = |kind: u32, va: u64| {
            let kept = Arc::new([texture(device, [1, 1], GRID).unwrap(), make(METRES)]);
            let snapshots = Snapshots { scene: Some(kept.clone()), stamp: 23, ..Default::default() };
            gpu.run(|list| {
                let batch = Batch::new(list);
                let mut reads = [None; READS as usize];
                reads[4] = Some((&deep, DXGI_FORMAT_R32_FLOAT));
                let mut capture = words(size, None, KEEP_RAYS | kind, size, [0.; 2]);
                capture[20] = 23;
                auxiliary(device, &batch, &capture, &reads, (&kept[0], GRID), Some((&kept[1], METRES)), [va; 2]).unwrap();
                let mut reads = [None; READS as usize];
                reads[1] = Some((&normal, SURFACE));
                reads[3] = Some((&specular, SURFACE));
                reads[6] = Some((&scene, DXGI_FORMAT_R32_FLOAT));
                let mut w = words(size, None, HAS_DEPTH | DEPTH_INVERTED | ROUGH_IN_NORMAL, size, [0.1, 1000.]);
                w[26..28].copy_from_slice(&[0f32, 0.1].map(f32::to_bits));
                snapshots.bind(&mut reads, &mut w);
                let writes = [0, 1, 2, 3, 4].map(|i| (&guides[i], FORMATS[i]));
                turn_batch(list, &guides.each_ref().map(|g| (g, Is::Home, Is::Written)));
                held(&PASS).as_mut().unwrap().run_with(device, &batch, &w, &reads, &writes, &[va; 2], [1, 1]);
                turn_batch(list, &guides.each_ref().map(|g| (g, Is::Written, Is::Home)));
            });
            gpu.copy_rows(&guides[3], &buffer, METRES, size, 256, false);
            let row = gpu.read_buffer(&buffer, 0, 16);
            row.chunks_exact(2).map(|b| crate::render::rr::tests::half(u16::from_le_bytes([b[0], b[1]]))).collect::<Vec<_>>()
        };
        let near = |a: &[f32], b: [f32; 8]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
        let shown = show(MIRROR, nothing);
        assert!(near(&shown, [7., 7., 7., 7., 7., 64., 64., 64.]), "{shown:?}");
        let shown = show(UNSIGNED, said);
        assert!(near(&shown, [12., 12., 12., 12., 12., 64., 3., 3.]), "{shown:?}");
        let shown = show(0, said);
        assert!(near(&shown[..2], [12., 65504., 0., 0., 0., 0., 0., 0.]), "{shown:?}");
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "{complaints:?}");
    }
}
