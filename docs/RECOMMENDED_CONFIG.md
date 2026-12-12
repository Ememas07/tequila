# Recommended Configuration for Tequila (`v0.2.0` — PS5 Pro+ Fidelity Profile)

These settings were A/B benchmarked on **NVIDIA RTX 4080 SUPER 16 GB + Intel Core i5-14600KF (6P+8E) + 32 GB RAM (3440x1440 HDR10 VRR)** to deliver **PS5 Pro+ visual fidelity** (grain-free RT shadows, sharp particles/VFX, zero VRS blur) alongside **zero steady hitches and zero pipeline stalls**.

---

## 1. Built-In Engine Defaults (Automatic in Tequila `v0.2.0`)

You do **not** need to set these manually — Tequila `v0.2.0` enables them automatically (all can be opted out with `=0`):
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
- **Mip Bias (`mipBias`):** **`-0.6`** *(applied cleanly once with `v0.2.0`'s double-bias fix)*
- **Subrender Workers:** **`8`**
- **Ray Tracing:** **`Hardware`**
- **Async Compute (host D3D12 queue):** **`On`**
- **MFG Unlocker:** **`Off`** when using native RTX 40 Series `2x` Frame Generation

---

## 4. Recommended `settings.ini` (PS5 Pro+ Ultra Fidelity + Sharp Particles/VFX)

Key A/B-proven choices:
- **`vrs_enabled = off` + `particle_quality = ultra` + `volumetrics_quality = ultra` + `lens_flares_screen_res_div_exponent = 0`:** Eliminates Variable Rate Shading softness on particles, smoke, foliage, and VFX.
- **`volumetrics_raymarch_resolution_unclamped = off`:** Keeps full Ultra volumetrics quality without the heavy frametime spike measured when unclamped.
- **`upscaler_sharpening = 0.2`:** Crisp image without exaggerating fine RT shadow texture.
- **`async_compute_enabled = off`:** Eliminates cross-queue title sync jitter on CPU-bound GPUs while keeping host async compute on.
- **`frame_rate = 40` / `desired_fps = 40`:** Pairs smoothly with native 2x FG (~67–80 FPS inside VRR).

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

[untested]
desired_fps = 40
async_compute_enabled = off
vrs_enabled = off
particle_quality = ultra
volumetrics_quality = ultra
volumetrics_lighting_quality = ultra
volumetrics_raymarch_resolution_unclamped = off
lens_flares_screen_res_div_exponent = 0
texture_streaming_quality = ultra
max_tex_upgrades_per_frame = 5
ped_max_texture_quality = ultra
ped_prop_max_texture_quality = ultra
vehicle_max_texture_quality = ultra
weapon_max_texture_quality = ultra
decal_quality = ultra
pom_quality = ultra
tex_lod_scale_hd = 1
directional_shadow_quality = ultra
local_shadow_quality = ultra
soft_shadows = ultra
shadow_long_shadows = on
shadow_particle_shadows = on
rt_directional_shadows = high
rt_local_shadows = high
rt_dynamic_shadows = on
world_height_shadow_quality = 2
lighting_quality = ultra
subsurface_scattering_quality = ultra
depth_of_field = off
motion_blur = off
vignette = off
dark_edges = off
```

## 5. Windows Power Plan
Set Windows Power Plan to **High Performance** (`powercfg /setactive 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c`) for tighter `p95` and `prep` consistency on desktop CPUs.
