//! An ambient entry marked as taken once it is made, not before (`LARP_LATE_MARK`).
//!
//! `sub_140E50F40` takes a place in the pool of ambient entries and marks it as taken. Only then does it map the memory of that place, make the
//! entry, which starts by emptying the pointers in it, and fill those pointers. A clear of the world (`sub_141580F60`: a teleport, another save)
//! goes over the places marked as taken and writes through one of the pointers. It is a task of the same frame, and nothing puts one of the two
//! before the other: an entry met too early has no pointer yet, or no memory.
//!
//! The mark comes last here, once the entry is whole. Nothing the title calls in between looks at the marks. What goes over the new entries later in
//! the frame (`sub_14005B610`, `sub_144FE66F0`) looks at the mark of each before anything else, so an entry that a clear took away again is passed
//! over. [`super::world_clear`] also keeps the two tasks apart.
//!
//! On by default. `LARP_LATE_MARK=0` leaves the title's order.
//!
//! From Bedrock (`apps/larp/src/guards/entries.rs`, commit 420813b, GPL-3.0-or-later), after PengVIn v0.3.2 (`d3d6687`, joshdude, GPL-3.0-or-later,
//! `crates/pengvin-game/src/world_clear_sync.rs`).
use super::title_code::{self, Site};

const SWITCH: &str = "LARP_LATE_MARK";

/// `mov eax,[rcx+30h]; mov r8,[rcx+28h]; or [r8+r9*4],eax`: marks the place in r9 of the pool in rcx.
const MARK: Site = Site { at: 0xE5_0F92, bytes: &[0x8B, 0x41, 0x30, 0x4C, 0x8B, 0x41, 0x28, 0x43, 0x09, 0x04, 0x88] };
/// As many bytes, in two instructions that do nothing.
const NOTHING: [u8; 11] = [0x0F, 0x1F, 0x84, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0F, 0x1F, 0x00];
/// The call of [`STORE`] that writes the number of the place, in rdx, in the entry: the last thing written there.
const LAST: Site = Site { at: 0xE5_1040, bytes: &[0xE8, 0xBB, 0x2E, 0x05, 0x04] };
/// `mov [rcx],rdx; ret`.
const STORE: Site = Site { at: 0x4EA_3F00, bytes: &[0x48, 0x89, 0x11, 0xC3] };
/// Where the title keeps the address of the pool.
const POOL: usize = 0xA04_EC10;
/// `mov rcx,[POOL]`.
const LOADS: Site = Site { at: 0xE5_0F49, bytes: &[0x48, 0x8B, 0x0D, 0xC0, 0xDC, 0x1F, 0x09] };

const SITES: [&Site; 8] = [
    &LOADS,
    // lock cmpxchg [rcx+20h],r11; jne; lock inc dword [rcx+10h]: the place is taken
    &Site { at: 0xE5_0F86, bytes: &[0xF0, 0x4C, 0x0F, 0xB1, 0x59, 0x20, 0x75, 0xD0, 0xF0, 0xFF, 0x41, 0x10] },
    &MARK,
    // mov rdi,[rcx]; test rdi,rdi; je; mov eax,[rcx+8]; imul eax,edx; add rdi,rax; cmp qword [rcx+18h],0; je; mov rdx,rdi; call (its memory);
    // mov rcx,rdi; call (makes it): nothing here reads what the mark left in rax and r8
    &Site {
        at: 0xE5_0F9D,
        bytes: &[
            0x48, 0x8B, 0x39, 0x48, 0x85, 0xFF, 0x0F, 0x84, 0xA6, 0x00, 0x00, 0x00, 0x8B, 0x41, 0x08, 0x0F, 0xAF, 0xC2, 0x48, 0x01, 0xC7, 0x48, 0x83, 0x79,
            0x18, 0x00, 0x74, 0x08, 0x48, 0x89, 0xFA, 0xE8, 0x6F, 0xB0, 0x1F, 0xFF, 0x48, 0x89, 0xF9, 0xE8, 0x87, 0x00, 0x00, 0x00,
        ],
    },
    // mov edx,eax: the number of the place
    &Site { at: 0xE5_1011, bytes: &[0x89, 0xC2] },
    &LAST,
    // mov rax,rdi; add rsp,28h; pop rdi; pop rsi; ret: nothing volatile is needed behind the call
    &Site { at: 0xE5_1045, bytes: &[0x48, 0x89, 0xF8, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3] },
    &STORE,
];

/// In place of the call of [`STORE`]: the same, then the mark, which other threads see only after all that was written before it.
fn last(pool: usize) -> Vec<u8> {
    let mut stub = vec![0x48, 0x89, 0x11]; // mov [rcx],rdx
    stub.extend([0x48, 0xB8]); // mov rax,<where the address of the pool is>
    stub.extend((pool as u64).to_le_bytes());
    stub.extend([0x48, 0x8B, 0x00]); // mov rax,[rax]
    stub.extend([0x8B, 0x48, 0x30]); // mov ecx,[rax+30h]
    stub.extend([0x48, 0x8B, 0x40, 0x28]); // mov rax,[rax+28h]
    stub.extend([0xF0, 0x09, 0x0C, 0x90]); // lock or [rax+rdx*4],ecx
    stub.push(0xC3);
    stub
}

/// # Safety
/// `base` is where the program of this build is mapped, and nothing of it runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: compared first. The late mark goes in before the early one goes: with the first change alone a place is marked twice, which is the
    // same as once; without either it would never be.
    unsafe {
        title_code::compare(base, &SITES)?;
        larp_loader::call_stub(base + LAST.at, LAST.bytes, &last(base + POOL)).map_err(|e| e.to_string())?;
        larp_loader::patch(base + MARK.at, MARK.bytes, &NOTHING).map_err(|e| e.to_string())
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    let without = "a teleport can meet an entry that is half made";
    // SAFETY: by contract.
    title_code::guard(SWITCH, "ambient entries marked once they are made", without, || unsafe { place(base) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    const PLACES: u32 = 3;
    const ENTRY: usize = 0xCB0;
    const TAKEN: u32 = 0x1_FFFF;

    #[test]
    fn the_comparisons_name_the_pool_and_what_is_called() {
        let to = |end: usize, distance: &[u8]| end.wrapping_add_signed(i32::from_le_bytes(distance.try_into().unwrap()) as isize);
        assert_eq!(to(LOADS.at + 7, &LOADS.bytes[3..]), POOL);
        assert_eq!(to(LAST.at + 5, &LAST.bytes[1..]), STORE.at);
    }

    /// The title's lines this relies on, with the test's own in the gaps: `(_, place) -> entry`. The entry made is given, at its start, the mark its
    /// place had then.
    fn title() -> Image {
        let image = Image::new(&SITES);
        image.write(0xE5_0F40, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE]); // push rsi; push rdi; sub rsp,28h; mov rsi,rcx
        image.write(0xE5_0F50, &[0x41, 0x89, 0xD1, 0x48, 0x8B, 0x41, 0x20, 0x49, 0x89, 0xC3, 0xEB, 0x2A]); // mov r9d,edx; mov rax,[rcx+20h]; mov r11,rax; jmp to the cmpxchg
        image.write(0xE5_0FC9, &[0x48, 0x8D, 0x8F, 0x80, 0x0A, 0x00, 0x00, 0x44, 0x89, 0xCA, 0xEB, 0x6B]); // lea rcx,[rdi+0A80h]; mov edx,r9d; jmp LAST
        let mut made = vec![0x48, 0xB8]; // mov rax,<where the address of the pool is>
        made.extend(((image.base + POOL) as u64).to_le_bytes());
        made.extend([0x48, 0x8B, 0x00, 0x48, 0x8B, 0x40, 0x28]); // mov rax,[rax]; mov rax,[rax+28h]
        made.extend([0x42, 0x8B, 0x04, 0x88, 0x89, 0x01, 0xC3]); // mov eax,[rax+r9*4]; mov [rcx],eax; ret
        image.write(0xE5_1050, &made);
        image
    }

    /// A free place holds the number of the next one, and how often it was taken.
    fn free(n: u32) -> u32 {
        5 << 17 | (n + 1)
    }

    /// Makes an entry in each place in turn: the mark while it was made, and the marks of all the places after.
    fn make_all(image: &Image) -> Vec<(u32, Vec<u32>)> {
        let mut entries = vec![0u64; PLACES as usize * ENTRY / 8];
        let mut marks: Vec<u32> = (0..PLACES).map(free).collect();
        // Entries, their size and how many places there are, those taken, no memory to map, the first free one, marks, a mark.
        let mut pool = [entries.as_mut_ptr() as u64, u64::from(PLACES) << 32 | ENTRY as u64, 0, 0, 0, marks.as_mut_ptr() as u64, u64::from(TAKEN)];
        image.write(POOL, &(pool.as_mut_ptr() as u64).to_le_bytes());
        let mut all = Vec::new();
        for n in 0..PLACES {
            // SAFETY: the code above, with the signature it is written for, on a pool laid out as it reads it.
            let (entry, seen, number) = unsafe {
                let make: unsafe extern "system" fn(usize, u32) -> *const u64 = std::mem::transmute(image.base + 0xE5_0F40);
                let entry = make(0, n);
                (entry as usize, entry.cast::<u32>().read(), entry.add(0xA80 / 8).read())
            };
            assert_eq!((entry, number), (entries.as_ptr() as usize + n as usize * ENTRY, u64::from(n)));
            // SAFETY: the list above, which the code writes through its address.
            all.push((seen, (0..PLACES as usize).map(|i| unsafe { marks.as_ptr().add(i).read_volatile() }).collect()));
        }
        // SAFETY: as above.
        assert_eq!(unsafe { (&raw const pool[2]).read_volatile() }, u64::from(PLACES));
        all
    }

    #[test]
    fn a_place_is_marked_once_its_entry_is_made() {
        let image = title();
        let taken = |n: u32| free(n) | TAKEN;
        let after = [[taken(0), free(1), free(2)], [taken(0), taken(1), free(2)], [taken(0), taken(1), taken(2)]];
        for (n, (seen, marks)) in (0..PLACES).zip(make_all(&image)) {
            assert_eq!((seen, marks.as_slice()), (taken(n), after[n as usize].as_slice()), "the title's own order, {n}");
        }
        // SAFETY: code of this test, in memory of its own.
        unsafe { place(image.base) }.unwrap();
        for (n, (seen, marks)) in (0..PLACES).zip(make_all(&image)) {
            assert_eq!((seen, marks.as_slice()), (free(n), after[n as usize].as_slice()), "{n}");
        }
    }

    #[test]
    fn other_code_changes_nothing() {
        Image::new(&SITES).refuses_other_code(&SITES, place);
    }
}
