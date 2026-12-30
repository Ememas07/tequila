//! NVIDIA Smooth Motion, which the driver can lay over every program: it makes pictures between the program's own, on top of any the program
//! generates itself, and has cost this game about a third of its frames. Here the driver is asked whether it is on, so that the player can be told;
//! nothing is written unless he asks for it. With `LARP_PC_SMOOTH_MOTION=off` it is turned off **for this program alone**: nothing but the
//! setting [`SMOOTH`] of the program's own profile is ever written, never the global or the base profile, and never the setting that says for
//! which graphics interfaces it counts.
//!
//! NVAPI's calls for settings hide this one: both answer -160 ("no such setting") for it without looking at any profile. The two that they
//! hand all others on to do not ([`GET`], [`SET`]; read in the driver's nvapi64_impl.dll, and in no header). A driver without them gives
//! [`Smooth::Unknown`], as does any answer that is not a plain number: that is never taken for "off", and nothing is written then.
//!
//! One file for both programs: `nvprofile.rs` here, and `render/driver_profile.rs` of the native one (which names this file by its path).
use std::ffi::c_void;

/// The driver setting: 1 is on, 0 is off (a DWORD).
const SMOOTH: u32 = 0xb0d3_84c0;

const GET: u32 = 0xea99_498d;
const SET: u32 = 0x8a2c_f5f5;
const SAVE: u32 = 0xfcbc_7e14;
const CURRENT_GLOBAL: u32 = 0x617b_ff9f;
const BASE: u32 = 0xda84_66a0;
const PROFILE_INFO: u32 = 0x61cd_6fd6;
const PROGRAMS: u32 = 0x7fa2_173a;

const NO_SUCH_SETTING: i32 = -160;
const ADMINISTRATORS_ONLY: i32 = -137;
const DWORD: u32 = 0;
/// `NVDRS_SETTING_LOCATION`: the value lies in the profile that was asked, and is not one that it inherits.
const IN_THIS_PROFILE: u32 = 0;
/// Names our programs go by. Any other in the profile is somebody else's.
const OURS: [&str; 3] = ["tequila.exe", "larp.exe", "vodka.exe"];
/// A profile with more programs than this is not ours, whatever they are.
const MOST_PROGRAMS: usize = 16;

pub type Handle = *mut c_void;
type Text = [u16; 2048];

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

const _: () = assert!(size_of::<Profile>() == 4116 && size_of::<Program>() == 12296 && size_of::<Setting>() == 12320);

type Get = unsafe extern "C" fn(Handle, Handle, u32, *mut Setting, *mut u32) -> i32;
type Set = unsafe extern "C" fn(Handle, Handle, *const Setting, u32, u32) -> i32;
type Save = unsafe extern "C" fn(Handle) -> i32;
type Find = unsafe extern "C" fn(Handle, *mut Handle) -> i32;
type Info = unsafe extern "C" fn(Handle, Handle, *mut Profile) -> i32;
type Programs = unsafe extern "C" fn(Handle, Handle, u32, *mut u32, *mut Program) -> i32;

/// `n` structures of the driver's: numbers throughout, each with its version (which has its size in it).
fn empty<T>(n: usize) -> Vec<T> {
    let one = || {
        // SAFETY: only the three above are made, for which noughts are fine; each begins with its version.
        unsafe {
            let mut new: T = std::mem::zeroed();
            (&raw mut new).cast::<u32>().write(size_of::<T>() as u32 | 1 << 16);
            new
        }
    };
    (0..n).map(|_| one()).collect()
}

/// What a profile says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    /// The number, and whether the profile has it itself (or else inherits it).
    Is(u32, bool),
    /// The driver knows of none.
    NotThere,
    /// It gave no answer that can be used: why.
    Unreadable(String),
}

impl std::fmt::Display for Reading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Is(value, true) => write!(f, "{value}"),
            Self::Is(value, false) => write!(f, "{value} (inherited)"),
            Self::NotThere => f.write_str("not set"),
            Self::Unreadable(why) => write!(f, "not known ({why})"),
        }
    }
}

/// Whether it is on for this program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Smooth {
    Off,
    On,
    Unknown,
}

/// By what the program's own profile says, then the global one that is chosen, then the base profile. An answer that cannot be used ends it:
/// what comes behind that one may not count.
fn decide(readings: [&Reading; 3]) -> Smooth {
    for reading in readings {
        match reading {
            Reading::Is(0, _) => return Smooth::Off,
            Reading::Is(..) => return Smooth::On,
            Reading::NotThere => {}
            Reading::Unreadable(_) => return Smooth::Unknown,
        }
    }
    Smooth::Unknown
}

/// What was done about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// This program's profile has it off already.
    Off,
    /// This program's profile has it on: the player's own choice, which stays.
    Chosen,
    /// Nobody asked for it to be turned off.
    Left,
    /// Nobody knows whether it is on, so nothing was written.
    NotKnown,
    /// The profile is not this program's alone: why.
    NotOurs(String),
    /// Off from the next start on.
    Written,
    /// The driver took it, and does not say so when it is asked again.
    NotConfirmed(Reading),
    /// The driver did not take it.
    Refused { why: String, administrator: bool },
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Off => f.write_str("it is off in this program's own profile"),
            Self::Chosen => f.write_str("it was turned on for this program itself, and stays on"),
            Self::Left => f.write_str("left as it is (LARP_PC_SMOOTH_MOTION=off turns it off for this program alone)"),
            Self::NotKnown => f.write_str("the driver does not say whether it is on, nothing was written"),
            Self::NotOurs(why) => write!(f, "nothing was written, for {why}"),
            Self::Written => f.write_str("turned off for this program alone, from the next start on for certain"),
            Self::NotConfirmed(now) => write!(f, "it was to be turned off for this program, and the driver does not confirm that: {now}"),
            Self::Refused { why, administrator } => {
                let need = if *administrator { "; start it as administrator once" } else { "" };
                write!(f, "it could not be turned off for this program ({why}){need}")
            }
        }
    }
}

/// What was found and done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// As it was before anything was written.
    pub smooth: Smooth,
    /// Of the program's own profile, the global one that is chosen, and the base profile.
    pub readings: [Reading; 3],
    pub step: Step,
}

impl Found {
    /// Nothing could be asked at all.
    pub fn nothing(why: &str) -> Self {
        let readings = std::array::from_fn(|_| Reading::Unreadable(why.to_owned()));
        Self { smooth: Smooth::Unknown, readings, step: Step::NotKnown }
    }

    /// It is known to be on, and an administrator could turn it off: only then is it worth to ask the player for the rights.
    #[allow(dead_code)] // (Only `nvprofile.rs` asks: the game itself never starts anything as administrator.)
    pub fn needs_administrator(&self) -> bool {
        self.smooth == Smooth::On && matches!(self.step, Step::Refused { administrator: true, .. })
    }

    /// It is known to be on and stays on.
    pub fn stays_on(&self) -> bool {
        self.smooth == Smooth::On && self.step != Step::Written
    }
}

impl std::fmt::Display for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [own, global, base] = &self.readings;
        write!(f, "{:?} (this program {own}, global {global}, base {base}): {}", self.smooth, self.step)
    }
}

/// Whether the setting is left alone, by `LARP_PC_SMOOTH_MOTION`: always, but where the player asks for it to be off.
pub fn left_alone(value: Option<&str>) -> bool {
    !value.is_some_and(|v| ["off", "0", "false", "no"].iter().any(|off| v.trim().eq_ignore_ascii_case(off)))
}

/// The decision, with the driver behind `write` (0 into the program's own profile), `save` and `again` (its own reading once more).
fn apply(
    readings: [Reading; 3],
    leave: bool,
    ours: impl FnOnce() -> Result<(), String>,
    write: impl FnOnce() -> i32,
    save: impl FnOnce() -> i32,
    again: impl FnOnce() -> Reading,
) -> Found {
    let smooth = decide(readings.each_ref());
    let refused = |what: &str, code: i32| Step::Refused { why: format!("{what}: {code}"), administrator: code == ADMINISTRATORS_ONLY };
    let step = match &readings[0] {
        Reading::Is(0, true) => Step::Off,
        Reading::Is(_, true) => Step::Chosen,
        _ if leave => Step::Left,
        _ if smooth == Smooth::Unknown => Step::NotKnown,
        _ => match ours() {
            Err(why) => Step::NotOurs(why),
            Ok(()) => match write() {
                0 => match save() {
                    0 => match again() {
                        Reading::Is(0, true) => Step::Written,
                        other => Step::NotConfirmed(other),
                    },
                    code => refused("NvAPI_DRS_SaveSettings", code),
                },
                code => refused("the driver's call to set it", code),
            },
        },
    };
    Found { smooth, readings, step }
}

/// Whether every program of a profile is ours. (The driver keeps a program by its file's name or by its whole path.)
fn all_ours<'a>(names: impl IntoIterator<Item = &'a str>, this: &str) -> Result<(), String> {
    for name in names {
        let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
        if !file.eq_ignore_ascii_case(this) && !OURS.iter().any(|ours| file.eq_ignore_ascii_case(ours)) {
            return Err(format!("its profile is also that of {file}"));
        }
    }
    Ok(())
}

/// Function `id` of the driver's.
///
/// # Safety
/// `F` is the type of a pointer to it.
unsafe fn function<F: Copy>(query: &impl Fn(u32) -> *const c_void, id: u32) -> Result<F, String> {
    const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
    let at = query(id);
    // SAFETY: the caller's word for the type; not null.
    if at.is_null() { Err(format!("the driver has no function {id:#010x}")) } else { Ok(unsafe { std::mem::transmute_copy(&at) }) }
}

/// What `profile` says.
///
/// # Safety
/// `get` is the driver's [`GET`]; the handles are of an open session.
unsafe fn read(get: Get, session: Handle, profile: Handle) -> Reading {
    let (mut setting, mut extra) = (empty::<Setting>(1), 0);
    // SAFETY: the caller's word; both places live through the call.
    match unsafe { get(session, profile, SMOOTH, setting.as_mut_ptr(), &mut extra) } {
        0 if setting[0].kind == DWORD => Reading::Is(setting[0].value[0], setting[0].place == IN_THIS_PROFILE),
        0 => Reading::Unreadable(format!("a setting of type {}", setting[0].kind)),
        NO_SUCH_SETTING => Reading::NotThere,
        code => Reading::Unreadable(format!("the driver answers {code}")),
    }
}

/// Whether `profile` may be written to: not one that others share, and not one of NVIDIA's.
///
/// # Safety
/// `query` gives the driver's functions; the handles are of an open session.
unsafe fn is_ours(query: &impl Fn(u32) -> *const c_void, session: Handle, profile: Handle, shared: [&Result<Handle, String>; 2], this: &str) -> Result<(), String> {
    for (other, what) in shared.into_iter().zip(["the global profile", "the base profile"]) {
        match other {
            Ok(other) if *other == profile => return Err(format!("its profile is {what}")),
            Ok(_) => {}
            Err(why) => return Err(format!("{what} is not known ({why})")),
        }
    }
    // SAFETY: the driver's functions as its header has them; every pointer is to values of ours that live through the call.
    unsafe {
        let info: Info = function(query, PROFILE_INFO)?;
        let mut is = empty::<Profile>(1);
        match info(session, profile, is.as_mut_ptr()) {
            0 => {}
            code => return Err(format!("NvAPI_DRS_GetProfileInfo: {code}")),
        }
        if is[0].predefined != 0 {
            return Err("its profile is one of NVIDIA's".into());
        }
        let there = is[0].programs as usize;
        if !(1..=MOST_PROGRAMS).contains(&there) {
            return Err(format!("its profile has {there} programs"));
        }
        let all: Programs = function(query, PROGRAMS)?;
        let (mut programs, mut n) = (empty::<Program>(there), there as u32);
        match all(session, profile, 0, &mut n, programs.as_mut_ptr()) {
            0 => {}
            code => return Err(format!("NvAPI_DRS_EnumApplications: {code}")),
        }
        if n as usize != there {
            return Err(format!("the driver names {n} of its profile's {there} programs"));
        }
        let names: Vec<String> = programs.iter().map(|p| String::from_utf16_lossy(p.name.split(|&c| c == 0).next().unwrap_or_default())).collect();
        all_ours(names.iter().map(String::as_str), this)
    }
}

/// Asks the driver and, but with `leave`, turns it off in `profile`, the one the driver has for the program with the file name `this`. Saves by itself, so whatever
/// else was changed in the session is to be saved before: a refusal here takes nothing of that back.
///
/// # Safety
/// `query` gives the driver's functions by their numbers; `session` is open with its settings loaded, and `profile` is one of its profiles.
pub unsafe fn settle(query: impl Fn(u32) -> *const c_void, session: Handle, profile: Handle, this: &str, leave: bool) -> Found {
    // SAFETY: the types are those of the calls the driver's public ones hand on to, and of its header; the caller's word for the handles.
    unsafe {
        let (get, set, save) = match (function::<Get>(&query, GET), function::<Set>(&query, SET), function::<Save>(&query, SAVE)) {
            (Ok(get), Ok(set), Ok(save)) => (get, set, save),
            (Err(why), ..) | (_, Err(why), _) | (.., Err(why)) => return Found::nothing(&why),
        };
        let shared = [(CURRENT_GLOBAL, "NvAPI_DRS_GetCurrentGlobalProfile"), (BASE, "NvAPI_DRS_GetBaseProfile")].map(|(id, name)| {
            let mut handle: Handle = std::ptr::null_mut();
            match function::<Find>(&query, id)?(session, &mut handle) {
                0 if !handle.is_null() => Ok(handle),
                code => Err(format!("{name}: {code}")),
            }
        });
        let [global, base] = shared.each_ref().map(|found| match found {
            Ok(handle) => read(get, session, *handle),
            Err(why) => Reading::Unreadable(why.clone()),
        });
        let write = || {
            let mut off = empty::<Setting>(1);
            // (Its value is 0 already.)
            (off[0].id, off[0].kind) = (SMOOTH, DWORD);
            set(session, profile, off.as_ptr(), 0, 0)
        };
        apply(
            [read(get, session, profile), global, base],
            leave,
            || is_ours(&query, session, profile, shared.each_ref(), this),
            write,
            || save(session),
            || read(get, session, profile),
        )
    }
}

/// What a real driver says, for a person to read: the readings, and whether the profile would be written to. No function that sets or saves is asked for.
///
/// # Safety
/// As for [`settle`].
#[cfg(test)]
#[allow(dead_code)]
pub(crate) unsafe fn looked(query: impl Fn(u32) -> *const c_void, session: Handle, profile: Handle, this: &str) -> String {
    // SAFETY: as in `settle`.
    unsafe {
        let get = match function::<Get>(&query, GET) {
            Ok(get) => get,
            Err(why) => return why,
        };
        let shared = [CURRENT_GLOBAL, BASE].map(|id| {
            let mut handle: Handle = std::ptr::null_mut();
            let code = function::<Find>(&query, id)?(session, &mut handle);
            if code == 0 && !handle.is_null() { Ok(handle) } else { Err(format!("{code}")) }
        });
        let own = read(get, session, profile);
        let [global, base] = shared.each_ref().map(|found| found.as_ref().map(|&handle| read(get, session, handle)));
        let ours = is_ours(&query, session, profile, shared.each_ref(), this);
        format!("own {own}, global {global:?}, base {base:?}; may be written to: {ours:?}")
    }
}

/// A driver of the tests' own with three profiles, which has nothing to do with the PC's.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    pub(crate) const BASE_PROFILE: usize = 1;
    pub(crate) const GLOBAL: usize = 2;
    pub(crate) const OWN: usize = 3;

    #[derive(Clone, Default)]
    pub(crate) struct Drs {
        /// By profile and number.
        pub(crate) values: BTreeMap<(usize, u32), u32>,
        /// Every write that was tried, and whether it was taken.
        pub(crate) writes: Vec<(usize, u32, u32, bool)>,
        pub(crate) saves: u32,
        pub(crate) global: usize,
        pub(crate) predefined: bool,
        pub(crate) programs: Vec<&'static str>,
        /// What the unfiltered calls answer instead of doing their work.
        pub(crate) get_says: Option<i32>,
        pub(crate) set_says: Option<i32>,
        pub(crate) save_says: i32,
        pub(crate) kind: u32,
        /// It takes a value and forgets it.
        pub(crate) forgets: bool,
        pub(crate) missing: Vec<u32>,
    }

    thread_local! {
        static DRS: RefCell<Drs> = RefCell::default();
    }

    /// A driver whose base profile says `everywhere`, and whose profile for the program says nothing.
    pub(crate) fn begin(everywhere: Option<u32>, change: impl FnOnce(&mut Drs)) {
        let mut new = Drs { global: GLOBAL, programs: vec!["tequila.exe"], ..Default::default() };
        new.values.extend(everywhere.map(|value| ((BASE_PROFILE, SMOOTH), value)));
        change(&mut new);
        DRS.set(new);
    }

    pub(crate) fn with<R>(f: impl FnOnce(&mut Drs) -> R) -> R {
        DRS.with_borrow_mut(f)
    }

    unsafe extern "C" fn get(_: Handle, profile: Handle, id: u32, to: *mut Setting, extra: *mut u32) -> i32 {
        assert!(!extra.is_null());
        with(|d| {
            if let Some(code) = d.get_says {
                return code;
            }
            let own = profile as usize;
            for (place, from) in [(0, own), (1, d.global), (2, BASE_PROFILE)] {
                if let Some(&value) = d.values.get(&(from, id)) {
                    // SAFETY: the caller's structure.
                    unsafe { ((*to).value[0], (*to).kind, (*to).place) = (value, d.kind, place) };
                    return 0;
                }
            }
            NO_SUCH_SETTING
        })
    }

    unsafe extern "C" fn set(_: Handle, profile: Handle, from: *const Setting, a: u32, b: u32) -> i32 {
        assert_eq!((a, b), (0, 0));
        // SAFETY: the caller's structure.
        let from = unsafe { &*from };
        assert_eq!((from.version, from.kind), (0x1_3020, DWORD));
        put(profile, from.id, from.value[0], |d| d.set_says)
    }

    pub(crate) fn put(profile: Handle, id: u32, value: u32, says: impl FnOnce(&Drs) -> Option<i32>) -> i32 {
        with(|d| {
            let code = says(d).unwrap_or(0);
            d.writes.push((profile as usize, id, value, code == 0));
            if code == 0 && !d.forgets {
                d.values.insert((profile as usize, id), value);
            }
            code
        })
    }

    unsafe extern "C" fn save(_: Handle) -> i32 {
        with(|d| {
            d.saves += 1;
            d.save_says
        })
    }

    unsafe extern "C" fn global(_: Handle, to: *mut Handle) -> i32 {
        // SAFETY: the caller's place.
        unsafe { *to = with(|d| d.global) as Handle };
        0
    }

    unsafe extern "C" fn base(_: Handle, to: *mut Handle) -> i32 {
        // SAFETY: the caller's place.
        unsafe { *to = BASE_PROFILE as Handle };
        0
    }

    unsafe extern "C" fn info(_: Handle, _: Handle, to: *mut Profile) -> i32 {
        // SAFETY: the caller's structure.
        with(|d| unsafe { ((*to).predefined, (*to).programs) = (d.predefined.into(), d.programs.len() as u32) });
        0
    }

    unsafe extern "C" fn programs(_: Handle, _: Handle, first: u32, n: *mut u32, to: *mut Program) -> i32 {
        assert_eq!(first, 0);
        with(|d| {
            // SAFETY: the caller's structures, as many as it says.
            let to = unsafe { std::slice::from_raw_parts_mut(to, *n as usize) };
            for (to, name) in to.iter_mut().zip(&d.programs) {
                to.name.iter_mut().zip(name.encode_utf16()).for_each(|(to, c)| *to = c);
            }
        });
        0
    }

    pub(crate) fn query(id: u32) -> *const c_void {
        if with(|d| d.missing.contains(&id)) {
            return std::ptr::null();
        }
        match id {
            GET => get as Get as *const c_void,
            SET => set as Set as *const c_void,
            SAVE => save as Save as *const c_void,
            CURRENT_GLOBAL => global as Find as *const c_void,
            BASE => base as Find as *const c_void,
            PROFILE_INFO => info as Info as *const c_void,
            PROGRAMS => programs as Programs as *const c_void,
            _ => std::ptr::null(),
        }
    }

    pub(crate) fn settled(leave: bool) -> Found {
        // SAFETY: every function is one of this module's.
        unsafe { settle(query, std::ptr::null_mut(), OWN as Handle, "tequila.exe", leave) }
    }

    /// What was written, and how often it was saved.
    pub(crate) fn done() -> (Vec<(usize, u32, u32, bool)>, u32) {
        with(|d| (d.writes.clone(), d.saves))
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;

    #[test]
    fn it_is_turned_off_in_the_programs_own_profile_and_nowhere_else() {
        for (before, value) in [(Smooth::On, 1), (Smooth::Off, 0)] {
            begin(Some(value), |_| {});
            let found = settled(false);
            assert_eq!((found.smooth, &found.step), (before, &Step::Written));
            assert_eq!(found.readings[0], Reading::Is(value, false), "an inherited value is not its own");
            assert_eq!(done(), (vec![(OWN, SMOOTH, 0, true)], 1));
            assert!(!found.stays_on() && !found.needs_administrator());
            assert_eq!(with(|d| d.values[&(BASE_PROFILE, SMOOTH)]), value);
            // The next start reads it and writes no more.
            let next = settled(false);
            assert_eq!((next.smooth, next.step), (Smooth::Off, Step::Off));
            assert_eq!(done(), (vec![(OWN, SMOOTH, 0, true)], 1));
        }
    }

    #[test]
    fn what_the_player_chose_stays_and_nothing_is_written_unasked() {
        begin(Some(0), |d| _ = d.values.insert((OWN, SMOOTH), 1));
        let found = settled(false);
        assert_eq!((found.smooth, &found.step), (Smooth::On, &Step::Chosen));
        assert!(found.stays_on() && !found.needs_administrator());
        begin(Some(1), |_| {});
        let found = settled(true);
        assert_eq!((found.smooth, &found.step), (Smooth::On, &Step::Left));
        assert_eq!(done(), (vec![], 0));
        for (value, left) in [(None, true), (Some(""), true), (Some("leave"), true), (Some("1"), true), (Some(" Off "), false), (Some("0"), false)] {
            assert_eq!(left_alone(value), left, "{value:?}");
        }
    }

    #[test]
    fn the_nearest_profile_counts_and_no_answer_is_never_off() {
        let is = |value| Reading::Is(value, true);
        let (none, bad) = (Reading::NotThere, Reading::Unreadable("x".into()));
        for (readings, smooth) in [
            ([&is(0), &is(1), &is(1)], Smooth::Off),
            ([&is(1), &is(0), &is(0)], Smooth::On),
            ([&none, &is(1), &is(0)], Smooth::On),
            ([&none, &none, &is(1)], Smooth::On),
            ([&none, &none, &is(0)], Smooth::Off),
            ([&none, &none, &none], Smooth::Unknown),
            ([&bad, &is(0), &is(0)], Smooth::Unknown),
            ([&none, &bad, &is(0)], Smooth::Unknown),
        ] {
            assert_eq!(decide(readings), smooth, "{readings:?}");
        }
    }

    #[test]
    fn without_an_answer_nothing_is_written() {
        type Change = fn(&mut Drs);
        let ways: [Change; 7] = [
            |d| d.get_says = Some(NO_SUCH_SETTING),
            |d| d.get_says = Some(-1),
            |d| d.kind = 1,
            |d| d.missing = vec![GET],
            |d| d.missing = vec![SET],
            |d| d.missing = vec![SAVE],
            |d| d.values.clear(),
        ];
        for (n, change) in ways.into_iter().enumerate() {
            begin(Some(1), change);
            let found = settled(false);
            assert_eq!((found.smooth, &found.step), (Smooth::Unknown, &Step::NotKnown), "{n}");
            assert!(!found.needs_administrator() && !found.stays_on());
            assert_eq!(done(), (vec![], 0), "{n}");
        }
    }

    #[test]
    fn a_profile_that_is_not_the_programs_alone_is_not_written_to() {
        type Change = fn(&mut Drs);
        let ways: [Change; 7] = [
            |d| d.predefined = true,
            |d| d.programs.push("another.exe"),
            |d| d.programs.clear(),
            |d| d.global = OWN,
            |d| d.missing = vec![PROFILE_INFO],
            |d| d.missing = vec![PROGRAMS],
            |d| d.programs = vec!["tequila.exe"; MOST_PROGRAMS + 1],
        ];
        for (n, change) in ways.into_iter().enumerate() {
            begin(Some(1), change);
            let found = settled(false);
            assert!(matches!(found.step, Step::NotOurs(_)), "{n}: {found}");
            assert!(found.stays_on() && !found.needs_administrator());
            assert_eq!(done(), (vec![], 0), "{n}");
        }
        // The base profile, handed in as the program's own.
        begin(None, |d| _ = d.values.insert((GLOBAL, SMOOTH), 1));
        // SAFETY: every function is one of the tests'.
        let found = unsafe { settle(query, std::ptr::null_mut(), BASE_PROFILE as Handle, "tequila.exe", false) };
        assert!(matches!(found.step, Step::NotOurs(_)), "{found}");
        assert_eq!(done(), (vec![], 0));
        // Where one of them is not known, the profile might be that one.
        for id in [CURRENT_GLOBAL, BASE] {
            begin(None, |d| {
                d.values.insert((GLOBAL, SMOOTH), 1);
                d.missing = vec![id];
            });
            let found = settled(false);
            assert!(matches!(found.step, Step::NotOurs(_)), "{found}");
            assert_eq!(done(), (vec![], 0));
        }
        // Our own under other names and in other folders are no others.
        assert_eq!(all_ours([r"C:\Games\Mine.EXE", "larp.exe", "c:/x/Tequila.exe"], "mine.exe"), Ok(()));
        assert!(all_ours(["tequila.exe", "nottequila.exe"], "tequila.exe").is_err());
    }

    #[test]
    fn a_refusal_says_whether_an_administrator_could_do_it() {
        for (code, administrator) in [(ADMINISTRATORS_ONLY, true), (NO_SUCH_SETTING, false), (-1, false)] {
            for save in [false, true] {
                begin(Some(1), |d| if save { d.save_says = code } else { d.set_says = Some(code) });
                let found = settled(false);
                assert!(matches!(found.step, Step::Refused { administrator: a, .. } if a == administrator), "{found}");
                assert_eq!(found.needs_administrator(), administrator);
                assert!(found.stays_on());
                assert_eq!(done().1, u32::from(save));
            }
        }
        // Off by itself, it is not worth a question to the player.
        begin(Some(0), |d| d.set_says = Some(ADMINISTRATORS_ONLY));
        assert!(!settled(false).needs_administrator());
    }

    #[test]
    fn a_value_that_is_not_there_afterwards_is_not_taken_for_written() {
        begin(Some(1), |d| d.forgets = true);
        let found = settled(false);
        assert_eq!(found.step, Step::NotConfirmed(Reading::Is(1, false)));
        assert!(found.stays_on());
        assert_eq!(done().1, 1);
    }
}
