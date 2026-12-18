# Third-Party & Upstream Attribution

Tequila is distributed under the GNU General Public License v3.0 or later (`LICENSE`).
In addition to Tequila's own work, v0.4.0 incorporates and adapts code and fixes from the following upstream GPL-3.0-or-later projects:

## VODKA (`skuza-oss/vodka`, up to v0.7.7 / commit `6a4f304`)
- Base runtime, D3D12 translation layer, shader translator, and launcher architecture.
- 8–10 GB VRAM safety fixes (`41441a0`, `7132b81`, `f6426ea`, `6cf4b1b`): refusal parking (`LARP_REFUSAL_PARK`), `< 10 GiB` alias-share gating, native AMD `LARP_ALIAS_TILED=1` opt-in, geometry/small card heap sizing, elastic pager shrink, Bind-pool tight `32 MiB` cap + two-window cold `Spare::trim`, and `ownedslab` copy-slab parity (`tight_over_budget`, `LARP_COPY_SLAB_BUDGET`, `LARP_COPY_SLAB_BINS`, `flush_zeros`).
- Non-blocking logger (`crates/larp-core/src/logging.rs`), opt-in scoped barriers (`VODKA_SCOPED_BARRIERS`), `LARP_REFLEX_FRAME_LIMIT` default-off alignment, `LARP_SUBRENDER_WORKERS=auto` per-core cap, and shader lowering fixes.

## larp-more-better / LMB (`larp-more-better`, up to v0.6.3 / commit `af6892c`)
- Stability & crash guards:
  - `crates/larp-hle/src/crashguard.rs` (`LARP_CHILD_GUARD` null-vtable skip for freed composite child entities).
  - `crates/larp-hle/src/recguard.rs` (`LARP_RECSET_GUARD` 16-bit record-set capacity truncation guard).
  - `crates/larp-hle/src/rtultra.rs` (always-on RT Ultra Q3 NaN / 8×8 dot-grid / `SR_DESTROY` guards and opt-in RT presets).
  - `crates/larp-gpu/src/stall.rs` (WDDM paging `SubmissionStall` watchdog lease).
- Visual safety clamps & shader passes:
  - `crates/larp-hle/src/settings.rs` visual clamps (`rt_directional_shadows`, `global_illumination_quality` Ultra, `tree_quality`, `imposter_quality`, `alpha_transmission`, `rt_local_shadows`, `tree_tessellation_enabled`).
  - `DECAL_FINITE_MATH`, `SOUND_LEGACY_MULS`, `FLM3` legacy-mul and exponent-bounds passes, bitcode passes, guarded facts, uniformity analysis, exchange gathering, complete native `CS_SortRayTiles` fix (LDS bounds + LDS histogram scan `LARP_LDS_SCAN` + loop-exit limits `LARP_GUARD_EXITS`), and tune-table vectors (gated to NVIDIA Wave32).
  - 8–10 GB streaming pool cap (`4000 MiB`), `rrhit` / `rrdecode` reflection hit-distance decoding, `host::vblanks` whole-refresh VSync, and `LARP_RT_TL_REFIT` Wine-only gating.

## Other Community Contributions
- `pipeline/manifest.rs` warm manifest adapted from LarpCity (`gamingwithhomie69/larpcity`, GPL-3.0-or-later) and wh0am-i (`skuza-oss/vodka#1314`).
- Subrender worker slot expansion and paired shadows adapted from Whiskey (`@frizzynero`, GPL-3.0-or-later).
- Experimental Frame Warp adapted from tomk134's patch.
