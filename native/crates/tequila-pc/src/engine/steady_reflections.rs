//! `LARP_RT_STEADY_OBJECTS` (on unless `0`): objects at the edge of the ray-traced reflections no longer drop out and come back.
//!
//! The engine's scan for what is visible has one size test that only the ray-traced scene uses ([`TEST`]): the angle an object's radius fills from
//! the camera, against one number for its kind. Below it the object leaves the ray-traced scene, all of it and from one frame to the next, while the
//! picture itself still shows it. There is no fading and no tolerance, and the distance is from the camera as it is in that frame. A standing
//! player's camera sways: through binoculars the distance to a parked car changed by 3 to 4 percent, over and over. A car that stands where its angle
//! is just the number lost its reflection on the wet road for a second or so, and got it back, with nothing passing by.
//!
//! Here an object that was in the ray-traced scene a moment ago stays until its angle is [`STAY`] of the number. To come in it needs the whole number,
//! as before, so nothing comes in earlier or farther away than the engine has it. What the engine leaves out for any other reason stays out.
//!
//! What moves ([`KINDS`]) is a few objects at a time. Houses, posts, trees and the like have the same test and flicker the same way: two yellow posts in
//! the yard of a motel leave the reflection in a window at 23.6 m, which is where a player stands who looks into it (dd-drs, recompdev/tequila #376).
//!
//! `LARP_RT_STEADY_STATIC` (on by default; `0`: disabled): those are held too, all the other kinds, down to [`STAY_STATIC`] of the number. Every
//! [`SAID_EVERY`] frames the log has how many of each kind were kept there and how many went. It is asked for the variable again when the menu changes one, so it can go on and off in a running game.
//! While the scene for the rays is nearly full nothing but cars and people is held. Without `LARP_RT_STEADY_OBJECTS` there is none of this.
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};

use super::image;
use crate::panels::f1::base::core::live;

/// The test: `(phase, batch, distances, groups of four)`. It sets the phase's bit for each object of the batch that is too small.
const TEST: usize = 0x55A_B4F0;
/// Its two calls, both in the scan: with the distance from the camera, and with the way through the openings of an interior.
const CALLS: [(usize, [u8; 5]); 2] = [
    (0x0A_8AE7, [0xe8, 0x04, 0x2a, 0x50, 0x05]),
    (0x0A_8B7C, [0xe8, 0x6f, 0x29, 0x50, 0x05]),
];
/// The engine counts its frames here.
const FRAME: usize = 0x77A_E494;

/// Of the scan's frame at both calls: the batch it was given (the tested one is what it packed from that), its task and the phase. It sets each once.
const SCAN_GIVEN: usize = 0x78;
const SCAN_TASK: usize = 0xA8;
const SCAN_PHASE: usize = 0x1330;
/// Of a phase: the number of its bit, and an angle in degrees for each kind.
const PHASE_BIT: usize = 0x718;
const PHASE_ANGLES: usize = 0x7A0;
/// Of the tested batch, each the address of a list with one entry per object: their kinds (one bit each, from [`KIND_BIT`] on), their radii, the bits
/// of the phases that leave them out, and which entry of the given batch is theirs. The distances are in that one's order.
///
/// The list at 0x08 is not who they are. It has what two types of entities (12 and 13) keep at 0xE0, by all signs the parent of their level of detail,
/// and 0 for all others, cars and people too (title+0x68c00). Where a container has none of those there is no such list at all: reading it is what
/// crashed v0.8.2-rc1.
const KIND_BITS: usize = 0x28;
const RADII: usize = 0x68;
const LEFT_OUT: usize = 0xB0;
const PLACES: usize = 0xC0;
/// Of the given batch: which of the container's objects each is, counted from the task's first.
const NUMBERS: usize = 0xB8;
/// Of a task: the container its objects are in, how many of those it has, and which is its first.
const CONTAINER: usize = 0x1E0;
const OBJECTS: usize = 0x1E8;
const FIRST: usize = 0x1EC;
/// Of a container: whether it has a list for each thing there is to know of its objects (bit 0), which of them has the objects themselves, and else
/// where its entries are, which start with the object.
const CONTAINER_FORM: usize = 0x28;
const CONTAINER_OBJECTS: usize = 0x50;
const CONTAINER_ENTRIES: usize = 0x08;
const ENTRY: usize = 0x50;

const KIND_BIT: u32 = 12;
const KIND_MASK: u32 = 0x7FF_F000;
/// People and vehicles, as their constructors number them.
const KINDS: [usize; 2] = [1, 4];

/// How much of the engine's angle is enough to stay: 15 percent less, about 18 percent farther away. The sway needs 4 percent.
const STAY: f32 = 0.85;
/// For how many frames an object counts as having been there a moment ago.
const MOMENT: u64 = 8;

/// The same for what stands still, which is much more: 8 percent, as in #376. And how near to the engine's number one of those has to be to
/// be remembered: whoever is out in the next frame was not far above it.
const STAY_STATIC: f32 = 0.92;
const NEAR: f32 = 1.1;
/// The kinds there are, by the bits from [`KIND_BIT`] on; the highest one counts.
const ALL_KINDS: usize = 15;
/// The engine's scene for the rays: where its address is, and of it how many objects it may have, and has.
const SCENE: usize = 0x852_7DC8;
const SCENE_MOST: usize = 0x20;
const SCENE_HAS: usize = 0x24;
/// For so many frames nothing that stands still is held after the scene was nearly full.
const RESTS: u64 = 1024;
const SAID_EVERY: u64 = 1024;

/// What must be there as well: how the test and the scan read all of the above, the frame's count, the two kinds, and that a vehicle's angle in the
/// ray-traced scene's phase is the fifth of the table.
const GUARDS: &[(usize, &[u8])] = &[
    (
        TEST,
        &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81,
            0xec, 0x78, 0x01, 0x00, 0x00,
        ],
    ),
    // (Which bits are the kinds, for `bextr`: 15 from the twelfth on. It takes the highest.)
    (0x55A_B5B4, &[0x41, 0xbb, 0x0c, 0x0f, 0x00, 0x00]),
    (0x55A_B5BF, &[0x8a, 0x80, 0x18, 0x07, 0x00, 0x00]),
    (0x55A_B600, &[0x48, 0x8b, 0x87, 0xb0, 0x00, 0x00, 0x00]),
    (0x55A_B61F, &[0x4c, 0x8b, 0x47, 0x28]),
    (
        0x55A_B73B,
        &[
            0xc5, 0x7a, 0x10, 0xa4, 0x8a, 0xa0, 0x07, 0x00, 0x00, 0x48, 0x8b, 0x4f, 0x68, 0x48,
            0x8b, 0x97, 0xc0, 0x00, 0x00, 0x00, 0xc5, 0xfa, 0x10, 0x34, 0x81, 0x48, 0x8b, 0x44,
            0x24, 0x48, 0x48, 0x8b, 0x4c, 0x24, 0x38, 0x8b, 0x04, 0x82, 0xc5, 0xfa, 0x10, 0x0c,
            0x81,
        ],
    ),
    // (The scan packs a batch into another: an object's radius and its kind go to one place, and where they were goes to the last list.)
    (0x009_75F9, &[0x49, 0x8b, 0x74, 0x24, 0x68]),
    (
        0x009_76B0,
        &[0x49, 0x8b, 0xbc, 0x24, 0xc0, 0x00, 0x00, 0x00],
    ),
    (0x0A_5DD8, &[0x4d, 0x8b, 0x85, 0x90, 0x00, 0x00, 0x00]),
    // The scan's frame: its task, the batch it was given, and the phase as the two calls take it.
    (0x9_6FE9, &[0x48, 0x89, 0x8c, 0x24, 0xa8, 0x00, 0x00, 0x00]),
    (0x9_6FF4, &[0x4c, 0x89, 0x6c, 0x24, 0x78]),
    (0xA_8AD1, &[0x48, 0x8b, 0x8c, 0x24, 0x30, 0x13, 0x00, 0x00]),
    (0xA_8B1F, &[0x48, 0x8b, 0xbc, 0x24, 0x30, 0x13, 0x00, 0x00]),
    // Who an entry is, as the engine takes it from the container when the scan is over.
    (0x4F2_B9BE, &[0x44, 0x8b, 0x87, 0xe8, 0x01, 0x00, 0x00]),
    (0x4F2_C0D5, &[0x4c, 0x8b, 0x87, 0xe0, 0x01, 0x00, 0x00]),
    (0x4F2_C834, &[0xf6, 0x41, 0x28, 0x01]),
    (0x4F2_C83A, &[0x44, 0x8b, 0x87, 0xec, 0x01, 0x00, 0x00]),
    (0x4F2_C849, &[0x48, 0x83, 0xc1, 0x50]),
    (0x4F2_E340, &[0x89, 0xd0, 0x48, 0x8b, 0x04, 0xc1, 0xc3]),
    (0x4F2_C885, &[0x8b, 0x87, 0xec, 0x01, 0x00, 0x00]),
    (
        0x4F2_C896,
        &[
            0x48, 0x8d, 0x04, 0x80, 0x48, 0xc1, 0xe0, 0x04, 0x48, 0x03, 0x41, 0x08,
        ],
    ),
    (
        0x4F2_EA40,
        &[
            0x89, 0xd0, 0x48, 0x8d, 0x04, 0x80, 0x48, 0xc1, 0xe0, 0x04, 0x48, 0x8b, 0x04, 0x01,
            0xc3,
        ],
    ),
    (0x4F2_DCBD, &[0x49, 0x8b, 0x86, 0xb8, 0x00, 0x00, 0x00]),
    (0x4F2_E67A, &[0x48, 0x8b, 0x83, 0xb8, 0x00, 0x00, 0x00]),
    (0x267_86C9, &[0xff, 0x05, 0xc5, 0x5d, 0x13, 0x05]),
    (
        0x0B4_A348,
        &[0x66, 0xc7, 0x81, 0x9a, 0x00, 0x00, 0x00, 0x01, 0x00],
    ),
    (
        0x0F3_DF05,
        &[0x66, 0xc7, 0x86, 0x9a, 0x00, 0x00, 0x00, 0x04, 0x00],
    ),
    (0x0A1_EEB5, &[0x80, 0x8e, 0x0d, 0x07, 0x00, 0x00, 0x10]),
    (
        0x0A1_EF43,
        &[
            0xc5, 0xfa, 0x10, 0x57, 0x10, 0xc5, 0xea, 0x59, 0x15, 0xf0, 0x9f, 0x12, 0x0a,
        ],
    ),
    (
        0x0A1_EF5D,
        &[0xc5, 0xfa, 0x11, 0x96, 0xb0, 0x07, 0x00, 0x00],
    ),
    // (Where an object comes into the scene for the rays: `mov r11d, [rcx+24h]; cmp r11d, [rcx+20h]`, how many there are and may be.)
    (0x4E9_3C68, &[0x44, 0x8b, 0x59, 0x24, 0x44, 0x3b, 0x59, 0x20]),
];

const SETS: usize = 1024;
const WAYS: usize = 4;
/// The low bits of an entry are the frame, the others say whose it is.
const FRAME_BITS: u32 = 14;
const FRAMES: u64 = (1 << FRAME_BITS) - 1;

/// Who was in the ray-traced scene, and in which frame last. The scan runs on many threads at once, each with objects of its own. If two want the
/// same place, one of them goes unnoted for a frame, which leaves that object to the engine's test.
struct Memory<const PLACES: usize = { SETS * WAYS }>([AtomicU64; PLACES]);

/// One object, in one phase, at one of the calls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Who(u64);

impl Who {
    /// (Addresses have 47 bits and the engine's objects are aligned to 16 bytes.)
    fn new(object: usize, call: usize, phase_bit: u32) -> Self {
        let whose = (object as u64 >> 4) << 7 | (call as u64 & 1) << 6 | u64::from(phase_bit & 63);
        Self(whose << FRAME_BITS)
    }

    /// (Objects lie at even distances in the engine's pools, which one multiplication leaves in heaps. The mixing is MurmurHash3's.)
    fn set(self, sets: usize) -> usize {
        let mut mixed = self.0 ^ self.0 >> 33;
        mixed = mixed.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        mixed ^= mixed >> 33;
        mixed = mixed.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
        (mixed ^ mixed >> 33) as usize % sets
    }
}

fn age(entry: u64, now: u64) -> u64 {
    now.wrapping_sub(entry) & FRAMES
}

impl Memory {
    const fn new() -> Self {
        Self::empty()
    }
}

impl<const PLACES: usize> Memory<PLACES> {
    const fn empty() -> Self {
        Self([const { AtomicU64::new(0) }; PLACES])
    }

    fn places(&self, who: Who) -> &[AtomicU64] {
        &self.0[who.set(PLACES / WAYS) * WAYS..][..WAYS]
    }

    fn was_there(&self, who: Who, now: u64) -> bool {
        self.places(who)
            .iter()
            .map(|place| place.load(Relaxed))
            .any(|entry| entry & !FRAMES == who.0 && age(entry, now) <= MOMENT)
    }

    /// Left for being too small: from then on it is one that never was there.
    fn is_gone(&self, who: Who) {
        for place in self.places(who) {
            let entry = place.load(Relaxed);
            if entry & !FRAMES == who.0 {
                let _ = place.compare_exchange(entry, 0, Relaxed, Relaxed);
            }
        }
    }

    fn is_there(&self, who: Who, now: u64) {
        let new = who.0 | now & FRAMES;
        let mut oldest: Option<(&AtomicU64, u64)> = None;
        for place in self.places(who) {
            let entry = place.load(Relaxed);
            if entry & !FRAMES == who.0 {
                return place.store(new, Relaxed);
            }
            // (An empty place is older than any.)
            let older = |than: u64| than != 0 && (entry == 0 || age(entry, now) > age(than, now));
            if oldest.is_none_or(|(_, than)| older(than)) {
                oldest = Some((place, entry));
            }
        }
        if let Some((place, entry)) = oldest {
            let _ = place.compare_exchange(entry, new, Relaxed, Relaxed);
        }
    }
}

/// What stands still at the edge. (None of this memory is touched while nobody asks for it.)
struct Edge {
    /// Who was in the scene, among those [`NEAR`] the edge.
    there: Memory<{ 8 * SETS * WAYS }>,
    /// Who was kept in it, so that one that is kept for a while counts once.
    kept: Memory,
    /// For each kind how many were kept that the engine would have dropped, and how many went.
    changes: [[AtomicU64; 2]; ALL_KINDS],
}

impl Edge {
    const fn new() -> Self {
        Self {
            there: Memory::empty(),
            kept: Memory::new(),
            changes: [const { [const { AtomicU64::new(0) }; 2] }; ALL_KINDS],
        }
    }

    /// The numbers of the kinds that changed since the last time, which start anew.
    fn changed(&self) -> String {
        let kinds = self.changes.iter().enumerate().filter_map(|(kind, n)| {
            let [kept, went] = [&n[0], &n[1]].map(|n| n.swap(0, Relaxed));
            (kept + went != 0).then(|| format!("kind {kind}: {kept} kept, {went} gone"))
        });
        kinds.collect::<Vec<_>>().join("; ")
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static MEMORY: Memory = Memory::new();
static HELD: AtomicU64 = AtomicU64::new(0);
static EDGE: Edge = Edge::new();

/// Whether what stands still is held as well. (Asked at every call of the test: the answer is kept until the menu sets a variable.)
fn statics_too() -> bool {
    /// The menu's count of its changes, and in the lowest bit the answer. (That count starts at 1.)
    static KNOWN: AtomicU64 = AtomicU64::new(0);
    let changes = live::generation();
    let known = KNOWN.load(Relaxed);
    if known >> 1 == changes {
        return known & 1 != 0;
    }
    let on = super::enabled("LARP_RT_STEADY_STATIC");
    let was = KNOWN.swap(changes << 1 | u64::from(on), Relaxed);
    if (was & 1 != 0) != on {
        tracing::info!(
            "ray tracing: what stands still at the edge of the reflections {} (LARP_RT_STEADY_STATIC)",
            if on { "stays in them too" } else { "is the engine's again" }
        );
    }
    on
}

/// How many objects the scene for the rays has, and may have.
///
/// # Safety
/// The program of this build is mapped at `base`.
unsafe fn scene(base: usize) -> Option<[u32; 2]> {
    // As it was when it was filled last: what stands there now can be the count of a scene that is only half filled.
    if let Some(filled) = super::pt_plants::filled(base) {
        return Some(filled);
    }
    // SAFETY: by contract; the engine makes one scene and keeps it. Two numbers of it, which other threads may write now: they are only looked at.
    unsafe {
        let scene = ((base + SCENE) as *const usize).read_volatile();
        (scene != 0).then(|| [SCENE_HAS, SCENE_MOST].map(|at| ((scene + at) as *const u32).read_volatile()))
    }
}

/// Whether fewer than one in sixteen places are left.
fn nearly_full([has, most]: [u32; 2]) -> bool {
    most != 0 && has > most - most / 16
}

/// Whether there is room for more in the scene than the engine wants in it. Once there was not, not for a while: else all that is held would come and go.
///
/// # Safety
/// As [`scene`].
unsafe fn has_room(base: usize, now: u64) -> bool {
    static UNTIL: AtomicU64 = AtomicU64::new(0);
    let until = UNTIL.load(Relaxed);
    if until > now && until - now <= RESTS {
        return false;
    }
    // SAFETY: by contract.
    let Some(objects) = (unsafe { scene(base) }).filter(|objects| nearly_full(*objects)) else { return true };
    if UNTIL.swap(now + RESTS, Relaxed) == until {
        tracing::warn!("ray tracing: the scene has {} of {} objects, so what stands still at its edge is not held for {RESTS} frames", objects[0], objects[1]);
    }
    false
}

/// Says now and then which kinds were at the edge.
///
/// # Safety
/// As [`scene`].
unsafe fn say(base: usize, now: u64) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    let (turn, said) = (now / SAID_EVERY, SAID.load(Relaxed));
    if turn == said || SAID.compare_exchange(said, turn, Relaxed, Relaxed).is_err() {
        return;
    }
    let changed = EDGE.changed();
    if !changed.is_empty() {
        // SAFETY: by contract.
        let [has, most] = unsafe { scene(base) }.unwrap_or_default();
        tracing::info!("ray tracing: what stands still at the edge of the reflections, in {SAID_EVERY} frames: {changed}; the scene has {has} of {most} objects");
    }
}

/// Whether an object that was there a moment ago may stay, by the engine's angle for its kind.
fn may_stay(radius: f32, distance: f32, angle: f32) -> bool {
    radius > 0.0 && radius.atan2(distance).to_degrees() >= angle * STAY
}

/// How much of the engine's angle for its kind an object fills.
fn share(radius: f32, distance: f32, angle: f32) -> f32 {
    if radius > 0.0 { radius.atan2(distance).to_degrees() / angle } else { 0.0 }
}

type Test = unsafe extern "system" fn(usize, usize, *const f32, i32);

// The test's own arguments do not say who the objects are. The scan's frame does, which starts behind the return address. The phase is in it too, so
// the frame's address goes in the phase's place.

#[unsafe(naked)]
unsafe extern "system" fn from_the_camera(_: usize, _: usize, _: *const f32, _: i32) {
    core::arch::naked_asm!("lea rcx, [rsp + 8]", "jmp {to}", to = sym with_distances)
}

#[unsafe(naked)]
unsafe extern "system" fn through_the_openings(_: usize, _: usize, _: *const f32, _: i32) {
    core::arch::naked_asm!("lea rcx, [rsp + 8]", "jmp {to}", to = sym with_ways)
}

unsafe extern "system" fn with_distances(
    scan: usize,
    batch: usize,
    distances: *const f32,
    groups: i32,
) {
    // SAFETY: the scan's frame, and the engine's own arguments, passed on.
    unsafe { test(0, scan, batch, distances, groups) }
}

unsafe extern "system" fn with_ways(scan: usize, batch: usize, distances: *const f32, groups: i32) {
    // SAFETY: the scan's frame, and the engine's own arguments, passed on.
    unsafe { test(1, scan, batch, distances, groups) }
}

/// # Safety
/// The arguments are those of a call of [`TEST`], in the program [`install`] was given, with the frame of the scan in place of the phase.
unsafe fn test(call: usize, scan: usize, batch: usize, distances: *const f32, groups: i32) {
    let base = BASE.load(Acquire);
    // SAFETY: the function whose calls came here, with its own arguments, and the engine's count of frames.
    unsafe {
        let engines: Test = std::mem::transmute(base + TEST);
        let phase = ((scan + SCAN_PHASE) as *const usize).read();
        let now = u64::from(((base + FRAME) as *const u32).read_volatile());
        let lists = Lists::of(scan, batch, distances, groups);
        let engines = || engines(phase, batch, distances, groups);
        match lists.filter(|_| statics_too() && has_room(base, now)) {
            Some(all) => {
                hold(&MEMORY, call, now, lists, || {
                    hold_static(&EDGE, call, now, &all, engines)
                });
                say(base, now);
            }
            None => hold(&MEMORY, call, now, lists, engines),
        }
    }
}

/// What there is to read of the objects of one call.
#[derive(Clone, Copy)]
struct Lists {
    entries: usize,
    phase_bit: u32,
    angles: *const f32,
    kinds: *const u32,
    radii: *const f32,
    left_out: *mut u64,
    places: *const u32,
    distances: *const f32,
    numbers: *const u32,
    objects: usize,
    /// Where the task's first object is written down, and how far it is from one to the next.
    first: usize,
    apart: usize,
}

impl Lists {
    /// Nothing if any of it is not there: then the engine's test is all there is.
    ///
    /// # Safety
    /// `scan` is the frame of the scan and the others are its arguments for [`TEST`]. What is not zero is what the engine has there.
    unsafe fn of(scan: usize, batch: usize, distances: *const f32, groups: i32) -> Option<Self> {
        let entries = usize::try_from(groups).ok().filter(|groups| *groups > 0)? * 4;
        // SAFETY: by contract.
        unsafe {
            let at = |of: usize, field: usize| {
                let there = of != 0;
                there
                    .then(|| ((of + field) as *const usize).read())
                    .filter(|to| *to != 0)
            };
            let (phase, given, task) = (
                at(scan, SCAN_PHASE)?,
                at(scan, SCAN_GIVEN)?,
                at(scan, SCAN_TASK)?,
            );
            let container = at(task, CONTAINER)?;
            let (objects, apart) = if ((container + CONTAINER_FORM) as *const u8).read() & 1 != 0 {
                (at(container, CONTAINER_OBJECTS)?, size_of::<usize>())
            } else {
                (at(container, CONTAINER_ENTRIES)?, ENTRY)
            };
            Some(Self {
                entries,
                phase_bit: u32::from(((phase + PHASE_BIT) as *const u8).read()) & 63,
                angles: (phase + PHASE_ANGLES) as *const f32,
                kinds: at(batch, KIND_BITS)? as *const u32,
                radii: at(batch, RADII)? as *const f32,
                left_out: at(batch, LEFT_OUT)? as *mut u64,
                places: at(batch, PLACES)? as *const u32,
                distances: (!distances.is_null()).then_some(distances)?,
                numbers: at(given, NUMBERS)? as *const u32,
                objects: ((task + OBJECTS) as *const u32).read() as usize,
                first: objects + ((task + FIRST) as *const u32).read() as usize * apart,
                apart,
            })
        }
    }

    /// Whether the phase does without this one. Behind a batch's last object, up to a whole group, are entries that every phase leaves out, and nothing
    /// else is written there.
    ///
    /// # Safety
    /// As for [`Self::of`], and `i` is one of the entries.
    unsafe fn is_out(&self, i: usize) -> bool {
        // SAFETY: by contract.
        unsafe { self.left_out.add(i).read() & 1 << self.phase_bit != 0 }
    }

    /// The kind of any of them, as the engine's test has it: the highest bit.
    ///
    /// # Safety
    /// `i` is one of the entries.
    unsafe fn kind(&self, i: usize) -> Option<usize> {
        // SAFETY: by contract.
        let kinds = unsafe { self.kinds.add(i).read() } & KIND_MASK;
        Some((kinds.checked_ilog2()? - KIND_BIT) as usize)
    }

    /// The kind of a car or a person that the phase has, and who it is.
    ///
    /// # Safety
    /// As for [`Self::is_out`].
    unsafe fn ours(&self, i: usize, call: usize) -> Option<(usize, Who)> {
        // SAFETY: by contract. An entry that is not left out has its number and its place in the container. The object itself is not looked at.
        unsafe {
            if self.is_out(i) {
                return None;
            }
            let kind = Some(self.kind(i)?).filter(|kind| KINDS.contains(kind))?;
            Some((kind, self.who(i, call)?))
        }
    }

    /// Which entry of the given batch this one is. (No batch has more than its task.)
    ///
    /// # Safety
    /// As for [`Self::is_out`], and it is not left out.
    unsafe fn place(&self, i: usize) -> Option<usize> {
        // SAFETY: by contract.
        let place = unsafe { self.places.add(i).read() } as usize;
        (place < self.objects).then_some(place)
    }

    /// Who this one is.
    ///
    /// # Safety
    /// As for [`Self::place`].
    unsafe fn who(&self, i: usize, call: usize) -> Option<Who> {
        // SAFETY: by contract.
        unsafe {
            let number = self.numbers.add(self.place(i)?).read() as usize;
            if number >= self.objects {
                return None;
            }
            let object = ((self.first + number * self.apart) as *const usize).read();
            (object != 0).then(|| Who::new(object, call, self.phase_bit))
        }
    }

    /// The kind of something else that the phase has, and how much of the engine's angle it fills.
    ///
    /// # Safety
    /// As for [`Self::is_out`].
    unsafe fn stands_still(&self, i: usize) -> Option<(usize, f32)> {
        // SAFETY: by contract; what the engine's test reads of it.
        unsafe {
            if self.is_out(i) {
                return None;
            }
            let kind = Some(self.kind(i)?).filter(|kind| !KINDS.contains(kind))?;
            let distance = self.distances.add(self.place(i)?).read();
            Some((
                kind,
                share(
                    self.radii.add(i).read(),
                    distance,
                    self.angles.add(kind).read(),
                ),
            ))
        }
    }

    /// Whether this one, of this kind, is large enough to stay.
    ///
    /// # Safety
    /// As for [`Self::is_out`], and it is not left out.
    unsafe fn may_stay(&self, i: usize, kind: usize) -> bool {
        // SAFETY: by contract; what the engine's test reads of it.
        unsafe {
            let distance = self
                .distances
                .add(self.places.add(i).read() as usize)
                .read();
            may_stay(
                self.radii.add(i).read(),
                distance,
                self.angles.add(kind).read(),
            )
        }
    }
}

/// The engine's test, and then those back in that may stay.
///
/// # Safety
/// `lists` are those `engines` tests, and the calling thread's own.
unsafe fn hold(
    memory: &Memory,
    call: usize,
    now: u64,
    lists: Option<Lists>,
    engines: impl FnOnce(),
) {
    /// More at the edge in one batch than this are left to the engine.
    const MOST: usize = 64;
    let Some(lists) = lists else { return engines() };
    // SAFETY: by contract, and each `i` is one of the entries.
    unsafe {
        let (mut stay, mut n) = ([0usize; MOST], 0);
        for i in 0..lists.entries {
            let Some((kind, who)) = lists.ours(i, call) else {
                continue;
            };
            if !lists.may_stay(i, kind) {
                memory.is_gone(who);
            } else if n < MOST && memory.was_there(who, now) {
                stay[n] = i;
                n += 1;
            }
        }
        engines();
        for &i in &stay[..n] {
            if lists.is_out(i) {
                let place = lists.left_out.add(i);
                place.write(place.read() & !(1 << lists.phase_bit));
                let held = HELD.fetch_add(1, Relaxed) + 1;
                if held.is_power_of_two() {
                    tracing::info!(
                        held,
                        "ray tracing: an object at the edge of the reflections stays in them"
                    );
                }
            }
        }
        for i in 0..lists.entries {
            if let Some((_, who)) = lists.ours(i, call) {
                memory.is_there(who, now);
            }
        }
    }
}

/// The engine's test, and then back in what stands still and may stay. A batch may have many of those at the edge, so each has a bit here.
///
/// # Safety
/// As for [`hold`].
unsafe fn hold_static(edge: &Edge, call: usize, now: u64, lists: &Lists, engines: impl FnOnce()) {
    /// More than a batch has. What is behind is left to the engine.
    const MOST: usize = 1024;
    let entries = lists.entries.min(MOST);
    let (mut near, mut stay) = ([0u64; MOST / 64], [0u64; MOST / 64]);
    let mut kinds = [0u8; MOST];
    // SAFETY: by contract, and each `i` is one of the entries.
    unsafe {
        for i in 0..entries {
            let Some((kind, share)) = lists.stands_still(i).filter(|(_, share)| *share <= NEAR) else {
                continue;
            };
            let Some(who) = lists.who(i, call) else {
                continue;
            };
            let was_there = edge.there.was_there(who, now);
            if share >= STAY_STATIC {
                near[i / 64] |= 1 << (i % 64);
                stay[i / 64] |= u64::from(was_there) << (i % 64);
                kinds[i] = kind as u8;
            } else if was_there {
                edge.there.is_gone(who);
                edge.changes[kind][1].fetch_add(1, Relaxed);
            }
        }
        engines();
        for (word, &bits) in near.iter().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                let i = word * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let out = lists.is_out(i);
                if out && stay[word] >> (i % 64) & 1 == 0 {
                    continue;
                }
                let Some(who) = lists.who(i, call) else {
                    continue;
                };
                if out {
                    let place = lists.left_out.add(i);
                    place.write(place.read() & !(1 << lists.phase_bit));
                    if !edge.kept.was_there(who, now) {
                        edge.changes[usize::from(kinds[i])][0].fetch_add(1, Relaxed);
                    }
                    edge.kept.is_there(who, now);
                }
                edge.there.is_there(who, now);
            }
        }
    }
}

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(hash: &str, base: usize) {
    if hash != image::BUILD || !super::enabled("LARP_RT_STEADY_OBJECTS") {
        return;
    }
    let calls = CALLS.iter().map(|(rva, code)| (*rva, &code[..]));
    if let Some((rva, _)) = GUARDS
        .iter()
        .copied()
        .chain(calls)
        .find(|(rva, code)| !image::matches(base, *rva, code))
    {
        tracing::warn!(
            "ray tracing: objects at the edge of the reflections come and go, other code at title+{rva:#x}"
        );
        return;
    }
    BASE.store(base, Release);
    let ours = [
        from_the_camera as *const () as usize,
        through_the_openings as *const () as usize,
    ];
    for ((rva, code), ours) in CALLS.iter().zip(ours) {
        // SAFETY: by contract; both take what the function they stand in for takes, and either works without the other.
        if let Err(why) = unsafe { larp_loader::call_site(base + rva, code, ours) } {
            tracing::warn!(
                "ray tracing: objects at the edge of the reflections come and go, title+{rva:#x}: {why}"
            );
            return;
        }
    }
    tracing::info!("ray tracing: objects at the edge of the reflections stay in them");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_a_moment_ago_and_no_longer() {
        let (memory, who) = (Memory::new(), Who::new(0x1_4000_1230, 0, 5));
        assert!(!memory.was_there(who, 0));
        memory.is_there(who, 100);
        assert!(memory.was_there(who, 100) && memory.was_there(who, 100 + MOMENT));
        assert!(!memory.was_there(who, 101 + MOMENT));
        // Noted again, it is there again, and the frame's count may run over.
        memory.is_there(who, FRAMES);
        assert!(memory.was_there(who, FRAMES + 1 + 3));
        assert!(!memory.was_there(who, FRAMES + 1 + MOMENT));
        // Gone is gone, however short ago it was there.
        memory.is_there(who, 200);
        memory.is_gone(who);
        assert!(!memory.was_there(who, 200));
    }

    #[test]
    fn others_are_others() {
        let memory = Memory::new();
        let who = Who::new(0x7FFF_FFFF_FFF0, 0, 5);
        memory.is_there(who, 7);
        for other in [
            Who::new(0x7FFF_FFFF_FFE0, 0, 5),
            Who::new(0x7FFF_FFFF_FFF0, 1, 5),
            Who::new(0x7FFF_FFFF_FFF0, 0, 6),
            Who::new(0x3FFF_FFFF_FFF0, 0, 5),
        ] {
            assert_ne!(other, who);
            assert!(!memory.was_there(other, 7));
        }
        assert!(memory.was_there(who, 7));
    }

    /// As many cars and people as the engine can have at once, and then as many others, all find a place, but for a few: however far apart the
    /// engine's pools have them.
    #[test]
    fn there_is_room() {
        for apart in [0x10, 0x800, 0x1230, 0x1FF0, 0x2B40, 0x3000, 0x8000] {
            let memory = Memory::new();
            for (from, now) in [(0x2_0000_0000, 50), (0x3_0000_0000, 60)] {
                let all: Vec<_> = (0..512).map(|i| Who::new(from + i * apart, 0, 9)).collect();
                all.iter().for_each(|who| memory.is_there(*who, now));
                let there = all.iter().filter(|who| memory.was_there(**who, now));
                let there = there.count();
                assert!(there >= 508, "{there}, {apart:#x} apart");
            }
        }
    }

    #[test]
    fn stays_down_to_its_share_of_the_angle() {
        // Three degrees, a car of 2.3 m: the engine drops it at 43.9 m, and here it goes at 51.7 m.
        let at = |distance| may_stay(2.3, distance, 3.0);
        assert!(at(43.0) && at(44.5) && at(51.5));
        assert!(!at(52.0) && !at(400.0));
        assert!(!may_stay(0.0, 1.0, 3.0) && !may_stay(f32::NAN, 1.0, 3.0));
        assert!(!may_stay(2.3, f32::NAN, 3.0));
    }

    /// Memory of the engine's kind: zeros, and as aligned as it needs them.
    #[derive(Clone, Copy)]
    #[repr(align(64))]
    struct Line(#[expect(dead_code, reason = "read and written by address")] [u8; 64]);

    struct Block(Vec<Line>);

    impl Block {
        fn new(bytes: usize) -> Self {
            Self(vec![Line([0; 64]); bytes.div_ceil(64)])
        }

        fn at(&self) -> usize {
            self.0.as_ptr() as usize
        }

        fn set<T: Copy>(&mut self, at: usize, to: T) {
            assert!(at + size_of::<T>() <= self.0.len() * 64);
            // SAFETY: inside, as just asked.
            unsafe {
                self.0
                    .as_mut_ptr()
                    .cast::<u8>()
                    .add(at)
                    .cast::<T>()
                    .write_unaligned(to)
            }
        }

        fn get<T: Copy>(&self, at: usize) -> T {
            assert!(at + size_of::<T>() <= self.0.len() * 64);
            // SAFETY: inside, as just asked.
            unsafe {
                self.0
                    .as_ptr()
                    .cast::<u8>()
                    .add(at)
                    .cast::<T>()
                    .read_unaligned()
            }
        }
    }

    /// A batch with all its lists, for so many objects.
    struct Batch {
        head: Block,
        lists: Vec<Block>,
    }

    impl Batch {
        fn new(objects: usize) -> Self {
            let mut batch = Self {
                head: Block::new(0xD0),
                lists: Vec::new(),
            };
            for field in (0x08..=0xC0).step_by(8) {
                batch.lists.push(Block::new(objects * 8));
                batch.head.set(field, batch.lists.last().unwrap().at());
            }
            batch
        }

        fn list(&mut self, field: usize) -> &mut Block {
            &mut self.lists[field / 8 - 1]
        }
    }

    /// One call of the test as the scan makes it: four groups, the last with two objects and nothing behind them.
    struct Call {
        scan: Block,
        task: Block,
        container: Block,
        objects: Block,
        phase: Block,
        given: Batch,
        batch: Batch,
    }

    impl Call {
        const BIT: u8 = 40;
        const FIRST: usize = 8;
        const OBJECTS: usize = 14;
        const GROUPS: i32 = 4;

        fn object(number: usize) -> usize {
            0x2_0000_0000 + number * 0x1230
        }

        /// (All cars, but for a house, and each large enough. The batch has them the other way round than the one it was packed from, and that has them
        /// in another order than the container.)
        fn new(listed: bool) -> Self {
            let apart = if listed { 8 } else { ENTRY };
            let mut call = Self {
                scan: Block::new(0x1340),
                task: Block::new(0x290),
                container: Block::new(0x100),
                objects: Block::new((Self::FIRST + Self::OBJECTS) * apart),
                phase: Block::new(0xB50),
                given: Batch::new(16),
                batch: Batch::new(16),
            };
            for number in 0..Self::OBJECTS {
                call.objects
                    .set((Self::FIRST + number) * apart, Self::object(number));
            }
            call.container.set(CONTAINER_FORM, u16::from(listed));
            let objects = call.objects.at();
            call.container.set(
                if listed {
                    CONTAINER_OBJECTS
                } else {
                    CONTAINER_ENTRIES
                },
                objects,
            );
            call.task.set(CONTAINER, call.container.at());
            call.task.set(OBJECTS, Self::OBJECTS as u32);
            call.task.set(FIRST, Self::FIRST as u32);
            call.phase.set(PHASE_BIT, Self::BIT);
            (0..15).for_each(|kind| call.phase.set(PHASE_ANGLES + 4 * kind, 2.0f32));
            call.scan.set(SCAN_GIVEN, call.given.head.at());
            call.scan.set(SCAN_TASK, call.task.at());
            call.scan.set(SCAN_PHASE, call.phase.at());
            // As the engine has it where nothing has a level of detail, which is where people and cars are.
            [0x08, 0x10, 0x18]
                .into_iter()
                .for_each(|field| call.batch.head.set(field, 0usize));
            for i in 0..16 {
                let there = i < Self::OBJECTS;
                let place = if there { Self::place(i) } else { 0 };
                call.batch.list(KIND_BITS).set(
                    4 * i,
                    1u32 << (KIND_BIT + if i == 3 { 0 } else { 4 }) | 0x123,
                );
                call.batch.list(RADII).set(4 * i, 2.3f32);
                call.batch
                    .list(PLACES)
                    .set(4 * i, if there { place as u32 } else { u32::MAX });
                call.batch
                    .list(LEFT_OUT)
                    .set(8 * i, if there { 1 } else { u64::MAX });
                if there {
                    call.given
                        .list(NUMBERS)
                        .set(4 * place, Self::number(place) as u32);
                }
            }
            call
        }

        fn place(i: usize) -> usize {
            Self::OBJECTS - 1 - i
        }

        fn number(place: usize) -> usize {
            (place + 5) % Self::OBJECTS
        }

        fn lists(&self, distances: &[f32; 16], groups: i32) -> Option<Lists> {
            // SAFETY: all of it is this call's.
            unsafe {
                Lists::of(
                    self.scan.at(),
                    self.batch.head.at(),
                    distances.as_ptr(),
                    groups,
                )
            }
        }
    }

    #[test]
    fn who_an_entry_is_comes_from_the_container() {
        let near = [1.0; 16];
        for listed in [true, false] {
            let made = Call::new(listed);
            let lists = made.lists(&near, Call::GROUPS).unwrap();
            for i in 0..16 {
                // SAFETY: one of the entries.
                let ours = unsafe { lists.ours(i, 1) };
                let object = Call::object(Call::number(if i < 14 { Call::place(i) } else { 0 }));
                let car = (4, Who::new(object, 1, Call::BIT.into()));
                assert_eq!(ours, (i < 14 && i != 3).then_some(car), "{i}, {listed}");
            }
        }
    }

    /// What crashed v0.8.2-rc1: no list at 0x08 of a batch. It is not needed.
    #[test]
    fn a_container_without_levels_of_detail_is_like_any_other() {
        let (memory, mut made) = (Memory::new(), Call::new(true));
        assert_eq!(made.batch.head.get::<usize>(0x08), 0);
        // Two degrees, and 2.3 m: the engine drops these at 65.9 m, and here they go at 77.5 m.
        let mut frame = |now, distance: f32| {
            // (The lists have its address, and it must be there as long as they are.)
            let distances = [distance; 16];
            let lists = made.lists(&distances, Call::GROUPS);
            assert!(lists.is_some());
            let left_out = made.batch.head.get::<usize>(LEFT_OUT) as *mut u64;
            let engines = || {
                for i in 0..Call::OBJECTS {
                    let small = distance > 65.9;
                    // SAFETY: the call's own list.
                    unsafe { *left_out.add(i) |= u64::from(small) << Call::BIT };
                }
            };
            // SAFETY: the call's own lists.
            unsafe { hold(&memory, 0, now, lists, engines) };
            let list = made.batch.list(LEFT_OUT);
            let there = (0..16)
                .filter(|i| list.get::<u64>(8 * i) & 1 << Call::BIT == 0)
                .count();
            (0..Call::OBJECTS).for_each(|i| list.set(8 * i, 1u64));
            there
        };
        // (The house is not held here: that is `hold_static`.)
        assert_eq!(
            [
                frame(1, 65.0),
                frame(2, 67.0),
                frame(3, 65.0),
                frame(4, 77.0)
            ],
            [14, 13, 14, 13]
        );
        assert_eq!(
            [
                frame(5, 78.0),
                frame(6, 67.0),
                frame(7, 65.0),
                frame(8, 67.0)
            ],
            [0, 0, 14, 13]
        );
    }

    #[test]
    fn a_house_is_held_and_counted_once() {
        let (edge, mut made) = (Box::new(Edge::new()), Call::new(true));
        // Two degrees, and 2.3 m: the engine drops it at 65.9 m, and here it goes at 71.6 m. The cars are not looked at.
        let mut frame = |now, distance: f32| {
            let distances = [distance; 16];
            let lists = made.lists(&distances, Call::GROUPS).unwrap();
            let left_out = made.batch.head.get::<usize>(LEFT_OUT) as *mut u64;
            let engines = || {
                for i in 0..Call::OBJECTS {
                    let small = distance > 65.9;
                    // SAFETY: the call's own list.
                    unsafe { *left_out.add(i) |= u64::from(small) << Call::BIT };
                }
            };
            // SAFETY: the call's own lists.
            unsafe { hold_static(&edge, 0, now, &lists, engines) };
            let list = made.batch.list(LEFT_OUT);
            let there: Vec<_> = (0..16)
                .filter(|i| list.get::<u64>(8 * i) & 1 << Call::BIT == 0)
                .collect();
            (0..Call::OBJECTS).for_each(|i| list.set(8 * i, 1u64));
            there
        };
        // (The house is the fourth.)
        let all: Vec<usize> = (0..Call::OBJECTS).collect();
        assert_eq!([frame(1, 65.0), frame(2, 67.0), frame(3, 71.0)], [all.clone(), vec![3], vec![3]]);
        assert_eq!(edge.changed(), "kind 0: 1 kept, 0 gone");
        // Clearly too small: it goes, and needs the whole angle to come back.
        let none: Vec<usize> = Vec::new();
        assert_eq!([frame(4, 72.0), frame(5, 67.0)], [none.clone(), none.clone()]);
        assert_eq!(edge.changed(), "kind 0: 0 kept, 1 gone");
        assert_eq!([frame(6, 65.0), frame(7, 67.0)], [all.clone(), vec![3]]);
        // One that is far above the number is nobody at the edge.
        assert_eq!([frame(100, 40.0), frame(101, 67.0)], [all, none]);
        assert_eq!(edge.changed(), "");
    }

    #[test]
    fn a_share_of_the_angle_and_a_scene_that_is_nearly_full() {
        assert!((share(2.3, 65.86, 2.0) - 1.0).abs() < 1e-3);
        assert_eq!([share(0.0, 1.0, 2.0), share(f32::NAN, 1.0, 2.0)], [0.0; 2]);
        assert!(share(2.3, 65.86, 0.0) > NEAR);
        let full = [[0, 0], [15_000, 16_000], [15_001, 16_000], [16_001, 16_000]].map(nearly_full);
        assert_eq!(full, [false, false, true, true]);
    }

    /// Whatever is not there, the engine's test is made, once, and nothing else is touched.
    #[test]
    fn with_anything_missing_the_engines_test_is_all_there_is() {
        let alone = |lists: Option<Lists>, what: &str| {
            assert!(lists.is_none(), "{what}");
            let mut tests = 0;
            // SAFETY: no lists.
            unsafe { hold(&Memory::new(), 0, 1, lists, || tests += 1) };
            assert_eq!(tests, 1, "{what}");
        };
        let near = [1.0; 16];
        for listed in [true, false] {
            let made = Call::new(listed);
            assert!(made.lists(&near, Call::GROUPS).is_some());
            alone(made.lists(&near, 0), "no group");
            alone(made.lists(&near, -1), "less than no group");
            // SAFETY: all of it is this call's, and what is null is null.
            unsafe {
                alone(
                    Lists::of(made.scan.at(), made.batch.head.at(), std::ptr::null(), 4),
                    "no distances",
                );
                alone(Lists::of(made.scan.at(), 0, near.as_ptr(), 4), "no batch");
            }
            for field in [SCAN_PHASE, SCAN_GIVEN, SCAN_TASK] {
                let mut made = Call::new(listed);
                made.scan.set(field, 0usize);
                alone(made.lists(&near, Call::GROUPS), "the frame");
            }
            for field in [KIND_BITS, RADII, LEFT_OUT, PLACES] {
                let mut made = Call::new(listed);
                made.batch.head.set(field, 0usize);
                alone(made.lists(&near, Call::GROUPS), "a list of the batch");
            }
            let mut made = Call::new(listed);
            made.given.head.set(NUMBERS, 0usize);
            alone(made.lists(&near, Call::GROUPS), "the numbers");
            let mut made = Call::new(listed);
            made.task.set(CONTAINER, 0usize);
            alone(made.lists(&near, Call::GROUPS), "the container");
            let mut made = Call::new(listed);
            made.container.set(
                if listed {
                    CONTAINER_OBJECTS
                } else {
                    CONTAINER_ENTRIES
                },
                0usize,
            );
            alone(made.lists(&near, Call::GROUPS), "the container's objects");
            // And what no batch can have is nobody, which the engine's test alone decides.
            let mut made = Call::new(listed);
            made.batch.list(PLACES).set(0, Call::OBJECTS as u32);
            made.given.list(NUMBERS).set(4 * Call::place(1), u32::MAX);
            let lists = made.lists(&near, Call::GROUPS).unwrap();
            // SAFETY: one of the entries.
            let ours = |i| unsafe { lists.ours(i, 0) }.is_some();
            assert_eq!([0, 1, 2].map(ours), [false, false, true]);
        }
    }

    unsafe extern "system" fn atan2(y: f32, x: f32) -> f32 {
        y.atan2(x)
    }

    unsafe extern "system" fn memset(to: *mut u8, with: i32, bytes: usize) -> *mut u8 {
        // SAFETY: the engine's own.
        unsafe { to.write_bytes(with as u8, bytes) };
        to
    }

    /// The ways through the openings, in the test's image: as far as [`WAY`] says, for each object of the given batch.
    unsafe extern "system" fn ways(to: *mut f32, _: usize, _: i32, _: usize, _: u64) {
        let way = f32::from_bits(WAY.load(Relaxed));
        // SAFETY: the scan's own list, which has room for 512.
        (0..8).for_each(|i| unsafe { to.add(i).write(way) });
    }

    static WAY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    /// A container of the engine's with a car, a person and a house in it, and what the engine needs to go through it for the ray-traced scene.
    struct World {
        base: usize,
        view: Block,
        phase: Block,
        camera: Block,
        task: Block,
        container: Block,
        lists: Vec<Block>,
        entries: Block,
        /// Whether the engine packs the batch without the list of parents.
        no_parents: bool,
    }

    /// The forms a container has.
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Form {
        Lists,
        ListsWithParents,
        Entries,
    }

    impl World {
        const BIT: u8 = 40;
        const FIRST: usize = 4;
        /// Where the three are in the container, from its fifth object on. (Between them are others, too far away for anything.)
        const CAR: usize = 1;
        const PERSON: usize = 4;
        const HOUSE: usize = 6;
        const OBJECTS: usize = 7;

        fn new(base: usize, form: Form, flags: u64) -> Self {
            let room = Self::FIRST + 8;
            let mut world = Self {
                base,
                view: Block::new(0x29000),
                phase: Block::new(0xB50),
                camera: Block::new(0xB50),
                task: Block::new(0x290),
                container: Block::new(0x100),
                lists: Vec::new(),
                entries: Block::new(room * ENTRY),
                no_parents: false,
            };
            // The scales of the distances, and what is too near and too far for all.
            (0x28554..0x28680)
                .step_by(4)
                .for_each(|at| world.view.set(at, 1.0f32));
            world.view.set(0x2859C, 0.0f32);
            world.view.set(0x285A0, 5000.0f32);
            // Only the ray-traced scene's phase has the size test on. It is a ball around the camera.
            world.phase.set(0x708, flags | 0x10 << 40 | 1 << 1);
            world.phase.set(0x5B0, [5000.0f32; 4]);
            world.phase.set(PHASE_BIT, Self::BIT);
            // (All kinds, and all sorts.)
            world.phase.set(0x720, 0x7FFFu16);
            world.phase.set(0x726, 0xFFu8);
            (0..15).for_each(|kind| {
                world
                    .phase
                    .set(PHASE_ANGLES + 4 * kind, 1.5 + 0.5 * kind as f32)
            });
            world.task.set(0, world.view.at());
            world.task.set(0x10, world.phase.at());
            world.task.set(0x1D0, 1u32);
            world.task.set(0x1D8, world.camera.at());
            world.task.set(CONTAINER, world.container.at());
            world.task.set(OBJECTS, Self::OBJECTS as u32);
            world.task.set(FIRST, Self::FIRST as u32);
            world
                .container
                .set(CONTAINER_FORM, u16::from(form != Form::Entries));
            world.container.set(CONTAINER_ENTRIES, world.entries.at());
            if form != Form::Entries {
                for field in (0..=0x88).step_by(8) {
                    world.lists.push(Block::new(room * 8));
                    if form == Form::ListsWithParents || ![0x08, 0x10, 0x18].contains(&field) {
                        world
                            .container
                            .set(CONTAINER_OBJECTS + field, world.lists.last().unwrap().at());
                    }
                }
            }
            world
        }

        fn object(number: usize) -> usize {
            0x1_2340_0000 + number * 0x1230
        }

        /// One object, as the engine writes it down when it comes into the container (title+0x68c00).
        fn put(&mut self, number: usize, kind: usize, distance: f32) {
            let i = Self::FIRST + number;
            // How far it is seen, with its type and sort; and its kind, with where it may be seen and that it is.
            let (object, reach) = (Self::object(number), 4000u32 | 0xFF << 23 | 4 << 16);
            let kinds = 1u32 << (KIND_BIT + kind as u32) | 0xFFF | 3 << 30;
            let entry = i * ENTRY;
            self.entries.set(entry, object);
            self.entries.set(entry + 0x18, reach);
            self.entries.set(entry + 0x1C, kinds);
            self.entries.set(entry + 0x20, [distance, 0.0, 0.0, 0.0f32]);
            self.entries.set(entry + 0x30, [1.0, 1.0, 1.0, 2.3f32]);
            if !self.lists.is_empty() {
                self.lists[0].set(8 * i, object);
                self.lists[0x20 / 8].set(4 * i, reach);
                self.lists[0x28 / 8].set(4 * i, kinds);
                self.lists[0x38 / 8].set(4 * i, distance);
                [0x50, 0x58, 0x60]
                    .into_iter()
                    .for_each(|field| self.lists[field / 8].set(4 * i, 1.0f32));
                self.lists[RADII / 8].set(4 * i, 2.3f32);
            }
        }

        /// The engine gathers the container's objects and scans them, by its own code. Which of the three the ray-traced scene has.
        fn run(&mut self) -> [bool; 3] {
            type Gather = unsafe extern "system" fn(usize, usize, usize, *mut i32);
            type Scan = unsafe extern "system" fn(usize, usize, usize, i32, usize, u32);
            // SAFETY: the test's own image.
            let (gather, scan) = unsafe {
                (
                    std::mem::transmute::<usize, Gather>(self.base + 0x4F2_EA90),
                    std::mem::transmute::<usize, Scan>(self.base + 0x9_6F50),
                )
            };
            let (mut given, packed) = (Batch::new(16), Batch::new(16));
            let room = Block::new(0x4000);
            self.task.set(0x200, room.at());
            self.task.set(0x208, 0x4000usize);
            let mut n = Self::OBJECTS as i32;
            // SAFETY: all of it is this world's, with room for more than there is.
            unsafe {
                gather(self.task.at(), given.head.at(), self.container.at(), &mut n);
                assert!((3..=7).contains(&n), "{n} are near enough");
                scan(
                    self.task.at(),
                    packed.head.at(),
                    given.head.at(),
                    n,
                    self.phase.at(),
                    0,
                );
            }
            self.no_parents = packed.head.get::<usize>(0x08) == 0;
            [Self::CAR, Self::PERSON, Self::HOUSE].map(|number| {
                let at = (0..n as usize)
                    .find(|i| given.list(NUMBERS).get::<u32>(4 * i) == number as u32);
                let bits = given
                    .list(LEFT_OUT)
                    .get::<u64>(8 * at.expect("it was gathered"));
                bits & 1 << Self::BIT == 0
            })
        }
    }

    /// The engine's own gathering, scan and test, with a car, a person and a house that stand where their angle is just the number, and a camera that sways by
    /// two percent each way: the engine drops them and takes them back with every sway, and here they stay. In v0.8.2-rc1 this crashed, and where it
    /// did not, it held nobody: the lists of a batch are only what they are if the engine itself makes them.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn a_swaying_camera_drops_nothing() {
        const ATAN2: usize = 0x679_4620;
        const MEMSET: usize = 0x679_4368;
        const WAYS: usize = 0x4F1_8370;
        let base = super::super::program_tests::lay_out().base;
        // SAFETY: the test's own image. Its imports are not filled in, and the ways are not what is tested.
        unsafe {
            ((base + ATAN2) as *mut usize).write(atan2 as *const () as usize);
            ((base + MEMSET) as *mut usize).write(memset as *const () as usize);
            ((base + WAYS) as *mut [u8; 2]).write([0x48, 0xB8]);
            ((base + WAYS + 2) as *mut usize).write_unaligned(ways as *const () as usize);
            ((base + WAYS + 10) as *mut [u8; 2]).write([0xFF, 0xE0]);
        }
        // SAFETY: the test's own image.
        let turn = || unsafe {
            let frame = (base + FRAME) as *mut u32;
            frame.write(frame.read() + 1);
        };
        // How far away what has this share of its kind's angle is.
        let away =
            |kind: usize, share: f32| 2.3 / ((1.5 + 0.5 * kind as f32) * share).to_radians().tan();
        let frames = |world: &mut World, shares: &[f32]| -> Vec<[bool; 3]> {
            let one = |share: &f32| {
                turn();
                (0..World::OBJECTS).for_each(|number| world.put(number, 0, 100_000.0));
                world.put(World::CAR, 4, away(4, *share));
                world.put(World::PERSON, 1, away(1, *share));
                world.put(World::HOUSE, 0, away(0, *share));
                world.run()
            };
            shares.iter().map(one).collect()
        };
        const ALL: [bool; 3] = [true; 3];
        const MOVING: [bool; 3] = [true, true, false];
        const NONE: [bool; 3] = [false; 3];
        let worlds = || {
            // (The two ways the engine packs a batch for such a phase.)
            let flags = [1 << 18, 1 << 40 | 1 << 18];
            let forms = [Form::Lists, Form::ListsWithParents, Form::Entries];
            forms
                .into_iter()
                .flat_map(move |form| flags.map(|flags| (form, flags)))
        };
        let sway = [1.02, 1.01, 0.99, 0.98, 0.99, 1.01, 1.02, 0.98, 1.02];
        let comes_and_goes = [ALL, ALL, NONE, NONE, NONE, ALL, ALL, NONE, ALL];
        let run_engines = |when: &str| {
            for (form, flags) in worlds() {
                let world = &mut World::new(base, form, flags);
                assert_eq!(
                    frames(world, &sway),
                    comes_and_goes,
                    "{when}, {form:?}, {flags:#x}"
                );
                assert_eq!(
                    world.no_parents,
                    form == Form::Lists,
                    "{form:?}, {flags:#x}"
                );
            }
        };
        run_engines("the engine alone");
        // SAFETY: nothing of the image runs.
        unsafe { install("another build", base) };
        run_engines("another build");
        // SAFETY: the same.
        unsafe { install(image::BUILD, base) };
        for (form, flags) in worlds() {
            let held = HELD.load(Relaxed);
            (0..=MOMENT).for_each(|_| turn());
            let world = &mut World::new(base, form, flags);
            assert_eq!(frames(world, &sway), [ALL; 9], "{form:?}, {flags:#x}");
            // (Counts the car and the person. The house has a count of its own.)
            assert_eq!(HELD.load(Relaxed), held + 8);

            // They go when they are clearly too small, the house first, and then need the whole angle to come back.
            let farther = [0.9, 0.86, 0.84, 0.86, 0.84, 0.99, 1.01, 0.99];
            let gone = [MOVING, MOVING, NONE, NONE, NONE, NONE, ALL, ALL];
            assert_eq!(frames(world, &farther), gone, "{form:?}, {flags:#x}");

            // One the engine has not let in never comes in by this.
            (0..=MOMENT).for_each(|_| turn());
            assert_eq!(
                frames(world, &[0.99, 0.95, 0.9]),
                [NONE; 3],
                "{form:?}, {flags:#x}"
            );

            // The way through the openings of an interior has a call of its own, and a memory of its own: near, then so far that a person is two percent
            // too small (which is large enough for a house, and much too small for a car), then too far for all, and back.
            world.task.set(0x250, 1.0f32);
            let edge = away(1, 0.98);
            let (held_there, alone) = ([false, true, true], [false, false, true]);
            for (way, there) in [
                (20.0, ALL),
                (edge, held_there),
                (400.0, NONE),
                (edge, alone),
            ] {
                WAY.store(way.to_bits(), Relaxed);
                assert_eq!(
                    frames(world, &[1.5]),
                    [there],
                    "{form:?}, {flags:#x}, a way of {way}"
                );
            }
        }
    }
}
