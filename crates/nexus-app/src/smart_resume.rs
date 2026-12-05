// NexusOS — GPL-3.0-only.
//! One opt-in local connected-session bookmark, never a remote game-memory image.
//! Private bounded I/O runs on a sleeping worker; snapshots never enter diagnostics.
use crate::{
    session_profiles::Values,
    state::{AppSettings, Repaint, StreamCommand},
};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, SyncSender},
    },
};
const MAX: u64 = 16 * 1024;
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "provider", rename_all = "camelCase", deny_unknown_fields)]
pub enum Source {
    Home {
        id: String,
        owner: String,
        label: String,
    },
    Cloud {
        id: String,
        owner: String,
        label: String,
    },
    Pc {
        id: String,
        app: u32,
        label: String,
    },
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Record {
    version: u8,
    pub source: Source,
    pub settings: Values,
    pub saved_at: u64,
}
fn id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_:".contains(&b))
}
fn digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}
pub fn account_binding(uhs: &str) -> Option<String> {
    if uhs.is_empty() || uhs.len() > 128 {
        return None;
    }
    Some(
        Sha256::digest(format!("NexusOS resume owner v1:{uhs}"))
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}
impl Source {
    pub fn label(&self) -> &str {
        match self {
            Self::Home { label, .. } | Self::Cloud { label, .. } | Self::Pc { label, .. } => label,
        }
    }
    pub fn provider(&self) -> &'static str {
        match self {
            Self::Home { .. } => "Xbox Remote Play",
            Self::Cloud { .. } => "Cloud Gaming",
            Self::Pc { .. } => "PC streaming",
        }
    }
    pub fn available_to(&self, owner: Option<&str>, pc_enabled: bool) -> bool {
        match self {
            Self::Home { owner: saved, .. } | Self::Cloud { owner: saved, .. } => {
                owner == Some(saved.as_str())
            }
            Self::Pc { .. } => pc_enabled,
        }
    }
    pub fn command(&self) -> StreamCommand {
        match self {
            Self::Home { id, label, .. } => StreamCommand::StartHomeStream {
                server_id: id.clone(),
                console_name: label.clone(),
            },
            Self::Cloud { id, label, .. } => StreamCommand::StartCloudStream {
                title_id: id.clone(),
                title_name: label.clone(),
                hero_image: String::new(),
            },
            Self::Pc { id, app, label } => StreamCommand::StartPcStream {
                host_id: id.clone(),
                app_id: *app,
                title_name: label.clone(),
            },
        }
    }
    fn valid(&self) -> bool {
        let label = self.label();
        !label.is_empty()
            && label.chars().count() <= 120
            && !label.chars().any(char::is_control)
            && match self {
                Self::Home {
                    id: value, owner, ..
                }
                | Self::Cloud {
                    id: value, owner, ..
                } => id(value) && digest(owner),
                Self::Pc { id, app, .. } => {
                    id.len() == 32
                        && id.bytes().all(|b| b.is_ascii_hexdigit())
                        && *app > 0
                        && *app <= i32::MAX as u32
                }
            }
    }
}
impl Record {
    pub fn connected(
        command: &StreamCommand,
        owner: Option<&str>,
        settings: &AppSettings,
    ) -> Option<Self> {
        let label = |value: &str| {
            value
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect::<String>()
        };
        let source = match command {
            StreamCommand::StartHomeStream {
                server_id,
                console_name,
            } => Source::Home {
                id: server_id.clone(),
                owner: owner?.into(),
                label: label(console_name),
            },
            StreamCommand::StartCloudStream {
                title_id,
                title_name,
                ..
            } => Source::Cloud {
                id: title_id.clone(),
                owner: owner?.into(),
                label: label(title_name),
            },
            StreamCommand::StartPcStream {
                host_id,
                app_id,
                title_name,
            } => Source::Pc {
                id: host_id.clone(),
                app: *app_id,
                label: label(title_name),
            },
            _ => return None,
        };
        let record = Self {
            version: 1,
            source,
            settings: Values::capture(settings).ok()?,
            saved_at: crate::user_data::now_secs(),
        };
        record.valid().then_some(record)
    }
    fn valid(&self) -> bool {
        self.version == 1
            && self.source.valid()
            && self.settings.validate().is_ok()
            && self.saved_at > 0
    }
    pub fn restore(&self, current: &AppSettings) -> Result<AppSettings, &'static str> {
        if !self.valid() {
            return Err("Remembered session is unsupported.");
        }
        if matches!(self.source, Source::Pc { .. }) {
            return Err(
                "PC preferences belong to the saved host; current host preferences will be used.",
            );
        }
        if self.settings.restart_required(Values::capture(current)?) {
            return Err(
                "Decoder or presentation changes require a restart. Use current settings or review Streaming settings first.",
            );
        }
        let mut next = current.clone();
        self.settings.apply(&mut next);
        crate::session_profiles::with_previous(current, next)
    }
}
#[derive(Clone, Default)]
pub struct Snapshot {
    pub record: Option<Arc<Record>>,
    pub loaded: bool,
    pub message: &'static str,
}
#[derive(Clone)]
enum Command {
    Remember(Record),
    Forget,
}
#[derive(Default)]
pub struct Service {
    state: Arc<RwLock<Snapshot>>,
    tx: Option<SyncSender<Command>>,
}
impl Service {
    pub fn spawn(root: PathBuf, repaint: Repaint) -> io::Result<Self> {
        let state = Arc::new(RwLock::new(Snapshot::default()));
        let shared = state.clone();
        let (tx, rx) = mpsc::sync_channel(4);
        std::thread::Builder::new().name("nexus-resume-store".into()).spawn(move|| {
            {let mut s=shared.write();match load(&root) {Ok(record)=>s.record=record.map(Arc::new),Err(_)=>s.message="Remembered session could not be read; existing data was preserved."}s.loaded=true;}
            repaint();
            while let Ok(command)=rx.recv() {
                let result=match &command {Command::Remember(record)=>save(&root,record),Command::Forget=>forget(&root)};
                let mut s=shared.write();
                match result {
                    Ok(())=>{s.record=match command {Command::Remember(record)=>Some(Arc::new(record)),Command::Forget=>None};s.message="";},
                    Err(_)=>s.message="Session memory could not be updated. Check private data-directory access.",
                }
                drop(s);repaint();
            }
        })?;
        Ok(Self {
            state,
            tx: Some(tx),
        })
    }
    pub fn snapshot(&self) -> Snapshot {
        self.state.read().clone()
    }
    pub fn remember(&self, record: Record) -> bool {
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.try_send(Command::Remember(record)).is_ok())
    }
    pub fn forget(&self) -> bool {
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.try_send(Command::Forget).is_ok())
    }
    #[cfg(test)]
    pub fn fixture(record: Record) -> Self {
        Self {
            state: Arc::new(RwLock::new(Snapshot {
                record: Some(Arc::new(record)),
                loaded: true,
                message: "",
            })),
            tx: None,
        }
    }
}
fn unsafe_path() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "Unsafe resume store")
}
fn private(meta: &fs::Metadata, directory: bool) -> bool {
    if directory && !meta.is_dir() || !directory && !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid reads this process's effective user ID.
        if meta.uid() != unsafe { libc::geteuid() }
            || meta.mode() & 0o077 != 0
            || (!directory && meta.nlink() != 1)
        {
            return false;
        }
    }
    true
}
fn directory(root: &Path, create: bool) -> io::Result<bool> {
    match fs::symlink_metadata(root) {
        Ok(meta) => {
            if private(&meta, true) {
                Ok(true)
            } else {
                Err(unsafe_path())
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound && !create => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(root)?;
            Ok(true)
        }
        Err(e) => Err(e),
    }
}
fn load(root: &Path) -> io::Result<Option<Record>> {
    if !directory(root, false)? {
        return Ok(None);
    }
    let path = root.join("last-session.json");
    match fs::symlink_metadata(&path) {
        Ok(m) => {
            if !private(&m, false) {
                return Err(unsafe_path());
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !private(&meta, false) || meta.len() > MAX {
        return Err(unsafe_path());
    }
    let mut bytes = Vec::new();
    file.take(MAX + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX {
        return Err(unsafe_path());
    }
    let record: Record = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    if !record.valid() {
        return Err(io::Error::other("Unsupported resume record"));
    }
    Ok(Some(record))
}
fn save(root: &Path, record: &Record) -> io::Result<()> {
    if !record.valid() {
        return Err(io::Error::other("Invalid resume record"));
    }
    directory(root, true)?;
    let target = root.join("last-session.json");
    match fs::symlink_metadata(&target) {
        Ok(meta) if !private(&meta, false) => return Err(unsafe_path()),
        Ok(_) => {
            load(root)?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let bytes = serde_json::to_vec(record).map_err(io::Error::other)?;
    if bytes.len() as u64 > MAX {
        return Err(unsafe_path());
    }
    let tmp = root.join(format!(
        ".last-session-{}-{}.tmp",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    let result = (|| {
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, target)
    })();
    let _ = fs::remove_file(tmp);
    result
}
fn forget(root: &Path) -> io::Result<()> {
    if !directory(root, false)? {
        return Ok(());
    }
    // Validate before deletion: corrupt/foreign files require deliberate manual repair.
    if load(root)?.is_some() {
        fs::remove_file(root.join("last-session.json"))?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WakeAction {
    Wait,
    Connect,
    Expired,
}
pub(crate) fn wake_action(
    elapsed: std::time::Duration,
    online: bool,
    authenticated: bool,
    teardown: bool,
) -> WakeAction {
    if elapsed >= std::time::Duration::from_secs(60) {
        WakeAction::Expired
    } else if elapsed >= std::time::Duration::from_secs(3) && online && authenticated && !teardown {
        WakeAction::Connect
    } else {
        WakeAction::Wait
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn record() -> Record {
        Record::connected(
            &StreamCommand::StartHomeStream {
                server_id: "CONSOLE-A".into(),
                console_name: "Living room".into(),
            },
            account_binding("test-account").as_deref(),
            &AppSettings::default(),
        )
        .unwrap()
    }
    #[test]
    fn source_identity_settings_and_account_are_validated() {
        let r = record();
        let owner = account_binding("test-account").unwrap();
        assert!(r.source.available_to(Some(&owner), false));
        assert!(
            !r.source
                .available_to(account_binding("other").as_deref(), false)
        );
        assert!(!r.source.available_to(None, false));
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains("test-account"));
        assert!(!json.contains("heroImage"));
        assert!(
            Record::connected(
                &StreamCommand::StartHomeStream {
                    server_id: "A".into(),
                    console_name: "Xbox".into()
                },
                None,
                &AppSettings::default()
            )
            .is_none()
        );
        let pc = Record::connected(
            &StreamCommand::StartPcStream {
                host_id: "a".repeat(32),
                app_id: 7,
                title_name: "Desktop".into(),
            },
            None,
            &AppSettings::default(),
        )
        .unwrap();
        assert!(pc.source.available_to(None, true));
        assert!(!pc.source.available_to(Some(&owner), false));
        assert!(pc.restore(&AppSettings::default()).is_err());
        let mut bad = r.clone();
        bad.settings = Values::capture(&AppSettings {
            present_mode: "fifo".into(),
            ..Default::default()
        })
        .unwrap();
        assert!(bad.restore(&AppSettings::default()).is_err());
        bad.version = 2;
        assert!(!bad.valid());
    }
    #[test]
    fn restore_preserves_privacy_ui_power_preferences_and_saves_previous() {
        let r = record();
        let current = AppSettings {
            resolution_profile: "720p".into(),
            notification_dnd: true,
            power_mode: crate::power_policy::Mode::Endurance,
            reduced_motion: true,
            ..Default::default()
        };
        let next = r.restore(&current).unwrap();
        assert_eq!(next.resolution_profile, "1080p");
        assert!(next.notification_dnd && next.reduced_motion);
        assert_eq!(next.power_mode, current.power_mode);
        assert_eq!(
            next.session_profiles
                .get(crate::session_profiles::Slot::Previous),
            Values::capture(&current).ok()
        );
    }
    #[test]
    fn bounded_private_persistence_roundtrip_and_corruption_are_safe() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("resume");
        assert!(load(&root).unwrap().is_none());
        assert!(!root.exists());
        let r = record();
        save(&root, &r).unwrap();
        assert!(load(&root).unwrap() == Some(r.clone()));
        let path = root.join("last-session.json");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&root).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let before = fs::read(&path).unwrap();
        let mut invalid = r.clone();
        invalid.saved_at = 0;
        assert!(save(&root, &invalid).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::write(&path, b"broken").unwrap();
        assert!(load(&root).is_err());
        assert!(save(&root, &r).is_err());
        assert!(forget(&root).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"broken");
        fs::write(&path, &before).unwrap();
        forget(&root).unwrap();
        assert!(load(&root).unwrap().is_none());
    }
    #[cfg(unix)]
    #[test]
    fn links_oversized_and_insecure_files_are_preserved_without_following() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("resume");
        directory(&root, true).unwrap();
        let path = root.join("last-session.json");
        let target = dir.path().join("private");
        fs::write(&target, b"private").unwrap();
        symlink(&target, &path).unwrap();
        assert!(load(&root).is_err());
        assert!(save(&root, &record()).is_err());
        assert!(forget(&root).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"private");
        fs::remove_file(&path).unwrap();
        save(&root, &record()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(load(&root).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX + 1)
            .unwrap();
        assert!(load(&root).is_err());
        let alias = dir.path().join("alias");
        symlink(&root, &alias).unwrap();
        assert!(load(&alias).is_err());
    }
    #[test]
    fn worker_load_remember_and_forget_are_ordered_without_idle_polling() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("resume");
        let (tx, rx) = mpsc::channel();
        let service = Service::spawn(
            root.clone(),
            Arc::new(move || {
                let _ = tx.send(());
            }),
        )
        .unwrap();
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(service.snapshot().loaded);
        assert!(service.snapshot().record.is_none());
        assert!(service.remember(record()));
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(service.snapshot().record.is_some());
        assert!(load(&root).unwrap().is_some());
        assert!(service.forget());
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(service.snapshot().record.is_none());
        assert!(load(&root).unwrap().is_none());
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn wake_waits_for_network_authentication_and_teardown_and_has_a_deadline() {
        use std::time::Duration as D;
        assert_eq!(
            wake_action(D::from_secs(2), true, true, false),
            WakeAction::Wait
        );
        for gates in [
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ] {
            assert_eq!(
                wake_action(D::from_secs(10), gates.0, gates.1, gates.2),
                WakeAction::Wait
            );
        }
        assert_eq!(
            wake_action(D::from_secs(3), true, true, false),
            WakeAction::Connect
        );
        assert_eq!(
            wake_action(D::from_secs(60), true, true, false),
            WakeAction::Expired
        );
    }
}
