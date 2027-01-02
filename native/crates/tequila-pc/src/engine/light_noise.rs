//! The noise of the engine's bounced light goes on from frame to frame instead of starting again every 32 frames. Only with
//! `LARP_LIGHT_NOISE_FREE=1`.
//!
//! Each frame's preparation (+0x22A494) counts frames and keeps the count's low 5 bits, or its low 16 while the engine gathers light without end
//! (+0x52053D0 says so). The light's constants take it from +0x876A1C0, and the programs draw from it where a probe stands and which way its rays go.
//! With 5 bits a still view gets the same 32 pictures of grain over and over, which shows as a pulse. With this the count always keeps 16 bits.
//!
//! Not on by itself: one round of 32 frames is what our steady indirect light keeps and judges a lamp by (`shaders/programs/34fb51b8a0312e82`), and
//! how the two look together has not been seen. PengVIn has it off by itself too.
//!
//! From PengVIn 0.3.4 (`058be65`, `light_noise.rs`, GPL-3.0-or-later).

const SWITCH: &str = "LARP_LIGHT_NOISE_FREE";
const AT: usize = 0x22_A4A0;
/// From where the count's width is chosen to where the count is stored. Only the first number changes.
const KEEPS: [u8; 27] = [
    0xBA, 0x1F, 0x00, 0x00, 0x00, // mov edx, 1Fh
    0xFF, 0xC1, // inc ecx
    0x84, 0xC0, // test al, al
    0x41, 0x0F, 0x45, 0xD0, // cmovne edx, r8d (FFFFh)
    0x21, 0xCA, // and edx, ecx
    0x89, 0x15, 0x6F, 0xFC, 0x53, 0x08, // mov [+0x876A124], edx
    0x89, 0x15, 0x05, 0xFD, 0x53, 0x08, // mov [+0x876A1C0], edx
];
/// `mov edx, 0FFFFh`.
const KEEPS_16_BITS: [u8; 5] = [0xBA, 0xFF, 0xFF, 0x00, 0x00];

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    if larp_core::switch::on(SWITCH) {
        // SAFETY: by contract.
        unsafe { place(base) };
    }
}

/// # Safety
/// As [`install`].
unsafe fn place(base: usize) {
    if !super::image::matches(base, AT, &KEEPS) {
        tracing::warn!("the engine: the light's noise: other code at +{AT:#x}; left as it is ({SWITCH})");
        return;
    }
    // SAFETY: by contract; one whole instruction for another of its length.
    match unsafe { super::change(base, AT, &KEEPS[..KEEPS_16_BITS.len()], &KEEPS_16_BITS, "the light's noise") } {
        Ok(()) => tracing::info!("the engine: the light's noise goes on past 32 frames ({SWITCH})"),
        Err(why) => tracing::warn!("{why}; left as it is ({SWITCH})"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::title_code::{Site, image::Image};
    use super::*;

    #[test]
    fn only_the_width_of_the_count_changes() {
        let image = Image::new(&[&Site { at: AT, bytes: &KEEPS }]);
        // SAFETY: the test's own image.
        unsafe { place(image.base) };
        let now = image.read(AT, KEEPS.len());
        assert_eq!(now[..5], KEEPS_16_BITS);
        assert_eq!(now[5..], KEEPS[5..]);
    }

    #[test]
    fn other_code_is_left_alone() {
        let image = Image::new(&[&Site { at: AT, bytes: &KEEPS }]);
        image.write(AT + 20, &[0]);
        let before = image.read(AT, KEEPS.len());
        // SAFETY: as above.
        unsafe { place(image.base) };
        assert_eq!(image.read(AT, KEEPS.len()), before);
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_game_s_program_keeps_the_count_here() {
        let laid = super::super::program_tests::lay_out();
        assert!(super::super::image::matches(laid.base, AT, &KEEPS));
    }
}
