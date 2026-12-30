//! What the player wants of the engine's light: whether rays find anything, and which of its passes run (`docs/PC_RENDER.md`, "Light the player leaves
//! out").
//!
//! A pass is known by the sums of its programs ([`super::created::hash`]). One that is left out is not recorded, and what it writes stays as it was (but
//! for the picture of the far shadows, [`far_clears`]), so a change counts from the next frame on. Which programs these are, and that a picture goes on
//! without them, is from Darner's `lighting_passes.rs` and `rt_mode.rs` (GPL-3.0-or-later).
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};

use larp_game::settings::Light;

use super::desc::{Pipeline, Stage};
use super::pack::{PROVE_FIRST, Pack};
use super::rr::switches::{self, Switches};
use super::theirs;

/// The light in the water's volume, in tiles.
const WATER: u8 = 1;
/// The sun's (or the moon's) far shadows, by rays: all four trace along one direction. The engine's masks go on reading their picture (each texel: the root
/// of the light in the low byte, how many frames it has seen above that). Left out while the game runs, the shadows of the last frame would stay in it;
/// left out from the start, whatever the memory held, and nought is full shadow. Whether the engine clears it by itself is not known, so it is
/// written full of light once ([`far_clears`], `Recorder::light_the_far_shadows`).
const DISTANT: u8 = 2;
/// The heap's defragmentation and the shimmering air.
const PASSES: u8 = 4;
/// What the frames before had of the layer one sees through: without rays glasses glow indoors with it.
const GLASS: u8 = 8;
/// The sun's shadows on what is mirrored, by rays (`reflections.ini` alone leaves them out). Both only set the bit for shadow in the record of
/// each ray, and only where something is in the way. That record holds the ray's hit, so the reflection's own trace should write it anew in each frame
/// (not followed to its writer): nothing is cleared, and what is mirrored from outside the sun's shadow maps is lit as if nothing stood before the sun.
const REFLECTED: u8 = 16;

const PARTS: [(u64, u8); 11] = [
    (0x5dc3_b259_8662_2949, WATER),
    (0x6f22_5b64_1c5b_0708, WATER),
    (0xa1b2_0bc4_7e3c_9597, DISTANT),
    (0xe8c9_6235_8d86_2e3f, DISTANT),
    (0x1782_9ac7_1aab_4e8d, DISTANT),
    (0xafee_a48b_bb99_13ad, DISTANT),
    (0x0238_4a60_fda6_f2d0, PASSES),
    (0x731a_3917_1b56_8298, PASSES),
    (0x3499_2f2b_65a7_89a5, GLASS),
    (0x0873_f80d_d84a_3c5c, REFLECTED),
    (0x51ad_a146_938b_49a2, REFLECTED),
];

/// The two of [`REFLECTED`] in the version that goes over from the shadow map to rays little by little, not at a line (`larp_pack::BLEND`;
/// `SHADOW_BLEND` in their sources).
pub(super) const SHADOW_BLEND: u8 = 86;
const BLENDED: [u64; 2] = [0x0873_f80d_d84a_3c5c, 0x51ad_a146_938b_49a2];

/// Those forms, to be made at the start whatever `shadow_blend` says: it may change while the game runs.
pub(super) fn forms() -> Vec<(u64, u8)> {
    BLENDED.into_iter().filter(|&hash| !theirs::wanted(hash)).map(|hash| (hash, SHADOW_BLEND)).collect()
}

/// The same, as far as `pack` has them (an older one does not) and runs our own usual form of the program: a mod's goes before both.
pub(super) fn forms_in(pack: &Pack) -> Vec<(u64, u8)> {
    let ours = |hash| match (pack.second(hash, Stage::Compute, PROVE_FIRST), pack.program(hash, Stage::Compute)) {
        (Some(Ok(own)), Ok(runs)) => own.code[..] == runs.code[..],
        _ => false,
    };
    forms().into_iter().filter(|&(hash, form)| matches!(pack.second(hash, Stage::Compute, form), Some(Ok(_))) && ours(hash)).collect()
}

/// The form compute program `hash` runs in now by `shadow_blend` (nothing said: on); 0: its usual one.
#[inline]
pub(super) fn form(hash: u64) -> u8 {
    if BLENDED.contains(&hash) && switches::now().shadow_blend.unwrap_or(true) && !theirs::wanted(hash) { SHADOW_BLEND } else { 0 }
}

/// The pictures of the far shadows ([`super::textures::Tex`]'s numbers, which nobody gets twice) that are full of light since those passes were left out.
static LIT: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// There are such.
static ANY_LIT: AtomicBool = AtomicBool::new(false);

fn far(hash: Option<u64>) -> bool {
    PARTS.iter().any(|&(of, part)| part == DISTANT && hash == Some(of))
}

/// Whether compute program `hash`, which is not recorded, is one of the far shadows' that the player leaves out, and its picture is to be full of light
/// in their place (`far_shadow_clear`; nothing said: on).
pub(super) fn far_clears(hash: Option<u64>) -> bool {
    far(hash) && switches::now().far_shadow_clear.unwrap_or(true) && left_out(DISTANT)
}

/// Whether picture `id` is that already.
pub(super) fn far_is_lit(id: u32) -> bool {
    LIT.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
}

/// It is now.
pub(super) fn far_lit(id: u32) {
    let mut lit = LIT.lock().unwrap_or_else(|e| e.into_inner());
    if lit.len() == 64 {
        lit.remove(0);
    }
    lit.push(id);
    ANY_LIT.store(true, Relaxed);
}

/// Compute program `hash` is recorded: if it is one of the far shadows', the pictures have shadows again.
#[inline]
pub(super) fn traced(hash: Option<u64>) {
    if ANY_LIT.load(Relaxed) && far(hash) {
        let mut lit = LIT.lock().unwrap_or_else(|e| e.into_inner());
        lit.clear();
        ANY_LIT.store(false, Relaxed);
    }
}

/// Which of them the player leaves out.
static WITHOUT: AtomicU8 = AtomicU8::new(0);
/// Whether he wants rays to find anything.
static RAYS: AtomicBool = AtomicBool::new(true);

/// The player chooses (nothing: as it usually is).
pub(crate) fn set(of: Light, value: Option<f64>) {
    let keep = value != Some(0.0);
    let part = match of {
        Light::Rays => return RAYS.store(keep, Relaxed),
        Light::ShadowLift => return super::laid::set_lift(value.unwrap_or(0.0) as f32),
        Light::Estimate | Light::Neutral | Light::Reflections | Light::Air | Light::Mirror => return super::recorder::estimate::set(of, value),
        Light::RaysBuild | Light::RaysTriangles | Light::RaysCompaction => return,
        Light::DistantShadows => DISTANT,
        Light::Water => WATER,
        Light::Passes => PASSES,
    };
    if keep { WITHOUT.fetch_and(!part, Relaxed) } else { WITHOUT.fetch_or(part, Relaxed) };
}

/// Whether rays find anything in this run: as it was wanted when somebody first asked. (The engine takes the memory for what they find as it loads it.)
pub(super) fn rays() -> bool {
    static SAID: OnceLock<bool> = OnceLock::new();
    *SAID.get_or_init(|| {
        let traces = super::card::traces();
        // Darner f45d664 (GPL-3.0-or-later). Hardware capability alone must not suppress a draw.
        let wanted = RAYS.load(Relaxed) && std::env::var("LARP_PC_RENDER_RAYS").map_or(true, |v| v.trim() != "0");
        let on = traces && wanted;
        if !traces {
            tracing::warn!("PC renderer: this card traces no rays out of ordinary programs (DXR 1.1): the game runs with ray tracing off");
        }
        if !on {
            tracing::info!("PC renderer: ray tracing is off: nothing is built for rays, and they find nothing");
        }
        if !wanted {
            WITHOUT.fetch_or(GLASS, Relaxed);
        }
        on
    })
}

/// Which of the passes a pipeline belongs to.
pub(super) fn part_of(of: &Pipeline) -> u8 {
    part([of.compute, of.mesh, of.vertex, of.pixel])
}

fn part(programs: [Option<u64>; 4]) -> u8 {
    PARTS.iter().filter(|(hash, _)| programs.contains(&Some(*hash))).fold(0, |all, (_, part)| all | part)
}

/// Whether it is not recorded now.
pub(super) fn left_out(part: u8) -> bool {
    part != 0 && part & without(WITHOUT.load(Relaxed), switches::now()) != 0
}

/// What the player leaves out, with what `reflections.ini` says of the sun, which goes before it.
fn without(player: u8, file: Switches) -> u8 {
    let far = file.distant_sun.map_or(player & DISTANT, |on| if on { 0 } else { DISTANT });
    player & !DISTANT | far | if file.reflected_sun { 0 } else { REFLECTED }
}

/// What the player chose is the process's, not a test's: whoever changes it holds this.
#[cfg(test)]
pub(super) static CHOICES: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_is_left_out_while_the_player_wants_it() {
        let _guard = CHOICES.lock().unwrap_or_else(|e| e.into_inner());
        let of = |hash| part([Some(hash), None, None, None]);
        let (water, far, other) = (of(PARTS[1].0), of(PARTS[3].0), of(1));
        assert_eq!((water, far, other), (WATER, DISTANT, 0));
        assert_eq!(part([None, None, Some(1), Some(PARTS[7].0)]), PASSES);
        let now = || [water, far, other].map(left_out);
        assert_eq!(now(), [false; 3]);
        set(Light::Water, Some(0.0));
        assert_eq!(now(), [true, false, false]);
        set(Light::DistantShadows, Some(0.0));
        set(Light::Water, None);
        assert_eq!(now(), [false, true, false]);
        set(Light::DistantShadows, Some(1.0));
        assert_eq!(now(), [false; 3]);
    }

    /// (Without a `reflections.ini`, where both switches are on.)
    #[test]
    fn a_picture_of_far_shadows_is_lit_once_until_they_are_traced_again() {
        let _guard = CHOICES.lock().unwrap_or_else(|e| e.into_inner());
        let (far, water) = (Some(PARTS[2].0), Some(PARTS[1].0));
        assert!(!far_clears(far), "it is recorded");
        set(Light::DistantShadows, Some(0.0));
        set(Light::Water, Some(0.0));
        assert!(PARTS[2..6].iter().all(|p| far_clears(Some(p.0))) && !far_clears(water) && !far_clears(None));
        set(Light::Water, None);
        // (No texture of another test has these.)
        let ids = [u32::MAX, u32::MAX - 1];
        far_lit(ids[0]);
        assert_eq!(ids.map(far_is_lit), [true, false]);
        far_lit(ids[1]);
        traced(water);
        traced(None);
        assert_eq!(ids.map(far_is_lit), [true; 2]);
        traced(far);
        assert_eq!(ids.map(far_is_lit), [false; 2]);
        for id in 0..100 {
            far_lit(id);
        }
        assert_eq!((far_is_lit(35), far_is_lit(36), LIT.lock().unwrap().len()), (false, true, 64));
        traced(far);
        set(Light::DistantShadows, None);
    }

    #[test]
    fn the_reflected_sun_has_a_form_of_its_own_and_nothing_else_has() {
        assert_eq!((Switches::default().shadow_blend, Switches::default().far_shadow_clear), (None, None), "what nobody said is on");
        assert_eq!(forms(), BLENDED.map(|hash| (hash, SHADOW_BLEND)));
        assert_eq!([BLENDED[0], BLENDED[1], PARTS[2].0, 1].map(form), [SHADOW_BLEND, SHADOW_BLEND, 0, 0]);
        // Nobody else swaps these: the recorder asks one after the other.
        let others = [super::super::raw::forms(), super::super::raw_shadows::all()].concat();
        assert!(others.iter().all(|(hash, _)| !BLENDED.contains(hash)));
        assert_eq!(BLENDED.map(|hash| part([Some(hash), None, None, None])), [REFLECTED; 2]);
    }

    #[test]
    fn the_file_goes_before_the_player_s_choice_of_far_shadows() {
        let file = Switches::default();
        assert_eq!([0, WATER | DISTANT].map(|player| without(player, file)), [0, WATER | DISTANT]);
        let off = Switches { distant_sun: Some(false), reflected_sun: false, ..file };
        assert_eq!(without(WATER, off), WATER | DISTANT | REFLECTED);
        assert_eq!(without(WATER | DISTANT, Switches { distant_sun: Some(true), ..file }), WATER);
        assert_eq!([PARTS[9].0, PARTS[10].0].map(|hash| part([Some(hash), None, None, None])), [REFLECTED; 2]);
    }
}
