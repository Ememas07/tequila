//! Against the game's program itself, which is only read: `TEQUILA_TEST_PROGRAM=<its exe>`. It is laid out in memory as Windows would, and every
//! change of [`super::install`] goes in, in its order: so the bytes at each place are those the change expects, and no two of them want the same.
//! None of its code runs.
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

/// A program laid out in memory, for good (what is put into it stays reachable).
pub(super) struct Laid {
    pub base: usize,
}

pub(super) fn lay_out() -> Laid {
    let file = std::fs::read(std::env::var_os("TEQUILA_TEST_PROGRAM").expect("TEQUILA_TEST_PROGRAM")).unwrap();
    assert_eq!(blake3::hash(&file).to_hex().as_str(), crate::title::BUILD, "another build of the game");
    let info = larp_pe::ImageInfo::parse(&file).unwrap();
    let bytes = info.size_of_image as usize;
    // SAFETY: memory of the test's own, as large as the program says.
    let base = unsafe { VirtualAlloc(std::ptr::null(), bytes, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE) } as usize;
    assert_ne!(base, 0);
    for section in &info.sections {
        let n = section.file_size.min(section.virtual_size) as usize;
        let from = &file[section.file_offset as usize..][..n];
        // SAFETY: the section lies in the program.
        unsafe { std::ptr::copy_nonoverlapping(from.as_ptr(), (base + section.rva as usize) as *mut u8, n) };
    }
    Laid { base }
}

/// Places whose changes only warn if they do not fit: each must be another than the program's own.
const CHANGED: &[(usize, &str)] = &[
    (0xDA_B0EE, "a child that is gone"),
    (0xDA_B157, "a child that is gone, the second place"),
    (0x04A9_D780, "repairs"),
    (0x00C3_2580, "an empty pool of elements"),
    (0x05AD_A160, "contexts of a frame's batches"),
    (0x0247_8E22, "the block with the pools of records"),
    (0x050C_EF10, "how large the small pools are"),
    (0x050E_477F, "a motion task's lock, the driver"),
    (0x0021_7E36, "a motion task's lock, timed"),
    (0x050E_4B88, "a motion task's lock, untimed"),
    (0x0021_7F59, "a sleep on a motion task's lock"),
    (0x0542_26BF, "a sleep on a motion task's lock, the last"),
    (0x0262_6830, "a vehicle buffer pool, giving"),
    (0x0262_6930, "a vehicle buffer pool, taking"),
    (0x00AD_5100, "a vehicle buffer pool, again"),
    (0x00C3_263B, "the trap of an empty pool"),
    (0x050E_B750, "the search for an instance"),
];

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn every_change_of_the_engine_fits_the_program_and_the_others() {
    let laid = lay_out();
    // SAFETY: the program of this build, of which nothing ever runs.
    unsafe {
        super::threads::recording_threads(laid.base);
        super::install(laid.base).unwrap();
        // Compared with a second one, which nothing has touched.
        let own = lay_out();
        let at = |base: usize, rva: usize| std::slice::from_raw_parts((base + rva) as *const u8, 10);
        let same: Vec<_> = CHANGED.iter().filter(|(rva, _)| at(laid.base, *rva) == at(own.base, *rva)).collect();
        assert!(same.is_empty(), "not changed: {same:x?}");
        let w = super::places().unwrap().weather.unwrap();
        for f in [w.clear_weather_persist, w.update_dynamic, w.update_overtime, w.weather_clock_load] {
            assert_ne!(at(laid.base, f.rva), at(own.base, f.rva), "the weather at +{:#x}", f.rva);
        }
    }
}
