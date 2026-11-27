# ADR 0001 — Build on OpenXCloud's GPL-3.0 native engine

**Status:** accepted (2026-11-27)

## Context

NexusOS needs a native (non-browser) Xbox Cloud Gaming and Remote Play client in Rust:
Microsoft/Xbox authentication, GSSV session signalling, WebRTC with Xbox's data-channel
protocols, H.264/Opus, controller input. Reference implementations studied:

* **OpenXCloud** (GPL-3.0-only, Rust, ~60k lines): complete native xCloud client with
  webrtc-rs, FFmpeg/VA-API, wgpu + FSR, input, keyring token store and extensive tests. Its
  API layer and orchestrator already model `StreamKind::Home` (xHome).
* **Greenlight**, **XStreaming Desktop** (MIT, TypeScript/Electron): browser WebRTC; useful
  as protocol references for xHome, SmartGlass power commands and Teredo ICE.
* **XStreaming** (AGPL-3.0) and **greenlight-native** (no licence): read only.

## Decision

Fork OpenXCloud's crates into the NexusOS workspace (renamed `nexus-*`, provenance headers,
attribution in THIRD_PARTY_NOTICES), license NexusOS **GPL-3.0-only**, and build NexusOS's
own shell, Remote Play integration, platform layer, packaging and Bazzite integration on top.
No code is copied from the other projects.

## Consequences

* A working, tested native streaming engine from day one; Remote Play reuses it.
* NexusOS must stay GPL-3.0-only and ship corresponding source (GitHub repository and tags).
* NexusOS owns the fork: upstream fixes are merged manually; the pinned research commit is
  `3e42bbc5ac8d76f4febc3a2cd3662d4b533872fe`.
