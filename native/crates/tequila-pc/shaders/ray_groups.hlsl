// Full groups for the programs that shade what the rays hit (src/render/ray_groups.rs). GPL-3.0-or-later.
//
//   dxc -T cs_6_6 -E clear -Qstrip_reflect -Fo ray_groups_clear.dxil ray_groups.hlsl
//   dxc -T cs_6_6 -E spare -Qstrip_reflect -Fo ray_groups_spare.dxil ray_groups.hlsl
//   dxc -T cs_6_6 -E cut -Qstrip_reflect -Fo ray_groups_cut.dxil ray_groups.hlsl
#define ROOT "RootConstants(num32BitConstants = 3, b0), SRV(t0), UAV(u0), UAV(u1), UAV(u2), UAV(u3), UAV(u4)"
// Rays of a group, and bytes of a material in the engine's table.
static const uint RAYS = 32, MATERIAL = 116;

cbuffer Words : register(b0) {
    uint materials; // Places in the tables of counts and starts. The last two are no materials: they stand for the last two programs.
    uint programs;
    uint piece;     // The most groups in a row.
}
ByteAddressBuffer table : register(t0);
RWByteAddressBuffer groups : register(u0); // For each program 32 bytes: groups in a row, rows, 1.
RWByteAddressBuffer counts : register(u1); // For each place: how many rays,
RWByteAddressBuffer starts : register(u2); // and where its first one is.
RWByteAddressBuffer rows : register(u3);   // For each program: the places its rows stand for, 16 bits each.
// Ours: how many places are free, how many are needed, how many are given away; the free places, and the counts as they were.
RWByteAddressBuffer ours : register(u4);

uint free_at(uint n) { return 16 + 4 * n; }
uint count_at(uint n) { return 16 + 4 * (materials + n); }
// How many pieces there are behind the first.
uint pieces(uint n) { return n == 0 ? 0 : ((n + RAYS - 1) / RAYS - 1) / piece; }

[RootSignature(ROOT)]
[numthreads(1, 1, 1)]
void clear() {
    ours.Store4(0, uint4(0, 0, 0, 0));
}

// A place is free if it has no rays now and had none when the starts were summed up (they are, in runs of 64 places).
[RootSignature(ROOT)]
[numthreads(64, 1, 1)]
void spare(uint i : SV_DispatchThreadID) {
    if (i < programs)
        groups.Store(32 * i, 0);
    bool free = false;
    uint needed = 0;
    if (i < materials) {
        uint n = counts.Load(4 * i);
        ours.Store(count_at(i), n);
        needed = pieces(n);
        free = n == 0 && i + 2 < materials && (i & 63) != 63 && starts.Load(4 * i) == starts.Load(4 * i + 4);
    }
    uint all = WaveActiveCountBits(free), before = WavePrefixCountBits(free), at = 0;
    needed = WaveActiveSum(needed);
    if (WaveIsFirstLane()) {
        ours.InterlockedAdd(0, all, at);
        ours.InterlockedAdd(4, needed);
    }
    at = WaveReadLaneFirst(at) + before;
    if (free)
        ours.Store(free_at(at), i);
}

void put(uint n, uint place) {
    uint at = 4 * (n >> 1), shift = 16 * (n & 1);
    rows.InterlockedAnd(at, ~(0xffffu << shift));
    rows.InterlockedOr(at, place << shift);
}

[RootSignature(ROOT)]
[numthreads(64, 1, 1)]
void cut(uint i : SV_DispatchThreadID) {
    uint n = i < materials ? ours.Load(count_at(i)) : 0;
    if (n == 0)
        return;
    uint program = i + 2 >= materials ? programs - (materials - i) : table.Load(MATERIAL * i) >> 22;
    if (program >= programs)
        return;
    uint across = (n + RAYS - 1) / RAYS, more = pieces(n);
    uint2 there = ours.Load2(0);
    // (All or none: a single long row left makes all rows of its program long, and there would be more of them.)
    if (more != 0 && there.y <= there.x) {
        uint at, row;
        ours.InterlockedAdd(8, more, at);
        groups.InterlockedAdd(32 * program + 4, more, row);
        uint first = starts.Load(4 * i);
        for (uint k = 0; k < more; k++) {
            uint place = ours.Load(free_at(at + k)), skip = (k + 1) * piece * RAYS;
            counts.Store(4 * place, min(n - skip, piece * RAYS));
            starts.Store(4 * place, first + skip);
            put(program * materials + row + k, place);
        }
        counts.Store(4 * i, piece * RAYS);
        across = piece;
    }
    groups.InterlockedMax(32 * program, across);
}
