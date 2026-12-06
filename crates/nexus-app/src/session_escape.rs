// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! Emergency exit for the NexusOS Gaming Mode session.
//!
//! When NexusOS replaces Steam in Gaming Mode and something goes wrong with the picture
//! (a black screen), the controller still works. Holding **View + Menu for 5 seconds**
//! asks `nexusos-session` to start Steam and exits — no screen or keyboard needed. The
//! check runs on its own thread so it works even when the window never draws.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use nexus_input::source::NativeGamepadSample;
use nexus_proto::input::models::GamepadButtons;

pub const HOLD: Duration = Duration::from_secs(5);

/// Whether the chord is held in `sample`.
pub fn chord_held(sample: &NativeGamepadSample) -> bool {
    sample.connected
        && sample
            .state
            .buttons
            .contains(GamepadButtons::VIEW | GamepadButtons::MENU)
}

fn request_file() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| directories::UserDirs::new().map(|u| u.home_dir().join(".local/state")))
        .map(|d| d.join("nexusos/session-request"))
}

/// Starts the watcher thread.
pub fn spawn(sample: impl Fn() -> NativeGamepadSample + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("nexus-session-escape".into())
        .spawn(move || {
            tracing::info!(target: "Shell", "NexusOS session: hold View + Menu for 5 s to return to Steam");
            let mut since: Option<Instant> = None;
            let mut returned = false;
            loop {
                std::thread::sleep(Duration::from_millis(100));
                if chord_held(&sample()) {
                    let start = *since.get_or_insert_with(Instant::now);
                    if !returned && start.elapsed() >= Duration::from_secs(2) && crate::local_game::status().captures_input() {
                        crate::local_game::return_to_shell(); returned = true;
                    }
                    if start.elapsed() >= HOLD {
                        tracing::warn!(target: "Shell", "View + Menu held: returning to Steam");
                        if let Some(f) = request_file() {
                            if let Some(dir) = f.parent() {
                                let _ = std::fs::create_dir_all(dir);
                            }
                            let _ = std::fs::write(f, "steam");
                        }
                        // The session wrapper starts Steam once NexusOS has exited.
                        // A deliberate exit, not a crash.
                        crate::run_marker::finish();
                        std::process::exit(0);
                    }
                } else {
                    since = None; returned = false;
                }
            }
        });
}
