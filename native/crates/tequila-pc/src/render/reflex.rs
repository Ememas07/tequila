//! NVIDIA's low latency mode, "Reflex" (`docs/PC_RENDER.md`, "Reflex").
//!
//! The driver holds the engine's thread at the start of a tick of the game until the card can take the frame that tick makes, so what the player
//! does is read as late as it can be. For that it is called there, and it is told where a frame's simulation, its lists and its present begin and end,
//! each time with the frame's number. The number is given at the tick and goes along with the frame:
//!
//! * the tick's thread turns the frame heaps once the frame is built ([`frame_built`]);
//! * the engine's thread that draws takes it from there as it begins ([`posting`]), and puts it into a queue;
//! * the thread that feeds the card takes the oldest as its frame begins ([`submit_begin`]), and the present after that carries it.
//!
//! With the mode on the tick is held by us as a rule and not by the driver ([`super::tickhold`]), whose own mode is off then: its sleep has no margin,
//! and with it on a present stands until the card is nearly done. The markers go on. The driver has the ticks where the screen's refresh holds the
//! presents, where more than one picture is generated to a frame, and where the hold gave up ([`own_hold`]). `LARP_SL_REFLEX_SLEEP`: `1` the driver
//! always, `hold` always the hold, `0` nobody. The rules are those of Tequila's `crates/larp-gpu/src/reflex.rs`.
//!
//! A frame no tick built (the loading screen) gets a number of its own. The driver is not loaded before the mode is on, and on a card that is not
//! NVIDIA's nothing happens but one line in the log. From Darner's `reflex.rs` (GPL-3.0-or-later).
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

use larp_game::hooks::Hooks;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4};
use windows::core::Interface;

use super::driver_profile::{Driver, NVIDIA};

const SET_SLEEP_MODE: u32 = 0xac1c_a9e0;
const SLEEP: u32 = 0x852c_d1d2;
const SET_LATENCY_MARKER: u32 = 0xd998_4c05;

/// `NV_SET_SLEEP_MODE_PARAMS_V1`.
#[repr(C)]
struct SleepMode {
    version: u32,
    low_latency: u8,
    boost: u8,
    /// The shortest frame it allows; 0: no limit.
    least_us: u32,
    markers: u8,
    least_queue_time: u8,
    rest: [u8; 30],
}

/// `NV_LATENCY_MARKER_PARAMS_V1`.
#[repr(C)]
struct Marker {
    version: u32,
    frame: u64,
    kind: u32,
    rest: [u64; 8],
}

const _: () = assert!(size_of::<SleepMode>() == 44 && size_of::<Marker>() == 88);

const fn version<T>() -> u32 {
    size_of::<T>() as u32 | 1 << 16
}

/// `NV_LATENCY_MARKER_TYPE`.
#[derive(Clone, Copy)]
#[repr(u32)]
enum Kind {
    SimulationStart = 0,
    SimulationEnd = 1,
    SubmitStart = 2,
    SubmitEnd = 3,
    PresentStart = 4,
    PresentEnd = 5,
}

struct Api {
    /// (It lives as long as the process.)
    device: usize,
    set_sleep_mode: unsafe extern "C" fn(*mut c_void, *mut SleepMode) -> i32,
    sleep: unsafe extern "C" fn(*mut c_void) -> i32,
    marker: unsafe extern "C" fn(*mut c_void, *mut Marker) -> i32,
}

const OFF: u8 = 0;
const ON: u8 = 1;
const BOOST: u8 = 2;
/// Beside the mode in [`GIVEN`]: we hold the ticks, and the clocks are kept up.
const OWN: u8 = 4;
const LIFTED: u8 = 8;
/// The driver has not been told anything yet.
const NOTHING: u8 = u8::MAX;

/// Looked for when the mode is first to be on.
static API: OnceLock<Result<Api, String>> = OnceLock::new();
static WANTED: AtomicU8 = AtomicU8::new(ON);
static GIVEN: AtomicU8 = AtomicU8::new(NOTHING);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static LIFT: AtomicBool = AtomicBool::new(false);

/// The card is to stay at its highest clocks whatever it has to do, or no longer ([`super::cardawake`]). The driver hears of it at the engine's next
/// tick or frame.
pub(super) fn lift(awake: bool) {
    LIFT.store(awake, Relaxed);
}

/// Who holds the ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holder {
    Auto,
    Driver,
    Nobody,
    Hold,
}

fn holder() -> Holder {
    static HOLDER: OnceLock<Holder> = OnceLock::new();
    *HOLDER.get_or_init(|| held_by(&std::env::var("LARP_SL_REFLEX_SLEEP").unwrap_or_default()))
}

fn held_by(value: &str) -> Holder {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "always" => Holder::Driver,
        "0" | "off" | "false" => Holder::Nobody,
        "hold" => Holder::Hold,
        _ => Holder::Auto,
    }
}

/// Whether we hold the ticks. `each`: pictures generated to a frame; `useful`: what the hold says of itself with those; `refresh`: the screen holds the
/// presents.
fn own_hold(holder: Holder, each: u32, useful: bool, refresh: bool, given_up: bool) -> bool {
    let wanted = match holder {
        Holder::Auto => each == 0 || each == 1 && useful,
        Holder::Hold => true,
        Holder::Driver | Holder::Nobody => false,
    };
    wanted && !refresh && !given_up
}

/// What the driver should have been told.
fn meant() -> u8 {
    // (Intel's generated pictures come with a latency library of their own.)
    let mode = if super::generate::by_intel() { OFF } else { WANTED.load(Relaxed) };
    let own = || {
        let each = super::generate::wanted().unwrap_or(0);
        own_hold(holder(), each, super::tickhold::useful(), each == 0 && super::refresh::holds(), super::tickhold::given_up())
    };
    mode | if mode != OFF && own() { OWN } else { 0 } | if LIFT.load(Relaxed) { LIFTED } else { 0 }
}

/// What the setting says: 0 off, 1 on, 2 on with the card at its highest clock; none: on. Any thread, any time: the engine's next thread that comes by
/// tells the driver.
pub(crate) fn set(value: Option<f64>) {
    WANTED.store(mode(value), Relaxed);
}

/// The mode the driver is in, by the same numbers.
pub(super) fn now() -> u8 {
    if ACTIVE.load(Relaxed) { GIVEN.load(Relaxed) & (ON | BOOST) } else { OFF }
}

fn mode(value: Option<f64>) -> u8 {
    match value {
        None => ON,
        Some(v) if v >= 1.5 => BOOST,
        Some(v) if v >= 0.5 => ON,
        Some(_) => OFF,
    }
}

fn api() -> Option<&'static Api> {
    let wanted = meant();
    if GIVEN.load(Acquire) != wanted {
        give(wanted);
    }
    if ACTIVE.load(Relaxed) { API.get()?.as_ref().ok() } else { None }
}

#[cold]
fn give(wanted: u8) {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    if GIVEN.load(Relaxed) == wanted {
        return;
    }
    let on = wanted & (ON | BOOST) != OFF;
    let (own, lifted) = (wanted & OWN != 0, wanted & LIFTED != 0);
    let api = if on || lifted { Some(API.get_or_init(load)) } else { API.get() };
    let active = match api {
        None => false,
        Some(Err(why)) => {
            if on {
                tracing::info!("Reflex: not there: {why}");
            }
            false
        }
        Some(Ok(api)) => {
            let boost = wanted & BOOST != 0;
            let mut mode = SleepMode {
                version: version::<SleepMode>(),
                low_latency: (on && !own).into(),
                // (The clocks do not ask for the low latency mode.)
                boost: (boost || lifted).into(),
                least_us: 0,
                markers: 1,
                least_queue_time: 0,
                rest: [0; 30],
            };
            // SAFETY: the renderer's device, and a structure of the version it names.
            let answer = unsafe { (api.set_sleep_mode)(api.device as *mut c_void, &mut mode) };
            if answer != 0 {
                tracing::warn!("Reflex: the driver refuses the low latency mode: {answer}");
            } else {
                let holds = if !on { "" } else if own { "; we hold the ticks" } else { "; the driver holds the ticks" };
                let clocks = if lifted { "; the card's clocks are kept up while next to nothing is drawn" } else { "" };
                tracing::info!("Reflex: low latency mode {}{holds}{clocks}", if boost { "on, with boost" } else if on { "on" } else { "off" });
            }
            on && answer == 0
        }
    };
    if !active {
        // (Numbers of before are not to come up when it is on again.)
        BUILT.store(0, Relaxed);
        FRAME.store(0, Relaxed);
        *submitting() = Submitting::new();
    }
    ACTIVE.store(active, Relaxed);
    GIVEN.store(wanted, Release);
}

fn load() -> Result<Api, String> {
    let device = &super::card::get().ok_or("there is no device")?.device;
    // SAFETY: plain queries about the card the device is of.
    let vendor = unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).map_err(|e| format!("which card it is: {e}"))?;
        let card: IDXGIAdapter1 = factory.EnumAdapterByLuid(device.GetAdapterLuid()).map_err(|e| format!("which card it is: {e}"))?;
        card.GetDesc1().map_err(|e| format!("which card it is: {e}"))?.VendorId
    };
    if vendor != NVIDIA {
        return Err("the card is not NVIDIA's".into());
    }
    let driver = Driver::load().map_err(|why| why.0)?;
    // SAFETY: the driver's functions of these numbers, with their signatures from `nvapi.h`.
    unsafe {
        Ok(Api {
            device: device.as_raw() as usize,
            set_sleep_mode: driver.get(SET_SLEEP_MODE).map_err(|why| why.0)?,
            sleep: driver.get(SLEEP).map_err(|why| why.0)?,
            marker: driver.get(SET_LATENCY_MARKER).map_err(|why| why.0)?,
        })
    }
}

// ---- The frames' numbers ------------------------------------------------------------------------------------------------------------------

/// The last number given; the first is 1.
static LAST: AtomicU64 = AtomicU64::new(0);

fn number() -> u64 {
    LAST.fetch_add(1, Relaxed) + 1
}

/// The tick that runs, the last one that turned the heaps, and the frame that is built and that nobody draws yet (0: none).
static TICK: AtomicU64 = AtomicU64::new(0);
static TURNED: AtomicU64 = AtomicU64::new(0);
static BUILT: AtomicU64 = AtomicU64::new(0);
/// The frame whose simulation the driver was told is over.
static ENDED: AtomicU64 = AtomicU64::new(0);
/// See [`frame`].
static FRAME: AtomicU64 = AtomicU64::new(0);

/// The number of the frame the card is being fed with now, which is the one in the markers of its present; it stays until the next frame begins.
/// 0: the mode is off, or not there.
#[allow(dead_code)]
pub(crate) fn frame() -> u64 {
    if ACTIVE.load(Relaxed) { FRAME.load(Relaxed) } else { 0 }
}

/// So many frames wait at the most; more are of items that never came.
const POSTED: usize = 4;

/// Numbers, and whether a tick gave them.
struct Submitting {
    posted: VecDeque<(u64, bool)>,
    current: Option<(u64, bool)>,
}

impl Submitting {
    const fn new() -> Submitting {
        Submitting { posted: VecDeque::new(), current: None }
    }

    /// The frame with number `built` is drawn from here on (0: nobody built it).
    fn post(&mut self, built: u64) {
        self.posted.push_back(if built != 0 { (built, true) } else { (number(), false) });
        while self.posted.len() > POSTED {
            self.posted.pop_front();
        }
    }

    fn begin(&mut self) -> u64 {
        let next = self.posted.pop_front().unwrap_or_else(|| (number(), false));
        self.current = Some(next);
        next.0
    }

    fn present(&mut self) -> (u64, bool) {
        self.current.take().unwrap_or_else(|| (number(), false))
    }
}

static SUBMITTING: Mutex<Submitting> = Mutex::new(Submitting::new());

fn submitting() -> MutexGuard<'static, Submitting> {
    SUBMITTING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Since the last line: sleeps, their microseconds, the longest; presents with a tick's number, and with one of their own; calls refused.
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

fn mark(api: &Api, frame: u64, kind: Kind) {
    let mut marker = Marker { version: version::<Marker>(), frame, kind: kind as u32, rest: [0; 8] };
    // SAFETY: the renderer's device, and a structure of the version it names.
    let answer = unsafe { (api.marker)(api.device as *mut c_void, &mut marker) };
    COUNTS[5].fetch_add((answer != 0).into(), Relaxed);
}

fn tick_begins() {
    let Some(api) = api() else { return };
    let own = GIVEN.load(Relaxed) & OWN != 0;
    let mut slept = 0;
    if !own && holder() != Holder::Nobody {
        let began = Instant::now();
        // SAFETY: the renderer's device.
        let answer = unsafe { (api.sleep)(api.device as *mut c_void) };
        slept = began.elapsed().as_micros() as u64;
        COUNTS[0].fetch_add(1, Relaxed);
        COUNTS[1].fetch_add(slept, Relaxed);
        COUNTS[2].fetch_max(slept, Relaxed);
        COUNTS[5].fetch_add((answer != 0).into(), Relaxed);
    }
    let frame = number();
    super::tickhold::tick(frame, own, slept);
    TICK.store(frame, Relaxed);
    mark(api, frame, Kind::SimulationStart);
}

fn tick_ends() {
    let frame = TICK.swap(0, Relaxed);
    if let Some(api) = api().filter(|_| frame != 0 && ENDED.load(Relaxed) != frame) {
        mark(api, frame, Kind::SimulationEnd);
    }
}

/// `LARP_REFLEX_SIM_END=flip` (the default) or `tick`: a frame's simulation ends for the driver as it is built, not as its tick returns, which first
/// waits for the thread that draws to take the frame.
fn ends_built() -> bool {
    static BUILT: OnceLock<bool> = OnceLock::new();
    *BUILT.get_or_init(|| !std::env::var("LARP_REFLEX_SIM_END").is_ok_and(|v| v.trim().eq_ignore_ascii_case("tick")))
}

/// The frame heaps turn: the tick has built its frame. (Outside of a tick, and at its second turn, nothing.)
pub(super) fn frame_built() {
    let frame = TICK.load(Relaxed);
    if frame != 0 && TURNED.swap(frame, Relaxed) != frame {
        BUILT.store(frame, Relaxed);
        if let Some(api) = API.get().and_then(|api| api.as_ref().ok()).filter(|_| ACTIVE.load(Relaxed)) {
            if ends_built() {
                ENDED.store(frame, Relaxed);
                mark(api, frame, Kind::SimulationEnd);
            }
            super::tickhold::built(frame);
        }
    }
}

/// The thread that feeds the card begins a frame.
pub(super) fn submit_begin() {
    let Some(api) = api() else { return };
    let frame = submitting().begin();
    FRAME.store(frame, Relaxed);
    mark(api, frame, Kind::SubmitStart);
}

/// Right before the window's present: the frame's number for [`present_end`] (0: the mode is off).
pub(super) fn present_begin() -> u64 {
    let frame = submitted();
    present_start(frame);
    frame
}

/// All of a frame was sent, and its present comes later, perhaps by another thread: its number for [`present_start`] (0: the mode is off).
pub(super) fn submitted() -> u64 {
    let Some(api) = api() else { return 0 };
    let (frame, ticked) = submitting().present();
    FRAME.store(frame, Relaxed);
    COUNTS[if ticked { 3 } else { 4 }].fetch_add(1, Relaxed);
    mark(api, frame, Kind::SubmitEnd);
    frame
}

pub(super) fn present_start(frame: u64) {
    if let Some(api) = api().filter(|_| frame != 0) {
        mark(api, frame, Kind::PresentStart);
    }
}

pub(super) fn present_end(frame: u64) {
    if let Some(api) = api().filter(|_| frame != 0) {
        mark(api, frame, Kind::PresentEnd);
    }
}

/// What was counted since the last line; none while the mode is off.
pub(super) fn line() -> Option<String> {
    let [sleeps, slept, longest, ticked, own, refused] = COUNTS.each_ref().map(|c| c.swap(0, Relaxed));
    ACTIVE.load(Relaxed).then(|| {
        let each = slept as f64 / 1000.0 / sleeps.max(1) as f64;
        format!(
            "Reflex: {sleeps} sleeps of the driver's before a tick, {each:.1} ms each, the longest {:.1} ms; {ticked} presents with a tick's number, {own} with one of their own; {refused} calls refused",
            longest as f64 / 1000.0
        )
    })
}

// ---- What the engine calls ----------------------------------------------------------------------------------------------------------------

static TICKING: AtomicUsize = AtomicUsize::new(0);
static POSTING: AtomicUsize = AtomicUsize::new(0);

/// In place of the engine's tick of the game in play, which reads the pads, moves the world and builds the frame.
extern "system" fn ticking(state: usize) -> usize {
    // SAFETY: what the detour left there: the engine's function, with this signature.
    let original: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(TICKING.load(Acquire)) };
    tick_begins();
    let done = original(state);
    tick_ends();
    done
}

/// In place of the engine's function by which the thread that draws begins a frame. `token`: 0 for a new one; one that is shown again has its own, and no
/// beginning on the thread that feeds the card. (The upscaler asks for its resets here: a function's place can be taken once.)
extern "system" fn posting(token: u64) -> u64 {
    // SAFETY: as above.
    let original: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(POSTING.load(Acquire)) };
    super::upscaler::frame_begins();
    let built = BUILT.swap(0, Relaxed);
    if token == 0 && ACTIVE.load(Relaxed) {
        submitting().post(built);
        if built != 0 {
            super::tickhold::taken(built);
        }
    }
    original(token)
}

/// Without the first there is no sleep, without the second frames have numbers of their own: the game runs either way.
///
/// # Safety
/// `base` is where the program of `hooks` is mapped; nothing of it runs yet.
pub unsafe fn install(base: usize, hooks: &'static Hooks) {
    for (f, ours, original, what) in [
        (&hooks.ingame_tick, ticking as *const () as usize, &TICKING, "the tick of the game"),
        (&hooks.post_frame_token, posting as *const () as usize, &POSTING, "the beginning of a frame that is drawn"),
    ] {
        let Some(f) = f else {
            tracing::warn!("Reflex: {what} is not in the table for this build");
            continue;
        };
        // SAFETY: by contract; the bytes are compared.
        if let Err(e) = unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, ours, original) } {
            tracing::warn!("Reflex: {what} at +{:#x}: {e}", f.rva);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_has_three_values_and_is_on_by_itself() {
        assert_eq!([None, Some(0.0), Some(1.0), Some(2.0)].map(mode), [ON, OFF, ON, BOOST]);
    }

    #[test]
    fn the_ticks_are_ours_but_where_something_else_holds_the_presents() {
        let auto = |each, useful, refresh, given_up| own_hold(Holder::Auto, each, useful, refresh, given_up);
        assert!(auto(0, false, false, false) && auto(1, true, false, false));
        // Lent to the driver for a moment; more pictures to a frame; a screen's refresh; it gave up.
        assert!(!auto(1, false, false, false) && !auto(3, true, false, false) && !auto(0, true, true, false) && !auto(0, true, false, true));
        assert_eq!(["", "1", "0", "hold", "what"].map(held_by), [Holder::Auto, Holder::Driver, Holder::Nobody, Holder::Hold, Holder::Auto]);
        assert!(own_hold(Holder::Hold, 3, false, false, false) && !own_hold(Holder::Driver, 0, true, false, false));
    }

    #[test]
    fn structures_say_their_size_and_lie_as_the_driver_has_them() {
        assert_eq!((version::<SleepMode>(), version::<Marker>()), (0x1_002c, 0x1_0058));
        assert_eq!((std::mem::offset_of!(SleepMode, least_us), std::mem::offset_of!(SleepMode, markers)), (8, 12));
        assert_eq!((std::mem::offset_of!(Marker, frame), std::mem::offset_of!(Marker, kind)), (8, 16));
    }

    #[test]
    fn a_ticks_number_arrives_at_its_present() {
        let mut s = Submitting::new();
        // Two frames on their way: the older one is first.
        s.post(1001);
        s.post(1002);
        assert_eq!((s.begin(), s.present()), (1001, (1001, true)));
        assert_eq!((s.begin(), s.present()), (1002, (1002, true)));
        // Nobody built it, or it never began: a number of its own, each time another.
        s.post(0);
        let own = s.begin();
        assert_eq!(s.present(), (own, false));
        assert!(s.present().0 > own);
        // Items that never came are dropped, the oldest first.
        (1..=6).for_each(|n| s.post(2000 + n));
        assert_eq!((s.posted.len(), s.begin()), (POSTED, 2003));
    }

    #[test]
    fn heaps_that_turn_outside_of_a_tick_build_nothing() {
        frame_built();
        assert_eq!(BUILT.load(Relaxed), 0);
        TICK.store(7, Relaxed);
        frame_built();
        assert_eq!(BUILT.swap(0, Relaxed), 7);
        frame_built();
        assert_eq!(BUILT.load(Relaxed), 0, "its second turn");
        TICK.store(0, Relaxed);
        assert_eq!(frame(), 0, "the mode is off");
    }
}
