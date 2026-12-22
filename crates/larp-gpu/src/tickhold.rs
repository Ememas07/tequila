//! The layer's own hold of the game tick, in place of the driver's sleep.
//!
//! The driver's sleep ([`crate::reflex`]) lets a tick begin so late that its
//! frame reaches the card just as the card is done with the frame before.
//! It has no margin: whatever takes the title's threads a little longer than
//! last time leaves the card without work, in most frames for a moment, and
//! the frame takes that much longer. Without any sleep the card nearly always
//! has work, but every frame waits in line behind another one, and its input
//! is that much older when it is shown.
//!
//! This hold is between the two. It knows when the card was done with every
//! submission and when each was sent, so it knows for every frame by how
//! much its most urgent submission was early (its slack), and from that how
//! long before the card is free the frame's tick has to begin (its need).
//! A tick is held until the largest need of the last [`WINDOW`] frames, and
//! a margin on top, before the moment the card will be done with the frame
//! ahead of it. One long frame ([`STRAY`]) cannot be made up for by the ones
//! behind it: were its need to count, they would all begin at once, line up
//! in front of the card, and be shown that much older until it has left the
//! window.
//!
//! What a frame needs does not depend on when it began, so the hold does not
//! chase its own tail. Only where the line in front of the card held up the
//! title's threads themselves (a present stood, [`blocked`]) does it say too
//! much: such frames do not count, and while presents stand the ticks begin
//! a little later each time ([`Hold::ease`]) until they no longer do. With the
//! title's threads as the limit the need outgrows what can be held and the
//! ticks go one after the other. Nothing here can hold a tick for longer than
//! [`Hold::most`], whatever the clocks say. Where presents stand however late
//! the ticks begin (something else than the card's line holds them: the
//! screen's refresh, a limit set in the driver), the hold gives up for a while
//! ([`given_up`]) and the pacing is the driver's again.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The frames whose needs count.
const WINDOW: usize = 24;
/// At most this many of them are a long frame's own and that of the one it
/// held up, and do not count: those larger than all the others by over
/// [`STRAY`], in microseconds. Smaller differences are the scene's, and a
/// frame that comes too late every now and then is seen as a stutter.
const STRAYS: usize = 2;
const STRAY: i64 = 4_000;
/// Frames between two finished ones that the period is a middle of.
const PERIODS: usize = 9;
/// Submissions kept until their frame's present is known to have finished.
const FLIGHTS: usize = 1024;
/// How many frames ahead of the last finished one a tick may still be
/// planned from it: beyond that the title stood still, or loads.
const AHEAD: u64 = 5;
/// A present that takes this long stood behind the line, in microseconds.
const STOOD: i64 = 1_500;
/// How much later than the one before a tick begins while presents stand, at
/// least. [`EASE_PART`]: this part of the card's work on a frame, if that is
/// more.
const EASE: i64 = 700;
const EASE_PART: i64 = 16;
/// Held ticks behind standing presents, less twice those behind none, after
/// which the hold gives up: a line of two frames is out after 40 or so.
const STUCK: u32 = 300;
/// How long it gives up for the first time, in milliseconds. Twice as long
/// each time after.
const REST_MS: u64 = 30_000;

/// A frame on its way. Every time is in microseconds from one origin.
#[derive(Clone, Copy, Default, Debug)]
struct Way {
    frame: u64,
    /// When its tick began.
    began: i64,
    /// The number of its present's submission, 0 until it is sent.
    present: u64,
    /// When the card was done with that, 0 until then.
    done: i64,
    /// The need its tick was planned by.
    counted: Option<i64>,
}

/// A submission the card is done with.
#[derive(Clone, Copy)]
struct Flown {
    number: u64,
    /// When the card was done with it.
    done: i64,
    /// By how much it was sent before the card was done with the one ahead.
    slack: i64,
}

#[derive(Default)]
struct Hold {
    ways: VecDeque<Way>,
    flown: VecDeque<Flown>,
    /// How long before the card is free each of the last frames had to
    /// begin; `None` where a present held it up.
    needs: VecDeque<Option<i64>>,
    /// How long the last presents took, by their frames.
    presents: VecDeque<(u64, i64)>,
    /// From one frame's end on the card to the next, and the last end.
    periods: VecDeque<i64>,
    last: Option<Way>,
    /// What the card worked on each of the same frames: from end to end less
    /// what it stood without work.
    works: VecDeque<i64>,
    /// How long before the card was to be free the last tick began.
    lead: Option<i64>,
    /// The need the tick about to begin was planned by.
    counted: Option<i64>,
    /// When the card was done with the last submission told, 0 at first.
    free: i64,
    /// [`STUCK`]'s count.
    stuck: u32,
    margin: i64,
    /// `LARP_TICK_HOLD_KEEP`: a tick nothing is known for begins as early as
    /// the one before it, not at once ([`Hold::plan`]).
    keep: bool,
    /// `LARP_TICK_HOLD_BY_FRAME`: [`Hold::ease`] and [`Hold::most`] go by how
    /// long the frames take.
    by_frame: bool,
    counts: Counts,
}

/// Since the log's last line.
#[derive(Clone, Copy, Default)]
struct Counts {
    ticks: u32,
    held: u32,
    held_us: i64,
    longest_us: i64,
    /// Frames, those a present held up, those the card had to wait for, and
    /// for how long in all.
    frames: u32,
    pressed: u32,
    dry: u32,
    dry_us: i64,
    /// The sum of every frame's least slack.
    slack_us: i64,
    /// From the ticks' beginnings to the card being done with their frames.
    late_us: i64,
}

fn keep<T>(q: &mut VecDeque<T>, value: T, most: usize) {
    q.push_back(value);
    while q.len() > most {
        q.pop_front();
    }
}

/// The middle one of the last [`PERIODS`].
fn middle(of: &VecDeque<i64>) -> Option<i64> {
    if of.len() < PERIODS {
        return None;
    }
    let mut p: Vec<i64> = of.iter().copied().collect();
    p.sort_unstable();
    Some(p[p.len() / 2])
}

impl Hold {
    /// The longest a tick is held where frames take no longer than that, and
    /// the longest it ever is.
    const MOST: i64 = 40_000;
    const EVER: i64 = 100_000;

    fn new(margin: i64) -> Self {
        Self { margin, keep: true, by_frame: true, ..Self::default() }
    }

    /// The title stood still or the mode changed: nothing before counts.
    fn forget(&mut self) {
        let Self { margin, keep, by_frame, counts, free, .. } = *self;
        *self = Self { margin, keep, by_frame, counts, free, ..Self::default() };
    }

    /// The longest the next tick is held. Ticks follow one another by a
    /// frame's time, and a held one stands for all of that but what the tick
    /// itself takes: with frames of 60 ms and ticks of 12 it has to be 48.
    /// Held for less, each begins earlier before the card is free than the
    /// last, until the whole line is there again.
    fn most(&self) -> i64 {
        let period = if self.by_frame { self.period() } else { None };
        period.unwrap_or(0).clamp(Self::MOST, Self::EVER)
    }

    /// How much later than the one before a tick begins while presents stand:
    /// by the card's work on a frame, so that a line of slow frames takes no
    /// more of them to be let out than one of fast frames.
    fn ease(&self) -> i64 {
        let work = if self.by_frame { self.work() } else { None };
        EASE.max(work.unwrap_or(0) / EASE_PART)
    }

    fn period(&self) -> Option<i64> {
        middle(&self.periods)
    }

    /// What the card will work on a frame that is on its way: the middle of
    /// the last ones, or the last one if that was less. Where a scene gets
    /// lighter at once (a cut, a turn away from a heavy view) the middle says
    /// for some frames that the card is free later than it is, and the hold's
    /// own lateness would be in it.
    fn work(&self) -> Option<i64> {
        middle(&self.works).zip(self.works.back()).map(|(usual, &last)| usual.min(last))
    }

    /// When the card will be done with the frame ahead of `frame`.
    fn card_free(&self, frame: u64) -> Option<i64> {
        let (last, work) = (self.last?, self.work()?);
        let ahead = frame.checked_sub(last.frame + 1).filter(|a| *a < AHEAD)?;
        Some(last.done + ahead as i64 * work)
    }

    /// Whether the last presents stood.
    fn pressed(&self) -> bool {
        self.presents.iter().rev().take(2).any(|p| p.1 >= STOOD)
    }

    /// The largest of the last needs but a long frame's.
    fn need(&self) -> Option<i64> {
        let mut needs: Vec<i64> = self.needs.iter().flatten().copied().collect();
        needs.sort_unstable();
        let usual = *needs.get(needs.len().saturating_sub(1 + STRAYS))?;
        needs.into_iter().rev().find(|&n| n <= usual + STRAY)
    }

    /// When the tick of `frame` should begin; `None` if at once.
    fn plan(&mut self, frame: u64, now: i64) -> Option<i64> {
        self.counted = None;
        let free = self.card_free(frame)?;
        self.counted = self.need();
        let need = self.counted.map(|n| n + self.margin);
        let lead = if self.pressed() {
            // Later than the one before, but not later than is known to be
            // too late.
            (self.lead? - self.ease()).max(need.unwrap_or(0))
        } else if self.needs.len() < WINDOW {
            return None;
        } else if self.keep {
            // No need is known where presents stood in all of the last frames
            // and only now do no more: the line is just out. A tick that began
            // at once would bring it back, and the next ones too, until the
            // first of these frames is done. Where the last one began with the
            // card free already there is no line to come back.
            need.or(self.lead.filter(|&lead| lead > 0))?
        } else {
            need?
        };
        let at = free - lead;
        (at > now).then(|| at.min(now + self.most()))
    }

    /// A tick is held or could be: whether it is time to give up.
    fn stuck(&mut self) -> bool {
        self.stuck = if self.pressed() { self.stuck + 1 } else { self.stuck.saturating_sub(2) };
        let stuck = self.stuck >= STUCK;
        if stuck {
            self.stuck = 0;
        }
        stuck
    }

    /// The tick of `frame` begins, `held` microseconds after it could have.
    fn began(&mut self, frame: u64, now: i64, held: i64) {
        self.counts.ticks += 1;
        if held > 0 {
            self.counts.held += 1;
            self.counts.held_us += held;
            self.counts.longest_us = self.counts.longest_us.max(held);
        }
        self.lead = self.card_free(frame).map(|free| free - now);
        let counted = self.counted.take();
        keep(&mut self.ways, Way { frame, began: now, counted, ..Way::default() }, 16);
    }

    /// The present of `frame` was sent as submission `number`.
    fn presented(&mut self, frame: u64, number: u64) {
        if let Some(way) = self.ways.iter_mut().find(|w| w.frame == frame) {
            way.present = number;
        }
        self.finish();
    }

    /// The present of `frame` returned after `took`.
    fn returned(&mut self, frame: u64, took: i64) {
        keep(&mut self.presents, (frame, took), 8);
    }

    /// The card is done with submission `number`, sent at `sent`.
    fn landed(&mut self, number: u64, sent: i64, now: i64) {
        // Several that land together: each was done at the latest now, and
        // not before it was sent.
        let ahead = if self.free == 0 { sent } else { self.free };
        self.free = now;
        keep(&mut self.flown, Flown { number, done: now, slack: ahead - sent }, FLIGHTS);
        self.finish();
    }

    /// Takes the frames whose present the card is done with.
    fn finish(&mut self) {
        while let Some(at) = self.ways.iter().position(|w| w.present != 0) {
            let mut way = self.ways[at];
            let Some(end) = self.flown.iter().position(|f| f.number >= way.present) else { return };
            // Ticks without a present (a change of the game's state).
            self.ways.drain(..=at);
            way.done = self.flown[end].done;
            let least = self.flown.iter().take(end + 1).map(|f| f.slack).min();
            let dry: i64 = self.flown.iter().take(end + 1).map(|f| (-f.slack).max(0)).sum();
            let ahead = self.last;
            self.flown.drain(..=end);
            self.last = Some(way);
            let (Some(least), Some(ahead)) = (least, ahead) else { continue };
            if way.frame <= ahead.frame || way.frame - ahead.frame > AHEAD || way.done - ahead.done > 250_000 {
                self.forget();
                self.last = Some(way);
                continue;
            }
            let (took, frames) = (way.done - ahead.done, (way.frame - ahead.frame) as i64);
            keep(&mut self.periods, took / frames, PERIODS);
            keep(&mut self.works, (took - dry).max(0) / frames, PERIODS);
            // Its lists stood behind the present before it, and its
            // recording behind the one before that.
            let pressed = self.presents.iter().any(|&(f, took)| f < way.frame && f + 2 >= way.frame && took >= STOOD);
            let mut need = (ahead.done - way.began) - least;
            // Behind a line that the title itself waits for (its render
            // thread at the card's fence) a need reads too large as well. A
            // frame that was early enough by what was counted for it does
            // not show that more is needed.
            if let Some(counted) = way.counted && least >= self.margin {
                need = need.min(counted);
            }
            keep(&mut self.needs, (!pressed).then_some(need), WINDOW);
            let c = &mut self.counts;
            c.frames += 1;
            c.pressed += u32::from(pressed);
            c.slack_us += least;
            c.late_us += way.done - way.began;
            if least < 0 {
                c.dry += 1;
                c.dry_us += dry;
            }
        }
    }
}

fn origin() -> Instant {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    *ORIGIN.get_or_init(Instant::now)
}

fn us(at: Instant) -> i64 {
    // One more, so that no time is 0.
    at.saturating_duration_since(origin()).as_micros() as i64 + 1
}

fn hold() -> std::sync::MutexGuard<'static, Hold> {
    static HOLD: OnceLock<Mutex<Hold>> = OnceLock::new();
    HOLD.get_or_init(|| {
        origin();
        let margin = std::env::var("LARP_TICK_HOLD_MARGIN_US").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(MARGIN_US);
        let on = crate::renderopt::enabled_by_default;
        let mut hold = Hold::new(margin.clamp(0, 20_000));
        (hold.keep, hold.by_frame) = (on("LARP_TICK_HOLD_KEEP"), on("LARP_TICK_HOLD_BY_FRAME"));
        Mutex::new(hold)
    })
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
}

/// What a frame is early by beyond the largest recent need.
const MARGIN_US: i64 = 2_000;

/// Until when, on `crate::host::now_ms`'s clock, the hold leaves the pacing
/// to the driver, and how often it did so.
static REST_UNTIL: AtomicU64 = AtomicU64::new(0);
static RESTS: AtomicU32 = AtomicU32::new(0);

/// How long the hold gives up for the `n`th time (from 0).
fn rest_ms(n: u32) -> u64 {
    REST_MS << n.min(8)
}

/// Whether the hold leaves the pacing to the driver for now.
pub(crate) fn given_up() -> bool {
    let until = REST_UNTIL.load(Relaxed);
    until != 0 && crate::host::now_ms() < until
}

#[cold]
fn give_up() {
    let rest = rest_ms(RESTS.fetch_add(1, Relaxed));
    REST_UNTIL.store(crate::host::now_ms() + rest, Relaxed);
    tracing::info!("tick hold: presents stand however late the ticks begin; the driver paces them for {} s", rest / 1_000);
}

/// Holds the title's update thread before the tick of `frame` as long as the
/// card can spare it: the microseconds it was held (`keep` false: none, but
/// the frame is followed all the same).
pub(crate) fn tick(frame: u64, keep: bool) -> u64 {
    let before = us(Instant::now());
    let at = if keep {
        let mut hold = hold();
        if hold.stuck() {
            give_up();
        }
        hold.plan(frame, before)
    } else {
        None
    };
    if let Some(at) = at {
        let _zone = larp_tracy::zone!("the layer's hold before the game tick");
        crate::frame::sleep_precise_tail(Duration::from_micros((at - before) as u64), Duration::from_micros(500));
    }
    let now = us(Instant::now());
    let held = if at.is_some() { now - before } else { 0 };
    hold().began(frame, now, held);
    held as u64
}

/// The present of `frame` (0: none a tick made) goes to the card as
/// submission `number`.
pub(crate) fn presented(frame: u64, number: u64) {
    if frame != 0 && number != 0 {
        hold().presented(frame, number);
    }
}

/// The swap chain's present of `frame` returned after `us` microseconds.
pub(crate) fn blocked(frame: u64, us: u64) {
    if frame != 0 {
        hold().returned(frame, us as i64);
    }
}

/// The card is done with a submission.
pub(crate) fn landed(number: u64, sent: Instant, now: Instant) {
    hold().landed(number, us(sent), us(now));
}

/// The log's line of what was counted since the last.
pub(crate) fn line() {
    let mut hold = hold();
    let c = std::mem::take(&mut hold.counts);
    if c.frames == 0 {
        return;
    }
    let (need, period) = (hold.need().unwrap_or(0), hold.period().unwrap_or(0));
    drop(hold);
    let ms = |us: i64, n: u32| us as f64 / 1e3 / f64::from(n.max(1));
    tracing::info!(
        "tick hold since the last line: {} of {} ticks held, {:.1} ms each, the longest {:.1} ms; {} frames, {} behind a present that \
         stood, from the tick to the card being done {:.1} ms each; the most urgent submission early by {:.1} ms on average; the card without work in {} frames, \
         {:.2} ms per frame; needed {:.1} ms before the card is free, a frame every {:.1} ms",
        c.held,
        c.ticks,
        ms(c.held_us, c.held),
        c.longest_us as f64 / 1e3,
        c.frames,
        c.pressed,
        ms(c.late_us, c.frames),
        ms(c.slack_us, c.frames),
        c.dry,
        ms(c.dry_us, c.frames),
        need as f64 / 1e3,
        period as f64 / 1e3,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A title and a card: a tick, then the render thread's and the submit
    /// thread's part, one frame at a time in each, the frame's work sent in
    /// `PIECES` as it is ready, and the card running one after the other.
    struct Title {
        hold: Hold,
        /// When the update, the render and the submit thread and the card
        /// are free.
        free: [i64; 4],
        number: u64,
        /// Landings the relay has not told yet.
        air: Vec<(u64, i64, i64)>,
        shown: Vec<i64>,
        begun: Vec<i64>,
    }

    const PIECES: i64 = 10;

    impl Title {
        fn new(margin: i64) -> Self {
            Self { hold: Hold::new(margin), free: [1; 4], number: 0, air: Vec::new(), shown: Vec::new(), begun: Vec::new() }
        }

        /// Everything the relay saw up to `now`.
        fn tell(&mut self, now: i64) {
            let (told, air) = std::mem::take(&mut self.air).into_iter().partition(|a: &(u64, i64, i64)| a.2 <= now);
            self.air = air;
            for (number, sent, done) in told {
                self.hold.landed(number, sent, done);
            }
        }

        /// One frame of these lengths. `keep`: with the hold.
        fn frame(&mut self, tick: i64, render: i64, card: i64, keep: bool) {
            let frame = self.begun.len() as u64 + 1;
            let ready = self.free[0];
            self.tell(ready);
            let began = if keep { self.hold.plan(frame, ready).unwrap_or(ready) } else { ready };
            assert!(began - ready <= self.hold.most());
            self.hold.began(frame, began, began - ready);
            self.begun.push(began);
            // The tick ends once the render thread took the frame before.
            let built = (began + tick).max(self.free[1]);
            self.free[0] = built;
            for piece in 1..=PIECES {
                self.number += 1;
                let sent = (built + render * piece / PIECES).max(self.free[2]);
                let done = sent.max(self.free[3]) + card / PIECES;
                self.free[3] = done;
                self.air.push((self.number, sent, done));
            }
            self.hold.presented(frame, self.number);
            // The submit thread is in a present until the card is done with
            // the frame before; the render thread ends a frame once the
            // present before it was made.
            let ahead = self.shown.last().copied().unwrap_or(0);
            let call = (built + render).max(self.free[2]);
            self.free[1] = call;
            self.free[2] = call.max(ahead);
            self.hold.returned(frame, self.free[2] - call);
            self.shown.push(self.free[3]);
        }

        fn period(&self, last: usize) -> i64 {
            let s = &self.shown[self.shown.len() - last - 1..];
            (s[last] - s[0]) / last as i64
        }

        /// From the ticks' beginnings to their frames' ends.
        fn age(&self, last: usize) -> i64 {
            let n = self.shown.len();
            (n - last..n).map(|i| self.shown[i] - self.begun[i]).sum::<i64>() / last as i64
        }
    }

    fn jitter(i: usize, of: i64) -> i64 {
        (i as i64 * 7919 + 13) % (2 * of + 1) - of
    }

    #[test]
    fn a_busy_card_keeps_its_pace_and_frames_get_younger() {
        let run = |keep: bool| {
            let mut t = Title::new(3_000);
            for i in 0..600 {
                t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 26_000, keep);
            }
            (t.period(300), t.age(300))
        };
        let (free, held) = (run(false), run(true));
        assert!((free.0 - 26_000).abs() < 50, "{free:?}");
        assert!((held.0 - 26_000).abs() < 50, "{held:?}");
        assert!(held.1 + 12_000 < free.1, "{held:?} {free:?}");
    }

    #[test]
    fn a_line_that_is_there_is_let_out_without_losing_the_card() {
        let mut t = Title::new(3_000);
        for i in 0..200 {
            t.frame(11_000 + jitter(i, 800), 9_000, 26_000, false);
        }
        let (old, from) = (t.age(50), t.shown.len());
        for i in 0..200 {
            t.frame(11_000 + jitter(i, 800), 9_000, 26_000, true);
        }
        // Not one frame later for it.
        let worst = t.shown[from - 1..].windows(2).map(|w| w[1] - w[0]).max().unwrap();
        assert!(worst < 26_050, "{worst}");
        assert!(t.age(50) + 25_000 < old, "{} {old}", t.age(50));
    }

    /// A line of `card` frames, then the hold for `held` more: how long before
    /// the card is free each of their ticks began, and how often it would
    /// have given up.
    fn let_out(t: &mut Title, card: i64, held: usize) -> (Vec<i64>, u32) {
        for i in 0..200 {
            t.frame(12_800 + jitter(i, 800), 17_000, card, false);
        }
        let mut stuck = 0;
        let leads = (0..held).map(|i| {
            t.frame(12_800 + jitter(i, 800), 17_000, card, true);
            stuck += u32::from(t.hold.stuck());
            t.hold.lead.unwrap()
        });
        (leads.collect(), stuck)
    }

    #[test]
    fn a_line_that_was_let_out_does_not_come_back() {
        for card in [26_000, 34_000, 41_500] {
            let mut t = Title::new(3_000);
            let from = 200;
            let (leads, stuck) = let_out(&mut t, card, 400);
            // Later and later, but for what the ticks differ by.
            let back = leads.windows(2).map(|l| l[1] - l[0]).max().unwrap();
            assert!(back < 3_000, "{card}: {back} {leads:?}");
            assert_eq!(stuck, 0, "{card}");
            let worst = t.shown[from - 1..].windows(2).map(|w| w[1] - w[0]).max().unwrap();
            assert!(worst < card + 50, "{card}: {worst}");
            assert!(t.age(100) < card + 25_000, "{card}: {}", t.age(100));
        }
    }

    #[test]
    fn a_tick_nothing_is_known_for_is_never_held_past_the_card() {
        // Presents stood in all of the last frames and do no more. The card
        // is done with the frame ahead at 100 ms, the title ready at 60.
        let plan = |lead: i64, keep: bool| {
            let last = Way { frame: 40, done: 100_000, ..Way::default() };
            let mut hold = Hold { last: Some(last), lead: Some(lead), keep, ..Hold::new(2_000) };
            hold.needs.extend([None; WINDOW]);
            hold.works.extend([42_000; PERIODS]);
            hold.presents.extend([(38, 9_000), (39, 100), (40, 100)]);
            hold.plan(41, 60_000)
        };
        assert_eq!(plan(25_000, true), Some(75_000));
        // The last tick took long and the next one is to catch up.
        assert_eq!((plan(0, true), plan(-15_000, true)), (None, None));
        assert_eq!(plan(25_000, false), None);
    }

    #[test]
    fn a_line_of_slow_frames_is_let_out_as_well() {
        for card in [56_000, 60_000, 80_000] {
            let mut t = Title::new(3_000);
            let (leads, stuck) = let_out(&mut t, card, 200);
            let out = leads.iter().position(|&l| l < 40_000);
            assert!(out.is_some_and(|n| n < 60), "{card}: {out:?}");
            assert_eq!(stuck, 0, "{card}");
            assert!((t.period(100) - card).abs() < 50, "{card}: {}", t.period(100));
            assert!(t.age(100) < card + 25_000, "{card}: {}", t.age(100));
        }
    }

    #[test]
    fn the_longest_hold_goes_by_the_frames() {
        let of = |period: i64, by_frame: bool| {
            let mut hold = Hold { by_frame, ..Hold::new(0) };
            hold.periods.extend([period; PERIODS]);
            hold.most()
        };
        assert_eq!(Hold::new(0).most(), Hold::MOST);
        assert_eq!((of(26_000, true), of(60_000, true), of(240_000, true)), (Hold::MOST, 60_000, Hold::EVER));
        assert_eq!(of(60_000, false), Hold::MOST);
    }

    #[test]
    fn a_line_built_behind_slow_threads_is_let_out_again() {
        let mut t = Title::new(3_000);
        for round in 0..6 {
            // The title's threads are the limit, then the card is.
            for i in 0..100 {
                t.frame(33_000 + jitter(i, 1_000), 12_000, 20_000, true);
            }
            for i in 0..200 {
                t.frame(11_000 + jitter(i, 800), 9_000, 26_000, true);
            }
            assert!(t.age(50) < 55_000, "{round}: {}", t.age(50));
            assert!((t.period(100) - 26_000).abs() < 60, "{round}: {}", t.period(100));
        }
    }

    #[test]
    fn presents_that_stand_whatever_it_does_make_it_give_up() {
        let mut h = Hold::new(2_000);
        let mut ticks = 0;
        for frame in 1.. {
            h.returned(frame, 8_000);
            ticks += 1;
            if h.stuck() {
                break;
            }
        }
        assert_eq!(ticks, STUCK);
        // A line that is let out in time never does, nor a present now and then.
        for frame in 0..20_000 {
            h.returned(frame, if frame % 400 < 130 || frame % 7 == 0 { 8_000 } else { 100 });
            assert!(!h.stuck(), "{frame}");
        }
        assert_eq!((rest_ms(0), rest_ms(1), rest_ms(200)), (30_000, 60_000, 7_680_000));
    }

    #[test]
    fn the_need_leaves_out_a_long_frame_but_not_what_the_scene_does() {
        let of = |needs: &[i64]| {
            let mut hold = Hold::new(0);
            hold.needs.extend(needs.iter().map(|&n| Some(n)));
            hold.need()
        };
        assert_eq!(of(&[]), None);
        assert_eq!(of(&[9_000]), Some(9_000));
        assert_eq!(of(&[9_000, 9_100, 40_000, 35_000, 9_300]), Some(9_300));
        assert_eq!(of(&[9_000, 9_100, 12_000, 9_300]), Some(12_000));
        // Three of them are how it is now.
        assert_eq!(of(&[9_000, 40_000, 41_000, 39_000]), Some(41_000));
    }

    #[test]
    fn one_long_frame_leaves_the_hold_to_those_behind_it() {
        // The tick's part and the render thread's, in turn.
        for (tick, render) in [(30_000, 0), (0, 30_000)] {
            let mut t = Title::new(3_000);
            for i in 0..300 {
                t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 26_000, true);
            }
            let calm = t.age(100);
            t.frame(11_000 + tick, 9_000 + render, 26_000, true);
            for i in 0..8 {
                t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 26_000, true);
            }
            for i in 0..WINDOW {
                t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 26_000, true);
            }
            let after = t.age(WINDOW);
            assert!(after < calm + 2_000, "{after} after {calm}");
        }
    }

    #[test]
    fn slow_threads_are_not_held() {
        let run = |keep: bool| {
            let mut t = Title::new(3_000);
            for i in 0..600 {
                t.frame(33_000 + jitter(i, 1_000), 12_000, 20_000, keep);
            }
            t.period(300)
        };
        assert!((run(true) - run(false)).abs() < 100, "{} {}", run(true), run(false));
    }

    #[test]
    fn a_scene_that_gets_heavier_takes_the_hold_back_at_once() {
        let mut t = Title::new(3_000);
        for i in 0..300 {
            t.frame(8_000 + jitter(i, 500), 6_000, 26_000, true);
        }
        let before = t.shown.len();
        for i in 0..200 {
            t.frame(17_000 + jitter(i, 500), 9_000, 27_000, true);
        }
        // What the card stood without work for in all, in milliseconds.
        let lost: i64 = t.shown[before - 1..].windows(2).map(|w| w[1] - w[0] - 27_000).sum();
        assert!(lost < 30_000, "{lost}");
        assert!((t.period(100) - 27_000).abs() < 50, "{}", t.period(100));
    }

    #[test]
    fn a_scene_that_gets_lighter_keeps_the_card_busy() {
        let mut t = Title::new(3_000);
        for i in 0..300 {
            t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 35_000, true);
        }
        let before = t.shown.len();
        for i in 0..100 {
            t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 22_000, true);
        }
        let lost: i64 = t.shown[before - 1..].windows(2).map(|w| w[1] - w[0] - 22_000).sum();
        assert!(lost < 30_000, "{lost}");
        assert!((t.period(50) - 22_000).abs() < 50, "{}", t.period(50));
    }

    #[test]
    fn a_long_frame_or_a_stop_never_holds_for_long() {
        let mut t = Title::new(3_000);
        for i in 0..300 {
            let long = if i % 50 == 49 { 90_000 } else { 26_000 };
            t.frame(9_000, 7_000, long, true);
        }
        // The title stood in a menu for a minute: `frame` checks every hold.
        for f in &mut t.free {
            *f += 60_000_000;
        }
        for _ in 0..100 {
            t.frame(9_000, 7_000, 26_000, true);
        }
        assert!((t.period(50) - 26_000).abs() < 50, "{}", t.period(50));
    }

    #[test]
    fn presents_told_after_their_landing_count_too() {
        let mut h = Hold::new(3_000);
        for f in 1..=40u64 {
            let t = f as i64 * 20_000;
            h.began(f, t, 0);
            h.landed(2 * f, t + 10_000, t + 15_000);
            h.landed(2 * f + 1, t + 11_000, t + 28_000);
            h.presented(f, 2 * f + 1);
        }
        assert_eq!(h.last.map(|w| w.frame), Some(40));
        assert_eq!(h.period(), Some(20_000));
        assert_eq!(h.needs.len(), WINDOW);
        // Nothing but the last frame is known of a much later one.
        assert_eq!(h.plan(41 + AHEAD, 0), None);
    }

    #[test]
    fn a_tick_without_a_present_is_left_out() {
        let mut h = Hold::new(3_000);
        h.began(1, 1, 0);
        h.began(2, 20_000, 0);
        h.presented(2, 5);
        h.landed(5, 30_000, 40_000);
        assert_eq!(h.last.map(|w| w.frame), Some(2));
        assert!(h.ways.is_empty());
    }
}
