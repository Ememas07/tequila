//! Scale verified script constants at the title's script tick. Adapted from
//! EngineHook d20f72b (GPL-3.0-or-later). No script files are changed.
//! LARP_PC_SCRIPT_TIME_FIX=0 disables the entire group.

mod clock;
mod rows;
mod sites;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use clock::{Clock, Rule};
use rows::{Row, Slot};

const ROWS: &str = include_str!("script-time-rows.toml");

/// The value of each slot in this frame. An operand is one byte, so a read is
/// always inside.
static SLOTS: [AtomicU32; 256] = [const { AtomicU32::new(0) }; 256];
/// The slots of the scripts loaded so far.
static USED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Where the interpreter goes on.
static NEXT_OF_3: AtomicUsize = AtomicUsize::new(0);
static NEXT_OF_6: AtomicUsize = AtomicUsize::new(0);

/// An instruction of 3 bytes: puts slot `[rsp+30h]` on the stack as 64 bits.
/// The interpreter jumps here: `r13` leads to the stack's end, `rax`, `rcx`
/// and the flags are free, the rest is the interpreter's own.
#[unsafe(naked)]
extern "system" fn load_of_3() {
    core::arch::naked_asm!(
        "movzx eax, byte ptr [rsp + 0x30]",
        "lea rcx, [rip + {slots}]",
        "mov eax, dword ptr [rcx + rax*4]",
        "mov rcx, qword ptr [r13]",
        "mov qword ptr [rcx], rax",
        "add qword ptr [r13], 8",
        "jmp qword ptr [rip + {next}]",
        slots = sym SLOTS,
        next = sym NEXT_OF_3,
    )
}

/// An instruction of 6 bytes: the same as 32 bits; the title's code it goes
/// on with moves the stack's end.
#[unsafe(naked)]
extern "system" fn load_of_6() {
    core::arch::naked_asm!(
        "movzx eax, byte ptr [rsp + 0x30]",
        "lea rcx, [rip + {slots}]",
        "mov eax, dword ptr [rcx + rax*4]",
        "mov rcx, qword ptr [r13]",
        "mov dword ptr [rcx], eax",
        "jmp qword ptr [rip + {next}]",
        slots = sym SLOTS,
        next = sym NEXT_OF_6,
    )
}

/// The value of every slot in use.
fn fill(slots: &[Slot], clock: &Clock) {
    for slot in slots {
        if USED[usize::from(slot.number / 64)].load(Ordering::Relaxed) >> (slot.number % 64) & 1
            == 1
        {
            let place = &SLOTS[usize::from(slot.number)];
            place.store(
                slot.rule
                    .bits(slot.constant, place.load(Ordering::Relaxed), clock),
                Ordering::Relaxed,
            );
        }
    }
}

/// A script that reads slot `number` is loaded. Until the next frame it reads
/// its own constant.
fn used(number: u8) {
    USED[usize::from(number / 64)].fetch_or(1 << (number % 64), Ordering::Relaxed);
}

type Construct = unsafe extern "system" fn(*mut u8, usize) -> *mut u8;
type Update = unsafe extern "system" fn(u64) -> u64;
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static RUNNING: OnceLock<Running> = OnceLock::new();

struct Running {
    rows: Vec<Row>,
    slots: Vec<Slot>,
    update: Update,
    step: usize,
    clock: Mutex<Clock>,
}

// The detour publishes the trampoline before changing the constructor entry.
// SAFETY: called with the retail constructor's arguments, before publication.
unsafe extern "system" fn construct(program: *mut u8, context: usize) -> *mut u8 {
    // SAFETY: a verified function entry, with the register saves replayed.
    let original =
        unsafe { std::mem::transmute::<usize, Construct>(ORIGINAL.load(Ordering::Acquire)) };
    let made = unsafe { original(program, context) };
    if let Some(running) = RUNNING.get() {
        // SAFETY: the constructor returns its newly linked program.
        unsafe { correct(made, &running.rows) };
    }
    made
}

/// # Safety
/// A non-null program is the title's freshly constructed object. Its contiguous
/// code buffer belongs exclusively to this thread until the store returns.
unsafe fn correct(program: *mut u8, all: &[Row]) {
    if program.is_null() {
        return;
    }
    // SAFETY: name hash, byte count and code pointer of this retail build.
    let script = unsafe { program.add(0x10).cast::<u32>().read_unaligned() };
    let rows = rows::of(all, script);
    if rows.is_empty() {
        return;
    }
    let len = unsafe { program.add(0xf8).cast::<u32>().read_unaligned() } as usize;
    if !rows.iter().any(|row| row.code_len == len) {
        return;
    }
    let ptr = unsafe { program.add(0xe8).cast::<*mut u8>().read_unaligned() };
    if ptr.is_null() || (ptr as usize).checked_add(len).is_none() {
        return;
    }
    // SAFETY: checked the declared size before borrowing the linked buffer.
    rows::apply(
        rows,
        unsafe { std::slice::from_raw_parts_mut(ptr, len) },
        used,
    );
}

unsafe extern "system" fn update(flag: u64) -> u64 {
    let Some(running) = RUNNING.get() else {
        return 0;
    };
    // SAFETY: verified, aligned title timer, written before script dispatch.
    let step = unsafe { (running.step as *const f32).read_volatile() };
    let mut clock = running.clock.lock().unwrap_or_else(PoisonError::into_inner);
    if clock.add(step) {
        fill(&running.slots, &clock);
    }
    drop(clock);
    // SAFETY: forward the original argument and result, once, even on pause.
    unsafe { (running.update)(flag) }
}

/// The loader leaves a refused site untouched. Restore every earlier write
/// in reverse order, propagating any rollback failure to stop startup.
unsafe fn transaction(
    changes: &[super::patch_pair::SavedPatch],
    mut write: impl FnMut(usize, usize, &[u8]) -> Result<(), larp_loader::DetourError>,
) -> Result<bool, String> {
    for (index, change) in changes.iter().enumerate() {
        if let Err(error) = write(index, change.addr, &change.orig) {
            for saved in changes[..index].iter().rev() {
                // SAFETY: only previously applied sites in the idle image.
                unsafe { saved.restore() }
                    .map_err(|why| format!("script time: {error}, rollback failed: {why}"))?;
            }
            tracing::warn!(%error, "script time: keeping original code");
            return Ok(false);
        }
    }
    Ok(true)
}

/// # Safety
/// The verified retail image is mapped and idle, before any script loads.
pub(super) unsafe fn install(build: &str, base: usize) -> Result<(), String> {
    if !super::enabled("LARP_PC_SCRIPT_TIME_FIX") {
        return Ok(());
    }
    let (Some(sites), Some((mut rows, slots))) =
        (sites::parse(sites::SITES, build), rows::parse(ROWS))
    else {
        tracing::warn!("script time: unknown build or invalid tables, skipping");
        return Ok(());
    };
    if !sites.matches(base) {
        tracing::warn!("script time: unexpected retail code or dispatch table, skipping");
        return Ok(());
    }
    // EngineHook also leaves uncertain cadences and gameplay difficulty opt-in.
    let unsure = larp_core::switch::on("LARP_PC_SCRIPT_TIME_UNSURE");
    let prompt = larp_core::switch::on("LARP_PC_SCRIPT_TIME_TIRING_PROMPT");
    rows.retain(|r| match r.fix {
        rows::Fix::Timing => true,
        rows::Fix::Unsure => unsure,
        rows::Fix::TiringPrompt => prompt,
    });
    let count = rows.len();
    // SAFETY: both the call's rel32 and the target's entry were verified.
    let title = unsafe { std::mem::transmute::<usize, Update>(base + sites.update) };
    let running = Running {
        rows,
        slots,
        update: title,
        step: base + sites.step,
        clock: Mutex::new(Clock::new()),
    };
    if RUNNING.get().is_some() {
        return Ok(());
    }
    for slot in &running.slots {
        SLOTS[usize::from(slot.number)].store(slot.rule.plain(slot.constant), Ordering::Relaxed);
    }
    NEXT_OF_3.store(base + sites.next[0], Ordering::Release);
    NEXT_OF_6.store(base + sites.next[1], Ordering::Release);

    use super::patch_pair::SavedPatch;
    let mut changes: Vec<_> = sites
        .spare
        .iter()
        .map(|&(at, old)| SavedPatch {
            addr: base + at,
            orig: (base + old).to_le_bytes().to_vec(),
        })
        .collect();
    changes.push(SavedPatch {
        addr: base + sites.call.0,
        orig: sites.call.1.to_vec(),
    });
    changes.push(SavedPatch {
        addr: base + sites::CONSTRUCT,
        orig: sites::ENTRY.to_vec(),
    });
    let handlers = [
        load_of_3 as *const () as usize,
        load_of_6 as *const () as usize,
    ];
    // SAFETY: all windows, both relocated pointers and the continuation bytes
    // were compared before any write. Enable script edits last.
    let installed = unsafe {
        transaction(&changes, |index, addr, old| match index {
            0 | 1 => larp_loader::patch(addr, old, &handlers[index].to_le_bytes()),
            2 => larp_loader::call_site(addr, &sites.call.1, update as *const () as usize),
            _ => larp_loader::detour(addr, old, &[], construct as *const () as usize, &ORIGINAL),
        })
    }?;
    if installed {
        // Single-threaded startup. No title code runs until install returns.
        RUNNING
            .set(running)
            .map_err(|_| "script time: duplicate installation".to_owned())?;
        tracing::info!(rows = count, "script time: installed");
    }
    Ok(())
}
