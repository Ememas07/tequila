//! The card's copy of the frames' data ([`super::super::cached`]), with memory only where the engine gets to (`LARP_PC_FRAME_PIECES=0`: all of it at once,
//! as before).
//!
//! Three of the engine's frame heaps lie in that part, with three turns each of 18, 2.5 and 10 MiB. A heap that runs over stops the game, so they are as
//! large as the worst frame would need, and a usual one fills less than half. The processor's side stays whole. Behind the copy memory comes in pieces
//! ([`PIECE`]): what is no frame heap, and the first bytes of each turn, as the engine shares the block out; the rest when a frame comes near.
//!
//! **Nothing is ever missing.** Where the copy has no memory yet, the card is shown the processor's own bytes, over the bus: slower to read, and right, as
//! on cards that have no copy at all. So nobody waits for a piece and a frame that suddenly needs all of a heap can have it.
//!
//! A piece is made by a thread of its own, for that takes a millisecond or more. It comes into use as its turn begins, when no list of the card's reads
//! there: first whoever is done with bytes finds it, then it gets what is there, and then the card is shown it. A piece with parts of two turns in it
//! never has such a moment and is there from the start. What has memory keeps it.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use super::super::cached::Cached;
use super::super::engine::rva;
use super::*;
use crate::title::get;

pub(in crate::render) const PIECE: usize = 1 << 20;
/// So much of each turn of the three heaps has memory from the start (the most in 122 runs of up to half an hour: 8.4, 1.7 and 2.4 MiB).
const AT_FIRST: [usize; HEAPS] = [8 << 20, usize::MAX, 3 << 20];
/// The next piece is made when a frame comes as near to its beginning as this.
const AHEAD: usize = 1 << 20;
/// After memory was refused, so many frames pass before it is asked for again.
const LATER: u32 = 300;

/// The heaps the processor reads too are the second to the fourth of the engine's six.
const FIRST: usize = 1;
const HEAPS: usize = 3;
/// Where the turns of each of the six begin, three addresses each, and how many turns they have.
const TURNS_AT: usize = 0x77A_E1D0;
const TURNS: usize = 0x77A_E280;

/// A turn of a heap: which heap, where the processor finds it, and its bytes.
pub(crate) type Turn = (usize, usize, usize);
/// Of each heap the bytes a frame took from below and from above.
pub(crate) type Used = [[usize; 2]; HEAPS];

pub(super) fn on() -> bool {
    super::super::dlss_inputs::says("LARP_PC_FRAME_PIECES")
}

/// The turns as the engine has just shared the block out, and the pool of lasting data behind them (address, bytes).
///
/// # Safety
/// `base` is the engine's image.
pub(crate) unsafe fn turns(base: usize) -> (Vec<Turn>, [usize; 2]) {
    // SAFETY: the caller's: variables of the engine's.
    unsafe {
        let (at, counts, sizes) = (get::<[[usize; 3]; 6]>(base + TURNS_AT), get::<[u32; 6]>(base + TURNS), get::<[u32; 6]>(base + rva::FRAME_HEAPS_BYTES));
        let of = |i: usize| (0..counts[i].min(3) as usize).map(move |n| (i - FIRST, at[i][n], sizes[i] as usize));
        ((FIRST..FIRST + HEAPS).flat_map(of).collect(), get(base + rva::LASTING))
    }
}

/// What the frame that ends took of each heap.
///
/// # Safety
/// As [`turns`].
pub(crate) unsafe fn used(base: usize) -> Used {
    // SAFETY: the caller's.
    let (now, sizes) = unsafe { (get::<[[u32; 2]; 6]>(base + rva::FRAME_HEAPS), get::<[u32; 6]>(base + rva::FRAME_HEAPS_BYTES)) };
    std::array::from_fn(|i| [now[i + FIRST][0] as usize, sizes[i + FIRST].saturating_sub(now[i + FIRST][1]) as usize])
}

/// Where each heap begins now.
///
/// # Safety
/// As [`turns`].
pub(crate) unsafe fn places(base: usize) -> [usize; HEAPS] {
    // SAFETY: the caller's.
    let at = unsafe { get::<[usize; 6]>(base + rva::FRAME_HEAPS_AT) };
    std::array::from_fn(|i| at[i + FIRST])
}

thread_local! {
    /// The arena this thread makes is to have its copy in pieces.
    static ASKED: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn asked() -> bool {
    ASKED.get()
}

/// Memory of the card's for some pieces in a row, not shown yet.
struct Ready {
    first: usize,
    count: usize,
    heap: Heap,
}

#[derive(Default)]
struct State {
    /// The pieces that are to have memory.
    wanted: Vec<bool>,
    ready: Vec<Ready>,
    wait: u32,
}

/// What of the copy has memory.
pub(in crate::render) struct Pieces {
    len: usize,
    /// Where the processor finds each piece of the copy (0: it has no memory, and the card reads the processor's bytes).
    cards: Box<[AtomicUsize]>,
    /// The turns, by their place in the copied part.
    turns: OnceLock<Vec<Turn>>,
    state: Mutex<State>,
    /// Somebody makes some.
    making: AtomicBool,
    /// Pieces that came after the start.
    later: AtomicUsize,
}

impl Pieces {
    pub(in crate::render) fn new(len: usize) -> Pieces {
        let n = len.div_ceil(PIECE);
        let state = State { wanted: vec![true; n], ..State::default() };
        let cards = (0..n).map(|_| AtomicUsize::new(0)).collect();
        Pieces { len, cards, turns: OnceLock::new(), state: Mutex::new(state), making: AtomicBool::new(false), later: AtomicUsize::new(0) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Calls `to` with each part of a stretch whose piece has memory: where the processor finds the copy of it, its place and its bytes. (Who was done with
    /// bytes has to have said so to the other processors before: a piece that comes meanwhile then has them, or is seen here.)
    pub(in crate::render) fn each(&self, off: usize, n: usize, mut to: impl FnMut(usize, usize, usize)) {
        let (mut from, end) = (off, off + n);
        while from < end {
            let piece = from / PIECE;
            let n = ((piece + 1) * PIECE).min(end) - from;
            let card = self.cards[piece].load(SeqCst);
            if card != 0 {
                to(card + from % PIECE, from, n);
            }
            from += n;
        }
    }

    /// Where the frame heaps end.
    pub(in crate::render) fn behind_heaps(&self) -> usize {
        self.turns.get().into_iter().flatten().map(|t| t.1 + t.2).max().unwrap_or(0)
    }

    fn bytes_of(&self, first: usize, count: usize) -> usize {
        (count * PIECE).min(self.len - first * PIECE)
    }

    /// Runs of pieces that are wanted and have no memory, each of one turn or of none.
    fn missing(&self, state: &State) -> Vec<(usize, usize)> {
        let coming = |i: usize| state.ready.iter().any(|r| (r.first..r.first + r.count).contains(&i));
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for i in (0..self.cards.len()).filter(|&i| state.wanted[i] && self.cards[i].load(Relaxed) == 0 && !coming(i)) {
            match runs.last_mut() {
                Some((first, count)) if *first + *count == i && self.turn_of(*first) == self.turn_of(i) => *count += 1,
                _ => runs.push((i, 1)),
            }
        }
        runs
    }

    /// The turn a piece lies in as a whole.
    fn turn_of(&self, piece: usize) -> Option<usize> {
        let (from, to) = (piece * PIECE, ((piece + 1) * PIECE).min(self.len));
        self.turns.get()?.iter().position(|&(_, at, bytes)| at <= from && to <= at + bytes)
    }

    /// The turns are known: the pieces that need no memory yet.
    fn lay_out(&self, turns: Vec<Turn>) {
        if self.turns.set(turns).is_err() {
            return;
        }
        let turns = self.turns.get().expect("set above");
        let mut state = self.state();
        for i in 0..self.cards.len() {
            state.wanted[i] = self.turn_of(i).is_none_or(|t| i * PIECE - turns[t].1 < AT_FIRST[turns[t].0]);
        }
    }

    /// A frame took so much: what the next ones may need is wanted too, in every turn. Whether something is to be made.
    fn took(&self, used: &Used) -> bool {
        let mut state = self.state();
        for &(heap, at, bytes) in self.turns.get().into_iter().flatten() {
            let [low, top] = used[heap].map(|n| n.min(bytes));
            let below = (at, at + (low + AHEAD).min(bytes));
            let above = (at + bytes - if top == 0 { 0 } else { (top + AHEAD).min(bytes) }, at + bytes);
            for (from, to) in [below, above].into_iter().filter(|(from, to)| from < to) {
                state.wanted[from / PIECE..=(to - 1) / PIECE].fill(true);
            }
        }
        if state.wait != 0 {
            state.wait -= 1;
            return false;
        }
        !self.missing(&state).is_empty()
    }

    /// What is ready for the turns that begin at these places.
    fn for_turns(&self, places: &[usize]) -> Vec<Ready> {
        let mut state = self.state();
        if state.ready.is_empty() {
            return Vec::new();
        }
        let turns = self.turns.get().map_or(&[][..], |t| t);
        let (now, later) = std::mem::take(&mut state.ready).into_iter().partition(|r| self.turn_of(r.first).is_some_and(|t| places.contains(&turns[t].1)));
        state.ready = later;
        now
    }

    pub(in crate::render) fn line(&self) -> String {
        let there: usize = (0..self.cards.len()).filter(|&i| self.cards[i].load(Relaxed) != 0).map(|i| self.bytes_of(i, 1)).sum();
        format!("{} of {} MiB of the copy have memory, {} of them since the start", there >> 20, self.len >> 20, (self.later.load(Relaxed) * PIECE) >> 20)
    }
}

impl Space {
    /// As [`Self::arena`], and the copy on the card gets its memory in pieces, where there is one.
    pub(crate) fn arena_in_pieces(&self, address: u64, len: u64, named: u64, read: u64) -> Result<usize, String> {
        ASKED.set(on());
        let made = self.arena(address, len, named, read);
        ASKED.set(false);
        made
    }

    fn pieces(&self) -> Option<(&Cached, &Pieces)> {
        let c = self.cached()?;
        Some((c, c.in_pieces()?))
    }

    /// The engine has shared the block out and the card does nothing with it yet: memory for what is always needed.
    pub(crate) fn frame_heaps_laid_out(&self, (turns, lasting): (Vec<Turn>, [usize; 2])) {
        let Some((c, p)) = self.pieces() else { return };
        if p.turns.get().is_some() {
            return;
        }
        let inside = |&(_, at, bytes): &Turn| bytes != 0 && at >= c.own() && at + bytes <= c.own() + c.len();
        let mut in_order = turns.clone();
        in_order.sort_unstable_by_key(|t| t.1);
        if turns.iter().all(inside) && in_order.windows(2).all(|two| two[0].1 + two[0].2 <= two[1].1) {
            p.lay_out(turns.iter().map(|&(heap, at, bytes)| (heap, at - c.own(), bytes)).collect());
        } else {
            tracing::warn!("PC renderer: the frame heaps are not where they always are ({turns:x?}): the whole copy gets memory");
        }
        self.make_pieces(p);
        let ready = std::mem::take(&mut p.state().ready);
        ready.into_iter().for_each(|r| self.show_piece(c, p, r));
        tracing::info!(
            "PC renderer: the frames' data: {}; the frame heaps have {} turns in {} MiB, {} KiB of lasting data at +{:#x} behind them",
            p.line(), turns.len(), p.behind_heaps() >> 20, lasting[1] >> 10, lasting[0].wrapping_sub(c.own())
        );
    }

    /// The frame heaps have turned: what the frame before took, and where they begin now. Nobody writes there yet.
    pub(crate) fn frame_heaps_turned(self: &Arc<Self>, used: Used, places: [usize; HEAPS]) {
        let Some((c, p)) = self.pieces() else { return };
        for r in p.for_turns(&places.map(|at| at.wrapping_sub(c.own()))) {
            p.later.fetch_add(r.count, Relaxed);
            self.show_piece(c, p, r);
        }
        if p.took(&used) && !p.making.swap(true, SeqCst) {
            let space = self.clone();
            let work = move || {
                if let Some((_, p)) = space.pieces() {
                    space.make_pieces(p);
                    p.making.store(false, SeqCst);
                }
            };
            if std::thread::Builder::new().name("pc-frame-pieces".into()).spawn(work).is_err() {
                p.state().wait = LATER;
                p.making.store(false, SeqCst);
            }
        }
    }

    /// Memory for all that is wanted and has none.
    fn make_pieces(&self, p: &Pieces) {
        let missing = p.missing(&p.state());
        for (first, count) in missing {
            let bytes = (p.bytes_of(first, count) as u64).next_multiple_of(GRANULE);
            let why = match self.heap(bytes) {
                // (Ordinary memory would only be a second copy of what the card reads there already.)
                Ok(heap) if heap.local => {
                    p.state().ready.push(Ready { first, count, heap });
                    continue;
                }
                Ok(heap) => {
                    self.discard_arena(vec![(bytes, heap)]);
                    "the card has no room".to_string()
                }
                Err(why) => why,
            };
            tracing::warn!(why, "PC renderer: no memory for {} KiB of the frames' data: the card reads them over the bus for now", bytes >> 10);
            p.state().wait = LATER;
            return;
        }
    }

    /// Memory of the card's comes into use. Whoever is done with bytes from here on copies them there; what was there before is copied now, as often as
    /// somebody is at work in it; and lists that are submitted later read it.
    fn show_piece(&self, c: &Cached, p: &Pieces, Ready { first, count, heap }: Ready) {
        let (off, bytes) = (first * PIECE, p.bytes_of(first, count));
        (0..count).for_each(|i| p.cards[first + i].store(heap.cpu + i * PIECE, SeqCst));
        // SAFETY: the engine's memory, which stays mapped; whoever writes there says so.
        unsafe { c.written_back_whole(c.own() + off, bytes) };
        let begins = self.title_address((c.own() + off) as u64) / GRANULE;
        let mut b = self.lock();
        let b = &mut *b;
        let n = b.heaps.len() as u32;
        b.heaps.push(Tiles::whole(heap));
        let tiles = (bytes as u64).div_ceil(GRANULE);
        let before: Vec<_> = (begins..begins + tiles).map(|g| b.places.get(&g).copied()).collect();
        let mut runs = Runs::default();
        let all = || (begins..begins + tiles).enumerate().map(|(tile, g)| (g, (n, tile as u32)));
        for (g, tile) in all() {
            b.places.insert(g, tile);
            runs.add(g / PER, 0, (g % PER) as u32, tile);
        }
        // Wherever else these addresses are shown: behind the end of the window before, in views of 12-byte texels, and at second addresses.
        for (g, tile) in all().filter(|&(g, _)| self.also_before(g)) {
            runs.add(g / PER - 1, 0, (g % PER + PER) as u32, tile);
        }
        for (g, tile) in all() {
            self.seen_earlier(g).for_each(|(window, earlier, to)| runs.add(window, earlier, to, tile));
            if let Some(second) = &b.second {
                for at in second.at.get(&g).into_iter().flatten() {
                    runs.add(second.from / STEP, 0, (second.from % STEP / GRANULE) as u32 + at, tile);
                }
            }
        }
        if let Err(why) = self.map(b, runs.0) {
            tracing::warn!(why, "PC renderer: {} KiB of the frames' data stay where they are", bytes >> 10);
            before.into_iter().enumerate().filter_map(|(i, was)| Some((begins + i as u64, was?))).for_each(|(g, was)| _ = b.places.insert(g, was));
            (0..count).for_each(|i| p.cards[first + i].store(0, SeqCst));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;

    const MIB: usize = 1 << 20;

    /// The engine's: three turns of 18, 2.5 and 10 MiB (and 128 bytes), then pools.
    fn laid(from: usize) -> Vec<Turn> {
        let mut at = from;
        let mut all = Vec::new();
        for (heap, bytes, of) in [(0, 18 * MIB, 18 * MIB), (1, 5 * MIB / 2, 5 * MIB / 2), (2, 10 * MIB, 10 * MIB + 128)] {
            for _ in 0..3 {
                all.push((heap, at, bytes));
                at += of;
            }
        }
        all
    }

    fn wanted(p: &Pieces) -> usize {
        p.state().wanted.iter().filter(|w| **w).count()
    }

    #[test]
    fn only_what_a_turn_has_to_itself_can_wait_and_grows_with_what_frames_take() {
        let p = Pieces::new(122 * MIB);
        assert_eq!((wanted(&p), p.missing(&p.state())), (122, vec![(0, 122)]));
        p.lay_out(laid(0));
        // 10 MiB of each turn of the first heap; of the third 6, for its turns begin within a piece.
        assert_eq!(wanted(&p), 74);
        let turns = p.turns.get().unwrap();
        for i in (0..122).filter(|&i| !p.state().wanted[i]) {
            let (heap, at, bytes) = turns[p.turn_of(i).expect("in a turn as a whole")];
            assert!(i * MIB >= at + AT_FIRST[heap] && (i + 1) * MIB <= at + bytes);
        }
        // What is usual needs nothing more; a byte past that the next piece in every turn; and something from above the last two.
        let before = wanted(&p);
        p.cards.iter().zip(&p.state().wanted).filter(|(_, w)| **w).for_each(|(c, _)| c.store(64, Relaxed));
        assert!(!p.took(&[[7 * MIB, 0], [2 * MIB, 0], [MIB, 0]]));
        assert_eq!(wanted(&p), before);
        assert!(p.took(&[[7 * MIB + 1, 0], [0, 0], [0, 0]]));
        assert_eq!((wanted(&p), p.missing(&p.state())), (before + 3, vec![(8, 1), (26, 1), (44, 1)]));
        assert!(p.took(&[[0, 1], [0, 0], [0, 0]]));
        assert_eq!(p.missing(&p.state()), [(8, 1), (16, 2), (26, 1), (34, 2), (44, 1), (52, 2)]);
        // Never past the end, whatever it says.
        assert!(p.took(&[[usize::MAX / 2, usize::MAX / 2]; 3]));
        assert_eq!(wanted(&p), 122);
        // After a refusal it waits.
        p.state().wait = 2;
        let no = [[0, 0]; 3];
        assert_eq!([p.took(&no), p.took(&no), p.took(&no)], [false, false, true]);
    }

    #[test]
    fn a_stretch_goes_only_where_there_is_memory() {
        let p = Pieces::new(3 * PIECE + 100);
        p.cards[1].store(0x1000, Relaxed);
        p.cards[3].store(0x9000, Relaxed);
        let of = |off, n| {
            let mut all = Vec::new();
            p.each(off, n, |to, off, n| all.push((to, off, n)));
            all
        };
        assert_eq!(of(0, PIECE), []);
        assert_eq!(of(PIECE - 8, 16), [(0x1000, PIECE, 8)]);
        assert_eq!(of(PIECE + 64, 2 * PIECE), [(0x1040, PIECE + 64, PIECE - 64), (0x9000, 3 * PIECE, 64)]);
        assert_eq!(p.bytes_of(2, 2), PIECE + 100);
    }

    #[test]
    fn the_card_reads_the_right_bytes_before_and_after_a_piece_has_memory() {
        let Some(gpu) = Gpu::get() else { return };
        let _alone = crate::render::overlap::frames_data_alone();
        let card = 8 * MIB as u64;
        let len = card + 122 * MIB as u64;
        // In one window, and over the border of two in the first turn.
        for address in [0x2ff3_0000u64, 5 * STEP - card - 12 * MIB as u64] {
            let space = Arc::new(Space::new(&gpu.device).expect("the space"));
            let cpu = space.arena_in_pieces(address, len, 1 << 20, card).expect("the arena");
            let Some((c, p)) = space.pieces() else {
                println!("no copy on this card, or none in pieces: nothing was tested");
                continue;
            };
            let own = c.own();
            assert_eq!((own, space.bytes_on_card()), (cpu + card as usize, card));
            let put = |off: usize, value: u32| unsafe { ((own + off) as *mut u32).write_volatile(value) };
            let seen = |off: usize| {
                let (window, at) = space.place(address).expect("a window");
                u32::from_le_bytes(gpu.read_buffer(window, at + card + off as u64, 4).try_into().unwrap())
            };
            // No piece yet: what the processor wrote, said or not.
            put(5 * MIB, 7);
            assert_eq!(seen(5 * MIB), 7);
            space.frame_heaps_laid_out((laid(own), [own + 100 * MIB, 4096]));
            let there = space.bytes_on_card();
            assert_eq!(there, len - 48 * MIB as u64);
            // It has the bytes that were there; new ones come when they are said.
            assert_eq!((seen(5 * MIB), p.cards[5].load(Relaxed) != 0, p.cards[12].load(Relaxed)), (7, true, 0));
            put(5 * MIB, 8);
            assert_eq!(seen(5 * MIB), 7);
            // SAFETY: the arena's memory, and nobody else is there.
            assert!(unsafe { space.written_back(own + 5 * MIB, 4) });
            assert_eq!(seen(5 * MIB), 8);
            // A frame takes more than there is memory for: the card has it at once.
            put(12 * MIB + 16, 9);
            // SAFETY: as above.
            unsafe { space.written_back(own + 12 * MIB + 16, 4) };
            assert_eq!(seen(12 * MIB + 16), 9);
            // Then there is some, and it is shown when its turn begins, not before.
            let used = [[12 * MIB + 20, 0], [0, 0], [0, 0]];
            let begin = |n: usize| std::array::from_fn(|i| laid(own)[3 * i + n].1);
            space.frame_heaps_turned(used, begin(1));
            while p.making.load(SeqCst) {
                std::thread::yield_now();
            }
            assert!(p.missing(&p.state()).is_empty());
            space.frame_heaps_turned(used, begin(2));
            assert_eq!(p.cards[12].load(Relaxed), 0);
            space.frame_heaps_turned(used, begin(0));
            assert!(p.cards[12].load(Relaxed) != 0 && p.cards[13].load(Relaxed) != 0 && p.cards[14].load(Relaxed) == 0);
            assert_eq!(seen(12 * MIB + 16), 9);
            put(12 * MIB + 16, 10);
            assert_eq!(seen(12 * MIB + 16), 9);
            // SAFETY: as above.
            unsafe { space.written_back(own + 12 * MIB + 16, 4) };
            assert_eq!((seen(12 * MIB + 16), space.bytes_on_card()), (10, there + 3 * 6 * MIB as u64));
            println!("{}", space.line());
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
