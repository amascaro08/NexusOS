// NexusOS — nexus-stream
// Derived from OpenXCloud (https://github.com/shyim/openxcloud, commit 3e42bbc5ac8d76f4febc3a2cd3662d4b533872fe),
// Copyright (C) OpenXCloud contributors; modifications Copyright (C) NexusOS contributors.
// Licensed under GPL-3.0-only. See THIRD_PARTY_NOTICES.md.

//! Streaming runtime: ties the API layer, the WebRTC transport, the media pipeline and the
//! data channels into one session lifecycle. Ports `qt/src/streaming/SignalingOrchestrator`
//! and `NativeMediaPipeline`, plus the decode thread described in docs/archive/PORTING_PLAN.md section 4.

pub mod bitrate;
pub mod cadence;
pub mod decode_thread;
pub mod error;
pub mod orchestrator;
pub mod pipeline;
pub mod startup;

pub use error::{Error, Result};
