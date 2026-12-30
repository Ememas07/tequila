//! What starts the upscaler's history anew without the engine's asking, for the log: a step of more than one frame between two pictures, and a
//! number beside a picture that had to be replaced. A film steps over many frames, and that is right. A few frames, or a step back, in play mean
//! that lists are recorded beside each other and the frame's number is not that of the picture: the history is then lost for nothing.
//!
//! And what starts it anew because the game's clock jumped (sleep, a cut in the story): the sky is another one then, and Ray Reconstruction keeps
//! bands of the old one for a minute and more. That a jump has to start the history anew, and at which times, is from NEAT (commit 6fa467e9).
use std::sync::{Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use super::dlss_inputs::{Numbers, says};

/// So many of each kind are told one by one, then every so many.
const FIRST: u64 = 8;
const THEN: u64 = 256;
/// A step up to this is none of a film's.
const SHORT: u64 = 8;
/// After so many pictures the log has the sums, whatever they are, and then every so many.
const SUMS_AT: u64 = 600;
const SUMS_EVERY: u64 = 18_000;
/// So long after a jump of the clock the history begins anew: the sky's own maps follow the new time over a few seconds.
const AFTER_A_JUMP: [Duration; 3] = [Duration::ZERO, Duration::from_secs(1), Duration::from_secs(4)];
/// Between two jumps that count: a clock that runs in great steps would leave no history at all.
const BETWEEN_JUMPS: Duration = Duration::from_secs(10);
/// The engine's own reset belongs to a jump if it comes so long before or after it.
const ITS_OWN: Duration = Duration::from_secs(1);

/// A picture as the engine asked for it.
pub(super) struct Picture {
    pub(super) context: usize,
    pub(super) frame: u64,
    /// The frame of the picture before it in this context.
    pub(super) last: Option<u64>,
    /// The engine itself wants the history anew.
    pub(super) asked: bool,
    pub(super) supplied: Numbers,
    pub(super) sound: Numbers,
}

struct Resets {
    pictures: u64,
    /// Steps back, short ones and long ones; pictures with a number replaced.
    back: u64,
    short: u64,
    long: u64,
    numbers: u64,
    /// Pictures for which the engine itself wanted the history anew.
    own: u64,
    /// Pictures of the same frame as the one before (that keeps the history), and those another thread recorded than the one before.
    same: u64,
    threads: u64,
    thread: Option<ThreadId>,
}

static RESETS: Mutex<Resets> = Mutex::new(Resets { pictures: 0, back: 0, short: 0, long: 0, numbers: 0, own: 0, same: 0, threads: 0, thread: None });

fn told(count: &mut u64) -> bool {
    *count += 1;
    *count <= FIRST || count.is_multiple_of(THEN)
}

/// The numbers that were replaced, as the engine gave them.
fn replaced(supplied: &Numbers, sound: &Numbers) -> String {
    let all = |n: &Numbers| [n.jitter[0], n.jitter[1], n.vectors_scale[0], n.vectors_scale[1], n.milliseconds, n.before_exposure];
    let names = ["jitter x", "jitter y", "vectors' scale x", "vectors' scale y", "milliseconds", "exposure before"];
    let bad = names.iter().zip(all(supplied)).zip(all(sound)).filter(|((_, was), is)| was != is);
    let text = |((name, was), is): ((&&str, f32), f32)| format!("{name} {was:e} ({}) -> {is}", if was.is_finite() { "out of range" } else { "not finite" });
    bad.map(text).collect::<Vec<_>>().join(", ")
}

impl Resets {
    /// What the log has to say of this picture; `true`: nothing in play should do that.
    fn picture(&mut self, p: &Picture, thread: ThreadId) -> Vec<(bool, String)> {
        let mut lines = Vec::new();
        self.pictures += 1;
        let before = self.thread.replace(thread);
        let moved = before.is_some_and(|t| t != thread);
        self.threads += u64::from(moved);
        let place = format!("context {:#x}, {thread:?} (the picture before: {before:?}), the engine's own reset: {}", p.context, p.asked);
        if let Some(last) = p.last {
            let step = i128::from(p.frame) - i128::from(last);
            self.same += u64::from(step == 0);
            if step.unsigned_abs() > 1 {
                let (count, kind) = if step < 0 {
                    (&mut self.back, "back")
                } else if step <= i128::from(SHORT) {
                    (&mut self.short, "short")
                } else {
                    (&mut self.long, "long")
                };
                if told(count) {
                    lines.push((kind != "long", format!("frame gap ({kind}, number {count}): frame {last} -> {} (step {step}), {place}", p.frame)));
                }
            }
        }
        if p.supplied != p.sound && told(&mut self.numbers) {
            lines.push((true, format!("bad number (number {}): {}, frame {}, {place}", self.numbers, replaced(&p.supplied, &p.sound), p.frame)));
        }
        if p.asked && told(&mut self.own) {
            lines.push((false, format!("the engine's own (number {}): frame {}, {place}", self.own, p.frame)));
        }
        if self.pictures == SUMS_AT || self.pictures.is_multiple_of(SUMS_EVERY) {
            let Resets { pictures, back, short, long, numbers, own, same, threads, .. } = self;
            let sums = format!("{pictures} pictures: frame gaps back {back}, short {short}, long {long}; bad numbers {numbers}; the engine's own {own}; same frame twice {same}; another thread {threads}");
            lines.push((false, sums));
        }
        lines
    }
}

pub(super) fn watch(p: &Picture) {
    let lines = RESETS.lock().unwrap_or_else(|e| e.into_inner()).picture(p, std::thread::current().id());
    for (odd, line) in lines {
        if odd {
            tracing::warn!("DLSS history reset: {line}");
        } else {
            tracing::info!("DLSS history reset: {line}");
        }
    }
}

/// A step of the game's clock, in minutes of the day.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Jump {
    from: u32,
    to: u32,
}

/// A jump that counts.
struct Counted {
    number: u64,
    jump: Jump,
    at: Instant,
    /// Those before it that came too soon after the last one.
    held: u64,
    /// The first picture after it.
    frame: Option<u64>,
    told: bool,
}

/// How far a context is with the last jump: which that was, and how many of its times have passed.
#[derive(Default)]
pub(super) struct Renewed {
    jump: u64,
    times: usize,
}

#[derive(Default)]
struct Jumps {
    last: Option<Counted>,
    /// What the clock did since, too soon to count: from the first of these steps to the last.
    waits: Option<Jump>,
    held: u64,
    /// The last picture for which the engine itself wanted the history anew.
    own: Option<(u64, Instant)>,
}

impl Counted {
    fn line(&self, own: Option<(u64, Instant)>, acts: bool) -> String {
        let clock = |minute: u32| format!("{:02}:{:02}", minute / 60, minute % 60);
        let Jump { from, to } = self.jump;
        let frame = self.frame.map_or("none yet".to_owned(), |f| f.to_string());
        let own = match own.filter(|(_, at)| self.at.saturating_duration_since(*at) <= ITS_OWN) {
            Some((frame, _)) => format!("yes, in frame {frame}"),
            None => "no".to_owned(),
        };
        let does = if acts { "the history begins anew after 0, 1 and 4 seconds" } else { "the history stays (LARP_CLOCK_JUMP_RESET=0)" };
        format!("clock jump (number {}): {} -> {}, first frame after it {frame}, the engine's own reset: {own}, steps held back before it: {}; {does}",
            self.number, clock(from), clock(to), self.held)
    }
}

impl Jumps {
    /// The clock jumped. The line of the jump before, if no picture has come for it.
    fn noted(&mut self, jump: Jump, now: Instant, acts: bool) -> Option<String> {
        if self.last.as_ref().is_some_and(|last| now.saturating_duration_since(last.at) < BETWEEN_JUMPS) {
            self.waits = Some(Jump { from: self.waits.map_or(jump.from, |w| w.from), ..jump });
            self.held += 1;
            return None;
        }
        self.count(jump, now, acts)
    }

    fn count(&mut self, jump: Jump, now: Instant, acts: bool) -> Option<String> {
        let line = self.last.as_ref().filter(|last| !last.told).map(|last| last.line(self.own, acts));
        let number = self.last.as_ref().map_or(0, |last| last.number) + 1;
        self.last = Some(Counted { number, jump, at: now, held: std::mem::take(&mut self.held), frame: None, told: false });
        self.waits = None;
        line
    }

    /// Whether this picture's history begins anew for the clock's sake, and what the log has to say.
    fn picture(&mut self, renewed: &mut Renewed, frame: u64, asked: bool, now: Instant, acts: bool) -> (bool, Vec<String>) {
        let mut lines = Vec::new();
        if asked {
            self.own = Some((frame, now));
        }
        // The last of the steps that came too soon counts when its time has come: it is the sky that stays.
        if let Some(waits) = self.waits
            && self.last.as_ref().is_none_or(|last| now.saturating_duration_since(last.at) >= BETWEEN_JUMPS)
        {
            lines.extend(self.count(waits, now, acts));
        }
        let own = self.own;
        let Some(last) = &mut self.last else { return (false, lines) };
        last.frame.get_or_insert(frame);
        let since = now.saturating_duration_since(last.at);
        if !last.told && since >= ITS_OWN {
            last.told = true;
            lines.push(last.line(own, acts));
        }
        if renewed.jump != last.number {
            *renewed = Renewed { jump: last.number, times: 0 };
        }
        let passed = AFTER_A_JUMP.iter().filter(|&&after| since >= after).count();
        let due = passed > renewed.times;
        renewed.times = renewed.times.max(passed);
        (due && acts, lines)
    }
}

static JUMPS: Mutex<Jumps> = Mutex::new(Jumps { last: None, waits: None, held: 0, own: None });

/// `LARP_CLOCK_JUMP_RESET=0`: a jump of the clock leaves the history as it is, and the log still names it.
fn acts() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| says("LARP_CLOCK_JUMP_RESET"))
}

fn tell(lines: impl IntoIterator<Item = String>) {
    for line in lines {
        tracing::info!("DLSS history reset: {line}");
    }
}

/// The game's clock jumped, from one minute of the day to another.
pub(super) fn clock_jumped(from: u32, to: u32) {
    let line = JUMPS.lock().unwrap_or_else(|e| e.into_inner()).noted(Jump { from, to }, Instant::now(), acts());
    tell(line);
}

/// Whether the history of this picture's context begins anew because the clock jumped. `asked`: the engine itself wants that.
pub(super) fn after_a_jump(renewed: &mut Renewed, frame: u64, asked: bool) -> bool {
    let (due, lines) = JUMPS.lock().unwrap_or_else(|e| e.into_inner()).picture(renewed, frame, asked, Instant::now(), acts());
    tell(lines);
    due
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: Numbers = Numbers { jitter: [0.25, -0.25], vectors_scale: [1.0; 2], milliseconds: 16.0, before_exposure: 1.0 };

    fn none() -> Resets {
        Resets { pictures: 0, back: 0, short: 0, long: 0, numbers: 0, own: 0, same: 0, threads: 0, thread: None }
    }

    fn at(frame: u64, last: Option<u64>, supplied: Numbers) -> Picture {
        Picture { context: 0x10, frame, last, asked: false, supplied, sound: supplied.sound() }
    }

    #[test]
    fn dlss_resets_say_which_step_it_was_and_do_not_fill_the_log() {
        let (mut r, thread) = (none(), std::thread::current().id());
        assert!(r.picture(&at(5, None, GOOD), thread).is_empty());
        assert!(r.picture(&at(6, Some(5), GOOD), thread).is_empty() && r.picture(&at(6, Some(6), GOOD), thread).is_empty());
        let one = |r: &mut Resets, frame, last| r.picture(&at(frame, Some(last), GOOD), thread).pop().unwrap();
        let (odd, line) = one(&mut r, 8, 6);
        assert!(odd && line.contains("(short, number 1): frame 6 -> 8 (step 2)"), "{line}");
        let (odd, line) = one(&mut r, 5, 8);
        assert!(odd && line.contains("(back, number 1): frame 8 -> 5 (step -3)"), "{line}");
        let (odd, line) = one(&mut r, 1200, 5);
        assert!(!odd && line.contains("(long, number 1)"), "{line}");
        let lines = (0..512 - 1).filter(|_| r.picture(&at(8, Some(6), GOOD), thread).iter().any(|(odd, _)| *odd)).count();
        assert_eq!((r.short, lines), (512, 7 + 2));
        assert_eq!((r.back, r.long, r.same, r.numbers, r.threads), (1, 1, 1, 0, 0));
    }

    #[test]
    fn dlss_resets_name_the_number_and_the_thread() {
        let (mut r, thread) = (none(), std::thread::current().id());
        let bad = Numbers { jitter: [f32::NAN, 0.0], before_exposure: 0.0, ..GOOD };
        let line = r.picture(&at(1, None, bad), thread).pop().unwrap().1;
        assert!(line.contains("jitter x NaN (not finite) -> 0") && line.contains("exposure before 0e0 (out of range) -> 1"), "{line}");
        assert!(!line.contains("jitter y") && !line.contains("milliseconds"), "{line}");
        let other = std::thread::spawn(|| std::thread::current().id()).join().unwrap();
        assert!(r.picture(&at(2, Some(1), GOOD), other).is_empty());
        assert_eq!(r.threads, 1);
        // The sums come whatever happened.
        let sums = (2..SUMS_AT).filter_map(|n| r.picture(&at(n + 1, Some(n), GOOD), other).pop()).collect::<Vec<_>>();
        assert!(matches!(&sums[..], [(false, line)] if line.starts_with("600 pictures: ") && line.contains("bad numbers 1;")), "{sums:?}");
    }

    #[test]
    fn dlss_resets_of_the_engines_own_are_told() {
        let (mut r, thread) = (none(), std::thread::current().id());
        let asks = |frame| Picture { asked: true, ..at(frame, Some(frame - 1), GOOD) };
        let (odd, line) = r.picture(&asks(7), thread).pop().unwrap();
        assert!(!odd && line.contains("the engine's own (number 1): frame 7"), "{line}");
        assert_eq!((8..300).filter(|&f| !r.picture(&asks(f), thread).is_empty()).count(), 7 + 1);
    }

    const NOON_TO_DUSK: Jump = Jump { from: 720, to: 1130 };

    /// The tenths of seconds after `start` in which a picture's history begins anew, and the log's lines. A picture comes every tenth.
    fn run(j: &mut Jumps, own: &mut Renewed, start: Instant, tenths: std::ops::Range<u64>, acts: bool) -> (Vec<u64>, Vec<String>) {
        let (mut anew, mut lines) = (Vec::new(), Vec::new());
        for t in tenths {
            let (due, said) = j.picture(own, 1000 + t, false, start + Duration::from_millis(100 * t), acts);
            anew.extend(due.then_some(t));
            lines.extend(said);
        }
        (anew, lines)
    }

    #[test]
    fn dlss_resets_come_three_times_after_a_clock_jump_and_never_again() {
        let (mut j, mut own, start) = (Jumps::default(), Renewed::default(), Instant::now());
        assert_eq!(run(&mut j, &mut own, start, 0..50, true), (vec![], vec![]), "without a jump");
        j.noted(NOON_TO_DUSK, start + Duration::from_secs(5), true);
        let (anew, lines) = run(&mut j, &mut own, start, 50..2000, true);
        assert_eq!(anew, [50, 60, 90]);
        assert!(matches!(&lines[..], [line] if line.contains("number 1): 12:00 -> 18:50, first frame after it 1050, the engine's own reset: no")), "{lines:?}");
        // Another context goes by its own count, and begins once if it comes late.
        assert_eq!(run(&mut j, &mut Renewed::default(), start, 2000..2100, true).0, [2000]);
    }

    #[test]
    fn dlss_resets_for_the_clock_can_be_turned_off() {
        let (mut j, mut own, start) = (Jumps::default(), Renewed::default(), Instant::now());
        j.noted(NOON_TO_DUSK, start, false);
        let (anew, lines) = run(&mut j, &mut own, start, 0..100, false);
        assert!(anew.is_empty() && lines.len() == 1 && lines[0].contains("LARP_CLOCK_JUMP_RESET=0"), "{anew:?} {lines:?}");
    }

    #[test]
    fn dlss_resets_count_one_clock_jump_in_ten_seconds_and_keep_the_last() {
        let (mut j, mut own, start) = (Jumps::default(), Renewed::default(), Instant::now());
        // A clock that runs in great steps, five in a second for eight seconds.
        let mut anew = Vec::new();
        let mut lines = Vec::new();
        for t in 0..300 {
            if t < 80 && t % 2 == 0 {
                j.noted(Jump { from: 10 * t as u32, to: 10 * t as u32 + 20 }, start + Duration::from_millis(100 * t), true);
            }
            let (due, said) = run(&mut j, &mut own, start, t..t + 1, true);
            anew.extend(due);
            lines.extend(said);
        }
        assert_eq!(anew, [0, 10, 40, 100, 110, 140]);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].contains("number 2): 00:20 -> 13:20") && lines[1].contains("held back before it: 39;"), "{lines:?}");
    }

    #[test]
    fn dlss_resets_say_whether_the_engine_asked_at_a_clock_jump() {
        // The engine's own reset at so many tenths, for a jump at 2 seconds.
        for (at, own) in [(5, "no"), (11, "yes, in frame 1011"), (20, "yes, in frame 1020"), (28, "yes, in frame 1028"), (35, "no")] {
            let (mut j, mut renewed, start) = (Jumps::default(), Renewed::default(), Instant::now());
            let mut lines = Vec::new();
            for t in 0..60 {
                let now = start + Duration::from_millis(100 * t);
                if t == 20 {
                    j.noted(NOON_TO_DUSK, now, true);
                }
                lines.extend(j.picture(&mut renewed, 1000 + t, t == at, now, true).1);
            }
            assert!(matches!(&lines[..], [line] if line.contains(&format!("own reset: {own},"))), "{at}: {lines:?}");
        }
        // Without a picture in between, the next jump tells of the one before.
        let (mut j, start) = (Jumps::default(), Instant::now());
        assert_eq!(j.noted(NOON_TO_DUSK, start, true), None);
        let line = j.noted(NOON_TO_DUSK, start + BETWEEN_JUMPS, true).unwrap();
        assert!(line.contains("number 1)") && line.contains("none yet"), "{line}");
    }
}
