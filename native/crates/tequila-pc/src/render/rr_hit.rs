//! How far mirrored light went, kept for Ray Reconstruction where the engine has it for a moment only.
//!
//! When the program that lays its reflections over those of the frames before ([`RESOLVES`]) runs, one of the textures it reads has that distance in
//! red, already smoothed by the engine's own filter; later in the frame other textures lie in the same memory. So it is copied right behind that
//! dispatch. At half the size, only the corner at the top left is in use: the program's constants say how large the reflections are. From Tequila's
//! `crates/larp-gpu/src/rrhit.rs`, after larp-more-better v0.6.3 and rickestrickster's larp (GPL-3.0-or-later).
//!
//! With one ray for each pixel (`full_reflections`) the engine runs other programs for that. Which they are is from LarpSandwich Native's
//! `render/surfaces.rs`; that two of them have how deep the mirrored point lies, and no distance, is from Fidelity's `crates/larp-gpu/src/rr/hit.rs`
//! (2751ac5; both GPL-3.0-or-later) and from the programs themselves: 6547aeeef562cc81 adds its number to the depth of the surface where the others
//! take theirs as it is. `shaders/guides.hlsl` makes a distance of it.
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::dlss::held;
use super::engine::Pipe;
use super::passes::{Is, texture, turn_batch};
use super::recorder::Recorder;
use super::records::Says;
use super::rr::Views;
use super::rr::switches::{self, Distance};
use super::textures::Tex;

/// The one of one ray for four pixels.
pub(super) const RESOLVE: u64 = 0x7188_3e40_620a_567a;

/// What a resolve has of a mirrored thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// How far the ray went.
    Distance,
    /// How deep the point lies behind the eye: the surface's own depth and how far the ray went. Below nought if the pixel had the ray this frame,
    /// nought if it mirrors nothing. One for each pixel.
    MirrorDepth,
}

/// The programs, where the texture is among what each is given (in table 1), and what is in it. Where two of them run for one picture, the one
/// further up is taken: 6547aeeef562cc81 is the first of two steps.
const RESOLVES: [(u64, u32, Kind); 4] = [
    (RESOLVE, 2, Kind::Distance),
    (0x4031_c6c0_5fa7_ec48, 5, Kind::MirrorDepth),
    (0x81c5_35cf_85fd_9fd5, 5, Kind::MirrorDepth),
    (0x6547_aeee_f562_cc81, 7, Kind::Distance),
];
/// Water's at one ray for each pixel (CS_TemporalResolve1_Water). It is only told of in the log: nothing is taken of it yet.
const WATER_WHOLE: u64 = 0xcdaa_46da_629c_a631;

/// The constants that begin with how large the reflections are.
const SIZE: (u8, u32) = (0, 129);
const DEPTH: (u8, u32) = (0, 94);
/// For so many frames it still counts: lists of a frame are recorded beside each other, so what is told may be of the frame before, while the card
/// has this frame's in the same texture by then.
const FRESH: u64 = 4;

struct Kept {
    size: [u32; 2],
    format: DXGI_FORMAT,
    /// Of which depth, in which frame, and what it is; none: its own resolve left nothing the next time ([`failed`]).
    of: Option<(u32, u64, Kind)>,
}

/// The last one kept for a picture: ours, at home, and how much of it there is.
pub(super) struct Mirrored {
    pub(super) texture: Arc<ID3D12Resource>,
    pub(super) format: DXGI_FORMAT,
    pub(super) size: [u32; 2],
    pub(super) kind: Kind,
}

static KEPT: Mutex<Views<Kept, ID3D12Resource>> = Mutex::new(Views::new());

/// Whether it is a program of the engine's this looks at.
pub(super) fn one_of_them(hash: u64) -> bool {
    hash == WATER_WHOLE || RESOLVES.iter().any(|r| r.0 == hash)
}

/// Where a resolve has it, if it is one that is wanted. (Those of full reflections are not asked with Max Ray Tracing's raw rays, which have their own.)
pub(super) fn resolve_of(hash: u64) -> Option<(u32, Kind)> {
    let &(_, entry, kind) = RESOLVES.iter().find(|r| r.0 == hash)?;
    (hash == RESOLVE || (switches::now().full_distance && !super::raw::goes())).then_some((entry, kind))
}

/// Which of [`RESOLVES`] was last kept of each view, and when. One that could not be kept is not here: it stands in nobody's way.
struct Last(Vec<(u32, usize, u64)>);

static LAST: Mutex<Last> = Mutex::new(Last(Vec::new()));

impl Last {
    /// Whether this one counts for the view with this depth, or one further up in the table was just kept of it.
    fn counts(&mut self, depth: u32, hash: u64, frame: u64) -> bool {
        let Some(place) = RESOLVES.iter().position(|r| r.0 == hash) else { return false };
        self.0.retain(|(.., at)| at.abs_diff(frame) <= FRESH);
        self.0.iter().all(|l| l.0 != depth || l.1 >= place)
    }

    /// It was kept (`done`), or could not be. Whether what was kept of the view before is void now: something better is there, or it was this one's own
    /// of an earlier frame. What another one has kept, or this one in the same frame, stays when it fails.
    fn tried(&mut self, depth: u32, hash: u64, frame: u64, done: bool) -> bool {
        // (Asked again: another list may have kept one further up in the meantime.)
        if !self.counts(depth, hash, frame) {
            return false;
        }
        let own = self.0.iter().position(|l| l.0 == depth && (done || RESOLVES[l.1].0 == hash && l.2 != frame));
        if let Some(own) = own {
            self.0.swap_remove(own);
        }
        if done && let Some(place) = RESOLVES.iter().position(|r| r.0 == hash) {
            self.0.push((depth, place, frame));
        }
        done || own.is_some()
    }
}

/// [`Last::counts`], before anything is copied.
pub(super) fn counts(depth: u32, hash: u64, frame: u64) -> bool {
    held(&LAST).counts(depth, hash, frame)
}

/// [`Last::tried`] with one that is copied; `publish` says that it is there. Lists are recorded side by side, so whether it still counts and that it is
/// there is one step. Whether it was. (Two may have copied into one texture by then: the next frame puts that right.)
pub(super) fn keep(depth: u32, hash: u64, frame: u64, publish: impl FnOnce()) -> bool {
    let mut last = held(&LAST);
    let counts = last.tried(depth, hash, frame, true);
    if counts {
        publish();
    }
    counts
}

/// The same with one that could not be kept.
pub(super) fn failed(depth: u32, hash: u64, frame: u64) {
    let mut last = held(&LAST);
    if last.tried(depth, hash, frame, false) {
        forget(depth);
        super::rr::forget_scene(depth, frame);
    }
}

/// What such a texture may be seen as: red has it.
pub(super) fn formats(hash: u64) -> &'static [u32] {
    if hash == RESOLVE { &[10, 54, 41] } else { &[10, 54, 41, 34, 16, 2] }
}

pub(super) fn poll(retire: bool, pressure: bool, through: impl Fn(Instant) -> bool) {
    let done = held(&KEPT).poll(retire, pressure, through);
    drop(done);
}

fn wanted() -> bool {
    switches::now().hit_distance != Distance::Off
}

/// The part of a texture so large that is in use. Without the engine's word only one that is smaller than the picture is known to be all in use.
fn in_use(texture: [u32; 2], said: Option<[f32; 2]>, picture: Option<[u32; 2]>) -> Option<[u32; 2]> {
    if texture.contains(&0) {
        return None;
    }
    if let Some(said) = said
        && (0..2).all(|i| said[i].is_finite() && said[i] >= 1.0 && said[i] <= texture[i] as f32 + 0.5)
    {
        return Some([0, 1].map(|i| (said[i].round() as u32).clamp(1, texture[i])));
    }
    let picture = picture?;
    (0..2).all(|i| texture[i] <= picture[i].div_ceil(2)).then_some(texture)
}

/// The part of [`Kind::MirrorDepth`]'s that is in use: the program reads it at the pixel itself.
fn whole(texture: [u32; 2], picture: [u32; 2]) -> Option<[u32; 2]> {
    (!picture.contains(&0) && (0..2).all(|i| texture[i] >= picture[i])).then_some(picture)
}

/// Where a copy goes.
enum Room<T> {
    /// The view's own.
    There(Arc<T>),
    /// None that fits was there. It takes the place of the view's own with something in it, and not before ([`Views::put`]).
    New(Arc<T>),
}

impl<T> Room<T> {
    fn texture(&self) -> &T {
        match self {
            Room::There(t) | Room::New(t) => t,
        }
    }
}

/// A texture of ours for that, at home.
fn place(device: &ID3D12Device, depth: u32, frame: u64, size: [u32; 2], format: DXGI_FORMAT) -> Result<Room<ID3D12Resource>, String> {
    let there = held(&KEPT).place(depth, frame, switches::now().view_captures).acquire(|k| k.size == size && k.format == format);
    if let Some(there) = there {
        return Ok(Room::There(there));
    }
    let made = texture(device, size, format)?;
    tracing::info!("Ray Reconstruction: how far mirrored light went is kept, {}x{} (format {})", size[0], size[1], format.0);
    Ok(Room::New(Arc::new(made)))
}

/// The last one kept for a picture with this depth.
pub(super) fn kept(depth: u32, now: u64) -> Option<Mirrored> {
    let mut all = held(&KEPT);
    let (one, texture) = all.of(depth)?.current.as_ref()?;
    let (of, frame, kind) = one.of?;
    (of == depth && now.abs_diff(frame) <= FRESH).then(|| Mirrored { texture: texture.clone(), format: one.format, size: one.size, kind })
}

/// The view with this depth has none now. Those of others stay.
fn forget(depth: u32) {
    if let Some((kept, _)) = held(&KEPT).of(depth).and_then(|c| c.current.as_mut()) {
        kept.of = None;
    }
}

impl Recorder {
    /// Says once of each of the resolves that it runs, with what lies where the distances may be: only the log of a game tells which of them it takes.
    ///
    /// # Safety
    /// As [`Recorder::dispatch`], right behind it.
    pub(super) unsafe fn tell_of_resolve(&mut self, pipe: Pipe, hash: u64) {
        static SAID: AtomicU32 = AtomicU32::new(0);
        let bit = 1 << RESOLVES.iter().position(|r| r.0 == hash).unwrap_or(RESOLVES.len());
        if SAID.load(Relaxed) & bit != 0 || SAID.fetch_or(bit, Relaxed) & bit != 0 {
            return;
        }
        let r = self.shared();
        // SAFETY: the caller's.
        let entries = unsafe {
            [2, 5, 7].map(|entry| match self.says(pipe, 1, entry) {
                Some(Says::Shader { resource, .. }) => r.textures.get(resource.object).map_or("no texture".into(), |t| {
                    format!("{}x{} format {} ({:?})", t.title.width, t.title.height, t.format, t.view_format(0, false, 0))
                }),
                _ => "nothing to read".into(),
            })
        };
        // SAFETY: the caller's.
        let said = unsafe { self.size_said(pipe) };
        tracing::info!(
            "Ray Reconstruction: the engine's reflections are resolved by {hash:016x}{}; entries 2, 5 and 7: {}; their size as it says: {said:?}",
            if hash == WATER_WHOLE { " (water; nothing is taken of it)" } else if resolve_of(hash).is_none() { " (not asked for distances)" } else { "" },
            entries.join(", ")
        );
    }

    /// How large the engine says its reflections are.
    ///
    /// # Safety
    /// As [`Recorder::dispatch`], right behind it.
    unsafe fn size_said(&mut self, pipe: Pipe) -> Option<[f32; 2]> {
        // SAFETY: the caller's.
        match unsafe { self.says(pipe, SIZE.0, SIZE.1) } {
            Some(Says::Constant { address, size }) if size >= 8 => {
                let r = self.shared();
                let mut bytes = [0u8; 8];
                // SAFETY: room for as many.
                let read = unsafe { r.space.read(r.space.title_address(address), bytes.as_mut_ptr(), 8) };
                read.then(|| [0, 4].map(|i| f32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]])))
            }
            _ => None,
        }
    }

    /// The depth of the view a resolve is for, if it can be told.
    ///
    /// # Safety
    /// As [`Recorder::dispatch`], right behind it.
    pub(super) unsafe fn resolve_view(&mut self, pipe: Pipe) -> Option<u32> {
        let r = self.shared();
        // SAFETY: the caller's.
        match unsafe { self.says(pipe, DEPTH.0, DEPTH.1) } {
            Some(Says::Shader { resource, .. }) => r.textures.get(resource.object).map(|t| t.id),
            _ => None,
        }
    }

    /// One of [`RESOLVES`] was just dispatched. Whether what it has is kept; if not, what was kept before is as it was ([`failed`]).
    ///
    /// # Safety
    /// As [`Recorder::dispatch`], right behind it.
    pub(super) unsafe fn keep_distance(&mut self, pipe: Pipe, hash: u64) -> bool {
        let Some((entry, kind)) = resolve_of(hash) else { return false };
        if !wanted() || !super::rr::on() || !super::dlss::has_dlss() {
            return false;
        }
        let r = self.shared();
        super::rr::watch(r);
        let now = r.space.frames();
        // SAFETY: the caller's, all the way down.
        unsafe {
            let mut seen = |(slot, entry): (u8, u32)| match self.says(pipe, slot, entry) {
                Some(Says::Shader { resource, .. }) => r.textures.get(resource.object),
                _ => None,
            };
            let (from, depth) = (seen((1, entry)), seen(DEPTH));
            let said = self.size_said(pipe);
            let size = |t: &Arc<Tex>| [t.title.width as u32, t.title.height];
            let format = |t: &Arc<Tex>| formats(hash).iter().find(|&&f| t.view_format(0, false, 0) == Some(f)).map(|&f| DXGI_FORMAT(f as i32));
            let used = |from: [u32; 2], picture: [u32; 2]| if kind == Kind::MirrorDepth { whole(from, picture) } else { in_use(from, said, Some(picture)) };
            let found = from.as_ref().zip(depth.as_ref()).and_then(|(from, depth)| Some((from, depth, format(from)?, used(size(from), size(depth))?)));
            let ours = found.and_then(|(from, depth, format, size)| Some((from, depth, format, size, place(&r.device, depth.id, now, size, format).ok()?)));
            let Some((from, depth, format, size, ours)) = ours else {
                r.why("Ray Reconstruction: how far mirrored light went is not where it was looked for");
                return false;
            };
            // Keep the lease across aside_at: the list may not even be open when place returns.
            let done = self.aside_at(std::slice::from_ref(from), &[], |list| copy(list, &from.resource, ours.texture(), size));
            if done {
                let apart = switches::now().view_captures;
                let texture = match &ours {
                    Room::There(t) | Room::New(t) => t.clone(),
                };
                let there = keep(depth.id, hash, now, || {
                    held(&KEPT).put(depth.id, now, apart, Kept { size, format, of: Some((depth.id, now, kind)) }, texture);
                    // This is taken, then, and nothing older of the same view goes before it.
                    super::rr::forget_scene(depth.id, now);
                });
                if !there && let Room::New(made) = ours {
                    held(&KEPT).leave(depth.id, now, apart, made);
                }
                return there;
            }
            false
        }
    }
}

/// Copies the corner of `from` that is in use. Both are at home, before and after.
///
/// # Safety
/// An open list; both textures stay until it has run, and are of one format.
pub(super) unsafe fn copy(list: &ID3D12GraphicsCommandList7, from: &ID3D12Resource, to: &ID3D12Resource, size: [u32; 2]) {
    // SAFETY: the caller's.
    unsafe { copies(list, [(from, to)], size) };
}

/// Copy independent snapshots together, including a raw trace's distances and owners.
///
/// # Safety
/// As for [`copy`]. Destinations must be distinct and may not alias any source.
pub(super) unsafe fn copies<const N: usize>(list: &ID3D12GraphicsCommandList7, pairs: [(&ID3D12Resource, &ID3D12Resource); N], size: [u32; 2]) {
    let place = |t: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer nobody counts.
        pResource: unsafe { std::mem::transmute_copy(t) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        ..Default::default()
    };
    let part = D3D12_BOX { left: 0, top: 0, front: 0, right: size[0], bottom: size[1], back: 1 };
    // The sources are readable in COMMON on both direct and compute lists.
    turn_batch(list, &pairs.map(|(_, to)| (to, Is::Home, Is::CopiedInto)));
    for (from, to) in pairs {
        // SAFETY: the caller's.
        unsafe { list.CopyTextureRegion(&place(to), 0, 0, 0, &place(from), Some(&part)) };
    }
    turn_batch(list, &pairs.map(|(_, to)| (to, Is::CopiedInto, Is::Home)));
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::rr::Cache;
    use super::*;

    #[test]
    fn paired_snapshots_survive_direct_and_compute_copies() {
        use crate::render::testgpu::{Gpu, committed};

        let Some(gpu) = Gpu::get() else { return };
        let device = &gpu.device;
        let formats = [DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R32_UINT];
        let size = [2, 1];
        let [source, middle, result] = [(); 3].map(|_| formats.map(|f| texture(device, size, f).unwrap()));
        let data = [[1, 2, 3, 4, 5, 6, 7, 8], [8, 7, 6, 5, 4, 3, 2, 1]];
        let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        for i in 0..2 {
            gpu.write_buffer(&buffer, 0, &data[i]);
            gpu.copy_rows(&source[i], &buffer, formats[i], size, 256, true);
        }
        // SAFETY: each pair has distinct textures of matching sizes and formats.
        // The direct queue finishes before the compute queue reads the snapshots.
        unsafe {
            gpu.run(|list| copies(list, [0, 1].map(|i| (&source[i], &middle[i])), size));
            let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, kind, &allocator, None).unwrap();
            copies(&list, [0, 1].map(|i| (&middle[i], &result[i])), size);
            list.Close().unwrap();
            gpu.execute_beside(&list);
        }
        for i in 0..2 {
            gpu.copy_rows(&result[i], &buffer, formats[i], size, 256, false);
            assert_eq!(gpu.read_buffer(&buffer, 0, 8), data[i]);
        }
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "{complaints:?}");
    }

    /// As if [`Recorder::keep_distance`] had kept this.
    pub(in super::super) fn keep(texture: Option<(&ID3D12Resource, DXGI_FORMAT, [u32; 2])>, depth: u32, frame: u64) {
        keep_as(texture, Kind::Distance, depth, frame);
    }

    pub(in super::super) fn keep_as(texture: Option<(&ID3D12Resource, DXGI_FORMAT, [u32; 2])>, kind: Kind, depth: u32, frame: u64) {
        let mut views = Views::new();
        if let Some((t, format, size)) = texture {
            views.place(depth, frame, true).install(Kept { format, size, of: Some((depth, frame, kind)) }, t.clone());
        }
        let old = std::mem::replace(&mut *held(&KEPT), views);
        drop(old);
    }

    #[test]
    fn every_resolve_of_solid_things_is_known_with_where_and_what_it_has() {
        let all = [0x71883e40620a567au64, 0x4031c6c05fa7ec48, 0x81c535cf85fd9fd5, 0x6547aeeef562cc81];
        let has = [(2, Kind::Distance), (5, Kind::MirrorDepth), (5, Kind::MirrorDepth), (7, Kind::Distance)];
        assert_eq!(RESOLVES.map(|(hash, entry, kind)| (hash, (entry, kind))), std::array::from_fn(|i| (all[i], has[i])));
        assert!(all.iter().all(|&h| one_of_them(h)) && one_of_them(WATER_WHOLE) && !one_of_them(0x9a33_a94e_2820_9a2f));
        assert_eq!(resolve_of(RESOLVE), Some(has[0]), "whatever the switches say");
        assert!(resolve_of(WATER_WHOLE).is_none());
        if switches::now().full_distance && !crate::render::raw::goes() {
            assert_eq!(all.map(resolve_of), has.map(Some));
        }
        // One for each pixel, wherever it lies in its texture; one that is smaller is something else.
        assert_eq!(whole([1920, 1088], [1920, 1080]), Some([1920, 1080]));
        assert_eq!([whole([960, 540], [1920, 1080]), whole([1920, 1080], [0, 0])], [None; 2]);
    }

    #[test]
    fn of_two_resolves_of_one_picture_the_same_one_always_counts() {
        let [half, full, _, step] = RESOLVES.map(|r| r.0);
        let mut last = Last(Vec::new());
        // As the recorder goes about it, with one that can be kept.
        let mut kept = |depth, hash, frame| last.counts(depth, hash, frame) && last.tried(depth, hash, frame, true);
        assert!(kept(7, step, 100) && kept(7, half, 100), "whichever comes first");
        assert!(!kept(7, step, 100) && !kept(7, step, 101) && kept(7, half, 101));
        assert!(kept(8, full, 101), "another view has its own");
        // The player went over to one ray for each pixel.
        assert!(!kept(7, full, 101 + FRESH) && kept(7, full, 102 + FRESH));
    }

    /// The resolves of a frame one after the other, as the recorder goes about them, with whether each can be kept. Whose is there after each frame.
    fn frames(order: [(u64, bool); 2], frames: std::ops::Range<u64>) -> Vec<Option<(u64, u64)>> {
        let (mut last, mut there) = (Last(Vec::new()), None);
        frames.map(|frame| {
            for (hash, works) in order {
                if !last.counts(7, hash, frame) {
                    continue;
                }
                let void = last.tried(7, hash, frame, works);
                if works {
                    there = Some((hash, frame));
                } else if void {
                    there = None;
                }
            }
            there
        }).collect()
    }

    #[test]
    fn a_resolve_that_cannot_be_kept_neither_shuts_out_nor_wipes_the_one_that_can() {
        for high in 0..RESOLVES.len() {
            for low in high + 1..RESOLVES.len() {
                let (high, low) = (RESOLVES[high].0, RESOLVES[low].0);
                let of = |order| frames(order, 100..110);
                let every = |hash| (100..110).map(|frame| Some((hash, frame))).collect::<Vec<_>>();
                assert_eq!([of([(high, true), (low, true)]), of([(low, true), (high, true)])], [every(high), every(high)], "both work");
                assert_eq!([of([(high, false), (low, true)]), of([(low, true), (high, false)])], [every(low), every(low)], "the good one in every frame");
                assert_eq!([of([(high, true), (low, false)]), of([(low, false), (high, true)])], [every(high), every(high)]);
                assert_eq!([of([(high, false), (low, false)]), of([(low, false), (high, false)])], [vec![None; 10], vec![None; 10]]);
            }
        }
    }

    #[test]
    fn a_resolve_that_fails_takes_back_only_its_own_of_an_earlier_frame() {
        let [half, full, _, step] = RESOLVES.map(|r| r.0);
        let mut last = Last(Vec::new());
        assert!(!last.tried(7, half, 100, false), "there is nothing to take back");
        assert!(last.tried(7, full, 100, true));
        assert!(!last.tried(7, half, 100, false) && !last.tried(7, half, 101, false), "another's stays");
        assert!(!last.tried(7, full, 100, false), "this very frame's too");
        assert!(!last.counts(7, step, 101));
        assert!(!last.tried(8, full, 101, false), "nor is another view's its own");
        assert!(last.tried(7, full, 101, false) && !last.tried(7, full, 101, false));
        // What it has taken back it no longer goes before.
        assert!(last.counts(7, step, 101) && last.tried(7, step, 101, true));
        // One further up was kept on another list between the two questions.
        assert!(last.counts(7, step, 102) && last.tried(7, half, 102, true) && !last.tried(7, step, 102, true));
        assert_eq!(last.0, [(7, 0, 102)]);
    }

    #[test]
    fn a_new_texture_takes_the_place_of_the_old_one_only_with_something_in_it() {
        let kept = |size, frame, kind| Kept { size, format: DXGI_FORMAT_R16_FLOAT, of: Some((1, frame, kind)) };
        let now = |views: &mut Views<Kept, char>| views.of(1).and_then(|c| c.current.as_ref()).map(|(k, t)| (k.size, k.of.unwrap().1, k.of.unwrap().2, **t));
        let mut views = Views::new();
        views.put(1, 100, true, kept([8, 8], 100, Kind::Distance), Arc::new('a'));
        assert_eq!(now(&mut views), Some(([8, 8], 100, Kind::Distance, 'a')));
        // Another size, and it could not be copied: the good one of the same frame is whole.
        let cache = views.place(1, 100, true);
        assert!(cache.acquire(|k| k.size == [16, 16]).is_none());
        drop(Room::New(Arc::new('b')));
        assert_eq!(now(&mut views), Some(([8, 8], 100, Kind::Distance, 'a')));
        views.put(1, 100, true, kept([16, 16], 100, Kind::MirrorDepth), Arc::new('b'));
        assert_eq!(now(&mut views), Some(([16, 16], 100, Kind::MirrorDepth, 'b')));
        // Its own again, also when another took its place meanwhile; and it is in one place only.
        let ours = views.of(1).unwrap().acquire(|_| true).unwrap();
        views.put(1, 101, true, kept([16, 16], 101, Kind::Distance), ours.clone());
        assert_eq!(now(&mut views), Some(([16, 16], 101, Kind::Distance, 'b')));
        views.put(1, 102, true, kept([8, 8], 102, Kind::Distance), Arc::new('c'));
        views.put(1, 103, true, kept([16, 16], 103, Kind::Distance), ours);
        assert_eq!(now(&mut views), Some(([16, 16], 103, Kind::Distance, 'b')));
        views.put(1, 104, true, kept([8, 8], 104, Kind::Distance), Arc::new('d'));
        // One that nobody took is not freed before the card is through with it.
        views.leave(1, 104, true, Arc::new('e'));
        assert!(views.poll(false, false, |_| false).is_empty());
        let mut gone: Vec<_> = views.poll(false, false, |_| true).into_iter().map(|t| *t).collect();
        gone.sort_unstable();
        assert_eq!(gone, ['a', 'b', 'c', 'e']);
        assert_eq!(now(&mut views), Some(([8, 8], 104, Kind::Distance, 'd')));
    }

    #[test]
    fn another_view_takes_no_distances_from_the_picture() {
        let kept = |frame, kind| Kept { size: [8, 8], format: DXGI_FORMAT_R16_FLOAT, of: Some((1, frame, kind)) };
        let mut views = Views::new();
        views.place(1, 100, true).install(kept(100, Kind::MirrorDepth), 'm');
        views.place(2, 100, true).install(kept(100, Kind::Distance), 'p');
        assert_eq!(views.of(1).unwrap().current.as_ref().map(|(k, t)| (k.of, **t)), Some((Some((1, 100, Kind::MirrorDepth)), 'm')));
        // The other's failure is its own.
        views.of(2).unwrap().current.as_mut().unwrap().0.of = None;
        assert!(views.of(1).unwrap().current.as_ref().unwrap().0.of.is_some());
        assert!(views.of(3).is_none());
    }

    #[test]
    fn reflection_retirement_waits_for_the_late_writer_and_the_reader() {
        let mut cache = Cache::new();
        let writer = cache.install(Kept { size: [1280, 720], format: DXGI_FORMAT_R16_FLOAT, of: None }, 1);
        let reader = cache.acquire(|_| true).unwrap();
        assert!(cache.poll(true, true, |_| panic!("writer has no list yet")).is_empty());
        assert!(cache.acquire(|_| true).is_none());
        let new = cache.install(Kept { size: [1920, 1080], format: DXGI_FORMAT_R16_FLOAT, of: None }, 2);
        let opened = Instant::now();
        drop(writer);
        assert!(cache.poll(true, false, |_| panic!("reader may still open a list")).is_empty());
        drop(reader);
        assert!(cache.poll(true, false, |cutoff| cutoff < opened).is_empty());
        assert_eq!(cache.poll(true, false, |_| true), [Arc::new(1)]);
        assert!(Arc::ptr_eq(&cache.acquire(|_| true).unwrap(), &new));
    }

    #[test]
    fn the_part_in_use_is_what_the_engine_says_and_never_guessed_wrong() {
        let all = [1920, 1080];
        assert_eq!(in_use(all, Some([960.0, 540.0]), Some(all)), Some([960, 540]));
        assert_eq!(in_use(all, Some([1920.0, 1080.0]), Some(all)), Some(all));
        assert_eq!(in_use([960, 540], None, Some(all)), Some([960, 540]));
        for said in [None, Some([f32::NAN, 1080.0]), Some([4096.0, 2160.0]), Some([0.0, 0.0])] {
            assert_eq!(in_use(all, said, Some(all)), None);
        }
        assert_eq!(in_use([0, 1080], Some([960.0, 540.0]), None), None);
    }
}
