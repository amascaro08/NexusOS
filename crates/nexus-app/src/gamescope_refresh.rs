// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! Opt-in: run the screen at 60 Hz while a stream plays in the NexusOS Gaming Mode
//! session.
//!
//! Streams arrive at 60 frames per second (or 30). On a 120 Hz panel such as the ROG
//! Ally's, the screen then shows each frame for one or three refreshes in an uneven
//! pattern whenever arrival drifts, and the display runs faster than it needs to. Steam
//! offers a refresh slider for this in Gaming Mode; without Steam (the NexusOS session)
//! nothing does. gamescope reads the wanted refresh rate for the focused app from the
//! root window's `GAMESCOPE_DYNAMIC_REFRESH` property (the property Steam and
//! OpenGamepadUI set); 0 clears it. Only used inside gamescope when Steam did not launch
//! NexusOS: under Steam, Steam owns that property and its slider already does this.

/// The refresh rate asked for while streaming.
pub const STREAM_HZ: u32 = 60;

/// Whether NexusOS may set the refresh rate itself (NexusOS session, not under Steam).
pub fn available() -> bool {
    crate::gamescope_focus::wanted()
}

/// Asks gamescope for `hz` (0 = back to the display's own rate). Runs on a short-lived
/// thread so the UI never waits on the X server.
pub fn request(hz: u32) {
    if !available() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("nexus-refresh".into())
        .spawn(move || match set(hz) {
            Ok(()) => tracing::info!(target: "Shell", "gamescope: refresh rate request {hz} Hz (0 = display default)"),
            Err(e) => tracing::warn!(target: "Shell", "gamescope: refresh rate request failed: {e}"),
        });
}

#[cfg(target_os = "linux")]
fn set(hz: u32) -> Result<(), String> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
    use x11rb::wrapper::ConnectionExt as _;

    let (conn, screen) = x11rb::connect(None).map_err(|e| e.to_string())?;
    let root = conn.setup().roots[screen].root;
    let atom = conn
        .intern_atom(false, b"GAMESCOPE_DYNAMIC_REFRESH")
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?
        .atom;
    if hz == 0 {
        conn.delete_property(root, atom)
            .map_err(|e| e.to_string())?;
    } else {
        conn.change_property32(PropMode::REPLACE, root, atom, AtomEnum::CARDINAL, &[hz])
            .map_err(|e| e.to_string())?;
    }
    conn.flush().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn set(_hz: u32) -> Result<(), String> {
    Err("only on Linux".into())
}
