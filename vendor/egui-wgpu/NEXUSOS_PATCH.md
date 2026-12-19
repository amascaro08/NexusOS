# NexusOS presentation hooks

Base: crates.io `egui-wgpu` 0.37.0, checksum
`0309cbe1febed48af5b974e4bcc424b35e9664863a4d402697147b57a488c864`.
The crate records egui revision `7c0b40402271e8d40cda69f87cf3c2617c2e4382`.
Source and licences: <https://github.com/emilk/egui>, MIT OR Apache-2.0.
The registry crate omitted licence files; the included texts were retrieved from
the upstream repository. Exact-revision raw licence URLs returned 404.

NexusOS changes only native integration hooks in `src/lib.rs` and `src/winit.rs`:

- Optional `SurfaceObserver` with pre-configure (capabilities and mutable request),
  post-configure, real queue-submit and present-request callbacks.
- Hooks default to None. Adapter/device selection, shaders, resources, error
  recovery, queue ordering and rendering remain upstream implementations.
- NexusOS resolves presentation preferences against the real surface capabilities
  before configuring it. Unsupported explicit modes fall back to FIFO. Default
  AutoNoVsync follows wgpu's documented Immediate → Mailbox → FIFO order.
- `SurfaceObserver::should_present` (default `true`) lets NexusOS skip drawing and
  presenting a frame after uploads, so a stream presents once per video frame instead
  of once per UI repaint request.
- Submission/request hooks report CPU call boundaries for the root UI viewport.
  They do not claim video/displayed FPS, compositor feedback or scanout timing.
- Observers must not block or allocate per frame. NexusOS records atomic counters;
  aggregation is sampled at one Hz. Capability updates occur only on configuration.

This narrow patch avoids a second GPU context/surface or reimplementing eframe's
adapter selection merely to inspect an internally owned surface. When upstream
exposes these hooks, remove the Cargo patch and use its API. Keep this version
aligned with eframe and review the small semantic diff on any update.

Vendored source is excluded from the application workspace; application tests,
Linux native smoke/screenshots and release package smoke exercise the integration.
Licence texts ship in AppImage and Flatpak.
