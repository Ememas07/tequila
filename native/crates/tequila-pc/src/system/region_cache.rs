//! What `VirtualQuery` said of large regions, kept for a short while. Off unless `LARP_REGION_CACHE=1`.
//!
//! A kept answer is checked against its first and last page only. A change of protection to pages between them goes unseen until the answer is
//! [`TTL`] old, which is why nobody gets this without asking for it.
//!
//! Bounded cache for large memory regions, invalidated on expiry or a changed boundary page.

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};

/// How many regions are kept at most.
const CAP: usize = 64;
/// Smaller regions are asked about every time.
const LEAST: usize = 1 << 20;
/// How long an answer is kept.
const TTL: Duration = Duration::from_secs(1);
const PAGE: usize = 0x1000;

#[derive(Clone, Copy)]
struct CachedRegion<T> {
    base: usize,
    size: usize,
    info: T,
    expires: Instant,
}

struct RegionCache<T> {
    regions: Vec<CachedRegion<T>>,
}

impl<T: Copy> RegionCache<T> {
    const fn new() -> Self {
        Self { regions: Vec::new() }
    }

    /// The region `address` lies in, as `(base, size, info)`: the kept one if it is young and `still_valid` agrees, else what `query` says now.
    fn query(
        &mut self,
        address: usize,
        now: Instant,
        query: impl FnOnce(usize) -> Option<(usize, usize, T)>,
        still_valid: impl FnOnce(usize, usize, &T) -> bool,
    ) -> Option<(usize, usize, T)> {
        if let Some(i) = self.regions.iter().position(|r| address >= r.base && address - r.base < r.size) {
            let r = self.regions[i];
            if now < r.expires && still_valid(r.base, r.size, &r.info) {
                return Some((r.base, r.size, r.info));
            }
            self.regions.swap_remove(i);
        }
        let (base, size, info) = query(address)?;
        // What was kept about any of these bytes is older than this answer.
        let end = base.saturating_add(size);
        self.regions.retain(|r| end <= r.base || base >= r.base.saturating_add(r.size));
        if size >= LEAST {
            if self.regions.len() >= CAP {
                self.regions.retain(|r| now < r.expires);
            }
            if self.regions.len() >= CAP
                && let Some(oldest) = (0..self.regions.len()).min_by_key(|&i| self.regions[i].expires)
            {
                self.regions.swap_remove(oldest);
            }
            self.regions.push(CachedRegion { base, size, info, expires: now + TTL });
        }
        Some((base, size, info))
    }
}

/// An answer of the system's, as it is kept.
#[derive(Clone, Copy)]
struct Info(MEMORY_BASIC_INFORMATION);

// SAFETY: its pointers are addresses that are only compared and reported, never followed.
unsafe impl Send for Info {}

static CACHE: Mutex<RegionCache<Info>> = Mutex::new(RegionCache::new());

fn asks(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| asks(std::env::var("LARP_REGION_CACHE").ok().as_deref()))
}

fn switched<R>(on: bool, direct: impl FnOnce() -> R, cached: impl FnOnce() -> R) -> R {
    if on { cached() } else { direct() }
}

fn direct(address: *const c_void, info: &mut MEMORY_BASIC_INFORMATION) -> usize {
    // SAFETY: a plain query into the caller's structure.
    unsafe { VirtualQuery(Some(address), info, size_of::<MEMORY_BASIC_INFORMATION>()) }
}

fn asked(address: usize) -> Option<(usize, usize, Info)> {
    let mut m = MEMORY_BASIC_INFORMATION::default();
    (direct(address as *const c_void, &mut m) != 0).then(|| (m.BaseAddress as usize, m.RegionSize, Info(m)))
}

/// Whether the first and the last page of a kept region are still what they were.
fn unchanged(base: usize, size: usize, kept: &Info) -> bool {
    [base, base + size - PAGE].into_iter().all(|page| {
        asked(page).is_some_and(|(_, _, now)| {
            now.0.State == kept.0.State && now.0.Protect == kept.0.Protect && now.0.AllocationBase == kept.0.AllocationBase
        })
    })
}

/// `VirtualQuery`, answered from what is kept where `LARP_REGION_CACHE` asks for that.
pub(crate) fn virtual_query(address: *const c_void, info: &mut MEMORY_BASIC_INFORMATION) -> usize {
    if !enabled() {
        return direct(address, info);
    }
    let address = address as usize;
    let found = CACHE.lock().unwrap_or_else(PoisonError::into_inner).query(address, Instant::now(), asked, unchanged);
    let Some((base, size, Info(mut m))) = found else { return 0 };
    // As the system would say it: from the page asked about to the end of the region.
    let page = address & !(PAGE - 1);
    m.BaseAddress = page as *mut c_void;
    m.RegionSize = base + size - page;
    *info = m;
    size_of::<MEMORY_BASIC_INFORMATION>()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: usize = 1 << 20;

    /// Asks for `address` in a region of `size` bytes at `base`; says whether the query ran.
    fn ask(cache: &mut RegionCache<u32>, address: usize, now: Instant, (base, size): (usize, usize), valid: bool) -> bool {
        let mut queried = false;
        let found = cache.query(
            address,
            now,
            |_| {
                queried = true;
                Some((base, size, 7))
            },
            |_, _, _| valid,
        );
        assert_eq!(found, Some((base, size, 7)));
        queried
    }

    #[test]
    fn a_kept_region_answers_until_it_is_a_second_old() {
        let (mut cache, now) = (RegionCache::new(), Instant::now());
        let region = (16 * MIB, 2 * MIB);
        assert!(ask(&mut cache, region.0, now, region, true));
        assert!(!ask(&mut cache, region.0 + MIB, now + Duration::from_millis(999), region, true));
        assert!(ask(&mut cache, region.0, now + TTL, region, true));
    }

    #[test]
    fn small_regions_are_not_kept() {
        let (mut cache, now) = (RegionCache::new(), Instant::now());
        let region = (16 * MIB, MIB - PAGE);
        assert!(ask(&mut cache, region.0, now, region, true));
        assert!(ask(&mut cache, region.0, now, region, true));
        assert!(cache.regions.is_empty());
    }

    #[test]
    fn a_failed_page_check_asks_again() {
        let (mut cache, now) = (RegionCache::new(), Instant::now());
        let region = (16 * MIB, 2 * MIB);
        assert!(ask(&mut cache, region.0, now, region, true));
        assert!(ask(&mut cache, region.0, now, region, false));
        assert_eq!(cache.regions.len(), 1);
        // A region that has shrunk below what is kept leaves nothing behind.
        assert!(ask(&mut cache, region.0, now, (region.0, PAGE), false));
        assert!(cache.regions.is_empty());
    }

    #[test]
    fn a_newer_answer_replaces_what_it_overlaps() {
        let (mut cache, now) = (RegionCache::new(), Instant::now());
        assert!(ask(&mut cache, 18 * MIB, now, (18 * MIB, 2 * MIB), true));
        assert!(ask(&mut cache, 16 * MIB, now, (16 * MIB, 4 * MIB), true));
        assert_eq!(cache.regions.len(), 1);
    }

    #[test]
    fn the_oldest_makes_room_at_the_cap() {
        let (mut cache, start) = (RegionCache::new(), Instant::now());
        let region = |i: usize| (i * 2 * MIB, MIB);
        for i in 1..=CAP + 1 {
            let now = start + Duration::from_millis(i as u64);
            assert!(ask(&mut cache, region(i).0, now, region(i), true));
        }
        assert_eq!(cache.regions.len(), CAP);
        let now = start + Duration::from_millis(100);
        assert!(!ask(&mut cache, region(2).0, now, region(2), true));
        assert!(ask(&mut cache, region(1).0, now, region(1), true));
    }

    #[test]
    fn off_by_default_and_then_every_call_is_direct() {
        for value in [None, Some(""), Some("0"), Some("off"), Some("typo")] {
            assert!(!asks(value), "{value:?}");
        }
        for value in ["1", " TRUE ", "on", "yes"] {
            assert!(asks(Some(value)), "{value:?}");
        }
        let mut calls = 0;
        for _ in 0..3 {
            switched(asks(None), || calls += 1, || panic!("the cache was used"));
        }
        assert_eq!(calls, 3);
    }
}
