// Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
//! Opt-in GPU timestamps. A sample is mapped only after all lists through its
//! recording time have completed. Ticks are kept in the recording queue's units.
//! About every [`EVERY`] frames the log has the averages in milliseconds. They
//! begin anew when pt_lite.ini is read again, so one run compares settings.
use super::reservoir::{allocate_buffer, buffer_desc};
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicU64, Ordering::Relaxed},
};
use windows::Win32::Graphics::Direct3D12::*;
static TOTAL: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static COUNT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Frames that one line of the log stands for.
const EVERY: u64 = 300;
static STRETCH: Mutex<Stretch> = Mutex::new(Stretch::new());

/// The samples of some frames in a row that were all recorded with the same settings.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretch {
    /// Which load of the settings that was ([`super::config::loads`]).
    loads: u64,
    /// The frame it began in, once there is a sample.
    began: Option<u64>,
    ticks: [u64; 3],
    count: [u64; 3],
}

impl Stretch {
    const fn new() -> Self {
        Self {
            loads: 0,
            began: None,
            ticks: [0; 3],
            count: [0; 3],
        }
    }

    /// Takes a sample in, and gives what is complete with it: the samples before, and over how many frames.
    fn add(&mut self, site: usize, ticks: u64, loads: u64, now: u64) -> Option<(Self, u64)> {
        // (A frame of the settings before that the card finished late.)
        if loads < self.loads {
            return None;
        }
        let frames = self.began.map(|began| now.saturating_sub(began));
        let whole = frames.filter(|&n| loads != self.loads || n >= EVERY).map(|n| (*self, n));
        if whole.is_some() || loads != self.loads {
            *self = Self { loads, ..Self::new() };
        }
        self.began.get_or_insert(now);
        self.ticks[site] += ticks;
        self.count[site] += 1;
        whole
    }

    /// Milliseconds of a pass in the mean. Nought where there was none.
    fn mean(&self, site: usize, rate: f64) -> f64 {
        self.ticks[site] as f64 / self.count[site].max(1) as f64 / rate
    }
}

/// Ticks in a millisecond on the card's queue for drawing, which the passes are recorded for.
fn rate(device: &ID3D12Device) -> Option<f64> {
    static RATE: OnceLock<Option<f64>> = OnceLock::new();
    *RATE.get_or_init(|| {
        let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() };
        // SAFETY: a queue of our own that is only asked for its clock.
        let ticks = unsafe { device.CreateCommandQueue::<ID3D12CommandQueue>(&desc).and_then(|queue| queue.GetTimestampFrequency()) };
        match ticks {
            Ok(ticks) if ticks != 0 => {
                tracing::info!(ticks_per_second = ticks, every_frames = EVERY, "Native PT GPU timing: on");
                Some(ticks as f64 / 1000.0)
            }
            other => {
                tracing::warn!(?other, "Native PT GPU timing: the card's clock is not known, there is only the sum at the end");
                None
            }
        }
    })
}

pub(super) struct Timestamp {
    heap: ID3D12QueryHeap,
    read: ID3D12Resource,
    site: usize,
    resolved: std::cell::Cell<bool>,
    /// The settings it was recorded with.
    loads: std::cell::Cell<u64>,
    /// Ticks in a millisecond.
    rate: Option<f64>,
}
impl Timestamp {
    pub(super) fn new(device: &ID3D12Device, site: usize) -> Result<Option<Self>, String> {
        if !super::config::opted_in(std::env::var_os("LARP_PT_TIMESTAMPS").as_deref()) {
            return Ok(None);
        }
        let mut heap = None;
        unsafe {
            device.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC {
                    Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                    Count: 2,
                    NodeMask: 0,
                },
                &mut heap,
            )
        }
        .map_err(|e| e.to_string())?;
        let read = allocate_buffer(
            device,
            &buffer_desc(16, D3D12_RESOURCE_FLAG_NONE),
            D3D12_HEAP_TYPE_READBACK,
            D3D12_RESOURCE_STATE_COPY_DEST,
        )
        .map_err(|e| format!("{e:?}"))?;
        Ok(Some(Self {
            heap: heap.ok_or("PT timestamp heap")?,
            read,
            site,
            resolved: std::cell::Cell::new(false),
            loads: std::cell::Cell::new(0),
            rate: rate(device),
        }))
    }
    pub(super) fn mark(&self, list: &ID3D12GraphicsCommandList, end: bool) {
        self.resolved.set(end);
        if !end {
            self.loads.set(super::config::loads());
        }
        unsafe {
            list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, u32::from(end));
            if end {
                list.ResolveQueryData(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &self.read, 0);
            }
        }
    }
    pub(super) fn retire(&self) {
        // A cancelled split pass never emitted the closing timestamp.
        if !self.resolved.replace(false) {
            return;
        }
        let mut p = std::ptr::null_mut();
        // SAFETY: only after the recording lists have retired, precisely two ticks.
        unsafe {
            if let Err(error) = self.read.Map(0, None, Some(&mut p)) {
                tracing::warn!(%error,"PT timestamp readback");
                return;
            }
            let [a, b] = p.cast::<[u64; 2]>().read_unaligned();
            self.read.Unmap(0, Some(&D3D12_RANGE::default()));
            TOTAL[self.site].fetch_add(b.saturating_sub(a), Relaxed);
            COUNT[self.site].fetch_add(1, Relaxed);
            let Some(rate) = self.rate else { return };
            let now = crate::render::frames::now();
            let whole = STRETCH
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .add(self.site, b.saturating_sub(a), self.loads.get(), now);
            if let Some((whole, frames)) = whole {
                let [sun_ms, indirect_ms, guide_ms] =
                    [0, 1, 2].map(|site| (whole.mean(site, rate) * 1000.0).round() / 1000.0);
                tracing::info!(
                    sun_ms,
                    indirect_ms,
                    guide_ms,
                    samples = ?whole.count,
                    frames,
                    settings = whole.loads,
                    "Native PT GPU timing: averages"
                );
            }
        }
    }
}
pub fn report_exit() {
    for site in 0..3 {
        let samples = COUNT[site].load(Relaxed);
        if samples != 0 {
            tracing::info!(
                site,
                samples,
                gpu_ticks = TOTAL[site].load(Relaxed),
                "Native PT GPU timing"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_stands_for_some_hundred_frames_with_the_same_settings() {
        let mut s = Stretch::new();
        // Two passes in each frame, the second twice as long.
        for frame in 10..10 + EVERY {
            assert_eq!(s.add(0, 1000, 0, frame), None);
            assert_eq!(s.add(1, 2000, 0, frame), None);
        }
        let (whole, frames) = s.add(0, 7, 0, 10 + EVERY).unwrap();
        assert_eq!((whole.count, frames), ([EVERY, EVERY, 0], EVERY));
        assert_eq!([0, 1, 2].map(|site| whole.mean(site, 1000.0)), [1.0, 2.0, 0.0]);
        // The next begins with the sample that ended it.
        assert_eq!((s.ticks, s.count, s.began), ([7, 0, 0], [1, 0, 0], Some(10 + EVERY)));
    }

    #[test]
    fn new_settings_begin_anew_and_late_samples_of_the_old_ones_are_left_out() {
        let mut s = Stretch::new();
        // Read from the file before the first sample: there is nothing to tell of.
        assert_eq!(s.add(1, 500, 1, 100), None);
        assert_eq!(s.add(1, 700, 1, 101), None);
        let (whole, frames) = s.add(1, 90, 2, 130).unwrap();
        assert_eq!((whole.loads, whole.mean(1, 1.0), frames), (1, 600.0, 30));
        assert_eq!(s.add(1, 9999, 1, 131), None);
        assert_eq!((s.ticks[1], s.count[1], s.loads), (90, 1, 2));
    }
}
