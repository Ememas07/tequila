//! Work buffers that three passes have in turn (`docs/PC_RENDER.md`, "Work buffers of the traced reflections").
//!
//! The title traces reflections three times a frame: for what is solid, for water and for glass. Each time has five work buffers of its own (the rays,
//! what they hit, two lists of the hits by material), alike to the last flag, and is done with them before the next begins. Each is written anew
//! before it is read, by programs that only write it. So one set does for all three.
//!
//! The title and every view know a buffer by its address, and that stays. Only the tiles behind it change: those of the first lie behind all three
//! ([`Space::share`]). That happens where a list is recorded in which one of them is about to be written for the first time in more than [`FRAMES`]
//! frames. Whichever rested as long gets the memory of another: no list on its way can read there, and what is recorded now runs behind the mapping.
//!
//! Waits of ours are for all memory (`waits.rs`), so at the end of a list the next one's writes wait for what was read, whatever the address.
//! Inside a list nobody says that the pass before is over: the first write of each buffer waits for that itself.
//!
//! `LARP_PC_SHARED_BUFFERS=0`: each has its own, as before.

use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, OnceLock};

use super::super::engine::Pipe;
use super::super::recorder::Recorder;
use super::super::vipt;
use super::{Backing, FRAMES, GRANULE, PER, Runs, STEP, Space, Tile};

/// The programs that write one of them first, and where: entries of the table [`WRITES`]. None of them reads what it writes there.
const FIRST: [(u64, &[u32]); 6] = [
    // The rays, for what is solid, for water and for glass.
    (0xfd83_93c7_f4e0_e3da, &[10]),
    (0x1127_6d0c_8bbe_180a, &[10]),
    (0xd2b1_69b8_2f67_ec5b, &[10]),
    // The list of those that are traced, and what they hit.
    (0xdd41_1d22_d78b_3625, &[5]),
    (0x6d7f_e774_5ab9_c6d8, &[14]),
    // The hits by material: two lists of one size.
    (0x8dd8_d739_047f_e557, &[3, 8]),
];
const WRITES: u8 = 1;
const PASSES: usize = 3;
/// The one that traces adds to the rays, and runs on where somebody leaves out the program that lays them out (paths do).
const TRACES: (u64, u32) = (0x6d7f_e774_5ab9_c6d8, 16);

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::super::dlss_inputs::says("LARP_PC_SHARED_BUFFERS"))
}

fn first_writes(hash: u64) -> Option<&'static [u32]> {
    FIRST.iter().find(|(h, _)| *h == hash).map(|(_, entries)| *entries)
}

/// Which buffers were written in the last [`FRAMES`] frames, and when.
#[derive(Default)]
struct Written(Vec<(u64, u64)>);

impl Written {
    /// `address` is written in frame `now`. Whether it rested before.
    fn now(&mut self, address: u64, now: u64) -> bool {
        self.0.retain(|(_, frame)| frame + FRAMES >= now);
        match self.0.iter_mut().find(|(at, _)| *at == address) {
            Some((_, frame)) => {
                *frame = now.max(*frame);
                false
            }
            None => {
                self.0.push((address, now));
                true
            }
        }
    }

    fn rests(&self, address: u64) -> bool {
        self.0.iter().all(|(at, _)| *at != address)
    }
}

static WRITTEN: Mutex<Written> = Mutex::new(Written(Vec::new()));

impl Recorder {
    /// The dispatch that comes next may be the first that writes one of the work buffers: it waits for the pass that had the memory before, and they get
    /// their common memory here. (Its tables are up to date.)
    ///
    /// # Safety
    /// As [`Recorder::dispatch`], right before it.
    pub(in super::super) unsafe fn takes_turns(&mut self, pipe: Pipe) {
        let Some(entries) = self.hashes()[0].and_then(first_writes) else { return };
        if !on() {
            return;
        }
        let mut own = [(0, 0); 2];
        for (own, &entry) in own.iter_mut().zip(entries) {
            // SAFETY: the caller's.
            match unsafe { self.bytes_at(pipe, WRITES, entry) } {
                Some(bytes) if bytes.0 != 0 => *own = bytes,
                // (The same program sorts for others, who have one list.)
                _ => return,
            }
        }
        let own = &own[..entries.len()];
        // SAFETY: the caller's.
        let rays = if self.hashes()[0] == Some(TRACES.0) { unsafe { self.bytes_at(pipe, WRITES, TRACES.1) } } else { None };
        let in_turn = self.waits_its_turn();
        let r = self.shared();
        let now = r.space.frames();
        // (Held to the end: nobody else may begin to write one of them meanwhile.)
        let mut written = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
        let rested = own.iter().filter(|(address, _)| written.now(*address, now)).count() == own.len();
        if let Some((address, _)) = rays {
            written.now(address, now);
        }
        // (While paths leave out some of these programs, less is known of what rests.)
        if !rested || !in_turn || vipt::open() {
            return;
        }
        let alike = r.buffers.alike(own[0].0).unwrap_or_default();
        let others = others(own, &alike);
        if others.is_empty() {
            tracing::info!("PC renderer: the work buffer at {:#x} keeps its own memory: {} look like it, frame {now}", own[0].0, alike.len());
        }
        for (n, others) in others.into_iter().enumerate() {
            let (this, len) = own[n];
            let Some((kept, others)) = keeper(this, &others, |address| written.rests(address)) else { continue };
            for other in others {
                match r.space.share(kept, other, len) {
                    Ok(0) => {}
                    Ok(bytes) => tracing::info!(
                        "PC renderer: the work buffer at {other:#x} lies where the one at {kept:#x} does, {} KiB less, {} MiB in all, frame {now}",
                        bytes >> 10,
                        r.space.in_common() >> 20
                    ),
                    Err(why) => tracing::warn!(why, "PC renderer: a work buffer keeps its own memory"),
                }
            }
        }
    }
}

/// The buffers of the other passes for each of this one's. `alike`: all that look like them, by address. Nothing unless they are as many as they should
/// be, and this pass's stand together among them.
fn others(own: &[(u64, u64)], alike: &[u64]) -> Vec<Vec<u64>> {
    let n = own.len();
    let sets = || alike.chunks_exact(n);
    if alike.len() != n * PASSES || !sets().any(|set| set.iter().eq(own.iter().map(|(address, _)| address))) {
        return Vec::new();
    }
    (0..n).map(|i| sets().map(|set| set[i]).filter(|&address| address != own[i].0).collect()).collect()
}

/// Whose memory all get, and who gets it. `this` rested. If one of the others did not, it keeps its own and the rest come to it; else `this` does. If two
/// did not, nothing may change behind either of them: another pause may be longer.
fn keeper(this: u64, others: &[u64], rests: impl Fn(u64) -> bool) -> Option<(u64, Vec<u64>)> {
    let (rest, busy): (Vec<u64>, Vec<u64>) = others.iter().partition(|&&address| rests(address));
    match busy[..] {
        [] => Some((this, rest)),
        [kept] => Some((kept, rest.into_iter().chain([this]).collect())),
        _ => None,
    }
}

impl Space {
    /// The memory behind the `len` bytes at `kept` lies behind those at `other` too from now on, and what lay there is free. Only granules that are
    /// wholly inside, have one buffer, and memory of the same kind. How many bytes that were. The caller knows that no list on its way reads or writes
    /// at `other`.
    ///
    /// Lists recorded now find the new tiles: [`Space::map`] only writes the mappings down, but whoever submits lists first lets their queue wait for all that
    /// was written down until then (`Mapper::before`, in front of each `ExecuteCommandLists` in `submit.rs`). And what lay at `other` may go to anybody at
    /// once, as in [`Space::frame`]: frames only count when the card is through with older lists (`ends.rs`), and nobody used it for more than [`FRAMES`].
    fn share(&self, kept: u64, other: u64, len: u64) -> Result<u64, String> {
        if kept == other || kept % GRANULE != other % GRANULE || !Self::holds(kept, len) || !Self::holds(other, len) {
            return Ok(0);
        }
        let inside = |address: u64| address.div_ceil(GRANULE)..(address + len) / GRANULE;
        let mut b = self.lock();
        let b = &mut *b;
        let mut runs = Runs::default();
        let mut moves = Vec::new();
        for (from, g) in inside(kept).zip(inside(other)) {
            let alone = |g: u64| b.users(g) == 1 && !b.meant.contains_key(&g) && !b.copied.contains(&g) && self.shown_at(g) == 0 && self.granule(g) != 0;
            let (Some(&tile), Some(&own)) = (b.places.get(&from), b.places.get(&g)) else { continue };
            if tile == own || !alone(from) || !alone(g) {
                continue;
            }
            let [to, was] = [tile, own].map(|t| b.heap(t.0).map(|h| (h.local, h.spill)));
            if to? != was? || [tile, own].iter().any(|t| b.heaps[t.0 as usize].shows.is_empty()) {
                continue;
            }
            // Every place that shows it, as in [`Space::back_with`].
            runs.add(g / PER, 0, (g % PER) as u32, tile);
            if let Some(second) = &b.second {
                for &n in second.at.get(&g).into_iter().flatten() {
                    runs.add(second.from / STEP, 0, (second.from % STEP / GRANULE) as u32 + n, tile);
                }
            }
            for (step, earlier, to) in self.seen_earlier(g) {
                runs.add(step, earlier, to, tile);
            }
            if self.also_before(g) {
                runs.add(g / PER - 1, 0, (g % PER + PER) as u32, tile);
            }
            moves.push((g, tile));
        }
        self.map(b, runs.0)?;
        let now = self.frames();
        for &(g, tile) in &moves {
            b.return_tile(g, now);
            b.places.insert(g, tile);
            *b.together.entry(tile).or_default() += 1;
            let heap = b.heap(tile.0)?;
            self.set_granule(g, Tile::new(heap.cpu + tile.1 as usize * GRANULE as usize, heap.gpu_upload, tile.1 == 0, heap.spill));
        }
        Ok(moves.len() as u64 * GRANULE)
    }

    /// So many bytes more there would be if each had its own.
    fn in_common(&self) -> u64 {
        self.lock().together.values().map(|&n| u64::from(n)).sum::<u64>() * GRANULE
    }

    /// A buffer is about to lie at these bytes. Another may have lain there just now that had its memory in common with others: the new one gets its own.
    /// (Under the lock. What [`Space::back_with`] finds without memory it maps anew in every place.)
    pub(super) fn apart(&self, b: &mut Backing, address: u64, len: u64) {
        if b.together.is_empty() || !Self::holds(address, len) {
            return;
        }
        let now = self.frames();
        for (g, _) in Self::touched(address, len) {
            if b.places.get(&g).is_some_and(|tile| b.together.contains_key(tile)) && b.return_tile(g, now) {
                self.set_granule(g, Tile(0));
                self.set_also_before(g, false);
                self.counts.given_back.fetch_add(GRANULE, Relaxed);
            }
        }
    }
}

impl Backing {
    /// One granule less lies in a tile. Whether others still do.
    pub(super) fn left_to_others(&mut self, tile: (u32, u32)) -> bool {
        let Some(others) = self.together.get_mut(&tile) else { return false };
        *others -= 1;
        if *others == 0 {
            self.together.remove(&tile);
            if self.together.is_empty() {
                tracing::info!("PC renderer: no work buffers lie in one memory any more");
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;

    #[test]
    fn a_buffer_rests_when_nobody_wrote_it_for_as_long_as_frames_are_on_their_way() {
        let mut w = Written::default();
        assert!(w.now(1, 100) && w.now(2, 100) && !w.now(1, 101) && !w.now(1, 101 + FRAMES));
        assert!(w.rests(2) && !w.rests(1) && w.now(2, 102 + FRAMES));
        assert!(w.now(1, 102 + 2 * FRAMES), "one frame more than any list takes");
    }

    #[test]
    fn only_three_sets_that_look_alike_are_taken_for_the_three_passes() {
        let one = |a| [(a, 8)];
        assert_eq!(others(&one(20), &[10, 20, 30]), [[10, 30]]);
        assert!(others(&one(20), &[10, 20]).is_empty() && others(&one(20), &[10, 20, 30, 40]).is_empty() && others(&one(25), &[10, 20, 30]).is_empty());
        let all = [10, 11, 20, 21, 30, 31];
        assert_eq!(others(&[(30, 8), (31, 8)], &all), [[10, 20], [11, 21]]);
        // (Two of one pass must never lie in one place.)
        assert!(others(&[(11, 8), (20, 8)], &all).is_empty() && others(&[(31, 8), (30, 8)], &all).is_empty());
        assert!(FIRST.iter().all(|(h, e)| first_writes(*h) == Some(*e)) && first_writes(1).is_none());
    }

    #[test]
    fn one_that_is_in_use_keeps_its_memory_and_all_others_come_to_it() {
        let busy = |list: &'static [u64]| move |address: u64| !list.contains(&address);
        assert_eq!(keeper(1, &[2, 3], busy(&[])), Some((1, vec![2, 3])));
        assert_eq!(keeper(1, &[2, 3], busy(&[3])), Some((3, vec![2, 1])));
        assert_eq!(keeper(1, &[2, 3], busy(&[2])), Some((2, vec![3, 1])));
        assert_eq!(keeper(1, &[2, 3], busy(&[2, 3])), None);
    }

    /// Two lie in one memory and the third does not: whichever order they come in, all end in one, and each tile is counted right.
    #[test]
    fn two_that_lie_together_come_to_the_third() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        let (len, at) = (4 * GRANULE, [3u64 << 30, 40 << 30, 50 << 30]);
        at.iter().for_each(|&a| _ = space.hold(a, len).expect("held"));
        let used = || space.lock().heaps.iter().map(|t| t.used).sum::<u32>();
        assert_eq!(space.share(at[0], at[1], len), Ok(len));
        let (kept, others) = keeper(at[0], &at[1..], |address| address != at[2]).expect("one is in use");
        assert_eq!((kept, used()), (at[2], 8));
        others.iter().for_each(|&other| assert_eq!(space.share(kept, other, len), Ok(len)));
        assert_eq!((used(), space.in_common()), (4, 2 * len));
        let (window, from) = space.place(at[1]).expect("a window");
        gpu.write_buffer(window, from, &vec![7; len as usize]);
        for a in at {
            let (window, from) = space.place(a).expect("a window");
            assert!(gpu.read_buffer(window, from, len) == vec![7; len as usize]);
            space.let_go(a, len);
        }
        (0..FRAMES).for_each(|_| space.frame());
        assert_eq!((used(), space.in_common()), (0, 0));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Three buffers in one memory, through every address the card has for them, and what becomes of it as they go and others come.
    #[test]
    fn buffers_that_take_turns_lie_in_one_memory() {
        let Some(gpu) = Gpu::get() else { return };
        let space = Space::new(&gpu.device).expect("the space");
        // (The second lies over the seam of two windows. Each ends inside a granule that somebody else has too.)
        let len = 4 * GRANULE + 100;
        let at = [3u64 << 30, (40u64 << 30) - 2 * GRANULE, 50u64 << 30];
        let put = |address: u64, n: u8| {
            let bytes = vec![n; len as usize];
            // SAFETY: our own vector.
            unsafe { space.write(address, bytes.as_ptr(), len) }.expect("written");
        };
        let seen = |address: u64| {
            let (window, from) = space.place(address).expect("a window");
            gpu.read_buffer(window, from, len)
        };
        for (n, &a) in at.iter().enumerate() {
            space.hold(a, len).expect("held");
            space.hold(a + len, 8).expect("held");
            put(a, n as u8 + 1);
        }
        let short = space.short(at[1], 64).expect("a second address");
        let used = || space.lock().heaps.iter().map(|t| t.used).sum::<u32>();
        let before = used();
        for &other in &at[1..] {
            assert_eq!(space.share(at[0], other, len), Ok(4 * GRANULE));
            assert_eq!(space.share(at[0], other, len), Ok(0), "once is enough");
        }
        assert_eq!((before - used(), space.in_common()), (8, 8 * GRANULE));
        // What the card writes through one it finds in the others, but for the granule that is not theirs alone.
        let (window, from) = space.place(at[2]).expect("a window");
        gpu.write_buffer(window, from, &vec![9; len as usize]);
        let whole = (4 * GRANULE) as usize;
        for (n, &a) in at.iter().enumerate() {
            let bytes = seen(a);
            assert!(bytes[..whole].iter().all(|&b| b == 9), "buffer {n}");
            assert!(bytes[whole..].iter().all(|&b| b == if n == 2 { 9 } else { n as u8 + 1 }), "the end of buffer {n}");
        }
        assert_eq!(gpu.read_buffer(space.place_of_any(short).expect("a window").0, short % STEP, 64), vec![9; 64]);
        // The first goes: the others keep the memory. What comes to its address at once, while lists may still read there, gets some of its own.
        space.let_go(at[0], len);
        space.hold(at[0], len).expect("held");
        put(at[0], 5);
        assert!(seen(at[0]).iter().all(|&b| b == 5) && seen(at[1])[..whole].iter().all(|&b| b == 9));
        assert_eq!(before - used(), 4);
        // All go, and each tile is free once.
        for &a in &at {
            space.let_go(a, len);
            space.let_go(a + len, 8);
        }
        (0..FRAMES).for_each(|_| space.frame());
        assert_eq!(used(), 0);
        let b = space.lock();
        assert!(b.together.is_empty() && b.places.is_empty());
        drop(b);
        assert_eq!(space.counts.backed.load(Relaxed), space.counts.given_back.load(Relaxed));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
