// What Ray Reconstruction is told of what lies over a surface or before it: a thin film of water, and the haze (src/render/rr_layers.rs). The guides are
// complete when this runs (guides.hlsl) and programs write them before and after; glass (rr_glass.hlsl) comes after it.
//
// Build: dxc -T cs_6_0 -E main -Fo rr_layers.dxil rr_layers.hlsl
//
// The film: NEAT 5e668123 (clemthohere, film_mirrors and as_traced in rr_decode.hlsl), the layer over the base after LMB's apply_coat (larp-gpu/src/rrdecode.rs,
// 8e9044a); both GPL-3.0-or-later. They take the engine's reflection target, for which it chooses film or ground by lot where there is little water. This
// reads the surfaces' own target of water, which has no lot in it. That waves too small for its 12 bits are none: larpsandwich, native v0.2.1-beta b598945
// (GPL-3.0-or-later), as in f0c91b4d2578f5bf.
// The haze: NEAT 354fd7f2 and 4c76d8d0; the rule of its slices is from VIPT 0.3.4 by noasden (GPL-3.0-or-later).
// EnvBRDFApprox2 as in guides.hlsl.
#define FILM (1u << 0)
#define HAZE (1u << 1)
#define WATER (1u << 2)
#define HITS (1u << 3)
#define MIRROR (1u << 4)
#define MISS 65504.0
// These as in guides.hlsl.
#define SKY_HIT 64.0
#define MIN_HIT 0.12
#define DEPTH_EDGE 0.04
#define DEPTH_EDGE_MIN 0.08

// Kinds of material whose film the engine makes by another rule, or that have none: skin, hair and cloth (7, 18, 19, 20), leaves (6), eyes (21, 22) and the
// paint of cars (29). They keep what they are told.
static const uint OTHERS = (1u << 6) | (1u << 7) | (1u << 18) | (1u << 19) | (1u << 20) | (1u << 21) | (1u << 22) | (1u << 29);

cbuffer Constants : register(b0) {
    uint2 size;
    uint flags;
    float depth_bias;
    float3 right;
    float scale_x;
    float3 up;
    float scale_y;
    float3 back;
    float depth_scale;
    // So many times what the target has is how much water there is.
    float wet_scale;
    uint unused;
    // Up to which roughness a distance counts whole, and at all.
    float2 reach;
    uint2 grid;
    uint turn;
    // So much of the haze is told of.
    float haze_share;
    uint3 cells;
    uint across;
    float2 slices;
    float haze_reach;
    uint unused_too;
};
// The surfaces' targets: how smooth and which way (24 bits); the kind in alpha; the film's way in 24 bits, and in alpha how dry it is.
Texture2D<float4> normals_in : register(t0);
Texture2D<float4> albedo_in : register(t1);
Texture2D<float4> wet_in : register(t2);
// Reversed, as all depth here.
Texture2D<float> depth_in : register(t3);
// The snapshot of water (KEEP_WATER in guides.hlsl).
Texture2D<float4> water_in : register(t4);
Texture2D<float> water_depth_in : register(t5);
Texture2D<float> hit_in : register(t6);
// How much the haze lets through: the slices of the engine's volume beside each other, `across` in a row.
Texture2D<float4> haze_in : register(t7);
RWTexture2D<float4> albedo_out : register(u0);
RWTexture2D<float4> specular_out : register(u1);
RWTexture2D<float4> normals_out : register(u2);
RWTexture2D<float> hit_out : register(u3);

float3 EnvBRDFApprox2(float3 SpecularColor, float alpha, float NoV) {
    NoV = saturate(abs(NoV));
    float4 X;
    X.x = 1.f;
    X.y = NoV;
    X.z = NoV * NoV;
    X.w = NoV * X.z;
    float4 Y;
    Y.x = 1.f;
    Y.y = alpha;
    Y.z = alpha * alpha;
    Y.w = alpha * Y.z;
    float2x2 M1 = float2x2(0.99044f, -1.28514f, 1.29678f, -0.755907f);
    float3x3 M2 = float3x3(1.f, 2.92338f, 59.4188f, 20.3225f, -27.0302f, 222.592f, 121.563f, 626.13f, 316.627f);
    float2x2 M3 = float2x2(0.0365463f, 3.32707f, 9.0632f, -9.04756f);
    float3x3 M4 = float3x3(1.f, 3.59685f, -1.36772f, 9.04401f, -16.3174f, 9.22949f, 5.56589f, 19.7886f, -20.2123f);
    float bias = dot(mul(M1, X.xy), Y.xy) * rcp(dot(mul(M2, X.xyw), Y.xyw));
    float scale = dot(mul(M3, X.xy), Y.xy) * rcp(dot(mul(M4, X.xzw), Y.xyw));
    bias *= saturate(SpecularColor.g * 50);
    return mad(SpecularColor, max(0, scale), max(0, bias));
}

// How far away a place of this depth is along the camera's axis; 0: nowhere.
float along(float depth) {
    float z = depth > 1e-6 && depth <= 1.0 ? depth_scale / (depth + depth_bias) : 0.0;
    return z > 0.0 && isfinite(z) ? z : 0.0;
}

float3 view_ray(uint2 p) {
    float2 ndc = (float2(p) + 0.5) / float2(size) * float2(2, -2) + float2(-1, 1);
    return normalize(ndc.x / scale_x * right + ndc.y / scale_y * up - back);
}

// Water with guides of its own, as in guides.hlsl.
bool water_at(uint2 p, float behind) {
    if ((flags & WATER) == 0u) return false;
    float4 texel = water_in[p];
    float depth = water_depth_in[p];
    uint bits = uint(round(saturate(texel.a) * 255.0));
    return (bits >> 6) == turn && any(texel.rgb) && (bits & 63u) != 0u && depth > 0.0 && depth <= 1.0 && depth >= behind * 0.999;
}

// Which way the film faces. A wave below three steps of its 12 bits is none.
float3 film_way(float3 rgb) {
    uint3 b = (uint3)round(saturate(rgb) * 255.0);
    uint p = b.x | (b.y << 8) | (b.z << 16);
    float2 e = float2((float)(p & 0xfff), (float)((p >> 12) & 0xfff)) / 2047.5 - 1.0;
    float way = saturate(length(e) * (2047.5 / 9.0) - 3.0 / 9.0);
    e *= way * way * (3.0 - 2.0 * way);
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.x -= n.x >= 0.0 ? t : -t;
    n.y -= n.y >= 0.0 ? t : -t;
    return normalize(n);
}

// How far mirrored light went, for a film that is as smooth as this: `larp_hit_distance` of guides.hlsl, which gave it away where the ground is rough.
float distance_at(uint2 p, float z, float rough) {
    float hit = SKY_HIT;
    if (!(rough < reach.y) || any(grid == 0u)) return hit;
    int2 most = int2(grid) - 1;
    int2 center = clamp(int2(p * grid / size), int2(0, 0), most);
    float eps = max(z * DEPTH_EDGE, DEPTH_EDGE_MIN);
    float inverse = 0.0;
    float total = 0.0;
    [loop] for (int y = -2; y <= 2; ++y) {
        [loop] for (int x = -2; x <= 2; ++x) {
            int2 q = clamp(center + int2(x, y), int2(0, 0), most);
            float d = abs(hit_in[q]);
            if (!isfinite(d) || d <= 0.001) continue;
            uint2 at = min(((2u * uint2(q) + 1u) * size - 1u) / (2u * grid), size - 1u);
            float other = along(depth_in[at]);
            bool middle = x == 0 && y == 0;
            if (!middle && (other <= 0.0 || abs(other - z) > eps)) continue;
            if ((flags & MIRROR) != 0u && d < MISS) {
                // How deep the mirrored point lies behind the eye.
                d -= other;
                if (other <= 0.0 || d < -max(0.05, 0.01 * other)) continue;
            }
            float w = middle ? 3.0 : 1.0 / (1.0 + 0.5 * float(x * x + y * y));
            inverse += w / clamp(d, MIN_HIT, SKY_HIT);
            total += w;
        }
    }
    if (inverse > 0.0)
        hit = lerp(SKY_HIT, clamp(total / inverse, MIN_HIT, SKY_HIT), saturate((reach.y - rough) / (reach.y - reach.x)));
    return hit;
}

void film(uint2 p, float z) {
    float4 texel = wet_in[p];
    float4 ground = normals_in[p];
    uint kind = ((uint)round(saturate(albedo_in[p].a) * 255.0)) & 31u;
    float4 told = normals_out[p];
    float wet = saturate(wet_scale * (1.0 - texel.a));
    if (!(wet > 0.0) || !any(texel.rgb) || !any(ground) || (OTHERS & (1u << kind)) != 0u) return;
    // As the engine has it: the more water, the smoother; and thin water a little rougher again.
    float rough = saturate(1.0 - ground.r) * (1.0 - wet * wet);
    float thin = 0.1 * (1.0 - wet);
    rough = saturate((rough + thin) / (1.0 + thin));
    float3 n = film_way(texel.rgb);
    float facing = dot(n, -view_ray(p));
    if (!(facing > 0.0)) return;
    // The film lies over the ground: it mirrors first, and what it mirrors the ground does not get. By as much as there is water.
    float sheen = saturate(EnvBRDFApprox2(0.02, rough * rough, facing).g) * wet;
    float4 specular = specular_out[p];
    specular_out[p] = float4(specular.rgb * (1.0 - sheen) + sheen, specular.a);
    // So many of the engine's rays go by the film (f0c91b4d2578f5bf: a number from 0 to 1 below 5 * wet), from a fifth on all of them. Below that the
    // ground's way and the ground's distance stay.
    float taken = saturate(5.0 * wet);
    if (taken >= 1.0) {
        normals_out[p] = float4(n, min(told.a, rough));
        if ((flags & HITS) != 0u) hit_out[p] = distance_at(p, z, rough);
    } else {
        normals_out[p] = float4(told.xyz, lerp(told.a, min(told.a, rough), taken));
    }
}

float3 cell(int3 at) {
    at = clamp(at, int3(0, 0, 0), int3(cells) - 1);
    float3 v = haze_in[uint2(at.xy) + uint2(uint(at.z) % across, uint(at.z) / across) * cells.xy].rgb;
    return float3(isfinite(v.x) ? saturate(v.x) : 1.0, isfinite(v.y) ? saturate(v.y) : 1.0, isfinite(v.z) ? saturate(v.z) : 1.0);
}

// How much of the light of what is `z` metres away the haze lets through, between the eight cells around the place.
float3 let_through(uint2 p, float z) {
    float slice = saturate(slices.x * log2(saturate(z / haze_reach) * slices.y + 1.0));
    float3 at = float3((float2(p) + 0.5) / float2(size), slice) * float3(cells) - 0.5;
    int3 low = int3(floor(at));
    float3 beyond = at - floor(at);
    float3 sum = 0.0;
    [unroll] for (uint i = 0u; i < 8u; ++i) {
        int3 corner = int3(i & 1u, (i >> 1u) & 1u, i >> 2u);
        float3 part = lerp(1.0 - beyond, beyond, float3(corner));
        sum += cell(low + corner) * (part.x * part.y * part.z);
    }
    return saturate(sum);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 p = id.xy;
    if (any(p >= size)) return;
    float depth = depth_in[p];
    float z = along(depth);
    // (The sky has no surface to tell of.)
    if (!(z > 0.0)) return;
    [branch] if ((flags & FILM) != 0u) {
        if (!water_at(p, depth)) film(p, z);
    }
    [branch] if ((flags & HAZE) != 0u) {
        // What the haze takes of a surface's light goes from the guides, but never all of it: with none of a far tower left in them its small lights
        // were gone from the picture after half a minute of rain (NEAT 4c76d8d0). The way it faces and how rough it is stay as they are.
        float3 through = lerp(1.0, let_through(p, z), haze_share);
        float4 albedo = albedo_out[p];
        float4 specular = specular_out[p];
        albedo_out[p] = float4(lerp((float3)0.5, albedo.rgb, through), albedo.a);
        specular_out[p] = float4(specular.rgb * through, specular.a);
    }
}
