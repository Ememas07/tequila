//! The pipelines of the engine's pipeline objects ([`super::pipelines`] has them by description).
//!
//! The engine draws with an object of its device's; what it described when it created the object was written down then
//! ([`super::device::described`]). An object's address is used again when it is gone, so the description decides: another one at the same address
//! is another pipeline.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_D32_FLOAT_S8X24_UINT, DXGI_FORMAT_UNKNOWN};

use super::ahead::{Drawn, Wanted, may_fade};
use super::created;
use super::desc::{Pipeline, TOPOLOGY_RECTANGLES};
use super::fast::Map;
use super::light;
use super::list_bias;
use super::objects;
use super::pipelines::{KEPT, Made, Missing, Pipelines};
use super::slow::{self, On};

/// After so many turns what was drawn with in them is written down ([`Drawn::lately`]).
const LATELY: u32 = 120;

/// Read at startup, never from a recording job.
pub(crate) fn state_scan() -> bool {
    super::dlss_inputs::says("LARP_PC_STATE_SCAN")
}

/// Default of `LARP_PIPELINE_WAIT_MS`: so many milliseconds of a frame may go into waiting for pipelines of draws that may come late
/// ([`may_come_late`]). What is loaded from disk in play takes 1 to 8, so most of those are there in their first frame.
pub(super) const DEFAULT_PIPELINE_WAIT_MS: u64 = 8;

/// Parses `LARP_PIPELINE_WAIT_MS`: unset/empty defaults to [`DEFAULT_PIPELINE_WAIT_MS`],
/// `0`/`off`/`false`/`no` disables the budget: nothing is left out, every draw waits in full.
pub(super) fn pipeline_wait_budget_of(raw: Option<&str>) -> Option<Duration> {
    let ms = match raw.map(|s| s.trim().to_ascii_lowercase()) {
        None => DEFAULT_PIPELINE_WAIT_MS,
        Some(ref s) if s.is_empty() => DEFAULT_PIPELINE_WAIT_MS,
        Some(ref s) if matches!(s.as_str(), "0" | "off" | "false" | "no") => 0,
        Some(ref s) => s.parse::<u64>().unwrap_or(DEFAULT_PIPELINE_WAIT_MS),
    };
    (ms > 0).then(|| Duration::from_millis(ms))
}

/// `LARP_PIPELINE_WAIT_MS`: per-frame wait budget in milliseconds (default `8`; `0` = nothing is ever left out). It counts only for what
/// [`may_come_late`]: such a draw is left out until a later frame when its pipeline takes longer. All others wait in full.
pub(super) fn pipeline_wait_budget() -> Option<Duration> {
    pipeline_wait_budget_of(std::env::var("LARP_PIPELINE_WAIT_MS").ok().as_deref())
}

struct FrameBudget {
    frame: u64,
    /// The time in which at least one thread waited, up to when the last of them was done.
    spent: Duration,
    /// Threads that wait now, and since when there is one (or since this frame's first wait).
    waiting: u32,
    since: Instant,
}

impl Default for FrameBudget {
    fn default() -> Self {
        Self { frame: u64::MAX, spent: Duration::ZERO, waiting: 0, since: Instant::now() }
    }
}

/// Shared per-frame wait budget across all recording threads (modeled on Darner's `run_with_frame_budget`).
/// Threads that wait side by side cost the frame that time once, so it counts once; what is left when a pipeline comes early is there for others.
struct WaitBudget {
    limit: Option<Duration>,
    state: Mutex<FrameBudget>,
}

impl WaitBudget {
    fn new(limit: Option<Duration>) -> Self {
        Self { limit, state: Mutex::new(FrameBudget::default()) }
    }

    fn limit(&self) -> Option<Duration> {
        self.limit
    }

    fn take<R>(&self, frame: u64, wait_fn: impl FnOnce(Duration) -> R) -> Option<R> {
        let limit = self.limit?;
        let left = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            // (A thread still at the frame before may shorten this one's budget or give it anew: by the limit at the most.)
            if state.frame != frame {
                state.frame = frame;
                state.spent = Duration::ZERO;
                state.since = now;
            }
            if state.waiting == 0 {
                state.since = now;
            }
            let left = limit.saturating_sub(state.spent + now.saturating_duration_since(state.since));
            if left.is_zero() {
                return None;
            }
            state.waiting += 1;
            left
        };
        // (Also when the wait panics, or its place would be taken for good.)
        struct Done<'a>(&'a Mutex<FrameBudget>);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
                state.waiting -= 1;
                if state.waiting == 0 {
                    let waited = state.since.elapsed();
                    state.spent += waited;
                }
            }
        }
        let _done = Done(&self.state);
        Some(wait_fn(left))
    }
}

/// Only a draw that may come late has a bounded wait, and only once the world is drawn. `once`: the engine draws this one time and keeps it.
fn should_budget_wait(late: bool, once: bool, world_drawn: bool, has_budget: bool) -> bool {
    late && !once && world_drawn && has_budget
}

/// Whether a draw may come some frames late, when its pipeline is there, because it lies over what is drawn already in the world's own picture and
/// hides nothing of it: it tests the depth, writes neither that nor the stencil, and mixes with the colour behind it (glass, many particles, decals).
/// Until then what is behind it is seen as it is. The idea and most of the rule are LarpSandwich Native's (GPL-3.0-or-later).
///
/// Not what adds to the light there is: it may be a light. Not what is tested for the same depth: that stands there already, and would be a hole. And
/// no shadows, no whole pictures, no compute and nothing without a depth: the engine keeps many of those, and what is left out of them is missing for good.
/// Nor the few programs that look like it and draw portraits and the reflections' sky ([`super::no_drop_once`]).
pub(super) fn may_come_late(of: &Pipeline) -> bool {
    if super::no_drop_once::is_kept(of) {
        return false;
    }
    let Some(g) = of.graphics.as_ref().filter(|_| of.compute.is_none() && of.pixel.is_some()) else { return false };
    let (d, first) = (&g.depth, &g.blend.RenderTarget[0]);
    let keeps = |f: &D3D12_DEPTH_STENCILOP_DESC| [f.StencilFailOp, f.StencilDepthFailOp, f.StencilPassOp].iter().all(|&op| op == D3D12_STENCIL_OP_KEEP);
    let stencil_stays = !d.StencilEnable.as_bool() || d.StencilWriteMask == 0 || (keeps(&d.FrontFace) && keeps(&d.BackFace));
    let mixes = first.BlendEnable.as_bool() && first.BlendOp == D3D12_BLEND_OP_ADD && first.DestBlend != D3D12_BLEND_ONE && first.DestBlend != D3D12_BLEND_ZERO;
    g.depth_format == DXGI_FORMAT_D32_FLOAT_S8X24_UINT
        && g.targets.NumRenderTargets > 0
        && g.topology != TOPOLOGY_RECTANGLES
        && d.DepthEnable.as_bool()
        && d.DepthWriteMask == D3D12_DEPTH_WRITE_MASK_ZERO
        && tests_nearer(d)
        && stencil_stays
        && mixes
}

/// Whether what fades may be drawn whole, without its pattern, for some frames: only what writes its own depth or lies over the world. (Not what is
/// tested for the same depth: a pass before it had the pattern.)
fn may_be_whole(of: &Pipeline) -> bool {
    let writes_its_own = |g: &super::desc::Graphics| g.depth.DepthEnable.as_bool() && g.depth.DepthWriteMask == D3D12_DEPTH_WRITE_MASK_ALL && tests_nearer(&g.depth);
    may_fade(of) && !super::no_drop_once::is_kept(of) && (may_come_late(of) || of.graphics.as_ref().is_some_and(writes_its_own))
}

/// (The nearer, the greater.)
fn tests_nearer(d: &D3D12_DEPTH_STENCIL_DESC1) -> bool {
    d.DepthFunc == D3D12_COMPARISON_FUNC_GREATER || d.DepthFunc == D3D12_COMPARISON_FUNC_GREATER_EQUAL
}

/// A PC of the kind on which the fewest states stay ([`super::pipelines::kept_with`]).
fn small_pc() -> bool {
    static SMALL: OnceLock<bool> = OnceLock::new();
    *SMALL.get_or_init(|| super::pipelines::kept_with(super::pipelines::memory_here()) == KEPT)
}

/// What the engine's object stands for.
pub(crate) struct Program {
    of: Pipeline,
    /// The engine's words for it.
    words: Arc<[u8]>,
    /// As drawn as a rule, and the form that leaves out pixels of each four ([`super::engine::quad_pixels`]).
    whole: Arc<Made>,
    quad: OnceLock<Arc<Made>>,
    no_depth: OnceLock<Box<Program>>,
    pub(crate) samples: u32,
    pub(crate) sample_mask: u32,
    /// Which of the passes a player can leave out it is of ([`light::part_of`]).
    light: u8,
    /// Its depth bias, where the list is to set that ([`list_bias`]).
    pub(super) bias: Option<list_bias::Bias>,
    /// What of ours follows it while rays find nothing.
    pub(crate) role: Option<super::recorder::estimate::Role>,
    /// What it draws may come some frames late ([`may_come_late`]).
    late: bool,
    /// ... and without its pattern for some ([`may_be_whole`]).
    solid: bool,
    /// It was left out, and its pipeline was not there since: no later frame waits for that again, or each would be late by the whole budget for as
    /// long as the driver takes.
    left_out: AtomicBool,
}

/// The form for draws while no depth buffer is bound ([`Programs::for_targets`]). None: it has no other than its own.
pub(super) fn without_depth(of: &Pipeline) -> Option<Pipeline> {
    let mut g = of.graphics.clone().filter(|g| g.depth_format != DXGI_FORMAT_UNKNOWN)?;
    g.depth_format = DXGI_FORMAT_UNKNOWN;
    g.depth.DepthEnable = false.into();
    g.depth.StencilEnable = false.into();
    g.depth.DepthBoundsTestEnable = false.into();
    Some(Pipeline { graphics: Some(g), ..of.clone() })
}

/// The words the engine described an object with.
pub(crate) type Describe = Box<dyn Fn(usize) -> Option<Arc<[u8]>> + Send + Sync>;

type Known = (Arc<[u8]>, Option<Arc<Program>>);

// Keep the eight-way MRU search bounded. With one set a loop over nine
// programs takes the shared index lock on every switch. Split that index too,
// so misses on unrelated objects need not contend on the same reader count.
const SET_BITS: u32 = 3;
// Keep the shared index at eight shards. A recorder can cycle through more
// than 64 programs across lists. Split each local set four ways so these
// switches don't repeatedly take the shard lock and clone both shared Arcs.
const RECENT_BITS: u32 = SET_BITS + 2;

fn object_sets<T: Default>(count: usize) -> Box<[T]> {
    std::iter::repeat_with(T::default).take(count).collect()
}

#[inline]
fn object_set(object: usize, count: usize) -> usize {
    // High bits of a product spread even regularly spaced, aligned addresses.
    let bits = if count == 1 << RECENT_BITS { RECENT_BITS } else { SET_BITS };
    (object.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (usize::BITS - bits)) & (count - 1)
}

#[derive(Default)]
#[repr(align(64))]
struct Shard(RwLock<Map<usize, Known>>);

/// A recorder never outlives its renderer. API addresses are recycled, so a hit
/// counts only while no object was freed since its description was looked at
/// ([`objects::freed`]). Otherwise look again. The description comes as another
/// count of an Arc all recording threads share, too much for each draw.
pub(super) struct Recent {
    sets: Box<[[Option<Seen>; 8]]>,
}

impl Default for Recent {
    fn default() -> Self {
        static FAST: OnceLock<bool> = OnceLock::new();
        let fast = *FAST.get_or_init(|| super::dlss_inputs::says("LARP_PC_PSO_FAST_OPT"));
        Self::new(super::pipelines::cache_opt(), fast)
    }
}

struct Seen {
    object: usize,
    /// What [`objects::freed`] said before the description was looked at.
    freed: u64,
    program: Arc<Program>,
}

impl Recent {
    fn new(optimized: bool, fast: bool) -> Self {
        let count = match (optimized, fast) {
            (false, _) => 1,
            (true, false) => 1 << SET_BITS,
            (true, true) => 1 << RECENT_BITS,
        };
        Self { sets: object_sets(count) }
    }

    #[inline]
    pub(super) fn get(&mut self, programs: &Programs, object: usize) -> Option<&Arc<Program>> {
        self.get_at(programs, object, objects::freed())
    }

    #[inline]
    fn get_at(&mut self, programs: &Programs, object: usize, freed: u64) -> Option<&Arc<Program>> {
        let bucket = object_set(object, self.sets.len());
        let set = &mut self.sets[bucket];
        let index = set.iter().position(|entry| entry.as_ref().is_some_and(|s| s.object == object));
        let i = index.unwrap_or(set.len() - 1);
        let seen = index.and_then(|i| set[i].as_mut());
        if seen.as_ref().is_none_or(|s| s.freed != freed) {
            let words = (programs.describe)(object)?;
            match seen {
                Some(s) if Arc::ptr_eq(&s.program.words, &words) => s.freed = freed,
                _ => set[i] = Some(Seen { object, freed, program: programs.described(object, words)? }),
            }
        }
        if i != 0 {
            set[..=i].rotate_right(1);
        }
        set[0].as_ref().map(|s| &s.program)
    }
}

pub(crate) struct Programs {
    pub(crate) pipelines: Pipelines,
    describe: Describe,
    by_object: Box<[Shard]>,
    /// Compute programs in another form than the engine's own, by hash and form ([`super::raw`], [`super::raw_shadows`]).
    seconds: Map<(u64, u8), (Pipeline, Arc<Made>)>,
    /// Draws wait this long for a pipeline that is not made yet; then they are left out.
    wait: Duration,
    /// Shared per-frame wait budget for what may come late (`LARP_PIPELINE_WAIT_MS`).
    wait_budget: WaitBudget,
    /// See [`Self::whole_at_first`].
    solid: bool,
    /// The list of what is drawn with, for the next start.
    drawn: Option<Drawn>,
    pub(crate) counts: Counts,
    failed: Mutex<Vec<String>>,
}

#[derive(Default)]
pub(crate) struct Counts {
    objects: AtomicU64,
    /// Objects nobody described, or whose description says something new.
    unknown: AtomicU64,
    /// Draws and dispatches left out because their pipeline was not there yet, and because there never will be one.
    pub(crate) late: AtomicU64,
    /// Those of them that may come late, left out because the frame's wait budget was spent.
    pub(crate) deferred: AtomicU64,
    /// Draws without their pattern because only the pipeline with it was not there yet.
    solid: AtomicU64,
    /// Draws in the world that waited for longer than that budget because they may not come late.
    kept: AtomicU64,
    pub(crate) without: AtomicU64,
    waited_us: AtomicU64,
    /// Those that came among what is made next because the engine had just created them ([`super::soon`]).
    soon: AtomicU64,
    /// Threads whose draw waits now.
    standing: AtomicU64,
}

impl Program {
    /// Its programs' hashes: compute, vertex, pixel.
    pub(super) fn hashes(&self) -> [Option<u64>; 3] {
        [self.of.compute, self.of.vertex, self.of.pixel]
    }

    /// Its mesh program's hash.
    pub(super) fn mesh(&self) -> Option<u64> {
        self.of.mesh
    }

    /// Whether that is its pipeline as it is drawn as a rule.
    pub(super) fn is_usual(&self, made: &Made) -> bool {
        std::ptr::eq(&*self.whole, made)
    }

    /// Its programs' hashes, for people.
    pub(crate) fn names(&self) -> String {
        let of = &self.of;
        let mut names: Vec<String> = Vec::new();
        for (stage, hash) in [("cs", of.compute), ("ms", of.mesh), ("vs", of.vertex), ("ps", of.pixel)] {
            names.extend(hash.map(|h| format!("{stage}={h:016x}")));
        }
        names.join(" ")
    }
}

impl Programs {
    pub(crate) fn new(pipelines: Pipelines, describe: Describe, wait: Duration) -> Programs {
        Self::with_cache(pipelines, describe, wait, super::pipelines::cache_opt())
    }

    fn with_cache(pipelines: Pipelines, describe: Describe, wait: Duration, optimized: bool) -> Programs {
        let by_object = object_sets(if optimized { 1 << SET_BITS } else { 1 });
        Programs { pipelines, describe, by_object, seconds: Map::default(), wait, wait_budget: WaitBudget::new(None), solid: false, drawn: None, counts: Counts::default(), failed: Mutex::default() }
    }

    /// Sets the shared per-frame wait budget for what may come late (`None`: that waits up to `wait`, too).
    pub(crate) fn with_wait_budget(mut self, limit: Option<Duration>) -> Programs {
        self.wait_budget = WaitBudget::new(limit);
        self
    }

    /// What fades in or out leaves pixels out by a pattern, which is a pipeline of its own. With `solid` it is drawn whole for the frames that one takes,
    /// instead of waiting for it. (As in LarpSandwich Native, and in Classic.)
    pub(crate) fn whole_at_first(self, solid: bool) -> Programs {
        Programs { solid, ..self }
    }

    /// Writes down from now on what is drawn with.
    pub(crate) fn noted_in(self, drawn: Option<Drawn>) -> Programs {
        Programs { drawn, ..self }
    }

    /// Has these compute programs in these forms besides, by hash and form: they are made from here on.
    pub(crate) fn with_seconds(mut self, all: &[(u64, u8)]) -> Programs {
        self.seconds = all
            .iter()
            .map(|&(hash, form)| {
                let of = Pipeline::compute(hash, form);
                let made = self.pipelines.prepare(&of, false);
                ((hash, form), (of, made))
            })
            .collect();
        self
    }

    /// The pipeline of one of those, if it is there now. (Nobody waits for it: there is the usual form.)
    pub(super) fn second(&self, hash: u64, form: u8) -> Option<&Arc<Made>> {
        let (of, made) = self.seconds.get(&(hash, form))?;
        if self.pipelines.want(made) {
            return Some(made);
        }
        match made.failed() {
            Some(why) => self.say(why),
            // (It may have gone because nobody wanted it for long.)
            None => self.pipelines.request_again(made, of, false),
        }
        None
    }

    /// The pipeline of a draw with the title's own programs where the usual ones are ours, if it is there now ([`super::recorder::prove`]).
    pub(super) fn titles(&self, p: &Program) -> Option<Arc<Made>> {
        let made = self.pipelines.get(&Pipeline { form: super::pack::TITLES, ..p.of.clone() }, false);
        if let Some(why) = made.failed() {
            self.say(why);
        }
        self.pipelines.want(&made).then_some(made)
    }

    /// Makes what was drawn with in earlier runs, the first of `before` first, and leaves room for what is new. (Behind what a draw waits for.)
    /// `there`: so many were asked for this way already. Returned: how many are now.
    pub(crate) fn ahead(&self, before: &[Wanted], there: usize) -> usize {
        // The first list is in order of last use. often_split filters the following
        // lists against it before start takes their prefixes by the returned count.
        if there == 0 {
            let scan = super::ahead::StateScan::for_device(&self.pipelines);
            scan.begin_preload();
            if scan == super::ahead::StateScan::Listed {
                let mut first = scan.first_shadow();
                let states: Vec<_> = before.iter().filter(|of| first(of)).collect();
                let room = preload_room(self.pipelines.most(), there, before.len(), states.len());
                return self.ask_ahead(states.into_iter(), there, room);
            }
        }
        let room = preload_room(self.pipelines.most(), there, before.len(), before.len());
        self.ask_ahead(before.iter(), there, room)
    }

    fn ask_ahead<'a>(&self, before: impl ExactSizeIterator<Item = &'a Wanted>, there: usize, room: usize) -> usize {
        let mut asked = 0;
        let all = before.len().min(room);
        for (of, quad) in before.take(room) {
            super::preload::will_come(all - asked);
            // (What the least room holds comes in any case, the rest only as long as the PC has the memory.)
            if there + asked >= KEPT * 3 / 4 && asked.is_multiple_of(32) && !self.memory_for_more() {
                break;
            }
            drop(self.pipelines.prepare(of, *quad));
            asked += 1;
        }
        super::preload::will_come(0);
        there + asked
    }

    /// Waits until most of what was asked for is made, so that its memory counts, and says whether enough RAM and commit are left. If physical RAM
    /// is short before the world is drawn and trimming is enabled, what the driver has of its own files in memory goes back first: it reads them
    /// whole, gigabytes, and looks into little of it. (Not on a thread of a frame's.)
    fn memory_for_more(&self) -> bool {
        use super::pipelines::ROOMY;
        use super::prepare::Headroom;
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        let until = |waiting: u64| {
            let began = Instant::now();
            while self.pipelines.stats().waiting > waiting && began.elapsed() < Duration::from_secs(60) {
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        until(32);
        let free = Headroom::now();
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(now) = free
            && now.ram < ROOMY
            && !super::frames::world_drawn()
            && crate::system::trim::enabled()
            && last.is_none_or(|at| at.elapsed() > Duration::from_secs(20))
        {
            until(0);
            let mapped = crate::system::trim::the_drivers();
            *last = Some(Instant::now());
            let after = Headroom::now();
            tracing::info!(
                "PC renderer: {} MiB of memory ({} MiB commit) were free: the driver's files ({} MiB of them open) went back to Windows, now {} MiB ({} MiB commit) are",
                now.ram >> 20,
                now.commit >> 20,
                mapped >> 20,
                after.map_or(0, |h| h.ram) >> 20,
                after.map_or(0, |h| h.commit) >> 20,
            );
            return has_headroom(after);
        }
        has_headroom(free)
    }

    /// Whether the forms that fade are made ahead as well: not on a PC of the smallest kind, though more may stay there now ([`super::pipelines::roomier`]).
    fn fades_ahead(&self) -> bool {
        self.pipelines.most() > KEPT && !small_pc()
    }

    /// The engine has just created what no list knows, or during play what one does (`listed`; [`super::met`]): made now, not when a draw stands still for it.
    pub(crate) fn soon(&self, of: &Pipeline, listed: bool) {
        let fades = self.fades_ahead() && may_fade(of);
        // (Not behind the thousands a start makes ahead: it is drawn with in the next frames, and takes up to half a second. What no list knows is not on
        // disk either, so it goes before what one does. Of two that go to the front the last is the first.)
        if super::soon::on() {
            for quad in [!listed, listed] {
                if (!quad || fades) && self.pipelines.prepare_soon(of, quad, !listed) {
                    self.counts.soon.fetch_add(1, Relaxed);
                }
            }
        } else {
            if fades {
                drop(self.pipelines.prepare_next(of, true));
            }
            drop(self.pipelines.prepare_next(of, false));
        }
        if listed {
            return;
        }
        let named = [("compute", of.compute), ("mesh", of.mesh), ("vertex", of.vertex), ("pixel", of.pixel)];
        let named: Vec<_> = named.iter().filter_map(|(stage, hash)| hash.map(|h| format!("{stage} {h:016x}"))).collect();
        tracing::info!("PC renderer: a pipeline no list has is made as soon as it was created: {}", named.join(" with "));
    }

    /// Compiles those of `all` that are not kept on disk yet, on as many threads as there are, and returns when they are there: how many that were. The
    /// engine wants its compute programs one after the other while it enters the world, and stands still for each: with nothing prepared before play
    /// that took minutes, three seconds for each large one, on one thread.
    pub(crate) fn at_once(&self, all: &[Pipeline]) -> usize {
        let missing = |of: &&Pipeline| self.pipelines.missing(of, false).is_ok_and(|(m, _)| !matches!(m, Missing::Nothing | Missing::Never));
        let mut some: Vec<&Pipeline> = all.iter().filter(missing).collect();
        if some.is_empty() {
            return 0;
        }
        // (The largest first, or the last of them would keep everybody waiting for one thread.)
        some.sort_by_cached_key(|of| std::cmp::Reverse(self.pipelines.work(of)));
        self.pipelines.hurry(true);
        let made: Vec<_> = some.iter().map(|of| self.pipelines.prepare(of, false)).collect();
        made.iter().for_each(|m| _ = m.wait(Duration::from_secs(600)));
        self.pipelines.hurry(false);
        made.len()
    }

    /// Has the driver compile what is in this PC's own list ([`super::met`]) and not kept yet: some pipelines more after each run. How many that were.
    pub(crate) fn keep(&self, all: &[Pipeline]) -> usize {
        all.iter().filter(|of| self.pipelines.keep(of, false) == Ok(true)).count()
    }

    /// A turn of the pipelines is over ([`Pipelines::turn`]). Now and then it is written down what was drawn with lately.
    ///
    /// # Safety
    /// As there.
    pub(crate) unsafe fn turn(&self, through: &dyn Fn(Instant) -> bool) {
        // SAFETY: the caller's.
        let now = unsafe { self.pipelines.turn(through) };
        if now.is_multiple_of(LATELY)
            && let Some(d) = &self.drawn
        {
            d.lately(&self.pipelines.wanted_since(now - LATELY));
        }
    }

    fn note(&self, of: &Pipeline, quad: bool, words: &[u8]) {
        if let Some(d) = &self.drawn {
            d.note(of, quad, words);
        }
    }

    /// What an API object of the engine's draws with. `None`: nobody knows it.
    pub(crate) fn of(&self, object: usize) -> Option<Arc<Program>> {
        self.described(object, (self.describe)(object)?)
    }

    fn described(&self, object: usize, words: Arc<[u8]>) -> Option<Arc<Program>> {
        let by_object = &self.by_object[object_set(object, self.by_object.len())].0;
        if let Some((w, p)) = by_object.read().unwrap_or_else(|e| e.into_inner()).get(&object)
            && Arc::ptr_eq(w, &words)
        {
            return p.clone();
        }
        let program = match created::pipeline(&words) {
            Ok(of) => {
                let whole = self.pipelines.get(&of, false);
                // What is drawn whole now fades sooner or later: its form for that is there by then, and nobody waits for it. (On a PC with memory enough:
                // there are two states of it then.)
                if self.fades_ahead() && may_fade(&of) {
                    let _ = self.pipelines.prepare(&of, true);
                }
                self.note(&of, false, &words);
                let (samples, sample_mask) = of.graphics.as_ref().map_or((1, 1), |g| (g.samples.Count.max(1), g.sample_mask));
                self.counts.objects.fetch_add(1, Relaxed);
                let light = light::part_of(&of);
                let role = super::recorder::estimate::role_of(&of);
                let late = light == 0 && role.is_none() && may_come_late(&of) && !self.pipelines.writes_beside(&of);
                let solid = may_be_whole(&of);
                let bias = of.graphics.as_ref().and_then(list_bias::of);
                Some(Arc::new(Program { light, bias, role, late, solid, of, words: words.clone(), whole, quad: OnceLock::new(), no_depth: OnceLock::new(), samples, sample_mask, left_out: AtomicBool::new(false) }))
            }
            Err(why) => {
                self.counts.unknown.fetch_add(1, Relaxed);
                self.say(&format!("a pipeline's description: {why}"));
                None
            }
        };
        by_object.write().unwrap_or_else(|e| e.into_inner()).insert(object, (words, program.clone()));
        program
    }

    /// D3D12 requires UNKNOWN when no DSV is bound. With no depth/stencil storage
    /// the title's tests and writes are inactive. Keep the original PSO for draws
    /// that bind the view again, including the read-only case.
    pub(super) fn for_targets<'a>(&self, p: &'a Program, depth: bool) -> &'a Program {
        if depth || p.of.graphics.as_ref().is_none_or(|g| g.depth_format == DXGI_FORMAT_UNKNOWN) {
            return p;
        }
        p.no_depth.get_or_init(|| {
            let of = without_depth(&p.of).unwrap_or_else(|| p.of.clone());
            Box::new(Program {
                whole: self.pipelines.get(&of, false), of, words: p.words.clone(), quad: OnceLock::new(),
                no_depth: OnceLock::new(), samples: p.samples, sample_mask: p.sample_mask, light: p.light, bias: p.bias, role: p.role,
                late: false, solid: false, left_out: AtomicBool::new(false),
            })
        })
    }

    /// The first use on a list always goes through want(), including after eviction.
    /// A PSO already used by this very list is protected by the same lifetime as
    /// that first use. Recheck the published state once, without changing its age.
    /// `once`: the engine draws this one time and keeps it, or it is a dispatch: never left out, never without its pattern.
    pub(super) fn on_list<'a>(&self, p: &'a Program, quad: bool, previous: usize, once: bool) -> Option<(&'a Arc<Made>, Option<usize>)> {
        use windows::core::Interface;
        if previous != 0 && super::hooks::opt2()
            && let Some(made) = if quad { p.quad.get() } else { Some(&p.whole) }
            && Arc::as_ptr(made) as usize == previous
            && !light::left_out(p.light)
            && let Some(state) = made.state()
        {
            return Some((made, Some(state.as_raw() as usize)));
        }
        self.ready_for(p, quad, once).map(|made| (made, None))
    }

    /// The pipeline to draw with, waited for in full.
    #[cfg(test)]
    pub(crate) fn ready<'a>(&self, p: &'a Program, quad: bool) -> Option<&'a Arc<Made>> {
        self.ready_for(p, quad, true)
    }

    /// The pipeline to draw with now. `None`: not yet, or never (counted), or the player wants none of it. `once`: see [`Self::on_list`].
    fn ready_for<'a>(&self, p: &'a Program, quad: bool, once: bool) -> Option<&'a Arc<Made>> {
        self.ready_at(p, quad, once, super::frames::now(), super::frames::world_drawn())
    }

    fn ready_at<'a>(&self, p: &'a Program, quad: bool, once: bool, frame: u64, world_drawn: bool) -> Option<&'a Arc<Made>> {
        if light::left_out(p.light) {
            return None;
        }
        let with_mask = || {
            self.note(&p.of, true, &p.words);
            self.pipelines.get(&p.of, true)
        };
        let made = if quad { p.quad.get_or_init(with_mask) } else { &p.whole };
        if self.pipelines.want(made) {
            if p.late && p.left_out.load(Relaxed) {
                p.left_out.store(false, Relaxed);
            }
            return Some(made);
        }
        if let Some(why) = made.failed() {
            self.counts.without.fetch_add(1, Relaxed);
            self.say(why);
            return None;
        }
        // (It may only have been asked for ahead of its time, or its state went because nobody wanted it for long: now it is wanted.)
        self.pipelines.request_again(made, &p.of, quad);
        if quad && self.solid && p.solid && !once && self.pipelines.want(&p.whole) {
            self.counts.solid.fetch_add(1, Relaxed);
            return Some(&p.whole);
        }
        let in_world = !made.is_compute() && world_drawn && self.wait_budget.limit().is_some();
        let budgeted = should_budget_wait(p.late, once, world_drawn, self.wait_budget.limit().is_some());
        if !budgeted && !self.wait.is_zero() {
            self.pipelines.waited_for(made);
        }
        let began = Instant::now();
        self.counts.standing.fetch_add(1, Relaxed);
        let there = if self.wait.is_zero() || (budgeted && p.left_out.load(Relaxed)) {
            false
        } else if budgeted {
            self.wait_budget.take(frame, |left| made.comes(left.min(self.wait))).unwrap_or(false)
        } else {
            made.comes(self.wait)
        };
        self.counts.standing.fetch_sub(1, Relaxed);
        self.counts.waited_us.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        slow::spent(On::Programs, began.elapsed());
        if in_world && !budgeted {
            self.kept_waiting(p, frame, began.elapsed(), there);
        }
        if !there {
            if let Some(of) = made.stuck() {
                self.say(&format!("{of}: the driver has been compiling it for more than half a minute; what it draws is left out until it is there"));
            } else if let Some(why) = made.failed() {
                // (Whoever asks only once would else never hear why.)
                self.say(why);
            } else if budgeted {
                p.left_out.store(true, Relaxed);
                let n = self.counts.deferred.fetch_add(1, Relaxed);
                if n < 16 {
                    tracing::info!(
                        frame,
                        deferred = n + 1,
                        budget_ms = self.wait_budget.limit().map_or(0, |d| d.as_millis() as u64),
                        programs = %p.names(),
                        "PC renderer: deferred graphics draw while pipeline compiles on worker"
                    );
                }
            }
            self.counts.late.fetch_add(1, Relaxed);
        }
        there.then_some(made)
    }

    /// A draw that may not come late waited for longer than one that may would have.
    #[cold]
    fn kept_waiting(&self, p: &Program, frame: u64, waited: Duration, there: bool) {
        if self.wait_budget.limit().is_none_or(|limit| waited <= limit) {
            return;
        }
        let n = self.counts.kept.fetch_add(1, Relaxed);
        if n < 16 {
            tracing::info!(
                frame,
                kept = n + 1,
                waited_ms = waited.as_millis() as u64,
                there,
                programs = %p.names(),
                "PC renderer: a draw that may not come late waited for its pipeline"
            );
        }
    }

    fn say(&self, why: &str) {
        let mut f = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        if f.len() < 40 && !f.iter().any(|w| w == why) {
            tracing::warn!(why, "PC renderer: a pipeline that will not draw");
            f.push(why.to_owned());
        }
    }

    pub(crate) fn waiting(&self) -> u64 {
        self.pipelines.stats().waiting
    }

    /// F9 subtracts those being made from the outstanding count to get the queue.
    pub(super) fn pipelines_are(&self) -> [u64; 3] {
        self.pipelines.stats().for_panel()
    }

    /// How draws wait, for the player ([`crate::panels::building`]).
    pub(super) fn waits(&self) -> crate::panels::building::Counts {
        let s = self.pipelines.stats();
        let [standing, waited] = [&self.counts.standing, &self.counts.waited_us].map(|n| n.load(Relaxed));
        crate::panels::building::Counts { standing, waited, compiled: s.made.saturating_sub(s.from_disk), loaded: s.from_disk }
    }

    /// Draws left out until their pipeline was there, and pipelines made.
    pub(super) fn late(&self) -> u64 {
        self.counts.late.load(Relaxed)
    }

    pub(super) fn made(&self) -> u64 {
        self.pipelines.stats().made
    }

    pub(crate) fn line(&self) -> String {
        let (c, s) = (&self.counts, self.pipelines.stats());
        let n = |v: &AtomicU64| v.load(Relaxed);
        let soon = if super::soon::on() { format!("{} asked for as soon as they were created; ", n(&c.soon)) } else { String::new() };
        format!(
            "pipelines: {} objects of the engine's ({} not understood), {} made in {:.0} ms of threads (longest {:.0} ms), {} of them from disk in {:.0} ms, {} gone again ({} \
             may stay), {} waiting, {} failed; \
             {} draws left out until theirs is there ({} deferred by wait budget), {} drawn whole until their pattern was there, {} for good; waited {} ms; {} waited past the budget (may not come late); {} root signatures; {}; {} drawn with so far, in all runs; {} begun ahead and then waited for; {soon}{}; {}",
            n(&c.objects),
            n(&c.unknown),
            s.made,
            s.milliseconds,
            s.longest_milliseconds,
            s.from_disk,
            s.from_disk_milliseconds,
            s.gone,
            self.pipelines.most(),
            s.waiting,
            s.failed,
            n(&c.late),
            n(&c.deferred),
            n(&c.solid),
            n(&c.without),
            n(&c.waited_us) / 1000,
            n(&c.kept),
            s.signatures,
            self.pipelines.kept(),
            self.drawn.as_ref().map_or(0, Drawn::len),
            s.raised,
            self.pipelines.shortage(),
            super::meshtrim::line(),
        )
    }
}

/// Minimum free Windows commit required alongside [`super::pipelines::ROOMY`] RAM before preloading more pipelines.
const ROOMY_COMMIT: u64 = 4 << 30;

/// Keep the usual quarter for new draws and speculative requests. If sharing makes
/// the complete local draw history fit, let it finish, still subject to headroom.
fn preload_room(most: usize, there: usize, descriptions: usize, states: usize) -> usize {
    if there == 0 && states < descriptions && states <= most {
        return states;
    }
    (most - most.div_ceil(4)).saturating_sub(there)
}

#[test]
fn only_a_complete_shared_draw_history_can_use_the_reserve() {
    assert_eq!(preload_room(4096, 0, 4550, 3808), 3808);
    assert_eq!(preload_room(4096, 3808, 300, 300), 0);
    assert_eq!(preload_room(4096, 0, 4550, 4550), 3072);
    assert_eq!(preload_room(4096, 0, 4550, 4097), 3072);
    assert_eq!(preload_room(4096, 0, 4550, 4096), 4096);
    assert_eq!(preload_room(4096, 30, 4550, 3808), 3042);
    assert_eq!(preload_room(0, 0, 1, 1), 0);
}

fn has_headroom(free: Option<super::prepare::Headroom>) -> bool {
    free.is_some_and(|f| f.ram >= super::pipelines::ROOMY && f.commit >= ROOMY_COMMIT)
}

#[test]
fn state_scan_counts_the_same_states_as_the_pipeline_cache() {
    use super::bindings::tests::{Data, VERTEX};
    use super::pack::tests::pack;
    use super::pipelines::tests::compiled;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_D32_FLOAT;

    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    let Some(code) = compiled("vs_6_0", "float4 main() : SV_Position { return float4(0,0,0,1); }") else { return };
    let pack = pack("state-scan", &[(99, 1, 0, Data::of(VERTEX).written(), code)]);
    let pipelines = Pipelines::new(&gpu.device, Arc::new(pack), 0).unwrap();
    let before: Vec<_> = [0.5, 0.0, 0.25, 0.125].map(|clamp| {
        let mut g = created::plain();
        g.depth_format = DXGI_FORMAT_D32_FLOAT;
        g.rasterizer.DepthBiasClamp = clamp;
        (Pipeline { compute: None, mesh: None, vertex: Some(99), pixel: None, graphics: Some(g), form: 0 }, false)
    }).into();
    let states: std::collections::HashSet<_> = before.iter().map(|(p, q)| Arc::as_ptr(&pipelines.prepare(p, *q))).collect();
    let programs = Programs::new(pipelines, Box::new(|_| None), Duration::ZERO);
    let now = programs.ahead(&before, 0);
    assert_eq!(now, if state_scan() { states.len() } else { before.len() });
    eprintln!("{} descriptions, {} physical states, {now} charged", before.len(), states.len());
}

#[test]
fn more_pipelines_need_both_ram_and_commit_headroom() {
    use super::pipelines::ROOMY;
    use super::prepare::Headroom;
    assert!(!has_headroom(None));
    assert!(!has_headroom(Some(Headroom { ram: ROOMY - 1, commit: ROOMY_COMMIT })));
    assert!(!has_headroom(Some(Headroom { ram: ROOMY, commit: ROOMY_COMMIT - 1 })));
    assert!(has_headroom(Some(Headroom { ram: ROOMY, commit: ROOMY_COMMIT })));
}

#[test]
fn recorder_sets_preserve_the_shard_mapping_and_rollback() {
    let rc3 = Recent::new(true, false);
    let fast = Recent::new(true, true);
    assert_eq!(Recent::new(false, true).sets.len(), 1);
    assert_eq!(rc3.sets.len(), 8);
    assert_eq!(fast.sets.len(), 32);
    for i in 0..4096 {
        let address = i * 160usize;
        let shard = address.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (usize::BITS - SET_BITS);
        assert_eq!(object_set(address, 1), 0);
        assert_eq!(object_set(address, rc3.sets.len()), shard);
        assert_eq!(object_set(address, fast.sets.len()) >> 2, shard);
    }
    let expected = match (super::pipelines::cache_opt(), super::dlss_inputs::says("LARP_PC_PSO_FAST_OPT")) {
        (false, _) => 1,
        (true, false) => 8,
        (true, true) => 32,
    };
    assert_eq!(Recent::default().sets.len(), expected);
}

#[test]
fn recent_programs_promote_hits_and_revalidate_recycled_addresses() {
    use super::bindings::tests::{COMPUTE, Data};
    use super::pack::tests::pack;
    use super::pipelines::tests::compiled;

    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    let Some(code) = compiled("cs_6_0", "[numthreads(1,1,1)] void main() {}") else { return };
    let pack = pack("recent-programs", &[(17, 3, 0, Data::of(COMPUTE).written(), code)]);
    let words = || -> Arc<[u8]> { [&[1, 5][..], &17u64.to_le_bytes(), &[1]].concat().into() };
    let descriptions = Arc::new(RwLock::new((0..9).map(|_| words()).collect::<Vec<_>>()));
    let source = descriptions.clone();
    let asked = Arc::new(AtomicU64::new(0));
    let asks = asked.clone();
    let programs = Programs::new(
        Pipelines::new(&gpu.device, Arc::new(pack), 1).unwrap(),
        Box::new(move |i| {
            asks.fetch_add(1, Relaxed);
            source.read().unwrap().get(i).cloned()
        }),
        Duration::from_secs(20),
    );
    let mut recent = Recent::new(false, true);
    let first = recent.get_at(&programs, 0, 5).unwrap().clone();
    for i in 1..8 {
        recent.get_at(&programs, i, 5).unwrap();
    }
    assert!(Arc::ptr_eq(&first, recent.get_at(&programs, 0, 5).unwrap()));
    recent.get_at(&programs, 8, 5).unwrap();
    assert_eq!(recent.sets[0].each_ref().map(|s| s.as_ref().unwrap().object), [8, 0, 7, 6, 5, 4, 3, 2]);
    // Nothing was freed: the nine were looked at once each, and a hit does not ask again.
    assert!(Arc::ptr_eq(&first, recent.get_at(&programs, 0, 5).unwrap()));
    assert_eq!(asked.load(Relaxed), 9);
    // Something else was freed: each is looked at once more, where it stands, and is the same.
    for _ in 0..3 {
        assert!(Arc::ptr_eq(&first, recent.get_at(&programs, 0, 6).unwrap()));
    }
    assert_eq!(asked.load(Relaxed), 10);
    // All nine fit across sets. Even after another object is freed, only
    // the first access to each address has to revalidate its description.
    let mut wide = Recent::new(true, false);
    for generation in [5, 6] {
        let before = asked.load(Relaxed);
        for _ in 0..3 {
            for i in 0..9 {
                wide.get_at(&programs, i, generation).unwrap();
            }
        }
        assert_eq!(asked.load(Relaxed) - before, 9);
    }
    // Recycle the most recent address, without an intervening lookup.
    descriptions.write().unwrap()[0] = words();
    let replaced = recent.get_at(&programs, 0, 7).unwrap().clone();
    assert!(!Arc::ptr_eq(&first, &replaced));
    assert!(Arc::ptr_eq(&replaced, wide.get_at(&programs, 0, 7).unwrap()));
    assert_eq!(recent.sets[0].each_ref().map(|s| s.as_ref().unwrap().object), [0, 8, 7, 6, 5, 4, 3, 2]);
    assert!(Arc::ptr_eq(&replaced, &programs.of(0).unwrap()), "as without the recent ones");
    // One that is gone, with nothing in its place, is not drawn with.
    descriptions.write().unwrap().truncate(8);
    assert!(recent.get_at(&programs, 8, 8).is_none());
    assert!(wide.get_at(&programs, 8, 8).is_none());
    // Freeing an object of the engine's is what has them looked at again.
    recent.get(&programs, 0).unwrap();
    let before = asked.load(Relaxed);
    objects::tests::free_one();
    recent.get(&programs, 0).unwrap();
    assert_eq!(asked.load(Relaxed), before + 1);
    let replaced = &replaced;
    let (made, checked) = programs.on_list(replaced, false, 0, true).unwrap();
    assert_eq!(checked, None);
    let (_, rechecked) = programs.on_list(replaced, false, Arc::as_ptr(made) as usize, true).unwrap();
    assert_eq!(rechecked.is_some(), super::hooks::opt2());

    // A long cycle used to miss every time. Each new generation must still
    // revalidate every address, even if nothing was evicted locally.
    let mut fast = Recent::new(true, true);
    descriptions.write().unwrap().resize_with(128, words);
    for generation in [10, 11] {
        let before = asked.load(Relaxed);
        for _ in 0..3 {
            for i in 0..128 {
                fast.get_at(&programs, i, generation).unwrap();
            }
        }
        assert_eq!(asked.load(Relaxed) - before, 128);
    }
    let old = fast.get_at(&programs, 127, 11).unwrap().clone();
    descriptions.write().unwrap()[127] = words();
    let new = fast.get_at(&programs, 127, 12).unwrap();
    assert!(!Arc::ptr_eq(&old, new));
    assert!(Arc::ptr_eq(new, &programs.of(127).unwrap()));
    descriptions.write().unwrap().pop();
    assert!(fast.get_at(&programs, 127, 13).is_none());
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Time the recorder's program switch, readiness check and state/signature
/// lookup. No compilation, command submission or thread creation in the timer.
#[test]
#[ignore = "eight-worker lookup microbenchmark, run with optimized tequila-pc and --nocapture"]
fn recording_lookup_benchmark() {
    use std::hint::black_box;
    use std::sync::Barrier;
    use super::bindings::tests::{COMPUTE, Data};
    use super::pack::tests::pack;
    use super::pipelines::tests::compiled;
    use windows::core::Interface;

    const THREADS: usize = 8;
    const LOOKUPS: usize = 200_000;
    const STRIDE: usize = 160;
    let gpu = super::testgpu::Gpu::get().expect("benchmark requires D3D12");
    let code = compiled("cs_6_0", "[numthreads(1,1,1)] void main() {}").expect("benchmark requires DXC");
    let shaders: Vec<_> = (1..=128u64).map(|id| (id, 3, 0, Data::of(COMPUTE).written(), code.clone())).collect();
    let pack = Arc::new(pack("program-lookup-bench", &shaders));
    let words: Vec<Arc<[u8]>> = shaders.iter().map(|(id, ..)| [&[1, 5][..], &id.to_le_bytes(), &[1]].concat().into()).collect();
    let caches = [false, true].map(|optimized| {
        let words = words.clone();
        let programs = Programs::with_cache(
            Pipelines::new(&gpu.device, pack.clone(), 1).unwrap(),
            Box::new(move |address| words.get(address / STRIDE - 1).cloned()),
            Duration::from_secs(20),
            optimized,
        );
        for i in 1..=shaders.len() {
            let program = programs.of(i * STRIDE).unwrap();
            assert_eq!(program.of.compute, Some(i as u64));
            programs.ready(&program, false).unwrap();
        }
        programs
    });

    let measure = |optimized: bool, fast: bool, objects: usize, churn: bool| {
        let start = Barrier::new(THREADS);
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..THREADS).map(|worker| {
                let (programs, start) = (&caches[usize::from(optimized)], &start);
                scope.spawn(move || {
                    let mut recent = Recent::new(optimized, fast);
                    let mut held = None;
                    let mut previous = 0;
                    let mut lookup = |i: usize| {
                        // Also exercise short runs of draws and unrelated object frees.
                        let index = if churn { i / 4 } else { i };
                        let object = black_box((1 + (worker + index) % objects) * STRIDE);
                        let hit = if churn {
                            recent.get_at(programs, object, (i / 256) as u64)
                        } else {
                            recent.get(programs, object)
                        }.unwrap();
                        // As in Recorder::program_of, hold a new Arc only on a switch.
                        if held.as_ref().is_none_or(|p| !Arc::ptr_eq(p, hit)) {
                            held = Some(hit.clone());
                        }
                        let (made, checked) = programs.on_list(held.as_ref().unwrap(), false, previous, true).unwrap();
                        previous = Arc::as_ptr(made) as usize;
                        let state = checked.unwrap_or_else(|| made.state().unwrap().as_raw() as usize);
                        black_box((state, made.signature.as_ref().unwrap().as_raw()));
                    };
                    let warmup = if churn { 4 * objects } else { objects };
                    (0..warmup).for_each(&mut lookup);
                    start.wait();
                    let began = Instant::now();
                    (0..LOOKUPS).for_each(lookup);
                    began.elapsed()
                })
            }).collect();
            workers.into_iter().map(|worker| worker.join().unwrap()).max().unwrap()
        })
    };
    for (objects, churn) in [(1, false), (8, false), (32, false), (64, false), (128, false), (128, true)] {
        let mut samples = [Vec::new(), Vec::new(), Vec::new()];
        for round in 0..7 {
            for offset in 0..3 {
                let mode = (round + offset) % 3;
                samples[mode].push(measure(mode != 0, mode == 2, objects, churn));
            }
        }
        let [single, rc3, fast] = samples.map(|mut times| {
            times.sort_unstable();
            times[times.len() / 2].as_secs_f64() * 1e9 / (THREADS * LOOKUPS) as f64
        });
        println!("{THREADS} workers, working set {objects}, churn={churn}: single {single:.2}, RC3 {rc3:.2}, fast {fast:.2} ns/lookup (aggregate), {:.2}x vs RC3", rc3 / fast);
    }
}

#[test]
fn pipeline_wait_budget_parses_defaults_zero_and_numbers() {
    let default = Some(Duration::from_millis(DEFAULT_PIPELINE_WAIT_MS));
    assert_eq!(pipeline_wait_budget_of(None), default);
    assert_eq!(pipeline_wait_budget_of(Some("")), default);
    assert_eq!(pipeline_wait_budget_of(Some("   ")), default);
    assert_eq!(pipeline_wait_budget_of(Some("invalid")), default);
    for off in ["0", " 0 ", "off", "OFF", "false", "no"] {
        assert_eq!(pipeline_wait_budget_of(Some(off)), None, "{off:?}");
    }
    assert_eq!(pipeline_wait_budget_of(Some("12")), Some(Duration::from_millis(12)));
    assert_eq!(pipeline_wait_budget_of(Some(" 4 ")), Some(Duration::from_millis(4)));
}

#[test]
fn only_what_may_come_late_has_a_bounded_wait() {
    assert!(should_budget_wait(true, false, true, true));
    assert!(!should_budget_wait(false, false, true, true), "depth, shadows, surfaces, whole pictures and compute wait in full");
    assert!(!should_budget_wait(true, true, true, true), "what the engine draws once would be missing for good");
    assert!(!should_budget_wait(true, false, false, true), "pre-world startup draws must wait in full");
    assert!(!should_budget_wait(true, false, true, false), "LARP_PIPELINE_WAIT_MS=0 disables the budget");
}

/// Glass over the world, changed.
#[cfg(test)]
fn over_the_world(change: &dyn Fn(&mut super::desc::Graphics)) -> Pipeline {
    let mut g = created::plain();
    (g.depth.DepthWriteMask, g.depth.DepthFunc, g.depth_format) = (D3D12_DEPTH_WRITE_MASK_ZERO, D3D12_COMPARISON_FUNC_GREATER_EQUAL, DXGI_FORMAT_D32_FLOAT_S8X24_UINT);
    (g.targets.NumRenderTargets, g.topology) = (1, D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE.0);
    let first = &mut g.blend.RenderTarget[0];
    (first.BlendEnable, first.SrcBlend, first.DestBlend) = (true.into(), D3D12_BLEND_ONE, D3D12_BLEND_SRC1_COLOR);
    change(&mut g);
    Pipeline { compute: None, mesh: Some(1), vertex: None, pixel: Some(2), graphics: Some(g), form: 0 }
}

#[test]
fn only_what_lies_over_the_world_may_come_late() {
    use super::desc::Graphics;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_D16_UNORM;
    fn marks(g: &mut Graphics, mask: u8) {
        (g.depth.StencilEnable, g.depth.StencilWriteMask, g.depth.FrontFace.StencilPassOp) = (true.into(), mask, D3D12_STENCIL_OP_REPLACE);
    }
    let yes: [(&str, &dyn Fn(&mut Graphics)); 4] = [
        ("glass", &|_| {}),
        ("particles", &|g| (g.blend.RenderTarget[0].SrcBlend, g.blend.RenderTarget[0].DestBlend) = (D3D12_BLEND_SRC_ALPHA, D3D12_BLEND_INV_SRC_ALPHA)),
        ("what only tests the stencil", &|g| g.depth.StencilEnable = true.into()),
        ("what may write no bit of the stencil", &|g| marks(g, 0)),
    ];
    for (what, change) in yes {
        assert!(may_come_late(&over_the_world(change)), "{what}");
    }
    let not: [(&str, &dyn Fn(&mut Graphics)); 11] = [
        ("what writes its depth", &|g| g.depth.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ALL),
        ("what is painted without a depth", &|g| g.depth.DepthEnable = false.into()),
        ("what is tested for the same depth", &|g| g.depth.DepthFunc = D3D12_COMPARISON_FUNC_EQUAL),
        ("light", &|g| g.blend.RenderTarget[0].DestBlend = D3D12_BLEND_ONE),
        ("what covers what is behind it", &|g| g.blend.RenderTarget[0].DestBlend = D3D12_BLEND_ZERO),
        ("a surface", &|g| g.blend.RenderTarget[0].BlendEnable = false.into()),
        ("the greater of two", &|g| g.blend.RenderTarget[0].BlendOp = D3D12_BLEND_OP_MAX),
        ("a whole picture", &|g| g.topology = TOPOLOGY_RECTANGLES),
        ("shadows", &|g| g.targets.NumRenderTargets = 0),
        ("a small picture that is kept", &|g| g.depth_format = DXGI_FORMAT_D16_UNORM),
        ("what leaves a mark in the stencil", &|g| marks(g, 0xff)),
    ];
    for (what, change) in not {
        assert!(!may_come_late(&over_the_world(change)), "{what}");
    }
    assert!(!may_come_late(&Pipeline { pixel: None, ..over_the_world(&|_| {}) }), "depth alone");
    assert!(!may_come_late(&Pipeline::compute(1, 0)));
    // Eyes of a portrait, and the reflections' sky: as glass by their state.
    for pixel in [0x0429_7025_d4d1_c7d2, 0xeab0_2da2_8f1c_99d9] {
        let of = Pipeline { pixel: Some(pixel), ..over_the_world(&|_| {}) };
        assert_eq!(may_come_late(&of), !super::no_drop_once::on(), "{pixel:016x}");
    }
}

#[test]
fn only_what_has_its_own_depth_may_be_whole_without_its_pattern() {
    use super::desc::Graphics;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
    let of = |change: &dyn Fn(&mut Graphics)| over_the_world(&|g| {
        g.targets.NumRenderTargets = 3;
        g.targets.RTFormats[..3].copy_from_slice(&[29, 28, 34].map(DXGI_FORMAT));
        change(g);
    });
    let surface = |g: &mut Graphics, how| {
        (g.depth.DepthWriteMask, g.depth.DepthFunc) = (D3D12_DEPTH_WRITE_MASK_ALL, how);
        g.blend.RenderTarget[0].BlendEnable = false.into();
    };
    assert!(may_be_whole(&of(&|_| {})), "what lies over the world");
    assert!(may_be_whole(&of(&|g| surface(g, D3D12_COMPARISON_FUNC_GREATER_EQUAL))) && may_be_whole(&of(&|g| surface(g, D3D12_COMPARISON_FUNC_GREATER))));
    assert!(!may_be_whole(&of(&|g| surface(g, D3D12_COMPARISON_FUNC_EQUAL))), "a pass before it had the pattern");
    assert!(!may_be_whole(&of(&|g| (g.depth.DepthFunc, g.blend.RenderTarget[0].BlendEnable) = (D3D12_COMPARISON_FUNC_EQUAL, false.into()))));
    assert!(!may_be_whole(&over_the_world(&|_| {})), "that never fades");
}

#[test]
fn wait_budget_shares_per_frame_refunds_unused_and_resets_next_frame() {
    let budget = WaitBudget::new(Some(Duration::from_millis(20)));
    let mut seen = Vec::new();
    // Frame 0 (must not collide with initial sentinel u64::MAX).
    let first = budget.take(0, |left| {
        seen.push(left);
        "fast"
    });
    assert_eq!(first, Some("fast"));
    assert_eq!(seen[0], Duration::from_millis(20));
    // Fast return refunded nearly all budget, so the next wait in the same frame still runs.
    let second = budget.take(0, |left| {
        seen.push(left);
        std::thread::sleep(left);
        "spent"
    });
    assert_eq!(second, Some("spent"));
    assert!(seen[1] > Duration::from_millis(10));
    // Budget is now exhausted for frame 0: returns None immediately.
    assert_eq!(budget.take(0, |_| panic!("must not wait with exhausted budget")), None);
    // Next frame resets the budget cleanly.
    let next = budget.take(1, |left| left);
    assert_eq!(next, Some(Duration::from_millis(20)));
}

#[test]
fn threads_that_wait_side_by_side_cost_the_frame_that_time_once() {
    let budget = WaitBudget::new(Some(Duration::from_secs(10)));
    let inside = AtomicU64::new(0);
    let began = Instant::now();
    let waits = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..2).map(|_| scope.spawn(|| budget.take(7, |_| {
            inside.fetch_add(1, Relaxed);
            let since = Instant::now();
            while inside.load(Relaxed) < 2 && since.elapsed() < Duration::from_secs(5) {
                std::thread::yield_now();
            }
            std::thread::sleep(Duration::from_millis(40));
        }))).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect::<Vec<_>>()
    });
    let all = began.elapsed();
    assert_eq!((waits, inside.load(Relaxed)), (vec![Some(()); 2], 2), "neither goes without a wait because the other has one");
    let state = budget.state.lock().unwrap();
    assert_eq!(state.waiting, 0);
    assert!(state.spent >= Duration::from_millis(40) && state.spent <= all, "{:?} of {all:?}", state.spent);
}

/// An object of the engine's that stands for `of`, with what is told of a description else.
#[cfg(test)]
fn by_hand(pipelines: &Pipelines, of: Pipeline, late: bool, solid: bool) -> Program {
    let whole = pipelines.get(&of, false);
    assert_eq!(whole.failed(), None);
    Program {
        of,
        words: vec![0u8; 4].into(),
        whole,
        quad: OnceLock::new(),
        no_depth: OnceLock::new(),
        samples: 1,
        sample_mask: 1,
        light: 0,
        bias: None,
        role: None,
        late,
        solid,
        left_out: AtomicBool::new(false),
    }
}

#[test]
fn ready_at_defers_only_what_may_come_late_when_the_budget_is_spent() {
    use super::bindings::tests::{Data, VERTEX};
    use super::created::plain as state;
    use super::pack::tests::pack;
    use super::pipelines::tests::compiled;

    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    let Some(code) = compiled("vs_6_0", "float4 main() : SV_Position { return float4(0,0,0,1); }") else { return };
    let pack = pack("wait-budget-defer", &[(99, 1, 0, Data::of(VERTEX).written(), code)]);
    // Zero worker threads: pipeline stays uncompiled until we finish it manually.
    let pipelines = Pipelines::new(&gpu.device, Arc::new(pack), 0).unwrap();
    let of = Pipeline { compute: None, mesh: None, vertex: Some(99), pixel: None, graphics: Some(state()), form: 0 };
    let [late, surface] = [true, false].map(|late| by_hand(&pipelines, of.clone(), late, false));
    let mut programs = Programs::new(pipelines, Box::new(|_| None), Duration::from_secs(10))
        .with_wait_budget(Some(Duration::from_millis(5)));
    let began = Instant::now();
    // A draw that may come late is left out after ~5 ms instead of blocking for 10 s.
    assert!(programs.ready_at(&late, false, false, 10, true).is_none());
    assert!(began.elapsed() < Duration::from_secs(2));
    // Once left out, no frame waits for it again until it is there: the next one's budget is not even asked for.
    assert!(programs.ready_at(&late, false, false, 11, true).is_none());
    assert_eq!(programs.wait_budget.state.lock().unwrap().frame, 10);
    assert_eq!(programs.counts.deferred.load(Relaxed), 2);
    assert_eq!(programs.counts.late.load(Relaxed), 2);
    // Any other waits in full though the budget is spent, and so does what the engine draws once, and all before the world is drawn.
    programs.wait = Duration::from_millis(30);
    for (program, once, world_drawn) in [(&surface, false, true), (&late, true, true), (&late, false, false)] {
        let began = Instant::now();
        assert!(programs.ready_at(program, false, once, 10, world_drawn).is_none());
        assert!(began.elapsed() >= Duration::from_millis(30));
    }
    assert_eq!(programs.counts.deferred.load(Relaxed), 2);
    assert_eq!(programs.counts.late.load(Relaxed), 5);
    // (Before the world is drawn that is no matter of the budget's.)
    assert_eq!(programs.counts.kept.load(Relaxed), 2);
    assert!(programs.line().contains("2 waited past the budget"), "{}", programs.line());
}

/// What fades is whole while its pattern's pipeline is made, and has the pattern from then on. Without that, or drawn once, it waits.
/// (After LarpSandwich Native's test.)
#[test]
fn what_fades_is_whole_until_its_pattern_is_there() {
    use super::bindings::tests::{Data, VERTEX};
    use super::pack::tests::pack;
    use super::pipelines::tests::compiled;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_D32_FLOAT;

    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    let Some(code) = compiled("vs_6_0", "float4 main() : SV_Position { return float4(0,0,0,1); }") else { return };
    let pack = Arc::new(pack("whole-at-first", &[(98, 1, 0, Data::of(VERTEX).written(), code)]));
    let mut state = created::plain();
    (state.depth_format, state.topology) = (DXGI_FORMAT_D32_FLOAT, D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE.0);
    let of = Pipeline { compute: None, mesh: None, vertex: Some(98), pixel: None, graphics: Some(state), form: 0 };
    // Asked for with the switch, of a program that may, not once: only then.
    for (on, may, once) in [(true, true, false), (false, true, false), (true, false, false), (true, true, true)] {
        let pipelines = Pipelines::new(&gpu.device, pack.clone(), 2).unwrap();
        let program = by_hand(&pipelines, of.clone(), false, may);
        let programs = Programs::new(pipelines, Box::new(|_| None), Duration::from_secs(20)).whole_at_first(on);
        let whole = programs.ready(&program, false).expect("waited for").clone();
        let first = programs.ready_at(&program, true, once, 10, true).expect("never left out");
        let solid = on && may && !once;
        assert_eq!(Arc::ptr_eq(first, &whole), solid, "{on} {may} {once}");
        assert_eq!(programs.counts.solid.load(Relaxed), u64::from(solid));
        let began = Instant::now();
        while Arc::ptr_eq(programs.ready_at(&program, true, once, 10, true).unwrap(), &whole) {
            assert!(began.elapsed() < Duration::from_secs(20), "whole for ever");
            std::thread::yield_now();
        }
        assert!(Arc::ptr_eq(programs.ready_at(&program, true, once, 10, true).unwrap(), program.quad.get().unwrap()));
    }
}
