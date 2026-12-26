use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::{bindings, config::Config, pcsetup::{GameFolder, game_folder}};

const DEFAULT_TITLE: &str = "7952987A";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VodkaImportOptions {
    pub saves: bool,
    pub settings: bool,
    pub bindings: bool,
    pub launcher_options: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VodkaProfilePreview {
    pub found: bool,
    pub auto_detected: bool,
    pub source_dir: PathBuf,
    pub data_dir: PathBuf,
    pub same_as_current: bool,
    pub save_slots: usize,
    pub save_files: usize,
    pub save_bytes: u64,
    pub has_settings_ini: bool,
    pub has_bindings_ini: bool,
    pub bindings_path: Option<PathBuf>,
    pub has_launcher_config: bool,
    pub detected_game_dir: Option<String>,
    pub detected_cache_dir: Option<String>,
    pub detected_options_summary: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VodkaImportReport {
    pub files_copied: u64,
    pub backup_path: PathBuf,
    pub imported_sections: Vec<String>,
    pub config: Config,
}

/// Default `%APPDATA%\app.skuza.vodka` profile folder (or `F:\UserData\vodka-launcher` if present).
pub fn default_vodka_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(appdata) = env::var_os("APPDATA").map(PathBuf::from) {
        candidates.push(appdata.join("app.skuza.vodka"));
    }
    candidates.push(PathBuf::from("F:/UserData/vodka-launcher"));
    if let Some(found) = candidates.iter().find(|p| p.is_dir()) {
        return Some(found.clone());
    }
    candidates.into_iter().next()
}

fn canonical_or_owned(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// Resolves the VODKA profile root and its `data` folder from either a profile root
/// (containing `launcher-config.json` / `data\`) or a direct `data\` folder.
fn resolve_vodka_layout(input: &Path) -> (PathBuf, PathBuf, Option<Config>) {
    let cfg_path = input.join("launcher-config.json");
    let loaded_cfg = fs::read(&cfg_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Config>(&bytes).ok());

    let data_dir = if let Some(ref cfg) = loaded_cfg {
        if !cfg.paths.data_dir.as_os_str().is_empty() && cfg.paths.data_dir.is_dir() {
            cfg.paths.data_dir.clone()
        } else {
            input.join("data")
        }
    } else if input.join("data").is_dir() {
        input.join("data")
    } else if input.join(DEFAULT_TITLE).is_dir() {
        input.to_owned()
    } else {
        input.join("data")
    };

    (input.to_owned(), data_dir, loaded_cfg)
}

fn title_dirs(data_dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(entries) = fs::read_dir(data_dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with("backup-") && !name.starts_with("saves-backup-") {
                    names.push(name);
                }
            }
        }
    }
    if names.is_empty() && data_dir.join(DEFAULT_TITLE).is_dir() {
        names.push(DEFAULT_TITLE.to_owned());
    }
    names.sort();
    names
}

fn count_tree_stats(dir: &Path) -> (usize, usize, u64) {
    let mut slots = 0usize;
    let mut files = 0usize;
    let mut bytes = 0u64;
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, 0, 0);
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("SARC") {
            slots += 1;
        }
        let path = entry.path();
        if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            let (s, f, b) = count_tree_stats(&path);
            slots += s;
            files += f;
            bytes += b;
        } else if let Ok(meta) = entry.metadata() {
            files += 1;
            bytes += meta.len();
        }
    }
    (slots, files, bytes)
}

fn locate_bindings_ini(
    source_dir: &Path,
    data_dir: &Path,
    vodka_cfg: Option<&Config>,
) -> Option<PathBuf> {
    if let Some(cfg) = vodka_cfg {
        if !cfg.paths.bindings.as_os_str().is_empty() && cfg.paths.bindings.is_file() {
            return Some(cfg.paths.bindings.clone());
        }
        if !cfg.paths.game_dir.as_os_str().is_empty() {
            let in_game = cfg.paths.game_dir.join("bindings.ini");
            if in_game.is_file() {
                return Some(in_game);
            }
        }
    }
    for candidate in [source_dir.join("bindings.ini"), data_dir.join("bindings.ini")] {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn summarize_launch_options(cfg: &Config) -> String {
    let l = &cfg.launch;
    let mut parts = Vec::new();
    parts.push(if l.console == "series-x" {
        "Series X".to_owned()
    } else {
        "Series S".to_owned()
    });
    if l.resolution != "default" && !l.resolution.is_empty() {
        parts.push(l.resolution.clone());
    }
    if l.ultrawide {
        parts.push("Ultrawide".to_owned());
    }
    if let Some(mb) = l.mip_bias {
        parts.push(format!("Mip Bias {mb:.1}"));
    }
    if let Some(km) = l.kept_mips_mb {
        parts.push(format!("Mip Cache {km} MB"));
    }
    parts.push(format!("{} workers", l.subrender_workers));
    parts.join(" · ")
}

/// Inspects a VODKA profile folder (read-only) and returns a preview of everything available to import.
pub fn inspect_vodka_profile(
    tequila_base: &Path,
    tequila_data_dir: &Path,
    custom_dir: Option<&Path>,
) -> VodkaProfilePreview {
    let auto_detected = custom_dir.is_none();
    let candidate = custom_dir
        .map(Path::to_owned)
        .or_else(default_vodka_dir)
        .unwrap_or_default();

    if candidate.as_os_str().is_empty() || !candidate.is_dir() {
        return VodkaProfilePreview {
            found: false,
            auto_detected,
            source_dir: candidate,
            data_dir: PathBuf::new(),
            same_as_current: false,
            save_slots: 0,
            save_files: 0,
            save_bytes: 0,
            has_settings_ini: false,
            has_bindings_ini: false,
            bindings_path: None,
            has_launcher_config: false,
            detected_game_dir: None,
            detected_cache_dir: None,
            detected_options_summary: String::new(),
        };
    }

    let (source_dir, data_dir, vodka_cfg) = resolve_vodka_layout(&candidate);
    let teq_base_c = canonical_or_owned(tequila_base);
    let teq_data_c = canonical_or_owned(tequila_data_dir);
    let src_c = canonical_or_owned(&source_dir);
    let data_c = canonical_or_owned(&data_dir);
    let same_as_current = src_c == teq_base_c || data_c == teq_data_c;

    let mut save_slots = 0usize;
    let mut save_files = 0usize;
    let mut save_bytes = 0u64;
    let mut has_settings_ini = false;

    for title in title_dirs(&data_dir) {
        let tdir = data_dir.join(&title);
        for sub in ["saves", "storage"] {
            let sub_path = tdir.join(sub);
            if sub_path.is_dir() {
                let (s, f, b) = count_tree_stats(&sub_path);
                save_slots += s;
                save_files += f;
                save_bytes += b;
            }
        }
        if tdir.join("settings.ini").is_file() {
            has_settings_ini = true;
        }
    }

    let bindings_path = locate_bindings_ini(&source_dir, &data_dir, vodka_cfg.as_ref());
    let has_bindings_ini = bindings_path.is_some();
    let has_launcher_config = vodka_cfg.is_some();
    let detected_game_dir = vodka_cfg
        .as_ref()
        .filter(|c| !c.paths.game_dir.as_os_str().is_empty())
        .map(|c| c.paths.game_dir.to_string_lossy().into_owned());
    let detected_cache_dir = vodka_cfg
        .as_ref()
        .filter(|c| !c.paths.cache_dir.as_os_str().is_empty())
        .map(|c| c.paths.cache_dir.to_string_lossy().into_owned());
    let detected_options_summary = vodka_cfg
        .as_ref()
        .map(summarize_launch_options)
        .unwrap_or_default();

    let found = !same_as_current
        && (save_files > 0 || has_settings_ini || has_bindings_ini || has_launcher_config);

    VodkaProfilePreview {
        found,
        auto_detected,
        source_dir,
        data_dir,
        same_as_current,
        save_slots,
        save_files,
        save_bytes,
        has_settings_ini,
        has_bindings_ini,
        bindings_path,
        has_launcher_config,
        detected_game_dir,
        detected_cache_dir,
        detected_options_summary,
    }
}

fn copy_tree_clean(from: &Path, to: &Path) -> Result<u64> {
    fs::create_dir_all(to)
        .with_context(|| format!("Creating directory {}", to.display()))?;
    let mut copied = 0u64;
    for entry in fs::read_dir(from)
        .with_context(|| format!("Reading directory {}", from.display()))?
    {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with("backup-") || name_str.starts_with("saves-backup-") {
            continue;
        }
        let target = to.join(&name);
        if entry.file_type()?.is_dir() {
            copied += copy_tree_clean(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target).with_context(|| {
                format!("Copying {} to {}", entry.path().display(), target.display())
            })?;
            copied += 1;
        }
    }
    Ok(copied)
}

fn timestamp_slug() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // Convert Unix seconds into readable UTC YYYYMMDD-HHMMSS without external crates.
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    // Civil date from days since 1970-01-01 (Howard Hinnant algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}-{hh:02}{mm:02}{ss:02}")
}

fn backup_tequila_profile(tequila_base: &Path, current_config: &Config) -> Result<PathBuf> {
    let stamp = timestamp_slug();
    let mut backup_dir = tequila_base.join(format!("backup-before-vodka-import-{stamp}"));
    let mut n = 1u32;
    while backup_dir.exists() {
        backup_dir = tequila_base.join(format!("backup-before-vodka-import-{stamp}-{n}"));
        n += 1;
    }
    fs::create_dir_all(&backup_dir)
        .with_context(|| format!("Creating backup folder {}", backup_dir.display()))?;

    let cfg_file = tequila_base.join("launcher-config.json");
    if cfg_file.is_file() {
        fs::copy(&cfg_file, backup_dir.join("launcher-config.json"))?;
    }

    let existing_bindings = bindings::resolve_path(
        &current_config.paths.bindings,
        &current_config.paths.game_dir,
        tequila_base,
    );
    if existing_bindings.is_file() {
        fs::copy(&existing_bindings, backup_dir.join("bindings.ini"))?;
    }

    let teq_data = if current_config.paths.data_dir.as_os_str().is_empty() {
        tequila_base.join("data")
    } else {
        current_config.paths.data_dir.clone()
    };
    if teq_data.is_dir() {
        for title in title_dirs(&teq_data) {
            let src_title = teq_data.join(&title);
            let dst_title = backup_dir.join("data").join(&title);
            let settings_file = src_title.join("settings.ini");
            if settings_file.is_file() {
                fs::create_dir_all(&dst_title)?;
                fs::copy(&settings_file, dst_title.join("settings.ini"))?;
            }
            for sub in ["saves", "storage"] {
                let sub_dir = src_title.join(sub);
                if sub_dir.is_dir() {
                    let _ = copy_tree_clean(&sub_dir, &dst_title.join(sub))?;
                }
            }
        }
    }

    Ok(backup_dir)
}

/// Selectively imports data from a VODKA profile into TEQUILA.
///
/// Guarantees:
/// - **Copy-only**: never writes to, renames, or deletes any file in `source_dir`.
/// - **Automatic backup**: backs up existing TEQUILA profile files into
///   `<tequila_base>/backup-before-vodka-import-<timestamp>` before writing anything.
/// - **Identity preserved**: never overwrites TEQUILA's `larpExe` (`tequila.exe`),
///   isolated `dataDir`, `shaderReplace`, or launcher `theme`.
pub fn import_from_vodka(
    tequila_base: &Path,
    mut current_config: Config,
    source_dir: &Path,
    options: &VodkaImportOptions,
) -> Result<VodkaImportReport> {
    ensure!(
        options.saves || options.settings || options.bindings || options.launcher_options,
        "Select at least one item to import from VODKA"
    );
    ensure!(
        source_dir.is_dir(),
        "VODKA folder does not exist: {}",
        source_dir.display()
    );

    let teq_data_dir = if current_config.paths.data_dir.as_os_str().is_empty() {
        tequila_base.join("data")
    } else {
        current_config.paths.data_dir.clone()
    };

    let (resolved_root, vodka_data_dir, vodka_cfg) = resolve_vodka_layout(source_dir);
    let teq_base_c = canonical_or_owned(tequila_base);
    let teq_data_c = canonical_or_owned(&teq_data_dir);
    let src_root_c = canonical_or_owned(&resolved_root);
    let src_data_c = canonical_or_owned(&vodka_data_dir);

    ensure!(
        src_root_c != teq_base_c && src_data_c != teq_data_c,
        "The selected folder is already TEQUILA's own profile folder"
    );

    let backup_path = backup_tequila_profile(tequila_base, &current_config)?;

    let mut files_copied = 0u64;
    let mut imported_sections = Vec::new();
    let titles = title_dirs(&vodka_data_dir);

    // 1. Game saves (`saves/` + `storage/` under each TitleID)
    if options.saves {
        let mut save_copied = 0u64;
        for title in &titles {
            let src_title = vodka_data_dir.join(title);
            let dst_title = teq_data_dir.join(title);
            for sub in ["saves", "storage"] {
                let src_sub = src_title.join(sub);
                if src_sub.is_dir() {
                    save_copied += copy_tree_clean(&src_sub, &dst_title.join(sub))?;
                }
            }
        }
        if save_copied > 0 {
            files_copied += save_copied;
            imported_sections.push(format!("Game saves ({save_copied} files)"));
        }
    }

    // 2. Graphics & game settings (`settings.ini`)
    if options.settings {
        let mut settings_copied = 0u64;
        for title in &titles {
            let src_ini = vodka_data_dir.join(title).join("settings.ini");
            if src_ini.is_file() {
                let dst_title = teq_data_dir.join(title);
                fs::create_dir_all(&dst_title)?;
                fs::copy(&src_ini, dst_title.join("settings.ini")).with_context(|| {
                    format!("Copying {}", src_ini.display())
                })?;
                settings_copied += 1;
            }
        }
        if settings_copied > 0 {
            files_copied += settings_copied;
            imported_sections.push("Graphics settings (settings.ini)".to_owned());
        }
    }

    // 3. Controls / keybinds (`bindings.ini`) — copied into TEQUILA's own profile folder
    // so TEQUILA never mutates VODKA's original bindings file.
    if options.bindings
        && let Some(src_bindings) = locate_bindings_ini(&resolved_root, &vodka_data_dir, vodka_cfg.as_ref())
    {
        fs::create_dir_all(tequila_base)?;
        let dst_bindings = tequila_base.join("bindings.ini");
        if canonical_or_owned(&src_bindings) != canonical_or_owned(&dst_bindings) {
            fs::copy(&src_bindings, &dst_bindings).with_context(|| {
                format!("Copying {}", src_bindings.display())
            })?;
        }
        current_config.paths.bindings = dst_bindings;
        files_copied += 1;
        imported_sections.push("Controls (bindings.ini)".to_owned());
    }

    // 4. Launcher paths & launch options — strictly preserving TEQUILA's larpExe,
    // isolated dataDir, shaderReplace, and launcher theme!
    if options.launcher_options
        && let Some(vcfg) = vodka_cfg
    {
        // (VODKA's may be one with a copy of the program alone: a folder here that holds all of the game stays then.)
        let whole = |dir: &Path| matches!(game_folder(dir), GameFolder::Whole);
        let theirs = vcfg.paths.game_dir;
        if !theirs.as_os_str().is_empty() && theirs.is_dir() && (whole(&theirs) || !whole(&current_config.paths.game_dir)) {
            current_config.paths.game_dir = theirs;
        }
        // The shader cache stays Tequila's own: adopting VODKA's cache folder
        // made Tequila write into VODKA's profile, and clearing one cleared both.
        if current_config.paths.cache_dir.as_os_str().is_empty() {
            current_config.paths.cache_dir = tequila_base.join("cache");
        }

        // Preserve TEQUILA's isolated dataDir (ensure non-empty)
        if current_config.paths.data_dir.as_os_str().is_empty() {
            current_config.paths.data_dir = teq_data_dir.clone();
        }

        // Merge launch options with TEQUILA's safety invariants
        let mut launch = vcfg.launch;
        // (VODKA's file knows neither: what Tequila had stays.)
        launch.engine = current_config.launch.engine.clone();
        launch.fg_camera = current_config.launch.fg_camera.clone();
        launch.subrender_workers = launch.subrender_workers.clamp(5, 8);
        if launch.rt != "hardware" {
            launch.rt = "hardware".into();
        }
        current_config.launch = launch;
        // Note: current_config.paths.larp_exe, current_config.paths.shader_replace,
        // current_config.paths.data_dir, current_config.paths.cache_dir and
        // current_config.theme are intentionally untouched!

        imported_sections.push("Game paths & launch options".to_owned());
    }

    if imported_sections.is_empty() {
        bail!("None of the selected items were found in {}", source_dir.display());
    }

    current_config.save(tequila_base)?;

    Ok(VodkaImportReport {
        files_copied,
        backup_path,
        imported_sections,
        config: current_config,
    })
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TequilaImportOptions {
    pub saves: bool,
    pub mods: bool,
    pub settings: bool,
    pub bindings: bool,
    pub launcher_options: bool,
    #[serde(default)]
    pub shaders: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TequilaInstallPreview {
    pub found: bool,
    pub auto_detected: bool,
    pub source_dir: PathBuf,
    pub install_dir: Option<PathBuf>,
    pub data_dir: PathBuf,
    pub same_data_dir: bool,
    pub same_install_dir: bool,
    pub save_slots: usize,
    pub save_files: usize,
    pub save_bytes: u64,
    pub mod_files: usize,
    pub mod_bytes: u64,
    pub settings_files: usize,
    pub has_bindings_ini: bool,
    pub bindings_path: Option<PathBuf>,
    pub has_launcher_config: bool,
    pub has_compatible_shaders: bool,
    pub shader_files: usize,
    pub shader_bytes: u64,
    pub shader_summary: String,
    pub detected_game_dir: Option<String>,
    pub detected_options_summary: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoShaderImportReport {
    pub imported: bool,
    pub files_copied: u64,
    pub bytes_copied: u64,
    pub source: Option<PathBuf>,
    pub summary: String,
}

impl AutoShaderImportReport {
    pub fn skipped() -> Self {
        Self {
            imported: false,
            files_copied: 0,
            bytes_copied: 0,
            source: None,
            summary: String::new(),
        }
    }
}

/// Logs an auto-shader migration line to stderr and best-effort to `<base>/logs/launcher.log`.
pub fn log_auto_shader(base: &Path, message: &str) {
    use std::io::Write;
    let line = format!("[launcher] auto-import-shaders: {message}");
    eprintln!("{line}");
    let logs_dir = base.join("logs");
    if fs::create_dir_all(&logs_dir).is_ok()
        && let Ok(mut file) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs_dir.join("launcher.log"))
    {
        let _ = writeln!(file, "{line}");
    }
}

/// Copies `src` to `dst` atomically via `<dst>.part` + rename, removing `.part` on error.
pub(crate) fn atomic_copy_file(src: &Path, dst: &Path) -> Result<u64> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Creating directory {}", parent.display()))?;
    }
    let mut part_name = dst
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "file".into());
    part_name.push(".part");
    let part = dst.with_file_name(part_name);

    let copied = fs::copy(src, &part).with_context(|| {
        format!("Copying {} to {}", src.display(), part.display())
    });
    let bytes = match copied {
        Ok(b) => b,
        Err(err) => {
            let _ = fs::remove_file(&part);
            return Err(err);
        }
    };
    if let Err(err) = fs::rename(&part, dst) {
        let _ = fs::remove_file(&part);
        return Err(err).with_context(|| {
            format!("Renaming {} to {}", part.display(), dst.display())
        });
    }
    Ok(bytes)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TequilaImportReport {
    pub files_copied: u64,
    pub backup_path: PathBuf,
    pub imported_sections: Vec<String>,
    pub config: Config,
}

/// Drop-in mod / VISE / plugin host files at a TEQUILA install root that are safe to copy.
/// Core executables and runtimes (`tequila.exe`, `tequila-launcher.exe`, `native/`, `D3D12/`, etc.) are never touched.
const TEQUILA_ROOT_MOD_FILES: &[&str] = &[
    "xinput1_4.dll",
    "vise_core.dll",
    "ViceHook.dll",
    "winmm.dll",
    "dinput8.dll",
    "version.dll",
    "vise.ini",
    "ViceHook.ini",
    "PadLights.ini",
];

const TEQUILA_ROOT_MOD_DIRS: &[&str] = &["plugins", "scripts", "packages", "profiles", "ultrawide"];

/// Default previous `%APPDATA%\app.tequila.launcher` profile if present and distinct from `current_base`.
pub fn default_tequila_dir(current_base: &Path, _current_install: Option<&Path>) -> Option<PathBuf> {
    let appdata = env::var_os("APPDATA").map(PathBuf::from)?;
    let candidate = appdata.join("app.tequila.launcher");
    if candidate.is_dir() && canonical_or_owned(&candidate) != canonical_or_owned(current_base) {
        Some(candidate)
    } else {
        None
    }
}

fn is_tequila_install_root(dir: &Path) -> bool {
    dir.join("tequila.exe").is_file()
        || dir.join("tequila-launcher.exe").is_file()
        || dir.join("mods").is_dir()
        || dir.join("tequila-portable.txt").is_file()
}

fn resolve_tequila_layout(input: &Path) -> (PathBuf, Option<PathBuf>, PathBuf, Option<Config>) {
    let cfg_path = input.join("launcher-config.json");
    let loaded_cfg = fs::read(&cfg_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Config>(&bytes).ok());

    let is_install = is_tequila_install_root(input);
    let install_dir = if is_install {
        Some(input.to_owned())
    } else {
        loaded_cfg
            .as_ref()
            .and_then(|c| c.paths.larp_exe.parent())
            .filter(|p| !p.as_os_str().is_empty() && p.is_dir())
            .map(Path::to_owned)
    };

    let data_dir = if let Some(ref cfg) = loaded_cfg
        && !cfg.paths.data_dir.as_os_str().is_empty()
        && cfg.paths.data_dir.is_dir()
    {
        cfg.paths.data_dir.clone()
    } else if input.join("data").is_dir() {
        input.join("data")
    } else if is_install
        && !input.join("tequila-portable.txt").is_file()
        && let Some(appdata_data) = env::var_os("APPDATA")
            .map(|a| PathBuf::from(a).join("app.tequila.launcher").join("data"))
            .filter(|p| p.is_dir())
    {
        appdata_data
    } else if input.join(DEFAULT_TITLE).is_dir() {
        input.to_owned()
    } else {
        input.join("data")
    };

    (input.to_owned(), install_dir, data_dir, loaded_cfg)
}

fn is_settings_file(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ini") || e.eq_ignore_ascii_case("json"))
}

const NATIVE_PACK_TAG: &[u8; 8] = b"HUSTLER2";
const NATIVE_PIPELINE_CACHE_TAG: &[u8; 8] = b"HPCPIPE1";
const NATIVE_PIPELINE_HEAD_LEN: usize = 64;
const NATIVE_PACK_STEP_VERSION: &str = "1";

fn read_exact_head<const N: usize>(path: &Path) -> Option<[u8; N]> {
    use std::io::Read;
    let mut f = fs::File::open(path).ok()?;
    let mut buf = [0u8; N];
    f.read_exact(&mut buf).ok()?;
    Some(buf)
}

/// Checks whether `<native_dir>/render.pack` is whole and compatible with the current game build.
/// Allows a valid `HUSTLER2` `render.pack` without `.from` (matching `apps/larp/src/native/making.rs`).
/// When `.from` is present, validates build hash, step version, and byte length, returning the card kind.
fn is_compatible_native_pack_checked(
    native_dir: &Path,
) -> std::result::Result<(u64, Vec<PathBuf>, Option<String>), String> {
    let pack = native_dir.join("render.pack");
    if !pack.is_file() {
        return Err("missing native/render.pack".to_owned());
    }
    let head: [u8; 8] = read_exact_head(&pack)
        .ok_or_else(|| "could not read 8-byte header of native/render.pack".to_owned())?;
    if &head != NATIVE_PACK_TAG {
        return Err("native/render.pack missing HUSTLER2 magic".to_owned());
    }
    let len = fs::metadata(&pack)
        .map_err(|e| format!("could not stat native/render.pack: {e}"))?
        .len();
    let from = native_dir.join("render.pack.from");
    let mut files = vec![pack];
    let card_kind = match fs::read_to_string(&from) {
        Ok(note) => {
            let first = note.lines().next().unwrap_or_default();
            let parts: Vec<&str> = first.split_whitespace().collect();
            if parts.len() < 4 {
                return Err(format!(
                    "render.pack.from has {} fields (expected >= 4)",
                    parts.len()
                ));
            }
            if parts[0] != crate::native::BUILD {
                return Err(format!(
                    "render.pack.from build mismatch (got {}, expected {})",
                    parts[0],
                    crate::native::BUILD
                ));
            }
            if parts[2] != NATIVE_PACK_STEP_VERSION {
                return Err(format!(
                    "render.pack.from step version mismatch (got {}, expected {})",
                    parts[2], NATIVE_PACK_STEP_VERSION
                ));
            }
            if parts[3] != len.to_string() {
                return Err(format!(
                    "render.pack.from length mismatch (got {}, actual {})",
                    parts[3], len
                ));
            }
            let kind = parts[1].to_owned();
            files.push(from);
            Some(kind)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(format!("could not read render.pack.from: {err}")),
    };
    let mut total_bytes = len;
    let pipelines = native_dir.join("render.pipelines");
    if pipelines.is_file()
        && let Ok(meta) = fs::metadata(&pipelines)
        && meta.len() >= 8
        && read_exact_head::<8>(&pipelines).as_ref() == Some(b"VICPSOS1")
    {
        total_bytes = total_bytes.saturating_add(meta.len());
        files.push(pipelines);
        let p_from = native_dir.join("render.pipelines.from");
        if p_from.is_file() {
            files.push(p_from);
        }
    }
    Ok((total_bytes, files, card_kind))
}

fn is_compatible_native_pack(native_dir: &Path) -> Option<(u64, Vec<PathBuf>)> {
    is_compatible_native_pack_checked(native_dir)
        .ok()
        .map(|(bytes, files, _)| (bytes, files))
}

/// Reads the PE `TimeDateStamp` + `SizeOfImage` stamp from `<install_dir>/native/D3D12/D3D12Core.dll`
/// matching `native/crates/tequila-pc/src/render/compiled.rs::runtime()`.
fn d3d12_core_stamp(install_dir: &Path) -> Option<[u8; 8]> {
    use std::io::{Read, Seek, SeekFrom};
    let dll = install_dir.join("native").join("D3D12").join("D3D12Core.dll");
    let mut f = fs::File::open(dll).ok()?;
    let mut mz = [0u8; 0x40];
    f.read_exact(&mut mz).ok()?;
    if &mz[..2] != b"MZ" {
        return None;
    }
    let pe = u32::from_le_bytes(mz[0x3c..0x40].try_into().ok()?) as u64;
    let mut hdr = [0u8; 0x54];
    f.seek(SeekFrom::Start(pe)).ok()?;
    f.read_exact(&mut hdr).ok()?;
    if &hdr[..4] != b"PE\0\0" {
        return None;
    }
    let mut stamp = [0u8; 8];
    stamp[..4].copy_from_slice(&hdr[8..12]);
    stamp[4..].copy_from_slice(&hdr[0x50..0x54]);
    Some(stamp)
}

/// Checks whether `<src_cache>/pipelines/pc/{pipelines.bin, pipelines.list}` exist, have identical
/// `HPCPIPE1` 64-byte headers, and match the destination `D3D12Core.dll` stamp when known.
/// Path-specific `ready-*.bin` / `finished-*.bin` markers are never copied.
fn is_compatible_native_pipelines_checked(
    src_cache: &Path,
    dst_install: Option<&Path>,
) -> std::result::Result<(u64, PathBuf), String> {
    let pc_dir = src_cache.join("pipelines").join("pc");
    let bin = pc_dir.join("pipelines.bin");
    let list = pc_dir.join("pipelines.list");
    if !bin.is_file() || !list.is_file() {
        return Err("missing pipelines.bin or pipelines.list".to_owned());
    }
    let bin_len = fs::metadata(&bin)
        .map_err(|e| format!("could not stat pipelines.bin: {e}"))?
        .len();
    let list_len = fs::metadata(&list)
        .map_err(|e| format!("could not stat pipelines.list: {e}"))?
        .len();
    if bin_len <= NATIVE_PIPELINE_HEAD_LEN as u64 || list_len <= NATIVE_PIPELINE_HEAD_LEN as u64 {
        return Err(format!(
            "pipelines.bin ({bin_len} B) or pipelines.list ({list_len} B) shorter than header"
        ));
    }
    let bin_head: [u8; NATIVE_PIPELINE_HEAD_LEN] = read_exact_head(&bin)
        .ok_or_else(|| "could not read 64-byte header of pipelines.bin".to_owned())?;
    let list_head: [u8; NATIVE_PIPELINE_HEAD_LEN] = read_exact_head(&list)
        .ok_or_else(|| "could not read 64-byte header of pipelines.list".to_owned())?;
    if &bin_head[..8] != NATIVE_PIPELINE_CACHE_TAG {
        return Err("pipelines.bin missing HPCPIPE1 magic".to_owned());
    }
    if bin_head != list_head {
        return Err("pipelines.bin and pipelines.list 64-byte headers do not match".to_owned());
    }
    if let Some(inst) = dst_install
        && let Some(stamp) = d3d12_core_stamp(inst)
        && bin_head[32..40] != stamp
    {
        return Err("pipelines.bin D3D12Core.dll stamp does not match destination".to_owned());
    }
    Ok((bin_len.saturating_add(list_len), pc_dir))
}

fn is_compatible_native_pipelines(src_cache: &Path, dst_install: Option<&Path>) -> Option<(u64, PathBuf)> {
    is_compatible_native_pipelines_checked(src_cache, dst_install).ok()
}

fn compatible_classic_shaders(src_cache: &Path) -> Option<(usize, u64, PathBuf)> {
    let shaders_dir = src_cache.join("shaders");
    if !shaders_dir.is_dir() {
        return None;
    }
    let (_, files, bytes) = count_tree_stats(&shaders_dir);
    (files > 0).then_some((files, bytes, shaders_dir))
}

fn resolve_tequila_cache_dir(input: &Path, teq_cfg: Option<&Config>) -> PathBuf {
    if let Some(cfg) = teq_cfg
        && !cfg.paths.cache_dir.as_os_str().is_empty()
        && cfg.paths.cache_dir.is_dir()
    {
        return cfg.paths.cache_dir.clone();
    }
    let direct = input.join("cache");
    if direct.is_dir() {
        return direct;
    }
    if is_tequila_install_root(input)
        && !input.join("tequila-portable.txt").is_file()
        && let Some(appdata_cache) = env::var_os("APPDATA")
            .map(|a| PathBuf::from(a).join("app.tequila.launcher").join("cache"))
            .filter(|p| p.is_dir())
    {
        return appdata_cache;
    }
    direct
}

fn format_bytes_short(bytes: u64) -> String {
    const GIB: f64 = (1u64 << 30) as f64;
    const MIB: f64 = (1u64 << 20) as f64;
    if bytes >= (1u64 << 30) {
        format!("{:.1} GB", bytes as f64 / GIB)
    } else if bytes >= (1u64 << 20) {
        format!("{:.0} MB", bytes as f64 / MIB)
    } else {
        format!("{} KB", (bytes / 1024).max(1))
    }
}

fn inspect_compatible_shaders(
    src_install: Option<&Path>,
    src_cache: &Path,
    dst_install: Option<&Path>,
    same_install_dir: bool,
    same_cache_dir: bool,
) -> (usize, u64, String) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut parts = Vec::new();
    if !same_install_dir
        && let Some(inst) = src_install
        && let Some((pack_bytes, pack_files)) = is_compatible_native_pack(&inst.join("native"))
    {
        files += pack_files.len();
        bytes = bytes.saturating_add(pack_bytes);
        parts.push(format!("Native pack ({})", format_bytes_short(pack_bytes)));
    }
    if !same_cache_dir && src_cache.is_dir() {
        if let Some((pso_bytes, _)) = is_compatible_native_pipelines(src_cache, dst_install) {
            files += 2;
            bytes = bytes.saturating_add(pso_bytes);
            parts.push(format!("Native pipelines ({})", format_bytes_short(pso_bytes)));
        }
        if let Some((sh_files, sh_bytes, _)) = compatible_classic_shaders(src_cache) {
            files += sh_files;
            bytes = bytes.saturating_add(sh_bytes);
            parts.push(format!("Classic shaders ({})", format_bytes_short(sh_bytes)));
        }
    }
    (files, bytes, parts.join(" · "))
}

fn count_tequila_mods(install_dir: &Path) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    for dir in [install_dir.join("mods"), install_dir.join("native").join("mods")] {
        if dir.is_dir() {
            let (_, f, b) = count_tree_stats(&dir);
            files += f;
            bytes += b;
        }
    }
    for name in TEQUILA_ROOT_MOD_FILES {
        let path = install_dir.join(name);
        if path.is_file() {
            files += 1;
            bytes += path.metadata().map_or(0, |m| m.len());
        }
    }
    for name in TEQUILA_ROOT_MOD_DIRS {
        let dir = install_dir.join(name);
        if dir.is_dir() {
            let (_, f, b) = count_tree_stats(&dir);
            files += f;
            bytes += b;
        }
    }
    (files, bytes)
}

/// Inspects a previous TEQUILA install or profile folder (read-only).
pub fn inspect_tequila_install(
    tequila_base: &Path,
    tequila_data_dir: &Path,
    tequila_install_dir: Option<&Path>,
    tequila_cache_dir: Option<&Path>,
    custom_dir: Option<&Path>,
) -> TequilaInstallPreview {
    let auto_detected = custom_dir.is_none();
    let candidate = custom_dir
        .map(Path::to_owned)
        .or_else(|| default_tequila_dir(tequila_base, tequila_install_dir))
        .unwrap_or_default();

    if candidate.as_os_str().is_empty() || !candidate.is_dir() {
        return TequilaInstallPreview {
            found: false,
            auto_detected,
            source_dir: candidate,
            install_dir: None,
            data_dir: PathBuf::new(),
            same_data_dir: false,
            same_install_dir: false,
            save_slots: 0,
            save_files: 0,
            save_bytes: 0,
            mod_files: 0,
            mod_bytes: 0,
            settings_files: 0,
            has_bindings_ini: false,
            bindings_path: None,
            has_launcher_config: false,
            has_compatible_shaders: false,
            shader_files: 0,
            shader_bytes: 0,
            shader_summary: String::new(),
            detected_game_dir: None,
            detected_options_summary: String::new(),
        };
    }

    let (source_dir, install_dir, data_dir, teq_cfg) = resolve_tequila_layout(&candidate);
    let src_cache_dir = resolve_tequila_cache_dir(&source_dir, teq_cfg.as_ref());
    let teq_base_c = canonical_or_owned(tequila_base);
    let teq_data_c = canonical_or_owned(tequila_data_dir);
    let src_c = canonical_or_owned(&source_dir);
    let data_c = canonical_or_owned(&data_dir);
    let same_data_dir = src_c == teq_base_c || data_c == teq_data_c;
    let same_install_dir = match (&install_dir, tequila_install_dir) {
        (Some(src_inst), Some(dst_inst)) => canonical_or_owned(src_inst) == canonical_or_owned(dst_inst),
        (None, _) => true,
        (Some(_), None) => false,
    };
    let dst_cache_fallback = tequila_base.join("cache");
    let dst_cache = tequila_cache_dir.unwrap_or(&dst_cache_fallback);
    let same_cache_dir = canonical_or_owned(&src_cache_dir) == canonical_or_owned(dst_cache);

    let mut save_slots = 0usize;
    let mut save_files = 0usize;
    let mut save_bytes = 0u64;
    let mut settings_files = 0usize;

    if data_dir.is_dir() {
        for title in title_dirs(&data_dir) {
            let tdir = data_dir.join(&title);
            for sub in ["saves", "storage"] {
                let sub_path = tdir.join(sub);
                if sub_path.is_dir() {
                    let (s, f, b) = count_tree_stats(&sub_path);
                    save_slots += s;
                    save_files += f;
                    save_bytes += b;
                }
            }
            if let Ok(entries) = fs::read_dir(&tdir) {
                for entry in entries.flatten() {
                    if is_settings_file(&entry.path()) {
                        settings_files += 1;
                    }
                }
            }
        }
    }

    let (mod_files, mod_bytes) = match install_dir.as_deref() {
        Some(dir) if !same_install_dir => count_tequila_mods(dir),
        _ => (0, 0),
    };

    let bindings_path = locate_bindings_ini(&source_dir, &data_dir, teq_cfg.as_ref());
    let has_bindings_ini = bindings_path.is_some();
    let has_launcher_config = teq_cfg.is_some();
    let detected_game_dir = teq_cfg
        .as_ref()
        .filter(|c| !c.paths.game_dir.as_os_str().is_empty())
        .map(|c| c.paths.game_dir.to_string_lossy().into_owned());
    let detected_options_summary = teq_cfg
        .as_ref()
        .map(summarize_launch_options)
        .unwrap_or_default();

    let (shader_files, shader_bytes, shader_summary) = inspect_compatible_shaders(
        install_dir.as_deref(),
        &src_cache_dir,
        tequila_install_dir,
        same_install_dir,
        same_cache_dir,
    );
    let has_compatible_shaders = shader_files > 0;

    let found = (!same_data_dir
        && (save_files > 0 || settings_files > 0 || has_bindings_ini || has_launcher_config))
        || (!same_install_dir && mod_files > 0)
        || has_compatible_shaders;

    TequilaInstallPreview {
        found,
        auto_detected,
        source_dir,
        install_dir,
        data_dir,
        same_data_dir,
        same_install_dir,
        save_slots,
        save_files,
        save_bytes,
        mod_files,
        mod_bytes,
        settings_files,
        has_bindings_ini,
        bindings_path,
        has_launcher_config,
        has_compatible_shaders,
        shader_files,
        shader_bytes,
        shader_summary,
        detected_game_dir,
        detected_options_summary,
    }
}

fn backup_tequila_for_tequila_import(
    tequila_base: &Path,
    dst_install: Option<&Path>,
    current_config: &Config,
    backup_mods: bool,
) -> Result<PathBuf> {
    let stamp = timestamp_slug();
    let mut backup_dir = tequila_base.join(format!("backup-before-tequila-import-{stamp}"));
    let mut n = 1u32;
    while backup_dir.exists() {
        backup_dir = tequila_base.join(format!("backup-before-tequila-import-{stamp}-{n}"));
        n += 1;
    }
    fs::create_dir_all(&backup_dir)
        .with_context(|| format!("Creating backup folder {}", backup_dir.display()))?;

    let cfg_file = tequila_base.join("launcher-config.json");
    if cfg_file.is_file() {
        fs::copy(&cfg_file, backup_dir.join("launcher-config.json"))?;
    }

    let existing_bindings = bindings::resolve_path(
        &current_config.paths.bindings,
        &current_config.paths.game_dir,
        tequila_base,
    );
    if existing_bindings.is_file() {
        fs::copy(&existing_bindings, backup_dir.join("bindings.ini"))?;
    }

    let teq_data = if current_config.paths.data_dir.as_os_str().is_empty() {
        tequila_base.join("data")
    } else {
        current_config.paths.data_dir.clone()
    };
    if teq_data.is_dir() {
        for title in title_dirs(&teq_data) {
            let src_title = teq_data.join(&title);
            let dst_title = backup_dir.join("data").join(&title);
            if let Ok(entries) = fs::read_dir(&src_title) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if is_settings_file(&path) {
                        fs::create_dir_all(&dst_title)?;
                        fs::copy(&path, dst_title.join(entry.file_name()))?;
                    }
                }
            }
            for sub in ["saves", "storage"] {
                let sub_dir = src_title.join(sub);
                if sub_dir.is_dir() {
                    let _ = copy_tree_clean(&sub_dir, &dst_title.join(sub))?;
                }
            }
        }
    }

    if backup_mods
        && let Some(install) = dst_install
        && install.join("mods").is_dir()
    {
        let _ = copy_tree_clean(&install.join("mods"), &backup_dir.join("mods"))?;
    }

    Ok(backup_dir)
}

/// Selectively imports data from a previous TEQUILA install or profile into the current one.
///
/// Guarantees:
/// - **Copy-only**: never writes to, renames, or deletes any file in `source_dir`.
/// - **Automatic backup**: backs up existing files to
///   `<tequila_base>/backup-before-tequila-import-<timestamp>` before writing.
/// - **Core runtimes & identity preserved**: never copies `tequila.exe`, `tequila-launcher.exe`,
///   `native/`, `D3D12/`, `shader-replace/`, or `SDL3.dll`, and preserves current `larpExe`,
///   `dataDir`, `cacheDir`, `shaderReplace`, and `theme`.
pub fn import_from_tequila(
    tequila_base: &Path,
    tequila_install_dir: Option<&Path>,
    mut current_config: Config,
    source_dir: &Path,
    options: &TequilaImportOptions,
) -> Result<TequilaImportReport> {
    let wants_data = options.saves || options.settings || options.bindings || options.launcher_options;
    ensure!(
        wants_data || options.mods || options.shaders,
        "Select at least one item to import from TEQUILA"
    );
    ensure!(
        source_dir.is_dir(),
        "TEQUILA folder does not exist: {}",
        source_dir.display()
    );

    let teq_data_dir = if current_config.paths.data_dir.as_os_str().is_empty() {
        tequila_base.join("data")
    } else {
        current_config.paths.data_dir.clone()
    };

    let (resolved_root, src_install_dir, src_data_dir, src_cfg) = resolve_tequila_layout(source_dir);
    let src_cache_dir = resolve_tequila_cache_dir(&resolved_root, src_cfg.as_ref());
    let teq_base_c = canonical_or_owned(tequila_base);
    let teq_data_c = canonical_or_owned(&teq_data_dir);
    let src_root_c = canonical_or_owned(&resolved_root);
    let src_data_c = canonical_or_owned(&src_data_dir);
    let same_data_dir = src_root_c == teq_base_c || src_data_c == teq_data_c;
    let dst_cache_dir = if current_config.paths.cache_dir.as_os_str().is_empty() {
        tequila_base.join("cache")
    } else {
        current_config.paths.cache_dir.clone()
    };
    let same_cache_dir = canonical_or_owned(&src_cache_dir) == canonical_or_owned(&dst_cache_dir);

    let dst_install_dir = tequila_install_dir
        .map(Path::to_owned)
        .or_else(|| {
            current_config
                .paths
                .larp_exe
                .parent()
                .filter(|p| !p.as_os_str().is_empty() && p.is_dir())
                .map(Path::to_owned)
        })
        .unwrap_or_else(|| tequila_base.to_owned());

    let same_install_dir = src_install_dir
        .as_deref()
        .is_some_and(|src| canonical_or_owned(src) == canonical_or_owned(&dst_install_dir));

    if same_data_dir && wants_data && !options.mods && !options.shaders {
        bail!("The selected folder is already this TEQUILA installation's own profile folder");
    }
    if same_install_dir && options.mods && (!wants_data || same_data_dir) && (!options.shaders || same_cache_dir) {
        bail!("The selected folder is already this TEQUILA installation's own folder");
    }

    let backup_path = backup_tequila_for_tequila_import(
        tequila_base,
        Some(&dst_install_dir),
        &current_config,
        options.mods,
    )?;

    let mut files_copied = 0u64;
    let mut imported_sections = Vec::new();
    let titles = if src_data_dir.is_dir() {
        title_dirs(&src_data_dir)
    } else {
        Vec::new()
    };

    // 1. Game saves (`saves/` + `storage/`)
    if options.saves && !same_data_dir {
        let mut save_copied = 0u64;
        for title in &titles {
            let src_title = src_data_dir.join(title);
            let dst_title = teq_data_dir.join(title);
            for sub in ["saves", "storage"] {
                let src_sub = src_title.join(sub);
                if src_sub.is_dir() {
                    save_copied += copy_tree_clean(&src_sub, &dst_title.join(sub))?;
                }
            }
        }
        if save_copied > 0 {
            files_copied += save_copied;
            imported_sections.push(format!("Game saves ({save_copied} files)"));
        }
    }

    // 2. Mods & VISE / plugin host files (never core executables or runtimes)
    if options.mods && !same_install_dir
        && let Some(src_install) = src_install_dir.as_deref()
    {
        let mut mod_copied = 0u64;
        let src_mods = src_install.join("mods");
        if src_mods.is_dir() {
            mod_copied += copy_tree_clean(&src_mods, &dst_install_dir.join("mods"))?;
        }
        let src_native_mods = src_install.join("native").join("mods");
        if src_native_mods.is_dir() {
            mod_copied += copy_tree_clean(&src_native_mods, &dst_install_dir.join("native").join("mods"))?;
        }
        for name in TEQUILA_ROOT_MOD_FILES {
            let src_file = src_install.join(name);
            if src_file.is_file() {
                fs::create_dir_all(&dst_install_dir)?;
                fs::copy(&src_file, dst_install_dir.join(name))
                    .with_context(|| format!("Copying {}", src_file.display()))?;
                mod_copied += 1;
            }
        }
        for name in TEQUILA_ROOT_MOD_DIRS {
            let src_dir = src_install.join(name);
            if src_dir.is_dir() {
                mod_copied += copy_tree_clean(&src_dir, &dst_install_dir.join(name))?;
            }
        }
        if mod_copied > 0 {
            files_copied += mod_copied;
            imported_sections.push(format!("Mods & plugins ({mod_copied} files)"));
        }
    }

    // 3. Per-title settings (all `.ini` and `.json` files directly under each TitleID folder)
    if options.settings && !same_data_dir {
        let mut settings_copied = 0u64;
        for title in &titles {
            let src_title = src_data_dir.join(title);
            let dst_title = teq_data_dir.join(title);
            if let Ok(entries) = fs::read_dir(&src_title) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if is_settings_file(&path) {
                        fs::create_dir_all(&dst_title)?;
                        fs::copy(&path, dst_title.join(entry.file_name()))
                            .with_context(|| format!("Copying {}", path.display()))?;
                        settings_copied += 1;
                    }
                }
            }
        }
        if settings_copied > 0 {
            files_copied += settings_copied;
            imported_sections.push(format!("Settings ({settings_copied} files)"));
        }
    }

    // 4. Controls / keybinds (`bindings.ini`)
    if options.bindings && !same_data_dir
        && let Some(src_bindings) = locate_bindings_ini(&resolved_root, &src_data_dir, src_cfg.as_ref())
    {
        fs::create_dir_all(tequila_base)?;
        let dst_bindings = tequila_base.join("bindings.ini");
        if canonical_or_owned(&src_bindings) != canonical_or_owned(&dst_bindings) {
            fs::copy(&src_bindings, &dst_bindings)
                .with_context(|| format!("Copying {}", src_bindings.display()))?;
        }
        current_config.paths.bindings = dst_bindings;
        files_copied += 1;
        imported_sections.push("Controls (bindings.ini)".to_owned());
    }

    // 5. Game paths & launch options (preserving current identity)
    if options.launcher_options && !same_data_dir
        && let Some(tcfg) = src_cfg
    {
        let whole = |dir: &Path| matches!(game_folder(dir), GameFolder::Whole);
        let theirs = tcfg.paths.game_dir;
        if !theirs.as_os_str().is_empty() && theirs.is_dir() && (whole(&theirs) || !whole(&current_config.paths.game_dir)) {
            current_config.paths.game_dir = theirs;
        }
        if current_config.paths.cache_dir.as_os_str().is_empty() {
            current_config.paths.cache_dir = tequila_base.join("cache");
        }
        if current_config.paths.data_dir.as_os_str().is_empty() {
            current_config.paths.data_dir = teq_data_dir.clone();
        }
        let mut launch = tcfg.launch;
        launch.subrender_workers = launch.subrender_workers.clamp(5, 8);
        if launch.rt != "hardware" {
            launch.rt = "hardware".into();
        }
        current_config.launch = launch;
        imported_sections.push("Game paths & launch options".to_owned());
    }

    // 6. Compatible compiled shaders (Native pack, Native pipelines, Classic shader cache)
    if options.shaders {
        let mut shader_copied = 0u64;
        if !same_install_dir
            && let Some(src_install) = src_install_dir.as_deref()
            && let Some((_, pack_files)) = is_compatible_native_pack(&src_install.join("native"))
        {
            let dst_native = dst_install_dir.join("native");
            fs::create_dir_all(&dst_native)?;
            for src_file in pack_files {
                if let Some(name) = src_file.file_name() {
                    let dst_file = dst_native.join(name);
                    fs::copy(&src_file, &dst_file)
                        .with_context(|| format!("Copying {} to {}", src_file.display(), dst_file.display()))?;
                    shader_copied += 1;
                }
            }
        }
        if !same_cache_dir && src_cache_dir.is_dir() {
            if let Some((_, pc_dir)) = is_compatible_native_pipelines(&src_cache_dir, Some(&dst_install_dir)) {
                let dst_pc = dst_cache_dir.join("pipelines").join("pc");
                fs::create_dir_all(&dst_pc)?;
                for name in ["pipelines.bin", "pipelines.list"] {
                    let src_file = pc_dir.join(name);
                    let dst_file = dst_pc.join(name);
                    fs::copy(&src_file, &dst_file)
                        .with_context(|| format!("Copying {} to {}", src_file.display(), dst_file.display()))?;
                    shader_copied += 1;
                }
            }
            if let Some((_, _, sh_dir)) = compatible_classic_shaders(&src_cache_dir) {
                shader_copied += copy_tree_clean(&sh_dir, &dst_cache_dir.join("shaders"))?;
            }
        }
        if shader_copied > 0 {
            files_copied += shader_copied;
            imported_sections.push(format!("Compatible shaders ({shader_copied} files)"));
        }
    }

    if imported_sections.is_empty() {
        bail!("None of the selected items were found in {}", source_dir.display());
    }

    current_config.save(tequila_base)?;

    Ok(TequilaImportReport {
        files_copied,
        backup_path,
        imported_sections,
        config: current_config,
    })
}

fn is_shader_candidate_dir(dir: &Path) -> bool {
    dir.join("native").join("render.pack").is_file()
        || dir.join("tequila.exe").is_file()
        || dir.join("cache").join("pipelines").join("pc").join("pipelines.bin").is_file()
}

fn name_contains_tequila(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|s| s.to_ascii_lowercase().contains("tequila"))
}

fn is_skipped_scan_dir(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                ".git" | "node_modules" | "target" | "$recycle.bin" | "system volume information"
            )
        })
}

fn discover_shader_candidates(
    dst_install: &Path,
    extra_profile_roots: &[PathBuf],
    extra_user_roots: &[PathBuf],
) -> Vec<(PathBuf, Option<PathBuf>, PathBuf)> {
    const MAX_DIRS_SCANNED: usize = 256;
    let mut candidates: Vec<(PathBuf, Option<PathBuf>, PathBuf)> = Vec::new();
    let mut seen_dirs = std::collections::HashSet::<PathBuf>::new();
    let mut push_candidate = |root: PathBuf| {
        if !root.is_dir() {
            return;
        }
        let canon = canonical_or_owned(&root);
        if !seen_dirs.insert(canon) {
            return;
        }
        let (_, inst, _, cfg) = resolve_tequila_layout(&root);
        let cache = resolve_tequila_cache_dir(&root, cfg.as_ref());
        candidates.push((root, inst, cache));
    };

    // 1. Profile roots (e.g. %APPDATA%\app.tequila.launcher, F:\UserData\tequila-launcher)
    for app_root in extra_profile_roots {
        if app_root.is_dir() {
            let cfg_opt = fs::read(app_root.join("launcher-config.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Config>(&b).ok());
            if let Some(ref c) = cfg_opt
                && let Some(parent) = c.paths.larp_exe.parent().filter(|p| !p.as_os_str().is_empty() && p.is_dir())
            {
                push_candidate(parent.to_owned());
            }
            push_candidate(app_root.clone());
        }
    }

    // 2. Depth-1 AND depth-2 subdirectories of dst_install.parent()
    let mut scanned = 0usize;
    if let Some(parent) = dst_install.parent()
        && let Ok(entries) = fs::read_dir(parent)
    {
        for entry in entries.flatten() {
            if scanned >= MAX_DIRS_SCANNED {
                break;
            }
            let p = entry.path();
            if !p.is_dir() || is_skipped_scan_dir(&p) {
                continue;
            }
            scanned += 1;
            if is_shader_candidate_dir(&p) {
                push_candidate(p.clone());
            }
            if let Ok(sub_entries) = fs::read_dir(&p) {
                for sub in sub_entries.flatten() {
                    if scanned >= MAX_DIRS_SCANNED {
                        break;
                    }
                    let sp = sub.path();
                    if !sp.is_dir() || is_skipped_scan_dir(&sp) {
                        continue;
                    }
                    scanned += 1;
                    if is_shader_candidate_dir(&sp) {
                        push_candidate(sp);
                    }
                }
            }
        }
    }

    // 3. Common user folders filtered to folder names containing `tequila` (case-insensitive)
    for user_root in extra_user_roots {
        if !user_root.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(user_root) else {
            continue;
        };
        for entry in entries.flatten() {
            if scanned >= MAX_DIRS_SCANNED {
                break;
            }
            let p = entry.path();
            if !p.is_dir() || !name_contains_tequila(&p) {
                continue;
            }
            scanned += 1;
            if is_shader_candidate_dir(&p) {
                push_candidate(p.clone());
            }
            if let Ok(sub_entries) = fs::read_dir(&p) {
                for sub in sub_entries.flatten() {
                    if scanned >= MAX_DIRS_SCANNED {
                        break;
                    }
                    let sp = sub.path();
                    if !sp.is_dir() || is_skipped_scan_dir(&sp) {
                        continue;
                    }
                    scanned += 1;
                    if is_shader_candidate_dir(&sp) {
                        push_candidate(sp);
                    }
                }
            }
        }
    }

    // Prefer candidates with the newest compatible `render.pack`.
    candidates.sort_by_key(|(root, inst, _)| {
        let dir = inst.as_deref().unwrap_or(root.as_path());
        let mtime = fs::metadata(dir.join("native").join("render.pack"))
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        std::cmp::Reverse(mtime)
    });
    candidates
}

fn auto_import_compatible_shaders_with_roots(
    tequila_base: &Path,
    tequila_install_dir: Option<&Path>,
    config: &Config,
    profile_roots: &[PathBuf],
    user_roots: &[PathBuf],
) -> AutoShaderImportReport {
    let dst_install = tequila_install_dir
        .map(Path::to_owned)
        .or_else(|| {
            config
                .paths
                .larp_exe
                .parent()
                .filter(|p| !p.as_os_str().is_empty() && p.is_dir())
                .map(Path::to_owned)
        })
        .unwrap_or_else(|| tequila_base.to_owned());
    let dst_cache = if config.paths.cache_dir.as_os_str().is_empty() {
        tequila_base.join("cache")
    } else {
        config.paths.cache_dir.clone()
    };

    let dst_native = dst_install.join("native");
    let need_pack = is_compatible_native_pack_checked(&dst_native).is_err();
    let need_pipelines = is_compatible_native_pipelines_checked(&dst_cache, Some(&dst_install)).is_err();
    if !need_pack && !need_pipelines {
        log_auto_shader(
            tequila_base,
            &format!(
                "skipped: destination already up to date (pack & pipelines valid in {})",
                dst_install.display()
            ),
        );
        return AutoShaderImportReport::skipped();
    }

    let dst_inst_c = canonical_or_owned(&dst_install);
    let dst_cache_c = canonical_or_owned(&dst_cache);
    let candidates = discover_shader_candidates(&dst_install, profile_roots, user_roots);
    log_auto_shader(
        tequila_base,
        &format!(
            "scanned {} candidate folder(s) (need_pack={need_pack}, need_pipelines={need_pipelines}, dst_install={}, dst_cache={})",
            candidates.len(),
            dst_install.display(),
            dst_cache.display()
        ),
    );

    let mut files_copied = 0u64;
    let mut bytes_copied = 0u64;
    let mut source: Option<PathBuf> = None;
    let mut parts = Vec::new();
    let mut have_pack = !need_pack;
    let mut have_pipelines = !need_pipelines;

    for (root, inst_opt, src_cache) in candidates {
        if have_pack && have_pipelines {
            break;
        }
        if !have_pack {
            let src_inst = inst_opt.as_ref().or_else(|| {
                root.join("native").join("render.pack").is_file().then_some(&root)
            });
            match src_inst {
                None => {
                    log_auto_shader(
                        tequila_base,
                        &format!("candidate {} pack skipped: no install directory", root.display()),
                    );
                }
                Some(src_inst) if canonical_or_owned(src_inst) == dst_inst_c => {
                    log_auto_shader(
                        tequila_base,
                        &format!("candidate {} pack skipped: same path as destination", root.display()),
                    );
                }
                Some(src_inst) => match is_compatible_native_pack_checked(&src_inst.join("native")) {
                    Ok((pack_bytes, pack_files, card_kind)) => {
                        let mut copied_here = 0u64;
                        let mut bytes_here = 0u64;
                        let mut ok = true;
                        for src_file in pack_files {
                            if let Some(name) = src_file.file_name() {
                                let dst_file = dst_native.join(name);
                                match atomic_copy_file(&src_file, &dst_file) {
                                    Ok(b) => {
                                        copied_here += 1;
                                        bytes_here = bytes_here.saturating_add(b);
                                    }
                                    Err(err) => {
                                        log_auto_shader(
                                            tequila_base,
                                            &format!(
                                                "candidate {} pack copy failed ({} -> {}): {err:#}",
                                                root.display(),
                                                src_file.display(),
                                                dst_file.display()
                                            ),
                                        );
                                        ok = false;
                                        break;
                                    }
                                }
                            }
                        }
                        if ok {
                            have_pack = true;
                            files_copied += copied_here;
                            bytes_copied = bytes_copied.saturating_add(pack_bytes.max(bytes_here));
                            source.get_or_insert_with(|| root.clone());
                            let kind_note = card_kind
                                .as_deref()
                                .map_or_else(|| "no .from note".to_owned(), |k| format!("card={k}"));
                            log_auto_shader(
                                tequila_base,
                                &format!(
                                    "copied native pack from {} to {} ({copied_here} files, {}, {kind_note})",
                                    src_inst.join("native").display(),
                                    dst_native.display(),
                                    format_bytes_short(pack_bytes)
                                ),
                            );
                            parts.push(format!("Native pack ({})", format_bytes_short(pack_bytes)));
                        }
                    }
                    Err(reason) => {
                        log_auto_shader(
                            tequila_base,
                            &format!("candidate {} pack skipped: {reason}", root.display()),
                        );
                    }
                },
            }
        }
        if !have_pipelines {
            if canonical_or_owned(&src_cache) == dst_cache_c {
                log_auto_shader(
                    tequila_base,
                    &format!("candidate {} pipelines skipped: same path as destination", root.display()),
                );
            } else {
                match is_compatible_native_pipelines_checked(&src_cache, Some(&dst_install)) {
                    Ok((pso_bytes, pc_dir)) => {
                        let dst_pc = dst_cache.join("pipelines").join("pc");
                        let bin_res = atomic_copy_file(
                            &pc_dir.join("pipelines.bin"),
                            &dst_pc.join("pipelines.bin"),
                        );
                        let list_res = atomic_copy_file(
                            &pc_dir.join("pipelines.list"),
                            &dst_pc.join("pipelines.list"),
                        );
                        match (bin_res, list_res) {
                            (Ok(_), Ok(_)) => {
                                let mut pso_files = 2u64;
                                let mut total_pso_bytes = pso_bytes;
                                let created_src = pc_dir.join("created.bin");
                                if let Ok(meta) = fs::metadata(&created_src)
                                    && meta.is_file()
                                    && meta.len() > 0
                                {
                                    match atomic_copy_file(&created_src, &dst_pc.join("created.bin")) {
                                        Ok(b) => {
                                            pso_files += 1;
                                            total_pso_bytes = total_pso_bytes.saturating_add(b);
                                        }
                                        Err(err) => {
                                            log_auto_shader(
                                                tequila_base,
                                                &format!(
                                                    "optional created.bin copy failed from {}: {err:#}",
                                                    created_src.display()
                                                ),
                                            );
                                        }
                                    }
                                }
                                have_pipelines = true;
                                files_copied += pso_files;
                                bytes_copied = bytes_copied.saturating_add(total_pso_bytes);
                                source.get_or_insert_with(|| root.clone());
                                log_auto_shader(
                                    tequila_base,
                                    &format!(
                                        "copied native pipelines from {} to {} ({pso_files} files, {})",
                                        pc_dir.display(),
                                        dst_pc.display(),
                                        format_bytes_short(total_pso_bytes)
                                    ),
                                );
                                parts.push(format!(
                                    "Native pipelines ({})",
                                    format_bytes_short(total_pso_bytes)
                                ));
                            }
                            (b, l) => {
                                let err_msg = format!(
                                    "bin={:?}, list={:?}",
                                    b.err().map(|e| e.to_string()),
                                    l.err().map(|e| e.to_string())
                                );
                                log_auto_shader(
                                    tequila_base,
                                    &format!(
                                        "candidate {} pipelines copy failed: {err_msg}",
                                        root.display()
                                    ),
                                );
                            }
                        }
                    }
                    Err(reason) => {
                        log_auto_shader(
                            tequila_base,
                            &format!("candidate {} pipelines skipped: {reason}", root.display()),
                        );
                    }
                }
            }
        }
    }

    if files_copied == 0 {
        return AutoShaderImportReport::skipped();
    }
    AutoShaderImportReport {
        imported: true,
        files_copied,
        bytes_copied,
        source,
        summary: parts.join(" · "),
    }
}

/// Automatically imports compatible compiled Native shaders (`render.pack`, `render.pipelines`,
/// and `cache/pipelines/pc/{pipelines.bin, pipelines.list, created.bin}`) from a previous TEQUILA
/// install when they are missing in the current installation. Never overwrites existing valid files.
pub fn auto_import_compatible_shaders(
    tequila_base: &Path,
    tequila_install_dir: Option<&Path>,
    config: &Config,
) -> AutoShaderImportReport {
    let mut profile_roots = Vec::new();
    if let Some(appdata) = env::var_os("APPDATA").map(PathBuf::from) {
        profile_roots.push(appdata.join("app.tequila.launcher"));
    }
    let user_data_profile = PathBuf::from("F:/UserData/tequila-launcher");
    if user_data_profile.is_dir() {
        profile_roots.push(user_data_profile);
    }

    let mut user_roots = Vec::new();
    if let Some(local) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        user_roots.push(local);
    }
    if let Some(profile) = env::var_os("USERPROFILE").map(PathBuf::from) {
        for sub in ["Downloads", "Desktop", "Documents"] {
            user_roots.push(profile.join(sub));
        }
    }

    auto_import_compatible_shaders_with_roots(
        tequila_base,
        tequila_install_dir,
        config,
        &profile_roots,
        &user_roots,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{LaunchOptions, Paths, Theme};

    #[test]
    fn inspect_and_import_preserves_source_and_tequila_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let vodka_root = tmp.path().join("app.skuza.vodka");
        let vodka_data = vodka_root.join("data");
        let vodka_game = tmp.path().join("GameDir");
        let vodka_cache = tmp.path().join("SharedCache");
        fs::create_dir_all(&vodka_game).unwrap();
        fs::create_dir_all(&vodka_cache).unwrap();

        let save_slot = vodka_data
            .join(DEFAULT_TITLE)
            .join("saves")
            .join("0009000000000001")
            .join("t")
            .join("SARC0001~slot");
        let storage_dir = vodka_data.join(DEFAULT_TITLE).join("storage").join("slot0");
        fs::create_dir_all(&save_slot).unwrap();
        fs::create_dir_all(&storage_dir).unwrap();
        fs::write(save_slot.join("save.dat"), b"STORY_SAVE_BYTES").unwrap();
        fs::write(storage_dir.join("profile.bin"), b"STORAGE_BYTES").unwrap();
        fs::write(
            vodka_data.join(DEFAULT_TITLE).join("settings.ini"),
            b"[picture]\nhdr = on\n",
        )
        .unwrap();
        fs::write(vodka_root.join("bindings.ini"), b"[mouse]\nsensitivity = 1.5\n").unwrap();

        let vodka_cfg = Config {
            paths: Paths {
                game_dir: vodka_game.clone(),
                larp_exe: tmp.path().join("vodka.exe"),
                data_dir: vodka_data.clone(),
                cache_dir: vodka_cache.clone(),
                bindings: vodka_root.join("bindings.ini"),
                shader_replace: tmp.path().join("vodka-shaders"),
            },
            launch: LaunchOptions {
                console: "series-x".into(),
                ultrawide: true,
                mip_bias: Some(-0.6),
                kept_mips_mb: Some(2048),
                subrender_workers: 8,
                ..LaunchOptions::default()
            },
            theme: Theme {
                preset: "obsidian".into(),
                colors: Default::default(),
            },
            ..Config::default()
        };
        vodka_cfg.save(&vodka_root).unwrap();

        // Prepare existing TEQUILA profile
        let teq_base = tmp.path().join("app.tequila.launcher");
        let teq_data = teq_base.join("data");
        let teq_exe = tmp.path().join("tequila.exe");
        let teq_shaders = tmp.path().join("tequila-shaders");
        fs::create_dir_all(teq_data.join(DEFAULT_TITLE).join("saves")).unwrap();
        fs::write(teq_data.join(DEFAULT_TITLE).join("settings.ini"), b"[picture]\nhdr = off\n").unwrap();
        fs::write(teq_data.join(DEFAULT_TITLE).join("saves").join("old.dat"), b"OLD").unwrap();

        let teq_cfg = Config {
            paths: Paths {
                game_dir: PathBuf::new(),
                larp_exe: teq_exe.clone(),
                data_dir: teq_data.clone(),
                cache_dir: teq_base.join("cache"),
                bindings: PathBuf::new(),
                shader_replace: teq_shaders.clone(),
            },
            launch: LaunchOptions {
                engine: crate::config::ENGINE_NATIVE.into(),
                fg_camera: crate::config::FG_CAMERA_PROJECTION.into(),
                ..LaunchOptions::default()
            },
            theme: Theme::default(), // sunset (default theme)
            ..Config::default()
        };
        teq_cfg.save(&teq_base).unwrap();

        // 1. Inspect (read-only)
        let preview = inspect_vodka_profile(&teq_base, &teq_data, Some(&vodka_root));
        assert!(preview.found);
        assert!(!preview.same_as_current);
        assert_eq!(preview.save_slots, 1);
        assert_eq!(preview.save_files, 2);
        assert!(preview.has_settings_ini);
        assert!(preview.has_bindings_ini);
        assert!(preview.has_launcher_config);
        assert!(preview.detected_options_summary.contains("Series X"));

        // 2. Import all 4 sections
        let report = import_from_vodka(
            &teq_base,
            teq_cfg,
            &vodka_root,
            &VodkaImportOptions {
                saves: true,
                settings: true,
                bindings: true,
                launcher_options: true,
            },
        )
        .unwrap();

        assert_eq!(report.files_copied, 4); // 2 saves + settings.ini + bindings.ini
        assert_eq!(report.imported_sections.len(), 4);
        assert!(report.backup_path.is_dir());
        assert!(report.backup_path.join("launcher-config.json").is_file());
        assert!(
            report
                .backup_path
                .join("data")
                .join(DEFAULT_TITLE)
                .join("settings.ini")
                .is_file()
        );
        assert!(
            report
                .backup_path
                .join("data")
                .join(DEFAULT_TITLE)
                .join("saves")
                .join("old.dat")
                .is_file()
        );

        // Verify TEQUILA identity was strictly preserved
        assert_eq!(report.config.paths.larp_exe, teq_exe);
        assert_eq!(report.config.paths.data_dir, teq_data);
        assert_eq!(report.config.paths.shader_replace, teq_shaders);
        assert_eq!(report.config.theme.preset, "sunset");
        assert_eq!(report.config.launch.engine, crate::config::ENGINE_NATIVE);
        assert_eq!(report.config.launch.fg_camera, crate::config::FG_CAMERA_PROJECTION);

        // Verify VODKA paths & options were imported
        assert_eq!(report.config.paths.game_dir, vodka_game);
        assert_eq!(report.config.paths.cache_dir, teq_base.join("cache"));
        assert_eq!(report.config.launch.console, "series-x");
        assert!(report.config.launch.ultrawide);
        assert_eq!(report.config.launch.mip_bias, Some(-0.6));
        assert_eq!(report.config.paths.bindings, teq_base.join("bindings.ini"));

        // Verify copied data
        assert_eq!(
            fs::read(teq_data.join(DEFAULT_TITLE).join("settings.ini")).unwrap(),
            b"[picture]\nhdr = on\n"
        );
        assert_eq!(
            fs::read(
                teq_data
                    .join(DEFAULT_TITLE)
                    .join("storage")
                    .join("slot0")
                    .join("profile.bin")
            )
            .unwrap(),
            b"STORAGE_BYTES"
        );

        // Verify VODKA source files are completely untouched (copy-only!)
        assert_eq!(
            fs::read(save_slot.join("save.dat")).unwrap(),
            b"STORY_SAVE_BYTES"
        );
        assert_eq!(
            fs::read(vodka_root.join("bindings.ini")).unwrap(),
            b"[mouse]\nsensitivity = 1.5\n"
        );
        assert_eq!(
            fs::read(vodka_data.join(DEFAULT_TITLE).join("settings.ini")).unwrap(),
            b"[picture]\nhdr = on\n"
        );
    }

    #[test]
    fn a_whole_game_folder_is_not_given_up_for_one_with_the_program_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let [ours, theirs] = ["ours", "theirs"].map(|name| tmp.path().join(name));
        let game = |dir: &Path, files: &[&str]| {
            for name in files {
                let file = dir.join(name.replace('\\', "/"));
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, b"x").unwrap();
            }
        };
        let all = ["game_scarlett_master.exe", "appdata0.rpf", r"data\ttdb\graphics\ttdb_graphics.ttpf"];
        game(&ours, &all);
        game(&theirs, &all[..1]);
        let vodka = tmp.path().join("app.skuza.vodka");
        let base = tmp.path().join("app.tequila.launcher");
        let mut cfg = Config::initial(&vodka);
        cfg.paths.game_dir = theirs.clone();
        cfg.save(&vodka).unwrap();
        let import = || {
            let mut cfg = Config::initial(&base);
            cfg.paths.data_dir = base.join("data");
            cfg.paths.game_dir = ours.clone();
            let options = VodkaImportOptions { saves: false, settings: false, bindings: false, launcher_options: true };
            import_from_vodka(&base, cfg, &vodka, &options).unwrap().config.paths.game_dir
        };
        assert_eq!(import(), ours);
        game(&theirs, &all);
        assert_eq!(import(), theirs);
    }

    #[test]
    fn import_refuses_tequila_own_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let teq_base = tmp.path().join("app.tequila.launcher");
        let teq_data = teq_base.join("data");
        fs::create_dir_all(&teq_data).unwrap();
        let teq_cfg = Config::initial(&teq_base);
        let err = import_from_vodka(
            &teq_base,
            teq_cfg,
            &teq_base,
            &VodkaImportOptions {
                saves: true,
                settings: false,
                bindings: false,
                launcher_options: false,
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("already TEQUILA's own"));
    }

    #[test]
    fn partial_import_only_copies_selected_sections() {
        let tmp = tempfile::tempdir().unwrap();
        let vodka_root = tmp.path().join("app.skuza.vodka");
        let vodka_data = vodka_root.join("data");
        fs::create_dir_all(vodka_data.join(DEFAULT_TITLE).join("saves")).unwrap();
        fs::write(vodka_data.join(DEFAULT_TITLE).join("saves").join("s1.bin"), b"S1").unwrap();
        fs::write(vodka_data.join(DEFAULT_TITLE).join("settings.ini"), b"[picture]\ngamma = 10\n").unwrap();

        let teq_base = tmp.path().join("app.tequila.launcher");
        let teq_data = teq_base.join("data");
        fs::create_dir_all(&teq_data).unwrap();
        let mut teq_cfg = Config::initial(&teq_base);
        teq_cfg.paths.data_dir = teq_data.clone();
        teq_cfg.save(&teq_base).unwrap();

        let report = import_from_vodka(
            &teq_base,
            teq_cfg,
            &vodka_root,
            &VodkaImportOptions {
                saves: false,
                settings: true,
                bindings: false,
                launcher_options: false,
            },
        )
        .unwrap();

        assert_eq!(report.files_copied, 1);
        assert!(teq_data.join(DEFAULT_TITLE).join("settings.ini").is_file());
        assert!(!teq_data.join(DEFAULT_TITLE).join("saves").join("s1.bin").exists());
    }

    #[test]
    fn tequila_portable_import_copies_data_and_mods_without_touching_core_files() {
        let tmp = tempfile::tempdir().unwrap();
        let old_teq = tmp.path().join("tequila-0.7.1");
        let old_data = old_teq.join("data");
        let old_game = tmp.path().join("GameDir");
        fs::create_dir_all(&old_game).unwrap();
        fs::create_dir_all(&old_teq).unwrap();
        fs::write(old_teq.join("tequila-portable.txt"), b"").unwrap();
        fs::write(old_teq.join("tequila.exe"), b"OLD-CORE-EXE").unwrap();
        fs::write(old_teq.join("SDL3.dll"), b"OLD-SDL3").unwrap();
        fs::create_dir_all(old_teq.join("native")).unwrap();
        fs::write(old_teq.join("native").join("tequila_native.dll"), b"OLD-NATIVE-DLL").unwrap();
        fs::create_dir_all(old_teq.join("mods")).unwrap();
        fs::write(old_teq.join("mods").join("trainer.asi"), b"TRAINER").unwrap();
        fs::create_dir_all(old_teq.join("native").join("mods")).unwrap();
        fs::write(old_teq.join("native").join("mods").join("extra.dll"), b"EXTRA").unwrap();
        fs::write(old_teq.join("xinput1_4.dll"), b"VISE-PROXY").unwrap();
        fs::write(old_teq.join("vise_core.dll"), b"VISE-CORE").unwrap();
        fs::write(old_teq.join("vise.ini"), b"[vise]\nenabled=1\n").unwrap();
        fs::create_dir_all(old_teq.join("plugins")).unwrap();
        fs::write(old_teq.join("plugins").join("cool.asi"), b"COOL").unwrap();

        let save_slot = old_data.join(DEFAULT_TITLE).join("saves").join("SARC0001");
        fs::create_dir_all(&save_slot).unwrap();
        fs::write(save_slot.join("save.dat"), b"MY_SAVE").unwrap();
        fs::write(old_data.join(DEFAULT_TITLE).join("settings.ini"), b"[picture]\nhdr = on\n").unwrap();
        fs::write(old_data.join(DEFAULT_TITLE).join("prefs.json"), b"{\"ok\":true}").unwrap();
        fs::write(old_teq.join("bindings.ini"), b"[keys]\njump = Space\n").unwrap();

        let old_cfg = Config {
            paths: Paths {
                game_dir: old_game.clone(),
                larp_exe: old_teq.join("tequila.exe"),
                data_dir: old_data.clone(),
                cache_dir: old_teq.join("cache"),
                bindings: old_teq.join("bindings.ini"),
                shader_replace: old_teq.join("shader-replace"),
            },
            launch: LaunchOptions {
                console: "series-x".into(),
                subrender_workers: 7,
                ..LaunchOptions::default()
            },
            theme: Theme { preset: "obsidian".into(), colors: Default::default() },
            ..Config::default()
        };
        old_cfg.save(&old_teq).unwrap();

        let new_teq = tmp.path().join("tequila-dev");
        let new_data = new_teq.join("data");
        fs::create_dir_all(new_teq.join("mods")).unwrap();
        fs::write(new_teq.join("mods").join("existing.dll"), b"EXISTING").unwrap();
        fs::write(new_teq.join("tequila.exe"), b"NEW-CORE-EXE").unwrap();
        fs::write(new_teq.join("SDL3.dll"), b"NEW-SDL3").unwrap();
        fs::create_dir_all(new_teq.join("native")).unwrap();
        fs::write(new_teq.join("native").join("tequila_native.dll"), b"NEW-NATIVE-DLL").unwrap();
        fs::create_dir_all(&new_data).unwrap();
        let new_cfg = Config {
            paths: Paths {
                game_dir: PathBuf::new(),
                larp_exe: new_teq.join("tequila.exe"),
                data_dir: new_data.clone(),
                cache_dir: new_teq.join("cache"),
                bindings: PathBuf::new(),
                shader_replace: new_teq.join("shader-replace"),
            },
            theme: Theme::default(),
            ..Config::default()
        };
        new_cfg.save(&new_teq).unwrap();

        let preview = inspect_tequila_install(&new_teq, &new_data, Some(&new_teq), None, Some(&old_teq));
        assert!(preview.found);
        assert!(!preview.same_data_dir);
        assert!(!preview.same_install_dir);
        assert_eq!(preview.save_files, 1);
        assert_eq!(preview.mod_files, 6); // trainer.asi, extra.dll, xinput1_4.dll, vise_core.dll, vise.ini, plugins/cool.asi
        assert_eq!(preview.settings_files, 2); // settings.ini + prefs.json
        assert!(preview.has_bindings_ini);
        assert!(preview.has_launcher_config);

        let report = import_from_tequila(
            &new_teq,
            Some(&new_teq),
            new_cfg,
            &old_teq,
            &TequilaImportOptions {
                saves: true,
                mods: true,
                settings: true,
                bindings: true,
                launcher_options: true,
                shaders: false,
            },
        )
        .unwrap();

        assert_eq!(report.files_copied, 10); // 1 save + 6 mod files + 2 settings + 1 bindings
        assert!(report.backup_path.is_dir());
        assert!(report.backup_path.join("mods").join("existing.dll").is_file());
        // Core runtimes untouched!
        assert_eq!(fs::read(new_teq.join("tequila.exe")).unwrap(), b"NEW-CORE-EXE");
        assert_eq!(fs::read(new_teq.join("SDL3.dll")).unwrap(), b"NEW-SDL3");
        assert_eq!(fs::read(new_teq.join("native").join("tequila_native.dll")).unwrap(), b"NEW-NATIVE-DLL");
        // Identity preserved!
        assert_eq!(report.config.paths.larp_exe, new_teq.join("tequila.exe"));
        assert_eq!(report.config.paths.data_dir, new_data);
        assert_eq!(report.config.theme.preset, "sunset");
        assert_eq!(report.config.paths.game_dir, old_game);
        assert_eq!(report.config.launch.console, "series-x");
        // Mods & VISE copied!
        assert_eq!(fs::read(new_teq.join("mods").join("trainer.asi")).unwrap(), b"TRAINER");
        assert_eq!(fs::read(new_teq.join("native").join("mods").join("extra.dll")).unwrap(), b"EXTRA");
        assert_eq!(fs::read(new_teq.join("xinput1_4.dll")).unwrap(), b"VISE-PROXY");
        assert_eq!(fs::read(new_teq.join("vise_core.dll")).unwrap(), b"VISE-CORE");
        assert_eq!(fs::read(new_teq.join("plugins").join("cool.asi")).unwrap(), b"COOL");
        // Source completely untouched!
        assert_eq!(fs::read(old_teq.join("mods").join("trainer.asi")).unwrap(), b"TRAINER");
    }

    #[test]
    fn tequila_import_allows_mods_only_when_sharing_appdata_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let shared_profile = tmp.path().join("app.tequila.launcher");
        let shared_data = shared_profile.join("data");
        fs::create_dir_all(shared_data.join(DEFAULT_TITLE)).unwrap();
        fs::write(shared_data.join(DEFAULT_TITLE).join("settings.ini"), b"ok=1\n").unwrap();

        let old_inst = tmp.path().join("old-install");
        let new_inst = tmp.path().join("new-install");
        fs::create_dir_all(old_inst.join("mods")).unwrap();
        fs::write(old_inst.join("tequila.exe"), b"OLD").unwrap();
        fs::write(old_inst.join("mods").join("hud.asi"), b"HUD").unwrap();
        fs::create_dir_all(&new_inst).unwrap();
        fs::write(new_inst.join("tequila.exe"), b"NEW").unwrap();

        let preview = inspect_tequila_install(&shared_profile, &shared_data, Some(&new_inst), None, Some(&old_inst));
        assert!(preview.found);
        assert!(!preview.same_install_dir);
        assert_eq!(preview.mod_files, 1);

        let mut cfg = Config::initial(&shared_profile);
        cfg.paths.data_dir = shared_data.clone();
        cfg.paths.larp_exe = new_inst.join("tequila.exe");
        let report = import_from_tequila(
            &shared_profile,
            Some(&new_inst),
            cfg,
            &old_inst,
            &TequilaImportOptions {
                saves: false,
                mods: true,
                settings: false,
                bindings: false,
                launcher_options: false,
                shaders: false,
            },
        )
        .unwrap();
        assert_eq!(report.files_copied, 1);
        assert_eq!(fs::read(new_inst.join("mods").join("hud.asi")).unwrap(), b"HUD");
    }

    #[test]
    fn compatible_shaders_detected_and_auto_imported_without_ready_markers() {
        let tmp = tempfile::tempdir().unwrap();
        let old_inst = tmp.path().join("tequila-old");
        let new_inst = tmp.path().join("tequila-dev");
        let old_native = old_inst.join("native");
        let old_pc = old_inst.join("cache").join("pipelines").join("pc");
        fs::create_dir_all(&old_native).unwrap();
        fs::create_dir_all(&old_pc).unwrap();
        fs::write(old_inst.join("tequila.exe"), b"OLD").unwrap();
        fs::create_dir_all(&new_inst).unwrap();
        fs::write(new_inst.join("tequila.exe"), b"NEW").unwrap();

        let pack_bytes = b"HUSTLER2_VALID_PACK_DATA".to_vec();
        fs::write(old_native.join("render.pack"), &pack_bytes).unwrap();
        fs::write(
            old_native.join("render.pack.from"),
            format!("{} nvidia-32 1 {} abcdef\n", crate::native::BUILD, pack_bytes.len()),
        )
        .unwrap();
        fs::write(old_native.join("render.pipelines"), b"VICPSOS1_LIST").unwrap();
        fs::write(old_native.join("render.pipelines.from"), b"12").unwrap();

        let mut head = [0u8; NATIVE_PIPELINE_HEAD_LEN];
        head[..8].copy_from_slice(NATIVE_PIPELINE_CACHE_TAG);
        let mut bin = head.to_vec();
        bin.extend_from_slice(b"BLOB_DATA");
        let mut list = head.to_vec();
        list.extend_from_slice(b"LIST_DATA");
        fs::write(old_pc.join("pipelines.bin"), &bin).unwrap();
        fs::write(old_pc.join("pipelines.list"), &list).unwrap();
        fs::write(old_pc.join("ready-deadbeef.bin"), b"SKIP_ME").unwrap();

        // Wrong build hash is rejected.
        let bad_dir = tmp.path().join("bad-native");
        fs::create_dir_all(&bad_dir).unwrap();
        fs::write(bad_dir.join("render.pack"), &pack_bytes).unwrap();
        fs::write(bad_dir.join("render.pack.from"), format!("deadbeef nvidia-32 1 {}\n", pack_bytes.len())).unwrap();
        assert!(is_compatible_native_pack(&bad_dir).is_none());

        // Interactive preview detects compatible shaders.
        let new_data = new_inst.join("data");
        let new_cache = new_inst.join("cache");
        let preview = inspect_tequila_install(&new_inst, &new_data, Some(&new_inst), Some(&new_cache), Some(&old_inst));
        assert!(preview.has_compatible_shaders);
        assert_eq!(preview.shader_files, 6); // render.pack, .from, render.pipelines, .from, pipelines.bin, pipelines.list
        assert!(preview.shader_summary.contains("Native pack"));
        assert!(preview.shader_summary.contains("Native pipelines"));

        // Auto-import copies from sibling folder and skips ready-*.bin.
        let mut cfg = Config::initial(&new_inst);
        cfg.paths.larp_exe = new_inst.join("tequila.exe");
        cfg.paths.data_dir = new_data;
        cfg.paths.cache_dir = new_cache.clone();
        let report = auto_import_compatible_shaders(&new_inst, Some(&new_inst), &cfg);
        assert!(report.imported);
        assert_eq!(report.files_copied, 6);
        assert!(new_inst.join("native").join("render.pack").is_file());
        assert!(new_cache.join("pipelines").join("pc").join("pipelines.bin").is_file());
        assert!(!new_cache.join("pipelines").join("pc").join("ready-deadbeef.bin").exists());

        // Running again is a no-op once compatible files exist.
        let second = auto_import_compatible_shaders_with_roots(
            &new_inst,
            Some(&new_inst),
            &cfg,
            &[],
            &[],
        );
        assert!(!second.imported);
    }

    #[test]
    fn auto_import_discovers_depth2_and_copies_created_bin() {
        let tmp = tempfile::tempdir().unwrap();
        let nested_old = tmp.path().join("releases").join("tequila-0.7.1");
        let old_native = nested_old.join("native");
        let old_pc = nested_old.join("cache").join("pipelines").join("pc");
        fs::create_dir_all(&old_native).unwrap();
        fs::create_dir_all(&old_pc).unwrap();
        let pack_bytes = b"HUSTLER2_DEPTH2_PACK".to_vec();
        fs::write(old_native.join("render.pack"), &pack_bytes).unwrap();
        let mut head = [0u8; NATIVE_PIPELINE_HEAD_LEN];
        head[..8].copy_from_slice(NATIVE_PIPELINE_CACHE_TAG);
        let mut bin = head.to_vec();
        bin.extend_from_slice(b"BIN");
        let mut list = head.to_vec();
        list.extend_from_slice(b"LIST");
        fs::write(old_pc.join("pipelines.bin"), &bin).unwrap();
        fs::write(old_pc.join("pipelines.list"), &list).unwrap();
        fs::write(old_pc.join("created.bin"), b"CREATED_STATE").unwrap();

        let new_inst = tmp.path().join("tequila-current");
        fs::create_dir_all(&new_inst).unwrap();
        let mut cfg = Config::initial(&new_inst);
        cfg.paths.larp_exe = new_inst.join("tequila.exe");
        cfg.paths.cache_dir = new_inst.join("cache");

        let report = auto_import_compatible_shaders_with_roots(
            &new_inst,
            Some(&new_inst),
            &cfg,
            &[],
            &[],
        );
        assert!(report.imported);
        assert_eq!(report.files_copied, 4); // render.pack (no .from), pipelines.bin, pipelines.list, created.bin
        assert_eq!(
            fs::read(new_inst.join("native").join("render.pack")).unwrap(),
            pack_bytes
        );
        assert_eq!(
            fs::read(new_inst.join("cache").join("pipelines").join("pc").join("created.bin")).unwrap(),
            b"CREATED_STATE"
        );
        assert!(!new_inst.join("native").join("render.pack.part").exists());
        assert!(!new_inst.join("cache").join("pipelines").join("pc").join("created.bin.part").exists());

        // Skip-when-up-to-date check
        let again = auto_import_compatible_shaders_with_roots(
            &new_inst,
            Some(&new_inst),
            &cfg,
            &[],
            &[],
        );
        assert!(!again.imported);
    }

    #[test]
    fn atomic_copy_succeeds_and_cleans_part_on_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src.bin");
        let dst = tmp.path().join("out").join("dst.bin");
        fs::write(&src, b"ATOMIC_CONTENT").unwrap();
        let copied = atomic_copy_file(&src, &dst).unwrap();
        assert_eq!(copied, 14);
        assert_eq!(fs::read(&dst).unwrap(), b"ATOMIC_CONTENT");
        assert!(!tmp.path().join("out").join("dst.bin.part").exists());

        // Failure case: missing source leaves no .part file
        let missing_src = tmp.path().join("does-not-exist.bin");
        let fail_dst = tmp.path().join("out").join("fail.bin");
        assert!(atomic_copy_file(&missing_src, &fail_dst).is_err());
        assert!(!fail_dst.exists());
        assert!(!tmp.path().join("out").join("fail.bin.part").exists());
    }

    #[test]
    fn shader_compatibility_checks_handle_missing_and_invalid_metadata() {
        let tmp = tempfile::tempdir().unwrap();

        // 1. Valid HUSTLER2 pack without .from is accepted.
        let no_from = tmp.path().join("no-from");
        fs::create_dir_all(&no_from).unwrap();
        fs::write(no_from.join("render.pack"), b"HUSTLER2_HAND_PLACED").unwrap();
        let (bytes, files, card_kind) = is_compatible_native_pack_checked(&no_from).unwrap();
        assert_eq!(bytes, 20);
        assert_eq!(files.len(), 1);
        assert!(card_kind.is_none());

        // 2. Pack with bad .from (wrong step version / wrong length / wrong build) is rejected.
        let bad_step = tmp.path().join("bad-step");
        fs::create_dir_all(&bad_step).unwrap();
        fs::write(bad_step.join("render.pack"), b"HUSTLER2_DATA").unwrap();
        fs::write(
            bad_step.join("render.pack.from"),
            format!("{} nvidia-32 9 13\n", crate::native::BUILD),
        )
        .unwrap();
        assert!(is_compatible_native_pack_checked(&bad_step).is_err());

        let bad_len = tmp.path().join("bad-len");
        fs::create_dir_all(&bad_len).unwrap();
        fs::write(bad_len.join("render.pack"), b"HUSTLER2_DATA").unwrap();
        fs::write(
            bad_len.join("render.pack.from"),
            format!("{} amd-64 1 999\n", crate::native::BUILD),
        )
        .unwrap();
        assert!(is_compatible_native_pack_checked(&bad_len).is_err());

        // 3. Pipelines header mismatch is rejected.
        let cache = tmp.path().join("bad-cache");
        let pc = cache.join("pipelines").join("pc");
        fs::create_dir_all(&pc).unwrap();
        let mut h1 = [0u8; NATIVE_PIPELINE_HEAD_LEN];
        h1[..8].copy_from_slice(NATIVE_PIPELINE_CACHE_TAG);
        let mut h2 = h1;
        h2[12] = 1;
        let mut bin = h1.to_vec();
        bin.extend_from_slice(b"B");
        let mut list = h2.to_vec();
        list.extend_from_slice(b"L");
        fs::write(pc.join("pipelines.bin"), &bin).unwrap();
        fs::write(pc.join("pipelines.list"), &list).unwrap();
        let err = is_compatible_native_pipelines_checked(&cache, None).unwrap_err();
        assert!(err.contains("headers do not match"));
    }
}
