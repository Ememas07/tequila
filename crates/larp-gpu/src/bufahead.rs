// Adapted from larp-more-better v0.6.3 (GPL-3.0-or-later).
//! `LARP_BUFFER_AHEAD=0|report|1` (default `1` ON; `0`/`off` disables).
//!
//! A buffer's host copy is normally created lazily on its first draw-time
//! fetch (`crate::shadow::find` / `found`), which can stall recording threads.
//! Small taken-buffer write closes call [`written`]. Descriptor writers can
//! also pass a view's address and length to that hook. The low-priority
//! `larp-bufahead` worker rechecks registrations in `crate::shadow::precreate`
//! before allocating. Work is bounded per frame (`LARP_BUFFER_AHEAD_FRAME_MB`,
//! `LARP_BUFFER_AHEAD_FRAME_N`) and by idle budget (`LARP_BUFFER_AHEAD_IDLE_MB`).

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use crate::shadow::Shadow;

/// 0 off (`0`/`off`), 1 report, 2 on (`1`, default ON).
fn mode() -> u8 {
    static M: OnceLock<u8> = OnceLock::new();
    *M.get_or_init(|| {
        let v = std::env::var("LARP_BUFFER_AHEAD").unwrap_or_default();
        let m = match v.trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "false" | "no" => 0,
            "report" => 1,
            "" | "1" | "on" | "true" | "yes" => 2,
            other => {
                tracing::warn!(value = other, "LARP_BUFFER_AHEAD: 0, report, or 1; anything else is off");
                0
            }
        };
        if m != 0 {
            tracing::info!(
                "LARP_BUFFER_AHEAD={}: buffer writes tracked for background host copy creation (frame cap {} MB / {}, idle cap {} MB)",
                if m == 2 { "1" } else { "report" },
                frame_mb(),
                frame_n(),
                idle_mb()
            );
        }
        m
    })
}

#[inline]
pub(crate) fn on() -> bool {
    mode() != 0
}

fn env_u64(var: &str, default: u64) -> u64 {
    std::env::var(var)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}
fn lead_ms() -> u64 {
    static V: OnceLock<u64> = OnceLock::new();
    *V.get_or_init(|| env_u64("LARP_BUFFER_AHEAD_LEAD_MS", 5))
}
fn frame_mb() -> u64 {
    static V: OnceLock<u64> = OnceLock::new();
    *V.get_or_init(|| env_u64("LARP_BUFFER_AHEAD_FRAME_MB", 32))
}
fn frame_n() -> u64 {
    static V: OnceLock<u64> = OnceLock::new();
    *V.get_or_init(|| env_u64("LARP_BUFFER_AHEAD_FRAME_N", 32))
}
fn idle_mb() -> u64 {
    static V: OnceLock<u64> = OnceLock::new();
    *V.get_or_init(|| env_u64("LARP_BUFFER_AHEAD_IDLE_MB", 128))
}

const REHAND_MS: u64 = 2_000;
const MOST_NOTED: usize = 32_768;
const MOST_QUEUED: usize = 4_096;
const AGE_FRAMES: u64 = 300;

#[derive(Clone, Copy)]
enum C {
    Handed,
    HandedMb,
    QueueDrops,
    NotedCleared,
    Made,
    MadeBytes,
    MadeNs,
    FoundMade,
    FoundNs,
    NoCopy,
    SkipFrame,
    SkipIdle,
    Used,
    NeverAged,
    NeverLetGo,
    SlowFetch,
    SlowFetchNs,
    Covered,
    SlowNotFinished,
    SlowSkipped,
    SlowOtherRange,
    SlowOtherCopy,
    SlowNotHanded,
    OtherCopyAlive,
}
const N: usize = C::OtherCopyAlive as usize + 1;
static CN: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
static LEAD: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
static MADE_LONGEST: AtomicU64 = AtomicU64::new(0);

#[inline]
fn add(c: C, n: u64) {
    CN[c as usize].fetch_add(n, Relaxed);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Queued,
    Making,
    Made(usize),
    Found(usize),
    NoCopy,
    Skipped,
}

struct Note {
    end: u64,
    first: Instant,
    state: State,
}

static NOTED: Mutex<BTreeMap<u64, Note>> = Mutex::new(BTreeMap::new());

struct Ahead {
    copy: Weak<Shadow>,
    bytes: u64,
    frame: u64,
}
static AHEAD: Mutex<Option<HashMap<usize, Ahead>>> = Mutex::new(None);
static IDLE_BYTES: AtomicU64 = AtomicU64::new(0);

static QUEUE: Mutex<VecDeque<(u64, u64)>> = Mutex::new(VecDeque::new());
static WAKE: Condvar = Condvar::new();

thread_local! {
    static DRAWING: Cell<bool> = const { Cell::new(false) };
    static CREATED: Cell<bool> = const { Cell::new(false) };
}

#[inline]
pub(crate) fn creating() {
    CREATED.set(true);
}

pub(crate) struct Drawing(bool);

#[inline]
pub(crate) fn drawing() -> Option<Drawing> {
    if !on() {
        return None;
    }
    Some(Drawing(DRAWING.replace(true)))
}

impl Drop for Drawing {
    fn drop(&mut self) {
        DRAWING.set(self.0);
    }
}

#[inline(never)]
pub(crate) fn written(address: u64, len: u64) {
    if !on() || address == 0 || len == 0 || address.checked_add(len).is_none() {
        return;
    }
    let now = Instant::now();
    {
        let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = noted.get(&address)
            && n.end == address.saturating_add(len)
            && now.saturating_duration_since(n.first).as_millis() < u128::from(REHAND_MS)
        {
            return;
        }
        if noted.len() >= MOST_NOTED {
            noted.clear();
            add(C::NotedCleared, 1);
        }
        noted.insert(
            address,
            Note {
                end: address.saturating_add(len),
                first: now,
                state: State::Queued,
            },
        );
    }
    add(C::Handed, 1);
    add(C::HandedMb, len);
    if mode() != 2 {
        return;
    }
    start_worker();
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if q.len() >= MOST_QUEUED {
        add(C::QueueDrops, 1);
        return;
    }
    q.push_back((address, len));
    drop(q);
    WAKE.notify_one();
}

fn set_state(address: u64, state: State) {
    if let Some(n) = NOTED.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&address) {
        n.state = state;
    }
}

fn start_worker() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let spawned = std::thread::Builder::new().name("larp-bufahead".into()).spawn(worker);
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "LARP_BUFFER_AHEAD: worker failed to start");
        }
    });
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
    fn GetCurrentThread() -> *mut std::ffi::c_void;
}

fn remaining(limit_mb: u64, used: u64) -> u64 {
    limit_mb.saturating_mul(1 << 20).saturating_sub(used)
}

fn worker() {
    // THREAD_PRIORITY_BELOW_NORMAL: stay below recording threads.
    // SAFETY: current thread pseudo handle.
    unsafe { SetThreadPriority(GetCurrentThread(), -1) };
    let mut frame = u64::MAX;
    let (mut frame_bytes, mut frame_count) = (0u64, 0u64);
    loop {
        let (address, len) = {
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(item) = q.pop_front() {
                    break item;
                }
                q = WAKE
                    .wait_timeout(q, Duration::from_millis(500))
                    .map(|r| r.0)
                    .unwrap_or_else(|e| e.into_inner().0);
            }
        };
        let now_frame = crate::frame::current();
        if now_frame != frame {
            (frame, frame_bytes, frame_count) = (now_frame, 0, 0);
            age(now_frame);
        }
        let frame_room = remaining(frame_mb(), frame_bytes);
        let idle_room = remaining(idle_mb(), IDLE_BYTES.load(Relaxed));
        if len > frame_room || frame_count >= frame_n() {
            add(C::SkipFrame, 1);
            set_state(address, State::Skipped);
            continue;
        }
        if len > idle_room {
            add(C::SkipIdle, 1);
            set_state(address, State::Skipped);
            continue;
        }
        set_state(address, State::Making);
        let began = Instant::now();
        CREATED.set(false);
        frame_count += 1;
        let copy = crate::shadow::precreate(address, len, frame_room.min(idle_room));
        let made = CREATED.get();
        let ns = began.elapsed().as_nanos() as u64;
        let Some(copy) = copy else {
            add(C::NoCopy, 1);
            set_state(address, State::NoCopy);
            continue;
        };
        let id = Arc::as_ptr(&copy) as usize;
        if made {
            let len = copy.span().1.next_multiple_of(1 << 16);
            add(C::Made, 1);
            add(C::MadeBytes, len);
            add(C::MadeNs, ns);
            MADE_LONGEST.fetch_max(ns, Relaxed);
            frame_bytes = frame_bytes.saturating_add(len);
            let mut ahead = AHEAD.lock().unwrap_or_else(|e| e.into_inner());
            let old = ahead.get_or_insert_with(HashMap::new).insert(
                id,
                Ahead {
                    copy: Arc::downgrade(&copy),
                    bytes: len,
                    frame: now_frame,
                },
            );
            if let Some(old) = old {
                IDLE_BYTES.fetch_sub(old.bytes, Relaxed);
            }
            IDLE_BYTES.fetch_add(len, Relaxed);
            copy.mark_prefetched();
            drop(ahead);
            set_state(address, State::Made(id));
        } else {
            add(C::FoundMade, 1);
            add(C::FoundNs, ns);
            set_state(address, State::Found(id));
        }
    }
}

fn age(frame: u64) {
    let mut g = AHEAD.lock().unwrap_or_else(|e| e.into_inner());
    let Some(map) = g.as_mut() else { return };
    map.retain(|_, a| {
        let gone = a.copy.strong_count() == 0;
        let old = frame.saturating_sub(a.frame) > AGE_FRAMES;
        if gone || old {
            add(if gone { C::NeverLetGo } else { C::NeverAged }, 1);
            IDLE_BYTES.fetch_sub(a.bytes.min(IDLE_BYTES.load(Relaxed)), Relaxed);
            return false;
        }
        true
    });
}

/// A draw or regular lookup consumed a prefetched copy.
#[inline]
pub(crate) fn used(copy: usize) {
    if copy != 0 && IDLE_BYTES.load(Relaxed) != 0 {
        let mut g = AHEAD.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(a) = g.as_mut().and_then(|m| m.remove(&copy)) {
            add(C::Used, 1);
            IDLE_BYTES.fetch_sub(a.bytes, Relaxed);
        }
    }
}

#[inline]
pub(crate) fn fetch_begin() -> Option<Instant> {
    (on() && DRAWING.get()).then(Instant::now)
}

pub(crate) fn fetch_end(began: Option<Instant>, address: u64, len: u64, copy: usize) {
    let Some(began) = began else { return };
    let ns = began.elapsed().as_nanos() as u64;
    used(copy);
    if ns < 1_000_000 {
        return;
    }
    add(C::SlowFetch, 1);
    add(C::SlowFetchNs, ns);
    let noted = NOTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .range(..=address)
        .next_back()
        .filter(|(_, n)| n.end > address)
        .map(|(&start, n)| (start, n.end, n.first, n.state));
    let Some((start, end, first, state)) = noted else {
        LEAD[0].fetch_add(1, Relaxed);
        add(C::SlowNotHanded, 1);
        return;
    };
    let lead = began.saturating_duration_since(first).as_secs_f64() * 1e3;
    let bucket = match lead {
        l if l < 1.0 => 1,
        l if l < 5.0 => 2,
        l if l < 20.0 => 3,
        l if l < 100.0 => 4,
        _ => 5,
    };
    LEAD[bucket].fetch_add(1, Relaxed);
    if lead >= lead_ms() as f64 {
        add(C::Covered, 1);
    }
    if mode() != 2 {
        return;
    }
    if (start, end) != (address, address.saturating_add(len)) {
        add(C::SlowOtherRange, 1);
        return;
    }
    match state {
        State::Queued | State::Making => add(C::SlowNotFinished, 1),
        State::Skipped => add(C::SlowSkipped, 1),
        State::Made(id) | State::Found(id) if id != copy => {
            add(C::SlowOtherCopy, 1);
            let alive = AHEAD
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .and_then(|m| m.get(&id))
                .is_some_and(|a| a.copy.strong_count() > 0);
            if alive {
                add(C::OtherCopyAlive, 1);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn misses_never_create_loose_windows() {
        let data = [0u8; 128];
        let address = data.as_ptr() as u64;
        assert!(crate::shadow::precreate(address, 128, 4 << 20).is_none());
        assert!(crate::shadow::precreate(u64::MAX, 128, 4 << 20).is_none());
    }

    #[test]
    fn limits_saturate_and_charge_full_allocations() {
        assert_eq!(remaining(1, 1 << 20), 0);
        assert_eq!(remaining(1, 2 << 20), 0);
        assert_eq!(remaining(1, (1 << 20) - 15), 15);
        assert_eq!(remaining(u64::MAX, 1), u64::MAX - 1);
    }

    #[test]
    fn nested_draws_restore_the_previous_scope() {
        let outer = drawing();
        assert_eq!(fetch_begin().is_some(), on());
        drop(drawing());
        assert_eq!(fetch_begin().is_some(), on());
        drop(outer);
        assert!(fetch_begin().is_none());
    }
}
