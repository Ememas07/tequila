//! The code [`super::added`] puts behind programs: where it goes, and what it works out. (The programs themselves
//! are the game's: these run the added words alone, on numbers.)
use std::collections::BTreeMap;

use super::{Added, S_NOP, add_code, added};

fn all() -> Vec<Added> {
    added::made(true, true, true)
}

/// A program of the right length with the words an entry looks for.
fn program(entries: &[&Added]) -> Vec<u8> {
    let mut code: Vec<u8> = std::iter::repeat_n(S_NOP.to_le_bytes(), entries[0].len / 4).flatten().collect();
    for a in entries {
        let was: Vec<u8> = a.was.iter().flat_map(|w| w.to_le_bytes()).collect();
        code[a.at..a.at + was.len()].copy_from_slice(&was);
    }
    code
}

fn by_program(all: &[Added]) -> BTreeMap<u64, Vec<&Added>> {
    let mut out = BTreeMap::<u64, Vec<&Added>>::new();
    all.iter().for_each(|a| out.entry(a.program).or_default().push(a));
    out
}

fn word(code: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(*code[at..].first_chunk().unwrap())
}

/// Where an `s_branch` at `at` goes.
fn goes(code: &[u8], at: usize) -> usize {
    let word = word(code, at);
    assert_eq!(word >> 16, 0xBF82, "{at:#x}");
    (at as i64 + 4 + 4 * i64::from(word as u16 as i16)) as usize
}

#[test]
fn code_is_added_behind_the_program_and_nothing_else_moves() {
    let all = all();
    let programs = by_program(&all);
    assert_eq!(programs.len(), 15);
    for (hash, entries) in &programs {
        let before = program(entries);
        let mut code = before.clone();
        add_code(&mut code, entries);
        let mut end = before.len();
        for a in entries {
            let back = a.at + 4 * a.was.len();
            if a.words.len() == a.was.len() {
                assert!(a.words.iter().enumerate().all(|(n, w)| word(&code, a.at + 4 * n) == *w));
                continue;
            }
            assert_eq!(goes(&code, a.at), end, "{hash:016x}");
            assert!((a.at + 4..back).step_by(4).all(|at| word(&code, at) == S_NOP));
            assert!(a.words.iter().enumerate().all(|(n, w)| word(&code, end + 4 * n) == *w));
            end += 4 * a.words.len();
            assert_eq!(goes(&code, end), back);
            end += 4;
        }
        assert_eq!(code.len(), end);
        // The rest is as it was.
        let mut rest = code[..before.len()].to_vec();
        for a in entries {
            let to = a.at + 4 * a.was.len();
            rest[a.at..to].copy_from_slice(&before[a.at..to]);
        }
        assert_eq!(rest, before);
        // One other word at any of the places, and none of it is done.
        for a in entries {
            let mut other = before.clone();
            other[a.at] ^= 1;
            let as_it_was = other.clone();
            add_code(&mut other, entries);
            assert_eq!(other, as_it_was);
        }
    }
}

#[test]
fn a_switch_leaves_out_its_programs() {
    let of = |windows, still, cells| by_program(&added::made(windows, still, cells)).len();
    assert_eq!([of(true, false, false), of(false, true, false), of(false, false, true), of(false, false, false)], [13, 1, 1, 0]);
}

/// The registers, as numbers' bits, and what the added words do to them.
#[derive(Default)]
struct Run {
    v: BTreeMap<u32, u32>,
    s: BTreeMap<u32, u32>,
    /// Instructions of the title's in between that are not done here.
    passed: usize,
}

impl Run {
    fn get(&self, from: u32, literal: u32) -> u32 {
        match from {
            256.. => *self.v.get(&(from - 256)).unwrap_or_else(|| panic!("v{} is read before it is there", from - 256)),
            0..=127 => *self.s.get(&from).unwrap_or_else(|| panic!("s{from} is read before it is there")),
            128..=192 => from - 128,
            193..=208 => (192 - from as i32) as u32,
            240..=247 => [0.5f32, -0.5, 1.0, -1.0, 2.0, -2.0, 4.0, -4.0][from as usize - 240].to_bits(),
            255 => literal,
            _ => panic!("source {from}"),
        }
    }

    /// Does the VOP3 instructions among `words`; the others are passed over by their length.
    fn go(&mut self, words: &[u32]) {
        let mut at = 0;
        while at < words.len() {
            let w = words[at];
            if w >> 26 != 0x35 {
                self.passed += 1;
                at += match w >> 26 {
                    0x3D | 0x37 | 0x38 => 2,
                    0x3C => 2 + (w >> 1 & 3) as usize,
                    _ => 1,
                };
                continue;
            }
            let more = words[at + 1];
            let [a, b, c] = [more & 0x1FF, more >> 9 & 0x1FF, more >> 18 & 0x1FF];
            assert_eq!(more >> 27, 0, "no signs are turned by bits here");
            let has = [a, b, c].contains(&255);
            let literal = if has { words[at + 2] } else { 0 };
            at += 2 + usize::from(has);
            let (op, to) = (w >> 16 & 0x3FF, w & 0xFF);
            let bits = |from: u32| self.get(from, literal);
            let f = |from: u32| f32::from_bits(bits(from));
            let out = match op {
                0x14b => f(a).mul_add(f(b), f(c)).to_bits(),
                0x103 => (f(a) + f(b)).to_bits(),
                0x108 => (f(a) * f(b)).to_bits(),
                0x101 => if bits(c) != 0 { bits(b) } else { bits(a) },
                0x11b => bits(a) & bits(b),
                0x114 => bits(a).max(bits(b)),
                0x125 => bits(a).wrapping_add(bits(b)),
                0x181 => bits(a),
                0x186 => (bits(a) as f32).to_bits(),
                0x187 => f(a) as u32,
                0x1a2 => f(a).ceil().to_bits(),
                0x1aa => (1.0 / f(a)).to_bits(),
                0x1b3 => f(a).sqrt().to_bits(),
                0x001 => u32::from(f(a) < f(b)),
                0x002 => u32::from(f(a) == f(b)),
                0x004 => u32::from(f(a) > f(b)),
                0x006 => u32::from(f(a) >= f(b)),
                0x0c5 => u32::from(bits(a) != bits(b)),
                _ => panic!("operation {op:#x}"),
            };
            let held = |bits: u32| if w & 0x8000 != 0 { f32::from_bits(bits).max(0.0).min(1.0).to_bits() } else { bits };
            if op < 0x100 {
                assert_eq!(to, 100, "a mask of the program's");
                self.s.insert(to, out);
            } else {
                self.v.insert(to, held(out));
            }
        }
    }

    fn at(&self, v: u32) -> f32 {
        f32::from_bits(self.v[&v])
    }
}

/// CS_TV_Tiled.
const WATER: u64 = 0x5dc3_b259_8662_2949;

#[test]
fn only_free_registers_and_the_named_ones_are_written() {
    let all = all();
    let last = |program: u64| all.iter().filter(|a| a.program == program).max_by_key(|a| a.at).unwrap();
    // The means and the pixel's own that the water's program is about to write, and what it works out where the first sums begin.
    let named = |at: usize| -> &[u32] {
        match at {
            0x2abc => &[69],
            0x2e54 => &[73, 74, 75, 77, 78, 79],
            0x3274 => &[14, 15, 16, 18, 19, 20],
            0x3714 => &[11, 12, 13, 15, 16, 17],
            0x3810 => &[12, 13, 14, 8, 16, 17, 18],
            _ => &[],
        }
    };
    for a in all.iter().filter(|a| a.was.len() < 3 && a.words.len() > a.was.len()) {
        let water = a.program == WATER;
        let mut at = 0;
        while at < a.words.len() {
            let w = a.words[at];
            if w >> 26 != 0x35 {
                at += if w >> 26 == 0x3D { 2 } else { 1 };
                continue;
            }
            let (op, to) = (w >> 16 & 0x3FF, w & 0xFF);
            // (Only the last part of a window's hands something on: the light, the pane's own and how open it is.)
            assert!(op < 0x100 || to >= 200 || if water { named(a.at).contains(&to) } else { std::ptr::eq(a, last(a.program)) }, "{:016x} {:#x}: v{to}", a.program, a.at);
            at += 2 + usize::from([0, 9, 18].iter().any(|s| a.words[at + 1] >> s & 0x1FF == 255));
        }
    }
}

// What the title does with a pane's value: what a curtain lets through, how open it is, the pane's own light.
fn curve(p: f32, curtain: Option<f32>) -> [f32; 3] {
    let sat = |x: f32| x.clamp(0.0, 1.0);
    const LIMIT: f32 = 0.156_862_75;
    let through = if p < LIMIT {
        1.0 - 0.9 * sat(6.375 * p)
    } else if p > LIMIT {
        0.1 - 0.1 * sat((p - LIMIT) * 1.186_046_5)
    } else {
        1.0
    };
    let own = sat((p - 0.196_07) * 1.243_889_5);
    let own = if p > 0.098_039_22 && p < 0.176_470_6 { own + 0.4 } else { own };
    [curtain.filter(|_| p > 0.05).map_or(1.0, |most| most * through), sat(1.0 - p), own]
}

#[test]
fn a_window_is_the_mean_of_its_places() {
    let all = all();
    for (hash, entries) in by_program(&all).into_iter().filter(|p| p.1.len() == 4 && p.1[0].was.len() == 3) {
        let last = entries.iter().max_by_key(|a| a.at).unwrap();
        let open = entries.iter().filter(|a| a.at < last.at).max_by_key(|a| a.at).unwrap();
        let (open, own) = (open.was[0] >> 17 & 0xFF, last.was[0] >> 17 & 0xFF);
        // (The light is the first of the two that are chosen at the end; the pane's own comes second.)
        let light = last.words.iter().zip(last.words.iter().skip(1)).filter(|(w, _)| **w >> 16 == 0xD501).map(|(w, _)| w & 0xFF).find(|to| *to < 200).unwrap();
        let run = |places: [f32; 4], value: f32, pane: f32, curtain: Option<f32>, says: f32, seen: bool| {
            let mut run = Run::default();
            for (n, p) in (200..).zip(places) {
                run.v.insert(n, p.to_bits());
            }
            let title = curve(pane, curtain);
            for (at, x) in [(204, value), (205, pane), (206, f32::from(curtain.is_some())), (207, f32::from(seen)), (light, title[0]), (open, if seen { title[1] } else { 0.0 }), (own, title[2])] {
                run.v.insert(at, x.to_bits());
            }
            // (s100: what the constants say, read by the instructions that are passed over.)
            run.s.insert(100, says.to_bits());
            run.go(&last.words);
            assert!(run.passed > 0);
            [light, open, own].map(|v| run.at(v))
        };
        let near = |a: [f32; 3], b: [f32; 3], what: &str| assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 2e-6), "{hash:016x} {what}: {a:?} {b:?}");
        // (What the constants say for a pane that is no curtain is nobody's: it may be no number.)
        for (curtain, says) in [(None, 0.7), (None, f32::INFINITY), (None, f32::NEG_INFINITY), (None, f32::NAN), (Some(0.35), 0.35)] {
            // A pane that is the same all over is as the title has it.
            for n in 0..=255 {
                let p = n as f32 / 255.0;
                let title = curve(p, curtain);
                let now = run([p; 4], p, p, curtain, says, true);
                // (Of a solid one nothing is seen through, and the two others do not matter.)
                if n == 255 { assert!(now[1] == 0.0) } else { near(now, title, "even") }
            }
            // Slats: the light of the room is the mean of what each place lets in.
            let places = [0.0, 1.0, 0.1, 0.5];
            let each = places.map(|p| curve(p, curtain));
            let mean = |of: &dyn Fn(&[f32; 3]) -> f32| each.iter().map(of).sum::<f32>() / 4.0;
            let now = run(places, 0.3, 0.3, curtain, says, true);
            near([now[0] * now[1], now[0] * now[1] * now[2], now[1]], [mean(&|e| e[0] * e[1]), mean(&|e| e[0] * e[1] * e[2]), mean(&|e| e[1])], "slats");
            // A frosted pane's value is from a blurred level: it stays that.
            near(run(places, 0.3, 0.6, curtain, says, true), curve(0.6, curtain), "frosted");
            // One that is not to be seen into stays shut.
            let shut = run(places, 0.3, 0.3, curtain, says, false);
            assert!(shut[1] == 0.0 && shut.iter().all(|x| x.is_finite()));
        }
    }
}

#[test]
fn waves_of_a_step_or_two_are_none_and_damp_ground_is_as_it_was() {
    let all = added::made(false, true, false);
    let [a] = &all[..] else { panic!("one place") };
    let facing = |x: f32, y: f32| {
        let mut run = Run::default();
        run.v.insert(3, x.to_bits());
        // (The first is the title's own: v7 = 0.000488400517 * v7 - 1.)
        run.v.insert(7, ((y + 1.0) / 0.000_488_400_5).to_bits());
        run.go(&a.words);
        [run.at(3), run.at(7)]
    };
    let step = 1.0 / 2047.5;
    for n in 0..64 {
        let way = n as f32 * std::f32::consts::TAU / 64.0;
        let of = |steps: f32| facing(way.cos() * steps * step, way.sin() * steps * step);
        let long = |[x, y]: [f32; 2]| x.hypot(y) / step;
        assert!([0.0, 0.5, 1.5, 2.9].iter().all(|&steps| long(of(steps)) < 1e-3));
        assert!([12.1, 40.0, 500.0].iter().all(|&steps| (long(of(steps)) - steps).abs() < 0.01));
        // Between, more never comes out as less.
        let between: Vec<_> = (0..=100).map(|n| long(of(3.0 + 0.09 * n as f32))).collect();
        assert!(between.windows(2).all(|w| w[1] >= w[0] - 1e-3));
    }
}

/// What is no number or has no end.
const NONE: [f32; 4] = [f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
/// Numbers, some of them hard to tell from those.
const SOME: [f32; 6] = [0.0, -0.0, 1.0e-42, 0.35, -7.0, f32::MAX];

#[test]
fn a_pixel_without_a_number_is_left_out_of_the_waters_sums() {
    let all = added::made(false, false, true);
    let places = [(0x2abc, [72, 70, 71, 66, 67, 68]), (0x2ecc, [41, 40, 38, 43, 42, 39]), (0x3358, [41, 40, 38, 43, 42, 39])];
    let of = |word: u32| word >> 9 & 0xFF;
    for (n, (at, values)) in places.into_iter().enumerate() {
        let a = all.iter().find(|a| a.at == at).unwrap();
        let until = places.get(n + 1).map_or(usize::MAX, |p| p.0);
        // What the sums read in place of the values, in the order of the program, and what is counted.
        let (read, count): (Vec<_>, Vec<_>) = all.iter().filter(|b| b.at > at && b.at < until && b.words.len() == b.was.len()).partition(|b| b.was[0] == 0xD501_0002);
        assert_eq!(read.iter().map(|b| of(b.was[1])).collect::<Vec<_>>(), values);
        assert!(read.iter().all(|b| b.words[0] == b.was[0] && (b.words[1] ^ b.was[1]) & !(0xFF << 9) == 0));
        let copies: Vec<u32> = read.iter().map(|b| of(b.words[1])).collect();
        let [count] = count[..] else { panic!("one count") };
        assert_eq!((count.was[0] & 0xFE01_FFFF, count.was[1]), (0x7E00_02FF, 0x3FF0_0000));
        let counted = count.words[0] & 0xFF;
        assert_eq!(count.words[0] >> 8 & 1, 1);
        let run = |pixel: [f32; 6]| {
            let mut run = Run::default();
            values.iter().zip(pixel).for_each(|(v, x)| _ = run.v.insert(*v, x.to_bits()));
            // (Behind the title's own.)
            run.go(&a.words[a.was.len()..]);
            // The pixel's own values stay: the next step goes on with them.
            assert!(values.iter().zip(pixel).all(|(v, x)| run.v[v] == x.to_bits()));
            (copies.iter().map(|c| run.v[c]).collect::<Vec<_>>(), run.v[&counted])
        };
        assert_eq!(run(SOME), (SOME.map(f32::to_bits).to_vec(), 0x3FF0_0000));
        for bad in NONE {
            for n in 0..6 {
                let mut pixel = SOME;
                pixel[n] = bad;
                assert_eq!(run(pixel), (vec![0; 6], 0), "{at:#x}: {pixel:?}");
            }
        }
    }
}

#[test]
fn what_is_no_number_is_written_as_no_light_and_clear_water() {
    let all = added::made(false, false, true);
    let places: [(usize, &[u32], [u32; 3], Option<u32>); 4] = [
        (0x2e54, &[73, 74, 75], [77, 78, 79], Some(64)),
        (0x3274, &[14, 15, 16], [18, 19, 20], Some(17)),
        (0x3714, &[11, 12, 13], [15, 16, 17], Some(14)),
        (0x3810, &[12, 13, 14, 8], [16, 17, 18], None),
    ];
    for (at, light, haze, share) in places {
        let a = all.iter().find(|a| a.at == at).unwrap();
        let run = |of: &dyn Fn(u32) -> f32| {
            let mut run = Run::default();
            for &v in light.iter().chain(&haze).chain(&share) {
                run.v.insert(v, of(v).to_bits());
            }
            run.go(&a.words[1..]);
            run
        };
        for x in SOME {
            let run = run(&|_| x);
            assert!(light.iter().chain(&haze).all(|v| run.v[v] == x.to_bits()), "{at:#x}: {x}");
        }
        for bad in NONE {
            for &one in light.iter().chain(&haze) {
                let run = run(&|v| if v == one { bad } else { 0.35 });
                let other = if haze.contains(&one) { 1.0 } else { 0.0 };
                assert!(light.iter().chain(&haze).all(|&v| run.at(v) == if v == one { other } else { 0.35 }), "{at:#x}: v{one}");
            }
            // A mean of no pixel: nought by one by nought is nought to the title.
            if let Some(share) = share {
                let run = run(&|v| if v == share { bad } else { 0.0 });
                assert!(light.iter().all(|&v| run.at(v) == 0.0) && haze.iter().all(|&v| run.at(v) == 1.0));
            }
        }
    }
}

/// Each cell of the volumes has one group of 8 pixels that writes it, whatever the size of the picture.
#[test]
fn every_cell_has_one_group() {
    let all = added::made(false, false, true);
    for at in [0x7a0, 0x1e10] {
        let a = all.iter().find(|a| a.at == at).unwrap();
        // (Behind the title's own first word.)
        for (pixels, cells) in [(960, 160), (540, 90), (1280, 214), (720, 120), (1920, 320), (1707, 285), (853, 143), (1280, 160), (1080, 180), (480, 80), (640, 107)] {
            for (way, first) in [("across", 200), ("down", 202)] {
                let mut written = vec![0u32; cells + 2];
                for group in 0..(pixels as u32).div_ceil(8) {
                    let pixel_of = |p: u32| {
                        let mut run = Run::default();
                        let part = 1.0 / pixels as f32;
                        for to in [6, 7] {
                            run.v.insert(to, p);
                        }
                        for to in [204, 205] {
                            run.v.insert(to, part.to_bits());
                        }
                        for to in [0, 1, 8, 9] {
                            run.s.insert(to, (cells as f32).to_bits());
                        }
                        let place = (p as f32 + 0.5) * part * cells as f32;
                        for to in [20, 21] {
                            run.v.insert(to, place as u32);
                        }
                        for to in [40, 41] {
                            run.v.insert(to, place.to_bits());
                        }
                        run.go(&a.words[1..]);
                        [run.v[&first], run.v[&(first + 1)]]
                    };
                    let [from, to] = pixel_of(8 * group);
                    assert!(from <= to && to - from < 2);
                    // (With cells as wide as a group or wider some have none and write the pixel's own.)
                    for cell in from..=to {
                        written[cell as usize] += 1;
                    }
                    // Whichever pixel of the group is chosen.
                    if pixels / cells < 8 {
                        assert_eq!(pixel_of(8 * group + 7), [from, to]);
                    }
                }
                assert!(written[..cells].iter().all(|n| *n == 1), "{pixels} pixels, {cells} cells {way}: {written:?}");
            }
        }
    }
}
