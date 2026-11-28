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

#[cfg(target_os = "linux")]
fn apply(window: u32) -> Result<(), String> {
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
    let set = |w: u32, prop: u32, values: &[u32]| -> Result<(), String> {
        conn.change_property32(PropMode::REPLACE, w, prop, AtomEnum::CARDINAL, values)
            .map_err(|e| e.to_string())?;
        Ok(())
    };
    set(window, steam_game, &[APP_ID])?;
    set(window, input_focus, &[1])?;
    set(root, baselayer, &[APP_ID])?;
    conn.flush().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn apply(_: u32) -> Result<(), String> {
    Err("unsupported".into())
}

/// Sets the properties now and again shortly after (the window may be mapped late).
pub fn announce(window: u32) {
    let _ = std::thread::Builder::new()
        .name("nexus-gamescope-focus".into())
        .spawn(move || {
            for (i, delay) in [0u64, 500, 2000, 5000].into_iter().enumerate() {
                std::thread::sleep(std::time::Duration::from_millis(delay));
                match apply(window) {
                    Ok(()) if i == 0 => tracing::info!(target: "Shell", "gamescope: NexusOS announced as the focused app (window {window:#x})"),
                    Ok(()) => {}
                    Err(e) => {
                        tracing::warn!(target: "Shell", "gamescope: cannot set focus properties: {e}");
                        return;
                    }
                }
            }
        });
}
