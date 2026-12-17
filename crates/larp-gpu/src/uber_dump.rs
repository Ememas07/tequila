//! W11 constant observations (`LARP_UBER_DUMP=<path>`): what a profile for
//! `LARP_UBER_CONSTS_SPEC` ([`crate::uber_spec`]) is made of.
//!
//! Word resolution follows larp-more-better v0.6.3 (uber_dump.rs,
//! GPL-3.0-or-later): a watched constant-view word is read only where the
//! guard of a twin could read it ([`crate::uber_guard::read_word`]), never
//! from GPU-owned or GPU-written title memory; such a word is counted as
//! skipped instead, and a profile refuses it.
//!
//! For each compute and pixel program bound, each root constant it reads and
//! each dword it loads from a fixed place of a table constant view is a
//! location; each command counts the value found there (the eight most
//! common kept, the rest as overflow). The file is rewritten whole, one
//! `larp-w11-v1` JSON line per location, by a background thread every
//! [`FLUSH_EVERY`] (started by the first observation) and by [`flush`].
//!
//! The draw path observes each bound command (`crate::draw::State::bind`):
//! a program's watched words are found once a thread ([`stage_words`]),
//! each constant view once a command, and a command's counts are added
//! under one lock.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::pipeline::host::Stage;
use crate::uber_guard::{BoundCbv, ConstKind, Hazards, Outcome};

pub(crate) const DUMP_ENV: &str = "LARP_UBER_DUMP";
pub(crate) const SCHEMA: &str = "larp-w11-v1";
/// Distinct values kept per location, as the profile expects.
pub(crate) const VALUES: usize = 8;
/// Dwords watched of one constant view, and locations of one program: the
/// heaviest programs read many hundred; a profile needs the first.
pub(crate) const VIEW_DWORDS: u32 = 64;
pub(crate) const STAGE_WORDS: usize = 256;
/// Locations kept in all: past this a new location is not watched.
pub(crate) const LOCATIONS: usize = 1 << 18;
/// Short enough that a one-minute run is written several times over.
const FLUSH_EVERY: Duration = Duration::from_secs(10);

/// The program stages a profile admits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ProgramStage {
    Cs,
    Ps,
}

impl ProgramStage {
    fn of(stage: &str) -> Option<Self> {
        match stage {
            "compute" => Some(Self::Cs),
            "pixel" => Some(Self::Ps),
            _ => None,
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::Cs => "cs",
            Self::Ps => "ps",
        }
    }
}

/// One watched word: a root constant (`table_slot`: the title's root
/// parameter, `byte_off`: its dword) or a dword of a table's constant view
/// (`entry_idx`: the view's entry in table `table_slot`, `byte_off`: bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Word {
    pub(crate) kind: ConstKind,
    pub(crate) table_slot: u8,
    pub(crate) ud_index: u8,
    pub(crate) entry_idx: u16,
    pub(crate) byte_off: u32,
}

/// What one command found at a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    Value(u32),
    /// The GPU writes it, or may: a guard could never read it.
    GpuWritten,
    /// Not bound, outside its view, or not CPU-visible.
    Unmapped,
}

impl From<Result<u32, Outcome>> for Seen {
    fn from(read: Result<u32, Outcome>) -> Self {
        match read {
            Ok(value) => Seen::Value(value),
            Err(Outcome::GpuWritten | Outcome::CopyOverlap | Outcome::Repeat) => Seen::GpuWritten,
            Err(_) => Seen::Unmapped,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Location {
    hash: u64,
    stage: ProgramStage,
    word: Word,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Counts {
    draws: u64,
    gpu_written: u64,
    unmapped: u64,
    /// At most [`VALUES`], each value once.
    values: Vec<(u32, u64)>,
    overflow: u64,
}

impl Counts {
    fn add(&mut self, seen: Seen) {
        self.draws += 1;
        match seen {
            Seen::GpuWritten => self.gpu_written += 1,
            Seen::Unmapped => self.unmapped += 1,
            Seen::Value(v) => {
                if let Some(slot) = self.values.iter_mut().find(|(value, _)| *value == v) {
                    slot.1 += 1;
                } else if self.values.len() < VALUES {
                    self.values.push((v, 1));
                } else {
                    self.overflow += 1;
                }
            }
        }
    }
}

#[derive(Default)]
struct Observed {
    at: BTreeMap<Location, Counts>,
    /// Locations refused for lack of room.
    dropped: u64,
}

impl Observed {
    fn add(&mut self, location: Location, seen: Seen) {
        let room = self.at.len() < LOCATIONS;
        match self.at.get_mut(&location) {
            Some(counts) => counts.add(seen),
            None if room => self.at.entry(location).or_default().add(seen),
            None => self.dropped += 1,
        }
    }

    /// One JSON line per location, in location order.
    fn render(&self) -> String {
        let mut out = String::new();
        for (l, c) in &self.at {
            let values: Vec<String> = c.values.iter().map(|(v, n)| format!("[{v},{n}]")).collect();
            out += &format!(
                "{{\"schema\":\"{SCHEMA}\",\"hash\":\"{:016x}\",\"stage\":\"{}\",\"source_kind\":\"{}\",\"slot\":{},\
                 \"ud_index\":{},\"entry_idx\":{},\"cbv_byte_off\":{},\"total_draws\":{},\"gpu_written_skipped\":{},\
                 \"unmapped_or_oob\":{},\"unique_values_capped_8\":[{}],\"overflow_draws\":{}}}\n",
                l.hash,
                l.stage.text(),
                match l.word.kind {
                    ConstKind::Ud => "ud",
                    ConstKind::Cbv => "cbv",
                },
                l.word.table_slot,
                l.word.ud_index,
                l.word.entry_idx,
                l.word.byte_off,
                c.draws,
                c.gpu_written,
                c.unmapped,
                values.join(","),
                c.overflow,
            );
        }
        out
    }
}

static OBSERVED: Mutex<Option<Observed>> = Mutex::new(None);
static COMMANDS: AtomicU64 = AtomicU64::new(0);

/// The file named by [`DUMP_ENV`], if any.
pub(crate) fn path() -> Option<&'static Path> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| {
        let path = std::env::var_os(DUMP_ENV).filter(|p| !p.is_empty()).map(PathBuf::from);
        if let Some(path) = &path {
            tracing::info!(path = %path.display(), "W11 constant observations: dumped ({DUMP_ENV})");
        }
        path
    })
    .as_deref()
}

pub(crate) fn enabled() -> bool {
    path().is_some()
}

/// The words of a program the dump watches: the root constants it reads
/// and the dwords it loads from fixed places of its tables' constant views,
/// at most [`STAGE_WORDS`]. Empty for any stage a profile cannot use.
pub(crate) fn words(stage: &Stage) -> Vec<Word> {
    if ProgramStage::of(stage.shader.stage).is_none() || stage.quad || stage.lean || stage.fallback {
        return Vec::new();
    }
    let t = stage.translated();
    if t.replaced {
        return Vec::new();
    }
    words_of(&t.host)
}

fn words_of(host: &larp_shader::emit::HostShader) -> Vec<Word> {
    let mut words = Vec::new();
    for u in host.user_data.iter().filter(|u| u.root == larp_shader::RootType::Constants) {
        let Ok(ud_index) = u8::try_from(u.index) else { continue };
        words.push(Word { kind: ConstKind::Ud, table_slot: u.slot, ud_index, entry_idx: 0, byte_off: u.dword });
    }
    for &(slot, dword, end, _) in &host.constant_reads {
        // The table's user-data dword: what the profile's `ud_index` names.
        let ud_index = host
            .user_data
            .iter()
            .find(|u| u.slot == slot && u.root == larp_shader::RootType::Table)
            .and_then(|u| u8::try_from(u.index).ok())
            .unwrap_or(0);
        let Ok(entry_idx) = u16::try_from(dword / 8) else { continue };
        for n in 0..end.div_ceil(4).min(VIEW_DWORDS) {
            words.push(Word { kind: ConstKind::Cbv, table_slot: slot, ud_index, entry_idx, byte_off: n * 4 });
        }
    }
    words.sort_unstable();
    words.dedup();
    words.truncate(STAGE_WORDS);
    words
}

/// Counts what one command of `stage` (guest hash `hash`) found at each of
/// `seen`'s words, under one lock.
pub(crate) fn observe_all(hash: &str, stage: &'static str, seen: &[(Word, Seen)]) {
    let (Some(stage), Ok(hash)) = (ProgramStage::of(stage), u64::from_str_radix(hash, 16)) else {
        return;
    };
    if seen.is_empty() {
        return;
    }
    start_flusher();
    let mut observed = OBSERVED.lock().unwrap_or_else(|e| e.into_inner());
    let observed = observed.get_or_insert_with(Observed::default);
    for &(word, seen) in seen {
        observed.add(Location { hash, stage, word }, seen);
    }
}

/// [`words`] of `stage`, found once a thread per program and variant.
fn stage_words(stage: &Stage) -> Arc<[Word]> {
    type Key = (u64, &'static str, u8);
    thread_local! {
        static WORDS: RefCell<HashMap<Key, Arc<[Word]>>> = RefCell::new(HashMap::new());
    }
    let Ok(hash) = u64::from_str_radix(&stage.shader.hash, 16) else {
        return Arc::from(words(stage));
    };
    let key = (hash, stage.shader.stage, u8::from(stage.quad) | u8::from(stage.lean) << 1 | u8::from(stage.fallback) << 2);
    if let Some(words) = WORDS.with_borrow(|w| w.get(&key).cloned()) {
        return words;
    }
    let found: Arc<[Word]> = Arc::from(words(stage));
    WORDS.with_borrow_mut(|w| {
        if w.len() >= 1 << 14 {
            w.clear();
        }
        w.insert(key, Arc::clone(&found));
    });
    found
}

/// What one command found at each of `words`: root constants from
/// `constants`, view dwords read through `cbv` (each table entry resolved
/// once: the words come sorted by slot and entry) as
/// [`crate::uber_guard::read_word`] allows under `hazards`.
fn resolve_words<'a, V>(
    words: &[Word],
    mut constants: impl FnMut(u8) -> Option<&'a [u32]>,
    mut cbv: impl FnMut(u8, u16) -> Option<V>,
    mut read: impl FnMut(&V, u32) -> Seen,
) -> Vec<(Word, Seen)> {
    let mut view: Option<((u8, u16), Option<V>)> = None;
    words
        .iter()
        .map(|&word| {
            let seen = match word.kind {
                ConstKind::Ud => constants(word.table_slot)
                    .and_then(|w| w.get(word.byte_off as usize))
                    .map_or(Seen::Unmapped, |&v| Seen::Value(v)),
                ConstKind::Cbv => {
                    let at = (word.table_slot, word.entry_idx);
                    if view.as_ref().is_none_or(|(of, _)| *of != at) {
                        view = Some((at, cbv(at.0, at.1)));
                    }
                    match view.as_ref().and_then(|(_, v)| v.as_ref()) {
                        Some(v) => read(v, word.byte_off),
                        None => Seen::Unmapped,
                    }
                }
            };
            (word, seen)
        })
        .collect()
}

/// Observes one command of `stage`: each of its [`words`], root constants
/// from `constants` (the title's root parameter → its dwords), view words
/// through `cbv` (table root parameter, entry → the bound view) read only
/// as [`crate::uber_guard::read_word`] allows under `hazards`.
pub(crate) fn observe_stage<'a>(
    stage: &Stage,
    mut constants: impl FnMut(u8) -> Option<&'a [u32]>,
    mut cbv: impl FnMut(u8, u16) -> Option<BoundCbv>,
    hazards: &Hazards<'_>,
) {
    if !enabled() || ProgramStage::of(stage.shader.stage).is_none() {
        return;
    }
    let words = stage_words(stage);
    if words.is_empty() {
        return;
    }
    COMMANDS.fetch_add(1, Relaxed);
    let seen = resolve_words(&words, &mut constants, &mut cbv, |v: &BoundCbv, byte_off| {
        let view = BoundCbv {
            shadow: Arc::clone(&v.shadow),
            title_address: v.title_address,
            byte_len: v.byte_len,
            bound_gpu_va: v.bound_gpu_va,
        };
        crate::uber_guard::read_word(view, byte_off, hazards).into()
    });
    observe_all(&stage.shader.hash, stage.shader.stage, &seen);
}

fn start_flusher() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Relaxed) || path().is_none() {
        return;
    }
    let spawned = std::thread::Builder::new().name("larp-uber-dump".into()).spawn(|| {
        loop {
            std::thread::sleep(FLUSH_EVERY);
            if let Some(Err(e)) = flush() {
                tracing::warn!(error = %e, "W11 constant observations: not written");
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "W11 constant observations: no writer thread, written only when asked");
    }
}

/// Writes every observation so far to [`path`], whole (a temporary file
/// renamed over it). `None` without a dump file; else the lines written.
pub(crate) fn flush() -> Option<std::io::Result<usize>> {
    let path = path()?;
    let (text, lines, dropped) = {
        let observed = OBSERVED.lock().unwrap_or_else(|e| e.into_inner());
        let observed = observed.as_ref()?;
        (observed.render(), observed.at.len(), observed.dropped)
    };
    Some(write_whole(path, text.as_bytes()).map(|()| {
        tracing::info!(
            lines,
            dropped,
            commands = COMMANDS.load(Relaxed),
            path = %path.display(),
            "W11 constant observations: written"
        );
        lines
    }))
}

fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".partial");
    let temporary = PathBuf::from(temporary);
    {
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_shader::emit::UserData;

    fn location(word: Word) -> Location {
        Location { hash: 0x0123_4567_89ab_cdef, stage: ProgramStage::Cs, word }
    }

    fn cbv(byte_off: u32) -> Word {
        Word { kind: ConstKind::Cbv, table_slot: 2, ud_index: 7, entry_idx: 1, byte_off }
    }

    #[test]
    fn gpu_written_and_unmapped_words_are_counted_never_valued() {
        let mut c = Counts::default();
        c.add(Seen::GpuWritten);
        c.add(Seen::Unmapped);
        c.add(Seen::Value(3));
        c.add(Seen::Value(3));
        assert_eq!((c.draws, c.gpu_written, c.unmapped), (4, 1, 1));
        assert_eq!(c.values, [(3, 2)]);
        // Every hazard a guard would refuse is a GPU-written skip.
        for reason in [Outcome::GpuWritten, Outcome::CopyOverlap, Outcome::Repeat] {
            assert_eq!(Seen::from(Err(reason)), Seen::GpuWritten);
        }
        assert_eq!(Seen::from(Err(Outcome::Unmapped)), Seen::Unmapped);
        assert_eq!(Seen::from(Ok(9)), Seen::Value(9));
    }

    #[test]
    fn values_are_capped_at_eight_and_the_rest_overflow() {
        let mut c = Counts::default();
        for v in 0..12 {
            c.add(Seen::Value(v));
        }
        c.add(Seen::Value(0));
        assert_eq!(c.values.len(), VALUES);
        assert_eq!(c.values[0], (0, 2));
        assert_eq!(c.overflow, 4);
        assert_eq!(c.draws, 13);
    }

    #[test]
    fn the_dump_is_a_profile_the_spec_reader_admits() {
        let mut o = Observed::default();
        for _ in 0..99 {
            o.add(location(cbv(8)), Seen::Value(5));
        }
        o.add(location(cbv(8)), Seen::Value(6));
        let ud = Word { kind: ConstKind::Ud, table_slot: 3, ud_index: 4, entry_idx: 0, byte_off: 1 };
        for _ in 0..50 {
            o.add(location(ud), Seen::Value(11));
        }
        // A word the GPU wrote even once is never admitted.
        for _ in 0..50 {
            o.add(location(cbv(12)), Seen::Value(1));
        }
        o.add(location(cbv(12)), Seen::GpuWritten);
        let text = o.render();
        assert_eq!(text.lines().count(), 3);
        assert!(text.lines().all(|l| l.starts_with("{\"schema\":\"larp-w11-v1\",\"hash\":\"0123456789abcdef\"")));
        let profile = crate::uber_spec::profile_of_capped(&text, 10, 8).unwrap();
        assert_eq!((profile.records, profile.rejected), (3, 1));
        let words = profile.assumptions("0123456789abcdef").unwrap().as_slice();
        assert_eq!(words.len(), 2);
        assert!(words.iter().any(|w| w.kind == ConstKind::Cbv && w.byte_off == 8 && w.value == 5 && w.entry_idx == 1));
        assert!(words.iter().any(|w| w.kind == ConstKind::Ud && w.byte_off == 1 && w.value == 11 && w.table_slot == 3));
    }

    #[test]
    fn locations_past_the_cap_are_dropped_not_grown() {
        let mut o = Observed::default();
        for n in 0..LOCATIONS as u32 {
            o.at.insert(location(cbv(n * 4)), Counts::default());
        }
        o.add(location(cbv(u32::MAX - 3)), Seen::Value(1));
        assert_eq!((o.at.len(), o.dropped), (LOCATIONS, 1));
        o.add(location(cbv(0)), Seen::Value(1));
        assert_eq!(o.at[&location(cbv(0))].draws, 1);
    }

    #[test]
    fn watched_words_are_root_constants_and_fixed_view_dwords() {
        let mut host = crate::pipeline::cs_canon::shader(larp_shader::HwStage::Cs, 0);
        host.user_data = vec![
            UserData { index: 4, slot: 3, root: larp_shader::RootType::Constants, dword: 1 },
            UserData { index: 7, slot: 2, root: larp_shader::RootType::Table, dword: 0 },
        ];
        // Table 2, view at dword 8 (entry 1): 10 bytes read at fixed places.
        host.constant_reads = vec![(2, 8, 10, 0), (2, 16, 4096, 3)];
        let words = words_of(&host);
        let ud = words.iter().filter(|w| w.kind == ConstKind::Ud).collect::<Vec<_>>();
        assert_eq!(ud.len(), 1);
        assert_eq!((ud[0].table_slot, ud[0].ud_index, ud[0].byte_off), (3, 4, 1));
        let first: Vec<u32> = words.iter().filter(|w| w.entry_idx == 1 && w.kind == ConstKind::Cbv).map(|w| w.byte_off).collect();
        assert_eq!(first, [0, 4, 8]);
        assert!(words.iter().filter(|w| w.kind == ConstKind::Cbv).all(|w| w.ud_index == 7));
        // A large view is watched up to its first VIEW_DWORDS dwords.
        assert_eq!(words.iter().filter(|w| w.entry_idx == 2).count(), VIEW_DWORDS as usize);
    }

    #[test]
    fn the_file_is_replaced_whole() {
        let dir = std::env::temp_dir().join(format!("larp-uber-dump-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("w11.jsonl");
        write_whole(&path, b"first\n").unwrap();
        write_whole(&path, b"second\n").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second\n");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no partial file left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_command_resolves_each_constant_view_once_and_reads_roots_directly() {
        let ud = Word { kind: ConstKind::Ud, table_slot: 3, ud_index: 4, entry_idx: 0, byte_off: 1 };
        let missing_root = Word { byte_off: 5, ..ud };
        let mut words = vec![ud, missing_root, cbv(0), cbv(4), cbv(8), Word { entry_idx: 2, ..cbv(0) }];
        words.sort_unstable();
        let mut asked = Vec::new();
        let seen = resolve_words(
            &words,
            |slot| (slot == 3).then_some(&[10u32, 11][..]),
            |slot, entry| {
                asked.push((slot, entry));
                // Entry 2 is not bound: its words are unmapped.
                (entry == 1).then_some(100u64)
            },
            // A word the guard refuses (the GPU writes it) is never valued.
            |base, off| if off == 8 { Seen::GpuWritten } else { Seen::Value((*base + u64::from(off)) as u32) },
        );
        assert_eq!(asked, [(2, 1), (2, 2)], "one resolution per bound view");
        let at = |w: Word| seen.iter().find(|(x, _)| *x == w).map(|(_, s)| *s).unwrap();
        assert_eq!(at(ud), Seen::Value(11));
        assert_eq!(at(missing_root), Seen::Unmapped);
        assert_eq!(at(cbv(0)), Seen::Value(100));
        assert_eq!(at(cbv(4)), Seen::Value(104));
        assert_eq!(at(cbv(8)), Seen::GpuWritten);
        assert_eq!(at(Word { entry_idx: 2, ..cbv(0) }), Seen::Unmapped);
        assert_eq!(seen.len(), words.len());
    }

    #[test]
    fn a_minute_long_run_is_written_several_times() {
        assert!(FLUSH_EVERY <= Duration::from_secs(15));
        // Nothing observed of an unknown stage or a hash that is not one.
        observe_all("0123456789abcdef", "vertex", &[(cbv(0), Seen::Value(1))]);
        observe_all("not hex", "compute", &[(cbv(0), Seen::Value(1))]);
        observe_all("0123456789abcdef", "compute", &[]);
        assert!(OBSERVED.lock().unwrap().is_none());
    }
}
