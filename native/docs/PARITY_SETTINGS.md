# Settings parity with Tequila 0.6.0

Source audit of classic at `3b303a6a`, native with this branch's fixes and the **code** on `native/features` through `d7ea24931b`. Native line numbers use that revision for files changed there and this branch for the four fixes. The launcher and docs inventory uses v0.6.0 at `3b303a6a`, before the new feature-branch porting notes. This is a comparison of code paths. No game, launcher, saved data or hardware tests were used. “Same” means equivalent settings handling for the stated inputs. It cannot establish equal pixels, performance, driver support or a visible response from a title field that may have no reader.

Paths below are relative to the repository. `C/` means `crates/`, `G/` means `crates/larp-gpu/src/`, `H/` means `crates/larp-hle/src/`, `A/` means `apps/larp/src/`, `L/` means `launcher/src-tauri/src/`, `N/` means `native/crates/`, `P/` means `native/crates/tequila-pc/src/` and `I/` means `native/crates/tequila-input/src/`. A dash means there is no corresponding implementation. For absent controls the native reference, where available, points to the alternative path or the place that ignores the value.

## What a player would notice first

1. **A saved change can affect the current game early.** GI says next start in both menus. Native queues it as a reset. Even a restart-only block field can get into a later unrelated apply. Native needs separate saved and running choices, including on rollback. This also affects reflection quality, local RT shadows and tree tessellation. Avoid changing the last one live. See H/settings/menu.rs:1282, P/panels/tequila/menu.rs:158 and P/settings/mod.rs:575,717,824.
2. **Display, frame pacing and upscaling.** HDR refusal, 4K UI separation, sync interval versus VSync, XeSS changes during play, Reflex off with DLSS generation, the Frame Warp default backend and custom mip bias differ on affected cards. A preset may keep a previous generator, cap or draw distance. The launcher CPU profile's queue switch has no equivalent native queue selector.
3. **World detail and effects.** Native can change four formerly start-only effects immediately. A compatible INI does not imply identical application timing. Unavailable hardware and a previous device loss can change which effect is active. Native also has its own choices that the classic presets never reset.
4. **Options for specific systems.** The default unpacked cache falls from 256 to 20 GiB. Prefetch, low-priority reads, the inflate cache, recording priority, in-world worker limits, free disk reserve, the WASAPI buffer floor and the Reflex driver cap lack their classic controls. Custom shader folders, RenoDX grading, tiled RCAS and smooth pacing can matter to players who use them.
5. **Diagnostics.** The classic capture series, frame and card times, culling and fence traces, hitch threshold, loop report, raw RR mask, pipeline progress and wait controls, and several F9 readings are missing or incomplete. Classic translation, submission and residency experiments with no corresponding native operation are lower priority. Historical names with no current reader need no port.

Remaining small parser, startup, pacing and renderer differences mostly fall in files changed on the feature branch, especially P/settings/mod.rs, P/start.rs, P/rows.rs, P/render/start.rs and P/render/warp.rs. The queue, capture, audio endpoint hook and missing performance counters need backend work. Native keeps the separate 4K UI plane so generated frames and warp can leave the HUD still.

The fixes here keep Auto at five recording workers below 16 logical processors and use the supported maximum otherwise, synchronize the title's async setting after a successful expansion, and require literal `1` for five classic safety overrides. See P/engine/threads.rs:827,911 and P/settings/held.rs:58,78. A/native.rs:322 and A/native/rr.rs:6 also forward the classic Ray Reconstruction preset to native. The four fixes are in `a8be04cd`, `8984eae5`, `99444437` and `b7cdc2ea`. No file modified by the audited feature branch was edited.

## Reading the settings tables

* Classic's 124 descriptors start at C/larp-game/src/settings.rs:630. Native checks the matching prefix, choices, field targets, defaults and timing at N/larp-game/src/settings.rs:1845. Each reference below gives the actual list of values, including irregular steps. Default for a block field is the title's value for that console, subject to the guards below. Both accept choice text or its numeric value within 0.0001. A valid environment choice wins. See H/settings.rs:243,297,641 and P/settings/mod.rs:43,82,101,177. Resolution is launch-only. The other 123 appear in settings.ini and F10. Page routing is H/settings/menu.rs:263 and P/panels/tequila/menu.rs:88.
* “Live” means on confirmation, “reset” means at a renderer reset requested during play, and “start” means the next run. At load and on edit follow H/settings.rs:400,602,1486,1814 and H/settings/menu.rs:1303 versus P/settings/mod.rs:291,367,553,575,717,824. Classic writes before applying. Native applies and then writes, with F10 trying to roll back on failure (P/panels/tequila/menu.rs:435). Neither watches settings.ini continuously. Launcher presets write the file for a subsequent launch.
* For the PS5 Pro column embedded in Where, **Pro** gives the base recipe, **if unset** protects a player's existing choice, and **reset** removes an unlisted quality override. Hardware adjustments and the two console presets are detailed below. An explicit launch variable still wins. The common launcher only offers choices from the classic definitions. Some untested fields have no known title consumer.


## Graphics, display, world and performance

| Name | Where | Classic | Native | State |
|---|---|---|---|---|
| `resolution` | Launcher only · start | C/larp-game/src/settings.rs:632 | N/larp-game/src/settings.rs:655 | same — launch only, named sizes via launcher or LARP_RESOLUTION, ignored in the INI. Native can additionally reshape at startup |
| `display_mode` | F10 Picture · live | C/larp-game/src/settings.rs:664, H/settings.rs:448 | N/larp-game/src/settings.rs:687, P/settings/mod.rs:372 | same — borderless, windowed or default borderless |
| `hdr` | F10 HDR & FX · start | C/larp-game/src/settings.rs:674, H/settings.rs:449 | N/larp-game/src/settings.rs:697, P/settings/mod.rs:385 | differs — off by default, startup swap-chain choice. Native calls hdr::set on edit but caches the display decision. A failed HDR color-space request is handled differently from classic SDR recovery |
| `hdr_peak_brightness` | F10 HDR & FX · live | C/larp-game/src/settings.rs:690, H/settings.rs:1486 | N/larp-game/src/settings.rs:713, P/settings/mod.rs:715 | same — title field, 400–4000 nits, only useful with HDR |
| `hdr_black_level` | F10 HDR & FX · live | C/larp-game/src/settings.rs:705, H/settings.rs:1486 | N/larp-game/src/settings.rs:728, P/settings/mod.rs:715 | same — 0–100, including startup refresh of the title setting |
| `hdr_brightness` | F10 HDR & FX · live | C/larp-game/src/settings.rs:718, H/settings.rs:1486 | N/larp-game/src/settings.rs:741, P/settings/mod.rs:715 | same — title brightness 0–100, distinct from exposure |
| `hdr_paper_white` | F10 HDR & FX · live | C/larp-game/src/settings.rs:731, H/settings.rs:450 | N/larp-game/src/settings.rs:754, P/settings/mod.rs:386 | same — 80–500 nits, 150 default for overlays. The native light composition path may also use title white |
| `frame_rate` | F10 Picture · live · Pro 60 if unset | C/larp-game/src/settings.rs:741, H/settings.rs:1486 | N/larp-game/src/settings.rs:764, P/settings/mod.rs:715 | same — title or 20/30/40/60, environment accepts 1–1000. Native also feeds its frame limiter |
| `upscaler` | F10 Picture · reset · Pro dlss | C/larp-game/src/settings.rs:754, H/settings.rs:419 | N/larp-game/src/settings.rs:777, P/settings/mod.rs:396 | same — game, DLSS, FSR or XeSS. Auto tries DLSS then FSR. Subject to library availability and Max RT |
| `upscaler_mode` | F10 Picture · reset · Pro quality | C/larp-game/src/settings.rs:764, H/settings.rs:420 | N/larp-game/src/settings.rs:787, P/settings/mod.rs:397 | same — six scale choices, native through ultra performance, 0.33–1 by environment. The engine or backend can constrain actual dimensions |
| `upscaler_sharpening` | F10 Picture · live | C/larp-game/src/settings.rs:781, H/settings.rs:421 | N/larp-game/src/settings.rs:804, P/settings/mod.rs:402 | same — off to 1, default 0.2 |
| `upscaler_sharpener` | F10 Picture · live | C/larp-game/src/settings.rs:803, H/settings.rs:422 | N/larp-game/src/settings.rs:826, P/settings/mod.rs:403 | same — RCAS default or CAS |
| `ray_reconstruction` | F10 Picture · live · Pro on | C/larp-game/src/settings.rs:813, H/settings.rs:423 | N/larp-game/src/settings.rs:836, P/settings/mod.rs:401 | same — off by default. DLSS only, subject to the small-card guard with generated frames |
| `beer_rr` | F10 Picture · start · Pro on | C/larp-game/src/settings.rs:823, H/settings.rs:425 | N/larp-game/src/settings.rs:846, P/settings/mod.rs:408 | same — off by default. Launch hook for raw reflections. Requires DLSS RR and holds reflections at Ultra when armed |
| `neural_rendering` | F10 Picture · live · Pro reset | C/larp-game/src/settings.rs:833, H/settings.rs:426 | N/larp-game/src/settings.rs:856, P/settings/mod.rs:376 | same — default off, runtime request depends on package and hardware |
| `neural_rendering_scale` | F10 Picture · live · Pro reset | C/larp-game/src/settings.rs:843, H/settings.rs:427 | N/larp-game/src/settings.rs:866, P/settings/mod.rs:377 | same — 100% default, 75%, 50% or 25% |
| `frame_generation` | F10 Picture · live · Pro off if unset | C/larp-game/src/settings.rs:853, H/settings.rs:412, H/settings.rs:184 | N/larp-game/src/settings.rs:876, P/settings/mod.rs:378, P/render/generate.rs:189 | differs — off or 2–4×. FSR 2× and MFG unlocker implemented. Native re-evaluates XeSS while playing, classic fixes its swap chain at start |
| `frame_generator` | F10 Picture · live · Pro dlss if unset | C/larp-game/src/settings.rs:863, H/settings.rs:428, H/settings.rs:184 | N/larp-game/src/settings.rs:886, P/settings/mod.rs:379, P/render/generate.rs:189 | differs — DLSS then FSR by default. Switching into or out of XeSS is live in native, deferred in classic |
| `reflex` | F10 Picture · live · Pro on if unset | C/larp-game/src/settings.rs:873, H/settings.rs:403, G/reflex.rs:437 | N/larp-game/src/settings.rs:896, P/settings/mod.rs:388, P/render/reflex.rs:189 | differs — off, on (default), boost. Classic promotes off to on under Streamline DLSS generation. Native keeps off. XeSS can suspend both |
| `frame_warp` | F10 Picture · live | C/larp-game/src/settings.rs:883, H/settings.rs:408, G/framewarp.rs:230 | N/larp-game/src/settings.rs:906, P/settings/mod.rs:389, P/render/warp.rs:107 | differs — off in both. When enabled classic prefers its own warp, native tries NGX first unless explicitly overridden. Both have a fallback |
| `frame_warp_reach` | F10 Picture · live | C/larp-game/src/settings.rs:893, H/settings.rs:411 | N/larp-game/src/settings.rs:916, P/settings/mod.rs:390 | same — 1/1.5/1.9/2.5/3/4 degrees, default 1.9. See the environment range exception below |
| `texture_detail` | F10 Picture · live · Pro reset | C/larp-game/src/settings.rs:903, H/settings.rs:432 | N/larp-game/src/settings.rs:926, P/settings/mod.rs:380 | same — full or drop one or two streamed levels, on subsequent texture requests |
| `depth_of_field` | F10 HDR & FX · start | C/larp-game/src/settings.rs:913, H/settings.rs:437 | N/larp-game/src/settings.rs:936, P/settings/mod.rs:392 | differs — on by default. Native changes the engine effect live, classic uses next start (no production live callback) |
| `first_person` | F10 HDR & FX · live · Pro off if unset | C/larp-game/src/settings.rs:923, H/settings.rs:433 | N/larp-game/src/settings.rs:946, P/settings/mod.rs:381 | same — off by default, live camera override |
| `first_person_fov` | F10 HDR & FX · live | C/larp-game/src/settings.rs:933, H/settings.rs:434 | N/larp-game/src/settings.rs:956, P/settings/mod.rs:382 | same — game or horizontal 70–120° at 16:9, preview and cancel while editing |
| `vignette` | F10 HDR & FX · start | C/larp-game/src/settings.rs:949, H/settings.rs:437 | N/larp-game/src/settings.rs:972, P/settings/mod.rs:392 | differs — on by default. Native changes the engine effect live, classic uses next start (no production live callback) |
| `aim_vignette` | F10 HDR & FX · start | C/larp-game/src/settings.rs:959, A/hooks.rs:3276 | N/larp-game/src/settings.rs:982, P/engine/small.rs:101 | same — on by default, installed at start. The live effects setter skips this key |
| `dark_edges` | F10 HDR & FX · start | C/larp-game/src/settings.rs:969, H/settings.rs:437 | N/larp-game/src/settings.rs:992, P/settings/mod.rs:392 | differs — on by default. Native changes the engine effect live, classic uses next start (no production live callback) |
| `heat_haze` | F10 HDR & FX · start | C/larp-game/src/settings.rs:979, H/settings.rs:437 | N/larp-game/src/settings.rs:1002, P/settings/mod.rs:392 | differs — on by default. Native changes the engine effect live, classic uses next start (no production live callback) |
| `draw_scale` | F10 Picture · live · Pro 100% if unset | C/larp-game/src/settings.rs:989, H/settings.rs:460, H/settings.rs:1441 | N/larp-game/src/settings.rs:1012, P/settings/mod.rs:410, P/settings/mod.rs:692 | same — default 100%, 20–150%. Only unoverridden lod_scale, grass_lod and small_cull_threshold follow it. The texture_distance helper is not called by classic apply |
| `crowd_density` | F10 Picture · live | C/larp-game/src/settings.rs:999, H/settings.rs:451 | N/larp-game/src/settings.rs:1022, P/settings/mod.rs:383 | same — people, 0–150%, default 100%, subject to population hooks |
| `traffic_density` | F10 Picture · live | C/larp-game/src/settings.rs:1009, H/settings.rs:452 | N/larp-game/src/settings.rs:1032, P/settings/mod.rs:384 | same — road and parked vehicles, 0–150%, default 100% |
| `scaling_mode` | F10 HDR & FX · reset · Pro reset | C/larp-game/src/settings.rs:1019, H/settings.rs:1486 | N/larp-game/src/settings.rs:1042, P/settings/mod.rs:715 | differs — same title ratios, native additionally sets the scale used by its own title-upscaler path |
| `taa` | F10 HDR & FX · reset · Pro reset | C/larp-game/src/settings.rs:1042, H/settings.rs:1486 | N/larp-game/src/settings.rs:1065, P/settings/mod.rs:715 | same — 0/1/2, effective 0 held at 1 for an external upscaler. Native has an extra opt-out |
| `motion_blur` | F10 HDR & FX · reset · Pro off if unset | C/larp-game/src/settings.rs:1053, H/settings.rs:1486 | N/larp-game/src/settings.rs:1076, P/settings/mod.rs:715 | same — title default, off/on |
| `motion_blur_limit` | F10 HDR & FX · live | C/larp-game/src/settings.rs:1064, H/settings.rs:1486 | N/larp-game/src/settings.rs:1087, P/settings/mod.rs:715 | same — title default, 4/8/12/16/24/32 |
| `motion_blur_scale` | F10 HDR & FX · live | C/larp-game/src/settings.rs:1076, H/settings.rs:1486 | N/larp-game/src/settings.rs:1099, P/settings/mod.rs:715 | same — title default, 0.25/0.5/0.75/1/1.5/2 |
| `gamma` | F10 HDR & FX · live | C/larp-game/src/settings.rs:1086, H/settings.rs:1486 | N/larp-game/src/settings.rs:1109, P/settings/mod.rs:715 | same — title default, 0/1/2/3/4/5/6/7/8/9/10/11/12/13/14/15/16/17/18/19/20/21/22/23/24/25/26/27/28/29/30 |
| `sync_interval` | F10 HDR & FX · reset | C/larp-game/src/settings.rs:1105, H/settings.rs:1486 | N/larp-game/src/settings.rs:1128, P/settings/mod.rs:715, P/render/refresh.rs:30 | differs — 1–4, native also uses this to override DXGI VSync, classic writes the title field and reads VSync separately |
| `rain_fix` | F10 HDR & FX · live | C/larp-game/src/settings.rs:1116, H/settings.rs:453 | N/larp-game/src/settings.rs:1139, P/settings/mod.rs:387 | same — default follows LARP_RAIN_FIX, live on/off. Native weather override can also force rain |
| `panel_scale` | F10 HDR & FX · live | C/larp-game/src/settings.rs:1126, H/settings.rs:454 | N/larp-game/src/settings.rs:1149, P/settings/mod.rs:407 | same — live 75–200%, 100% default before fitting |
| `panel_opacity` | F10 Picture · live | C/larp-game/src/settings.rs:1136, H/settings.rs:455 | N/larp-game/src/settings.rs:1159, P/settings/mod.rs:407 | same — live 20–100%, 80% default |
| `perf_alerts` | F10 HDR & FX · live | C/larp-game/src/settings.rs:1146, H/settings.rs:456 | N/larp-game/src/settings.rs:1169, P/settings/mod.rs:407 | same — auto by default, always or off. F11 dismisses or toggles the bar |
| `desired_fps` | F10 Untested · live · Pro 60 | C/larp-game/src/settings.rs:1155, H/settings.rs:1486 | N/larp-game/src/settings.rs:1178, P/settings/mod.rs:715 | same — field written, no known title reader |
| `directional_shadow_quality` | F10 Untested · reset · Pro high | C/larp-game/src/settings.rs:1156, H/settings.rs:1486 | N/larp-game/src/settings.rs:1179, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `global_illumination_quality` | F10 Untested · start · Pro high | C/larp-game/src/settings.rs:1157, H/settings.rs:1486, H/settings/menu.rs:1282 | N/larp-game/src/settings.rs:1180, P/settings/mod.rs:715, P/settings/mod.rs:573 | differs — F10 promises next start but native queues a live reset. Both hold Ultra at High unless opted in |
| `graphics_quality_preset` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1158, H/settings.rs:1486 | N/larp-game/src/settings.rs:1181, P/settings/mod.rs:715 | same — title default, 0/1/2/3 |
| `lighting_quality` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1159, H/settings.rs:1486 | N/larp-game/src/settings.rs:1182, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `local_shadow_quality` | F10 Untested · reset · Pro high | C/larp-game/src/settings.rs:1160, H/settings.rs:1486 | N/larp-game/src/settings.rs:1183, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `mirror_quality` | F10 Untested · reset · Pro high | C/larp-game/src/settings.rs:1161, H/settings.rs:1486 | N/larp-game/src/settings.rs:1184, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `particle_quality` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1162, H/settings.rs:1486 | N/larp-game/src/settings.rs:1185, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `reflection_quality` | F10 Untested · start · Pro high | C/larp-game/src/settings.rs:1163, H/settings.rs:1486 | N/larp-game/src/settings.rs:1186, P/settings/mod.rs:715 | differs — start only in classic. A later native block apply can take a newly saved pick. Armed Beer RR forces Ultra |
| `subsurface_scatter_quality` | F10 Untested · reset · Pro high | C/larp-game/src/settings.rs:1164, H/settings.rs:1486 | N/larp-game/src/settings.rs:1187, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `tessellation` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1165, H/settings.rs:1486 | N/larp-game/src/settings.rs:1188, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `texture_quality` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1166, H/settings.rs:1486 | N/larp-game/src/settings.rs:1189, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `volumetrics_quality` | F10 Untested · live · Pro medium | C/larp-game/src/settings.rs:1167, H/settings.rs:1486 | N/larp-game/src/settings.rs:1190, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `water_quality` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1168, H/settings.rs:1486 | N/larp-game/src/settings.rs:1191, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `async_compute_enabled` | F10 Untested · live · Pro off | C/larp-game/src/settings.rs:1169, H/settings.rs:1486, H/settings.rs:1342 | N/larp-game/src/settings.rs:1192, P/settings/mod.rs:715, P/settings/held.rs:100 | same — forced off for expanded recording threads, including on live changes. Five workers preserve the title or explicit choice |
| `alpha_transmission` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1170, H/settings.rs:1486 | N/larp-game/src/settings.rs:1193, P/settings/mod.rs:715 | same — guarded at runtime, see the corresponding override below |
| `bvh_quality` | F10 Untested · live · Pro ultra | C/larp-game/src/settings.rs:1171, H/settings.rs:1486 | N/larp-game/src/settings.rs:1194, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `damage_models_enabled` | F10 Untested · live · Pro on | C/larp-game/src/settings.rs:1172, H/settings.rs:1486 | N/larp-game/src/settings.rs:1195, P/settings/mod.rs:715 | same — title default, off/on |
| `decal_quality` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1173, H/settings.rs:1486 | N/larp-game/src/settings.rs:1196, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `decoration_resolution_shift` | F10 Untested · reset · Pro 0 | C/larp-game/src/settings.rs:1174, H/settings.rs:1486 | N/larp-game/src/settings.rs:1197, P/settings/mod.rs:715 | same — title default, 0/1/2/3 |
| `deepsurface_quality` | F10 Untested · reset · Pro high | C/larp-game/src/settings.rs:1175, H/settings.rs:1486 | N/larp-game/src/settings.rs:1198, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `directional_screen_space_shadow_quality` | F10 Untested · live · Pro 0 | C/larp-game/src/settings.rs:1176, H/settings.rs:1486 | N/larp-game/src/settings.rs:1199, P/settings/mod.rs:715 | same — guarded at runtime, see the corresponding override below |
| `fur_display_quality` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1177, H/settings.rs:1486 | N/larp-game/src/settings.rs:1200, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `grass_lod` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1178, H/settings.rs:1486 | N/larp-game/src/settings.rs:1201, P/settings/mod.rs:715 | same — explicit value wins over draw_scale, default resumes scaling |
| `hair_gpu_memory_budget` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1179, H/settings.rs:1486 | N/larp-game/src/settings.rs:1202, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `hair_simulation_quality` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1180, H/settings.rs:1486 | N/larp-game/src/settings.rs:1203, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `lod_scale` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1181, H/settings.rs:1486 | N/larp-game/src/settings.rs:1204, P/settings/mod.rs:715 | same — explicit value wins over draw_scale, default resumes scaling |
| `tex_lod_scale_global` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1182, H/settings.rs:1486 | N/larp-game/src/settings.rs:1205, P/settings/mod.rs:715 | same — title default, 0.25/0.5/0.75/1/1.5/2/4 |
| `tex_lod_scale_mat_high` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1183, H/settings.rs:1486 | N/larp-game/src/settings.rs:1206, P/settings/mod.rs:715 | same — title default, 0.0625/0.125/0.1875/0.25/0.375/0.5/1 |
| `tex_lod_scale_mat_med` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1184, H/settings.rs:1486 | N/larp-game/src/settings.rs:1207, P/settings/mod.rs:715 | same — title default, 0.125/0.25/0.375/0.5/0.75/1/2 |
| `tex_lod_scale_mat_low` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1185, H/settings.rs:1486 | N/larp-game/src/settings.rs:1208, P/settings/mod.rs:715 | same — title default, 0.25/0.5/0.75/1/1.5/2/4 |
| `tex_lod_scale_buildings` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1186, H/settings.rs:1486 | N/larp-game/src/settings.rs:1209, P/settings/mod.rs:715 | same — title default, 0.25/0.5/0.75/1/1.5/2/4 |
| `tex_lod_scale_objects` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1187, H/settings.rs:1486 | N/larp-game/src/settings.rs:1210, P/settings/mod.rs:715 | same — title default, 0.25/0.5/0.75/1/1.5/2/4 |
| `tex_lod_scale_hd` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1188, H/settings.rs:1486 | N/larp-game/src/settings.rs:1211, P/settings/mod.rs:715 | same — title default, 0.25/0.5/0.75/1/1.5/2/4 |
| `tex_lod_scale_orphan_hd` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1189, H/settings.rs:1486 | N/larp-game/src/settings.rs:1212, P/settings/mod.rs:715 | same — title default, 0.25/0.5/0.75/1/1.5/2/4 |
| `tex_lod_scale_lod` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1190, H/settings.rs:1486 | N/larp-game/src/settings.rs:1213, P/settings/mod.rs:715 | same — title default, 0.5/1/1.5/2/3/4/8 |
| `tex_lod_scale_slod1` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1191, H/settings.rs:1486 | N/larp-game/src/settings.rs:1214, P/settings/mod.rs:715 | same — title default, 1/2/3/4/6/8/16 |
| `tex_lod_scale_slod2` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1192, H/settings.rs:1486 | N/larp-game/src/settings.rs:1215, P/settings/mod.rs:715 | same — title default, 2/4/6/8/12/16/32 |
| `tex_lod_scale_slod3` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1193, H/settings.rs:1486 | N/larp-game/src/settings.rs:1216, P/settings/mod.rs:715 | same — title default, 4/8/12/16/24/32/64 |
| `tex_lod_scale_slod4` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1194, H/settings.rs:1486 | N/larp-game/src/settings.rs:1217, P/settings/mod.rs:715 | same — title default, 8/16/24/32/48/64/128 |
| `small_cull_threshold` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1195, H/settings.rs:1486 | N/larp-game/src/settings.rs:1218, P/settings/mod.rs:715 | same — explicit value wins over draw_scale, default resumes scaling |
| `max_tex_upgrades_per_frame` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1196, H/settings.rs:1486 | N/larp-game/src/settings.rs:1219, P/settings/mod.rs:715 | same — title default, 1/2/5/10/20/40 |
| `texture_streaming_quality` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1197, H/settings.rs:1486 | N/larp-game/src/settings.rs:1220, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `lens_flares_screen_res_div_exponent` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1198, H/settings.rs:1486 | N/larp-game/src/settings.rs:1221, P/settings/mod.rs:715 | same — title default, 0/1/2/3/4 |
| `ped_max_texture_quality` | F10 Untested · live · Pro ultra | C/larp-game/src/settings.rs:1199, H/settings.rs:1486 | N/larp-game/src/settings.rs:1222, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `ped_prop_max_texture_quality` | F10 Untested · live · Pro ultra | C/larp-game/src/settings.rs:1200, H/settings.rs:1486 | N/larp-game/src/settings.rs:1223, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `pom_quality` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1201, H/settings.rs:1486 | N/larp-game/src/settings.rs:1224, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `rt_directional_shadows` | F10 Untested · live · Pro low | C/larp-game/src/settings.rs:1202, H/settings.rs:1486 | N/larp-game/src/settings.rs:1225, P/settings/mod.rs:715 | same — guarded at runtime, see the corresponding override below |
| `rt_local_shadows` | F10 Untested · start · Pro reset | C/larp-game/src/settings.rs:1207, H/settings.rs:1486 | N/larp-game/src/settings.rs:1230, P/settings/mod.rs:715 | differs — same retail ceiling. A pending startup pick may leak into an unrelated native apply |
| `rt_lod_light_shadows` | F10 Untested · live · Pro on | C/larp-game/src/settings.rs:1208, H/settings.rs:1486 | N/larp-game/src/settings.rs:1231, P/settings/mod.rs:715 | same — title default, off/on |
| `rt_dynamic_shadows` | F10 Untested · live · Pro on | C/larp-game/src/settings.rs:1209, H/settings.rs:1486 | N/larp-game/src/settings.rs:1232, P/settings/mod.rs:715 | same — title default, off/on |
| `shadow_alpha_shadow_quality` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1210, H/settings.rs:1486 | N/larp-game/src/settings.rs:1233, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `shadow_alpha_tinted_shadows` | F10 Untested · live · Pro on | C/larp-game/src/settings.rs:1211, H/settings.rs:1486 | N/larp-game/src/settings.rs:1234, P/settings/mod.rs:715 | same — title default, off/on |
| `shadow_grass_shadows` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1212, H/settings.rs:1486 | N/larp-game/src/settings.rs:1235, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `shadow_long_shadows` | F10 Untested · live · Pro on | C/larp-game/src/settings.rs:1213, H/settings.rs:1486 | N/larp-game/src/settings.rs:1236, P/settings/mod.rs:715 | same — title default, off/on |
| `shadow_particle_shadows` | F10 Untested · live · Pro on | C/larp-game/src/settings.rs:1214, H/settings.rs:1486 | N/larp-game/src/settings.rs:1237, P/settings/mod.rs:715 | same — title default, off/on |
| `shadow_soft_shadows` | F10 Untested · reset · Pro high | C/larp-game/src/settings.rs:1215, H/settings.rs:1486 | N/larp-game/src/settings.rs:1238, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `sharpen_intensity` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1216, H/settings.rs:1486 | N/larp-game/src/settings.rs:1239, P/settings/mod.rs:715 | same — field written, no known title reader |
| `ssro_sample_count` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1217, H/settings.rs:1486 | N/larp-game/src/settings.rs:1240, P/settings/mod.rs:715 | same — title default, 1/2/4/8 |
| `transfer_queues_enabled` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1218, H/settings.rs:1486 | N/larp-game/src/settings.rs:1241, P/settings/mod.rs:715 | same — title default, off/on |
| `tree_quality` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1219, H/settings.rs:1486 | N/larp-game/src/settings.rs:1242, P/settings/mod.rs:715 | same — above retail needs the tree fix or an override |
| `tree_tessellation_enabled` | F10 Untested · start · Pro off | C/larp-game/src/settings.rs:1223, H/settings.rs:1486 | N/larp-game/src/settings.rs:1246, P/settings/mod.rs:715 | differs — held off unless opted in. With the guard lifted, an unrelated apply may take a pending edit before restart |
| `imposter_quality` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1231, H/settings.rs:1486 | N/larp-game/src/settings.rs:1254, P/settings/mod.rs:715 | same — above retail needs the tree fix or an override |
| `vehicle_lod_bias` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1232, H/settings.rs:1486 | N/larp-game/src/settings.rs:1255, P/settings/mod.rs:715 | same — title default, -1/-0.5/0/0.5/1 |
| `vehicle_max_texture_quality` | F10 Untested · live · Pro ultra | C/larp-game/src/settings.rs:1233, H/settings.rs:1486 | N/larp-game/src/settings.rs:1256, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `vehicle_hd_count` | F10 Untested · live · Pro 2 | C/larp-game/src/settings.rs:1234, H/settings.rs:1486 | N/larp-game/src/settings.rs:1257, P/settings/mod.rs:715 | same — title default, 0/1/2/3/4/6/8 |
| `volumetrics_lighting_quality` | F10 Untested · reset · Pro medium | C/larp-game/src/settings.rs:1235, H/settings.rs:1486 | N/larp-game/src/settings.rs:1258, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `volumetrics_raymarch_resolution_unclamped` | F10 Untested · reset · Pro off | C/larp-game/src/settings.rs:1236, H/settings.rs:1486 | N/larp-game/src/settings.rs:1259, P/settings/mod.rs:715 | same — guarded at runtime, see the corresponding override below |
| `water_lighting_quality` | F10 Untested · reset · Pro high | C/larp-game/src/settings.rs:1237, H/settings.rs:1486 | N/larp-game/src/settings.rs:1260, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `water_reflection_res_x` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1238, H/settings.rs:1486 | N/larp-game/src/settings.rs:1261, P/settings/mod.rs:715 | same — title default, 256/512/1024/2048 |
| `water_reflection_res_y` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1239, H/settings.rs:1486 | N/larp-game/src/settings.rs:1262, P/settings/mod.rs:715 | same — title default, 128/256/512/1024 |
| `water_reflection_ssr` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1240, H/settings.rs:1486 | N/larp-game/src/settings.rs:1263, P/settings/mod.rs:715 | same — title default, off/on |
| `water_simulation_quality` | F10 Untested · reset · Pro high | C/larp-game/src/settings.rs:1241, H/settings.rs:1486 | N/larp-game/src/settings.rs:1264, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `water_surface_wave_sim_quality` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1242, H/settings.rs:1486 | N/larp-game/src/settings.rs:1265, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `water_tessellation_quality` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1243, H/settings.rs:1486 | N/larp-game/src/settings.rs:1266, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `weapon_max_texture_quality` | F10 Untested · live · Pro high | C/larp-game/src/settings.rs:1244, H/settings.rs:1486 | N/larp-game/src/settings.rs:1267, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `world_height_shadow_quality` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1245, H/settings.rs:1486 | N/larp-game/src/settings.rs:1268, P/settings/mod.rs:715 | same — title default, 0/1/2/3 |
| `map_msaa` | F10 Untested · live · Pro on | C/larp-game/src/settings.rs:1246, H/settings.rs:1486 | N/larp-game/src/settings.rs:1269, P/settings/mod.rs:715 | same — title default, off/on |
| `vrs_enabled` | F10 Untested · live · Pro off | C/larp-game/src/settings.rs:1247, H/settings.rs:1486 | N/larp-game/src/settings.rs:1270, P/settings/mod.rs:715 | same — guarded at runtime, see the corresponding override below |
| `timecycle_quality` | F10 Untested · live · Pro medium | C/larp-game/src/settings.rs:1248, H/settings.rs:1486 | N/larp-game/src/settings.rs:1271, P/settings/mod.rs:715 | same — title default, low/medium/high/ultra |
| `manual_mip_bias` | F10 Untested · live · Pro reset | C/larp-game/src/settings.rs:1249, H/settings.rs:1486 | N/larp-game/src/settings.rs:1272, P/settings/mod.rs:715 | same — negative unchosen title bias suppressed under an external upscaler unless explicitly kept |

## F10 conditional rows and controls

The six presentation rows below are **not** classic settings.ini keys. H/settings/menu.rs:547,692 tests for a callback. The only registration found is in tests (H/settings/menu.rs:2100), so the production menu filters these out. Likewise the live vignette and DoF callbacks are optional. Native has real extra rows. The bindings use the same 39 classic action names and defaults, with an additional Walk binding in native. The two menu capture paths are H/settings/menu.rs:1126 and P/panels/tequila/controls.rs:290. These write bindings.ini, separately from the graphics file.

| Name | Where | Classic | Native | State |
|---|---|---|---|---|
| `rr_mode` | F10 conditional | C/larp-game/src/settings.rs:473, H/settings/menu.rs:547 | P/panels/tequila/menu.rs:111 | does not apply natively — classic has no registered control, no scale callback, no independent native RR scale |
| `rr_preset` | F10 conditional | C/larp-game/src/settings.rs:489, H/settings/menu.rs:547 | N/larp-game/src/settings.rs:1275, P/panels/tequila/menu.rs:91 | does not apply natively — classic has no registered control, native offers a live, session-only choice on Picture |
| `exposure` | F10 conditional | C/larp-game/src/settings.rs:499, H/settings/menu.rs:547 | N/larp-game/src/settings.rs:1325, P/panels/tequila/menu.rs:92 | does not apply natively — classic has no registered control, native stores and previews exposure on HDR & FX |
| `hdr_peak_nits` | F10 conditional | H/settings/menu.rs:483, H/settings/menu.rs:547 | N/larp-game/src/settings.rs:1586, P/panels/tequila/menu.rs:92 | does not apply natively — classic has no registered control, native stores a next-start peak override on HDR & FX |
| `hdr_brightness_multiplier` | F10 conditional | H/settings/menu.rs:476, H/settings/menu.rs:547 | N/larp-game/src/settings.rs:1562, P/panels/tequila/menu.rs:92 | does not apply natively — classic has no registered control, native stores a live multiplier on HDR & FX |
| `hdr_tone_mapper` | F10 conditional | H/settings/menu.rs:490, H/settings/menu.rs:547 | P/panels/tequila/menu.rs:111 | does not apply natively — classic has no registered control, no mapper callback or equivalent row |
| `AimSensitivity` | F10 Controls · bindings.ini · launcher | H/settings/menu.rs:1025 | P/panels/tequila/controls.rs:186 | same — live, 0.0015, 13 steps 0.0004–0.0060 |
| `Sensitivity` | F10 Controls · bindings.ini · launcher | H/settings/menu.rs:1029 | P/panels/tequila/controls.rs:187 | same — live, 0.135, eight steps 0.045–0.350 |
| `InvertY` | F10 Controls · bindings.ini · launcher | H/settings/menu.rs:1033 | P/panels/tequila/controls.rs:188 | same — live, off |
| `SprintMode` | F10 Controls · bindings.ini · launcher | H/settings/menu.rs:1037 | P/panels/tequila/controls.rs:189 | same — live, tap, hold A, click or hold LS |
| `KeyboardDriving` | F10 Controls · bindings.ini · launcher | H/settings/menu.rs:1044 | P/panels/tequila/controls.rs:190 | same — live, on, F5 |
| `VehicleAutoCenter` | F10 Controls · bindings.ini · launcher | H/settings/menu.rs:1050 | P/panels/tequila/controls.rs:191 | same — live, auto, off or on, F8. Requires the vehicle hook |
| `NativeActions` | F10 Controls · bindings.ini · launcher | H/settings/menu.rs:1056 | P/panels/tequila/controls.rs:192 | same — live, on |
| `WheelWeaponSwitch` | F10 Controls · bindings.ini · launcher | H/settings/menu.rs:1062 | P/panels/tequila/controls.rs:193 | same — live, on |
| `AutoPadLayout` | F10 Controls · bindings.ini | H/settings/menu.rs:1069 | P/panels/tequila/controls.rs:194 | same — live, on |
| `Prompts` | F10 Controls · bindings.ini · launcher | H/settings/menu.rs:1075 | P/panels/tequila/controls.rs:195 | same — auto, keys, Xbox or PlayStation at next start |
| `Enabled` | bindings.ini | H/modules/gameinput/mnk.rs:488 | I/mnk.rs:392 | same — input at startup |
| `NativeAim` | bindings.ini · launcher | H/modules/gameinput/mnk.rs:490 | I/mnk.rs:394 | same — native aiming, on |
| `MenuMouse` | bindings.ini · launcher | H/modules/gameinput/mnk.rs:493 | I/mnk.rs:397 | same — mouse cursor, on |
| `Other controller LED` | F10 Controls | H/settings/menu.rs:1437, H/modules/gameinput.rs:89 | P/panels/tequila/controls.rs:58, P/panels/tequila/controls.rs:98 | same — session override, auto, dynamic, off or five colors |
| `PlayStation light bar` | F10 Controls | H/settings/menu.rs:1441, H/modules/gameinput.rs:89 | P/panels/tequila/controls.rs:59, P/panels/tequila/controls.rs:98 | same — session override, dynamic, off or five colors |
| `Trigger strength` | F10 Controls | H/settings/menu.rs:1445, H/modules/gameinput.rs:89 | P/panels/tequila/controls.rs:60, P/panels/tequila/controls.rs:98 | same — session override, strong, medium, weak or off |
| `Controller speaker gain` | F10 Controls | H/settings/menu.rs:113 | P/panels/tequila/controls.rs:61 | differs — native adds a live −24 to +24 dB session control. Classic has the launcher setting |
| `MoveUp` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:441 | I/mnk.rs:341 | same — live rebind, default W |
| `MoveDown` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:442 | I/mnk.rs:342 | same — live rebind, default S |
| `MoveLeft` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:443 | I/mnk.rs:343 | same — live rebind, default A |
| `MoveRight` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:444 | I/mnk.rs:344 | same — live rebind, default D |
| `Sprint` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:445 | I/mnk.rs:345 | same — live rebind, default none |
| `Walk` | F10 Controls · bindings.ini | — | I/mnk.rs:346 | differs — extra native binding, unbound by default |
| `RT` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:446 | I/mnk.rs:347 | same — live rebind, default Mouse1 |
| `LT` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:447 | I/mnk.rs:348 | same — live rebind, default Mouse2 |
| `A` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:448 | I/mnk.rs:349 | same — live rebind, default Shift, Enter |
| `B` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:449 | I/mnk.rs:350 | same — live rebind, default R, Backspace |
| `X` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:450 | I/mnk.rs:351 | same — live rebind, default Space, X |
| `Y` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:451 | I/mnk.rs:352 | same — live rebind, default F |
| `LB` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:452 | I/mnk.rs:353 | same — live rebind, default Tab |
| `RB` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:453 | I/mnk.rs:354 | same — live rebind, default Q, Mouse5 |
| `LS` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:454 | I/mnk.rs:355 | same — live rebind, default Ctrl |
| `RS` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:455 | I/mnk.rs:356 | same — live rebind, default C, Mouse3 |
| `Focus` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:456 | I/mnk.rs:357 | same — live rebind, default CapsLock, Mouse4 |
| `Menu` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:457 | I/mnk.rs:358 | same — live rebind, default Esc |
| `View` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:458 | I/mnk.rs:359 | same — live rebind, default V |
| `DpadUp` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:459 | I/mnk.rs:360 | same — live rebind, default Up |
| `DpadDown` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:460 | I/mnk.rs:361 | same — live rebind, default Down |
| `DpadLeft` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:461 | I/mnk.rs:362 | same — live rebind, default Left |
| `DpadRight` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:462 | I/mnk.rs:363 | same — live rebind, default E, Right |
| `Horn` | F10 Controls · bindings.ini | H/modules/gameinput/mnk.rs:463 | I/mnk.rs:364 | same — live rebind, default N |
| `Handbrake` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:464 | I/mnk.rs:365 | same — live rebind, default Space |
| `AircraftYawLeft` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:465 | I/mnk.rs:366 | same — live rebind, default Q |
| `AircraftYawRight` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:466 | I/mnk.rs:367 | same — live rebind, default E |
| `AircraftPitchForward` | F10 Controls · bindings.ini | H/modules/gameinput/mnk.rs:467 | I/mnk.rs:368 | same — live rebind, default Shift |
| `AircraftPitchBack` | F10 Controls · bindings.ini | H/modules/gameinput/mnk.rs:468 | I/mnk.rs:369 | same — live rebind, default Ctrl |
| `AircraftGear` | F10 Controls · bindings.ini | H/modules/gameinput/mnk.rs:469 | I/mnk.rs:370 | same — live rebind, default G |
| `Headlights` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:470 | I/mnk.rs:371 | same — live rebind, default H |
| `QuickThrow` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:471 | I/mnk.rs:372 | same — live rebind, default G |
| `SwitchShoulder` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:472 | I/mnk.rs:373 | same — live rebind, default X |
| `Dive` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:473 | I/mnk.rs:374 | same — live rebind, default Ctrl |
| `VehicleAim` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:474 | I/mnk.rs:375 | same — live rebind, default Mouse2 |
| `RightStickMouse` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:475 | I/mnk.rs:376 | same — live rebind, default Alt |
| `LookUp` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:476 | I/mnk.rs:377 | same — live rebind, default I |
| `LookDown` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:477 | I/mnk.rs:378 | same — live rebind, default K |
| `LookLeft` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:478 | I/mnk.rs:379 | same — live rebind, default J |
| `LookRight` | F10 Controls · bindings.ini · launcher | H/modules/gameinput/mnk.rs:479 | I/mnk.rs:380 | same — live rebind, default L |
| `Reset controls` | F10 Controls | H/modules/gameinput/mnk.rs:1883 | I/mnk.rs:1953 | same — restores default bindings, startup-only options still require restart |

## F9, F11 and pause

F9 is read-only apart from cycling Off → Simple → Full → Off. Native imports the classic sampler, layout, alert rules and theme by path (N/tequila-overlay/src/overlay.rs:6–21). A shared layout does not guarantee the same counters. P/render/facts.rs feeds N/tequila-overlay/src/lib.rs. Some additional figures only appear in the legacy grid.

| Name | Where | Classic | Native | State |
|---|---|---|---|---|
| `Cycle panel` | F9 | G/overlay/perf.rs:83 | P/panels/tequila/mod.rs:44 | same — preserves history when expanding |
| `FPS and frame time` | F9 | G/overlay/tequila_perf.rs:1176 | N/tequila-overlay/src/lib.rs:68 | same — title frames and generated presents counted separately |
| `Render and output size` | F9 | G/overlay/tequila_perf.rs:1232 | P/render/facts.rs:20 | same — from current upscaler and output |
| `Upscaler and model` | F9 | G/overlay/tequila_perf.rs:1232 | P/render/facts.rs:24 | differs — model supplied, version absent |
| `Frame-time graph` | F9 | G/overlay/tequila_perf.rs:1282 | N/tequila-overlay/src/lib.rs:68 | same — shared frame history |
| `1% low` | F9 | G/overlay/tequila_perf.rs:1327 | N/tequila-overlay/src/overlay.rs:14 | same — shared tail calculation |
| `0.1% low` | F9 Full | G/overlay/tequila_perf.rs:1328 | N/tequila-overlay/src/overlay.rs:14 | same — shared tail calculation |
| `Longest frame` | F9 Full | G/overlay/tequila_perf.rs:1329 | N/tequila-overlay/src/overlay.rs:14 | same — shared samples |
| `Frame generation rate` | F9 Full | G/overlay/perf.rs:1071 | N/tequila-overlay/src/lib.rs:75 | same — measured presents over game rate, backend from native facts |
| `GPU utilization` | F9 | G/overlay/tequila_perf.rs:1442 | N/tequila-overlay/src/lib.rs:80 | same — sampled where available |
| `Copied MB/frame` | F9 legacy | G/overlay/perf.rs:1079 | N/tequila-overlay/src/lib.rs:82 | differs — native sends NaN, so the legacy GPU line can show NaN |
| `CPU utilization` | F9 Full | G/overlay/tequila_perf.rs:1443 | N/tequila-overlay/src/overlay.rs:14 | same — shared process and system sampling |
| `Busiest thread` | F9 Full | G/overlay/tequila_perf.rs:1444 | N/tequila-overlay/src/overlay.rs:14 | same — shared thread sample |
| `RAM` | F9 Full | G/overlay/tequila_perf.rs:1445 | N/tequila-overlay/src/lib.rs:306 | same — private resident memory |
| `VRAM used and target` | F9 | G/overlay/tequila_perf.rs:1477 | N/tequila-overlay/src/lib.rs:249 | differs — usage reported, classic target unavailable |
| `DXGI budget` | F9 Full | G/overlay/perf.rs:803 | N/tequila-overlay/src/lib.rs:269 | same — queried budget |
| `Memory pools` | F9 Full | G/overlay/tequila_perf.rs:1521 | N/tequila-overlay/src/lib.rs:443 | differs — total assigned to Other, no pool breakdown |
| `NoPool hint` | F9 legacy | G/overlay/perf.rs:962 | N/tequila-overlay/src/lib.rs:457 | does not apply natively — no classic pool accounting |
| `Shared GPU memory` | F9 Full | G/overlay/tequila_perf.rs:1529 | N/tequila-overlay/src/lib.rs:269 | same — nonlocal usage when large enough |
| `Reclaims` | F9 legacy | G/overlay/perf.rs:1111 | N/tequila-overlay/src/lib.rs:212 | does not apply natively — Windows handles residency |
| `Pipelines ready` | F9 Full | G/overlay/tequila_perf.rs:1541 | P/render/facts.rs:37 | same — native pipeline count |
| `Compiling and queued` | F9 Full | G/overlay/tequila_perf.rs:1537 | P/render/facts.rs:37 | differs — making is zero, outstanding work reported together |
| `Frame Warp status` | F9 Full | G/overlay/tequila_perf.rs:1548 | P/render/facts.rs:33 | differs — status and angle supplied, with_fg hardcoded true |
| `Input age` | F9 legacy | G/overlay/perf.rs:1361 | P/render/facts.rs:33 | same — age supplied |
| `Warp GPU time` | F9 legacy | G/overlay/perf.rs:1363 | P/render/facts.rs:33 | missing — GPU microseconds set to zero |
| `Limiter and alerts` | F9 / F10 | G/overlay/tequila_perf.rs:1377 | P/panels/tequila/mod.rs:33 | same — auto, always or off. Diagnosis limited to supplied measurements |
| `Dismiss / toggle limiter` | F11 | H/modules/gameinput.rs:559 | P/panels/tequila/mod.rs:49 | same — default panels, optional F1 mode has its own controls |
| `Settings` | Pause | — | P/achievements/pause.rs:855 | same — original title row retained. No classic Tequila pause injection found |
| `Achievements` | Pause | — | P/achievements/pause.rs:574 | differs — native addition when tracking and pause entries are enabled. Tracking defaults off |
| `Tequila menu` | Pause | — | P/achievements/pause.rs:1130 | differs — native addition. LARP_PAUSE_ENTRIES overrides the tracking default, opens after resuming |

## Presets and profiles

Launcher settings.ini writes and backup/restore are shared. Both readers consume the next launch, including after import. Specific keys and base Pro values are above. Console presets reset the Pro quality list except upscaler and the seven player preferences. Pro resets all Untested and listed picture-quality fields first. It preserves existing generation, generator, cap, first person, motion blur, Reflex and draw scale (L/settings.rs:362,391). Neither clears additional native keys. The console selection and the quality recipe are separate inputs.

| Name | Where | Classic | Native | State |
|---|---|---|---|---|
| `Series S` | Launcher Graphics | L/settings.rs:460 | P/settings/mod.rs:291 | same — Balanced, RR off, console quality defaults |
| `Series X` | Launcher Graphics | L/settings.rs:457 | P/settings/mod.rs:291 | same — Quality, high textures and decals, Ultra vehicle, ped and prop texture limits |
| `PS5 Pro` | Launcher Graphics | L/settings.rs:323 | P/settings/mod.rs:291 | same — NVIDIA RR and Beer from 11 GiB, high streaming from 14 GiB. Intel chooses XeSS, other known non-NVIDIA selects FSR. Unknown GPU leaves backend automatic. FG defaults off |
| `Restore previous settings` | Launcher Graphics | L/settings.rs:498 | P/settings/mod.rs:291 | same — backup restored for next start |
| `Import / export settings` | Launcher Share | L/settings.rs:406 | P/settings/mod.rs:291 | same — classic shareable keys exclude launch-only resolution, native-only keys are outside the shared list |
| `Custom` | Launcher CPU profile | L/cpu_profile.rs:144, L/process.rs:540 | P/engine/threads.rs:860 | differs — saved pair. Worker choice reaches native, no separate host async queue switch |
| `Auto` | Launcher CPU profile | L/cpu_profile.rs:105, L/process.rs:540 | P/engine/threads.rs:860 | differs — detected CPU or Auto workers and queue on. Worker choice reaches native, no separate host async queue switch |
| `X3D` | Launcher CPU profile | L/cpu_profile.rs:20, L/process.rs:540 | P/engine/threads.rs:860 | differs — 8 and off. Worker choice reaches native, no separate host async queue switch |
| `Intel P+E` | Launcher CPU profile | L/cpu_profile.rs:62, L/process.rs:540 | P/engine/threads.rs:860 | differs — 8 and off from 16 threads, otherwise 5 and on. Worker choice reaches native, no separate host async queue switch |
| `Safe` | Launcher CPU profile | L/cpu_profile.rs:25, L/process.rs:540 | P/engine/threads.rs:860 | differs — 5 and on. Worker choice reaches native, no separate host async queue switch |

## Launcher options

Names use the launcher configuration spelling for search. Paths and launch options are applied for the next process, unless noted. The shared launcher validates choices in L/config.rs:512–629 and sets defaults at L/config.rs:183. L/process.rs:330,365 clears the keys it manages and passes through other inherited switches. L/native.rs:146 mirrors CLI arguments, A/native.rs:306 sets child paths. The launcher is common to both engines. Runtime and package installation, mod enablement, backup and update actions do not become game preferences.

| Name | Where | Classic | Native | State |
|---|---|---|---|---|
| `game_dir` | Launcher Paths | L/config.rs:38, L/process.rs:384 | A/native.rs:306 | same — game root |
| `larp_exe` | Launcher Paths | L/config.rs:39, L/process.rs:358 | A/native.rs:44,169 | same — starter selects the engine |
| `data_dir` | Launcher Paths | L/config.rs:40, L/process.rs:397 | A/native.rs:307 | same — shared settings and player root |
| `cache_dir` | Launcher Paths | L/config.rs:41, L/process.rs:385 | A/native.rs:308 | same — cache root, separate native products |
| `bindings` | Launcher Paths | L/config.rs:42, L/process.rs:431 | I/mnk.rs:1277 | same — selected or generated bindings.ini |
| `shader_replace` | Launcher Paths | L/config.rs:43, L/process.rs:393 | P/render/theirs.rs:43 | differs — classic reads replacement files. Native controls its own bundled programs, no arbitrary directory import established |
| `engine` | Launcher Launch | L/config.rs:52, L/process.rs:526 | A/native.rs:44,169 | same — classic by default, Native available with classic fallback |
| `console` | Launcher Launch | L/config.rs:53, L/process.rs:644 | P/start.rs:106 | same — Series S or X, new profiles choose X on 12 GB class cards and above |
| `launch.resolution` | Launcher Launch | L/config.rs:54, L/process.rs:503 | N/larp-game/src/settings.rs:655 | same — default or named launch size, subject to ultrawide options |
| `skip_intro` | Launcher Launch | L/config.rs:55, L/process.rs:655 | L/native.rs:158, P/settings/mod.rs:436 | differs — default on. Native preserves all, unchecked leaves a saved skip_intro or inherited switch in force |
| `stream_budget` | Launcher Launch | L/config.rs:56, L/process.rs:646 | P/start.rs:133 | same — automatic or MiB converted to bytes at launch |
| `card_budget` | Launcher Launch | L/config.rs:57, L/process.rs:647 | P/rows.rs:111 | differs — accepts non-menu values, native u32 MiB versus larger classic u64 range |
| `kept_mips_mb` | Launcher Launch | L/config.rs:58, L/process.rs:624 | P/rows.rs:55 | does not apply natively — no classic retained mip pool |
| `texture_policy` | Launcher Launch | L/config.rs:59, L/process.rs:627 | P/rows.rs:55 | does not apply natively — classic off/vram/full policy runs on translated textures |
| `quad_prewarm` | Launcher Launch | L/config.rs:60, L/process.rs:630 | A/native/prepare.rs:1 | does not apply natively — classic quad variants only, default enabled above 32 GiB |
| `rain_barriers` | Launcher Launch | L/config.rs:65, L/process.rs:634 | P/rows.rs:59 | does not apply natively — off sent, no active classic reader found either |
| `ultimate_edition` | Launcher Launch | L/config.rs:66, L/process.rs:528 | P/start.rs:108 | same — off, adds 9PN4LLBR8RCH |
| `vice_city_pack` | Launcher Launch | L/config.rs:67, L/process.rs:529 | P/start.rs:108 | same — off, adds 9PLVSSH8849X |
| `dlss_preset` | Launcher Launch | L/config.rs:68, L/process.rs:506 | P/settings/mod.rs:146 | same — launcher letter or default, explicit model sent to DLSS. See environment row for automatic selection |
| `dlss_int8` | Launcher Launch | L/config.rs:69, L/process.rs:512 | P/render/unlock.rs:30 | same — off, auto precision/performance, M or L precision/performance |
| `rt` | Launcher Launch | L/config.rs:70, L/process.rs:516 | P/render/start.rs:1 | does not apply natively — launcher forces hardware. No classic RT backend selector here |
| `mip_bias` | Launcher Launch | L/config.rs:74, L/process.rs:517 | N/larp-game/src/settings.rs:566 | differs — classic custom float clamped to ±16, native accepts enumerated offsets −3 to +1 by 0.25. Other numbers may fall back to stable |
| `mip_bias_mode` | Launcher Launch | L/config.rs:80, L/process.rs:517 | P/render/mip_bias.rs:18 | same — stable default, auto, auto-soft, off. Native refreshes affected samplers as scale changes |
| `prepare_mode` | Launcher Launch | L/config.rs:81, L/process.rs:400 | A/native/prepare.rs:1 | does not apply natively — classic fast/balanced/full shader preparation, native makes a pack and prepares pipelines before play |
| `subrender_workers` | Launcher Launch | L/config.rs:82, L/process.rs:554 | P/engine/threads.rs:832 | same — Auto, 5–8, CPU profile can override. Auto keeps five below 16 logical processors |
| `cpu_profile` | Launcher Launch | L/config.rs:85, L/process.rs:541 | P/engine/threads.rs:860 | differs — custom default. Profile workers applied, separate compute queue setting absent |
| `lazy_pipelines` | Launcher Launch | L/config.rs:90, L/process.rs:561 | A/native/prepare.rs:1 | does not apply natively — classic lazy translation/preload policy, native has a separate precompile stage |
| `perf_overlay` | Launcher Launch | L/config.rs:91, L/process.rs:565 | N/tequila-overlay/src/overlay.rs:14 | same — off, or Full at startup. F9 cycles |
| `ultrawide` | Launcher Launch | L/config.rs:92, L/process.rs:521 | P/engine/wide.rs:35 | same — unchecked leaves automatic support for unlisted sizes. Explicit on loads uw-options.ini |
| `allow_tearing` | Launcher Launch | L/config.rs:93, L/process.rs:569 | P/render/screen.rs:775 | same — allowed by default subject to DXGI, VSync and FG restrictions |
| `vsync` | Launcher Launch | L/config.rs:94, L/process.rs:572 | P/render/refresh.rs:30 | differs — off by default, native sync_interval 1–4 takes precedence |
| `async_compute` | Launcher Launch | L/config.rs:95, L/process.rs:575 | P/engine/threads.rs:38 | missing — classic host queue defaults on, native has no LARP_ASYNC_COMPUTE queue selector. Title field is separate |
| `weather_fix` | Launcher Launch | L/config.rs:97, L/process.rs:587 | P/engine/weather.rs:1743 | same — default on, explicit 0 disables weather cycle fixes, independent of rain_fix |
| `ds_triggers` | Launcher Controls | L/config.rs:106, L/process.rs:591 | I/playstation.rs:150 | same — on, applied at startup |
| `ds_trigger_strength` | Launcher Controls | L/config.rs:107, L/process.rs:615 | I/playstation.rs:348 | same — strong, medium, weak or off, applied at startup |
| `ds_lightbar` | Launcher Controls | L/config.rs:108, L/process.rs:618 | I/xbox_led.rs:72 | same — dynamic, off or five colors, applied at startup |
| `xbox_led` | Launcher Controls | L/config.rs:109, L/process.rs:621 | I/xbox_led.rs:70 | same — auto, dynamic, off or five colors, applied at startup |
| `ds_haptics` | Launcher Controls | L/config.rs:110, L/process.rs:594 | I/haptics.rs:958 | same — on, applied at startup |
| `ds_speaker` | Launcher Controls | L/config.rs:111, L/process.rs:597 | I/haptics.rs:991 | same — on, applied at startup |
| `ds_police_radio` | Launcher Controls | L/config.rs:112, L/process.rs:600 | I/haptics.rs:996 | same — on, applied at startup |
| `ds_ps5_feel` | Launcher Controls | L/config.rs:113, L/process.rs:603 | I/haptics.rs:969 | same — auto, applied at startup |
| `ds_haptics_gain_db` | Launcher Controls | L/config.rs:114, L/process.rs:606 | I/haptics.rs:322 | same — −24…+24 dB, applied at startup |
| `ds_speaker_gain_db` | Launcher Controls | L/config.rs:115, L/process.rs:609 | I/haptics.rs:328 | same — −24…+24 dB, applied at startup |
| `ds_haptics_log` | Launcher Controls | L/config.rs:116, L/process.rs:612 | I/haptics.rs:985 | same — off, applied at startup |
| `dstorage_cache_gb` | Launcher Launch | L/config.rs:117, L/process.rs:637 | P/start.rs:117 | differs — unset 20 GiB in native vs 256 GiB BCPack in classic, zero disables |
| `use_mfg_unlocker` | Launcher Launch | L/config.rs:118, L/process.rs:485 | P/render/unlock.rs:53 | same — enabled by default when available and compatible, INT8 package takes precedence |
| `mfg_unlocker` | Launcher Launch | L/config.rs:119, L/process.rs:485 | P/render/unlock.rs:53 | same — optional external unlocker path, subject to checks |
| `theme.preset` | Launcher Appearance | L/config.rs:238, L/process.rs:242 | N/tequila-overlay/src/overlay.rs:20, A/native/window.rs:458 | same — shared Tequila overlay theme, additional F1 uses its own style |
| `theme.colors` | Launcher Appearance | L/config.rs:239, L/process.rs:270 | N/tequila-overlay/src/overlay.rs:20, A/native/window.rs:458 | same — shared Tequila overlay theme, additional F1 uses its own style |
| `Palette sunset` | Launcher Appearance | launcher/src/palette.ts:39 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color bg` | Launcher Appearance | launcher/src/palette.ts:45 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color bg-elevated` | Launcher Appearance | launcher/src/palette.ts:46 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color surface` | Launcher Appearance | launcher/src/palette.ts:47 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color surface-hover` | Launcher Appearance | launcher/src/palette.ts:48 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color border` | Launcher Appearance | launcher/src/palette.ts:49 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color border-strong` | Launcher Appearance | launcher/src/palette.ts:50 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color fg` | Launcher Appearance | launcher/src/palette.ts:51 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color fg-muted` | Launcher Appearance | launcher/src/palette.ts:52 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color fg-subtle` | Launcher Appearance | launcher/src/palette.ts:53 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color accent` | Launcher Appearance | launcher/src/palette.ts:54 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color accent-fg` | Launcher Appearance | launcher/src/palette.ts:55 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color ok` | Launcher Appearance | launcher/src/palette.ts:56 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color warn` | Launcher Appearance | launcher/src/palette.ts:57 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Color danger` | Launcher Appearance | launcher/src/palette.ts:58 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Palette obsidian` | Launcher Appearance | launcher/src/palette.ts:62 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Palette paper` | Launcher Appearance | launcher/src/palette.ts:85 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `Palette ink` | Launcher Appearance | launcher/src/palette.ts:108 | N/tequila-overlay/src/overlay.rs:20 | same — shared preset and override serialization |
| `discord.enabled` | Launcher Discord | L/config.rs:254 | L/config.rs:254 | same — launcher service, on and showing activity by default, IDs and URL blank by default |
| `discord.client_id` | Launcher Discord | L/config.rs:257 | L/config.rs:257 | same — launcher service, on and showing activity by default, IDs and URL blank by default |
| `discord.config_url` | Launcher Discord | L/config.rs:260 | L/config.rs:260 | same — launcher service, on and showing activity by default, IDs and URL blank by default |
| `discord.show_activity` | Launcher Discord | L/config.rs:261 | L/config.rs:261 | same — launcher service, on and showing activity by default, IDs and URL blank by default |
| `Language` | Launcher | launcher/src/i18n.ts:84 | launcher/src/i18n.ts:84 | same — stored in launcher, separate from game locale |
| `UI scale` | Launcher | launcher/src/main.ts:5275 | launcher/src/main.ts:5275 | same — Auto, 90, 100, 115 or 130% |

## Environment and build switches

One row per distinct name from launcher sources (including tests and translations), README, CHANGELOG and docs, including docs/notes/whiskey-switches.tsv. Also included are the environment names carried indirectly by the settings descriptors. Where gives a source naming it, often the launch assignment itself. Names are case-sensitive in this index. MANAGED_LARP_ENV_KEYS is a Rust identifier, not a variable. Test fixtures are retained to explain apparent switches. A single historical mention or cache-key list is not evidence that the engine reads a value.

Unless marked otherwise these are process-start or first-use inputs, not live environment watchers. A launcher-managed key can be cleared even if no replacement is sent. Switches read by the shared shader emitter affect the native **pack build** with native-pack enabled. A/native/programs.rs:16,23 calls larp-pack, C/larp-pack/src/lib.rs:174–183 incorporates effective translator settings in the recipe. They do not rewrite an already loaded pack. An emitter pass may still depend on hardware, program hash or selected translation path. “No reader” below means no active reader was located in the audited v0.6.0 sources, not proof that another build never used the name.

| Name | Where | Classic | Native | State |
|---|---|---|---|---|
| `LARP_ABI_WIDE_LOADS` | docs/notes/whiskey-switches.tsv:2 | C/larp-shader/src/emit/bitcode/opt.rs:147 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:147 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_ADA_FEEDBACK` | docs/notes/whiskey-switches.tsv:3 | C/larp-shader/src/emit/bitcode/opt.rs:987 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:987 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_AIM_VIGNETTE` | C/larp-game/src/settings.rs:959 | C/larp-game/src/settings.rs:959, H/settings.rs:297 | N/larp-game/src/settings.rs:982, P/settings/mod.rs:101, P/engine/small.rs:101 | same — startup override for aim_vignette |
| `LARP_ALIAS_TILED` | docs/RECOMMENDED_CONFIG.md:30 | G/poolheap.rs:1947 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_ARRAY_VIEWS` | docs/notes/whiskey-switches.tsv:4 | G/draw.rs:12694 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_ASYNC_COMPUTE` | L/process.rs:575 | G/queues.rs:93 | P/rows.rs:56,57, P/engine/threads.rs:38 | missing — classic host queue defaults on, native has no LARP_ASYNC_COMPUTE queue selector. Title field is separate |
| `LARP_ASYNC_DEP_SCHED` | docs/notes/whiskey-switches.tsv:5 | docs/notes/whiskey-switches.tsv:5 | — | does not apply natively — no active classic reader found |
| `LARP_ASYNC_NARROW_DEPS` | docs/notes/whiskey-switches.tsv:6 | docs/notes/whiskey-switches.tsv:6 | — | does not apply natively — no active classic reader found |
| `LARP_AUDIO_DEVICE_MS` | docs/notes/native-patch-parity.md:168 | H/modules/audio/device.rs:84 | N/tequila-sound/src/endpoint.rs:188 | missing — shared WASAPI buffer floor up to 200 ms, distinct from decoder buffering |
| `LARP_BARRIER_BATCH` | docs/notes/whiskey-switches.tsv:104 | docs/notes/whiskey-switches.tsv:104 | — | does not apply natively — no active classic reader found |
| `LARP_BG_ECORES` | CHANGELOG.md:422 | C/larp-core/src/thread_policy.rs:1751 | P/engine/placement.rs:260 | same — background placement policy with automatic, force and disable modes |
| `LARP_BINDLESS_WIDE` | docs/notes/whiskey-switches.tsv:7 | C/larp-shader/src/emit/bitcode/opt.rs:9862 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:9862 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_BIND_CLOCK` | docs/notes/whiskey-switches.tsv:105 | docs/notes/whiskey-switches.tsv:105 | — | does not apply natively — no active classic reader found |
| `LARP_BOUNDED_ROOT_BYTES` | docs/notes/whiskey-switches.tsv:8 | C/larp-shader/src/emit/lower.rs:14394 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:14394 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_BUNDLE_RUNS` | docs/notes/whiskey-switches.tsv:9 | G/draw.rs:12429 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_BUNDLE_SUBRANGES` | docs/notes/whiskey-switches.tsv:10 | G/draw.rs:2466 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_BUNDLE_TABLE_SRVS` | docs/notes/whiskey-switches.tsv:11 | C/larp-shader/src/emit/abi.rs:582 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/abi.rs:582 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_BUS_TRACE` | docs/notes/whiskey-switches.tsv:106 | docs/notes/whiskey-switches.tsv:106 | — | does not apply natively — no active classic reader found |
| `LARP_CACHE_DIR` | L/process.rs:385 | C/larp-core/src/config.rs:28 | N/larp-core/src/config.rs:28 | same — derived cache root passed to the child |
| `LARP_CAPTURE` | docs/visual-regression.md:12 | G/capture.rs:18 | P/render/screen.rs:1 | missing — output directory, automatic captures at powers of two. Native screenshots lack this capture control |
| `LARP_CAPTURE_FRAMES` | docs/visual-regression.md:20 | G/capture.rs:45 | P/render/screen.rs:1 | missing — frame list or triggered burst length, one by default. Native screenshots lack this capture control |
| `LARP_CAPTURE_FULLRES` | docs/visual-regression.md:13 | G/capture.rs:31 | P/render/screen.rs:1 | missing — full resolution, nonempty except 0. Native screenshots lack this capture control |
| `LARP_CAPTURE_ROUTE_EVERY` | docs/notes/whiskey-switches.tsv:107 | docs/notes/whiskey-switches.tsv:107 | — | does not apply natively — no active classic reader found |
| `LARP_CAPTURE_SCENE` | docs/visual-regression.md:9 | G/capture.rs:26 | P/render/screen.rs:1 | missing — read the scene plane, nonempty except 0. Native screenshots lack this capture control |
| `LARP_CAPTURE_UHD_TARGETS` | docs/notes/whiskey-switches.tsv:12 | docs/notes/whiskey-switches.tsv:12 | — | does not apply natively — no active classic reader found |
| `LARP_CAPTURE_WORLD` | docs/visual-regression.md:14 | G/capture.rs:226 | P/render/screen.rs:1 | missing — presence enables the world timeline. Native screenshots lack this capture control |
| `LARP_CAPTURE_WORLD_EVERY` | docs/visual-regression.md:15 | G/capture.rs:261 | P/render/screen.rs:1 | missing — positive timeline stride, default eight frames. Native screenshots lack this capture control |
| `LARP_CARD_BUDGET_MB` | L/native.rs:151 | L/process.rs:647 | P/rows.rs:111 | differs — native accepts arbitrary positive u32 MiB, classic CLI allows larger u64 values. Zero restores automatic |
| `LARP_CARD_TIMES` | docs/cpu-replay.md:52 | G/cardzones.rs:131 | P/render/facts.rs:1 | missing — GPU time report by category |
| `LARP_CARD_TIMES_FILE` | docs/notes/whiskey-switches.tsv:13 | docs/notes/whiskey-switches.tsv:13 | — | does not apply natively — no active classic reader found |
| `LARP_COALESCE_LIST_BARRIERS` | docs/notes/whiskey-switches.tsv:14 | G/barriers.rs:2467 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_COLD_PSO_EVICT` | docs/notes/native-patch-parity.md:312 | G/pipeline/created.rs:1238 | P/render/start.rs:109 | same — opt-in release of cold pipelines in each renderer |
| `LARP_COMPACT_TABLES` | CHANGELOG.md:330 | C/larp-shader/src/emit/abi.rs:41 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/abi.rs:41 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_CONSOLE` | L/native.rs:148 | L/process.rs:644 | P/start.rs:106 | same — Series S or X, new profiles choose X on 12 GB class cards and above |
| `LARP_CREATED_SHADERS` | docs/notes/whiskey-switches.tsv:15 | docs/notes/whiskey-switches.tsv:15 | — | does not apply natively — no active classic reader found |
| `LARP_CROWD_DENSITY` | C/larp-game/src/settings.rs:999 | C/larp-game/src/settings.rs:999, H/settings.rs:297 | N/larp-game/src/settings.rs:1022, P/settings/mod.rs:101 | same — 0–1.5 or percent |
| `LARP_CULL_TRACE` | CHANGELOG.md:304 | G/culltrace.rs:39 | P/render/facts.rs:1 | missing — classic culling trace |
| `LARP_CUT_BATCH` | docs/notes/whiskey-switches.tsv:16 | docs/notes/whiskey-switches.tsv:16 | — | does not apply natively — no active classic reader found |
| `LARP_CUT_PSO_PRELOAD` | docs/notes/whiskey-switches.tsv:17 | G/pipeline/make.rs:2431 | A/native/prepare.rs:1 | does not apply natively — classic on-demand pipeline or translation step replaced by pack preparation |
| `LARP_CUT_TRACE` | docs/notes/whiskey-switches.tsv:18 | docs/notes/whiskey-switches.tsv:18 | — | does not apply natively — no active classic reader found |
| `LARP_D3D12_DRED` | docs/notes/native-launcher-options.md:61 | G/host.rs:5131 | P/render/crash.rs:46 | differs — launcher recovery requests hw in classic and faults in native. Native records fewer details in faults mode |
| `LARP_DARK_EDGES` | C/larp-game/src/settings.rs:969 | C/larp-game/src/settings.rs:969, H/settings.rs:297 | N/larp-game/src/settings.rs:992, P/settings/mod.rs:101 | same — startup override for dark_edges |
| `LARP_DATA_DIR` | L/process.rs:397 | C/larp-core/src/config.rs:29 | N/larp-core/src/config.rs:29 | same — shared data root |
| `LARP_DEFER_LISTS` | CHANGELOG.md:106 | G/list/thin.rs:73 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_DEPTH_OF_FIELD` | C/larp-game/src/settings.rs:913 | C/larp-game/src/settings.rs:913, H/settings.rs:297 | N/larp-game/src/settings.rs:936, P/settings/mod.rs:101 | same — startup override for depth_of_field |
| `LARP_DETILE_BATCH` | docs/notes/whiskey-switches.tsv:108 | docs/notes/whiskey-switches.tsv:108 | — | does not apply natively — no active classic reader found |
| `LARP_DIRECT_SLABS` | docs/notes/whiskey-switches.tsv:109 | docs/notes/whiskey-switches.tsv:109 | — | does not apply natively — no active classic reader found |
| `LARP_DIRTY_MIPS` | docs/notes/whiskey-switches.tsv:19 | docs/notes/whiskey-switches.tsv:19 | — | does not apply natively — no active classic reader found |
| `LARP_DISABLE_ECOQOS` | docs/notes/whiskey-switches.tsv:20 | H/modules/placement.rs:961 | P/engine/placement.rs:306 | same — EcoQoS policy, 0 or allow keeps Windows behavior |
| `LARP_DISPLAY_MODE` | C/larp-game/src/settings.rs:664 | C/larp-game/src/settings.rs:664, H/settings.rs:297 | N/larp-game/src/settings.rs:687, P/settings/mod.rs:101 | same — startup override for display_mode |
| `LARP_DISPLAY_TRACE` | docs/notes/whiskey-switches.tsv:110 | docs/notes/whiskey-switches.tsv:110 | — | does not apply natively — no active classic reader found |
| `LARP_DLSS_INT8` | L/process.rs:512 | G/framewarp/mfg.rs:1115 | P/render/unlock.rs:44 | same — opt-in INT8 package with auto/M/L and precision/performance choices |
| `LARP_DLSS_INT8_DIR` | L/process.rs:513 | G/streamline.rs:587 | P/render/unlock.rs:78 | same — alternate package folder, used when requested |
| `LARP_DLSS_PATH` | L/process.rs:453 | G/dlss.rs:1047 | P/render/nvidia_files.rs:30 | same — DLSS library search path |
| `LARP_DLSS_PRESET` | L/process.rs:506 | G/dlss.rs:882 | P/settings/mod.rs:146 | differs — launcher letters supported, common M/K card default. Classic accepts any u32, native 0–15 or A–O and auto |
| `LARP_DLSS_SANITIZE` | CHANGELOG.md:180 | G/dlss/sanitize.rs:161 | P/render/dlss_inputs.rs:178 | same — input cleanup enabled by default |
| `LARP_DRAWN_LEDGER` | docs/notes/whiskey-switches.tsv:111 | docs/notes/whiskey-switches.tsv:111 | — | does not apply natively — no active classic reader found |
| `LARP_DRAW_SCALE` | C/larp-game/src/settings.rs:989 | C/larp-game/src/settings.rs:989, H/settings.rs:297 | N/larp-game/src/settings.rs:1012, P/settings/mod.rs:101 | same — 0.2–1.5 or percent |
| `LARP_DRIVER_THREADS` | docs/notes/native-larpsandwich.md:10 | docs/notes/native-larpsandwich.md:10 | P/render/driver.rs:266 | differs — native-only driver thread policy, 0 disables |
| `LARP_DSTORAGE_CACHE_GB` | L/process.rs:637 | H/modules/dstorage/store.rs:438 | P/start.rs:117 | differs — unset 20 GiB in native vs 256 GiB BCPack in classic, zero disables |
| `LARP_DSTORAGE_LOW_IO_PRIO` | CHANGELOG.md:107 | H/modules/dstorage.rs:350 | P/system/store.rs:1 | missing — low I/O priority for bulk reads, default off, suppressed under Wine |
| `LARP_DSTORAGE_POOL` | docs/notes/whiskey-switches.tsv:112 | docs/notes/whiskey-switches.tsv:112 | — | does not apply natively — no active classic reader found |
| `LARP_DSTORAGE_PREFETCH` | docs/RECOMMENDED_CONFIG.md:17 | H/modules/dstorage.rs:1176 | P/system/store.rs:1 | missing — classic DirectStorage prefetch is on unless 0/off/false, no matching native control |
| `LARP_DS_HAPTICS` | L/process.rs:594 | H/modules/gameinput/haptics.rs:949 | I/haptics.rs:958 | same — on, applied at startup |
| `LARP_DS_LIGHTBAR` | L/process.rs:618 | H/modules/gameinput/xbox_led.rs:72 | I/xbox_led.rs:72 | same — dynamic, off or five colors, applied at startup |
| `LARP_DS_POLICE_RADIO` | L/process.rs:600 | H/modules/gameinput/haptics.rs:1027 | I/haptics.rs:996 | same — on, applied at startup |
| `LARP_DS_PS5_FEEL` | L/process.rs:603 | H/modules/gameinput/haptics.rs:960 | I/haptics.rs:969 | same — auto, applied at startup |
| `LARP_DS_SPEAKER` | L/process.rs:597 | H/modules/gameinput/haptics.rs:1022 | I/haptics.rs:991 | same — on, applied at startup |
| `LARP_DS_SPEAKER_GAIN_DB` | L/process.rs:609 | H/modules/gameinput/haptics.rs:327 | I/haptics.rs:328 | same — −24…+24 dB, applied at startup |
| `LARP_DS_TRIGGERS` | L/process.rs:591 | H/modules/gameinput/playstation.rs:152 | I/playstation.rs:150 | same — on, applied at startup |
| `LARP_DS_TRIGGER_STRENGTH` | L/process.rs:615 | H/modules/gameinput/playstation.rs:366 | I/playstation.rs:348 | same — strong, medium, weak or off, applied at startup |
| `LARP_EARLY_DEPTH_RECOVER` | docs/notes/whiskey-switches.tsv:21 | C/larp-shader/src/emit/shader.rs:1914 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/shader.rs:1914 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_EMIT_DUMP` | docs/TEQUILA_v0.3.0_REPORT.md:610 | A/translate.rs:632 | A/native/prepare.rs:1 | does not apply natively — classic on-demand pipeline or translation step replaced by pack preparation |
| `LARP_ENGINE` | L/process.rs:526 | L/process.rs:526 | A/native.rs:44,169 | same — starter selection, classic/native/auto, consumed before child launch |
| `LARP_EXACT_REFILLS` | docs/notes/whiskey-switches.tsv:22 | docs/notes/whiskey-switches.tsv:22 | — | does not apply natively — no active classic reader found |
| `LARP_EXACT_VIEW_ID` | docs/notes/whiskey-switches.tsv:23 | C/larp-shader/src/emit/bitcode/opt.rs:191 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:191 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_EXEC_CLEANUP` | docs/notes/whiskey-switches.tsv:24 | C/larp-shader/src/emit/bitcode/opt.rs:2380 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:2380 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_EXEC_EDGES` | docs/notes/whiskey-switches.tsv:25 | C/larp-shader/src/emit/bitcode/opt.rs:9486 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:9486 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_F1_FAST_SCAN` | CHANGELOG.md:114 | C/larp-shader/src/emit/mod.rs:2875 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/mod.rs:2875 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_FENCE_PATHS` | CHANGELOG.md:332 | G/host.rs:8910 | P/render/facts.rs:1 | missing — fence path diagnostic |
| `LARP_FG_COMPACT` | docs/notes/whiskey-switches.tsv:27 | docs/notes/whiskey-switches.tsv:27 | — | does not apply natively — no active classic reader found |
| `LARP_FG_HITCH_RESET` | docs/notes/native-patch-parity.md:240 | G/dlssfg.rs:2540 | P/render/generate.rs:579 | same — opt-in stall reset for generated frames |
| `LARP_FINITE_BLOOM` | docs/RECOMMENDED_CONFIG.md:19 | C/larp-shader/src/emit/lower.rs:595 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:595 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_FIRST_PERSON` | C/larp-game/src/settings.rs:923 | C/larp-game/src/settings.rs:923, H/settings.rs:297 | N/larp-game/src/settings.rs:946, P/settings/mod.rs:101 | differs — same on/off and 0/1, native also accepts boolean words |
| `LARP_FOG_TILE_BOUNDS` | docs/notes/whiskey-switches.tsv:28 | docs/notes/whiskey-switches.tsv:28 | — | does not apply natively — no active classic reader found |
| `LARP_FORWARD_RAW_LANES` | docs/notes/whiskey-switches.tsv:29 | C/larp-shader/src/emit/bitcode/opt.rs:2622 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:2622 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_FRAMEHEAP_PROBE` | docs/notes/whiskey-switches.tsv:113 | docs/notes/whiskey-switches.tsv:113 | — | does not apply natively — no active classic reader found |
| `LARP_FRAME_GENERATION` | C/larp-game/src/settings.rs:853 | C/larp-game/src/settings.rs:853, H/settings.rs:297 | N/larp-game/src/settings.rs:876, P/settings/mod.rs:101 | same — 0 off, 1 or 2 means 2×, 3 or 4 sets that multiplier. XeSS timing differs as above |
| `LARP_FRAME_GENERATION_EVEN` | docs/notes/native-larpsandwich.md:12 | docs/notes/native-larpsandwich.md:12 | P/render/generate.rs:644 | differs — native spacing enabled by default, 0 disables. No classic switch found |
| `LARP_FRAME_GENERATOR` | C/larp-game/src/settings.rs:863 | C/larp-game/src/settings.rs:863, H/settings.rs:297 | N/larp-game/src/settings.rs:886, P/settings/mod.rs:101 | differs — same 1–3, native generic parser accepts boolean words too, XeSS timing differs |
| `LARP_FRAME_RATE` | C/larp-game/src/settings.rs:741 | C/larp-game/src/settings.rs:741, H/settings.rs:297 | N/larp-game/src/settings.rs:764, P/settings/mod.rs:101 | same — integer 1–1000 |
| `LARP_FRAME_TIMES` | docs/TEQUILA_v0.3.0_REPORT.md:118 | G/host.rs:21289 | P/render/facts.rs:1 | missing — per-frame timing diagnostic |
| `LARP_FRAME_WARP_EDGE_PAD` | docs/frame-warp.md:11 | G/framewarp.rs:475 | P/render/warp.rs:121 | same — 96 pixels, numeric 0–256 rounded down to 8 |
| `LARP_FRAME_WARP_FG_FIELD` | docs/frame-warp.md:13 | G/framewarp.rs:456 | P/render/warp.rs:120 | same — DLSS-G displacement field on unless disabled |
| `LARP_FRAME_WARP_KEEP_UI` | docs/notes/native-patch-parity.md:309 | docs/notes/native-patch-parity.md:309 | P/engine/budget.rs:31 | does not apply natively — removed in classic, native separates the UI |
| `LARP_FRAME_WARP_MAX_DEG` | docs/frame-warp.md:33 | C/larp-game/src/settings.rs:893, H/settings.rs:297 | N/larp-game/src/settings.rs:916, P/settings/mod.rs:101, P/render/warp.rs:68 | differs — renderer clamps 0.5–15 in both. Native settings reject out-of-range before locking F10 so an apparently editable row can still be overridden |
| `LARP_FRAME_WARP_ORBIT` | docs/frame-warp.md:9 | G/framewarp.rs:323 | P/render/warp.rs:117 | same — camera orbit tuning parsed on first use |
| `LARP_FRAME_WARP_PITCH` | docs/frame-warp.md:10 | G/framewarp.rs:324 | P/render/warp.rs:117 | same — camera pitch tuning parsed on first use |
| `LARP_FRAME_WARP_WITH_FG` | docs/frame-warp.md:12 | G/framewarp.rs:302 | P/render/warp.rs:119 | same — on unless disabled, DLSS generation only |
| `LARP_FSR_PATH` | L/process.rs:454 | G/ffx.rs:427 | P/render/fsr.rs:265 | same — alternate FSR library location |
| `LARP_FULL_VIEW_CLEAR` | docs/notes/whiskey-switches.tsv:30 | docs/notes/whiskey-switches.tsv:30 | — | does not apply natively — no active classic reader found |
| `LARP_GAME_DIR` | L/process.rs:384 | C/larp-core/src/config.rs:30 | A/native.rs:306 | same — game root handed to child |
| `LARP_GAME_LANGUAGE` | launcher/src/locales/fr.ts:1333 | H/modules/kernel.rs:554 | P/system/title.rs:111 | same — Windows locale fallback, auto/default/system, ≤32 ASCII tag characters, underscores normalized. Launcher reference is translation text |
| `LARP_GAME_PRIORITY` | docs/notes/native-larpsandwich.md:27 | docs/notes/native-larpsandwich.md:27 | — | does not apply natively — no active classic reader found |
| `LARP_GFX_REG_OPT` | docs/notes/whiskey-switches.tsv:31 | C/larp-shader/src/emit/bitcode/opt.rs:210 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:210 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_GPU_CRASH_DETAILS` | L/process.rs:945 | L/process.rs:945 | L/process.rs:945 | same — launcher 0 prevents automatic extra crash logging |
| `LARP_GRAPH_CAPS` | docs/notes/whiskey-switches.tsv:32 | docs/notes/whiskey-switches.tsv:32 | — | does not apply natively — no active classic reader found |
| `LARP_GRAPH_DIR` | docs/notes/whiskey-switches.tsv:33 | docs/notes/whiskey-switches.tsv:33 | — | does not apply natively — no active classic reader found |
| `LARP_GRAPH_SHADERS` | docs/notes/whiskey-switches.tsv:34 | docs/notes/whiskey-switches.tsv:34 | — | does not apply natively — no active classic reader found |
| `LARP_HALF_INDEX` | docs/notes/whiskey-switches.tsv:35 | C/larp-shader/src/emit/bitcode/opt.rs:9566 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:9566 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_HAPTICS_GAIN_DB` | L/process.rs:606 | H/modules/gameinput/haptics.rs:320 | I/haptics.rs:322 | same — −24…+24 dB, applied at startup |
| `LARP_HAPTICS_LOG` | L/process.rs:612 | H/modules/gameinput/haptics.rs:976 | I/haptics.rs:985 | same — off, applied at startup |
| `LARP_HDR` | C/larp-game/src/settings.rs:674 | C/larp-game/src/settings.rs:674, H/settings.rs:297 | N/larp-game/src/settings.rs:697, P/settings/mod.rs:101 | same — startup override for hdr |
| `LARP_HDR_ALIAS_GUARD` | docs/notes/whiskey-switches.tsv:114 | docs/notes/whiskey-switches.tsv:114 | — | does not apply natively — no active classic reader found |
| `LARP_HDR_PAPER_WHITE` | docs/notes/native-patch-parity.md:294 | C/larp-game/src/settings.rs:731, H/settings.rs:297 | N/larp-game/src/settings.rs:754, P/settings/mod.rs:101 | same — finite, clamped 80–500 |
| `LARP_HEAP_AHEAD` | CHANGELOG.md:177 | G/heapahead.rs:76 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_HEAP_DIRECT` | docs/RECOMMENDED_CONFIG.md:17 | G/heapfeed/direct.rs:112 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_HEAP_FIRST_PUBLISH` | docs/TEQUILA_v0.3.0_REPORT.md:350 | docs/TEQUILA_v0.3.0_REPORT.md:350 | — | does not apply natively — no active classic reader found |
| `LARP_HEAP_PICKS_BULK` | docs/notes/whiskey-switches.tsv:115 | docs/notes/whiskey-switches.tsv:115 | — | does not apply natively — no active classic reader found |
| `LARP_HEAP_RECOVER` | docs/RECOMMENDED_CONFIG.md:19 | G/heapfeed.rs:504 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_HEAP_SCAN_FAST` | docs/notes/whiskey-switches.tsv:116 | docs/notes/whiskey-switches.tsv:116 | — | does not apply natively — no active classic reader found |
| `LARP_HEAP_SCAN_ONCE` | docs/notes/whiskey-switches.tsv:117 | docs/notes/whiskey-switches.tsv:117 | — | does not apply natively — no active classic reader found |
| `LARP_HEAP_SCAN_SHADOW_CACHE` | docs/notes/whiskey-switches.tsv:118 | docs/notes/whiskey-switches.tsv:118 | — | does not apply natively — no active classic reader found |
| `LARP_HEAT_HAZE` | C/larp-game/src/settings.rs:979 | C/larp-game/src/settings.rs:979, H/settings.rs:297 | N/larp-game/src/settings.rs:1002, P/settings/mod.rs:101 | same — startup override for heat_haze |
| `LARP_HITCH_MS` | docs/RECOMMENDED_CONFIG.md:32 | A/hooks.rs:1647 | P/render/facts.rs:1 | missing — hook timing warning at 65 ms by default, zero disables |
| `LARP_INDIRECT_HEADROOM` | CHANGELOG.md:292 | G/indirect.rs:613 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_INDIRECT_WARM` | docs/notes/whiskey-switches.tsv:119 | docs/notes/whiskey-switches.tsv:119 | — | does not apply natively — no active classic reader found |
| `LARP_INFLATE_CACHE_MB` | CHANGELOG.md:408 | H/modules/dstorage/inflate_cache.rs:241 | P/system/store.rs:1 | missing — separate in-memory zlib cache, 0 to 2048 MiB. Classic chooses 0/192/256/768 by RAM |
| `LARP_INPUT_CASTS` | docs/notes/whiskey-switches.tsv:36 | C/larp-shader/src/emit/bitcode/opt.rs:9823 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:9823 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_IN_WORLD_PIPELINE_WORKERS` | CHANGELOG.md:425 | G/pipeline/make.rs:3899 | P/render/start.rs:44 | missing — classic in-world worker cap, minimum one. Native has no such override |
| `LARP_JOINED_TABLES` | docs/notes/whiskey-switches.tsv:37 | C/larp-shader/src/emit/lower.rs:14144 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:14144 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_KEEP_DRAWN_PIPELINES` | CHANGELOG.md:294 | CHANGELOG.md:294 | — | does not apply natively — retired, CHANGELOG.md:294 |
| `LARP_KEEP_GRAPHICS_PIPELINES` | docs/RECOMMENDED_CONFIG.md:12 | G/pipeline/make.rs:301 | P/rows.rs:126 | differs — only a comment in native menu template. Native pipeline_release is a separate control |
| `LARP_KEEP_MIN_FREE_MB` | docs/RECOMMENDED_CONFIG.md:12 | G/pipeline/make.rs:309 | A/native.rs:69, A/native.rs:598 | missing — classic retention and unpacked store floor, distinct from the fixed 4 GiB native preparation reserve |
| `LARP_KEEP_WORLD_LOAD` | CHANGELOG.md:294 | CHANGELOG.md:294 | — | does not apply natively — retired, CHANGELOG.md:294 |
| `LARP_KEPT_MIPS_MB` | L/process.rs:624 | G/mips.rs:3797 | P/rows.rs:55 | does not apply natively — no classic retained mip pool |
| `LARP_LATEWARP_PATH` | docs/frame-warp.md:25 | G/dlss.rs:1050 | P/render/nvidia_files.rs:31 | differs — both search for the library. Native tries NGX by default, classic needs backend ngx |
| `LARP_LAZY_DRAWN_REPLAY` | docs/visual-regression.md:58 | G/pipeline/make.rs:2498 | A/native/prepare.rs:1 | does not apply natively — classic on-demand pipeline or translation step replaced by pack preparation |
| `LARP_LAZY_PIPELINES` | L/process.rs:561 | G/pipeline/make.rs:2354 | A/native/prepare.rs:1 | does not apply natively — classic lazy translation/preload policy, native has a separate precompile stage |
| `LARP_LEGACY_MUL_FAST` | CHANGELOG.md:331 | C/larp-shader/src/emit/bitcode/opt.rs:11076 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:11076 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_LIGHTING_GATES` | docs/notes/whiskey-switches.tsv:38 | C/larp-shader/src/emit/bitcode/opt/guarded.rs:63 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt/guarded.rs:63 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_LIST_TYPE_GUARD` | CHANGELOG.md:327 | G/host.rs:3654 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_LOCAL_INPUTS` | docs/notes/whiskey-switches.tsv:39 | C/larp-shader/src/emit/bitcode/opt.rs:2665 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:2665 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_LOCAL_LANE_READS` | docs/notes/whiskey-switches.tsv:40 | C/larp-shader/src/emit/lower.rs:17049 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:17049 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_LOCAL_WAVE_BODY` | CHANGELOG.md:343 | C/larp-shader/src/emit/by_hash.rs:782 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/by_hash.rs:782 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_LOCK_SHARD` | CHANGELOG.md:204 | A/hooks.rs:2179 | P/rows.rs:56 | does not apply natively — switch for the classic per-block global table bind hook |
| `LARP_LOG` | L/process.rs:373 | C/larp-core/src/logging.rs:78 | N/larp-core/src/logging.rs:71 | same — log filter, launcher requests info |
| `LARP_LOG_FILE` | L/native.rs:162 | C/larp-core/src/logging.rs:83 | A/native.rs:347 | differs — separate native and preparation suffixes beside starter log |
| `LARP_LOOP_LIGHTING_GATES` | docs/notes/whiskey-switches.tsv:41 | C/larp-shader/src/emit/bitcode/opt/guarded.rs:80 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt/guarded.rs:80 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_LOOP_REPORT` | docs/TEQUILA_v0.3.0_REPORT.md:81 | G/loopreport.rs:42, C/larp-shader/src/emit/mod.rs:217 | P/render/facts.rs:1 | missing — shader diagnostics alone do not provide the runtime loop report |
| `LARP_MATERIAL_READS` | docs/notes/whiskey-switches.tsv:42 | C/larp-shader/src/emit/bitcode/opt.rs:2571 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:2571 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_MESH_THREAD_BOUNDS` | docs/notes/whiskey-switches.tsv:43 | C/larp-shader/src/emit/lower.rs:10225 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:10225 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_MFG_UNLOCKER` | L/process.rs:485 | G/framewarp/mfg.rs:89 | P/render/unlock.rs:53 | same — external package selector subject to INT8 compatibility |
| `LARP_MIPS_PRERECORD` | docs/notes/whiskey-switches.tsv:120 | docs/notes/whiskey-switches.tsv:120 | — | does not apply natively — no active classic reader found |
| `LARP_MIP_BIAS` | L/process.rs:517 | G/mip_bias.rs:40 | N/larp-game/src/settings.rs:566 | differs — classic custom float clamped to ±16, native accepts enumerated offsets −3 to +1 by 0.25. Other numbers may fall back to stable |
| `LARP_MIP_HEAP_INDEX` | docs/RECOMMENDED_CONFIG.md:17 | G/mips/maintenance.rs:261 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_MNK_BINDINGS` | L/process.rs:431 | H/modules/gameinput/mnk.rs:1314 | I/mnk.rs:1277 | same — path to the bindings file including live rebind writes |
| `LARP_MODS_DIR` | docs/mods.md:25 | A/mods.rs:178 | P/mods.rs:238 | same — extra mods directory at startup |
| `LARP_MODS_KEEP_JOB_HOOKS` | CHANGELOG.md:181 | A/mods.rs:280 | P/mods.rs:255 | same — explicit override for mod compatibility exclusions |
| `LARP_NEXTGEN_CODEGEN` | docs/notes/whiskey-switches.tsv:44 | C/larp-shader/src/emit/bitcode/opt.rs:156 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:156 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_NO_MODS` | docs/mods.md:43 | C/larp-modman/src/lib.rs:31 | P/mods.rs:234 | same — suppresses mod discovery |
| `LARP_NO_TEARING` | L/process.rs:569 | G/host.rs:22260 | P/render/screen.rs:775 | same — suppresses tearing where available, off unless requested |
| `LARP_NR_DIRECT_LEGACY` | CHANGELOG.md:178 | G/dlss/nr.rs:260 | P/render/neural.rs:580 | differs — legacy selector has native guard-specific handling, distinct neural backend |
| `LARP_OBJECT_DEDUP` | docs/RECOMMENDED_CONFIG.md:17 | G/texevents.rs:5541 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_OBJECT_DELTA` | docs/notes/whiskey-switches.tsv:121 | docs/notes/whiskey-switches.tsv:121 | — | does not apply natively — no active classic reader found |
| `LARP_OBJECT_REPEAT_AUDIT` | docs/notes/whiskey-switches.tsv:122 | docs/notes/whiskey-switches.tsv:122 | — | does not apply natively — no active classic reader found |
| `LARP_OBJECT_SLAB` | docs/TEQUILA_v0.3.0_REPORT.md:350 | G/bufobj.rs:82 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_OVERLAY_THEME` | L/process.rs:433 | G/overlay/theme.rs:542 | N/tequila-overlay/src/overlay.rs:20, A/native/window.rs:458 | same — shared parser and preparation window. Optional F1 has a separate style |
| `LARP_OWNED` | L/process.rs:535 | H/modules/xstore.rs:154 | P/start.rs:108 | same — comma-separated local product IDs |
| `LARP_P11_SPLIT` | CHANGELOG.md:80 | A/subrender.rs:4548 | P/engine/split.rs:1847 | same — optional phase split with expanded workers |
| `LARP_PACKED_SHIFTS` | docs/notes/whiskey-switches.tsv:46 | C/larp-shader/src/emit/lower.rs:15168 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:15168 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_PAIRED_SHADOWS` | docs/notes/whiskey-switches.tsv:47 | docs/notes/whiskey-switches.tsv:47 | — | does not apply natively — no active classic reader found |
| `LARP_PANEL_OPACITY` | C/larp-game/src/settings.rs:1136 | C/larp-game/src/settings.rs:1136, H/settings.rs:297 | N/larp-game/src/settings.rs:1159, P/settings/mod.rs:101 | same — 0.2–1 or percent |
| `LARP_PANEL_SCALE` | C/larp-game/src/settings.rs:1126 | C/larp-game/src/settings.rs:1126, H/settings.rs:297 | N/larp-game/src/settings.rs:1149, P/settings/mod.rs:101 | same — factor or percent, including bare 75–200 |
| `LARP_PARACHUTE_GUARD` | docs/notes/native-patch-parity.md:132 | A/run.rs:367 | P/start.rs:234 | same — startup engine guard |
| `LARP_PASSWORD` | L/support.rs:689 | L/support.rs:689 | — | does not apply natively — support redaction test string |
| `LARP_PASS_METADATA` | CHANGELOG.md:332 | C/larp-shader/src/emit/shader.rs:1256 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/shader.rs:1256 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_PATCH_INSERTQ` | CHANGELOG.md:132 | C/larp-loader/src/console_insn/insertq_thunk.rs:31 | N/larp-loader/src/console_insn/insertq_thunk.rs:31 | same — loader instruction compatibility option |
| `LARP_PC_RENDER_SHARED` | docs/notes/native-larpsandwich.md:16 | docs/notes/native-larpsandwich.md:16 | P/render/cvv.rs:55 | differs — native shared-render diagnostic only |
| `LARP_PERFORMANCE` | docs/TEQUILA_v0.3.0_REPORT.md:616 | docs/TEQUILA_v0.3.0_REPORT.md:616 | — | does not apply natively — no active classic reader found |
| `LARP_PERF_OVERLAY` | L/process.rs:565 | G/overlay/perf.rs:58 | N/tequila-overlay/src/overlay.rs:14 | same — Off, mini/small/simple or Full via shared F9 sampler |
| `LARP_PINGPONG_EXCHANGE` | docs/notes/whiskey-switches.tsv:49 | C/larp-shader/src/emit/lower.rs:23714 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:23714 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_PIPELINE_BANNER` | docs/RECOMMENDED_CONFIG.md:31 | G/pipeline/make.rs:3216 | A/native/prepare.rs:1 | missing — classic startup banner modes |
| `LARP_PIPELINE_WAIT_MS` | CHANGELOG.md:294 | G/pipeline/make.rs:1460 | A/native/prepare.rs:1 | missing — classic can skip a draw after a per-frame wait budget. Native has its own fixed timeout (P/render/start.rs:50) |
| `LARP_PIPELINE_WORKERS` | L/process.rs:366 | G/pipeline/make.rs:4491 | P/render/start.rs:44 | missing — classic low/medium/high/max or 1 to 32 workers. Native chooses its own count. LARP_PRELOAD_JOBS covers a different stage |
| `LARP_PIXEL_WAVE_SKIP` | docs/notes/whiskey-switches.tsv:50 | C/larp-shader/src/emit/bitcode/opt/guarded.rs:86 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt/guarded.rs:86 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_PIX_MARKERS` | docs/notes/whiskey-switches.tsv:51 | docs/notes/whiskey-switches.tsv:51 | — | does not apply natively — no active classic reader found |
| `LARP_PLANE_RANGES` | docs/notes/whiskey-switches.tsv:52 | G/barriers.rs:4424 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_POOL_COMPACT` | docs/notes/whiskey-switches.tsv:53 | docs/notes/whiskey-switches.tsv:53 | — | does not apply natively — no active classic reader found |
| `LARP_POOL_PACK` | CHANGELOG.md:328 | G/poolheap.rs:1287 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_PRELOAD_GBUFFER` | docs/TEQUILA_v0.3.0_REPORT.md:59 | G/pipeline/make/geometry.rs:42 | A/native/prepare.rs:1 | does not apply natively — classic on-demand pipeline or translation step replaced by pack preparation |
| `LARP_PRELOAD_HISTORY` | docs/notes/whiskey-switches.tsv:124 | docs/notes/whiskey-switches.tsv:124 | — | does not apply natively — no active classic reader found |
| `LARP_PREP_BURST_OPT` | docs/notes/whiskey-switches.tsv:125 | docs/notes/whiskey-switches.tsv:125 | — | does not apply natively — no active classic reader found |
| `LARP_PREP_SPLIT` | docs/notes/whiskey-switches.tsv:126 | docs/notes/whiskey-switches.tsv:126 | — | does not apply natively — no active classic reader found |
| `LARP_PREP_STAGES` | docs/notes/whiskey-switches.tsv:127 | docs/notes/whiskey-switches.tsv:127 | — | does not apply natively — no active classic reader found |
| `LARP_PRESENT_CADENCE` | docs/notes/whiskey-switches.tsv:128 | docs/notes/whiskey-switches.tsv:128 | — | does not apply natively — no active classic reader found |
| `LARP_PRESENT_INTERVALS` | docs/notes/whiskey-switches.tsv:103 | docs/notes/whiskey-switches.tsv:103 | — | does not apply natively — no active classic reader found |
| `LARP_PRESENT_PLANE_HOLD` | docs/notes/whiskey-switches.tsv:129 | docs/notes/whiskey-switches.tsv:129 | — | does not apply natively — no active classic reader found |
| `LARP_PRIVATE_UAV_PAGES` | docs/notes/whiskey-switches.tsv:130 | docs/notes/whiskey-switches.tsv:130 | — | does not apply natively — no active classic reader found |
| `LARP_PROMOTED_CBV_BOUNDS` | CHANGELOG.md:115 | G/pipeline.rs:1101 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_PROMOTE_BINDINGS` | docs/TEQUILA_v0.3.0_REPORT.md:673 | C/larp-shader/src/emit/lower.rs:360 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:360 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_PROMOTE_CBVS` | docs/TEQUILA_v0.3.0_REPORT.md:697 | C/larp-shader/src/emit/lower.rs:15248 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:15248 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_PROMOTE_SAMPLERS` | docs/TEQUILA_v0.3.0_REPORT.md:698 | C/larp-shader/src/emit/abi.rs:569 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/abi.rs:569 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_PROMOTE_SRVS` | docs/TEQUILA_v0.3.0_REPORT.md:697 | C/larp-shader/src/emit/lower.rs:14992 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:14992 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_PROMOTE_TABLE_SRVS` | docs/TEQUILA_v0.3.0_REPORT.md:698 | C/larp-shader/src/emit/lower.rs:14685 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:14685 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_PROMOTE_TABLE_UAVS` | docs/TEQUILA_v0.3.0_REPORT.md:698 | C/larp-shader/src/emit/abi.rs:575 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/abi.rs:575 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_PSO_BIND_HOLDER` | docs/notes/whiskey-switches.tsv:131 | docs/notes/whiskey-switches.tsv:131 | — | does not apply natively — no active classic reader found |
| `LARP_PSO_WAKE` | docs/notes/whiskey-switches.tsv:60 | docs/notes/whiskey-switches.tsv:60 | — | does not apply natively — no active classic reader found |
| `LARP_QUAD_PREWARM` | L/process.rs:630 | G/pipeline.rs:1370 | A/native/prepare.rs:1 | does not apply natively — classic quad variants only, default enabled above 32 GiB |
| `LARP_QUAD_VARIANT_WAIT` | docs/RECOMMENDED_CONFIG.md:17 | G/pipeline/make.rs:1498 | A/native/prepare.rs:1 | does not apply natively — classic on-demand pipeline or translation step replaced by pack preparation |
| `LARP_QUEUE_RANGES` | docs/notes/whiskey-switches.tsv:61 | docs/notes/whiskey-switches.tsv:61 | — | does not apply natively — no active classic reader found |
| `LARP_RAIN_BARRIERS` | L/process.rs:634 | L/process.rs:634 | P/rows.rs:59 | does not apply natively — off sent, no active classic reader found either |
| `LARP_RAW_SHADOWS` | CHANGELOG.md:161 | G/raw_shadows.rs:95 | P/render/raw_shadows.rs:45 | same — raw sun and lamp mask selection |
| `LARP_REBAR_FAST_PATH` | launcher/src/main.ts:683 | launcher/src/main.ts:683 | — | does not apply natively — launcher parses a log label |
| `LARP_RECORD_PRIORITY` | docs/TEQUILA_v0.3.0_REPORT.md:531 | H/modules/placement.rs:1448 | P/engine/placement.rs:1 | missing — boost during recording phases only, 1/on/true, default off |
| `LARP_RECORD_SHOT` | docs/notes/whiskey-switches.tsv:62 | docs/notes/whiskey-switches.tsv:62 | — | does not apply natively — no active classic reader found |
| `LARP_RECT_GRAPH` | docs/notes/whiskey-switches.tsv:63 | docs/notes/whiskey-switches.tsv:63 | — | does not apply natively — no active classic reader found |
| `LARP_RECT_VERSIONS` | docs/notes/whiskey-switches.tsv:64 | docs/notes/whiskey-switches.tsv:64 | — | does not apply natively — no active classic reader found |
| `LARP_RECYCLE_STATE` | docs/notes/whiskey-switches.tsv:132 | docs/notes/whiskey-switches.tsv:132 | — | does not apply natively — no active classic reader found |
| `LARP_REFLEX` | C/larp-game/src/settings.rs:873 | C/larp-game/src/settings.rs:873, H/settings.rs:297 | N/larp-game/src/settings.rs:896, P/settings/mod.rs:101 | differs — native also accepts numeric choice values and boolean aliases |
| `LARP_REFLEX_CPU_SLEEP` | docs/notes/native-patch-parity.md:81 | G/reflex.rs:696 | P/render/reflex.rs:158 | same — auto, always or never, CPU limit suppresses automatic sleep |
| `LARP_REFLEX_FRAME_LIMIT` | docs/RECOMMENDED_CONFIG.md:14 | G/reflex.rs:305 | P/render/reflex.rs:260 | missing — 1/on/true/yes gives the cap to Reflex, default off. Native sets least_us to zero |
| `LARP_REFUSAL_PARK` | docs/RECOMMENDED_CONFIG.md:15 | G/pager.rs:2118 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_REMATERIALIZE` | docs/notes/whiskey-switches.tsv:65 | C/larp-shader/src/emit/bitcode/opt.rs:2646 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:2646 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_RENODX` | CHANGELOG.md:161 | G/hdr.rs:72, C/larp-shader/src/emit/hdr_join.rs:67 | P/render/hdr.rs:1 | missing — shared emitter knows the flag, native lacks the corresponding classic HDR control |
| `LARP_REPLAY_AFTER` | docs/gpu-replay.md:23 | G/sharpen/replay/record.rs:70 | A/native/programs.rs:23 | does not apply natively — classic replay stream and binding tables only |
| `LARP_REPLAY_CAPTURE` | docs/TEQUILA_v0.3.0_REPORT.md:530 | G/sharpen/replay.rs:141 | A/native/programs.rs:23 | does not apply natively — classic replay stream and binding tables only |
| `LARP_REPLAY_FRAME` | docs/notes/whiskey-switches.tsv:67 | docs/notes/whiskey-switches.tsv:67 | — | does not apply natively — no active classic reader found |
| `LARP_REPLAY_HASH` | docs/notes/whiskey-switches.tsv:68 | docs/notes/whiskey-switches.tsv:68 | — | does not apply natively — no active classic reader found |
| `LARP_REPLAY_LIVE` | docs/gpu-replay.md:75 | G/sharpen/replay.rs:140 | A/native/programs.rs:23 | does not apply natively — classic replay stream and binding tables only |
| `LARP_REPLAY_MAX` | docs/notes/whiskey-switches.tsv:69 | docs/notes/whiskey-switches.tsv:69 | — | does not apply natively — no active classic reader found |
| `LARP_REPLAY_UNPACED` | docs/cpu-replay.md:49 | G/frame.rs:565 | A/native/programs.rs:23 | does not apply natively — classic replay stream and binding tables only |
| `LARP_RESET_TRACE_US` | docs/notes/whiskey-switches.tsv:133 | docs/notes/whiskey-switches.tsv:133 | — | does not apply natively — no active classic reader found |
| `LARP_RESIDENT_RESERVE` | docs/notes/whiskey-switches.tsv:70 | docs/notes/whiskey-switches.tsv:70 | — | does not apply natively — no active classic reader found |
| `LARP_RESIDENT_TABLES` | docs/notes/whiskey-switches.tsv:71 | docs/notes/whiskey-switches.tsv:71 | — | does not apply natively — no active classic reader found |
| `LARP_RESOLUTION` | docs/notes/native-launcher-options.md:21 | C/larp-game/src/settings.rs:632, H/settings.rs:297 | N/larp-game/src/settings.rs:655, P/settings/mod.rs:101 | differs — same named sizes, native generic parser can accept packed numeric values and boolean aliases where classic accepts names only |
| `LARP_ROOT_BUDGET_GUARD` | docs/notes/whiskey-switches.tsv:72 | C/larp-shader/src/emit/lower.rs:376 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:376 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_ROUTE_END_DIR` | docs/notes/whiskey-switches.tsv:134 | docs/notes/whiskey-switches.tsv:134 | — | does not apply natively — no active classic reader found |
| `LARP_ROUTE_END_WINDOW` | docs/notes/whiskey-switches.tsv:135 | docs/notes/whiskey-switches.tsv:135 | — | does not apply natively — no active classic reader found |
| `LARP_ROUTE_GUIDE` | docs/notes/whiskey-switches.tsv:136 | docs/notes/whiskey-switches.tsv:136 | — | does not apply natively — no active classic reader found |
| `LARP_ROUTE_WAITS` | docs/notes/whiskey-switches.tsv:137 | docs/notes/whiskey-switches.tsv:137 | — | does not apply natively — no active classic reader found |
| `LARP_RR` | C/larp-game/src/settings.rs:813 | C/larp-game/src/settings.rs:813, H/settings.rs:297 | N/larp-game/src/settings.rs:836, P/settings/mod.rs:101 | same — startup override for ray_reconstruction |
| `LARP_RR_FRESH_FRAMES` | docs/TEQUILA_v0.3.0_REPORT.md:43 | G/raw_shadows.rs:176 | P/render/raw_shadows.rs:92 | differs — same 1–4 cap for raw shadows, no second general RR guide-age reader found in native |
| `LARP_RR_GUIDE_DECODE` | CHANGELOG.md:161 | CHANGELOG.md:161 | P/render/rr.rs:1 | does not apply natively — changelog entry without a current switch reader |
| `LARP_RR_KEEP_SR` | CHANGELOG.md:294 | CHANGELOG.md:294 | — | does not apply natively — retired, CHANGELOG.md:294 |
| `LARP_RR_PRESET` | launcher/src/controls.ts:318 | G/rr.rs:210 | A/native.rs:322, A/native/rr.rs:6, P/settings/mod.rs:146,399, P/render/dlss.rs:572 | same — starter forwards A–G, J–M or 1–15. Auto/default/invalid choose 0. Explicit LARP_DLSS_RR_PRESET takes priority. Launching the child directly skips this mapping |
| `LARP_RR_RAW_KEEP` | docs/notes/native-patch-parity.md:215 | G/rrraw/state.rs:2064 | P/render/raw.rs:104 | missing — native explicitly logs no effect, classic diagnostic mask |
| `LARP_RR_RAW_TITLE` | C/larp-game/src/settings.rs:823 | C/larp-game/src/settings.rs:823, H/settings.rs:297 | N/larp-game/src/settings.rs:846, P/settings/mod.rs:101 | same — beer enables, 0/off disables |
| `LARP_RT` | L/process.rs:516 | G/rt.rs:212 | P/render/start.rs:1 | does not apply natively — launcher forces hardware. No classic RT backend selector here |
| `LARP_RT_BATCH_COPIES` | docs/RECOMMENDED_CONFIG.md:17 | G/rt.rs:320 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_RT_FAST_TRACE` | L/process.rs:366 | G/rt.rs:6729 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_RT_GI_ULTRA` | docs/notes/native-patch-parity.md:151 | H/settings.rs:1300 | P/settings/held.rs:28, P/settings/held.rs:58 | same — guard override, literal 1 only |
| `LARP_RT_LOCAL_SHADOWS_ABOVE_RETAIL` | docs/notes/native-patch-parity.md:148 | H/settings.rs:1299 | P/settings/held.rs:41, P/settings/held.rs:58 | same — guard override, literal 1 only |
| `LARP_RT_PARALLEL` | docs/RECOMMENDED_CONFIG.md:19 | G/rt.rs:9090 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_RT_SUN_ABOVE_LOW` | docs/notes/native-patch-parity.md:147 | H/settings.rs:1283 | P/settings/held.rs:27, P/settings/held.rs:58 | same — guard override, literal 1 only |
| `LARP_SCHED_LOADS` | docs/notes/whiskey-switches.tsv:73 | C/larp-shader/src/emit/bitcode/opt.rs:2647 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:2647 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_SHADER_OPT` | L/process.rs:2082 | C/larp-shader/src/emit/mod.rs:619 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/mod.rs:619 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_SHADER_PROFILES` | docs/notes/whiskey-switches.tsv:74 | C/larp-shader/src/emit/by_hash.rs:579 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/by_hash.rs:579 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_SHADER_REPLACE` | L/process.rs:393 | G/rt/opt.rs:41 | P/render/theirs.rs:43 | differs — 0/off honored, custom classic replacement directory cannot supply native binding layouts |
| `LARP_SHADER_SPECIALIZE` | docs/notes/whiskey-switches.tsv:75 | docs/notes/whiskey-switches.tsv:75 | — | does not apply natively — no active classic reader found |
| `LARP_SHADER_SPECIALIZE_MAX` | docs/notes/whiskey-switches.tsv:76 | docs/notes/whiskey-switches.tsv:76 | — | does not apply natively — no active classic reader found |
| `LARP_SHADER_SPECIALIZE_VARIANTS` | docs/notes/whiskey-switches.tsv:77 | docs/notes/whiskey-switches.tsv:77 | — | does not apply natively — no active classic reader found |
| `LARP_SHADOW_CS_RELIEF` | docs/notes/whiskey-switches.tsv:78 | C/larp-shader/src/emit/bitcode/opt.rs:9604 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:9604 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_SHADOW_PAD_ELIDE` | docs/notes/whiskey-switches.tsv:79 | G/host.rs:24821 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_SHADOW_RADIX` | docs/RECOMMENDED_CONFIG.md:17 | G/shadow.rs:5041 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_SHADOW_SPLIT_MATH` | docs/notes/whiskey-switches.tsv:80 | docs/notes/whiskey-switches.tsv:80 | — | does not apply natively — no active classic reader found |
| `LARP_SHARPENER` | C/larp-game/src/settings.rs:803 | C/larp-game/src/settings.rs:803, H/settings.rs:297 | N/larp-game/src/settings.rs:826, P/settings/mod.rs:101 | differs — same rcas/cas and 0/1, native also accepts boolean words |
| `LARP_SHARPENING` | C/larp-game/src/settings.rs:781 | C/larp-game/src/settings.rs:781, H/settings.rs:297 | N/larp-game/src/settings.rs:804, P/settings/mod.rs:101 | same — startup override for upscaler_sharpening |
| `LARP_SHARPEN_RCAS_TILE` | docs/gpu-replay.md:24 | G/sharpen.rs:172 | P/render/sharpen.rs:1 | missing — opt-in 10x10 tile for linear HDR RCAS only |
| `LARP_SHORELINE_AUDIT` | docs/notes/whiskey-switches.tsv:138 | docs/notes/whiskey-switches.tsv:138 | — | does not apply natively — no active classic reader found |
| `LARP_SKIP_INTRO` | L/native.rs:159 | L/process.rs:655 | L/native.rs:158, P/settings/mod.rs:436 | differs — default on. Native preserves all, unchecked leaves a saved skip_intro or inherited switch in force |
| `LARP_SLFG_NO_CAMERA` | L/process.rs:2081 | L/process.rs:2081 | — | does not apply natively — no active classic reader found |
| `LARP_SL_BUFFERS` | L/process.rs:2079 | G/streamline.rs:425 | P/render/generate.rs:85 | does not apply natively — no Streamline swap chain |
| `LARP_SMOOTH_FRAME_PACING` | CHANGELOG.md:409 | G/frame.rs:429 | P/render/refresh.rs:1 | missing — literal 1 opts into a minimum three-quarter interval after a flip. Native refresh pacing is separate |
| `LARP_SPARSE_SLICE` | docs/notes/whiskey-switches.tsv:81 | docs/notes/whiskey-switches.tsv:81 | — | does not apply natively — no active classic reader found |
| `LARP_SSS_ABOVE_OFF` | docs/notes/native-patch-parity.md:152 | H/settings.rs:1301 | P/settings/held.rs:29, P/settings/held.rs:58 | same — guard override, 1/true/on/yes |
| `LARP_STAGE_WEIGHTS` | docs/notes/whiskey-switches.tsv:82 | C/larp-shader/src/emit/lower.rs:14450 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/lower.rs:14450 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_STREAMLINE_DIR` | L/process.rs:457 | G/dlss.rs:1051 | P/render/nvidia_files.rs:30 | differs — native looks here for NGX libraries without using the classic Streamline backend |
| `LARP_STREAM_BUDGET_MB` | L/native.rs:150 | L/process.rs:646 | P/start.rs:133 | same — automatic or MiB converted to bytes at launch |
| `LARP_SUBMIT_AHEAD` | docs/RECOMMENDED_CONFIG.md:14 | G/submitahead.rs:159 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_SUBMIT_AHEAD_SEND_AS_PREPARED` | docs/TEQUILA_v0.3.0_REPORT.md:46 | G/submitahead.rs:227 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_SUBRENDER_WORKERS` | L/process.rs:554 | A/subrender.rs:7051 | P/engine/threads.rs:860 | same — 5–8 or auto. Invalid falls back to auto, numeric choices clamp to build limit |
| `LARP_SUN_CLASSIFIER_UINT` | docs/notes/whiskey-switches.tsv:83 | docs/notes/whiskey-switches.tsv:83 | — | does not apply natively — no active classic reader found |
| `LARP_SUN_TILE_PACK` | docs/TEQUILA_v0.3.0_REPORT.md:56 | C/larp-shader/src/emit/by_hash.rs:124 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/by_hash.rs:124 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_SUSTAINED` | docs/notes/whiskey-switches.tsv:84 | docs/notes/whiskey-switches.tsv:84 | — | does not apply natively — no active classic reader found |
| `LARP_TABLE_REPLAY_AFTER` | docs/cpu-replay.md:15 | G/tablefill/replay.rs:35 | A/native/programs.rs:23 | does not apply natively — classic replay stream and binding tables only |
| `LARP_TABLE_REPLAY_CAPTURE` | docs/cpu-replay.md:14 | G/tablefill/replay.rs:30 | A/native/programs.rs:23 | does not apply natively — classic replay stream and binding tables only |
| `LARP_TEXTURE_AHEAD` | docs/notes/whiskey-switches.tsv:85 | docs/notes/whiskey-switches.tsv:85 | — | does not apply natively — no active classic reader found |
| `LARP_TEXTURE_AT_CACHE` | docs/RECOMMENDED_CONFIG.md:17 | G/resource/texture_at_cache.rs:24 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_TEXTURE_CREATION_BATCH` | docs/notes/whiskey-switches.tsv:139 | docs/notes/whiskey-switches.tsv:139 | — | does not apply natively — no active classic reader found |
| `LARP_TEXTURE_DETAIL` | C/larp-game/src/settings.rs:903 | C/larp-game/src/settings.rs:903, H/settings.rs:297 | N/larp-game/src/settings.rs:926, P/settings/mod.rs:101 | differs — same 0–2, native also accepts boolean words |
| `LARP_TEXTURE_POLICY` | L/process.rs:627 | G/texture_policy.rs:61 | P/rows.rs:55 | does not apply natively — classic off/vram/full policy runs on translated textures |
| `LARP_TEX_LAYOUT_CACHE` | docs/TEQUILA_v0.3.0_REPORT.md:350 | docs/TEQUILA_v0.3.0_REPORT.md:350 | — | does not apply natively — no active classic reader found |
| `LARP_THIN_CRITICAL` | docs/notes/whiskey-switches.tsv:86 | docs/notes/whiskey-switches.tsv:86 | — | does not apply natively — no active classic reader found |
| `LARP_THIN_CRITICAL_BOOST` | docs/notes/whiskey-switches.tsv:140 | docs/notes/whiskey-switches.tsv:140 | — | does not apply natively — no active classic reader found |
| `LARP_THIN_LARGEST_FIRST` | docs/TEQUILA_v0.3.0_REPORT.md:39 | G/list/thin.rs:2734 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_THIN_LIGHT_ABOVE_RETAIL` | docs/notes/native-patch-parity.md:149 | H/settings.rs:1298 | P/settings/held.rs:40, P/settings/held.rs:58 | same — guard override, literal 1 only |
| `LARP_THIN_PRIORITY` | docs/TEQUILA_v0.3.0_REPORT.md:748 | G/list/thin.rs:1094 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_THIN_QUANTUM` | CHANGELOG.md:293 | G/list/thin.rs:671 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_THIN_THREADS` | docs/TEQUILA_v0.3.0_REPORT.md:47 | G/list/thin.rs:2551 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_THIN_TRACE_MS` | docs/cpu-replay.md:45 | G/list/thin.rs:1647 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_TITLE_MIP_BIAS` | docs/notes/native-patch-parity.md:156 | G/dlss.rs:159 | P/settings/held.rs:139 | same — 1 keeps the title bias even under external upscaling |
| `LARP_TOKEN` | L/support.rs:764 | L/support.rs:764 | — | does not apply natively — support redaction test string |
| `LARP_TRACY_CPU_ONLY` | docs/notes/whiskey-switches.tsv:141 | docs/notes/whiskey-switches.tsv:141 | — | does not apply natively — no active classic reader found |
| `LARP_TRAFFIC_DENSITY` | C/larp-game/src/settings.rs:1009 | C/larp-game/src/settings.rs:1009, H/settings.rs:297 | N/larp-game/src/settings.rs:1032, P/settings/mod.rs:101 | same — 0–1.5 or percent |
| `LARP_TRANSITION_RUNS` | docs/notes/whiskey-switches.tsv:87 | G/barriers.rs:2393 | P/rows.rs:56 | does not apply natively — classic list translation and submission path absent |
| `LARP_TREES_ABOVE_RETAIL` | docs/notes/native-patch-parity.md:150 | H/settings.rs:1297 | P/settings/held.rs:38, P/settings/held.rs:58 | same — guard override, literal 1 only |
| `LARP_TREE_TESSELLATION_ALLOW` | docs/notes/native-patch-parity.md:154 | H/settings.rs:1303 | P/settings/held.rs:31, P/settings/held.rs:58 | same — guard override, 1/true/on/yes |
| `LARP_TWIN_COLOUR_PAGES` | docs/notes/whiskey-switches.tsv:142 | docs/notes/whiskey-switches.tsv:142 | — | does not apply natively — no active classic reader found |
| `LARP_TWIN_FAST` | docs/RECOMMENDED_CONFIG.md:19 | G/barriers.rs:735 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_TWIN_OPT` | docs/RECOMMENDED_CONFIG.md:19 | G/host.rs:24461 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_TWIN_SCRATCH` | docs/notes/whiskey-switches.tsv:88 | docs/notes/whiskey-switches.tsv:88 | — | does not apply natively — no active classic reader found |
| `LARP_TWIN_STRIPS` | docs/notes/whiskey-switches.tsv:89 | G/host.rs:17926 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_TWIN_VERSIONING` | docs/notes/whiskey-switches.tsv:90 | G/host.rs:24815 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_UHD_PACK` | CHANGELOG.md:328 | G/poolheap.rs:1286 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_UHD_STRICT` | docs/notes/whiskey-switches.tsv:92 | docs/notes/whiskey-switches.tsv:92 | — | does not apply natively — no active classic reader found |
| `LARP_UI_PLANE_4K` | docs/notes/native-patch-parity.md:239 | H/settings.rs:1702 | P/engine/budget.rs:33 | differs — classic off, auto asks if needed. Native defaults on for separate HUD during generation/warp, 0 forces off |
| `LARP_ULTRAWIDE` | L/process.rs:521 | A/mods.rs:213 | P/engine/wide.rs:35 | differs — launcher on and unset work. Explicit 0 can also disable native unlisted-size support |
| `LARP_UNIFIED_ABI_PLANNER` | docs/notes/whiskey-switches.tsv:93 | C/larp-shader/src/emit/abi.rs:563 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/abi.rs:563 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_UPLOAD_TAILS` | docs/notes/whiskey-switches.tsv:94 | G/staging.rs:152 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_UPSCALER` | C/larp-game/src/settings.rs:754 | C/larp-game/src/settings.rs:754, H/settings.rs:297 | N/larp-game/src/settings.rs:777, P/settings/mod.rs:101 | differs — same 0–3, native generic parser also accepts boolean aliases |
| `LARP_UPSCALER_SCALE` | C/larp-game/src/settings.rs:764 | C/larp-game/src/settings.rs:764, H/settings.rs:297 | N/larp-game/src/settings.rs:787, P/settings/mod.rs:101 | same — 0.33–1 |
| `LARP_VALIDATE_MS` | docs/notes/whiskey-switches.tsv:95 | docs/notes/whiskey-switches.tsv:95 | — | does not apply natively — no active classic reader found |
| `LARP_VALIDATE_PS` | docs/notes/whiskey-switches.tsv:96 | docs/notes/whiskey-switches.tsv:96 | — | does not apply natively — no active classic reader found |
| `LARP_VALIDATE_STAGES` | docs/notes/whiskey-switches.tsv:97 | docs/notes/whiskey-switches.tsv:97 | — | does not apply natively — no active classic reader found |
| `LARP_VIGNETTE` | C/larp-game/src/settings.rs:949 | C/larp-game/src/settings.rs:949, H/settings.rs:297 | N/larp-game/src/settings.rs:972, P/settings/mod.rs:101 | same — startup override for vignette |
| `LARP_VOLUMETRICS_UNCLAMPED_ALLOW` | docs/notes/native-patch-parity.md:155 | H/settings.rs:1304 | P/settings/held.rs:34, P/settings/held.rs:58 | same — guard override, 1/true/on/yes |
| `LARP_VRAM_TRIM` | CHANGELOG.md:140 | G/cardmem/trim.rs:41 | P/rows.rs:50 | does not apply natively — classic resource translation, paging or pool implementation |
| `LARP_VRS_ALLOW` | docs/notes/native-patch-parity.md:153 | H/settings.rs:1302 | P/settings/held.rs:30, P/settings/held.rs:58 | same — guard override, 1/true/on/yes |
| `LARP_VSYNC` | L/process.rs:572 | G/host.rs:20890 | P/render/refresh.rs:33 | differs — same startup flag, explicit native sync_interval wins |
| `LARP_WARM_SIBLINGS` | docs/notes/whiskey-switches.tsv:99 | G/pipeline/make.rs:2432 | A/native/prepare.rs:1 | does not apply natively — classic on-demand pipeline or translation step replaced by pack preparation |
| `LARP_WARP` | L/process.rs:349 | L/process.rs:349 | A/native/prepare.rs:1 | does not apply natively — classic software shader preparation, not the Frame Warp option |
| `LARP_WAVE32_INTRINSICS` | docs/notes/whiskey-switches.tsv:100 | C/larp-shader/src/emit/bitcode/opt.rs:200 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:200 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_WAVE_FAST_SKIP` | docs/notes/whiskey-switches.tsv:101 | C/larp-shader/src/emit/bitcode/opt/guarded.rs:75 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt/guarded.rs:75 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_WAVE_UNIFORM_OPT` | docs/notes/whiskey-switches.tsv:102 | C/larp-shader/src/emit/bitcode/opt.rs:218 | C/larp-pack/src/lib.rs:182, C/larp-shader/src/emit/bitcode/opt.rs:218 | same — shared emitter at pack creation, no runtime toggle |
| `LARP_WEATHER_FIX` | L/process.rs:587 | A/weather.rs:1738 | P/engine/weather.rs:1738 | same — on unless disabled, launcher sends both states |
| `LARP_XBOX_LED` | L/process.rs:621 | H/modules/gameinput/xbox_led.rs:70 | I/xbox_led.rs:70 | same — auto, dynamic, off or five colors, applied at startup |
| `LARP_XESS_ALLOW_TEARING` | CHANGELOG.md:124 | G/host.rs:20937 | P/render/screen.rs:863 | same — explicit opt-in under XeSS subject to screen and VSync restrictions |
| `LARP_XESS_FG` | L/process.rs:480 | G/xefg.rs:182 | P/render/generate.rs:189 | differs — classic launch multiplier or disable override. Native uses frame_generator and frame_generation directly, not this override |
| `LARP_XESS_PATH` | L/process.rs:455 | G/xefg.rs:462 | P/render/xess.rs:90 | same — XeSS library search root |
| `TEQUILA_BUILD_ID` | README.md:103 | A/main.rs:231 | A/native.rs:295 | same — build identifier compiled into both paths |
| `TEQUILA_BUNDLE_SAMPLE` | L/support.rs:732 | L/support.rs:734 | L/support.rs:734 | does not apply natively — launcher test fixture, no player setting |
| `TEQUILA_DISCORD_APP_ID` | docs/discord-rpc.md:14 | L/discord_rpc.rs:40 | L/discord_rpc.rs:40 | same — launcher build or service configuration, independent of game engine |
| `TEQUILA_DISCORD_CONFIG_URL` | docs/discord-rpc.md:17 | L/discord_rpc.rs:41 | L/discord_rpc.rs:41 | same — launcher build or service configuration, independent of game engine |
| `TEQUILA_TEST_ZIP` | L/updater.rs:1380 | L/updater.rs:1384 | L/updater.rs:1384 | does not apply natively — launcher test fixture, no player setting |
| `TEQUILA_UPDATE_REPO` | docs/discord-rpc.md:18 | L/updater.rs:23 | L/updater.rs:23 | same — launcher build or service configuration, independent of game engine |

## Optional F1 and native-only rows

Classic does not install this menu. F1 is just a key name in C/larp-game/src/prompts.rs:212. Native P/panels/tequila/mod.rs:23 selects the imported menu with `LARP_F1_MENU=1`. The entries below are additions, not missing classic features. The comparison for a shared value is in its main row above. Quick, Favourites, Recent and search reuse rows. View and input mode can hide them. P/panels/f1/look.rs:1035,1123 adds unplaced Picture options to Other and groups unplaced Untested options. P/panels/f1/base/settings.rs:766 substitutes the native choices, timing and launch variables. Ordinary edits and temporary presets go through P/panels/f1/mod.rs:175, with a separate language path. F1 start options use P/panels/f1/base/ready.rs:44,66 to reject unavailable rows. A visible row is not proof of a backend.

| Name | Where | Classic | Native | State |
|---|---|---|---|---|
| `F1 / picture_preset` | F1 Quick / Picture | — | P/panels/f1/look.rs:252, P/panels/f1/base/ready.rs:66 | differs — native picture recipes below, applied on Enter |
| `F1 / resolution` | F1 Quick / Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:655 | differs — launch size, external overrides win |
| `F1 / frame_rate` | F1 Quick / Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:764 | differs — uses frame_rate (see main row) |
| `F1 / upscaler` | F1 Quick / Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:777 | differs — uses upscaler (see main row) |
| `F1 / upscaler_mode` | F1 Quick / Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:787 | differs — uses upscaler_mode (see main row) |
| `F1 / frame_generation` | F1 Quick / Frames | — | P/panels/f1/look.rs:309, N/larp-game/src/settings.rs:876 | differs — uses frame_generation (see main row) |
| `F1 / ray_tracing` | F10 Native · F1 Quick / Picture | — | P/panels/f1/look.rs:260, N/larp-game/src/settings.rs:1359 | differs — additional native setting, next start · LARP_RAY_TRACING |
| `F1 / reflex` | F1 Quick / Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:896 | differs — uses reflex (see main row) |
| `F1 / graphics_preset` | F1 Picture | — | P/panels/f1/look.rs:252, P/panels/f1/base/ready.rs:66, P/panels/f1/extra.rs:633 | differs — performance or restore |
| `F1 / console` | F1 Picture | — | P/panels/f1/look.rs:255 | differs — console profile on restart, external launch selection wins |
| `F1 / aspect_ratio` | F10 Native · F1 Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:1693 | differs — additional native setting, next start · LARP_ASPECT |
| `F1 / supersampling` | F10 Native · F1 Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:1702 | differs — additional native setting, next start · LARP_SUPERSAMPLING |
| `F1 / stretch` | F10 Native · F1 Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:1711 | differs — additional native setting, live · LARP_STRETCH |
| `F1 / pause_bars` | F10 Native · F1 Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:1720 | differs — additional native setting, live · LARP_PAUSE_BARS |
| `F1 / cutscene_bars` | F10 Native · F1 Picture | — | P/panels/f1/look.rs:255, P/panels/f1/base/begin.rs:9, N/larp-game/src/settings.rs:1729 | differs — live via native setting, also read from the menu at launch |
| `F1 / scaling_mode` | F1 Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:1042 | differs — uses scaling_mode (see main row) |
| `F1 / frame_warp` | F1 Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:906 | differs — uses frame_warp (see main row) |
| `F1 / frame_warp_reach` | F1 Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:916 | differs — uses frame_warp_reach (see main row) |
| `F1 / adapter` | F10 Native · F1 Picture | — | P/panels/f1/look.rs:255, N/larp-game/src/settings.rs:1611 | differs — additional native setting, next start · LARP_ADAPTER |
| `F1 / dlss_preset` | F10 Native · F1 Picture | — | P/panels/f1/look.rs:257, N/larp-game/src/settings.rs:1285 | differs — additional native setting, live · LARP_DLSS_PRESET |
| `F1 / upscaler_sharpening` | F1 Picture | — | P/panels/f1/look.rs:257, N/larp-game/src/settings.rs:804 | differs — uses upscaler_sharpening (see main row) |
| `F1 / sharpener` | F1 Picture | — | P/panels/f1/look.rs:257, N/larp-game/src/settings.rs:826 | differs — uses upscaler_sharpener (see main row) |
| `F1 / mip_bias` | F10 Native · F1 Picture | — | P/panels/f1/look.rs:258, N/larp-game/src/settings.rs:1501 | differs — additional native setting, next start · LARP_MIP_BIAS |
| `F1 / aniso` | F1 Picture | — | P/panels/f1/look.rs:258, P/panels/f1/base/begin.rs:10 | differs — next start via environment unless externally fixed |
| `F1 / taa` | F1 Picture | — | P/panels/f1/look.rs:258, N/larp-game/src/settings.rs:1065 | differs — uses taa (see main row) |
| `F1 / draw_scale` | F1 Picture | — | P/panels/f1/look.rs:258, N/larp-game/src/settings.rs:1012 | differs — uses draw_scale (see main row) |
| `F1 / crowd_density` | F1 Picture | — | P/panels/f1/look.rs:259, N/larp-game/src/settings.rs:1022 | differs — uses crowd_density (see main row) |
| `F1 / traffic_density` | F1 Picture | — | P/panels/f1/look.rs:259, N/larp-game/src/settings.rs:1032 | differs — uses traffic_density (see main row) |
| `F1 / ray_reconstruction` | F1 Picture | — | P/panels/f1/look.rs:260, N/larp-game/src/settings.rs:836 | differs — uses ray_reconstruction (see main row) |
| `F1 / rr_preset` | F1 Picture | — | P/panels/f1/look.rs:260, N/larp-game/src/settings.rs:1275 | differs — session-only model choice |
| `F1 / reflection_quality` | F1 Picture | — | P/panels/f1/look.rs:260, N/larp-game/src/settings.rs:1186 | differs — uses reflection_quality (see main row) |
| `F1 / hw_rt_host` | F10 Native · F1 Picture | — | P/panels/f1/look.rs:260, P/panels/f1/lighting.rs:109 | differs — dimmed by lighting backend |
| `F1 / hw_rt_positions` | F10 Native · F1 Picture | — | P/panels/f1/look.rs:260, P/panels/f1/lighting.rs:109 | differs — dimmed by lighting backend |
| `F1 / hw_rt_compact` | F10 Native · F1 Picture | — | P/panels/f1/look.rs:260, P/panels/f1/lighting.rs:109 | differs — dimmed by lighting backend |
| `F1 / vignette` | F1 Effects | — | P/panels/f1/look.rs:268, N/larp-game/src/settings.rs:972 | differs — uses vignette (see main row) |
| `F1 / aim_vignette` | F1 Effects | — | P/panels/f1/look.rs:268, N/larp-game/src/settings.rs:982 | differs — uses aim_vignette (see main row) |
| `F1 / darkening_strength` | F10 Native · F1 Effects | — | P/panels/f1/look.rs:268, N/larp-game/src/settings.rs:1511 | differs — additional native setting, live · LARP_DARKENING_STRENGTH |
| `F1 / screen_gradient` | F1 Effects | — | P/panels/f1/look.rs:268, N/larp-game/src/settings.rs:992 | differs — uses dark_edges (see main row) |
| `F1 / screen_overlay` | F10 Native · F1 Effects | — | P/panels/f1/look.rs:268, N/larp-game/src/settings.rs:1521 | differs — additional native setting, live · LARP_SCREEN_OVERLAY |
| `F1 / lens_flare` | F10 Native · F1 Effects | — | P/panels/f1/look.rs:268, N/larp-game/src/settings.rs:1531 | differs — additional native setting, live · LARP_LENS_FLARE |
| `F1 / depth_of_field` | F1 Effects | — | P/panels/f1/look.rs:268, N/larp-game/src/settings.rs:936 | differs — uses depth_of_field (see main row) |
| `F1 / heat_haze` | F1 Effects | — | P/panels/f1/look.rs:268, N/larp-game/src/settings.rs:1002 | differs — uses heat_haze (see main row) |
| `F1 / weather` | F10 Native · F1 Effects | — | P/panels/f1/look.rs:268, N/larp-game/src/settings.rs:1541 | differs — additional native setting, next start · LARP_WEATHER |
| `F1 / motion_blur` | F1 Effects | — | P/panels/f1/look.rs:270, N/larp-game/src/settings.rs:1076 | differs — uses motion_blur (see main row) |
| `F1 / motion_blur_limit` | F1 Effects | — | P/panels/f1/look.rs:270, N/larp-game/src/settings.rs:1087 | differs — uses motion_blur_limit (see main row) |
| `F1 / motion_blur_scale` | F1 Effects | — | P/panels/f1/look.rs:270, N/larp-game/src/settings.rs:1099 | differs — uses motion_blur_scale (see main row) |
| `F1 / light_estimate` | F10 Native · F1 Lighting | — | P/panels/f1/look.rs:278, N/larp-game/src/settings.rs:1451 | differs — additional native setting, live · LARP_AMBIENT |
| `F1 / shadow_lift` | F10 Native · F1 Lighting | — | P/panels/f1/look.rs:279, N/larp-game/src/settings.rs:1409 | differs — additional native setting, live · LARP_SHADOW_LIFT |
| `F1 / exposure` | F1 Lighting | — | P/panels/f1/look.rs:280, N/larp-game/src/settings.rs:1325 | differs — additional native setting, live · LARP_EXPOSURE |
| `F1 / gamma` | F1 Lighting | — | P/panels/f1/look.rs:281, N/larp-game/src/settings.rs:1109 | differs — uses gamma (see main row) |
| `F1 / neutral_probe` | F10 Native · F1 Lighting | — | P/panels/f1/look.rs:282, N/larp-game/src/settings.rs:1461 | differs — additional native setting, live · LARP_PROBE_NEUTRAL |
| `F1 / reflection_estimate` | F10 Native · F1 Lighting | — | P/panels/f1/look.rs:283, N/larp-game/src/settings.rs:1471 | differs — additional native setting, live · LARP_AMBIENT_SPECULAR |
| `F1 / fog_cap` | F10 Native · F1 Lighting | — | P/panels/f1/look.rs:284, N/larp-game/src/settings.rs:1481 | differs — additional native setting, live · LARP_AMBIENT_AIR |
| `F1 / water_light` | F10 Native · F1 Lighting | — | P/panels/f1/look.rs:285, N/larp-game/src/settings.rs:1431 | differs — additional native setting, live · LARP_WATER_LIGHT |
| `F1 / leave_out` | F10 Native · F1 Lighting | — | P/panels/f1/look.rs:286, N/larp-game/src/settings.rs:1441 | differs — additional native setting, live · LARP_LEAVE_OUT |
| `F1 / repainted_textures` | F1 Lighting | — | P/panels/f1/look.rs:287, P/panels/f1/lighting.rs:109 | differs — dimmed by lighting backend |
| `F1 / chroma_scrub` | F1 Lighting | — | P/panels/f1/look.rs:288, P/panels/f1/base/ready.rs:23 | differs — fixed or informational, no local change |
| `F1 / mirror_light` | F10 Native · F1 Lighting | — | P/panels/f1/look.rs:289, N/larp-game/src/settings.rs:1491 | differs — additional native setting, live · LARP_MIRROR_AMBIENT |
| `F1 / distant_rt_shadows` | F10 Native · F1 Shadows | — | P/panels/f1/look.rs:294, N/larp-game/src/settings.rs:1399 | differs — additional native setting, live · LARP_DISTANT_RT_SHADOWS |
| `F1 / card_budget` | F1 Memory | — | P/panels/f1/look.rs:298, P/rows.rs:41 | differs — live native option |
| `F1 / stream_budget` | F1 Memory | — | P/panels/f1/look.rs:298, P/panels/f1/base/begin.rs:17 | differs — next start via environment unless externally fixed |
| `F1 / heap` | F1 Memory | — | P/panels/f1/look.rs:298 | differs — read-only NVIDIA driver heap |
| `F1 / rebar` | F1 Memory | — | P/panels/f1/look.rs:298, P/rows.rs:50 | differs — fixed by renderer |
| `F1 / rrb` | F1 Memory | — | P/panels/f1/look.rs:298, P/rows.rs:42 | differs — live native option |
| `F1 / nvapi_cvv` | F10 Native · F1 Memory | — | P/panels/f1/look.rs:298, N/larp-game/src/settings.rs:1349 | differs — additional native setting, next start · LARP_CVV |
| `F1 / wc_no_back` | F1 Memory | — | P/panels/f1/look.rs:301, P/rows.rs:51 | differs — fixed by renderer |
| `F1 / inplace_view` | F1 Memory | — | P/panels/f1/look.rs:301, P/rows.rs:52 | differs — fixed by renderer |
| `F1 / soft_views` | F1 Memory | — | P/panels/f1/look.rs:301, P/rows.rs:53 | differs — fixed by renderer |
| `F1 / texture_no_wait` | F1 Memory | — | P/panels/f1/look.rs:301, P/rows.rs:54 | differs — disabled, no corresponding native operation |
| `F1 / texture_detail` | F1 Memory | — | P/panels/f1/look.rs:302, N/larp-game/src/settings.rs:926 | differs — uses texture_detail (see main row) |
| `F1 / texture_pass_budget` | F1 Memory | — | P/panels/f1/look.rs:302, P/rows.rs:55 | differs — disabled, no corresponding native operation |
| `F1 / ram_trim` | F1 Memory | — | P/panels/f1/look.rs:303, P/rows.rs:43 | differs — live native option |
| `F1 / pipeline_release` | F1 Memory | — | P/panels/f1/look.rs:303, P/rows.rs:44 | differs — live native option |
| `F1 / audio_heap_lock` | F1 Memory | — | P/panels/f1/look.rs:303, P/rows.rs:45 | differs — live native option |
| `F1 / frame_generator` | F1 Frames | — | P/panels/f1/look.rs:309, N/larp-game/src/settings.rs:886 | differs — uses frame_generator (see main row) |
| `F1 / fg_backend` | F1 Frames | — | P/panels/f1/look.rs:309, P/panels/f1/base/ready.rs:19 | differs — fixed or informational, no local change |
| `F1 / fsr4_int8` | F10 Native · F1 Frames | — | P/panels/f1/look.rs:309, N/larp-game/src/settings.rs:1295 | differs — additional native setting, next start · LARP_FSR4_INT8 |
| `F1 / cutscene_gate` | F1 Frames | — | P/panels/f1/look.rs:309, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / movie_gate` | F1 Frames | — | P/panels/f1/look.rs:309, P/panels/f1/base/ready.rs:20 | differs — fixed or informational, no local change |
| `F1 / mfg_unlocker` | F1 Frames | — | P/panels/f1/look.rs:310, P/panels/f1/base/ready.rs:21 | differs — fixed or informational, no local change |
| `F1 / force_mfg_rtx40` | F1 Frames | — | P/panels/f1/look.rs:310, P/panels/f1/base/ready.rs:22 | differs — fixed or informational, no local change |
| `F1 / what_limits_fps` | F1 Display | — | P/panels/f1/look.rs:317, P/rows.rs:47 | differs — live native option |
| `F1 / fps_line` | F1 Display | — | P/panels/f1/look.rs:317, P/rows.rs:49 | differs — live native option |
| `F1 / panel_corner` | F1 Display | — | P/panels/f1/look.rs:317, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / advisor` | F1 Display | — | P/panels/f1/look.rs:317, P/rows.rs:48 | differs — live native option |
| `F1 / hud_placement` | F10 Native · F1 Display | — | P/panels/f1/look.rs:318, N/larp-game/src/settings.rs:1305 | differs — additional native setting, live · LARP_HUD_PLACEMENT |
| `F1 / hud_scale` | F10 Native · F1 Display | — | P/panels/f1/look.rs:318, N/larp-game/src/settings.rs:1315 | differs — additional native setting, live · LARP_HUD_SCALE |
| `F1 / language` | F1 Display | — | P/panels/f1/look.rs:319, P/panels/f1/mod.rs:181 | differs — live menu locale, separate from game language |
| `F1 / display_mode` | F1 Display | — | P/panels/f1/look.rs:320, N/larp-game/src/settings.rs:687 | differs — uses display_mode (see main row) |
| `F1 / hdr` | F1 Display | — | P/panels/f1/look.rs:320, N/larp-game/src/settings.rs:697 | differs — uses hdr (see main row) |
| `F1 / hdr_paper_white` | F1 Display | — | P/panels/f1/look.rs:320, N/larp-game/src/settings.rs:754 | differs — uses hdr_paper_white (see main row) |
| `F1 / hdr_max_nits` | F1 Display | — | P/panels/f1/look.rs:320, P/panels/f1/base/begin.rs:7 | differs — next start via environment unless externally fixed |
| `F1 / sync_interval` | F1 Display | — | P/panels/f1/look.rs:320, N/larp-game/src/settings.rs:1128 | differs — uses sync_interval (see main row) |
| `F1 / tearing` | F1 Display | — | P/panels/f1/look.rs:320, P/panels/f1/base/begin.rs:11 | differs — next start via environment unless externally fixed |
| `F1 / pace` | F10 Native · F1 Display | — | P/panels/f1/look.rs:320, N/larp-game/src/settings.rs:1620 | differs — additional native setting, live · LARP_PACE |
| `F1 / skip_intro` | F10 Native · F1 Display | — | P/panels/f1/look.rs:321, N/larp-game/src/settings.rs:1629 | differs — additional native setting, live · LARP_SKIP_INTRO |
| `F1 / skip_start` | F10 Native · F1 Display | — | P/panels/f1/look.rs:321, N/larp-game/src/settings.rs:1638 | differs — additional native setting, live · LARP_SKIP_START |
| `F1 / dark_title` | F10 Native · F1 Display | — | P/panels/f1/look.rs:321, N/larp-game/src/settings.rs:1647 | differs — additional native setting, live · LARP_DARK_TITLE |
| `F1 / keep_awake` | F10 Native · F1 Display | — | P/panels/f1/look.rs:322, N/larp-game/src/settings.rs:1656 | differs — additional native setting, live · LARP_KEEP_AWAKE |
| `F1 / pause_idle` | F10 Native · F1 Display | — | P/panels/f1/look.rs:322, N/larp-game/src/settings.rs:1657 | differs — additional native setting, live · LARP_PAUSE_IDLE_SECS |
| `F1 / record_side` | F10 Native · F1 Display | — | P/panels/f1/look.rs:322, N/larp-game/src/settings.rs:1666 | differs — additional native setting, next start · LARP_RECORD_SIDE |
| `F1 / achievements` | F1 Display | — | P/panels/f1/look.rs:323, P/panels/f1/base/begin.rs:12 | differs — next start via environment unless externally fixed |
| `F1 / pause_entries` | F1 Display | — | P/panels/f1/look.rs:323, P/panels/f1/base/begin.rs:13 | differs — next start via environment unless externally fixed |
| `F1 / screenshot_folder` | F10 Native · F1 Display | — | P/panels/f1/look.rs:324, N/larp-game/src/settings.rs:1675 | differs — additional native setting, live |
| `F1 / dsp_gain` | F10 Native · F1 Display | — | P/panels/f1/look.rs:325, N/larp-game/src/settings.rs:1684 | differs — additional native setting, live · LARP_DSP_GAIN |
| `F1 / panel_shown` | F1 Stats | — | P/panels/f1/look.rs:334, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / perf_overlay` | F1 Stats | — | P/panels/f1/look.rs:335, P/panels/f1/base/begin.rs:8 | differs — next start via environment unless externally fixed |
| `F1 / stats_see` | F1 Stats | — | P/panels/f1/look.rs:336, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / stats_fps` | F1 Stats | — | P/panels/f1/look.rs:337, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / stats_game` | F1 Stats | — | P/panels/f1/look.rs:338, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / stats_picture` | F1 Stats | — | P/panels/f1/look.rs:339, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / stats_gpu` | F1 Stats | — | P/panels/f1/look.rs:340, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / stats_gpu_temp` | F1 Stats | — | P/panels/f1/look.rs:341, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / stats_memory` | F1 Stats | — | P/panels/f1/look.rs:342, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / stats_cpu` | F1 Stats | — | P/panels/f1/look.rs:343, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / stats_specs` | F1 Stats | — | P/panels/f1/look.rs:344, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / stats_graphs` | F1 Stats | — | P/panels/f1/look.rs:345, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / stats_cost` | F1 Stats | — | P/panels/f1/look.rs:346, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / panel_scale` | F1 Stats | — | P/panels/f1/look.rs:347, N/larp-game/src/settings.rs:1149 | differs — uses panel_scale (see main row) |
| `F1 / panel_opacity` | F1 Stats | — | P/panels/f1/look.rs:348, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / panel_color` | F1 Stats | — | P/panels/f1/look.rs:349, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / panel_small_detail` | F1 Stats | — | P/panels/f1/look.rs:352, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / controls` | F1 Controls | — | P/panels/f1/look.rs:363, P/panels/f1/base/begin.rs:31 | differs — keyboard and mouse, pad or DualSense on the next start. Existing environment values win |
| `F1 / mnk` | F1 Controls | — | P/panels/f1/look.rs:363 | differs — mouse and keyboard mode |
| `F1 / game_keyboard` | F1 Controls | — | P/panels/f1/look.rs:363, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / mouse_capture` | F1 Controls | — | P/panels/f1/look.rs:363, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / english_keyboard` | F1 Controls | — | P/panels/f1/look.rs:363, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / sensitivity` | F1 Controls | — | P/panels/f1/look.rs:366, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / native_mouse` | F1 Controls | — | P/panels/f1/look.rs:366, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / invert_y` | F1 Controls | — | P/panels/f1/look.rs:366, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / lmb_melee` | F1 Controls | — | P/panels/f1/look.rs:366, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / menu_mouse` | F1 Controls | — | P/panels/f1/look.rs:366, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / wheel_invert` | F1 Controls | — | P/panels/f1/look.rs:366, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / mouse_linear_look` | F1 Controls | — | P/panels/f1/look.rs:367, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / wheel_sensitivity` | F1 Controls | — | P/panels/f1/look.rs:367, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / map_drag_invert` | F1 Controls | — | P/panels/f1/look.rs:367, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / map_drag_sensitivity` | F1 Controls | — | P/panels/f1/look.rs:367, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / map_key_speed` | F1 Controls | — | P/panels/f1/look.rs:367, P/panels/f1/base/begin.rs:27 | differs — next start via environment unless externally fixed |
| `F1 / first_person` | F1 Controls | — | P/panels/f1/look.rs:369, N/larp-game/src/settings.rs:946 | differs — uses first_person (see main row) |
| `F1 / vehicle_auto_center` | F1 Controls | — | P/panels/f1/look.rs:369, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / keyboard_driving` | F1 Controls | — | P/panels/f1/look.rs:370 | differs — driving toggle |
| `F1 / wheel_hold` | F1 Controls | — | P/panels/f1/look.rs:370, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / bindings_only` | F1 Controls | — | P/panels/f1/look.rs:371, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / prompts` | F1 Controls | — | P/panels/f1/look.rs:375, P/panels/f1/base/begin.rs:18 | differs — next start via environment unless externally fixed |
| `F1 / dualsense` | F1 Controls | — | P/panels/f1/look.rs:376, P/panels/f1/base/begin.rs:19 | differs — next start via environment unless externally fixed |
| `F1 / ds_triggers` | F1 Controls | — | P/panels/f1/look.rs:377, P/panels/f1/base/begin.rs:20 | differs — next start via environment unless externally fixed |
| `F1 / ds_trigger_strength` | F1 Controls | — | P/panels/f1/look.rs:378, P/panels/f1/base/begin.rs:21 | differs — next start via environment unless externally fixed |
| `F1 / ds_trigger_strength_left` | F1 Controls | — | P/panels/f1/look.rs:379, P/panels/f1/base/begin.rs:22 | differs — next start via environment unless externally fixed |
| `F1 / ds_trigger_strength_right` | F1 Controls | — | P/panels/f1/look.rs:380, P/panels/f1/base/begin.rs:23 | differs — next start via environment unless externally fixed |
| `F1 / ds_lightbar` | F1 Controls | — | P/panels/f1/look.rs:381, P/panels/f1/base/begin.rs:24 | differs — next start via environment unless externally fixed |
| `F1 / ds_haptics` | F1 Controls | — | P/panels/f1/look.rs:382, P/panels/f1/base/begin.rs:25 | differs — next start via environment unless externally fixed |
| `F1 / haptics_gain` | F1 Controls | — | P/panels/f1/look.rs:383, P/panels/f1/base/begin.rs:26 | differs — next start via environment unless externally fixed |
| `F1 / generic_pads` | F1 Controls | — | P/panels/f1/look.rs:384, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / pad_map` | F1 Controls | — | P/panels/f1/look.rs:385 | differs — controller mapping |
| `F1 / hid_pads` | F1 Controls | — | P/panels/f1/look.rs:386, P/panels/f1/base/at_once.rs:56 | differs — native panel or input override |
| `F1 / vibration_strength` | F1 Controls | — | P/panels/f1/look.rs:392, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / trigger_vibration_strength` | F1 Controls | — | P/panels/f1/look.rs:393, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / vibration_game` | F1 Controls | — | P/panels/f1/look.rs:394, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / vibration_braking` | F1 Controls | — | P/panels/f1/look.rs:395, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / vibration_traction` | F1 Controls | — | P/panels/f1/look.rs:396, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / vibration_shifts` | F1 Controls | — | P/panels/f1/look.rs:397, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / vibration_damage` | F1 Controls | — | P/panels/f1/look.rs:398, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / vibration_crashes` | F1 Controls | — | P/panels/f1/look.rs:399, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / vibration_landings` | F1 Controls | — | P/panels/f1/look.rs:400, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / lt_strength` | F1 Controls | — | P/panels/f1/look.rs:404, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / rt_strength` | F1 Controls | — | P/panels/f1/look.rs:404, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / strength_step` | F1 Controls | — | P/panels/f1/look.rs:404, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / see` | F1 Tools | — | P/panels/f1/look.rs:413 | differs — menu appearance |
| `F1 / text` | F1 Tools | — | P/panels/f1/look.rs:413 | differs — menu text size |
| `F1 / menu_layout` | F1 Tools | — | P/panels/f1/look.rs:413, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / menu_graphs` | F1 Tools | — | P/panels/f1/look.rs:413, P/panels/f1/base/ready.rs:66 | differs — menu, input or preset action |
| `F1 / home_folder` | F1 Tools | — | P/panels/f1/look.rs:414 | differs — player folder action |
| `F1 / cache_folder` | F1 Tools | — | P/panels/f1/look.rs:414 | differs — cache folder action |
| `F1 / preload_workers` | F10 Native · F1 Tools | — | P/panels/f1/look.rs:415, N/larp-game/src/settings.rs:1738 | differs — additional native setting, next start · LARP_PRELOAD_JOBS |
| `F1 / engine` | F1 Tools | — | P/panels/f1/look.rs:415, P/panels/f1/base/ready.rs:18 | differs — fixed or informational, no local change |
| `F1 / dlc_owned` | F1 Advanced | — | P/panels/f1/look.rs:422, P/panels/f1/base/begin.rs:14 | differs — next start via environment unless externally fixed |
| `F1 / early_depth` | F1 Advanced | — | P/panels/f1/look.rs:426, P/rows.rs:67 | differs — disabled, no corresponding native operation |
| `F1 / relay` | F1 Advanced | — | P/panels/f1/look.rs:427, P/rows.rs:56 | differs — fixed by renderer |
| `F1 / card_steps` | F1 Advanced | — | P/panels/f1/look.rs:428, P/rows.rs:57 | differs — fixed by renderer |
| `F1 / placed_fills` | F1 Advanced | — | P/panels/f1/look.rs:429, P/rows.rs:58 | differs — fixed by renderer |
| `F1 / narrow_barriers` | F1 Advanced | — | P/panels/f1/look.rs:430, P/rows.rs:59 | differs — disabled, no corresponding native operation |
| `F1 / indirect_batch` | F1 Advanced | — | P/panels/f1/look.rs:431, P/rows.rs:60 | differs — disabled, no corresponding native operation |
| `F1 / card_buffers_min_kb` | F1 Advanced | — | P/panels/f1/look.rs:432, P/rows.rs:61 | differs — disabled, no corresponding native operation |
| `F1 / port_constants` | F1 Advanced | — | P/panels/f1/look.rs:433, P/rows.rs:62 | differs — fixed by renderer |
| `F1 / thin` | F1 Advanced | — | P/panels/f1/look.rs:434, P/rows.rs:63 | differs — fixed by renderer |
| `F1 / join_parts` | F1 Advanced | — | P/panels/f1/look.rs:435, P/rows.rs:64 | differs — disabled, no corresponding native operation |
| `F1 / async_submit` | F1 Advanced | — | P/panels/f1/look.rs:436, P/rows.rs:65 | differs — fixed by renderer |
| `F1 / recording_threads` | F1 Advanced | — | P/panels/f1/look.rs:437, P/panels/f1/base/begin.rs:16 | differs — next start via environment unless externally fixed |
| `F1 / bake_flush_narrow` | F1 Advanced | — | P/panels/f1/look.rs:438, P/rows.rs:66 | differs — fixed by renderer |
| `F1 / rain_range` | F1 Advanced | — | P/panels/f1/look.rs:441, P/panels/f1/base/ready.rs:24 | differs — fixed or informational, no local change |
| `F1 / record_guard` | F1 Advanced | — | P/panels/f1/look.rs:441, P/panels/f1/base/begin.rs:15 | differs — next start via environment unless externally fixed |
| `F1 / skip_title_asserts` | F1 Advanced | — | P/panels/f1/look.rs:441, P/rows.rs:46 | differs — live native option |
| `panel_side` | settings.ini | — | N/larp-game/src/settings.rs:1551, P/settings/mod.rs:544 | differs — native descriptor is idle, Tequila figures stay left |
| `Picture preset / ultra` | F1 Picture | — | P/panels/f1/picture.rs:34, P/panels/f1/picture.rs:209 | differs — Series S, performance, RT off, textures low |
| `Picture preset / low` | F1 Picture | — | P/panels/f1/picture.rs:35, P/panels/f1/picture.rs:209 | differs — Series S, performance, RT off, textures half |
| `Picture preset / medium` | F1 Picture | — | P/panels/f1/picture.rs:36, P/panels/f1/picture.rs:209 | differs — Series S, quality, RT off, textures half |
| `Picture preset / high` | F1 Picture | — | P/panels/f1/picture.rs:37, P/panels/f1/picture.rs:209 | differs — Series X, quality, RT off, textures medium |
| `Picture preset / veryhigh` | F1 Picture | — | P/panels/f1/picture.rs:38, P/panels/f1/picture.rs:209 | differs — Series X, dlaa, RT software, textures default |
| `Picture preset / max` | F1 Picture | — | P/panels/f1/picture.rs:39, P/panels/f1/picture.rs:209 | differs — Series X, dlaa, RT hardware, textures default |
| `Picture preset / custom` | F1 Picture | — | P/panels/f1/picture.rs:209 | differs — leaves choices alone |
| `NR / enabled` | F1 DLSS 5 | — | P/panels/f1/neural.rs:9, P/panels/f1/neural.rs:167 | differs — native neural rendering control |
| `NR / preset` | F1 DLSS 5 | — | P/panels/f1/neural.rs:14, P/panels/f1/neural.rs:167 | differs — native neural rendering control |
| `NR / style` | F1 DLSS 5 | — | P/panels/f1/neural.rs:19, P/panels/f1/neural.rs:167 | differs — native neural rendering control |
| `NR / intensity` | F1 DLSS 5 | — | P/panels/f1/neural.rs:24, P/panels/f1/neural.rs:167 | differs — native neural rendering control |
| `NR / tone` | F1 DLSS 5 | — | P/panels/f1/neural.rs:29, P/panels/f1/neural.rs:167 | differs — native neural rendering control |
| `NR / structure` | F1 DLSS 5 | — | P/panels/f1/neural.rs:34, P/panels/f1/neural.rs:167 | differs — native neural rendering control |
| `NR / skin` | F1 DLSS 5 | — | P/panels/f1/neural.rs:39, P/panels/f1/neural.rs:167 | differs — native neural rendering control |
| `NR / mask` | F1 DLSS 5 | — | P/panels/f1/neural.rs:44, P/panels/f1/neural.rs:167 | differs — native neural rendering control |
| `NR / ui` | F1 DLSS 5 | — | P/panels/f1/neural.rs:49, P/panels/f1/neural.rs:167 | differs — native neural rendering control |
| `Export` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:159, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `Import` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:161, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `ExportControls` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:163, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `ImportControls` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:165, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `ResetAll` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:178, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `ExportSave` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:179, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `ImportSave` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:180, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `AutoDetect` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:181, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `ZipLogs` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:182, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `AddPlayer` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:184, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `SwitchPlayer` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:185, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `Close` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:186, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `SaveQuit` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:187, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `SaveNow` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:188, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `Profile` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:195, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `KeybindPresets` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:197, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `ResetControls` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:200, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `TrainerTempt` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:212, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `PadFind` | F1 Controls / Tools / bar | — | P/panels/f1/look.rs:214, P/panels/f1/base/ready.rs:44 | differs — native action or picker |
| `Preload and restart` | F1 Bar | — | P/panels/f1/look.rs:1515 | differs — native restart action |
| `Clear shaders and restart` | F1 Bar | — | P/panels/f1/look.rs:1515 | differs — native restart action |
| `Save and restart` | F1 Bar | — | P/panels/f1/look.rs:1521 | differs — native restart action |
| `Layout / Tequila` | F1 Controls | — | P/panels/f1/look.rs:950, P/panels/f1/base/mouse.rs:1058 | differs — input layout |
| `Layout / Classic` | F1 Controls | — | P/panels/f1/look.rs:951, P/panels/f1/base/mouse.rs:1058 | differs — input layout |
| `Layout / Modern` | F1 Controls | — | P/panels/f1/look.rs:952, P/panels/f1/base/mouse.rs:1058 | differs — input layout |
| `Layout / Custom` | F1 Controls | — | P/panels/f1/look.rs:953, P/panels/f1/base/mouse.rs:1058 | differs — current custom layout, no stock reset |

## F1 input rows

The optional menu splits some classic buttons into two rows. The shared binding line is shown below. Its extra action bindings go to controls.ini. See P/panels/f1/base/mouse.rs:922,977,1070 for availability, writing and preset import. Pad mappings accept a button, a supported action or a macro. These are additional native controls.

| Name | Where | Classic | Native | State |
|---|---|---|---|---|
| `Key / move_up` | F1 Controls | — | P/panels/f1/base/mouse.rs:64, P/panels/f1/base/mouse.rs:862 | differs — writes MoveUp in bindings.ini |
| `Key / move_down` | F1 Controls | — | P/panels/f1/base/mouse.rs:71, P/panels/f1/base/mouse.rs:863 | differs — writes MoveDown in bindings.ini |
| `Key / move_left` | F1 Controls | — | P/panels/f1/base/mouse.rs:78, P/panels/f1/base/mouse.rs:864 | differs — writes MoveLeft in bindings.ini |
| `Key / move_right` | F1 Controls | — | P/panels/f1/base/mouse.rs:85, P/panels/f1/base/mouse.rs:865 | differs — writes MoveRight in bindings.ini |
| `Key / look_up` | F1 Controls | — | P/panels/f1/base/mouse.rs:92, P/panels/f1/base/mouse.rs:866 | differs — writes LookUp in bindings.ini |
| `Key / look_down` | F1 Controls | — | P/panels/f1/base/mouse.rs:99, P/panels/f1/base/mouse.rs:867 | differs — writes LookDown in bindings.ini |
| `Key / look_left` | F1 Controls | — | P/panels/f1/base/mouse.rs:106, P/panels/f1/base/mouse.rs:868 | differs — writes LookLeft in bindings.ini |
| `Key / look_right` | F1 Controls | — | P/panels/f1/base/mouse.rs:113, P/panels/f1/base/mouse.rs:869 | differs — writes LookRight in bindings.ini |
| `Key / sprint` | F1 Controls | — | P/panels/f1/base/mouse.rs:120, P/panels/f1/base/mouse.rs:870 | differs — writes A in bindings.ini |
| `Key / jump` | F1 Controls | — | P/panels/f1/base/mouse.rs:127, P/panels/f1/base/mouse.rs:872 | differs — writes X in bindings.ini |
| `Key / reload` | F1 Controls | — | P/panels/f1/base/mouse.rs:134, P/panels/f1/base/mouse.rs:871 | differs — writes B in bindings.ini |
| `Key / enter_vehicle` | F1 Controls | — | P/panels/f1/base/mouse.rs:141, P/panels/f1/base/mouse.rs:873 | differs — writes Y in bindings.ini |
| `Key / interact` | F1 Controls | — | P/panels/f1/base/mouse.rs:148, P/panels/f1/base/mouse.rs:885 | differs — writes DpadRight in bindings.ini |
| `Key / confirm` | F1 Controls | — | P/panels/f1/base/mouse.rs:155, P/panels/f1/base/mouse.rs:870 | differs — writes A in bindings.ini |
| `Key / cancel` | F1 Controls | — | P/panels/f1/base/mouse.rs:162, P/panels/f1/base/mouse.rs:871 | differs — writes B in bindings.ini |
| `Key / weapon_wheel` | F1 Controls | — | P/panels/f1/base/mouse.rs:169, P/panels/f1/base/mouse.rs:874 | differs — writes LB in bindings.ini |
| `Key / cover` | F1 Controls | — | P/panels/f1/base/mouse.rs:176, P/panels/f1/base/mouse.rs:875 | differs — writes RB in bindings.ini |
| `Key / crouch` | F1 Controls | — | P/panels/f1/base/mouse.rs:183, P/panels/f1/base/mouse.rs:876 | differs — writes LS in bindings.ini |
| `Key / look_behind` | F1 Controls | — | P/panels/f1/base/mouse.rs:190, P/panels/f1/base/mouse.rs:877 | differs — writes RS in bindings.ini |
| `Key / focus` | F1 Controls | — | P/panels/f1/base/mouse.rs:197, P/panels/f1/base/mouse.rs:886 | differs — writes Focus in bindings.ini |
| `Key / menu` | F1 Controls | — | P/panels/f1/base/mouse.rs:204, P/panels/f1/base/mouse.rs:880 | differs — writes Menu in bindings.ini |
| `Key / view` | F1 Controls | — | P/panels/f1/base/mouse.rs:211, P/panels/f1/base/mouse.rs:881 | differs — writes View in bindings.ini |
| `Key / dpad_up` | F1 Controls | — | P/panels/f1/base/mouse.rs:218, P/panels/f1/base/mouse.rs:882 | differs — writes DpadUp in bindings.ini |
| `Key / dpad_down` | F1 Controls | — | P/panels/f1/base/mouse.rs:225, P/panels/f1/base/mouse.rs:883 | differs — writes DpadDown in bindings.ini |
| `Key / dpad_left` | F1 Controls | — | P/panels/f1/base/mouse.rs:232, P/panels/f1/base/mouse.rs:884 | differs — writes DpadLeft in bindings.ini |
| `Key / dpad_right` | F1 Controls | — | P/panels/f1/base/mouse.rs:239, P/panels/f1/base/mouse.rs:885 | differs — writes DpadRight in bindings.ini |
| `Key / shoot_key` | F1 Controls | — | P/panels/f1/base/mouse.rs:246, P/panels/f1/base/mouse.rs:878 | differs — writes RT in bindings.ini |
| `Key / aim_key` | F1 Controls | — | P/panels/f1/base/mouse.rs:253, P/panels/f1/base/mouse.rs:879 | differs — writes LT in bindings.ini |
| `Key / handbrake` | F1 Controls | — | P/panels/f1/base/mouse.rs:260, P/panels/f1/base/mouse.rs:887 | differs — writes Handbrake in bindings.ini |
| `Key / right_stick_mouse` | F1 Controls | — | P/panels/f1/base/mouse.rs:267, P/panels/f1/base/mouse.rs:888 | differs — writes RightStickMouse in bindings.ini |
| `Key / walk` | F1 Controls | — | P/panels/f1/base/mouse.rs:274, P/panels/f1/base/mouse.rs:891 | differs — writes Walk in bindings.ini |
| `Key / horn` | F1 Controls | — | P/panels/f1/base/mouse.rs:281, P/panels/f1/base/mouse.rs:889 | differs — writes Horn in bindings.ini |
| `Key / nitrous` | F1 Controls | — | P/panels/f1/base/mouse.rs:288, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / radio_wheel` | F1 Controls | — | P/panels/f1/base/mouse.rs:295, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / screenshot` | F1 Controls | — | P/panels/f1/base/mouse.rs:302, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / headlights` | F1 Controls | — | P/panels/f1/base/mouse.rs:309, P/panels/f1/base/mouse.rs:890 | differs — writes Headlights in bindings.ini |
| `Key / headlight_mode` | F1 Controls | — | P/panels/f1/base/mouse.rs:318, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / vehicle_duck` | F1 Controls | — | P/panels/f1/base/mouse.rs:325, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / auto_drive` | F1 Controls | — | P/panels/f1/base/mouse.rs:332, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / cinematic_camera` | F1 Controls | — | P/panels/f1/base/mouse.rs:339, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / indicator_left` | F1 Controls | — | P/panels/f1/base/mouse.rs:346, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / indicator_right` | F1 Controls | — | P/panels/f1/base/mouse.rs:353, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / radio_next` | F1 Controls | — | P/panels/f1/base/mouse.rs:360, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / radio_previous` | F1 Controls | — | P/panels/f1/base/mouse.rs:367, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / radio_off` | F1 Controls | — | P/panels/f1/base/mouse.rs:374, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / exit_vehicle` | F1 Controls | — | P/panels/f1/base/mouse.rs:381, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / holster` | F1 Controls | — | P/panels/f1/base/mouse.rs:388, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / sprint_on_foot` | F1 Controls | — | P/panels/f1/base/mouse.rs:395, P/panels/f1/base/mouse.rs:892 | differs — writes Sprint in bindings.ini |
| `Key / jump_on_foot` | F1 Controls | — | P/panels/f1/base/mouse.rs:402, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / crouch_on_foot` | F1 Controls | — | P/panels/f1/base/mouse.rs:409, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / take_cover` | F1 Controls | — | P/panels/f1/base/mouse.rs:416, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / phone` | F1 Controls | — | P/panels/f1/base/mouse.rs:423, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / switch_character` | F1 Controls | — | P/panels/f1/base/mouse.rs:430, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / character_wheel` | F1 Controls | — | P/panels/f1/base/mouse.rs:437, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / special_ability` | F1 Controls | — | P/panels/f1/base/mouse.rs:444, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / map_key` | F1 Controls | — | P/panels/f1/base/mouse.rs:451, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / skip_cutscene` | F1 Controls | — | P/panels/f1/base/mouse.rs:458, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / left_stick_drag` | F1 Controls | — | P/panels/f1/base/mouse.rs:465, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / right_stick_drag` | F1 Controls | — | P/panels/f1/base/mouse.rs:472, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / flight_throttle_up` | F1 Controls | — | P/panels/f1/base/mouse.rs:479, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / flight_throttle_down` | F1 Controls | — | P/panels/f1/base/mouse.rs:486, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / flight_yaw_left` | F1 Controls | — | P/panels/f1/base/mouse.rs:493, P/panels/f1/base/mouse.rs:898 | differs — writes AircraftYawLeft in bindings.ini |
| `Key / flight_yaw_right` | F1 Controls | — | P/panels/f1/base/mouse.rs:500, P/panels/f1/base/mouse.rs:899 | differs — writes AircraftYawRight in bindings.ini |
| `Key / flight_pitch_down` | F1 Controls | — | P/panels/f1/base/mouse.rs:507, P/panels/f1/base/mouse.rs:900 | differs — writes AircraftPitchForward in bindings.ini |
| `Key / flight_pitch_up` | F1 Controls | — | P/panels/f1/base/mouse.rs:514, P/panels/f1/base/mouse.rs:901 | differs — writes AircraftPitchBack in bindings.ini |
| `Key / flight_roll_left` | F1 Controls | — | P/panels/f1/base/mouse.rs:521, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / flight_roll_right` | F1 Controls | — | P/panels/f1/base/mouse.rs:528, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / flight_fire` | F1 Controls | — | P/panels/f1/base/mouse.rs:535, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / flight_gear` | F1 Controls | — | P/panels/f1/base/mouse.rs:542, P/panels/f1/base/mouse.rs:897 | differs — writes AircraftGear in bindings.ini |
| `Key / trigger_strength_up` | F1 Controls | — | P/panels/f1/base/mouse.rs:549, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / trigger_strength_down` | F1 Controls | — | P/panels/f1/base/mouse.rs:556, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / lt_strength_up` | F1 Controls | — | P/panels/f1/base/mouse.rs:563, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / lt_strength_down` | F1 Controls | — | P/panels/f1/base/mouse.rs:570, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / rt_strength_up` | F1 Controls | — | P/panels/f1/base/mouse.rs:577, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / rt_strength_down` | F1 Controls | — | P/panels/f1/base/mouse.rs:584, P/panels/f1/base/mouse.rs:927 | differs — controls.ini action |
| `Key / quick_throw` | F1 Controls | — | P/panels/f1/base/mouse.rs:591, P/panels/f1/base/mouse.rs:893 | differs — writes QuickThrow in bindings.ini |
| `Key / switch_shoulder` | F1 Controls | — | P/panels/f1/base/mouse.rs:598, P/panels/f1/base/mouse.rs:894 | differs — writes SwitchShoulder in bindings.ini |
| `Key / dive` | F1 Controls | — | P/panels/f1/base/mouse.rs:605, P/panels/f1/base/mouse.rs:895 | differs — writes Dive in bindings.ini |
| `Key / vehicle_aim` | F1 Controls | — | P/panels/f1/base/mouse.rs:612, P/panels/f1/base/mouse.rs:896 | differs — writes VehicleAim in bindings.ini |
| `Pad / a` | F1 Controls | — | I/pad_bindings.rs:57, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / b` | F1 Controls | — | I/pad_bindings.rs:58, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / x` | F1 Controls | — | I/pad_bindings.rs:59, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / y` | F1 Controls | — | I/pad_bindings.rs:60, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / lb` | F1 Controls | — | I/pad_bindings.rs:61, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / rb` | F1 Controls | — | I/pad_bindings.rs:62, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / lt` | F1 Controls | — | I/pad_bindings.rs:63, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / rt` | F1 Controls | — | I/pad_bindings.rs:64, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / ls` | F1 Controls | — | I/pad_bindings.rs:65, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / rs` | F1 Controls | — | I/pad_bindings.rs:66, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / view` | F1 Controls | — | I/pad_bindings.rs:67, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / menu` | F1 Controls | — | I/pad_bindings.rs:68, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / up` | F1 Controls | — | I/pad_bindings.rs:69, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / down` | F1 Controls | — | I/pad_bindings.rs:70, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / left` | F1 Controls | — | I/pad_bindings.rs:71, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / right` | F1 Controls | — | I/pad_bindings.rs:72, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / create` | F1 Controls | — | I/pad_bindings.rs:73, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / touchpad` | F1 Controls | — | I/pad_bindings.rs:74, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / guide` | F1 Controls | — | I/pad_bindings.rs:75, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / misc` | F1 Controls | — | I/pad_bindings.rs:76, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / paddle_r1` | F1 Controls | — | I/pad_bindings.rs:77, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / paddle_l1` | F1 Controls | — | I/pad_bindings.rs:78, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / paddle_r2` | F1 Controls | — | I/pad_bindings.rs:79, P/panels/f1/look.rs:485 | differs — controller binding |
| `Pad / paddle_l2` | F1 Controls | — | I/pad_bindings.rs:80, P/panels/f1/look.rs:485 | differs — controller binding |
| `Macro 1` | F1 Controls | — | I/pad_bindings.rs:33 | differs — native controller macro |
| `Macro 2` | F1 Controls | — | I/pad_bindings.rs:33 | differs — native controller macro |
| `Macro 3` | F1 Controls | — | I/pad_bindings.rs:33 | differs — native controller macro |
| `Macro 4` | F1 Controls | — | I/pad_bindings.rs:33 | differs — native controller macro |

## F1 trainer rows

Extra native actions only. They are not v0.6.0 INI options. P/trainer/rows.rs:157 filters grouped choices through P/trainer/mod.rs:265. Values inside a group, individual vehicle models and weapon choices are values of the indicated row, not separate settings. Availability still depends on the running scene and installed hooks.

| Name | Where | Classic | Native | State |
|---|---|---|---|---|
| `Trainer / invincible` | F1 Trainer | — | P/trainer/mod.rs:115 | differs — toggle |
| `Trainer / heal` | F1 Trainer | — | P/trainer/mod.rs:116 | differs — action |
| `Trainer / infinite_stamina` | F1 Trainer | — | P/trainer/mod.rs:117 | differs — toggle |
| `Trainer / ragdoll` | F1 Trainer | — | P/trainer/mod.rs:243 | differs — group choice |
| `Trainer / no_fall_damage` | F1 Trainer | — | P/trainer/mod.rs:120 | differs — toggle |
| `Trainer / infinite_focus` | F1 Trainer | — | P/trainer/mod.rs:121 | differs — toggle |
| `Trainer / fast_regen` | F1 Trainer | — | P/trainer/mod.rs:122 | differs — toggle |
| `Trainer / proofs` | F1 Trainer | — | P/trainer/mod.rs:244 | differs — group choice |
| `Trainer / never_drown` | F1 Trainer | — | P/trainer/mod.rs:128 | differs — toggle |
| `Trainer / super_strength` | F1 Trainer | — | P/trainer/mod.rs:129 | differs — toggle |
| `Trainer / visibility` | F1 Trainer | — | P/trainer/mod.rs:245 | differs — group choice |
| `Trainer / noclip` | F1 Trainer | — | P/trainer/mod.rs:133 | differs — toggle |
| `Trainer / all_off` | F1 Trainer | — | P/trainer/mod.rs:135 | differs — action |
| `Trainer / infinite_ammo` | F1 Trainer | — | P/trainer/mod.rs:136 | differs — toggle |
| `Trainer / damage` | F1 Trainer | — | P/trainer/mod.rs:246 | differs — group choice |
| `Trainer / fire_ammo` | F1 Trainer | — | P/trainer/mod.rs:140 | differs — toggle |
| `Trainer / explosive_ammo` | F1 Trainer | — | P/trainer/mod.rs:141 | differs — toggle |
| `Trainer / no_weapon_wear` | F1 Trainer | — | P/trainer/mod.rs:142 | differs — toggle |
| `Trainer / clean_weapon` | F1 Trainer | — | P/trainer/mod.rs:143 | differs — action |
| `Trainer / fix_vehicle` | F1 Trainer | — | P/trainer/mod.rs:144 | differs — action |
| `Trainer / flip` | F1 Trainer | — | P/trainer/mod.rs:145 | differs — action |
| `Trainer / auto_flip` | F1 Trainer | — | P/trainer/mod.rs:146 | differs — toggle |
| `Trainer / boost` | F1 Trainer | — | P/trainer/mod.rs:147 | differs — action |
| `Trainer / stop_vehicle` | F1 Trainer | — | P/trainer/mod.rs:148 | differs — action |
| `Trainer / freeze_vehicle` | F1 Trainer | — | P/trainer/mod.rs:149 | differs — toggle |
| `Trainer / refuel` | F1 Trainer | — | P/trainer/mod.rs:150 | differs — action |
| `Trainer / make_filthy` | F1 Trainer | — | P/trainer/mod.rs:151 | differs — action |
| `Trainer / invincible_vehicle` | F1 Trainer | — | P/trainer/mod.rs:152 | differs — toggle |
| `Trainer / auto_repair` | F1 Trainer | — | P/trainer/mod.rs:153 | differs — toggle |
| `Trainer / no_dents` | F1 Trainer | — | P/trainer/mod.rs:154 | differs — toggle |
| `Trainer / tyres_never_burst` | F1 Trainer | — | P/trainer/mod.rs:155 | differs — toggle |
| `Trainer / always_clean` | F1 Trainer | — | P/trainer/mod.rs:156 | differs — toggle |
| `Trainer / infinite_fuel` | F1 Trainer | — | P/trainer/mod.rs:157 | differs — toggle |
| `Trainer / unlimited_nitrous` | F1 Trainer | — | P/trainer/mod.rs:158 | differs — toggle |
| `Trainer / engine` | F1 Trainer | — | P/trainer/mod.rs:159 | differs — action |
| `Trainer / lights` | F1 Trainer | — | P/trainer/mod.rs:160 | differs — action |
| `Trainer / doors` | F1 Trainer | — | P/trainer/mod.rs:161 | differs — action |
| `Trainer / hazards` | F1 Trainer | — | P/trainer/mod.rs:162 | differs — action |
| `Trainer / sirens` | F1 Trainer | — | P/trainer/mod.rs:163 | differs — action |
| `Trainer / lock_vehicle` | F1 Trainer | — | P/trainer/mod.rs:164 | differs — action |
| `Trainer / neon` | F1 Trainer | — | P/trainer/mod.rs:165 | differs — toggle |
| `Trainer / invisible_vehicle` | F1 Trainer | — | P/trainer/mod.rs:166 | differs — toggle |
| `Trainer / seatbelt` | F1 Trainer | — | P/trainer/mod.rs:167 | differs — toggle |
| `Trainer / radio_next` | F1 Trainer | — | P/trainer/mod.rs:168 | differs — action |
| `Trainer / remove_tracker` | F1 Trainer | — | P/trainer/mod.rs:169 | differs — action |
| `Trainer / clear_wanted` | F1 Trainer | — | P/trainer/mod.rs:170 | differs — action |
| `Trainer / wanted` | F1 Trainer | — | P/trainer/mod.rs:251 | differs — group choice |
| `Trainer / never_wanted` | F1 Trainer | — | P/trainer/mod.rs:174 | differs — toggle |
| `Trainer / police_ignore` | F1 Trainer | — | P/trainer/mod.rs:175 | differs — toggle |
| `Trainer / everyone_ignores` | F1 Trainer | — | P/trainer/mod.rs:176 | differs — toggle |
| `Trainer / no_random_police` | F1 Trainer | — | P/trainer/mod.rs:177 | differs — toggle |
| `Trainer / suspect` | F1 Trainer | — | P/trainer/mod.rs:252 | differs — group choice |
| `Trainer / lock_suspect_stars` | F1 Trainer | — | P/trainer/mod.rs:181 | differs — toggle |
| `Trainer / time_of_day` | F1 Trainer | — | P/trainer/mod.rs:182 | differs — action |
| `Trainer / sync_clock` | F1 Trainer | — | P/trainer/mod.rs:183 | differs — toggle |
| `Trainer / weather` | F1 Trainer | — | P/trainer/mod.rs:184 | differs — action |
| `Trainer / weather_rain` | F1 Trainer | — | P/trainer/mod.rs:185 | differs — action |
| `Trainer / wind` | F1 Trainer | — | P/trainer/mod.rs:186 | differs — action |
| `Trainer / weather_cycle` | F1 Trainer | — | P/trainer/mod.rs:187 | differs — action |
| `Trainer / waves` | F1 Trainer | — | P/trainer/mod.rs:188 | differs — action |
| `Trainer / sea_level` | F1 Trainer | — | P/trainer/mod.rs:189 | differs — action |
| `Trainer / area_clear` | F1 Trainer | — | P/trainer/mod.rs:247 | differs — group choice |
| `Trainer / reveal_map` | F1 Trainer | — | P/trainer/mod.rs:194 | differs — action |
| `Trainer / nuke_waypoint` | F1 Trainer | — | P/trainer/mod.rs:195 | differs — action |
| `Trainer / waypoint` | F1 Trainer | — | P/trainer/mod.rs:196 | differs — action |
| `Trainer / auto_waypoint` | F1 Trainer | — | P/trainer/mod.rs:197 | differs — toggle |
| `Trainer / objective` | F1 Trainer | — | P/trainer/mod.rs:198 | differs — action |
| `Trainer / nearest_road` | F1 Trainer | — | P/trainer/mod.rs:199 | differs — action |
| `Trainer / nearest_vehicle` | F1 Trainer | — | P/trainer/mod.rs:200 | differs — action |
| `Trainer / forward_5` | F1 Trainer | — | P/trainer/mod.rs:201 | differs — action |
| `Trainer / go_back` | F1 Trainer | — | P/trainer/mod.rs:202 | differs — action |
| `Trainer / save_position` | F1 Trainer | — | P/trainer/mod.rs:203 | differs — action |
| `Trainer / load_position` | F1 Trainer | — | P/trainer/mod.rs:204 | differs — action |
| `Trainer / add_cash` | F1 Trainer | — | P/trainer/mod.rs:249 | differs — group choice |
| `Trainer / switch_character` | F1 Trainer | — | P/trainer/mod.rs:209 | differs — action |
| `Trainer / jason_profile` | F1 Trainer | — | P/trainer/mod.rs:210 | differs — action |
| `Trainer / lucia_profile` | F1 Trainer | — | P/trainer/mod.rs:211 | differs — action |
| `Trainer / wetness` | F1 Trainer | — | P/trainer/mod.rs:250 | differs — group choice |
| `Trainer / hide_me` | F1 Trainer | — | P/trainer/mod.rs:218 | differs — toggle |
| `Trainer / fly_camera` | F1 Trainer | — | P/trainer/mod.rs:248 | differs — group choice |
| `Trainer / hide_hud` | F1 Trainer | — | P/trainer/mod.rs:221 | differs — toggle |
| `Trainer / night_vision` | F1 Trainer | — | P/trainer/mod.rs:222 | differs — toggle |
| `Trainer / screen_look_next` | F1 Trainer | — | P/trainer/mod.rs:223 | differs — action |
| `Trainer / skip_cutscenes` | F1 Trainer | — | P/trainer/mod.rs:224 | differs — toggle |
| `Trainer / auto_skip_fail` | F1 Trainer | — | P/trainer/mod.rs:225 | differs — toggle |
| `Vehicle / compacts` | F1 Trainer | — | P/trainer/vehicles.rs:13 | differs — native selection |
| `Vehicle / sedans` | F1 Trainer | — | P/trainer/vehicles.rs:22 | differs — native selection |
| `Vehicle / coupes` | F1 Trainer | — | P/trainer/vehicles.rs:61 | differs — native selection |
| `Vehicle / suvs` | F1 Trainer | — | P/trainer/vehicles.rs:80 | differs — native selection |
| `Vehicle / pickups` | F1 Trainer | — | P/trainer/vehicles.rs:104 | differs — native selection |
| `Vehicle / muscle` | F1 Trainer | — | P/trainer/vehicles.rs:133 | differs — native selection |
| `Vehicle / sports` | F1 Trainer | — | P/trainer/vehicles.rs:153 | differs — native selection |
| `Vehicle / sports_classics` | F1 Trainer | — | P/trainer/vehicles.rs:171 | differs — native selection |
| `Vehicle / super` | F1 Trainer | — | P/trainer/vehicles.rs:185 | differs — native selection |
| `Vehicle / off_road` | F1 Trainer | — | P/trainer/vehicles.rs:197 | differs — native selection |
| `Vehicle / vans` | F1 Trainer | — | P/trainer/vehicles.rs:208 | differs — native selection |
| `Vehicle / motorcycles` | F1 Trainer | — | P/trainer/vehicles.rs:227 | differs — native selection |
| `Vehicle / bicycles` | F1 Trainer | — | P/trainer/vehicles.rs:251 | differs — native selection |
| `Vehicle / boats` | F1 Trainer | — | P/trainer/vehicles.rs:264 | differs — native selection |
| `Vehicle / helicopters` | F1 Trainer | — | P/trainer/vehicles.rs:301 | differs — native selection |
| `Vehicle / planes` | F1 Trainer | — | P/trainer/vehicles.rs:318 | differs — native selection |
| `Vehicle / emergency` | F1 Trainer | — | P/trainer/vehicles.rs:333 | differs — native selection |
| `Vehicle / military` | F1 Trainer | — | P/trainer/vehicles.rs:342 | differs — native selection |
| `Vehicle / service` | F1 Trainer | — | P/trainer/vehicles.rs:352 | differs — native selection |
| `Vehicle / commercial` | F1 Trainer | — | P/trainer/vehicles.rs:362 | differs — native selection |
| `Vehicle / industrial` | F1 Trainer | — | P/trainer/vehicles.rs:378 | differs — native selection |
| `Vehicle / utility` | F1 Trainer | — | P/trainer/vehicles.rs:393 | differs — native selection |
| `Weapon / handguns` | F1 Trainer | — | P/trainer/weapons.rs:15 | differs — native selection |
| `Weapon / smgs` | F1 Trainer | — | P/trainer/weapons.rs:34 | differs — native selection |
| `Weapon / shotguns` | F1 Trainer | — | P/trainer/weapons.rs:47 | differs — native selection |
| `Weapon / assault_rifles` | F1 Trainer | — | P/trainer/weapons.rs:63 | differs — native selection |
| `Weapon / tactical_rifles` | F1 Trainer | — | P/trainer/weapons.rs:74 | differs — native selection |
| `Weapon / sniper_rifles` | F1 Trainer | — | P/trainer/weapons.rs:82 | differs — native selection |
| `Weapon / lmgs` | F1 Trainer | — | P/trainer/weapons.rs:94 | differs — native selection |
| `Weapon / launchers` | F1 Trainer | — | P/trainer/weapons.rs:101 | differs — native selection |
| `Weapon / throwables` | F1 Trainer | — | P/trainer/weapons.rs:109 | differs — native selection |
| `Weapon / melee` | F1 Trainer | — | P/trainer/weapons.rs:123 | differs — native selection |
| `Weapon / tools` | F1 Trainer | — | P/trainer/weapons.rs:161 | differs — native selection |
| `Weapon / basic` | F1 Trainer | — | P/trainer/weapons.rs:182 | differs — native selection |
| `Weapon / police` | F1 Trainer | — | P/trainer/weapons.rs:191 | differs — native selection |
| `Weapon / swat` | F1 Trainer | — | P/trainer/weapons.rs:201 | differs — native selection |
| `Weapon / heavy` | F1 Trainer | — | P/trainer/weapons.rs:212 | differs — native selection |

## Verification and limits

The standalone unit test of the starter mapping inspected command environment entries without starting a child. The focused tequila-pc tests covered Auto and explicit recording workers, guarding async compute, strict opt-ins and clamp behavior. The larp-game settings tests compared the native table to the embedded classic source. Source enumeration included the TSV and launcher locale files. All 124 classic descriptors and 322 distinct literal launcher and documentation switch names have rows. The 346 environment rows include 24 more names from the classic descriptors. Of these 346, 88 are marked as having no active classic reader, including historical and test names. The feature branch was inspected through Git objects only. Its combined build, launcher execution, frame pacing, card-specific fallbacks, in-game hooks and actual save/restart behavior were not exercised. Optional F1 entries describe routing and availability, not an end-to-end test of each action.
