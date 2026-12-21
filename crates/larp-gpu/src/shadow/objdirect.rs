//! `LARP_OBJECT_DIRECT` (on by default, `0|off|false|no` turns it off;
//! verified with no issue across 25+ open-world runs; LarpCity #5707, after Nipeno's
//! `RicerBoy/DropItLikeItsHot#289` design): a buffer object's copy in card
//! memory the CPU maps (`Shadow::uploaded_copy`), and the whole object
//! written there in place at first use and at a write lock's close, where
//! that is as safe as the queued upload it replaces. First use adapted from
//! ka1qux/clancy-larp b7352bf0, retaining the cut and copy guards here.
//!
//! The rule is the fed heap's (`crate::heapfeed::direct_may_write`), with
//! the object as its one stripe: the newest submission whose take of the
//! queued uploads (`owned_sends`) took an upload of the copy, or pending
//! while one waits for a take; and the first submission that can see the
//! newest write in place, numbered by the host submissions' cut
//! (`crate::heapfeed::direct_cut`). A close's upload is queued as before
//! while a queued upload of the copy has not run, while a submission in
//! flight is the first to see the copy's newest write in place, or while a
//! cut submission has not been handed to the card yet (`post_cut`). The
//! decision is made under `OWNED_SENDS` (so in order with the uploads queued
//! around it); each write enters the shared epoch under it too, and the
//! bytes are written under the copy's own lock with `OWNED_SENDS` let go,
//! before returning from the first lookup or close. `heapfeed::cut` waits
//! for the epoch, bumping it under the same lock, so it cannot miss an
//! in-flight write.
//!
//! A full-object close may replace the same object's untaken snapshot.
//! Both are ahead of exactly the same lists. If all earlier cuts and the
//! previous copy have retired, remove that snapshot and reserve the newer
//! write in place. Otherwise overwrite only its private staging slice.
//! The take waits for those stores outside the global send lock.
//!
//! PCIe safety: the copy's mapping is write-combined card memory. It is only
//! ever written (title memory is read beside it, never the card back, not
//! even by diagnostics: [`check`] excludes direct objects from every
//! read-back path). The write-combining drain after the bytes land is an
//! `SFENCE` on x86-64 (cheaper than a full `SeqCst` fence); other
//! architectures keep the `SeqCst` fence.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use super::{OWNED_SENDS, Sends, Shadow};

/// A copy's mark while an upload of it waits for a take.
const PENDING: u64 = u64::MAX;

/// What a buffer object's copy in card memory the CPU maps has.
pub(super) struct Direct {
    /// Where the CPU maps the copy's buffer (`len` bytes at least).
    map: usize,
    /// The newest submission whose take took an upload of the copy
    /// ([`PENDING`] while one waits), and the first one that can see its
    /// newest write in place.
    marks: [AtomicU64; 2],
    /// Held while bytes are written in place (and by the check), so two
    /// closes write in turn. When both are held, take `OWNED_SENDS` first.
    lock: Mutex<Staged>,
    #[cfg(feature = "diagnostics")]
    watched: std::sync::atomic::AtomicBool,
}

/// Valid only while COPY is PENDING, with both locks held. The queued
/// OwnedSend owns the mapping and the arena cannot rewind before take.
#[derive(Default)]
struct Staged {
    data: usize,
    prior: u64,
}

impl Direct {
    /// Pending cannot change while the caller holds OWNED_SENDS.
    #[inline]
    fn pending(&self) -> bool {
        self.marks[0].load(Relaxed) == PENDING
    }

    pub(super) fn new(map: *mut u8) -> Direct {
        Direct {
            map: map as usize,
            marks: [AtomicU64::new(0), AtomicU64::new(0)],
            lock: Mutex::new(Staged::default()),
            #[cfg(feature = "diagnostics")]
            watched: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Contended writers and the drain wait only with OWNED_SENDS released.
    fn lock(&self) -> MutexGuard<'_, Staged> {
        self.lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    // Never wait for title reads while holding up unrelated sends or a cut.
    // A busy writer has not granted us a reservation or an epoch yet.
    fn try_write(&self) -> Option<MutexGuard<'_, Staged>> {
        match self.lock.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// Under OWNED_SENDS and the writer lock. Execution and completion
    /// can advance independently, but all mark changes require OWNED_SENDS.
    /// Give a transient collision one fresh snapshot before staging. A
    /// pending copy cannot be taken while we hold the lock.
    fn reserve_now(&self, mut snapshot: impl FnMut() -> (u64, u64, bool)) -> bool {
        let copy = self.marks[0].load(Relaxed);
        if copy == PENDING {
            return false;
        }
        let direct = self.marks[1].load(Relaxed);
        for _ in 0..2 {
            let (finished, cut, post_cut) = snapshot();
            if !post_cut && crate::heapfeed::direct_may_write(copy, direct, finished, cut) {
                if direct <= cut {
                    self.marks[1].store(cut + 1, Relaxed);
                }
                return true;
            }
        }
        false
    }

    // Only a whole-object replacement can cancel an untaken send. Even
    // with all previous cuts retired, an earlier drain of this submission
    // may already have taken a copy. Its mark must also have landed.
    fn replace_now(&self, staged: &Staged, (finished, cut, post_cut): (u64, u64, bool)) -> bool {
        if !self.pending() || post_cut || cut > finished
            || !crate::heapfeed::direct_may_write(staged.prior, self.marks[1].load(Relaxed), finished, cut)
        {
            return false;
        }
        self.marks[0].store(staged.prior, Relaxed);
        self.marks[1].store(cut + 1, Relaxed);
        true
    }
}

/// `LARP_OBJECT_DIRECT`: since the last line, closes written in place
/// (count, bytes), and queued instead because the marks did not allow it
/// (count, bytes), then earlier snapshots superseded before the take.
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

// Exclusive reasons at the last failed reservation, in priority order.
const PENDING_SEND: usize = 0;
const POST_CUT: usize = 1;
const COPY_BUSY: usize = 2;
const DIRECT_BUSY: usize = 3;
const RECOVERED: usize = 4;
static BYTES: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// Give large closes one short opportunity to observe progress outside
/// both locks. No fence query, scheduler yield or wait for the GPU. A
/// locked retry must still validate the marks, including a concurrent take.
fn retry_large(len: u64, reason: usize, retried: bool) -> bool {
    len >= 256 * 1024 && reason != PENDING_SEND && !retried
}

fn snapshot() -> (u64, u64, bool) {
    let cut = crate::heapfeed::direct_cut();
    let post_cut = crate::heapfeed::post_cut();
    (crate::host::finished(), cut, post_cut)
}

/// Submission `number` took the queued uploads, `shadow`'s among them
/// (under `OWNED_SENDS`; a take empties the list).
pub(super) fn taken(shadow: &Shadow, number: u64) {
    if let Some(d) = &shadow.object_direct {
        d.marks[0].store(number, Relaxed);
    }
}

/// Under OWNED_SENDS the take has already marked this object taken.
/// The writer can finish independently, with no need for OWNED_SENDS.
pub(super) fn wait_staged(shadow: &Shadow) {
    if let Some(d) = &shadow.object_direct {
        drop(d.lock());
    }
}

/// A write reserved before the table publishes a new copy, or at close.
/// A cut cannot pass the reservation until the mapped stores have drained.
pub(super) struct Write<'a> {
    shadow: &'a Arc<Shadow>,
    object: &'a crate::bufobj::Object,
    direct: &'a Direct,
    why: crate::bufobj::Sent,
    _writing: MutexGuard<'a, Staged>,
    epoch: u64,
}

/// First use reserves before publication. Drop the guard on refusal:
/// lookup must revalidate the table entry before it can stage the bytes.
pub(super) fn first(shadow: &Arc<Shadow>) -> Option<Write<'_>> {
    reserve(shadow, shadow.object_direct.as_deref()?, crate::bufobj::Sent::First).ok()
}

/// With private allocation outside both locks, retry every guard after
/// allocation. A take, a close or GPU progress may have intervened.
pub(super) fn close(shadow: &Arc<Shadow>, direct: &Direct) {
    let mut made = None;
    let mut retried = false;
    loop {
        let (mut sends, writing, reason) = match reserve(shadow, direct, crate::bufobj::Sent::Close) {
            Ok(write) => {
                if retried {
                    BYTES[RECOVERED].fetch_add(shadow.len, Relaxed);
                }
                return write.finish();
            }
            Err(held) => held,
        };
        if retry_large(shadow.len, reason, retried) {
            drop(writing);
            drop(sends);
            retried = true;
            for _ in 0..16 {
                std::hint::spin_loop();
            }
            continue;
        }
        let piece = if reason == PENDING_SEND {
            None
        } else {
            match sends.staging.cut_from(shadow.len, &mut made) {
                Ok(piece) => Some(piece),
                Err(want) => {
                    drop(writing);
                    drop(sends);
                    drop(made.take());
                    let Some(buffer) = want.make_for_close() else { return super::no_upload(shadow) };
                    made = Some(buffer);
                    continue;
                }
            }
        };
        COUNTS[2].fetch_add(1, Relaxed);
        COUNTS[3].fetch_add(shadow.len, Relaxed);
        BYTES[reason].fetch_add(shadow.len, Relaxed);
        return stage(shadow, direct, sends, writing, piece, crate::bufobj::Sent::Close);
    }
}

/// The send lock was acquired before publishing this new copy. No other
/// writer can have acquired the private lock yet.
pub(super) fn stage_first(
    shadow: &Arc<Shadow>, direct: &Direct, sends: MutexGuard<'static, Sends>, piece: crate::staging::Piece,
) {
    let writing = direct.try_write().expect("unpublished mapped copy");
    stage(shadow, direct, sends, writing, Some(piece), crate::bufobj::Sent::First);
}

fn coalesced(len: u64) {
    COUNTS[4].fetch_add(1, Relaxed);
    COUNTS[5].fetch_add(len, Relaxed);
}

fn stage(
    shadow: &Arc<Shadow>, direct: &Direct, mut sends: MutexGuard<'static, Sends>,
    mut writing: MutexGuard<'_, Staged>, piece: Option<crate::staging::Piece>, why: crate::bufobj::Sent,
) {
    let len = shadow.len;
    if let Some(crate::staging::Piece { buffer: upload, offset, data, arena }) = piece {
        debug_assert!(!direct.pending());
        sends.sends.push(super::OwnedSend { copy: shadow.clone(), upload, offset, len, arena });
        *writing = Staged { data: data as usize, prior: direct.marks[0].swap(PENDING, Relaxed) };
        super::OWNED_WAITING.store(true, std::sync::atomic::Ordering::Release);
    } else {
        debug_assert!(direct.pending());
        coalesced(len);
    }
    drop(sends);
    // SAFETY: the pending full-size slice is unique to this object. Its
    // writer lock excludes replacement and the take waits on that lock
    // before submitting or releasing the piece.
    let into = unsafe { std::slice::from_raw_parts_mut(writing.data as *mut u8, len as usize) };
    super::write_object(shadow.uploaded.as_deref().unwrap(), why, into);
    // Drain WC stores before a different CPU can reuse or submit this slice.
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SFENCE only orders this processor's stores.
    unsafe { std::arch::x86_64::_mm_sfence() };
    #[cfg(not(target_arch = "x86_64"))]
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
}

fn reserve<'a>(
    shadow: &'a Arc<Shadow>, direct: &'a Direct, why: crate::bufobj::Sent,
) -> Result<Write<'a>, (MutexGuard<'static, Sends>, MutexGuard<'a, Staged>, usize)> {
    let object = shadow.uploaded.as_deref().expect("direct buffer object");
    loop {
        let mut sends = OWNED_SENDS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(writing) = direct.try_write() else {
            drop(sends);
            // Never wait for a writer while blocking a cut. Revalidate
            // both marks after reacquiring the locks in their usual order.
            drop(direct.lock());
            continue;
        };
        let mut cancelled = None;
        let mut last = (0, 0, false);
        if direct.pending() {
            if !direct.replace_now(&writing, snapshot()) {
                return Err((sends, writing, PENDING_SEND));
            }
            // Exactly one pending send per mapped object. Preserve the
            // order of every other send and drop the buffer unlocked.
            let index = sends.sends.iter().rposition(|s| Arc::ptr_eq(&s.copy, shadow)).expect("pending upload");
            let send = sends.sends.remove(index);
            sends.staging.taken(send.arena, 0);
            super::OWNED_WAITING.store(!sends.sends.is_empty(), std::sync::atomic::Ordering::Release);
            coalesced(shadow.len);
            cancelled = Some(send);
        } else if !direct.reserve_now(|| {
            last = snapshot();
            last
        }) {
            let reason = if last.2 {
                POST_CUT
            } else if direct.marks[0].load(Relaxed) > last.0 {
                COPY_BUSY
            } else {
                DIRECT_BUSY
            };
            return Err((sends, writing, reason));
        }
        let epoch = crate::heapfeed::direct_write_enter(1);
        drop(sends);
        drop(cancelled);
        return Ok(Write { shadow, object, direct, why, _writing: writing, epoch });
    }
}

impl Write<'_> {
    /// No table or send lock is held over the title read.
    pub(super) fn finish(self) {
        #[cfg(feature = "diagnostics")]
        if !self.direct.watched.load(Relaxed) {
            check::written(self.shadow);
            self.direct.watched.store(true, Relaxed);
        }
        // SAFETY: the copy is mapped whole and held alive by shadow.
        // The per-copy lock excludes any overlapping writes.
        let into = unsafe { std::slice::from_raw_parts_mut(self.direct.map as *mut u8, self.shadow.len as usize) };
        super::write_object(self.object, self.why, into);
        if matches!(self.why, crate::bufobj::Sent::Close) {
            COUNTS[0].fetch_add(1, Relaxed);
            COUNTS[1].fetch_add(self.shadow.len, Relaxed);
        }
    }
}

impl Drop for Write<'_> {
    fn drop(&mut self) {
        // Drain write-combined stores before letting the next writer in.
        crate::heapfeed::direct_write_done(self.epoch, 1);
    }
}

/// Diagnostics, `LARP_OBJECT_DIRECT`: buffer objects' copies written in
/// place. Never reads the card back: the copies sit in write-combined card
/// memory, and a CPU read of them would crawl over PCIe, so direct objects
/// are excluded from every read-back and only their guard conditions are
/// re-checked here. Up to [`check::EACH`] copies a submission, in turn.
#[cfg(feature = "diagnostics")]
pub(crate) mod check {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::sync::{Arc, Mutex, Weak};

    use super::Shadow;

    /// Copies written in place checked a submission at most.
    pub(crate) const EACH: usize = 16;

    /// Registered once per mapping under its writer lock.
    static COPIES: Mutex<Vec<Weak<Shadow>>> = Mutex::new(Vec::new());
    static NEXT: AtomicU64 = AtomicU64::new(0);
    /// Since the last line: re-checked, passed over (a lock open, left, or an
    /// upload pending); direct copies are never read back over PCIe.
    static COUNTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

    /// `shadow` was written in place: watched from now on.
    pub(super) fn written(shadow: &Arc<Shadow>) {
        let mut copies = COPIES.lock().unwrap_or_else(|e| e.into_inner());
        if copies.len() == copies.capacity() {
            copies.retain(|w| w.strong_count() > 0);
        }
        copies.push(Arc::downgrade(shadow));
    }

    /// At a submission: the next copies' guard conditions re-checked. The
    /// card's bytes are deliberately NOT read: write-combined card memory
    /// must never be read back over PCIe ([`super`]).
    pub(crate) fn sweep() {
        let picked: smallvec::SmallVec<[Arc<Shadow>; EACH]> = {
            // A registration may be pruning the list. Retry next sweep.
            let copies = match COPIES.try_lock() {
                Ok(copies) => copies,
                Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => return,
            };
            if copies.is_empty() {
                return;
            }
            let from = NEXT.fetch_add(EACH as u64, Relaxed) as usize;
            (0..EACH.min(copies.len())).filter_map(|k| copies[(from + k) % copies.len()].upgrade()).collect()
        };
        let finished = crate::host::finished();
        for copy in picked {
            let (Some(object), Some(d)) = (&copy.uploaded, &copy.object_direct) else { continue };
            let Some(_writing) = d.try_write() else {
                COUNTS[1].fetch_add(1, Relaxed);
                continue;
            };
            let pending = d.marks[0].load(Relaxed) > finished;
            // Under its lock, so a close writing in place meanwhile is
            // ordered against this look: the guards it decided by still hold.
            if object.lock_open() || !object.in_class() || pending {
                COUNTS[1].fetch_add(1, Relaxed);
                continue;
            }
            COUNTS[0].fetch_add(1, Relaxed);
        }
    }

    /// The line, since the last one.
    pub(super) fn line() {
        let [checked, passed] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed));
        if checked + passed > 0 {
            tracing::debug!(
                "buffer objects' copies written in place (LARP_OBJECT_DIRECT): {checked} re-checked, \
                 {passed} passed over (busy, a lock open, left the class or an upload pending); never read back over PCIe"
            );
        }
    }
}

/// `LARP_OBJECT_DIRECT`'s line with the frame line, when in use.
pub(crate) fn line(frames: f64) {
    if !crate::bufobj::direct_wanted() {
        return;
    }
    #[cfg(feature = "diagnostics")]
    check::line();
    let c: [u64; 6] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed));
    let all = c[0] + c[2];
    let mb = BYTES.each_ref().map(|b| b.swap(0, Relaxed) as f64 / 1e6 / frames);
    tracing::info!(
        "buffer objects written in place at their closes (LARP_OBJECT_DIRECT) per frame: {:.1} ({:.2} MB); queued \
         instead, an upload pending or a submission in flight saw it {:.1} ({:.2} MB); {:.1} % in place; \
         superseded before submission {:.1} ({:.2} MB); queued MB by guard: pending {:.2}, post-cut {:.2}, \
         copy {:.2}, direct {:.2}; direct after large retry {:.2} MB",
        c[0] as f64 / frames,
        c[1] as f64 / 1e6 / frames,
        c[2] as f64 / frames,
        c[3] as f64 / 1e6 / frames,
        if all == 0 { 0.0 } else { 100.0 * c[0] as f64 / all as f64 },
        c[4] as f64 / frames,
        c[5] as f64 / 1e6 / frames,
        mb[PENDING_SEND], mb[POST_CUT], mb[COPY_BUSY], mb[DIRECT_BUSY], mb[RECOVERED],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_retry_is_bounded_and_never_delays_pending_coalescing() {
        assert!(!retry_large(256 * 1024 - 1, POST_CUT, false));
        assert!(!retry_large(1 << 20, PENDING_SEND, false));
        for reason in [POST_CUT, COPY_BUSY, DIRECT_BUSY] {
            assert!(retry_large(256 * 1024, reason, false));
            assert!(!retry_large(1 << 20, reason, true));
        }
    }

    #[test]
    fn replacement_needs_the_untaken_snapshot_and_all_prior_work_retired() {
        let mut byte = 0u8;
        let direct = Direct::new(&raw mut byte);
        let mut staged = direct.lock();
        staged.prior = 9;
        direct.marks[0].store(PENDING, Relaxed);
        direct.marks[1].store(8, Relaxed);
        for state in [(9, 9, true), (9, 10, false), (8, 8, false), (7, 8, false)] {
            assert!(!direct.replace_now(&staged, state));
            assert!(direct.pending());
            assert_eq!(direct.marks[1].load(Relaxed), 8);
        }
        assert!(direct.replace_now(&staged, (9, 9, false)));
        assert_eq!(direct.marks[0].load(Relaxed), 9);
        assert_eq!(direct.marks[1].load(Relaxed), 10);
        assert!(!direct.replace_now(&staged, (10, 10, false)));
        assert!(!direct.reserve_now(|| (9, 10, false)));
    }

    #[test]
    fn take_while_staging_blocks_replacement_even_after_writer_unlocks() {
        let mut byte = 0u8;
        let direct = Direct::new(&raw mut byte);
        let mut staged = direct.lock();
        staged.prior = 4;
        direct.marks[0].store(PENDING, Relaxed);
        std::thread::scope(|scope| {
            let drain = scope.spawn(|| {
                direct.marks[0].store(6, Relaxed);
                assert!(direct.try_write().is_none());
            });
            drain.join().unwrap();
        });
        drop(staged);
        let writer = direct.lock();
        assert!(!direct.replace_now(&writer, (5, 5, false)));
        assert!(!direct.reserve_now(|| (5, 5, false)));
        assert!(direct.reserve_now(|| (6, 6, false)));
    }

    /// On by default, off by name (`crate::bufobj::direct_wanted`, which
    /// gates every object's mapped copy and this module's line).
    #[test]
    fn object_direct_is_on_by_default_and_keeps_its_opt_out() {
        let asked = std::env::var("LARP_OBJECT_DIRECT").ok();
        let off = asked
            .as_deref()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        assert_eq!(crate::bufobj::direct_wanted(), !off);
        if asked.is_none() {
            assert!(crate::bufobj::direct_wanted(), "unset: on");
        }
    }

    #[test]
    fn pending_hint_never_grants_a_write_after_a_take() {
        let mut byte = 0u8;
        let direct = Direct::new(&raw mut byte);
        assert!(!direct.pending());
        direct.marks[0].store(PENDING, Relaxed);
        assert!(direct.pending());
        direct.marks[0].store(17, Relaxed);
        assert!(!direct.pending());
        let _writer = direct.try_write().unwrap();
        assert!(!direct.reserve_now(|| (16, 17, false)));
        assert!(!direct.reserve_now(|| (17, 17, true)));
        assert!(direct.reserve_now(|| (17, 17, false)));
    }

    #[test]
    fn mapped_first_write_serializes_closes_and_marks_the_next_cut() {
        let mut byte = 0u8;
        let direct = Direct::new(&raw mut byte);
        let first = direct.try_write().unwrap();
        assert!(direct.reserve_now(|| (8, 10, false)));
        assert_eq!(direct.marks[1].load(Relaxed), 11);
        assert!(direct.try_write().is_none());
        drop(first);
        // A later close before the cut can replace the same bytes. Once
        // the cut has seen them, the GPU must finish before the next one.
        let _writer = direct.try_write().unwrap();
        assert!(direct.reserve_now(|| (8, 10, false)));
        assert!(!direct.reserve_now(|| (10, 11, false)));
        assert!(direct.reserve_now(|| (11, 11, false)));
        assert_eq!(direct.marks[1].load(Relaxed), 12);
    }

    #[test]
    fn contended_writer_cannot_reuse_a_pre_cut_decision() {
        let mut byte = 0u8;
        let direct = Direct::new(&raw mut byte);
        let first = direct.try_write().unwrap();
        assert!(direct.reserve_now(|| (5, 5, false)));
        let busy = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert!(direct.try_write().is_none());
                busy.wait();
                drop(direct.lock());
                let _writer = direct.try_write().unwrap();
                assert!(!direct.reserve_now(|| (5, 6, false)));
                assert_eq!(direct.marks[1].load(Relaxed), 6);
            });
            busy.wait();
            drop(first);
        });
    }

    #[test]
    fn a_queued_copy_cannot_be_overtaken_when_the_writer_lock_opens() {
        let mut byte = 0u8;
        let direct = Direct::new(&raw mut byte);
        let gate = std::sync::Barrier::new(2);
        let first = direct.lock();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert!(direct.try_write().is_none());
                gate.wait();
                let _guard = direct.lock();
                assert!(!direct.reserve_now(|| unreachable!("a queued copy blocks the write")));
                assert_eq!(direct.marks[1].load(Relaxed), 0);
            });
            gate.wait();
            direct.marks[0].store(PENDING, Relaxed);
            drop(first);
        });
        direct.marks[0].store(9, Relaxed);
        let _guard = direct.lock();
        assert!(!direct.reserve_now(|| (8, 9, false)));
        assert!(direct.reserve_now(|| (9, 9, false)));
    }

    #[test]
    fn transient_collision_rechecks_every_guard_before_writing() {
        let mut byte = 0u8;
        let direct = Direct::new(&raw mut byte);
        let _writer = direct.try_write().unwrap();
        direct.marks[0].store(PENDING, Relaxed);
        assert!(!direct.reserve_now(|| unreachable!("pending under the send lock")));
        direct.marks[0].store(7, Relaxed);
        let mut progress = [(6, 7, false), (7, 7, false)].into_iter();
        assert!(direct.reserve_now(|| progress.next().unwrap()));
        assert_eq!(direct.marks[1].load(Relaxed), 8);
        for second in [(7, 8, false), (8, 9, true)] {
            let mut progress = [(7, 8, true), second].into_iter();
            assert!(!direct.reserve_now(|| progress.next().unwrap()));
            assert_eq!(direct.marks[1].load(Relaxed), 8);
        }
        let mut progress = [(8, 9, true), (8, 9, false)].into_iter();
        assert!(direct.reserve_now(|| progress.next().unwrap()));
        assert_eq!(direct.marks[1].load(Relaxed), 10);
    }

    #[test]
    fn mapped_first_write_falls_back_across_a_cut_or_queued_copy() {
        let mut byte = 0u8;
        let direct = Direct::new(&raw mut byte);
        let _writer = direct.try_write().unwrap();
        assert!(!direct.reserve_now(|| (4, 5, true)));
        direct.marks[0].store(PENDING, Relaxed);
        assert!(!direct.reserve_now(|| (5, 5, false)));
        direct.marks[0].store(6, Relaxed);
        assert!(!direct.reserve_now(|| (5, 6, false)));
        assert_eq!(direct.marks[1].load(Relaxed), 0);
        assert!(direct.reserve_now(|| (6, 6, false)));
    }
}
