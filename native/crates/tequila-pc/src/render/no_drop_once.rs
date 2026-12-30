//! Programs that are never left out while their pipeline is made (`docs/PC_RENDER.md`, "Draws that are never left out").
//!
//! A draw whose pipeline is not there waits for it, and one that may come late ([`super::programs::may_come_late`]) only as long as the frame's budget
//! lasts (`LARP_PIPELINE_WAIT_MS`). What is left out then has to come again by itself. The engine draws many things once and keeps the result: the tables
//! its lights are read from, a character's skin and clothes, pages of the ground's virtual texture, the far cascades of the sun's shadow, portraits. It never
//! looks whether they were drawn. Nearly all of them are told by what they draw into. The programs here are not: they look like glass or hair in the
//! picture, and nobody saw that they are drawn again with each frame. So they wait for their pipeline, however long the driver takes.
//!
//! The finding and the rule (a draw waits for a pipeline that was put off) are EngineHook's (`dfd0ad8`,
//! `enginehook-adapter/src/pipeline_deferred` and `enginehook-d3d12/src/pipeline/prepare/deferred.rs`, GPL-3.0-or-later).
use std::sync::OnceLock;

use super::desc::Pipeline;

/// Pixel programs that draw into targets like the picture's, and of which nobody saw that they come again with each frame.
const ONCE: [u64; 28] = [
    // `PS_StudioPedTextured_Eight`: eyes, hair and glasses of a portrait.
    0x0429_7025_d4d1_c7d2,
    0x0b9a_d6a0_7878_9b24,
    0x1144_bd85_b1f7_8e34,
    0x1c84_5098_7aed_28b6,
    0x22c4_b783_40fa_88a9,
    0x2624_06e2_8964_8ab3,
    0x2d39_d042_e9ec_c70b,
    0x41d8_54e1_f62a_9f0d,
    0x48dc_b306_9bb2_10f3,
    0x7acd_6341_e708_697d,
    0x8375_dadb_5040_7c89,
    0x8eba_26d4_abcc_f2ce,
    0x9ad9_5969_0b63_ad02,
    0xa188_c075_47fd_55ee,
    0xa8e5_2249_9f27_7924,
    0xb052_0949_34bf_e924,
    0xb462_78f4_cb06_2906,
    0xb8ae_dbc6_a86e_4ce3,
    0xc097_2624_5601_78bc,
    0xdd28_5116_21aa_ada8,
    0xddf7_cf09_5c49_366e,
    0xed87_48e4_50d5_57e0,
    0xf27e_a913_3bda_91a1,
    0xf6de_be38_acf4_52d0,
    // The sky in a cube that reflections read: `ps_sky_`, `ps_stars_`, `ps_moon_cube_reflection`, `ps_sun_cube_reflection_scattering`.
    0xeab0_2da2_8f1c_99d9,
    0x6937_95a7_3217_af97,
    0x7cbe_3422_3b09_04e4,
    0xabb9_2437_6e6c_f494,
];

/// `LARP_PC_NO_DROP_ONCE=0`: these go by their state alone, as all others do.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = super::dlss_inputs::says("LARP_PC_NO_DROP_ONCE");
        tracing::info!(on, "PC renderer: programs of portraits and of the reflections' sky wait for their pipeline and are never left out (LARP_PC_NO_DROP_ONCE)");
        on
    })
}

/// Whether what this pipeline draws may be drawn once and kept, though its state looks like something of the picture.
pub(super) fn is_kept(of: &Pipeline) -> bool {
    of.pixel.is_some_and(|p| ONCE.contains(&p)) && on()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_these_programs_are_kept() {
        let of = |pixel| Pipeline { pixel, ..Pipeline::compute(7, 0) };
        assert!(ONCE.iter().all(|&p| is_kept(&of(Some(p))) == on()));
        assert!(!is_kept(&of(None)) && !is_kept(&of(Some(0xf87d_da0c_8e09_d11c))));
        let mut different = ONCE.to_vec();
        different.sort_unstable();
        different.dedup();
        assert_eq!(different.len(), ONCE.len());
    }
}
