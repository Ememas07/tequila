//! A PlayStation pad's Create pressed alone is the game's View: it opens the map, as in Classic.
//!
//! Create also begins combinations (with the touchpad for first person, with Options for the menu, and the player's own bindings), so the game gets
//! View only when Create is let go and nothing else was pressed with it. `LARP_PS_CREATE_SELECT=1` gives View at once and for as long as Create is
//! held, combinations or not; `0` never does.

use std::time::{Duration, Instant};

use crate::hotkeys::{CREATE, LT, RT, TOUCHPAD};
use crate::pad::{LEFT_STICK, MENU, PadState, RIGHT_STICK, VIEW};

/// How long the game sees the View of one press.
const TAP: Duration = Duration::from_millis(60);

/// Whether a press of Create alone is made a View here.
pub(crate) fn wanted() -> bool {
    static WANTED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| wanted_by(std::env::var("LARP_PS_CREATE_SELECT").ok().as_deref()));
    *WANTED
}

/// (With `1` the pads' readers give View themselves.)
fn wanted_by(set: Option<&str>) -> bool {
    !set.is_some_and(|set| ["0", "1", "off"].contains(&set.trim().to_ascii_lowercase().as_str()))
}

#[derive(Clone, Copy, Default)]
pub(crate) enum CreateTap {
    #[default]
    Idle,
    /// Held, and nothing went down since. `with`: the buttons that are held along with it.
    Alone { with: u32 },
    /// Part of a combination, or pressed for something of ours: nothing until it is let go.
    Spent,
    /// It was let go: the game sees View until then.
    Tap { until: Instant },
}

impl CreateTap {
    /// The press that is held, and a View still shown, are not the game's.
    pub(crate) fn spend(&mut self) {
        *self = Self::Spent;
    }

    /// A press of Create alone began and ended since the last frame ([`Unseen`]): the game sees its View from now on, unless a later press is under way.
    pub(crate) fn missed(&mut self, now: Instant) {
        if matches!(self, Self::Idle) {
            *self = Self::Tap { until: now + TAP };
        }
    }

    /// One reading: `raw` is what the pad's buttons were before combinations and bindings took theirs, `pad` what is left of them and gets the View.
    pub(crate) fn step(&mut self, raw: u32, pad: &mut PadState, now: Instant) {
        let held = raw & CREATE != 0;
        let others = raw & !CREATE;
        // (A combination with a trigger shows only in that Create was taken.)
        let taken = held && pad.buttons & CREATE == 0;
        *self = match *self {
            Self::Spent if held => Self::Spent,
            _ if taken => Self::Spent,
            Self::Alone { with } if others & !with != 0 => Self::Spent,
            // (One that is let go and pressed again meanwhile is a new press.)
            Self::Alone { with } if held => Self::Alone { with: with & others },
            Self::Alone { .. } => Self::Tap { until: now + TAP },
            Self::Idle | Self::Tap { .. } if held => Self::Alone { with: others },
            Self::Tap { until } if now < until => Self::Tap { until },
            Self::Idle | Self::Spent | Self::Tap { .. } => Self::Idle,
        };
        if matches!(self, Self::Tap { .. }) {
            pad.buttons |= VIEW;
        }
    }
}

/// Presses of Create that begin and end between two frames, in a long one: [`CreateTap`] sees the pads once a frame and never hears of them.
///
/// It sees every sample of the pads, those between the frames too, before anything took its part of them. So it cannot tell what a combination took, and
/// counts a press only when nothing went down with it.
#[derive(Default)]
pub(crate) struct Unseen {
    /// Down in the sample before.
    before: u32,
    /// The press under way that no frame has seen: what is held along with it, and whether it is alone.
    press: Option<(u32, bool)>,
    missed: bool,
}

/// Held before Create, these begin combinations with it: ours, and those the player binds.
const BEGIN_WITH: u32 = TOUCHPAD | VIEW | MENU | LEFT_STICK | RIGHT_STICK;

impl Unseen {
    /// What the pads read between two frames.
    pub(crate) fn sample(&mut self, pad: &PadState) {
        let trigger = |level: f32, bit| if level > 0.5 { bit } else { 0 };
        let down = pad.buttons | trigger(pad.left_trigger, LT) | trigger(pad.right_trigger, RT);
        let (before, others) = (std::mem::replace(&mut self.before, down), down & !CREATE);
        if down & !before & CREATE != 0 {
            self.press = Some((before & others, others & (!before | BEGIN_WITH) == 0));
        } else if let Some((with, alone)) = &mut self.press {
            *alone &= others & !*with == 0;
            *with &= others;
            if down & CREATE == 0 {
                self.missed |= *alone;
                self.press = None;
            }
        }
    }

    /// The same for a frame. What is still held then is [`CreateTap`]'s.
    pub(crate) fn frame(&mut self, pad: &PadState) {
        self.sample(pad);
        self.press = None;
    }

    /// The pads were not the game's, or gone: a button that is up then was not let go.
    pub(crate) fn forget(&mut self) {
        *self = Self::default();
    }

    /// Whether there was one since the last frame.
    pub(crate) fn take(&mut self) -> bool {
        std::mem::take(&mut self.missed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::{A, Y};

    /// Whether a press was missed at the frame that ends these samples.
    fn missed<const N: usize>(samples: [u32; N], frame: u32) -> bool {
        let mut unseen = Unseen::default();
        for buttons in samples {
            unseen.sample(&PadState { buttons, ..PadState::REST });
        }
        unseen.frame(&PadState { buttons: frame, ..PadState::REST });
        let missed = unseen.take();
        assert!(!unseen.take(), "once");
        missed
    }

    #[test]
    fn a_press_between_two_frames_is_kept_if_it_was_alone() {
        assert!(missed([0, CREATE, CREATE, 0], 0) && missed([0, CREATE], 0));
        // What was held before does not count, nor what goes down after it.
        assert!(missed([A, A | CREATE, A], A) && missed([A, A | CREATE, CREATE, 0], 0) && missed([CREATE, 0, Y], 0));
        assert!(!missed([0, 0], 0) && !missed([0, CREATE], CREATE), "still held, it is the frame's");
    }

    #[test]
    fn a_combination_between_two_frames_is_none() {
        for other in [TOUCHPAD | VIEW, MENU, Y] {
            assert!(!missed([0, CREATE, CREATE | other, CREATE, 0], 0));
            assert!(!missed([0, CREATE | other, 0], 0), "both at once");
            assert!(!missed([0, CREATE, other], 0), "one for the other");
        }
        for first in [TOUCHPAD | VIEW, MENU, LEFT_STICK, RIGHT_STICK] {
            assert!(!missed([first, first | CREATE, first], first));
        }
        // A trigger is one of them too.
        let mut unseen = Unseen::default();
        for (buttons, right_trigger) in [(CREATE, 0.0), (CREATE, 1.0), (CREATE, 0.0), (0, 0.0)] {
            unseen.sample(&PadState { buttons, right_trigger, ..PadState::REST });
        }
        assert!(!unseen.take());
    }

    #[test]
    fn a_press_that_a_frame_saw_is_not_there_twice() {
        let mut unseen = Unseen::default();
        let pad = |buttons| PadState { buttons, ..PadState::REST };
        unseen.sample(&pad(CREATE));
        unseen.frame(&pad(CREATE));
        unseen.sample(&pad(0));
        unseen.frame(&pad(0));
        assert!(!unseen.take());
        // A pad that is lost lets nothing go.
        unseen.sample(&pad(CREATE));
        unseen.sample(&pad(0));
        unseen.forget();
        assert!(!unseen.take());
    }

    /// Whether the game sees View, at so many milliseconds.
    fn views<const N: usize>(at: [(u64, u32); N]) -> [bool; N] {
        let (mut create, begin) = (CreateTap::default(), Instant::now());
        at.map(|(ms, raw)| {
            let mut pad = PadState { buttons: raw & !VIEW, ..PadState::REST };
            create.step(raw, &mut pad, begin + Duration::from_millis(ms));
            pad.buttons & VIEW != 0
        })
    }

    #[test]
    fn it_is_there_unless_the_readers_do_it_or_the_player_wants_none() {
        assert!([None, Some(""), Some("auto")].map(wanted_by) == [true; 3]);
        assert!([Some("0"), Some(" 1 "), Some("OFF")].map(wanted_by) == [false; 3]);
    }

    #[test]
    fn create_alone_is_one_view_when_it_is_let_go() {
        assert_eq!(views([(0, CREATE), (80, CREATE), (90, 0), (140, 0), (160, 0)]), [false, false, true, true, false]);
        // However long a frame is, one of them shows it.
        assert_eq!(views([(0, CREATE), (200, 0), (400, 0)]), [false, true, false]);
        // A button that was held before does not count.
        assert_eq!(views([(0, A), (10, A | CREATE), (50, A)]), [false, false, true]);
        assert_eq!(views([(0, A), (10, A | CREATE), (30, CREATE), (50, 0)]), [false, false, false, true]);
    }

    #[test]
    fn a_combination_opens_no_map() {
        for other in [TOUCHPAD | VIEW, MENU, Y] {
            assert_eq!(views([(0, CREATE), (300, CREATE | other), (340, CREATE), (380, 0), (400, 0)]), [false; 5]);
            assert_eq!(views([(0, CREATE), (30, other), (60, 0)]), [false; 3]);
        }
        // Its next press counts again.
        assert_eq!(views([(0, CREATE), (30, CREATE | Y), (60, 0), (90, CREATE), (120, 0)]), [false, false, false, false, true]);
    }

    #[test]
    fn a_create_that_was_taken_opens_no_map() {
        let (mut create, now) = (CreateTap::default(), Instant::now());
        for (raw, left) in [(CREATE, CREATE), (CREATE, 0), (CREATE, CREATE), (0, 0)] {
            let mut pad = PadState { buttons: left, ..PadState::REST };
            create.step(raw, &mut pad, now);
            assert_eq!(pad.buttons, left);
        }
    }
}
