//! Undo. Each change keeps the journal `apply` made of it: what the library
//! listed, and the hash of every file before and after. The blobs are already in
//! the library. A change is only taken back while everything is still as it left
//! it, so nothing that was edited since is overwritten.
use super::*;

const HISTORY: &str = "ModLibrary/history.json";
const KEPT: usize = 15;

/// The parts of the library that undo brings back. The catalog, ignored warnings
/// and the last good session stay as they are.
#[derive(Serialize, Deserialize)]
struct Snapshot {
    packages: Map<String, Package>,
    previous: Map<String, Package>,
    presets: Map<String, Set<String>>,
    active: String,
    safe: bool,
    last: String,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    title: String,
    old: Snapshot,
    new: Snapshot,
    before: Files,
    after: Files,
}

fn snapshot(l: &Library) -> Snapshot {
    Snapshot {
        packages: l.packages.clone(),
        previous: l.previous.clone(),
        presets: l.presets.clone(),
        active: l.active.clone(),
        safe: l.safe,
        last: l.last.clone(),
    }
}

/// What must be unchanged since. Manual files that are on are read from the disk
/// each time, so they say nothing.
fn state(s: &Snapshot) -> Result<serde_json::Value> {
    let kept: Map<_, _> = s
        .packages
        .iter()
        .filter(|(_, p)| !p.manual || !p.enabled)
        .collect();
    Ok(serde_json::to_value((
        kept,
        &s.previous,
        &s.presets,
        &s.active,
        s.safe,
    ))?)
}

/// An unreadable history is an empty one.
fn entries(root: &Path) -> Vec<Entry> {
    check(root, HISTORY)
        .ok()
        .filter(|p| p.metadata().is_ok_and(|m| m.len() < 32 * 1024 * 1024))
        .and_then(|p| fs::read(p).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub(super) fn latest(root: &Path) -> Option<String> {
    entries(root).pop().map(|e| e.title)
}

pub(super) fn clear(root: &Path) {
    if let Ok(path) = check(root, HISTORY) {
        let _ = fs::remove_file(path);
    }
}

/// Remembers a change that was made. It is made already, so a history that
/// cannot be written only loses the undo.
pub(super) fn record(
    root: &Path,
    title: String,
    old: &Library,
    new: &Library,
    (before, after): (Files, Files),
) {
    let entry = Entry {
        title,
        old: snapshot(old),
        new: snapshot(new),
        before,
        after,
    };
    let same = matches!((state(&entry.old), state(&entry.new)), (Ok(a), Ok(b)) if a == b);
    if same && entry.before.is_empty() {
        return;
    }
    let mut list = entries(root);
    list.push(entry);
    let extra = list.len().saturating_sub(KEPT);
    list.drain(..extra);
    if save(root, HISTORY, &list).is_err() {
        clear(root);
    }
}

pub(super) fn undo(root: &Path) -> Result<String> {
    let mut list = entries(root);
    let mut entry = list.pop().context("Nothing to undo")?;
    let now = current(root)?;
    let claimed = claimed(&installer::claims(root));
    let mut made = Library {
        packages: std::mem::take(&mut entry.new.packages),
        ..Default::default()
    };
    release(&mut made, &claimed);
    entry.new.packages = made.packages;
    ensure!(
        state(&snapshot(&now))? == state(&entry.new)?,
        "The library changed since then, so that change can no longer be undone."
    );
    // Everything is looked at before anything is touched.
    for (rel, h) in &entry.after {
        policy(rel)?;
        ensure!(
            !claimed.contains_key(&filekey(rel)),
            "{rel} belongs to Marketplace now. Nothing was undone."
        );
        let path = check(root, rel)?;
        let actual = if path.exists() {
            digest(&path)?
        } else {
            String::new()
        };
        ensure!(actual == *h, "{rel} was edited since. Nothing was undone.");
        let wanted = &entry.before[rel];
        if !wanted.is_empty() {
            ensure!(
                digest(&blob(root, wanted)?)? == *wanted,
                "Damaged library object for {rel}"
            );
        }
    }
    let mut next = now.clone();
    let old = entry.old;
    next.packages = old.packages;
    next.previous = old.previous;
    next.presets = old.presets;
    next.active = old.active;
    next.safe = old.safe;
    next.last = old.last;
    // Settings are listed as they are put back, the player's edits and all.
    for p in next.packages.values_mut() {
        for (rel, h) in &mut p.files {
            if config_file(rel)
                && let Some(back) = entry.before.get(rel).filter(|b| !b.is_empty())
            {
                *h = back.clone();
            }
        }
    }
    let journal = Journal {
        old: now,
        before: entry.after,
        after: entry.before,
    };
    commit(root, &journal, &next)?;
    if save(root, HISTORY, &list).is_err() {
        clear(root);
    }
    Ok(entry.title)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(root: &Path, v: &str) -> PathBuf {
        let dir = root.join(format!("src-{v}"));
        fs::create_dir_all(dir.join("plugins")).unwrap();
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join("plugins/sample.asi"), pe::sample::dll(&[])).unwrap();
        fs::write(dir.join("plugins/sample.ini"), "[a]\nx=1\n").unwrap();
        fs::write(dir.join("scripts/example.luau"), v).unwrap();
        dir
    }

    #[test]
    fn walks_back_through_changes() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let script = root.join("scripts/example.luau");
        add(root, &[pack(root, "v1")], false, None)?;
        let id = read(root)?.last;
        add(root, &[pack(root, "v2")], true, None)?;
        action(root, "toggle", &id, "")?;
        action(root, "remove", &id, "")?;
        assert!(latest(root).is_some());
        action(root, "undo", "", "")?;
        assert!(!script.exists() && !read(root)?.packages[&id].enabled);
        action(root, "undo", "", "")?;
        assert_eq!(fs::read_to_string(&script)?, "v2");
        action(root, "undo", "", "")?;
        assert_eq!(fs::read_to_string(&script)?, "v1");
        action(root, "undo", "", "")?;
        assert!(!script.exists() && read(root)?.packages.is_empty());
        assert!(!root.join("plugins/sample.ini").exists());
        assert!(action(root, "undo", "", "").is_err());
        Ok(())
    }

    #[test]
    fn never_overwrites_what_was_edited_since() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let script = root.join("scripts/example.luau");
        add(root, &[pack(root, "v1")], false, None)?;
        add(root, &[pack(root, "v2")], true, None)?;
        fs::write(&script, "mine")?;
        let error = action(root, "undo", "", "").unwrap_err().to_string();
        assert!(error.contains("edited since"), "{error}");
        assert_eq!(fs::read_to_string(&script)?, "mine");
        fs::write(&script, "v2")?;
        action(root, "undo", "", "")?;
        assert_eq!(fs::read_to_string(&script)?, "v1");
        Ok(())
    }

    #[test]
    fn keeps_only_the_latest_changes() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        add(root, &[pack(root, "v1")], false, None)?;
        let id = read(root)?.last;
        for _ in 0..KEPT + 3 {
            action(root, "toggle", &id, "")?;
        }
        assert_eq!(entries(root).len(), KEPT);
        Ok(())
    }
}
