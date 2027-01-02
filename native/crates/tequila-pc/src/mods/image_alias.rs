//! Mods that look the title's image up as a module named `larp-image-<16 hex digits>[.dll]`. Here the title is the program itself, so no module has that name.
//!
//! Off unless named: `LARP_MODS_IMAGE_ALIAS=foo.asi,bar.dll` (mod file names, any case). While a listed mod loads, before it runs, its own imports of
//! `GetModuleHandleW`, `GetModuleHandleA` and `GetProcAddress` are pointed at ours. Ours ask Windows first, and answer with the program's base only
//! when Windows finds nothing under such a name. A `GetModuleHandle` the mod looks up with `GetProcAddress` is ours too. Nobody else's imports change.
//! Delay-loaded imports are left alone.
//!
//! Opt-in module-handle alias lookup for legacy mods.
use std::ffi::{CStr, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

const PREFIX: &[u8] = b"larp-image-";
/// The most units of a name that are read, the terminator included.
const LONGEST: usize = 260;
const LOADED: u32 = 1;

static TITLE_BASE: AtomicUsize = AtomicUsize::new(0);
/// What a listed mod's import of `GetProcAddress` said when it was not Windows' (another hook of ours), which ours then goes on to.
static CHAINED: AtomicUsize = AtomicUsize::new(0);

/// `UNICODE_STRING`.
#[repr(C)]
#[allow(dead_code)] // Windows' layout; not every field is read.
struct Name {
    length: u16,
    capacity: u16,
    text: *const u16,
}

/// `LDR_DLL_LOADED_NOTIFICATION_DATA`.
#[repr(C)]
#[allow(dead_code)]
struct LoadedData {
    flags: u32,
    full_name: *const Name,
    base_name: *const Name,
    base: usize,
    size: u32,
}

type Callback = unsafe extern "system" fn(u32, *const LoadedData, *mut c_void);
type Register = unsafe extern "system" fn(u32, Option<Callback>, *mut c_void, *mut *mut c_void) -> i32;
type Unregister = unsafe extern "system" fn(*mut c_void) -> i32;
type GetProc = unsafe extern "system" fn(*mut c_void, *const u8) -> usize;

fn parse_list(value: &str) -> Vec<String> {
    value.split(',').map(|name| name.trim().to_lowercase()).filter(|name| !name.is_empty()).collect()
}

/// The listed mods; none unless `LARP_MODS_IMAGE_ALIAS` names some.
pub(super) fn listed() -> Vec<String> {
    std::env::var("LARP_MODS_IMAGE_ALIAS").map_or_else(|_| Vec::new(), |value| parse_list(&value))
}

fn wanted(list: &[String], path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        let name = name.to_string_lossy().to_lowercase();
        list.iter().any(|listed| *listed == name)
    })
}

fn is_alias_bytes(name: &[u8]) -> bool {
    let file = name.rsplit(|&c| c == b'\\' || c == b'/').next().unwrap_or_default();
    let stem = match file.len().checked_sub(4).map(|at| file.split_at(at)) {
        Some((stem, suffix)) if suffix.eq_ignore_ascii_case(b".dll") => stem,
        _ => file,
    };
    stem.split_at_checked(PREFIX.len())
        .is_some_and(|(prefix, hex)| prefix.eq_ignore_ascii_case(PREFIX) && hex.len() == 16 && hex.iter().all(u8::is_ascii_hexdigit))
}

#[cfg(test)]
fn is_image_alias(name: &str) -> bool {
    is_alias_bytes(name.as_bytes())
}

/// Reads units up to the terminator into a buffer on the stack. No terminator within [`LONGEST`] is no alias.
fn is_alias_units(mut unit: impl FnMut(usize) -> u16) -> bool {
    let mut name = [0; LONGEST];
    for i in 0..LONGEST {
        match unit(i) {
            0 => return is_alias_bytes(&name[..i]),
            // (What is not ASCII matches nothing of an alias, but may stand in a folder's name.)
            c => name[i] = if c < 0x80 { c as u8 } else { 0x80 },
        }
    }
    false
}

/// `ptr` is null or a terminated string, as `GetModuleHandleW` takes it.
fn is_image_alias_wide(ptr: *const u16) -> bool {
    // SAFETY: read one unit at a time, none past the terminator.
    !ptr.is_null() && is_alias_units(|i| unsafe { ptr.add(i).read_unaligned() })
}

/// `ptr` is null or a terminated string, as `GetModuleHandleA` takes it.
fn is_image_alias_ansi(ptr: *const u8) -> bool {
    // SAFETY: read one byte at a time, none past the terminator.
    !ptr.is_null() && is_alias_units(|i| u16::from(unsafe { ptr.add(i).read() }))
}

/// (Nothing between Windows' call and the return sets the thread's last error, so the caller sees Windows'.)
extern "system" fn get_module_handle_w(name: *const u16) -> *mut c_void {
    // SAFETY: the caller's argument, as it is.
    let found = unsafe { GetModuleHandleW(name) };
    if found.is_null() && is_image_alias_wide(name) {
        return TITLE_BASE.load(Ordering::Acquire) as *mut c_void;
    }
    found
}

extern "system" fn get_module_handle_a(name: *const u8) -> *mut c_void {
    // SAFETY: the caller's argument, as it is.
    let found = unsafe { GetModuleHandleA(name) };
    if found.is_null() && is_image_alias_ansi(name) {
        return TITLE_BASE.load(Ordering::Acquire) as *mut c_void;
    }
    found
}

fn system_module(name: &str) -> *mut c_void {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: a terminated name.
    unsafe { GetModuleHandleW(name.as_ptr()) }
}

/// What to answer instead of `found`, which Windows said for `name` in `module`.
///
/// # Safety
/// `name` is what `GetProcAddress` just took.
unsafe fn answer(module: *mut c_void, name: *const u8, found: usize) -> usize {
    // (Below this it is an ordinal, not a name.)
    if found == 0 || name as usize <= 0xFFFF {
        return found;
    }
    // SAFETY: a terminated name, which Windows just read.
    let ours = match unsafe { CStr::from_ptr(name.cast()) }.to_bytes() {
        b"GetModuleHandleW" => get_module_handle_w as *const () as usize,
        b"GetModuleHandleA" => get_module_handle_a as *const () as usize,
        _ => return found,
    };
    if module == system_module("kernel32.dll") || module == system_module("kernelbase.dll") { ours } else { found }
}

unsafe extern "system" fn get_proc_address(module: *mut c_void, name: *const u8) -> usize {
    // SAFETY: the caller's arguments, as they are.
    let found = unsafe { GetProcAddress(module, name) }.map_or(0, |f| f as usize);
    // SAFETY: as above.
    unsafe { answer(module, name, found) }
}

/// As [`get_proc_address`], through the hook that was in the import before ours.
unsafe extern "system" fn get_proc_address_chained(module: *mut c_void, name: *const u8) -> usize {
    // SAFETY: only put in an import once the earlier hook, of this signature, is known.
    let next: GetProc = unsafe { std::mem::transmute(CHAINED.load(Ordering::Acquire)) };
    // SAFETY: the caller's arguments, as they are.
    let found = unsafe { next(module, name) };
    // SAFETY: as above.
    unsafe { answer(module, name, found) }
}

/// Which of ours takes the place of an import of `GetProcAddress` that says `previous`.
fn proc_hook(previous: usize) -> Option<usize> {
    let windows = ["kernel32.dll", "kernelbase.dll"].into_iter().any(|module| {
        // SAFETY: terminated name; the module stays loaded.
        unsafe { GetProcAddress(system_module(module), c"GetProcAddress".as_ptr().cast()) }.is_some_and(|f| f as usize == previous)
    });
    if windows {
        return Some(get_proc_address as *const () as usize);
    }
    match CHAINED.compare_exchange(0, previous, Ordering::AcqRel, Ordering::Acquire) {
        Err(other) if other != previous => None,
        _ => Some(get_proc_address_chained as *const () as usize),
    }
}

/// An import slot and what goes into it.
#[derive(Debug, PartialEq)]
struct Patch {
    slot: usize,
    old: usize,
    new: usize,
}

/// The terminated text at `at`, no longer than a name.
fn text_at(image: &[u8], at: usize) -> Option<&[u8]> {
    let rest = image.get(at..)?;
    CStr::from_bytes_until_nul(&rest[..rest.len().min(LONGEST)]).ok().map(CStr::to_bytes)
}

/// The image's bound imports of the three from Windows' loader functions. None if one of them cannot be taken over.
///
/// # Safety
/// An image of `size` bytes is readable at `base`.
unsafe fn find_imports(base: usize, size: usize) -> Option<Vec<Patch>> {
    // SAFETY: as the caller says; the slice is gone before anything is written.
    let image = unsafe { std::slice::from_raw_parts(base as *const u8, size) };
    let word = |at: usize| image.get(at..at.checked_add(8)?).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes);
    let half = |at: usize| word(at).map(|value| value as u32 as usize);
    let directory = half(0x3C).and_then(|pe| half(pe + 0x90)).filter(|&rva| rva != 0)?;
    let mut patches = Vec::new();
    for descriptor in (directory..size).step_by(20) {
        let (Some(names), Some(library), Some(slots)) = (half(descriptor), half(descriptor + 12), half(descriptor + 16)) else { break };
        if slots == 0 {
            break;
        }
        let loader = text_at(image, library).is_some_and(|library| {
            let library = library.to_ascii_lowercase();
            library == b"kernel32.dll" || library == b"kernelbase.dll" || library.starts_with(b"api-ms-win-core-libloader-")
        });
        if names == 0 || !loader {
            continue;
        }
        for i in (0..size).step_by(8) {
            let Some(thunk) = word(names + i).filter(|&t| t != 0) else { break };
            // (By ordinal the top bit is set, and the place is outside the image.)
            let Some(symbol) = (thunk as usize).checked_add(2).and_then(|at| text_at(image, at)) else { continue };
            if !matches!(symbol, b"GetModuleHandleW" | b"GetModuleHandleA" | b"GetProcAddress") {
                continue;
            }
            // Unbound, the slot still says what the name's table says.
            let old = word(slots + i).filter(|&bound| bound != thunk)? as usize;
            let new = match symbol {
                b"GetModuleHandleW" => get_module_handle_w as *const () as usize,
                b"GetModuleHandleA" => get_module_handle_a as *const () as usize,
                _ => proc_hook(old)?,
            };
            patches.push(Patch { slot: base + slots + i, old, new });
        }
    }
    Some(patches)
}

/// Writes every patch, or puts back those already written and says false.
fn apply(patches: &[Patch], mut write: impl FnMut(usize, usize) -> bool) -> bool {
    for (done, patch) in patches.iter().enumerate() {
        if !write(patch.slot, patch.new) {
            for patch in &patches[..done] {
                if !write(patch.slot, patch.old) {
                    tracing::warn!(slot = format_args!("{:#x}", patch.slot), "mods: image alias cannot restore an import");
                }
            }
            return false;
        }
    }
    true
}

/// # Safety
/// `slot` is an aligned import slot of a mapped image, which nothing runs.
unsafe fn write_slot(slot: usize, value: usize) -> bool {
    let slot = slot as *mut usize;
    let mut old = 0;
    // SAFETY: as the caller says.
    unsafe {
        if VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old) == 0 {
            return false;
        }
        slot.write_volatile(value);
        VirtualProtect(slot.cast(), 8, old, &mut old);
    }
    true
}

/// What the notification is told to look for, and whether it was patched.
struct Target {
    name: String,
    patched: AtomicBool,
}

/// Windows has mapped a library and bound its imports, and has not run it yet. (Under the loader's lock.)
unsafe extern "system" fn mapped(reason: u32, data: *const LoadedData, context: *mut c_void) {
    // SAFETY: our own `Target`, alive until this is unregistered.
    let target = unsafe { &*context.cast::<Target>() };
    // SAFETY: Windows' data, for the length of this call.
    let Some(data) = (unsafe { data.as_ref() }) else { return };
    // SAFETY: as above.
    let Some(name) = (unsafe { data.base_name.as_ref() }) else { return };
    if reason != LOADED || name.text.is_null() {
        return;
    }
    // SAFETY: a counted string of so many bytes.
    let name = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(name.text, usize::from(name.length) / 2) });
    if name.to_lowercase() != target.name {
        return;
    }
    // SAFETY: a mapped image of so many bytes, none of which runs yet.
    let patched = unsafe { find_imports(data.base, data.size as usize) }
        // SAFETY: the slots just found in it.
        .is_some_and(|patches| !patches.is_empty() && apply(&patches, |slot, value| unsafe { write_slot(slot, value) }));
    target.patched.store(patched, Ordering::Release);
}

/// A function of `ntdll.dll`'s.
fn ntdll(name: &CStr) -> Option<unsafe extern "system" fn() -> isize> {
    // SAFETY: terminated names; ntdll stays loaded.
    unsafe { GetProcAddress(system_module("ntdll.dll"), name.as_ptr().cast()) }
}

/// Around the `LoadLibrary` of one listed mod.
pub(super) struct Alias {
    cookie: *mut c_void,
    unregister: Unregister,
    target: Box<Target>,
}

/// Watches for `path` to be mapped, if it is listed. `base` is the program's.
pub(super) fn before(list: &[String], path: &Path, base: usize) -> Option<Alias> {
    if list.is_empty() || base == 0 || !wanted(list, path) {
        return None;
    }
    // SAFETY: the documented signatures of these exports.
    let (register, unregister) = unsafe {
        (
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Register>(ntdll(c"LdrRegisterDllNotification")?),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Unregister>(ntdll(c"LdrUnregisterDllNotification")?),
        )
    };
    TITLE_BASE.store(base, Ordering::Release);
    let target = Box::new(Target { name: path.file_name()?.to_string_lossy().to_lowercase(), patched: AtomicBool::new(false) });
    let mut cookie = std::ptr::null_mut();
    let context = std::ptr::from_ref::<Target>(&target).cast_mut().cast();
    // SAFETY: our callback takes what Windows gives; `Alias` unregisters it before the target goes.
    if unsafe { register(0, Some(mapped), context, &mut cookie) } < 0 {
        tracing::warn!(path = %path.display(), "mods: image alias cannot watch for the mod to be mapped");
        return None;
    }
    Some(Alias { cookie, unregister, target })
}

impl Drop for Alias {
    /// The load is over.
    fn drop(&mut self) {
        // SAFETY: the cookie of our registration.
        unsafe { (self.unregister)(self.cookie) };
        if self.target.patched.load(Ordering::Acquire) {
            tracing::info!(name = %self.target.name, "mods: image alias in place");
        } else {
            tracing::warn!(name = %self.target.name, "mods: image alias not in place (not loaded now, no such import, or it cannot be patched)");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::{ERROR_MOD_NOT_FOUND, GetLastError};

    const ALIAS: &str = "larp-image-0123456789abcdef";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    #[test]
    fn the_list_is_empty_and_off_unless_it_names_mods() {
        for value in ["", " ", ",, ,"] {
            assert!(parse_list(value).is_empty(), "{value:?}");
        }
        assert_eq!(parse_list(" Foo.ASI, ,bar.dll,"), ["foo.asi", "bar.dll"]);
        assert!(before(&[], Path::new("foo.asi"), 1).is_none());
    }

    #[test]
    fn only_listed_file_names_are_wanted() {
        let list = parse_list("foo.asi,Bar.dll");
        assert!(wanted(&list, Path::new("mods\\FOO.asi")));
        assert!(wanted(&list, Path::new("mods/bar.DLL")));
        assert!(!wanted(&list, Path::new("mods\\other.asi")));
        assert!(!wanted(&list, Path::new("mods\\xfoo.asi")));
        assert!(!wanted(&list, Path::new("foo.asi\\other.dll")));
    }

    #[test]
    fn an_alias_is_the_prefix_and_sixteen_hex_digits() {
        for name in [
            ALIAS,
            "larp-image-0123456789abcdef.dll",
            "LARP-IMAGE-0123456789ABCDEF.DLL",
            "C:\\a\\larp-image-0123456789abcdef.dll",
            "a/larp-image-0123456789abcdef",
        ] {
            assert!(is_image_alias(name), "{name}");
        }
        for name in [
            "larp-image-0123456789abcde",
            "larp-image-0123456789abcdef0",
            "larp-image-0123456789abcdeg",
            "larp-imagf-0123456789abcdef",
            "xlarp-image-0123456789abcdef",
            "larp-image-0123456789abcdef.exe",
            "larp-image-0123456789abcdef.dll.bak",
            "larp-image-0123456789abcdef\\other.dll",
            "",
            ".dll",
        ] {
            assert!(!is_image_alias(name), "{name}");
        }
    }

    #[test]
    fn pointers_are_checked_as_strings_and_only_so_far() {
        assert!(!is_image_alias_ansi(std::ptr::null()));
        assert!(!is_image_alias_wide(std::ptr::null()));
        assert!(is_image_alias_ansi(c"larp-image-0123456789abcdef.dll".as_ptr().cast()));
        assert!(is_image_alias_wide(wide(ALIAS).as_ptr()));
        assert!(is_image_alias_wide(wide(&format!("é\\{ALIAS}")).as_ptr()));
        assert!(!is_image_alias_ansi(c"kernel32.dll".as_ptr().cast()));
        assert!(!is_image_alias_wide(wide("kernel32.dll").as_ptr()));
        // No terminator within the bound.
        assert!(!is_image_alias_ansi([b'a'; LONGEST].as_ptr()));
        assert!(!is_image_alias_wide([u16::from(b'a'); LONGEST].as_ptr()));
    }

    #[test]
    fn windows_answers_first_and_only_a_missing_alias_is_the_program() {
        TITLE_BASE.store(0x1234_0000, Ordering::Release);
        // SAFETY: null and terminated names.
        unsafe {
            assert_eq!(get_module_handle_w(std::ptr::null()), GetModuleHandleW(std::ptr::null()));
            assert_eq!(get_module_handle_a(std::ptr::null()), GetModuleHandleA(std::ptr::null()));
            assert_eq!(get_module_handle_w(wide("kernel32.dll").as_ptr()), system_module("kernel32.dll"));
        }
        assert!(get_module_handle_w(wide("no-such-module.dll").as_ptr()).is_null());
        // SAFETY: reads this thread's last error.
        assert_eq!(unsafe { GetLastError() }, ERROR_MOD_NOT_FOUND);
        assert!(get_module_handle_a(c"no-such-module.dll".as_ptr().cast()).is_null());
        // SAFETY: as above.
        assert_eq!(unsafe { GetLastError() }, ERROR_MOD_NOT_FOUND);
        assert_eq!(get_module_handle_w(wide(ALIAS).as_ptr()) as usize, 0x1234_0000);
        assert_eq!(get_module_handle_a(c"larp-image-0123456789abcdef".as_ptr().cast()) as usize, 0x1234_0000);
    }

    #[test]
    fn a_looked_up_module_handle_is_ours_only_from_windows_loader() {
        let kernel32 = system_module("kernel32.dll");
        let name = c"GetModuleHandleW".as_ptr().cast();
        // SAFETY: terminated names.
        unsafe {
            assert_eq!(get_proc_address(kernel32, name), get_module_handle_w as *const () as usize);
            assert_eq!(
                get_proc_address(system_module("kernelbase.dll"), c"GetModuleHandleA".as_ptr().cast()),
                get_module_handle_a as *const () as usize
            );
            assert_eq!(get_proc_address(system_module("ntdll.dll"), name), 0);
            let other = c"GetTickCount".as_ptr().cast();
            assert_eq!(get_proc_address(kernel32, other), GetProcAddress(kernel32, other).map_or(0, |f| f as usize));
        }
    }

    #[test]
    fn a_mapped_images_loader_imports_are_found() {
        let mut image = vec![0u8; 0x400];
        let mut put = |at: usize, value: &[u8]| image[at..at + value.len()].copy_from_slice(value);
        put(0x3C, &0x40u32.to_le_bytes());
        put(0x40 + 0x90, &0x100u32.to_le_bytes());
        put(0x100, &0x180u32.to_le_bytes());
        put(0x10C, &0x200u32.to_le_bytes());
        put(0x110, &0x1C0u32.to_le_bytes());
        put(0x180, &0x220u64.to_le_bytes());
        put(0x188, &0x240u64.to_le_bytes());
        put(0x1C0, &0x7000u64.to_le_bytes());
        put(0x1C8, &0x8000u64.to_le_bytes());
        put(0x200, b"KERNEL32.dll\0");
        put(0x222, b"GetModuleHandleW\0");
        put(0x242, b"GetTickCount\0");
        let base = image.as_ptr() as usize;
        // SAFETY: the buffer is the image.
        let found = unsafe { find_imports(base, image.len()) }.unwrap();
        assert_eq!(found, [Patch { slot: base + 0x1C0, old: 0x7000, new: get_module_handle_w as *const () as usize }]);
    }

    #[test]
    fn a_failed_write_puts_back_those_already_written() {
        let patches: Vec<Patch> = (0..3).map(|i| Patch { slot: i, old: 10 + i, new: 20 + i }).collect();
        let mut slots = [10, 11, 12];
        assert!(!apply(&patches, |slot, value| {
            if slot == 2 {
                return false;
            }
            slots[slot] = value;
            true
        }));
        assert_eq!(slots, [10, 11, 12]);
        assert!(apply(&patches, |slot, value| {
            slots[slot] = value;
            true
        }));
        assert_eq!(slots, [20, 21, 22]);
    }
}
