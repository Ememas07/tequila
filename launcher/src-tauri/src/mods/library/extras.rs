//! What a package brings beside its mod files: `LCP1` patches, which Native lays over the game files it reads, and the folders of sounds its
//! scripts play from. And what it cannot have: Tequila runs no installer, so nothing gets rebuilt inside a game archive.
use super::*;
use larp_modman::lcp1;

/// A script is not read beyond this.
const SCRIPT: u64 = 4 << 20;

fn script(file: &str) -> bool {
    install::has_extension(file, &["lua", "luau"])
}

/// Folders of sounds beside a script which names them. The script goes to `scripts/` and takes them along, for it names them from there.
#[derive(Default)]
pub(super) struct Companions {
    /// The scripts that have one.
    scripts: Set<String>,
    /// Where each lies in the package, with `/` at its end, and its name.
    folders: Map<String, String>,
}

impl Companions {
    pub(super) fn find(items: &[install::Item], kind: &str) -> Result<Companions> {
        // (Under a folder the game knows, everything keeps its place anyway.)
        let loose = |rel: &str| {
            !rel.split('/').any(|dir| {
                left_out(dir, kind)
                    || ["mods", "plugins", "scripts", "profiles"]
                        .iter()
                        .any(|known| install::same(dir, known))
            })
        };
        let sounds: Vec<_> = items
            .iter()
            .filter(|i| install::has_extension(&i.rel, &["wav", "ogg"]) && loose(&i.rel))
            .collect();
        let mut found = Companions::default();
        if sounds.is_empty() {
            return Ok(found);
        }
        for item in items.iter().filter(|i| script(&i.rel) && loose(&i.rel)) {
            let at = &item.rel[..item.rel.len() - install::file_part(&item.rel).len()];
            let mut text = Vec::new();
            fs::File::open(&item.from)?
                .take(SCRIPT)
                .read_to_end(&mut text)?;
            let text = String::from_utf8_lossy(&text);
            for sound in &sounds {
                let Some((folder, _)) = sound
                    .rel
                    .strip_prefix(at)
                    .and_then(|below| below.split_once('/'))
                else {
                    continue;
                };
                if text.contains(&format!("\"{folder}/")) || text.contains(&format!("'{folder}/")) {
                    found
                        .folders
                        .insert(format!("{at}{folder}/"), folder.to_owned());
                    found.scripts.insert(item.rel.clone());
                }
            }
        }
        Ok(found)
    }

    /// Where a script with sounds goes, or a file of their folder. Scripts in such a folder are routed like any other.
    pub(super) fn destination(&self, rel: &str) -> Option<String> {
        if self.scripts.contains(rel) {
            return Some(format!("scripts/{}", install::file_part(rel)));
        }
        if script(rel) {
            return None;
        }
        self.folders
            .iter()
            .find_map(|(at, folder)| Some(format!("scripts/{folder}/{}", rel.strip_prefix(at)?)))
    }
}

#[derive(Default)]
pub(super) struct Patches<'a> {
    pub(super) staged: Vec<&'a install::Item>,
    /// `.patch` files that are no usable `LCP1`, with the reason.
    refused: Vec<String>,
}

impl<'a> Patches<'a> {
    /// Whether this is an `LCP1` patch, which is then staged or refused. Any other file is routed as usual.
    pub(super) fn take(&mut self, item: &'a install::Item) -> Result<bool> {
        if !install::has_extension(&item.rel, &["patch"]) {
            return Ok(false);
        }
        let mut data = Vec::new();
        fs::File::open(&item.from)?
            .take(lcp1::MAX_FILE + 1)
            .read_to_end(&mut data)?;
        let file = install::file_part(&item.rel);
        if !data.starts_with(lcp1::MAGIC) {
            self.refused.push(format!("{file} (not an LCP1 patch)"));
            return Ok(false);
        }
        match lcp1::parse(&data, |bytes| Sha256::digest(bytes).into()) {
            Ok(_) => self.staged.push(item),
            Err(why) => self.refused.push(format!("{file} ({why})")),
        }
        Ok(true)
    }

    /// `mods/compat/<id>/patches/`, from where they go when the package is off. The folder's name must not be one that means something there.
    pub(super) fn destinations(&self, root: &Path, id: &str) -> Vec<(String, &'a PathBuf)> {
        let short =
            |text: &str| hex::encode(Sha256::digest(filekey(text).as_bytes()))[..16].to_owned();
        let k = filekey(id);
        // (A folder there with the name of a known mod stops that mod's automatic profile, and one named like a module waits for it.)
        let taken = install::has_extension(&k, &["asi", "dll"])
            || catalog::rows(&catalog::rules(root))
                .any(|r| r[0] == k || r[2].split(',').any(|alias| alias.eq_ignore_ascii_case(&k)));
        let folder = if larp_modman::compat::safe_name(id) && !taken {
            id.to_owned()
        } else {
            format!("patch-{}", short(id))
        };
        let mut names = Set::new();
        self.staged
            .iter()
            .map(|item| {
                let file = install::file_part(&item.rel);
                let mut name = if larp_modman::compat::safe_name(file) {
                    file.to_owned()
                } else {
                    format!("{}.patch", short(file))
                };
                if !names.insert(filekey(&name)) {
                    // (Such as one for each game version: Native takes the one that fits.)
                    name = format!("{}.patch", short(&item.rel));
                    names.insert(filekey(&name));
                }
                (format!("mods/compat/{folder}/patches/{name}"), &item.from)
            })
            .collect()
    }

    /// What the player should know about patches and about the steps of an installer of the package's own.
    pub(super) fn note(&self, items: &[install::Item]) -> Option<String> {
        // A raw archive entry, named by the hash it has in the archive.
        let raw = items.iter().any(|i| {
            install::file_part(&i.rel)
                .strip_prefix("hash_")
                .is_some_and(|hash| hash.len() >= 8 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        });
        if self.staged.is_empty() && self.refused.is_empty() && !raw {
            return None;
        }
        let mut note = Vec::new();
        if !self.staged.is_empty() {
            note.push(format!(
                "Staged {} LCP1 patch file(s) as a Native virtual overlay. Game files are not changed, and Native skips a patch that does not match them.",
                self.staged.len()
            ));
        }
        if !self.refused.is_empty() {
            note.push(format!("Not applied: {}.", self.refused.join(", ")));
        }
        if raw
            || items
                .iter()
                .any(|i| install::has_extension(&i.rel, &["exe", "cmd", "bat", "ps1"]))
        {
            note.push(
                "Tequila does not run external RPF archive patching steps (installer scripts, patchers such as openrage-cli.exe, raw hash_* assets), so animations or models that need an RPF9 rebuild stay stock."
                    .into(),
            );
        }
        Some(note.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(base: &Path, rel: &str, data: &[u8]) -> Result<()> {
        let path = base.join(rel);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, data)?;
        Ok(())
    }

    fn patch(new: &[u8]) -> Vec<u8> {
        let path = b"levels.rpf";
        let mut data = lcp1::MAGIC.to_vec();
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&(path.len() as u16).to_le_bytes());
        data.extend_from_slice(path);
        data.extend_from_slice(&64u64.to_le_bytes());
        data.extend_from_slice(&(new.len() as u32).to_le_bytes());
        data.extend_from_slice(&[0; 32]);
        data.extend_from_slice(&Sha256::digest(new));
        data.extend_from_slice(new);
        data
    }

    fn files(root: &Path) -> Result<Vec<String>> {
        let lib = read(root)?;
        Ok(lib.packages[&lib.last].files.keys().cloned().collect())
    }

    #[test]
    fn a_patch_goes_under_compat_and_leaves_with_the_package() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let src = root.join("in/pack");
        put(&src, "Extra/models.patch", &patch(b"new"))?;
        let shown = preview(root, std::slice::from_ref(&src))?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        assert_eq!(shown.notes.len(), 1, "{:?}", shown.notes);
        assert!(shown.notes[0].contains("Staged 1 LCP1 patch"));
        assert!(!shown.notes[0].contains("does not run"));
        add(root, &[src], false, None)?;
        let id = read(root)?.last;
        assert!(id.starts_with("patch-"), "{id}");
        let rel = format!("mods/compat/{id}/patches/models.patch");
        assert_eq!(files(root)?, [rel.clone()]);
        assert_eq!(fs::read(root.join(&rel))?, patch(b"new"));
        action(root, "toggle", &id, "")?;
        assert!(!root.join(&rel).exists());
        action(root, "toggle", &id, "")?;
        assert!(root.join(&rel).is_file());
        action(root, "remove", &id, "")?;
        assert!(!root.join(&rel).exists());
        Ok(())
    }

    #[test]
    fn damaged_and_foreign_patches_are_said_to_be_not_applied() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let src = root.join("in/pack");
        let mut damaged = patch(b"new");
        *damaged.last_mut().unwrap() ^= 1;
        put(&src, "a.luau", b"-- script")?;
        put(&src, "damaged.patch", &damaged)?;
        put(&src, "source.patch", b"--- a\n+++ b\n")?;
        let shown = preview(root, &[src])?;
        let targets: Vec<_> = shown.packages[0]
            .files
            .iter()
            .map(|f| f.0.as_str())
            .collect();
        assert_eq!(targets, ["scripts/a.luau", "scripts/source.patch"]);
        assert!(
            shown.notes[0].contains("Not applied: damaged.patch"),
            "{:?}",
            shown.notes
        );
        assert!(shown.notes[0].contains("source.patch (not an LCP1 patch)"));
        Ok(())
    }

    #[test]
    fn an_external_installer_is_warned_about_and_not_installed() -> Result<()> {
        for extra in [
            "Patcher/openrage-cli.exe",
            "setup.ps1",
            "INSTALL.cmd",
            "Data/anim/hash_19dc9ca93065a31a",
        ] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            let src = root.join("in/pack");
            put(&src, "Extra/a.luau", b"-- script")?;
            put(&src, "Extra/a.patch", &patch(b"new"))?;
            put(&src, extra, b"x")?;
            let shown = preview(root, &[src])?;
            assert!(
                shown
                    .notes
                    .iter()
                    .any(|n| n.contains("does not run external RPF")),
                "{extra}: {:?}",
                shown.notes
            );
            assert!(
                shown.packages[0]
                    .files
                    .iter()
                    .all(|f| !install::has_extension(&f.0, install::PROGRAMS)),
                "{extra}"
            );
        }
        // (An installer script alone says nothing about archives.)
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("in/pack");
        put(&src, "a.luau", b"-- script")?;
        put(&src, "INSTALL.cmd", b"x")?;
        let shown = preview(dir.path(), &[src])?;
        assert!(
            shown.notes.iter().all(|n| !n.contains("RPF")),
            "{:?}",
            shown.notes
        );
        Ok(())
    }

    #[test]
    fn sounds_a_script_names_go_with_it_to_scripts() -> Result<()> {
        for native in [false, true] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            if native {
                put(root, "native/vise_core.dll", b"installed")?;
            }
            let src = root.join("in/pack");
            put(
                &src,
                "Release/Extra/move.luau",
                b"play('clips/' .. name) vise.audio.play_at(\"sounds/\" .. file)",
            )?;
            put(&src, "Release/Extra/sounds/fire.wav", b"a")?;
            put(&src, "Release/Extra/sounds/deep/loop.ogg", b"b")?;
            put(&src, "Release/Extra/clips/x.ogg", b"c")?;
            put(&src, "Release/Extra/unnamed/y.wav", b"d")?;
            // (Makes another folder the shallowest, as a loader bundled beside it does.)
            put(&src, "Loader/other.luau", b"-- other")?;
            add(root, &[src], false, None)?;
            let expected = [
                "scripts/clips/x.ogg",
                "scripts/move.luau",
                "scripts/sounds/deep/loop.ogg",
                "scripts/sounds/fire.wav",
            ];
            let installed = files(root)?;
            for rel in &expected {
                assert!(installed.iter().any(|f| f == rel), "{rel}: {installed:?}");
                assert_eq!(
                    installed.iter().any(|f| *f == format!("native/{rel}")),
                    native,
                    "{installed:?}"
                );
                assert_eq!(root.join("native").join(rel).is_file(), native);
            }
            assert!(
                !installed.iter().any(|f| f.starts_with("scripts/unnamed/")),
                "{installed:?}"
            );
        }
        Ok(())
    }

    /// Dry run of a real release: `TQ_REAL=a.zip cargo test real_extras -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_extras() -> Result<()> {
        let source = PathBuf::from(std::env::var("TQ_REAL").context("no archive")?);
        for native in [false, true] {
            let dir = tempfile::tempdir()?;
            if native {
                put(dir.path(), "native/vise_core.dll", b"installed")?;
            }
            add(dir.path(), std::slice::from_ref(&source), false, None)?;
            for rel in files(dir.path())? {
                if rel.contains("patch") || rel.contains("web") || rel.contains("hash_") {
                    println!("{rel}");
                }
            }
            println!(
                "{:#?}",
                preview(tempfile::tempdir()?.path(), std::slice::from_ref(&source))?.notes
            );
        }
        Ok(())
    }
}
