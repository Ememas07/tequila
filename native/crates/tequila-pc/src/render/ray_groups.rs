//! Full groups for the programs that shade what the rays hit.
//!
//! The engine sorts its rays by material and then runs each program of `CS_RaytracingResolve` once, for a rectangle of groups: a row for each material
//! of the program's that has rays, and in a row as many groups as the material with the most rays needs. In every other row the groups past that
//! material's own rays find nothing and leave at once. Where one material fills the picture and many have a few rays, nearly all of them do: of 455,700
//! groups of a frame in a hotel at most 17,000 had work.
//!
//! So between the sorting and the shading a small pass of ours cuts long rows into pieces of [`PIECE`] groups. A row is a place in two tables, how many
//! rays and where the first one is, and the programs use its number for nothing else; a piece gets a place whose material has no rays, and a row of its
//! own behind the others. Every ray stays in the group it was in, with the same ones beside it, so the picture is the same. If the free places
//! are too few for all pieces, everything stays as it was. The engine writes all of these tables anew before it uses them again.
//!
//! `LARP_PC_RAY_GROUPS=0`: the engine's rectangles as they are.
use std::mem::ManuallyDrop;
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

use super::Recorder;
use crate::d3d::err;
use crate::render::ab::ab_on;
use crate::render::engine::Pipe;

/// `CS_GenerateShaderBinOffsets`: sums up where each material's rays will lie and makes the rectangles.
const OFFSETS: u64 = 0x8dd8_d739_047f_e557;
/// Its entries of table 1: the starts, the groups, and the programs' rows; one or two kinds of rays. And the materials, in table 0.
const KINDS: [[u32; 3]; 2] = [[7, 4, 8], [5, 6, 3]];
const MATERIALS: (u8, u32) = (0, 36);
/// The programs that then lay the rays there and count them once more, with their entries of table 1: the starts they read and the counts they write.
const SORTERS: [(u64, &[[u32; 2]]); 5] = [
    (0xf41a_fb81_0c1e_29c6, &[[2, 6], [0, 4]]),
    (0xffdb_4344_5541_c981, &[[0, 3]]),
    (0x0b66_319d_2ec8_ee68, &[[4, 6]]),
    (0x2781_ba7c_a7d6_8e34, &[[4, 6]]),
    (0x52e4_d3db_5aca_7758, &[[4, 6]]),
];
/// The most groups in a row. (Fewer leave fewer groups empty, but need more places.)
const PIECE: u32 = 8;
/// The most places the tables can have: a place is a number of 16 bits. The engine has 16,385 or one more.
const MOST: u32 = 32 << 10;
/// The bytes of a program's numbers of groups, and of a material.
const GROUPS: u64 = 32;
const MATERIAL: u64 = 116;
/// What a pass keeps for itself: its sums, the free places and the counts as they were. (One after the other on one queue, so a few are plenty.)
const OWN: u64 = (16 + 8 * MOST as u64).next_multiple_of(256);
const OWNS: usize = 4;

/// Bytes of the title's: its address, the card's, and how many.
#[derive(Clone, Copy, Debug)]
struct Bytes {
    title: u64,
    va: u64,
    len: u64,
}

#[derive(Debug)]
struct Use {
    starts: Bytes,
    groups: Bytes,
    rows: Bytes,
    materials: Bytes,
}

/// What a recorder saw of the rays' tables in this frame and has not cut yet.
#[derive(Default)]
pub(super) struct Sorted {
    frame: u64,
    uses: Vec<Use>,
    next: usize,
}

/// What the three programs are given, by the card's addresses.
struct Tables {
    materials: u64,
    groups: u64,
    counts: u64,
    starts: u64,
    rows: u64,
    /// How many places and programs there are.
    places: u32,
    programs: u32,
}

/// How many places and programs the tables are for, if they are as we know them.
fn sizes(u: &Use, counts: &Bytes) -> Option<[u32; 2]> {
    let (places, programs) = (u.starts.len / 4, u.groups.len / GROUPS);
    let known = (4..=u64::from(MOST)).contains(&places)
        && (2..=1024).contains(&programs)
        && counts.len == u.starts.len
        && u.rows.len >= 2 * places * programs
        && u.materials.len >= MATERIAL
        && [&u.starts, &u.groups, &u.rows, &u.materials, counts].iter().all(|b| b.va % 4 == 0);
    known.then_some([places as u32, programs as u32])
}

struct Programs {
    signature: ID3D12RootSignature,
    clear: ID3D12PipelineState,
    spare: ID3D12PipelineState,
    cut: ID3D12PipelineState,
    own: ID3D12Resource,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for Programs {}
// SAFETY: the same.
unsafe impl Sync for Programs {}

impl Programs {
    fn new(device: &ID3D12Device) -> Result<Self, String> {
        const CLEAR: &[u8] = include_bytes!("../../shaders/ray_groups_clear.dxil");
        const SPARE: &[u8] = include_bytes!("../../shaders/ray_groups_spare.dxil");
        const CUT: &[u8] = include_bytes!("../../shaders/ray_groups_cut.dxil");
        // SAFETY: plain creations; the root signature stands in each of the programs.
        unsafe {
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, CUT).map_err(err("the root signature for the rays' groups"))?;
            let program = |code: &[u8]| {
                let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: ManuallyDrop::new(Some(signature.clone())),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                };
                let made = device.CreateComputePipelineState::<ID3D12PipelineState>(&desc);
                ManuallyDrop::drop(&mut desc.pRootSignature);
                made.map_err(err("a program for the rays' groups"))
            };
            let (clear, spare, cut) = (program(CLEAR)?, program(SPARE)?, program(CUT)?);
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: OWN * OWNS as u64,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let mut own: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut own)
                .map_err(err("memory for the rays' groups"))?;
            let own = own.ok_or("no memory for the rays' groups")?;
            Ok(Self { signature, clear, spare, cut, own })
        }
    }

    /// Records the cutting. The list's compute state is ours then, and what it wrote is not waited for yet.
    ///
    /// # Safety
    /// An open list; the tables are there, writable, and what was written to them is waited for.
    unsafe fn record(&self, list: &ID3D12GraphicsCommandList7, t: &Tables, piece: u32, turn: usize) {
        let wait = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
        };
        let waits = [D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &wait } }];
        let words = [t.places, t.programs, piece];
        // SAFETY: the caller's; objects that live as long as the program does.
        unsafe {
            let own = self.own.GetGPUVirtualAddress() + OWN * (turn % OWNS) as u64;
            list.SetComputeRootSignature(&self.signature);
            list.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetComputeRootShaderResourceView(1, t.materials);
            for (i, at) in [t.groups, t.counts, t.starts, t.rows, own].into_iter().enumerate() {
                list.SetComputeRootUnorderedAccessView(2 + i as u32, at);
            }
            let each = t.places.div_ceil(64);
            for (i, (program, groups)) in [(&self.clear, 1), (&self.spare, each), (&self.cut, each)].into_iter().enumerate() {
                if i != 0 {
                    list.Barrier(&waits);
                }
                list.SetPipelineState(program);
                list.Dispatch(groups, 1, 1);
            }
        }
    }
}

fn programs(device: &ID3D12Device) -> Option<&'static Programs> {
    static MADE: OnceLock<Option<Programs>> = OnceLock::new();
    MADE.get_or_init(|| Programs::new(device).inspect_err(|why| tracing::warn!("the rays' groups stay as they are: {why}")).ok()).as_ref()
}

/// Whether [`Recorder::full_groups`] has something to do behind this program.
#[inline]
pub(super) fn follows(hash: Option<u64>) -> bool {
    hash.is_some_and(|h| h == OFFSETS || SORTERS.iter().any(|s| s.0 == h))
}

impl Recorder {
    /// A program that [`follows`] says was just dispatched.
    ///
    /// # Safety
    /// As [`Recorder::dispatch`], right behind it.
    pub(super) unsafe fn full_groups(&mut self, pipe: Pipe, hash: Option<u64>) {
        // (Ours is made for one queue: [`OWNS`].)
        if pipe != Pipe::Compute {
            return;
        }
        let now = self.shared().space.frames();
        if self.sorted.frame != now {
            self.sorted.frame = now;
            self.sorted.uses.clear();
        }
        // SAFETY: the caller's, all the way down.
        unsafe {
            if hash == Some(OFFSETS) {
                let Some(materials) = self.table_bytes(pipe, MATERIALS) else { return };
                for kind in KINDS {
                    if let [Some(starts), Some(groups), Some(rows)] = kind.map(|entry| self.table_bytes(pipe, (1, entry))) {
                        self.sorted.uses.retain(|u| u.starts.va != starts.va);
                        self.sorted.uses.push(Use { starts, groups, rows, materials });
                    }
                }
                return;
            }
            let Some((_, kinds)) = SORTERS.iter().find(|s| Some(s.0) == hash) else { return };
            for &[starts, counts] in *kinds {
                let [Some(starts), Some(counts)] = [starts, counts].map(|entry| self.table_bytes(pipe, (1, entry))) else { continue };
                let Some(at) = self.sorted.uses.iter().position(|u| u.starts.va == starts.va) else { continue };
                let u = self.sorted.uses.swap_remove(at);
                if ab_on!("LARP_PC_RAY_GROUPS") {
                    self.cut_rows(&u, &counts);
                }
            }
        }
    }

    unsafe fn table_bytes(&mut self, pipe: Pipe, (slot, entry): (u8, u32)) -> Option<Bytes> {
        // SAFETY: the caller's.
        let (title, len) = unsafe { self.bytes_at(pipe, slot, entry) }?;
        let (_, _, room, va) = self.shared().space.buffer_place(title).filter(|_| title != 0 && len != 0)?;
        (len <= room).then_some(Bytes { title, va, len })
    }

    unsafe fn cut_rows(&mut self, u: &Use, counts: &Bytes) {
        let r = self.shared();
        let Some([places, programs_of]) = sizes(u, counts) else {
            return r.why("the rays' tables are not as they are known");
        };
        let Some(ours) = programs(&r.device) else { return };
        let tables = Tables {
            materials: u.materials.va,
            groups: u.groups.va,
            counts: counts.va,
            starts: u.starts.va,
            rows: u.rows.va,
            places,
            programs: programs_of,
        };
        self.tracker.memory();
        let Some(cmd) = self.list() else { return };
        self.tracker.emit(&cmd);
        // SAFETY: the caller's list; the engine has just written these tables, and that is waited for.
        unsafe { ours.record(&cmd, &tables, PIECE, self.sorted.next) };
        self.sorted.next = self.sorted.next.wrapping_add(1);
        self.state = 0;
        self.sets[1].anew(0);
        self.tracker.memory();
        for b in [&u.groups, counts, &u.starts, &u.rows] {
            if let Some(touch) = self.touch() {
                touch.bytes(b.va, b.len, true);
            }
            r.buffers.invalidate(b.title, b.len);
        }
        if let Some(touch) = self.touch() {
            touch.bytes(u.materials.va, u.materials.len, false);
        }
    }
}

#[cfg(test)]
#[path = "ray_groups_tests.rs"]
mod tests;
