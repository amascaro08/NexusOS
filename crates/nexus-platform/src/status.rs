//! A background monitor that keeps a [`StatusSnapshot`] of the device fresh for the
//! dashboard's status bar and the guide, and applies system control requests off the
//! UI thread (subprocesses and D-Bus calls can block).

use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use parking_lot::RwLock;
use serde::Serialize;

use crate::SysRoot;
use crate::audio::{self, MixerBackend, Volume};
use crate::detect::{self, SystemInfo};
use crate::display::{self, Backlight};
use crate::network::{self, NetworkStatus};
use crate::perf::{self, PowerProfiles, ProfileGuard, TdpGuard, TdpLimits};
use crate::power::{self, BatteryStatus};

const LOG: &str = "Platform";
const POLL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize)]
pub struct StatusSnapshot {
    pub system: SystemInfo,
    pub battery: Option<BatteryStatus>,
    pub network: Option<NetworkStatus>,
    /// Raw association details stay local; exported history contains no identifiers.
    #[serde(skip)]
    pub wifi_link: Option<crate::nm::WifiLink>,
    pub wifi_history: crate::network::WifiHistory,
    pub volume: Option<Volume>,
    pub backlight: Option<Backlight>,
    pub refresh: crate::refresh::Status,
    pub load: crate::load::Load,
    pub profiles: Option<PowerProfiles>,
    /// steamos-manager's power limit, when available.
    pub tdp: Option<TdpLimits>,
    pub mixer: MixerBackend,
    /// The last control error, for a toast.
    pub last_error: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlatformCommand {
    Refresh,
    SetVolume(f32),
    SetMuted(bool),
    SetBrightness(f32),
    QueryRefresh,
    PreviewRefresh {
        hz: u32,
        match_stream: bool,
    },
    ConfirmRefresh,
    RestoreRefresh,
    /// Switch power profile (remembering the original for [`PlatformCommand::RestoreProfile`]).
    SetProfile(String),
    RestoreProfile,
    /// Set the power limit in watts (remembering the original for [`PlatformCommand::RestoreTdp`]).
    SetTdp(u32),
    RestoreTdp,
    /// Turn Wi-Fi power saving off while streaming (restored by [`PlatformCommand::RestoreWifi`]).
    WifiStreaming,
    RestoreWifi,
    /// Raise the streaming threads' priority through RealtimeKit ([`crate::priority`]).
    BoostStreamThreads,
    RestoreThreadPriority,
}

pub struct PlatformMonitor {
    snapshot: Arc<RwLock<StatusSnapshot>>,
    tx: Option<Sender<PlatformCommand>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PlatformMonitor {
    /// Starts polling. `on_change` is called after each update (repaint request).
    pub fn spawn(root: SysRoot, on_change: Arc<dyn Fn() + Send + Sync>) -> Self {
        let system = detect::detect(&root);
        tracing::info!(target: LOG, ?system, "platform detected");
        let mixer = audio::detect_backend();
        let snapshot = Arc::new(RwLock::new(StatusSnapshot {
            system,
            battery: power::read_battery(&root),
            network: network::read_network(&root),
            wifi_link: None,
            wifi_history: Default::default(),
            volume: None,
            backlight: display::read_backlight(&root),
            refresh: crate::refresh::Status {
                available: crate::refresh::KScreen::available(),
                ..Default::default()
            },
            profiles: None,
            load: Default::default(),
            tdp: None,
            mixer,
            last_error: String::new(),
        }));
        let (tx, rx) = mpsc::channel();
        let shared = Arc::clone(&snapshot);
        let thread = std::thread::Builder::new()
            .name("nexus-platform".into())
            .spawn(move || {
                let mut guard = ProfileGuard::default();
                let mut tdp_guard = TdpGuard::default();
                let mut wifi_guard = crate::wifi::PowerSaveGuard::default();
                let mut refresh_control = crate::refresh::Controller::default();
                let mut priority_guard = crate::priority::PriorityGuard::default();
                // Reuse one connection and the existing slow poll. Never scan the radio
                // or run a subprocess on the render/transport threads for diagnostics.
                let nm = crate::nm::Nm::connect().ok();
                let mut observer = crate::network::WifiObserver::default();
                let started = std::time::Instant::now();
                let mut last_wifi_observation: Option<std::time::Instant> = None;
                let mut load_observer = crate::load::Observer::default();
                let mut last_load: Option<std::time::Instant> = None;
                let mut refresh = |shared: &RwLock<StatusSnapshot>| {
                    let load = if last_load.is_none_or(|at| at.elapsed() >= POLL) {
                        last_load = Some(std::time::Instant::now());
                        Some(load_observer.sample(&root))
                    } else {
                        None
                    };
                    let battery = power::read_battery(&root);
                    let network = network::read_network(&root);
                    let volume = audio::get_volume(mixer);
                    let backlight = display::read_backlight(&root);
                    let profiles = perf::read_profiles();
                    let tdp = perf::read_tdp();
                    let observation = if last_wifi_observation.is_none_or(|at| at.elapsed() >= POLL)
                    {
                        last_wifi_observation = Some(std::time::Instant::now());
                        nm.as_ref().map(|nm| nm.link())
                    } else {
                        None
                    };
                    let mut s = shared.write();
                    if let Some(load) = load {
                        s.load = load;
                    }
                    if let Some(Ok(link)) = &observation {
                        let before = s.wifi_history.clone();
                        s.wifi_history = observer
                            .observe(started.elapsed().as_secs(), link.as_ref())
                            .clone();
                        if s.wifi_history != before {
                            tracing::info!(target: LOG,
                                ap_changes = s.wifi_history.access_point_changes,
                                ipv4_changes = s.wifi_history.ipv4_changes,
                                interruptions = s.wifi_history.interruptions,
                                "Wi-Fi association observation changed (sampled every 5 s)");
                        }
                        s.wifi_link = link.clone();
                    } else if observation.is_some() {
                        s.wifi_link = None; // D-Bus failure is unknown, not a link-loss event.
                    }
                    s.tdp = tdp;
                    s.battery = battery;
                    s.network = network;
                    s.volume = volume;
                    s.backlight = backlight;
                    s.profiles = profiles;
                };
                refresh(&shared);
                on_change();
                loop {
                    let command = match rx.recv_timeout(POLL) {
                        Ok(c) => Some(c),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => break,
                    };
                    let error = match command {
                        None | Some(PlatformCommand::Refresh) => refresh_control.poll().err(),
                        Some(PlatformCommand::QueryRefresh) => refresh_control.query().err(),
                        Some(PlatformCommand::PreviewRefresh { hz, match_stream }) => {
                            refresh_control.preview(hz, match_stream).err()
                        }
                        Some(PlatformCommand::ConfirmRefresh) => refresh_control.confirm().err(),
                        Some(PlatformCommand::RestoreRefresh) => refresh_control.restore().err(),
                        Some(PlatformCommand::SetVolume(v)) => (!audio::set_volume(mixer, v))
                            .then(|| "Volume control unavailable".to_owned()),
                        Some(PlatformCommand::SetMuted(m)) => (!audio::set_muted(mixer, m))
                            .then(|| "Volume control unavailable".to_owned()),
                        Some(PlatformCommand::SetBrightness(f)) => {
                            display::set_brightness(&root, f)
                                .err()
                                .map(|e| e.to_string())
                        }
                        Some(PlatformCommand::SetProfile(p)) => guard.apply(&p).err(),
                        Some(PlatformCommand::RestoreProfile) => {
                            guard.restore();
                            None
                        }
                        Some(PlatformCommand::SetTdp(w)) => tdp_guard.apply(w).err(),
                        Some(PlatformCommand::RestoreTdp) => {
                            tdp_guard.restore();
                            None
                        }
                        Some(PlatformCommand::WifiStreaming) => {
                            wifi_guard.disable();
                            None
                        }
                        Some(PlatformCommand::RestoreWifi) => {
                            wifi_guard.restore();
                            None
                        }
                        Some(PlatformCommand::BoostStreamThreads) => {
                            priority_guard.apply();
                            None
                        }
                        Some(PlatformCommand::RestoreThreadPriority) => {
                            priority_guard.restore();
                            None
                        }
                    };
                    refresh(&shared);
                    shared.write().refresh = refresh_control.status.clone();
                    if let Some(e) = &error {
                        tracing::warn!(target: LOG, "platform control failed: {e}");
                    }
                    shared.write().last_error = error.unwrap_or_default();
                    on_change();
                }
                guard.restore();
                tdp_guard.restore();
                wifi_guard.restore();
                let _ = refresh_control.restore();
                priority_guard.restore();
            })
            .ok();
        Self {
            snapshot,
            tx: Some(tx),
            thread,
        }
    }

    pub fn snapshot(&self) -> StatusSnapshot {
        self.snapshot.read().clone()
    }

    pub fn with<R>(&self, f: impl FnOnce(&StatusSnapshot) -> R) -> R {
        f(&self.snapshot.read())
    }

    pub fn send(&self, command: PlatformCommand) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(command);
        }
    }

    /// Stops the worker, letting it put the power profile and power limit back first.
    /// Waits at most `timeout`.
    pub fn finish(&mut self, timeout: Duration) {
        self.tx = None;
        if let Some(thread) = self.thread.take() {
            let start = std::time::Instant::now();
            while !thread.is_finished() && start.elapsed() < timeout {
                std::thread::sleep(Duration::from_millis(20));
            }
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write;

    #[test]
    fn monitor_publishes_fixture_battery() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "sys/class/power_supply/BAT0/type", "Battery");
        write(r, "sys/class/power_supply/BAT0/capacity", "42");
        write(r, "sys/class/power_supply/BAT0/status", "Discharging");
        let m = PlatformMonitor::spawn(SysRoot::new(r), Arc::new(|| {}));
        assert_eq!(m.snapshot().battery.unwrap().percent, 42);
        m.send(PlatformCommand::Refresh);
    }
}
