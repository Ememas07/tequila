//! The light cache is cleared after a change of the graphics settings (`LARP_LIGHT_CACHE_CLEAR`).
//!
//! A change of the settings during play has the title make the buffers and pictures of its light cache again, with whatever
//! their memory held before, and ask for them to be cleared: it sets a flag. But the preparation of each frame writes that
//! flag anew before anybody reads it, and only from whether a loading screen has just gone. So the request is lost, and
//! light keeps colours that were never there.
//!
//! The request now goes where the preparation looks: into the byte that says that the last frame had a loading screen,
//! which lies right behind the flag. The next frame has none, so its preparation finds that one has just gone and sets the
//! flag itself. One byte of the title's code changes, the distance to what it writes. Nothing else reads or writes that byte.
//!
//! `LARP_LIGHT_CACHE_CLEAR=0` leaves the title's request.
//!
//! From Mandy (6bbf8219, `apps/leonida/src/light_cache.rs`), which has it after WingVIn (89fc708, `light_cache.rs`), both
//! GPL-3.0-or-later. The bytes are written out here.

use crate::engine::title_code::{self, Site};

/// The request: `mov byte [rip+..], 1`, to the flag.
const ASKS: Site = Site { at: 0x570_97D1, bytes: &[0xC6, 0x05, 0x00, 0x47, 0x44, 0x01, 0x01] };
/// The same, to the byte behind it.
const ASKS_THERE: [u8; 7] = [0xC6, 0x05, 0x01, 0x47, 0x44, 0x01, 0x01];
/// Where the preparation compares that byte (`cmp [rip+..], bl`), and where it writes it for the next frame (`mov [rip+..], bl`).
const DECIDES: Site = Site { at: 0x22_CCDE, bytes: &[0x38, 0x1D, 0xF5, 0x11, 0x92, 0x06] };
const KEEPS: Site = Site { at: 0x22_D167, bytes: &[0x88, 0x1D, 0x6C, 0x0D, 0x92, 0x06] };
const SITES: [&Site; 3] = [&ASKS, &DECIDES, &KEEPS];

/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract; the instruction stays one of its length that writes a byte of the title's data.
    unsafe {
        title_code::compare(base, &SITES)?;
        larp_loader::patch(base + ASKS.at, ASKS.bytes, &ASKS_THERE).map_err(|e| e.to_string())
    }
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    title_code::guard(
        "LARP_LIGHT_CACHE_CLEAR",
        "the light cache is cleared after a change of the graphics settings",
        "light can keep wrong colours after one",
        // SAFETY: the mapped program of the build, before any thread of the game runs.
        || unsafe { place(base) },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_goes_where_the_preparation_looks() {
        // (A distance counts from the end of its instruction; it is at 2 in all of them.)
        let named = |at: usize, code: &[u8]| (at + code.len()).wrapping_add_signed(i32::from_le_bytes(code[2..6].try_into().unwrap()) as isize);
        let (before, after) = (named(ASKS.at, ASKS.bytes), named(ASKS.at, &ASKS_THERE));
        assert_eq!((before, after), (0x6B4_DED8, 0x6B4_DED9));
        assert_eq!(after, named(DECIDES.at, DECIDES.bytes));
        assert_eq!(after, named(KEEPS.at, KEEPS.bytes));
    }

    /// The changed instruction, run: the byte behind the flag is written, and only that one.
    #[test]
    fn the_changed_request_sets_the_byte_behind_the_flag() {
        let image = title_code::image::Image::new(&SITES);
        image.write(0x6B4_DED8, &[0; 3]);
        // SAFETY: the test's own image.
        unsafe { place(image.base) }.unwrap();
        image.write(ASKS.at + ASKS.bytes.len(), &[0xC3]); // ret
        // SAFETY: the instruction and the `ret` behind it; it writes to the image's data above.
        unsafe { std::mem::transmute::<usize, extern "system" fn()>(image.base + ASKS.at)() };
        assert_eq!(image.read(0x6B4_DED8, 3), [0, 1, 0]);
    }

    #[test]
    fn other_code_is_left_as_it_is() {
        title_code::image::Image::new(&SITES).refuses_other_code(&SITES, place);
    }
}
