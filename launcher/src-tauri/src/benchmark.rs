//! VIrage, the benchmark of a development build: `benchmark\VIrage.asi` beside the launcher. Without that file nothing
//! here does anything, and the Console page shows nothing of it.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

use anyhow::{Context, Result, ensure};

use crate::{Reply, process, reply};

const FOLDER: &str = "benchmark";
const PLUGIN: &str = "VIrage.asi";
/// The results a series leaves, the one that says most first.
const RESULTS: [&str; 2] = ["series_summary.txt", "run_01.txt"];
/// How deep below `results` a series may lie.
const DEPTH: usize = 4;
/// The most characters of a result the Console page shows.
const SNIPPET: usize = 180;

fn exe_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("The launcher's own folder could not be located")?;
    Ok(exe
        .parent()
        .context("The launcher's own folder could not be located")?
        .to_owned())
}

fn available(dir: &Path) -> bool {
    dir.join(FOLDER).join(PLUGIN).is_file()
}

fn results_dir(dir: &Path) -> PathBuf {
    dir.join(FOLDER).join("results")
}

fn make_results_dir(dir: &Path) -> Result<PathBuf> {
    let results = results_dir(dir);
    fs::create_dir_all(&results).with_context(|| format!("Creating {}", results.display()))?;
    Ok(results)
}

/// Makes `child` a benchmark run. `root` is the folder of the game's `tequila.exe`, whose own `mods` folder can turn
/// every mod off.
pub fn prepare(child: &mut Command, root: &Path, native: bool) -> Result<()> {
    prepare_in(child, &exe_dir()?, root, native)
}

fn prepare_in(child: &mut Command, dir: &Path, root: &Path, native: bool) -> Result<()> {
    let folder = dir.join(FOLDER);
    ensure!(
        available(dir),
        "The benchmark is missing: {}",
        folder.join(PLUGIN).display()
    );
    for mods in [&folder, &root.join("mods")] {
        ensure!(
            !larp_modman::is_all_off(mods),
            "The benchmark cannot load while all mods are off: turn mods back on first ({})",
            mods.display()
        );
    }
    let results = make_results_dir(dir)?;
    // Both engines look in this folder before `mods`. Only this child gets it: a normal start never sees the benchmark.
    // Keep job-system hooks active so VIrage measures real game performance rather than disabling our CPU hooks.
    child
        .env("LARP_MODS_DIR", &folder)
        .env("LARP_MODS_KEEP_JOB_HOOKS", "1")
        .env_remove("LARP_NO_MODS")
        .env("VIRAGE_OUTPUT", results)
        .env(
            "VIRAGE_LABEL",
            if native {
                "tequila-0.7-native"
            } else {
                "tequila-0.7-classic"
            },
        );
    Ok(())
}

/// What the benchmark's own exit codes mean.
pub fn explain_exit(code: Option<i32>) -> Option<&'static str> {
    match code? {
        21 => Some(
            "The benchmark run was invalid or canceled: see the Console and the results folder",
        ),
        22 => Some("The benchmark refused this setup: see the Console for what to change"),
        _ => None,
    }
}

/// The newest result below `dir`. Of two written at the same time the summary counts.
fn newest(dir: &Path, depth: usize) -> Option<(SystemTime, usize, PathBuf)> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;
            if kind.is_dir() {
                return depth
                    .checked_sub(1)
                    .and_then(|depth| newest(&entry.path(), depth));
            }
            let name = entry.file_name();
            let rank = RESULTS
                .iter()
                .position(|known| name.eq_ignore_ascii_case(known))?;
            Some((
                entry.metadata().ok()?.modified().ok()?,
                RESULTS.len() - rank,
                entry.path(),
            ))
        })
        .max()
}

/// One line of a result: its lines with frame rates, or its first ones where it has none.
fn snippet(text: &str) -> Option<String> {
    let lines: Vec<String> = text
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| line.chars().any(char::is_alphanumeric))
        .collect();
    let rates: Vec<&String> = lines
        .iter()
        .filter(|line| line.to_ascii_lowercase().contains("fps"))
        .collect();
    let chosen = if rates.is_empty() {
        lines.iter().collect()
    } else {
        rates
    };
    let line = chosen
        .into_iter()
        .take(3)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" · ");
    if line.is_empty() {
        return None;
    }
    if line.chars().count() <= SNIPPET {
        return Some(line);
    }
    Some(line.chars().take(SNIPPET - 1).chain(['…']).collect())
}

fn latest(dir: &Path) -> Option<String> {
    let (_, _, path) = newest(&results_dir(dir), DEPTH)?;
    let text = fs::read(&path)
        .ok()
        .and_then(|bytes| snippet(&String::from_utf8_lossy(&bytes)));
    Some(text.unwrap_or_else(|| path.display().to_string()))
}

#[tauri::command]
pub fn benchmark_available() -> bool {
    exe_dir().is_ok_and(|dir| available(&dir))
}

#[tauri::command]
pub fn open_benchmark_results() -> Reply<()> {
    reply((|| {
        let dir = exe_dir()?;
        ensure!(
            available(&dir),
            "The benchmark is missing: {}",
            dir.join(FOLDER).join(PLUGIN).display()
        );
        let results = make_results_dir(&dir)?;
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg(results)
            .spawn()
            .context("Opening the benchmark results folder")?;
        Ok(())
    })())
}

#[tauri::command]
pub fn latest_benchmark_result() -> Option<String> {
    exe_dir().ok().and_then(|dir| latest(&dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsStr, time::Duration};

    fn with_plugin() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(FOLDER)).unwrap();
        fs::write(dir.path().join(FOLDER).join(PLUGIN), "").unwrap();
        dir
    }

    fn env<'a>(child: &'a Command, key: &str) -> Option<Option<&'a OsStr>> {
        child
            .get_envs()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value)
    }

    #[test]
    fn a_benchmark_start_loads_the_plugin_in_both_engines() {
        for (native, label) in [(true, "tequila-0.7-native"), (false, "tequila-0.7-classic")] {
            let dir = with_plugin();
            let mut child = Command::new("tequila.exe");
            child.env("LARP_NO_MODS", "1");
            prepare_in(&mut child, dir.path(), dir.path(), native).unwrap();
            assert_eq!(
                env(&child, "LARP_MODS_DIR"),
                Some(Some(dir.path().join(FOLDER).as_os_str()))
            );
            assert_eq!(env(&child, "LARP_MODS_KEEP_JOB_HOOKS"), Some(Some(OsStr::new("1"))));
            assert_eq!(env(&child, "LARP_NO_MODS"), Some(None));
            assert_eq!(
                env(&child, "VIRAGE_OUTPUT"),
                Some(Some(results_dir(dir.path()).as_os_str()))
            );
            assert_eq!(env(&child, "VIRAGE_LABEL"), Some(Some(OsStr::new(label))));
            assert!(results_dir(dir.path()).is_dir());
        }
    }

    #[test]
    fn a_missing_plugin_or_mods_turned_off_stop_the_start() {
        let empty = tempfile::tempdir().unwrap();
        let mut child = Command::new("tequila.exe");
        assert!(!available(empty.path()));
        let error = prepare_in(&mut child, empty.path(), empty.path(), true).unwrap_err();
        assert!(error.to_string().contains(PLUGIN));
        assert!(!empty.path().join(FOLDER).exists());

        let dir = with_plugin();
        fs::create_dir(dir.path().join("mods")).unwrap();
        fs::write(dir.path().join("mods").join(larp_modman::OFF_MARKER), "").unwrap();
        let error = prepare_in(&mut child, dir.path(), dir.path(), true).unwrap_err();
        assert!(error.to_string().contains("all mods are off"));
        assert_eq!(child.get_envs().count(), 0);
    }

    #[test]
    fn the_newest_result_is_found_in_the_folders_of_the_series() {
        let dir = with_plugin();
        assert_eq!(latest(dir.path()), None);
        let write = |series: &str, name: &str, text: &str, age: u64| {
            let folder = results_dir(dir.path()).join(series);
            fs::create_dir_all(&folder).unwrap();
            let path = folder.join(name);
            fs::write(&path, text).unwrap();
            let time = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000_000 - age);
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(time)
                .unwrap();
        };
        write("old", "series_summary.txt", "avg 50 fps", 60);
        write("new", "run_01.txt", "one run: 70 fps", 5);
        write("new", "series_summary.txt", "Series\n\n  avg   71 fps\n", 5);
        write("new", "run_01.csv", "newer, but no summary", 0);
        assert_eq!(latest(dir.path()).as_deref(), Some("avg 71 fps"));
    }

    #[test]
    fn a_snippet_is_one_short_line() {
        assert_eq!(snippet("\n----\n  \n"), None);
        assert_eq!(
            snippet("first\n====\nsecond").as_deref(),
            Some("first · second")
        );
        let long = snippet(&"é".repeat(500)).unwrap();
        assert_eq!(long.chars().count(), SNIPPET);
        assert!(long.ends_with('…'));
    }
}
