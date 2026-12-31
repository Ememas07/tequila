//! The flicker test: the native version plays the scene `native/docs/scenes/flicker-test.txt` (a fixed camera at
//! sunny noon, `native/docs/FLICKER_BENCHMARK.md`) on a copy of the player's data, and writes its pictures and
//! `summary.json` into a new folder for every run. It has nothing to do with the benchmark of `benchmark.rs`.

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use crate::{Reply, players, process, reply, saves};

const SCENE: &str = include_str!("../../../native/docs/scenes/flicker-test.txt");
const FOLDER: &str = "benchmark";
const RUNS: &str = "flicker-tests";
const SUMMARY: &str = "summary.json";
/// The game's autosave.
const AUTOSAVE: &str = "SARC0015";
/// Far more than a scene or a summary of one has.
const MOST_BYTES: u64 = 4 * 1024 * 1024;

/// What was asked for.
pub struct Request {
    /// A scene file of the player's own; `None`: the built-in one.
    pub scene: Option<PathBuf>,
}

/// One run, ready to start. All its paths lie in its own folder.
pub struct Run {
    pub data: PathBuf,
    pub scene: PathBuf,
    pub out: PathBuf,
}

fn runs_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("The launcher's own folder could not be located")?;
    let dir = exe.parent().context("The launcher's own folder could not be located")?;
    Ok(dir.join(FOLDER).join(RUNS))
}

/// Makes the folder of a new run, with its scene and its copy of `data_dir`.
pub fn prepare(request: &Request, data_dir: &Path) -> Result<Run> {
    prepare_in(&runs_dir()?, &stamp(), request, data_dir)
}

fn prepare_in(runs: &Path, stamp: &str, request: &Request, data_dir: &Path) -> Result<Run> {
    // All that can be refused is refused before a folder is made.
    let scene = match &request.scene {
        Some(path) => read_small(path).with_context(|| format!("Reading the scene file {}", path.display()))?,
        None => SCENE.as_bytes().to_vec(),
    };
    let title = data_dir.join(saves::TITLE);
    ensure!(
        title.join("saves").is_dir(),
        "The flicker test needs a saved game, and there is none in {}: play once first",
        title.display()
    );
    fs::create_dir_all(runs).with_context(|| format!("Creating {}", runs.display()))?;
    let mut out = runs.join(stamp);
    let mut n = 1;
    loop {
        match fs::create_dir(&out) {
            Ok(()) => break,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && n < 100 => n += 1,
            Err(error) => return Err(error).with_context(|| format!("Creating {}", out.display())),
        }
        out = runs.join(format!("{stamp}-{n:02}"));
    }
    let run = Run {
        data: out.join("data"),
        scene: out.join("scene.txt"),
        out,
    };
    let filled = fs::write(&run.scene, scene)
        .context("Writing the scene file")
        .and_then(|()| copy_data(&title, &run.data.join(saves::TITLE)));
    if let Err(error) = filled {
        // (The folder was made just now and holds nothing but copies.)
        let _ = fs::remove_dir_all(&run.out);
        return Err(error);
    }
    Ok(run)
}

fn read_small(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::metadata(path)?;
    ensure!(meta.is_file() && meta.len() <= MOST_BYTES, "Not a scene file");
    Ok(fs::read(path)?)
}

/// What of the title's data folder the game has no use for in a test: pictures, leftovers, the launcher's own backups
/// of saves, and the other player profiles.
fn left_out(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(name.as_str(), "screenshots" | "temp" | "logs" | "playing" | "profiles" | "profiles.txt")
        || name.starts_with("saves-backup-")
        || name.starts_with(".saves-import-staging-")
}

fn is_slot(name: &str, slot: &str) -> bool {
    name.split('~').next().is_some_and(|n| n.eq_ignore_ascii_case(slot))
}

/// Copies `from` to `to`, only reading `from`. Where a folder of save containers has the autosave, its other story
/// slots are not copied, so that the autosave is what the game loads.
fn copy_data(from: &Path, to: &Path) -> Result<()> {
    let mut pending = vec![(from.to_owned(), to.to_owned(), true)];
    while let Some((from, to, top)) = pending.pop() {
        fs::create_dir_all(&to).with_context(|| format!("Creating {}", to.display()))?;
        let entries = fs::read_dir(&from)
            .and_then(Iterator::collect::<io::Result<Vec<_>>>)
            .with_context(|| format!("Reading {}", from.display()))?;
        let autosave = entries.iter().any(|e| is_slot(&e.file_name().to_string_lossy(), AUTOSAVE));
        for entry in entries {
            let name = entry.file_name();
            let text = name.to_string_lossy();
            let story = text.get(..4).is_some_and(|start| start.eq_ignore_ascii_case("SARC"));
            if (top && left_out(&text)) || (autosave && story && !is_slot(&text, AUTOSAVE)) {
                continue;
            }
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            // A link could lead the game back into the real saves.
            ensure!(!saves::linked(&meta), "Cannot copy a linked entry at {}", path.display());
            if meta.is_dir() {
                pending.push((path, to.join(&name), false));
            } else {
                fs::copy(&path, to.join(&name)).with_context(|| format!("Copying {}", path.display()))?;
            }
        }
    }
    Ok(())
}

/// Makes `child` this run, whatever the launcher's surroundings or the Debug tab say.
pub fn apply(child: &mut Command, run: &Run) {
    child
        .env("LARP_DATA_DIR", &run.data)
        .env("LARP_SCENE", &run.scene)
        .env("LARP_SCENE_SHOTS", &run.out)
        .env("LARP_SCENE_END", "quit")
        // The copy has the first profile only, and nobody is to be asked who plays.
        .env(players::VARIABLE, players::FIRST)
        .env_remove("LARP_BENCHMARK")
        .env_remove("LARP_BENCHMARK_BACK");
}

fn stamp() -> String {
    #[cfg(windows)]
    {
        // SAFETY: GetLocalTime returns the current time by value.
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        )
    }
    #[cfg(not(windows))]
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .to_string()
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Stop {
    name: String,
    /// `passed`, `failed`, `running` or `not_run`.
    status: String,
    error: Option<String>,
    unfocused: bool,
    shots: Vec<PathBuf>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Summary {
    /// The run's folder name.
    run: String,
    /// `completed`, `failed`, `incomplete`, or `missing` where there is no readable `summary.json`.
    outcome: String,
    error: Option<String>,
    stops: Vec<Stop>,
}

fn summary(out: &Path) -> Summary {
    let run = out.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let json: Option<serde_json::Value> = read_small(&out.join(SUMMARY))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let Some(json) = json else {
        return Summary { run, outcome: "missing".into(), error: None, stops: Vec::new() };
    };
    let text = |value: &serde_json::Value| value.as_str().map(str::to_owned);
    let list = |value: &serde_json::Value| value.as_array().cloned().unwrap_or_default();
    let stops = list(&json["stops"])
        .iter()
        .map(|stop| Stop {
            name: text(&stop["name"]).unwrap_or_default(),
            status: text(&stop["status"]).unwrap_or_default(),
            error: text(&stop["error"]),
            unfocused: list(&stop["measures"]).iter().any(|m| m["unfocused"] == true),
            shots: list(&stop["shots"]).iter().filter_map(text).map(|shot| out.join(shot)).collect(),
        })
        .collect();
    Summary {
        run,
        // Only a run that says it was completed is a good one.
        outcome: text(&json["outcome"]).unwrap_or_else(|| "incomplete".into()),
        error: text(&json["error"]),
        stops,
    }
}

/// The folder of the newest run: their names are their times.
fn latest_dir(runs: &Path) -> Option<PathBuf> {
    fs::read_dir(runs)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .max_by_key(|path| path.file_name().map(|name| name.to_os_string()))
}

#[tauri::command]
pub fn latest_flicker_test() -> Option<Summary> {
    latest_dir(&runs_dir().ok()?).map(|out| summary(&out))
}

#[tauri::command]
pub fn open_flicker_test_folder() -> Reply<()> {
    reply((|| {
        let runs = runs_dir()?;
        let dir = match latest_dir(&runs) {
            Some(latest) => latest,
            None => {
                fs::create_dir_all(&runs).with_context(|| format!("Creating {}", runs.display()))?;
                runs
            }
        };
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg(dir)
            .spawn()
            .context("Opening the flicker test folder")?;
        Ok(())
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, ffi::OsStr};

    const BUILT_IN: Request = Request { scene: None };

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Every file below `root` with its text.
    fn files(root: &Path) -> BTreeMap<String, String> {
        let mut found = BTreeMap::new();
        let mut pending = vec![root.to_owned()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let name = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                    found.insert(name, fs::read_to_string(path).unwrap());
                }
            }
        }
        found
    }

    fn data_with(slots: &[&str]) -> tempfile::TempDir {
        let data = tempfile::tempdir().unwrap();
        let title = data.path().join(saves::TITLE);
        write(&title.join("settings.ini"), "a=1");
        write(&title.join("screenshots/one.png"), "picture");
        write(&title.join("saves-backup-1/x"), "backup");
        write(&title.join("profiles.txt"), "main\t0\tMe\np2\t1\tYou\n");
        for slot in slots {
            write(&title.join(format!("saves/1/s/{slot}~ab/v1/blob")), slot);
        }
        write(&title.join("saves/1/s/Player~cd/v1/blob"), "player");
        data
    }

    #[test]
    fn the_copy_takes_the_autosave_and_leaves_the_source_as_it_was() {
        let data = data_with(&["SARC0000", "SARC0015"]);
        let before = files(data.path());
        let runs = tempfile::tempdir().unwrap();
        let run = prepare_in(runs.path(), "20250101-120000", &BUILT_IN, data.path()).unwrap();
        assert_eq!(files(data.path()), before);
        let copied: Vec<String> = files(&run.data).into_keys().collect();
        let t = saves::TITLE;
        assert_eq!(
            copied,
            [
                format!("{t}/saves/1/s/Player~cd/v1/blob"),
                format!("{t}/saves/1/s/SARC0015~ab/v1/blob"),
                format!("{t}/settings.ini"),
            ]
        );
        // Writing into the copy changes nothing of the player's.
        fs::write(run.data.join(t).join("settings.ini"), "a=2").unwrap();
        assert_eq!(files(data.path()), before);
        assert_eq!(fs::read_to_string(&run.scene).unwrap(), SCENE);
        assert_eq!(run.out, runs.path().join("20250101-120000"));

        let second = prepare_in(runs.path(), "20250101-120000", &BUILT_IN, data.path()).unwrap();
        assert_eq!(second.out, runs.path().join("20250101-120000-02"));
        assert_eq!(latest_dir(runs.path()), Some(second.out));
    }

    #[test]
    fn without_an_autosave_all_saves_are_copied_and_without_saves_nothing_is_made() {
        let data = data_with(&["SARC0000", "SARC0001"]);
        let runs = tempfile::tempdir().unwrap();
        let run = prepare_in(runs.path(), "a", &BUILT_IN, data.path()).unwrap();
        let saved = |root: &Path| files(&root.join(saves::TITLE).join("saves"));
        assert_eq!(saved(&run.data), saved(data.path()));

        let empty = tempfile::tempdir().unwrap();
        let none = runs.path().join("none");
        assert!(prepare_in(&none, "a", &BUILT_IN, empty.path()).is_err());
        let missing = Request { scene: Some(empty.path().join("no.txt")) };
        assert!(prepare_in(&none, "a", &missing, data.path()).is_err());
        assert!(!none.exists());
    }

    #[test]
    fn a_scene_file_of_ones_own_is_the_one_run() {
        let data = data_with(&["SARC0015"]);
        let runs = tempfile::tempdir().unwrap();
        let own = runs.path().join("own.txt");
        fs::write(&own, "benchmark mine\n").unwrap();
        let run = prepare_in(&runs.path().join("r"), "a", &Request { scene: Some(own) }, data.path()).unwrap();
        assert_eq!(fs::read_to_string(run.scene).unwrap(), "benchmark mine\n");
    }

    #[test]
    fn the_start_runs_the_scene_and_never_the_benchmark() {
        let run = Run { data: "d".into(), scene: "s".into(), out: "o".into() };
        let mut child = Command::new("tequila.exe");
        child
            .env("LARP_BENCHMARK", "ready")
            .env("LARP_DATA_DIR", "real")
            .env("LARP_SCENE_END", "stay");
        apply(&mut child, &run);
        let env: BTreeMap<_, _> = child.get_envs().collect();
        let get = |key: &str| env.get(OsStr::new(key)).copied();
        assert_eq!(get("LARP_BENCHMARK"), Some(None), "removed, inherited or not");
        assert_eq!(get("LARP_BENCHMARK_BACK"), Some(None));
        for (key, value) in [
            ("LARP_DATA_DIR", "d"),
            ("LARP_SCENE", "s"),
            ("LARP_SCENE_SHOTS", "o"),
            ("LARP_SCENE_END", "quit"),
            ("LARP_PROFILE", "main"),
        ] {
            assert_eq!(get(key), Some(Some(OsStr::new(value))), "{key}");
        }
    }

    fn summary_of(text: Option<&str>) -> Summary {
        let out = tempfile::tempdir().unwrap();
        if let Some(text) = text {
            fs::write(out.path().join(SUMMARY), text).unwrap();
        }
        let mut read = summary(out.path());
        for stop in &mut read.stops {
            for shot in &mut stop.shots {
                *shot = shot.strip_prefix(out.path()).unwrap().to_owned();
            }
        }
        read
    }

    #[test]
    fn a_passed_summary_is_read() {
        let read = summary_of(Some(
            r#"{"outcome":"completed","error":null,"stops":[{"name":"north","status":"passed","error":null,
            "shots":["north-a.png"],"measures":[{"unfocused":false}]}]}"#,
        ));
        assert_eq!(read.outcome, "completed");
        assert_eq!(
            read.stops,
            [Stop { name: "north".into(), status: "passed".into(), error: None, unfocused: false, shots: vec!["north-a.png".into()] }]
        );
    }

    #[test]
    fn a_failed_summary_names_the_reason_and_the_lost_focus() {
        let read = summary_of(Some(
            r#"{"outcome":"failed","stops":[{"name":"north","status":"failed","error":"no present progress",
            "shots":[],"measures":[{"unfocused":false},{"unfocused":true}]}]}"#,
        ));
        assert_eq!(read.outcome, "failed");
        assert_eq!(read.stops[0].error.as_deref(), Some("no present progress"));
        assert!(read.stops[0].unfocused);
    }

    #[test]
    fn an_unfinished_or_missing_summary_is_never_a_good_one() {
        let read = summary_of(Some(r#"{"outcome":"incomplete","stops":[{"name":"south","status":"not_run"}]}"#));
        assert_eq!((read.outcome.as_str(), read.stops[0].status.as_str()), ("incomplete", "not_run"));
        assert_eq!(summary_of(Some("{}")).outcome, "incomplete");
        assert_eq!(summary_of(Some("{\"outcome\":")).outcome, "missing");
        assert_eq!(summary_of(None).outcome, "missing");
    }
}
