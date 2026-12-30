//! What the guides say of a thin film of water on a surface (`film_guides` of [`switches`]) and of the haze before it (`haze_guides`). Both are off by default.
//!
//! **The film.** The surfaces' targets have the ground, and the engine's reflections go by the water on it. So a wet street was told as rough and matt, and
//! what stands mirrored in it was taken for the ground's own noise. One of the same six targets has the water: which way it faces, and how dry the place is.
//! The engine's program of material masks ([`MASKS`]) reads it, so which of them it is and by what number the water counts are noted there.
//! `shaders/rr_layers.hlsl` lays the film over the ground in the guides: how much it mirrors by how much water there is, its way and its smoothness
//! from a fifth on, where all of the engine's rays go by it.
//!
//! **The haze.** The picture has the engine's haze in it, the guides came from the surfaces alone. How much the haze lets through is in a volume, as wide and
//! high as the picture, with slices by distance. The last pass over it ([`HAZE`]) reads it with the rule of its slices. It is copied right behind that
//! dispatch, slice beside slice, for later in the frame other textures may lie in the same memory. Never all of the haze is told of: NEAT found that
//! small lights of the city were gone within half a minute of rain when nothing of a far tower was left in its guides.
//!
//! From NEAT 354fd7f2, 4c76d8d0 and 5e668123 (clemthohere), LMB 8e9044a, and for the volume and its rule VIPT 0.3.4 by noasden (all GPL-3.0-or-later).
use super::super::passes::Seen;
use super::super::rr_hit::{Kind, Mirrored};
use super::*;

/// `CS_GenerateMaterialMasks`. In the table every program can read: the picture's depth, the target of the water, and the numbers of the materials.
pub(super) const MASKS: u64 = 0xf0c9_1b4d_2578_f5bf;
const MASKS_DEPTH: (u8, u32) = (0, 110);
const WET: (u8, u32) = (0, 109);
const MATERIALS: (u8, u32) = (0, 22);
/// The byte there with the number (its upper half, 16 bits).
const WET_AT: usize = 504;

/// The last pass over the haze, for the lamps that shine in it. The volume; and the bytes with the rule.
pub(super) const HAZE: u64 = 0x9c15_f00b_c280_65f6;
const VOLUME: (u8, u32) = (1, 3);
const RULE: (u8, u32) = (0, 8);
/// How far away the last slice ends, and the two numbers that say how the slices lie.
const REACH_AT: usize = 576;
const SLICES_AT: usize = 592;

/// So many frames ago still counts, as for a distance.
const AGE: u64 = VIEW_FRESH;
/// Slices in a row of our copy.
const ACROSS: u32 = 8;
/// More cells each way than any such volume has.
const MOST_CELLS: [u32; 3] = [512, 512, 256];

const PROGRAM: &[u8] = include_bytes!("../../shaders/rr_layers.dxil");
const WORDS: usize = 32;
const READS: usize = 8;
// Its flags.
const FILM: u32 = 1;
const HAZY: u32 = 1 << 1;
const WATER: u32 = 1 << 2;
const HITS: u32 = 1 << 3;
const MIRRORED: u32 = 1 << 4;

struct Wet {
    frame: u64,
    depth: u32,
    texture: Weak<Tex>,
    scale: f32,
}

static WETS: Mutex<VecDeque<Wet>> = Mutex::new(VecDeque::new());

/// At `z` metres it is `slices[0] * log2(min(z / reach, 1) * slices[1] + 1)` into the volume, of 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rule {
    slices: [f32; 2],
    reach: f32,
}

impl Rule {
    /// `None` for numbers that are no such rule: the last slice would not lie anywhere near the end.
    fn of(reach: f32, slices: [f32; 2]) -> Option<Rule> {
        let last = slices[0] * (slices[1] + 1.0).log2();
        let is = (1.0..=1e6).contains(&reach) && slices.iter().all(|s| s.is_finite() && *s > 0.0) && (0.5..=2.0).contains(&last);
        is.then_some(Rule { slices, reach })
    }
}

struct Kept {
    cells: [u32; 3],
    format: DXGI_FORMAT,
    of: Option<(u64, Rule)>,
}

static KEPT: Mutex<Cache<Kept, ID3D12Resource>> = Mutex::new(Cache::new());

pub(super) fn poll(retire: bool, pressure: bool, through: impl Fn(Instant) -> bool) {
    let done = held(&KEPT).poll(retire, pressure, through);
    drop(done);
}

/// A number of 16 bits.
fn half(bits: u16) -> f32 {
    let (sign, exponent, rest) = (bits >> 15, i32::from(bits >> 10 & 31), f32::from(bits & 1023));
    let size = match exponent {
        0 => rest * 2f32.powi(-24),
        31 => f32::NAN,
        e => (1.0 + rest / 1024.0) * 2f32.powi(e - 15),
    };
    if sign == 0 { size } else { -size }
}

/// By what the engine multiplies how wet a place is; `None`: these bits are no such number.
fn wet_scale(word: u32) -> Option<f32> {
    let edge = half((word >> 16) as u16);
    (0.0..0.5).contains(&edge).then(|| 1.0 / (0.503_921_57 - edge))
}

/// The format of our copy of a volume, if it can be one of how much is let through.
fn shares(format: u32) -> Option<DXGI_FORMAT> {
    matches!(format, 1 | 2 | 9 | 10 | 23 | 24 | 26 | 27 | 28).then(|| plain(DXGI_FORMAT(format as i32)))
}

/// Whether a volume with so many cells is that of a picture of this size: about as wide for its height, to a cell each way.
fn covers(cells: [u32; 3], render: [u32; 2]) -> bool {
    let [w, h] = [cells[0], cells[1]].map(|n| n as f32);
    let shape = render[0] as f32 / render[1].max(1) as f32;
    w >= 2.0 && h >= 2.0 && ((w - 1.0) / (h + 1.0)..=(w + 1.0) / (h - 1.0)).contains(&shape)
}

/// How large our copy is.
fn sheet(cells: [u32; 3]) -> [u32; 2] {
    [cells[0] * ACROSS, cells[1] * cells[2].div_ceil(ACROSS)]
}

/// Copies each slice beside the one before. Both are at home, before and after.
///
/// # Safety
/// An open list; both textures stay until it has run, are of one family of formats, and `to` is a [`sheet`] of the volume `from`.
unsafe fn spread(list: &ID3D12GraphicsCommandList7, from: &ID3D12Resource, to: &ID3D12Resource, cells: [u32; 3]) {
    let place = |t: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer nobody counts.
        pResource: unsafe { std::mem::transmute_copy(t) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        ..Default::default()
    };
    turn_batch(list, &[(to, Is::Home, Is::CopiedInto)]);
    for z in 0..cells[2] {
        let part = D3D12_BOX { left: 0, top: 0, front: z, right: cells[0], bottom: cells[1], back: z + 1 };
        // SAFETY: the caller's.
        unsafe { list.CopyTextureRegion(&place(to), z % ACROSS * cells[0], z / ACROSS * cells[1], 0, &place(from), Some(&part)) };
    }
    turn_batch(list, &[(to, Is::CopiedInto, Is::Home)]);
}

impl Recorder {
    /// So many bytes of what such an entry shows, from a byte on.
    ///
    /// # Safety
    /// As [`Recorder::tell_of_rays`].
    unsafe fn constants_at<const N: usize>(&mut self, pipe: Pipe, (slot, entry): (u8, u32), from: usize) -> Option<[u8; N]> {
        // SAFETY: the caller's; room for as many.
        unsafe {
            let (address, size) = self.bytes_at(pipe, slot, entry)?;
            let mut bytes = [0u8; N];
            let there = size >= (from + N) as u64 && self.shared().space.read(address + from as u64, bytes.as_mut_ptr(), N as u64);
            there.then_some(bytes)
        }
    }

    /// [`MASKS`] was just dispatched.
    ///
    /// # Safety
    /// As [`Recorder::tell_of_rays`].
    pub(super) unsafe fn note_film(&mut self, pipe: Pipe) {
        if !switches::now().film_guides {
            return;
        }
        let r = self.shared();
        // SAFETY: the caller's: the dispatch has just used these entries.
        let mut seen = |(slot, entry): (u8, u32)| match unsafe { self.says(pipe, slot, entry) } {
            Some(Says::Shader { resource, .. }) => r.textures.get(resource.object),
            _ => None,
        };
        let (depth, wet) = (seen(MASKS_DEPTH), seen(WET));
        // SAFETY: the caller's.
        let scale = unsafe { self.constants_at::<4>(pipe, MATERIALS, WET_AT) }.and_then(|b| wet_scale(u32::from_le_bytes(b)));
        let Some(((depth, wet), scale)) = depth.zip(wet).zip(scale).filter(|((depth, wet), _)| size(depth) == size(wet)) else {
            without("the water on surfaces is not where it was looked for");
            return;
        };
        let one = Wet { frame: r.space.frames(), depth: depth.id, texture: Arc::downgrade(&wet), scale };
        let mut wets = held(&WETS);
        wets.retain(|w| w.depth != one.depth);
        keep(&mut wets, one);
    }

    /// [`HAZE`] was just dispatched.
    ///
    /// # Safety
    /// As [`Recorder::tell_of_rays`].
    pub(super) unsafe fn keep_haze(&mut self, pipe: Pipe) {
        if switches::now().haze_guides == 0 || !super::super::dlss::has_dlss() || !on() {
            return;
        }
        watch(self.shared());
        // SAFETY: the caller's.
        if let Err(why) = unsafe { self.copy_haze(pipe) } {
            without(why);
        }
    }

    /// (Not on a compute queue of its own: that may be at the next frame while the picture of this one still reads the copy.)
    ///
    /// # Safety
    /// As [`Recorder::keep_haze`].
    unsafe fn copy_haze(&mut self, pipe: Pipe) -> Result<(), &'static str> {
        if pipe != Pipe::Compute {
            return Err("the engine makes its haze beside the picture");
        }
        let r = self.shared();
        // SAFETY: the caller's, all the way down.
        unsafe {
            let volume = match self.says(pipe, VOLUME.0, VOLUME.1) {
                Some(Says::Shader { resource, .. }) => r.textures.get(resource.object),
                _ => None,
            };
            let volume = volume.filter(|t| t.title.volume() && t.title.samples <= 1).ok_or("how much the haze lets through is not where it was looked for")?;
            let cells = [volume.title.width as u32, volume.title.height, volume.title.depth];
            let format = shares(volume.format).filter(|_| cells.iter().zip(MOST_CELLS).all(|(&n, most)| (2..=most).contains(&n)));
            let format = format.ok_or("how much the haze lets through is of another format or size")?;
            // A smaller one beside it is that of another view.
            let larger = |k: &Kept| k.cells != cells && k.cells[0] >= cells[0] && k.of.is_some_and(|(at, _)| at.abs_diff(r.space.frames()) <= AGE);
            if held(&KEPT).current.as_ref().is_some_and(|(k, _)| larger(k)) {
                return Ok(());
            }
            let bytes = self.constants_at::<{ SLICES_AT + 8 - REACH_AT }>(pipe, RULE, REACH_AT).ok_or("the rule for the slices of the haze cannot be read")?;
            let word = |at: usize| f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
            let second = SLICES_AT - REACH_AT;
            let rule = Rule::of(word(0), [word(second), word(second + 4)]).ok_or("the rule for the slices of the haze is another")?;
            let there = held(&KEPT).acquire(|k| k.cells == cells && k.format == format);
            let ours = match there {
                Some(there) => there,
                None => {
                    let made = texture(&r.device, sheet(cells), format).map_err(|_| "no memory for the copy of the haze")?;
                    held(&KEPT).install(Kept { cells, format, of: None }, made)
                }
            };
            // (The lease lives across the call: the list may not even be open yet.)
            if !self.aside_at(std::slice::from_ref(&volume), &[], |list| spread(list, &volume.resource, &ours, cells)) {
                return Err("there was no list for the copy of the haze");
            }
            if let Some((kept, _)) = held(&KEPT).current.as_mut().filter(|(_, t)| Arc::ptr_eq(t, &ours)) {
                kept.of = Some((r.space.frames(), rule));
            }
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::info!("Ray Reconstruction: knows of the haze, {cells:?} cells of format {}, {rule:?}", volume.format);
            }
        }
        Ok(())
    }
}

struct Sheet {
    texture: Arc<ID3D12Resource>,
    cells: [u32; 3],
    format: DXGI_FORMAT,
    rule: Rule,
    /// So much of it is told of, of 1.
    share: f32,
}

/// What there is of both for a picture. It keeps our copy for as long as something may be recorded with it.
#[derive(Default)]
pub(super) struct Layers {
    film: Option<(Arc<Tex>, f32)>,
    haze: Option<Sheet>,
}

impl Layers {
    /// What is read of the engine's.
    pub(super) fn texture(&self) -> Option<&Arc<Tex>> {
        self.film.as_ref().map(|f| &f.0)
    }
}

/// `others`: the numbers of the surfaces' targets that the guides do not read. The water is in one of them, or it is not told of: what is bound as a
/// surface is as whole now as the others are.
pub(super) fn take(w: &Wanted, frame: u64, others: [u32; 3]) -> Layers {
    let now = switches::now();
    let film = now.film_guides.then(|| {
        let wets = held(&WETS);
        let one = wets.iter().find(|o| o.depth == w.depth.id && o.frame.abs_diff(frame) <= AGE)?;
        let texture = Tex::in_books(&one.texture).filter(|t| size(t) == w.render && others.contains(&t.id));
        if texture.is_none() {
            drop(wets);
            without("the water on surfaces is none of their targets");
            return None;
        }
        Some((texture?, one.scale))
    });
    let haze = (now.haze_guides != 0).then(|| {
        let kept = held(&KEPT);
        let (one, texture) = kept.current.as_ref()?;
        let (at, rule) = one.of?;
        (at.abs_diff(frame) <= AGE && covers(one.cells, w.render)).then(|| Sheet {
            texture: texture.clone(),
            cells: one.cells,
            format: one.format,
            rule,
            share: f32::from(now.haze_guides) / 10.0,
        })
    });
    Layers { film: film.flatten(), haze: haze.flatten() }
}

/// `None` in it: it could not be made, and is not tried again.
static PASS: Mutex<Option<Option<Pass>>> = Mutex::new(None);

/// What the pass reads beside its own.
pub(super) struct Under<'a> {
    pub(super) render: [u32; 2],
    /// The surfaces' way and smoothness, their colours, and the picture's depth, reversed.
    pub(super) facing: Seen<'a>,
    pub(super) colour: Seen<'a>,
    pub(super) depth: Seen<'a>,
    /// The snapshot of water with guides of its own, its depth, and its turn.
    pub(super) water: Option<(Seen<'a>, Seen<'a>, u32)>,
    /// How far mirrored light went, if the guides have it averaged; and up to which roughness it counts whole, and at all.
    pub(super) distance: Option<&'a Mirrored>,
    pub(super) reach: [f32; 2],
}

fn words(layers: &Layers, under: &Under, view: &View) -> [u32; WORDS] {
    let lens = view.lens().map(f32::to_bits);
    let mirror = under.distance.is_some_and(|d| d.kind == Kind::MirrorDepth);
    let mut flags = 0;
    for (on, bit) in [
        (layers.film.is_some(), FILM),
        (layers.haze.is_some(), HAZY),
        (under.water.is_some(), WATER),
        (under.distance.is_some(), HITS),
        (mirror, MIRRORED),
    ] {
        flags |= if on { bit } else { 0 };
    }
    let mut w = [0; WORDS];
    w[..4].copy_from_slice(&[under.render[0], under.render[1], flags, lens[12]]);
    w[4..16].copy_from_slice(&lens[..12]);
    // The places are those of the program's constants.
    w[16] = layers.film.as_ref().map_or(0.0, |f| f.1).to_bits();
    w[18..20].copy_from_slice(&under.reach.map(f32::to_bits));
    w[20..22].copy_from_slice(&under.distance.map_or([0; 2], |d| d.size));
    w[22] = under.water.map_or(0, |w| w.2);
    if let Some(haze) = &layers.haze {
        w[23] = haze.share.to_bits();
        w[24..27].copy_from_slice(&haze.cells);
        w[27] = ACROSS;
        w[28..31].copy_from_slice(&[haze.rule.slices[0], haze.rule.slices[1], haze.rule.reach].map(f32::to_bits));
    }
    w
}

/// Puts both into the guides, which are complete and which programs write, before and after.
pub(super) fn into_guides(device: &ID3D12Device, batch: &Batch, layers: &Layers, under: &Under, view: &View, guides: &Made5) {
    if layers.film.is_none() && layers.haze.is_none() {
        return;
    }
    let mut slot = held(&PASS);
    // (With views of its own: the upscaler's programs share a heap that is all but full.)
    let pass = slot.get_or_insert_with(|| {
        Pass::new(device, PROGRAM, WORDS as u32, READS as u32, 4)
            .inspect_err(|why| tracing::warn!("Ray Reconstruction: its guides say nothing of water on surfaces and of haze: {why}"))
            .ok()
    });
    let Some(pass) = pass else { return };
    let wet = layers.film.as_ref().map(|(t, _)| {
        let format = t.view_format(NUMBERS, false, 0).map_or_else(|| plain(DXGI_FORMAT(t.format as i32)), |f| DXGI_FORMAT(f as i32));
        (&t.resource, format)
    });
    let reads = [
        Some(under.facing),
        Some(under.colour),
        wet,
        Some(under.depth),
        under.water.map(|w| w.0),
        under.water.map(|w| w.1),
        under.distance.map(|d| (d.texture.as_ref(), d.format)),
        layers.haze.as_ref().map(|h| (h.texture.as_ref(), h.format)),
    ];
    let writes = [0, 1, 2, 3].map(|i| (&guides[i], FORMATS[i]));
    // What the program before wrote is there for this one.
    turn_batch(batch.list, &[0, 1, 2, 3].map(|i| (&guides[i], Is::Written, Is::Written)));
    pass.run_with(device, batch, &words(layers, under, view), &reads, &writes, &[], under.render.map(|n| n.div_ceil(8)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_ends_with_the_last_slice() {
        // What the engine says: ten doublings, up to 10 km.
        let rule = Rule { slices: [0.1, 1023.0], reach: 10000.0 };
        assert_eq!(Rule::of(10000.0, [0.1, 1023.0]), Some(rule));
        for (reach, slices) in [
            (0.0, [0.1, 1023.0]),
            (f32::NAN, [0.1, 1023.0]),
            (10000.0, [0.0, 0.0]),
            (10000.0, [-0.1, 1023.0]),
            (10000.0, [0.1, f32::INFINITY]),
            (10000.0, [5.0, 31.0]),
        ] {
            assert_eq!(Rule::of(reach, slices), None, "{reach} {slices:?}");
        }
    }

    #[test]
    fn water_counts_by_the_engines_number_or_not_at_all() {
        assert_eq!([half(0), half(0x3800), half(0x3c00), half(0xc000), half(1)], [0.0, 0.5, 1.0, -2.0, 2f32.powi(-24)]);
        assert!(half(0x7c00).is_nan() && half(0x7e00).is_nan());
        // Its lower half is another number. At 0 a place counts as wet all over where the target says half.
        let scale = wet_scale(0x0000_3c00).unwrap();
        assert!((scale * 0.503_921_57 - 1.0).abs() < 1e-6);
        assert!(wet_scale(0x3400_0000).unwrap() > scale, "from a quarter on it goes up faster");
        for no in [0x3800_0000, 0x3c00_0000, 0xb400_0000, 0x7e00_0000] {
            assert_eq!(wet_scale(no), None, "{no:x}");
        }
    }

    #[test]
    fn a_volume_is_that_of_a_picture_of_its_shape_and_each_slice_has_its_place() {
        let cells = [120, 68, 68];
        assert!(covers(cells, [1920, 1080]) && covers([160, 90, 64], [2560, 1440]));
        assert!(!covers(cells, [512, 512]) && !covers(cells, [1080, 1920]) && !covers([0, 0, 0], [1920, 1080]));
        assert_eq!(sheet(cells), [960, 68 * 9]);
        let places: std::collections::HashSet<_> = (0..cells[2]).map(|z| (z % ACROSS * cells[0], z / ACROSS * cells[1])).collect();
        assert_eq!(places.len(), 68);
        assert!(places.iter().all(|&(x, y)| x + cells[0] <= sheet(cells)[0] && y + cells[1] <= sheet(cells)[1]));
        assert_eq!([shares(26), shares(9), shares(41)], [Some(DXGI_FORMAT_R11G11B10_FLOAT), Some(DXGI_FORMAT_R16G16B16A16_FLOAT), None]);
    }

    /// The flags are the program's own.
    #[test]
    fn nothing_is_told_without_either() {
        let layers = Layers::default();
        assert!(layers.texture().is_none() && layers.film.is_none() && layers.haze.is_none());
        let source = include_str!("../../shaders/rr_layers.hlsl");
        for (name, bit) in [("FILM", FILM), ("HAZE", HAZY), ("WATER", WATER), ("HITS", HITS), ("MIRROR", MIRRORED)] {
            assert!(source.contains(&format!("#define {name} (1u << {})", bit.trailing_zeros())), "{name}");
        }
    }
}

#[cfg(test)]
#[path = "rr_layers_tests.rs"]
mod on_the_card;
