//! Folded mesh read motion. Adapted from larp-more-better v0.6.1
//! (mesh_fold_v2.rs and pressure.rs, GPL-3.0-or-later).

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Bin, Const, Module, Op, Term, Tree, Ty, TypeDef, V, for_each_operand, pred, successors,
};

const HALF_REG: usize = 2;
const MAX_UNIFORM_SCALARS: usize = 24;
type Hoist = Vec<(usize, u32)>;

/// Weight in half-registers. Charge the entire aggregate, including status.
fn weight(m: &Module, ty: Ty) -> usize {
    match &m.types[ty.0 as usize] {
        TypeDef::Void | TypeDef::Func(..) => 0,
        TypeDef::Int(1..=16) => 1,
        TypeDef::Double | TypeDef::Int(33..) | TypeDef::Ptr(..) => 4,
        TypeDef::Float | TypeDef::Int(..) => HALF_REG,
        TypeDef::Struct(Some(name), _) if name == "dx.types.Handle" => HALF_REG,
        TypeDef::Struct(_, fields) => fields.iter().map(|&t| weight(m, t)).sum(),
        TypeDef::Array(n, t) | TypeDef::Vector(n, t) => *n as usize * weight(m, *t),
    }
}

/// Check that every path from the header reaches the latch within this
/// iteration. Reverse postorder is topological once the latch edge is cut.
/// A bypass, nested cycle or return fails closed, including infinite paths.
fn reaches_latch(m: &Module, tree: &Tree, header: usize, latch: usize) -> bool {
    let mut must = vec![false; m.blocks.len()];
    must[latch] = true;
    for &b in tree.order.iter().rev() {
        if b == latch {
            continue;
        }
        let succ = successors(m.blocks[b].term);
        must[b] = !succ.is_empty() && succ.iter().all(|&s| must[s]);
        if b == header {
            break;
        }
    }
    must[header]
}

impl Module {
    pub(in crate::emit::bitcode) fn mesh_readonly_handle(&self, h: V) -> bool {
        let Some([_, _, V::Const(props)]) = self.call_args(h, "dx.op.annotateHandle") else {
            return false;
        };
        let Const::Aggregate(fields) = &self.consts[*props as usize].1 else {
            return false;
        };
        // No UAV, rasterizer-ordered or globally coherent views.
        fields.first().is_some_and(
            |&word| matches!(self.int_k(V::Const(word)), Some((32, flags)) if flags & 0x7000 == 0),
        )
    }

    /// Group uniformity, stricter than wave uniformity. A phi of two
    /// constants can still select a different count on each virtual slice.
    pub(in crate::emit::bitcode) fn mesh_uniform_values(&self, order: &[usize]) -> Vec<bool> {
        let ff = self.fixed_funcs();
        let mut uniform = vec![false; self.insts.len()];
        let mut uniform_control = true;
        for &b in order {
            let block = &self.blocks[b];
            if uniform_control {
                for &id in &block.phis {
                    if let Op::Phi(incoming) = &self.insts[id as usize].op {
                        uniform[id as usize] = !incoming.is_empty()
                            && incoming
                                .iter()
                                .all(|&(v, _)| self.uniform_value(v, &uniform));
                    }
                }
            }
            for &id in &block.body {
                uniform[id as usize] = match &self.insts[id as usize].op {
                    Op::Call(_, args) if self.dx_code(id) == Some(118) => {
                        args.len() == 2 && self.uniform_value(args[1], &uniform)
                    }
                    _ => self.uniform_inst(id, &uniform, true, &ff),
                };
            }
            if let Some(Term::CondBr(cond, ..)) = block.term {
                uniform_control &= self.uniform_value(cond, &uniform);
            }
        }
        uniform
    }

    /// Once the latch post-dominates the header, the strict dominators of
    /// the latch below the header are precisely the blocks every slice runs.
    /// This avoids building a second whole-function post-dominator tree.
    fn always_run_blocks(&self, tree: &Tree, header: usize, latch: usize) -> Option<Vec<usize>> {
        if !Self::dominates(&tree.idom, header, latch) || !reaches_latch(self, tree, header, latch)
        {
            return None;
        }
        let mut chain = Vec::new();
        let mut b = tree.idom[latch];
        while b != header {
            chain.push(b);
            b = tree.idom[b];
        }
        chain.reverse();
        Some(chain)
    }

    fn steady_read_hoists(&self, tree: &Tree, preheader: usize, chain: &[usize]) -> Vec<Hoist> {
        let uniform = self.mesh_uniform_values(&tree.order);
        let mut steady = BTreeSet::new();
        for &b in &tree.order {
            if Self::dominates(&tree.idom, b, preheader) {
                let block = &self.blocks[b];
                steady.extend(
                    block
                        .phis
                        .iter()
                        .chain(&block.body)
                        .copied()
                        .filter(|&i| uniform[i as usize]),
                );
            }
        }
        let mut arithmetic = BTreeMap::new();
        let mut hoists = Vec::new();
        let mut rank = 0;
        for &b in chain {
            for &id in &self.blocks[b].body {
                if !uniform[id as usize] {
                    continue;
                }
                let op = &self.insts[id as usize].op;
                let mut available = true;
                for_each_operand(op, |v| {
                    if let V::Inst(d) = v {
                        available &= steady.contains(&d) || arithmetic.contains_key(&d);
                    }
                });
                if !available {
                    continue;
                }
                rank += 1;
                if !matches!(self.dx_code(id), Some(59 | 68 | 118 | 139 | 216..=218)) {
                    arithmetic.insert(id, (rank, b));
                    continue;
                }

                // Pull just the address/sizing work needed for this read.
                // Removing on discovery handles diamonds without recursion.
                let mut work = vec![id];
                let mut needed = Vec::new();
                while let Some(i) = work.pop() {
                    for_each_operand(&self.insts[i as usize].op, |v| {
                        if let V::Inst(d) = v
                            && let Some((r, block)) = arithmetic.remove(&d)
                        {
                            needed.push((r, block, d));
                            work.push(d);
                        }
                    });
                }
                needed.sort_unstable();
                let mut group: Hoist = needed.into_iter().map(|(_, b, i)| (b, i)).collect();
                group.push((b, id));
                steady.extend(group.iter().map(|&(_, i)| i));
                hoists.push(group);
            }
        }
        hoists
    }

    /// Fit a dependency-closed prefix in the uniform budget. Charge each
    /// result and any address arithmetic also used outside that group.
    fn hoist_fitting_mesh_reads(&mut self, preheader: usize, groups: Vec<Hoist>) -> usize {
        if groups.is_empty() {
            return 0;
        }
        let mut uses = self.instruction_uses();
        let mut budget = MAX_UNIFORM_SCALARS * HALF_REG;
        let mut moved = 0;
        let mut taken = BTreeSet::new();
        let mut sources = BTreeSet::new();
        for group in groups {
            for &(_, id) in &group {
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(i) = v {
                        uses[i as usize] -= 1;
                    }
                });
            }
            let cost: usize = group
                .iter()
                .enumerate()
                .filter(|&(n, &(_, i))| n + 1 == group.len() || uses[i as usize] > 0)
                .map(|(_, &(_, id))| weight(self, self.insts[id as usize].ty))
                .sum();
            if cost > budget {
                break;
            }
            budget -= cost;
            for (b, id) in group {
                taken.insert(id);
                sources.insert(b);
                self.blocks[preheader].body.push(id);
            }
            moved += 1;
        }
        for b in sources {
            self.blocks[b].body.retain(|id| !taken.contains(id));
        }
        moved
    }

    /// Check the induction variable and edges so a coincidental back edge
    /// in a different program cannot enable read motion.
    fn folded_mesh_loop(&self, tree: &Tree, header: usize) -> Option<(usize, usize)> {
        let [phi] = *self.blocks[header].phis.as_slice() else {
            return None;
        };
        let Op::Phi(inc) = &self.insts[phi as usize].op else {
            return None;
        };
        let &[(zero, pre), (next, latch)] = inc.as_slice() else {
            return None;
        };
        if pre == latch || header == latch || pre == header
            || tree.preds[header].len() != 2
            || !tree.preds[header].contains(&pre)
            || !tree.preds[header].contains(&latch)
            || self.int_k(zero) != Some((32, 0))
            || !matches!(self.blocks[pre].term, Some(Term::Br(h)) if h == header)
            // A successful hoist appends the accepted prefix after the
            // physical lane read. A second invocation must not reset its budget.
            || self.blocks[pre].body.last().and_then(|&i| self.dx_code(i)) != Some(96)
            || !self.blocks[pre]
                .body
                .iter()
                .any(|&i| self.dx_code(i) == Some(168))
            || !matches!(self.op_of(next), Some(&Op::Bin(Bin::Add, V::Inst(i), one))
                if i == phi && self.int_k(one) == Some((32, 1)))
        {
            return None;
        }
        let Some(Term::CondBr(c, back, exit)) = self.blocks[latch].term else {
            return None;
        };
        let &Op::Cmp(pred::IULT, n, limit) = self.op_of(c)? else {
            return None;
        };
        (back == header
            && n == next
            && matches!(self.int_k(limit), Some((32, 2..=4)))
            && matches!(self.blocks[exit].term, Some(Term::Ret)))
        .then_some((pre, latch))
    }

    fn hoist_mesh_loop(&mut self, tree: &Tree, pre: usize, header: usize, latch: usize) -> usize {
        let Some(chain) = self.always_run_blocks(tree, header, latch) else {
            return 0;
        };
        // Standalone callers may run after another optimizer. Recheck that
        // no writes or synchronization can change memory across iterations.
        for &b in &tree.order {
            for &i in &self.blocks[b].body {
                match &self.insts[i as usize].op {
                    Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => return 0,
                    Op::Call(_, _)
                        if !matches!(self.dx_code(i), Some(96 | 118 | 168 | 169 | 171 | 172))
                            && !self.mesh_local_call(i) =>
                    {
                        return 0;
                    }
                    _ => {}
                }
            }
        }
        let groups = self.steady_read_hoists(tree, pre, &chain);
        self.hoist_fitting_mesh_reads(pre, groups)
    }

    pub(crate) fn hoist_folded_mesh_reads_at(
        &mut self,
        pre: usize,
        header: usize,
        latch: usize,
    ) -> usize {
        if header >= self.blocks.len() || !super::super::mesh_fold::enabled() {
            return 0;
        }
        let tree = self.dominator_tree();
        if self.folded_mesh_loop(&tree, header) != Some((pre, latch)) {
            return 0;
        }
        self.hoist_mesh_loop(&tree, pre, header, latch)
    }

    #[allow(dead_code)]
    pub(crate) fn hoist_folded_mesh_reads(&mut self) -> usize {
        if self.blocks.is_empty() || !super::super::mesh_fold::enabled() {
            return 0;
        }
        let tree = self.dominator_tree();
        for &header in &tree.order {
            if let Some((pre, latch)) = self.folded_mesh_loop(&tree, header) {
                return self.hoist_mesh_loop(&tree, pre, header, latch);
            }
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use crate::emit::bitcode::{Attr, Bin, Term, V, pred};
    use crate::emit::container::SigElement;
    use crate::emit::shader::{Mesh, SLOT_SHIFTS, Shader};

    struct Folded {
        s: Shader,
        shared: u32,
        guarded: u32,
        per_lane: u32,
        lane_read: u32,
    }

    fn row_read(s: &mut Shader, b: usize, at: V) -> V {
        let handle = s.root_srv_handle(SLOT_SHIFTS);
        let (none, mask, align) = (s.m.undef(s.t.i32), s.m.i8(1), s.m.i32(4));
        let ty = s.t.res_ret;
        s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            ty,
            139,
            &[handle, at, none, mask, align],
        )
    }

    fn inst_of(v: V) -> u32 {
        match v {
            V::Inst(i) => i,
            _ => panic!("not an instruction"),
        }
    }

    fn mesh_shell() -> Shader {
        let mut s = Shader::new(false);
        s.threads = Some([128, 1, 1]);
        s.mesh = Some(Mesh {
            max_vertices: 128,
            max_primitives: 128,
            topology: 2,
        });
        s.outputs.push(SigElement {
            name: "SV_Position".into(),
            index: 0,
            kind: 3,
            comp: 9,
            interp: 0,
            row: Some(0),
            col: 0,
            cols: 4,
            usage: 0xF,
            half: false,
        });
        s
    }

    fn early_out_mesh() -> (Shader, u32) {
        let mut s = mesh_shell();
        let b = s.entry;
        let (void, i32t) = (s.t.void, s.t.i32);
        let tid = s.op(
            b,
            "flattenedThreadIdInGroup.i32",
            Attr::ReadNone,
            i32t,
            96,
            &[],
        );
        let count = s.m.i32(128);
        s.op(
            b,
            "setMeshOutputCounts",
            Attr::NoUnwind,
            void,
            168,
            &[count, count],
        );
        let limit = s.m.i32(100);
        let inside = s.m.cmp(b, pred::IULT, tid, limit);
        let cont = s.m.new_block();
        let done = s.m.new_block();
        s.m.terminate(b, Term::CondBr(inside, cont, done));
        s.m.terminate(done, Term::Ret);
        let sixteen = s.m.i32(16);
        let four = s.m.i32(4);
        let offset = s.m.bin(cont, Bin::Shl, sixteen, four);
        let shared = row_read(&mut s, cont, offset);
        let _ = s.m.extract(cont, shared, 0);
        let z = s.m.i32(0);
        s.op(
            cont,
            "emitIndices",
            Attr::NoUnwind,
            void,
            169,
            &[tid, z, z, z],
        );
        s.m.terminate(cont, Term::Ret);
        (s, inst_of(shared))
    }

    fn folded_mesh() -> Folded {
        let mut s = mesh_shell();
        let b = s.entry;
        let (void, i32t) = (s.t.void, s.t.i32);
        let tid = s.op(
            b,
            "flattenedThreadIdInGroup.i32",
            Attr::ReadNone,
            i32t,
            96,
            &[],
        );
        let count = s.m.i32(128);
        s.op(
            b,
            "setMeshOutputCounts",
            Attr::NoUnwind,
            void,
            168,
            &[count, count],
        );
        let five = s.m.i32(5);
        let near = s.m.cmp(b, pred::IULT, tid, five);
        let side = s.m.new_block();
        let join = s.m.new_block();
        s.m.terminate(b, Term::CondBr(near, side, join));
        let at_side = s.m.i32(32);
        let guarded = row_read(&mut s, side, at_side);
        s.m.terminate(side, Term::Br(join));
        let sixteen = s.m.i32(16);
        let four = s.m.i32(4);
        let offset = s.m.bin(join, Bin::Shl, sixteen, four);
        let shared = row_read(&mut s, join, offset);
        let per_lane = row_read(&mut s, join, tid);
        let k = s.m.i32(7);
        let lane_read = s.op(
            join,
            "waveReadLaneFirst.i32",
            Attr::NoUnwind,
            i32t,
            118,
            &[k],
        );
        let z = s.m.i32(0);
        let x = s.m.extract(join, shared, 0);
        let y = s.m.extract(join, per_lane, 0);
        let _ = s.m.extract(side, guarded, 0);
        let _ = s.m.bin(join, Bin::Add, x, y);
        s.op(
            join,
            "emitIndices",
            Attr::NoUnwind,
            void,
            169,
            &[tid, z, z, z],
        );
        s.m.terminate(join, Term::Ret);
        Folded {
            s,
            shared: inst_of(shared),
            guarded: inst_of(guarded),
            per_lane: inst_of(per_lane),
            lane_read: inst_of(lane_read),
        }
    }

    fn in_entry(s: &Shader, i: u32) -> bool {
        s.m.blocks[0].body.contains(&i)
    }

    #[test]
    fn only_guaranteed_slice_independent_reads_move() {
        let mut data = folded_mesh();
        let s = &mut data.s;
        assert_eq!(s.m.hoist_folded_mesh_reads(), 0);
        assert!(s.m.fold_mesh_wave32(4, s.t.i32));
        for i in [data.shared, data.guarded, data.per_lane, data.lane_read] {
            assert!(!in_entry(s, i));
        }
        assert!(s.m.hoist_folded_mesh_reads() >= 2);
        assert!(in_entry(s, data.shared));
        assert!(in_entry(s, data.lane_read));
        assert!(!in_entry(s, data.guarded));
        assert!(!in_entry(s, data.per_lane));
        assert_eq!(s.m.hoist_folded_mesh_reads(), 0);
        s.threads = Some([32, 1, 1]);
        assert!(!data.s.finish().is_empty());
    }

    #[test]
    fn early_return_keeps_a_constant_address_guarded() {
        let (mut s, read) = early_out_mesh();
        assert!(s.m.run_mesh_fold_passes(4, s.t.i32));
        assert!(!in_entry(&s, read));
    }

    #[test]
    fn budget_preserves_a_prefix_and_the_address_clamps() {
        let mut s = mesh_shell();
        let tid = s.op(
            0,
            "flattenedThreadIdInGroup.i32",
            Attr::ReadNone,
            s.t.i32,
            96,
            &[],
        );
        let count = s.m.i32(128);
        s.op(
            0,
            "setMeshOutputCounts",
            Attr::NoUnwind,
            s.t.void,
            168,
            &[count, count],
        );
        let mut reads = Vec::new();
        let body = s.m.new_block();
        s.m.terminate(0, Term::Br(body));
        for i in 0..12 {
            let at = s.m.i32(4 * i);
            reads.push(inst_of(row_read(&mut s, body, at)));
        }
        let z = s.m.i32(0);
        s.op(
            0,
            "emitIndices",
            Attr::NoUnwind,
            s.t.void,
            169,
            &[tid, z, z, z],
        );
        s.m.terminate(body, Term::Ret);
        let (pre, header, latch) = s.m.fold_mesh_wave32_ex(4, s.t.i32).unwrap();
        assert_eq!(s.m.hoist_folded_mesh_reads_at(pre, latch, header), 0);
        assert_eq!(s.m.hoist_folded_mesh_reads_at(pre, header, usize::MAX), 0);
        let moved = s.m.hoist_folded_mesh_reads_at(pre, header, latch);
        let n = reads.iter().take_while(|&&i| in_entry(&s, i)).count();
        assert_eq!(moved, n);
        assert_eq!(s.m.hoist_folded_mesh_reads(), 0);
        assert!(n > 0 && n < reads.len());
        for (index, id) in reads.into_iter().enumerate() {
            assert_eq!(in_entry(&s, id), index < n);
            let super::Op::Call(_, args) = &s.m.insts[id as usize].op else {
                panic!()
            };
            let clamp = inst_of(args[2]);
            assert_eq!(s.m.dx_code(clamp), Some(40));
            assert_eq!(in_entry(&s, clamp), index < n);
        }
    }

    #[test]
    fn intervening_barrier_invalidates_standalone_hoisting() {
        let mut data = folded_mesh();
        let s = &mut data.s;
        let (_, header, _) = s.m.fold_mesh_wave32_ex(4, s.t.i32).unwrap();
        let mode = s.m.i32(9);
        s.op(header, "barrier", Attr::NoDuplicate, s.t.void, 80, &[mode]);
        assert_eq!(s.m.hoist_folded_mesh_reads(), 0);
        assert!(!in_entry(s, data.shared));
    }
}
