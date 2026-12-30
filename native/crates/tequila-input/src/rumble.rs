//! The motors of the pads.
//!
//! Telling a pad to turn its motors can take milliseconds, so the game leaves what it wants here and a thread of its own tells the newest.

use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::feedback::{Feedback, Motors};
use crate::joined::{MotorTarget, motor_updates};
use crate::{pads, playstation, sdl, xbox_led};

/// What the pads were told, or are to be told.
#[derive(Clone, Debug, Default, PartialEq)]
struct Wanted {
    motors: Motors,
    /// The pads whose motors turn; the others' rest.
    targets: Vec<MotorTarget>,
    /// The strength the player set, by its changes.
    feedback: Feedback,
    /// The program ends: whatever a frame still asks for, no motor turns again.
    over: bool,
}

static WANTED: Mutex<Wanted> = Mutex::new(Wanted { motors: Motors::NONE, targets: Vec::new(), feedback: Feedback::FIRST, over: false });
static CHANGED: Condvar = Condvar::new();
/// Closed when the thread that tells the pads has ended.
static TELLING: Mutex<Option<Receiver<()>>> = Mutex::new(None);
/// The end waits this long at most for that thread: a pad that does not answer must not take the time the other motors and the light need.
const LAST_WORD: Duration = Duration::from_millis(250);

fn wanted() -> MutexGuard<'static, Wanted> {
    WANTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The game's levels, 0 to 1: the low motor (left) and the high one (right).
pub(crate) fn set(low: f32, high: f32) {
    let speed = |level: f32| (level.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
    let motors = Feedback::current().motors(speed(low), speed(high));
    let mut wanted = wanted();
    if !wanted.over && wanted.motors != motors {
        wanted.motors = motors;
        CHANGED.notify_one();
    }
}

/// The pads whose motors turn from now on.
pub(crate) fn route(targets: &[MotorTarget]) {
    let mut wanted = wanted();
    if !wanted.over && wanted.targets != targets {
        wanted.targets.clear();
        wanted.targets.extend_from_slice(targets);
        CHANGED.notify_one();
    }
}

/// The player set another strength.
pub(crate) fn strength_changed(feedback: Feedback) {
    wanted().feedback = feedback;
    CHANGED.notify_one();
}

fn tell(target: MotorTarget, motors: Motors) {
    match target {
        MotorTarget::Host(place) => pads::rumble(place, motors),
        MotorTarget::Hid(id) => playstation::rumble(id, motors),
    }
}

/// Begins telling the pads.
pub(crate) fn start() {
    start_with(tell);
}

fn start_with(mut send: impl FnMut(MotorTarget, Motors) + Send + 'static) {
    let (alive, ended) = channel::<()>();
    let telling = std::thread::Builder::new().name("input: rumble".into()).spawn(move || {
        let _alive = alive;
        let mut told = Wanted::default();
        let mut accent = xbox_led::Accent::default();
        loop {
            let moving = accent.tick(told.motors);
            let next = {
                let mut wanted = wanted();
                while *wanted == told {
                    if moving {
                        wanted = CHANGED.wait_timeout(wanted, xbox_led::PERIOD).unwrap_or_else(PoisonError::into_inner).0;
                        break;
                    }
                    wanted = CHANGED.wait(wanted).unwrap_or_else(PoisonError::into_inner);
                }
                wanted.clone()
            };
            if next == told {
                continue;
            }
            motor_updates(&told.targets, &next.targets, next.motors, &mut send);
            told = next;
            if told.over {
                break;
            }
        }
    });
    match telling {
        Ok(_) => *TELLING.lock().unwrap_or_else(PoisonError::into_inner) = Some(ended),
        Err(why) => tracing::warn!(%why, "pads: no rumble"),
    }
}

/// Request silence even if one of the devices has stopped answering.
pub(crate) fn stop() {
    stop_with(tell);
    sdl::told();
}

fn stop_with(mut send: impl FnMut(MotorTarget, Motors) + Send + 'static) {
    let targets = {
        let mut wanted = wanted();
        wanted.over = true;
        wanted.motors = Motors::NONE;
        // The thread may be telling them the last levels just now; it says this after that, and ends.
        CHANGED.notify_one();
        std::mem::take(&mut wanted.targets)
    };
    // What is said here is the last word only once that thread says nothing more.
    if !thread_ended() {
        tracing::warn!("pads: one did not take its last rumble in time");
    }
    if targets.is_empty() {
        return;
    }
    // A direct XInput write can wait on the same library lock as a stuck
    // rumble worker, or block in the driver itself. Bound the final attempt too.
    let (finished, done) = channel();
    let last = std::thread::Builder::new().name("input: motors off".into()).spawn(move || {
        for target in targets {
            send(target, Motors::NONE);
        }
        let _ = finished.send(());
    });
    if last.is_err() || done.recv_timeout(LAST_WORD).is_err() {
        tracing::warn!("pads: could not finish the final motor write in time");
    }
}

/// Waits [`LAST_WORD`] at most until the thread has ended. (One that never began has.)
fn thread_ended() -> bool {
    let telling = TELLING.lock().unwrap_or_else(PoisonError::into_inner);
    telling.as_ref().is_none_or(|ended| ended.recv_timeout(LAST_WORD) != Err(RecvTimeoutError::Timeout))
}

/// What the motors are to do now: the low one, and the high one.
#[cfg(test)]
pub(crate) fn wanted_speeds() -> (u16, u16) {
    wanted().motors.speeds()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_the_end_no_frame_turns_a_motor_again() {
        if !crate::alone(concat!(module_path!(), "::after_the_end_no_frame_turns_a_motor_again"), &[]) {
            return;
        }
        let pad = [MotorTarget::Host(0)];
        route(&pad);
        set(1.0, 0.5);
        assert_eq!((wanted_speeds(), &wanted().targets[..]), ((0xFFFF, 0x7FFF), &pad[..]));
        for _ in 0..2 {
            stop();
            route(&pad);
            set(1.0, 0.5);
            assert_eq!((wanted_speeds(), wanted().targets.len()), ((0, 0), 0));
        }
    }

    /// Begins a thread whose pad is busy with a level until the returned end is sent to (or dropped), and waits until it is.
    fn busy_with_a_level(said: std::sync::mpsc::Sender<(&'static str, Motors)>) -> std::sync::mpsc::Sender<()> {
        let (busy, is_busy) = channel();
        let (let_go, go_on) = channel::<()>();
        start_with(move |_, motors| {
            if motors != Motors::NONE {
                busy.send(()).unwrap();
                let _ = go_on.recv();
            }
            let _ = said.send(("thread", motors));
        });
        route(&[MotorTarget::Host(0)]);
        // (The pad and the level may come to the thread one after the other.)
        set(1.0, 0.0);
        is_busy.recv_timeout(Duration::from_secs(5)).expect("the thread takes the level");
        let_go
    }

    #[test]
    fn the_last_a_pad_hears_is_off() {
        if !crate::alone(concat!(module_path!(), "::the_last_a_pad_hears_is_off"), &[]) {
            return;
        }
        let (said, heard) = channel();
        let let_go = busy_with_a_level(said.clone());
        let answers = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            let_go.send(()).unwrap();
        });
        stop_with(move |_, motors| said.send(("end", motors)).unwrap());
        answers.join().unwrap();
        assert!(thread_ended());
        let heard: Vec<_> = heard.try_iter().collect();
        let level = heard.iter().rposition(|(_, motors)| *motors != Motors::NONE).expect("the level was told");
        assert_eq!(heard[level + 1..], [("thread", Motors::NONE), ("end", Motors::NONE)]);
    }

    #[test]
    fn a_blocked_final_motor_write_leaves_time_for_other_devices() {
        if !crate::alone(concat!(module_path!(), "::a_blocked_final_motor_write_leaves_time_for_other_devices"), &[]) {
            return;
        }
        route(&[MotorTarget::Host(0)]);
        let (entered, busy) = channel();
        let (resume, gate) = channel::<()>();
        let (left, done) = channel();
        let end = std::thread::spawn(move || {
            stop_with(move |_, motors| {
                entered.send(motors).unwrap();
                let _ = gate.recv();
            });
            let _ = left.send(());
        });
        assert_eq!(busy.recv_timeout(Duration::from_secs(5)), Ok(Motors::NONE));
        let result = done.recv_timeout(LAST_WORD * 4);
        drop(resume);
        end.join().unwrap();
        assert_eq!(result, Ok(()), "shutdown got stuck in the final device write");
    }

    #[test]
    fn a_pad_that_does_not_answer_does_not_hold_up_the_end() {
        if !crate::alone(concat!(module_path!(), "::a_pad_that_does_not_answer_does_not_hold_up_the_end"), &[]) {
            return;
        }
        let (said, heard) = channel();
        let let_go = busy_with_a_level(said.clone());
        let _ = heard.try_iter().count();
        let begun = std::time::Instant::now();
        stop_with(move |_, motors| said.send(("end", motors)).unwrap());
        let took = begun.elapsed();
        assert!(took >= LAST_WORD && took < LAST_WORD * 6, "{took:?}");
        assert_eq!(heard.try_iter().collect::<Vec<_>>(), [("end", Motors::NONE)], "off is said in any case");
        // Once it answers, the thread says off as well, and ends.
        drop(let_go);
        assert!((0..20).any(|_| thread_ended()));
        assert_eq!(heard.try_iter().last(), Some(("thread", Motors::NONE)));
    }
}
