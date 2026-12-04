// NexusOS — GPL-3.0-only.
//! Experimental X11 Steam-window tracking for NexusOS's own Gamescope session.
//! Window observations are not proof of process lifetime or actual presentation.
use parking_lot::Mutex;
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Waiting,
    Window,
    Background,
    NoWindow,
    Returned,
}
#[derive(Debug, Default, Clone, Copy)]
pub struct Status {
    pub app_id: Option<u32>,
    pub phase: Phase,
    generation: u64,
}
impl Status {
    pub fn description(self) -> &'static str {
        match self.phase {
            Phase::Idle => "No local game window is being tracked.",
            Phase::Waiting => {
                "Waiting for a Steam game window. Hold View + Menu for 2 seconds then release to return to NexusOS."
            }
            Phase::Window => "A matching X11 Steam game window is observed.",
            Phase::Background => "Returned to NexusOS. The local game may continue running.",
            Phase::NoWindow => {
                "No supported game window was confirmed. Steam may need setup; process state is unavailable."
            }
            Phase::Returned => {
                "The Steam window is no longer observed. Process state is unavailable."
            }
        }
    }
    pub fn active(self) -> bool {
        matches!(
            self.phase,
            Phase::Waiting | Phase::Window | Phase::Background
        )
    }
    pub fn captures_input(self) -> bool {
        matches!(self.phase, Phase::Waiting | Phase::Window)
    }
}
static STATUS: Mutex<Status> = Mutex::new(Status {
    app_id: None,
    phase: Phase::Idle,
    generation: 0,
});
static REPAINT: Mutex<Option<crate::state::Repaint>> = Mutex::new(None);
pub fn status() -> Status {
    *STATUS.lock()
}
pub fn return_to_shell() {
    let mut status = STATUS.lock();
    if status.active() {
        status.phase = Phase::Background;
        crate::gamescope_focus::local_target(None);
    }
    drop(status);
    if let Some(repaint) = &*REPAINT.lock() {
        repaint();
    }
}
pub fn cancel(generation: u64) {
    let mut status = STATUS.lock();
    if status.generation == generation {
        status.phase = Phase::Returned;
        crate::gamescope_focus::local_target(None);
    }
    drop(status);
    if let Some(repaint) = &*REPAINT.lock() {
        repaint();
    }
}
pub fn available() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("FLATPAK_ID").is_none()
        && (std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_none()
            || (crate::gamescope_focus::wanted()
                && std::env::var_os("NEXUSOS_SESSION").is_some()
                && std::env::var_os("DISPLAY").is_some()))
}
#[cfg(any(target_os = "linux", test))]
#[derive(Default)]
struct Observation {
    first: Option<f64>,
    last_seen: Option<f64>,
}
#[cfg(any(target_os = "linux", test))]
impl Observation {
    fn observe(&mut self, now: f64, seen: bool) -> Option<Phase> {
        if !now.is_finite() {
            return Some(Phase::NoWindow);
        }
        let first = *self.first.get_or_insert(now);
        if seen {
            self.last_seen = Some(now);
            return None;
        }
        if self.last_seen.is_some_and(|last| now - last >= 5.0) {
            return Some(Phase::Returned);
        }
        if self.last_seen.is_none() && now - first >= 60.0 {
            return Some(Phase::NoWindow);
        }
        None
    }
}
/// Start or resume tracking. Desktop sessions use their normal window manager.
pub fn begin(app_id: u32, repaint: crate::state::Repaint) -> Result<u64, String> {
    if app_id == 0 || app_id == crate::gamescope_focus::APP_ID {
        return Err("This app ID cannot be used as a local-game focus target".into());
    }
    if !available() {
        return Err("Local Steam launch currently supports Desktop Mode and NexusOS's own X11 Gaming Mode, outside Flatpak.".into());
    }
    if !crate::gamescope_focus::wanted() {
        return Ok(0);
    }
    #[cfg(target_os = "linux")]
    {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, MapState};
        let (conn, screen) =
            x11rb::connect(None).map_err(|_| "Cannot observe the X11 gaming session")?;
        let root = conn.setup().roots[screen].root;
        let atom = conn
            .intern_atom(false, b"STEAM_GAME")
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?
            .atom;
        let generation = {
            let mut status = STATUS.lock();
            if status.active() && status.app_id != Some(app_id) {
                return Err("Close the current local Steam game before launching another.".into());
            }
            status.generation = status
                .generation
                .checked_add(1)
                .ok_or("Restart NexusOS before another local launch")?;
            status.app_id = Some(app_id);
            status.phase = Phase::Waiting;
            status.generation
        };
        *REPAINT.lock() = Some(repaint.clone());
        let spawned = std::thread::Builder::new()
            .name("nexus-steam-window".into())
            .spawn(move || {
                let started = Instant::now();
                let mut observation = Observation::default();
                loop {
                    let finished = {
                        let status = STATUS.lock();
                        status.generation != generation || !status.active()
                    };
                    if finished {
                        break;
                    }
                    let mut windows = conn
                        .query_tree(root)
                        .ok()
                        .and_then(|request| request.reply().ok())
                        .map_or(Vec::new(), |tree| tree.children);
                    windows.truncate(128);
                    let mut seen = false;
                    // Gamescope's Xwayland game windows are normally direct children. A
                    // bounded descendant traversal also covers simple client reparenting.
                    let mut index = 0;
                    while index < windows.len() && index < 256 {
                        let window = windows[index];
                        index += 1;
                        let id = conn
                            .get_property(false, window, atom, AtomEnum::CARDINAL, 0, 1)
                            .ok()
                            .and_then(|request| request.reply().ok())
                            .and_then(|reply| reply.value32().and_then(|mut values| values.next()));
                        if id == Some(app_id)
                            && conn
                                .get_window_attributes(window)
                                .ok()
                                .and_then(|request| request.reply().ok())
                                .is_some_and(|attrs| attrs.map_state == MapState::VIEWABLE)
                        {
                            seen = true;
                            break;
                        }
                        if index <= 128
                            && windows.len() < 256
                            && let Some(tree) = conn
                                .query_tree(window)
                                .ok()
                                .and_then(|request| request.reply().ok())
                        {
                            let remaining = 256 - windows.len();
                            windows.extend(tree.children.into_iter().take(remaining));
                        }
                    }
                    let terminal = observation.observe(started.elapsed().as_secs_f64(), seen);
                    let changed = {
                        let mut status = STATUS.lock();
                        if status.generation != generation || !status.active() {
                            break;
                        }
                        let previous = status.phase;
                        if let Some(terminal) = terminal {
                            status.phase = terminal;
                            crate::gamescope_focus::local_target(None);
                        } else if seen && status.phase != Phase::Background {
                            status.phase = Phase::Window;
                            crate::gamescope_focus::local_target(Some(app_id));
                        }
                        previous != status.phase
                    };
                    if changed {
                        repaint();
                    }
                    if terminal.is_some() {
                        break;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            });
        if spawned.is_err() {
            cancel(generation);
            return Err("Cannot start local-game window monitoring".into());
        }
        Ok(generation)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app_id, repaint);
        Err("Local Steam launch requires Linux".into())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_window_loss_and_intermediate_loading_are_bounded_and_not_process_claims() {
        let mut o = Observation::default();
        assert_eq!(o.observe(0.0, false), None);
        assert_eq!(o.observe(59.9, false), None);
        assert_eq!(o.observe(60.0, false), Some(Phase::NoWindow));
        let mut o = Observation::default();
        o.observe(0.0, false);
        o.observe(5.0, true);
        assert_eq!(o.observe(9.9, false), None);
        o.observe(10.0, true);
        assert_eq!(o.observe(14.9, false), None);
        assert_eq!(o.observe(15.0, false), Some(Phase::Returned));
    }
    #[test]
    fn only_pending_or_observed_foreground_windows_capture_shell_navigation() {
        for phase in [
            Phase::Idle,
            Phase::Background,
            Phase::NoWindow,
            Phase::Returned,
        ] {
            assert!(
                !Status {
                    phase,
                    ..Default::default()
                }
                .captures_input()
            );
        }
        assert!(
            Status {
                phase: Phase::Waiting,
                ..Default::default()
            }
            .captures_input()
        );
        assert!(
            Status {
                phase: Phase::Window,
                ..Default::default()
            }
            .captures_input()
        );
    }
}
