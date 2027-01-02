//! The engine draws its masks of glass, rain, lights and particles for the upscaler (DLSS, FSR, XeSS), which is told by them where to trust the
//! frames before less.
//!
//! Its FidelityFX upscaler, which ours stand in for, asks for the masks with one byte of its object (+0x98). The object is made with 0 there and
//! nothing writes it again, so the masks were never drawn. It is asked at three places, where the masks are made, filled and handed over, and all
//! three now take the 0 for a yes. Where one cannot be changed none is: masks handed over but never made would be a wild pointer.
//!
//! From Vilocity (`1d92b50`, `gamefixes.rs`, GPL-3.0-or-later). `LARP_UPSCALER_MASKS=0` leaves them out.

const SWITCH: &str = "LARP_UPSCALER_MASKS";
/// `cmp byte ptr [rsi+98h], 1`, then the same of `rdi` twice: where, and the instruction.
static TESTS: [(usize, [u8; 7]); 3] = [
    (0x28F_094E, [0x80, 0xBE, 0x98, 0, 0, 0, 1]), // made
    (0x28E_F77F, [0x80, 0xBF, 0x98, 0, 0, 0, 1]), // filled
    (0x28F_003C, [0x80, 0xBF, 0x98, 0, 0, 0, 1]), // handed over
];

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet. An error: a change could not be undone, and the program must not start.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if !super::enabled(SWITCH) {
        tracing::info!("the engine: no masks for the upscaler ({SWITCH})");
        return Ok(());
    }
    let places = TESTS.each_ref().map(|(rva, old)| (*rva, old.as_slice()));
    let what = "the upscaler's masks";
    // SAFETY: by contract; each write changes the number of one comparison.
    let placed = unsafe {
        super::all_or_none(base, what, &places, |n| {
            let (rva, old) = TESTS[n];
            let mut new = old;
            new[6] = 0;
            super::change(base, rva, &old, &new, what)
        })
    }?;
    if placed {
        tracing::info!("the engine: the game draws its masks for the upscaler ({SWITCH}=0: as the game)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::title_code::{Site, image::Image};
    use super::*;

    fn image() -> Image {
        let sites = TESTS.each_ref().map(|(at, bytes)| Site { at: *at, bytes: bytes.as_slice() });
        Image::new(&sites.each_ref())
    }

    fn there(image: &Image) -> [Vec<u8>; 3] {
        TESTS.each_ref().map(|(at, bytes)| image.read(*at, bytes.len()))
    }

    #[test]
    fn all_three_tests_ask_for_nought() {
        let image = image();
        // SAFETY: the test's own image.
        unsafe { install(image.base) }.unwrap();
        for (now, (_, was)) in there(&image).iter().zip(&TESTS) {
            assert_eq!((now[..6].to_vec(), now[6]), (was[..6].to_vec(), 0));
        }
    }

    #[test]
    fn where_one_differs_none_is_changed() {
        for (at, _) in TESTS {
            let image = image();
            image.write(at + 2, &[0x99]);
            let before = there(&image);
            // SAFETY: the test's own image.
            unsafe { install(image.base) }.unwrap();
            assert_eq!(there(&image), before, "+{at:#x}");
        }
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_game_s_program_has_the_three_tests() {
        let laid = super::super::program_tests::lay_out();
        for (at, bytes) in TESTS {
            assert!(super::super::image::matches(laid.base, at, &bytes), "+{at:#x}");
        }
    }
}
