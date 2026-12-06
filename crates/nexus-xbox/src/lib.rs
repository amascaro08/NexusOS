// NexusOS — nexus-xbox
// Derived from OpenXCloud (https://github.com/shyim/openxcloud, commit 3e42bbc5ac8d76f4febc3a2cd3662d4b533872fe),
// Copyright (C) OpenXCloud contributors; modifications Copyright (C) NexusOS contributors.
// Licensed under GPL-3.0-only. See THIRD_PARTY_NOTICES.md.

//! HTTP-facing layer: Microsoft/Xbox auth, token storage, xCloud API client,
//! Game Pass catalog hydration and the per-session signaling exchange.

pub mod auth;
pub mod catalog;
pub mod client;
pub mod error;
pub mod session;
pub mod social;
pub mod token_store;
pub mod transport;
pub mod xbl;

pub use error::{Error, Result};
