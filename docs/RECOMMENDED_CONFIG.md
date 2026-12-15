# Recommended Configuration for Tequila (High Visual Quality + High Native FPS)

These settings were A/B benchmarked on **NVIDIA RTX 4080 SUPER 16 GB + Intel Core i5-14600KF (6P+8E) + 32 GB RAM (3440x1440 HDR10 VRR)** to maximize **visual clarity, character texture sharpness, lighting/reflections, and grain-free shadows** while preserving **~3.5 GB of VRAM headroom (`level = 0`, `dropped = 0`)** and **zero steady hitches or pipeline stalls**.

---

## 1. Built-In Engine Defaults (Automatic in Tequila `v0.3.0`)

You do **not** need to set these: Tequila turns them on by itself. Every one can be turned off with `=0`.

**Carried over from v0.2.0**
- `LARP_THIN_LARGEST_FIRST`: largest untranslated command lists are scheduled first
- `LARP_THIN_PRIORITY`: translation workers are raised only while the frame waits on them (`above` forces it always, `0` never)
- `LARP_RT_BATCH_COPIES`: small RT mesh copies are batched
- `LARP_MIP_HEAP_INDEX`: indexed mip heap lookup
- `LARP_DSTORAGE_PREFETCH`: `PrefetchVirtualMemory` read-ahead beside the decoded-zlib cache (`LARP_INFLATE_CACHE_MB`, automatic: 256 MiB on 24-47 GB RAM, 768 MiB on 48 GB+)
- `LARP_BG_ECORES`: background workers go to E-cores on hybrid Intel CPUs
- `LARP_DLSS_KEEP_SR`, `LARP_RR_PREWARM_SR`: the DLSS SR feature stays ready beside Ray Reconstruction
- `LARP_SUN_TILE_PACK`, `LARP_LOCAL_WAVE_BODY`: shader fixes for sun shadow tiles and local waves

**New defaults in v0.3.0** (in v0.2.0 these had to be set by hand)
- `LARP_KEEP_GRAPHICS_PIPELINES=all`: every compiled graphics pipeline stays in RAM, so areas seen once do not stall again. Retention pauses on its own while free RAM is under 4 GiB (`LARP_KEEP_MIN_FREE_MB`). `base` keeps fewer, `0` turns it off.
- `LARP_QUAD_VARIANT_WAIT`: waits for quad-mask pipeline variants instead of drawing a frame without them
- `LARP_TEXTURE_AT_CACHE`: texture views are reused instead of made again each frame
- `LARP_INDIRECT_HEADROOM=1`: one frame of headroom for indirect draw arguments (`0` off, at most `3`)
- `LARP_LIST_TYPE_GUARD`, `LARP_POOL_PACK`, `LARP_UHD_PACK`, `LARP_OBJECT_DEDUP`, `LARP_COMPACT_TABLES`, `LARP_LEGACY_MUL_FAST`: submission guard, tighter heap packing, dropped duplicate uploads, smaller shader tables, faster legacy multiplies
- **Draw distance (`draw_scale`) at 150%**: objects and grass are drawn 1.5x farther than the title's own distance. Set it back to `100%` in the launcher or overlay if your CPU is the limit in the city.

`LARP_RR_FRESH_FRAMES` defaults to its maximum, `4` (values above 4 are capped; the v0.2.0 docs said 30).

*(`LARP_RT_PARALLEL`, `LARP_SMOOTH_FRAME_PACING` and `LARP_HEAP_DIRECT` stay **off** by default. `LARP_CULL_TRACE` is a diagnostic log only.)*

**No longer read in v0.3.0.** Remove these from old launch scripts; they do nothing now: `LARP_KEEP_WORLD_LOAD`, `LARP_KEEP_DRAWN_PIPELINES`, `LARP_PIPELINE_WAIT_MS`, `LARP_RR_KEEP_SR` (replaced by `LARP_DLSS_KEEP_SR`, on by default).

---

## 2. Optional User Environment Variables (`LARP_*`) for 32 GB RAM / 16 GB VRAM PCs

| Variable | Value | Purpose |
|---|---|---|
| `LARP_KEEP_GRAPHICS_PIPELINES` | *(default `all`)* | Set `0` on **16 GB RAM** PCs if RAM runs short |
| `LARP_KEEP_MIN_FREE_MB` | `2560` | Lower RAM floor (default 4096) before pipeline retention pauses |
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
