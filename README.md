# Tequila (`tequila.exe` & `tequila-launcher.exe`)

**Tequila `v0.2.0`** is a high-performance Windows D3D12 compatibility layer and custom **Vice Album** desktop launcher built on **[skuza-oss/vodka](https://github.com/skuza-oss/vodka) `v0.6.3`** and upstream `larp`, compiled with **Fat LTO (`x86-64-v3` / AVX2, `codegen-units=1`)** and layered with an exclusive **PS5 Pro+ visual fidelity, Ray Tracing, and CPU/stutter overhaul** (**738 / 738 unit tests passing, 0 warnings**).

> **How Tequila `v0.2.0` Relates to VODKA `v0.6.x`**  
> After Tequila `v0.1.0` shipped, **skuza** integrated and adapted **15 of Tequila `v0.1.0`'s 17 patches** directly into official **VODKA `v0.6.0`** (with upstream credit), followed by **`v0.6.1` -> `v0.6.3`**.  
> **Tequila `v0.2.0`** rebases cleanly onto that full **`VODKA v0.6.0 -> v0.6.3`** foundation — preserving every upstream breakthrough (GPU BC detiling, direct VRAM writes, warm manifest, zoom/ADS hitch fix, usable menu during pipeline compilation, 16 px DLSS alignment) — and layers our new **exclusive `mega-ps5pro` visual, RT, CPU, and transition-stutter overhaul** on top.

> **Honest Hardware Expectations**  
> Tequila is **not** a low-spec or "potato PC" tweak pack. Its anti-stutter architecture (`LARP_KEEP_GRAPHICS_PIPELINES=base` RAM PSO retention, resident DLSS SR alongside Ray Reconstruction, enlarged VRAM mip caching, and PS5 Pro+ visual defaults) is engineered for **mid-to-high-end NVIDIA RTX systems** with **12–16 GB+ VRAM** and **32 GB RAM** recommended.  
> Direct A/B benchmarks were measured on an **NVIDIA RTX 4080 SUPER 16 GB + Intel Core i5-14600KF (6P+8E) + 32 GB RAM (3440x1440 HDR10 VRR)** system; other tiers below are honest engineering recommendations based on measured memory footprints and hardware checks.

> **License & Upstream Attribution (GPL-3.0)**  
> Tequila is free and open-source software licensed under the **GNU General Public License v3.0** ([LICENSE](LICENSE)), derived from **[skuza-oss/vodka](https://github.com/skuza-oss/vodka)** by **skuza** and the upstream **`larp`** community project. Full source code is published in this repository in compliance with GPL-3.0.  
> **No game files, copyrighted assets, or proprietary NVIDIA/DLSS/Streamline DLLs are distributed in this repository or its releases.**

---

## Comparison: Tequila `v0.2.0` vs VODKA `v0.6.3` Stock vs Tequila `v0.1.0`

| Area / Feature | Tequila `v0.1.0` *(base v0.5.4)* | VODKA `v0.6.3` Stock | **Tequila `v0.2.0`** *(v0.6.3 + PS5 Pro+ Overhaul)* |
|---|---|---|---|
| **Core Engine Base** | VODKA `v0.5.4` + 17 custom patches | VODKA `v0.6.3` (15/17 Tequila v0.1 patches merged + GPU BC detiling, direct VRAM writes, warm manifest, zoom/ADS fix, menu-during-compile, DLSS 16 px fix) | **Full `v0.6.3` base + 100% of our exclusive `mega-ps5pro` patches** |
| **Grain-Free RT Local Shadows (`larp#3958`)** | No | No (DXC `-O3` ballot sinking drops 1 denoise record/wave -> 8 px grainy columns) | **Yes — 4 RT local-shadow shaders fixed & recompiled via DXC** |
| **No 16x16 NVIDIA Wave32 RT Blocks (`vodka#468`)** | No | No | **Yes — `WaveWide` compiler pass on `26206188...` & `eb9a057a...`** |
| **Vectorized RT Shadow Rays (`larp#3765`)** | No | No | **Yes — `trace_shadow_rays.hlsli` `Load2/3/4` + hoisted shifts + `RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES`** |
| **Mip Bias & Crisp Textures/VFX (`vodka#672`)** | Legacy sampler bias | Double `mip_bias` applied in `sampler.rs` + late boot scale | **Fixed single `mip_bias`, `dlss::render_ratio()` wired from 1st sampler, `stable` mode, PS5 Pro+ VFX profile (`vrs_enabled=off`)** |
| **Cutscene & Fade Transitions (`rr.rs`, `dlss.rs`)** | `LARP_RR_FRESH_FRAMES=30` + resident SR | `FRESH_FRAMES=4` hardcoded; `prewarm_sr()` only ran on `dispatch == 1` | **`LARP_RR_FRESH_FRAMES=30` default (configurable `1..600`) + `prewarm_sr()` triggers on 1st RR creation regardless of dispatch count** |
| **RAM PSO Retention & Condvar Workers** | Static RAM floor | Single shared condvar; hard 4 GiB stop | **`Work::Any/Requested/Parked` condvars (`#670`) + `LARP_KEEP_MIN_FREE_MB=2560` with `+512 MiB` hysteresis (94,442 PSOs kept, 0 stalls) + `StoredShader` fast replay (`#698`)** |
| **CPU Submission & RT Batching** | `sendprep` + `heapfeed` spin-yield | Baseline `heapfeed` / list waits | **`heapfeed` `O(N log N)` zero-copy overlap + `Host::list_wait` + `LARP_THIN_LARGEST_FIRST=1` + `LARP_RT_BATCH_COPIES=1` + lazy RT compaction (`#669/#693`) + `shadow.rs` `O(N log N)` (`#641`)** |
| **DirectStorage & Memory Pacing** | E-core offload | `inflate_cache.rs` (512 MiB on 32 GB) | **`inflate_cache.rs` (256 MiB safe default on 32 GB) + `prefetch.rs` read-ahead (`LARP_DSTORAGE_PREFETCH=1`) + `LARP_MIP_HEAP_INDEX=1` (all ON by default, opt-out)** |
| **Build & Verification** | Fat LTO `x86-64-v3` | Standard release | **Fat LTO `x86-64-v3` (AVX2, `codegen-units=1`), `738/738` unit tests passing (0 warnings)** |
| **Desktop Launcher & Auto-Updater** | Vice Album UI + 1-click GitHub auto-updater | Standard VODKA launcher | **Vice Album Bento UI (`v0.2.0`), isolated `app.tequila.launcher` profile, VRAM Mip Cache control, 1-click in-app update from `v0.1.0`** |

---

## System Requirements (Honest Recommendations)

| Component | Minimum (Playable) | Recommended (Full Tequila Experience) | Reference / PS5 Pro+ Ultra (1440p UW / 4K, RT + RR + FG) |
|---|---|---|---|
| **GPU (NVIDIA)** | **RTX 2060 / 3060 (8–10 GB VRAM)** *(Series S profile; 6 GB requires Texture Detail `-2`)* | **RTX 4070 / 4070 SUPER (12 GB VRAM)** *(resident DLSS SR + RR + native DLSS FG 2x)* | **RTX 4080 / 4080 SUPER / 4090 / 5070 Ti+ (16 GB+ VRAM)** *(2048 MB VRAM mip cache + Ultra textures + `vrs_enabled=off`)* |
| **CPU** | **6C/12T with AVX2 (`x86-64-v3`)** *(Intel 10th Gen / AMD Ryzen 3600+)* | **Intel 12th–14th Gen Hybrid** *(i5-13600K / 14600K)* or **AMD Ryzen 7 5800X3D / 7700X / 7800X3D** | **i5-14600K / i7-14700K** or **AMD Ryzen 7 7800X3D / 9800X3D / 7950X3D** |
| **RAM** | **16 GB** *(keep `LARP_KEEP_GRAPHICS_PIPELINES=0` + System-Managed pagefile)* | **32 GB** *(recommended for `LARP_KEEP_GRAPHICS_PIPELINES=base` + 256 MiB inflate cache)* | **32 GB+** |
| **Storage** | SATA / NVMe SSD | **NVMe SSD** *(DirectStorage streaming + shader/PSO cache)* | **PCIe 4.0 NVMe SSD** |
| **OS & Driver** | Windows 10/11 64-bit, **NVIDIA >= 572.16** | **Windows 11 64-bit**, **NVIDIA >= 572.16**, HAGS enabled | **Windows 11 64-bit**, **NVIDIA >= 572.16**, HAGS + VRR/G-Sync |

- **AMD CPUs (Ryzen):** Fully supported (`x86-64-v3` AVX2). Dual-CCD X3D CPUs automatically offload DirectStorage decompression & background pipeline compiles to the secondary CCD while keeping the game on the V-Cache CCD.
- **AMD GPUs (Radeon):** Not supported (like upstream VODKA, the shader pipeline & DLSS/RR/FG stack target NVIDIA RTX; AMD GPU users should look at LarpCity).

---

## Verified Benchmark Results (PS5 Pro+ Ultra Profile)

Measured on **NVIDIA RTX 4080 SUPER 16 GB + Intel Core i5-14600KF (6P+8E) + 32 GB RAM**, `3440x1440` HDR10, DLSS Quality + Ray Reconstruction + Native 2x Frame Generation, Ultra textures/shadows/particles/volumetrics, `vrs_enabled=off`:

| Metric | Measured Result (`v0.2.0` / `v0.6.3-mega-ps5pro` Engine) |
|---|---|
| **Steady World Median Frametime** | **`29.9 ms`** (`33.4 FPS` base / **`66.8 FPS`** with native 2x FG) |
| **95th Percentile (`p95`)** | **`35.9 ms`** |
| **CPU Submission (`prep`)** | **`6.6 ms`** |
| **GPU Sync Wait (`gpu_wait`)** | **`0.1 ms`** (`0.0 ms` across 15/15 steady blocks) |
| **Steady Hitches (>= 65 ms)** | **`0`** |
| **Streamline > 100 ms Alerts** | **`0`** |
| **In-Game Pipeline Stalls** | **`0`** (`94,442` PSOs kept in RAM, `preload_ram_skipped = 0`) |
| **VRAM Footprint (16 GB Card)** | **`13,228 / 14,617 MiB`** (`level = 0`, `dropped = 0`, `refused = 0`) |
| **Unit Test Suite** | **`738 / 738` passed** (`460` `larp-gpu`, `146` `larp-shader`, `132` `larp-hle`), **0 warnings** |

---

## Built-In Defaults (Safe Opt-Out)

Tequila `v0.2.0` enables its A/B-proven engine optimizations **out of the box** (all remain overridable via environment variables):

| Switch | Tequila `v0.2.0` Default | Opt-Out / Override |
|---|---|---|
| `LARP_THIN_LARGEST_FIRST` | **ON** (`1`) | Set `=0` to disable largest-first command-list scheduling |
| `LARP_RT_BATCH_COPIES` | **ON** (`1`) | Set `=0` to disable small RT mesh copy batching |
| `LARP_MIP_HEAP_INDEX` | **ON** (`1`) | Set `=0` to disable indexed mip heap lookup |
| `LARP_DSTORAGE_PREFETCH` | **ON** (`1`) | Set `=0` to disable `PrefetchVirtualMemory` read-ahead |
| `LARP_RR_FRESH_FRAMES` | **`30`** | Any integer `1..=600` (grace frames for Ray Reconstruction) |
| `LARP_KEEP_MIN_FREE_MB` | **`2560`** | Any integer `>= 512` (MiB floor with `+512 MiB` hysteresis) |
| `LARP_INFLATE_CACHE_MB` | **`256`** *(on 24–47 GB RAM)* | `0..=2048` (preserves safe headroom on 32 GB systems) |
| `LARP_RT_PARALLEL` / `LARP_SMOOTH_FRAME_PACING` | **OFF** *(opt-in only)* | Kept off by default after A/B testing showed frametime regressions |

---

## Quick Usage & Updating from `v0.1.0`

- **Updating from Tequila `v0.1.0`:** Simply open **`tequila-launcher.exe`** — the built-in auto-updater will detect **`v0.2.0`**, verify `SHA256SUMS.txt`, update `tequila.exe`, `tequila-launcher.exe`, and `shader-replace/` automatically, and restart without touching your saves, `settings.ini`, or runtime DLLs.
- **Fresh install:** Download **`tequila-win64.zip`** from **Releases**, extract everything into one folder, run **`tequila-launcher.exe`**, select your game folder, and install the official runtimes (`D3D12`, `DLSS`, `Streamline`, `SDL3`) from the **Runtimes** tab.
- **Recommended PS5 Pro+ config:** See [docs/RECOMMENDED_CONFIG.md](docs/RECOMMENDED_CONFIG.md).

---

## Building from Source (Windows x64)

Requirements: Rust toolchain (`x86_64-pc-windows-msvc`), LLVM/Clang (`clang-cl`, `lld-link`, `llvm-lib`, `llvm-rc`), Windows SDK / `xwin`, `dxc.exe`, and Node.js 22+ (for the launcher frontend).

```powershell
$env:TEQUILA_BUILD_ID = "0.2.0-custom"
$env:RUSTFLAGS = "-C target-cpu=x86-64-v3 -C lto=fat -C codegen-units=1"
cargo build --release --locked --bin tequila
```

The compiled engine binary will be at `target\release\tequila.exe`.
