// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! Make gamescope show NexusOS when it replaces Steam in Gaming Mode.
//!
//! Bazzite's Gaming Mode runs gamescope in Steam integration mode: it composites the
//! window(s) whose `STEAM_GAME` app id is listed in the root window's
//! `GAMESCOPECTRL_BASELAYER_APPID`, a list Steam normally maintains. Without Steam nobody
//! sets it, so the screen stays black while NexusOS runs (exactly what the first NexusOS
//! session test showed). This sets both properties the way OpenGamepadUI does. It only
//! runs inside gamescope when Steam did not launch NexusOS: under Steam, Steam owns them.

/// The app id NexusOS announces (any non-zero id works; this is OpenGamepadUI's
/// convention for a frontend that replaces Steam).
pub const APP_ID: u32 = 769;

/// Whether this process should manage gamescope focus itself.
pub fn wanted() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_some()
        && !crate::steam_launch::launched_by_steam()
}

/// The X11 window id behind `handle`, if it is an X11 window.
pub fn x11_window(handle: &impl raw_window_handle::HasWindowHandle) -> Option<u32> {
    match handle.window_handle().ok()?.as_raw() {
        raw_window_handle::RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
        raw_window_handle::RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

/// Keeps the focus properties set for the life of the process. gamescope only shows
/// NexusOS while they are there, and on a cold boot the window can be mapped late or the
/// properties reset by the session's start-up, which left the screen black although
/// NexusOS ran (menu sounds played). Checked every second for the first minute, then every
/// 3 s; re-applied (and logged) whenever they differ.
#[cfg(target_os = "linux")]
fn keep(window: u32) -> Result<(), String> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
    use x11rb::wrapper::ConnectionExt as _;

    let (conn, screen) = x11rb::connect(None).map_err(|e| e.to_string())?;
    let root = conn.setup().roots[screen].root;
    let atom = |name: &str| -> Result<u32, String> {
        Ok(conn
            .intern_atom(false, name.as_bytes())
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?
            .atom)
    };
    let steam_game = atom("STEAM_GAME")?;
    let input_focus = atom("STEAM_INPUT_FOCUS")?;
    let baselayer = atom("GAMESCOPECTRL_BASELAYER_APPID")?;
    let read = |w: u32, prop: u32| -> Option<Vec<u32>> {
        let reply = conn
            .get_property(false, w, prop, AtomEnum::CARDINAL, 0, 16)
            .ok()?
            .reply()
            .ok()?;
        Some(reply.value32()?.collect())
    };
    let set = |w: u32, prop: u32, values: &[u32]| -> Result<(), String> {
        conn.change_property32(PropMode::REPLACE, w, prop, AtomEnum::CARDINAL, values)
            .map_err(|e| e.to_string())?;
        Ok(())
    };
    let started = std::time::Instant::now();
    let mut first = true;
    loop {
        let wanted = [
            (window, steam_game, APP_ID),
            (window, input_focus, 1),
            (root, baselayer, APP_ID),
        ];
        let mut fixed = false;
        for (w, prop, value) in wanted {
            if read(w, prop).as_deref() != Some(&[value][..]) {
                set(w, prop, &[value])?;
                fixed = true;
            }
        }
        if fixed {
            conn.flush().map_err(|e| e.to_string())?;
            if first {
                tracing::info!(target: "Shell", "gamescope: NexusOS announced as the focused app (window {window:#x})");
            } else {
                tracing::info!(target: "Shell", "gamescope: focus properties were reset; set them again");
            }
        }
        first = false;
        let pause = if started.elapsed().as_secs() < 60 {
            1
        } else {
            3
        };
        std::thread::sleep(std::time::Duration::from_secs(pause));
    }
}

#[cfg(not(target_os = "linux"))]
fn keep(_: u32) -> Result<(), String> {
    Err("unsupported".into())
}

/// Sets the properties now and keeps them set (see [`keep`]).
pub fn announce(window: u32) {
    let _ = std::thread::Builder::new()
        .name("nexus-gamescope-focus".into())
        .spawn(move || {
            if let Err(e) = keep(window) {
                tracing::warn!(target: "Shell", "gamescope: cannot set focus properties: {e}");
            }
        });
}
