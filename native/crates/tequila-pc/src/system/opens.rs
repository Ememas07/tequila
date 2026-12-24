//! The engine's own files are read through Windows' cache (docs/PC_SYSTEM.md, "Files").
//!
//! It opens those it only reads past the cache, as is best on the console's drive. Here a second start, or a second load of the same things, then reads
//! them from the drive again. So such a file is opened without that wish, and Windows is told that it is read from front to back unless the engine says
//! otherwise. (`LARP_FILES_BUFFERED=0`: as the engine asks. What comes by DirectStorage has its own files: `files.rs`.)
//!
//! From Tequila's `crates/larp-hle/src/modules/files/opens.rs` (GPL-3.0-or-later), there after larp-more-better v0.6.3.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows_sys::Win32::Foundation::{GENERIC_ALL, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_APPEND_DATA, FILE_FLAG_NO_BUFFERING, FILE_FLAG_RANDOM_ACCESS, FILE_FLAG_SEQUENTIAL_SCAN, FILE_READ_DATA, FILE_WRITE_DATA,
};

use super::imports::Ours;

pub(super) fn imports() -> Vec<Ours> {
    let off = std::env::var("LARP_FILES_BUFFERED").is_ok_and(|v| v == "0" || v.eq_ignore_ascii_case("off"));
    if off { Vec::new() } else { vec![("api-ms-win-core-file-l1-1-0.dll", "CreateFileW", open as *const () as usize)] }
}

/// How a file is opened that the engine wants so.
fn cached(access: u32, how: u32) -> u32 {
    const ANY: u32 = 0x0200_0000;
    let reads = access & (GENERIC_READ | FILE_READ_DATA) != 0;
    let writes = access & (GENERIC_WRITE | GENERIC_ALL | ANY | FILE_WRITE_DATA | FILE_APPEND_DATA) != 0;
    if !reads || writes {
        return how;
    }
    let how = how & !FILE_FLAG_NO_BUFFERING;
    if how & FILE_FLAG_RANDOM_ACCESS != 0 { how } else { how | FILE_FLAG_SEQUENTIAL_SCAN }
}

unsafe extern "system" fn open(
    name: *const u16,
    access: u32,
    share: u32,
    security: *const SECURITY_ATTRIBUTES,
    make: u32,
    how: u32,
    like: HANDLE,
) -> HANDLE {
    static SAID: AtomicBool = AtomicBool::new(false);
    let given = cached(access, how);
    if how & !given & FILE_FLAG_NO_BUFFERING != 0 && !SAID.swap(true, Relaxed) {
        tracing::info!("files: the engine reads files past Windows' cache; they go through it here (LARP_FILES_BUFFERED=0: they do not)");
    }
    // SAFETY: as the engine asked, but for that.
    unsafe { CreateFileW(name, access, share, security, make, given, like) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_read_goes_through_the_cache() {
        const OVERLAPPED: u32 = 0x4000_0000;
        assert_eq!(cached(GENERIC_READ, FILE_FLAG_NO_BUFFERING | OVERLAPPED), FILE_FLAG_SEQUENTIAL_SCAN | OVERLAPPED);
        assert_eq!(cached(FILE_READ_DATA, FILE_FLAG_NO_BUFFERING | FILE_FLAG_RANDOM_ACCESS), FILE_FLAG_RANDOM_ACCESS);
        for access in [GENERIC_READ | GENERIC_WRITE, GENERIC_WRITE, GENERIC_ALL, 0, FILE_READ_DATA | FILE_APPEND_DATA] {
            assert_eq!(cached(access, FILE_FLAG_NO_BUFFERING), FILE_FLAG_NO_BUFFERING, "{access:#x}");
        }
    }

    #[test]
    fn a_file_is_opened_as_ever() {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, OPEN_EXISTING, ReadFile};
        let path = std::env::temp_dir().join(format!("tequila-opens-{}", std::process::id()));
        std::fs::write(&path, b"abc").unwrap();
        let name: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).chain([0]).collect();
        // SAFETY: a file of the test's. (Past the cache a read of three bytes would be refused.)
        unsafe {
            let file = open(name.as_ptr(), GENERIC_READ, FILE_SHARE_READ, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_NO_BUFFERING, std::ptr::null_mut());
            assert_ne!(file, INVALID_HANDLE_VALUE);
            let (mut bytes, mut n) = ([0u8; 3], 0);
            assert!(ReadFile(file, bytes.as_mut_ptr().cast(), 3, &mut n, std::ptr::null_mut()) != 0 && n == 3 && &bytes == b"abc");
            CloseHandle(file);
        }
        std::fs::remove_file(path).unwrap();
    }
}
