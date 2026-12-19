// NexusOS — nexus-input
// Derived from OpenXCloud (https://github.com/shyim/openxcloud, commit 3e42bbc5ac8d76f4febc3a2cd3662d4b533872fe),
// Copyright (C) OpenXCloud contributors; modifications Copyright (C) NexusOS contributors.
// Licensed under GPL-3.0-only. See THIRD_PARTY_NOTICES.md.

//! Controller and keyboard input for the stream: samples a physical gamepad (GameController on macOS, gilrs elsewhere) and a
//! keyboard virtual controller into the protocol's `InputQueue`. Ports
//! `qt/src/app/GamepadInputSource.{h,cpp}`, `NativeGamepad.{h,mm}` and the key table in
//! `qt/qml/StreamView.qml`.

/// Mouse and keyboard play (lives in nexus-proto so the iOS engine shares it).
pub use nexus_proto::input::mkb;
pub mod gyro;
pub mod native;
pub mod pc;
pub mod poller;
pub mod source;
pub mod system_buttons;
pub mod system_gestures;
