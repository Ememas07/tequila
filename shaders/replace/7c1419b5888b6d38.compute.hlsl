// 7c1419b5888b6d38, compute: CS_Gather_Classified_4_255b235d_Wrapped (one of 32 programs of one source;
// indirect dispatch over tiles of its class, [numthreads(8, 4, 1)]).
//
// Interface (unchanged from translation): b0 space0 (8 dwords: ud[1].x table 0, .y table 1, .w Other(260));
// t252 and t253 space1; samplers s0..s6 (s6 comparison sampler); ResourceDescriptorHeap views as bound.
//
// Optimizations applied (exact arithmetic, zero/signed-zero/NaN-preserving, original bounds kept):
// - Removed groupshared march_k[247] and GroupMemoryBarrierWithGroupSync(); scalarized dispatch-uniform
//   table_lists / view_shifts / CBV / raw descriptor bases with WaveReadLaneFirst and deduplicated all
//   repeated table_lists/view_shifts/CBV/raw reads (skipping march setup completely for non-marching lanes).
// - Vectorized contiguous CBV and shifted raw buffer reads with Load4/Load3/Load2 (CBV rows are 16-byte
//   aligned; raw_load1 keeps exact uint32 wrap and 2147483584u clamp guards, raw_load2/3/4 rely on host
//   t253 view_shifts being in {0, 4, 8, 12} bytes).
// - Hoisted loop-invariant reciprocals, sun-angle acos/step-count math, _75 LUT entries, voxel xy coords,
//   rwtex3d/shadow handles, and duplicate reciprocals out of the main march loop, shadow-compare loops,
//   and both slice-write loops; reused previous slice z index across march steps and post-march.
// - Split the flattened _2019 dual-fdiv and guarded _3251 fdiv; evaluated shadow cascades lazily in
//   firstbitlow order (skipping cascade 0 when k88 != 1.0f, and skipping remaining cascades on hit).
// - Replaced 64-bit magic div3 (for pixel coords <= 2047) and 64-bit _75 index shifts with exact 32-bit
//   integer math (drops the 64-bit integer shader requirement).
// - Eliminated the redundant 10th tex2d Load in the 3x3 cell read, the duplicate _1600 float loop counter,
//   negated origin aliases _910/_915/_919, redundant bool temps, and dead post-shadow/tail work.
// - Added v_mul_legacy_nz and replaced provably exact v_mul_lit / guarded v_mul_legacy / (0<x)||(0>x)
//   forms with exact minimal ops (abs(x) > 0.0f is NaN/signed-zero identical).
// - Clamped CBV base once per bind_cbv_clamped() so constant row_off + dw*4 fold into LDG immediates
//   with zero in-loop UMin clamps; removed dead _1647/_1648 and always-zero _1634 loop phi.
// - Moved the shadow block ahead of the 5x tex3d samples and used a [loop] cascade picker
//   (pick_shadow_cascade*), eliminating both the 24 live ShadowCascades VGPRs and 24 duplicated
//   CBV loads across call sites.
// - Eliminated raw_t1_64, cbv_t0_3168, raw_t0_192, raw_t0_288, and raw_t0_352 handles from the loop,
//   hoisted all remaining table_slot lookups (0 WaveReadLaneFirst inside the main loop), and
//   recomputed _3620/_3621/_3622 at use.
// - Guarded cloud-lit-only work (including _3873 projection, _3268, _3292.._6620, s_6267, s_t0_1088,
//   s_6902) under lit_cloud, specialized !k_3863 (_7142 == 1.0f), guarded s_6226/s_6232 under
//   p_6148 != 0.0f, merged overlapping CBV rows (496, 512, 2256, 2592, 2736), sequenced cloud/detail
//   loads and LUT reads to shorten live ranges, guarded detail row 512 under 1.0f > _3306, and
//   moved the loop-exit check above the froxel step-size fetch.

static const uint _75[74] = { 0u, 2u, 1u, 3u, 0u, 0u, 0u, 1056964608u, 0u, 0u, 0u, 1056964608u, 0u, 0u, 0u, 1056964608u, 1056964608u, 1056964608u, 0u, 1056964608u, 0u, 1056964608u, 0u, 1056964608u, 1056964608u, 1056964608u, 1056964608u, 1056964608u, 0u, 0u, 0u, 3212902400u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u, 3214868480u };

cbuffer UserData : register(b0, space0) { uint4 ud[2]; };   // ud[1].x table 0, .y table 1, .w Other(260)

ByteAddressBuffer table_lists : register(t252, space1);
ByteAddressBuffer view_shifts : register(t253, space1);

SamplerState samp0 : register(s0, space0);
SamplerState samp1 : register(s1, space0);
SamplerState samp2 : register(s2, space0);
SamplerState samp3 : register(s3, space0);
SamplerState samp4 : register(s4, space0);
SamplerState samp5 : register(s5, space0);
SamplerComparisonState samp6 : register(s6, space0);

ByteAddressBuffer heap_bab(uint i) { ByteAddressBuffer r = ResourceDescriptorHeap[i]; return r; }
Buffer<float4> heap_buf(uint i) { Buffer<float4> r = ResourceDescriptorHeap[i]; return r; }
Texture2D<float4> heap_tex2d(uint i) { Texture2D<float4> r = ResourceDescriptorHeap[i]; return r; }
Texture2DArray<float4> heap_tex2darr(uint i) { Texture2DArray<float4> r = ResourceDescriptorHeap[i]; return r; }
Texture3D<float4> heap_tex3d(uint i) { Texture3D<float4> r = ResourceDescriptorHeap[i]; return r; }
Texture1D<float4> heap_tex1d(uint i) { Texture1D<float4> r = ResourceDescriptorHeap[i]; return r; }
RWTexture3D<float4> heap_rwtex3d(uint i) { RWTexture3D<float4> r = ResourceDescriptorHeap[i]; return r; }
RWTexture2D<float4> heap_rwtex2d(uint i) { RWTexture2D<float4> r = ResourceDescriptorHeap[i]; return r; }

// Exact AMD/console scalar ops matching the translation.
float max_zero(float x) { return x > 0.0f ? x : 0.0f; }

float v_max(float a, float b)
{
    uint ia = asuint(a);
    uint ib = asuint(b);
    return (((ia | ib) & 2147483647u) == 0u) ? asfloat(ia & ib) : max(a, b);
}

float v_min(float a, float b)
{
    uint ia = asuint(a);
    uint ib = asuint(b);
    return (((ia | ib) & 2147483647u) == 0u) ? asfloat(ia | ib) : min(a, b);
}

float v_mul_legacy(float a, float b)
{
    return ((a == 0.0f) || (b == 0.0f)) ? 0.0f : (a * b);
}

// Exact when b is provably nonzero (neither +0.0f nor -0.0f).
float v_mul_legacy_nz(float a, float b)
{
    return (a == 0.0f) ? 0.0f : (a * b);
}

float v_mul_lit(float x, float k)
{
    return (x == 0.0f) ? 0.0f : (k * x);
}

float fix_inf_abs(float x)
{
    uint bits = asuint(x);
    return ((bits & 2147483647u) == 2139095040u) ? asfloat(2139095040u) : x;
}

// Exact unsigned divide by 3 for n <= 43690 (tile pixel coords are <= 2047).
uint div3_small(uint n)
{
    return (n * 43691u) >> 17u;
}

// Dispatch-uniform table and descriptor helpers (preserving every original bound).
uint table_entry(uint tbl_base, uint byte_off)
{
    uint addr = min((((tbl_base + byte_off) >> 5u) << 2u), 2147483584u);
    return WaveReadLaneFirst(table_lists.Load(addr));
}

uint table_slot(uint tbl_base, uint byte_off)
{
    return min(table_entry(tbl_base, byte_off), 999999u);
}

struct CbvRef
{
    ByteAddressBuffer buf;
    uint base;
};

CbvRef bind_cbv_clamped(uint tbl_base, uint byte_off, uint max_row_off)
{
    uint e = table_entry(tbl_base, byte_off);
    bool is_heap = (e >> 31u) != 0u;
    CbvRef r;
    r.buf = heap_bab(min(is_heap ? 606783u : e, 999999u));
    r.base = is_heap ? min(e << 4u, 2147483584u - max_row_off) : 0u;
    return r;
}

uint cbv_load1(CbvRef c, uint row_off, uint dw)
{
    return c.buf.Load(c.base + (row_off + (dw << 2u)));
}

uint2 cbv_load2(CbvRef c, uint row_off, uint dw)
{
    return c.buf.Load2(c.base + (row_off + (dw << 2u)));
}

uint3 cbv_load3(CbvRef c, uint row_off, uint dw)
{
    return c.buf.Load3(c.base + (row_off + (dw << 2u)));
}

uint4 cbv_load4(CbvRef c, uint row_off)
{
    return c.buf.Load4(c.base + row_off);
}

struct RawRef
{
    ByteAddressBuffer buf;
    uint shift;
};

RawRef bind_raw(uint tbl_base, uint byte_off)
{
    uint e = table_entry(tbl_base, byte_off);
    RawRef r;
    r.buf = heap_bab(min(e, 999999u));
    r.shift = WaveReadLaneFirst(view_shifts.Load(min((min(e, 2097151u) << 2u), 2147483584u)));
    return r;
}

uint raw_load1(RawRef r, uint byte_off)
{
    uint s = byte_off + r.shift;
    return r.buf.Load(min((s < r.shift) ? byte_off : s, 2147483584u) & ~3u);
}

uint2 raw_load2(RawRef r, uint byte_off)
{
    return r.buf.Load2(byte_off + r.shift);
}

uint3 raw_load3(RawRef r, uint byte_off)
{
    return r.buf.Load3(byte_off + r.shift);
}

uint4 raw_load4(RawRef r, uint byte_off)
{
    return r.buf.Load4(byte_off + r.shift);
}

float shadow_edge(float3 p, bool has_z_edge)
{
    // abs() and max_zero() never return -0.0f, so plain max() is bit-exact here.
    float mxy = max(abs(p.x), abs(p.y));
    if (!has_z_edge)
    {
        return mxy;
    }
    // max_zero returns +0 or a positive value. The positive scale preserves +0.
    float ez = 5.000000476837158203125f * max_zero((-0.4000000059604644775390625f) + abs((-0.5f) + p.z));
    return max(ez, mxy);
}

// Exact firstbitlow cascade selection with [loop] so cascades are loaded on demand from cbv_s
// (eliminates both the 24 live ShadowCascades VGPRs across the shadow-compare loop and the
// 24 duplicated CBV loads from unrolled inlined call sites).
void pick_shadow_cascade(
    CbvRef cbv_s,
    float3 q,
    float edge_limit,
    bool k88_one,
    bool has_z_edge,
    out uint cid,
    out float3 coord,
    out float edge)
{
    [loop]
    for (uint c = k88_one ? 0u : 1u; ; c++)
    {
        float3 s = asfloat(cbv_load3(cbv_s, 144u + (c << 4u), 0u));
        float3 b = asfloat(cbv_load3(cbv_s, 208u + (c << 4u), 0u));
        coord = mad(s, q, b);
        edge = shadow_edge(coord, has_z_edge);
        cid = c;
        if ((c == 3u) || (edge_limit > edge))
        {
            break;
        }
    }
}

void pick_shadow_cascade_noedge(
    CbvRef cbv_s,
    float3 q,
    float edge_limit,
    bool k88_one,
    bool has_z_edge,
    out uint cid,
    out float3 coord)
{
    [loop]
    for (uint c = k88_one ? 0u : 1u; ; c++)
    {
        float3 s = asfloat(cbv_load3(cbv_s, 144u + (c << 4u), 0u));
        float3 b = asfloat(cbv_load3(cbv_s, 208u + (c << 4u), 0u));
        coord = mad(s, q, b);
        cid = c;
        if ((c == 3u) || (edge_limit > shadow_edge(coord, has_z_edge)))
        {
            break;
        }
    }
}

static uint3 gl_WorkGroupID;
static uint3 gl_LocalInvocationID;
struct SPIRV_Cross_Input
{
    uint3 gl_WorkGroupID : SV_GroupID;
    uint3 gl_LocalInvocationID : SV_GroupThreadID;
};

void comp_main()
{
    uint4 _88 = ud[1u];
    uint _157 = _88.x;
    uint _96 = _88.y;

    // Bind core dispatch-uniform views once (WaveReadLaneFirst).
    uint2 tl_t1_32_64 = WaveReadLaneFirst(table_lists.Load2(min((((_96 + 32u) >> 5u) << 2u), 2147483584u)));
    RawRef raw_t1_64;
    { uint e = tl_t1_32_64.y; raw_t1_64.buf = heap_bab(min(e, 999999u)); raw_t1_64.shift = WaveReadLaneFirst(view_shifts.Load(min((min(e, 2097151u) << 2u), 2147483584u))); }
    uint2 tl_t0_256_288 = WaveReadLaneFirst(table_lists.Load2(min((((_157 + 256u) >> 5u) << 2u), 2147483584u)));
    RawRef raw_t0_288;
    { uint e = tl_t0_256_288.y; raw_t0_288.buf = heap_bab(min(e, 999999u)); raw_t0_288.shift = WaveReadLaneFirst(view_shifts.Load(min((min(e, 2097151u) << 2u), 2147483584u))); }
    uint3 tl_t0_3168_3232 = WaveReadLaneFirst(table_lists.Load3(min((((_157 + 3168u) >> 5u) << 2u), 2147483584u)));
    CbvRef cbv_t0_3232;
    { uint e = tl_t0_3168_3232.z; bool h = (e >> 31u) != 0u; cbv_t0_3232.buf = heap_bab(min(h ? 606783u : e, 999999u)); cbv_t0_3232.base = h ? min(e << 4u, 2147483584u - 2960u) : 0u; }

    float2 _229 = asfloat(cbv_load2(cbv_t0_3232, 432u, 0u));
    uint _242 = cbv_load1(cbv_t0_3232, 2400u, 3u);
    float2 _253 = asfloat(cbv_load2(cbv_t0_3232, 2416u, 0u));

    uint2 raw_t0_288_900 = raw_load2(raw_t0_288, 900u);
    uint _378 = raw_t0_288_900.x + 4294967295u;
    uint _381 = raw_t0_288_900.y + 4294967295u;

    uint _387 = asuint(heap_buf(min(tl_t1_32_64.x, 999999u)).Load(min((((asuint(_253.x) * asuint(_253.y)) << 2u) + (gl_WorkGroupID.x + _88.w)), 134217727u)).x);
    uint _396 = (((_387 >> 8u) & 255u) << 2u) + gl_LocalInvocationID.y;
    uint _397 = ((_387 << 3u) & 2040u) + gl_LocalInvocationID.x;
    uint _398 = _396 << 1u;
    uint _404 = _397 << 1u;

    uint _418 = div3_small(_397);
    uint _419 = div3_small(_396);
    uint _421 = (_418 << 1u) + _418;
    uint _423 = (_419 << 1u) + _419;
    uint _424 = 1u + _421;
    uint _429 = 2u + _421;
    uint _430 = 1u + _423;
    uint _431 = 2u + _423;

    uint3 tl_t1_128_192 = min(WaveReadLaneFirst(table_lists.Load3(min((((_96 + 128u) >> 5u) << 2u), 2147483584u))), 999999u);
    Texture2D<float4> t_153 = heap_tex2d(tl_t1_128_192.y);
    float2 _425 = t_153.Load(int3(uint2(_421, _423), 0u)).xy;
    float2 _432 = t_153.Load(int3(uint2(_424, _423), 0u)).xy;
    float2 _436 = t_153.Load(int3(uint2(_429, _423), 0u)).xy;
    float2 _440 = t_153.Load(int3(uint2(_421, _430), 0u)).xy;
    float2 _444 = t_153.Load(int3(uint2(_424, _430), 0u)).xy;
    float2 _460 = t_153.Load(int3(uint2(_429, _430), 0u)).xy;
    float2 _456 = t_153.Load(int3(uint2(_421, _431), 0u)).xy;
    float2 _464 = t_153.Load(int3(uint2(_424, _431), 0u)).xy;
    float2 _470 = t_153.Load(int3(uint2(_429, _431), 0u)).xy;

    // Select the pixel's own texel (_399.xy) from the 3x3 cell already loaded (9 loads instead of 10).
    uint cdx = _397 - _421;
    uint cdy = _396 - _423;
    float2 _399 = (cdy == 0u)
        ? ((cdx == 0u) ? _425 : ((cdx == 1u) ? _432 : _436))
        : ((cdy == 1u)
            ? ((cdx == 0u) ? _440 : ((cdx == 1u) ? _444 : _460))
            : ((cdx == 0u) ? _456 : ((cdx == 1u) ? _464 : _470)));

    float _402 = _399.y;
    uint _403 = asuint(_402);
    uint _448 = uint(_399.x);
    bool _450 = 2u == _448;
    bool _451 = 3u == _448;
    uint _455 = (_450 || _451) ? (1u | _398) : _398;
    uint _468 = _451 ? _404 : (((1u == _448) || _450) ? (1u | _404) : _404);

    float _482 = 0.5f + float(_455);
    float _500 = 0.5f + float(_468);
    float _501 = _229.y * _482;
    float _518 = _229.x * _500;

    float cell_max = max_zero(_425.y);
    cell_max = max(cell_max, _432.y);
    cell_max = max(cell_max, _436.y);
    cell_max = max(cell_max, _440.y);
    cell_max = max(cell_max, _444.y);
    cell_max = max(cell_max, _460.y);
    cell_max = max(cell_max, _456.y);
    cell_max = max(cell_max, _464.y);
    cell_max = max(cell_max, _470.y);
    bool _576 = _402 == cell_max;

    // Vectorized loads from raw_t1_64 offsets 16..48 (9 dwords -> 3 loads) and 68..72 (2 dwords -> 1 load).
    float4 rt1_16 = asfloat(raw_load4(raw_t1_64, 16u));
    float4 rt1_32 = asfloat(raw_load4(raw_t1_64, 32u));
    float rt1_48 = asfloat(raw_load1(raw_t1_64, 48u));
    float2 rt1_68 = asfloat(raw_load2(raw_t1_64, 68u));

    float _519 = rt1_68.y * _501;
    float _520 = rt1_68.x * _518;
    uint _521 = uint(_519);
    float _522 = mad(_518, 2.0f, -1.0f);
    uint _525 = uint(_520);
    uint _526 = _521 >> 4u;
    float _553 = mad(_501, -2.0f, 1.0f);

    float _577 = mad(rt1_16.x, _522, mad(_553, rt1_16.y, rt1_16.z));
    float _578 = mad(rt1_16.w, _522, mad(_553, rt1_32.x, rt1_32.y));
    float _579 = mad(rt1_32.z, _522, mad(_553, rt1_32.w, rt1_48));

    uint _675;
    if (0u != (asuint(heap_tex2d(table_slot(_157, 2272u)).Load(int3(uint2((_378 < _525) ? _378 : _525, (_381 < _526) ? _381 : _526), 0u)).x) & (1u << (_521 & 15u))))
    {
        float4 _599 = heap_tex2d(tl_t1_128_192.x).GatherRed(samp0, float2(_518, _501));
        float _613 = v_min(_599.x, _599.y);
        float _620 = v_min(_613, _599.z);
        float _627 = v_min(_620, _599.w);
        if (0.0f < _627)
        {
            float2 rt1_8 = asfloat(raw_load2(raw_t1_64, 8u));
            float _662 = (rt1_8.y + 1.0f) - _627;
            float _663 = 1.0f / _662;
            _675 = asuint(max_zero(v_mul_legacy(rt1_8.x, _663)));
        }
        else
        {
            _675 = 0u;
        }
    }
    else
    {
        _675 = 0u;
    }

    RawRef raw_t0_256;
    { uint e = tl_t0_256_288.x; raw_t0_256.buf = heap_bab(min(e, 999999u)); raw_t0_256.shift = WaveReadLaneFirst(view_shifts.Load(min((min(e, 2097151u) << 2u), 2147483584u))); }
    float4 rt0_592 = asfloat(raw_load4(raw_t0_256, 592u));
    float _748 = rt0_592.x;
    float _757 = rt0_592.y;
    float _766 = rt0_592.z;
    float _775 = rt0_592.w;

    float _696 = _578 * _578;
    bool _697 = _578 == 0.0f;
    float _700 = mad(_579, _579, mad(_577, _577, _696));
    float _704 = v_mul_lit(_700, 4.0f);
    bool _705 = 0.0f == _700;

    uint2 tl_t1_608_640 = WaveReadLaneFirst(table_lists.Load2(min((((_96 + 608u) >> 5u) << 2u), 2147483584u)));
    CbvRef cbv_t1_640;
    { uint e = tl_t1_608_640.y; bool h = (e >> 31u) != 0u; cbv_t1_640.buf = heap_bab(min(h ? 606783u : e, 999999u)); cbv_t1_640.base = h ? min(e << 4u, 2147483584u - 464u) : 0u; }
    float3 _736 = asfloat(cbv_load3(cbv_t1_640, 192u, 0u));
    float _737 = _736.x;
    float _738 = _736.y;
    float _739 = _736.z;

    float3 _801 = asfloat(cbv_load3(cbv_t0_3232, 992u, 0u));
    float _802 = _801.x;
    float _804 = _801.z;
    float3 _819 = asfloat(cbv_load3(cbv_t0_3232, 2320u, 1u));
    uint _821 = asuint(_819.x);
    float _822 = _819.y;
    float _823 = _819.z;

    float _824 = 0.0f - _737;
    float _851 = 0.0f - _738;
    float _854 = 0.0f - _739;

    float _828 = ((-0.0f) - _738) - _775;
    float _830 = ((-0.0f) - _737) - _766;
    float _832 = _822 + ((-0.0f) - _739);
    float _833 = _801.y + _822;
    float _841 = _832 * _832;
    float _861 = mad(_832, _579, mad(_830, _577, (_828 == 0.0f || _697) ? 0.0f : (_828 * _578))) * 2.0f;
    float _862 = (_841 + ((_828 * _828) + (_830 * _830))) - (_833 * _833);
    float _868 = (-0.0f) - v_mul_legacy(_862, _704);
    float _869 = mad(_861, _861, _868);
    bool _873 = _705 ? false : (!(0.0f > _869));
    float _879 = _700 + _700;
    uint _880 = asuint(_879);
    float _883 = 1.0f / asfloat(_873 ? _880 : 3212836864u);
    float _887 = asfloat(_873 ? asuint(sqrt(_869)) : 3212836864u);
    float _894 = asfloat(_873 ? asuint(((-0.0f) - _861) - _887) : asuint(_841));
    float _895 = asfloat(_873 ? asuint(_883) : asuint(_869));
    uint _902 = _873 ? asuint(v_mul_legacy(_894, _895)) : 3212836864u;
    float _903 = asfloat(_873 ? asuint(_887 - _861) : 3212836864u);
    uint _909 = _873 ? asuint(v_mul_legacy(_903, _895)) : 3212836864u;

    CbvRef cbv_t0_3168;
    { uint e = tl_t0_3168_3232.x; bool h = (e >> 31u) != 0u; cbv_t0_3168.buf = heap_bab(min(h ? 606783u : e, 999999u)); cbv_t0_3168.base = h ? min(e << 4u, 2147483584u - 96u) : 0u; }
    float4 _955 = asfloat(cbv_load4(cbv_t0_3168, 32u));
    float _956 = _955.x;

    float _960 = (_854 == 0.0f) ? 0.0f : (0.001000000047497451305389404296875f * _854);
    _960 -= _955.w;
    float _961 = ((_824 == 0.0f) ? 0.0f : (0.001000000047497451305389404296875f * _824)) - _955.y;
    float _962 = ((_851 == 0.0f) ? 0.0f : (0.001000000047497451305389404296875f * _851)) - _955.z;
    float _964 = _956 + _960;
    float _984 = mad(_964, _579, mad(_961, _577, (_962 == 0.0f || _697) ? 0.0f : (_962 * _578))) * 2.0f;
    float _985 = ((_964 * _964) + ((_962 * _962) + (_961 * _961))) - (_956 * _956);
    float _989 = v_mul_legacy(_985, _704);
    uint _990 = asuint(_989);
    float _992 = mad(_984, _984, (-0.0f) - _989);
    bool _996 = _705 ? false : (!(0.0f > _992));
    float _1003 = 1.0f / asfloat(_996 ? _880 : 3296329728u);
    float _1007 = asfloat(_996 ? asuint(sqrt(_992)) : _990);
    uint _1010 = _996 ? asuint(((-0.0f) - _984) - _1007) : asuint(_992);
    float _1014 = asfloat(_996 ? asuint(_1007 - _984) : _990);
    float _1015 = asfloat(_996 ? asuint(_1003) : 3296329728u);
    uint _1022 = _996 ? asuint(v_mul_legacy(_1014, _1015)) : _990;
    float _1023 = asfloat(_1010);
    uint _1034 = _996 ? asuint(1000.0f * asfloat(_1022)) : 3296329728u;
    uint _1038 = _996 ? asuint(1000.0f * asfloat(_996 ? asuint(v_mul_legacy(_1023, _1015)) : asuint(_962))) : 3296329728u;
    float _1039 = asfloat(_1038);
    float _1041 = asfloat(_1034);
    bool _1044 = (0.0f < _1039) ? (!(0.0f < _1041)) : true;
    uint _1089;
    uint _1090;
    float rt1_56 = 0.0f;
    if (_1044)
    {
        _1089 = _1022;
        _1090 = _1038;
    }
    else
    {
        rt1_56 = asfloat(raw_load1(raw_t1_64, 56u));
        bool _1070 = rt1_56 < _402;
        float _1076 = v_min(_402, _1039);
        _1089 = _1070 ? asuint(v_min(_1076, _1041)) : _1022;
        _1090 = (!_1070) ? 1u : 0u;
    }
    bool _1092 = 0u != (_1044 ? 1u : _1090);
    float _1093 = asfloat(_902);
    float _1094 = asfloat(_909);
    uint _1103 = _1092 ? asuint(v_max(_1093, _1094)) : _1010;
    uint _1118 = _1092 ? (((0.0f < _1094) || (0.0f < _1093)) ? asuint(v_min(_402, asfloat(_1103))) : 0u) : _1089;

    CbvRef cbv_t0_3200;
    { uint e = tl_t0_3168_3232.y; bool h = (e >> 31u) != 0u; cbv_t0_3200.buf = heap_bab(min(h ? 606783u : e, 999999u)); cbv_t0_3200.base = h ? min(e << 4u, 2147483584u) : 0u; }
    float2 _1145 = asfloat(cbv_load2(cbv_t0_3200, 0u, 2u));
    float2 _1180 = asfloat(cbv_load2(cbv_t0_3232, 2048u, 2u));
    float _1181 = _1180.x;
    float _1183 = _1180.y;
    float _1191 = v_min(_1181, asfloat(_1118));
    uint _1193 = uint(int(asfloat(cbv_load1(cbv_t0_3232, 1200u, 0u))));
    uint _1232 = _1193 & 1073741823u;
    float _1249 = heap_tex2d(tl_t1_128_192.z).Load(int3(uint2(uint(v_mul_legacy(_1145.x, _518)), uint(v_mul_legacy(_1145.y, _501))), 0u)).x;
    // Integer conversion can only produce +0 for zero, so a positive scale needs no zero fixup.
    float _1250 = float(int(_75[(_1232 > 73u) ? 73u : _1232]));
    float _1260 = frac((0.25f * _1250) + heap_tex2darr(table_slot(_157, 2400u)).Load(int4(uint3(63u & _468, 63u & _455, 0u), 0u)).x);
    float _1262 = (_1260 >= 1.0f) ? 0.999999940395355224609375f : _1260;

    uint _1283;
    uint _1284;
    if ((_242 & 512u) == 0u)
    {
        _1283 = 4294967295u;
        _1284 = 0u;
    }
    else
    {
        uint _1279 = asuint(heap_tex2d(table_slot(_96, 256u)).Load(int3(uint2(_397, _396), 0u)).x);
        _1283 = _1279;
        _1284 = uint(4294967295u != _1279);
    }

    float _1285 = asfloat(_675);
    bool _1286 = _1285 <= _1191;
    float2 _1310 = asfloat(cbv_load2(cbv_t0_3232, 1040u, 2u));
    float _1311 = _1310.x;
    float _1312 = _1310.y;
    bool _1313 = _1311 < 1.0f;

    // Load raw_t0_192 (dwords 0, 1, 2) once for both march loop and post-march tail (drops handle from loop).
    RawRef raw_t0_192 = bind_raw(_157, 192u);
    float3 rt0_192 = asfloat(raw_load3(raw_t0_192, 0u));

    uint _7926;
    uint _7927;
    uint _7928;
    uint _7929;
    uint _7930;
    uint _7931;
    uint _7932;
    uint _7933;
    uint _7934;
    uint _7935;
    uint _7936;
    uint _7937;
    uint _7938;
    uint _7939;
    bool _7940_b;
    uint _7941;
    uint _7942;
    uint _7943;
    uint _7944;
    uint _7945;
    uint _7946;
    bool _9036;

    // Shared slice-write parameters (hoisted for both march and post-march slice loops).
    float p_7825 = 0.0f;
    float p_7835 = 0.0f;
    bool p_7852 = false;
    bool have_slice_params = false;
    uint last_slice = 0u;
    uint s_rw_384 = 0u;
    uint s_rw_352 = 0u;

    if (_1286 ? (!_1313) : true)
    {
        _7926 = 0u;
        _7927 = 0u;
        _7928 = 0u;
        _7929 = 0u;
        _7930 = 0u;
        _7931 = 0u;
        _7932 = 0u;
        _7933 = 0u;
        _7934 = 0u;
        _7935 = _675;
        _7936 = 1065353216u;
        _7937 = 1065353216u;
        _7938 = 1065353216u;
        _7939 = 0u;
        _7940_b = false;
        _7941 = 1065353216u;
        _7942 = 1065353216u;
        _7943 = _675;
        _7944 = 1065353216u;
        _7945 = 0u;
        _7946 = 0u;
        _9036 = true;
    }
    else
    {
        // Note: inside this branch _1286 && _1313 is guaranteed true.
        float _1316 = rsqrt(_700);
        float _1333 = v_mul_legacy(_1316, _578);
        float _1337 = v_mul_legacy(_1316, _577);
        float _1341 = v_mul_legacy(_1316, _579);

        float2 _1364 = asfloat(cbv_load2(cbv_t0_3232, 1136u, 0u));
        float3 _1382 = asfloat(cbv_load3(cbv_t0_3232, 1168u, 0u));
        float _1383 = _1382.x;
        float _1384 = _1382.y;
        float _1385 = _1382.z;
        float3 _1399 = asfloat(cbv_load3(cbv_t0_3232, 2448u, 0u));
        float _1400 = _1399.x;
        float _1401 = _1399.y;
        float _1402 = _1399.z;
        float _1409 = mad(_1385, _1341, mad(_1383, _1337, v_mul_legacy(_1384, _1333)));
        float _1419 = clamp(_1409, -1.0f, 1.0f);
        float _1420 = abs(_1419);
        float _1427 = _1419 + _1419;
        float _1430 = sqrt(1.0f - _1420);
        float _1431 = mad(_1419, _1419, 1.0f);
        float _1432 = mad(_1420, mad(_1420, mad(_1420, -0.0187292993068695068359375f, 0.074261002242565155029296875f), -0.212114393711090087890625f), 1.570728778839111328125f);
        uint _1437 = asuint(mad((-0.0f) - _1430, _1432, 3.1415927410125732421875f));
        uint _1439 = asuint(_1430 * _1432);
        bool _1444 = 0.0f < _1419;

        float4 _1464 = asfloat(cbv_load4(cbv_t0_3232, 2560u));
        float _1465 = _1464.x;
        float _1466 = _1464.y;
        float _1467 = _1464.z;
        float _1468 = _1464.w;
        float _1490 = asfloat(cbv_load1(cbv_t0_3168, 96u, 3u));
        float _1491 = asfloat((!(_1420 >= 0.0f)) ? _1437 : _1439);
        uint3 tl_t0_1088_1152 = min(WaveReadLaneFirst(table_lists.Load3(min((((_157 + 1088u) >> 5u) << 2u), 2147483584u))), 999999u);
        uint s_t0_1088 = tl_t0_1088_1152.x;
        uint s_t0_1120 = tl_t0_1088_1152.y;
        float3 _1500 = heap_tex2d(s_t0_1088).SampleLevel(samp0, float2(asfloat(_1444 ? 1054867456u : 1058013184u), saturate(_1491 * 2.86478900909423828125f)), 0.0f).xyz;
        float _1507 = _1465 * _1465;
        float _1510 = _1490 * _1490;
        float _1511 = 1.0f + _1507;
        float _1512 = 1.0f + _1510;
        float _1513 = 1.0f - _1507;
        float _1514 = (-0.0f) - _1427;
        float _1517 = 2.0f + _1510;
        float _1518 = 1.0f - _1510;
        float _1520 = log2(mad(_1465, _1514, _1511));
        float _1524 = v_mul_lit(_1518, 0.119366206228733062744140625f);
        float _1528 = log2(mad(_1514, _1490, _1512));
        float _1530 = (-0.52359879016876220703125f) + asfloat((!((-0.0f) >= _1419)) ? _1437 : _1439);
        float _1536 = 1.0f / _1517;
        float _1541 = saturate(_1530 * 1.90985929965972900390625f);
        float _1551 = v_mul_legacy(_1524, _1536);
        float _1552 = 1.0f / exp2(_1520 * 1.5f);
        float _1557 = v_mul_legacy(_1551, _1431);
        float _1559 = 1.0f / exp2(_1528 * 1.5f);
        float _1562 = _1431 * 0.0596831031143665313720703125f;
        float _1567 = v_mul_legacy(_1513, _1552);
        float _1571 = _1567 * 0.079577468335628509521484375f;
        float _1576 = v_mul_legacy(_1557, _1559);
        float _1581 = v_mul_legacy(_1466, _1571);
        float _1582 = _1444 ? _1364.x : _1364.y;
        float _1587 = v_mul_legacy(_1582, _1500.z);
        float _1591 = v_mul_legacy(_1582, _1500.y);
        float _1595 = v_mul_legacy(_1582, _1500.x);

        // Hoist unconditional march-loop dispatch-uniform constants, handles, and reciprocals.
        float p_1744 = asfloat(cbv_load1(cbv_t0_3168, 80u, 0u)) - _956;
        bool p_1744_nan = (asuint(p_1744) & 2147483647u) > 2139095040u;
        float p_7186 = asfloat(raw_load1(raw_t0_288, 1224u));
        bool p_7243 = (asuint(p_7186) & 2147483647u) > 2139095040u;
        float p_6437 = rt0_192.x;
        float p_6148 = rt0_192.z;
        float inv_802 = 1.0f / _802;
        float inv_1312 = 1.0f / _1312;
        float inv_k130 = 1.0f / asfloat(cbv_load1(cbv_t0_3232, 2208u, 2u));
        float4 k_6941_6945 = asfloat(cbv_load4(cbv_t0_3232, 2256u));
        float2 k_6941_xy = k_6941_6945.xy;
        float2 k_6944_6945 = k_6941_6945.zw;
        float k_7083_h = (k_6944_6945.x == (-1.0f)) ? 0.0f : (1.0f / (1.0f - k_6944_6945.y));
        CbvRef cbv_t1_608;
        { uint e = tl_t1_608_640.x; bool h = (e >> 31u) != 0u; cbv_t1_608.buf = heap_bab(min(h ? 606783u : e, 999999u)); cbv_t1_608.base = h ? min(e << 4u, 2147483584u - 560u) : 0u; }
        bool k_3863 = cbv_load1(cbv_t1_608, 48u, 3u) == 0u;

        // Hoist raw_t0_352 fields (drops raw_t0_352 handle and shift from the march loop).
        RawRef raw_t0_352 = bind_raw(_157, 352u);
        float p_6376 = asfloat(raw_load1(raw_t0_352, 240u));
        float3 rt0_352_144 = asfloat(raw_load3(raw_t0_352, 144u));
        float p_6462 = 1.0f / float(raw_load1(raw_t0_256, 1012u));

        // Hoist all remaining in-loop texture slots (0 WaveReadLaneFirst inside the main loop).
        uint2 tl_t0_768_800 = min(WaveReadLaneFirst(table_lists.Load2(min((((_157 + 768u) >> 5u) << 2u), 2147483584u))), 999999u);
        uint s_768 = tl_t0_768_800.x;
        uint s_800 = tl_t0_768_800.y;
        uint2 tl_t0_1344_1376 = min(WaveReadLaneFirst(table_lists.Load2(min((((_157 + 1344u) >> 5u) << 2u), 2147483584u))), 999999u);
        uint s_1344 = tl_t0_1344_1376.x;
        uint s_t0_1376 = tl_t0_1344_1376.y;
        uint s_1696 = table_slot(_157, 1696u);
        uint s_2048 = table_slot(_157, 2048u);

        uint s_vol0 = table_slot(_157, 2784u);
        uint s_vol1 = table_slot(_157, 1280u);
        uint2 tl_t0_2528_2560 = min(WaveReadLaneFirst(table_lists.Load2(min((((_157 + 2528u) >> 5u) << 2u), 2147483584u))), 999999u);
        uint s_2528 = tl_t0_2528_2560.x;
        uint s_vol2 = tl_t0_2528_2560.y;
        uint s_vol3 = table_slot(_157, 2944u);
        uint s_vol4 = table_slot(_157, 2656u);
        uint2 tl_t0_992_1024 = min(WaveReadLaneFirst(table_lists.Load2(min((((_157 + 992u) >> 5u) << 2u), 2147483584u))), 999999u);
        uint s_6226 = tl_t0_992_1024.x;
        uint s_2720 = tl_t0_992_1024.y;
        uint s_6232 = tl_t0_1088_1152.z;
        uint2 tl_t0_2848_2880 = min(WaveReadLaneFirst(table_lists.Load2(min((((_157 + 2848u) >> 5u) << 2u), 2147483584u))), 999999u);
        uint s_6267 = tl_t0_2848_2880.x;
        uint s_2880 = tl_t0_2848_2880.y;
        uint2 tl_t0_2112_2144 = min(WaveReadLaneFirst(table_lists.Load2(min((((_157 + 2112u) >> 5u) << 2u), 2147483584u))), 999999u);
        uint s_6902 = tl_t0_2112_2144.x;
        uint s_2144 = tl_t0_2112_2144.y;

        // Hoist sun-shadow loop-invariant parameters (only computed when !k_3863).
        float k_3999 = 0.0f;
        float k_4118 = 0.0f;
        bool k_4116 = false;
        bool k88_one = false;
        float s_step_slope = 0.0f;
        float s_step_base = 0.0f;
        uint s_t0_640 = 0u;
        uint s_1600 = 0u;
        if (!k_3863)
        {
            RawRef raw_t1_0 = bind_raw(_96, 0u);
            float3 sun_raw = asfloat(raw_load3(raw_t1_0, 272u));
            float sun_x = (-0.0f) - sun_raw.x;
            float sun_y = (-0.0f) - sun_raw.y;
            float sun_z = (-0.0f) - sun_raw.z;
            float cos_sun = mad(_1341, sun_z, mad(_1337, sun_x, v_mul_legacy(_1333, sun_y)));
            float ang = (-0.0f) - mad(mad(cos_sun * cos_sun, -0.698131024837493896484375f, -0.872663974761962890625f), cos_sun, 1.57079637050628662109375f);
            float ang_n = saturate(v_mul_lit(ang, 0.3183098733425140380859375f) + 1.0f);
            float k_4016 = asfloat(cbv_load1(cbv_t0_3232, 2848u, 1u)) + (-2.0f);
            s_step_slope = mad((-0.0f) - ang_n, k_4016, -1.0f);
            s_step_base = mad(ang_n, k_4016, 2.0f);
            k_3999 = asfloat(cbv_load1(cbv_t1_608, 368u, 2u));
            k_4118 = 0.5f - (k_3999 + k_3999);
            k_4116 = cbv_load1(cbv_t1_608, 448u, 1u) != 0u;
            k88_one = raw_load1(raw_t0_288, 1324u) == 1065353216u;
            s_t0_640 = table_slot(_157, 640u);
            s_1600 = table_slot(_157, 1600u);
        }

        // Hoist cloud/height-shadow invariant values.
        float k_11 = asfloat(raw_load1(raw_t0_288, 1756u));
        float inv_2472 = 1.0f / (1.0000000116860974230803549289703e-07f + asfloat(cbv_load1(cbv_t0_3232, 2672u, 3u)));
        float2 p_2892 = asfloat(cbv_load2(cbv_t0_3232, 2736u, 0u));
        float p_2893 = p_2892.x;
        float p_2892_y = p_2892.y;
        float p_3029 = fix_inf_abs(1.0f / ((-0.0f) - p_2893));

        // Hoist rwtex3d handles and slice-index conversion constants when _576.
        if (_576)
        {
            p_7825 = v_mul_lit(_748, 68.0f);
            p_7835 = 1.0f / asfloat(raw_load1(raw_t0_256, 576u));
            p_7852 = p_7825 == 0.0f;
            have_slice_params = true;
            float z0_log = log2(mad(0.0f, _757, 1.0f));
            last_slice = uint(int((p_7852 || (z0_log == 0.0f)) ? 0.0f : (p_7825 * z0_log)));
            uint2 tl_rw_352_384 = min(WaveReadLaneFirst(table_lists.Load2(min((((_96 + 352u) >> 5u) << 2u), 2147483584u))), 999999u);
            s_rw_352 = tl_rw_352_384.x;
            s_rw_384 = tl_rw_352_384.y;
        }

        uint _1599;
        uint _1603;
        uint _1605;
        uint _1607;
        uint _1609;
        uint _1611;
        uint _1613;
        uint _1615;
        uint _1623;
        uint _1626;
        uint _1628;
        uint _1630;
        uint _1617;
        uint _1619;
        uint _1621;
        uint _1633;
        bool _1635_b = false;
        uint _1637;
        uint _1639;
        uint _1641;
        bool _9038;

        // Redundant _1600 float counter, dead _1647/_1648, and always-zero _1634 phi eliminated.
        uint _1598 = 0u;
        uint _1602 = 0u;
        uint _1604 = 0u;
        uint _1606 = 0u;
        uint _1610 = 0u;
        uint _1612 = 0u;
        uint _1614 = 0u;
        uint _1616 = 0u;
        uint _1618 = 0u;
        uint _1620 = 0u;
        uint _1622 = _675;
        uint _1624 = 1065353216u;
        uint _1627 = 1065353216u;
        uint _1629 = 1065353216u;
        uint _1631 = _675;
        uint _1632 = 0u;
        uint _1636 = 1065353216u;
        uint _1638 = 1065353216u;
        uint _1640 = 1065353216u;
        uint _1642 = _821;
        uint _1644 = 1036831949u;

        for (;;)
        {
            float _1649 = asfloat(_1631);
            float _1650 = _1191 - _1649;
            float _1660 = max(0.00999999977648258209228515625f, _1650);
            float _1668 = min(asfloat(_1644), _1660);
            uint _1669 = asuint(_1668);
            float _1670 = mad(_1668, _1262, _1649);
            float _1677 = v_min(_1670, _1191);
            float _1678 = mad(_1677, _578, 0.0f - _738);
            float _1679 = mad(_1677, _577, 0.0f - _737);
            float _1680 = mad(_1677, _579, 0.0f - _739);
            float _7271 = _1668 + _1649;

            // Shadow block moved ahead of 5x tex3d samples and scattering math so only 3+1 values
            // (shadow_rgb, shadow_valid) stay live across the rest of the loop instead of ~45+.
            bool shadow_valid = false;
            float3 shadow_rgb = 0.0f.xxx;
            if ((!k_3863) && (_1467 > _1670))
            {
                Texture2D<float4> t_shadow_cmp = heap_tex2d(s_t0_640);
                float3 r0 = asfloat(cbv_load3(cbv_t1_608, 0u, 0u));
                float3 r1 = asfloat(cbv_load3(cbv_t1_608, 16u, 0u));
                float3 r2 = asfloat(cbv_load3(cbv_t1_608, 32u, 0u));
                float3 q_base = float3(
                    mad(r2.x, _739 + _1680, mad(r1.x, _738 + _1678, v_mul_legacy(r0.x, _737 + _1679))),
                    mad(r2.y, _739 + _1680, mad(r1.y, _738 + _1678, v_mul_legacy(r0.y, _737 + _1679))),
                    mad(r2.z, _739 + _1680, mad(r1.z, _738 + _1678, v_mul_legacy(r0.z, _737 + _1679))));
                float _4087 = (-16.0f) + _1649;
                float _4142 = max(1.0f, round(mad(s_step_slope, saturate(_4087 * 0.071428574621677398681640625f), s_step_base)));

                if (1.0f < _4142)
                {
                    float _4558 = 1.0f / _4142;
                    float _4561 = _737 + mad(_1649, _577, 0.0f - _737);
                    float _4563 = _738 + mad(_1649, _578, 0.0f - _738);
                    float _4582 = _739 + mad(_1649, _579, 0.0f - _739);
                    float3 q0 = float3(
                        mad(r2.x, _4582, mad(r1.x, _4563, v_mul_legacy(r0.x, _4561))),
                        mad(r2.y, _4582, mad(r1.y, _4563, v_mul_legacy(r0.y, _4561))),
                        mad(r2.z, _4582, mad(r1.z, _4563, v_mul_legacy(r0.z, _4561))));
                    float _4564 = _737 + mad(_7271, _577, 0.0f - _737);
                    float _4565 = _738 + mad(_7271, _578, 0.0f - _738);
                    float _4583 = _739 + mad(_7271, _579, 0.0f - _739);
                    float3 q1 = float3(
                        mad(r2.x, _4583, mad(r1.x, _4565, v_mul_legacy(r0.x, _4564))),
                        mad(r2.y, _4583, mad(r1.y, _4565, v_mul_legacy(r0.y, _4564))),
                        mad(r2.z, _4583, mad(r1.z, _4565, v_mul_legacy(r0.z, _4564))));
                    float3 dq = q1 - q0;
                    float _4588 = v_mul_legacy(_1262, _4558);
                    float _4629 = ((-1.0f) + _1262) + _4142;
                    float _4638 = v_mul_legacy(_4629, _4558);
                    float3 qs = mad(_4588, dq, q0);
                    float3 qe = mad(_4638, dq, q0);

                    uint cid_s;
                    float3 ps;
                    float es;
                    pick_shadow_cascade(cbv_t1_608, qs, k_4118, k88_one, k_4116, cid_s, ps, es);
                    float _5303 = ps.z;
                    if ((!(1.0f < _5303)) && (!(0.0f > _5303)) && (abs(es) <= 0.5f))
                    {
                        float _5408 = (-1.0f) + _4142;
                        if (_5408 > 4097.0f)
                        {
                            _9038 = false;
                            break;
                        }
                        uint cid_e;
                        float3 pe;
                        pick_shadow_cascade_noedge(cbv_t1_608, qe, k_4118, k88_one, k_4116, cid_e, pe);

                        uint c_base_id;
                        float3 c_base_p;
                        float c_base_edge;
                        pick_shadow_cascade(cbv_t1_608, q_base, k_4118, k88_one, k_4116, c_base_id, c_base_p, c_base_edge);
                        float _4500 = c_base_p.z;
                        float _4504 = 0.5f + c_base_p.x;
                        float _4508 = ((0.5f + float(int(c_base_id))) + c_base_p.y) * 0.25f;

                        float3 _5393 = 1.0f.xxx;
                        if (heap_tex2d(s_1600).SampleLevel(samp5, float2(_4504, _4508), 0.0f).x < _4500)
                        {
                            _5393 = heap_tex2d(s_1344).SampleLevel(samp0, float2(_4504, _4508), 0.0f).xyz;
                        }
                        float _5016 = (0.5f + float(int(cid_s))) + ps.y;
                        float _5020 = 0.5f + ps.x;
                        float _5035 = _5016 * 0.25f;
                        float _5328 = (0.5f + float(int(cid_e))) + pe.y;
                        float _5331 = 0.5f + pe.x;
                        float _5334 = _5328 * 0.25f;
                        float shadow_sum = t_shadow_cmp.SampleCmpLevelZero(samp6, float2(_5020, _5035), _5303);
                        if (1.0f < _5408)
                        {
                            float inv_5408 = 1.0f / _5408;
                            float step_f = 1.0f;
                            if (cid_s == cid_e)
                            {
                                float du = _5331 - _5020;
                                float dv = (_5328 - _5016) * 0.25f;
                                float dz = pe.z - _5303;
                                for (;;)
                                {
                                    float t = step_f * inv_5408;
                                    float next_f = 1.0f + step_f;
                                    shadow_sum = t_shadow_cmp.SampleCmpLevelZero(samp6, float2(mad(t, du, _5020), mad(dv, t, _5035)), mad(t, dz, _5303)) + shadow_sum;
                                    if (next_f >= _5408)
                                    {
                                        break;
                                    }
                                    step_f = next_f;
                                }
                            }
                            else
                            {
                                float span_t = v_mul_legacy(_4629 - _1262, _4558);
                                float3 step_q = float3(
                                    v_mul_legacy(dq.x, span_t),
                                    v_mul_legacy(dq.y, span_t),
                                    v_mul_legacy(dq.z, span_t));
                                for (;;)
                                {
                                    float t = step_f * inv_5408;
                                    float3 qi = mad(t, step_q, qs);
                                    uint ci;
                                    float3 pi;
                                    pick_shadow_cascade_noedge(cbv_t1_608, qi, k_4118, k88_one, k_4116, ci, pi);
                                    float next_f = 1.0f + step_f;
                                    float v_raw = (0.5f + float(int(ci))) + pi.y;
                                    shadow_sum = t_shadow_cmp.SampleCmpLevelZero(samp6, float2(0.5f + pi.x, v_raw * 0.25f), pi.z) + shadow_sum;
                                    if (next_f >= _5408)
                                    {
                                        break;
                                    }
                                    step_f = next_f;
                                }
                            }
                        }
                        float _5914 = t_shadow_cmp.SampleCmpLevelZero(samp6, float2(_5331, _5334), pe.z) + shadow_sum;
                        float _5921 = v_mul_legacy(_5914, _4558);
                        shadow_rgb = float3(
                            v_mul_legacy(_5921, _5393.x),
                            v_mul_legacy(_5921, _5393.y),
                            v_mul_legacy(_5921, _5393.z));
                        shadow_valid = true;
                    }
                }
                else
                {
                    uint c_base_id;
                    float3 c_base_p;
                    float c_base_edge;
                    pick_shadow_cascade(cbv_t1_608, q_base, k_4118, k88_one, k_4116, c_base_id, c_base_p, c_base_edge);
                    float _4500 = c_base_p.z;
                    if ((!(0.0f > _4500)) && (!(1.0f < _4500)) && (abs(c_base_edge) <= 0.5f))
                    {
                        float _4504 = 0.5f + c_base_p.x;
                        float _4508 = ((0.5f + float(int(c_base_id))) + c_base_p.y) * 0.25f;
                        float2 _5994 = heap_tex2d(s_2144).SampleLevel(samp5, float2(_4504, _4508), 0.0f).xy;
                        if (_4500 <= _5994.y)
                        {
                            float3 _6037 = 1.0f.xxx;
                            if (heap_tex2d(s_1600).SampleLevel(samp5, float2(_4504, _4508), 0.0f).x < _4500)
                            {
                                _6037 = heap_tex2d(s_1344).SampleLevel(samp0, float2(_4504, _4508), 0.0f).xyz;
                            }
                            if (_4500 >= _5994.x)
                            {
                                float _6058 = t_shadow_cmp.SampleCmpLevelZero(samp6, float2(_4504, _4508), _4500);
                                shadow_rgb = float3(
                                    v_mul_legacy(_6058, _6037.x),
                                    v_mul_legacy(_6058, _6037.y),
                                    v_mul_legacy(_6058, _6037.z));
                            }
                            else
                            {
                                shadow_rgb = _6037;
                            }
                        }
                        else
                        {
                            shadow_rgb = 0.0f.xxx;
                        }
                        shadow_valid = true;
                    }
                }
            }

            float _1681 = _1678 - _775;
            float _1682 = _1679 - _766;
            float _1683 = _822 + _1680;
            float _1686 = (_1678 == 0.0f) ? 0.0f : (0.001000000047497451305389404296875f * _1678);
            float _1690 = (_1679 == 0.0f) ? 0.0f : (0.001000000047497451305389404296875f * _1679);
            float _1695 = mad(0.001000000047497451305389404296875f, _1680, _956);
            float _1705 = sqrt(mad(_1683, _1683, mad(_1682, _1682, _1681 * _1681)));
            float _1707 = sqrt(mad(_1695, _1695, mad(_1690, _1690, _1686 * _1686)));
            float _1708 = _1705 - _822;
            float _1715 = saturate(v_mul_legacy(_1708 - _802, _804));

            float _1856;
            float _1861;
            float _1878;
            if ((0.0500000007450580596923828125f + _956) >= _1707)
            {
                float _1718 = _1707 - _956;
                float _1720 = 1.0f / _1707;
                float _1724 = v_mul_legacy(_1686, _1720);
                float _1746 = min(_1718, 0.0500000007450580596923828125f);
                float _1760 = v_mul_legacy(_1690, _1720);
                float _1764 = v_mul_legacy(_1695, _1720);
                float _1765 = _956 + ((((asuint(_1718) & 2147483647u) > 2139095040u) || p_1744_nan) ? min(_1746, p_1744) : max(_1746, min(max(_1718, 0.0500000007450580596923828125f), p_1744)));
                _1878 = v_mul_legacy(_1765, _1764);
                _1861 = v_mul_legacy(_1765, _1760);
                _1856 = v_mul_legacy(_1765, _1724);
            }
            else
            {
                _1878 = _1695;
                _1861 = _1690;
                _1856 = _1686;
            }

            float _1855 = sqrt(v_mul_legacy(_1183, _1677));
            float3 uvw = float3(_518, _501, _1855);
            float3 _1866 = heap_tex3d(s_vol0).SampleLevel(samp1, uvw, 0.0f).xyz;
            float3 _1872 = heap_tex3d(s_vol1).SampleLevel(samp1, uvw, 0.0f).xyz;
            float3 _1881 = heap_tex3d(s_vol2).SampleLevel(samp1, uvw, 0.0f).xyz;
            float3 _1887 = heap_tex3d(s_vol3).SampleLevel(samp1, uvw, 0.0f).xyz;
            float3 _1893 = heap_tex3d(s_vol4).SampleLevel(samp1, uvw, 0.0f).xyz;

            float _1879 = mad(_1385, _1878, mad(_1383, _1861, v_mul_legacy(_1384, _1856)));
            float _1898 = (-0.0f) - _1879;
            float _1899 = mad(_1898, _1384, _1856);
            float _1900 = mad(_1898, _1383, _1861);
            float _1901 = mad(_1898, _1385, _1878);
            float _1968 = (0.0f < _1879) ? 1.0f : 0.0f;
            float _1979 = max(_1968, saturate((1.0f - _956) + sqrt(mad(_1901, _1901, mad(_1900, _1900, _1899 * _1899)))));

            float3 k_1935 = asfloat(cbv_load3(cbv_t0_3232, 176u, 1u));
            float3 k_1963 = asfloat(cbv_load3(cbv_t0_3232, 224u, 0u));
            float _1984 = saturate(v_mul_legacy(k_1963.x, _1677));
            float _1991 = v_mul_legacy(k_1935.z, k_1935.y - _1984);

            // Split flattened _2019 dual-fdiv into exact single-fdiv branches.
            float _2093;
            if (k_1935.y > _1984)
            {
                float _2035 = 1.0f / (_1991 + _1984);
                _2093 = v_mul_legacy(v_mul_legacy(k_1935.y, _1984), _2035);
            }
            else
            {
                float _2045 = 1.00000095367431640625f - _1984;
                float _2056 = _2045 - _1991;
                float _2069 = 1.0f / _2056;
                _2093 = mad(v_mul_legacy(1.0f - k_1935.y, (-1.0f) + _1984), _2069, 1.0f);
            }

            float _2105 = mad((k_1935.x - 1.0f), saturate(_2093), 1.0f) * 9.9999997473787516355514526367188e-05f;
            float2 p_1948 = asfloat(cbv_load2(cbv_t0_3232, 192u, 0u));
            float3 p_2158 = asfloat(cbv_load3(cbv_t0_3232, 2592u, 0u));
            float _2163 = mad(p_1948.y - p_1948.x, saturate(mad(_1705, k_1963.y, k_1963.z)), p_1948.x);
            float _2164 = v_mul_legacy(_1872.x, _1576) + v_mul_legacy(_1866.x, _1562);
            float _2165 = v_mul_legacy(_1872.y, _1576) + v_mul_legacy(_1866.y, _1562);
            float _2166 = v_mul_legacy(_1872.z, _1576) + v_mul_legacy(_1866.z, _1562);
            float _2171 = v_mul_legacy(_2105, _2163);
            float _2172 = mad(_2164, _1979, _1893.x);
            float _2173 = mad(_2165, _1979, _1893.y);
            float _2174 = mad(_2166, _1979, _1893.z);
            float _2179 = v_mul_legacy(_2171, _1881.y);
            float _2184 = v_mul_legacy(_2171, _1881.x);
            float _2189 = v_mul_legacy(_2171, _1881.z);
            float _2195 = v_mul_legacy(p_2158.y, _2173);
            float _2200 = v_mul_legacy(p_2158.z, _2174);
            float _2205 = v_mul_legacy(p_2158.x, _2172);
            float _2220 = v_max(v_max(_2184, _2179), _2189);
            float _2224 = v_mul_legacy(_2195, _2171);
            float _2228 = v_mul_legacy(_2200, _2171);
            float _2232 = v_mul_legacy(_2205, _2171);
            float _2236 = v_mul_legacy(_2171, _1887.z);
            float _2241 = v_mul_legacy(_2171, _1887.y);
            float _2246 = v_mul_legacy(_2171, _1887.x);

            float _2646;
            float _2647;
            float _2648;
            float _2649;
            bool lit_cloud;
            float _2651;
            float _2652;
            float _2653;
            float _2654;
            float _2655;
            float _2656;
            float _2657;
            float _2658;
            if (k_11 > _1680)
            {
                float _2275 = asfloat(cbv_load1(cbv_t0_3232, 1968u, 3u));
                float2 p_2286 = asfloat(cbv_load2(cbv_t0_3232, 2624u, 0u));
                float _2295 = v_mul_legacy(_2275, saturate(mad(_1677, p_2286.x, p_2286.y)));
                float _2402 = 0.0f;
                float _2373 = 0.0f;
                if (0.0f < _2295)
                {
                    float3 _2322 = asfloat(cbv_load3(cbv_t0_3232, 2032u, 0u));
                    float _2335 = asfloat(cbv_load1(cbv_t0_3232, 2640u, 2u));
                    float2 _2354 = heap_tex3d(s_768).SampleLevel(samp2, float3(mad(_2335, _1679, _2322.x), mad(_2335, _1678, _2322.y), mad(_2335, _1680, _2322.z)), 0.0f).xy;
                    _2402 = v_mul_legacy_nz((-0.5f) + _2354.x, _2295);
                    _2373 = v_mul_legacy_nz((-0.5f) + _2354.y, _2295);
                }
                float _2403 = _2402 + _1679;
                float _2405 = _2373 + _1678;
                float _2406 = _2402 + _1680;
                float2 p_2429 = asfloat(cbv_load2(cbv_t0_3232, 528u, 0u));
                float2 p_2442 = asfloat(cbv_load2(cbv_t0_3232, 544u, 0u));
                float p_2470 = 1.0f - p_2442.y;
                float p_2474 = (-0.0f) - p_2429.y;
                float3 _2479 = heap_tex2d(s_800).SampleLevel(samp3, float2(mad(p_2429.x, _2403, p_2442.x), mad(_2405, p_2474, p_2470)), 0.0f).xyz;
                float _2482 = _2479.y;
                float _2483 = _2479.z;
                float _2486 = _2482 - asfloat(cbv_load1(cbv_t0_3232, 2864u, 0u));
                float _2494 = saturate(v_mul_legacy(_2479.x - _2406, inv_2472));
                lit_cloud = !(_1680 < _2486);
                float _2503 = v_mul_legacy(_2494, _2483);
                _1635_b = (rt1_56 < _1649) && (0.0f < _2482) && (_2406 < _2482);
                if (0.0f < _2503)
                {
                    float3 _2531 = asfloat(cbv_load3(cbv_t0_3232, 624u, 0u));
                    float2 p_2545 = asfloat(cbv_load2(cbv_t0_3232, 720u, 0u));
                    float3 _2561 = asfloat(cbv_load3(cbv_t0_3232, 816u, 0u));
                    float3 _2578 = asfloat(cbv_load3(cbv_t0_3232, 912u, 0u));
                    float _2586 = v_mul_legacy_nz(_2561.x, _2503);
                    float _2591 = v_mul_legacy_nz(_2561.y, _2503);
                    float _2596 = v_mul_legacy_nz(_2561.z, _2503);
                    float _2618 = v_max(v_max(_2586, _2591), _2596);
                    _2646 = mad(_2578.z, _2503, _2236);
                    _2647 = mad(_2578.y, _2503, _2241);
                    _2648 = mad(_2578.x, _2503, _2246);
                    _2649 = _2596;
                    _2651 = _2591;
                    _2652 = _2586;
                    _2653 = v_mul_legacy(_2531.z, _2618);
                    _2654 = v_mul_legacy(_2531.x, _2618);
                    _2655 = v_mul_legacy(_2531.y, _2618);
                    _2656 = v_mul_legacy(p_2545.y, _2618);
                    _2657 = v_mul_legacy(p_2545.x, _2618);
                    _2658 = _2618;
                }
                else
                {
                    _2646 = _2236;
                    _2647 = _2241;
                    _2648 = _2246;
                    _2649 = 0.0f;
                    _2651 = 0.0f;
                    _2652 = 0.0f;
                    _2653 = 0.0f;
                    _2654 = 0.0f;
                    _2655 = 0.0f;
                    _2656 = 0.0f;
                    _2657 = 0.0f;
                    _2658 = 0.0f;
                }
            }
            else
            {
                _1635_b = false;
                _2646 = _2236;
                _2647 = _2241;
                _2648 = _2246;
                _2649 = 0.0f;
                lit_cloud = true;
                _2651 = 0.0f;
                _2652 = 0.0f;
                _2653 = 0.0f;
                _2654 = 0.0f;
                _2655 = 0.0f;
                _2656 = 0.0f;
                _2657 = 0.0f;
                _2658 = 0.0f;
            }

            float2 k_2698 = asfloat(cbv_load2(cbv_t0_3232, 2112u, 2u));
            float p_2686 = asfloat(cbv_load1(cbv_t0_3232, 1008u, 0u));
            float _2667 = saturate(v_mul_legacy((-0.0f) - _1708, inv_802) + 1.0f);
            float _2714 = mad(k_2698.y, _2667, _1678);
            float _2715 = mad(k_2698.x, _2667, _1679);
            float _2722 = heap_tex2d(s_2720).SampleLevel(samp2, float2(mad(_2715, p_2686, 0.5f), mad(_2714, p_2686, 0.5f)), 0.0f).x;

            float2 p_2863 = asfloat(cbv_load2(cbv_t0_3232, 736u, 0u));
            float _3063 = 0.0f;
            float _3064 = p_2863.y;
            float _3065 = p_2863.x;
            if (abs(_2722) > 0.0f)
            {
                float3 _2761 = asfloat(cbv_load3(cbv_t0_3232, 2128u, 0u));
                float _2778 = _2761.x + _2715;
                float _2779 = _2761.y + _2714;
                float _2780 = _2761.z + _1680;
                float _2796 = (-0.0500000007450580596923828125f) + asfloat(cbv_load1(cbv_t0_3232, 2096u, 3u));
                float _2807 = asfloat(cbv_load1(cbv_t0_3232, 2704u, 3u));
                float _2815 = saturate(((-0.0f) - (_1715 - _2796)) * 20.0f + 1.0f);
                float _2820 = v_mul_legacy(_2815, _2722);
                float _2821 = (-0.75f) + heap_tex3d(s_t0_1376).SampleLevel(samp4, float3(_2778 * 0.00200000009499490261077880859375f, _2779 * 0.00200000009499490261077880859375f, _2780 * 0.001000000047497451305389404296875f), 0.0f).x;
                float _2839 = max_zero(mad(_2820, _2807, (-0.0f) - saturate(_2821 * 4.0f)));
                float _2868 = v_mul_legacy(_2807, _2820);
                _3063 = _2839;

                if ((0.0f < _2868) && (!(p_2893 <= 0.0f)))
                {
                    float2 rt0_148 = asfloat(raw_load2(raw_t0_256, 148u));
                    float2 rt0_160 = asfloat(raw_load2(raw_t0_256, 160u));
                    float _2946 = mad(rt0_148.x, _1679, rt0_160.x);
                    float _2947 = mad(rt0_148.y, _1678, rt0_160.y);
                    float _2961 = (-0.5f) + max(abs((-0.5f) + _2946), abs((-0.5f) + _2947));
                    float _2966 = saturate(_2961 * -4.0f);
                    if (0.0f < _2966)
                    {
                        float _2986 = _1680 - heap_tex2d(s_2880).SampleLevel(samp5, float2(_2946, _2947), 0.0f).x;
                        if (0.0f < _2986)
                        {
                            // _2966 in (0, 1] and _2868 > 0 are both strictly nonzero and _2966 is finite.
                            float _2996 = _2966 * _2868;
                            float _3035 = saturate(v_mul_legacy(p_3029, _2986 - p_2893));
                            float _3044 = mad(_2966 * -0.25f, _3035, 1.25f);
                            _3063 = mad(p_2892_y, v_mul_legacy_nz(_3035, _2996), _2839);
                            _3064 = v_mul_legacy(p_2863.y, _3044);
                            _3065 = v_mul_legacy(p_2863.x, _3044);
                        }
                    }
                }
            }

            float _3185 = _2652;
            float _3188 = _2651;
            float _3191 = _2649;
            float _3207 = 0.0f;
            float _3209 = _2648;
            float _3212 = _2647;
            float _3215 = _2646;
            if (_3063 != 0.0f)
            {
                float3 k_3129 = asfloat(cbv_load3(cbv_t0_3232, 832u, 0u));
                float3 k_3146 = asfloat(cbv_load3(cbv_t0_3232, 928u, 0u));
                float _3170 = v_mul_legacy_nz(k_3129.x, _3063);
                float _3175 = v_mul_legacy_nz(k_3129.y, _3063);
                float _3180 = v_mul_legacy_nz(k_3129.z, _3063);
                _3185 = mad(k_3129.x, _3063, _2652);
                _3188 = mad(k_3129.y, _3063, _2651);
                _3191 = mad(k_3129.z, _3063, _2649);
                _3207 = v_max(v_max(_3170, _3175), _3180);
                _3209 = mad(k_3146.x, _3063, _2648);
                _3212 = mad(k_3146.y, _3063, _2647);
                _3215 = mad(k_3146.z, _3063, _2646);
            }
            float _3218 = _3207 + _2658;
            float _3250 = _3218 + _2220;
            bool _3250_pos = 0.0f < _3250;
            float inv_3250 = _3250_pos ? (1.0f / _3250) : 1.0f;
            float _3268 = _3250_pos ? v_mul_legacy_nz(inv_3250, _3250) : 1.0f;

            float _3292 = 0.0f;
            float _3298 = 0.0f;
            float _3304 = 0.0f;
            float _6620 = 0.0f;
            if (lit_cloud)
            {
                float _3226 = _2655;
                float _3229 = _2653;
                float _3240 = _2654;
                if (_3207 != 0.0f)
                {
                    float3 k_3112 = asfloat(cbv_load3(cbv_t0_3232, 640u, 0u));
                    float k_3183_bias = asfloat(cbv_load1(cbv_t0_3232, 2640u, 0u));
                    float k_3183_scale = asfloat(cbv_load1(cbv_t0_3232, 2624u, 3u));
                    float _3183 = saturate(mad(_1677, k_3183_scale, k_3183_bias));
                    _3226 = mad(k_3112.y, _3207, _2655);
                    _3229 = mad(k_3112.z, _3207, _2653);
                    _3240 = mad(k_3112.x, v_mul_legacy_nz(_3183, _3207), _2654);
                }
                float2 p_2139 = asfloat(cbv_load2(cbv_t0_3232, 1152u, 0u));
                float _3242 = mad(p_2139.y, _3218, v_mul_legacy(p_2139.x, _2220));
                if (_3250_pos)
                {
                    _3292 = v_mul_legacy(inv_3250, _3240);
                    _3298 = v_mul_legacy(inv_3250, _3226);
                    _3304 = v_mul_legacy(inv_3250, _3229);
                    _6620 = v_mul_legacy(inv_3250, _3242);
                }
                else
                {
                    _3292 = _3240;
                    _3298 = _3226;
                    _3304 = _3229;
                    _6620 = _3242;
                }
            }

            float4 p_3088_det = asfloat(cbv_load4(cbv_t0_3232, 496u));
            float _3306 = saturate(mad(p_3088_det.x, _1649, p_3088_det.y));
            float _3614 = _3215;
            float _3615 = _3212;
            float _3616 = _3209;
            float _3617 = _3191;
            float _3618 = _3188;
            float _3619 = _3185;
            if (1.0f > _3306)
            {
                float _3233 = mad(_3207, _3065, _2657);
                float _3237 = mad(_3207, _3064, _2656);
                float _3308 = _3250_pos ? v_mul_legacy(inv_3250, _3233) : _3233;
                float _3312 = _3250_pos ? v_mul_legacy(inv_3250, _3237) : _3237;
                if ((abs(_3308) > 0.0f) && (abs(_3312) > 0.0f))
                {
                    float4 det_512 = asfloat(cbv_load4(cbv_t0_3232, 512u));
                    float _3248 = v_mul_legacy(det_512.w, _3218);
                    float _3397 = _3250_pos ? v_mul_legacy(inv_3250, _3248) : _3248;
                    float2 _3342 = asfloat(cbv_load2(cbv_t0_3232, 480u, 2u));
                    uint2 detail_params = asuint(p_3088_det.zw);
                    float _3358 = asfloat(detail_params.y);
                    float3 _3371 = det_512.xyz;
                    float _3378 = v_mul_legacy(_3342.x, _1679);
                    float _3382 = v_mul_legacy(_3342.x, _1678);
                    float _3388 = v_mul_legacy(_3342.y, _1680);
                    float _3402 = v_mul_legacy(_3371.x, _3397);
                    float _3415 = v_mul_legacy(_3371.y, _3397);
                    float _3425 = v_mul_legacy(_3371.z, _3397);
                    uint lut_base = detail_params.x * 3u;
                    float u4 = _3378 * 4.0f;
                    float v4 = _3382 * 4.0f;
                    float w4 = _3388 * 4.0f;
                    Texture3D<float4> t_det = heap_tex3d(s_t0_1376);
                    float _3556;
                    {
                        float _3481 = (-0.0f) - v_mul_legacy(_3358, _3402);
                        float _3493 = (-0.0f) - v_mul_legacy(_3358, _3415);
                        float _3504 = (-0.0f) - v_mul_legacy(_3358, _3425);
                        float lut0 = asfloat(_75[min((lut_base + 4u) & 1073741823u, 73u)]);
                        float lut1 = asfloat(_75[min((lut_base + 5u) & 1073741823u, 73u)]);
                        float lut2 = asfloat(_75[min((lut_base + 6u) & 1073741823u, 73u)]);
                        _3556 = t_det.SampleLevel(samp4, float3(mad(lut0, _3397, u4 + _3481), mad(lut1, _3397, v4 + _3493), mad(lut2, _3397, w4 + _3504)), 0.0f).x;
                    }
                    float _3561;
                    {
                        float _3410 = _3358 + (-1.0f);
                        float _3444 = (-0.0f) - v_mul_legacy(_3410, _3402);
                        float _3484 = (-0.0f) - v_mul_legacy(_3410, _3415);
                        float _3496 = (-0.0f) - v_mul_legacy(_3410, _3425);
                        float lut3 = asfloat(_75[min((lut_base + 7u) & 1073741823u, 73u)]);
                        float lut4 = asfloat(_75[min((lut_base + 8u) & 1073741823u, 73u)]);
                        float lut5 = asfloat(_75[min((lut_base + 9u) & 1073741823u, 73u)]);
                        _3561 = t_det.SampleLevel(samp4, float3(mad(lut3, _3397, u4 + _3444), mad(lut4, _3397, v4 + _3484), mad(lut5, _3397, w4 + _3496)), 0.0f).x - _3556;
                    }
                    float _3568 = saturate(v_mul_legacy_nz(mad(_3358, _3561, _3556 - _3308), 1.0f / _3312));
                    float _3571 = _3568 * _3568;
                    float _3573 = mad(-2.0f, _3568, 3.0f);
                    // _3568 in [0, 1] implies _3571 in [0, 1] and _3573 in [1, 3] (strictly finite positive).
                    float _3582 = mad(mad((-0.0f) - _3571, _3573, 1.0f), _3306, _3571 * _3573);
                    _3614 = v_mul_legacy(_3582, _3215);
                    _3615 = v_mul_legacy(_3582, _3212);
                    _3616 = v_mul_legacy(_3582, _3209);
                    _3617 = v_mul_legacy(_3582, _3191);
                    _3618 = v_mul_legacy(_3582, _3188);
                    _3619 = v_mul_legacy(_3582, _3185);
                }
            }

            float2 k_3833 = asfloat(cbv_load2(cbv_t0_3232, 2960u, 2u));
            float _3862 = saturate(mad(_1649, k_3833.x, k_3833.y));

            float _6336 = 0.0f;
            float _6382 = 0.0f;
            float _6383 = 0.0f;
            float _6399 = 0.0f;
            float _6380 = 0.0f;
            float _6390 = 0.0f;
            float _6395 = 0.0f;
            if (p_6148 != 0.0f)
            {
                float3 rt0_256_1996 = asfloat(raw_load3(raw_t0_256, 1996u));
                float p_6175 = rt0_256_1996.z;
                float _6221 = mad(p_6175, _737 + _1679, rt0_256_1996.x);
                float _6222 = mad(p_6175, _738 + _1678, rt0_256_1996.y);
                float3 _6226 = heap_tex2darr(s_6226).SampleLevel(samp0, float3(_6221, _6222, 0.0f), 0.0f).xyz;
                float3 _6232 = heap_tex2darr(s_6232).SampleLevel(samp0, float3(_6221, _6222, 0.0f), 0.0f).xyz;
                float k_6291 = asfloat(cbv_load1(cbv_t0_3232, 2144u, 3u));
                float _6303 = saturate(v_mul_legacy(k_6291, _1680));
                float _6297 = _6232.y * 0.886227548122406005859375f;
                float _6306 = (_6226.y - _6232.y) * 0.886227548122406005859375f;
                float _6309 = _6232.x * 0.886227548122406005859375f;
                float _6312 = (_6226.x - _6232.x) * 0.886227548122406005859375f;
                float _6320 = (_6226.z - _6232.z) * 0.886227548122406005859375f;
                float _6331 = _6232.z * 0.886227548122406005859375f;
                _6336 = mad(v_mul_legacy_nz(_6306, p_6148), _6303, v_mul_legacy_nz(_6297, p_6148));
                _6382 = mad(v_mul_legacy_nz(_6312, p_6148), _6303, v_mul_legacy_nz(_6309, p_6148));
                _6383 = mad(v_mul_legacy_nz(_6320, p_6148), _6303, v_mul_legacy_nz(_6331, p_6148));
                _6380 = v_mul_legacy(_6336, _3862);
                _6390 = v_mul_legacy(_6382, _3862);
                _6395 = v_mul_legacy(_6383, _3862);
                if (lit_cloud)
                {
                    _6399 = sqrt(mad(_6395, _6395, mad(_6390, _6390, _6380 * _6380)));
                }
            }

            float2 rt0_256_1024 = asfloat(raw_load2(raw_t0_256, 1024u));
            float _6223 = log2(mad(rt0_256_1024.y, mad(_1668, _1262, _1649), 1.0f));
            float _6259 = v_mul_legacy(rt0_256_1024.x, _6223);
            float _6541;
            float _6542;
            float _6543;
            if (1.0f > _6259)
            {
                float p_6506 = (-0.0f) - p_6437;
                float _6475 = saturate(((-0.949999988079071044921875f) + _6259) * 19.999996185302734375f);
                float3 _6477 = heap_tex3d(s_2528).SampleLevel(samp0, float3(_518, _501, max_zero(_6259 - p_6462)), 0.0f).xyz;
                float _6497 = max_zero(_6477.z * 0.886227548122406005859375f);
                float _6501 = max_zero(_6477.y * 0.886227548122406005859375f);
                float _6505 = max_zero(_6477.x * 0.886227548122406005859375f);
                float _6523 = mad(mad(p_6506, _6497, _6383), _6475, v_mul_legacy(p_6437, _6497));
                float _6524 = mad(mad(p_6506, _6501, _6336), _6475, v_mul_legacy(p_6437, _6501));
                float _6525 = mad(mad(p_6506, _6505, _6382), _6475, v_mul_legacy(p_6437, _6505));
                _6541 = v_mul_legacy(_6524, _3862);
                _6542 = v_mul_legacy(_6525, _3862);
                _6543 = v_mul_legacy(_6523, _3862);
            }
            else
            {
                _6541 = _6380;
                _6542 = _6390;
                _6543 = _6395;
            }

            float _7280 = 0.0f;
            float _7282 = 0.0f;
            float _7283 = 0.0f;
            if (lit_cloud)
            {
                float _3870 = v_mul_legacy(_3862, _3268);
                float3 _6081 = k_3863 ? _3870.xxx : (shadow_valid ? shadow_rgb : _3268.xxx);
                float _6260 = mad(_1468, _6081.z - _3870, _3870);
                float _6400 = mad(_1468, _6081.y - _3870, _3870);
                float _6401 = mad(_1468, _6081.x - _3870, _3870);

                float _3720, _3721, _3722;
                {
                    float wx = _737 + _1679;
                    float wy = _738 + _1678;
                    float wz = _739 + _1680;
                    float4 k_3655 = asfloat(cbv_load4(cbv_t1_608, 528u));
                    _3720 = k_3655.w + mad(k_3655.z, wz, mad(k_3655.y, wy, v_mul_legacy(k_3655.x, wx)));
                    float4 k_3675 = asfloat(cbv_load4(cbv_t1_608, 544u));
                    _3721 = k_3675.w + mad(k_3675.z, wz, mad(k_3675.y, wy, v_mul_legacy(k_3675.x, wx)));
                    float4 k_3696 = asfloat(cbv_load4(cbv_t1_608, 560u));
                    _3722 = k_3696.w + mad(k_3696.z, wz, mad(k_3696.y, wy, v_mul_legacy(k_3696.x, wx)));
                }
                float _3723 = mad(_3720, 2.0f, -1.0f);
                float _3725 = mad(_3721, 2.0f, -1.0f);
                float _3772;
                float3 _3773_xyz;
                if ((abs(_3723) > 1.0f) || (abs(_3725) > 1.0f))
                {
                    _3772 = 1.0f;
                    _3773_xyz = 0.0f.xxx;
                }
                else
                {
                    _3773_xyz = heap_tex2d(s_2048).SampleLevel(samp0, float2(_3720, _3721), 1.0f).xyz;
                    float _3764 = (-0.89999997615814208984375f) + max(abs(_3723), abs(_3725));
                    _3772 = saturate(_3764 * 10.0f);
                }
                float _3784 = max_zero(mad(_3773_xyz.y, _3722, (-0.0f) - _3773_xyz.x));
                float _3792 = v_min(_3773_xyz.z, _3784);
                float2 k_3819 = asfloat(cbv_load2(cbv_t0_3232, 1088u, 1u));
                float _3860 = saturate(exp2(_3792 * -1.44269502162933349609375f) + k_3819.x);
                float _3873 = mad(k_3819.y - _3860, _3772, _3860);

                float _6678;
                {
                    float k_6602_x = asfloat(cbv_load1(cbv_t0_3232, 2368u, 2u));
                    float _6615 = mad(k_6602_x, v_max(v_max(_3619, _3618), _3617), -1.0f);
                    float _6619 = saturate(_6615 * -2.0f);
                    float _6625 = v_mul_legacy(_6619, _6620);
                    float _6628 = mad((-0.0f) - _6625, _6625, 1.0f);
                    float _6630 = log2(mad(_1514, _6625, mad(_6625, _6625, 1.0f)));
                    float _6635 = 1.0f / exp2(_6630 * 1.5f);
                    float _6662 = v_mul_legacy(_6628, _6635);
                    _6678 = _6662 * 0.079577468335628509521484375f;
                }

                float _6718 = 0.0f;
                float _6719 = 0.0f;
                float _6720 = 0.0f;
                if (0.0f < _3292)
                {
                    float _6693 = _3298 * 0.3125f;
                    float3 _6696 = heap_tex2d(s_t0_1088).SampleLevel(samp0, float2(_6693, _1541), 0.0f).xyz;
                    _6718 = v_mul_legacy_nz(_6696.z, _3292);
                    _6719 = v_mul_legacy_nz(_6696.x, _3292);
                    _6720 = v_mul_legacy_nz(_6696.y, _3292);
                }

                float _6971_in = _6719;
                float _6973_in = _6720;
                float _6975_in = _6718;
                if (0.0f < _3304)
                {
                    float _6749 = saturate(_1715 * 1.25f);
                    _6971_in = mad(v_mul_legacy_nz(_1595, _3304), _6749, _6719);
                    _6973_in = mad(v_mul_legacy_nz(_1591, _3304), _6749, _6720);
                    _6975_in = mad(v_mul_legacy_nz(_1587, _3304), _6749, _6718);
                }

                float _6965 = saturate((_3873 + (-0.5f)) * 2.0f);
                float _6971 = mad(_6965, _6971_in, _6678);
                float _6973 = mad(_6965, _6973_in, _6678);
                float _6975 = mad(_6965, _6975_in, _6678);

                float _7010 = 0.0f;
                float _7015 = 0.0f;
                float _7025 = 0.0f;
                if (p_6376 != 0.0f)
                {
                    float _6254 = log2(_1680 * 0.00012500000593718141317367553710938f);
                    float3 _6267 = heap_tex1d(s_6267).SampleLevel(samp0, exp2(_6254 * 0.25f), 0.0f).xyz;
                    float3 k_6587 = asfloat(cbv_load3(cbv_t0_3232, 1104u, 0u));
                    float _6985 = v_mul_legacy_nz(v_mul_legacy(v_mul_legacy(k_6587.x, _3873), _6267.x), p_6376);
                    float _6800 = v_mul_legacy_nz(v_mul_legacy(v_mul_legacy(k_6587.y, _3873), _6267.y), p_6376);
                    float _7008 = v_mul_legacy_nz(v_mul_legacy(v_mul_legacy(k_6587.z, _3873), _6267.z), p_6376);
                    _7010 = v_mul_legacy(_6985, _6971);
                    _7015 = v_mul_legacy(_6800, _6973);
                    _7025 = v_mul_legacy(_7008, _6975);
                }

                float _6981 = mad(0.5f, 1.0f - _3873, _3873);
                float _6996 = v_mul_legacy(v_mul_legacy(_6981, _1581), _6399);
                float _7115 = _7010 + v_mul_legacy(rt0_352_144.x, _6996);
                float _7151 = _7015 + v_mul_legacy(rt0_352_144.y, _6996);
                float _7152 = _7025 + v_mul_legacy(rt0_352_144.z, _6996);

                // Sequence CBV loads tightly so k_6856/k_6826/k_6959/k_6921/k_6877 do not overlap.
                float3 c_6902;
                {
                    float k_6602_y = asfloat(cbv_load1(cbv_t0_3232, 2368u, 3u));
                    float4 k_6856 = asfloat(cbv_load4(cbv_t0_3232, 2224u));
                    float _6894 = k_6602_y + (1.0f + log2(v_mul_legacy(_1680, inv_k130)));
                    float3 _6902 = heap_tex2d(s_6902).SampleLevel(samp3, float2(mad(k_6856.z, _1679, k_6856.x), mad(k_6856.w, _1678, k_6856.y)), max_zero(_6894)).xyz;
                    float3 k_6826 = asfloat(cbv_load3(cbv_t0_3232, 2176u, 0u));
                    float3 k_6959 = asfloat(cbv_load3(cbv_t0_3232, 2880u, 1u));
                    c_6902 = mad(k_6826, _6902, k_6959);
                }
                float _7036;
                {
                    float3 k_6921 = asfloat(cbv_load3(cbv_t0_3232, 2192u, 1u));
                    float _6999 = log2(saturate(1.0f - mad(k_6921.y, _1680, k_6921.x)));
                    _7036 = exp2(v_mul_legacy(k_6921.z, _6999));
                }
                float _7041;
                {
                    float4 k_6877 = asfloat(cbv_load4(cbv_t0_3232, 2240u));
                    float wx = _737 + _1679;
                    float wy = _738 + _1678;
                    float wz = _739 + _1680;
                    _7041 = mad(k_6877.w - k_6877.z, saturate(mad(sqrt(mad(wz, wz, mad(wx, wx, wy * wy))), k_6877.x, k_6877.y)), k_6877.z);
                }
                float _7066 = v_mul_legacy(v_mul_legacy(_7036, c_6902.x), _7041);
                float _7070 = v_mul_legacy(v_mul_legacy(_7036, c_6902.y), _7041);
                float _7074 = v_mul_legacy(v_mul_legacy(_7036, c_6902.z), _7041);
                float _7117 = 1.0f;
                if (k_6944_6945.x != (-1.0f))
                {
                    float _7075 = _1678 - k_6941_xy.y;
                    float _7076 = _1679 - k_6941_xy.x;
                    float _7091 = saturate(v_mul_legacy(mad(k_6944_6945.x, sqrt(mad(_7076, _7076, _7075 * _7075)), (-0.0f) - k_6944_6945.y), k_7083_h));
                    _7117 = mad(_7091 * _7091, mad(-2.0f, _7091, 3.0f), 9.9999997473787516355514526367188e-05f);
                }
                float _7122 = v_mul_legacy(_7070, _7117);
                float _7127 = v_mul_legacy(_7066, _7117);
                float _7131 = v_mul_legacy(_7074, _7117);

                // Deferred k_6614 / p_2158_w loads past s_t0_1088, s_6267, s_6902 (cuts 7 live scalars).
                float k_6614 = asfloat(cbv_load1(cbv_t0_3232, 2576u, 2u));
                float p_2158_w = asfloat(cbv_load1(cbv_t0_3232, 2592u, 3u));
                float _6647 = v_mul_legacy(k_6614, _6542);
                float _6652 = v_mul_legacy(k_6614, _6541);
                float _6657 = v_mul_legacy(k_6614, _6543);
                float _6663 = v_mul_legacy(p_2158_w, _6652);
                float _6668 = v_mul_legacy(p_2158_w, _6657);
                float _6672 = v_mul_legacy(p_2158_w, _6647);

                float _7141 = saturate(((-0.25f) + _3873) * 1.33333337306976318359375f);
                float _7192 = v_mul_legacy(v_mul_legacy(_2232, _6401), _7141);
                float _7199 = v_mul_legacy(v_mul_legacy(_2224, _6400), _7141);
                float _7207 = v_mul_legacy(v_mul_legacy(_2228, _6260), _7141);
                float _7235 = min(_7192, 0.0f);
                float _7245 = (((asuint(_7192) & 2147483647u) > 2139095040u) || p_7243) ? min(_7235, p_7186) : max(_7235, min(max(_7192, 0.0f), p_7186));
                float _7246 = min(_7199, 0.0f);
                float _7254 = (((asuint(_7199) & 2147483647u) > 2139095040u) || p_7243) ? min(_7246, p_7186) : max(_7246, min(max(_7199, 0.0f), p_7186));
                float _7255 = min(_7207, 0.0f);
                float _7263 = (((asuint(_7207) & 2147483647u) > 2139095040u) || p_7243) ? min(_7255, p_7186) : max(_7255, min(max(_7207, 0.0f), p_7186));

                if (!k_3863)
                {
                    // When sun shadows are active, _7142 is identically 1.0f (eliminates 9 v_mul_legacy calls).
                    float _7177 = _7122 + _6663;
                    float _7195 = _7127 + _6672;
                    float _7203 = _7131 + _6668;
                    _7280 = _7245 + mad(mad(_7115, _6401, _7127) + _6647, _6542, v_mul_legacy(_7195, _2184));
                    _7282 = _7254 + mad(mad(_7151, _6400, _7122) + _6652, _6541, v_mul_legacy(_7177, _2179));
                    _7283 = _7263 + mad(mad(_7152, _6260, _7131) + _6657, _6543, v_mul_legacy(_7203, _2189));
                }
                else
                {
                    float _7142 = _3268;
                    float _7177 = mad(_7122, _7142, _6663);
                    float _7195 = mad(_7127, _7142, _6672);
                    float _7203 = mad(_7131, _7142, _6668);
                    _7280 = mad(_7245, _7142, mad(mad(mad(_7115, _6401, v_mul_legacy(_7142, _7127)), 1.0f, _6647), _6542, v_mul_legacy(_7195, _2184)));
                    _7282 = mad(_7254, _7142, mad(mad(mad(_7151, _6400, v_mul_legacy(_7142, _7122)), 1.0f, _6652), _6541, v_mul_legacy(_7177, _2179)));
                    _7283 = mad(_7263, _7142, mad(mad(mad(_7152, _6260, v_mul_legacy(_7142, _7131)), 1.0f, _6657), _6543, v_mul_legacy(_7203, _2189)));
                }
            }

            // Hoist the 3 reciprocals above the _7265 branch (cuts 6 fdivs -> 3 fdivs per step).
            float _7309 = max(9.9999999747524270787835121154785e-07f, _3616);
            float _7317 = max(9.9999999747524270787835121154785e-07f, _3615);
            float _7325 = max(9.9999999747524270787835121154785e-07f, _3614);
            float inv_7309 = 1.0f / _7309;
            float inv_7317 = 1.0f / _7317;
            float inv_7325 = 1.0f / _7325;

            float _7265 = asfloat(_1283);
            if ((_1649 < _7265) && (_7265 < _7271))
            {
                // _7265 - _1649 > 0 guarantees _7332 < 0 (never 0.0f).
                float _7332 = (_7265 - _1649) * -1.44269502162933349609375f;
                float _7348 = exp2(v_mul_legacy_nz(_3616, _7332));
                float _7349 = exp2(v_mul_legacy_nz(_3615, _7332));
                float _7350 = exp2(v_mul_legacy_nz(_3614, _7332));
                float _7357 = v_mul_legacy(1.0f - _7348, _7280);
                float _7370 = v_mul_legacy(1.0f - _7349, _7282);
                float _7380 = v_mul_legacy(1.0f - _7350, _7283);
                float _7358 = asfloat(_1624);
                float _7398 = asfloat(_1627);
                float _7386 = asfloat(_1629);
                _1617 = asuint(mad(v_mul_legacy(_7380, inv_7325), _7386, asfloat(_1606)));
                _1619 = asuint(mad(v_mul_legacy(_7370, inv_7317), _7398, asfloat(_1604)));
                _1621 = asuint(mad(v_mul_legacy(_7357, inv_7309), _7358, asfloat(_1602)));
                _1633 = 1u;
                _1637 = asuint(_7350 * _7386);
                _1639 = asuint(_7348 * _7358);
                _1641 = asuint(_7349 * _7398);
            }
            else
            {
                _1617 = _1616;
                _1619 = _1618;
                _1621 = _1620;
                _1633 = _1632;
                _1637 = _1636;
                _1639 = _1638;
                _1641 = _1640;
            }

            // _1668 >= 0.01f (since _1644 >= 0.1f and _1660 >= 0.01f) guarantees _7416 < 0.
            float _7416 = _1668 * -1.44269502162933349609375f;
            float _7432 = exp2(v_mul_legacy_nz(_3616, _7416));
            float _7434 = exp2(v_mul_legacy_nz(_3615, _7416));
            float _7433 = exp2(v_mul_legacy_nz(_3614, _7416));
            float _7443 = v_mul_legacy(1.0f - _7432, _7280);
            float _7454 = v_mul_legacy(1.0f - _7434, _7282);
            float _7448 = v_mul_legacy(1.0f - _7433, _7283);
            float _7459 = v_mul_legacy(_7443, inv_7309);
            float _7468 = v_mul_legacy(_7454, inv_7317);
            float _7474 = v_mul_legacy(_7448, inv_7325);
            float _7476 = asfloat(_1624);
            float _7484 = asfloat(_1627);
            float _7508 = asfloat(_1629);
            float _7478 = mad(_7459, _7476, asfloat(_1602));
            float _7486 = mad(_7468, _7484, asfloat(_1604));
            float _7510 = mad(_7474, _7508, asfloat(_1606));
            float _7483 = v_mul_legacy(_7432, _7476);
            float _7530 = v_mul_legacy(_7434, _7484);
            float _7538 = v_mul_legacy(_7433, _7508);
            _1603 = asuint(_7478);
            _1605 = asuint(_7486);
            _1607 = asuint(_7510);
            _1609 = asuint(_7271);
            _1626 = asuint(_7483);
            _1628 = asuint(_7530);
            _1630 = asuint(_7538);

            float _7501 = v_max(v_max(_7459, _7468), _7474);
            float _7525 = max(9.9999999600419720025001879548654e-13f, _7501);
            float _7507 = _7483 * _7483;
            _1615 = asuint(mad(_7525, _1649, asfloat(_1614)));
            _1613 = asuint(_7525 + asfloat(_1612));
            _1623 = asuint(mad(_7507 * _7507, _1649 - asfloat(_1622), asfloat(_1622)));

            if (_576)
            {
                float _7850 = log2(mad(saturate(v_mul_legacy(_7271, p_7835)), _757, 1.0f));
                uint _7860 = last_slice;
                uint _7861 = uint(int((p_7852 || (_7850 == 0.0f)) ? 0.0f : (p_7825 * _7850)));
                last_slice = _7861;
                if (int(_7860) < int(_7861))
                {
                    // Recompute _418/_419 here to free 2 per-lane VGPRs across the entire march loop.
                    uint vx = div3_small(_397);
                    uint vy = div3_small(_396);
                    RWTexture3D<float4> rw_t1_384 = heap_rwtex3d(s_rw_384);
                    RWTexture3D<float4> rw_t1_352 = heap_rwtex3d(s_rw_352);
                    uint _7865 = _7860;
                    for (;;)
                    {
                        rw_t1_384[uint3(vx, vy, _7865)] = float4(_7478, _7486, _7510, 0.0f);
                        rw_t1_352[uint3(vx, vy, _7865)] = float4(_7483, _7530, _7538, 1.0f);
                        _7865 = 1u + _7865;
                        if (_7865 == _7861)
                        {
                            break;
                        }
                    }
                }
            }

            _1599 = _1598 + 1u;
            if (!(_7271 > _1249))
            {
                float _7298 = v_max(v_max(_6542 + _2184, _6541 + _2179), _6543 + _2189);
                _1611 = asuint(max(asfloat(_1610), _7298));
            }
            else
            {
                _1611 = _1610;
            }

            // Check loop exit BEFORE froxel step-size fetch (skips 2x tex3d + 4x CBV loads + log2 + 2x exp2 on final step).
            bool _7921 = (!(_7271 > _1191)) && (!_1635_b) && (int(_1599) <= 9999);
            if (!(_7921 && (!((_1311 >= _7483) && (_1311 >= _7530) && (_1311 >= _7538)))))
            {
                _9038 = true;
                break;
            }

            float _7516 = saturate(v_mul_legacy(_7271, inv_1312));
            uint _7798;
            if (1.0f > _7516)
            {
                float4 k_7587 = asfloat(cbv_load4(cbv_t0_3232, 2464u));
                uint4 k_7608_u = cbv_load4(cbv_t0_3232, 2480u);
                float k_7615 = asfloat(k_7608_u.w);
                float k_7634 = float(k_7608_u.y);
                float k_7635 = float(k_7608_u.x);
                float k_7636 = float(k_7608_u.z);
                float k_7663 = (-1.0f) + k_7636;
                uint k_7665_i = uint(int(v_min((-1.0f) + k_7634, floor(v_mul_legacy(k_7634, _501)))));
                uint k_7667_i = uint(int(v_min((-1.0f) + k_7635, floor(v_mul_legacy(k_7635, _518)))));
                float k_7558 = _1402 + (-1.0f);
                float k_7680 = _1401 + (-1.0f);
                float k_7625 = asfloat(cbv_load1(cbv_t0_3232, 2496u, 2u));
                float k_7759 = (-0.0f) - asfloat(cbv_load1(cbv_t0_3232, 2512u, 0u));
                float _7673 = v_mul_legacy(k_7587.w, log2(mad(k_7587.z, _7271, 1.0f)));
                uint _7727 = uint(int(min(k_7663, floor(v_mul_legacy(k_7636, _7673)))));
                float _7701 = asfloat(_1642);
                float _7728 = 1.0f - v_max(v_max(_7483, _7530), _7538);
                float _7741 = v_mul_legacy(k_7625, float(int(_7727)));
                float _7749 = (-1.0f) + exp2(v_mul_legacy(k_7587.x, _7271));
                float _7756 = (-1.0f) + exp2(v_mul_legacy(k_7615, _7741));
                float _7757 = mad(saturate(v_mul_legacy(k_7587.y, _7749)), mad(mad(_7516, k_7680, 1.0f), _1400, -0.100000001490116119384765625f), 0.100000001490116119384765625f);
                float _7760 = mad(_7756, k_7759, _7271);
                float _7768 = saturate(mad((-0.0f) - saturate(1.0f - _7701), _7516, heap_tex3d(s_t0_1120).SampleLevel(samp0, float3(_518, _501, _7673), 0.0f).x));
                float _7769 = mad(0.100000001490116119384765625f, _7728, 1.0f);
                float _7770 = mad(k_7558, _7768, 1.0f);
                float _7778 = heap_tex3d(s_1696).Load(int4(uint3(k_7667_i, k_7665_i, _7727), 0u)).x - max_zero(_7760);
                _1642 = asuint(max_zero(_7701 - _7768));
                _7798 = asuint(v_min(v_mul_legacy(_7770, _7757), v_mul_legacy(_7769, _7778)));
            }
            else
            {
                _7798 = _1669;
            }
            _1644 = asuint(max(0.100000001490116119384765625f, asfloat(_7798)));

            _1598 = _1599;
            _1602 = _1603;
            _1604 = _1605;
            _1606 = _1607;
            _1610 = _1611;
            _1612 = _1613;
            _1614 = _1615;
            _1616 = _1617;
            _1618 = _1619;
            _1620 = _1621;
            _1622 = _1623;
            _1624 = _1626;
            _1627 = _1628;
            _1629 = _1630;
            _1631 = _1609;
            _1632 = _1633;
            _1636 = _1637;
            _1638 = _1639;
            _1640 = _1641;
            continue;
        }

        if (_9038)
        {
            _7926 = _1603;
            _7927 = _1605;
            _7928 = _1607;
            _7929 = _1611;
            _7930 = _1613;
            _7931 = _1615;
            _7932 = _1617;
            _7933 = _1619;
            _7934 = _1621;
            _7935 = _1623;
            _7936 = _1626;
            _7937 = _1628;
            _7938 = _1630;
            _7939 = _1633;
            _7940_b = _1635_b;
            _7941 = _1637;
            _7942 = _1639;
            _7943 = _1609;
            _7944 = _1641;
            _7945 = asuint(float(_1599));
            _7946 = _1609;
            _9036 = true;
        }
        else
        {
            _7926 = 0u;
            _7927 = 0u;
            _7928 = 0u;
            _7929 = 0u;
            _7930 = 0u;
            _7931 = 0u;
            _7932 = 0u;
            _7933 = 0u;
            _7934 = 0u;
            _7935 = 0u;
            _7936 = 0u;
            _7937 = 0u;
            _7938 = 0u;
            _7939 = 0u;
            _7940_b = false;
            _7941 = 0u;
            _7942 = 0u;
            _7943 = 0u;
            _7944 = 0u;
            _7945 = 0u;
            _7946 = 0u;
            _9036 = false;
        }
    }

    if (!_9036)
    {
        return;
    }

    if (_576)
    {
        if (!have_slice_params)
        {
            p_7825 = v_mul_lit(_748, 68.0f);
            p_7835 = 1.0f / asfloat(raw_load1(raw_t0_256, 576u));
            p_7852 = p_7825 == 0.0f;
            float z0_log = log2(mad(0.0f, _757, 1.0f));
            last_slice = uint(int((p_7852 || (z0_log == 0.0f)) ? 0.0f : (p_7825 * z0_log)));
        }
        uint _7988 = last_slice;
        if (int(68u) > int(_7988))
        {
            if (!have_slice_params)
            {
                s_rw_384 = table_slot(_96, 384u);
                s_rw_352 = table_slot(_96, 352u);
            }
            uint vx = div3_small(_397);
            uint vy = div3_small(_396);
            RWTexture3D<float4> rw_t1_384 = heap_rwtex3d(s_rw_384);
            RWTexture3D<float4> rw_t1_352 = heap_rwtex3d(s_rw_352);
            float _7996 = log2(mad(saturate(v_mul_legacy(_1191, p_7835)), _757, 1.0f));
            uint _8001 = uint(int((p_7852 || (_7996 == 0.0f)) ? 0.0f : (p_7825 * _7996)));
            float4 s_col = float4(asfloat(_7926), asfloat(_7927), asfloat(_7928), 0.0f);
            float3 s_tr = float3(asfloat(_7936), asfloat(_7937), asfloat(_7938));
            uint _8004 = _7988;
            for (;;)
            {
                rw_t1_384[uint3(vx, vy, _8004)] = s_col;
                rw_t1_352[uint3(vx, vy, _8004)] = float4(s_tr, (int(_8004) > int(_8001)) ? 0.0f : 1.0f);
                _8004 = 1u + _8004;
                if (68u == _8004)
                {
                    break;
                }
            }
        }
    }

    float _8060 = 1.0f - _1311;
    float _8062 = asfloat(_7936) - _1311;
    float _8064 = asfloat(_7937) - _1311;
    float _8066 = asfloat(_7938) - _1311;
    float _8068 = asfloat(_7942) - _1311;
    float _8072 = asfloat(_7944) - _1311;
    float _8074 = asfloat(_7941) - _1311;
    float _8110 = fix_inf_abs(1.0f / _8060);
    float _8116 = saturate(v_mul_legacy(_8110, _8066));
    float _8118 = v_mul_legacy(_8110, _8068);
    float _8128 = saturate(v_mul_legacy(_8110, _8062));
    float _8134 = saturate(v_mul_legacy(_8110, _8064));
    float _8136 = v_mul_legacy(_8110, _8072);
    float _8142 = v_mul_legacy(_8110, _8074);
    float _8148 = asfloat(_7943);

    float2 cbv_2576 = asfloat(cbv_load2(cbv_t0_3232, 2576u, 0u));

    uint _8349;
    uint _8350;
    uint _8351;
    uint _8352;
    uint _8353;
    uint _8354;
    uint _8355;
    uint _8356;
    uint _8357;
    bool hit_post = false;
    if (_7940_b)
    {
        RawRef raw_t1_64_post = bind_raw(_96, 64u);
        hit_post = asfloat(raw_load1(raw_t1_64_post, 56u)) < _8148;
    }
    if (!hit_post)
    {
        _8349 = asuint(_8116);
        _8350 = asuint(_8134);
        _8351 = _7926;
        _8352 = _7927;
        _8353 = _7928;
        _8354 = _7930;
        _8355 = _7931;
        _8356 = asuint(_8128);
        _8357 = _7935;
    }
    else
    {
        RawRef raw_t0_288_post = bind_raw(_157, 288u);
        float2 rt0_288_1760 = asfloat(raw_load2(raw_t0_288_post, 1760u));
        float2 rt0_288_1772 = asfloat(raw_load2(raw_t0_288_post, 1772u));
        float3 _8240 = heap_tex2d(table_slot(_157, 608u)).SampleLevel(samp0, float2(mad(rt0_288_1760.x, mad(_8148, _577, 0.0f - _737), rt0_288_1772.x), mad(rt0_288_1760.y, mad(_8148, _578, 0.0f - _738), rt0_288_1772.y)), 0.0f).xyz;
        float _8276 = rt0_192.z;
        float _8287 = max(0.0500000007450580596923828125f, saturate(mad(_8148, cbv_2576.x, cbv_2576.y)));
        float _8292 = v_mul_legacy(_8276, _8240.x);
        float _8297 = v_mul_legacy(_8276, _8240.y);
        float _8302 = v_mul_legacy(_8276, _8240.z);
        float _8333 = v_max(v_max(_8292, _8297), _8302);
        _8349 = 0u;
        _8350 = 0u;
        _8351 = asuint(mad(v_mul_legacy(_8292, _8128), _8287, asfloat(_7926)));
        _8352 = asuint(mad(v_mul_legacy(_8297, _8134), _8287, asfloat(_7927)));
        _8353 = asuint(mad(v_mul_legacy(_8302, _8116), _8287, asfloat(_7928)));
        _8354 = asuint(_8333 + asfloat(_7930));
        _8355 = asuint(mad(_8333, _8148, asfloat(_7931)));
        _8356 = 0u;
        _8357 = _7943;
    }

    bool _8361 = (0u == _1284) || (0u != _7939);
    float _8366 = asfloat(_8357);
    float _8432 = asfloat(_8349);
    float _8433 = asfloat(_8350);
    float _8434 = asfloat(_8356);
    if ((_823 + _823) > _402)
    {
        float _8412 = max(0.0500000007450580596923828125f, saturate(mad(_402, cbv_2576.x, cbv_2576.y)));
        _8432 = v_mul_legacy_nz(_8432, _8412);
        _8433 = v_mul_legacy_nz(_8433, _8412);
        _8434 = v_mul_legacy_nz(_8434, _8412);
    }

    float _8454 = asfloat(_8354);
    bool _8456 = 0.0f < _8454;
    float _8479 = _8456 ? v_mul_legacy(asfloat(_8355), 1.0f / _8454) : asfloat(_8355);
    float _8592 = rt0_192.y;
    float _8593 = (abs(_8454) > 0.0f) ? _8479 : ((_8366 > _1285) ? v_min(_8366, _402) : _402);

    float4 _8531 = asfloat(cbv_load4(cbv_t1_640, 416u));
    float4 _8547 = asfloat(cbv_load4(cbv_t1_640, 432u));
    float4 _8563 = asfloat(cbv_load4(cbv_t1_640, 448u));
    float4 _8580 = asfloat(cbv_load4(cbv_t1_640, 464u));
    float _8597 = _737 + mad(_8593, _577, 0.0f - _737);
    float _8598 = _738 + mad(_8593, _578, 0.0f - _738);
    float _8599 = _739 + mad(_8593, _579, 0.0f - _739);
    float _8680 = _8580.w + mad(_8563.w, _8599, mad(_8547.w, _8598, v_mul_legacy(_8531.w, _8597)));
    float _8701 = _8580.y + mad(_8563.y, _8599, mad(_8547.y, _8598, v_mul_legacy(_8531.y, _8597)));
    float _8707 = _8580.x + mad(_8563.x, _8599, mad(_8547.x, _8598, v_mul_legacy(_8531.x, _8597)));
    float _8702 = 1.0f / _8680;
    float _8725 = max(0.0500000007450580596923828125f, saturate(mad(asfloat(_1283), cbv_2576.x, cbv_2576.y)));
    float _8718 = 1.0f / max(1.0f, asfloat(_7945));

    float _8618 = v_mul_legacy(_8592, asfloat(_8351));
    float _8623 = v_mul_legacy(_8592, asfloat(_8352));
    float _8735 = v_mul_legacy(_8592, asfloat(_8353));
    float _8708 = asfloat(_8361 ? _7934 : _8351);
    float _8726 = asfloat(_8361 ? _7933 : _8352);
    float _8713 = asfloat(_8361 ? _7932 : _8353);
    float _8745 = _8361 ? saturate(_8118) : asfloat(_8356);
    float _8751 = _8361 ? saturate(_8142) : asfloat(_8349);
    float _8756 = _8361 ? saturate(_8136) : asfloat(_8350);

    uint2 px = uint2(_397, _396);
    // Vectorized table_lists reads for the 8 post-march 2D UAV slots (_96 + 288..576).
    uint2 uav_288_320 = min(WaveReadLaneFirst(table_lists.Load2(min((((_96 + 288u) >> 5u) << 2u), 2147483584u))), 999999u);
    uint4 uav_416_512 = min(WaveReadLaneFirst(table_lists.Load4(min((((_96 + 416u) >> 5u) << 2u), 2147483584u))), 999999u);
    uint2 uav_544_576 = min(WaveReadLaneFirst(table_lists.Load2(min((((_96 + 544u) >> 5u) << 2u), 2147483584u))), 999999u);

    heap_rwtex2d(uav_416_512.w)[px] = float4(_8618, _8623, _8735, 0.0f);
    heap_rwtex2d(uav_416_512.y)[px] = float4(v_mul_legacy(_8592, _8708), v_mul_legacy(_8592, _8726), v_mul_legacy(_8592, _8713), 0.0f);
    heap_rwtex2d(uav_288_320.y)[px] = float4(_8434, _8433, _8432, 0.0f);
    heap_rwtex2d(uav_288_320.x)[px] = float4(v_mul_legacy_nz(_8745, _8725), v_mul_legacy_nz(_8756, _8725), v_mul_legacy_nz(_8751, _8725), 0.0f);
    heap_rwtex2d(uav_416_512.z)[px] = float4(mad(0.5f, v_mul_legacy(_8707, _8702), 0.5f - _518), mad(-0.5f, v_mul_legacy(_8701, _8702), 0.5f - _501), _8479, v_mul_legacy_nz(_8454, _8718));

    RWTexture2D<float4> rw_576 = heap_rwtex2d(uav_544_576.y);
    float4 rmw0 = rw_576[px];
    rw_576[px] = float4(max(9.9999999747524270787835121154785e-07f, asfloat(_7929)), rmw0.yzw);

    RWTexture2D<float4> rw_416 = heap_rwtex2d(uav_416_512.x);
    float4 _8844 = rw_416[px];
    float tr_max = v_max(v_max(_8434, _8433), _8432);
    rw_416[px] = float4(mad(_8844.x, tr_max, mad(0.07209999859333038330078125f, _8735, mad(0.2125000059604644775390625f, _8618, 0.7153999805450439453125f * _8623))), _8844.yzw);

    heap_rwtex2d(uav_544_576.x)[px] = 0.0f.xxxx;
}

[numthreads(8, 4, 1)]
void main(SPIRV_Cross_Input stage_input)
{
    gl_WorkGroupID = stage_input.gl_WorkGroupID;
    gl_LocalInvocationID = stage_input.gl_LocalInvocationID;
    comp_main();
}
