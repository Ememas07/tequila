//! Work textures that three passes have in turn (`docs/PC_RENDER.md`, "Work textures of the traced reflections").
//!
//! The title traces reflections three times a frame: for what is solid, for water and for glass. Each time has a set of work textures of its own, as
//! large as the picture and alike to the last flag, and is done with it before the next begins. Nothing in them outlives the frame: each pass first
//! marks the whole picture, writes what it marked and reads no more than that. So one set does for all three.
//!
//! Which object is which the programs say ([`Recorder::tell_of_shared`]): the one that lays the rays out writes most of a set, always at the same places
//! of its table. The sets behind the first are then given back as idle targets are, once no picture on its way can show it ([`unite`]), and when the
//! engine next writes one it gets the memory of the first ([`instead`]). Each keeps a [`Tex`] of its own: its number, its views and its layouts, which are
//! all at home between lists. Two have to know that they are one: who compares what two lists touch ([`as_one`]), and the tracker, for one list may have
//! two passes in it (`Tracker::makes_way`). The first thing done to a set is a write, whose barrier waits for all reads and writes before it, so nothing
//! of a pass can fall before the end of the last.
//!
//! `LARP_PC_SHARED_RAYS=0`: each has its own, as before.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use super::super::engine::Pipe;
use super::super::overlap::Touch;
use super::super::records::Says;
use super::super::recorder::Recorder;
use super::{FRAMES, Shape, Tex, Textures, alias};

/// The programs that lay the rays out: for what is solid, for water, for glass. (Those without traced rays beside them were not looked at.)
const LAYS_OUT: [u64; PASSES] = [0xfd83_93c7_f4e0_e3da, 0x1127_6d0c_8bbe_180a, 0xd2b1_69b8_2f67_ec5b];
/// Where they write: the table, and the entry of each kind. What is solid has two textures of words. Its [`MARKS`] are read once more when mirrors are
/// drawn, behind the glass, and stay out of this; the other, which only the tracing itself reads, goes with the marks of water and glass.
const WRITES: u8 = 1;
const MARKS: [u32; PASSES] = [13, 17, 17];
const PLACES: [(usize, u32); 3] = [(LENGTHS, 15), (1, 14), (2, 16)];
/// The program that fills in what was not traced writes the last kind, and beside it the first, which says whose it is.
const FILLS: u64 = 0x09a7_3f5b_cb3e_e2e8;
const FILLS_LENGTHS: u32 = 4;
const FILLS_COLOURS: u32 = 3;

const PASSES: usize = 3;
const KINDS: usize = 5;
const LENGTHS: usize = 0;
const WORDS: usize = 3;
const COLOURS: usize = 4;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::super::dlss_inputs::says("LARP_PC_SHARED_RAYS"))
}

/// The title's objects, by kind and pass. (0: not told yet.)
static BOOK: Book = Book { objects: [const { [const { AtomicUsize::new(0) }; PASSES] }; KINDS], news: AtomicBool::new(false), hidden: AtomicU64::new(0) };

struct Book {
    objects: [[AtomicUsize; PASSES]; KINDS],
    /// Some may still have memory of their own ([`unite`]).
    news: AtomicBool,
    /// Frames in a row without the world in them.
    hidden: AtomicU64,
}

impl Book {
    fn tell(&self, kind: usize, pass: usize, object: usize) {
        let place = &self.objects[kind][pass];
        if object == 0 || place.load(Relaxed) == object {
            return;
        }
        self.forget(object);
        place.store(object, Relaxed);
        self.news.store(true, Relaxed);
    }

    fn forget(&self, object: usize) {
        for place in self.objects.iter().flatten() {
            _ = place.compare_exchange(object, 0, Relaxed, Relaxed);
        }
    }

    /// The kind and the pass of an object.
    fn place(&self, object: usize) -> Option<(usize, usize)> {
        let at = self.objects.iter().flatten().position(|o| object != 0 && o.load(Relaxed) == object)?;
        Some((at / PASSES, at % PASSES))
    }

    fn of(&self, kind: usize) -> [usize; PASSES] {
        std::array::from_fn(|pass| self.objects[kind][pass].load(Relaxed))
    }
}

impl Recorder {
    /// The last dispatch may be one that says which textures are the work textures.
    ///
    /// # Safety
    /// As [`Recorder::dispatch`], right behind it.
    pub(in super::super) unsafe fn tell_of_shared(&mut self, pipe: Pipe) {
        let Some(hash) = self.hashes()[0] else { return };
        let pass = LAYS_OUT.iter().position(|&p| p == hash);
        if pass.is_none() && hash != FILLS || !on() {
            return;
        }
        // SAFETY: the caller's.
        let mut written = |entry| match unsafe { self.says(pipe, WRITES, entry) } {
            Some(Says::Unordered { resource, .. }) => resource.object,
            _ => 0,
        };
        if let Some(pass) = pass {
            BOOK.tell(WORDS, pass, written(MARKS[pass]));
            for (kind, entry) in PLACES {
                BOOK.tell(kind, pass, written(entry));
            }
        } else if let Some((LENGTHS, pass)) = BOOK.place(written(FILLS_LENGTHS)) {
            BOOK.tell(COLOURS, pass, written(FILLS_COLOURS));
        }
    }
}

/// An object is the engine's no longer. (Another may get its address.)
pub(super) fn forget(object: usize) {
    BOOK.forget(object);
}

/// Nobody but shaders has to do with it, and it does not take turns with others already (`alias.rs`).
fn is_work(t: &Tex) -> bool {
    t.in_place.is_none() && t.beside.is_none() && t.map_layout.is_none() && t.shares.is_none() && !t.depth() && !t.presented.load(Relaxed)
}

impl Textures {
    /// The object's texture, if it is one of those. (No use of it: none of them is kept by this.)
    fn work(&self, object: usize) -> Option<Arc<Tex>> {
        self.live.shard(object).read().unwrap_or_else(|e| e.into_inner()).get(&object).filter(|t| is_work(t)).cloned()
    }
}

/// Frame `now` begins: those that have memory of their own beside the first of their kind give it back. Their views show nothing until they are written
/// again, also to frames the card still has. So each waits until it was not used for as long as those may take (no water is in sight, a menu or the map
/// is open), or the world was not shown for as long (it loads).
pub(super) fn unite(textures: &Textures, now: u64, in_world: bool) {
    let hidden = if in_world { 0 } else { BOOK.hidden.load(Relaxed) + 1 };
    BOOK.hidden.store(hidden, Relaxed);
    if !BOOK.news.swap(false, Relaxed) {
        return;
    }
    let quiet = |t: &Arc<Tex>| hidden > FRAMES || t.used.load(Relaxed) + FRAMES < now;
    for kind in 0..KINDS {
        let mut there = BOOK.of(kind).into_iter().filter_map(|object| Some((object, textures.work(object)?)));
        let Some((_, first)) = there.next() else { continue };
        for (object, t) in there {
            // (Views of one that does not rest are written once and for all.)
            if !t.rests || t.title != first.title || t.laid != first.laid || t.resource == first.resource {
                continue;
            }
            let Some(t) = textures.live.remove_if(object, t.id, textures.opt2, quiet) else {
                BOOK.news.store(true, Relaxed);
                continue;
            };
            if let Some(tell) = textures.rested.get() {
                tell(object);
            }
            textures.retire(t);
        }
    }
}

/// The engine is about to write a texture that is not there: if it is a work texture, one in the memory of another pass's.
pub(super) fn instead(textures: &Textures, object: usize, laid: u32, shape: &Shape) -> Option<Tex> {
    let (kind, _) = BOOK.place(object)?;
    let of = BOOK.of(kind).into_iter().filter(|&o| o != object && o != 0);
    let first = of.filter_map(|o| textures.work(o)).find(|t| t.fits(shape) && t.laid == laid)?;
    let t = lies_in(textures, &first);
    tracing::info!(
        "PC renderer: work texture tex{} ({}x{} format {}) lies where tex{} does, {} KiB less",
        t.id, shape.width, shape.height, first.format, first.id, textures.size(&first.title, first.format, first.flags) >> 10
    );
    Some(t)
}

/// Another texture in the memory of `first`.
fn lies_in(textures: &Textures, first: &Tex) -> Tex {
    let id = textures.next.fetch_add(1, Relaxed);
    super::super::listing::made(id, first.title.width, first.title.height, first.format);
    tell_one(id, one(first.id));
    Tex {
        resource: first.resource.clone(),
        near: first.near,
        id,
        title: first.title,
        format: first.format,
        casts: first.casts.clone(),
        flags: first.flags,
        planes: first.planes,
        beside: None,
        lamps: OnceLock::new(),
        // (The memory counts once.)
        own_bytes: 0,
        in_place: None,
        laid: first.laid,
        address: 0,
        in_alias_pool: false,
        presented: AtomicBool::new(false),
        rests: false,
        used: AtomicU64::new(0),
        play_used: AtomicU64::new(textures.play_frame.load(Relaxed)),
        let_go: AtomicBool::new(false),
        map_layout: None,
        watch: alias::Watch::default(),
        shares: None,
        lies_at: OnceLock::new(),
        pages: Mutex::default(),
    }
}

/// For tests of who has to do with two in one memory.
#[cfg(test)]
pub(in super::super) fn beside(textures: &Textures, first: &Tex) -> Arc<Tex> {
    // (Numbers no other test has: what [`ONES`] says is for all.)
    textures.next.store(0x6000_0000, Relaxed);
    Arc::new(lies_in(textures, first))
}

/// Numbers of textures that lie where another does (above), and that one's (below). The last of them: numbers are never used twice, and there are no
/// more alive than [`KINDS`] times two.
static ONES: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];
static TOLD: AtomicU32 = AtomicU32::new(0);

fn tell_one(id: u32, first: u32) {
    let n = TOLD.load(Relaxed) as usize % ONES.len();
    ONES[n].store(u64::from(id) << 32 | u64::from(first), Relaxed);
    TOLD.fetch_add(1, Relaxed);
}

/// The number that stands for all textures in the same memory.
pub(in super::super) fn one(id: u32) -> u32 {
    let told = ONES.len().min(TOLD.load(Relaxed) as usize);
    ONES[..told].iter().map(|o| o.load(Relaxed)).find(|o| (o >> 32) as u32 == id).map_or(id, |o| o as u32)
}

/// Whether another texture lies, or lay, in the memory of this one.
pub(in super::super) fn is_one(id: u32) -> bool {
    let told = ONES.len().min(TOLD.load(Relaxed) as usize);
    ONES[..told].iter().map(|o| o.load(Relaxed)).any(|o| (o >> 32) as u32 == id || o as u32 == id)
}

/// What a list touched, for whoever compares it with another's.
pub(in super::super) fn as_one(touch: &mut Touch) {
    if TOLD.load(Relaxed) != 0 {
        touch.reads.iter_mut().for_each(|r| r.0 = one(r.0));
        touch.writes.iter_mut().for_each(|w| *w = one(*w));
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::overlap::By;
    use super::super::super::testgpu::Gpu;
    use super::*;

    /// The one test of the book: there is only one.
    #[test]
    fn work_textures_of_later_passes_come_back_in_the_memory_of_the_first() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::new(&gpu.device).expect("textures");
        // (Numbers no other test has: what [`ONES`] says is for all.)
        all.next.store(0x5000_0000, Relaxed);
        let frames = || (0..FRAMES + 2).for_each(|_| all.frame());
        let words = |width| [3, 0, 0, 0, width, 0, 1024, 1 | 1 << 16, 34, 1, 0, 0x102, super::super::UNORDERED, 0];
        let objects = [0x51a_1000usize, 0x51a_2000, 0x51a_3000];
        all.test_alias_objects.lock().unwrap().extend(objects);
        let make = |o: usize| all.of(o, &words(1024)).expect("a texture");
        let own = objects.map(make);
        let bytes = own[0].bytes();
        assert!(own.iter().all(|t| t.rests && t.bytes() == bytes) && own[0].resource != own[1].resource);
        for (pass, object) in objects.into_iter().enumerate() {
            BOOK.tell(LENGTHS, pass, object);
        }
        assert_eq!(BOOK.place(objects[1]), Some((LENGTHS, 1)));
        frames();
        assert_eq!(objects.map(|o| all.work(o).is_some()), [true, false, false]);
        let now = objects.map(make);
        assert_eq!(now[0].id, own[0].id, "the first stays");
        for t in &now[1..] {
            assert!(t.resource == own[0].resource && t.id != own[0].id);
            assert_eq!((t.bytes(), one(t.id)), (0, own[0].id));
        }
        assert_eq!(all.bytes_there(), bytes);
        // Nothing more happens to them.
        frames();
        assert_eq!(objects.map(|o| make(o).id), now.each_ref().map(|t| t.id));
        let mut touch = Touch::default();
        touch.reads(now[1].id, By::Copy);
        touch.writes.push(now[2].id);
        as_one(&mut touch);
        assert_eq!((touch.reads[0].0, touch.writes[0]), (own[0].id, own[0].id));
        // Another size is another texture, and so is another object at the same address.
        assert!(all.of(objects[1], &words(512)).expect("a texture").resource != own[0].resource);
        all.let_go(objects[2], 0);
        assert_eq!(BOOK.place(objects[2]), None);
        assert!(make(objects[2]).resource != own[0].resource);
        // The first goes: whoever lies there keeps the memory, and it comes back to it.
        BOOK.tell(LENGTHS, 2, objects[2]);
        frames();
        let third = make(objects[2]);
        assert!(third.resource == own[0].resource);
        all.released(objects[0], own[0].id);
        assert!(make(objects[0]).resource == third.resource);
        objects.into_iter().for_each(forget);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
