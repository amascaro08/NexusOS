// NexusOS — nexus-webrtc
// Derived from OpenXCloud (https://github.com/shyim/openxcloud, commit 3e42bbc5ac8d76f4febc3a2cd3662d4b533872fe),
// Copyright (C) OpenXCloud contributors; modifications Copyright (C) NexusOS contributors.
// Licensed under GPL-3.0-only. See THIRD_PARTY_NOTICES.md.

//! WebRTC transport abstraction and the portable webrtc-rs implementation.
//! Ports `qt/src/streaming/WebRtcBridge.h` (as the [`Transport`] trait) and
//! `LibPeerWebRtcBridge.{h,cpp}` (as [`native::WebRtcTransport`]).

pub mod error;
pub mod fake;
mod feedback;
pub mod native;
mod network_timing;
mod sink;
pub use sink::ConfigurableMediaSink;
pub mod null;
mod runtime;
pub mod transport;

pub use error::{Error, Result};
pub use transport::{MediaSink, RtcpSender, Transport, TransportEvent, now_ms};

/// RTP packets that reached this device but were discarded inside the WebRTC stack
/// because a track's queue was full (process lifetime). See `vendor/webrtc/NEXUSOS_PATCH.md`.
/// Always 0 without the `vendored-webrtc` feature (the crates.io copy has no counter).
pub fn packets_discarded_in_app() -> u64 {
    #[cfg(feature = "vendored-webrtc")]
    {
        webrtc::nexus::TRACK_PACKETS_DISCARDED.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(not(feature = "vendored-webrtc"))]
    {
        0
    }
}
