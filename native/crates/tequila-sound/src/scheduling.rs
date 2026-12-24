//! The mixer's thread under Windows' "Pro Audio" (MMCSS), so that a busy processor does not make the sound crackle.
//!
//! The engine asks for the highest usual priority for it, and that is how it is known here: by its first look at a voice. `LARP_AUDIO_MMCSS=0` leaves it at
//! that; `LARP_AUDIO_PRIO=<number>` is another priority, `LARP_AUDIO_MIXER_DEMOTE=1` a little above the usual one, both without "Pro Audio".
//!
//! From Tequila's `larp-hle/src/modules/audio/scheduling.rs` (GPL-3.0-or-later).
use std::cell::Cell;

use windows::Win32::System::Threading::{
    AvSetMmThreadCharacteristicsW, GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY, THREAD_PRIORITY_ABOVE_NORMAL,
    THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::core::w;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Policy {
    priority: i32,
    pro_audio: bool,
}

/// What becomes of a thread with the priority `now`; `None` for one that is not the mixer's.
fn policy(now: i32, priority: Option<&str>, demote: Option<&str>, mmcss: Option<&str>) -> Option<Policy> {
    if now != THREAD_PRIORITY_TIME_CRITICAL.0 {
        return None;
    }
    let explicit = priority.and_then(|s| s.trim().parse().ok());
    let demote = demote.is_some_and(|s| s.trim() == "1");
    let off = mmcss.is_some_and(|s| ["0", "off", "false", "no"].iter().any(|no| s.trim().eq_ignore_ascii_case(no)));
    let priority = explicit.unwrap_or(if demote { THREAD_PRIORITY_ABOVE_NORMAL.0 } else { now });
    Some(Policy { priority, pro_audio: !demote && explicit.is_none() && !off })
}

/// The engine's mixer is here, on its own thread: the first time on each thread, that is seen to.
pub fn mixer_is_here() {
    thread_local!(static SEEN: Cell<bool> = const { Cell::new(false) });
    if SEEN.replace(true) {
        return;
    }
    // SAFETY: this thread's own handle.
    let now = unsafe { GetThreadPriority(GetCurrentThread()) };
    let said = |name| std::env::var(name).ok();
    let (priority, demote, mmcss) = (said("LARP_AUDIO_PRIO"), said("LARP_AUDIO_MIXER_DEMOTE"), said("LARP_AUDIO_MMCSS"));
    let Some(policy) = policy(now, priority.as_deref(), demote.as_deref(), mmcss.as_deref()) else { return };
    // SAFETY: as above.
    let set = policy.priority == now || unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(policy.priority)) }.is_ok();
    // (The thread stays in the class for as long as it lives; Windows takes it out at its end.)
    // SAFETY: the name of a class, and room for its number.
    let class = policy.pro_audio.then(|| unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut 0) });
    match class {
        Some(Ok(_)) => tracing::info!("sound: the mixer's thread is under Windows' Pro Audio"),
        Some(Err(e)) => tracing::warn!("sound: the mixer's thread keeps its own priority, Windows has no Pro Audio for it: {e}"),
        None => tracing::info!("sound: the mixer's thread has the priority {} (set: {set}), not Pro Audio", policy.priority),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_mixers_thread_goes_under_pro_audio() {
        assert_eq!(policy(15, None, None, None), Some(Policy { priority: 15, pro_audio: true }));
        assert_eq!(policy(15, None, Some("0"), Some("1")), Some(Policy { priority: 15, pro_audio: true }));
        assert_eq!(policy(2, None, None, None), None);
    }

    #[test]
    fn a_priority_that_was_asked_for_leaves_pro_audio_out() {
        assert_eq!(policy(15, None, Some("1"), None), Some(Policy { priority: 1, pro_audio: false }));
        assert_eq!(policy(15, Some("0"), Some("1"), None), Some(Policy { priority: 0, pro_audio: false }));
        assert_eq!(policy(15, Some("invalid"), None, None), Some(Policy { priority: 15, pro_audio: true }));
        for off in ["0", "off", "FALSE", " no "] {
            assert_eq!(policy(15, None, None, Some(off)), Some(Policy { priority: 15, pro_audio: false }));
        }
    }

    #[test]
    fn windows_takes_a_thread_into_the_class() {
        std::thread::spawn(|| {
            // SAFETY: this thread's own handle, the name of a class and room for its number.
            unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL).unwrap();
                mixer_is_here();
                assert_eq!(GetThreadPriority(GetCurrentThread()), THREAD_PRIORITY_TIME_CRITICAL.0);
            }
        })
        .join()
        .unwrap();
    }
}
