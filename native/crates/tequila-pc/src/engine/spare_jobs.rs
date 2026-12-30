//! Room for more jobs than the title's pool has (`LARP_SPARE_JOBS`).
//!
//! What the title hands to its workers it takes from a pool of a fixed count (`+0x764A8F0`; [`super::jobpool`] is about another one), and a job goes
//! back once a worker has done it. Where the pool is empty the thread that wants one waits, up to 10,000 looks, and then the title stops itself with
//! `int3`. Workers want jobs too: one that ends a task of the crowd's hands on what is left to clean up. With the pool empty all of them come to wait
//! there, nobody is left to do a job, and none ever goes back: the picture stands, then the game ends.
//!
//! With the pool empty the job is now one of [`COUNT`] of ours, and goes back to them when it is done. The pool itself is taken from and given to by
//! the title's own code, as before. A caller that wants the job's number in the pool as well (none in the title's code) waits as before, and so do all
//! once ours are taken too. Until the first one is lent a finished job costs the stub's few saved registers and one load more.
//!
//! On by default: it only stands in for that wait. `LARP_SPARE_JOBS=0` leaves the title's code.
//!
//! From Mandy (`apps/leonida/src/spare_jobs.rs`, OreoFR, commit 6bbf821, GPL-3.0-or-later). What is wrong and where, and the bytes of the two places:
//! PengVIn 0.3.3 (`868b0c8`, `crates/pengvin-game/src/async_job_pool.rs`, joshdude, GPL-3.0-or-later).
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use super::title_code::{self, Site};

const SWITCH: &str = "LARP_SPARE_JOBS";

/// Where the title keeps the address of its pool.
const POOL_AT: usize = 0x764_A8F0;
/// In a request's flags (at 8): the caller wants the job's number in the pool as well.
const NUMBERED: u8 = 0x10;
/// The bytes of a job, and where the pool has them.
const JOB: usize = 0x130;
const STRIDE: usize = 8;

/// The look at the pool's head: `mov rax,[r12+20h]; cmp eax,1FFFEh; je` to the wait.
const LOOK: Site = Site { at: 0x5_4907, bytes: &[0x49, 0x8B, 0x44, 0x24, 0x20, 0x3D, 0xFE, 0xFF, 0x01, 0x00, 0x74, 0x6F] };
/// The wait for a job, whole. Its first instruction, `mov [rsp+28h],r14`, is replaced; the pool is in `r12` there, the request in `rsi`. Behind it the
/// title goes on with its job in `rbx`.
#[rustfmt::skip]
const WAIT: Site = Site {
    at: 0x5_4982,
    bytes: &[
        0x4C, 0x89, 0x74, 0x24, 0x28, 0x48, 0x89, 0x7C, 0x24, 0x30, 0x31, 0xFF, 0x44, 0x8D, 0x77, 0x01, 0x41, 0xF6, 0xC6, 0x0F, 0x74, 0x07, 0xE8, 0x83, 0x6C, 0xEF,
        0x04, 0xEB, 0x0A, 0xB9, 0x01, 0x00, 0x00, 0x00, 0xE8, 0xF7, 0xA2, 0x8D, 0x00, 0x49, 0x8B, 0x44, 0x24, 0x20, 0x3D, 0xFE, 0xFF, 0x01, 0x00, 0x74, 0x55, 0x4D,
        0x8B, 0x4C, 0x24, 0x28, 0x89, 0xC2, 0x49, 0x89, 0xC0, 0x89, 0xC1, 0x4D, 0x21, 0xE8, 0x45, 0x8B, 0x0C, 0x91, 0x41, 0x81, 0xE1, 0xFF, 0xFF, 0x01, 0x00, 0x4D,
        0x09, 0xC1, 0xF0, 0x4D, 0x0F, 0xB1, 0x4C, 0x24, 0x20, 0x75, 0xD3, 0xF0, 0x41, 0xFF, 0x44, 0x24, 0x10, 0x41, 0x8B, 0x44, 0x24, 0x30, 0x4D, 0x8B, 0x44, 0x24,
        0x28, 0x41, 0x09, 0x04, 0x90, 0x49, 0x8B, 0x1C, 0x24, 0x41, 0x8B, 0x44, 0x24, 0x08, 0x48, 0x85, 0xDB, 0x74, 0x08, 0x49, 0x83, 0x7C, 0x24, 0x18, 0x00, 0x75,
        0x1D, 0x48, 0x85, 0xDB, 0x75, 0x2B, 0x81, 0xFF, 0x10, 0x27, 0x00, 0x00, 0x44, 0x89, 0xF7, 0x0F, 0x82, 0x75, 0xFF, 0xFF, 0xFF, 0xCC, 0x44, 0x89, 0xF7, 0xE9,
        0x6C, 0xFF, 0xFF, 0xFF, 0x0F, 0xAF, 0xC1, 0x4C, 0x89, 0xE1, 0x48, 0x01, 0xC3, 0x48, 0x89, 0xDA, 0xE8, 0xFD, 0x75, 0xFF, 0xFF, 0xEB, 0x06, 0x0F, 0xAF, 0xC1,
        0x48, 0x01, 0xC3, 0x48, 0x8B, 0x7C, 0x24, 0x30, 0x4C, 0x8B, 0x74, 0x24, 0x28,
    ],
};
const WAIT_FIRST: usize = 5;
/// What gives the job in `rsi` back to the pool, whole. Its first instruction, the load of the pool into `rcx`, is replaced.
#[rustfmt::skip]
const GIVE: Site = Site {
    at: 0x256_FD63,
    bytes: &[
        0x48, 0x8B, 0x0D, 0x86, 0xAB, 0x0D, 0x05, 0x48, 0x89, 0xF0, 0x31, 0xD2, 0x41, 0xB9, 0x00, 0x00, 0xFE, 0xFF, 0x48, 0x2B, 0x01, 0x44, 0x8B, 0x41, 0x08, 0x49,
        0xF7, 0xF0, 0x48, 0x89, 0xC2, 0x48, 0x8B, 0x41, 0x28, 0x41, 0x89, 0xD0, 0x46, 0x23, 0x0C, 0x80, 0x41, 0x09, 0xD1, 0x81, 0xE2, 0xFF, 0xFF, 0x01, 0x00, 0x81,
        0xCA, 0x00, 0x00, 0x02, 0x00, 0x41, 0x8D, 0x81, 0x00, 0x00, 0x02, 0x00, 0x41, 0x81, 0xF9, 0x00, 0x00, 0xFE, 0xFF, 0x0F, 0x42, 0xD0, 0x48, 0x8B, 0x41, 0x20,
        0xF0, 0xFF, 0x49, 0x10, 0x41, 0x89, 0xD0, 0x81, 0xE2, 0xFF, 0xFF, 0x01, 0x00, 0x41, 0x81, 0xE0, 0x00, 0x00, 0xFE, 0xFF, 0x4C, 0x8B, 0x59, 0x28, 0x49, 0x89,
        0xC1, 0x41, 0x89, 0xC2, 0x41, 0x81, 0xE2, 0xFF, 0xFF, 0x01, 0x00, 0x4D, 0x21, 0xF1, 0x4D, 0x01, 0xF9, 0x45, 0x09, 0xC2, 0x49, 0x09, 0xD1, 0x45, 0x89, 0x14,
        0x93, 0xF0, 0x4C, 0x0F, 0xB1, 0x49, 0x20, 0x75, 0xD7, 0x48, 0x83, 0x79, 0x18, 0x00, 0x75, 0x2A,
    ],
};
const GIVE_FIRST: usize = 7;

const SITES: [&Site; 3] = [&LOOK, &WAIT, &GIVE];

/// The call `call_stub` writes. What is left of a longer instruction becomes no-ops behind it, so this, and not that instruction's end, is where ours
/// returns to. (Mandy counts from the instruction's end: two bytes too few for the second place, which lands on the title's last jump, to a call that
/// tells of a job given back.)
const CALL: usize = 5;
/// How far behind the two places the title goes on, from where they return to.
const TAKEN: usize = WAIT.bytes.len() - CALL;
const GIVEN: usize = GIVE.bytes.len() - CALL;

const COUNT: usize = 16_384;
/// A job's place, on a cache line of its own as the pool's are.
const PLACE: usize = JOB.next_multiple_of(64);

/// Where the title's pool is named.
static POOL: AtomicUsize = AtomicUsize::new(0);
/// The first place, once a job was wanted; 0 before.
static FIRST: AtomicUsize = AtomicUsize::new(0);
/// Jobs handed out.
static LENT: AtomicU64 = AtomicU64::new(0);

/// Those that came back, and how many were ever taken from the end.
struct Places {
    back: Vec<u32>,
    used: usize,
}

static PLACES: Mutex<Places> = Mutex::new(Places { back: Vec::new(), used: 0 });

fn places() -> MutexGuard<'static, Places> {
    PLACES.lock().unwrap_or_else(|e| e.into_inner())
}

impl Places {
    fn take(&mut self) -> Option<usize> {
        if let Some(place) = self.back.pop() {
            return Some(place as usize);
        }
        (self.used < COUNT).then(|| {
            self.used += 1;
            self.used - 1
        })
    }
}

/// A job of ours for the title, whose pool is `pool`: 0 with none left, or for jobs longer than the known ones.
unsafe extern "system" fn lend(pool: *const u8) -> usize {
    // SAFETY: the title's pool, whose jobs' bytes are a word of it.
    let stride = unsafe { pool.add(STRIDE).cast::<u32>().read() } as usize;
    if stride > PLACE {
        return 0;
    }
    let mut places = places();
    let mut first = FIRST.load(Ordering::Acquire);
    if first == 0 {
        // (Zeroed memory of this size comes from the system untouched: only the places used are ever in RAM.)
        let room = std::alloc::Layout::from_size_align(COUNT * PLACE, 64).expect("a plain layout");
        // SAFETY: not of size 0.
        first = unsafe { std::alloc::alloc_zeroed(room) } as usize;
        if first == 0 {
            return 0;
        }
        FIRST.store(first, Ordering::Release);
    }
    let Some(place) = places.take() else { return 0 };
    LENT.fetch_add(1, Ordering::Relaxed);
    first + place * PLACE
}

/// A job is done: whether it was one of ours, which is then free again.
extern "system" fn take_back(job: usize) -> bool {
    let first = FIRST.load(Ordering::Acquire);
    if first == 0 || !(first..first + COUNT * PLACE).contains(&job) {
        return false;
    }
    places().back.push(((job - first) / PLACE) as u32);
    true
}

/// Where the title begins to wait for a job, in place of `mov [rsp + 0x28], r14`. The pool is in `r12`, the request in
/// `rsi`; with a job of ours in `rbx` the title goes on behind its wait. It has its stack on 16 bytes here, and nothing
/// in the registers a call may change.
#[unsafe(naked)]
unsafe extern "system" fn wanted() {
    core::arch::naked_asm!(
        "test byte ptr [rsi + 8], {numbered}",
        "jnz 2f",
        "sub rsp, 0x28",
        "mov rcx, r12",
        "call {lend}",
        "add rsp, 0x28",
        "test rax, rax",
        "jz 2f",
        "mov rbx, rax",
        "add qword ptr [rsp], {taken}",
        "ret",
        "2:",
        "mov qword ptr [rsp + 0x30], r14", // (its own place, behind this call's way back)
        "ret",
        numbered = const NUMBERED,
        lend = sym lend,
        taken = const TAKEN,
    )
}

/// Where the title gives the job in `rsi` back, in place of the load of its pool into `rcx`. One of ours never was in
/// the pool: the title goes on behind it. Every register a call may change is as it was but `rcx`, which the instruction
/// itself writes.
#[unsafe(naked)]
unsafe extern "system" fn done() {
    core::arch::naked_asm!(
        "sub rsp, 0xb8",
        "mov qword ptr [rsp + 0x20], rax",
        "mov qword ptr [rsp + 0x28], rdx",
        "mov qword ptr [rsp + 0x30], r8",
        "mov qword ptr [rsp + 0x38], r9",
        "mov qword ptr [rsp + 0x40], r10",
        "mov qword ptr [rsp + 0x48], r11",
        "movups xmmword ptr [rsp + 0x50], xmm0",
        "movups xmmword ptr [rsp + 0x60], xmm1",
        "movups xmmword ptr [rsp + 0x70], xmm2",
        "movups xmmword ptr [rsp + 0x80], xmm3",
        "movups xmmword ptr [rsp + 0x90], xmm4",
        "movups xmmword ptr [rsp + 0xa0], xmm5",
        "mov rcx, rsi",
        "call {take_back}",
        "mov ecx, eax",
        "mov rax, qword ptr [rsp + 0x20]",
        "mov rdx, qword ptr [rsp + 0x28]",
        "mov r8, qword ptr [rsp + 0x30]",
        "mov r9, qword ptr [rsp + 0x38]",
        "mov r10, qword ptr [rsp + 0x40]",
        "mov r11, qword ptr [rsp + 0x48]",
        "movups xmm0, xmmword ptr [rsp + 0x50]",
        "movups xmm1, xmmword ptr [rsp + 0x60]",
        "movups xmm2, xmmword ptr [rsp + 0x70]",
        "movups xmm3, xmmword ptr [rsp + 0x80]",
        "movups xmm4, xmmword ptr [rsp + 0x90]",
        "movups xmm5, xmmword ptr [rsp + 0xa0]",
        "add rsp, 0xb8",
        "test cl, cl",
        "jnz 2f",
        "mov rcx, qword ptr [rip + {pool}]",
        "mov rcx, qword ptr [rcx]",
        "ret",
        "2:",
        "add qword ptr [rsp], {given}",
        "ret",
        take_back = sym take_back,
        pool = sym POOL,
        given = const GIVEN,
    )
}

/// `jmp [rip+0]`, and the address.
fn jump_to(code: usize) -> [u8; 14] {
    let mut stub = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    stub[6..].copy_from_slice(&code.to_le_bytes());
    stub
}

/// What there is to say since the last time: the first, then each doubling. For the one thread that asks now and then.
pub(crate) fn notice() -> Option<String> {
    static TOLD: AtomicU64 = AtomicU64::new(0);
    let (told, n) = (TOLD.load(Ordering::Relaxed), LENT.load(Ordering::Relaxed));
    if n == told || n < 2 * told {
        return None;
    }
    TOLD.store(n, Ordering::Relaxed);
    Some(format!("the engine: its pool of jobs was empty; {n} of ours stood in so far ({SWITCH})"))
}

/// # Safety
/// `base` is where the program of this build is mapped, and nothing of it runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract.
    unsafe { title_code::compare(base, &SITES) }?;
    POOL.store(base + POOL_AT, Ordering::Relaxed);
    // (The way back first: without it no job of ours may go out. With it alone nothing is another.)
    for (site, first, ours) in [(&GIVE, GIVE_FIRST, done as *const () as usize), (&WAIT, WAIT_FIRST, wanted as *const () as usize)] {
        // SAFETY: one whole instruction each, compared above and entered at its start alone; what stands in for it does what it did, or goes on where
        // the title does with a job.
        unsafe { larp_loader::call_stub(base + site.at, &site.bytes[..first], &jump_to(ours)) }.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    let without = "with the pool empty the game waits, and then stops itself";
    // SAFETY: by contract.
    title_code::guard(SWITCH, "jobs of ours for an empty pool of jobs", without, || unsafe { place(base) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    #[repr(C)]
    struct Pool {
        jobs: usize,
        stride: u32,
    }

    /// Calls `code` as the title's two places do, with `rsi` and `r12` as given: `rbx` and `rcx` after it, and where it
    /// came back to: 0 behind the call, 1 so many bytes (`far`) further on.
    fn called(code: usize, far: usize, rsi: usize, r12: usize) -> (usize, usize, u32, u64) {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
        // call rax; mov r8d, 0; ret, and at `far` behind the call: mov r8d, 1; ret
        let mut page = vec![0xFF, 0xD0, 0x41, 0xB8, 0, 0, 0, 0, 0xC3];
        page.resize(2 + far, 0xCC);
        page.extend([0x41, 0xB8, 1, 0, 0, 0, 0xC3]);
        let (rbx, rcx, way, kept): (usize, usize, u64, u64);
        // SAFETY: a page of the test's own (kept), run with an aligned stack that has room above it for the title's store.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), page.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            assert!(!at.is_null());
            std::ptr::copy_nonoverlapping(page.as_ptr(), at, page.len());
            std::arch::asm!(
                "push rbx",
                "push rsi",
                "push rbp",
                "mov rbp, rsp",
                "and rsp, -16",
                "sub rsp, 0x48", // (the page is called too: its own call has the stack on 16 bytes)
                "xor ebx, ebx",
                "mov rsi, r9",
                "mov r14, r10",
                "mov qword ptr [rsp + 0x20], 0",
                "call r11",
                "mov r9, rbx",
                "mov r10, qword ptr [rsp + 0x20]",
                "mov rsp, rbp",
                "pop rbp",
                "pop rsi",
                "pop rbx",
                inout("rax") code => _,
                inout("r9") rsi => rbx,
                inout("r10") 0x5678_u64 => kept,
                inout("r11") at => _,
                in("r12") r12,
                out("r14") _,
                out("rcx") rcx,
                out("r8") way,
                out("rdx") _,
                out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm4") _, out("xmm5") _,
            );
        }
        (rbx, rcx, way as u32, kept)
    }

    /// One test, as all have the same places.
    #[test]
    fn an_empty_pool_lends_ours_and_each_comes_back_once() {
        let pool = Pool { jobs: 0x1000, stride: JOB as u32 };
        let pool_at = &raw const pool as usize;
        POOL.store(&raw const pool_at as usize, Ordering::Relaxed);
        let (plain, numbered) = ([0u64, 0], [0u64, u64::from(NUMBERED)]);
        let want = |request: &[u64; 2]| called(wanted as *const () as usize, TAKEN, request.as_ptr() as usize, pool_at);
        let give = |job: usize| called(done as *const () as usize, GIVEN, job, pool_at);

        // A job of the pool's own goes back to it by the title's code, whose first load is done.
        assert_eq!((give(0x1130).1, give(0x1130).2), (pool_at, 0));
        // One that wants its number waits, and the title's store is done.
        let (rbx, _, way, kept) = want(&numbered);
        assert_eq!((rbx, way, kept), (0, 0, 0x5678));

        let (a, _, way, _) = want(&plain);
        assert!(way == 1 && a != 0 && a.is_multiple_of(64));
        let (b, _, _, _) = want(&plain);
        assert!(a.abs_diff(b) >= JOB);
        assert_eq!(give(a).2, 1, "behind the title's own giving back");
        assert_eq!(want(&plain).0, a, "and is free again");
        assert!(notice().is_some_and(|said| said.contains("3 of ours")));

        // All of them, each once, and then the title's own wait.
        let mut all: Vec<usize> = (2..COUNT).map(|_| want_fast(pool_at)).chain([a, b]).collect();
        all.sort_unstable();
        assert!(all.windows(2).all(|w| w[1] - w[0] >= JOB) && all[0] != 0);
        assert_eq!(want(&plain).2, 0);
        assert!(all.iter().all(|&job| take_back(job)));
        assert!(!take_back(all[COUNT - 1] + PLACE), "one past the last is not ours");

        let other = Pool { jobs: 0, stride: 0x1000 };
        // SAFETY: the test's own pool.
        assert_eq!(unsafe { lend((&raw const other).cast()) }, 0, "another build's longer job");
        let _ = pool.jobs + other.jobs;
        a_lent_job_never_reaches_the_titles_list();
    }

    /// The title's two blocks themselves, run in an image with ours in place. (Part of the test above, as both use the same places.)
    fn a_lent_job_never_reaches_the_titles_list() {
        const EMPTY: u64 = 0x1_FFFE;
        let jump = |from: usize, to: usize| {
            let mut code = vec![0xE9];
            code.extend(((to as i64 - (from + 5) as i64) as i32).to_le_bytes());
            code
        };
        let image = Image::new(&SITES);
        // (pool, request) -> job: push rbx; push rsi; push r12; push r13; sub rsp, 48h; mov r12, rcx; mov rsi, rdx; jmp to the wait
        let take = WAIT.at - 0x100;
        let mut code = vec![0x53, 0x56, 0x41, 0x54, 0x41, 0x55, 0x48, 0x83, 0xEC, 0x48, 0x49, 0x89, 0xCC, 0x48, 0x89, 0xD6];
        code.extend(jump(take + code.len(), WAIT.at));
        image.write(take, &code);
        // mov rax, rbx; add rsp, 48h; pop r13; pop r12; pop rsi; pop rbx; ret
        image.write(WAIT.at + WAIT.bytes.len(), &[0x48, 0x89, 0xD8, 0x48, 0x83, 0xC4, 0x48, 0x41, 0x5D, 0x41, 0x5C, 0x5E, 0x5B, 0xC3]);
        // (job): push rsi; push r14; push r15; sub rsp, 50h; mov rsi, rcx; mov r14, FFFFFFFF00000000h; mov r15, 100000000h; jmp to the giving back
        let give = GIVE.at - 0x100;
        let mut code = vec![0x56, 0x41, 0x56, 0x41, 0x57, 0x48, 0x83, 0xEC, 0x50, 0x48, 0x89, 0xCE];
        code.extend([0x49, 0xBE, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x49, 0xBF, 0, 0, 0, 0, 1, 0, 0, 0]);
        code.extend(jump(give + code.len(), GIVE.at));
        image.write(give, &code);
        // add rsp, 50h; pop r15; pop r14; pop rsi; ret
        image.write(GIVE.at + GIVE.bytes.len(), &[0x48, 0x83, 0xC4, 0x50, 0x41, 0x5F, 0x41, 0x5E, 0x5E, 0xC3]);
        // SAFETY: the test's own image, which nothing runs yet.
        unsafe { place(image.base) }.unwrap();

        let mut jobs = vec![0u8; 2 * JOB];
        let mut marks = [0x1_FFFFu32; 2];
        // Jobs, their size and how many, those taken, nobody who counts, the first free one (none), marks, a mark.
        let mut pool = [jobs.as_mut_ptr() as u64, 2 << 32 | JOB as u64, 2, 0, EMPTY, marks.as_mut_ptr() as u64, 0x1_FFFF];
        let pool_at = &raw mut pool;
        let marks_at = &raw mut marks;
        image.write(POOL_AT, &(pool_at as u64).to_le_bytes());
        // SAFETY: the pool and its marks above, which the code changes through their addresses.
        let now = || unsafe { (pool_at.read_volatile(), marks_at.read_volatile()) };
        // SAFETY: the code above, with the signatures it is written for.
        let (take, give) = unsafe {
            (
                std::mem::transmute::<usize, extern "system" fn(usize, *const u64) -> usize>(image.base + take),
                std::mem::transmute::<usize, extern "system" fn(usize)>(image.base + give),
            )
        };
        let request = [0u64, 0];
        let was = now();
        let job = take(pool_at as usize, request.as_ptr());
        let first = FIRST.load(Ordering::Relaxed);
        assert!((first..first + COUNT * PLACE).contains(&job));
        assert_eq!(now(), was, "nothing was taken from the title's");
        give(job);
        assert_eq!(now(), was, "nor given to it");
        assert_eq!(take(pool_at as usize, request.as_ptr()), job, "it is ours again");
        give(job);
        // The title's second job does go back to it: one fewer is taken, and it is the first free one.
        give(jobs.as_ptr() as usize + JOB);
        let is = now();
        assert_eq!((is.0[2], is.0[4] & 0x1_FFFF, is.1[1] & 0x1_FFFF), (1, 1, EMPTY as u32));
        assert_eq!(is.1[0], 0x1_FFFF);
    }

    fn want_fast(pool: usize) -> usize {
        // SAFETY: the test's own pool.
        unsafe { lend(pool as *const u8) }
    }

    #[test]
    fn other_code_changes_nothing() {
        Image::new(&SITES).refuses_other_code(&SITES, place);
    }

    #[test]
    fn the_first_instructions_are_whole_and_name_the_pool() {
        assert_eq!((WAIT.at + WAIT.bytes.len(), GIVE.at + GIVE.bytes.len()), (0x5_4A45, 0x256_FDF5));
        assert_eq!((WAIT.at + CALL + TAKEN, GIVE.at + CALL + GIVEN), (0x5_4A45, 0x256_FDF5));
        assert_eq!(LOOK.at + LOOK.bytes.len() + usize::from(LOOK.bytes[11]), WAIT.at);
        assert_eq!(WAIT.bytes[..WAIT_FIRST], [0x4C, 0x89, 0x74, 0x24, 0x28]);
        let pool = i32::from_le_bytes(GIVE.bytes[3..7].try_into().unwrap());
        assert_eq!((GIVE.at + GIVE_FIRST).wrapping_add_signed(pool as isize), POOL_AT);
    }

    /// Nothing branches into the two instructions that are replaced. (All of both blocks is compared, so this holds for the program.)
    #[test]
    fn the_two_places_are_entered_at_their_start_alone() {
        use iced_x86::{Decoder, DecoderOptions};
        for (site, first) in [(&WAIT, WAIT_FIRST), (&GIVE, GIVE_FIRST)] {
            let inside = site.at as u64 + 1..(site.at + first) as u64;
            let mut end = 0;
            for i in Decoder::with_ip(64, site.bytes, site.at as u64, DecoderOptions::NONE) {
                assert!(!i.is_invalid() && !inside.contains(&i.near_branch64()) && !inside.contains(&i.ip()));
                end = i.next_ip();
            }
            assert_eq!(end, (site.at + site.bytes.len()) as u64);
        }
    }
}
