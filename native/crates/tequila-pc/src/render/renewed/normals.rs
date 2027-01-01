//! What is kept of each triangle beside a structure for rays (`../rays.rs`, "Corners" in `native/docs/PC_RENDER.md`): the direction it faces, in
//! 8 bytes, in the place of its three corners in 36.
//!
//! Six programs, the reflections', look up the triangle a ray hit. All of them want its corners for one thing: two edges, each made as long as one,
//! and the unit vector across both. That one is worked out when the structure is built (`shaders/rays_normals.hlsl`), and the programs here make
//! three corners of it that face the same way (`shaders/programs/kept_normals.hlsli`). `shaders/programs/build_normals.py` makes them from
//! `shaders/replace` and `shaders/native-replace`, which stay as they are, and so does the pack.
//!
//! They read both forms, and the first word of what is kept says which it is. So the corners stay where any of the six is somebody else's (the
//! title's own, a shader mod's), where one of the shaders they are made from was changed since (`build_normals.rs`), and where path tracing is on,
//! whose programs read corners. They also stay on every NVIDIA card that traces rays: VIPT (`../vipt.rs`) reads corners too, and can be turned on at any
//! time, when the structures are long built. `LARP_PC_RT_NORMALS=0` keeps them everywhere.
use super::super::pack::Pack;
use super::*;

const SWITCH: &str = "LARP_PC_RT_NORMALS";

/// Whether the programs here are made from the shaders as they are (`build_normals.rs`), and whether those have the change of #147.
const CURRENT: bool = !matches!(env!("RAY_NORMALS_CURRENT").as_bytes(), b"0");
const WITH_147: bool = matches!(env!("RAY_NORMALS_CURRENT").as_bytes(), b"2");

/// Writes it. Its constants are those of `positions` in `rays.hlsl`.
pub(in super::super) static WRITES: &[u8] = include_bytes!("../../../shaders/rays_normals.dxil");

/// The fifth with the change of `Ememas07/tequila` #147 by freshdyn0: every reflected ray looks for the holes in leaves and fences.
const LEAVES_147: &[u8] = include_bytes!("../../../shaders/programs/6d7fe7745ab9c6d8_normals_147.dxil");

/// By hash, rising.
static READ: [(u64, &[u8]); 6] = [
    (0x08e5_0a38_1bf0_a55d, include_bytes!("../../../shaders/programs/08e50a381bf0a55d_normals.dxil")),
    (0x0fa0_a1fc_b90a_8d21, include_bytes!("../../../shaders/programs/0fa0a1fcb90a8d21_normals.dxil")),
    (0x381e_f164_94cc_782d, include_bytes!("../../../shaders/programs/381ef16494cc782d_normals.dxil")),
    (0x41d9_4341_5588_0e8a, include_bytes!("../../../shaders/programs/41d9434155880e8a_normals.dxil")),
    (0x6d7f_e774_5ab9_c6d8, if WITH_147 { LEAVES_147 } else { include_bytes!("../../../shaders/programs/6d7fe7745ab9c6d8_normals.dxil") }),
    (0x8e5d_070d_8d47_93ea, include_bytes!("../../../shaders/programs/8e5d070d8d4793ea_normals.dxil")),
];

fn asked() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| CURRENT && super::super::dlss_inputs::says(SWITCH))
}

/// The program for `hash`, of which a pack has `code`.
pub(super) fn of(hash: u64, stage: Stage, code: &[u8]) -> Option<&'static [u8]> {
    of_with(hash, stage, code, asked())
}

fn of_with(hash: u64, stage: Stage, code: &[u8], asked: bool) -> Option<&'static [u8]> {
    if !asked || stage != Stage::Compute {
        return None;
    }
    let new = READ[READ.binary_search_by_key(&hash, |r| r.0).ok()?].1;
    (traces(code) == traces(new) && declared(code)? == declared(new)?).then_some(new)
}

/// Another name with them, so that they are compiled before play.
pub(super) fn named(base: super::super::compiled::Name) -> super::super::compiled::Name {
    named_with(base, asked())
}

fn named_with(base: super::super::compiled::Name, asked: bool) -> super::super::compiled::Name {
    use super::super::compiled::name;
    if !asked {
        return base;
    }
    READ.iter().fold(base, |of, (hash, code)| name(name(of, &hash.to_le_bytes()), blake3::hash(code).as_bytes()))
}

static KEPT: OnceLock<bool> = OnceLock::new();

/// Says for this run which is kept. Call it when the pack is whole, and before the first structure.
pub(in super::super) fn settle(pack: &Pack) {
    let traced = super::super::pt::boot_override().is_some_and(|mode| mode as u8 != 0) || super::super::pt::gi_only_asked();
    let vendor = super::super::card::get().map_or(0, |card| card.vendor);
    let kept = asked() && !traced && !may_trace_paths(vendor, super::super::card::traces()) && all_ours(pack);
    let _ = KEPT.set(kept);
    tracing::info!("PC renderer: beside structures for rays {} is kept of each triangle ({SWITCH})", if kept { "the direction" } else { "every corner" });
}

/// Whether VIPT could be turned on while the game runs: it needs Ray Reconstruction, so an NVIDIA card. (Whether that is there is not known yet.)
fn may_trace_paths(vendor: u32, traces: bool) -> bool {
    vendor == super::super::driver_profile::NVIDIA && traces
}

fn all_ours(pack: &Pack) -> bool {
    READ.iter().all(|(hash, code)| pack.program(*hash, Stage::Compute).is_ok_and(|p| *p.code == **code))
}

/// Whether directions are kept, and no corners.
pub(in super::super) fn kept() -> bool {
    KEPT.get().is_some_and(|&kept| kept)
}

/// The bytes kept of a triangle.
pub(in super::super) fn bytes() -> u64 {
    if kept() { 8 } else { 36 }
}

#[cfg(test)]
#[path = "normals_tests.rs"]
mod tests;
