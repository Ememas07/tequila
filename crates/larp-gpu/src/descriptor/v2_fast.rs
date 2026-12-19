//! Adapted from larp-more-better v0.6.3 (GPL-3.0-or-later).
#![deny(unsafe_code)]

use std::sync::{
    Mutex, OnceLock,
    atomic::{
        AtomicU32, AtomicU64,
        Ordering::{Acquire, Relaxed, Release, SeqCst},
        fence,
    },
};

pub(crate) fn env_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        let enabled = !std::env::var("LARP_V2_DESC_FAST").is_ok_and(|value| {
            let value = value.trim();
            ["0", "false", "off", "no"]
                .iter()
                .any(|off| value.eq_ignore_ascii_case(off))
        });
        tracing::info!(
            enabled,
            "descriptors: v2 fast descriptor copy path (LARP_V2_DESC_FAST)"
        );
        enabled
    })
}

#[repr(align(64))]
struct CachePaddedCursor(AtomicU32);

/// Runs of at most this many slots are small: a list's single batches
/// (8 or 16 slots) and the views it makes one at a time. They are packed
/// into words small runs opened (and only those), opening free words from
/// the top of the pool down, while runs past it (promoted table bundles,
/// 33..=64 slots and more) go round the other words side by side. Mixed first fit let the
/// small runs a few lists hold for long scatter a slot or two into every
/// word: a heap with 28% of its slots free then had no run of 42 left
/// (`n=42 free=36750 capacity=130816`) and dropped the draw.
const SMALL_RUN: u32 = 16;

/// Each claimed bit belongs to its allocator until that owner gives it back.
/// Bits acquired during a multiword claim stay private until the claim succeeds.
pub(crate) struct AtomicSlotPool {
    total: u32,
    bits: Box<[AtomicU64]>,
    kept_mask: Box<[AtomicU64]>,
    cursor: CachePaddedCursor,
    free: AtomicU32,
    /// The last word's slots past `total`, always set.
    padding: u64,
    /// A bit per word of `bits`, set while the word has a taken slot
    /// (padding aside), and one set while all its bits are: hints only
    /// (`note`), which a claim checks against the word itself. 32 words of
    /// each for 131,072 slots, so a search passes 4,096 slots at a load.
    used: Box<[AtomicU64]>,
    full: Box<[AtomicU64]>,
    /// A bit per word a small run opened, until it is free again: the words
    /// small runs pack into. A large run's tail is never one, so a small
    /// run held long cannot pin a bundle's word after the bundle is gone.
    small: Box<[AtomicU64]>,
    /// The word the last small run was packed into, tried first.
    small_at: AtomicU32,
    /// The slot past the last large run, where the next one is looked for.
    large_at: AtomicU32,
}

fn low_bits(len: u32) -> u64 {
    if len == 64 { u64::MAX } else { (1 << len) - 1 }
}

/// The mask of a nonempty interval within word `w`.
fn word_mask(w: usize, start: u32, end: u32) -> u64 {
    let base = w as u32 * 64;
    let first = start.saturating_sub(base);
    let last = (end - base).min(64);
    low_bits(last) & !low_bits(first)
}

/// Sets or clears `bit` of a hint word, writing only on a change.
#[inline]
fn hint(summary: &AtomicU64, bit: u64, set: bool) {
    if (summary.load(SeqCst) & bit != 0) != set {
        if set {
            summary.fetch_or(bit, SeqCst);
        } else {
            summary.fetch_and(!bit, SeqCst);
        }
    }
}

impl AtomicSlotPool {
    pub(crate) fn new(total: u32) -> Self {
        let words = total.div_ceil(64) as usize;
        let padding = if total.is_multiple_of(64) {
            0
        } else {
            !low_bits(total % 64)
        };
        let summaries = words.div_ceil(64);
        let pool = Self {
            total,
            bits: (0..words)
                .map(|w| AtomicU64::new(if w + 1 == words { padding } else { 0 }))
                .collect(),
            kept_mask: (0..words).map(|_| AtomicU64::new(0)).collect(),
            cursor: CachePaddedCursor(AtomicU32::new(0)),
            free: AtomicU32::new(total),
            padding,
            used: (0..summaries).map(|_| AtomicU64::new(0)).collect(),
            full: (0..summaries).map(|_| AtomicU64::new(0)).collect(),
            small: (0..summaries).map(|_| AtomicU64::new(0)).collect(),
            small_at: AtomicU32::new(u32::MAX),
            large_at: AtomicU32::new(0),
        };
        if let Some(last) = words.checked_sub(1) {
            pool.note(last);
        }
        pool
    }

    /// Includes in-flight allocations and releases until their accounting is
    /// complete. Callers use the bitmap itself to decide slot ownership.
    #[inline]
    pub(crate) fn free(&self) -> u32 {
        let free = self.free.load(Relaxed);
        // A taker can debit a slot before its releaser credits it.
        if free <= self.total { free } else { 0 }
    }

    /// Takes the first `n` slots (the ones a heap never hands out), before
    /// any other claim.
    pub(crate) fn reserve(&self, n: u32) -> bool {
        n > 0 && n <= self.total && self.claim_range(0, n)
    }

    pub(crate) fn alloc(&self, n: u32) -> Option<u32> {
        if n == 0 || n > self.total {
            return None;
        }
        let placed = if n <= SMALL_RUN {
            self.alloc_small(n)
        } else {
            self.alloc_large(n)
        };
        // The hints can lag a word another thread just changed: the plain
        // scan of every word is the last word on whether a run is had.
        placed.or_else(|| self.alloc_scan(n))
    }

    /// A small run: in the word the last one went to, else in the highest
    /// word of small runs with room (from that word down, then from the
    /// top), else in the highest free word, which becomes one.
    fn alloc_small(&self, n: u32) -> Option<u32> {
        let words = self.bits.len();
        let at = self.small_at.load(Relaxed) as usize;
        let packed = if at < words {
            let (sw, bit) = (at / 64, 1u64 << (at % 64));
            (self.small[sw].load(Relaxed) & self.used[sw].load(Relaxed) & bit != 0)
                .then(|| self.claim_in_word(at, n))
                .flatten()
        } else {
            None
        };
        let below = at.min(words);
        let placed = packed
            .or_else(|| {
                self.each_word_down(
                    below,
                    |sw| {
                        self.small[sw].load(Relaxed)
                            & self.used[sw].load(Relaxed)
                            & !self.full[sw].load(Relaxed)
                    },
                    |w| self.claim_in_word(w, n),
                )
            })
            .or_else(|| {
                self.each_word_down(
                    words,
                    |sw| !self.used[sw].load(Relaxed),
                    |w| {
                        let at = self.claim_in_word(w, n)?;
                        hint(&self.small[w / 64], 1 << (w % 64), true);
                        Some(at)
                    },
                )
            })?;
        let w = placed as usize / 64;
        if w != at {
            self.small_at.store(w as u32, Relaxed);
        }
        Some(placed)
    }

    /// A large run: the first from the slot past the last one round, in
    /// words no small run packs into. Bundles live a few frames and go in
    /// the order they came, so they go round as a ring, side by side.
    fn alloc_large(&self, n: u32) -> Option<u32> {
        let at = self.large_at.load(Relaxed).min(self.total);
        for (mut from, to) in [(at, self.total), (0, at.saturating_add(n).min(self.total))] {
            while let Some(start) = self.find_large_run(from, to, n) {
                if self.claim_range(start, n) {
                    self.large_at.store((start + n) % self.total, Relaxed);
                    return Some(start);
                }
                from = start + 1;
            }
        }
        None
    }

    /// The first run of `n` free slots from `at` (starting before `to`)
    /// that meets no word of small runs and no full word, by the hints.
    fn find_large_run(&self, mut at: u32, to: u32, n: u32) -> Option<u32> {
        let mut len = 0;
        while at < to {
            let w = (at / 64) as usize;
            let (sw, bit) = (w / 64, 1u64 << (w % 64));
            if (self.small[sw].load(Relaxed) | self.full[sw].load(Relaxed)) & bit != 0 {
                len = 0;
                at = (w as u32 + 1) * 64;
                continue;
            }
            let offset = at % 64;
            let bits = self.bits[w].load(Relaxed) >> offset;
            if bits & 1 != 0 {
                len = 0;
                at += bits.trailing_ones().min(64 - offset);
            } else {
                let clear = bits.trailing_zeros().min(64 - offset);
                let start = at - len;
                len += clear;
                if len >= n {
                    return Some(start);
                }
                at += clear;
            }
        }
        None
    }

    /// Tries `claim` on each word `pick` names (by its summary word), the
    /// highest first: those below word `below`, then the rest.
    fn each_word_down(
        &self,
        below: usize,
        pick: impl Fn(usize) -> u64,
        mut claim: impl FnMut(usize) -> Option<u32>,
    ) -> Option<u32> {
        let words = self.bits.len();
        for upper in [false, true] {
            if upper && below >= words {
                break;
            }
            for sw in (0..self.used.len()).rev() {
                let base = sw * 64;
                let valid = low_bits((words - base).min(64) as u32);
                let under = low_bits(below.saturating_sub(base).min(64) as u32);
                let mut picked = pick(sw) & valid & if upper { !under } else { under };
                while picked != 0 {
                    let bit = 63 - picked.leading_zeros() as usize;
                    picked &= !(1u64 << bit);
                    if let Some(at) = claim(base + bit) {
                        return Some(at);
                    }
                }
            }
        }
        None
    }

    /// The first word with a run of `n` (at most 64) from the cursor round,
    /// else (for more than one slot) a run anywhere, across words too.
    fn alloc_scan(&self, n: u32) -> Option<u32> {
        let words = self.bits.len();
        if n <= 64 {
            let cursor = self.cursor.0.load(Relaxed) as usize % words;
            for offset in 0..words {
                if let Some(at) = self.claim_in_word((cursor + offset) % words, n) {
                    return Some(at);
                }
            }
            if n == 1 {
                return None;
            }
        }
        // Search from the physical start so a run through the cursor is seen.
        let mut from = 0;
        while let Some(start) = self.find_run(from, n) {
            if self.claim_range(start, n) {
                return Some(start);
            }
            from = start + 1;
        }
        None
    }

    /// A run of `n` (at most 64) free slots within word `w`, claimed.
    fn claim_in_word(&self, w: usize, n: u32) -> Option<u32> {
        let word = &self.bits[w];
        let mut bits = word.load(Relaxed);
        while let Some(bit) = zero_run(bits, n) {
            let claimed = bits | (low_bits(n) << bit);
            match word.compare_exchange_weak(bits, claimed, Acquire, Relaxed) {
                Ok(_) => {
                    self.claimed(n, w, claimed == u64::MAX);
                    self.note(w);
                    return Some(w as u32 * 64 + bit);
                }
                Err(current) => bits = current,
            }
        }
        None
    }

    /// Claims slots `start..start + n`, all or none.
    fn claim_range(&self, start: u32, n: u32) -> bool {
        let end = start + n;
        let first = (start / 64) as usize;
        let last = ((end - 1) / 64) as usize;
        let mut w = first;
        while w <= last {
            let mask = word_mask(w, start, end);
            let old = self.bits[w].load(Relaxed);
            if old & mask != 0
                || self.bits[w]
                    .fetch_update(Acquire, Relaxed, |word| {
                        (word & mask == 0).then_some(word | mask)
                    })
                    .is_err()
            {
                break;
            }
            w += 1;
        }
        if w > last {
            self.claimed(n, last, self.bits[last].load(Relaxed) == u64::MAX);
            (first..=last).for_each(|w| self.note(w));
            return true;
        }
        for claimed in first..w {
            self.bits[claimed].fetch_and(!word_mask(claimed, start, end), Release);
            self.note(claimed);
        }
        false
    }

    /// Brings word `w`'s hints up to its bits. A thread whose hint lands
    /// after another's change reads the word again and writes them over.
    fn note(&self, w: usize) {
        let (sw, bit) = (w / 64, 1u64 << (w % 64));
        let padding = if w + 1 == self.bits.len() {
            self.padding
        } else {
            0
        };
        let mut bits = self.bits[w].load(SeqCst);
        loop {
            hint(&self.used[sw], bit, bits & !padding != 0);
            hint(&self.full[sw], bit, bits == u64::MAX);
            if bits & !padding == 0 {
                hint(&self.small[sw], bit, false);
            }
            let now = self.bits[w].load(SeqCst);
            if now == bits {
                return;
            }
            bits = now;
        }
    }

    fn claimed(&self, n: u32, word: usize, full: bool) {
        self.free.fetch_sub(n, Relaxed);
        if full {
            self.cursor
                .0
                .store(((word + 1) % self.bits.len()) as u32, Relaxed);
        }
    }

    fn find_run(&self, mut at: u32, n: u32) -> Option<u32> {
        let mut len = 0;
        while at < self.total {
            let offset = at % 64;
            let bits = self.bits[(at / 64) as usize].load(Relaxed) >> offset;
            if bits & 1 != 0 {
                at += bits.trailing_ones().min(self.total - at);
                len = 0;
            } else {
                let clear = bits.trailing_zeros().min(64 - offset);
                let start = at - len;
                len += clear;
                if len >= n {
                    return Some(start);
                }
                at += clear;
            }
        }
        None
    }

    pub(crate) fn mark_kept(&self, rel_slot: u32) {
        if rel_slot < self.total {
            self.kept_mask[(rel_slot / 64) as usize].fetch_or(1 << (rel_slot % 64), Release);
        }
    }

    pub(crate) fn clear_kept(&self, rel_slot: u32) {
        if rel_slot < self.total {
            self.kept_mask[(rel_slot / 64) as usize].fetch_and(!(1 << (rel_slot % 64)), Release);
        }
    }

    #[cfg(test)]
    pub(crate) fn is_kept(&self, rel_slot: u32) -> bool {
        rel_slot < self.total
            && self.kept_mask[(rel_slot / 64) as usize].load(Acquire) & (1 << (rel_slot % 64)) != 0
    }

    /// Gives back slots from an owned allocation. The callback runs before
    /// the slot can be claimed again, so it can take the old resource safely.
    pub(crate) fn release_with(&self, at: u32, n: u32, mut on_taken_kept: impl FnMut(u32)) -> u32 {
        let end = at.saturating_add(n).min(self.total);
        if at >= end {
            return 0;
        }
        let first = (at / 64) as usize;
        let mut freed = 0;
        for w in first..=((end - 1) / 64) as usize {
            let taken = self.bits[w].load(Acquire) & word_mask(w, at, end);
            if taken == 0 {
                continue;
            }
            let kept = self.kept_mask[w].load(Acquire) & taken;
            let mut pending = kept;
            while pending != 0 {
                let bit = pending.trailing_zeros();
                on_taken_kept(w as u32 * 64 + bit);
                pending &= pending - 1;
            }
            if kept != 0 {
                self.kept_mask[w].fetch_and(!kept, Release);
            }
            let prev = self.bits[w].fetch_and(!taken, Release);
            self.note(w);
            freed += (prev & taken).count_ones();
        }
        if freed != 0 && self.free.fetch_add(freed, Relaxed) == 0 {
            self.cursor.0.store(first as u32, Relaxed);
        }
        freed
    }
}

fn zero_run(mut bits: u64, n: u32) -> Option<u32> {
    let mut offset = 0;
    while offset <= 64 - n {
        let clear = bits.trailing_zeros().min(64 - offset);
        if clear >= n {
            return Some(offset);
        }
        bits >>= clear;
        let taken = bits.trailing_ones();
        offset += clear + taken;
        if taken == 64 {
            break;
        }
        bits >>= taken;
    }
    None
}

const CHANGE_RING_CAP: usize = 4096;

#[derive(Default)]
struct ChangeSlot {
    seq_before: AtomicU64,
    start: AtomicU64,
    end: AtomicU64,
    seq_after: AtomicU64,
}

pub(crate) struct AtomicChangeRing {
    slots: Box<[ChangeSlot]>,
    mask: usize,
    write_lock: Mutex<()>,
    head_seq: AtomicU64,
}

impl AtomicChangeRing {
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::with_capacity(CHANGE_RING_CAP)
    }

    pub(crate) fn with_capacity(min_cap: usize) -> Self {
        let cap = min_cap.max(CHANGE_RING_CAP).next_power_of_two();
        Self {
            slots: (0..cap).map(|_| ChangeSlot::default()).collect(),
            mask: cap - 1,
            write_lock: Mutex::new(()),
            head_seq: AtomicU64::new(0),
        }
    }

    pub(crate) fn push(&self, start: u64, end: u64) -> u64 {
        self.publish(start, end, None, None)
    }

    /// Publishes the legacy sequence under the same writer lock as the head.
    pub(crate) fn push_with_seq(
        &self,
        start: u64,
        end: u64,
        published: &AtomicU64,
        buffer: Option<&AtomicU64>,
    ) {
        self.publish(start, end, Some(published), buffer);
    }

    fn publish(
        &self,
        start: u64,
        end: u64,
        published: Option<&AtomicU64>,
        buffer: Option<&AtomicU64>,
    ) -> u64 {
        let _writer = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(buffer) = buffer {
            buffer.fetch_add(1, SeqCst);
        }
        let seq = self.head_seq.load(Relaxed) + 1;
        let slot = &self.slots[seq as usize & self.mask];
        slot.seq_before.store(seq, Relaxed);
        fence(Release);
        slot.start.store(start, Relaxed);
        slot.end.store(end, Relaxed);
        slot.seq_after.store(seq, Release);
        self.head_seq.store(seq, SeqCst);
        if let Some(published) = published {
            published.store(seq, SeqCst);
        }
        seq
    }

    #[cfg(test)]
    pub(super) fn snapshot<T>(&self, read: impl FnOnce() -> T) -> T {
        let _writer = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        read()
    }

    pub(crate) fn seq(&self) -> u64 {
        self.head_seq.load(SeqCst)
    }

    fn read(&self, seq: u64) -> Option<(u64, u64)> {
        let slot = &self.slots[seq as usize & self.mask];
        if slot.seq_after.load(Acquire) != seq {
            return None;
        }
        let start = slot.start.load(Relaxed);
        let end = slot.end.load(Relaxed);
        // If either payload load saw a newer write, these fences synchronize
        // through that atomic and make the newer seq_before visible here.
        fence(Acquire);
        (slot.seq_before.load(Relaxed) == seq).then_some((start, end))
    }

    pub(crate) fn met_since(&self, stamp: u64, range: (u64, u64)) -> bool {
        let head = self.head_seq.load(Acquire);
        if head <= stamp {
            return false;
        }
        let cap = self.slots.len() as u64;
        head - stamp >= cap
            || (stamp + 1..=head).rev().any(|seq| {
                self.read(seq)
                    .is_none_or(|(start, end)| start < range.1 && range.0 < end)
            })
    }

    pub(crate) fn changes_in(&self, after: u64, upto: u64) -> Option<Vec<(u64, u64)>> {
        if upto <= after {
            return Some(Vec::new());
        }
        let cap = self.slots.len() as u64;
        if upto - after >= cap || upto > self.head_seq.load(Acquire) {
            return None;
        }
        (after + 1..=upto).rev().map(|seq| self.read(seq)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Barrier,
        atomic::{AtomicBool, Ordering::AcqRel},
    };

    #[test]
    fn atomic_slot_pool_8thread_no_duplicates_and_exact_reclaim() {
        let total = 2048 + 13;
        let pool = AtomicSlotPool::new(total);
        let live: Vec<_> = (0..total).map(|_| AtomicBool::new(false)).collect();
        let barrier = Barrier::new(8);
        std::thread::scope(|scope| {
            for worker in 0..8 {
                let (pool, live, barrier) = (&pool, &live, &barrier);
                scope.spawn(move || {
                    barrier.wait();
                    for turn in 0..512 {
                        let n = [1, 16, 64, 128][(turn + worker) % 4];
                        let at = (0..1000)
                            .find_map(|_| {
                                let found = pool.alloc(n);
                                if found.is_none() {
                                    std::thread::yield_now();
                                }
                                found
                            })
                            .expect("room for all eight owners");
                        assert!(at + n <= total);
                        let mark = |slot: u32| (slot as usize + worker + turn).is_multiple_of(3);
                        for slot in at..at + n {
                            assert!(!live[slot as usize].swap(true, AcqRel), "overlap at {slot}");
                            assert!(!pool.is_kept(slot));
                            if mark(slot) {
                                pool.mark_kept(slot);
                            }
                        }

                        let mut next = (at..at + n).filter(|&slot| mark(slot));
                        for slot in at..at + n {
                            assert!(live[slot as usize].swap(false, AcqRel));
                        }
                        let freed = pool.release_with(at, n, |slot| {
                            assert_eq!(next.next(), Some(slot));
                            assert!(pool.is_kept(slot));
                            assert_ne!(
                                pool.bits[(slot / 64) as usize].load(Acquire) & (1 << (slot % 64)),
                                0
                            );
                        });
                        assert_eq!(freed, n);
                        assert_eq!(next.next(), None);
                    }
                });
            }
        });
        assert!(live.iter().all(|slot| !slot.load(Relaxed)));
        assert_eq!(pool.free(), total);
        assert_eq!(pool.alloc(total), Some(0));
        assert_eq!(pool.alloc(1), None);
        assert_eq!(
            pool.release_with(0, u32::MAX, |_| panic!("stale kept bit")),
            total
        );
        assert_eq!(pool.release_with(0, total, |_| panic!("already free")), 0);
        assert_eq!(pool.free(), total);

        let short = AtomicSlotPool::new(70);
        assert!(short.reserve(1));
        assert_eq!(
            short.alloc(64),
            Some(1),
            "64 slots across the word boundary"
        );
        assert_eq!(short.alloc(16), None, "the last word is padded");
        short.mark_kept(2);
        short.clear_kept(2);
        assert_eq!(
            short.release_with(1, 64, |_| panic!("cleared kept bit")),
            64
        );

        // Small runs pack from the top, large ones take free words from
        // the bottom, so neither splits the other's room.
        let split = AtomicSlotPool::new(64 * 8);
        assert_eq!(
            split.alloc(8),
            Some(7 * 64),
            "a small run opens the highest free word"
        );
        assert_eq!(
            split.alloc(16),
            Some(7 * 64 + 8),
            "and the next packs beside it"
        );
        assert_eq!(split.alloc(42), Some(0), "a bundle starts at the bottom");
        assert_eq!(split.alloc(130), Some(42), "the next lies beside it");
        assert_eq!(split.alloc(1), Some(7 * 64 + 24));
        assert_eq!(split.release_with(7 * 64, 8, |_| {}), 8);
        assert_eq!(
            split.alloc(4),
            Some(7 * 64),
            "a hole of a word in use is filled first"
        );
    }

    /// A long session's lists: single batches (1, 8, 16 slots) and promoted
    /// table bundles (33..=64) held until their list retires a few frames
    /// on, a few of each held for hundreds of frames, kept at `free_pct`%
    /// of the slots free. Each frame also asks for every bundle of 42..=64.
    /// The bundles refused and asked for.
    fn churn(cap: u32, free_pct: u32, frames: u32) -> (u32, u32) {
        let pool = AtomicSlotPool::new(cap);
        assert!(pool.reserve(1));
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut rand = move |m: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % m
        };
        let floor = cap / 100 * free_pct;
        let mut held: Vec<(u32, u32, u32)> = Vec::new();
        let (mut refused, mut asked) = (0u32, 0u32);
        for frame in 0..frames {
            held.retain(|&(retire, at, n)| {
                if retire > frame {
                    return true;
                }
                assert_eq!(pool.release_with(at, n, |_| {}), n);
                false
            });
            while pool.free() > floor {
                let small = rand(10) < 7;
                let n = if small {
                    [1, 8, 16][rand(3) as usize]
                } else {
                    [33, 42, 48, 64][rand(4) as usize]
                };
                let long = rand(1000) < if small { 15 } else { 5 };
                let life = if long { 100 + rand(700) } else { 1 + rand(3) } as u32;
                asked += u32::from(!small);
                match pool.alloc(n) {
                    Some(at) => held.push((frame + life, at, n)),
                    None => {
                        refused += u32::from(!small);
                        break;
                    }
                }
            }
            for n in 42..=64 {
                asked += 1;
                match pool.alloc(n) {
                    Some(at) => assert_eq!(pool.release_with(at, n, |_| {}), n),
                    None => refused += 1,
                }
            }
        }
        for &(_, at, n) in &held {
            assert_eq!(pool.release_with(at, n, |_| {}), n);
        }
        assert_eq!(pool.free(), cap - 1);
        (refused, asked)
    }

    /// The support bundle's refusal, `n=42 free=36750 capacity=130816`
    /// (28% free): mixed first fit let long-held small runs split every
    /// word (3,528 of 142k bundles refused at 28% of 32Ki free). With small
    /// runs kept to words of their own none is refused there, and at 24%
    /// free fewer than one in a thousand.
    #[test]
    fn atomic_slot_pool_mixed_lifetimes_never_strand_a_bundle_run() {
        for cap in [130_816, 32 * 1024] {
            let (refused, asked) = churn(cap, 28, 1200);
            assert_eq!(
                refused, 0,
                "{refused} of {asked} bundles refused at 28% of {cap} free"
            );
        }
        let (refused, asked) = churn(32 * 1024, 24, 1500);
        assert!(
            refused * 1000 < asked,
            "{refused} of {asked} bundles refused at 24% free"
        );
    }

    #[test]
    fn atomic_change_ring_8thread_no_missed_overlap_and_wrap_conservative() {
        let ring = AtomicChangeRing::new();
        let stamp = ring.seq();
        assert!(!ring.met_since(stamp, (0, 8)));
        assert_eq!(ring.push(0, 8), stamp + 1);
        assert_eq!(ring.push(16, 24), stamp + 2);
        assert!(!ring.met_since(stamp, (8, 16)));
        assert_eq!(
            ring.changes_in(stamp, stamp + 2),
            Some(vec![(16, 24), (0, 8)])
        );

        let barrier = Barrier::new(10);
        std::thread::scope(|scope| {
            for writer in 0..2 {
                let (ring, barrier) = (&ring, &barrier);
                scope.spawn(move || {
                    barrier.wait();
                    for i in 0..CHANGE_RING_CAP as u64 {
                        let start = (i * 2 + writer + 2) * 16;
                        ring.push(start, start + 8);
                    }
                });
            }
            for _ in 0..8 {
                let (ring, barrier) = (&ring, &barrier);
                scope.spawn(move || {
                    barrier.wait();
                    for _ in 0..2048 {
                        assert!(ring.met_since(stamp, (1, 2)));
                        let head = ring.seq();
                        if let Some(changes) = ring.changes_in(head - 1, head) {
                            let [(start, end)] = changes[..] else {
                                panic!("one change per sequence")
                            };
                            assert_eq!(start % 16, 0);
                            assert_eq!(end, start + 8);
                            assert!(ring.met_since(head - 1, (start, end)));
                        }
                    }
                });
            }
        });
        assert!(ring.met_since(stamp, (u64::MAX - 1, u64::MAX)));
        assert_eq!(ring.changes_in(stamp, ring.seq()), None);
        assert_eq!(ring.changes_in(stamp, stamp + 1), None);
    }

    #[test]
    fn atomic_change_ring_with_capacity_retains_streaming_bursts() {
        let ring = AtomicChangeRing::with_capacity(1 << 14);
        let before = ring.seq();
        for i in 0..8192u64 {
            let start = (i + 1) * 64;
            ring.push(start, start + 32);
        }
        let after = ring.seq();
        let changes = ring
            .changes_in(before, after)
            .expect("burst within configured capacity must not overflow");
        assert_eq!(changes.len(), 8192);
        assert!(!ring.met_since(before, (0, 64)));
        assert!(ring.met_since(before, (64 * 4000, 64 * 4000 + 4)));
    }
}
