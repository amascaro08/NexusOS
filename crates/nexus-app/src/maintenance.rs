// NexusOS — GPL-3.0-only.
//! On-demand local maintenance; no periodic scans or work on media/render threads.
use crate::storage::{Plan, Summary};
use parking_lot::RwLock;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, SyncSender},
};
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    InspectStorage,
    InspectSystemUpdates,
    Bluetooth(nexus_platform::bluetooth::Action),
    CancelBluetoothDiscovery,
    RefreshSteam,
    LaunchSteam(u32),
    ReturnFromSteam,
    ReviewArtworkCleanup,
    ConfirmArtworkCleanup(u64),
    CancelCleanup,
}
#[derive(Debug, Clone)]
pub struct Volume {
    pub path: PathBuf,
    pub space: nexus_platform::storage_info::Space,
}
#[derive(Debug, Clone, Default)]
pub struct Storage {
    pub volumes: Vec<Volume>,
    pub artwork: Option<Summary>,
}
#[derive(Debug, Clone)]
pub struct Review {
    pub token: u64,
    pub files: usize,
    pub bytes: u64,
    pub truncated: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Discovery {
    Starting,
    Scanning,
    Stopping,
}
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub busy: bool,
    pub system_updates: Option<Arc<nexus_platform::system_updates::Status>>,
    pub system_updates_message: String,
    pub bluetooth: Option<Arc<nexus_platform::bluetooth::Snapshot>>,
    pub bluetooth_message: String,
    pub bluetooth_discovery: Option<Discovery>,
    pub steam: Option<Arc<crate::steam_library::Catalog>>,
    pub steam_loaded: bool,
    pub steam_launcher: bool,
    pub last_steam: Option<(u32, String)>,
    pub steam_request: u64,
    pub steam_error: String,
    pub message: String,
    pub storage: Option<Arc<Storage>>,
    pub review: Option<Review>,
}
#[derive(Default)]
pub struct Maintenance {
    pub snapshot: Arc<RwLock<Snapshot>>,
    streaming: Arc<AtomicBool>,
    epoch: Arc<AtomicU64>,
    tx: Option<SyncSender<Command>>,
    bluetooth_cancel: Arc<AtomicBool>,
}
impl Maintenance {
    pub fn spawn(repaint: crate::state::Repaint) -> Self {
        let home = directories::UserDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
        let cache = crate::artwork::default_cache_directory();
        let snapshot = Arc::new(RwLock::new(Snapshot::default()));
        let streaming = Arc::new(AtomicBool::new(false));
        let epoch = Arc::new(AtomicU64::new(0));
        let bluetooth_cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel(8);
        let mut worker = Worker {
            home,
            cache,
            snapshot: Arc::clone(&snapshot),
            streaming: Arc::clone(&streaming),
            epoch: Arc::clone(&epoch),
            plan: None,
            token: 0,
            repaint: repaint.clone(),
            bluetooth_cancel: Arc::clone(&bluetooth_cancel),
        };
        let spawned = std::thread::Builder::new()
            .name("nexus-maintenance".into())
            .spawn(move || {
                while let Ok(command) = rx.recv() {
                    worker.handle(command);
                    repaint();
                }
            })
            .is_ok();
        Self {
            snapshot,
            streaming,
            epoch,
            tx: spawned.then_some(tx),
            bluetooth_cancel,
        }
    }
    #[cfg(test)]
    pub fn detached_with_commands() -> (Self, mpsc::Receiver<Command>) {
        let (tx, rx) = mpsc::sync_channel(8);
        (
            Self {
                tx: Some(tx),
                ..Self::default()
            },
            rx,
        )
    }
    pub fn set_streaming(&self, streaming: bool) {
        let previous = self.streaming.swap(streaming, Ordering::AcqRel);
        if streaming && !previous {
            self.epoch.fetch_add(1, Ordering::AcqRel);
            self.snapshot.write().review = None;
            let _ = self.send(Command::CancelBluetoothDiscovery);
        }
    }
    pub fn read(&self) -> Snapshot {
        self.snapshot.read().clone()
    }
    pub fn send(&self, command: Command) -> Result<(), &'static str> {
        let mut snapshot = self.snapshot.write();
        if command == Command::CancelBluetoothDiscovery {
            if snapshot.bluetooth_discovery.is_none() {
                return Err("No NexusOS Bluetooth discovery is running.");
            }
            self.bluetooth_cancel.store(true, Ordering::Release);
            snapshot.bluetooth_discovery = Some(Discovery::Stopping);
            snapshot.bluetooth_message =
                "Stopping discovery… Waiting for the system to confirm.".into();
            return Ok(());
        }
        if snapshot.busy {
            return Err("Another maintenance operation is still running.");
        }
        let Some(tx) = &self.tx else {
            return Err("Local maintenance is unavailable in this session.");
        };
        let discover = matches!(
            command,
            Command::Bluetooth(nexus_platform::bluetooth::Action::Discover)
        );
        if discover {
            self.bluetooth_cancel.store(false, Ordering::Release);
        }
        tx.try_send(command)
            .map_err(|_| "Maintenance is unavailable; try again.")?;
        snapshot.busy = true;
        if discover {
            snapshot.bluetooth_discovery = Some(Discovery::Starting);
            snapshot.bluetooth_message = "Starting a short discovery…".into();
        }
        snapshot.message = "Working…".into();
        Ok(())
    }
}
struct Worker {
    home: Option<PathBuf>,
    cache: PathBuf,
    snapshot: Arc<RwLock<Snapshot>>,
    streaming: Arc<AtomicBool>,
    epoch: Arc<AtomicU64>,
    plan: Option<(u64, u64, Plan)>,
    token: u64,
    repaint: crate::state::Repaint,
    bluetooth_cancel: Arc<AtomicBool>,
}
impl Worker {
    fn inspect(&mut self, review: bool) -> Result<String, String> {
        let epoch = self.epoch.load(Ordering::Acquire);
        self.plan = None;
        self.snapshot.write().review = None;
        let plan = if self
            .cache
            .try_exists()
            .map_err(|_| "Cannot inspect artwork cache")?
        {
            Some(Plan::review(&self.cache)?)
        } else {
            None
        };
        let storage = Storage {
            volumes: volumes(self.home.as_deref()),
            artwork: plan.as_ref().map(|p| p.summary.clone()),
        };
        self.snapshot.write().storage = Some(Arc::new(storage));
        if review {
            if self.streaming.load(Ordering::Acquire)
                || crate::local_game::status().active()
                || self.epoch.load(Ordering::Acquire) != epoch
            {
                return Err("Disconnect before reviewing cleanup.".into());
            }
            let Some(plan) = plan else {
                return Err("No artwork cache is present.".into());
            };
            if plan.summary.recognised_files == 0 {
                return Err("No recognised artwork files need cleanup.".into());
            }
            self.token = self
                .token
                .checked_add(1)
                .ok_or("Restart NexusOS before creating another cleanup review")?;
            self.snapshot.write().review = Some(Review {
                token: self.token,
                files: plan.summary.recognised_files,
                bytes: plan.summary.recognised_bytes,
                truncated: plan.summary.truncated,
            });
            self.plan = Some((self.token, epoch, plan));
            Ok("Review the artwork-only cleanup. Nothing has been deleted.".into())
        } else {
            Ok("Storage inspected. Capacities may be shared across mount points; do not add them together.".into())
        }
    }
    fn apply(&mut self, command: Command) -> Result<String, String> {
        match command {
            Command::InspectSystemUpdates => {
                if self.streaming.load(Ordering::Acquire) || crate::local_game::status().active() {
                    return Err(
                        "Finish the current game before inspecting system deployments.".into(),
                    );
                }
                match nexus_platform::system_updates::inspect() {
                    Ok(status) => {
                        self.snapshot.write().system_updates = Some(Arc::new(status));
                        self.snapshot.write().system_updates_message = "Read-only deployment status refreshed. This does not check the internet for updates.".into();
                        Ok("System deployments inspected.".into())
                    }
                    Err(error) => {
                        let mut snapshot = self.snapshot.write();
                        snapshot.system_updates = None;
                        snapshot.system_updates_message = error.clone();
                        Err(error)
                    }
                }
            }
            Command::CancelBluetoothDiscovery => {
                Err("Discovery cancellation must use the direct control path.".into())
            }
            Command::Bluetooth(action) => {
                let power = match &action {
                    nexus_platform::bluetooth::Action::Power { adapter, powered } => {
                        Some((adapter.clone(), *powered))
                    }
                    _ => None,
                };
                let result = nexus_platform::bluetooth::run_cancellable(
                    action,
                    || {
                        !self.streaming.load(Ordering::Acquire)
                            && !crate::local_game::status().active()
                    },
                    || self.bluetooth_cancel.load(Ordering::Acquire),
                    |phase| self.discovery_progress(phase),
                );
                match result {
                    Ok(report) => {
                        use nexus_platform::bluetooth::DiscoveryEnd;
                        let message = match report.discovery_end {
                            Some(DiscoveryEnd::Completed) => "Discovery finished; devices refreshed.".to_owned(),
                            Some(DiscoveryEnd::Cancelled) => "Discovery cancelled; devices refreshed.".to_owned(),
                            Some(DiscoveryEnd::GamingStarted) => "Discovery stopped because gaming started; devices refreshed.".to_owned(),
                            None => match power {
                                Some((path, desired)) if report.snapshot.adapters.iter().any(|adapter| adapter.path == path && adapter.powered == desired) => format!("Bluetooth power {} confirmed by the system.", if desired { "on" } else { "off" }),
                                Some(_) => "Power requested, but the desired state is not yet confirmed. Refresh Bluetooth devices.".to_owned(),
                                None => "Bluetooth refreshed. Pairing does not automatically trust or connect a device.".to_owned(),
                            },
                        };
                        let mut snapshot = self.snapshot.write();
                        snapshot.bluetooth = Some(Arc::new(report.snapshot));
                        snapshot.bluetooth_message = message.clone();
                        Ok(message)
                    }
                    Err(error) => {
                        let mut snapshot = self.snapshot.write();
                        snapshot.bluetooth = None;
                        snapshot.bluetooth_message = error.clone();
                        Err(error)
                    }
                }
            }
            Command::RefreshSteam => {
                if self.streaming.load(Ordering::Acquire) || crate::local_game::status().active() {
                    return Err("Disconnect before scanning installed Steam apps.".into());
                }
                let home = self.home.as_ref().ok_or("Home directory is unavailable")?;
                let catalog = crate::steam_library::scan(home);
                let mut snapshot = self.snapshot.write();
                snapshot.steam_launcher = crate::steam_library::launcher(home).is_some();
                snapshot.steam = Some(Arc::new(catalog));
                snapshot.steam_loaded = true;
                Ok("Steam manifests inspected locally. Steam must verify installation, ownership and compatibility when launching.".into())
            }
            Command::ReturnFromSteam => {
                crate::local_game::return_to_shell();
                Ok("Returned to NexusOS; the local game may still be running.".into())
            }
            Command::LaunchSteam(app_id) => {
                if self.streaming.load(Ordering::Acquire) {
                    return Err(
                        "Disconnect the current stream before launching a local app.".into(),
                    );
                }
                let catalog = self
                    .snapshot
                    .read()
                    .steam
                    .clone()
                    .ok_or("Refresh installed Steam apps first")?;
                let game = catalog
                    .games
                    .iter()
                    .find(|g| g.app_id == app_id)
                    .ok_or("This app is no longer in the installed Steam list")?;
                let home = self.home.as_ref().ok_or("Home directory is unavailable")?;
                let launcher = crate::steam_library::launcher(home)
                    .ok_or("Supported Steam launch is unavailable in this session")?;
                if !crate::steam_library::validate(game) {
                    return Err("Steam installation changed. Refresh installed apps.".into());
                }
                let next_request = self
                    .snapshot
                    .read()
                    .steam_request
                    .checked_add(1)
                    .ok_or("Restart NexusOS before another local launch")?;
                self.epoch.fetch_add(1, Ordering::AcqRel);
                self.plan = None;
                self.snapshot.write().review = None;
                let generation = crate::local_game::begin(app_id, self.repaint.clone())?;
                let child = match crate::steam_library::launch(game, &launcher) {
                    Ok(child) => child,
                    Err(error) => {
                        crate::local_game::cancel(generation);
                        return Err(error);
                    }
                };
                let request = {
                    let mut snapshot = self.snapshot.write();
                    snapshot.steam_request = next_request;
                    snapshot.last_steam = Some((app_id, game.card.name.clone()));
                    snapshot.steam_error.clear();
                    snapshot.steam_request
                };
                let slot = Arc::new(parking_lot::Mutex::new(Some(child)));
                let reaper = Arc::clone(&slot);
                let shared = Arc::clone(&self.snapshot);
                let repaint = self.repaint.clone();
                let spawned = std::thread::Builder::new().name("nexus-steam-launcher".into()).spawn(move || {
                    let child = reaper.lock().take();
                    if let Some(mut child) = child && !child.wait().is_ok_and(|status| status.success()) {
                        crate::local_game::cancel(generation);
                        let mut snapshot = shared.write();
                        if snapshot.steam_request == request { snapshot.steam_error = "Steam's launch command failed. Open Steam to resolve login, updates or compatibility prompts.".into(); }
                        drop(snapshot); repaint();
                    }
                });
                if spawned.is_err() {
                    if let Some(mut child) = slot.lock().take() {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                    crate::local_game::cancel(generation);
                    return Err(
                        "Could not monitor the Steam launcher; Steam may still open.".into(),
                    );
                }
                Ok("Launch request sent to Steam. In NexusOS Gaming Mode hold View + Menu for 2 seconds, then release, to return; 5 seconds returns to Steam. A request is not proof the game started.".into())
            }
            Command::InspectStorage => self.inspect(false),
            Command::ReviewArtworkCleanup => self.inspect(true),
            Command::CancelCleanup => {
                self.plan = None;
                self.snapshot.write().review = None;
                Ok("Cleanup cancelled; nothing deleted.".into())
            }
            Command::ConfirmArtworkCleanup(token) => {
                if self.streaming.load(Ordering::Acquire) || crate::local_game::status().active() {
                    return Err("Finish the current game before deleting artwork.".into());
                }
                let Some((reviewed, epoch, plan)) = self.plan.take() else {
                    return Err("Cleanup review expired. Review again.".into());
                };
                self.snapshot.write().review = None;
                if reviewed != token || epoch != self.epoch.load(Ordering::Acquire) {
                    return Err("Cleanup review changed. Review again.".into());
                }
                let result = plan.execute(|| {
                    !self.streaming.load(Ordering::Acquire)
                        && !crate::local_game::status().active()
                        && self.epoch.load(Ordering::Acquire) == epoch
                })?;
                self.inspect(false)?;
                Ok(format!(
                    "Removed {} artwork files ({} bytes of file data); skipped {} changed/unavailable files. Images can download again. Filesystem space reclaimed may differ.",
                    result.removed, result.bytes, result.skipped
                ))
            }
        }
    }
    fn discovery_progress(&self, phase: nexus_platform::bluetooth::DiscoveryPhase) {
        let mut snapshot = self.snapshot.write();
        snapshot.bluetooth_discovery = Some(
            if phase == nexus_platform::bluetooth::DiscoveryPhase::Stopping
                || self.bluetooth_cancel.load(Ordering::Acquire)
            {
                Discovery::Stopping
            } else {
                Discovery::Scanning
            },
        );
        drop(snapshot);
        (self.repaint)();
    }
    fn handle(&mut self, command: Command) {
        let bluetooth = matches!(command, Command::Bluetooth(_));
        let result = self.apply(command);
        let mut snapshot = self.snapshot.write();
        if bluetooth {
            snapshot.bluetooth_discovery = None;
            self.bluetooth_cancel.store(false, Ordering::Release);
        }
        snapshot.busy = false;
        snapshot.message = match result {
            Ok(message) => message,
            Err(error) => error,
        };
    }
}
fn volumes(home: Option<&Path>) -> Vec<Volume> {
    let mut paths = vec![PathBuf::from("/")];
    if let Some(home) = home {
        paths.push(home.to_owned());
    }
    #[cfg(target_os = "linux")]
    {
        use std::io::Read;
        let mut text = String::new();
        if let Ok(file) = std::fs::File::open("/proc/self/mountinfo") {
            let _ = file.take(64 * 1024).read_to_string(&mut text);
        }
        for mount in text
            .lines()
            .filter_map(|line| line.split_whitespace().nth(4))
            .take(128)
        {
            let path = PathBuf::from(mount.replace("\\040", " ").replace("\\134", "\\"));
            if path.starts_with("/run/media") || path.starts_with("/media") {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths.dedup();
    paths
        .into_iter()
        .take(32)
        .filter_map(|path| {
            nexus_platform::storage_info::space(&path).map(|space| Volume { path, space })
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    fn worker(dir: &Path) -> Worker {
        Worker {
            home: None,
            cache: dir.to_owned(),
            snapshot: Arc::default(),
            streaming: Arc::default(),
            epoch: Arc::default(),
            plan: None,
            token: 0,
            repaint: crate::state::noop_repaint(),
            bluetooth_cancel: Arc::default(),
        }
    }
    #[test]
    fn cancellation_bypasses_the_busy_worker_and_cannot_be_queued_behind_discovery() {
        let dir = tempfile::tempdir().unwrap();
        let mut worker = worker(dir.path());
        let (tx, rx) = mpsc::sync_channel(1);
        let service = Maintenance {
            snapshot: Arc::clone(&worker.snapshot),
            streaming: Arc::clone(&worker.streaming),
            epoch: Arc::clone(&worker.epoch),
            tx: Some(tx),
            bluetooth_cancel: Arc::clone(&worker.bluetooth_cancel),
        };
        assert!(service.send(Command::CancelBluetoothDiscovery).is_err());
        service
            .send(Command::Bluetooth(
                nexus_platform::bluetooth::Action::Discover,
            ))
            .unwrap();
        assert!(service.read().busy);
        assert_eq!(
            service.read().bluetooth_discovery,
            Some(Discovery::Starting)
        );
        assert!(service.send(Command::InspectStorage).is_err());
        service.send(Command::CancelBluetoothDiscovery).unwrap();
        assert!(worker.bluetooth_cancel.load(Ordering::Acquire));
        assert_eq!(
            service.read().bluetooth_discovery,
            Some(Discovery::Stopping)
        );
        worker.discovery_progress(nexus_platform::bluetooth::DiscoveryPhase::Searching);
        assert_eq!(
            service.read().bluetooth_discovery,
            Some(Discovery::Stopping),
            "a delayed start acknowledgement cannot undo cancellation"
        );
        let queued = rx.try_recv().unwrap();
        assert!(
            rx.try_recv().is_err(),
            "cancel must not enter the worker queue"
        );
        worker.handle(queued);
        assert!(!service.read().busy);
        assert_eq!(service.read().bluetooth_discovery, None);
        assert!(!worker.bluetooth_cancel.load(Ordering::Acquire));
        assert!(
            service
                .read()
                .bluetooth_message
                .contains("cancelled before")
        );
        service
            .send(Command::Bluetooth(
                nexus_platform::bluetooth::Action::Discover,
            ))
            .unwrap();
        assert_eq!(
            service.read().bluetooth_discovery,
            Some(Discovery::Starting)
        );
    }
    #[test]
    fn starting_streaming_cancels_discovery_without_waiting_for_the_worker() {
        let service = Maintenance::default();
        {
            let mut snapshot = service.snapshot.write();
            snapshot.busy = true;
            snapshot.bluetooth_discovery = Some(Discovery::Scanning);
        }
        service.set_streaming(true);
        assert!(service.bluetooth_cancel.load(Ordering::Acquire));
        assert_eq!(
            service.read().bluetooth_discovery,
            Some(Discovery::Stopping)
        );
        assert!(
            service.read().busy,
            "busy clears only after the owned scan is released"
        );
    }
    fn image(dir: &Path) -> PathBuf {
        let path = dir.join("0123456789abcdef0123456789abcdef01234567.img");
        std::fs::write(&path, b"cache").unwrap();
        path
    }
    #[test]
    fn review_cancel_and_stale_tokens_cannot_delete_artwork() {
        let dir = tempfile::tempdir().unwrap();
        let path = image(dir.path());
        let mut w = worker(dir.path());
        w.apply(Command::InspectStorage).unwrap();
        assert!(path.exists());
        assert!(w.plan.is_none());
        w.apply(Command::ReviewArtworkCleanup).unwrap();
        let first = w.snapshot.read().review.as_ref().unwrap().token;
        w.apply(Command::CancelCleanup).unwrap();
        assert!(w.apply(Command::ConfirmArtworkCleanup(first)).is_err());
        assert!(path.exists());
        w.apply(Command::ReviewArtworkCleanup).unwrap();
        assert!(w.apply(Command::ConfirmArtworkCleanup(first)).is_err());
        assert!(path.exists());
        w.apply(Command::ReviewArtworkCleanup).unwrap();
        let token = w.snapshot.read().review.as_ref().unwrap().token;
        w.apply(Command::ConfirmArtworkCleanup(token)).unwrap();
        assert!(!path.exists());
        assert!(w.apply(Command::ConfirmArtworkCleanup(token)).is_err());
    }
    #[test]
    fn a_stream_start_invalidates_old_reviews_even_after_disconnect() {
        let dir = tempfile::tempdir().unwrap();
        let path = image(dir.path());
        let mut w = worker(dir.path());
        let handle = Maintenance {
            snapshot: Arc::clone(&w.snapshot),
            streaming: Arc::clone(&w.streaming),
            epoch: Arc::clone(&w.epoch),
            tx: None,
            bluetooth_cancel: Arc::clone(&w.bluetooth_cancel),
        };
        w.apply(Command::ReviewArtworkCleanup).unwrap();
        let token = w.snapshot.read().review.as_ref().unwrap().token;
        handle.set_streaming(true);
        handle.set_streaming(false);
        assert!(handle.read().review.is_none());
        assert!(w.apply(Command::ConfirmArtworkCleanup(token)).is_err());
        assert!(path.exists());
    }

    #[test]
    fn queued_deletion_rechecks_streaming_and_never_needs_credentials_or_hardware() {
        let dir = tempfile::tempdir().unwrap();
        let path = image(dir.path());
        let mut w = worker(dir.path());
        w.apply(Command::ReviewArtworkCleanup).unwrap();
        let token = w.snapshot.read().review.as_ref().unwrap().token;
        w.streaming.store(true, Ordering::Release);
        assert!(w.apply(Command::ConfirmArtworkCleanup(token)).is_err());
        assert!(path.exists());
    }
}
