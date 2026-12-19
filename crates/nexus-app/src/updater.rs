// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! In-app updates from the project's GitHub releases.
//!
//! Only the AppImage updates itself: Flatpak and development builds are updated by their
//! own tools. An update is never installed without the user choosing it:
//!
//! 1. [`Updater::check`] reads `releases/latest` and compares its tag with this build.
//! 2. [`Updater::install`] downloads the release's `*-linux-x86_64.AppImage` and
//!    `SHA256SUMS`, refuses the file unless its SHA-256 matches, then replaces the
//!    AppImage that is running (`$APPIMAGE`) by an atomic rename. The running copy keeps
//!    working until restart (its squashfs stays mounted).
//! 3. If NexusOS is installed (`~/.local/bin/nexusos`), the new AppImage's own installer
//!    refreshes the launcher and helper files.
//! 4. [`restart`] queues a relaunch after teardown. Gaming Mode preserves the supervised
//!    process with exec, so the session wrapper does not switch to Steam prematurely.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::RwLock;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::state::Repaint;

const LOG: &str = "Updater";
pub const REPO: &str = "amascaro08/NexusOS";
const ASSET_SUFFIX: &str = "-linux-x86_64.AppImage";

#[derive(Debug, Clone, PartialEq, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Builds(Vec<BuildChoice>),
    Selected {
        tag: String,
        notes: String,
    },
    Available {
        version: String,
        notes: String,
    },
    Downloading {
        version: String,
        done: u64,
        total: u64,
    },
    Verifying {
        version: String,
    },
    Installing {
        version: String,
    },
    /// Installed; takes effect after restart.
    Ready {
        version: String,
    },
    /// This build cannot update itself (with the reason).
    Unsupported(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuildChoice {
    pub tag: String,
    pub notes: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Clone, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

fn valid_tag(tag: &str) -> bool {
    parse_version(tag).is_some_and(|(a, b, c)| tag == format!("v{a}.{b}.{c}"))
}

fn release_assets(release: &Release) -> Result<(&Asset, &Asset), String> {
    if !valid_tag(&release.tag_name) || release.draft || release.prerelease {
        return Err("Only published stable version tags can be installed".into());
    }
    let name = format!("NexusOS-{}{}", release.tag_name, ASSET_SUFFIX);
    let find = |name: &str| {
        release.assets.iter().find(|a| {
            a.name == name
                && a.browser_download_url
                    == format!(
                        "https://github.com/{REPO}/releases/download/{}/{name}",
                        release.tag_name
                    )
        })
    };
    let app = find(&name).ok_or("Release has no matching official AppImage")?;
    let sums = find("SHA256SUMS").ok_or("Release has no official SHA256SUMS")?;
    Ok((app, sums))
}

fn validate_release(release: &Release, expected: Option<&str>) -> Result<(), String> {
    release_assets(release)?;
    if expected.is_some_and(|tag| tag != release.tag_name) {
        return Err("GitHub returned a different version; nothing installed".into());
    }
    Ok(())
}

fn build_choices(releases: Vec<Release>) -> Vec<BuildChoice> {
    let mut choices: Vec<_> = releases
        .into_iter()
        .filter(|r| release_assets(r).is_ok())
        .map(|r| BuildChoice {
            tag: r.tag_name,
            notes: r.body.lines().take(12).collect::<Vec<_>>().join("\n"),
        })
        .collect();
    choices.sort_by_key(|a| std::cmp::Reverse(parse_version(&a.tag)));
    choices.dedup_by(|a, b| a.tag == b.tag);
    choices.truncate(30);
    choices
}

/// How this copy of NexusOS was installed, from what the packaging sets at run time.
pub fn install_kind() -> &'static str {
    install_kind_from(
        std::env::var_os("FLATPAK_ID").is_some(),
        std::env::var_os("APPIMAGE").is_some_and(|p| !p.is_empty())
            || std::env::var_os("NEXUSOS_APPIMAGE").is_some(),
    )
}

fn install_kind_from(flatpak: bool, appimage: bool) -> &'static str {
    if flatpak {
        "Flatpak (updated by Flatpak or Discover)"
    } else if appimage {
        "AppImage (updates itself from Settings → Updates)"
    } else {
        "development or packaged build"
    }
}

/// `v0.1.10` / `0.1.10` → `(0, 1, 10)`; pre-release suffixes are ignored.
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches('v');
    let core = v.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    Some((
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
        parts.next().flatten().unwrap_or(0),
    ))
}

/// Whether `candidate` is newer than `current`.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// The SHA-256 (lowercase hex) for `name` in a `sha256sum` listing.
pub fn checksum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut it = line.split_whitespace();
        let hash = it.next()?;
        let file = it.next()?.trim_start_matches('*');
        (file == name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The AppImage this process runs from, if it is one.
pub fn running_appimage() -> Result<PathBuf, String> {
    if cfg!(target_os = "macos") {
        return Err(
            "The Mac app doesn't update itself: download the newest NexusOS DMG from GitHub \
             Releases and drag it over the old copy in Applications."
                .into(),
        );
    }
    if std::env::var_os("NEXUSOS_RECOVERY").is_some() {
        return Err("This is a recovery copy; use the installed main AppImage to update.".into());
    }
    if std::env::var_os("FLATPAK_ID").is_some() {
        return Err(
            "Flatpak builds are updated by Flatpak (Discover, or `flatpak update`).".into(),
        );
    }
    match std::env::var_os("APPIMAGE") {
        Some(p) if !p.is_empty() => Ok(PathBuf::from(p)),
        _ => Err(
            "Only the AppImage can update itself; this is a development or packaged build.".into(),
        ),
    }
}

fn installed_launcher() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let launcher = Path::new(&home).join(".local/bin/nexusos");
    launcher.is_file().then_some(launcher)
}

pub struct Updater {
    status: Arc<RwLock<UpdateStatus>>,
    runtime: tokio::runtime::Handle,
    repaint: Repaint,
    current: String,
}

impl Updater {
    pub fn new(runtime: tokio::runtime::Handle, repaint: Repaint, current: &str) -> Self {
        Self {
            status: Arc::default(),
            runtime,
            repaint,
            current: current.to_owned(),
        }
    }

    pub fn status(&self) -> UpdateStatus {
        self.status.read().clone()
    }

    fn busy(&self) -> bool {
        matches!(
            *self.status.read(),
            UpdateStatus::Checking
                | UpdateStatus::Downloading { .. }
                | UpdateStatus::Verifying { .. }
                | UpdateStatus::Installing { .. }
        )
    }

    fn client() -> reqwest::Result<reqwest::Client> {
        reqwest::Client::builder()
            .user_agent(concat!("NexusOS/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()
    }

    async fn latest(client: &reqwest::Client) -> Result<Release, String> {
        Self::release(client, None).await
    }

    async fn release(client: &reqwest::Client, tag: Option<&str>) -> Result<Release, String> {
        if tag.is_some_and(|t| !valid_tag(t)) {
            return Err("Invalid release version".into());
        }
        let suffix = tag.map_or("latest".to_owned(), |t| format!("tags/{t}"));
        let url = format!("https://api.github.com/repos/{REPO}/releases/{suffix}");
        let release: Release = client
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .timeout(std::time::Duration::from_secs(20))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("cannot reach GitHub: {e}"))?
            .json()
            .await
            .map_err(|e| format!("unexpected reply from GitHub: {e}"))?;
        validate_release(&release, tag)?;
        Ok(release)
    }

    /// Looks for a newer release in the background.
    pub fn check(&self) {
        if self.busy()
            || matches!(
                self.status(),
                UpdateStatus::Builds(_)
                    | UpdateStatus::Selected { .. }
                    | UpdateStatus::Ready { .. }
            )
        {
            return;
        }
        if let Err(reason) = running_appimage() {
            *self.status.write() = UpdateStatus::Unsupported(reason);
            return;
        }
        *self.status.write() = UpdateStatus::Checking;
        let status = Arc::clone(&self.status);
        let repaint = Arc::clone(&self.repaint);
        let current = self.current.clone();
        self.runtime.spawn(async move {
            let result = async {
                let client = Self::client().map_err(|e| e.to_string())?;
                Self::latest(&client).await
            }
            .await;
            *status.write() = match result {
                Ok(r) if is_newer(&r.tag_name, &current) => {
                    tracing::info!(target: LOG, "update available: {}", r.tag_name);
                    UpdateStatus::Available {
                        version: r.tag_name.trim_start_matches('v').to_owned(),
                        notes: r.body.lines().take(12).collect::<Vec<_>>().join("\n"),
                    }
                }
                Ok(_) => UpdateStatus::UpToDate,
                Err(e) => {
                    tracing::warn!(target: LOG, "update check failed: {e}");
                    UpdateStatus::Failed(e)
                }
            };
            repaint();
        });
    }

    /// Explicit user action; stable AppImage releases only. No automatic install.
    pub fn browse_builds(&self) {
        if self.busy() || matches!(self.status(), UpdateStatus::Ready { .. }) {
            return;
        }
        if let Err(reason) = running_appimage() {
            *self.status.write() = UpdateStatus::Unsupported(reason);
            return;
        }
        *self.status.write() = UpdateStatus::Checking;
        let status = Arc::clone(&self.status);
        let repaint = Arc::clone(&self.repaint);
        self.runtime.spawn(async move {
            let result = async {
                let client = Self::client().map_err(|e| e.to_string())?;
                let mut response = client
                    .get(format!(
                        "https://api.github.com/repos/{REPO}/releases?per_page=30"
                    ))
                    .timeout(std::time::Duration::from_secs(20))
                    .send()
                    .await
                    .and_then(|r| r.error_for_status())
                    .map_err(|e| e.to_string())?;
                let mut bytes = Vec::new();
                while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
                    if bytes.len() + chunk.len() > 2 * 1024 * 1024 {
                        return Err("Release list exceeded its size limit".into());
                    }
                    bytes.extend_from_slice(&chunk);
                }
                let releases: Vec<Release> =
                    serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                let choices = build_choices(releases);
                if choices.is_empty() {
                    Err("No compatible stable AppImage releases found".into())
                } else {
                    Ok(choices)
                }
            }
            .await;
            *status.write() = match result {
                Ok(c) => UpdateStatus::Builds(c),
                Err(e) => UpdateStatus::Failed(e),
            };
            repaint();
        });
    }

    pub fn select_build(&self, tag: &str) {
        let mut status = self.status.write();
        if let UpdateStatus::Builds(choices) = &*status
            && let Some(choice) = choices.iter().find(|c| c.tag == tag)
        {
            *status = UpdateStatus::Selected {
                tag: choice.tag.clone(),
                notes: choice.notes.clone(),
            };
        }
        drop(status);
        (self.repaint)();
    }

    /// Downloads, verifies and installs the explicitly reviewed release.
    pub fn install(&self) {
        if self.busy() {
            return;
        }
        let tag = match self.status() {
            UpdateStatus::Selected { tag, .. } => tag,
            UpdateStatus::Available { version, .. } => format!("v{version}"),
            _ => return,
        };
        if !valid_tag(&tag) {
            return;
        }
        let target = match running_appimage() {
            Ok(t) => t,
            Err(reason) => {
                *self.status.write() = UpdateStatus::Unsupported(reason);
                return;
            }
        };
        let status = Arc::clone(&self.status);
        let repaint = Arc::clone(&self.repaint);
        *status.write() = UpdateStatus::Downloading {
            version: String::new(),
            done: 0,
            total: 0,
        };
        self.runtime.spawn(async move {
            let result = install(&target, &status, &repaint, &tag).await;
            *status.write() = match result {
                Ok(version) => {
                    tracing::info!(target: LOG, "installed NexusOS {version}; restart to use it");
                    UpdateStatus::Ready { version }
                }
                Err(e) => {
                    tracing::warn!(target: LOG, "update failed: {e}");
                    UpdateStatus::Failed(e)
                }
            };
            repaint();
        });
    }
}

async fn install(
    target: &Path,
    status: &RwLock<UpdateStatus>,
    repaint: &Repaint,
    tag: &str,
) -> Result<String, String> {
    let client = Updater::client().map_err(|e| e.to_string())?;
    let release = Updater::release(&client, Some(tag)).await?;
    let version = release.tag_name.trim_start_matches('v').to_owned();
    let (asset, sums_asset) = release_assets(&release)?;
    let sums = client
        .get(&sums_asset.browser_download_url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("cannot download SHA256SUMS: {e}"))?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let expected = checksum_for(&sums, &asset.name)
        .ok_or_else(|| format!("SHA256SUMS does not list {}", asset.name))?;

    let mut response = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("cannot download {}: {e}", asset.name))?;
    const MAX_IMAGE: u64 = 256 * 1024 * 1024;
    let total = response.content_length().unwrap_or(0);
    if total > MAX_IMAGE {
        return Err("Release AppImage exceeds the supported 256 MiB download limit".into());
    }
    let mut data = Vec::with_capacity(total.min(1024 * 1024) as usize);
    let mut last_report = 0u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("download interrupted: {e}"))?
    {
        if data.len() as u64 + chunk.len() as u64 > MAX_IMAGE {
            return Err("AppImage download exceeded 256 MiB; nothing installed".into());
        }
        data.extend_from_slice(&chunk);
        let done = data.len() as u64;
        if done - last_report > 512 * 1024 || done == total {
            last_report = done;
            *status.write() = UpdateStatus::Downloading {
                version: version.clone(),
                done,
                total,
            };
            repaint();
        }
    }
    *status.write() = UpdateStatus::Verifying {
        version: version.clone(),
    };
    repaint();
    let actual = hex(&Sha256::digest(&data));
    if actual != expected {
        return Err(format!(
            "checksum mismatch for {} (the download is not the published file); nothing was changed",
            asset.name
        ));
    }

    *status.write() = UpdateStatus::Installing {
        version: version.clone(),
    };
    repaint();
    if data.get(..4) != Some(b"\x7fELF") {
        return Err("Downloaded asset is not a Linux AppImage; nothing installed".into());
    }
    let target = target.to_owned();
    let health_supported = parse_version(tag).is_some_and(|v| v >= (0, 4, 0));
    tokio::task::spawn_blocking(move || replace_appimage_checked(&target, &data, health_supported))
        .await
        .map_err(|e| e.to_string())??;
    Ok(version)
}

pub fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}
fn sync_directory(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::File::open(path)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Startup health is captured before opening the window. An older still-running
/// process cannot acknowledge a newly downloaded image's health marker.
struct StartupHealth {
    target: PathBuf,
    marker: Vec<u8>,
    len: u64,
    modified: std::time::SystemTime,
    identity: Option<(u64, u64)>,
}
static STARTUP_HEALTH: parking_lot::Mutex<Option<StartupHealth>> = parking_lot::Mutex::new(None);
fn pending_marker(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() != 65 {
        return None;
    }
    let mut bytes = Vec::with_capacity(66);
    std::fs::File::open(path)
        .ok()?
        .take(66)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() == 65
        && bytes[64] == b'\n'
        && bytes[..64]
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b)))
    .then_some(bytes)
}
fn file_identity(meta: &std::fs::Metadata) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        None
    }
}
fn capture_health_for(target: PathBuf) -> Option<StartupHealth> {
    use std::io::Read;
    let marker = pending_marker(&sibling(&target, ".pending"))?;
    let meta = std::fs::symlink_metadata(&target).ok()?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 256 * 1024 * 1024 {
        return None;
    }
    let modified = meta.modified().ok()?;
    let mut image = std::fs::File::open(&target)
        .ok()?
        .take(256 * 1024 * 1024 + 1);
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = image.read(&mut buffer).ok()?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    if marker != format!("{}\n", hex(&hash.finalize())).as_bytes() {
        return None;
    }
    Some(StartupHealth {
        target,
        marker,
        len: meta.len(),
        modified,
        identity: file_identity(&meta),
    })
}
pub fn capture_startup_health() {
    if let Ok(target) = running_appimage() {
        *STARTUP_HEALTH.lock() = capture_health_for(target);
    }
}
fn acknowledge_health(health: StartupHealth) -> std::io::Result<bool> {
    let pending = sibling(&health.target, ".pending");
    let unchanged = std::fs::symlink_metadata(&health.target).is_ok_and(|meta| {
        meta.is_file()
            && !meta.file_type().is_symlink()
            && meta.len() == health.len
            && meta.modified().ok() == Some(health.modified)
            && file_identity(&meta) == health.identity
    });
    if !unchanged || pending_marker(&pending) != Some(health.marker) {
        return Ok(false);
    }
    std::fs::remove_file(pending)?;
    let _ = std::fs::remove_file(sibling(&health.target, ".pending.failures"));
    sync_directory(health.target.parent().unwrap_or(Path::new(".")))?;
    Ok(true)
}
/// Called after at least 20 seconds of native UI progress, not proof of streaming health.
pub fn confirm_startup_health() {
    let Some(health) = STARTUP_HEALTH.lock().take() else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("nexus-startup-health".into())
        .spawn(move || {
            if let Err(error) = acknowledge_health(health) {
                tracing::warn!(target: LOG, "cannot acknowledge startup health: {error}");
            }
        });
}

/// Writes `data` next to `target`, makes it executable and renames it over `target`;
/// then lets the new AppImage refresh an installed launcher and helpers.
#[cfg(test)]
fn replace_appimage(target: &Path, data: &[u8]) -> Result<(), String> {
    replace_appimage_checked(target, data, true)
}
fn replace_appimage_checked(
    target: &Path,
    data: &[u8],
    health_supported: bool,
) -> Result<(), String> {
    use std::io::Write;
    let previous = sibling(target, ".previous");
    let pending = sibling(target, ".pending");
    if pending.try_exists().map_err(|e| e.to_string())? {
        return Err("The previous update has not passed its startup check. Restart NexusOS before installing again, or use independent recovery.".into());
    }
    let old = std::fs::symlink_metadata(target).map_err(|e| e.to_string())?;
    if !old.is_file() || old.file_type().is_symlink() {
        return Err("Refusing to replace a symlink or non-file AppImage".into());
    }
    let parent = target.parent().ok_or("AppImage has no parent directory")?;
    let required = (data.len() as u64)
        .saturating_add(old.len())
        .saturating_add(4 * 1024 * 1024);
    #[cfg(target_os = "linux")]
    if nexus_platform::storage_info::space(parent).is_none_or(|space| space.available < required) {
        return Err("Cannot verify enough free space for the update and previous AppImage".into());
    }
    #[cfg(not(target_os = "linux"))]
    let _ = required;
    let tmp = sibling(target, ".new");
    let backup_tmp = sibling(target, ".previous.new");
    let marker_tmp = sibling(target, ".pending.new");
    let mut created_image = false;
    let mut created_backup = false;
    let mut created_marker = false;
    let mut write = || -> std::io::Result<()> {
        use std::fs::OpenOptions;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o700);
        }
        let mut file = options.open(&tmp)?;
        created_image = true;
        file.write_all(data)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o755))?;
        }
        file.sync_all()?;
        // A hard link retains the old inode cheaply without changing the running mount.
        // Refuse stale staging paths rather than following or overwriting them.
        std::fs::hard_link(target, &backup_tmp)?;
        created_backup = true;
        let backup = std::fs::symlink_metadata(&backup_tmp)?;
        if !backup.is_file() || backup.file_type().is_symlink() || backup.len() != old.len() {
            return Err(std::io::Error::other(
                "AppImage changed while preparing its backup",
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if (old.dev(), old.ino()) != (backup.dev(), backup.ino()) {
                return Err(std::io::Error::other("AppImage changed during backup"));
            }
        }
        std::fs::rename(&backup_tmp, &previous)?;
        // rename can be a successful no-op when both links already share an inode.
        if backup_tmp.try_exists()? {
            std::fs::remove_file(&backup_tmp)?;
        }
        created_backup = false;
        // Builds before v0.4.0 cannot acknowledge startup health. Retain their
        // previous copy but do not leave an impossible pending-health requirement.
        if health_supported {
            let mut marker_options = OpenOptions::new();
            marker_options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                marker_options.mode(0o600);
            }
            let mut marker = marker_options.open(&marker_tmp)?;
            created_marker = true;
            writeln!(marker, "{}", hex(&Sha256::digest(data)))?;
            marker.sync_all()?;
            std::fs::rename(&marker_tmp, &pending)?;
            created_marker = false;
        }
        sync_directory(parent)?;
        std::fs::rename(&tmp, target)?;
        created_image = false;
        sync_directory(parent)?;
        Ok(())
    };
    if let Err(e) = write() {
        if created_image {
            let _ = std::fs::remove_file(&tmp);
        }
        if created_backup {
            let _ = std::fs::remove_file(&backup_tmp);
        }
        if created_marker {
            let _ = std::fs::remove_file(&marker_tmp);
        }
        return Err(format!(
            "Cannot install AppImage safely: {e}. Existing current/previous copies remain available; use recovery if needed."
        ));
    }
    if installed_launcher().is_some() {
        let out = std::process::Command::new(target)
            .args(["--install", "--appimage"])
            .arg(target)
            .env("APPIMAGE_EXTRACT_AND_RUN", "1")
            .stdin(std::process::Stdio::null())
            .output();
        match out {
            Ok(o) if o.status.success() => {
                tracing::info!(target: LOG, "launcher and helper files refreshed")
            }
            Ok(o) => tracing::warn!(
                target: LOG,
                "refreshing the installation failed: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            ),
            Err(e) => tracing::warn!(target: LOG, "cannot run the new AppImage: {e}"),
        }
    }
    Ok(())
}

// The window requests exit; main consumes this only after on_exit, GPU/window drop
// and runtime shutdown. Starting earlier races the old app's input/power restoration.
static RESTART: parking_lot::Mutex<Option<PathBuf>> = parking_lot::Mutex::new(None);

/// Queue the updated executable. The caller closes the window after success.
pub fn restart() -> Result<(), String> {
    let program = installed_launcher()
        .or_else(|| running_appimage().ok())
        .ok_or("cannot find NexusOS to restart")?;
    if !program.is_file() {
        return Err("updated executable is missing".into());
    }
    *RESTART.lock() = Some(program);
    Ok(())
}

/// Called by main after normal app and runtime teardown. In Gaming Mode, the
/// wrapper must continue waiting for this process until the replacement finishes.
pub fn complete_restart() -> Result<(), String> {
    let Some(program) = RESTART.lock().take() else {
        return Ok(());
    };
    let mut command = std::process::Command::new(program);
    command.stdin(std::process::Stdio::null());
    launch_replacement(command, std::env::var_os("NEXUSOS_SESSION").is_some())
}

fn launch_replacement(mut command: std::process::Command, supervised: bool) -> Result<(), String> {
    #[cfg(unix)]
    if supervised {
        use std::os::unix::process::CommandExt;
        // exec retains the PID supervised by the old AppRun/session wrapper. A
        // spawn-and-exit lets that wrapper start Steam over the replacement app.
        return Err(format!("cannot replace NexusOS: {}", command.exec()));
    }
    // Other platforms have no NexusOS session wrapper. Desktop launch keeps its
    // normal independent process lifetime, but starts only after cleanup.
    let _ = supervised;
    command.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_kind_reads_the_packaging() {
        assert!(install_kind_from(true, true).starts_with("Flatpak"));
        assert!(install_kind_from(false, true).starts_with("AppImage"));
        assert!(install_kind_from(false, false).starts_with("development"));
    }

    fn release_fixture(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            body: (0..20).map(|i| format!("note {i}\n")).collect(),
            draft: false,
            prerelease: false,
            assets: [format!("NexusOS-{tag}{ASSET_SUFFIX}"), "SHA256SUMS".into()]
                .into_iter()
                .map(|name| Asset {
                    browser_download_url: format!(
                        "https://github.com/{REPO}/releases/download/{tag}/{name}"
                    ),
                    name,
                })
                .collect(),
        }
    }

    #[test]
    fn selected_release_requires_exact_tag_and_official_matching_assets() {
        let release = release_fixture("v0.1.38");
        assert!(validate_release(&release, Some("v0.1.38")).is_ok());
        assert!(validate_release(&release, Some("v0.1.39")).is_err());
        for tag in [
            "v0.1.38/other",
            "v0.1.38-beta",
            "v0.1.38.2",
            "../latest",
            "v0.1",
        ] {
            assert!(release_assets(&release_fixture(tag)).is_err());
        }
        for kind in 0..5 {
            let mut r = release.clone();
            match kind {
                0 => r.draft = true,
                1 => r.prerelease = true,
                2 => {
                    r.assets.pop();
                }
                3 => r.assets[0].browser_download_url = "https://example.com/app.AppImage".into(),
                _ => r.assets[0].name = "wrong-linux-x86_64.AppImage".into(),
            }
            assert!(release_assets(&r).is_err());
        }
    }

    #[test]
    fn build_picker_filters_sorts_deduplicates_and_bounds_release_notes() {
        let mut releases: Vec<_> = (1..=40)
            .map(|v| release_fixture(&format!("v0.1.{v}")))
            .collect();
        releases.push(release_fixture("v0.1.40"));
        let mut hidden = release_fixture("v9.0.0");
        hidden.prerelease = true;
        releases.push(hidden);
        let choices = build_choices(releases);
        assert_eq!(choices.len(), 30);
        assert_eq!(choices[0].tag, "v0.1.40");
        assert_eq!(choices[29].tag, "v0.1.11");
        assert_eq!(choices[0].notes.lines().count(), 12);
    }

    #[tokio::test]
    async fn choosing_a_build_only_selects_it_and_startup_check_does_not_override_it() {
        let updater = Updater::new(tokio::runtime::Handle::current(), Arc::new(|| {}), "0.1.40");
        *updater.status.write() =
            UpdateStatus::Builds(build_choices(vec![release_fixture("v0.1.38")]));
        updater.select_build("v0.1.37");
        assert!(matches!(updater.status(), UpdateStatus::Builds(_)));
        updater.select_build("v0.1.38");
        assert!(matches!(updater.status(), UpdateStatus::Selected { tag, .. } if tag == "v0.1.38"));
        updater.check(); // Must return before AppImage detection or any network request.
        assert!(matches!(updater.status(), UpdateStatus::Selected { tag, .. } if tag == "v0.1.38"));
    }

    #[cfg(unix)]
    #[test]
    fn supervised_restart_replaces_the_waited_process() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("replacement.sh");
        let pid_file = dir.path().join("replacement.pid");
        std::fs::write(&script, "printf '%s' \"$$\" > \"$NEXUSOS_TEST_PID_FILE\"\n").unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "updater::tests::supervised_restart_child",
                "--nocapture",
            ])
            .env("NEXUSOS_TEST_RESTART_SCRIPT", &script)
            .env("NEXUSOS_TEST_PID_FILE", &pid_file)
            .spawn()
            .unwrap();
        let waited_pid = child.id();
        assert!(child.wait().unwrap().success());
        let replacement_pid: u32 = std::fs::read_to_string(pid_file).unwrap().parse().unwrap();
        assert_eq!(
            replacement_pid, waited_pid,
            "the session must keep waiting on the replacement's PID"
        );
    }

    #[cfg(unix)]
    #[test]
    fn supervised_restart_child() {
        // A subprocess-only helper: never restart the parent test runner.
        let Some(script) = std::env::var_os("NEXUSOS_TEST_RESTART_SCRIPT") else {
            return;
        };
        let mut command = std::process::Command::new("/bin/sh");
        command.arg(script);
        let result = launch_replacement(command, true);
        panic!("successful exec must not return: {result:?}");
    }

    #[cfg(unix)]
    #[test]
    fn failed_supervised_restart_returns_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let command = std::process::Command::new(dir.path().join("missing-executable"));
        assert!(
            launch_replacement(command, true)
                .unwrap_err()
                .contains("cannot replace NexusOS")
        );
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("v0.1.10", "0.1.9"));
        assert!(is_newer("0.2.0", "0.1.99"));
        assert!(!is_newer("v0.1.5", "0.1.5"));
        assert!(!is_newer("v0.1.4", "0.1.5"));
        assert!(!is_newer("garbage", "0.1.5"));
        assert_eq!(parse_version("v1.2.3-rc1"), Some((1, 2, 3)));
        assert_eq!(parse_version("2"), Some((2, 0, 0)));
    }

    #[test]
    fn finds_checksums() {
        let h = "a".repeat(64);
        let sums = format!(
            "{h}  NexusOS-0.1.6-linux-x86_64.AppImage\n{}  other\n",
            "b".repeat(64)
        );
        assert_eq!(
            checksum_for(&sums, "NexusOS-0.1.6-linux-x86_64.AppImage"),
            Some(h.clone())
        );
        assert_eq!(checksum_for(&sums, "missing"), None);
        assert_eq!(
            checksum_for(&format!("{h} *x.AppImage"), "x.AppImage"),
            Some(h)
        );
        assert_eq!(checksum_for("short  x", "x"), None);
    }

    #[test]
    fn a_legacy_build_is_not_required_to_acknowledge_a_protocol_it_cannot_support() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("NexusOS.AppImage");
        std::fs::write(&target, b"current").unwrap();
        replace_appimage_checked(&target, b"legacy", false).unwrap();
        assert!(!sibling(&target, ".pending").exists());
        assert_eq!(
            std::fs::read(sibling(&target, ".previous")).unwrap(),
            b"current"
        );
    }
    #[test]
    fn backup_same_inode_after_recovery_does_not_strand_a_staging_link() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("NexusOS.AppImage");
        std::fs::write(&target, b"restored").unwrap();
        std::fs::hard_link(&target, sibling(&target, ".previous")).unwrap();
        replace_appimage_checked(&target, b"next", false).unwrap();
        assert!(!sibling(&target, ".previous.new").exists());
        replace_appimage_checked(&target, b"next again", false).unwrap();
        assert_eq!(
            std::fs::read(sibling(&target, ".previous")).unwrap(),
            b"next"
        );
    }

    #[test]
    fn retained_previous_and_startup_marker_require_the_new_image_to_be_acknowledged() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("NexusOS.AppImage");
        std::fs::write(&target, b"known old").unwrap();
        assert!(capture_health_for(target.clone()).is_none());
        replace_appimage(&target, b"new candidate").unwrap();
        assert_eq!(
            std::fs::read(sibling(&target, ".previous")).unwrap(),
            b"known old"
        );
        assert!(replace_appimage(&target, b"another").is_err());
        let health = capture_health_for(target.clone()).unwrap();
        assert!(acknowledge_health(health).unwrap());
        assert!(!sibling(&target, ".pending").exists());
        replace_appimage(&target, b"another").unwrap();
        assert_eq!(
            std::fs::read(sibling(&target, ".previous")).unwrap(),
            b"new candidate"
        );
    }
    #[test]
    fn stale_health_and_malformed_markers_never_acknowledge_another_installation() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("NexusOS.AppImage");
        std::fs::write(&target, b"old").unwrap();
        replace_appimage(&target, b"candidate").unwrap();
        let health = capture_health_for(target.clone()).unwrap();
        let replacement = dir.path().join("replacement");
        std::fs::write(&replacement, b"different image").unwrap();
        std::fs::rename(&replacement, &target).unwrap();
        assert!(!acknowledge_health(health).unwrap());
        assert!(sibling(&target, ".pending").exists());
        assert!(capture_health_for(target.clone()).is_none());
        for marker in [b"short".as_slice(), &[b'x'; 65]] {
            std::fs::write(sibling(&target, ".pending"), marker).unwrap();
            assert!(capture_health_for(target.clone()).is_none());
        }
    }
    #[cfg(unix)]
    #[test]
    fn staged_update_refuses_symlinks_without_overwriting_or_unlinking_their_targets() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("NexusOS.AppImage");
        let victim = dir.path().join("private");
        std::fs::write(&victim, b"keep").unwrap();
        symlink(&victim, &target).unwrap();
        assert!(replace_appimage(&target, b"new").is_err());
        std::fs::remove_file(&target).unwrap();
        std::fs::write(&target, b"old").unwrap();
        for suffix in [".new", ".previous.new", ".pending.new"] {
            let path = sibling(&target, suffix);
            symlink(&victim, &path).unwrap();
            assert!(replace_appimage(&target, b"new").is_err());
            assert!(
                std::fs::symlink_metadata(&path)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
            assert_eq!(std::fs::read(&target).unwrap(), b"old");
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn replace_is_atomic_and_executable() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("NexusOS.AppImage");
        std::fs::write(&target, b"old").unwrap();
        // HOME without a launcher: no installer run.
        replace_appimage(&target, b"new").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111);
        }
    }
}
