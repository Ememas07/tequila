// Terrain material, feedback and five G-buffer targets.
// Structured from the translated pixel program. Numbered temporaries follow
// its SSA values so the layer blends and packed exports can be audited.
// Root SRVs use the low bias fields, table SRVs the high fields. Keep the
// host's zero-valued dynamic row index for NVIDIA mesh pipeline reads.
cbuffer UserData : register(b0) { uint4 ud[5]; };
ByteAddressBuffer material : register(t2, space2);
ByteAddressBuffer instanceData : register(t3, space2);
cbuffer Constants128 : register(b128, space1) { float4 c128[37]; };
ByteAddressBuffer volumes : register(t1, space2);
cbuffer Constants130 : register(b130, space1) { float4 c130[2]; };
SamplerState fixedSampler : register(s0);
ByteAddressBuffer indices : register(t4, space2);
ByteAddressBuffer originData : register(t130, space1);
ByteAddressBuffer layers : register(t0, space2);
ByteAddressBuffer feedbackData : register(t6, space2);
ByteAddressBuffer drawData : register(t5, space2);
cbuffer Constants129 : register(b129, space1) { float4 c129[7]; };
ByteAddressBuffer frameData : register(t128, space1);
ByteAddressBuffer cameraData : register(t131, space1);
Texture2D<float4> detailMap : register(t7, space2);
ByteAddressBuffer surfaceData : register(t129, space1);
Texture2D<float4> maskMap : register(t10, space2);
Texture2D<float4> surfaceMap : register(t8, space2);
Texture2D<float4> overlayMap : register(t9, space2);
cbuffer ViewConstants : register(b131, space1) { float4 viewOrigin : packoffset(c12); };
Texture2D<float4> heightMap : register(t11, space2);

struct Input
{
    float4 position : SV_Position;
    float4 clipDistance : SV_ClipDistance;
    float4 color0 : COLOR0;
    float4 color1 : COLOR1;
    float4 color2 : COLOR2;
    float color3 : COLOR3;
    float2 uv1 : TEXCOORD1;
    float uv15 : TEXCOORD15;
    float4 uv0 : TEXCOORD0;
    float3 uv2 : TEXCOORD2;
    float uv16 : TEXCOORD16;
    float3 uv3 : TEXCOORD3;
    float3 uv4 : TEXCOORD4;
    float3 uv5 : TEXCOORD5;
    float3 uv6 : TEXCOORD6;
    float3 uv7 : TEXCOORD7;
    float3 uv8 : TEXCOORD8;
    float2 uv10 : TEXCOORD10;
    float4 uv14 : TEXCOORD14;
};

struct Targets
{
    float4 rt0 : SV_Target0;
    float4 rt1 : SV_Target1;
    float4 rt2 : SV_Target2;
    float4 rt3 : SV_Target3;
    float2 velocity : SV_Target4;
};

// Explicit high half of the unsigned product, without requiring Int64Ops.
uint mulHigh(uint a, uint b)
{
    uint lo = (a & 65535u) * (b & 65535u);
    uint mid = (a >> 16) * (b & 65535u) + (lo >> 16);
    uint carry = (a & 65535u) * (b >> 16) + (mid & 65535u);
    return (a >> 16) * (b >> 16) + (mid >> 16) + (carry >> 16);
}

// DXIL unordered comparison (0 >= x or unordered), including both zeros.
bool nonPositiveOrNaN(float x)
{
    return (x <= 0.0f) | ((asuint(x) & 0x7fffffffu) > 0x7f800000u);
}

bool infiniteBits(float x)
{
    return (asuint(x) & 0x7fffffffu) == 0x7f800000u;
}

// Three adjacent layer scalars share one load. The stride is 128 bytes;
// the largest offset here is 52 + 12 bytes of bias. In the last valid
// record that reaches the clamp exactly. Beyond it all three addresses
// collapse to the first word at the clamp.
float3 layerTriple(uint address)
{
    float3 values = layers.Load<float3>(min(address, 0x7fffffc0u));
    return address >= 0x7fffffc0u ? values.xxx : values;
}

Targets main(Input input)
{
    Targets output = (Targets)0;

    // The user-data zero keeps the two indexed rows dynamic on NVIDIA mesh draws.
    float3 origin = viewOrigin.xyz;
    uint materialBase = ud[3u + ud[4].y].z;
    uint biases = ud[4u + ud[4].y].z;
    uint materialBias = (biases >> 24u) & 12u;
    uint materialLimit = 0x7fffffc0u - materialBias;
    uint v33 = material.Load(min(materialBase + 8u, materialLimit) + materialBias);
    uint v105 = biases >> 22u;
    uint v107 = 48u + (v105 & 12u);
    float3 v108 = instanceData.Load<float3>(v107);
    uint4 v154 = asuint(c128[7u]);
    float v158 = asfloat(v154.x);
    bool v159 = v158 == 2.0f;
    bool v160 = v158 == 1.0f;
    bool v161 = v154.y != 1065353216u;
    float v163 = v159 ? input.uv0.z : input.uv1.x;
    float v165 = v159 ? input.uv0.w : input.uv1.y;
    float v168 = v160 ? input.uv0.x : v163;
    float v169 = v160 ? input.uv0.y : v165;

    uint v186;
    if (v161)
    {
        v186 = 67u;
    }
    else
    {
        v186 = 64u;
    }
    float v188 = input.uv3.z - origin.z;
    float v190 = input.uv3.x - origin.x;
    float v192 = input.uv3.y - origin.y;
    float v193 = v190 - v108.x;
    float v194 = v192 - v108.y;
    float v202 = 0.001953125f * v193;
    float v203 = mad(-0.001953125f, v194, 1.0f);
    SamplerState v206 = SamplerDescriptorHeap[67u];
    SamplerState v207 = SamplerDescriptorHeap[64u];
    SamplerState v210 = SamplerDescriptorHeap[75u];
    Texture2D<float4> v214 = ResourceDescriptorHeap[(min((v33 & 134217727u), 606782u))];
    SamplerState v216 = SamplerDescriptorHeap[v186];

    // Blend painted vertex weights with the material mask.
    float4 v217 = v214.Sample(v216, float2(v168, v169));
    float4 v221 = c128[3u];
    float v227 = 1.0f - input.color1.x;
    float v229 = v227 - input.color1.y;
    uint4 v230 = asuint(c130[1u]);
    float v233 = v229 - input.color1.z;
    bool v236 = 0.0f < input.color3;
    bool v237 = v230.z != 0u;
    float v238 = v237 ? 1.0f : 0.0f;
    float v239 = v221.y * v238;
    float v240 = v221.x * v238;
    float v241 = v221.w * v238;
    float v242 = v221.z * v238;
    bool v243 = v237 && v236;
    float v244 = v243 ? 1.0f : 0.0f;
    float v245 = v244 * input.color3;
    float v246 = 1.0f - v217.x;
    float v247 = input.color1.y - v217.y;
    float v248 = input.color1.x - v217.x;
    float v249 = input.color1.z - v217.z;
    float v250 = v246 - v217.y;
    float v252 = mad(v247, input.color1.w, v217.y);
    float v253 = mad(v248, input.color1.w, v217.x);
    float v254 = v250 - v217.z;
    float v255 = saturate(v254);
    float v257 = mad(v249, input.color1.w, v217.z);
    float v261 = mad((saturate(v233) - v255), input.color1.w, v255);
    float v263 = mad(saturate(v253), v240, (saturate(v252) * v239));
    float v265 = mad(saturate(v261), v241, v263);
    float v266 = mad(saturate(v257), v242, v265);
    bool v267 = asfloat(0x3C23D70Au) < v266;
    bool v268 = v267 || v243;
    bool v269 = !v268;

    float v3121;
    float v3122;
    float v3123;
    float v3124;
    float v3125;
    float v3126;
    float v3127;
    float v3128;
    float v3129;
    float v3130;
    float v3131;
    if (v269)
    {
        v3121 = 0.0f;
        v3122 = 0.0f;
        v3123 = 0.0f;
        v3124 = 0.0f;
        v3125 = 0.0f;
        v3126 = 0.0f;
        v3127 = 0.0f;
        v3128 = 0.0f;
        v3129 = 0.0f;
        v3130 = 0.0f;
        v3131 = 0.0f;
    }
    else
    {
        float v283 = input.uv2.y * input.uv2.y;
        float v288 = mad(input.uv2.x, input.uv2.x, v283);
        float v293 = mad(input.uv2.z, input.uv2.z, v288);
        float v296 = max(v293, asfloat(0x00800000u));
        float v297 = rsqrt(v296);
        uint v298 = v105 & 12u;
        uint2 v300 = instanceData.Load2((320u + v298));
        uint3 v304 = instanceData.Load3((340u + v298));
        float v307 = v297 * input.uv2.z;
        float v308 = v297 * input.uv2.x;
        float v309 = v297 * input.uv2.y;
        float v311 = asfloat(0x3F333333u) - abs(v307);
        bool v312 = nonPositiveOrNaN(v311);
        Texture2D<float4> v319 = ResourceDescriptorHeap[(min((v300.y & 134217727u), 606782u))];
        Texture2D<float4> v320 = ResourceDescriptorHeap[(min((v300.x & 134217727u), 606782u))];

        float v1776;
        float v1777;
        float v1778;
        float v1779;
        float v1780;
        float v1781;
        float v1782;
        float v1783;
        float v1784;
        float v1785;
        if (v312)
        {
            v1776 = 0.0f;
            v1777 = 0.0f;
            v1778 = 0.0f;
            v1779 = 0.0f;
            v1780 = 0.0f;
            v1781 = 1.0f;
            v1782 = 0.0f;
            v1783 = 0.0f;
            v1784 = 0.0f;
            v1785 = 0.0f;
        }
        else
        {
            uint v323 = 2147483647u & asuint(v307);
            float v325 = log2(abs(v308));
            float v326 = asfloat(v323);
            float v327 = asfloat(0x3E99999Au) + v326;
            float v328 = log2(v326);
            float v330 = log2(abs(v309));
            float v333 = exp2((12.0f * v325));
            float v335 = exp2((12.0f * v328));
            float v336 = exp2((12.0f * v330));
            float v337 = v333 * v311;
            bool v338 = v311 == 0.0f;
            float v339 = v338 ? 0.0f : v337;
            float v340 = v335 * v327;
            bool v341 = v327 == 0.0f;
            float v342 = v341 ? 0.0f : v340;
            float v344 = v336 * v311;
            float v345 = v338 ? 0.0f : v344;
            float v346 = mad((v336 + v333), v311, v342);
            float v347 = 1.0f / v346;
            float v348 = v339 * v347;
            bool v349 = v339 == 0.0f;
            float v350 = v349 ? 0.0f : v348;
            float v351 = v345 * v347;
            bool v352 = v345 == 0.0f;
            float v353 = v352 ? 0.0f : v351;
            float v354 = v342 * v347;
            bool v355 = v342 == 0.0f;
            float v356 = v355 ? 0.0f : v354;
            bool v357 = 0.25f <= v350;
            uint v358 = v357 ? 1u : 0u;
            bool v359 = 0.25f <= v353;
            uint v360 = v359 ? 1u : 0u;
            bool v361 = 0.25f <= v356;
            uint v364 = (v360 + v358) + uint(v361);
            bool v365 = 1u != v364;

            float v384;
            float v385;
            float v386;
            if (v365)
            {
                v384 = v356;
                v385 = v353;
                v386 = v350;
            }
            else
            {
                float v367 = max(v350, v353);
                float v368 = max(v367, v356);
                float v369 = max(0.0f, v368);
                bool v370 = v369 == v356;
                bool v371 = v369 == v353;
                bool v372 = v369 == v350;
                float v373 = v370 ? 0.0f : v353;
                float v374 = v370 ? 1.0f : v356;
                bool v375 = v371 || v370;
                float v376 = v375 ? 0.0f : v350;
                float v377 = v371 ? 1.0f : v373;
                float v378 = v372 ? 1.0f : v376;
                float v379 = v372 ? 0.0f : v377;
                bool v380 = v372 || v371;
                float v381 = v380 ? 0.0f : v374;
                v384 = v381;
                v385 = v379;
                v386 = v378;
            }
            float v387 = v188 - v108.z;
            float v388 = 0.001953125f * v387;
            float v389 = asfloat(0xB9800000u) + v202;
            float v390 = asfloat(0xB9800000u) + v203;
            float v391 = asfloat(0x39800000u) + v202;
            float v392 = asfloat(0x39800000u) + v203;

            // Gather layer IDs at mip 1 and the corresponding weights at mip 0.
            float4 v393 = v319.SampleLevel(fixedSampler, float2(v389, v390), 1.0f);
            float4 v398 = v319.SampleLevel(fixedSampler, float2(v391, v390), 1.0f);
            float4 v403 = v320.SampleLevel(fixedSampler, float2(v391, v390), 0.0f);
            float4 v407 = v319.SampleLevel(fixedSampler, float2(v391, v392), 1.0f);
            float4 v412 = v320.SampleLevel(fixedSampler, float2(v391, v392), 0.0f);
            float4 v416 = v319.SampleLevel(fixedSampler, float2(v389, v392), 1.0f);
            float4 v421 = v320.SampleLevel(fixedSampler, float2(v389, v392), 0.0f);
            float4 v425 = v320.SampleLevel(fixedSampler, float2(v389, v390), 0.0f);
            float v429 = 255.0f * v393.x;
            float v430 = 255.0f * v393.w;
            float v431 = 255.0f * v398.x;
            float v432 = 255.0f * v398.y;
            float v433 = 1.0f - v403.y;
            uint v434 = uint(v429);
            float v435 = 255.0f * v393.y;
            float v437 = 255.0f * v393.z;
            float v438 = 255.0f * v398.w;
            float v439 = 255.0f * v398.z;
            float v440 = 255.0f * v407.x;
            float v441 = 255.0f * v407.y;
            float v442 = 255.0f * v407.z;
            uint v443 = uint(v437);
            bool v444 = v434 == uint(v431);
            float v445 = 1.0f - v412.y;
            float v446 = v412.y - v421.y;
            uint v447 = uint(v435);
            float v449 = v433 - v403.x;
            float v450 = 255.0f * v407.w;
            float v451 = 255.0f * v416.x;
            float v452 = 255.0f * v416.y;
            float v453 = 255.0f * v416.z;
            float v454 = 255.0f * v416.w;
            float v455 = 1.0f - v421.y;
            float v456 = v403.x - v425.x;
            float v458 = v449 - v403.z;
            float v459 = saturate(v458);
            bool v460 = v447 == uint(v432);
            float v461 = v403.z - v425.z;
            float v462 = v403.y - v425.y;
            uint v463 = uint(v451);
            float v464 = v455 - v421.x;
            bool v465 = v443 == uint(v439);
            float v466 = v445 - v412.x;
            float v467 = v412.x - v421.x;
            float v468 = v464 - v421.z;
            float v469 = saturate(v468);
            float v470 = v460 ? 1.0f : 0.0f;
            float v471 = mad(v470, v462, v425.y);
            bool v472 = v434 == v463;
            float v473 = v466 - v412.z;
            float v475 = v412.z - v421.z;
            float v476 = v421.y - v425.y;
            float v477 = v465 ? 1.0f : 0.0f;
            float v478 = mad(v477, v461, v425.z);
            float v479 = v421.y - v471;
            float v480 = v421.x - v425.x;
            float v481 = v444 ? 1.0f : 0.0f;
            float v482 = mad(v481, v456, v425.x);
            uint v485 = uint(v452);
            float v486 = v421.x - v482;
            float v487 = v421.z - v478;
            float v489 = v421.z - v425.z;
            float v490 = v472 ? 1.0f : 0.0f;
            bool v494 = v447 == v485;
            float v495 = float(v434);
            float v496 = -(v490 * v480);
            float v497 = mad(v481, v456, v496);
            float v498 = v481 * v456;
            uint v500 = uint(v453);
            float v504 = v494 ? 1.0f : 0.0f;
            bool v506 = v443 == v500;
            uint v507 = uint(v438);
            uint v508 = uint(v454);
            float v509 = saturate(v473) - v469;
            float v510 = -(v504 * v476);
            float v511 = mad(v470, v462, v510);
            float v512 = v470 * v462;
            bool v514 = v463 == uint(v440);
            uint v516 = uint(float(v447));
            float v518 = mad(2048.0f, v202, -0.5f);
            float v520 = v506 ? 1.0f : 0.0f;
            float v522 = frac(v518);
            bool v523 = v522 >= 1.0f;
            float v524 = v523 ? asfloat(0x3F7FFFFFu) : v522;
            uint v525 = uint(float(v443));
            float v526 = -(v520 * v489);
            float v527 = mad(v477, v461, v526);
            float v528 = 1.0f - v425.y;
            float v529 = mad(v524, v498, v425.x);
            float v530 = v477 * v461;
            float v531 = mad(v524, v512, v425.y);
            float v532 = float(v500);
            float v533 = v528 - v425.x;
            float v535 = mad(v524, v530, v425.z);
            float v536 = v533 - v425.z;
            float v537 = saturate(v536);
            float v539 = v459 - v537;
            float v540 = v514 ? 1.0f : 0.0f;
            float v541 = float(v463);
            float v543 = mad(v540, v467, v486);
            bool v545 = v485 == uint(v441);
            float v548 = -(v524 * v498);
            float v549 = mad(v490, v480, v548);
            float v552 = v545 ? 1.0f : 0.0f;
            float v553 = mad(v552, v446, v479);
            uint v556 = v434 << 7u;
            uint v557 = biases >> 28u;
            uint v558 = v557 & 12u;
            float4 v561 = layers.Load<float4>((min((v556 + v558), 2147483584u)));
            uint v567 = 2147483584u - v558;
            uint v569 = (min((v556 + 120u), v567)) + v558;
            uint v570 = layers.Load(v569);
            uint v572 = uint(float(v485));
            bool v574 = v500 == uint(v442);
            uint v576 = (v556 + 16u) + v558;
            float v578 = layers.Load<float>((min(v576, 2147483584u)));
            float v581 = v574 ? 1.0f : 0.0f;
            float v583 = mad(v581, v475, v487);
            uint v585 = uint(v430);
            float v588 = -(v524 * v512);
            float v589 = mad(v504, v476, v588);
            float v590 = -(v524 * v530);
            float v591 = mad(v520, v489, v590);
            float3 triplet595 = layerTriple(v556 + 32u + ((biases >> 28u) & 12u));
            float v595 = triplet595.x;
            float v600 = triplet595.y;
            float v605 = triplet595.z;
            bool v607 = v585 == v507;
            bool v608 = v525 == uint(v532);
            bool v612 = v508 == uint(v450);
            bool v614 = v585 == v508;
            float v615 = v612 ? 1.0f : 0.0f;
            float v617 = v607 ? 1.0f : 0.0f;
            float v618 = mad(v617, v539, v537);
            bool v620 = abs(v386) > 0.0f;
            float v622 = v469 - v618;
            float v623 = v469 - v537;
            float v624 = mad(v615, v509, v622);
            float v628 = mad(2048.0f, v203, -0.5f);
            bool v630 = uint(v495) == uint(v541);
            float v631 = v614 ? 1.0f : 0.0f;
            float v633 = frac(v628);
            bool v634 = v633 >= 1.0f;
            float v635 = v634 ? asfloat(0x3F7FFFFFu) : v633;
            float v637 = -(v631 * v623);
            float v638 = mad(v617, v539, v637);
            float v639 = v617 * v539;
            float v642 = mad(v524, v639, v537);
            bool v643 = v516 == v572;
            bool v644 = uint(float(v585)) == uint(float(v508));
            float v645 = v630 ? 1.0f : 0.0f;
            float v646 = mad(v645, v543, v497);
            float v647 = v608 ? 1.0f : 0.0f;
            float v648 = mad(v647, v583, v527);
            float v649 = -(v524 * v639);
            float v650 = mad(v631, v623, v649);
            float v651 = mad(v646, v524, v549);
            float v652 = v643 ? 1.0f : 0.0f;
            float v653 = mad(v652, v553, v511);
            float v654 = mad(v648, v524, v591);
            float v655 = v644 ? 1.0f : 0.0f;
            float v656 = mad(v655, v624, v638);
            float v657 = mad(v651, v635, v529);
            float v658 = mad(v653, v524, v589);
            float v659 = mad(v654, v635, v535);
            float v660 = mad(v656, v524, v650);
            float v661 = mad(v658, v635, v531);
            float v662 = mad(v660, v635, v642);
            bool v663 = 1.0f == v578;
            float v664 = v663 ? v561.x : 64.0f;
            float v665 = v663 ? v561.z : 0.0f;
            float v666 = mad(v664, v202, v665);
            float v667 = v663 ? v561.y : 64.0f;
            float v668 = v663 ? v561.w : 0.0f;
            float v669 = mad(v667, v388, v668);
            uint v671 = min((v570 & 134217727u), 606782u);
            Texture2D<float4> v673 = ResourceDescriptorHeap[NonUniformResourceIndex(v671)];

            float v685;
            float v686;
            float v687;
            if (v620)
            {
                float v676 = mad(v667, v203, v668);
                float4 v677 = v673.Sample(v206, float2(v676, v669));
                v685 = (v677.z * v386);
                v686 = (v677.w * v386);
                v687 = (v677.y * v386);
            }
            else
            {
                v685 = 0.0f;
                v686 = 0.0f;
                v687 = 0.0f;
            }
            bool v688 = 0.0f < v385;
            bool v689 = 0.0f > v385;
            bool v690 = v688 || v689;

            float v701;
            float v702;
            float v703;
            if (v690)
            {
                float4 v693 = v673.Sample(v206, float2(v666, v669));
                float v697 = mad(v693.y, v385, v687);
                float v698 = mad(v693.z, v385, v685);
                float v699 = mad(v693.w, v385, v686);
                v701 = v698;
                v702 = v699;
                v703 = v697;
            }
            else
            {
                v701 = v685;
                v702 = v686;
                v703 = v687;
            }
            float v704 = v701 - v600;
            float v705 = v704 * v595;
            uint v706 = v447 << 7u;
            uint v708 = v557 & 12u;
            uint v709 = (v706 + 16u) + v708;
            float v711 = layers.Load<float>((min(v709, 2147483584u)));
            float4 v715 = layers.Load<float4>((min((v706 + v708), 2147483584u)));
            uint v721 = 2147483584u - v708;
            uint v723 = (min((v706 + 120u), v721)) + v708;
            uint v724 = layers.Load(v723);
            float3 triplet729 = layerTriple(v706 + 32u + ((biases >> 28u) & 12u));
            float v729 = triplet729.x;
            float v734 = triplet729.y;
            float v739 = triplet729.z;
            bool v741 = 1.0f == v711;
            float v742 = v741 ? v715.x : 64.0f;
            float v743 = v741 ? v715.z : 0.0f;
            float v744 = mad(v742, v202, v743);
            float v745 = v741 ? v715.y : 64.0f;
            float v746 = v741 ? v715.w : 0.0f;
            float v747 = mad(v745, v388, v746);
            uint v749 = min((v724 & 134217727u), 606782u);
            Texture2D<float4> v751 = ResourceDescriptorHeap[NonUniformResourceIndex(v749)];

            float v763;
            float v764;
            float v765;
            if (v620)
            {
                float v754 = mad(v745, v203, v746);
                float4 v755 = v751.Sample(v206, float2(v754, v747));
                v763 = (v755.z * v386);
                v764 = (v755.w * v386);
                v765 = (v755.y * v386);
            }
            else
            {
                v763 = 0.0f;
                v764 = 0.0f;
                v765 = 0.0f;
            }

            float v776;
            float v777;
            float v778;
            if (v690)
            {
                float4 v768 = v751.Sample(v206, float2(v744, v747));
                float v772 = mad(v768.y, v385, v765);
                float v773 = mad(v768.z, v385, v763);
                float v774 = mad(v768.w, v385, v764);
                v776 = v773;
                v777 = v774;
                v778 = v772;
            }
            else
            {
                v776 = v763;
                v777 = v764;
                v778 = v765;
            }
            float v779 = v776 - v734;
            float v780 = v779 * v729;
            uint v781 = v443 << 7u;
            uint v783 = (v781 + 16u) + v708;
            float v785 = layers.Load<float>((min(v783, 2147483584u)));
            float4 v789 = layers.Load<float4>((min((v781 + v708), 2147483584u)));
            uint v796 = (min((v781 + 120u), v721)) + v708;
            uint v797 = layers.Load(v796);
            float3 triplet802 = layerTriple(v781 + 32u + ((biases >> 28u) & 12u));
            float v802 = triplet802.x;
            float v807 = triplet802.y;
            float v812 = triplet802.z;
            bool v814 = 1.0f == v785;
            float v815 = v814 ? v789.y : 64.0f;
            float v816 = v814 ? v789.w : 0.0f;
            float v817 = mad(v815, v388, v816);
            float v818 = v814 ? v789.x : 64.0f;
            float v819 = v814 ? v789.z : 0.0f;
            float v820 = mad(v818, v202, v819);
            uint v822 = min((v797 & 134217727u), 606782u);
            Texture2D<float4> v824 = ResourceDescriptorHeap[NonUniformResourceIndex(v822)];

            float v836;
            float v837;
            float v838;
            if (v620)
            {
                float v827 = mad(v815, v203, v816);
                float4 v828 = v824.Sample(v206, float2(v827, v817));
                v836 = (v828.z * v386);
                v837 = (v828.w * v386);
                v838 = (v828.y * v386);
            }
            else
            {
                v836 = 0.0f;
                v837 = 0.0f;
                v838 = 0.0f;
            }

            float v849;
            float v850;
            float v851;
            if (v690)
            {
                float4 v841 = v824.Sample(v206, float2(v820, v817));
                float v845 = mad(v841.y, v385, v838);
                float v846 = mad(v841.z, v385, v836);
                float v847 = mad(v841.w, v385, v837);
                v849 = v846;
                v850 = v847;
                v851 = v845;
            }
            else
            {
                v849 = v836;
                v850 = v837;
                v851 = v838;
            }
            float v852 = v849 - v807;
            float v853 = v852 * v802;
            uint v854 = v585 << 7u;
            uint v856 = (v854 + 16u) + v708;
            float v858 = layers.Load<float>((min(v856, 2147483584u)));
            float4 v862 = layers.Load<float4>((min((v854 + v708), 2147483584u)));
            uint v869 = (min((v854 + 120u), v721)) + v708;
            uint v870 = layers.Load(v869);
            float3 triplet875 = layerTriple(v854 + 32u + ((biases >> 28u) & 12u));
            float v875 = triplet875.x;
            float v880 = triplet875.y;
            float v885 = triplet875.z;
            bool v887 = 1.0f == v858;
            float v888 = v887 ? v862.x : 64.0f;
            float v889 = v887 ? v862.z : 0.0f;
            float v890 = mad(v888, v202, v889);
            float v891 = v887 ? v862.y : 64.0f;
            float v892 = v887 ? v862.w : 0.0f;
            float v893 = mad(v891, v388, v892);
            uint v895 = min((v870 & 134217727u), 606782u);
            Texture2D<float4> v897 = ResourceDescriptorHeap[NonUniformResourceIndex(v895)];

            float v909;
            float v910;
            float v911;
            if (v620)
            {
                float v900 = mad(v891, v203, v892);
                float4 v901 = v897.Sample(v206, float2(v900, v893));
                v909 = (v901.z * v386);
                v910 = (v901.w * v386);
                v911 = (v901.y * v386);
            }
            else
            {
                v909 = 0.0f;
                v910 = 0.0f;
                v911 = 0.0f;
            }

            float v922;
            float v923;
            float v924;
            if (v690)
            {
                float4 v914 = v897.Sample(v206, float2(v890, v893));
                float v918 = mad(v914.y, v385, v911);
                float v919 = mad(v914.z, v385, v909);
                float v920 = mad(v914.w, v385, v910);
                v922 = v919;
                v923 = v920;
                v924 = v918;
            }
            else
            {
                v922 = v909;
                v923 = v910;
                v924 = v911;
            }
            float v925 = max(asfloat(0x3C23D70Au), v705);
            float v926 = max(asfloat(0x3C23D70Au), v780);
            float v927 = max(asfloat(0x3C23D70Au), v853);
            float v928 = v922 - v880;
            float v930 = saturate((v925 * v657));
            float v932 = saturate((v926 * v661));
            float v934 = saturate((v927 * v659));
            float v951 = mad(-19.0f, (saturate((asfloat(0x3FE08FB8u) * (asfloat(0xBE4CCCCDu) + v605)))), 20.0f);
            float v952 = mad(-19.0f, (saturate((asfloat(0x3FE08FB8u) * (asfloat(0xBE4CCCCDu) + v739)))), 20.0f);
            float v970 = max(asfloat(0x3C23D70Au), (v928 * v875));
            float v972 = saturate((v970 * v662));
            float v973 = max(v930, v932);
            float v974 = max(v973, v934);
            float v975 = max(v974, v972);
            float v976 = 1.0f / v975;
            float v977 = v930 * v976;
            bool v978 = v930 == 0.0f;
            float v979 = v978 ? 0.0f : v977;
            float v980 = v932 * v976;
            bool v981 = v932 == 0.0f;
            float v982 = v981 ? 0.0f : v980;
            float v983 = v934 * v976;
            bool v984 = v934 == 0.0f;
            float v985 = v984 ? 0.0f : v983;
            float v986 = v972 * v976;
            bool v987 = v972 == 0.0f;
            float v988 = v987 ? 0.0f : v986;
            float v993 = log2(v979);
            float v994 = mad(-19.0f, (saturate((asfloat(0x3FE08FB8u) * (asfloat(0xBE4CCCCDu) + v812)))), 20.0f);
            float v995 = mad(-19.0f, (saturate((asfloat(0x3FE08FB8u) * (asfloat(0xBE4CCCCDu) + v885)))), 20.0f);
            float v996 = log2(v982);
            float v997 = log2(v985);
            float v999 = log2(v988);
            float v1002 = exp2((v993 * v951));
            float v1004 = exp2((v996 * v952));
            float v1005 = exp2((v997 * v994));
            float v1006 = asfloat(0xBA83126Fu) + v1002;
            float v1007 = exp2((v999 * v995));
            float v1008 = asfloat(0xBA83126Fu) + v1004;
            float v1009 = asfloat(0xBA83126Fu) + v1005;
            float v1011 = asfloat(0xBA83126Fu) + v1007;
            float v1013 = (v1006 + v1008) + (v1009 + v1011);
            float v1014 = 1.0f / v1013;
            float v1015 = v1006 * v1014;
            bool v1016 = v1006 == 0.0f;
            float v1017 = v1016 ? 0.0f : v1015;
            float v1018 = saturate(v1017);
            float v1019 = v1008 * v1014;
            bool v1020 = v1008 == 0.0f;
            float v1021 = v1020 ? 0.0f : v1019;
            float v1022 = v1009 * v1014;
            bool v1023 = v1009 == 0.0f;
            float v1024 = v1023 ? 0.0f : v1022;
            float v1025 = v1011 * v1014;
            bool v1026 = v1011 == 0.0f;
            float v1027 = v1026 ? 0.0f : v1025;
            uint2 v944 = instanceData.Load2((332u + v298));
            float v947 = mad(0.9921875f, v202, 0.00390625f);
            float v948 = mad(0.9921875f, v203, 0.00390625f);
            float v949 = mad(0.984375f, v202, 0.0078125f);
            float v950 = mad(0.984375f, v203, 0.0078125f);
            Texture2D<float4> v956 = ResourceDescriptorHeap[(min((v944.x & 134217727u), 606782u))];
            float4 v957 = v956.Sample(v207, float2(v949, v950));
            Texture2D<float4> v964 = ResourceDescriptorHeap[(min((v944.y & 134217727u), 606782u))];
            float4 v965 = v964.Sample(v207, float2(v947, v948));
            bool v1028 = asfloat(0x3D25AEE6u) < v957.x;
            float v1031 = log2((asfloat(0x3F72A76Fu) * (asfloat(0x3D6147AEu) + v957.x)));
            float v1033 = exp2((asfloat(0x4019999Au) * v1031));
            float v1034 = asfloat(0x3D9E8391u) * v957.x;
            float v1035 = v1028 ? v1033 : v1034;
            bool v1036 = asfloat(0x3D25AEE6u) < v957.y;
            float v1039 = log2((asfloat(0x3F72A76Fu) * (asfloat(0x3D6147AEu) + v957.y)));
            float v1041 = exp2((asfloat(0x4019999Au) * v1039));
            float v1042 = asfloat(0x3D9E8391u) * v957.y;
            float v1043 = v1036 ? v1041 : v1042;
            bool v1044 = asfloat(0x3D25AEE6u) < v957.z;
            float v1047 = log2((asfloat(0x3F72A76Fu) * (asfloat(0x3D6147AEu) + v957.z)));
            float v1049 = exp2((asfloat(0x4019999Au) * v1047));
            float v1050 = asfloat(0x3D9E8391u) * v957.z;
            float v1051 = v1044 ? v1049 : v1050;
            bool v1052 = nonPositiveOrNaN(v1018);

            float v1219;
            float v1220;
            float v1221;
            float v1222;
            float v1223;
            float v1224;
            float v1225;
            float v1226;
            float v1227;
            if (v1052)
            {
                v1219 = 0.0f;
                v1220 = 0.0f;
                v1221 = 0.0f;
                v1222 = 0.0f;
                v1223 = 0.0f;
                v1224 = 0.0f;
                v1225 = 0.0f;
                v1226 = 0.0f;
                v1227 = 0.0f;
            }
            else
            {
                float3 triplet1057 = layerTriple(v556 + 44u + ((biases >> 28u) & 12u));
                float v1057 = triplet1057.z;
                uint v1060 = (v556 + 112u) + v708;
                uint v1062 = layers.Load((min(v1060, 2147483584u)));
                float3 triplet1067 = layerTriple(v556 + 20u + ((biases >> 28u) & 12u));
                float v1067 = triplet1067.x;
                float v1072 = triplet1067.y;
                float v1077 = triplet1067.z;
                float v1082 = triplet1057.x;
                float v1087 = triplet1057.y;
                uint v1091 = (min((v556 + 116u), v721)) + v708;
                uint v1092 = layers.Load(v1091);
                uint v1095 = min((v1062 & 134217727u), 606782u);
                Texture2D<float4> v1097 = ResourceDescriptorHeap[NonUniformResourceIndex(v1095)];

                float v1109;
                float v1110;
                float v1111;
                if (v620)
                {
                    float v1100 = mad(v667, v203, v668);
                    float4 v1101 = v1097.Sample(v206, float2(v1100, v669));
                    v1109 = (v1101.z * v386);
                    v1110 = (v1101.y * v386);
                    v1111 = (v1101.x * v386);
                }
                else
                {
                    v1109 = 0.0f;
                    v1110 = 0.0f;
                    v1111 = 0.0f;
                }

                float v1122;
                float v1123;
                float v1124;
                if (v690)
                {
                    float4 v1114 = v1097.Sample(v206, float2(v666, v669));
                    float v1118 = mad(v1114.x, v385, v1111);
                    float v1119 = mad(v1114.y, v385, v1110);
                    float v1120 = mad(v1114.z, v385, v1109);
                    v1122 = v1120;
                    v1123 = v1119;
                    v1124 = v1118;
                }
                else
                {
                    v1122 = v1109;
                    v1123 = v1110;
                    v1124 = v1111;
                }
                bool v1126 = 0.0f < v1067;
                float v1127 = 1.0f - v702;
                float v1128 = v1057 * v1043;
                bool v1129 = v1057 == 0.0f;
                float v1130 = v1129 ? 0.0f : v1128;
                float v1131 = v1057 * v1035;
                float v1132 = v1129 ? 0.0f : v1131;
                float v1133 = mad(asfloat(0x3E59999Au), v1124, (asfloat(0x3F372474u) * v1123));
                float v1134 = v1057 * v1051;
                float v1135 = v1129 ? 0.0f : v1134;
                float v1136 = v1126 ? v1127 : v702;
                float v1137 = v1067 * v702;
                float v1138 = mad(asfloat(0x3D93A92Au), v1122, v1133);
                float v1139 = v1087 * v1136;
                float v1140 = -v1123;
                float v1141 = mad(v1130, v1138, v1140);
                float v1142 = -v1124;
                float v1143 = mad(v1132, v1138, v1142);
                float v1144 = -v1122;
                float v1145 = mad(v1135, v1138, v1144);
                float v1146 = mad(v1141, v1139, v1123);
                float v1147 = mad(v1143, v1139, v1124);
                float v1148 = mad(v1145, v1139, v1122);
                float v1149 = v1072 * v965.x;
                float v1150 = v1072 * v965.y;
                float v1152 = v1072 * v965.z;
                float v1153 = mad(asfloat(0x3E59999Au), v1147, (asfloat(0x3F372474u) * v1146));
                float v1154 = mad(asfloat(0x3D93A92Au), v1148, v1153);
                float v1155 = -v1147;
                float v1156 = mad(v1149, v1154, v1155);
                float v1157 = -v1146;
                float v1158 = mad(v1150, v1154, v1157);
                float v1159 = -v1148;
                float v1160 = mad(v1152, v1154, v1159);
                float v1161 = mad(v1156, v1137, v1147);
                float v1162 = mad(v1158, v1137, v1146);
                float v1163 = mad(v1160, v1137, v1148);
                uint v1165 = min((v1092 & 134217727u), 606782u);
                Texture2D<float4> v1167 = ResourceDescriptorHeap[NonUniformResourceIndex(v1165)];

                float v1177;
                float v1178;
                if (v620)
                {
                    float v1170 = mad(v667, v203, v668);
                    float4 v1171 = v1167.Sample(v206, float2(v1170, v669));
                    v1177 = (v1171.y * v386);
                    v1178 = (v1171.x * v386);
                }
                else
                {
                    v1177 = 0.0f;
                    v1178 = 0.0f;
                }

                float v1187;
                float v1188;
                if (v690)
                {
                    float4 v1181 = v1167.Sample(v206, float2(v666, v669));
                    float v1184 = mad(v1181.x, v385, v1178);
                    float v1185 = mad(v1181.y, v385, v1177);
                    v1187 = v1185;
                    v1188 = v1184;
                }
                else
                {
                    v1187 = v1177;
                    v1188 = v1178;
                }
                float v1192 = mad(v1187, 2.0f, -1.0f);
                float v1193 = mad(v1188, 2.0f, -1.0f);
                bool v1194 = 1.0f < v1077;
                bool v1195 = 1.0f > v1077;
                bool v1196 = v1194 || v1195;
                float v1197 = -v1192;
                float v1198 = mad(v1197, v1192, 1.0f);
                float v1199 = v1193 * v1077;
                float v1200 = v1192 * v1077;
                float v1201 = -v1193;
                float v1202 = mad(v1201, v1193, v1198);
                float v1204 = max(asfloat(0x38D1B717u), v1202);
                float v1205 = v1196 ? v1199 : v1193;
                float v1206 = mad(v1205, 0.5f, 0.5f);
                float v1207 = v1196 ? v1200 : v1192;
                float v1208 = mad(v1207, 0.5f, 0.5f);
                float v1209 = (v1018 * v702) * v1082;
                float v1211 = sqrt(v1204);
                float v1214 = mad(v1211, 0.5f, 0.5f);
                v1219 = v1209;
                v1220 = (v1163 * v1018);
                v1221 = (v1162 * v1018);
                v1222 = (v1161 * v1018);
                v1223 = (v1018 * v703);
                v1224 = (v1206 * v1018);
                v1225 = (v1208 * v1018);
                v1226 = (v1018 * v701);
                v1227 = (v1214 * v1018);
            }
            float v1228 = saturate(v1021);
            bool v1229 = nonPositiveOrNaN(v1228);

            float v1400;
            float v1401;
            float v1402;
            float v1403;
            float v1404;
            float v1405;
            float v1406;
            float v1407;
            float v1408;
            if (v1229)
            {
                v1400 = v1219;
                v1401 = v1220;
                v1402 = v1221;
                v1403 = v1222;
                v1404 = v1223;
                v1405 = v1224;
                v1406 = v1225;
                v1407 = v1226;
                v1408 = v1227;
            }
            else
            {
                uint v1231 = v447 << 7u;
                uint v1233 = biases >> 28u;
                uint v1234 = v1233 & 12u;
                float3 triplet1237 = layerTriple(v1231 + 44u + ((biases >> 28u) & 12u));
                float v1237 = triplet1237.z;
                uint v1240 = (v1231 + 112u) + v1234;
                uint v1242 = layers.Load((min(v1240, 2147483584u)));
                float3 triplet1247 = layerTriple(v1231 + 20u + ((biases >> 28u) & 12u));
                float v1247 = triplet1247.x;
                float v1252 = triplet1247.y;
                float v1257 = triplet1247.z;
                float v1262 = triplet1237.x;
                float v1267 = triplet1237.y;
                uint v1270 = 2147483584u - v1234;
                uint v1272 = (min((v1231 + 116u), v1270)) + v1234;
                uint v1273 = layers.Load(v1272);
                uint v1276 = min((v1242 & 134217727u), 606782u);
                Texture2D<float4> v1278 = ResourceDescriptorHeap[NonUniformResourceIndex(v1276)];

                float v1290;
                float v1291;
                float v1292;
                if (v620)
                {
                    float v1281 = mad(v745, v203, v746);
                    float4 v1282 = v1278.Sample(v206, float2(v1281, v747));
                    v1290 = (v1282.z * v386);
                    v1291 = (v1282.y * v386);
                    v1292 = (v1282.x * v386);
                }
                else
                {
                    v1290 = 0.0f;
                    v1291 = 0.0f;
                    v1292 = 0.0f;
                }

                float v1303;
                float v1304;
                float v1305;
                if (v690)
                {
                    float4 v1295 = v1278.Sample(v206, float2(v744, v747));
                    float v1299 = mad(v1295.x, v385, v1292);
                    float v1300 = mad(v1295.y, v385, v1291);
                    float v1301 = mad(v1295.z, v385, v1290);
                    v1303 = v1301;
                    v1304 = v1300;
                    v1305 = v1299;
                }
                else
                {
                    v1303 = v1290;
                    v1304 = v1291;
                    v1305 = v1292;
                }
                bool v1307 = 0.0f < v1247;
                float v1308 = 1.0f - v777;
                float v1309 = v1237 * v1043;
                bool v1310 = v1237 == 0.0f;
                float v1311 = v1310 ? 0.0f : v1309;
                float v1312 = v1237 * v1035;
                float v1313 = v1310 ? 0.0f : v1312;
                float v1314 = mad(asfloat(0x3E59999Au), v1305, (asfloat(0x3F372474u) * v1304));
                float v1315 = v1237 * v1051;
                float v1316 = v1310 ? 0.0f : v1315;
                float v1317 = v1307 ? v1308 : v777;
                float v1318 = v1247 * v777;
                float v1319 = mad(asfloat(0x3D93A92Au), v1303, v1314);
                float v1320 = v1267 * v1317;
                float v1321 = -v1304;
                float v1322 = mad(v1311, v1319, v1321);
                float v1323 = -v1305;
                float v1324 = mad(v1313, v1319, v1323);
                float v1325 = -v1303;
                float v1326 = mad(v1316, v1319, v1325);
                float v1327 = mad(v1322, v1320, v1304);
                float v1328 = mad(v1324, v1320, v1305);
                float v1329 = mad(v1326, v1320, v1303);
                float v1330 = v1252 * v965.x;
                float v1331 = v1252 * v965.y;
                float v1333 = v1252 * v965.z;
                float v1334 = mad(asfloat(0x3E59999Au), v1328, (asfloat(0x3F372474u) * v1327));
                float v1335 = mad(asfloat(0x3D93A92Au), v1329, v1334);
                float v1336 = -v1328;
                float v1337 = mad(v1330, v1335, v1336);
                float v1338 = -v1327;
                float v1339 = mad(v1331, v1335, v1338);
                float v1340 = -v1329;
                float v1341 = mad(v1333, v1335, v1340);
                float v1342 = mad(v1337, v1318, v1328);
                float v1343 = mad(v1339, v1318, v1327);
                float v1344 = mad(v1341, v1318, v1329);
                float v1345 = mad(v1342, v1228, v1222);
                float v1346 = mad(v1343, v1228, v1221);
                float v1347 = mad(v1344, v1228, v1220);
                uint v1349 = min((v1273 & 134217727u), 606782u);
                Texture2D<float4> v1351 = ResourceDescriptorHeap[NonUniformResourceIndex(v1349)];

                float v1361;
                float v1362;
                if (v620)
                {
                    float v1354 = mad(v745, v203, v746);
                    float4 v1355 = v1351.Sample(v206, float2(v1354, v747));
                    v1361 = (v1355.y * v386);
                    v1362 = (v1355.x * v386);
                }
                else
                {
                    v1361 = 0.0f;
                    v1362 = 0.0f;
                }

                float v1371;
                float v1372;
                if (v690)
                {
                    float4 v1365 = v1351.Sample(v206, float2(v744, v747));
                    float v1368 = mad(v1365.x, v385, v1362);
                    float v1369 = mad(v1365.y, v385, v1361);
                    v1371 = v1369;
                    v1372 = v1368;
                }
                else
                {
                    v1371 = v1361;
                    v1372 = v1362;
                }
                float v1373 = mad(v1371, 2.0f, -1.0f);
                float v1374 = mad(v1372, 2.0f, -1.0f);
                bool v1375 = 1.0f < v1257;
                bool v1376 = 1.0f > v1257;
                bool v1377 = v1375 || v1376;
                float v1379 = mad(v1228, v778, v1223);
                float v1380 = -v1373;
                float v1381 = mad(v1380, v1373, 1.0f);
                float v1382 = v1373 * v1257;
                float v1383 = v1374 * v1257;
                float v1384 = mad((v1228 * v777), v1262, v1219);
                float v1385 = mad(v1228, v776, v1226);
                float v1386 = -v1374;
                float v1387 = mad(v1386, v1374, v1381);
                float v1388 = max(asfloat(0x38D1B717u), v1387);
                float v1389 = v1377 ? v1382 : v1373;
                float v1390 = mad(v1389, 0.5f, 0.5f);
                float v1391 = v1377 ? v1383 : v1374;
                float v1392 = mad(v1391, 0.5f, 0.5f);
                float v1393 = sqrt(v1388);
                float v1394 = mad(v1390, v1228, v1225);
                float v1395 = mad(v1392, v1228, v1224);
                float v1396 = mad(v1393, 0.5f, 0.5f);
                float v1397 = mad(v1396, v1228, v1227);
                v1400 = v1384;
                v1401 = v1347;
                v1402 = v1346;
                v1403 = v1345;
                v1404 = v1379;
                v1405 = v1395;
                v1406 = v1394;
                v1407 = v1385;
                v1408 = v1397;
            }
            float v1409 = saturate(v1024);
            bool v1410 = nonPositiveOrNaN(v1409);

            float v1581;
            float v1582;
            float v1583;
            float v1584;
            float v1585;
            float v1586;
            float v1587;
            float v1588;
            float v1589;
            if (v1410)
            {
                v1581 = v1400;
                v1582 = v1401;
                v1583 = v1402;
                v1584 = v1403;
                v1585 = v1404;
                v1586 = v1405;
                v1587 = v1406;
                v1588 = v1407;
                v1589 = v1408;
            }
            else
            {
                uint v1412 = v443 << 7u;
                uint v1414 = biases >> 28u;
                uint v1415 = v1414 & 12u;
                float3 triplet1418 = layerTriple(v1412 + 44u + ((biases >> 28u) & 12u));
                float v1418 = triplet1418.z;
                uint v1421 = (v1412 + 112u) + v1415;
                uint v1423 = layers.Load((min(v1421, 2147483584u)));
                float3 triplet1428 = layerTriple(v1412 + 20u + ((biases >> 28u) & 12u));
                float v1428 = triplet1428.x;
                float v1433 = triplet1428.y;
                float v1438 = triplet1428.z;
                float v1443 = triplet1418.x;
                float v1448 = triplet1418.y;
                uint v1451 = 2147483584u - v1415;
                uint v1453 = (min((v1412 + 116u), v1451)) + v1415;
                uint v1454 = layers.Load(v1453);
                uint v1457 = min((v1423 & 134217727u), 606782u);
                Texture2D<float4> v1459 = ResourceDescriptorHeap[NonUniformResourceIndex(v1457)];

                float v1471;
                float v1472;
                float v1473;
                if (v620)
                {
                    float v1462 = mad(v815, v203, v816);
                    float4 v1463 = v1459.Sample(v206, float2(v1462, v817));
                    v1471 = (v1463.z * v386);
                    v1472 = (v1463.y * v386);
                    v1473 = (v1463.x * v386);
                }
                else
                {
                    v1471 = 0.0f;
                    v1472 = 0.0f;
                    v1473 = 0.0f;
                }

                float v1484;
                float v1485;
                float v1486;
                if (v690)
                {
                    float4 v1476 = v1459.Sample(v206, float2(v820, v817));
                    float v1480 = mad(v1476.x, v385, v1473);
                    float v1481 = mad(v1476.y, v385, v1472);
                    float v1482 = mad(v1476.z, v385, v1471);
                    v1484 = v1482;
                    v1485 = v1481;
                    v1486 = v1480;
                }
                else
                {
                    v1484 = v1471;
                    v1485 = v1472;
                    v1486 = v1473;
                }
                bool v1488 = 0.0f < v1428;
                float v1489 = 1.0f - v850;
                float v1490 = v1418 * v1043;
                bool v1491 = v1418 == 0.0f;
                float v1492 = v1491 ? 0.0f : v1490;
                float v1493 = v1418 * v1035;
                float v1494 = v1491 ? 0.0f : v1493;
                float v1495 = mad(asfloat(0x3E59999Au), v1486, (asfloat(0x3F372474u) * v1485));
                float v1496 = v1418 * v1051;
                float v1497 = v1491 ? 0.0f : v1496;
                float v1498 = v1488 ? v1489 : v850;
                float v1499 = v1428 * v850;
                float v1500 = mad(asfloat(0x3D93A92Au), v1484, v1495);
                float v1501 = v1448 * v1498;
                float v1502 = -v1485;
                float v1503 = mad(v1492, v1500, v1502);
                float v1504 = -v1486;
                float v1505 = mad(v1494, v1500, v1504);
                float v1506 = -v1484;
                float v1507 = mad(v1497, v1500, v1506);
                float v1508 = mad(v1503, v1501, v1485);
                float v1509 = mad(v1505, v1501, v1486);
                float v1510 = mad(v1507, v1501, v1484);
                float v1511 = v1433 * v965.x;
                float v1512 = v1433 * v965.y;
                float v1514 = v1433 * v965.z;
                float v1515 = mad(asfloat(0x3E59999Au), v1509, (asfloat(0x3F372474u) * v1508));
                float v1516 = mad(asfloat(0x3D93A92Au), v1510, v1515);
                float v1517 = -v1509;
                float v1518 = mad(v1511, v1516, v1517);
                float v1519 = -v1508;
                float v1520 = mad(v1512, v1516, v1519);
                float v1521 = -v1510;
                float v1522 = mad(v1514, v1516, v1521);
                float v1523 = mad(v1518, v1499, v1509);
                float v1524 = mad(v1520, v1499, v1508);
                float v1525 = mad(v1522, v1499, v1510);
                float v1526 = mad(v1523, v1409, v1403);
                float v1527 = mad(v1524, v1409, v1402);
                float v1528 = mad(v1525, v1409, v1401);
                uint v1530 = min((v1454 & 134217727u), 606782u);
                Texture2D<float4> v1532 = ResourceDescriptorHeap[NonUniformResourceIndex(v1530)];

                float v1542;
                float v1543;
                if (v620)
                {
                    float v1535 = mad(v815, v203, v816);
                    float4 v1536 = v1532.Sample(v206, float2(v1535, v817));
                    v1542 = (v1536.y * v386);
                    v1543 = (v1536.x * v386);
                }
                else
                {
                    v1542 = 0.0f;
                    v1543 = 0.0f;
                }

                float v1552;
                float v1553;
                if (v690)
                {
                    float4 v1546 = v1532.Sample(v206, float2(v820, v817));
                    float v1549 = mad(v1546.x, v385, v1543);
                    float v1550 = mad(v1546.y, v385, v1542);
                    v1552 = v1550;
                    v1553 = v1549;
                }
                else
                {
                    v1552 = v1542;
                    v1553 = v1543;
                }
                float v1554 = mad(v1552, 2.0f, -1.0f);
                float v1555 = mad(v1553, 2.0f, -1.0f);
                bool v1556 = 1.0f < v1438;
                bool v1557 = 1.0f > v1438;
                bool v1558 = v1556 || v1557;
                float v1560 = mad(v1409, v851, v1404);
                float v1561 = -v1554;
                float v1562 = mad(v1561, v1554, 1.0f);
                float v1563 = v1554 * v1438;
                float v1564 = v1555 * v1438;
                float v1565 = mad((v1409 * v850), v1443, v1400);
                float v1566 = mad(v1409, v849, v1407);
                float v1567 = -v1555;
                float v1568 = mad(v1567, v1555, v1562);
                float v1569 = max(asfloat(0x38D1B717u), v1568);
                float v1570 = v1558 ? v1563 : v1554;
                float v1571 = mad(v1570, 0.5f, 0.5f);
                float v1572 = v1558 ? v1564 : v1555;
                float v1573 = mad(v1572, 0.5f, 0.5f);
                float v1574 = sqrt(v1569);
                float v1575 = mad(v1571, v1409, v1406);
                float v1576 = mad(v1573, v1409, v1405);
                float v1577 = mad(v1574, 0.5f, 0.5f);
                float v1578 = mad(v1577, v1409, v1408);
                v1581 = v1565;
                v1582 = v1528;
                v1583 = v1527;
                v1584 = v1526;
                v1585 = v1560;
                v1586 = v1576;
                v1587 = v1575;
                v1588 = v1566;
                v1589 = v1578;
            }
            float v1590 = saturate(v1027);
            bool v1591 = nonPositiveOrNaN(v1590);

            float v1762;
            float v1763;
            float v1764;
            float v1765;
            float v1766;
            float v1767;
            float v1768;
            float v1769;
            float v1770;
            if (v1591)
            {
                v1762 = v1581;
                v1763 = v1582;
                v1764 = v1583;
                v1765 = v1584;
                v1766 = v1585;
                v1767 = v1586;
                v1768 = v1587;
                v1769 = v1588;
                v1770 = v1589;
            }
            else
            {
                uint v1593 = v585 << 7u;
                uint v1595 = biases >> 28u;
                uint v1596 = v1595 & 12u;
                float3 triplet1599 = layerTriple(v1593 + 44u + ((biases >> 28u) & 12u));
                float v1599 = triplet1599.z;
                uint v1602 = (v1593 + 112u) + v1596;
                uint v1604 = layers.Load((min(v1602, 2147483584u)));
                float3 triplet1609 = layerTriple(v1593 + 20u + ((biases >> 28u) & 12u));
                float v1609 = triplet1609.x;
                float v1614 = triplet1609.y;
                float v1619 = triplet1609.z;
                float v1624 = triplet1599.x;
                float v1629 = triplet1599.y;
                uint v1632 = 2147483584u - v1596;
                uint v1634 = (min((v1593 + 116u), v1632)) + v1596;
                uint v1635 = layers.Load(v1634);
                uint v1638 = min((v1604 & 134217727u), 606782u);
                Texture2D<float4> v1640 = ResourceDescriptorHeap[NonUniformResourceIndex(v1638)];

                float v1652;
                float v1653;
                float v1654;
                if (v620)
                {
                    float v1643 = mad(v891, v203, v892);
                    float4 v1644 = v1640.Sample(v206, float2(v1643, v893));
                    v1652 = (v1644.z * v386);
                    v1653 = (v1644.y * v386);
                    v1654 = (v1644.x * v386);
                }
                else
                {
                    v1652 = 0.0f;
                    v1653 = 0.0f;
                    v1654 = 0.0f;
                }

                float v1665;
                float v1666;
                float v1667;
                if (v690)
                {
                    float4 v1657 = v1640.Sample(v206, float2(v890, v893));
                    float v1661 = mad(v1657.x, v385, v1654);
                    float v1662 = mad(v1657.y, v385, v1653);
                    float v1663 = mad(v1657.z, v385, v1652);
                    v1665 = v1663;
                    v1666 = v1662;
                    v1667 = v1661;
                }
                else
                {
                    v1665 = v1652;
                    v1666 = v1653;
                    v1667 = v1654;
                }
                bool v1669 = 0.0f < v1609;
                float v1670 = 1.0f - v923;
                float v1671 = v1599 * v1043;
                bool v1672 = v1599 == 0.0f;
                float v1673 = v1672 ? 0.0f : v1671;
                float v1674 = v1599 * v1035;
                float v1675 = v1672 ? 0.0f : v1674;
                float v1676 = mad(asfloat(0x3E59999Au), v1667, (asfloat(0x3F372474u) * v1666));
                float v1677 = v1599 * v1051;
                float v1678 = v1672 ? 0.0f : v1677;
                float v1679 = v1669 ? v1670 : v923;
                float v1680 = v1609 * v923;
                float v1681 = mad(asfloat(0x3D93A92Au), v1665, v1676);
                float v1682 = v1629 * v1679;
                float v1683 = -v1666;
                float v1684 = mad(v1673, v1681, v1683);
                float v1685 = -v1667;
                float v1686 = mad(v1675, v1681, v1685);
                float v1687 = -v1665;
                float v1688 = mad(v1678, v1681, v1687);
                float v1689 = mad(v1684, v1682, v1666);
                float v1690 = mad(v1686, v1682, v1667);
                float v1691 = mad(v1688, v1682, v1665);
                float v1692 = v1614 * v965.x;
                float v1693 = v1614 * v965.y;
                float v1695 = v1614 * v965.z;
                float v1696 = mad(asfloat(0x3E59999Au), v1690, (asfloat(0x3F372474u) * v1689));
                float v1697 = mad(asfloat(0x3D93A92Au), v1691, v1696);
                float v1698 = -v1690;
                float v1699 = mad(v1692, v1697, v1698);
                float v1700 = -v1689;
                float v1701 = mad(v1693, v1697, v1700);
                float v1702 = -v1691;
                float v1703 = mad(v1695, v1697, v1702);
                float v1704 = mad(v1699, v1680, v1690);
                float v1705 = mad(v1701, v1680, v1689);
                float v1706 = mad(v1703, v1680, v1691);
                float v1707 = mad(v1704, v1590, v1584);
                float v1708 = mad(v1705, v1590, v1583);
                float v1709 = mad(v1706, v1590, v1582);
                uint v1711 = min((v1635 & 134217727u), 606782u);
                Texture2D<float4> v1713 = ResourceDescriptorHeap[NonUniformResourceIndex(v1711)];

                float v1723;
                float v1724;
                if (v620)
                {
                    float v1716 = mad(v891, v203, v892);
                    float4 v1717 = v1713.Sample(v206, float2(v1716, v893));
                    v1723 = (v1717.y * v386);
                    v1724 = (v1717.x * v386);
                }
                else
                {
                    v1723 = 0.0f;
                    v1724 = 0.0f;
                }

                float v1733;
                float v1734;
                if (v690)
                {
                    float4 v1727 = v1713.Sample(v206, float2(v890, v893));
                    float v1730 = mad(v1727.x, v385, v1724);
                    float v1731 = mad(v1727.y, v385, v1723);
                    v1733 = v1731;
                    v1734 = v1730;
                }
                else
                {
                    v1733 = v1723;
                    v1734 = v1724;
                }
                float v1735 = mad(v1733, 2.0f, -1.0f);
                float v1736 = mad(v1734, 2.0f, -1.0f);
                bool v1737 = 1.0f < v1619;
                bool v1738 = 1.0f > v1619;
                bool v1739 = v1737 || v1738;
                float v1740 = mad(v1590, v924, v1585);
                float v1741 = mad(v1590, v922, v1588);
                float v1742 = -v1735;
                float v1743 = mad(v1742, v1735, 1.0f);
                float v1744 = v1735 * v1619;
                float v1745 = v1736 * v1619;
                float v1746 = -v1736;
                float v1747 = mad(v1746, v1736, v1743);
                float v1749 = max(asfloat(0x38D1B717u), v1747);
                float v1750 = v1739 ? v1744 : v1735;
                float v1751 = mad(v1750, 0.5f, 0.5f);
                float v1752 = v1739 ? v1745 : v1736;
                float v1753 = mad(v1752, 0.5f, 0.5f);
                float v1754 = mad((v1590 * v923), v1624, v1581);
                float v1755 = sqrt(v1749);
                float v1756 = mad(v1751, v1590, v1587);
                float v1757 = mad(v1753, v1590, v1586);
                float v1758 = mad(v1755, 0.5f, 0.5f);
                float v1759 = mad(v1758, v1590, v1589);
                v1762 = v1754;
                v1763 = v1709;
                v1764 = v1708;
                v1765 = v1707;
                v1766 = v1740;
                v1767 = v1757;
                v1768 = v1756;
                v1769 = v1741;
                v1770 = v1759;
            }
            float v1771 = mad(0.5f, v384, v1767);
            float v1772 = mad(0.5f, v384, v1768);
            v1776 = v1762;
            v1777 = v1763;
            v1778 = v1764;
            v1779 = v1765;
            v1780 = v1766;
            v1781 = v384;
            v1782 = (v1770 + v384);
            v1783 = v1771;
            v1784 = v1772;
            v1785 = v1769;
        }
        float v1786 = mad(-0.015625f, v194, 1.0f);
        float v1787 = 0.015625f * v193;
        float v1788 = frac(v1786);
        bool v1789 = v1788 >= 1.0f;
        float v1790 = v1789 ? asfloat(0x3F7FFFFFu) : v1788;
        float v1791 = floor(v1787);
        uint v294 = (uint(int((8.0f * v203)))) << 3u;
        uint v295 = v294 + (uint(int((8.0f * v202))));
        uint v1793 = biases >> 20u;
        uint v1794 = v1793 & 12u;
        uint v1795 = 2147483584u - v1794;
        uint v1797 = (min((v295 << 2u), v1795)) + v1794;
        uint v1798 = indices.Load(v1797);
        float4 v1800 = c130[1u];
        uint v1802 = v1798 & 255u;
        bool v1804 = v1802 == 255u;
        float v1805 = float(int((v1802 << 8u)));
        float v1806 = v1805 * v1786;
        float v1808 = v1805 * v1787;

        // Coarse derivatives are lane 1 minus 0 and lane 2 minus 0.
        float v1818 = ddx_coarse(v1806);
        float v1820 = ddy_coarse(v1806);
        float v1823 = ddy_coarse(v1808);
        float v1825 = ddx_coarse(v1808);
        float v1828 = mad(v1825, v1825, (v1818 * v1818));
        float v1829 = mad(v1823, v1823, (v1820 * v1820));
        float v1831 = max(v1828, v1829);
        float v1832 = log2((min(v1828, v1829)));
        float v1833 = log2(v1831);
        float v1834 = v1833 - v1832;
        float v1837 = v1800.y - (min(2.0f, (v1834 * 0.5f)));
        float v1838 = mad(0.5f, v1833, v1837);
        float v1839 = log2(v1805);
        float v1840 = max(0.0f, v1838);
        float v1842 = -8.0f + v1839;
        uint v1843 = ((v1798 >> 8) & 4095u);
        float v1844 = float(int(uint(int(v1840))));
        float v1845 = -v1791;
        float v1846 = mad(0.015625f, v193, v1845);
        bool v1847 = v1844 >= v1842;
        bool v1848 = v1847 || v1804;

        uint v1877;
        uint v1878;
        uint v1879;
        if (v1848)
        {
            v1877 = 15u;
            v1878 = 15u;
            v1879 = 15u;
        }
        else
        {
            uint v1851 = uint(v1844);
            uint v1852 = 31u & v1851;
            uint v1853 = (v1798 >> 20u) >> v1852;
            float v1858 = float(int((v1802 >> v1852)));
            uint4 v1859 = asuint(c130[0u]);
            float v1861 = mad(v1858, v1846, float(int(v1853)));
            float v1862 = mad(v1858, v1790, (float(int((v1843 >> v1852)))));
            Texture2D<float4> v1868 = ResourceDescriptorHeap[(min((v1859.w & 134217727u), 606782u))];
            float4 v1869 = v1868.Load(int3(uint(int(v1861)), uint(int(v1862)), v1851));
            uint v1871 = asuint(v1869.x);
            uint v1872 = ((v1871 >> 10) & 63u);
            uint v1873 = ((v1871 >> 4) & 63u);
            v1877 = v1873;
            v1878 = (15u & v1871);
            v1879 = v1872;
        }
        float v1880 = 1.0f + v1844;
        bool v1881 = v1880 >= v1842;
        bool v1882 = v1881 || v1804;

        uint v1910;
        uint v1911;
        uint v1912;
        if (v1882)
        {
            v1910 = 15u;
            v1911 = 15u;
            v1912 = 15u;
        }
        else
        {
            uint v1885 = uint(v1880);
            uint v1886 = 31u & v1885;
            uint v1887 = (v1798 >> 20u) >> v1886;
            float v1892 = float(int((v1802 >> v1886)));
            uint4 v1893 = asuint(c130[0u]);
            float v1895 = mad(v1892, v1846, float(int(v1887)));
            float v1896 = mad(v1892, v1790, (float(int((v1843 >> v1886)))));
            Texture2D<uint4> v1902 = ResourceDescriptorHeap[(min((v1893.w & 134217727u), 606782u))];
            uint4 v1903 = v1902.Load(int3(uint(int(v1895)), uint(int(v1896)), v1885));
            uint v1905 = ((v1903.x >> 10) & 63u);
            uint v1906 = ((v1903.x >> 4) & 63u);
            uint v1907 = 15u & v1903.x;
            v1910 = v1906;
            v1911 = v1905;
            v1912 = v1907;
        }
        float v1914 = v1840 - v1844;
        SamplerState v1915 = SamplerDescriptorHeap[78u];
        float v1916 = saturate(v1914);
        bool v1917 = 15u != v1912;
        bool v1918 = 15u == v1878;
        bool v1919 = 15u != v1878;
        bool v1920 = 15u == v1912;
        float v1921 = v1917 ? 1.0f : 0.0f;
        float v1922 = v1919 ? 1.0f : 0.0f;
        float v1923 = v1921 - v1922;
        float v1924 = mad(v1923, v1916, v1922);
        bool v1925 = v1920 || v1918;

        float v2076;
        uint v2077;
        float v2078;
        float v2079;
        float v2080;
        float v2081;
        float v2082;
        float v2083;
        float v2084;
        float v2085;
        if (v1925)
        {
            float v1929 = 1.0f - v203;
            uint v1932 = (uint((8.0f * v202))) >> 1u;
            uint v1934 = (uint((8.0f * v1929))) << 1u;
            uint v1935 = biases >> 22u;
            uint v1936 = v1935 & 12u;
            uint v1938 = instanceData.Load((360u + v1936));
            uint v1941 = (4294967292u & v1934) + v1932;
            bool v1943 = v1938 == 0u;
            uint v1944 = (min(v1938, v1941)) << 2u;
            uint v1946 = 2147483584u - v1936;
            uint v1948 = (min((64u + v1944), v1946)) + v1936;
            uint v1949 = instanceData.Load(v1948);
            uint v1953 = (min((128u + v1944), v1946)) + v1936;
            uint v1954 = instanceData.Load(v1953);
            uint v1958 = (min((192u + v1944), v1946)) + v1936;
            uint v1959 = instanceData.Load(v1958);
            uint v1963 = (min((256u + v1944), v1946)) + v1936;
            uint v1964 = instanceData.Load(v1963);

            float v1977;
            float v1978;
            if (v1943)
            {
                v1977 = v202;
                v1978 = v203;
            }
            else
            {
                float v1969 = floor((4.0f * v202));
                float v1970 = floor((4.0f * v203));
                float v1971 = -v1969;
                float v1972 = mad(v202, 4.0f, v1971);
                float v1973 = -v1970;
                float v1974 = mad(v203, 4.0f, v1973);
                v1977 = v1972;
                v1978 = v1974;
            }
            uint v1980 = min((v1949 & 134217727u), 606782u);
            Texture2D<float4> v1982 = ResourceDescriptorHeap[NonUniformResourceIndex(v1980)];
            float4 v1983 = v1982.Sample(v1915, float2(v1977, v1978));
            uint v1988 = min((v1954 & 134217727u), 606782u);
            Texture2D<float4> v1990 = ResourceDescriptorHeap[NonUniformResourceIndex(v1988)];
            float4 v1991 = v1990.Sample(v1915, float2(v1977, v1978));
            uint v1996 = min((v1959 & 134217727u), 606782u);
            Texture2D<float4> v1998 = ResourceDescriptorHeap[NonUniformResourceIndex(v1996)];
            float4 v1999 = v1998.Sample(v1915, float2(v1977, v1978));
            bool v2003 = 0u == v1964;

            float v2013;
            float v2014;
            if (v2003)
            {
                v2013 = v1991.z;
                v2014 = v1999.z;
            }
            else
            {
                uint v2006 = min((v1964 & 134217727u), 606782u);
                Texture2D<float4> v2008 = ResourceDescriptorHeap[NonUniformResourceIndex(v2006)];
                float4 v2009 = v2008.Sample(v1915, float2(v1977, v1978));
                v2013 = v2009.y;
                v2014 = v1999.x;
            }
            float v284 = input.uv4.y * input.uv4.y;
            float v285 = input.uv5.y * input.uv5.y;
            float v289 = mad(input.uv4.x, input.uv4.x, v284);
            float v290 = mad(input.uv5.x, input.uv5.x, v285);
            float v2015 = mad(input.uv4.z, input.uv4.z, v289);
            float v2016 = mad(input.uv5.z, input.uv5.z, v290);
            float v2017 = max(v2015, asfloat(0x00800000u));
            float v2018 = max(v2016, asfloat(0x00800000u));
            float v2019 = rsqrt(v2017);
            float v2020 = rsqrt(v2018);
            float v2021 = v2019 * input.uv4.x;
            float v2022 = v2019 * input.uv4.y;
            float v2023 = v2019 * input.uv4.z;
            float v2024 = v2020 * input.uv5.x;
            float v2025 = v2020 * input.uv5.y;
            float v2026 = v2020 * input.uv5.z;
            float v2030 = mad(v1991.y, 2.0f, -1.0f);
            float v2031 = mad(v1991.x, 2.0f, -1.0f);
            float v2032 = mad(v2021, v2021, (v2022 * v2022));
            float v2033 = mad(v2024, v2024, (v2025 * v2025));
            float v2034 = mad(v308, v308, (v309 * v309));
            float v2035 = -v2030;
            float v2036 = mad(v2035, v2030, 1.0f);
            float v2037 = mad(v2023, v2023, v2032);
            float v2038 = mad(v2026, v2026, v2033);
            float v2039 = mad(v307, v307, v2034);
            float v2040 = -v2031;
            float v2041 = mad(v2040, v2031, v2036);
            float v2042 = max(v2037, asfloat(0x00800000u));
            float v2043 = rsqrt(v2042);
            float v2044 = max(asfloat(0x38D1B717u), v2041);
            float v2045 = max(v2038, asfloat(0x00800000u));
            float v2046 = rsqrt(v2045);
            float v2047 = max(v2039, asfloat(0x00800000u));
            float v2048 = rsqrt(v2047);
            float v2053 = v2030 * (v2043 * v2022);
            float v2054 = sqrt(v2044);
            float v2058 = v2030 * (v2046 * v2025);
            float v2060 = mad(v2031, (v2043 * v2021), v2053);
            float v2062 = v2030 * (v2048 * v309);
            float v2063 = mad(v2031, (v2046 * v2024), v2058);
            float v2064 = mad(v2054, (v2043 * v2023), v2060);
            float v2065 = mad(v2031, (v2048 * v308), v2062);
            float v2066 = mad(v2054, (v2046 * v2026), v2063);
            float v2067 = mad(v2064, 0.5f, 0.5f);
            float v2068 = mad(v2054, (v2048 * v307), v2065);
            float v2069 = 1.0f - v1999.y;
            float v2070 = mad(v2066, 0.5f, 0.5f);
            float v2071 = mad(v2068, 0.5f, 0.5f);
            bool v2072 = !v1918;
            bool v2073 = v1920 ? v2072 : v1918;
            uint v2074 = v2073 ? 1u : 0u;
            v2076 = v2069;
            v2077 = v2074;
            v2078 = v2071;
            v2079 = v2070;
            v2080 = v2067;
            v2081 = v1983.x;
            v2082 = v1983.y;
            v2083 = v1983.z;
            v2084 = v2013;
            v2085 = v2014;
        }
        else
        {
            v2076 = 0.0f;
            v2077 = 1u;
            v2078 = 0.0f;
            v2079 = 0.0f;
            v2080 = 0.0f;
            v2081 = 0.0f;
            v2082 = 0.0f;
            v2083 = 0.0f;
            v2084 = 0.0f;
            v2085 = 0.0f;
        }
        bool v2086 = 0u == v2077;

        float v2268;
        float v2269;
        float v2270;
        float v2271;
        float v2272;
        float v2273;
        float v2274;
        float v2275;
        float v2276;
        if (v2086)
        {
            v2268 = v2076;
            v2269 = v2078;
            v2270 = v2079;
            v2271 = v2080;
            v2272 = v2081;
            v2273 = v2082;
            v2274 = v2083;
            v2275 = v2084;
            v2276 = v2085;
        }
        else
        {
            float v2159;
            float v2160;
            float v2161;
            float v2162;
            float v2163;
            float v2164;
            float v2165;
            float v2166;
            float v2167;
            if (v1918)
            {
                v2159 = v2081;
                v2160 = v2082;
                v2161 = v2083;
                v2162 = v2078;
                v2163 = v2080;
                v2164 = v2079;
                v2165 = v2084;
                v2166 = v2076;
                v2167 = v2085;
            }
            else
            {
                float v2092 = float((v1802 >> v1878));
                uint4 v2099 = asuint(c130[0u]);
                float v2105 = -(float(int((uint(int((v2092 * v1846)))))));
                float v2106 = mad(v2092, v1846, v2105);
                float v2107 = -(float(int((uint(int((v2092 * v1790)))))));
                float v2108 = mad(v2092, v1790, v2107);
                float v2109 = mad(asfloat(0x3F783E10u), v2106, (asfloat(0x3C783E10u) + float(v1879)));
                float v2110 = mad(asfloat(0x3F783E10u), v2108, (asfloat(0x3C783E10u) + float(v1877)));
                Texture2D<float4> v2114 = ResourceDescriptorHeap[(min((v2099.x & 134217727u), 606782u))];
                uint2 v2115;
                v2114.GetDimensions(v2115.x, v2115.y);
                uint v2118 = v2115.x - 1u;
                uint v2119 = v2115.y - 1u;
                uint v2120 = ((v2118 >> 2) & 16383u);
                uint v2122 = v2120 | (v2119 << 14u);
                uint v2125 = ((v2122 >> 14) & 65535u);
                uint v2126 = (v2118 & 3u) | (v2122 << 2u);
                uint v2129 = (v2126 & 65535u) + 1u;
                float v2132 = 1.0f / (float((v2125 + 1u)));
                float v2133 = 1.0f / float(v2129);
                float v2136 = (264.0f * v2132) * v2110;
                float v2137 = (264.0f * v2133) * v2109;
                float4 v2138 = v2114.SampleLevel(v1915, float2(v2137, v2136), v1844);
                Texture2D<float4> v2145 = ResourceDescriptorHeap[(min((v2099.y & 134217727u), 606782u))];
                float4 v2146 = v2145.SampleLevel(v1915, float2(v2137, v2136), v1844);
                Texture2D<float4> v2153 = ResourceDescriptorHeap[(min((v2099.z & 134217727u), 606782u))];
                float4 v2154 = v2153.SampleLevel(v1915, float2(v2137, v2136), v1844);
                v2159 = v2138.x;
                v2160 = v2138.y;
                v2161 = v2138.z;
                v2162 = 1.0f;
                v2163 = v2146.x;
                v2164 = v2146.y;
                v2165 = v2146.z;
                v2166 = v2154.y;
                v2167 = v2154.z;
            }

            float v2239;
            float v2240;
            float v2241;
            float v2242;
            float v2243;
            float v2244;
            float v2245;
            float v2246;
            float v2247;
            if (v1920)
            {
                v2239 = v2076;
                v2240 = v2078;
                v2241 = v2079;
                v2242 = v2080;
                v2243 = v2081;
                v2244 = v2082;
                v2245 = v2083;
                v2246 = v2084;
                v2247 = v2085;
            }
            else
            {
                float v2172 = float((v1802 >> v1912));
                uint4 v2179 = asuint(c130[0u]);
                float v2185 = -(float(int((uint(int((v2172 * v1846)))))));
                float v2186 = mad(v2172, v1846, v2185);
                float v2187 = -(float(int((uint(int((v2172 * v1790)))))));
                float v2188 = mad(v2172, v1790, v2187);
                float v2189 = mad(asfloat(0x3F783E10u), v2186, (asfloat(0x3C783E10u) + float(v1911)));
                float v2190 = mad(asfloat(0x3F783E10u), v2188, (asfloat(0x3C783E10u) + float(v1910)));
                Texture2D<float4> v2194 = ResourceDescriptorHeap[(min((v2179.x & 134217727u), 606782u))];
                uint2 v2195;
                v2194.GetDimensions(v2195.x, v2195.y);
                uint v2198 = v2195.x - 1u;
                uint v2199 = v2195.y - 1u;
                uint v2200 = ((v2198 >> 2) & 16383u);
                uint v2202 = v2200 | (v2199 << 14u);
                uint v2205 = ((v2202 >> 14) & 65535u);
                uint v2206 = (v2198 & 3u) | (v2202 << 2u);
                uint v2209 = (v2206 & 65535u) + 1u;
                float v2212 = 1.0f / (float((v2205 + 1u)));
                float v2213 = 1.0f / float(v2209);
                float v2216 = (264.0f * v2212) * v2190;
                float v2217 = (264.0f * v2213) * v2189;
                Texture2D<float4> v2221 = ResourceDescriptorHeap[(min((v2179.z & 134217727u), 606782u))];
                float4 v2222 = v2221.SampleLevel(v1915, float2(v2217, v2216), v1880);
                Texture2D<float4> v2228 = ResourceDescriptorHeap[(min((v2179.y & 134217727u), 606782u))];
                float4 v2229 = v2228.SampleLevel(v1915, float2(v2217, v2216), v1880);
                float4 v2233 = v2194.SampleLevel(v1915, float2(v2217, v2216), v1880);
                v2239 = v2222.y;
                v2240 = 1.0f;
                v2241 = v2229.y;
                v2242 = v2229.x;
                v2243 = v2233.x;
                v2244 = v2233.y;
                v2245 = v2233.z;
                v2246 = v2229.z;
                v2247 = v2222.z;
            }
            float v2248 = v2243 - v2159;
            float v2249 = v2242 - v2163;
            float v2250 = v2244 - v2160;
            float v2251 = v2245 - v2161;
            float v2252 = v2241 - v2164;
            float v2253 = v2240 - v2162;
            float v2254 = v2239 - v2166;
            float v2255 = mad(v2248, v1916, v2159);
            float v2256 = v2246 - v2165;
            float v2257 = mad(v2249, v1916, v2163);
            float v2258 = v2247 - v2167;
            float v2259 = mad(v2252, v1916, v2164);
            float v2260 = mad(v2253, v1916, v2162);
            float v2261 = mad(v2254, v1916, v2166);
            float v2262 = mad(v2250, v1916, v2160);
            float v2263 = mad(v2251, v1916, v2161);
            float v2264 = mad(v2258, v1916, v2167);
            float v2265 = mad(v2256, v1916, v2165);
            v2268 = v2261;
            v2269 = v2260;
            v2270 = v2259;
            v2271 = v2257;
            v2272 = v2255;
            v2273 = v2262;
            v2274 = v2263;
            v2275 = v2265;
            v2276 = v2264;
        }
        float v2277 = asfloat(0xB9800000u) + v203;
        float v2278 = asfloat(0xB9800000u) + v202;
        float v2279 = asfloat(0x39800000u) + v202;
        float v2280 = asfloat(0x39800000u) + v203;
        float v2282 = v2271 - v1783;
        float v2283 = v2270 - v1784;
        float v2284 = mad(v2275, v1781, v1776);
        float v2285 = mad(v2276, v1781, (asfloat(0xBEFCFCFDu) + v1785));
        float v2286 = mad(v2268, v1781, v1780);
        float v2287 = mad(v2282, v1781, v1783);
        float v2288 = mad(v2283, v1781, v1784);
        float v2289 = mad(v2274, v1781, v1777);

        // Resolve the second set of layer weights. Equal IDs share a weight.
        float4 v2290 = v319.SampleLevel(fixedSampler, float2(v2278, v2277), 1.0f);
        float4 v2295 = v319.SampleLevel(fixedSampler, float2(v2278, v2280), 1.0f);
        float4 v2300 = v319.SampleLevel(fixedSampler, float2(v2279, v2280), 1.0f);
        float4 v2305 = v319.SampleLevel(fixedSampler, float2(v2279, v2277), 1.0f);
        float v2310 = mad(v2273, v1781, v1778);
        float v2311 = mad(v2272, v1781, v1779);
        float4 v2312 = v320.SampleLevel(fixedSampler, float2(v2279, v2280), 0.0f);
        float4 v2316 = v320.SampleLevel(fixedSampler, float2(v2278, v2280), 0.0f);
        float4 v2320 = v320.SampleLevel(fixedSampler, float2(v2278, v2277), 0.0f);
        float v2324 = 255.0f * v2290.y;
        float v2325 = 255.0f * v2290.x;
        float v2326 = 255.0f * v2290.z;
        float v2327 = 255.0f * v2305.y;
        float v2328 = 255.0f * v2300.y;
        uint v2329 = uint(v2324);
        uint v2330 = uint(v2325);
        float v2331 = 255.0f * v2295.y;
        float v2333 = 255.0f * v2305.x;
        float v2334 = 255.0f * v2300.x;
        float v2335 = 255.0f * v2295.x;
        float v2336 = 255.0f * v2290.w;
        bool v2337 = v2329 == uint(v2327);
        float4 v2339 = v320.SampleLevel(fixedSampler, float2(v2279, v2277), 0.0f);
        uint v2343 = uint(v2331);
        float v2345 = 255.0f * v2295.w;
        uint v2346 = uint(v2336);
        float v2347 = 255.0f * v2305.w;
        uint v2348 = uint(v2335);
        bool v2349 = v2343 == uint(v2328);
        float v2353 = 255.0f * v2300.w;
        float v2356 = 255.0f * v2300.z;
        float v2357 = 255.0f * v2295.z;
        float v2358 = 255.0f * v2305.z;
        bool v2359 = v2330 == uint(v2333);
        bool v2360 = v2348 == uint(v2334);
        uint v2361 = uint(v2345);
        float v2368 = float(v2348);
        float v2370 = v2337 ? 1.0f : 0.0f;
        float v2371 = float(v2329);
        float v2372 = 1.0f - v2320.y;
        bool v2373 = v2346 == uint(v2347);
        bool v2374 = v2361 == uint(v2353);
        uint v2375 = uint(v2357);
        bool v2377 = v2329 == v2343;
        float v2380 = v2349 ? 1.0f : 0.0f;
        uint v2382 = uint(v2326);
        float v2386 = float(v2361);
        float v2388 = mad(2048.0f, v202, -0.5f);
        bool v2389 = v2382 == uint(v2358);
        bool v2390 = v2330 == v2348;
        float v2393 = v2316.y - v2320.y;
        float v2394 = v2359 ? 1.0f : 0.0f;
        float v2397 = v2372 - v2320.x;
        float v2398 = 1.0f - v2312.y;
        bool v2399 = v2375 == uint(v2356);
        float v2403 = float(v2375);
        float v2404 = v2360 ? 1.0f : 0.0f;
        float v2407 = v2373 ? 1.0f : 0.0f;
        float v2409 = v2397 - v2320.z;
        float v2410 = saturate(v2409);
        float v2411 = v2312.y - v2316.y;
        bool v2412 = v2346 == v2361;
        float v2413 = v2398 - v2312.x;
        bool v2415 = uint(v2371) == uint(float(v2343));
        float v2416 = frac(v2388);
        bool v2417 = v2416 >= 1.0f;
        float v2418 = v2417 ? asfloat(0x3F7FFFFFu) : v2416;
        float v2419 = v2316.x - v2320.x;
        float v2421 = v2374 ? 1.0f : 0.0f;
        float v2425 = v2377 ? 1.0f : 0.0f;
        float v2427 = v2389 ? 1.0f : 0.0f;
        float v2429 = v2312.x - v2316.x;
        float v2430 = v2399 ? 1.0f : 0.0f;
        bool v2432 = uint(float(v2330)) == uint(v2368);
        float v2433 = v2390 ? 1.0f : 0.0f;
        float v2437 = 1.0f - v2316.y;
        bool v2438 = v2382 == v2375;
        bool v2439 = uint(float(v2346)) == uint(v2386);
        float v2440 = mad(2048.0f, v203, -0.5f);
        float v2443 = v2437 - v2316.x;
        float v2444 = v2413 - v2312.z;
        bool v2446 = uint(float(v2382)) == uint(v2403);
        float v2447 = v2443 - v2316.z;
        float v2448 = saturate(v2447);
        float v2449 = saturate(v2444) - v2448;
        float v2450 = 1.0f - v2339.y;
        float v2451 = v2339.y - v2320.y;
        float v2452 = v2450 - v2339.x;
        float v2453 = v2339.x - v2320.x;
        float v2454 = mad(v2370, v2451, v2320.y);
        float v2455 = v2370 * v2451;
        float v2456 = -(v2425 * v2393);
        float v2457 = mad(v2370, v2451, v2456);
        float v2458 = v2452 - v2339.z;
        float v2459 = saturate(v2458);
        float v2460 = mad(v2394, v2453, v2320.x);
        float v2461 = v2316.y - v2454;
        float v2463 = v2394 * v2453;
        float v2464 = -(v2433 * v2419);
        float v2465 = mad(v2394, v2453, v2464);
        float v2466 = v2316.x - v2460;
        float v2467 = mad(v2380, v2411, v2461);
        float v2468 = -(v2418 * v2455);
        float v2469 = mad(v2425, v2393, v2468);
        float v2471 = v2316.z - v2320.z;
        float v2472 = mad(v2404, v2429, v2466);
        float v2473 = v2415 ? 1.0f : 0.0f;
        float v2474 = mad(v2473, v2467, v2457);
        float v2475 = -(v2418 * v2463);
        float v2476 = mad(v2433, v2419, v2475);
        float v2477 = frac(v2440);
        bool v2478 = v2477 >= 1.0f;
        float v2479 = v2478 ? asfloat(0x3F7FFFFFu) : v2477;
        float v2480 = v2432 ? 1.0f : 0.0f;
        float v2481 = mad(v2480, v2472, v2465);
        float v2482 = mad(v2418, v2455, v2320.y);
        float v2483 = mad(v2474, v2418, v2469);
        uint v2484 = v2329 << 7u;
        uint v2486 = biases >> 28u;
        uint v2487 = v2486 & 12u;
        uint v2488 = (v2484 + 80u) + v2487;
        float v2490 = layers.Load<float>((min(v2488, 2147483584u)));
        float v2492 = v2459 - v2410;
        float v2493 = v2339.z - v2320.z;
        float v2494 = v2312.z - v2316.z;
        float v2495 = v2438 ? 1.0f : 0.0f;
        float v2497 = mad(v2481, v2418, v2476);
        float v2498 = mad(v2483, v2479, v2482);
        uint v2499 = v2330 << 7u;
        uint v2501 = (v2499 + 80u) + v2487;
        float v2503 = layers.Load<float>((min(v2501, 2147483584u)));
        float v2505 = mad(v2407, v2492, v2410);
        float v2506 = v2448 - v2410;
        float v2507 = mad(v2427, v2493, v2320.z);
        float v2508 = v2427 * v2493;
        float v2509 = -(v2495 * v2471);
        float v2510 = mad(v2427, v2493, v2509);
        uint v2511 = v2346 << 7u;
        uint v2512 = v2382 << 7u;
        uint v2514 = (v2512 + 80u) + v2487;
        float v2516 = layers.Load<float>((min(v2514, 2147483584u)));
        uint v2519 = (v2511 + 80u) + v2487;
        float v2521 = layers.Load<float>((min(v2519, 2147483584u)));
        float v2523 = v2448 - v2505;
        float v2524 = v2412 ? 1.0f : 0.0f;
        float v2526 = v2407 * v2492;
        float v2527 = v2316.z - v2507;
        float v2528 = mad(v2421, v2449, v2523);
        float v2529 = -(v2524 * v2506);
        float v2530 = mad(v2407, v2492, v2529);
        float v2532 = mad(v2430, v2494, v2527);
        float v2533 = mad(v2418, v2463, v2320.x);
        float v2535 = v2439 ? 1.0f : 0.0f;
        float v2536 = mad(v2535, v2528, v2530);
        float v2537 = -(v2418 * v2526);
        float v2538 = mad(v2524, v2506, v2537);
        float v2539 = mad(v2418, v2526, v2410);
        float v2540 = -(v2418 * v2508);
        float v2541 = mad(v2495, v2471, v2540);
        float v2542 = mad(v2497, v2479, v2533);
        float v2543 = v2446 ? 1.0f : 0.0f;
        float v2544 = mad(v2543, v2532, v2510);
        float v2545 = mad(v2536, v2418, v2538);
        float v2546 = mad(v2418, v2508, v2320.z);
        float v2547 = mad(v2544, v2418, v2541);
        float v2548 = -10.0f + input.position.w;
        float v2549 = mad(v2545, v2479, v2539);
        float v2550 = mad(v2547, v2479, v2546);
        float v2552 = mad(v2503, v2542, (v2490 * v2498));
        float v2553 = mad(v2521, v2549, v2552);
        float v2554 = mad(v2516, v2550, v2553);
        float v2555 = mad(v2554, v2285, asfloat(0x3EFCFCFDu));
        float v2556 = v2269 - v1782;
        float v2557 = mad(asfloat(0xBE4CCCCDu), v2548, 1.0f);
        float v2558 = saturate(v2557);
        float v2559 = mad(v2556, v1781, v1782);
        bool v2560 = nonPositiveOrNaN(v2558);

        float v3034;
        float v3035;
        float v3036;
        float v3037;
        float v3038;
        float v3039;
        float v3040;
        if (v2560)
        {
            v3034 = v2289;
            v3035 = v2310;
            v3036 = v2311;
            v3037 = v2286;
            v3038 = v2559;
            v3039 = v2287;
            v3040 = v2288;
        }
        else
        {
            uint v2563 = (v2499 + 64u) + v2487;
            float4 v2565 = layers.Load<float4>((min(v2563, 2147483584u)));
            uint v2570 = biases >> 22u;
            uint v2572 = 356u + (v2570 & 12u);
            uint v2573 = instanceData.Load(v2572);
            float v2575 = v2558 * v2565.x;
            float v2576 = saturate(v2575);
            float v2577 = v2558 * v2565.y;
            float v2578 = saturate(v2577);
            bool v2581 = (abs((v2578 + v2576))) > 0.0f;
            bool v2582 = !v2581;
            Texture2DArray<float4> v2586 = ResourceDescriptorHeap[(min((v2573 & 134217727u), 606782u))];

            float v2682;
            float v2683;
            float v2684;
            float v2685;
            float v2686;
            float v2687;
            float v2688;
            if (v2582)
            {
                v2682 = v2289;
                v2683 = v2310;
                v2684 = v2311;
                v2685 = v2286;
                v2686 = v2559;
                v2687 = v2287;
                v2688 = v2288;
            }
            else
            {
                uint v2589 = (v2499 + 60u) + v2487;
                float v2591 = layers.Load<float>((min(v2589, 2147483584u)));
                float v2593 = round(v2591);
                float v2594 = max(1.0f, v2565.y);
                float v2595 = mad(v2288, 2.0f, -1.0f);
                float v2596 = mad(v2287, 2.0f, -1.0f);
                float v2599 = -v2595;
                float v2600 = mad(v2599, v2595, 1.0f);
                float v2601 = v2576 * v2542;
                float v2602 = (saturate((v2594 * v2558))) * v2542;
                float v2603 = -v2596;
                float v2604 = mad(v2603, v2596, v2600);
                float v2605 = max(asfloat(0x38D1B717u), v2604);
                uint v2606 = biases >> 2u;
                float3 v2608 = originData.Load<float3>((v2606 & 12u));
                float4 v2614 = layers.Load<float4>((min((v2499 + v2487), 2147483584u)));
                uint v2620 = (v2499 + 16u) + v2487;
                float v2622 = layers.Load<float>((min(v2620, 2147483584u)));
                float v2624 = sqrt(v2605);
                float v2625 = v2608.x * v2608.x;
                float v2626 = mad(v2608.y, v2608.y, v2625);
                float v2627 = mad(v2608.z, v2608.z, v2626);
                float v2628 = sqrt(v2627);
                bool v2629 = 1.0f == v2622;
                float v2630 = v2629 ? v2614.x : 64.0f;
                float v2631 = v2629 ? v2614.z : 0.0f;
                float v2632 = mad(v2630, v202, v2631);
                float v2633 = v2629 ? v2614.y : 64.0f;
                float v2634 = v2629 ? v2614.w : 0.0f;
                float v2635 = mad(v2633, v203, v2634);
                float v2636 = v2632 * v2565.z;
                float v2637 = v2635 * v2565.w;
                float4 v2640 = v2586.Sample(v210, float3((v2636 * v2628), (v2637 * v2628), v2593));
                float v2644 = mad(v2640.y, 2.0f, -1.0f);
                float v2645 = mad(v2640.x, 2.0f, -1.0f);
                float v2646 = v2602 * v2644;
                float v2647 = v2602 * v2645;
                float v2648 = -v2601;
                float v2649 = mad(v2648, v2645, 1.0f);
                float v2650 = -v2646;
                float v2651 = mad(v2650, v2646, 1.0f);
                float v2652 = mad(v2646, v2578, v2595);
                float v2653 = mad(v2647, v2578, v2596);
                float v2656 = -v2647;
                float v2657 = mad(v2656, v2647, v2651);
                float v2661 = max(asfloat(0x38D1B717u), v2657);
                float v2662 = mad(v2653, v2653, (v2652 * v2652));
                float v2663 = sqrt(v2661);
                float v2664 = -1.0f + v2663;
                float v2665 = mad(v2664, v2578, 1.0f);
                float v2666 = -0.5f + v2640.z;
                float v2668 = v2665 * v2624;
                float v2669 = mad(v2666, v2542, 0.5f);
                float v2670 = mad(v2668, v2668, v2662);
                float v2671 = mad(v2669, 2.0f, -1.0f);
                float v2673 = rsqrt(v2670);
                float v2674 = -v2671;
                float v2675 = mad(v2674, v2576, 1.0f);
                float v2677 = mad((0.5f * v2653), v2673, 0.5f);
                float v2678 = mad((0.5f * v2652), v2673, 0.5f);
                float v2679 = mad((0.5f * v2668), v2673, 0.5f);
                v2682 = (v2649 * v2289);
                v2683 = (v2649 * v2310);
                v2684 = (v2649 * v2311);
                v2685 = (v2675 * v2286);
                v2686 = v2679;
                v2687 = v2677;
                v2688 = v2678;
            }
            uint v2690 = (v2484 + 64u) + v2487;
            float4 v2692 = layers.Load<float4>((min(v2690, 2147483584u)));
            float v2697 = v2558 * v2692.x;
            float v2698 = saturate(v2697);
            float v2699 = v2558 * v2692.y;
            float v2700 = saturate(v2699);
            bool v2703 = (abs((v2700 + v2698))) > 0.0f;

            float v2799;
            float v2800;
            float v2801;
            float v2802;
            float v2803;
            float v2804;
            float v2805;
            if (v2703)
            {
                uint v2707 = (v2484 + 60u) + v2487;
                float v2709 = layers.Load<float>((min(v2707, 2147483584u)));
                float v2711 = round(v2709);
                float v2712 = max(1.0f, v2692.y);
                float v2713 = mad(v2687, 2.0f, -1.0f);
                float v2716 = mad(v2688, 2.0f, -1.0f);
                float v2717 = v2698 * v2498;
                float v2718 = (saturate((v2712 * v2558))) * v2498;
                float v2719 = -v2716;
                float v2720 = mad(v2719, v2716, 1.0f);
                float v2721 = -v2713;
                float v2722 = mad(v2721, v2713, v2720);
                uint v2723 = biases >> 2u;
                float3 v2725 = originData.Load<float3>((v2723 & 12u));
                float4 v2731 = layers.Load<float4>((min((v2484 + v2487), 2147483584u)));
                uint v2737 = (v2484 + 16u) + v2487;
                float v2739 = layers.Load<float>((min(v2737, 2147483584u)));
                float v2741 = max(asfloat(0x38D1B717u), v2722);
                float v2742 = sqrt(v2741);
                float v2743 = v2725.x * v2725.x;
                float v2744 = mad(v2725.y, v2725.y, v2743);
                float v2745 = mad(v2725.z, v2725.z, v2744);
                float v2746 = sqrt(v2745);
                bool v2747 = 1.0f == v2739;
                float v2748 = v2747 ? v2731.x : 64.0f;
                float v2749 = v2747 ? v2731.z : 0.0f;
                float v2750 = mad(v2748, v202, v2749);
                float v2751 = v2747 ? v2731.y : 64.0f;
                float v2752 = v2747 ? v2731.w : 0.0f;
                float v2753 = mad(v2751, v203, v2752);
                float v2754 = v2750 * v2692.z;
                float v2755 = v2753 * v2692.w;
                float4 v2758 = v2586.Sample(v210, float3((v2754 * v2746), (v2755 * v2746), v2711));
                float v2762 = mad(v2758.y, 2.0f, -1.0f);
                float v2763 = mad(v2758.x, 2.0f, -1.0f);
                float v2764 = v2718 * v2762;
                float v2765 = v2718 * v2763;
                float v2766 = -v2717;
                float v2767 = mad(v2766, v2763, 1.0f);
                float v2768 = -v2764;
                float v2769 = mad(v2768, v2764, 1.0f);
                float v2770 = mad(v2764, v2700, v2716);
                float v2771 = mad(v2765, v2700, v2713);
                float v2774 = -v2765;
                float v2775 = mad(v2774, v2765, v2769);
                float v2779 = max(asfloat(0x38D1B717u), v2775);
                float v2780 = mad(v2771, v2771, (v2770 * v2770));
                float v2781 = sqrt(v2779);
                float v2782 = -1.0f + v2781;
                float v2784 = mad(v2782, v2700, 1.0f);
                float v2785 = -0.5f + v2758.z;
                float v2786 = v2784 * v2742;
                float v2787 = mad(v2785, v2498, 0.5f);
                float v2788 = mad(v2786, v2786, v2780);
                float v2789 = mad(v2787, 2.0f, -1.0f);
                float v2791 = rsqrt(v2788);
                float v2792 = -v2789;
                float v2793 = mad(v2792, v2698, 1.0f);
                float v2795 = mad((0.5f * v2771), v2791, 0.5f);
                float v2796 = mad((0.5f * v2770), v2791, 0.5f);
                float v2797 = mad((0.5f * v2786), v2791, 0.5f);
                v2799 = (v2767 * v2682);
                v2800 = (v2767 * v2683);
                v2801 = (v2767 * v2684);
                v2802 = (v2793 * v2685);
                v2803 = v2797;
                v2804 = v2795;
                v2805 = v2796;
            }
            else
            {
                v2799 = v2682;
                v2800 = v2683;
                v2801 = v2684;
                v2802 = v2685;
                v2803 = v2686;
                v2804 = v2687;
                v2805 = v2688;
            }
            uint v2807 = (v2512 + 64u) + v2487;
            float4 v2809 = layers.Load<float4>((min(v2807, 2147483584u)));
            float v2814 = v2558 * v2809.x;
            float v2815 = saturate(v2814);
            float v2816 = v2558 * v2809.y;
            float v2817 = saturate(v2816);
            bool v2820 = (abs((v2817 + v2815))) > 0.0f;

            float v2916;
            float v2917;
            float v2918;
            float v2919;
            float v2920;
            float v2921;
            float v2922;
            if (v2820)
            {
                uint v2824 = (v2512 + 60u) + v2487;
                float v2826 = layers.Load<float>((min(v2824, 2147483584u)));
                float v2828 = round(v2826);
                float v2829 = max(1.0f, v2809.y);
                float v2830 = mad(v2805, 2.0f, -1.0f);
                float v2833 = mad(v2804, 2.0f, -1.0f);
                float v2834 = v2815 * v2550;
                float v2835 = -v2830;
                float v2836 = mad(v2835, v2830, 1.0f);
                float v2837 = (saturate((v2829 * v2558))) * v2550;
                float v2838 = -v2833;
                float v2839 = mad(v2838, v2833, v2836);
                uint v2840 = biases >> 2u;
                float3 v2842 = originData.Load<float3>((v2840 & 12u));
                float4 v2848 = layers.Load<float4>((min((v2512 + v2487), 2147483584u)));
                uint v2854 = (v2512 + 16u) + v2487;
                float v2856 = layers.Load<float>((min(v2854, 2147483584u)));
                float v2858 = max(asfloat(0x38D1B717u), v2839);
                float v2859 = sqrt(v2858);
                float v2860 = v2842.x * v2842.x;
                float v2861 = mad(v2842.y, v2842.y, v2860);
                float v2862 = mad(v2842.z, v2842.z, v2861);
                float v2863 = sqrt(v2862);
                bool v2864 = 1.0f == v2856;
                float v2865 = v2864 ? v2848.x : 64.0f;
                float v2866 = v2864 ? v2848.z : 0.0f;
                float v2867 = mad(v2865, v202, v2866);
                float v2868 = v2864 ? v2848.y : 64.0f;
                float v2869 = v2864 ? v2848.w : 0.0f;
                float v2870 = mad(v2868, v203, v2869);
                float v2871 = v2867 * v2809.z;
                float v2872 = v2870 * v2809.w;
                float4 v2875 = v2586.Sample(v210, float3((v2871 * v2863), (v2872 * v2863), v2828));
                float v2879 = mad(v2875.y, 2.0f, -1.0f);
                float v2880 = mad(v2875.x, 2.0f, -1.0f);
                float v2881 = v2837 * v2879;
                float v2882 = v2837 * v2880;
                float v2883 = -v2834;
                float v2884 = mad(v2883, v2880, 1.0f);
                float v2885 = -v2881;
                float v2886 = mad(v2885, v2881, 1.0f);
                float v2887 = mad(v2881, v2817, v2830);
                float v2888 = mad(v2882, v2817, v2833);
                float v2891 = -v2882;
                float v2892 = mad(v2891, v2882, v2886);
                float v2895 = max(asfloat(0x38D1B717u), v2892);
                float v2896 = mad(v2888, v2888, (v2887 * v2887));
                float v2897 = sqrt(v2895);
                float v2898 = -1.0f + v2897;
                float v2900 = mad(v2898, v2817, 1.0f);
                float v2901 = -0.5f + v2875.z;
                float v2902 = v2900 * v2859;
                float v2903 = mad(v2901, v2550, 0.5f);
                float v2904 = mad(v2902, v2902, v2896);
                float v2905 = mad(v2903, 2.0f, -1.0f);
                float v2907 = rsqrt(v2904);
                float v2909 = -v2905;
                float v2910 = mad(v2909, v2815, 1.0f);
                float v2912 = mad((0.5f * v2888), v2907, 0.5f);
                float v2913 = mad((0.5f * v2887), v2907, 0.5f);
                float v2914 = mad((0.5f * v2902), v2907, 0.5f);
                v2916 = (v2884 * v2799);
                v2917 = (v2884 * v2800);
                v2918 = (v2884 * v2801);
                v2919 = (v2910 * v2802);
                v2920 = v2914;
                v2921 = v2912;
                v2922 = v2913;
            }
            else
            {
                v2916 = v2799;
                v2917 = v2800;
                v2918 = v2801;
                v2919 = v2802;
                v2920 = v2803;
                v2921 = v2804;
                v2922 = v2805;
            }
            uint v2924 = (v2511 + 64u) + v2487;
            float4 v2926 = layers.Load<float4>((min(v2924, 2147483584u)));
            float v2931 = v2558 * v2926.x;
            float v2932 = saturate(v2931);
            float v2933 = v2558 * v2926.y;
            float v2934 = saturate(v2933);
            bool v2937 = (abs((v2934 + v2932))) > 0.0f;
            if (v2937)
            {
                uint v2941 = (v2511 + 60u) + v2487;
                float v2943 = layers.Load<float>((min(v2941, 2147483584u)));
                float v2945 = round(v2943);
                float v2946 = max(1.0f, v2926.y);
                float v2947 = mad(v2922, 2.0f, -1.0f);
                float v2948 = mad(v2921, 2.0f, -1.0f);
                float v2951 = -v2947;
                float v2952 = mad(v2951, v2947, 1.0f);
                float v2953 = v2932 * v2549;
                float v2954 = (saturate((v2946 * v2558))) * v2549;
                float v2955 = -v2948;
                float v2956 = mad(v2955, v2948, v2952);
                float v2957 = max(asfloat(0x38D1B717u), v2956);
                uint v2958 = biases >> 2u;
                float3 v2960 = originData.Load<float3>((v2958 & 12u));
                float4 v2966 = layers.Load<float4>((min((v2511 + v2487), 2147483584u)));
                uint v2972 = (v2511 + 16u) + v2487;
                float v2974 = layers.Load<float>((min(v2972, 2147483584u)));
                float v2976 = sqrt(v2957);
                float v2977 = v2960.x * v2960.x;
                float v2978 = mad(v2960.y, v2960.y, v2977);
                float v2979 = mad(v2960.z, v2960.z, v2978);
                float v2980 = sqrt(v2979);
                bool v2981 = 1.0f == v2974;
                float v2982 = v2981 ? v2966.x : 64.0f;
                float v2983 = v2981 ? v2966.z : 0.0f;
                float v2984 = mad(v2982, v202, v2983);
                float v2985 = v2981 ? v2966.y : 64.0f;
                float v2986 = v2981 ? v2966.w : 0.0f;
                float v2987 = mad(v2985, v203, v2986);
                float v2988 = v2984 * v2926.z;
                float v2989 = v2987 * v2926.w;
                float4 v2992 = v2586.Sample(v210, float3((v2988 * v2980), (v2989 * v2980), v2945));
                float v2996 = mad(v2992.y, 2.0f, -1.0f);
                float v2997 = mad(v2992.x, 2.0f, -1.0f);
                float v2998 = v2954 * v2996;
                float v2999 = v2954 * v2997;
                float v3000 = -v2953;
                float v3001 = mad(v3000, v2997, 1.0f);
                float v3002 = -v2998;
                float v3003 = mad(v3002, v2998, 1.0f);
                float v3004 = mad(v2998, v2934, v2947);
                float v3005 = mad(v2999, v2934, v2948);
                float v3008 = -v2999;
                float v3009 = mad(v3008, v2999, v3003);
                float v3012 = max(asfloat(0x38D1B717u), v3009);
                float v3013 = mad(v3005, v3005, (v3004 * v3004));
                float v3014 = sqrt(v3012);
                float v3015 = -1.0f + v3014;
                float v3017 = mad(v3015, v2934, 1.0f);
                float v3018 = -0.5f + v2992.z;
                float v3019 = v3017 * v2976;
                float v3020 = mad(v3018, v2549, 0.5f);
                float v3022 = mad(v3019, v3019, v3013);
                float v3023 = mad(v3020, 2.0f, -1.0f);
                float v3025 = rsqrt(v3022);
                float v3026 = -v3023;
                float v3027 = mad(v3026, v2932, 1.0f);
                float v3029 = mad((0.5f * v3005), v3025, 0.5f);
                float v3030 = mad((0.5f * v3004), v3025, 0.5f);
                float v3031 = mad((0.5f * v3019), v3025, 0.5f);
                v3034 = (v3001 * v2916);
                v3035 = (v3001 * v2917);
                v3036 = (v3001 * v2918);
                v3037 = (v3027 * v2919);
                v3038 = v3031;
                v3039 = v3029;
                v3040 = v3030;
            }
            else
            {
                v3034 = v2916;
                v3035 = v2917;
                v3036 = v2918;
                v3037 = v2919;
                v3038 = v2920;
                v3039 = v2921;
                v3040 = v2922;
            }
        }
        float v3042 = max(asfloat(0x3C23D70Au), saturate(v2555));
        float v3043 = mad(0.99609375f, v202, 0.001953125f);
        float v3044 = mad(0.99609375f, v203, 0.001953125f);
        float v3045 = mad(v3039, 2.0f, -1.0f);
        float v3046 = 1.0f - v1924;
        float v3047 = v3038 + v3038;
        Texture2D<float4> v3051 = ResourceDescriptorHeap[(min((v304.x & 134217727u), 606782u))];
        float4 v3052 = v3051.SampleLevel(v207, float2(v3043, v3044), 2.0f);
        float v3056 = mad(0.9921875f, v202, 0.00390625f);
        float v3057 = mad(0.9921875f, v203, 0.00390625f);
        Texture2D<float4> v3061 = ResourceDescriptorHeap[(min((v304.z & 134217727u), 606782u))];
        float4 v3062 = v3061.Sample(v207, float2(v3056, v3057));
        float v3064 = mad(v3040, 2.0f, -1.0f);
        float v3065 = mad(v3052.y, -2.0f, 1.0f);
        float v3066 = mad(v3052.x, -2.0f, 1.0f);
        float v3067 = mad(v3052.z, 2.0f, -1.0f);
        float v3070 = mad(v3067, v1924, v3046);
        float v3071 = 1.0f / v3047;
        float v3072 = v3064 * (v3065 * v1924);
        float v3073 = mad(v3045, (v3066 * v1924), v3072);
        float v3074 = mad(v3047, v3070, v3073);
        float v3075 = v3074 * v3064;
        float v3076 = v3074 * v3045;
        float v3077 = v3075 * v3071;
        bool v3078 = v3075 == 0.0f;
        float v3079 = v3078 ? 0.0f : v3077;
        float v3080 = v3076 * v3071;
        bool v3081 = v3076 == 0.0f;
        float v3082 = v3081 ? 0.0f : v3080;
        float v3083 = -v3065;
        float v3084 = mad(v3083, v1924, v3079);
        float v3085 = -v3066;
        float v3086 = mad(v3085, v1924, v3082);
        float v3087 = v3074 - v3070;
        float v3089 = mad(v3086, v3086, (v3084 * v3084));
        float v3090 = mad(v3087, v3087, v3089);
        float v3091 = max(v3090, asfloat(0x00800000u));
        float v3092 = rsqrt(v3091);
        float v3093 = v3092 * v3084;
        float v3094 = v3092 * v3086;
        float v3095 = -v3093;
        float v3096 = mad(v3095, v3093, 1.0f);
        float v3097 = v3093 * input.uv5.y;
        float v3098 = v3093 * input.uv5.x;
        float v3099 = v3093 * input.uv5.z;
        float v3100 = -v3094;
        float v3101 = mad(v3100, v3094, v3096);
        float v3102 = mad(v3094, input.uv4.y, v3097);
        float v3103 = mad(v3094, input.uv4.x, v3098);
        float v3104 = mad(v3094, input.uv4.z, v3099);
        float v3105 = max(asfloat(0x38D1B717u), v3101);
        float v3106 = sqrt(v3105);
        float v3107 = mad(v3106, input.uv2.y, v3102);
        float v3108 = mad(v3106, input.uv2.x, v3103);
        float v3109 = mad(v3106, input.uv2.z, v3104);
        float v3111 = mad(v3108, v3108, (v3107 * v3107));
        float v3112 = mad(v3109, v3109, v3111);
        float v3113 = max(v3112, asfloat(0x00800000u));
        float v3114 = rsqrt(v3113);
        v3121 = v2284;
        v3122 = v3034;
        v3123 = v3035;
        v3124 = v3036;
        v3125 = v3037;
        v3126 = v3062.x;
        v3127 = v3042;
        v3128 = (v3109 * v3114);
        v3129 = (v3108 * v3114);
        v3130 = (v3107 * v3114);
        v3131 = (v3042 * v244);
    }
    if (v269)
    {
    }
    else
    {
        uint v3141 = uint(input.position.x);
        uint v3142 = (uint(int((8.0f * v203)))) << 3u;
        uint v3143 = v3142 + (uint(int((8.0f * v202))));
        uint v3144 = biases >> 22u;
        uint v3146 = 48u + (v3144 & 12u);

        // Feedback coordinates and mip selection. Preserve the high-half products.
        float2 v3147 = instanceData.Load<float2>(v3146);
        uint v3151 = biases >> 20u;
        uint v3152 = v3151 & 12u;
        uint v3153 = 2147483584u - v3152;
        uint v3155 = (min((v3143 << 2u), v3153)) + v3152;
        uint v3156 = indices.Load(v3155);
        uint v3158 = biases >> 16u;
        uint v3160 = 68u + (v3158 & 12u);
        float2 v3161 = feedbackData.Load<float2>(v3160);
        float4 v3164 = c130[1u];
        float v3166 = v190 - v3147.x;
        float v3167 = v192 - v3147.y;
        float v3168 = 0.015625f * v3166;
        float v3169 = mad(-0.015625f, v3167, 1.0f);
        float v3170 = asfloat(0x3B888889u) * v3161.x;
        float v3172 = asfloat(0x3BF2B9D6u) * v3161.y;
        float v3173 = floor(v3168);
        float v3174 = frac(v3169);
        bool v3175 = v3174 >= 1.0f;
        float v3176 = v3175 ? asfloat(0x3F7FFFFFu) : v3174;
        uint v3177 = uint(v3170);
        uint v3178 = uint((asfloat(0x3B088889u) * v3161.x));
        float v3179 = -v3173;
        float v3180 = mad(0.015625f, v3166, v3179);
        uint v3182 = 0u - v3177;
        float v3183 = 1.0f / float(v3177);
        uint v3185 = uint((asfloat(0x4F7FFFFEu) * v3183));
        uint v3187 = mulHigh(v3185, (v3182 * v3185));
        uint v3190 = mulHigh(v3141, (v3185 + v3187));
        uint v3193 = v3141 - (v3190 * v3177);
        uint v3194 = v3193 - v3177;
        bool v3195 = v3177 <= v3193;
        uint v3196 = v3195 ? v3194 : v3193;
        uint v3197 = v3156 & 255u;
        bool v3199 = v3177 <= v3196;
        float v3200 = float(int((v3197 << 8u)));
        float v3201 = v3200 * v3169;
        float v3203 = v3200 * v3168;
        float v3205 = log2(v3200);
        float v3214 = ddy_coarse(v3201);
        float v3216 = ddx_coarse(v3201);
        float v3219 = ddy_coarse(v3203);
        float v3221 = ddx_coarse(v3203);
        uint v3224 = ((v3156 >> 8) & 4095u);
        float v3225 = mad(v3219, v3219, (v3214 * v3214));
        float v3226 = mad(v3221, v3221, (v3216 * v3216));
        float v3229 = max(v3226, v3225);
        float v3230 = log2((min(v3226, v3225)));
        float v3231 = log2(v3229);
        float v3232 = v3231 - v3230;
        float v3235 = v3164.y - (min(2.0f, (v3232 * 0.5f)));
        float v3236 = mad(0.5f, v3231, v3235);
        float v3237 = max(0.0f, v3236);
        float v3239 = float(int(uint(int(v3237))));
        uint v3240 = uint(v3239);
        uint v3241 = 31u & v3240;
        uint v3242 = (v3156 >> 20u) >> v3241;
        float v3247 = float(int((v3197 >> v3241)));
        float v3248 = mad(v3247, v3180, float(int(v3242)));
        float v3249 = mad(v3247, v3176, (float(int((v3224 >> v3241)))));
        float v3250 = -8.0f + v3205;
        uint v3251 = v3196 - v3177;
        bool v3252 = v3239 < v3250;
        uint v3253 = v3199 ? v3251 : v3196;
        bool v3254 = v3178 != v3253;

        uint v3283;
        if (v3254)
        {
            v3283 = 0u;
        }
        else
        {
            uint v3256 = uint(v3172);
            uint v3257 = uint(input.position.y);
            uint v3259 = 0u - v3256;
            float v3260 = 1.0f / float(v3256);
            uint v3262 = uint((asfloat(0x4F7FFFFEu) * v3260));
            uint v3264 = mulHigh(v3262, (v3259 * v3262));
            uint v3267 = mulHigh(v3257, (v3262 + v3264));
            uint v3270 = v3257 - (v3267 * v3256);
            bool v3271 = v3256 <= v3270;
            uint v3272 = v3270 - v3256;
            uint v3273 = v3271 ? v3272 : v3270;
            bool v3274 = v3256 <= v3273;
            uint v3275 = v3273 - v3256;
            uint v3276 = v3274 ? v3275 : v3273;
            bool v3279 = (uint((asfloat(0x3B72B9D6u) * v3161.y))) == v3276;
            uint v3280 = v3279 ? 4294967295u : 0u;
            v3283 = v3280;
        }
        bool v3284 = v3197 != 255u;
        bool v3285 = v3252 && v3284;
        uint v3286 = v3285 ? v3240 : 15u;
        bool v3287 = 15u != v3286;
        bool v3288 = 4294967295u == v3283;
        bool v3289 = v3288 && v3287;
        if (v3289)
        {
            uint v3297 = asuint(v3170);
            uint v3298 = asuint(v3172);
            uint v3299 = uint(float(int(uint(int(v3248)))));
            uint v3301 = uint(float(int(uint(int(v3249))))) << 8u;
            float v3302 = 1.0f / v3172;
            uint v3303 = asuint(v3302);
            uint v3304 = ((v3298 >> 23) & 255u);
            uint v3305 = v3304 - 1u;
            bool v3306 = v3305 <= 250u;

            uint v3336;
            if (v3306)
            {
                uint v3309 = (v3298 & 8388607u) | 8388608u;
                uint v3311 = (v3303 & 8388607u) | 8388608u;
                float v3317 = (asfloat((v3303 & 2147483647u))) * (asfloat((v3298 & 2139095040u)));
                float v3318 = v3317 * asfloat(0x34000000u);
                float v3320 = (float(int((v3309 * v3311)))) * v3318;
                float v3321 = round(v3320);
                uint v3323 = v3303 - uint(int(v3321));
                uint v3325 = (v3323 & 8388607u) | 8388608u;
                uint v3327 = (v3309 * v3325) << 1u;
                uint v3328 = 0u - v3309;
                bool v3329 = int(v3327) > int(v3309);
                uint v3330 = v3329 ? 1u : 0u;
                uint v3331 = v3323 - v3330;
                bool v3332 = int(v3327) < int(v3328);
                uint v3333 = v3332 ? 1u : 0u;
                v3336 = (v3331 + v3333);
            }
            else
            {
                v3336 = v3303;
            }
            float v3341 = 1.0f / v3170;
            uint v3342 = asuint(v3341);
            uint v3344 = (v3297 & 8388607u) | 8388608u;
            uint v3345 = ((v3297 >> 23) & 255u);
            uint v3346 = v3345 - 1u;
            bool v3347 = v3346 <= 250u;
            uint v3349 = (v3342 & 8388607u) | 8388608u;
            float v3355 = (asfloat((v3342 & 2147483647u))) * (asfloat((v3297 & 2139095040u)));
            float v3356 = v3355 * asfloat(0x34000000u);
            float v3358 = (float(int((v3344 * v3349)))) * v3356;
            float v3359 = round(v3358);
            uint v3361 = v3342 - uint(int(v3359));
            uint v3363 = (v3361 & 8388607u) | 8388608u;
            uint v3365 = (v3344 * v3363) << 1u;
            uint v3366 = 0u - v3344;
            bool v3367 = int(v3365) > int(v3344);
            uint v3368 = v3367 ? 1u : 0u;
            uint v3369 = v3361 - v3368;
            bool v3370 = int(v3365) < int(v3366);
            uint v3371 = v3370 ? 1u : 0u;
            uint v3372 = v3369 + v3371;
            uint v3373 = v3347 ? v3372 : v3342;
            uint v3376 = ((1048320u & v3301) | (v3299 << 20u)) | (255u & v3286);
            float v3377 = input.position.y * asfloat(v3336);
            bool v3378 = input.position.y == 0.0f;
            float v3379 = v3378 ? 0.0f : v3377;
            float v3381 = input.position.x * asfloat(v3373);
            bool v3382 = input.position.x == 0.0f;
            float v3383 = v3382 ? 0.0f : v3381;

            // Feedback is a bit payload. Replicate the same word into all four channels.
            RWTexture2D<float4> v3390 = ResourceDescriptorHeap[(min((v230.x & 134217727u), 606782u))];
            v3390[uint2(uint(v3383), uint(v3379))] = (asfloat((1u + v3376))).xxxx;
        }
        else
        {
        }
    }
    float4 v3395 = c128[2u];
    float v3401 = mad(-5.0f, (asfloat(0xBF4CCCCDu) + v245), 1.0f);
    float v3402 = saturate(v3401);
    bool v3403 = v3395.x == 1.0f;
    bool v3404 = v3395.y == 1.0f;
    bool v3405 = v3395.z == 1.0f;
    bool v3406 = v3395.w == 1.0f;
    // The remaining material descriptors are only needed after the terrain blend.
    uint v24 = material.Load(min(materialBase + 4u, materialLimit) + materialBias);
    uint v39 = material.Load(min(materialBase + 12u, materialLimit) + materialBias);
    uint v49 = material.Load(min(materialBase + 16u, materialLimit) + materialBias);
    uint v59 = material.Load(min(materialBase + 20u, materialLimit) + materialBias);
    uint v69 = material.Load(min(materialBase + 24u, materialLimit) + materialBias);
    uint v74 = material.Load(min(materialBase + 32u, materialLimit) + materialBias);
    uint v79 = material.Load(min(materialBase, materialLimit) + materialBias);
    uint v89 = material.Load(min(materialBase + 64u, materialLimit) + materialBias);
    float4 v134 = c128[0u];
    float4 v139 = c128[1u];
    float v145 = mad(v134.y, input.uv0.y, v134.w);
    float v147 = mad(v139.x, input.uv0.z, v139.z);
    float v149 = mad(v139.y, input.uv0.w, v139.w);
    float v153 = mad(v134.x, input.uv0.x, v134.z);
    float4 v150 = c128[9u];
    float v166 = asfloat(v154.z);
    bool v167 = v166 == 2.0f;
    bool v170 = v166 == 1.0f;
    float v171 = v167 ? input.uv0.z : input.uv1.x;
    float v172 = v167 ? input.uv0.w : input.uv1.y;
    bool v173 = v150.x == 2.0f;
    float v174 = v170 ? input.uv0.x : v171;
    float v175 = v170 ? input.uv0.y : v172;
    bool v176 = v150.x == 1.0f;
    float v177 = v173 ? input.uv0.z : input.uv1.x;
    float v178 = v173 ? input.uv0.w : input.uv1.y;
    float v179 = v176 ? input.uv0.x : v177;
    float v180 = v176 ? input.uv0.y : v178;
    uint v3407 = v49 & 134217727u;
    Texture2D<float4> v3410 = ResourceDescriptorHeap[(min(v3407, 606782u))];
    float v3411 = v3403 ? v153 : v147;
    float v3412 = v3403 ? v145 : v149;
    float4 v3413 = v3410.Sample(v206, float2(v3411, v3412));
    uint v3415 = v79 & 134217727u;
    Texture2D<float4> v3418 = ResourceDescriptorHeap[(min(v3415, 606782u))];
    float v3419 = v3404 ? v153 : v147;
    float v3420 = v3404 ? v145 : v149;
    float4 v3421 = v3418.Sample(v206, float2(v3419, v3420));
    uint v3423 = v59 & 134217727u;
    Texture2D<float4> v3426 = ResourceDescriptorHeap[(min(v3423, 606782u))];
    float v3427 = v3405 ? v153 : v147;
    float v3428 = v3405 ? v145 : v149;
    float4 v3429 = v3426.Sample(v206, float2(v3427, v3428));
    float v3432 = input.uv10.y * input.uv10.y;
    uint v3433 = v24 & 134217727u;
    Texture2D<float4> v3436 = ResourceDescriptorHeap[(min(v3433, 606782u))];
    float v3437 = v3406 ? v153 : v147;
    float v3438 = v3406 ? v145 : v149;
    float4 v3439 = v3436.Sample(v206, float2(v3437, v3438));
    float v3442 = input.uv7.y * input.uv7.y;
    float v3444 = input.uv6.y * input.uv6.y;
    float v3446 = mad(input.uv7.x, input.uv7.x, v3442);
    float v3448 = mad(input.uv10.x, input.uv10.x, v3432);
    float v3450 = mad(input.uv6.x, input.uv6.x, v3444);
    float v3452 = mad(input.uv7.z, input.uv7.z, v3446);
    float v3454 = mad(input.uv6.z, input.uv6.z, v3450);
    Texture2D<float4> v3458 = ResourceDescriptorHeap[(min((v39 & 134217727u), 606782u))];
    float4 v3459 = v3458.SampleLevel(v207, float2(v202, v203), 0.0f);
    float v3461 = max(v3452, asfloat(0x00800000u));
    float v3462 = rsqrt(v3461);
    float4 v3463 = c128[16u];
    float4 v3468 = c128[17u];
    float4 v3473 = c128[13u];
    float4 v3478 = c128[14u];
    float4 v3483 = c128[15u];
    uint v3488 = biases >> 18u;
    uint v3489 = v3488 & 12u;
    float v3490 = drawData.Load<float>(v3489);
    float v3492 = max(v3454, asfloat(0x00800000u));
    float v3493 = rsqrt(v3492);
    float v3494 = v3493 * input.uv6.y;
    float v3495 = 1.0f - v3490;
    float v3496 = v3413.z - v3463.x;
    float v3497 = v3421.z - v3463.y;
    float v3498 = v3429.z - v3463.z;
    float v3499 = -1.0f + v3413.z;
    float v3500 = -1.0f + v3429.z;
    float v3504 = v3473.x + v3499;
    float v3505 = v3439.z - v3463.w;
    float v3506 = max(asfloat(0x3C23D70Au), (v3483.x * v3496));
    float v3507 = max(asfloat(0x3C23D70Au), (v3483.y * v3497));
    float v3508 = max(asfloat(0x3C23D70Au), (v3483.z * v3498));
    float v3509 = -1.0f + v3439.z;
    float v3514 = v3131 * v245;
    float v3515 = max(asfloat(0x3C23D70Au), (v3483.w * v3505));
    float v3516 = (v3506 * v253) * v3402;
    float v3517 = saturate(v3516);
    float v3518 = (v3507 * v252) * v3402;
    float v3519 = saturate(v3518);
    float v3520 = (v3508 * v257) * v3402;
    float v3521 = saturate(v3520);
    float v3526 = max(v3517, v3519);
    float v3527 = max(v3526, v3521);
    float v3529 = (v3515 * v261) * v3402;
    float v3530 = saturate(v3529);
    float v3539 = max(v3527, v3530);
    float v3540 = max(v3539, v3514);
    float v3541 = mad(-19.0f, (saturate((asfloat(0x3FE08FB8u) * (asfloat(0xBE4CCCCDu) + v3468.w)))), 20.0f);
    float v3542 = mad(-19.0f, (saturate((asfloat(0x3FE08FB8u) * (asfloat(0xBE4CCCCDu) + v3468.x)))), 20.0f);
    float v3543 = mad(-19.0f, (saturate((asfloat(0x3FE08FB8u) * (asfloat(0xBE4CCCCDu) + v3468.z)))), 20.0f);
    float v3544 = mad(-19.0f, (saturate((asfloat(0x3FE08FB8u) * (asfloat(0xBE4CCCCDu) + v3468.y)))), 20.0f);
    float v3545 = 1.0f / v3540;
    float v3546 = asfloat(0x3CA3D70Au) * v3478.w;
    float v3547 = v3473.z + v3500;
    float v3548 = v3519 * v3545;
    bool v3549 = v3519 == 0.0f;
    float v3550 = v3549 ? 0.0f : v3548;
    float v3551 = v3517 * v3545;
    bool v3552 = v3517 == 0.0f;
    float v3553 = v3552 ? 0.0f : v3551;
    float v3554 = v3530 * v3545;
    bool v3555 = v3530 == 0.0f;
    float v3556 = v3555 ? 0.0f : v3554;
    float v3557 = v3521 * v3545;
    bool v3558 = v3521 == 0.0f;
    float v3559 = v3558 ? 0.0f : v3557;
    float v3560 = v3514 * v3545;
    bool v3561 = v3514 == 0.0f;
    float v3562 = v3561 ? 0.0f : v3560;
    float v3563 = log2(v3550);
    float v3564 = log2(v3559);
    float v3565 = log2(v3556);
    float v3567 = input.uv2.y * input.uv2.y;
    float v3568 = log2(v3553);
    float v3570 = mad(input.uv2.x, input.uv2.x, v3567);
    float v3572 = log2(v3562);
    float v3574 = input.uv8.y * input.uv8.y;
    float v3575 = mad(input.uv2.z, input.uv2.z, v3570);
    float v3577 = exp2((v3564 * v3543));
    float v3578 = input.uv4.y * input.uv4.y;
    float v3580 = mad(input.uv8.x, input.uv8.x, v3574);
    float v3581 = exp2((v3568 * v3542));
    float v3583 = mad(input.uv4.x, input.uv4.x, v3578);
    float v3584 = exp2((v3563 * v3544));
    float v3585 = asfloat(0xBA83126Fu) + v3577;
    float v3586 = mad(input.uv4.z, input.uv4.z, v3583);
    float v3587 = exp2((v3565 * v3541));
    float v3588 = asfloat(0xBA83126Fu) + v3581;
    float v3589 = exp2((10.0f * v3572));
    float v3590 = asfloat(0xBA83126Fu) + v3584;
    float v3591 = asfloat(0xBA83126Fu) + v3587;
    float v3593 = max(v3575, asfloat(0x00800000u));
    float v3594 = rsqrt(v3593);
    float v3596 = asfloat(0xBA83126Fu) + v3589;
    float v3597 = -1.0f + v3421.z;
    float v3598 = input.uv5.y * input.uv5.y;
    float v3599 = max(v3586, asfloat(0x00800000u));
    float v3600 = rsqrt(v3599);
    float v3601 = (v3588 + v3590) + (v3585 + v3591);
    float v3602 = v3473.y + v3597;
    float v3603 = mad(input.uv5.x, input.uv5.x, v3598);
    float v3604 = asfloat(0x3CA3D70Au) * v3478.x;
    float v3606 = v3594 * input.uv2.z;
    float v3607 = mad(input.uv5.z, input.uv5.z, v3603);
    float v3608 = v3594 * input.uv2.y;
    float v3609 = 1.0f / (v3596 + v3601);
    float v3610 = asfloat(0x3CA3D70Au) * v3478.y;
    float v3612 = mad(input.uv8.z, input.uv8.z, v3580);
    float v3613 = mad(input.uv8.z, input.uv8.z, v3448);
    float v3614 = v3594 * input.uv2.x;
    float v3615 = max(v3607, asfloat(0x00800000u));
    float v3616 = rsqrt(v3615);
    float v3617 = v3590 * v3609;
    bool v3618 = v3590 == 0.0f;
    float v3619 = v3618 ? 0.0f : v3617;
    float v3620 = saturate(v3619);
    float v3621 = v3588 * v3609;
    bool v3622 = v3588 == 0.0f;
    float v3623 = v3622 ? 0.0f : v3621;
    float v3624 = saturate(v3623);
    float v3625 = v3591 * v3609;
    bool v3626 = v3591 == 0.0f;
    float v3627 = v3626 ? 0.0f : v3625;
    float v3628 = saturate(v3627);
    float v3629 = v3585 * v3609;
    bool v3630 = v3585 == 0.0f;
    float v3631 = v3630 ? 0.0f : v3629;
    float v3632 = saturate(v3631);
    float v3633 = max(v3612, asfloat(0x00800000u));
    float v3634 = rsqrt(v3633);
    float v3640 = v3478.y * (asfloat(0x3CA3D70Au) * v3620);
    float v3641 = v3478.x * (asfloat(0x3CA3D70Au) * v3624);
    float v3643 = mad(v3624, v3604, (v3620 * v3610));
    float v3644 = max(v3613, asfloat(0x00800000u));
    float v3645 = rsqrt(v3644);
    float v3647 = v3478.w * (asfloat(0x3CA3D70Au) * v3628);
    float v3648 = mad(v3628, v3546, v3643);
    float v3649 = v3478.z * (asfloat(0x3CA3D70Au) * v3632);
    float v3650 = mad(v3641, v3504, (v3640 * v3602));
    float v3651 = asfloat(0x3CA3D70Au) * v3478.z;
    float v3652 = -v3495;
    float v3653 = mad(v3652, v3459.x, 1.0f);
    float v3654 = v3616 * input.uv5.y;
    float v3655 = mad(v3647, (v3473.w + v3509), v3650);
    float v3656 = mad(v3632, v3651, v3648);
    float v3657 = v3616 * input.uv5.z;
    float v3659 = v3653 * input.uv15;
    float v3660 = v3634 * input.uv8.z;
    float v3661 = mad(v3649, v3547, v3655);
    float v3662 = v3616 * input.uv5.x;
    float v3663 = v3600 * input.uv4.z;
    float v3664 = v3600 * input.uv4.y;
    float v3665 = v3600 * input.uv4.x;
    float v3666 = v3634 * input.uv8.y;
    float v3667 = v3634 * input.uv8.x;
    float v3668 = v3645 * input.uv10.y;
    float v3669 = v3462 * input.uv7.y;
    float v3670 = v3493 * input.uv6.x;
    float v3671 = v3656 * v3659;
    float v3672 = v3645 * input.uv10.x;
    float v3673 = v3462 * input.uv7.z;
    float v3674 = v3462 * input.uv7.x;
    float v3675 = v3493 * input.uv6.z;
    float v3676 = v3495 * v3459.x;
    float v3677 = v3596 * v3609;
    bool v3678 = v3596 == 0.0f;
    float v3679 = v3678 ? 0.0f : v3677;
    bool v3680 = 0.0f < v3671;

    float v3757;
    float v3758;
    float v3759;
    float v3760;
    if (v3680)
    {
        float v3688 = v3620 * (v3473.y * v3610);
        float v3689 = mad(v3624, (v3473.x * v3604), v3688);
        float v3690 = 1.0f / (min(-1.0f, v3660));
        float v3691 = mad(v3628, (v3473.w * v3546), v3689);
        float v3692 = mad(v3632, (v3473.z * v3651), v3691);
        float v3693 = v3667 * v3690;
        bool v3694 = v3667 == 0.0f;
        float v3695 = v3694 ? 0.0f : v3693;
        float v3696 = v3672 * v3690;
        bool v3697 = v3672 == 0.0f;
        float v3698 = v3697 ? 0.0f : v3696;
        float v3699 = v3666 * v3690;
        bool v3700 = v3666 == 0.0f;
        float v3701 = v3700 ? 0.0f : v3699;
        float v3702 = v3668 * v3690;
        bool v3703 = v3668 == 0.0f;
        float v3704 = v3703 ? 0.0f : v3702;
        float v3705 = v3692 * v3659;
        float v3706 = mad(v3704, v3705, v149);
        float v3707 = mad(v3701, v3705, v145);
        float v3708 = mad(v3698, v3705, v147);
        float v3709 = mad(v3695, v3705, v153);
        Texture2D<float4> v3712 = ResourceDescriptorHeap[(min(v3407, 606782u))];
        float v3713 = v3403 ? v3709 : v3708;
        float v3714 = v3403 ? v3707 : v3706;
        float4 v3715 = v3712.Sample(v206, float2(v3713, v3714));
        Texture2D<float4> v3719 = ResourceDescriptorHeap[(min(v3415, 606782u))];
        float v3720 = v3404 ? v3709 : v3708;
        float v3721 = v3404 ? v3707 : v3706;
        float4 v3722 = v3719.Sample(v206, float2(v3720, v3721));
        Texture2D<float4> v3726 = ResourceDescriptorHeap[(min(v3423, 606782u))];
        float v3727 = v3405 ? v3709 : v3708;
        float v3728 = v3405 ? v3707 : v3706;
        float4 v3729 = v3726.Sample(v206, float2(v3727, v3728));
        Texture2D<float4> v3733 = ResourceDescriptorHeap[(min(v3433, 606782u))];
        float v3734 = v3406 ? v3709 : v3708;
        float v3735 = v3406 ? v3707 : v3706;
        float4 v3736 = v3733.Sample(v206, float2(v3734, v3735));
        float v3739 = mad(v3722.z, v3620, (v3715.z * v3624));
        float v3740 = asfloat(0x3F333333u) * v3671;
        float v3741 = mad(v3729.z, v3632, v3739);
        float v3746 = mad(v3736.z, v3628, v3741);
        float v3747 = 1.0f - v3746;
        float v3748 = -(v3740 * v3704);
        float v3749 = mad(v3748, v3747, v3706);
        float v3750 = -(v3740 * v3698);
        float v3751 = mad(v3750, v3747, v3708);
        float v3752 = -(v3740 * v3701);
        float v3753 = mad(v3752, v3747, v3707);
        float v3754 = -(v3740 * v3695);
        float v3755 = mad(v3754, v3747, v3709);
        v3757 = v3755;
        v3758 = v3753;
        v3759 = v3751;
        v3760 = v3749;
    }
    else
    {
        v3757 = v153;
        v3758 = v145;
        v3759 = v147;
        v3760 = v149;
    }
    float4 v3761 = c128[7u];
    bool v3763 = v3761.w <= 1.0f;

    float v3769;
    float v3770;
    if (v3763)
    {
        v3769 = v175;
        v3770 = v174;
    }
    else
    {
        float v3765 = mad(0.9921875f, v174, 0.00390625f);
        float v3766 = mad(0.9921875f, v175, 0.00390625f);
        v3769 = v3766;
        v3770 = v3765;
    }
    bool v3771 = v3761.w <= 0.0f;

    uint v3779;
    uint v3780;
    if (v3771)
    {
        v3779 = (min((v89 & 134217727u), 606782u));
        v3780 = 67u;
    }
    else
    {
        v3779 = (min((v89 & 134217727u), 606782u));
        v3780 = 64u;
    }
    float v3783 = saturate(v3679);
    Texture2D<float4> v3785 = ResourceDescriptorHeap[v3779];
    SamplerState v3787 = SamplerDescriptorHeap[v3780];
    float4 v3788 = v3785.Sample(v3787, float2(v3770, v3769));
    bool v3793 = asfloat(0x3D25AEE6u) < input.color0.x;
    float v3796 = log2((asfloat(0x3F72A76Fu) * (asfloat(0x3D6147AEu) + input.color0.x)));
    float v3798 = exp2((asfloat(0x4019999Au) * v3796));
    float v3799 = asfloat(0x3D9E8391u) * input.color0.x;
    float v3800 = v3793 ? v3798 : v3799;
    bool v3802 = asfloat(0x3D25AEE6u) < input.color0.y;
    float v3805 = log2((asfloat(0x3F72A76Fu) * (asfloat(0x3D6147AEu) + input.color0.y)));
    float v3807 = exp2((asfloat(0x4019999Au) * v3805));
    float v3808 = asfloat(0x3D9E8391u) * input.color0.y;
    float v3809 = v3802 ? v3807 : v3808;
    bool v3811 = asfloat(0x3D25AEE6u) < input.color0.z;
    float v3814 = log2((asfloat(0x3F72A76Fu) * (asfloat(0x3D6147AEu) + input.color0.z)));
    float v3816 = exp2((asfloat(0x4019999Au) * v3814));
    float v3817 = asfloat(0x3D9E8391u) * input.color0.z;
    float v3818 = v3811 ? v3816 : v3817;

    // Accumulate the four material contributions in source order.
    float v3819 = 1.0f - v240;
    float v3820 = input.uv3.y * input.uv3.y;
    float v3821 = 1.0f - v242;
    float v3822 = -10.0f + input.position.w;
    float v3823 = v3624 * v3819;
    float v3825 = mad(input.uv3.x, input.uv3.x, v3820);
    float v3826 = v3632 * v3821;
    float v3827 = mad(v3624, v240, (v3620 * v239));
    float v3828 = mad(input.uv3.z, input.uv3.z, v3825);
    float v3829 = 1.0f - v239;
    float v3830 = 1.0f - v241;
    float v3831 = mad(v3628, v241, v3827);
    float v3832 = rsqrt(v3828);
    float v3833 = mad(asfloat(0xBE4CCCCDu), v3822, 1.0f);
    float v3834 = saturate(v3833);
    float4 v3835 = c128[33u];
    float4 v3838 = c128[34u];
    float4 v3841 = c128[35u];
    float4 v3844 = c128[36u];
    float v3847 = mad(v3632, v242, v3831);
    bool v3848 = 0.0f < v3823;
    float v3849 = v3620 * v3829;
    float v3850 = v3628 * v3830;
    float v3852 = saturate((v3847 + v3783));
    float v3853 = input.uv3.x * v3832;
    bool v3854 = input.uv3.x == 0.0f;
    float v3855 = v3854 ? 0.0f : v3853;
    float v3856 = input.uv3.y * v3832;
    bool v3857 = input.uv3.y == 0.0f;
    float v3858 = v3857 ? 0.0f : v3856;
    float v3859 = input.uv3.z * v3832;
    bool v3860 = input.uv3.z == 0.0f;
    float v3861 = v3860 ? 0.0f : v3859;
    bool v3862 = 1.0f > v3852;
    float v3863 = v3835.x * v3834;
    float v3864 = v3838.x * v3834;
    float v3865 = v3841.x * v3834;
    float v3866 = v3844.x * v3834;
    float v3867 = v3835.y * v3834;
    float v3868 = v3838.y * v3834;
    float v3869 = v3841.y * v3834;
    float v3870 = v3844.y * v3834;
    bool v3871 = v3862 && v3848;
    bool v3872 = !v3871;
    Texture2DArray<float4> v3876 = ResourceDescriptorHeap[(min((v69 & 134217727u), 606782u))];

    float v4239;
    float v4240;
    float v4241;
    float v4242;
    float v4243;
    float v4244;
    float v4245;
    float v4246;
    float v4247;
    float v4248;
    float v4249;
    if (v3872)
    {
        v4239 = 0.0f;
        v4240 = 0.0f;
        v4241 = 0.0f;
        v4242 = 0.0f;
        v4243 = 0.0f;
        v4244 = 0.0f;
        v4245 = 0.0f;
        v4246 = 0.0f;
        v4247 = 0.0f;
        v4248 = 0.0f;
        v4249 = 0.0f;
    }
    else
    {
        float v3880 = v3403 ? v3758 : v3760;
        float v3881 = v3403 ? v3757 : v3759;
        Texture2D<float4> v3884 = ResourceDescriptorHeap[(min(v3407, 606782u))];
        float4 v3885 = v3884.Sample(v206, float2(v3881, v3880));
        uint4 v3889 = asuint(c128[20u]);
        uint4 v3891 = asuint(c128[23u]);
        float4 v3893 = c128[25u];
        float4 v3895 = c128[18u];
        bool v3897 = v3893.z == 0.0f;

        uint v3911;
        if (v3897)
        {
            v3911 = v3891.x;
        }
        else
        {
            bool v3899 = v3895.x == 0.0f;
            bool v3901 = asfloat(v3889.x) > 0.0f;
            float v3902 = 1.0f - v3885.w;
            bool v3903 = v3901 && v3899;
            float v3904 = v3903 ? v3902 : v3885.w;
            float v3906 = v3904 * asfloat(v3891.x);
            v3911 = asuint(saturate(v3906));
        }
        float4 v3912 = c128[22u];
        float v3915 = v3885.w * asfloat(v3889.x);
        float v3916 = v3912.x * v3800;
        bool v3917 = v3912.x == 0.0f;
        float v3918 = v3917 ? 0.0f : v3916;
        float v3919 = v3912.x * v3809;
        float v3920 = v3917 ? 0.0f : v3919;
        float v3921 = v3912.x * v3818;
        float v3922 = v3917 ? 0.0f : v3921;
        float4 v3923 = c128[24u];
        uint v83 = material.Load(min(materialBase + 56u, materialLimit) + materialBias);
        Texture2D<float4> v3928 = ResourceDescriptorHeap[(min((v83 & 134217727u), 606782u))];
        float4 v3929 = v3928.Sample(v210, float2(v3881, v3880));
        bool v3934 = abs(v3923.y) > 0.0f;

        float v3992;
        float v3993;
        float v3994;
        if (v3934)
        {
            bool v3962 = v3929.y == 0.0f;
            float v3963 = v3929.x * v3800;
            bool v3964 = v3929.x == 0.0f;
            float v3965 = v3964 ? 0.0f : v3963;
            float v3967 = v3929.y * v3809;
            float v3968 = v3962 ? 0.0f : v3967;
            float v3970 = v3929.z * v3818;
            bool v3971 = v3929.z == 0.0f;
            float v3972 = v3971 ? 0.0f : v3970;
            float v3974 = mad(asfloat(0x3E59999Au), v3929.x, (asfloat(0x3F372474u) * v3929.y));
            float v3975 = mad(asfloat(0x3D93A92Au), v3929.z, v3974);
            float v3976 = -v3929.x;
            float v3977 = mad(v3918, v3975, v3976);
            float v3978 = -v3918;
            float v3979 = mad(v3978, v3975, saturate(v3965));
            float v3980 = -v3929.y;
            float v3981 = mad(v3920, v3975, v3980);
            float v3982 = -v3920;
            float v3983 = mad(v3982, v3975, saturate(v3968));
            float v3984 = -v3929.z;
            float v3985 = mad(v3922, v3975, v3984);
            float v3986 = -v3922;
            float v3987 = mad(v3986, v3975, saturate(v3972));
            float v3988 = mad(v3979, input.color2.z, v3977);
            float v3989 = mad(v3983, input.color2.z, v3981);
            float v3990 = mad(v3987, input.color2.z, v3985);
            v3992 = v3988;
            v3993 = v3989;
            v3994 = v3990;
        }
        else
        {
            float4 v3936 = c128[21u];
            bool v3938 = v3936.x == 1.0f;

            float v3954;
            float v3955;
            float v3956;
            if (v3938)
            {
                float v3947 = v3918 * v3929.x;
                float v3949 = v3920 * v3929.y;
                float v3951 = v3922 * v3929.z;
                v3954 = saturate(v3947);
                v3955 = saturate(v3951);
                v3956 = saturate(v3949);
            }
            else
            {
                float v3941 = mad(asfloat(0x3E59999Au), v3929.x, (asfloat(0x3F372474u) * v3929.y));
                float v3942 = mad(asfloat(0x3D93A92Au), v3929.z, v3941);
                v3954 = (v3918 * v3942);
                v3955 = (v3922 * v3942);
                v3956 = (v3920 * v3942);
            }
            float v3957 = v3954 - v3929.x;
            float v3958 = v3956 - v3929.y;
            float v3959 = v3955 - v3929.z;
            v3992 = v3957;
            v3993 = v3958;
            v3994 = v3959;
        }
        bool v3997 = abs(v3923.x) > 0.0f;
        float4 v3998 = c128[19u];
        float v4000 = asfloat(v3911);
        float v4001 = mad(v3992, v4000, v3929.x);
        float v4002 = mad(v3993, v4000, v3929.y);
        float v4003 = mad(v3994, v4000, v3929.z);
        bool v4004 = v3895.x == 1.0f;
        float v4005 = v3998.x * v3788.x;
        float v4006 = v3998.x * v3788.y;
        float v4007 = v3998.x * v3788.z;

        float v4029;
        float v4030;
        float v4031;
        if (v4004)
        {
            float v4019 = v3997 ? v4001 : v3929.x;
            float v4022 = v3997 ? v4002 : v3929.y;
            float v4025 = v3997 ? v4003 : v3929.z;
            v4029 = (saturate((v4007 * v4025)));
            v4030 = (saturate((v4006 * v4022)));
            v4031 = (saturate((v4005 * v4019)));
        }
        else
        {
            float v4009 = v3997 ? v4002 : v3929.y;
            float v4011 = v3997 ? v4001 : v3929.x;
            float v4012 = mad(asfloat(0x3E59999Au), v4011, (asfloat(0x3F372474u) * v4009));
            float v4013 = v3997 ? v4003 : v3929.z;
            float v4014 = mad(asfloat(0x3D93A92Au), v4013, v4012);
            v4029 = (v4007 * v4014);
            v4030 = (v4006 * v4014);
            v4031 = (v4005 * v4014);
        }
        uint v4034 = asuint(saturate(v3915));
        bool v4036 = abs(v3893.y) > 0.0f;
        uint v4037 = v4036 ? v4034 : v3889.x;
        uint4 v4038 = asuint(c128[30u]);
        float v4040 = saturate(v3867);
        float v4042 = v3997 ? v4001 : v3929.x;
        float v4043 = v4031 - v4042;
        float v4044 = v3997 ? v4002 : v3929.y;
        float v4045 = v4030 - v4044;
        float v4046 = v3997 ? v4003 : v3929.z;
        float v4047 = v4029 - v4046;
        float v4048 = v4040 + saturate(v3863);
        float v4049 = asfloat(v4037);
        float v4050 = mad(v4043, v4049, v4042);
        float v4051 = mad(v4045, v4049, v4044);
        float v4052 = mad(v4047, v4049, v4046);
        bool v4053 = 0.0f < v4048;
        float v4054 = v4001 - v4050;
        float v4055 = v4002 - v4051;
        float v4056 = v4003 - v4052;
        float v4057 = mad(v4054, input.color0.w, v4050);
        float v4058 = mad(v4055, input.color0.w, v4051);
        float v4059 = mad(v4056, input.color0.w, v4052);

        float v4118;
        float v4119;
        float v4120;
        float v4121;
        float v4122;
        uint v4123;
        float v4124;
        float v4125;
        if (v4053)
        {
            float4 v4062 = c128[32u];
            float v4064 = round(v4062.x);
            uint v4065 = biases >> 2u;
            float3 v4067 = originData.Load<float3>((v4065 & 12u));
            float v4073 = v4067.x * v4067.x;
            float v4076 = mad(v4067.y, v4067.y, v4073);
            float v4077 = mad(v4067.z, v4067.z, v4076);
            float v4078 = sqrt(v4077);
            float v4079 = (v3835.z * v3881) * v4078;
            float v4080 = (v3835.w * v3880) * v4078;
            float4 v4081 = v3876.Sample(v210, float3(v4079, v4080, v4064));
            float4 v4085 = c129[0u];
            float4 v4089 = c129[1u];
            float v4091 = max(1.0f, v4040);
            float v4092 = v4091 * v3823;
            float v4093 = -0.5f + v4081.z;
            float v4094 = mad(v4081.y, 2.0f, -1.0f);
            float v4095 = mad(v4081.x, 2.0f, -1.0f);
            float v4096 = mad(v4093, v3823, 0.5f);
            float v4098 = saturate(v4096);
            float v4099 = mad(v4096, -2.0f, 1.0f);
            float v4101 = mad(v4096, 2.0f, -1.0f);
            float v4103 = mad(v4098, 2.0f, -1.0f);
            float v4104 = mad(v4085.y, saturate(v4099), v3885.y);
            float v4105 = 0.5f * saturate(v4101);
            float v4106 = mad(v4098, -2.0f, 1.0f);
            float v4108 = mad(v4103, v4085.x, 1.0f);
            float v4109 = mad(v4105, v4085.z, v4104);
            float v4112 = mad(v4106, v4089.y, asfloat(v4038.x));
            v4118 = saturate(v4109);
            v4119 = (v4108 * v4059);
            v4120 = (v4108 * v4058);
            v4121 = (v4108 * v4057);
            v4122 = v4096;
            v4123 = asuint(v4112);
            v4124 = (v4092 * v4094);
            v4125 = (v4092 * v4095);
        }
        else
        {
            v4118 = v3885.y;
            v4119 = v4059;
            v4120 = v4058;
            v4121 = v4057;
            v4122 = 0.0f;
            v4123 = v4038.x;
            v4124 = 0.0f;
            v4125 = 0.0f;
        }
        float4 v4126 = c128[6u];
        float4 v4127 = c128[26u];
        float v4130 = -v4124;
        float v4131 = mad(v4130, v4124, 1.0f);
        float v4132 = -v4125;
        float v4133 = mad(v4132, v4125, v4131);
        float v4134 = max(asfloat(0x38D1B717u), v4133);
        float v4135 = sqrt(v4134);
        uint v101 = material.Load(min(materialBase + 60u, materialLimit) + materialBias);
        Texture2D<float4> v4139 = ResourceDescriptorHeap[(min((v101 & 134217727u), 606782u))];
        float4 v4140 = v4139.Sample(v210, float2(v3881, v3880));
        float v4143 = -1.0f + v4135;
        float v4144 = mad(v4143, v4040, 1.0f);
        float v4145 = mad(v4140.y, 2.0f, -1.0f);
        float v4146 = mad(v4140.x, 2.0f, -1.0f);
        float v4147 = v4126.x * v4145;
        float v4148 = v4126.x * v4146;
        float v4149 = -v4147;
        float v4150 = mad(v4149, v4147, 1.0f);
        float v4151 = mad(v4124, v4040, v4147);
        float v4152 = -v4148;
        float v4153 = mad(v4152, v4148, v4150);
        float v4154 = mad(v4125, v4040, v4148);
        float v4156 = max(asfloat(0x38D1B717u), v4153);
        float v4157 = mad(v4154, v4154, (v4151 * v4151));
        float v4158 = sqrt(v4156);
        float v4159 = v4144 * v4158;
        float v4160 = mad(v4159, v4159, v4157);
        float v4161 = max(v4160, asfloat(0x00800000u));
        float v4162 = rsqrt(v4161);
        float v4163 = v4162 * v4151;
        float v4164 = v4162 * v4154;
        float v4165 = v3403 ? v3654 : v3669;
        float v4167 = v3403 ? v3662 : v3674;
        float v4169 = v4159 * v4162;
        float v4170 = v3403 ? v3664 : v3494;
        float v4171 = mad(v4164, v4170, (v4163 * v4165));
        float v4172 = v3403 ? v3657 : v3673;
        float v4174 = v3403 ? v3665 : v3670;
        float v4175 = mad(v4164, v4174, (v4163 * v4167));
        float v4177 = mad(v4169, v3608, v4171);
        float v4178 = v3403 ? v3663 : v3675;
        float v4179 = mad(v4164, v4178, (v4163 * v4172));
        float v4180 = mad(v4169, v3614, v4175);
        float v4181 = -v4118;
        float v4182 = mad(v4118, (v4127.x + 1.0f), v4181);
        float v4183 = -v3858;
        float v4185 = mad(v4169, v3606, v4179);
        float v4186 = -v3855;
        float v4187 = mad(v4186, v4180, (v4183 * v4177));
        float v4188 = -v3861;
        float v4189 = mad(v4188, v4185, v4187);
        float v4190 = 1.0f - v4189;
        float v4191 = saturate(v4190);
        float v4192 = v4191 * v4191;
        float v4193 = v4192 * v4192;
        float v4196 = mad((v4193 * v4193), (v4192 * v4182), v4118);

        float v4215;
        if (v4053)
        {
            float v4199 = v3885.z + v3885.z;
            bool v4200 = 0.5f > v3885.z;
            float v4201 = 1.0f - v3885.z;
            float v4202 = 1.0f - v4122;
            float v4203 = -v4199;
            float v4204 = mad(v4203, v4122, 1.0f);
            float v4205 = mad(v4201, -2.0f, -0.0f);
            float v4206 = mad(v4205, v4202, v4204);
            float v4207 = -v3885.z;
            float v4208 = mad(v4199, v4122, v4207);
            float v4209 = v4200 ? 0.0f : 1.0f;
            float v4210 = mad(v4206, v4209, v4208);
            float4 v4211 = c129[1u];
            float v4213 = mad(v4211.z, v4210, v3885.z);
            v4215 = v4213;
        }
        else
        {
            v4215 = v3885.z;
        }
        float4 v4216 = c128[31u];
        float4 v4217 = c128[11u];
        float4 v4218 = c128[10u];
        float v4228 = mad(v4218.x, (asfloat(0xBEFCFCFDu) + v4215), (asfloat(0x3EFCFCFDu) + v4217.x));
        v4239 = (v4121 * v3823);
        v4240 = (v4119 * v3823);
        v4241 = (v4120 * v3823);
        v4242 = (v4196 * v3823);
        v4243 = (v4216.x * v3823);
        v4244 = (v3885.w * v3823);
        v4245 = (asfloat(v4123) * v3823);
        v4246 = (v4228 * v3823);
        v4247 = (v4185 * v3823);
        v4248 = (v4180 * v3823);
        v4249 = (v4177 * v3823);
    }
    bool v4250 = 0.0f < v3849;
    bool v4251 = v4250 && v3862;

    float v4613;
    float v4614;
    float v4615;
    float v4616;
    float v4617;
    float v4618;
    float v4619;
    float v4620;
    float v4621;
    float v4622;
    float v4623;
    if (v4251)
    {
        float v4254 = v3404 ? v3758 : v3760;
        float v4255 = v3404 ? v3757 : v3759;
        Texture2D<float4> v4258 = ResourceDescriptorHeap[(min(v3415, 606782u))];
        float4 v4259 = v4258.Sample(v206, float2(v4255, v4254));
        uint4 v4263 = asuint(c128[20u]);
        uint4 v4265 = asuint(c128[23u]);
        float4 v4267 = c128[25u];
        float4 v4269 = c128[18u];
        bool v4271 = v4267.z == 0.0f;

        uint v4285;
        if (v4271)
        {
            v4285 = v4265.y;
        }
        else
        {
            bool v4273 = v4269.y == 0.0f;
            bool v4275 = asfloat(v4263.y) > 0.0f;
            float v4276 = 1.0f - v4259.w;
            bool v4277 = v4275 && v4273;
            float v4278 = v4277 ? v4276 : v4259.w;
            float v4280 = v4278 * asfloat(v4265.y);
            v4285 = asuint(saturate(v4280));
        }
        float4 v4286 = c128[22u];
        float v4289 = v4259.w * asfloat(v4263.y);
        float v4290 = v4286.y * v3800;
        bool v4291 = v4286.y == 0.0f;
        float v4292 = v4291 ? 0.0f : v4290;
        float v4293 = v4286.y * v3809;
        float v4294 = v4291 ? 0.0f : v4293;
        float v4295 = v4286.y * v3818;
        float v4296 = v4291 ? 0.0f : v4295;
        float4 v4297 = c128[24u];
        uint v54 = material.Load(min(materialBase + 48u, materialLimit) + materialBias);
        Texture2D<float4> v4302 = ResourceDescriptorHeap[(min((v54 & 134217727u), 606782u))];
        float4 v4303 = v4302.Sample(v210, float2(v4255, v4254));
        bool v4308 = abs(v4297.y) > 0.0f;

        float v4366;
        float v4367;
        float v4368;
        if (v4308)
        {
            bool v4336 = v4303.y == 0.0f;
            float v4337 = v4303.x * v3800;
            bool v4338 = v4303.x == 0.0f;
            float v4339 = v4338 ? 0.0f : v4337;
            float v4341 = v4303.y * v3809;
            float v4342 = v4336 ? 0.0f : v4341;
            float v4344 = v4303.z * v3818;
            bool v4345 = v4303.z == 0.0f;
            float v4346 = v4345 ? 0.0f : v4344;
            float v4348 = mad(asfloat(0x3E59999Au), v4303.x, (asfloat(0x3F372474u) * v4303.y));
            float v4349 = mad(asfloat(0x3D93A92Au), v4303.z, v4348);
            float v4350 = -v4303.x;
            float v4351 = mad(v4292, v4349, v4350);
            float v4352 = -v4292;
            float v4353 = mad(v4352, v4349, saturate(v4339));
            float v4354 = -v4303.y;
            float v4355 = mad(v4294, v4349, v4354);
            float v4356 = -v4294;
            float v4357 = mad(v4356, v4349, saturate(v4342));
            float v4358 = -v4303.z;
            float v4359 = mad(v4296, v4349, v4358);
            float v4360 = -v4296;
            float v4361 = mad(v4360, v4349, saturate(v4346));
            float v4362 = mad(v4353, input.color2.z, v4351);
            float v4363 = mad(v4357, input.color2.z, v4355);
            float v4364 = mad(v4361, input.color2.z, v4359);
            v4366 = v4362;
            v4367 = v4363;
            v4368 = v4364;
        }
        else
        {
            float4 v4310 = c128[21u];
            bool v4312 = v4310.y == 1.0f;

            float v4328;
            float v4329;
            float v4330;
            if (v4312)
            {
                float v4321 = v4292 * v4303.x;
                float v4323 = v4294 * v4303.y;
                float v4325 = v4296 * v4303.z;
                v4328 = saturate(v4321);
                v4329 = saturate(v4325);
                v4330 = saturate(v4323);
            }
            else
            {
                float v4315 = mad(asfloat(0x3E59999Au), v4303.x, (asfloat(0x3F372474u) * v4303.y));
                float v4316 = mad(asfloat(0x3D93A92Au), v4303.z, v4315);
                v4328 = (v4292 * v4316);
                v4329 = (v4296 * v4316);
                v4330 = (v4294 * v4316);
            }
            float v4331 = v4328 - v4303.x;
            float v4332 = v4330 - v4303.y;
            float v4333 = v4329 - v4303.z;
            v4366 = v4331;
            v4367 = v4332;
            v4368 = v4333;
        }
        bool v4371 = abs(v4297.x) > 0.0f;
        float4 v4372 = c128[19u];
        float v4374 = asfloat(v4285);
        float v4375 = mad(v4366, v4374, v4303.x);
        float v4376 = mad(v4367, v4374, v4303.y);
        float v4377 = mad(v4368, v4374, v4303.z);
        bool v4378 = v4269.y == 1.0f;
        float v4379 = v4372.y * v3788.x;
        float v4380 = v4372.y * v3788.y;
        float v4381 = v4372.y * v3788.z;

        float v4403;
        float v4404;
        float v4405;
        if (v4378)
        {
            float v4393 = v4371 ? v4375 : v4303.x;
            float v4396 = v4371 ? v4376 : v4303.y;
            float v4399 = v4371 ? v4377 : v4303.z;
            v4403 = (saturate((v4381 * v4399)));
            v4404 = (saturate((v4380 * v4396)));
            v4405 = (saturate((v4379 * v4393)));
        }
        else
        {
            float v4383 = v4371 ? v4376 : v4303.y;
            float v4385 = v4371 ? v4375 : v4303.x;
            float v4386 = mad(asfloat(0x3E59999Au), v4385, (asfloat(0x3F372474u) * v4383));
            float v4387 = v4371 ? v4377 : v4303.z;
            float v4388 = mad(asfloat(0x3D93A92Au), v4387, v4386);
            v4403 = (v4381 * v4388);
            v4404 = (v4380 * v4388);
            v4405 = (v4379 * v4388);
        }
        uint v4408 = asuint(saturate(v4289));
        bool v4410 = abs(v4267.y) > 0.0f;
        uint v4411 = v4410 ? v4408 : v4263.y;
        uint4 v4412 = asuint(c128[30u]);
        float v4414 = saturate(v3868);
        float v4416 = v4371 ? v4375 : v4303.x;
        float v4417 = v4405 - v4416;
        float v4418 = v4371 ? v4376 : v4303.y;
        float v4419 = v4404 - v4418;
        float v4420 = v4371 ? v4377 : v4303.z;
        float v4421 = v4403 - v4420;
        float v4422 = v4414 + saturate(v3864);
        float v4423 = asfloat(v4411);
        float v4424 = mad(v4417, v4423, v4416);
        float v4425 = mad(v4419, v4423, v4418);
        float v4426 = mad(v4421, v4423, v4420);
        bool v4427 = 0.0f < v4422;
        float v4428 = v4375 - v4424;
        float v4429 = v4376 - v4425;
        float v4430 = v4377 - v4426;
        float v4431 = mad(v4428, input.color0.w, v4424);
        float v4432 = mad(v4429, input.color0.w, v4425);
        float v4433 = mad(v4430, input.color0.w, v4426);

        float v4493;
        float v4494;
        float v4495;
        float v4496;
        float v4497;
        uint v4498;
        float v4499;
        float v4500;
        if (v4427)
        {
            float4 v4436 = c128[32u];
            float v4438 = round(v4436.y);
            uint v4439 = biases >> 2u;
            float3 v4441 = originData.Load<float3>((v4439 & 12u));
            float4 v4447 = c129[3u];
            float v4449 = v4441.x * v4441.x;
            float v4452 = mad(v4441.y, v4441.y, v4449);
            float v4453 = mad(v4441.z, v4441.z, v4452);
            float v4454 = sqrt(v4453);
            float v4455 = (v3838.z * v4255) * v4454;
            float v4456 = (v3838.w * v4254) * v4454;
            float4 v4457 = v3876.Sample(v210, float3(v4455, v4456, v4438));
            float4 v4461 = c129[1u];
            float4 v4463 = c129[2u];
            float v4466 = -0.5f + v4457.z;
            float v4467 = mad(v4457.x, 2.0f, -1.0f);
            float v4468 = mad(v4457.y, 2.0f, -1.0f);
            float v4469 = mad(v4466, v3849, 0.5f);
            float v4470 = max(1.0f, v4414);
            float v4471 = saturate(v4469);
            float v4472 = mad(v4469, 2.0f, -1.0f);
            float v4474 = mad(v4469, -2.0f, 1.0f);
            float v4476 = v4470 * v3849;
            float v4477 = mad(v4471, 2.0f, -1.0f);
            float v4478 = mad(v4471, -2.0f, 1.0f);
            float v4479 = mad(v4463.x, saturate(v4474), v4259.y);
            float v4480 = 0.5f * saturate(v4472);
            float v4482 = mad(v4477, v4461.w, 1.0f);
            float v4485 = mad(v4478, v4447.x, asfloat(v4412.y));
            float v4487 = mad(v4480, v4463.y, v4479);
            v4493 = saturate(v4487);
            v4494 = (v4482 * v4433);
            v4495 = (v4482 * v4432);
            v4496 = (v4482 * v4431);
            v4497 = v4469;
            v4498 = asuint(v4485);
            v4499 = (v4476 * v4468);
            v4500 = (v4476 * v4467);
        }
        else
        {
            v4493 = v4259.y;
            v4494 = v4433;
            v4495 = v4432;
            v4496 = v4431;
            v4497 = 0.0f;
            v4498 = v4412.y;
            v4499 = 0.0f;
            v4500 = 0.0f;
        }
        float4 v4501 = c128[6u];
        float4 v4502 = c128[26u];
        float v4505 = -v4499;
        float v4506 = mad(v4505, v4499, 1.0f);
        float v4507 = -v4500;
        float v4508 = mad(v4507, v4500, v4506);
        float v4509 = max(asfloat(0x38D1B717u), v4508);
        float v4510 = sqrt(v4509);
        uint v29 = material.Load(min(materialBase + 40u, materialLimit) + materialBias);
        Texture2D<float4> v4514 = ResourceDescriptorHeap[(min((v29 & 134217727u), 606782u))];
        float4 v4515 = v4514.Sample(v210, float2(v4255, v4254));
        float v4518 = -1.0f + v4510;
        float v4519 = mad(v4515.y, 2.0f, -1.0f);
        float v4520 = mad(v4515.x, 2.0f, -1.0f);
        float v4521 = v4501.y * v4519;
        float v4522 = v4501.y * v4520;
        float v4523 = -v4521;
        float v4524 = mad(v4523, v4521, 1.0f);
        float v4525 = mad(v4499, v4414, v4521);
        float v4526 = -v4522;
        float v4527 = mad(v4526, v4522, v4524);
        float v4528 = mad(v4500, v4414, v4522);
        float v4530 = mad(v4518, v4414, 1.0f);
        float v4531 = max(asfloat(0x38D1B717u), v4527);
        float v4532 = mad(v4528, v4528, (v4525 * v4525));
        float v4533 = sqrt(v4531);
        float v4534 = v4530 * v4533;
        float v4535 = mad(v4534, v4534, v4532);
        float v4536 = max(v4535, asfloat(0x00800000u));
        float v4537 = rsqrt(v4536);
        float v4538 = v4537 * v4525;
        float v4539 = v4537 * v4528;
        float v4540 = v3404 ? v3654 : v3669;
        float v4542 = v4534 * v4537;
        float v4543 = v3404 ? v3662 : v3674;
        float v4545 = v3404 ? v3657 : v3673;
        float v4547 = v3404 ? v3664 : v3494;
        float v4548 = mad(v4539, v4547, (v4538 * v4540));
        float v4549 = v3404 ? v3665 : v3670;
        float v4550 = mad(v4539, v4549, (v4538 * v4543));
        float v4551 = v3404 ? v3663 : v3675;
        float v4552 = mad(v4539, v4551, (v4538 * v4545));
        float v4554 = mad(v4542, v3608, v4548);
        float v4555 = mad(v4542, v3614, v4550);
        float v4556 = mad(v4542, v3606, v4552);
        float v4557 = -v4493;
        float v4558 = mad(v4493, (v4502.y + 1.0f), v4557);
        float v4559 = -v3858;
        float v4561 = -v3855;
        float v4562 = mad(v4561, v4555, (v4559 * v4554));
        float v4563 = -v3861;
        float v4564 = mad(v4563, v4556, v4562);
        float v4565 = 1.0f - v4564;
        float v4566 = saturate(v4565);
        float v4567 = v4566 * v4566;
        float v4568 = v4567 * v4567;
        float v4571 = mad((v4568 * v4568), (v4567 * v4558), v4493);

        float v4590;
        if (v4427)
        {
            float v4574 = v4259.z + v4259.z;
            bool v4575 = 0.5f > v4259.z;
            float v4576 = 1.0f - v4259.z;
            float v4577 = 1.0f - v4497;
            float v4578 = -v4574;
            float v4579 = mad(v4578, v4497, 1.0f);
            float v4580 = -v4259.z;
            float v4581 = mad(v4574, v4497, v4580);
            float v4582 = mad(v4576, -2.0f, -0.0f);
            float v4583 = mad(v4582, v4577, v4579);
            float v4584 = v4575 ? 0.0f : 1.0f;
            float v4585 = mad(v4583, v4584, v4581);
            float4 v4586 = c129[3u];
            float v4588 = mad(v4586.y, v4585, v4259.z);
            v4590 = v4588;
        }
        else
        {
            v4590 = v4259.z;
        }
        float4 v4591 = c128[31u];
        float4 v4592 = c128[11u];
        float4 v4593 = c128[10u];
        float v4599 = mad(v4496, v3849, v4239);
        float v4600 = mad(v4495, v3849, v4241);
        float v4601 = mad(v4494, v3849, v4240);
        float v4602 = mad(v4555, v3849, v4248);
        float v4603 = mad(v4593.y, (asfloat(0xBEFCFCFDu) + v4590), (asfloat(0x3EFCFCFDu) + v4592.y));
        float v4604 = mad(v4554, v3849, v4249);
        float v4605 = mad(v4556, v3849, v4247);
        float v4606 = mad(v4571, v3849, v4242);
        float v4607 = mad(v4259.w, v3849, v4244);
        float v4608 = mad(v4603, v3849, v4246);
        float v4610 = mad(asfloat(v4498), v3849, v4245);
        float v4611 = mad(v4591.y, v3849, v4243);
        v4613 = v4599;
        v4614 = v4601;
        v4615 = v4600;
        v4616 = v4606;
        v4617 = v4611;
        v4618 = v4607;
        v4619 = v4610;
        v4620 = v4608;
        v4621 = v4605;
        v4622 = v4602;
        v4623 = v4604;
    }
    else
    {
        v4613 = v4239;
        v4614 = v4240;
        v4615 = v4241;
        v4616 = v4242;
        v4617 = v4243;
        v4618 = v4244;
        v4619 = v4245;
        v4620 = v4246;
        v4621 = v4247;
        v4622 = v4248;
        v4623 = v4249;
    }
    bool v4624 = 0.0f < v3826;
    bool v4625 = v4624 && v3862;

    float v4986;
    float v4987;
    float v4988;
    float v4989;
    float v4990;
    float v4991;
    float v4992;
    float v4993;
    float v4994;
    float v4995;
    float v4996;
    if (v4625)
    {
        float v4628 = v3405 ? v3758 : v3760;
        float v4629 = v3405 ? v3757 : v3759;
        Texture2D<float4> v4632 = ResourceDescriptorHeap[(min(v3423, 606782u))];
        float4 v4633 = v4632.Sample(v206, float2(v4629, v4628));
        uint4 v4637 = asuint(c128[20u]);
        uint4 v4639 = asuint(c128[23u]);
        float4 v4641 = c128[25u];
        float4 v4643 = c128[18u];
        bool v4645 = v4641.z == 0.0f;

        uint v4659;
        if (v4645)
        {
            v4659 = v4639.z;
        }
        else
        {
            bool v4647 = v4643.z == 0.0f;
            bool v4649 = asfloat(v4637.z) > 0.0f;
            float v4650 = 1.0f - v4633.w;
            bool v4651 = v4649 && v4647;
            float v4652 = v4651 ? v4650 : v4633.w;
            float v4654 = v4652 * asfloat(v4639.z);
            v4659 = asuint(saturate(v4654));
        }
        float4 v4660 = c128[22u];
        float v4663 = v4633.w * asfloat(v4637.z);
        float v4664 = v4660.z * v3800;
        bool v4665 = v4660.z == 0.0f;
        float v4666 = v4665 ? 0.0f : v4664;
        float v4667 = v4660.z * v3809;
        float v4668 = v4665 ? 0.0f : v4667;
        float v4669 = v4660.z * v3818;
        float v4670 = v4665 ? 0.0f : v4669;
        float4 v4671 = c128[24u];
        uint v97 = material.Load(min(materialBase + 36u, materialLimit) + materialBias);
        Texture2D<float4> v4676 = ResourceDescriptorHeap[(min((v97 & 134217727u), 606782u))];
        float4 v4677 = v4676.Sample(v210, float2(v4629, v4628));
        bool v4682 = abs(v4671.y) > 0.0f;

        float v4740;
        float v4741;
        float v4742;
        if (v4682)
        {
            bool v4710 = v4677.y == 0.0f;
            float v4711 = v4677.x * v3800;
            bool v4712 = v4677.x == 0.0f;
            float v4713 = v4712 ? 0.0f : v4711;
            float v4715 = v4677.y * v3809;
            float v4716 = v4710 ? 0.0f : v4715;
            float v4718 = v4677.z * v3818;
            bool v4719 = v4677.z == 0.0f;
            float v4720 = v4719 ? 0.0f : v4718;
            float v4722 = mad(asfloat(0x3E59999Au), v4677.x, (asfloat(0x3F372474u) * v4677.y));
            float v4723 = mad(asfloat(0x3D93A92Au), v4677.z, v4722);
            float v4724 = -v4677.x;
            float v4725 = mad(v4666, v4723, v4724);
            float v4726 = -v4666;
            float v4727 = mad(v4726, v4723, saturate(v4713));
            float v4728 = -v4677.y;
            float v4729 = mad(v4668, v4723, v4728);
            float v4730 = -v4668;
            float v4731 = mad(v4730, v4723, saturate(v4716));
            float v4732 = -v4677.z;
            float v4733 = mad(v4670, v4723, v4732);
            float v4734 = -v4670;
            float v4735 = mad(v4734, v4723, saturate(v4720));
            float v4736 = mad(v4727, input.color2.z, v4725);
            float v4737 = mad(v4731, input.color2.z, v4729);
            float v4738 = mad(v4735, input.color2.z, v4733);
            v4740 = v4736;
            v4741 = v4737;
            v4742 = v4738;
        }
        else
        {
            float4 v4684 = c128[21u];
            bool v4686 = v4684.z == 1.0f;

            float v4702;
            float v4703;
            float v4704;
            if (v4686)
            {
                float v4695 = v4666 * v4677.x;
                float v4697 = v4668 * v4677.y;
                float v4699 = v4670 * v4677.z;
                v4702 = saturate(v4695);
                v4703 = saturate(v4699);
                v4704 = saturate(v4697);
            }
            else
            {
                float v4689 = mad(asfloat(0x3E59999Au), v4677.x, (asfloat(0x3F372474u) * v4677.y));
                float v4690 = mad(asfloat(0x3D93A92Au), v4677.z, v4689);
                v4702 = (v4666 * v4690);
                v4703 = (v4670 * v4690);
                v4704 = (v4668 * v4690);
            }
            float v4705 = v4702 - v4677.x;
            float v4706 = v4704 - v4677.y;
            float v4707 = v4703 - v4677.z;
            v4740 = v4705;
            v4741 = v4706;
            v4742 = v4707;
        }
        bool v4745 = abs(v4671.x) > 0.0f;
        float4 v4746 = c128[19u];
        float v4748 = asfloat(v4659);
        float v4749 = mad(v4740, v4748, v4677.x);
        float v4750 = mad(v4741, v4748, v4677.y);
        float v4751 = mad(v4742, v4748, v4677.z);
        bool v4752 = v4643.z == 1.0f;
        float v4753 = v4746.z * v3788.x;
        float v4754 = v4746.z * v3788.y;
        float v4755 = v4746.z * v3788.z;

        float v4777;
        float v4778;
        float v4779;
        if (v4752)
        {
            float v4767 = v4745 ? v4749 : v4677.x;
            float v4770 = v4745 ? v4750 : v4677.y;
            float v4773 = v4745 ? v4751 : v4677.z;
            v4777 = (saturate((v4755 * v4773)));
            v4778 = (saturate((v4754 * v4770)));
            v4779 = (saturate((v4753 * v4767)));
        }
        else
        {
            float v4757 = v4745 ? v4750 : v4677.y;
            float v4759 = v4745 ? v4749 : v4677.x;
            float v4760 = mad(asfloat(0x3E59999Au), v4759, (asfloat(0x3F372474u) * v4757));
            float v4761 = v4745 ? v4751 : v4677.z;
            float v4762 = mad(asfloat(0x3D93A92Au), v4761, v4760);
            v4777 = (v4755 * v4762);
            v4778 = (v4754 * v4762);
            v4779 = (v4753 * v4762);
        }
        bool v4782 = abs(v4641.y) > 0.0f;
        uint v4784 = asuint(saturate(v4663));
        uint v4785 = v4782 ? v4784 : v4637.z;
        uint4 v4786 = asuint(c128[30u]);
        float v4788 = saturate(v3869);
        float v4790 = v4745 ? v4749 : v4677.x;
        float v4791 = v4779 - v4790;
        float v4792 = v4745 ? v4750 : v4677.y;
        float v4793 = v4778 - v4792;
        float v4794 = v4745 ? v4751 : v4677.z;
        float v4795 = v4777 - v4794;
        float v4796 = v4788 + saturate(v3865);
        float v4797 = asfloat(v4785);
        float v4798 = mad(v4791, v4797, v4790);
        float v4799 = mad(v4793, v4797, v4792);
        float v4800 = mad(v4795, v4797, v4794);
        bool v4801 = 0.0f < v4796;
        float v4802 = v4749 - v4798;
        float v4803 = v4750 - v4799;
        float v4804 = v4751 - v4800;
        float v4805 = mad(v4802, input.color0.w, v4798);
        float v4806 = mad(v4803, input.color0.w, v4799);
        float v4807 = mad(v4804, input.color0.w, v4800);

        float v4866;
        float v4867;
        float v4868;
        float v4869;
        float v4870;
        uint v4871;
        float v4872;
        float v4873;
        if (v4801)
        {
            float4 v4810 = c128[32u];
            float v4812 = round(v4810.z);
            uint v4813 = biases >> 2u;
            float3 v4815 = originData.Load<float3>((v4813 & 12u));
            float4 v4821 = c129[3u];
            float v4824 = v4815.x * v4815.x;
            float v4827 = mad(v4815.y, v4815.y, v4824);
            float v4828 = mad(v4815.z, v4815.z, v4827);
            float v4829 = sqrt(v4828);
            float v4830 = (v3841.z * v4629) * v4829;
            float v4831 = (v3841.w * v4628) * v4829;
            float4 v4832 = v3876.Sample(v210, float3(v4830, v4831, v4812));
            float4 v4836 = c129[4u];
            float v4839 = -0.5f + v4832.z;
            float v4840 = mad(v4832.x, 2.0f, -1.0f);
            float v4841 = mad(v4832.y, 2.0f, -1.0f);
            float v4842 = mad(v4839, v3826, 0.5f);
            float v4843 = max(1.0f, v4788);
            float v4844 = saturate(v4842);
            float v4845 = mad(v4842, 2.0f, -1.0f);
            float v4847 = mad(v4842, -2.0f, 1.0f);
            float v4849 = v4843 * v3826;
            float v4850 = mad(v4844, 2.0f, -1.0f);
            float v4851 = mad(v4844, -2.0f, 1.0f);
            float v4852 = mad(v4821.w, saturate(v4847), v4633.y);
            float v4853 = 0.5f * saturate(v4845);
            float v4855 = mad(v4850, v4821.z, 1.0f);
            float v4858 = mad(v4851, v4836.w, asfloat(v4786.z));
            float v4860 = mad(v4853, v4836.x, v4852);
            v4866 = saturate(v4860);
            v4867 = (v4855 * v4807);
            v4868 = (v4855 * v4806);
            v4869 = (v4855 * v4805);
            v4870 = v4842;
            v4871 = asuint(v4858);
            v4872 = (v4849 * v4841);
            v4873 = (v4849 * v4840);
        }
        else
        {
            v4866 = v4633.y;
            v4867 = v4807;
            v4868 = v4806;
            v4869 = v4805;
            v4870 = 0.0f;
            v4871 = v4786.z;
            v4872 = 0.0f;
            v4873 = 0.0f;
        }
        float4 v4874 = c128[6u];
        float4 v4875 = c128[26u];
        float v4878 = -v4872;
        float v4879 = mad(v4878, v4872, 1.0f);
        float v4880 = -v4873;
        float v4881 = mad(v4880, v4873, v4879);
        float v4882 = max(asfloat(0x38D1B717u), v4881);
        float v4883 = sqrt(v4882);
        uint v44 = material.Load(min(materialBase + 44u, materialLimit) + materialBias);
        Texture2D<float4> v4887 = ResourceDescriptorHeap[(min((v44 & 134217727u), 606782u))];
        float4 v4888 = v4887.Sample(v210, float2(v4629, v4628));
        float v4891 = -1.0f + v4883;
        float v4892 = mad(v4888.y, 2.0f, -1.0f);
        float v4893 = mad(v4888.x, 2.0f, -1.0f);
        float v4894 = v4874.z * v4892;
        float v4895 = v4874.z * v4893;
        float v4896 = -v4894;
        float v4897 = mad(v4896, v4894, 1.0f);
        float v4898 = mad(v4872, v4788, v4894);
        float v4899 = -v4895;
        float v4900 = mad(v4899, v4895, v4897);
        float v4901 = mad(v4873, v4788, v4895);
        float v4903 = mad(v4891, v4788, 1.0f);
        float v4904 = max(asfloat(0x38D1B717u), v4900);
        float v4905 = mad(v4901, v4901, (v4898 * v4898));
        float v4906 = sqrt(v4904);
        float v4907 = v4903 * v4906;
        float v4908 = mad(v4907, v4907, v4905);
        float v4909 = max(v4908, asfloat(0x00800000u));
        float v4910 = rsqrt(v4909);
        float v4911 = v4910 * v4898;
        float v4912 = v4910 * v4901;
        float v4913 = v3405 ? v3654 : v3669;
        float v4915 = v4907 * v4910;
        float v4916 = v3405 ? v3662 : v3674;
        float v4918 = v3405 ? v3657 : v3673;
        float v4920 = v3405 ? v3664 : v3494;
        float v4921 = mad(v4912, v4920, (v4911 * v4913));
        float v4922 = v3405 ? v3665 : v3670;
        float v4923 = mad(v4912, v4922, (v4911 * v4916));
        float v4924 = v3405 ? v3663 : v3675;
        float v4925 = mad(v4912, v4924, (v4911 * v4918));
        float v4927 = mad(v4915, v3608, v4921);
        float v4928 = mad(v4915, v3614, v4923);
        float v4929 = mad(v4915, v3606, v4925);
        float v4930 = -v4866;
        float v4931 = mad(v4866, (v4875.z + 1.0f), v4930);
        float v4932 = -v3858;
        float v4934 = -v3855;
        float v4935 = mad(v4934, v4928, (v4932 * v4927));
        float v4936 = -v3861;
        float v4937 = mad(v4936, v4929, v4935);
        float v4938 = 1.0f - v4937;
        float v4939 = saturate(v4938);
        float v4940 = v4939 * v4939;
        float v4941 = v4940 * v4940;
        float v4944 = mad((v4941 * v4941), (v4940 * v4931), v4866);

        float v4963;
        if (v4801)
        {
            float v4947 = v4633.z + v4633.z;
            bool v4948 = 0.5f > v4633.z;
            float v4949 = 1.0f - v4633.z;
            float v4950 = 1.0f - v4870;
            float v4951 = -v4947;
            float v4952 = mad(v4951, v4870, 1.0f);
            float v4953 = -v4633.z;
            float v4954 = mad(v4947, v4870, v4953);
            float v4955 = mad(v4949, -2.0f, -0.0f);
            float v4956 = mad(v4955, v4950, v4952);
            float v4957 = v4948 ? 0.0f : 1.0f;
            float v4958 = mad(v4956, v4957, v4954);
            float4 v4959 = c129[5u];
            float v4961 = mad(v4959.x, v4958, v4633.z);
            v4963 = v4961;
        }
        else
        {
            v4963 = v4633.z;
        }
        float4 v4964 = c128[31u];
        float4 v4965 = c128[11u];
        float4 v4966 = c128[10u];
        float v4972 = mad(v4869, v3826, v4613);
        float v4973 = mad(v4868, v3826, v4615);
        float v4974 = mad(v4867, v3826, v4614);
        float v4975 = mad(v4928, v3826, v4622);
        float v4976 = mad(v4966.z, (asfloat(0xBEFCFCFDu) + v4963), (asfloat(0x3EFCFCFDu) + v4965.z));
        float v4977 = mad(v4927, v3826, v4623);
        float v4978 = mad(v4929, v3826, v4621);
        float v4979 = mad(v4944, v3826, v4616);
        float v4980 = mad(v4633.w, v3826, v4618);
        float v4981 = mad(v4976, v3826, v4620);
        float v4983 = mad(asfloat(v4871), v3826, v4619);
        float v4984 = mad(v4964.z, v3826, v4617);
        v4986 = v4972;
        v4987 = v4974;
        v4988 = v4973;
        v4989 = v4979;
        v4990 = v4984;
        v4991 = v4980;
        v4992 = v4983;
        v4993 = v4981;
        v4994 = v4978;
        v4995 = v4975;
        v4996 = v4977;
    }
    else
    {
        v4986 = v4613;
        v4987 = v4614;
        v4988 = v4615;
        v4989 = v4616;
        v4990 = v4617;
        v4991 = v4618;
        v4992 = v4619;
        v4993 = v4620;
        v4994 = v4621;
        v4995 = v4622;
        v4996 = v4623;
    }
    bool v4997 = 0.0f < v3850;
    bool v4998 = v4997 && v3862;

    float v5359;
    float v5360;
    float v5361;
    float v5362;
    float v5363;
    float v5364;
    float v5365;
    float v5366;
    float v5367;
    float v5368;
    float v5369;
    if (v4998)
    {
        float v5001 = v3406 ? v3758 : v3760;
        float v5002 = v3406 ? v3757 : v3759;
        float4 v5003 = c128[25u];
        Texture2D<float4> v5007 = ResourceDescriptorHeap[(min(v3433, 606782u))];
        float4 v5008 = v5007.Sample(v206, float2(v5002, v5001));
        uint4 v5012 = asuint(c128[20u]);
        uint4 v5014 = asuint(c128[23u]);
        float4 v5016 = c128[18u];
        bool v5018 = v5003.z == 0.0f;

        uint v5032;
        if (v5018)
        {
            v5032 = v5014.w;
        }
        else
        {
            bool v5020 = v5016.w == 0.0f;
            bool v5022 = asfloat(v5012.w) > 0.0f;
            float v5023 = 1.0f - v5008.w;
            bool v5024 = v5022 && v5020;
            float v5025 = v5024 ? v5023 : v5008.w;
            float v5027 = v5025 * asfloat(v5014.w);
            v5032 = asuint(saturate(v5027));
        }
        float4 v5033 = c128[22u];
        float4 v5034 = c128[24u];
        float v5038 = v5008.w * asfloat(v5012.w);
        bool v5040 = abs(v5034.y) > 0.0f;
        float v5041 = v5033.w * v3800;
        bool v5042 = v5033.w == 0.0f;
        float v5043 = v5042 ? 0.0f : v5041;
        float v5044 = v5033.w * v3809;
        float v5045 = v5042 ? 0.0f : v5044;
        float v5046 = v5033.w * v3818;
        float v5047 = v5042 ? 0.0f : v5046;
        uint v64 = material.Load(min(materialBase + 52u, materialLimit) + materialBias);
        Texture2D<float4> v5051 = ResourceDescriptorHeap[(min((v64 & 134217727u), 606782u))];
        float4 v5052 = v5051.Sample(v210, float2(v5002, v5001));

        float v5113;
        float v5114;
        float v5115;
        if (v5040)
        {
            bool v5083 = v5052.y == 0.0f;
            float v5084 = v5052.x * v3800;
            bool v5085 = v5052.x == 0.0f;
            float v5086 = v5085 ? 0.0f : v5084;
            float v5088 = v5052.y * v3809;
            float v5089 = v5083 ? 0.0f : v5088;
            float v5091 = v5052.z * v3818;
            bool v5092 = v5052.z == 0.0f;
            float v5093 = v5092 ? 0.0f : v5091;
            float v5095 = mad(asfloat(0x3E59999Au), v5052.x, (asfloat(0x3F372474u) * v5052.y));
            float v5096 = mad(asfloat(0x3D93A92Au), v5052.z, v5095);
            float v5097 = -v5052.x;
            float v5098 = mad(v5043, v5096, v5097);
            float v5099 = -v5043;
            float v5100 = mad(v5099, v5096, saturate(v5086));
            float v5101 = -v5052.y;
            float v5102 = mad(v5045, v5096, v5101);
            float v5103 = -v5045;
            float v5104 = mad(v5103, v5096, saturate(v5089));
            float v5105 = -v5052.z;
            float v5106 = mad(v5047, v5096, v5105);
            float v5107 = -v5047;
            float v5108 = mad(v5107, v5096, saturate(v5093));
            float v5109 = mad(v5100, input.color2.z, v5098);
            float v5110 = mad(v5104, input.color2.z, v5102);
            float v5111 = mad(v5108, input.color2.z, v5106);
            v5113 = v5109;
            v5114 = v5110;
            v5115 = v5111;
        }
        else
        {
            float4 v5057 = c128[21u];
            bool v5059 = v5057.w == 1.0f;

            float v5075;
            float v5076;
            float v5077;
            if (v5059)
            {
                float v5068 = v5043 * v5052.x;
                float v5070 = v5045 * v5052.y;
                float v5072 = v5047 * v5052.z;
                v5075 = saturate(v5068);
                v5076 = saturate(v5070);
                v5077 = saturate(v5072);
            }
            else
            {
                float v5062 = mad(asfloat(0x3E59999Au), v5052.x, (asfloat(0x3F372474u) * v5052.y));
                float v5063 = mad(asfloat(0x3D93A92Au), v5052.z, v5062);
                v5075 = (v5043 * v5063);
                v5076 = (v5045 * v5063);
                v5077 = (v5047 * v5063);
            }
            float v5078 = v5075 - v5052.x;
            float v5079 = v5076 - v5052.y;
            float v5080 = v5077 - v5052.z;
            v5113 = v5078;
            v5114 = v5079;
            v5115 = v5080;
        }
        bool v5118 = abs(v5034.x) > 0.0f;
        float4 v5119 = c128[19u];
        float v5121 = asfloat(v5032);
        float v5122 = mad(v5114, v5121, v5052.y);
        float v5123 = mad(v5113, v5121, v5052.x);
        float v5124 = mad(v5115, v5121, v5052.z);
        bool v5125 = v5016.w == 1.0f;
        float v5126 = v5119.w * v3788.z;
        float v5127 = v5119.w * v3788.x;
        float v5128 = v5119.w * v3788.y;

        float v5150;
        float v5151;
        float v5152;
        if (v5125)
        {
            float v5140 = v5118 ? v5123 : v5052.x;
            float v5143 = v5118 ? v5122 : v5052.y;
            float v5146 = v5118 ? v5124 : v5052.z;
            v5150 = (saturate((v5126 * v5146)));
            v5151 = (saturate((v5128 * v5143)));
            v5152 = (saturate((v5127 * v5140)));
        }
        else
        {
            float v5130 = v5118 ? v5122 : v5052.y;
            float v5132 = v5118 ? v5123 : v5052.x;
            float v5133 = mad(asfloat(0x3E59999Au), v5132, (asfloat(0x3F372474u) * v5130));
            float v5134 = v5118 ? v5124 : v5052.z;
            float v5135 = mad(asfloat(0x3D93A92Au), v5134, v5133);
            v5150 = (v5126 * v5135);
            v5151 = (v5128 * v5135);
            v5152 = (v5127 * v5135);
        }
        bool v5155 = abs(v5003.y) > 0.0f;
        uint v5157 = asuint(saturate(v5038));
        uint v5158 = v5155 ? v5157 : v5012.w;
        uint4 v5159 = asuint(c128[30u]);
        float v5161 = saturate(v3870);
        float v5163 = v5118 ? v5124 : v5052.z;
        float v5164 = v5150 - v5163;
        float v5165 = v5118 ? v5123 : v5052.x;
        float v5166 = v5152 - v5165;
        float v5167 = v5118 ? v5122 : v5052.y;
        float v5168 = v5151 - v5167;
        float v5169 = v5161 + saturate(v3866);
        float v5170 = asfloat(v5158);
        float v5171 = mad(v5164, v5170, v5163);
        float v5172 = mad(v5166, v5170, v5165);
        float v5173 = mad(v5168, v5170, v5167);
        bool v5174 = 0.0f < v5169;
        float v5175 = v5124 - v5171;
        float v5176 = v5123 - v5172;
        float v5177 = v5122 - v5173;
        float v5178 = mad(v5175, input.color0.w, v5171);
        float v5179 = mad(v5176, input.color0.w, v5172);
        float v5180 = mad(v5177, input.color0.w, v5173);

        float v5239;
        float v5240;
        float v5241;
        float v5242;
        float v5243;
        uint v5244;
        float v5245;
        float v5246;
        if (v5174)
        {
            float4 v5183 = c128[32u];
            float v5187 = round(v5183.w);
            float v5190 = max(1.0f, v5161);
            float v5191 = v5190 * v3850;
            uint v5192 = biases >> 2u;
            float3 v5194 = originData.Load<float3>((v5192 & 12u));
            float4 v5198 = c129[5u];
            float4 v5202 = c129[6u];
            float v5204 = v5194.x * v5194.x;
            float v5205 = mad(v5194.y, v5194.y, v5204);
            float v5206 = mad(v5194.z, v5194.z, v5205);
            float v5207 = sqrt(v5206);
            float v5208 = (v3844.z * v5002) * v5207;
            float v5209 = (v3844.w * v5001) * v5207;
            float4 v5210 = v3876.Sample(v210, float3(v5208, v5209, v5187));
            float v5214 = -0.5f + v5210.z;
            float v5215 = mad(v5210.x, 2.0f, -1.0f);
            float v5216 = mad(v5210.y, 2.0f, -1.0f);
            float v5217 = mad(v5214, v3850, 0.5f);
            float v5218 = saturate(v5217);
            float v5219 = mad(v5217, 2.0f, -1.0f);
            float v5221 = mad(v5217, -2.0f, 1.0f);
            float v5223 = mad(v5218, 2.0f, -1.0f);
            float v5224 = 0.5f * saturate(v5219);
            float v5225 = mad(v5198.z, saturate(v5221), v5008.y);
            float v5227 = mad(v5218, -2.0f, 1.0f);
            float v5228 = mad(v5223, v5198.y, 1.0f);
            float v5230 = mad(v5224, v5198.w, v5225);
            float v5233 = mad(v5227, v5202.z, asfloat(v5159.w));
            v5239 = (v5228 * v5178);
            v5240 = saturate(v5230);
            v5241 = (v5228 * v5180);
            v5242 = (v5228 * v5179);
            v5243 = v5217;
            v5244 = asuint(v5233);
            v5245 = (v5191 * v5215);
            v5246 = (v5191 * v5216);
        }
        else
        {
            v5239 = v5178;
            v5240 = v5008.y;
            v5241 = v5180;
            v5242 = v5179;
            v5243 = 0.0f;
            v5244 = v5159.w;
            v5245 = 0.0f;
            v5246 = 0.0f;
        }
        float4 v5247 = c128[6u];
        float4 v5248 = c128[26u];
        float v5251 = -v5246;
        float v5252 = mad(v5251, v5246, 1.0f);
        float v5253 = -v5245;
        float v5254 = mad(v5253, v5245, v5252);
        float v5255 = max(asfloat(0x38D1B717u), v5254);
        float v5256 = sqrt(v5255);
        uint v93 = material.Load(min(materialBase + 28u, materialLimit) + materialBias);
        Texture2D<float4> v5260 = ResourceDescriptorHeap[(min((v93 & 134217727u), 606782u))];
        float4 v5261 = v5260.Sample(v210, float2(v5002, v5001));
        float v5264 = -1.0f + v5256;
        float v5265 = mad(v5264, v5161, 1.0f);
        float v5266 = mad(v5261.y, 2.0f, -1.0f);
        float v5267 = mad(v5261.x, 2.0f, -1.0f);
        float v5268 = v5247.w * v5266;
        float v5269 = v5247.w * v5267;
        float v5270 = -v5268;
        float v5271 = mad(v5270, v5268, 1.0f);
        float v5272 = mad(v5246, v5161, v5268);
        float v5273 = -v5269;
        float v5274 = mad(v5273, v5269, v5271);
        float v5275 = mad(v5245, v5161, v5269);
        float v5277 = max(asfloat(0x38D1B717u), v5274);
        float v5278 = mad(v5275, v5275, (v5272 * v5272));
        float v5279 = sqrt(v5277);
        float v5280 = v5265 * v5279;
        float v5281 = mad(v5280, v5280, v5278);
        float v5282 = max(v5281, asfloat(0x00800000u));
        float v5283 = rsqrt(v5282);
        float v5284 = v5283 * v5272;
        float v5285 = v5283 * v5275;
        float v5286 = v3406 ? v3654 : v3669;
        float v5288 = v5280 * v5283;
        float v5289 = v3406 ? v3662 : v3674;
        float v5291 = v3406 ? v3657 : v3673;
        float v5293 = v3406 ? v3664 : v3494;
        float v5294 = mad(v5285, v5293, (v5284 * v5286));
        float v5295 = v3406 ? v3665 : v3670;
        float v5296 = mad(v5285, v5295, (v5284 * v5289));
        float v5297 = v3406 ? v3663 : v3675;
        float v5298 = mad(v5285, v5297, (v5284 * v5291));
        float v5300 = mad(v5288, v3608, v5294);
        float v5301 = mad(v5288, v3614, v5296);
        float v5302 = mad(v5288, v3606, v5298);
        float v5303 = -v5240;
        float v5304 = mad(v5240, (v5248.w + 1.0f), v5303);
        float v5305 = -v3858;
        float v5307 = -v3855;
        float v5308 = mad(v5307, v5301, (v5305 * v5300));
        float v5309 = -v3861;
        float v5310 = mad(v5309, v5302, v5308);
        float v5311 = 1.0f - v5310;
        float v5312 = saturate(v5311);
        float v5313 = v5312 * v5312;
        float v5314 = v5313 * v5313;
        float v5317 = mad((v5314 * v5314), (v5313 * v5304), v5240);

        float v5336;
        if (v5174)
        {
            float v5320 = v5008.z + v5008.z;
            bool v5321 = 0.5f > v5008.z;
            float v5322 = 1.0f - v5008.z;
            float v5323 = 1.0f - v5243;
            float v5324 = -v5320;
            float v5325 = mad(v5324, v5243, 1.0f);
            float v5326 = -v5008.z;
            float v5327 = mad(v5320, v5243, v5326);
            float v5328 = mad(v5322, -2.0f, -0.0f);
            float v5329 = mad(v5328, v5323, v5325);
            float v5330 = v5321 ? 0.0f : 1.0f;
            float v5331 = mad(v5329, v5330, v5327);
            float4 v5332 = c129[6u];
            float v5334 = mad(v5332.w, v5331, v5008.z);
            v5336 = v5334;
        }
        else
        {
            v5336 = v5008.z;
        }
        float4 v5337 = c128[11u];
        float4 v5338 = c128[10u];
        float4 v5339 = c128[31u];
        float v5345 = mad(v5242, v3850, v4986);
        float v5346 = mad(v5241, v3850, v4988);
        float v5347 = mad(v5239, v3850, v4987);
        float v5348 = mad(v5301, v3850, v4995);
        float v5349 = mad(v5338.w, (asfloat(0xBEFCFCFDu) + v5336), (asfloat(0x3EFCFCFDu) + v5337.w));
        float v5350 = mad(v5300, v3850, v4996);
        float v5351 = mad(v5302, v3850, v4994);
        float v5352 = mad(v5317, v3850, v4989);
        float v5353 = mad(v5008.w, v3850, v4991);
        float v5354 = mad(v5349, v3850, v4993);
        float v5356 = mad(asfloat(v5244), v3850, v4992);
        float v5357 = mad(v5339.w, v3850, v4990);
        v5359 = v5345;
        v5360 = v5347;
        v5361 = v5346;
        v5362 = v5352;
        v5363 = v5357;
        v5364 = v5353;
        v5365 = v5356;
        v5366 = v5354;
        v5367 = v5351;
        v5368 = v5348;
        v5369 = v5350;
    }
    else
    {
        v5359 = v4986;
        v5360 = v4987;
        v5361 = v4988;
        v5362 = v4989;
        v5363 = v4990;
        v5364 = v4991;
        v5365 = v4992;
        v5366 = v4993;
        v5367 = v4994;
        v5368 = v4995;
        v5369 = v4996;
    }
    float4 v5371 = c128[8u];
    float4 v5376 = c128[12u];
    float v5381 = 1.0f - v3788.y;
    float v5382 = 1.0f - v3788.x;
    float v5383 = mad(v3852, v3128, v5367);
    float v5384 = 1.0f - v3788.z;
    float v5385 = mad(v3852, v3130, v5369);
    float v5386 = mad(v3852, v3123, v5361);
    float v5387 = mad(v3852, v3127, v5366);
    float v5388 = 1.0f - input.color0.w;
    float v5389 = mad(v3852, v3129, v5368);
    float v5390 = v5364 * v5388;
    float4 v5391 = c128[24u];
    float4 v5394 = c128[25u];
    float4 v5396 = c128[20u];
    float v5403 = mad(v3852, v3124, v5359);
    float v5404 = mad(v3852, v3122, v5360);
    float v5405 = mad(v3852, v3125, v5362);
    float v5406 = mad(v5376.x, v3823, (v5376.y * v3849));
    float v5407 = v173 ? v3669 : v3654;
    float v5409 = v173 ? v3494 : v3664;
    float v5411 = mad(v5376.w, v3850, v5406);
    float v5412 = 1.0f - v3852;
    float v5414 = 1.0f - input.color2.y;
    float v5415 = v173 ? v3674 : v3662;
    float v5416 = mad(v5389, v5415, (v5385 * v5407));
    float v5417 = v173 ? v3670 : v3665;
    float v5418 = mad(v5389, v5417, (v5385 * v5409));
    float v5419 = mad(v5389, v3614, (v5385 * v3608));
    float v5420 = mad(v5376.z, v3826, v5411);
    bool v5421 = v150.y <= 1.0f;
    bool v5422 = v5394.x > 0.0f;
    float v5425 = v173 ? v3675 : v3663;
    float v5426 = mad(v5383, v5425, v5418);
    float v5427 = v173 ? v3673 : v3657;
    float v5428 = mad(v5383, v5427, v5416);
    float v5429 = mad(v5396.x, v3823, (v5396.y * v3849));
    float v5430 = mad(v5383, v3606, v5419);
    float v5431 = v5422 ? v5381 : v3788.y;
    float v5433 = mad(v5371.y, v180, v5371.w);
    float v5434 = mad(v5396.w, v3850, v5429);
    float v5435 = v5422 ? v5382 : v3788.x;
    float v5436 = mad(asfloat(0x3E59999Au), v5435, (asfloat(0x3F372474u) * v5431));
    float v5438 = mad(v5371.x, v179, v5371.z);
    float v5439 = mad(v5396.z, v3826, v5434);
    float v5440 = v5422 ? v5384 : v3788.z;
    float v5441 = mad(asfloat(0x3D93A92Au), v5440, v5436);
    float v5442 = (v5412 * v5414) * v5420;
    float v5444 = (v5391.z * v5390) * (v5391.w + v5441);
    float v5445 = mad(v5444, v5439, v5405);

    float v5451;
    float v5452;
    if (v5421)
    {
        v5451 = v5433;
        v5452 = v5438;
    }
    else
    {
        float v5447 = mad(0.99609375f, v5438, 0.001953125f);
        float v5448 = mad(0.99609375f, v5433, 0.001953125f);
        v5451 = v5448;
        v5452 = v5447;
    }
    bool v5453 = v150.y <= 0.0f;

    uint v5461;
    uint v5462;
    if (v5453)
    {
        v5461 = (min((v74 & 134217727u), 606782u));
        v5462 = 67u;
    }
    else
    {
        v5461 = (min((v74 & 134217727u), 606782u));
        v5462 = 64u;
    }
    Texture2D<float4> v5466 = ResourceDescriptorHeap[v5461];
    SamplerState v5468 = SamplerDescriptorHeap[v5462];
    float4 v5469 = v5466.Sample(v5468, float2(v5452, v5451));
    float v5472 = max(asfloat(0x38D1B717u), v5442);
    uint v5473 = biases & 3u;
    uint v5474 = v5473 << 2u;
    float4 v5476 = frameData.Load<float4>((304u + v5474));
    float2 v5482 = frameData.Load<float2>((320u + v5474));
    float v5485 = mad(v5469.y, 2.0f, -1.0f);
    float v5486 = mad(v5469.x, 2.0f, -1.0f);
    float v5487 = v5485 * v5472;
    float v5488 = v5486 * v5472;
    float v5489 = -v5487;
    float v5490 = mad(v5489, v5487, 1.0f);
    float v5491 = -v5488;
    float v5492 = mad(v5491, v5488, v5490);
    float v5493 = max(asfloat(0x38D1B717u), v5492);
    float v5495 = sqrt(v5493);
    float v5496 = -v5426;
    float v5497 = -(v5487 * v5428);
    float v5498 = mad(v5488, v5496, v5497);
    float v5499 = 1.0f + v5495;
    float v5500 = mad(v5499, v5430, v5498);
    float v5501 = 1.0f / v5499;
    float v5504 = mad((v5500 * v5487), v5501, v5428);
    float v5505 = mad((v5500 * v5488), v5501, v5426);
    float v5506 = v5500 - v5430;
    float v5507 = v5476.w - v5476.z;
    float v5509 = 1.0f / v5507;
    uint v5510 = asuint(v5509);
    float v5511 = mad(v5505, v5505, (v5504 * v5504));
    float v5512 = mad(v5506, v5506, v5511);
    uint v5513 = 2147483647u & v5510;
    bool v5514 = infiniteBits(v5509);
    float v5515 = max(v5512, asfloat(0x00800000u));
    float v5516 = rsqrt(v5515);
    float v5517 = v5516 * v5504;
    float v5518 = v5516 * v5505;
    float v5523 = sqrt(abs(v5482.x));
    float v5524 = input.position.w - v5476.z;
    uint v5525 = v5514 ? v5513 : v5510;
    float v5526 = v5516 * v5506;
    float v5527 = mad(v5518, v5417, (v5517 * v5415));
    float v5528 = mad(v5518, v5409, (v5517 * v5407));
    float v5529 = mad(v5518, v5425, (v5517 * v5427));
    bool v5530 = v5482.x > 0.0f;
    float v5531 = asfloat(v5525);
    float v5532 = v5531 * v5524;
    bool v5533 = v5524 == 0.0f;
    float v5534 = v5533 ? 0.0f : v5532;
    float v5535 = mad(v5526, v3606, v5529);
    float v5536 = mad(v5526, v3608, v5528);
    float v5537 = mad(v5526, v3614, v5527);
    float v5538 = 1.0f - v5523;

    float v5543;
    if (v5530)
    {
        float v5541 = 1.0f / v5538;
        v5543 = v5541;
    }
    else
    {
        v5543 = v5538;
    }
    float4 v5544 = c128[5u];
    float v5549 = mad(v5544.w, asfloat(0x3D23D70Au), asfloat(0x3D23D70Au));
    float v5550 = mad(v5544.z, asfloat(0x3D23D70Au), asfloat(0x3D23D70Au));
    float v5551 = mad(v5544.y, asfloat(0x3D23D70Au), asfloat(0x3D23D70Au));
    float v5552 = mad(v5544.x, asfloat(0x3D23D70Au), asfloat(0x3D23D70Au));
    uint v5554 = asuint(v3826);
    uint v5556 = asuint(v3850);
    float v5557 = saturate(v5549);
    float v5558 = saturate(v5550);
    float v5559 = saturate(v5551);
    float v5560 = saturate(v5552);
    float v5561 = saturate(v5534);
    float v5562 = v5482.y - v5561;
    float v5563 = v5562 * v5543;
    bool v5564 = v5482.y > v5561;
    float v5566 = v5482.y * v5561;
    float v5567 = 1.0f / (v5563 + v5561);
    float v5568 = v5566 * v5567;
    bool v5569 = v5566 == 0.0f;
    float v5570 = v5569 ? 0.0f : v5568;
    float v5572 = -1.0f + v5561;
    float v5573 = (asfloat(0x3F800008u) - v5561) - v5563;
    float v5574 = 1.0f - v5482.y;
    float v5575 = 1.0f / v5573;
    float v5577 = mad((v5574 * v5572), v5575, 1.0f);
    float v5578 = v5564 ? v5570 : v5577;
    uint v5579 = QuadReadAcrossX(asuint(v3849));
    uint v5580 = QuadReadAcrossX(asuint(v3823));
    float v5581 = -v3858;
    float v5584 = asfloat(v5579) + v3849;
    uint v5586 = QuadReadAcrossX(v5554);
    float v5588 = asfloat(v5580) + v3823;
    float v5590 = -v3855;
    float v5591 = mad(v5590, v3614, (v5581 * v3608));
    uint v5592 = QuadReadAcrossY(asuint(v5584));
    uint v5593 = QuadReadAcrossX(v5556);
    float v5595 = asfloat(v5586) + v3826;
    uint v5597 = QuadReadAcrossY(asuint(v5588));
    uint v5601 = QuadReadAcrossY(asuint(v5595));
    float v5605 = asfloat(v5593) + v3850;
    float v5607 = 0.25f * (asfloat(v5592) + v5584);
    float v5608 = mad(v5560, v3823, (v5559 * v3849));
    float v5609 = 0.25f * (asfloat(v5597) + v5588);
    uint v5610 = QuadReadAcrossY(asuint(v5605));
    float v5613 = mad(v5557, v3850, v5608);
    bool v5614 = v5607 > v5609;
    float v5617 = 0.25f * (asfloat(v5601) + v5595);
    float v5618 = mad(v5558, v3826, v5613);
    float v5620 = 0.25f * (asfloat(v5610) + v5605);
    float v5621 = mad(asfloat(0x3D23D70Au), v3852, v5618);
    float v5622 = v5614 ? v5607 : v5609;
    float v5623 = max(v5617, v5622);
    float v5624 = mad(v5364, v5365, (v3852 * v3121));
    bool v5625 = v5617 > v5622;
    bool v5626 = v5620 > v5623;
    float v5627 = max(v5620, v5623);
    bool v5628 = v5627 > v3852;

    uint v5646;
    if (v5628)
    {
        uint v5631 = v5614 ? 1u : 0u;
        uint v5632 = v5625 ? 2u : v5631;
        bool v5633 = 1u == v5632;
        uint4 v5634 = asuint(c128[27u]);
        uint v5639 = v5633 ? v5634.y : v5634.x;
        bool v5640 = 2u == v5632;
        uint v5641 = v5640 ? v5634.z : v5639;
        uint v5642 = v5626 ? v5634.w : v5641;
        v5646 = uint(asfloat(v5642));
    }
    else
    {
        v5646 = 0u;
    }
    uint2 v5659;

    // Decode the height descriptor and gather the neighboring texels.
    heightMap.GetDimensions(v5659.x, v5659.y);
    uint v5662 = v5659.x - 1u;
    uint v5663 = v5659.y - 1u;
    uint v5664 = ((v5662 >> 2) & 16383u);
    uint v5666 = v5664 | (v5663 << 14u);
    float v5667 = v5624 * input.uv3.x;
    float v5668 = v5624 * input.uv3.y;
    float v5669 = v5624 * input.uv3.z;
    uint v5670 = biases >> 4u;
    uint v5671 = v5670 & 12u;
    float3 v5673 = cameraData.Load<float3>((256u + v5671));
    float4 v5678 = cameraData.Load<float4>((268u + v5671));
    float3 v5684 = cameraData.Load<float3>((236u + v5671));
    float v5688 = v5678.x * -2.0f;
    float v5689 = v190 - v5684.x;
    float v5690 = v192 - v5684.y;
    float v5691 = v5678.y + v5678.y;
    float v5692 = v5678.x + v5678.x;
    float v5693 = v5673.y * v5689;
    float v5694 = -v5690;
    float v5695 = mad(v5694, v5673.z, 1.0f);
    float2 v5697 = cameraData.Load<float2>((176u + v5671));
    float v5700 = sqrt(v3828);
    float4 v5702 = heightMap.GatherRed(fixedSampler, float2(v5693, v5695));
    float4 v5708 = frameData.Load<float4>((1852u + v5474));
    uint v5713 = asuint(v5708.w);
    float2 v5715 = frameData.Load<float2>((1900u + v5474));
    float3 v5719 = frameData.Load<float3>((1956u + v5474));
    uint v5723 = cameraData.Load(v5671);
    float4 v5726 = cameraData.Load<float4>((160u + v5671));
    uint v5732 = ((v5666 >> 14) & 65535u);
    uint v5733 = (v5662 & 3u) | (v5666 << 2u);
    uint v5736 = (v5733 & 65535u) + 1u;
    float v5737 = v5697.y - v5697.x;
    float v5738 = float(int(v5736));
    float v5739 = float(int((v5732 + 1u)));
    float v5740 = 1.0f / v5708.w;
    uint v5741 = asuint(v5740);
    uint v5742 = ((v5713 >> 23) & 255u);
    uint v5743 = v5742 - 1u;
    bool v5744 = v5743 <= 250u;

    uint v5774;
    if (v5744)
    {
        uint v5747 = (v5713 & 8388607u) | 8388608u;
        uint v5749 = (v5741 & 8388607u) | 8388608u;
        float v5755 = (asfloat((v5741 & 2147483647u))) * (asfloat((v5713 & 2139095040u)));
        float v5756 = v5755 * asfloat(0x34000000u);
        float v5758 = (float(int((v5747 * v5749)))) * v5756;
        float v5759 = round(v5758);
        uint v5761 = v5741 - uint(int(v5759));
        uint v5763 = (v5761 & 8388607u) | 8388608u;
        uint v5765 = (v5747 * v5763) << 1u;
        uint v5766 = 0u - v5747;
        bool v5767 = int(v5765) > int(v5747);
        uint v5768 = v5767 ? 1u : 0u;
        uint v5769 = v5761 - v5768;
        bool v5770 = int(v5765) < int(v5766);
        uint v5771 = v5770 ? 1u : 0u;
        v5774 = (v5769 + v5771);
    }
    else
    {
        v5774 = v5741;
    }
    float v5775 = asfloat(v5774);
    float v5777 = mad(v5719.x, v5700, v5719.y);
    float v5778 = saturate(v5777);
    float v5779 = mad(v5738, v5693, -0.5f);
    float v5780 = mad(v5739, v5695, -0.5f);
    float v5783 = v5708.z * v5700;
    float v5784 = v5667 * v5778;
    float v5785 = v5668 * v5778;
    float v5786 = v5669 * v5778;
    float v5787 = 1.0f / (v5715.y + 1.0f);
    uint v5788 = asuint(v5787);
    float v5789 = mad(v5737, (saturate((v5726.w * v188))), v5697.x);
    float v5790 = v5784 * v3832;
    bool v5791 = v5784 == 0.0f;
    float v5792 = v5791 ? 0.0f : v5790;
    float v5793 = v5785 * v3832;
    bool v5794 = v5785 == 0.0f;
    float v5795 = v5794 ? 0.0f : v5793;
    float v5796 = v5786 * v3832;
    bool v5797 = v5786 == 0.0f;
    float v5798 = v5797 ? 0.0f : v5796;
    float v5799 = frac(v5779);
    bool v5800 = v5799 >= 1.0f;
    float v5801 = v5800 ? asfloat(0x3F7FFFFFu) : v5799;
    float v5802 = v5715.y + v3676;
    float v5803 = -v5792;
    float v5804 = mad(v5803, v5719.z, v5537);
    float v5805 = -v5795;
    float v5806 = mad(v5805, v5719.z, v5536);
    float v5807 = frac(v5780);
    bool v5808 = v5807 >= 1.0f;
    float v5809 = v5808 ? asfloat(0x3F7FFFFFu) : v5807;
    float v5810 = -v5798;
    float v5811 = mad(v5810, v5719.z, v5535);
    float v5812 = v5783 * v5775;
    bool v5813 = v5783 == 0.0f;
    float v5814 = v5813 ? 0.0f : v5812;
    uint v5815 = 2147483647u & v5788;
    bool v5817 = infiniteBits(v5787);
    float v5818 = mad(v5700, v5708.x, v5708.y);
    float v5819 = floor(v5814);
    bool v5820 = v5723 == 0u;
    float v5821 = mad(v5804, v5804, (v5806 * v5806));
    float v5822 = 1.0f + v5819;
    float v5823 = mad(v5811, v5811, v5821);
    float v5824 = max(v5823, asfloat(0x00800000u));
    float v5825 = rsqrt(v5824);
    float v5826 = v5804 * v5825;
    float v5827 = v5811 * v5825;
    float v5828 = v5702.y - v5702.z;
    float v5829 = v5702.x - v5702.w;
    float v5830 = v5702.z - v5702.w;
    float v5831 = v5678.z * v5702.x;
    float v5832 = v5828 - v5829;
    float v5834 = -v5678.z;
    float v5835 = -v5831;
    float v5836 = mad(v5834, v5830, v5835);
    float v5838 = mad(v5830, v5801, v5702.w);
    uint v5840 = v5817 ? v5815 : v5788;
    float v5841 = mad(v5678.z, v5702.y, v5836);
    float v5842 = v5702.y - v5702.x;
    float v5843 = mad((v5678.z * v5832), v5801, (v5678.z * v5829));
    float v5844 = v5691 * v5692;
    float v5845 = mad(v5841, v5809, (v5678.z * v5830));
    float v5846 = mad(v5842, v5801, v5702.x);
    float v5847 = v5726.z * v5789;
    float v5848 = v5688 * v5843;
    float v5850 = asfloat(v5840) * v5802;
    bool v5851 = v5802 == 0.0f;
    float v5852 = v5851 ? 0.0f : v5850;
    float v5853 = v5691 * v5845;
    float v5854 = v5846 - v5838;
    float v5855 = v5726.x * v5789;
    float v5857 = v5726.y * v5789;
    float v5858 = mad(v5854, v5809, v5838);
    float v5859 = v5708.w * v5822;
    float v5860 = mad(v5853, v5853, (v5848 * v5848));
    float v5861 = v5806 * v5825;
    float v5862 = mad(v5673.x, v5858, v5684.z);
    float v5863 = mad(v5844, v5844, v5860);
    float v5864 = max(v5863, asfloat(0x00800000u));
    float v5865 = rsqrt(v5864);
    float v5866 = v5853 * v5865;
    float v5867 = v5848 * v5865;
    float v5868 = -v5844;
    float v5869 = v5865 * v5868;

    float v6053;
    float v6054;
    float v6055;
    if (v5820)
    {
        v6053 = 0.0f;
        v6054 = 0.0f;
        v6055 = 0.0f;
    }
    else
    {
        uint v5874;
        uint v5875;
        float v5876;
        float v5877;
        float v5878;
        float v5871 = v188 - v5862;
        float v5872 = v5862 - v188;
        v5874 = 0u;
        v5875 = 0u;
        v5876 = 0.0f;
        v5877 = 0.0f;
        v5878 = 0.0f;
        // Traverse the linked volume records. The console caps traversal at 128.
        while (true)
        {
            uint v5879 = v5875 * 144u;
            uint v5881 = biases >> 26u;
            uint v5882 = v5881 & 12u;
            uint v5883 = 2147483584u - v5882;
            uint v5885 = (min((v5879 + 128u), v5883)) + v5882;
            float4 v5886 = volumes.Load<float4>(v5885);
            uint v5890 = asuint(v5886.z);
            uint v5894 = (min(v5879, v5883)) + v5882;
            float3 v5895 = volumes.Load<float3>(v5894);
            uint v5901 = (min((v5879 + 24u), v5883)) + v5882;
            float2 v5902 = volumes.Load<float2>(v5901);
            float v5905 = v192 - v5895.y;
            float v5906 = v188 - v5895.z;
            float v5907 = v190 - v5895.x;
            float v5909 = -v5905;
            float v5910 = mad(v5909, v5902.y, 1.0f);
            uint v5912 = (min((v5879 + 64u), v5883)) + v5882;
            float3 v5913 = volumes.Load<float3>(v5912);
            Texture2D<float4> v5924 = ResourceDescriptorHeap[(min((asuint(v5886.w) & 134217727u), 606782u))];
            float4 v5925 = v5924.SampleLevel(v207, float2((v5902.x * v5907), v5910), (v5886.y * v5906));
            uint v5930 = (min((v5879 + 80u), v5883)) + v5882;
            float3 v5931 = volumes.Load<float3>(v5930);
            uint v5937 = (min((v5879 + 112u), v5883)) + v5882;
            float3 v5938 = volumes.Load<float3>(v5937);
            uint v5943 = (min((v5879 + 96u), v5883)) + v5882;
            float3 v5944 = volumes.Load<float3>(v5943);
            bool v5950 = v5890 != 1u;
            uint v5952 = (min((v5879 + 52u), v5883)) + v5882;
            float2 v5953 = volumes.Load<float2>(v5952);
            uint v5958 = (min((v5879 + 60u), v5883)) + v5882;
            float v5959 = volumes.Load<float>(v5958);
            uint v5962 = (min((v5879 + 36u), v5883)) + v5882;
            float2 v5963 = volumes.Load<float2>(v5962);
            uint v5968 = (min((v5879 + 44u), v5883)) + v5882;
            float v5969 = volumes.Load<float>(v5968);
            uint v5973 = (min((v5879 + 48u), v5883)) + v5882;
            float v5974 = volumes.Load<float>(v5973);
            float v5976 = v5925.x - v5913.x;
            float v5977 = v5925.z - v5913.z;
            float v5978 = v5925.y - v5913.y;
            float v5979 = v5976 * v5931.x;
            float v5981 = v5978 * v5931.y;
            float v5983 = v5977 * v5931.z;
            float v5985 = mad(saturate(v5981), v5938.y, v5944.y);
            float v5986 = mad(saturate(v5983), v5938.z, v5944.z);
            float v5987 = mad(saturate(v5979), v5938.x, v5944.x);

            float v6020;
            float v6021;
            float v6022;
            if (v5950)
            {
                bool v6001 = v5890 != 2u;
                if (v6001)
                {
                    v6020 = v5985;
                    v6021 = v5987;
                    v6022 = v5986;
                }
                else
                {
                    float v6004 = mad(v5987, v5987, (v5985 * v5985));
                    float v6005 = mad(v5986, v5986, v6004);
                    float v6006 = rsqrt(v6005);
                    bool v6007 = asfloat(0x38D1B717u) < v6005;
                    float v6008 = v6007 ? v6006 : 0.0f;
                    float v6009 = v6008 * v5987;
                    bool v6010 = v5987 == 0.0f;
                    float v6011 = v6010 ? 0.0f : v6009;
                    float v6012 = v6008 * v5985;
                    bool v6013 = v5985 == 0.0f;
                    float v6014 = v6013 ? 0.0f : v6012;
                    float v6015 = v6008 * v5986;
                    bool v6016 = v5986 == 0.0f;
                    float v6017 = v6016 ? 0.0f : v6015;
                    v6020 = v6014;
                    v6021 = v6011;
                    v6022 = v6017;
                }
            }
            else
            {
                float v5990 = mad(v5987, v5987, (v5985 * v5985));
                float v5991 = rsqrt(v5990);
                bool v5992 = asfloat(0x38D1B717u) < v5990;
                float v5993 = v5992 ? v5991 : 0.0f;
                float v5994 = v5993 * v5987;
                bool v5995 = v5987 == 0.0f;
                float v5996 = v5995 ? 0.0f : v5994;
                float v5997 = v5993 * v5985;
                bool v5998 = v5985 == 0.0f;
                float v5999 = v5998 ? 0.0f : v5997;
                v6020 = v5999;
                v6021 = v5996;
                v6022 = v5986;
            }
            float v6023 = v5871 - v5953.y;
            uint v6026 = v5875 + 1u;
            float v6028 = saturate((v6023 * v5959));
            float v6029 = (v5974 + v5872) * v5953.x;
            float v6030 = saturate(v6029);
            bool v6031 = v6026 == v5723;
            bool v6032 = 1.0f > v6028;
            float v6033 = v5963.x * v6030;
            float v6034 = max(v6028, v6030);
            float v6035 = v5963.y * v6028;
            bool v6036 = 0.0f < v6028;
            float v6037 = 1.0f - v6034;
            float v6038 = v6032 ? 1.0f : 0.0f;
            float v6039 = v5886.x * v6038;
            float v6040 = (v5969 * v6022) * v6037;
            float v6041 = v6036 ? v6035 : v6033;
            float v6044 = mad(v6040, v6039, v5876);
            float v6045 = mad((v6041 * v6021), v6039, v5878);
            float v6046 = mad((v6041 * v6020), v6039, v5877);
            uint v6047 = v5874 + 1u;
            bool v6048 = v6047 >= 128u;
            bool v6049 = v6031 || v6048;
            if (v6049)
            {
                v6053 = v6044;
                v6054 = v6046;
                v6055 = v6045;
                break;
            }
            v5874 = v6047;
            v5875 = v6026;
            v5876 = v6044;
            v5877 = v6046;
            v5878 = v6045;
        }
    }

    // Apply the volume contribution and sample surface detail.
    float v6056 = -v3861;
    SamplerState v6060 = SamplerDescriptorHeap[66u];
    bool v6061 = v5581 == 0.0f;
    float v6062 = saturate(v5818);
    float v6063 = saturate(v5852);
    float v6064 = v6054 + v5857;
    float v6065 = v6055 + v5855;
    float v6066 = v6053 + v5847;
    float v6068 = mad(v5866, v6065, (v5867 * v6064));
    float v6069 = mad(v5869, v6066, v6068);
    float v6070 = -v6069;
    float v6071 = mad(v5867, v6070, v6064);
    float v6072 = mad(v5866, v6070, v6065);
    float v6073 = mad(v5869, v6070, v6066);
    float v6075 = mad(v6072, v6072, (v6071 * v6071));
    float v6076 = mad(v6073, v6073, v6075);
    bool v6077 = asfloat(0x3A83126Fu) < v6076;
    float v6079 = max(v6076, asfloat(0x00800000u));
    float v6080 = rsqrt(v6079);
    float v6081 = mad(v6064, v6064, (v6065 * v6065));
    float v6082 = mad(v6066, v6066, v6081);
    float v6085 = sqrt(v6082);
    float v6086 = (v6080 * v6072) * v6085;
    float v6087 = v6077 ? v6086 : 0.0f;
    float v6088 = (v6080 * v6071) * v6085;
    float v6089 = v6077 ? v6088 : 0.0f;
    float v6090 = 4.0f * v6063;
    bool v6091 = v6063 == 0.0f;
    float v6092 = v5862 - v188;
    float v6093 = v6087 - v6065;
    float v6094 = v6089 - v6064;
    float v6095 = 0.25f * v5678.w;
    float v6096 = floor(v6090);
    float v6097 = 1.0f / v5859;
    bool v6098 = -0.0f >= v3861;
    float v6101 = max(asfloat(0x3DCCCCCDu), (0.25f * v6096));
    float3 v6103 = cameraData.Load<float3>((224u + v5671));
    float4 v6108 = frameData.Load<float4>((1868u + v5474));
    float4 v6114 = frameData.Load<float4>((1884u + v5474));
    float v6119 = v6095 * v6101;
    float v6121 = (v6103.x + v6092) * v6103.y;
    float v6123 = v6103.z * saturate(v6121);
    float v6124 = mad(v6123, v6094, v6064);
    float v6125 = mad(v6123, v6093, v6065);
    float v6126 = mad(v6119, v6124, v192);
    float v6127 = mad(v6119, v6125, v190);
    float v6128 = v6108.y - v6108.x;
    float v6129 = v6127 * v6097;
    bool v6130 = v6127 == 0.0f;
    float v6131 = v6130 ? 0.0f : v6129;
    float v6132 = v6126 * v6097;
    bool v6133 = v6126 == 0.0f;
    float v6134 = v6133 ? 0.0f : v6132;
    float v6135 = mad(v6128, saturate(v6090), v6108.x);
    float4 v6136 = detailMap.SampleLevel(v6060, float2(v6131, v6134), 0.0f);
    float v6140 = v6098 ? 1.0f : -1.0f;
    float v6141 = v6140 - v3861;
    float v6142 = v5590 * v6140;
    float v6144 = 1.0f / v6141;
    float v6146 = v5581 * v6144;
    float v6147 = v6061 ? 0.0f : v6146;
    float v6148 = mad((v5590 * v6142), v6144, -1.0f);
    float v6149 = v5590 * v6147;
    float v6151 = -v6140;
    float v6152 = mad(v6147, v5581, v6151);
    float v6153 = mad(v6136.x, 2.0f, -1.0f);
    float v6154 = mad(v6136.y, 2.0f, -1.0f);
    float v6155 = (v6108.z + v6135) * v6136.z;
    float v6157 = v6135 * v6136.z;
    float v6158 = saturate(v6157);
    float v6159 = v6114.z * v6153;
    float v6160 = v6114.z * v6154;
    float v6161 = mad((v6149 * v6140), v6159, v5581);
    float v6162 = mad(v6159, v6148, v5590);
    float v6163 = mad(v6152, v6160, v6161);
    float v6165 = mad(v6159, v6142, v6056);
    float v6166 = mad(v6160, v6149, v6162);
    float v6168 = 1.0f / (saturate(v6155) - v6158);
    uint v6169 = asuint(v6168);
    float v6170 = mad(v5581, v6160, v6165);
    float v6171 = mad(v6166, v6166, (v6163 * v6163));
    float v6172 = mad(v6170, v6170, v6171);
    uint v6173 = 2147483647u & v6169;
    bool v6174 = infiniteBits(v6168);
    float v6175 = rsqrt(v6172);
    float v6176 = v5624 - v6158;
    uint v6177 = v6174 ? v6173 : v6169;
    float v6179 = asfloat(v6177) * v6176;
    bool v6180 = v6176 == 0.0f;
    float v6181 = v6180 ? 0.0f : v6179;
    float v6182 = saturate(v6181);
    float v6183 = -v5861;
    float v6184 = mad(v6163, v6175, v6183);
    float v6185 = -v5826;
    float v6186 = mad(v6166, v6175, v6185);
    float v6187 = -v5827;
    float v6188 = mad(v6170, v6175, v6187);
    float v6189 = 1.0f / v6114.y;
    uint v6190 = asuint(v6189);
    float v6191 = mad(v6184, v6182, v5861);
    float v6192 = mad(v6186, v6182, v5826);
    float v6193 = mad(v6188, v6182, v5827);
    uint v6195 = 2147483647u & v6190;
    bool v6196 = infiniteBits(v6189);
    float v6197 = mad(v6192, v6192, (v6191 * v6191));
    uint v6198 = v6196 ? v6195 : v6190;
    float v6199 = mad(v6193, v6193, v6197);
    float v6201 = asfloat(v6198) * v6063;
    float v6202 = v6091 ? 0.0f : v6201;
    float v6204 = rsqrt(v6199);
    float v6205 = saturate(v6202) * v6062;
    float v6206 = v6114.x - v6108.w;
    float v6207 = mad(v6191, v6204, v6183);
    float v6208 = mad(v6192, v6204, v6185);
    float v6209 = mad(v6205, v6207, v5861);
    float v6210 = mad(v6193, v6204, v6187);
    float v6211 = mad(v6205, v6208, v5826);
    float v6213 = mad(v6205, v6210, v5827);
    float v6214 = -0.25f + v6063;
    float v6215 = mad(v6211, v6211, (v6209 * v6209));
    float v6218 = mad(v6213, v6213, v6215);
    float v6219 = mad(v6206, (saturate((asfloat(0x3FAAAAABu) * v6214))), v6108.w);
    float v6220 = max(v6218, asfloat(0x00800000u));
    float v6221 = rsqrt(v6220);
    float v6222 = v5700 - v5476.z;
    float v6223 = v5531 * v6222;
    bool v6224 = v6222 == 0.0f;
    float v6225 = v6224 ? 0.0f : v6223;
    float v6226 = v6211 * v6221;
    float v6227 = v6209 * v6221;
    float v6228 = v6213 * v6221;

    float v6233;
    if (v5530)
    {
        float v6231 = 1.0f / v5538;
        v6233 = v6231;
    }
    else
    {
        v6233 = v5538;
    }
    float v6234 = 1.0f - v5482.y;
    float v6236 = v5476.y - v5476.x;
    float v6237 = mad(v6056, v3606, v5591);
    float v6238 = mad(v6236, saturate(v5578), v5476.x);
    float v6239 = asfloat(0xBEFCFCFDu) + v5387;
    float v6240 = max(asfloat(0x3E31CEAFu), v6237);
    float v6242 = 1.0f - input.color2.x;
    float v6243 = 1.0f / v6240;
    float v6245 = saturate(v5445);
    float v6246 = (v6238 * v6239) * v6243;
    float v6247 = v5363 * v6242;
    float v6248 = saturate(v6225);
    float v6250 = v5482.y - v6248;
    float v6251 = v6250 * v6233;
    bool v6252 = v5482.y > v6248;
    float v6254 = v5482.y * v6248;
    float v6255 = 1.0f / (v6251 + v6248);
    float v6256 = v6254 * v6255;
    bool v6257 = v6254 == 0.0f;
    float v6258 = v6257 ? 0.0f : v6256;
    float v6260 = -1.0f + v6248;
    float v6261 = (asfloat(0x3F800008u) - v6248) - v6251;
    float v6262 = 1.0f / v6261;
    float v6264 = mad((v6234 * v6260), v6262, 1.0f);
    float v6265 = v6252 ? v6258 : v6264;
    float v6269 = mad(v6136.z, 2.0f, -1.0f);
    float v6271 = v6239 + (v6219 * v6182);
    float v6272 = mad(v5590, v6226, (v5581 * v6227));
    float v6273 = mad(-10.0f, v6063, 1.0f);
    float v6276 = mad(v6236, saturate(v6265), v5476.x);
    float v6277 = mad(v6056, v6228, v6272);
    float v6279 = max(asfloat(0x3E31CEAFu), v6277);
    float3 v6281 = frameData.Load<float3>((1912u + v5474));
    float v6285 = 1.0f / v6279;
    float v6286 = -v6246;
    float v6287 = mad((v6276 * v6271), v6285, v6286);
    float v6288 = mad(v6287, v6062, v6246);
    float v6289 = mad(v6281.x, v5700, v6281.y);
    float v6292 = (v6269 * v6062) * v6182;
    float v6293 = (saturate(v6289) * (saturate((v6247 + v6247)))) * saturate(v6273);
    float v6294 = mad(v6114.w, v6292, v5624);
    float v6295 = saturate(v6294);
    uint v6296 = asuint(v6295);
    float v6297 = mad(v5715.x, v6292, v6245);
    float v6298 = v6281.z * v6293;
    bool v6299 = 0.0f < v6295;
    bool v6300 = 0.0f < v6298;
    bool v6301 = v6300 && v6299;

    float v6501;
    uint v6502;
    float v6503;
    float v6504;
    float v6505;
    if (v6301)
    {
        uint v6308 = mad(12616645u, (asuint(input.uv3.x) & 16777215u), 1013904223u);
        uint v6310 = mad(12616645u, (asuint(input.uv3.y) & 16777215u), 1013904223u);
        uint v6312 = mad(12616645u, (asuint(input.uv3.z) & 16777215u), 1013904223u);
        uint v6314 = frameData.Load((1520u + v5474));
        float v6317 = frameData.Load<float>((1924u + v5474));
        uint v6320 = (v6314 & 16777215u) * 12616645u;
        uint v6321 = 1013904223u + v6320;
        uint v6324 = mad((v6310 & 16777215u), (v6321 & 16777215u), v6308);
        uint v6325 = v6324 & 16777215u;
        uint v6327 = mad(v6325, (v6312 & 16777215u), v6310);
        uint v6329 = v6327 & 16777215u;
        uint v6330 = mad(v6325, v6329, v6312);
        uint v6332 = (v6324 >> 12u) ^ v6324;
        uint v6334 = mad(v6329, (v6330 & 16777215u), v6321);
        uint v6335 = (v6327 >> 12u) ^ v6327;
        uint v6337 = (v6334 >> 12u) ^ v6334;
        uint v6338 = mad(v6335, v6337, v6332);
        float v6339 = mad(6.0f, v6247, 2.0f);
        float v6342 = asfloat(0x33800000u) * (float((16777215u & v6338)));
        float v6343 = v6317 * v6247;
        uint v6344 = uint(int(v6339));
        bool v6345 = int(0u) < int(v6344);

        float v6406;
        float v6407;
        float v6408;
        float v6409;
        if (v6345)
        {
            uint v6353;
            uint v6354;
            float v6349 = max(asfloat(0x3A83126Fu), v6056);
            float v6350 = 1.0f / float(int(v6344));
            float v6351 = 1.0f / v6349;
            v6353 = 0u;
            v6354 = v6344;
            // Search for the first height crossing, retaining the exhaustion discard.
            while (true)
            {
                uint v6355 = 4294967295u + v6354;
                float v6357 = float(int(v6355)) + v6342;
                float v6358 = v6357 * v6350;
                bool v6359 = v6357 == 0.0f;
                float v6360 = v6359 ? 0.0f : v6358;
                float v6362 = v6360 * v6360;
                float v6363 = (v6360 * v6343) * v6351;
                float v6364 = v6362 * v6362;
                float v6365 = mad(v6363, v5590, input.uv3.x);
                float v6366 = mad(v6363, v5581, input.uv3.y);
                float v6367 = asfloat(0x3D23D70Au) * v6364;
                float v6368 = v6365 - origin.x;
                float v6369 = v6366 - origin.y;
                float4 v6372 = detailMap.SampleLevel(v6060, float2((0.5f * v6368), (0.5f * v6369)), 0.0f);
                float v6375 = -0.5f + v6372.x;
                float v6376 = -0.5f + v6372.y;
                float v6377 = mad(v6367, v6375, v6368);
                float v6379 = mad(v6367, v6376, v6369);
                float v6381 = mad(v6364, -0.5f, 1.0f);
                float4 v6382 = detailMap.SampleLevel(v6060, float2((v6377 * 2.0f), (v6379 * 2.0f)), 0.0f);
                float v6384 = 1.0f / v6381;
                uint v6385 = asuint(v6384);
                uint v6386 = 2147483647u & v6385;
                bool v6387 = infiniteBits(v6384);
                uint v6388 = v6387 ? v6386 : v6385;
                float v6389 = mad(-0.5f, v6364, v6382.z);
                float v6391 = asfloat(v6388) * v6389;
                bool v6392 = v6389 == 0.0f;
                float v6393 = v6392 ? 0.0f : v6391;
                float v6394 = saturate(v6393);
                bool v6395 = 0.5f < v6394;
                if (v6395)
                {
                    v6406 = v6360;
                    v6407 = v6394;
                    v6408 = v6366;
                    v6409 = v6365;
                    break;
                }
                bool v6397 = int(2u) > int(v6354);
                float v6398 = v6397 ? -1.0f : v6360;
                if (v6397)
                {
                    v6406 = v6398;
                    v6407 = v6394;
                    v6408 = v6366;
                    v6409 = v6365;
                    break;
                }
                uint v6400 = v6353 + 1u;
                bool v6401 = v6400 < 128u;
                if (!v6401)
                {
                    discard;
                    return output;
                }
                v6353 = v6400;
                v6354 = v6355;
            }
        }
        else
        {
            v6406 = -1.0f;
            v6407 = 0.0f;
            v6408 = 0.0f;
            v6409 = 0.0f;
        }
        bool v6410 = 0.0f <= v6406;
        if (v6410)
        {
            float v6414 = v6408 - origin.y;
            float v6416 = (asfloat(0x3A03126Fu) + v6408) - origin.y;
            float v6418 = v6409 - origin.x;
            float v6420 = (v6343 * v6298) * v6406;
            float v6422 = (asfloat(0x3A03126Fu) + v6409) - origin.x;
            float v6426 = frameData.Load<float>((1928u + v5474));
            float4 v6428 = detailMap.SampleLevel(v6060, float2((0.5f * v6418), (0.5f * v6416)), 0.0f);
            float4 v6431 = detailMap.SampleLevel(v6060, float2((0.5f * v6422), (0.5f * v6414)), 0.0f);
            float v6434 = v6406 * v6406;
            float v6435 = v6434 * v6434;
            float v6436 = asfloat(0x3D23D70Au) * v6435;
            float v6437 = -0.5f + v6428.x;
            float v6438 = -0.5f + v6428.y;
            float v6439 = -0.5f + v6431.y;
            float v6440 = mad(v6436, v6437, v6418);
            float v6442 = mad(v6436, v6438, v6416);
            float v6444 = -0.5f + v6431.x;
            float v6445 = mad(v6436, v6439, v6414);
            float4 v6447 = detailMap.SampleLevel(v6060, float2((v6440 * 2.0f), (v6442 * 2.0f)), 0.0f);
            float v6449 = mad(v6436, v6444, v6422);
            float v6451 = mad(v6435, -0.5f, 1.0f);
            float4 v6452 = detailMap.SampleLevel(v6060, float2((v6449 * 2.0f), (v6445 * 2.0f)), 0.0f);
            float v6454 = 1.0f / v6451;
            uint v6455 = asuint(v6454);
            uint v6456 = 2147483647u & v6455;
            bool v6457 = infiniteBits(v6454);
            uint v6458 = v6457 ? v6456 : v6455;
            float v6459 = mad(-0.5f, v6435, v6447.z);
            float v6460 = asfloat(v6458);
            float v6461 = v6460 * v6459;
            bool v6462 = v6459 == 0.0f;
            float v6463 = v6462 ? 0.0f : v6461;
            float v6465 = mad(-0.5f, v6435, v6452.z);
            float v6466 = v6460 * v6465;
            bool v6467 = v6465 == 0.0f;
            float v6468 = v6467 ? 0.0f : v6466;
            float v6470 = v6407 - saturate(v6463);
            float v6471 = v6407 - saturate(v6468);
            float v6472 = v6426 * v6470;
            float v6473 = v6426 * v6471;
            float v6476 = mad(v6473, v6473, (v6472 * v6472));
            float v6478 = sqrt(v6476);
            float v6479 = 1.0f - v6478;
            float v6480 = mad(v6479, v6479, v6476);
            float v6482 = rsqrt(v6480);
            float v6483 = mad((v6472 * v6298), v6482, v6227);
            float v6484 = mad((v6473 * v6298), v6482, v6226);
            float v6485 = mad((v6479 * v6298), v6482, v6228);
            float v6488 = mad(v6298, (asfloat(0x3DCCCCCDu) - v6295), v6295);
            float v6490 = mad(v6484, v6484, (v6483 * v6483));
            float v6491 = -v6288;
            float v6492 = mad(v6420, v6243, v6491);
            float v6493 = mad(v6485, v6485, v6490);
            float v6494 = mad(v6492, v6298, v6288);
            float v6495 = max(v6493, asfloat(0x00800000u));
            float v6496 = rsqrt(v6495);
            v6501 = v6494;
            v6502 = asuint(v6488);
            v6503 = (v6485 * v6496);
            v6504 = (v6483 * v6496);
            v6505 = (v6484 * v6496);
        }
        else
        {
            v6501 = v6288;
            v6502 = v6296;
            v6503 = v6228;
            v6504 = v6227;
            v6505 = v6226;
        }
    }
    else
    {
        v6501 = v6288;
        v6502 = v6296;
        v6503 = v6228;
        v6504 = v6227;
        v6505 = v6226;
    }
    float2 v6507 = frameData.Load<float2>((1932u + v5474));
    float v6510 = mad(v5700, v6507.x, v6507.y);
    float v6511 = saturate(v6510);
    bool v6513 = abs(v6511) > 0.0f;

    float v6672;
    float v6673;
    float v6674;
    if (v6513)
    {
        float v6516 = v190 + v188;
        float v6517 = v192 + v188;
        bool v6518 = 0.0f <= v6503;
        float4 v6520 = frameData.Load<float4>((1940u + v5474));
        uint v6523 = asuint(v6520.y);
        float v6526 = 1.0f / v6520.y;
        uint v6527 = asuint(v6526);
        uint v6528 = ((v6523 >> 23) & 255u);
        uint v6529 = v6528 - 1u;
        bool v6530 = v6529 <= 250u;

        uint v6560;
        if (v6530)
        {
            uint v6533 = (v6523 & 8388607u) | 8388608u;
            uint v6535 = (v6527 & 8388607u) | 8388608u;
            float v6541 = (asfloat((v6527 & 2147483647u))) * (asfloat((v6523 & 2139095040u)));
            float v6542 = v6541 * asfloat(0x34000000u);
            float v6544 = (float(int((v6533 * v6535)))) * v6542;
            float v6545 = round(v6544);
            uint v6547 = v6527 - uint(int(v6545));
            uint v6549 = (v6547 & 8388607u) | 8388608u;
            uint v6551 = (v6533 * v6549) << 1u;
            uint v6552 = 0u - v6533;
            bool v6553 = int(v6551) > int(v6533);
            uint v6554 = v6553 ? 1u : 0u;
            uint v6555 = v6547 - v6554;
            bool v6556 = int(v6551) < int(v6552);
            uint v6557 = v6556 ? 1u : 0u;
            v6560 = (v6555 + v6557);
        }
        else
        {
            v6560 = v6527;
        }
        float v6562 = v6520.x * v5700;
        float v6563 = v6562 * asfloat(v6560);
        bool v6564 = v6562 == 0.0f;
        float v6565 = v6564 ? 0.0f : v6563;
        float v6566 = floor(v6565);
        float v6568 = v6520.x * (1.0f + v6566);
        float v6569 = 1.0f / v6568;
        float v6570 = v6516 * v6569;
        bool v6571 = v6516 == 0.0f;
        float v6572 = v6571 ? 0.0f : v6570;
        float v6573 = v6517 * v6569;
        bool v6574 = v6517 == 0.0f;
        float v6575 = v6574 ? 0.0f : v6573;
        float4 v6576 = detailMap.SampleLevel(v6060, float2(v6572, v6575), 0.0f);
        float v6580 = v6518 ? 1.0f : -1.0f;
        float v6582 = v6580 * v6505;
        float v6583 = 1.0f / (v6580 + v6503);
        float v6585 = v6583 * v6504;
        bool v6586 = v6504 == 0.0f;
        float v6587 = v6586 ? 0.0f : v6585;
        float v6588 = mad((v6582 * v6505), v6583, -1.0f);
        float v6589 = v6587 * v6505;
        float v6590 = -v6580;
        float v6591 = mad(v6587, v6504, v6590);
        float v6594 = v6589 * v6580;
        float v6596 = mad(v6591, v5581, (v5590 * v6589));
        float v6597 = mad(v6594, v5581, (v5590 * v6588));
        float v6598 = mad(v6504, v5581, (v5590 * v6505));
        float v6599 = mad(v6504, v6056, v6596);
        float v6600 = mad(v6582, v6056, v6597);
        float v6601 = mad(v6503, v6056, v6598);
        float v6603 = mad(v6600, v6600, (v6599 * v6599));
        float v6604 = mad(v6601, v6601, v6603);
        float v6605 = max(v6604, asfloat(0x00800000u));
        float v6606 = rsqrt(v6605);
        float v6609 = v6606 * v6601;
        float v6610 = trunc(v6576.y);
        float v6611 = v6576.z * v6511;
        float v6612 = v6576.y - v6610;
        float v6613 = round(v6612);
        float v6614 = v6612 - v6613;
        float v6615 = v6614 * asfloat(0x40C90FDBu);
        float v6616 = sin(v6615);
        float v6617 = cos(v6615);
        float v6618 = v6616 * (v6606 * v6599);
        float v6619 = mad(v6617, (v6606 * v6600), v6618);
        float v6620 = v6619 * v6619;
        float v6621 = mad(v6609, v6609, v6620);
        float v6622 = 1.0f / v6621;
        float v6623 = v6620 * v6622;
        bool v6624 = v6620 == 0.0f;
        float v6625 = v6624 ? 0.0f : v6623;
        float v6626 = -v6620;
        float v6627 = mad(v6626, v6622, 1.0f);
        float v6628 = mad(v6627, v6576.x, v6625);
        float v6630 = asfloat(v6502) - v6520.z;
        float v6631 = 1.0f - v6628;
        float v6632 = sqrt(v6628);
        float v6633 = sqrt(v6631);
        float v6634 = v6633 * v6617;
        float v6635 = v6633 * v6616;
        float v6639 = mad(v6635, v6591, (v6634 * v6594));
        float v6640 = -v6520.z;
        float v6641 = 1.0f / v6640;
        uint v6642 = asuint(v6641);
        float v6643 = mad(v6635, v6589, (v6634 * v6588));
        float v6644 = mad(v6635, v6504, (v6634 * v6582));
        float v6645 = mad(v6632, v6504, v6639);
        float v6646 = mad(v6632, v6505, v6643);
        float v6647 = mad(v6632, v6503, v6644);
        uint v6649 = 2147483647u & v6642;
        bool v6650 = infiniteBits(v6641);
        float v6651 = mad(v6646, v6646, (v6645 * v6645));
        uint v6652 = v6650 ? v6649 : v6642;
        float v6653 = mad(v6647, v6647, v6651);
        float v6655 = asfloat(v6652) * v6630;
        bool v6656 = v6630 == 0.0f;
        float v6657 = v6656 ? 0.0f : v6655;
        float v6659 = rsqrt(v6653);
        float v6660 = v6611 * saturate(v6657);
        float v6661 = v6520.w * v6660;
        float v6662 = -v6505;
        float v6663 = mad(v6659, v6646, v6662);
        float v6664 = -v6504;
        float v6665 = mad(v6659, v6645, v6664);
        float v6666 = -v6503;
        float v6667 = mad(v6659, v6647, v6666);
        float v6668 = mad(v6663, v6661, v6505);
        float v6669 = mad(v6665, v6661, v6504);
        float v6670 = mad(v6667, v6661, v6503);
        v6672 = v6670;
        v6673 = v6669;
        v6674 = v6668;
    }
    else
    {
        v6672 = v6503;
        v6673 = v6504;
        v6674 = v6505;
    }
    float v6681 = v3661 * v6242;
    float v6684 = -(saturate((50.0f * v6681)));
    float v6685 = mad(v6684, v6242, 1.0f);
    uint v6686 = biases & 12u;

    // Composite the mask, surface and overlay maps.
    float v6688 = surfaceData.Load<float>((800u + v6686));
    float4 v6691 = surfaceData.Load<float4>((384u + v6686));
    float4 v6697 = surfaceData.Load<float4>((400u + v6686));
    uint4 v6702 = asuint(c128[29u]);
    float v6707 = mad(v6691.y, v190, v6691.w);
    float v6708 = mad(v6691.z, v192, v6697.x);
    float v6709 = asfloat(v6702.z);
    float v6710 = v6709 * (v6688 * v190);
    float v6711 = v6709 * (v6688 * v192);
    float v6712 = v6697.z - v6697.y;
    float4 v6713 = maskMap.SampleLevel(v207, float2(v6707, v6708), 0.0f);
    float4 v6715 = surfaceMap.SampleLevel(v6060, float2(v6710, v6711), 0.0f);
    float v6718 = v3126 - input.color2.w;
    float v6719 = mad(v3852, v6718, input.color2.w);
    bool v6720 = v6702.y != 4785u;
    float v6721 = mad(v6712, v6713.x, v6697.y);
    float v6722 = mad(v6715.x, 2.0f, -1.0f);
    float v6723 = mad(v6697.w, v6722, v6721);

    float v6730;
    if (v6720)
    {
        v6730 = 0.0f;
    }
    else
    {
        float v6725 = -0.125f + v6719;
        v6730 = (saturate((8.0f * v6725)));
    }
    float v6734 = max(v3606, v6672);
    bool v6736 = 4785u == v6702.y;
    float v6737 = mad(v6730, 2.0f, -1.0f);
    float v6738 = 20.0f * v6713.x;
    float v6739 = saturate(v6738);
    float v6740 = 0.5f - (0.5f * v6681);
    float v6741 = max(0.0f, v6737);
    float v6742 = asfloat(v6702.x);
    float v6743 = v6742 * v6719;
    uint2 v6745 = surfaceData.Load2((500u + v6686));
    float4 v6749 = surfaceData.Load<float4>((536u + v6686));
    uint v6753 = asuint(v6749.z);
    uint v6755 = asuint(v6749.w);
    float4 v6757 = surfaceData.Load<float4>((764u + v6686));
    float2 v6763 = surfaceData.Load<float2>((780u + v6686));
    float v6767 = f16tof32((v6745.x >> 16u));
    float v6768 = v6672 - v6767;
    float v6769 = mad(v6749.x, v190, 0.5f);
    float v6770 = mad(v6749.x, v192, 0.5f);
    float v6771 = 1.0f - v6749.y;
    float v6773 = f16tof32(v6753);
    float v6774 = f16tof32((v6753 >> 16u));
    float4 v6775 = overlayMap.SampleLevel(v6060, float2(v6769, v6770), 0.0f);
    float v6778 = 1.0f / v6771;
    uint v6779 = asuint(v6778);
    float v6780 = 1.0f - v6757.x;
    float v6781 = 1.0f - v6757.y;
    float v6782 = v6734 - v6757.x;
    float v6783 = v6734 - v6757.y;
    float v6785 = f16tof32(v6755);
    float v6786 = 1.0f / v6781;
    uint v6787 = asuint(v6786);
    float v6788 = f16tof32((v6755 >> 16u));
    float v6790 = saturate((5.0f * v6768));
    uint v6791 = 2147483647u & v6779;
    bool v6792 = infiniteBits(v6778);
    float v6793 = 1.0f / v6780;
    uint v6794 = asuint(v6793);
    float v6796 = saturate((v6763.y * v6740));
    uint v6797 = v6792 ? v6791 : v6779;
    uint v6798 = 2147483647u & v6787;
    bool v6799 = infiniteBits(v6786);
    uint v6800 = 2147483647u & v6794;
    bool v6801 = infiniteBits(v6793);
    uint v6802 = v6799 ? v6798 : v6787;
    uint v6803 = v6801 ? v6800 : v6794;
    float v6805 = asfloat(v6802) * v6783;
    bool v6806 = v6783 == 0.0f;
    float v6807 = v6806 ? 0.0f : v6805;
    float v6810 = asfloat(v6803) * v6782;
    bool v6811 = v6782 == 0.0f;
    float v6812 = v6811 ? 0.0f : v6810;
    float v6814 = v6796 * saturate(v6807);
    float v6815 = max(saturate(v6812), v6814);
    float v6817 = max(v6775.y, v6773);
    float v6819 = max((min(v6775.y, v6773)), (min(v6817, v6774)));
    float v6821 = max(v6775.x, v6785);
    float v6823 = max((min(v6775.x, v6785)), (min(v6821, v6788)));
    float v6824 = v6819 - v6749.y;
    float v6825 = v6790 * v6823;
    float v6827 = asfloat(v6797) * v6824;
    bool v6828 = v6824 == 0.0f;
    float v6829 = v6828 ? 0.0f : v6827;
    float v6830 = saturate(v6829);
    float v6831 = sqrt(v6830);
    float v6834 = mad(v6691.x, (v6741 * v6830), v6723);
    float v6835 = -v6830;
    float v6836 = mad(v6835, v6830, v6831);
    float v6839 = mad(v6836, v6730, (v6830 * v6830));
    float v6840 = v6839 * (saturate((v6834 * v6739)));
    float v6841 = v6840 * v6815;

    float v6882;
    float v6883;
    if (v6736)
    {
        float v6844 = -0.25f + v6719;
        float v6847 = v6742 * (saturate((asfloat(0x3FAAAAABu) * v6844)));
        bool v6848 = 0.125f >= v6719;

        float v6880;
        if (v6848)
        {
            float v6852 = saturate((8.0f * v6719));
            float v6853 = -1.0f + v6852;
            uint v6855 = surfaceData.Load((860u + v6686));
            float v6858 = f16tof32((v6855 >> 16u));
            float v6861 = f16tof32(v6855);
            float v6862 = v6853 + v6861;
            float4 v6863 = surfaceMap.SampleLevel(v6060, float2((v6858 * v190), (v6858 * v192)), 0.0f);
            float v6865 = f16tof32(v6855);
            float v6866 = 1.0f / v6865;
            uint v6867 = asuint(v6866);
            uint v6868 = 2147483647u & v6867;
            bool v6869 = infiniteBits(v6866);
            uint v6870 = v6869 ? v6868 : v6867;
            float v6872 = asfloat(v6870) * v6862;
            bool v6873 = v6862 == 0.0f;
            float v6874 = v6873 ? 0.0f : v6872;
            float v6876 = mad(v6863.x, saturate(v6874), v6852);
            float v6878 = max(v6852, saturate(v6876));
            v6880 = v6878;
        }
        else
        {
            v6880 = 1.0f;
        }
        v6882 = v6880;
        v6883 = v6847;
    }
    else
    {
        v6882 = 1.0f;
        v6883 = v6743;
    }
    bool v6885 = abs(v3490) > 0.0f;
    float v6887 = f16tof32((v6745.y >> 16u));
    float v6888 = asfloat(0x3F010101u) - v6887;
    float v6889 = saturate(v6297);
    float v6890 = mad(v6685, asfloat(0x3F19999Au), asfloat(0x3ECCCCCDu));
    float v6891 = v6825 * v6888;
    float v6892 = 1.0f - v6763.x;
    float v6893 = mad(v3606, 64.0f, -63.0f);
    float v6895 = v3606 - v6763.x;
    float v6896 = 1.0f / v6892;
    uint v6897 = asuint(v6896);
    float v6898 = v6757.z + saturate(v6893);
    float v6899 = v3608 - v6673;
    float v6900 = v3614 - v6674;
    float v6901 = v6898 * v6757.w;
    float v6903 = v3606 - v6672;
    uint v6904 = 2147483647u & v6897;
    bool v6905 = infiniteBits(v6896);
    float2 v6907 = surfaceData.Load<float2>((836u + v6686));
    uint2 v6911 = surfaceData.Load2((852u + v6686));
    float3 v6915 = surfaceData.Load<float3>((824u + v6686));
    uint v6919 = v6905 ? v6904 : v6897;
    float v6921 = surfaceData.Load<float>((352u + v6686));
    uint v6924 = drawData.Load((12u + v3489));
    float v6927 = asfloat(v6919) * v6895;
    bool v6928 = v6895 == 0.0f;
    float v6929 = v6928 ? 0.0f : v6927;
    uint v6931 = biases >> 16u;
    uint v6933 = 68u + (v6931 & 12u);
    float2 v6934 = feedbackData.Load<float2>(v6933);
    float v6937 = v6796 * saturate(v6929);
    float v6938 = max(saturate(v6901), v6937);
    float v6939 = 1.0f / v6907.y;
    float v6941 = f16tof32((v6911.y >> 16u));
    float v6942 = f16tof32(v6911.y);
    float v6943 = v6941 - v6942;
    float v6944 = v6883 - v6915.z;
    float v6945 = v6883 - v6915.y;
    float v6946 = 1.0f / v6907.x;
    float v6947 = 1.0f / v6943;
    uint v6948 = asuint(v6947);
    float v6949 = v6944 * v6939;
    bool v6950 = v6944 == 0.0f;
    float v6951 = v6950 ? 0.0f : v6949;
    float v6954 = f16tof32((v6911.x >> 16u));
    float v6955 = f16tof32(v6911.x);
    float v6956 = v6954 - v6955;
    float v6957 = v6945 * v6946;
    bool v6958 = v6945 == 0.0f;
    float v6959 = v6958 ? 0.0f : v6957;
    float v6961 = saturate(v6951) - v6942;
    float v6962 = f16tof32(v6911.x);
    uint v6963 = 2147483647u & v6948;
    bool v6964 = infiniteBits(v6947);
    float v6965 = mad(v6956, saturate(v6959), v6955);
    uint v6966 = v6964 ? v6963 : v6948;
    float v6967 = max(v6962, v6965);
    float v6968 = saturate(v6967);
    float v6970 = asfloat(v6966) * v6961;
    bool v6971 = v6961 == 0.0f;
    float v6972 = v6971 ? 0.0f : v6970;
    float v6974 = v6888 * v6968;
    float v6975 = v6915.x * saturate(v6972);
    float v6976 = saturate(v6975);
    uint v6978 = frameData.Load((1520u + v5474));
    float v6980 = v6885 ? 0.0f : v6891;
    float v6981 = max(v6980, v6974);
    float v6982 = -v6888;
    float v6983 = mad(v6968, v6982, v6976);
    float v6984 = mad(v6983, v6976, v6974);
    float v6986 = v6885 ? 0.0f : v6841;
    float v6987 = max(v6986, (v6938 * v6984));
    uint v6991 = ((v6924 >> 11) & 1u);
    float v6992 = min(v6882, v6987);
    uint v6993 = (v6978 + 19u) & 63u;
    float v6994 = asfloat(0x3B808081u) * (float((v6924 & 255u)));
    float v6995 = float(v6993);
    bool v6996 = v6991 == 1u;
    float v6997 = mad(v6992, v6890, asfloat(0xBF010101u));
    float v7000 = v6994 * v6888;
    float v7002 = mad(asfloat(0x40B2D2D8u), v6995, input.position.y);
    float v7004 = (v6997 + v6887) * 2.0f;
    float v7005 = saturate(v7004);
    float v7006 = mad(asfloat(0x40B2D2D8u), v6995, input.position.x);
    float v7007 = max((saturate((v6981 * v6882))), (v6992 * v6890));
    float v7009 = mad(v7005, v6899, v6673);
    float v7010 = mad(v7005, v6900, v6674);
    float v7011 = mad(v7005, v6903, v6672);
    float v7013 = v6996 ? 0.0f : v7000;
    float v7014 = max(saturate(v7007), v7013);
    float v7016 = mad(asfloat(0x3D897143u), v7006, (asfloat(0x3BBF4590u) * v7002));
    float v7017 = v6996 ? v6994 : 0.0f;
    float v7018 = max(v6921, v7017);
    float v7019 = mad(v7010, v7010, (v7009 * v7009));
    float v7021 = 1.0f / input.uv14.w;
    float v7022 = mad(-10.0f, v7014, 1.0f);
    float v7024 = frac(v7016);
    bool v7025 = v7024 >= 1.0f;
    float v7026 = v7025 ? asfloat(0x3F7FFFFFu) : v7024;
    float v7027 = mad(v7011, v7011, v7019);
    float v7028 = -saturate(v7022);
    float v7029 = mad(v7028, v7018, v7014);
    float v7031 = max(v7027, asfloat(0x00800000u));
    float v7032 = rsqrt(v7031);
    float v7034 = input.uv14.x * v7021;
    bool v7035 = input.uv14.x == 0.0f;
    float v7036 = v7035 ? 0.0f : v7034;
    float v7038 = input.uv14.y * v7021;
    bool v7039 = input.uv14.y == 0.0f;
    float v7040 = v7039 ? 0.0f : v7038;
    float v7041 = frac((asfloat(0x4253EE82u) * v7026));
    bool v7042 = v7041 >= 1.0f;
    float v7043 = v7042 ? asfloat(0x3F7FFFFFu) : v7041;
    float v7044 = v7010 * v7032;
    float v7046 = v7009 * v7032;
    float v7048 = v7011 * v7032;

    // Quad comparisons and normal gradients feed the packed G-buffer fields.
    uint v7050 = QuadReadAcrossX(v6502);
    uint v7051 = QuadReadAcrossX(v5646);
    float v7053 = asfloat(v6502);
    float v7054 = asfloat(v7050) + v7053;
    uint v7056 = v7051 + v5646;
    uint v7057 = QuadReadAcrossY(asuint(v7054));
    uint v7058 = QuadReadAcrossY(v7056);
    float v7060 = v7054 + asfloat(v7057);
    uint v7061 = 0u - v7058;
    bool v7062 = 0.0f < v7060;
    bool v7063 = v7056 != v7061;
    float v7077 = (abs(v7046) + abs(v7044)) + abs(v7048);
    float v7078 = 1.0f / v7077;
    float v7081 = ddx_coarse(v7046);
    float v7083 = ddy_coarse(v7046);
    float v7085 = frameData.Load<float>((1568u + v5474));
    float v7089 = ddx_coarse(v7044);
    float v7092 = ddy_coarse(v7044);
    float v7096 = ddx_coarse(v7048);
    float v7098 = ddy_coarse(v7048);
    float v7099 = mad(v7089, v7089, (v7081 * v7081));
    float v7100 = -v7078;
    float v7101 = v7048 * v7100;
    bool v7102 = v7048 == 0.0f;
    float v7103 = v7102 ? 0.0f : v7101;
    uint v7105 = asuint(saturate(v7103));
    float v7106 = mad(v7092, v7092, (v7083 * v7083));
    float v7107 = v7044 * v7078;
    bool v7108 = v7044 == 0.0f;
    float v7109 = v7108 ? 0.0f : v7107;
    float v7110 = v7046 * v7078;
    bool v7111 = v7046 == 0.0f;
    float v7112 = v7111 ? 0.0f : v7110;
    float v7113 = mad(v7096, v7096, v7099);
    float v7114 = mad(v7098, v7098, v7106);
    bool v7115 = 0.0f <= v7109;
    uint v7117 = v7105 ^ 2147483648u;
    uint v7118 = v7115 ? v7105 : v7117;
    bool v7119 = 0.0f <= v7112;
    float v7123 = mad(v7044, v7078, asfloat(v7118));
    uint v7124 = v7119 ? v7105 : v7117;
    float v7125 = (asfloat(0x3E22F983u) * (v7114 + v7113)) * (v7085 + 1.0f);
    float v7127 = mad(v7046, v7078, asfloat(v7124));
    float v7128 = mad(2047.5f, v7123, 2047.5f);
    float v7130 = mad(2047.5f, v7127, 2047.5f);
    float v7131 = sqrt((min(asfloat(0x3E3851ECu), v7125)));
    float v7132 = v7131 + v6889;

    uint v7153;
    uint v7154;
    if (v7063)
    {
        float v7138 = mad(asfloat(0x3E088889u), v7043, (asfloat(0xBD888889u) + v7053));
        float v7140 = 15.0f * saturate(v7138);
        uint v7143 = (uint(v7140) << 4u) | v5646;
        float v7146 = asfloat(0x3B808081u) * (float((v7143 & 255u)));
        uint v7148 = v7062 ? 27u : 26u;
        float v7149 = asfloat(0x3B808081u) * float(v5646);
        float v7150 = v7062 ? v7146 : v7149;
        v7153 = v7148;
        v7154 = asuint(v7150);
    }
    else
    {
        uint v7134 = v7062 ? v6502 : 0u;
        uint v7135 = v7062 ? 5u : 0u;
        v7153 = v7135;
        v7154 = v7134;
    }
    uint v7155 = uint(v7128);
    uint v7158 = (uint(v7130) << 12u) | v7155;
    uint v7160 = ((v7158 >> 8) & 255u);
    uint v7161 = ((v7158 >> 16) & 255u);
    float v7162 = max(v7029, -1.0f);
    float v7166 = 1.0f - v7132;
    float v7167 = v6934.x * 0.5f;
    float v7169 = min(v7162, 1.0f);
    float v7170 = asfloat(0x3B808081u) * (float((v7155 & 255u)));
    float v7171 = asfloat(0x3B808081u) * float(v7160);
    float v7172 = asfloat(0x3B808081u) * float(v7161);
    float v7173 = saturate(v7166);
    float v7174 = max(v5403, v5386);
    float v7175 = max(v7174, v5404);
    float v7177 = v7040 - input.position.y;
    float v7178 = v7036 - input.position.x;
    float v7179 = v7177 + (v6934.y * 0.5f);
    float2 v7181 = frameData.Load<float2>((1728u + v5474));
    float v7184 = v7181.y - v7181.x;
    float v7185 = v7175 - v7181.x;
    float v7186 = mad(v7043, asfloat(0x3C008081u), asfloat(0xBB808081u));
    float v7187 = 1.0f / v7184;
    uint v7188 = asuint(v7187);
    uint v7189 = 2147483647u & v7188;
    bool v7190 = infiniteBits(v7187);
    uint v7191 = v7190 ? v7189 : v7188;
    float v7192 = 1.0f / (asfloat(0x40384A12u) * v5476.y);
    bool v7193 = 0u != v7153;
    float v7195 = asfloat(v7191) * v7185;
    bool v7196 = v7185 == 0.0f;
    float v7197 = v7196 ? 0.0f : v7195;
    uint v7199 = v7193 ? v7154 : 1056964608u;
    float v7200 = v7178 + v7167;
    float v7201 = -saturate(v7197);
    float v7202 = mad(v7201, v5621, 1.0f);
    float v7203 = v6501 * v7192;
    bool v7204 = v6501 == 0.0f;
    float v7205 = v7204 ? 0.0f : v7203;
    float v7210 = sqrt(v7202);

    // Five MRT exports, including two-component velocity.
    output.rt0.x = v5403;
    output.rt0.y = v5386;
    output.rt0.z = v5404;
    output.rt0.w = (asfloat(0x3B808081u) * float(v7153));
    output.rt1.x = v7173;
    output.rt1.y = v7170;
    output.rt1.z = v7171;
    output.rt1.w = v7172;
    float v7213 = sqrt(abs(v7205));
    float v7215 = 1.0f - v7210;
    float v7216 = sqrt(v7215);
    uint v7217 = 2147483648u & asuint(v7205);
    uint v7218 = 2147483647u & asuint(v7213);
    float v7221 = mad((asfloat((v7217 | v7218))), 0.5f, 0.5f);
    output.rt2.x = v7216;
    output.rt2.y = v7216;
    output.rt2.z = v7216;
    output.rt2.w = asfloat(v7199);
    output.rt3.x = (saturate((saturate(v7221) + v7186)));
    output.rt3.y = (saturate((v7186 + v7169)));
    output.rt3.z = 1.0f;
    output.rt3.w = 1.0f;
    output.velocity.x = v7200;
    output.velocity.y = v7179;
    return output;
}
