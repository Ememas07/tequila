# Changelog — Tequila

## v0.7.3-marc.5 (2026-12-27) — in progress

Not released yet: the notes are written at the release.

## v0.7.3-marc.4 (2026-12-27) — Shorter freezes on 6-core processors, a working phone gallery, and no more green films

> Community build of Marc's fork. An official `recompdev/tequila` release always takes priority in **Check for Updates**.

**Coming from marc.1, marc.2 or marc.3?** Turn on **Include Marc Fork Updates** to get this build in the launcher. **From marc.6 or older,** download it by hand: your launcher offers the official 0.7.2 instead.

**How it was tested:** by our automated tests, not in the game. If something is better or worse for you, press **Report a problem** and paste the `.zip` in chat.

### Performance (Native)
- **Shorter freezes when the processor is busy,** most of all with 6 cores or fewer. The threads that bring textures to the graphics card could be kept waiting by the game's own threads, for up to a tenth of a second in our test. They now go first. This does not remove every freeze.
- **The map and scopes no longer freeze the game for up to 0.4 seconds each time** when the graphics card runs short of memory. This came with marc.2. It can still happen once per session, or more often when the memory is nearly full.
- **Less shared memory in use after long sessions.** Memory that textures are loaded through now goes back while you play.
- **659 more shaders are prepared before you play.** They used to load in the middle of the game, once on every PC. The first start after this update prepares them, so it can take a little longer. Shaders nobody has met yet can still load while you play.

### Fixed (Native)
- **The phone's gallery and camera work with the data folder on a drive `G:` or `T:`** (#140). Before, the game said it was not saved properly and the phone froze.
- **No green picture at the start with Skip intro on.** It is black now.
- **TVs that are on where you load your save play their programme with Skip intro on.** Before, they could stay green.
- **Left click shoots with the jf-pc-native-controls mod** and no controller plugged in. The game never took the mod's controls for a controller of the player's. Not confirmed in the game yet.

### Fixed (Classic)
- **Play works in a newly unzipped folder.** Classic needs a Direct3D file from Microsoft that came only with a visit to **Runtimes**; without it, Play ended with exit code 1. Tequila now puts it there itself.

### Launcher
- **"Exit code 1" now comes with the reason.** The launcher shows the error Tequila gave, for example that Resizable BAR is not active.
- **MFG-Unlocker 1.8.2.** If you use it, press **Update** on the Play page or in Runtimes; until then you keep the version you have. 3x and 4x were not tested.

### Known problems
- **Blurry shadows,** more so with DLSS: being looked into.
- **Grainy or streaky water** with Ray Reconstruction and Max Ray Tracing: not looked into yet.
- **Cards with 8 GB** can fill up after a while of play, which can make the game stutter.
- **Longer freezes of half a second or more,** where the graphics card stops for a moment: the cause is not known yet.
- **Shadows flicker with DLSS** inside some stores. DLAA is said to avoid it.
- **Bright squares on dark ground** or in reflections (#71): the cause is not known yet.

## v0.7.3-marc.3 (2026-12-27) — Fewer freezes, less work per frame, and better support for mods

> Community build of Marc's fork. An official `recompdev/tequila` release always takes priority in **Check for Updates**.

**Coming from marc.1 or marc.2?** Turn on **Include Marc Fork Updates** to get this build in the launcher. **From marc.6 or older,** download it by hand: your launcher offers the official 0.7.2 instead.

**Thanks to [@albiiced](https://github.com/albiiced)** for the pause menu fix, the optimizations, the Homestead change and the save events for mods.

**How it was tested:** by our automated tests. **We did not measure FPS,** so please tell us whether it runs better or worse for you: press **Report a problem** and paste the `.zip` in chat.

### Performance (Native)
- **Fewer short freezes while the game loads new areas.** A few small textures that the game keeps changing had to wait behind everything that was loading, which could stop the picture for up to 50 ms. They now go first.
- **Less work per frame, on any graphics card:** only data that changed is sent to the card, and there are fewer waits and fewer repeated driver calls. `LARP_PC_RENDER_REUSE=0` and `LARP_PC_RENDER_WRITTEN_PARTS=0` turn two parts of this off.
- **Shaders the game is waiting for are prepared before the others.**

### Fixed (Native)
- **Trophies** and **Tequila menu** in the pause menu open every time. Before, only the first press in a session worked, and later ones could open the game's own settings.

### Mods (Native)
- **Homestead loads before all other mods,** and the others wait until it has found the game, 3 seconds at most. Your saved load order is not changed. `TEQUILA_HOMESTEAD_START=0` turns this off. Without Homestead nothing changes.
- **For mod makers:** `tequila_story_subscribe_v1` tells a mod when a Story Mode save was loaded or written, so it can keep its own data matched to each save. Save files stay the same.

### Known problems
- **Longer freezes of half a second or more,** where the graphics card stops for a moment: one player reported them, and the cause is not known yet.
- **Shadows flicker with DLSS** inside some stores. DLAA is said to avoid it. We have not looked into it yet.
- **Bright squares on dark ground** or in reflections (#71): the cause is not known yet.

## v0.7.3-marc.2 (2026-12-27) — Ray Reconstruction and Max RT on every card, and a search in Settings

> Community build of Marc's fork. An official `recompdev/tequila` release always takes priority in **Check for Updates**.

**Coming from marc.1?** Turn on **Include Marc Fork Updates** to get this build in the launcher. **From marc.6 or older,** download it by hand: your launcher offers the official 0.7.2 instead.

**How it was tested:** in the game on one PC, where Ray Reconstruction, Max Ray Tracing and the search worked and no sudden popping was seen, and by our automated tests. **Whether 8 GB cards stay within their memory now is not confirmed yet.** If you have one, please tell us how it goes: press **Report a problem** and paste the `.zip` in chat.

### Ray tracing (Native)
- **Ray Reconstruction and Max Ray Tracing stay on when you turn them on,** whatever card you have. The **Force Ray Reconstruction & Max RT** option is gone, because it is no longer needed.
- **Less graphics memory in use:** pictures the game no longer draws into give their memory back. When the card still runs short, textures make room, so some may be less sharp for a while.
- **Fixed: cars and people popping into reflections close to you.** They now show up in ray-traced reflections from farther away, up to about twice as far as before on the lowest setting. What it costs in FPS was not measured. `LARP_RT_FAR_OBJECTS=0` goes back.

### Launcher
- **Search in Settings:** type a word above the tabs, or press `Ctrl+K` on any page, and go straight to the setting. It works in every language of the launcher.
- **Lost shader files** can be restored by the launcher again. In our earlier builds it did not know its own files.

### Known problems
- **Trees that stay blurry:** far trees are meant to look simpler. If one stays a blob when you stand right next to it, please send a screenshot and the `.zip` from **Report a problem**.
- **Bright squares on dark ground** or in reflections (#71): the cause is not known yet.

## v0.7.3-marc.1 (2026-12-27) — Everything from the official 0.7.2, plus the fork's own options

> Community build of Marc's fork. An official `recompdev/tequila` release always takes priority in **Check for Updates**.

**Coming from marc.6 or older?** Your launcher will offer you the official 0.7.2 and not this build. Download this one by hand. From here on, turn on **Include Marc Fork Updates** to get the next marc builds in the launcher.

**How it was tested:** by our automated tests only. We did not try this build in the game. If something is wrong, press **Report a problem** and paste the `.zip` in chat.

### New: all of the official 0.7.2
- Trophies, the Mods page, Import from Previous TEQUILA, and its fixes for Native, controllers and Series S. The full list is in the section for v0.7.2 below.

### Only in this fork
- **Force Ray Reconstruction & Max RT**, in the upscaling settings: turns both on for cards under 10 GB too. There they can use more memory than the card has, which costs FPS. Off by default.
- **Report a problem:** one click makes an anonymized `.zip` and copies it, ready to paste in chat with `Ctrl+V`.
- **Input mods** such as TrueKeys and jf-pc-native-controls work in Native, with the cursor locked and released as it should be (#89).
- **Xbox controller triggers** vibrate a little softer than in the official version (#66).
- **Cards with 8 GB:** Native keeps less memory in reserve when the card is short of it (#73).
- **Shaders from an older Tequila folder** are taken over by themselves when they fit (#90).
- **CPU % in F9** matches the Task Manager (#85).
- **Without Resizable BAR** (experimental, off by default): `setx LARP_PC_RENDER_SHARED 1` and a restart of the launcher starts Native with a faster way to the card's memory (#100). It was measured in a small benchmark only.

### Known problems
- **Bright squares on dark ground** or in reflections (#71): the cause is not known yet.
- **Models with little detail close to the camera** or in reflections: we are looking into it.

## v0.7.2 (2026-12-26) — Trophies, fixes for the native version, mods and Series S

**Your shaders are kept** when you come from 0.7.1: only the one for fog is made again.

### Trophies
- **The game's 54 trophies, on your PC.** A new **Trophies** page in the launcher shows the ones you have and how far you are with the others. Those worth 50 G or more have a golden cup and a sound of their own.
- **A notice in the game** when you unlock one, in the colours of your theme with a soft sound.
- **Make it yours:** **Customize** on that page has three sizes, six places on the screen, and how loud it is.
- **Classic and native** share the same list. What your save already has is taken over at the first start, without a row of notices.
- **On by default;** **Record trophies** on that page turns it off. It stays on your PC and has no link to an Xbox account.

### Fixed in both versions
- **Fog and clouds:** one of our programs wrote its light into the wrong textures (found by Stervakim in #91, by Ememas07 in #95).

### Fixed in the native version
- **It starts with ray tracing off** (#55, #59, by Ememas07 in #96). It closed there with 0x80000003.
- **Series S: pitch-black shadows** (#55, by ssobii2 in #57, with pictures before and after). In that mode a program of the game wrote past the end of its list and wiped the settings of the light probes behind it. This may help with the white glare too, but that is not confirmed.
- **Textures that were already gone** no longer stay in use by the graphics card, which could show wrong textures or end the game (by spidercraft in #60).
- **Roads, walls and floors seen at a flat angle are sharp:** 16x anisotropic filtering on every surface texture (from Darner). `LARP_ANISO_ALL=0` goes back.
- **Stains and markings** no longer lose whole squares of 8 by 8 pixels (from Darner).
- **Moving objects no longer go missing from ray traced reflections** in crowded places, on cards with 10 GB or more (from LMB).
- **HDR:** no more white dots with sharpening (from Darner).
- **Sound no longer drops out at high frame rates,** and saving works at any frame rate (from LMB).
- **Phone camera:** its picture is no longer too bright. The dark edges when aiming and driving fast follow your setting (from LMB).
- **Loading screens and the main menu stop at 60 FPS,** so the graphics card no longer runs at full load there. The pause menu, the map and the game are not capped. `LARP_LOADING_FPS=0` turns it off.
- **Frame Generation** starts once the picture is steady after a loading screen, and its panels are drawn right in borderless.
- **Windows 10, and Windows 11 before 24H2:** the native version can start there with Resizable BAR on and Windows' Developer Mode on. The message says what is missing (#61, by Ememas07 in #67).
- **RTX 20 and other cards Windows says no for:** NVIDIA's driver is asked for the memory too, without a setting (by Ememas07 in #67).
- **PCs without Resizable BAR stay on the classic version,** which is much faster there. `LARP_PC_RENDER_SHARED=1` starts the native one anyway, at 7 to 15 FPS (by Ememas07 in #67).
- **PCs with two graphics cards:** the card that was checked is the one that is used.
- **Cards under 10 GB:** Max Ray Tracing stays off where Ray Reconstruction would have to step aside for lack of memory. F10 shows if it is really on (by Ememas07 in #73).

### Mods
- **New Mods page:** drop a `.zip`, a folder, a `.dll` or an `.asi` on it, or use **Add files…** and **Add folder…**. It asks before it replaces a file, says when a mod cannot load and why, and **Remove** keeps the mod in `mods\removed`.
- **Mods made for the classic version, and VISE, load in the native one too** (by Ememas07 in #66).
- **MFG Unlocker's dynamic mode** works in the native version, also with a DLSS preset of your choice (by Ememas07 in #74).

### Controllers
- **First-person shortcut** for controllers, off by default, in F10 of the native version: Square/X with D-Pad Down, L3 with R3, or a Steam grip (from LMB).
- **Xbox controllers:** vibration follows the game's slider and no longer stays on (by Ememas07 in #66).
- **PlayStation button pictures** corrected (by Ememas07 in #35).
- **A button that is stuck when the controller connects** is ignored until it is let go (from Darner).

### New options in the native version (F10, all off or neutral by default)
- **Sharper textures**, **Color temperature**, and the strength of the dark screen edges without a restart (from Darner).
- **NR Passes** and **NR Color Tone** for DLSS 5 neural rendering (from Darner).

### Launcher
- **Lists (resolution, aspect ratio, DLSS and the others) open in the look of the launcher,** no longer as a grey Windows list.
- **Prepare Shaders works for the native version** (by Ememas07 in #52): prepare everything before you play.
- **Import from Previous TEQUILA**, in PC Setup: brings your saves, settings, keys, mods and compatible shaders from another folder. It only copies, and backs up what is there first.
- **NVIDIA shader cache:** the button works on Windows accounts that are not administrators.
- **Keybinds** opens even when `bindings.ini` has lines Tequila does not know, and keeps them (#54, by Ememas07 in #75 and timorjay in #70).
- **All 14 translations** have the new texts.

### Not tested
- Tested on one PC (RTX 4080 SUPER, Windows 11). Windows 10, AMD cards, cards without ray tracing, PCs without Resizable BAR and PCs with two graphics cards were not tested by us.

## v0.7.2-marc.6 (2026-12-26) — One-click "Report a problem" button

> Community build of Marc's fork. An official `recompdev/tequila` release always takes priority in **Check for Updates**.

**How it was tested:** the launcher frontend build, `--locked` backend tests, a real-log privacy scan, and Windows clipboard (`CF_HDROP`) verification all passed locally. Pasting the copied `.zip` directly into Fluxer and running the game were not tested on this PC — please try `Ctrl+V` in Fluxer after clicking **Report a problem**.

### Added
- **One-click "Report a problem" button** (in the top bar from any tab and next to **Copy Support Bundle** in **Console**): creates a single anonymized `.zip` in `logs\reports\` and copies it to the Windows clipboard as a file, ready to paste in chat with `Ctrl+V`. No form, no questions, no screenshots, and nothing is sent automatically. If copying fails, a **Show in folder** button lets you drag the file into chat instead.
- **What the zip contains:** `summary.txt` (the same anonymized content as **Copy Support Bundle**), `report.json` (launcher/engine versions, hardware, PC Setup checks, mods/proxies, session summaries), condensed recent game and shader-prepare logs, native logs, recent crash and stall records (`crashes.log`, `stalls.log`), and sanitized settings (`settings.ini`, `launch.json`, `bindings.ini`). User names, profile paths, PC name, emails, tokens, and controller serials are stripped; saves, memory dumps, and screenshots are never included.
- Translations for all 14 launcher languages.

## v0.7.2-marc.5 (2026-12-26) — Native start crash, Resizable BAR check, black shadows and fog

> Community build of Marc's fork. An official `recompdev/tequila` release always takes priority in **Check for Updates**.

**How it was tested:** the fixes passed our automated tests, but we did not try this build in the game ourselves. The author of the black shadows fix did try that fix in the game. If something is wrong, please report it with your log.

**The first Native start after this update can take longer**, because more shaders are prepared before you play. You can press **Play now** at any time.

### Fixed
- **Native crashed a few seconds into the start with ray tracing off** (error `0x80000003`), and the launcher went back to Classic (#55, #59).
- **Native refused some NVIDIA cards that can run it**, with a message that they lack Resizable BAR. The check now asks NVIDIA's driver itself, and the message says what it answered.
- **Windows 10, and Windows 11 before 24H2:** Tequila now asks Windows for the memory Native needs (#61). See below for what you have to turn on.
- **Black shadows on the Series S profile** (by ssobii2, #57): places without direct sunlight were almost completely black.
- **Fog and clouds** (reported with the fix by Stervakim, #91): part of their light went into the wrong textures.
- **Stutter in the first Native session:** marc.3 and marc.4 came without the list of shaders to prepare before you play, so a first session could stutter. The list, the one from the official 0.7.1, is back.

### Low FPS, or "Classic" instead of Native?
Native needs Resizable BAR.
- **Windows 11 24H2 or newer:** turn on Resizable BAR in your BIOS.
- **Windows 10, or Windows 11 before 24H2:** turn on Resizable BAR in your BIOS, and also Developer Mode in Windows (Settings, "For developers"). This is new and not confirmed on a real Windows 10 PC yet.
- **Card or board without Resizable BAR:** the game uses Classic. In marc.3 Native ran there out of system memory, at about 7-15 FPS.

### Experimental: Native without Resizable BAR
For players whose graphics card or board has no Resizable BAR and who get Classic today.
- **To try it:** open Command Prompt, run `setx LARP_PC_RENDER_SHARED 1`, then close the launcher completely and start it again.
- **To go back to Classic:** run `setx LARP_PC_RENDER_SHARED 0` and restart the launcher.
- It has only been measured in a small benchmark and has not been tried in the game yet, so expect problems. It also uses more system memory.

### Known problems
- **Bright squares on dark ground** or in reflections (#71): the cause is not known yet.
- **Native without Resizable BAR** is experimental and off by default (see above).

### Build
- Built with full optimisation again (fat LTO), as marc.3 and the official releases are. The difference in FPS was not measured.

## v0.7.2-marc.4 (2026-12-26) — Streamline/NGX/NVAPI IAT routing, ReBAR diagnostics, F9 CPU %, DLSS/RR sync, input mod compat & CI speedup

> Pre-release community build (`0.7.2-marc.4` per SemVer 2.0, strictly `< 0.7.2` and `> 0.7.2-marc.3`).
> **Check for Updates** supports both Marc's fork (`Ememas07/tequila`) and official `recompdev/tequila`, with **official releases always taking priority**.

### Fixed
- **Streamline / MFG Unlocker with forced DLSS presets (#74)**: routes `_nvngx.dll` (`render/dlss.rs`) and `nvapi64.dll` (`render/driver_profile.rs`) export resolution through the main executable's hooked `GetProcAddress` IAT slot alongside `sl.interposer.dll` (`render/streamline.rs`), and skips calling `slDLSSGGetState` at init before swapchain creation when MFG Unlocker is loaded (unless `LARP_MFG_STREAMLINE_MOST=1`). Note: NVIDIA App DRS overrides (e.g. Frame Generation Preset C) still act inside `nvngx_dlssg.dll` / `MFGUnlocker.dll` and should be re-tested on RTX 40 hardware.
- **Native ReBAR-off performance & diagnostics (#67)**: keeps NVAPI CVV enabled by default with opt-in `LARP_PC_RENDER_SHARED=1`, tracks `USING_SHARED` via `cvv::heap_with_locality()`, appends ` (ReBAR OFF / L0)` to the F9 card label when falling back to system memory, and logs prominent ReBAR-off warnings.
- **Water contact lag / VRAM heap thrashing (#73)**: raises `spare_limit(true)` from `2` to `4` heaps (16 MiB), adds `LOW_SHORT` (8 MiB) + `low_limit(short)` so prefetch and idle trimming stop oscillating under VRAM pressure, adds a 2s/60-frame cooldown in `heaps_go()`, and debounces unwanted RR feature teardown (`UNWANTED_SHORT = 30`).
- **Native pipeline worker regression**: restores `AHEAD_BESIDE = 4` in `render/pipelines.rs`.
- **F9 CPU % telemetry (#85)**: dynamically loads `pdh.dll` for `\Processor Information(_Total)\% Processor Utility` so CPU % matches Task Manager on boosted CPUs, and updates the F9 `CPU` row to prefer `cpu_pc_pct.or(cpu_game_pct)`.
- **DLSS / Ray Reconstruction preset sync & logging (#88)**: tracks `ACTIVE_PRESET` (Classic) and `LAST_WAS_RAYS` (Native), supports `LARP_FORCE_RT` alongside `LARP_RR_FORCE` plus `LARP_RR_PRESET` fallback, adds structured `dlss_state` logging on init/toggle, and adds the launcher **Force RR / Max RT** toggle (`rrForce`) with a 10 GiB VRAM floor.
- **Input mod compatibility & cursor lock (#89)**: restores Classic `EARLY_PROXIES` load order and `mnk::refused()` raw-key passthrough for `jf-pc-native-controls`, adds a Native `GameInputCreate` COM shim (`gameinput_shim.rs`), detects external input mods (`TrueKey`/`TrueKeys`, `native_input.dll`) case-insensitively, and fixes cursor lock/unlock and `F6` hotkey handling.

### Launcher
- **Auto-migrate compatible Tequila native shaders (#90)**: expands portable installation discovery, adds locking and atomic `.part` copies with compatibility metadata checks, logs outcomes via `log_auto_shader()`, and re-triggers on startup, `larpExe` changes, and switching to Native without overwriting higher-priority notices.

### CI
- **Parallelized Windows release workflow**: splits `.github/workflows/release.yml` into 5 jobs (`prepare` → `build-native` + `build-launcher` → `build-classic` → `package-and-release`) with concurrency cancellation, `lto=auto`, Agility SDK + pnpm caching, and `cache-on-failure: true` / `save-if: "true"`.

## v0.7.2-marc.3 (2026-12-26) — MFG Unlocker Native fix

> Pre-release community build (`0.7.2-marc.3` per SemVer 2.0, strictly `< 0.7.2` and `> 0.7.2-marc.2`).
> **Check for Updates** supports both Marc's fork (`Ememas07/tequila`) and official `recompdev/tequila`, with **official releases always taking priority**.

### Fixed
- **MFG Unlocker on Native (#66, #74)**: restores `OptionalHeader.SizeOfImage` via RAII immediately after classic mod loading so `native/tequila.exe`'s PE Import Directory inside `.pcdata` remains readable to `MFGUnlocker.dll` (and any other IAT-hooking DLLs), and resolves all `sl.interposer.dll` exports before `slInit` so MFG Unlocker's dynamic gateway and UI hooks initialize reliably on Native.

## v0.7.2-marc.2 (2026-12-26) — Dual-repo updater, shader auto-import & Native fixes

> Pre-release community build (`0.7.2-marc.2` per SemVer 2.0, strictly `< 0.7.2` and `> 0.7.2-marc`).
> **Check for Updates** supports both Marc's fork (`Ememas07/tequila`) and official `recompdev/tequila`, with **official releases always taking priority**.

### Fixed
- **Native crash with `worldsmith.dll` (#66)**: `program::read` now bounds checks using the actual section table end instead of shrunk `OptionalHeader.SizeOfImage`, so classic mod compatibility patching no longer triggers `"this is not the game's own PC program"`.
- **TrueKeys / custom `bindings.ini` support**: launcher parser now preserves `[Section]` headers, `;` comments, lines without `=`, unknown `Key = Value` entries, and unsupported action tokens instead of failing, and keeps the **Keyboard and mouse** and **DualSense** controls accessible even if `bindings.ini` fails to read.
- **MFG Unlocker Dynamic mode on Native**: routes `sl.interposer.dll` export resolution through the main executable's hooked `GetProcAddress` IAT slot so MFG Unlocker installs its dynamic gateway, UI tag gateway, and `slPCLSetMarker` wrapper in Native just like Classic.
- **8 GB VRAM spill & Max Ray Tracing fallback on Native**: tightens the 7–9 GiB `small_card` streamed memory target below Series S's native pool (`3328 MiB` on 8 GB cards), trims idle heaps to 2 under VRAM pressure, releases unwanted Ray Reconstruction features immediately when VRAM is short, and prevents Max Ray Tracing (`beer_rr`) from stripping reflection denoisers on cards below 9.5 GiB where RR steps aside (unless `LARP_RR_FORCE=1`).

### Launcher
- **Dual-repo auto-updater**: adds **Include Marc Fork Updates (Ememas07/tequila)** in Settings → Advanced with SemVer 2.0 numeric prerelease ordering (`0.7.2-marc < 0.7.2-marc.2 < 0.7.2-marc.3 < 0.7.2-marc.10 < 0.7.2`). Official `recompdev/tequila` releases always take priority.
- **Automatic compatible shader import**: automatically detects and imports compatible `native/render.pack`, `native/render.pipelines`, and `cache/pipelines/pc/{pipelines.bin, pipelines.list}` from previous TEQUILA installations (verifying game build hash, step version, file size, `HPCPIPE1` headers, and `D3D12Core.dll` stamp; never copying path-specific `ready-*.bin` markers). Also available as a checkbox in **Import from Previous TEQUILA**.

## v0.7.2-marc (2026-12-26) — Community native fixes & previous TEQUILA import

> Pre-release community build combining 5 open PRs against `recompdev/tequila` v0.7.1.
> **Check for Updates** still points to the official `recompdev/tequila` repository, so you will be offered official **v0.7.2** once released.

### Included Fixes
- **Prepare Shaders button for Native** (#52): makes the launcher's Prepare Shaders button work with the Native PC renderer.
- **Native performance improvements** (#65): reduces D3DSCache contention, avoids zlib zero-fill overhead, and fixes `native-prepare` `Sheet` layout.
- **DualSense / PS5 prompt glyph refinements** (#35): refines L2/R2, L1/R1, Options, and L3/R3 glyphs for both Classic and Native.
- **Classic-to-Native / VISE mod compatibility, Xbox trigger hook chaining & Series X vibration fix** (#66): loads root proxies (`xinput1_4.dll`, `winmm.dll`, `dinput8.dll`, `version.dll`), hands mapped image to VISE (`vise_core.dll`), restores classic PE header fields when VISE is absent, chains `scripthook` over existing `E9`/`FF 25` mod hooks, scales Xbox impulse triggers by the in-game vibration slider, clears SDL rumble on takeover, deduplicates `SetVibration` reports, and softens default trigger gains.
- **Native Resizable BAR / `GPU_UPLOAD` fallback** (#67): automatically falls back to ordinary system memory (`L0`) when ReBAR is off or Windows lacks `GPU_UPLOAD` (`LARP_PC_RENDER_SHARED=0` turns it off).

### Launcher
- **Import from Previous TEQUILA**: copy-only importer (with automatic backup) in Settings and PC Setup to bring saves, mods, VISE plugins, per-title settings, `bindings.ini`, and game paths/launch options from an older TEQUILA folder without touching core runtimes or launcher theme.

## v0.7.1 (2026-12-26) — Native PC version: the update brings all its files

**Your shaders are kept:** nothing is rebuilt when you come from 0.6.0 or 0.7.0.

### Fixed
- **Native version: the automatic exposure waits for its measurement to be reset**, as the classic version already did. This may help with the white glare some players get in Series S mode, but that is not confirmed.
- **The native version's files now come with the update.** The updater of 0.6.0 left the `native` folder out, and the launcher then said **Files missing**. `tequila.exe` now carries every file the native version needs, its Direct3D 12 component included, and puts them in place when you turn it on.
- **The native version showed "v0.6.0"** in the performance overlay and in the F1 menu. It was only the label.
- **Native version: the Ray Reconstruction preset (D, E, F) is now saved** and used again at the next start. The PS5 Pro and Series S/X presets put it back to Auto.
- **DualSense: the phone and menu sounds play on your main output again** (#44, by SPIN0ZAi). They went to the controller's speaker by default. **DualSense Speaker** in Settings → Keybinds sends them there again; it is off once for everybody.

### Launcher
- **Keyboard and mouse**, in Settings → Keybinds: turn it off to play with a controller only. From the next start the game ignores both, and the cursor stays free for other apps.
- **Aspect ratio**, in Settings → Graphics (after VODKA): 16:9, 16:10, 21:9, 32:9, 3:2 or 4:3. It sets Resolution to the largest size of that shape that fits your screen. With **Window mode** on Windowed you get an ultrawide window on a 16:9 screen.
- **14 more resolutions**, 1920x800, 2560x1080, 3840x1600 and 5120x1440 among them, grouped by shape in the list.
- **Hide Pipeline Banner** (#4), in Settings → Graphics: hides the "Compiling pipelines" bar. The pipelines are still made in the background.
- **When the native version does not start, the launcher says why** next to "playing the classic one", instead of leaving the reason in `tequila.log`.
- **PC Setup** no longer reports files as missing when Tequila makes them itself at the first start.

## v0.7.0 (2026-12-26) — Native PC version (experimental), faster textures, new launcher

**Your shaders are kept:** nothing is rebuilt when you come from 0.6.0. The classic version stays the default.

Figures below were measured on one PC (RTX 4080 SUPER, Core i5-14600KF, 32 GB, 3440×1440) with VIrage. The gain depends on your PC and on the place.

### Experimental: Native PC renderer (off by default)
- **A native Windows version of the game, made on your PC from your own copy.** Turn it on with **Experimental: Native PC renderer**, in Play or in Settings → Game & Paths. If it cannot start, the classic version starts instead and says why.
- **More FPS in the city:** 42.1 FPS against 30.0 for the classic version over about 35 minutes of laps (26 of 26 laps each), P99 frame time 28.8 ms against 39.8 ms, and no hitch over 100 ms in either.
- **The first start prepares it once.** It can take half an hour or more. The progress is shown in the Play tab, with **Play now** as soon as the game can start and **Cancel**. Tequila comes with a list of 83,596 pipelines, so they are built before you play instead of during the game.
- **Works with** DLSS, Ray Reconstruction, Frame Generation 2× (and 3×/4× on RTX 40 with `MFGUnlocker.dll`), 4K HDR, ultrawide, screen effect switches and `.asi` mods.
- **Same saves, settings, keys and mods** as the classic version. Options that have no effect there are dimmed and explained.

### New
- **FPS caps above 60 without Frame Generation** (by CubanLegend, after VODKA): 80, 100, 120, 144 and 240 in the launcher and in F10. The game itself used to stop at 60. How far it goes depends on your PC and on the scene: in the city the processor or the graphics card is often the limit before the cap is.
- **Shader progress** (by Katkat95): the first start shows how many pipelines are made each second and about how long is left.
- **Frame Gen Camera** setting: Real (default) or Projection, to try if generated frames look wrong on your PC.

### Smoother
- **Textures arrive faster (#19):** more loading threads on hybrid Intel processors, more texture upgrades per frame when video memory is free (20, 10 or 5), and a limit of 48 MB per frame so that they do not cause hitches.
- **Uploads are sent ahead of the frame on NVIDIA.** `LARP_PRELUDE_UPLOADS=0` goes back to the old way.
- **Behind menus and black screens,** the graphics card is kept awake by a thread that adapts, instead of fixed waits.
- **Frame Generation 3× and 4× on RTX 40** are paced like 2×.
- **DLSS neural rendering** waits longer before it tries again after a slowdown (from VODKA 0.9.2).

### Fixed
- **Mods** (by Ememas07) load once the game is mapped and ready, instead of before it.
- **Ultrawide pause map** (by moistman7): the icons on the map keep their right shape instead of being stretched sideways.
- **Ray Reconstruction** gets the right camera direction.
- **Launcher** (by Katkat95): the top bar no longer overlaps in narrow windows, number fields are wide enough for their numbers, and the French update texts are complete.

### Launcher
- **Redesigned** in its four themes (Vice, Obsidian, Paper and Ink), with a cleaner Play page and Settings.
- **3D chrome intro** of about 3 seconds. Click or press a key to skip it; About plays it again.
- **Nothing runs behind the game:** animations, timers and checks stop while you play.
- **Clearer help:** shows whether `MFGUnlocker.dll` is there for 3×/4× on RTX 40, and explains crashes in `nvgpucomp64.dll`.
- **All 14 translations** have the new texts.

### Known limitations / not tested
- Wheels can still flicker in generated frames (#3).
- The input lag of Frame Generation 4× was not measured on screen.
- Reports on 8 GB cards (#38, #39) and on PCs with two graphics cards (#37) are still open.
- We did not test this build on RTX 50 or low-memory cards. AMD and Intel cards are not supported.
- The native version can use more or less video memory than the classic one, depending on the PC.
- In French, the title "Ready to play" stays in English.

### Credits
Thanks to **VIrage-bench**, **TrustNo1** (Darner), **skuza** / **skuzadev** (VODKA up to 0.9.2), **larp-more-better** (LMB up to 0.8.1), **CoinTosser** (Hustler), **MochaMishu** (LarpSandwich Native), **WaterFB** (PadLights), **Ememas07**, **CubanLegend**, **Katkat95**, and **moistman7**. See [ATTRIBUTION.md](ATTRIBUTION.md).

## v0.6.0 (2026-12-23) — Max Ray Tracing, smoother play, less input lag, DualSense

**Your shaders are rebuilt once:** the shader translator changed. The first start takes longer, later starts are fast again.

**If you use a preset, press it again once:** Series X and PS5 Pro have changed.

Most of what is below was measured or tried on one PC (RTX 4080 SUPER, Intel i5-14600KF, 32 GB). If something is not better for you, send a Support Bundle from the launcher.

### New
- **Max Ray Tracing, sharper reflections (Beer RR by larp-more-better):** DLSS Ray Reconstruction gets the raw reflection rays instead of reflections the game has already blurred. Water, wet roads, glass and car paint keep more detail, and car windows and paint crawl with less noise while the camera turns. It needs DLSS with Ray Reconstruction and takes effect at the next start. In the launcher: Settings → Graphics. In game: F10. Off by default; the PS5 Pro preset turns it on for cards with 12 GB or more. It uses more video memory than Ray Reconstruction alone, so watch the memory line in F9 on a card with 8 GB.
- **PS5 Pro preset:** Max Ray Tracing is on in it for cards with 12 GB or more. And it changes graphics options only now: frame generation, the FPS limit, Reflex, the view, draw distance, crowds and traffic, screen effects, sharpening and the overlay stay as you set them.
- **DualSense haptics (by Ememas07)** over USB and Bluetooth, with the strength and the engine feel of the PS5 version. The **controller's speaker** plays phone calls, the police radio and interface sounds, with or without the cable. With headphones in the controller they stay on your normal sound output. Each has its own volume.
- **Light bar and controller lights (by Ememas07):** the light bar no longer turns off or stays on one colour after switching windows, and DualSense and Xbox / other controllers have separate settings. RGB lights of other controllers such as GameSir work too (PadLights by WaterFB). Your own can be added in `PadLights.ini`.
- **Photo Mode pictures** are saved to `Pictures\Grand Theft Auto VI`, with HDR on too.
- **Discord Rich Presence:** friends see that you are playing and what you are doing. It is on by default: Settings → Game & Paths → Discord Rich Presence turns it off.
- **Portuguese (Portugal)** in the launcher, beside Portuguese (Brazil).

### Smoother
- **Fewer stutters:** upscaler features, ray tracing passes and texture heaps are made ahead of time instead of in the middle of play, and F10 no longer holds the picture while it is painted.
- **Far fewer stutters after the pause menu and after black screens:** the graphics card fell asleep there and took a quarter of a second to wake up. It now stays awake, for up to three minutes. In our test five to six slow frames after every return are gone, about one is left.
- **Less input lag with Frame Generation 2x** where the graphics card is the limit: the game no longer works ahead of it. In our test the delay went from about 65 to 53 ms.
- **Textures and objects are read in the order the game needs them.** The ones it waits for no longer stand behind ones it can do without.
- **Less work for the graphics card:** 50 new and about 100 revised hand-written shaders for lighting, sun shadows, fog, clouds and ray tracing.
- **Less video memory:** heaps that are no longer needed are given back, small textures and buffers share heaps, and old render targets go before a quality change makes the new ones. Trimming on 12 GB cards no longer has gaps.
- **Intel P+E processors:** the launcher's "Intel P+E cores" profile records on eight threads instead of five. In a busy city scene this gave 36 instead of 31 fps on an i5-14600KF.
- **RTX 20 and 30 cards:** DLSS uses model K by default instead of M, which costs these cards 14 to 24% of their FPS in press tests, and more memory. M can still be chosen in the launcher (DLSS Render Preset).
- **PCs short of memory:** the game no longer stops for a moment to give memory back.
- **Faster loading:** the game's code is prepared on several threads and the waits while a save loads are shorter.

### Fixed — picture
- **Draw distance really moves objects.** Until now the setting changed the grass and nothing else, because the game put its own distance back. Above 100% things far away keep their detail for longer and cost more processor time, below 100% a slow processor gets some FPS back.
- **Tree quality above Medium no longer makes trees vanish.** Trees far away keep their leaves for longer instead. It takes effect at the next start.
- **Series S mode, much less noise:** textures no longer show stripes and dots that change with every frame. The console sharpens its textures by hand, far too much for DLSS, FSR and XeSS, so that is left out with them.
- **Shadows:** no more shimmering edge of the sun's shadow (most visible behind moving cars), and no more dark, flickering blocks in the shadows of lamps.
- **People in the PS5 Pro and Series X presets:** skin and clothes were one step less sharp than on the console.
- **Interface smeared in generated frames:** DLSS Frame Generation is now told where the interface is (not yet in HDR at 4K).
- **Black dots:** a broken pixel in the picture given to DLSS is filled from the pixels around it. FSR and XeSS now get the same cleaned picture.
- **Layers of dirt or paint** that showed through where they are painted over.
- **HDR that Windows or the screen refuses:** the game now draws for SDR instead of showing wrong colours, and F10 says why.

### Fixed — freezes and crashes
- **The game standing still for good** when it leaves one of its own locks taken: the lock is given back, and the log says which one it was.
- **"Precompiling shaders" that never ends:** the game goes on when a graphics driver stands still for too long there. It never happened on our PC, so tell us if you still see it.
- **Crash when a script reads something that no longer exists,** reported with older saves: the game goes on instead. Tell us if you still see it.
- **Crashes during missions** when the game looks for something that is not there, and when the processor is overloaded.
- **Streaming when Windows is short of memory:** a failed read is tried again instead of being given up.
- **Weather stuck after a mission or a script.**
- **After a crash of the graphics driver** the next start writes down what the card was doing, for the Support Bundle.

### Fixed — F9 panel and alerts
- **No more false alarms:** "VRAM FULL", "LOW MEMORY" and "CPU BOUND" now show only when they are true and last.
- **F11 dismisses an alert everywhere:** the bar at the top and the red block in F9 both go, for the rest of the session.

### Fixed — controls, saves and launcher
- Quick presses on a controller are kept when a frame is slow, and PlayStation controllers are read while rumble is being sent.
- Mouse wheel notches no longer run together, and turning the wheel back works at once.
- Changing one key in F10 no longer moves others, and a bad line in `bindings.ini` no longer turns the keyboard and mouse off.
- The mouse comes back at full rate after an overlay such as NVIDIA's (Alt+Z) is closed.
- Saving no longer fails while a virus scanner or a sync client looks at the new files, or while DLSS 5 is on.
- A launcher setting this version does not know no longer blocks Save and Play.
- The launcher's window buttons are inside the window in every language (in French and German, among others, the close button was cut off), and the window no longer stands still while settings are being saved.

### Known issues
- Changing the DLSS mode in F10 can hold the game for one to three seconds.
- Memory use still grows in long sessions. On a card with 8 GB the frame rate can stay lower once the memory was full, until the next start.
- Frame Generation 4x still has more input lag than 2x.
- A few new launcher options are in English in some languages.

### Credits
Thanks to **Ememas07** for the DualSense, light, photo and Discord work, to **larp-more-better** for Beer RR and the DualSense audio code, to **WaterFB** for PadLights, and to **skuza** and **skuzadev** (VODKA) for fixes adapted from v0.9.0 and v0.9.1. See [ATTRIBUTION.md](ATTRIBUTION.md).

## v0.5.2 (2026-12-21) — Less grain and flicker, fewer freezes

**No shader rebuild:** the shader translator is the same as in 0.5.1, so your shader cache is kept. Only the two local shadow shaders below are rebuilt, in a fraction of a second.

### Fixed
- **Grainy shadows on and around characters:** the local shadow denoisers summed nine samples without averaging them, so the packed shadow value overflowed. Shadows from street lamps, car lights and other local lights are clean again.
- **Lighting, car and texture flicker with Frame Generation or when VRAM is full:** stale cached descriptors are no longer reused mid-draw, constant buffers are never read past their end, swapped textures are no longer sampled from their old copy, and views still in use are kept when VRAM pressure rises suddenly (notably on 8 GB cards). The lighting split (`LARP_P11_SPLIT`) is now opt-in.
- **Phone selfie preview stayed black:** texture readbacks now keep the bytes they do not copy and honor the destination position and the source mip size.
- **Streaming freezes and RAM growth in long sessions:** the cache of texture shapes is bounded and frees evicted entries outside its lock, and large DirectStorage decompressions are accounted for and retried after freeing optional cache copies when RAM runs short.
- **Missing or broken ground when VRAM runs out:** shared texture memory keeps each tile at its place across holes and repeated pages.
- **Wrong VRAM figures in the F9 overlay:** shared memory spill, retained pipelines, overlay buffers, descriptor and query heaps, and the DLSS, Ray Reconstruction and Frame Warp scratch memory are now counted. Cold texture trimming also keeps running when Windows lowers the VRAM budget.

## v0.5.1 (2026-12-20) — Update fix, fewer gunfight stutters, rebalanced console presets, sharper cars

**No shader rebuild:** the shaders and the shader translator are the same as in 0.5.0, so your shader cache is kept.

### Fixed
- **Stutters in gunfights and busy streets:** the per-frame GPU heap pass now runs on several CPU threads, repeated copies are skipped and streaming work is spread more evenly (by recompdev). In our gunfight test the worst frames went from about 280 ms to 45-55 ms, with less VRAM used.
- **Black photos from the in-game phone:** the photo was read back with the wrong row layout. Photos you take and send now show the picture.
- **PS5 Pro preset turned HDR off:** it now keeps your HDR, HDR calibration, gamma and display mode as they are.
- **"Unsupported shader pack entry" when updating from 0.4.3:** the 0.4.3 updater refused the new `shader-replace/raw/` folder, so the whole update. The raw Ray Reconstruction shadow programs are now built into `tequila.exe`, and the updater skips a shader folder it does not know instead of failing.
- **Series S, Series X and PS5 Pro presets rebalanced:** switching console now adjusts the graphics to match (your previous `settings.ini` is backed up; ↺ restores it).
- **Blurry or blocky car liveries and faces up close:** profiles started on Series S, whose texture pool is 3977 MiB instead of 6236. PCs with a 12 GB or larger card now start on Series X, and older profiles on Series S move to Series X once on such cards. 8-10 GB cards keep Series S.
- **Freezes on PCs short of RAM:** the driver shader cache is trimmed once when RAM runs short again, not every 30 s (each trim made the next pipeline compilations reload it).

## v0.5.0 (2026-12-20) — Smoother, lighter on the CPU, cleaner launcher, launcher in 14 languages

Built on v0.4.3, with VODKA v0.8.0/v0.8.1 and larp-more-better v0.7.0 work adapted in. Not every fix below has been confirmed in game yet: if one is still there for you, send a screenshot and a Support Bundle from the launcher.

**Your shaders and pipelines will be rebuilt once:** the shader translator and the shader cache identity changed.

### Fixed — smoothness and streaming
- **Stutters (frame hitches), worst while the world streams in:** deferred command-list translation ("thin") is now off by default. In a warm-cache A/B it removed every `thin_wait` hitch (29.8 to 11.9 hitches per minute) with the same average FPS. `LARP_DEFER_LISTS=1` turns it back on.
- **Distant building lights loading late in a plane or a fast car:** background streaming reads at normal I/O priority and night pipelines are kept in memory. `LARP_DSTORAGE_LOW_IO_PRIO=1` and `LARP_COLD_PSO_EVICT=1` bring the old behaviour back.
- **Road textures loading late when driving fast:** urgent DirectStorage requests go first and redundant streaming work is skipped during bursts.
- **Textures stuck half-loaded:** a streamed texture whose read failed or finished partly is read again and repaired, and in-flight streaming slots are no longer reused before DirectStorage is done with them.
- **FPS drop when aiming with a scope or binoculars:** CPU fence waits no longer settle every frame in flight.
- **Low physical RAM:** the driver shader cache is trimmed again every 30 s while RAM pressure lasts.

### Fixed — visuals
- **Black squares / blotches in the sky and with DLSS below Native:** the ray-tile sort shaders now wait for the whole group before their wave scan (larp-more-better v0.7.0). `LARP_F1_FAST_SCAN=0` restores the v0.4.3 behaviour.
- **Flickering object textures on RTX 50 cards:** constants read at a computed offset are no longer promoted to root constants, which had no bounds check. `LARP_PROMOTED_CBV_BOUNDS=0` turns the guard off.
- **Moving light on trees and grass at night:** distant street lamps are sampled as cube arrays again, and the GI probe spacing no longer stays stuck at the Ultra value after switching to High. A Global Illumination change in F10 now applies at the next start.
- **Reflections, sampler sharpness and the RT fallback:** filtering and sharpness fixes, and lamp and decal shader rules corrected.
- **Ray tracing shaders** no longer read hit data of a ray that hit nothing (VODKA v0.8.0), and terrain texture indices are clamped.
- **GPU barrier ordering:** some merged barriers could drop a wait the game asked for (possible flicker or corruption); they no longer do.
- **Weather stuck on one cycle:** the weather fix (larp-more-better v0.7.0) is now on by default. `LARP_WEATHER_FIX=0` or the launcher toggle turns it off.

### Fixed — stability and frame generation
- **Crash or 30 s hang while working out at the gym:** the dynamic descriptor heap no longer fragments, and DLSS Frame Generation never presents without its depth and motion inputs.
- **XeSS Frame Generation:** starts on NVIDIA and AMD, falls back to FSR FG when Intel's proxy fails, presents without tearing (`LARP_XESS_ALLOW_TEARING=1` restores tearing), and now gets correct XeLL frame markers and frame times, so it paces like DLSS FG.
- **Opening the phone paused DLSS 5** for 300 frames on 16 GB cards.
- **Overlay and mod windows** (Discord, Steam, etc.) are no longer taken for the game window (VODKA v0.8.0).
- **Ultrawide:** the patch is applied before any hook runs, so it no longer races with image loading.
- **GPU crashes** now write one DRED report to the log, so Support Bundles explain them.
- **Map:** keyboard navigation works again.

### Improved — CPU and performance
- **Intel CPUs (and any CPU without SSE4a):** an instruction the game runs every frame (`insertq`) raised thousands of exceptions a second; it is now patched to native code where it first runs (VODKA v0.8.0 / larp-more-better v0.7.0). `LARP_PATCH_INSERTQ=0` turns it off.
- **Thread placement:** spin loops calibrated for Intel 12th gen and later, Intel and Ryzen placement tuned, and on Ryzen with two CCDs (e.g. 9950X3D) frame threads stay on the V-Cache CCD.
- **Reflex** pacing adapts to CPU load (`LARP_REFLEX_CPU_SLEEP=always/never` overrides it).
- **Fewer CPU stalls:** the global table lock is now per block (VODKA v0.8.0), native command lists close on the recording worker, and idle join and audio work is skipped.
- **Audio:** tiled reverb, parallel audio, faster SILK and XMA decoding, faster BC7 (VODKA v0.8.0 / larp-more-better v0.7.0).
- **GPU:** about thirty replacement shaders tuned one by one, translator optimisations, cheaper DLSS input cleaning (one pass instead of two).

### Improved — VRAM
- **8 GB and 12 GB cards and long sessions:** VODKA v0.8.0/v0.8.1 memory changes, smaller ray tracing slabs on cards under 10 GB, idle Ray Reconstruction guides and frame generation copies released, idle texture memory and unused pipelines released (`LARP_VRAM_TRIM=0` turns it off).
- **Launcher:** Auto ultrawide estimates VRAM at the native resolution, and F9 shows fractional VRAM.

### New look
- **Cleaner launcher and overlay:** new panels in the launcher and in game, with a new frame-time graph in F9.
- **F9 and F10 redesigned:** a quieter, minimal F9, pipeline bar and alerts; F10 in the same style, now usable with the mouse, plus an F9 opacity setting.
- **Cleaner type and no outlines:** Unbounded display type for headings, tabs and big numbers; outlines and rims removed everywhere.
- **New launcher background art.**

### Launcher
- **Share settings:** Export saves your graphics settings and launch options to one file, Import loads a friend's. Resolution, HDR calibration, folders and owned content stay on each PC, and your current settings are backed up first (Restore Previous brings the graphics back).
- **PS5 Pro preset** now sits beside Series S / Series X on the Play page, lights up while it is applied, and has a one-click restore.
- **Languages:** a Language option in Appearance with 14 languages plus Auto (system language). In-game F9/F10 stays in English for now.
- **Updates:** the version check survives GitHub rate limits, and downloads are verified.
- **Portable mode** (`tequila-portable.txt` beside the launcher, VODKA portable markers recognised too), safer DLL loading, hardened PS5 Pro preset.
- **Shader cache:** profiles imported from VODKA no longer write Tequila's shaders into VODKA's own cache folder, and the cache identity follows the effective settings (VODKA v0.8.1).

### Controllers
- **DualSense:** speaker peak limiter and live controller lighting.

### Opt-in, off by default
- Raw sun and lamp shadows for Ray Reconstruction (`LARP_RAW_SHADOWS=1`) and the RR guide decode fix (`LARP_RR_GUIDE_DECODE=1`), adapted from NEAT v0.2.0; submit-ahead worker (`LARP_SUBMIT_AHEAD=1`), RenoDX HDR hook (`LARP_RENODX=1`), offline achievements.

### Known issues
- Some tiled cloud / sky rectangles can still appear: the same issue is open upstream in VODKA.
- ASI mods turn off the job-system CPU hooks (as in 0.4.3), so a little more CPU use with mods.

### Credits
Thanks to **Devcloud**, **saintsrfb**, **Dark**, **Wr250r**, **exotxmarzog** & **Aces** for testing the 0.5.0 builds, to **skuza** (VODKA) for fixes adapted from VODKA v0.8.0/v0.8.1, to **larp-more-better** for its v0.7.0 fixes, to **NEAT** (clemthohere) for the Ray Reconstruction raw shadows, to **sov87** for the weather fix, and to every contributor in [ATTRIBUTION.md](ATTRIBUTION.md).

## v0.4.3 (2026-12-19) — T-pose fix, DLSS 5 back, black squares fix

0.4.2 said the NPC A-pose was fixed and it was not fully. This fix was tested in game by players before release.

**Updating from 0.4.2, 0.4.1 or 0.4.0: your shaders and pipelines do NOT need to be rebuilt.**

### Fixed
- **T-pose / A-pose characters:** heap prerecording (`LARP_HEAP_AHEAD`) is now off by default. It recorded descriptor refreshes ahead of the frame, so a skeleton the game wrote afterwards was shown one frame late, in its bind pose. This also fixes the split-second A-pose when putting on a hat or glasses. `LARP_HEAP_AHEAD=1` turns it back on.
- **DLSS 5 (neural rendering) paused itself:** with DLSS Frame Generation and the MFG Unlocker both active, the openNR route paused DLSS 5 on RTX 40 cards, so it never ran. It now keeps running. Set `LARP_NR_DIRECT_LEGACY=0` to get the old pause back if your card misbehaves with that combination.
- **DLSS 5 turned off every other launch:** closing the game normally ended the process without clearing the DLSS 5 session marker, so the next launch thought the game had crashed and disabled DLSS 5 for that run ("Previous NR session was interrupted"). A normal close now clears it.
- **Black squares with DLSS below Native, and in the sky:** DLSS now reads cleaned copies of the colour and motion-vector inputs. Invalid values (NaN / infinity) there were kept in DLSS's history and grew into black blotches. Not confirmed in game yet: if you still see them, send a screenshot and a Support Bundle. `LARP_DLSS_SANITIZE=0` turns the cleaning off.
- **ASI mods stopped working since 0.4.0:** the job-system CPU hooks added in 0.4.0 (from larp-more-better) clash with most ASI mods. When mods are loaded from `mods\`, they are now turned off, so the mods work again; players without mods keep them. Expect a little more CPU use with mods. `LARP_MODS_KEEP_JOB_HOOKS=1` keeps them on.

### Improved
- **Support Bundle:** it now describes the last game session instead of the last 300 lines of the log, which often covered only a menu. It lists the session's key lines (version, GPU, settings and setting changes, how the game ended), every warning and error once with its count, then the last 300 lines without the periodic counters. It is still anonymized.
- **Launcher picks the right engine:** extracting a new release into a new folder and starting its launcher kept running the `tequila.exe` of the old folder. When the engine beside the launcher is from the same release and the saved one is not, the launcher now switches to it.
- **CPU Profile Auto on large Intel P+E CPUs (24+ threads, e.g. Core Ultra 9 275HX, i9-13900K):** Auto now picks 8 Subrender Workers with Async Compute Off, as for AMD X3D. A tester gained 3-4 base FPS with it. Smaller Intel hybrids keep 5 workers with Async Compute On. Custom settings are not touched.

### Credits
- Thanks to **Yol**, **Mj** and **Toxik** for testing the T-pose fix in game before release, and to **Devcloud** for tracking down the ASI mod clash.

## v0.4.2 (2026-12-19) — NPC flicker fix, calmer CPU after an update

**Updating from 0.4.1 or 0.4.0: your shaders and pipelines do NOT need to be rebuilt.** The first start after updating takes a little longer on the loading screen while Tequila re-indexes the pipelines already on disk. That happens once.

### Fixed
- **NPC flicker and see-through A-pose characters:** 0.4.1 stopped building most quad-mask pipeline variants at startup (about 560 instead of about 13,700). Those variants draw the game's dithered fades, such as people spawning in. Without them, a fading-in NPC, still in its bind pose and meant to be almost invisible, was drawn fully opaque for a frame, and DLSS / frame generation smeared it into a ghost. Startup builds them again as in 0.4.0. A fade that is nearly invisible is also no longer drawn whole while its variant is still being made: it draws no pixel, and its animated vertices are still computed.
- **CPU at 100% during the first session after an update:** 0.4.1 lifted the in-play pipeline compile cap whenever the backlog was large, which also happened in the open world. The cap is now lifted only on menus and loading screens, and two workers compile in the open world as in 0.4.0.

## v0.4.1 (2026-12-19) — ragdoll A-pose fix, lighter pipeline loading, two experimental launcher tools

**Updating from 0.4.0: your shaders and pipelines do NOT need to be rebuilt.** Existing caches stay valid and nothing is recompiled. The first start after updating takes a little longer on the loading screen (a few minutes) while Tequila re-indexes the pipelines already on disk. That is expected and happens once; later starts are as fast as before.

### Fixed
- **One-frame A-pose on ragdolls and skinned characters:** the sharded global-table lock (on by default in 0.4.0) could let a table rewrite land while a draw was reading it, so a draw bound an empty entry for one frame and the body snapped to its bind pose. Rewrites are fully serialized again; sharding is opt-in with `LARP_LOCK_SHARD=1`.
- **Heavy CPU/RAM use while pipelines load:** the in-play compile cap is lifted while the backlog is large (2048 or more), startup quad variants are only built when prewarm asks for them or they were drawn before, and the driver cache is trimmed as soon as physical RAM pressure starts.
- **Quad prewarm** now defaults on only from 40 GiB of RAM (existing configs are reviewed once).
- **DualSense speaker** is off unless `LARP_DS_SPEAKER=1`.

### Launcher & overlay
- **DLSS:** the default Super Resolution preset is labelled `Default (M)`.
- **F9 / F10 overlays restyled:** cleaner cards, one accent colour for metrics, a smaller compact F9 view (FPS, GPU, VRAM, 1 % low; a warning line only under memory pressure) with the other stats and the VRAM pool breakdown in the Full view.
- **CPU Profile (experimental):** Auto / AMD X3D / Intel P+E cores / Safe / Custom. A profile sets Subrender Workers and Async Compute at launch (X3D: 8 workers, async off; Intel P+E and Safe: 5 workers, async on). Auto detects hybrid cores and X3D parts and says what it found. Custom, the default, keeps your manual values. Values are still being tuned with tester feedback.
- **Copy Support Bundle (experimental):** a button in the Console tab copies an anonymized report (version and build id, CPU, GPU, VRAM, RAM, OS, launcher settings, `LARP_*` values, last 300 lines of the launcher log) and saves it to `logs\support-bundle.txt`. Your user folder and user name become `<USER>`, personal paths are cut down to file names, and tokens, passwords and webhook URLs are removed.
- `tequila-portable.txt` next to the launcher marks a portable install.

### Credits
- The CPU Profile and Support Bundle ideas come from a friend of the project. Thank you!

## v0.4.0 (2026-12-18) — visuals, smoothness, multi-GPU/8–12 GB VRAM & redesigned launcher

### Launcher & in-game overlay
- **Redesigned desktop launcher (`1280×720` centered 16:9):** unified dark interface with custom artwork backdrop, sliding segmented controls, uppercase display headings, Fluxer + Buy Me a Coffee links, and a skippable 2-second signature intro on startup.
- **New Tequila F9 performance HUD & pipeline progress card:** off-present glassmorphism F9 telemetry overlay and matching top pipeline compilation card.
- **F10 settings menu polish:** fixed 4K FPS drop and 2 Hz synchronous redraws while the menu is open, and paused DLSS Frame Generation while the F10 menu is visible to prevent UI smearing under FG 2×/3×.

### Visual & shadow fixes
- **Removed breakable-glass vanishing artifacts:** retired an unverified breakable-glass replacement shader that caused car windows and taillights to disappear at certain angles.
- **Transparency & reflections under DLSS SR/RR:** combined the title transparency mask into DLSS SR/RR to eliminate perforated glass flicker, and wired live pre-DLSS `mip_bias` sampler rewriting for sharper textures.
- **Artifacts, sky & TAA fixes:** resolved translucent rectangle artifacts on horizon/edges, ported native ray-tile sorting fixes to eliminate black sky squares even without shader replacements, fixed TAA2 full-tile flicker voting, and wired pre-UI hudless output for FSR Frame Generation.
- **Shadow & visual safety defaults:** added built-in clamps against broken `[untested]` toggles (screen-space shadow clipping, VRS 2×2 coarse shading artifacts, flickering tree tessellation, unclamped volumetric raymarch under DLSS, and RT shadow/foliage bounds) and cleaned up the **PS5 Pro preset** (including automatic medium texture streaming under 14 GiB VRAM).

### Performance, smoothness & multi-CPU threading
- **Restored Tequila 0.2 smoothness defaults:** hybrid P/E-core thread scheduling (`HybridAuto`), spin-then-yield lock contention handling, tuned thin command-list workers, and `LARP_SUBMIT_AHEAD` opt-in.
- **Smarter CPU scaling:** automatically expands recording workers to 8 on 16+ logical thread CPUs (with synchronized async-compute safety) while keeping 5 workers on 6-core CPUs, unified DirectStorage/mip pool sizing, and LP-E core exclusion.
- **Lower CPU overhead:** lock-free 64 KiB radix page table for shadow buffer lookups, fast-path skip in `card_before` when no card work is pending, one-shot post-warmup NVIDIA DXCache trim, and measured NVIDIA Wave32 native-f16 shader pairs.
- **Frame pacing & VSync:** fixed double frame-capping under Reflex, unified FSR FG / XeFG frame-cap handling, wired unfocused window FPS limiting, and added whole-refresh VSync support.

### VRAM (8–12 GB) & multi-GPU support
- **8–12 GB VRAM stability:** restored `100%` default draw distance (still configurable), stopped crediting texheap holes as free VRAM below 15 GiB, added bounded single-retry OOM commit give-back, refusal parking, tighter 8–10 GB streaming and bind-pool caps, copy-slab parity, and `< 9.5 GiB` Ray Reconstruction deferral under FG/recovery.
- **AMD & Intel Arc gating:** properly gated NVIDIA-only and Wave32 shader replacements, tune tables, and parallel BLAS/background-work paths by GPU vendor, added native AMD `LARP_ALIAS_TILED=1` opt-in, and added a `LARP_SHADER_REPLACE=0` kill switch.

### Stability & crash protection
- **Stability guards:** added freed child-entity null-vtable crash guard, record-set capacity truncation guard, always-on RT Ultra safety guards, and WDDM paging-stall watchdog lease.
- **Barrier & submission safety:** flushed pending enhanced barriers before indirect clamp and DLSS mask dispatches, kept experimental barrier/heap fast paths opt-in, and reset unsubmitted FSR-FG overlay upload flags cleanly.

### Credits
- Built on upstream **VODKA** (`skuza-oss/vodka`, GPL-3.0-or-later) with selected fixes and guards adapted from **larp-more-better (LMB)** and community contributors. See [ATTRIBUTION.md](ATTRIBUTION.md) for details.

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
