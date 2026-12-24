//! Keeps the card awake while the game draws next to nothing (`docs/PC_RENDER.md`, "Pace"). From Tequila's `crates/larp-gpu/src/cardawake.rs`
//! (GPL-3.0-or-later). Once the game rests because nobody touches it ([`super::idle`]) the card may sleep too.
//!
//! Behind its pause menu, on the black screen between two scenes and while a
//! save loads, the title gives the card a few draws a frame. The driver takes
//! the clocks down within half a second and brings them back 200 to 300 ms
//! after the load does (RTX 4080 SUPER, 2026-12-23: the core from 2,745 to
//! 800 MHz and then to 210, the memory from 11,501 to 5,001 and then to 405).
//! The first four or five frames behind every menu took 40 to 57 ms for it and
//! not 22, the first ones behind a black screen up to 96.
//!
//! NVIDIA's low latency mode has a switch that keeps the card at its highest
//! performance state whatever the load, the "boost" of Reflex, and it does not
//! depend on the mode itself. It is given while the frames are that light
//! ([`super::reflex::lift`]) and taken back once the world is drawn again,
//! whose own load keeps the clocks up. It costs about 20 W there and nothing
//! in play.
//!
//! The boost holds the memory's clock, and the core's only as far as there is
//! something to do: the menu's 77 draws a frame keep it at 2,000 MHz, a black
//! screen's three let it fall to 780. There the card is given something to do
//! ([`Load`]): one group of threads that counts, on a compute queue of its own,
//! which the title's work does not wait for.
//!
//! Not for ever: whoever leaves the game in its menu has an idle card again
//! after [`MOST`], and nothing counts for longer than [`MOST_DARK`].
//! `LARP_CARD_AWAKE=0` turns all of it off, `boost` only the counting.

use std::sync::{Mutex, OnceLock, PoisonError};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

/// A frame of fewer draws is a light one: the title's menus have 3 to 80, its
/// world thousands.
const LIGHT: u64 = 500;
/// So many light frames in a row begin a light stretch. A single one is the
/// frame without a picture between two shots of a cutscene, and the clocks
/// only fall some tenths of a second into it.
const BEGINS: u32 = 4;
/// The frames have to be heavy for this long before the card is let go.
const ENDS: Duration = Duration::from_millis(1500);
/// How long one stretch keeps the card awake at most.
const MOST: Duration = Duration::from_secs(180);
/// A frame of fewer draws leaves the card nothing to do: a black screen has 3
/// to 11, a loading screen not many more.
const DARK: u64 = 30;
/// How long one stretch is given something to do at most.
const MOST_DARK: Duration = Duration::from_secs(60);

struct Watch {
    /// The light frames in a row.
    light: u32,
    /// When the light stretch began, and the heavy one after it.
    since: Option<Instant>,
    heavy: Option<Instant>,
    awake: bool,
}

impl Watch {
    const fn new() -> Self {
        Self { light: 0, since: None, heavy: None, awake: false }
    }

    /// A frame of `draws` was presented at `now`: whether the card is to be
    /// kept awake from here on.
    fn frame(&mut self, draws: u64, now: Instant) -> bool {
        if draws < LIGHT {
            self.heavy = None;
            self.light = self.light.saturating_add(1);
            let since = *self.since.get_or_insert(now);
            self.awake = (self.awake || self.light >= BEGINS) && now.duration_since(since) < MOST;
        } else {
            self.light = 0;
            if now.duration_since(*self.heavy.get_or_insert(now)) >= ENDS {
                (self.awake, self.since) = (false, None);
            }
        }
        self.awake
    }

    /// Whether the frame of `draws` presented at `now` leaves an awake card
    /// with nothing to do.
    fn dark(&self, draws: u64, now: Instant) -> bool {
        self.awake && draws < DARK && self.since.is_some_and(|since| now.duration_since(since) < MOST_DARK)
    }
}

/// How often [`COUNTS`] goes round. The full dispatch took 42 ms here on a 4080, long enough to hold up
/// a graphics fence for two menu frames even on a separate queue. Keep the boost and send shorter bursts
/// until the first frame of the world. Later black screens keep their usual load.
const ROUNDS: u32 = 4_000_000;
const START_ROUNDS: u32 = ROUNDS / 16;

/// One group that only counts. Its sum goes to a buffer nobody reads, so that no compiler leaves it out.
const COUNTS: &[u8] = include_bytes!("../../shaders/awake.dxil");

/// Something to do for a card that would fall asleep: [`COUNTS`], recorded
/// once and sent again whenever the last one has run.
struct Load {
    queue: ID3D12CommandQueue,
    list: ID3D12CommandList,
    start: ID3D12CommandList,
    fence: ID3D12Fence,
    sent: u64,
    /// What the list needs as long as it is sent.
    _kept: (ID3D12CommandAllocator, ID3D12RootSignature, ID3D12PipelineState, ID3D12Resource),
}

// SAFETY: D3D12's queues, lists, fences and device children may be used from any
// thread; what sends the list holds the lock it is kept under.
unsafe impl Send for Load {}

impl Load {
    fn new(device: &ID3D12Device) -> windows::core::Result<Self> {
        // SAFETY: plain creation; the descriptions borrow what is alive here, and
        // the list's program, signature and buffer are kept beside it.
        unsafe {
            // (The program has its signature in it.)
            let root: ID3D12RootSignature = device.CreateRootSignature(0, COUNTS)?;
            let pso: ID3D12PipelineState = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: COUNTS.as_ptr().cast(), BytecodeLength: COUNTS.len() },
                ..Default::default()
            })?;
            let mut sums: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: 256,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut sums,
            )?;
            let sums = sums.ok_or_else(windows::core::Error::empty)?;
            let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
            let queue: ID3D12CommandQueue =
                device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() })?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind)?;
            let record = |rounds| -> windows::core::Result<ID3D12CommandList> {
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, &pso)?;
                list.SetComputeRootSignature(&root);
                list.SetComputeRoot32BitConstant(0, rounds, 0);
                list.SetComputeRootUnorderedAccessView(1, sums.GetGPUVirtualAddress());
                list.Dispatch(1, 1, 1);
                list.Close()?;
                list.cast()
            };
            Ok(Self {
                queue,
                list: record(ROUNDS)?,
                start: record(START_ROUNDS)?,
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                sent: 0,
                _kept: (allocator, root, pso, sums),
            })
        }
    }

    /// Sends it again unless the last one still runs: whether it was sent.
    fn send(&mut self, starting: bool) -> windows::core::Result<bool> {
        // SAFETY: a closed list whose last run the fence says is over, and objects
        // that live as long as `self`.
        unsafe {
            if self.fence.GetCompletedValue() < self.sent {
                return Ok(false);
            }
            let list = if starting { &self.start } else { &self.list };
            self.queue.ExecuteCommandLists(&[Some(list.clone())]);
            self.sent += 1;
            self.queue.Signal(&self.fence, self.sent)?;
        }
        Ok(true)
    }
}

static SENT: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);

/// Before the world, how many counts went to the card and how often the last one was still running.
pub(super) fn during_loading() -> (u64, u64) {
    (SENT.load(Relaxed), BUSY.load(Relaxed))
}

/// Gives the card something to do. Where it cannot be made or sent the first
/// time says so and nothing is tried again.
fn count() {
    static LOAD: Mutex<Option<Option<Load>>> = Mutex::new(None);
    let mut load = LOAD.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = load.get_or_insert_with(|| {
        Load::new(&super::card::get()?.device)
            .inspect_err(|e| tracing::warn!(error = %e, "the card is given nothing to do on black screens"))
            .ok()
    });
    let starting = !super::frames::world_drawn();
    if let Some(load) = kept {
        match load.send(starting) {
            Ok(sent) if starting => {
                (if sent { &SENT } else { &BUSY }).fetch_add(1, Relaxed);
            }
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(error = %e, "the card is given nothing more to do on black screens");
                *kept = None;
            }
        }
    }
}

/// `LARP_CARD_AWAKE`: whether the driver's boost is asked for, and whether the
/// card is given something to do. Both by default.
fn parts() -> (bool, bool) {
    static PARTS: OnceLock<(bool, bool)> = OnceLock::new();
    *PARTS.get_or_init(|| {
        let (boost, load) = parse(&std::env::var("LARP_CARD_AWAKE").unwrap_or_default());
        tracing::info!(boost, load, start_rounds = START_ROUNDS, "the card stays awake behind menus and black screens (LARP_CARD_AWAKE)");
        (boost, load)
    })
}

fn parse(value: &str) -> (bool, bool) {
    match value.trim() {
        "0" | "off" | "false" | "no" => (false, false),
        "boost" => (true, false),
        "load" => (false, true),
        _ => (true, true),
    }
}

/// At every present: how many draws its frame had.
pub(super) fn frame(draws: u64) {
    static WATCH: Mutex<Watch> = Mutex::new(Watch::new());
    let (boost, load) = parts();
    if !boost && !load {
        return;
    }
    let now = Instant::now();
    let (awake, dark) = {
        let mut watch = WATCH.lock().unwrap_or_else(PoisonError::into_inner);
        (watch.frame(draws, now), watch.dark(draws, now))
    };
    let rests = super::idle::resting();
    let (awake, dark) = (awake && !rests, dark && !rests);
    if boost {
        super::reflex::lift(awake);
    }
    if load && dark {
        count();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames of `draws` for `ms` at 60 a second: what the last one says.
    fn play(w: &mut Watch, at: &mut Instant, draws: u64, ms: u64) -> bool {
        let end = *at + Duration::from_millis(ms);
        let mut awake = w.awake;
        while *at < end {
            awake = w.frame(draws, *at);
            *at += Duration::from_micros(16_667);
        }
        awake
    }

    #[test]
    fn a_menu_keeps_the_card_awake_and_the_world_lets_it_go() {
        let (mut w, mut at) = (Watch::new(), Instant::now());
        assert!(!play(&mut w, &mut at, 6000, 5000));
        assert!(play(&mut w, &mut at, 77, 100), "before the clocks have fallen");
        assert!(play(&mut w, &mut at, 77, 20_000));
        assert!(play(&mut w, &mut at, 6000, 1000), "still while the clocks come back");
        assert!(!play(&mut w, &mut at, 6000, 1000));
        // The next one begins anew.
        assert!(play(&mut w, &mut at, 3, 2100));
    }

    #[test]
    fn one_empty_frame_between_two_shots_changes_nothing() {
        let (mut w, mut at) = (Watch::new(), Instant::now());
        for _ in 0..20 {
            assert!(!play(&mut w, &mut at, 9000, 700));
            assert!(!play(&mut w, &mut at, 0, 17));
        }
    }

    #[test]
    fn a_game_left_in_its_menu_gets_an_idle_card_and_the_next_menu_an_awake_one() {
        let (mut w, mut at) = (Watch::new(), Instant::now());
        assert!(play(&mut w, &mut at, 77, 179_000));
        assert!(!play(&mut w, &mut at, 77, 2000));
        assert!(!play(&mut w, &mut at, 77, 600_000));
        assert!(!play(&mut w, &mut at, 6000, 3000));
        assert!(play(&mut w, &mut at, 77, 1000));
    }

    #[test]
    fn only_a_black_screen_is_given_something_to_do_and_not_for_ever() {
        let (mut w, mut at) = (Watch::new(), Instant::now());
        play(&mut w, &mut at, 6000, 1000);
        assert!(!w.dark(6000, at));
        play(&mut w, &mut at, 77, 1000);
        assert!(!w.dark(77, at), "the menu has its own work");
        play(&mut w, &mut at, 3, 2000);
        assert!(w.dark(3, at));
        play(&mut w, &mut at, 3, 60_000);
        assert!(!w.dark(3, at) && w.awake);
    }

    #[test]
    fn each_part_can_be_had_alone() {
        for (value, parts) in [("", (true, true)), ("1", (true, true)), ("0", (false, false)), (" boost ", (true, false)), ("load", (false, true))] {
            assert_eq!(parse(value), parts, "{value}");
        }
    }

    /// Compare the two dispatches and a graphics copy alone. No speed assertion: queue scheduling depends on the driver.
    #[test]
    #[ignore = "measures queue overlap on the PC's card"]
    fn graphics_beside_a_count() {
        let Some(gpu) = super::super::testgpu::Gpu::get() else { return };
        let mut load = Load::new(&gpu.device).unwrap();
        let buffer = super::super::testgpu::committed;
        let from = buffer(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, 256, D3D12_RESOURCE_FLAG_NONE);
        let to = buffer(&gpu.device, D3D12_HEAP_TYPE_READBACK, 256, D3D12_RESOURCE_FLAG_NONE);
        for rounds in [0, ROUNDS, START_ROUNDS, ROUNDS, START_ROUNDS, 0] {
            let began = Instant::now();
            if rounds != 0 {
                assert!(load.send(rounds == START_ROUNDS).unwrap());
            }
            // SAFETY: separate buffers, alive through the graphics fence and the counter's own fence.
            unsafe {
                gpu.run(|list| list.CopyBufferRegion(&to, 0, &from, 0, 256));
                let copy = began.elapsed();
                load.fence.SetEventOnCompletion(load.sent, Default::default()).unwrap();
                println!("{rounds} rounds, graphics {copy:?}, both {:?}", began.elapsed());
            }
        }
    }

    #[test]
    fn a_count_ends_and_is_sent_again() {
        let Some(device) = crate::d3d::tests::device() else { return };
        let mut load = Load::new(&device).unwrap();
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(500) {
            load.send(false).unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
        println!("{} counts in half a second", load.sent);
        assert!(load.sent > 3);
    }
}
