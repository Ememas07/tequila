//! What the tests of these functions share: the engine to compare with, laid out in memory from the game's own program.
use std::sync::OnceLock;
use std::time::Instant;

use super::*;
use crate::engine::program_tests::lay_out;

pub(super) struct Engine {
    pub base: usize,
}

impl Engine {
    /// # Safety
    /// `F` is the type of the function at `rva`.
    pub unsafe fn function<F: Copy>(&self, rva: usize) -> F {
        assert_eq!(size_of::<F>(), size_of::<usize>());
        // SAFETY: by contract.
        unsafe { std::mem::transmute_copy(&(self.base + rva)) }
    }
}

/// The program, as it is, of which only the functions compared here ever run.
pub(super) fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let base = lay_out().base;
        // SAFETY: laid out writable. The drawing of large triangles fills a table when it first runs, behind a lock of the thread's that a program
        // which never started has not: so the table is filled here, and the way to it taken out.
        unsafe {
            std::ptr::write_bytes((base + 0x528_3C6A) as *mut u8, 0x90, 37);
            for (i, at) in (0..16i32).enumerate() {
                ((base + 0x9E4_FF40) as *mut i32)
                    .add(i)
                    .write((at / 4) * 0xC0 + (at % 4) * 8);
            }
        }
        Engine { base }
    })
}

/// Another one, with every function here replaced as in the game: what is measured is what the engine calls, the way to it included.
pub(super) fn replaced() -> &'static Engine {
    static REPLACED: OnceLock<Engine> = OnceLock::new();
    REPLACED.get_or_init(|| {
        let laid = lay_out();
        // SAFETY: laid out writable, and nothing of it runs yet.
        unsafe {
            larp_loader::taken_for_own_program();
            for group in [&occlusion::KERNELS[..], &spatial::KERNELS, &lookup::KERNELS] {
                assert!(put_in(laid.base, &laid.info, "test", group));
            }
        }
        Engine { base: laid.base }
    })
}

pub(super) struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }
    pub fn between(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * (self.next() >> 8) as f32 / 16_777_216.0
    }
}

/// Both by turns for about a third of a second; the middle of their times, for one of the `each` calls in a run.
pub(super) fn race(
    what: &str,
    each: usize,
    mut theirs: impl FnMut() -> u32,
    mut ours: impl FnMut() -> u32,
) {
    let mut times = [const { Vec::new() }; 2];
    let start = Instant::now();
    while start.elapsed().as_millis() < 300 {
        for (who, times) in times.iter_mut().enumerate() {
            let t = Instant::now();
            let mut n = 0;
            while n == 0 || t.elapsed().as_micros() < 20 {
                std::hint::black_box(if who == 0 { theirs() } else { ours() });
                n += 1;
            }
            times.push(t.elapsed().as_secs_f64() * 1e9 / (n * each) as f64);
        }
    }
    assert_eq!(theirs(), ours(), "{what}");
    let [a, b] = times.map(|mut t| {
        t.sort_by(f64::total_cmp);
        t[t.len() / 2]
    });
    println!("{what:<64} {a:>9.1} ns  {b:>9.1} ns  {:>5.2}x", a / b);
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn a_group_goes_in_whole_or_not_at_all() {
    let laid = lay_out();
    let bytes = |k: &Kernel| {
        // SAFETY: within the program.
        unsafe { std::slice::from_raw_parts((laid.base + k.whole.rva) as *const u8, k.whole.bytes) }
            .to_vec()
    };
    let before: Vec<_> = occlusion::KERNELS.iter().map(bytes).collect();
    let last = laid.base + occlusion::KERNELS[3].whole.rva + 4000;
    // SAFETY: laid out writable, and nothing of it runs.
    unsafe {
        larp_loader::taken_for_own_program();
        let own = (last as *const u8).read();
        (last as *mut u8).write(own ^ 1);
        assert!(!put_in(laid.base, &laid.info, "test", &occlusion::KERNELS));
        (last as *mut u8).write(own);
        assert_eq!(
            occlusion::KERNELS.iter().map(bytes).collect::<Vec<_>>(),
            before
        );
        for group in [&occlusion::KERNELS[..], &spatial::KERNELS, &lookup::KERNELS] {
            assert!(put_in(laid.base, &laid.info, "test", group));
            for k in group {
                let now = bytes(k);
                assert_eq!(now[..6], [0xFF, 0x25, 0, 0, 0, 0]);
                assert_eq!(
                    usize::from_le_bytes(now[6..14].try_into().unwrap()),
                    (k.ours)()
                );
            }
            // Once they are in, they are not the engine's any more.
            assert!(!put_in(laid.base, &laid.info, "test", group));
        }
    }
}
