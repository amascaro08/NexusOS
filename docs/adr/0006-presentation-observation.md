# ADR 0006 — Observe the existing presentation integration

Status: accepted, 2026-12-03.

egui-wgpu 0.37 owns the native surface internally. Its public surface configuration
reports the request, while creating a second surface could disturb platform surface
ownership and replacing adapter selection could change the working GPU path.

Keep the current egui/wgpu architecture and pin the same egui-wgpu source locally
with optional observer hooks. NexusOS queries capabilities at configuration, resolves
safe concrete presentation modes, and observes CPU queue-submit/present-request
boundaries. No shader/device/decoder replacement or compositor timing inference is
introduced. Default hooks are absent for other users of the crate.

Original source provenance, licences, exact patch scope and removal policy live in
`vendor/egui-wgpu/NEXUSOS_PATCH.md`. Experimental decode paths remain separately
gated. Actual compositor/display feedback remains unavailable where the active
X11/eframe path does not expose a trustworthy per-surface presentation event.
