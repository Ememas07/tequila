//! What a mirror shows, painted at the texture level of the whole way: eye to mirror to hit.
//!
//! What a reflected ray hits is painted by one of the game's programs for that, one for each kind of material. It takes the level of its textures
//! from how far the ray went: `max(0, log2(way * c * 2) + 7) - log2(|cos|)`, `c` the angle of a pixel. But that way begins at the mirror, as if the
//! eye were there: what stands close behind a window 60 metres off is read at the finest level, where a pixel is many texels wide. It glitters.
//!
//! Here the way in the logarithm, and there alone, is `way + max(0, |origin| - near)`: the origin of such a ray is one read depth times the pixel's
//! own ray, so its length is how far the mirror is. `near`, the metres that do not count, is word [`WORD`] of the program's constants, which nobody
//! else reads. The binding data asks for it by a source of its own ([`NEAR_MIRRORS`]), so the renderer needs no list and a program without the change
//! never gets it. The light of the room goes through half of the same programs with rays from other places: those add nothing.
//!
//! One rule for all, and it goes only where it finds the whole of it: the level, the cosine of the slant whose direction is the ray's, the sum
//! `origin + way * direction`, and the depth. What does not match stays as the translator made it, with a note.
//!
//! The finding, the rule and the list of programs are LarpSandwich Native's (MochaMishu, GPL-3.0-or-later: `tools/pack/src/changes/levels.rs`,
//! `render/hit_levels.rs`), which works on the text of a program. This works on its bitcode with what [`super`] has for that. (One thing more is
//! known here: 19 of the programs take the cosine's direction through a `select`.)
use std::collections::{HashMap, HashSet};

use larp_shader::{Container, FourCC};

use super::{
    BIN_ADD, CONSTANTS_BLOCK, FUNCTION_BLOCK, InstOp, IrInst, Item, METADATA_BLOCK, MODULE_BLOCK, TYPE_BLOCK, VALUE_SYMTAB_BLOCK, Val, container_digest,
    decode_function, decode_signed, encode_function, operands, parse_bitcode, same_function, with_bitcode, with_program, write_bitcode,
};

/// Goes up when these programs come out otherwise: then they are made again ([`crate::recipe`]).
pub(crate) const CHANGE: u64 = 1;
/// The word with the metres that do not count: `userData[3].y`, in a row every one of the programs declares and reads.
const WORD: u32 = 13;
/// Its source in the binding data (`render/bindings.rs` of `tequila-pc` knows it by this number). The translator's own end at `6 + 0x10b`.
const NEAR_MIRRORS: u32 = 6 + 0x120;

const BIN_SUB: u64 = 1;
const BIN_MUL: u64 = 2;
const CAST_BITS: u64 = 11;
const PRED_ULT: u64 = 36;

/// Operations of DXIL.
const ABS: i64 = 6;
const LOG2: i64 = 23;
const SQRT: i64 = 24;
const MAX: i64 = 35;
const MAD: i64 = 46;
const CONSTANTS: i64 = 59;
const TEXTURE_LOAD: i64 = 66;
const ANNOTATE: i64 = 216;
const FROM_BINDING: i64 = 217;

/// Those with such a level, of 678 of their kind; the others know none, or paint no mirror.
#[rustfmt::skip]
pub(crate) const PROGRAMS: [u64; 658] = [
    0x002f_8eb4_802d_eb36, 0x0094_11de_14bd_af7c, 0x0158_32d7_2477_fb26, 0x015c_cbad_2657_9e10, 0x019b_bbc1_4964_fa81, 0x01a0_989d_ed26_08aa,
    0x01cc_eb8d_45b5_2bf8, 0x024f_c71d_30ec_f62b, 0x029e_551e_fc53_f959, 0x02af_016b_8128_4952, 0x02f7_c70b_1180_ad08, 0x031a_0cdf_7eea_05e4,
    0x043d_f98b_e027_0424, 0x04f9_0cb1_9f94_0759, 0x05b9_39a0_705f_27ed, 0x05ba_1830_5811_2919, 0x05ef_21a2_132d_b12d, 0x0698_9306_fb3b_54c2,
    0x072f_5fe9_6efd_27e1, 0x0753_e7f1_ebeb_1681, 0x0778_69cd_9b14_56ee, 0x07c6_ecf2_f7ff_4e69, 0x0801_d2ce_0fa5_e5e0, 0x08ef_5b2a_a4d1_f252,
    0x08f9_14ee_c26d_44e7, 0x091c_5b97_15bf_60ca, 0x0926_a680_fc26_dcba, 0x09a1_42d2_6dee_cbba, 0x0a12_de46_c4d5_db08, 0x0ab9_2d33_b280_0cac,
    0x0ac6_7171_6428_1c2d, 0x0ae6_9044_bfd1_5035, 0x0aed_4662_a44c_df61, 0x0b3d_1562_9115_8496, 0x0bb6_4e3e_583c_4899, 0x0bce_a570_530f_53d9,
    0x0c01_20fc_b5aa_c198, 0x0cdb_9046_5313_3be0, 0x0d0e_7097_e89f_d890, 0x0e8b_a5f6_5ada_ded2, 0x0efa_55e3_d495_2b26, 0x0f09_96fe_e054_5c14,
    0x0f13_95e5_942c_a3b2, 0x0f1e_a383_d368_b3c9, 0x0f68_78cf_07be_69b5, 0x0fbd_0340_052e_beb6, 0x110e_0d0b_ac2f_89a9, 0x11bb_63df_fff0_8dcc,
    0x1227_7d3f_e5b0_9f57, 0x12e3_75a4_a2dd_b4eb, 0x12ef_a841_43ac_3f9c, 0x1351_f0ef_aa45_2416, 0x1378_934c_8174_f649, 0x137d_e2f8_a7ef_881c,
    0x1459_863b_79e1_c6c1, 0x1472_200c_a409_949b, 0x1512_b6b8_1c40_72ed, 0x154b_14f2_e160_15a1, 0x157d_961d_c763_b8a4, 0x1662_2000_e3a3_0bf0,
    0x168a_c102_b408_8dc9, 0x17ab_f892_ce45_874a, 0x17e3_2bc9_dbc5_54e2, 0x1840_6421_ee8b_6e8f, 0x185f_ca8f_e0f3_c45b, 0x19c4_8e8d_f252_5284,
    0x19de_2179_f549_fd39, 0x1a72_961f_b4e9_1af0, 0x1b20_028f_c5fa_e124, 0x1b72_691c_4555_6780, 0x1be5_f31a_9bf4_5d93, 0x1bea_280a_c0b0_105d,
    0x1c02_f813_1c50_8c75, 0x1c13_2587_74db_7662, 0x1c26_8875_ec1a_e9b3, 0x1c28_88d0_f2ee_3578, 0x1c60_50da_9b53_6890, 0x1c6c_a577_7439_0d61,
    0x1c7d_12f6_1284_dde9, 0x1cc4_a387_e7ab_270f, 0x1d85_ce5c_f064_5144, 0x1e05_feba_7731_51c1, 0x1e0a_f752_7af3_431b, 0x1e1d_0a49_71e4_6f74,
    0x1e49_47ea_da3d_9ee3, 0x1f7d_589e_25ac_7ae7, 0x1f8e_2bb1_d26f_9a53, 0x1ff0_5fa9_d679_3947, 0x2006_d876_c438_c7f2, 0x2007_e47e_566d_5ca3,
    0x203f_78ef_ece5_bbdf, 0x20ed_134d_fe21_2910, 0x210b_038b_2c2a_6589, 0x2133_abe5_e36f_8449, 0x2192_5d87_ec79_4b3c, 0x2208_774e_d891_9ab6,
    0x228e_926c_4faa_c818, 0x22e1_0ac0_ddb8_bb73, 0x2302_56e2_0bfd_61ab, 0x231d_2daa_6678_9312, 0x249d_03a5_04be_80d3, 0x254d_39dc_062c_cbd2,
    0x2582_aab1_c7e6_68e5, 0x25ec_3eb5_6b6b_4711, 0x26d7_21e2_d277_c03b, 0x26fb_f87d_883e_1381, 0x27a4_1d4c_8582_9617, 0x27ce_027e_7188_bed3,
    0x27d1_334b_3958_bd4c, 0x27f3_7945_8a43_87e7, 0x2815_8d32_2104_bce2, 0x291b_e4e5_0b12_72f1, 0x2964_f72e_0663_3f7c, 0x29cc_57bb_8d70_4fdc,
    0x2a22_7f58_5782_15a1, 0x2a49_e9ee_73aa_c24d, 0x2a4d_50f2_e99c_cc76, 0x2ab2_457e_d761_7293, 0x2b7f_7490_8db2_fd5e, 0x2bf9_1065_944b_cff4,
    0x2c2c_efe0_6f04_8390, 0x2c3c_2602_cf51_d780, 0x2c6e_ff2f_d3d9_67c3, 0x2c8e_e60b_fd04_125f, 0x2cc6_decf_9a73_aedd, 0x2d98_5a6f_d3ae_6e5d,
    0x2def_80b5_a666_7abc, 0x2e28_ea6f_b9da_d3c2, 0x2ef2_8b3f_055c_f523, 0x2ef7_ed9b_fc24_9bff, 0x3072_7a8e_4a68_fc64, 0x310a_75ec_f7e2_c0e6,
    0x3266_52d2_3fe7_3e99, 0x334c_f8d4_ab5e_2968, 0x33e4_acc9_4ea8_5bab, 0x345c_d621_73c3_75c7, 0x34e0_2886_9986_bcaf, 0x3525_6c37_0615_e650,
    0x353b_2ff8_b104_0ce4, 0x365a_74ae_25a0_2341, 0x369e_1cf9_bc7d_c155, 0x36a6_31c5_7b93_f93b, 0x36bc_bae3_c6ee_20b3, 0x371f_c6b7_dad5_f271,
    0x3780_1617_a570_a3c1, 0x3800_28da_a270_6e89, 0x389d_2a50_fc6e_6018, 0x38a5_2b25_8e5d_26bb, 0x3934_246f_b674_f317, 0x3961_3a32_023e_4def,
    0x398d_9722_80d6_62ef, 0x3a22_184f_3b17_f637, 0x3a59_b63b_97ad_1abd, 0x3a65_9496_1b92_47e7, 0x3ad0_a1c1_e5f5_91d2, 0x3b16_8eb0_6ebd_1f89,
    0x3b47_ec04_e064_477f, 0x3b74_1eb7_70b9_9f1f, 0x3b7b_226a_0af4_5f46, 0x3b9d_6c2d_daae_83d8, 0x3bc3_bfd1_cec3_5a7f, 0x3be6_6cd8_abe8_095d,
    0x3c5e_dc27_25a3_9f30, 0x3cf8_a8fc_81e6_458d, 0x3d03_a8a8_8ad6_670e, 0x3d10_c5ac_254b_9a3d, 0x3d54_7602_bded_b4eb, 0x3d7a_f3f3_75b8_62bd,
    0x3e05_36ff_12f1_a0fa, 0x3e7e_04c0_3727_b40c, 0x3ec3_7174_114f_18dc, 0x3fa1_fda3_5402_c93f, 0x4076_9e6c_239f_937d, 0x40a3_2233_402d_b4cb,
    0x40be_5789_9866_8a29, 0x4121_071b_5398_393a, 0x4121_7059_b1eb_768a, 0x4128_68f4_42f3_638e, 0x4181_9a1d_0f88_5f45, 0x4397_16b7_afba_87b0,
    0x43a9_fcb6_c263_6c61, 0x43c7_2d85_c4d8_6ffe, 0x44a6_3aac_0ea8_9a86, 0x44ab_1bd3_cd64_59a6, 0x44df_b4c9_f4f5_8355, 0x45d2_5d3d_28d7_248a,
    0x464f_5ba0_daa4_d1bb, 0x4697_ffef_9784_0f87, 0x46a7_f7fa_e3d2_a65c, 0x46c2_5132_e6d2_2a04, 0x46dc_6c87_0454_c7a6, 0x470a_bab5_c440_c9c8,
    0x4764_46ed_cac7_d521, 0x4799_75ca_9ff7_e370, 0x4831_be51_e2dd_bb5b, 0x4865_4f1a_6ce7_f688, 0x48ec_c7b4_d096_8151, 0x4993_5789_e06a_9b08,
    0x49c9_aea8_6d41_6b02, 0x49f2_638c_5dde_0b23, 0x4a55_d212_cc63_c4ad, 0x4a94_c9ad_f5b2_a83d, 0x4b46_61fd_9113_cd4a, 0x4b89_a97e_d9df_be2d,
    0x4c57_3a76_d2ee_ba04, 0x4c78_0a47_1589_d843, 0x4c93_9cff_28c2_e1d6, 0x4ca6_0aaf_ca49_0f58, 0x4e0e_2e2b_e4ae_c51c, 0x4e69_dc87_70bf_27fc,
    0x4eac_a33e_f0b5_c5ac, 0x4f0d_3d0c_96a7_54f7, 0x4f89_5b74_b86a_c34f, 0x5002_dc85_5d7c_1bdd, 0x501f_0865_fdf4_5dfd, 0x503c_f21e_e399_2b39,
    0x5068_b601_7357_05a4, 0x5094_9ebf_ee9e_b51d, 0x50fe_6dbe_276e_004f, 0x511b_165e_8c6f_13f1, 0x5134_0b47_03f0_e042, 0x5152_9682_c38a_2bc1,
    0x5153_7126_2d6d_a9f5, 0x5175_3502_5e08_4ebd, 0x51b4_b188_1981_e654, 0x5201_8f93_785d_6723, 0x52ab_310c_43b9_f99c, 0x52b8_4c47_ea41_1af2,
    0x5375_22c6_2080_5a34, 0x54c8_e659_7f9c_b705, 0x5585_8df1_827e_d9d0, 0x569d_5818_db75_55f3, 0x56e5_46e0_8e2e_0bf5, 0x57a3_fad0_3cac_36af,
    0x57a8_9b3e_2e61_ac25, 0x57a9_9301_636e_ec5a, 0x58a0_85bb_8210_cccc, 0x5904_bb0b_d887_a152, 0x5926_80ab_3803_1b20, 0x595f_2141_e585_c320,
    0x5b07_cf10_2c5f_b661, 0x5b9f_648f_b542_38f9, 0x5bb4_f587_ecce_90c4, 0x5c82_b795_26ec_2376, 0x5d06_1e6a_ed59_c57d, 0x5d14_dbfb_09c8_184f,
    0x5d4a_d8bd_a637_1f79, 0x5dc7_c4ab_c75d_1545, 0x5ddd_2ca3_80fd_74d8, 0x5e92_d32f_d0c1_15f1, 0x5ece_cdeb_8cd2_35c2, 0x5f53_4ee8_ed14_f12f,
    0x5f8c_f29b_7636_48eb, 0x5f97_0e9e_4759_4541, 0x5fdb_c49b_328e_81d2, 0x604a_8dee_ada9_0f0c, 0x6180_e676_25d7_1b41, 0x61d7_c333_3b73_892d,
    0x62d2_680b_4de7_7b54, 0x631d_7f5b_c269_2fd2, 0x6429_1515_aee9_dee9, 0x6498_50fa_d69f_9228, 0x64cc_fcf6_dbda_1152, 0x6508_0b29_d91a_422f,
    0x65e3_b4b0_759b_4d0a, 0x65f8_02ba_40eb_4a87, 0x6640_4798_a567_d7db, 0x664a_24a1_9f9d_f45a, 0x6741_1716_42c9_3081, 0x67c3_5520_04ac_a7aa,
    0x67fb_9cdd_cf54_3d91, 0x681f_89ee_dac2_69a3, 0x687a_6c8d_bd8d_7389, 0x690e_a04f_96a1_4884, 0x6a00_947a_db96_51a9, 0x6a19_b6c5_2002_3886,
    0x6a20_509b_65f9_a5f1, 0x6a7f_cb54_bf24_6310, 0x6b5f_333e_886b_1030, 0x6c86_597c_4a6c_9c5a, 0x6ce2_2dd1_4d87_6fc0, 0x6d1f_1af8_7409_128d,
    0x6deb_f18b_ceee_5f8d, 0x6ea3_2501_4572_ed8d, 0x6ecb_5deb_3af4_0c9c, 0x6f85_9da7_a888_02de, 0x7007_ec7e_2ae0_0712, 0x7019_cc71_ca38_4dc7,
    0x706c_4f9c_b0f4_cbfd, 0x70b1_e13d_e6df_8585, 0x70e7_8ff3_961d_953a, 0x7197_96c2_b324_593d, 0x71ac_5a0b_99a5_1edd, 0x71d5_752d_4d13_974c,
    0x721c_6b98_cc12_9aa5, 0x72ee_7db2_a361_ed65, 0x72ff_c690_df10_1ebb, 0x7364_921e_d673_344b, 0x741a_9dbb_1172_6187, 0x7477_b30d_3a90_be1a,
    0x747c_bfa1_7dd7_b24d, 0x7493_0ddd_74e3_6464, 0x7514_cdc5_4e3c_9502, 0x755e_dfc1_003a_cdc6, 0x7583_5efd_55ca_7167, 0x7583_98ef_7c32_ee31,
    0x759a_ade8_ac03_d23d, 0x75cb_dae3_b2da_61bf, 0x7658_f143_3b3e_e4b8, 0x76cf_c873_3e52_1f35, 0x7722_237b_2d9f_9568, 0x7758_64f2_dfc8_8998,
    0x775d_94fa_817e_fe16, 0x7761_5112_be1f_c7e3, 0x77af_7ade_e630_83f5, 0x7818_5548_3aad_9a70, 0x781e_845d_3e7d_dced, 0x788d_8560_1b22_821f,
    0x7954_7b8d_831b_bcb0, 0x797b_9088_0091_722f, 0x7c7c_52f5_9ed8_d8d8, 0x7c80_10df_a98a_4a9e, 0x7cb3_38ec_aeac_0aa9, 0x7ce8_3073_9b01_8ff3,
    0x7d3d_547e_81d1_d118, 0x7dcd_3a41_2a15_7e2c, 0x7e23_fb9a_6be4_71fa, 0x7e27_2e40_4d9a_61d1, 0x7e39_630e_36c5_9e15, 0x7ea1_d4d3_aca2_0da4,
    0x7f0b_6f36_3e03_b1fb, 0x7f4e_f84f_10ee_483b, 0x7f6c_3d8d_319e_6d29, 0x7fb2_16a0_c6de_e3a9, 0x811e_c827_9c97_c1f6, 0x81c7_c8d1_bd09_a944,
    0x8354_7e5a_9e05_81a7, 0x8487_07be_5ef2_843c, 0x84a0_6428_e6e4_55ab, 0x84d6_f253_344d_b38e, 0x858c_b998_4a20_a09d, 0x8592_f1d4_f803_5dc0,
    0x85c4_2c66_4890_10c0, 0x85df_3e0b_2a2e_72af, 0x8694_15c2_d19e_36f6, 0x86ec_5195_c2fa_82af, 0x871f_1215_f671_882c, 0x8747_9c00_5e2b_4043,
    0x88d6_48c9_0512_4388, 0x88f6_e5d9_3449_43be, 0x891b_d7a5_134b_f22d, 0x896c_d6b4_8e0b_735e, 0x89cc_3adb_9b3b_587e, 0x89d4_abe4_9e73_0d80,
    0x8a06_8d3c_7bcc_cc01, 0x8a13_d3da_7f64_b8d1, 0x8aae_6058_589b_edbc, 0x8b78_9540_787c_e9b8, 0x8ba1_3a83_55a5_3b91, 0x8c99_10d1_77e9_22b6,
    0x8cd8_c852_0c79_1196, 0x8d5d_3f97_3690_50bd, 0x8da5_0e10_dd1d_5cdf, 0x8dc9_19cd_dcf1_ee78, 0x8ddb_224e_f5dd_08ab, 0x8dfd_f0d1_c35e_cea8,
    0x8e86_96b9_16e3_b141, 0x901e_a503_9cef_0f12, 0x9096_00ef_f697_581d, 0x90b0_2e69_b900_16a6, 0x9118_e859_d349_ab3f, 0x9211_a9c1_bb57_341b,
    0x9264_6708_c365_1a59, 0x92bf_545a_f375_8416, 0x9422_aad3_6669_2af1, 0x9453_e092_e33f_7f9c, 0x945f_aaed_7eda_27dd, 0x9494_f1b9_9c92_c281,
    0x94ba_76b4_f1e2_67dd, 0x94ca_5843_3790_47d8, 0x94f5_0b50_20a6_9895, 0x9506_d52d_41ab_fd92, 0x9588_ffb2_478b_45fc, 0x97c8_165d_c4f7_7bea,
    0x9898_a993_d489_6967, 0x98b2_8a02_8bb1_ab2a, 0x9a13_e9c1_3c57_411f, 0x9a6e_b0b3_5e95_6927, 0x9aa6_1fc9_3f91_d095, 0x9b12_35ce_3bb3_d161,
    0x9b18_e7f3_33c1_d4f9, 0x9b48_4cbe_dc2d_7cfc, 0x9baa_27bb_6588_9d34, 0x9cdb_bfa2_055a_c39a, 0x9cfd_9c09_2e1d_5a97, 0x9d18_0fa0_ccd5_2a27,
    0x9d49_62b0_3185_c07b, 0x9dc1_b864_9775_4e73, 0x9dd2_8e16_445d_6477, 0x9e5d_eb7c_c4c2_e068, 0x9e64_4939_6406_69fc, 0x9e88_ce62_2749_2d86,
    0x9edf_8a82_67e7_7699, 0x9eeb_a5c4_a5cc_1bff, 0x9fb1_ebea_2c1a_32d4, 0xa0a0_74e2_d868_e618, 0xa0ce_4bef_0ae9_7c3f, 0xa126_6cc7_391a_e0d6,
    0xa1bb_b095_cb9b_a1c2, 0xa235_2b9e_2e96_87eb, 0xa2d8_80ad_5dea_1f45, 0xa356_d933_075c_6552, 0xa374_b2c9_62e6_58ae, 0xa39a_e782_4fe6_71cc,
    0xa3f1_68d1_790b_bff9, 0xa416_9662_a354_9d17, 0xa438_ee47_aaa8_8b91, 0xa47d_0bb7_c7e1_e8ca, 0xa4df_980a_1c65_fdbe, 0xa539_9b21_4713_f180,
    0xa57b_5ad3_2276_f8c0, 0xa5dc_db5a_b74b_eaeb, 0xa5ed_733f_cbc9_048d, 0xa60f_2ec7_c2ff_300b, 0xa627_31e9_0739_f195, 0xa653_98c1_1dbc_32ca,
    0xa664_ce85_c7ed_8514, 0xa706_3551_ab31_b18b, 0xa732_84b6_0aa3_03ed, 0xa7ae_f9e1_57cc_c7fb, 0xa7d9_b706_b346_5142, 0xa887_48f4_d223_a920,
    0xa97b_0de6_386e_ca68, 0xa9da_8d8c_2187_3245, 0xaa22_1f46_9520_e809, 0xaac9_1f96_d755_5409, 0xaae1_43ad_4554_b35b, 0xab19_eae0_7e10_1c34,
    0xac8b_0f8a_8a9e_0c79, 0xad1c_f51b_8a6c_7096, 0xad66_a7c4_bb2a_77d9, 0xad87_67d2_da84_35b8, 0xadc7_6dda_a3a1_3d20, 0xadd2_d88b_8878_85ee,
    0xafca_4e78_16c7_0b95, 0xafe3_fb6e_266a_a5d1, 0xb05d_94d3_4dca_4d2b, 0xb084_beb3_ae6e_27e3, 0xb1b9_0a2b_3a76_dbaa, 0xb243_3b5b_9845_e711,
    0xb24f_f526_0e7c_73cd, 0xb261_0b50_1662_71d1, 0xb2a7_9b56_df1b_85a1, 0xb2ff_2ef0_d6c9_8dd7, 0xb364_2a96_ba44_3130, 0xb3a4_28c1_444c_8e47,
    0xb3d1_9bbf_be97_1a8b, 0xb421_33da_5f18_f92a, 0xb507_5976_aab8_a28f, 0xb511_98ae_aa43_4f1a, 0xb55f_324f_b9f9_fd51, 0xb56c_b522_7f57_e719,
    0xb671_c90c_ad4a_71ee, 0xb69e_f139_ecd3_b757, 0xb74e_f432_b198_9b12, 0xb7a7_fb5b_a593_4a89, 0xb7c3_5dde_db2c_5cc3, 0xb7fc_9aa1_61db_dff0,
    0xb829_a51c_2c2d_4551, 0xb836_83e4_8aba_b9bd, 0xb849_f3f7_5c47_a541, 0xb967_e77f_0832_eab9, 0xba1d_9b18_a9a5_71c1, 0xbb9c_7015_8c1e_22f8,
    0xbba6_6bbd_55cb_d9a0, 0xbc76_13a3_8819_a1f2, 0xbd23_2dec_3bec_4319, 0xbd2f_4c28_4a45_b3bc, 0xbd48_d109_e0b6_5217, 0xbddf_cc32_48f5_1318,
    0xbe25_4519_c3e1_5f64, 0xbe85_f65a_5865_6cec, 0xbe91_ff7e_ef5b_7852, 0xbecf_87cc_d8fd_c1d7, 0xbf1a_5424_e1b2_4d5b, 0xc0b9_134f_a622_f802,
    0xc115_81d6_3846_6192, 0xc1c7_f6c2_e8d5_d2a5, 0xc2f4_8c28_4c42_6430, 0xc3cb_00c5_82d2_6394, 0xc402_3b5d_a8f2_ce0d, 0xc414_29a8_461b_2032,
    0xc45f_e323_80ec_2ef4, 0xc478_48ab_e71e_05bb, 0xc4a6_e4fc_f36a_2033, 0xc59b_ba94_2079_b5d6, 0xc5a3_550a_de4c_767e, 0xc5bf_838f_820f_cc2e,
    0xc5ee_a470_6e29_0002, 0xc60f_282e_136b_76c7, 0xc629_ea49_5ad5_be01, 0xc816_8a63_4714_84b5, 0xc896_e7b5_4e00_286a, 0xc898_bcae_5656_e417,
    0xc8a9_2fb8_6f31_447f, 0xc8d8_2097_d68a_feae, 0xc915_8941_815a_ee62, 0xc985_aaf5_07dd_3152, 0xca20_fb3e_42f8_4692, 0xca27_a20b_6913_26fa,
    0xca39_62cb_8c67_4650, 0xcb10_06bb_4ef5_10ad, 0xccb2_ef0f_6122_3a15, 0xccc6_eb3a_3ef3_e935, 0xce09_86e9_22fd_40d1, 0xce4a_a8c4_600d_85c5,
    0xcea6_cddd_5326_f6f0, 0xcf00_00f4_537a_dc5e, 0xcf4c_e294_accd_d428, 0xcf9b_c2ab_0b87_e572, 0xcfb2_1609_d5f6_a845, 0xcfbf_2108_3054_0a52,
    0xd013_0073_bb6f_7a7d, 0xd03d_2f08_eac2_2af2, 0xd159_096c_20e5_be8d, 0xd21a_e5d0_eaaa_c74c, 0xd295_a7bb_8b39_cd5d, 0xd2b0_73bd_d272_bda7,
    0xd2c5_2fcd_9369_85b4, 0xd2ee_ffa9_f876_f56a, 0xd37e_e2c1_b91e_b44a, 0xd391_7417_a4e4_f05d, 0xd3c2_bcd6_9864_ab66, 0xd432_89c1_1944_a7a1,
    0xd434_3b9a_6e4f_2717, 0xd46d_fa0a_9022_64ca, 0xd46f_9bb8_0b40_a33f, 0xd4f6_7ba4_e4e6_95fa, 0xd578_4d99_1f31_64ab, 0xd5b9_c94a_30d7_cf28,
    0xd5ef_4f2b_b16d_9fa3, 0xd66a_8e12_bc1b_27f9, 0xd69f_7577_0edf_6e01, 0xd6a3_7102_5bcf_7e02, 0xd6db_a265_fd10_bc2b, 0xd6e3_a104_264d_d4c6,
    0xd779_2cca_59ed_128f, 0xd7ad_7fca_cbe5_2893, 0xd7ef_f81e_fdc9_6061, 0xd84c_0ca9_2452_e526, 0xd8dd_e91b_9e50_a4cc, 0xd96e_054e_72a7_2ab2,
    0xd996_0eda_3ab4_c793, 0xd9c7_3fe6_83ef_7785, 0xd9ef_db70_d39c_1c86, 0xdb0b_0fd0_2ddc_8a93, 0xdb40_7448_7392_0422, 0xdbba_7e08_0e26_ec20,
    0xdbda_d6ff_83aa_db1c, 0xdbdf_9f9d_f42b_2c69, 0xdc65_695e_569a_b466, 0xdd00_2690_745e_c22d, 0xdd17_c8da_5c1c_c0d5, 0xdd18_ab2b_9c21_b361,
    0xde31_4b30_ec34_ee35, 0xde4e_3af6_6d68_d980, 0xde63_a341_789d_addc, 0xdf1c_34cb_6d9d_bcfa, 0xdf28_ea82_c24d_c056, 0xdf68_7340_27b2_d0c3,
    0xdfa0_cc44_b459_11d6, 0xdfee_f669_b851_78f5, 0xdffa_fa60_5262_9c85, 0xe05a_2c13_64dd_1988, 0xe09b_484b_7400_df95, 0xe107_201b_7701_a928,
    0xe148_ad14_c65c_1dfd, 0xe14c_a287_9156_a091, 0xe1a6_549a_4718_256b, 0xe1b7_3b0e_1f8d_3c72, 0xe211_ec7b_2591_9742, 0xe2bb_b611_de65_11d4,
    0xe30d_21f0_d7cc_0880, 0xe315_87e8_b64a_7e25, 0xe45b_aebc_6a72_e818, 0xe480_4e5d_8753_7072, 0xe500_d9c6_7eb7_cec1, 0xe574_2545_a359_1526,
    0xe592_9e83_3978_d558, 0xe596_f88f_20c3_ec8f, 0xe5c6_b41b_b2ad_b46c, 0xe5d4_1b7e_3006_b249, 0xe5fc_a2b9_5c85_3817, 0xe685_f008_0b14_4a9c,
    0xe79b_0196_ae5e_27d5, 0xe79d_d4bd_900b_4200, 0xe812_77c8_be37_103b, 0xe824_63da_e16a_79ee, 0xe920_d925_82cb_15f1, 0xe932_a28b_aa58_153e,
    0xea27_5444_6fe2_e1d0, 0xea55_f4b1_64fa_2fb0, 0xeaeb_10a2_2b9d_6d7d, 0xeb47_e845_b2cb_0eba, 0xeb62_e8e1_0b72_f527, 0xebd6_6fe3_453f_755d,
    0xec5b_cfd7_dd20_c68d, 0xec85_44c3_b04d_de27, 0xec99_2130_e4f7_387e, 0xecd6_7a43_8c64_e75d, 0xecdc_3a46_f8db_7a5d, 0xed9d_f95f_1d43_fd4f,
    0xedd6_b833_25de_97ca, 0xee0f_481d_a452_0f33, 0xee4c_89fe_a116_872c, 0xee63_6271_b480_f425, 0xefdb_8133_aabc_37fe, 0xf018_c205_b519_9d39,
    0xf064_1885_a831_1319, 0xf0af_a89e_cfb6_944e, 0xf0de_d3c8_f537_287b, 0xf0fa_d1ae_48ad_b805, 0xf169_0b76_6e32_ad76, 0xf170_f741_28b8_5209,
    0xf191_4c6c_99d9_577d, 0xf1d5_66c1_e044_b018, 0xf2b0_5cae_4e26_c094, 0xf32e_9279_590a_a073, 0xf3c0_0fa8_63de_bb3b, 0xf3c7_2658_d0a6_42e1,
    0xf421_5fc6_f4a1_1aa9, 0xf429_d615_1c64_ce9e, 0xf447_e1cd_a168_409b, 0xf606_667f_e7c6_b893, 0xf60e_a2c9_d69c_ac35, 0xf639_f0fc_07d7_a39b,
    0xf655_d721_9b80_23ec, 0xf6a0_d66f_51a0_8d1f, 0xf736_07ad_12ab_905d, 0xf753_7175_09f8_ea20, 0xf770_aa17_80a8_878e, 0xf7b5_88a6_cdd6_0598,
    0xf885_8586_452e_1ae7, 0xf96d_5cb8_d72d_9461, 0xfa05_6dc3_e38c_de75, 0xfbdc_c8e0_4b7f_68d6, 0xfc0c_d9b8_9add_e3ab, 0xfc0d_cb1f_5312_423f,
    0xfc31_1dcf_2edb_1fe9, 0xfc40_d615_85d7_a20a, 0xfcdd_5aab_1f58_e5ee, 0xfcf8_79f8_a407_a4a9, 0xfdfd_1675_ebbd_57bc, 0xfea2_76ef_543c_780c,
    0xfeb2_0711_9a4a_496c, 0xff26_2438_1144_7aed, 0xffa2_3aec_3187_f880, 0xffb8_9aac_3c3b_d89c,
];

/// Program `hash` with the whole way in its levels, and binding data that asks for the word. `None`: it is none of them. An error: it stays as it is.
pub(crate) fn whole_way(hash: u64, code: &[u8], bindings: &[u8]) -> Option<Result<(Vec<u8>, Vec<u8>), String>> {
    PROGRAMS.binary_search(&hash).is_ok().then(|| Ok((changed(code)?, with_word(bindings)?)))
}

/// The binding data (`VSH5`, [`crate::bindings`]) with a row more behind those of the words.
fn with_word(bindings: &[u8]) -> Result<Vec<u8>, String> {
    /// The rows begin here, behind the tag, the stage, an empty list and their count.
    const ROWS: usize = 16;
    const COMPUTE: u32 = 7;
    let word = |at: usize| bindings.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four bytes"))).ok_or("its binding data is cut short");
    if bindings.get(..4) != Some(&b"VSH5"[..]) || word(4)? != COMPUTE || word(8)? != 0 {
        return Err("its binding data is of another form".to_owned());
    }
    let count = word(12)?;
    let end = (count as usize).checked_mul(16).and_then(|n| n.checked_add(ROWS)).filter(|&end| end <= bindings.len()).ok_or("its binding data is cut short")?;
    let there = (ROWS..end).step_by(16).map(word).collect::<Result<Vec<_>, _>>()?;
    // (The constants come in rows of four: with one of the others of its row the word is there, and the root signature is the one there was.)
    if there.contains(&WORD) || there.iter().max().is_none_or(|max| max / 4 != WORD / 4) {
        return Err(format!("word {WORD} is taken or not there"));
    }
    let mut out = bindings[..end].to_vec();
    out[12..16].copy_from_slice(&(count + 1).to_le_bytes());
    [WORD, 0, NEAR_MIRRORS, 0].iter().for_each(|w| out.extend(w.to_le_bytes()));
    out.extend_from_slice(&bindings[end..]);
    Ok(out)
}

/// The container of a compute program with the change.
fn changed(container: &[u8]) -> Result<Vec<u8>, String> {
    const COMPUTE: u32 = 5;
    const HEAD: usize = 24;
    let parsed = Container::parse(container).map_err(|e| e.to_string())?;
    let dxil = parsed.part(FourCC::DXIL).ok_or("no program in it")?.data;
    let word = |at: usize| dxil.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four bytes"))).ok_or("it is cut short");
    if dxil.get(8..12) != Some(&b"DXIL"[..]) || word(0)? >> 16 != COMPUTE {
        return Err("no compute program".to_owned());
    }
    let start = 8 + word(16)? as usize;
    let bitcode = start.checked_add(word(20)? as usize).and_then(|end| dxil.get(start..end)).filter(|_| start >= HEAD).ok_or("it is cut short")?;
    // A digest of the program would be another one now (the translator leaves it at nought); and written again without a change it must be what it was.
    if parsed.part(FourCC::HASH).is_some_and(|p| p.data.iter().any(|&b| b != 0)) || with_program(&parsed, &with_bitcode(&dxil[..start], bitcode)) != parsed.raw {
        return Err("a container of another form".to_owned());
    }
    let new = with_bitcode(&dxil[..start], &changed_bitcode(bitcode)?);
    let out = with_program(&parsed, &new);
    let again = Container::parse(&out).map_err(|e| e.to_string())?;
    let whole = again.size == out.len()
        && again.digest == container_digest(&out)
        && again.parts.len() == parsed.parts.len()
        && again.parts.iter().zip(&parsed.parts).all(|(new_part, old)| new_part.fourcc == old.fourcc && new_part.data == if old.fourcc == FourCC::DXIL { &new[..] } else { old.data });
    if whole { Ok(out) } else { Err("its container did not come out whole".to_owned()) }
}

fn changed_bitcode(bitcode: &[u8]) -> Result<Vec<u8>, String> {
    const FORM: &str = "bitcode of another form";
    let mut top = parse_bitcode(bitcode).ok_or(FORM)?;
    let module = Module::read(&top).ok_or(FORM)?;
    let Some(Item::Block { items, .. }) = top.get(module.at.0) else { return Err(FORM.to_owned()) };
    let Some(Item::Block { items: function, .. }) = items.get(module.at.1) else { return Err(FORM.to_owned()) };
    let (blocks, insts) = decode_function(function, module.base, &module.returns_nothing).ok_or(FORM)?;
    // Written again without a change it must be what it was: else something in it is not understood.
    let as_it_was = |v: Val| if let Val::Old(id) = v { Some(id) } else { None };
    if encode_function(blocks, &insts, module.base, as_it_was).as_ref() != Some(function) || write_bitcode(&top) != bitcode {
        return Err(FORM.to_owned());
    }
    let new = Code::of(&module, &insts, usize::try_from(blocks).map_err(|_| FORM)?)?.with_whole_way()?;

    // (No constant is added, so all in front of the first instruction keeps its number.)
    let mut numbers = HashMap::with_capacity(new.len());
    let mut next = module.base;
    for id in new.iter().filter_map(|i| i.id) {
        numbers.insert(id, next);
        next += 1;
    }
    let resolve = |v: Val| match v {
        Val::Old(id) | Val::RawOld(id) if id < module.base => Some(id),
        Val::Old(id) | Val::RawOld(id) => numbers.get(&Val::Old(id)).copied(),
        other => numbers.get(&other).copied(),
    };
    let written = encode_function(blocks, &new, module.base, resolve).ok_or("a value stands behind its reader")?;
    // What was written says the same as what was meant, and every value it names is there.
    let (_, again) = decode_function(&written, module.base, &module.returns_nothing).ok_or(FORM)?;
    if !same_function(&again, &new, next, resolve) {
        return Err("it does not read as it was written".to_owned());
    }
    if let Some(Item::Block { items, .. }) = top.get_mut(module.at.0)
        && let Some(Item::Block { items: function, .. }) = items.get_mut(module.at.1)
    {
        *function = written;
    }
    let out = write_bitcode(&top);
    if parse_bitcode(&out).as_ref() == Some(&top) { Ok(out) } else { Err("it does not read as it was written".to_owned()) }
}

#[derive(Debug, PartialEq)]
enum Constant {
    /// Nought of its type.
    Null,
    Whole(i64),
    /// The bits of a decimal.
    Decimal(u64),
    /// The constants of a structure.
    Several(Vec<u32>),
    Undefined,
}

/// What a program has around its function.
struct Module {
    /// The numbers of the types `float` and `i32`.
    float: u64,
    int: u64,
    /// With their types.
    constants: HashMap<u32, (u64, Constant)>,
    names: HashMap<u32, String>,
    /// Of each type of function.
    returns_nothing: HashMap<u64, bool>,
    /// The number of the first instruction's value.
    base: u32,
    /// Where the module stands in the file, and the function in the module.
    at: (usize, usize),
}

impl Module {
    fn read(top: &[Item]) -> Option<Self> {
        let module = top.iter().position(|i| matches!(i, Item::Block { id: MODULE_BLOCK, .. }))?;
        let Item::Block { items, .. } = &top[module] else { return None };
        let mut types: Vec<(u64, &[u64])> = Vec::new();
        let (mut values, mut constants, mut names, mut there, mut function) = (0u32, HashMap::new(), HashMap::new(), false, None);
        for (at, item) in items.iter().enumerate() {
            match item {
                Item::Block { id: TYPE_BLOCK, items, .. } => {
                    for item in items {
                        let Item::Record { code, ops } = item else { return None };
                        // (How many there are, and the name of the next, are no types.)
                        if !matches!(code, 1 | 19) {
                            types.push((*code, ops.as_slice()));
                        }
                    }
                }
                // A global value, a function.
                Item::Record { code: 7 | 8, .. } if there => return None,
                Item::Record { code: 7 | 8, .. } => values += 1,
                Item::Block { id: CONSTANTS_BLOCK, items, .. } => {
                    if std::mem::replace(&mut there, true) {
                        return None;
                    }
                    let mut of = None;
                    for item in items {
                        let Item::Record { code, ops } = item else { return None };
                        let constant = match code {
                            1 => {
                                of = Some(*ops.first()?);
                                continue;
                            }
                            2 => Constant::Null,
                            3 => Constant::Undefined,
                            4 => Constant::Whole(decode_signed(*ops.first()?)),
                            6 => Constant::Decimal(*ops.first()?),
                            7 => Constant::Several(ops.iter().map(|&id| u32::try_from(id)).collect::<Result<_, _>>().ok()?),
                            _ => return None,
                        };
                        constants.insert(values, (of?, constant));
                        values += 1;
                    }
                }
                Item::Block { id: VALUE_SYMTAB_BLOCK, items, .. } => {
                    for item in items {
                        let Item::Record { code: 1, ops } = item else { continue };
                        let (id, name) = ops.split_first()?;
                        names.insert(u32::try_from(*id).ok()?, name.iter().map(|&b| char::from(b as u8)).collect());
                    }
                }
                Item::Block { id: FUNCTION_BLOCK, .. } => {
                    if function.replace(at).is_some() {
                        return None;
                    }
                }
                _ => {}
            }
        }
        // Nothing outside the function may name a value in it: those get other numbers.
        let inside = |item: &Item| matches!(item, Item::Record { code: 2, ops } if ops.get(1).is_some_and(|&v| v >= u64::from(values)));
        if items.iter().any(|i| matches!(i, Item::Block { id: METADATA_BLOCK, items, .. } if items.iter().any(inside))) {
            return None;
        }
        let of = |wanted: &dyn Fn(u64, &[u64]) -> bool| types.iter().position(|(code, ops)| wanted(*code, ops)).map(|n| n as u64);
        let nothing = of(&|code, _| code == 2)?;
        let returns_nothing = types.iter().enumerate().filter(|(_, t)| t.0 == 21).map(|(n, t)| Some((n as u64, *t.1.get(1)? == nothing))).collect::<Option<_>>()?;
        Some(Self { float: of(&|code, _| code == 3)?, int: of(&|code, ops| code == 7 && ops.first() == Some(&32))?, constants, names, returns_nothing, base: values, at: (module, function?) })
    }
}

fn number(v: Val) -> u32 {
    match v {
        Val::Old(id) | Val::RawOld(id) => id,
        Val::NewConst(_) | Val::NewInst(_) => u32::MAX,
    }
}

/// The function of a program, to look things up in.
struct Code<'a> {
    module: &'a Module,
    insts: &'a [IrInst],
    /// Which instruction makes a value.
    made: HashMap<u32, usize>,
    /// Which block an instruction stands in, and the one above each block ([`above`]).
    block: Vec<usize>,
    above: Vec<usize>,
}

/// Where a program makes the level, and of what.
struct Place {
    /// The products of the way and the angle, each of which only a logarithm hears of.
    products: Vec<u32>,
    way: u32,
    origin: [u32; 3],
    /// Calls to make others after: `max(.., 0)` with its nought, a `log2`, and a `mad`.
    max: u32,
    zero: u32,
    log: u32,
    mad: u32,
}

impl<'a> Code<'a> {
    fn of(module: &'a Module, insts: &'a [IrInst], blocks: usize) -> Result<Self, String> {
        let mut made = HashMap::with_capacity(insts.len());
        let (mut block, mut after) = (Vec::with_capacity(insts.len()), vec![Vec::new()]);
        for (at, inst) in insts.iter().enumerate() {
            if let Some(id) = inst.old_id() {
                made.insert(id, at);
            }
            block.push(after.len() - 1);
            let to: Vec<u64> = match inst.op {
                InstOp::Ret => Vec::new(),
                InstOp::Br(to) => vec![to],
                InstOp::CondBr { t, f, .. } => vec![t, f],
                _ => continue,
            };
            *after.last_mut().expect("it begins with one") = to.into_iter().map(|b| usize::try_from(b).unwrap_or(usize::MAX)).collect();
            after.push(Vec::new());
        }
        // (Behind the last end nothing stands.)
        after.pop();
        if after.is_empty() || after.len() != blocks || block.iter().chain(after.iter().flatten()).any(|&b| b >= blocks) {
            return Err("its blocks are not those it says".to_owned());
        }
        Ok(Self { module, insts, made, block, above: above(&after) })
    }

    fn op(&self, v: u32) -> Option<&'a InstOp> {
        self.made.get(&v).map(|&at| &self.insts[at].op)
    }

    fn values(&self) -> impl Iterator<Item = u32> {
        self.insts.iter().filter_map(IrInst::old_id)
    }

    /// Whether `v` is the constant `of`.
    fn decimal(&self, v: u32, of: f32) -> bool {
        self.module.constants.get(&v).is_some_and(|(ty, k)| *ty == self.module.float && match k {
            Constant::Null => of.to_bits() == 0,
            Constant::Decimal(bits) => *bits == u64::from(of.to_bits()),
            _ => false,
        })
    }

    fn whole(&self, v: u32, of: i64) -> bool {
        self.module.constants.get(&v).is_some_and(|(_, k)| match k {
            Constant::Null => of == 0,
            Constant::Whole(n) => *n == of,
            _ => false,
        })
    }

    /// The function a call goes to.
    fn callee(&self, v: u32) -> &str {
        let Some(InstOp::Call { callee, .. }) = self.op(v) else { return "" };
        self.module.names.get(&number(*callee)).map_or("", String::as_str)
    }

    /// What DXIL's operation `opcode` takes, if `v` is one.
    fn call<const N: usize>(&self, v: u32, opcode: i64) -> Option<[u32; N]> {
        let InstOp::Call { args, .. } = self.op(v)? else { return None };
        let (first, rest) = args.split_first()?;
        if !self.whole(number(*first), opcode) || !self.callee(v).starts_with("dx.op.") {
            return None;
        }
        rest.iter().map(|&v| number(v)).collect::<Vec<_>>().try_into().ok()
    }

    /// The two of a sum, a difference or a product.
    fn two(&self, v: u32, wanted: u64) -> Option<[u32; 2]> {
        match self.op(v)? {
            InstOp::Bin { a, b, op, .. } if *op == wanted => Some([number(*a), number(*b)]),
            _ => None,
        }
    }

    /// What `v` is, whether taken for whole numbers or for decimals.
    fn bare(&self, mut v: u32) -> u32 {
        while let Some(InstOp::Cast { v: of, op: CAST_BITS, .. }) = self.op(v) {
            v = number(*of);
        }
        v
    }

    fn part(&self, v: u32) -> Option<(u32, u64)> {
        match self.op(v)? {
            InstOp::ExtractVal { agg, idx } => Some((number(*agg), *idx)),
            _ => None,
        }
    }

    /// The view, the row and the component of a constant that is read.
    fn constant(&self, v: u32) -> Option<([u32; 2], u64)> {
        let (row, n) = self.part(v)?;
        Some((self.call(row, CONSTANTS)?, n))
    }

    /// Half of `v`, where that is something doubled.
    fn half(&self, v: u32) -> Option<u32> {
        if let Some([a, b]) = self.two(v, BIN_ADD) {
            return (a == b).then_some(a);
        }
        let [a, b] = self.two(v, BIN_MUL)?;
        if self.decimal(a, 2.0) { Some(b) } else { self.decimal(b, 2.0).then_some(a) }
    }

    /// The same value, or the same constant read another time.
    fn same(&self, a: u32, b: u32) -> bool {
        let (a, b) = (self.bare(a), self.bare(b));
        a == b || matches!((self.constant(a), self.constant(b)), (Some(a), Some(b)) if a == b)
    }

    /// `max(0, log2(all) + 7) - log2(abs(cos))`: the difference `v`, as `(all, cos, the max, its nought, the logarithm of all)`.
    fn level(&self, v: u32) -> Option<(u32, u32, u32, u32, u32)> {
        let [max, slant] = self.two(v, BIN_SUB)?;
        let [a, b] = self.call(max, MAX)?;
        let (sum, zero) = if self.decimal(a, 0.0) { (b, a) } else { self.decimal(b, 0.0).then_some((a, b))? };
        let [a, b] = self.two(sum, BIN_ADD)?;
        let log = if self.decimal(a, 7.0) { b } else { self.decimal(b, 7.0).then_some(a)? };
        let [all] = self.call(log, LOG2)?;
        let [slant] = self.call(slant, LOG2)?;
        let [cos] = self.call(slant, ABS)?;
        Some((all, cos, max, zero, log))
    }

    fn find(&self) -> Result<Place, String> {
        let levels: Vec<_> = self.values().filter_map(|v| self.level(v)).collect();
        let &[(all, cos, max, zero, log)] = &levels[..] else { return Err(format!("{} levels", levels.len())) };

        // way * angle * 2, in any order.
        let (mut angles, mut ways, mut twos, mut todo) = (Vec::new(), Vec::new(), 0, vec![(all, None)]);
        while let Some((v, by)) = todo.pop() {
            if angles.len() + ways.len() + twos > 3 {
                break;
            }
            if self.decimal(v, 2.0) {
                twos += 1;
            } else if let Some(both) = self.two(v, BIN_MUL) {
                todo.extend(both.map(|x| (x, Some(v))));
            } else if let Some([x, _]) = self.two(v, BIN_ADD).filter(|[a, b]| a == b) {
                twos += 1;
                todo.push((x, Some(v)));
            } else if self.constant(self.bare(v)).is_some_and(|([_, row], n)| n == 0 && self.whole(row, 1)) {
                angles.push(v);
            } else {
                ways.push((v, by));
            }
        }
        let (&[angle], &[(way, Some(holder))], 1) = (&angles[..], &ways[..], twos) else {
            return Err(format!("a level of {} angles, {} ways and {twos} twos", angles.len(), ways.len()));
        };
        let way = self.bare(way);

        // Painted ground knows how many texels a metre has, and takes log2(way * angle) and that: the same way, in a product of its own.
        let is_angle = |v: u32| self.same(v, angle) || self.half(v).is_some_and(|v| self.same(v, angle));
        let products: Vec<u32> = self.values().filter(|&v| self.two(v, BIN_MUL).is_some_and(|[a, b]| self.bare(a) == way && is_angle(b) || self.bare(b) == way && is_angle(a))).collect();
        if !products.contains(&holder) {
            return Err("the way does not stand beside the angle".to_owned());
        }
        let mut readers: HashMap<u32, Vec<Option<u32>>> = HashMap::new();
        for inst in self.insts {
            for v in operands(&inst.op).into_iter().map(number).collect::<HashSet<_>>() {
                readers.entry(v).or_default().push(inst.old_id());
            }
        }
        for &product in &products {
            let mut v = product;
            loop {
                let of = readers.get(&v).map(Vec::as_slice).unwrap_or_default();
                let &[reader] = of else { return Err(format!("{} read a product of the way", of.len())) };
                match reader {
                    Some(r) if self.call::<1>(r, LOG2).is_some() => break,
                    Some(r) if self.half(r) == Some(v) => v = r,
                    _ => return Err("a product of the way is for something else, too".to_owned()),
                }
            }
        }

        let origin = self.origin(&self.pairs(cos)?, way)?;
        let mad = self.values().find(|&v| self.call::<3>(v, MAD).is_some() && self.callee(v).ends_with(".f32")).ok_or("no sum of a product and another in it")?;
        Ok(Place { products, way, origin, max, zero, log, mad })
    }

    /// The three products a cosine is the sum of: a direction with the ray's, in either order.
    fn pairs(&self, cos: u32) -> Result<[[u32; 2]; 3], String> {
        let (mut pairs, mut rest) = (Vec::new(), Some(cos));
        while let Some(v) = rest.take() {
            if let Some(InstOp::Select { t, f, .. }) = self.op(v)
                && self.decimal(number(*t), 0.0)
            {
                rest = Some(number(*f));
            } else if let Some([a, b, more]) = self.call(v, MAD) {
                pairs.push([a, b]);
                rest = Some(more);
            } else if let Some(both) = self.two(v, BIN_MUL) {
                pairs.push(both);
            } else if let Some([a, b]) = self.two(v, BIN_ADD) {
                let (both, more) = self.two(a, BIN_MUL).map(|p| (p, b)).or_else(|| self.two(b, BIN_MUL).map(|p| (p, a))).ok_or("the cosine is no sum of products")?;
                pairs.push(both);
                rest = Some(more);
            } else {
                return Err("the cosine is no sum of products".to_owned());
            }
            if pairs.len() > 3 {
                break;
            }
        }
        pairs.try_into().map_err(|p: Vec<_>| format!("the cosine is a sum of {}", p.len()))
    }

    /// Where the ray begins whose direction is in `pairs`: by the hit, `origin + way * direction`.
    fn origin(&self, pairs: &[[u32; 2]; 3], way: u32) -> Result<[u32; 3], String> {
        let other = |a: u32, b: u32| if self.bare(a) == way { Some(b) } else { (self.bare(b) == way).then_some(a) };
        let mut sums: Vec<[u32; 2]> = Vec::new();
        for v in self.values() {
            if let Some([a, b, more]) = self.call(v, MAD) {
                sums.extend(other(a, b).map(|d| [self.bare(d), self.bare(more)]));
            } else if let Some([a, b]) = self.two(v, BIN_ADD) {
                for (product, more) in [(a, b), (b, a)] {
                    sums.extend(self.two(product, BIN_MUL).and_then(|[a, b]| other(a, b)).map(|d| [self.bare(d), self.bare(more)]));
                }
            }
        }
        // (The cosine may take the direction only where there is one: `select(there, direction, another)`.)
        let arms = |v: u32| {
            let v = self.bare(v);
            match self.op(v) {
                Some(InstOp::Select { t, f, .. }) => vec![v, self.bare(number(*t)), self.bare(number(*f))],
                _ => vec![v],
            }
        };
        let mut known = HashMap::from([(way, true)]);
        let (mut origin, mut directions) = (Vec::new(), HashSet::new());
        for pair in pairs {
            let of: Vec<u32> = pair.iter().flat_map(|&v| arms(v)).collect();
            let all: HashSet<[u32; 2]> = sums.iter().filter(|[d, o]| of.contains(d) && !self.module.constants.contains_key(o)).copied().filter(|[_, o]| !self.goes_by(*o, &mut known)).collect();
            let &[[direction, from]] = &all.into_iter().collect::<Vec<_>>()[..] else { return Err("the cosine's direction is not that of one ray".to_owned()) };
            directions.insert(direction);
            origin.push(from);
        }
        if directions.len() != 3 || origin.iter().collect::<HashSet<_>>().len() != 3 {
            return Err("three that are not three".to_owned());
        }
        // For the ray of a pixel each of the three is a depth that was read, times the pixel's own ray: the same depth.
        let mut depths = HashSet::new();
        if origin.iter().any(|&v| self.from_depth(v, &mut HashSet::new(), &mut depths) != 1) {
            return Err("an origin is no depth times a ray".to_owned());
        }
        if depths.len() != 1 {
            return Err("an origin of several depths".to_owned());
        }
        origin.try_into().map_err(|_| "an origin is three".to_owned())
    }

    /// Whether `v` is reckoned from one of the `known`. (What comes out of memory or from another block is not.)
    fn goes_by(&self, v: u32, known: &mut HashMap<u32, bool>) -> bool {
        let v = self.bare(v);
        if let Some(&is) = known.get(&v) {
            return is;
        }
        known.insert(v, false);
        let is = self.op(v).is_some_and(|op| {
            matches!(op, InstOp::Bin { .. } | InstOp::Cast { .. } | InstOp::Cmp2 { .. } | InstOp::Select { .. } | InstOp::Call { .. })
                && !self.callee(v).to_ascii_lowercase().contains("load")
                && operands(op).into_iter().any(|x| self.goes_by(number(x), known))
        });
        known.insert(v, is);
        is
    }

    /// How many ways `v` comes from a product with a depth that was read. Gathers the depths.
    fn from_depth(&self, v: u32, seen: &mut HashSet<u32>, depths: &mut HashSet<u32>) -> usize {
        let v = self.bare(v);
        if !seen.insert(v) {
            return 0;
        }
        if let Some(InstOp::Phi { incoming, .. }) = self.op(v) {
            return incoming.iter().map(|&(x, _)| self.from_depth(number(x), seen, depths)).sum();
        }
        let depth = |x: &u32| self.part(*x).is_some_and(|(read, n)| n == 0 && self.call::<8>(read, TEXTURE_LOAD).is_some());
        match self.two(v, BIN_MUL).and_then(|both| both.map(|x| self.bare(x)).into_iter().find(depth)) {
            Some(x) => {
                depths.insert(x);
                1
            }
            None => 0,
        }
    }

    /// Whether `view` is that of the words of the program's constants: `b0, space0`.
    fn is_words(&self, view: u32) -> bool {
        let Some([of, _]) = self.call(view, ANNOTATE) else { return false };
        let Some([binding, ..]) = self.call::<3>(of, FROM_BINDING) else { return false };
        // (From register, to register, space, kind: 2 for constants.)
        matches!(self.module.constants.get(&binding), Some((_, Constant::Several(parts))) if parts.len() == 4 && parts.iter().zip([0, 0, 0, 2]).all(|(&p, n)| self.whole(p, n)))
    }

    /// Whether what `v` makes is there wherever `reader` stands.
    fn is_before(&self, v: u32, reader: u32) -> bool {
        let (Some(&v), Some(&reader)) = (self.made.get(&v), self.made.get(&reader)) else { return false };
        let (from, mut to) = (self.block[v], self.block[reader]);
        while to != from {
            if to == 0 || self.above[to] == NOWHERE {
                return false;
            }
            to = self.above[to];
        }
        v < reader
    }

    /// `v`, a call, with other arguments (and as another operation of its function).
    fn like(&self, v: u32, opcode: Option<u32>, new: &[Val]) -> Result<InstOp, String> {
        let Some(InstOp::Call { paramattr, flags, fn_ty, callee, args }) = self.op(v) else { return Err("no call to make another after".to_owned()) };
        let first = opcode.map(Val::Old).or(args.first().copied());
        Ok(InstOp::Call { paramattr: *paramattr, flags: *flags, fn_ty: *fn_ty, callee: *callee, args: first.into_iter().chain(new.iter().copied()).collect() })
    }

    /// The instructions with `way + max(0, |origin| - near)` for the way in each product.
    fn with_whole_way(&self) -> Result<Vec<IrInst>, String> {
        let place = self.find()?;
        // The row the word is in, which must be nobody's.
        let rows: Vec<(u32, [u32; 2])> = self.values().filter_map(|v| Some((v, self.call::<2>(v, CONSTANTS)?))).filter(|(_, [view, row])| self.whole(*row, i64::from(WORD / 4)) && self.is_words(*view)).collect();
        let &(row, [view, row_number]) = rows.first().ok_or("it does not read the row of the word")?;
        if self.values().any(|v| self.part(v).is_some_and(|(of, n)| n == u64::from(WORD % 4) && rows.iter().any(|r| r.0 == of))) {
            return Err(format!("word {WORD} is taken"));
        }
        // A ray of a pixel, or one for the light of the room. (Where that is not asked, only the first come here.)
        let is_mode = |v: u32| {
            let Some(InstOp::Cmp2 { a, b, pred: PRED_ULT }) = self.op(v) else { return false };
            let Some([x, y]) = self.two(number(*a), BIN_ADD).filter(|_| self.whole(number(*b), 3)) else { return false };
            let of = if self.whole(y, -4) { Some(x) } else { self.whole(x, -4).then_some(y) };
            of.and_then(|v| self.constant(self.bare(v))).is_some_and(|(_, n)| n == 3)
        };
        let modes: Vec<u32> = self.values().filter(|&v| is_mode(v)).collect();
        if modes.len() > 1 {
            return Err("two kinds of rays are told apart".to_owned());
        }
        let mode = modes.first().copied();
        let known = |product: u32| place.origin.iter().chain([&place.way, &view]).chain(&mode).all(|&v| self.is_before(v, product));
        if !place.products.iter().all(|&p| known(p)) {
            return Err("something is not known yet where the level is made".to_owned());
        }
        if ![place.max, place.log, place.mad].iter().all(|&v| self.callee(v).ends_with(".f32")) {
            return Err("its level is not of 32 bits".to_owned());
        }
        let (float, int) = (self.module.float, self.module.int);
        // Whether each has to be taken for a decimal first.
        let bits = |v: u32| match self.op(v) {
            Some(InstOp::Phi { ty, .. }) if *ty == float => Ok(false),
            Some(InstOp::Phi { ty, .. }) if *ty == int => Ok(true),
            _ => Err("an origin or a way of another type"),
        };
        let [x, y, z] = place.origin;
        let four = [(x, bits(x)?), (y, bits(y)?), (z, bits(z)?), (place.way, bits(place.way)?)];
        let sqrt = self.module.constants.iter().filter(|(_, k)| **k == (int, Constant::Whole(SQRT))).map(|(&id, _)| id).min().ok_or("no number of the root in it")?;

        let mut out = Vec::with_capacity(self.insts.len() + 20 * place.products.len());
        let mut next = 0;
        for inst in self.insts {
            if !inst.old_id().is_some_and(|id| place.products.contains(&id)) {
                out.push(inst.clone());
                continue;
            }
            let mut put = |op: InstOp| {
                let id = Val::NewInst(next);
                next += 1;
                out.push(IrInst { id: Some(id), op });
                id
            };
            let decimal = |v: Val| InstOp::Cast { v, ty: float, op: CAST_BITS };
            let times = |a: Val, b: Val| InstOp::Bin { a, b, op: BIN_MUL, flags: None };
            let words = put(self.like(row, None, &[Val::Old(view), Val::Old(row_number)])?);
            let mut near = put(InstOp::ExtractVal { agg: words, idx: u64::from(WORD % 4) });
            if !self.callee(row).ends_with(".f32") {
                near = put(decimal(near));
            }
            let [x, y, z, way] = four.map(|(v, bits)| if bits { put(decimal(Val::Old(v))) } else { Val::Old(v) });
            let sum = put(times(x, x));
            let sum = put(self.like(place.mad, None, &[y, y, sum])?);
            let sum = put(self.like(place.mad, None, &[z, z, sum])?);
            let far = put(self.like(place.log, Some(sqrt), &[sum])?);
            let far = put(InstOp::Bin { a: far, b: near, op: BIN_SUB, flags: None });
            let mut more = put(self.like(place.max, None, &[far, Val::Old(place.zero)])?);
            if let Some(mode) = mode {
                more = put(InstOp::Select { t: more, f: Val::Old(place.zero), cond: Val::Old(mode) });
            }
            let whole = put(InstOp::Bin { a: way, b: more, op: BIN_ADD, flags: None });
            let mut product = inst.clone();
            if let InstOp::Bin { a, b, .. } = &mut product.op {
                *(if self.bare(number(*a)) == place.way { a } else { b }) = whole;
            }
            out.push(product);
        }
        Ok(out)
    }
}

const NOWHERE: usize = usize::MAX;

/// The last block that every way to a block leads through, of each; the first is its own, and one no way leads to has [`NOWHERE`]. `after`: where each
/// goes on, all of them among it.
fn above(after: &[Vec<usize>]) -> Vec<usize> {
    let mut seen = vec![false; after.len()];
    seen[0] = true;
    let (mut order, mut open) = (Vec::new(), vec![(0usize, 0usize)]);
    while let Some((block, next)) = open.last_mut() {
        let block = *block;
        if let Some(&to) = after[block].get(*next) {
            *next += 1;
            if !std::mem::replace(&mut seen[to], true) {
                open.push((to, 0));
            }
        } else {
            order.push(block);
            open.pop();
        }
    }
    let mut place = vec![0; after.len()];
    order.iter().enumerate().for_each(|(n, &block)| place[block] = n);
    let mut before: Vec<Vec<usize>> = vec![Vec::new(); after.len()];
    for &block in &order {
        after[block].iter().for_each(|&to| before[to].push(block));
    }
    let mut above = vec![NOWHERE; after.len()];
    above[0] = 0;
    loop {
        let mut settled = true;
        for &block in order.iter().rev().skip(1) {
            let mut new = NOWHERE;
            for &from in before[block].iter().filter(|&&b| above[b] != NOWHERE) {
                let mut other = from;
                if new == NOWHERE {
                    new = from;
                }
                while other != new {
                    if place[other] < place[new] {
                        other = above[other];
                    } else {
                        new = above[new];
                    }
                }
            }
            if above[block] != new {
                above[block] = new;
                settled = false;
            }
        }
        if settled {
            return above;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ballots::{encode_signed, rebuild_container};

    /// The types of the little program below.
    const VOID: u64 = 0;
    const INT: u64 = 1;
    const FLOAT: u64 = 3;
    /// Functions that return a number, and several.
    const ONE: u64 = 5;
    const SEVERAL: u64 = 6;
    /// Its functions, by their numbers.
    const NAMES: [(&str, u64); 9] = [
        ("main", 7),
        ("dx.op.unary.f32", ONE),
        ("dx.op.binary.f32", ONE),
        ("dx.op.tertiary.f32", ONE),
        ("dx.op.cbufferLoadLegacy.i32", SEVERAL),
        ("dx.op.cbufferLoadLegacy.f32", SEVERAL),
        ("dx.op.annotateHandle", SEVERAL),
        ("dx.op.createHandleFromBinding", SEVERAL),
        ("dx.op.textureLoad.f32", SEVERAL),
    ];
    const UNARY: u32 = 1;
    const BINARY: u32 = 2;
    const TERTIARY: u32 = 3;
    const WHOLE_ROW: u32 = 4;
    const ROW: u32 = 5;
    const NOTED: u32 = 6;
    const BOUND: u32 = 7;
    const TEXTURE: u32 = 8;
    /// Its constants stand behind the functions: these, the decimals 0, 2 and 7, and the binding of its words.
    const WHOLE: [i64; 14] = [0, 1, 2, 3, -4, 6, 23, 24, 35, 46, 59, 66, 216, 217];
    const FIRST: u32 = NAMES.len() as u32;
    const ZERO: Val = Val::Old(FIRST + 14);
    const TWO: Val = Val::Old(FIRST + 15);
    const SEVEN: Val = Val::Old(FIRST + 16);
    const BINDING: Val = Val::Old(FIRST + 17);
    const BASE: u32 = FIRST + 18;

    fn int(n: i64) -> Val {
        Val::Old(FIRST + WHOLE.iter().position(|&w| w == n).expect("one of them") as u32)
    }

    #[derive(Clone, Copy, Default)]
    struct Kind {
        /// It asks what kind of ray it has.
        mode: bool,
        /// The way is the bits of a whole number, as where it was kept in 16 bits.
        bits: bool,
        /// Another product of the way and the angle, in a block behind.
        painted: bool,
        /// The cosine takes the direction through a choice.
        chosen: bool,
        taken: bool,
        read_twice: bool,
        two_depths: bool,
        /// The view of its words is made on one of two ways.
        late: bool,
    }

    struct Maker(Vec<IrInst>, u32);

    impl Maker {
        fn put(&mut self, op: InstOp) -> Val {
            let id = Val::Old(self.1);
            self.1 += 1;
            self.0.push(IrInst { id: Some(id), op });
            id
        }

        fn end(&mut self, op: InstOp) {
            self.0.push(IrInst { id: None, op });
        }

        fn call(&mut self, function: u32, opcode: i64, args: &[Val]) -> Val {
            let args = [int(opcode)].into_iter().chain(args.iter().copied()).collect();
            self.put(InstOp::Call { paramattr: 0, flags: 1 << 15, fn_ty: NAMES[function as usize].1, callee: Val::Old(function), args })
        }

        fn two(&mut self, a: Val, b: Val, op: u64) -> Val {
            self.put(InstOp::Bin { a, b, op, flags: None })
        }

        fn part(&mut self, agg: Val, idx: u64) -> Val {
            self.put(InstOp::ExtractVal { agg, idx })
        }

        fn three(&mut self, agg: Val) -> [Val; 3] {
            [0, 1, 2].map(|n| self.part(agg, n))
        }

        fn view(&mut self) -> Val {
            let bound = self.call(BOUND, FROM_BINDING, &[BINDING, int(0), int(0)]);
            self.call(NOTED, ANNOTATE, &[bound, int(0)])
        }

        /// One picture's value where a pixel is.
        fn depth(&mut self) -> Val {
            let read = self.call(TEXTURE, TEXTURE_LOAD, &[int(0); 8]);
            self.part(read, 0)
        }
    }

    /// A program as the game's are, without all that has nothing to do with it. (The numbers of rows are not the game's but for 1 and 3.)
    fn program(kind: Kind) -> Vec<u8> {
        let mut m = Maker(Vec::new(), BASE);
        // Block 0: which kind of ray.
        let view = m.view();
        let words = m.call(WHOLE_ROW, CONSTANTS, &[view, int(3)]);
        m.part(words, 0);
        if kind.taken {
            m.part(words, 1);
        }
        let row = m.call(WHOLE_ROW, CONSTANTS, &[view, int(1)]);
        let mode = m.part(row, 3);
        let is_pixels = if kind.mode {
            let less = m.two(mode, int(-4), BIN_ADD);
            m.put(InstOp::Cmp2 { a: less, b: int(3), pred: PRED_ULT })
        } else {
            m.put(InstOp::Cmp2 { a: mode, b: int(6), pred: super::super::PRED_EQ })
        };
        m.end(InstOp::CondBr { t: 1, f: 2, cond: is_pixels });
        // Block 1: from a mirror. Block 2: from elsewhere.
        let depth = m.depth();
        let other_depth = if kind.two_depths { m.depth() } else { depth };
        let rays = m.call(ROW, CONSTANTS, &[view, int(2)]);
        let [x, y, z] = m.three(rays);
        let mirror = [m.two(depth, x, BIN_MUL), m.two(y, depth, BIN_MUL), m.two(other_depth, z, BIN_MUL)];
        m.end(InstOp::Br(3));
        let places = m.call(ROW, CONSTANTS, &[view, int(0)]);
        let elsewhere = m.three(places);
        m.end(InstOp::Br(3));
        // Block 3: the hit, the slant, the level.
        let origin = [0, 1, 2].map(|n| m.put(InstOp::Phi { ty: FLOAT, incoming: vec![(mirror[n], 1), (elsewhere[n], 2)] }));
        let lengths = [int(23), int(24)];
        let lengths = if kind.bits { lengths } else { [SEVEN, TWO] };
        let phi = m.put(InstOp::Phi { ty: if kind.bits { INT } else { FLOAT }, incoming: vec![(lengths[0], 1), (lengths[1], 2)] });
        let way = if kind.bits { m.put(InstOp::Cast { v: phi, ty: FLOAT, op: CAST_BITS }) } else { phi };
        let ways = m.call(ROW, CONSTANTS, &[view, int(23)]);
        let direction = m.three(ways);
        m.call(TERTIARY, MAD, &[way, direction[0], origin[0]]);
        m.call(TERTIARY, MAD, &[direction[1], way, origin[1]]);
        let gone = m.two(way, direction[2], BIN_MUL);
        m.two(origin[2], gone, BIN_ADD);
        let slants = m.call(ROW, CONSTANTS, &[view, int(24)]);
        let slant = m.three(slants);
        let seen = if kind.chosen { direction.map(|d| m.put(InstOp::Select { t: d, f: ZERO, cond: is_pixels })) } else { direction };
        let cos = m.two(seen[0], slant[0], BIN_MUL);
        let cos = m.call(TERTIARY, MAD, &[seen[1], slant[1], cos]);
        let cos = m.call(TERTIARY, MAD, &[slant[2], seen[2], cos]);
        let angles = m.call(ROW, CONSTANTS, &[view, int(1)]);
        let angle = m.part(angles, 0);
        let product = m.two(way, angle, BIN_MUL);
        if kind.read_twice {
            m.two(product, SEVEN, BIN_ADD);
        }
        let twice = m.two(product, product, BIN_ADD);
        let log = m.call(UNARY, LOG2, &[twice]);
        let sum = m.two(log, SEVEN, BIN_ADD);
        let level = m.call(BINARY, MAX, &[sum, ZERO]);
        let abs = m.call(UNARY, ABS, &[cos]);
        let steep = m.call(UNARY, LOG2, &[abs]);
        m.two(level, steep, BIN_SUB);
        m.end(InstOp::Br(4));
        // Block 4: painted ground.
        if kind.painted {
            let angles = m.call(ROW, CONSTANTS, &[view, int(1)]);
            let angle = m.part(angles, 0);
            let product = m.two(angle, way, BIN_MUL);
            m.call(UNARY, LOG2, &[product]);
        }
        m.end(InstOp::Ret);

        let Maker(mut insts, _) = m;
        if kind.late {
            // The words are read in block 2 alone, by a view of that block; what stood in block 0 reads another row.
            let at = insts.iter().position(|i| i.id == Some(words)).expect("it was put there");
            if let InstOp::Call { args, .. } = &mut insts[at].op {
                args[2] = int(0);
            }
            let at = insts.iter().position(|i| i.id == Some(places)).expect("it was put there");
            let call = |function: u32, opcode: i64, args: &[Val]| InstOp::Call {
                paramattr: 0, flags: 1 << 15, fn_ty: SEVERAL, callee: Val::Old(function), args: [int(opcode)].into_iter().chain(args.iter().copied()).collect(),
            };
            let new = [
                (0, call(BOUND, FROM_BINDING, &[BINDING, int(0), int(0)])),
                (1, call(NOTED, ANNOTATE, &[Val::NewInst(0), int(0)])),
                (2, call(WHOLE_ROW, CONSTANTS, &[Val::NewInst(1), int(3)])),
            ];
            drop(insts.splice(at..at, new.map(|(n, op)| IrInst { id: Some(Val::NewInst(n)), op })));
        }
        let numbers: HashMap<Val, u32> = insts.iter().filter_map(|i| i.id).zip(BASE..).collect();
        let resolve = |v: Val| match v {
            Val::Old(id) if id < BASE => Some(id),
            other => numbers.get(&other).copied(),
        };
        let function = encode_function(5, &insts, BASE, resolve).expect("it is whole");

        let record = |code: u64, ops: &[u64]| Item::Record { code, ops: ops.to_vec() };
        let types = vec![
            record(1, &[8]),
            record(2, &[]),
            record(7, &[32]),
            record(7, &[1]),
            record(3, &[]),
            record(18, &[0, FLOAT, FLOAT, FLOAT, FLOAT]),
            record(21, &[0, FLOAT]),
            record(21, &[0, 4]),
            record(21, &[0, VOID]),
        ];
        let mut constants = vec![record(1, &[INT])];
        constants.extend(WHOLE.map(|n| record(4, &[encode_signed(n)])));
        constants.extend([record(1, &[FLOAT]), record(2, &[]), record(6, &[u64::from(2f32.to_bits())]), record(6, &[u64::from(7f32.to_bits())])]);
        constants.extend([record(1, &[4]), record(7, &[0, 0, 0, 2].map(|n| u64::from(number(int(n)))))]);
        let names = NAMES.iter().zip(0u64..).map(|((name, _), n)| Item::Record { code: 1, ops: [n].into_iter().chain(name.bytes().map(u64::from)).collect() }).collect();
        let block = |id: u64, items: Vec<Item>| Item::Block { id, abbrev: 4, items };
        let mut items = vec![block(TYPE_BLOCK, types)];
        items.extend(NAMES.map(|(_, ty)| record(8, &[ty])));
        items.extend([block(CONSTANTS_BLOCK, constants), block(VALUE_SYMTAB_BLOCK, names), block(FUNCTION_BLOCK, function)]);
        write_bitcode(&[block(MODULE_BLOCK, items)])
    }

    /// What the program reads, as the card would have it.
    struct Read {
        depth: f32,
        ray: [f32; 3],
        elsewhere: [f32; 3],
        direction: [f32; 3],
        slant: [f32; 3],
        angle: f32,
        mode: u32,
        near: f32,
    }

    const READ: Read = Read { depth: 40.0, ray: [0.5, -0.25, 1.0], elsewhere: [90.0, 3.0, 2.0], direction: [0.6, 0.0, 0.8], slant: [0.1, 0.9, 0.5], angle: 0.01, mode: 6, near: 5.0 };

    /// Runs a program: its level, the one difference that begins with the greater of two, and its last logarithm.
    fn run(bitcode: &[u8], read: &Read) -> [f32; 2] {
        let top = parse_bitcode(bitcode).unwrap();
        let module = Module::read(&top).unwrap();
        let Item::Block { items, .. } = &top[module.at.0] else { panic!() };
        let Item::Block { items: function, .. } = &items[module.at.1] else { panic!() };
        let (blocks, insts) = decode_function(function, module.base, &module.returns_nothing).unwrap();
        let code = Code::of(&module, &insts, blocks as usize).unwrap();
        let mut values: HashMap<u32, Vec<u32>> = HashMap::new();
        for (&id, (_, constant)) in &module.constants {
            values.insert(id, match constant {
                Constant::Whole(n) => vec![*n as u32],
                Constant::Decimal(bits) => vec![*bits as u32],
                _ => vec![0],
            });
        }
        let row = |n: u32| -> Vec<u32> {
            let of = |v: [f32; 3]| [v[0], v[1], v[2], 0.0].map(f32::to_bits).to_vec();
            match n {
                0 => of(read.elsewhere),
                1 => vec![read.angle.to_bits(), 0, 0, read.mode],
                2 => of(read.ray),
                3 => vec![1, read.near.to_bits(), 0, 0],
                23 => of(read.direction),
                24 => of(read.slant),
                _ => panic!("row {n}"),
            }
        };
        let (mut before, mut now, mut last) = (0u64, 0u64, [f32::NAN; 2]);
        'blocks: loop {
            let here = now;
            for (inst, _) in insts.iter().zip(&code.block).filter(|(_, b)| **b as u64 == here) {
                let bits = |v: Val| values[&number(v)][0];
                let float = |v: Val| f32::from_bits(bits(v));
                let of_floats = |f: f32| vec![f.to_bits()];
                let made = match &inst.op {
                    InstOp::Ret => return last,
                    InstOp::Br(to) => {
                        (before, now) = (now, *to);
                        continue 'blocks;
                    }
                    InstOp::CondBr { t, f, cond } => {
                        (before, now) = (now, if bits(*cond) != 0 { *t } else { *f });
                        continue 'blocks;
                    }
                    // (The one sum of whole numbers has one for its second.)
                    InstOp::Bin { a, b, .. } if number(*b) == number(int(-4)) => vec![bits(*a).wrapping_add(bits(*b))],
                    InstOp::Bin { a, b, op: BIN_ADD, .. } => of_floats(float(*a) + float(*b)),
                    InstOp::Bin { a, b, op: BIN_SUB, .. } => {
                        let less = float(*a) - float(*b);
                        if code.call::<2>(number(*a), MAX).is_some() {
                            last[0] = less;
                        }
                        of_floats(less)
                    }
                    InstOp::Bin { a, b, .. } => of_floats(float(*a) * float(*b)),
                    InstOp::Cast { v, .. } => vec![bits(*v)],
                    InstOp::Phi { incoming, .. } => vec![bits(incoming.iter().find(|i| i.1 == before).unwrap().0)],
                    InstOp::ExtractVal { agg, idx } => vec![values[&number(*agg)][*idx as usize]],
                    InstOp::Cmp2 { a, b, pred } => vec![u32::from(if *pred == PRED_ULT { bits(*a) < bits(*b) } else { bits(*a) == bits(*b) })],
                    InstOp::Select { t, f, cond } => vec![if bits(*cond) != 0 { bits(*t) } else { bits(*f) }],
                    InstOp::Call { args, .. } => match i64::from(bits(args[0])) {
                        ABS => of_floats(float(args[1]).abs()),
                        LOG2 => {
                            last[1] = float(args[1]).log2();
                            of_floats(last[1])
                        }
                        SQRT => of_floats(float(args[1]).sqrt()),
                        MAX => of_floats(float(args[1]).max(float(args[2]))),
                        MAD => of_floats(float(args[1]) * float(args[2]) + float(args[3])),
                        CONSTANTS => row(bits(args[2])),
                        TEXTURE_LOAD => vec![read.depth.to_bits(); 4],
                        ANNOTATE | FROM_BINDING => vec![0],
                        other => panic!("operation {other}"),
                    },
                    other => panic!("{other:?}"),
                };
                values.insert(inst.old_id().unwrap(), made);
            }
            panic!("a block without an end");
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn a_far_mirror_counts_and_the_light_of_the_room_does_not() {
        let length = |v: [f32; 3]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
        let cos: f32 = READ.direction.iter().zip(READ.slant).map(|(a, b)| a * b).sum();
        let level = |way: f32| [((way * READ.angle * 2.0).log2() + 7.0).max(0.0) - cos.abs().log2(), (way * READ.angle).log2()];
        for n in 0..8 {
            let kind = Kind { mode: n & 1 != 0, painted: n & 2 != 0, chosen: n & 4 != 0, ..Kind::default() };
            let before = program(kind);
            let after = changed_bitcode(&before).unwrap();
            let same = |read: &Read, way: f32| {
                let (got, wanted) = (run(&after, read), level(way));
                assert!(close(got[0], wanted[0]) && (!kind.painted || close(got[1], wanted[1])), "{n}: {got:?} {wanted:?}");
            };
            // The way is seven metres from a mirror and two from elsewhere.
            assert!(close(run(&before, &READ)[0], level(7.0)[0]));
            let far = READ.depth * length(READ.ray);
            same(&READ, 7.0 + far - 5.0);
            // A near mirror, and the switch: as before, to the last bit.
            for read in [Read { depth: 4.0, ..READ }, Read { near: f32::MAX, ..READ }] {
                assert_eq!(run(&after, &read).map(f32::to_bits), run(&before, &read).map(f32::to_bits), "{n}");
            }
            // No step where they begin to count.
            same(&Read { depth: 5.01 / length(READ.ray), ..READ }, 7.01);
            if kind.mode && !kind.chosen {
                let room = Read { mode: 1, ..READ };
                assert_eq!(run(&after, &room).map(f32::to_bits), run(&before, &room).map(f32::to_bits), "{n}");
                assert!(close(run(&after, &room)[0], level(2.0)[0]));
            }
        }
    }

    #[test]
    fn a_way_kept_as_whole_numbers_is_taken_for_a_decimal() {
        let new = changed_bitcode(&program(Kind { bits: true, mode: true, painted: true, ..Kind::default() })).unwrap();
        let top = parse_bitcode(&new).unwrap();
        let module = Module::read(&top).unwrap();
        let Item::Block { items, .. } = &top[module.at.0] else { panic!() };
        let Item::Block { items: function, .. } = &items[module.at.1] else { panic!() };
        let (_, insts) = decode_function(function, module.base, &module.returns_nothing).unwrap();
        // The program's own, and in front of each of the two products one for the way and one for the word.
        assert_eq!(insts.iter().filter(|i| matches!(i.op, InstOp::Cast { op: CAST_BITS, ty: FLOAT, .. })).count(), 5);
    }

    #[test]
    fn what_does_not_fit_the_rule_is_refused() {
        let refused = |kind: Kind| changed_bitcode(&program(kind)).unwrap_err();
        let kind = Kind { mode: true, ..Kind::default() };
        assert_eq!(refused(Kind { taken: true, ..kind }), "word 13 is taken");
        assert_eq!(refused(Kind { read_twice: true, ..kind }), "2 read a product of the way");
        assert_eq!(refused(Kind { two_depths: true, ..kind }), "an origin of several depths");
        assert_eq!(refused(Kind { late: true, ..kind }), "something is not known yet where the level is made");
        // One that is changed is not changed again.
        assert!(changed_bitcode(&changed_bitcode(&program(kind)).unwrap()).is_err());
        assert!(changed_bitcode(b"no bitcode").is_err());
    }

    /// Binding data with these words, and something behind them.
    fn bindings(words: &[u32]) -> Vec<u8> {
        let rows = words.iter().flat_map(|&w| [w, 2, 0, 1]);
        let all = [7, 0, words.len() as u32].into_iter().chain(rows).chain([0xabcd]);
        b"VSH5".iter().copied().chain(all.flat_map(u32::to_le_bytes)).collect()
    }

    #[test]
    fn the_binding_data_asks_for_the_word_once() {
        let before = bindings(&[4, 5, 12]);
        let after = with_word(&before).unwrap();
        let word = |at: usize| u32::from_le_bytes(after[at..at + 4].try_into().unwrap());
        assert_eq!((after.len(), word(12)), (before.len() + 16, 4));
        assert_eq!([64, 68, 72, 76, 80].map(word), [WORD, 0, 0x126, 0, 0xabcd]);
        assert_eq!(after[16..64], before[16..64]);
        assert!(with_word(&after).is_err());
        // The row is not among what it reads: its root signature would be another one.
        for words in [&[4, 5][..], &[12, 16], &[]] {
            assert!(with_word(&bindings(words)).is_err(), "{words:?}");
        }
        assert!(with_word(&before[..40]).is_err() && with_word(b"VSH4").is_err());
        assert!(with_word(&[b"VSH5".to_vec(), [7u32, 0, u32::MAX].iter().flat_map(|w| w.to_le_bytes()).collect()].concat()).is_err());
    }

    /// A container with nothing but this program. `kind`: 5 for compute.
    fn container(kind: u32, bitcode: &[u8]) -> Vec<u8> {
        let head = [(kind << 16 | 0x66).to_le_bytes(), [0; 4], *b"DXIL", 0x106u32.to_le_bytes(), 16u32.to_le_bytes(), [0; 4]].concat();
        rebuild_container(&[(*b"DXIL", &with_bitcode(&head, bitcode)[..])])
    }

    #[test]
    fn only_the_programs_of_the_list_and_whole_containers_are_changed() {
        assert!(PROGRAMS.is_sorted() && PROGRAMS.windows(2).all(|two| two[0] != two[1]));
        let (bitcode, words) = (program(Kind::default()), bindings(&[12]));
        let code = container(5, &bitcode);
        assert!(whole_way(1, &code, &words).is_none());
        let (new, asked) = whole_way(PROGRAMS[0], &code, &words).unwrap().unwrap();
        assert_eq!((new, asked), (container(5, &changed_bitcode(&bitcode).unwrap()), with_word(&words).unwrap()));
        assert!(whole_way(PROGRAMS[0], &container(0, &bitcode), &words).unwrap().is_err());
        assert!(whole_way(PROGRAMS[0], &code, b"").unwrap().is_err() && whole_way(PROGRAMS[0], b"", &words).unwrap().is_err());
        // One whose digest is not its own, as another's hand would leave it.
        let mut other = code;
        other[4] ^= 1;
        assert!(whole_way(PROGRAMS[0], &other, &words).unwrap().is_err());
    }

    #[test]
    fn every_way_to_a_block_leads_through_the_one_above() {
        // 0 to 1 and 2, both to 3; 3 to itself by 4, and to 5. Nothing goes to 6.
        assert_eq!(above(&[vec![1, 2], vec![3], vec![3], vec![4, 5], vec![3], vec![], vec![5]]), [0, 0, 0, 0, 3, 3, NOWHERE]);
        assert_eq!(above(&[vec![]]), [0]);
    }

    /// `LARP_OLD_PACK`: a `render.pack` made before these programs were changed.
    #[test]
    #[ignore = "needs a pack of the game's programs and the validator of the Windows SDK"]
    fn all_of_the_games_are_changed_and_valid() {
        use std::io::{Read as _, Seek, SeekFrom};
        let mut file = std::fs::File::open(std::env::var_os("LARP_OLD_PACK").expect("LARP_OLD_PACK says where the pack is")).unwrap();
        let mut head = [0; 16];
        file.read_exact(&mut head).unwrap();
        let mut rows = vec![0; 56 * u32::from_le_bytes(head[8..12].try_into().unwrap()) as usize];
        file.read_exact(&mut rows).unwrap();
        let mut validator = larp_shader::emit::validator::Validator::load(larp_shader::emit::validator::Validator::default_path().as_deref()).unwrap();
        let (mut done, mut wrong) = (0, Vec::new());
        for row in rows.chunks_exact(56) {
            let word = |at: usize| u32::from_le_bytes(row[at..at + 4].try_into().unwrap());
            let hash = u64::from_le_bytes(row[..8].try_into().unwrap());
            if row[8..10] != [3, 0] || PROGRAMS.binary_search(&hash).is_err() {
                continue;
            }
            let (mut bindings, mut code) = (vec![0; word(48) as usize], vec![0; word(12) as usize]);
            file.seek(SeekFrom::Start(u64::from_le_bytes(row[16..24].try_into().unwrap()))).unwrap();
            file.read_exact(&mut bindings).unwrap();
            file.read_exact(&mut code).unwrap();
            match whole_way(hash, &code, &bindings).unwrap().and_then(|(mut new, _)| validator.validate(&mut new)) {
                Ok(()) => done += 1,
                Err(why) => wrong.push(format!("{hash:016x}: {why}")),
            }
        }
        assert_eq!((done, wrong), (PROGRAMS.len(), Vec::new()));
    }
}
