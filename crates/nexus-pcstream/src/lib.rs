// NexusOS — GPL-3.0-only.
//! Native Sunshine/Moonlight-compatible transport. Integration remains experimental.
//! See docs/PC_STREAMING_AUDIT.md for pinned native components and boundaries.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod native;

pub mod identity;

pub mod xml;

pub mod store;

pub mod net;

pub mod client;
