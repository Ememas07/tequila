//! Faults of the engine's that are put right as they happen, by the handler of crashes (`larp_loader`): nothing of its code is changed for them,
//! but for two small ones at the end of [`install`]. Each is on unless its variable turns it off, as in Tequila (`apps/larp/src/run.rs`).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::{Acquire, Relaxed}};

fn off(name: &str) -> bool {
    is_off(std::env::var(name).ok().as_deref())
}

fn is_off(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "0")
}

pub(super) fn install(base: usize) {
    let build = crate::title::BUILD;
    // A mission's script that reads past what a parachute has.
    // (It takes one call of one mission, by its program, its place in it and its arguments.)
    if off("LARP_PARACHUTE_GUARD") {
        tracing::info!("the parachute mission's guard: off (LARP_PARACHUTE_GUARD=0)");
    } else {
        let on = larp_loader::enable_parachute_guard(build, base);
        tracing::info!("the parachute mission's guard: {}", if on { "on" } else { "not for this program" });
    }
    // A script that asks a field of no object. (A call on one: `larp_loader::answer_gone_objects`, from `start.rs`.)
    if off("LARP_SCRIPT_GUARD") {
        tracing::info!("a script's field of no object: left to crash (LARP_SCRIPT_GUARD=0)");
    } else {
        let on = larp_loader::enable_script_guard(build, base);
        tracing::info!("a script's field of no object: {}", if on { "reads as zero" } else { "left to crash, not for this program" });
        let on = larp_loader::enable_script_list_guard(build, base);
        tracing::info!("a script's entry of no list: {}", if on { "reads as zero" } else { "left to crash, not for this program" });
    }
    // Reads through nothing and stops where the engine has an answer of its own for "none" ([`larp_loader::title_faults_passed`]). (The group "halves" is
    // `broken_halves`'s.)
    let skip = std::env::var("LARP_FAULT_GUARD_SKIP").unwrap_or_default();
    if off("LARP_FAULT_GUARD") {
        tracing::info!("the engine: reads through nothing it has an answer for: left to crash (LARP_FAULT_GUARD=0)");
    } else {
        for (group, _) in larp_loader::TITLE_FAULTS.iter().filter(|(group, _)| *group != "halves") {
            if is_named(&skip, group) {
                tracing::info!("the engine: fault guard {group}: left to crash (LARP_FAULT_GUARD_SKIP)");
            } else {
                let on = larp_loader::enable_title_faults(group, build, base);
                tracing::info!("the engine: fault guard {group}: {}", if on { "on" } else { "left to crash, not for this program" });
            }
        }
        for name in skip.split(',').map(str::trim).filter(|name| !name.is_empty()) {
            if !larp_loader::TITLE_FAULTS.iter().any(|(group, _)| name.eq_ignore_ascii_case(group) && *group != "halves") {
                tracing::warn!("LARP_FAULT_GUARD_SKIP: {name:?} is no group of the fault guard");
            }
        }
    }
    // A query that resolves the player handle and reads `[rax+0x2b8]` without checking for NULL
    // (can fire before the world spawns when a host runs script hooks on the first tick).
    if build == crate::title::BUILD && !off("LARP_PED_FIELD_GUARD") {
        // SAFETY: by contract, before the title starts; `change` verifies all 23 original bytes first.
        match unsafe { super::change(base, PED_FIELD_AT, &PED_FIELD_HAS, &PED_FIELD_GETS, "a null-checked entity field read") } {
            Ok(()) => tracing::info!("the engine: entity field guard at +{PED_FIELD_AT:#x} in place"),
            Err(error) => tracing::warn!(%error, "the engine: skipping entity field guard"),
        }
    }
    // A reaction to a hit, for a person that has nothing to take it: the title reads through nothing (+0x871CD2).
    if off("LARP_REACTION_GUARD") {
        tracing::info!("the engine: a reaction for nobody: left to crash (LARP_REACTION_GUARD=0)");
    } else {
        // SAFETY: before the title starts; the function's start is compared first.
        unsafe { catch_lost_reactions(base) };
    }
}

/// The title's function that hands a reaction (what it makes when something hits a person) to the part of that person that takes them:
/// `(receiver, holder)`.
const HAND_AT: usize = 0x0087_1CB0;
/// Its start, up to the first read through the receiver: without a holder it leaves at once, and with an empty one it only gives the holder's place
/// back. The first ten bytes (push r14; push rsi; push rdi; push rbp; push rbx; sub rsp, 60h) make room for the jump.
const HAND: [u8; 34] = [
    0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x60, // the prologue
    0x48, 0x85, 0xD2, 0x0F, 0x84, 0x01, 0x02, 0x00, 0x00, // test rdx, rdx; jz out
    0x48, 0x8B, 0x3A, 0x48, 0x89, 0xD6, // mov rdi, [rdx]; mov rsi, rdx
    0x48, 0x85, 0xFF, 0x0F, 0x84, 0xFE, 0x01, 0x00, 0x00, // test rdi, rdi; jz give the place back
];
static HAND_OVER: AtomicUsize = AtomicUsize::new(0);
static THROWN: AtomicU64 = AtomicU64::new(0);

type Hand = extern "system" fn(*mut u8, *mut *mut u8);
/// A reaction begins with its table of functions; the first takes it down (1: and gives its memory back).
type TakeDown = extern "system" fn(*mut u8, u32);

/// Puts [`hand`] before the title's function. Where something has changed it before us, it stays as it is.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
unsafe fn catch_lost_reactions(base: usize) {
    if !super::image::matches(base, HAND_AT, &HAND) {
        tracing::warn!("the engine: what hands reactions over at +{HAND_AT:#x} is other code; left as it is");
        return;
    }
    // SAFETY: by contract; whole instructions, compared, none relative to where they are and none jumped into.
    match unsafe { larp_loader::detour(base + HAND_AT, &HAND[..10], &[], hand as *const () as usize, &HAND_OVER) } {
        Ok(()) => tracing::info!("the engine: a reaction for nobody is thrown away (+{HAND_AT:#x})"),
        Err(why) => tracing::warn!("the engine: reactions for nobody are not caught: {why}"),
    }
}

extern "system" fn hand(receiver: *mut u8, held: *mut *mut u8) {
    // SAFETY: the title's function, kept by the detour before anything leads here.
    let title = unsafe { std::mem::transmute::<usize, Hand>(HAND_OVER.load(Acquire)) };
    // SAFETY: what the title handed us.
    unsafe { hand_to(title, receiver, held) }
}

/// With no receiver the reaction is taken down, as the title does itself with one that is not wanted, and the title is left the empty holder.
/// (After Darner `16d20f43`, GPL-3.0-or-later.)
///
/// # Safety
/// `held` is nought, or a holder of the title's whose first word is nought or a reaction that nobody else has.
unsafe fn hand_to(title: Hand, receiver: *mut u8, held: *mut *mut u8) {
    if receiver.is_null() && !held.is_null() {
        // SAFETY: by contract.
        unsafe {
            let reaction = held.read();
            if !reaction.is_null() {
                let take_down = reaction.cast::<*const TakeDown>().read().read();
                take_down(reaction, 1);
                held.write(std::ptr::null_mut());
                let times = THROWN.fetch_add(1, Relaxed) + 1;
                if times.is_power_of_two() {
                    tracing::info!("the engine: a reaction for somebody who cannot have one was thrown away ({times} so far)");
                }
            }
        }
    }
    title(receiver, held)
}

/// Whether `names` (with commas between them) has `name`.
fn is_named(names: &str, name: &str) -> bool {
    names.split(',').any(|n| n.trim().eq_ignore_ascii_case(name))
}

/// Whether to say a count that was last said at `said`: the first, and then each time it has doubled. (A load that finds no room stops at every update.)
fn doubled(said: u64, now: u64) -> bool {
    now > said && now >= 2 * said
}

/// Says what the handler of crashes let go on; it must not log itself. (At every picture, also before there is a world: that is when a start would hang.)
pub(crate) fn say_stops() {
    const GROUPS: usize = larp_loader::TITLE_FAULTS.len();
    static SAID: Mutex<[u64; GROUPS]> = Mutex::new([0; GROUPS]);
    let now = larp_loader::title_faults_passed();
    if now == [0; GROUPS] {
        return;
    }
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    for ((said, now), (group, what)) in said.iter_mut().zip(now).zip(larp_loader::TITLE_FAULTS) {
        if doubled(*said, now) {
            *said = now;
            tracing::warn!("the engine: {what} ({now} times so far; fault guard {group})");
        }
    }
}

const PED_FIELD_AT: usize = 0x020F_36D9;
const PED_FIELD_HAS: [u8; 23] = [
    0x8B, 0x80, 0xB8, 0x02, 0x00, 0x00, // mov eax, [rax+2b8h]
    0x48, 0x83, 0xC4, 0x30, // add rsp, 30h
    0x5E, // pop rsi
    0xC3, // ret
    0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, // padding
];
const PED_FIELD_GETS: [u8; 23] = [
    0x48, 0x85, 0xC0, // test rax, rax
    0x74, 0x06, // jz done (returns 0)
    0x8B, 0x80, 0xB8, 0x02, 0x00, 0x00, // mov eax, [rax+2b8h]
    0x48, 0x83, 0xC4, 0x30, // done: add rsp, 30h
    0x5E, // pop rsi
    0xC3, // ret
    0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, // padding
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ped_field_patch_returns_zero_on_null_and_field_otherwise() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};
        let mut code = vec![0x56, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x89, 0xC8]; // push rsi; sub rsp, 30h; mov rax, rcx
        code.extend(PED_FIELD_GETS);
        let mut obj = vec![0u8; 0x2C0];
        obj[0x2B8..0x2BC].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            page.cast::<u8>().copy_from_nonoverlapping(code.as_ptr(), code.len());
            let f: extern "system" fn(*const u8) -> u32 = std::mem::transmute(page);
            assert_eq!(f(std::ptr::null()), 0);
            assert_eq!(f(obj.as_ptr()), 0x1234_5678);
            VirtualFree(page, 0, MEM_RELEASE);
        }
    }

    #[test]
    fn a_guard_is_on_unless_its_variable_is_nought() {
        assert!(is_off(Some("0")) && is_off(Some(" 0 ")));
        assert!([None, Some(""), Some("1"), Some("00")].iter().all(|&v| !is_off(v)));
    }

    #[test]
    fn a_reaction_for_nobody_is_thrown_away_and_every_other_is_handed_over() {
        use std::sync::atomic::AtomicU32;
        static TAKEN_DOWN: AtomicU32 = AtomicU32::new(0);
        /// What the title's function was given last: the receiver, and what the holder held by then.
        static GIVEN: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
        extern "system" fn take_down(_: *mut u8, and_its_memory: u32) {
            TAKEN_DOWN.fetch_add(and_its_memory, Relaxed);
        }
        extern "system" fn title(receiver: *mut u8, held: *mut *mut u8) {
            GIVEN[0].store(receiver as usize, Relaxed);
            // SAFETY: the test's own holder, or none.
            GIVEN[1].store(if held.is_null() { 0 } else { unsafe { held.read() as usize } }, Relaxed);
        }
        let given = || [0, 1].map(|i| GIVEN[i].load(Relaxed));
        let table: [TakeDown; 1] = [take_down];
        let mut reaction = [table.as_ptr() as usize, 7];
        let reaction = reaction.as_mut_ptr().cast::<u8>();
        let mut person = [0u8; 16];
        let person = person.as_mut_ptr();
        let mut held = reaction;
        // SAFETY: a holder and a reaction of the test's.
        unsafe {
            hand_to(title, person, &mut held);
            assert_eq!((TAKEN_DOWN.load(Relaxed), given()), (0, [person as usize, reaction as usize]), "as the title does it");
            hand_to(title, std::ptr::null_mut(), &mut held);
            assert_eq!((TAKEN_DOWN.load(Relaxed), given()), (1, [0, 0]), "taken down once, and the title gives the empty holder's place back");
            assert!(held.is_null());
            // (No reaction in it, and no holder at all: the title deals with both.)
            hand_to(title, std::ptr::null_mut(), &mut held);
            hand_to(title, std::ptr::null_mut(), std::ptr::null_mut());
            assert_eq!(TAKEN_DOWN.load(Relaxed), 1);
        }
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_program_hands_reactions_over_as_the_guard_knows_it() {
        let laid = super::super::program_tests::lay_out();
        assert!(super::super::image::matches(laid.base, HAND_AT, &HAND));
        // Where the two short ways lead: out, and to the holder's place given back.
        let to = |at: usize, bytes: usize| HAND_AT + at + bytes + u32::from_le_bytes(HAND[at + bytes - 4..at + bytes].try_into().unwrap()) as usize;
        assert_eq!((to(13, 6), to(28, 6)), (0x0087_1EC4, 0x0087_1ED0));
    }

    #[test]
    fn a_group_is_left_alone_by_its_name() {
        assert!(is_named(" Legs, ,job", "legs") && is_named("legs,job", "job"));
        assert!(!is_named("", "legs") && !is_named("leg", "legs"));
    }

    #[test]
    fn what_happens_at_every_picture_is_said_ever_more_seldom() {
        let mut said = 0;
        let told: Vec<u64> = (0..100).filter(|&n| doubled(said, n) && { said = n; true }).collect();
        assert_eq!(told, [1, 2, 4, 8, 16, 32, 64]);
    }

    /// The two places of scripts players' missions ended at: the load through an address as the console game begins, and the search for an entity whose
    /// model is not there, with its own way out. (`larp_loader`'s own tests have the faults.)
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_places_of_the_script_guard_are_in_the_program() {
        let laid = super::super::program_tests::lay_out();
        assert!(larp_loader::enable_script_guard(crate::title::BUILD, laid.base));
        for (rva, code) in [
            (0x3DE_39F1, &[0x3B, 0x50, 0x08, 0x73, 0x11, 0x0F, 0xAF, 0x50, 0x10][..]),
            (0x3DE_82F7, &[0x49, 0x83, 0x45, 0, 0xF8, 0xE9]),
            (0x3DE_5030, &[0x8B, 0x12, 0xE9]),
            (0x4AA_D563, &[0x49, 0x8B, 0x4E, 0x08, 0xE8, 0x14, 0x8D, 0x30, 0x00]),
            (0x4AA_D5E9, &[0x31, 0xED, 0x89, 0xE8, 0x48, 0x83, 0xC4, 0x78, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3]),
        ] {
            // SAFETY: in the program just laid out.
            assert_eq!(unsafe { std::slice::from_raw_parts((laid.base + rva) as *const u8, code.len()) }, code, "+{rva:#x}");
        }
        assert!(!larp_loader::enable_script_guard("another build", laid.base));
        assert!(larp_loader::enable_script_list_guard(crate::title::BUILD, laid.base));
        assert!(!larp_loader::enable_script_list_guard("another build", laid.base));
        for (group, _) in larp_loader::TITLE_FAULTS {
            assert!(larp_loader::enable_title_faults(group, crate::title::BUILD, laid.base), "{group}");
            assert!(!larp_loader::enable_title_faults(group, "another build", laid.base));
        }
    }
}
