// Deferred local lighting. The replacement ABI gives each promoted table SRV
// its own root parameter. 12 user DWORDs + 5 CBVs + 1 root SRV + t252 +
// 18 table SRVs = 43 DWORDs. Both captured PSOs pair this with vertex
// shader 5d3a25d932263bb7 (16 user DWORDs, two CBVs, one table = 21).
#include "view_heap_layout.hlsli"

cbuffer UserData : register(b0) { uint4 ud[3]; }
cbuffer Surface : register(b128, space1) { float4 surface[4096]; }
cbuffer Water : register(b129, space1) { float4 water[4096]; }
cbuffer Camera : register(b130, space1) { uint4 camera[4096]; }
cbuffer Draw : register(b131, space1) { uint4 draw[4096]; }
cbuffer Occlusion : register(b132, space1) { float4 occlusion[4096]; }

ByteAddressBuffer frame : register(t128, space1);
ByteAddressBuffer tables : register(t252, space1);
ByteAddressBuffer lights : register(t0, space2);
ByteAddressBuffer patterns : register(t1, space2);
ByteAddressBuffer bases : register(t2, space2);
ByteAddressBuffer scene : register(t3, space2);
ByteAddressBuffer viewport : register(t4, space2);
ByteAddressBuffer exposure : register(t5, space2);
Texture2D<float4> albedoTex : register(t6, space2);
Texture2D<float4> specTex : register(t9, space2);
Texture2D<float4> profile : register(t10, space2);
Texture2D<float4> coatTex : register(t11, space2);
Texture2D<float4> depthTex : register(t12, space2);
Texture2D<float4> maskTex : register(t13, space2);
Texture2D<float4> bentTex : register(t14, space2);
Texture2D<float4> normalTex : register(t16, space2);
Texture2D<float4> shadowTex : register(t18, space2);
Texture2DArray<float4> atlas : register(t20, space2);
Texture2D<uint4> waterMask : register(t22, space2);
Texture2D<uint4> stencil : register(t23, space2);

SamplerState detailSampler : register(s0);
SamplerState lightSampler : register(s1);
SamplerState patternSampler : register(s2);

struct Input {
    noperspective float4 position : SV_Position;
    float4 ray : TEXCOORD1;
    nointerpolation uint lightIndex : TEXCOORD2;
};

// USER_ZERO is still dword 11. The sidecar puts USER_PROMOTED_SRV_SHIFTS
// in the vacant dword 0 instead of extending the constants to a fourth row.
// Root t128 occupies bits 1:0. Table t0..t5 use pairs 31:30 down to 21:20.
uint tableBias(uint shifts, uint reg) {
    return (shifts >> (28 - 2 * reg)) & 12;
}

uint slotAt(uint tableBase, uint entry) {
    return min(tables.Load(tableBase + 4 * entry), NULL_SLOT);
}

float4 loadPixel(uint tableBase, uint entry, int3 pixel) {
    Texture2D<float4> tex = ResourceDescriptorHeap[slotAt(tableBase, entry)];
    return tex.Load(pixel);
}

// Keep the console's y, x, z accumulation order.
float dot3(float3 a, float3 b) {
    return mad(a.z, b.z, mad(a.x, b.x, a.y * b.y));
}

float3 unitVector(float3 v) {
    return v * rsqrt(max(dot3(v, v), 1.17549435e-38f));
}

float luma(float3 c) {
    return dot3(c, float3(0.2125f, 0.7154f, 0.0721f));
}

float legacyMul(float a, float b) {
    return a == 0 ? 0 : a * b;
}

float3 legacyScale(float3 v, float s) {
    return select(v == 0, 0.0f.xxx, v * s);
}

float safeRcp(float x) {
    // Only negative infinity changes. Keep the test on the payload so
    // fast-math cannot remove it or force precise math up the BRDF.
    uint r = asuint(rcp(x));
    return asfloat(select(r == 0xff800000u, 0x7f800000u, r));
}

float3 unpackNormal(float3 packed) {
    uint3 bytes = uint3(packed * 255);
    uint bits = bytes.x | (bytes.y << 8) | (bytes.z << 16);
    float2 xy = mad(float2(bits & 4095, (bits >> 12) & 4095), asfloat(0x3a000801), -1);
    float z = (1 - abs(xy.x)) - abs(xy.y);
    float fold = saturate(-z);
    return unitVector(float3(xy + select(xy >= 0, -fold.xx, fold.xx), z));
}

struct Material {
    float3 albedo;
    float3 spec;
    float3 normal;
    float3 diffuseNormal;
    float3 coatNormal;
    float roughness;
    float coat;
    float scatter;
};

// Collapse the 32 possible five-bit codes directly to the predicates
// consumed by the BRDF. Codes 21/22 and 29 take the separate paths below.
float scatterMask(uint code, float w) {
    uint bit = 1u << code;
    float nibble = ((uint(w * 255) >> 4) & 15) * (1.0f / 15);
    float positive = select((bit & 0x1000189cu) != 0, max(0, w), 0.0f); // 2, 3, 4, 7, 11, 12, 28
    float full = select((bit & 0x001c0060u) != 0, w, positive); // 5, 6, 18, 19, 20
    return select(code == 27, nibble, full);
}

void detailMaterial(inout Material m, uint code, int3 pixel, uint tableBase, uint shifts,
                    float4 spec, float mask, float3 n) {
    float4 detail = loadPixel(tableBase, 158, pixel);
    float blend = m.coat;
    bool blendNormals;
    if (code == 29) {
        float width = asfloat(viewport.Load(68 + tableBias(shifts, 4)));
        uint index = uint(mad(width, float(pixel.y), float(pixel.x)));
        Buffer<float4> coverage = ResourceDescriptorHeap[slotAt(tableBase, 13)];
        bool covered = (asuint(coverage[index >> 5].x) & (1u << (index & 31))) != 0;
        m.scatter = saturate((1 - spec.w) * detail.w);
        if (covered) {
            m.coatNormal = unitVector(mad(blend, m.coatNormal - n, n));
            m.coat = surface[3].y * blend;
        }
        blendNormals = covered && ((uint(mask * 255) & 64) != 0);
    } else {
        uint hi = uint(detail.y * 255);
        uint basis = ((hi & 7) << 8) | uint(detail.x * 255);
        float amount = (hi & 8) ? 0 : detail.z;
        float3 tangent = float3(1, 0, 0);
        float3 bitangent = float3(0, 1, 0);
        float3 axis = float3(0, 0, 1);
        if (basis != 2047) {
            uint addr = (basis << 5) + tableBias(shifts, 2);
            float3 a = asfloat(bases.Load3(min(addr, 0x7fffffc0u)));
            axis = asfloat(bases.Load3(min(addr + 12, 0x7fffffc0u)));
            tangent = unitVector(mad(-dot3(a, axis), axis, a));
            bitangent = unitVector(mad(a.yzx, axis.zxy, -a.zxy * axis.yzx));
            if (detail.z < 1) {
                Texture2D<float4> bump = ResourceDescriptorHeap[slotAt(tableBase, 46)];
                float2 uv = spec.yz * surface[3].w;
                float2 d = surface[3].z * mad(bump.SampleLevel(detailSampler, uv, 0).xy, 2, -1);
                float3 perturb = mad(d.x, tangent, d.y * bitangent);
                m.normal = unitVector(mad(perturb, 1 - detail.z, n));
            }
        }
        m.coatNormal = unitVector(mad(m.coatNormal - m.normal, blend, m.normal));
        m.coat = mad(surface[3].y - surface[3].x, blend, surface[3].x);
        m.spec = m.spec.xxx;
        m.scatter = 0;
        if (amount > 0.0196078438f && basis != 2047) {
            float2 uv = mad(spec.yz, 2, -1);
            float3 dir = mad(bitangent, uv.y, tangent * uv.x);
            float radial = saturate(surface[5].x * sqrt(mad(uv.x, uv.x, uv.y * uv.y)));
            float3 delta = mad(-dir, rsqrt(dot3(dir, dir)), -axis);
            float fade = exp2(legacyMul(surface[5].z, log2(radial)));
            float3 target = mad(-fade, surface[5].y * delta, mad(surface[5].y, delta, axis));
            float3 offset = mad(target, rsqrt(dot3(target, target)), -n);
            m.normal = m.diffuseNormal = unitVector(mad(offset, amount, n));
            m.roughness = surface[4].x;
            float brightness = saturate(333.333344f * (luma(m.albedo) - 0.002f));
            float tint = surface[4].z * amount;
            m.spec = mad(tint, m.albedo - m.spec, m.spec) * brightness;
            m.albedo = (brightness * m.albedo) * saturate(mad(-surface[4].z, amount, 1));
        }
        blendNormals = (uint(mask * 255) & 64) != 0;
    }
    if (blendNormals) {
        m.diffuseNormal = unitVector(mad(blend, m.coatNormal - m.diffuseNormal, m.diffuseNormal));
        m.normal = unitVector(mad(blend, m.coatNormal - m.normal, m.normal));
    }
}

float waterDepth(int3 pixel, uint tableBase, uint frameBias, float2 planes, float3 eyeRay, float z) {
    float height = water[147].x;
    if (!(height < -1 || height > -1))
        height = water[116].w;
    float origin = asfloat(camera[12].z);
    float d = loadPixel(tableBase, 164, pixel).x;
    float alternate = loadPixel(tableBase, 83, pixel).x;
    float level = -1000;
    if (d > 0 || alternate > 0) {
        if (alternate > d) {
            level = asfloat(frame.Load(880 + frameBias));
        } else {
            float linearZ = legacyMul(planes.y * planes.x, rcp(mad(planes.y - planes.x, d, planes.x)));
            level = mad(linearZ, eyeRay.z, -origin);
        }
    }
    return max((origin - z) + ((level < -1000 || level > -1000) ? level : height), 0.0001f);
}

float3 refractSpec(float3 f0) {
    float3 r = sqrt(f0);
    float3 numerator = mad(2.32999992f, r, -0.330000043f);
    float3 denominator = mad(-0.330000043f, r, 2.32999992f);
    return saturate(select(numerator == 0, 0.0f.xxx, numerator * rcp(denominator)));
}

struct Light {
    float3 direction;
    float3 color;
    float specular;
    float2 diffuse;
    float attenuation;
    bool negativeRadius;
};

uint lightAddr(uint offset, uint bias) {
    return min(offset, 0x7fffffc0u - bias) + bias;
}

float3 samplePattern(uint id, uint2 uvBits, uint tableBase, uint shifts) {
    float2 uv = asfloat(uvBits);
    if (id < scene.Load(556 + tableBias(shifts, 3))) {
        uint4 data = patterns.Load4((id << 4) + tableBias(shifts, 1));
        uv += asfloat(data.xy);
        // The primitive index can differ within a wave. Keep both accesses
        // nonuniform, including when adjacent lights share the same UV.
        uint2 slots = min(data.zw & 0x07ffffffu, TITLE_LIMIT);
        Texture2D<float4> colorTex = ResourceDescriptorHeap[NonUniformResourceIndex(slots.x)];
        Texture2D<float4> maskTex = ResourceDescriptorHeap[NonUniformResourceIndex(slots.y)];
        return colorTex.Sample(patternSampler, uv).xyz * maskTex.Sample(patternSampler, uv).x;
    }
    // Bitwise comparison is intentional (including -0).
    if (uvBits.x | uvBits.y) {
        Texture2D<float4> colorTex = ResourceDescriptorHeap[slotAt(tableBase, 138)];
        Texture2D<float4> maskTex = ResourceDescriptorHeap[slotAt(tableBase, 85)];
        return colorTex.Sample(patternSampler, uv).xyz * maskTex.Sample(patternSampler, uv).x;
    }
    return 1;
}

Light readLight(uint base, uint shifts, uint tableBase, float3 position, float3 normal, out uint flags) {
    uint bias = tableBias(shifts, 0);
    // A light is 92 bytes. Repair the last component of each coalesced
    // load if the original scalar offset could wrap or clamp separately.
    uint4 p = lights.Load4(lightAddr(base, bias));
    uint4 a = lights.Load4(lightAddr(base + 16, bias));
    float2 params = asfloat(lights.Load2(lightAddr(base + 52, bias)));
    if (base > 0x7fffffc0u - bias - 56) {
        p.w = lights.Load(lightAddr(base + 12, bias));
        a.w = lights.Load(lightAddr(base + 28, bias));
        params.y = asfloat(lights.Load(lightAddr(base + 56, bias)));
    }
    float cone = asfloat(lights.Load(lightAddr(base + 44, bias)));
    flags = lights.Load(lightAddr(base + 80, bias));
    float3 center = asfloat(p.xyz);
    float radius = asfloat(p.w);
    float3 axis = asfloat(a.xyz);
    uint4 origin = camera[13];
    int2 tile = int2(int(origin.w << 16), int(origin.w)) >> 16;
    // Keep the two 32-unit rebasing steps separate at tile boundaries.
    float2 cell = trunc(center.xy * 0.03125f);
    float2 local = (center.xy - position.xy) - asfloat(origin.xy);
    float2 xy = mad(32, cell - float2(tile), mad(-32, cell, local));
    float3 delta = float3(xy, (center.z - asfloat(origin.z)) - position.z);
    float distance2 = dot3(delta, delta);
    float3 L = delta * rsqrt(max(distance2, 1.17549435e-38f));
    float ratio = legacyMul(distance2, rcp(abs(radius) * abs(radius)));
    float falloff = saturate(mad(-ratio, ratio, 1));
    float t = saturate((saturate(dot3(-axis, L)) - cone) * params.x);
    float t2 = t * t;
    float shape = mad(t2 * t2, mad(-t, t, mad(-t, t, 3)), mad(t, -t, t));
    float attenuation = ((falloff * falloff) * t) * shape;

    Light light;
    light.direction = L;
    light.negativeRadius = radius < 0;
    light.specular = 0;
    light.diffuse = 0;
    float3 color = float3(uint3(flags, flags >> 8, flags >> 16) & 255) * (1.0f / 255);
    if (abs(attenuation) > 0) {
        float4 plane = asfloat(lights.Load4(lightAddr(base + 64, bias)));
        float clipFactor = saturate(dot3(-plane.xyz, delta) + plane.w);
        if (any(plane.xyz < 0) || any(plane.xyz > 0))
            attenuation *= clipFactor * clipFactor;
        light.specular = legacyMul(attenuation, rcp(distance2));

        float nL = dot3(normal, L);
        float u = sqrt(abs(nL));
        // Preserve the rounded reciprocal before scaling the lookup radius.
        float inv = mad(9.99999944e-11f, rcp(9.99999944e-11f + max(0, distance2)), 0);
        attenuation = (1.00000010e10f * attenuation) * inv;
        float v = sqrt(saturate(mad(rsqrt(inv), 0.0101010101f, -0.0101010101f)));
        light.diffuse = attenuation * profile.SampleLevel(lightSampler, float2(mad(nL < 0 ? -u : u, 0.5f, 0.5f), v), 0).xy;

        uint layer = a.w & 255;
        if (layer != 255) {
            float3 up = asfloat(lights.Load3(lightAddr(base + 32, bias)));
            float scale = asfloat(lights.Load(lightAddr(base + 48, bias)));
            float3 right = mad(axis.yzx, up.zxy, -axis.zxy * up.yzx);
            float invZ = rcp(dot3(axis, L) * scale);
            float2 projected = float2(dot3(right, L), dot3(up, L)) * cone;
            float2 uv = mad(select(projected == 0, 0.0f.xx, projected * invZ), float2(0.5f, -0.5f), 0.5f);
            color *= atlas.SampleLevel(lightSampler, float3(uv, layer), 0).xyz;
        }
        color *= samplePattern((a.w >> 8) & 65535, lights.Load2(lightAddr(base + 84, bias)), tableBase, shifts);
    }
    light.color = color * params.y;
    light.attenuation = attenuation;
    return light;
}

float ggx(float alpha, float nv, float nl, float nh) {
    float a2 = alpha * alpha;
    float k = mad(-alpha, alpha, 1);
    float gV = sqrt(mad(nv * nv, k, a2));
    float gL = sqrt(mad(nl * nl, k, a2));
    float nhA = nh * alpha;
    float d = alpha * rcp(mad(nhA, nhA, mad(-nh, nh, 1)));
    return ((d * d) * (0.318309873f * nl)) * (rcp(mad(gL, nv, nl * gV)) * 0.5f);
}

float occlusionFactor(float3 normal, float3 L, float scatter, int3 pixel) {
    float3 bent = mad(bentTex.Load(pixel).xyz, 2, -1);
    float len2 = dot3(bent, bent);
    float strength = saturate(sqrt(len2));
    if (strength < 1) {
        float inv = rsqrt(len2);
        float3 direction = unitVector(mad(mad(-inv, bent, normal), strength, legacyScale(bent, inv)));
        float4 settings = occlusion[31];
        float low = saturate(legacyMul(strength - settings.x, safeRcp(1 - settings.x)));
        float high = saturate(legacyMul(strength - settings.z, -safeRcp(1 - settings.z)) + 1);
        float directional = saturate(legacyMul(dot3(direction, L), safeRcp(high)));
        float visible = min(1, min(settings.y + low, settings.w + directional));
        return mad(scatter, 1 - visible, visible);
    }
    return 1;
}

float4 main(Input input) : SV_Target0 {
    int3 pixel = int3(uint2(input.position.xy), 0);
    uint zero = ud[2].w;
    uint shifts = ud[zero].x;
    uint tableBase = (ud[2 + zero].x >> 5) << 2;
    uint frameBias = (shifts & 3) << 2;

    float4 packed = normalTex.Load(pixel);
    float4 albedo = albedoTex.Load(pixel);
    float4 spec = specTex.Load(pixel);
    float4 coat = coatTex.Load(pixel);
    uint2 size = frame.Load2(900 + frameBias);
    uint2 tile = min(size - 1, uint2(pixel.x, pixel.y >> 4));
    bool wet = (waterMask.Load(int3(tile, 0)).x & (1u << (pixel.y & 15))) != 0;
    float depth = abs(depthTex.Load(pixel).x);
    float2 mask = maskTex.Load(pixel).xy;
    float2 planes = asfloat(viewport.Load2(52 + tableBias(shifts, 4)));
    float linearZ = legacyMul(planes.y * planes.x, rcp(mad(planes.y - planes.x, depth, planes.x)));
    float3 eyeRay = legacyScale(input.ray.xyz, rcp(input.ray.w));
    float3 position = linearZ * eyeRay;
    float waterAmount = 0;
    if (wet)
        waterAmount = waterDepth(pixel, tableBase, frameBias, planes, eyeRay, position.z);

    uint code = uint(255 * albedo.w) & 31;
    float3 sq = spec.xyz * spec.xyz;
    Material m;
    m.albedo = albedo.xyz;
    m.spec = sq * mad(-spec.xyz, spec.xyz, 2);
    m.normal = m.diffuseNormal = unpackNormal(packed.yzw);
    m.coatNormal = unpackNormal(coat.xyz);
    m.coat = 1 - coat.w;
    m.roughness = 1 - packed.x;
    m.scatter = saturate((1 - mask.y) * scatterMask(code, spec.w));
    if (code == 6)
        m.spec = asfloat(wet ? 0x3bbf35bau : 0x3d3e4dd8u).xxx;
    if (code == 19)
        m.spec = m.spec.xxx;
    if (code == 21 || code == 22 || code == 29)
        detailMaterial(m, code, pixel, tableBase, shifts, spec, mask.x, m.normal);

    float grazing = saturate(dot3(m.spec, 16.5f.xxx));
    float cutoff = f16tof32(scene.Load(504 + tableBias(shifts, 3)) >> 16);
    float coatWeight = saturate(legacyMul(m.coat, safeRcp(0.503921568f - cutoff)));
    float3 roughSettings = asfloat(frame.Load3(1588 + frameBias));
    float rough = saturate(roughSettings.x + m.roughness);
    rough = mad(roughSettings.y - rough, roughSettings.z, rough);
    float alpha = max(0.001f, rough * rough);
    if (coatWeight > 0) {
        float3 r = refractSpec(m.spec);
        m.spec = mad(mad(r, r, -m.spec), coatWeight, m.spec);
    }
    if (waterAmount > 0) {
        float3 r = refractSpec(m.spec);
        m.spec = r * r;
    }

    uint flags;
    Light light = readLight((draw[0].x + input.lightIndex) * 92, shifts, tableBase, position, m.diffuseNormal, flags);
    bool killed = (asuint(light.attenuation) & 0x7fffffffu) == 0;
    // No lane leaves before the implicit gradients above. A mixed quad
    // keeps its killed lanes as helpers until the final color export.
    uint live = uint(!killed) & uint(!IsHelperLane());
    live |= QuadReadAcrossX(live);
    live |= QuadReadAcrossY(live);
    if (!live) {
        if (killed) discard;
        return 0;
    }

    float3 L = light.direction;
    float3 V = -unitVector(eyeRay);
    float3 H = unitVector(L + V);
    float nv = max(0.0001f, abs(dot3(V, m.normal)));
    float lh = saturate(dot3(L, H));
    float scatter = saturate(2 * m.scatter);
    float scatterWidth = 0.2f * m.scatter;
    float e = exp2(rcp(max(0.0001f, scatterWidth)) * mad(scatter * scatter, 0.0913706869f, -0.0961796716f));
    float scatterEnergy = scatterWidth > 0 ? (0.25f * e) * mad(e, e, 3) : 0;

    float fl = saturate(1 - dot3(m.diffuseNormal, L));
    float fv = 1 - nv;
    float fl4 = (fl * fl) * (fl * fl);
    float fl5 = fl4 * fl;
    float fv5 = ((fv * fv) * (fv * fv)) * fv;
    float f = select(scatterEnergy == 0, mad(alpha, 0.5f, -1), -0.5f);
    float baseTerm = mad(f, fl5, 1) * mad(f, fv5, 1);
    float rL = (lh * lh) * (alpha + alpha);
    float sum = mad(fl4, fl, fv5);
    float response = mad(mad(fl5 * fv5, mad(lh * lh, alpha + alpha, -1), sum), rL, baseTerm);
    float diffuse = mad(-0.107508637f, alpha, 0.318309873f) * response;
    float trans = 0;
    if (scatterEnergy > 0 && !killed) {
        float s = saturate((m.scatter - 0.5f) * 2);
        float g = 0.9f * s;
        float phase = mad(1.8f * s, dot3(V, L), mad(g, g, 1));
        float invPhase = rcp(exp2(1.5f * log2(phase)));
        diffuse *= mad(-0.6f, scatter, 1);
        float weight = mad(0.318309873f * scatterEnergy, mad(-0.828380287f, s, 1), 0);
        trans = mad(weight, baseTerm, 0) * mad(mad(-g, g, 1), invPhase, 2);
    }

    float fresnel = 1 - lh;
    float fresnel4 = (fresnel * fresnel) * (fresnel * fresnel);
    float3 F = mad(fresnel4 * fresnel, grazing - m.spec, m.spec);
    float3 diffuseTerm = diffuse * (1 - F);
    float3 specTerm = (F * light.color) * ggx(alpha, nv, saturate(dot3(m.normal, L)), saturate(dot3(m.normal, H)));
    if (coatWeight > 0 && !killed) {
        float coatRough = mad(rough, -(coatWeight * coatWeight), rough);
        float coatNV = min(max(abs(dot3(V, m.coatNormal)), 0.0001f), 1);
        float coatBRDF = ggx(max(0.001f, coatRough * coatRough), coatNV,
                             saturate(dot3(m.coatNormal, L)), saturate(dot3(m.coatNormal, H)));
        float coatF = mad(fresnel4, 0.98f * fresnel, 0.02f);
        float baseWeight = mad(-coatF, coatWeight, 1);
        diffuseTerm *= baseWeight;
        specTerm = mad((coatF * coatWeight) * light.color, coatBRDF, specTerm * baseWeight);
    }

    float visibility = 1;
    float shadow = 1;
    bool shadowed = (draw[1].z & 1) != 0;
    if (!shadowed && !(flags & (1u << 24)) && !light.negativeRadius && !killed)
        visibility = occlusionFactor(m.diffuseNormal, L, scatter, pixel);
    if (shadowed && !killed) {
        uint bits = stencil.Load(pixel).y;
        if ((bits & 7) != 2) {
            shadow = max(float((bits >> 3) & 1), shadowTex.Load(pixel).x);
            visibility *= shadow;
        }
    }
    float scale = asfloat(exposure.Load(4 + tableBias(shifts, 5)));
    float3 d = mad(diffuseTerm * light.diffuse.x, visibility, (trans * light.diffuse.y) * shadow);
    // Keep attenuation and exposure in the same order as the color export.
    float3 s = mad(specTerm, light.specular, 0) * visibility;
    float3 rgb = scale * mad(d * light.color, m.albedo, s);
    float brightness = luma(mad(scale, mad(d, light.color, s), 0));
    if (killed) discard;
    return float4(rgb, brightness);
}
