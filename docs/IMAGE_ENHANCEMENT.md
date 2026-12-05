# Local image choices and research

## Implemented for v0.5

Display settings add three explicit, reversible presets for the existing renderer:

| Choice | Local processing request |
| --- | --- |
| Native | Bypass spatial upscaling; the display still fits the picture to its area |
| FSR gentle | FSR 1.0, target up to 1080p, RCAS sharpness 1.0 stops |
| FSR crisp | FSR 1.0, target up to 1440p, RCAS sharpness 0.5 stops |

Existing image settings remain unchanged until a preset is chosen. Other combinations
are Custom and remain adjustable in Advanced settings. FSR runs only when the source
is smaller than the target; these choices never downscale a larger source or change
stream resolution/bitrate, decoder, colour conversion or TDP. Existing RCAS noise
damping remains enabled. No new deblocking, temporal reconstruction or compression
cleanup algorithm is claimed.

Native removes the FSR compute passes. How much that changes total system power or
visible image quality must be measured on the Ally. The renderer already exposes GPU
stage timestamps where supported; unavailable timings must not be treated as measured
zero cost. Compare identical scenes, display brightness/refresh, source quality and
power mode, then record GPU timings and stable battery discharge. No automatic image
quality reduction or GPU-budget claim is introduced by these manual presets.

## Frame interpolation investigation — not implemented

Reviewed 2026-12-05 against AMD's current [FSR frame-generation API](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/blob/main/Kits/FidelityFX/docs/techniques/frame-interpolation-api.md)
and [component licence inventory](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/blob/main/docs/license.md).
The documented integration expects engine depth/motion/camera inputs and dedicated
presentation/resource handling. NexusOS receives decoded pictures and transport
metadata, without those engine buffers. This makes the documented API unsuitable as
a drop-in streaming feature (engineering inference from our media contract and the
API requirements). The current SDK has component-specific licensing; sample licensing
does not establish blanket permission to incorporate every SDK component.

A future image-only optical-flow experiment would need separate WGSL/Vulkan
integration, bounded retained frames, scene/HUD handling, measured GPU/memory/power
cost, a deadline/fallback policy and independent source/generated/display counters.
Waiting for a second source frame would also need explicit latency measurement.
No such experiment is enabled or shown as an inactive placeholder in v0.5. Native
60-FPS playback remains the baseline. Generated pictures would not increase the
remote game's simulation rate. No new SDK source or dependency is incorporated here.
