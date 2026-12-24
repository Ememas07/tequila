//! Native mods: every `.dll` and `.asi` in Tequila's `mods` folder (beside `vodka.exe`, or beside this program), and before it in `LARP_MODS_DIR`,
//! is loaded before the title starts. Ported from Tequila's `apps/larp/src/mods.rs` and Darner's. `LARP_NO_MODS=1` turns it off.
//!
//! The folder is managed with `larp-modman` (`tequila-mods`, the launcher): `load-order.txt` in a mods folder sets the order, the mods in `disabled\`
//! are reported and never loaded, and `all-off.txt` turns mods off.
//!
//! A `winmm.dll` proxy beside `vodka.exe`, one folder up from this program,
//! is loaded by its full path before them ([`load_winmm`]).
//! `LARP_HOST_NAME=<file name>` ([`host_name`]): the main module goes by that
//! name while all of this loads.
//!
//! The `.asi` files beside a plugin host ([`ASI_HOSTS`], ViceHook) are left
//! to that host, which loads them itself once it has loaded; if it fails to
//! load, they are loaded here as without it.
//!
//! (Tequila turns hooks of its own off when a mod is loaded, `LARP_MODS_KEEP_JOB_HOOKS`. There are none of those here.)

use std::collections::HashSet;
use std::path::{Path, PathBuf};

mod host_name;

/// Plugin hosts that load the `.asi` files beside them themselves.
const ASI_HOSTS: &[&str] = &["vicehook.dll"];

/// What happened to one mod file in [`load_folders`].
#[derive(Debug, PartialEq, Eq)]
enum ModEvent {
    /// Loaded.
    Loaded(PathBuf),
    /// `LoadLibraryW` failed with this Windows error.
    Failed(PathBuf, u32),
    /// An `.asi` beside a plugin host that loaded: the host loads it. Loaded
    /// here as well, it would run twice, or fail with error 126 when it sorts
    /// before the host DLL it imports.
    LeftToHost { asi: PathBuf, host: PathBuf },
    /// In `disabled\`: not loaded.
    Disabled(PathBuf),
    /// Mods are off: this marker file exists.
    Off(PathBuf),
    /// The counts, after all of the above; none when there were no mods.
    Summary { loaded: usize, failed: usize, disabled: usize },
}

#[cfg(windows)]
fn load_library(path: &Path) -> Result<(), u32> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut std::ffi::c_void;
        fn GetLastError() -> u32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: a NUL-terminated UTF-16 path; the module stays loaded for the process.
    let handle = unsafe { LoadLibraryW(wide.as_ptr()) };
    if handle.is_null() {
        // SAFETY: plain query of this thread's last error.
        Err(unsafe { GetLastError() })
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn load_library(_path: &Path) -> Result<(), u32> {
    Err(0)
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Loads the mods of `folders` (each one's load order and its `.dll` and
/// `.asi` files, the folders in search order) with `load`, within a folder in
/// load order and then by file name, a file name already seen in an earlier folder skipped, and tells `event` what
/// happened to each. In a folder with a plugin host, the `.asi` files wait
/// for the host's result: left to the host once it has loaded, else loaded
/// after it, as without a host.
fn load_folders(folders: Vec<(Vec<String>, Vec<PathBuf>)>, mut load: impl FnMut(&Path) -> Result<(), u32>, mut event: impl FnMut(ModEvent)) {
    let lower = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase());
    let mut seen: HashSet<String> = HashSet::new();
    let mut load_one = |path: PathBuf, event: &mut dyn FnMut(ModEvent)| -> bool {
        match load(&path) {
            Ok(()) => {
                event(ModEvent::Loaded(path));
                true
            }
            Err(code) => {
                event(ModEvent::Failed(path, code));
                false
            }
        }
    };
    for (order, mut files) in folders {
        larp_modman::apply_order(&order, &mut files);
        let host = files
            .iter()
            .find(|p| lower(p).is_some_and(|n| ASI_HOSTS.contains(&n.as_str()) && !seen.contains(&n)))
            .cloned();
        let mut waiting: Vec<PathBuf> = Vec::new();
        let mut host_loaded = false;
        for path in files {
            let Some(name) = lower(&path) else { continue };
            if !seen.insert(name) {
                continue;
            }
            if host.is_some() && has_ext(&path, "asi") {
                waiting.push(path);
            } else if host.as_ref() == Some(&path) {
                host_loaded = load_one(path, &mut event);
            } else {
                load_one(path, &mut event);
            }
        }
        for asi in waiting {
            match &host {
                Some(host) if host_loaded => event(ModEvent::LeftToHost { asi, host: host.clone() }),
                _ => {
                    load_one(asi, &mut event);
                }
            }
        }
    }
}

/// Loads the mods of the mods folders `dirs` ([`load_folders`]), then reports
/// the disabled ones and the counts. An `all-off.txt` in any of the folders
/// turns all of them off. Folders that are missing or empty report nothing.
fn load_from(dirs: &[PathBuf], load: impl FnMut(&Path) -> Result<(), u32>, mut event: impl FnMut(ModEvent)) {
    if let Some(dir) = dirs.iter().find(|dir| larp_modman::is_all_off(dir)) {
        event(ModEvent::Off(dir.join(larp_modman::OFF_MARKER)));
        return;
    }
    let files_in = |dir: &Path| larp_modman::mod_files(dir).unwrap_or_default();
    let folders = dirs.iter().map(|dir| (larp_modman::read_order(dir), files_in(dir))).collect();
    let (mut loaded, mut failed, mut left, mut disabled) = (0, 0, 0, 0);
    load_folders(folders, load, |e| {
        match e {
            ModEvent::Loaded(_) => loaded += 1,
            ModEvent::Failed(..) => failed += 1,
            ModEvent::LeftToHost { .. } => left += 1,
            _ => {}
        }
        event(e);
    });
    for dir in dirs {
        let mut files = files_in(&dir.join(larp_modman::DISABLED_DIR));
        files.sort();
        for path in files {
            disabled += 1;
            event(ModEvent::Disabled(path));
        }
    }
    if loaded + failed + left + disabled > 0 {
        event(ModEvent::Summary { loaded, failed, disabled });
    }
}

/// What the usual `LoadLibraryW` errors mean for a mod.
fn error_meaning(code: u32) -> Option<&'static str> {
    match code {
        126 => Some("a DLL it depends on was not found"),
        127 => Some("a function it needs is missing from a DLL it depends on"),
        193 => Some("not a valid 64-bit Windows DLL"),
        _ => None,
    }
}

/// The folder of this program's parts beside `vodka.exe`.
const NATIVE: &str = "native";

/// The folder `vodka.exe` is in: the one above `program`, this program's, if that is called [`NATIVE`]; else this program stands where it would.
fn tequilas(program: &Path) -> Option<&Path> {
    if program.file_name().is_some_and(|name| name.eq_ignore_ascii_case(NATIVE)) { program.parent() } else { Some(program) }
}

/// The folders mods are read from, in order, each once: `named` (`LARP_MODS_DIR`); `mods` beside `vodka.exe`; and `mods` beside this program, whose
/// folder is `program`.
fn dirs_of(named: Option<PathBuf>, program: Option<&Path>) -> Vec<PathBuf> {
    let beside = [program.and_then(tequilas), program].into_iter().flatten().map(|dir| dir.join("mods"));
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in named.into_iter().chain(beside) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// Loads a `winmm.dll` that lies beside `vodka.exe`, if this program runs from the folder below it. (One beside this program is Windows' to load.)
fn load_winmm(program: &Path) {
    let Some(proxy) = tequilas(program).filter(|&dir| dir != program).map(|dir| dir.join("winmm.dll")) else { return };
    if !proxy.is_file() || program.join("winmm.dll").is_file() {
        return;
    }
    match load_library(&proxy) {
        Ok(()) => tracing::info!(path = %proxy.display(), "mods: the winmm.dll beside vodka.exe is loaded"),
        Err(code) => tracing::warn!(path = %proxy.display(), error = code, "mods: the winmm.dll beside vodka.exe did not load"),
    }
}

/// Loads a `winmm.dll` proxy, then the `.dll` and `.asi` mods ([`dirs_of`], [`load_folders`]), the mods unless `LARP_NO_MODS=1`.
pub fn load_mods() {
    let program = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned()));
    let folder = |variable: &str| std::env::var_os(variable).filter(|value| !value.is_empty()).map(PathBuf::from);
    let _name = host_name::apply();
    if let Some(program) = &program {
        load_winmm(program);
    }
    if larp_modman::env_off() {
        tracing::info!("mods: off (LARP_NO_MODS=1)");
        return;
    }
    let dirs = dirs_of(folder("LARP_MODS_DIR"), program.as_deref());
    let there: Vec<String> = dirs.iter().filter(|dir| dir.is_dir()).map(|dir| dir.display().to_string()).collect();
    tracing::info!("mods: folders read: {}", if there.is_empty() { "none is there".to_owned() } else { there.join(", ") });
    load_from(&dirs, load_library, |event| {
        if let ModEvent::Loaded(path) = &event
            && path.file_name().is_some_and(|name| tequila_input::DUALSENSE_MOD.iter().any(|known| name.eq_ignore_ascii_case(known)))
        {
            tequila_input::defer_haptics_to_mod();
        }
        report(event);
    });
}

/// Logs one mod event.
fn report(event: ModEvent) {
    match event {
        ModEvent::Loaded(dll) => {
            let name = file_stem(&dll);
            tracing::info!(mod_name = %name, path = %dll.display(), "mod loaded");
        }
        ModEvent::Failed(dll, code) => {
            let name = file_stem(&dll);
            let meaning = error_meaning(code).unwrap_or("Windows says no more");
            tracing::warn!(mod_name = %name, path = %dll.display(), error = code, "mod failed to load: {meaning}");
        }
        ModEvent::LeftToHost { asi, host } => {
            let name = file_stem(&asi);
            tracing::info!(mod_name = %name, path = %asi.display(), host = %host.display(), "mod left to its plugin host");
        }
        ModEvent::Disabled(dll) => {
            let name = file_stem(&dll);
            tracing::info!(mod_name = %name, path = %dll.display(), "mod skipped (disabled)");
        }
        ModEvent::Off(marker) => {
            tracing::info!(marker = %marker.display(), "mods: off");
        }
        ModEvent::Summary { loaded, failed, disabled } => {
            tracing::info!(loaded, failed, disabled, "mods summary");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ModEvent, dirs_of, error_meaning, load_folders, load_from};
    use std::path::{Path, PathBuf};

    #[test]
    fn the_folders_are_tequilas_wherever_this_program_lies() {
        let below = dirs_of(None, Some(Path::new("root/bin/native")));
        assert_eq!(below, ["root/bin/mods", "root/bin/native/mods"].map(PathBuf::from));
        // Where `vodka.exe` would be: beside it is its own, once.
        let beside = dirs_of(Some("mine".into()), Some(Path::new("root/bin")));
        assert_eq!(beside, ["mine", "root/bin/mods"].map(PathBuf::from));
        assert!(dirs_of(None, None).is_empty());
    }

    fn run(folders: Vec<Vec<&str>>, fail: &[&str]) -> Vec<ModEvent> {
        let folders = folders.into_iter().map(|f| (Vec::new(), f.into_iter().map(PathBuf::from).collect())).collect();
        let mut events = Vec::new();
        load_folders(
            folders,
            |p| if fail.iter().any(|f| p.ends_with(f)) { Err(126) } else { Ok(()) },
            |e| events.push(e),
        );
        events
    }

    #[test]
    fn loads_dlls_and_asis_and_skips_duplicate_names() {
        let events = run(vec![vec!["a/menu.dll", "a/trainer.asi"], vec!["b/MENU.dll", "b/other.dll"]], &[]);
        assert_eq!(
            events,
            vec![
                ModEvent::Loaded("a/menu.dll".into()),
                ModEvent::Loaded("a/trainer.asi".into()),
                ModEvent::Loaded("b/other.dll".into()),
            ]
        );
    }

    #[test]
    fn asis_beside_vicehook_are_left_to_it_unless_it_fails() {
        let events = run(vec![vec!["m/x.asi", "m/ViceHook.dll"]], &[]);
        assert_eq!(
            events,
            vec![
                ModEvent::Loaded("m/ViceHook.dll".into()),
                ModEvent::LeftToHost { asi: "m/x.asi".into(), host: "m/ViceHook.dll".into() },
            ]
        );
        let events = run(vec![vec!["m/x.asi", "m/ViceHook.dll"]], &["ViceHook.dll"]);
        assert_eq!(
            events,
            vec![ModEvent::Failed("m/ViceHook.dll".into(), 126), ModEvent::Loaded("m/x.asi".into())]
        );
    }

    /// A temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("tequila-mods-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn from(dirs: &[&Path], fail: &[&str]) -> Vec<ModEvent> {
        let dirs: Vec<PathBuf> = dirs.iter().map(|d| d.to_path_buf()).collect();
        let mut events = Vec::new();
        load_from(&dirs, |p| if fail.iter().any(|f| p.ends_with(f)) { Err(193) } else { Ok(()) }, |e| events.push(e));
        events
    }

    #[test]
    fn a_missing_or_empty_mods_folder_reports_nothing() {
        let temp = Temp::new("empty");
        assert_eq!(from(&[&temp.0.join("mods")], &[]), vec![]);
        temp.write("mods/readme.txt", "");
        temp.write("mods/load-order.txt", "gone.dll\n");
        std::fs::create_dir_all(temp.0.join("mods/disabled")).unwrap();
        assert_eq!(from(&[&temp.0.join("mods")], &[]), vec![]);
    }

    #[test]
    fn follows_the_load_order_skips_disabled_and_counts() {
        let temp = Temp::new("order");
        let a = temp.write("mods/a.dll", "");
        let b = temp.write("mods/b.asi", "");
        let c = temp.write("mods/c.dll", "");
        let off = temp.write("mods/disabled/d.dll", "");
        temp.write("mods/removed/e.dll", "");
        temp.write("mods/load-order.txt", "# first\r\n\r\nC.DLL\r\nunknown.dll\r\nd.dll\r\nc.dll\r\n");
        assert_eq!(
            from(&[&temp.0.join("mods")], &["a.dll"]),
            vec![
                ModEvent::Loaded(c),
                ModEvent::Failed(a, 193),
                ModEvent::Loaded(b),
                ModEvent::Disabled(off),
                ModEvent::Summary { loaded: 2, failed: 1, disabled: 1 },
            ]
        );
    }

    #[test]
    fn the_off_marker_of_any_folder_turns_every_folder_off() {
        let temp = Temp::new("off");
        temp.write("one/a.dll", "");
        temp.write("two/b.dll", "");
        let marker = temp.write("two/all-off.txt", "");
        assert_eq!(from(&[&temp.0.join("one"), &temp.0.join("two")], &[]), vec![ModEvent::Off(marker)]);
    }

    #[test]
    fn names_the_usual_load_errors() {
        for code in [126, 127, 193] {
            assert!(error_meaning(code).is_some());
        }
        assert_eq!(error_meaning(5), None);
    }
}
