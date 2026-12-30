// 3c0e984537499224, pixel. Puts the upscaled picture back where there is hair, blurred for the dots hair is thinned out by.
#ifndef QUAD_MASK
// BINDS: 2ba646501f60645c
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 3c0e984537499224.pixel.dxil shaders/native/3c0e984537499224.pixel.hlsl
#else
// BINDS: 30bc91973ca17c53
// Build: dxc -T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -D QUAD_MASK=1 -Fo 3c0e984537499224.quad-mask-pixel.dxil shaders/native/3c0e984537499224.pixel.hlsl
#endif
//
// Where strands are drawn narrower than the game's (`strandPart`, see 1df91ec81a678fd0.vertex.hlsl; nought is the game's own way) there are no
// such dots close by. Hair is then blurred by how large it is drawn: not at all down to SHARP pixels to a metre, from there on wider down to
// SMALL. The numbers are LarpSandwich Native's (MochaMishu, GPL-3.0-or-later), after Darner 9b25fa7a (TrustNo1, GPL-3.0-or-later).

cbuffer User : register(b0) { uint4 userData[4]; }
ByteAddressBuffer viewData : register(t128, space1);
Texture2D<float4> picture : register(t0, space2);
Texture2D<uint4> kinds : register(t1, space2);
Texture2D<float4> hairTiles : register(t2, space2);
Texture2D<float4> depths : register(t3, space2);

static const uint HAIR = 5u;
static const float SHARP = 420.0f;
static const float SMALL = 240.0f;
static const float WIDEST = 0.5f;
static const float TO_EXP2 = asfloat(0x3FB8AA3Bu);

float dot2(float x, float y) { return mad(y, y, x * x); }

float3 main(noperspective float4 position : SV_Position) : SV_Target
{
#ifdef QUAD_MASK
    const uint zero = userData[3].z;
    const uint lane = (uint(position.x) & 1u) | ((uint(position.y) & 1u) << 1);
    if (((userData[3 + zero].y >> lane) & 1u) == 0u) discard;
    const uint shifts = userData[3 + zero].w;
#else
    const uint zero = userData[3].y;
    const uint shifts = userData[3 + zero].z;
#endif
    const float strandPart = asfloat(userData[2 + zero].x);
    const float2 spreads = asfloat(userData[2 + zero].yz); // Far off and close by.
    const uint2 sizes = uint2(userData[2 + zero].w, userData[3 + zero].x);
    const int2 whole = int2(sizes.x & 0xFFFFu, sizes.x >> 16);
    const int2 drawn = int2(sizes.y & 0xFFFFu, sizes.y >> 16);
    const float2 ratio = float2(drawn) * (1.0f / float2(whole));

    const int2 pixel = int2(position.xy);
    const float3 sharp = picture.Load(int3(pixel, 0)).xyz;
    const int2 low = int2(mad(float2(pixel), ratio, 0.5f));
    if (hairTiles.Load(int3(low / 16, 0)).x < 0.5f) return sharp;

    // The nearest hair of the nine drawn pixels around.
    int nearest = 0xFFFF;
    int2 found = 0;
    [unroll] for (int y = -1; y <= 1; ++y)
    {
        [unroll] for (int x = -1; x <= 1; ++x)
        {
            const int steps = abs(x) + abs(y);
            if (steps < nearest)
            {
                const int2 at = max(0, min(drawn - 1, low + int2(x, y)));
                if ((kinds.Load(int3(at, 0)).y & 7u) == HAIR)
                {
                    nearest = steps;
                    found = at;
                }
            }
        }
    }
    if (nearest == 0xFFFF) return sharp;

    // How many metres the camera sees there from its middle up.
    const float3 lens = asfloat(viewData.Load3(4u + ((shifts & 3u) << 2)));
    const float far = abs(lens.y);
    float metres = 0.0f;
    if (far != 0.0f) metres = far * abs(1.0f / (lens.z + 1.0f - depths.Load(int3(found, 0)).x));
    metres = abs(lens.x) * metres;

    const float close = saturate(2e-4f * float(drawn.y) * (1.0f / max(1e-6f, metres)));
    const float spread = mad(close, spreads.y - spreads.x, spreads.x);
    float squared = spread * spread;
    bool blurred = true;
    if (strandPart > 0.0f && strandPart < 1.0f)
    {
        const float perMetre = float(drawn.y) * 0.5f * (1.0f / max(0.001f, metres));
        const float way = saturate((SHARP - perMetre) * (1.0f / (SHARP - SMALL)));
        const float wide = way * way * mad(way, -2.0f, 3.0f) * WIDEST;
        squared = wide * wide;
        blurred = way > 0.0f;
    }
    const float per = 1.0f / max(1e-6f, squared);
    const float share = exp2(-0.72134751f * per * float(max(0, nearest - 2)));
    if (!blurred || !(share >= 1e-6f)) return sharp;

    // A bell over 25 pixels.
    float3 sum = sharp;
    float weights = 1.0f;
    [unroll] for (int v = -2; v <= 2; ++v)
    {
        [unroll] for (int u = -2; u <= 2; ++u)
        {
            if (u != 0 || v != 0)
            {
                const float weight = exp2(TO_EXP2 * dot2(float(u) * ratio.x, float(v) * ratio.y) * (-0.5f * per));
                const int2 at = max(0, min(whole - 1, pixel + int2(u, v)));
                sum = mad(picture.Load(int3(at, 0)).xyz, weight, sum);
                weights += weight;
            }
        }
    }
    return mad(mad(sum, 1.0f / weights, -sharp), share, sharp);
}
