// df11dcd012cd7382, CS_TAA2_Resolve. One 8x8 tile per two Wave32s.
// Overlaps 25 Wave-1 depth GatherRed quads with colour pass 1 (filling
// the idle pass-2 lanes and cutting depth fetches 100 -> 25 per tile),
// packs colour tile data as float4 for contiguous vectorisable LDS loads,
// folds the CIE LCH H-K angle via an exact half-angle sqrt reduction,
// pipelines history fetches ahead of neighbourhood moments, collapses
// variance clipping and history normalization to one reciprocal each,
// and emits primary UAV stores before auxiliary mask filtering.

cbuffer UserData : register(b0, space0) { uint4 ud[2]; };
cbuffer Resolve : register(b128, space1) { float4 params[12]; };
cbuffer Camera : register(b129, space1) { float4 transform[30]; };

ByteAddressBuffer exposure : register(t128, space1);
ByteAddressBuffer cameraRay : register(t129, space1);
ByteAddressBuffer historyExposure : register(t130, space1);

Texture2D<float4> depthTex       : register(t0, space2);
Texture2D<float4> colourTex      : register(t1, space2);
Texture2D<float4> currentMask2   : register(t2, space2);
Texture2D<float4> currentMask4   : register(t3, space2);
Texture2D<float4> historyTex     : register(t4, space2);
Texture2D<uint4>  maskFlags      : register(t5, space2);
Texture2D<float4> motionTex      : register(t6, space2);
Texture2D<uint4>  materialFlags  : register(t7, space2);
Texture2D<uint4>  packedMask4    : register(t8, space2);
Texture2D<float4> flickerHistory : register(t9, space2);
Texture2D<float4> reactiveTex    : register(t10, space2);
Texture2D<uint4>  packedMask2    : register(t11, space2);
Texture2D<float4> toneTex        : register(t12, space2);
Texture2D<float4> edgeTex        : register(t13, space2);
Texture2D<float4> confidenceTex  : register(t14, space2);

RWTexture2D<float4> mask4Out   : register(u0, space2);
RWTexture2D<float4> mask2Out   : register(u1, space2);
RWTexture2D<float4> historyOut : register(u2, space2);
RWTexture2D<float4> flickerOut : register(u3, space2);
RWTexture2D<float4> packedOut  : register(u4, space2);
RWTexture2D<float4> colourOut  : register(u5, space2);

SamplerState s0 : register(s0, space0);
SamplerState s1 : register(s1, space0);

groupshared float  tileDepth[100];
groupshared float4 tileColour[100];
groupshared float  tileLight[100];
// One flicker vote per host wave: bit 0 slow, bit 1 non-sky.
groupshared uint   waveVotes[2];

static const float LIMIT = asfloat(0x7f7fffffu);
static const float NINTH = asfloat(0x3de38e39u);
static const float2 REFERENCE_SIZE = float2(2560.0f, 1440.0f);

static float4 sourceSize;
static float4 outputSize;
static uint biases;

uint srv_bias(uint i)
{
    return ((biases >> (2u * i)) & 3u) << 2u;
}

// v_mul_legacy with a reciprocal. Guards 0 * infinity explicitly.
float legacy(float x, float inv)
{
    precise float product = x * inv;
    return x == 0.0f ? 0.0f : product;
}

// v_med3_f32, preserving original ordering for NaNs and crossed bounds.
float3 median3(float3 a, float3 b, float3 c)
{
    return max(min(a, b), min(max(a, b), c));
}

float4 median3(float4 a, float4 b, float4 c)
{
    return max(min(a, b), min(max(a, b), c));
}

float magnitude(float2 v)
{
    return sqrt(mad(v.x, v.x, v.y * v.y));
}

float lab_curve(float normalized)
{
    float exponent = asfloat(0x3eaaaaabu) * log2(abs(normalized));
    return select(normalized > asfloat(0x3c1118c2u), exp2(exponent),
                  mad(asfloat(0x40f92f1bu), normalized, asfloat(0x3e0d3dcbu)));
}

// Exact half-angle reduction of the console CIE LCH H-K lightness:
// (deg - 90) / 720 * 2*pi == (ang - pi/2) / 2, so
// C * |sin((ang - pi/2) / 2)| == sqrt(0.5 * C * (C - b)).
// Xn (1.0521885), Zn (0.9184423), and 1/500 are pre-folded into the matrix
// and H-K weights so all three Lab curves share slope 7.787 (0x40f92f1b).
float compute_lch_luma(float3 rgb, float tone)
{
    float3 c = rgb * tone;
    float Xn = mad(asfloat(0x3e426928u), c.b, mad(asfloat(0x3ec0a233u), c.g, asfloat(0x3ede32dfu) * c.r));
    float Y  = mad(asfloat(0x3d93d07du), c.b, mad(asfloat(0x3f371437u), c.g, asfloat(0x3e59c6edu) * c.r));
    float Zn = mad(asfloat(0x3f5f6fcau), c.b, mad(asfloat(0x3de03252u), c.g, asfloat(0x3c917748u) * c.r));
    float fX = lab_curve(Xn);
    float fY = lab_curve(Y);
    float fZ = lab_curve(Zn);
    float a = fX - fY;
    float b = 0.4f * (fY - fZ);
    float C = sqrt(mad(b, b, a * a));
    float hs = sqrt(max(0.0f, C * (C - b)));
    float hkScale = max(0.0f, 1.0f - fY);
    return mad(hkScale, mad(C, asfloat(0x3f9dc290u), hs * asfloat(0x3f983cbdu)), mad(fY, 1.16f, -0.16f));
}

float3 rgb_to_ycocg(float3 c)
{
    float qRB = 0.25f * (c.r + c.b);
    float halfG = 0.5f * c.g;
    return float3(halfG + qRB, 0.5f * (c.r - c.b), halfG - qRB);
}

void preload(uint tid, uint2 lane, int2 origin, float gain, float tone, bool useLight)
{
    // Assign the 5x5 = 25 depth GatherRed quads to Wave-1 lanes 36..60 (idle
    // during colour pass 2) and issue them before pass 1 to hide latency.
    bool isGather = (tid >= 36u) & (tid < 61u);
    float4 dg = 0.0f;
    uint gy = 0u, gx = 0u;
    if (isGather)
    {
        uint q = tid - 36u;
        gy = (q * 13u) >> 6u;
        gx = q - gy * 5u;
        int2 baseCoord = origin + int2(int(gx * 2u), int(gy * 2u));
        dg = depthTex.GatherRed(s0, float2(baseCoord) * sourceSize.zw);
    }

    uint2 xy = lane + 1u;
    bool halo = false;
    [loop]
    do
    {
        int3 p = int3(origin - 1 + int2(xy), 0);
        uint slot = xy.x + 10u * xy.y;
        float4 c = max(0.0f, gain * colourTex.Load(p));
        float3 yc = rgb_to_ycocg(c.rgb);
        float invTone = 1.0f / mad(yc.x, tone, 1.0f);
        tileColour[slot] = float4(yc * invTone, c.a);
        [branch]
        if (useLight)
            tileLight[slot] = compute_lch_luma(c.rgb, tone);

        if (halo) break;
        halo = true;
        // Threads 0..15 cover top and bottom rows; 16..35 cover side columns.
        xy = select(tid < 16u, uint2(lane.x + 1u, lane.y * 9u),
                    uint2((tid & 1u) * 9u, (tid - 16u) >> 1u));
    } while (tid < 36u);

    if (isGather)
    {
        int2 size = int2(sourceSize.xy);
        // Zero-mask out-of-bounds texels on border tiles to match Load returning 0.
        bool border = (origin.x <= 0) | (origin.y <= 0) | (origin.x + 8 >= size.x) | (origin.y + 8 >= size.y);
        if (border)
        {
            int2 p0 = origin + int2(int(gx * 2u), int(gy * 2u)) - 1;
            bool x0 = (p0.x >= 0) & (p0.x < size.x);
            bool x1 = ((p0.x + 1) >= 0) & ((p0.x + 1) < size.x);
            bool y0 = (p0.y >= 0) & (p0.y < size.y);
            bool y1 = ((p0.y + 1) >= 0) & ((p0.y + 1) < size.y);
            dg = float4((x0 & y1) ? dg.x : 0.0f, (x1 & y1) ? dg.y : 0.0f,
                        (x1 & y0) ? dg.z : 0.0f, (x0 & y0) ? dg.w : 0.0f);
        }
        uint s = gx * 2u + gy * 20u;
        tileDepth[s]       = dg.w;
        tileDepth[s + 1u]  = dg.z;
        tileDepth[s + 10u] = dg.x;
        tileDepth[s + 11u] = dg.y;
    }
}

uint neighbour(uint i)
{
    return i / 3u + (i % 3u) * 10u;
}

int2 dilate(uint start, int2 src, float centre, out float best)
{
    // Strict greater keeps the first sample on ties (x outer, y inner).
    best = -LIMIT;
    uint winner = 12u;
    [unroll]
    for (uint x = 0; x < 3u; ++x)
    {
        [unroll]
        for (uint y = 0; y < 3u; ++y)
        {
            float d = (x == 1u && y == 1u) ? centre : tileDepth[start + x + 10u * y];
            winner = select(d > best, 4u * x + y, winner);
            best = max(d, best);
        }
    }
    int2 p = src + int2(winner >> 2u, winner & 3u) - 1;
    int2 end = int2(sourceSize.xy - 1.0f);
    return select(winner == 12u, int2(0, 0), clamp(p, min(int2(0, 0), end), max(int2(0, 0), end)));
}

float2 motion(int2 p)
{
    float2 v = motionTex.Load(int3(p, 0)).xy;
    return ((abs(v.x) > 0.01f) | (abs(v.y) > 0.01f)) ? v : float2(0.0f, 0.0f);
}

float4 neighbourhood(uint start, out float3 mean, out float3 sigma)
{
    float4 first = tileColour[start];
    float3 low = min(LIMIT, first.xyz);
    float3 high = max(-LIMIT, first.xyz);
    float3 sum = first.xyz;
    float3 square = sum * sum;
    float w0 = params[6].w;
    float4 filtered = w0 * first;
    [loop]
    for (uint row = 7u; row < 9u; ++row)
    {
        float4 weights = params[row];
        [unroll]
        for (uint j = 0; j < 4u; ++j)
        {
            uint offset = row == 7u ? neighbour(1u + j) : neighbour(5u + j);
            float4 c = tileColour[start + offset];
            low = min(low, c.xyz);
            high = max(high, c.xyz);
            sum += c.xyz;
            square = mad(c.xyz, c.xyz, square);
            filtered = mad(weights[j], c, filtered);
        }
    }
    mean = NINTH * sum;
    sigma = sqrt(abs(mad(NINTH, square, -(mean * mean))));
    float4 w7 = params[7];
    float4 w8 = params[8];
    float total = w0 + (w7.x + w7.y + w7.z + w7.w) + (w8.x + w8.y + w8.z + w8.w);
    filtered *= 1.0f / max(1.0f, total);
    return float4(median3(filtered.xyz, low, high), filtered.a);
}

// Five bilinear Catmull-Rom taps with simplified exact weights:
// w12 = 1 - 0.5*t, norm = 1 - (0.5*t.x)*(0.5*t.y), offset = w2 / w12.
// Batch-inverts w12.x, w12.y, and norm via one reciprocal and reuses outputSize.zw.
float4 history_raw(float2 uv, out float invNorm)
{
    float2 p = mad(outputSize.xy, uv, -0.5f);
    float2 base = floor(p);
    float2 f = p - base;
    float2 halfT = -0.5f * f * (1.0f - f);
    float2 w12 = 1.0f - halfT;
    float wc = w12.x * w12.y;
    float norm = mad(-halfT.x, halfT.y, 1.0f);
    float invAll = 1.0f / (wc * norm);
    invNorm = invAll * wc;
    float2 invW12 = float2(w12.y, w12.x) * (invAll * norm);
    float2 inv = outputSize.zw;
    float2 mid = mad(f * mad(f, mad(-1.5f, f, 2.0f), 0.5f), invW12, base + 0.5f) * inv;
    float2 lo = (base - 0.5f) * inv;
    float2 hi = (base + 2.5f) * inv;
    float2 w0 = (1.0f - f) * halfT;
    float2 w3 = f * halfT;

    float4 c = historyTex.SampleLevel(s0, float2(mid.x, lo.y), 0) * (w12.x * w0.y);
    c = mad(historyTex.SampleLevel(s0, float2(lo.x, mid.y), 0), w12.y * w0.x, c);
    c = mad(historyTex.SampleLevel(s0, mid, 0), wc, c);
    c = mad(historyTex.SampleLevel(s0, float2(hi.x, mid.y), 0), w12.y * w3.x, c);
    c = mad(historyTex.SampleLevel(s0, float2(mid.x, hi.y), 0), w12.x * w3.y, c);
    return max(0.0f, c);
}

float2 project(float3 v, uint row)
{
    float3 clip = transform[row].xyw * v.x;
    clip = mad(transform[row + 1u].xyw, v.y, clip);
    clip = mad(transform[row + 2u].xyw, v.z, clip);
    clip = transform[row + 3u].xyw + clip;
    float invZ = 1.0f / clip.z;
    return float2(legacy(clip.x, invZ), legacy(clip.y, invZ));
}

float reprojection(float2 uv, float2 prev, float depth, float3 camOff,
                   out float linearDepth, out float2 deltaUV)
{
    uint offset = srv_bias(1u);
    float4 a = asfloat(cameraRay.Load4(offset + 8u));
    float4 b = asfloat(cameraRay.Load4(offset + 24u));
    float3 c = asfloat(cameraRay.Load3(offset + 40u));
    linearDepth = legacy(a.x, 1.0f / ((a.y + 1.0f) - depth));
    float2 ndc = mad(uv, float2(2.0f, -2.0f), float2(-1.0f, 1.0f));
    float3 ray = mad(float3(a.z, b.y, c.x), ndc.x,
                     mad(float3(a.w, b.z, c.y), ndc.y, float3(b.x, b.w, c.z)));
    float3 world = ray * linearDepth;
    float2 old = project(world, 26u);
    float2 here = project(world + camOff, 22u);
    deltaUV = mad(float2(-0.5f, 0.5f), here, uv - 0.5f);
    return max(1.0e-6f, magnitude(REFERENCE_SIZE * (prev - mad(old, float2(0.5f, -0.5f), 0.5f))));
}

float clip_width(float2 uv, int2 src, float3 reactive, bool active, float speed,
                 float reproj, float2 deltaUV, float linearDepth, out float edge)
{
    uint flags = materialFlags.Load(int3(src, 0)).y;
    float invDiv = (flags & 23u) == 16u ? 10.0f : 0.2f;
    float amount = saturate(max(reproj * invDiv, magnitude(float2(128.0f, 72.0f) * deltaUV)));
    float start = select(active, 1.0f, (asuint(params[5].w) & 4u) ? 2.5f : 2.0f);
    float width = mad(amount, (active ? 0.5f : 1.0f) - start, start);

    float4 g = edgeTex.GatherRed(s0, uv);
    edge = saturate(10.0f * max(max(max(g.x, g.y), g.z), g.w));
    width = mad(edge, 0.5f - width, width);
    width = mad(min(params[11].x, width) - width, reactive.y, width);
    if (active)
        width = mad(0.25f - width, saturate(magnitude(sourceSize.xy * deltaUV)), width);
    float fade = saturate(mad(asfloat(0xbd888889u), linearDepth, 1.0f));
    return mad(saturate(0.01f * speed) * (0.25f - width), fade, width);
}

float flicker_edge(uint start, out float edge)
{
    float samples[9];
    float first = tileLight[start];
    samples[0] = first;
    float low = min(LIMIT, first), high = max(-LIMIT, first);
    float sum = first, square = first * first;
    [unroll]
    for (uint i = 1u; i < 9u; ++i)
    {
        float l = tileLight[start + neighbour(i)];
        samples[i] = l;
        low = min(low, l);
        high = max(high, l);
        sum += l;
        square = mad(l, l, square);
    }

    // Compare |s - c| > 0.75 * (high - low) directly to avoid 1 / (high - low)
    // and 8 multiplies; zero-range and NaN results match identically.
    float thresh = 0.75f * (high - low);
    uint mask = 16u;
    [unroll]
    for (uint i = 0u; i < 8u; ++i)
    {
        uint k = i + uint(i >= 4u);
        mask |= select(abs(samples[k] - samples[4]) > thresh, 0u, 1u << k);
    }
    uint pairs = mask & (mask >> 1u);
    uint squares = pairs & (pairs >> 3u) & 0x1bu;
    bool isEdge = (mask != 16u) & (squares == 0u);
    edge = float(isEdge);
    if (!isEdge)
        return 0.0f;
    return saturate(sqrt(abs(mad(-NINTH, sum * sum, square))));
}

float3 flicker_samples(uint start, float2 centreUV, float centreDepth, float centreSpeed,
                       float3 reactive, bool active, float edge, float4 camOff)
{
    bool movingSky = (centreDepth == 0.0f) & any(abs(camOff) > 0.0f);
    bool rejectAll = movingSky | (reactive.x > 0.0f) | (edge > 0.0f)
                   | (centreSpeed >= 1.0f) | (reactive.y >= 0.1f);
    if (rejectAll)
        return float3(0.0f, 0.0f, 0.0f);

    float previous = flickerHistory.SampleLevel(s0, centreUV, 0).x;
    float pattern = 0.0f;
    float current = 0.0f;
    if (!active)
        current = flicker_edge(start, pattern);
    float reject = max(max(0.1f * pattern, saturate(10.0f * reactive.y)), centreSpeed);
    return float3(previous, current, 1.0f - reject);
}

float3 map_history(float3 hRgb, float invNorm, float tone)
{
    float histGain = asfloat(historyExposure.Load(srv_bias(2u))) * invNorm;
    float3 yc = rgb_to_ycocg(hRgb);
    float inv = histGain / mad(yc.x, histGain * tone, 1.0f);
    return yc * inv;
}

float3 blend_history(float3 histMapped, float3 mean, float3 sigma, float3 filtered,
                     bool inBounds, float limitBase, float reprojFade, float width,
                     float conf, float flickerValue)
{
    if (!inBounds)
        return mean;

    float4 bp = params[9];
    float3 extent = mad(bp.z * sigma, width, 1.0e-8f);
    float3 delta = histMapped - mean;
    float3 ad = abs(delta);
    // Single-reciprocal variance clip via cross-multiplication against e.x * e.y * e.z.
    float e01 = extent.x * extent.y;
    float e02 = extent.x * extent.z;
    float e12 = extent.y * extent.z;
    float e012 = e01 * extent.z;
    float num = max(max(ad.x * e12, ad.y * e02), ad.z * e01);
    float invR = select(num > e012, e012 / num, 1.0f);

    bool isFlicker = flickerValue > 0.1f;
    float blend = max(float(asuint(params[6].x)), float(isFlicker));
    float w = bp.w * conf;
    float limit = isFlicker ? (0.98f * w) : limitBase;
    float amount = max(min(w, 0.0f), min(max(w, 0.0f), limit));
    float restore = (blend * conf) * reprojFade;
    float kHist = amount * mad(restore, 1.0f - invR, invR);
    float kCurr = w * (1.0f - amount);
    return mad(kHist, delta, mad(kCurr, filtered - mean, mean));
}

float4 unpack_mask(uint bits, uint format)
{
    if (asint(format) < 0)
        return float4((bits.xxxx >> uint4(0, 4, 8, 12)) & 15u) * asfloat(0x3d888889u);
    return (float(bits & 255u) * asfloat(0x3b808081u)).xxxx;
}

float4 filter_mask4(Texture2D<float4> tex, float2 uv, float4 value, float factor)
{
    float4 centre = tex.SampleLevel(s1, uv, 0);
    if (factor == 0.0f)
        return centre;
    float4 top    = tex.SampleLevel(s1, uv, 0, int2(0, -1));
    float4 left   = tex.SampleLevel(s1, uv, 0, int2(-1, 0));
    float4 right  = tex.SampleLevel(s1, uv, 0, int2(1, 0));
    float4 bottom = tex.SampleLevel(s1, uv, 0, int2(0, 1));
    float4 low  = min(min(min(min(centre, top), left), right), bottom);
    float4 high = max(max(max(max(centre, top), left), right), bottom);
    return mad(factor, median3(value, low, high) - centre, centre);
}

float2 filter_mask2(Texture2D<float4> tex, float2 uv, float2 value, float factor)
{
    float2 centre = tex.SampleLevel(s1, uv, 0).xy;
    if (factor == 0.0f)
        return centre;
    float2 top    = tex.SampleLevel(s1, uv, 0, int2(0, -1)).xy;
    float2 left   = tex.SampleLevel(s1, uv, 0, int2(-1, 0)).xy;
    float2 right  = tex.SampleLevel(s1, uv, 0, int2(1, 0)).xy;
    float2 bottom = tex.SampleLevel(s1, uv, 0, int2(0, 1)).xy;
    float2 low  = min(min(min(min(centre, top), left), right), bottom);
    float2 high = max(max(max(max(centre, top), left), right), bottom);
    float2 med = max(min(value, low), min(max(value, low), high));
    return mad(factor, med - centre, centre);
}

float pack_rgb9e5(float3 rgb)
{
    float3 c = clamp(rgb, 0.0f, 65408.0f);
    float peak = max(max(max(asfloat(0x37800000u), c.r), c.g), c.b);
    uint exponent = (asuint(peak) + 125845504u) & 0x7f800000u;
    uint3 m = asuint(asfloat(exponent) + c);
    // The shifts deliberately retain the carry bits from rounding.
    return asfloat(((exponent << 4) + 0x10000000u) | (m.b << 18) | (m.g << 9) | (m.r & 511u));
}

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint tid : SV_GroupIndex)
{
    uint index = (WaveReadLaneFirst(tid) & 32u) | WaveGetLaneIndex();
    uint wave = index >> 5u;
    uint2 lane = uint2(index & 7u, index >> 3u);
    int2 origin = int2(group.xy << 3u);
    int2 pixel = origin + int2(lane);

    float4 mp = params[10];
    float4 tp = params[11];
    biases = ud[1].z;
    bool useLight = asuint(mp.y) != 0u;
    float toneSample = toneTex.Load(int3(0, 0, 0)).x;
    float tone = mad(tp.y, toneSample, tp.z);
    float2 gains = asfloat(exposure.Load2(srv_bias(0u)));

    outputSize = params[2];
    sourceSize = params[0];
    float2 velScale = REFERENCE_SIZE * sourceSize.zw;
    float2 pos = float2(uint2(pixel)) + 0.5f;
    precise float2 uv = outputSize.zw * pos;
    precise float2 coord = sourceSize.xy * uv;
    int2 src = int2(floor(coord));

    float2 centreMotion = motion(src);
    preload(index, lane, origin, gains.x, tone, useLight);
    float rawCentreSpeed = max(1.0e-6f, magnitude(velScale * centreMotion));
    float centreSpeed = saturate(rawCentreSpeed);
    float3 reactive = reactiveTex.SampleLevel(s0, uv, 0).xzw;

    GroupMemoryBarrierWithGroupSync();
    float centre = tileDepth[lane.x + 1u + (lane.y + 1u) * 10u];
    uint vote = 0u;
    if (useLight)
    {
        vote = WaveActiveBitOr((!(centreSpeed >= 1.0f) ? 1u : 0u)
                             | (centre != 0.0f ? 2u : 0u));
        if (WaveIsFirstLane()) waveVotes[wave] = vote;
    }

    uint start = lane.x + lane.y * 10u;
    float best;
    int2 dilated = dilate(start, src, centre, best);
    bool active = reactive.z > 0.0f;
    bool sameSrc = (dilated.x == src.x) & (dilated.y == src.y);
    float2 nearMotion = centreMotion;
    [branch]
    if ((!active) & (!sameSrc))
        nearMotion = motion(dilated);
    float2 scaledNear = sourceSize.zw * nearMotion;
    bool useCentre = active | (dot(scaledNear, scaledNear) > mp.x * mp.x);
    float2 mv = useCentre ? centreMotion : nearMotion;
    float depth = useCentre ? centre : best;
    float2 prev = mad(sourceSize.zw, mv, uv);
    float2 chosen = float2(useCentre ? src : dilated) * sourceSize.zw;
    float trust = confidenceTex.SampleLevel(s0, chosen, 0).x;
    float speed = useCentre ? rawCentreSpeed : max(1.0e-6f, magnitude(velScale * nearMotion));

    float4 camOff = params[3];
    float linearDepth, edge;
    float2 deltaUV;
    float reproj = reprojection(uv, prev, depth, camOff.xyz, linearDepth, deltaUV);
    float width = clip_width(uv, src, reactive, active, speed, reproj, deltaUV, linearDepth, edge);

    float4 bp = params[9];
    float bg = saturate(mad(-10.0f, speed, 1.0f)) * saturate(mad(asfloat(0xc3f9ffffu), depth, 1.0f));
    float limitBase = mad(bg, bp.y - bp.x, bp.x);
    float reprojFade = saturate(mad(reproj, -2.0f, 1.0f));

    // Only sync a second time when flicker voting is active; waves have already
    // executed dilate, motion, confidence, reprojection, and clip_width since store.
    uint votes = 0u;
    if (useLight)
    {
        GroupMemoryBarrierWithGroupSync();
        votes = vote | waveVotes[wave ^ 1u];
    }
    bool useFlicker = useLight & (votes == 3u);
    float3 samples = 0.0f;
    [branch]
    if (useFlicker)
    {
        float2 centreUV = mad(sourceSize.zw, centreMotion, uv);
        samples = flicker_samples(start, centreUV, centre, centreSpeed, reactive, active, edge, camOff);
    }

    // Issue history taps before neighbourhood so texture latency overlaps LDS
    // reads and history temporaries never collide with mean/sigma/filtered.
    bool inBounds = all(saturate(prev) == prev);
    bool hasFlick = samples.z > 0.0f;
    bool needHist = inBounds | hasFlick;
    float3 histMapped = 0.0f;
    float flickNext = 0.0f;
    if (needHist)
    {
        float invNorm;
        float4 h = history_raw(prev, invNorm);
        histMapped = map_history(h.rgb, invNorm, tone);
        if (hasFlick)
            flickNext = samples.z * (asfloat(0x3eaaaaabu) + h.a * invNorm);
    }

    float3 mean, sigma;
    float4 filtered = neighbourhood(start, mean, sigma);

    float conf = 0.0f;
    float flickVal = 0.0f;
    if (needHist)
    {
        float weight = 1.0f;
        [branch]
        if (reactive.x > 0.0f)
        {
            float3 diff = abs(histMapped - filtered.xyz) * toneSample;
            float dist = sqrt(dot(diff, diff));
            weight = mad(-0.5f * reactive.x, saturate(4.0f * dist), 1.0f);
        }
        float cVal = weight * trust;
        conf = active ? min(bp.x, cVal) : cVal;
        if (hasFlick)
        {
            float acc = mad(clamp(conf, 0.0f, 0.95f), samples.x - samples.y, samples.y);
            flickVal = saturate(flickNext) * acc;
        }
    }

    float3 yc = blend_history(histMapped, mean, sigma, filtered.xyz, inBounds,
                              limitBase, reprojFade, width, conf, flickVal);
    float outScale = gains.y / mad(-yc.x, tone, 1.0f);
    float xz = yc.x - yc.z;
    float3 output = float3(xz + yc.y, yc.z + yc.x, xz - yc.y) * outScale;

    colourOut[pixel] = float4(output, filtered.a);
    if (useLight)
        flickerOut[pixel] = flickVal.xxxx;
    if (asuint(params[6].z) != 0u)
        packedOut[pixel] = pack_rgb9e5(output).xxxx;
    else
        historyOut[pixel] = float4(output, flickNext);

    float4 mask4 = 0.0f;
    float2 mask2 = 0.0f;
    [branch]
    if (asuint(params[4].z) != 0u)
    {
        uint flags = maskFlags.Load(int3(src, 0)).y;
        int3 p = int3(int2(sourceSize.xy * ((flags & 128u) ? uv : prev)), 0);
        uint bits4 = packedMask4.Load(p).x;
        uint bits2 = packedMask2.Load(p).x;
        float4 mp5 = params[5];
        mask4 = unpack_mask(bits4, asuint(params[4].w));
        float4 aux = unpack_mask(bits2, asuint(mp5.x));
        if (asuint(params[6].x) == 0u)
        {
            mask4 = filter_mask4(currentMask4, uv, mask4, mp5.y);
            mask2 = filter_mask2(currentMask2, uv, aux.xy, mp5.z);
        }
        else
        {
            mask2 = aux.xy;
        }
    }

    mask4Out[pixel] = mask4;
    mask2Out[pixel] = mask2.xyxx;
}
