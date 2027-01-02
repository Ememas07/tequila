// The entries of `by_hash::FENCED_MEETINGS`: data only, read by the code there (which says what
// an entry means); not part of the translator's identity (`crate::sources`): each
// program's cache key takes what applies to it (`crate::emit::rules_for`).
// From Vilocity 0a0fe79 by Voidopcode (https://git.gtahub.st/Voidopcode/Vilocity), GPL-3.0-or-later.
&[
    // The programs that list the far trees of a batch by distance: every group adds to the
    // counts of the lists, then its thread 0 takes one off the groups still open
    // (buffer_atomic_add of -1, returned through LDS[0]), and the group that took the last one
    // off reads the counts of all of them. The meetings stand before that step and before the
    // read of LDS[0].
    0x1c4b3c0547e3e6fa, // CS_Slod_BatchCull
    0x651c3e09492461e5, // CS_Slod_BatchCull_ImposterOnly
    0x038bdace6570bb21, // CS_Slod_BatchCullReflect
    0x508bd37c5156bbe2, // CS_Slod_BatchNoCull
    0xa80875c42562d595, // CS_Slod_BatchCull_ValidateInst
    0x67988243e32ad516, // CS_Slod_BatchCull_ValidateInstInv
]
