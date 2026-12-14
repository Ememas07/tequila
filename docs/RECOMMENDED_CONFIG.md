# Recommended Configuration for Tequila (High Visual Quality + High Native FPS)

These settings were A/B benchmarked on **NVIDIA RTX 4080 SUPER 16 GB + Intel Core i5-14600KF (6P+8E) + 32 GB RAM (3440x1440 HDR10 VRR)** to maximize **visual clarity, character texture sharpness, lighting/reflections, and grain-free shadows** while preserving **~3.5 GB of VRAM headroom (`level = 0`, `dropped = 0`)** and **zero steady hitches or pipeline stalls**.

---

## 1. Built-In Engine Defaults (Automatic in Tequila `v0.2.0+`)

You do **not** need to set these manually — Tequila enables them automatically (all can be opted out with `=0`):
- `LARP_THIN_LARGEST_FIRST=1` — schedules largest untranslated command lists first
- `LARP_RT_BATCH_COPIES=1` — batches small RT mesh copies
- `LARP_MIP_HEAP_INDEX=1` — indexed mip heap lookup
- `LARP_DSTORAGE_PREFETCH=1` — `PrefetchVirtualMemory` read-ahead alongside `inflate_cache`
- `LARP_RR_FRESH_FRAMES=30` — 30-frame Ray Reconstruction freshness grace window
- `LARP_INFLATE_CACHE_MB=256` — 256 MiB decoded zlib cache on 24–47 GB RAM systems (keeps safe RAM headroom alongside PSO retention)
- `LARP_BG_ECORES=1`, `LARP_RR_KEEP_SR=1`, `LARP_RR_PREWARM_SR=1`, `LARP_THIN_PRIORITY=above`

*(Note: `LARP_RT_PARALLEL` and `LARP_SMOOTH_FRAME_PACING` remain **OFF** by default because A/B tests confirmed they worsen frametime stability.)*

---

## 2. Recommended User Environment Variables (`LARP_*`) for 32 GB RAM / 16 GB VRAM PCs

| Variable | Recommended Value | Purpose |
|---|---|---|
| `LARP_KEEP_GRAPHICS_PIPELINES` | `base` | Keeps base + sync-critical graphics PSOs resident in RAM (~94k PSOs on 32 GB RAM) for **0 in-game pipeline stalls** *(set `0` on 16 GB RAM)* |
| `LARP_KEEP_MIN_FREE_MB` | `2560` | Memory floor with `+512 MiB` hysteresis before pausing PSO retention |
| `LARP_PIPELINE_BANNER` | `startup` | Shows the "Compiling pipelines" bar at startup only; hides it during gameplay |
| `LARP_IN_WORLD_PIPELINE_WORKERS` | `4` | Caps in-world background compile workers (offloaded to E-cores automatically) |
| `LARP_ARENA_KEEP` | `512` | Reduces staging arena churn |
| `LARP_DRIVER_CACHE_TRIM` | `0` | Prevents driver shader-cache eviction stalls |
| `LARP_RESIDENCY_ALIAS_POOL` | `1` | Eliminates GPU VRAM residency collapse |
| `LARP_HITCH_MS` | `80` | Logs exact microsecond breakdown only if a frame takes >= 80 ms (`0` to disable) |
| `LARP_PROMPTS` | `xbox` | Optional: force Xbox controller prompts |

---

## 3. Recommended Launcher Options (`tequila-launcher.exe`)

- **VRAM Mip Cache (`keptMipsMb`):** **`2048`** MB on 16 GB+ GPUs (leave `Auto` on 8–12 GB GPUs)
- **Mip Bias (`mipBias`):** **`-0.6`** *(applied cleanly once with Tequila's double-bias fix)*
- **Subrender Workers:** **`Auto`** (8 when `async_compute_enabled = off` below, 5 when the game's async compute is on: more than 5 turn it off)
- **Ray Tracing:** **`Hardware`**
- **Async Compute (host D3D12 queue):** **`On`**
- **MFG Unlocker:** **`Off`** when using native RTX 40 Series `2x` Frame Generation

---

## 4. Recommended `settings.ini` (High Visuals, Clean Shadows, Max Character Textures & High Native FPS)

Key A/B-proven choices (avoiding VRAM bloat & shadow artifacts):
- **Keep `rt_local_shadows = low`:** Prevents the known NVIDIA 16×16 / 8×8 blocky shadow defect on character skin and clothes (`skuza-oss/vodka#740` / `#646`) while saving GPU time.
- **Keep `rt_directional_shadows = low`:** `medium` draws a light halo around hair in sunlight, and side-by-side captures showed no visible gain elsewhere (v0.3.0 report).
- **Leave `local_shadow_quality` and `directional_shadow_quality` at Series X default (`high`):** Raising `local_shadow_quality` to `ultra` adds **`+1.82 GB` of static shadow-atlas VRAM** on its own, starving streamed character textures (`level = 2` mip thinning) on 16 GB GPUs.
- **Leave `volumetrics_quality` unset:** The title's Series X default is `4`, which is higher than `ultra` (`3`).
- **Max character & HD textures:** `texture_detail = full`, `ped_max_texture_quality = ultra`, `ped_prop_max_texture_quality = ultra`, `vehicle_max_texture_quality = ultra`, `weapon_max_texture_quality = ultra`, `texture_streaming_quality = ultra`, `max_tex_upgrades_per_frame = 20`, `tex_lod_scale_hd = 2`, `tex_lod_scale_orphan_hd = 2`, `tex_lod_scale_mat_high = 0.5`.
- **High-impact visual upgrades with minimal FPS/VRAM cost:** `global_illumination_quality = high`, `reflection_quality = high`, `lighting_quality = high`, `subsurface_scatter_quality = high`, `particle_quality = ultra`, `decal_quality = ultra`, `pom_quality = ultra`, `fur_display_quality = high`, `lens_flares_screen_res_div_exponent = 0`, `timecycle_quality = high`.
- **`upscaler_sharpening = 0.2`:** Crisp image without exaggerating fine RT texture.
- **`async_compute_enabled = off`:** Tighter frametimes on CPU-bound scenes while keeping host async compute on.

```ini
[picture]
upscaler = dlss
upscaler_mode = quality
upscaler_sharpening = 0.2
frame_generation = 2x
frame_generator = dlss
frame_rate = 40
reflex = boost
ray_reconstruction = on
texture_detail = full
hdr = on
depth_of_field = off
motion_blur = off
vignette = off
aim_vignette = off
dark_edges = off

[untested]
async_compute_enabled = off
particle_quality = ultra
lens_flares_screen_res_div_exponent = 0
decal_quality = ultra
fur_display_quality = high
pom_quality = ultra
timecycle_quality = high
texture_streaming_quality = ultra
max_tex_upgrades_per_frame = 20
ped_max_texture_quality = ultra
ped_prop_max_texture_quality = ultra
vehicle_max_texture_quality = ultra
weapon_max_texture_quality = ultra
tex_lod_scale_hd = 2
tex_lod_scale_orphan_hd = 2
tex_lod_scale_mat_high = 0.5
global_illumination_quality = high
reflection_quality = high
lighting_quality = high
subsurface_scatter_quality = high
rt_directional_shadows = low
rt_local_shadows = low
```

*(Note: `dark_edges = off` is optional; if you ever notice screen-edge square blocks in dark scenes, set `dark_edges = on`.)*

## 5. Windows Power Plan
Set Windows Power Plan to **High Performance** (`powercfg /setactive 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c`) for tighter `p95` and `prep` consistency on desktop CPUs.
