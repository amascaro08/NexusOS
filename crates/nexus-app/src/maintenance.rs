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
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub busy: bool,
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
}
impl Maintenance {
    pub fn spawn(repaint: crate::state::Repaint) -> Self {
        let home = directories::UserDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
        let cache = crate::artwork::default_cache_directory();
        let snapshot = Arc::new(RwLock::new(Snapshot::default()));
        let streaming = Arc::new(AtomicBool::new(false));
        let epoch = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::sync_channel(8);
        let mut worker = Worker {
            home,
            cache,
            snapshot: Arc::clone(&snapshot),
            streaming: Arc::clone(&streaming),
            epoch: Arc::clone(&epoch),
            plan: None,
            token: 0,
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
        }
    }
    pub fn set_streaming(&self, streaming: bool) {
        let previous = self.streaming.swap(streaming, Ordering::AcqRel);
        if streaming && !previous {
            self.epoch.fetch_add(1, Ordering::AcqRel);
            self.snapshot.write().review = None;
        }
    }
    pub fn read(&self) -> Snapshot {
        self.snapshot.read().clone()
    }
    pub fn send(&self, command: Command) -> Result<(), &'static str> {
        let mut snapshot = self.snapshot.write();
        if snapshot.busy {
            return Err("Another maintenance operation is still running.");
        }
        let Some(tx) = &self.tx else {
            return Err("Local maintenance is unavailable in this session.");
        };
        tx.try_send(command)
            .map_err(|_| "Maintenance is unavailable; try again.")?;
        snapshot.busy = true;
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
            if self.streaming.load(Ordering::Acquire) || self.epoch.load(Ordering::Acquire) != epoch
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
            Command::InspectStorage => self.inspect(false),
            Command::ReviewArtworkCleanup => self.inspect(true),
            Command::CancelCleanup => {
                self.plan = None;
                self.snapshot.write().review = None;
                Ok("Cleanup cancelled; nothing deleted.".into())
            }
            Command::ConfirmArtworkCleanup(token) => {
                if self.streaming.load(Ordering::Acquire) {
                    return Err("Disconnect before deleting artwork.".into());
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
    fn handle(&mut self, command: Command) {
        let result = self.apply(command);
        let mut snapshot = self.snapshot.write();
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
        }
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
