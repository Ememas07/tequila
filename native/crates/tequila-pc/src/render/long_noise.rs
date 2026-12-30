//! The number the engine's noise goes by runs on to 64 pictures.
//!
//! Whatever the engine thins out by dots (leaves' edges, the fade between two models, strands of hair, some shadows) goes by one noise, worked out in every
//! program from the pixel and a number of the picture. The programs take that number up to 64, but the engine counts to eight and begins again, for its own
//! smoothing over time looks at eight places in a pixel. DLSS has 32 or more, a multiple of eight: in each place it always meets the same dots, and they
//! stay in the picture. Reckoned for an even surface and a picture that stands still, a third of that is left with 64 (`they_leave_fewer_dots`).
//!
//! So the number goes on. Its lowest three bits stay the engine's, for some programs do every second pixel in turn, or every fourth. It stands in the
//! 2,048 bytes of the frame's numbers and is changed where the engine has written those and hands them over ([`super::buffers::Buffers::unlocked`]):
//! nothing for the card to do. The block is known by its words, which say the number in three ways; one that says something else is left alone.
//!
//! What reads it was looked through in the finished programs of the whole pack, 14,000 of them: each takes the number by a mask of 63 or less, as the seed
//! of a random number, or its rest by nine (one pixel in nine, or the rays' turn among 3x3). None finds a place in a table by the bare number.
//!
//! Some 200 programs take a pixel's turn among nine from the number and from the last two words, its place among 3x3, together. So these go on with it
//! ([`all`]). With eight pictures one turn of nine never comes to a pixel; with 64 each comes, after ten pictures at most. Were the last two words left
//! at the engine's count, it could take 22 (`each_pixel_has_each_of_its_nine_turns`). The words before them are of eight places, and stay.
//!
//! From larpsandwich_native (`long_noise.rs`, e73d19b, GPL-3.0-or-later), whose finding this is; how it counts, and the words behind the number, are done
//! anew.
//!
//! What the engine smooths over fewer pictures than 64 by itself drifts with it instead of standing still, and that is in what mirrors show too. So it is
//! done only with Max Ray Tracing, unless `LARP_LONG_NOISE=1` or `reflections.ini` ([`super::rr::switches`]) asks for it; `LARP_LONG_NOISE=0`: never.
use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

/// Bytes of the frame's numbers, and where the five words are.
pub(super) const BLOCK: u64 = 0x800;
pub(super) const AT: u64 = 0x5f0;
pub(super) type Words = [u32; 5];

/// The engine's count, and ours.
const SHORT: u32 = 8;
const LONG: u32 = 64;

/// The number, if the words behind it are it once more: as a place among 4x2 (its bits by turns), and among 3x3.
fn number([n, x, y, third, row]: Words) -> Option<u32> {
    (n < SHORT && x == (n & 1 | n >> 1 & 2) && y == (n >> 1 & 1) && third == n % 3 && row == n / 3).then_some(n)
}

/// The five words of a number up to 64. Each stays in the range the engine's has: a place among 4x2, and one among 3x3.
fn all(n: u32) -> Words {
    [n, n & 1 | n >> 1 & 2, n >> 1 & 1, n % 9 % 3, n % 9 / 3]
}

#[derive(Default)]
struct Count {
    /// The blocks that are known, the newest last (the engine has a few and takes them by turns).
    known: VecDeque<usize>,
    /// The number of the newest picture, by our count.
    now: u32,
    said: bool,
}

impl Count {
    /// What is to stand there instead.
    fn next(&mut self, object: usize, words: Words) -> Option<u32> {
        let known = self.known.iter().position(|&k| k == object);
        let Some(n) = number(words) else {
            // (Another object is in the place of the one that was there.)
            known.and_then(|i| self.known.remove(i));
            return None;
        };
        if known.is_none() {
            // (Noughts, and a one among switches, any block may have.)
            if n < 2 {
                return None;
            }
            if self.known.len() == 8 {
                self.known.pop_front();
            }
            self.known.push_back(object);
        }
        // The same number again is the same picture, and one a little lower is a block that comes late.
        let on = n.wrapping_sub(self.now) % SHORT;
        if on <= SHORT / 2 {
            self.now = (self.now + on) % LONG;
            Some(self.now)
        } else {
            Some((self.now + LONG + on - SHORT) % LONG)
        }
    }
}

static COUNT: Mutex<Count> = Mutex::new(Count { known: VecDeque::new(), now: 0, said: false });

/// Whether it is to go on just now. It may change at any time: the engine writes its own words anew for each picture.
pub(super) fn wanted() -> bool {
    super::rr::switches::now().long_noise.unwrap_or_else(super::raw::armed)
}

/// The engine has written `object`, a block of [`BLOCK`] bytes, whose words these are: those that go there, if it is the frame's.
pub(super) fn instead(object: usize, words: Words) -> Option<Words> {
    let mut count = COUNT.lock().unwrap_or_else(PoisonError::into_inner);
    let n = count.next(object, words)?;
    if n >= SHORT && !std::mem::replace(&mut count.said, true) {
        tracing::info!("PC renderer: the engine's noise counts {LONG} pictures, not {SHORT} (LARP_LONG_NOISE)");
    }
    Some(all(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(n: u32) -> Words {
        [n, n & 1 | n >> 1 & 2, n >> 1 & 1, n % 3, n / 3]
    }

    #[test]
    fn the_words_go_on_in_the_ranges_they_have() {
        for n in 0..LONG {
            let [number, x, y, third, row] = all(n);
            assert_eq!((number, [x, y]), (n, words(n % 8)[1..3].try_into().unwrap()));
            assert_eq!(3 * row + third, n % 9);
            assert!(third < 3 && row < 3);
        }
        for n in 0..SHORT {
            assert_eq!(all(n), words(n));
        }
    }

    /// The turn of a pixel among nine, as the programs work it out.
    #[test]
    fn each_pixel_has_each_of_its_nine_turns() {
        let longest = |of: &dyn Fn(u32) -> Words| {
            let mut longest = Some(0);
            for (pixel, turn) in (0..9).flat_map(|p| (0..9).map(move |t| (p, t))) {
                let comes = |i: &u32| {
                    let [n, _, _, third, row] = of(i % LONG);
                    (3 * ((pixel / 3 + row) % 3) + (pixel % 3 + third) % 3 + n) % 9 == turn
                };
                let at: Vec<u32> = (0..3 * LONG).filter(comes).collect();
                let most = at.windows(2).map(|w| w[1] - w[0]).max();
                longest = longest.zip(most).map(|(a, b)| a.max(b));
            }
            longest
        };
        assert_eq!(longest(&|i| words(i % 8)), None);
        assert_eq!(longest(&|i| [i, 0, 0, i % 8 % 3, i % 8 / 3]), Some(22));
        assert_eq!(longest(&all), Some(10));
    }

    /// The five words as five frames had them.
    #[test]
    fn the_engines_words_say_one_number() {
        for (seen, n) in [([5, 3, 0, 2, 1], 5), ([2, 0, 1, 2, 0], 2), ([4, 2, 0, 1, 1], 4), ([7, 3, 1, 1, 2], 7), ([0; 5], 0)] {
            assert_eq!((number(seen), words(n)), (Some(n), seen));
        }
        assert!([[8, 2, 0, 2, 2], [5, 3, 0, 2, 2], [0x3f80_0000, 0, 0, 0, 0], [1, 0, 0, 0, 0]].into_iter().all(|w| number(w).is_none()));
    }

    #[test]
    fn it_goes_on_to_64_and_keeps_the_lowest_bits() {
        let mut c = Count::default();
        // Noughts and ones are nobody's until the block has said more; what is no such block stays out.
        assert_eq!((c.next(1, words(0)), c.next(1, words(1)), c.next(1, [9; 5])), (None, None, None));
        // Two blocks by turns, through more than two of our rounds. (The first picture is number 2.)
        let mut last = c.next(1, words(2)).unwrap();
        assert_eq!((last, c.next(2, words(3))), (2, Some(3)));
        last = 3;
        for i in 4..200u32 {
            let n = c.next(1 + (i & 1) as usize, words(i % 8)).unwrap();
            assert_eq!((n, n % 8), ((last + 1) % LONG, i % 8));
            // The same picture's block written again, and the one of the picture before that.
            assert_eq!(c.next(1, words(i % 8)), Some(n));
            assert_eq!(c.next(2, words((i - 1) % 8)), Some(last));
            last = n;
        }
        // Pictures that were left out: still the engine's lowest bits, and it goes on from there.
        assert_eq!(last, 199 % LONG);
        assert_eq!(c.next(1, words(3)), Some(203 % LONG));
        for i in 208..240u32 {
            assert_eq!(c.next(1, words(i % 8)).unwrap() % 8, i % 8);
        }
    }

    #[test]
    fn blocks_made_anew_are_found_and_others_in_their_place_forgotten() {
        let mut c = Count::default();
        for object in 1..40 {
            assert!(c.next(object, words(5)).is_some());
        }
        assert_eq!((c.known.len(), c.next(39, words(0)).is_some(), c.next(3, words(1))), (8, true, None));
        assert_eq!((c.next(39, [7; 5]), c.next(39, words(1))), (None, None));
    }

    /// A place in a drawn pixel, from its middle.
    fn halton(mut i: u32, base: u32) -> f64 {
        let (mut part, mut sum) = (1.0f64, 0.0);
        while i > 0 {
            part /= f64::from(base);
            sum += part * f64::from(i % base);
            i /= base;
        }
        sum - 0.5
    }

    /// The engine's noise in a drawn pixel.
    fn noise(x: f64, y: f64, n: u32) -> f64 {
        let n = 5.588238 * f64::from((n + 9) & 63);
        (52.98292 * (0.06711056 * (x + 0.5 + n) + 0.00583715 * (y + 0.5 + n)).fract()).fract()
    }

    /// An even surface thinned out by the engine's noise and drawn smaller than it is shown, in as many places of a pixel as DLSS takes then (8 times the
    /// pixels shown for each drawn): how uneven what stands after 64 pictures is.
    #[test]
    fn they_leave_fewer_dots() {
        let uneven = |count: u32, covered: f64, scale: f64, places: u32| {
            let shown: Vec<f64> = (0..24 * 24)
                .map(|i| {
                    let at = [f64::from(8 + i % 24) + 0.5, f64::from(8 + i / 24) + 0.5];
                    let (mut sum, mut all) = (0.0, 0.0);
                    for frame in 0..64 {
                        let place = [halton(frame % places + 1, 2), halton(frame % places + 1, 3)];
                        for d in 0..9 {
                            let p = [0, 1].map(|k| (at[k] / scale).floor() + f64::from([d % 3, d / 3][k]) - 1.0);
                            let far: f64 = [0, 1].map(|k| ((p[k] + 0.5 + place[k]) * scale - at[k]).powi(2)).iter().sum();
                            let weight = (-far / (2.0 * 0.47 * 0.47)).exp();
                            sum += weight * f64::from(u8::from(noise(p[0], p[1], frame % count) <= covered));
                            all += weight;
                        }
                    }
                    sum / all
                })
                .collect();
            let mean = shown.iter().sum::<f64>() / shown.len() as f64;
            (shown.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / shown.len() as f64).sqrt()
        };
        // Quality, and Performance.
        for (scale, places) in [(1.5, 32), (2.0, 32)] {
            for covered in [0.15, 0.3, 0.5, 0.7] {
                let (short, long) = (uneven(SHORT, covered, scale, places), uneven(LONG, covered, scale, places));
                println!("1 / {scale}, {covered}: {short:.3} with eight, {long:.3} with 64");
                assert!(long < 0.6 * short, "{scale} {covered}: {short} {long}");
            }
        }
    }
}
