// 14b229d6926f3e6b, mesh. MS_VS_Transform_PositionOnly: as 30332cf87c4e0eae, for matrices without a fourth column.
// BINDS: a2af628919d3acf1
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo 14b229d6926f3e6b.mesh.dxil shaders/native/14b229d6926f3e6b.mesh.hlsl
#define STREAM t3
#define COMMAND rootRow(3).y
#define ZERO c[4].y
#define SHIFTS rootRow(4).z
#define CAMERA 5
#include "rigid_depth_one.hlsli"
