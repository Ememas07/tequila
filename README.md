# Tequila

**[💬 Join Tequila on Fluxer](https://fluxer.gg/bRXXJq3X)** · **[☕ Support on Buy Me a Coffee](https://buymeacoffee.com/recompdev)**

**Tequila v0.7.0** is a Windows D3D12 compatibility runtime with its own desktop launcher, focused on clean visuals, smooth frame pacing, and stability on NVIDIA RTX GPUs (8 GB to 16 GB+) and modern multi-core CPUs.

> **GPU support: NVIDIA RTX only.** AMD Radeon and Intel Arc GPUs are **not supported**.

> **Free and open-source, GPL-3.0-or-later** ([LICENSE](LICENSE)). Tequila builds on earlier open-source projects: where the code comes from and who made what is in [ATTRIBUTION.md](ATTRIBUTION.md).  
> **No game files, copyrighted assets, or proprietary NVIDIA/AMD/Intel runtime DLLs are distributed in this repository or its releases.**

## Community & Support

- **Chat, updates & support:** [Tequila on Fluxer](https://fluxer.gg/bRXXJq3X)
- **Support development:** [Buy Me a Coffee](https://buymeacoffee.com/recompdev)

---

## What's New in v0.7.0

No shader rebuild: your shader cache is kept.

- **Native PC version (experimental, off by default):** made on your PC from your own copy of the game. See [The Native Version](#the-native-version-optional).
- **Textures arrive faster,** with a limit per frame so that they do not cause hitches.
- **FPS caps above 60 without Frame Generation:** 80, 100, 120, 144 and 240.
- **New launcher:** redesigned in its four themes, with a 3D chrome intro and nothing running behind the game.
- **Smoother Frame Generation 3× and 4×** on RTX 40.
- **Mods load once the game is ready,** and the icons on the ultrawide pause map are no longer stretched.
- **Shader progress** shows its speed and the time left.

## What's New in v0.6.0

Shaders are rebuilt once. If you use a preset, press it again once.

- **Max Ray Tracing:** sharper ray traced reflections with DLSS Ray Reconstruction (Beer RR by larp-more-better). The **PS5 Pro** preset turns it on for cards with 12 GB or more.
- **Smoother:** fewer stutters, none after the pause menu and black screens, less input lag with Frame Generation 2x, less work for the graphics card, less video memory, faster loading.
- **Intel P+E processors:** better performance in busy scenes with the "Intel P+E cores" profile.
- **Picture:** draw distance now moves objects too, steadier shadows from the sun and from lamps, and a cleaner interface with Frame Generation.
- **DualSense:** PS5 haptics and the controller's speaker over USB and Bluetooth; lights of GameSir and other RGB controllers.
- **Photo Mode pictures** saved to your Pictures folder, and **Discord Rich Presence** (can be turned off).
- **F9 alerts** only when something is really wrong, and F11 dismisses them.

## What's New in v0.5.2

Hotfix, no shader rebuild: your shader cache is kept.

- **Less grain on shadows** on and around characters (street lamps, car lights and other local lights).
- **Less lighting, car and texture flicker** with Frame Generation or when VRAM is full (notably on 8 GB cards).
- **Phone selfie preview** no longer stays black.
- **Fewer streaming freezes** and less RAM growth in long sessions.
- **No more missing ground** when VRAM runs out.
- **Correct VRAM figures** in the F9 overlay.

## What's New in v0.5.0

- **Smoother:** fewer frame hitches (deferred list translation off by default), distant building lights and road textures stream in on time, and the driver shader cache is trimmed while RAM is tight.
- **Cleaner launcher:** new launcher and in-game overlay design, Unbounded display type, no outlines, new F9 frame-time graph, new background art. F10 now works with the mouse.
- **Launcher in 14 languages:** pick one in Appearance → Language, or leave it on Auto.
- **Share settings:** export your graphics and launch options to a file and import a friend's; PS5 Pro preset beside Series S / X.
- **Visual fixes:** black squares in the sky and with DLSS below Native, flickering textures on RTX 50, moving light on foliage at night, weather stuck on one cycle.
- **Stability & frame generation:** gym crash/hang fixed, scope/binocular FPS drop fixed, XeSS Frame Generation with proper pacing, DLSS 5 no longer paused by the phone, overlay windows no longer taken for the game window.
- **Lighter on the CPU:** Intel CPUs no longer take thousands of exceptions a second on a console instruction, per-block global table lock, Reflex pacing that follows CPU load, faster audio, V-Cache CCD pinning on dual-CCD Ryzen.
- **Memory:** less VRAM used on 8 and 12 GB cards, smaller RT slabs under 10 GB, idle DLSS/RR/FG buffers released, about thirty shaders tuned.

Full release history: [CHANGELOG.md](CHANGELOG.md).

---

## Recommended Hardware

| Component | Entry (8–10 GB VRAM) | Recommended (12 GB VRAM) | High-End (16 GB+ VRAM) |
|---|---|---|---|
| **GPU** (NVIDIA RTX only) | RTX 20/30/40/50 with 8–10 GB | RTX 4070 / 4070 SUPER / 5070 | RTX 4080 / 4090 / 5070 Ti+ |
| **CPU** | 6C/12T with AVX2 (`x86-64-v3`) | 8C/16T (Ryzen X3D or Intel Hybrid) | 8C–16C X3D / Intel 13th–14th Gen |
| **RAM** | 16 GB *(disable pipeline RAM retention if tight)* | 32 GB | 32 GB+ |
| **Storage** | SSD / NVMe SSD | NVMe SSD | PCIe 4.0 NVMe SSD |
| **OS** | Windows 10/11 64-bit | Windows 11 64-bit, HAGS + VRR | Windows 11 64-bit, HAGS + VRR |

---

## Quick Start & Updating

- **Updating from an earlier Tequila release:** open **`tequila-launcher.exe`** and click the version button at the top right for a 1-click update, or extract **`tequila-win64.zip`** into a fresh folder. Your saves and `settings.ini` are preserved.
- **Fresh install:** download **`tequila-win64.zip`** from **Releases**, extract it, run **`tequila-launcher.exe`**, select your game folder, and install the official runtimes from the **Runtimes** tab.
- **First launch:** shaders are compiled once on a fresh install; later launches are fast. Updating from 0.6.0 keeps them.
- **Mods & advanced tuning:** see [docs/mods.md](docs/mods.md), [docs/frame-warp.md](docs/frame-warp.md), and [docs/RECOMMENDED_CONFIG.md](docs/RECOMMENDED_CONFIG.md).

---

## The Native Version (optional)

Tequila can also run the game as a Windows program of its own, made on your PC from your own copy of the game. The classic version stays the default, and it starts by itself whenever the native one cannot.

- **Turn it on:** launcher → **Play** → **Experimental: Native PC renderer** (off by default). Saves, `settings.ini`, key bindings and mods are the same for both.
- **The first start prepares the game once.** The **Play** tab shows both steps and the time left:
  1. *Converting the game's shaders*, about 10 minutes on a fast processor.
  2. *Building pipelines*, a few minutes up to half an hour. **Play now** starts the game and leaves the rest for after you close it.
- **You can stop at any time** with **Cancel**. What is made is kept, and the next start goes on from there. Later starts have nothing to prepare.
- **After an update** the shaders are converted again only if the new Tequila makes them differently. **Play now** uses the old ones for that session.
- **Space:** 7.5 GB free on the drive with Tequila for the first start, of which about 1.5 GB stay in use, and up to 3 GB for pipelines in the cache folder.
- **Where it is:** everything lies in the `native` folder beside `tequila.exe`. Nothing is written to the game's folder. `native\render.pack` and `native\tequila.exe` are made from your game: do not share them.
- **Options without effect there:** Kept mips, Texture streaming policy, LOD fade variants, Rain streak barrier fix, Shader Preparation and Lazy Pipeline Compilation belong to parts only the classic version has. The launcher says so at each of them.
- **If it does not start,** the reason is in the launcher's **Console**; its log is `tequila-native.log` behind **Open Logs Folder** there.

The native version comes from Hustler, Darner and LarpSandwich Native; see [ATTRIBUTION.md](ATTRIBUTION.md).

---

## Building from Source (Windows x64)

Requirements: Rust toolchain (`x86_64-pc-windows-msvc`), LLVM/Clang, Windows SDK, `dxc.exe`, and Node.js 22+ (for the launcher frontend).

```powershell
$env:TEQUILA_BUILD_ID = "0.7.0"
$env:RUSTFLAGS = "-C target-cpu=x86-64-v3 -C lto=fat -C codegen-units=1"
cargo build --release --locked -p larp --bin tequila
```
portwatch-verify-rdcogir2tawp

The compiled engine binary is output to `target\release\tequila.exe`. It has the classic version alone; `scripts\build-release.ps1` builds the whole package with the native version (`native/`, a workspace of its own).
