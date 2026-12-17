//! Ported from larp-more-better v0.6.3 (gfx_canon.rs, GPL-3.0-or-later).
//!
//! Mesh or vertex with optional pixel stage. The two stages have separate
//! constant blocks, view tables and static samplers. Only the system shift
//! and stride buffers use shared bindings. The PSO retains the host's root
//! flags, shader bytecode, formats, sample mask and fixed-function state.

use super::{
    cs_canon::{Layout, Refusal},
    host::Stage,
};
use larp_shader::{
    HwStage,
    emit::{HostShader, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES},
};
use std::sync::OnceLock;
use windows::Win32::Graphics::Direct3D12::*;

pub(crate) const GFX_UNIFIED_ROOT_ENV: &str = "LARP_GFX_UNIFIED_ROOT";

pub(crate) fn unified_root() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| unified_root_from(std::env::var(GFX_UNIFIED_ROOT_ENV).ok().as_deref()))
}

fn unified_root_from(raw: Option<&str>) -> bool {
    !raw.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "no" | "off"
        )
    })
}

fn try_map(up: &HostShader, ps: Option<&HostShader>, stores: bool) -> Result<Layout, Refusal> {
    let (vis, limit, views): (_, _, &[u8]) = match up.stage {
        HwStage::Ms => (D3D12_SHADER_VISIBILITY_MESH, 4, &[2, 3]),
        HwStage::Vs => (D3D12_SHADER_VISIBILITY_VERTEX, 8, &[0, 2, 3]),
        _ => return Err(Refusal::Stages),
    };
    if ps.is_some_and(|p| p.stage != HwStage::Ps) {
        return Err(Refusal::Stages);
    }
    let pixel = D3D12_SHADER_VISIBILITY_PIXEL;
    let mut root = Layout::default();
    let up_data = root.constants(vis, limit);
    let ps_data = root.constants(pixel, 8);
    let mut up_srvs = vec![(SLOT_TABLES, root.tables(vis))];
    let mut ps_srvs = vec![(SLOT_TABLES, root.tables(pixel))];
    for slot in [SLOT_SHIFTS, SLOT_STRIDES] {
        let param = root.srv(D3D12_SHADER_VISIBILITY_ALL, slot, stores);
        up_srvs.push((slot, param));
        ps_srvs.push((slot, param));
    }
    for &slot in views {
        up_srvs.push((slot, root.srv(vis, slot, stores)));
    }
    let promos = root.promos(pixel, 2);
    root.map_stage(up, vis, up_data, (0, 0), &up_srvs, &[])?;
    if let Some(ps) = ps {
        root.map_stage(ps, pixel, ps_data, promos, &ps_srvs, &[])?;
    }
    Ok(root)
}

/// Supply host::root_signature with the original flags and device. On None
/// continue with the original signature and unmodified stage bindings.
pub(crate) fn try_create<T>(
    bound: &mut [Stage],
    create: impl FnOnce(&[D3D12_ROOT_PARAMETER1], &[D3D12_STATIC_SAMPLER_DESC]) -> Option<T>,
) -> Option<T> {
    if !unified_root() || bound.iter().any(|s| s.translated().replaced) {
        return None;
    }
    let (up, ps) = match &*bound {
        [up] => (up, None),
        [up, ps] => (up, Some(&ps.translated().host)),
        _ => return None,
    };
    let stores = up.translated().stores || bound.get(1).is_some_and(|s| s.translated().stores);
    let root = try_map(&up.translated().host, ps, stores).ok()?;
    root.create(bound, create)
}

#[cfg(test)]
mod tests {
    use super::super::cs_canon::shader;
    use super::*;
    use larp_shader::emit::StaticSampler;

    #[test]
    fn mesh_and_vertex_share_system_srvs_only() {
        for (stage, limit, cost, base) in [(HwStage::Ms, 4, 26, 8), (HwStage::Vs, 8, 32, 9)] {
            let mut up = shader(stage, limit);
            let mut ps = shader(HwStage::Ps, 5);
            up.root_srvs = vec![SLOT_TABLES, SLOT_SHIFTS, 2];
            ps.root_srvs = vec![SLOT_SHIFTS, SLOT_TABLES];
            ps.root_cbvs = vec![129];
            ps.promoted_cbvs = vec![(129, 3, 55)];
            let mapped = try_map(&up, Some(&ps), false).unwrap();
            assert_eq!(mapped.cost(), cost);
            assert_eq!(mapped.stages[0].user_data, Some((0, limit)));
            assert_eq!(mapped.stages[1].user_data, Some((1, 8)));
            assert_eq!(
                mapped.stages[0].root_srvs,
                [(SLOT_TABLES, 2), (SLOT_SHIFTS, 4), (2, base - 2)]
            );
            assert_eq!(
                mapped.stages[1].root_srvs,
                [(SLOT_SHIFTS, 4), (SLOT_TABLES, 3)]
            );
            assert_eq!(mapped.stages[1].promoted_cbvs, [(3, 55, base + 1)]);
            let blob = mapped.serialize();
            let light = try_map(&shader(stage, 0), Some(&shader(HwStage::Ps, 0)), false).unwrap();
            assert_eq!(blob, light.serialize());
            assert_ne!(blob, try_map(&up, Some(&ps), true).unwrap().serialize());
            assert!(!try_map(&up, None, false).unwrap().serialize().is_empty());
        }
    }

    #[test]
    fn stage_local_samplers_cannot_alias() {
        let mut vs = shader(HwStage::Vs, 4);
        let mut ps = shader(HwStage::Ps, 4);
        let a = StaticSampler::from_words([0; 4]);
        let b = StaticSampler { filter: 0x15, ..a };
        vs.static_samplers.push(a);
        ps.static_samplers.push(b);
        let blob = try_map(&vs, Some(&ps), false).unwrap().serialize();
        std::mem::swap(&mut vs.static_samplers, &mut ps.static_samplers);
        assert_ne!(blob, try_map(&vs, Some(&ps), false).unwrap().serialize());
        vs.stage = HwStage::Ms;
        assert_ne!(blob, try_map(&vs, Some(&ps), false).unwrap().serialize());
    }

    #[test]
    fn unsupported_stage_pairs_and_views_keep_the_original_layout() {
        let mut ms = shader(HwStage::Ms, 4);
        let mut ps = shader(HwStage::Ps, 8);
        assert_eq!(try_map(&ps, None, false).err(), Some(Refusal::Stages));
        assert_eq!(try_map(&ms, Some(&ms), false).err(), Some(Refusal::Stages));
        assert_eq!(
            try_map(&shader(HwStage::Vs, 9), None, false).err(),
            Some(Refusal::UserData)
        );
        ps.user_data[0].index = 17;
        assert_eq!(
            try_map(&ms, Some(&ps), false).err(),
            Some(Refusal::UserData)
        );
        ps.user_data.clear();
        ps.root_srvs = vec![2];
        assert_eq!(try_map(&ms, Some(&ps), false).err(), Some(Refusal::RootSrv));
        ms.root_srvs = vec![0];
        assert_eq!(try_map(&ms, None, false).err(), Some(Refusal::RootSrv));
        ms.stage = HwStage::Vs;
        assert!(try_map(&ms, None, false).is_ok());
        ms.root_uavs.push(0);
        assert_eq!(try_map(&ms, None, false).err(), Some(Refusal::RootUav));
        ms.root_uavs.clear();
        ms.promoted_samplers.push((1, 1, 0, 1));
        assert_eq!(try_map(&ms, None, false).err(), Some(Refusal::Promotions));
    }

    #[test]
    fn unified_root_is_reversible() {
        assert!(unified_root_from(None));
        for s in ["0", "OFF", " false ", "No"] {
            assert!(!unified_root_from(Some(s)));
        }
    }
}
