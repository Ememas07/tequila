//! The game's tessellation in two programs that must agree: a compute program (`MSTS_VS_..`) works out how often each edge of a triangle is split and
//! picks the list of small triangles for it, and a mesh program (`MST_DS_..`) works the same numbers out again and puts the corners of that list in
//! their places. Handed over are the number of the list and a flag, not the numbers themselves, so both have to come to the same last bit: the number
//! rounded up chooses the list, and one just above a whole number is another list than that whole number.
//!
//! On the console both have the same operations in the same order (but for where the title itself fuses a sum in one half only, towards the edge of
//! some of the ground's tiles; those stay as they are). The translator keeps what the position comes from as it stands, and leaves the
//! driver all else to fuse and reorder (`fast`, and `FMad` for a product and a sum). The mesh program's numbers are of the first kind, but not all
//! that decides whether a triangle is split at all; the compute program's, which go to a buffer, were of the second. Both are made without either
//! freedom.
//!
//! Here and not in the translator, for a change of that has every program of every pack made again.

use larp_shader::emit::{self, HostShader, container_digest};
use larp_shader::{Container, FourCC};

/// Both halves of every pair of the game, by their names in its files (46 compute programs, 47 mesh programs); the recipe has a line of each.
pub(crate) const PAIRS: [u64; 93] = [
    // The compute programs.
    // The ground.
    0x0cab_2df5_2637_00b8, 0x2910_93ba_fc87_37b0, 0xaad8_a460_9fc0_a232, 0xc951_05cd_c67c_2fb3, 0xdcb7_b180_1047_743b, 0xf932_66e6_1e93_cce5,
    0x1bc3_0d0e_a256_7f45, 0x4929_4915_0c83_ef8c, 0x4a61_ecb2_d9d2_b19e, 0x56c0_a384_01e1_508f, 0x773a_fa98_1cc5_2a18, 0x81fa_fbc3_c8d7_bb76,
    0xbb59_2eba_b15e_2c4b, 0xc7e8_d210_5d2a_5e58, 0xd413_8679_ab98_6ea5, 0x45b3_0d12_7989_d5b6, 0x49fb_3780_1c72_7142, 0x4f84_1264_02d1_c93f,
    0x5f2c_4cfa_8e5d_40d3, 0x9181_6a72_91f9_f729, 0xa677_9788_7582_45e1, 0xab7d_f883_c07b_9149, 0xb36b_ceb4_2bc1_8359, 0xe73f_844e_996f_e0ac,
    // Water, and in the sun's cascades.
    0xcaf5_3ff2_f87a_b080, 0xa557_1b3e_cf98_7bee, 0xec34_7263_f558_70e2,
    // Cables, and in the sun's cascades.
    0x124a_1580_cd80_cde1, 0xe057_8d21_4017_e511, 0x926e_9592_2941_5c17, 0x86d0_6db8_8ef2_7ba7,
    // Trees.
    0x3e33_8f71_5b9e_bdcd,
    // Trees and things in the sun's cascades, with skin the last.
    0xf7d3_c925_005c_47a3, 0xf84e_b5eb_f24e_71dc, 0x1a00_e721_4715_d63f, 0x4333_d210_0726_278a, 0x8499_c4cb_1eeb_f469, 0xa13e_f017_13ce_966a,
    0xb158_a04b_f23a_fd41, 0xd6c7_2a00_e360_8824, 0x8d4d_7e1a_9864_297a, 0xbf9c_2008_bdfa_6b72, 0xf50c_6134_ea7d_e2fb, 0x6ecc_8880_790c_1716,
    // What is drawn as characters are, with skin the first.
    0x2fe3_f6dc_4344_d7ff, 0x64fd_bf0c_a2e1_8bc0,
    // The mesh programs.
    // The ground.
    0x03f6_6246_9015_08b7, 0x101b_aa2e_12a0_c94a, 0x41e2_a8b9_96fa_537f, 0x5196_8885_fc7d_7c1c, 0x71ef_dc53_ae1f_0d2d, 0x83c8_7c05_99f3_3dd7,
    0x8e18_a267_b249_9459, 0x91e1_4736_5c7e_72f5, 0xb9e8_e2fd_c8b9_e4ff, 0x0845_5ef9_4372_97af, 0x1fa9_5eef_5c15_717d, 0x4e37_3e75_8440_fce9,
    0x56a8_4ca7_3fca_9a9c, 0x795e_b95b_2e49_0311, 0xae89_551b_867e_593d, 0xb9ed_861b_0539_4e93, 0xc9fb_068a_6040_1805, 0xf965_8b13_5de2_86b2,
    0x06e2_9da1_58f9_449b, 0x374f_ec70_29b3_0807, 0xefce_39ec_51c4_43c0, 0xba55_ed3d_3b24_073a, 0xf4fd_42dc_10eb_d74d, 0xf9a5_43ba_8d54_36eb,
    // Water, and in the sun's cascades.
    0xac01_ca56_0289_811c, 0x0755_9e00_3443_5d12, 0x6f2e_2597_652d_761d, 0x7b57_8dc0_c970_c477,
    // Cables: as seen, in the sun's cascades, and in mirrors.
    0x29fd_13ee_162e_b134, 0x01c3_3347_7244_69a5, 0xfe7e_1ec4_8cff_da56, 0xb438_3890_7d50_bbb1, 0xf973_921e_76cf_2587,
    // Trees.
    0x753d_be53_4c9b_3e35,
    // Trees and things in the sun's cascades.
    0x1a53_f262_0b92_1305, 0x1eda_e1be_a79d_e2c2, 0x4e25_f23b_b235_d998, 0x8ef3_b334_19c8_7da0, 0xa1d8_e7d4_554b_5a47, 0xc6a4_662a_3f8e_5430,
    0xcf77_42eb_b435_2857, 0xfd69_e64e_26d3_590f, 0x50e4_3ff2_e5ab_9bbf, 0x4fa4_9fb5_8eeb_a7ee, 0x925d_917c_e786_62eb, 0xf87f_a324_f1aa_e3c6,
    // What is drawn as characters are.
    0xe9de_6e9e_913d_51c1,
];
/// Goes up with every change to how they are made.
pub(crate) const CHANGE: u64 = 1;

/// `LARP_SHADER_OPT`'s bit for that freedom (`larp-shader`, `emit::FAST_FP`).
const FAST_FP: u32 = 512;

/// Whether the translator gives the driver that freedom on the card that is set: on most of AMD's it does not, and nothing is to be taken back.
pub(crate) fn wanted() -> bool {
    emit::shader_opt() & FAST_FP != 0
}

/// The translation `made` gives of program `hash`, one of [`PAIRS`] with its sums as they stand. (One of a form this does not know keeps its `fast`: a
/// program with it is better than none.)
pub(crate) fn translated<E>(hash: u64, made: impl FnOnce() -> Result<HostShader, E>) -> Result<HostShader, E> {
    if !wanted() || !PAIRS.contains(&hash) {
        return made();
    }
    let mut host = emit::with_e3_fmad_contract(false, made)?;
    without_fast(&mut host.dxil);
    Ok(host)
}

/// Takes `fast` from every operation of a program the translator made, and says from how many. `None`, and nothing changed, if it is not of that form.
fn without_fast(container: &mut [u8]) -> Option<usize> {
    let parsed = Container::parse(container).ok()?;
    // (A digest of the program would be another one now. The translator leaves it at nought.)
    if parsed.part(FourCC::HASH).is_some_and(|p| p.data.iter().any(|&b| b != 0)) {
        return None;
    }
    let dxil = parsed.part(FourCC::DXIL)?.data;
    let at = |n: usize| Some(u32::from_le_bytes(*dxil.get(n..)?.first_chunk()?) as usize);
    let from = 8usize.checked_add(at(16)?)?;
    let bitcode = dxil.get(from..from.checked_add(at(20)?)?)?;
    let start = bitcode.as_ptr() as usize - container.as_ptr() as usize;
    let places = fast_flags(bitcode)?;
    for bit in places.iter().flat_map(|&p| p..p + FLAG_BITS) {
        container[start + bit / 8] &= !(1 << (bit % 8));
    }
    if !places.is_empty() {
        let digest = container_digest(container);
        container[4..20].copy_from_slice(&digest);
    }
    Some(places.len())
}

/// `fast` as the translator writes it: the last of the four numbers of a two-operand instruction, in one piece of six bits.
const FAST: u64 = 0x1f;
const FLAG_BITS: usize = 6;

/// The bit each `fast` of a whole bitcode file starts at. The translator writes no abbreviated records; a file with one is not its.
fn fast_flags(bitcode: &[u8]) -> Option<Vec<usize>> {
    const FUNCTION: u64 = 12;
    const TWO_OPERANDS: u64 = 2;
    bitcode.strip_prefix(b"BC\xC0\xDE")?;
    let mut bits = Bits { of: bitcode, at: 32 };
    let mut out = Vec::new();
    // The blocks around the place: what they are, how wide their marks are, and where they end.
    let mut around: Vec<(u64, u32, usize)> = Vec::new();
    while !around.is_empty() || bits.at < 8 * bitcode.len() {
        let (block, width, end) = around.last().copied().unwrap_or((u64::MAX, 2, usize::MAX));
        match bits.read(width)? {
            0 if !around.is_empty() => {
                bits.align();
                (bits.at == end).then(|| around.pop())?;
            }
            1 => {
                let (id, width) = (bits.pieces(8)?, u32::try_from(bits.pieces(4)?).ok().filter(|w| (2..=32).contains(w))?);
                bits.align();
                let words = bits.read(32)? as usize;
                let end = bits.at + 32 * words;
                (end <= 8 * bitcode.len()).then(|| around.push((id, width, end)))?;
            }
            3 if !around.is_empty() => {
                let (code, count) = (bits.pieces(6)?, bits.pieces(6)?);
                let mut last = (0, 0);
                for _ in 0..count {
                    last = (bits.at, bits.pieces(6)?);
                }
                if block == FUNCTION && code == TWO_OPERANDS && count == 4 && last.1 == FAST {
                    out.push(last.0);
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

struct Bits<'a> {
    of: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn read(&mut self, n: u32) -> Option<u64> {
        let mut out = 0;
        for i in 0..n {
            out |= u64::from(self.of.get(self.at / 8)? >> (self.at % 8) & 1) << i;
            self.at += 1;
        }
        Some(out)
    }

    /// A number in pieces of `width` bits, the highest of each saying whether another follows.
    fn pieces(&mut self, width: u32) -> Option<u64> {
        let (more, mut out) = (1 << (width - 1), 0);
        for shift in (0..64).step_by(width as usize - 1) {
            let piece = self.read(width)?;
            out |= (piece & (more - 1)) << shift;
            if piece & more == 0 {
                return Some(out);
            }
        }
        None
    }

    fn align(&mut self) {
        self.at = self.at.next_multiple_of(32);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn each_half_is_named_once() {
        assert_eq!(PAIRS.iter().collect::<HashSet<_>>().len(), PAIRS.len());
    }

    /// Bitcode, bit by bit.
    #[derive(Default)]
    struct Writer {
        out: Vec<u8>,
        at: usize,
    }

    impl Writer {
        fn write(&mut self, value: u64, n: u32) {
            for i in 0..n {
                if self.at.is_multiple_of(8) {
                    self.out.push(0);
                }
                *self.out.last_mut().unwrap() |= u8::from(value >> i & 1 != 0) << (self.at % 8);
                self.at += 1;
            }
        }

        fn pieces(&mut self, mut value: u64, width: u32) {
            let more = 1 << (width - 1);
            while value >= more {
                self.write(value & (more - 1) | more, width);
                value >>= width - 1;
            }
            self.write(value, width);
        }

        fn align(&mut self) {
            self.write(0, (32 - self.at % 32) as u32 % 32);
        }

        /// A block with marks of four bits, in one of `outer` bits.
        fn block(&mut self, outer: u32, id: u64, inside: impl FnOnce(&mut Self)) {
            self.write(1, outer);
            self.pieces(id, 8);
            self.pieces(4, 4);
            self.align();
            let words = self.out.len();
            self.write(0, 32);
            inside(self);
            self.write(0, 4);
            self.align();
            let n = (self.out.len() - words - 4) as u32 / 4;
            self.out[words..words + 4].copy_from_slice(&n.to_le_bytes());
        }

        fn record(&mut self, code: u64, numbers: &[u64]) {
            self.write(3, 4);
            self.pieces(code, 6);
            self.pieces(numbers.len() as u64, 6);
            numbers.iter().for_each(|&n| self.pieces(n, 6));
        }
    }

    /// A program of two sums with the flags `sum`, among what looks like them and is none.
    fn bitcode(sum: u64) -> Vec<u8> {
        let mut w = Writer::default();
        w.write(u64::from(u32::from_le_bytes(*b"BC\xC0\xDE")), 32);
        w.block(2, 8, |w| {
            w.record(2, &[1, 2, 0, 0x1f]);
            w.block(4, 12, |w| {
                w.record(1, &[1]);
                w.record(2, &[5, 70_000, 0, sum]);
                w.record(2, &[5, 3, 0]);
                w.block(4, 11, |w| w.record(2, &[1, 2, 0, 0x1f]));
                w.record(2, &[1, 2, 0, 1]);
                w.record(34, &[1, 2, 0, 0x1f]);
                w.record(2, &[1, 0x1f, 2, sum]);
                w.record(10, &[]);
            });
        });
        w.out
    }

    /// The same in a container with its digest, as the translator leaves it: the part of the digest of the program at nought, or not (`hash`).
    fn container(bitcode: &[u8], hash: u8) -> Vec<u8> {
        let mut dxil = vec![0; 24];
        dxil[8..12].copy_from_slice(b"DXIL");
        dxil[16..20].copy_from_slice(&16_u32.to_le_bytes());
        dxil[20..24].copy_from_slice(&(bitcode.len() as u32).to_le_bytes());
        dxil.extend(bitcode);
        let mut out = b"DXBC".to_vec();
        out.extend([0; 16]);
        out.extend(1_u32.to_le_bytes());
        let parts = [(b"HASH", vec![hash; 20]), (b"DXIL", dxil)];
        let first = 32 + 4 * parts.len();
        out.extend(((first + parts.iter().map(|p| 8 + p.1.len()).sum::<usize>()) as u32).to_le_bytes());
        out.extend((parts.len() as u32).to_le_bytes());
        out.extend((first as u32).to_le_bytes());
        out.extend(((first + 8 + parts[0].1.len()) as u32).to_le_bytes());
        for (name, data) in &parts {
            out.extend(*name);
            out.extend((data.len() as u32).to_le_bytes());
            out.extend(data);
        }
        let digest = container_digest(&out);
        out[4..20].copy_from_slice(&digest);
        out
    }

    #[test]
    fn only_the_sums_lose_their_freedom() {
        let mut made = container(&bitcode(FAST), 0);
        assert_eq!(without_fast(&mut made), Some(2));
        // (The digest with it.)
        assert!(made == container(&bitcode(0), 0));
        assert_eq!(without_fast(&mut made), Some(0));
        assert!(made == container(&bitcode(0), 0));
    }

    #[test]
    fn what_is_not_the_translators_stays() {
        let whole = bitcode(FAST);
        let mut others = vec![container(&whole, 1), Vec::new(), b"DXBC".to_vec()];
        // Cut off (nothing but the first word is a file too), and with an abbreviated record.
        others.extend((0..whole.len()).filter(|&n| n != 4).map(|n| container(&whole[..n], 0)));
        let mut w = Writer::default();
        w.write(u64::from(u32::from_le_bytes(*b"BC\xC0\xDE")), 32);
        w.block(2, 12, |w| {
            w.record(2, &[1, 2, 0, FAST]);
            w.write(4, 4);
        });
        others.push(container(&w.out, 0));
        for other in others {
            let mut now = other.clone();
            assert_eq!(without_fast(&mut now), None);
            assert!(now == other);
        }
    }
}
