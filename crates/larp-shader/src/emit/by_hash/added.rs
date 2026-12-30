// The entries of `by_hash::ADDED`: code added to single programs, not part of the translator's
// identity (`crate::sources`): each program's cache key takes the words that apply to it
// (`crate::emit::rules_for`), and the packs' recipe has a line of each (`added_programs`).
//! What is wrong in some of the title's programs takes more words to put right than the wrong
//! ones leave room for. Here a few words of the program jump behind its end, where they stand
//! with what is added, and back. (Where only a register changes, the word is changed in its place.)
//! All other code keeps its place, so the rules by offset (the
//! views' sites, the raw reflections' dithers, the export patches) hold as they are, and every
//! form a program is translated in (usual, quad masked, raw reflections) has the change.
//!
//! The words are put together here from the numbers of the registers they work with, not
//! written down as numbers. They use registers the program has none of: v200 and on, and
//! s100 to s103. SCC is never written, and VCC neither.
//!
//! Three faults, each with a switch (`0` leaves the title's code; a pack is then made again
//! for these programs alone). All three were found and first put right by larpsandwich
//! (native v0.2.1-beta, b598945, GPL-3.0-or-later), in the text of the finished programs.
use super::Added;

/// The entries whose switches are on.
pub(super) fn all() -> &'static [Added] {
    static ALL: std::sync::OnceLock<Vec<Added>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| made(steady_windows(), still_water(), water_cells()))
}

/// `LARP_STEADY_WINDOWS`. (These three are asked by whoever has a program of its own for one of
/// these, too: that one has the same change in it.)
pub fn steady_windows() -> bool {
    crate::emit::lower::env_switch_on("LARP_STEADY_WINDOWS")
}

/// `LARP_STILL_WATER`.
pub fn still_water() -> bool {
    crate::emit::lower::env_switch_on("LARP_STILL_WATER")
}

/// `LARP_WATER_CELLS`.
pub fn water_cells() -> bool {
    crate::emit::lower::env_switch_on("LARP_WATER_CELLS")
}

pub(super) fn made(windows: bool, still: bool, cells: bool) -> Vec<Added> {
    let mut all = Vec::new();
    if windows {
        WINDOWS.iter().for_each(|w| w.added(&mut all));
    }
    if still {
        flat_film(&mut all);
    }
    if cells {
        every_cell(&mut all);
    }
    all
}

// ---- GFX10 words --------------------------------------------------------------------------------

/// Sources of an instruction: a VGPR, an SGPR, and the constants that need no word of their own.
const fn v(n: u32) -> u32 {
    256 + n
}
const NONE: u32 = 128;
const MINUS_HALF: u32 = 241;
const ONE: u32 = 242;
const MINUS_ONE: u32 = 243;
const MINUS_TWO: u32 = 245;
const fn whole(n: u32) -> u32 {
    assert!(n <= 64);
    128 + n
}
/// -8, all bits but the last three.
const WHOLE_EIGHTS: u32 = 200;
/// The source that says: the word behind the instruction.
const LITERAL: u32 = 255;
/// The pair of SGPRs comparisons go to.
const MASK: u32 = 100;

const FMA: u32 = 0x14b;
const ADD: u32 = 0x103;
const MUL: u32 = 0x108;
const AND: u32 = 0x11b;
const LARGER_WHOLE: u32 = 0x114;
const ADD_WHOLE: u32 = 0x125;
const CHOOSE: u32 = 0x101;
const LESS: u32 = 0x001;
const EQUAL: u32 = 0x002;
const GREATER: u32 = 0x004;
const AT_LEAST: u32 = 0x006;
const UNLIKE_WHOLE: u32 = 0x0c5;
const MOVE: u32 = 0x181;
const TO_FLOAT: u32 = 0x186;
const TO_WHOLE: u32 = 0x187;
const CEIL: u32 = 0x1a2;
const RECIPROCAL: u32 = 0x1aa;
const ROOT: u32 = 0x1b3;

/// The bits of a number that say how large it is: all of them are set where it is infinite or none.
const SIZE: f32 = f32::INFINITY;

/// A stretch being written.
#[derive(Default)]
struct Words(Vec<u32>);

impl Words {
    /// The title's own words, as they stand.
    fn own(&mut self, words: &[u32]) {
        self.0.extend_from_slice(words);
    }

    /// An instruction of the VOP3 form; `to` is a VGPR, or the first of a pair of SGPRs for a
    /// comparison.
    fn op3(&mut self, op: u32, to: u32, [a, b, c]: [u32; 3], held: bool) {
        self.0.push(0xD400_0000 | op << 16 | u32::from(held) << 15 | to);
        self.0.push(a | b << 9 | c << 18);
    }

    fn op(&mut self, op: u32, to: u32, a: u32, b: u32) {
        self.op3(op, to, [a, b, 0], false);
    }

    /// The same with a number that needs a word: `b` is that.
    fn with(&mut self, op: u32, to: u32, a: u32, b: f32, c: u32) {
        self.op3(op, to, [a, LITERAL, c], false);
        self.0.push(b.to_bits());
    }

    /// `a * b + c` with the number `c`.
    fn plus(&mut self, to: u32, a: u32, b: u32, c: f32) {
        self.op3(FMA, to, [a, b, LITERAL], false);
        self.0.push(c.to_bits());
    }

    /// `to = sat(a)`.
    fn held(&mut self, to: u32, a: u32) {
        self.op3(ADD, to, [a, NONE, 0], true);
    }

    fn put(&mut self, to: u32, a: u32) {
        self.op(MOVE, to, a, 0);
    }

    /// The mask = all of these VGPRs are numbers and have an end. (By their bits: a compiler may take a
    /// comparison for one of numbers only.) `free`: two VGPRs to work with.
    fn all_numbers(&mut self, values: &[u32], free: [u32; 2]) {
        let [most, this] = free;
        for (n, &value) in values.iter().enumerate() {
            self.with(AND, if n == 0 { most } else { this }, v(value), SIZE, 0);
            if n > 0 {
                self.op(LARGER_WHOLE, most, v(most), v(this));
            }
        }
        self.with(UNLIKE_WHOLE, MASK, v(most), SIZE, 0);
    }

    /// Each of `values` is `other` where it, or `share` if there is one, is no number.
    fn guard(&mut self, values: &[u32], share: Option<u32>, other: u32, free: [u32; 2]) {
        for &value in values {
            let with: Vec<u32> = share.into_iter().chain([value]).collect();
            self.all_numbers(&with, free);
            self.choose(value, MASK, v(value), other);
        }
    }

    /// `to = mask ? yes : no`, the mask in a pair of SGPRs (106: VCC).
    fn choose(&mut self, to: u32, mask: u32, yes: u32, no: u32) {
        self.op3(CHOOSE, to, [no, yes, mask], false);
    }

    /// `to` = the VGPR `from` of the quad's lane `lane`, for all four, helpers too (`v_mov_b32` with
    /// `quad_perm`, `fi` and `bound_ctrl`, as the title's programs have it).
    fn of_quad(&mut self, to: u32, from: u32, lane: u32) {
        self.0.push(0x7E00_02FA | to << 17);
        self.0.push(0xFF0C_0000 | (lane * 0x55) << 8 | from);
    }
}

/// Words of the title and where they stand.
struct At<const N: usize>(usize, [u32; N]);

impl<const N: usize> At<N> {
    fn becomes(&self, (program, len, fnv): (u64, usize, u64), words: Words, all: &mut Vec<Added>) {
        all.push(Added { program, len, fnv, at: self.0, was: self.1.to_vec(), words: words.0 });
    }
}

// ---- Lit windows ----------------------------------------------------------------------------------

/// A program that draws a window with a room behind it. One value of the pane's picture (its
/// alpha) says how much is open and how much a slat of a blind, a curtain or a frame, and the
/// light of the room comes through by a steep curve of it. The title asks that once a pixel,
/// from a level as fine as the shown picture wants (its upscaler's bias): slats a pixel or two
/// apart come out all or nothing, and an upscaler turns those into bars that crawl through
/// distant towers at night.
///
/// Here the curve is asked at four places of the pixel, and what comes out is meaned. (A
/// coarser level would mean the values before the curve, and rooms get darker by that.) A pane
/// that is the same all over a pixel comes out as in the title.
///
/// In all thirteen the compiler left the same instructions with other registers.
struct Window {
    program: u64,
    len: usize,
    fnv: u64,
    /// The `image_sample` of the pane's four channels, and the VGPRs of its coordinates.
    read: At<3>,
    along: [u32; 2],
    /// The value is held between 0 and 1 before the curve.
    held: bool,
    /// `s_and_b64 s[0:1], vcc, s[of:of+1]`: whether it is a curtain that light comes through,
    /// asked where the VGPR `pane` still has the value.
    kind: At<1>,
    pane: u32,
    of: u32,
    /// Where the constants have the light a curtain lets through at most.
    most: u32,
    /// `v_cndmask_b32 open, 0, sat(1 - pane), vcc`: how open the pane is.
    open: At<1>,
    /// `v_cndmask_b32 own, ..`: how much of the pane's own light is seen in the room's place, the
    /// last of the three to be known.
    own: At<1>,
    /// The VGPR of the light that comes through a curtain.
    light: u32,
}

/// Where in the pixel, in parts of it.
const PLACES: [[f32; 2]; 4] = [[-0.125, -0.375], [0.375, -0.125], [0.125, 0.375], [-0.375, 0.125]];

impl Window {
    fn added(&self, all: &mut Vec<Added>) {
        let key = (self.program, self.len, self.fnv);
        // The values at the four places, and the title's own.
        const VALUES: u32 = 200;
        const VALUE: u32 = 204;
        // What the curve needs of the program, kept from where it is known.
        const PANE: u32 = 205;
        const IS_CURTAIN: u32 = 206;
        const IS_SEEN: u32 = 207;

        let mut w = Words::default();
        let [read, view, last] = self.read.1;
        for (n, &from) in (0..).zip(&self.along) {
            let [here, across, down] = [210 + n, 212 + n, 214 + n];
            w.of_quad(here, from, 0);
            w.of_quad(across, from, 1);
            w.of_quad(down, from, 2);
            w.op3(FMA, across, [v(here), MINUS_ONE, v(across)], false);
            w.op3(FMA, down, [v(here), MINUS_ONE, v(down)], false);
        }
        for (n, [x, y]) in (0..).zip(PLACES) {
            for (k, &from) in (0..).zip(&self.along) {
                w.with(FMA, 216 + k, v(214 + k), y, v(from));
                w.with(FMA, 216 + k, v(212 + k), x, v(216 + k));
            }
            // (The same read, but of the alpha alone, and with its coordinates in one row.)
            w.own(&[read & !0xF06 | 0x800, view & 0xFFFF_0000 | (VALUES + n) << 8 | 216]);
        }
        w.own(&[read, view, last]);
        w.put(VALUE, v((view >> 8 & 0xFF) + 3));
        self.read.becomes(key, w, all);

        let mut w = Words::default();
        w.choose(IS_CURTAIN, self.of, ONE, NONE);
        w.put(PANE, v(self.pane));
        w.own(&self.kind.1);
        self.kind.becomes(key, w, all);

        let mut w = Words::default();
        w.choose(IS_SEEN, 106, ONE, NONE);
        w.own(&self.open.1);
        self.open.becomes(key, w, all);

        let mut w = Words::default();
        w.own(&self.own.1);
        let to = |word: u32| word >> 17 & 0xFF;
        let (open, own) = (to(self.open.1[0]), to(self.own.1[0]));
        // The light a curtain lets through at most: s[100:103] = the constants, s100 = that of them.
        w.own(&[0xF408_0005 | 100 << 6, 0xFA00_0000, 0xF420_0000 | 100 << 6 | 100 >> 1, 0xFA00_0000 | self.most]);
        w.own(&[0xBF8C_0000]); // s_waitcnt 0
        // (Of a pane that is no curtain it may be anything, and no number too: nothing is worked out with it then.)
        const MOST: u32 = 208;
        w.put(MOST, 100);
        // (Where a pane is frosted its value is from a blurred level by now: it stays that one.)
        const AS_READ: u32 = 210;
        if self.held {
            w.held(VALUE, v(VALUE));
        }
        w.op(EQUAL, MASK, v(VALUE), v(PANE));
        w.choose(AS_READ, MASK, ONE, NONE);
        let sums = [220, 221, 222];
        for n in 0..4 {
            const P: u32 = 211;
            if self.held {
                w.held(VALUES + n, v(VALUES + n));
            }
            w.op(EQUAL, MASK, v(AS_READ), ONE);
            w.choose(P, MASK, v(VALUES + n), v(PANE));
            // What a curtain lets through: less from none to thin, and next to nothing from there on.
            const THROUGH: u32 = 212;
            const THICK: u32 = 213;
            w.with(MUL, THROUGH, v(P), 6.375, 0);
            w.held(THROUGH, v(THROUGH));
            w.with(FMA, THROUGH, v(THROUGH), -0.9, ONE);
            w.with(ADD, THICK, v(P), -LIMIT, 0);
            w.with(MUL, THICK, v(THICK), 1.186_046_5, 0);
            w.held(THICK, v(THICK));
            w.with(MUL, THICK, v(THICK), -0.1, 0);
            w.with(ADD, THICK, v(THICK), 0.1, 0);
            w.with(LESS, MASK, v(P), LIMIT, 0);
            w.choose(THROUGH, MASK, v(THROUGH), v(THICK));
            // (Right at the limit it is neither in the title's code, and nothing is held back.)
            w.with(EQUAL, MASK, v(P), LIMIT, 0);
            w.choose(THROUGH, MASK, ONE, v(THROUGH));
            w.op(MUL, THROUGH, v(THROUGH), v(MOST));
            w.with(GREATER, MASK, v(P), 0.05, 0);
            w.choose(THROUGH, MASK, v(THROUGH), ONE);
            w.op(EQUAL, MASK, v(IS_CURTAIN), ONE);
            w.choose(THROUGH, MASK, v(THROUGH), ONE);
            // How open it is.
            const OPEN: u32 = 214;
            w.op3(FMA, OPEN, [v(P), MINUS_ONE, ONE], true);
            w.op(MUL, OPEN, v(OPEN), v(IS_SEEN));
            // The pane's own light.
            const OWN: u32 = 215;
            const RIM: u32 = 216;
            w.with(ADD, OWN, v(P), -0.196_07, 0);
            w.with(MUL, OWN, v(OWN), 1.243_889_5, 0);
            w.held(OWN, v(OWN));
            w.with(ADD, RIM, v(OWN), 0.4, 0);
            w.with(GREATER, MASK, v(P), 0.098_039_22, 0);
            w.choose(RIM, MASK, v(RIM), v(OWN));
            w.with(LESS, MASK, v(P), 0.176_470_6, 0);
            w.choose(OWN, MASK, v(RIM), v(OWN));
            // The room's light, that part of it in whose place the pane's own is seen, and how open.
            w.op(MUL, THROUGH, v(THROUGH), v(OPEN));
            w.op(MUL, OWN, v(OWN), v(THROUGH));
            for (sum, part) in sums.into_iter().zip([THROUGH, OWN, OPEN]) {
                if n == 0 {
                    w.put(sum, v(part));
                } else {
                    w.op(ADD, sum, v(sum), v(part));
                }
            }
        }
        // The program multiplies the three again: apart, so that the light of the room and that of
        // the pane come out as their means.
        let [room, with_own, seen] = sums;
        const SHARE: u32 = 211;
        for (to, part, of) in [(self.light, room, seen), (own, with_own, room)] {
            w.op(RECIPROCAL, SHARE, v(of), 0);
            w.op(MUL, SHARE, v(part), v(SHARE));
            w.op(GREATER, MASK, v(of), NONE);
            w.choose(to, MASK, v(SHARE), v(to));
        }
        w.with(MUL, open, v(seen), 0.25, 0);
        self.own.becomes(key, w, all);
    }
}

/// From here on a pane is solid, and a curtain lets next to nothing through (40 of 255).
const LIMIT: f32 = 0.156_862_75;

const WINDOWS: [Window; 13] = [
    Window {
        program: 0x2dee_c721_a63f_e8a5, len: 17024, fnv: 0x51e8_ab25_103c_041a,
        read: At(0x087c, [0xF080_0F0A, 0x00E0_3E1B, 0x0000_001C]), along: [27, 28], held: true,
        kind: At(0x3884, [0x8780_206A]), pane: 38, of: 32, most: 0x164,
        open: At(0x38e0, [0x025C_6480]), own: At(0x3900, [0x024C_4D31]), light: 48,
    },
    Window {
        program: 0x402c_7ef8_b5ef_309a, len: 19072, fnv: 0x2b4a_70b1_521c_f6fe,
        read: At(0x106c, [0xF080_0F0A, 0x0005_3F22, 0x0000_002D]), along: [34, 45], held: true,
        kind: At(0x4054, [0x8780_1C6A]), pane: 38, of: 28, most: 0x184,
        open: At(0x40b0, [0x025C_6480]), own: At(0x40d0, [0x024C_4D30]), light: 47,
    },
    Window {
        program: 0x4116_10ea_ed5d_b9a9, len: 21248, fnv: 0x0c2d_69fb_422f_9553,
        read: At(0x1894, [0xF080_0F0A, 0x0005_4023, 0x0000_0027]), along: [35, 39], held: true,
        kind: At(0x489c, [0x8780_1C6A]), pane: 39, of: 28, most: 0x184,
        open: At(0x48f8, [0x025E_6680]), own: At(0x4918, [0x024E_4F31]), light: 48,
    },
    Window {
        program: 0xbac5_fcd4_cf31_b8fc, len: 17536, fnv: 0x5824_5615_7391_401e,
        read: At(0x0a28, [0xF080_0F0A, 0x00C0_3F1B, 0x0000_001C]), along: [27, 28], held: true,
        kind: At(0x3a3c, [0x8780_206A]), pane: 39, of: 32, most: 0x164,
        open: At(0x3a98, [0x025E_6680]), own: At(0x3ab8, [0x024E_4F32]), light: 49,
    },
    Window {
        program: 0x53ad_cc4d_1006_6fd6, len: 20416, fnv: 0xf988_1b92_4127_7fac,
        read: At(0x0524, [0xF080_0F0A, 0x0245_0519, 0x0000_001A]), along: [25, 26], held: false,
        kind: At(0x46fc, [0x8780_006A]), pane: 8, of: 0, most: 0x198,
        open: At(0x4758, [0x0220_5880]), own: At(0x4778, [0x0256_592B]), light: 42,
    },
    Window {
        program: 0x7bde_fdfd_e461_f6e3, len: 20096, fnv: 0x8c5c_4f81_c920_e1ea,
        read: At(0x0510, [0xF080_0F0A, 0x0245_0619, 0x0000_001A]), along: [25, 26], held: false,
        kind: At(0x46dc, [0x8780_006A]), pane: 9, of: 0, most: 0x198,
        open: At(0x472c, [0x0254_5880]), own: At(0x4758, [0x0212_1310]), light: 43,
    },
    Window {
        program: 0x9bbe_c8ce_692d_7468, len: 19392, fnv: 0xa6b6_f7e1_f496_1653,
        read: At(0x0510, [0xF080_0F0A, 0x0245_0619, 0x0000_001A]), along: [25, 26], held: false,
        kind: At(0x4424, [0x8780_006A]), pane: 9, of: 0, most: 0x198,
        open: At(0x4474, [0x0254_5880]), own: At(0x44a0, [0x0212_1310]), light: 43,
    },
    Window {
        program: 0xeac6_a137_2bec_525f, len: 24192, fnv: 0xe9d3_97d6_d485_43d0,
        read: At(0x1394, [0xF080_0F0A, 0x0189_0D1F, 0x0000_0020]), along: [31, 32], held: false,
        kind: At(0x55d4, [0x8780_006A]), pane: 16, of: 0, most: 0x1a8,
        open: At(0x5630, [0x0248_5880]), own: At(0x5650, [0x0256_592B]), light: 42,
    },
    Window {
        program: 0xee41_ebc3_eb3f_bbdc, len: 24128, fnv: 0x1fb0_8133_3747_65ca,
        read: At(0x1390, [0xF080_0F0A, 0x02A9_191F, 0x0000_0020]), along: [31, 32], held: false,
        kind: At(0x56cc, [0x8780_006A]), pane: 28, of: 0, most: 0x1a8,
        open: At(0x5728, [0x0248_5880]), own: At(0x5748, [0x0238_392B]), light: 42,
    },
    Window {
        program: 0xfc64_bd14_c0b2_2e63, len: 19712, fnv: 0xecc7_1a46_91d4_fac7,
        read: At(0x0524, [0xF080_0F0A, 0x0245_0519, 0x0000_001A]), along: [25, 26], held: false,
        kind: At(0x443c, [0x8780_006A]), pane: 8, of: 0, most: 0x198,
        open: At(0x4498, [0x0220_5880]), own: At(0x44b8, [0x0256_592B]), light: 42,
    },
    Window {
        program: 0x7d26_6dd9_78c6_7bda, len: 19264, fnv: 0xf1f8_103f_0bde_b013,
        read: At(0x04f8, [0xF080_0F0A, 0x0240_0419, 0x0000_001A]), along: [25, 26], held: false,
        kind: At(0x40b0, [0x8780_006A]), pane: 7, of: 0, most: 0x198,
        open: At(0x410c, [0x022A_4C80]), own: At(0x412c, [0x024C_4D03]), light: 37,
    },
    Window {
        program: 0xb557_51a5_9e1d_f7b2, len: 24000, fnv: 0x7c4d_aa34_26a4_af51,
        read: At(0x134c, [0xF080_0F0A, 0x0229_071C, 0x0000_001D]), along: [28, 29], held: false,
        kind: At(0x5300, [0x8780_006A]), pane: 10, of: 0, most: 0x1a8,
        open: At(0x5348, [0x0246_4880]), own: At(0x5380, [0x0248_4B24]), light: 33,
    },
    Window {
        program: 0xd0fc_f057_d7f0_52b6, len: 19968, fnv: 0x6dda_fec4_7bdb_ec7d,
        read: At(0x04f8, [0xF080_0F0A, 0x0240_0419, 0x0000_001A]), along: [25, 26], held: false,
        kind: At(0x4360, [0x8780_006A]), pane: 7, of: 0, most: 0x198,
        open: At(0x43bc, [0x022A_4C80]), own: At(0x43dc, [0x024C_4D03]), light: 37,
    },
];

// ---- Still water ----------------------------------------------------------------------------------

/// CS_GenerateMaterialMasks f0c91b4d2578f5bf. The film of water on the ground faces where its picture
/// says, in 12 bits for each of two directions: steps of 0.028 degrees. The middle of a puddle is
/// flat but for a wave of a step or two, and the steps make stairs of it: patches with hard edges,
/// each turning what is mirrored by some three pixels at 3840x2160, which wander as the camera
/// moves. The title's smoothing hides that; one raw ray a pixel (Max Ray Tracing) shows it. So a
/// wave below `FAINT` steps is none, from `PLAIN` on it is as it was, and between it comes in
/// smoothly. Damp ground faces as the ground does, by hundreds of steps.
///
/// The ground's and the coat's facings (0xab0, 0x17a8) stay.
fn flat_film(all: &mut Vec<Added>) {
    const FAINT: f32 = 3.0;
    const PLAIN: f32 = 12.0;
    // The two numbers of the facing, -1 to 1; the second is the later one (v_fma_f32 v7, ..).
    const EAST: u32 = 3;
    const NORTH: u32 = 7;
    const STEPS: u32 = 200;
    const SQUARE: u32 = 201;
    let at = At(0x79c, [0xD54B_0007, 0x03CE_0EFF, 0x3A00_0801]);
    let mut w = Words::default();
    w.own(&at.1);
    w.op(MUL, STEPS, v(NORTH), v(NORTH));
    w.op3(FMA, STEPS, [v(EAST), v(EAST), v(STEPS)], false);
    w.op(ROOT, STEPS, v(STEPS), 0);
    w.with(MUL, STEPS, v(STEPS), 2047.5 / (PLAIN - FAINT), 0);
    w.with(ADD, STEPS, v(STEPS), -FAINT / (PLAIN - FAINT), 0);
    w.held(STEPS, v(STEPS));
    w.op(MUL, SQUARE, v(STEPS), v(STEPS));
    w.plus(STEPS, v(STEPS), MINUS_TWO, 3.0);
    w.op(MUL, STEPS, v(SQUARE), v(STEPS));
    w.op(MUL, EAST, v(EAST), v(STEPS));
    w.op(MUL, NORTH, v(NORTH), v(STEPS));
    at.becomes((0xf0c9_1b4d_2578_f5bf, 16512, 0xdba2_8495_e5b3_36c0), w, all);
}

// ---- Every cell of the water's volume ---------------------------------------------------------------

/// CS_TV_Tiled 5dc3b25986622949: the light in water, for tiles without lamps. A group is 8x8 pixels of
/// the half size picture, 16x16 of the drawn one, and writes its mean light and haze into one cell of
/// the volumes that panes under water are lit by, the one the chosen pixel lies in. But a cell is 12
/// drawn pixels wide: at 1920x1080 120x68 of the 160x90 are written, and the others keep
/// the thin mist they were cleared to, so such panes stand out dark and blotchy. Here a group writes
/// every cell whose middle lies in it, two by two at most, and each cell has one group that does.
///
/// The other two programs that write there are ours (`shaders/replace/water_transmission.hlsli`,
/// `cells_of`); this is the same sum.
///
/// And one pixel whose light is no number or has no end made the cells of its group so: such a one
/// is left out of the sums and of their count, and what is written is no light and clear water where
/// it would be no number, also where a group has no good pixel. With numbers all is as it was.
fn every_cell(all: &mut Vec<Added>) {
    const KEY: (u64, usize, u64) = (0x5dc3_b259_8662_2949, 14528, 0xdd96_a4a9_16a1_62b7);
    // One by the picture's width and height; the first and the last cell across, and down.
    const ONE_PIXEL: [u32; 2] = [204, 205];
    const CELLS: [[u32; 2]; 2] = [[200, 201], [202, 203]];
    // The pixel, before anything else is done with it.
    const PIXEL: [u32; 2] = [6, 7];

    // v_mul_f32 v12, s3, v9: the pixel's place, 0 to 1.
    let at = At(0xd0, [0x1018_1203]);
    let mut w = Words::default();
    w.own(&at.1);
    w.put(ONE_PIXEL[0], 2);
    w.put(ONE_PIXEL[1], 3);
    at.becomes(KEY, w, all);

    // Where the pixel's own cell is worked out: before the first slices, and before the march. The
    // number of cells is in SGPRs there, that cell's place in VGPRs before they are made whole.
    for (at, cells, places) in [(At(0x7a0, [0x7E2A_0F16]), [8, 9], None), (At(0x1e10, [0x7E5A_0F29]), [0, 1], Some([40, 41]))] {
        let mut w = Words::default();
        w.own(&at.1);
        for n in 0..2 {
            const OWN: u32 = 206;
            const FIRST: u32 = 207;
            const BEHIND: u32 = 208;
            const LAST: u32 = 209;
            match places {
                Some(places) => w.op(TO_WHOLE, OWN, v(places[n]), 0),
                None => w.put(OWN, v([20, 21][n])),
            }
            // (Worked out the same way for the end of a group and the beginning of the next: no cell is
            // left out, and none has two.)
            w.op(AND, FIRST, v(PIXEL[n]), WHOLE_EIGHTS);
            w.op(ADD_WHOLE, BEHIND, v(FIRST), whole(8));
            for edge in [FIRST, BEHIND] {
                w.op(TO_FLOAT, edge, v(edge), 0);
                w.op(MUL, edge, v(edge), v(ONE_PIXEL[n]));
                w.op(MUL, edge, v(edge), cells[n]);
                w.op(ADD, edge, v(edge), MINUS_HALF);
                w.op(CEIL, edge, v(edge), 0);
            }
            w.op(ADD, LAST, v(BEHIND), MINUS_ONE);
            // (A group without a cell's middle writes the pixel's own, as the title does.)
            w.op(AT_LEAST, MASK, v(LAST), v(FIRST));
            for (to, edge) in CELLS[n].into_iter().zip([FIRST, LAST]) {
                w.op(TO_WHOLE, to, v(edge), 0);
                w.choose(to, MASK, v(to), v(OWN));
            }
        }
        at.becomes(KEY, w, all);
    }

    // The writes: light and haze, by a cell's place in three VGPRs, of which the last is the slice.
    let mut stores = |at: usize, was: &[u32], [light, haze]: [u32; 2], slice: u32| {
        let mut w = Words::default();
        for y in CELLS[1] {
            for x in CELLS[0] {
                for (data, view) in [(light, 8 >> 2), (haze, 16 >> 2)] {
                    w.own(&[0xF020_1F12, view << 16 | data << 8 | x, slice << 8 | y]);
                }
            }
        }
        let (program, len, fnv) = KEY;
        all.push(Added { program, len, fnv, at, was: was.to_vec(), words: w.0 });
    };
    stores(0x7e8, &[0xF020_1F10, 0x0002_1914, 0xF020_1F10, 0x0004_1D14], [25, 29], 22);
    stores(0x2e94, &[0xF020_1F12, 0x0002_492C, 0x0000_402D, 0xF020_1F12, 0x0004_4D2C, 0x0000_402D], [73, 77], 64);
    stores(0x32ac, &[0xF020_1F12, 0x0002_0E2C, 0x0000_012D, 0xF020_1F12, 0x0004_122C, 0x0000_012D], [14, 18], 1);
    stores(0x374c, &[0xF020_1F12, 0x0002_0B2C, 0x0000_012D, 0xF020_1F12, 0x0004_0F2C, 0x0000_012D], [11, 15], 1);

    // The sums over a group: of a step of the march, of what left it, and of all at its end. In front of
    // them the six values (light, then haze) are looked at, and the sums read copies that are nought where
    // one is no number. (The first slices have sums of noughts and ones.)
    const COPIES: u32 = 220;
    const COUNTED: u32 = 226;
    const FREE: [u32; 2] = [227, 228];
    // The upper half of 1.0 in 64 bits, which is 1.875 in 32.
    const ONE_ABOVE: f32 = 1.875;
    struct Sums<const N: usize> {
        before: At<N>,
        values: [u32; 6],
        /// `v_cndmask_b32 v2, 0, value, s[mask:mask+1]` of each, and the mask.
        read: [(usize, u32); 6],
        /// `v_mov_b32 v[to], 1.0` (the upper half of one of 64 bits): what is counted.
        count: (usize, u32),
    }
    fn good_ones<const N: usize>(s: &Sums<N>, all: &mut Vec<Added>) {
        let (program, len, fnv) = KEY;
        let mut w = Words::default();
        w.own(&s.before.1);
        w.all_numbers(&s.values, FREE);
        for (copy, value) in (COPIES..).zip(s.values) {
            w.choose(copy, MASK, v(value), NONE);
        }
        w.with(CHOOSE, COUNTED, NONE, ONE_ABOVE, MASK);
        s.before.becomes(KEY, w, all);
        for ((copy, value), (at, mask)) in (COPIES..).zip(s.values).zip(s.read) {
            let of = |from: u32| vec![0xD501_0002, NONE | v(from) << 9 | mask << 18];
            all.push(Added { program, len, fnv, at, was: of(value), words: of(copy) });
        }
        let (at, to) = s.count;
        let was = vec![0x7E00_0200 | to << 17 | LITERAL, ONE_ABOVE.to_bits()];
        all.push(Added { program, len, fnv, at, was, words: vec![0x7E00_0200 | to << 17 | v(COUNTED), super::S_NOP] });
    }
    good_ones(&Sums {
        before: At(0x2abc, [0xD54B_0045, 0x0422_8149]),
        values: [72, 70, 71, 66, 67, 68],
        read: [(0x2acc, 6), (0x2b20, 6), (0x2b74, 6), (0x2ca0, 8), (0x2cf4, 8), (0x2d48, 8)],
        count: (0x2bc4, 65),
    }, all);
    good_ones(&Sums {
        before: At(0x2ecc, [0xBE86_047E]),
        values: [41, 40, 38, 43, 42, 39],
        read: [(0x2ee0, 2), (0x2f34, 2), (0x2f88, 2), (0x30bc, 2), (0x3110, 2), (0x3164, 2)],
        count: (0x2fd8, 1),
    }, all);
    good_ones(&Sums {
        before: At(0x3358, [0x564C_2000]),
        values: [41, 40, 38, 43, 42, 39],
        read: [(0x3364, 2), (0x33b8, 2), (0x340c, 2), (0x3540, 2), (0x3594, 2), (0x35e8, 2)],
        count: (0x345c, 1),
    }, all);

    // The means as they are written: the last of the six (`v_mul_legacy_f32`), and one by the count, which
    // has no end where nothing was counted.
    for (at, light, haze, share) in [
        (At(0x2e54, [0x0E9E_8011]), [73, 74, 75], [77, 78, 79], 64),
        (At(0x3274, [0x0E28_220F]), [14, 15, 16], [18, 19, 20], 17),
        (At(0x3714, [0x0E22_1C15]), [11, 12, 13], [15, 16, 17], 14),
    ] {
        let mut w = Words::default();
        w.own(&at.1);
        w.guard(&light, None, NONE, FREE);
        w.guard(&haze, Some(share), ONE, FREE);
        at.becomes(KEY, w, all);
    }
    // And the pictures: the pixel's light, its haze, and how far it is.
    let at = At(0x3810, [0x0E1C_4C20]);
    let mut w = Words::default();
    w.own(&at.1);
    w.guard(&[12, 13, 14, 8], None, NONE, FREE);
    w.guard(&[16, 17, 18], None, ONE, FREE);
    at.becomes(KEY, w, all);
}
