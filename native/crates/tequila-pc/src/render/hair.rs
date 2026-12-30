//! Finer strands of hair for DLSS (`hair_shaders`, `LARP_HAIR_SHADERS`; off unless asked for). `LARP_PC_RENDER_HAIR=1`, its first
//! name, has it on too, whatever the menu says.
//!
//! The game draws no strand narrower than two pixels and thins it out by a pattern of dots, which its own upscaler smooths over. DLSS makes soft,
//! wavy hair of that. Two programs of ours (`shaders/native/1df91ec81a678fd0.vertex.hlsl`, `3c0e984537499224.pixel.hlsl`) can draw strands
//! half as wide and leave the blur out where hair is close. They read whether to from a word of their constants the pack's programs do not use, so
//! the option works at once and nought is the game's own way.
//!
//! The way and its numbers are LarpSandwich Native's (MochaMishu, GPL-3.0-or-later), after Darner 9b25fa7a (TrustNo1, GPL-3.0-or-later).
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use super::bindings::Bindings;
use super::desc::Stage;
use super::plan::Source;

/// Draws the strands.
pub(super) const STRANDS: u64 = 0x1df9_1ec8_1a67_8fd0;
/// Lays the upscaled picture back where there is hair, blurred.
pub(super) const SMOOTHED: u64 = 0x3c0e_9845_3749_9224;
/// The word of their constants, `userData[2].x`.
const WORD: u32 = 8;
/// Of the game's least width.
const PART: f32 = 0.5;

static WANTED: AtomicBool = AtomicBool::new(false);

/// From the next draw on.
pub(crate) fn want(on: bool) {
    WANTED.store(on, Relaxed);
}

/// [`Source::Strands`]: only DLSS makes a whole picture of strands so fine.
pub(super) fn strands() -> u32 {
    static BEFORE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let before = *BEFORE.get_or_init(|| first_name(std::env::var("LARP_PC_RENDER_HAIR").ok().as_deref()));
    part(before || WANTED.load(Relaxed), super::upscaler::may_be_dlss())
}

fn first_name(said: Option<&str>) -> bool {
    said == Some("1")
}

fn part(wanted: bool, dlss: bool) -> u32 {
    if wanted && dlss { PART.to_bits() } else { 0 }
}

/// Gives the programs the word, if theirs is free and lies among those they have anyway.
pub(super) fn give(hash: u64, stage: Stage, read: &mut Bindings) {
    let ours = matches!((hash, stage), (STRANDS, Stage::Vertex) | (SMOOTHED, Stage::Pixel | Stage::Quad));
    if ours && WORD < read.word_count() && read.words.iter().all(|w| w.0 != WORD) {
        read.words.push((WORD, Source::Strands));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dlss_and_only_when_asked() {
        assert_eq!([(false, false), (false, true), (true, false)].map(|(wanted, dlss)| part(wanted, dlss)), [0; 3]);
        assert_eq!(f32::from_bits(part(true, true)), 0.5);
        assert!(first_name(Some("1")) && !first_name(Some("0")) && !first_name(None));
    }
}
