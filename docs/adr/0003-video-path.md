# ADR 0003 — Video path and FFmpeg build

**Status:** accepted

* H.264 decoding uses FFmpeg's decoder with the VA-API hwaccel (AMD Mesa `radeonsi` on the
  ROG Ally), with automatic software fallback.
* Release builds link a **minimal static FFmpeg** (n7.1.2; H.264 decoder/parser, VA-API,
  swscale; LGPL; no GPL/nonfree parts) built by `scripts/build-ffmpeg.sh`. The binary depends
  dynamically only on glibc, libva, libdrm, libudev and alsa-lib — all present on Bazzite —
  so the host's VA-API driver is always used and no codec stack is bundled.
* VA-API surfaces are currently downloaded to NV12 (`av_hwframe_transfer_data`) and uploaded
  to wgpu. Zero-copy (DMA-BUF import into wgpu/Vulkan) is deferred: wgpu has no stable
  external-memory import API; doing it via `wgpu-hal` + `VK_EXT_external_memory_dma_buf`
  is planned for Milestone 5 once measured on hardware. At 1080p60 the copy is ~3 MB/frame.
* Rendering uses `desired_maximum_frame_latency = 1` and `Immediate` presentation by default
  (tearing is preferable to latency inside gamescope, which can still vsync).

## Implementation update — 2026-12-01

The original "deferred" description above is historical. Experimental opt-in DMA-BUF
export/import now exists with fallback to the working NV12 copy path. Original Ally
acceptance remains pending; it is not the stable default. The presentation request is
now `AutoNoVsync` by default (FIFO is selectable), with desired maximum frame latency 1.
The requested mode is not proof of the effective compositor/display behaviour.
