# Launcher options and the native version

Every option and variable the launcher gives `tequila.exe`, and whether the native version
(`native/`) uses it. Read from the source of `native/crates` at b87ac603; nothing here was tried in
the game. "Who" names the part of the work that would add it.

`settings.ini` and `bindings.ini` are one file for both engines. Keys native does not know are left
in the file as they are.

How they arrive: the launcher starts `tequila.exe run <game> --execute ...` with these variables,
and `tequila.exe` hands its environment on to the native program. What the classic engine gets as
arguments, the launcher also sets as variables for Native (`environment` in
`launcher/src-tauri/src/native.rs`).

## Launch options

| Option | Classic | Native | Who / note |
| --- | --- | --- | --- |
| Game engine | `LARP_ENGINE` | read by `tequila.exe`, not by the game | without it `engine` in the native menu's `menu_style.ini` counts; the launcher always sets it |
| Console Profile | `--console` | yes, `LARP_CONSOLE` | |
| Resolution | `LARP_RESOLUTION` | yes | |
| Skip Intro Movies | `-skipToIIS` | yes, `LARP_SKIP_INTRO=on` | left unset where native's own menu says `all` |
| Stream Budget | `--stream-budget` | yes, `LARP_STREAM_BUDGET_MB` | |
| Card VRAM Budget | `--card-budget` | 4096, 6144, 8192, 10240, 12288 only (`LARP_CARD_BUDGET_MB`) | menu: take any number. Row says so |
| Kept mips | `LARP_KEPT_MIPS_MB` | no | not needed: native keeps textures in its own way. Row says so |
| Texture streaming policy | `LARP_TEXTURE_POLICY` | no | not needed. Row says so |
| LOD fade variants | `LARP_QUAD_PREWARM` | no | not needed: pipelines are made before play. Row says so |
| Rain streak barrier fix | `LARP_RAIN_BARRIERS` | no | not needed: a switch of the classic renderer. Row says so |
| Shader Preparation | `prepare-shaders` | no | not needed: native prepares itself. Row says so |
| Ultimate Edition, Vice City pack | `LARP_OWNED` | yes | |
| DLSS Render Preset | `LARP_DLSS_PRESET` | yes, letters and numbers | |
| DLSS INT8 | `LARP_DLSS_INT8`, `_DIR` | no | upscale. Row says so |
| Texture Mip Bias | `LARP_MIP_BIAS` | yes, `stable` too | |
| CPU Profile | the two below | workers only | Row says so. The launcher sets no processor affinity for either |
| Subrender Workers | `LARP_SUBRENDER_WORKERS` | yes, 5 up to what the game allows, and `auto` | |
| Async Compute Queue | `LARP_ASYNC_COMPUTE` | no | engine. Row says so |
| Lazy Pipeline Compilation | `LARP_LAZY_PIPELINES` | no | not needed: a developer's switch. Row says so |
| Performance Overlay | `LARP_PERF_OVERLAY` | yes | |
| Ultrawide | `LARP_ULTRAWIDE=1`, unset for off | yes | both read `ultrawide\uw-options.ini` beside `tequila.exe`. A Resolution the game does not list (3440x1440, 16:10) is fitted without the option too; `LARP_ULTRAWIDE=0`, which the launcher does not send, turns that off for Native |
| Allow Tearing | `LARP_NO_TEARING` | yes | |
| VSync | `LARP_VSYNC` | yes | |
| Dynamic Weather Fix | `LARP_WEATHER_FIX` | yes | |
| DualSense triggers, strength, light bar, haptics, haptics gain, speaker, speaker gain, police radio, PS5 feel, diagnostic log | `LARP_DS_TRIGGERS`, `LARP_DS_TRIGGER_STRENGTH`, `LARP_DS_LIGHTBAR`, `LARP_DS_HAPTICS`, `LARP_HAPTICS_GAIN_DB`, `LARP_DS_SPEAKER`, `LARP_DS_SPEAKER_GAIN_DB`, `LARP_DS_POLICE_RADIO`, `LARP_DS_PS5_FEEL`, `LARP_HAPTICS_LOG` | yes | |
| Other controllers' LED | `LARP_XBOX_LED` | yes | |
| DirectStorage cache | `LARP_DSTORAGE_CACHE_GB` | yes; without it 20 GB, classic 256 | |
| MFG-Unlocker, its file | `LARP_MFG_UNLOCKER` | no: a menu row, nothing uses it | upscale. Rows say so |
| Shader replacements | `LARP_SHADER_REPLACE` | no | not needed: they replace translated shaders. Row says so |

## Variables without an option

| Variable | Native | Who / note |
| --- | --- | --- |
| `LARP_GAME_DIR`, `LARP_DATA_DIR`, `LARP_CACHE_DIR`, `LARP_LOG`, `LARP_MNK_BINDINGS` | yes | |
| `LARP_LOG_FILE` | yes | set for Native only, to `logs\tequila.log`. start: the native log goes beside it as `tequila-native.log`, that of the pipelines as `tequila-native-pipelines.log` |
| `LARP_DLSS_PATH`, `LARP_FSR_PATH`, `LARP_XESS_PATH` | yes | the launcher always names the folders beside `tequila.exe`, or those in the game's `bin` folder. A start without the launcher gets them from `apps/larp/src/native.rs` |
| `LARP_STREAMLINE_DIR` | yes, for `nvngx_dlssg.dll` | set by the launcher where Streamline is installed. start: name `streamline` beside `tequila.exe` for a start without the launcher; native itself looks only in `native\streamline` |
| neural rendering's library, `dlss-nr-compat` beside `tequila.exe` | yes | no variable: both look there |
| `LARP_XESS_FG` | no | not needed: it hands the choice made in `settings.ini` to the classic engine; Native reads `frame_generator` itself |
| `LARP_RT` | no | not needed: native always uses the card's ray tracing |
| `LARP_OVERLAY_THEME` | the waiting window of a first start only | the menu has a style of its own (`menu_style.ini`) |
| `LARP_D3D12_DRED` | yes | after a lost device: `hw` for Classic, `faults` for Native |

## settings.ini

| Key | Native | Who / note |
| --- | --- | --- |
| `beer_rr`, `perf_alerts`, `rain_fix` | yes | |
| `rr_mode` | no | upscale. Row says so |
| `hdr_black_level`, `hdr_brightness`, `hdr_paper_white`, `hdr_peak_brightness`, `panel_opacity` | yes | |
| `frame_generator` | `dlss`, `xess`; `fsr` generates nothing yet | present. Row says so |
| all others the launcher shows | yes, or known under a new name (`draw_scale`) | |

## bindings.ini

The launcher always sets `LARP_MNK_BINDINGS` for Play, so both engines read the same file. `Walk`,
`WalkScale` and the other lines only the games' own menus write are kept when the launcher saves.
A native start without the launcher looks in `native\` first. start: name the classic one's file.

## Presets

Series S, Series X and PS5 Pro write `settings.ini`, the same for both engines. Of the keys they
write, native lacks none. On Intel cards PS5 Pro chooses XeSS, on AMD cards FSR with FSR frame
generation: natively the upscalers are the same, FSR without generated frames.

## Keeping this true

`options_noted_as_classic_only_are_not_read_by_native` (`cargo test` in `launcher/src-tauri`) fails
when native learns one of the launch options noted in `nativeNotes` (`launcher/src/controls.ts`).
`settings_noted_as_classic_only_are_missing_in_natives_table` does the same for the `settings.ini`
keys. Remove the row there and change this table. Neither covers `LARP_MFG_UNLOCKER`, whose name
native's menu has already.
