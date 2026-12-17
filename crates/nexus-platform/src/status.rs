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
/// While a stream plays, only what the adaptive power policy needs stays on the 5 s
/// beat (it wants battery and load newer than 12.5 s). Everything else waits: battery
/// and thermal reads go through ACPI firmware on handhelds and can stall a core, the
/// profile and power-limit reads open D-Bus connections, and the volume read spawns a
/// process. iOS does none of this, and Linux streams stutter at random moments.
const STREAM_POLL_ADAPTIVE: Duration = Duration::from_secs(10);
const STREAM_POLL: Duration = Duration::from_secs(30);
/// A refresh slower than this is logged with the time each part took.
const SLOW_REFRESH: Duration = Duration::from_millis(15);

const MODE_IDLE: u8 = 0;
const MODE_STREAMING: u8 = 1;
const MODE_STREAMING_ADAPTIVE: u8 = 2;

fn poll_interval(mode: u8) -> Duration {
    match mode {
        MODE_STREAMING => STREAM_POLL,
        MODE_STREAMING_ADAPTIVE => STREAM_POLL_ADAPTIVE,
        _ => POLL,
    }
}

/// Runs `f` and adds how long it took, in milliseconds, to `parts`.
fn timed<T>(parts: &mut Vec<(&'static str, f64)>, name: &'static str, f: impl FnOnce() -> T) -> T {
    let start = std::time::Instant::now();
    let value = f();
    parts.push((name, start.elapsed().as_secs_f64() * 1000.0));
    value
}

fn describe_parts(parts: &[(&'static str, f64)]) -> String {
    parts
        .iter()
        .map(|(name, ms)| format!("{name} {ms:.1} ms"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Clone, Copy)]
pub struct PowerAck {
    pub requested_at: std::time::Instant,
    pub watts: u32,
    pub accepted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusSnapshot {
    pub system: SystemInfo,
    pub battery: Option<BatteryStatus>,
    /// Local UI-only observation; do not extend existing exported telemetry.
    #[serde(skip)]
    pub battery_discharge: crate::discharge::Observation,
    #[serde(skip)]
    pub battery_sampled_at: Option<std::time::Instant>,
    pub network: Option<NetworkStatus>,
    /// Raw association details stay local; exported history contains no identifiers.
    #[serde(skip)]
    pub wifi_link: Option<crate::nm::WifiLink>,
    pub wifi_history: crate::network::WifiHistory,
    pub volume: Option<Volume>,
    pub backlight: Option<Backlight>,
    pub refresh: crate::refresh::Status,
    pub load: crate::load::Load,
    #[serde(skip)]
    pub load_sampled_at: Option<std::time::Instant>,
    pub profiles: Option<PowerProfiles>,
    /// steamos-manager's power limit, when available.
    pub tdp: Option<TdpLimits>,
    #[serde(skip)]
    pub power_ack: Option<PowerAck>,
    pub mixer: MixerBackend,
    /// The last control error, for a toast.
    pub last_error: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlatformCommand {
    Refresh,
    ResetBatteryObservation,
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
    AdaptiveTdp {
        expected: u32,
        watts: u32,
        requested_at: std::time::Instant,
    },
    RestoreTdp,
    /// Turn Wi-Fi power saving off while streaming (restored by [`PlatformCommand::RestoreWifi`]).
    WifiStreaming,
    RestoreWifi,
    /// Raise the streaming threads' priority through RealtimeKit ([`crate::priority`]).
    BoostStreamThreads,
    RestoreThreadPriority,
}

fn resets_battery(command: &PlatformCommand) -> bool {
    matches!(
        command,
        PlatformCommand::ResetBatteryObservation
            | PlatformCommand::SetProfile(_)
            | PlatformCommand::RestoreProfile
            | PlatformCommand::SetTdp(_)
            | PlatformCommand::AdaptiveTdp { .. }
            | PlatformCommand::RestoreTdp
            | PlatformCommand::SetBrightness(_)
            | PlatformCommand::PreviewRefresh { .. }
            | PlatformCommand::RestoreRefresh
            | PlatformCommand::SetVolume(_)
            | PlatformCommand::SetMuted(_)
    )
}

fn publish_battery(
    snapshot: &mut StatusSnapshot,
    invalidated: &std::sync::atomic::AtomicBool,
    reset: bool,
    battery: Option<BatteryStatus>,
    observation: crate::discharge::Observation,
    sampled_at: std::time::Instant,
) {
    if reset || !invalidated.load(std::sync::atomic::Ordering::Acquire) {
        snapshot.battery = battery;
        snapshot.battery_discharge = observation;
        snapshot.battery_sampled_at = Some(sampled_at);
        if reset {
            invalidated.store(false, std::sync::atomic::Ordering::Release);
        }
    }
}

pub struct PlatformMonitor {
    battery_invalidated: Arc<std::sync::atomic::AtomicBool>,
    stream_mode: Arc<std::sync::atomic::AtomicU8>,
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
            battery_discharge: Default::default(),
            battery_sampled_at: None,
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
            load_sampled_at: None,
            tdp: None,
            power_ack: None,
            mixer,
            last_error: String::new(),
        }));
        let battery_invalidated = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let invalidated = Arc::clone(&battery_invalidated);
        let stream_mode = Arc::new(std::sync::atomic::AtomicU8::new(MODE_IDLE));
        let mode = Arc::clone(&stream_mode);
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
                let mut discharge = crate::discharge::Tracker::default();
                let mut refresh = |shared: &RwLock<StatusSnapshot>,
                                   reset_battery: bool,
                                   battery_only: bool,
                                   streaming: u8| {
                        // Streaming: a timer refresh reads only what the power policy
                        // needs; a command (volume, brightness, profile) still refreshes all.
                        let light = streaming != MODE_IDLE;
                        let needs_power = light && streaming == MODE_STREAMING_ADAPTIVE;
                        let refresh_started = std::time::Instant::now();
                        let mut parts: Vec<(&'static str, f64)> = Vec::with_capacity(8);
                        if reset_battery {
                            discharge.reset();
                        }
                        let battery = timed(&mut parts, "battery", || power::read_battery(&root));
                        let battery_sampled_at = std::time::Instant::now();
                        let battery_discharge =
                            discharge.observe(started.elapsed().as_secs_f64(), battery.as_ref());
                        if battery_only {
                            let mut s = shared.write();
                            publish_battery(
                                &mut s,
                                &invalidated,
                                true,
                                battery,
                                battery_discharge,
                                battery_sampled_at,
                            );
                            return;
                        }
                        let load = if last_load.is_none_or(|at| at.elapsed() >= POLL) {
                            last_load = Some(std::time::Instant::now());
                            Some(timed(&mut parts, "load", || load_observer.sample(&root)))
                        } else {
                            None
                        };
                        let network = timed(&mut parts, "network", || network::read_network(&root));
                        let volume = (!light).then(|| timed(&mut parts, "volume", || audio::get_volume(mixer)));
                        let backlight = (!light).then(|| timed(&mut parts, "backlight", || display::read_backlight(&root)));
                        let profiles = (!light).then(|| timed(&mut parts, "profiles", perf::read_profiles));
                        let tdp = (!light || needs_power).then(|| timed(&mut parts, "power limit", perf::read_tdp));
                        let observation =
                            if last_wifi_observation.is_none_or(|at| at.elapsed() >= POLL) {
                                last_wifi_observation = Some(std::time::Instant::now());
                                nm.as_ref().map(|nm| timed(&mut parts, "wifi link", || nm.link()))
                            } else {
                                None
                            };
                        let took = refresh_started.elapsed();
                        if took >= SLOW_REFRESH {
                            tracing::warn!(target: LOG,
                                took_ms = took.as_secs_f64() * 1000.0,
                                streaming = light,
                                "slow system status read: {}", describe_parts(&parts));
                        }
                        let mut s = shared.write();
                        if let Some(load) = load {
                            s.load = load;
                            s.load_sampled_at = last_load;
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
                        if let Some(tdp) = tdp {
                            s.tdp = tdp;
                        }
                        publish_battery(
                            &mut s,
                            &invalidated,
                            reset_battery,
                            battery,
                            battery_discharge,
                            battery_sampled_at,
                        );
                        s.network = network;
                        if let Some(volume) = volume {
                            s.volume = volume;
                        }
                        if let Some(backlight) = backlight {
                            s.backlight = backlight;
                        }
                        if let Some(profiles) = profiles {
                            s.profiles = profiles;
                        }
                    };
                refresh(&shared, false, false, MODE_IDLE);
                on_change();
                let mut last_mode = MODE_IDLE;
                loop {
                    let streaming = mode.load(std::sync::atomic::Ordering::Acquire);
                    if streaming != last_mode {
                        tracing::info!(target: LOG,
                            interval_s = poll_interval(streaming).as_secs(),
                            "system status reads every {} s{}", poll_interval(streaming).as_secs(),
                            if streaming == MODE_IDLE { "" } else { " while streaming (volume, brightness and profile only on request)" });
                        last_mode = streaming;
                    }
                    let command = match rx.recv_timeout(poll_interval(streaming)) {
                        Ok(c) => Some(c),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => break,
                    };
                    let command_was_timer = command.is_none();
                    let reset_battery = command.as_ref().is_some_and(resets_battery);
                    let battery_only = command == Some(PlatformCommand::ResetBatteryObservation);
                    let power_request = match command.as_ref() { Some(PlatformCommand::AdaptiveTdp { watts, requested_at, .. }) => Some((*watts, *requested_at)), _ => None };
                    let error = match command {
                        None | Some(PlatformCommand::Refresh) => refresh_control.poll().err(),
                        Some(PlatformCommand::ResetBatteryObservation) => None,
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
                        Some(PlatformCommand::AdaptiveTdp {
                            expected,
                            watts,
                            requested_at,
                        }) => {
                            if watts < expected && requested_at.elapsed() > Duration::from_secs(10) {
                                Some("Adaptive command expired; no power change applied".into())
                            } else if watts > expected {
                                let thermal = crate::load::Observer::default().sample(&root).highest_thermal_zone_celsius;
                                if thermal.is_some_and(|t| t.is_finite() && t < 85.0) { tdp_guard.restore_step(expected, watts).err() }
                                else { Some("Adaptive restore deferred: fresh thermal evidence is unavailable or hot".into()) }
                            } else {
                                tdp_guard.apply_if(expected, watts).err()
                            }
                        }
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
                    // A command always gets a full refresh so its result shows at once.
                    let streaming = if command_was_timer { mode.load(std::sync::atomic::Ordering::Acquire) } else { MODE_IDLE };
                    refresh(&shared, reset_battery, battery_only, streaming);
                    if let Some((watts, requested_at)) = power_request {
                        shared.write().power_ack = Some(PowerAck { requested_at, watts, accepted: error.is_none() });
                    }
                    shared.write().refresh = refresh_control.status.clone();
                    if let Some(e) = &error {
                        tracing::warn!(target: LOG, "platform control failed: {e}");
                    }
                    if !battery_only {
                        shared.write().last_error = error.unwrap_or_default();
                    }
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
            battery_invalidated,
            stream_mode,
            snapshot,
            tx: Some(tx),
            thread,
        }
    }

    /// Tells the monitor whether a stream is playing, so it can stay out of the way.
    /// `adaptive` keeps battery, load and the power limit fresh for adaptive power.
    pub fn set_streaming(&self, streaming: bool, adaptive: bool) {
        let mode = match (streaming, adaptive) {
            (false, _) => MODE_IDLE,
            (true, false) => MODE_STREAMING,
            (true, true) => MODE_STREAMING_ADAPTIVE,
        };
        self.stream_mode
            .store(mode, std::sync::atomic::Ordering::Release);
    }

    pub fn snapshot(&self) -> StatusSnapshot {
        self.snapshot.read().clone()
    }

    pub fn with<R>(&self, f: impl FnOnce(&StatusSnapshot) -> R) -> R {
        f(&self.snapshot.read())
    }

    pub fn send(&self, command: PlatformCommand) {
        if resets_battery(&command) {
            // An in-flight full refresh must not republish an old estimate after reset.
            self.battery_invalidated
                .store(true, std::sync::atomic::Ordering::Release);
            let mut snapshot = self.snapshot.write();
            snapshot.battery_discharge = Default::default();
            snapshot.battery_sampled_at = None;
        }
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
    fn streaming_slows_the_status_reads() {
        assert_eq!(poll_interval(MODE_IDLE), POLL);
        // Adaptive power needs battery and load newer than 12.5 s.
        assert!(poll_interval(MODE_STREAMING_ADAPTIVE) < Duration::from_millis(12_500));
        assert!(poll_interval(MODE_STREAMING) >= Duration::from_secs(30));
    }

    #[test]
    fn slow_reads_name_each_part() {
        let mut parts = Vec::new();
        let value = timed(&mut parts, "battery", || 7);
        assert_eq!(value, 7);
        parts.push(("volume", 41.25));
        let text = describe_parts(&parts);
        assert!(text.starts_with("battery "), "{text}");
        assert!(
            text.ends_with("volume 41.2 ms") || text.ends_with("volume 41.3 ms"),
            "{text}"
        );
    }

    #[test]
    fn reset_blocks_in_flight_battery_publication_and_does_not_extend_serialized_telemetry() {
        let dir = tempfile::tempdir().unwrap();
        let root = SysRoot::new(dir.path());
        let snapshot = StatusSnapshot {
            system: detect::detect(&root),
            battery: None,
            battery_discharge: Default::default(),
            battery_sampled_at: None,
            network: None,
            wifi_link: None,
            wifi_history: Default::default(),
            volume: None,
            backlight: None,
            refresh: Default::default(),
            profiles: None,
            load: Default::default(),
            load_sampled_at: None,
            tdp: None,
            power_ack: None,
            mixer: MixerBackend::None,
            last_error: "keep control error".into(),
        };
        let monitor = PlatformMonitor {
            snapshot: Arc::new(RwLock::new(snapshot)),
            battery_invalidated: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            stream_mode: Arc::new(std::sync::atomic::AtomicU8::new(MODE_IDLE)),
            tx: None,
            thread: None,
        };
        let b = BatteryStatus {
            percent: 50,
            state: power::ChargeState::Discharging,
            power_watts: Some(10.0),
            ac_online: Some(false),
            remaining_energy_wh: Some(20.0),
        };
        let ready = crate::discharge::Observation {
            state: crate::discharge::State::Estimate,
            samples: 13,
            seconds: 60.0,
            mean_watts: Some(10.0),
            min_watts: Some(10.0),
            max_watts: Some(10.0),
            remaining_minutes: Some(120),
        };
        publish_battery(
            &mut monitor.snapshot.write(),
            &monitor.battery_invalidated,
            false,
            Some(b.clone()),
            ready,
            std::time::Instant::now(),
        );
        monitor.send(PlatformCommand::ResetBatteryObservation);
        assert!(
            monitor
                .snapshot()
                .battery_discharge
                .remaining_minutes
                .is_none()
        );
        assert!(monitor.snapshot().battery_sampled_at.is_none());
        publish_battery(
            &mut monitor.snapshot.write(),
            &monitor.battery_invalidated,
            false,
            Some(b.clone()),
            ready,
            std::time::Instant::now(),
        );
        assert!(
            monitor
                .snapshot()
                .battery_discharge
                .remaining_minutes
                .is_none(),
            "an older in-flight refresh cannot republish an estimate"
        );
        publish_battery(
            &mut monitor.snapshot.write(),
            &monitor.battery_invalidated,
            true,
            Some(b),
            crate::discharge::Observation {
                state: crate::discharge::State::Collecting,
                samples: 1,
                ..Default::default()
            },
            std::time::Instant::now(),
        );
        assert_eq!(monitor.snapshot().battery_discharge.samples, 1);
        assert!(monitor.snapshot().battery_sampled_at.is_some());
        assert_eq!(monitor.snapshot().last_error, "keep control error");
        let value = serde_json::to_value(monitor.snapshot()).unwrap();
        assert!(value.get("battery_discharge").is_none());
        assert!(value.get("battery_sampled_at").is_none());
        assert!(value["battery"].get("remaining_energy_wh").is_none());
    }
    #[test]
    fn context_changes_reset_estimates_but_read_only_queries_do_not() {
        for cmd in [
            PlatformCommand::ResetBatteryObservation,
            PlatformCommand::SetTdp(7),
            PlatformCommand::AdaptiveTdp {
                expected: 15,
                watts: 14,
                requested_at: std::time::Instant::now(),
            },
            PlatformCommand::RestoreTdp,
            PlatformCommand::SetProfile("power-saver".into()),
            PlatformCommand::RestoreProfile,
            PlatformCommand::SetBrightness(0.5),
            PlatformCommand::PreviewRefresh {
                hz: 60,
                match_stream: false,
            },
            PlatformCommand::RestoreRefresh,
            PlatformCommand::SetVolume(0.5),
            PlatformCommand::SetMuted(true),
        ] {
            assert!(resets_battery(&cmd));
        }
        assert!(!resets_battery(&PlatformCommand::Refresh));
        assert!(!resets_battery(&PlatformCommand::QueryRefresh));
        assert!(!resets_battery(&PlatformCommand::ConfirmRefresh));
    }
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
