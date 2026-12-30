//! The phone's photo is taken once its shutter flash has faded, at any frame rate.
//!
//! The shutter lays a white flash over the phone camera's picture, and the title copies the
//! photo out of that same picture a number of frames after the press (about 8, by PengVIn's
//! account). The flash fades by the clock instead, over about 200 ms. At 30 frames a second it
//! is gone when the photo is taken. At 60 it still shows, and the photo keeps a white veil.
//!
//! The title's render pass draws the flash (`title+17c1aa2`) and calls the photo's copy right
//! after (`title+17c1b25`). That call comes here. While a photo is asked and the flash just
//! drawn still shows, the copy is left for the next frame. Only the copy moves the photo on
//! (`title+2627820`), so the title asks again each frame, and the photo is taken on the first
//! one without the flash, as on the console. With no photo asked the title's copy runs as ever.
//!
//! `LARP_PHOTO_FLASH=0` takes the photo when the title does.
//!
//! From Bedrock (420813ba, `apps/larp/src/photo_flash.rs`, GPL-3.0-or-later), ported there from PengVIn 0.3.2 by joshdude (`photo_flash.rs`, GPL-3.0-or-later). Two things
//! differ: the opacity is the one the flash is drawn with (`title+28ed270` puts it over the
//! colour's own), and nothing waits but a photo.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

use crate::engine::title_code::{self, Site};

/// Where the pass state (`rdi` in the render pass, `title+17bd7f0`) keeps the flash's opacity.
const OPACITY: usize = 0x1_0FF0;
/// Its loads for the flash's draw: `vmovaps xmm0, [rdi + 0x10fe0]`, the colour, then
/// `vmovss xmm2, [rdi + 0x10ff0]`, the opacity.
const FLASH: Site =
    Site { at: 0x17C_1AA2, bytes: &[0xC5, 0xF8, 0x28, 0x87, 0xE0, 0x0F, 0x01, 0x00, 0xC5, 0xFA, 0x10, 0x97, 0xF0, 0x0F, 0x01, 0x00] };

/// The pass's call of the photo's copy, and the copy: `copy(context)`.
const CALLED: [u8; 5] = [0xE8, 0xA6, 0xE9, 0x0F, 0x01];
const CALL: Site = Site { at: 0x17C_1B25, bytes: &CALLED };
const COPY: usize = 0x28C_04D0;

/// How far the photo is. The title sets it to 2 when the picture may be copied.
const STATE: usize = 0x78D_545C;
const ASKED: u32 = 2;
/// The title's own test of it: `cmp dword ptr [rip + ..], 2`, `sete al`, `ret`.
const TEST: Site = Site { at: 0x262_7810, bytes: &[0x83, 0x3D, 0x45, 0xDC, 0x2A, 0x05, 0x02, 0x0F, 0x94, 0xC0, 0xC3] };
/// The draw puts the opacity over the colour's fourth number: `vinsertps xmm0, xmm0, xmm2, 30h`, and stores that.
const DRAWN: Site = Site { at: 0x28E_D270, bytes: &[0xC5, 0xF8, 0x28, 0x02, 0xC4, 0xE3, 0x79, 0x21, 0xC2, 0x30, 0xC5, 0xF8, 0x29, 0x01, 0xC3] };
const SITES: [&Site; 4] = [&FLASH, &CALL, &TEST, &DRAWN];

/// About one level of 255: no flash is seen below it.
const FADED: f32 = 0.004;
/// A photo waits no longer than this many frames, whatever is drawn over the picture.
const MOST: u32 = 45;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// The frames the photo asked has waited.
static WAITED: AtomicU32 = AtomicU32::new(0);

/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract.
    unsafe { title_code::compare(base, &SITES) }?;
    BASE.store(base, Relaxed);
    // SAFETY: a direct call of the title's function, compared above; the hook takes its argument
    // and reads what the pass that makes the call keeps in `rdi`.
    unsafe { larp_loader::call_site(base + CALL.at, &CALLED, from_pass as *const () as usize) }.map_err(|e| e.to_string())
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    title_code::guard(
        "LARP_PHOTO_FLASH",
        "the phone's photo waits for its flash to fade",
        "photos keep a white veil at high frame rates",
        // SAFETY: the mapped program of the build, before any thread of the game runs.
        || unsafe { place(base) },
    );
}

/// In place of the pass's call: its state, in `rdi`, goes along with the copy's argument.
#[unsafe(naked)]
unsafe extern "system" fn from_pass() {
    core::arch::naked_asm!("mov rdx, rdi", "jmp {copy}", copy = sym copy);
}

/// The photo's copy, unless the photo waits.
unsafe extern "system" fn copy(context: usize, pass: usize) {
    let base = BASE.load(Relaxed);
    // SAFETY: the photo's state, a word of the image; the state the pass has just read the
    // flash from.
    let (state, opacity) = unsafe { (&*((base + STATE) as *const AtomicU32), ((pass + OPACITY) as *const f32).read()) };
    let asked = state.load(Relaxed) == ASKED;
    if waits(asked, opacity, &WAITED) {
        return;
    }
    // SAFETY: the function the call named, with its argument.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(usize)>(base + COPY)(context) }
}

/// Whether the copy is left for the next frame.
fn waits(asked: bool, opacity: f32, waited: &AtomicU32) -> bool {
    if !asked {
        waited.store(0, Relaxed);
        return false;
    }
    let frames = waited.load(Relaxed);
    if opacity > FADED && frames < MOST {
        waited.store(frames + 1, Relaxed);
        return true;
    }
    waited.store(0, Relaxed);
    if opacity > FADED {
        tracing::warn!(frames, opacity, "photo: taken with its flash still over it, a photo waits no longer");
    } else if frames != 0 {
        tracing::info!(frames, opacity, "photo: taken once its flash had faded");
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frame, counted from the press, whose picture the photo is, and the flash in it: the
    /// title asks for the copy on the eighth, and the flash goes from 0.5 to 0 in 200 ms.
    fn photo(fps: f32, waits_for_flash: bool) -> (u32, f32) {
        let waited = AtomicU32::new(0);
        (8..)
            .map(|frame| (frame, 0.5 * (1.0 - frame as f32 / fps / 0.2).max(0.0)))
            .find(|&(_, opacity)| !waits_for_flash || !waits(true, opacity, &waited))
            .expect("it is taken in the end")
    }

    #[test]
    fn a_photo_has_no_flash_at_any_rate() {
        assert_eq!(photo(30.0, false), (8, 0.0), "the console's");
        assert!(photo(60.0, false).1 > 0.1, "the veil");
        for (fps, frame) in [(30.0, 8), (40.0, 8), (60.0, 12), (90.0, 18), (120.0, 24)] {
            let (at, opacity) = photo(fps, true);
            assert!(at == frame && opacity <= FADED, "{fps} frames a second: {at}, {opacity}");
        }
    }

    #[test]
    fn a_photo_is_taken_whatever_stays_over_the_picture() {
        let waited = AtomicU32::new(0);
        assert_eq!((0..100).find(|_| !waits(true, 1.0, &waited)), Some(MOST));
        // The next one has its own frames to wait.
        assert_eq!((0..100).find(|_| !waits(true, 1.0, &waited)), Some(MOST));
        assert!(!waits(true, f32::NAN, &waited));
    }

    #[test]
    fn frames_with_no_photo_asked_never_wait() {
        let waited = AtomicU32::new(0);
        assert!(waits(true, 0.3, &waited) && waits(true, 0.2, &waited));
        // The phone was put away: the next photo does not start with those two.
        assert!(!waits(false, 0.1, &waited));
        assert_eq!(waited.load(Relaxed), 0);
    }

    /// The title's call as the pass makes it, with its state in `rdi`.
    #[unsafe(naked)]
    unsafe extern "system" fn pass_calls(context: usize, pass: usize) {
        core::arch::naked_asm!(
            "push rdi",
            "sub rsp, 0x20",
            "mov rdi, rdx",
            "call {call}",
            "add rsp, 0x20",
            "pop rdi",
            "ret",
            call = sym from_pass,
        );
    }

    #[test]
    fn the_call_hands_on_the_pass_and_the_copys_argument() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };
        // An image with two pages of the title's: the photo's state, and a copy that counts up
        // what its argument points at (`inc dword ptr [rcx]`, `ret`).
        // SAFETY: address space of this test's own, and the two pages of it that are used.
        let (base, state) = unsafe {
            let base = VirtualAlloc(std::ptr::null(), STATE + 0x1000, MEM_RESERVE, PAGE_READWRITE) as usize;
            assert_ne!(base, 0);
            for (at, protection) in [(STATE, PAGE_READWRITE), (COPY, PAGE_EXECUTE_READWRITE)] {
                assert!(!VirtualAlloc((base + at) as *const _, 16, MEM_COMMIT, protection).is_null());
            }
            ((base + COPY) as *mut [u8; 3]).write([0xff, 0x01, 0xc3]);
            (base, &*((base + STATE) as *const AtomicU32))
        };
        BASE.store(base, Relaxed);
        let mut pass = vec![0u32; OPACITY / 4 + 1];
        let mut copies = 0u32;
        let mut frame = |asked: u32, opacity: f32, own: f32| {
            state.store(asked, Relaxed);
            pass[OPACITY / 4] = opacity.to_bits();
            // The colour's own fourth number, right before it: the draw throws it away.
            pass[OPACITY / 4 - 1] = own.to_bits();
            // SAFETY: the pages above, and a pass state as long as what is read of it.
            unsafe { pass_calls(&raw mut copies as usize, pass.as_ptr() as usize) };
            // SAFETY: only the call above writes it.
            unsafe { (&raw const copies).read_volatile() }
        };
        assert_eq!(frame(0, 0.5, 1.0), 1, "no photo asked");
        assert_eq!(frame(ASKED, 0.3, 0.0), 1, "the flash shows");
        assert_eq!(frame(ASKED, 0.1, 0.0), 1);
        assert_eq!(frame(ASKED, 0.0, 1.0), 2, "it is gone, whatever the colour says");
        assert_eq!(frame(3, 0.2, 1.0), 3, "the encoder's turn");
        // SAFETY: nothing of it is used after.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    #[test]
    fn the_places_name_what_is_read_here() {
        let i32_at = |bytes: &[u8]| i32::from_le_bytes(bytes[..4].try_into().unwrap()) as isize;
        assert_eq!((CALL.at + 5).wrapping_add_signed(i32_at(&CALLED[1..])), COPY);
        assert_eq!((TEST.at + 7).wrapping_add_signed(i32_at(&TEST.bytes[2..])), STATE);
        assert_eq!(u32::from(TEST.bytes[6]), ASKED);
        assert_eq!(i32_at(&FLASH.bytes[12..]) as usize, OPACITY);
    }

    #[test]
    fn other_code_is_left_as_it_is() {
        title_code::image::Image::new(&SITES).refuses_other_code(&SITES, place);
    }
}
