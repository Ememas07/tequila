//! What a mirror shows, painted at the texture level of the whole way: eye to mirror to thing.
//!
//! What a reflected ray hits is painted by one of the game's programs for that, one for each kind of material. It takes the level of its textures from
//! how far the ray went, as if the eye stood at the mirror: things behind a window 60 metres off are read at the finest level, where a pixel is many
//! texels wide. They glitter, and Ray Reconstruction has to put that to rest. 658 programs of the pack count the eye's way to the mirror, too
//! (`larp-pack`, `levels.rs`), but for its first metres, which stand in a word of their constants ([`super::plan::Source::NearMirrors`]). So nearer
//! mirrors show what they did, from there on the level rises without a step, and with more metres than there are nothing is counted: that is how it is
//! turned off while the game runs. The light of the room, which half of these programs paint as well, adds nothing.
//!
//! `mirror_levels` in `reflections.ini` ([`super::rr::switches`]) goes before `LARP_HIT_LEVELS`; on unless one says otherwise. A pack from before
//! these programs were changed does not ask for the word, and nothing here does anything.
//!
//! The finding, the rule and the five metres are LarpSandwich Native's (MochaMishu, `render/hit_levels.rs`, GPL-3.0-or-later).
use std::sync::OnceLock;

/// Mirrors nearer than this many metres show what they did, and so much is taken off the way to all others.
const NEAR: f32 = 5.0;

/// The word for the programs: how many metres of the way to a mirror do not count.
pub(super) fn near() -> u32 {
    static ASKED: OnceLock<bool> = OnceLock::new();
    let on = super::rr::switches::now().mirror_levels.unwrap_or_else(|| *ASKED.get_or_init(|| asked(std::env::var("LARP_HIT_LEVELS").ok().as_deref())));
    near_of(on).to_bits()
}

/// (As with the other variables of reflections: whatever is no word for off is on.)
fn asked(said: Option<&str>) -> bool {
    !said.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no"))
}

fn near_of(on: bool) -> f32 {
    if on { NEAR } else { f32::MAX }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_on_unless_it_is_turned_off() {
        assert!([None, Some(""), Some("1"), Some("on")].map(asked).iter().all(|&on| on));
        assert!(![Some("0"), Some(" Off "), Some("false"), Some("no")].map(asked).iter().any(|&on| on));
        assert_eq!([true, false].map(near_of), [5.0, f32::MAX]);
        // What the programs add to the way, `max(0, mirror - near)`: nothing where it is off, however far the mirror is.
        let added = |on: bool, mirror: f32| (mirror - near_of(on)).max(0.0);
        assert_eq!([(true, 4.0), (true, 5.0), (true, 60.0), (false, 1e9)].map(|(on, mirror)| added(on, mirror)), [0.0, 0.0, 55.0, 0.0]);
    }
}
