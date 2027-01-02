//! Declarative, read-only discovery. Never execute scripts or load a DLL to identify it.
use crate::compat::Profile;
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const DATA: &str = include_str!("profiles.txt");
pub fn checked_rules(s: &str) -> bool {
    check_rules(s).is_ok()
}
/// As [`checked_rules`], saying why the text is refused.
pub fn check_rules(s: &str) -> Result<(), String> {
    let s = s.trim_start_matches('\u{feff}');
    if s.len() > 256 * 1024 || s.lines().count() > 500 {
        return Err("more than 256 KiB or 500 lines".into());
    }
    let mut ids = BTreeSet::new();
    let mut files = BTreeSet::new();
    for (at, l) in s
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.is_empty() && !l.starts_with('#'))
    {
        let line = at + 1;
        let Some([id, label, aliases, needs, keys, cap, conflicts, source]) = fields(l) else {
            return Err(format!("line {line}: fewer than 8 fields"));
        };
        let valid = |f: &str| {
            crate::compat::safe_name(f)
                && f == f.to_ascii_lowercase()
                && (f.ends_with(".asi") || f.ends_with(".dll"))
        };
        if !ids.insert(id) {
            return Err(format!("line {line}: duplicate id {id:?}"));
        }
        if let Some(alias) = names(aliases).find(|s| !files.insert(*s)) {
            return Err(format!("line {line}: duplicate alias {alias:?}"));
        }
        if !crate::compat::safe_name(id)
            || !id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            || label.is_empty()
            || label.len() > 96
            || source.is_empty()
            || aliases.is_empty()
            || !matches!(cap, "" | "copy" | "input")
            || names(aliases).any(|s| {
                !(valid(s)
                    || (crate::compat::safe_name(s)
                        && s.ends_with(".luau")
                        && s == s.to_ascii_lowercase()))
            })
            || names(needs)
                .flat_map(|n| n.split('|'))
                .any(|n| n != "hook" && !valid(n))
            || names(conflicts).any(|n| !valid(n))
            || names(keys).any(|k| !k.parse::<u8>().is_ok_and(|v| (2..=12).contains(&v)))
        {
            return Err(format!("line {line}: invalid field in rule {id:?}"));
        }
    }
    if ids.is_empty() {
        return Err("no rules".into());
    }
    Ok(())
}
pub fn rules(root: &Path) -> String {
    load_rules(root).0
}
/// The rules of the signed feed, as the launcher stores them: a `# serial N` line, then rows as in `rules.txt`.
pub const OFFICIAL_RULES_FILE: &str = "ModLibrary/rules-official.txt";
/// The newest feed serial the built-in rules already hold. A stored file that is not above it is older than they are and is
/// left out, so that an old cache does not override them.
pub const OFFICIAL_RULES_BASELINE: u64 = 0;
const USER_RULES_FILE: &str = "ModLibrary/rules.txt";

/// The built-in rules, with those of `rules-official.txt` over them and those of `ModLibrary/rules.txt` over both, and why
/// a file was left out, if one was.
pub fn load_rules(root: &Path) -> (String, Option<String>) {
    let mut left_out = Vec::new();
    let base = match official_rules(root) {
        Ok(merged) => merged.unwrap_or_else(|| DATA.to_owned()),
        Err(why) => {
            left_out.push(format!("{OFFICIAL_RULES_FILE} not used: {why}"));
            DATA.to_owned()
        }
    };
    let refused = |why: String| format!("{USER_RULES_FILE} not used: {why}");
    let rules = match read_rules(root, USER_RULES_FILE) {
        Ok(None) => base,
        Err(why) => {
            left_out.push(refused(why));
            base
        }
        Ok(Some(extra)) => match overlay(&base, &extra) {
            Ok(merged) => merged,
            // The player's rules come before the official ones: where the two clash, those give way.
            Err(_) => match overlay(DATA, &extra) {
                Ok(merged) => {
                    left_out.push(format!(
                        "{OFFICIAL_RULES_FILE} not used: it clashes with {USER_RULES_FILE}"
                    ));
                    merged
                }
                Err(why) => {
                    left_out.push(refused(why));
                    base
                }
            },
        },
    };
    (rules, (!left_out.is_empty()).then(|| left_out.join("; ")))
}
/// The serial a stored official file says it has, on its first line.
pub fn official_serial(text: &str) -> Option<u64> {
    let first = text.trim_start_matches('\u{feff}').lines().next()?;
    first.strip_prefix("# serial ")?.trim().parse().ok()
}
/// Whether the rows of `extra` can go over the built-in rules. Text without a row changes nothing and passes.
pub fn check_overlay(extra: &str) -> Result<(), String> {
    let extra = extra.trim_start_matches('\u{feff}');
    if has_rows(extra) {
        overlay(DATA, extra)?;
    }
    Ok(())
}
fn has_rows(text: &str) -> bool {
    text.lines().any(|l| !l.is_empty() && !l.starts_with('#'))
}
/// The text of a rules file without a byte order mark; `None` when there is no such file.
fn read_rules(root: &Path, file: &str) -> Result<Option<String>, String> {
    let mut text = String::new();
    match fs::File::open(root.join(file)).and_then(|f| f.take(262145).read_to_string(&mut text)) {
        Ok(_) => Ok(Some(text.trim_start_matches('\u{feff}').to_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
/// The built-in rules with the official ones over them; `None` when there are none to add.
fn official_rules(root: &Path) -> Result<Option<String>, String> {
    let Some(text) = read_rules(root, OFFICIAL_RULES_FILE)? else {
        return Ok(None);
    };
    let serial = official_serial(&text).ok_or("the first line is not \"# serial N\"")?;
    let newer = serial > OFFICIAL_RULES_BASELINE;
    if !newer || !has_rows(&text) {
        return Ok(None);
    }
    overlay(DATA, &text).map(Some)
}
/// `base` with the rows of `extra` in place of those with the same id.
fn overlay(base: &str, extra: &str) -> Result<String, String> {
    check_rules(extra)?;
    let ids: BTreeSet<_> = extra
        .lines()
        .filter_map(|s| s.split_once('|').map(|x| x.0))
        .collect();
    let mut merged = base
        .lines()
        .filter(|s| s.split_once('|').is_none_or(|x| !ids.contains(x.0)))
        .collect::<Vec<_>>()
        .join("\n");
    merged.push('\n');
    merged.push_str(extra);
    check_rules(&merged).map_err(|why| format!("together with the built-in rules, {why}"))?;
    Ok(merged)
}
/// Splits a row. `requires` may hold `a|b`, so the other fields are counted from both ends.
fn fields(line: &str) -> Option<[&str; 8]> {
    let mut head = line.splitn(4, '|');
    let (id, label, aliases) = (head.next()?, head.next()?, head.next()?);
    let mut tail = head.next()?.rsplitn(5, '|');
    let (source, conflicts, cap, keys, needs) = (
        tail.next()?,
        tail.next()?,
        tail.next()?,
        tail.next()?,
        tail.next()?,
    );
    Some([id, label, aliases, needs, keys, cap, conflicts, source])
}
pub fn rows(text: &str) -> impl Iterator<Item = [&str; 8]> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(fields)
}
fn records() -> impl Iterator<Item = [&'static str; 8]> {
    rows(DATA)
}
pub fn count() -> usize {
    records().count()
}
pub fn alternative_hook(id: &str) -> bool {
    records().any(|r| {
        r[0] == id && names(r[3]).any(|s| s.split('|').any(|a| a == "hook" || a == "vicehook.dll"))
    })
}
pub fn known(id: &str) -> bool {
    records().any(|r| r[0] == id)
}
pub fn marker(mods: &Path, id: &str) -> PathBuf {
    mods.join("compat-auto-off").join(format!("{id}.txt"))
}

#[derive(Debug)]
pub struct Match {
    pub name: String,
    pub file: String,
    pub profile: Profile,
    pub off: bool,
    pub reason: Option<String>,
    pub script: bool,
}

fn names(s: &str) -> impl Iterator<Item = &str> {
    s.split(',').filter(|x| !x.is_empty())
}
fn local_keys(root: &Path, p: &mut Profile) {
    let (path, fields): (_, &[&str]) = match p.id.as_str() {
        "jf-input" => ("mods/native-input/native-input.ini", &["menukey"]),
        "kerosene" => ("plugins/Kerosene/settings.ini", &["menu_key"]),
        "devkit" => ("scripts/devkit_keys.luau", &["edit", "menu"]),
        _ => return,
    };
    let mut paths = vec![root.join("native").join(path), root.join(path)];
    if p.id == "kerosene" {
        paths.extend([
            root.join("mods/Kerosene/settings.ini"),
            root.join("native/mods/Kerosene/settings.ini"),
        ]);
    }
    let Some(mut f) = paths
        .into_iter()
        .find(|f| f.is_file())
        .and_then(|f| fs::File::open(f).ok())
    else {
        return;
    };
    let mut text = String::new();
    if f.by_ref().take(131073).read_to_string(&mut text).is_err() || text.len() > 131072 {
        return;
    }
    let mut keys: Vec<_> = p.keys.iter().copied().map(Some).collect();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line
            .split("--")
            .next()
            .unwrap_or("")
            .split(['#', ';'])
            .next()
            .unwrap_or("");
        for pair in line.split([',', '{', '}']) {
            let Some((field, value)) = pair.split_once('=') else {
                continue;
            };
            let field = field.trim().to_ascii_lowercase();
            let value = value.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
            let key = value
                .strip_prefix('f')
                .and_then(|v| v.parse::<u8>().ok())
                .filter(|k| (2..=12).contains(k));
            if let Some(i) = fields.iter().position(|&s| s == field) {
                if value != "auto" && !value.starts_with("keys.") {
                    // An override rule may list fewer keys than there are fields.
                    if i >= keys.len() {
                        keys.resize(i + 1, None);
                    }
                    keys[i] = key
                }
            } else if p.id == "kerosene" && field.ends_with("_key") && key.is_some() {
                keys.push(key)
            }
        }
    }
    p.keys = keys.into_iter().flatten().collect();
    p.keys.sort_unstable();
    p.keys.dedup();
}

/// What a `requires` token stands for among `files`: the first of its alternatives that is there,
/// else the first one, to be reported as missing.
fn any_of<'a>(token: &'a str, files: &BTreeSet<String>) -> &'a str {
    // `hook` stands for either hook, alone or among the alternatives.
    let alternatives = move || {
        token.split('|').flat_map(|a| {
            let (first, second) = if a == "hook" {
                ("vicehook.dll", Some("vise_core.dll"))
            } else {
                (a, None)
            };
            std::iter::once(first).chain(second)
        })
    };
    alternatives()
        .find(|s| files.contains(*s))
        .unwrap_or_else(|| alternatives().next().unwrap_or(token))
}

/// The files of Classic and of Native, apart.
fn inventory(root: &Path) -> [BTreeSet<String>; 2] {
    let mut views = [root.to_owned(), root.join("native")].map(|base| {
        let mut files = BTreeSet::new();
        for sub in ["", "mods", "plugins", "scripts"] {
            for e in fs::read_dir(base.join(sub)).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                let relevant = match sub {
                    "" => {
                        matches!(name.as_str(), "vicehook.dll" | "vise_core.dll")
                            || crate::proxies::is_known_proxy(&name)
                    }
                    "scripts" => name.ends_with(".luau"),
                    _ => name.ends_with(".dll") || name.ends_with(".asi"),
                };
                if relevant && e.file_type().is_ok_and(|t| t.is_file()) {
                    files.insert(name);
                }
            }
        }
        files
    });
    // Native loads these from the Tequila folder too.
    let shared: Vec<_> = views[0]
        .iter()
        .filter(|s| crate::proxies::requires_explicit_root_load(s))
        .cloned()
        .collect();
    views[1].extend(shared);
    views
}

/// Manual packages take precedence even when disabled. Treat the two mirrored layouts
/// as one installation. Script presence is only evidence of a file and its host.
pub fn detect(mods: &Path, manual: &[Profile]) -> Vec<Match> {
    let Some(root) = mods.parent() else {
        return vec![];
    };
    let views = inventory(root);
    let files: BTreeSet<_> = views.iter().flatten().cloned().collect();
    let muted =
        crate::env_off() || crate::is_all_off(mods) || crate::is_all_off(&root.join("native/mods"));
    let mut claimed: BTreeSet<_> = manual
        .iter()
        .flat_map(|p| [p.id.clone(), p.module.clone()])
        .collect();
    for entry in fs::read_dir(mods.join("compat"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_ascii_lowercase();
        claimed.insert(id.clone());
        if entry.path().join("disabled.txt").exists() {
            if let Ok(p) = Profile::read(entry.path(), id) {
                claimed.insert(p.module);
            }
        }
    }
    let mut found = Vec::new();
    for [id, name, aliases, needs, keys, cap, conflicts, _] in rows(&rules(root)) {
        let mut matches = names(aliases).filter(|s| files.contains(*s));
        let Some(file) = matches.next() else { continue };
        if claimed.contains(id) || names(aliases).any(|s| claimed.contains(s)) {
            continue;
        }
        let script = file.ends_with(".luau");
        let mut p = Profile {
            id: id.into(),
            module: if script { "vise-luau.asi" } else { file }.into(),
            conflicts: names(conflicts).map(str::to_owned).collect(),
            keys: names(keys).filter_map(|s| s.parse().ok()).collect(),
            mouse: cap == "input",
            copy: cap == "copy",
            ..Profile::default()
        };
        // Only the engines that have the mod are asked for what it needs.
        let holding: Vec<_> = views.iter().filter(|v| v.contains(file)).collect();
        let required = |view: &BTreeSet<String>| -> Vec<String> {
            names(needs)
                .map(|s| any_of(s, view).to_owned())
                .chain(script.then(|| "vise_core.dll".to_owned()))
                .collect()
        };
        let Some(view) = holding
            .iter()
            .copied()
            .find(|v| v.contains(&p.module) && required(v).iter().all(|n| v.contains(n)))
            .or_else(|| holding.first().copied())
        else {
            continue;
        };
        p.requires = required(view);
        local_keys(root, &mut p);
        // Worldsmith ships a .dll and an .asi that belong together.
        let reason = if muted {
            Some("mods are off".into())
        } else if let Some(other) = matches.next().filter(|_| id != "worldsmith") {
            Some(format!("both {file} and {other} installed"))
        } else if id == "fastermp"
            && ![mods.to_owned(), root.join("native/mods")]
                .iter()
                .any(|d| d.join("sixm_host.dll").is_file() && d.join("sixm.dll").is_file())
        {
            Some("needs both FasterMP DLLs in the same mods folder".into())
        } else {
            // A conflict counts in any engine that has the mod.
            p.blocked(|s| {
                if p.conflicts.iter().any(|c| c == s) {
                    holding.iter().any(|v| v.contains(s))
                } else {
                    view.contains(s)
                }
            })
        };
        found.push(Match {
            name: name.into(),
            file: file.into(),
            script,
            profile: p,
            off: marker(mods, id).is_file(),
            reason,
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "tq-catalog-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
        fn put(&self, file: &str, data: &str) {
            let path = self.0.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap()
        }
        fn scan(&self) -> Vec<Match> {
            let dir = self.0.join("mods");
            detect(&dir, &crate::compat::profiles(&dir).0)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    #[test]
    fn updates() {
        let f = Fixture::new();
        assert!(checked_rules(DATA));
        f.put("mods/new.asi", "");
        f.put("ModLibrary/rules.txt", "new|Extra|new.asi||8|||source");
        assert_eq!(f.scan()[0].profile.keys, [8]);
        f.put("ModLibrary/rules.txt", "../bad|Extra|new.asi||8|||source");
        assert!(f.scan().is_empty());
    }
    #[test]
    fn short_rule_takes_configured_keys() {
        let f = Fixture::new();
        f.put("scripts/devkit_keys.luau", "edit = 'F6', menu = 'F7'");
        f.put(
            "ModLibrary/rules.txt",
            "devkit|Devkit|devkit.asi|||||source",
        );
        f.put("mods/devkit.asi", "");
        assert_eq!(f.scan()[0].profile.keys, [6, 7]);
    }
    #[test]
    fn database() {
        assert_eq!(count(), 38);
        assert_eq!(
            count(),
            DATA.lines()
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .count()
        );
        let mut ids = BTreeSet::new();
        let mut files = BTreeSet::new();
        for [id, name, aliases, needs, keys, cap, conflicts, source] in records() {
            assert!(
                crate::compat::safe_name(id)
                    && ids.insert(id)
                    && !name.is_empty()
                    && !source.is_empty()
            );
            assert!(matches!(cap, "" | "copy" | "input"));
            for key in names(keys) {
                assert!((2..=12).contains(&key.parse::<u8>().unwrap()))
            }
            for alias in names(aliases) {
                assert!(crate::compat::safe_name(alias) && files.insert(alias));
                let f = Fixture::new();
                f.put(
                    &format!(
                        "{}/{}",
                        if alias.ends_with(".luau") {
                            "scripts"
                        } else {
                            "mods"
                        },
                        alias
                    ),
                    "",
                );
                let needed = names(needs).flat_map(|n| n.split('|'));
                for n in needed.chain(["vise_core.dll", "vise-luau.asi", "vicehook.dll"]) {
                    if n != "hook" {
                        f.put(&format!("mods/{n}"), "")
                    }
                }
                let results = f.scan();
                let m = results.iter().find(|m| m.profile.id == id).unwrap();
                assert!(m.reason.is_none() && !m.off, "{id} {m:?}");
                assert_eq!(m.file, alias);
                if let Some(other) = names(conflicts).next() {
                    f.put(&format!("mods/{other}"), "");
                    assert!(
                        f.scan()
                            .iter()
                            .any(|m| m.profile.id == id && m.reason.is_some())
                    );
                }
            }
        }
    }
    #[test]
    fn any_of_requirements() {
        let rule = "either|Either|either.asi|a.dll|b.dll,c.dll|8|||source";
        assert!(checked_rules(rule));
        assert_eq!(rows(rule).next().unwrap()[3], "a.dll|b.dll,c.dll");
        for bad in ["a.dll|", "a.dll||b.dll", "a.dll|../b.dll"] {
            assert!(
                !checked_rules(&format!("x|X|x.asi|{bad}||||source")),
                "{bad}"
            );
        }
        for present in [&["a.dll"][..], &["b.dll"], &["a.dll", "b.dll"], &[]] {
            let f = Fixture::new();
            f.put("ModLibrary/rules.txt", rule);
            f.put("mods/either.asi", "");
            f.put("mods/c.dll", "");
            for file in present {
                f.put(&format!("mods/{file}"), "");
            }
            let s = f.scan();
            assert_eq!(s[0].reason.is_none(), !present.is_empty(), "{present:?}");
            assert_eq!(
                s[0].profile.requires[0],
                *present.first().unwrap_or(&"a.dll")
            );
        }
        for id in ["extended-shops", "vi-radio", "kerosene"] {
            assert!(alternative_hook(id), "{id}");
        }
        assert!(!alternative_hook("vicenet"));
        for (module, hook) in [
            ("extendedshops.asi", "vicehook.dll"),
            ("vi_radio.asi", "vise_core.dll"),
        ] {
            let f = Fixture::new();
            f.put(&format!("plugins/{module}"), "");
            f.put(hook, "");
            let s = f.scan();
            assert!(s[0].reason.is_none(), "{module} {hook}");
            assert_eq!(s[0].profile.requires, [hook]);
        }
    }
    #[test]
    fn a_byte_order_mark_is_skipped() {
        let rule = "\u{feff}new|Extra|new.asi||8|||source";
        assert!(checked_rules(rule));
        let f = Fixture::new();
        f.put("mods/new.asi", "");
        f.put("ModLibrary/rules.txt", rule);
        assert_eq!(load_rules(&f.0).1, None);
        assert_eq!(f.scan()[0].profile.id, "new");
    }
    #[test]
    fn refused_rules_say_why() {
        let f = Fixture::new();
        assert_eq!(load_rules(&f.0).1, None);
        f.put("ModLibrary/rules.txt", "a|A|x.asi||||| s\nb|B|x.asi|||||s");
        let why = load_rules(&f.0).1.unwrap();
        assert!(why.contains("line 2: duplicate alias \"x.asi\""), "{why}");
        f.put("ModLibrary/rules.txt", "other|O|kerosene.asi|||||s");
        let why = load_rules(&f.0).1.unwrap();
        assert!(why.contains("duplicate alias \"kerosene.asi\""), "{why}");
        assert_eq!(rules(&f.0), DATA);
    }
    fn row<'a>(rules: &'a str, id: &str) -> [&'a str; 8] {
        let found: Vec<_> = rows(rules).filter(|r| r[0] == id).collect();
        assert_eq!(found.len(), 1, "{id}");
        found[0]
    }
    #[test]
    fn official_rules_sit_between_built_in_and_user_rules() {
        let f = Fixture::new();
        f.put(
            "ModLibrary/rules-official.txt",
            "# serial 1\nkerosene|Official|kerosene.asi||8|||official\nnew|Official|new.asi||9|||official",
        );
        let (merged, why) = load_rules(&f.0);
        assert_eq!(why, None);
        assert_eq!(row(&merged, "kerosene")[1], "Official");
        assert_eq!(row(&merged, "new")[4], "9");
        assert_eq!(rows(&merged).count(), count() + 1);
        f.put("ModLibrary/rules.txt", "new|Player|new.asi||7|||player");
        let (merged, why) = load_rules(&f.0);
        assert_eq!(why, None);
        assert_eq!(row(&merged, "new")[1], "Player");
        assert_eq!(row(&merged, "kerosene")[1], "Official");
        f.put("mods/new.asi", "");
        assert_eq!(f.scan()[0].profile.keys, [7]);
    }
    #[test]
    fn a_stale_or_unmarked_official_file_is_left_out() {
        let f = Fixture::new();
        let rule = "new|Official|new.asi||9|||official";
        f.put(
            "ModLibrary/rules-official.txt",
            &format!("# serial {OFFICIAL_RULES_BASELINE}\n{rule}"),
        );
        assert_eq!(load_rules(&f.0), (DATA.to_owned(), None));
        f.put("ModLibrary/rules-official.txt", rule);
        let (merged, why) = load_rules(&f.0);
        assert_eq!(merged, DATA);
        assert!(why.unwrap().contains("rules-official.txt not used"));
        // A feed with advisories only leaves a file without rows.
        f.put("ModLibrary/rules-official.txt", "# serial 3\n");
        assert_eq!(load_rules(&f.0), (DATA.to_owned(), None));
        assert_eq!(official_serial("\u{feff}# serial 12\r\nrest"), Some(12));
        assert_eq!(official_serial("# serial x"), None);
    }
    #[test]
    fn a_refused_rules_file_leaves_the_other() {
        let f = Fixture::new();
        f.put("ModLibrary/rules-official.txt", "# serial 1\nbroken");
        f.put("ModLibrary/rules.txt", "new|Player|new.asi||7|||player");
        let (merged, why) = load_rules(&f.0);
        assert_eq!(row(&merged, "new")[1], "Player");
        assert!(
            why.unwrap()
                .starts_with("ModLibrary/rules-official.txt not used")
        );
        f.put(
            "ModLibrary/rules-official.txt",
            "# serial 1\nnew|Official|new.asi||9|||official",
        );
        f.put("ModLibrary/rules.txt", "broken");
        let (merged, why) = load_rules(&f.0);
        assert_eq!(row(&merged, "new")[1], "Official");
        assert!(why.unwrap().starts_with("ModLibrary/rules.txt not used"));
        // The same file under another id: the player's rule stays.
        f.put("ModLibrary/rules.txt", "mine|Player|new.asi||7|||player");
        let (merged, why) = load_rules(&f.0);
        assert_eq!(row(&merged, "mine")[1], "Player");
        assert!(rows(&merged).all(|r| r[0] != "new"));
        assert!(why.unwrap().contains("clashes"));
    }
    #[test]
    fn overlays_are_checked() {
        assert_eq!(check_overlay(""), Ok(()));
        assert_eq!(check_overlay("# serial 1\n"), Ok(()));
        assert_eq!(check_overlay("new|N|new.asi||9|||s"), Ok(()));
        assert!(check_overlay("broken").is_err());
        assert!(check_overlay("other|O|kerosene.asi|||||s").is_err());
    }
    #[test]
    fn hook_expands_among_alternatives() {
        for (there, chosen) in [
            (&["x.dll"][..], "x.dll"),
            (&["vicehook.dll"], "vicehook.dll"),
            (&["vise_core.dll"], "vise_core.dll"),
            (&["vise_core.dll", "x.dll"], "vise_core.dll"),
            (&[], "vicehook.dll"),
        ] {
            let files = there.iter().map(|s| s.to_string()).collect();
            assert_eq!(any_of("hook|x.dll", &files), chosen, "{there:?}");
        }
        let f = Fixture::new();
        f.put("ModLibrary/rules.txt", "h|H|h.asi|hook|x.dll||||source");
        f.put("mods/h.asi", "");
        f.put("vise_core.dll", "");
        let s = f.scan();
        assert!(s[0].reason.is_none());
        assert_eq!(s[0].profile.requires, ["vise_core.dll"]);
    }
    #[test]
    fn engines_are_resolved_apart() {
        for (module, dependency, met) in [
            ("plugins", "", true),
            ("native/plugins", "native/", true),
            ("plugins", "native/", false),
            ("native/plugins", "", false),
        ] {
            let f = Fixture::new();
            f.put(&format!("{module}/kerosene.asi"), "");
            f.put(&format!("{dependency}vicehook.dll"), "");
            assert_eq!(f.scan()[0].reason.is_none(), met, "{module} {dependency}");
        }
    }
    #[test]
    fn root_proxies_conflict() {
        for proxy in crate::proxies::PROXIES {
            let f = Fixture::new();
            f.put(
                "ModLibrary/rules.txt",
                &format!("x|X|x.asi||||{}|source", proxy.name),
            );
            f.put("mods/x.asi", "");
            assert!(f.scan()[0].reason.is_none());
            f.put(proxy.name, "");
            assert_eq!(
                f.scan()[0].reason,
                Some(format!("conflict with {}", proxy.name))
            );
        }
    }
    #[test]
    fn companions_and_aliases() {
        let f = Fixture::new();
        f.put("mods/worldsmith.dll", "");
        f.put("mods/worldsmith.asi", "");
        assert!(f.scan()[0].reason.is_none());
        for (alias, id) in [
            ("native-truekeys.dll", "truekeys"),
            ("native_truekeys.dll", "truekeys"),
            ("briansmarina.asi", "marina"),
            ("brianmarina.asi", "marina"),
        ] {
            let f = Fixture::new();
            f.put(&format!("mods/{alias}"), "");
            assert_eq!(f.scan()[0].profile.id, id, "{alias}");
        }
        let f = Fixture::new();
        f.put("scripts/vi_emotes.luau", "");
        f.put("vise_core.dll", "");
        f.put("plugins/vise-luau.asi", "");
        assert_eq!(
            f.scan()[0].reason.as_deref(),
            Some("needs vi-emotes-pose.asi")
        );
        f.put("plugins/vi-emotes-pose.asi", "");
        assert!(f.scan()[0].reason.is_none());
    }
    #[test]
    fn mirrors_and_keys() {
        let f = Fixture::new();
        f.put("mods/disabled/native_input.dll", "");
        f.put("plugins/.disabled/EnhancedGore.asi", "");
        f.put("plugins/foo.asi", "");
        assert!(f.scan().is_empty());
        f.put("plugins/Kerosene.asi", "");
        f.put("native/plugins/kerosene.ASI", "");
        assert!(f.scan()[0].reason.is_some());
        f.put("native/ViceHook.dll", "");
        f.put(
            "native/plugins/Kerosene/settings.ini",
            "menu_key=F6\nscreenshot_key=F9\n#ignore_key=F2",
        );
        let s = f.scan();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].profile.keys, [6, 9]);
        assert!(s[0].reason.is_none());
        f.put("mods/compat-auto-off/kerosene.txt", "");
        assert!(f.scan()[0].off);
        f.put(
            "mods/compat/custom/profile.ini",
            "module=Kerosene.asi\nkeys=F10",
        );
        assert!(f.scan().is_empty());
        f.put("mods/compat/custom/disabled.txt", "");
        assert!(f.scan().is_empty());
    }
    #[test]
    fn luau_and_global_off() {
        let f = Fixture::new();
        f.put("scripts/devkit.luau", "");
        f.put(
            "scripts/devkit_keys.luau",
            "menu = \"F6\",\nedit = \"HOME\",\nvise.emit({ menu = KEYS.menu, edit = KEYS.edit })",
        );
        assert!(f.scan()[0].reason.is_some());
        f.put("plugins/vise-luau.asi", "");
        f.put("vise_core.dll", "");
        let s = f.scan();
        assert!(s[0].script && s[0].reason.is_none());
        assert_eq!(s[0].profile.keys, [6]);
        f.put("native/mods/all-off.txt", "");
        assert!(f.scan()[0].reason.is_some());
    }
    #[test]
    fn input_and_pairs() {
        let f = Fixture::new();
        f.put("mods/native_input.dll", "");
        f.put(
            "mods/native-input/native-input.ini",
            "MenuKey = F7 ; example",
        );
        f.put("mods/sixm_host.dll", "");
        f.put("native/mods/sixm.dll", "");
        let s = f.scan();
        assert_eq!(s[0].profile.keys, [7]);
        assert!(s[0].profile.mouse && s[1].reason.is_some());
        f.put("mods/sixm.dll", "");
        assert_eq!(f.scan()[1].profile.keys, [8, 9]);
        f.put("mods/gloves.dll", "");
        f.put("mods/gloves.asi", "");
        assert!(f.scan()[2].reason.is_some());
    }
}
