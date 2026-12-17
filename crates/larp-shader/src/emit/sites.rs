// Adapted from larp-more-better v0.6.1 (1ba3715), GPL-3.0-or-later.
//! Host ray queries in place of the console compiler's inlined structure walks.
//!
//! The title's trace programs are D3D12 inline ray tracing compiled for the console: each
//! query is a walk of the console's own structure format, inlined into the program. The
//! programs listed here by hash have such a walk replaced, at decode time, by synthetic instructions that the lowering turns into a host ray query on a host
//! structure the layer builds (`larp-gpu` `rt`). Everything else of the program is
//! translated as before; a program not listed, or one whose code does not pass every check
//! below, is translated with its walks.
//!
//! A site, in the program's console code (byte offsets):
//! - **E**, the block the walk's loop is entered at from outside it, and **X**, the block
//!   the walk leaves to; **W**, the blocks reachable from E without passing X, is the walk.
//! - the node test in W the walk starts at (`image_bvh64_intersect_ray`, or in the 32-bit
//!   form `image_bvh_intersect_ray` on the top level, with a second one on the bottom level),
//!   whose operands name the ray's registers: t max, origin, direction (the walk changes
//!   them inside W; at E they hold the ray the query was given);
//! - the scalar load of the structure view (an SRV of a ray-tracing structure in a
//!   descriptor table) the walk starts from, and the loads outside W of the structure's
//!   root pointer (header +48), which become the constant 1: a non-empty root, whose
//!   emptiness the host query decides instead;
//! - the query's flags, instance mask and t min (a constant, or a register the walk's
//!   triangle test reads), read from the walk's code; where the walk takes flags per lane
//!   from a register (already in D3D's encoding), that register, whose bits the query's
//!   trace adds to the constant flags;
//! - the registers the code after X reads of what W wrote, each with its meaning;
//! - the loads after X of fields of the committed hit's instance and triangle,
//!   through the node pointers the walk leaves, each with its field;
//! - where the walk runs title code for each non-opaque candidate (a candidate body):
//!   the body's first instruction C and the instruction J where the walk takes over
//!   again, the register whose value decides a commit and the value (or the value it must
//!   not have) that commits, the candidate registers the body reads with their meanings, and
//!   the body's loads of the candidate's fields;
//! - the other sites of a group: sites whose committed hits code after them reads at a join
//!   of their lanes (two for a pair; a near walk, its continuation and the far walk on the
//!   lanes both missed for three), which write the same committed field registers.
//!
//! Checked against the code before anything is replaced ([`plan`]), each by name in the
//! reason a program is left as it was: one entry and one exit; the node tests in W are
//! exactly the listed ones, the first names the listed ray registers and takes its nodes'
//! addresses from the listed view; W stores nothing and exports nothing (LDS writes aside:
//! the walk's stack) and holds no LDS atomic but the exchange that pops that stack; EXEC at
//! X is EXEC at E; every value W defines that is read after it is in a listed register, and
//! a node pointer it leaves is read only by the committed-status test and as the address of
//! listed loads; every memory access outside W whose address comes from a structure view or
//! a node pointer is a listed load, and a field load's bits the query does not give are
//! dropped by each use. A body is entered only at C and left only to J, holds no node test,
//! LDS access, scalar load or cross-lane operation, writes no output, and reads of what the
//! walk defines only the candidate registers; the walk after J takes the candidate's node
//! pointer exactly where the decision register holds the listed commit value. A lane-flags
//! register the walk reads and does not write.
//!
//! A site without a body becomes one query at E. A site with a body
//! becomes a per-lane `Proceed` loop around the body, which stays as it is: E traces the
//! ray, the loop head steps the query, the edge into C gives the candidate registers and
//! fields, J commits where the decision says so, and the edge out to X gives the committed
//! hit's outputs and fields; each listed field load becomes a copy of its field's register.
//!
//! A wave64 program (on a host of 32-lane waves each console wave is two host waves that meet
//! in group barriers and exchange what crosses their halves, `lower.rs`) is substituted as a
//! wave32 one is, with its lane masks read as register pairs: EXEC at X as at E by pairs
//! ([`exec_kept`]), VCC kept as a pair, and the loops over the lanes' values with
//! `s_andn2_wrexec_b64` ([`lane_loop`]). What the substitution leaves is per lane: a query reads
//! and writes only its own lane's registers under its lane's bit of EXEC, so the two halves of
//! a console wave need nothing of each other for it. Refused, by name: a thread group that
//! ends in part of a console wave past 32 threads ([`whole_waves`]); a body run once per
//! instance, or one with a first lane's read that is not a loop over the lanes' values or a
//! resource loop proven per lane ([`wave64_body_check`]); and any meeting of the two host waves inside a
//! site's per-lane candidate loop ([`candidate_loops`]).
//!
//! Diagnostics builds substitute as release builds do; a site with a body there also counts
//! its lanes, candidates, commits and hits into the counters the host reads back
//! ([`SLOT_RT_COUNTS`]), and keeps samples of the hits.
//!
//! The table holds offsets in the program's code and small constants read from it, as
//! [`crate::emit`]'s rules by hash do; the comments say in words what the code does.

use std::collections::{BTreeMap, BTreeSet};

use std::collections::{HashMap, HashSet};

use crate::gfx10::{Encoding, Fields, Instruction, Operand};
use crate::ir::{Block, EXEC, Exit, Inst, Program, Reg, Value};
use crate::structure::{Atom, Bool, Bools, Structured};
use crate::ShaderError;

/// Whether the sites with a candidate body count their lanes, candidates, commits and hits
/// and keep samples of the hits ([`SLOT_RT_COUNTS`]; diagnostics builds).
pub fn counted() -> bool {
    cfg!(feature = "diagnostics")
}

/// D3D12 ray flags.
const FORCE_OPAQUE: u32 = 0x1;
const FORCE_NON_OPAQUE: u32 = 0x2;
const ACCEPT_FIRST_HIT_AND_END_SEARCH: u32 = 0x4;
const CULL_BACK_FACING_TRIANGLES: u32 = 0x10;
const CULL_FRONT_FACING_TRIANGLES: u32 = 0x20;
/// (the far sun-shadow walks take it per lane, [`Site::lane_flags`]; the distant shadows'
/// contact rays as a constant)
const CULL_NON_OPAQUE: u32 = 0x80;
const SKIP_PROCEDURAL_PRIMITIVES: u32 = 0x200;

/// The high bit of [`Site::mask`]: its low byte names the SGPR that holds the instance mask
/// at E (the program picks it at run time) instead of being the mask itself.
pub(crate) const MASK_SGPR: u32 = 0x8000_0000;

/// The instance mask held in `s<reg>` at E ([`MASK_SGPR`]).
const fn mask_s(reg: u8) -> u32 {
    MASK_SGPR | reg as u32
}

/// The bit of an element of [`Site::ray`] that makes its low byte name an SGPR: one the walk
/// copies into the node test's register (`v_mov_b32` in the test's block, the last write of
/// that register before the test) and does not write, whose value at E the query takes. A
/// walk whose ray direction is uniform keeps it in scalars and copies it into the test's
/// operands just before the test, after reusing those VGPRs; at E they hold something else.
pub(crate) const RAY_SGPR: u16 = 0x100;

/// The ray element held in `s<reg>` ([`RAY_SGPR`]).
const fn ray_s(reg: u8) -> u16 {
    RAY_SGPR | reg as u16
}

/// The register an element of [`Site::ray`] names.
pub(crate) fn ray_reg(r: u16) -> Reg {
    if r & RAY_SGPR != 0 { Reg::S(r as u8) } else { Reg::V(r as u8) }
}

/// A heap-selected view. The finder and local parser recognize this marker,
/// but [`host_compatible`] rejects it before a substitution is planned.
pub(crate) const HEAP_VIEW: usize = 1 << 31;

/// The view loaded at `offset` from the view heap ([`HEAP_VIEW`]).
const fn heap(offset: usize) -> usize {
    HEAP_VIEW | offset
}

/// What a register holds: after X, of the committed hit; at a candidate body's first
/// instruction, of the candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Meaning {
    /// The walk's committed node pointer, 0 when it enters the walk and a triangle's pointer
    /// after a commit (never 0, its type bit 2 clear): the query gives 1 on a hit, 0 on a
    /// miss. Read only by the committed-status test ([`status_test`]), which gives the same
    /// for both, and, where the site lists field loads, as an operand of address arithmetic
    /// that ends in listed loads ([`memory_check`]). A candidate's triangle pointer: 1.
    Hit,
    /// The instance's pointer: as [`Meaning::Hit`].
    Instance,
    /// The walk's iteration count, 0 when it enters the walk: 0 (the query has no cap). A
    /// candidate's: the instance's front-counter-clockwise bit, which a body XORs into a
    /// hit kind it is given before that bit ([`Meaning::HitKind`]): 0, since the query's
    /// front face already holds the instance's winding.
    Zero,
    /// The walk's t max, which each commit shortens to the committed t: the committed t on
    /// a hit, else the register's value at E.
    CommittedTOrEntry,
    /// A candidate's t.
    T,
    /// D3D12's hit kind, 0xFE for a front face and 0xFF for a back face (the console computes
    /// it from the denominator's sign and the instance's counter-clockwise flag, which the
    /// host's front face holds). Committed: the register's value at E on a miss. A
    /// candidate's may be the kind from the denominator's sign alone, where the body XORs
    /// the instance's flag in itself from a register that then has [`Meaning::Zero`].
    HitKind,
    /// A candidate's face before the instance's winding, as the console has it: the
    /// reciprocal of the triangle test's denominator, which a body reads only for its sign, in
    /// compares with 0 ([`facing_check`]), and makes the hit kind from (positive 0xFE, before
    /// the instance's counter-clockwise bit, a candidate register of [`Meaning::Zero`]; the
    /// 32-bit walk's third view, `0fa0a1fcb90a8d21` at 0x6158): 1.0 for the
    /// query's front face, -1.0 for a back face. Candidates only.
    Facing,
    /// The barycentrics, the console's I and J over the denominator: bary.x, bary.y.
    /// Committed: the register's value at E on a miss.
    BaryI,
    BaryJ,
    /// A scalar candidate register ([`Body::scalars`]) holding a part of the candidate
    /// instance's node address the walk made: a dword of its node offset (its pointer
    /// `>> 3 << 6`), or a constant the walk masks the view's base with. Read only by address
    /// arithmetic that ends in listed loads ([`memory_check`]), which the query's fields
    /// replace: 0.
    Offset,
    /// An output of a site without a candidate body: the walk's wave stack register, which
    /// it writes with `v_writelane_b32` (a lane write whatever EXEC is: on the console the
    /// lanes of the wave the walk does not run are left with stack words in it), and which the
    /// code after X reads across lanes (DPP), where those lanes' words would show. The
    /// translation of the walk writes only the lanes that run it (its lane writes are per
    /// lane), and so does the query: the register's value at E. In the lanes that run the
    /// walk, X's code writes the register before it reads it ([`stack_check`]), so what the
    /// query gives there is never read.
    Stack,
}

impl Meaning {
    /// Whether the query reads the register's value at E (the value it keeps on a miss).
    fn reads_entry(self) -> bool {
        matches!(self, Meaning::CommittedTOrEntry | Meaning::HitKind | Meaning::BaryI | Meaning::BaryJ | Meaning::Stack)
    }

    /// A node pointer (or a node offset): read only by the status test and address
    /// arithmetic.
    fn pointer(self) -> bool {
        matches!(self, Meaning::Hit | Meaning::Instance | Meaning::Offset)
    }
}

/// A field of the console's structure a listed load reads, and what the query
/// gives for it: of the candidate inside a body, of the committed hit after X.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    /// Instance +48: InstanceID in bits 0-23. The mask in bits 24-31 has no ray-query
    /// getter: those bits are 0, and every use of the load must clear them.
    InstanceId,
    /// Instance +52: the contribution to the hit group index in bits 0-23. The instance
    /// flags in bits 24-31 likewise.
    Contribution,
    /// Instance +56 or +60: only a base for further listed loads; 0.
    Base,
    /// Instance +112: InstanceIndex.
    InstanceIndex,
    /// Triangle +48: GeometryIndex << 8. Bit 0 (the geometry's opaque flag on the console)
    /// is 0, and every use must clear it.
    Geometry,
    /// Triangle +52 or +56, chosen by the node pointer's kind (`& 7`): PrimitiveIndex (the
    /// query's hit is one triangle, whichever of a node's two the console's pointer named).
    Primitive,
    /// Instance +0 to +47, read as up to four dwords from element `k`: the instance's
    /// object-to-world 3x4 matrix, row by row (`CommittedObjectToWorld3x4`). Committed only,
    /// after X ([`Site::extended_fields`]).
    ObjectToWorld(u8),
    /// The triangle's corners, read as three dwords from element `k` (0, 3 or 6): the query
    /// has no getter for them (but for a shader model 6.10 preview's, which no translated
    /// program has). The host keeps a copy of each bottom level's triangles in its bottom-
    /// level space (`larp-gpu` `rt`: the pool at [`SLOT_POOL`], each top level's array of
    /// copies by instance at [`SLOT_INSTANCES`] + view), from which the committed triangle's
    /// come: element 3 its first corner, 0 its second, 6 its third (the title's order 0x09,
    /// [`Field::TriangleOrder`]). Where there is no copy (an instance whose bottom level
    /// has none, an index past it), three made-up object-space corners stand in
    /// (`synthetic_triangle` of the lowering's ray queries), whose face is square to the ray.
    /// The code after X makes the hit's geometric normal from them, which for a front face
    /// faces the ray's origin either way. Committed only, as [`Field::ObjectToWorld`].
    TriangleVertex(u8),
    /// Triangle +60: the corners' order in the node, which only makes the corners' addresses
    /// (whose loads are [`Field::TriangleVertex`]): 0x09, the order 0, 1, 2.
    TriangleOrder,
    /// Bottom structure header +60, read beside the corners: where its sign bit is set, three
    /// exponent bytes that scale them, and in bits 24 to 29 a 3x3 matrix from a table of the
    /// program's own that turns their normal: 0, neither (the host's corners are floats in
    /// the bottom level's space, as the stand-in ones are). Not a base: its value is no
    /// structure address.
    Scale,
}

/// Field registers per query ([`Field::slot`]): those a candidate body's query has.
pub(crate) const FIELD_REGS: u8 = 5;
/// Committed field registers of a site that lists matrix or corner loads
/// ([`Site::extended_fields`]): the five, the matrix's 12 elements and the corners' 9. Its
/// group's block has as many ([`spares_of`]).
pub(crate) const EXTENDED_FIELD_REGS: u8 = 26;

impl Field {
    /// Its register among a query's field registers; `None`: a constant ([`Self::constant`]).
    pub(crate) fn slot(self) -> Option<u8> {
        match self {
            Field::InstanceId => Some(0),
            Field::Contribution => Some(1),
            Field::InstanceIndex => Some(2),
            Field::Geometry => Some(3),
            Field::Primitive => Some(4),
            Field::ObjectToWorld(k) => Some(5 + k),
            Field::TriangleVertex(k) => Some(17 + k),
            Field::Base | Field::TriangleOrder | Field::Scale => None,
        }
    }

    /// The constant a load of a field without a register becomes.
    fn constant(self) -> u8 {
        match self {
            Field::TriangleOrder => 0x09,
            _ => 0,
        }
    }

    /// Matrix or corner elements: what only a site that lists them has registers for.
    fn extended(self) -> bool {
        matches!(self, Field::ObjectToWorld(_) | Field::TriangleVertex(_))
    }

    /// The bits the query does not give, which no use of the load may keep.
    fn unknown(self) -> u32 {
        match self {
            Field::InstanceId | Field::Contribution => 0xFF00_0000,
            Field::Geometry => 1,
            _ => 0,
        }
    }
}

/// A candidate body: the title code the walk runs for a non-opaque candidate,
/// kept as it is inside a per-lane `Proceed` loop. Offsets are of instructions; a block is
/// split where one falls inside it.
#[derive(Debug)]
pub(crate) struct Body {
    /// The body's first instruction.
    pub c: usize,
    /// The instruction where the walk takes over again: the select that copies the
    /// candidate into the committed registers where the decision register holds the commit
    /// value. It and the walk after it go; a `CommitNonOpaqueTriangleHit` takes its place.
    pub j: usize,
    /// The decision register (a VGPR) and the values of it that commit.
    pub decision: u8,
    pub commit: Commit,
    /// The candidate registers the body reads, with their meanings.
    pub candidates: &'static [(u8, Meaning)],
    /// The loads through the candidate pointers inside the body.
    pub loads: &'static [(usize, Field)],
    /// The scalar candidate registers the body reads (SGPRs below VCC), with their meanings:
    /// in the 32-bit form the walk keeps the candidate's instance in scalars, the whole wave
    /// at one instance ([`Meaning::Instance`], read as not 0, and [`Meaning::Offset`]), and
    /// where the body makes a hit kind from the candidate's face, the instance's flags whose
    /// counter-clockwise bit it XORs in ([`Meaning::Zero`], as a vector candidate's: the
    /// 32-bit screen probes, 3adb6fc86da11a5b).
    pub scalars: &'static [(u8, Meaning)],
}

/// Which values of a body's decision register commit the candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Commit {
    /// This value.
    Eq(u32),
    /// Any value but this one.
    Ne(u32),
}

/// The query's t min.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Tmin {
    Const(f32),
    /// A VGPR the walk does not write, which the walk's triangle test (the instruction at
    /// `test`, in W) compares t against: its value at E.
    Reg { reg: u8, test: usize },
}

/// One query site of a program.
#[derive(Debug)]
pub(crate) struct Site {
    pub entry: usize,
    pub exit: usize,
    /// The node test inside W the walk starts at (the top level's in the 32-bit form).
    pub test: usize,
    /// The 32-bit form: the bottom level's node test inside W. `None`: the 64-bit form, one
    /// node test for both levels.
    pub bottom: Option<usize>,
    /// The ray as the node test names it: t max, origin x y z, direction x y z (VGPRs, or an
    /// SGPR the walk copies into the test's VGPR: [`RAY_SGPR`]).
    pub ray: [u16; 7],
    /// The `s_load_dwordx4` of the structure view, with [`HEAP_VIEW`] where it reads the
    /// view heap at a computed index ([`Self::view_load`], [`Self::heap_view`]).
    pub view: usize,
    /// The loads of the structure's root pointer outside W.
    pub roots: &'static [usize],
    /// The query's constant flags: `AllocateRayQuery`'s, and `TraceRayInline`'s where
    /// `lane_flags` is `None`.
    pub flags: u32,
    /// A VGPR holding ray flags per lane in D3D's encoding (the walk reads it and does not
    /// write it): `TraceRayInline` takes `flags` OR its value at E. `None`: `flags` alone.
    pub lane_flags: Option<u8>,
    pub mask: u32,
    pub tmin: Tmin,
    pub outputs: &'static [(u8, Meaning)],
    /// The loads of committed fields after X. For a group, each load is listed with one of
    /// its sites (those at the join after all of them with the first) and takes its address
    /// from any of the group's committed pointers.
    pub loads: &'static [(usize, Field)],
    pub body: Option<Body>,
    /// The other sites of its group (their places in the program), each naming the same
    /// group: they write the same committed field registers, each under its own lanes, so
    /// that a load at a join of their lanes reads the fields of the site that committed
    /// last there, as the console's shared committed pointers name it. Empty: none.
    pub group: &'static [usize],
}

impl Site {
    /// The offset of the view load.
    pub(crate) fn view_load(&self) -> usize {
        self.view & !HEAP_VIEW
    }

    /// Whether the view load reads the view heap at a computed index ([`HEAP_VIEW`]).
    pub(crate) fn heap_view(&self) -> bool {
        self.view & HEAP_VIEW != 0
    }

    /// Whether a candidate body reads `r` as it was at E: an output that holds what the walk
    /// has committed (the committed hit, its t or kind or barycentrics, its instance) at a site
    /// that accepts the first hit. A commit ends the lane's walk, so its body runs before any
    /// commit, when the walk still holds the output's value at E; the substituted program
    /// writes the outputs only at X. (Not an output the walk counts in, [`Meaning::Zero`].)
    pub(crate) fn entry_in_body(&self, r: Reg) -> bool {
        use Meaning::*;
        self.flags & ACCEPT_FIRST_HIT_AND_END_SEARCH != 0
            && matches!(r, Reg::V(v) if self.outputs.iter().any(|o| {
                o.0 == v && matches!(o.1, Hit | Instance | CommittedTOrEntry | HitKind | BaryI | BaryJ)
            }))
    }

    /// Whether `r` is one of the listed outputs.
    fn output(&self, r: Reg) -> bool {
        self.meaning(r).is_some()
    }

    fn meaning(&self, r: Reg) -> Option<Meaning> {
        match r {
            Reg::V(v) => self.outputs.iter().find(|o| o.0 == v).map(|o| o.1),
            _ => None,
        }
    }

    /// Whether `r` is one of the body's candidate registers (vector or scalar).
    fn candidate(&self, r: Reg) -> bool {
        match (r, &self.body) {
            (Reg::V(v), Some(body)) => body.candidates.iter().any(|c| c.0 == v),
            (Reg::S(s), Some(body)) => body.scalars.iter().any(|c| c.0 == s),
            _ => false,
        }
    }

    /// The registers the query's trace reads besides EXEC: the ray, t min's register and the
    /// lane-flags register.
    fn ray_inputs(&self) -> Vec<Reg> {
        let mut regs: Vec<Reg> = self.ray.iter().map(|&r| ray_reg(r)).collect();
        if let Tmin::Reg { reg, .. } = self.tmin {
            regs.push(Reg::V(reg));
        }
        regs.extend(self.lane_flags.map(Reg::V));
        if self.mask & MASK_SGPR != 0 {
            regs.push(Reg::S(self.mask as u8));
        }
        dedup(regs)
    }

    /// The site and the other sites of its group, in order.
    fn members(&self, k: usize) -> Vec<usize> {
        let mut g: Vec<usize> = std::iter::once(k).chain(self.group.iter().copied()).collect();
        g.sort_unstable();
        g.dedup();
        g
    }

    /// Whether the site becomes one query at E, without a loop: it has no candidate body, or
    /// its flags force every triangle opaque, so that no candidate reaches its body. Such a
    /// body is listed only for the checks, which take it as they take a body the loop keeps
    /// (and so allow it a scalar load or a cross-lane operation: it is not emitted).
    pub(crate) fn opaque_query(&self) -> bool {
        self.body.is_none() || self.flags & FORCE_OPAQUE != 0
    }

    /// Whether the site's query gives the committed hit's fields beyond the hit, zero and
    /// t: one query at E ([`Self::opaque_query`]) that lists matrix or corner loads, or gives
    /// the instance pointer, hit kind or barycentrics (the other sites of a group list no
    /// loads: the first lists those after them all); a site whose query runs its body where
    /// it or another site of its group lists matrix or corner loads (its X' gives them).
    /// Its committed field registers are then [`EXTENDED_FIELD_REGS`]. No other site's
    /// translation changes.
    pub(crate) fn extended_fields(&self) -> bool {
        use Meaning::*;
        self.needs_positions()
            || (self.opaque_query() && self.outputs.iter().any(|o| matches!(o.1, Instance | HitKind | BaryI | BaryJ)))
    }

    /// Only these queries need the position pool and instance array. A site
    /// can also have extended outputs solely for a hit kind or barycentrics.
    pub(crate) fn needs_positions(&self) -> bool {
        let loads_positions = |s: &Site| s.loads.iter().any(|l| l.1.extended());
        loads_positions(self) || self.group_sites().into_iter().any(loads_positions)
    }

    /// The other sites of its group, where the site is one of the table's (found by its
    /// place) or of the entry the site finder is having checked; none for a site made
    /// elsewhere (the tests').
    fn group_sites(&self) -> Vec<&'static Site> {
        if self.group.is_empty() {
            return Vec::new();
        }
        // (or of the entry the site finder is having checked: [`FOUND`])
        let own = |e: &&'static Entry| e.sites.iter().any(|s| std::ptr::eq(s, self));
        let Some(entry) = table().iter().find(own).or_else(|| FOUND.with(std::cell::Cell::get).filter(|e| own(e))) else {
            return Vec::new();
        };
        self.group.iter().filter_map(|&k| entry.sites.get(k)).collect()
    }

    /// Its committed field registers.
    pub(crate) fn committed_field_count(&self) -> u8 {
        if self.extended_fields() { EXTENDED_FIELD_REGS } else { FIELD_REGS }
    }

    /// The outputs whose value at E the query keeps on a miss.
    fn entry_outputs(&self) -> Vec<Reg> {
        self.outputs.iter().filter(|o| o.1.reads_entry()).map(|o| Reg::V(o.0)).collect()
    }

    /// Whether the query's committed t is an output.
    pub(crate) fn needs_t(&self) -> bool {
        self.outputs.iter().any(|o| o.1 == Meaning::CommittedTOrEntry)
    }

    /// The registers the query reads besides EXEC: the ray, t min's register, and the
    /// outputs whose value at E it gives on a miss.
    fn inputs(&self) -> Vec<Reg> {
        dedup(self.ray_inputs().into_iter().chain(self.entry_outputs()).collect())
    }
}

/// `regs` without repeats, in order.
fn dedup(regs: Vec<Reg>) -> Vec<Reg> {
    let mut out: Vec<Reg> = Vec::with_capacity(regs.len());
    for r in regs {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

struct Entry {
    hash: u64,
    /// VGPRs the walks define that the code after X reads only where it wrote them again, by a
    /// reason the lane conditions do not follow (the entry's comments give it for each): the
    /// live-out check (check 4) lets them through. Their values after X are then no one's.
    unread: &'static [u8],
    /// The `v_readfirstlane_b32`s in the sites' candidate bodies (run once per instance,
    /// [`Range::waterfall`], or per lane in the 64-bit form) of a value the lanes the console
    /// runs the body with together may not share, which the translation makes each lane's own
    /// read of its own value ([`own_lane_check`] proves that this is a per-lane form of the
    /// program: every use of what such a read gives is a vector instruction's operand, in a
    /// lane that ran the read; or the read picks a descriptor, which each lane then loads for
    /// itself, and whose dwords only buffer loads in such lanes read as their resource).
    ///
    /// Why that is the console's program: the lanes in a body together are those whose walks
    /// had a candidate at one pass (at one instance, in the 32-bit form), which the console's
    /// walk order over its own structure decides and the host query does not reproduce (nor
    /// can any form of the substitution: the host's walk is another). A lane's work in the
    /// body depends on the other lanes only by its first lanes' reads ([`check_body`] refuses
    /// every other operation across lanes; a loop over the lanes' values serves each lane its
    /// own), so with every such read of a value the lanes may not share made the lane's own,
    /// each lane does what the console does for it when it runs the body alone (no other
    /// lane's walk with a candidate at that pass, a walk order the console may take as well as
    /// any other): the console's result wherever the lanes together share the value, which the
    /// title's code takes them to.
    own_lanes: &'static [usize],
    /// The loops after X the checks and the translation take pass by pass ([`unrolled`]),
    /// each by the offset of its head: a loop whose pass count the program fixes (scalar
    /// constants), copied once per pass, each copy with what its pass's scalars decide.
    unrolled: &'static [usize],
    sites: &'static [Site],
}

const ENTRIES: &[Entry] = include!("sites/table.rs");
/// The table, at one address ([`ENTRIES`] is a constant, which each use may copy): a site's
/// entry is found by the site's address (`Site::group_sites`).
static LISTED: &[Entry] = ENTRIES;

/// The table as the translator reads it: the listed entries, then those read from files on this
/// computer (`LARP_SITES_LOCAL`, see [`local`]; with `LARP_SITES_LOCAL_ONLY=1` those alone). Read
/// once; a listed program keeps its place.
fn table() -> &'static [Entry] {
    static TABLE: std::sync::OnceLock<&'static [Entry]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let only = local::only();
        let read = local::load(&|h| !only && LISTED.iter().any(|e| e.hash == h));
        if read.is_empty() && !only {
            return LISTED;
        }
        let copy = |e: &Entry| Entry { hash: e.hash, unread: e.unread, own_lanes: e.own_lanes, unrolled: e.unrolled, sites: e.sites };
        let mut all: Vec<Entry> = if only { Vec::new() } else { LISTED.iter().map(copy).collect() };
        let mut remaining = RT_COUNTS as usize / 4 - all.iter().map(|e| e.sites.len()).sum::<usize>();
        for e in read {
            if let Err(why) = host_compatible(&e) {
                note(e.hash, &why);
            } else if e.sites.len() > remaining {
                note(e.hash, "local sites exceed the diagnostic counter buffer");
            } else {
                remaining -= e.sites.len();
                all.push(e);
            }
        }
        Box::leak(all.into_boxed_slice())
    })
}

thread_local! {
    /// The entry the site finder ([`derive`]) is having checked: its sites are not the
    /// table's, and a site finds the others of its group through it ([`Site::group_sites`]).
    static FOUND: std::cell::Cell<Option<&'static Entry>> = const { std::cell::Cell::new(None) };
}

mod derive {
    //! The sites of a program found from its code, without the table: the first stage of reading the
    //! walks by rule in place of listing them by hand (`LARP_SITES_DERIVE=1`: one `RT-DERIVE` line a
    //! site in the log, for every program with a node test; nothing is substituted from it yet).
    //!
    //! Found here, each as [`super::check_site`] and [`super::memory_check`] later demand it:
    //! - the node tests (`image_bvh64_intersect_ray`, or `image_bvh_intersect_ray` twice, top and
    //!   bottom level);
    //! - the walk: of the loops around a node test, outermost first, the first that holds only one
    //!   site's node tests, is entered from outside at one block (E) and leaves to one block (X),
    //!   with W the blocks reachable from E without passing X;
    //! - the ray's registers, from the first node test's operands;
    //! - the structure view: the `s_load_dwordx4` whose descriptor the node test takes its nodes from.
    //!
    //! - the root loads: the dword loads outside the walks through the view's descriptor.
    //!
    //! - the query's flags, instance mask and t min ([`query`]).
    //!
    //! Not found yet (the table's other fields): the outputs and
    //! their meanings, the field loads, the candidate bodies, the pairs.
    //!
    //! For a program in the table the line says whether each found site is the listed one: the
    //! table is the ground the finder is measured on.

    use super::{Fields, HashSet, Inst, Meaning, Program, Reg, follow, inst_at, regs_of, table};

    /// A site as found.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct Found {
        pub entry: usize,
        pub exit: usize,
        pub test: usize,
        pub bottom: Option<usize>,
        pub ray: [u8; 7],
        /// Every view load whose descriptor reaches the node test.
        pub views: Vec<usize>,
        /// The view load taken: the last of them before E in the code.
        pub view: Option<usize>,
        /// The loads outside the walks through that view's descriptor (the root pointer's), each given
        /// to the next site of its view after it in the code.
        pub roots: Vec<usize>,
        /// Each root load with the view load whose descriptor it goes through.
        pub root_views: Vec<(usize, usize)>,
        /// W, by block.
        pub walk: Vec<bool>,
    }

    fn reach(p: &Program, from: usize, allowed: &[bool], back: bool) -> Vec<bool> {
        let mut seen = vec![false; p.blocks.len()];
        let mut work = vec![from];
        seen[from] = true;
        while let Some(b) = work.pop() {
            let next = if back { p.blocks[b].preds.clone() } else { p.blocks[b].exit.successors().to_vec() };
            for s in next {
                if allowed[s] && !seen[s] {
                    seen[s] = true;
                    work.push(s);
                }
            }
        }
        seen
    }

    /// The loops around block `t`, outermost first: the blocks strongly connected with `t`, then
    /// those still so once the blocks entered from outside are taken away, and so on.
    fn loops_around(p: &Program, reached: &[bool], t: usize) -> Vec<Vec<bool>> {
        let mut allowed = reached.to_vec();
        let mut chain = Vec::new();
        loop {
            let fwd = reach(p, t, &allowed, false);
            let bwd = reach(p, t, &allowed, true);
            let scc: Vec<bool> = fwd.iter().zip(&bwd).map(|(a, b)| *a && *b).collect();
            let cyclic = p.blocks[t].exit.successors().iter().any(|&s| scc[s]);
            if !cyclic {
                return chain;
            }
            let heads: Vec<usize> = (0..p.blocks.len())
                .filter(|&b| scc[b] && p.blocks[b].preds.iter().any(|&q| reached[q] && allowed[q] && !scc[q]))
                .collect();
            chain.push(scc.clone());
            if heads.is_empty() || heads.contains(&t) || chain.len() > 16 {
                return chain;
            }
            allowed = scc;
            for h in heads {
                allowed[h] = false;
            }
        }
    }

    fn node_test(inst: &Inst) -> bool {
        inst.name().starts_with("image_bvh")
    }

    /// The walk a loop is, if it is one: E, X and W.
    fn walk_of(p: &Program, reached: &[bool], scc: &[bool]) -> Option<(usize, usize, Vec<bool>)> {
        let entries: Vec<usize> =
            (0..p.blocks.len()).filter(|&b| scc[b] && p.blocks[b].preds.iter().any(|&q| reached[q] && !scc[q])).collect();
        let [e] = entries[..] else { return None };
        let mut exits: Vec<usize> =
            (0..p.blocks.len()).filter(|&b| scc[b]).flat_map(|b| p.blocks[b].exit.successors()).filter(|&s| !scc[s]).collect();
        exits.sort_unstable();
        exits.dedup();
        // X is the block W, reached from E without passing it, leaves to and to no other: one of
        // the blocks the loop leaves to, or, where the loop leaves to several (the 32-bit form: its
        // ways out meet again), the first block every way out comes to. Of the blocks that do, the
        // one with the smallest W.
        let all = vec![true; p.blocks.len()];
        let mut common = vec![true; p.blocks.len()];
        for &t in &exits {
            let from = reach(p, t, &all, false);
            common.iter_mut().zip(&from).for_each(|(c, f)| *c &= *f);
        }
        let mut best: Option<(usize, usize, Vec<bool>)> = None;
        for x in (0..p.blocks.len()).filter(|&x| common[x] && !scc[x]) {
            let mut allowed = vec![true; p.blocks.len()];
            allowed[x] = false;
            let w = reach(p, e, &allowed, false);
            let one_exit = (0..p.blocks.len()).filter(|&b| w[b]).all(|b| p.blocks[b].exit.successors().iter().all(|&s| w[s] || s == x));
            let one_entry = (0..p.blocks.len()).filter(|&b| w[b] && b != e).all(|b| p.blocks[b].preds.iter().all(|&q| w[q] || !reached[q]));
            let reaches = (0..p.blocks.len()).filter(|&b| w[b]).any(|b| p.blocks[b].exit.successors().contains(&x));
            let size = w.iter().filter(|&&k| k).count();
            if one_exit && one_entry && reaches && best.as_ref().is_none_or(|(_, _, old)| size < old.iter().filter(|&&k| k).count()) {
                best = Some((e, x, w));
            }
        }
        // A block that only branches on is not where the code after the walk begins: X is where it
        // goes (the 32-bit form leaves through an `s_branch` over the code of the lanes that did
        // not walk).
        best.map(|(e, mut x, w)| {
            let mut moved = false;
            for _ in 0..8 {
                let block = &p.blocks[x];
                let next = block.exit.successors();
                if next.len() == 1 && next[0] != x && !scc[next[0]] && block.insts.iter().all(|i| i.name() == "s_branch") {
                    x = next[0];
                    moved = true;
                } else {
                    break;
                }
            }
            if !moved {
                return (e, x, w);
            }
            let mut allowed = vec![true; p.blocks.len()];
            allowed[x] = false;
            let w = reach(p, e, &allowed, false);
            (e, x, w)
        })
    }

    /// The sites of `p`, by entry offset, and the node tests no walk was found for.
    pub(super) fn find(p: &Program) -> (Vec<Found>, Vec<usize>) {
        let mut reached = vec![false; p.blocks.len()];
        for b in crate::ir::reverse_postorder(&p.blocks) {
            reached[b] = true;
        }
        let tests: Vec<(usize, usize, bool)> = p
            .blocks
            .iter()
            .enumerate()
            .filter(|(b, _)| reached[*b])
            .flat_map(|(b, block)| block.insts.iter().filter(|i| node_test(i)).map(move |i| (b, i.machine.offset, i.name() == "image_bvh64_intersect_ray")))
            .collect();
        // The view loads, each with the values its descriptor reaches.
        let order = crate::ir::reverse_postorder(&p.blocks);
        let mut views: Vec<(usize, HashSet<super::Value>)> = Vec::new();
        for block in &p.blocks {
            for inst in block.insts.iter().filter(|i| i.name() == "s_load_dwordx4") {
                let mut from: HashSet<super::Value> = inst.writes.iter().map(|w| w.1).collect();
                while order.iter().fold(false, |c, &b| follow(&p.blocks[b], &mut from) | c) {}
                views.push((inst.machine.offset, from));
            }
        }
        let mut found: Vec<Found> = Vec::new();
        let mut lost: Vec<usize> = Vec::new();
        for &(b, offset, wide) in &tests {
            if found.iter().any(|f| f.test == offset || f.bottom == Some(offset)) {
                continue;
            }
            let want = if wide { 1 } else { 2 };
            // (the innermost loop that is such a walk: a program may loop over its rays around it)
            let site = loops_around(p, &reached, b)
                .into_iter()
                .filter_map(|scc| {
                    let (e, x, w) = walk_of(p, &reached, &scc)?;
                    let mut inside: Vec<usize> =
                        (0..p.blocks.len()).filter(|&k| w[k]).flat_map(|k| p.blocks[k].insts.iter()).filter(|i| node_test(i)).map(|i| i.machine.offset).collect();
                    inside.sort_unstable();
                    inside.dedup();
                    (inside.len() == want && inside.contains(&offset)).then_some((e, x, inside))
                })
                .last();
            let Some((e, x, inside)) = site else {
                if std::env::var_os("LARP_SITES_DERIVE_WHY").is_some() {
                    for (n, scc) in loops_around(p, &reached, b).iter().enumerate() {
                        let blocks: Vec<usize> = (0..p.blocks.len()).filter(|&k| scc[k]).collect();
                        let entries: Vec<String> = blocks.iter().filter(|&&k| p.blocks[k].preds.iter().any(|&q| reached[q] && !scc[q])).map(|&k| format!("{:#x}", p.blocks[k].offset)).collect();
                        let mut exits: Vec<String> = blocks.iter().flat_map(|&k| p.blocks[k].exit.successors()).filter(|&s| !scc[s]).map(|s| format!("{:#x}", p.blocks[s].offset)).collect();
                        exits.sort();
                        exits.dedup();
                        let tests: Vec<String> = blocks.iter().flat_map(|&k| p.blocks[k].insts.iter()).filter(|i| node_test(i)).map(|i| format!("{:#x}", i.machine.offset)).collect();
                        eprintln!("RT-DERIVE-WHY test {offset:#x} loop {n}: {} blocks, entries {entries:?}, exits {exits:?}, tests {tests:?}, walk {}", blocks.len(), walk_of(p, &reached, scc).is_some());
                    }
                }
                lost.push(offset);
                continue;
            };
            // The top level's test is the one whose nodes come from a view (the 32-bit form); the
            // 64-bit form has one.
            let feeds = |test: &Inst, from: &HashSet<super::Value>| match &test.fields {
                Fields::Image { addr, rsrc, .. } if wide => {
                    let _ = rsrc;
                    addr.iter().flat_map(regs_of).take(2).any(|r| test.read(r).is_some_and(|v| from.contains(&v)))
                }
                Fields::Image { rsrc, .. } => regs_of(rsrc).first().is_some_and(|&r| test.read(r).is_some_and(|v| from.contains(&v))),
                _ => false,
            };
            let top = inside[0];
            let Some((_, test)) = inst_at(p, top) else { continue };
            let Fields::Image { addr, .. } = &test.fields else { continue };
            let regs: Vec<u8> = addr
                .iter()
                .flat_map(regs_of)
                .filter_map(|r| match r {
                    Reg::V(v) => Some(v),
                    _ => None,
                })
                .collect();
            let skip = if wide { 2 } else { 1 };
            let Some(ray) = regs.get(skip..skip + 7).and_then(|r| <[u8; 7]>::try_from(r).ok()) else {
                lost.push(offset);
                continue;
            };
            let seen: Vec<usize> = views.iter().filter(|(_, from)| feeds(test, from)).map(|(o, _)| *o).collect();
            let entry = p.blocks[e].offset;
            let view = seen.iter().copied().filter(|&o| o < entry).max().or_else(|| seen.iter().copied().min());
            let mut allowed = vec![true; p.blocks.len()];
            allowed[x] = false;
            let walk = reach(p, e, &allowed, false);
            found.push(Found { entry, exit: p.blocks[x].offset, test: top, bottom: inside.get(1).copied(), ray, views: seen, view, roots: Vec::new(), root_views: Vec::new(), walk });
        }
        found.sort_by_key(|f| f.entry);
        // The root loads: outside every walk, a scalar or global dword load whose address comes from a
        // view's descriptor, followed outside the walks.
        let in_walk: Vec<bool> = (0..p.blocks.len()).map(|b| found.iter().any(|f| f.walk[b])).collect();
        let inside = |b: usize| in_walk[b];
        let mut loads: Vec<(usize, usize)> = Vec::new();
        for (view, _) in &views {
            // (any view a site's test is fed from: the one loaded nearest before a walk is not
            // always its own)
            if !found.iter().any(|f| f.views.contains(view)) {
                continue;
            }
            let Some((_, load)) = inst_at(p, *view) else { continue };
            let mut from: HashSet<super::Value> = load.writes.iter().map(|w| w.1).collect();
            while order.iter().filter(|&&b| !inside(b)).fold(false, |c, &b| follow(&p.blocks[b], &mut from) | c) {}
            for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| reached[*b] && !inside(*b)) {
                let _ = b;
                for inst in &block.insts {
                    if matches!(inst.name(), "global_load_dword" | "s_load_dword") && inst.reads.iter().any(|(_, v)| from.contains(v)) {
                        loads.push((*view, inst.machine.offset));
                    }
                }
            }
        }
        loads.sort_unstable();
        loads.dedup();
        // A root load is a site's when the pointer it loads reaches the site's walk (it is where the
        // walk starts); the site's view is then that load's. (A root is loaded once and may serve
        // sites far below it.)
        for (view, offset) in loads {
            let Some((_, load)) = inst_at(p, offset) else { continue };
            // The pointer itself, through joins and copies outside the walks (not what is worked out
            // from it: the program's own loops would carry that into every walk).
            let mut from: HashSet<super::Value> = load.writes.iter().map(|w| w.1).collect();
            loop {
                let mut grew = false;
                for &b in order.iter().filter(|&&b| !inside(b)) {
                    for ph in &p.blocks[b].phis {
                        if !from.contains(&ph.value) && ph.args.iter().any(|a| from.contains(a)) {
                            grew |= from.insert(ph.value);
                        }
                    }
                    for inst in &p.blocks[b].insts {
                        if inst.name().ends_with("_mov_b32") && inst.reads.iter().any(|(_, v)| from.contains(v)) {
                            for w in &inst.writes {
                                grew |= from.insert(w.1);
                            }
                        }
                    }
                }
                if !grew {
                    break;
                }
            }
            for f in found.iter_mut().filter(|f| f.views.contains(&view)) {
                let read = (0..p.blocks.len()).filter(|&b| f.walk[b]).any(|b| {
                    p.blocks[b].phis.iter().any(|ph| ph.args.iter().any(|a| from.contains(a)))
                        || p.blocks[b].insts.iter().any(|i| i.reads.iter().any(|(_, v)| from.contains(v)))
                });
                if read {
                    f.root_views.push((view, offset));
                    f.roots.push(offset);
                    if f.roots.len() == 1 {
                        f.view = Some(view);
                    }
                }
            }
        }
        for f in &mut found {
            f.roots.sort_unstable();
            f.roots.dedup();
        }
        (found, lost)
    }

    /// `LARP_SITES_DERIVE_DUMP=<hash>`: the code of each walk of that program, of the 0x180 bytes
    /// before its entry and of the 0x140 from its exit on, with where each block goes, a line an instruction, for reading the forms the next stages look for.
    pub(super) fn dump(hash: u64, p: &Program) {
        static WHICH: std::sync::OnceLock<Vec<u64>> = std::sync::OnceLock::new();
        let which = WHICH.get_or_init(|| {
            std::env::var("LARP_SITES_DERIVE_DUMP").unwrap_or_default().split(',').filter_map(|h| u64::from_str_radix(h.trim(), 16).ok()).collect()
        });
        if !which.contains(&hash) {
            return;
        }
        let (found, _) = find(p);
        for (k, f) in found.iter().enumerate() {
            let mut lines: Vec<(usize, String)> = Vec::new();
            for (b, block) in p.blocks.iter().enumerate() {
                let before = block.offset < f.entry && block.offset + 0x180 >= f.entry;
                // (and the 0x140 bytes from X on: what the code after the walk does first)
                // (`LARP_SITES_DERIVE_DUMP_AFTER=<hex>`: that many bytes from X on instead)
                static AFTER: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
                let span = *AFTER.get_or_init(|| std::env::var("LARP_SITES_DERIVE_DUMP_AFTER").ok().and_then(|v| usize::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok()).unwrap_or(0x140));
                let after = block.offset >= f.exit && block.offset < f.exit + span;
                if !(f.walk[b] || before || after) {
                    continue;
                }
                let mark = if f.walk[b] { 'W' } else if after { 'X' } else { '-' };
                for inst in &block.insts {
                    lines.push((inst.machine.offset, format!("{mark} b{b} {:#07x} {}", inst.machine.offset, inst.machine.text(p.wave64))));
                }
                // (where the block goes)
                let end = block.insts.last().map_or(block.offset, |i| i.machine.offset) + 1;
                let to: Vec<String> = block.exit.successors().iter().map(|&t| format!("b{t}@{:#x}", p.blocks[t].offset)).collect();
                lines.push((end, format!("{mark} b{b}   -> {}", to.join(", "))));
            }
            lines.sort();
            lines.dedup();
            for (_, line) in lines {
                eprintln!("RT-DUMP {hash:016x} site {k}: {line}");
            }
        }
    }

    /// What a walk's code says of the query: its flags, its instance mask and its t min, each `None`
    /// where the code has not the form read here; and the forms seen, as text, for the log.
    ///
    /// The forms (the console compiler's inlined traversal, its constants folded):
    /// - the instance mask: in the block the walk enters for an instance node (after
    ///   `v_cmpx_eq_u32 exec, 6, kind` and its branch), an AND of instance +48 with a literal of the
    ///   top byte alone (the mask), or a shift right by 24 + n (the one bit n); neither: every
    ///   instance (0xff);
    /// - the face cull: the constant the winding product is multiplied by (`v_mul_i32_i24 d, C, d`):
    ///   0 none, 1 back faces, -1 front faces;
    /// - opacity: what is OR'd to the two winding bits (`v_and_or_b32 d, d, 3, Z`, or an AND with 3
    ///   then an OR): 8 force non-opaque, 4 force opaque, a register the instance's own; and whether
    ///   the triangle path tests the opaque bit at all (`v_and_or_b32 d, x, 1, y` then
    ///   `v_cmpx_ne_u32 exec, 1, d`): without the test every triangle commits, which is force opaque;
    /// - first hit: in the block that compares the candidate's t with the ray's t max, the walk's
    ///   action is set to 0 where the triangle is taken (`v_cndmask_b32 a, 0, 3, taken`);
    /// - t min: the other compare of that t in the block: with 0, or with a register.
    pub(super) struct Query {
        pub flags: Option<u32>,
        pub mask: Option<u32>,
        /// The register and the compare's offset; `None` in a `Some`: the constant 0.
        pub tmin: Option<Option<(u8, usize)>>,
        /// The register that holds flags per lane ([`super::Site::lane_flags`]).
        pub lane_flags: Option<u8>,
        pub seen: String,
    }

    fn query(p: &Program, f: &Found) -> Query {
        let ops = |t: &str| -> Vec<String> { t.split_once(' ').map_or_else(Vec::new, |(_, o)| o.split(", ").map(|x| x.split(' ').next().unwrap_or("").to_string()).collect()) };
        let name_of = |t: &str| t.split(' ').next().unwrap_or("").to_string();
        let blocks: Vec<usize> = (0..p.blocks.len()).filter(|&b| f.walk[b]).collect();
        let text = |b: usize| -> Vec<(usize, String)> { p.blocks[b].insts.iter().map(|i| (i.machine.offset, i.machine.text(p.wave64))).collect() };
        let tmax = format!("v{}", f.ray[0]);
        let (mut masks, mut culls, mut opq, mut first, mut tmins) = (Vec::<(u32, usize)>::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut bit_regs, mut bit_tests, mut literal_masks) = (Vec::<String>::new(), Vec::<String>::new(), Vec::<(u32, usize)>::new());
        let mut seen_blocks: HashSet<usize> = HashSet::default();
        for &b in &blocks {
            // A block and its copies share their code: read each offset once.
            if !seen_blocks.insert(p.blocks[b].offset) {
                continue;
            }
            let lines = text(b);
            // The instance block: entered where the node's kind is 6.
            if let [.., (_, c), (o, br)] = &lines[..]
                && c.starts_with("v_cmpx_eq_u32 exec_lo, 6, ")
                && br.starts_with("s_cbranch_execz")
            {
                let next = p.blocks[b].exit.successors().into_iter().filter(|&s| p.blocks[s].offset > *o).min_by_key(|&s| p.blocks[s].offset);
                if let Some(n) = next {
                    let mut found_mask = None;
                    for (o, t) in text(n) {
                        let a = ops(&t);
                        if found_mask.is_none()
                            && matches!(name_of(&t).as_str(), "v_lshrrev_b32" | "s_lshr_b32")
                            && a.len() == 3
                            && let Some(n) = a.iter().skip(1).find_map(|x| x.parse::<u32>().ok())
                            && (24..32).contains(&n)
                        {
                            found_mask = Some((1 << (n - 24), o));
                        }
                    }
                    if let Some(m) = found_mask {
                        masks.push(m);
                    }
                }
            }
            for (k, (o, t)) in lines.iter().enumerate() {
                let (name, a) = (name_of(t), ops(t));
                if name == "v_mul_i32_i24" && a.len() == 3 && matches!(a[1].as_str(), "0" | "1" | "-1") {
                    culls.push((a[1].clone(), *o));
                }
                if name == "v_and_or_b32" && a.len() == 4 && a[2] == "3" {
                    opq.push((a[3].clone(), *o));
                }
                if name == "v_and_b32" && a.len() == 3 && a[1] == "3" && a[0] == a[2] {
                    // The OR may stand a few instructions on.
                    for (o2, t2) in lines.iter().skip(k + 1).take(4) {
                        let b2 = ops(t2);
                        if t2.starts_with("v_or_b32") && b2.len() == 3 && b2[0] == a[0] && b2[2] == a[0] {
                            opq.push((b2[1].clone(), *o2));
                            break;
                        }
                    }
                }
                if name == "v_and_or_b32" && a.len() == 4 && a[2] == "1" {
                    bit_regs.push(a[0].clone());
                }
                if name == "v_cmpx_ne_u32" && a.len() == 3 && a[1] == "1" {
                    bit_tests.push(a[2].clone());
                }
                // An AND with a literal of the top byte alone, anywhere in the walk (the 32-bit form
                // tests the mask in scalar code, outside the instance block of the 64-bit form).
                if matches!(name.as_str(), "v_and_b32" | "s_and_b32") {
                    for x in &a {
                        if let Some(h) = x.strip_prefix("lit(0x").and_then(|h| h.strip_suffix(')')).and_then(|h| u32::from_str_radix(h, 16).ok())
                            && h & 0x00ff_ffff == 0
                            && h != 0
                        {
                            literal_masks.push((h >> 24, *o));
                        }
                    }
                }
            }
            // The block that compares a candidate's t with t max.
            let t_reg = lines.iter().find_map(|(_, t)| {
                let (name, a) = (name_of(t), ops(t));
                (name.starts_with("v_cmp") && name.ends_with("_f32") && a.len() == 3 && (a[1] == tmax || a[2] == tmax)).then(|| if a[1] == tmax { a[2].clone() } else { a[1].clone() })
            });
            if let Some(t_reg) = t_reg {
                let mut action = None;
                for (o, t) in &lines {
                    let (name, a) = (name_of(t), ops(t));
                    // The 64-bit form: the action 0 where the triangle is taken, in this block.
                    if name == "v_cndmask_b32" && a.len() == 4 && ((a[1] == "0" && a[2] == "3") || (a[1] == "3" && a[2] == "0")) {
                        first.push(*o);
                    }
                    if name == "v_mov_b32" && a.len() == 2 && a[1] == "3" {
                        action = Some(a[0].clone());
                    }
                    if matches!(name.as_str(), "v_cmp_gt_f32" | "v_cmp_le_f32") && a.len() == 3 && a[2] == t_reg && a[1] != tmax {
                        tmins.push((a[1].clone(), *o));
                    }
                    if matches!(name.as_str(), "v_cmp_ge_f32" | "v_cmp_lt_f32") && a.len() == 3 && a[1] == t_reg && a[2] != tmax {
                        tmins.push((a[2].clone(), *o));
                    }
                }
                // The 32-bit form: the action is 3 in this block and 0 in the block the taken
                // triangles go on to (the next in the code).
                if let (Some(action), Some((last, _))) = (action, lines.last()) {
                    let next = p.blocks[b].exit.successors().into_iter().filter(|&s| p.blocks[s].offset > *last).min_by_key(|&s| p.blocks[s].offset);
                    if let Some(n) = next {
                        for (o, t) in text(n) {
                            if t == format!("v_mov_b32 {action}, 0") {
                                first.push(o);
                            }
                        }
                    }
                }
            }
        }
        let one = |v: &[(String, usize)]| -> Option<String> {
            let mut all: Vec<&String> = v.iter().map(|x| &x.0).collect();
            all.sort();
            all.dedup();
            (all.len() == 1).then(|| all[0].clone())
        };
        let tests = bit_tests.iter().filter(|r| bit_regs.contains(r)).count();
        // The 32-bit form tests the mask in scalar code after the top level's node test: the first of
        // an AND with a top-byte literal, a sign test of instance +48 (bit 31: 0x80), a test of one
        // bit from 24 up.
        // The 64-bit form's threshold test: `v_cmp_lt_u32 m, lit(K), w` (or `gt` the other way round), K
        // low ones from bit 24 up, w the instance's +48 as loaded (`v_or_b32 a, 48, a`, then the load
        // through a): the instance is taken where a mask bit above K's is set.
        for &b in &blocks {
            let tb = text(b);
            for (k, (o, t)) in tb.iter().enumerate() {
                let (name, a) = (name_of(t), ops(t));
                if !matches!(name.as_str(), "v_cmp_lt_u32" | "v_cmp_gt_u32") || a.len() != 3 {
                    continue;
                }
                let (lit, word) = if name == "v_cmp_lt_u32" { (&a[1], &a[2]) } else { (&a[2], &a[1]) };
                let Some(kv) = lit.strip_prefix("lit(0x").and_then(|h| h.strip_suffix(')')).and_then(|h| u32::from_str_radix(h, 16).ok()) else { continue };
                if kv < 0x00ff_ffff || !kv.wrapping_add(1).is_power_of_two() {
                    continue;
                }
                // (the word's load, in the walk: through an address +48 was OR'd into)
                let wn = word.trim_start_matches('v');
                let loaded = blocks.iter().any(|&lb| {
                    let lt = text(lb);
                    lt.iter().enumerate().any(|(i, (_, u))| {
                        let la = ops(u);
                        name_of(u).starts_with("global_load_dword")
                            && la.first().is_some_and(|d| d == word || d.starts_with(&format!("v[{wn}:")))
                            && la.get(1).is_some_and(|ad| {
                                let an = ad.trim_start_matches("v[").split(':').next().unwrap_or("").to_string();
                                lt[..i].iter().rev().take(6).any(|(_, v)| name_of(v) == "v_or_b32" && ops(v) == vec![format!("v{an}"), "48".to_string(), format!("v{an}")])
                            })
                    })
                });
                let _ = k;
                if loaded {
                    literal_masks.push((!(kv >> 24) & 0xff, *o));
                }
            }
        }
        // The mask the program picks at run time, in a scalar: `s_lshl_b32 t, sM, 24`, then
        // `v_and_b32 d, t, w` (w the instance's +48) and a compare of d with 0: the mask is sM's value
        // (`MASK_SGPR | M`), where the walk does not write sM.
        for &b in &blocks {
            let tb = text(b);
            for (k, (o, t)) in tb.iter().enumerate() {
                let a = ops(t);
                if name_of(t) != "s_lshl_b32" || a.len() != 3 || a[2] != "24" {
                    continue;
                }
                let Some(m) = a[1].strip_prefix('s').and_then(|n| n.parse::<u8>().ok()) else { continue };
                // (the 32-bit form tests it in scalars: `s_and_b32 d, t, w`)
                let used = tb.iter().skip(k + 1).take(6).any(|(_, u)| matches!(name_of(u).as_str(), "v_and_b32" | "s_and_b32") && ops(u).iter().skip(1).any(|x| *x == a[0]));
                let written = blocks.iter().any(|&wb| p.blocks[wb].insts.iter().any(|i| i.write(Reg::S(m)).is_some()));
                if used && !written {
                    literal_masks.push((super::MASK_SGPR | u32::from(m), *o));
                }
            }
        }
        let mut scalar_mask = None;
        let mut seen_word: Vec<String> = Vec::new();
        if f.bottom.is_some() {
            let mut all: Vec<(usize, String)> = blocks.iter().flat_map(|&b| text(b)).filter(|(o, _)| *o > f.test).collect();
            all.sort();
            all.dedup();
            // The word tested is instance +48 as the walk loads it: the address is made by
            // `s_or_b32 a, base, 48`, the load through `a` gives the word's register, and the test is
            // the first on that register before it is written again. No test: every instance.
            // (The address may pass through a register of the wave on its way: `v_mov_b32 v, a`, a
            // select that keeps one of two addresses, `v_readfirstlane_b32 s, v`.)
            let mut addr: Option<String> = None;
            let mut carried: Vec<String> = Vec::new();
            let mut word: Option<String> = None;
            for (k, (o, t)) in all.iter().enumerate() {
                let (o, t) = (*o, t.clone());
                let (name, a) = (name_of(&t), ops(&t));
                if word.is_none() {
                    if name == "s_or_b32" && a.len() == 3 && a[2] == "48" {
                        addr = Some(a[0].clone());
                        carried.clear();
                    } else if addr.as_ref().is_some_and(|ad| name == "v_mov_b32" && a.len() == 2 && a[1] == *ad) {
                        carried.push(a[0].clone());
                    } else if name == "v_readfirstlane_b32" && a.len() == 2 && carried.contains(&a[1]) {
                        addr = Some(a[0].clone());
                    } else if a.first().is_some_and(|d| carried.contains(d)) && !(name == "v_cndmask_b32" && a[1..].contains(&a[0])) {
                        carried.retain(|c| *c != a[0]);
                    } else if let Some(ad) = &addr
                        && name.starts_with("s_load_dword")
                        && a.len() >= 2
                        && (a[1] == *ad || a[1].starts_with(&format!("s[{}:", ad.trim_start_matches('s'))))
                    {
                        word = Some(a[0].strip_prefix("s[").and_then(|r| r.split(':').next()).map_or_else(|| a[0].clone(), |n| format!("s{n}")));
                    }
                    continue;
                }
                let w = word.clone().unwrap_or_default();
                let reads = a.iter().skip(if name.starts_with("s_cmp") || name.starts_with("s_bitcmp") { 0 } else { 1 }).any(|x| *x == w);
                if reads {
                    let literal = a.iter().find_map(|x| x.strip_prefix("lit(0x").and_then(|h| h.strip_suffix(')')).and_then(|h| u32::from_str_radix(h, 16).ok()));
                    let number = a.last().and_then(|x| x.parse::<u32>().ok());
                    let found = match name.as_str() {
                        "s_and_b32" => literal.filter(|h| h & 0x00ff_ffff == 0 && *h != 0).map(|h| h >> 24),
                        "s_cmp_lt_i32" | "s_cmp_ge_i32" | "s_cmp_gt_i32" | "s_cmp_le_i32" if a.len() == 2 && matches!(a[1].as_str(), "0" | "-1") => Some(0x80),
                        "s_bitcmp1_b32" | "s_bitcmp0_b32" => number.filter(|n| (24..32).contains(n)).map(|n| 1 << (n - 24)),
                        // The word against a threshold of low ones (`s_cmp_lt_u32 K, w`, K made just
                        // before by `s_brev_b32 k, C` or a literal move): past it where a mask bit above
                        // K's is set.
                        "s_cmp_lt_u32" | "s_cmp_gt_u32" if a.len() == 2 => {
                            let other = if a[0] == w { &a[1] } else { &a[0] };
                            let made = all[..k].iter().rev().map(|(_, u)| (name_of(u), ops(u))).find(|(_, b)| b.first() == Some(other));
                            let k_value = made.and_then(|(n2, b)| {
                                let lit = b.get(1).and_then(|x| x.strip_prefix("lit(0x").and_then(|h| h.strip_suffix(')')).and_then(|h| u32::from_str_radix(h, 16).ok()).or_else(|| x.parse::<i32>().ok().map(|v| v as u32)));
                                match n2.as_str() {
                                    "s_brev_b32" => lit.map(u32::reverse_bits),
                                    "s_mov_b32" => lit,
                                    _ => None,
                                }
                            });
                            // (or K the compare's own literal)
                            let k_value = k_value.or(literal);
                            k_value.filter(|k| *k >= 0x00ff_ffff && (k.wrapping_add(1)).is_power_of_two()).map(|k| !(k >> 24) & 0xff)
                        }
                        // A field of one bit: the literal is the width in the high half, the place in the low.
                        "s_bfe_u32" => literal.filter(|h| h >> 16 == 1 && (24..32).contains(&(h & 0xffff))).map(|h| 1 << ((h & 0xffff) - 24)),
                        // A shift right by 24 + n: the one bit n where the next use of the result takes
                        // its lowest bit (`s_and_b32 x, d, 1`), else every bit from n up.
                        "s_lshr_b32" if a.len() == 3 && a[1] == w => number.filter(|n| (24..32).contains(n)).map(|n| {
                            let d = &a[0];
                            let next = all.iter().skip(k + 1).map(|(_, u)| (name_of(u), ops(u))).find(|(_, b)| b.iter().skip(1).any(|x| x == d) || (b.len() == 2 && b[0] == *d));
                            let one_bit = next.is_some_and(|(n2, b)| n2 == "s_and_b32" && b.len() == 3 && b.iter().skip(1).any(|x| x == "1"));
                            if one_bit { 1 << (n - 24) } else { (0xffu32 << (n - 24)) & 0xff }
                        }),
                        _ => None,
                    };
                    if let Some(m) = found {
                        scalar_mask = Some((m, o));
                        break;
                    }
                    seen_word.push(format!("{t}@{o:#x}"));
                }
                if !name.starts_with("s_cmp") && !name.starts_with("s_bitcmp") && a.first().is_some_and(|d| *d == w) {
                    break;
                }
            }
            // Where the word's load has another form (four dwords through an address made
            // elsewhere): one bit of a word the walk loads in scalars, shifted down and compared with
            // 1 (`s_lshr_b32 d, w, 24 + n`, `s_and_b32 d, 1, d`, `s_cmp_eq_u32 d, 1`): the mask's bit n.
            if scalar_mask.is_none() && word.is_none() {
                let loaded = |w: &str| {
                    let n = w.trim_start_matches('s');
                    all.iter().any(|(_, t)| name_of(t).starts_with("s_load_dword") && ops(t).first().is_some_and(|d| d == w || d.starts_with(&format!("s[{n}:"))))
                };
                let mut bits: Vec<(u32, usize)> = Vec::new();
                for (k, (o, t)) in all.iter().enumerate() {
                    let a = ops(t);
                    if name_of(t) != "s_lshr_b32" || a.len() != 3 || !loaded(&a[1]) {
                        continue;
                    }
                    let Some(n) = a[2].parse::<u32>().ok().filter(|n| (24..32).contains(n)) else { continue };
                    let and = all.get(k + 1).is_some_and(|(_, u)| name_of(u) == "s_and_b32" && ops(u).first() == Some(&a[0]) && ops(u).iter().skip(1).any(|x| x == "1"));
                    let cmp = all.get(k + 2).is_some_and(|(_, u)| name_of(u) == "s_cmp_eq_u32" && ops(u) == vec![a[0].clone(), "1".to_string()]);
                    if and && cmp {
                        bits.push((1 << (n - 24), *o));
                    }
                }
                if let [one] = bits[..] {
                    scalar_mask = Some(one);
                }
            }
            if scalar_mask.is_none() && word.is_some() && seen_word.is_empty() {
                scalar_mask = Some((0xff, 0));
            }
        }
        let picked: Vec<(u32, usize)> = literal_masks.iter().copied().filter(|m| m.0 & super::MASK_SGPR != 0).collect();
        if !picked.is_empty() {
            masks = picked;
        } else if let Some(m) = scalar_mask {
            masks = vec![m];
        } else if f.bottom.is_some() && !seen_word.is_empty() {
            // The word is read in a form not known here: not read.
            masks.clear();
        } else if !literal_masks.is_empty() {
            masks = literal_masks;
        } else if masks.is_empty() {
            masks.push((0xff, 0));
        }
        let cull = one(&culls).and_then(|c| match c.as_str() {
            "0" => Some(0),
            "1" => Some(super::CULL_BACK_FACING_TRIANGLES),
            "-1" => Some(super::CULL_FRONT_FACING_TRIANGLES),
            _ => None,
        });
        // The opaque bit compared for being set (`v_cmp_eq_u32 m, 1, bit`, the lanes it holds in go on
        // to the triangle's compares): a candidate that is not opaque is passed over, CULL_NON_OPAQUE.
        let only_opaque = blocks.iter().any(|&b| {
            text(b).iter().any(|(_, t)| {
                let a = ops(t);
                name_of(t) == "v_cmp_eq_u32" && a.len() == 3 && a[1] == "1" && bit_regs.contains(&a[2])
            })
        });
        let opacity = one(&opq).map(|z| match z.as_str() {
            "8" => super::FORCE_NON_OPAQUE,
            "4" => super::FORCE_OPAQUE,
            _ if tests == 0 && only_opaque => super::CULL_NON_OPAQUE,
            _ if tests == 0 => super::FORCE_OPAQUE,
            _ => 0,
        });
        let mut flags = cull.zip(opacity).map(|(c, o)| c | o | if first.is_empty() { 0 } else { super::ACCEPT_FIRST_HIT_AND_END_SEARCH });
        // Flags per lane: the walk takes its cull from bits 4-5 of a register it does not write
        // (`v_bfe_i32 d, R, 4, 2`: 0, 1 or -1, D3D's cull flags as they lie), made before the walk as
        // `v_or_b32 R, lit(K), x`: K the flags every lane has, R the lane's.
        let mut lane_flags = None;
        for &b in &blocks {
            for (_, t) in text(b) {
                let a = ops(&t);
                if name_of(&t) == "v_bfe_i32" && a.len() == 4 && a[2] == "4" && a[3] == "2" {
                    lane_flags = a[1].strip_prefix('v').and_then(|n| n.parse::<u8>().ok());
                }
            }
        }
        if let Some(r) = lane_flags {
            let reg = format!("v{r}");
            let written = blocks.iter().any(|&b| p.blocks[b].insts.iter().any(|i| i.write(Reg::V(r)).is_some()));
            let mut made: Option<(usize, u32)> = None;
            for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| !f.walk[*b]) {
                if block.offset >= f.entry {
                    continue;
                }
                for (o, t) in text(b) {
                    let a = ops(&t);
                    if name_of(&t) == "v_or_b32" && a.len() == 3 && a[0] == reg {
                        let k = a[1..].iter().find_map(|x| x.strip_prefix("lit(0x").and_then(|h| u32::from_str_radix(h.trim_end_matches(')'), 16).ok()));
                        if let Some(k) = k && made.is_none_or(|m| o > m.0) {
                            // The other operand a select of two numbers: the bits both carry are
                            // every lane's too.
                            let x = a[1..].iter().find(|x| x.starts_with('v'));
                            let both = x.and_then(|x| {
                                text(b).into_iter().filter(|(o2, _)| *o2 < o).map(|(_, t)| (name_of(&t), ops(&t))).filter(|(n, b)| n == "v_cndmask_b32" && b.len() == 4 && b[0] == *x).last()
                            }).and_then(|(_, b)| {
                                let num = |x: &String| x.strip_prefix("lit(0x").and_then(|h| u32::from_str_radix(h.trim_end_matches(')'), 16).ok()).or_else(|| x.parse::<u32>().ok());
                                Some(num(&b[1])? & num(&b[2])?)
                            });
                            made = Some((o, k | both.unwrap_or(0)));
                        }
                    }
                }
            }
            match made {
                Some((_, k)) if !written => flags = Some(k),
                _ => {
                    lane_flags = None;
                }
            }
        }
        let mut ms: Vec<u32> = masks.iter().map(|m| m.0).collect();
        ms.sort_unstable();
        ms.dedup();
        let mask = (ms.len() == 1).then(|| ms[0]);
        let tmin = one(&tmins).and_then(|t| match t.as_str() {
            "0" => Some(None),
            r => r.strip_prefix('v').and_then(|n| n.parse::<u8>().ok()).map(|n| Some((n, tmins[0].1))),
        });
        let masks_note = if seen_word.is_empty() { String::new() } else { format!(" (instance +48 read by {seen_word:?})") };
        let seen = format!("masks {masks:x?}{masks_note} culls {culls:x?} opacity {opq:x?} opaque tests {tests} first-hit {first:x?} t min {tmins:x?}");
        Query { flags, mask, tmin, lane_flags, seen }
    }

    /// A site's commit as the walk's code shows it (the 64-bit form): the candidate body, where it has
    /// one, and the registers a commit copies the candidate into, each with what it then holds.
    ///
    /// The forms: the block that takes a triangle (the t block: `v_rcp_f32 r, den`, the candidate's t
    /// `v_mul_legacy_f32 t, r, x`, its compares with t min and t max) either commits there
    /// (`v_cndmask_b32 c, s, c, rejected`: the committed register `c` takes `s`), or goes on to a set-up
    /// block that works out the candidate's barycentrics (`v_mul_legacy_f32 d, r, x`, twice: J, then
    /// I), its hit kind (`v_mov_b32 k, 0xfe`, 0xff by the sign), copies its triangle and instance
    /// pointers, and tests the opaque bit (`v_and_or_b32 d, x, 1, y`, `v_cmpx_ne_u32 exec, 1, d`, a
    /// branch): the body starts after that branch (C) and ends at the test of its decision
    /// (`v_cmp_eq_u32 vcc, -1, decision`: J), after which each `v_cndmask_b32 s, c, s, vcc` keeps the
    /// candidate's `s` for the committed `c`.
    #[derive(Debug, Default)]
    pub(super) struct Committed {
        pub body: Option<(usize, usize, u8)>,
        /// (register, meaning) of the committed registers.
        pub outputs: Vec<(u8, super::Meaning)>,
        /// (register, meaning) of what the body is given.
        pub candidates: Vec<(u8, super::Meaning)>,
        /// Registers the body shifts right by 3 (a node pointer made a record's index).
        pub shifted: Vec<u8>,
        /// (SGPR, meaning) of the scalar registers the body is given ([`super::Body::scalars`]: the
        /// 32-bit form keeps the candidate's instance in scalars).
        pub scalars: Vec<(u8, super::Meaning)>,
        /// The body commits where its decision is not 0xfe (the short form: the hit kind decides), not
        /// where it is all ones.
        pub ne: bool,
        pub seen: String,
    }

    fn committed(p: &Program, f: &Found) -> Committed {
        let ops = |t: &str| -> Vec<String> { t.split_once(' ').map_or_else(Vec::new, |(_, o)| o.split(", ").map(|x| x.split(' ').next().unwrap_or("").to_string()).collect()) };
        let name_of = |t: &str| t.split(' ').next().unwrap_or("").to_string();
        let vreg = |x: &str| x.strip_prefix('v').and_then(|n| n.parse::<u8>().ok());
        let mut all: Vec<(usize, usize, String)> = Vec::new();
        for b in (0..p.blocks.len()).filter(|&b| f.walk[b]) {
            for inst in &p.blocks[b].insts {
                all.push((inst.machine.offset, p.blocks[b].offset, inst.machine.text(p.wave64)));
            }
        }
        all.sort();
        all.dedup();
        let tmax = format!("v{}", f.ray[0]);
        let mut out = Committed::default();
        // The t block: the block of the compare with t max; r and t from it.
        let Some(tb) = all.iter().find_map(|(_, b, t)| {
            let (n, a) = (name_of(t), ops(t));
            (n.starts_with("v_cmp") && n.ends_with("_f32") && a.len() == 3 && (a[1] == tmax || a[2] == tmax)).then_some(*b)
        }) else {
            out.seen = "no compare with t max".into();
            return out;
        };
        let in_block = |b: usize| all.iter().filter(move |x| x.1 == b);
        let rcp = in_block(tb).find_map(|(_, _, t)| (name_of(t) == "v_rcp_f32").then(|| ops(t)[0].clone()));
        let t_reg = in_block(tb).find_map(|(_, _, t)| {
            let (n, a) = (name_of(t), ops(t));
            (n.starts_with("v_cmp") && n.ends_with("_f32") && a.len() == 3 && (a[1] == tmax || a[2] == tmax)).then(|| if a[1] == tmax { a[2].clone() } else { a[1].clone() })
        });
        let (Some(rcp), Some(t_reg)) = (rcp, t_reg) else {
            out.seen = "no reciprocal or no t in the t block".into();
            return out;
        };
        // The opaque test and the set-up block it ends.
        let mut bit_regs: Vec<String> = Vec::new();
        let mut setup: Option<(usize, usize)> = None;
        for (k, (o, b, t)) in all.iter().enumerate() {
            let (n, a) = (name_of(t), ops(t));
            if n == "v_and_or_b32" && a.len() == 4 && a[2] == "1" {
                bit_regs.push(a[0].clone());
            }
            if n == "v_cmpx_ne_u32" && a.len() == 3 && a[1] == "1" && bit_regs.contains(&a[2])
                && let Some((bo, _, bt)) = all.get(k + 1)
                && bt.starts_with("s_cbranch_execz")
            {
                let _ = o;
                // The body starts at the block the branch falls into (its first instruction may be a
                // no-op the program's blocks leave out: the block's own offset).
                let fall = (0..p.blocks.len()).filter(|&n| f.walk[n] && p.blocks[n].offset > *bo).map(|n| p.blocks[n].offset).min().unwrap_or(*bo + 4);
                setup = Some((*b, fall));
                break;
            }
        }
        let pairs_after = |from: usize, own: bool| -> Vec<(u8, String)> {
            // own: `v_cndmask_b32 c, s, c, m` (the committed register takes s); else `v_cndmask_b32 s, c, s, m`.
            let mut pairs = Vec::new();
            for (_, _, t) in all.iter().filter(|x| x.0 > from) {
                let (n, a) = (name_of(t), ops(t));
                // (after a body the candidate's instance may be a scalar: the 32-bit form)
                let reg = |x: &String| x.starts_with('v') || (x.starts_with('s') && x[1..].chars().all(|c| c.is_ascii_digit()));
                let select = n == "v_cndmask_b32" && a.len() == 4 && a[1].starts_with('v') && reg(&a[2]) && (!own || a[0] == a[2] || a[0] == a[1]);
                if !select {
                    // (a select between constants among them is no pair, and does not end them)
                    if n == "v_cndmask_b32" || (pairs.is_empty() && (n.starts_with("v_cmp") || n.starts_with("s_"))) {
                        continue;
                    }
                    break;
                }
                // own: the committed register is the destination and takes the other source; else the
                // candidate's register is the destination and the committed one the other source.
                if own {
                    let other = if a[0] == a[2] { a[1].clone() } else { a[2].clone() };
                    if let Some(c) = vreg(&a[0]) {
                        pairs.push((c, other));
                    }
                } else if let Some(c) = vreg(&a[1]) {
                    // After a body: `v_cndmask_b32 d, committed, candidate, commits`.
                    pairs.push((c, a[2].clone()));
                }
            }
            pairs
        };
        // The short body: the opaque test narrows EXEC without a branch, the hit kind is worked out
        // (`v_cndmask_b32 k, 0xff, tmp, sign`), and the title's code that follows ends in
        // `v_cmp_eq_u32 s, 0xfe, k`: where the kind is 0xfe the committed registers stay. C is the
        // instruction after the kind's select; J the first select after the compare that takes the
        // candidate's t or a pointer the block copied; each select from J on is
        // `v_cndmask_b32 d, candidate, committed, s`.
        if setup.is_none() {
            let test = all.iter().enumerate().find(|(_, (_, _, t))| {
                let a = ops(t);
                name_of(t) == "v_cmpx_ne_u32" && a.len() == 3 && a[1] == "1" && bit_regs.contains(&a[2])
            });
            if let Some((k0, (_, sb, _))) = test {
                let block: Vec<&(usize, usize, String)> = all.iter().skip(k0).filter(|x| x.1 == *sb).collect();
                let kind_at = block.iter().position(|(_, _, t)| name_of(t) == "v_cndmask_b32" && ops(t).get(1).is_some_and(|x| x == "lit(0x000000ff)"));
                let decide = block.iter().position(|(_, _, t)| name_of(t) == "v_cmp_eq_u32" && ops(t).get(1).is_some_and(|x| x == "lit(0x000000fe)"));
                let copies: Vec<(String, String)> = all.iter().filter(|x| x.1 == *sb).filter_map(|(_, _, t)| { let a = ops(t); (name_of(t) == "v_mov_b32" && a.len() == 2 && a[1].starts_with('v')).then(|| (a[0].clone(), a[1].clone())) }).collect();
                if let (Some(ka), Some(da)) = (kind_at, decide)
                    && ka < da
                    && let Some(kind) = vreg(&ops(&block[ka].2)[0])
                    && ops(&block[da].2).get(2).and_then(|x| vreg(x)) == Some(kind)
                    && let Some(c_at) = block.get(ka + 1)
                {
                    let pointer = |x: &String| copies.iter().any(|(_, s)| s == x);
                    let j_at = block.iter().enumerate().skip(da + 1).find(|(_, (_, _, t))| {
                        let a = ops(t);
                        name_of(t) == "v_cndmask_b32" && a.len() == 4 && (a[1] == t_reg || pointer(&a[1]))
                    });
                    if let Some((jk, (j, _, _))) = j_at {
                        let mut first_pointer = true;
                        for (_, _, t) in block.iter().skip(jk) {
                            let a = ops(t);
                            if name_of(t) != "v_cndmask_b32" || a.len() != 4 {
                                break;
                            }
                            let Some(cm) = vreg(&a[2]) else { continue };
                            if a[1] == t_reg {
                                out.outputs.push((cm, Meaning::CommittedTOrEntry));
                            } else if pointer(&a[1]) {
                                let m = if first_pointer { Meaning::Hit } else { Meaning::Instance };
                                first_pointer = false;
                                out.outputs.push((cm, m));
                                if let Some(r) = vreg(&a[1]) {
                                    out.candidates.push((r, m));
                                }
                            }
                        }
                        out.candidates.push((kind, Meaning::HitKind));
                        if let Some(t) = vreg(&t_reg) {
                            out.candidates.push((t, Meaning::T));
                        }
                        out.body = Some((c_at.0, *j, kind));
                        out.ne = true;
                        // The 32-bit form of it: the instance's flags are in a scalar (`v_bfe_u32 w,
                        // sN, 1, 1`, the winding bit, between the opaque test and the kind's select),
                        // which a body is given as 0; so the body starts right after the opaque test
                        // and makes the kind itself, from the candidate's face (the reciprocal whose
                        // sign `v_cmp_lt_f32 vcc, 0, r` reads: `Meaning::Facing`) and that scalar.
                        let winding = block[1..=ka].iter().find_map(|(_, _, t)| {
                            let a = ops(t);
                            (name_of(t) == "v_bfe_u32" && a.len() == 4 && a[2] == "1" && a[3] == "1").then(|| a[1].strip_prefix('s').and_then(|n| n.parse::<u8>().ok())).flatten()
                        });
                        let face = block[1..=ka].iter().find_map(|(_, _, t)| {
                            let a = ops(t);
                            (name_of(t) == "v_cmp_lt_f32" && a.len() == 3 && a[1] == "0").then(|| vreg(&a[2])).flatten()
                        });
                        // (so in every walk of the 32-bit form; where the flags are in a VGPR there, the
                        // lanes name it and it is a candidate read as 0)
                        if let (true, Some(face), Some(first)) = (f.bottom.is_some(), face, block.get(1)) {
                            out.body = Some((first.0, *j, kind));
                            out.candidates.retain(|c| c.1 != Meaning::HitKind);
                            out.candidates.push((face, Meaning::Facing));
                            out.scalars = winding.map(|sreg| (sreg, Meaning::Zero)).into_iter().collect();
                        }
                        out.seen = format!("short body; t {t_reg} kind v{kind} copies {copies:?}");
                        return out;
                    }
                }
            }
        }
        // The same body where the opaque test has another form (flags per lane: the opacity comes
        // from the lane's flags, and the set-up block ends in `s_and_saveexec` and a branch): found
        // from its end. J is `v_cmp_eq_u32 vcc, -1, decision` followed by selects on that mask; the
        // block after J's is where the lanes that skipped the body come back, and the set-up block
        // is the one before J that branches there on an empty EXEC and falls into the body (C).
        if setup.is_none() {
            let j_at = all.iter().enumerate().find(|(k, (_, b, t))| {
                let a = ops(t);
                name_of(t) == "v_cmp_eq_u32"
                    && a.len() == 3
                    && a[1] == "-1"
                    && all.get(k + 1).is_some_and(|(_, nb, nt)| nb == b && name_of(nt) == "v_cndmask_b32" && ops(nt).get(3) == Some(&a[0]))
                    // (one of the selects keeps the candidate's t for the committed t, which the walk
                    // holds in the t max register)
                    && all.iter().skip(k + 1).take_while(|x| x.1 == *b).any(|(_, _, st)| {
                        let sa = ops(st);
                        name_of(st) == "v_cndmask_b32" && sa.len() == 4 && sa[1] == tmax && sa[2] == t_reg
                    })
            });
            if let Some((_, (_, jb, _))) = j_at
                && let Some(jblock) = (0..p.blocks.len()).find(|&n| f.walk[n] && p.blocks[n].offset == *jb)
                && let [after] = p.blocks[jblock].exit.successors()[..]
            {
                let set_up = (0..p.blocks.len())
                    .filter(|&n| f.walk[n] && p.blocks[n].offset < *jb)
                    .filter(|&n| {
                        let next = p.blocks[n].exit.successors();
                        next.len() == 2 && next.contains(&after) && p.blocks[n].insts.last().is_some_and(|i| i.name() == "s_cbranch_execz")
                    })
                    .max_by_key(|&n| p.blocks[n].offset);
                if let Some(n) = set_up
                    && let Some(&fall) = p.blocks[n].exit.successors().iter().find(|&&x| x != after)
                {
                    setup = Some((p.blocks[n].offset, p.blocks[fall].offset));
                }
            }
        }
        match setup {
            None => {
                // No body: the commit is in the t block, after the compare with t max.
                let from = in_block(tb).filter(|(_, _, t)| t.contains(&tmax) && t.starts_with("v_cmp")).map(|x| x.0).max().unwrap_or(0);
                for (c, src) in pairs_after(from, true) {
                    // (the instance from a scalar: the 32-bit form)
                    let m = if src == t_reg { Meaning::CommittedTOrEntry } else if src.starts_with('s') { Meaning::Instance } else { Meaning::Hit };
                    out.outputs.push((c, m));
                }
                // Or the lanes that take the triangle are left alone in EXEC (`s_and_saveexec` after
                // the compares) and the committed registers are written outright: the hit kind
                // (`v_mov_b32 k, 0xfe`, 0xff by the sign, XORed with the instance's winding bit), the
                // barycentrics (products with the reciprocal: the higher numerator is J's), the
                // triangle's pointer and then the instance's (copies), and t (a copy of the
                // candidate's t). A later write of a register is what it holds.
                if out.outputs.is_empty() {
                    let narrowed = in_block(tb).filter(|(o, _, t)| *o > from && name_of(t).starts_with("s_and_saveexec")).map(|x| x.0).min();
                    if let Some(start) = narrowed {
                        let mut means: Vec<(u8, Meaning)> = Vec::new();
                        let set = |r: u8, m: Meaning, means: &mut Vec<(u8, Meaning)>| {
                            means.retain(|x| x.0 != r);
                            means.push((r, m));
                        };
                        let mut bary: Vec<(u8, u8)> = Vec::new();
                        let mut pointers = 0;
                        for (_, _, t) in in_block(tb).filter(|x| x.0 > start) {
                            let (n, a) = (name_of(t), ops(t));
                            let Some(d) = a.first().and_then(|x| vreg(x)) else { continue };
                            match n.as_str() {
                                "v_mov_b32" if a.len() == 2 && a[1] == "lit(0x000000fe)" => set(d, Meaning::HitKind, &mut means),
                                "v_mov_b32" if a.len() == 2 && a[1] == t_reg => set(d, Meaning::CommittedTOrEntry, &mut means),
                                // (the instance from a scalar: the top level walked by the wave together)
                                "v_mov_b32" if a.len() == 2 && a[1].starts_with('s') && a[1][1..].chars().all(|c| c.is_ascii_digit()) => set(d, Meaning::Instance, &mut means),
                                "v_mov_b32" if a.len() == 2 && a[1].starts_with('v') => {
                                    set(d, if pointers == 0 { Meaning::Hit } else { Meaning::Instance }, &mut means);
                                    pointers += 1;
                                }
                                "v_xor_b32" if a.len() == 3 && a[1..].iter().filter_map(|x| vreg(x)).any(|r| means.iter().any(|m| m.0 == r && m.1 == Meaning::HitKind)) => {
                                    set(d, Meaning::HitKind, &mut means);
                                }
                                "v_mul_legacy_f32" | "v_mul_f32" if a.len() == 3 && (a[1] == rcp || a[2] == rcp) => {
                                    if let Some(num) = vreg(if a[1] == rcp { &a[2] } else { &a[1] }) {
                                        bary.push((d, num));
                                    }
                                }
                                // (the kind's own select keeps it the kind; any other write ends what the
                                // register held)
                                "v_cndmask_b32" if means.iter().any(|m| m.0 == d && m.1 == Meaning::HitKind) => {}
                                _ => means.retain(|x| x.0 != d),
                            }
                        }
                        if let [x, y] = bary[..] {
                            let (i, j) = if x.1 < y.1 { (x.0, y.0) } else { (y.0, x.0) };
                            set(i, Meaning::BaryI, &mut means);
                            set(j, Meaning::BaryJ, &mut means);
                        }
                        // (the kind's working register is no output unless it is still the kind: a
                        // register XORed from it is)
                        let kinds: Vec<u8> = means.iter().filter(|m| m.1 == Meaning::HitKind).map(|m| m.0).collect();
                        if kinds.len() > 1 {
                            let keep = *kinds.last().expect("two");
                            means.retain(|m| m.1 != Meaning::HitKind || m.0 == keep);
                        }
                        if means.iter().any(|m| m.1 == Meaning::Hit) {
                            out.outputs = means;
                        }
                    }
                }
                out.seen = format!("no body; t {t_reg} r {rcp}");
            }
            Some((sb, branch)) => {
                let c = branch;
                let mut bary: Vec<String> = Vec::new();
                // (each product's numerator: the triangle test leaves t, the denominator, I and J in four
                // registers in a row, so of the two numerators the higher register is J's)
                let mut bary_from: Vec<Option<u8>> = Vec::new();
                let mut kind: Option<String> = None;
                let mut copies: Vec<(String, String)> = Vec::new();
                for (_, _, t) in in_block(sb) {
                    let (n, a) = (name_of(t), ops(t));
                    // (a register written again holds what it was written last: the block uses its
                    // working registers more than once)
                    if matches!(n.as_str(), "v_mul_legacy_f32" | "v_mul_f32") && a.len() == 3 && (a[1] == rcp || a[2] == rcp) {
                        if kind.as_ref() == Some(&a[0]) {
                            kind = None;
                        }
                        bary.push(a[0].clone());
                        bary_from.push(vreg(if a[1] == rcp { &a[2] } else { &a[1] }));
                    }
                    if n == "v_mov_b32" && a.len() == 2 && a[1] == "lit(0x000000fe)" {
                        if let Some(at) = bary.iter().position(|b| *b == a[0]) {
                            bary.remove(at);
                            bary_from.remove(at);
                        }
                        kind = Some(a[0].clone());
                    }
                    // (the kind goes on through its select by the sign, 0xff for a back face, and
                    // through the XOR with the instance's winding bit, each into a register of its own
                    // or the same)
                    if let Some(k) = kind.clone() {
                        let select = n == "v_cndmask_b32" && a.len() == 4 && a[1] == "lit(0x000000ff)" && a[2] == k;
                        let wound = n == "v_xor_b32" && a.len() == 3 && (a[1] == k || a[2] == k);
                        if select || wound {
                            kind = Some(a[0].clone());
                        }
                    }
                    if n == "v_mov_b32" && a.len() == 2 && a[1].starts_with('v') {
                        copies.push((a[0].clone(), a[1].clone()));
                    }
                }
                if let (Some(Some(first)), Some(Some(second))) = (bary_from.first(), bary_from.get(1))
                    && bary.len() == 2
                    && first < second
                {
                    // (`bary` is J, then I)
                    bary.swap(0, 1);
                }
                // J: the first test of a register against all ones after C that selects follow.
                let tests = |strict: bool| {
                    all.iter().enumerate().find_map(|(k, (o, b, t))| {
                        let a = ops(t);
                        (*o > c
                            && name_of(t) == "v_cmp_eq_u32"
                            && a.len() == 3
                            && a[1] == "-1"
                            && all.get(k + 1).is_some_and(|x| x.2.starts_with("v_cndmask_b32"))
                            // (strict: one of its selects keeps the candidate's t for the committed t;
                            // a body with a loop of its own has such tests before its last)
                            && (!strict
                                || all.iter().skip(k + 1).take_while(|x| x.1 == *b).any(|(_, _, st)| {
                                    let sa = ops(st);
                                    name_of(st) == "v_cndmask_b32" && sa.len() == 4 && sa[1] == tmax && sa[2] == t_reg
                                })))
                        .then(|| (*o, a[2].clone()))
                    })
                };
                let j = tests(true).or_else(|| tests(false));
                let Some((j, decision)) = j else {
                    out.seen = format!("a body from {c:#x} without its decision test");
                    return out;
                };
                let selects = pairs_after(j, false);
                // A candidate's value may reach its select through a copy made in the set-up block:
                // each select's source as the register the walk made it in.
                let origin = |r: &str| -> String { copies.iter().find(|(d, _)| d == r).map_or_else(|| r.to_string(), |(_, s)| s.clone()) };
                let known = |r: &String| *r == t_reg || bary.contains(r) || kind.as_ref() == Some(r);
                // The pointers, in the order the set-up block copies them: the triangle's, then the
                // instance's.
                let mut pointers: Vec<String> = Vec::new();
                for (_, src) in &copies {
                    if !known(src) && selects.iter().any(|(_, s)| origin(s) == *src || s == src) && !pointers.contains(src) {
                        pointers.push(src.clone());
                    }
                }
                for (cm, src) in selects {
                    let src = if known(&src) { src } else { origin(&src) };
                    // The candidate's instance held in a scalar (the whole wave at one instance).
                    if let Some(sreg) = src.strip_prefix('s').and_then(|n| n.parse::<u8>().ok()) {
                        out.outputs.push((cm, Meaning::Instance));
                        if !out.scalars.iter().any(|c| c.0 == sreg) {
                            out.scalars.push((sreg, Meaning::Instance));
                        }
                        continue;
                    }
                    let m = if src == t_reg {
                        Some(Meaning::CommittedTOrEntry)
                    } else if bary.first() == Some(&src) {
                        Some(Meaning::BaryJ)
                    } else if bary.get(1) == Some(&src) {
                        Some(Meaning::BaryI)
                    } else if kind.as_ref() == Some(&src) {
                        Some(Meaning::HitKind)
                    } else {
                        match pointers.iter().position(|p| *p == src) {
                            Some(0) | None => Some(Meaning::Hit),
                            Some(_) => Some(Meaning::Instance),
                        }
                    };
                    if let Some(m) = m {
                        out.outputs.push((cm, m));
                        if matches!(m, Meaning::Hit | Meaning::Instance)
                            && let Some(r) = vreg(&src)
                            && !out.candidates.iter().any(|c| c.0 == r)
                        {
                            out.candidates.push((r, m));
                        }
                    }
                }
                // The candidate's barycentrics as the set-up block makes them (J, then I).
                for (k, m) in [(0, Meaning::BaryJ), (1, Meaning::BaryI)] {
                    if let Some(r) = bary.get(k).and_then(|b| vreg(b))
                        && !out.candidates.iter().any(|c| c.0 == r)
                    {
                        out.candidates.push((r, m));
                    }
                }
                // What the body may be given, by register (which of them it reads: the checker's lanes).
                if let Some(k) = kind.as_ref().and_then(|k| vreg(k))
                    && !out.candidates.iter().any(|c| c.0 == k)
                {
                    out.candidates.push((k, Meaning::HitKind));
                }
                // The registers some instruction from C up to J shifts right by 3: a node pointer made
                // an index of its 64-byte record (the instance's, where the body reads its fields).
                for (o, _, t) in &all {
                    let a = ops(t);
                    if *o >= c && *o < j && name_of(t) == "v_lshrrev_b32" && a.len() == 3 && a[1] == "3"
                        && let Some(r) = vreg(&a[2])
                    {
                        out.shifted.push(r);
                    }
                }
                if let Some(t) = vreg(&t_reg)
                    && !out.candidates.iter().any(|c| c.0 == t)
                {
                    out.candidates.push((t, Meaning::T));
                }
                // The other scalars the body is given: SGPRs the walk outside the body writes and the
                // body reads only in scalar address arithmetic without writing them (the candidate
                // instance's node offset, `Meaning::Offset`).
                let in_body = |o: usize| o >= c && o <= j;
                let mut offsets: Vec<u8> = Vec::new();
                for b in (0..p.blocks.len()).filter(|&b| f.walk[b]) {
                    for inst in p.blocks[b].insts.iter().filter(|i| in_body(i.machine.offset)) {
                        for &(r, _) in &inst.reads {
                            if let Reg::S(n) = r
                                && n < crate::ir::VCC
                                && !offsets.contains(&n)
                            {
                                offsets.push(n);
                            }
                        }
                    }
                }
                let walk_insts = || (0..p.blocks.len()).filter(|&b| f.walk[b]).flat_map(|b| p.blocks[b].insts.iter());
                offsets.retain(|&n| {
                    let r = Reg::S(n);
                    let made_outside = walk_insts().any(|i| !in_body(i.machine.offset) && i.write(r).is_some());
                    let written_inside = walk_insts().any(|i| in_body(i.machine.offset) && i.write(r).is_some());
                    let arithmetic = walk_insts()
                        .filter(|i| in_body(i.machine.offset) && i.read(r).is_some())
                        .all(|i| matches!(i.name(), "s_add_u32" | "s_addc_u32" | "s_add_i32" | "s_or_b32" | "s_and_b32" | "s_mov_b32"));
                    made_outside && !written_inside && arithmetic && !out.scalars.iter().any(|c| c.0 == n)
                });
                offsets.sort_unstable();
                out.scalars.extend(offsets.into_iter().map(|n| (n, Meaning::Offset)));
                out.scalars.sort_by_key(|c| (c.1 == Meaning::Instance, c.0));
                out.body = vreg(&decision).map(|d| (c, j, d));
                out.seen = format!("t {t_reg} r {rcp} bary {bary:?} kind {kind:?} copies {copies:?} scalars {:?}", out.scalars);
            }
        }
        out
    }

    /// The field of a load of the console's structure, from the offset OR'd (or added) into its
    /// address and whether the address is made from a base loaded before (the triangle's data is
    /// reached through the instance's base): straight from the instance's pointer +48 the instance ID,
    /// +52 the contribution, +56 or +60 a base for further loads, +112 the instance's index; from a
    /// base +48 the geometry, and with no constant (+52 or +56 by the pointer's kind) the primitive.
    fn field_of(offset: Option<u32>, based: bool) -> Option<super::Field> {
        use super::Field;
        match (offset, based) {
            (Some(48), false) => Some(Field::InstanceId),
            (Some(52), false) => Some(Field::Contribution),
            (Some(56 | 60), false) => Some(Field::Base),
            // (+112 cannot be OR'd into a record's address: it is added from a scalar the program set)
            (Some(112) | None, false) => Some(Field::InstanceIndex),
            (Some(48), true) => Some(Field::Geometry),
            (None | Some(52 | 56), true) => Some(Field::Primitive),
            _ => None,
        }
    }

    /// The constant a load's address was given last, and the value it was given to: the load is
    /// `global_load_dword d, v[a:b], ..`, and the write of `va` before it in its block is
    /// `v_or_b32 va, K, x` (or an add of K): K and x's value.
    fn address_offset(p: &Program, b: usize, i: usize) -> (Option<u32>, Option<super::Value>) {
        let text = p.blocks[b].insts[i].machine.text(p.wave64);
        let Some(addr) = text.split_once(", v[").and_then(|x| x.1.split(':').next()) else { return (None, None) };
        let reg = format!("v{addr}");
        for inst in p.blocks[b].insts[..i].iter().rev() {
            let t = inst.machine.text(p.wave64);
            let Some((name, rest)) = t.split_once(' ') else { continue };
            let a: Vec<&str> = rest.split(", ").map(|x| x.split(' ').next().unwrap_or("")).collect();
            if a.first().copied() != Some(reg.as_str()) {
                continue;
            }
            let number = |x: &&str| x.parse::<u32>().ok().or_else(|| x.strip_prefix("lit(0x").and_then(|h| h.strip_suffix(')')).and_then(|h| u32::from_str_radix(h, 16).ok()));
            let source = a.iter().skip(1).filter_map(|x| x.strip_prefix('v').and_then(|n| n.parse::<u8>().ok())).find_map(|n| inst.read(Reg::V(n)));
            return match name {
                "v_or_b32" | "v_add_nc_u32" => (a.iter().skip(1).find_map(number), source),
                "v_add_co_u32" => (a.iter().skip(2).find_map(number), None),
                // The address made in scalars (the 32-bit form's candidate instance: `s_or_b32 s, base,
                // K`, then `v_mov_b32 va, s`): K and the base's value.
                "v_mov_b32" if a.get(1).is_some_and(|x| x.starts_with('s')) => {
                    let Some(sreg) = a[1].strip_prefix('s').and_then(|n| n.parse::<u8>().ok()) else { return (None, None) };
                    let at = inst.machine.offset;
                    for made in p.blocks[b].insts.iter().rev().filter(|m| m.machine.offset < at) {
                        if made.write(Reg::S(sreg)).is_none() {
                            continue;
                        }
                        let mt = made.machine.text(p.wave64);
                        let Some((mname, mrest)) = mt.split_once(' ') else { break };
                        let ma: Vec<&str> = mrest.split(", ").map(|x| x.split(' ').next().unwrap_or("")).collect();
                        if !matches!(mname, "s_or_b32" | "s_add_u32" | "s_add_i32") {
                            break;
                        }
                        let base = ma.iter().skip(1).filter_map(|x| x.strip_prefix('s').and_then(|n| n.parse::<u8>().ok())).find_map(|n| made.read(Reg::S(n)));
                        return (ma.iter().skip(1).find_map(number), base);
                    }
                    (None, None)
                }
                _ => (None, None),
            };
        }
        (None, None)
    }

    /// A load's field: whether its address is made from a base is asked of the value the constant
    /// was OR'd to where there is one (the address's high half may carry a base the low half does
    /// not), else of the load's own operands.
    fn field_at(p: &Program, b: usize, i: usize, tri: &HashSet<super::Value>) -> Option<super::Field> {
        let (offset, source) = address_offset(p, b, i);
        let inst = &p.blocks[b].insts[i];
        let based = source.map_or_else(|| super::reads_any(p, inst, tri), |v| tri.contains(&v));
        match (inst.name(), offset, based) {
            // Four dwords from the instance's +0, +16 or +32: its object-to-world matrix, by element.
            ("global_load_dwordx4", None | Some(0 | 16 | 32), false) => Some(super::Field::ObjectToWorld((offset.unwrap_or(0) / 4) as u8)),
            // Three dwords from the triangle's node: a corner (numbered by the caller: 0, 3, 6 in the
            // loads' order).
            ("global_load_dwordx3", _, true) => Some(super::Field::TriangleVertex(u8::MAX)),
            // +60 from a base: of the triangle's node (the base with the node's offset added) the
            // corners' order; of the bottom structure's header (the base alone, shifted) the scale.
            ("global_load_dword", Some(60), true) => {
                let made_by_add = source.is_some_and(|v| {
                    p.blocks.iter().flat_map(|bl| bl.insts.iter()).any(|x| x.writes.iter().any(|w| w.1 == v) && x.name().starts_with("v_add"))
                });
                Some(if made_by_add { super::Field::TriangleOrder } else { super::Field::Scale })
            }
            ("global_load_dword", ..) => field_of(offset, based),
            _ => None,
        }
    }

    /// A site's field loads: (after X, in the body), each with its field where the address shows it,
    /// and for the loads after X the other sites whose pointers also reach them (a pair).
    type Loads = (Vec<(usize, Option<super::Field>)>, Vec<(usize, Option<super::Field>)>);

    fn field_loads(p: &Program, found: &[Found], sites: &[super::Site]) -> Vec<Loads> {
        let in_walk: Vec<bool> = (0..p.blocks.len()).map(|b| found.iter().any(|f| f.walk[b])).collect();
        let order = crate::ir::reverse_postorder(&p.blocks);
        let mut all = Vec::new();
        for (k, site) in sites.iter().enumerate() {
            let w = &found[k].walk;
            let range = site.body.as_ref().and_then(|b| super::body_range(site, b, p, w).ok());
            let regs = |list: &[(u8, Meaning)], m: Meaning| -> Vec<super::Reg> { list.iter().filter(|o| o.1 == m).map(|o| super::Reg::V(o.0)).collect() };
            // After X: what is worked out, outside the walks, from the committed pointers and from the
            // bases loaded through them.
            let mut unknown: Vec<String> = Vec::new();
            let mut tri: HashSet<super::Value> = HashSet::default();
            let mut any = super::walk_values(p, w, range.as_ref(), &regs(site.outputs, Meaning::Instance));
            any.extend(super::walk_values(p, w, range.as_ref(), &regs(site.outputs, Meaning::Hit)));
            let mut after: Vec<(usize, Option<super::Field>)> = Vec::new();
            let mut after_at: Vec<(usize, usize)> = Vec::new();
            loop {
                while order.iter().filter(|&&b| !in_walk[b]).fold(false, |c, &b| follow(&p.blocks[b], &mut tri) | follow(&p.blocks[b], &mut any) | c) {}
                let mut grew = false;
                for &b in order.iter().filter(|&&b| !in_walk[b]) {
                    for (i, inst) in p.blocks[b].insts.iter().enumerate() {
                        if !inst.name().starts_with("global_load_dword") || after.iter().any(|l| l.0 == inst.machine.offset) || !super::reads_any(p, inst, &any) {
                            continue;
                        }
                        let field = field_at(p, b, i, &tri);
                        after.push((inst.machine.offset, field));
                        after_at.push((b, i));
                        if field == Some(super::Field::Base) {
                            // What is made from a base is the triangle's data (`tri`: from a base).
                            grew |= inst.writes.iter().fold(false, |c, w| any.insert(w.1) | tri.insert(w.1) | c);
                        }
                    }
                }
                if !grew {
                    break;
                }
            }
            // Each load's field once every base is known (a load met before its base was followed is
            // read again).
            while order.iter().filter(|&&b| !in_walk[b]).fold(false, |c, &b| follow(&p.blocks[b], &mut tri) | c) {}
            for (l, &(b, i)) in after.iter_mut().zip(&after_at) {
                // (a +60 taken for the instance's base before its own base was followed: the
                // triangle's corner order, or the structure's scale)
                if l.1 == Some(super::Field::Base)
                    && let Some(f @ (super::Field::TriangleOrder | super::Field::Scale)) = field_at(p, b, i, &tri)
                {
                    l.1 = Some(f);
                }
                if l.1 != Some(super::Field::Base) {
                    l.1 = field_at(p, b, i, &tri);
                    if l.1.is_none() {
                        unknown.push(format!("{:#x}: {}", l.0, address_text(p, b, i)));
                    }
                }
            }
            after.sort_by_key(|l| l.0);
            // The corners, by the loads' order: elements 0, 3 and 6 (and again for each further set).
            let mut corner = 0u8;
            for l in after.iter_mut() {
                if matches!(l.1, Some(super::Field::TriangleVertex(_))) {
                    l.1 = Some(super::Field::TriangleVertex(3 * (corner % 3)));
                    corner += 1;
                }
            }
            // In the body: from the candidate pointers, over the body's instructions.
            let mut inside: Vec<(usize, Option<super::Field>)> = Vec::new();
            if let (Some(body), Some(range)) = (&site.body, &range) {
                let mut inside_at: Vec<(usize, usize)> = Vec::new();
                let mut tri: HashSet<super::Value> = HashSet::default();
                let mut any = super::walk_values(p, w, Some(range), &regs(body.candidates, Meaning::Instance));
                any.extend(super::walk_values(p, w, Some(range), &regs(body.candidates, Meaning::Hit)));
                // (the 32-bit form: the candidate's instance and its node offset in scalars)
                let scalars: Vec<super::Reg> = body.scalars.iter().filter(|c| matches!(c.1, Meaning::Instance | Meaning::Offset)).map(|c| super::Reg::S(c.0)).collect();
                any.extend(super::walk_values(p, w, Some(range), &scalars));
                loop {
                    while order.iter().filter(|&&b| range.blocks[b]).fold(false, |c, &b| follow(&p.blocks[b], &mut tri) | follow(&p.blocks[b], &mut any) | c) {}
                    let mut grew = false;
                    for &b in order.iter().filter(|&&b| range.blocks[b]) {
                        for (i, inst) in p.blocks[b].insts.iter().enumerate() {
                            if !range.contains(b, i) || inst.name() != "global_load_dword" || inside.iter().any(|l| l.0 == inst.machine.offset) || !super::reads_any(p, inst, &any) {
                                continue;
                            }
                            let field = field_at(p, b, i, &tri);
                            inside.push((inst.machine.offset, field));
                            inside_at.push((b, i));
                            if field == Some(super::Field::Base) {
                                grew |= inst.writes.iter().fold(false, |c, w| any.insert(w.1) | tri.insert(w.1) | c);
                            }
                        }
                    }
                    if !grew {
                        break;
                    }
                }
                while order.iter().filter(|&&b| range.blocks[b]).fold(false, |c, &b| follow(&p.blocks[b], &mut tri) | c) {}
                for (l, &(b, i)) in inside.iter_mut().zip(&inside_at) {
                    if l.1 != Some(super::Field::Base) {
                        l.1 = field_at(p, b, i, &tri);
                        if l.1.is_none() {
                            unknown.push(format!("{:#x}: {}", l.0, address_text(p, b, i)));
                        }
                    }
                }
                inside.sort_by_key(|l| l.0);
            }
            if !unknown.is_empty() {
                eprintln!("RT-DERIVE-FIELD site {k}: {unknown:?}");
            }
            all.push((after, inside));
        }
        all
    }

    /// The instruction that last wrote a load's address register in its block, as text.
    fn address_text(p: &Program, b: usize, i: usize) -> String {
        let text = p.blocks[b].insts[i].machine.text(p.wave64);
        let Some(addr) = text.split_once(", v[").and_then(|x| x.1.split(':').next()) else { return text };
        let reg = format!("v{addr},");
        p.blocks[b].insts[..i].iter().rev().map(|x| x.machine.text(p.wave64)).find(|t| t.split(' ').nth(1) == Some(reg.as_str())).unwrap_or_else(|| format!("no write of v{addr} in the block before {text}"))
    }

    /// Pairs: two sites whose committed pointers reach the same loads after both (one block reads
    /// either's hit). The loads stay with the first; the second lists none.
    fn pairs(loads: &mut [Loads], found: &[Found], pointers: &[Vec<u8>], bodies: &[bool], apart: &dyn Fn(usize, usize) -> bool) -> Vec<Vec<usize>> {
        // A group: sites that leave a committed pointer in the same register and after whose X
        // some of the same loads are reached (walks to one join: two, or the 32-bit shadow traces'
        // three); each names the others. A load stays with one of them (below).
        let n = loads.len();
        let mut of: Vec<usize> = (0..n).collect();
        for a in 0..n {
            for b in a + 1..n {
                let shared = loads[a].0.iter().any(|x| loads[b].0.iter().any(|y| y.0 == x.0));
                // (the same registers; or one of them, where neither walk is reached from the other's
                // X: two walks of which a lane runs one, each leaving its instance pointer in a
                // register of its own, and the code at the join reads the triangle's)
                let same = !pointers[a].is_empty() && pointers[a] == pointers[b];
                if shared && (same || (pointers[a].iter().any(|r| pointers[b].contains(r)) && apart(a, b))) {
                    let (x, y) = (of[a], of[b]);
                    of.iter_mut().filter(|g| **g == y).for_each(|g| *g = x);
                }
            }
        }
        let pair: Vec<Vec<usize>> = (0..n).map(|k| (0..n).filter(|&m| m != k && of[m] == of[k]).collect()).collect();
        // A load two unpaired sites' pointers reach is listed once, with the first of them; a load of
        // some site's body is that body's alone.
        let in_bodies: Vec<usize> = loads.iter().flat_map(|l| l.1.iter().map(|x| x.0)).collect();
        // Of several sites after whose X a load is reached, it is the one whose X is nearest before it.
        let holders: Vec<Vec<usize>> = loads.iter().map(|l| l.0.iter().map(|x| x.0).collect()).collect();
        for k in 0..loads.len() {
            loads[k].0.retain(|x| {
                if in_bodies.contains(&x.0) {
                    return false;
                }
                let near = |j: usize| (found[j].exit <= x.0, if found[j].exit <= x.0 { found[j].exit } else { 0 });
                let owner = (0..holders.len()).filter(|&j| holders[j].contains(&x.0)).max_by_key(|&j| (near(j), std::cmp::Reverse(j)));
                owner == Some(k)
            });
        }
        // A group with a walk that has no body: its query at E writes the committed fields, and the
        // loads after them all are listed with the group's first site (the others list none).
        for k in 0..n {
            let first = pair[k].iter().copied().chain([k]).min().unwrap_or(k);
            let without_body = pair[k].iter().copied().chain([k]).any(|m| !bodies[m]);
            // (likewise where they read the matrix or the corners: the table lists those with the first)
            let extended = loads[k].0.iter().any(|x| matches!(x.1, Some(super::Field::ObjectToWorld(_) | super::Field::TriangleVertex(_))));
            if first != k && (without_body || extended) && !pair[k].is_empty() {
                let moved = std::mem::take(&mut loads[k].0);
                loads[first].0.extend(moved);
                loads[first].0.sort_by_key(|x| x.0);
            }
        }
        pair
    }

    /// Stage 3, first part: the VGPRs the walk of site `k` writes whose value something outside the
    /// walk reads (the candidates for the table's outputs), and the dword loads outside the walks
    /// whose address is worked out from such a value (the candidates for its field loads).
    fn after(p: &Program, found: &[Found], k: usize) -> (Vec<u8>, Vec<usize>) {
        let w = &found[k].walk;
        let inside = |b: usize| found.iter().any(|f| f.walk[b]);
        let mut made: HashSet<super::Value> = HashSet::default();
        for b in (0..p.blocks.len()).filter(|&b| w[b]) {
            made.extend(p.blocks[b].phis.iter().map(|ph| ph.value));
            made.extend(p.blocks[b].insts.iter().flat_map(|i| i.writes.iter().map(|w| w.1)));
        }
        let mut regs: Vec<u8> = Vec::new();
        for b in (0..p.blocks.len()).filter(|&b| !w[b]) {
            for ph in &p.blocks[b].phis {
                if let Reg::V(v) = ph.reg
                    && ph.args.iter().any(|a| made.contains(a))
                {
                    regs.push(v);
                }
            }
            for inst in &p.blocks[b].insts {
                for (r, v) in &inst.reads {
                    if let Reg::V(n) = r
                        && made.contains(v)
                    {
                        regs.push(*n);
                    }
                }
            }
        }
        regs.sort_unstable();
        regs.dedup();
        // What is worked out from the walk's values outside the walks, and the loads through it.
        let order = crate::ir::reverse_postorder(&p.blocks);
        let mut from = made;
        while order.iter().filter(|&&b| !inside(b)).fold(false, |c, &b| follow(&p.blocks[b], &mut from) | c) {}
        let mut loads: Vec<usize> = Vec::new();
        for &b in order.iter().filter(|&&b| !inside(b)) {
            for inst in &p.blocks[b].insts {
                if inst.name() == "global_load_dword" && inst.reads.iter().any(|(_, v)| from.contains(v)) {
                    loads.push(inst.machine.offset);
                }
            }
        }
        loads.sort_unstable();
        loads.dedup();
        (regs, loads)
    }

    thread_local! {
        /// The loops after the walks that [`report_once`] lists as taken pass by pass (`Entry::unrolled`).
        static UNROLLED: std::cell::Cell<&'static [usize]> = const { std::cell::Cell::new(&[]) };
    }

    /// [`report_once`]; and where the entry as found is not accepted, once more with every loop
    /// outside the walks whose pass count the program fixes ([`super::loop_passes`] takes it) listed
    /// to be taken pass by pass: the checks then follow each pass's values apart, which is the same
    /// program (the checker's own proof, no assertion).
    pub(super) fn report(hash: u64, native: &crate::NativeProgram, p: &Program) -> Vec<String> {
        let lines = report_all(hash, native, p);
        // The entry, where the checker accepts it, to a file of the folder `LARP_SITES_WRITE` names
        // ([`super::local`]): with what it asserts said in the file.
        // (a program the table lists has its entry there: written only where `LARP_SITES_WRITE_LISTED=1`)
        let wanted = !super::LISTED.iter().any(|e| e.hash == hash) || std::env::var("LARP_SITES_WRITE_LISTED").is_ok_and(|v| v.trim() == "1");
        if wanted && lines.iter().any(|l| l.starts_with("check: the entry as found: ACCEPTED")) {
            let text: Vec<&str> = lines.iter().filter_map(|l| l.strip_prefix("entry: ")).collect();
            let notes: Vec<String> = lines.iter().filter(|l| l.starts_with("asserted, not shown") || l.starts_with("unrolled: ")).cloned().collect();
            super::local::write(hash, &text.join("\n"), &notes);
        } else if wanted && lines.iter().any(|l| l.starts_with("check: ")) {
            let why: Vec<String> = lines.iter().filter(|l| l.starts_with("check: ") || l.contains("node tests without a walk") || l.contains("not read")).cloned().collect();
            super::local::refused(hash, &why);
        }
        lines
    }

    fn report_all(hash: u64, native: &crate::NativeProgram, p: &Program) -> Vec<String> {
        UNROLLED.with(|u| u.set(&[]));
        let first = report_once(hash, native, p);
        if first.iter().any(|l| l.starts_with("check: the entry as found: ACCEPTED")) || !first.iter().any(|l| l.starts_with("check: ")) {
            return first;
        }
        let (found, _) = find(p);
        let heads: Vec<usize> = p
            .blocks
            .iter()
            .enumerate()
            .filter(|(b, _)| !found.iter().any(|f| f.walk[*b]))
            .map(|(_, block)| block.offset)
            .filter(|&o| super::loop_passes(p, o).is_ok())
            .collect();
        if heads.is_empty() {
            return first;
        }
        let accepted = |lines: &[String]| lines.iter().any(|l| l.starts_with("check: the entry as found: ACCEPTED"));
        let with = |heads: &[usize]| {
            UNROLLED.with(|u| u.set(Box::leak(heads.to_vec().into_boxed_slice())));
            let lines = report_once(hash, native, p);
            UNROLLED.with(|u| u.set(&[]));
            lines
        };
        let mut heads = heads;
        let mut second = with(&heads);
        // (no more of them than the entry needs: each left out in turn, and kept out where the entry
        // is accepted without it)
        if accepted(&second) {
            let mut k = 0;
            while heads.len() > 1 && k < heads.len() {
                let mut fewer = heads.clone();
                fewer.remove(k);
                let lines = with(&fewer);
                if accepted(&lines) {
                    heads = fewer;
                    second = lines;
                } else {
                    k += 1;
                }
            }
        }
        if accepted(&second) {
            second.push(format!("unrolled: {heads:x?} (loops after the walks whose pass count the program fixes, taken pass by pass)"));
            second
        } else {
            first
        }
    }

    fn report_once(hash: u64, native: &crate::NativeProgram, p: &Program) -> Vec<String> {
        let (found, lost) = find(p);
        if found.is_empty() && lost.is_empty() {
            return Vec::new();
        }
        let listed = table().iter().find(|e| e.hash == hash);
        let mut lines = Vec::new();
        // The sites as found so far, for the checker's lanes: which registers must be outputs, which
        // candidates. Asked again with what the answer listed, until it stays (a register listed as an
        // output is written where the query ends, a candidate where the body is entered, which ends
        // reads the first answer still saw).
        let mut commits: Vec<Committed> = found.iter().map(|f| committed(p, f)).collect();
        let classes: Vec<(Vec<(u8, super::Meaning)>, Vec<(u8, super::Meaning)>)> = commits.iter().map(|c| (c.outputs.clone(), c.candidates.clone())).collect();
        // Asked with nothing listed but the candidate triangle pointer (which a commit needs): each
        // answer names what is read and not yet listed.
        for c in &mut commits {
            c.outputs.clear();
            c.candidates.retain(|x| x.1 == super::Meaning::Hit);
        }
        let mut asked: Result<(), String> = Ok(());
        // Registers taken as not read after X though the lanes cannot show it (`Entry::unread`): a
        // body's candidate register (its t, a barycentric, its kind) that the answer also names as
        // read after X. The table's entries give a reason for each in words; here it is an
        // assertion, said in a line of its own, for a reader to check.
        let mut unread: Vec<u8> = Vec::new();
        // First-lane reads in a body taken as each lane's own (`Entry::own_lanes`): where the final
        // check refuses a wave64 body for one, it is listed and the check made again. The check
        // then proves the read's uses stay with the lane; that the lanes share the value on the
        // console is the assertion (said in a line of its own).
        let mut own_lanes: Vec<usize> = Vec::new();
        // The registers the commit gives no meaning are taken as outputs only once the meant ones and
        // every site's candidates have settled: until a later site lists a register as its candidate
        // (written where its body is entered), an earlier walk's write of it still reaches that body.
        let mut any = false;
        // The committed hit's kind where the body reads it (below).
        let mut kinds: Vec<Vec<u8>> = vec![Vec::new(); found.len()];
        for _ in 0..10 {
            let provisional: Vec<super::Site> = found
                .iter()
                .zip(&commits)
                .map(|(f, cm)| {
                    let q = query(p, f);
                    super::Site {
                        entry: f.entry,
                        exit: f.exit,
                        test: f.test,
                        bottom: f.bottom,
                        ray: rays(p, f),
                        lane_flags: q.lane_flags,
                        view: f.view.map_or(0, |o| heap_view(p, o)),
                        roots: Box::leak(f.roots.clone().into_boxed_slice()),
                        flags: q.flags.unwrap_or(0),
                        mask: q.mask.unwrap_or(0xff),
                        tmin: super::Tmin::Const(0.0),
                        outputs: Box::leak(cm.outputs.clone().into_boxed_slice()),
                        loads: &[],
                        body: cm.body.map(|(c, j, decision)| super::Body { c, j, decision, commit: if cm.ne { super::Commit::Ne(0xfe) } else { super::Commit::Eq(u32::MAX) }, candidates: Box::leak(cm.candidates.clone().into_boxed_slice()), loads: &[], scalars: Box::leak(cm.scalars.clone().into_boxed_slice()) }),
                        group: &[],
                    }
                })
                .collect();
            // The body's loads as they read so far (the checks of a body's first-lane reads need
            // them listed).
            let mut provisional = provisional;
            let read = field_loads(p, &found, &provisional);
            for (site, loads) in provisional.iter_mut().zip(&read) {
                if let Some(body) = &mut site.body {
                    body.loads = Box::leak(loads.1.iter().filter_map(|l| l.1.map(|f| (l.0, f))).collect::<Vec<_>>().into_boxed_slice());
                }
            }
            let entry: &'static super::Entry = Box::leak(Box::new(super::Entry { hash, unread: Box::leak(unread.clone().into_boxed_slice()), own_lanes: &[], unrolled: UNROLLED.with(std::cell::Cell::get), sites: Box::leak(provisional.into_boxed_slice()) }));
            super::FOUND.with(|f| f.set(Some(entry)));
            // (as the checks are made: on the program with the entry's listed loops taken pass by pass)
            let taken = super::unrolled(entry, p).ok().flatten();
            let sets = match super::live_sets(entry, native, taken.as_ref().unwrap_or(p)) {
                Ok(sets) => sets,
                Err(why) => {
                    asked = Err(why);
                    break;
                }
            };
            let v = |r: &Reg| match r {
                Reg::V(n) => Some(*n),
                _ => None,
            };
            let mut changed = false;
            for (k, (out, into)) in sets.iter().enumerate() {
                let cm = &mut commits[k];
                let (out_classes, cand_classes) = &classes[k];
                // What is already listed stays listed (it is written at the query's end, so the answer
                // no longer names it); what the answer adds is added.
                // The outputs are what the answer names (a listed output still read is still named):
                // first only the registers the commit gives a meaning, then every one.
                let mut next_out: Vec<(u8, super::Meaning)> = Vec::new();
                for r in out.iter().filter_map(v) {
                    let class = out_classes.iter().find(|o| o.0 == r).map(|o| o.1);
                    if class.is_some() || any {
                        next_out.push((r, class.unwrap_or(super::Meaning::Zero)));
                    }
                }
                for &r in &kinds[k] {
                    next_out.retain(|o| o.0 != r);
                    next_out.push((r, super::Meaning::HitKind));
                }
                next_out.sort_by_key(|o| o.0);
                let mut old_out = cm.outputs.clone();
                old_out.retain(|o| o.1 != super::Meaning::Hit || next_out.iter().any(|n| n.0 == o.0));
                old_out.sort_by_key(|o| o.0);
                if old_out != next_out {
                    cm.outputs = next_out;
                    changed = true;
                }
                // The hit's register is an output whatever reads it (a site has exactly one).
                if let Some(hit) = out_classes.iter().find(|o| o.1 == super::Meaning::Hit)
                    && !cm.outputs.iter().any(|o| o.0 == hit.0)
                {
                    cm.outputs.push(*hit);
                    changed = true;
                }

                let has_instance = cand_classes.iter().any(|c| c.1 == super::Meaning::Instance);
                if cm.body.is_some() {
                    for r in into.iter().filter_map(v) {
                        // A register both read after X and in the body is the output.
                        if cm.candidates.iter().any(|c| c.0 == r) || cm.outputs.iter().any(|o| o.0 == r) {
                            continue;
                        }
                        // A register the walk writes only past J, by a move, and compares with 0xfe:
                        // the committed hit's kind, which the body reads as it stands (an output, not
                        // something the body is given).
                        let committed_kind = cm.body.is_some_and(|(_, j, _)| {
                            let name = format!("v{r}");
                            let (mut past, mut before, mut compared) = (false, false, false);
                            for b in (0..p.blocks.len()).filter(|&b| found[k].walk[b]) {
                                for inst in &p.blocks[b].insts {
                                    let t = inst.machine.text(p.wave64);
                                    if inst.write(Reg::V(r)).is_some() {
                                        if inst.machine.offset >= j && t.starts_with("v_mov_b32 ") {
                                            past = true;
                                        } else {
                                            before = true;
                                        }
                                    }
                                    compared |= t.starts_with("v_cmp") && t.contains("lit(0x000000fe)") && t.split(", ").any(|x| x.trim() == name);
                                }
                            }
                            past && !before && compared
                        });
                        if committed_kind {
                            kinds[k].push(r);
                            // (the candidate's kind then is no register the body is given: it is
                            // listed again below if the body reads it)
                            cm.candidates.retain(|c| c.1 != super::Meaning::HitKind);
                            cm.outputs.push((r, super::Meaning::HitKind));
                            changed = true;
                            continue;
                        }
                        // (with the committed kind an output, the code past J that selects between it and
                        // the candidate's is the query's own: the candidate's kind is not given)
                        if !kinds[k].is_empty() && cand_classes.iter().any(|o| o.0 == r && o.1 == super::Meaning::HitKind) {
                            continue;
                        }
                        let m = cand_classes.iter().find(|o| o.0 == r).map_or(if cm.shifted.contains(&r) && !has_instance { super::Meaning::Instance } else { super::Meaning::Zero }, |o| o.1);
                        cm.candidates.push((r, m));
                        changed = true;
                    }
                    // The scalars the answer names (the 32-bit form): a part of the candidate
                    // instance's node address where the body reads it only in scalar arithmetic
                    // (`Meaning::Offset`), else read as 0 (`Meaning::Zero`: the instance's flags).
                    if let Some((c, j, _)) = cm.body {
                        let w = &found[k].walk;
                        for n in into.iter().filter_map(|r| match r {
                            Reg::S(n) if *n < crate::ir::VCC => Some(*n),
                            _ => None,
                        }) {
                            if cm.scalars.iter().any(|x| x.0 == n) {
                                continue;
                            }
                            let arithmetic = (0..p.blocks.len())
                                .filter(|&b| w[b])
                                .flat_map(|b| p.blocks[b].insts.iter())
                                .filter(|i| i.machine.offset >= c && i.machine.offset <= j && i.read(Reg::S(n)).is_some())
                                .all(|i| {
                                    let name = i.name();
                                    !name.contains("xor") && !name.starts_with("s_bitcmp")
                                });
                            // (the candidate's instance, kept in a scalar the body only asks whether it
                            // is one: compared in scalars)
                            let compared = (0..p.blocks.len())
                                .filter(|&b| w[b])
                                .flat_map(|b| p.blocks[b].insts.iter())
                                .any(|i| i.machine.offset >= c && i.machine.offset <= j && i.read(Reg::S(n)).is_some() && i.name().starts_with("s_cmp"));
                            let has_instance = cm.scalars.iter().any(|x| x.1 == super::Meaning::Instance);
                            cm.scalars.push((n, if compared && !has_instance { super::Meaning::Instance } else if arithmetic { super::Meaning::Offset } else { super::Meaning::Zero }));
                            cm.scalars.sort_by_key(|x| (x.1 == super::Meaning::Instance, x.0));
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                if any {
                    break;
                }
                any = true;
            }
        }
        if let Err(why) = &asked {
            lines.push(format!("lanes: not asked: {why}"));
        }

        // The field loads, with the outputs and candidates as they now stand.
        let settled: Vec<super::Site> = found
            .iter()
            .zip(&commits)
            .map(|(f, cm)| super::Site {
                entry: f.entry,
                exit: f.exit,
                test: f.test,
                bottom: f.bottom,
                ray: rays(p, f),
                        lane_flags: None,
                view: f.view.map_or(0, |o| heap_view(p, o)),
                roots: &[],
                flags: 0,
                mask: 0xff,
                tmin: super::Tmin::Const(0.0),
                outputs: Box::leak(cm.outputs.clone().into_boxed_slice()),
                loads: &[],
                body: cm.body.map(|(c, j, decision)| super::Body { c, j, decision, commit: if cm.ne { super::Commit::Ne(0xfe) } else { super::Commit::Eq(u32::MAX) }, candidates: Box::leak(cm.candidates.clone().into_boxed_slice()), loads: &[], scalars: Box::leak(cm.scalars.clone().into_boxed_slice()) }),
                group: &[],
            })
            .collect();
        let mut field_loads = if asked.is_ok() { field_loads(p, &found, &settled) } else { Vec::new() };
        let pointers: Vec<Vec<u8>> = settled
            .iter()
            .map(|s| {
                let mut v: Vec<u8> = s.outputs.iter().filter(|o| matches!(o.1, super::Meaning::Hit | super::Meaning::Instance)).map(|o| o.0).collect();
                v.sort_unstable();
                v
            })
            .collect();
        let paired = if field_loads.is_empty() { Vec::new() } else { {
            let all = vec![true; p.blocks.len()];
            let at = |o: usize| p.blocks.iter().position(|b| b.offset == o);
            let apart = |a: usize, b: usize| {
                let one = |x: usize, y: usize| match (at(found[x].exit), at(found[y].entry)) {
                    (Some(from), Some(to)) => reach(p, from, &all, false)[to],
                    _ => true,
                };
                !one(a, b) && !one(b, a)
            };
            pairs(&mut field_loads, &found, &pointers, &commits.iter().map(|c| c.body.is_some()).collect::<Vec<_>>(), &apart)
        } };
        let mut field_loads_same = 0usize;
        // The whole entry as found, given to the checker that judges the table's entries: accepted, the
        // program's walks could be made host queries from the code alone.
        if asked.is_ok() && !found.is_empty() {
            // Loads the checker's own derivation finds and the finder's did not (it names one at a time,
            // "an unlisted access"): each given to the first site with a body whose pointers it accepts.
            let mut extra: Vec<(usize, usize, super::Field)> = Vec::new();
            let bodied: Vec<usize> = (0..found.len()).filter(|&k| commits[k].body.is_some()).collect();
            let mut verdict = String::new();
            for _ in 0..24 {
                let all_loads: Vec<usize> = field_loads.iter().flat_map(|l| l.0.iter().chain(&l.1).map(|x| x.0)).chain(extra.iter().map(|x| x.1)).collect();
                let mut missing: Vec<String> = Vec::new();
                let all_outputs = std::env::var("LARP_SITES_DERIVE_ALL_OUTPUTS").is_ok_and(|v| v.trim() == "1");
                let sites: Vec<super::Site> = found
                    .iter()
                    .zip(&commits)
                    .enumerate()
                    .map(|(k, (f, cm))| {
                        let q = query(p, f);
                        if q.flags.is_none() || q.mask.is_none() || q.tmin.is_none() {
                            missing.push(format!("site {k}: flags, mask or t min not read"));
                        }
                        let (mut after_x, in_body) = field_loads.get(k).cloned().unwrap_or_default();
                        after_x.extend(extra.iter().filter(|x| x.0 == k).map(|x| (x.1, Some(x.2))));
                        after_x.sort_by_key(|x| x.0);
                        if after_x.iter().chain(&in_body).any(|l| l.1.is_none()) {
                            missing.push(format!("site {k}: a field load whose field is not read"));
                        }
                        let fields = |l: &[(usize, Option<super::Field>)]| -> &'static [(usize, super::Field)] { Box::leak(l.iter().filter_map(|x| x.1.map(|f| (x.0, f))).collect::<Vec<_>>().into_boxed_slice()) };
                        // A load that is a field of some site's hit is no root. Of the rest, the site's view is
                        // that of the root nearest before E, and its roots are that view's.
                        // (nor is one that lies among a site's field loads after its X)
                        // (but a load of a header's +48 is a root wherever it lies)
                        let header = |o: usize| super::unique_inst(p, o).is_some_and(|(b, i)| address_offset(p, b, i).0 == Some(48));
                        let amid = |o: usize| !header(o) && field_loads.iter().any(|l| l.0.len() > 1 && l.0.iter().map(|x| x.0).min() < Some(o) && Some(o) < l.0.iter().map(|x| x.0).max());
                        let rest: Vec<(usize, usize)> = f.root_views.iter().copied().filter(|r| !all_loads.contains(&r.1) && !amid(r.1)).collect();
                        let nearest = rest.iter().filter(|r| r.1 < f.entry).max_by_key(|r| r.1).or_else(|| rest.iter().min_by_key(|r| r.1)).copied();
                        let view_now = nearest.map(|r| r.0).or(f.view);
                        let mut roots: Vec<usize> = rest.iter().filter(|r| Some(r.0) == view_now).map(|r| r.1).collect();
                        roots.sort_unstable();
                        roots.dedup();
                        // A root two sites reach is the root of the site it lies nearest before (each
                        // walk loads its own just before it); with another of its own, a site leaves it.
                        let nearest_of = |g: &Found| {
                            let rest: Vec<(usize, usize)> = g.root_views.iter().copied().filter(|r| !all_loads.contains(&r.1) && !amid(r.1)).collect();
                            rest.iter().filter(|r| r.1 < g.entry).max_by_key(|r| r.1).or_else(|| rest.iter().min_by_key(|r| r.1)).map(|r| r.1)
                        };
                        if roots.len() > 1 {
                            let mine = nearest_of(f);
                            roots.retain(|r| Some(*r) == mine || !found.iter().any(|g| !std::ptr::eq(g, f) && nearest_of(g) == Some(*r)));
                        }
                        super::Site {
                            entry: f.entry,
                            exit: f.exit,
                            test: f.test,
                            bottom: f.bottom,
                            ray: rays(p, f),
                        lane_flags: q.lane_flags,
                            view: view_now.map_or(0, |o| heap_view(p, o)),
                            roots: Box::leak(roots.into_boxed_slice()),
                            flags: q.flags.unwrap_or(0),
                            mask: q.mask.unwrap_or(0xff),
                            tmin: match q.tmin {
                                Some(Some((reg, test))) => super::Tmin::Reg { reg, test },
                                _ => super::Tmin::Const(0.0),
                            },
                            outputs: Box::leak(
                                cm.outputs
                                    .iter()
                                    .copied()
                                    // (a walk without a body: a register it writes lane by lane is its
                                    // wave stack, `Meaning::Stack`)
                                    .map(|o| if o.1 == super::Meaning::Zero && cm.body.is_none() && stack(p, f, o.0) { (o.0, super::Meaning::Stack) } else { o })
                                    // (and the registers the commit writes with a meaning though no lane
                                    // reads them after X, as the table lists them: experiment)
                                    .chain(if all_outputs { classes[k].0.iter().copied().filter(|o| !cm.outputs.iter().any(|x| x.0 == o.0)).collect::<Vec<_>>() } else { Vec::new() })
                                    .filter(|o| !unread.contains(&o.0))
                                    .collect::<Vec<_>>()
                                    .into_boxed_slice(),
                            ),
                            loads: fields(&after_x),
                            body: cm.body.map(|(c, j, decision)| super::Body {
                                c,
                                j,
                                decision,
                                commit: if cm.ne { super::Commit::Ne(0xfe) } else { super::Commit::Eq(u32::MAX) },
                                candidates: Box::leak(cm.candidates.clone().into_boxed_slice()),
                                loads: fields(&in_body),
                                scalars: Box::leak(cm.scalars.clone().into_boxed_slice()),
                            }),
                            group: Box::leak(paired.get(k).cloned().unwrap_or_default().into_boxed_slice()),
                        }
                    })
                    .collect();
                let entry: &'static super::Entry = Box::leak(Box::new(super::Entry { hash, unread: Box::leak(unread.clone().into_boxed_slice()), own_lanes: Box::leak(own_lanes.clone().into_boxed_slice()), unrolled: UNROLLED.with(std::cell::Cell::get), sites: Box::leak(sites.into_boxed_slice()) }));
                super::FOUND.with(|f| f.set(Some(entry)));
                if !missing.is_empty() {
                    verdict = format!("NOT GIVEN: {}", missing.join("; "));
                    break;
                }
                let taken = match super::unrolled(entry, p) {
                    Ok(t) => t,
                    Err(why) => {
                        verdict = format!("REFUSED: {why}");
                        break;
                    }
                };
                match super::check_all(entry, native, taken.as_ref().unwrap_or(p)) {
                    Ok(plan) => {
                        // Accepted is not the same as right: the checks do not prove the flags, the
                        // mask or a field's kind. Where the program is in the table, whether the
                        // entry as found is the listed one, field for field.
                        if let Some(l) = listed {
                            let differ: Vec<usize> = (0..entry.sites.len().max(l.sites.len()))
                                .filter(|&k| (k < entry.sites.len()).then(|| same(entry.sites, k, p, false)) != (k < l.sites.len()).then(|| same(l.sites, k, p, false)))
                                .collect();
                            let rest = (entry.unread, entry.own_lanes, entry.unrolled) == (l.unread, l.own_lanes, l.unrolled);
                            lines.push(if differ.is_empty() && rest {
                                "equal: the entry as found is the listed one".to_string()
                            } else if alike(entry, l, p) {
                                "equal: ALIKE: the listed entry but for registers no lane reads (outputs the table lists besides, Zero or unread ones, a scalar read as 0 either way)".to_string()
                            } else {
                                format!("equal: NO, sites that differ {differ:?}{}", if rest { "" } else { "; unread, own lanes or unrolled differ" })
                            });
                            // (the first site that differs, both ways, word by word)
                            // (the first site that is not alike either, if there is one)
                            let first = differ.iter().copied().find(|&k| k < entry.sites.len() && k < l.sites.len() && !alike_site(entry, l, k, p)).or(differ.first().copied());
                            if let Some(k) = first
                                && k < entry.sites.len()
                                && k < l.sites.len()
                            {
                                // (word by word without the registers' lists where those differ only in
                                // them; then the lists themselves)
                                let (lx, ly) = (same(entry.sites, k, p, true), same(l.sites, k, p, true));
                                if lx == ly {
                                    let (fs, ls) = (&entry.sites[k], &l.sites[k]);
                                    lines.push(format!(
                                        "unequal {k}: registers: found outputs {:?} candidates {:?} scalars {:?} | listed outputs {:?} candidates {:?} scalars {:?}",
                                        fs.outputs, fs.body.as_ref().map(|b| b.candidates), fs.body.as_ref().map(|b| b.scalars), ls.outputs, ls.body.as_ref().map(|b| b.candidates), ls.body.as_ref().map(|b| b.scalars)
                                    ));
                                }
                                let (x, y) = if lx == ly { (String::new(), String::new()) } else { (lx, ly) };
                                let (xs, ys): (Vec<&str>, Vec<&str>) = (x.split(' ').collect(), y.split(' ').collect());
                                let at = xs.iter().zip(&ys).position(|(a, b)| a != b).unwrap_or(xs.len().min(ys.len()));
                                lines.push(format!("unequal {k}: from word {at}: found {} | listed {}", xs[at..].iter().take(14).copied().collect::<Vec<_>>().join(" "), ys[at..].iter().take(14).copied().collect::<Vec<_>>().join(" ")));
                            }
                        }
                        lines.extend(rust(entry).lines().map(|l| format!("entry: {l}")));
                        verdict = format!("ACCEPTED, {} sites{}", plan.len(), if extra.is_empty() { String::new() } else { format!(" (loads the checker named: {extra:x?})") });
                        break;
                    }
                    Err(why) => {
                        let named = |mark: &str| why.split_once(mark).and_then(|x| x.1.strip_prefix("0x")).and_then(|x| usize::from_str_radix(x.split(|c: char| !c.is_ascii_hexdigit()).next().unwrap_or(""), 16).ok());
                        if why.contains("an unlisted access at") && why.contains("(global_load_dword)")
                            && let Some(o) = named("an unlisted access at ")
                            && !extra.iter().any(|x| x.1 == o)
                            && let Some(&first) = bodied.first()
                            && let Some((b, i)) = super::unique_inst(p, o)
                        {
                            // Its field from the constant alone (which base it is made from is not followed
                            // here): none, the instance's index.
                            let field = field_of(address_offset(p, b, i).0, false).unwrap_or(super::Field::InstanceIndex);
                            extra.push((first, o, field));
                            continue;
                        }
                        if let Some(last) = extra.last_mut()
                            && named("the load at ") == Some(last.1)
                            && why.contains("does not take its address")
                            && let Some(next) = bodied.iter().copied().find(|&k| k > last.0)
                        {
                            last.0 = next;
                            continue;
                        }
                        // A candidate register the lanes also name as read after X: listed as both
                        // it is refused. Taken as not read after X (`Entry::unread`), which is an
                        // assertion (said in a line of its own).
                        if let Some(r) = why.split_once("meanings: v").and_then(|x| x.1.split_once(" is both an output and a candidate register")).and_then(|x| x.0.parse::<u8>().ok())
                            && !unread.contains(&r)
                        {
                            unread.push(r);
                            unread.sort_unstable();
                            continue;
                        }
                        if let Some(o) = why
                            .split_once("the first lane's read at 0x")
                            .filter(|x| x.1.contains("nor listed as the lane's own"))
                            .and_then(|x| usize::from_str_radix(x.1.split(|c: char| !c.is_ascii_hexdigit()).next().unwrap_or(""), 16).ok())
                            && !own_lanes.contains(&o)
                            && own_lanes.len() < 16
                        {
                            own_lanes.push(o);
                            own_lanes.sort_unstable();
                            continue;
                        }
                        verdict = format!("REFUSED: {why}");
                        break;
                    }
                }
            }
            lines.push(format!("check: the entry as found: {verdict}"));
            if !unread.is_empty() {
                lines.push(format!("asserted, not shown: v{unread:?} taken as not read after X (candidate registers the lanes name there)"));
            }
            if !own_lanes.is_empty() {
                lines.push(format!("asserted, not shown: the first-lane reads at {own_lanes:x?} taken as each lane's own (a wave64 body)"));
            }
        } else if let Err(why) = &asked {
            lines.push(format!("check: the entry as found: NOT GIVEN: {why}"));
        }
        let mut same = 0;
        let mut queries_same = 0;
        let (mut outputs_same, mut loads_same, mut bodies_same, mut candidates_same) = (0usize, 0usize, 0usize, 0usize);
        for (k, f) in found.iter().enumerate() {
            let against = match listed {
                None => String::new(),
                Some(entry) => match entry.sites.iter().find(|s| s.entry == f.entry) {
                    None => " NOT LISTED".into(),
                    Some(s) => {
                        let mut differs = Vec::new();
                        if s.exit != f.exit {
                            differs.push(format!("exit {:#x}", s.exit));
                        }
                        if s.test != f.test || s.bottom != f.bottom {
                            differs.push(format!("test {:#x} bottom {:x?}", s.test, s.bottom));
                        }
                        if s.ray != rays(p, f) {
                            differs.push(format!("ray {:?}", s.ray));
                        }
                        if f.view.map(|o| heap_view(p, o)) != Some(s.view) {
                            differs.push(format!("view {:#x}", s.view));
                        }
                        if f.roots != s.roots {
                            differs.push(format!("roots {:x?}", s.roots));
                        }
                        if differs.is_empty() {
                            same += 1;
                            " as listed".into()
                        } else {
                            format!(" DIFFERS, listed: {}", differs.join(", "))
                        }
                    }
                },
            };
            let q = query(p, f);
            let said = match listed.and_then(|e| e.sites.iter().find(|s| s.entry == f.entry)) {
                None => String::new(),
                Some(s) => {
                    let tmin_same = match (q.tmin, s.tmin) {
                        (Some(None), super::Tmin::Const(c)) => c == 0.0,
                        (Some(Some((reg, test))), super::Tmin::Reg { reg: r, test: t }) => reg == r && test == t,
                        _ => false,
                    };
                    if q.flags == Some(s.flags) && q.lane_flags == s.lane_flags && q.mask == Some(s.mask) && tmin_same {
                        queries_same += 1;
                        " as listed".to_string()
                    } else {
                        format!(" DIFFERS, listed: flags {:#x} mask {:#x} tmin {:?}; {}", s.flags, s.mask, s.tmin, q.seen)
                    }
                }
            };
            let (regs, loads) = after(p, &found, k);
            let said_after = match listed.and_then(|e| e.sites.iter().find(|s| s.entry == f.entry)) {
                None => String::new(),
                Some(s) => {
                    let mut want: Vec<u8> = s.outputs.iter().map(|o| o.0).collect();
                    want.sort_unstable();
                    let mut want_loads: Vec<usize> = s.loads.iter().map(|l| l.0).collect();
                    want_loads.sort_unstable();
                    let (a, b) = (want == regs, want_loads == loads);
                    loads_same += usize::from(b);
                    format!(
                        "{}{}",
                        if a { " outputs as listed".to_string() } else { format!(" OUTPUTS DIFFER, listed {want:?}") },
                        if b { " loads as listed".to_string() } else { format!(" LOADS DIFFER, listed {want_loads:x?} pair {:?}", s.group.first().copied()) }
                    )
                }
            };
            let _ = (regs, said_after);
            let cm = &commits[k];
            let said_commit = match listed.and_then(|e| e.sites.iter().find(|s| s.entry == f.entry)) {
                None => String::new(),
                Some(s) => {
                    let key = |l: &[(u8, super::Meaning)]| -> Vec<String> {
                        let mut v: Vec<String> = l.iter().map(|o| format!("{} {:?}", o.0, o.1)).collect();
                        v.sort();
                        v
                    };
                    let body_same = match (&s.body, cm.body) {
                        (None, None) => true,
                        (Some(b), Some((c, j, d))) => b.c == c && b.j == j && b.decision == d && b.commit == if cm.ne { super::Commit::Ne(0xfe) } else { super::Commit::Eq(u32::MAX) },
                        _ => false,
                    };
                    let out_same = key(s.outputs) == key(&cm.outputs);
                    let cand_same = s.body.as_ref().is_none_or(|b| key(b.candidates) == key(&cm.candidates));
                    bodies_same += usize::from(body_same);
                    outputs_same += usize::from(out_same);
                    candidates_same += usize::from(cand_same);
                    if body_same && out_same && cand_same {
                        " as listed".to_string()
                    } else {
                        format!(
                            " DIFFERS{}{}{}; {}",
                            if body_same { String::new() } else { format!(", listed body {:x?}", s.body.as_ref().map(|b| (b.c, b.j, b.decision, b.commit))) },
                            if out_same { String::new() } else { format!(", listed outputs {:?}", s.outputs) },
                            if cand_same { String::new() } else { format!(", listed candidates {:?}", s.body.as_ref().map(|b| b.candidates)) },
                            cm.seen
                        )
                    }
                }
            };
            if let Some((after_x, in_body)) = field_loads.get(k) {
                let show = |l: &[(usize, Option<super::Field>)]| l.iter().map(|(o, f)| format!("{o:#x} {}", f.map_or_else(|| "?".to_string(), |f| format!("{f:?}")))).collect::<Vec<_>>().join(", ");
                let said = match listed.and_then(|e| e.sites.iter().find(|s| s.entry == f.entry)) {
                    None => String::new(),
                    Some(s) => {
                        let want = |l: &[(usize, super::Field)]| { let mut v: Vec<(usize, Option<super::Field>)> = l.iter().map(|x| (x.0, Some(x.1))).collect(); v.sort_by_key(|x| x.0); v };
                        let a = want(s.loads) == *after_x && paired.get(k).map(Vec::as_slice).unwrap_or(&[]) == s.group;
                        let b = s.body.as_ref().is_none_or(|body| want(body.loads) == *in_body);
                        if a && b {
                            field_loads_same += 1;
                            " as listed".to_string()
                        } else {
                            format!(
                                " DIFFERS{}{} pair {:?}",
                                if a { String::new() } else { format!(", listed after X [{}]", s.loads.iter().map(|(o, f)| format!("{o:#x} {f:?}")).collect::<Vec<_>>().join(", ")) },
                                if b { String::new() } else { format!(", listed in the body [{}]", s.body.as_ref().map_or_else(String::new, |x| x.loads.iter().map(|(o, f)| format!("{o:#x} {f:?}")).collect::<Vec<_>>().join(", "))) },
                                s.group.first().copied()
                            )
                        }
                    }
                };
                lines.push(format!("fields {k}: E {:#x} pair {:?} after X [{}] in the body [{}]{said}", f.entry, paired.get(k), show(after_x), show(in_body)));
            }
            lines.push(format!("commit {k}: E {:#x} body {:x?} outputs {:?} candidates {:?} loads after {loads:x?}{said_commit}", f.entry, cm.body, cm.outputs, cm.candidates));
            lines.push(format!("query {k}: E {:#x} flags {:x?} mask {:x?} tmin {:x?}{said}", f.entry, q.flags, q.mask, q.tmin));
            if q.flags.is_none() || q.mask.is_none() || q.tmin.is_none() {
                lines.push(format!("query {k}: not read: {}", q.seen));
            }
            lines.push(format!(
                "site {k}: E {:#x} X {:#x} test {:#x} bottom {:x?} ray {:?} view {:x?} of {:x?} roots {:x?}{against}",
                f.entry, f.exit, f.test, f.bottom, f.ray, f.view, f.views, f.roots
            ));
        }
        for o in &lost {
            lines.push(format!("node test {o:#x}: no walk found around it"));
        }
        let of = match listed {
            Some(entry) => format!("; table: {} sites, {same} found as listed, {queries_same} queries as listed, {bodies_same} bodies, {outputs_same} outputs, {candidates_same} candidates, {loads_same} loads, {field_loads_same} field loads", entry.sites.len()),
            None => "; not in the table".into(),
        };
        lines.push(format!("{} sites found, {} node tests without a walk{of}", found.len(), lost.len()));
        lines
    }

    /// An entry as the text of [`super::TABLE`]'s file.
    pub(super) fn rust(entry: &super::Entry) -> String {
        use std::fmt::Write;
        let pairs = |l: &[(u8, super::Meaning)]| l.iter().map(|(r, m)| format!("({r}, Meaning::{m:?})")).collect::<Vec<_>>().join(", ");
        let loads = |l: &[(usize, super::Field)]| l.iter().map(|(o, f)| format!("({o:#x}, Field::{f:?})")).collect::<Vec<_>>().join(", ");
        let mut t = String::new();
        let _ = writeln!(t, "Entry {{");
        let _ = writeln!(t, "    hash: {:#x},", entry.hash);
        let _ = writeln!(t, "    unread: &{:?},", entry.unread);
        let _ = writeln!(t, "    own_lanes: &{:?},", entry.own_lanes);
        let _ = writeln!(t, "    unrolled: &{:?},", entry.unrolled);
        let _ = writeln!(t, "    sites: &[");
        for s in entry.sites {
            let _ = writeln!(t, "        Site {{");
            let _ = writeln!(t, "            entry: {:#x},", s.entry);
            let _ = writeln!(t, "            exit: {:#x},", s.exit);
            let _ = writeln!(t, "            test: {:#x},", s.test);
            let _ = writeln!(t, "            bottom: {},", s.bottom.map_or("None".into(), |b| format!("Some({b:#x})")));
            let _ = writeln!(t, "            ray: {:?},", s.ray);
            let _ = writeln!(t, "            view: {:#x},", s.view);
            let _ = writeln!(t, "            roots: &[{}],", s.roots.iter().map(|r| format!("{r:#x}")).collect::<Vec<_>>().join(", "));
            let _ = writeln!(t, "            flags: {:#x},", s.flags);
            let _ = writeln!(t, "            lane_flags: {:?},", s.lane_flags);
            let _ = writeln!(t, "            mask: {:#x},", s.mask);
            let _ = match s.tmin {
                super::Tmin::Const(c) => writeln!(t, "            tmin: Tmin::Const({c:?}),"),
                super::Tmin::Reg { reg, test } => writeln!(t, "            tmin: Tmin::Reg {{ reg: {reg}, test: {test:#x} }},"),
            };
            let _ = writeln!(t, "            outputs: &[{}],", pairs(s.outputs));
            let _ = writeln!(t, "            loads: &[{}],", loads(s.loads));
            match &s.body {
                None => {
                    let _ = writeln!(t, "            body: None,");
                }
                Some(b) => {
                    let _ = writeln!(t, "            body: Some(Body {{");
                    let _ = writeln!(t, "                c: {:#x},", b.c);
                    let _ = writeln!(t, "                j: {:#x},", b.j);
                    let _ = writeln!(t, "                decision: {},", b.decision);
                    let _ = match b.commit {
                        super::Commit::Eq(v) => writeln!(t, "                commit: Commit::Eq({v:#x}),"),
                        super::Commit::Ne(v) => writeln!(t, "                commit: Commit::Ne({v:#x}),"),
                    };
                    let _ = writeln!(t, "                candidates: &[{}],", pairs(b.candidates));
                    let _ = writeln!(t, "                loads: &[{}],", loads(b.loads));
                    let _ = writeln!(t, "                scalars: &[{}],", b.scalars.iter().map(|(r, m)| format!("({r}, Meaning::{m:?})")).collect::<Vec<_>>().join(", "));
                    let _ = writeln!(t, "            }}),");
                }
            }
            let _ = writeln!(t, "            group: &{:?},", s.group);
            let _ = writeln!(t, "        }},");
        }
        let _ = writeln!(t, "    ],");
        let _ = writeln!(t, "}},");
        t
    }

    /// Site `k` of `sites` as text with its lists in one order, to compare two entries: C as the
    /// start of its block (the table names a body's first block by its offset or by its first
    /// instruction, 4 bytes on, where the block begins with a no-op), and a group's loads after X as
    /// the group's together (each is listed with one member, either will do).
    fn same(sites: &[super::Site], k: usize, p: &Program, loose: bool) -> String {
        let s = &sites[k];
        // (loose: the registers' lists are compared apart, [`alike`])
        let sorted = |l: &[(u8, super::Meaning)]| {
            let mut v: Vec<String> = if loose { Vec::new() } else { l.iter().map(|x| format!("{x:?}")).collect() };
            v.sort();
            v
        };
        let loads = |l: Vec<(usize, super::Field)>| {
            let mut v: Vec<String> = l.iter().map(|x| format!("{x:?}")).collect();
            v.sort();
            v
        };
        let block_start = |o: usize| match super::unique_inst(p, o) {
            Some((b, 0)) => p.blocks[b].offset,
            _ => o,
        };
        let body = s.body.as_ref().map(|b| format!("{:x} {:x} {} {:?} {:?} {:?} {:?}", block_start(b.c), b.j, b.decision, b.commit, sorted(b.candidates), loads(b.loads.to_vec()), sorted(b.scalars)));
        let mut roots = s.roots.to_vec();
        roots.sort_unstable();
        let mut group = s.group.to_vec();
        group.sort_unstable();
        let together: Vec<(usize, super::Field)> = std::iter::once(k).chain(s.group.iter().copied()).filter_map(|m| sites.get(m)).flat_map(|m| m.loads.iter().copied()).collect();
        format!(
            "{:x} {:x} {:x} {:?} {:?} {:x} {roots:x?} {:x} {:?} {:x} {:?} {:?} {:?} {body:?} {group:?}",
            s.entry, s.exit, s.test, s.bottom, s.ray, s.view, s.flags, s.lane_flags, s.mask, s.tmin, sorted(s.outputs), loads(together)
        )
    }

    /// A view load's place as the table names it: with [`super::HEAP_VIEW`] where the load reads the
    /// view heap at an index the program computes (`s_load_dwordx4 d, base, sN`: a register for its
    /// offset), which the query then takes its structure from.
    fn heap_view(p: &Program, offset: usize) -> usize {
        let picked = super::unique_inst(p, offset).is_some_and(|(b, i)| {
            let t = p.blocks[b].insts[i].machine.text(p.wave64);
            t.starts_with("s_load_dword") && t.rsplit(", ").next().is_some_and(|last| last.starts_with('s') && last[1..].chars().all(|c| c.is_ascii_digit()))
        });
        if picked { offset | super::HEAP_VIEW } else { offset }
    }

    /// Whether the entry as found does what the listed one does, where they are not the same text:
    /// everything equal but the registers' lists, and of those
    /// - the found outputs with a meaning are listed with that meaning (the table may list more: an
    ///   output no lane reads after X, which the finder, taking only what the lanes name, leaves out);
    /// - outputs of `Zero` and the entry's `unread` registers are not compared (a register the lanes
    ///   name and the table says is not read: written 0 or left, nothing reads it by the table's word);
    /// - the found candidates are listed with their meaning (the table may list more);
    /// - the scalars are the same registers, `Instance` where listed so (`Zero` and `Offset` both read 0).
    fn alike(found: &super::Entry, listed: &super::Entry, p: &Program) -> bool {
        if found.sites.len() != listed.sites.len() || found.own_lanes != listed.own_lanes || found.unrolled != listed.unrolled {
            return false;
        }
        (0..found.sites.len()).all(|k| alike_site(found, listed, k, p))
    }

    /// [`alike`] for site `k`.
    fn alike_site(found: &super::Entry, listed: &super::Entry, k: usize, p: &Program) -> bool {
        let within = |a: &[(u8, Meaning)], b: &[(u8, Meaning)]| a.iter().filter(|x| x.1 != Meaning::Zero).all(|x| b.contains(x));
        {
            let (f, l) = (&found.sites[k], &listed.sites[k]);
            let bodies = match (&f.body, &l.body) {
                (None, None) => true,
                (Some(fb), Some(lb)) => {
                    let regs = |s: &[(u8, Meaning)], m: bool| {
                        let mut v: Vec<u8> = s.iter().filter(|x| (x.1 == Meaning::Instance) == m).map(|x| x.0).collect();
                        v.sort_unstable();
                        v
                    };
                    within(fb.candidates, lb.candidates) && regs(fb.scalars, true) == regs(lb.scalars, true) && regs(fb.scalars, false) == regs(lb.scalars, false)
                }
                _ => false,
            };
            same(found.sites, k, p, true) == same(listed.sites, k, p, true) && within(f.outputs, l.outputs) && bodies
        }
    }

    /// A site's ray as the table names it: an element the walk copies into the test's VGPR from a
    /// scalar just before the top level's node test (`v_mov_b32 vX, sN` in the test's block, the
    /// write that reaches the test) is that scalar's (`RAY_SGPR | N`): the 32-bit form keeps what the
    /// whole wave shares in scalars.
    fn rays(p: &Program, f: &Found) -> [u16; 7] {
        // (the element's write that reaches the top level's node test, in the test's block)
        let Some((tb, ti)) = super::unique_inst(p, f.test) else { return f.ray.map(u16::from) };
        f.ray.map(|v| {
            let last = p.blocks[tb].insts[..ti].iter().rev().find(|i| i.write(Reg::V(v)).is_some()).map(|i| i.machine.text(p.wave64));
            let from = last.and_then(|t| t.strip_prefix(&format!("v_mov_b32 v{v}, s")).and_then(|n| n.split(' ').next().unwrap_or("").parse::<u8>().ok()));
            match from {
                Some(n) => super::RAY_SGPR | u16::from(n),
                None => u16::from(v),
            }
        })
    }

    /// Whether the walk writes `v<reg>` with `v_writelane_b32` (its wave stack: [`super::Meaning::Stack`]).
    fn stack(p: &Program, f: &Found, reg: u8) -> bool {
        (0..p.blocks.len()).filter(|&b| f.walk[b]).flat_map(|b| p.blocks[b].insts.iter()).any(|i| i.name() == "v_writelane_b32" && i.write(Reg::V(reg)).is_some())
    }
}

mod local {
    //! Entries of the sites table read from files on this computer (`LARP_SITES_LOCAL`): what the
    //! site finder (`derive`, `LARP_SITES_WRITE`) wrote for a program of the user's own dump. A file
    //! is the text of one table entry, as `sites/table/<hash>.rs` holds it and as the finder prints
    //! it; nothing in it is code. An entry read here is held to everything a listed entry is: the
    //! checker (`check_all`) proves it against the program before a walk is replaced, and a program
    //! whose entry it refuses is translated with its walks.

    use super::{Body, Commit, Entry, Field, Meaning, Site, Tmin};

    /// Entries read from files at most (the table's places past the listed programs: a program's
    /// place is an index other crates size arrays by, [`super::PROGRAMS`]).
    pub(super) const MAX: usize = 64;

    /// Whether only the files' entries are used (`LARP_SITES_LOCAL_ONLY=1`: the listed table set
    /// aside, to try the finder's entries for programs the table lists).
    pub(super) fn only() -> bool {
        std::env::var_os("LARP_SITES_LOCAL").is_some_and(|d| !d.is_empty())
            && std::env::var("LARP_SITES_LOCAL_ONLY").is_ok_and(|v| v.trim() == "1")
    }

    fn leak<T>(v: Vec<T>) -> &'static [T] {
        Box::leak(v.into_boxed_slice())
    }

    /// A number as an entry's text may write it: decimal or `0x`, with `_`; one of the names the
    /// table's files use (the ray flags, `RAY_SGPR`, `MASK_SGPR`, `HEAP_VIEW`, `u32::MAX`, and
    /// `heap(n)`, `mask_s(n)`, `ray_s(n)`);
    /// `a << b`; and any of those joined by `|`.
    fn number(s: &str) -> Result<u64, String> {
        fn one(s: &str) -> Result<u64, String> {
            let t = s.trim();
            if let Some((a, b)) = t.split_once("<<") {
                let shift = u32::try_from(one(b)?).map_err(|_| "invalid shift")?;
                return one(a)?.checked_shl(shift).ok_or_else(|| "invalid shift".into());
            }
            // (the table's shorthands: a view at a heap slot, a mask or a ray part in a scalar)
            for (name, f) in [("heap", 0), ("mask_s", 1), ("ray_s", 2)] {
                if let Some(x) = t.strip_prefix(name).and_then(|x| x.strip_prefix('(')).and_then(|x| x.strip_suffix(')')) {
                    let v = one(x)?;
                    let reg = || u8::try_from(v).map_err(|_| "scalar register too large");
                    return Ok(match f {
                        1 => u64::from(super::mask_s(reg()?)),
                        2 => u64::from(super::ray_s(reg()?)),
                        _ => super::heap(v as usize) as u64,
                    });
                }
            }
            Ok(match t {
                "FORCE_OPAQUE" => u64::from(super::FORCE_OPAQUE),
                "FORCE_NON_OPAQUE" => u64::from(super::FORCE_NON_OPAQUE),
                "ACCEPT_FIRST_HIT_AND_END_SEARCH" => u64::from(super::ACCEPT_FIRST_HIT_AND_END_SEARCH),
                "CULL_BACK_FACING_TRIANGLES" => u64::from(super::CULL_BACK_FACING_TRIANGLES),
                "CULL_FRONT_FACING_TRIANGLES" => u64::from(super::CULL_FRONT_FACING_TRIANGLES),
                "CULL_NON_OPAQUE" => u64::from(super::CULL_NON_OPAQUE),
                "SKIP_PROCEDURAL_PRIMITIVES" => u64::from(super::SKIP_PROCEDURAL_PRIMITIVES),
                "RAY_SGPR" => u64::from(super::RAY_SGPR),
                "MASK_SGPR" => u64::from(super::MASK_SGPR),
                "HEAP_VIEW" => super::HEAP_VIEW as u64,
                "u32::MAX" => u64::from(u32::MAX),
                _ => {
                    let t = t.replace('_', "");
                    let r = match t.strip_prefix("0x") {
                        Some(h) => u64::from_str_radix(h, 16),
                        None => t.parse::<u64>(),
                    };
                    r.map_err(|_| format!("not a number: {s:?}"))?
                }
            })
        }
        s.split('|').map(one).try_fold(0, |all, n| Ok(all | n?))
    }

    /// The text as one field a line: comments taken away, and a field written over several lines
    /// (a list an item a line, flags joined by `|`) put on one. A field ends at the `,` that
    /// closes it; the lines that open or close an entry, a site or a body stand alone.
    fn lines_of(text: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut held = String::new();
        for raw in text.lines() {
            let line = raw.split("//").next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let alone = matches!(line, "Entry {" | "Site {" | "sites: &[" | "body: Some(Body {" | "&[") || line.starts_with('}') || line.starts_with(']');
            if held.is_empty() && alone {
                out.push(line.to_string());
                continue;
            }
            if !held.is_empty() {
                held.push(' ');
            }
            held.push_str(line);
            let depth = held.chars().fold(0i32, |d, c| match c {
                '(' | '[' | '{' => d + 1,
                ')' | ']' | '}' => d - 1,
                _ => d,
            });
            if depth <= 0 && held.ends_with(',') {
                out.push(std::mem::take(&mut held));
            }
        }
        if !held.is_empty() {
            out.push(held);
        }
        out
    }

    /// `&[a, b]` or `[a, b]`: its numbers.
    fn list(s: &str) -> Result<Vec<u64>, String> {
        let inner = s.trim().trim_start_matches('&').strip_prefix('[').and_then(|x| x.strip_suffix(']')).ok_or_else(|| format!("not a list: {s:?}"))?;
        inner.split(',').map(str::trim).filter(|x| !x.is_empty()).map(number).collect()
    }

    /// `&[(a, X), (b, Y(k))]`: each pair's two parts as text.
    fn pairs(s: &str) -> Result<Vec<(String, String)>, String> {
        let inner = s.trim().trim_start_matches('&').strip_prefix('[').and_then(|x| x.strip_suffix(']')).ok_or_else(|| format!("not a list: {s:?}"))?;
        let mut out = Vec::new();
        let (mut depth, mut start) = (0usize, 0usize);
        for (i, c) in inner.char_indices() {
            match c {
                '(' => {
                    if depth == 0 {
                        start = i + 1;
                    }
                    depth += 1;
                }
                ')' => {
                    depth = depth.checked_sub(1).ok_or_else(|| format!("a stray ')' in {s:?}"))?;
                    if depth == 0 {
                        let (a, b) = inner[start..i].split_once(',').ok_or_else(|| format!("not a pair: {:?}", &inner[start..i]))?;
                        out.push((a.trim().to_string(), b.trim().to_string()));
                    }
                }
                _ => {}
            }
        }
        if depth != 0 {
            return Err(format!("an open '(' in {s:?}"));
        }
        Ok(out)
    }

    fn meaning(s: &str) -> Result<Meaning, String> {
        Ok(match s.trim_start_matches("Meaning::") {
            "Hit" => Meaning::Hit,
            "Instance" => Meaning::Instance,
            "Zero" => Meaning::Zero,
            "CommittedTOrEntry" => Meaning::CommittedTOrEntry,
            "T" => Meaning::T,
            "HitKind" => Meaning::HitKind,
            "Facing" => Meaning::Facing,
            "BaryI" => Meaning::BaryI,
            "BaryJ" => Meaning::BaryJ,
            "Offset" => Meaning::Offset,
            "Stack" => Meaning::Stack,
            other => return Err(format!("no such meaning: {other:?}")),
        })
    }

    fn field(s: &str) -> Result<Field, String> {
        let t = s.trim_start_matches("Field::");
        let (name, k) = match t.split_once('(') {
            Some((n, rest)) => {
                let index = number(rest.strip_suffix(')').ok_or("missing field parenthesis")?)?;
                (n, Some(u8::try_from(index).map_err(|_| "field index too large")?))
            }
            None => (t, None),
        };
        Ok(match (name, k) {
            ("InstanceId", None) => Field::InstanceId,
            ("Contribution", None) => Field::Contribution,
            ("Base", None) => Field::Base,
            ("InstanceIndex", None) => Field::InstanceIndex,
            ("Geometry", None) => Field::Geometry,
            ("Primitive", None) => Field::Primitive,
            ("TriangleOrder", None) => Field::TriangleOrder,
            ("Scale", None) => Field::Scale,
            ("ObjectToWorld", Some(k @ 0..=11)) => Field::ObjectToWorld(k),
            ("TriangleVertex", Some(k @ 0..=8)) => Field::TriangleVertex(k),
            _ => return Err(format!("no such field: {s:?}")),
        })
    }

    fn meanings(s: &str) -> Result<&'static [(u8, Meaning)], String> {
        Ok(leak(pairs(s)?.iter().map(|(r, m)| {
            Ok((u8::try_from(number(r)?).map_err(|_| "register too large")?, meaning(m)?))
        }).collect::<Result<Vec<_>, String>>()?))
    }

    fn fields(s: &str) -> Result<&'static [(usize, Field)], String> {
        Ok(leak(pairs(s)?.iter().map(|(o, f)| Ok((number(o)? as usize, field(f)?))).collect::<Result<Vec<_>, String>>()?))
    }

    fn option(s: &str) -> Result<Option<u64>, String> {
        match s.trim() {
            "None" => Ok(None),
            t => t.strip_prefix("Some(").and_then(|x| x.strip_suffix(')')).ok_or_else(|| format!("not an option: {s:?}")).and_then(number).map(Some),
        }
    }

    fn inside<'a>(s: &'a str, open: &str, close: &str) -> Result<&'a str, String> {
        s.trim().strip_prefix(open).and_then(|x| x.strip_suffix(close)).ok_or_else(|| format!("expected {open}..{close}: {s:?}"))
    }

    /// One entry from its text.
    pub(super) fn parse(text: &str) -> Result<Entry, String> {
        let mut hash = None;
        let (mut unread, mut own_lanes, mut unrolled) = (None, None, None);
        let mut sites: Vec<Site> = Vec::new();
        // The site being read: its fields by name, and its body's.
        let mut site: Option<Vec<(String, String)>> = None;
        let mut body: Option<Vec<(String, String)>> = None;
        let mut done_body: Option<Option<Body>> = None;
        let get = |m: &[(String, String)], k: &str| m.iter().find(|x| x.0 == k).map(|x| x.1.clone()).ok_or_else(|| format!("no {k}"));
        for line in lines_of(text) {
            let line = line.as_str();
            match line {
                "Entry {" | "sites: &[" | "]," | "}" => continue,
                "Site {" => {
                    site = Some(Vec::new());
                    done_body = None;
                    continue;
                }
                "body: None," if site.is_some() => {
                    done_body = Some(None);
                    continue;
                }
                "body: Some(Body {" if site.is_some() => {
                    body = Some(Vec::new());
                    continue;
                }
                "})," if body.is_some() => {
                    let b = body.take().unwrap_or_default();
                    let commit = get(&b, "commit")?;
                    let commit = match (inside(&commit, "Commit::Eq(", ")"), inside(&commit, "Commit::Ne(", ")")) {
                        (Ok(v), _) => Commit::Eq(number(v)? as u32),
                        (_, Ok(v)) => Commit::Ne(number(v)? as u32),
                        _ => return Err(format!("not a commit: {commit:?}")),
                    };
                    done_body = Some(Some(Body {
                        c: number(&get(&b, "c")?)? as usize,
                        j: number(&get(&b, "j")?)? as usize,
                        decision: number(&get(&b, "decision")?)? as u8,
                        commit,
                        candidates: meanings(&get(&b, "candidates")?)?,
                        loads: fields(&get(&b, "loads")?)?,
                        scalars: meanings(&get(&b, "scalars")?)?,
                    }));
                    continue;
                }
                "}," if site.is_some() => {
                    let s = site.take().unwrap_or_default();
                    let ray: [u16; 7] = list(&get(&s, "ray")?)?.iter().map(|&r| r as u16).collect::<Vec<_>>().try_into().map_err(|_| "a ray is seven registers".to_string())?;
                    let tmin = get(&s, "tmin")?;
                    let tmin = if let Ok(c) = inside(&tmin, "Tmin::Const(", ")") {
                        Tmin::Const(c.trim().parse::<f32>().map_err(|_| format!("not a number: {c:?}"))?)
                    } else {
                        let r = inside(&tmin, "Tmin::Reg {", "}")?;
                        let part = |k: &str| r.split(',').find_map(|x| x.trim().strip_prefix(k)).ok_or_else(|| format!("no {k} in {tmin:?}")).and_then(number);
                        Tmin::Reg { reg: part("reg:")? as u8, test: part("test:")? as usize }
                    };
                    sites.push(Site {
                        entry: number(&get(&s, "entry")?)? as usize,
                        exit: number(&get(&s, "exit")?)? as usize,
                        test: number(&get(&s, "test")?)? as usize,
                        bottom: option(&get(&s, "bottom")?)?.map(|b| b as usize),
                        ray,
                        view: number(&get(&s, "view")?)? as usize,
                        roots: leak(list(&get(&s, "roots")?)?.iter().map(|&r| r as usize).collect()),
                        flags: number(&get(&s, "flags")?)? as u32,
                        lane_flags: option(&get(&s, "lane_flags")?)?.map(|r| r as u8),
                        mask: number(&get(&s, "mask")?)? as u32,
                        tmin,
                        outputs: meanings(&get(&s, "outputs")?)?,
                        loads: fields(&get(&s, "loads")?)?,
                        body: done_body.take().ok_or("a site without its body line")?,
                        group: leak(list(&get(&s, "group")?)?.iter().map(|&g| g as usize).collect()),
                    });
                    continue;
                }
                "}," => continue,
                _ => {}
            }
            let (key, value) = line.split_once(':').ok_or_else(|| format!("not a field: {line:?}"))?;
            let value = value.trim().trim_end_matches(',').trim().to_string();
            if let Some(b) = body.as_mut() {
                b.push((key.to_string(), value));
            } else if let Some(s) = site.as_mut() {
                s.push((key.to_string(), value));
            } else {
                match key {
                    "hash" => hash = Some(number(&value)?),
                    "unread" => unread = Some(leak(list(&value)?.iter().map(|&r| r as u8).collect())),
                    "own_lanes" => own_lanes = Some(leak(list(&value)?.iter().map(|&o| o as usize).collect())),
                    "unrolled" => unrolled = Some(leak(list(&value)?.iter().map(|&o| o as usize).collect())),
                    other => return Err(format!("no such field of an entry: {other:?}")),
                }
            }
        }
        if site.is_some() || body.is_some() {
            return Err("the text ends inside a site".into());
        }
        if sites.is_empty() {
            return Err("no sites".into());
        }
        for (k, s) in sites.iter().enumerate() {
            if s.group.iter().any(|&g| g >= sites.len() || g == k) {
                return Err(format!("site {k}: a group names a site that is not another of the entry's"));
            }
        }
        Ok(Entry { hash: hash.ok_or("no hash")?, unread: unread.ok_or("no unread")?, own_lanes: own_lanes.ok_or("no own_lanes")?, unrolled: unrolled.ok_or("no unrolled")?, sites: leak(sites) })
    }

    /// The entries of the files in `LARP_SITES_LOCAL` (`<16 hex digits>.sites`, the program's hash),
    /// in the order of their hashes: at most [`MAX`], none for a program `listed` already.
    pub(super) fn load(listed: &dyn Fn(u64) -> bool) -> Vec<Entry> {
        let Some(dir) = std::env::var_os("LARP_SITES_LOCAL").filter(|d| !d.is_empty()) else { return Vec::new() };
        let Ok(read) = std::fs::read_dir(&dir) else {
            eprintln!("RT-LOCAL: LARP_SITES_LOCAL: the folder {} cannot be read", std::path::Path::new(&dir).display());
            return Vec::new();
        };
        let mut files: Vec<(u64, std::path::PathBuf)> = read
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "sites"))
            .filter_map(|p| {
                let stem = p.file_stem()?.to_str()?.to_string();
                (stem.len() == 16).then(|| u64::from_str_radix(&stem, 16).ok()).flatten().map(|h| (h, p))
            })
            .collect();
        files.sort();
        let mut out: Vec<Entry> = Vec::new();
        for (h, path) in files {
            if listed(h) {
                eprintln!("RT-LOCAL {h:016x}: not read: the program is in the table");
                continue;
            }
            if out.len() == MAX {
                eprintln!("RT-LOCAL {h:016x}: not read: {MAX} entries from files already");
                continue;
            }
            match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| parse(&t)) {
                Ok(e) if e.hash == h => {
                    eprintln!("RT-LOCAL {h:016x}: {} sites read from {}", e.sites.len(), path.display());
                    out.push(e);
                }
                Ok(e) => eprintln!("RT-LOCAL {h:016x}: not read: the file's entry is for {:016x}", e.hash),
                Err(why) => eprintln!("RT-LOCAL {h:016x}: not read: {why}"),
            }
        }
        out
    }

    /// Writes an entry's text (the finder's, accepted by the checker) to `LARP_SITES_WRITE`, where
    /// that names a folder: `<hash>.sites`.
    pub(super) fn write(hash: u64, text: &str, notes: &[String]) {
        let Some(dir) = std::env::var_os("LARP_SITES_WRITE").filter(|d| !d.is_empty()) else { return };
        let dir = std::path::PathBuf::from(dir);
        let mut t = String::from("// An entry of larp's sites table for one program, as the site finder read it from this\n// computer's own copy of the program (LARP_SITES_DERIVE=1, LARP_SITES_WRITE). Data only; the\n// translator checks it against the program before it uses it (LARP_SITES_LOCAL).\n");
        for n in notes {
            t.push_str("// ");
            t.push_str(n);
            t.push('\n');
        }
        t.push_str(text.trim_end().trim_end_matches(','));
        t.push('\n');
        let path = dir.join(format!("{hash:016x}.sites"));
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, t)) {
            eprintln!("RT-LOCAL {hash:016x}: not written to {}: {e}", path.display());
        }
        // (an earlier run's refusal no longer stands)
        let _ = std::fs::remove_file(dir.join(format!("{hash:016x}.refused.txt")));
    }

    /// Where the finder's entry for a program is not accepted: why, to `<hash>.refused.txt` in
    /// `LARP_SITES_WRITE` (the program is then translated with its walks; an entry an earlier run
    /// wrote for it is taken away, since this run's finder no longer stands behind it).
    pub(super) fn refused(hash: u64, why: &[String]) {
        let Some(dir) = std::env::var_os("LARP_SITES_WRITE").filter(|d| !d.is_empty()) else { return };
        let dir = std::path::PathBuf::from(dir);
        let mut t = format!("The site finder's entry for program {hash:016x} was not accepted, so no entry was written and the\nprogram keeps its own traversal (translated with its walks).\n\n");
        for l in why {
            t.push_str(l);
            t.push('\n');
        }
        let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(format!("{hash:016x}.refused.txt")), t));
        let _ = std::fs::remove_file(dir.join(format!("{hash:016x}.sites")));
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Every listed entry, written as the finder writes an entry and read back, is the entry.
        #[test]
        fn listed_entries_round_trip() {
            for e in super::super::LISTED {
                let text = super::super::derive::rust(e);
                let back = parse(&text).unwrap_or_else(|why| panic!("{:016x}: {why}", e.hash));
                assert_eq!(back.hash, e.hash);
                assert_eq!((back.unread, back.own_lanes, back.unrolled), (e.unread, e.own_lanes, e.unrolled), "{:016x}", e.hash);
                assert_eq!(format!("{:?}", back.sites), format!("{:?}", e.sites), "{:016x}", e.hash);
            }
        }

        /// The table's own files (flag names, lists an item a line, comments) read as the entries
        /// they are: a file of the table and a file `LARP_SITES_LOCAL` reads are one format.
        #[test]
        fn the_tables_files_read_as_their_entries() {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/emit/sites/table");
            let mut read = 0;
            for file in std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()) {
                let text = std::fs::read_to_string(&file).unwrap();
                let back = parse(&text).unwrap_or_else(|why| panic!("{}: {why}", file.display()));
                let e = super::super::LISTED.iter().find(|e| e.hash == back.hash).unwrap_or_else(|| panic!("{}: not listed", file.display()));
                assert_eq!((back.unread, back.own_lanes, back.unrolled), (e.unread, e.own_lanes, e.unrolled), "{}", file.display());
                assert_eq!(format!("{:?}", back.sites), format!("{:?}", e.sites), "{}", file.display());
                read += 1;
            }
            assert_eq!(read, super::super::LISTED.len());
        }

        /// A text that is not an entry is refused with a reason, not read in part.
        #[test]
        fn broken_text_is_refused() {
            let text = super::super::derive::rust(&super::super::LISTED[0]);
            assert!(parse("").is_err());
        assert!(number("1 << 64").is_err());
        assert!(field("Field::ObjectToWorld(12)").is_err());
        assert!(field("Field::TriangleVertex(256)").is_err());
            assert!(parse(&text.replace("Meaning::Hit", "Meaning::Hot")).is_err());
            assert!(parse(&text[..text.len() / 2]).is_err());
            let without_flags: String = text.lines().filter(|l| !l.trim_start().starts_with("flags:")).collect::<Vec<_>>().join("\n");
            assert!(parse(&without_flags).is_err());
        }
    }
}


/// Programs in the table.
pub const PROGRAMS: usize = ENTRIES.len() + local::MAX;

/// Host structure views a program may query: the root SRVs [`SLOT_RTAS`]`..+RTAS_VIEWS`.
pub const RTAS_VIEWS: u8 = 4;
/// The root SRV `t<SLOT_RTAS + k>` in `ROOT_CBV_SPACE` for the kth distinct
/// table descriptor in site order. Repeated loads of one descriptor share
/// a slot. The table slot and dword come from the user-data dword of kind
/// [`USER_RTAS`]` + k` (the shader does not read the dword).
pub const SLOT_RTAS: u8 = 248;
/// The root UAV `u<SLOT_INSTANCES + k>` in `ROOT_CBV_SPACE`, read only: the instance array of
/// the host top level bound at `t<SLOT_RTAS + k>` (`larp-gpu` `rt`: per instance index, the
/// byte offset in [`SLOT_POOL`] of the copy of its bottom level's positions, or all ones),
/// which a site that gives the committed triangle's corners reads ([`Field::TriangleVertex`]).
pub const SLOT_INSTANCES: u8 = SLOT_RTAS;
/// The root UAV `u<SLOT_POOL>` in `ROOT_CBV_SPACE`, read only: the pool of the host bottom
/// levels' copies of their triangles' positions (`larp-gpu` `rt`, `Range`).
pub const SLOT_POOL: u8 = 254;
/// The root UAV `u<SLOT_RT_COUNTS>`: four dwords per site at the site's ordinal in the table
/// times 4 ([`counter_site`]), where a site with a candidate body (diagnostics builds)
/// counts the lanes that traced, the candidates, the commits and the lanes that left with a
/// hit ([`has_body`]). A site without one counts nothing.
pub const SLOT_RT_COUNTS: u8 = 252;
/// Dwords of the [`SLOT_RT_COUNTS`] buffer: four for each of up to 512 site ordinals (the
/// table's sites, all programs; a test holds the table to it).
pub const RT_COUNTS: u32 = 4 * 512;
/// Spare VGPRs a program with a candidate body takes once, shared by its sites (each uses them
/// only from its loop head to its X'): the proceed flag and the candidate's field registers.
/// Each group of sites (or lone site) with committed field loads takes [`FIELD_REGS`] more
/// for its committed fields ([`check_all`]).
pub(crate) const SHARED_SPARES: u8 = CANDIDATE_FIELDS + FIELD_REGS;
/// The samples of the committed hits, in the [`SLOT_RT_COUNTS`] buffer from this dword
/// (after the counters and the instance pass's misses): for each of the first
/// [`SAMPLE_SITES`] sites by ordinal, [`SITE_SAMPLES`] dwords: the count of lanes that left
/// a site with a candidate body with a hit, then up to [`SAMPLES_KEPT`] records of
/// [`SAMPLE_DWORDS`], the first such lanes since the host last read and cleared the count. A
/// record: origin x y z, direction x y z, t min, t max, then of the committed hit t,
/// instance index, instance ID, geometry index, primitive index, front face (1 or 0), then
/// two dwords 0 (a record is stored in fours).
pub const SAMPLES_AT: u32 = RT_COUNTS + 4;
pub const SAMPLE_SITES: u32 = 16;
pub const SAMPLE_DWORDS: u32 = 16;
pub const SAMPLES_KEPT: u32 = 16;
pub const SITE_SAMPLES: u32 = 1 + SAMPLES_KEPT * SAMPLE_DWORDS;
/// Dwords of the samples.
pub const SAMPLES: u32 = SAMPLE_SITES * SITE_SAMPLES;
/// `RootType::Other` code: see [`SLOT_RTAS`].
pub const USER_RTAS: u32 = 0x105;

/// Of the site with ordinal `n` (its counters' place), for the host's report: the program's
/// hash, the site's place among the program's sites, the program's number of sites, and the
/// site's entry offset.
pub fn counter_site(n: usize) -> Option<(u64, usize, usize, usize)> {
    table()
        .iter()
        .flat_map(|e| e.sites.iter().enumerate().map(move |(k, s)| (e.hash, k, e.sites.len(), s.entry)))
        .nth(n)
}

/// Whether the site with ordinal `n` has a candidate body its query runs (not one query at
/// E, [`Site::opaque_query`]): only such a site has counters and samples in
/// [`SLOT_RT_COUNTS`].
pub fn has_body(n: usize) -> bool {
    site(n as u32).is_some_and(|s| !s.opaque_query())
}

/// Sites in the table, all programs.
pub fn sites_listed() -> usize {
    table().iter().map(|e| e.sites.len()).sum()
}

/// Whether the program with this hash (as logs name it) has sites in the table.
pub fn listed(hash: u64) -> bool {
    table().iter().any(|e| e.hash == hash)
}

/// Whether the program with this hash has a site with a candidate body: its translation
/// counts in diagnostics builds ([`counted`]).
pub fn has_bodies(hash: u64) -> bool {
    table().iter().any(|e| e.hash == hash && e.sites.iter().any(|s| !s.opaque_query()))
}

/// The place in the table (below [`PROGRAMS`]) of the program with this hash.
pub fn program(hash: u64) -> Option<usize> {
    table().iter().position(|e| e.hash == hash)
}

/// The hash of the program at place `k` in the table.
pub fn program_hash(k: usize) -> Option<u64> {
    table().get(k).map(|e| e.hash)
}

/// The site with ordinal `n`.
pub(crate) fn site(n: u32) -> Option<&'static Site> {
    table().iter().flat_map(|e| e.sites.iter()).nth(n as usize)
}

/// The structure view of the site with ordinal `n`: the place of its view load among the
/// distinct view loads of its program's sites, in table order. For the host's counts and
/// samples (diagnostics builds) only: the translation numbers the views by descriptor
/// ([`view_descriptors`]), which a program that reloads one descriptor before each walk
/// traces as one; this numbering then counts its loads apart. None for a site whose view
/// comes from the view heap ([`Site::heap_view`]), which no structure slot binds.
pub fn view_slot(n: u32) -> Option<u32> {
    let mut first = 0;
    for e in table() {
        let len = e.sites.len() as u32;
        if n < first + len {
            let views = program_views(e.sites);
            return views.iter().take(usize::from(RTAS_VIEWS))
                .position(|&v| v == e.sites[(n - first) as usize].view)
                .map(|k| k as u32);
        }
        first += len;
    }
    None
}

/// The distinct view loads of a program's sites, in table order, but those from the view heap.
fn program_views(sites: &[Site]) -> Vec<usize> {
    let mut views: Vec<usize> = Vec::new();
    for s in sites.iter().filter(|s| !s.heap_view()) {
        if !views.contains(&s.view) {
            views.push(s.view);
        }
    }
    views
}

/// The distinct structure views a program's sites trace from tables, in table order: a view load's
/// descriptor as resource tracking finds it (its root parameter and byte offset: a program
/// that loads one descriptor again before each walk traces one view), or, where it is not
/// found at a fixed place, the load itself. The lowering numbers the views the same way, by
/// the descriptor's root slot and dword ([`crate::emit`]'s ray queries).
fn view_descriptors(sites: &[Site], p: &Program, res: Option<&crate::resource::Resources>) -> Vec<(usize, u32)> {
    let mut out: Vec<(usize, u32)> = Vec::new();
    // (a view from the view heap takes no structure slot)
    for site in sites.iter().filter(|s| !s.heap_view()) {
        let found = unique_inst(p, site.view)
            .and_then(|at| res?.scalar.iter().find(|s| s.0 == at).map(|s| s.1))
            .filter(|a| a.dynamic.is_none())
            .map(|a| (a.param, a.offset));
        // (not found: the load's own offset, as a place no descriptor has)
        let key = found.unwrap_or((usize::MAX - 1, site.view as u32));
        if !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

/// The program's sites and the ordinal of its first, for the site with ordinal `n`.
pub(crate) fn program_of(n: u32) -> Option<(u32, &'static [Site])> {
    let mut first = 0;
    for e in table() {
        let len = e.sites.len() as u32;
        if n < first + len {
            return Some((first, e.sites));
        }
        first += len;
    }
    None
}

/// Whether root SRV `slot` is one of the host structures ([`SLOT_RTAS`]).
pub fn is_rtas_slot(slot: u8) -> bool {
    (SLOT_RTAS..SLOT_RTAS + RTAS_VIEWS).contains(&slot)
}

/// The ordinal of the first site of the program with this hash.
pub(super) fn first_ordinal(hash: u64) -> u32 {
    table().iter().take_while(|e| e.hash != hash).map(|e| e.sites.len() as u32).sum()
}

/// Of [`crate::emit::rules_for`]: the sites of the program with this hash as [`plan`] finds
/// them, every field, and in diagnostics builds the ordinal of its first site, which places
/// its counters and samples in the translation ([`SLOT_RT_COUNTS`]) and follows from the
/// entries before it (a release build reads an ordinal only to find the site again). Whether the
/// program is listed.
pub(super) fn feed(hash: u64, f: &mut super::by_hash::Feed) -> bool {
    let Some(Entry { hash: _, unread, own_lanes, unrolled, sites }) = table().iter().find(|e| e.hash == hash) else {
        return false;
    };
    // Shared spare registers, lane flags and groups.
    f.u64(7);
    f.list(sites, feed_site);
    // (the registers left unread, the lanes' own reads and the loops taken pass by pass: none
    // in most entries, then nothing is fed)
    let more = !own_lanes.is_empty() || !unrolled.is_empty();
    if !unread.is_empty() || more {
        f.list(unread, |f, &r| f.u8(r));
    }
    if more {
        f.list(own_lanes, |f, &at| f.usize(at));
        f.list(unrolled, |f, &at| f.usize(at));
    }
    if counted() {
        f.u32(first_ordinal(hash));
    }
    true
}

fn feed_site(f: &mut super::by_hash::Feed, s: &Site) {
    let Site { entry, exit, test, bottom, ray, view, roots, flags, lane_flags, mask, tmin, outputs, loads, body, group } = s;
    let at = |f: &mut super::by_hash::Feed, at: &Option<usize>| match at {
        None => f.u64(0),
        Some(at) => {
            f.u64(1);
            f.usize(*at);
        }
    };
    let meaning = |m: Meaning| match m {
        Meaning::Hit => 0,
        Meaning::Instance => 1,
        Meaning::Zero => 2,
        Meaning::CommittedTOrEntry => 3,
        Meaning::T => 4,
        Meaning::HitKind => 5,
        Meaning::BaryI => 6,
        Meaning::BaryJ => 7,
        Meaning::Offset => 8,
        Meaning::Stack => 9,
        Meaning::Facing => 10,
    };
    let field = |x: Field| match x {
        Field::InstanceId => 0,
        Field::Contribution => 1,
        Field::Base => 2,
        Field::InstanceIndex => 3,
        Field::Geometry => 4,
        Field::Primitive => 5,
        Field::TriangleOrder => 6,
        Field::Scale => 7,
        Field::ObjectToWorld(k) => 0x100 | u64::from(k),
        Field::TriangleVertex(k) => 0x200 | u64::from(k),
    };
    f.usize(*entry);
    f.usize(*exit);
    f.usize(*test);
    at(f, bottom);
    // (a ray with an SGPR element: below)
    f.list(ray, |f, &r| f.u8(r as u8));
    f.usize(*view);
    f.list(roots, |f, &r| f.usize(r));
    f.u32(*flags);
    at(f, &lane_flags.map(usize::from));
    f.u32(*mask);
    match *tmin {
        Tmin::Const(t) => {
            f.u64(0);
            f.u32(t.to_bits());
        }
        Tmin::Reg { reg, test } => {
            f.u64(1);
            f.u8(reg);
            f.usize(test);
        }
    }
    f.list(outputs, |f, &(r, m)| {
        f.u8(r);
        f.u64(meaning(m));
    });
    f.list(loads, |f, &(at, x)| {
        f.usize(at);
        f.u64(field(x));
    });
    match body {
        None => f.u64(0),
        Some(Body { c, j, decision, commit, candidates, loads, scalars }) => {
            f.u64(1);
            f.usize(*c);
            f.usize(*j);
            f.u8(*decision);
            match *commit {
                Commit::Eq(v) => {
                    f.u64(0);
                    f.u32(v);
                }
                Commit::Ne(v) => {
                    f.u64(1);
                    f.u32(v);
                }
            }
            f.list(candidates, |f, &(r, m)| {
                f.u8(r);
                f.u64(meaning(m));
            });
            f.list(loads, |f, &(at, x)| {
                f.usize(at);
                f.u64(field(x));
            });
            f.list(scalars, |f, &(r, m)| {
                f.u8(r);
                f.u64(meaning(m));
            });
        }
    }
    f.list(group, |f, &k| f.usize(k));
    if ray.iter().any(|&r| r & RAY_SGPR != 0) {
        f.u64(u64::from(RAY_SGPR));
        f.list(ray, |f, &r| f.u64(u64::from(r)));
    }
}

/// What a synthetic instruction does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The query, at E: writes the outputs (lanes in EXEC).
    Query,
    /// At the program's start (a program with a candidate body), once: the spare registers
    /// (the shared ones and every committed field block) 0 in every lane.
    Init,
    /// A site with a candidate body, at E: allocates the query and traces the ray in the
    /// lanes in EXEC whose ray is valid; writes nothing.
    Trace,
    /// At the loop head P: the proceed flag ([`PROCEED`]) 1 where the query has a
    /// candidate (only in lanes that traced), else 0, in every lane.
    Proceed,
    /// At P', the edge into the body: the candidate registers and the candidate's field
    /// registers ([`CANDIDATE_FIELDS`]).
    Candidate,
    /// At J: `CommitNonOpaqueTriangleHit` where the decision register holds the commit
    /// value, under J's guard.
    Commit,
    /// At X', the edge out of the loop to X: the committed outputs and the committed
    /// field registers (from [`Synthetic::fields`]).
    Committed,
}

/// The `v_nop` word and the mark after it: an instruction of ours, never decoded from code.
const VNOP: u32 = 0x7E00_0000;
const MARK: u32 = 0x5254_4851;

/// The shared registers hold the proceed flag, the candidate count, then the candidate fields
/// in [`Field::slot`] order. The committed field blocks follow
/// them.
pub(crate) const PROCEED: u8 = 0;
pub(crate) const CANDIDATE_FIELDS: u8 = 2;

/// A synthetic instruction ([`Kind`]) of site `site` (ordinal), with the first of the
/// program's shared spare registers and the first of the committed field registers it writes:
/// its group's block where the group has committed field loads, else the shared candidate
/// field registers, which nothing reads after X' (the next site's P' writes them before its
/// body reads them). For [`Kind::Init`], `fields` is the number of spare registers from
/// `spare` (shared and committed blocks) it sets to 0.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Synthetic {
    pub kind: Kind,
    pub site: u32,
    pub spare: u8,
    pub fields: u8,
}

const KINDS: [Kind; 7] = [
    Kind::Query,
    Kind::Init,
    Kind::Trace,
    Kind::Proceed,
    Kind::Candidate,
    Kind::Commit,
    Kind::Committed,
];

impl Synthetic {
    /// The synthetic instruction `inst` is, if it is one.
    pub(crate) fn of(inst: &Instruction) -> Option<Synthetic> {
        let w = &inst.words;
        if w.len() != 6 || w[0] != VNOP || w[1] != MARK {
            return None;
        }
        let kind = *KINDS.get(w[2] as usize)?;
        Some(Synthetic { kind, site: w[3], spare: w[4] as u8, fields: w[5] as u8 })
    }

    fn machine(self, offset: usize) -> Instruction {
        let kind = KINDS.iter().position(|&k| k == self.kind).expect("listed") as u32;
        Instruction {
            offset,
            encoding: Encoding::Vop1,
            opcode: 0,
            words: vec![VNOP, MARK, kind, self.site, u32::from(self.spare), u32::from(self.fields)],
        }
    }

    /// The proceed flag of a site with a candidate body.
    pub(crate) fn proceed(self) -> Reg {
        Reg::V(self.spare + PROCEED)
    }

    /// Candidate count carried through the synthetic Proceed loop.
    pub(crate) fn proceed_count(self) -> Reg {
        Reg::V(self.spare + PROCEED + 1)
    }

    /// The candidate's field registers.
    pub(crate) fn candidate_fields(self) -> Vec<Reg> {
        (0..FIELD_REGS).map(|k| Reg::V(self.spare + CANDIDATE_FIELDS + k)).collect()
    }

    /// The committed hit's field registers ([`Site::committed_field_count`]).
    pub(crate) fn committed_fields(self) -> Vec<Reg> {
        let count = site(self.site).map_or(FIELD_REGS, Site::committed_field_count);
        (0..count).map(|k| Reg::V(self.fields + k)).collect()
    }

    /// Of [`Kind::Init`]: the spare registers it sets, `fields` of them from [`Self::spare`]
    /// (the shared flag, count and candidate fields, then the committed field blocks).
    pub(crate) fn spares(self) -> Vec<Reg> {
        (0..self.fields).map(|k| Reg::V(self.spare + k)).collect()
    }

    /// Registers read and written (the IR's effects; a VGPR written is read too, for the
    /// lanes that keep it).
    pub(crate) fn effects(self, lanes: u8) -> (Vec<Reg>, Vec<Reg>) {
        let Some(site) = site(self.site) else { return (Vec::new(), Vec::new()) };
        let outputs = || site.outputs.iter().map(|o| Reg::V(o.0));
        let committed = || outputs().chain(self.committed_fields()).collect::<Vec<_>>();
        let reads_and = |w: &[Reg]| -> Vec<Reg> { self.operand_reads(lanes).into_iter().chain(w.iter().copied()).collect() };
        let (reads, writes) = match self.kind {
            Kind::Query if site.extended_fields() => {
                let writes = committed();
                (reads_and(&writes), writes)
            }
            Kind::Query => {
                let writes: Vec<_> = outputs().collect();
                (reads_and(&writes), writes)
            }
            // These definitions are unconditional. They never need their previous SSA value.
            Kind::Init => (Vec::new(), self.spares()),
            Kind::Trace => (self.operand_reads(lanes), vec![self.proceed_count()]),
            Kind::Commit => (self.operand_reads(lanes), Vec::new()),
            Kind::Proceed => (reads_and(&[self.proceed()]), vec![self.proceed(), self.proceed_count()]),
            Kind::Candidate => {
                let writes: Vec<_> = site.body.iter()
                    .flat_map(|b| b.candidates.iter().map(|c| Reg::V(c.0)).chain(b.scalars.iter().map(|c| Reg::S(c.0))))
                    .chain(self.candidate_fields())
                    .collect();
                (reads_and(&writes), writes)
            }
            Kind::Committed => {
                let writes = committed();
                (reads_and(&writes), writes)
            }
        };
        (dedup(reads), writes)
    }

    /// [`crate::ir::operand_reads`]: its reads without the old value of a register it
    /// only writes.
    pub(crate) fn operand_reads(self, lanes: u8) -> Vec<Reg> {
        let Some(site) = site(self.site) else { return Vec::new() };
        let exec = (0..lanes).map(|i| Reg::S(EXEC + i));
        match self.kind {
            Kind::Query => dedup(site.inputs().into_iter().chain(exec).collect()),
            Kind::Init => Vec::new(),
            Kind::Trace => dedup(site.ray_inputs().into_iter().chain(exec).collect()),
            Kind::Proceed => exec.chain([self.proceed_count()]).collect(),
            Kind::Candidate => exec.collect(),
            Kind::Commit => {
                let decision = site.body.as_ref().map(|b| Reg::V(b.decision));
                dedup(decision.into_iter().chain(exec).collect())
            }
            Kind::Committed => dedup(site.entry_outputs().into_iter().chain(exec).collect()),
        }
    }

    fn inst(self, offset: usize, wave64: bool) -> Inst {
        let machine = self.machine(offset);
        let fields = machine.fields(wave64);
        let (reads, writes) = self.effects(1 + u8::from(wave64));
        Inst {
            machine,
            fields,
            reads: reads.into_iter().map(|r| (r, crate::ir::NONE)).collect(),
            writes: writes.into_iter().map(|r| (r, crate::ir::NONE)).collect(),
        }
    }
}

/// One site as [`plan`] verified it.
#[derive(Debug)]
struct Planned {
    ordinal: u32,
    site: &'static Site,
    /// The first of the program's shared spare registers ([`SHARED_SPARES`]).
    spare: u8,
    /// The first committed field register it writes: its group's block, or where the group
    /// lists no committed field load the shared candidate field registers ([`Synthetic`]).
    fields: u8,
    /// Its E and X blocks and its body, in the program as decoded.
    e: usize,
    x: usize,
    body: Option<Range>,
    /// The scalar register that keeps VCC from E to X' ([`vcc_keeper`]).
    vcc: Option<u8>,
    /// For a body run once per instance ([`Range::waterfall`]): the scalar registers of its
    /// loop ([`waterfall_sgprs`]): EXEC saved, the lanes left, the instance, its lanes.
    waterfall: Option<[u8; 4]>,
}

impl Planned {
    fn synthetic(&self, kind: Kind) -> Synthetic {
        Synthetic { kind, site: self.ordinal, spare: self.spare, fields: self.fields }
    }
}

/// What [`plan`] verified: the sites to substitute.
#[derive(Debug)]
pub(crate) struct Plan {
    sites: Vec<Planned>,
    /// Spare VGPRs taken from the first site's [`Planned::spare`] ([`spares_of`]): 0 for a
    /// program without a candidate body.
    spares: u8,
}

impl Plan {
    /// Sites substituted.
    pub(crate) fn len(&self) -> usize {
        self.sites.len()
    }

    /// How the sites are substituted, for the log line.
    fn mode(&self) -> &'static str {
        if counted() && self.sites.iter().any(|s| !s.site.opaque_query()) {
            "in place of the walks (with candidate bodies; counted)"
        } else {
            "in place of the walks"
        }
    }
}

/// The sites of the program with this hash, checked against `p` (the program as decoded,
/// without substitution, whose resources `native` describes): `None` when the program is not
/// listed; otherwise the plan, or the name of the first check that failed.
/// With the plan, the program it is for where that is not `p`: `p` with the entry's loops
/// taken pass by pass ([`unrolled`]).
pub(crate) fn plan(hash: u64, native: &crate::NativeProgram, p: &Program) -> Option<Result<(Plan, Option<Program>), String>> {
    let entry = table().iter().find(|e| e.hash == hash)?;
    let unrolled = match unrolled(entry, p) {
        Ok(u) => u,
        Err(why) => return Some(Err(why)),
    };
    Some(check_all(entry, native, unrolled.as_ref().unwrap_or(p)).map(|plan| (plan, unrolled)))
}

/// A body's instructions in the program as built: from C (block, index) up to J, which is
/// not one of them.
#[derive(Debug, Clone)]
struct Range {
    c: (usize, usize),
    j: (usize, usize),
    /// The blocks holding body instructions (C's and J's among them).
    blocks: Vec<bool>,
    /// The body does scalar work on what it reads of the candidate (scalar loads,
    /// `v_readfirstlane_b32`) in the 32-bit form: on the console the lanes in it are at one
    /// instance, so the substitution runs it once for each instance its lanes' candidates
    /// are in, the lanes of that instance together ([`body_loop`]). In the 64-bit form each
    /// lane's walk is at its own instance, and the console runs the body with every lane
    /// that has a candidate at once, as the query's loop does: never by instance.
    waterfall: bool,
}

impl Range {
    fn contains(&self, b: usize, i: usize) -> bool {
        self.blocks[b] && (b != self.c.0 || i >= self.c.1) && (b != self.j.0 || i < self.j.1)
    }

    /// Whether the phis of block `b` are the body's: C's block is entered from the walk.
    fn phis(&self, b: usize) -> bool {
        self.blocks[b] && b != self.c.0
    }
}

/// A site in the program as built: its E and X blocks, and its body's instructions.
struct End<'a> {
    e: usize,
    x: usize,
    site: &'a Site,
    body: Option<Range>,
    /// The substitution keeps VCC around the loop ([`vcc_keeper`]).
    vcc_kept: bool,
}

// Tequila keeps heap-selected acceleration structures alive only for replacement
// shaders. Its resource tracker also lacks the per-lane descriptor reads required
// by own_lanes. Reject the entire entry, including files from LARP_SITES_LOCAL.
fn host_compatible(entry: &Entry) -> Result<(), String> {
    if entry.sites.iter().any(Site::heap_view) {
        return Err("a heap-selected structure requires host lifetime tracking".into());
    }
    if !entry.own_lanes.is_empty() {
        return Err("a candidate requires lane-local v_readfirstlane_b32 lowering".into());
    }
    const SUPPORTED: u32 = FORCE_OPAQUE | FORCE_NON_OPAQUE | ACCEPT_FIRST_HIT_AND_END_SEARCH
        | CULL_BACK_FACING_TRIANGLES | CULL_FRONT_FACING_TRIANGLES | CULL_NON_OPAQUE
        | SKIP_PROCEDURAL_PRIMITIVES;
    for site in entry.sites {
        let conflicting = |pair| site.flags & pair == pair;
        if site.flags & !SUPPORTED != 0
            || conflicting(FORCE_OPAQUE | FORCE_NON_OPAQUE)
            || conflicting(CULL_BACK_FACING_TRIANGLES | CULL_FRONT_FACING_TRIANGLES)
            || conflicting(FORCE_OPAQUE | CULL_NON_OPAQUE)
            || conflicting(FORCE_NON_OPAQUE | CULL_NON_OPAQUE)
        {
            return Err(format!("unsupported ray flags {:#x}", site.flags));
        }
        if site.mask & !(MASK_SGPR | 0xff) != 0
            || (site.mask & MASK_SGPR != 0 && site.mask as u8 >= crate::ir::VCC)
        {
            return Err(format!("invalid instance mask {:#x}", site.mask));
        }
    }
    Ok(())
}

fn check_all(entry: &Entry, native: &crate::NativeProgram, p: &Program) -> Result<Plan, String> {
    host_compatible(entry)?;
    if p.wave64
        && let crate::native::StageIo::Cs(cs) = &native.io
    {
        whole_waves(cs.threads.iter().product())?;
    }
    let first = first_ordinal(entry.hash);
    group_check(entry.sites)?;
    // Spare VGPRs: above every register the program names.
    let spare = p.vgprs.max(highest_vgpr(p).map_or(0, |v| u16::from(v) + 1));
    let (field_blocks, reserved) = spares_of(entry.sites, spare)?;
    let st = crate::structure::structure(p).map_err(|e| format!("structurisation: {e}"))?;
    // The resources as the program translates with its walks (its per-lane loops proven
    // there are lowered as one pass). Untracked, none is taken as proven.
    let res = crate::resource::track(p, &native.layout, native.stage, Some(&st)).ok();
    let mut sites: Vec<Planned> = Vec::new();
    let mut walks: Vec<Vec<bool>> = Vec::new();
    let mut ranges: Vec<Option<Range>> = Vec::new();
    for (k, site) in entry.sites.iter().enumerate() {
        let at = |why: String| format!("site {k} (E {:#x}): {why}", site.entry);
        let w = check_site(site, p).map_err(at)?;
        meanings_check(site).map_err(at)?;
        let range = match &site.body {
            Some(body) => Some(check_body(site, body, p, &w, entry.own_lanes).map_err(at)?),
            None => None,
        };
        if p.wave64
            && let Some(r) = range.as_ref().filter(|_| !site.opaque_query())
        {
            let own = res.as_ref().map_or(&[][..], |r| &r.waterfall.reads[..]);
            wave64_body_check(p, r, own, entry.own_lanes).map_err(at)?;
        }
        let vcc = match &range {
            Some(r) if !site.opaque_query() => vcc_keeper(p, &w, r).map_err(at)?,
            _ => None,
        };
        let waterfall = match &range {
            Some(r) if r.waterfall => Some(waterfall_sgprs(p, &w, r, vcc).map_err(at)?),
            _ => None,
        };
        walks.push(w);
        ranges.push(range.clone());
        let (e, x) = (block_at(p, site.entry).unwrap_or(0), block_at(p, site.exit).unwrap_or(0));
        sites.push(Planned {
            ordinal: first + k as u32,
            site,
            spare: spare as u8,
            fields: field_blocks[k],
            e,
            x,
            body: range,
            vcc,
            waterfall,
        });
    }
    // Each of the lanes' own reads the entry lists is one in a candidate body the lowering
    // emits (where [`own_lane_check`] proved it): run once per instance, or per lane.
    let emitted = |b: usize, i: usize| {
        entry.sites.iter().zip(&ranges).any(|(s, r)| !s.opaque_query() && r.as_ref().is_some_and(|r| r.contains(b, i)))
    };
    for &o in entry.own_lanes {
        let inside = unique_inst(p, o).is_some_and(|(b, i)| emitted(b, i));
        // (not at C, where the substitution puts reads of its own)
        let at_c = entry.sites.iter().filter_map(|s| s.body.as_ref()).any(|b| b.c == o);
        if !inside || at_c {
            return Err(format!("the lane's own read listed at {o:#x} is not one in a candidate body"));
        }
    }
    // Two sites must not share blocks.
    for a in 0..walks.len() {
        for b in a + 1..walks.len() {
            if walks[a].iter().zip(&walks[b]).any(|(x, y)| *x && *y) {
                return Err(format!("sites {a} and {b}: the walks overlap"));
            }
        }
    }
    let ends: Vec<End> = entry
        .sites
        .iter()
        .zip(&ranges)
        .zip(&sites)
        .map(|((site, body), planned)| End {
            e: block_at(p, site.entry).unwrap_or(0),
            x: block_at(p, site.exit).unwrap_or(0),
            site,
            body: body.clone(),
            // (one query at E writes no VCC)
            vcc_kept: planned.vcc.is_some() || site.opaque_query(),
        })
        .collect();
    // EXEC at X as the query leaves it.
    for (k, (w, end)) in walks.iter().zip(&ends).enumerate() {
        if !exec_kept(p, w, end.e, end.x) {
            return Err(format!(
                "site {k} (E {:#x}): EXEC at X: X does not set it and the walk may leave it other than at E",
                end.site.entry
            ));
        }
    }
    if view_descriptors(entry.sites, p, res.as_ref()).len() > usize::from(RTAS_VIEWS) {
        return Err(format!("more structure views than the {RTAS_VIEWS} structure slots"));
    }
    let mut lanes = Lanes::new(p, &st, res.as_ref())?;
    lanes.set_walks(&walks);
    // A body run once per instance reads, by each `v_readfirstlane_b32`, a value alike in
    // every lane it runs in ([`first_lane_check`]): each lane's own.
    for range in ranges.iter().flatten().filter(|r| r.waterfall) {
        for (b, block) in p.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                if range.contains(b, i) && inst.name() == "v_readfirstlane_b32" {
                    lanes.own.extend(inst.writes.iter().map(|w| w.1));
                }
            }
        }
    }
    // The reads the entry makes each lane's own, in any body (checked above): each lane's own.
    for &o in entry.own_lanes {
        if let Some((b, i)) = unique_inst(p, o) {
            lanes.own.extend(p.blocks[b].insts[i].writes.iter().map(|w| w.1));
        }
    }
    let checked = lane_checks(entry, p, &mut lanes, &walks, &ends, &ranges);
    // (a condition built after the table of nodes filled up is wrong, and may have let a
    // check pass or fail)
    if lanes.b.overflowed() {
        return Err(TOO_LARGE.into());
    }
    checked?;
    Ok(Plan { sites, spares: reserved })
}

/// Whether the site writes committed field registers: one with a candidate body (at X', or its
/// query at E where it gives extended fields), or one query at E that gives extended fields
/// ([`Site::extended_fields`]). A site without a body that gives none writes none.
fn writes_fields(site: &Site) -> bool {
    site.body.is_some() || site.extended_fields()
}

/// The groups ([`Site::group`]): each names other sites of the program, each of which names
/// the same group; where a group lists committed field loads, every site of it writes
/// committed field registers ([`writes_fields`]).
fn group_check(sites: &[Site]) -> Result<(), String> {
    for (k, site) in sites.iter().enumerate() {
        let at = |why: &str| format!("site {k} (E {:#x}): group: {why}", site.entry);
        if site.group.contains(&k) {
            return Err(at("it names itself"));
        }
        let g = site.members(k);
        if g.len() != site.group.len() + 1 {
            return Err(at("a site named twice"));
        }
        for &m in site.group {
            let Some(other) = sites.get(m) else {
                return Err(at("a site the program does not have"));
            };
            if other.members(m) != g {
                return Err(at("another site of it names another group"));
            }
        }
        // (a site without a body that gives extended fields writes them all at its query at E)
        if g.iter().any(|&m| !sites[m].loads.is_empty()) && g.iter().any(|&m| !writes_fields(&sites[m])) {
            return Err(at("committed field loads with a site that writes no field registers (no candidate body, no extended fields)"));
        }
        // (the group's block holds one set of committed fields)
        if g.iter().any(|&m| sites[m].extended_fields() != site.extended_fields()) {
            return Err(at("one site gives extended fields and another does not"));
        }
    }
    Ok(())
}

/// The spare VGPRs of a program whose registers end below `base`: for each site the first of
/// the committed field registers it writes ([`Planned::fields`]), and how many registers from
/// `base` the substitution takes. A program with a candidate body takes [`SHARED_SPARES`]
/// from `base`, and each group (or lone site) that lists committed field loads a block of
/// [`FIELD_REGS`] after them; a group that lists none writes its committed fields into the
/// shared candidate field registers. A group that gives extended fields
/// ([`Site::extended_fields`]) takes a block of [`EXTENDED_FIELD_REGS`], whether or not it
/// lists loads, and a program with one takes the shared registers too. Nothing past v255.
fn spares_of(sites: &[Site], base: u16) -> Result<(Vec<u8>, u8), String> {
    let mut fields = vec![0u16; sites.len()];
    if sites.iter().all(|s| s.body.is_none() && !s.extended_fields()) {
        return Ok((vec![0; sites.len()], 0));
    }
    let mut next = base + u16::from(SHARED_SPARES);
    let mut placed = vec![false; sites.len()];
    for (k, site) in sites.iter().enumerate() {
        if placed[k] {
            continue;
        }
        let g = site.members(k);
        let start = if site.extended_fields() {
            next += u16::from(EXTENDED_FIELD_REGS);
            next - u16::from(EXTENDED_FIELD_REGS)
        } else if g.iter().any(|&m| !sites[m].loads.is_empty()) {
            next += u16::from(FIELD_REGS);
            next - u16::from(FIELD_REGS)
        } else {
            base + u16::from(CANDIDATE_FIELDS)
        };
        for m in g {
            fields[m] = start;
            placed[m] = true;
        }
    }
    if next > 256 {
        return Err(format!("no spare VGPR for the queries: {} from v{base}", next - base));
    }
    Ok((fields.into_iter().map(|f| f as u8).collect(), (next - base) as u8))
}

/// Whether `r` is (a register of) EXEC: in a wave64 program, either of its pair.
fn is_exec(p: &Program, r: Reg) -> bool {
    r == Reg::S(EXEC) || p.wave64 && r == Reg::S(EXEC + 1)
}

/// A wave64 program's thread group of `threads` is whole console waves of 64, or one wave of
/// 32 threads or fewer (a console wave without an upper half). A host whose waves are 32 lanes
/// runs a console wave as two host waves that exchange what crosses its halves (`lower.rs`);
/// a group that ends in a part of a console wave past 32 threads has a last wave whose upper
/// half is short, which the exchanges would take as a whole one. The queries themselves are
/// per lane and count no lanes, but such a program is not one the substitution should make
/// translatable.
fn whole_waves(threads: u32) -> Result<(), String> {
    if threads <= 32 || threads % 64 == 0 {
        return Ok(());
    }
    Err(format!("wave64: a thread group of {threads} threads ends in a part of a console wave (the two host waves of a partial wave)"))
}

/// The body of a wave64 site with a candidate body, kept inside the per-lane `Proceed` loop
/// ([`body_loop`]). On a host of 32-lane waves the console wave is two host waves, which can
/// meet (group barriers) only where every thread of the group gets there as often: not in
/// that loop, which each lane goes around as often as its query has candidates, and which
/// one host wave may be in while the other is past it. So the body may hold nothing the two
/// halves would have to exchange: no run once per instance (its waterfall picks the first lane
/// of the console wave's candidates, [`Range::waterfall`]), and no first lane's read but those
/// of the per-lane resource loops resource tracking proves (`own`, its `waterfall.reads`),
/// which the lowering gives each lane its own value without asking the wave, those that
/// open a loop over the lanes' values ([`lane_loop`]): each pass serves the lanes whose value
/// is the one read, so whichever lanes run it together, each lane's work is done with its own
/// value and nothing passes between the halves; and those the entry makes each lane's own
/// (`listed`, [`Entry::own_lanes`], which [`own_lane_check`] has proven used per lane), which
/// the lowering gives each lane its own value too. (Every other
/// cross-lane operation and LDS access is refused in a body whatever the wave size,
/// [`check_body`]; a lane mask read as data there the lowering refuses where not every lane
/// runs; and the lowering refuses any meeting that would still fall inside such a loop,
/// [`candidate_loops`].)
fn wave64_body_check(p: &Program, range: &Range, own: &[Value], listed: &[usize]) -> Result<(), String> {
    if range.waterfall {
        return Err("wave64: a body run once per instance (its first lane is the console wave's, which the two host waves would exchange inside the candidate loop)".into());
    }
    let opens = |read: &Inst| {
        p.blocks.iter().enumerate().any(|(b, block)| block.insts.iter().any(|i| std::ptr::eq(i, read)) && lane_loop(p, b, read))
    };
    if let Some(read) = range_insts(p, range).find(|i| {
        i.name() == "v_readfirstlane_b32"
            && !i.writes.iter().all(|w| own.contains(&w.1))
            && !listed.contains(&i.machine.offset)
            && !opens(i)
    }) {
        return Err(format!(
            "wave64: the first lane's read at {:#x} in the body is not a proven per-lane resource loop's nor listed as the lane's own (the two host waves would exchange inside the candidate loop)",
            read.machine.offset
        ));
    }
    Ok(())
}

/// Per block of `p`, a program with its sites substituted: whether it lies in a site's
/// candidate loop, the natural loop of a loop head P (the block holding a [`Kind::Proceed`]):
/// P and the blocks that reach P's back edges without passing P (P', the body, the commit).
/// Each lane goes around such a loop on its own, as often as its query has candidates: two
/// host waves of a console wave may not meet there (`rayquery.rs` refuses a meeting, a group
/// barrier, in such a block).
pub(crate) fn candidate_loops(p: &Program) -> Vec<bool> {
    let n = p.blocks.len();
    let mut inside = vec![false; n];
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; n];
    for (k, &b) in order.iter().enumerate() {
        index[b] = k;
    }
    for (h, block) in p.blocks.iter().enumerate() {
        let head = block.insts.iter().any(|i| Synthetic::of(&i.machine).is_some_and(|s| s.kind == Kind::Proceed));
        if !head || index[h] == usize::MAX {
            continue;
        }
        inside[h] = true;
        // (a back edge: from a block not before P in reverse postorder)
        let mut work: Vec<usize> = block.preds.iter().copied().filter(|&q| index[q] != usize::MAX && index[q] >= index[h]).collect();
        let mut seen = vec![false; n];
        while let Some(b) = work.pop() {
            if b == h || std::mem::replace(&mut seen[b], true) {
                continue;
            }
            inside[b] = true;
            work.extend(p.blocks[b].preds.iter().copied().filter(|&q| index[q] != usize::MAX));
        }
    }
    inside
}

/// For the site finder ([`derive`]): of sites found but not yet given their outputs and candidate
/// registers, per site the registers its walk defines that a lane may read after X, and those the
/// walk outside the body defines that the body reads: what [`lane_checks`]' check 4 would demand
/// be listed. The same analysis, asked instead of checked.
fn live_sets(entry: &Entry, native: &crate::NativeProgram, p: &Program) -> Result<Vec<(Vec<Reg>, Vec<Reg>)>, String> {
    let st = crate::structure::structure(p).map_err(|e| format!("structurisation: {e}"))?;
    let res = crate::resource::track(p, &native.layout, native.stage, Some(&st)).ok();
    let mut walks: Vec<Vec<bool>> = Vec::new();
    let mut ranges: Vec<Option<Range>> = Vec::new();
    let mut kept: Vec<bool> = Vec::new();
    for (k, site) in entry.sites.iter().enumerate() {
        let at = |why: String| format!("site {k} (E {:#x}): {why}", site.entry);
        let w = check_site(site, p).map_err(at)?;
        let range = match &site.body {
            Some(body) => Some(check_body(site, body, p, &w, entry.own_lanes).map_err(at)?),
            None => None,
        };
        let vcc = match &range {
            Some(r) => vcc_keeper(p, &w, r).map_err(at)?,
            None => None,
        };
        walks.push(w);
        ranges.push(range);
        kept.push(vcc.is_some());
    }
    let ends: Vec<End> = entry
        .sites
        .iter()
        .zip(&ranges)
        .zip(&kept)
        .map(|((site, body), vcc_kept)| End {
            e: block_at(p, site.entry).unwrap_or(0),
            x: block_at(p, site.exit).unwrap_or(0),
            site,
            body: body.clone(),
            vcc_kept: *vcc_kept,
        })
        .collect();
    let mut lanes = Lanes::new(p, &st, res.as_ref())?;
    lanes.set_walks(&walks);
    let (live, at_c) = lane_live_in(p, &mut lanes, &ends, &|_, _| false)?;
    let mut sets = Vec::new();
    for (k, (w, end)) in walks.iter().zip(&ends).enumerate() {
        let defined = walk_defs(p, w, end.body.as_ref(), end.vcc_kept);
        let x = x_reach(&mut lanes, k, end.x);
        let mut out = Vec::new();
        for (r, reads) in &live[end.x] {
            if !is_exec(p, *r) && defined.contains(r) && may_read(&mut lanes, x, reads) {
                out.push(*r);
            }
        }
        let mut into = Vec::new();
        if let Some(range) = &end.body {
            for (r, reads) in &at_c[k] {
                if !is_exec(p, *r) && defined.contains(r) && reads.keys().any(|&b| b == ANYWHERE || range.blocks[b]) {
                    into.push(*r);
                }
            }
        }
        sets.push((out, into));
    }
    if lanes.b.overflowed() {
        return Err(TOO_LARGE.into());
    }
    Ok(sets)
}

/// The checks made on the lane conditions of `lanes`: check 4, the reads of the node pointers
/// a walk leaves, and [`memory_check`].
fn lane_checks(
    entry: &Entry,
    p: &Program,
    lanes: &mut Lanes,
    walks: &[Vec<bool>],
    ends: &[End],
    ranges: &[Option<Range>],
) -> Result<(), String> {
    // 4. What a walk defines (in a site with a body: its part outside the body) and a lane
    // may read after its X, with every walk a query: only its listed outputs; and what such
    // a walk defines and its body reads: only the candidate registers.
    // EXEC at X is the query's (checked above).
    // The code kept outside the walks runs on the substituted program, where the walks'
    // conditions no longer exist: its guards must not name them ([`Lanes::set_walks`] takes
    // them out of its reach).
    for b in 0..p.blocks.len() {
        if lanes.walk_of[b].is_some() || lanes.index[b] == usize::MAX {
            continue;
        }
        for i in 0..p.blocks[b].insts.len() {
            if let Some(g) = lanes.guards[b][i]
                && lanes.forget_walks(g) != g
            {
                return Err(format!(
                    "the code at {:#x} outside the walks runs under a condition a walk makes",
                    p.blocks[b].insts[i].machine.offset
                ));
            }
        }
    }
    let (live, at_c) = lane_live_in(p, lanes, ends, &|_, _| false)?;
    for (k, (w, end)) in walks.iter().zip(ends).enumerate() {
        let defined = walk_defs(p, w, end.body.as_ref(), end.vcc_kept);
        let x = x_reach(lanes, k, end.x);
        let unread = |r: &Reg| matches!(r, Reg::V(v) if entry.unread.contains(v));
        let read = live[end.x].iter().find(|(r, reads)| {
            !is_exec(p, **r) && defined.contains(r) && !end.site.output(**r) && !unread(r) && may_read(lanes, x, reads)
        });
        if let Some((r, _)) = read {
            return Err(format!(
                "site {k} (E {:#x}): live out: {r:?}, which the walk defines, may be read after X and is not listed",
                end.site.entry
            ));
        }
        if let Some(range) = &end.body {
            let into = |r: &Reg, reads: &Reads| {
                !is_exec(p, *r)
                    && defined.contains(r)
                    && !end.site.candidate(*r)
                    && !end.site.entry_in_body(*r)
                    // (an entry's unread register: its reads of other lanes are those after X)
                    && reads.keys().any(|&b| b == ANYWHERE && !unread(r) || b != ANYWHERE && range.blocks[b])
            };
            if let Some(r) = at_c[k].iter().find(|(r, reads)| into(r, reads)).map(|(r, _)| r) {
                return Err(format!(
                    "site {k} (E {:#x}): live into the body: {r:?}, which the walk defines, is read in the body and is not a candidate register",
                    end.site.entry
                ));
            }
        }
    }
    // A node pointer a walk leaves is read after X only by the committed-status test
    // and, in a program that lists field loads, by address arithmetic ([`memory_check`]
    // follows where that goes).
    let fields = entry.sites.iter().any(|s| !s.loads.is_empty() || s.body.is_some());
    let pointers: HashSet<Reg> = entry
        .sites
        .iter()
        .flat_map(|s| s.outputs.iter().filter(|o| o.1.pointer()).map(|o| Reg::V(o.0)))
        .collect();
    let skip = |inst: &Inst, r: Reg| {
        pointers.contains(&r)
            && (status_test(inst, r) || fields && data_sources(inst).is_some_and(|d| d.contains(&r)))
    };
    let other = lane_live_in(p, lanes, ends, &skip)?.0;
    for (k, end) in ends.iter().enumerate() {
        let site = end.site;
        let hit: Vec<Reg> = site.outputs.iter().filter(|o| o.1 == Meaning::Hit).map(|o| Reg::V(o.0)).collect();
        if hit.len() != 1 {
            return Err(format!("site {k} (E {:#x}): not exactly one hit output", site.entry));
        }
        if site.outputs.iter().filter(|o| o.1 == Meaning::CommittedTOrEntry).count() > 1 {
            return Err(format!("site {k} (E {:#x}): more than one committed-t output", site.entry));
        }
        let x = x_reach(lanes, k, end.x);
        for &(reg, meaning) in site.outputs.iter().filter(|o| o.1.pointer()) {
            if other[end.x].get(&Reg::V(reg)).is_some_and(|reads| may_read(lanes, x, reads)) {
                let what = if meaning == Meaning::Hit { "hit" } else { "instance" };
                return Err(format!(
                    "site {k} (E {:#x}): {what} output {:?} may be read after X other than by the committed-status test",
                    site.entry,
                    Reg::V(reg)
                ));
            }
        }
    }
    memory_check(entry, p, lanes, walks, ranges).map_err(|why| format!("structure memory: {why}"))
}

/// The meanings a site may give: one query at E ([`Site::opaque_query`]) only the hit, zero
/// and the committed t, and no field loads (its query gives no more), unless it gives
/// extended fields ([`Site::extended_fields`]): then any committed meaning, and field loads;
/// a site whose query runs its body no output t (X' gives the committed t), its body's
/// candidate registers no committed t, and exactly one candidate node pointer to the
/// triangle; no body lists matrix or corner loads (P' has no registers for them: they are
/// X''s, for the loads after X).
/// Each register has one meaning: no output twice, no candidate register twice, none both
/// (an output takes its value at E where the query misses, and the edge into the body writes
/// the candidate registers), and the decision register is no output (the body writes it). It
/// may be a candidate register: the body computes the decision from its candidates, and J
/// reads the value the body leaves at J ([`commit_check`]), whatever the register held at C.
fn meanings_check(site: &Site) -> Result<(), String> {
    use Meaning::*;
    let bad = match &site.body {
        None if !site.extended_fields() => {
            site.outputs.iter().find(|o| !matches!(o.1, Hit | Zero | CommittedTOrEntry | Stack)).map(|o| o.1)
        }
        None => site.outputs.iter().find(|o| matches!(o.1, T | Stack | Facing)).map(|o| o.1),
        Some(body) => site
            .outputs
            .iter()
            .find(|o| matches!(o.1, T | Stack | Facing))
            .or_else(|| body.candidates.iter().find(|o| o.1 == CommittedTOrEntry))
            .map(|o| o.1),
    };
    if let Some(m) = bad {
        return Err(format!("meanings: {m:?} where this site cannot give it"));
    }
    if site.opaque_query() && !site.loads.is_empty() && !site.extended_fields() {
        return Err("meanings: field loads at a site without a candidate body".into());
    }
    if let Some(body) = &site.body
        && (!site.extended_fields() && site.loads.iter().any(|l| l.1.extended()) || body.loads.iter().any(|l| l.1.extended()))
    {
        return Err("meanings: matrix or corner loads in a candidate body".into());
    }
    let twice = |list: &[(u8, Meaning)]| list.iter().enumerate().any(|(i, a)| list[..i].iter().any(|b| b.0 == a.0));
    if twice(site.outputs) {
        return Err("meanings: an output listed twice".into());
    }
    if let Some(body) = &site.body {
        if twice(body.candidates) {
            return Err("meanings: a candidate register listed twice".into());
        }
        if let Some(c) = body.candidates.iter().find(|c| site.output(Reg::V(c.0))) {
            return Err(format!("meanings: v{} is both an output and a candidate register", c.0));
        }
        if site.output(Reg::V(body.decision)) {
            return Err("meanings: the decision register is an output".into());
        }
        if body.candidates.iter().filter(|c| c.1 == Hit).count() != 1 {
            return Err("meanings: not exactly one candidate triangle pointer".into());
        }
        if body.candidates.iter().any(|c| c.1 == Offset) {
            return Err("meanings: a node offset in a vector candidate register".into());
        }
        if twice(body.scalars) {
            return Err("meanings: a scalar candidate register listed twice".into());
        }
        if let Some(c) = body.scalars.iter().find(|c| !matches!(c.1, Instance | Offset | Zero) || c.0 >= crate::ir::VCC) {
            return Err(format!("meanings: the scalar candidate register s{} ({:?})", c.0, c.1));
        }
    }
    if site.outputs.iter().any(|o| o.1 == Offset) {
        return Err("meanings: a node offset as an output".into());
    }
    Ok(())
}

/// The instruction at `offset`, if exactly one has it: (block, index).
fn unique_inst(p: &Program, offset: usize) -> Option<(usize, usize)> {
    let mut at = p
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, block)| block.insts.iter().enumerate().map(move |(i, inst)| (b, i, inst)))
        .filter(|(_, _, inst)| inst.machine.offset == offset)
        .map(|(b, i, _)| (b, i));
    let first = at.next()?;
    at.next().is_none().then_some(first)
}

/// The checks of a body: from C to J it is entered only at C and left only to J,
/// inside the walk; it holds no node test and no LDS access; it writes its decision
/// register and no output register. Its instructions.
fn check_body(site: &Site, body: &Body, p: &Program, w: &[bool], own: &[usize]) -> Result<Range, String> {
    check_body_in(site, body, p, w, own, true)
}

/// For the site finder ([`derive`]): the body's range with every check of [`check_body`] but
/// those of what its first-lane reads give ([`own_lane_check`], [`first_lane_check`]), which
/// need the body's loads listed; the finder reads the loads from the range, lists them, and
/// then has the whole check made.
fn body_range(site: &Site, body: &Body, p: &Program, w: &[bool]) -> Result<Range, String> {
    check_body_in(site, body, p, w, &[], false)
}

fn check_body_in(site: &Site, body: &Body, p: &Program, w: &[bool], own: &[usize], lanes: bool) -> Result<Range, String> {
    // (a block's first instruction may be one the IR drops, `s_nop`: then the block's start)
    let at = |o: usize| unique_inst(p, o).or_else(|| block_at(p, o).map(|b| (b, 0)));
    let c = at(body.c).ok_or("body: no single instruction or block at C")?;
    let j = at(body.j).ok_or("body: no single instruction or block at J")?;
    if !w[c.0] || !w[j.0] {
        return Err("body: C or J outside the walk".into());
    }
    if block_at(p, site.entry).is_some_and(|e| e == c.0 || e == j.0) {
        return Err("body: C or J in E's block".into());
    }
    let mut blocks = vec![false; p.blocks.len()];
    blocks[c.0] = true;
    if c.0 == j.0 {
        if j.1 <= c.1 {
            return Err("body: J before C in one block".into());
        }
    } else {
        let mut work: Vec<usize> = p.blocks[c.0].exit.successors().to_vec();
        while let Some(b) = work.pop() {
            if b == c.0 {
                return Err("body: a way back to C inside the body".into());
            }
            if !blocks[b] {
                blocks[b] = true;
                if b != j.0 {
                    work.extend(p.blocks[b].exit.successors());
                }
            }
        }
        if !blocks[j.0] {
            return Err("body: J is not reached from C".into());
        }
        for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| blocks[*b]) {
            if !w[b] {
                return Err("body: it leaves the walk".into());
            }
            if b != c.0 && block.preds.iter().any(|&q| !blocks[q]) {
                return Err("body: entered other than at C".into());
            }
        }
    }
    let mut range = Range { c, j, blocks, waterfall: false };
    let r = &range;
    let insts = || {
        p.blocks.iter().enumerate().flat_map(move |(b, block)| {
            block.insts.iter().enumerate().filter(move |(i, _)| r.contains(b, *i)).map(|(_, inst)| inst)
        })
    };
    for inst in insts() {
        if inst.name().starts_with("image_bvh") {
            return Err(format!("body: a node test at {:#x}", inst.machine.offset));
        }
        if matches!(inst.fields, Fields::Ds { .. }) {
            return Err(format!("body: an LDS access at {:#x}", inst.machine.offset));
        }
        // (a scalar load or a first lane's read: the lanes run it together, by instance; a
        // body of one query at E is not emitted)
        if matches!(inst.fields, Fields::Smem { .. }) && inst.name().contains("store") && !site.opaque_query() {
            return Err(format!("body: a scalar store at {:#x}", inst.machine.offset));
        }
        if across_lanes(inst) && inst.name() != "v_readfirstlane_b32" && !site.opaque_query() {
            return Err(format!("body: a cross-lane operation at {:#x} ({})", inst.machine.offset, inst.name()));
        }
        if let Some(&(r, _)) = inst.writes.iter().find(|w| site.output(w.0)) {
            return Err(format!("body: it writes the output {r:?} at {:#x}", inst.machine.offset));
        }
    }
    if !insts().any(|i| i.write(Reg::V(body.decision)).is_some()) {
        return Err("body: it does not write its decision register".into());
    }
    // (one query at E runs no body, by instance or otherwise; in the 64-bit form the console's
    // walk keeps each lane at its own instance, and the lanes in the body together are any
    // whose walks have a candidate at once, as the query's loop has them: no instance's)
    let waterfall = !site.opaque_query()
        && site.bottom.is_some()
        && insts().any(|i| matches!(i.fields, Fields::Smem { .. }) || i.name() == "v_readfirstlane_b32");
    commit_check(body, p, &range)?;
    facing_check(body, p, &range)?;
    range.waterfall = waterfall;
    // (the lanes' own reads: in any body the lowering emits, run once per instance or not)
    if lanes && !site.opaque_query() {
        own_lane_check(p, &range, own)?;
    }
    if lanes && waterfall {
        first_lane_check(site, body, p, w, &range, own)?;
    }
    Ok(range)
}

/// The body reads a candidate register of [`Meaning::Facing`], as the walk leaves it at C, only
/// in ordered compares with 0 (`v_cmp_{lt,le,gt,ge}_f32` of it and the constant 0, neither
/// modified): only its sign, which the query's 1.0 or -1.0 gives.
fn facing_check(body: &Body, p: &Program, range: &Range) -> Result<(), String> {
    let facing: Vec<Reg> = body.candidates.iter().filter(|c| c.1 == Meaning::Facing).map(|c| Reg::V(c.0)).collect();
    if facing.is_empty() {
        return Ok(());
    }
    // (the body's own values: made by its instructions or at its phis)
    let mut own: HashSet<Value> = HashSet::default();
    for (b, block) in p.blocks.iter().enumerate() {
        if range.phis(b) {
            own.extend(block.phis.iter().map(|ph| ph.value));
        }
        for (_, inst) in block.insts.iter().enumerate().filter(|(i, _)| range.contains(b, *i)) {
            own.extend(inst.writes.iter().map(|w| w.1));
        }
    }
    for (b, block) in p.blocks.iter().enumerate() {
        // (a phi of the body that merges the value at C with others)
        if range.phis(b) && block.phis.iter().any(|ph| facing.contains(&ph.reg) && ph.args.iter().any(|a| !own.contains(a))) {
            return Err("body: a phi of the candidate's face".into());
        }
        for (_, inst) in block.insts.iter().enumerate().filter(|(i, _)| range.contains(b, *i)) {
            // (a VALU instruction's sources; not a guarded write's old value, which no lane
            // it runs in keeps)
            let src: Option<Vec<Reg>> = match &inst.fields {
                Fields::Valu(valu) => Some(valu.src.iter().flat_map(regs_of).collect()),
                _ => None,
            };
            let at_c = inst
                .reads
                .iter()
                .any(|r| facing.contains(&r.0) && !own.contains(&r.1) && src.as_ref().is_none_or(|s| s.contains(&r.0)));
            if at_c && !sign_compare(inst, &facing) {
                return Err(format!("body: {} at {:#x} reads the candidate's face other than by its sign", inst.name(), inst.machine.offset));
            }
        }
    }
    Ok(())
}

/// Whether `inst` is an ordered compare of a register of `regs` with the constant 0, as floats,
/// without modifiers: `v_cmp_{lt,le,gt,ge}_f32`.
fn sign_compare(inst: &Inst, regs: &[Reg]) -> bool {
    let Fields::Valu(v) = &inst.fields else {
        return false;
    };
    let ordered = ["v_cmp_lt_f32", "v_cmp_le_f32", "v_cmp_gt_f32", "v_cmp_ge_f32"].contains(&inst.name());
    let zero = |o: &Operand| matches!(o, Operand::Const(128)) || matches!(o, Operand::Literal(0));
    let reg = |o: &Operand| regs_of(o).len() == 1 && regs.contains(&regs_of(o)[0]);
    ordered
        && v.src.len() == 2
        && (zero(&v.src[0]) && reg(&v.src[1]) || reg(&v.src[0]) && zero(&v.src[1]))
        && v.neg == 0
        && v.abs == 0
        && v.sdwa.is_none()
        && v.dpp.is_none()
}

/// Whether `read`, a `v_readfirstlane_b32` in block `b`, opens a loop over the lanes' values
/// (the console compiler's, as for a descriptor it reads only as numbers): `read` first in its
/// block, the next instruction but `s_nop` a `v_cmpx_eq_u32` of its result and the value it
/// read (EXEC then the lanes whose value it is), and the block ending in an
/// `s_andn2_wrexec_b32` of a scalar against itself (EXEC then the lanes still waiting: those
/// the loop entered with but the ones served) and an `s_cbranch_execnz` back to its start. In
/// a wave64 program the masks are pairs: `s_andn2_wrexec_b64` of a pair against itself, and
/// the compare writing both halves of EXEC.
fn lane_loop(p: &Program, b: usize, read: &Inst) -> bool {
    let block = &p.blocks[b];
    let (Some(&(_, value)), Some(&(_, own))) = (read.writes.first(), read.reads.iter().find(|r| matches!(r.0, Reg::V(_)))) else {
        return false;
    };
    if !std::ptr::eq(read, &block.insts[0]) || block.insts.len() < 4 {
        return false;
    }
    let Some(compare) = block.insts[1..].iter().find(|i| i.name() != "s_nop") else {
        return false;
    };
    // (EXEC's registers: one, or the pair of a wave64 program)
    let exec: Vec<Reg> = (0..1 + u8::from(p.wave64)).map(|k| Reg::S(EXEC + k)).collect();
    let compared = compare.name() == "v_cmpx_eq_u32"
        && compare.reads.iter().any(|r| r.1 == value)
        && compare.reads.iter().any(|r| r.1 == own)
        && exec.iter().all(|&e| compare.writes.iter().any(|w| w.0 == e));
    let n = block.insts.len();
    let (retry, branch) = (&block.insts[n - 2], &block.insts[n - 1]);
    let retried = retry.name() == if p.wave64 { "s_andn2_wrexec_b64" } else { "s_andn2_wrexec_b32" }
        && matches!(retry.fields, Fields::Sop { .. })
        && exec.iter().all(|&e| retry.writes.iter().any(|w| w.0 == e))
        && {
            let s: Vec<Reg> = retry.reads.iter().map(|r| r.0).filter(|r| !exec.contains(r)).collect();
            s.len() == exec.len() && s.iter().all(|&r| retry.writes.iter().any(|w| w.0 == r))
        };
    compared
        && retried
        && branch.name() == "s_cbranch_execnz"
        && matches!(block.exit, Exit::Branch { taken, not_taken } if taken == b && not_taken != b)
}

/// The first lanes' reads in the body of `range` that the entry makes each lane's own (`own`,
/// [`Entry::own_lanes`]): the translation gives each lane its own value where the console gave
/// every lane the first lane's (`lower.rs`). That is a per-lane form of the program, the same
/// in every lane where the lanes the console ran the body with together share the value, if
/// what the read gives reaches nothing but per-lane work on the lanes that ran it: each read
/// is a `v_readfirstlane_b32` of one SGPR, whose value only vector instructions read, each as
/// an operand of its own lane's (not across lanes, not DPP, not a select's or a carry's mask),
/// in the body after the read on every way to them, with an EXEC that is the read's or
/// narrower ([`exec_within`], in a wave64 program each half of the pair): every lane that runs
/// a use ran the read. A join that takes the value (a phi) must have no use.
///
/// Or the read picks a descriptor ([`picks_descriptor`]: its value is read by nothing but
/// scalar loads, as their offset, a table entry): then each such load in the body loads each
/// lane's own entry (resource tracking takes it per lane, `Waterfall::loads`, and the lowering
/// refuses the read otherwise), and the dwords it loads must reach nothing but per-lane work on
/// the lanes that ran the read: each is read only as the resource of a buffer load
/// (`buffer_load_*`, `tbuffer_load_*`, not to LDS), under the same rules of place and EXEC
/// as a vector use of the read's value, and no join that takes it is read. What such a load
/// gives is then each lane's own load through its own descriptor; a first lane's read of it is
/// one more read to list ([`first_lane_check`] does not take it as the wave's, and in a
/// wave64 body every first lane's read must be listed or open a loop over the lanes' values,
/// [`wave64_body_check`]).
fn own_lane_check(p: &Program, range: &Range, own: &[usize]) -> Result<(), String> {
    let mut defs: HashMap<Value, (usize, usize)> = HashMap::default();
    for (b, block) in p.blocks.iter().enumerate() {
        for (i, inst) in block.insts.iter().enumerate() {
            for &(_, v) in &inst.writes {
                defs.insert(v, (b, i));
            }
        }
    }
    // (EXEC's registers: one, or the pair of a wave64 program)
    let exec_regs: Vec<Reg> = (0..1 + u8::from(p.wave64)).map(|k| Reg::S(EXEC + k)).collect();
    for &o in own {
        let Some((rb, ri)) = unique_inst(p, o).filter(|&(b, i)| range.contains(b, i)) else { continue };
        let read = &p.blocks[rb].insts[ri];
        let at = |why: &str| format!("body: the lane's own read at {o:#x}: {why}");
        let exec: Option<Vec<Value>> = exec_regs.iter().map(|&e| read.read(e)).collect();
        let (Some(exec), [(Reg::S(_), value)]) = (exec, &read.writes[..]) else {
            return Err(at("not a v_readfirstlane_b32 of one SGPR"));
        };
        if read.name() != "v_readfirstlane_b32" {
            return Err(at("not a v_readfirstlane_b32 of one SGPR"));
        }
        // (after the read on every way from C: not reached from C past the read's block)
        let after = |b: usize, i: usize| {
            if b == rb {
                return i > ri;
            }
            let mut seen = vec![false; p.blocks.len()];
            let mut work = vec![range.c.0];
            while let Some(x) = work.pop() {
                if x == rb || std::mem::replace(&mut seen[x], true) {
                    continue;
                }
                if x == b {
                    return false;
                }
                work.extend(p.blocks[x].exit.successors().into_iter().filter(|&s| range.blocks[s]));
            }
            true
        };
        // (where a use may lie: in the body, after the read, under the read's EXEC or less)
        let placed = |b: usize, i: usize, inst: &Inst| -> Result<(), String> {
            let u = inst.machine.offset;
            if !range.contains(b, i) {
                return Err(at(&format!("read at {u:#x}, outside the body")));
            }
            if !after(b, i) {
                return Err(at(&format!("read at {u:#x}, which a lane may reach without the read")));
            }
            let within = exec_regs
                .iter()
                .zip(&exec)
                .all(|(&e, &r)| inst.read(e).is_some_and(|x| exec_within(p, &defs, x, r, 64)));
            if !within {
                return Err(at(&format!("read at {u:#x} under an EXEC not known within the read's")));
            }
            Ok(())
        };
        // A descriptor's pick: the loads it is the offset of, and the dwords they load.
        let picks = picks_descriptor(p, read);
        let mut dwords: HashSet<Value> = HashSet::default();
        if picks {
            for (b, block) in p.blocks.iter().enumerate() {
                for (i, inst) in block.insts.iter().enumerate().filter(|(_, x)| x.reads.iter().any(|r| r.1 == *value)) {
                    let u = inst.machine.offset;
                    if !range.contains(b, i) || !after(b, i) {
                        return Err(at(&format!("the descriptor load at {u:#x} is not in the body after the read")));
                    }
                    dwords.extend(inst.writes.iter().filter(|w| matches!(w.0, Reg::S(_))).map(|w| w.1));
                }
            }
        }
        // (the joins that take it or the dwords: none may be read)
        let mut joined: HashSet<Value> = HashSet::default();
        let mut work: Vec<Value> = dwords.iter().copied().chain([*value]).collect();
        while let Some(v) = work.pop() {
            for ph in p.blocks.iter().flat_map(|b| &b.phis) {
                if ph.args.contains(&v) && joined.insert(ph.value) {
                    work.push(ph.value);
                }
            }
        }
        for (b, block) in p.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                if inst.reads.iter().any(|r| joined.contains(&r.1)) {
                    return Err(at(&format!("a join of its value is read at {:#x}", inst.machine.offset)));
                }
                let u = inst.machine.offset;
                // (a descriptor's dwords: a buffer load's resource, nothing else of it)
                if let Some(&(reg, _)) = inst.reads.iter().find(|r| dwords.contains(&r.1)) {
                    let resource = match &inst.fields {
                        Fields::Buffer { data, addr, rsrc, soffset, lds: false, .. }
                            if inst.name().starts_with("buffer_load") || inst.name().starts_with("tbuffer_load") =>
                        {
                            let other: Vec<Reg> = [data.as_ref(), Some(addr), Some(soffset)].into_iter().flatten().flat_map(regs_of).collect();
                            inst.reads
                                .iter()
                                .filter(|r| dwords.contains(&r.1))
                                .all(|r| regs_of(rsrc).contains(&r.0) && !other.contains(&r.0))
                        }
                        _ => false,
                    };
                    if !resource {
                        return Err(at(&format!("its descriptor's {reg:?} read at {u:#x} other than as a buffer load's resource ({})", inst.name())));
                    }
                    placed(b, i, inst)?;
                }
                let Some(&(reg, _)) = inst.reads.iter().find(|r| r.1 == *value) else { continue };
                // (the descriptor loads, checked above)
                if picks {
                    continue;
                }
                let Fields::Valu(v) = &inst.fields else {
                    return Err(at(&format!("read at {u:#x} by other than a vector instruction ({})", inst.name())));
                };
                let mask = v.src.get(2).filter(|_| {
                    let n = inst.name();
                    n == "v_cndmask_b32" || n.contains("_co_ci_") || n.starts_with("v_div_fmas")
                });
                let operand = v.src.iter().any(|op| regs_of(op).contains(&reg)) && mask.is_none_or(|m| !regs_of(m).contains(&reg));
                if across_lanes(inst) || !operand {
                    return Err(at(&format!("read at {u:#x} other than as its own lane's operand ({})", inst.name())));
                }
                placed(b, i, inst)?;
            }
        }
    }
    Ok(())
}

/// Whether the lanes of mask value `u` are among those of `r`, two values of one half of a
/// mask (a wave32 program's mask, or the low or the high half of a wave64 program's pair):
/// `u` is `r`, a copy of it (`s_mov_b32`, `s_mov_b64`), or narrower (what `v_cmpx`,
/// `s_and_saveexec_b32` or `s_and_saveexec_b64` leaves in EXEC or saves, an AND with it, an
/// AND-NOT of it), each followed in the half `u` is of, back `depth` steps at most.
fn exec_within(p: &Program, defs: &HashMap<Value, (usize, usize)>, u: Value, r: Value, depth: u32) -> bool {
    if u == r {
        return true;
    }
    let Some(&(b, i)) = defs.get(&u).filter(|_| depth > 0) else {
        return false;
    };
    let inst = &p.blocks[b].insts[i];
    let name = inst.name();
    let within = |x: Option<Value>| x.is_some_and(|x| exec_within(p, defs, x, r, depth - 1));
    // (the half of its mask `u` is: its register's place from the first register the
    // instruction writes the mask to, EXEC or its destination; 0 in a 32-bit form)
    let Some(&(Reg::S(written), _)) = inst.writes.iter().find(|w| w.1 == u) else {
        return false;
    };
    let pair = name.ends_with("_b64") || name.starts_with("v_cmpx") && p.wave64;
    let base = match &inst.fields {
        _ if written == EXEC || written == EXEC + 1 => EXEC,
        Fields::Sop { dst: Some(Operand::Scalar { code, .. }), .. } => *code,
        _ => return false,
    };
    let half = written.wrapping_sub(base);
    if half > u8::from(pair) {
        return false;
    }
    let dwords = 1 + u8::from(pair);
    let operand = |n: usize| match &inst.fields {
        Fields::Sop { src, .. } => match src.get(n) {
            Some(&Operand::Scalar { code, dwords: d }) if d == dwords => inst.read(Reg::S(code + half)),
            _ => None,
        },
        _ => None,
    };
    let exec_half = Reg::S(EXEC + half);
    if name.starts_with("v_cmpx") && inst.write(exec_half) == Some(u) || name == "s_and_saveexec_b32" || name == "s_and_saveexec_b64" {
        return within(inst.read(exec_half));
    }
    match name {
        "s_mov_b32" | "s_andn2_b32" | "s_mov_b64" | "s_andn2_b64" => within(operand(0)),
        "s_and_b32" | "s_and_b64" => within(operand(0)) || within(operand(1)),
        _ => false,
    }
}

/// A body run once per instance ([`Range::waterfall`]): each `v_readfirstlane_b32` in it reads
/// a value the same in every lane at one candidate instance, so that the first lane of those
/// the host runs it with gives what the console's first lane gave. The value read is followed
/// back through ALU instructions (their sources and the lane masks they read, not a guarded
/// write's old value) and phis; it must end in constants, scalar loads, first lanes' reads,
/// scalar candidates, scalars the program starts with, the body's listed loads of the
/// candidate instance's fields (ID, contribution, index, base), and vector candidate
/// registers of the instance (its pointer, or [`Meaning::Zero`]). Not the triangle's fields,
/// its t, the ray, or a vector value from before the body; a lane mask is followed to the
/// compare that made it. The read that opens a loop over the lanes' values ([`lane_loop`]: the
/// console compiler's, over the lanes' descriptors) needs no value alike in the lanes: whatever
/// lanes run it, each pass serves the lanes whose value is the one read, so each lane's work in
/// it is done with its own value. (What such a loop leaves in a scalar after it is the last
/// pass's, of a lane the console itself picks by the order its lanes come in: one of the lanes
/// at the instance either way.) Nor does a read the entry makes each lane's own
/// ([`Entry::own_lanes`], `own`: [`own_lane_check`]); but what such a read gives, and a scalar
/// load at an offset it gives (a lane's own descriptor), is no value of the wave's for the
/// other reads.
///
/// A word the body loads from a buffer ([`buffer_sources`]) is followed to its descriptor and
/// offset, and to its index or offset VGPRs where it has them: the same word in every lane
/// where they are. Under a record's index (`idxen`) a listed load of the candidate triangle's
/// geometry is allowed as well: a record of a title buffer at the instance's contribution plus
/// the geometry index (`0fa0a1fcb90a8d21` at 0x1794, read at 0x1a98: the
/// record's +16, a table offset), one record per geometry of the instance. That is no proof:
/// lanes at one instance may have candidates in different geometries, and the console's first
/// lane there reads the record of one of them, that of the first of the lanes it runs the body
/// with at the instance, as the host's reads one of those it runs the body with at the
/// instance: which one is the lanes' order either way, as in the 64-bit form, whose bodies
/// take any lanes together (6d7fe7745ab9c6d8's). So it is allowed only where it picks a
/// descriptor: the read's value is read by nothing but scalar loads, as their offset (a table
/// entry, `s_load_dwordx4 s[16:19], s[10:11], s16` at 0x1aa0). (Nor can the read be the lanes'
/// own, [`own_lane_check`]: a scalar load's address is one for the wave.)
fn first_lane_check(site: &Site, body: &Body, p: &Program, w: &[bool], range: &Range, own: &[usize]) -> Result<(), String> {
    // (where each value is made: an instruction or a phi)
    let mut def: HashMap<Value, (usize, Option<usize>)> = HashMap::default();
    for (b, block) in p.blocks.iter().enumerate() {
        for ph in &block.phis {
            def.insert(ph.value, (b, None));
        }
        for (i, inst) in block.insts.iter().enumerate() {
            for &(_, v) in &inst.writes {
                def.insert(v, (b, Some(i)));
            }
        }
    }
    // (`record`: under a buffer load's index, where the candidate's geometry is allowed too)
    let instance_load = |o: usize, record: bool| {
        body.loads.iter().any(|&(at, f)| {
            at == o
                && (matches!(f, Field::InstanceId | Field::Contribution | Field::InstanceIndex | Field::Base)
                    || record && f == Field::Geometry)
        })
    };
    let instance_candidate =
        |r: Reg| matches!(r, Reg::V(v) if body.candidates.iter().any(|c| c.0 == v && matches!(c.1, Meaning::Instance | Meaning::Zero)));
    // (what the reads the entry makes each lane's own give)
    let own_values: HashSet<Value> =
        own.iter().filter_map(|&o| unique_inst(p, o)).flat_map(|(b, i)| p.blocks[b].insts[i].writes.iter().map(|w| w.1)).collect();
    for (b, block) in p.blocks.iter().enumerate() {
        for (_, inst) in block.insts.iter().enumerate().filter(|(i, _)| range.contains(b, *i)) {
            if inst.name() != "v_readfirstlane_b32" || lane_loop(p, b, inst) || own.contains(&inst.machine.offset) {
                continue;
            }
            let o = inst.machine.offset;
            let mut work: Vec<(Reg, Value, bool)> =
                inst.reads.iter().filter(|r| matches!(r.0, Reg::V(_))).map(|&(r, v)| (r, v, false)).collect();
            let mut seen: HashSet<(Value, bool)> = HashSet::default();
            // (a geometry's record read: allowed only where the read picks a descriptor)
            let mut geometry = false;
            while let Some((reg, v, record)) = work.pop() {
                if !seen.insert((v, record)) {
                    continue;
                }
                // (a value the program starts with: a scalar's is the wave's)
                let Some(&(db, di)) = def.get(&v) else {
                    if matches!(reg, Reg::V(_)) {
                        return Err(format!("body: the first lane's read at {o:#x} reads a vector value the program starts with"));
                    }
                    continue;
                };
                let inside = match di {
                    Some(i) => range.contains(db, i),
                    None => range.phis(db),
                };
                if !inside && site.candidate(reg) && (matches!(reg, Reg::S(_)) || w[db] && instance_candidate(reg)) {
                    continue;
                }
                if !inside && matches!(reg, Reg::V(_)) {
                    return Err(format!(
                        "body: the first lane's read at {o:#x} reads {reg:?}, made outside the body, which may differ between lanes at one instance"
                    ));
                }
                let Some(i) = di else {
                    work.extend(
                        p.blocks[db].phis.iter().filter(|ph| ph.value == v).flat_map(|ph| ph.args.iter().map(move |&a| (ph.reg, a, record))),
                    );
                    continue;
                };
                let d = &p.blocks[db].insts[i];
                // (the scalar loads, and what a first lane's read gives, are the wave's)
                if inside && instance_load(d.machine.offset, record) {
                    geometry |= !instance_load(d.machine.offset, false);
                    continue;
                }
                // (not a read the entry makes each lane's own, nor a scalar load at an offset
                // such a read gives: each lane's own descriptor, [`own_lane_check`])
                let lanes_own = own.contains(&d.machine.offset) || d.reads.iter().any(|r| own_values.contains(&r.1));
                if matches!(reg, Reg::S(_))
                    && !lanes_own
                    && (matches!(d.fields, Fields::Smem { .. }) || d.name().starts_with("v_readfirstlane") || d.name().starts_with("v_readlane"))
                {
                    continue;
                }
                match &d.fields {
                    // (its sources, the lane masks it reads among them; not a guarded write's
                    // old value, which no lane it runs in keeps)
                    Fields::Valu(valu) if !across_lanes(d) => {
                        let src: Vec<Reg> = valu.src.iter().flat_map(regs_of).collect();
                        work.extend(
                            d.reads
                                .iter()
                                .filter(|r| match r.0 {
                                    Reg::V(_) => src.contains(&r.0),
                                    r => r != Reg::S(EXEC),
                                })
                                .map(|&(r, v)| (r, v, record)),
                        );
                    }
                    Fields::Sop { .. } => work.extend(d.reads.iter().filter(|r| r.0 != Reg::S(EXEC)).map(|&(r, v)| (r, v, record))),
                    // (a buffer's word: its descriptor and offsets as they are, its index as a
                    // record's)
                    Fields::Buffer { .. } if inside && buffer_sources(d).is_some() => {
                        let (scalars, index, offsets) = buffer_sources(d).unwrap_or_default();
                        work.extend(d.reads.iter().filter(|r| scalars.contains(&r.0) || offsets.contains(&r.0)).map(|&(r, v)| (r, v, record)));
                        work.extend(d.reads.iter().filter(|r| index.contains(&r.0)).map(|&(r, v)| (r, v, true)));
                    }
                    _ => {
                        return Err(format!(
                            "body: the first lane's read at {o:#x} reads what {} at {:#x} makes, which may differ between lanes at one instance",
                            d.name(),
                            d.machine.offset
                        ))
                    }
                }
            }
            if geometry && !picks_descriptor(p, inst) {
                return Err(format!(
                    "body: the first lane's read at {o:#x} reads a record of the candidate's geometry and is read other than as a scalar load's offset"
                ));
            }
        }
    }
    Ok(())
}

/// Whether what `read` (one instruction writing one SGPR) gives is read only as the offset of
/// scalar loads (`soffset`, not their base), and joins no phi.
fn picks_descriptor(p: &Program, read: &Inst) -> bool {
    let [(Reg::S(_), value)] = read.writes[..] else { return false };
    let insts = p.blocks.iter().flat_map(|b| &b.insts);
    let mut uses = insts.filter_map(|i| i.reads.iter().find(|r| r.1 == value).map(|&(reg, _)| (i, reg))).peekable();
    let joined = p.blocks.iter().flat_map(|b| &b.phis).any(|ph| ph.args.contains(&value));
    !joined
        && uses.peek().is_some()
        && uses.all(|(i, reg)| match &i.fields {
            Fields::Smem { data: Some(_), base, soffset, .. } => {
                i.name().starts_with("s_load") && regs_of(soffset) == [reg] && !regs_of(base).contains(&reg)
            }
            _ => false,
        })
}

/// A plain buffer load's sources (`buffer_load_*`, not to LDS, without `tfe`): its descriptor
/// and offset SGPRs, the VGPR of its record index (`idxen`), and that of its byte offset
/// (`offen`); none where it has neither: the same word in every lane.
fn buffer_sources(inst: &Inst) -> Option<(Vec<Reg>, Vec<Reg>, Vec<Reg>)> {
    let Fields::Buffer { addr, rsrc, soffset, offen, idxen, lds: false, tfe: false, .. } = &inst.fields else {
        return None;
    };
    if !inst.name().starts_with("buffer_load") {
        return None;
    }
    let scalars: Vec<Reg> = regs_of(rsrc).into_iter().chain(regs_of(soffset)).collect();
    let addr = regs_of(addr);
    // (the index first where it has both)
    let (index, offset) = match (*idxen, *offen) {
        (true, true) => (addr.iter().take(1).copied().collect(), addr.iter().skip(1).copied().collect()),
        (true, false) => (addr, Vec::new()),
        (false, true) => (Vec::new(), addr),
        (false, false) => (Vec::new(), Vec::new()),
    };
    Some((scalars, index, offset))
}

/// Whether `inst` makes a lane's value from other lanes': a cross-lane read (DPP, lane reads
/// and writes, permutes, a lane count), a lane mask turned into a number, a sample whose
/// level of detail comes from neighbouring lanes.
fn across_lanes(inst: &Inst) -> bool {
    let name = inst.name();
    match &inst.fields {
        Fields::Valu(v) => {
            v.dpp.is_some()
                || ["v_readlane", "v_readfirstlane", "v_writelane", "v_permlane", "v_mbcnt"].iter().any(|p| name.starts_with(p))
        }
        Fields::Sop { .. } => {
            ["s_bcnt", "s_ff0", "s_ff1", "s_flbit", "s_quadmask", "s_wqm", "s_bitreplicate"].iter().any(|p| name.starts_with(p))
        }
        Fields::Image { .. } => {
            let tokens: Vec<&str> = name.split('_').collect();
            (name.starts_with("image_sample") || name.starts_with("image_gather4"))
                && !tokens.iter().any(|t| matches!(*t, "l" | "lz" | "d" | "cd"))
        }
        _ => false,
    }
}

/// J: the walk after J takes the candidate's triangle pointer (its candidate
/// register of meaning [`Meaning::Hit`]) by a select whose lane mask is a compare of the
/// decision register's value at J with a constant, under J's EXEC; which side of the select
/// the candidate is on and the compare's kind give the values that commit, which must be the
/// table's. The candidate's pointer is the one the edge into the body gives: neither the body
/// nor the walk from J to the select writes it.
fn commit_check(body: &Body, p: &Program, range: &Range) -> Result<(), String> {
    let Some(&(cand, _)) = body.candidates.iter().find(|c| c.1 == Meaning::Hit) else {
        return Err("commit: no candidate triangle pointer".into());
    };
    let (jb, ji) = range.j;
    let insts = &p.blocks[jb].insts;
    let mut select = None;
    for (k, inst) in insts.iter().enumerate().skip(ji) {
        if inst.name() == "v_cndmask_b32"
            && let Fields::Valu(v) = &inst.fields
            && v.src[..2].contains(&Operand::Vector { reg: cand, dwords: 1 })
        {
            select = Some((k, inst, v));
            break;
        }
        if inst.write(Reg::V(cand)).is_some() || inst.write(Reg::S(EXEC)).is_some() {
            return Err(format!("commit: J's block writes the candidate pointer or EXEC at {:#x} before its select", inst.machine.offset));
        }
    }
    let Some((k, select, v)) = select else {
        return Err("commit: no select of the candidate's triangle pointer in J's block from J on".into());
    };
    let plain = |v: &crate::gfx10::Valu| v.abs == 0 && v.neg == 0 && v.opsel == 0 && !v.clamp && v.omod == 0 && v.sdwa.is_none() && v.dpp.is_none();
    let this = Operand::Vector { reg: cand, dwords: 1 };
    if !plain(v) || v.src[0] == v.src[1] {
        return Err(format!("commit: the select at {:#x} is not a plain choice of the candidate's pointer", select.machine.offset));
    }
    // (true: the candidate where the mask is set)
    let on_set = v.src[1] == this;
    let mask = match v.src.get(2) {
        Some(&Operand::Scalar { code, .. }) => Reg::S(code),
        _ => Reg::S(crate::ir::VCC),
    };
    let m = select.read(mask).ok_or("commit: the select's mask is not read")?;
    let Some((cb, ci, cmp)) = p
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, block)| block.insts.iter().enumerate().map(move |(i, inst)| (b, i, inst)))
        .find(|(_, _, inst)| inst.writes.iter().any(|w| w.1 == m))
    else {
        return Err(format!("commit: the mask of the select at {:#x} is not an instruction's", select.machine.offset));
    };
    let Fields::Valu(cv) = &cmp.fields else {
        return Err("commit: the select's mask is not a compare".into());
    };
    let eq = match cmp.name() {
        "v_cmp_eq_u32" | "v_cmp_eq_i32" => true,
        "v_cmp_ne_u32" | "v_cmp_ne_i32" => false,
        _ => return Err(format!("commit: the select's mask comes from {} at {:#x}, not an equality compare", cmp.name(), cmp.machine.offset)),
    };
    let d = Operand::Vector { reg: body.decision, dwords: 1 };
    let value = match &cv.src[..] {
        [a, c] | [c, a] if *a == d && plain(cv) => constant(c),
        _ => None,
    };
    let Some(value) = value else {
        return Err(format!("commit: the compare at {:#x} is not of the decision register with a constant", cmp.machine.offset));
    };
    // The decision register's value the compare reads is the one at J.
    let read = cmp.read(Reg::V(body.decision)).ok_or("commit: the compare does not read the decision register")?;
    let at_j = if (cb, ci) == range.j {
        true
    } else if cb == jb && ci > ji && ci < k {
        !insts[ji..ci].iter().any(|i| i.write(Reg::V(body.decision)).is_some())
    } else {
        range.contains(cb, ci) && body_value_at_j(p, range, Reg::V(body.decision)) == Some(read)
    };
    if !at_j {
        return Err(format!("commit: the compare at {:#x} does not read the decision register's value at J", cmp.machine.offset));
    }
    // (the candidate's pointer as the edge into the body gives it)
    if range_insts(p, range).any(|i| i.write(Reg::V(cand)).is_some()) {
        return Err("commit: the body writes the candidate's triangle pointer".into());
    }
    let commit = if eq == on_set { Commit::Eq(value) } else { Commit::Ne(value) };
    if commit != body.commit {
        return Err(format!("commit: the walk commits where the decision register is {commit:?}, the table says {:?}", body.commit));
    }
    Ok(())
}

/// The body's instructions.
fn range_insts<'a>(p: &'a Program, range: &'a Range) -> impl Iterator<Item = &'a Inst> + 'a {
    p.blocks.iter().enumerate().flat_map(move |(b, block)| {
        block.insts.iter().enumerate().filter(move |(i, _)| range.contains(b, *i)).map(|(_, inst)| inst)
    })
}

/// The registers a walk's blocks `w` define (phis and instruction writes). Where the site has
/// a body: those its part outside the body writes, and VCC, which the substituted loop's test
/// writes, unless the substitution keeps VCC around the loop (`vcc_kept`, [`vcc_keeper`]); not
/// the phis, which join what the body left with what came into E (a
/// register only the body writes holds what the body left).
fn walk_defs(p: &Program, w: &[bool], body: Option<&Range>, vcc_kept: bool) -> HashSet<Reg> {
    let mut defined = HashSet::default();
    for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| w[*b]) {
        if body.is_none() {
            defined.extend(block.phis.iter().map(|ph| ph.reg));
        }
        for (i, inst) in block.insts.iter().enumerate() {
            if body.is_none_or(|r| !r.contains(b, i)) {
                defined.extend(inst.writes.iter().map(|w| w.0));
            }
        }
    }
    if body.is_some() && !vcc_kept {
        // (both halves of a wave64 program's VCC)
        defined.extend((0..1 + u8::from(p.wave64)).map(|k| Reg::S(crate::ir::VCC + k)));
    }
    defined
}

/// For a site with a body whose walk, body included, never writes VCC: the scalar register K
/// that keeps VCC from E to X' around the substituted loop, whose test writes VCC
/// ([`body_loop`]); `None` where the walk writes VCC itself, and the loop's write is one more
/// write of a register the walk defines. K is the lowest SGPR (for wave64 the lowest even
/// pair) that the walk outside the body writes and the body neither reads nor writes.
/// This is sound: on the console VCC at X is VCC at E, and with the moves it is again; K is
/// a register the walk defines, so the live-out check already refuses any read of it after
/// X, and the body, which neither reads nor writes it, does not see or change it.
fn vcc_keeper(p: &Program, w: &[bool], range: &Range) -> Result<Option<u8>, String> {
    let n = 1 + u8::from(p.wave64);
    let vcc: Vec<Reg> = (0..n).map(|i| Reg::S(crate::ir::VCC + i)).collect();
    let walk = || {
        p.blocks
            .iter()
            .enumerate()
            .filter(|(b, _)| w[*b])
            .flat_map(|(b, block)| block.insts.iter().enumerate().map(move |(i, inst)| (b, i, inst)))
    };
    if walk().any(|(_, _, inst)| vcc.iter().any(|&r| inst.write(r).is_some())) {
        return Ok(None);
    }
    if range_insts(p, range).any(|inst| vcc.iter().any(|&r| inst.read(r).is_some())) {
        return Err("VCC: the body reads VCC, which the substituted loop's test writes".into());
    }
    let written = |r: Reg| walk().any(|(b, i, inst)| !range.contains(b, i) && inst.write(r).is_some());
    let in_body = |r: Reg| range_insts(p, range).any(|inst| inst.read(r).is_some() || inst.write(r).is_some());
    (0..crate::ir::VCC)
        .step_by(usize::from(n))
        .find(|&k| (k..k + n).all(|r| written(Reg::S(r)) && !in_body(Reg::S(r))))
        .map(Some)
        .ok_or_else(|| "VCC: no scalar register the walk defines and the body leaves alone to keep VCC around the loop".into())
}

/// For a body run once per instance: four scalar registers (below VCC) that the walk outside
/// the body writes and the body neither reads nor writes, other than VCC's keeper `vcc`: the
/// lowest. Sound as [`vcc_keeper`]'s K is: the walk defines them, so the live-out check refuses
/// any read of them after X, and the body neither sees nor changes them.
fn waterfall_sgprs(p: &Program, w: &[bool], range: &Range, vcc: Option<u8>) -> Result<[u8; 4], String> {
    let written = |r: Reg| {
        p.blocks
            .iter()
            .enumerate()
            .filter(|(b, _)| w[*b])
            .any(|(b, block)| block.insts.iter().enumerate().any(|(i, inst)| !range.contains(b, i) && inst.write(r).is_some()))
    };
    let in_body = |r: Reg| range_insts(p, range).any(|inst| inst.read(r).is_some() || inst.write(r).is_some());
    let found: Vec<u8> = (0..crate::ir::VCC)
        .filter(|&k| Some(k) != vcc && written(Reg::S(k)) && !in_body(Reg::S(k)))
        .take(4)
        .collect();
    found.try_into().map_err(|_| "waterfall: not four scalar registers the walk defines and the body leaves alone".into())
}

/// The highest VGPR any instruction names.
fn highest_vgpr(p: &Program) -> Option<u8> {
    p.blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .flat_map(|i| i.reads.iter().chain(&i.writes))
        .filter_map(|(r, _)| match r {
            Reg::V(v) => Some(*v),
            _ => None,
        })
        .max()
}

/// The one block at `offset` (copies of blocks share an offset: then none).
fn block_at(p: &Program, offset: usize) -> Option<usize> {
    let mut at = p.blocks.iter().enumerate().filter(|(_, b)| b.offset == offset).map(|(i, _)| i);
    let first = at.next()?;
    at.next().is_none().then_some(first)
}

/// The instruction at `offset`, with its block.
fn inst_at(p: &Program, offset: usize) -> Option<(usize, &Inst)> {
    p.blocks
        .iter()
        .enumerate()
        .find_map(|(b, block)| block.insts.iter().find(|i| i.machine.offset == offset).map(|i| (b, i)))
}

/// The registers of an operand (scalars and VGPRs only).
fn regs_of(op: &Operand) -> Vec<Reg> {
    match *op {
        Operand::Scalar { code, dwords } => (0..dwords).map(|k| Reg::S(code + k)).collect(),
        Operand::Vector { reg, dwords } => (0..dwords).map(|k| Reg::V(reg + k)).collect(),
        _ => Vec::new(),
    }
}

/// The VGPRs whose old value `inst` reads in the lanes it writes, as the lowering reads it:
/// an accumulator (`v_fmac_f32`, `v_mac_*`, `v_dot*c`), `v_writelane_b32` (the other lanes
/// keep theirs), and a write of part of a register (a 16-bit result, an SDWA destination
/// that keeps the other bits, a `_d16` load). [`crate::ir::operand_reads`] leaves them out.
fn old_reads(inst: &Inst) -> Vec<Reg> {
    let name = inst.name();
    let keeps = match &inst.fields {
        Fields::Valu(v) => {
            name.contains("mac_")
                || name.starts_with("v_dot") && name.contains("c_")
                || name == "v_writelane_b32"
                || match v.sdwa {
                    Some(s) => s.dst_sel < 6 && s.dst_unused == 2,
                    None => super::made::partial(name),
                }
        }
        _ => (name.contains("load") || name.contains("read")) && (name.ends_with("_d16") || name.ends_with("_d16_hi")),
    };
    if !keeps {
        return Vec::new();
    }
    inst.writes.iter().map(|w| w.0).filter(|r| matches!(r, Reg::V(_))).collect()
}

/// The registers `inst` reads as operands, with the old values of [`old_reads`].
fn reads_of(p: &Program, inst: &Inst) -> Vec<Reg> {
    let mut regs = crate::ir::operand_reads(p, inst);
    for r in old_reads(inst) {
        if !regs.contains(&r) {
            regs.push(r);
        }
    }
    regs
}

/// Checks 1 to 3, the ray and t min registers; the walk's blocks.
fn check_site(site: &Site, p: &Program) -> Result<Vec<bool>, String> {
    let e = block_at(p, site.entry).ok_or_else(|| "entry: no single block at E".to_string())?;
    let x = block_at(p, site.exit).ok_or_else(|| "exit: no single block at X".to_string())?;
    // W: reachable from E without passing X.
    let mut w = vec![false; p.blocks.len()];
    let mut work = vec![e];
    w[e] = true;
    let mut reaches_x = false;
    while let Some(b) = work.pop() {
        for s in p.blocks[b].exit.successors() {
            if s == x {
                reaches_x = true;
                continue;
            }
            if !w[s] {
                w[s] = true;
                work.push(s);
            }
        }
    }
    if !reaches_x {
        return Err("exit: X is not reached from E".into());
    }
    // 1. One entry, one exit. A block no path from the program's entry reaches has no edges
    // (an `s_nop` after a branch, falling into a loop head).
    let mut reached = vec![false; p.blocks.len()];
    for b in crate::ir::reverse_postorder(&p.blocks) {
        reached[b] = true;
    }
    if !reached[e] {
        return Err("entry: E is not reached from the program's entry".into());
    }
    for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| w[*b]) {
        if b != e && block.preds.iter().any(|&q| !w[q] && reached[q]) {
            return Err("one entry: an edge from outside enters the walk past E".into());
        }
        if block.exit.successors().iter().any(|&s| !w[s] && s != x) {
            return Err("one exit: an edge leaves the walk elsewhere than to X".into());
        }
    }
    let outside: Vec<usize> = p.blocks[e].preds.iter().copied().filter(|&q| !w[q] && reached[q]).collect();
    if outside.is_empty() {
        return Err("entry: E is not entered from outside the walk".into());
    }
    let walk = || p.blocks.iter().enumerate().filter(|(b, _)| w[*b]).flat_map(|(_, b)| b.insts.iter());
    // 2. The node tests: the listed ones, in the listed form.
    let tests: Vec<&Inst> = walk().filter(|i| i.name().starts_with("image_bvh")).collect();
    let (name, node_dwords) = match site.bottom {
        None => ("image_bvh64_intersect_ray", 2),
        Some(_) => ("image_bvh_intersect_ray", 1),
    };
    let listed: Vec<usize> = std::iter::once(site.test).chain(site.bottom).collect();
    if tests.len() != listed.len()
        || listed.iter().any(|&o| !tests.iter().any(|t| t.machine.offset == o && t.name() == name))
    {
        return Err(format!("node tests: not exactly the listed ones in the walk, as {name}"));
    }
    let test = tests.iter().find(|t| t.machine.offset == site.test).expect("found above");
    let Fields::Image { addr, .. } = &test.fields else {
        return Err("node tests: not an image instruction".into());
    };
    let regs: Vec<u8> = addr
        .iter()
        .flat_map(regs_of)
        .filter_map(|r| match r {
            Reg::V(v) => Some(v),
            _ => None,
        })
        .collect();
    if regs.len() != node_dwords + 10 {
        return Err("ray: the node test names other registers than the listed ones".into());
    }
    for (&named, &r) in regs[node_dwords..node_dwords + 7].iter().zip(&site.ray) {
        if r & RAY_SGPR == 0 {
            if u16::from(named) != r {
                return Err("ray: the node test names other registers than the listed ones".into());
            }
            continue;
        }
        // An SGPR the walk copies into the test's register just before the test, and does
        // not write: its value at E is the one every test reads.
        let s = Reg::S(r as u8);
        if r > RAY_SGPR | 0xff || walk().any(|i| i.write(s).is_some()) {
            return Err("ray: the walk writes a listed scalar ray register".into());
        }
        let copied = unique_inst(p, site.test).is_some_and(|(b, i)| {
            let last = p.blocks[b].insts[..i].iter().rev().find(|inst| inst.write(Reg::V(named)).is_some());
            last.is_some_and(|inst| {
                inst.name() == "v_mov_b32"
                    && matches!(&inst.fields, Fields::Valu(v) if v.abs == 0 && v.neg == 0 && v.sdwa.is_none() && v.dpp.is_none()
                        && v.src.len() == 1 && regs_of(&v.src[0]) == [s])
            })
        });
        if !copied {
            return Err("ray: a listed scalar ray register is not what the node test's register holds".into());
        }
    }
    // T min from a register: one the walk does not write, read by the listed test in W.
    if let Tmin::Reg { reg, test } = site.tmin {
        if walk().any(|i| i.write(Reg::V(reg)).is_some()) {
            return Err("t min: the walk writes its register".into());
        }
        if !walk().any(|i| i.machine.offset == test && i.read(Reg::V(reg)).is_some()) {
            return Err("t min: the listed triangle test is not in the walk or does not read it".into());
        }
    }
    // Lane flags from a register: one the walk reads and does not write (its value at E is
    // the one every lane's walk takes).
    if let Some(reg) = site.lane_flags {
        if walk().any(|i| i.write(Reg::V(reg)).is_some()) {
            return Err("lane flags: the walk writes their register".into());
        }
        if !walk().any(|i| i.read(Reg::V(reg)).is_some()) {
            return Err("lane flags: the walk does not read their register".into());
        }
    }
    stack_check(site, p, &w, x)?;
    // 3. No store, atomic or export in the walk; LDS writes are its stack, and the exchange
    // that pops it (the top taken, the empty mark put) is the only LDS atomic allowed.
    for inst in walk() {
        let name = inst.name();
        let memory = matches!(
            inst.fields,
            Fields::Smem { .. } | Fields::Flat { .. } | Fields::Buffer { .. } | Fields::Image { .. }
        );
        if matches!(inst.fields, Fields::Exp { .. })
            || memory && (name.contains("store") || name.contains("atomic"))
            || name == "s_sendmsg"
        {
            return Err("side effects: the walk stores, exports or sends".into());
        }
        if let Fields::Ds { gds, .. } = inst.fields {
            let plain = ["ds_read", "ds_write", "ds_swizzle", "ds_permute", "ds_bpermute"]
                .iter()
                .any(|p| name.starts_with(p));
            if gds || !(plain || name == "ds_wrxchg_rtn_b32") {
                return Err(format!("side effects: the walk holds an LDS atomic ({name})"));
            }
        }
    }
    Ok(w)
}

/// The stack registers a site lists ([`Meaning::Stack`]): each one the walk writes with
/// `v_writelane_b32`, and one X's block writes, in its first instruction that reads or writes
/// the register or writes EXEC, without reading its old value: in the lanes that run the walk
/// (EXEC at X is EXEC at E) what the query gives in it is never read.
fn stack_check(site: &Site, p: &Program, w: &[bool], x: usize) -> Result<(), String> {
    for &(reg, _) in site.outputs.iter().filter(|o| o.1 == Meaning::Stack) {
        let r = Reg::V(reg);
        let lane_writes = p.blocks.iter().enumerate().filter(|(b, _)| w[*b]).flat_map(|(_, b)| b.insts.iter());
        if !lane_writes.clone().any(|i| i.name() == "v_writelane_b32" && i.write(r).is_some()) {
            return Err(format!("stack: the walk writes no lane of v{reg}"));
        }
        let first = p.blocks[x]
            .insts
            .iter()
            .find(|i| i.write(r).is_some() || reads_of(p, i).contains(&r) || i.write(Reg::S(EXEC)).is_some());
        let written = first.is_some_and(|i| i.write(r).is_some() && !reads_of(p, i).contains(&r) && i.write(Reg::S(EXEC)).is_none());
        if !written {
            return Err(format!("stack: X does not write v{reg} before anything reads it"));
        }
    }
    Ok(())
}

/// Whether EXEC at X is EXEC at E, as the query leaves it: X's first instruction sets EXEC
/// from a register without reading it (check 4 then covers that register), or every edge
/// from the walk into X carries EXEC as it was at E. The latter by a must-analysis over W of
/// the registers that hold E's EXEC: a copy carries it, a save of EXEC carries its old value,
/// an AND or OR of two such registers is it again; any other write ends it.
///
/// A wave64 program's lane masks are register pairs (`s_mov_b64`, `s_and_b64`,
/// `s_and_saveexec_b64`...), each named here by its first register: a copy or an AND or OR
/// carries a pair that holds E's EXEC whole, and a write of either register of a pair ends it.
/// A write of one half of EXEC (`exec_lo`, `exec_hi`) is no copy of a mask and ends it. EXEC
/// is the console wave's, all 64 lanes; its lanes are the lanes a query runs in whichever host
/// wave holds them (the lowering keeps each lane's bit as its own condition).
fn exec_kept(p: &Program, w: &[bool], e: usize, x: usize) -> bool {
    let exec = Reg::S(EXEC);
    // (the mask forms of the program's wave size, and how many registers a mask takes)
    let (mov, and, or, width) =
        if p.wave64 { ("s_mov_b64", "s_and_b64", "s_or_b64", 2) } else { ("s_mov_b32", "s_and_b32", "s_or_b32", 1) };
    // The first register of a mask operand or destination: `width` registers in a row.
    let mask = |regs: Vec<Reg>| match regs[..] {
        [r] if width == 1 => Some(r),
        [Reg::S(a), Reg::S(b)] if width == 2 && b == a + 1 => Some(Reg::S(a)),
        _ => None,
    };
    if let Some(first) = p.blocks[x].insts.first()
        && first.name() == mov
        && (0..width).all(|k| first.write(Reg::S(EXEC + k)).is_some())
        && (0..width).all(|k| first.read(Reg::S(EXEC + k)).is_none())
    {
        return true;
    }
    let transfer = |held: &mut BTreeSet<Reg>, inst: &Inst| {
        let name = inst.name();
        let before = held.clone();
        let src: Vec<Option<Reg>> = match &inst.fields {
            Fields::Sop { src, .. } => src.iter().map(|o| mask(regs_of(o))).collect(),
            _ => Vec::new(),
        };
        let held_src = |k: usize| src.get(k).copied().flatten().is_some_and(|s| before.contains(&s));
        let dst = match &inst.fields {
            Fields::Sop { dst: Some(d), .. } => mask(regs_of(d)),
            _ => None,
        };
        let carried = match name {
            n if n == mov => held_src(0),
            n if n == and || n == or => held_src(0) && held_src(1),
            // (a save of a mask of the program's width)
            _ if name.contains("saveexec") && name.ends_with(if width == 2 { "_b64" } else { "_b32" }) => {
                before.contains(&exec)
            }
            _ => false,
        };
        for (r, _) in &inst.writes {
            held.remove(r);
            // (the pair whose second register it is)
            if let Reg::S(s) = *r
                && width == 2
                && s > 0
            {
                held.remove(&Reg::S(s - 1));
            }
        }
        if carried && let Some(d) = dst {
            held.insert(d);
        }
    };
    let order = crate::ir::reverse_postorder(&p.blocks);
    // `None`: not reached yet (every register).
    let mut out: Vec<Option<BTreeSet<Reg>>> = vec![None; p.blocks.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for &b in order.iter().filter(|&&b| w[b]) {
            let mut held: Option<BTreeSet<Reg>> = (b == e).then(|| BTreeSet::from([exec]));
            for &q in p.blocks[b].preds.iter().filter(|&&q| w[q]) {
                if let Some(o) = &out[q] {
                    held = Some(match held {
                        None => o.clone(),
                        Some(h) => h.intersection(o).copied().collect(),
                    });
                }
            }
            let Some(mut held) = held else { continue };
            for inst in &p.blocks[b].insts {
                transfer(&mut held, inst);
            }
            if out[b].as_ref() != Some(&held) {
                out[b] = Some(held);
                changed = true;
            }
        }
    }
    p.blocks[x]
        .preds
        .iter()
        .filter(|&&q| w[q])
        .all(|&q| out[q].as_ref().is_some_and(|o| o.contains(&exec)))
}

/// Whether `inst` reads `r` only as the committed-status test reads a node pointer: a
/// compare of it with 0 for equality, or its bit 2 (`r & 4`), which is 0 for a committed
/// pointer (a triangle's) and for the query's 1 alike. Either gives the same for the walk's
/// pointer and the query's value.
fn status_test(inst: &Inst, r: Reg) -> bool {
    // (a scalar pointer, [`Body::scalars`]: `s_cmp_eq_u32` / `s_cmp_lg_u32` with 0)
    if let (Reg::S(code), Fields::Sop { src, .. }) = (r, &inst.fields) {
        let this = Operand::Scalar { code, dwords: 1 };
        let zero = Operand::Const(128);
        return matches!(inst.name(), "s_cmp_eq_u32" | "s_cmp_lg_u32") && (src[..] == [this, zero] || src[..] == [zero, this]);
    }
    let Reg::V(reg) = r else { return false };
    let Fields::Valu(v) = &inst.fields else { return false };
    if v.abs != 0 || v.neg != 0 || v.opsel != 0 || v.clamp || v.omod != 0 || v.sdwa.is_some() || v.dpp.is_some() {
        return false;
    }
    // (inline constants: code 128 + n is n)
    let constant = match inst.name() {
        "v_cmp_eq_u32" | "v_cmp_ne_u32" | "v_cmpx_eq_u32" | "v_cmpx_ne_u32" | "v_cmp_eq_i32" | "v_cmp_ne_i32"
        | "v_cmpx_eq_i32" | "v_cmpx_ne_i32" => 128,
        "v_and_b32" => 132,
        _ => return false,
    };
    let this = Operand::Vector { reg, dwords: 1 };
    let c = Operand::Const(constant);
    v.src[..] == [c, this] || v.src[..] == [this, c]
}

/// Why a check gave up: a condition outgrew the table of [`Bools`], after which every
/// condition built is wrong.
const TOO_LARGE: &str = "lane conditions too large";

/// The block of a read by an instruction that reads other lanes' registers ([`lane_live_in`]
/// follows one lane, and such a read sees another lane's value wherever that lane
/// is): no write on the reading lane's way ends it, and it always counts.
const ANYWHERE: usize = usize::MAX;

/// The reads that may see a register's value: per block holding such reads, the lanes in
/// which one of them still sees it ([`ANYWHERE`] for reads of other lanes' registers).
type Reads = BTreeMap<usize, Bool>;

/// Live registers with the reads that may see them.
type Live = BTreeMap<Reg, Reads>;

/// The program's lane conditions as the lowering emits it, on a copy of
/// the structuriser's booleans in which the checks build their own.
///
/// A condition names lanes by the structuriser's atoms, each a lane's bit of a mask that is a
/// function of one SSA value. Outside loops an atom has one value per lane, so conditions
/// about one lane at different places can be met together. A value defined in a loop has one
/// value per pass: a condition carried from one pass to another (over a back edge), or
/// between a pass and code outside the loop that does not see that pass (backwards to the
/// code before the loop, forwards to the code after it), forgets its atoms born in the loop.
/// It then holds for any value of them, so it takes in every lane it took in before: that
/// errs toward "live" and "derived", never away from them.
struct Lanes<'a> {
    p: &'a Program,
    b: Bools,
    /// Reverse-postorder index of each block (`usize::MAX`: not reached).
    index: Vec<usize>,
    /// Per block, in predecessor order (the order of its phis' arguments): the predecessor,
    /// and whether over its taken edge (the first successor).
    incoming: Vec<Vec<(usize, bool)>>,
    /// Per loop header: its loop's blocks, by reverse-postorder index.
    loops: HashMap<usize, Vec<bool>>,
    /// Per block: the headers of the loops holding it.
    within: Vec<Vec<usize>>,
    /// Per block: its mask joins, each its variable and what each predecessor brings.
    joins: Vec<Vec<(Bool, Vec<Bool>)>>,
    guards: Vec<Vec<Option<Bool>>>,
    reach: Vec<Bool>,
    /// Per block closed by a branch on a lane condition: when a lane takes it.
    when: Vec<Option<Bool>>,
    /// The block defining each value.
    defs: HashMap<Value, usize>,
    /// The first-lane reads of the proven per-lane resource loops: each lane's own value
    /// (`lower.rs`).
    own: HashSet<Value>,
    /// What the lane reads of [`active_lane_reads`] give: a lane of EXEC's.
    active: HashSet<Value>,
    /// Per block: the site whose walk holds it.
    walk_of: Vec<Option<usize>>,
    /// Per site: its walk's blocks, by reverse-postorder index.
    walk_sets: Vec<Vec<bool>>,
    /// The lane's bit of each select's condition (`v_cndmask_b32`, wave32), by the value of
    /// its mask, where the structuriser knows it or the mask is a constant: a select reads
    /// each operand only in the lanes that pick it ([`Self::pick`]).
    selects: HashMap<Value, Bool>,
}

impl<'a> Lanes<'a> {
    /// The conditions of `st`, the structurised `p`, with the compares of the per-lane
    /// resource loops that resource tracking proved (`res`) true in every lane: so
    /// `lower.rs` `valu` emits them, and each lane that enters such a loop runs its body once
    /// and leaves (its retry mask is empty).
    fn new(p: &'a Program, st: &Structured, res: Option<&crate::resource::Resources>) -> Result<Self, String> {
        let mut b = st.bools.clone();
        let mut proven = Vec::new();
        let mut own = HashSet::default();
        if let Some(res) = res {
            own.extend(res.waterfall.reads.iter().copied());
            for &(blk, i) in &res.waterfall.compares {
                let inst = &p.blocks[blk].insts[i];
                // (the lane atom of a compare names the low dword of the mask it writes)
                let mask = if inst.name().starts_with("v_cmpx") {
                    inst.write(Reg::S(EXEC))
                } else {
                    inst.writes.iter().find(|w| matches!(w.0, Reg::S(_))).map(|w| w.1)
                };
                if let Some(var) = mask.and_then(|v| b.var(Atom::Lane(v))) {
                    proven.push(var);
                }
            }
        }
        let lowered = |b: &mut Bools, x: Bool| proven.iter().fold(x, |x, &v| b.compose(x, v, Bool::TRUE));
        let guards = st
            .guards
            .iter()
            .map(|block| block.iter().map(|g| g.map(|g| lowered(&mut b, g))).collect())
            .collect();
        let reach = st.reach.iter().map(|&r| lowered(&mut b, r)).collect();
        let when = st
            .exits
            .iter()
            .map(|e| match *e {
                crate::structure::LaneExit::Branch { when, .. } => Some(lowered(&mut b, when)),
                _ => None,
            })
            .collect();
        let active = active_lane_reads(p);
        // (a mask written as a constant: no lane's bit, or every lane's)
        let mut selects = HashMap::default();
        if !p.wave64 {
            let mut constants: HashMap<Value, Bool> = HashMap::default();
            for inst in p.blocks.iter().flat_map(|b| &b.insts) {
                if let (Fields::Sop { src, .. }, "s_mov_b32", Some(&(Reg::S(_), w))) = (&inst.fields, inst.name(), inst.writes.first()) {
                    match src.first().and_then(constant) {
                        Some(0) => drop(constants.insert(w, Bool::FALSE)),
                        Some(u32::MAX) => drop(constants.insert(w, Bool::TRUE)),
                        _ => {}
                    }
                }
            }
            for inst in p.blocks.iter().flat_map(|b| &b.insts) {
                let Some(m) = select_mask(inst) else { continue };
                let bit = match st.masks.get(&m) {
                    Some(&x) => Some(lowered(&mut b, x)),
                    None => constants.get(&m).copied(),
                };
                if let Some(x) = bit {
                    selects.insert(m, x);
                }
            }
        }
        let n = p.blocks.len();
        let mut defs = HashMap::default();
        for (blk, block) in p.blocks.iter().enumerate() {
            defs.extend(block.phis.iter().map(|ph| (ph.value, blk)));
            defs.extend(block.insts.iter().flat_map(|i| i.writes.iter()).map(|w| (w.1, blk)));
        }
        // (in the order of the joins' values: the same conditions from run to run)
        let mut masks: Vec<(&Value, &Vec<Bool>)> = st.phi_masks.iter().collect();
        masks.sort_unstable_by_key(|m| *m.0);
        let mut joins = vec![Vec::new(); n];
        for (id, brought) in masks {
            if let (Some(&blk), Some(var)) = (defs.get(id), b.var(Atom::Phi(*id))) {
                let brought = brought.iter().map(|&m| lowered(&mut b, m)).collect();
                joins[blk].push((var, brought));
            }
        }
        let order = crate::ir::reverse_postorder(&p.blocks);
        let mut index = vec![usize::MAX; n];
        for (i, &blk) in order.iter().enumerate() {
            index[blk] = i;
        }
        let mut incoming = vec![Vec::new(); n];
        for (q, block) in p.blocks.iter().enumerate() {
            for (k, s) in block.exit.successors().into_iter().enumerate() {
                incoming[s].push((q, k == 0));
            }
        }
        // Natural loops: each back edge's header with the blocks that reach the edge's
        // source without passing the header (the graph is reducible: `structure`).
        let mut loops: HashMap<usize, Vec<bool>> = HashMap::default();
        for &q in &order {
            for s in p.blocks[q].exit.successors() {
                if index[s] > index[q] {
                    continue;
                }
                let set = loops.entry(s).or_insert_with(|| vec![false; order.len()]);
                set[index[s]] = true;
                let mut work = vec![q];
                while let Some(x) = work.pop() {
                    if index[x] == usize::MAX || std::mem::replace(&mut set[index[x]], true) {
                        continue;
                    }
                    work.extend(p.blocks[x].preds.iter().copied());
                }
            }
        }
        let within = (0..n)
            .map(|blk| {
                let mut hs: Vec<usize> =
                    loops.iter().filter(|(_, set)| index[blk] != usize::MAX && set[index[blk]]).map(|(&h, _)| h).collect();
                hs.sort_unstable();
                hs
            })
            .collect();
        if b.overflowed() {
            return Err("lane conditions too large".into());
        }
        Ok(Lanes {
            p,
            b,
            index,
            incoming,
            loops,
            within,
            joins,
            guards,
            reach,
            when,
            defs,
            own,
            active,
            walk_of: vec![None; n],
            walk_sets: Vec::new(),
            selects,
        })
    }

    /// The sites' walks (each the blocks of one).
    fn set_walks(&mut self, walks: &[Vec<bool>]) {
        let reached = self.index.iter().filter(|&&i| i != usize::MAX).count();
        self.walk_sets = walks
            .iter()
            .map(|w| {
                let mut set = vec![false; reached];
                for (blk, _) in w.iter().enumerate().filter(|(_, x)| **x) {
                    if self.index[blk] != usize::MAX {
                        set[self.index[blk]] = true;
                    }
                }
                set
            })
            .collect();
        for (k, w) in walks.iter().enumerate() {
            for (blk, _) in w.iter().enumerate().filter(|(_, x)| **x) {
                self.walk_of[blk] = Some(k);
            }
        }
        // Which lanes reach code kept outside the walks is said of the program as it is, in
        // part by the walks' conditions, which the substitution takes away: what is left
        // holds for any value of them (a block's reach only ever says which lanes may run it).
        for blk in 0..self.reach.len() {
            if self.walk_of[blk].is_none() {
                self.reach[blk] = self.forget_walks(self.reach[blk]);
            }
        }
    }

    /// `c` with the atoms born in any walk forgotten.
    fn forget_walks(&mut self, c: Bool) -> Bool {
        if c == Bool::FALSE || c == Bool::TRUE {
            return c;
        }
        let walks = &self.walk_sets;
        self.b.forget_where(c, &|i| walks.iter().any(|w| w.get(i).copied().unwrap_or(false)))
    }

    fn or(&mut self, a: Bool, c: Bool) -> Bool {
        self.b.or(a, c)
    }

    fn and(&mut self, a: Bool, c: Bool) -> Bool {
        self.b.and(a, c)
    }

    fn not(&mut self, a: Bool) -> Bool {
        self.b.not(a)
    }

    /// What holds in a lane that leaves block `q` over its taken edge (`taken`) or the other.
    fn edge(&mut self, q: usize, taken: bool) -> Bool {
        match (self.when[q], self.p.blocks[q].exit) {
            (Some(w), Exit::Branch { taken: t, not_taken: nt }) if t != nt => {
                if taken {
                    w
                } else {
                    self.b.not(w)
                }
            }
            _ => Bool::TRUE,
        }
    }

    /// `c` with the atoms born in the loops of `headers` forgotten.
    fn forget_loops(&mut self, c: Bool, headers: &[usize]) -> Bool {
        if headers.is_empty() || c == Bool::FALSE || c == Bool::TRUE {
            return c;
        }
        let loops = &self.loops;
        let inside = |h: &usize, i: usize| loops.get(h).is_some_and(|set| set.get(i).copied().unwrap_or(false));
        self.b.forget_where(c, &|i| headers.iter().any(|h| inside(h, i)))
    }

    /// `c` with the atoms born in site `k`'s walk, and in the loops of `headers`, forgotten.
    fn forget_walk(&mut self, c: Bool, k: usize, headers: &[usize]) -> Bool {
        if c == Bool::FALSE || c == Bool::TRUE {
            return c;
        }
        let (loops, walk) = (&self.loops, &self.walk_sets[k]);
        let inside = |h: &usize, i: usize| loops.get(h).is_some_and(|set| set.get(i).copied().unwrap_or(false));
        self.b.forget_where(c, &|i| walk.get(i).copied().unwrap_or(false) || headers.iter().any(|h| inside(h, i)))
    }

    /// The headers of the loops holding `from` or `also` and not `to`.
    fn left(&self, from: usize, also: Option<usize>, to: usize) -> Vec<usize> {
        let mut hs: Vec<usize> = self.within[from].iter().chain(also.map_or(&[][..], |d| &self.within[d][..])).copied().collect();
        hs.retain(|h| !self.within[to].contains(h));
        hs.sort_unstable();
        hs.dedup();
        hs
    }

    /// Backwards over the edge into block `s` from its `n`-th predecessor: of the lanes at
    /// that predecessor's end, those that go to `s` and for which `c` then holds at `s`.
    fn carry_back(&mut self, c: Bool, s: usize, n: usize) -> Bool {
        if c == Bool::FALSE {
            return c;
        }
        let (q, taken) = self.incoming[s][n];
        let c = if self.index[s] <= self.index[q] {
            // back to the previous pass
            self.forget_loops(c, &[s])
        } else {
            // A mask joined at `s` is, in a lane that comes from `q`, the one `q` brings.
            let mut c = c;
            for k in 0..self.joins[s].len() {
                let (var, f) = (self.joins[s][k].0, self.joins[s][k].1[n]);
                c = self.b.compose(c, var, f);
            }
            // into a loop's first pass from before it
            if self.loops.contains_key(&s) { self.forget_loops(c, &[s]) } else { c }
        };
        let e = self.edge(q, taken);
        self.b.and(c, e)
    }

    /// Forwards over the same edge: of the lanes at the predecessor's end in which `c` holds
    /// (about a value defined in block `d`), those that arrive at `s` over it.
    fn carry_fwd(&mut self, c: Bool, s: usize, n: usize, d: Option<usize>) -> Bool {
        if c == Bool::FALSE {
            return c;
        }
        let (q, taken) = self.incoming[s][n];
        // Out of a walk, which the query replaces: what the walk's code says is gone.
        if let Some(k) = self.walk_of[q].filter(|&k| self.walk_of[s] != Some(k)) {
            let out = self.left(q, d, s);
            return self.forget_walk(c, k, &out);
        }
        let e = self.edge(q, taken);
        let c = self.b.and(c, e);
        let reach = self.reach[q];
        let c = self.b.and(c, reach);
        if self.index[s] <= self.index[q] {
            // into the next pass
            return self.forget_loops(c, &[s]);
        }
        let out = self.left(q, d, s);
        let mut c = self.forget_loops(c, &out);
        for k in 0..self.joins[s].len() {
            let (var, f) = (self.joins[s][k].0, self.joins[s][k].1[n]);
            let differ = self.b.xor(var, f);
            let same = self.b.not(differ);
            c = self.b.and(c, same);
        }
        c
    }

    /// `c`, which says in which lanes value `v` is so, where block `u` reads `v`: out of the
    /// loops holding its definition and not `u`.
    fn at_use(&mut self, c: Bool, v: Value, u: usize) -> Bool {
        match self.defs.get(&v) {
            Some(&d) if c != Bool::FALSE => {
                let out = self.left(d, None, u);
                self.forget_loops(c, &out)
            }
            _ => c,
        }
    }

    /// Whether some lane can run instruction `i` of block `blk` with `c` holding.
    fn runs(&mut self, blk: usize, i: usize, c: Bool) -> bool {
        if c == Bool::FALSE {
            return false;
        }
        let mut all = vec![(self.reach[blk], true), (c, true)];
        all.extend(self.guards[blk][i].map(|g| (g, true)));
        self.b.meet(&all)
    }

    /// The lanes in which what `inst` writes to `r` (block `blk`, index `i`) carries what
    /// `of` follows, where its new value carries it in `new`: a vector write under a guard is
    /// a choice per lane, the new value in the guard's lanes and the old one in the others;
    /// a write that keeps part of the old value or adds into it ([`old_reads`]) carries the
    /// old value in every lane. Only lanes that reach the block hold what it writes.
    fn written(&mut self, of: &HashMap<Value, Bool>, inst: &Inst, blk: usize, i: usize, r: Reg, new: Bool) -> Bool {
        let old = |s: &mut Self| match inst.read(r).and_then(|v| of.get(&v).map(|&c| (v, c))) {
            Some((v, c)) => s.at_use(c, v, blk),
            None => Bool::FALSE,
        };
        let c = match self.guards[blk][i] {
            _ if old_reads(inst).contains(&r) => {
                let old = old(self);
                self.b.or(new, old)
            }
            Some(g) if matches!(r, Reg::V(_)) => {
                let old = old(self);
                let ran = self.b.and(g, new);
                let ng = self.b.not(g);
                let kept = self.b.and(ng, old);
                self.b.or(ran, kept)
            }
            _ => new,
        };
        let reach = self.reach[blk];
        self.b.and(c, reach)
    }

    /// The lanes in which the registers `data` that `inst` (in block `blk`) reads carry what
    /// `of` follows (a select's operand only in the lanes that pick it, [`Self::pick`]). An
    /// instruction that reads other lanes' registers carries it in every lane if any lane's
    /// does.
    fn sources(&mut self, of: &HashMap<Value, Bool>, inst: &Inst, blk: usize, data: &[Reg]) -> Bool {
        let mut c = Bool::FALSE;
        for &(r, v) in &inst.reads {
            if let Some(&x) = of.get(&v).filter(|_| data.contains(&r)) {
                let mut x = self.at_use(x, v, blk);
                if let Some(k) = self.pick(inst, blk, r) {
                    x = self.b.and(x, k);
                }
                c = self.b.or(c, x);
            }
        }
        if c != Bool::FALSE && other_lanes(inst, &self.own) { Bool::TRUE } else { c }
    }

    /// The registers among `operands` through which `inst` (in block `blk`) reads a value
    /// `of` gives, each with the lanes in which it does: the lanes `of` gives where `inst`
    /// reads its own lane's register (a select's operand only in the lanes that pick it,
    /// [`Self::pick`]), every lane where it reads other lanes' (a read across lanes is a read
    /// in any lane).
    fn used(&mut self, of: &HashMap<Value, Bool>, inst: &Inst, blk: usize, operands: &[Reg]) -> Vec<(Reg, Bool)> {
        let anywhere = other_lanes(inst, &self.own);
        let mut out = Vec::new();
        for &(r, v) in inst.reads.iter().filter(|(r, _)| operands.contains(r)) {
            if let Some(&c) = of.get(&v).filter(|&&c| c != Bool::FALSE) {
                if anywhere {
                    out.push((r, Bool::TRUE));
                    continue;
                }
                let mut c = self.at_use(c, v, blk);
                if let Some(k) = self.pick(inst, blk, r) {
                    c = self.b.and(c, k);
                }
                out.push((r, c));
            }
        }
        out
    }

    /// For a select of a register into itself (`v_cndmask_b32 v<d>` with `v<d>` one of its
    /// operands, [`Self::pick`]): the register, and the lanes that keep its value.
    fn keeps(&mut self, inst: &Inst, blk: usize) -> Option<(Reg, Bool)> {
        let [(d @ Reg::V(_), _)] = inst.writes[..] else { return None };
        let k = self.pick(inst, blk, d)?;
        Some((d, k))
    }

    /// The lanes in which select `inst` (in block `blk`) reads register `r` as an operand
    /// where it is one of its two operands and not the other, and the select's condition is
    /// known ([`Self::selects`]): the lanes whose bit of the mask picks it (the second operand
    /// where it is set). `None`: any lane that runs it may read `r`.
    fn pick(&mut self, inst: &Inst, blk: usize, r: Reg) -> Option<Bool> {
        let mask = select_mask(inst)?;
        let m = *self.selects.get(&mask)?;
        let Fields::Valu(v) = &inst.fields else { return None };
        let (first, second) = (regs_of(v.src.first()?).contains(&r), regs_of(v.src.get(1)?).contains(&r));
        let k = match (first, second) {
            (true, false) => self.b.not(m),
            (false, true) => m,
            _ => return None,
        };
        Some(self.at_use(k, mask, blk))
    }

    /// The lanes in which phi `ph` of block `blk` carries what `of` follows.
    fn phi(&mut self, of: &HashMap<Value, Bool>, blk: usize, ph: &crate::ir::Phi) -> Bool {
        let mut c = Bool::FALSE;
        for (n, a) in ph.args.iter().enumerate() {
            if let Some(&x) = of.get(a) {
                let d = self.defs.get(a).copied();
                let x = self.carry_fwd(x, blk, n, d);
                c = self.b.or(c, x);
            }
        }
        c
    }
}

/// Whether `inst` reads other lanes' registers: a cross-lane read (`v_readlane`, a first-lane
/// read other than a proven per-lane resource loop's, which the lowering makes the lane's
/// own), DPP, a lane permute.
fn other_lanes(inst: &Inst, own: &HashSet<Value>) -> bool {
    let name = inst.name();
    match &inst.fields {
        Fields::Valu(v) => {
            v.dpp.is_some()
                || name.starts_with("v_readlane")
                || name.starts_with("v_permlane")
                || name.starts_with("v_readfirstlane") && !inst.writes.iter().any(|w| own.contains(&w.1))
        }
        Fields::Ds { .. } => matches!(name, "ds_swizzle_b32" | "ds_permute_b32" | "ds_bpermute_b32"),
        _ => false,
    }
}

/// The value of the mask `v_cndmask_b32` `inst` reads as its condition (a lane takes the
/// second operand where its bit is set); `None` for another instruction, or a DPP select.
fn select_mask(inst: &Inst) -> Option<Value> {
    let Fields::Valu(v) = &inst.fields else { return None };
    if inst.name() != "v_cndmask_b32" || v.dpp.is_some() {
        return None;
    }
    match *v.src.get(2)? {
        Operand::Scalar { code, .. } if code != crate::gfx10::NULL => inst.read(Reg::S(code)),
        _ => None,
    }
}

/// The values of the `v_readlane_b32` whose lane is the first of a mask ANDed with EXEC
/// (`s_and_b32 sM, x, exec_lo` then `s_ff1_i32_b32 sL, sM` on the lane operand's values,
/// in its block, EXEC unchanged since the AND): like `v_readfirstlane_b32`, it reads a lane
/// EXEC holds, so it sees the register as that lane's own writes under EXEC left it, not
/// an inactive lane's older value. (Where the mask or EXEC is 0 no lane of EXEC is read; the
/// value is then the console's junk either way, and the code that reads it runs for no
/// lane.) For [`lane_live_in`] only: where values are followed the value is still taken as
/// any lane's.
fn active_lane_reads(p: &Program) -> HashSet<Value> {
    let exec = Operand::Scalar { code: EXEC, dwords: 1 };
    let mut out = HashSet::default();
    for block in &p.blocks {
        // (each value's writer in this block, by index; EXEC unchanged from it to the read)
        let at: HashMap<Value, usize> =
            block.insts.iter().enumerate().flat_map(|(k, i)| i.writes.iter().map(move |w| (w.1, k))).collect();
        let exec_since = |from: usize, to: usize| block.insts[from + 1..to].iter().any(|i| i.write(Reg::S(EXEC)).is_some());
        for (k, inst) in block.insts.iter().enumerate() {
            let Fields::Valu(v) = &inst.fields else { continue };
            if inst.name() != "v_readlane_b32" {
                continue;
            }
            let Some(&Operand::Scalar { code, dwords: 1 }) = v.src.get(1) else { continue };
            let Some(&f) = inst.read(Reg::S(code)).and_then(|l| at.get(&l)) else { continue };
            let ff1 = &block.insts[f];
            let Fields::Sop { src, .. } = &ff1.fields else { continue };
            let [Operand::Scalar { code: m, dwords: 1 }] = src[..] else { continue };
            if ff1.name() != "s_ff1_i32_b32" {
                continue;
            }
            let Some(&a) = ff1.read(Reg::S(m)).and_then(|x| at.get(&x)) else { continue };
            let and = &block.insts[a];
            let Fields::Sop { src, .. } = &and.fields else { continue };
            if and.name() == "s_and_b32" && src.contains(&exec) && !exec_since(a, k) {
                out.extend(inst.writes.iter().map(|w| w.1));
            }
        }
    }
    out
}

/// `of` with the lanes `c` added to value `v`'s; whether that changed it.
fn raise(lanes: &mut Lanes, of: &mut HashMap<Value, Bool>, v: Value, c: Bool) -> bool {
    if c == Bool::FALSE {
        return false;
    }
    let old = of.get(&v).copied().unwrap_or(Bool::FALSE);
    let new = lanes.or(old, c);
    if new == old {
        return false;
    }
    of.insert(v, new);
    true
}

/// `r` read in block `at` in the lanes `c`, added to `live`.
fn add_read(lanes: &mut Lanes, live: &mut Live, r: Reg, at: usize, c: Bool) {
    if c == Bool::FALSE {
        return;
    }
    let e = live.entry(r).or_default().entry(at).or_insert(Bool::FALSE);
    *e = lanes.or(*e, c);
}

/// Registers live into each block as one lane runs the program with each walk (`walks`, with
/// its E, X, site and body in `ends`) a query: E reads the query's inputs and EXEC and goes to
/// the loop head P; P goes to X', which writes the outputs and goes to X, and where the site
/// has a body, to P', which writes the candidate registers and goes to the body's first
/// instruction C; the body's instruction before J goes back to P, and J reads the decision
/// register. Each read that keeps a register live carries the lanes in
/// which it still sees the value (at first the read's guard); a vector write under a guard
/// takes the guard's lanes out of them, and the read goes when none is left; any other write
/// ends it. A select whose condition is known reads each operand only in the lanes that pick
/// it, and a select of a register into itself writes it only in the lanes that pick the other
/// operand ([`Lanes::pick`], [`Lanes::keeps`]); an ALU instruction none of whose results is
/// live reads nothing that is (the liveness of what the program's effects depend on: a
/// value only dead code reads is not live). Carried backwards over an edge, a read keeps the
/// lanes that take the edge ([`Lanes::carry_back`]). A read for which `skip` holds does not
/// count. Each live register
/// comes with its reads ([`may_read`] judges them). Also, per site, what is live at its
/// body's C.
fn lane_live_in(
    p: &Program,
    lanes: &mut Lanes,
    ends: &[End],
    skip: &dyn Fn(&Inst, Reg) -> bool,
) -> Result<(Vec<Live>, Vec<Live>), String> {
    let successors = |lanes: &mut Lanes, live: &[Live], b: usize| -> Result<Live, String> {
        let edges = match p.blocks[b].exit {
            Exit::Jump(t) => vec![(t, true)],
            Exit::Branch { taken, not_taken } => vec![(taken, true), (not_taken, false)],
            Exit::End => Vec::new(),
            Exit::Indirect => return Err("live out: an indirect branch".into()),
        };
        let mut now = Live::new();
        for (s, taken) in edges {
            let n = lanes.incoming[s].iter().position(|&e| e == (b, taken)).expect("an edge is an incoming edge");
            for (r, reads) in &live[s] {
                for (&at, &c) in reads {
                    let c = if at == ANYWHERE { Bool::TRUE } else { lanes.carry_back(c, s, n) };
                    add_read(lanes, &mut now, *r, at, c);
                }
            }
        }
        Ok(now)
    };
    let guarded: Vec<bool> = ends.iter().map(|end| entry_guarded(p, &lanes.guards, end.e)).collect();
    // Live at the loop head P of site `k`, as E (from before the loop) and J (over its back
    // edge) see it: what X' and P' leave live, with what the walk's atoms said forgotten. (One
    // query at E runs no body: nothing its body reads is read there.)
    let head = |lanes: &mut Lanes, live: &[Live], at_c: &[Live], k: usize| -> Live {
        let end = &ends[k];
        let mut now = live[end.x].clone();
        if !guarded[k] {
            now.retain(|r, _| !end.site.output(*r));
        }
        if end.body.is_some() && !end.site.opaque_query() {
            for (r, reads) in &at_c[k] {
                if guarded[k] || !end.site.candidate(*r) {
                    for (&at, &c) in reads {
                        add_read(lanes, &mut now, *r, at, c);
                    }
                }
            }
        }
        for reads in now.values_mut() {
            for (&at, c) in reads.iter_mut() {
                if at != ANYWHERE {
                    *c = lanes.forget_walk(*c, k, &[]);
                }
            }
        }
        now
    };
    let mut live: Vec<Live> = vec![Default::default(); p.blocks.len()];
    let mut at_c: Vec<Live> = vec![Default::default(); ends.len()];
    let mut changed = true;
    while changed {
        // (past an overflow the conditions are wrong and the loop need not end)
        if lanes.b.overflowed() {
            return Err(TOO_LARGE.into());
        }
        changed = false;
        for b in (0..p.blocks.len()).rev() {
            if let Some(k) = ends.iter().position(|end| end.e == b) {
                let mut now = head(lanes, &live, &at_c, k);
                for r in ends[k].site.inputs().into_iter().chain((0..1 + u8::from(p.wave64)).map(|i| Reg::S(EXEC + i))) {
                    add_read(lanes, &mut now, r, b, Bool::TRUE);
                }
                if now != live[b] {
                    live[b] = now;
                    changed = true;
                }
                continue;
            }
            if let Some((k, range)) =
                ends.iter().enumerate().find_map(|(k, end)| end.body.as_ref().filter(|r| r.blocks[b]).map(|r| (k, r)))
            {
                let from = if b == range.c.0 { range.c.1 } else { 0 };
                let (to, mut now) = if b == range.j.0 {
                    let mut after = head(lanes, &live, &at_c, k);
                    let decision = ends[k].site.body.as_ref().map_or(0, |body| body.decision);
                    // (the commit at J reads it in J's lanes, as J's instruction would: a write
                    // of it in the body under J's guard ends it, `0fa0a1fcb90a8d21`
                    // at 0x615c)
                    let at_j = lanes.guards[b].get(range.j.1).copied().flatten().unwrap_or(Bool::TRUE);
                    add_read(lanes, &mut after, Reg::V(decision), b, at_j);
                    (range.j.1, after)
                } else {
                    (p.blocks[b].insts.len(), successors(lanes, &live, b)?)
                };
                backward(p, lanes, b, from..to, &mut now, skip);
                let into = if b == range.c.0 { &mut at_c[k] } else { &mut live[b] };
                if now != *into {
                    *into = now;
                    changed = true;
                }
                continue;
            }
            if lanes.walk_of[b].is_some() {
                continue;
            }
            let mut now = successors(lanes, &live, b)?;
            backward(p, lanes, b, 0..p.blocks[b].insts.len(), &mut now, skip);
            if now != live[b] {
                live[b] = now;
                changed = true;
            }
        }
    }
    Ok((live, at_c))
}

/// [`lane_live_in`] over the instructions `range` of block `b`, from `now` (live after them)
/// to live before them.
fn backward(
    p: &Program,
    lanes: &mut Lanes,
    b: usize,
    range: std::ops::Range<usize>,
    now: &mut Live,
    skip: &dyn Fn(&Inst, Reg) -> bool,
) {
    let block = &p.blocks[b];
    for k in range.rev() {
        let inst = &block.insts[k];
        let guard = lanes.guards[b][k];
        // (a select of a register into itself writes it only in the lanes that pick the other
        // operand: the others keep it, and its read of itself passes it on)
        let keeps = lanes.keeps(inst, b);
        // (an ALU instruction none of whose results is live reads nothing that matters)
        let dead = matches!(inst.fields, Fields::Valu(_) | Fields::Sop { .. })
            && !inst.writes.is_empty()
            && inst.writes.iter().all(|(r, _)| !now.contains_key(r));
        for (r, _) in &inst.writes {
            if !now.contains_key(r) {
                continue;
            }
            let guard = match keeps {
                Some((kept, k)) if kept == *r => {
                    let written = lanes.not(k);
                    Some(guard.map_or(written, |g| lanes.and(g, written)))
                }
                _ => guard,
            };
            let Some(reads) = now.get_mut(r) else { continue };
            match guard {
                // Under a guard, only the guard's lanes have the old value ended.
                Some(g) if matches!(r, Reg::V(_)) => {
                    let ng = lanes.not(g);
                    for (&at, c) in reads.iter_mut() {
                        if at != ANYWHERE {
                            *c = lanes.and(*c, ng);
                        }
                    }
                    reads.retain(|_, c| *c != Bool::FALSE);
                }
                _ => reads.retain(|&at, _| at == ANYWHERE),
            }
            if reads.is_empty() {
                now.remove(r);
            }
        }
        if dead {
            continue;
        }
        // (a read of a lane of EXEC's sees what that lane's last write under the guard left)
        let anywhere = other_lanes(inst, &lanes.own)
            && !inst.name().starts_with("v_readfirstlane")
            && !inst.writes.iter().any(|w| lanes.active.contains(&w.1));
        for r in reads_of(p, inst) {
            if skip(inst, r) || keeps.is_some_and(|(kept, _)| kept == r) {
                continue;
            }
            if anywhere && matches!(r, Reg::V(_)) {
                add_read(lanes, now, r, ANYWHERE, Bool::TRUE);
            } else {
                // (a select reads an operand only in the lanes that pick it)
                let mut c = guard.unwrap_or(Bool::TRUE);
                if let Some(k) = lanes.pick(inst, b, r) {
                    c = lanes.and(c, k);
                }
                add_read(lanes, now, r, b, c);
            }
        }
    }
}

/// Whether one of `reads` may see a value a lane holds when it enters X: some lane can enter
/// X (`x_reach`: what holds there, with what the walk and the loops around X say forgotten)
/// and the read's block with what is left of the read's condition holding.
fn may_read(lanes: &mut Lanes, x_reach: Bool, reads: &Reads) -> bool {
    reads.iter().any(|(&at, &c)| {
        at == ANYWHERE || {
            let r = lanes.reach[at];
            lanes.b.meet(&[(x_reach, true), (r, true), (c, true)])
        }
    })
}

/// What holds in every lane entering site `k`'s X (block `x`), for [`may_read`].
fn x_reach(lanes: &mut Lanes, k: usize, x: usize) -> Bool {
    let r = lanes.reach[x];
    let around = lanes.within[x].clone();
    lanes.forget_walk(r, k, &around)
}

/// Whether a lane may reach block `e` outside EXEC (the query would then keep its outputs'
/// old values in that lane): the guard of E's first vector instruction, if no instruction
/// before it writes EXEC; otherwise taken as guarded.
fn entry_guarded(p: &Program, guards: &[Vec<Option<Bool>>], e: usize) -> bool {
    for (k, inst) in p.blocks[e].insts.iter().enumerate() {
        if inst.write(Reg::S(EXEC)).is_some() || guards[e][k].is_some() {
            return true;
        }
        if !matches!(inst.fields, Fields::Sop { .. } | Fields::Sopp { .. } | Fields::Smem { .. }) {
            return false;
        }
    }
    true
}

/// The registers whose values an ALU instruction's results carry as data, which the
/// derivation of [`Kept::derive`] follows: its sources, except a compare's (its result is a lane
/// mask) and a select's condition. `None`: not an ALU instruction.
fn data_sources(inst: &Inst) -> Option<Vec<Reg>> {
    let name = inst.name();
    let src: &[Operand] = match &inst.fields {
        Fields::Valu(_) if name.starts_with("v_cmp") => return Some(Vec::new()),
        Fields::Valu(v) if name == "v_cndmask_b32" => &v.src[..v.src.len().min(2)],
        Fields::Valu(v) => &v.src,
        Fields::Sop { .. } if name.starts_with("s_cmp") || name.starts_with("s_bitcmp") => return Some(Vec::new()),
        // (a carry in is data)
        Fields::Sop { src, .. } if matches!(name, "s_addc_u32" | "s_subb_u32") => {
            return Some(src.iter().flat_map(regs_of).chain([Reg::Scc]).collect());
        }
        Fields::Sop { src, .. } => src,
        _ => return None,
    };
    Some(src.iter().flat_map(regs_of).collect())
}

/// One step of following `tainted` forward through `block` (phis, then ALU results per
/// [`data_sources`]); whether anything was added.
fn follow(block: &Block, tainted: &mut HashSet<Value>) -> bool {
    let mut changed = false;
    for ph in &block.phis {
        if !tainted.contains(&ph.value) && ph.args.iter().any(|a| tainted.contains(a)) {
            tainted.insert(ph.value);
            changed = true;
        }
    }
    for inst in &block.insts {
        let Some(data) = data_sources(inst) else { continue };
        if inst.reads.iter().any(|(r, v)| data.contains(r) && tainted.contains(v)) {
            for w in &inst.writes {
                changed |= tainted.insert(w.1);
            }
        }
    }
    changed
}

/// The values the view load at `offset` writes (its descriptor's four dwords).
fn view_words(p: &Program, offset: usize) -> Result<HashSet<Value>, String> {
    let (_, view) = inst_at(p, offset).ok_or_else(|| format!("no instruction at the view load {offset:#x}"))?;
    if view.name() != "s_load_dwordx4" {
        return Err(format!("the view load at {offset:#x} is not s_load_dwordx4"));
    }
    Ok(view.writes.iter().map(|w| w.1).collect())
}

/// A listed load: of a structure's root, or of a field of the committed hit
/// (after X) or of the candidate (inside a body).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listed {
    Root,
    Committed(Field),
    Candidate(Field),
}

impl Listed {
    fn field(self) -> Option<Field> {
        match self {
            Listed::Root => None,
            Listed::Committed(f) | Listed::Candidate(f) => Some(f),
        }
    }
}

/// The listed loads of a program's sites: (offset, site, what).
fn listed_loads(sites: &[Site]) -> Vec<(usize, usize, Listed)> {
    let mut out = Vec::new();
    for (k, site) in sites.iter().enumerate() {
        out.extend(site.roots.iter().map(|&o| (o, k, Listed::Root)));
        out.extend(site.loads.iter().map(|&(o, f)| (o, k, Listed::Committed(f))));
        if let Some(body) = &site.body {
            out.extend(body.loads.iter().map(|&(o, f)| (o, k, Listed::Candidate(f))));
        }
    }
    out
}

/// The value of an integer constant operand.
fn constant(op: &Operand) -> Option<u32> {
    match *op {
        Operand::Const(c @ 128..=192) => Some(u32::from(c - 128)),
        Operand::Const(c @ 193..=208) => Some((192 - i32::from(c)) as u32),
        Operand::Literal(x) => Some(x),
        _ => None,
    }
}

/// The code a substitution keeps, for following values through it: everything outside the
/// walks, and the bodies; each walk taken as its query.
struct Kept<'a> {
    p: &'a Program,
    sites: &'a [Site],
    walks: &'a [Vec<bool>],
    ranges: &'a [Option<Range>],
    order: Vec<usize>,
}

impl Kept<'_> {
    fn inst(&self, b: usize, i: usize) -> bool {
        !self.walks.iter().any(|w| w[b]) || self.ranges.iter().flatten().any(|r| r.contains(b, i))
    }

    fn phis(&self, b: usize) -> bool {
        !self.walks.iter().any(|w| w[b]) || self.ranges.iter().flatten().any(|r| r.phis(b))
    }

    /// The kept instructions, with block and index.
    fn insts(&self) -> impl Iterator<Item = (usize, usize, &Inst)> + '_ {
        self.order.iter().flat_map(move |&b| {
            self.p.blocks[b].insts.iter().enumerate().filter(move |(i, _)| self.inst(b, *i)).map(move |(i, inst)| (b, i, inst))
        })
    }

    /// The values a walk, taken as its query, passes on: each value entering E (from outside
    /// the walk) in a register the query does not write reaches every write of that register
    /// in the walk, and so does, where the site has a body, the value the body leaves in it at
    /// J (the query's loop takes it round to the next pass and to X). A candidate register is
    /// not passed on: the query writes it before each pass of the body, which reads the
    /// candidate there, and check 4 finds that nothing reads it after X. With each value, the
    /// lanes in which a value it passes on carries what `of` follows.
    fn through(&self, lanes: &mut Lanes, of: &HashMap<Value, Bool>) -> Vec<(Value, Bool)> {
        let mut out = Vec::new();
        for (k, (site, w)) in self.sites.iter().zip(self.walks).enumerate() {
            let Some(e) = block_at(self.p, site.entry) else { continue };
            let block = &self.p.blocks[e];
            for ph in &block.phis {
                if !site.meaning(ph.reg).is_none_or(Meaning::reads_entry) || site.candidate(ph.reg) {
                    continue;
                }
                let mut c = Bool::FALSE;
                for (n, (q, a)) in block.preds.iter().zip(&ph.args).enumerate() {
                    if let Some(&x) = of.get(a).filter(|_| !w[*q]) {
                        let d = lanes.defs.get(a).copied();
                        let x = lanes.carry_fwd(x, e, n, d);
                        c = lanes.or(c, x);
                    }
                }
                // (round the query's loop from J: what the body's pass said is gone)
                if let Some(range) = &self.ranges[k]
                    && let Some(v) = body_value_at_j(self.p, range, ph.reg)
                    && let Some(&x) = of.get(&v)
                {
                    let x = lanes.forget_walk(x, k, &[]);
                    c = lanes.or(c, x);
                }
                if c == Bool::FALSE {
                    continue;
                }
                // (the walk's own values: a body's are its code's, which is kept)
                for (b, wb) in self.p.blocks.iter().enumerate().filter(|(b, _)| w[*b]) {
                    if !self.phis(b) {
                        out.extend(wb.phis.iter().filter(|q| q.reg == ph.reg).map(|q| (q.value, c)));
                    }
                    let walk = wb.insts.iter().enumerate().filter(|(i, _)| !self.inst(b, *i));
                    out.extend(walk.filter_map(|(_, i)| i.write(ph.reg)).map(|v| (v, c)));
                }
            }
        }
        out
    }

    /// The lanes in which each value of the kept code derives from `seeds`,
    /// followed forward until nothing changes: through phis (over each edge, the lanes
    /// that take it), the data operands of ALU instructions ([`data_sources`]; a select's
    /// only in the lanes that pick them where its condition is known, [`Lanes::pick`]), the old value
    /// of a vector register written under a guard (in the lanes outside the guard,
    /// [`Lanes::written`]) and the walks ([`Self::through`]). Each condition errs toward
    /// "derived": it is the union of what every way to the value gives.
    fn derive(&self, lanes: &mut Lanes, seeds: &HashSet<Value>) -> HashMap<Value, Bool> {
        let mut of: HashMap<Value, Bool> = seeds.iter().map(|&v| (v, Bool::TRUE)).collect();
        let mut changed = true;
        // (past an overflow the conditions are wrong and the loop need not end: the caller
        // fails on it)
        while changed && !lanes.b.overflowed() {
            changed = false;
            for &b in &self.order {
                let block = &self.p.blocks[b];
                if self.phis(b) {
                    for ph in &block.phis {
                        let c = lanes.phi(&of, b, ph);
                        changed |= raise(lanes, &mut of, ph.value, c);
                    }
                }
                for (i, inst) in block.insts.iter().enumerate().filter(|(i, _)| self.inst(b, *i)) {
                    let new = match data_sources(inst) {
                        Some(data) => lanes.sources(&of, inst, b, &data),
                        None => Bool::FALSE,
                    };
                    for &(r, w) in &inst.writes {
                        let c = lanes.written(&of, inst, b, i, r, new);
                        changed |= raise(lanes, &mut of, w, c);
                    }
                }
            }
            for (v, c) in self.through(lanes, &of) {
                changed |= raise(lanes, &mut of, v, c);
            }
        }
        of
    }

    /// Whether `inst` (block `b`, index `i`) reads as an operand a value `of` gives (a
    /// load's old destination value is not its address; its address register may be its
    /// destination), where some lane can run it so: in the lanes `of` gives, or in any lane
    /// for an instruction that reads other lanes' registers.
    fn reads(&self, lanes: &mut Lanes, of: &HashMap<Value, Bool>, b: usize, i: usize) -> bool {
        let inst = &self.p.blocks[b].insts[i];
        let operands = crate::ir::operand_reads(self.p, inst);
        let c = lanes.used(of, inst, b, &operands).iter().fold(Bool::FALSE, |u, &(_, c)| lanes.or(u, c));
        lanes.runs(b, i, c)
    }
}

/// The value register `r` holds at a body's J where the body wrote it on the way from C
/// (the value of a write or of a phi of the body's); `None` where it holds what entered C.
/// (A block without a phi of `r` has the same value of it from each predecessor.)
fn body_value_at_j(p: &Program, range: &Range, r: Reg) -> Option<Value> {
    let (mut b, mut end) = range.j;
    for _ in 0..p.blocks.len() {
        let from = if b == range.c.0 { range.c.1 } else { 0 };
        if let Some(v) = p.blocks[b].insts[from..end.max(from)].iter().rev().find_map(|i| i.write(r)) {
            return Some(v);
        }
        if !range.phis(b) {
            return None;
        }
        if let Some(ph) = p.blocks[b].phis.iter().find(|ph| ph.reg == r) {
            return Some(ph.value);
        }
        b = *p.blocks[b].preds.first()?;
        end = p.blocks[b].insts.len();
    }
    None
}

/// The values the part of a walk outside its body writes to the registers `regs`.
fn walk_values(p: &Program, w: &[bool], body: Option<&Range>, regs: &[Reg]) -> HashSet<Value> {
    let mut out = HashSet::default();
    let ours = |r: Reg| regs.contains(&r);
    for (b, block) in p.blocks.iter().enumerate().filter(|(b, _)| w[*b]) {
        if body.is_none_or(|r| !r.phis(b)) {
            out.extend(block.phis.iter().filter(|ph| ours(ph.reg)).map(|ph| ph.value));
        }
        for (_, inst) in block.insts.iter().enumerate().filter(|(i, _)| body.is_none_or(|r| !r.contains(b, *i))) {
            out.extend(inst.writes.iter().filter(|w| ours(w.0)).map(|w| w.1));
        }
    }
    out
}

/// Whether `inst` reads one of `values` as an operand (a load's old destination value is
/// not its address; its address register may be its destination).
fn reads_any(p: &Program, inst: &Inst, values: &HashSet<Value>) -> bool {
    let operands = crate::ir::operand_reads(p, inst);
    inst.reads.iter().any(|&(r, v)| values.contains(&v) && operands.contains(&r))
}

/// The checks of the structure's memory:
/// - each site's walk starts from its listed view: in the 64-bit form the node test's node
///   address, in the 32-bit form its descriptor's base, derives from the view load's words;
/// - every memory access in the code kept (outside the walks, and the bodies) whose
///   address derives from a structure view, a node pointer a walk leaves, a candidate's node
///   pointer or a loaded base is a listed load: a root load, a `global_load_dword` or
///   `s_load_dword` outside the walks whose address comes from its own site's view; a
///   committed field load, a `global_load_dword` outside the walks whose address comes from
///   the committed pointers of its site or group; a candidate field load, a
///   `global_load_dword` in its site's body whose address comes from the candidate's
///   pointers;
/// - a node pointer's value is read only by the committed-status test (the pointer itself,
///   not a value made from it), by address arithmetic, and by compares whose results only
///   choose between values (the condition of a select): what derives from it ends in
///   listed loads' addresses;
/// - a field load whose value has bits the query does not give ([`Field::unknown`]) is used
///   only by an AND with a constant, a right shift by a constant or a bit-field extract of
///   constants that drops them.
///
/// Derives: through phis and the data operands of ALU instructions (a compare's result and
/// a select's condition carry nothing), and a walk, taken as its query, passes on what
/// enters E in a register it does not give as an output.
fn memory_check(
    entry: &Entry,
    p: &Program,
    lanes: &mut Lanes,
    walks: &[Vec<bool>],
    ranges: &[Option<Range>],
) -> Result<(), String> {
    let sites = entry.sites;
    let inside = |b: usize| walks.iter().any(|w| w[b]);
    let order = crate::ir::reverse_postorder(&p.blocks);
    let kept = Kept { p, sites, walks, ranges, order: order.clone() };
    // The view each walk starts from.
    let mut views: Vec<HashSet<Value>> = Vec::new();
    for site in sites {
        let words = view_words(p, site.view_load())?;
        let mut from = words.clone();
        while order.iter().fold(false, |c, &b| follow(&p.blocks[b], &mut from) | c) {}
        let (_, test) = inst_at(p, site.test).expect("checked in check_site");
        let feeds = match (&test.fields, site.bottom) {
            (Fields::Image { addr, .. }, None) => {
                addr.iter().flat_map(regs_of).take(2).any(|r| test.read(r).is_some_and(|v| from.contains(&v)))
            }
            (Fields::Image { rsrc, .. }, Some(_)) => {
                regs_of(rsrc).first().is_some_and(|&r| test.read(r).is_some_and(|v| from.contains(&v)))
            }
            _ => false,
        };
        if !feeds {
            return Err(format!(
                "the node test at {:#x} does not take its nodes from the view loaded at {:#x}",
                site.test,
                site.view_load()
            ));
        }
        views.push(words);
    }
    // The listed loads, each where and what it must be.
    let mut at: HashMap<usize, (usize, Listed, usize, usize)> = HashMap::default();
    for (o, k, what) in listed_loads(sites) {
        let (b, i) = unique_inst(p, o).ok_or_else(|| format!("no single instruction at the listed load {o:#x}"))?;
        let load = &p.blocks[b].insts[i];
        // (a matrix's or corners' elements a load of several dwords, the width checked below)
        let committed = |f: Field| {
            load.name() == "global_load_dword"
                || f.extended() && matches!(load.name(), "global_load_dwordx2" | "global_load_dwordx3" | "global_load_dwordx4")
        };
        let ok = match what {
            Listed::Root => !inside(b) && matches!(load.name(), "global_load_dword" | "s_load_dword"),
            Listed::Committed(f) => !inside(b) && committed(f),
            Listed::Candidate(_) => {
                ranges[k].as_ref().is_some_and(|r| r.contains(b, i)) && load.name() == "global_load_dword"
            }
        };
        if !ok {
            return Err(match what {
                Listed::Root => format!("the root load at {o:#x} is not a global_load_dword or s_load_dword outside the walk"),
                Listed::Committed(_) => format!("the field load at {o:#x} is not a global_load_dword outside the walks"),
                Listed::Candidate(_) => format!("the candidate's field load at {o:#x} is not a global_load_dword in its body"),
            });
        }
        // One VGPR, or for a matrix's or corners' elements one each, within the 12 or 9.
        let width = match what.field() {
            Some(Field::ObjectToWorld(k)) => usize::from(12u8.saturating_sub(k)),
            Some(Field::TriangleVertex(k)) => usize::from(9u8.saturating_sub(k)),
            _ => 1,
        };
        if what != Listed::Root
            && (load.writes.is_empty() || load.writes.len() > width || load.writes.iter().any(|w| !matches!(w.0, Reg::V(_))))
        {
            return Err(format!("the field load at {o:#x} writes other than its field's VGPRs"));
        }
        if at.insert(o, (k, what, b, i)).is_some() {
            return Err(format!("the load at {o:#x} is listed twice"));
        }
    }
    let loaded = |pick: &dyn Fn(usize, Listed) -> bool| -> HashSet<Value> {
        at.values().filter(|&&(k, what, _, _)| pick(k, what)).map(|&(_, _, b, i)| p.blocks[b].insts[i].writes[0].1).collect()
    };
    // The node pointers: those the walk's part outside the body leaves in the committed
    // outputs, and in the candidate registers.
    let pointer_regs = |list: &[(u8, Meaning)], reg: fn(u8) -> Reg| -> Vec<Reg> {
        list.iter().filter(|o| o.1.pointer()).map(|o| reg(o.0)).collect()
    };
    let committed: Vec<HashSet<Value>> = sites
        .iter()
        .enumerate()
        .map(|(k, s)| walk_values(p, &walks[k], ranges[k].as_ref(), &pointer_regs(s.outputs, Reg::V)))
        .collect();
    let candidate: Vec<HashSet<Value>> = sites
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let regs = s.body.as_ref().map_or_else(Vec::new, |b| {
                [pointer_regs(b.candidates, Reg::V), pointer_regs(b.scalars, Reg::S)].concat()
            });
            walk_values(p, &walks[k], ranges[k].as_ref(), &regs)
        })
        .collect();
    let bases = loaded(&|_, what| what.field() == Some(Field::Base));
    // Every access through an address from the structures is listed: every one some lane
    // can run with its address so derived.
    let mut seeds: HashSet<Value> = views.iter().flatten().copied().collect();
    seeds.extend(committed.iter().flatten());
    seeds.extend(candidate.iter().flatten());
    seeds.extend(bases.iter());
    let tainted = kept.derive(lanes, &seeds);
    if lanes.b.overflowed() {
        return Err(TOO_LARGE.into());
    }
    let insts: Vec<(usize, usize)> = kept.insts().map(|(b, i, _)| (b, i)).collect();
    for (b, i) in insts {
        let inst = &p.blocks[b].insts[i];
        if !kept.reads(lanes, &tainted, b, i) {
            continue;
        }
        let memory = matches!(
            inst.fields,
            Fields::Smem { .. } | Fields::Flat { .. } | Fields::Buffer { .. } | Fields::Image { .. } | Fields::Ds { .. }
        );
        if memory && !at.contains_key(&inst.machine.offset) {
            return Err(format!(
                "an unlisted access at {:#x} ({}) through an address from a structure view or a node pointer",
                inst.machine.offset,
                inst.name()
            ));
        }
        if matches!(inst.fields, Fields::Exp { .. }) {
            return Err(format!("an export at {:#x} of a structure address", inst.machine.offset));
        }
    }
    // Each listed load's address from its own site: a root from its view (followed outside
    // the walks), a field from its site's (or group's) pointers and the bases loaded through
    // them.
    let group = |k: usize| -> Vec<usize> { sites[k].members(k) };
    for (&o, &(k, what, b, i)) in &at {
        let (from, whose) = match what {
            Listed::Root => (views[k].clone(), "view"),
            Listed::Committed(_) => {
                let g = group(k);
                let mut from: HashSet<Value> = g.iter().flat_map(|&s| committed[s].iter().copied()).collect();
                from.extend(loaded(&|s, w| g.contains(&s) && w == Listed::Committed(Field::Base)));
                (from, "committed pointers")
            }
            Listed::Candidate(_) => {
                let mut from = candidate[k].clone();
                from.extend(loaded(&|s, w| s == k && w == Listed::Candidate(Field::Base)));
                (from, "candidate's pointers")
            }
        };
        let derived = if what == Listed::Root {
            let mut from = from;
            while order.iter().filter(|&&b| !inside(b)).fold(false, |c, &b| follow(&p.blocks[b], &mut from) | c) {}
            reads_any(p, &p.blocks[b].insts[i], &from)
        } else {
            let from = kept.derive(lanes, &from);
            kept.reads(lanes, &from, b, i)
        };
        if !derived {
            return Err(match what {
                Listed::Root => format!("the root load at {o:#x} does not take its address from its site's view"),
                _ => format!("the load at {o:#x} does not take its address from its site's {whose}"),
            });
        }
    }
    // (what compares with constants say, only for the programs whose sites give matrix or
    // corner fields: [`Facts`])
    let facts = sites.iter().any(Site::extended_fields).then(Facts::default);
    pointer_uses(p, &kept, lanes, &at, &committed, &candidate, &bases, facts)?;
    unknown_bits(p, &kept, lanes, &at)
}

/// The uses of the node pointers' values (committed and candidate) and of the bases loaded
/// through them ([`memory_check`]). What derives from them is followed by [`Kept::derive`],
/// each value with the lanes in which it does; a use counts only if
/// some lane can run it with that condition holding.
fn pointer_uses(
    p: &Program,
    kept: &Kept,
    lanes: &mut Lanes,
    at: &HashMap<usize, (usize, Listed, usize, usize)>,
    committed: &[HashSet<Value>],
    candidate: &[HashSet<Value>],
    bases: &HashSet<Value>,
    mut facts: Option<Facts>,
) -> Result<(), String> {
    // Values made from a pointer; those that are not the pointer itself (a copy, or a join
    // with values not made from one); compare results that only choose. Each with its lanes.
    let mut made: HashMap<Value, Bool> =
        committed.iter().chain(candidate).flatten().chain(bases).map(|&v| (v, Bool::TRUE)).collect();
    let mut inexact: HashMap<Value, Bool> = bases.iter().map(|&v| (v, Bool::TRUE)).collect();
    let mut chooser: HashMap<Value, Bool> = HashMap::default();
    // Values that are a node pointer's kind ([`pointer_kind`]) where it is the pointer
    // itself; a compare of one that is a kind test reads it as the status test reads the
    // pointer. (As the facts, only for the programs whose sites give matrix or corner fields.)
    let mut kinds: HashMap<Value, Bool> = HashMap::default();
    let compare = |inst: &Inst| inst.name().starts_with("v_cmp") || inst.name().starts_with("s_cmp") || inst.name().starts_with("s_bitcmp");
    let select_condition = |inst: &Inst, r: Reg| {
        (inst.name() == "v_cndmask_b32" || inst.name().starts_with("s_cselect")) && data_sources(inst).is_some_and(|d| !d.contains(&r))
    };
    let union = |lanes: &mut Lanes, all: &[(Reg, Bool)]| all.iter().fold(Bool::FALSE, |u, &(_, c)| lanes.or(u, c));
    let mut changed = true;
    while changed && !lanes.b.overflowed() {
        changed = false;
        for &b in &kept.order {
            let block = &p.blocks[b];
            if kept.phis(b) {
                for ph in &block.phis {
                    let c = lanes.phi(&made, b, ph);
                    changed |= raise(lanes, &mut made, ph.value, c);
                    let c = lanes.phi(&inexact, b, ph);
                    changed |= raise(lanes, &mut inexact, ph.value, c);
                    // (a mask joined from a chooser's lanes chooses in them)
                    let c = lanes.phi(&chooser, b, ph);
                    changed |= raise(lanes, &mut chooser, ph.value, c);
                    let c = lanes.phi(&kinds, b, ph);
                    changed |= raise(lanes, &mut kinds, ph.value, c);
                }
            }
            for (i, inst) in block.insts.iter().enumerate().filter(|(i, _)| kept.inst(b, *i)) {
                // (no lane runs `inst` against what its guard's compares are known by)
                let known = facts.as_mut().map_or(Bool::TRUE, |f| f.at(p, kept, lanes, b, i));
                let operands = reads_of(p, inst);
                let read = lanes.used(&made, inst, b, &operands);
                let conditions: Vec<(Reg, Bool)> =
                    lanes.used(&chooser, inst, b, &operands).into_iter().filter(|&(r, _)| select_condition(inst, r)).collect();
                let chosen = union(lanes, &conditions);
                if let Some(r) = pointer_kind(inst).filter(|_| facts.is_some()) {
                    let all = lanes.used(&made, inst, b, &[r]);
                    let all = union(lanes, &all);
                    let not_itself = lanes.used(&inexact, inst, b, &[r]);
                    let not_itself = union(lanes, &not_itself);
                    let itself = lanes.not(not_itself);
                    let new = lanes.and(all, itself);
                    for &(w, v) in &inst.writes {
                        let c = lanes.written(&kinds, inst, b, i, w, new);
                        changed |= raise(lanes, &mut kinds, v, c);
                    }
                }
                // (each read a status test, or a kind test of a kind in every lane it is read)
                let mut tests = Vec::with_capacity(read.len());
                for &(r, c) in &read {
                    let test = status_test(inst, r) || facts.is_some() && kind_test(inst, r) && {
                        let k = lanes.used(&kinds, inst, b, &[r]).first().map_or(Bool::FALSE, |u| u.1);
                        let other = lanes.not(k);
                        lanes.and(c, other) == Bool::FALSE
                    };
                    tests.push(test);
                }
                let (mut new_made, mut new_inexact) = (Bool::FALSE, Bool::FALSE);
                if !read.is_empty() && compare(inst) && !tests.iter().all(|&t| t) {
                    // (a compare's lane bit, where it runs)
                    let c = union(lanes, &read);
                    let c = match lanes.guards[b][i] {
                        Some(g) => lanes.and(g, c),
                        None => c,
                    };
                    for w in &inst.writes {
                        changed |= raise(lanes, &mut chooser, w.1, c);
                    }
                } else if tests.iter().any(|&t| !t)
                    && data_sources(inst).is_some_and(|d| read.iter().any(|(r, _)| d.contains(r)))
                    || chosen != Bool::FALSE
                {
                    // (a copy of the pointer itself is the pointer)
                    let copy = inst.name() == "v_mov_b32"
                        && matches!(inst.fields, Fields::Valu(ref v) if v.sdwa.is_none() && v.dpp.is_none());
                    let all = union(lanes, &read);
                    new_made = lanes.or(all, chosen);
                    let not_itself = if copy {
                        let from = lanes.used(&inexact, inst, b, &operands);
                        union(lanes, &from)
                    } else {
                        all
                    };
                    new_inexact = lanes.or(not_itself, chosen);
                }
                // (a guarded write keeps the old value in the other lanes, made or not)
                let new_made = lanes.and(new_made, known);
                let new_inexact = lanes.and(new_inexact, known);
                for &(r, w) in &inst.writes {
                    let c = lanes.written(&made, inst, b, i, r, new_made);
                    changed |= raise(lanes, &mut made, w, c);
                    let c = lanes.written(&inexact, inst, b, i, r, new_inexact);
                    changed |= raise(lanes, &mut inexact, w, c);
                }
            }
        }
        for (v, c) in kept.through(lanes, &made) {
            changed |= raise(lanes, &mut made, v, c);
        }
        for (v, c) in kept.through(lanes, &inexact) {
            changed |= raise(lanes, &mut inexact, v, c);
        }
        for (v, c) in kept.through(lanes, &chooser) {
            changed |= raise(lanes, &mut chooser, v, c);
        }
        for (v, c) in kept.through(lanes, &kinds) {
            changed |= raise(lanes, &mut kinds, v, c);
        }
    }
    if lanes.b.overflowed() {
        return Err(TOO_LARGE.into());
    }
    let insts: Vec<(usize, usize)> = kept.insts().map(|(b, i, _)| (b, i)).collect();
    let mut runs = |lanes: &mut Lanes, b: usize, i: usize, c: Bool| match facts.as_mut() {
        Some(f) => f.runs(p, kept, lanes, b, i, c),
        None => lanes.runs(b, i, c),
    };
    for (b, i) in insts {
        let inst = &p.blocks[b].insts[i];
        let operands = reads_of(p, inst);
        let o = inst.machine.offset;
        for (r, c) in lanes.used(&chooser, inst, b, &operands) {
            if !select_condition(inst, r) && runs(lanes, b, i, c) {
                return Err(format!(
                    "a compare of a node pointer's value chooses other than between values: {r:?} at {o:#x} ({})",
                    inst.name()
                ));
            }
        }
        for (r, c) in lanes.used(&made, inst, b, &operands) {
            if !runs(lanes, b, i, c) {
                continue;
            }
            let ok = if status_test(inst, r) {
                let c = lanes.used(&inexact, inst, b, &[r]).first().map_or(Bool::FALSE, |u| u.1);
                !lanes.runs(b, i, c)
            } else {
                compare(inst)
                    || data_sources(inst).is_some_and(|d| d.contains(&r))
                    || at.get(&o).is_some_and(|&(_, what, _, _)| what != Listed::Root)
            };
            if !ok {
                return Err(format!(
                    "a node pointer's value is used other than by the status test or as a listed load's address: {r:?} at {o:#x} ({})",
                    inst.name()
                ));
            }
        }
    }
    Ok(())
}

/// What [`pointer_uses`] knows of the compares of a register with a constant that guard an
/// instruction, where it would otherwise find a use: a lane in which the register holds a
/// constant, the same one in every lane that reaches the compare by the same path, compares
/// as that constant does. (A use the guard keeps from the lanes that hold a pointer's value,
/// by a mark the program writes as a constant beside it, is no use.) Only for the programs
/// whose sites give matrix or corner fields; the others are checked as before.
#[derive(Default)]
struct Facts {
    /// Per compare result: what its lane bit is known by.
    known: HashMap<Value, Bool>,
    /// Per constant: the lanes in which each value is it, and in which it is another.
    by_constant: HashMap<u32, (HashMap<Value, Bool>, HashMap<Value, Bool>)>,
}

impl Facts {
    /// [`Lanes::runs`], with what the compares guarding instruction `i` of block `blk` are
    /// known by.
    fn runs(&mut self, p: &Program, kept: &Kept, lanes: &mut Lanes, blk: usize, i: usize, c: Bool) -> bool {
        if !lanes.runs(blk, i, c) {
            return false;
        }
        let known = self.at(p, kept, lanes, blk, i);
        let mut all = vec![(lanes.reach[blk], true), (c, true), (known, true)];
        all.extend(lanes.guards[blk][i].map(|g| (g, true)));
        lanes.b.meet(&all)
    }

    /// What the compares of instruction `i` of block `blk`'s guard and its block's reach are
    /// known by, together: true in every lane.
    fn at(&mut self, p: &Program, kept: &Kept, lanes: &mut Lanes, blk: usize, i: usize) -> Bool {
        let mut atoms = lanes.guards[blk][i].map_or_else(Vec::new, |g| lanes.b.support(g));
        atoms.extend(lanes.b.support(lanes.reach[blk]));
        let mut known = Bool::TRUE;
        for atom in atoms {
            if let Atom::Lane(v) = atom {
                let f = self.compare(p, kept, lanes, v);
                known = lanes.and(known, f);
            }
        }
        known
    }

    /// What the lane bit of compare result `v` is known by: where the compare is a plain
    /// `v_cmp(x)_eq`/`_ne` (u32, i32) of a VGPR with a constant, the bit is the compare's in
    /// the lanes in which the VGPR is known to hold the constant or another.
    fn compare(&mut self, p: &Program, kept: &Kept, lanes: &mut Lanes, v: Value) -> Bool {
        if let Some(&f) = self.known.get(&v) {
            return f;
        }
        let f = self.compare_fact(p, kept, lanes, v).unwrap_or(Bool::TRUE);
        self.known.insert(v, f);
        f
    }

    fn compare_fact(&mut self, p: &Program, kept: &Kept, lanes: &mut Lanes, v: Value) -> Option<Bool> {
        let blk = *lanes.defs.get(&v)?;
        let inst = p.blocks[blk].insts.iter().find(|inst| inst.writes.iter().any(|w| w.1 == v))?;
        let Fields::Valu(f) = &inst.fields else { return None };
        if f.abs != 0 || f.neg != 0 || f.opsel != 0 || f.clamp || f.omod != 0 || f.sdwa.is_some() || f.dpp.is_some() {
            return None;
        }
        let eq = match inst.name() {
            "v_cmp_eq_u32" | "v_cmpx_eq_u32" | "v_cmp_eq_i32" | "v_cmpx_eq_i32" => true,
            "v_cmp_ne_u32" | "v_cmpx_ne_u32" | "v_cmp_ne_i32" | "v_cmpx_ne_i32" => false,
            _ => return None,
        };
        let (k, reg) = match f.src[..] {
            [x, Operand::Vector { reg, dwords: 1 }] | [Operand::Vector { reg, dwords: 1 }, x] => (constant(&x)?, reg),
            _ => return None,
        };
        let u = inst.read(Reg::V(reg))?;
        let (is, other) = self.constant(p, kept, lanes, k);
        let is = is.get(&u).copied().unwrap_or(Bool::FALSE);
        let is = lanes.at_use(is, u, blk);
        let other = other.get(&u).copied().unwrap_or(Bool::FALSE);
        let other = lanes.at_use(other, u, blk);
        let bit = lanes.b.var(Atom::Lane(v))?;
        let (yes, no) = if eq { (is, other) } else { (other, is) };
        // (where it is known true the bit is set, where known false it is clear)
        let nyes = lanes.not(yes);
        let a = lanes.or(nyes, bit);
        let nbit = lanes.not(bit);
        let nno = lanes.not(no);
        let b = lanes.or(nno, nbit);
        Some(lanes.and(a, b))
    }

    /// The lanes in which each value of the kept code holds constant `k`, and those in which
    /// it holds another constant: written by a plain `v_mov_b32` of a constant or copied.
    fn constant(
        &mut self,
        p: &Program,
        kept: &Kept,
        lanes: &mut Lanes,
        k: u32,
    ) -> &(HashMap<Value, Bool>, HashMap<Value, Bool>) {
        self.by_constant.entry(k).or_insert_with(|| {
            let (mut is, mut other): (HashMap<Value, Bool>, HashMap<Value, Bool>) = (HashMap::default(), HashMap::default());
            let mut changed = true;
            while changed && !lanes.b.overflowed() {
                changed = false;
                for &b in &kept.order {
                    let block = &p.blocks[b];
                    if kept.phis(b) {
                        for ph in &block.phis {
                            let c = lanes.phi(&is, b, ph);
                            changed |= raise(lanes, &mut is, ph.value, c);
                            let c = lanes.phi(&other, b, ph);
                            changed |= raise(lanes, &mut other, ph.value, c);
                        }
                    }
                    for (i, inst) in block.insts.iter().enumerate().filter(|(i, _)| kept.inst(b, *i)) {
                        let plain = inst.name() == "v_mov_b32"
                            && matches!(inst.fields, Fields::Valu(ref v) if v.sdwa.is_none() && v.dpp.is_none() && v.abs == 0 && v.neg == 0 && !v.clamp && v.omod == 0);
                        let src = match &inst.fields {
                            Fields::Valu(v) if plain => v.src.first().copied(),
                            _ => None,
                        };
                        let (new_is, new_other) = match src {
                            Some(op) if constant(&op).is_some() => {
                                if constant(&op) == Some(k) { (Bool::TRUE, Bool::FALSE) } else { (Bool::FALSE, Bool::TRUE) }
                            }
                            Some(Operand::Vector { reg, dwords: 1 }) => {
                                let x = lanes.used(&is, inst, b, &[Reg::V(reg)]);
                                let y = lanes.used(&other, inst, b, &[Reg::V(reg)]);
                                (x.first().map_or(Bool::FALSE, |u| u.1), y.first().map_or(Bool::FALSE, |u| u.1))
                            }
                            _ => (Bool::FALSE, Bool::FALSE),
                        };
                        for &(r, w) in &inst.writes {
                            let c = lanes.written(&is, inst, b, i, r, new_is);
                            changed |= raise(lanes, &mut is, w, c);
                            let c = lanes.written(&other, inst, b, i, r, new_other);
                            changed |= raise(lanes, &mut other, w, c);
                        }
                    }
                }
                for (v, c) in kept.through(lanes, &is) {
                    changed |= raise(lanes, &mut is, v, c);
                }
                for (v, c) in kept.through(lanes, &other) {
                    changed |= raise(lanes, &mut other, v, c);
                }
            }
            (is, other)
        })
    }
}

/// The register `inst` takes a node pointer's kind of, the pointer's low three bits (`r & 7`,
/// a plain `v_and_b32`): a triangle's pointer has kind 0 to 3 (which of a node's triangles),
/// the query's 1 has kind 1.
fn pointer_kind(inst: &Inst) -> Option<Reg> {
    let Fields::Valu(v) = &inst.fields else { return None };
    if inst.name() != "v_and_b32" || v.abs != 0 || v.neg != 0 || v.opsel != 0 || v.clamp || v.omod != 0 || v.sdwa.is_some() || v.dpp.is_some() {
        return None;
    }
    // (inline constant 7: code 135)
    match v.src[..] {
        [Operand::Const(135), Operand::Vector { reg, dwords: 1 }] | [Operand::Vector { reg, dwords: 1 }, Operand::Const(135)] => {
            Some(Reg::V(reg))
        }
        _ => None,
    }
}

/// Whether `inst` reads `r` only as a kind test: a plain compare of it with a constant whose
/// result is the same for every triangle's kind, 0 to 3 ([`pointer_kind`]), so that the
/// query's pointer gives what the walk's gives.
fn kind_test(inst: &Inst, r: Reg) -> bool {
    let Reg::V(reg) = r else { return false };
    let Fields::Valu(v) = &inst.fields else { return false };
    if v.abs != 0 || v.neg != 0 || v.opsel != 0 || v.clamp || v.omod != 0 || v.sdwa.is_some() || v.dpp.is_some() {
        return false;
    }
    let name = inst.name();
    let Some(rest) = name.strip_prefix("v_cmpx_").or_else(|| name.strip_prefix("v_cmp_")) else { return false };
    let Some((op, ty)) = rest.split_once('_') else { return false };
    if !matches!(ty, "u32" | "i32") {
        return false;
    }
    let this = Operand::Vector { reg, dwords: 1 };
    let (a, b) = match v.src[..] {
        [x, y] if x == this && y != this => (None, constant(&y)),
        [x, y] if y == this && x != this => (constant(&x), None),
        _ => return false,
    };
    let Some(k) = a.or(b) else { return false };
    // (both operands as the compare takes them, the kind in its place)
    let result = |t: u32| {
        let (x, y) = if a.is_none() { (t, k) } else { (k, t) };
        let (sx, sy) = (x as i32, y as i32);
        match (op, ty) {
            ("eq", _) => x == y,
            ("ne", _) => x != y,
            ("lt", "u32") => x < y,
            ("le", "u32") => x <= y,
            ("gt", "u32") => x > y,
            ("ge", "u32") => x >= y,
            ("lt", _) => sx < sy,
            ("le", _) => sx <= sy,
            ("gt", _) => sx > sy,
            ("ge", _) => sx >= sy,
            _ => return None,
        }
        .into()
    };
    let first: Option<bool> = result(0);
    first.is_some() && (1..4).all(|t| result(t) == first)
}

/// [`memory_check`]'s last item: no use of a field load keeps bits the query does not give.
///
/// The loaded value is followed as it is, with the lanes in which each value holds it (the
/// load's own value where the load runs): into phis and, in the lanes outside its guard,
/// through a vector write under a guard (the old value kept), and through the walks
/// ([`Kept::through`]); not through any instruction that computes from it, each of which is
/// a use. A use counts where some lane can run it with the value there. A use that drops the
/// unknown bits ends there; a right shift of it by a constant keeps those it shifts down, an
/// integer add or subtract of it ([`low_bits`]) has unknown bits from the lowest of them up,
/// and the result of either is followed in turn as the load's is.
fn unknown_bits(
    p: &Program,
    kept: &Kept,
    lanes: &mut Lanes,
    at: &HashMap<usize, (usize, Listed, usize, usize)>,
) -> Result<(), String> {
    // (a body the query does not run, kept by a site for the other checks, gives no field)
    let ran = |k: usize, what: Listed| !matches!(what, Listed::Candidate(_)) || !kept.sites[k].opaque_query();
    let mut loads: Vec<(usize, Listed, usize, usize)> =
        at.iter().filter(|(_, l)| ran(l.0, l.1)).map(|(&o, &(_, what, b, i))| (o, what, b, i)).collect();
    loads.sort_unstable_by_key(|l| l.0);
    let insts: Vec<(usize, usize)> = kept.insts().map(|(b, i, _)| (b, i)).collect();
    // (a load's value, or a right shift of it by a constant or an integer add or subtract of
    // it ([`low_bits`]), whose result is followed in turn with the bits it keeps of those the
    // query does not give: each with the field's load)
    let mut work: Vec<(usize, Field, usize, usize, u32)> = Vec::new();
    for (o, what, b, i) in loads {
        let Some(field) = what.field() else { continue };
        if field.unknown() != 0 {
            work.push((o, field, b, i, field.unknown()));
        }
    }
    let mut seen: HashSet<(usize, usize, u32)> = HashSet::default();
    while let Some((o, field, b, i, unknown)) = work.pop() {
        if !seen.insert((b, i, unknown)) {
            continue;
        }
        // (the load's own value holds the field where it runs; elsewhere its old value)
        let mut holds: HashMap<Value, Bool> = HashMap::default();
        let mut changed = true;
        while changed && !lanes.b.overflowed() {
            changed = false;
            for &blk in &kept.order {
                let block = &p.blocks[blk];
                if kept.phis(blk) {
                    for ph in &block.phis {
                        let c = lanes.phi(&holds, blk, ph);
                        changed |= raise(lanes, &mut holds, ph.value, c);
                    }
                }
                for (k, inst) in block.insts.iter().enumerate().filter(|(k, _)| kept.inst(blk, *k)) {
                    let new = if (blk, k) == (b, i) { Bool::TRUE } else { Bool::FALSE };
                    for &(r, w) in &inst.writes {
                        let c = lanes.written(&holds, inst, blk, k, r, new);
                        changed |= raise(lanes, &mut holds, w, c);
                    }
                }
            }
            for (v, c) in kept.through(lanes, &holds) {
                changed |= raise(lanes, &mut holds, v, c);
            }
        }
        if lanes.b.overflowed() {
            return Err(TOO_LARGE.into());
        }
        for &(blk, at) in &insts {
            let inst = &p.blocks[blk].insts[at];
            let operands = reads_of(p, inst);
            let mut read = Vec::new();
            for (r, c) in lanes.used(&holds, inst, blk, &operands) {
                if lanes.runs(blk, at, c) {
                    read.push(r);
                }
            }
            for r in read {
                let Fields::Valu(valu) = &inst.fields else {
                    return Err(format!("the field load at {o:#x} ({field:?}) is read at {:#x} other than by an ALU instruction", inst.machine.offset));
                };
                let this = |op: &Operand| regs_of(op).first() == Some(&r);
                let plain = valu.abs == 0 && valu.neg == 0 && valu.opsel == 0 && valu.sdwa.is_none() && valu.dpp.is_none();
                let k = |n: usize| valu.src.get(n).and_then(constant);
                let drops = plain
                    && match (inst.name(), &valu.src[..]) {
                        ("v_and_b32", [a, c]) if this(a) => constant(c).is_some_and(|c| c & unknown == 0),
                        ("v_and_b32", [c, a]) if this(a) => constant(c).is_some_and(|c| c & unknown == 0),
                        ("v_lshrrev_b32", [_, a]) if this(a) => k(0).is_some_and(|s| s < 32 && unknown >> s == 0),
                        ("v_bfe_u32", [a, _, _]) if this(a) => match (k(1), k(2)) {
                            (Some(off), Some(width)) if off < 32 && width < 32 => (unknown >> off) & ((1u32 << width) - 1) == 0,
                            _ => false,
                        },
                        _ => false,
                    };
                if drops {
                    continue;
                }
                // (a right shift that keeps some of them: its result's uses must drop those)
                let shifted = match (inst.name(), &valu.src[..]) {
                    ("v_lshrrev_b32", [_, a]) if plain && this(a) && inst.writes.len() == 1 => {
                        k(0).filter(|&s| (1..32).contains(&s)).map(|s| unknown >> s)
                    }
                    _ => None,
                };
                // (an add or subtract: its result's unknown bits from the lowest of them up)
                let added = low_bits(inst, valu, unknown).filter(|_| valu.src.iter().any(this));
                if let Some(rest) = shifted.or(added) {
                    work.push((o, field, blk, at, rest));
                    continue;
                }
                return Err(format!(
                    "the field load at {o:#x} ({field:?}): its use at {:#x} ({}) may keep bits the query does not give",
                    inst.machine.offset,
                    inst.name()
                ));
            }
        }
    }
    Ok(())
}

/// The unknown bits of the result of `inst` where an operand has the unknown bits `unknown`:
/// for a plain 32-bit integer add or subtract (no clamp: it wraps), whose result's bit k
/// comes from the operands' bits 0 to k only, every bit from the lowest of them up.
/// `None`: the instruction is not one of them.
fn low_bits(inst: &Inst, valu: &crate::gfx10::Valu, unknown: u32) -> Option<u32> {
    let plain = valu.abs == 0 && valu.neg == 0 && valu.opsel == 0 && !valu.clamp && valu.omod == 0;
    let plain = plain && valu.sdwa.is_none() && valu.dpp.is_none() && valu.src.len() == 2;
    (plain && matches!(inst.name(), "v_add_nc_u32" | "v_sub_nc_u32" | "v_subrev_nc_u32") && unknown != 0)
        .then(|| !((1u32 << unknown.trailing_zeros()) - 1))
}

/// `p` with the substitution [`plan`] verified on it, in SSA form anew.
pub(crate) fn apply(plan: &Plan, p: &Program) -> Result<Program, ShaderError> {
    crate::ir::rebuilt(p, |blocks| edit(plan, blocks, p.wave64, p.vgprs))
}

/// [`apply`] on the blocks without phis (registers named, values renamed afterwards).
fn edit(plan: &Plan, blocks: &mut Vec<Block>, wave64: bool, vgprs: u16) -> Result<(), &'static str> {
    let find = |blocks: &[Block], offset: usize| blocks.iter().position(|b| b.offset == offset);
    for planned in &plan.sites {
        let site = planned.site;
        let e = find(blocks, site.entry).ok_or("E")?;
        let x = find(blocks, site.exit).ok_or("X")?;
        if let Some(range) = planned.body.as_ref().filter(|_| !site.opaque_query()) {
            for &r in site.roots {
                replace_load(blocks, r, Source::Const(1), wave64, vgprs)?;
            }
            body_loop(planned, range, blocks, wave64, vgprs)?;
        } else {
            let q = planned.synthetic(Kind::Query);
            // (one query at E lists field loads only where it gives extended fields)
            for &(o, field) in site.loads {
                replace_load(blocks, o, field_source(field, planned.fields), wave64, vgprs)?;
            }
            blocks[e].insts = vec![q.inst(site.entry, wave64)];
            blocks[e].exit = Exit::Jump(x);
            for &r in site.roots {
                replace_load(blocks, r, Source::Const(1), wave64, vgprs)?;
            }
        }
    }
    // (a program whose spares are only extended fields' blocks sets them too)
    if let Some(planned) = plan.sites.iter().find(|s| s.body.is_some() || s.site.extended_fields()) {
        init(planned, plan.spares, blocks, wave64);
    }
    drop_unreachable(blocks);
    Ok(())
}

/// The program's spare registers, `n` from the shared ones, 0 at its start.
fn init(planned: &Planned, n: u8, blocks: &mut [Block], wave64: bool) {
    let i = Synthetic { kind: Kind::Init, site: planned.ordinal, spare: planned.spare, fields: n };
    let start = blocks[0].offset;
    blocks[0].insts.insert(0, i.inst(start, wave64));
}

/// What a listed load becomes.
#[derive(Clone, Copy)]
enum Source {
    Const(u8),
    Reg(u8),
}

/// What a listed load of `field` becomes, the query's field registers from `fields`.
fn field_source(field: Field, fields: u8) -> Source {
    field.slot().map_or(Source::Const(field.constant()), |k| Source::Reg(fields + k))
}

/// The listed load at `offset` (in every block holding it) replaced by a copy of `from`
/// into its destination: `v_mov_b32` or `s_mov_b32`; a load of several dwords by one copy a
/// dword, of `from` and the registers after it.
fn replace_load(blocks: &mut [Block], offset: usize, from: Source, wave64: bool, vgprs: u16) -> Result<(), &'static str> {
    let mut found = false;
    for block in blocks.iter_mut() {
        let mut i = 0;
        while i < block.insts.len() {
            if block.insts[i].machine.offset != offset {
                i += 1;
                continue;
            }
            found = true;
            let writes: Vec<Reg> = block.insts[i].writes.iter().map(|w| w.0).collect();
            if writes.is_empty() {
                return Err("listed load destination");
            }
            let mut copies = Vec::with_capacity(writes.len());
            for (n, dst) in writes.into_iter().enumerate() {
                let src = match from {
                    // (inline constants 0 to 64 are codes 128 to 192)
                    Source::Const(k) if k <= 64 => 128 + u32::from(k),
                    Source::Reg(v) if usize::from(v) + n < 256 => 256 + u32::from(v) + n as u32,
                    _ => return Err("listed load replacement"),
                };
                let machine = match (dst, from) {
                    // v_mov_b32 v<dst>, src
                    (Reg::V(dst), _) => Instruction {
                        offset,
                        encoding: Encoding::Vop1,
                        opcode: 1,
                        words: vec![0x7E00_0000 | u32::from(dst) << 17 | 1 << 9 | src],

                    },
                    // s_mov_b32 s<dst>, constant
                    (Reg::S(dst), Source::Const(_)) if dst < 106 => Instruction {
                        offset,
                        encoding: Encoding::Sop1,
                        opcode: 3,
                        words: vec![0xBE80_0000 | u32::from(dst) << 16 | 3 << 8 | src],

                    },
                    _ => return Err("listed load destination"),
                };
                copies.push(
                    crate::ir::inst_of(machine, wave64, vgprs)
                        .map_err(|_| "listed load replacement")?
                        .ok_or("listed load replacement")?,
                );
            }
            let n = copies.len();
            block.insts.splice(i..=i, copies);
            i += n;
        }
    }
    if found { Ok(()) } else { Err("listed load") }
}

/// An instruction we encode, checked to decode as `name`.
fn encoded(words: Vec<u32>, encoding: Encoding, opcode: u16, name: &str, offset: usize, wave64: bool, vgprs: u16) -> Result<Inst, &'static str> {
    let machine = Instruction { offset, encoding, opcode, words };
    let inst = crate::ir::inst_of(machine, wave64, vgprs).map_err(|_| "an instruction the substitution encodes")?.ok_or("an instruction the substitution encodes")?;
    if inst.name() != name {
        return Err("an instruction the substitution encodes decodes otherwise");
    }
    Ok(inst)
}

/// The substitution of a site with a candidate body: E traces the ray and goes to
/// the loop head P; P steps the query and, where it has a candidate, goes to P' (the
/// candidate's registers) and the body from C; the body goes from J to the commit and back
/// to P; where the query is done, P goes to X' (the committed hit's registers) and X. The
/// listed field loads become copies of the field registers.
fn body_loop(planned: &Planned, range: &Range, blocks: &mut Vec<Block>, wave64: bool, vgprs: u16) -> Result<(), &'static str> {
    let site = planned.site;
    let body = site.body.as_ref().ok_or("body")?;
    let (e, x) = (planned.e, planned.x);
    let s = planned.synthetic(Kind::Candidate);
    for &(o, field) in site.loads {
        replace_load(blocks, o, field_source(field, planned.fields), wave64, vgprs)?;
    }
    for &(o, field) in body.loads {
        replace_load(blocks, o, field_source(field, s.spare + CANDIDATE_FIELDS), wave64, vgprs)?;
    }
    let n = blocks.len();
    let (head, cand, commit, out) = (n, n + 1, n + 2, n + 3);
    let block = |offset: usize, insts: Vec<Inst>, exit: Exit| Block { offset, preds: Vec::new(), phis: Vec::new(), insts, exit };
    // The body from C to J.
    let (c, j) = (range.c, range.j);
    let into = if c.1 == 0 {
        c.0
    } else {
        let end = if c.0 == j.0 { j.1 } else { blocks[c.0].insts.len() };
        let tail = blocks[c.0].insts[c.1..end].to_vec();
        let exit = if c.0 == j.0 { Exit::Jump(commit) } else { blocks[c.0].exit };
        blocks.push(block(body.c, tail, exit));
        n + 4
    };
    if c.1 == 0 || c.0 != j.0 {
        blocks[j.0].insts.truncate(j.1);
        blocks[j.0].exit = Exit::Jump(commit);
    }
    // E, P, P', the commit and X'; where the walk never writes VCC, K keeps it from E to X'
    // (s_mov_b32 / s_mov_b64 s<K>, vcc at E, and back at X').
    let (op, name) = if wave64 { (4, "s_mov_b64") } else { (3, "s_mov_b32") };
    let vcc = u32::from(crate::ir::VCC);
    let mov = |dst: u32, src: u32, offset: usize| {
        encoded(vec![0xBE80_0000 | dst << 16 | op << 8 | src], Encoding::Sop1, op as u16, name, offset, wave64, vgprs)
    };
    let (save, restore) = match planned.vcc {
        Some(k) => (vec![mov(u32::from(k), vcc, site.entry)?], vec![mov(vcc, u32::from(k), site.exit)?]),
        None => (Vec::new(), Vec::new()),
    };
    blocks[e].insts = vec![planned.synthetic(Kind::Trace).inst(site.entry, wave64)];
    blocks[e].insts.extend(save);
    blocks[e].exit = Exit::Jump(head);
    let flag = u32::from(planned.synthetic(Kind::Proceed).spare + PROCEED);
    // v_cmp_ne_u32_e32 vcc, 0, v<flag>; s_cbranch_vccz (to X')
    let test = encoded(vec![0x7C00_0000 | 0xC5 << 17 | flag << 9 | 128], Encoding::Vopc, 0xC5, "v_cmp_ne_u32", site.entry, wave64, vgprs)?;
    let branch = encoded(vec![0xBF80_0000 | 6 << 16], Encoding::Sopp, 6, "s_cbranch_vccz", site.entry, wave64, vgprs)?;
    let proceed = planned.synthetic(Kind::Proceed).inst(site.entry, wave64);
    let commit = planned.synthetic(Kind::Commit).inst(body.j, wave64);
    let mut added = vec![
        block(site.entry, vec![proceed, test, branch], Exit::Branch { taken: out, not_taken: cand }),
        block(body.c, vec![s.inst(body.c, wave64)], Exit::Jump(into)),
        block(body.j, vec![commit], Exit::Jump(head)),
        block(site.exit, [vec![planned.synthetic(Kind::Committed).inst(site.exit, wave64)], restore].concat(), Exit::Jump(x)),
    ];
    if let Some(regs) = planned.waterfall {
        // Once per instance: P' narrows EXEC to the lanes with a candidate (EXEC saved); W
        // takes the first lane's candidate instance (its index, a candidate field) and the
        // lanes at it into the body; after the commit the lanes left go round again; then
        // EXEC is put back and the loop goes on at P. The console's waterfall form.
        if wave64 {
            return Err("a waterfall body in a wave64 program");
        }
        let [saved, left, first, lanes] = regs.map(u32::from);
        let key = u32::from(s.spare + CANDIDATE_FIELDS) + u32::from(Field::InstanceIndex.slot().ok_or("key")?);
        let exec = 126u32;
        let at = |words: Vec<u32>, encoding: Encoding, opcode: u16, name: &str, offset: usize| encoded(words, encoding, opcode, name, offset, wave64, vgprs);
        let (wf, back) = (n + 4 + usize::from(c.1 != 0), n + 5 + usize::from(c.1 != 0));
        // s_mov_b32 s<saved>, exec_lo; v_cmpx_ne_u32 exec_lo, 0, v<flag>
        added[1].insts.push(at(vec![0xBE80_0300 | saved << 16 | exec], Encoding::Sop1, 3, "s_mov_b32", body.c)?);
        added[1].insts.push(at(vec![0x7C00_0000 | 0xD5 << 17 | flag << 9 | 128], Encoding::Vopc, 0xD5, "v_cmpx_ne_u32", body.c)?);
        added[1].exit = Exit::Jump(wf);
        // v_readfirstlane_b32 s<first>, v<key>; v_cmp_eq_u32 s<lanes>, s<first>, v<key>;
        // s_and_saveexec_b32 s<left>, s<lanes>
        let w_insts = vec![
            at(vec![0x7E00_0400 | first << 17 | (256 + key)], Encoding::Vop1, 2, "v_readfirstlane_b32", body.c)?,
            at(vec![0xD4C2_0000 | lanes, first | (256 + key) << 9], Encoding::Vop3, 0xC2, "v_cmp_eq_u32", body.c)?,
            at(vec![0xBE80_3C00 | left << 16 | lanes], Encoding::Sop1, 0x3C, "s_and_saveexec_b32", body.c)?,
        ];
        // after the commit: s_andn2_b32 exec_lo, s<left>, exec_lo; s_cbranch_execnz (to W)
        added[2].insts.push(at(vec![0x8000_0000 | 0x14 << 23 | exec << 16 | exec << 8 | left], Encoding::Sop2, 0x14, "s_andn2_b32", body.j)?);
        added[2].insts.push(at(vec![0xBF89_0000], Encoding::Sopp, 9, "s_cbranch_execnz", body.j)?);
        added[2].exit = Exit::Branch { taken: wf, not_taken: back };
        // s_mov_b32 exec_lo, s<saved>
        let b_insts = vec![at(vec![0xBEFE_0300 | saved], Encoding::Sop1, 3, "s_mov_b32", body.j)?];
        let tail: Vec<Block> = blocks.drain(n..).collect();
        blocks.append(&mut added);
        blocks.extend(tail);
        blocks.push(block(body.c, w_insts, Exit::Jump(into)));
        blocks.push(block(body.j, b_insts, Exit::Jump(head)));
        debug_assert_eq!(blocks.len(), back + 1);
        return Ok(());
    }
    // (C's tail, if C was inside its block, after them)
    let tail: Vec<Block> = blocks.drain(n..).collect();
    blocks.append(&mut added);
    blocks.extend(tail);
    Ok(())
}

/// Removes the blocks no longer reached from the entry, keeping the others in order.
fn drop_unreachable(blocks: &mut Vec<Block>) {
    let mut seen = vec![false; blocks.len()];
    let mut work = vec![0];
    seen[0] = true;
    while let Some(b) = work.pop() {
        for s in blocks[b].exit.successors() {
            if !seen[s] {
                seen[s] = true;
                work.push(s);
            }
        }
    }
    let mut new = vec![usize::MAX; blocks.len()];
    let mut n = 0;
    for (b, &s) in seen.iter().enumerate() {
        if s {
            new[b] = n;
            n += 1;
        }
    }
    let old = std::mem::take(blocks);
    for (b, mut block) in old.into_iter().enumerate() {
        if !seen[b] {
            continue;
        }
        block.exit = match block.exit {
            Exit::Jump(t) => Exit::Jump(new[t]),
            Exit::Branch { taken, not_taken } => Exit::Branch { taken: new[taken], not_taken: new[not_taken] },
            other => other,
        };
        blocks.push(block);
    }
}

/// Passes a loop the entry lists may take ([`unrolled`]).
const UNROLLED_PASSES: usize = 16;

/// `p` with each loop the entry lists ([`Entry::unrolled`]) taken pass by pass; `None` where it
/// lists none. A listed loop ([`loop_passes`]) is copied once per pass, each copy's latch going
/// on to the next copy's head and the last copy's out; in each copy, an `s_cselect_b32` whose
/// SCC that pass knows becomes an `s_mov_b32` of the operand it picks, and a branch on such an
/// SCC a jump. The same program: each pass runs as before, the choices it makes on scalars
/// the program fixes made already; the checks then follow each pass's values apart (a
/// select on an `s_cselect_b32` of EXEC reads its operands only in the lanes that pick them,
/// [`Lanes::pick`]).
fn unrolled(entry: &Entry, p: &Program) -> Result<Option<Program>, String> {
    if entry.unrolled.is_empty() {
        return Ok(None);
    }
    let mut q = p.clone();
    for &head in entry.unrolled {
        let at = |why: &str| format!("the loop at {head:#x}: {why}");
        let passes = loop_passes(&q, head).map_err(at)?;
        let (wave64, vgprs) = (q.wave64, q.vgprs);
        q = crate::ir::rebuilt(&q, |blocks| unroll_edit(&passes, blocks, wave64, vgprs)).map_err(|e| at(&e.to_string()))?;
    }
    Ok(Some(q))
}

/// A loop to take pass by pass ([`unrolled`]).
#[derive(Debug)]
struct Passes {
    /// Its blocks, the head first.
    blocks: Vec<usize>,
    latch: usize,
    /// The block the latch leaves to.
    out: usize,
    /// Per pass: per (block, instruction) of an `s_cselect_b32` or a block's closing branch on
    /// SCC whose SCC the pass knows, its value.
    known: Vec<HashMap<(usize, usize), bool>>,
}

/// The loop of `p` whose head is the block at `offset`, with what each of its passes knows: a
/// loop with one back edge, from its latch, the only block that leaves the loop (one way to
/// the head, the other out, on SCC), entered only at its head, and whose pass count the
/// program fixes. Each phi of an SGPR at the head that comes in from before the loop with one
/// constant starts known; each pass knows the scalars made of known ones and constants
/// ([`scalar_value`]), the next pass's phis by what comes over the back edge. The latch's SCC
/// must be known in every pass, and say "out" within [`UNROLLED_PASSES`].
fn loop_passes(p: &Program, offset: usize) -> Result<Passes, &'static str> {
    let n = p.blocks.len();
    let heads: Vec<usize> = (0..n).filter(|&b| p.blocks[b].offset == offset).collect();
    let [h] = heads[..] else { return Err("no one block at the head") };
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; n];
    for (k, &b) in order.iter().enumerate() {
        index[b] = k;
    }
    let latches: Vec<usize> = p.blocks[h].preds.iter().copied().filter(|&q| index[q] != usize::MAX && index[q] >= index[h]).collect();
    let [l] = latches[..] else { return Err("not one back edge") };
    let mut inside = vec![false; n];
    inside[h] = true;
    let mut work = vec![l];
    while let Some(x) = work.pop() {
        if !std::mem::replace(&mut inside[x], true) {
            work.extend(p.blocks[x].preds.iter().copied());
        }
    }
    let blocks: Vec<usize> = std::iter::once(h).chain((0..n).filter(|&b| inside[b] && b != h)).collect();
    let mut out = None;
    for &b in &blocks {
        if b != h && p.blocks[b].preds.iter().any(|&q| !inside[q]) {
            return Err("entered other than at its head");
        }
        for s in p.blocks[b].exit.successors().into_iter().filter(|&s| !inside[s]) {
            if b != l || out.replace(s).is_some() {
                return Err("left other than from its latch");
            }
        }
    }
    let out = out.ok_or("never left")?;
    let Exit::Branch { taken, .. } = p.blocks[l].exit else { return Err("the latch does not branch") };
    let branch = p.blocks[l].insts.last().ok_or("the latch does not branch")?;
    // (the SCC that goes round again)
    let again = match branch.name() {
        "s_cbranch_scc1" => taken == h,
        "s_cbranch_scc0" => taken != h,
        _ => return Err("the latch does not branch on SCC"),
    };
    let mut defs: HashMap<Value, (usize, usize)> = HashMap::default();
    for (b, block) in p.blocks.iter().enumerate() {
        for (i, inst) in block.insts.iter().enumerate() {
            for &(_, v) in &inst.writes {
                defs.insert(v, (b, i));
            }
        }
    }
    let back = p.blocks[h].preds.iter().position(|&q| q == l).ok_or("the back edge")?;
    let phis: Vec<&crate::ir::Phi> = p.blocks[h].phis.iter().filter(|ph| matches!(ph.reg, Reg::S(_))).collect();
    let mut env: HashMap<Value, u32> = HashMap::default();
    for ph in &phis {
        let from: Vec<Option<u32>> = ph
            .args
            .iter()
            .enumerate()
            .filter(|&(k, _)| k != back)
            .map(|(_, &a)| scalar_value(p, &defs, a, &HashMap::default(), 64))
            .collect();
        if let Some(&Some(c)) = from.first()
            && from.iter().all(|&x| x == Some(c))
        {
            env.insert(ph.value, c);
        }
    }
    let mut known = Vec::new();
    for _ in 0..UNROLLED_PASSES {
        let mut now = HashMap::default();
        for &b in &blocks {
            let insts = &p.blocks[b].insts;
            for (i, inst) in insts.iter().enumerate() {
                let decides = inst.name() == "s_cselect_b32"
                    || i + 1 == insts.len()
                        && matches!(inst.name(), "s_cbranch_scc0" | "s_cbranch_scc1")
                        && matches!(p.blocks[b].exit, Exit::Branch { .. });
                if let Some(scc) = inst.read(Reg::Scc).filter(|_| decides).and_then(|v| scalar_value(p, &defs, v, &env, 64)) {
                    now.insert((b, i), scc != 0);
                }
            }
        }
        let scc = *now.get(&(l, p.blocks[l].insts.len() - 1)).ok_or("the latch's SCC is not known in every pass")?;
        known.push(now);
        if scc != again {
            return Ok(Passes { blocks, latch: l, out, known });
        }
        env = phis
            .iter()
            .filter_map(|ph| scalar_value(p, &defs, ph.args[back], &env, 64).map(|c| (ph.value, c)))
            .collect();
    }
    Err("more passes than are taken apart")
}

/// The value of scalar value `v` (SCC as 0 or 1) where it is fixed: made by scalar ALU
/// instructions (moves, adds, shifts, bitwise operations, selects, compares) of constants and
/// of the values `env` knows, followed back `depth` steps at most.
fn scalar_value(p: &Program, defs: &HashMap<Value, (usize, usize)>, v: Value, env: &HashMap<Value, u32>, depth: u32) -> Option<u32> {
    if let Some(&c) = env.get(&v) {
        return Some(c);
    }
    let &(b, i) = defs.get(&v).filter(|_| depth > 0)?;
    let inst = &p.blocks[b].insts[i];
    let Fields::Sop { src, .. } = &inst.fields else { return None };
    let arg = |n: usize| -> Option<u32> {
        match *src.get(n)? {
            Operand::Scalar { code, dwords: 1 } => scalar_value(p, defs, inst.read(Reg::S(code))?, env, depth - 1),
            ref op => constant(op),
        }
    };
    let name = inst.name();
    if inst.write(Reg::Scc) == Some(v) {
        let (a, c) = (arg(0)?, arg(1)?);
        let (x, y) = (a as i32, c as i32);
        let r = match name {
            "s_cmp_eq_u32" | "s_cmp_eq_i32" => a == c,
            "s_cmp_lg_u32" | "s_cmp_lg_i32" => a != c,
            "s_cmp_lt_u32" => a < c,
            "s_cmp_le_u32" => a <= c,
            "s_cmp_gt_u32" => a > c,
            "s_cmp_ge_u32" => a >= c,
            "s_cmp_lt_i32" => x < y,
            "s_cmp_le_i32" => x <= y,
            "s_cmp_gt_i32" => x > y,
            "s_cmp_ge_i32" => x >= y,
            _ => return None,
        };
        return Some(u32::from(r));
    }
    let a = arg(0)?;
    Some(match name {
        "s_mov_b32" => a,
        "s_add_i32" | "s_add_u32" => a.wrapping_add(arg(1)?),
        "s_sub_i32" | "s_sub_u32" => a.wrapping_sub(arg(1)?),
        "s_mul_i32" => a.wrapping_mul(arg(1)?),
        "s_lshl_b32" => a << (arg(1)? & 31),
        "s_lshr_b32" => a >> (arg(1)? & 31),
        "s_ashr_i32" => ((a as i32) >> (arg(1)? & 31)) as u32,
        "s_and_b32" => a & arg(1)?,
        "s_or_b32" => a | arg(1)?,
        "s_xor_b32" => a ^ arg(1)?,
        "s_cselect_b32" => {
            let scc = scalar_value(p, defs, inst.read(Reg::Scc)?, env, depth - 1)?;
            if scc != 0 { a } else { arg(1)? }
        }
        _ => return None,
    })
}

/// [`unrolled`]'s edit of the blocks (without phis) for one loop.
fn unroll_edit(passes: &Passes, blocks: &mut Vec<Block>, wave64: bool, vgprs: u16) -> Result<(), &'static str> {
    let count = passes.known.len();
    let (base, size) = (blocks.len(), passes.blocks.len());
    let place: HashMap<usize, usize> = passes.blocks.iter().enumerate().map(|(k, &b)| (b, k)).collect();
    // (copy `k` of loop block `b`; copy 0 is the block itself)
    let copy = |k: usize, b: usize| if k == 0 { b } else { base + (k - 1) * size + place[&b] };
    let within = |k: usize, s: usize| if place.contains_key(&s) { copy(k, s) } else { s };
    for k in 1..count {
        for &b in &passes.blocks {
            let mut c = blocks[b].clone();
            c.exit = match c.exit {
                Exit::Jump(t) => Exit::Jump(within(k, t)),
                Exit::Branch { taken, not_taken } => Exit::Branch { taken: within(k, taken), not_taken: within(k, not_taken) },
                other => other,
            };
            blocks.push(c);
        }
    }
    for (k, known) in passes.known.iter().enumerate() {
        for (&(b, i), &scc) in known {
            let at = copy(k, b);
            let inst = &blocks[at].insts[i];
            if inst.name() == "s_cselect_b32" {
                blocks[at].insts[i] = picked(inst, scc, wave64, vgprs)?;
            } else if b != passes.latch {
                let Exit::Branch { taken, not_taken } = blocks[at].exit else { return Err("a branch taken apart") };
                let to = if scc == (inst.name() == "s_cbranch_scc1") { taken } else { not_taken };
                blocks[at].insts.pop();
                blocks[at].exit = Exit::Jump(to);
            }
        }
        // (the latch: on to the next pass's head, or out after the last)
        let l = copy(k, passes.latch);
        blocks[l].insts.pop();
        blocks[l].exit = Exit::Jump(if k + 1 < count { copy(k + 1, passes.blocks[0]) } else { passes.out });
    }
    Ok(())
}

/// `s_cselect_b32` `inst` as the `s_mov_b32` of the operand it picks where SCC is `scc`.
fn picked(inst: &Inst, scc: bool, wave64: bool, vgprs: u16) -> Result<Inst, &'static str> {
    let words = &inst.machine.words;
    let w = *words.first().ok_or("a select taken apart")?;
    let code = if scc { w & 0xFF } else { w >> 8 & 0xFF };
    let mut out = vec![0xBE80_0300 | (w >> 16 & 0x7F) << 16 | code];
    // (a literal follows)
    if code == 255 {
        out.push(*words.get(1).ok_or("a select taken apart")?);
    }
    encoded(out, Encoding::Sop1, 3, "s_mov_b32", inst.machine.offset, wave64, vgprs)
}

/// `p`, the program in `c`, with its sites substituted when it is listed and every check
/// passes; the outcome is logged by program.
pub fn substituted(c: &crate::Container, native: &crate::NativeProgram, p: &Program) -> Option<Program> {
    let _zone = larp_tracy::zone!("shader: ray-query sites");
    let hash = super::by_hash::hash(c);
    report_derived(hash, native, p);
    match plan(hash, native, p)? {
        Err(why) => {
            note(hash, &format!("translated with its walks: {why}"));
            None
        }
        Ok((plan, unrolled)) => match apply(&plan, unrolled.as_ref().unwrap_or(p)) {
            Ok(q) if !loops_kept(native, unrolled.as_ref().unwrap_or(p), &q) => {
                note(hash, "translated with its walks: a per-lane resource loop proven on the program is not proven with the queries");
                None
            }
            Ok(q) => {
                note(hash, &format!("{} sites as host ray queries, {}", plan.len(), plan.mode()));
                Some(q)
            }
            Err(e) => {
                note(hash, &format!("translated with its walks: the substitution: {e}"));
                None
            }
        },
    }
}

/// Opt-in diagnostics only. Derived entries still go through the normal
/// program checks when loaded from disk.
fn report_derived(hash: u64, native: &crate::NativeProgram, p: &Program) {
    // The sites as the finder reads them, said for every program with a node test (`derive`): a line each.
    // (`LARP_SITES_DERIVE=brief`: the verdict alone.)
    static DERIVE: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    let derive = *DERIVE.get_or_init(|| match std::env::var("LARP_SITES_DERIVE").as_deref().map(str::trim) {
        Ok("1") => 1,
        Ok("brief") => 2,
        _ => 0,
    });
    if derive != 0 {
        derive::dump(hash, p);
        for line in derive::report(hash, native, p) {
            if derive == 1 {
                eprintln!("RT-DERIVE {hash:016x}: {line}");
            } else if let Some(verdict) = line.strip_prefix("check: the entry as found: ") {
                println!("sites {hash:016x}: {verdict}");
            }
        }
    }
}

/// Whether every per-lane resource loop whose compare resource tracking proves on `p`, as
/// [`plan`] took it, is proven on `q`, `p` with its sites substituted,
/// which is the program the lowering emits. Copies of a block share their instructions'
/// offsets and need not be proven alike, so every instruction of `q` at the offset of a
/// compare proven on `p` must be proven on `q`.
fn loops_kept(native: &crate::NativeProgram, p: &Program, q: &Program) -> bool {
    let proven = |p: &Program| -> Option<BTreeSet<(usize, usize)>> {
        let st = crate::structure::structure(p).ok()?;
        let res = crate::resource::track(p, &native.layout, native.stage, Some(&st)).ok()?;
        Some(res.waterfall.compares.iter().copied().collect())
    };
    let Some(before) = proven(p) else { return true };
    let offsets: BTreeSet<usize> = before.iter().map(|&(b, i)| p.blocks[b].insts[i].machine.offset).collect();
    let Some(after) = proven(q) else { return offsets.is_empty() };
    q.blocks.iter().enumerate().all(|(b, block)| {
        block
            .insts
            .iter()
            .enumerate()
            .all(|(i, inst)| !offsets.contains(&inst.machine.offset) || after.contains(&(b, i)))
    })
}

/// One line about program `hash` in the log.
pub(crate) fn note(hash: u64, what: &str) {
    eprintln!("RT-HOST {hash:016x}: {what}");
}


/// Insert a query into the compute fixture used in rayquery's binding test.
#[cfg(test)]
pub(in crate::emit) fn fixture_query(p: &Program, ordinal: u32) -> Program {
    let site = site(ordinal).unwrap();
    let views = program_views(program_of(ordinal).unwrap().1);
    let waterfall = site.body.as_ref().is_some_and(|b| !b.scalars.is_empty());
    let planned = Planned {
        ordinal, site, spare: 128, fields: 128 + SHARED_SPARES,
        e: 1, x: 3, body: None, vcc: None,
        waterfall: waterfall.then_some([80, 81, 82, 83]),
    };
    crate::ir::rebuilt(p, |blocks| {
        let setup = &mut blocks[0];
        let tail = setup.insts.split_off(setup.insts.len() - 3);
        let load = setup.insts.iter().position(|i| i.name() == "s_load_dwordx8").unwrap();
        let template = setup.insts.remove(load);
        for view in &views {
            let mut inst = template.clone();
            inst.machine.offset = *view;
            setup.insts.push(inst);
        }
        setup.exit = Exit::Jump(1);
        let block = |offset, insts, exit| Block { offset, insts, exit, phis: vec![], preds: vec![] };
        blocks.push(block(site.entry, vec![], Exit::Jump(2)));
        blocks.push(block(site.test, vec![], Exit::Jump(3)));
        blocks.push(block(site.exit, tail, Exit::End));
        init(&planned, SHARED_SPARES + site.committed_field_count(), blocks, false);
        if let Some(body) = &site.body {
            let copy = |at, dst| encoded(vec![0x7e00_0200 | u32::from(dst) << 17], Encoding::Vop1, 1, "v_mov_b32", at, false, 128);
            for &(at, _) in body.loads {
                blocks[2].insts.push(copy(at, 110)?);
            }
            blocks[2].insts.push(copy(body.c, body.decision)?);
            for &(at, _) in site.loads {
                blocks[3].insts.insert(0, copy(at, 110)?);
            }
            let range = Range {
                c: (2, 0), j: (2, blocks[2].insts.len()),
                blocks: vec![false, false, true, false], waterfall,
            };
            body_loop(&planned, &range, blocks, false, 128)?;
        } else {
            blocks[1].insts.push(planned.synthetic(Kind::Query).inst(site.entry, false));
            blocks[1].exit = Exit::Jump(3);
            drop_unreachable(blocks);
        }
        Ok(())
    }).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: Body = Body {
        c: 0x100,
        j: 0x200,
        decision: 9,
        commit: Commit::Eq(u32::MAX),
        candidates: &[(10, Meaning::T), (11, Meaning::Hit)],
        loads: &[],
        scalars: &[(40, Meaning::Instance), (41, Meaning::Offset)],
    };

    fn site(entry: usize, loads: &'static [(usize, Field)], body: Option<Body>, group: &'static [usize]) -> Site {
        Site {
            entry,
            exit: entry + 0x400,
            test: entry + 0x10,
            bottom: Some(entry + 0x20),
            ray: [1, 2, 3, 4, 5, 6, 7],
            view: 0x10,
            roots: &[],
            flags: ACCEPT_FIRST_HIT_AND_END_SEARCH,
            lane_flags: None,
            mask: 0xff,
            tmin: Tmin::Const(0.0),
            outputs: &[(20, Meaning::Hit)],
            loads,
            body,
            group,
        }
    }

    #[test]
    fn builtin_inventory_and_candidate_counters() {
        assert_eq!(LISTED.len(), 58);
        assert_eq!(LISTED.iter().map(|entry| entry.sites.len()).sum::<usize>(), 384);
        assert_eq!(LISTED.iter().map(|entry| entry.hash).collect::<HashSet<_>>().len(), 58);
        let mut count = 0;
        for (ordinal, site) in LISTED.iter().flat_map(|e| e.sites).enumerate() {
            if site.opaque_query() {
                continue;
            }
            let trace = Synthetic { kind: Kind::Trace, site: ordinal as u32, spare: 128, fields: 160 };
            let step = Synthetic { kind: Kind::Proceed, ..trace };
            assert!(!trace.candidate_fields().contains(&trace.proceed_count()));
            assert_ne!(step.proceed(), step.proceed_count());
            assert!(trace.effects(1).1.contains(&step.proceed_count()));
            assert!(step.operand_reads(1).contains(&step.proceed_count()));
            assert!(step.effects(1).1.contains(&step.proceed_count()));
            count += 1;
        }
        assert!(count > 0 && count < 384);
    }

    #[test]
    fn the_table_fits_the_count_buffer() {
        let sites: usize = table().iter().map(|e| e.sites.len()).sum();
        assert!(sites as u32 <= RT_COUNTS / 4, "{sites} sites, room for {}", RT_COUNTS / 4);
    }

    #[test]
    fn every_entry_has_whole_groups_and_its_spares() {
        for e in table() {
            group_check(e.sites).unwrap_or_else(|why| panic!("{:#x}: {why}", e.hash));
            // (a program's registers end at v128 at the latest in the table)
            spares_of(e.sites, 128).unwrap_or_else(|why| panic!("{:#x}: {why}", e.hash));
        }
    }

    #[test]
    fn sites_share_the_candidate_spares() {
        const LOADS: &[(usize, Field)] = &[(0x900, Field::Base)];
        // Two groups with committed field loads and a lone site without: one shared block
        // and one committed block per group.
        let sites = [
            site(0x1000, LOADS, Some(BODY), &[1]),
            site(0x2000, &[], Some(BODY), &[0]),
            site(0x3000, &[], Some(BODY), &[]),
            site(0x4000, LOADS, Some(BODY), &[]),
        ];
        let (fields, n) = spares_of(&sites, 100).unwrap();
        assert_eq!(n, SHARED_SPARES + 2 * FIELD_REGS);
        assert_eq!(fields[0], fields[1]);
        assert_eq!(u16::from(fields[0]), 100 + u16::from(SHARED_SPARES));
        assert_eq!(u16::from(fields[2]), 100 + u16::from(CANDIDATE_FIELDS));
        assert_eq!(fields[3], fields[0] + FIELD_REGS);
        // Eighteen sites with bodies and loads, in six groups: under v256 from v88.
        let many: Vec<Site> = (0..18).map(|k| site(0x1000 * (k + 1), if k % 3 == 0 { LOADS } else { &[] }, Some(BODY), &[])).collect();
        assert!(spares_of(&many, 88).is_ok());
        // Past v255: refused.
        assert_eq!(spares_of(&many, 219).unwrap().1, SHARED_SPARES + 6 * FIELD_REGS);
        assert!(spares_of(&many, 220).is_err());
        // No body: no spares.
        let plain = [site(0x1000, &[], None, &[])];
        assert_eq!(spares_of(&plain, 100).unwrap().1, 0);
    }

    #[test]
    fn groups_name_each_other() {
        assert!(group_check(&[site(0x1000, &[], Some(BODY), &[1]), site(0x2000, &[], Some(BODY), &[0])]).is_ok());
        // (itself; a site the program does not have; not named back; twice)
        assert!(group_check(&[site(0x1000, &[], Some(BODY), &[0])]).is_err());
        assert!(group_check(&[site(0x1000, &[], Some(BODY), &[3])]).is_err());
        assert!(group_check(&[site(0x1000, &[], Some(BODY), &[1]), site(0x2000, &[], Some(BODY), &[])]).is_err());
        assert!(group_check(&[site(0x1000, &[], Some(BODY), &[1, 1]), site(0x2000, &[], Some(BODY), &[0])]).is_err());
        // Committed field loads in a group with a site without a body: refused.
        const LOADS: &[(usize, Field)] = &[(0x900, Field::Base)];
        assert!(group_check(&[site(0x1000, LOADS, Some(BODY), &[1]), site(0x2000, &[], None, &[0])]).is_err());
    }

    /// One query at E with committed field loads: refused where its query writes no field
    /// registers, taken where it gives extended fields (the instance, hit kind or barycentrics
    /// as outputs: its query writes the committed field block, [`spares_of`], and the loads
    /// become copies of it, as the deferred gathers' sites need).
    #[test]
    fn a_query_without_a_body_lists_field_loads_only_with_extended_fields() {
        const LOADS: &[(usize, Field)] = &[(0x900, Field::Geometry), (0x940, Field::Primitive)];
        let plain = site(0x1000, LOADS, None, &[]);
        assert!(!writes_fields(&plain) && !plain.extended_fields());
        assert!(group_check(std::slice::from_ref(&plain)).is_err());
        assert!(meanings_check(&plain).is_err());
        let mut extended = site(0x1000, LOADS, None, &[]);
        extended.outputs = &[(20, Meaning::Hit), (21, Meaning::Instance), (22, Meaning::HitKind)];
        assert!(extended.opaque_query() && extended.extended_fields() && writes_fields(&extended));
        assert!(group_check(std::slice::from_ref(&extended)).is_ok());
        assert!(meanings_check(&extended).is_ok());
        let sites = [extended];
        let (fields, n) = spares_of(&sites, 100).unwrap();
        assert_eq!((fields[0], n), (100 + SHARED_SPARES, SHARED_SPARES + EXTENDED_FIELD_REGS));
        // (in a group with a site whose query gives none: refused, as before)
        let mut a = site(0x1000, LOADS, None, &[1]);
        a.outputs = sites[0].outputs;
        assert!(group_check(&[a, site(0x2000, &[], None, &[0])]).is_err());
        // The deferred gathers' sites are such queries (wave64 and wave32), and the distant LOD
        // light's four (`b0f711280e298008`).
        for hash in [0xc446_97c4_f620_d86e, 0xbe1e_7049_f0bd_75d0, 0x645f_9200_02a6_a43f, 0x47c4_6db3_87f3_0d7e] {
            let s = &table().iter().find(|e| e.hash == hash).expect("the deferred gather's entry").sites[0];
            assert!(s.body.is_none() && !s.loads.is_empty() && s.extended_fields() && writes_fields(s));
        }
        let lod = table().iter().find(|e| e.hash == 0xb0f7_1128_0e29_8008).expect("the distant LOD light's entry");
        assert_eq!(lod.sites.len(), 4);
        assert!(lod.sites.iter().all(|s| s.body.is_none() && !s.loads.is_empty() && s.extended_fields() && s.group.is_empty()));
        assert!(group_check(lod.sites).is_ok());
    }

    /// A lone query without a body may list committed field loads where it gives the extended
    /// fields (its instance pointer, hit kind or barycentrics: `645f920002a6a43f`
    /// and `47c46db387f30d7e`);
    /// not where it gives the hit, zero and t only.
    #[test]
    fn a_lone_query_lists_loads_only_with_extended_fields() {
        const LOADS: &[(usize, Field)] = &[(0x900, Field::Base)];
        let mut s = site(0x1000, LOADS, None, &[]);
        assert!(group_check(std::slice::from_ref(&s)).is_err());
        s.outputs = &[(20, Meaning::Hit), (21, Meaning::Instance)];
        assert!(s.extended_fields());
        assert!(group_check(std::slice::from_ref(&s)).is_ok());
    }

    /// The candidate's face (`Meaning::Facing`) is read only by an ordered compare with 0 as
    /// floats, without modifiers (`v_cmp_lt_f32 vcc_lo, 0, v56` of 0fa0a1fcb90a8d21 at 0x6158),
    /// and is no output.
    #[test]
    fn the_face_is_read_only_by_its_sign() {
        let words: [u32; 10] = [
            0x7C02_7080, // v_cmp_lt_f32 vcc_lo, 0, v56
            0x7C02_70F2, // v_cmp_lt_f32 vcc_lo, 1.0, v56
            0x7C04_7080, // v_cmp_eq_f32 vcc_lo, 0, v56
            0x7C02_7139, // v_cmp_lt_f32 vcc_lo, v57, v56
            0xD404_0003, // v_cmp_gt_f32 s3, v56, 0
            0x0001_0138,
            0xD404_0003, // v_cmp_gt_f32 s3, -v56, 0
            0x2001_0138,
            0x1E70_6F0D, // v_min_f32 v56, v13, v55
            0xBF81_0000, // s_endpgm
        ];
        let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let p = crate::ir::build(&code, false, 128).expect("ir::build");
        let sign = |offset: usize| {
            let (b, i) = unique_inst(&p, offset).expect("the compare");
            sign_compare(&p.blocks[b].insts[i], &[Reg::V(56)])
        };
        assert!(sign(0) && sign(16));
        assert!(!sign(4) && !sign(8) && !sign(12) && !sign(24) && !sign(32));
        let mut s = site(0x1000, &[], Some(BODY), &[]);
        s.outputs = &[(20, Meaning::Hit), (8, Meaning::Facing)];
        assert!(meanings_check(&s).is_err());
        s.body = None;
        s.outputs = &[(20, Meaning::Hit), (21, Meaning::Instance), (8, Meaning::Facing)];
        assert!(meanings_check(&s).is_err());
    }

    /// A buffer load's sources for the first-lane check: its descriptor and scalar offset, and
    /// its record index where it indexes (`idxen`) and its byte offset where it offsets by one
    /// (`offen`) (0fa0a1fcb90a8d21 at 0x1bec, 0x1ab4 and 0x1b18).
    #[test]
    fn a_buffer_load_reads_its_address_where_it_indexes() {
        let words: [u32; 7] = [
            0xE030_2034, // buffer_load_dword v73, v69, s[40:43], 0 idxen offset:52
            0x800A_4945,
            0xE030_000C, // buffer_load_dword v72, v0, s[16:19], 0 offset:12
            0x8004_4800,
            0xE034_1000, // buffer_load_dwordx2 v[71:72], v71, s[16:19], 0 offen
            0x8004_4747,
            0xBF81_0000, // s_endpgm
        ];
        let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let p = crate::ir::build(&code, false, 128).expect("ir::build");
        let sources = |offset: usize| {
            let (b, i) = unique_inst(&p, offset).expect("the instruction");
            buffer_sources(&p.blocks[b].insts[i])
        };
        let (scalars, index, offset) = sources(0).expect("a buffer load");
        assert!(scalars.contains(&Reg::S(40)) && scalars.contains(&Reg::S(43)));
        assert_eq!((index, offset), (vec![Reg::V(69)], vec![]));
        let (scalars, index, offset) = sources(8).expect("a buffer load");
        assert!(scalars.contains(&Reg::S(16)) && index.is_empty() && offset.is_empty());
        let (_, index, offset) = sources(16).expect("a buffer load");
        assert_eq!((index, offset), (vec![], vec![Reg::V(71)]));
        assert!(sources(24).is_none());
    }

    /// A first lane's read of a geometry's record is allowed where it only picks a descriptor:
    /// read as a scalar load's offset (0fa0a1fcb90a8d21 at 0x1a98 and 0x1aa0), not as a vector
    /// operand.
    #[test]
    fn a_geometry_record_read_only_picks_a_descriptor() {
        let build = |use_: &[u32]| {
            // v_readfirstlane_b32 s16, v72; the use; s_endpgm
            let words: Vec<u32> = [&[0x7E20_0548], use_, &[0xBF81_0000]].concat();
            let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            crate::ir::build(&code, false, 128).expect("ir::build")
        };
        // s_load_dwordx4 s[16:19], s[10:11], s16
        let load = build(&[0xF408_0405, 0x2000_0000]);
        assert_eq!(load.blocks[0].insts[1].name(), "s_load_dwordx4");
        assert!(picks_descriptor(&load, &load.blocks[0].insts[0]));
        // v_mov_b32 v77, s16
        let vector = build(&[0x7E9A_0210]);
        assert_eq!(vector.blocks[0].insts[1].name(), "v_mov_b32");
        assert!(!picks_descriptor(&vector, &vector.blocks[0].insts[0]));
    }

    /// The 32-bit V-buffers (0fa0 and 08e5, and their forms with a structure within a radius,
    /// 381e and 8e5d): every walk but the last culls back faces under the first lane's mask
    /// in an SGPR and runs its alpha-test body once per candidate instance (its node and
    /// offset among the body's scalars), giving the extended fields; a group's loads are
    /// listed with its first site. The last walk takes every triangle as not opaque and reads
    /// its candidate's face by its sign.
    #[test]
    fn the_32_bit_v_buffer_sites() {
        let entries: [(u64, u8, usize); 4] = [
            (0x0fa0_a1fc_b90a_8d21, 12, 3),
            (0x08e5_0a38_1bf0_a55d, 12, 3),
            (0x381e_f164_94cc_782d, 69, 7),
            (0x8e5d_070d_8d47_93ea, 70, 7),
        ];
        for (hash, mask, n) in entries {
            let e = table().iter().find(|e| e.hash == hash).expect("the entry");
            assert_eq!(e.sites.len(), n, "{hash:#x}");
            let (last, walks) = e.sites.split_last().expect("sites");
            for (k, s) in walks.iter().enumerate() {
                let body = s.body.as_ref().expect("a body");
                assert!(s.bottom.is_some() && !s.opaque_query() && s.extended_fields());
                assert_eq!((s.flags, s.mask), (CULL_BACK_FACING_TRIANGLES, mask_s(mask)));
                assert_eq!(body.scalars.iter().filter(|c| c.1 == Meaning::Instance).count(), 1);
                assert_eq!(body.scalars.iter().filter(|c| c.1 == Meaning::Offset).count(), 3);
                assert!(meanings_check(s).is_ok());
                assert_eq!(s.loads.is_empty(), s.group.iter().any(|&m| m < k), "{hash:#x} site {k}");
            }
            let body = last.body.as_ref().expect("a body");
            assert!(last.bottom.is_some() && !last.extended_fields() && last.group.is_empty());
            assert_eq!((last.flags, last.mask), (FORCE_NON_OPAQUE, 0xff));
            assert_eq!(body.candidates.iter().filter(|c| c.1 == Meaning::Facing).count(), 1);
            assert!(meanings_check(last).is_ok());
            assert_eq!(e.unread, if n == 7 { &[47u8][..] } else { &[][..] });
        }
    }

    #[test]
    fn lane_flags_are_a_ray_input() {
        let mut s = site(0x1000, &[], None, &[]);
        assert!(!s.ray_inputs().contains(&Reg::V(43)));
        s.lane_flags = Some(43);
        assert!(s.ray_inputs().contains(&Reg::V(43)));
        assert!(s.inputs().contains(&Reg::V(43)));
        // (the trace's synthetic instruction reads it: the 8RPP sun shadows' first far walk)
        let first: usize = table().iter().take_while(|e| e.hash != 0x7ec1_22fc_9eed_f367).map(|e| e.sites.len()).sum();
        let far = &table().iter().find(|e| e.hash == 0x7ec1_22fc_9eed_f367).unwrap().sites[2];
        let reg = Reg::V(far.lane_flags.unwrap());
        for kind in [Kind::Trace, Kind::Query] {
            let synthetic = Synthetic { kind, site: first as u32 + 2, spare: 200, fields: 0 };
            assert!(synthetic.operand_reads(1).contains(&reg));
        }
    }

    #[test]
    fn scalar_candidates_are_candidates() {
        let s = site(0x1000, &[], Some(BODY), &[]);
        assert!(s.candidate(Reg::S(40)) && s.candidate(Reg::S(41)) && s.candidate(Reg::V(10)));
        assert!(!s.candidate(Reg::S(42)));
        // (a node offset only in scalars; an instance pointer, its offset or 0 there)
        assert!(meanings_check(&s).is_ok());
    }

    #[test]
    fn only_supported_host_bindings_are_registered() {
        for entry in LISTED {
            host_compatible(entry).unwrap();
            for site in entry.sites {
                meanings_check(site).unwrap_or_else(|why| panic!("{:016x}: {why}", entry.hash));
            }
        }
        let unsupported = |view, own_lanes| {
            let mut s = site(0x1000, &[], None, &[]);
            s.view = view;
            let sites = Box::leak(vec![s].into_boxed_slice());
            let e = Entry { hash: 0, sites, unread: &[], own_lanes, unrolled: &[] };
            host_compatible(&e).is_err()
        };
        assert!(unsupported(heap(0x10), &[]));
        assert!(unsupported(0x10, &[0x20]));
        assert!(!unsupported(0x10, &[]));
    }

    #[test]
    fn committed_outputs_are_at_entry_in_a_body_before_any_commit() {
        let mut s = site(0x1000, &[], Some(BODY), &[]);
        s.outputs = &[(20, Meaning::Hit), (21, Meaning::HitKind), (22, Meaning::Zero), (23, Meaning::CommittedTOrEntry)];
        assert!(s.entry_in_body(Reg::V(20)) && s.entry_in_body(Reg::V(21)) && s.entry_in_body(Reg::V(23)));
        // (a count, a register that is no output, a scalar)
        assert!(!s.entry_in_body(Reg::V(22)) && !s.entry_in_body(Reg::V(24)) && !s.entry_in_body(Reg::S(20)));
        s.flags = CULL_BACK_FACING_TRIANGLES;
        assert!(!s.entry_in_body(Reg::V(21)));
    }

    /// The registers an entry leaves unread: none of its sites' outputs (whose values after X
    /// are the query's).
    #[test]
    fn unread_registers_are_no_outputs() {
        for e in table() {
            assert!(e.unread.iter().all(|&r| e.sites.iter().all(|s| !s.output(Reg::V(r)))), "{:#x}", e.hash);
        }
        let unread: Vec<_> = LISTED.iter().filter(|e| !e.unread.is_empty()).map(|e| e.hash).collect();
        assert_eq!(unread, [0x4e81_6e1e_f600_ddcf, 0x381e_f164_94cc_782d, 0x8e5d_070d_8d47_93ea]);
    }

    /// The console compiler's loop over the lanes' values, as the shadow programs read a
    /// texture's size (`002e93a6cc2aa355` at 0x3148): a first lane's read that opens it,
    /// and not without its compare or its retry.
    #[test]
    fn a_loop_over_the_lanes_values() {
        const READ: u32 = 0x7E04_0545; // v_readfirstlane_b32 s2, v69
        const CMPX: u32 = 0x7DA4_8A02; // v_cmpx_eq_u32 exec_lo, s2, v69
        const RETRY: u32 = 0xBE81_4701; // s_andn2_wrexec_b32 s1, s1
        const NOP: u32 = 0xBF80_0000;
        let build = |compare: u32, retry: u32| {
            let words = [
                0xBE80_037E, // s_mov_b32 s0, exec_lo
                0xBE81_037E, // s_mov_b32 s1, exec_lo
                READ,
                compare,
                0xF40C_0203, // s_load_dwordx8 s[8:15], s[6:7], s2
                0x0400_0000,
                0xBF8C_C07F, // s_waitcnt lgkmcnt(0)
                0xD54E_0046, // v_alignbit_b32 v70, s10, s9, 30
                0x0278_120A,
                retry,
                0xBF89_FFF7, // s_cbranch_execnz to the read
                0xBEFE_0300, // s_mov_b32 exec_lo, s0
                0xBF81_0000, // s_endpgm
            ];
            let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            crate::ir::build(&code, false, 128).expect("ir::build")
        };
        let opens = |p: &Program| {
            let (b, i) = unique_inst(p, 8).expect("the read");
            assert_eq!(p.blocks[b].insts[i].name(), "v_readfirstlane_b32");
            lane_loop(p, b, &p.blocks[b].insts[i])
        };
        assert!(opens(&build(CMPX, RETRY)));
        assert!(!opens(&build(NOP, RETRY)));
        assert!(!opens(&build(CMPX, NOP)));
    }

    #[test]
    fn no_builtin_requires_lane_overrides_or_unrolling() {
        assert!(LISTED.iter().all(|e| e.own_lanes.is_empty() && e.unrolled.is_empty()));
    }

    /// A first lane's read the entry makes the lane's own: a vector instruction's operand in the
    /// body is a per-lane use; a scalar instruction's is not.
    #[test]
    fn a_lanes_own_read_is_used_per_lane() {
        let build = |words: &[u32]| {
            let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            crate::ir::build(&code, false, 128).expect("ir::build")
        };
        let check = |p: &Program| {
            let n = p.blocks[0].insts.len();
            let range = Range { c: (0, 0), j: (0, n), blocks: vec![true; p.blocks.len()], waterfall: true };
            own_lane_check(p, &range, &[0])
        };
        // v_readfirstlane_b32 s8, v1; v_mad_u32_u24 v2, s8, v2, v3; s_endpgm
        let vector = build(&[0x7E10_0501, 0xD543_0002, 0x040E_0408, 0xBF81_0000]);
        assert_eq!(vector.blocks[0].insts[1].name(), "v_mad_u32_u24");
        assert_eq!(check(&vector), Ok(()));
        // v_readfirstlane_b32 s8, v1; s_add_i32 s9, s8, 1; s_endpgm
        let scalar = build(&[0x7E10_0501, 0x8109_8108, 0xBF81_0000]);
        assert_eq!(scalar.blocks[0].insts[1].name(), "s_add_i32");
        assert!(check(&scalar).is_err());
        // (not listed: not checked)
        let n = scalar.blocks[0].insts.len();
        let range = Range { c: (0, 0), j: (0, n), blocks: vec![true; scalar.blocks.len()], waterfall: true };
        assert_eq!(own_lane_check(&scalar, &range, &[]), Ok(()));
    }

    /// In a body run once per instance, what a read the entry makes the lane's own gives is no
    /// value of the wave's for another first lane's read: not through a vector copy, nor
    /// through a scalar load at an offset it gives (a lane's own descriptor) and what loads
    /// through that.
    #[test]
    fn a_lanes_own_value_is_not_the_waves() {
        let body = Body { c: 0, j: 0x100, decision: 9, commit: Commit::Eq(u32::MAX), candidates: &[], loads: &[], scalars: &[] };
        let s = site(0x200, &[], None, &[]);
        let check = |words: &[u32], own: &[usize]| {
            let p = program(&[words, &[0xBF81_0000]].concat(), false);
            let n = p.blocks[0].insts.len();
            let range = Range { c: (0, 0), j: (0, n), blocks: vec![true; p.blocks.len()], waterfall: true };
            first_lane_check(&s, &body, &p, &vec![true; p.blocks.len()], &range, own)
        };
        // v_mov_b32 v1, s20; v_readfirstlane_b32 s8, v1; v_mov_b32 v2, s8;
        // v_readfirstlane_b32 s9, v2
        let copy = [0x7E02_0214, 0x7E10_0501, 0x7E04_0208, 0x7E12_0502];
        assert_eq!(check(&copy, &[]), Ok(()));
        assert!(check(&copy, &[4]).unwrap_err().contains("at 0xc reads what v_readfirstlane_b32 at 0x4 makes"));
        // v_mov_b32 v77, s20; v_readfirstlane_b32 s0, v77; s_load_dwordx4 s[0:3], s[8:9], s0;
        // s_waitcnt lgkmcnt(0); buffer_load_dword v77, v0, s[0:3], 0 offset:12;
        // v_readfirstlane_b32 s14, v77
        let pick = [0x7E9A_0214, 0x7E00_054D, 0xF408_0004, 0x0000_0000, 0xBF8C_C07F, 0xE030_000C, 0x8000_4D00, 0x7E1C_054D];
        assert_eq!(check(&pick, &[]), Ok(()));
        assert!(check(&pick, &[4]).unwrap_err().contains("reads what s_load_dwordx4 at 0x8 makes"));
    }

    /// A lane's own read in a wave64 program: its uses' EXEC within the read's in each half of
    /// the pair, followed through the 64-bit forms (`s_and_saveexec_b64`, `s_mov_b64`); a half
    /// written from elsewhere is not.
    #[test]
    fn a_lanes_own_read_in_wave64() {
        let check = |between: &[u32]| {
            // v_readfirstlane_b32 s8, v1; s_and_saveexec_b64 s[0:1], s[2:3]; between;
            // v_mad_u32_u24 v2, s8, v2, v3; s_endpgm
            let words: Vec<u32> = [&[0x7E10_0501, 0xBE80_2402], between, &[0xD543_0002, 0x040E_0408, 0xBF81_0000]].concat();
            let p = program(&words, true);
            let n = p.blocks[0].insts.len();
            let range = Range { c: (0, 0), j: (0, n), blocks: vec![true; p.blocks.len()], waterfall: false };
            own_lane_check(&p, &range, &[0])
        };
        // (the AND's EXEC; EXEC put back as saved, by the pair or by its low half)
        assert_eq!(check(&[]), Ok(()));
        assert_eq!(check(&[0xBEFE_0400]), Ok(())); // s_mov_b64 exec, s[0:1]
        assert_eq!(check(&[0xBEFE_0300]), Ok(())); // s_mov_b32 exec_lo, s0
        // (a pair or a high half not known within the read's)
        assert!(check(&[0xBEFE_0402]).is_err()); // s_mov_b64 exec, s[2:3]
        assert!(check(&[0xBEFF_0302]).unwrap_err().contains("EXEC not known within")); // s_mov_b32 exec_hi, s2
    }

    /// A lane's own read that picks a descriptor (caf96a3229145fa6 at 0x2de8): the load it is
    /// the offset of lies in the body after it, and the descriptor's dwords are read only as a
    /// buffer load's resource.
    #[test]
    fn a_lanes_own_descriptor_pick() {
        const READ: u32 = 0x7E00_054D; // v_readfirstlane_b32 s0, v77
        const LOAD: [u32; 2] = [0xF408_0004, 0x0000_0000]; // s_load_dwordx4 s[0:3], s[8:9], s0
        const WAIT: u32 = 0xBF8C_C07F; // s_waitcnt lgkmcnt(0)
        const FETCH: [u32; 2] = [0xE030_000C, 0x8000_4D00]; // buffer_load_dword v77, v0, s[0:3], 0 offset:12
        let build = |then: &[u32], wave64: bool| {
            let words: Vec<u32> = [&[READ], &LOAD[..], &[WAIT], then, &[0xBF81_0000]].concat();
            program(&words, wave64)
        };
        let check = |p: &Program, whole: bool| {
            let n = if whole { p.blocks[0].insts.len() } else { 1 };
            let range = Range { c: (0, 0), j: (0, n), blocks: vec![true; p.blocks.len()], waterfall: false };
            own_lane_check(p, &range, &[0])
        };
        for wave64 in [false, true] {
            let fetch = build(&FETCH, wave64);
            assert!(picks_descriptor(&fetch, &fetch.blocks[0].insts[0]));
            assert_eq!(check(&fetch, true), Ok(()), "wave64 {wave64}");
            // (the load outside the body)
            assert!(check(&fetch, false).unwrap_err().contains("descriptor load"));
            // (a dword read as a number: s_mov_b32 s5, s1)
            let number = build(&[0xBE85_0301], wave64);
            assert!(check(&number, true).unwrap_err().contains("other than as a buffer load's resource"));
            // (a dword as a buffer load's offset: buffer_load_dword v77, v0, s[4:7], s0 offset:12)
            let offset = build(&[0xE030_000C, 0x0001_4D00], wave64);
            assert!(check(&offset, true).unwrap_err().contains("other than as a buffer load's resource"));
        }
    }

    /// A loop whose pass count its scalars fix, taken pass by pass: one copy per pass, each
    /// select on the pass's compare made the move of the operand it picks, no back edge.
    #[test]
    fn a_fixed_loop_is_taken_pass_by_pass() {
        let build = |init: u32, step: u32, end: u32| {
            let words = [
                init,        // s_mov_b32 s4, ..
                0xBF06_8004, // s_cmp_eq_u32 s4, 0 (the head, at 4)
                0x8505_807E, // s_cselect_b32 s5, exec_lo, 0
                0xD501_0002, // v_cndmask_b32 v2, v2, v1, s5
                0x0016_0302,
                step,        // s_add_i32 s4, s4, ..
                end,         // s_cmp_eq_u32 s4, ..
                0xBF84_FFF9, // s_cbranch_scc0 to the head
                0xBF81_0000, // s_endpgm
            ];
            let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            crate::ir::build(&code, false, 128).expect("ir::build")
        };
        let entry = |unrolled: &'static [usize]| Entry { hash: 0, unread: &[], own_lanes: &[], unrolled, sites: &[] };
        // s4 from 0 by 1 to 2: two passes, the select picking EXEC in the first and 0 in the second
        let p = build(0xBE84_0380, 0x8104_8104, 0xBF06_8204);
        let passes = loop_passes(&p, 4).expect("a fixed loop");
        assert_eq!(passes.known.len(), 2);
        let (h, i) = unique_inst(&p, 8).expect("the select");
        assert_eq!((passes.known[0].get(&(h, i)), passes.known[1].get(&(h, i))), (Some(&true), Some(&false)));
        let q = unrolled(&entry(&[4]), &p).expect("unrolled").expect("a program");
        let at = |o: usize| -> Vec<&Inst> { q.blocks.iter().flat_map(|b| &b.insts).filter(|i| i.machine.offset == o).collect() };
        let moves = at(8);
        assert_eq!(moves.len(), 2);
        assert!(moves.iter().all(|i| i.name() == "s_mov_b32"));
        assert_eq!(moves.iter().filter(|i| i.read(Reg::S(EXEC)).is_some()).count(), 1);
        assert_eq!(at(12).len(), 2);
        assert!(at(28).is_empty());
        let order = crate::ir::reverse_postorder(&q.blocks);
        let place = |b: usize| order.iter().position(|&x| x == b).expect("reached");
        assert!(q.blocks.iter().enumerate().all(|(b, block)| block.exit.successors().iter().all(|&s| place(s) > place(b))));
        assert_eq!(unrolled(&entry(&[]), &p).expect("nothing to take apart"), None);
        // s4 from s0: no fixed count; s4 from 0 by 2 never 3: no end within the passes taken apart
        assert!(loop_passes(&build(0xBE84_0300, 0x8104_8104, 0xBF06_8204), 4).is_err());
        assert!(loop_passes(&build(0xBE84_0380, 0x8104_8204, 0xBF06_8304), 4).is_err());
        assert!(unrolled(&entry(&[8]), &p).is_err());
    }

    /// Words of a program, built as wave64 or not.
    fn program(words: &[u32], wave64: bool) -> Program {
        let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        crate::ir::build(&code, wave64, 128).expect("ir::build")
    }

    /// The loop over the lanes' values in a wave64 program (`07c93bfb77fecebb` at
    /// 0x2738): the masks are pairs, `s_andn2_wrexec_b64` retries, and the 32-bit retry is no
    /// such loop there.
    #[test]
    fn a_loop_over_the_lanes_values_in_wave64() {
        const RETRY: u32 = 0xBE84_3A04; // s_andn2_wrexec_b64 s[4:5], s[4:5]
        let build = |retry: u32| {
            program(
                &[
                    0xBE80_047E, // s_mov_b64 s[0:1], exec
                    0xBE84_047E, // s_mov_b64 s[4:5], exec
                    0x7E04_0545, // v_readfirstlane_b32 s2, v69
                    0x7DA4_8A02, // v_cmpx_eq_u32 exec, s2, v69
                    0xF40C_0203, // s_load_dwordx8 s[8:15], s[6:7], s2
                    0x0400_0000,
                    0xBF8C_C07F, // s_waitcnt lgkmcnt(0)
                    0xD54E_0046, // v_alignbit_b32 v70, s10, s9, 30
                    0x0278_120A,
                    retry,
                    0xBF89_FFF7, // s_cbranch_execnz to the read
                    0xBEFE_0400, // s_mov_b64 exec, s[0:1]
                    0xBF81_0000, // s_endpgm
                ],
                true,
            )
        };
        let opens = |p: &Program| {
            let (b, i) = unique_inst(p, 8).expect("the read");
            assert_eq!(p.blocks[b].insts[i].name(), "v_readfirstlane_b32");
            lane_loop(p, b, &p.blocks[b].insts[i])
        };
        let p = build(RETRY);
        assert_eq!(p.blocks.iter().flat_map(|b| &b.insts).find(|i| i.machine.offset == 0x24).unwrap().name(), "s_andn2_wrexec_b64");
        assert!(opens(&p));
        // (s_andn2_wrexec_b32 s4, s4: half of the mask)
        assert!(!opens(&build(0xBE84_4704)));
        // Such a read in a wave64 body passes; one that opens no loop does not, nor a body run
        // once per instance.
        let n = p.blocks.len();
        let mut range = Range { c: (0, 0), j: (n - 1, usize::MAX), blocks: vec![true; n], waterfall: false };
        assert!(wave64_body_check(&p, &range, &[], &[]).is_ok());
        let plain = program(&[0x7E04_0545, 0xBF81_0000], true); // v_readfirstlane_b32 s2, v69
        let one = Range { c: (0, 0), j: (0, usize::MAX), blocks: vec![true; plain.blocks.len()], waterfall: false };
        let why = wave64_body_check(&plain, &one, &[], &[]).unwrap_err();
        assert!(why.starts_with("wave64: the first lane's read at 0x0"), "{why}");
        // (one resource tracking proves per lane passes)
        let read = plain.blocks[0].insts[0].writes[0].1;
        assert!(wave64_body_check(&plain, &one, &[read], &[]).is_ok());
        // (nor one the entry makes the lane's own)
        assert!(wave64_body_check(&plain, &one, &[], &[0]).is_ok());
        range.waterfall = true;
        assert!(wave64_body_check(&p, &range, &[], &[]).unwrap_err().contains("once per instance"));
    }

    /// EXEC at X in a wave64 program: X restoring the pair, or the walk carrying E's EXEC in
    /// pairs; not a restore of one half.
    #[test]
    fn exec_at_x_in_wave64() {
        let build = |restore: u32, first_in_x: u32| {
            program(
                &[
                    0xBE94_047E, // s_mov_b64 s[20:21], exec
                    0xBF82_0000, // s_branch to E
                    0xBE80_2402, // E: s_and_saveexec_b64 s[0:1], s[2:3]
                    restore,
                    0xBF82_0000, // s_branch to X
                    first_in_x,  // X
                    0xBF81_0000, // s_endpgm
                ],
                true,
            )
        };
        let kept = |p: &Program| {
            let (e, x) = (block_at(p, 8).expect("E"), block_at(p, 0x14).expect("X"));
            let w: Vec<bool> = (0..p.blocks.len()).map(|b| b == e).collect();
            exec_kept(p, &w, e, x)
        };
        const NOP: u32 = 0xBE85_0380; // s_mov_b32 s5, 0
        // (the walk puts back the pair saveexec saved)
        assert!(kept(&build(0xBEFE_0400, NOP))); // s_mov_b64 exec, s[0:1]
        // (only exec_lo: exec_hi is still the AND's)
        assert!(!kept(&build(0xBEFE_0300, NOP))); // s_mov_b32 exec_lo, s0
        // (a pair that does not hold E's EXEC)
        assert!(!kept(&build(0xBEFE_0402, NOP))); // s_mov_b64 exec, s[2:3]
        // X restoring a pair without reading EXEC (Full's X at 0x4398), whatever the walk did
        assert!(kept(&build(0xBEFE_0402, 0xBEFE_0414))); // s_mov_b64 exec, s[20:21]
        assert!(!kept(&build(0xBEFE_0402, 0xBEFE_0314))); // s_mov_b32 exec_lo, s20
    }

    /// The candidate loop of a substituted site: the loop head holding `Proceed` and the
    /// blocks of its back edges; not what lies before or after it.
    #[test]
    fn candidate_loops_are_the_proceed_loops() {
        let mut p = program(
            &[
                0xBE80_0380, // s_mov_b32 s0, 0
                0x8000_8100, // P: s_add_u32 s0, s0, 1
                0xBF06_8200, // s_cmp_eq_u32 s0, 2
                0xBF85_0002, // s_cbranch_scc1 to the end
                0xBE81_0380, // s_mov_b32 s1, 0
                0xBF82_FFFB, // s_branch to P
                0xBF81_0000, // s_endpgm
            ],
            true,
        );
        let (head, back, end) = (block_at(&p, 4).unwrap(), block_at(&p, 0x10).unwrap(), block_at(&p, 0x18).unwrap());
        let start = block_at(&p, 0).unwrap();
        assert!(candidate_loops(&p).iter().all(|&b| !b), "no Proceed, no candidate loop");
        let proceed = Synthetic { kind: Kind::Proceed, site: 0, spare: 0, fields: 0 };
        p.blocks[head].insts[0].machine = proceed.machine(4);
        let inside = candidate_loops(&p);
        assert!(inside[head] && inside[back]);
        assert!(!inside[end]);
        assert!(!inside[start]);
    }

    #[test]
    fn wave64_groups_are_whole_console_waves() {
        for threads in [1, 32, 64, 128, 256, 1024] {
            assert!(whole_waves(threads).is_ok(), "{threads}");
        }
        for threads in [33, 48, 96, 160] {
            assert!(whole_waves(threads).is_err(), "{threads}");
        }
    }

    #[test]
    fn far_constants_are_d3d_flags() {
        // What the far sun-shadow walks or with their lanes' flags: 0x204.
        assert_eq!(ACCEPT_FIRST_HIT_AND_END_SEARCH | SKIP_PROCEDURAL_PRIMITIVES, 0x204);
        assert_eq!(CULL_NON_OPAQUE, 0x80);
    }

    /// A VOP2 instruction `name` (opcode `op`) `v<dst> = src0 op v<src1>`, src0 a VGPR.
    fn vop2(op: u16, name: &str, dst: u32, src0: u32, src1: u32) -> Inst {
        let word = u32::from(op) << 25 | dst << 17 | src1 << 9 | (256 + src0);
        encoded(vec![word], Encoding::Vop2, op, name, 0x100, false, 256).expect("encodes")
    }

    #[test]
    fn an_add_keeps_unknown_bits_from_the_lowest_up() {
        // (v_add_nc_u32 v25, v27, v25 of 17829ac71aab4e8d at 0x1894: the committed contribution
        // plus the geometry index, then ANDed with 0x3fff)
        let add = vop2(0x25, "v_add_nc_u32", 25, 27, 25);
        let Fields::Valu(v) = &add.fields else { panic!("a VALU instruction") };
        assert_eq!(low_bits(&add, v, Field::Contribution.unknown()), Some(0xff00_0000));
        assert_eq!(low_bits(&add, v, Field::Geometry.unknown()), Some(u32::MAX));
        let sub = vop2(0x26, "v_sub_nc_u32", 25, 27, 25);
        let Fields::Valu(v) = &sub.fields else { panic!("a VALU instruction") };
        assert_eq!(low_bits(&sub, v, 0xff00_0000), Some(0xff00_0000));
        // (a bitwise operation, a float add: not one of them)
        let and = vop2(0x1b, "v_and_b32", 25, 27, 25);
        let Fields::Valu(v) = &and.fields else { panic!("a VALU instruction") };
        assert_eq!(low_bits(&and, v, 0xff00_0000), None);
        let fadd = vop2(0x03, "v_add_f32", 25, 27, 25);
        let Fields::Valu(v) = &fadd.fields else { panic!("a VALU instruction") };
        assert_eq!(low_bits(&fadd, v, 0xff00_0000), None);
    }

    #[test]
    fn scalar_ray_elements_are_ray_inputs() {
        let mut s = site(0x1000, &[], None, &[]);
        s.ray = [36, 24, 30, 32, ray_s(61), 63, ray_s(60)];
        let inputs = s.ray_inputs();
        assert!(inputs.contains(&Reg::S(61)) && inputs.contains(&Reg::S(60)) && inputs.contains(&Reg::V(63)));
        assert!(!inputs.contains(&Reg::V(61)) && !inputs.contains(&Reg::V(60)));
        assert_eq!(ray_reg(36), Reg::V(36));
        assert_eq!(ray_reg(ray_s(106)), Reg::S(106));
    }

    #[test]
    fn a_stack_register_is_an_output_of_a_query_without_a_body() {
        let mut s = site(0x1000, &[], None, &[]);
        s.outputs = &[(20, Meaning::Hit), (8, Meaning::Stack)];
        assert!(meanings_check(&s).is_ok());
        assert!(s.inputs().contains(&Reg::V(8)));
        let mut b = site(0x1000, &[], Some(BODY), &[]);
        b.outputs = &[(20, Meaning::Hit), (8, Meaning::Stack)];
        assert!(meanings_check(&b).is_err());
    }

    /// The four distant-shadow programs: every walk listed, the contact rays (one query each,
    /// their direction partly or wholly in scalars) and the near and far walks with their bodies.
    #[test]
    fn the_distant_shadow_sites() {
        let entry = |hash: u64| table().iter().find(|e| e.hash == hash).expect("the distant shadows' entry");
        let (plain, leak, leak_temporal, temporal) =
            (entry(0xa1b2_0bc4_7e3c_9597), entry(0xe8c9_6235_8d86_2e3f), entry(0xafee_a48b_bb99_13ad), entry(0x1782_9ac7_1aab_4e8d));
        assert_eq!((plain.sites.len(), leak.sites.len(), leak_temporal.sites.len(), temporal.sites.len()), (4, 5, 3, 2));
        for contact in [&leak.sites[0], &leak_temporal.sites[0]] {
            assert!(contact.body.is_none() && contact.opaque_query());
            assert_eq!(contact.flags, ACCEPT_FIRST_HIT_AND_END_SEARCH | CULL_NON_OPAQUE);
            assert_eq!(contact.mask, 0x10);
        }
        assert_eq!(leak.sites[0].ray[4..], [ray_s(46), ray_s(45), ray_s(74)]);
        assert_eq!(leak_temporal.sites[0].ray[4..], [ray_s(61), 63, ray_s(60)]);
        assert!(leak_temporal.sites[0].outputs.contains(&(8, Meaning::Stack)));
        let walks = plain.sites.iter().chain(&leak.sites[1..]).chain(&leak_temporal.sites[1..]).chain(temporal.sites);
        for s in walks {
            assert!(s.body.is_some() && !s.opaque_query() && s.group.is_empty());
            assert_eq!(s.flags, ACCEPT_FIRST_HIT_AND_END_SEARCH | CULL_BACK_FACING_TRIANGLES);
            assert_eq!(s.mask, 0xa0);
            assert!(s.ray.iter().all(|&r| r & RAY_SGPR == 0));
        }
        // (no other entry's ray has a scalar element, nor any other site a stack output)
        let others = table().iter().filter(|e| ![plain.hash, leak.hash, leak_temporal.hash, temporal.hash].contains(&e.hash));
        for s in others.flat_map(|e| e.sites.iter()) {
            assert!(s.ray.iter().all(|&r| r & RAY_SGPR == 0));
            assert!(s.outputs.iter().all(|o| o.1 != Meaning::Stack));
        }
    }

    /// The V-buffer's entry asks for what its walks give: six queries that run their alpha
    /// tests (their bodies) and give matrix and corner fields at X' (sites 4 and 5 through
    /// their groups' loads, listed with sites 1 and 3), the seventh's body run without them.
    #[test]
    fn the_v_buffer_sites_give_matrix_and_corner_fields() {
        let first = table().iter().take_while(|e| e.hash != 0x6d7f_e774_5ab9_c6d8).map(|e| e.sites.len()).sum::<usize>();
        let vbuffer = table().iter().find(|e| e.hash == 0x6d7f_e774_5ab9_c6d8).expect("the V-buffer's entry");
        assert_eq!(vbuffer.sites.len(), 7);
        for s in &vbuffer.sites[..6] {
            assert!(s.body.is_some() && !s.opaque_query() && s.extended_fields());
            assert_eq!(s.flags, CULL_BACK_FACING_TRIANGLES);
            assert_eq!(s.mask, mask_s(52));
            assert_eq!(s.committed_field_count(), EXTENDED_FIELD_REGS);
            // (no body is run once per instance: the 64-bit form)
            assert!(s.bottom.is_none() && s.body.as_ref().is_some_and(|b| b.scalars.is_empty()));
            assert!(meanings_check(s).is_ok());
        }
        assert!(vbuffer.sites[4].loads.is_empty() && vbuffer.sites[5].loads.is_empty());
        let x = Synthetic { kind: Kind::Committed, site: first as u32 + 4, spare: 82, fields: 88 };
        assert_eq!(x.committed_fields().len(), usize::from(EXTENDED_FIELD_REGS));
        assert!(has_body(first + 4) && has_bodies(0x6d7f_e774_5ab9_c6d8));
        let last = &vbuffer.sites[6];
        assert!(last.body.is_some() && !last.opaque_query() && !last.extended_fields());
        assert_eq!(last.committed_field_count(), FIELD_REGS);
        for (a, b) in [(1, 4), (3, 5)] {
            assert_eq!(vbuffer.sites[a].group, &[b]);
            assert_eq!(vbuffer.sites[b].group, &[a]);
        }
        // (the shared spares, a block of 26 for each of sites 0 and 2 and the two groups,
        // none for site 6, which lists no committed loads)
        let (fields, n) = spares_of(vbuffer.sites, 100).unwrap();
        assert_eq!(n, SHARED_SPARES + 4 * EXTENDED_FIELD_REGS);
        assert_eq!((fields[1], fields[3]), (fields[4], fields[5]));
        assert_eq!(fields[6], 100 + CANDIDATE_FIELDS);
        // (no other entry's site asks for them but the ray-binning V-buffer's, 6d7f's sites 1,
        // 3 and 6 without the far structure: `the_ray_binning_v_buffer_sites_are_6d7f_s`; the
        // 32-bit V-buffers': `the_32_bit_v_buffer_sites`; and the deferred gathers' lone queries
        // without a body, wave32 and wave64:
        // `a_query_without_a_body_lists_field_loads_only_with_extended_fields`; the distant LOD
        // light's four lone queries, which give the instance; the closest-depth rays' lone query,
        // which gives the hit kind)
        const EXTENDED: [u64; 12] = [
            0x6d7f_e774_5ab9_c6d8,
            0x41d9_4341_5588_0e8a,
            0x0fa0_a1fc_b90a_8d21,
            0x08e5_0a38_1bf0_a55d,
            0x381e_f164_94cc_782d,
            0x8e5d_070d_8d47_93ea,
            0x645f_9200_02a6_a43f,
            0x47c4_6db3_87f3_0d7e,
            0xc446_97c4_f620_d86e,
            0xbe1e_7049_f0bd_75d0,
            0xb0f7_1128_0e29_8008,
            0x0273_7aba_304c_298a,
        ];
        let others = table().iter().filter(|e| !EXTENDED.contains(&e.hash)).flat_map(|e| e.sites.iter());
        assert!(others.clone().all(|s| !s.extended_fields() && (s.body.is_none() || !s.opaque_query())));
        assert!(others.clone().all(|s| s.mask & MASK_SGPR == 0));
        assert_eq!(Field::ObjectToWorld(0).slot(), Some(5));
        assert_eq!(Field::ObjectToWorld(11).slot(), Some(16));
        assert_eq!(Field::TriangleVertex(0).slot(), Some(17));
        assert_eq!(Field::TriangleVertex(8).slot(), Some(25));
        assert_eq!(Field::TriangleOrder.slot(), None);
        assert_eq!(Field::TriangleOrder.constant(), 0x09);
        assert_eq!(Field::Scale.constant(), 0);
        let q = Synthetic { kind: Kind::Query, site: first as u32, spare: 82, fields: 88 };
        assert_eq!(q.committed_fields().len(), usize::from(EXTENDED_FIELD_REGS));
        assert_eq!(q.committed_fields().last(), Some(&Reg::V(113)));
        let q = Synthetic { kind: Kind::Query, site: first as u32 + 6, spare: 82, fields: 88 };
        assert_eq!(q.committed_fields().len(), usize::from(FIELD_REGS));
    }

    /// The screen probes without a far structure ask for what f22a's matching walks do: its
    /// site 2 (a record-tested body, committed instance and triangle fields after X) as site 0,
    /// its sites 4 and 5 (every triangle non-opaque, a back face commits) as sites 1 and 2.
    #[test]
    fn the_screen_probe_sites_are_f22a_without_its_far_structure() {
        let entry = |hash: u64| table().iter().find(|e| e.hash == hash).expect("the screen probes' entry");
        let (probes, far) = (entry(0x9ac4_b1d1_24bf_5473), entry(0xf22a_76fc_b967_ee59));
        assert_eq!(probes.sites.len(), 3);
        for (s, f) in probes.sites.iter().zip([&far.sites[1], &far.sites[3], &far.sites[4]]) {
            assert!(s.body.is_some() && !s.opaque_query() && s.group.is_empty() && s.bottom.is_none());
            assert_eq!((s.flags, s.lane_flags, s.mask), (f.flags, f.lane_flags, f.mask));
            assert!(matches!(s.tmin, Tmin::Const(t) if t == 0.0));
            let meanings = |s: &Site| s.outputs.iter().map(|o| o.1).collect::<Vec<_>>();
            assert_eq!(meanings(s), meanings(f));
            let fields = |l: &[(usize, Field)]| l.iter().map(|l| l.1).collect::<Vec<_>>();
            assert_eq!(fields(s.loads), fields(f.loads));
            let (b, fb) = (s.body.as_ref().unwrap(), f.body.as_ref().unwrap());
            assert_eq!(b.commit, fb.commit);
            let kinds = |c: &[(u8, Meaning)]| c.iter().map(|c| c.1).collect::<Vec<_>>();
            assert_eq!(kinds(b.candidates), kinds(fb.candidates));
            assert_eq!(fields(b.loads), fields(fb.loads));
            assert!(b.scalars.is_empty());
            assert!(meanings_check(s).is_ok());
        }
        assert_eq!(probes.sites[0].flags, CULL_BACK_FACING_TRIANGLES);
        assert_eq!(probes.sites[0].mask, 0xda);
        assert_eq!(probes.sites[0].body.as_ref().unwrap().commit, Commit::Eq(u32::MAX));
        for s in &probes.sites[1..] {
            assert_eq!((s.flags, s.mask), (FORCE_NON_OPAQUE, 0xff));
            assert_eq!(s.body.as_ref().unwrap().commit, Commit::Ne(0xfe));
            assert!(s.loads.is_empty());
        }
        // (sites 1 and 2 trace one view, loaded once before site 1; site 0 another)
        assert_eq!(probes.sites[1].view, probes.sites[2].view);
        assert_ne!(probes.sites[0].view, probes.sites[1].view);
        // (the shared spares and one committed block, for site 0's loads)
        let (_, n) = spares_of(probes.sites, 100).unwrap();
        assert_eq!(n, SHARED_SPARES + FIELD_REGS);
        assert!(has_bodies(0x9ac4_b1d1_24bf_5473));
    }

    /// The wave64 screen probes are the wave32 ones in other registers: f76a's sites are 9ac4's
    /// and d5f6's are f22a's (their flags, masks, t min, meanings, fields, commits and groups,
    /// and which of them trace one view), and each Shared program, whose code differs from its
    /// Mixed twin's only in the two salt words at 0x0 and 0xc, has its twin's sites.
    #[test]
    fn the_wave64_screen_probe_sites_are_9ac4_s_and_f22a_s() {
        let entry = |hash: u64| table().iter().find(|e| e.hash == hash).expect("a screen probes' entry");
        let shape = |e: &Entry| {
            let fields = |l: &[(usize, Field)]| l.iter().map(|l| l.1).collect::<Vec<_>>();
            let kinds = |c: &[(u8, Meaning)]| c.iter().map(|c| c.1).collect::<Vec<_>>();
            let sites: Vec<String> = e
                .sites
                .iter()
                .map(|s| {
                    let b = s.body.as_ref().expect("a body");
                    let body = (b.commit, kinds(b.candidates), fields(b.loads), b.scalars.len());
                    let site = (s.flags, s.lane_flags, s.mask, s.tmin, s.bottom, s.group);
                    format!("{site:?} {:?} {:?} {body:?}", kinds(s.outputs), fields(s.loads))
                })
                .collect();
            let one_view = |s: &Site| e.sites.iter().map(|t| s.view == t.view).collect::<Vec<_>>();
            let views: Vec<Vec<bool>> = e.sites.iter().map(one_view).collect();
            (sites, views, e.unread)
        };
        assert_eq!(shape(entry(0xf76a_be01_1ea6_78b3)), shape(entry(0x9ac4_b1d1_24bf_5473)));
        assert_eq!(shape(entry(0xd5f6_125b_5272_3fc9)), shape(entry(0xf22a_76fc_b967_ee59)));
        let twins = [(0x0f93_82de_7390_1605, 0xf76a_be01_1ea6_78b3), (0xca91_c139_2fd0_98a4, 0xd5f6_125b_5272_3fc9)];
        for (twin, of) in twins {
            let (a, b) = (entry(twin), entry(of));
            assert_eq!(format!("{:?}", a.sites), format!("{:?}", b.sites));
            assert_eq!(a.unread, b.unread);
        }
    }

    /// The ray-binning V-buffer's entry is 6d7f's sites 1, 3 and 6 (their walks in other
    /// registers, without the far structure): two alpha-tested queries on the two paths of s6,
    /// a group whose loads (after each X and at their join) are listed with site 0, and the
    /// third view's query, whose body keeps the nearest front face.
    #[test]
    fn the_ray_binning_v_buffer_sites_are_6d7f_s() {
        let first = table().iter().take_while(|e| e.hash != 0x41d9_4341_5588_0e8a).map(|e| e.sites.len()).sum::<usize>();
        let binning = table().iter().find(|e| e.hash == 0x41d9_4341_5588_0e8a).expect("the ray-binning V-buffer's entry");
        let vbuffer = table().iter().find(|e| e.hash == 0x6d7f_e774_5ab9_c6d8).expect("the V-buffer's entry");
        assert_eq!(binning.sites.len(), 3);
        let fields = |l: &[(usize, Field)]| l.iter().map(|l| l.1).collect::<Vec<_>>();
        let meanings = |l: &[(u8, Meaning)]| l.iter().map(|l| l.1).collect::<Vec<_>>();
        for (k, of) in [(0, 1), (1, 3), (2, 6)] {
            let (s, v) = (&binning.sites[k], &vbuffer.sites[of]);
            assert!(meanings_check(s).is_ok());
            assert!(s.bottom.is_none() && !s.opaque_query());
            assert!(s.flags == v.flags && matches!(s.tmin, Tmin::Const(t) if t == 0.0));
            assert_eq!(meanings(s.outputs), meanings(v.outputs));
            let (b, w) = (s.body.as_ref().unwrap(), v.body.as_ref().unwrap());
            assert_eq!((b.commit, meanings(b.candidates), fields(b.loads)), (w.commit, meanings(w.candidates), fields(w.loads)));
            assert!(b.scalars.is_empty());
        }
        let (a, b) = (&binning.sites[0], &binning.sites[1]);
        assert!(a.mask == mask_s(40) && b.mask == mask_s(40) && binning.sites[2].mask == 0xff);
        assert_eq!((a.group, b.group), (&[1][..], &[0][..]));
        assert!(b.loads.is_empty() && a.extended_fields() && b.extended_fields());
        // (each walk's loads after its X, then the join's base and primitive: 6d7f's site 1's)
        assert_eq!(a.loads.len(), 32);
        let after = fields(&a.loads[..15]);
        assert_eq!(after, fields(&a.loads[15..30]));
        assert_eq!([after, fields(&a.loads[30..])].concat(), fields(vbuffer.sites[1].loads));
        assert_eq!((a.loads[6], a.loads[7]), ((0x1f34, Field::Scale), (0x1f3c, Field::TriangleOrder)));
        // (one block of 26 for the group; the third writes into the shared candidate fields)
        let last = &binning.sites[2];
        assert!(!last.extended_fields() && last.committed_field_count() == FIELD_REGS);
        let (spares, n) = spares_of(binning.sites, 100).unwrap();
        assert_eq!(n, SHARED_SPARES + EXTENDED_FIELD_REGS);
        assert_eq!((spares[0], spares[1], spares[2]), (100 + SHARED_SPARES, 100 + SHARED_SPARES, 100 + CANDIDATE_FIELDS));
        // (two structure views: table +0x80 for the group, +0xe0 for the third)
        let views: Vec<_> = (0..3).map(|k| view_slot((first + k) as u32)).collect();
        assert_eq!(views, [Some(0), Some(0), Some(1)]);
        assert!((0..3).all(|k| has_body(first + k)));
        assert_eq!(counter_site(first + 2), Some((0x41d9_4341_5588_0e8a, 2, 3, 0x4d20)));
    }
}
