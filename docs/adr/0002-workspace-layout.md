# ADR 0002 — Workspace layout

**Status:** accepted

The suggested 14-crate layout was adapted to the code's real seams to avoid empty or
artificially split crates:

* Auth, xCloud and xHome share one HTTP transport, token store and session protocol →
  `nexus-xbox` (+ `nexus-stream` for orchestration). A separate `nexus-auth`/`nexus-xhome`/
  `nexus-xcloud` would only re-export.
* Video and audio share one RTP/media pipeline → `nexus-media` (+ `nexus-gpu` for rendering).
* Library providers, settings/user-data persistence and the dashboard are only used by the
  application → modules in `nexus-app` (`providers.rs`, `settings.rs`, `user_data.rs`,
  `ui/nexus`). The provider trait keeps the library extensible (Steam, Epic, GOG, emulators)
  without a crate boundary.
* Genuinely independent concerns get crates: `nexus-platform` (hardware/system),
  `nexus-diagnostics` (redaction, rotation), `nexus-input` (controllers).
