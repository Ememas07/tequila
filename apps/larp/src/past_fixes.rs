// SPDX-License-Identifier: GPL-3.0-or-later
//! Fixes of players' bugs that a merge or a new feature must not take out again.
//!
//! Each has tests of its own for what it does. Those still pass when the one line that switches it on is lost, or when a switch that was turned off for a
//! bug comes back on. That is what is looked at here, in both versions:
//!
//! - [`SWITCHED_ON`]: fixes by name, so that a lost one says what players will see again. A new fix gets a line here.
//! - Every switch the launcher knows is still read by the version it is for. A new fix with a switch is in this by itself.
//! - `past_fixes.txt`: every call by which the versions start their fixes, and whether a switch is on or off by itself. A line that is gone or
//!   turned round on purpose: run these tests once with `TEQUILA_PAST_FIXES=write`, and the list is written anew.
//!
//! None of it says that a fix does its work: that is for its own tests, and for a look at the game.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn text(path: &str) -> String {
    let path = root().join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The lines of a file that are run: no notes, and nothing behind its first tests.
fn run_lines(path: &str) -> String {
    let all = text(path).replace("\r\n", "\n");
    let all = all.split("\n#[cfg(test)]\nmod tests {").next().unwrap_or_default().to_owned();
    all.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

const CLASSIC: &str = "apps/larp/src/run.rs";
const ENGINE: &str = "native/crates/tequila-pc/src/engine/mod.rs";

/// What was wrong, where it is put right, and the call that does it.
const SWITCHED_ON: &[(&str, &str, &str)] = &[
    ("saves fail at a high frame rate", CLASSIC, "crate::buffer_deadline::install("),
    ("saves fail at a high frame rate", ENGINE, "buffer_deadline::install("),
    ("waves are too fast at a high frame rate", CLASSIC, "crate::water_step::install("),
    ("waves are too fast at a high frame rate", ENGINE, "water_step::install("),
    ("street lamps do not light the road from afar", CLASSIC, "crate::street_lamps::install("),
    ("street lamps do not light the road from afar", ENGINE, "street_lamps::install("),
    ("dots in leaves, hair and shadows", "apps/larp/src/hooks.rs", "crate::long_noise::hand_over("),
    ("dots in leaves, hair and shadows", "native/crates/tequila-pc/src/render/buffers.rs", "long_noise::hand_over("),
    ("trees above the game's quality vanish", CLASSIC, "crate::tree_quality::install("),
    ("trees above the game's quality vanish", ENGINE, "tree_quality::install("),
    ("mirrored leaves are solid", CLASSIC, "larp_rays::install("),
    ("mirrored leaves are solid", CLASSIC, "larp_rays::frame("),
    ("mirrored leaves are solid", ENGINE, "larp_rays::install("),
    ("mirrored leaves are solid", "native/crates/tequila-pc/src/engine/jobs.rs", "larp_rays::frame("),
    ("Impulse VI and Tequila both drive the triggers", "crates/larp-hle/src/modules/gameinput/impulse.rs", "impulse_vi.asi"),
    ("glass under water has stripes", "crates/larp-shader/src/emit/shader.rs", "bitcode::Module::water_rule"),
    ("lit windows flicker", "crates/larp-shader/src/emit/shader.rs", "bitcode::Module::window_rule"),
    ("mirrored leaves are solid", "crates/larp-shader/src/emit/shader.rs", "bitcode::Module::holes_rule"),
    ("rain is a broken line of dots", "crates/larp-shader/src/emit/shader.rs", "bitcode::Module::rain_width_rule"),
    ("rain is a broken line of dots", "crates/larp-shader/src/emit/shader.rs", "bitcode::Module::rain_fade_rule"),
    ("Xbox triggers do not vibrate", "crates/larp-hle/src/modules/gameinput.rs", "impulse::start("),
    ("Xbox triggers do not vibrate", "native/crates/tequila-input/src/lib.rs", "impulse::start("),
    ("DualSense haptics buzz over Bluetooth", "crates/larp-hle/src/modules/gameinput/haptics.rs", "soft_limit(frame[0] * gain)"),
    ("DualSense haptics buzz over Bluetooth", "native/crates/tequila-input/src/haptics.rs", "soft_limit(frame[0] * gain)"),
    ("a DualSense over Bluetooth costs a lot of CPU", "crates/larp-hle/src/modules/gameinput/haptics.rs", "rest_until(next, "),
    ("a DualSense over Bluetooth costs a lot of CPU", "native/crates/tequila-input/src/haptics.rs", "rest_until(next, "),
    ("no keys for an aircraft's throttle and brake", "crates/larp-hle/src/modules/gameinput/mnk.rs", "key: \"AircraftThrottle\""),
    ("no keys for an aircraft's throttle and brake", "native/crates/tequila-input/src/mnk.rs", "key: \"AircraftThrottle\""),
    ("freezes with less than 20 GB of memory", "native/crates/tequila-pc/src/render/start.rs", ".compute_stays(super::pipelines::compute_stays_asked())"),
    ("VISE turns the CPU job hooks off", "native/crates/tequila-pc/src/mods.rs", "job_code::Before::read("),
    ("new places stutter: likely shaders are not loaded ahead", "crates/larp-gpu/src/pipeline/make.rs", "super::kin::created("),
    ("new places stutter: likely shaders are not loaded ahead", "native/crates/tequila-pc/src/render/start.rs", "super::kin::wanted()"),
];

#[test]
fn every_past_fix_is_still_switched_on() {
    let lost: Vec<_> = SWITCHED_ON.iter().filter(|(_, file, call)| !run_lines(file).contains(call)).collect();
    assert!(lost.is_empty(), "these fixes are no longer switched on: {lost:#?}");
}

/// Where the versions start their fixes.
const STARTS: [&str; 6] = [CLASSIC, "apps/larp/src/hooks.rs", ENGINE, "native/crates/tequila-pc/src/engine/jobs.rs", "native/crates/tequila-pc/src/start.rs",
    "native/crates/tequila-pc/src/system/ending.rs"];
const LIST: &str = "apps/larp/src/past_fixes.txt";

/// The functions of modules that lines call: `crate::water_step::install`.
fn calls(lines: &str) -> BTreeSet<String> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == ':';
    let mut found = BTreeSet::new();
    for (end, _) in lines.match_indices('(') {
        let start = lines[..end].rfind(|c| !word(c)).map_or(0, |at| at + 1);
        let call = &lines[start..end];
        let outside = ["std::", "tracing::", "core::", "anyhow::"].iter().any(|own| call.starts_with(own));
        if call.contains("::") && !call.starts_with(':') && !outside && !call.contains(|c: char| c.is_ascii_uppercase()) {
            found.insert(call.to_owned());
        }
    }
    found
}

/// By what a switch is read, where that alone says if it is on by itself. `before` ends and `after` begins at its quoted name.
fn by_itself(before: &str, after: &str) -> Option<&'static str> {
    let call = before.strip_suffix('(')?;
    let start = call.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':')).map_or(0, |at| at + 1);
    let (not, path) = (call[..start].ends_with('!'), &call[start..]);
    let on = match path.rsplit("::").next()? {
        "env_switch_on" | "enabled_by_default" | "by_default" | "optimization" => true,
        "opt_flag" => false,
        "var" if after.starts_with(").is_ok_and(") => return Some(if not { "on" } else { "off" }),
        "var" if after.starts_with(").map_or(true") => return Some("on"),
        "var" if after.starts_with(").map_or(false") => return Some("off"),
        _ => return None,
    };
    Some(if on { "on" } else { "off" })
}

/// What the source says of the switches: which are read in Classic's own part, in Native's and in what they share, and what each is by itself.
#[derive(Default)]
struct Switches {
    read: BTreeMap<&'static str, BTreeSet<String>>,
    alone: BTreeMap<(&'static str, String), BTreeSet<&'static str>>,
}

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap()) {
        let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
        if entry.file_type().unwrap().is_dir() {
            if !["target", "tests", "examples", "benches"].contains(&&*name) {
                sources(&path, found);
            }
        } else if name.ends_with(".rs") && !name.ends_with("tests.rs") && name != "past_fixes.rs" {
            found.push(path);
        }
    }
}

fn switches() -> Switches {
    let mut all = Switches::default();
    for (part, folder) in [("classic", "apps"), ("shared", "crates"), ("native", "native")] {
        let mut files = Vec::new();
        sources(&root().join(folder), &mut files);
        for file in files {
            let path = file.strip_prefix(root().join(folder)).unwrap().to_string_lossy().replace('\\', "/");
            let part = if part == "shared" && ["larp-gpu/", "larp-hle/"].iter().any(|own| path.starts_with(own)) { "classic" } else { part };
            let lines = run_lines(&format!("{folder}/{path}"));
            for start in ["\"LARP_", "\"TEQUILA_"] {
                for (at, _) in lines.match_indices(start) {
                    let name = &lines[at + 1..];
                    let Some(end) = name.find('"') else { continue };
                    let (name, after) = (&name[..end], &name[end + 1..]);
                    all.read.entry(part).or_default().insert(name.to_owned());
                    if let Some(is) = by_itself(&lines[..at], after) {
                        all.alone.entry((part, name.to_owned())).or_default().insert(is);
                    }
                }
            }
        }
    }
    all
}

/// The launcher's list is made from the source, so a switch is in it once its fix is. If the fix goes, its switch is read by nothing.
#[test]
fn every_switch_of_the_launcher_still_does_something() {
    let all = switches();
    let read = |part: &str, name: &str| [part, "shared"].iter().any(|p| all.read.get(p).is_some_and(|names| names.contains(name)));
    let list = text("launcher/src/debug-variables.json");
    // (`scripts/debug-variables.py` writes one to a line.)
    let field = |line: &'static str, of: &str| line.split_once(&format!("\"{of}\": \"")).and_then(|(_, rest)| rest.split('"').next());
    let list: &'static str = list.leak();
    let known: Vec<_> = list.lines().filter_map(|line| Some((field(line, "name")?, field(line, "in")?))).collect();
    assert!(known.len() > 1000, "the launcher's list has only {} switches", known.len());
    let mut lost = Vec::new();
    for (name, of) in known {
        lost.extend(["classic", "native"].into_iter().filter(|part| of.contains(part) && !read(part, name)).map(|part| format!("{name} in {part}")));
    }
    assert!(lost.is_empty(), "nothing reads these any more, so what they switch is gone: {lost:#?}");
}

#[test]
fn what_starts_by_itself_still_does() {
    let mut now: BTreeSet<String> = STARTS.iter().flat_map(|file| calls(&run_lines(file)).into_iter().map(move |call| format!("start {file} {call}"))).collect();
    let alone = switches().alone;
    // (One that is read both ways says nothing.)
    now.extend(alone.iter().filter(|(_, is)| is.len() == 1).map(|((part, name), is)| format!("{} {part} {name}", is.first().unwrap())));
    if std::env::var("TEQUILA_PAST_FIXES").is_ok_and(|v| v == "write") {
        let lines: String = now.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(root().join(LIST), lines).unwrap();
    }
    let listed = text(LIST);
    assert!(listed.lines().count() > 300, "{LIST} is not whole");
    let turned = |line: &str| {
        let (is, of) = line.split_once(' ').unwrap();
        match is {
            "start" => !now.contains(line),
            // (A switch that is read in another way now is not told from here.)
            "on" => now.contains(&format!("off {of}")),
            _ => now.contains(&format!("on {of}")),
        }
    };
    let lost: Vec<_> = listed.lines().filter(|line| turned(line)).collect();
    assert!(lost.is_empty(), "no longer as {LIST} has it (`start`: called no more, `on` and `off`: turned round by itself). \
        If that is meant, run this once with TEQUILA_PAST_FIXES=write: {lost:#?}");
}

/// Every one can be turned off by a player who has trouble with it, and the launcher's Debug tab knows how.
#[test]
fn every_past_fix_has_its_switch_in_the_launcher() {
    let known = text("launcher/src/debug-variables.json");
    for switch in [
        "LARP_BUFFER_DEADLINE", "LARP_WATER_STEP", "LARP_STREET_LAMPS", "LARP_LONG_NOISE", "LARP_MESH_PACK", "LARP_WATER_CELLS", "LARP_TOWER_WINDOWS",
        "LARP_RAIN_WIDTH",
    ] {
        assert!(known.contains(&format!("\"name\": \"{switch}\"")), "{switch}");
    }
}

/// Classic's changes to the engine, one behind the other as at a start (`run.rs`): each is in, and none has undone another.
#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn classics_fixes_go_in_together() {
    const PLACES: [(&str, &[usize]); 3] = [
        ("LARP_STREET_LAMPS", &[0x3D7_5FA4, 0xB0_C9BD]),
        ("LARP_WATER_STEP", &[0x262_66F3, 0xAA_2A63, 0xAA_2A9A]),
        ("LARP_BUFFER_DEADLINE", &[0x142_0E90, 0x259_67D0]),
    ];
    let real = crate::real::Real::new();
    let build = crate::poolfix::image::BUILD;
    let read = || PLACES.map(|(_, at)| at.iter().map(|rva| real.get::<[u8; 5]>(*rva)).collect::<Vec<_>>());
    let mut were = read();
    let mut look = |step: usize| {
        let are = read();
        for (n, (name, places)) in PLACES.iter().enumerate() {
            for (i, rva) in places.iter().enumerate() {
                assert_eq!(are[n][i] != were[n][i], n == step, "{name} at title+{rva:#x}, after {}", PLACES[step].0);
            }
        }
        were = are;
    };
    // SAFETY: a copy of the program, of which nothing runs.
    unsafe {
        assert!(crate::tree_quality::install(build, real.base).unwrap(), "the trees' fix is not in");
        crate::street_lamps::install(build, real.base);
        look(0);
        crate::water_step::install(build, real.base);
        look(1);
        crate::buffer_deadline::install(build, real.base).unwrap();
        look(2);
    }
}
