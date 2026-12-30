use super::super::has_avx512;
use super::super::tests::{Rng, engine, race, replaced};
use super::*;
use shader_param_fixture::{Pair, ParamTables, random_case};

type Param = unsafe extern "win64" fn(*const *const *const u8, u16, u32) -> u8;
type OpenHash = unsafe extern "win64" fn(*const u8, u32, *mut u32) -> u8;

fn param(array: *const *const *const u8, count: u16, key: u32) -> u8 {
    // SAFETY: the tests ask for the processor first; tables of their own.
    unsafe { shader_param(array, count, key) }
}

fn open_hash(map: *const u8, key: u32, out: &mut u32) -> u8 {
    // SAFETY: as above.
    unsafe { open_hash_lookup(map, key, out) }
}

#[allow(dead_code)]
mod shader_param_fixture {
    const OBJECT_WORDS: usize = 0xca0 / 8;
    const HEADER_BYTES: usize = 0x18;

    pub(crate) type Pair = [u32; 2];

    pub(crate) fn next_random(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    pub(crate) unsafe fn write_table(header: usize, pairs_at: usize, pairs: &[Pair]) {
        unsafe {
            ((header + 0xb) as *mut u8).write(pairs.len().try_into().unwrap());
            ((header + 0x16) as *mut u16).write((pairs_at - header - 8).try_into().unwrap());
            for (slot, &pair) in pairs.iter().enumerate() {
                (pairs_at as *mut Pair).add(slot).write_unaligned(pair);
            }
        }
    }

    pub(crate) struct ParamTables {
        entries: Vec<*const *const u8>,
        _objects: Vec<Box<*const u8>>,
        _storage: Vec<Vec<u64>>,
    }

    impl ParamTables {
        pub(crate) fn at_headers(headers: &[usize]) -> Self {
            let mut tables = Self {
                entries: Vec::new(),
                _objects: Vec::new(),
                _storage: Vec::new(),
            };
            for &header in headers {
                tables.push(header);
            }
            tables
        }

        pub(crate) fn new(contents: &[Vec<Pair>], skew: usize) -> Self {
            let mut tables = Self::at_headers(&[]);
            for pairs in contents {
                let mut block = vec![0u64; (HEADER_BYTES + skew + pairs.len() * 8).div_ceil(8)];
                let header = block.as_mut_ptr() as usize;
                unsafe { write_table(header, header + HEADER_BYTES + skew, pairs) };
                tables._storage.push(block);
                tables.push(header);
            }
            tables
        }

        fn push(&mut self, header: usize) {
            let mut object = vec![0u64; OBJECT_WORDS];
            object[0xc98 / 8] = header as u64;
            let object_ptr = Box::new(object.as_ptr().cast::<u8>());
            self.entries.push(&*object_ptr);
            self._objects.push(object_ptr);
            self._storage.push(object);
        }

        pub(crate) fn array(&self) -> *const *const *const u8 {
            self.entries.as_ptr()
        }

        pub(crate) fn count(&self) -> u16 {
            self.entries.len().try_into().unwrap()
        }
    }

    pub(crate) fn random_case(random: &mut u64) -> (Vec<Vec<Pair>>, usize, u32) {
        let mut below = |n: u64| next_random(random) % n;
        let key = below(1 << 32) as u32;
        let near_keys = below(3) == 0;
        let tables = (0..below(6))
            .map(|_| {
                (0..[below(34), below(9), 255 - below(3)]
                    [[0, 0, 0, 1, 1, 1, 1, 2][below(8) as usize]])
                    .map(|_| {
                        let stored = match below(if near_keys { 6 } else { 40 }) {
                            0 => key << 2,
                            1 => key << 2 | below(4) as u32,
                            _ => below(1 << 32) as u32,
                        };
                        [
                            stored,
                            if below(4) == 0 {
                                u32::MAX
                            } else {
                                below(1 << 32) as u32
                            },
                        ]
                    })
                    .collect()
            })
            .collect();
        (tables, below(9) as usize, key)
    }
}

fn expected_presence(tables: &[Vec<Pair>], key: u32) -> u8 {
    tables
        .iter()
        .filter_map(|pairs| pairs.iter().find(|pair| pair[0] >> 2 == key & 0x3fff_ffff))
        .any(|pair| pair[0] & 3 == 0 && pair[1] != u32::MAX)
        .into()
}

fn check_lookup(tables: &ParamTables, key: u32, expected: u8, case: &dyn Fn() -> String) {
    assert_eq!(
        param(tables.array(), tables.count(), key),
        expected,
        "{}",
        case()
    );
}

#[test]
fn lookup_shader_param_simd_never_reads_the_array_for_zero_tables() {
    if has_avx512() {
        assert_eq!(param(std::ptr::null(), 0, 7), 0);
    }
}

#[test]
fn lookup_shader_param_bodies_agree_on_random_tables() {
    if !has_avx512() {
        return;
    }
    let mut random = 0x9e37_79b9_7f4a_7c15;
    let mut outcomes = [0usize; 2];
    for trial in 0..200_000 {
        let (contents, skew, key) = random_case(&mut random);
        let expected = expected_presence(&contents, key);
        outcomes[usize::from(expected)] += 1;
        check_lookup(&ParamTables::new(&contents, skew), key, expected, &|| {
            format!("trial {trial} key {key:#x} {contents:x?}")
        });
    }
    assert!(outcomes.iter().all(|&n| n > 10_000), "{outcomes:?}");
}

#[test]
fn lookup_shader_param_stops_at_the_first_duplicate_in_every_lane() {
    if !has_avx512() {
        return;
    }
    const KEY: u32 = 0x1234_5678;
    for count in 1..=33usize {
        for first in 0..count {
            for (flags, value) in [(0, 5), (0, u32::MAX), (1, 5), (2, 5), (3, 5)] {
                let mut pairs: Vec<Pair> =
                    (0..count as u32).map(|j| [(KEY + 1 + j) << 2, j]).collect();
                for pair in &mut pairs[first..] {
                    *pair = [KEY << 2, 9];
                }
                pairs[first] = [KEY << 2 | flags, value];
                let expected = u8::from(flags == 0 && value != u32::MAX);
                let case = || format!("count {count} first {first} flags {flags} value {value:#x}");
                check_lookup(&ParamTables::new(&[pairs.clone()], 0), KEY, expected, &case);
                check_lookup(
                    &ParamTables::new(&[pairs, vec![[KEY << 2, 1]]], 0),
                    KEY | 0xc000_0000,
                    1,
                    &case,
                );
            }
        }
    }
}

#[test]
fn lookup_shader_param_matches_inlined_table_semantics() {
    if !has_avx512() {
        return;
    }
    let mut table_mem = vec![0u8; 64];
    // table starts at +8; header has count at +3 and pairs offset at +0x0e.
    let t = unsafe { table_mem.as_mut_ptr().add(8) };
    unsafe {
        t.add(3).write(3); // 3 entries
        (t.add(0x0e) as *mut u16).write(0x10);
        let pairs = t.add(0x10) as *mut u32;
        // Entry 0: key=10, flags=1 (ignored), val=7
        pairs.add(0).write((10 << 2) | 1);
        pairs.add(1).write(7);
        // Entry 1: key=20, flags=0, val=u32::MAX (missing)
        pairs.add(2).write(20 << 2);
        pairs.add(3).write(u32::MAX);
        // Entry 2: key=30, flags=0, val=99 (hit)
        pairs.add(4).write(30 << 2);
        pairs.add(5).write(99);
    }

    let mut obj = vec![0u8; 0xd00];
    unsafe {
        (obj.as_mut_ptr().add(0xc98) as *mut *mut u8).write(table_mem.as_mut_ptr());
    }
    let obj_ptr: *const u8 = obj.as_ptr();
    let entry_ptr: *const *const u8 = &obj_ptr;
    let arr = [entry_ptr];

    assert_eq!(param(arr.as_ptr(), 0, 30), 0);
    assert_eq!(param(arr.as_ptr(), 1, 10), 0);
    assert_eq!(param(arr.as_ptr(), 1, 20), 0);
    assert_eq!(param(arr.as_ptr(), 1, 30 | 0xc000_0000), 1);
    assert_eq!(param(arr.as_ptr(), 1, 40), 0);
}

#[test]
fn open_hash_lookup_covers_hash_probe_wraparound_and_direct_modes() {
    if !has_avx512() {
        return;
    }
    let mut entries = [u32::MAX; 8]; // cap = 4 pairs
    // key=3 hashes to 3, key=7 collides and wraps to 0.
    entries[3 * 2] = 3;
    entries[3 * 2 + 1] = 300;
    entries[0] = 7;
    entries[1] = 700;

    let mut map_words = [0u64; 16];
    let map = map_words.as_mut_ptr() as *mut u8;
    unsafe {
        (map.add(0x1c) as *mut u32).write(1); // hash mode
        (map.add(0x18) as *mut u32).write(4); // cap
        (map.add(0x20) as *mut *const u32).write(entries.as_ptr());
    }
    let mut out = 0u32;
    assert_eq!(open_hash(map, 7, &mut out), 1);
    assert_eq!(out, 700);
    assert_eq!(open_hash(map, 11, &mut out), 0);
    assert_eq!(open_hash(map, u32::MAX, &mut out), 0);

    // Direct-indexed mode (`[map + 0x1c] == 0`, count = 5).
    unsafe {
        (map.add(0x1c) as *mut u32).write(0);
        (map.add(0x6c) as *mut u16).write(5);
    }
    assert_eq!(open_hash(map, 4, &mut out), 1);
    assert_eq!(out, 4);
    assert_eq!(open_hash(map, 5, &mut out), 0);

    // Single-element mode (count = 1).
    let mut inner_words = [0u64; 4];
    let inner = inner_words.as_mut_ptr() as *mut u8;
    unsafe {
        (inner.add(0x1c) as *mut u32).write(0xabc);
        (map.add(0x6c) as *mut u16).write(1);
        (map.add(0x28) as *mut *const u8).write(inner);
    }
    out = 999;
    assert_eq!(open_hash(map, 0, &mut out), 1);
    assert_eq!(out, 0);
    out = 999;
    assert_eq!(open_hash(map, 0xabc, &mut out), 1);
    assert_eq!(out, 0);
    assert_eq!(open_hash(map, 0xdef, &mut out), 0);
}

/// A table as the engine keeps it, with `used` of its `cap` places taken.
struct Map {
    words: [u64; 16],
    _entries: Vec<[u32; 2]>,
}

impl Map {
    fn new(cap: u32, keys: &[u32]) -> Self {
        let mut entries = vec![[u32::MAX, 0]; cap as usize];
        for &key in keys {
            let mut at = key & (cap - 1);
            while entries[at as usize][0] != u32::MAX && entries[at as usize][0] != key {
                at = (at + 1) & (cap - 1);
            }
            entries[at as usize] = [key, key.wrapping_mul(0x9E37_79B1)];
        }
        let mut words = [0u64; 16];
        words[3] = u64::from(cap) | 1 << 32;
        words[4] = entries.as_ptr() as u64;
        Self {
            words,
            _entries: entries,
        }
    }
    fn at(&self) -> *const u8 {
        self.words.as_ptr().cast()
    }
}

fn keys(rng: &mut Rng, cap: u32, share: u32, dense: bool) -> Vec<u32> {
    (0..(cap * share / 100).min(cap - 1))
        .map(|i| {
            if dense {
                i * 3
            } else {
                rng.next() & 0x7FFF_FFFF
            }
        })
        .collect()
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn the_engine_finds_the_same_in_its_tables() {
    if !has_avx512() {
        return;
    }
    // SAFETY: the engine's functions of these places, which need nothing but what they are given.
    let (theirs, param_theirs): (OpenHash, Param) = unsafe {
        (
            engine().function(OPEN_HASH_RVA),
            engine().function(SHADER_PARAM_RVA),
        )
    };
    let mut rng = Rng(0x47DC_0202_6122_8001);
    let mut found = [0usize; 2];
    for case in 0..20_000u32 {
        let cap = 1 << (rng.next() % 9);
        let share = [0, 30, 60, 90, 100][case as usize % 5];
        let taken = keys(&mut rng, cap, share, case % 2 == 0);
        let map = Map::new(cap, &taken);
        for ask in 0..16 {
            let key = match ask {
                0 => u32::MAX,
                1..=8 if !taken.is_empty() => taken[rng.next() as usize % taken.len()],
                9..=12 => rng.next() % (cap * 4),
                _ => rng.next(),
            };
            let (mut a, mut b) = (0xDEAD_BEEF, 0xDEAD_BEEF);
            // SAFETY: tables of the test's own.
            let (x, y) = unsafe {
                (
                    theirs(map.at(), key, &mut a),
                    open_hash_lookup(map.at(), key, &mut b),
                )
            };
            assert_eq!(
                (x, a),
                (y, b),
                "cap {cap} taken {} key {key:#x}",
                taken.len()
            );
            found[usize::from(x)] += 1;
        }
    }
    assert!(found.iter().all(|&n| n > 50_000), "{found:?}");
    // The other two kinds of table: the number itself, and only one thing in it.
    let mut inner = [0u64; 4];
    inner[3] = 0xABC << 32;
    for count in [0u16, 1, 2, 5, u16::MAX] {
        let mut words = [0u64; 16];
        words[5] = inner.as_ptr() as u64;
        words[13] = u64::from(count) << 32;
        for key in [0, 1, 2, 4, 5, 0xABC, 0xFFFE, 0xFFFF, 0x1_0000, u32::MAX] {
            let (mut a, mut b) = (7, 7);
            // SAFETY: as above.
            let (x, y) = unsafe {
                (
                    theirs(words.as_ptr().cast(), key, &mut a),
                    open_hash_lookup(words.as_ptr().cast(), key, &mut b),
                )
            };
            assert_eq!((x, a), (y, b), "count {count} key {key:#x}");
        }
    }
    let mut random = 0x51AD_E202_6122_8001;
    for trial in 0..60_000 {
        let (contents, skew, key) = random_case(&mut random);
        let t = ParamTables::new(&contents, skew);
        // SAFETY: as above.
        assert_eq!(
            param(t.array(), t.count(), key),
            unsafe { param_theirs(t.array(), t.count(), key) },
            "trial {trial} key {key:#x} {contents:x?}"
        );
    }
}

#[test]
#[ignore = "a measurement; needs the game's program (TEQUILA_TEST_PROGRAM), --release"]
fn race_the_engine_in_its_tables() {
    if !has_avx512() {
        return;
    }
    // SAFETY: as in the test above.
    let (theirs, param_theirs): (OpenHash, Param) = unsafe {
        (
            engine().function(OPEN_HASH_RVA),
            engine().function(SHADER_PARAM_RVA),
        )
    };
    // SAFETY: the same functions, replaced.
    let (ours, param_ours): (OpenHash, Param) = unsafe {
        (
            replaced().function(OPEN_HASH_RVA),
            replaced().function(SHADER_PARAM_RVA),
        )
    };
    let mut rng = Rng(3);
    for (cap, share, dense) in [
        (64, 50, true),
        (256, 50, false),
        (4096, 50, false),
        (4096, 75, false),
        (65536, 50, false),
        (65536, 88, false),
    ] {
        let taken = keys(&mut rng, cap, share, dense);
        let map = Map::new(cap, &taken);
        for hits in [100, 50, 0] {
            let asked: Vec<u32> = (0..1024)
                .map(|_| {
                    if rng.next() % 100 < hits {
                        taken[rng.next() as usize % taken.len()]
                    } else {
                        rng.next() | 1 << 30
                    }
                })
                .collect();
            let run = |f: OpenHash| {
                let mut sum = 0u32;
                for &key in &asked {
                    let mut out = 0;
                    // SAFETY: as above.
                    sum = sum
                        .wrapping_add(u32::from(unsafe { f(map.at(), key, &mut out) }))
                        .wrapping_add(out);
                }
                sum
            };
            race(
                &format!("open hash, {cap} places, {share}% taken, {hits}% found"),
                1024,
                || run(theirs),
                || run(ours),
            );
        }
    }
    for (tables, pairs) in [(1, 4), (1, 12), (1, 40), (3, 8), (3, 24), (5, 40)] {
        let contents: Vec<Vec<Pair>> = (0..tables)
            .map(|_| (0..pairs).map(|_| [rng.next() & !3, 1]).collect())
            .collect();
        let t = ParamTables::new(&contents, 0);
        for hit in [true, false] {
            let asked: Vec<u32> = (0..512)
                .map(|_| {
                    if hit {
                        contents[rng.next() as usize % tables][rng.next() as usize % pairs][0] >> 2
                    } else {
                        rng.next()
                    }
                })
                .collect();
            // SAFETY: as above.
            let run = |f: Param| {
                asked
                    .iter()
                    .map(|&key| u32::from(unsafe { f(t.array(), t.count(), key) }))
                    .sum::<u32>()
            };
            race(
                &format!(
                    "shader parameter, {tables} tables of {pairs}, {}",
                    if hit { "found" } else { "not there" }
                ),
                512,
                || run(param_theirs),
                || run(param_ours),
            );
        }
    }
}
