//! Environment-variable feature flags for GPU CPU-overhead optimizations.
//! Every optimization defaults to ON; set `<FLAG>=0` or `<FLAG>=off` to
//! disable it for A/B testing without rebuilding.
//!
//! Five Wave 4 barrier/heap optimizations are additionally gated on frame
//! generation ([`set_fg_active`], [`fg_gated`]): `larp-more-better v0.6.3`
//! (GPL-3.0-or-later) found `LARP_HEAP_PASS_CLAIM`, `LARP_STORE_PROVENANCE`,
//! `LARP_DEEP_BARRIERS`, `LARP_COPY_BATCH_BARRIERS` and
//! `LARP_HOST_OFFLOCK_PREP` cause tree / barrier flicker under frame
//! generation and ships them default-off. Here they stay on while frame
//! generation is off (native 4K keeps its gains) and step back while it is
//! on, unless the user forces them with `=1` / `=0`.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

#[inline]
pub(crate) fn env_bool(cell: &OnceLock<bool>, var: &str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = flag_on(std::env::var_os(var).as_deref());
        tracing::info!(on, "perf: {label} ({var})");
        on
    })
}

/// Whether a flag's value leaves its optimization on: unset, or anything but
/// `0` / `off`. The value is trimmed first: `set LARP_UPLOAD_ARENA_SHARED=0 ` in a
/// `.cmd` keeps the space, and the switch must still turn the path off.
fn flag_on(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|v| v.to_str())
        .map(str::trim)
        .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"))
}

/// Texture events' upload arenas (`crate::texevents`): one thread makes the
/// next arena while the others wait for it, arenas made and not needed are
/// kept as spares, and the next is made in the background while the current
/// one is in use (`LARP_UPLOAD_ARENA_SHARED`, default on). Off: every
/// thread short of room makes an arena of its own and all but one are let go.
#[inline]
pub(crate) fn upload_arena_shared() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_UPLOAD_ARENA_SHARED", "shared texture upload arenas")
}

/// Heaps of placed buffers (`crate::heaps`): one thread at a time makes a
/// heap of a kind and the others short of room wait for it; upload heaps are
/// made ahead in the background when their room runs low
/// (`LARP_HEAP_GROW_ONE`, default on).
#[inline]
pub(crate) fn heap_grow_one() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_HEAP_GROW_ONE",
        "one heap creation per kind at a time, upload heaps ahead",
    )
}

/// Read-only title textures committed not resident and made resident by the
/// paging queue, the host queues waiting for it (`crate::residency`,
/// `LARP_ASYNC_RESIDENT`, default on).
#[inline]
pub(crate) fn async_resident() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_ASYNC_RESIDENT", "asynchronous residency of new read-only textures")
}

/// Refill spares in the background once a quarter of the arena is used.
#[inline]
pub(crate) fn upload_arena_ahead() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_UPLOAD_ARENA_AHEAD", "background texture upload arena refill")
}

/// Retain bounded upload capacity across bursts, subject to memory pressure.
#[inline]
pub(crate) fn upload_heap_retain() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_UPLOAD_HEAP_RETAIN", "bounded upload heap reserve")
}

/// Whether a default-ON flag is active (`0`/`off`/`false`/`no` disables).
#[allow(dead_code)]
pub(crate) fn flag_on_default_on(value: Option<&str>) -> bool {
    value.map(str::trim).is_none_or(|v| {
        v != "0"
            && !v.eq_ignore_ascii_case("off")
            && !v.eq_ignore_ascii_case("false")
            && !v.eq_ignore_ascii_case("no")
    })
}

/// Whether a default-OFF opt-in flag is explicitly enabled (`1`/`on`/`true`/`yes`).
#[allow(dead_code)]
fn flag_on_default_off(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|v| v.to_str())
        .map(str::trim)
        .is_some_and(|v| {
            v == "1"
                || v.eq_ignore_ascii_case("on")
                || v.eq_ignore_ascii_case("true")
                || v.eq_ignore_ascii_case("yes")
        })
}

#[allow(dead_code)]
#[inline]
pub(crate) fn env_bool_default_on(cell: &OnceLock<bool>, var: &'static str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = flag_on_default_on(std::env::var(var).ok().as_deref());
        tracing::info!(on, "perf: {label} ({var}, default on)");
        on
    })
}

#[allow(dead_code)]
#[inline]
pub(crate) fn env_bool_default_off(cell: &OnceLock<bool>, var: &'static str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = flag_on_default_off(std::env::var_os(var).as_deref());
        tracing::info!(on, "perf: {label} ({var}, default off)");
        on
    })
}

/// Whether frame generation (DLSS-G / MFG, FSR FG, XeFG, Streamline FG)
/// currently runs: set by the presenters ([`set_fg_active`]) and read by
/// the FG-gated flags ([`fg_gated`]).
static FG_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Frame generation turned on (`true`) or off. Cheap to call every present:
/// only a change is logged. Call it between frames (at a present) so one
/// list records with one setting of the gated flags. Wired by the
/// presenters (`crate::dlssfg`, `crate::fsrfg`, `crate::xefg`) in the
/// post-merge glue.
#[allow(dead_code)]
pub(crate) fn set_fg_active(on: bool) {
    if FG_ACTIVE.swap(on, Ordering::AcqRel) != on {
        tracing::info!(
            fg_active = on,
            "perf: frame generation {}; FG-gated barrier/heap flags {} unless forced \
             (LARP_HEAP_PASS_CLAIM, LARP_STORE_PROVENANCE, LARP_DEEP_BARRIERS, \
             LARP_COPY_BATCH_BARRIERS, LARP_HOST_OFFLOCK_PREP)",
            if on { "on" } else { "off" },
            if on { "step back" } else { "return" },
        );
    }
}

/// Whether frame generation currently runs ([`set_fg_active`]).
#[inline]
pub(crate) fn fg_active() -> bool {
    FG_ACTIVE.load(Ordering::Acquire)
}

/// What the user said about an FG-gated flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Explicit {
    /// `1` / `on` / `true` / `yes`: always on, frame generation or not.
    On,
    /// `0` / `off` / `false` / `no`: always off.
    Off,
    /// Unset, empty or any other word: on without frame generation, off with it.
    Auto,
}

fn explicit(value: Option<&str>) -> Explicit {
    match value.map(str::trim) {
        Some(v) if ["1", "on", "true", "yes"].iter().any(|w| v.eq_ignore_ascii_case(w)) => Explicit::On,
        Some(v) if ["0", "off", "false", "no"].iter().any(|w| v.eq_ignore_ascii_case(w)) => Explicit::Off,
        _ => Explicit::Auto,
    }
}

/// Whether `var` is explicitly forced on (`1` / `on` / `true` / `yes`).
/// Reads the environment each call: for cold paths.
#[allow(dead_code)]
pub(crate) fn explicit_on(var: &str) -> bool {
    explicit(std::env::var(var).ok().as_deref()) == Explicit::On
}

/// An FG-gated flag's value for `choice` with frame generation `fg` on or off.
#[inline]
fn resolve(choice: Explicit, fg: bool) -> bool {
    match choice {
        Explicit::On => true,
        Explicit::Off => false,
        Explicit::Auto => !fg,
    }
}

/// An FG-gated optimization flag: the user's choice is read once
/// ([`Explicit`]), frame generation each call ([`fg_active`]).
#[inline]
pub(crate) fn fg_gated(cell: &OnceLock<Explicit>, var: &'static str, label: &str) -> bool {
    let choice = *cell.get_or_init(|| {
        let choice = explicit(std::env::var(var).ok().as_deref());
        tracing::info!(?choice, "perf: {label} ({var}, FG-gated: on unless frame generation runs)");
        choice
    });
    resolve(choice, fg_active())
}

/// Wave 4: shader store provenance for UAV/depth-twin tracking (FG-gated: default ON
/// without frame generation, OFF with it; `0`/`1` force, [`fg_gated`]).
#[allow(dead_code)]
#[inline]
pub(crate) fn store_provenance() -> bool {
    static CHOICE: OnceLock<Explicit> = OnceLock::new();
    fg_gated(&CHOICE, "LARP_STORE_PROVENANCE", "shader store provenance for UAV/twin tracking")
}

/// Wave 4: narrowed Enhanced Barriers sync/access scopes (FG-gated, [`fg_gated`]).
#[allow(dead_code)]
#[inline]
pub(crate) fn deep_barriers() -> bool {
    static CHOICE: OnceLock<Explicit> = OnceLock::new();
    fg_gated(&CHOICE, "LARP_DEEP_BARRIERS", "narrowed Enhanced Barriers sync/access scopes")
}

/// Wave 4: collapsed copy-after batch barriers (FG-gated, [`fg_gated`]).
#[allow(dead_code)]
#[inline]
pub(crate) fn copy_batch_barriers() -> bool {
    static CHOICE: OnceLock<Explicit> = OnceLock::new();
    fg_gated(&CHOICE, "LARP_COPY_BATCH_BARRIERS", "collapsed copy-after batch barriers")
}

/// Wave 4: batch graphics prelude lists into ExecuteCommandLists (default ON; `0`/`off` disables).
#[allow(dead_code)]
#[inline]
pub(crate) fn wddm_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool_default_on(&ON, "LARP_WDDM_BATCH", "batch graphics prelude lists into ExecuteCommandLists")
}

/// Wave 4: immutable submission planning before the host lock (FG-gated, [`fg_gated`]).
#[allow(dead_code)]
#[inline]
pub(crate) fn host_offlock_prep() -> bool {
    static CHOICE: OnceLock<Explicit> = OnceLock::new();
    fg_gated(&CHOICE, "LARP_HOST_OFFLOCK_PREP", "immutable submission planning before host lock")
}

/// Wave 4: GPU ordering for queue fence waits (opt-in default OFF; `1`/`on` enables).
#[allow(dead_code)]
#[inline]
pub(crate) fn native_fence_wait() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool_default_off(&ON, "LARP_NATIVE_FENCE_WAIT", "GPU ordering for queue fence waits")
}

/// Wave 4: non-blocking release_held + bounded COM reaper (default ON; `0`/`off` disables).
#[allow(dead_code)]
#[inline]
pub(crate) fn opt_release_held() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool_default_on(&ON, "LARP_OPT_RELEASE_HELD", "non-blocking release_held + bounded COM reaper")
}

/// Wave 4: bounded completion reaping (default ON; `0`/`off` disables).
#[allow(dead_code)]
#[inline]
pub(crate) fn host_bounded_reap() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool_default_on(&ON, "LARP_HOST_BOUNDED_REAP", "bounded completion reaping")
}

/// Wave 4: parallel BLAS/TLAS batches & deferred RT barriers (default ON; `0`/`off` disables).
#[allow(dead_code)]
#[inline]
pub(crate) fn rt_parallel_blas() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool_default_on(&ON, "LARP_RT_PARALLEL_BLAS", "parallel BLAS/TLAS batches & deferred RT barriers")
}

/// Wave 4: cached GPU_UPLOAD LiveBuffer for RT bottom-level tables (default ON; `0`/`off` disables).
#[allow(dead_code)]
#[inline]
pub(crate) fn rt_live_cache() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool_default_on(&ON, "LARP_RT_LIVE_CACHE", "cached GPU_UPLOAD LiveBuffer for RT tables")
}

/// Wave 4: VEH-protected in-place reads for RT build descriptors (default ON; `0`/`off` disables).
#[allow(dead_code)]
#[inline]
pub(crate) fn rt_fast_read() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool_default_on(&ON, "LARP_RT_FAST_READ", "VEH-protected in-place reads for RT build descriptors")
}

/// Wave 4: atomic heap-pass frame claim before HEAP_PICKS lock (FG-gated, [`fg_gated`]).
#[allow(dead_code)]
#[inline]
pub(crate) fn heap_pass_claim() -> bool {
    static CHOICE: OnceLock<Explicit> = OnceLock::new();
    fg_gated(&CHOICE, "LARP_HEAP_PASS_CLAIM", "atomic heap-pass frame claim")
}

/// Spin-poll the memory value a queue stands at for up to 250 us before
/// falling back to short high-resolution naps (`crate::queue`
/// `watch_values`, `LARP_FAST_VALUE_WATCH`, default OFF). Ported from
/// `larp-more-better v0.6.3` (GPL-3.0-or-later).
#[inline]
pub(crate) fn fast_value_watch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool_default_off(
        &ON,
        "LARP_FAST_VALUE_WATCH",
        "spin-poll the memory value a queue stands at before sleeping",
    )
}

#[cfg(test)]
mod tests {
    use super::{Explicit, explicit, flag_on, resolve};
    use std::ffi::OsStr;

    #[test]
    fn fg_gate_keeps_flags_on_without_fg_and_steps_back_with_it() {
        for unset in [None, Some(""), Some("  "), Some("auto"), Some("garbage")] {
            assert_eq!(explicit(unset), Explicit::Auto, "{unset:?}");
        }
        assert!(resolve(Explicit::Auto, false), "native 4K without FG keeps the optimization");
        assert!(!resolve(Explicit::Auto, true), "FG steps the optimization back");
    }

    #[test]
    fn fg_gate_explicit_choices_win_over_fg() {
        for on in ["1", " 1 ", "on", "ON", "true", "yes"] {
            assert_eq!(explicit(Some(on)), Explicit::On, "{on:?}");
        }
        for off in ["0", "0 ", "off", "Off", "false", "no"] {
            assert_eq!(explicit(Some(off)), Explicit::Off, "{off:?}");
        }
        for fg in [false, true] {
            assert!(resolve(Explicit::On, fg));
            assert!(!resolve(Explicit::Off, fg));
        }
    }

    // `set_fg_active` is not exercised here: FG_ACTIVE is process-global and
    // other modules' tests read the gated flags concurrently.

    #[test]
    fn unset_or_other_values_leave_the_optimization_on() {
        assert!(flag_on(None));
        assert!(flag_on(Some(OsStr::new("1"))));
        assert!(flag_on(Some(OsStr::new("on"))));
        assert!(flag_on(Some(OsStr::new(""))));
    }

    #[test]
    fn zero_or_off_turn_it_off_even_with_spaces() {
        for v in ["0", "off", "OFF", "Off", "0 ", " 0", "off ", "\t0\r\n"] {
            assert!(!flag_on(Some(OsStr::new(v))), "{v:?} should turn the flag off");
        }
    }
}
