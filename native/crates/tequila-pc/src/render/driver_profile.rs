//! A setting of NVIDIA's driver for this program: more room for programs on the card.
//!
//! The driver keeps settings by program ("profiles", which its control panel shows too). One of them has no name in NVIDIA's own list, [`SETTING`]:
//! the bytes the driver keeps programs in, 512 MiB if nothing is set. It has been seen to crash with that when a program has as many of them as this
//! game. It is read here once at the start, and written if it is less than [`ENOUGH`]. The driver lets only an administrator write it, so the line in
//! the log says what to do if it is too little; it stays when this program is gone.
//!
//! The separate ReBAR profile request can take effect on a later launch. Its size setting is
//! a minimum we request, not a guarantee that a particular GPU_UPLOAD allocation will fit.
//!
//! The player is told where NVIDIA Smooth Motion is on; it is turned off, for this program alone, only if he asks ([`super::smooth_motion`]). The log
//! says whether its library is in the program.
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::w;

use super::smooth_motion::{self, Found, Step};

pub(super) const NVIDIA: u32 = 0x10de;

const SETTING: u32 = 0x001a_bc0f;
const ENOUGH: u32 = 1 << 30;
// NVIDIA DRS Resizable BAR settings from Nerr / beef-71 ed98906 (GPL-3.0-or-later).
const RBAR_FEATURE: u32 = 0x000f_00ba;
const RBAR_OPTIONS: u32 = 0x000f_00bb;
const RBAR_SIZE_LIMIT: u32 = 0x000f_00ff;
const RBAR_MIN_SIZE: u64 = 1 << 30;
const DWORD: u32 = 0;
const BINARY: u32 = 1;
/// The profile a program without one gets.
const PROFILE: &str = "Tequila";

/// Answers of the driver's that mean something here.
const NO_SUCH_SETTING: i32 = -160;
const NO_SUCH_PROFILE: i32 = -163;
const NO_SUCH_PROGRAM: i32 = -166;
const ADMINISTRATORS_ONLY: i32 = -137;

type Text = [u16; 2048];
type Handle = *mut c_void;

#[repr(C)]
struct Profile {
    version: u32,
    name: Text,
    cards: u32,
    predefined: u32,
    programs: u32,
    settings: u32,
}

#[repr(C)]
struct Program {
    version: u32,
    predefined: u32,
    name: Text,
    friendly: Text,
    launcher: Text,
}

/// (Its values are a number, a text or bytes, whichever is longest.)
#[repr(C)]
struct Setting {
    version: u32,
    name: Text,
    id: u32,
    kind: u32,
    place: u32,
    predefined_now: u32,
    predefined_valid: u32,
    predefined: [u32; 1025],
    value: [u32; 1025],
}

const _: () = assert!(size_of::<Profile>() == 4116 && size_of::<Program>() == 12296 && size_of::<Setting>() == 12320);

/// A structure of the driver's: numbers throughout, with its version (which has its size in it).
fn empty<T>() -> Box<T> {
    // SAFETY: only the three above are made, for which noughts are fine; each begins with its version.
    unsafe {
        let mut new: Box<T> = Box::new(std::mem::zeroed());
        (&raw mut *new).cast::<u32>().write(size_of::<T>() as u32 | 1 << 16);
        new
    }
}

fn text(from: &str) -> Option<Text> {
    let mut to = [0; 2048];
    let mut n = 0;
    for c in from.encode_utf16() {
        *to[..2047].get_mut(n)? = c;
        n += 1;
    }
    Some(to)
}

/// Why it did not work, with the driver's answer if it gave one.
pub(super) struct Refused(pub(super) String, i32);

impl<T: Into<String>> From<T> for Refused {
    fn from(why: T) -> Refused {
        Refused(why.into(), 0)
    }
}

/// The driver's functions, by their numbers.
#[derive(Clone, Copy)]
pub(super) struct Driver(unsafe extern "C" fn(u32) -> *const c_void);

impl Driver {
    pub(super) fn load() -> Result<Driver, Refused> {
        // SAFETY: the driver's library from Windows' folder, for good; its one export has this signature.
        unsafe {
            let library = LoadLibraryExW(w!("nvapi64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| format!("nvapi64.dll: {e}"))?;
            let query = super::streamline::lookup()(library.0, c"nvapi_QueryInterface".as_ptr().cast()).ok_or("nvapi64.dll has no nvapi_QueryInterface")?;
            let driver = Driver(std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn(u32) -> *const c_void>(query));
            let begin: unsafe extern "C" fn() -> i32 = driver.get(0x0150_e828)?;
            good(begin(), "NvAPI_Initialize")?;
            Ok(driver)
        }
    }

    /// Function `id`.
    ///
    /// # Safety
    /// `F` is the type of a pointer to it.
    pub(super) unsafe fn get<F: Copy>(&self, id: u32) -> Result<F, Refused> {
        const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
        // SAFETY: the driver's question for its own functions, and the caller's word for the type.
        unsafe {
            let at = (self.0)(id);
            if at.is_null() { Err(format!("the driver has no function {id:#010x}").into()) } else { Ok(std::mem::transmute_copy(&at)) }
        }
    }
}

fn good(answer: i32, what: &str) -> Result<(), Refused> {
    if answer == 0 { Ok(()) } else { Err(Refused(format!("{what}: {answer}"), answer)) }
}

/// How busy the card was in the last moments, in percent: with everything that draws, not only the game.
pub(super) fn busy() -> Option<f32> {
    #[repr(C)]
    struct States {
        version: u32,
        flags: u32,
        /// For the card's parts, the one that draws first: whether there is a number, and the number.
        parts: [[u32; 2]; 8],
    }
    type Ask = unsafe extern "C" fn(Handle, *mut States) -> i32;
    /// (A card of the driver's is a place in memory.)
    static CARD: OnceLock<Option<(Ask, usize)>> = OnceLock::new();
    let card = || -> Result<(Ask, usize), Refused> {
        let driver = Driver::load()?;
        // SAFETY: the driver's functions as its header has them, with room for as many cards as there can be.
        unsafe {
            let cards: unsafe extern "C" fn(*mut [Handle; 64], *mut u32) -> i32 = driver.get(0xe5ac_921f)?;
            let (mut all, mut n) = ([std::ptr::null_mut(); 64], 0);
            good(cards(&mut all, &mut n), "NvAPI_EnumPhysicalGPUs")?;
            if n == 0 { Err("no card of NVIDIA's".into()) } else { Ok((driver.get::<Ask>(0x60de_d2ed)?, all[0] as usize)) }
        }
    };
    let &(ask, of) = CARD.get_or_init(|| card().ok()).as_ref()?;
    let mut states = States { version: size_of::<States>() as u32 | 1 << 16, flags: 0, parts: [[0; 2]; 8] };
    // SAFETY: as above; the structure says its size.
    let answer = unsafe { ask(of as Handle, &mut states) };
    (answer == 0 && states.parts[0][0] & 1 != 0).then_some(states.parts[0][1] as f32)
}

/// A binary DRS value starts with its byte count. Leave larger limits and unknown types intact.
fn rebar_update(id: u32, current: Option<&Setting>) -> Result<Option<Box<Setting>>, Refused> {
    let mut setting = empty::<Setting>();
    setting.id = id;
    match id {
        RBAR_FEATURE | RBAR_OPTIONS => {
            if let Some(old) = current {
                if old.kind != DWORD {
                    return Err("expected a DWORD".into());
                }
                if old.value[0] == 1 {
                    return Ok(None);
                }
            }
            setting.kind = DWORD;
            setting.value[0] = 1;
        }
        RBAR_SIZE_LIMIT => {
            if let Some(old) = current {
                if old.kind != BINARY || old.value[0] != 8 {
                    return Err("expected an eight-byte ReBAR limit".into());
                }
                let bytes = u64::from(old.value[1]) | (u64::from(old.value[2]) << 32);
                if bytes >= RBAR_MIN_SIZE {
                    return Ok(None);
                }
            }
            setting.kind = BINARY;
            setting.value[..3].copy_from_slice(&[8, RBAR_MIN_SIZE as u32, (RBAR_MIN_SIZE >> 32) as u32]);
        }
        _ => return Err("unknown ReBAR setting".into()),
    }
    Ok(Some(setting))
}

/// Only save changes accepted by the driver. A later launch reads the persisted
/// values again, including any larger limit supplied by the user or the driver.
fn apply_rebar(mut read: impl FnMut(u32, &mut Setting) -> i32, mut write: impl FnMut(&mut Setting) -> i32, save: impl FnOnce() -> i32) {
    let mut changed = 0;
    for id in [RBAR_FEATURE, RBAR_OPTIONS, RBAR_SIZE_LIMIT] {
        let mut update = || -> Result<bool, Refused> {
            let mut cur = empty::<Setting>();
            let current = match read(id, &mut cur) {
                NO_SUCH_SETTING => None,
                answer => {
                    good(answer, "NvAPI_DRS_GetSetting")?;
                    Some(&*cur)
                }
            };
            let Some(mut value) = rebar_update(id, current)? else { return Ok(false) };
            good(write(&mut value), "NvAPI_DRS_SetSetting")?;
            Ok(true)
        };
        match update() {
            Ok(true) => changed += 1,
            Ok(false) => {}
            Err(Refused(why, code)) => {
                let need = if code == ADMINISTRATORS_ONLY { " (administrator required)" } else { "" };
                tracing::warn!("PC renderer: could not update NVIDIA ReBAR setting {id:#010x}{need}: {why}");
            }
        }
    }
    if changed != 0 {
        match good(save(), "NvAPI_DRS_SaveSettings") {
            Ok(()) => tracing::info!("PC renderer: saved {changed} NVIDIA ReBAR profile changes for the next launch"),
            Err(Refused(why, code)) => {
                let need = if code == ADMINISTRATORS_ONLY { " (administrator required)" } else { "" };
                tracing::warn!("PC renderer: could not save NVIDIA ReBAR profile changes{need}: {why}");
            }
        }
    }
}

/// Sees to it that this program's profile has [`ENOUGH`], or `exactly` that. The value there was, and the one there is now.
fn set(driver: Driver, exactly: Option<u32>) -> Result<(u32, u32), Refused> {
    let path = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut whole = path.to_str().and_then(text).ok_or("the program's path is too long for the driver")?;
    let name = path.file_name().and_then(|n| n.to_str()).and_then(text).ok_or("the program's name is too long for the driver")?;
    // SAFETY: the driver's functions as its header has them; every pointer is to a value of ours that lives through the call.
    unsafe {
        let open: unsafe extern "C" fn(*mut Handle) -> i32 = driver.get(0x0694_d52e)?;
        let close: unsafe extern "C" fn(Handle) -> i32 = driver.get(0xdad9_cff8)?;
        let mut all: Handle = std::ptr::null_mut();
        good(open(&mut all), "NvAPI_DRS_CreateSession")?;
        let this = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let done = in_session(&driver, all, &mut whole, name, exactly, |profile| {
            let leave = smooth_motion::left_alone(std::env::var("LARP_PC_SMOOTH_MOTION").ok().as_deref());
            found_smooth_motion(smooth_motion::settle(|id| (driver.0)(id), all, profile, this, leave));
        });
        if let Err(Refused(why, _)) = good(close(all), "NvAPI_DRS_DestroySession") {
            tracing::warn!("PC renderer: could not close NVIDIA profile session: {why}");
        }
        if exactly.is_none() {
            super::startup_profiles::begin(driver.0);
        }
        done
    }
}

/// # Safety
/// `all` is an open session.
unsafe fn in_session(driver: &Driver, all: Handle, whole: &mut Text, name: Text, exactly: Option<u32>, smooth: impl FnOnce(Handle)) -> Result<(u32, u32), Refused> {
    // SAFETY: as in `set`.
    unsafe {
        let load: unsafe extern "C" fn(Handle) -> i32 = driver.get(0x375d_bd6b)?;
        let save: unsafe extern "C" fn(Handle) -> i32 = driver.get(0xfcbc_7e14)?;
        let find: unsafe extern "C" fn(Handle, *mut u16, *mut Handle, *mut Program) -> i32 = driver.get(0xeee5_66b2)?;
        let by_name: unsafe extern "C" fn(Handle, *mut u16, *mut Handle) -> i32 = driver.get(0x7e4a_9a0b)?;
        let new_profile: unsafe extern "C" fn(Handle, *mut Profile, *mut Handle) -> i32 = driver.get(0xcc17_6068)?;
        let new_program: unsafe extern "C" fn(Handle, Handle, *mut Program) -> i32 = driver.get(0x4347_a9de)?;
        let read: unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32 = driver.get(0x73bf_8338)?;
        let write: unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32 = driver.get(0x577d_d202)?;
        good(load(all), "NvAPI_DRS_LoadSettings")?;
        let mut profile: Handle = std::ptr::null_mut();
        let found = find(all, whole.as_mut_ptr(), &mut profile, &mut *empty::<Program>());
        let new = found == NO_SUCH_PROGRAM;
        if new {
            let mut ours = text(PROFILE).ok_or("a name")?;
            let there = by_name(all, ours.as_mut_ptr(), &mut profile);
            if there == NO_SUCH_PROFILE {
                let mut made = empty::<Profile>();
                made.name = ours;
                good(new_profile(all, &mut *made, &mut profile), "NvAPI_DRS_CreateProfile")?;
            } else {
                good(there, "NvAPI_DRS_FindProfileByName")?;
            }
            let mut program = empty::<Program>();
            program.name = name;
            good(new_program(all, profile, &mut *program), "NvAPI_DRS_CreateApplication")?;
        } else {
            good(found, "NvAPI_DRS_FindApplicationByName")?;
        }
        let heap = || -> Result<(u32, u32), Refused> {
            let mut setting = empty::<Setting>();
            let before = match read(all, profile, SETTING, &mut *setting) {
                NO_SUCH_SETTING => 0,
                answer => {
                    good(answer, "NvAPI_DRS_GetSetting")?;
                    if setting.kind != DWORD {
                        return Err("expected a DWORD for the NVIDIA shader heap size".into());
                    }
                    setting.value[0]
                }
            };
            let now = exactly.unwrap_or_else(|| before.max(ENOUGH));
            if now != before {
                let mut setting = empty::<Setting>();
                (setting.id, setting.value[0]) = (SETTING, now);
                good(write(all, profile, &mut *setting), "NvAPI_DRS_SetSetting")?;
            }
            // Save the original shader-heap request independently. DRS can refuse a protected ReBAR
            // setting at save time, even when SetSetting succeeded.
            if new || now != before {
                good(save(all), "NvAPI_DRS_SaveSettings")?;
            }
            Ok((before, now))
        };
        let done = heap();
        // Explicit shader-heap edits must not also change Smooth Motion or ReBAR.
        if exactly.is_none() {
            // (Whatever became of the heap: whether it is on is worth knowing all the same. And in front of ReBAR's settings: with one of them refused at
            // the save, nothing after it can be saved in this session.)
            smooth(profile);
            if done.is_ok() && super::dlss_inputs::says("LARP_PC_REBAR_PROFILE") {
                apply_rebar(|id, cur| read(all, profile, id, cur), |value| write(all, profile, value), || save(all));
            }
        }
        done
    }
}

/// What the start found out about Smooth Motion. (Nothing: the card is not NVIDIA's.)
static SMOOTH: OnceLock<Found> = OnceLock::new();

const IN_THE_APP: &str = "Turn it off for Tequila in the NVIDIA App.";

/// What the player can do where it stays on or runs in this start.
fn what_to_do(step: &Step) -> &'static str {
    match step {
        Step::Written => "Start the game again to be rid of it.",
        Step::Refused { administrator: true, .. } => "Start the game as administrator once.",
        _ => IN_THE_APP,
    }
}

fn found_smooth_motion(found: Found) {
    if found.stays_on() {
        tracing::warn!("NVIDIA Smooth Motion: {found}");
        // (Who said that it is to stay need not be told at every start.)
        if !std::env::var("LARP_PC_SMOOTH_MOTION").is_ok_and(|v| v.trim().eq_ignore_ascii_case("leave")) {
            crate::advice::smooth_motion_stays_on(what_to_do(&found.step));
        }
    } else {
        tracing::info!("NVIDIA Smooth Motion: {found}");
    }
    let _ = SMOOTH.set(found);
}

/// Whether its library is in the program: the driver loads it only where the setting is on, at some time while the window's buffers are made.
#[derive(Default)]
struct Watch {
    frames: u32,
    generates: bool,
    loaded: bool,
    noticed: bool,
}

/// Something to say about it.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Loaded,
    /// (Said once, when it has had time enough to come.)
    Absent,
    /// It and the game both generate pictures.
    Twice,
}

impl Watch {
    /// Frames between two looks. When pictures begin to be generated it is looked for at once.
    const PAUSE: u32 = 600;

    fn frame(&mut self, generates: bool, there: impl FnOnce() -> bool) -> [Option<Seen>; 2] {
        let begins = generates && !self.generates;
        self.generates = generates;
        let due = self.frames.is_multiple_of(Self::PAUSE);
        let first = self.frames == Self::PAUSE;
        self.frames = self.frames.wrapping_add(1);
        let mut seen = [None, None];
        if !self.loaded && (due || begins) {
            self.loaded = there();
            seen[0] = if self.loaded { Some(Seen::Loaded) } else { first.then_some(Seen::Absent) };
        }
        if self.loaded && generates && !self.noticed {
            self.noticed = true;
            seen[1] = Some(Seen::Twice);
        }
        seen
    }
}

/// With each frame the window shows. `generates`: the game makes pictures between its own.
pub(super) fn watch_smooth_motion(generates: bool) {
    static WATCH: Mutex<Watch> = Mutex::new(Watch { frames: 0, generates: false, loaded: false, noticed: false });
    let Some(found) = SMOOTH.get() else { return };
    // (Only asked for: it is the driver's to load.)
    // SAFETY: a question for a library that is there or not.
    let there = || unsafe { GetModuleHandleW(w!("NvPresent64.dll")) }.is_ok();
    let seen = WATCH.lock().unwrap_or_else(PoisonError::into_inner).frame(generates, there);
    for seen in seen.into_iter().flatten() {
        match seen {
            Seen::Loaded => tracing::warn!("NVIDIA Smooth Motion: NvPresent64.dll is in the program, so it works in this start; at the start: {found}"),
            Seen::Absent => tracing::info!("NVIDIA Smooth Motion: NvPresent64.dll is not in the program, so it does not work in this start"),
            Seen::Twice => {
                tracing::warn!("NVIDIA Smooth Motion: the driver makes pictures between those that frame generation made");
                crate::advice::smooth_motion_over_frame_generation(what_to_do(&found.step));
            }
        }
    }
}

/// So much from the next start on, as the player asks.
pub(super) fn keep_room(mib: u32) -> Result<(), String> {
    Driver::load().and_then(|driver| set(driver, Some(mib << 20))).map(|_| ()).map_err(|Refused(why, _)| why)
}

/// Before the device is made: the setting is there from here on. If it cannot be, the game runs all the same, and the log says what to do. (Test
/// programs leave the driver's settings alone.) The answer may come beside the device ([`super::driver_cache_eh`]). The driver's library is loaded here
/// all the same, where other programs' changes to it expect that.
pub(super) fn ask_for_room() {
    if cfg!(test) {
        return;
    }
    match Driver::load() {
        Ok(driver) => super::driver_cache_eh::begin(move || told(set(driver, None))),
        Err(why) => told(Err(why)),
    }
}

/// What came of it, for the log and the menu.
fn told(there: Result<(u32, u32), Refused>) {
    if let Err(Refused(why, _)) = &there
        && SMOOTH.get().is_none()
    {
        // (The program's profile was not found at all.)
        found_smooth_motion(Found::nothing(why));
    }
    if let Ok((before, _)) = &there {
        crate::session::room_for_programs(*before);
    }
    match there {
        Ok((before, now)) if before == now => tracing::info!("PC renderer: the driver keeps {} MiB for this program's programs", now >> 20),
        Ok((before, now)) => {
            tracing::info!("PC renderer: the driver is to keep {} MiB for this program's programs ({} MiB before); from the next start on for certain", now >> 20, before >> 20);
        }
        Err(Refused(why, ADMINISTRATORS_ONLY)) => {
            crate::advice::driver_keeps_little_room();
            tracing::warn!(
            "PC renderer: the driver should keep more room for this program's programs, and only an administrator may say so ({why}): start it as administrator once, or put \
             {ENOUGH:#010x} into setting {SETTING:#010x} of its profile"
            );
        }
        Err(Refused(why, _)) => tracing::warn!("PC renderer: the driver could not be asked to keep more room for this program's programs: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebar_is_saved_once_and_subsequent_launches_are_read_only() {
        let mut saved = std::collections::BTreeMap::new();
        let mut saves = 0;
        apply_rebar(
            |_, _| NO_SUCH_SETTING,
            |setting| {
                saved.insert(setting.id, (setting.kind, setting.value));
                0
            },
            || {
                saves += 1;
                0
            },
        );
        assert_eq!((saved.len(), saves), (3, 1));
        assert_eq!(saved[&RBAR_SIZE_LIMIT].1[..3], [8, 1 << 30, 0]);
        for high in [0, 1] {
            saved.get_mut(&RBAR_SIZE_LIMIT).unwrap().1[2] = high;
            apply_rebar(
                |id, setting| {
                    (setting.kind, setting.value) = saved[&id];
                    0
                },
                |_| panic!("rewrote a sufficient profile"),
                || panic!("saved an unchanged profile"),
            );
        }
    }

    #[test]
    fn refused_or_malformed_rebar_settings_cannot_trigger_an_empty_save() {
        apply_rebar(
            |id, setting| match id {
                RBAR_FEATURE => NO_SUCH_SETTING,
                RBAR_OPTIONS => ADMINISTRATORS_ONLY,
                _ => {
                    setting.kind = BINARY;
                    setting.value[0] = u32::MAX;
                    0
                }
            },
            |setting| {
                assert_eq!(setting.id, RBAR_FEATURE);
                ADMINISTRATORS_ONLY
            },
            || panic!("no setting was accepted"),
        );
    }

    #[test]
    fn rebar_settings_are_typed_idempotent_and_never_lower_a_larger_limit() {
        for id in [RBAR_FEATURE, RBAR_OPTIONS, RBAR_SIZE_LIMIT] {
            let mut value = rebar_update(id, None).ok().flatten().unwrap();
            assert_eq!(value.id, id);
            assert!(matches!(rebar_update(id, Some(&value)), Ok(None)));
            if id == RBAR_SIZE_LIMIT {
                assert_eq!(value.kind, BINARY);
                assert_eq!(value.value[..3], [8, 0x4000_0000, 0]);
                value.value[1] = 0;
                assert!(matches!(rebar_update(id, Some(&value)), Ok(Some(_))));
                value.value[2] = 1;
                assert!(matches!(rebar_update(id, Some(&value)), Ok(None)));
                value.value[0] = 4;
                assert!(rebar_update(id, Some(&value)).is_err());
            } else {
                assert_eq!((value.kind, value.value[0]), (DWORD, 1));
                value.kind = BINARY;
                assert!(rebar_update(id, Some(&value)).is_err());
            }
        }
    }

    #[test]
    fn the_drivers_structures_say_their_size_and_names_end() {
        assert_eq!((empty::<Profile>().version, empty::<Program>().version, empty::<Setting>().version), (0x1_1014, 0x1_3008, 0x1_3020));
        assert_eq!(text("ab").unwrap()[..3], [97, 98, 0]);
        assert_eq!(text(&"x".repeat(2047)).unwrap()[2045..], [120, 120, 0]);
        assert!(text(&"x".repeat(2048)).is_none());
    }

    /// The driver of the tests ([`smooth_motion::fake`]) with what the heap and ReBAR need besides: its own calls for settings do not hide anything here.
    mod drs {
        use super::super::smooth_motion::fake;
        use super::*;

        unsafe extern "C" fn load(_: Handle) -> i32 {
            0
        }
        unsafe extern "C" fn find(_: Handle, _: *mut u16, to: *mut Handle, _: *mut Program) -> i32 {
            // SAFETY: the caller's place.
            unsafe { *to = fake::OWN as Handle };
            0
        }
        unsafe extern "C" fn never() -> i32 {
            panic!("the program has a profile already")
        }
        unsafe extern "C" fn read(_: Handle, profile: Handle, id: u32, to: *mut Setting) -> i32 {
            fake::with(|d| match d.values.get(&(profile as usize, id)) {
                Some(&value) => {
                    // SAFETY: the caller's structure.
                    unsafe { ((*to).value[0], (*to).kind) = (value, DWORD) };
                    0
                }
                None => NO_SUCH_SETTING,
            })
        }
        unsafe extern "C" fn write(_: Handle, profile: Handle, from: *mut Setting) -> i32 {
            // SAFETY: the caller's structure.
            let (id, value) = unsafe { ((*from).id, (*from).value[0]) };
            fake::put(profile, id, value, |_| None)
        }

        unsafe extern "C" fn query(id: u32) -> *const c_void {
            match id {
                0x375d_bd6b => load as unsafe extern "C" fn(Handle) -> i32 as *const c_void,
                0xeee5_66b2 => find as unsafe extern "C" fn(Handle, *mut u16, *mut Handle, *mut Program) -> i32 as *const c_void,
                0x7e4a_9a0b | 0xcc17_6068 | 0x4347_a9de => never as unsafe extern "C" fn() -> i32 as *const c_void,
                0x73bf_8338 => read as unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32 as *const c_void,
                0x577d_d202 => write as unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32 as *const c_void,
                _ => fake::query(id),
            }
        }

        /// The heap's answer, and what became of Smooth Motion where it was asked about.
        pub(super) fn run(exactly: Option<u32>) -> (Result<(u32, u32), i32>, Option<Found>) {
            let mut found = None;
            let name = text("tequila.exe").unwrap();
            // SAFETY: every function is one of the tests' own.
            let heap = unsafe {
                in_session(&Driver(query), std::ptr::null_mut(), &mut text("tequila.exe").unwrap(), name, exactly, |_| found = Some(fake::settled(false)))
            };
            (heap.map_err(|Refused(_, code)| code), found)
        }
    }

    #[test]
    fn a_refused_smooth_motion_keeps_the_heap_and_leaves_rebar_its_turn() {
        use smooth_motion::fake::{OWN, begin, with};
        begin(Some(1), |d| d.set_says = Some(ADMINISTRATORS_ONLY));
        let (heap, found) = drs::run(None);
        assert_eq!(heap, Ok((0, ENOUGH)));
        assert!(found.unwrap().needs_administrator());
        let kept = |id| with(|d| d.values.get(&(OWN, id)).copied());
        assert_eq!(kept(SETTING), Some(ENOUGH));
        assert_eq!(kept(RBAR_FEATURE), Some(1));
        // The heap was saved in front of it, and ReBAR behind it.
        assert_eq!(with(|d| d.saves), 2);

        // A heap that cannot be read does not hide what Smooth Motion does.
        begin(Some(1), |d| d.save_says = ADMINISTRATORS_ONLY);
        let (heap, found) = drs::run(None);
        assert_eq!(heap, Err(ADMINISTRATORS_ONLY));
        assert!(found.unwrap().stays_on());
        assert_eq!(kept(RBAR_FEATURE), None);
    }

    #[test]
    fn a_start_writes_into_the_programs_profile_alone_and_the_menu_only_the_heap() {
        use smooth_motion::fake::{OWN, begin, with};
        begin(Some(1), |_| {});
        let (heap, found) = drs::run(None);
        assert_eq!((heap, found.unwrap().step), (Ok((0, ENOUGH)), Step::Written));
        assert!(with(|d| d.writes.iter().all(|w| w.0 == OWN)));
        begin(Some(1), |_| {});
        let (heap, found) = drs::run(Some(ENOUGH));
        assert_eq!((heap, found), (Ok((0, ENOUGH)), None));
        assert_eq!(with(|d| d.writes.clone()), [(OWN, SETTING, ENOUGH, true)]);
    }

    #[test]
    fn its_library_is_looked_for_now_and_then_and_told_of_once() {
        // It comes a while after the first frame, and pictures are generated later still.
        let mut watch = Watch::default();
        let mut said = Vec::new();
        let mut looks = 0;
        for frame in 0..5 * Watch::PAUSE {
            let there = || {
                looks += 1;
                frame > 1000
            };
            let seen = watch.frame(frame >= 2000, there);
            said.extend(seen.into_iter().flatten().map(|seen| (frame, seen)));
        }
        assert_eq!(said, [(600, Seen::Absent), (1200, Seen::Loaded), (2000, Seen::Twice)]);
        assert_eq!(looks, 3);
        // There from the start on, together with generated pictures.
        assert_eq!(Watch::default().frame(true, || true), [Some(Seen::Loaded), Some(Seen::Twice)]);
        // Never there: a look at once when pictures begin to be generated, and nothing for the player.
        let mut watch = Watch::default();
        assert_eq!(watch.frame(false, || false), [None, None]);
        let mut asked = false;
        assert_eq!(watch.frame(true, || { asked = true; false }), [None, None]);
        assert!(asked);
    }

    #[test]
    fn the_player_is_told_what_helps() {
        let refused = |administrator| Step::Refused { why: String::new(), administrator };
        assert!(what_to_do(&refused(true)).contains("administrator"));
        for step in [refused(false), Step::Left, Step::Chosen, Step::NotKnown, Step::NotOurs(String::new())] {
            assert_eq!(what_to_do(&step), IN_THE_APP);
        }
        assert!(what_to_do(&Step::Written).contains("again"));
    }

    /// Only reads, and only where it is asked for by name: what the PC's driver says of Smooth Motion through the calls that do not hide it.
    #[test]
    #[ignore = "asks the PC's NVIDIA driver, and writes nothing"]
    fn this_pcs_driver_can_be_asked_about_smooth_motion() {
        let driver = Driver::load().unwrap_or_else(|Refused(why, _)| panic!("{why}"));
        // SAFETY: the driver's functions as its header has them. None that sets or saves anything is even asked for.
        unsafe {
            let open: unsafe extern "C" fn(*mut Handle) -> i32 = driver.get(0x0694_d52e).ok().unwrap();
            let close: unsafe extern "C" fn(Handle) -> i32 = driver.get(0xdad9_cff8).ok().unwrap();
            let load: unsafe extern "C" fn(Handle) -> i32 = driver.get(0x375d_bd6b).ok().unwrap();
            let by_name: unsafe extern "C" fn(Handle, *mut u16, *mut Handle) -> i32 = driver.get(0x7e4a_9a0b).ok().unwrap();
            let read: unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32 = driver.get(0x73bf_8338).ok().unwrap();
            let mut all: Handle = std::ptr::null_mut();
            assert_eq!((open(&mut all), load(all)), (0, 0));
            let mut profile: Handle = std::ptr::null_mut();
            let found = by_name(all, text(PROFILE).unwrap().as_mut_ptr(), &mut profile);
            if found == 0 {
                let public = read(all, profile, 0xb0d3_84c0, &mut *empty::<Setting>());
                println!("the public call answers {public}");
                println!("{}", smooth_motion::looked(|id| (driver.0)(id), all, profile, "tequila.exe"));
            } else {
                println!("no profile {PROFILE}: {found}");
            }
            close(all);
        }
    }
}
