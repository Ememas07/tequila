//! Functions of the engine's own written anew by hand for processors with AVX-512: what it leaves out of a frame (occlusion, distance) and what it
//! looks up most. Each gives what the engine's function gives, to the last bit; the tests run both beside each other on the game's own code.
//!
//! - `LARP_AVX512=1` (the launcher's switch): all of them. Without it, or without AVX-512, there is none, and the engine's own code (AVX2) stays as it is.
//! - `LARP_AVX512_OCCLUSION=0`: not the four of the occlusion culling ([`occlusion`]).
//! - `LARP_AVX512_CULL=0`: not the two of the culling by distance and its grid ([`spatial`]).
//! - `LARP_AVX512_LOOKUP=0`: not the lookups ([`lookup`]).
//! - `LARP_AVX512_STATS=1`: every ten seconds the log says what the occlusion culling did.
//!
//! The look through the sparse table (`hotspots`) and the buffer comparison go by `LARP_PC_AVX512` alone.
//!
//! The processor is asked once, when they are put in: the engine then jumps straight to the version for it, and no call asks again.
// (Rust has these instructions since 1.89; the lint asks of the version the workspace names, and the toolchain is pinned above both.)
#![allow(clippy::incompatible_msrv)]
// (`!(a > b)` is meant so: what is no number goes the way it goes in the engine.)
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::enabled;

mod lookup;
mod occlusion;
mod spatial;
mod tally;

/// A function of the engine's as a whole: every byte of it is compared before its first ones are changed.
struct Whole {
    rva: usize,
    bytes: usize,
    /// BLAKE3 of all its bytes.
    hash: &'static str,
}

/// One function and what stands in its place. (`ours` is a function because an address is no constant.)
struct Kernel {
    what: &'static str,
    whole: Whole,
    ours: fn() -> usize,
}

/// `jmp [rip+0]` and the address behind it.
const JUMP: usize = 14;

/// Whether Windows and the processor have what the functions here are compiled for.
pub(super) fn has_avx512() -> bool {
    is_x86_feature_detected!("avx512f")
        && is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("fma")
}

/// For the kinds of these functions: whether the player and the processor want them.
pub(super) fn wanted(switch: &str) -> bool {
    has_avx512() && larp_core::switch::on("LARP_AVX512") && enabled(switch)
}

impl Whole {
    /// # Safety
    /// The program is mapped at `base`.
    unsafe fn is_there(&self, base: usize, info: &larp_pe::ImageInfo) -> bool {
        const EXECUTE: u32 = 0x2000_0000;
        let end = self.rva + self.bytes;
        let in_code = info.sections.iter().any(|s| {
            let start = s.rva as usize;
            s.characteristics & EXECUTE != 0
                && start <= self.rva
                && end - start <= s.virtual_size.min(s.file_size) as usize
        });
        // SAFETY: within a section of the program.
        in_code
            && blake3::hash(unsafe {
                std::slice::from_raw_parts((base + self.rva) as *const u8, self.bytes)
            })
            .to_hex()
            .as_str()
                == self.hash
    }
}

/// Puts a group in: all of them or, if one does not fit, none.
///
/// # Safety
/// The program is mapped at `base` and nothing of it runs yet.
unsafe fn put_in(base: usize, info: &larp_pe::ImageInfo, group: &str, kernels: &[Kernel]) -> bool {
    // SAFETY: by contract.
    if let Some(other) = kernels
        .iter()
        .find(|k| !unsafe { k.whole.is_there(base, info) })
    {
        tracing::warn!(
            "AVX-512, {group}: the engine's own stays, for another function is at +{:#x} ({})",
            other.whole.rva,
            other.what
        );
        return false;
    }
    let mut done: Vec<(usize, [u8; JUMP], [u8; JUMP])> = Vec::with_capacity(kernels.len());
    for k in kernels {
        let at = base + k.whole.rva;
        // SAFETY: compared above, and longer than a jump.
        let old = unsafe { (at as *const [u8; JUMP]).read() };
        let mut new = [0; JUMP];
        new[..6].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
        new[6..].copy_from_slice(&((k.ours)() as u64).to_le_bytes());
        // SAFETY: by contract. What is written over is never run again: nothing jumps into the middle of these functions, and none has a way back.
        if let Err(e) = unsafe { larp_loader::patch(at, &old, &new) } {
            tracing::warn!(
                "AVX-512, {group}: the engine's own stays: +{:#x} ({}): {e}",
                k.whole.rva,
                k.what
            );
            for (at, old, new) in done.into_iter().rev() {
                // SAFETY: as above; these are the bytes that were there.
                if let Err(e) = unsafe { larp_loader::patch(at, &new, &old) } {
                    tracing::error!(
                        "AVX-512, {group}: +{:#x} could not be put back: {e}",
                        at - base
                    );
                }
            }
            return false;
        }
        done.push((at, old, new));
    }
    tracing::info!(
        "AVX-512, {group}: {} of the engine's functions replaced",
        kernels.len()
    );
    true
}

/// Call after every other change of the engine: others compare and decode the whole of its code.
pub(super) fn install(base: usize, info: &larp_pe::ImageInfo) {
    if super::places().is_err() {
        return;
    }
    if !larp_core::switch::on("LARP_AVX512") {
        return;
    }
    if !has_avx512() {
        tracing::info!("AVX-512: this processor has none; the engine's own code stays");
        return;
    }
    occlusion::set_image_base(base);
    spatial::set_image_base(base);
    // SAFETY: the program of this build is mapped at `base` and does not run yet (the caller's).
    unsafe {
        if wanted("LARP_AVX512_OCCLUSION")
            && put_in(base, info, "occlusion culling", &occlusion::KERNELS)
            && larp_core::switch::on("LARP_AVX512_STATS")
        {
            tell_counts();
        }
        if wanted("LARP_AVX512_CULL") {
            put_in(base, info, "culling by distance", &spatial::KERNELS);
        }
        if wanted("LARP_AVX512_LOOKUP") {
            put_in(base, info, "lookups", &lookup::KERNELS);
        }
    }
}

fn tell_counts() {
    let told = std::thread::Builder::new()
        .name("avx512-counts".into())
        .spawn(|| {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(10));
                tracing::info!("AVX-512: since the start {:?}", occlusion::counts());
            }
        });
    if let Err(e) = told {
        tracing::warn!("AVX-512: nobody tells the counts: {e}");
    }
}

#[cfg(test)]
mod tests;
