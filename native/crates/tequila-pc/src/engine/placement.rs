//! Which of the PC's processors the game's threads run on, and which of them go first.
//!
//! The engine lays its threads out for fourteen equal processors. A PC may have two kinds, and one of the slower ones is no place for a thread a frame
//! waits for. So where the faster kind has fourteen processors or more, all of the game's threads stay on it, and Windows spreads them there. Of an
//! AMD with two halves it is the half with the larger cache, or the first. Pipelines made ahead while one plays go to the others.
//!
//! - `LARP_CORES`: `free` binds nothing. All else (`auto`, `ccd`, `fast`) is the above; `split`, `no-lpe`, `primary` and `title` are Tequila's alone.
//! - `LARP_BG_ECORES`: `0` leaves the work nobody waits for anywhere, `1` moves it even with `LARP_CORES=free`.
//! - `LARP_JOB_CORES=all`: the engine's workers may use the slower ones too.
//! - `LARP_DISABLE_ECOQOS=0`: the threads do not each ask for full speed (the program as a whole does, `system::threads`).
//! - `LARP_TITLE_PRIORITY_MAX`: how high a thread may stand (`off`: as high as it likes); 1 where there are twelve processors or fewer.
//!
//! The engine gives its workers more than its threads that draw, which on the console have processors of their own. Here workers push them aside in the
//! middle of a list. So those that draw stand highest, and the workers as everybody else. (`LARP_RECORD_SIDE=0`, "Render thread priority boost".)
//!
//! From Tequila (`crates/larp-hle/src/modules/placement.rs`, after larp-more-better and MiniXS, GPL-3.0-or-later).
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::SystemInformation::{
    GROUP_AFFINITY, GetLogicalProcessorInformationEx, LOGICAL_PROCESSOR_RELATIONSHIP, RelationCache, RelationProcessorCore,
};
use windows_sys::Win32::System::Threading::*;

/// Processors the console gives the game.
const CONSOLE_PROCESSORS: u32 = 14;

/// The engine's threads by where they begin: those that draw, those that record, its workers (and the sound's mixer, which asks for the highest).
const DRAWS: usize = 0x23C_EFB0;
const RECORDS: usize = 0x43C_4140;
const WORKS: usize = 0x221_C1F0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Placement {
    /// All of the game's threads.
    bound: Option<usize>,
    /// Where they are not bound: what the threads that draw had better use.
    recording: Option<usize>,
    /// For work nobody waits for.
    behind: Option<usize>,
    /// The latter are slower ones beside the same cache.
    slower: bool,
}

/// `cores`: of each its class (the higher the faster) and its processors; `caches`: of each of the third level its size and its processors.
fn select(cores: &[(u8, u64)], caches: &[(u64, u64)], allowed: u64) -> Placement {
    let Some(fastest) = cores.iter().map(|c| c.0).max() else { return Placement::default() };
    let known = cores.iter().fold(0, |all, c| all | c.1);
    let fast = cores.iter().filter(|c| c.0 == fastest).fold(0, |all, c| all | c.1);
    let mut over: Vec<(u64, u64)> = caches.iter().filter(|c| c.0 != 0 && c.1 & fast != 0).copied().collect();
    let shared = over.iter().fold(0, |all, c| all | c.1 & known);
    let largest = over.iter().map(|c| c.0).max().unwrap_or(0);
    over.retain(|c| c.0 == largest);
    over.sort_unstable_by_key(|c| c.1.trailing_zeros());
    // One large enough by itself, of several alike; else all of them.
    let enough = |mask: u64| mask.count_ones() >= CONSOLE_PROCESSORS;
    let one = over.iter().map(|c| c.1 & fast).find(|&mask| enough(mask & allowed));
    let better = one.unwrap_or_else(|| over.iter().fold(0, |all, c| all | c.1 & fast));
    let better = if better & allowed != 0 { better & allowed } else { fast & allowed };
    let bound = (better != allowed && enough(better)).then_some(better as usize);
    // The other half of such an AMD, or the slower ones beside the same cache.
    let half = fast & allowed & !better;
    let halves = bound.is_some() && half.count_ones() >= 8 && known & !fast == 0;
    let slow = allowed & shared & !fast;
    let slower = slow.count_ones() >= 4 && (allowed & fast).count_ones() >= 4;
    let behind = if halves { Some(half as usize) } else { slower.then_some(slow as usize) };
    // (The desktops with twenty processors, whose faster ones are too few for all of the game's threads.)
    let whole = cores.iter().filter(|c| c.0 == fastest && c.1 & allowed != 0).count();
    let many = fast & allowed == fast && fast.count_ones() >= 8 && whole >= 6 && slow.count_ones() >= 8 && (fast | slow).count_ones() >= 20;
    let recording = (bound.is_none() && slower && many).then_some(fast as usize);
    Placement { bound, recording, behind, slower }
}

/// What Windows says of the PC by `relation`: each entry's bytes.
fn described(relation: LOGICAL_PROCESSOR_RELATIONSHIP) -> Vec<Vec<u8>> {
    let mut len = 0u32;
    // SAFETY: with no room it says how much it wants.
    unsafe { GetLogicalProcessorInformationEx(relation, std::ptr::null_mut(), &mut len) };
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: as much room as it wanted, aligned for its masks.
    if len == 0 || unsafe { GetLogicalProcessorInformationEx(relation, words.as_mut_ptr().cast(), &mut len) } == 0 {
        return Vec::new();
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).take(len as usize).collect();
    let (mut entries, mut at) = (Vec::new(), 0);
    while at + 8 <= bytes.len() {
        let size = number(&bytes, at + 4, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return Vec::new();
        }
        entries.push(bytes[at..at + size].to_vec());
        at += size;
    }
    entries
}

fn number(bytes: &[u8], at: usize, n: usize) -> u64 {
    bytes[at..at + n].iter().rev().fold(0, |v, &b| v << 8 | u64::from(b))
}

/// The PC's cores and caches of the third level as [`select`] wants them. No cores: it does not say, or its processors are in more than one group.
fn topology() -> (Vec<(u8, u64)>, Vec<(u64, u64)>) {
    let mut cores = Vec::new();
    for e in described(RelationProcessorCore) {
        if e.len() < 48 || number(&e, 30, 2) != 1 || number(&e, 40, 2) != 0 {
            return Default::default();
        }
        cores.push((e[9], number(&e, 32, 8)));
    }
    let caches = described(RelationCache).iter().filter(|e| e.len() >= 56 && e[8] == 3 && number(e, 48, 2) == 0).map(|e| (number(e, 12, 4), number(e, 40, 8))).collect();
    (cores, caches)
}

fn off(asked: Option<&str>) -> bool {
    asked.is_some_and(|v| ["0", "off", "false", "no"].iter().any(|o| v.trim().eq_ignore_ascii_case(o)))
}

/// What `LARP_CORES` and `LARP_BG_ECORES` leave of it.
fn wanted(mut found: Placement, cores: Option<&str>, behind: Option<&str>) -> Placement {
    let free = cores.is_some_and(|v| v.trim().eq_ignore_ascii_case("free"));
    if free {
        (found.bound, found.recording) = (None, None);
    }
    if off(behind) || free && behind.map(str::trim) != Some("1") {
        found.behind = None;
    }
    found
}

fn listed(mask: Option<usize>) -> String {
    let Some(mask) = mask else { return "-".into() };
    (0..usize::BITS).filter(|n| mask >> n & 1 != 0).map(|n| n.to_string()).collect::<Vec<_>>().join(" ")
}

fn placement() -> Placement {
    static CHOSEN: OnceLock<Placement> = OnceLock::new();
    *CHOSEN.get_or_init(|| {
        let asked = std::env::var("LARP_CORES").ok();
        if let Some(what) = asked.as_deref().map(str::trim).filter(|w| !["", "auto", "ccd", "fast", "free"].iter().any(|k| w.eq_ignore_ascii_case(k))) {
            tracing::warn!("threads: LARP_CORES={what} is not there in this version; the game's threads are placed as with auto");
        }
        let (mut allowed, mut system) = (0usize, 0usize);
        // SAFETY: this process, and room for both answers.
        if unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut allowed, &mut system) } == 0 {
            return Placement::default();
        }
        let (cores, caches) = topology();
        let chosen = wanted(select(&cores, &caches, allowed as u64), asked.as_deref(), std::env::var("LARP_BG_ECORES").ok().as_deref());
        tracing::info!(
            game = listed(chosen.bound),
            "threads that draw" = listed(chosen.recording),
            "work ahead" = listed(chosen.behind),
            of = allowed.count_ones(),
            "threads: the processors each kind is held on (-: any)"
        );
        chosen
    })
}

/// The thread stays on these processors.
fn hold(thread: HANDLE, mask: usize) -> usize {
    // SAFETY: a thread of this process, and processors of its own.
    let before = unsafe { SetThreadAffinityMask(thread, mask) };
    if before == 0 {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!("threads: Windows does not hold a thread where it should run: {}", std::io::Error::last_os_error()));
    }
    before
}

/// The thread had better run on these, says Windows 11 (older ones do not have the call).
fn prefer(thread: HANDLE, mask: usize) {
    type Set = unsafe extern "system" fn(HANDLE, *const GROUP_AFFINITY, u16) -> i32;
    static SET: OnceLock<Option<Set>> = OnceLock::new();
    let set = SET.get_or_init(|| {
        // SAFETY: a library that is always there, a name with its end, and the function's documented shape.
        unsafe {
            let there = GetProcAddress(GetModuleHandleW(windows_sys::w!("kernel32.dll")), windows_sys::s!("SetThreadSelectedCpuSetMasks"))?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Set>(there))
        }
    });
    if let Some(set) = set {
        let masks = GROUP_AFFINITY { Mask: mask, Group: 0, Reserved: [0; 3] };
        // SAFETY: a thread of this process, and one mask.
        unsafe { set(thread, &masks, 1) };
    }
}

/// The thread is never slowed down to save power, whatever Windows takes its window for.
fn full_speed(thread: HANDLE) {
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| !std::env::var("LARP_DISABLE_ECOQOS").is_ok_and(|v| off(Some(&v)) || v.trim().eq_ignore_ascii_case("allow"))) {
        return;
    }
    let state = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: a thread of this process; the state outlives the call. (Older versions of Windows refuse it, and nothing changes.)
    unsafe { SetThreadInformation(thread, ThreadPowerThrottling, (&raw const state).cast(), size_of_val(&state) as u32) };
}

/// A thread of the game's, before it runs. `what`: where the engine's own threads begin, as an offset in the program.
pub(crate) fn begins(thread: HANDLE, what: Option<usize>) {
    let at = placement();
    if let Some(mask) = at.bound {
        hold(thread, mask);
    } else if let Some(mask) = at.recording.filter(|_| draws(what)) {
        prefer(thread, mask);
    }
    full_speed(thread);
}

/// The calling thread is one a frame waits for: the program's first one, or one of the renderer's.
pub(crate) fn in_front() {
    // SAFETY: the calling thread.
    begins(unsafe { GetCurrentThread() }, None);
}

/// Whether the calling thread's work can wait. While one plays it goes to the processors the game's threads leave free, and back for the rest: when a
/// world is loaded everything waits for it.
pub(crate) fn behind(can_wait: bool) {
    // What it had before, while it is there.
    thread_local! { static BEFORE: Cell<usize> = const { Cell::new(0) } }
    let Some(mask) = placement().behind else { return };
    let (before, there) = (BEFORE.get(), can_wait && super::jobs::plays());
    if there == (before != 0) {
        return;
    }
    // SAFETY: the calling thread.
    let was = hold(unsafe { GetCurrentThread() }, if there { mask } else { before });
    if was != 0 {
        BEFORE.set(if there { was } else { 0 });
    }
}

fn draws(what: Option<usize>) -> bool {
    matches!(what, Some(DRAWS | RECORDS))
}

/// Whether it matters to [`rank`] what this thread is.
pub(crate) fn has_a_rank(what: usize) -> bool {
    matches!(what, DRAWS | RECORDS | WORKS)
}

/// The priority such a thread gets when the engine wishes for this one. (The highest of all is the sound's, and stays.)
pub(crate) fn rank(what: Option<usize>, wish: i32) -> i32 {
    match what {
        _ if draws(what) && wish < THREAD_PRIORITY_HIGHEST => THREAD_PRIORITY_HIGHEST,
        Some(WORKS) if wish == THREAD_PRIORITY_HIGHEST => THREAD_PRIORITY_NORMAL,
        _ => wish,
    }
}

/// The slower processors too for a worker of the engine's (`LARP_JOB_CORES=all`), which is known by what it wishes for.
pub(crate) fn widen(thread: HANDLE, what: Option<usize>, wish: i32) {
    static MASK: OnceLock<Option<usize>> = OnceLock::new();
    if what == Some(WORKS)
        && wish == THREAD_PRIORITY_HIGHEST
        && let Some(mask) = *MASK.get_or_init(|| wider(placement(), std::env::var("LARP_JOB_CORES").ok().as_deref()))
    {
        hold(thread, mask);
    }
}

fn wider(at: Placement, asked: Option<&str>) -> Option<usize> {
    let all = asked.is_some_and(|v| v.trim().eq_ignore_ascii_case("all"));
    if all && at.slower { Some(at.bound? | at.behind?) } else { None }
}

/// How high a thread may stand. Where there are few processors, the engine's many far above the rest would leave the driver's none.
pub(crate) fn at_most(wish: i32) -> i32 {
    static MOST: OnceLock<Option<i32>> = OnceLock::new();
    let most = *MOST.get_or_init(|| {
        let processors = placement().bound.map_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()), |mask| mask.count_ones() as usize);
        most(std::env::var("LARP_TITLE_PRIORITY_MAX").ok().as_deref(), processors)
    });
    if wish >= THREAD_PRIORITY_TIME_CRITICAL { wish } else { most.map_or(wish, |most| wish.min(most)) }
}

fn most(asked: Option<&str>, processors: usize) -> Option<i32> {
    let asked = asked.map(str::trim);
    if asked.is_some_and(|v| ["off", "none"].iter().any(|o| v.eq_ignore_ascii_case(o))) {
        return None;
    }
    asked.and_then(|v| v.parse::<i32>().ok()).map(|v| v.clamp(-2, 15)).or((processors <= 12).then_some(THREAD_PRIORITY_ABOVE_NORMAL))
}

/// The offset in the program where a thread really begins, if the engine begins it: it does so at one place, with a block whose first word says it.
///
/// # Safety
/// `base`: the program of the build this is for; `own`: what it gives the thread, which has not run yet.
pub(crate) unsafe fn what(base: usize, routine: usize, own: *const c_void) -> Option<usize> {
    const BEGINS: usize = 0x221_5EA0;
    // SAFETY: by contract; what begins there reads the same word.
    (base != 0 && routine == base + BEGINS && !own.is_null()).then(|| unsafe { own.cast::<usize>().read_unaligned() }.wrapping_sub(base))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` cores of a class, with `threads` processors each, from processor `first` on.
    fn cores(class: u8, first: u32, n: u32, threads: u32) -> Vec<(u8, u64)> {
        (0..n).map(|i| (class, ((1u64 << threads) - 1) << (first + i * threads))).collect()
    }

    fn placed(parts: &[Vec<(u8, u64)>], caches: &[(u64, u64)]) -> Placement {
        let cores = parts.concat();
        let all = cores.iter().fold(0, |all, c| all | c.1);
        select(&cores, caches, all)
    }

    #[test]
    fn a_12900k_keeps_the_game_on_its_fast_cores() {
        let at = placed(&[cores(1, 0, 8, 2), cores(0, 16, 8, 1)], &[(30, 0xFF_FFFF)]);
        assert_eq!(at, Placement { bound: Some(0xFFFF), recording: None, behind: Some(0xFF_0000), slower: true });
        assert_eq!((wider(at, None), wider(at, Some(" ALL "))), (None, Some(0xFF_FFFF)));
        // (With its slower ones turned off there is nothing to choose.)
        assert_eq!(placed(&[cores(0, 0, 8, 2)], &[(30, 0xFFFF)]), Placement::default());
        // Restricted from outside to four slow ones and all fast ones.
        assert_eq!(select(&[cores(1, 0, 8, 2), cores(0, 16, 8, 1)].concat(), &[(30, 0xFF_FFFF)], 0xF_FFFF).behind, Some(0xF_0000));
    }

    #[test]
    fn too_few_fast_ones_hold_nothing_but_draw_better() {
        // 13600K: six with two each, eight slower.
        let at = placed(&[cores(1, 0, 6, 2), cores(0, 12, 8, 1)], &[(24, 0xF_FFFF)]);
        assert_eq!(at, Placement { bound: None, recording: Some(0xFFF), behind: Some(0xF_F000), slower: true });
        assert_eq!(wider(at, Some("all")), None);
        // Four slower ones only.
        assert_eq!(placed(&[cores(1, 0, 6, 2), cores(0, 12, 4, 1)], &[(20, 0xFFFF)]).recording, None);
    }

    #[test]
    fn slow_ones_away_from_the_cache_take_nothing() {
        // Six fast, eight slower beside them, two far off.
        let at = placed(&[cores(2, 0, 6, 2), cores(1, 12, 8, 1), cores(0, 20, 2, 1)], &[(24, 0xF_FFFF)]);
        assert_eq!(at.behind, Some(0xF_F000));
    }

    #[test]
    fn an_amd_of_two_halves_keeps_the_game_on_one() {
        let (low, high) = (0xFFFF_u64, 0xFFFF_0000_u64);
        let both = [cores(0, 0, 16, 2)];
        let of = |a, b| placed(&both, &[(a, low), (b, high)]);
        assert_eq!(of(96, 32), Placement { bound: Some(low as usize), recording: None, behind: Some(high as usize), slower: false });
        assert_eq!(of(32, 96).bound, Some(high as usize));
        assert_eq!(of(32, 32).bound, Some(low as usize));
        assert_eq!(wider(of(96, 32), Some("all")), None, "the other half has a cache of its own");
        // Halves of six are too small for the game; one half has nothing to choose.
        assert_eq!(placed(&[cores(0, 0, 12, 2)], &[(32, 0xFFF), (32, 0xFF_F000)]), Placement::default());
        assert_eq!(placed(&[cores(0, 0, 8, 2)], &[(96, low)]), Placement::default());
    }

    #[test]
    fn nothing_known_binds_nothing() {
        assert_eq!(select(&[], &[], 0xFF), Placement::default());
        assert_eq!(placed(&[cores(1, 0, 8, 2), cores(0, 16, 8, 1)], &[]), Placement { bound: Some(0xFFFF), ..Default::default() });
    }

    #[test]
    fn it_can_be_left_out() {
        let found = Placement { bound: Some(0xFFFF), recording: Some(1), behind: Some(0xFF_0000), slower: true };
        assert_eq!(wanted(found, None, None), found);
        assert_eq!(wanted(found, Some("fast"), Some("0")), Placement { behind: None, ..found });
        assert_eq!(wanted(found, Some(" Free "), None), Placement { slower: true, ..Default::default() });
        assert_eq!(wanted(found, Some("free"), Some("1")).behind, found.behind);
    }

    #[test]
    fn those_that_draw_go_before_the_workers() {
        let (high, critical) = (THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL);
        for drawing in [DRAWS, RECORDS] {
            assert_eq!([0, 1, high, critical].map(|wish| rank(Some(drawing), wish)), [high, high, high, critical]);
        }
        assert_eq!([-1, 1, high, critical].map(|wish| rank(Some(WORKS), wish)), [-1, 1, 0, critical]);
        assert_eq!([-1, 0, high].map(|wish| rank(None, wish)), [-1, 0, high]);
    }

    #[test]
    fn few_processors_hold_priorities_down() {
        assert_eq!([(None, 12), (None, 16), (Some("off"), 8), (Some("0"), 24), (Some("99"), 8), (Some("x"), 8)].map(|(a, n)| most(a, n)), [
            Some(1),
            None,
            None,
            Some(0),
            Some(15),
            Some(1)
        ]);
        assert_eq!(at_most(THREAD_PRIORITY_TIME_CRITICAL), THREAD_PRIORITY_TIME_CRITICAL);
    }

    #[test]
    fn this_pc_takes_it() {
        std::thread::spawn(|| {
            in_front();
            let (cores, _) = topology();
            let mut now = GROUP_AFFINITY::default();
            // SAFETY: the calling thread, and room for the answer.
            assert_ne!(unsafe { GetThreadGroupAffinity(GetCurrentThread(), &mut now) }, 0);
            if !cores.is_empty() && let Some(mask) = placement().bound {
                assert_eq!(now.Mask, mask);
            }
        })
        .join()
        .unwrap();
    }
}
