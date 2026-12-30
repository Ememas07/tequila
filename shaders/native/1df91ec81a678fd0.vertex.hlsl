// 1df91ec81a678fd0, vertex. A strand of hair as a ribbon that faces the camera, and how much of the ribbon the strand covers.
// BINDS: 3a21e1a23c312a4a
// Build: dxc -T vs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 1df91ec81a678fd0.vertex.dxil shaders/native/1df91ec81a678fd0.vertex.hlsl
//
// The game draws no strand narrower than two pixels of its picture and has the pixel program thin it out by a pattern of dots, for its own
// upscaler. DLSS makes soft hair with small waves of that. `strandPart` says how wide a strand is to be at least, as a part of those two
// pixels: nought is the game's own way. As much of a strand is there as before; one that covers more than the least stays as wide as that.
// The way and its numbers are LarpSandwich Native's (MochaMishu, GPL-3.0-or-later), after Darner 9b25fa7a (TrustNo1, GPL-3.0-or-later).

cbuffer User : register(b0) { uint4 userData[5]; }
cbuffer Root : register(b128, space1) { float4 rootData[4096]; }
ByteAddressBuffer strandSets : register(t0, space2);
ByteAddressBuffer strandPoints : register(t1, space2);
ByteAddressBuffer instances : register(t2, space2);
ByteAddressBuffer viewData : register(t3, space2);
Texture2D<float4> thickness : register(t4, space2);

static const uint SET_BYTES = 336u;
static const uint INSTANCE_BYTES = 176u;
static const uint POINT_BYTES = 16u;
static const float TINY = asfloat(0x34000000u);

struct Output
{
    noperspective float4 position : SV_Position;
    nointerpolation uint segment : TEXCOORD0;
    float share : TEXCOORD6;
};

uint inside(uint place, uint shift) { return min(place, 0x7FFFFFC0u - shift) + shift; }
float dot3(float3 a, float3 b) { return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y)); }
float scale(float x, float k) { return x == 0.0f ? 0.0f : x * k; }

Output main(uint vertex : SV_VertexID, uint strand : SV_InstanceID)
{
    const uint zero = userData[3].w;
    const uint level = userData[2 + zero].z;
    const float thinning = asfloat(userData[2 + zero].w);
    const uint2 drawn = userData[3 + zero].xy;
    const uint shifts = userData[4 + zero].x;
    const float strandPart = asfloat(userData[2 + zero].x);
    const uint setShift = (shifts >> 28) & 12u;
    const uint pointShift = (shifts >> 26) & 12u;
    const uint instanceShift = (shifts >> 24) & 12u;
    const uint viewShift = (shifts >> 22) & 12u;
    const uint set = drawn.y * SET_BYTES;
    #define SET(at) strandSets.Load(inside(set + (at), setShift))
    #define POINT(at) inside(at, pointShift)

    // The strand's points.
    const uint counts = SET(84u);
    const uint perStrand = level != 0u ? counts >> 24 : (counts >> 16) & 255u;
    const uint first = (level != 0u ? SET(124u) + SET(128u) * (level - 1u) : SET(108u)) + strand * POINT_BYTES * perStrand;
    const int last = int(perStrand) - 1;
    const int at = min(max(last, 0), int(vertex >> 1));
    const int before = max(0, at - 1);
    const int after = min(max(last, 0), at + 1);
    const uint4 here = strandPoints.Load4(POINT(uint(at) * POINT_BYTES + first));
    const uint3 back = strandPoints.Load3(POINT(uint(before) * POINT_BYTES + first));
    const uint3 ahead = strandPoints.Load3(POINT(uint(after) * POINT_BYTES + first));
    const uint instance = strandPoints.Load(POINT(first + 12u));

    // From the box of the set to metres, and the way the strand goes.
    const uint3 box = uint3(SET(96u), SET(100u), SET(104u));
    const float3 size = f16tof32(box >> 16);
    const float3 origin = f16tof32(box);
    const float UNIT = asfloat(0x37800080u);
    const float3 along = mad(UNIT * float3(ahead & 0xFFFFu), size, mad(-(UNIT * float3(back & 0xFFFFu)), size, -origin) + origin);
    const float3 place = mad(UNIT * float3(here.xyz & 0xFFFFu), size, origin);
    const float perLength = rsqrt(max(TINY, dot3(along, along)));
    const float3 way = float3(scale(along.x, perLength), scale(along.y, perLength), scale(along.z, perLength));
    const float length = last == 0 ? 0.0f : f16tof32(strandPoints.Load(POINT(uint(last) * POINT_BYTES + first + 12u)));

    // Into the world.
    const uint placed = SET(88u) * INSTANCE_BYTES;
    const float4 rowX = asfloat(instances.Load4(inside(placed + 48u, instanceShift)));
    const float4 rowY = asfloat(instances.Load4(inside(placed + 64u, instanceShift)));
    const float4 rowZ = asfloat(instances.Load4(inside(placed + 80u, instanceShift)));
    const float grown = asfloat(instances.Load(inside(placed + 156u, instanceShift)));
    const float3 world = float3(mad(rowX.x, place.x, mad(rowX.y, place.y, mad(rowX.z, place.z, rowX.w))),
                                mad(rowY.x, place.x, mad(rowY.y, place.y, mad(rowY.z, place.z, rowY.w))),
                                mad(rowZ.x, place.x, mad(rowZ.y, place.y, mad(rowZ.z, place.z, rowZ.w))));
    const float3 turned = float3(mad(rowX.x, way.x, mad(rowX.y, way.y, rowX.z * way.z)),
                                 mad(rowY.x, way.x, mad(rowY.y, way.y, rowY.z * way.z)),
                                 mad(rowZ.x, way.x, mad(rowZ.y, way.y, rowZ.z * way.z)));

    // How thick the strand is here: 16 steps from its root to its end, out of a picture of all kinds.
    const uint kinds = SET(92u);
    const float whole = (SET(80u) & 1u) == 1u ? 1.0f / max(1e-4f, length) : f16tof32(kinds >> 16);
    const float gone = saturate(scale(at != 0 ? f16tof32(here.w) : 0.0f, whole));
    const uint step = min(14u, uint(15.0f * gone));
    const uint column = 48u & (instance << 4);
    const uint row = SET(132u) & 0xFFFFu;
    const float thin = thickness.Load(int3(step | column, row, 0)).x;
    const float thick = thickness.Load(int3((1u | column) + step, row, 0)).x;
    const float strandWidth = grown * mad(thick - thin, saturate(mad(15.0f, gone, -float(step))), thin);
    const float own = scale(strandWidth, 1.0f / max(0.01f, f16tof32(kinds) * thinning));

    // Two pixels there, a centimetre at most.
    const float least = min(0.01f, max(1e-6f, 0.00390625f * f16tof32(drawn.x >> 16) * sqrt(dot3(world, world))));
    const float perHalf = 1.0f / asfloat(viewData.Load(72u + viewShift));
    const float more = mad(asfloat(0x4034B4B5u) * perHalf, float((SET(140u) >> 8) & 255u), 1.0f);
    const float gameWidth = max(own, least);
    const float gameShare = saturate(more * saturate(own * (1.0f / least)));
    float width = gameWidth;
    float share = gameShare;
    if (strandPart > 0.0f && strandPart < 1.0f)
    {
        const float covers = gameWidth * gameShare;
        width = max(least * strandPart, covers);
        share = saturate(covers / width);
    }

    // Across the strand and across the view.
    const float3 view = rootData[10 + zero].xyz;
    const float3 across = float3(mad(turned.z, view.y, -(view.z * turned.y)),
                                 mad(turned.x, view.z, -(view.x * turned.z)),
                                 mad(turned.y, view.x, -(view.y * turned.x)));
    const float perAcross = rsqrt(max(TINY, dot3(across, across)));
    const float side = (vertex & 1u) == 1u ? -0.5f : 0.5f;
    const float3 corner = mad(across * side * width, perAcross, world);
    const float4 clipped = mad(rootData[24 + zero], corner.z, mad(rootData[23 + zero], corner.y, rootData[22 + zero] * corner.x)) + rootData[25 + zero];

    Output o;
    o.position = length > 1e-4f ? clipped : float4(-4.0f, -4.0f, 0.0f, 1.0f);
    const int id = max(0, min(int(SET(268u) + SET(260u)) - 1, int(strand)));
    const int segments = max(last, 1);
    const int segment = max(0, min(segments - 1, int(vertex >> 1)));
    o.segment = ((uint(id * segments) + uint(segment)) & 0x7FFFFFu) | (uint(id) << 23);
    o.share = share;
    return o;
}
