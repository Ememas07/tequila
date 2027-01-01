use super::rows::parse;
use super::*;

/// The slots and the ways on are the process's: one test at a time.
static ONE: Mutex<()> = Mutex::new(());

fn after(rate: f64, frames: usize) -> Clock {
    let mut clock = Clock::new();
    (0..frames).for_each(|_| {
        clock.add((1.0 / rate) as f32);
    });
    clock
}

fn float(rule: Rule, constant: f32, clock: &Clock) -> f32 {
    f32::from_bits(rule.bits(constant, 0, clock))
}

#[test]
fn at_30_frames_a_second_every_shipped_slot_is_the_scripts_own_constant() {
    let (_, slots) = parse(ROWS).unwrap();
    // As the title's limiter keeps it: a little more than the exact step.
    for rate in [30.0, 29.95] {
        for frames in [0, 1, 7, 600, 20_000] {
            let clock = after(rate, frames);
            for Slot {
                number,
                rule,
                constant,
            } in &slots
            {
                let plain = rule.plain(*constant);
                assert_eq!(
                    rule.bits(*constant, plain, &clock),
                    plain,
                    "slot {number} at {rate} after {frames}"
                );
            }
        }
    }
}

#[test]
fn a_count_lasts_as_long_at_every_rate() {
    for (rate, ten, hundred) in [
        (15.0, 5, 50),
        (30.0, 10, 100),
        (60.0, 20, 200),
        (120.0, 40, 400),
        (240.0, 80, 800),
    ] {
        let clock = after(rate, 9000);
        assert_eq!(
            (
                Rule::Count.bits(10.0, 0, &clock),
                Rule::Count.bits(100.0, 0, &clock)
            ),
            (ten, hundred),
            "{rate}"
        );
    }
}

#[test]
fn one_long_frame_is_one_long_frame_of_the_wait() {
    // At 120 a second, a frame of 1/15 s in the last third of a second: the
    // wait has 33 frames, not five.
    let mut clock = after(120.0, 1000);
    clock.add(1.0 / 15.0);
    (0..10).for_each(|_| {
        clock.add(1.0 / 120.0);
    });
    assert_eq!(Rule::Count.bits(10.0, 0, &clock), 33);
    (0..40).for_each(|_| {
        clock.add(1.0 / 120.0);
    });
    assert_eq!(Rule::Count.bits(10.0, 0, &clock), 40);
}

#[test]
fn a_mark_stands_still_while_the_rate_wavers() {
    let clock = after(120.0, 1000);
    assert_eq!(Rule::Mark.bits(20.0, 20, &clock), 80);
    assert_eq!(Rule::Mark.bits(20.0, 76, &clock), 76);
    assert_eq!(Rule::Mark.bits(20.0, 72, &clock), 72);
    assert_eq!(Rule::Mark.bits(20.0, 71, &clock), 80);
}

#[test]
fn steps_shares_and_factors_add_up_to_the_same_in_a_second() {
    for rate in [20.0f64, 60.0, 120.0, 240.0] {
        let clock = after(rate, 10);
        let (mut sum, mut left, mut speed) = (0.0f64, 1.0f64, 1.0f64);
        for _ in 0..rate as usize {
            sum += f64::from(float(Rule::Step, 0.03, &clock));
            left *= 1.0 - f64::from(float(Rule::Share, 0.125, &clock));
            speed *= f64::from(float(Rule::Power, 0.8, &clock));
        }
        assert!((sum - 0.9).abs() < 1e-4, "{rate}: {sum}");
        assert!(
            (left / 0.875f64.powi(30) - 1.0).abs() < 1e-3,
            "{rate}: {left}"
        );
        assert!(
            (speed / 0.8f64.powi(30) - 1.0).abs() < 1e-3,
            "{rate}: {speed}"
        );
    }
}

#[test]
fn what_is_no_step_is_left_out() {
    let mut clock = after(120.0, 1000);
    let before = Rule::Step.bits(0.1, 0, &clock);
    for step in [
        0.0,
        -1.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        0.1,
        0.9,
        1.0,
        120.0,
        f32::MAX,
    ] {
        assert!(!clock.add(step));
        assert_eq!(Rule::Step.bits(0.1, 0, &clock), before);
    }
    assert_eq!(Rule::Count.bits(10.0, 0, &clock), 40);
}

#[test]
fn only_the_slots_of_loaded_scripts_are_worked_out() {
    let _one = ONE.lock().unwrap();
    let slots = [
        Slot {
            number: 200,
            rule: Rule::Count,
            constant: 10.0,
        },
        Slot {
            number: 201,
            rule: Rule::Count,
            constant: 10.0,
        },
    ];
    slots
        .iter()
        .for_each(|slot| SLOTS[usize::from(slot.number)].store(10, Ordering::Relaxed));
    used(201);
    fill(&slots, &after(120.0, 1000));
    assert_eq!(
        (
            SLOTS[200].load(Ordering::Relaxed),
            SLOTS[201].load(Ordering::Relaxed)
        ),
        (10, 40)
    );
}

/// Runs one of our instructions as the interpreter does: a jump, the operand
/// at `[rsp+30h]`, `r13` on the pointer to the stack's end. The way on comes
/// back here.
#[unsafe(naked)]
extern "system" fn interpret(_code: usize, _operand: u64, _end: *mut *mut u64) {
    core::arch::naked_asm!(
        "push r13",
        "sub rsp, 0x40",
        "mov qword ptr [rsp + 0x30], rdx",
        "mov r13, r8",
        "lea rax, [rip + 2f]",
        "mov qword ptr [rip + {three}], rax",
        "mov qword ptr [rip + {six}], rax",
        "jmp rcx",
        "2:",
        "add rsp, 0x40",
        "pop r13",
        "ret",
        three = sym NEXT_OF_3,
        six = sym NEXT_OF_6,
    )
}

#[test]
fn the_two_instructions_put_their_slot_on_the_stack() {
    let _one = ONE.lock().unwrap();
    const FULL: u64 = 0xAAAA_AAAA_AAAA_AAAA;
    SLOTS[250].store(0x8123_4567, Ordering::Relaxed);
    let run = |code: extern "system" fn()| {
        let mut stack = [FULL; 4];
        let start = &raw mut stack[1];
        let mut end = start;
        // The bytes after the operand are those of the next instructions.
        interpret(
            code as *const () as usize,
            0xFFFF_FFFF_FFFF_FF00 | 250,
            &mut end,
        );
        // SAFETY: both point into `stack`.
        (stack, unsafe { end.offset_from(start) })
    };
    assert_eq!(
        run(load_of_3),
        ([FULL, 0x8123_4567, FULL, FULL], 1),
        "64 bits, and the stack grows"
    );
    assert_eq!(
        run(load_of_6),
        ([FULL, 0xAAAA_AAAA_8123_4567, FULL, FULL], 0),
        "32 bits; the title's code moves the end"
    );
}

#[test]
fn a_slot_and_its_edits_belong_together() {
    let row = |edits: &str| {
        format!(
            "[[row]]\nfix = \"fix_script_time\"\nscript = 1\ncode_len = 64\nfunction = 0\nfunction_len = 64\nblake3 = \"{}\"\nedits = [{edits}]\n",
            "0".repeat(64)
        )
    };
    let slot = |number: u8, rule: &str, constant: &str| {
        format!("[[slot]]\nnumber = {number}\nrule = \"{rule}\"\nconstant = {constant}\n")
    };
    let three = "{ at = 0, from = \"b93e77\", to = \"e85e85\", slot = 0 }";
    let good = [slot(0, "count", "10.0"), row(three)].concat();
    let (rows, slots) = parse(&good).expect("a slot and its edit");
    assert_eq!(
        (rows[0].slots().collect::<Vec<_>>(), slots),
        (
            vec![0],
            vec![Slot {
                number: 0,
                rule: Rule::Count,
                constant: 10.0
            }]
        )
    );
    let two = |second: &str| {
        [
            slot(0, "count", "10.0"),
            slot(1, "share", "0.5"),
            row(&format!("{three}, {second}")),
        ]
        .concat()
    };
    assert!(
        parse(&two(
            "{ at = 8, from = \"f6c200000000\", to = \"ef4d84000000\", slot = 1 }"
        ))
        .is_some()
    );
    for (what, text) in [
        ("no slot", row(three)),
        (
            "a slot no edit reads",
            [
                slot(0, "count", "10.0"),
                slot(1, "count", "2.0"),
                row(three),
            ]
            .concat(),
        ),
        (
            "the same number twice",
            [
                slot(0, "count", "10.0"),
                slot(0, "count", "10.0"),
                row(three),
            ]
            .concat(),
        ),
        ("no rule", good.replace("count", "guess")),
        ("half an update", good.replace("10.0", "10.5")),
        ("too long for the clock", good.replace("10.0", "501.0")),
        (
            "a share of all",
            [slot(0, "share", "1.0"), row(three)].concat(),
        ),
        (
            "a step of nothing",
            [slot(0, "step", "0.0"), row(three)].concat(),
        ),
        ("another instruction", good.replace("e85e85", "b93e85")),
        (
            "ours without its slot",
            [
                slot(0, "count", "10.0"),
                row(&three.replace(", slot = 0", "")),
            ]
            .concat(),
        ),
        (
            "another length",
            good.replace("b93e77", "b93e7700")
                .replace("e85e85", "e85e8500"),
        ),
        (
            "one operand for two slots",
            two("{ at = 8, from = \"f6c200000000\", to = \"ef4d85000000\", slot = 1 }"),
        ),
        (
            "two operands for one slot",
            two(
                "{ at = 8, from = \"b93e00\", to = \"e85e84\", slot = 0 }, { at = 16, from = \"b93e00\", to = \"e85e83\", slot = 1 }",
            ),
        ),
    ] {
        assert!(parse(&text).is_none(), "{what}");
    }
}

#[test]
fn smallest_step_and_longest_timer_survive_history_wrap() {
    let mut clock = after(3000.0, 70_000);
    assert_eq!(Rule::Count.bits(500.0, 0, &clock), 50_000);
    assert!(clock.add(f32::MIN_POSITIVE));
    assert!((float(Rule::Step, 1.0, &clock) - 0.01).abs() < 1e-6);
    assert!(clock.add(1.0 / 15.0));
    assert_eq!(float(Rule::Step, 1.0, &clock), 2.0);
}

#[test]
fn retail_tables_are_complete_and_strict() {
    let (rows, slots) = parse(ROWS).unwrap();
    assert_eq!(slots.len(), 44);
    assert_eq!(rows.len(), 60);
    let default: Vec<_> = rows.iter().filter(|r| r.fix == rows::Fix::Timing).collect();
    assert_eq!(default.len(), 42);
    assert_eq!(default.iter().flat_map(|r| r.slots()).count(), 69);
    assert_eq!(
        rows.iter()
            .filter(|r| r.fix == rows::Fix::TiringPrompt)
            .count(),
        1
    );
    for bad in [
        ROWS.replacen("fix_script_time", "other", 1),
        ROWS.replacen("0x3cb32", "0x3c51c", 1),
        ROWS.replacen("0x9300", "0x92ed", 1),
        ROWS.replacen("0x3c51d", "0xffffffffffffffff", 1),
        ROWS.replacen("449215", "1", 1),
        ROWS.replacen("b93e77", "b93e7", 1),
        ROWS.replacen("b93e77", "b93exx", 1),
        ROWS.replacen("b93e77", "e85e85", 1),
        ROWS.replacen("b93e77", "b93e7700", 1),
        ROWS.replacen("0.001", "NaN", 1),
        format!("{ROWS}\nunknown = 1"),
    ] {
        assert!(parse(&bad).is_none());
    }

    let build = crate::title::BUILD;
    let s = sites::SITES;
    assert!(sites::parse(s, "other").is_none());
    for bad in [
        s.replace("0x3dec110", "0x3dec111"),
        s.replace("0xa943774", "0xa943778"),
        s.replace("264", "530"),
        s.replace("e874f03f01", "e974f03f01"),
        s.replace("0x3de263c", "0xffffffffffffffff"),
        s.replace("next_of_6", "next_of_3"),
        format!("{s}\n[[site]]"),
    ] {
        assert!(sites::parse(&bad, build).is_none());
    }
}

#[test]
fn link_checks_length_digest_and_every_old_byte_before_editing() {
    let code = [0xb9, 0x3e, 0x77, 0xb9, 0x3e, 0x77, 0x88];
    let digest = blake3::hash(&code);
    let text = format!(
        r#"
[[slot]]
number = 0
rule = "count"
constant = 10.0
[[row]]
fix = "fix_script_time"
script = 1
code_len = 7
function = 0
function_len = 7
blake3 = "{digest}"
edits = [
    {{ at = 0, from = "b93e77", to = "e85e85", slot = 0 }},
    {{ at = 3, from = "b93e77", to = "e85e85", slot = 0 }},
]
"#
    );
    let (rows, _) = parse(&text).unwrap();
    let mut copy = code;
    rows::apply(&rows, &mut copy[..6], |_| panic!("short code"));
    assert_eq!(copy, code);
    copy[6] ^= 1;
    rows::apply(&rows, &mut copy, |_| panic!("different function"));
    assert_eq!(copy[..6], code[..6]);
    let (bad, _) = parse(&text.replace("3, from = \"b93e77", "3, from = \"b93e78")).unwrap();
    copy = code;
    rows::apply(&bad, &mut copy, |_| panic!("second instruction mismatch"));
    assert_eq!(copy, code);
    let mut seen = vec![];
    rows::apply(&rows, &mut copy, |n| seen.push(n));
    assert_eq!(seen, [0, 0]);
    assert_eq!(copy, [0xe8, 0x5e, 0x85, 0xe8, 0x5e, 0x85, 0x88]);

    // Two rows of one function must both see its original digest.
    let both = text.replace(
        "    { at = 3",
        &format!(
            r#"]
[[row]]
fix = "fix_script_time"
script = 1
code_len = 7
function = 0
function_len = 7
blake3 = "{digest}"
edits = [
    {{ at = 3"#
        ),
    );
    let (both, _) = parse(&both).unwrap();
    let mut other = code;
    let _guard = ONE.lock().unwrap();
    let mut program = [0u8; 256];
    program[0x10..0x14].copy_from_slice(&1u32.to_le_bytes());
    program[0xf8..0xfc].copy_from_slice(&7u32.to_le_bytes());
    // Null code is refused even when the name and length match.
    unsafe { correct(program.as_mut_ptr(), &both) };
    program[0xe8..0xf0].copy_from_slice(&(other.as_mut_ptr() as usize).to_le_bytes());
    unsafe { correct(program.as_mut_ptr(), &both) };
    assert_eq!(USED[0].load(Ordering::Relaxed) & 1, 1);
    assert_eq!(copy, other);
}

#[test]
fn failed_writes_restore_all_previous_sites() {
    use super::super::patch_pair::SavedPatch;
    let mut bytes = [1u8, 2, 3, 4];
    let changes: Vec<_> = bytes
        .iter_mut()
        .map(|b| SavedPatch {
            addr: b as *mut u8 as usize,
            orig: vec![*b],
        })
        .collect();
    for fail in 0..changes.len() {
        // SAFETY: only the test's own array, no concurrent access.
        let installed = unsafe {
            transaction(&changes, |i, at, _| {
                if i == fail {
                    return Err(larp_loader::DetourError::OtherCode(at));
                }
                (at as *mut u8).write(42);
                Ok(())
            })
        }
        .unwrap();
        assert!(!installed);
        assert_eq!(bytes, [1, 2, 3, 4]);
    }
}

#[test]
#[ignore = "TEQUILA_TEST_PROGRAM points to the retail executable, read only"]
fn retail_program_matches_every_window_and_relocated_pointer() {
    let laid = super::super::program_tests::lay_out();
    let sites = sites::parse(sites::SITES, crate::title::BUILD).unwrap();
    assert!(sites.matches(laid.base));
}

#[test]
fn installation_checks_every_site_before_writing_and_forwards_the_tick() {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
    };
    let _guard = ONE.lock().unwrap();
    let build = crate::title::BUILD;
    let sites = sites::parse(sites::SITES, build).unwrap();
    // SAFETY: synthetic image kept for the lifetime of the installed hooks.
    let base = unsafe {
        VirtualAlloc(
            std::ptr::null(),
            super::super::image::BYTES,
            MEM_RESERVE | MEM_COMMIT,
            PAGE_EXECUTE_READWRITE,
        )
    } as usize;
    assert_ne!(base, 0);
    let put = |at: usize, bytes: &[u8]| {
        assert!(at + bytes.len() <= super::super::image::BYTES);
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), (base + at) as *mut u8, bytes.len())
        };
    };
    let read = |at: usize| unsafe { ((base + at) as *const usize).read_unaligned() };
    let mut windows = sites.probes.clone();
    for (at, rva) in sites.spare {
        windows.push((at, (base + rva).to_le_bytes().to_vec()));
    }
    for (at, bytes) in &windows {
        put(*at, bytes);
    }
    let snapshot = || {
        [
            read(sites::CONSTRUCT),
            read(sites.call.0),
            read(sites.spare[0].0),
            read(sites.spare[1].0),
        ]
    };
    for (at, bytes) in &windows {
        put(*at, &[bytes[0] ^ 1]);
        assert!(!sites.matches(base));
        let before = snapshot();
        unsafe { install(build, base) }.unwrap();
        assert_eq!(snapshot(), before);
        put(*at, bytes);
    }
    // Synthetic callees undo their verified pushes and return RCX, allowing
    // both wrappers to run with no game code or game state.
    put(
        sites.update + 7,
        &[
            0x5b, 0x5f, 0x5e, 0x41, 0x5e, 0x41, 0x5f, 0x48, 0x89, 0xc8, 0xc3,
        ],
    );
    put(
        sites::CONSTRUCT + 5,
        &[0x5b, 0x5f, 0x5e, 0x41, 0x5e, 0x48, 0x89, 0xc8, 0xc3],
    );
    assert!(sites.matches(base));
    let before = snapshot();
    unsafe { install(build, base) }.unwrap();
    if !super::super::enabled("LARP_PC_SCRIPT_TIME_FIX") {
        assert_eq!(snapshot(), before);
        assert!(RUNNING.get().is_none());
        return;
    }
    assert_ne!(read(sites::CONSTRUCT), before[0]);
    assert_ne!(read(sites.call.0), before[1]);
    assert_eq!(read(sites.spare[0].0), load_of_3 as *const () as usize);
    assert_eq!(read(sites.spare[1].0), load_of_6 as *const () as usize);
    assert_eq!(NEXT_OF_3.load(Ordering::Relaxed), base + 0x3de_263c);
    assert_eq!(NEXT_OF_6.load(Ordering::Relaxed), base + 0x3de_6fb7);
    let running = RUNNING.get().unwrap();
    let expected = 42
        + 17 * usize::from(larp_core::switch::on("LARP_PC_SCRIPT_TIME_UNSURE"))
        + usize::from(larp_core::switch::on("LARP_PC_SCRIPT_TIME_TIRING_PROMPT"));
    assert_eq!(running.rows.len(), expected);
    for slot in &running.slots {
        assert_eq!(
            SLOTS[usize::from(slot.number)].load(Ordering::Relaxed),
            slot.rule.plain(slot.constant)
        );
    }

    // A stock script name with no matching length must be left untouched.
    let mut program = [0u8; 256];
    program[0x10..0x14].copy_from_slice(&0xcf48_76eau32.to_le_bytes());
    let ctor = unsafe { std::mem::transmute::<usize, Construct>(base + sites::CONSTRUCT) };
    assert_eq!(
        unsafe { ctor(program.as_mut_ptr(), 0) },
        program.as_mut_ptr()
    );
    assert!(unsafe { ctor(std::ptr::null_mut(), 0) }.is_null());
    used(0);
    put(sites.step, &(1.0f32 / 240.0).to_le_bytes());
    // Enter through the redirected call target, including the loader's relay.
    let disp = unsafe { ((base + sites.call.0 + 1) as *const i32).read_unaligned() };
    let address = (base + sites.call.0 + 5)
        .checked_add_signed(disp as isize)
        .unwrap();
    let tick = unsafe { std::mem::transmute::<usize, Update>(address) };
    for flag in 0..100 {
        assert_eq!(unsafe { tick(flag) }, flag);
    }
    assert_eq!(SLOTS[0].load(Ordering::Relaxed), 80);
    for dt in [0.0, f32::NAN, 30.0] {
        put(sites.step, &dt.to_le_bytes());
        assert_eq!(unsafe { tick(42) }, 42);
        assert_eq!(SLOTS[0].load(Ordering::Relaxed), 80);
    }
}
