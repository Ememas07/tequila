//! The guides of glass. The engine draws it after the surfaces' targets, so at a window those have what lies behind the pane, and Ray Reconstruction
//! takes the room's colours, normals, roughness and distance for those of what the pane mirrors.
//!
//! The engine's resolve of what glass mirrors ([`RESOLVE`]) reads the layer its rays began at: two words a point, the way the pane faces in three bytes
//! with how rough it is above them, and its depth. Those, how far each ray went and which pixel it left from are copied right behind that dispatch, for
//! later in the frame other textures may lie in the same memory. Where the pane is before the picture's depth, `shaders/rr_glass.hlsl` puts its own into
//! the guides. What is missing leaves them as they are without it. Not with Max Ray Tracing's raw rays, whose distances are made another way.
//!
//! From Darner's `rr/glass.rs` (GPL-3.0-or-later), which reads the engine's textures themselves; the distance as LarpSandwich Native tells it.
use super::super::passes::Seen;
use super::super::rr_hit::copies;
use super::switches::Distance;
use super::*;

/// The engine's resolve of what glass mirrors. The layer, in the table every program can read; how far its rays went and whose they are, in its own.
pub(super) const RESOLVE: u64 = 0x1069_ceb5_74bc_92ca;
const LAYER: (u8, u32) = (0, 117);
const FAR: (u8, u32) = (1, 2);
const WHOSE: (u8, u32) = (1, 5);

/// Our copies of the three, and what may be copied into each: the same bits, by whatever name.
const KINDS: [DXGI_FORMAT; 3] = [DXGI_FORMAT_R32G32_UINT, DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R32_UINT];
const FAMILIES: [&[DXGI_FORMAT]; 3] = [
    &[DXGI_FORMAT_R32G32_UINT, DXGI_FORMAT_R32G32_TYPELESS, DXGI_FORMAT_R32G32_FLOAT],
    &[DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R16G16_TYPELESS],
    &[DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32_TYPELESS],
];
/// The depth of the pane where the guides are a pane's.
const REFLECTOR: DXGI_FORMAT = DXGI_FORMAT_R32_FLOAT;
/// A picture may be recorded before what is kept for it, and the card has the right one by then. Panes of longer ago would stay in the picture.
const AGE: u64 = 1;

const PROGRAM: &[u8] = include_bytes!("../../shaders/rr_glass.dxil");
const WORDS: usize = 20;
const READS: usize = 6;
// Its flags.
const HAS_OWNER: u32 = 1;
const WRITE_REFLECTOR: u32 = 1 << 1;
const AVERAGED: u32 = 1 << 2;
const NO_DISTANCE: u32 = 1 << 3;
const WATER: u32 = 1 << 4;
const CLEAR_BIAS: u32 = 1 << 5;

type Copies = [ID3D12Resource; 3];

struct Note {
    frame: u64,
    depth: u32,
    /// Which pixel each ray left from is there.
    owners: bool,
}

struct Kept {
    render: [u32; 2],
    grid: [u32; 2],
    /// None: the last such dispatch left nothing.
    of: Option<Note>,
}

/// For each view its own: a mirror or the phone may have glass too.
static KEPT: Mutex<Views<Kept, Copies>> = Mutex::new(Views::new());
static REFLECTORS: Mutex<Cache<[u32; 2], ID3D12Resource>> = Mutex::new(Cache::new());

pub(super) fn poll(retire: bool, pressure: bool, through: impl Fn(Instant) -> bool) {
    let done = held(&KEPT).poll(retire, pressure, &through);
    drop(done);
    let done = held(&REFLECTORS).poll(retire, pressure, through);
    drop(done);
}

fn wanted() -> bool {
    switches::now().glass && !super::super::raw::goes()
}

/// How large the rays' grid is and whether it can be told which pixel each left from, if these are what they are taken for.
fn fits(layer: &Tex, far: &Tex, whose: Option<&Tex>, render: [u32; 2]) -> Result<([u32; 2], bool), &'static str> {
    let is = |t: &Tex, i: usize| t.title.samples <= 1 && t.title.depth == 1 && FAMILIES[i].contains(&DXGI_FORMAT(t.format as i32));
    if size(layer) != render {
        return Err("the layer of glass is of another size than the picture");
    }
    let grid = size(far);
    if grid != render && grid != render.map(|n| n.div_ceil(2)) {
        return Err("the rays of glass are neither one for each pixel nor one for four");
    }
    if !is(layer, 0) || !is(far, 1) {
        return Err("the layer of glass or how far its rays went is of another format");
    }
    Ok((grid, whose.is_some_and(|t| size(t) == grid && is(t, 2))))
}

/// Textures of ours for that, at home.
fn place(device: &ID3D12Device, depth: u32, frame: u64, render: [u32; 2], grid: [u32; 2]) -> Result<Arc<Copies>, String> {
    let mut all = held(&KEPT);
    if let Some((other, Some(count))) = all.another(depth, frame) {
        tracing::info!("Ray Reconstruction: two views with glass in one frame, {:?} and {render:?} ({count} times so far)", other.render);
    }
    let kept = all.place(depth, frame, switches::now().view_captures);
    if let Some(there) = kept.acquire(|k| k.render == render && k.grid == grid) {
        return Ok(there);
    }
    let [layer, far, whose] = [(render, KINDS[0]), (grid, KINDS[1]), (grid, KINDS[2])].map(|(size, format)| texture(device, size, format));
    let made = [layer?, far?, whose?];
    Ok(kept.install(Kept { render, grid, of: None }, made))
}

/// What was recorded into `ours` is this; or nothing is there.
fn note(depth: u32, ours: &Arc<Copies>, of: Option<Note>) {
    if let Some((kept, _)) = held(&KEPT).of(depth).and_then(|c| c.current.as_mut()).filter(|(_, t)| Arc::ptr_eq(t, ours)) {
        kept.of = of;
    }
}

/// The view with this depth has none now. Those of others stay.
fn forget(depth: u32) {
    if let Some((kept, _)) = held(&KEPT).of(depth).and_then(|c| c.current.as_mut()) {
        kept.of = None;
    }
}

/// # Safety
/// An open list; all textures stay until it has run. The engine's are at home, before and after, and [`fits`] said yes to them.
unsafe fn keep(list: &ID3D12GraphicsCommandList7, layer: &ID3D12Resource, far: &ID3D12Resource, whose: Option<&ID3D12Resource>, ours: &Copies, render: [u32; 2], grid: [u32; 2]) {
    // SAFETY: the caller's.
    unsafe {
        copies(list, [(layer, &ours[0])], render);
        match whose {
            Some(whose) => copies(list, [(far, &ours[1]), (whose, &ours[2])], grid),
            None => copies(list, [(far, &ours[1])], grid),
        }
    }
}

impl Recorder {
    /// [`RESOLVE`] was just dispatched.
    ///
    /// # Safety
    /// As [`Recorder::tell_of_rays`].
    pub(super) unsafe fn capture_glass(&mut self, pipe: Pipe) {
        if pipe != Pipe::Compute || !wanted() || !super::super::dlss::has_dlss() || !on() {
            return;
        }
        watch(self.shared());
        // SAFETY: the caller's.
        if let Err((whose, why)) = unsafe { self.keep_glass(pipe) } {
            // (Whose it was not to be told: AGE ends an older one.)
            if let Some(depth) = whose {
                forget(depth);
            }
            without(why);
        }
    }

    /// An error comes with the depth of the view it is of, if that much is known.
    ///
    /// # Safety
    /// As [`Recorder::capture_glass`].
    unsafe fn keep_glass(&mut self, pipe: Pipe) -> Result<(), (Option<u32>, &'static str)> {
        let r = self.shared();
        let frame = r.space.frames();
        // SAFETY: the caller's: the dispatch has just used these entries.
        let mut seen = |(slot, entry): (u8, u32)| match unsafe { self.says(pipe, slot, entry) } {
            Some(Says::Shader { resource, .. }) => r.textures.get(resource.object),
            _ => None,
        };
        let (layer, far, whose, depth) = (seen(LAYER), seen(FAR), seen(WHOSE), seen(DEPTH));
        let depth = depth.ok_or((None, "the depth behind glass is not where it was looked for"))?;
        let of = |why: &'static str| (Some(depth.id), why);
        let layer = layer.ok_or(of("the layer of glass is not where it was looked for"))?;
        let far = far.ok_or(of("how far the rays of glass went is not where it was looked for"))?;
        let render = size(&depth);
        let (grid, owners) = fits(&layer, &far, whose.as_deref(), render).map_err(of)?;
        let whose = whose.filter(|_| owners);
        let ours = place(&r.device, depth.id, frame, render, grid).map_err(|_| of("no memory for the copies of glass"))?;
        let reads: Vec<Arc<Tex>> = [&layer, &far].into_iter().chain(&whose).cloned().collect();
        // SAFETY: the textures are visited on this list. The lease lives across the call: the list may not even be open yet.
        let done = unsafe {
            self.aside_at(&reads, &[], |list| keep(list, &layer.resource, &far.resource, whose.as_ref().map(|t| &t.resource), &ours, render, grid))
        };
        if !done {
            return Err(of("there was no list for the copies of glass"));
        }
        note(depth.id, &ours, Some(Note { frame, depth: depth.id, owners }));
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(
                "Ray Reconstruction: knows of glass, {}x{} with rays of {}x{}{}",
                render[0], render[1], grid[0], grid[1],
                if owners { "" } else { " (which pixel each left from is not known)" }
            );
        }
        Ok(())
    }
}

/// The glass of one picture. It keeps our copies for as long as something may be recorded with them.
pub(super) struct Pane {
    copies: Arc<Copies>,
    render: [u32; 2],
    grid: [u32; 2],
    owners: bool,
}

/// What there is of glass for a picture.
pub(super) fn take(w: &Wanted, frame: u64) -> Option<Pane> {
    if wanted() { kept(w.depth.id, w.render, frame) } else { None }
}

fn kept(depth: u32, render: [u32; 2], frame: u64) -> Option<Pane> {
    let mut all = held(&KEPT);
    let (one, copies) = all.of(depth)?.current.as_ref()?;
    let of = one.of.as_ref()?;
    (of.depth == depth && one.render == render && of.frame.abs_diff(frame) <= AGE)
        .then(|| Pane { copies: copies.clone(), render, grid: one.grid, owners: of.owners })
}

/// `None` in it: it could not be made, and is not tried again.
static PASS: Mutex<Option<Option<Pass>>> = Mutex::new(None);

/// Makes the program before a picture with glass needs it. (With views of its own: the upscaler's programs share a heap that is all but full.)
pub(super) fn ahead(device: &ID3D12Device) {
    held(&PASS).get_or_insert_with(|| {
        Pass::new(device, PROGRAM, WORDS as u32, READS as u32, 6)
            .inspect_err(|why| tracing::warn!("Ray Reconstruction: glass has no guides of its own: {why}"))
            .ok()
    });
}

fn words(pane: &Pane, view: &View, flags: u32, turn: u32) -> [u32; WORDS] {
    let lens = view.lens().map(f32::to_bits);
    let mut w = [0; WORDS];
    w[..4].copy_from_slice(&[pane.render[0], pane.render[1], flags, lens[12]]);
    w[4..16].copy_from_slice(&lens[..12]);
    w[16..19].copy_from_slice(&[pane.grid[0], pane.grid[1], turn]);
    w
}

/// How the distance is told: as that of solid things is.
fn manner(distance: Distance) -> u32 {
    match distance {
        Distance::Off => NO_DISTANCE,
        Distance::Old => AVERAGED,
        Distance::New => 0,
    }
}

/// Puts the panes into the guides, which are complete and which programs write, before and after. `depth`: the picture's, reversed; `water`: the snapshot
/// of its surface, its depth, and its turn. With `moves` it gives where the panes are and their depth, at home. `keeps`: the frames before count in
/// full at a pane, whatever the last of the guides says there; that one is as large as the picture then.
#[expect(clippy::too_many_arguments, reason = "all of it is the program's")]
pub(super) fn record(
    device: &ID3D12Device,
    batch: &Batch,
    pane: &Pane,
    view: &View,
    depth: Seen,
    water: Option<(Seen, Seen, u32)>,
    guides: &Made5,
    manner: u32,
    moves: bool,
    keeps: bool,
) -> Option<Arc<ID3D12Resource>> {
    let mut slot = held(&PASS);
    let pass = slot.as_mut()?.as_mut()?;
    let reflector = if moves {
        let mut cache = held(&REFLECTORS);
        match cache.acquire(|size| *size == pane.render) {
            Some(lease) => Some(lease),
            // (Without it the panes move as they do without guides of their own.)
            None => texture(device, pane.render, REFLECTOR).ok().map(|made| cache.install(pane.render, made)),
        }
    } else {
        None
    };
    let mut flags = manner;
    for (on, bit) in [(pane.owners, HAS_OWNER), (reflector.is_some(), WRITE_REFLECTOR), (water.is_some(), WATER), (keeps, CLEAR_BIAS)] {
        flags |= if on { bit } else { 0 };
    }
    let copy = |i: usize| Some((&pane.copies[i], KINDS[i]));
    let reads = [copy(0), Some(depth), copy(1), copy(2), water.map(|w| w.0), water.map(|w| w.1)];
    let guide = |i: usize| (&guides[i], FORMATS[i]);
    // (An entry it does not write must have a view all the same.)
    let writes = [guide(1), guide(2), guide(3), reflector.as_deref().map_or(guide(3), |t| (t, REFLECTOR)), guide(0), guide(4)];
    // What the program before wrote is there for this one.
    turn_batch(batch.list, &[0, 1, 2, 3, 4].map(|i| (&guides[i], Is::Written, Is::Written))[..if keeps { 5 } else { 4 }]);
    if let Some(t) = &reflector {
        turn_batch(batch.list, &[(t.as_ref(), Is::Home, Is::Written)]);
    }
    pass.run_with(device, batch, &words(pane, view, flags, water.map_or(0, |w| w.2)), &reads, &writes, &[], pane.render.map(|n| n.div_ceil(8)));
    if let Some(t) = &reflector {
        turn_batch(batch.list, &[(t.as_ref(), Is::Written, Is::Home)]);
    }
    reflector
}

/// [`record`] with what [`switches`] say. `guessed`: how little the frames before count is a guess by how bright the picture is, and no word of the
/// engine's.
#[expect(clippy::too_many_arguments, reason = "all of it is the picture's")]
pub(super) fn into_guides(
    device: &ID3D12Device,
    batch: &Batch,
    pane: &Pane,
    view: &View,
    depth: Seen,
    water: Option<(Seen, Seen, u32)>,
    guides: &Made5,
    guessed: bool,
) -> Option<Arc<ID3D12Resource>> {
    let now = switches::now();
    record(device, batch, pane, view, depth, water, guides, manner(now.hit_distance), now.motion(), guessed && now.glass_bias)
}

#[cfg(test)]
#[path = "rr_glass_tests.rs"]
mod tests;
