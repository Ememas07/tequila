// What Ray Reconstruction is told where glass stands before the surfaces the engine's targets have: how the pane faces, how rough it is, how it mirrors
// and how far its ray went, and not those of the room behind it (src/render/rr_glass.rs).
//
// Build: dxc -T cs_6_0 -E main -Fo rr_glass.dxil rr_glass.hlsl
//
// From Darner's rr_glass.hlsl (GPL-3.0-or-later): the engine's layer of glass, how a pane mirrors, and that what lies behind it counts less. The way from
// the pane to the drawn surface taken off the distance: LarpSandwich Native's glass_guides.hlsl (GPL-3.0-or-later). Which rays count is the test of the
// engine's own resolve; a neighbour's facing is read where its ray left from; and a pane without a distance is told the steady one of guides.hlsl, not 0.
// EnvBRDFApprox2 as in guides.hlsl.
#define HAS_OWNER (1u << 0)
#define WRITE_REFLECTOR (1u << 1)
#define AVERAGED (1u << 2)
#define NO_DISTANCE (1u << 3)
#define WATER (1u << 4)
#define CLEAR_BIAS (1u << 5)
#define MISS 65504.0
// These two as in guides.hlsl.
#define SKY_HIT 64.0
#define MIN_HIT 0.12
// More than pt_guide_fill.hlsl takes for a hole (0.001).
#define NEAREST 0.01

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
    uint2 grid;
    uint turn;
    uint unused;
};
// The way the pane faces in 24 bits with how rough it is above them, and its depth (reversed, as all depth here).
Texture2D<uint2> layer_in : register(t0);
Texture2D<float> depth_in : register(t1);
// How far each ray went (red; less than nought: it met nothing), and which pixel it left from.
Texture2D<float2> distance_in : register(t2);
Texture2D<uint> owner_in : register(t3);
// The snapshot of water (KEEP_WATER in guides.hlsl).
Texture2D<float4> water_in : register(t4);
Texture2D<float> water_depth_in : register(t5);
RWTexture2D<float4> specular_out : register(u0);
RWTexture2D<float4> normals_out : register(u1);
RWTexture2D<float> hit_out : register(u2);
// The pane's depth where these guides are a pane's, or else 0. Only with WRITE_REFLECTOR.
RWTexture2D<float> reflector_out : register(u3);
RWTexture2D<float4> albedo_out : register(u4);
// How little the frames before count (guides.hlsl). Only with CLEAR_BIAS.
RWTexture2D<unorm float> bias_out : register(u5);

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

bool is_pane(uint2 layer) {
    float depth = asfloat(layer.y);
    return (layer.x & 0xffffffu) != 0u && isfinite(depth) && depth > 0.0;
}

float3 facing(uint word) {
    float2 e = float2((float)(word & 0xfffu), (float)((word >> 12) & 0xfffu)) / 2047.5 - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = saturate(-n.z);
    n.x -= n.x >= 0.0 ? t : -t;
    n.y -= n.y >= 0.0 ? t : -t;
    return normalize(n);
}

// How far away a place of this depth is along the camera's axis; 0: nowhere.
float along(float depth) {
    float z = depth_scale / (depth + depth_bias);
    return depth > 0.0 && isfinite(z) && z > 0.0 ? z : 0.0;
}

// What the ray of a cell of the grid met. False: there was none. `pixel`: where it left from.
bool traced(int2 cell, out float distance, out uint2 pixel) {
    distance = distance_in[cell].x;
    uint word = 0u;
    bool there = distance != 0.0;
    if ((flags & HAS_OWNER) != 0u) {
        word = owner_in[cell];
        there = there && word != 0xffffffffu && (word & 0x20000000u) == 0u;
    }
    pixel = uint2(cell);
    if (any(grid != size)) {
        pixel = min(2u * pixel + uint2((word >> 24) & 1u, (word >> 25) & 1u), size - 1u);
    }
    return there && isfinite(distance);
}

// How far the pane's rays went from the pane. `told`: one of them says so, and it is not the distance for want of any.
float mirrored(uint2 p, float3 n, float z, float n_dot_v, out bool told) {
    bool averaged = (flags & AVERAGED) != 0u;
    float none = averaged ? SKY_HIT : MISS;
    int2 center = int2(min(all(grid == size) ? p : p / 2u, grid - 1u));
    float reach = z * max(0.02, 0.01 / max(abs(n_dot_v), 0.1));
    float nearest = 1e9;
    float found = SKY_HIT;
    float inverse = 0.0;
    float weights = 0.0;
    [loop] for (int y = -2; y <= 2; ++y) {
        [loop] for (int x = -2; x <= 2; ++x) {
            int2 cell = center + int2(x, y);
            if (any(cell < 0) || any(cell >= int2(grid))) continue;
            float d;
            uint2 from;
            if (!traced(cell, d, from)) continue;
            d = d < 0.0 ? none : min(d, none);
            float apart = float(x * x + y * y);
            uint2 other = layer_in[from];
            bool same = is_pane(other) && dot(n, facing(other.x)) > 0.95 && abs(along(asfloat(other.y)) - z) <= reach;
            // (With nothing better the ray of its own cell does: it left from the next pixel at the farthest.)
            if (!same && apart != 0.0) continue;
            float order = same ? apart : 1e8;
            if (order < nearest) {
                nearest = order;
                found = d;
            }
            if (same) {
                float w = apart == 0.0 ? 3.0 : 1.0 / (1.0 + 0.5 * apart);
                inverse += w / clamp(d, MIN_HIT, SKY_HIT);
                weights += w;
            }
        }
    }
    told = nearest < 1e9;
    if (averaged) {
        found = inverse > 0.0 ? weights / inverse : clamp(found, MIN_HIT, SKY_HIT);
    }
    return found;
}

// Water before the pane keeps the guides it has (water_at in guides.hlsl).
bool under_water(uint2 p, float pane, float scene) {
    if ((flags & WATER) == 0u) return false;
    float4 texel = water_in[p];
    float depth = water_depth_in[p];
    uint bits = uint(round(saturate(texel.a) * 255.0));
    return (bits >> 6) == turn && any(texel.rgb) && (bits & 63u) != 0u && depth <= 1.0 && depth >= scene * 0.999 && depth > pane;
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint2 p = id.xy;
    if (any(p >= size)) {
        return;
    }
    uint2 layer = layer_in[p];
    float pane = asfloat(layer.y);
    float scene = depth_in[p];
    // (Nearer is more. The glass is before the surface, or is it.)
    bool glass = is_pane(layer) && pane >= scene * 0.999 && !under_water(p, pane, scene);
    if ((flags & WRITE_REFLECTOR) != 0u) {
        reflector_out[p] = glass ? pane : 0.0;
    }
    if (!glass) {
        return;
    }
    // (Nobody but guides.hlsl said it, by how bright the picture is and how rough what lies behind the pane: that is no word on the pane.)
    if ((flags & CLEAR_BIAS) != 0u) {
        bias_out[p] = 0.0;
    }
    float3 n = facing(layer.x);
    float roughness = (float)((layer.x >> 24) & 31u) / 31.0;
    float2 ndc = (float2(p) + 0.5) / float2(size) * float2(2.0, -2.0) + float2(-1.0, 1.0);
    float3 sight = ndc.x / scale_x * right + ndc.y / scale_y * up - back;
    float n_dot_v = dot(n, -normalize(sight));
    float z = along(pane);
    float hit = SKY_HIT;
    if ((flags & NO_DISTANCE) == 0u) {
        bool told;
        hit = mirrored(p, n, z, n_dot_v, told);
        // The model takes the ray to begin at the surface it has the depth of, and that is the one behind the pane: so the way between the two is
        // taken off. What is mirrored nearer than that cannot be told by a distance. (Before the open sky there is no such surface.)
        float behind = along(scene);
        // (A sum of misses alone may come out a hair below one.)
        if (told && hit < 0.999 * ((flags & AVERAGED) != 0u ? SKY_HIT : MISS) && behind > 0.0 && z > 0.0) {
            hit = max(hit - max(behind - z, 0.0) * length(sight), NEAREST);
        }
        hit = max(hit, NEAREST);
    }
    float3 specular = saturate(EnvBRDFApprox2(0.04, roughness * roughness, n_dot_v));
    specular_out[p] = float4(specular, 1.0);
    normals_out[p] = float4(n, roughness);
    hit_out[p] = hit;
    // What lies behind the pane counts less, the more the pane mirrors, so that its edges are not looked for in what is mirrored
    // (NVIDIA's guide for Ray Reconstruction, 3.4.1).
    float fresnel = max(specular.r, max(specular.g, specular.b));
    float keep = saturate(1.0 - saturate(fresnel * 2.5 + 0.35 * (1.0 - roughness)));
    float4 albedo = albedo_out[p];
    albedo_out[p] = float4(albedo.rgb * keep, albedo.a);
}
