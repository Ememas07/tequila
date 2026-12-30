//! The pipelines of the far sun shadows, for [`crate::engine::rt_distant`]: which program an object of the engine's stands for, and whether the
//! pipeline of one is there. Nothing here waits: the engine's thread asks while it writes the frame down.
use super::desc::Pipeline;
use super::{hooks, light};

/// What there is of a pipeline now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Ready,
    /// Asked for with this, if it was not before.
    Making,
    Failed,
    /// The player leaves its pass out ([`light`]).
    LeftOut,
}

/// The compute program of a pipeline object of the engine's.
///
/// # Safety
/// `object` is 0 or an object the engine holds.
pub(crate) unsafe fn program(object: usize) -> Option<u64> {
    if object == 0 {
        return None;
    }
    hooks::pt_renderer()?.programs.of(object)?.hashes()[0]
}

/// The pipeline of compute program `hash` as the engine draws with it. One that is there stays for the frame that wants it now.
pub(crate) fn request(hash: u64) -> State {
    let Some(r) = hooks::pt_renderer() else { return State::Making };
    let of = Pipeline::compute(hash, 0);
    if light::left_out(light::part_of(&of)) {
        return State::LeftOut;
    }
    // (By its description: that is the one pipeline the engine's own object has too.)
    let pipelines = &r.programs.pipelines;
    let made = pipelines.get(&of, false);
    if pipelines.want(&made) {
        State::Ready
    } else if made.failed().is_some() {
        State::Failed
    } else {
        State::Making
    }
}
