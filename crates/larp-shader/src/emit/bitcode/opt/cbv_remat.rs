//! Adapted from larp-more-better v0.6.1 (GPL-3.0-or-later) for Tequila DXIL.
//! Rematerialize constant-address host CBV reads across high-pressure regions.
//! Only the zero-ALU class is eligible. Guest CBVs and computed rows stay put.
use super::pressure::{HALF_REG, Pressure, binding_space, dominates};
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const CLIFF_THRESHOLD: usize = 120 * HALF_REG;

fn host_load(m: &Module, id: u32) -> Option<u32> {
    let Op::Call(f, args) = &m.insts[id as usize].op else {
        return None;
    };
    let [opcode, V::Inst(h), row] = *args.as_slice() else {
        return None;
    };
    let func = &m.funcs[*f as usize];
    if !func.name.starts_with("dx.op.cbufferLoadLegacy.")
        || func.attr != Some(Attr::ReadOnly)
        || m.int_k(opcode) != Some((32, 59))
        || !matches!(m.int_k(row), Some((32, _)))
        || !matches!(binding_space(m, V::Inst(h)), Some(USER_DATA_SPACE | 3))
    {
        return None;
    }
    Some(h)
}

/// Returns `true` if `use_b` can reach itself again along CFG edges without
/// revisiting `def_b` (blocks both deeper natural loops and irreducible cycles).
fn can_revisit_without(m: &Module, use_b: usize, def_b: usize) -> bool {
    let n = m.blocks.len();
    let mut seen = vec![false; n];
    let mut stack = Vec::new();
    for &s in successors(m.blocks[use_b].term).iter() {
        if s == use_b {
            return true;
        }
        if s != def_b && !seen[s] {
            seen[s] = true;
            stack.push(s);
        }
    }
    while let Some(cur) = stack.pop() {
        for &s in successors(m.blocks[cur].term).iter() {
            if s == use_b {
                return true;
            }
            if s != def_b && !seen[s] {
                seen[s] = true;
                stack.push(s);
            }
        }
    }
    false
}

#[derive(Default)]
struct Batch {
    first: usize,
    extracts: BTreeSet<u32>,
}

impl Module {
    #[allow(dead_code)]
    pub(crate) fn pass_w32_cbv_remat(&mut self) -> bool {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*ENABLED.get_or_init(|| crate::emit::lower::env_switch_on("LARP_W32_CBV_REMAT"))
            || !crate::emit::host_uses_wave32()
            || self.blocks.len() < 2
            || self.insts.len() < 2
            || !self
                .funcs
                .iter()
                .any(|f| f.name.starts_with("dx.op.cbufferLoadLegacy."))
        {
            return false;
        }
        let Some(p) = Pressure::new(self) else {
            return false;
        };
        if p.peak < CLIFF_THRESHOLD {
            return false;
        }

        let mut position = vec![0; self.insts.len()];
        for &b in &p.tree.order {
            for (at, &i) in self.blocks[b].body.iter().enumerate() {
                position[i as usize] = at;
            }
        }
        let mut revisits = BTreeMap::new();
        let mut plans = BTreeMap::<usize, BTreeMap<u32, Batch>>::new();
        for (id, uses) in p.uses.iter().enumerate() {
            let Op::Extract(V::Inst(load), _) = self.insts[id].op else {
                continue;
            };
            let def = p.defs[id];
            if def == usize::MAX || uses.is_empty() || uses.iter().any(|u| u.instruction.is_none())
            {
                continue; // Never keep a copy alive for an unmodified PHI edge.
            }
            let Some(handle) = host_load(self, load) else {
                continue;
            };
            let origin = p.defs[load as usize];
            let h = p.defs[handle as usize];
            if origin == usize::MAX || h == usize::MAX {
                continue;
            }
            // Require an actual overlap, rather than a peak elsewhere in the same block.
            let hot = p.spans[id].iter().any(|(b, r)| {
                p.peaks[*b] >= CLIFF_THRESHOLD
                    && p.points[*b][r.clone()]
                        .iter()
                        .any(|&x| x >= CLIFF_THRESHOLD)
            });
            if !hot {
                continue;
            }
            for u in uses {
                let b = u.block;
                if b == def
                    || b == origin
                    || !dominates(&p.tree.idom, origin, b)
                    || !dominates(&p.tree.idom, h, b)
                    || (h != 0 && !p.live_in[b].contains(&handle))
                    || *revisits
                        .entry((b, origin))
                        .or_insert_with(|| can_revisit_without(self, b, origin))
                {
                    continue;
                }
                let pos = position[u.instruction.unwrap() as usize];
                let batch = plans
                    .entry(b)
                    .or_default()
                    .entry(load)
                    .or_insert_with(|| Batch {
                        first: pos,
                        ..Batch::default()
                    });
                batch.first = batch.first.min(pos);
                batch.extracts.insert(id as u32);
            }
        }
        // During extraction the whole row is live. Reserve room for it
        // before inserting anything at an already crowded use site.
        plans.retain(|&b, loads| {
            loads.retain(|&load, batch| {
                p.points[b][batch.first] + p.weights[load as usize] <= p.peak
            });
            !loads.is_empty()
        });
        if plans.is_empty() {
            return false;
        }

        for (b, loads) in plans {
            // One load per row per destination, shared by all its requested lanes.
            let mut before = BTreeMap::<usize, Vec<u32>>::new();
            let mut replacements = BTreeMap::new();
            for (load, batch) in loads {
                let group = before.entry(batch.first).or_default();
                let copy = self.insts.len() as u32;
                self.insts.push(self.insts[load as usize].clone());
                group.push(copy);
                for old in batch.extracts {
                    let mut inst = self.insts[old as usize].clone();
                    map_operands(&mut inst.op, |_| V::Inst(copy));
                    let new = self.insts.len() as u32;
                    replacements.insert(V::Inst(old), V::Inst(new));
                    self.insts.push(inst);
                    group.push(new);
                }
            }
            let body = std::mem::take(&mut self.blocks[b].body);
            for (pos, i) in body.into_iter().enumerate() {
                if let Some(ids) = before.remove(&pos) {
                    self.blocks[b].body.extend(ids);
                }
                map_operands(&mut self.insts[i as usize].op, |v| {
                    replacements.get(&v).copied().unwrap_or(v)
                });
                self.blocks[b].body.push(i);
            }
        }
        self.drop_dead_insts(&self.effects());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::lower::TEST_HOST_WAVE32;
    use crate::emit::shader::Shader;

    fn run(m: &mut Module, wave32: bool) -> bool {
        let old = TEST_HOST_WAVE32.replace(Some(wave32));
        let result = m.pass_w32_cbv_remat();
        TEST_HOST_WAVE32.set(old);
        result
    }

    fn fixture(count: u32, guest: bool, dynamic: bool, cycle: bool) -> (Module, usize, V) {
        let mut s = Shader::new(false);
        let e = s.entry;
        let [hot, use_b, exit] = std::array::from_fn(|_| s.m.new_block());
        let h = if guest {
            s.root_cbv_handle(2)
        } else {
            s.user_data_handle()
        };
        let z = s.m.i32(0);
        let row = if dynamic {
            s.m.bin(e, Bin::Add, z, z)
        } else {
            z
        };
        let load = s.op(
            e,
            "cbufferLoadLegacy.i32",
            Attr::ReadOnly,
            s.t.cbuf_ret,
            59,
            &[h, row],
        );
        let x = s.m.extract(e, load, 0);
        let y = s.m.extract(e, load, 2);
        s.m.terminate(e, Term::Br(hot));
        let sink = s.m.private_global("sink", s.t.i32);
        let mut values = Vec::new();
        for k in 0..count {
            let c = s.m.i32(k);
            values.push(s.m.bin(hot, Bin::Add, c, c));
        }
        for v in values {
            s.m.store(hot, sink, v);
        }
        s.m.terminate(hot, Term::Br(use_b));
        let sum = s.m.bin(use_b, Bin::Add, x, y);
        s.m.store(use_b, sink, sum);
        if cycle {
            let c = s.m.cmp(use_b, pred::NE, sum, z);
            s.m.terminate(use_b, Term::CondBr(c, use_b, exit));
        } else {
            s.m.terminate(use_b, Term::Br(exit));
        }
        s.m.terminate(exit, Term::Ret);
        (s.m, use_b, load)
    }

    #[test]
    fn one_copy_per_row_just_before_use_at_threshold() {
        let (mut m, b, original) = fixture(118, false, false, false);
        assert_eq!(Pressure::new(&m).unwrap().peak, CLIFF_THRESHOLD);
        assert!(run(&mut m, true));
        let ids = &m.blocks[b].body;
        assert_eq!(ids.len(), 5);
        assert!(host_load(&m, ids[0]).is_some());
        assert_ne!(V::Inst(ids[0]), original);
        for (&id, lane) in ids[1..3].iter().zip([0, 2]) {
            assert!(
                matches!(m.insts[id as usize].op,Op::Extract(V::Inst(parent),k) if parent==ids[0] && k==lane)
            );
        }
        assert!(
            matches!(m.insts[ids[3] as usize].op, Op::Bin(Bin::Add,V::Inst(a),V::Inst(b)) if a==ids[1] && b==ids[2])
        );
        assert!(Pressure::new(&m).unwrap().peak < CLIFF_THRESHOLD);
        assert!(!run(&mut m, true));
    }

    #[test]
    fn skips_when_all_values_are_still_live_at_first_use() {
        let (mut m, b, _) = fixture(118, false, false, false);
        let hot = m.dominator_tree().preds[b][0];
        // Move the stores after the first consumer, keeping all 118
        // unrelated values live across the proposed insertion point.
        let stores = m.blocks[hot].body.split_off(118);
        m.blocks[b].body.extend(stores);
        assert_eq!(Pressure::new(&m).unwrap().points[b][0], CLIFF_THRESHOLD);
        assert!(!run(&mut m, true));
    }

    #[test]
    fn skips_cold_wave64_guest_dynamic_and_repeated_uses() {
        for (n, w, guest, dyn_row, cycle) in [
            (117, true, false, false, false),
            (128, false, false, false, false),
            (128, true, true, false, false),
            (128, true, false, true, false),
            (128, true, false, false, true),
        ] {
            let (mut m, _, _) = fixture(n, guest, dyn_row, cycle);
            let old = m.insts.len();
            assert!(!run(&mut m, w));
            assert_eq!(old, m.insts.len());
        }
    }
}
