//! Whether a mod has to do with the engine's code for its jobs and its lock, which [`super::JOB_HOOKS`] change too. Only then those are left out, and
//! of them only the ones that change or call what the mod has to do with ([`PLACES`]); all of them where that cannot be told.
//!
//! Ours go in after the mods have loaded, and most mods never look at that code. One that does shows it in one of two ways:
//! - it has changed the code while it loaded: [`Before`] compares the program with what it was;
//! - it will look for it later, from a thread of its own: then its file holds an address of that code, or the bytes it knows it by ([`touches`]).
//!
//! VISE loads its plugins later, but where they lie is known, so they and its own files are looked through too ([`Before::vise`]).
//!
//! Where neither can be told (a file that cannot be read or that unpacks itself, a proxy that loads further plugins, a client of ViceHook's that loads only
//! once ours are in) the answer is yes, for all of them, as it was for every mod before. A plugin host counts by itself and the `.asi` files beside it.
//! It is a heuristic: a mod that makes up an address as it runs is not seen. `LARP_MODS_KEEP_JOB_HOOKS=0` is for that one.

use std::ops::Range;
use std::path::{Path, PathBuf};

/// Where the game's program wants to be mapped; mods made from a disassembly have such addresses.
const IMAGE_BASE: u64 = 0x1_4000_0000;

// Those of `super::JOB_HOOKS`, by what they are.
const FUTEX: &str = "LARP_JOB_FUTEX";
const JOBS: &str = "LARP_PC_JOB_LOOK";
const SPINS: &str = "LARP_TTAS_SPINFIX";
const JOINWAKE: &str = "LARP_JOIN_WAKE";
const DESC_WAIT: &str = "LARP_JOINWAKE_5DF640";
const RECHECK: &str = "LARP_SYSDEP_LINKED_RECHECK";

/// A piece of the engine's code that ours change or call.
struct Place {
    rva: usize,
    len: usize,
    /// Its first bytes are like no other function's: whoever has them means this one.
    known_by: bool,
    /// Which of [`super::JOB_HOOKS`] change it, call it or count on it: they go for a mod that has to do with it.
    hooks: &'static [&'static str],
}

const fn place(rva: usize, len: usize, known_by: bool, hooks: &'static [&'static str]) -> Place {
    Place { rva, len, known_by, hooks }
}

/// Those of `engine/{futex,jobs,joinwake,spins}.rs`.
const PLACES: [Place; 16] = [
    // The engine's lock. (It begins like many functions.)
    place(0x4B40, 12, false, &[SPINS]),
    // The wait for an event, and the wait for a descriptor.
    place(0x17_84D0, 12, false, &[FUTEX, JOBS, DESC_WAIT]),
    place(0x5D_F600, 81, true, &[DESC_WAIT]),
    // A worker asks for a job, and sleeps. (Without the futex `jobs.rs` takes over the call in the sleep, and that in the wake below.)
    place(0x221_C25C, 5, false, &[JOBS]),
    place(0x221_C3B9, 9, false, &[FUTEX, JOBS, RECHECK]),
    // The pools end: the watch over stranded jobs lets go of them there. (That is none of the hooks; it stays out by itself where the bytes differ.)
    place(0x221_C3F0, 14, false, &[]),
    // The pools and their queues.
    place(0x4D9_D9F0, 33, true, &[JOBS, JOINWAKE]),
    place(0x4D9_DA50, 11, false, &[JOINWAKE]),
    place(0x4D9_DA60, 15, true, &[SPINS, JOINWAKE]),
    place(0x4DA_4200, 60, true, &[FUTEX, JOINWAKE]),
    place(0x4DA_4240, 150, true, &[FUTEX, JOBS, JOINWAKE]),
    place(0x582_CAB0, 21, true, &[JOINWAKE]),
    // The wait for a graph of jobs.
    place(0x509_8940, 5, false, &[JOINWAKE]),
    place(0x509_8990, 9, false, &[JOINWAKE]),
    // (Calls in the above, by which a mod may name them.)
    place(0x5D_F640, 5, false, &[DESC_WAIT]),
    place(0x4DA_42B1, 5, false, &[FUTEX, JOBS]),
];

/// Why ours have to go for something, and which of them.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Clash {
    pub(super) why: String,
    /// Of [`super::JOB_HOOKS`].
    pub(super) hooks: Vec<&'static str>,
}

impl Clash {
    /// Nobody can tell what it does with that code: all of them.
    pub(super) fn all(why: impl Into<String>) -> Self {
        Self { why: why.into(), hooks: super::JOB_HOOKS.to_vec() }
    }

    /// It has to do with the [`PLACES`] at `rvas`: what changes or calls one of those.
    fn at(said: &str, rvas: &[usize]) -> Self {
        let places: Vec<String> = rvas.iter().map(|rva| format!("+{rva:#x}")).collect();
        let of_one = |hook: &&str| PLACES.iter().any(|place| rvas.contains(&place.rva) && place.hooks.contains(hook));
        Self { why: format!("{said} ({})", places.join(", ")), hooks: super::JOB_HOOKS.iter().copied().filter(of_one).collect() }
    }
}

/// So many of a place's first bytes tell it from every other.
const KNOWN: usize = 16;
/// The same written out as text; a pattern there often has gaps further on.
const KNOWN_AS_TEXT: usize = 12;
/// An address below this, without the base, is a number like any other.
const TELLING_RVA: usize = 0x100_0000;
/// Larger than any mod's own code: not read.
const TOO_LARGE: u64 = 256 << 20;

/// The program's [`PLACES`] as they were before any mod.
pub(super) struct Before {
    base: usize,
    code: Vec<Vec<u8>>,
}

impl Before {
    /// `None`: there is no such program at `base`.
    pub(super) fn read(base: usize) -> Option<Self> {
        let end = PLACES.iter().map(|place| place.rva + place.len).max()?;
        if base == 0 || super::mapped_image_size(base).is_none_or(|size| size < end as u64) {
            return None;
        }
        Some(Self { base, code: read(base) })
    }

    /// The places that are not as they were.
    pub(super) fn changed(&self) -> Option<Clash> {
        let changed = changed_places(&self.code, &read(self.base));
        (!changed.is_empty()).then(|| Clash::at("the engine's code for its jobs was changed", &changed))
    }

    /// Why ours have to go for VISE, whose files lie in `dirs`, and for what it loads; empty: they need not.
    pub(super) fn vise(&self, dirs: &[PathBuf]) -> Vec<Clash> {
        if !dirs.iter().any(|dir| dir.join("vise_core.dll").is_file()) {
            return vec![Clash::all("VISE loads plugins of its own, and its files were not found")];
        }
        let mut why = Vec::new();
        let mut files = Vec::new();
        for dir in dirs {
            if !plugins_are_beside(&dir.join("vise.ini")) {
                why.push("VISE loads plugins from another folder".into());
            }
            files.extend(libraries(dir, 0, &mut why).into_iter().filter(|path| vises_own(path)));
            files.extend(libraries(&dir.join("plugins"), PLUGIN_FOLDERS, &mut why));
        }
        let mut clashes: Vec<Clash> = why.into_iter().map(Clash::all).collect();
        clashes.extend(files.iter().filter_map(|path| self.look(path)));
        clashes
    }

    /// Why ours have to go for the mod at `path`; empty: it has nothing to do with them.
    pub(super) fn clashes(&self, path: &Path) -> Vec<Clash> {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if super::ASI_HOSTS.iter().any(|host| name.eq_ignore_ascii_case(host)) {
            // (What it loads in its turn are the `.asi` files beside it. Without any, only the host itself counts.)
            let mut why = Vec::new();
            let beside = path.parent().map_or_else(Vec::new, |dir| libraries(dir, 0, &mut why));
            let mut clashes: Vec<Clash> = why.into_iter().map(Clash::all).collect();
            let files = std::iter::once(path.to_owned()).chain(beside.into_iter().filter(|path| super::has_ext(path, "asi")));
            clashes.extend(files.filter_map(|path| self.look(&path)));
            return clashes;
        }
        if super::vicehook::legacy_scanner(path) {
            return vec![Clash::all(format!("{name} loads what is in the mods folder itself"))];
        }
        if name.eq_ignore_ascii_case("sixm_host.dll") && path.with_file_name("sixm-mods").exists() {
            return vec![Clash::all(format!("{name} loads what is in sixm-mods"))];
        }
        self.look(path).into_iter().collect()
    }

    /// As [`Self::clashes`], by what is in the file alone.
    fn look(&self, path: &Path) -> Option<Clash> {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let file = match std::fs::metadata(path) {
            Ok(data) if data.len() > TOO_LARGE => return Some(Clash::all(format!("{name} is too large to look through"))),
            Ok(_) => std::fs::read(path),
            Err(why) => Err(why),
        };
        match file {
            Ok(file) => touches(&file, &self.code).map(|clash| Clash { why: format!("{name} {}", clash.why), ..clash }),
            Err(why) => Some(Clash::all(format!("{name} could not be read ({why})"))),
        }
    }
}

/// The DLL that Windows loads for the game and that starts VISE.
pub(super) const VISE_PROXY: &str = "xinput1_4.dll";
/// A plugin may bring libraries along, in folders of its own: so deep they are looked for.
const PLUGIN_FOLDERS: usize = 8;

/// Whether every [`VISE_PROXY`] in `dirs` is VISE's, and there is one.
pub(super) fn vise_starts_from(dirs: &[PathBuf]) -> bool {
    let mut proxies = dirs.iter().map(|dir| dir.join(VISE_PROXY)).filter(|path| path.is_file()).peekable();
    proxies.peek().is_some()
        && proxies.all(|path| {
            std::fs::metadata(&path).is_ok_and(|data| data.len() <= TOO_LARGE)
                && std::fs::read(&path).is_ok_and(|file| memchr::memmem::find(&file, b"vise_core_bootstrap\0").is_some())
        })
}

/// Whether `path` is a library that comes with VISE and lies beside its core.
fn vises_own(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    ["vise_core.dll", "vicehook.dll", VISE_PROXY].contains(&name.as_str()) || (name.starts_with("vise_") && name.ends_with("_hook.dll"))
}

/// Whether VISE with these settings loads its plugins from `plugins` beside it, as it does without any.
fn plugins_are_beside(settings: &Path) -> bool {
    let text = match std::fs::read(settings) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(why) => return why.kind() == std::io::ErrorKind::NotFound,
    };
    text.lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| key.trim().eq_ignore_ascii_case("plugins_dir"))
        .all(|(_, dir)| dir.trim().trim_matches(['"', '\'']).trim_end_matches(['/', '\\']).eq_ignore_ascii_case("plugins"))
}

/// The DLLs and ASIs in `dir` and so many `folders` deep in it, but for disabled ones. What cannot be listed is added to `why`.
fn libraries(dir: &Path, folders: usize, why: &mut Vec<String>) -> Vec<PathBuf> {
    let entries = match std::fs::read_dir(dir).and_then(Iterator::collect::<Result<Vec<_>, _>>) {
        Ok(entries) => entries,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                why.push(format!("{} could not be listed ({error})", dir.display()));
            }
            return Vec::new();
        }
    };
    let mut found = Vec::new();
    for path in entries.into_iter().map(|entry| entry.path()) {
        if path.is_dir() {
            if path.file_name().is_some_and(|name| larp_modman::is_disabled_dir(&name.to_string_lossy())) {
                continue;
            }
            if folders > 1 {
                found.extend(libraries(&path, folders - 1, why));
            } else if folders == 1 {
                why.push(format!("{} is too deep to look through", path.display()));
            }
        } else if super::has_ext(&path, "dll") || super::has_ext(&path, "asi") {
            found.push(path);
        }
    }
    found
}

fn read(base: usize) -> Vec<Vec<u8>> {
    // SAFETY: inside the mapped program's code, as `Before::read` has checked.
    PLACES.iter().map(|place| unsafe { std::slice::from_raw_parts((base + place.rva) as *const u8, place.len) }.to_vec()).collect()
}

fn changed_places(before: &[Vec<u8>], now: &[Vec<u8>]) -> Vec<usize> {
    PLACES.iter().zip(before.iter().zip(now)).filter(|(_, (before, now))| before != now).map(|(place, _)| place.rva).collect()
}

/// What in the DLL `file` has to do with the [`PLACES`], whose bytes are `code`.
fn touches(file: &[u8], code: &[Vec<u8>]) -> Option<Clash> {
    match unpacks_itself(file) {
        None => return Some(Clash::all("is no DLL that can be looked through")),
        Some(true) => return Some(Clash::all("unpacks itself, so nobody can tell what it changes")),
        Some(false) => {}
    }
    let mut wanted: Vec<(Vec<u8>, usize)> = Vec::new();
    for (place, code) in PLACES.iter().zip(code) {
        wanted.push(((IMAGE_BASE + place.rva as u64).to_le_bytes().to_vec(), place.rva));
        if place.rva >= TELLING_RVA {
            wanted.push(((place.rva as u32).to_le_bytes().to_vec(), place.rva));
        }
        if place.known_by {
            wanted.push((code[..KNOWN.min(code.len())].to_vec(), place.rva));
            let text = |upper: bool| {
                let bytes: Vec<String> = code[..KNOWN_AS_TEXT].iter().map(|b| if upper { format!("{b:02X}") } else { format!("{b:02x}") }).collect();
                bytes.join(" ").into_bytes()
            };
            wanted.extend([(text(true), place.rva), (text(false), place.rva)]);
        }
    }
    let found = find_all(file, unwind_data(file), &wanted);
    (!found.is_empty()).then(|| Clash::at("knows the engine's code for its jobs", &found))
}

/// The numbers that go with those of `wanted` (two bytes or more each) found in `data`, each once, in one pass. What begins in `but` does not count.
fn find_all(data: &[u8], but: Option<Range<usize>>, wanted: &[(Vec<u8>, usize)]) -> Vec<usize> {
    let mut begins = vec![false; 1 << 16];
    for (bytes, _) in wanted {
        begins[usize::from(u16::from_le_bytes([bytes[0], bytes[1]]))] = true;
    }
    let mut found = Vec::new();
    for (at, two) in data.windows(2).enumerate() {
        if !begins[usize::from(u16::from_le_bytes([two[0], two[1]]))] || but.as_ref().is_some_and(|but| but.contains(&at)) {
            continue;
        }
        for (bytes, rva) in wanted {
            if !found.contains(rva) && data[at..].starts_with(bytes) {
                found.push(*rva);
            }
        }
    }
    found.sort_unstable();
    found
}

/// A section to be run.
const RUN: u32 = 0x2000_0000;

/// What a section's header says.
struct Section<'a> {
    name: &'a [u8],
    size: u32,
    in_file: u32,
    offset: u32,
    flags: u32,
}

impl Section<'_> {
    /// Where in the file it says it lies.
    fn raw(&self) -> Range<usize> {
        let start = self.offset as usize;
        start..start.saturating_add(self.in_file as usize)
    }
}

/// The sections of the DLL `file`; `None`: it is no DLL, or its headers cannot be followed.
fn sections(file: &[u8]) -> Option<Vec<Section<'_>>> {
    let word = |at: usize| Some(u32::from_le_bytes(file.get(at..at.checked_add(4)?)?.try_into().ok()?));
    let half = |at: usize| Some(usize::from(u16::from_le_bytes(file.get(at..at.checked_add(2)?)?.try_into().ok()?)));
    let header = word(0x3C)? as usize;
    if !file.starts_with(b"MZ") || file.get(header..header.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let first = header + 24 + half(header + 20)?;
    (0..half(header + 6)?)
        .map(|section| {
            let at = first + section * 40;
            Some(Section { name: file.get(at..at + 8)?, size: word(at + 8)?, in_file: word(at + 16)?, offset: word(at + 20)?, flags: word(at + 36)? })
        })
        .collect()
}

/// Where in the DLL `file` its `.pdata` lies, the table by which its own functions are unwound: numbers of places in its own code, one of which now and
/// then reads as one of the engine's (VISE's: +0x4da4200). `None` where the headers do not say it plainly: then the whole file is looked through.
fn unwind_data(file: &[u8]) -> Option<Range<usize>> {
    let sections = sections(file)?;
    let table = sections.iter().find(|section| section.name == b".pdata\0\0" && section.flags & RUN == 0)?;
    let at = table.raw();
    // (One said to lie past the end, or over another section, is nothing to go by.)
    let alone = sections.iter().filter(|other| !std::ptr::eq(*other, table) && other.in_file != 0).all(|other| {
        let other = other.raw();
        other.end <= at.start || other.start >= at.end
    });
    (alone && at.end <= file.len()).then_some(at)
}

/// Whether the code of the DLL `file` is made only as it runs: a section to be run that is empty in the file, or that may be written.
/// `None`: it is no DLL.
fn unpacks_itself(file: &[u8]) -> Option<bool> {
    const WRITE: u32 = 0x8000_0000;
    Some(sections(file)?.iter().any(|s| s.flags & RUN != 0 && (s.flags & WRITE != 0 || (s.size != 0 && s.in_file == 0))))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DLL with one section of these flags, `text` in it.
    fn dll(flags: u32, in_file: u32, text: &[u8]) -> Vec<u8> {
        let mut file = vec![0; 0x200];
        file[..2].copy_from_slice(b"MZ");
        file[0x3C] = 0x80;
        file[0x80..0x84].copy_from_slice(b"PE\0\0");
        file[0x86] = 1;
        file[0x94] = 0xF0;
        let section = 0x80 + 24 + 0xF0;
        file[section + 8..section + 12].copy_from_slice(&0x1000u32.to_le_bytes());
        file[section + 16..section + 20].copy_from_slice(&in_file.to_le_bytes());
        file[section + 36..section + 40].copy_from_slice(&flags.to_le_bytes());
        file.extend(text);
        file
    }

    const CODE: u32 = 0x6000_0020;

    /// Bytes for each place, no two alike.
    fn code() -> Vec<Vec<u8>> {
        PLACES.iter().enumerate().map(|(n, place)| (0..place.len).map(|i| (0x41 + n * 7 + i * 13) as u8).collect()).collect()
    }

    fn in_a_mod(text: &[u8]) -> Option<Clash> {
        touches(&dll(CODE, 0x200, text), &code())
    }

    /// A DLL of these sections (name, flags, what is in it), each 0x200 bytes of the file.
    fn image(sections: &[(&[u8; 8], u32, &[u8])]) -> Vec<u8> {
        let mut file = dll(0, 0, b"");
        file[0x86] = sections.len() as u8;
        for (n, &(name, flags, bytes)) in sections.iter().enumerate() {
            let at = 0x80 + 24 + 0xF0 + n * 40;
            let offset = file.len() as u32;
            file[at..at + 8].copy_from_slice(name);
            for (field, value) in [(8, 0x200), (16, 0x200), (20, offset), (36, flags)] {
                file[at + field..at + field + 4].copy_from_slice(&u32::to_le_bytes(value));
            }
            let mut held = bytes.to_vec();
            held.resize(0x200, 0);
            file.extend(held);
        }
        file
    }

    #[test]
    fn a_mod_that_knows_nothing_of_the_jobs_is_harmless() {
        assert_eq!(in_a_mod(b"a phone, its pictures and GetModuleHandleW"), None);
        // An address of something else, and small numbers that only look like one of ours.
        assert_eq!(in_a_mod(&(IMAGE_BASE + 0x1A3_0100).to_le_bytes()), None);
        assert_eq!(in_a_mod(&0x4B40u32.to_le_bytes()), None);
        // The lock begins as many functions do.
        assert_eq!(in_a_mod(&code()[0]), None);
    }

    #[test]
    fn a_mod_that_names_the_jobs_code_is_told() {
        let code = code();
        for (place, code) in PLACES.iter().zip(&code) {
            let said = format!("{:#x}", place.rva);
            let by_address = in_a_mod(&(IMAGE_BASE + place.rva as u64).to_le_bytes()).unwrap();
            assert!(by_address.why.contains(&said), "{}", by_address.why);
            if place.rva >= TELLING_RVA {
                assert!(in_a_mod(&(place.rva as u32).to_le_bytes()).is_some(), "{said}");
            }
            if place.known_by {
                assert!(in_a_mod(&code[..KNOWN.min(code.len())]).is_some(), "{said}");
                let text: Vec<String> = code.iter().take(KNOWN_AS_TEXT).map(|b| format!("{b:02X}")).collect();
                let text = format!("{} ? ? E8", text.join(" "));
                assert!(in_a_mod(text.as_bytes()).is_some() && in_a_mod(text.to_lowercase().as_bytes()).is_some(), "{said}");
            }
        }
    }

    #[test]
    fn an_address_among_the_unwind_data_is_a_chance() {
        const READ: u32 = 0x4000_0040;
        let number = 0x4DA_4200u32.to_le_bytes();
        let chance = image(&[(b".text\0\0\0", CODE, b"menu"), (b".pdata\0\0", READ, &number)]);
        assert_eq!(touches(&chance, &code()), None);
        // Where the headers cannot be gone by (the table said to lie past the end), all of the file is looked through.
        let mut broken = chance;
        let size = 0x80 + 24 + 0xF0 + 40 + 16;
        broken[size..size + 4].copy_from_slice(&0x10_0000u32.to_le_bytes());
        assert!(touches(&broken, &code()).is_some());
    }

    #[test]
    fn the_same_address_among_the_code_or_the_data_is_meant() {
        const READ: u32 = 0x4000_0040;
        let number = 0x4DA_4200u32.to_le_bytes();
        for (name, flags) in [(b".text\0\0\0", CODE), (b".rdata\0\0", READ)] {
            let meant = image(&[(name, flags, &number), (b".pdata\0\0", READ, b"")]);
            let clash = touches(&meant, &code()).unwrap();
            assert!(clash.why.contains("0x4da4200"), "{}", clash.why);
        }
    }

    #[test]
    fn only_what_has_to_do_with_a_place_goes_for_it() {
        let lock = (IMAGE_BASE + 0x4B40).to_le_bytes();
        let wait = (IMAGE_BASE + 0x5D_F640).to_le_bytes();
        assert_eq!(in_a_mod(&lock).unwrap().hooks, [SPINS]);
        assert_eq!(in_a_mod(&wait).unwrap().hooks, [DESC_WAIT]);
        assert_eq!(in_a_mod(&[lock, wait].concat()).unwrap().hooks, [SPINS, DESC_WAIT]);
        // Each name of a place is one that can be left out, and each that can be has a place.
        assert!(PLACES.iter().flat_map(|place| place.hooks).all(|hook| super::super::JOB_HOOKS.contains(hook)));
        assert!(super::super::JOB_HOOKS.iter().all(|hook| PLACES.iter().any(|place| place.hooks.contains(hook))));
        // Where `jobs.rs` puts its calls it has to go with a mod: over other bytes it stops the start.
        for rva in [0x221_C25C, 0x221_C3B9, 0x4DA_4240, 0x4DA_42B1] {
            assert!(PLACES.iter().any(|place| place.rva == rva && place.hooks.contains(&JOBS)), "+{rva:#x}");
        }
    }

    #[test]
    fn what_cannot_be_looked_through_counts_as_a_clash() {
        assert!(touches(b"", &code()).is_some());
        assert!(touches(b"MZ, but no program", &code()).is_some());
        assert!(touches(&dll(CODE, 0, b""), &code()).unwrap().why.contains("unpacks"));
        assert!(touches(&dll(CODE | 0x8000_0000, 0x200, b""), &code()).unwrap().why.contains("unpacks"));
        assert_eq!(touches(b"", &code()).unwrap().hooks, super::super::JOB_HOOKS);
        // Data may be empty in the file and written.
        assert_eq!(touches(&dll(0xC000_0080, 0, b""), &code()), None);
    }

    #[test]
    fn the_files_of_mods_are_read() {
        let folder = std::env::temp_dir().join(format!("tequila-job-code-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let before = Before { base: 0, code: code() };
        let clash = |name: &str, bytes: &[u8]| {
            let path = folder.join(name);
            std::fs::write(&path, bytes).unwrap();
            before.clashes(&path)
        };
        let phone = clash("phonemod-v5.2.1.dll", &dll(CODE, 0x200, b"phone"));
        let jobs = clash("jobs.asi", &dll(CODE, 0x200, &0x4DA_4240u32.to_le_bytes()));
        let gone = before.clashes(&folder.join("gone.dll"));
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(phone.is_empty(), "{phone:?}");
        assert!(jobs[0].why.starts_with("jobs.asi knows"));
        assert!(gone[0].why.contains("could not be read"));
    }

    #[test]
    fn a_plugin_host_counts_with_what_lies_beside_it() {
        let folder = std::env::temp_dir().join(format!("tequila-job-asi-host-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let before = Before { base: 0, code: code() };
        let host = folder.join("ViceHook.dll");
        std::fs::write(&host, harmless()).unwrap();
        let alone = before.clashes(&host);
        std::fs::write(folder.join("menu.asi"), harmless()).unwrap();
        let with_a_menu = before.clashes(&host);
        std::fs::write(folder.join("jobs.asi"), jobs()).unwrap();
        let with_jobs = before.clashes(&host);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!((alone, with_a_menu), (vec![], vec![]));
        assert!(with_jobs.len() == 1 && with_jobs[0].why.starts_with("jobs.asi knows"), "{with_jobs:?}");
    }

    #[test]
    fn what_loads_others_is_a_clash_and_an_input_mod_is_none() {
        let folder = std::env::temp_dir().join(format!("tequila-job-hosts-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let before = Before { base: 0, code: code() };
        let clash = |name: &str, text: &[u8]| {
            let path = folder.join(name);
            std::fs::write(&path, dll(CODE, 0x200, text)).unwrap();
            before.clashes(&path)
        };
        let wide: Vec<u8> = "LARP_MODS_DISABLE".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let scanner = [&wide[..], b"\0FindFirstFileW\0LoadLibraryW\0"].concat();
        let (scans, renamed) = (clash("xinput1_4.dll", &scanner), clash("other.dll", &scanner));
        let (pad, controls) = (clash("XInput1_4.dll", b"XInputGetState"), clash("PC Controls.asi", b"GetRawInputData\0LoadLibraryW\0"));
        let alone = clash("sixm_host.dll", b"host");
        std::fs::create_dir(folder.join("sixm-mods")).unwrap();
        let with_mods = clash("sixm_host.dll", b"host");
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(scans[0].why.contains("mods folder"));
        assert_eq!([renamed, pad, controls, alone], [vec![], vec![], vec![], vec![]]);
        assert!(with_mods[0].why.contains("sixm-mods"));
    }

    /// What is said of a VISE with these files; its core is there too.
    fn vise_with(test: &str, files: &[(&str, &[u8])]) -> Vec<String> {
        let folder = std::env::temp_dir().join(format!("tequila-job-vise-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let core = dll(CODE, 0x200, b"core");
        for (name, bytes) in [("vise_core.dll", &core[..])].iter().chain(files) {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        let why = Before { base: 0, code: code() }.vise(std::slice::from_ref(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
        why.into_iter().map(|clash| clash.why).collect()
    }

    fn harmless() -> Vec<u8> {
        dll(CODE, 0x200, b"menu")
    }

    fn jobs() -> Vec<u8> {
        dll(CODE, 0x200, &0x4DA_4240u32.to_le_bytes())
    }

    #[test]
    fn vise_with_harmless_plugins_is_no_clash() {
        let plain = harmless();
        let why = vise_with("plain", &[("ViceHook.dll", &plain), ("xinput1_4.dll", &plain), ("plugins/vise-menu.asi", &plain), ("vise.ini", b"[vise]\nplugins_dir = plugins\n")]);
        assert_eq!(why, Vec::<String>::new());
    }

    #[test]
    fn a_plugin_of_vise_that_knows_the_jobs_is_a_clash() {
        let why = vise_with("plugin", &[("plugins/Jobs.ASI", &jobs())]);
        assert!(why.len() == 1 && why[0].starts_with("Jobs.ASI knows"), "{why:?}");
    }

    #[test]
    fn a_library_a_plugin_of_vise_brings_along_is_looked_through() {
        let why = vise_with("deep", &[("plugins/modmee.asi", &harmless()), ("plugins/modmee_core/core.dll", &jobs())]);
        assert!(why.len() == 1 && why[0].starts_with("core.dll knows"), "{why:?}");
    }

    #[test]
    fn vises_own_libraries_are_looked_through() {
        for name in ["ViceHook.dll", "vise_kelvaroq_hook.dll"] {
            let why = vise_with("own", &[(name, &jobs())]);
            assert!(why.len() == 1 && why[0].starts_with(&format!("{name} knows")), "{why:?}");
        }
    }

    #[test]
    fn a_disabled_plugin_of_vise_is_no_clash() {
        assert_eq!(vise_with("disabled", &[("plugins/.disabled/jobs.asi", &jobs())]), Vec::<String>::new());
    }

    #[test]
    fn vise_with_plugins_elsewhere_is_a_clash() {
        let why = vise_with("elsewhere", &[("vise.ini", b"[vise]\r\nPlugins_Dir = 'D:/other'\r\n")]);
        assert!(why.len() == 1 && why[0].contains("another folder"), "{why:?}");
    }

    #[test]
    fn vise_whose_files_are_not_found_is_a_clash() {
        let why = Before { base: 0, code: code() }.vise(&[]);
        assert!(why.len() == 1 && why[0].why.contains("not found"), "{why:?}");
    }

    #[test]
    fn a_changed_place_is_found() {
        let (before, mut now) = (code(), code());
        assert!(changed_places(&before, &now).is_empty());
        let at = PLACES.iter().position(|place| place.rva == 0x4DA_4240).unwrap();
        now[at][3] ^= 1;
        assert_eq!(changed_places(&before, &now), [0x4DA_4240]);
        // Every one of them, not the first only.
        now[0][0] ^= 1;
        assert_eq!(changed_places(&before, &now), [0x4B40, 0x4DA_4240]);
        // Too small for the game's program, as this one is, or none at all.
        assert!(Before::read(0).is_none());
    }

    /// Whoever adds a hook there names it below, and so has it watched.
    #[test]
    fn every_hook_in_the_jobs_code_is_one_of_the_places() {
        let sources = [
            include_str!("../engine/futex.rs"),
            include_str!("../engine/joinwake.rs"),
            include_str!("../engine/jobs.rs"),
            include_str!("../engine/spins.rs"),
        ];
        let mut hooked: Vec<&str> = Vec::new();
        for source in sources {
            for call in ["larp_loader::detour(", "larp_loader::replace(", "larp_loader::call_site(", "larp_loader::call_stub(", "callhook::hook_entry("] {
                for (at, _) in source.match_indices(call) {
                    let place = source[at + call.len()..].trim_start().strip_prefix("base + ").unwrap();
                    hooked.push(&place[..place.find(',').unwrap()]);
                }
            }
        }
        hooked.sort_unstable();
        let known = ["DESC_WAIT_CALL", "SHUTDOWN", "SYSDEP_WAIT", "SYSDEP_WAKE", "WAIT_END", "WAIT_RESET", "call.at", "fixes.critical_lock.rva", "fixes.mpmc_pop.rva"];
        assert_eq!(hooked, known);
    }

    /// Every place ours change is watched.
    #[test]
    fn the_places_are_those_of_the_engine() {
        let sources =
            [include_str!("../engine/futex.rs"), include_str!("../engine/joinwake.rs"), include_str!("../engine/jobs.rs")].concat().replace('_', "").to_lowercase();
        let watched = |rva: usize| PLACES.iter().any(|place| (place.rva..place.rva + place.len).contains(&rva));
        for name in ["sysdepwake", "sysdepwait", "waitreset", "waitend", "createpool", "poolpop", "queueempty", "queuepop", "signalpending", "wakeworkers",
            "descwaitfn", "descwaitcall", "waitthunk", "asks", "sleeps", "wakes", "shutdown"]
        {
            let constant = [format!("const {name}: usize = 0x"), format!("const {name}: call = call {{ at: 0x")];
            let digits = constant.iter().find_map(|c| sources.split_once(c.as_str())).unwrap_or_else(|| panic!("{name} is gone")).1;
            let digits = &digits[..digits.find(|c: char| !c.is_ascii_hexdigit()).unwrap()];
            assert!(watched(usize::from_str_radix(digits, 16).unwrap()), "{name} +{digits}");
        }
        let fixes = larp_game::hooks::hooks(crate::title::BUILD).unwrap().spin_fixes.unwrap();
        for function in [fixes.critical_lock, fixes.mpmc_pop] {
            assert!(watched(function.rva), "+{:x}", function.rva);
        }
    }
}
