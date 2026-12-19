// 488b12f581b37bfc. Reproject a 3x3 material mask and test history depth.
// One 8x8 tile per group. Both waves share the same one-pixel border.
// The two low bits of user dword 6 hold the bias of t128 in dwords.
// Wave 9 DXIL -> cs_6_6 -O3: 639 -> 280 instructions, 4 -> 1 barriers,
// 21 -> 10 static loads, peak live SSA 32 -> 23 (23 -> 18 excluding handles).
// Both UAVs matched bitwise over 128 mocked groups in each FMad mode.
cbuffer UserData : register(b0) { uint4 ud[2]; };
cbuffer Parameters : register(b128, space1)
{
    float4 viewport;
    float4 rejection;
    float4 reserved[4094];
};
ByteAddressBuffer projection : register(t128, space1);
Texture2D<float4> depth : register(t0, space2);
Texture2D<uint4> material : register(t1, space2);
Texture2D<uint4> previousMask : register(t2, space2);
Texture2D<float4> previousDepth : register(t3, space2);
Texture2D<float4> motion : register(t4, space2);
RWTexture2D<float4> maskTarget : register(u0, space2);
RWTexture2D<float4> rejectionTarget : register(u1, space2);

groupshared float tileDepth[100];
groupshared uint tileMask[100];
static const float farthest = asfloat(0xff7fffff);

float legacyMul(float a, float b)
{
    return (a == 0.0f || b == 0.0f) ? 0.0f : a * b;
}

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex)
{
    uint2 origin = group.xy * 8;
    // Cull invalid depths once at load time. The mask includes the border
    // even when it lies outside the viewport (texture loads return zero).
    [loop]
    for (uint i = lane; i < 100; i += 64)
    {
        int2 p = origin + uint2(i % 10, i / 10) - 1;
        uint bits = material.Load(int3(p, 0)).y;
        tileMask[i] = (bits & 3) == 1 ? 1 : ((bits & 7) == 2 ? 4 : 8);
        bool valid = all(p >= 0) && !any(viewport.xy <= float2(p));
        tileDepth[i] = valid ? depth.Load(int3(p, 0)).x : farthest;
    }
    GroupMemoryBarrierWithGroupSync();

    uint2 local = uint2(lane & 7, lane >> 3);
    uint2 pixel = origin + local;
    uint base = local.y * 10 + local.x;
    uint mask = 0;
    float nearest = farthest;
    uint winner = 0;
    // Column first, strict comparison. On equal depths the first tap wins.
    [unroll]
    for (uint tap = 0; tap < 9; ++tap)
    {
        uint index = base + tap / 3 + 10 * (tap % 3);
        mask |= tileMask[index];
        float z = tileDepth[index];
        winner = z > nearest ? tap : winner;
        nearest = max(z, nearest);
    }

    uint2 source = nearest > farthest ? pixel + uint2(winner / 3, winner % 3) - 1 : 0;
    float2 delta = motion.Load(int3(source, 0)).xy;
    delta *= any(abs(delta) > 0.01f) ? 1.0f : 0.0f;
    float2 uv = mad(viewport.zw, delta, viewport.zw * (float2(pixel) + 0.5f));
    float2 history = mad(uv, viewport.xy, -0.5f);
    int2 start = int2(floor(history));
    float2 f = frac(history);
    f = select(f >= 1.0f, asfloat(0x3f7fffff), f);

    uint bias = (ud[1].z & 3) * 4;
    float2 proj = asfloat(projection.Load2(8 + bias));
    float offset = proj.y + 1.0f;
    precise float current = legacyMul(proj.x, rcp(offset - nearest));

    // Keep the loop to stop DXC from reassociating the sum of four weights.
    // Row first for bilinear accumulation. A disjoint mask rejects the tap
    // without reading depth. Keep the reciprocal normalization at the end.
    float rejected = 0.0f;
    float total = 0.0f;
    [loop]
    for (uint j = 0; j < 4; ++j)
    {
        uint2 corner = uint2(j & 1, j >> 1);
        int2 p = start + int2(corner);
        bool reject = true;
        [branch]
        if ((previousMask.Load(int3(p, 0)).x & mask) != 0)
        {
            float z = previousDepth.Load(int3(p, 0)).x;
            float inverse = rcp(offset - z);
            float difference = saturate(mad(-proj.x, inverse, current));
            reject = rejection.y < difference;
        }
        float2 w = select(corner != 0, f, 1.0f - f);
        float weight = legacyMul(w.y, w.x);
        if (j == 0)
        {
            rejected = reject ? weight : 0.0f;
            total = weight;
        }
        else
        {
            rejected = mad(float(reject), weight, rejected);
            total = weight + total;
        }
    }
    maskTarget[pixel] = asfloat(mask).xxxx;
    rejectionTarget[pixel] = legacyMul(rejected, rcp(total)).xxxx;
}
