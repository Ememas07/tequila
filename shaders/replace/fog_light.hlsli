// SPDX-License-Identifier: GPL-3.0-or-later
// Fog-light reconstruction for CS_ApplyCombinedDeferred, adapted in HLSL from
// MochaMishu's LarpSandwich Native 2803e3ce, tools/pack/src/changes/even.rs.
// Read only this frame. The low-resolution history is owned by the engine.

// Packed R9G9B9E5 light tops out at 65408. Test the bits since DXC may
// assume finite arithmetic in optimized code. Ignore bad channels independently.
float3 fogColour(float3 c)
{
    return select(asuint(c) < 0x7f800000u, min(c, 65408.0f), 0.0f);
}

// The fog history count is 1 + 3 * alpha. When it is full, the four corners
// cover the pixel by these shares, ordered like the old jittered taps. Keep
// a small positive share for a sole surviving corner on an exact texel centre.
void fogCorners(float2 at, float2 texel, out float2 taps[4], out float4 shares)
{
    float2 base = floor(at);
    float2 f = at - base;
    float2 lo = (base + 0.5f) * texel;
    float2 hi = (base + 1.5f) * texel;
    taps[0] = float2(lo.x, hi.y);
    taps[1] = hi;
    taps[2] = float2(hi.x, lo.y);
    taps[3] = lo;
    shares = float4(1 - f.x, f.x, f.x, 1 - f.x) * float4(f.y, f.y, 1 - f.y, 1 - f.y) + 0.001f;
}

// How reciprocal depth changes across a fog texel. On an edge take the
// gentler side. Outside the full-size image use the boundary pixel itself.
float2 fogSlope(int2 pixel, float d, float2 pixelSize, float2 texel)
{
    uint w, h;
    depthA.GetDimensions(w, h);
    int2 last = int2(w, h) - 1;
    float2 next = d - float2(depthA.Load(int3(min(pixel + int2(1, 0), last), 0)).x,
                             depthA.Load(int3(min(pixel + int2(0, 1), last), 0)).x);
    float2 prev = float2(depthA.Load(int3(max(pixel - int2(1, 0), 0), 0)).x,
                         depthA.Load(int3(max(pixel - int2(0, 1), 0), 0)).x) - d;
    float2 slope = select(abs(next) < abs(prev), next, prev) * (texel / pixelSize) / ((cbM[26].w + 1.0f) - d);
    return select(asuint(abs(slope)) < 0x7f800000u, slope, 0.0f);
}

// Distance from the expected plane, also allowing a level surface. The
// original quarter-depth gate still excludes a different surface outright.
float fogError(float ratio, float2 delta, float2 slope)
{
    float plane = clamp(1 + dot(delta, slope), 0.5f, 2.0f);
    bool inside = asuint(ratio) > asuint(0.8f) && asuint(ratio) < asuint(4.0f / 3.0f);
    return inside ? min(abs(ratio * plane - 1), abs(ratio - 1)) : 1.0f;
}

// A beam just behind a person otherwise leaks through even an 8% step.
// Use Current's 2% reach relative to a well-resolved surface. Where the
// best match is itself off the plane, widen it to keep that layer visible.
float fogReach(float best)
{
    return max(0.02f, 3 * best);
}

float fogLayer(float error, float twiceOverReach)
{
    float w = saturate(2 - error * twiceOverReach);
    return w * w * (3 - 2 * w);
}

// Apply the same protection to full-history transmission. At least one of
// the accepted corners keeps its position weight, even on a thin surface.
void fogLayers(float2 at, float2 slope, float z, float depths[4], bool passed[4], inout float4 shares)
{
    float4 error;
    [unroll]
    for (uint i = 0; i < 4; ++i)
    {
        float2 delta = float2(i == 1 || i == 2, i < 2) - frac(at);
        error[i] = passed[i] ? fogError(depths[i] / z, delta, slope) : 1;
    }
    float best = min(min(error.x, error.y), min(error.z, error.w));
    float twiceOverReach = 2 / fogReach(best);
    [unroll]
    for (uint i = 0; i < 4; ++i)
        shares[i] *= fogLayer(error[i], twiceOverReach);
}

// Bilinear reads can hide a single bright texel. Bound the *unmixed*
// light for the whole wave before taking the shortcut. A full wave covers
// 8x4 pixels, normally 4x2 fog texels plus a two-texel rim. Two point reads
// per lane cover up to 8x8. A partial wave always takes the full fit.
bool fogRange(float2 centre, float2 texel)
{
    float2 lo = WaveActiveMin(centre);
    float2 hi = WaveActiveMax(centre);
    if (any(hi - lo > 3))
        return false;
    uint lane = WaveGetLaneIndex();
    float2 p = lo - 2 + float2(lane & 7u, lane >> 3u);
    float3 a = lowI.SampleLevel(s1, (min(p, hi + 2) + 0.5f) * texel, 0).rgb;
    float3 b = lowI.SampleLevel(s1, (min(p + float2(0, 4), hi + 2) + 0.5f) * texel, 0).rgb;
    bool valid = all(max(asuint(a), asuint(b)) <= asuint(65408.0f));
    float x = a.x + a.y + a.z;
    float y = b.x + b.y + b.z;
    // The minimum is a conservative lower bound on the third brightest.
    float largest = WaveActiveMax(valid ? max(x, y) : 1e30f);
    return largest <= 6 * WaveActiveMin(valid ? min(x, y) : 0.0f);
}

// On a continuous surface the four-texel box is separable. On either side
// a single bilinear read covers a full inner texel and a fractional rim.
float3 fogNine(float2 centre, float2 offset, float2 texel)
{
    float2 left = 1.5f - offset;
    float2 right = 1.5f + offset;
    float2 coord[3] = { centre + rcp(left) - 1.5f, centre + 0.5f, centre + 2.5f - rcp(right) };
    float2 weight[3] = { left, float2(1, 1), right };
    float3 result = 0;
    [unroll]
    for (int y = 0; y < 3; ++y)
    {
        [unroll]
        for (int x = 0; x < 3; ++x)
        {
            float2 uv = float2(coord[x].x, coord[y].y) * texel;
            float3 c = lowI.SampleLevel(s0, uv, 0).rgb;
            result += c * (weight[x].x * weight[y].y * (1.0f / 16.0f));
        }
    }
    return result;
}

// Keep the two brightest contributions out of the partial sum. Adding them
// back after limiting avoids subtracting a large glare from a faint result.
struct FogSum
{
    float3 rest, first, second, peak;
    float4 weak;
    float matches;

    void add(float3 c, float weight, float fit)
    {
        // A poor depth match may still carry very bright light. Keep its
        // colour and weight out of both the reference and the uncapped sum.
        bool good = fit > 0.1f;
        matches += good ? 1 : 0;
        float brightness = good ? c.x + c.y + c.z : 0;
        weak += float4(c, 1.0f) * (good ? 0 : weight);
        float3 part = c * (good ? weight : 0);
        rest += brightness > peak.y ? second : part;
        second = brightness > peak.x ? first : (brightness > peak.y ? part : second);
        first = brightness > peak.x ? part : first;
        peak = max(peak, float3(brightness, min(peak.xy, brightness)));
    }

    float3 total()
    {
        // With fewer than three lit samples there is no reference for a limit.
        float limit = 6 * peak.z;
        float2 gain = limit > 0 ? min(1.0f, limit / max(peak.xy, 1e-9f)) : 1.0f;
        // On a one-texel pole only five taps match. Its two bright rows
        // can be the entire fresh signal. Fade in the cap on wider surfaces.
        gain = lerp(gain, 1.0f, 1 - smoothstep(6.0f, 12.0f, matches));
        // Bound the weighted mean of weak matches without changing their tint.
        float brightness = weak.x + weak.y + weak.z;
        float scale = limit > 0 ? min(1.0f, limit * weak.w / max(brightness, 1e-9f)) : 1.0f;
        return rest + gain.x * first + gain.y * second + scale * weak.rgb;
    }
};

// A 5x5 depth-aware fit to light, evaluated at the pixel, before exposure.
// Return false when the engine's existing fallback is the only usable answer.
bool fogLight(float2 slope, float z, float2 at, float2 texel, out float3 result)
{
    float2 centre = floor(at + 0.5f);
    float2 offset = at - centre;

    // Nine gathers cover six by six. Ignore the spare row and column.
    float depths[36];
    [unroll]
    for (int row = 0; row < 6; row += 2)
    {
        [unroll]
        for (int col = 0; col < 6; col += 2)
        {
            float4 g = lowZ.GatherRed(s1, (centre + float2(col, row) - 1) * texel);
            int i = row * 6 + col;
            depths[i] = g.w;
            depths[i+1] = g.z;
            depths[i+6] = g.x;
            depths[i+7] = g.y;
        }
    }

    float error[25];
    float worst = 0, best = 1;
    float inverse = rcp(max(z, 1e-5f));
    [unroll]
    for (int i = 0; i < 25; ++i)
    {
        float2 delta = float2(i % 5, i / 5) - 2 - offset;
        float ratio = depths[i + i / 5] * inverse;
        error[i] = fogError(ratio, delta, slope);
        worst = max(worst, error[i]);
        best = min(best, error[i]);
    }

    result = 0;
    float reach = fogReach(best);
    // The shortcut requires a common surface and no fall-off within it.
    bool flat = worst < min(0.04f, 0.5f * reach);
#ifndef FOG_FORCE_FULL
    [branch]
    if (WaveActiveCountBits(flat) == 32u && fogRange(centre, texel))
    {
        result = fogNine(centre, offset, texel);
        return true;
    }
#endif

    // Weighted first and second moments of the accepted positions.
    float twiceOverReach = 2 / reach;
    float fit[25], weights[25];
    float mass = 0;
    float2 first = 0;
    float3 second = 0;
    [unroll]
    for (int i = 0; i < 25; ++i)
    {
        float2 delta = float2(i % 5, i / 5) - 2 - offset;
        float2 rim = saturate(2.5f - abs(delta));
        float nearPlane = saturate(1 - error[i] * error[i] / (2.6f * 0.08f * 0.08f));
        float bell = nearPlane * nearPlane + 0.001f;
        fit[i] = error[i] < 1 ? bell * fogLayer(error[i], twiceOverReach) : 0;
        float weight = rim.x * rim.y * (flat ? 1.0f : fit[i]);
        weights[i] = weight;
        mass += weight;
        first += weight * delta;
        second += weight * delta.xxy * delta.xyy;
    }
    if (mass <= 1e-6f)
        return false;

    // A plain mean drifts away from a cut edge. Correct by the local slope,
    // regularized by 0.2 texels squared so thin surfaces remain well defined.
    float2 mean = first / mass;
    float3 cov = second / mass - mean.xxy * mean.xyy + float3(0.2f, 0, 0.2f);
    float2 tilt = (cov.zx * mean - cov.y * mean.yx) / (cov.x * cov.z - cov.y * cov.y);
    float level = 1 + dot(mean, tilt);
    float sum = 0;
    FogSum light = (FogSum)0;
    [unroll]
    for (int i = 0; i < 25; ++i)
    {
        float2 shift = float2(i % 5, i / 5) - 2;
        float weight = weights[i] * max(0, level - dot(shift - offset, tilt));
        float3 c = lowI.SampleLevel(s1, (centre + shift + 0.5f) * texel, 0).rgb;
        light.add(fogColour(c), weight, fit[i]);
        sum += weight;
    }
    result = light.total() / max(sum, 1e-7f);
    return true;
}
