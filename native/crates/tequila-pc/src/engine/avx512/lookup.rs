//! What the engine looks up most often: a shader's parameter by its key (`+0x1d7580`) and a number in an open hash table (`+0x47dc0`, called from 283
//! places).
//!
//! From larp-more-better v0.6.3 and v0.9.1 (`crates/larp-recomp/src/lookup.rs`, `render.rs`, GPL-3.0-or-later).
use super::{Kernel, Whole};

const SHADER_PARAM_RVA: usize = 0x1d_7580;
const OPEN_HASH_RVA: usize = 0x04_7dc0;

pub(super) const KERNELS: [Kernel; 2] = [
    Kernel {
        what: "a shader's parameter",
        whole: Whole {
            rva: SHADER_PARAM_RVA,
            bytes: 94,
            hash: "770e6ec8d67f839dfb1905483d1a011d4e77673dc392eb389eb0c5008d843734",
        },
        ours: || shader_param as *const () as usize,
    },
    Kernel {
        what: "an open hash table",
        whole: Whole {
            rva: OPEN_HASH_RVA,
            bytes: 161,
            hash: "a2a4590e25bd0303e9731ea1eee2b1d411a0a51562bf864e9ec35c15187a77bb",
        },
        ours: || open_hash_lookup as *const () as usize,
    },
];

/// In the place of `+0x1d7580`.
///
/// # Safety
/// The engine's own call, on a processor with AVX-512.
#[target_feature(enable = "avx512f")]
unsafe extern "win64" fn shader_param(array: *const *const *const u8, count: u16, key: u32) -> u8 {
    // SAFETY: by contract. (The key's upper two bits are not part of it.)
    unsafe { lookup_shader_param_avx512(array, usize::from(count), key & 0x3fff_ffff) }
}

#[target_feature(enable = "avx512f")]
unsafe fn lookup_shader_param_avx512(
    array: *const *const *const u8,
    count: usize,
    needle: u32,
) -> u8 {
    use std::arch::x86_64::{
        __m512i, _MM_HINT_T0, _mm_prefetch, _mm512_loadu_si512, _mm512_mask_cmpeq_epi32_mask,
        _mm512_maskz_loadu_epi32, _mm512_set1_epi32, _mm512_srli_epi32,
    };

    let needle_vec = _mm512_set1_epi32(needle as i32);
    for i in 0..count {
        if i + 1 < count {
            let next_slot = unsafe { *array.add(i + 1) };
            _mm_prefetch(next_slot as *const i8, _MM_HINT_T0);
        }
        let obj = unsafe { *(*array.add(i)) };
        let table = unsafe { (obj.add(0xc98) as *const *const u8).read().add(8) };
        let n = unsafe { table.add(3).read() } as usize;
        if n == 0 {
            continue;
        }
        let off = unsafe { (table.add(0x0e) as *const u16).read_unaligned() } as usize;
        let pairs = unsafe { table.add(off) as *const u32 };

        let mut j = 0usize;
        let mut terminated = false;
        while j + 8 <= n {
            let base = unsafe { pairs.add(j * 2) };
            if j + 16 <= n {
                unsafe { _mm_prefetch(base.add(16) as *const i8, _MM_HINT_T0) };
            }
            let v = unsafe { _mm512_loadu_si512(base as *const __m512i) };
            let shifted = _mm512_srli_epi32::<2>(v);
            let m = _mm512_mask_cmpeq_epi32_mask(0x5555, shifted, needle_vec);
            if m != 0 {
                let lane = m.trailing_zeros() as usize;
                let packed = unsafe { base.add(lane).read_unaligned() };
                if (packed & 3) == 0 && unsafe { base.add(lane + 1).read_unaligned() } != u32::MAX {
                    return 1;
                }
                terminated = true;
                break;
            }
            j += 8;
        }

        if !terminated && j < n {
            let rem = n - j;
            let elem_mask = ((1u32 << (rem * 2)) - 1) as u16;
            let key_lanes = elem_mask & 0x5555;
            let base = unsafe { pairs.add(j * 2) };
            let v = unsafe { _mm512_maskz_loadu_epi32(elem_mask, base as *const i32) };
            let shifted = _mm512_srli_epi32::<2>(v);
            let m = _mm512_mask_cmpeq_epi32_mask(key_lanes, shifted, needle_vec);
            if m != 0 {
                let lane = m.trailing_zeros() as usize;
                let packed = unsafe { base.add(lane).read_unaligned() };
                if (packed & 3) == 0 && unsafe { base.add(lane + 1).read_unaligned() } != u32::MAX {
                    return 1;
                }
            }
        }
    }
    0
}

/// In the place of `+0x47dc0`: 8 places of the table at a time.
///
/// # Safety
/// The engine's own call, on a processor with AVX-512.
unsafe extern "win64" fn open_hash_lookup(map: *const u8, key: u32, out_val: *mut u32) -> u8 {
    // SAFETY: `map` and `out_val` follow the title's `FUN_140047dc0` contract.
    unsafe {
        if (map.add(0x1c) as *const u32).read() != 0 {
            if key == u32::MAX {
                return 0;
            }
            let cap = (map.add(0x18) as *const u32).read();
            if cap == 0 {
                return 0;
            }
            let entries = (map.add(0x20) as *const *const u32).read();
            // Most often the first place says it: no wide registers then.
            let first = key & cap.wrapping_sub(1);
            let [there, value] = entries.cast::<[u32; 2]>().add(first as usize).read();
            if there == key {
                out_val.write(value);
                return 1;
            }
            if there == u32::MAX {
                return 0;
            }
            return open_hash_probe_avx512(
                entries,
                cap,
                key,
                first.wrapping_add(1) & cap.wrapping_sub(1),
                out_val,
            );
        }

        // Direct-indexed / single-entry mode (`[map + 0x1c] == 0`).
        let count = (map.add(0x6c) as *const u16).read() as u32;
        if count == 1 {
            if key == 0 {
                out_val.write(0);
                return 1;
            }
            let inner = (map.add(0x28) as *const *const u8).read();
            if (inner.add(0x1c) as *const u32).read() == key {
                out_val.write(0);
                return 1;
            }
            return 0;
        }
        if count > key {
            out_val.write(key);
            return 1;
        }
        0
    }
}

/// From the place `idx` on, 8 at a time.
#[target_feature(enable = "avx512f")]
#[inline(never)]
unsafe fn open_hash_probe_avx512(
    entries: *const u32,
    cap: u32,
    key: u32,
    mut idx: u32,
    out_val: *mut u32,
) -> u8 {
    use std::arch::x86_64::{
        __m512i, _mm512_loadu_si512, _mm512_mask_cmpeq_epi32_mask, _mm512_maskz_loadu_epi32,
        _mm512_set1_epi32,
    };

    let mask = cap.wrapping_sub(1);
    let cap_usize = cap as usize;
    let key_vec = _mm512_set1_epi32(key as i32);
    let empty_vec = _mm512_set1_epi32(-1);

    loop {
        let idx_usize = idx as usize;
        let base = unsafe { entries.add(idx_usize * 2) };
        if idx_usize + 8 <= cap_usize {
            let v = unsafe { _mm512_loadu_si512(base as *const __m512i) };
            let key_mask = _mm512_mask_cmpeq_epi32_mask(0x5555, v, key_vec);
            let empty_mask = _mm512_mask_cmpeq_epi32_mask(0x5555, v, empty_vec);
            if (key_mask | empty_mask) != 0 {
                if key_mask.trailing_zeros() < empty_mask.trailing_zeros() {
                    let lane = key_mask.trailing_zeros() as usize;
                    unsafe { out_val.write(base.add(lane + 1).read()) };
                    return 1;
                }
                return 0;
            }
            idx = idx.wrapping_add(8) & mask;
        } else {
            let rem = cap_usize - idx_usize;
            let elem_mask = ((1u32 << (rem * 2)) - 1) as u16;
            let key_lanes = elem_mask & 0x5555;
            let v = unsafe { _mm512_maskz_loadu_epi32(elem_mask, base as *const i32) };
            let key_mask = _mm512_mask_cmpeq_epi32_mask(key_lanes, v, key_vec);
            let empty_mask = _mm512_mask_cmpeq_epi32_mask(key_lanes, v, empty_vec);
            if (key_mask | empty_mask) != 0 {
                if key_mask.trailing_zeros() < empty_mask.trailing_zeros() {
                    let lane = key_mask.trailing_zeros() as usize;
                    unsafe { out_val.write(base.add(lane + 1).read()) };
                    return 1;
                }
                return 0;
            }
            idx = idx.wrapping_add(rem as u32) & mask;
        }
    }
}

#[cfg(test)]
#[path = "lookup_tests.rs"]
mod tests;
