//! Dispatches of more groups than the card runs in one go (`docs/PC_RENDER.md`, "Lists of rays").
//!
//! A console's card takes any number of groups in a row, D3D12's 65,535: what is beyond that it leaves out. The engine's lists of rays and of tiles
//! pass that from pictures of about 2560x1440 on, and with one ray for every pixel above 1920x1080. Our programs that work through such a list take the
//! number of their first group as a word ([`Source::FirstGroupX`]), so such a dispatch runs in parts, each from its own first group on.
//!
//! How many groups there are only the card knows, as a rule: a small program of ours cuts the engine's numbers into those of the parts
//! (`shaders/parts.hlsl`), and leaves out what nobody can have meant. The tables and the bounds are Tequila's (`crates/larp-gpu/src/indirect.rs`, which
//! has the programs' names and where each number comes from).
use std::mem::ManuallyDrop;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

use super::plan::{Plan, Source};
use crate::d3d::err;

/// The most groups in a row.
pub(super) const PART: u32 = 65_535;
/// The most parts: enough for a ray from every pixel of 5120x2160.
pub(super) const MOST: u32 = 6;
/// The bytes of one part's numbers, and of all of them.
const EACH: u64 = 12;
const SLOT: u64 = 128;
/// Dispatches whose numbers are kept. (A frame has some sixty of these; the card is a few frames behind.)
const SLOTS: u64 = 4096;
const CODE: &[u8] = include_bytes!("../../shaders/parts.dxil");

/// Programs with a group for so many pixels of the picture the engine draws.
const BY_32: &[u64] = &[
    0x08e5_0a38_1bf0_a55d, 0x0fa0_a1fc_b90a_8d21, 0x2dc3_64df_5d32_78b8, 0x3257_f01e_42c5_5983, 0x3592_426e_3e91_42d8, 0x36f0_4a4e_d0ad_1d9b,
    0x381b_0f53_73ee_35d4, 0x381e_f164_94cc_782d, 0x3b91_b8b7_fbd3_6f87, 0x3d12_1c93_c7f9_a057, 0x41d9_4341_5588_0e8a, 0x6d7f_e774_5ab9_c6d8,
    0x8e5d_070d_8d47_93ea, 0x940c_2635_dc13_12f4, 0xa647_8bc7_f371_1c07, 0xaeb9_3e08_8825_0bd3, 0xbb85_ae39_b748_72a7,
];
const BY_64: &[u64] = &[
    0x03e3_e267_83a5_799b, 0x0494_59e0_c78e_0d50, 0x09a7_3f5b_cb3e_e2e8, 0x0ffd_3b91_1e35_e7d0, 0x1127_6d0c_8bbe_180a, 0x1250_dc06_56b3_c091,
    0x1a90_e862_51be_0059, 0x1f1f_bd86_759b_3da2, 0x2d16_a9b3_0ad8_b6bb, 0x3499_2f2b_65a7_89a5, 0x534b_3645_dd34_4ab2, 0x6547_aeee_f562_cc81,
    0x6fad_2980_c277_4c90, 0x7168_dd78_1ca7_efb9, 0x7188_3e40_620a_567a, 0x731a_3917_1b56_8298, 0x8137_8347_8ebb_80e6, 0x8673_2016_6013_5e58,
    0x88de_f822_f75b_d744, 0x89ed_0b98_1f99_573c, 0x9a33_a94e_2820_9a2f, 0xb795_3a05_b189_dfc1, 0xb968_8048_2a17_f632, 0xc418_3d3c_bee2_8e8e,
    0xcad2_edef_5ece_a3ba, 0xcdaa_46da_629c_a631, 0xd2b1_69b8_2f67_ec5b, 0xdce0_85c0_7b94_14b6, 0xdd41_1d22_d78b_3625, 0xe4a9_f58e_3acf_cf7b,
    0xedb8_e662_37fc_38e6, 0xfb51_5ca9_5d69_4c18, 0xfd83_93c7_f4e0_e3da,
];
const BY_128: &[u64] = &[
    0xa41f_0b55_3a07_e79d, 0xffd9_788b_a9fe_c033,
];
/// Programs whose lists never come near that: what writes their numbers has a bound of its own.
const NEVER: &[u64] = &[
    0x0184_869d_6e47_e5fa, 0x037b_a4fa_5aec_bf89, 0x0679_6b9a_23b4_a7b1, 0x0a4e_ca09_cad1_51c0, 0x0d6e_8ac9_3cce_a91b, 0x13f1_8b27_1bfd_aca6,
    0x1ac5_f634_86c4_698b, 0x20ab_5ea4_4cad_8dca, 0x26cf_79a8_14c4_a7c8, 0x2854_b7f2_e221_68ed, 0x2862_e80a_e0bf_bd1f, 0x2d1a_812e_23c2_b70f,
    0x2dc1_a067_9103_6e46, 0x374e_035a_642e_7955, 0x38c7_35df_f962_d023, 0x3b47_1c12_2be7_9b3e, 0x481d_8caa_494c_661c, 0x4a88_a973_2b2f_30c4,
    0x4c97_c2ac_777e_bc3c, 0x4c9c_d93d_98b9_347f, 0x4fed_4bf6_248d_bea2, 0x5429_17a7_b1af_4dcd, 0x5b91_9f37_8a79_b1a1, 0x5d31_643f_fcd8_4085,
    0x5d6c_cbb8_9694_3e8f, 0x5e19_7ce9_5da2_d6ad, 0x6338_1c32_50b2_87fa, 0x6697_dff1_5287_e544, 0x6f47_c213_6459_1991, 0x7398_df71_d31f_c190,
    0x756f_a3f4_e4b4_e935, 0x764c_a63d_aec9_c616, 0x776d_835d_a5ff_a646, 0x782e_8e19_cfa2_1ce1, 0x7a07_1f90_6f98_311b, 0x7c14_19b5_888b_6d38,
    0x7cd1_4844_8c6f_5f5e, 0x84ea_fa50_504b_c9ef, 0x85f8_e9ab_a7fd_e2a6, 0x87df_9971_1607_dd60, 0x8a7b_6807_6089_f7a8, 0x8bbc_bda6_008e_aa37,
    0x8d08_99ce_5fcf_72a7, 0x90f6_6a7c_e8cd_6085, 0x9146_291b_38ea_9ce1, 0x915e_d81e_a580_a276, 0x919b_afe0_17d5_9512, 0x9523_3550_c259_a69e,
    0x962a_7cfc_5520_cf4f, 0x982f_3ccc_d5c0_4294, 0x9c15_f00b_c280_65f6, 0x9c66_37ef_8c1f_1d96, 0xa764_02b7_1586_13cf, 0xa998_3f75_e1e9_74a1,
    0xaa1b_3f9d_32f1_6240, 0xab8b_d5a9_904b_af76, 0xb307_7d23_eaff_71b8, 0xb461_7349_31c9_23ed, 0xb493_9788_e50c_1ed7, 0xb90a_d53e_a8b0_86b0,
    0xbba9_0b2f_0ff2_eada, 0xbc6c_a78d_5425_c179, 0xc331_4946_6b53_52ed, 0xc5c4_a7e3_1b5a_a399, 0xc7fe_ccae_4e01_e454, 0xce30_cb33_0ef3_4306,
    0xd193_4235_b4c1_a802, 0xd632_8cc0_1ebc_6026, 0xd650_5208_11a5_4b13, 0xd997_8c76_c746_d809, 0xdafa_edf3_b3cf_3c09, 0xdb18_772f_ff8e_2c62,
    0xdd1a_1a81_67ae_636e, 0xdf3a_ef23_e6df_0b24, 0xe1ef_efa8_6dc8_8889, 0xe500_8781_a83e_9e6d, 0xe510_f34f_4e2a_badb, 0xe71c_92f2_a86c_8760,
    0xe8da_e012_dd07_a9ba, 0xede5_9e0c_382b_d4d9, 0xfb25_1bdc_3c45_0bd3, 0xfc5e_66f8_f873_d3bb, 0xff6f_df23_ce0b_9048,
];

/// How many parts a program's list may need for a picture so large (none: it is not known).
fn needed(hash: u64, picture: Option<[u32; 2]>) -> u32 {
    let has = |all: &[u64]| all.binary_search(&hash).is_ok();
    if has(NEVER) {
        return 1;
    }
    let pixels_each = match () {
        () if has(BY_32) => 32,
        () if has(BY_64) => 64,
        () if has(BY_128) => 128,
        () => return MOST,
    };
    let Some([width, height]) = picture.filter(|_| fits()) else { return MOST };
    let pixels = u64::from(width.next_multiple_of(16)) * u64::from(height.next_multiple_of(16));
    pixels.div_ceil(pixels_each).div_ceil(PART.into()).clamp(1, MOST.into()) as u32
}

/// `LARP_SPLIT_FIT=0`: every such list goes through all the parts, whatever the picture's size.
fn fits() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_SPLIT_FIT").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")))
}

/// The size of the picture that was shown last: width, then height in the lower half.
static SHOWN: AtomicU64 = AtomicU64::new(0);

/// The window shows a picture of this size.
pub(super) fn shows([width, height]: [u32; 2]) {
    SHOWN.store(u64::from(width) << 32 | u64::from(height), Relaxed);
}

/// The largest picture the engine can be drawing now.
fn picture() -> Option<[u32; 2]> {
    let shown = SHOWN.load(Relaxed);
    let whole = [(shown >> 32) as u32, shown as u32];
    (shown != 0).then(|| super::upscaler::draws_for(whole).map_or(whole, |(_, size)| size))
}

/// Whether the programs take the number of their first group.
pub(super) fn told(plan: &Plan) -> bool {
    plan.stages.iter().filter_map(|s| s.words.as_ref()).any(|w| w.from.iter().any(|(_, from)| *from == Source::FirstGroupX))
}

/// In how many parts a dispatch goes to the card. `across`: how many groups in a row, if that is known here.
pub(super) fn of(plan: &Plan, hash: Option<u64>, across: Option<u32>) -> u32 {
    match across {
        Some(n) if n <= PART => 1,
        _ if !told(plan) => 1,
        Some(n) => n.div_ceil(PART),
        None => hash.map_or(MOST, |hash| needed(hash, picture())),
    }
}

/// What cuts them.
pub(super) struct Parts {
    signature: ID3D12RootSignature,
    program: ID3D12PipelineState,
    pub(super) numbers: ID3D12Resource,
    next: AtomicU64,
}

impl Parts {
    pub(super) fn new(device: &ID3D12Device) -> Result<Parts, String> {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: SLOT * SLOTS,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut numbers: Option<ID3D12Resource> = None;
        // SAFETY: plain creations; the program's root signature stands in it.
        unsafe {
            device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut numbers)
                .map_err(err("memory for the parts of dispatches"))?;
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, CODE).map_err(err("the parts' root signature"))?;
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(signature.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: CODE.as_ptr().cast(), BytecodeLength: CODE.len() },
                ..Default::default()
            };
            let program = device.CreateComputePipelineState::<ID3D12PipelineState>(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            Ok(Parts { signature, program: program.map_err(err("the program for the parts"))?, numbers: numbers.ok_or("no memory for the parts of dispatches")?, next: AtomicU64::new(0) })
        }
    }

    /// Records the cutting of the numbers at `from`; where those of the first part lie in [`Self::numbers`]. The list's compute state is ours then.
    ///
    /// # Safety
    /// An open list; three numbers are at `from`, and what wrote them is waited for.
    pub(super) unsafe fn cut(&self, list: &ID3D12GraphicsCommandList7, from: u64) -> u64 {
        let at = self.next.fetch_add(1, Relaxed) % SLOTS * SLOT;
        let wait = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            SyncAfter: D3D12_BARRIER_SYNC_EXECUTE_INDIRECT,
            AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            AccessAfter: D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT,
        };
        let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &wait } };
        // SAFETY: the caller's; objects that live as long as the renderer does.
        unsafe {
            list.SetComputeRootSignature(&self.signature);
            list.SetPipelineState(&self.program);
            list.SetComputeRootShaderResourceView(0, from);
            list.SetComputeRootUnorderedAccessView(1, self.numbers.GetGPUVirtualAddress() + at);
            list.Dispatch(1, 1, 1);
            list.Barrier(&[group]);
        }
        at
    }

    /// Where the numbers of a part lie, the first one's being at `at`.
    pub(super) fn place(at: u64, part: u32) -> u64 {
        at + EACH * u64::from(part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_gets_the_parts_its_picture_fills() {
        for all in [BY_32, BY_64, BY_128, NEVER] {
            assert!(all.is_sorted());
        }
        assert_eq!([BY_32, BY_64, BY_128].map(<[_]>::len).iter().sum::<usize>(), 52);
        // The reflections' rays, a list of tiles, shadows at half the rate; one that goes by what is in the picture; one with a bound of its own.
        let parts = |size| [0x6d7f_e774_5ab9_c6d8, 0x03e3_e267_83a5_799b, 0xffd9_788b_a9fe_c033, 0x559d_9f01_84e1_5fe3, 0x0184_869d_6e47_e5fa].map(|h| needed(h, size));
        assert_eq!(parts(Some([1920, 1080])), [1, 1, 1, MOST, 1]);
        assert_eq!(parts(Some([2560, 1440])), [2, 1, 1, MOST, 1]);
        assert_eq!(parts(Some([3840, 2160])), [4, 2, 1, MOST, 1]);
        assert_eq!(parts(Some([5120, 2160])), [6, 3, 2, MOST, 1]);
        assert_eq!(parts(None), [MOST, MOST, MOST, MOST, 1]);
    }
}
