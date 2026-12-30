// f507ff49d4aadd4b, mesh. MS_VS_CascadeShadows_draw: rigid things in the cascades.
// BINDS: f212e1a0434510c6
// Build: dxc -T ms_6_6 -E main -HV 2021 -O3 -WX -Qstrip_reflect -Fo f507ff49d4aadd4b.mesh.dxil shaders/native/f507ff49d4aadd4b.mesh.hlsl
#define STREAM t3
#define COMMAND rootRow(3).y
#define ZERO c[4].y
#define SHIFTS rootRow(4).z
#define CAMERA 2
#include "rigid_depth_one.hlsli"
