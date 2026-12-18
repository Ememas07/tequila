# Changelog — Tequila

## v0.4.0 (2026-12-18) — stability, visual fidelity, 0.2 smoothness, and multi-CPU/multi-GPU safety

### Visual fixes & fidelity
- **Fixed translucent rectangle artifacts on horizon, door frames, and skin edges (`crates/larp-shader/src/emit/lower.rs`):** `LARP_FINITE_BLOOM` is now opt-in (off by default) because clamping every image read in the native translation of `7c649c422f6208e4` corrupted non-bloom exposure/mask textures whenever screen-effect stripping bypassed the HLSL replacement. `LARP_DECAL_FINITE_MATH` (`b9688048`, `c4183d3c`) and `LARP_SOUND_LEGACY_MULS` remain on by default.
- **Wired live pre-DLSS `mip_bias` sampler rewriting (`crates/larp-gpu/src/sampler.rs`, `descriptor/host.rs`):** previously dead code; samplers created before DLSS activates now update dynamically when render scale changes (sharp textures under DLSS SR/RR).
- **Fixed `df11dcd012cd7382` TAA2 wave-vote split (`shaders/replace/df11dcd012cd7382.compute.hlsl`):** flicker votes now OR across the full 64-thread 8×8 tile via `groupshared` memory rather than splitting at 32 lanes.
- **Ported native LMB v0.6.3 `CS_SortRayTiles` fix (`crates/larp-shader/src/emit/lower.rs`, `exchanges.rs`):** eliminates RTX 20/30/40 black sky squares even when `LARP_SHADER_REPLACE=0` via LDS histogram scan (`LARP_LDS_SCAN`) and loop-exit limit folding (`LARP_GUARD_EXITS`, scoped to scan shaders + SortRayTiles by default, `all` for LMB's global mode).
- **Mip pop-in & alias safety:** removed `PACE_BUDGET_MB` deferred mip stall (`0`), wired `keptagain::Guard` in `mips.rs`, and restored `LARP_DISCARD_ZERO=Auto` default (preventing uncleared alias-pool corruption).
- **Pre-UI hudless for FSR Frame Generation (`crates/larp-gpu/src/fsrfg.rs`):** wired pre-UI hudless resource pass to prevent HUD ghosting under FSR FG.
- **Visual safety clamps (`crates/larp-hle/src/settings.rs`, adapted from larp-more-better v0.6.3, GPL-3.0-or-later):**
  - `rt_directional_shadows` held at Low by default (`LARP_RT_SUN_ABOVE_LOW=1` overrides).
  - `global_illumination_quality` Ultra held at High by default (`LARP_RT_GI_ULTRA=1` overrides).
  - `tree_quality` / `imposter_quality` clamped to title default (`LARP_TREES_ABOVE_RETAIL=1` overrides).
  - `alpha_transmission` clamped to title default (`LARP_THIN_LIGHT_ABOVE_RETAIL=1` overrides).
  - `rt_local_shadows` clamped to title default (`LARP_RT_LOCAL_SHADOWS_ABOVE_RETAIL=1` overrides).
  - `directional_screen_space_shadow_quality` held at `0` by default to prevent screen-space shadow clipping on cars, pedestrians, and edges (`LARP_SSS_ABOVE_OFF=1` overrides).
  - `vrs_enabled` held at `off` by default to prevent 2×2 coarse shading artifacts on shadow edges and reflections (`LARP_VRS_ALLOW=1` overrides).
  - `tree_tessellation_enabled` held at `off` by default even across upgraded `settings.ini` files to prevent flickering trees (`LARP_TREE_TESSELLATION_ALLOW=1` overrides).
  - `volumetrics_raymarch_resolution_unclamped` held at `off` by default to keep volumetric occlusion aligned under DLSS (`LARP_VOLUMETRICS_UNCLAMPED_ALLOW=1` overrides).
  - Opt-in shadow clamps supported via `LARP_SUN_SHADOWS_MEDIUM=1` and `LARP_SOFT_SHADOWS_LOW=1`.

### Smoothness, frame pacing & multi-CPU threading (Tequila 0.2 DNA)
- **Restored Tequila 0.2 smoothness defaults (`crates/larp-core/src/thread_policy.rs`, `crates/larp-gpu/src/list/thin.rs`, `submitahead.rs`):** `LARP_SMT_POLICY` defaults to `HybridAuto` (honoring `LARP_CORES=free`), `thin::own_table` replaces the Windows `100 µs` sleep with 64-round spin + yield, thin translator pool defaults to `quantum=4`, `priority=above`, `early_priority=0`, `largest_first=0`, `threads=(avail/2).clamp(2, 8)`, and `LARP_SUBMIT_AHEAD` defaults off (opt-in `1/on/true/yes`).
- **Fixed double frame-capping & FSR/XeFG cap (`crates/larp-gpu/src/reflex.rs`, `frame.rs`, `host.rs`):** `LARP_REFLEX_FRAME_LIMIT` now defaults off (matching VODKA v0.7.7) so Reflex does not fight `frame::Clock`, `reflex::fg_now()` recognizes FSR FG and XeFG alongside DLSS-G, `frame::set_window_focused` is wired to `WM_ACTIVATE`/`WM_ACTIVATEAPP` (`LARP_UNFOCUSED_FPS`), and `host::vblanks` whole-refresh VSync is wired.
- **Unified multi-CPU pool sizing & LP-E core exclusion (`dstorage.rs`, `mips.rs`, `texevents.rs`, `placement.rs`):** unified hybrid DStorage cap (`e_cores.min(4)`), `mips`/`texevents` sized from effective frame LPS, `LARP_MIPS_PRECREATE=0` on `<= 16` LPS, scaled `LARP_MIPS_BURST_MIN` and `BACKS_MOST`, and LP-E core exclusion in `placement.rs`.
- **Restored LMB/VODKA 8-worker subrender default on 16+ thread CPUs with synchronized async-compute safety (`apps/larp/src/subrender.rs`, `crates/larp-hle/src/settings.rs`):** expands recording workers to 8 on `>= 16` logical thread CPUs (8C/16T X3D, 6P+8E 20T, 12C/16C+) automatically — including when upgrading from an older `settings.ini` that carried `async_compute_enabled = on` — while keeping 5 built-in workers on `<= 15` logical threads to avoid 6-core oversubscription and partial 6-worker RT BLAS drops. Unlocks 4-way lighting split, phase-11 split, and ~40% fewer host submissions while calling `settings::force_async_compute_off()` so `+0x4f0` and `g_rdev_async_compute_enabled_q` stay strictly synchronized (`0.00` steady-state RT BLAS drops). Explicit `LARP_SUBRENDER_WORKERS=5` cleanly keeps 5 workers with title async compute untouched.
- **Optimized per-submission host prep (`crates/larp-gpu/src/host.rs`, `shadow.rs`):** `card_before` skips the compute-flight walk and card sweep when no writes, copies, or dirty/sent card ranges are pending (`card_dirty_pending`).

### Stability, crash guards & WDDM stall recovery
- **Gated `ads2` direct-heap recovery (`crates/larp-gpu/src/heapfeed.rs`, `host.rs`):** `Feed::recover_direct` and its `pad=0`/flush hot-path changes are opt-in behind `LARP_HEAP_RECOVER=1` (off by default); `slow_submit` tracing and the submit-ahead meter fix remain active.
- **Barrier & Wave 4 fast-path safety:** `VODKA_SCOPED_BARRIERS`, `LARP_TWIN_FAST`, `LARP_TWIN_OPT`, and the five Wave 4 flags (`LARP_HEAP_PASS_CLAIM`, `LARP_STORE_PROVENANCE`, `LARP_DEEP_BARRIERS`, `LARP_COPY_BATCH_BARRIERS`, `LARP_HOST_OFFLOCK_PREP`) are unconditionally opt-in (off by default).
- **Ported LMB v0.6.3 stability guards (GPL-3.0-or-later):**
  - Freed child-entity null-vtable crash guard (`crates/larp-hle/src/crashguard.rs`, `LARP_CHILD_GUARD`).
  - Record-set 16-bit capacity truncation guard (`crates/larp-hle/src/recguard.rs`, `LARP_RECSET_GUARD`).
  - Always-on RT Ultra Q3 NaN / 8×8 dot-grid / `SR_DESTROY` double-free guards + opt-in RT tuning (`crates/larp-hle/src/rtultra.rs`, `LARP_RT_ULTRA`).
  - WDDM paging `SubmissionStall` watchdog lease wired into `pipeline/make.rs` `feeder()` (`crates/larp-gpu/src/stall.rs`).

### Multi-GPU (NVIDIA / AMD / Intel Arc) & 8–10 GB VRAM safety
- **Draw distance scale (`draw_scale`)** restored to **`100%`** by default (preventing 2.25×–2.95× CPU/VRAM spikes on 6–8C CPUs and 8–10 GB GPUs); `PS5_PRO_PRESET` cleaned up (`draw_scale=100%`, `directional_screen_space_shadow_quality=0`, `local_shadow_quality=high`, `directional_shadow_quality=high`, `shadow_soft_shadows=high`, `shadow_long_shadows=off`, `rt_lod_light_shadows=off`, `bvh_quality=high`, `texture_streaming_quality=high`, `async_compute_enabled=off`, `vrs_enabled=off`, `tree_tessellation_enabled=off`) with vendor/VRAM guards (AMD→FSR, Intel→XeSS, RR only NVIDIA `>= 11 GiB`).
- **8–10 GB VRAM parity with VODKA v0.7.7 & LMB v0.6.3:** `LARP_REFUSAL_PARK=1` default (VODKA A3), `4000 MiB` 8–10 GB streaming cap (LMB), `LARP_ALIAS_SHARE` `< 10 GiB` default + WDDM spill texheap trim, VODKA `6cf4b1b`/`f6426ea` Bind-pool `32 MiB` tight cap + two-window cold `Spare::trim`, full `ownedslab.rs` parity (`tight_over_budget`, `LARP_COPY_SLAB_BUDGET`, `LARP_COPY_SLAB_BINS`, and `flush_zeros` wired on host submissions), and `< 9.5 GiB` Ray Reconstruction VRAM guard (`LARP_RR_FORCE=1`).
- **Vendor/architecture gating:** NVIDIA Wave32 gates on Ada `PROFILES`/`LMB_PROFILES` and Blackwell `STATIC_TUNE_TABLE`, `set_host_blackwell()` wired, `LARP_RT_TL_REFIT` Wine-only default, `LARP_RT_PARALLEL_BLAS` and `LARP_D3D_BG_WORK` NVIDIA-only defaults, native AMD opt-in `LARP_ALIAS_TILED=1`, Wave 7 `577248728544d74b` gated to NVIDIA + Wave32 `host_max_wave() >= 32` check + `LARP_SHADER_REPLACE=0` kill switch.

### Versioning & UI
- Bumped workspace, engine (`apps/larp`), launcher (`package.json`, `src-tauri/Cargo.toml`, `tauri.conf.json`), and UI fallbacks to **`0.4.0`**.
- Replaced the stale `"0.2.0-dev"` `TEQUILA_BUILD_ID` fallback with dynamic `concat!(env!("CARGO_PKG_VERSION"), "-dev")` and updated the F10 overlay signature to `TEQUILA v0.4.0`.
- Added `ATTRIBUTION.md` documenting upstream GPL-3.0-or-later provenance from VODKA and larp-more-better.

## v0.3.0 (2026-12-16) — smoother frame times, lower memory, DLSS FG cap fix

Full list of changes: `RELEASE_NOTES_FULL.md` (shipped next to this file in the release notes folder).

### Fixed
- **DLSS Frame Generation capped at 60 fps:** the Reflex frame limit (taken from the flip clock) applied to the *output* rate, so FG ×4 showed 60 fps from 15 rendered fps and ×3 from 20. The limit now stands down while DLSS FG is active, a limit given under FG is re-applied when FG turns off, and Reflex marker-based pacing is not used under FG (`crates/larp-gpu/src/reflex.rs`, `crates/larp-gpu/src/streamline.rs`).
- Foliage derivatives, split-lighting mirrors, water init, shadow atlas, Wave32 and several shader fixes; blue artifacts from pool heaps; RTV/DSV drop guard; dispatch size clamp (65535).

### Changed defaults
- **`LARP_KEEP_GRAPHICS_PIPELINES=drawn`** replaces `all` from v0.3.0-pre: pipelines are kept for the whole run once drawn; the others are released after compiling. `all` and `base` still work and keep extras only while RAM (`LARP_KEEP_MIN_FREE_MB`) and VRAM have room.
- Tiled pool heaps no longer keep a minimum reserve (`9948c3a`).
- Submission fast paths on: `SUBMIT_AHEAD`, `HEAP_DIRECT`, `OBJECT_DIRECT`, `TWIN_SCOPED`, `IA_DEDUP`.
- Idle trims: Card heaps after 12 s, two spare Upload heaps, compaction at 65 % with a 256 MiB cap (512 MiB kept above 10 GiB).
- CPU detile is the default; `SUBRENDER_WORKERS=auto`; quad variant waits are bounded (4 ms).

### Performance and memory (five work waves, W1–W5)
- Submission, streaming, memory, pacing and DirectStorage work; see the full notes for each change.
- `prepare-shaders` about 92–114 s instead of about 612 s, with a shader cache keyed on vendor, device and driver.
- DualSense: 16–32 ms less input lag, 250 Hz polling.
- Launcher: DLSS 5 NR, Reflex 2 Frame Warp, mip bias modes, prepare mode, `LARP_DATA_DIR`, About section with credits; the version shows 0.3.0.

### Measured
One machine: RTX 4080 16 GB, i9-12900K, native 4K, hardware RT, 150 % draw distance, no upscaler, no frame generation. Before = engine sync point `2c8612f`, after = `9948c3a`.
- Drive route: stutters 220 → 109; frame-time jitter 17.21 → 14.66 ms; **worst frame 55 → 98.9 ms (worse)**.
- Gunfight route: median 34.4 → 37.1 fps; 1 % lows 23.5 → 26.5; p95 jitter 13.97 → 5.64 ms; stutters 185 → 103; **0.1 % lows 19.5 → 17.6 (worse)**.
- Steady route: median 37.95 → 38.8 fps; VRAM 12,434 → 11,949 MiB; **1 % lows 33.4 → 30.3, 0.1 % lows 24.1 → 20.0, stutters 11 → 23 (worse)**.
- 0 crashes over 4 runs.

### Not measured
8–10 GB cards, ultrawide with DLSS/FG, DLSS 5 NR, Frame Warp, a physical DualSense and the interior flicker fixes were covered by unit tests only. The FG cap fix was checked in game on one machine.

## v0.3.0-pre (pre-0.3.0, 2026-12-15) — 150% draw distance, pipelines kept in RAM, recovered 0.2 fixes

**Pre-release.** Some issues are expected on this build; the next patches are already in progress. Details: `docs/TEQUILA_v0.3.0_REPORT.md`.
Many fixes first shipped in Tequila 0.2 have since been adopted by VODKA upstream; this version brings them back in through the upstream engine work, alongside Tequila's own changes.
No A/B comparison against Tequila 0.2.0 has been run on this exact build yet.

### New Tequila defaults
All of these were opt-in switches before; they are now on unless you turn them off.
- **Draw distance 150%** (`draw_scale`): the launcher and the engine default to 150%; `100%` is the title's own distance.
- **Compiled pipelines kept in RAM** (`LARP_KEEP_GRAPHICS_PIPELINES=all`), behind a free-RAM guard: retention pauses below **4 GiB** free (`LARP_KEEP_MIN_FREE_MB`, minimum 2048). `LARP_KEEP_GRAPHICS_PIPELINES=0` turns it off (recommended on 16 GB).
- **Quad shader variants waited for** instead of drawing the fallback (`LARP_QUAD_VARIANT_WAIT=0` restores the fallback).
- **Texture address cache** (`LARP_TEXTURE_AT_CACHE=0` turns it off).
- **Indirect headroom 1** (`LARP_INDIRECT_HEADROOM`, `0..=3`): twice the engine's indirect budget per list.
- **Thin-list quantum 1** (`LARP_THIN_QUANTUM`, `1..=64`) (`a6e2c8c`).
- No longer read by the engine (remove them from your scripts): `LARP_KEEP_WORLD_LOAD`, `LARP_KEEP_DRAWN_PIPELINES`, `LARP_PIPELINE_WAIT_MS`, `LARP_RR_KEEP_SR`.

### New in Tequila
- **Rain fix:** card-side padded SRV/CBV copies are synchronized with enhanced barriers (`e0555b4`, `688db7c`).
- **Mods manager:** `tequila-mods` CLI and a **Mods** tab in the launcher (`docs/mods.md`).
- **Mip streaming policy** (`7066fae`..`3bc5e11`).
- **Frame Warp** (experimental, adapted from tomk134's patch, `7006092`): **off by default**, `frame_warp = on` enables it, warp capped at 1.9°. It needs NVIDIA's `nvngx_latewarp.dll`, which Tequila does **not** ship (`docs/frame-warp.md`).
- `LARP_HEAP_DIRECT` is opt-in (off) (`66b6286`).
- Launcher: experimental engine options (`279de66`), sunset overlay palette (`f389f15`).
- Pipeline manifest: runtime-only variables no longer invalidate the cache (`d325618`).
- Diagnostics (opt-in): `LARP_CULL_TRACE`, `LARP_QUAD_PREWARM`.

### From upstream VODKA (including fixes that started in Tequila 0.2)
- Promoted resource bindings, ray tracing lifetime fixes, VRAM and memory work and the compute-list barrier fix (`4087c3d`).
  - Promoted tables (`LARP_PROMOTE_TABLE_SRVS`, `LARP_PROMOTE_SAMPLERS`, `LARP_PROMOTE_TABLE_UAVS`) are **on by default again, as upstream** (`0` turns each off). Tequila had turned them off (`c0f7983`); on our test machine that cost frame rate and 1% lows.
- `d351f25`:
  - the RTX 40 dark 16×16 tile fix (sun shaders on unpromoted bindings);
  - promoted-binding cache fixes;
  - on-demand translator priority;
  - faster BCPack and detile streaming;
  - audio and `shader-replace/` hardening.
  - Its per-core worker default caps Tequila's `auto` (8 on 16+ threads, 6 on 6-core CPUs).

### Kept from Tequila
- Frame pacing and workers.
- Sun tiles on by default and VODKA #1850 hair shadows.
- RT parallel builds and batch copies.
- DirectStorage prefetch, mip heap index, automatic mip cache.
- G-buffer preload and frame timing.
- The launcher, now with promoted-shader sidecars in `shader-replace/`.

### From the Tequila 0.2.0 waves branch (nerofrizzy, GPL-3.0, authors kept)
- **On:**
  - `LARP_LIST_TYPE_GUARD` (async compute 0x887A0001);
  - `LARP_POOL_PACK` / `LARP_UHD_PACK` (multi-order alias packing, R11G11B10 kept apart);
  - `LARP_OBJECT_DEDUP`;
  - `LARP_COMPACT_TABLES`;
  - `LARP_LEGACY_MUL_FAST`.
- **Off:** `LARP_FENCE_PATHS`, `LARP_PASS_METADATA`.

## v0.3.0 release candidate (2026-12-14, not published) — Whiskey selections, better 1% lows

Everything below is included in the v0.3.0-pre above, except where later upstream work replaced it.

Full engineering record, measurements and what was left out: `docs/TEQUILA_v0.3.0_REPORT.md`.

### Upstream
- **Upstream VODKA** engine changes merged into Tequila (`43b8031`), keeping Tequila's own fixes.
- More **upstream VODKA** engine changes merged (`e8b9775`): particle visibility, shader preparation, stability, Radeon fixes and the replay tools. Tequila's frame pacing, RT batch copies and indexed mip heap lookup are kept. Upstream's adoption of the Whiskey sun-tile fix replaces ours, **kept on by default** (upstream ships it opt-in).
- **VODKA PR #1850** (unmerged upstream): the shadow-mask sampling body stays wave-local on Wave32 for the three hair/shadow-mask passes (`6cd1ff5`, `LARP_LOCAL_WAVE_BODY=0` to disable).

### Selected from Whiskey (credits and original commit IDs kept)
- **16×16 squares in sunlight fixed:** sun tile pack overflow (Whiskey f0df676, `6acd1c6`, `LARP_SUN_TILE_PACK=0` to disable).
- **`LARP_SUBRENDER_WORKERS=auto`** now works end to end (launcher `8248f61`, engine `0c1b084`): 5 workers while the title's async compute runs, all 8 when it is off.
- **Updater journal** (Whiskey cbdcd0f, `d0347ef`): an interrupted update is rolled back on the next start.
- **Worker count:** profiles carried over from 0.2.0 (which saved 8 workers by default) move to Auto once when async compute is on, because 8 workers silently turned the game's async compute off (`cc06618`). Every launch with that combination is now flagged in the log.
- **Device-loss reports** (Whiskey f676dde, `80eeecd`): the launcher keeps the DXGI removal code and no longer guesses "out of VRAM" on 0xC0000409.
- **`LARP_PRELOAD_GBUFFER`** (Whiskey Cove, `009b5d4`), **opt-in**: preloads pipelines measured stalling first draws on camera cuts. On a fresh-cache traversal Tequila had no in-world first-draw stall to remove, so it stays off.
- Not taken: the Whiskey 0.1.1 translator/ABI block (63 default-on switches) — no significant gain on our machine and a worse tail.

### Correctness audit (BuildWatch)
- **Async compute barriers:** barriers on the game's async compute queue used the wrong layout numbers (inherited from upstream): resources could be handed over in the wrong state, or with access the layout forbids. Fixed against the SDK values, with a test (`bc0a224`).
- Release builds report incomplete frames: dropped draws (including two paths that were not counted), RT instances without a structure, waits a present passed unmet (`fdd591d`). All zero in the benchmark runs.
- The Frame Generation readout no longer estimates generated frames after a re-arm; only frames actually presented count.

### Settings
- **Hair:** the white translucent shell on hair comes from RT sun shadows at `medium` and above. Recommended `rt_directional_shadows=low` (with `rt_local_shadows=low`, `local_shadow_quality=high`).

### Measured on the release candidate (not re-measured on this pre-release) (RTX 4080 SUPER, i5-14600KF, 3440×1440, DLSS Q + RR + FG, RT sun `medium`, aligned ABBA, 2 runs each)
| Build | Mean FPS | p99 | 1% low |
|---|---:|---:|---:|
| VODKA (upstream) | 33.3 | 42.5 ms | 24.1 |
| **Tequila 0.3.0** | **33.6** | **35.3 ms** | **28.4** |
| Whiskey-based reference | 34.4 | 42.5 ms | 23.6 |

Means are within run-to-run spread; the gain is in the tail (smoother frame pacing).

### Tools
- `LARP_FRAME_TIMES=<file>` writes every present interval (`827511d`).

### Known issues
- Title assertion `0x80000003` at `+0x31f50` during startup and a DLSS-G crash at exit: also present on upstream VODKA.
- `rt_local_shadows` above `low` still shows 8×8 blocks around local lights (investigation paused).

---

## v0.2.0 (2026-12-12) — Maxed-Out Visuals, Grain-Free RT & Zero-Stutter Engine Overhaul

### Upstream Sync & Core Foundation
- Synced with the latest **[skuza-oss/vodka](https://github.com/skuza-oss/vodka)** & `larp` engine improvements (which also integrated 15 of Tequila `v0.1.0`'s original patches upstream):
  - **GPU BC detiling**, **direct VRAM writes**, **warm manifest** fast restarts, and **DXIL shedding** (`v0.6.0`).
  - **Zoom / ADS stutter elimination** (`dstorage/inflate_cache.rs`, separated `MIP_VERSIONS` / `mips_changed` in `descriptor/stage.rs`, async residency `residency.rs`, `ownedslab::shadow_buffer`, `d3d12ma`, upload arena & heap growth tuning) (`v0.6.1`–`v0.6.2`).
  - **Usable startup menu during pipeline compilation** (`#756`/`#781`) and **16 px DLSS render-target alignment fix** eliminating reflection striping (`#807`) (`v0.6.3`).
  - Retired broken volumetric shader `6697dff15287e544.compute.dxil`, faster `prepare-shaders` (`#690`), live KBM binding reload, and `dstorage`/`texevents` hardening.

### Exclusive Tequila `v0.2.0` Visual Fidelity & Ray Tracing Fixes (Maxed-Out Visuals)
- **Eliminated 8 px grainy local RT shadow columns (`larp#3958`):** Fixed DXC `-O3` ballot sinking in all 4 local-shadow compute replacement shaders (`002e93a6cc2aa355`, `0e64f14fae060d04`, `96ccb14ef981fd85`, `dbdbf36298727135.compute.hlsl`), freshly compiled via DXC into `shader-replace/`.
- **Eliminated 16x16 NVIDIA Wave32 RT shadow blocks (`vodka#468`):** Added `WaveWide` compiler pass in `larp-shader` (`by_hash/whole.rs`, `idle_lds_reads.rs`) for `2620618869072a85` and `eb9a057a81d18c42`.
- **Vectorized RT shadow ray traversal (`larp#3765`):** Vectorized `Load2/Load3/Load4`, hoisted `records`/`palette` shifts, and added `RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES` in `shaders/replace/trace_shadow_rays.hlsli`.
- **Fixed double `mip_bias` & startup texture sharpness (`vodka#672`):** Removed duplicate `mip_bias` application in `sampler.rs`, added `stable` mode, and wired `mip_bias.rs` to read `dlss::render_ratio()` from the very first sampler at boot.

### Exclusive Tequila `v0.2.0` Stutter Elimination, CPU & Memory Optimizations
- **Zero-Hitch Cutscene & Fade Transitions (`rr.rs`, `dlss.rs`):**
  - Restored configurable **`LARP_RR_FRESH_FRAMES`** with a safe default of **`30`** (`1..=600`) so black-screen fades do not force spurious `RR -> SR -> RR` switches.
  - Fixed `prewarm_sr()` in `dlss.rs` to prewarm the DLSS SR feature on the **first** Ray Reconstruction feature creation (instead of only `dispatch == 1`), removing first-fallback transition hitches.
- **CPU Submission & RT Scheduling (`vodka#669`, `vodka#693`, `vodka#641`, `vodka#678`, `vodka#695`):**
  - Zero-copy `O(N log N)` overlap tracking in `heapfeed.rs` and `outside_ranges` in `shadow.rs`.
  - Consolidated `Host::list_wait` to wait only on the highest compute fence; early relay stop + submission buffer reuse (`host.rs`).
  - Enabled **`LARP_THIN_LARGEST_FIRST=1`** (largest-first command-list scheduling) and **`LARP_RT_BATCH_COPIES=1`** (small RT mesh copy batching) by default (opt-out with `=0`), plus lazy RT compaction on compatible refits.
  - Target skipping & resolved G-buffer probe retirement (`dlss.rs`, `draw.rs`, `rr/gbuffer.rs`).
- **Pipeline Workers, Replay & Memory Safety (`vodka#698`, `vodka#670`, `vodka#672`):**
  - Added `StoredShader` (`pipeline.rs`, `pipeline/created.rs`) for faster shared-shader replay.
  - Split worker condvars into `Work::Any / Requested / Parked` with atomic `set_worker_phase` (`pipeline/make.rs`).
  - Added **`LARP_KEEP_MIN_FREE_MB=2560`** with `+512 MiB` hysteresis so brief startup memory dips do not permanently disable RAM PSO retention (`94,442` PSOs kept, `0` in-game stalls).
  - Enabled **`LARP_MIP_HEAP_INDEX=1`** and **`LARP_DSTORAGE_PREFETCH=1`** (`dstorage/prefetch.rs`) by default (opt-out with `=0`), and tuned `inflate_cache.rs` default budget to **256 MiB** on 24–47 GB RAM systems (overridable via `LARP_INFLATE_CACHE_MB`).
  - Absolute frame deadlines in `frame.rs` (`LARP_SMOOTH_FRAME_PACING` & `LARP_RT_PARALLEL` kept strictly opt-in OFF).
- **Build & Verification:** Compiled in **Fat LTO `x86-64-v3` (AVX2, `codegen-units=1`)**; **`738 / 738` unit tests passing, 0 warnings**.

### Custom launcher (`tequila-launcher.exe v0.2.0`)
- Preserved the custom Bento glassmorphism UI, 3D chrome logo, isolated `app.tequila.launcher` profile, and 1-click GitHub auto-updater (`recompdev/tequila`).
- Added **`VRAM Mip Cache` (`keptMipsMb` / `LARP_KEPT_MIPS_MB`)** field in Settings and synced `settings.rs` with `v0.6.3`'s `ini_only()` schema handling (`frame_warp`).

---

## v0.1.0 (2026-12-11) — Initial Community Optimization Release (based on VODKA `v0.5.4`)

### Performance & Frametime Regularity
- **Hybrid CPU `<=12T` awareness (`effective_frame_threads()`):** Fixed MMCSS priority inversion, title priority cap (`+1`), `sendprep` splitting (`parts=2, min_weight=512`), and `shadow` worker scaling on Intel hybrid CPUs.
- **Automatic E-Core Offload (`LARP_BG_ECORES=1`):** Moved `dstorage` decompression workers and in-world pipeline compile workers onto E-cores.
- **Translator Priority & Anti-EcoQoS (`list/thin.rs`):** Boosted `larp-list-*` threads to `THREAD_PRIORITY_ABOVE_NORMAL` and cleared Windows 11 EcoQoS throttling.
- **Bounded `heapfeed::writers_done()` Spin-Yield:** Eliminated multi-hundred-millisecond priority-inversion freezes under Windows scheduling.
- **Cutscene Ray Reconstruction & Pipeline Retention Controls:** Added `LARP_RR_KEEP_SR=1`, `LARP_RR_FRESH_FRAMES=30`, `LARP_KEEP_GRAPHICS_PIPELINES=base`, `LARP_PIPELINE_BANNER=startup`, `LARP_IN_WORLD_PIPELINE_WORKERS`, and `LARP_HITCH_MS`.
- **Cherry-Picked Visual & FG Fixes from `v0.5.5`:** Red/orange smoke fix (`#222`), RR moire fix (`#242`), and two-frame DLSS-G re-arm (`#227`).
