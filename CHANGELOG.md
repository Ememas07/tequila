# Changelog — Tequila

## v0.2.0 (2026-12-12) — Rebased on VODKA `v0.6.3` + Exclusive PS5 Pro+ Visual & CPU Overhaul

### Upstream Foundation (`VODKA v0.6.0 -> v0.6.3`)
- Rebased cleanly onto **[skuza-oss/vodka](https://github.com/skuza-oss/vodka) `v0.6.3`** (which merged and adapted **15 of Tequila `v0.1.0`'s 17 original patches** with upstream credit):
  - **GPU BC detiling**, **direct VRAM writes**, **warm manifest** fast restarts, and **DXIL shedding** (`v0.6.0`).
  - **Zoom / ADS stutter elimination** (`dstorage/inflate_cache.rs`, separated `MIP_VERSIONS` / `mips_changed` in `descriptor/stage.rs`, async residency `residency.rs`, `ownedslab::shadow_buffer`, `d3d12ma`, upload arena & heap growth tuning) (`v0.6.1`–`v0.6.2`).
  - **Usable startup menu during pipeline compilation** (`#756`/`#781`) and **16 px DLSS render-target alignment fix** eliminating reflection striping (`#807`) (`v0.6.3`).
  - Retired broken volumetric shader `6697dff15287e544.compute.dxil`, faster `prepare-shaders` (`#690`), live KBM binding reload, and `dstorage`/`texevents` hardening.

### Exclusive Tequila `v0.2.0` Visual Fidelity & Ray Tracing Fixes (PS5 Pro+ Level)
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

### Vice Album Launcher (`tequila-launcher.exe v0.2.0`)
- Preserved the full **Vice Album** Bento glassmorphism UI, 3D chrome logo, isolated `app.tequila.launcher` profile, and 1-click GitHub auto-updater (`recompdev/tequila`).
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
