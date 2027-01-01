// `normals`: what `positions` of rays.hlsl keeps beside a structure, in 8 bytes a triangle in the place of 36 (src/render/renewed/normals.rs).
//
// The programs that look a triangle up want its corners for one thing only: the direction it faces. So that is kept, as two floats: the unit
// normal on an octahedron. It is worked out as those programs do it, from the same corners. In front stands what `positions` has there, with
// the highest bit of the first word set.
//
//   dxc -T cs_6_6 -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -E normals -Fo rays_normals.dxil rays_normals.hlsl
#define RAYS_VECTOR
#include "rays.hlsl"

// (`precise`, here and below: the corners are rounded as they are when they are written down. Else the compiler takes the edges first, and a
// triangle of a few millimetres, metres away from the middle, faces another way than its corners say.)
precise float3 moved(uint n) {
    float4 p = float4(corner(n), 1);
    precise float3 to = float3(dot(rows[0], p), dot(rows[1], p), dot(rows[2], p));
    return to;
}

float3 unit(float3 v) { return v * rsqrt(dot(v, v)); }

[RootSignature(ROOT)]
[numthreads(64, 1, 1)]
void normals(uint3 id : SV_DispatchThreadID) {
    if (id.x == 0) {
        to.Store(place + 4 + 4 * geometry, first);
        if (geometry == 0) to.Store(place, geometries | 0x80000000);
        if (geometry + 1 == geometries) to.Store(place + 4 + 4 * geometries, all_triangles);
    }
    if (id.x >= here) return;
    uint3 numbers = triangle_numbers(3 * id.x);
    precise float3 a = moved(numbers.x);
    precise float3 b = moved(numbers.y) - a;
    precise float3 c = moved(numbers.z) - a;
    float3 n = unit(cross(unit(b), unit(c)));
    float2 flat = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    if (n.z < 0) flat = (1 - abs(flat.yx)) * select(flat >= 0, 1.0, -1.0);
    to.Store2(place + 4 * (geometries + 2) + 8 * (first + id.x), asuint(flat));
}
