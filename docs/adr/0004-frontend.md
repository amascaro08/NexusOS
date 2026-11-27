# ADR 0004 — Frontend technology: egui/eframe on wgpu

**Status:** accepted

Options evaluated: egui/wgpu, Slint, Tauri (React/TS), Electron.

* **egui/eframe + wgpu** — the video is a wgpu texture drawn in the same frame as the UI with
  a paint callback: no copies through a webview, one GPU context, immediate-mode UI that is
  easy to drive from a controller focus system, small runtime, already proven by the
  OpenXCloud engine (rendering proof: the `--smoke` run and the screenshot test render the
  dashboard and the GPU video path headless in CI).
* Slint — good declarative UI and GPU rendering, but external video texture integration and
  controller focus would need custom work, and the engine's renderer is wgpu already.
* Tauri — video would have to cross into the webview (or overlay a native surface), adding
  latency/compositing complexity; rejected per the "no unnecessary transfers" requirement.
* Electron — rejected (overhead, no compelling reason).

Controller focus is a first-class system (`ui/focus_nav.rs`: every interactive widget
registers; a test fails for any focusable widget the controller cannot reach).
