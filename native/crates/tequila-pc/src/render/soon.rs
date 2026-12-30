//! What the engine creates during play is made at once (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! The engine creates nearly all of its pipelines while it starts. One it creates later it is about to draw with, some frames on at the most, and then
//! a draw stood still until the driver had it: compiled, or loaded from disk, which is no small thing either. So it is asked for when it is created.
//! What no list has is not on disk either, whenever it is created, and goes before those.
//! From vodka-continued's pull request 630 by akswfwq (GPL-3.0-or-later).
use std::time::{Duration, Instant};

/// `LARP_PC_PIPELINES_SOON=0`: what a list has is made when a draw wants it, or ahead like any other, and what none has goes before all that is made ahead.
const ASKED: &str = "LARP_PC_PIPELINES_SOON";

/// With more than this in one stretch the engine loads: it creates thousands then, and draws with few of them.
const MOST: usize = 64;
const STRETCH: Duration = Duration::from_secs(1);

pub(super) fn on() -> bool {
    super::dlss_inputs::says(ASKED)
}

/// Tells what comes during play from what comes while the engine loads.
#[derive(Default)]
pub(super) struct Soon {
    /// When this stretch began, how many were created in it, and whether there were too many in it or the one before.
    since: Option<Instant>,
    count: usize,
    loads: bool,
}

impl Soon {
    /// So many were created. Whether that is during play.
    pub(super) fn came(&mut self, n: usize, now: Instant) -> bool {
        let over = self.since.map(|since| now.saturating_duration_since(since)).filter(|&t| t < STRETCH);
        if over.is_none() {
            // (The first of all are the start's. Behind a stretch with too many comes one that is waited out, unless there was a pause.)
            let paused = self.since.is_some_and(|since| now.saturating_duration_since(since) >= 2 * STRETCH);
            self.loads = !paused && (self.since.is_none() || self.count > MOST);
            (self.since, self.count) = (Some(now), 0);
        }
        self.count += n;
        self.loads |= self.count > MOST;
        !self.loads
    }
}

#[test]
fn what_is_created_during_play_is_told_from_what_a_start_creates() {
    let (mut of, start) = (Soon::default(), Instant::now());
    let at = |ms: u64| start + Duration::from_millis(ms);
    // A start: thousands, for some seconds.
    assert!((0..4000).all(|ms| !of.came(1, at(ms))));
    // What comes right behind belongs to it; later ones do not, and there may be some at once.
    assert!(!of.came(1, at(4100)));
    assert!((0..10).all(|n| of.came(1, at(9000 + n))) && of.came(31, at(9100)));
    assert!(of.came(1, at(10_500)) && of.came(1, at(11_600)));
    // The world is loaded anew: thousands at a time.
    assert!(!of.came(3000, at(60_000)) && !of.came(2, at(60_500)) && !of.came(2, at(61_200)));
    assert!(of.came(1, at(90_000)));
}
