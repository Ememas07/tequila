# Third-Party & Upstream Attribution

Tequila is free and open-source software distributed under the GNU General Public License v3.0 or later ([LICENSE](LICENSE)).
In addition to Tequila's own development (`recompdev`, `Xmarc`), v0.4.0 builds upon and adapts selected fixes from the following upstream GPL-3.0-or-later projects and community contributors:

## Upstream Projects
- **VODKA** (`skuza-oss/vodka`, up to v0.7.7): base runtime, D3D12 translation layer, shader translator, launcher foundation, 8–10 GB VRAM pool/copy-slab safety fixes, non-blocking logging, and frame-limit defaults.
- **larp-more-better (LMB)** (up to v0.6.3 & v0.7.0 lock-free shadow radix): stability and crash guards (`crashguard`, `recguard`, `rtultra`, WDDM paging-stall watchdog), visual safety clamps, native ray-tile sorting shader fixes, whole-refresh VSync, and lock-free 64 KiB shadow radix page table.

## Community Contributions
- **Whiskey** (`nerofrizzy`): subrender worker expansion, paired shadow work, and earlier engine optimization waves.
- **LarpCity** (`gamingwithhomie69/larpcity`) & **wh0am-i**: warm pipeline manifest foundation.
- **tomk134**: experimental Reflex Frame Warp support.
- **Community testers on Fluxer**: live testing, bug reports, and telemetry validation across 6–16 GB+ GPUs.
