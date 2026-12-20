# Fluxer visual reports, 20 December 2026

Reviewed release `5ec53af6` and the changes through `29c6767d`. No player
captures or logs accompanied these four reports. None is confirmed as native
game behavior. Keep the build, settings export, GPU, driver, scene and time of
day with each comparison. See [visual regression checks](../visual-regression.md).

## Black selfie preview

The confirmed defect affects **boxed texture-to-buffer readbacks**. In
`larp-gpu/src/list.rs`, `read_back` passed the source box to D3D12 but queued
the entire destination footprint for CPU delivery. For an 80×4 RGBA8
footprint and a 2×2 copy, only eight bytes in each of two rows are defined.
The old landing loop copied 320 bytes in each of four rows. Unwritten bytes
could replace valid title data. The fix limits delivery to the copied extent
while retaining full row and slice strides. A null box assumes the full
destination as before. Direct GPU copies bypass that CPU loop.

Record front camera → selfie → front camera and check the saved photo.
If only the live preview fails, trace its RTV, subsequent SRV and any
`CopyResource` or texture-to-texture copy first. Check for
`render target: no recorded view` and `a copy between a stand-in target and
title-format texels skipped`. Those warnings are rate limited. Correlate
resource identities before attributing a failure. A readback explanation
requires a smaller source box, CPU landing and a later consumer of the
overwritten bytes. A tiny exposure readback alone does not establish that.

The automatic discard clear requires pooled storage and a qualifying
undefined discard into shader use. Trace the actual subresource and its last
writer. The asked-view gate and ledger track depth/UAV twins. Investigate
those if a depth dependency goes stale. There is no selfie-specific shader
mapping in the hash-based replacement loader.

## Parking floor lighting

Get the garage, floor, time, a stationary shot and a slow pan. Distinguish
an 8×8 pattern on reflective surfaces from light leaking through walls,
lamp-shadow columns or a whole light switching on and off. Include the
`RT Ultra:` startup lines, GI, reflections, local RT shadow tier and overrides.
The loader repairs degenerate Q3 remaps and `rtultra` handles live roughness
and GI upscaling. Look for `SR_UPSCALE is not retail 1` or a missed reset
hook if a grid appears after changing GI. For columns, inspect the local
shadow ballots in 002e93a6, 0e64f14f, 96ccb14e and dbdbf362. Compare the
shadow mask before composition with the reflection and probe outputs.

`1ba5369` changed streaming priority and cold pipeline retention. The later
probe, temporal GI, shadow-ray and by-hash changes are absent from the
reported release. Compare the same pass and replacement digest on both builds.

## Rear tire flicker

Keep 1440p DLSS Quality, Reflex, depth of field, bike, speed and camera fixed.
Compare FG 3× and off. Retain a high-frame-rate display recording along with
consecutive game frames, since a game capture may omit generated frames.
Include GPU model and `motion vector scale given to Streamline` (render,
vectors, game_scale, mvec_scale, picture), plus any FG pause messages.

FG copies depth and vectors at upscale and normalizes by the active vector
extent. If only interpolated frames fail, inspect tire vectors and occlusion
at the rim. If real frames fail, compare pre-upscale color, depth and vectors.
Missing geometry there warrants checking changing vertex/index ranges,
write-watch refresh and heap bindings. A stable silhouette with a jumping
shadow or reflection warrants checking instance transforms and BLAS updates.
Incompatible update flags or geometry signatures fall back to rebuild.
The later heap-pass lookup and copy memo default cannot explain release
footage. Keep promoted CBV bounds enabled.

## Character shadow grain

Get full-resolution stills and a stationary burst in direct sun and under a
single lamp. Include internal render size, directional and local shadow
settings, RR status and any `raw shadows:`, `sun shadows:` or `lamp shadows:`
messages. The raw path is opt-in and requires active RR. Verify the selected
chain before blaming it for grain that persists with RR disabled.

Compare the trace mask, filtered mask and final composite. Fine temporal
noise in the trace alone can be sampling noise. Persistent columns or
tile boundaries after filtering point to coverage or atlas addressing.
Grain confined to fading hair or clothing calls for checking the dithered
material and quad-mask variant. The translator already applies rounded
point sampling to listed atlas programs and retains fast-scan group
barriers. VRAM capacity alone does not identify the selected shadow pass.
