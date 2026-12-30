// SPDX-License-Identifier: GPL-3.0-or-later
// Hustler AMD (0ca8b35), by way of Mandy (6389577ef). The count, the table read before the dispatch and the texture that views share are ours.
//! Double glass that mirrors one picture (`shaders/glass_panes.hlsl`).
//!
//! The engine draws two panes that lie one behind the other in turns, as a chessboard or the one in one point of four, and sends rays for some of the
//! points only, for others every few frames. Where the two are not quite parallel (half a degree in the doors of some flats) the rays are at times the
//! one pane's and at times the other's, and all that is mirrored jumps to the side and back. So before the engine chooses its rays both get the direction
//! of one of them. Ray Reconstruction hears of the same direction: its copy of the layer ([`super::super::rr`]) is taken later in the frame.
//!
//! Mostly there is no such glass on the screen, and that costs next to nothing: a first step looks at one point of each eight by eight, writes down that it
//! found some and counts them. The rest runs only while it did a moment ago. (The processor reads that some frames late, which nobody sees.)
//!
//! `LARP_GLASS_PANES=0`, or `glass_panes = off` in `reflections.ini` while the game runs: nothing of it runs, neither the look nor the rest.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::engine::Pipe;
use super::super::passes::{Is, Pass, texture, turn};
use super::super::recorder::Recorder;
use super::super::records::Says;
use super::super::textures::Tex;
use super::{held, size};

/// The engine's programs that choose which points of glass get a ray, the second where rays in the picture itself go first. Both read [`LAYER`] at the
/// same place, and take its words apart the same way.
const CHOOSES: [u64; 2] = [0xd2b1_69b8_2f67_ec5b, 0xedb8_e662_37fc_38e6];
/// Glass as it was drawn, in the table every program can read: the way it faces with how rough it is above that, and its depth.
const LAYER: (u8, u32) = (0, 117);

const LOOKS: &[u8] = include_bytes!("../../../shaders/glass_panes_look.dxil");
const EVENS: &[u8] = include_bytes!("../../../shaders/glass_panes_even.dxil");
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32G32_UINT;
/// Points a look goes on by, and looks for which what one found counts: there are some on their way to the card, and a door may be hidden for a moment.
const EVERY: u32 = 8;
const COUNTS: u32 = 30;
/// Looks without any after which the texture for it goes: it is as large as the picture.
const RESTS: u32 = 1800;
/// Bytes between the rows of a copy.
const ROW: u32 = 256;
/// The log hears of double glass no more often than that.
const TELLS: Duration = Duration::from_secs(30);

/// What the looks found, on the card and where the processor reads it: the number of the last one that found some, and how many points all of them did.
struct Found {
    texture: ID3D12Resource,
    _back: ID3D12Resource,
    rows: D3D12_TEXTURE_COPY_LOCATION,
    at: *const u32,
    /// The cumulative point count when this particular pair was last retired.
    points: u32,
}

impl Found {
    fn new(device: &ID3D12Device) -> Result<Found, String> {
        let back = super::super::sheet::buffer(device, ROW.into(), D3D12_HEAP_TYPE_READBACK)?;
        let mut at = std::ptr::null_mut();
        // SAFETY: a buffer for reading back may stay mapped as long as it is there; it is all nought as it is made.
        unsafe { back.Map(0, None, Some(&mut at)) }.map_err(crate::d3d::err("what double glass is found by"))?;
        let footprint = D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R32_UINT, Width: 2, Height: 1, Depth: 1, RowPitch: ROW };
        let rows = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: nobody counts it, and the buffer lives as long as this does.
            pResource: unsafe { std::mem::transmute_copy(&back) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: footprint } },
        };
        Ok(Found { texture: texture(device, [2, 1], DXGI_FORMAT_R32_UINT)?, _back: back, rows, at: at.cast(), points: 0 })
    }

    /// The last look with some, and the points of all.
    fn read(&self) -> [u32; 2] {
        // SAFETY: only called after the list that may have written both words has retired.
        [0, 1].map(|i| unsafe { self.at.add(i).read_volatile() })
    }
}

/// What the log heard last.
struct Told {
    at: Option<Instant>,
    looks: u32,
    points: u32,
    some: bool,
}

impl Told {
    /// What the log is to hear now, if anything: `looks` and `points` are of all time, and may go round.
    fn news(&mut self, now: Instant, looks: u32, points: u32) -> Option<String> {
        let Some(at) = self.at else {
            *self = Told { at: Some(now), looks, points, some: false };
            return Some("double glass: looked for in each picture; nothing more here means that there is none".to_owned());
        };
        if now.saturating_duration_since(at) < TELLS {
            return None;
        }
        let (looked, found, before) = (looks.wrapping_sub(self.looks), points.wrapping_sub(self.points), self.some);
        *self = Told { at: Some(now), looks, points, some: found != 0 };
        match (found, before) {
            (0, false) => None,
            (0, true) => Some("double glass: none any more".to_owned()),
            _ => Some(format!(
                "double glass: {found} blocks of 8 by 8 pixels with two directions in the last {looked} pictures, {:.1} in each",
                f64::from(found) / f64::from(looked.max(1))
            )),
        }
    }
}

struct Kept {
    looks: Option<Pass>,
    evens: Option<Pass>,
    // Each pending look owns both ends of its copy until its list retires.
    pending: VecDeque<(Instant, u32, Found)>,
    free: Vec<Found>,
    last: u32,
    points: u32,
    /// What the engine's layer is made anew in, and its size: at least that of every view's layer so far.
    between: Option<([u32; 2], ID3D12Resource)>,
    /// Those that lists on their way may still use.
    left: Vec<(Instant, ID3D12Resource)>,
    /// How many looks there were, and how often two panes got one direction.
    looked: u32,
    evened: u64,
    told: Told,
    /// Something of ours could not be made, and is not tried again.
    broken: bool,
}

const NONE: Kept = Kept {
    looks: None,
    evens: None,
    pending: VecDeque::new(),
    free: Vec::new(),
    last: 0,
    points: 0,
    between: None,
    left: Vec::new(),
    looked: 0,
    evened: 0,
    told: Told { at: None, looks: 0, points: 0, some: false },
    broken: false,
};

// SAFETY: D3D12's objects are free-threaded; the mapped words are only read.
unsafe impl Send for Kept {}

static KEPT: Mutex<Kept> = Mutex::new(NONE);

/// Whether the engine chooses the rays of glass with this program.
pub(super) fn before(hash: u64) -> bool {
    CHOOSES.contains(&hash)
}

/// Whether look number `last` found some, not longer than `within` looks ago. (0: none ever did. The numbers may go round.)
fn since(last: u32, now: u32, within: u32) -> bool {
    last != 0 && now.wrapping_sub(last) <= within
}

/// The number of the look behind look number `n`.
fn next(n: u32) -> u32 {
    n.wrapping_add(1).max(1)
}

// Looks in flight, enough for several views. When full the look is left out, for its answer would have nowhere to go; the pass that evens the panes
// needs none and still runs. That one has no limit of its own: one would leave the pass out, and what is mirrored would jump, for as long as a
// single list does not end. (Its 64 sets of descriptors go round, as every pass's do.)
pub(super) const FLIGHTS: usize = 8;

impl Kept {
    fn collect(&mut self, through: impl Fn(Instant) -> bool) {
        while self.pending.front().is_some_and(|(when, ..)| through(*when)) {
            let (_, number, mut found) = self.pending.pop_front().unwrap();
            let [last, points] = found.read();
            // A discarded list or a miss leaves the last positive number untouched.
            if last == number {
                self.last = last;
            }
            self.points = self.points.wrapping_add(points.wrapping_sub(found.points));
            found.points = points;
            self.free.push(found);
        }
    }
}

/// Whether some was found a moment ago. None: there is nothing to record, neither the rest nor a look.
pub(super) fn completed(through: impl Fn(Instant) -> bool) -> Option<bool> {
    let mut kept = held(&KEPT);
    kept.collect(through);
    let there = since(kept.last, next(kept.looked), COUNTS);
    (!kept.broken && (there || kept.pending.len() < FLIGHTS)).then_some(there)
}

#[cfg(test)]
pub(super) fn there() -> Option<bool> {
    // Test callers have waited for the queue in Gpu::run.
    completed(|_| true)
}

/// Whether this is glass as we know it.
pub(super) fn fits(layer: &Tex) -> Result<(), String> {
    let of = &layer.title;
    if layer.view_format(17, false, 0) != Some(17) || of.samples > 1 || of.mips > 1 || of.depth > 1 {
        return Err(format!("its layer is another one: {of:?}"));
    }
    Ok(())
}

fn whole(texture: &ID3D12Resource) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: only lent for the copy.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    }
}

/// Records a look unless too many are on their way, and the rest if `there`; the layer is at home, before and after. `through`: whether the card is through with all that was sent by then.
pub(super) fn record(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, layer: &Tex, there: bool, through: impl Fn(Instant) -> bool) -> Result<(), String> {
    let mut kept = held(&KEPT);
    let done = recorded(&mut kept, device, list, layer, there, through);
    kept.broken |= done.is_err();
    done
}

/// Counts the double glass of a layer, and has the card copy the answer to where [`Kept::collect`] finds it.
fn look(kept: &mut Kept, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, of: [u32; 2], read: &[Option<(&ID3D12Resource, DXGI_FORMAT)>]) -> Result<(), String> {
    if kept.looks.is_none() {
        kept.looks = Some(Pass::new(device, LOOKS, 3, 1, 1)?);
    }
    let Some(looks) = &mut kept.looks else { return Err("no program".into()) };
    let found = match kept.free.pop() {
        Some(found) => found,
        None => Found::new(device)?,
    };
    kept.looked = next(kept.looked);
    let now = kept.looked;
    if let Some(news) = kept.told.news(Instant::now(), now, kept.points) {
        tracing::info!("{news}");
    }
    turn(list, &found.texture, Is::Home, Is::Written);
    looks.run(device, list, &[of[0], of[1], now], read, &[(&found.texture, DXGI_FORMAT_R32_UINT)], of.map(|s| s.div_ceil(8 * EVERY)));
    turn(list, &found.texture, Is::Written, Is::Home);
    // SAFETY: both ends are retained until the list is through.
    unsafe { list.CopyTextureRegion(&found.rows, 0, 0, 0, &whole(&found.texture), None) };
    turn(list, &found.texture, Is::Home, Is::Home);
    kept.pending.push_back((Instant::now(), now, found));
    Ok(())
}

fn recorded(
    kept: &mut Kept,
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList7,
    layer: &Tex,
    there: bool,
    through: impl Fn(Instant) -> bool,
) -> Result<(), String> {
    let of = size(layer);
    kept.left.retain(|(since, _)| !through(*since));
    let read = [Some((&layer.resource, FORMAT))];
    // (Asked here as well: another recorder can have filled the last spot after completed().)
    if kept.pending.len() < FLIGHTS {
        look(kept, device, list, of, &read)?;
    }
    // Without a look the number stays: what was found counts by looks, not by pictures.
    let (last, now) = (kept.last, kept.looked);

    // (Views of several sizes, as a mirror and the picture, share one: it only grows, or it would be made anew for each of them.)
    let small = kept.between.as_ref().is_some_and(|(has, _)| has[0] < of[0] || has[1] < of[1]);
    let mut wide = of;
    if small || !there && !since(last, now, RESTS) {
        if let Some((has, old)) = kept.between.take() {
            wide = [has[0].max(of[0]), has[1].max(of[1])];
            kept.left.push((Instant::now(), old));
        }
    }
    if !there {
        return Ok(());
    }
    if kept.evens.is_none() {
        kept.evens = Some(Pass::new(device, EVENS, 3, 1, 1)?);
    }
    if kept.between.is_none() {
        kept.between = Some((wide, texture(device, wide, FORMAT)?));
    }
    let (Some(evens), Some((_, ours))) = (&mut kept.evens, &kept.between) else { return Err("no program".into()) };
    turn(list, ours, Is::Home, Is::Written);
    evens.run(device, list, &[of[0], of[1], now], &read, &[(ours, FORMAT)], of.map(|s| s.div_ceil(8)));
    turn(list, ours, Is::Written, Is::Home);
    turn(list, &layer.resource, Is::Home, Is::Home);
    let part = D3D12_BOX { left: 0, top: 0, front: 0, right: of[0], bottom: of[1], back: 1 };
    // SAFETY: as above, and the part lies in both; the caller keeps the layer until the list has run.
    unsafe { list.CopyTextureRegion(&whole(&layer.resource), 0, 0, 0, &whole(ours), Some(&part)) };
    turn(list, &layer.resource, Is::Home, Is::Home);
    turn(list, ours, Is::Home, Is::Home);
    if kept.evened == 0 {
        tracing::info!("double glass: there is some on the screen, and it mirrors one picture from now on");
    }
    kept.evened += 1;
    Ok(())
}

/// None was ever seen.
#[cfg(test)]
pub(super) fn forget() {
    *held(&KEPT) = NONE;
}

/// The looks that nobody has read yet.
#[cfg(test)]
pub(super) fn flying() -> usize {
    held(&KEPT).pending.len()
}

/// How often two panes got one direction.
#[cfg(test)]
pub(super) fn evened() -> u64 {
    held(&KEPT).evened
}

/// The points all looks found, as far as the processor knows, and the size of the texture between.
#[cfg(test)]
pub(super) fn seen() -> (u32, Option<[u32; 2]>) {
    let mut kept = held(&KEPT);
    kept.collect(|_| true);
    (kept.points, kept.between.as_ref().map(|b| b.0))
}

impl Recorder {
    /// Before the engine chooses which points of glass get a ray.
    ///
    /// # Safety
    /// As [`Recorder::smooth_before`].
    pub(super) unsafe fn one_picture_in_double_glass(&mut self, pipe: Pipe) -> Result<(), String> {
        let r = self.shared();
        let Some(there) = completed(|when| r.lists.through(when)) else { return Ok(()) };
        // SAFETY: the caller's.
        let layer = match unsafe { self.says_before(pipe, LAYER.0, LAYER.1) } {
            Some(Says::Shader { resource, .. }) => r.textures.get(resource.object),
            _ => None,
        };
        let layer = layer.ok_or("its layer is not found")?;
        fits(&layer)?;
        let (layer, none): (&[Arc<Tex>], &[Arc<Tex>]) = (std::slice::from_ref(&layer), &[]);
        // (While path tracing runs this list counts as one that traces, and may wait for the builds and the end of the last frame as they do.)
        let (reads, writes) = if there { (none, layer) } else { (layer, none) };
        let mut done = Err("there is no list".to_owned());
        // SAFETY: the caller's.
        if !unsafe { self.aside_at(reads, writes, |list| done = record(&r.device, list, &layer[0], there, |when| r.lists.through(when))) } {
            return Err("the double glass list was not sent".into());
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_look_found_counts_for_a_while() {
        assert!(!since(0, 5, COUNTS), "none was ever found");
        assert!(since(5, 5, COUNTS) && since(5, 5 + COUNTS, COUNTS) && !since(5, 6 + COUNTS, COUNTS));
        assert!(since(u32::MAX, 3, COUNTS), "the numbers went round");
        assert_eq!([0, 5, u32::MAX].map(next), [1, 6, 1], "0 is no look");
        assert!(CHOOSES.into_iter().all(before) && !before(0) && !before(0x1069_ceb5_74bc_92ca));
    }

    #[test]
    fn the_log_hears_of_it_now_and_then() {
        let mut told = NONE.told;
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        assert!(told.news(at(0), 1, 0).is_some_and(|said| said.contains("looked for")));
        assert_eq!(told.news(at(31), 1800, 0), None, "none is not worth a line");
        assert_eq!(told.news(at(40), 2300, 500), None, "not so soon");
        assert!(told.news(at(62), 2800, 2500).is_some_and(|said| said.contains("2500 blocks") && said.contains("last 1000 pictures, 2.5 in each")));
        assert!(told.news(at(93), 3000, 2500).is_some_and(|said| said.contains("none any more")));
        assert_eq!(told.news(at(124), 3100, 2500), None, "once");
        // Both counts went round.
        told = Told { at: Some(at(0)), looks: u32::MAX, points: u32::MAX - 9, some: true };
        assert!(told.news(at(31), 9, 10).is_some_and(|said| said.contains("20 blocks") && said.contains("last 10 pictures")));
    }
}
