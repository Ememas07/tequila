//! The lamps that light what the bounced rays hit (`LARP_PT_BOUNCE_LAMPS`, off by default).
//!
//! The title's probes hold the light that surfaces throw back, not what a lamp sends to a surface itself, so a street that a lamp off the picture
//! lights gave the bounce only a part of its light. The title's own list of lamps ([`super::lights`]) knows them all. A few are chosen here on the
//! processor, by how much light they bring and how large a part of the surroundings they reach, wherever the camera looks: turning it changes nothing.
//! `LampAt` in pt_gi_contact.hlsl then takes the brightest one at each point, with one ray.
//!
//! Steady from frame to frame: a lamp that is in stays in until another is clearly stronger, and each comes and goes in even steps. Nothing is drawn by lot.
use super::lights::{PcLightFrame, PcLightRecord};

/// So many the program reads (`LAMPS_MOST`): those that are in, and those on their way out.
pub(super) const MOST: usize = 24;
const CHOSEN: usize = 16;
/// How much of a lamp comes or goes in a frame.
const STEP: f32 = 1.0 / 8.0;
/// So many times stronger another lamp has to be to take the place of one that is in.
const KEEPS: f32 = 1.5;
/// Frames without a list that change nothing: the title may leave one out.
const HOLDS: u32 = 4;

/// Words before the lamps (the first is how many there are), and words of each.
const HEAD: usize = 4;
const LAMP: usize = 16;
pub(super) const WORDS: usize = HEAD + LAMP * MOST;

#[derive(Clone, Copy, Debug)]
struct Lamp {
    /// Its place in the world.
    at: [f64; 3],
    of: PcLightRecord,
    share: f32,
    wanted: bool,
}

/// The lamps of one view, from frame to frame.
#[derive(Clone, Debug, Default)]
pub(super) struct Choice {
    lamps: Vec<Lamp>,
    frame: Option<u64>,
    missing: u32,
}

fn id(record: &PcLightRecord) -> u32 {
    record.meta[2]
}

/// What a lamp is worth here: its light, times the part of the surroundings that it reaches. 0: it reaches nothing that a ray can hit.
fn worth(record: &PcLightRecord, apart: f64, near_radius: f32) -> f32 {
    let [r, g, b, power] = record.rgb_intensity;
    let radius = record.pos_radius[3];
    let bright = (0.2126 * r + 0.7152 * g + 0.0722 * b) * power;
    let apart = apart as f32;
    if !(bright > 0.0) || !bright.is_finite() || !(radius > 0.0) || !radius.is_finite() || !(apart - radius < near_radius) {
        return 0.0;
    }
    let part = radius / apart.max(radius);
    bright * part * part
}

impl Choice {
    /// Goes on by one frame. `list`: the title's lamps, if there is a list of this frame.
    pub(super) fn follow(&mut self, list: Option<&PcLightFrame>, now: u64, eye: [f32; 3], near_radius: f32) {
        if self.frame.replace(now) == Some(now) {
            return;
        }
        let Some(list) = list.filter(|l| l.frame == now) else {
            self.missing = self.missing.saturating_add(1);
            if self.missing > HOLDS {
                self.lamps.iter_mut().for_each(|l| l.wanted = false);
                self.step();
            }
            return;
        };
        self.missing = 0;
        let place = |r: &PcLightRecord| -> [f64; 3] {
            std::array::from_fn(|i| f64::from(list.camera_origin[i]) + f64::from(r.pos_radius[i]))
        };
        let mut offers: Vec<(f32, usize)> = Vec::new();
        for lamp in &mut self.lamps {
            // (One that is gone from the list keeps what it was while it goes.)
            lamp.wanted = false;
        }
        for (n, record) in list.records.iter().enumerate() {
            let at = place(record);
            let apart = (0..3).map(|i| (at[i] - f64::from(eye[i])).powi(2)).sum::<f64>().sqrt();
            let mut worth = worth(record, apart, near_radius);
            if let Some(lamp) = self.lamps.iter_mut().find(|l| id(&l.of) == id(record)) {
                (lamp.at, lamp.of) = (at, *record);
                worth *= KEEPS;
            }
            if worth > 0.0 {
                offers.push((worth, n));
            }
        }
        // (Lamps that are worth the same: the number decides, not the place in the list.)
        let order = |a: &(f32, usize), b: &(f32, usize)| {
            b.0.total_cmp(&a.0).then_with(|| id(&list.records[a.1]).cmp(&id(&list.records[b.1])))
        };
        if offers.len() > CHOSEN {
            offers.select_nth_unstable_by(CHOSEN - 1, order);
            offers.truncate(CHOSEN);
        }
        offers.sort_unstable_by(order);
        for &(_, n) in &offers {
            let record = &list.records[n];
            if let Some(lamp) = self.lamps.iter_mut().find(|l| id(&l.of) == id(record)) {
                lamp.wanted = true;
            } else if self.lamps.len() < MOST {
                self.lamps.push(Lamp { at: place(record), of: *record, share: 0.0, wanted: true });
            }
        }
        self.lamps.sort_unstable_by_key(|l| id(&l.of));
        self.step();
    }

    fn step(&mut self) {
        for lamp in &mut self.lamps {
            lamp.share = (lamp.share + if lamp.wanted { STEP } else { -STEP }).clamp(0.0, 1.0);
        }
        self.lamps.retain(|l| l.wanted || l.share > 0.0);
    }

    /// The words for the program, around that eye. `None`: no lamp is in.
    pub(super) fn words(&self, eye: [f32; 3]) -> Option<[u32; WORDS]> {
        if self.lamps.is_empty() {
            return None;
        }
        let mut words = [0; WORDS];
        words[0] = self.lamps.len().min(MOST) as u32;
        for (lamp, to) in self.lamps.iter().zip(words[HEAD..].as_chunks_mut::<LAMP>().0) {
            let from: [f32; 3] = std::array::from_fn(|i| (lamp.at[i] - f64::from(eye[i])) as f32);
            let of = &lamp.of;
            let [r, g, b, power] = of.rgb_intensity;
            let light = power * lamp.share;
            let all = [
                [from[0], from[1], from[2], of.pos_radius[3]],
                of.dir_cos_outer,
                [r * light, g * light, b * light, of.basis_inv_width[3]],
                of.clip_plane,
            ];
            for (word, value) in to.iter_mut().zip(all.as_flattened()) {
                *word = value.to_bits();
            }
        }
        Some(words)
    }
}

#[cfg(test)]
mod tests {
    use super::super::lights::{PC_LIGHT_TYPE_SPOT, eval_attenuation};
    use super::*;

    fn lamp(id: u32, x: f32, power: f32) -> PcLightRecord {
        PcLightRecord {
            pos_radius: [x, 0.0, 6.0, 12.0],
            dir_cos_outer: [0.0, 0.0, -1.0, 0.3],
            basis_inv_width: [1.0, 0.0, 0.0, 2.0],
            rgb_intensity: [1.0, 0.5, 0.25, power],
            clip_plane: [0.0, 0.0, 1.0, 9.0],
            meta: [PC_LIGHT_TYPE_SPOT, 2, id, 255],
        }
    }

    fn list(frame: u64, records: Vec<PcLightRecord>) -> PcLightFrame {
        PcLightFrame { frame, records, ..Default::default() }
    }

    fn ids(choice: &Choice) -> Vec<u32> {
        choice.lamps.iter().map(|l| id(&l.of)).collect()
    }

    #[test]
    fn a_still_street_gives_the_same_words_in_each_frame() {
        let street: Vec<_> = (1..60).map(|n| lamp(n, n as f32 * 7.0, 100.0)).collect();
        let mut choice = Choice::default();
        let mut last = None;
        for frame in 1..40 {
            // The title gives its lamps in another order each time.
            let mut now = street.clone();
            now.rotate_left(frame as usize % 59);
            choice.follow(Some(&list(frame, now)), frame, [0.0; 3], 250.0);
            let words = choice.words([0.0; 3]);
            if frame > 9 {
                assert_eq!(words, last, "{frame}");
            }
            last = words;
        }
        assert_eq!(ids(&choice), (1..=CHOSEN as u32).collect::<Vec<_>>());
    }

    #[test]
    fn a_lamp_comes_and_goes_in_steps_and_the_nearly_equal_do_not_change_places() {
        let mut choice = Choice::default();
        let share = |choice: &Choice, of: u32| choice.lamps.iter().find(|l| id(&l.of) == of).map(|l| l.share);
        choice.follow(Some(&list(1, vec![lamp(5, 0.0, 10.0)])), 1, [0.0; 3], 250.0);
        assert_eq!(share(&choice, 5), Some(STEP));
        // The same frame again (a second view of it) is not a step.
        choice.follow(Some(&list(1, vec![lamp(5, 0.0, 10.0)])), 1, [0.0; 3], 250.0);
        assert_eq!(share(&choice, 5), Some(STEP));
        for frame in 2..12 {
            choice.follow(Some(&list(frame, vec![lamp(5, 0.0, 10.0)])), frame, [0.0; 3], 250.0);
        }
        assert_eq!(share(&choice, 5), Some(1.0));
        // A frame or two without a list, and one that is old, change nothing.
        choice.follow(None, 12, [0.0; 3], 250.0);
        choice.follow(Some(&list(11, vec![])), 13, [0.0; 3], 250.0);
        assert_eq!(share(&choice, 5), Some(1.0));
        // Gone from the list: out in steps, never at once.
        let mut before = 1.0;
        for frame in 14..21 {
            choice.follow(Some(&list(frame, vec![])), frame, [0.0; 3], 250.0);
            let now = share(&choice, 5).unwrap();
            assert_eq!(before - now, STEP);
            before = now;
        }
        choice.follow(Some(&list(21, vec![])), 21, [0.0; 3], 250.0);
        assert_eq!(share(&choice, 5), None);

        // Full of lamps: one that is a little stronger stays out, one that is much stronger comes in.
        let mut choice = Choice::default();
        let full: Vec<_> = (1..=CHOSEN as u32).map(|n| lamp(n, 0.0, 10.0)).collect();
        for (frame, power, is_in) in [(1, 0.0, false), (2, 12.0, false), (3, 30.0, true)] {
            let mut now = full.clone();
            now.push(lamp(99, 0.0, power));
            choice.follow(Some(&list(frame, now)), frame, [0.0; 3], 250.0);
            assert_eq!(ids(&choice).contains(&99), is_in, "{power}");
        }
        assert!(choice.lamps.len() <= MOST);
    }

    #[test]
    fn lamps_behind_the_camera_count_and_those_out_of_reach_do_not() {
        let mut choice = Choice::default();
        let all = vec![lamp(1, -30.0, 10.0), lamp(2, 30.0, 10.0), lamp(3, 900.0, 1e6), lamp(4, 5.0, f32::NAN)];
        choice.follow(Some(&list(1, all)), 1, [0.0; 3], 250.0);
        assert_eq!(ids(&choice), [1, 2]);
        assert!(Choice::default().words([0.0; 3]).is_none());
        // Without lists for long: nothing stays behind.
        for frame in 2..20 {
            choice.follow(None, frame, [0.0; 3], 250.0);
        }
        assert!(choice.words([0.0; 3]).is_none());
    }

    /// `LampAt`, worked out from the words, is the light the title's own rule gives.
    #[test]
    fn the_words_say_what_the_title_does() {
        let record = lamp(7, 1.0, 40.0);
        let mut choice = Choice::default();
        for frame in 1..12 {
            let list = PcLightFrame { frame, camera_origin: [1000.0, -2000.0, 30.0], records: vec![record], ..Default::default() };
            choice.follow(Some(&list), frame, [1000.5, -2000.0, 31.0], 250.0);
        }
        let words = choice.words([1000.5, -2000.0, 31.0]).unwrap();
        assert_eq!(words[0], 1);
        let v = |i: usize| f32::from_bits(words[HEAD + i]);
        assert_eq!([v(0), v(1), v(2), v(3)], [0.5, 0.0, 5.0, 12.0]);
        let mut around = record;
        around.pos_radius = [v(0), v(1), v(2), v(3)];
        for p in [[0.0, 0.0, -1.0], [3.0, 1.0, 0.5], [-4.0, 2.0, 0.0], [20.0, 0.0, 0.0]] {
            let way = [v(0) - p[0], v(1) - p[1], v(2) - p[2]];
            let r2: f32 = way.iter().map(|x| x * x).sum();
            let got = if r2 < v(3) * v(3) {
                let u = r2 / (v(3) * v(3));
                let edge = (1.0 - u * u).clamp(0.0, 1.0);
                let along = (-(v(4) * way[0] + v(5) * way[1] + v(6) * way[2])).clamp(0.0, f32::MAX) / r2.sqrt();
                let c = ((along - v(7)) * v(11)).clamp(0.0, 1.0);
                let c2 = c * c;
                let cone = c * (c2 * c2 * (3.0 - 2.0 * c2) + c - c2);
                let cut = (v(15) - (v(12) * way[0] + v(13) * way[1] + v(14) * way[2])).clamp(0.0, 1.0);
                v(8) * edge * edge * cone * cut * cut
            } else {
                0.0
            };
            let want = eval_attenuation(&around, p);
            assert!((got - want).abs() <= 1e-4 * want.max(1.0), "{p:?}: {got} {want}");
        }
    }
}
