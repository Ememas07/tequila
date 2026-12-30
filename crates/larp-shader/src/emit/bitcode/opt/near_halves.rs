//! Halves that compute programs keep in memory, rounded to nearest even
//! (`LARP_F16_NEAREST=1`, off otherwise).
//!
//! With fast math a 16-bit float result is narrowed by the card's own
//! conversion (`legacyF32ToF16`), whose rounding D3D leaves open; the title
//! runs with nearest even. Inside a program nothing is lost by that: the
//! widening of a narrowed value gives the value itself ([`super::IDIOMS`]). But
//! the bits that reach a buffer, a texture or group memory are read again, and
//! where a program renews them from their old value (a history, a sum, a speed)
//! cutting draws them toward zero each time.
//!
//! So here, after every other pass, the f32 of such a narrowing is made an
//! exact half first ([`nearest_half`]); converting that gives the same bits
//! however the card rounds. Thirteen operations, bit casts aside, against 24
//! for the whole conversion (`Lower::f16_short`).
//!
//! Left alone: narrowings only this program reads, those that reach memory
//! through `atomicBinOp` alone, and those the console cuts (`v_cvt_pkrtz_f16_f32`,
//! MODE), whose f32 the lowering has cut already ([`CUT`]).

use super::{Attr, Bin, Cast, Module, Op, V, pred};
use crate::emit::f16native::{CUT, nearest_half};

impl Module {
    /// Rounds to nearest even what is stored as halves. Returns how many.
    /// For the end of the clean-up: the value it makes is not to be folded.
    pub(crate) fn round_stored_halves(&mut self) -> usize {
        let stored = self.stored_halves();
        let mut rounded = 0;
        for block in 0..self.blocks.len() {
            // From the last to the first: `at` stays right.
            for at in (0..self.blocks[block].body.len()).rev() {
                let id = self.blocks[block].body[at];
                if !stored[id as usize] {
                    continue;
                }
                let Some(x) = self.rounded_half_source(V::Inst(id)) else {
                    continue;
                };
                if self.is_cut(x) {
                    continue;
                }
                let rest = self.blocks[block].body.split_off(at);
                let half = self.exact_half(block, x);
                self.blocks[block].body.extend(rest);
                if let Op::Call(_, args) = &mut self.insts[id as usize].op {
                    args[1] = half;
                }
                rounded += 1;
            }
        }
        rounded
    }

    /// The narrowings whose bits reach memory, by instruction.
    fn stored_halves(&self) -> Vec<bool> {
        let mut work: Vec<V> = Vec::new();
        for &i in self.blocks.iter().flat_map(|b| &b.body) {
            match &self.insts[i as usize].op {
                Op::Store(_, v) | Op::AtomicRmw(_, _, v) | Op::CmpXchg(_, _, v) => work.push(*v),
                Op::Call(f, args) => {
                    let name = self.funcs[*f as usize].name.as_str();
                    let values = if name.starts_with("dx.op.rawBufferStore.")
                        || name.starts_with("dx.op.bufferStore.")
                    {
                        4..8
                    } else if name.starts_with("dx.op.textureStore.") {
                        5..9
                    } else {
                        continue;
                    };
                    work.extend(args.get(values).into_iter().flatten().copied());
                }
                _ => {}
            }
        }
        let mut seen = vec![false; self.insts.len()];
        let mut stored = vec![false; self.insts.len()];
        while let Some(v) = work.pop() {
            let V::Inst(i) = v else { continue };
            if std::mem::replace(&mut seen[i as usize], true) {
                continue;
            }
            if self.rounded_half_source(v).is_some() {
                stored[i as usize] = true;
                continue;
            }
            match &self.insts[i as usize].op {
                Op::Bin(Bin::And | Bin::Or | Bin::Xor | Bin::Add, a, b) | Op::Select(_, a, b) => {
                    work.extend([*a, *b]);
                }
                Op::Bin(Bin::Shl | Bin::LShr | Bin::AShr, a, _) | Op::Cast(Cast::Bitcast, a) => {
                    work.push(*a);
                }
                Op::Phi(incoming) => work.extend(incoming.iter().map(|x| x.0)),
                _ => {}
            }
        }
        stored
    }

    /// Whether the lowering has cut `x` to a half's bits, as the console does there.
    fn is_cut(&self, x: V) -> bool {
        matches!(self.op_of(x), Some(&Op::Cast(Cast::Bitcast, bits)) if self.and_mask(bits, CUT).is_some())
    }

    /// [`nearest_half`] of `x`, at the end of `block`.
    fn exact_half(&mut self, block: usize, x: V) -> V {
        if let Some(k) = self.f32_value(x) {
            return self.f32(nearest_half(k.to_bits()));
        }
        let (float, int) = (self.float(), self.int(32));
        let bits = match self.fold_bitcast(x, int) {
            Some(bits) => bits,
            None => self.cast(block, Cast::Bitcast, x, int),
        };
        let k = self.i32(0x7FFF_FFFF);
        let magnitude = self.bin(block, Bin::And, bits, k);
        // Normal halves: the mantissa rounded, what is below a half's bits gone.
        let k = self.i32(13);
        let lsb = self.bin(block, Bin::LShr, bits, k);
        let k = self.i32(1);
        let lsb = self.bin(block, Bin::And, lsb, k);
        let k = self.i32(0xFFF);
        let up = self.bin(block, Bin::Add, bits, k);
        let up = self.bin(block, Bin::Add, up, lsb);
        let k = self.i32(CUT);
        let normal = self.bin(block, Bin::And, up, k);
        let normal = self.cast(block, Cast::Bitcast, normal, float);
        // Below the smallest normal half: a whole number of 2^-24. (`ExactMul`: with `fast`
        // the driver might lose the sign of a zero.)
        let k = self.i32(0x0C00_0000);
        let scaled = self.bin(block, Bin::Add, bits, k);
        let scaled = self.cast(block, Cast::Bitcast, scaled, float);
        let whole = self.emit_dx_op(block, "unary.f32", Attr::ReadNone, float, 26, &[scaled]);
        let k = self.f32(0x3380_0000);
        let low = self.bin(block, Bin::ExactMul, whole, k);
        // What rounds past the largest half, infinities and NaNs: as the card has them.
        let k = self.i32(0x477F_F000);
        let fits = self.cmp(block, pred::IULT, magnitude, k);
        let normal = self.select(block, fits, normal, x);
        let k = self.i32(0x3880_0000);
        let small = self.cmp(block, pred::IULT, magnitude, k);
        self.select(block, small, low, normal)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Term;
    use super::*;
    use crate::emit::shader::Shader;

    /// The value `v` of `m` where the program's input `input.0` has the bits `input.1`.
    fn eval(m: &Module, v: V, input: (V, u32)) -> u32 {
        if v == input.0 {
            return input.1;
        }
        let V::Inst(i) = v else {
            return match m.f32_value(v) {
                Some(f) => f.to_bits(),
                None => m.int_value(v).expect("a constant") as u32,
            };
        };
        let of = |v: V| eval(m, v, input);
        match &m.insts[i as usize].op {
            Op::Bin(Bin::And, a, b) => of(*a) & of(*b),
            Op::Bin(Bin::Add, a, b) => of(*a).wrapping_add(of(*b)),
            Op::Bin(Bin::LShr, a, b) => of(*a) >> of(*b),
            Op::Bin(Bin::ExactMul, a, b) => (f32::from_bits(of(*a)) * f32::from_bits(of(*b))).to_bits(),
            Op::Cast(Cast::Bitcast, a) => of(*a),
            Op::Cmp(pred::IULT, a, b) => u32::from(of(*a) < of(*b)),
            Op::Select(c, a, b) => if of(*c) != 0 { of(*a) } else { of(*b) },
            Op::Call(_, args) => {
                assert_eq!(m.int_value(args[0]), Some(26), "Round_ne");
                f32::from_bits(of(args[1])).round_ties_even().to_bits()
            }
            op => panic!("{op:?}"),
        }
    }

    fn narrow(s: &mut Shader, b: usize, x: V) -> V {
        s.op(b, "legacyF32ToF16", Attr::ReadNone, s.t.i32, 130, &[x])
    }

    /// What `half` narrows now.
    fn source(s: &Shader, half: V) -> V {
        s.m.rounded_half_source(half).expect("a narrowing")
    }

    /// A program's float input, and the group memory it stores to.
    fn ends(s: &mut Shader) -> (V, V) {
        let input = s.m.global("f", s.t.f32, 3);
        let out = s.m.global("i", s.t.i32, 3);
        (s.m.load(s.entry, input), out)
    }

    #[test]
    fn a_stored_half_is_made_exact_first() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let (x, out) = ends(&mut s);
        let half = narrow(&mut s, b, x);
        s.m.store(b, out, half);
        s.m.terminate(b, Term::Ret);
        assert_eq!(s.m.round_stored_halves(), 1);
        assert_eq!(s.m.verify(), Ok(()));
        let made = source(&s, half);
        assert_ne!(made, x);
        // The operations emitted are the model's, whose bits `f16native` holds against IEEE's.
        for top in 0..1u32 << 13 {
            for low in [0, 1, 0xFFF, 0x1000, 0x1001, 0x1FFF, 0x2FFF, 0x3000, 0x3001, 0x7_FFFF] {
                let bits = top << 19 | low;
                assert_eq!(eval(&s.m, made, (x, bits)), nearest_half(bits), "{bits:#010x}");
            }
        }
        for bits in [0x8000_0000, 0x3380_0000, 0x3300_0000, 0x3300_0001, 0xB340_0000, 0x477F_EFFF, 0x477F_F000, 0x7F80_0001, u32::MAX] {
            assert_eq!(eval(&s.m, made, (x, bits)), nearest_half(bits), "{bits:#010x}");
        }
    }

    #[test]
    fn a_half_the_program_alone_reads_stays_as_it_is() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let (x, out) = ends(&mut s);
        let half = narrow(&mut s, b, x);
        let wide = s.op(b, "legacyF16ToF32", Attr::ReadNone, s.t.f32, 131, &[half]);
        let bits = s.m.cast(b, Cast::Bitcast, wide, s.t.i32);
        s.m.store(b, out, bits);
        s.m.terminate(b, Term::Ret);
        let before = s.m.inst_count();
        assert_eq!(s.m.round_stored_halves(), 0);
        assert_eq!((s.m.inst_count(), source(&s, half)), (before, x));
        assert_eq!(s.m.verify(), Ok(()));
    }

    #[test]
    fn a_half_only_an_atomic_takes_stays_as_it_is() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let (x, _) = ends(&mut s);
        let half = narrow(&mut s, b, x);
        let view = s.root_uav_handle(0);
        let (umax, zero, undef) = (s.m.i32(7), s.m.i32(0), s.m.undef(s.t.i32));
        s.op(b, "atomicBinOp.i32", Attr::NoUnwind, s.t.i32, 78, &[view, umax, zero, undef, undef, half]);
        s.m.terminate(b, Term::Ret);
        assert_eq!(s.m.round_stored_halves(), 0);
        assert_eq!(source(&s, half), x);
        assert_eq!(s.m.verify(), Ok(()));
    }

    #[test]
    fn both_halves_of_a_pack_are_rounded_through_a_join() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let (x, out) = ends(&mut s);
        let [left, right, join] = std::array::from_fn(|_| s.m.new_block());
        let zero = s.m.i32(0);
        let old = s.m.load(b, out);
        let test = s.m.cmp(b, pred::NE, old, zero);
        s.m.terminate(b, Term::CondBr(test, left, right));
        let k = s.m.f32(0x4000_0000);
        let y = s.m.bin(left, Bin::Mul, x, k);
        let (lo, hi) = (narrow(&mut s, left, x), narrow(&mut s, left, y));
        let sixteen = s.m.i32(16);
        let high = s.m.bin(left, Bin::Shl, hi, sixteen);
        let pack = s.m.bin(left, Bin::Or, lo, high);
        s.m.terminate(left, Term::Br(join));
        s.m.terminate(right, Term::Br(join));
        let kept = s.m.phi(join, s.t.i32);
        s.m.set_phi(kept, vec![(pack, left), (old, right)]);
        let view = s.root_uav_handle(0);
        let (undef, mask, align) = (s.m.undef(s.t.i32), s.m.i8(1), s.m.i32(4));
        let args = [view, zero, undef, kept, undef, undef, undef, mask, align];
        s.op(join, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &args);
        s.m.terminate(join, Term::Ret);
        assert_eq!(s.m.round_stored_halves(), 2);
        assert_eq!(s.m.verify(), Ok(()));
        for (half, was) in [(lo, x), (hi, y)] {
            let made = source(&s, half);
            assert_ne!(made, was);
            assert_eq!(eval(&s.m, made, (was, 0x3F80_1001)), 0x3F80_2000);
            assert_eq!(eval(&s.m, made, (was, 0x3F80_1000)), 0x3F80_0000);
        }
    }

    #[test]
    fn what_the_console_cuts_is_left_alone() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let (x, out) = ends(&mut s);
        let bits = s.m.cast(b, Cast::Bitcast, x, s.t.i32);
        let k = s.m.i32(CUT);
        let cut = s.m.bin(b, Bin::And, bits, k);
        let cut = s.m.cast(b, Cast::Bitcast, cut, s.t.f32);
        let half = narrow(&mut s, b, cut);
        s.m.store(b, out, half);
        s.m.terminate(b, Term::Ret);
        assert_eq!(s.m.round_stored_halves(), 0);
        assert_eq!(source(&s, half), cut);
    }

    #[test]
    fn a_constant_is_rounded_here() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let (_, out) = ends(&mut s);
        let k = s.m.f32(0xBF80_1001);
        let half = narrow(&mut s, b, k);
        s.m.store(b, out, half);
        s.m.terminate(b, Term::Ret);
        let before = s.m.inst_count();
        assert_eq!(s.m.round_stored_halves(), 1);
        assert_eq!(s.m.inst_count(), before);
        assert_eq!(source(&s, half), s.m.f32(0xBF80_2000));
        assert_eq!(s.m.verify(), Ok(()));
    }
}
