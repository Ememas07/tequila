//! The sun's raw traces ([`super::super::raw_shadows`]), in which chain-link fences and gratings have a shadow.
//!
//! Those a pack was made with let the sun through nearly everything that has holes but leaves: what is near, by marks of its material that say nothing of
//! that, and what only the far query meets, always. So a fence had the shadow of its poles alone. These go by the rules of the usual programs
//! (`shaders/replace/sun_leaf_alpha.hlsli`). The source is `shaders/replace/raw`, of which a new pack is made as well; here they are for the packs there
//! are, built as `crates/larp-pack/build.rs` builds them:
//! `dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D LARP_SUN_BLOCK=1 -I shaders/replace/raw -I shaders/native-replace -I shaders/replace`.
use super::*;

/// By hash.
static TRACES: [(u64, &[u8]); 3] = [
    (0x693d_1d78_7d4a_22eb, include_bytes!("../../../shaders/programs/693d1d787d4a22eb_raw.dxil")),
    (0x7ec1_22fc_9eed_f367, include_bytes!("../../../shaders/programs/7ec122fc9eedf367_raw.dxil")),
    (0xffd9_788b_a9fe_c033, include_bytes!("../../../shaders/programs/ffd9788ba9fec033_raw.dxil")),
];

/// The raw form of program `hash`, of which a pack has `code`.
pub(in super::super) fn of(hash: u64, stage: Stage, code: &[u8]) -> Option<&'static [u8]> {
    if stage != Stage::Compute {
        return None;
    }
    let new = TRACES.iter().find(|t| t.0 == hash)?.1;
    (traces(code) == traces(new) && declared(code)? == declared(new)?).then_some(new)
}

/// Another name while they run, so that they are compiled before play.
pub(super) fn named(base: super::super::compiled::Name) -> super::super::compiled::Name {
    named_with(base, super::super::raw_shadows::asked())
}

fn named_with(base: super::super::compiled::Name, asked: bool) -> super::super::compiled::Name {
    use super::super::compiled::name;
    if !asked {
        return base;
    }
    TRACES.iter().fold(base, |of, (hash, code)| name(name(of, &hash.to_le_bytes()), blake3::hash(code).as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::super::super::pack::{Pack, RAW_SHADOWS, tests::real};
    use super::*;

    #[test]
    fn each_stands_for_what_binds_the_same() {
        for (hash, code) in TRACES {
            assert!(code.starts_with(b"DXBC") && word(code, 24).unwrap() as usize == code.len(), "{hash:016x}");
            assert!(traces(code) && !declared(code).unwrap().is_empty(), "{hash:016x}");
            assert_eq!(of(hash, Stage::Compute, code).unwrap().as_ptr(), code.as_ptr());
            assert!(of(hash, Stage::Pixel, code).is_none());
            assert!(of(hash ^ 1, Stage::Compute, code).is_none());
            assert!(of(hash, Stage::Compute, b"no container").is_none());
            let mut other = code.to_vec();
            let psv = other.windows(4).position(|w| w == b"PSV0").unwrap() + 8;
            let list = psv + 4 + word(&other, psv).unwrap() as usize;
            other[list + 8 + 8] ^= 1;
            assert!(of(hash, Stage::Compute, &other).is_none(), "another binding");
        }
    }

    #[test]
    fn without_raw_shadows_no_name_changes() {
        let base = named_without(None);
        assert_eq!(named_with(base, false), base);
        assert_ne!(named_with(base, true), base);
    }

    /// (`TEQUILA_TEST_PACK`.)
    #[test]
    fn they_run_in_the_place_of_the_real_packs() {
        if !real().exists() {
            return;
        }
        let pack = Pack::open(&real()).unwrap();
        for (hash, new) in TRACES {
            let form = pack.second(hash, Stage::Compute, RAW_SHADOWS).unwrap_or_else(|| panic!("{hash:016x}")).unwrap();
            assert_eq!(&*form.code, new, "{hash:016x}");
            assert_ne!(&*pack.program(hash, Stage::Compute).unwrap().code, new, "{hash:016x}: the usual form stays");
        }
    }
}
