//! What the panels say of the renderer ([`crate::panels`]), in the words `tequila-overlay` has for it.
use tequila_overlay::{Now, Warp};

use super::generate::Generator;
use super::{card, dlss, frames, generate, hdr, hooks, neural, reflex, rr, upscaler, warp};

/// How things stand, for a picture of this size in a window with so many dots an inch, so high inside.
pub(crate) fn now(output: [u32; 2], window: Option<(u32, u32)>) -> Now {
    let who = upscaler::who();
    let number = match who {
        upscaler::Who::Dlss => tequila_overlay::DLSS,
        upscaler::Who::Fsr => tequila_overlay::FSR,
        upscaler::Who::Xess => tequila_overlay::XESS,
        upscaler::Who::Own => 0,
    };
    let drawn = upscaler::draws_for(output);
    let [made, waiting] = hooks::pipelines();
    let (count, by) = (generate::wanted().unwrap_or(0), generate::asked().1);
    let size = (output[0] > 0).then_some((output[0], output[1]));
    Now {
        drawn_for: drawn.map(|(_, [w, h])| [w, h, output[0], output[1]]),
        output: size,
        upscaler: number,
        model: (who == upscaler::Who::Dlss).then(|| dlss::model_letter(rr::on())).flatten(),
        upscaler_version: None,
        ray_reconstruction: who == upscaler::Who::Dlss && rr::on(),
        neural_asked: neural::asked(),
        neural: neural::works(),
        generated_each: count,
        generator: Some(match by {
            Generator::Dlss => "DLSS",
            Generator::Xess => "XeSS",
            Generator::Later(name) => name,
        }),
        hdr: hdr::on(),
        reflex: reflex::now() != 0,
        series_s: std::env::var("LARP_CONSOLE").is_ok_and(|which| which.trim().eq_ignore_ascii_case("series-s")),
        warp: warp::stands().map(|(state, age_ms, warp_deg)| Warp { state, with_fg: true, gpu_us: 0, age_ms, warp_deg }),
        memory: card::groups(),
        card_memory: super::card_memory(),
        card: super::card_name().unwrap_or_default(),
        pipelines: [made, 0, waiting],
        starting: false,
        world_for: frames::world_for(),
        window,
    }
}
