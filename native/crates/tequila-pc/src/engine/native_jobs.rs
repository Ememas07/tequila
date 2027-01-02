//! Four of the engine's job loops in native code, with the engine's results to the bit. Only with `LARP_NATIVE_JOBS=1`: not timed here yet.
//!
//! - `index_lookup` (+0x47dc0): the place of a key in a small table.
//! - `release_dependencies` (+0x4e53ad0): what a finished job no longer holds up.
//! - `recycle_buckets` (+0x55ae100): the entries of the world's table go back to its free list.
//! - `sphere_select` (+0x54c03e0): which spheres reach a place, eight at a time.
//!
//! Each stands in the place of a whole function of the engine's, and only where all of its bytes are this build's; where they are others, that one
//! stays. The last three need AVX2 (the sphere selection FMA and POPCNT as well). One difference is meant: a chain of the world's table that leads to
//! an address no entry can have ends there, where the engine follows it and ends the run.
//!
//! From bloody-native (https://git.gtahub.st/bloodyguy/bloody-native, `engine/native_jobs.rs`, GPL-3.0-or-later), which has it from Coroq
//! (`engine/apps/coroq-engine/src/title_opt/native_jobs.rs` at `f0fef15e`, GPL-3.0-or-later). The inner dependency loops and the visibility loops that
//! come with it there are not here.
use std::arch::x86_64::*;
use std::sync::atomic::{AtomicU64, Ordering};

use super::image;

const SWITCH: &str = "LARP_NATIVE_JOBS";

/// A function of the engine's: where it is, how long, the BLAKE3 of all its bytes, and the whole instructions at its head that the jump to ours covers.
struct Job {
    name: &'static str,
    rva: usize,
    len: usize,
    hash: &'static str,
    entry: &'static [u8],
}

const INDEX_LOOKUP: Job = Job {
    name: "index_lookup",
    rva: 0x0004_7dc0,
    len: 0xa1,
    hash: "a2a4590e25bd0303e9731ea1eee2b1d411a0a51562bf864e9ec35c15187a77bb",
    entry: &[0x56, 0x83, 0x79, 0x1c, 0x00],
};

const RELEASE_DEPENDENCIES: Job = Job {
    name: "release_dependencies",
    rva: 0x04e5_3ad0,
    len: 0x14a,
    hash: "728d93f692d1305d57b3944b1c646f23a5c5ab7aa7c347096745b5a051dbd7f8",
    entry: &[
        0x48, 0x0f, 0xbf, 0xc2, 0x48, 0xc7, 0xc2, 0xe0, 0xfd, 0xff, 0xff,
    ],
};

const RECYCLE_BUCKETS: Job = Job {
    name: "recycle_buckets",
    rva: 0x055a_e100,
    len: 0x82,
    hash: "25f6fc87a2277f70ea5903ac70e3b89a26568a514d652401bfb125e6132be428",
    entry: &[0x56, 0x48, 0x8b, 0x81, 0x10, 0x00, 0x0f, 0x00],
};

const SPHERE_SELECT: Job = Job {
    name: "sphere_select",
    rva: 0x054c_03e0,
    len: 0x147,
    hash: "bdded1a826987723709702497ffe21d968cc6ca0d314df0a7274915fc8c48f83",
    entry: &[0x56, 0x57, 0x48, 0x83, 0xec, 0x48],
};

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    if !larp_core::switch::on(SWITCH) {
        return;
    }
    let avx2 = std::arch::is_x86_feature_detected!("avx2");
    let fma_popcnt =
        std::arch::is_x86_feature_detected!("fma") && std::arch::is_x86_feature_detected!("popcnt");
    let jobs = [
        (&INDEX_LOOKUP, lookup as *const () as usize, true),
        (
            &RELEASE_DEPENDENCIES,
            release_dependencies as *const () as usize,
            avx2,
        ),
        (&RECYCLE_BUCKETS, recycle as *const () as usize, avx2),
        (
            &SPHERE_SELECT,
            select as *const () as usize,
            avx2 && fma_popcnt,
        ),
    ];
    let mut placed = Vec::new();
    for (job, ours, runs) in jobs {
        if !runs {
            tracing::warn!(
                "the engine: {} stays as the engine has it: this processor lacks what ours needs",
                job.name
            );
            continue;
        }
        // SAFETY: by contract; `ours` is the function written for this job.
        match unsafe { place(base, job, ours) } {
            Ok(()) => placed.push(job.name),
            Err(why) => {
                tracing::warn!("the engine: {} stays as the engine has it: {why}", job.name)
            }
        }
    }
    tracing::info!(
        "the engine: {} of 4 job loops in native code ({SWITCH}): {}",
        placed.len(),
        placed.join(", ")
    );
}

/// # Safety
/// As [`install`]; `ours` has the signature of the function of `job` and does all it did.
unsafe fn place(base: usize, job: &Job, ours: usize) -> Result<(), String> {
    let mut code = vec![0; job.len];
    if !image::read(base + job.rva, &mut code) || blake3::hash(&code).to_hex().as_str() != job.hash
    {
        return Err(format!("other code at +{:#x}", job.rva));
    }
    // SAFETY: by contract; all of the function's bytes are those `ours` was written after.
    unsafe { larp_loader::replace(base + job.rva, job.entry, ours) }
        .map_err(|e| format!("at +{:#x}: {e}", job.rva))
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Spheres {
    count: i32,
    x: *const f32,
    y: *const f32,
    z: *const f32,
    radius_squared: *const f32,
}

#[repr(align(64))]
struct Lookup([[u8; 8]; 256]);

/// For each mask of eight lanes: the set lanes first, in order, then a lane that is not set.
static PACK: Lookup = {
    let mut rows = [[0; 8]; 256];
    let mut mask = 0usize;
    while mask < 256 {
        let mut bits = mask;
        let mut row = [mask.trailing_ones() as u8; 8];
        let mut i = 0;
        while bits != 0 {
            row[i] = bits.trailing_zeros() as u8;
            bits &= bits - 1;
            i += 1;
        }
        rows[mask] = row;
        mask += 1;
    }
    Lookup(rows)
};

#[target_feature(enable = "avx2,fma,popcnt")]
unsafe extern "win64" fn select(
    indices: *mut u32,
    distances: *mut f32,
    written: u32,
    spheres: *const Spheres,
    first: u32,
    end: u32,
    center: *const f32,
) -> u32 {
    match end.checked_sub(first) {
        None | Some(0) => written,
        Some(1) => unsafe {
            compact::<1>(indices, distances, written, spheres, first, end, center)
        },
        Some(2) => unsafe {
            select_batches::<2>(indices, distances, written, spheres, first, end, center)
        },
        _ => unsafe {
            select_batches::<0>(indices, distances, written, spheres, first, end, center)
        },
    }
}

#[inline(never)]
#[target_feature(enable = "avx2,fma,popcnt")]
unsafe extern "win64" fn select_batches<const N: u32>(
    indices: *mut u32,
    distances: *mut f32,
    written: u32,
    spheres: *const Spheres,
    first: u32,
    end: u32,
    center: *const f32,
) -> u32 {
    unsafe { compact::<N>(indices, distances, written, spheres, first, end, center) }
}

/// `N` blocks of eight spheres, or all from `first` to `end` for `N` nought.
#[inline(always)]
unsafe fn compact<const N: u32>(
    indices: *mut u32,
    distances: *mut f32,
    mut written: u32,
    spheres: *const Spheres,
    first: u32,
    end: u32,
    center: *const f32,
) -> u32 {
    unsafe {
        let spheres = *spheres;
        let count = _mm256_set1_epi32(spheres.count);
        let x = _mm256_set1_ps(*center);
        let y = _mm256_set1_ps(*center.add(1));
        let z = _mm256_set1_ps(*center.add(2));
        let lanes = _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7);
        let mut ids = _mm256_or_si256(_mm256_set1_epi32((first << 3) as i32), lanes);
        let blocks = if N == 0 { end - first } else { N };
        for i in 0..blocks {
            let block = first + i;
            let start = block as usize * 8;
            let dx = _mm256_sub_ps(_mm256_loadu_ps(spheres.x.add(start)), x);
            let dy = _mm256_sub_ps(_mm256_loadu_ps(spheres.y.add(start)), y);
            let dz = _mm256_sub_ps(_mm256_loadu_ps(spheres.z.add(start)), z);
            let xy = _mm256_fmadd_ps(dy, dy, _mm256_mul_ps(dx, dx));
            let d2 = _mm256_fmadd_ps(dz, dz, xy);
            let radius = _mm256_loadu_ps(spheres.radius_squared.add(start));
            let inside = _mm256_cmp_ps::<_CMP_LE_OS>(d2, radius);
            let valid = _mm256_and_ps(inside, _mm256_castsi256_ps(_mm256_cmpgt_epi32(count, ids)));
            let mask = _mm256_movemask_ps(valid) as u8;
            if mask != 0 {
                let order = _mm256_cvtepu8_epi32(_mm_loadl_epi64(
                    PACK.0[usize::from(mask)].as_ptr().cast(),
                ));
                let positions = _mm256_and_si256(ids, _mm256_castps_si256(valid));
                let values = _mm256_and_ps(d2, valid);
                _mm256_storeu_si256(
                    indices.add(written as usize).cast(),
                    _mm256_permutevar8x32_epi32(positions, order),
                );
                _mm256_storeu_ps(
                    distances.add(written as usize),
                    _mm256_permutevar8x32_ps(values, order),
                );
                written = written.wrapping_add(mask.count_ones());
            }
            ids = _mm256_add_epi32(ids, _mm256_set1_epi32(8));
        }
    }
    written
}

#[repr(C)]
struct Buckets {
    slots: *mut *mut Node,
    capacity: u32,
    _reserved: u32,
    count: u32,
    _storage: [u8; 20],
    free: *mut Node,
}

#[repr(C)]
struct Node {
    free_next: *mut Node,
    _payload: [u8; 24],
    next: *mut Node,
}

const USER_SPACE: std::ops::Range<usize> = 0x1_0000..0x8000_0000_0000;

static NOT_NODES: AtomicU64 = AtomicU64::new(0);

const _: () = {
    assert!(std::mem::offset_of!(Buckets, capacity) == 0x08);
    assert!(std::mem::offset_of!(Buckets, count) == 0x10);
    assert!(std::mem::offset_of!(Buckets, free) == 0x28);
    assert!(std::mem::offset_of!(Node, next) == 0x20);
};

#[target_feature(enable = "avx2")]
unsafe extern "win64" fn recycle(owner: *mut u8) -> *mut Buckets {
    unsafe {
        let table = owner.add(0xf0010).cast::<*mut Buckets>().read();
        let capacity = (*table).capacity as usize;
        let mut left = (*table).count;
        if left != 0 && capacity != 0 {
            let slots = (*table).slots;
            let mut head = (*table).free;
            let mut i = 0;
            while left != 0 && capacity - i >= 16 {
                let mut used = 0;
                for j in (0..16).step_by(4) {
                    let row = _mm256_loadu_si256(slots.add(i + j).cast());
                    let empty = _mm256_cmpeq_epi64(row, _mm256_setzero_si256());
                    used |= (!(_mm256_movemask_pd(_mm256_castsi256_pd(empty)) as u32) & 15) << j;
                }
                while used != 0 && left != 0 {
                    let at = i + used.trailing_zeros() as usize;
                    used &= used - 1;
                    release_chain(slots.add(at), &mut head, &mut left);
                }
                i += 16;
            }
            while left != 0 && i < capacity {
                if !slots.add(i).read().is_null() {
                    release_chain(slots.add(i), &mut head, &mut left);
                }
                i += 1;
            }
            (*table).free = head;
        }
        (*table).count = 0;
        owner.add(0xf001c).cast::<u32>().write(0x3000);
        table
    }
}

#[inline(always)]
fn could_be_a_node(node: *mut Node) -> bool {
    let at = node.addr();
    at.is_multiple_of(align_of::<Node>()) && !at.is_power_of_two() && USER_SPACE.contains(&at)
}

#[cold]
#[inline(never)]
fn pass_over(node: *mut Node) {
    let times = NOT_NODES.fetch_add(1, Ordering::Relaxed) + 1;
    if times.is_power_of_two() {
        tracing::warn!(
            "the engine: a chain of the world's table goes to {:#x}, an address no entry can have ({times} so far): the chain ends before it; the \
             engine would follow it and end the run at +{:#x}",
            node.addr(),
            RECYCLE_BUCKETS.rva + 0x4c
        );
    }
}

#[inline(always)]
unsafe fn release_chain(slot: *mut *mut Node, head: &mut *mut Node, left: &mut u32) {
    unsafe {
        let mut node = slot.read();
        while !node.is_null() {
            if !could_be_a_node(node) {
                pass_over(node);
                break;
            }
            let next = (*node).next;
            (*node).free_next = *head;
            *head = node;
            *left = left.wrapping_sub(1);
            node = next;
        }
        slot.write(std::ptr::null_mut());
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Pair {
    key: u32,
    value: u32,
}

#[repr(C)]
struct Indices {
    _header: [u8; 24],
    capacity: u32,
    entries: u32,
    slots: *const Pair,
    single: *const u8,
    _rest: [u8; 60],
    count: u16,
}

const _: () = {
    assert!(std::mem::offset_of!(Indices, capacity) == 0x18);
    assert!(std::mem::offset_of!(Indices, entries) == 0x1c);
    assert!(std::mem::offset_of!(Indices, slots) == 0x20);
    assert!(std::mem::offset_of!(Indices, single) == 0x28);
    assert!(std::mem::offset_of!(Indices, count) == 0x6c);
};

unsafe extern "win64" fn lookup(map: *const Indices, key: u32, result: *mut u32) -> bool {
    unsafe {
        if (*map).entries == 0 {
            let count = (*map).count as u32;
            if key < count {
                result.write_unaligned(key);
                return true;
            }
            if count == 1 && (*map).single.add(0x1c).cast::<u32>().read() == key {
                result.write_unaligned(0);
                return true;
            }
            return false;
        }
        let capacity = (*map).capacity;
        if key == u32::MAX || capacity == 0 {
            return false;
        }
        let mask = capacity - 1;
        let mut index = key & mask;
        let slots = (*map).slots;
        loop {
            let pair = slots.add(index as usize);
            let found = (*pair).key;
            if found == key {
                result.write_unaligned((*pair).value);
                return true;
            }
            if found == u32::MAX {
                return false;
            }
            index = (index + 1) & mask;
        }
    }
}

/// The bytes of one job's row, and of one bit of all the counts.
const STRIDE: usize = 0x220;

/// Takes the row of `job` off the counts of what each job waits for, which are kept one bit to a plane: seven planes, and an eighth that says where
/// a count is not nought.
#[target_feature(enable = "avx2")]
unsafe extern "win64" fn release_dependencies(graph: *mut u8, job: i16) {
    unsafe {
        let rows = graph.add(0x1aa0).cast::<*const u8>().read();
        // The engine widens the number with its sign (`movsx rax, dx`).
        let row = rows.wrapping_offset(isize::from(job) * STRIDE as isize);
        let counts = graph.add(0x310);
        let update = |offset: usize, half: bool| {
            let load = |p: *const u8| {
                if half {
                    _mm256_zextsi128_si256(_mm_loadu_si128(p.cast()))
                } else {
                    _mm256_loadu_si256(p.cast())
                }
            };
            let store = |p: *mut u8, value| {
                if half {
                    _mm_storeu_si128(p.cast(), _mm256_castsi256_si128(value));
                } else {
                    _mm256_storeu_si256(p.cast(), value);
                }
            };
            let mut borrow = load(row.wrapping_add(offset));
            let mut pending = _mm256_setzero_si256();
            let unchanged = _mm256_testz_si256(borrow, borrow) != 0;
            for bit in 0..7 {
                let plane = counts.add(bit * STRIDE + offset);
                let old = load(plane);
                if unchanged {
                    pending = _mm256_or_si256(pending, old);
                    continue;
                }
                let next = _mm256_xor_si256(old, borrow);
                borrow = _mm256_andnot_si256(old, borrow);
                pending = _mm256_or_si256(pending, next);
                store(plane, next);
            }
            store(counts.add(7 * STRIDE + offset), pending);
        };
        // The planes are written at addresses of 32 bytes, with a half at either end where they begin between two.
        let head = counts.addr() & 16;
        if head != 0 {
            update(0, true);
        }
        for offset in (head..STRIDE - head).step_by(32) {
            update(offset, false);
        }
        if head != 0 {
            update(STRIDE - 16, true);
        }
        graph.add(0x1850).write(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type LookupFn = unsafe extern "win64" fn(*const Indices, u32, *mut u32) -> u8;
    type SelectFn = unsafe extern "win64" fn(
        *mut u32,
        *mut f32,
        u32,
        *const Spheres,
        u32,
        u32,
        *const f32,
    ) -> u32;
    type RecycleFn = unsafe extern "win64" fn(*mut u8) -> *mut Buckets;
    type ReleaseFn = unsafe extern "win64" fn(*mut u8, i16);

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n.max(1)
        }

        fn unit(&mut self) -> f32 {
            (self.next() >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    fn avx2() -> bool {
        std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("fma")
            && std::arch::is_x86_feature_detected!("popcnt")
    }

    struct LookupCase {
        slots: Vec<Pair>,
        single: Vec<u8>,
        capacity: u32,
        entries: u32,
        count: u16,
        key: u32,
    }

    impl LookupCase {
        fn map(&self) -> Indices {
            Indices {
                _header: [0; 24],
                capacity: self.capacity,
                entries: self.entries,
                slots: self.slots.as_ptr(),
                single: self.single.as_ptr(),
                _rest: [0; 60],
                count: self.count,
            }
        }

        fn expected(&self) -> Option<u32> {
            if self.entries == 0 {
                let count = u32::from(self.count);
                if self.key < count {
                    return Some(self.key);
                }
                let single = u32::from_le_bytes(self.single[0x1c..0x20].try_into().unwrap());
                return (count == 1 && single == self.key).then_some(0);
            }
            if self.key == u32::MAX || self.capacity == 0 {
                return None;
            }
            let mask = self.capacity - 1;
            let mut index = self.key & mask;
            loop {
                let pair = self.slots[index as usize];
                if pair.key == self.key {
                    return Some(pair.value);
                }
                if pair.key == u32::MAX {
                    return None;
                }
                index = (index + 1) & mask;
            }
        }
    }

    fn lookup_case(rng: &mut Rng) -> LookupCase {
        let capacity = if rng.below(9) == 0 {
            0
        } else {
            1u32 << rng.below(9)
        };
        let mut slots = (0..capacity.max(1))
            .map(|_| Pair {
                key: if rng.below(3) == 0 {
                    u32::MAX
                } else {
                    rng.below(64) as u32
                },
                value: rng.next() as u32,
            })
            .collect::<Vec<_>>();
        let hole = rng.below(u64::from(capacity.max(1))) as usize;
        slots[hole].key = u32::MAX;
        let mut single = vec![0u8; 0x40];
        let single_key = rng.below(8) as u32;
        single[0x1c..0x20].copy_from_slice(&single_key.to_le_bytes());
        let entries = if rng.below(3) == 0 {
            0
        } else {
            1 + rng.below(100) as u32
        };
        let count = [0u16, 1, 1, 2, 5, 100][rng.below(6) as usize];
        let key = match rng.below(10) {
            0 => u32::MAX,
            1 => single_key,
            _ => rng.below(72) as u32,
        };
        LookupCase {
            slots,
            single,
            capacity,
            entries,
            count,
            key,
        }
    }

    #[repr(C, align(32))]
    #[derive(Clone, Copy)]
    struct Lane([f32; 8]);

    struct SelectCase {
        x: Vec<Lane>,
        y: Vec<Lane>,
        z: Vec<Lane>,
        r: Vec<Lane>,
        count: i32,
        first: u32,
        end: u32,
        center: [f32; 3],
        written: u32,
    }

    fn flat(lanes: &[Lane]) -> &[f32] {
        unsafe { std::slice::from_raw_parts(lanes.as_ptr().cast(), lanes.len() * 8) }
    }

    fn distance(x: f32, y: f32, z: f32, center: [f32; 3]) -> f32 {
        let (dx, dy, dz) = (x - center[0], y - center[1], z - center[2]);
        dz.mul_add(dz, dy.mul_add(dy, dx * dx))
    }

    impl SelectCase {
        fn expected(&self) -> Vec<(u32, u32)> {
            let (x, y, z, r) = (flat(&self.x), flat(&self.y), flat(&self.z), flat(&self.r));
            (self.first * 8..self.end.max(self.first) * 8)
                .filter_map(|id| {
                    let at = id as usize;
                    let d2 = distance(x[at], y[at], z[at], self.center);
                    (d2 <= r[at] && (id as i32) < self.count).then_some((id, d2.to_bits()))
                })
                .collect()
        }

        fn run(&self, f: SelectFn) -> (u32, Vec<u32>, Vec<u32>) {
            let room = self.written as usize + self.x.len() * 8 + 16;
            let mut indices = vec![0xa5a5_a5a5u32; room];
            let mut distances = vec![f32::from_bits(0x5a5a_5a5a); room];
            let spheres = Spheres {
                count: self.count,
                x: flat(&self.x).as_ptr(),
                y: flat(&self.y).as_ptr(),
                z: flat(&self.z).as_ptr(),
                radius_squared: flat(&self.r).as_ptr(),
            };
            let written = unsafe {
                f(
                    indices.as_mut_ptr(),
                    distances.as_mut_ptr(),
                    self.written,
                    &spheres,
                    self.first,
                    self.end,
                    self.center.as_ptr(),
                )
            };
            let n = written as usize;
            (
                written,
                indices[..n].to_vec(),
                distances[..n].iter().map(|d| d.to_bits()).collect(),
            )
        }
    }

    fn select_case(rng: &mut Rng) -> SelectCase {
        let blocks = 1 + rng.below(12) as usize;
        let lanes = || vec![Lane([0.0; 8]); blocks];
        let (mut x, mut y, mut z, mut r) = (lanes(), lanes(), lanes(), lanes());
        let coordinate = |rng: &mut Rng| rng.unit() * 20.0 - 10.0;
        let center = [coordinate(rng), coordinate(rng), coordinate(rng)];
        for b in 0..blocks {
            for l in 0..8 {
                x[b].0[l] = coordinate(rng);
                y[b].0[l] = coordinate(rng);
                z[b].0[l] = coordinate(rng);
                // (Now and then a sphere that just reaches.)
                r[b].0[l] = if rng.below(6) == 0 {
                    distance(x[b].0[l], y[b].0[l], z[b].0[l], center)
                } else {
                    rng.unit() * 150.0
                };
            }
        }
        let first = rng.below(blocks as u64 + 1) as u32;
        let end = if rng.below(8) == 0 {
            first.saturating_sub(1)
        } else {
            first + rng.below(blocks as u64 - first as u64 + 1) as u32
        };
        let count = rng.below(blocks as u64 * 8 + 8) as i32 - 3;
        let written = rng.below(6) as u32;
        SelectCase {
            x,
            y,
            z,
            r,
            count,
            first,
            end,
            center,
            written,
        }
    }

    struct RecycleState {
        owner: Vec<u64>,
        table: Box<Buckets>,
        slots: Vec<*mut Node>,
        nodes: Vec<Node>,
    }

    fn empty_node() -> Node {
        Node {
            free_next: std::ptr::null_mut(),
            _payload: [0; 24],
            next: std::ptr::null_mut(),
        }
    }

    fn node(ptr: *mut Node, nodes: &[Node]) -> usize {
        if ptr.is_null() {
            return usize::MAX;
        }
        (ptr as usize - nodes.as_ptr() as usize) / size_of::<Node>()
    }

    fn recycle_state(seed: u64) -> RecycleState {
        let mut rng = Rng(seed);
        let capacity = match rng.below(5) {
            0 => 0,
            1 => 16 * (1 + rng.below(4) as usize),
            _ => rng.below(70) as usize,
        };
        let total = 1 + rng.below(80) as usize;
        let mut nodes = (0..total + 1).map(|_| empty_node()).collect::<Vec<_>>();
        let base = nodes.as_mut_ptr();
        let mut slots = vec![std::ptr::null_mut::<Node>(); capacity.max(1)];
        let mut placed = 0usize;
        if capacity != 0 {
            for n in 0..total {
                let slot = rng.below(capacity as u64) as usize;
                unsafe {
                    (*base.add(n)).next = slots[slot];
                    (*base.add(n)).free_next = base.add((n + 1) % total);
                }
                slots[slot] = unsafe { base.add(n) };
                placed += 1;
            }
        }
        let count = match rng.below(5) {
            0 => 0,
            1 => placed.saturating_sub(1 + rng.below(4) as usize),
            2 => placed + 1 + rng.below(4) as usize,
            _ => placed,
        } as u32;
        let free = if rng.below(2) == 0 {
            std::ptr::null_mut()
        } else {
            unsafe { base.add(total) }
        };
        let mut table = Box::new(Buckets {
            slots: slots.as_mut_ptr(),
            capacity: capacity as u32,
            _reserved: 0,
            count,
            _storage: [0; 20],
            free,
        });
        let mut owner = vec![0u64; 0xf0020 / 8];
        let bytes = owner.as_mut_ptr().cast::<u8>();
        unsafe {
            bytes.add(0xf0010).cast::<*mut Buckets>().write(&mut *table);
            bytes.add(0xf001c).cast::<u32>().write(0x1234);
        }
        RecycleState {
            owner,
            table,
            slots,
            nodes,
        }
    }

    /// All that one call leaves behind, with the entries by their numbers.
    fn recycle_summary(seed: u64, f: RecycleFn) -> Vec<usize> {
        let mut state = recycle_state(seed);
        let returned = unsafe { f(state.owner.as_mut_ptr().cast()) };
        let mut out = vec![usize::from(std::ptr::eq(returned, &*state.table))];
        out.push(state.table.count as usize);
        out.push(node(state.table.free, &state.nodes));
        let at = unsafe {
            state
                .owner
                .as_ptr()
                .cast::<u8>()
                .add(0xf001c)
                .cast::<u32>()
                .read()
        };
        out.push(at as usize);
        out.extend(state.slots.iter().map(|&s| node(s, &state.nodes)));
        for n in &state.nodes {
            out.push(node(n.free_next, &state.nodes));
            out.push(node(n.next, &state.nodes));
        }
        out
    }

    unsafe extern "win64" fn recycle_reference(owner: *mut u8) -> *mut Buckets {
        unsafe {
            let table = owner.add(0xf0010).cast::<*mut Buckets>().read();
            let capacity = (*table).capacity as usize;
            let mut left = (*table).count;
            if capacity != 0 && left != 0 {
                let mut i = 0;
                loop {
                    let slot = (*table).slots.add(i);
                    let mut n = slot.read();
                    while !n.is_null() {
                        let next = (*n).next;
                        (*n).free_next = (*table).free;
                        (*table).free = n;
                        left = left.wrapping_sub(1);
                        n = next;
                    }
                    slot.write(std::ptr::null_mut());
                    i += 1;
                    if i >= capacity || left == 0 {
                        break;
                    }
                }
            }
            (*table).count = 0;
            owner.add(0xf001c).cast::<u32>().write(0x3000);
            table
        }
    }

    const GRAPH_LEN: usize = 0x1aa8;

    #[repr(C, align(32))]
    #[derive(Clone, Copy)]
    struct Chunk([u8; 32]);

    struct ReleaseCase {
        /// `jobs` rows on either side of where the graph points.
        rows: Vec<Chunk>,
        jobs: usize,
        graph: Vec<Chunk>,
        shift: usize,
        job: i16,
    }

    fn release_case(rng: &mut Rng) -> ReleaseCase {
        let jobs = 1 + rng.below(6) as usize;
        let mut rows = vec![Chunk([0; 32]); (2 * jobs * STRIDE).div_ceil(32) + 1];
        for half in rows.iter_mut().flat_map(|c| c.0.chunks_exact_mut(16)) {
            match rng.below(4) {
                0 | 1 => {}
                2 => half[rng.below(16) as usize] = 1 << rng.below(8),
                _ => half.fill_with(|| rng.next() as u8 & rng.next() as u8),
            }
        }
        // (The counts begin at an address of 32 bytes, or between two.)
        let shift = if rng.below(2) == 0 { 0 } else { 16 };
        let mut graph = vec![Chunk([0; 32]); (GRAPH_LEN + 32).div_ceil(32) + 1];
        for b in graph.iter_mut().flat_map(|c| c.0.iter_mut()) {
            *b = rng.next() as u8;
        }
        let job = (rng.below(2 * jobs as u64) as i64 - jobs as i64) as i16;
        ReleaseCase {
            rows,
            jobs,
            graph,
            shift,
            job,
        }
    }

    fn release_run(case: &ReleaseCase, f: ReleaseFn) -> Vec<u8> {
        let mut graph = case.graph.clone();
        let bytes = unsafe { graph.as_mut_ptr().cast::<u8>().add(case.shift) };
        unsafe {
            let middle = case.rows.as_ptr().cast::<u8>().add(case.jobs * STRIDE);
            bytes
                .add(0x1aa0)
                .cast::<*const u8>()
                .write_unaligned(middle);
            bytes.add(0x1850).write(0);
            f(bytes, case.job);
            std::slice::from_raw_parts(bytes, GRAPH_LEN).to_vec()
        }
    }

    /// One count at a time.
    unsafe extern "win64" fn release_reference(graph: *mut u8, job: i16) {
        unsafe {
            let rows = graph.add(0x1aa0).cast::<*const u8>().read_unaligned();
            let row = rows.offset(isize::from(job) * STRIDE as isize);
            let counts = graph.add(0x310);
            for byte in 0..STRIDE {
                for bit in 0..8 {
                    let get = |plane: usize| (counts.add(plane * STRIDE + byte).read() >> bit) & 1;
                    let mut value = (0..7).fold(0u8, |v, plane| v | (get(plane) << plane));
                    if (row.add(byte).read() >> bit) & 1 != 0 {
                        value = value.wrapping_sub(1) & 0x7f;
                    }
                    for plane in 0..8 {
                        let set = if plane == 7 {
                            value != 0
                        } else {
                            (value >> plane) & 1 != 0
                        };
                        let p = counts.add(plane * STRIDE + byte);
                        p.write((p.read() & !(1 << bit)) | (u8::from(set) << bit));
                    }
                }
            }
            graph.add(0x1850).write(1);
        }
    }

    #[test]
    fn pack_rows_list_set_lanes_in_order() {
        for mask in 0..256usize {
            let set = (0..8u8).filter(|&l| mask >> l & 1 != 0).collect::<Vec<_>>();
            assert_eq!(&PACK.0[mask][..set.len()], set.as_slice(), "mask {mask:#x}");
        }
    }

    #[test]
    fn the_lookup_finds_what_a_plain_one_does() {
        let mut rng = Rng(0x47dc_0000_1234_5678);
        for n in 0..20_000 {
            let case = lookup_case(&mut rng);
            let mut got = 0xdead_beefu32;
            let found = unsafe { lookup(&case.map(), case.key, &mut got) };
            assert_eq!(found.then_some(got), case.expected(), "case {n}");
        }
    }

    #[test]
    fn the_selection_matches_one_sphere_at_a_time() {
        if !avx2() {
            return;
        }
        let mut rng = Rng(0x54c0_3e00_9e37_79b9);
        for n in 0..5_000 {
            let case = select_case(&mut rng);
            let (written, indices, distances) = case.run(select);
            let want = case.expected();
            let prefix = case.written as usize;
            assert_eq!(written as usize, prefix + want.len(), "case {n}");
            let got = indices[prefix..]
                .iter()
                .copied()
                .zip(distances[prefix..].iter().copied());
            assert_eq!(got.collect::<Vec<_>>(), want, "case {n}");
        }
    }

    #[test]
    fn the_recycling_matches_one_slot_at_a_time() {
        if !avx2() {
            return;
        }
        for n in 1..4_000u64 {
            let seed = n.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
            let want = recycle_summary(seed, recycle_reference);
            assert_eq!(recycle_summary(seed, recycle), want, "seed {n}");
        }
    }

    #[test]
    fn a_chain_to_an_impossible_address_ends_there_and_the_others_are_recycled() {
        if !avx2() {
            return;
        }
        let strays = [
            0x8000usize,
            1 << 25,
            1 << 28,
            1 << 35,
            0x1234_5679,
            0xFFFF_8000_0000_0000,
        ];
        for stray in strays {
            for (capacity, at) in [(64, 3), (64, 40), (37, 36)] {
                let mut state = recycle_state(7);
                state.nodes = (0..capacity * 2).map(|_| empty_node()).collect();
                let base = state.nodes.as_mut_ptr();
                state.slots = (0..capacity).map(|i| unsafe { base.add(i) }).collect();
                for i in 0..capacity {
                    unsafe { (*base.add(i)).next = base.add(capacity + i) };
                }
                let nowhere = std::ptr::without_provenance_mut(stray);
                state.slots[at] = nowhere;
                unsafe { (*base.add(at / 2)).next = nowhere };
                state.table.slots = state.slots.as_mut_ptr();
                state.table.capacity = capacity as u32;
                state.table.count = 2 * capacity as u32;
                state.table.free = std::ptr::null_mut();
                let told = NOT_NODES.load(Ordering::Relaxed);
                unsafe { recycle(state.owner.as_mut_ptr().cast()) };
                assert!(NOT_NODES.load(Ordering::Relaxed) >= told + 2);
                assert!(state.slots.iter().all(|slot| slot.is_null()));
                assert_eq!(state.table.count, 0);
                let mut recycled = std::collections::BTreeSet::new();
                let mut next = state.table.free;
                while !next.is_null() {
                    assert!(recycled.insert(node(next, &state.nodes)));
                    next = unsafe { (*next).free_next };
                }
                let lost = [at, capacity + at, capacity + at / 2];
                let kept = (0..2 * capacity).filter(|i| !lost.contains(i));
                assert!(
                    recycled.into_iter().eq(kept),
                    "{stray:#x} in slot {at} of {capacity}"
                );
            }
        }
    }

    #[test]
    fn the_release_matches_one_count_at_a_time() {
        if !avx2() {
            return;
        }
        let mut rng = Rng(0x4e53_ad00_0bad_f00d);
        for n in 0..1_500 {
            let case = release_case(&mut rng);
            let want = release_run(&case, release_reference);
            assert!(release_run(&case, release_dependencies) == want, "case {n}");
        }
    }

    /// The engine's own four functions and ours, on the same cases. Then each finds its place, and only once.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_engines_functions_give_the_same_and_are_replaced() {
        if !avx2() {
            return;
        }
        let base = super::super::program_tests::lay_out().base;
        // SAFETY: the program of this build, laid out in memory of the test's own; the four call nothing.
        let (their_lookup, their_select, their_recycle, their_release) = unsafe {
            (
                std::mem::transmute::<usize, LookupFn>(base + INDEX_LOOKUP.rva),
                std::mem::transmute::<usize, SelectFn>(base + SPHERE_SELECT.rva),
                std::mem::transmute::<usize, RecycleFn>(base + RECYCLE_BUCKETS.rva),
                std::mem::transmute::<usize, ReleaseFn>(base + RELEASE_DEPENDENCIES.rva),
            )
        };
        let mut rng = Rng(0x0047_dc00_c0de_0001);
        for n in 0..50_000 {
            let case = lookup_case(&mut rng);
            let (mut want, mut got) = (0xdead_beefu32, 0xdead_beefu32);
            let theirs = unsafe { their_lookup(&case.map(), case.key, &mut want) } & 1;
            let ours = unsafe { lookup(&case.map(), case.key, &mut got) };
            assert_eq!((u8::from(ours), got), (theirs, want), "lookup, case {n}");
        }
        for n in 0..20_000 {
            let case = select_case(&mut rng);
            assert_eq!(
                case.run(select),
                case.run(their_select),
                "selection, case {n}"
            );
        }
        for n in 1..20_000u64 {
            let seed = n.wrapping_mul(0x2545_f491_4f6c_dd1d) | 1;
            let want = recycle_summary(seed, their_recycle);
            assert_eq!(recycle_summary(seed, recycle), want, "recycling, seed {n}");
        }
        for n in 0..10_000 {
            let case = release_case(&mut rng);
            let want = release_run(&case, their_release);
            assert!(
                release_run(&case, release_dependencies) == want,
                "release, case {n}"
            );
        }
        // SAFETY: nothing of the program runs after this.
        unsafe {
            larp_loader::taken_for_own_program();
            for (job, ours) in [
                (&INDEX_LOOKUP, lookup as *const () as usize),
                (
                    &RELEASE_DEPENDENCIES,
                    release_dependencies as *const () as usize,
                ),
                (&RECYCLE_BUCKETS, recycle as *const () as usize),
                (&SPHERE_SELECT, select as *const () as usize),
            ] {
                place(base, job, ours).unwrap();
                assert!(
                    place(base, job, ours).is_err(),
                    "{} is another one now",
                    job.name
                );
            }
        }
    }
}
