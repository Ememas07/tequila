//! Places where the engine reads through nothing, or stops itself, and goes on here with an answer it has itself for "there is none".
//!
//! Most are a look-up whose result is tested everywhere but at one place, or an object that another thread takes away between the question and the
//! use. Nothing of the program is written, and nothing is done before the fault: the handler of crashes finds the place in [`PLACES`], compares the
//! program's code as it stands, the register that holds nothing and the address that was read, and changes registers alone. (One place gets its
//! answer written where the engine asked for it.) Any other fault stays a crash, and so does a place that comes back without the engine getting on.
//!
//! The places are in groups, each turned on by itself ([`enable_title_faults`]). The interrupted thread may hold any lock, so nothing is said here:
//! [`title_faults_passed`] is for others to say.
//!
//! (From Mandy, `crates/leonida-loader/src/title_faults.rs`, GPL-3.0-or-later, without the places other parts of ours are for. The bytes are written
//! out here, and the three places of the ground also take a list that goes while it is walked.)
//!
//! (The groups "copy", "collector", "chain", "helper", "dirt", "look", "absent" and "still" are from Mandy as of commits `70c8afec0` and `954b6f84`,
//! by underlight3d ("copy", "dirt", "look", "absent") and OreoFR ("collector", "chain", "helper", "still"), GPL-3.0-or-later. Its places for a road
//! junction and for a part that is gone at `+0xF4_E711` are `tequila-pc`'s `junctionguard` and `crashguard`.)
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, EXCEPTION_BREAKPOINT, GetLastError, SetLastError};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD, WriteProcessMemory};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::crash::{diagnostic_bytes, diagnostic_read};

/// The image this is written for.
const TITLE_HASH: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
/// How far the image goes at the least: its tables of functions are in it.
const IMAGE: usize = 0xAC0_0000;

type Register = fn(&mut CONTEXT) -> &mut u64;

fn rax(ctx: &mut CONTEXT) -> &mut u64 {
    &mut ctx.Rax
}

fn rcx(ctx: &mut CONTEXT) -> &mut u64 {
    &mut ctx.Rcx
}

fn rdx(ctx: &mut CONTEXT) -> &mut u64 {
    &mut ctx.Rdx
}

fn rdi(ctx: &mut CONTEXT) -> &mut u64 {
    &mut ctx.Rdi
}

fn r8(ctx: &mut CONTEXT) -> &mut u64 {
    &mut ctx.R8
}

fn r12(ctx: &mut CONTEXT) -> &mut u64 {
    &mut ctx.R12
}

fn r14(ctx: &mut CONTEXT) -> &mut u64 {
    &mut ctx.R14
}

/// What is wrong at a place.
enum Fault {
    /// A read at `field` behind this register, which holds nothing.
    Reads(Register, u64),
    /// The same, and only where this is so.
    ReadsWhere(Register, u64, fn(&CONTEXT) -> bool),
    /// A read at a field (the second number) behind this register, which holds what the engine made of nothing (the first).
    ReadsBehind(Register, u64, u64),
    /// The same, and only where this is so.
    ReadsBehindWhere(Register, u64, u64, fn(&CONTEXT) -> bool),
    /// A read at a field behind this register, which holds either of these.
    ReadsEither(Register, [u64; 2], u64),
    /// A read in a list that is not there: the register that should have its address, the one that has how far into it, and the field.
    ReadsList(Register, Register, u64),
    /// The call of an object's second function (`[rax + 8]`), where `rax` is no table of the program's.
    NoTable,
    /// A stop of the engine's own (`int3`).
    Stop,
}

/// The furthest into a list of contacts: 65535 of them, 64 bytes each, and the 32 bytes a walk begins at.
const LIST_MOST: u64 = 0xFFFF * 0x40 + 0x20;

/// Bytes read in the place of an object that is not there, on a boundary any of the engine's reads can ask for.
#[repr(C, align(64))]
struct Bytes([u8; 0x180]);
static NOUGHTS: Bytes = Bytes([0; 0x180]);

/// The part with a vehicle's items as the engine makes it new, before it is filled in from the vehicle's model: noughts, but for none of the looks its
/// model has (`+0x64`) and how far away it changes (`+0x1A4`).
#[repr(C, align(64))]
struct Items([u32; 0x330 / 4]);
static NEW_ITEMS: Items = {
    let mut items = [0; 0x330 / 4];
    items[0x64 / 4] = u32::MAX;
    items[0x1A4 / 4] = 1000_f32.to_bits();
    Items(items)
};

/// How the engine goes on.
enum Answer {
    /// At this place, with this in `eax` where it reads one there.
    At(usize, Option<u32>),
    /// At the first of these places if `eax` is 0, else at the second.
    ByAnswer(usize, usize),
    /// With the same read, of [`NOUGHTS`].
    Noughts,
    /// With the same read, in [`NEW_ITEMS`]: as far into them as the register is behind nothing.
    AsNew,
    /// At this place behind the call that led to the fault, which is left out: the stack is as it was before it.
    WithoutTheCall(usize),
    /// At this place, once whoever asked for a name to be put into a full set has been told that the name is not new.
    NameLeftOut(usize),
}

type Code = (usize, &'static [u8]);

struct Place {
    group: &'static str,
    /// The instruction that faults.
    at: usize,
    fault: Fault,
    answer: Answer,
    /// The code around the fault and where the engine goes on.
    code: &'static [Code],
}

/// The groups, and what happened there, for the log.
pub const TITLE_FAULTS: [(&str, &str); 17] = [
    ("ground", "a character's list of what it touches was gone while its count was not: it stands on nothing"),
    ("legs", "a character's shape was gone as its legs were set on uneven ground: height 0"),
    ("pair", "one of two fast bodies was gone before their meeting was worked out: no meeting"),
    ("halves", "one half of an object that broke was gone before what was fixed to it went over to the other: left out"),
    ("job", "a queued job's object was destroyed before its turn: the job is left out"),
    ("paths", "a piece of the walkers' paths was still in use as they were emptied: it stays"),
    ("scripts", "a pool of the scripts' objects still had some as the session ended: taken down all the same"),
    ("slot", "an object had no slot in its parent this frame: the first one"),
    ("names", "a set of names was full: the name is left out"),
    ("copy", "a new object that gets an old one's look, or the old one, had no part to be drawn by: it goes on without that look"),
    ("collector", "the scripts' collector met an object without a kind: passed over"),
    ("chain", "the last of the things that hang on each other had lost its object: the way up ends there"),
    ("helper", "a thread came to help with moving bodies when that work was over and gone: it leaves again"),
    ("dirt", "a vehicle had not the part with its items as dirt was made or put on it: it gets none"),
    ("look", "a vehicle had not the part with its items as its look was made: as before, or as with a new one"),
    ("absent", "an object that was not there was asked for what it has in a table: nothing"),
    ("still", "the ground under a wheel was gone as its speed was asked: it stands still"),
];

const fn legs(at: usize, code: &'static [Code]) -> Place {
    Place { group: "legs", at, fault: Fault::Reads(rax, 0x28), answer: Answer::Noughts, code }
}

/// Whether the parent in `rsi` has room for the object in `rdi` from its first matrix on: for this one frame its parts then stand in a neighbour's
/// place.
fn parent_has_room<const PARTS: bool>(ctx: &CONTEXT) -> bool {
    let room = |field: u64| diagnostic_bytes(ctx.Rsi.wrapping_add(field) as usize).map(u32::from_le_bytes);
    // The interrupted branch has already selected one of two different arrays.
    // A lost object or a changed type cannot justify resuming with the other's capacity.
    let Some([kind]) = diagnostic_bytes(ctx.Rdi.wrapping_add(0x30) as usize) else { return false };
    if (kind == 0xC) != PARTS {
        return false;
    }
    if !PARTS {
        return room(0x358).is_some_and(|room| room != 0);
    }
    let parts = diagnostic_bytes(ctx.Rdi.wrapping_add(0x110) as usize).map(usize::from_le_bytes);
    let count = parts.filter(|&parts| parts != 0).and_then(|parts| diagnostic_bytes(parts.wrapping_add(0x98))).map(u16::from_le_bytes);
    count.zip(room(0x364)).is_some_and(|(count, room)| u32::from(count) <= room)
}

/// A read of the part with a vehicle's items, which the engine's look-up gives from 0x10 on: without one it gives 0x10.
const fn dirt(at: usize, field: u64, code: &'static [Code]) -> Place {
    Place { group: "dirt", at, fault: Fault::ReadsBehind(rax, 0x10, field), answer: Answer::Noughts, code }
}

/// A read of that part as a vehicle's look is kept up, through a register that is `holds` behind where it would be.
const fn look(at: usize, register: Register, holds: u64, field: u64, code: &'static [Code]) -> Place {
    Place { group: "look", at, fault: Fault::ReadsBehind(register, holds, field), answer: Answer::AsNew, code }
}

/// What a part has of a kind, as a job asks it that makes a new object with the look of an old one; and where its two questions return to, about the
/// old one and about the new one.
const COPY_AT: usize = 0x507_05D0;
const OF_THE_OLD: usize = 0x389_7466;
const OF_THE_NEW: usize = 0x389_7472;

/// Whether it is that question of the job which is asked. (What the job calls for it leaves nothing on the stack.)
fn asked_by_that_job<const BACK: usize>(ctx: &CONTEXT) -> bool {
    let back = ctx.Rip.wrapping_add(BACK.wrapping_sub(COPY_AT) as u64);
    ctx.Rdx as u32 == 0x15 && diagnostic_bytes(ctx.Rsp as usize).map(u64::from_le_bytes) == Some(back)
}

const COPY: &[Code] = &[
    // mov rax, [rcx+10h]; mov r8d, 1; shlx r8d, r8d, edx; shr rax, 1Fh; test r8d, eax
    (
        COPY_AT,
        &[
            0x48, 0x8B, 0x41, 0x10, 0x41, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xC4, 0x42, 0xE9, 0xF7, 0xC0, 0x48, 0xC1, 0xE8, 0x1F, 0x41,
            0x85, 0xC0,
        ],
    ),
    // add rcx, 18h; mov edx, 15h; jmp: what the job calls
    (0x4F5_6F90, &[0x48, 0x83, 0xC1, 0x18, 0xBA, 0x15, 0x00, 0x00, 0x00, 0xE9, 0x32, 0x96, 0x11, 0x00]),
    // the job: both questions, the copy (left out), and what it does with the new object behind that
    (
        0x389_7453,
        &[
            0x80, 0x7E, 0x10, 0x01, 0x75, 0x24, 0x48, 0x8B, 0x46, 0x60, 0x48, 0x8B, 0x48, 0x28, 0xE8, 0x2A, 0xFB, 0x6B, 0x01, 0x48,
            0x8B, 0x4F, 0x28, 0x48, 0x89, 0xC6, 0xE8, 0x1E, 0xFB, 0x6B, 0x01, 0x48, 0x89, 0xC1, 0x48, 0x89, 0xF2, 0xE8, 0x53, 0x83,
            0x6E, 0xFD, 0x8B, 0x15, 0x6D, 0xE9, 0x2A, 0x07, 0x48, 0x89, 0xF9, 0x45, 0x31, 0xC0, 0x45, 0x31, 0xC9, 0xE8, 0x1F, 0x4C,
            0x80, 0x01,
        ],
    ),
];

const fn copy(so: fn(&CONTEXT) -> bool) -> Place {
    let fault = Fault::ReadsBehindWhere(rcx, 0x18, 0x10, so);
    Place { group: "copy", at: COPY_AT, fault, answer: Answer::WithoutTheCall(0x389_747D), code: COPY }
}

const PAIR: &[Code] = &[
    // movzx r9d, [rcx]; shl r9d, 4; mov rdx, [rdx+r9]; cmp byte [rdx+156h], 3; je; cmp byte [r8+156h], 3; jne; mov rdx, [rdx+20h]; mov r8b, 1
    (
        0x51C_350A,
        &[
            0x44, 0x0F, 0xB7, 0x09, 0x41, 0xC1, 0xE1, 0x04, 0x4A, 0x8B, 0x14, 0x0A, 0x80, 0xBA, 0x56, 0x01, 0x00, 0x00, 0x03, 0x74,
            0x26, 0x41, 0x80, 0xB8, 0x56, 0x01, 0x00, 0x00, 0x03, 0x75, 0x21, 0x48, 0x8B, 0x52, 0x20, 0x41, 0xB0, 0x01,
        ],
    ),
    // call (gives the pair's slot back, by `rcx` alone); nop; the function's end
    (0x51C_3534, &[0xE8, 0x17, 0x01, 0x00, 0x00, 0x90, 0x48, 0x81, 0xC4, 0xB0, 0x00, 0x00, 0x00, 0x5B, 0x5F, 0x5E, 0xC3]),
];

/// cmp byte [r14+156h], 2; mov ebp, [rsp+190h]; jne
const STILL_AT: Code = (
    0x26_E903,
    &[0x41, 0x80, 0xBE, 0x56, 0x01, 0x00, 0x00, 0x02, 0x8B, 0xAC, 0x24, 0x90, 0x01, 0x00, 0x00, 0x0F, 0x85, 0xE0, 0x00, 0x00, 0x00],
);
/// mov rcx, r14; call; mov r15, rax; vxorps xmm6; jmp
const STILL_ON: Code =
    (0x26_E9F8, &[0x4C, 0x89, 0xF1, 0xE8, 0xA0, 0x64, 0x05, 0x00, 0x49, 0x89, 0xC7, 0xC5, 0xC8, 0x57, 0xF6, 0xE9, 0x27, 0x01, 0x00, 0x00]);
/// cmp byte [r15+156h], 2; vxorps xmm0; jne
const STILL_END: Code =
    (0x26_EBD2, &[0x41, 0x80, 0xBF, 0x56, 0x01, 0x00, 0x00, 0x02, 0xC5, 0xF8, 0x57, 0xC0, 0x0F, 0x85, 0x8F, 0x01, 0x00, 0x00]);

static PLACES: [Place; 34] = [
    // The ground under a character: the list of what it touches is gone while its count is not yet 0. The three searches in it answer as for a
    // character that touches nothing.
    Place {
        group: "ground",
        at: 0x33A_E9A0,
        fault: Fault::ReadsList(rcx, rax, 0x8),
        answer: Answer::At(0x33A_E9D9, Some(0)),
        code: &[
            // mov rcx, [rsi]; shl rax, 6; vmovss xmm0, [rcx+rax+8]
            (0x33A_E999, &[0x48, 0x8B, 0x0E, 0x48, 0xC1, 0xE0, 0x06, 0xC5, 0xFA, 0x10, 0x44, 0x01, 0x08]),
            // test bx, bx; setne al; the function's end
            (0x33A_E9D3, &[0x66, 0x85, 0xDB, 0x0F, 0x95, 0xC0, 0x48, 0x83, 0xC4, 0x70, 0x5B, 0x5F, 0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xC3]),
        ],
    },
    Place {
        group: "ground",
        at: 0x33A_E356,
        fault: Fault::ReadsList(rcx, rax, 0x8),
        answer: Answer::At(0x33A_E309, Some(0)),
        code: &[
            (0x33A_E34F, &[0x48, 0x8B, 0x0E, 0x48, 0xC1, 0xE0, 0x06, 0xC5, 0xFA, 0x10, 0x44, 0x01, 0x08]),
            // mov edi, eax; jmp: behind the call of the function above
            (0x33A_E309, &[0x89, 0xC7, 0xEB, 0x7F]),
        ],
    },
    Place {
        group: "ground",
        at: 0x33A_DB05,
        fault: Fault::ReadsList(rax, rdi, 0x10),
        answer: Answer::At(0x33A_DEE9, None),
        code: &[
            // mov rax, [rsi]; vmovaps xmm0, [r14]; cmp byte [rsp+1A8h], 0; vmulps xmm0, xmm0, [rax+rdi+10h]
            (
                0x33A_DAF5,
                &[
                    0x48, 0x8B, 0x06, 0xC4, 0xC1, 0x78, 0x28, 0x06, 0x80, 0xBC, 0x24, 0xA8, 0x01, 0x00, 0x00, 0x00, 0xC5, 0xF8, 0x59, 0x44,
                    0x38, 0x10,
                ],
            ),
            // xor ebp, ebp; vmovaps xmm6, [rsp+90h]: the way of an empty list
            (0x33A_DEE9, &[0x31, 0xED, 0xC5, 0xF8, 0x28, 0xB4, 0x24, 0x90, 0x00, 0x00, 0x00]),
        ],
    },
    // The legs of a character on uneven ground: how high its shape stands is read from the shape, which another thread takes away while a character
    // is put together anew. Six functions read it, and none uses the register again.
    legs(0x202_1665, &[(0x202_1659, &[0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC4, 0xE2, 0x49, 0xAB, 0xC8, 0xC5, 0xF2, 0x58, 0x40, 0x28])]),
    legs(0x340_A489, &[(0x340_A482, &[0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC5, 0x7A, 0x10, 0x58, 0x28])]),
    legs(0xD_6458, &[(0xD_644C, &[0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC4, 0xE2, 0x41, 0xAB, 0xC8, 0xC5, 0xF2, 0x58, 0x40, 0x28])]),
    legs(0xD_1823, &[(0xD_181C, &[0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC5, 0x7A, 0x10, 0x50, 0x28])]),
    legs(0xC_AA81, &[(0xC_AA76, &[0x49, 0x8B, 0x86, 0x28, 0x09, 0x00, 0x00, 0xC5, 0xF8, 0x59, 0xC6, 0xC4, 0xE2, 0x79, 0x18, 0x48, 0x28])]),
    legs(0x202_6FDE, &[(0x202_6FD2, &[0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC5, 0xC1, 0xC6, 0xC7, 0x01, 0xC5, 0xFA, 0x58, 0x40, 0x28])]),
    // Two fast bodies that may have met: one was taken away by another thread since the pair was noted. A pair that did not meet (`eax`) is ended as
    // it always is; of one that did, nothing is left to do.
    Place { group: "pair", at: 0x51C_3516, fault: Fault::Reads(rdx, 0x156), answer: Answer::ByAnswer(0x51C_3534, 0x51C_3539), code: PAIR },
    Place { group: "pair", at: 0x51C_351F, fault: Fault::Reads(r8, 0x156), answer: Answer::ByAnswer(0x51C_3534, 0x51C_3539), code: PAIR },
    // What was fixed to an object that broke in two goes over to its other half; one of the halves is gone already. The engine goes on to the next
    // thing that was fixed to it, as it does where the other half has no such bone.
    Place {
        group: "halves",
        at: 0x131_A8C5,
        fault: Fault::Reads(rcx, 0),
        answer: Answer::At(0x131_AB2A, None),
        code: &[
            // mov ebp, [rax+10h]; mov rax, [rcx]; call [rax+288h]
            (0x131_A8C2, &[0x8B, 0x68, 0x10, 0x48, 0x8B, 0x01, 0xFF, 0x90, 0x88, 0x02, 0x00, 0x00]),
            // mov rbp, [rsp+88h]; inc edi; jmp: the next thing
            (0x131_AB2A, &[0x48, 0x8B, 0xAC, 0x24, 0x88, 0x00, 0x00, 0x00, 0xFF, 0xC7, 0xE9, 0x30, 0xFC, 0xFF, 0xFF]),
        ],
    },
    Place {
        group: "halves",
        at: 0x131_A90E,
        fault: Fault::Reads(rcx, 0),
        answer: Answer::At(0x131_AB2A, None),
        code: &[
            // mov rcx, [rsp+80h]; mov rax, [rcx]
            (0x131_A906, &[0x48, 0x8B, 0x8C, 0x24, 0x80, 0x00, 0x00, 0x00, 0x48, 0x8B, 0x01]),
            (0x131_AB2A, &[0x48, 0x8B, 0xAC, 0x24, 0x88, 0x00, 0x00, 0x00, 0xFF, 0xC7, 0xE9, 0x30, 0xFC, 0xFF, 0xFF]),
        ],
    },
    // A queued job whose object was destroyed before its turn: its table of functions is no table. The engine has a kind of object it does not call
    // there either; this one goes the same way.
    Place {
        group: "job",
        at: 0x27_EFBE,
        fault: Fault::NoTable,
        answer: Answer::At(0x27_EFC1, None),
        code: &[
            // cmp dword [r15+0Ch], 3; je; mov rax, [r15]; mov rcx, r15; call [rax+8]; mov rcx, r13; call
            (
                0x27_EFB1,
                &[
                    0x41, 0x83, 0x7F, 0x0C, 0x03, 0x74, 0x09, 0x49, 0x8B, 0x07, 0x4C, 0x89, 0xF9, 0xFF, 0x50, 0x08, 0x4C, 0x89, 0xE9, 0xE8,
                    0xE7, 0xEA, 0xB1, 0x04,
                ],
            ),
        ],
    },
    // The world's paths for walkers are emptied while a piece of them is still loading or in use: the piece stays.
    Place {
        group: "paths",
        at: 0x1BB_686B,
        fault: Fault::Stop,
        answer: Answer::At(0x1BB_686C, None),
        code: &[
            // mov ecx, [rsp+2Ch]; call; test al, al; jne; int3; mov rcx, r14
            (0x1BB_685E, &[0x8B, 0x4C, 0x24, 0x2C, 0xE8, 0x79, 0xFD, 0x3A, 0x03, 0x84, 0xC0, 0x75, 0x01, 0xCC, 0x4C, 0x89, 0xF1]),
        ],
    },
    // A pool of the scripts' objects is taken down with some left in it. The engine has cleared the pool's marks right before it stops, and takes the
    // pool down right after. (`LARP_SCRIPT_END` collects them first; this is for what that leaves.)
    Place {
        group: "scripts",
        at: 0x3DD_E8AD,
        fault: Fault::Stop,
        answer: Answer::At(0x3DD_E8AE, None),
        code: &[
            // cmp dword [rsi+2Ch], 0; je; shl r8, 2; xor edx, edx; call; int3; mov edi, [rsi]; test edi, edi
            (
                0x3DD_E89C,
                &[
                    0x83, 0x7E, 0x2C, 0x00, 0x74, 0x0B, 0x49, 0xC1, 0xE0, 0x02, 0x31, 0xD2, 0xE8, 0xD3, 0x1C, 0x16, 0x02, 0xCC, 0x8B, 0x3E,
                    0x85, 0xFF,
                ],
            ),
        ],
    },
    // Each frame one job notes the slot of every object in its parent's matrices, and later jobs look it up. It is read unchecked for an object that
    // is not in the list.
    Place {
        group: "slot",
        at: 0x4F1_3BAD,
        fault: Fault::ReadsWhere(r12, 4, parent_has_room::<false>),
        answer: Answer::Noughts,
        code: &[
            // movzx ebp, byte [rdi+30h]; cmp ebp, 0Ch; je; three loads; movzx r12d, word [r12+4]
            (
                0x4F1_3B91,
                &[
                    0x0F, 0xB6, 0x6F, 0x30, 0x83, 0xFD, 0x0C, 0x0F, 0x84, 0xC4, 0x04, 0x00, 0x00, 0xC5, 0xFC, 0x10, 0x57, 0x40, 0xC5, 0xFC,
                    0x10, 0x5F, 0x50, 0xC5, 0xF8, 0x28, 0x47, 0x50, 0x45, 0x0F, 0xB7, 0x64, 0x24, 0x04,
                ],
            ),
        ],
    },
    Place {
        group: "slot",
        at: 0x4F1_4120,
        fault: Fault::ReadsWhere(r12, 6, parent_has_room::<true>),
        answer: Answer::Noughts,
        code: &[
            // mov dword [rsi+35Ch], 0; movzx ecx, word [r12+6]
            (0x4F1_4116, &[0xC7, 0x86, 0x5C, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x41, 0x0F, 0xB7, 0x4C, 0x24, 0x06]),
        ],
    },
    // A small set of names is full (27): the engine stops. Its five callers go on to their next name if this one is not new.
    Place {
        group: "names",
        at: 0x2B2_258F,
        fault: Fault::Stop,
        answer: Answer::NameLeftOut(0x2B2_26F6),
        code: &[
            // cmp ebp, r15d; jne; int3
            (0x2B2_2586, &[0x44, 0x39, 0xFD, 0x0F, 0x85, 0x74, 0x01, 0x00, 0x00, 0xCC]),
            // mov [rax+8], edx; mov [rax+0Ch], ecx; mov byte [rax+10h], 0; mov [rax], r9; the function's end
            (
                0x2B2_26E9,
                &[
                    0x89, 0x50, 0x08, 0x89, 0x48, 0x0C, 0xC6, 0x40, 0x10, 0x00, 0x4C, 0x89, 0x08, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41,
                    0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3,
                ],
            ),
        ],
    },
    // A job makes a new object that gets the look of an old one and copies the look without asking whether the new one has its part to be drawn by:
    // none is made while the model is not loaded. The copy alone is left out. (The old one may have lost its part since the job was queued.)
    copy(asked_by_that_job::<OF_THE_NEW>),
    copy(asked_by_that_job::<OF_THE_OLD>),
    // The scripts' collector marks what is still in use. An object whose first word is empty, or has nothing but the mark (2), has no kind to look up:
    // it leaves the function by its end.
    Place {
        group: "collector",
        at: 0x6E_03DB,
        fault: Fault::ReadsEither(rax, [0, 2], 8),
        answer: Answer::At(0x6E_039A, None),
        code: &[
            // mov rbx, [rax+8]
            (0x6E_03DB, &[0x48, 0x8B, 0x58, 0x08]),
            // the function's end
            (0x6E_039A, &[0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5E, 0x41, 0x5F, 0xC5, 0xF8, 0x77, 0xC3]),
        ],
    },
    // Of things that hang on each other the last one's object is gone: the bit asked of it is then not set.
    Place {
        group: "chain",
        at: 0x73_6546,
        fault: Fault::Reads(rax, 0x1A),
        answer: Answer::Noughts,
        code: &[
            // test byte [rax+1Ah], 20h
            (0x73_6546, &[0xF6, 0x40, 0x1A, 0x20]),
        ],
    },
    // A thread comes to share the work on moving bodies after that work was ended and taken away: it leaves as one does that comes too late.
    Place {
        group: "helper",
        at: 0x4BA_E4FB,
        fault: Fault::Reads(rdi, 0x170),
        answer: Answer::At(0x4BA_E5FF, None),
        code: &[
            // mov eax, [rdi+170h]
            (0x4BA_E4FB, &[0x8B, 0x87, 0x70, 0x01, 0x00, 0x00]),
            (0x4BA_E5FF, &[0x8B, 0x05, 0x27, 0xA5, 0x25, 0x02]),
        ],
    },
    // The dirt on a vehicle is made and put on by way of the part with its items, which is not looked for. With 0 chance begins at 1, and the engine
    // takes its own way for a vehicle that gets no dirt.
    dirt(
        0x96_79B9,
        0x1C,
        // call; mov edx, [rax+1Ch]; lea r14, [rsp+20h]; mov rcx, r14; call
        &[(
            0x96_79B4,
            &[
                0xE8, 0x47, 0x82, 0xAC, 0x04, 0x8B, 0x50, 0x1C, 0x4C, 0x8D, 0x74, 0x24, 0x20, 0x4C, 0x89, 0xF1, 0xE8, 0x17, 0xAA, 0x4E,
                0x04,
            ],
        )],
    ),
    // call; cmp qword [rax+10h], 0; je
    dirt(0x96_7AF3, 0x10, &[(0x96_7AEE, &[0xE8, 0x0D, 0x81, 0xAC, 0x04, 0x48, 0x83, 0x78, 0x10, 0x00, 0x74, 0x3B])]),
    dirt(0x96_7C4E, 0x10, &[(0x96_7C49, &[0xE8, 0xB2, 0x7F, 0xAC, 0x04, 0x48, 0x83, 0x78, 0x10, 0x00, 0x74, 0x67])]),
    // The look of such a vehicle. As it is made, what was there before stays; the reads that keep it up find the part as it would be new.
    Place {
        group: "look",
        at: 0x82_D167,
        fault: Fault::ReadsBehind(rdx, 0x10, 0x54),
        answer: Answer::At(0x82_D215, None),
        code: &[
            // push rsi; push rdi; push rbx; sub rsp, 20h; mov edi, [rdx+54h]
            (0x82_D160, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0x7A, 0x54]),
            // the function's end
            (0x82_D215, &[0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F, 0x5E, 0xE9, 0xAF, 0x99, 0x88, 0x04]),
        ],
    },
    // call; mov rax, [rdi+10h]; test rax, rax; je
    look(0x374_BB68, rdi, 0x10, 0x10, &[(0x374_BB63, &[0xE8, 0xF8, 0x15, 0x0E, 0xFD, 0x48, 0x8B, 0x47, 0x10, 0x48, 0x85, 0xC0, 0x74, 0x20])]),
    look(
        0x1D_B5C5,
        rcx,
        0x60,
        0x144,
        // push rsi; sub rsp, 20h; vmovss xmm0, [rcx+144h]; mov edx, [rcx+130h]
        &[(0x1D_B5C0, &[0x56, 0x48, 0x83, 0xEC, 0x20, 0xC5, 0xFA, 0x10, 0x81, 0x44, 0x01, 0x00, 0x00, 0x8B, 0x91, 0x30, 0x01, 0x00, 0x00])],
    ),
    look(
        0x4E6_80F7,
        rax,
        0,
        0x324,
        // call; mov esi, [rax+324h]; mov rdi, [rax+328h]
        &[(0x4E6_80F2, &[0xE8, 0x59, 0x00, 0x00, 0x00, 0x8B, 0xB0, 0x24, 0x03, 0x00, 0x00, 0x48, 0x8B, 0xB8, 0x28, 0x03, 0x00, 0x00])],
    ),
    // An object found by its number may not be there; asked for what it has in a table, it has nothing.
    Place {
        group: "absent",
        at: 0x501_EE55,
        fault: Fault::Reads(rcx, 0x58C),
        answer: Answer::At(0x501_EF2C, None),
        code: &[
            // push rsi; sub rsp, 20h; test byte [rcx+58Ch], 1; jne; mov r8d, [rcx+588h]; cmp r8, 1FFFFh; je
            (
                0x501_EE50,
                &[
                    0x56, 0x48, 0x83, 0xEC, 0x20, 0xF6, 0x81, 0x8C, 0x05, 0x00, 0x00, 0x01, 0x75, 0x56, 0x44, 0x8B, 0x81, 0x88, 0x05, 0x00,
                    0x00, 0x49, 0x81, 0xF8, 0xFF, 0xFF, 0x01, 0x00, 0x0F, 0x84, 0xBA, 0x00, 0x00, 0x00,
                ],
            ),
            // xor eax, eax; jmp
            (0x501_EF2C, &[0x31, 0xC0, 0xE9, 0x7B, 0xFF, 0xFF, 0xFF]),
            // add rsp, 20h; pop rsi; ret
            (0x501_EEAE, &[0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3]),
        ],
    },
    // How fast the ground under a wheel moves: it is looked up several times, and the last look is not tested. An object of noughts is fixed to nothing
    // and has no body: the answer is then 0. (`tequila-pc`'s `wheelguard` is for the empty entry before this function.)
    Place {
        group: "still",
        at: 0x26_EA7A,
        fault: Fault::Reads(r14, 0x38),
        answer: Answer::Noughts,
        code: &[
            // inc word [rsi]; mov r15, [r14+38h]; test r15, r15; je
            (0x26_EA77, &[0x66, 0xFF, 0x06, 0x4D, 0x8B, 0x7E, 0x38, 0x4D, 0x85, 0xFF, 0x0F, 0x84, 0x7C, 0xFE, 0xFF, 0xFF]),
            STILL_AT,
            STILL_ON,
            STILL_END,
        ],
    },
    Place {
        group: "still",
        at: 0x26_E903,
        fault: Fault::Reads(r14, 0x156),
        answer: Answer::Noughts,
        code: &[STILL_AT, STILL_ON, STILL_END],
    },
];

/// Where the image is, 0 without it; the places that are on, a bit each; the answers so far at each.
static BASE: AtomicUsize = AtomicUsize::new(0);
static ON: AtomicU64 = AtomicU64::new(0);
static COUNTS: [AtomicU64; PLACES.len()] = [const { AtomicU64::new(0) }; PLACES.len()];

/// Turns the places of `group` ([`TITLE_FAULTS`]) on for the image of `hash`, mapped at `base`, if all their code is there; whether it did. Call
/// before running title code.
pub fn enable_title_faults(group: &str, hash: &str, base: usize) -> bool {
    let of_it = || PLACES.iter().enumerate().filter(move |(_, place)| place.group == group);
    if hash != TITLE_HASH || base == 0 || of_it().next().is_none() || !of_it().all(|(_, place)| place.code.iter().all(|code| stands(base, code))) {
        return false;
    }
    if BASE.swap(base, Relaxed) != base {
        ON.store(0, Relaxed);
    }
    ON.fetch_or(of_it().fold(0, |bits, (n, _)| bits | 1 << n), Relaxed);
    true
}

/// The code a group's places are compared by, for the tests of who turns it on.
pub fn title_fault_code(group: &str) -> impl Iterator<Item = (usize, &'static [u8])> {
    PLACES.iter().filter(move |place| place.group == group).flat_map(|place| place.code.iter().copied())
}

/// How often the engine went on at the places of each group, in the order of [`TITLE_FAULTS`].
pub fn title_faults_passed() -> [u64; TITLE_FAULTS.len()] {
    TITLE_FAULTS.map(|(group, _)| PLACES.iter().zip(&COUNTS).filter(|(place, _)| place.group == group).map(|(_, count)| count.load(Relaxed)).sum())
}

/// Whether this code is in the image at `base` now. No use of the heap.
fn stands(base: usize, &(rva, code): &Code) -> bool {
    let mut found = [0u8; 64];
    let found = &mut found[..code.len()];
    base.checked_add(rva).is_some_and(|at| diagnostic_read(at, found)) && found == code
}

/// For the handler of crashes: whether the thread can go on, with the registers as they are then. If not, nothing was changed.
pub(crate) fn recover(fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    let (base, on) = (BASE.load(Relaxed), ON.load(Relaxed));
    if on == 0 || !matches!(fault.ExceptionCode, EXCEPTION_ACCESS_VIOLATION | EXCEPTION_BREAKPOINT) {
        return false;
    }
    // (More than one place may be for the same instruction: then it goes by who asks.)
    let here = PLACES.iter().enumerate().filter(|(_, place)| is_at(place, base, fault, ctx)).fold(0, |bits, (n, _)| bits | 1u64 << n) & on;
    if here == 0 {
        return false;
    }
    // The engine's code goes on as if nothing had happened: its last error too.
    // SAFETY: this thread's last error only.
    let last = unsafe { GetLastError() };
    let before = *ctx;
    let goes_on = match (0..PLACES.len()).find(|&n| here >> n & 1 != 0 && answer(&PLACES[n], base, fault, ctx, stands)) {
        Some(n) if gets_on(n, Instant::now()) => {
            COUNTS[n].fetch_add(1, Relaxed);
            true
        }
        Some(_) => {
            *ctx = before;
            false
        }
        None => false,
    };
    // SAFETY: as above.
    unsafe { SetLastError(last) };
    goes_on
}

/// (Windows can report a stop itself or the byte after it.)
fn is_at(place: &Place, base: usize, fault: &EXCEPTION_RECORD, ctx: &CONTEXT) -> bool {
    let at = base + place.at;
    let stop = fault.ExceptionCode == EXCEPTION_BREAKPOINT;
    [fault.ExceptionAddress as usize, ctx.Rip as usize].iter().all(|&pc| pc == at || stop && pc == at + 1)
}

/// Whether a read at `address` is what failed.
fn read_failed(fault: &EXCEPTION_RECORD, address: u64) -> bool {
    fault.ExceptionCode == EXCEPTION_ACCESS_VIOLATION
        && fault.NumberParameters == 2
        && fault.ExceptionInformation[0] == 0
        && fault.ExceptionInformation[1] as u64 == address
}

fn is_the_fault(kind: &Fault, base: usize, fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    match *kind {
        Fault::Reads(register, field) => read_failed(fault, field) && *register(ctx) == 0,
        Fault::ReadsWhere(register, field, so) => read_failed(fault, field) && *register(ctx) == 0 && so(ctx),
        Fault::ReadsBehind(register, holds, field) => read_failed(fault, holds + field) && *register(ctx) == holds,
        Fault::ReadsBehindWhere(register, holds, field, so) => read_failed(fault, holds + field) && *register(ctx) == holds && so(ctx),
        Fault::ReadsEither(register, holds, field) => {
            let held = *register(ctx);
            holds.contains(&held) && read_failed(fault, held + field)
        }
        Fault::ReadsList(list, into, field) => {
            let into = *into(ctx);
            into <= LIST_MOST && read_failed(fault, into + field) && *list(ctx) == 0
        }
        // (An address no pointer can have is told as the last one.)
        Fault::NoTable => {
            (read_failed(fault, ctx.Rax.wrapping_add(8)) || read_failed(fault, u64::MAX)) && (ctx.Rax as usize).wrapping_sub(base) >= IMAGE
        }
        Fault::Stop => fault.ExceptionCode == EXCEPTION_BREAKPOINT,
    }
}

/// Has `ctx` go on with `place`'s answer, if the fault is the one it is for.
fn answer(place: &Place, base: usize, fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT, stands: impl Fn(usize, &Code) -> bool) -> bool {
    if fault.ExceptionFlags != 0
        || !is_at(place, base, fault, ctx)
        || !is_the_fault(&place.fault, base, fault, ctx)
        || !place.code.iter().all(|code| stands(base, code))
    {
        return false;
    }
    match place.answer {
        Answer::At(at, value) => {
            if let Some(value) = value {
                ctx.Rax = value.into();
            }
            ctx.Rip = (base + at) as u64;
        }
        Answer::ByAnswer(none, some) => ctx.Rip = (base + if ctx.Rax as u32 == 0 { none } else { some }) as u64,
        Answer::Noughts => {
            let (Fault::Reads(register, _) | Fault::ReadsWhere(register, ..) | Fault::ReadsBehind(register, ..)) = place.fault else {
                return false;
            };
            *register(ctx) = NOUGHTS.0.as_ptr() as u64;
        }
        Answer::AsNew => {
            let Fault::ReadsBehind(register, holds, _) = place.fault else { return false };
            *register(ctx) = NEW_ITEMS.0.as_ptr() as u64 + holds;
        }
        // (The fault is right behind the call: of it there is the return address alone.)
        Answer::WithoutTheCall(then) => (ctx.Rip, ctx.Rsp) = ((base + then) as u64, ctx.Rsp.wrapping_add(8)),
        // `rax` is where the answer goes, `rdx` the set's count of groups of 16 and `r9` the first of them: the end of the set, and not new.
        Answer::NameLeftOut(then) => {
            let end = (ctx.Rdx as u32).wrapping_mul(16).to_le_bytes();
            let mut said = [0u8; 17];
            said[..8].copy_from_slice(&ctx.R9.to_le_bytes());
            said[8..12].copy_from_slice(&end);
            said[12..16].copy_from_slice(&end);
            let mut wrote = 0;
            // SAFETY: the kernel checks the place, which the engine's next instructions would fill in the same way.
            let ok = unsafe { WriteProcessMemory(GetCurrentProcess(), ctx.Rax as *const _, said.as_ptr().cast(), said.len(), &mut wrote) };
            if ok == 0 || wrote != said.len() {
                return false;
            }
            ctx.Rip = (base + then) as u64;
        }
    }
    true
}

/// More answers for one place of one thread within [`TIGHT`] are a loop that does not get on.
const MOST: u32 = 4096;
const TIGHT: Duration = Duration::from_millis(100);

thread_local! {
    // (Plain data: nothing is run for it as a thread ends.) The place, since when, and how often.
    static REPEAT: Cell<(usize, Option<Instant>, u32)> = const { Cell::new((0, None, 0)) };
}

/// Counts an answer for `place` on this thread: false once it repeats without the engine getting on.
fn gets_on(place: usize, now: Instant) -> bool {
    REPEAT
        .try_with(|repeat| {
            let (last, since, times) = repeat.get();
            let again = last == place && since.is_some_and(|since| now.saturating_duration_since(since) < TIGHT);
            let (since, times) = if again { (since, times + 1) } else { (Some(now), 1) };
            repeat.set((place, since, times));
            times <= MOST
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: usize = 0x1_8000_0000;

    fn place(at: usize) -> &'static Place {
        PLACES.iter().find(|place| place.at == at).expect("a place of the table")
    }

    /// The fault `place` is for, with the other registers at a value of their own.
    fn faulting(place: &Place) -> (EXCEPTION_RECORD, CONTEXT) {
        // SAFETY: plain numbers and addresses.
        let (mut fault, mut ctx): (EXCEPTION_RECORD, CONTEXT) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        (ctx.Rax, ctx.Rcx, ctx.Rdx, ctx.Rdi, ctx.R8, ctx.R12) = (0x7777, 0x7777, 0x7777, 0x7777, 0x7777, 0x7777);
        ctx.R14 = 0x7777;
        ctx.Rip = (AT + place.at) as u64;
        fault.ExceptionAddress = ctx.Rip as *mut _;
        (fault.ExceptionCode, fault.NumberParameters) = (EXCEPTION_ACCESS_VIOLATION, 2);
        match place.fault {
            Fault::Reads(register, field) | Fault::ReadsWhere(register, field, _) => {
                *register(&mut ctx) = 0;
                fault.ExceptionInformation[1] = field as usize;
            }
            Fault::ReadsList(list, into, field) => {
                (*list(&mut ctx), *into(&mut ctx)) = (0, 0x60);
                fault.ExceptionInformation[1] = 0x60 + field as usize;
            }
            Fault::NoTable => (ctx.Rax, fault.ExceptionInformation[1]) = (0, 8),
            Fault::ReadsBehind(register, holds, field) | Fault::ReadsBehindWhere(register, holds, field, _) => {
                *register(&mut ctx) = holds;
                fault.ExceptionInformation[1] = (holds + field) as usize;
            }
            Fault::ReadsEither(register, holds, field) => {
                *register(&mut ctx) = holds[0];
                fault.ExceptionInformation[1] = (holds[0] + field) as usize;
            }
            Fault::Stop => (fault.ExceptionCode, fault.NumberParameters) = (EXCEPTION_BREAKPOINT, 1),
        }
        (fault, ctx)
    }

    fn there(_: usize, _: &Code) -> bool {
        true
    }

    /// Where the engine goes on after the fault at `at`, and what `rax` is then.
    fn goes_on(at: usize) -> (usize, u64) {
        let (fault, mut ctx) = faulting(place(at));
        assert!(answer(place(at), AT, &fault, &mut ctx, there), "{at:#x}");
        (ctx.Rip as usize - AT, ctx.Rax)
    }

    #[test]
    fn every_place_goes_on_where_the_engine_has_its_answer() {
        assert_eq!([0x33A_E9A0, 0x33A_E356].map(goes_on), [(0x33A_E9D9, 0), (0x33A_E309, 0)]);
        assert_eq!(goes_on(0x33A_DB05).0, 0x33A_DEE9);
        assert_eq!([0x131_A8C5, 0x131_A90E].map(|at| goes_on(at).0), [0x131_AB2A; 2]);
        assert_eq!([0x1BB_686B, 0x3DD_E8AD].map(|at| goes_on(at).0), [0x1BB_686C, 0x3DD_E8AE]);
        for place in PLACES.iter().filter(|place| place.group == "legs") {
            let (at, shape) = goes_on(place.at);
            assert_eq!((at, shape), (place.at, NOUGHTS.0.as_ptr() as u64), "the same read again, of noughts");
        }
        for at in [0x51C_3516, 0x51C_351F] {
            for (met, on) in [(0, 0x51C_3534), (1, 0x51C_3539), (2, 0x51C_3539)] {
                let (fault, mut ctx) = faulting(place(at));
                ctx.Rax = 0xFFFF_FFFF_0000_0000 | met;
                assert!(answer(place(at), AT, &fault, &mut ctx, there));
                assert_eq!(ctx.Rip as usize - AT, on);
            }
        }
    }

    /// Only where the table is no part of the program: a read that fails in one of its tables is something else.
    #[test]
    fn a_job_of_a_destroyed_object_is_left_out() {
        let asked = |table: usize, address: usize| {
            let (mut fault, mut ctx) = faulting(place(0x27_EFBE));
            (ctx.Rax, fault.ExceptionInformation[1]) = (table as u64, address);
            answer(place(0x27_EFBE), AT, &fault, &mut ctx, there).then_some(ctx.Rip as usize - AT)
        };
        for (table, address) in [(0, 8), (0x1000_0170_0E05_E7A0, usize::MAX), (0x2_0000_0000, 0x2_0000_0008)] {
            assert_eq!(asked(table, address), Some(0x27_EFC1), "{table:#x}");
        }
        assert_eq!(asked(AT + 0x600_0000, AT + 0x600_0008), None);
    }

    /// An object that is in none of its parent's slots stands in the first where its parts fit, and is a crash where not.
    #[test]
    fn an_object_without_a_slot_gets_the_first_where_it_fits() {
        let mut parts = [0u16; 0x50];
        parts[0x98 / 2] = 3;
        let (mut object, mut parent) = ([0u64; 0x24], [0u64; 0x6E]);
        object[0x110 / 8] = parts.as_ptr() as u64;
        for (kind, at, room, fits) in [(0xC, 0x4F1_4120, 3, true), (0xC, 0x4F1_4120, 2, false), (2, 0x4F1_3BAD, 1, true), (2, 0x4F1_3BAD, 0, false)] {
            object[0x30 / 8] = kind;
            (parent[0x358 / 8], parent[0x360 / 8]) = (room, room << 32);
            let (fault, mut ctx) = faulting(place(at));
            (ctx.Rdi, ctx.Rsi) = (object.as_ptr() as u64, parent.as_ptr() as u64);
            assert_eq!(answer(place(at), AT, &fault, &mut ctx, there), fits, "{kind:#x} {room}");
            assert_eq!(ctx.R12, if fits { NOUGHTS.0.as_ptr() as u64 } else { 0 });
        }
    }

    #[test]
    fn slot_recovery_requires_the_layout_that_faulted() {
        let mut object = [0u64; 0x24];
        let mut parent = [0u64; 0x6E];
        let mut parts = [0u16; 0x50];
        parts[0x98 / 2] = 1;
        object[0x110 / 8] = parts.as_ptr() as u64;
        // Leave room in both arrays. Neither can vouch for the other.
        parent[0x358 / 8] = 1;
        parent[0x360 / 8] = 1 << 32;
        for place in PLACES.iter().filter(|place| place.group == "slot") {
            let (fault, ctx) = faulting(place);
            let wrong = if fault.ExceptionInformation[1] == 4 { 0xC } else { 2 };
            object[0x30 / 8] = wrong;
            for ptr in [0, object.as_ptr() as u64] {
                let mut trial = ctx;
                (trial.Rdi, trial.Rsi) = (ptr, parent.as_ptr() as u64);
                assert!(!answer(place, AT, &fault, &mut trial, there), "slot +{}, readable = {}", fault.ExceptionInformation[1], ptr != 0);
                assert_eq!((trial.R12, trial.Rip), (0, ctx.Rip));
            }
        }
    }

    /// The caller hears that the name is there already, at the end of the set; without a place to say it, it is a crash.
    #[test]
    fn a_name_too_many_is_left_out() {
        let mut said = [0xFFu8; 24];
        let (fault, mut ctx) = faulting(place(0x2B2_258F));
        (ctx.Rax, ctx.Rdx, ctx.R9) = (said.as_mut_ptr() as u64, 2, 0x1234_5678);
        assert!(answer(place(0x2B2_258F), AT, &fault, &mut ctx, there));
        assert_eq!(ctx.Rip as usize - AT, 0x2B2_26F6);
        // SAFETY: read as the kernel wrote it.
        let said = unsafe { std::ptr::read_volatile(&raw const said) };
        assert_eq!(said[..8], 0x1234_5678u64.to_le_bytes());
        assert_eq!(said[8..17], [32, 0, 0, 0, 32, 0, 0, 0, 0]);
        assert_eq!(said[17..], [0xFF; 7]);
        ctx = faulting(place(0x2B2_258F)).1;
        ctx.Rax = 0;
        assert!(!answer(place(0x2B2_258F), AT, &fault, &mut ctx, there));
    }

    #[test]
    fn any_other_fault_stays_a_crash() {
        // (Those that look at more than registers have tests of their own.)
        for place in PLACES.iter().filter(|place| !matches!(place.group, "slot" | "names" | "copy")) {
            let (fault, ctx) = faulting(place);
            assert!(answer(place, AT, &fault, &mut { ctx }, there), "{:#x}", place.at);
            assert!(!answer(place, AT, &fault, &mut { ctx }, |_, _| false), "other code there");
            let refused = |change: &dyn Fn(&mut EXCEPTION_RECORD, &mut CONTEXT)| {
                let (mut fault, mut ctx) = faulting(place);
                change(&mut fault, &mut ctx);
                let now = |ctx: &CONTEXT| (ctx.Rip, ctx.Rsp, ctx.Rax, ctx.Rcx, ctx.Rdx, ctx.Rdi, ctx.R8, ctx.R12, ctx.R14);
                let before = now(&ctx);
                assert!(!answer(place, AT, &fault, &mut ctx, there), "{:#x}", place.at);
                assert_eq!(before, now(&ctx), "nothing changed");
            };
            refused(&|fault, _| fault.ExceptionFlags = 1);
            refused(&|_, ctx| ctx.Rip += 2);
            refused(&|fault, _| {
                let stop = fault.ExceptionCode == EXCEPTION_BREAKPOINT;
                (fault.ExceptionCode, fault.NumberParameters) = (if stop { EXCEPTION_ACCESS_VIOLATION } else { EXCEPTION_BREAKPOINT }, 0);
            });
            if fault.ExceptionCode == EXCEPTION_ACCESS_VIOLATION {
                refused(&|_, ctx| ctx.Rip += 1);
                refused(&|fault, _| fault.ExceptionInformation[0] = 1); // a write
                refused(&|fault, _| fault.ExceptionInformation[1] += 8);
            }
            if let Fault::Reads(register, _) | Fault::ReadsList(register, ..) | Fault::ReadsBehind(register, ..) | Fault::ReadsEither(register, ..) =
                place.fault
            {
                refused(&|_, ctx| *register(ctx) = 0x1000);
            }
            if let Fault::ReadsList(_, into, field) = place.fault {
                refused(&|fault, ctx| {
                    *into(ctx) = LIST_MOST + 0x40;
                    fault.ExceptionInformation[1] = (LIST_MOST + 0x40 + field) as usize;
                });
            }
        }
    }

    /// A new object or an old one without its part, for the one job that does not ask: the copy is left out, with the stack as it was before the call.
    /// For everybody else, and where a part was there once, it stays a crash.
    #[test]
    fn an_object_without_its_part_gets_or_gives_no_copy() {
        let asked = |holds: u64, address: u64, kind: u64, back: usize| {
            let stack = [(AT + back) as u64, 0];
            let copies: Vec<_> = PLACES.iter().filter(|place| place.group == "copy").collect();
            assert_eq!(copies.len(), 2);
            [0, 1].map(|n: usize| {
                let (mut fault, mut ctx) = faulting(copies[n]);
                (ctx.Rcx, ctx.Rdx, ctx.Rsp) = (holds, kind, stack.as_ptr() as u64);
                fault.ExceptionInformation[1] = address as usize;
                let goes = answer(copies[n], AT, &fault, &mut ctx, there);
                let (at, up) = if goes { (0x389_747D, 8) } else { (COPY_AT, 0) };
                assert_eq!((ctx.Rip, ctx.Rsp), ((AT + at) as u64, stack.as_ptr() as u64 + up));
                goes
            })
        };
        assert_eq!(asked(0x18, 0x28, 0x15, OF_THE_NEW), [true, false]);
        assert_eq!(asked(0x18, 0x28, 0x15, OF_THE_OLD), [false, true]);
        for (holds, address, kind, back) in [
            (0x18, 0x28, 0x14, OF_THE_NEW), // another kind
            (0x18, 0x28, 0x15, 0x390_E03A), // another caller
            (0, 0x10, 0x15, OF_THE_NEW),
            (0x1018, 0x1028, 0x15, OF_THE_NEW), // a part that was there once
        ] {
            assert_eq!(asked(holds, address, kind, back), [false; 2], "{holds:#x} {kind:#x} {back:#x}");
        }
    }

    /// A vehicle without the part with its items: the dirt's reads are 0x10 behind nothing and find 0; those of the look find the part as new.
    #[test]
    fn a_vehicle_without_its_items_gets_no_dirt_and_looks_as_new() {
        let noughts = NOUGHTS.0.as_ptr() as u64;
        for at in [0x96_79B9, 0x96_7AF3, 0x96_7C4E] {
            let (fault, mut ctx) = faulting(place(at));
            assert!(answer(place(at), AT, &fault, &mut ctx, there), "{at:#x}");
            assert_eq!((ctx.Rip as usize - AT, ctx.Rax), (at, noughts), "the same read again, of noughts");
        }
        assert_eq!(goes_on(0x82_D167).0, 0x82_D215);
        let new = NEW_ITEMS.0.as_ptr() as u64;
        for (at, register, holds) in [(0x374_BB68, rdi as Register, 0x10), (0x1D_B5C5, rcx, 0x60), (0x4E6_80F7, rax, 0)] {
            let (fault, mut ctx) = faulting(place(at));
            assert!(answer(place(at), AT, &fault, &mut ctx, there), "{at:#x}");
            assert_eq!((ctx.Rip as usize - AT, *register(&mut ctx)), (at, new + holds), "{at:#x}");
        }
        let word = |at: usize| NEW_ITEMS.0[at / 4];
        assert_eq!((word(0x64), f32::from_bits(word(0x1A4))), (u32::MAX, 1000.0));
        assert_eq!((word(0x20), word(0x190), word(0x324), word(0x328)), (0, 0, 0, 0));
    }

    #[test]
    fn what_else_is_gone_goes_on_where_the_engine_has_its_answer() {
        assert_eq!(goes_on(0x6E_03DB).0, 0x6E_039A);
        assert_eq!(goes_on(0x4BA_E4FB).0, 0x4BA_E5FF);
        assert_eq!(goes_on(0x501_EE55).0, 0x501_EF2C);
        // (The collector's word may have the mark alone, and nothing else.)
        for (holds, goes) in [(2u64, true), (1, false), (0x1_0000, false)] {
            let (mut fault, mut ctx) = faulting(place(0x6E_03DB));
            (ctx.Rax, fault.ExceptionInformation[1]) = (holds, holds as usize + 8);
            assert_eq!(answer(place(0x6E_03DB), AT, &fault, &mut ctx, there), goes, "{holds:#x}");
        }
        for (at, register, field) in [(0x73_6546, rax as Register, 0x1A), (0x26_EA7A, r14, 0x38), (0x26_E903, r14, 0x156)] {
            let (fault, mut ctx) = faulting(place(at));
            assert!(answer(place(at), AT, &fault, &mut ctx, there), "{at:#x}");
            assert_eq!((ctx.Rip as usize - AT, *register(&mut ctx)), (at, NOUGHTS.0.as_ptr() as u64), "the same read again, of noughts");
            assert!(field + 8 <= size_of::<Bytes>(), "{at:#x}: as far as there are noughts");
        }
    }

    #[test]
    fn a_place_that_comes_back_without_end_is_given_up() {
        let start = Instant::now();
        assert!((0..MOST).all(|_| gets_on(usize::MAX, start)));
        assert!(!gets_on(usize::MAX, start));
        assert!(gets_on(usize::MAX, start + TIGHT), "one in a while is none");
    }

    /// Each place and where it goes on begin in the code that is compared for it, or right behind it.
    #[test]
    fn the_table_is_whole() {
        assert!(PLACES.len() <= 64, "a bit each");
        for (n, place) in PLACES.iter().enumerate() {
            assert!(TITLE_FAULTS.iter().any(|(group, _)| *group == place.group), "{}", place.group);
            let twice = |other: &Place| other.at == place.at && (other.group, place.group) != ("copy", "copy");
            assert!(!PLACES[..n].iter().any(twice), "{:#x} twice", place.at);
            let mut on = match place.answer {
                Answer::At(at, _) | Answer::NameLeftOut(at) | Answer::WithoutTheCall(at) => vec![at],
                Answer::ByAnswer(none, some) => vec![none, some],
                Answer::Noughts | Answer::AsNew => vec![],
            };
            on.push(place.at);
            for (at, code) in place.code {
                assert!(code.len() <= 64);
                let begins: Vec<usize> = iced_x86::Decoder::with_ip(64, code, *at as u64, iced_x86::DecoderOptions::NONE).iter().map(|i| i.ip() as usize).collect();
                on.retain(|on| !begins.contains(on));
            }
            assert!(on.is_empty(), "{on:x?}");
        }
        assert!(TITLE_FAULTS.iter().all(|(group, _)| title_fault_code(group).next().is_some()));
    }

    /// (The one test that uses the switches.)
    #[test]
    fn a_group_is_on_only_for_its_code_and_by_itself() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        // SAFETY: memory of the test's own, for good; every place lies in it.
        let base = unsafe {
            let base = VirtualAlloc(std::ptr::null(), 0x520_0000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) as usize;
            assert_ne!(base, 0);
            for (rva, code) in ["halves", "job", "copy"].into_iter().flat_map(title_fault_code) {
                std::ptr::copy_nonoverlapping(code.as_ptr(), (base + rva) as *mut u8, code.len());
            }
            base
        };
        for (group, hash, at) in [("halves", "another build", base), ("halves", TITLE_HASH, 0), ("legs", TITLE_HASH, base), ("nothing", TITLE_HASH, base)] {
            assert!(!enable_title_faults(group, hash, at), "{group}");
        }
        let faulting = |rva: usize| {
            let (mut fault, mut ctx) = faulting(place(rva));
            (ctx.Rip, fault.ExceptionAddress) = ((base + rva) as u64, (base + rva) as *mut _);
            (fault, ctx)
        };
        let (fault, mut ctx) = faulting(0x131_A8C5);
        assert!(!recover(&fault, &mut ctx), "it is not on");
        assert!(enable_title_faults("halves", TITLE_HASH, base));
        assert!(recover(&fault, &mut ctx));
        assert_eq!(ctx.Rip as usize, base + 0x131_AB2A);
        let (job, mut ctx) = faulting(0x27_EFBE);
        assert!(!recover(&job, &mut ctx), "another group");
        assert!(enable_title_faults("job", TITLE_HASH, base));
        assert!(recover(&job, &mut ctx));
        let halves = TITLE_FAULTS.iter().position(|(group, _)| *group == "halves").unwrap();
        assert_eq!(title_faults_passed()[halves], 1);
        // Two places are for one instruction: the one that is answered goes by who asks, here about the old object.
        assert!(enable_title_faults("copy", TITLE_HASH, base));
        let stack = [(base + OF_THE_OLD) as u64, 0];
        let (mut of_copy, mut ctx) = self::faulting(place(COPY_AT));
        (ctx.Rip, of_copy.ExceptionAddress) = ((base + COPY_AT) as u64, (base + COPY_AT) as *mut _);
        (ctx.Rcx, ctx.Rdx, ctx.Rsp, of_copy.ExceptionInformation[1]) = (0x18, 0x15, stack.as_ptr() as u64, 0x28);
        assert!(recover(&of_copy, &mut ctx));
        assert_eq!((ctx.Rip as usize, ctx.Rsp), (base + 0x389_747D, stack.as_ptr() as u64 + 8));
        // Code that somebody changed meanwhile.
        // SAFETY: in the test's memory.
        unsafe { *((base + 0x131_AB2A) as *mut u8) ^= 1 };
        assert!(!recover(&fault, &mut faulting(0x131_A8C5).1));
        assert!(!enable_title_faults("halves", TITLE_HASH, base));
    }
}
