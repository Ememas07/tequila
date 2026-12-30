//! The paint of cars, whose fine patterns take their samplers from a set of their own (`native/docs/PC_RENDER.md`, "Sharpness at a slant").
//!
//! The renderer raises the anisotropy of the title's samplers. The 55 pixel programs that draw the liveries of cars say themselves how fast they go over
//! their texture: they stretch what the card takes for a pixel's step along the longer side, and count on the few taps the title asks for. With 16
//! taps the card goes down to a level fine enough for the shorter side and steps over what lies between its taps: thin lines of a livery fall to pieces
//! at a slant, and are gone further away. So the renderer has the title's samplers once more, [`DESCRIBED`] slots on, with the title's own anisotropy,
//! and these programs take theirs from there.
//!
//! Found and first mended by Darner (trustno1-coder, `darner-pack`, GPL-3.0-or-later; its converter has a switch for it). Here the translator stays as it
//! is, or every pack would be made anew for 55 programs: the console's code is changed before it is translated. It names each sampler by its place in
//! the heap, `s_load_dwordx4 s[..], s[heap], 16 * slot`.
use larp_shader::native::RootType;
use larp_shader::{Container, FourCC, HwStage, gfx10};

use super::native;

/// The renderer's second set of the title's samplers begins here (`render/views.rs`).
const DESCRIBED: u32 = 256;
/// The title has so many slots at the most.
const TITLES: u32 = 128;
/// Bytes of a sampler in the console's heap.
const SAMPLER: u32 = 16;
/// Goes up when these programs come out otherwise: then they are made again ([`super::recipe`]).
pub(super) const CHANGE: u64 = 1;

pub(super) const PATTERNS: [u64; 55] = [
    0x012a_82c0_89af_d62f, 0x065e_73bd_90e8_4f53, 0x0733_0ba2_0a63_42dd, 0x0985_df64_32c9_f8ad, 0x0a95_d1bb_9f84_aaeb, 0x0ba6_ba15_1868_9d88,
    0x0cd6_a505_c841_5dd0, 0x0d28_ae16_0c9e_5a6b, 0x1156_104e_df8d_c9a2, 0x12b5_b5f4_f31e_dfe6, 0x144c_ac75_92e5_aeb9, 0x166f_b96b_4a45_84e0,
    0x1907_32d6_0fdd_ba88, 0x2439_dd6b_9a61_b29e, 0x353b_3016_091a_e982, 0x3e19_6174_b56e_c82c, 0x3e50_f26a_f67d_c3af, 0x4327_32f9_8f99_efad,
    0x49e9_7226_0733_15f2, 0x4b3d_2c8f_7a15_e7a1, 0x4b57_2ca3_9bda_8b09, 0x4dd6_371f_017b_eced, 0x5107_e499_c276_4268, 0x55d0_d745_346d_a34c,
    0x57d9_ad2e_fb77_ffc4, 0x5929_3999_0765_7ce3, 0x5f39_b72d_cf69_8fe2, 0x6412_fbae_d77d_d639, 0x64b5_7f58_dd7e_a084, 0x64e7_c5ab_8f17_e470,
    0x670d_9901_5494_8940, 0x687c_4d95_8d91_8550, 0x6d53_242b_6f1a_62c6, 0x77dc_d54f_0a46_e795, 0x77e1_6481_458e_c8e1, 0x7cde_9dbd_36a4_8d0c,
    0x80f5_d53c_4a14_4871, 0x8d14_ce4f_82fa_e8c5, 0x8d4c_1719_c605_b3cb, 0x9454_2f36_dc21_e7db, 0xb3e1_8290_c534_283d, 0xc421_da89_dcdc_9cf2,
    0xc7f3_33cc_10f0_910a, 0xc8ef_e29f_7e4b_0685, 0xcaa3_e803_418e_80e9, 0xcb22_17ce_e600_0a61, 0xd2f0_cfc1_90f1_731f, 0xde94_fbab_b023_c1c0,
    0xe59d_d740_fd84_53ed, 0xf015_e3de_1efb_27b2, 0xf07c_8cb1_b545_f986, 0xf640_42c1_170d_2109, 0xf87c_c0fc_a6d1_4ba9, 0xfc0a_6458_8899_7237,
    0xfef1_fe8b_e5ec_c566,
];

/// The container of program `hash` with its samplers from the second set. `None`: it is none of them.
pub(super) fn described(hash: u64, container: &[u8]) -> Option<Result<Vec<u8>, String>> {
    PATTERNS.binary_search(&hash).is_ok().then(|| {
        let native = native(container)?;
        if native.stage != HwStage::Ps {
            return Err("no pixel program".to_owned());
        }
        let heap = native.layout.iter().find(|p| p.root == RootType::SamplerHeap).ok_or("it does not look into the heap of the samplers")?;
        let code = moved(&native.code, native.stage.user_sgpr(heap.user_data))?;
        with_code(container, &native.code, &code)
    })
}

/// `code` with every sampler from the second set. `heap`: the register with the heap's address.
fn moved(code: &[u8], heap: u8) -> Result<Vec<u8>, String> {
    // (The scalar loads of memory, `s_load_dword` to `s_load_dwordx16`, whose offset is a constant alone.)
    const NO_REGISTER: u32 = 0x7d;
    let mut out = code.to_vec();
    let mut some = false;
    for i in gfx10::decode(code).map_err(|e| e.to_string())? {
        if i.encoding != gfx10::Encoding::Smem || i.opcode > 4 || (i.words[0] & 0x3f) * 2 != u32::from(heap) {
            continue;
        }
        let (at, offset) = (i.offset + 4, i.words[1] & 0x1f_ffff);
        if i.words[1] >> 25 != NO_REGISTER || !offset.is_multiple_of(SAMPLER) || offset >= TITLES * SAMPLER || i.opcode != 2 {
            return Err(format!("a load at {:#x} that is none of a sampler", i.offset));
        }
        out[at..at + 4].copy_from_slice(&(i.words[1] + DESCRIBED * SAMPLER).to_le_bytes());
        some = true;
    }
    some.then_some(out).ok_or_else(|| "it loads no sampler".to_owned())
}

fn word(bytes: &[u8], at: usize) -> Result<u32, String> {
    bytes.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four bytes"))).ok_or_else(|| "it is cut short".to_owned())
}

/// `container` with `new` where its native program has `old`, which is as long. (Its layout: `larp_shader::native` and `dxbc`.)
fn with_code(container: &[u8], old: &[u8], new: &[u8]) -> Result<Vec<u8>, String> {
    const INDEX: usize = 0x18;
    const NATIVE: u32 = 0x0d;
    const HEAD: usize = 0x18;
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let part = c.part(FourCC::DXIL).ok_or("no program in it")?;
    let mut found = None;
    for i in 0..word(part.data, INDEX + 4)? as usize {
        let entry = INDEX + 12 + 12 * i;
        if word(part.data, entry)? != NATIVE {
            continue;
        }
        let (from, size) = (word(part.data, entry + 4)? as usize, word(part.data, entry + 8)? as usize);
        let blob = part.data.get(from..from + size).ok_or("it is cut short")?;
        let mut code = vec![0; word(blob, 16)? as usize];
        let stream = blob.get(HEAD..HEAD + word(blob, 8)? as usize).ok_or("it is cut short")?;
        let (all, how) = zlib_rs::decompress_slice(&mut code, stream, zlib_rs::InflateConfig::default());
        if how != zlib_rs::ReturnCode::Ok || all.len() != word(blob, 16)? as usize {
            return Err(format!("its code does not unpack: {how:?}"));
        }
        for at in (0..(code.len() + 1).saturating_sub(old.len())).filter(|&at| code[at..].starts_with(old)) {
            if found.replace((entry, blob[..HEAD].to_vec(), at, code.clone())).is_some() {
                return Err("its code is in it twice".to_owned());
            }
        }
    }
    let (entry, mut blob, at, mut code) = found.ok_or("its code is not in it")?;
    code[at..at + new.len()].copy_from_slice(new);
    let mut stream = vec![0; zlib_rs::compress_bound(code.len())];
    let (packed, how) = zlib_rs::compress_slice(&mut stream, &code, zlib_rs::DeflateConfig::default());
    if how != zlib_rs::ReturnCode::Ok {
        return Err(format!("its code does not pack: {how:?}"));
    }
    blob[8..16].copy_from_slice(&(packed.len() as u64).to_le_bytes());
    blob.extend_from_slice(packed);
    blob.resize(blob.len().next_multiple_of(4), 0);
    // Behind all there is of the part, and the parts behind that so much further on.
    let from = part.data.len().next_multiple_of(4);
    let more = from - part.data.len() + blob.len();
    let (begin, end) = (part.offset + 8, part.offset + 8 + part.data.len());
    let mut out = c.raw[..end].to_vec();
    out.resize(begin + from, 0);
    out.extend_from_slice(&blob);
    out.extend_from_slice(&c.raw[end..]);
    let mut put = |at: usize, value: usize| out[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
    put(begin + entry + 4, from);
    put(begin + entry + 8, blob.len());
    put(part.offset + 4, part.data.len() + more);
    put(0x18, c.size + more);
    for (i, p) in c.parts.iter().enumerate().filter(|(_, p)| p.offset >= end) {
        put(0x20 + 4 * i, p.offset + more);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `s_load_dwordx4 s[24:27], s[base], offset`, and the end of a program.
    fn load(base: u32, offset: u32) -> Vec<u8> {
        [0xf408_0000 | 24 << 6 | base / 2, 0x7d << 25 | offset, 0xbf81_0000].map(u32::to_le_bytes).concat()
    }

    /// A container with a part before the program's and one behind it, and the code in a blob of the kind the console's have.
    fn container(code: &[u8]) -> Vec<u8> {
        let of = |words: &[u32]| words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let mut packed = vec![0; zlib_rs::compress_bound(code.len())];
        let packed = zlib_rs::compress_slice(&mut packed, code, zlib_rs::DeflateConfig::default()).0.to_vec();
        let blob = [b"XBCH".to_vec(), of(&[3, packed.len() as u32, 0, code.len() as u32, 0]), packed].concat();
        let index = [vec![7; 0x18], b"XDAT".to_vec(), of(&[2, 0x24, 0x0a, 0x3c, 4, 0x0d, 0x40, blob.len() as u32]), vec![9; 4]].concat();
        let parts = [(b"ISG1", vec![1; 8]), (b"DXIL", [index, blob].concat()), (b"HASH", vec![2; 20])];
        let mut body = Vec::new();
        let mut places = Vec::new();
        for (name, data) in &parts {
            places.push(0x20 + 12 + body.len() as u32);
            body.extend([&name[..], &(data.len() as u32).to_le_bytes(), data].concat());
        }
        [b"DXBC".to_vec(), vec![0; 16], of(&[1, 0x2c + body.len() as u32, 3]), of(&places), body].concat()
    }

    #[test]
    fn samplers_come_from_the_second_set() {
        let code = [load(16, 0x400), load(8, 0x540)].concat();
        // (What stands behind the end of a program is not looked at.)
        assert_eq!(moved(&code, 16).unwrap(), [load(16, 0x1400), load(8, 0x540)].concat());
        for (code, why) in [(load(8, 0x400), "no sampler"), (load(16, 0x408), "at 0x0"), (load(16, 0x800), "at 0x0")] {
            assert!(moved(&code, 16).unwrap_err().contains(why));
        }
        assert!(PATTERNS.is_sorted());
        assert!(described(1, b"nothing").is_none() && described(PATTERNS[0], b"nothing").unwrap().is_err());
    }

    #[test]
    fn a_container_with_other_code_is_whole() {
        let (old, new) = (load(16, 0x400), load(16, 0x1400));
        let blob = |code: &[u8]| [&[5; 40], code, &[6; 9]].concat();
        let before = container(&blob(&old));
        let after = with_code(&before, &old, &new).unwrap();
        let (a, b) = (Container::parse(&before).unwrap(), Container::parse(&after).unwrap());
        assert_eq!((b.size, b.parts.len()), (after.len(), 3));
        for name in [*b"ISG1", *b"HASH"] {
            assert_eq!(a.part(FourCC(name)).unwrap().data, b.part(FourCC(name)).unwrap().data);
        }
        // The code can be put back, and is where it was.
        assert_eq!(with_code(&after, &blob(&new), &blob(&old)).and_then(|c| with_code(&c, &blob(&old), &blob(&new))).map(|_| ()), Ok(()));
        assert!(with_code(&after, &old, &new).is_err());
        assert!(with_code(&container(&[&old[..], &old].concat()), &old, &new).unwrap_err().contains("twice"));
    }
}
