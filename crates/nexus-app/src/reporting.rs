//! Opt-in public GitHub issue submission, owned by a bounded background worker.
//! Credentials live in the OS keyring or an explicitly selected private device file. Raw application logs are never uploaded.

use crate::{state::Repaint, stutter::StutterReport};
use crossbeam_channel::{Receiver, Sender};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

const API: &str = "https://api.github.com/repos/amascaro08/NexusOS/issues";
const HOUR: u64 = 3600;
const DAY: u64 = 86400;
const KEY: &str = "github_issue_token";

pub enum Command {
    Wake,
    Configure(String),
    Probe,
    CheckAuthentication,
    UseSavedOnDevice,
    ConfigureDevice(String),
    Forget,
    Capture(Box<StutterReport>),
    SubmitReport(Box<StutterReport>),
    Submit,
    Flush(Sender<()>),
}
// Commands may contain a secret. Never derive Debug or log command arguments.

#[derive(Serialize, Deserialize)]
struct Pending {
    report: StutterReport,
    attempted: bool,
    blocked: bool,
    #[serde(default)]
    rejection: Option<u16>,
}

#[derive(Default, Serialize, Deserialize)]
struct Ledger {
    attempts: Vec<u64>,
    not_before: u64,
}
impl Ledger {
    fn allowed(&mut self, now: u64) -> bool {
        self.attempts.retain(|at| now.saturating_sub(*at) < DAY);
        now >= self.not_before
            && self.attempts.len() < 3
            && self
                .attempts
                .last()
                .is_none_or(|at| now.saturating_sub(*at) >= HOUR)
    }
    fn retry_wait(&mut self, now: u64) -> Duration {
        self.attempts.retain(|at| now.saturating_sub(*at) < DAY);
        let mut deadline = self.not_before;
        if let Some(last) = self.attempts.last() {
            deadline = deadline.max(last.saturating_add(HOUR));
        }
        if self.attempts.len() >= 3 {
            // Counts can exceed three in a corrupt-but-valid ledger. Wait until
            // enough entries expire; never reduce the cap to a periodic retry.
            let mut attempts = self.attempts.clone();
            attempts.sort_unstable();
            deadline = deadline.max(attempts[attempts.len() - 3].saturating_add(DAY));
        }
        Duration::from_secs(deadline.saturating_sub(now).clamp(1, DAY))
    }
}

pub struct Reporter {
    tx: Sender<Command>,
    status: Arc<RwLock<String>>,
    enabled: Arc<AtomicBool>,
    streaming: Arc<AtomicBool>,
}
impl Reporter {
    pub fn spawn(runtime: tokio::runtime::Handle, repaint: Repaint) -> Self {
        let (tx, rx) = crossbeam_channel::bounded(4);
        let status = Arc::new(RwLock::new(
            "Credential not checked. Open reporting setup to check saved credentials.".into(),
        ));
        let enabled = Arc::new(AtomicBool::new(false));
        let streaming = Arc::new(AtomicBool::new(false));
        let (st, en, busy) = (status.clone(), enabled.clone(), streaming.clone());
        let _ = std::thread::Builder::new()
            .name("nexus-reports".into())
            .spawn(move || {
                let set_status = |message: String| {
                    *st.write() = message;
                    repaint();
                };
                let Some(dir) = crate::settings::data_dir().map(|p| p.join("stutter-reports"))
                else {
                    set_status("Report storage is unavailable; nothing will be uploaded.".into());
                    return;
                };
                run(rx, &dir, &runtime, &en, &busy, &set_status, &OsCredentials);
            });
        Self {
            tx,
            status,
            enabled,
            streaming,
        }
    }
    pub fn status(&self) -> String {
        self.status.read().clone()
    }
    pub fn send(&self, command: Command) {
        self.enqueue(command);
    }
    pub fn enqueue(&self, command: Command) -> bool {
        match self.tx.try_send(command) {
            Ok(()) => true,
            Err(crossbeam_channel::TrySendError::Full(_)) => {
                *self.status.write() = "Reporting worker is busy; request was not queued.".into();
                false
            }
            Err(crossbeam_channel::TrySendError::Disconnected(_)) => {
                *self.status.write() =
                    "Reporting worker is unavailable. Restart NexusOS or save diagnostic logs."
                        .into();
                false
            }
        }
    }
    /// State changes interrupt the worker's command/deadline wait. If the bounded
    /// queue is full, an already queued command will wake it and read these flags.
    pub fn set_activity(&self, enabled: bool, streaming: bool) {
        let changed_enabled = self.enabled.swap(enabled, Ordering::Relaxed) != enabled;
        let changed_streaming = self.streaming.swap(streaming, Ordering::Relaxed) != streaming;
        if changed_enabled || changed_streaming {
            // A wake is advisory; dropping it when commands are queued is safe and
            // must not overwrite the useful upload status with a "busy" message.
            let _ = self.tx.try_send(Command::Wake);
        }
    }
    pub fn pause_and_flush(&self) {
        self.streaming.store(true, Ordering::Relaxed);
        let (tx, rx) = crossbeam_channel::bounded(1);
        if self.tx.try_send(Command::Flush(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }
}

pub fn valid_token(token: &str) -> bool {
    token.starts_with("github_pat_")
        && (40..=256).contains(&token.len())
        && token
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new("nexusos-diagnostics", KEY)
        .map_err(|_| "OS credential store unavailable".into())
}
trait Credentials {
    fn load(&self) -> Result<String, String>;
    fn save(&self, token: &str) -> Result<(), String>;
    fn remove(&self) -> Result<(), String>;
    fn save_device(&self, _: &str) -> Result<(), String> {
        Err("Device credential storage is unavailable on this platform".into())
    }
}
struct OsCredentials;
impl Credentials for OsCredentials {
    fn load(&self) -> Result<String, String> {
        if let Some(token) = device_credential::load(&device_path()?)? {
            return Ok(token);
        }
        entry()?.get_password().map_err(|e| match e {
            keyring::Error::NoEntry => "No saved GitHub credential found in this session. Check the same NexusOS installation in Desktop Mode.".into(),
            _ => "OS credential store is locked or unavailable in this session. In Desktop Mode, open setup and choose Use saved token in Gaming Mode.".into(),
        })
    }
    fn save(&self, token: &str) -> Result<(), String> {
        entry()?.set_password(token).map_err(|_| -> String {
            "Could not save GitHub credential. Unlock the OS credential store in Desktop Mode."
                .into()
        })?;
        device_credential::remove(&device_path()?)
    }
    fn save_device(&self, token: &str) -> Result<(), String> {
        device_credential::save(&device_path()?, token)
    }
    fn remove(&self) -> Result<(), String> {
        device_credential::remove(&device_path()?)?;
        match entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("Could not remove credential from OS store".into()),
        }
    }
}
mod device_credential;
fn device_path() -> Result<std::path::PathBuf, String> {
    crate::settings::data_dir()
        .map(|p| p.join("reporting-auth").join("token"))
        .ok_or_else(|| "Device credential storage is unavailable".into())
}

/// One-time local setup; invoked before logging, networking or window creation.
pub fn configure_device_interactively() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        use std::io::IsTerminal;
        if !std::io::stdin().is_terminal() {
            return Err("Run this command in a Desktop Mode terminal; never pass the token as a command argument or pipe.".into());
        }
        eprintln!(
            "This stores a GitHub reporting token in a private, unencrypted file for this Linux user. Automatic uploads remain unchanged. Press Ctrl+C to cancel."
        );
        let output = std::process::Command::new("systemd-ask-password")
            .args(["--timeout=120", "--echo=no", "GitHub fine-grained token:"])
            .stdin(std::process::Stdio::inherit())
            .stderr(std::process::Stdio::inherit())
            .output()
            .map_err(
                |_| "Could not open hidden input. Use reporting setup in Desktop Mode instead.",
            )?;
        if !output.status.success() {
            return Err("Credential setup cancelled or timed out".into());
        }
        let token = String::from_utf8(output.stdout).map_err(|_| "Invalid token input")?;
        let token = token.trim_end_matches(['\r', '\n']);
        if !valid_token(token) {
            return Err("Invalid fine-grained GitHub token format".into());
        }
        OsCredentials.save_device(token)
    }
    #[cfg(not(target_os = "linux"))]
    Err("Terminal credential setup is available on Linux. Use reporting setup in the app.".into())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Report storage could not be read".into()),
    };
    let mut bytes = Vec::new();
    file.take(64_001)
        .read_to_end(&mut bytes)
        .map_err(|_| "Report storage read failed")?;
    if bytes.len() > 64_000 {
        return Err("Saved report exceeded its size limit".into());
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| "Saved report data is invalid; automatic upload stopped".into())
}
fn write<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    use std::io::Write;
    std::fs::create_dir_all(path.parent().ok_or("Invalid storage path")?)
        .map_err(|_| "Cannot create report storage")?;
    let bytes = serde_json::to_vec(value).map_err(|_| "Cannot encode report")?;
    if bytes.len() > 64_000 {
        return Err("Report storage size limit exceeded".into());
    }
    let tmp = path.with_extension("tmp");
    let mut options = std::fs::OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&tmp)
        .map_err(|_| "Cannot write report storage")?;
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| "Cannot save report storage")?;
    std::fs::rename(tmp, path).map_err(|_| "Cannot replace saved report".into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthError {
    Rejected(u16, u64),
    Unavailable,
}
trait ReportService {
    fn authenticate(&self, runtime: &tokio::runtime::Handle, token: &str) -> Result<(), AuthError>;
    fn submit(
        &self,
        runtime: &tokio::runtime::Handle,
        token: &str,
        version: &str,
        body: &str,
    ) -> Result<String, UploadError>;
}
struct GitHubService;
impl ReportService for GitHubService {
    fn authenticate(&self, runtime: &tokio::runtime::Handle, token: &str) -> Result<(), AuthError> {
        runtime.block_on(check_authentication("https://api.github.com/user", token))
    }
    fn submit(
        &self,
        runtime: &tokio::runtime::Handle,
        token: &str,
        version: &str,
        body: &str,
    ) -> Result<String, UploadError> {
        runtime.block_on(post(API, token, version, body))
    }
}
fn rejection_message(code: u16) -> String {
    match code {
        401 => "GitHub did not accept the reporting credential (HTTP 401). Replace an expired, revoked or incorrect token in reporting setup, then test GitHub sign-in. The report remains local; Xbox sign-in is separate.".into(),
        403 => "GitHub refused this request (HTTP 403). Check NexusOS repository access and Issues read/write permission, and respect any server cooldown. The report remains local.".into(),
        404 => "GitHub could not access this repository with the reporting credential (HTTP 404). Check the selected repository and token access. The report remains local.".into(),
        429 => "GitHub is throttling requests (HTTP 429). The report remains local until the server cooldown ends.".into(),
        _ => format!("GitHub rejected the report (HTTP {code}); it remains local. Check reporting setup and report validity."),
    }
}
async fn check_authentication(endpoint: &str, token: &str) -> Result<(), AuthError> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| AuthError::Unavailable)?;
    let response = client
        .get(endpoint)
        .bearer_auth(token)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2026-03-10")
        .header("User-Agent", "NexusOS-diagnostics")
        .send()
        .await
        .map_err(|_| AuthError::Unavailable)?;
    let code = response.status().as_u16();
    if code == 200 {
        return Ok(());
    } // Never read/log/store the account response body.
    if !matches!(code, 401 | 403 | 429) {
        return Err(AuthError::Unavailable);
    }
    let retry = response
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());
    let exhausted = response
        .headers()
        .get("x-ratelimit-remaining")
        .is_some_and(|v| v == "0");
    let reset = exhausted
        .then(|| {
            response
                .headers()
                .get("x-ratelimit-reset")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
        })
        .flatten()
        .unwrap_or(0);
    let deadline = retry
        .map(|s| now().saturating_add(s.max(60)))
        .unwrap_or_else(|| {
            if code == 429 {
                now().saturating_add(60)
            } else {
                0
            }
        })
        .max(reset);
    Err(AuthError::Rejected(code, deadline))
}

fn run(
    rx: Receiver<Command>,
    dir: &Path,
    runtime: &tokio::runtime::Handle,
    enabled: &AtomicBool,
    streaming: &AtomicBool,
    status: &dyn Fn(String),
    credentials: &dyn Credentials,
) {
    run_with_service(
        rx,
        dir,
        runtime,
        enabled,
        streaming,
        status,
        ReportBackend {
            credentials,
            service: &GitHubService,
        },
    );
}

struct ReportBackend<'a> {
    credentials: &'a dyn Credentials,
    service: &'a dyn ReportService,
}

fn run_with_service(
    rx: Receiver<Command>,
    dir: &Path,
    runtime: &tokio::runtime::Handle,
    enabled: &AtomicBool,
    streaming: &AtomicBool,
    status: &dyn Fn(String),
    backend: ReportBackend<'_>,
) {
    let ReportBackend {
        credentials,
        service,
    } = backend;
    let pending_path = dir.join("latest.json");
    let ledger_path = dir.join("uploads.json");
    let (mut pending, mut ledger) =
        match (read::<Pending>(&pending_path), read::<Ledger>(&ledger_path)) {
            (Ok(p), Ok(l)) => (p, l.unwrap_or_default()),
            _ => {
                status(
                    "Invalid reporting storage; uploads are stopped. See reporting documentation."
                        .into(),
                );
                return;
            }
        };
    let mut manual = false;
    let mut next_auth_check = 0;
    loop {
        let may_retry = enabled.load(Ordering::Relaxed)
            && !streaming.load(Ordering::Relaxed)
            && pending.as_ref().is_some_and(|p| !p.attempted && !p.blocked);
        let command = if may_retry {
            rx.recv_timeout(ledger.retry_wait(now()))
        } else {
            // No work: sleep until a command/state change. In particular, opt-out,
            // gameplay and already-attempted reports need no periodic timer.
            rx.recv()
                .map_err(|_| crossbeam_channel::RecvTimeoutError::Disconnected)
        };
        match command {
            Ok(Command::Wake) => {}
            Ok(Command::Probe) => {
                status(match credentials.load() {
                    Ok(token) if valid_token(&token) => "Saved GitHub credential is accessible in this session. GitHub permission is checked only when submitting a report.".into(),
                    Ok(_) => "Saved credential has an unsupported format; replace it in setup.".into(),
                    Err(e) => e,
                });
                continue;
            }
            Ok(Command::CheckAuthentication) => {
                if streaming.load(Ordering::Relaxed) {
                    status(
                        "Finish the stream before checking GitHub sign-in; nothing was uploaded."
                            .into(),
                    );
                    continue;
                }
                if now() < next_auth_check || now() < ledger.not_before {
                    status("Wait for the GitHub check/server cooldown before checking again. Nothing uploaded.".into());
                    continue;
                }
                next_auth_check = now().saturating_add(30);
                status(match credentials.load() {
                    Ok(token) if valid_token(&token) => match service.authenticate(runtime, &token) {
                        Ok(()) => "GitHub accepted this credential. No report uploaded. Issues read/write access to NexusOS is checked when submitting a report.".into(),
                        Err(AuthError::Rejected(code, deadline)) => {
                            ledger.not_before = ledger.not_before.max(deadline);
                            let _ = write(&ledger_path, &ledger);
                            rejection_message(code)
                        },
                        Err(AuthError::Unavailable) => "Could not check GitHub sign-in. Nothing uploaded; check the connection and retry later.".into(),
                    },
                    _ => "No accessible valid-format reporting credential. Save one in setup before testing GitHub sign-in.".into(),
                });
                continue;
            }
            Ok(Command::UseSavedOnDevice) => {
                let result = credentials.load().and_then(|token| {
                    if !valid_token(&token) {
                        return Err("Saved credential has an unsupported format".into());
                    }
                    credentials.save_device(&token)
                });
                if result.is_ok()
                    && let Some(p) = &mut pending
                {
                    p.blocked = false;
                    p.rejection = None;
                    let _ = write(&pending_path, p);
                }
                status(result.map_or_else(|e| e, |()| "Credential saved in a private local file for Desktop and Gaming Mode. Upload preference unchanged.".into()));
                continue;
            }
            Ok(command @ (Command::Configure(_) | Command::ConfigureDevice(_))) => {
                let (token, on_device) = match command {
                    Command::Configure(token) => (token, false),
                    Command::ConfigureDevice(token) => (token, true),
                    _ => unreachable!(),
                };
                if !valid_token(&token) {
                    status("Enter a fine-grained GitHub token for this repository with Issues read/write permission.".into());
                    continue;
                }
                let result = if on_device {
                    credentials.save_device(&token)
                } else {
                    credentials.save(&token)
                };
                drop(token);
                if let Err(e) = result {
                    status(e);
                    continue;
                }
                if let Some(p) = &mut pending {
                    p.blocked = false;
                    p.rejection = None;
                    let _ = write(&pending_path, p);
                }
                status(
                    "GitHub credential saved. Enable automatic public reports when ready.".into(),
                );
            }
            Ok(Command::Forget) => {
                enabled.store(false, Ordering::Relaxed);
                match credentials.remove() {
                    Ok(()) => status("GitHub credential removed; uploads disabled.".into()),
                    Err(e) => status(e),
                }
            }
            Ok(command @ (Command::Capture(_) | Command::SubmitReport(_))) => {
                let (report, requested) = match command {
                    Command::Capture(report) => (report, false),
                    Command::SubmitReport(report) => (report, true),
                    _ => unreachable!(),
                };
                let same = pending.as_ref().filter(|old| old.report.id == report.id);
                let p = Pending {
                    report: *report,
                    attempted: same.is_some_and(|old| old.attempted),
                    blocked: same.is_some_and(|old| old.blocked),
                    rejection: same.and_then(|old| old.rejection),
                };
                if p.report.markdown().is_err() || write(&pending_path, &p).is_err() {
                    status("Could not save the bounded stutter report; nothing uploaded.".into());
                    continue;
                }
                pending = Some(p);
                manual |= requested;
                status(if requested && streaming.load(Ordering::Relaxed) {
                    "Current stutter report saved locally; upload queued until the stream disconnects.".into()
                } else {
                    "Stutter diagnostics saved locally. Public upload waits until gameplay ends."
                        .into()
                });
            }
            Ok(Command::Submit) => {
                manual = pending.is_some();
                if !manual {
                    status("No saved stutter report yet. Mark a stutter and finish the stream, then submit it.".into());
                } else if streaming.load(Ordering::Relaxed) {
                    status("Saved report upload queued until the stream disconnects.".into());
                }
            }
            Ok(Command::Flush(reply)) => {
                let _ = reply.send(());
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }
        if streaming.load(Ordering::Relaxed) || !(manual || enabled.load(Ordering::Relaxed)) {
            continue;
        }
        let Some(p) = &mut pending else {
            continue;
        };
        let requested = manual;
        manual = false;
        if p.attempted || p.blocked {
            if requested {
                status(if p.attempted {
                    "This report was already attempted. Check GitHub or the prior result before submitting another report.".into()
                } else {
                    p.rejection.map_or_else(|| "This report remains local; check GitHub reporting setup and the previous error.".into(), rejection_message)
                });
            }
            continue;
        }
        if !ledger.allowed(now()) {
            status(
                "Report retained locally; uploads are limited to one per hour and three per day."
                    .into(),
            );
            continue;
        }
        let body = match p.report.markdown() {
            Ok(b) => b,
            Err(e) => {
                p.blocked = true;
                let _ = write(&pending_path, p);
                status(e);
                continue;
            }
        };
        let token = match credentials.load() {
            Ok(t) if valid_token(&t) => t,
            _ => {
                p.blocked = true;
                let _ = write(&pending_path, p);
                status(
                    "Stutter report is local only. Configure GitHub reporting to upload it.".into(),
                );
                continue;
            }
        };
        // Read-only authentication preflight cannot create an issue or consume a POST attempt.
        // Discard the response body and keep all account information out of reports/logs.
        match service.authenticate(runtime, &token) {
            Ok(()) => {}
            Err(AuthError::Rejected(code, deadline)) => {
                p.blocked = code != 429;
                p.rejection = Some(code);
                ledger.not_before = ledger.not_before.max(deadline);
                let _ = write(&pending_path, p);
                let _ = write(&ledger_path, &ledger);
                status(rejection_message(code));
                continue;
            }
            Err(AuthError::Unavailable) => {
                ledger.not_before = ledger.not_before.max(now().saturating_add(60));
                let _ = write(&ledger_path, &ledger);
                status("GitHub sign-in check unavailable; report remains local and no upload was attempted.".into());
                continue;
            }
        }
        if streaming.load(Ordering::Relaxed) {
            manual = requested;
            status("Report remains local; upload waits until the stream disconnects.".into());
            continue;
        }
        // Persist before POST: a crash or ambiguous timeout must never blindly create
        // the same public issue again. An unsuccessful report remains available locally.
        p.attempted = true;
        ledger.attempts.push(now());
        if write(&pending_path, p).is_err() || write(&ledger_path, &ledger).is_err() {
            status("Upload stopped because its attempt could not be saved safely.".into());
            continue;
        }
        status("Submitting structured stutter diagnostics to GitHub…".into());
        let result = service.submit(runtime, &token, &p.report.version, &body);
        drop(token);
        match result {
            Ok(url) => status(format!("Report submitted: {url}")),
            Err(UploadError::Rejected(code, retry_at)) => {
                p.attempted = false; p.blocked = code != 429; p.rejection = Some(code);
                ledger.not_before = ledger.not_before.max(retry_at);
                let _ = write(&pending_path, p); let _ = write(&ledger_path, &ledger);
                status(rejection_message(code));
            }
            Err(UploadError::Uncertain) => status("Upload result is unknown. Report retained locally and will not be retried automatically; check GitHub before submitting it manually.".into()),
        }
    }
}

enum UploadError {
    Rejected(u16, u64),
    Uncertain,
}
async fn post(
    endpoint: &str,
    token: &str,
    version: &str,
    body: &str,
) -> Result<String, UploadError> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| UploadError::Uncertain)?;
    let response = client.post(endpoint).bearer_auth(token).header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2026-03-10").header("User-Agent", "NexusOS-diagnostics")
        .json(&serde_json::json!({"title": format!("[NexusOS stutter report] v{version}"), "body": body}))
        .send().await.map_err(|_| UploadError::Uncertain)?;
    let code = response.status().as_u16();
    if code != 201 {
        if !matches!(code, 401 | 403 | 404 | 422 | 429) {
            return Err(UploadError::Uncertain);
        }
        let retry = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(HOUR);
        let reset = response
            .headers()
            .get("x-ratelimit-reset")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        return Err(UploadError::Rejected(
            code,
            now().saturating_add(retry.max(60)).max(reset),
        ));
    }
    // A successful POST must not be retried even if its response body is unreadable.
    // The canonical repository issues URL is usable without reading arbitrary content.
    Ok("https://github.com/amascaro08/NexusOS/issues".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct NoNetwork;
    impl ReportService for NoNetwork {
        fn authenticate(&self, _: &tokio::runtime::Handle, _: &str) -> Result<(), AuthError> {
            panic!("Unexpected network authentication in an isolated test")
        }
        fn submit(
            &self,
            _: &tokio::runtime::Handle,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<String, UploadError> {
            panic!("Unexpected issue submission in an isolated test")
        }
    }
    fn run(
        rx: Receiver<Command>,
        dir: &Path,
        runtime: &tokio::runtime::Handle,
        enabled: &AtomicBool,
        streaming: &AtomicBool,
        status: &dyn Fn(String),
        credentials: &dyn Credentials,
    ) {
        run_with_service(
            rx,
            dir,
            runtime,
            enabled,
            streaming,
            status,
            ReportBackend {
                credentials,
                service: &NoNetwork,
            },
        );
    }

    struct FakeCredential(parking_lot::Mutex<String>);
    impl Credentials for FakeCredential {
        fn load(&self) -> Result<String, String> {
            Ok(self.0.lock().clone())
        }
        fn save(&self, value: &str) -> Result<(), String> {
            *self.0.lock() = value.to_owned();
            Ok(())
        }
        fn remove(&self) -> Result<(), String> {
            panic!("not requested")
        }
    }
    #[derive(Default)]
    struct FakeService {
        checks: std::sync::atomic::AtomicUsize,
        posts: std::sync::atomic::AtomicUsize,
    }
    impl ReportService for FakeService {
        fn authenticate(&self, _: &tokio::runtime::Handle, token: &str) -> Result<(), AuthError> {
            self.checks.fetch_add(1, Ordering::Relaxed);
            if token.ends_with('a') {
                Err(AuthError::Rejected(401, 0))
            } else {
                Ok(())
            }
        }
        fn submit(
            &self,
            _: &tokio::runtime::Handle,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<String, UploadError> {
            self.posts.fetch_add(1, Ordering::Relaxed);
            Ok("https://github.com/amascaro08/NexusOS/issues/1".into())
        }
    }

    #[test]
    fn rejected_authentication_never_posts_or_consumes_an_upload_attempt_and_replacement_recovers()
    {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let credentials = FakeCredential(parking_lot::Mutex::new(format!(
            "github_pat_{}",
            "a".repeat(40)
        )));
        let service = FakeService::default();
        let messages = parking_lot::Mutex::new(Vec::new());
        for phase in 0..2 {
            let (tx, rx) = crossbeam_channel::unbounded();
            if phase == 0 {
                let report = fixture_report();
                tx.send(Command::SubmitReport(Box::new(report.clone())))
                    .unwrap();
                tx.send(Command::Capture(Box::new(report))).unwrap();
                tx.send(Command::Submit).unwrap();
            } else {
                tx.send(Command::Configure(format!("github_pat_{}", "b".repeat(40))))
                    .unwrap();
                tx.send(Command::Submit).unwrap();
                tx.send(Command::Submit).unwrap(); // A success must not be blindly repeated.
            }
            drop(tx);
            run_with_service(
                rx,
                dir.path(),
                runtime.handle(),
                &AtomicBool::new(false),
                &AtomicBool::new(false),
                &|s| messages.lock().push(s),
                ReportBackend {
                    credentials: &credentials,
                    service: &service,
                },
            );
            let pending = read::<Pending>(&dir.path().join("latest.json"))
                .unwrap()
                .unwrap();
            let ledger = read::<Ledger>(&dir.path().join("uploads.json"))
                .unwrap()
                .unwrap_or_default();
            if phase == 0 {
                assert!(!pending.attempted && pending.blocked);
                assert_eq!(pending.rejection, Some(401));
                assert!(ledger.attempts.is_empty());
                assert_eq!(service.posts.load(Ordering::Relaxed), 0);
            } else {
                assert!(pending.attempted && !pending.blocked);
                assert_eq!(pending.rejection, None);
                assert_eq!(ledger.attempts.len(), 1);
                assert_eq!(service.posts.load(Ordering::Relaxed), 1);
            }
        }
        assert_eq!(service.checks.load(Ordering::Relaxed), 2);
        let messages = messages.lock();
        assert!(messages.iter().any(|m| m.contains("HTTP 401")));
        assert!(messages.iter().any(|m| m.contains("Report submitted")));
        assert!(messages.iter().all(|m| !m.contains("github_pat_")));
    }

    #[test]
    fn authentication_check_is_explicit_read_only_rate_limited_and_deferred_during_play() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        tx.send(Command::CheckAuthentication).unwrap();
        drop(tx);
        let messages = parking_lot::Mutex::new(Vec::new());
        run(
            rx,
            dir.path(),
            runtime.handle(),
            &AtomicBool::new(false),
            &AtomicBool::new(true),
            &|s| messages.lock().push(s),
            &NoCredentials,
        );
        assert!(
            messages
                .lock()
                .iter()
                .any(|m| m.contains("Finish the stream"))
        );
        let credentials = FakeCredential(parking_lot::Mutex::new(format!(
            "github_pat_{}",
            "b".repeat(40)
        )));
        let service = FakeService::default();
        let (tx, rx) = crossbeam_channel::unbounded();
        tx.send(Command::CheckAuthentication).unwrap();
        tx.send(Command::CheckAuthentication).unwrap();
        drop(tx);
        run_with_service(
            rx,
            dir.path(),
            runtime.handle(),
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            &|s| messages.lock().push(s),
            ReportBackend {
                credentials: &credentials,
                service: &service,
            },
        );
        assert_eq!(service.checks.load(Ordering::Relaxed), 1);
        assert_eq!(service.posts.load(Ordering::Relaxed), 0);
        assert!(!dir.path().join("uploads.json").exists());
        assert!(
            messages
                .lock()
                .iter()
                .any(|m| m.contains("GitHub accepted"))
        );
    }

    #[test]
    fn gameplay_start_during_authentication_defers_the_post_and_preserves_manual_intent() {
        struct StartsPlaying {
            checks: std::sync::atomic::AtomicUsize,
            posts: std::sync::atomic::AtomicUsize,
            streaming: std::sync::Arc<AtomicBool>,
            checked: Sender<()>,
        }
        impl ReportService for StartsPlaying {
            fn authenticate(&self, _: &tokio::runtime::Handle, _: &str) -> Result<(), AuthError> {
                if self.checks.fetch_add(1, Ordering::Relaxed) == 0 {
                    self.streaming.store(true, Ordering::Relaxed);
                    self.checked.send(()).unwrap();
                }
                Ok(())
            }
            fn submit(
                &self,
                _: &tokio::runtime::Handle,
                _: &str,
                _: &str,
                _: &str,
            ) -> Result<String, UploadError> {
                assert!(!self.streaming.load(Ordering::Relaxed));
                self.posts.fetch_add(1, Ordering::Relaxed);
                Ok("https://github.com/amascaro08/NexusOS/issues/1".into())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let streaming = Arc::new(AtomicBool::new(false));
        let (checked, ready) = crossbeam_channel::bounded(1);
        let service = Arc::new(StartsPlaying {
            checks: std::sync::atomic::AtomicUsize::new(0),
            posts: std::sync::atomic::AtomicUsize::new(0),
            streaming: streaming.clone(),
            checked,
        });
        let (tx, rx) = crossbeam_channel::unbounded();
        let path = dir.path().to_owned();
        let handle = runtime.handle().clone();
        let backend = service.clone();
        let active = streaming.clone();
        let worker = std::thread::spawn(move || {
            let credentials = FakeCredential(parking_lot::Mutex::new(format!(
                "github_pat_{}",
                "b".repeat(40)
            )));
            run_with_service(
                rx,
                &path,
                &handle,
                &AtomicBool::new(false),
                &active,
                &|_| {},
                ReportBackend {
                    credentials: &credentials,
                    service: &*backend,
                },
            );
        });
        tx.send(Command::SubmitReport(Box::new(fixture_report())))
            .unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        let (flushed, done) = crossbeam_channel::bounded(1);
        tx.send(Command::Flush(flushed)).unwrap();
        done.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(service.posts.load(Ordering::Relaxed), 0);
        streaming.store(false, Ordering::Relaxed);
        tx.send(Command::Wake).unwrap();
        let (flushed, done) = crossbeam_channel::bounded(1);
        tx.send(Command::Flush(flushed)).unwrap();
        done.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(tx);
        worker.join().unwrap();
        assert_eq!(service.posts.load(Ordering::Relaxed), 1);
        assert_eq!(service.checks.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn authentication_http_uses_get_and_discards_profile_data_with_specific_401_and_cooldown()
    {
        use std::io::{Read, Write};
        for code in [200, 401, 403, 429, 500] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let endpoint = format!("http://{}/user", listener.local_addr().unwrap());
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = Vec::new();
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    let mut buf = [0; 2048];
                    let n = stream.read(&mut buf).unwrap();
                    assert!(n > 0);
                    request.extend_from_slice(&buf[..n]);
                    assert!(request.len() < 16000);
                }
                let request = String::from_utf8(request).unwrap();
                assert!(request.starts_with("GET /user HTTP/1.1"));
                let body = "{\"login\":\"must-not-be-retained\"}";
                let response = format!(
                    "HTTP/1.1 {code} Test\r\nContent-Length: {}\r\nRetry-After: 120\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).unwrap();
            });
            let started = now();
            let result = check_authentication(&endpoint, "test-credential").await;
            match code {
                200 => assert_eq!(result, Ok(())),
                401 | 403 | 429 => assert!(
                    matches!(result,Err(AuthError::Rejected(actual,deadline)) if actual==code && deadline>=started+120)
                ),
                _ => assert_eq!(result, Err(AuthError::Unavailable)),
            }
            assert!(!format!("{result:?}").contains("must-not-be-retained"));
            server.join().unwrap();
        }
    }

    struct NoCredentials;
    impl Credentials for NoCredentials {
        fn load(&self) -> Result<String, String> {
            panic!("Credentials must not be accessed");
        }
        fn save(&self, _: &str) -> Result<(), String> {
            panic!("Credentials must not be accessed");
        }
        fn remove(&self) -> Result<(), String> {
            panic!("Credentials must not be accessed");
        }
    }

    fn fixture_report() -> StutterReport {
        let mut monitor = crate::stutter::Monitor::default();
        monitor.begin(0.0, "0.1.39", true, 50, 60);
        monitor.mark(1.0);
        monitor.finish().unwrap()
    }

    #[test]
    fn no_saved_report_and_an_already_attempted_report_have_visible_status_without_credentials() {
        for existing in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let report = fixture_report();
            if existing {
                write(
                    &dir.path().join("latest.json"),
                    &Pending {
                        report: report.clone(),
                        attempted: true,
                        blocked: false,
                        rejection: None,
                    },
                )
                .unwrap();
            }
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let handle = runtime.handle().clone();
            let path = dir.path().to_owned();
            let (tx, rx) = crossbeam_channel::bounded(4);
            let messages = Arc::new(std::sync::Mutex::new(Vec::new()));
            let observed = Arc::clone(&messages);
            let worker = std::thread::spawn(move || {
                run(
                    rx,
                    &path,
                    &handle,
                    &AtomicBool::new(false),
                    &AtomicBool::new(false),
                    &|s| observed.lock().unwrap().push(s),
                    &NoCredentials,
                )
            });
            if existing {
                // A later final snapshot must not clear an existing attempted flag.
                tx.send(Command::SubmitReport(Box::new(report))).unwrap();
            } else {
                tx.send(Command::Submit).unwrap();
            }
            let (flush, ready) = crossbeam_channel::bounded(1);
            tx.send(Command::Flush(flush)).unwrap();
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
            drop(tx);
            worker.join().unwrap();
            let messages = messages.lock().unwrap();
            assert!(
                messages.iter().any(|s| s.contains(if existing {
                    "already attempted"
                } else {
                    "No saved stutter report"
                })),
                "{messages:?}"
            );
            if existing {
                assert!(
                    read::<Pending>(&dir.path().join("latest.json"))
                        .unwrap()
                        .unwrap()
                        .attempted
                );
            }
        }
    }

    #[test]
    fn current_session_submission_is_atomic_deferred_and_manual_even_with_auto_disabled() {
        struct Missing(Arc<std::sync::atomic::AtomicUsize>);
        impl Credentials for Missing {
            fn load(&self) -> Result<String, String> {
                self.0.fetch_add(1, Ordering::Relaxed);
                Err("missing test credential".into())
            }
            fn save(&self, _: &str) -> Result<(), String> {
                panic!("not requested")
            }
            fn remove(&self) -> Result<(), String> {
                panic!("not requested")
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let old = fixture_report();
        let mut current = fixture_report();
        current.id.push('a');
        write(
            &dir.path().join("latest.json"),
            &Pending {
                report: old,
                attempted: false,
                blocked: false,
                rejection: None,
            },
        )
        .unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let handle = runtime.handle().clone();
        let path = dir.path().to_owned();
        let streaming = Arc::new(AtomicBool::new(true));
        let active = Arc::clone(&streaming);
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let credential_calls = Arc::clone(&calls);
        let messages = Arc::new(std::sync::Mutex::new(Vec::new()));
        let observed = Arc::clone(&messages);
        let (tx, rx) = crossbeam_channel::bounded(4);
        let worker = std::thread::spawn(move || {
            run(
                rx,
                &path,
                &handle,
                &AtomicBool::new(false),
                &active,
                &|s| observed.lock().unwrap().push(s),
                &Missing(credential_calls),
            )
        });
        tx.send(Command::SubmitReport(Box::new(current.clone())))
            .unwrap();
        let (flush, ready) = crossbeam_channel::bounded(1);
        tx.send(Command::Flush(flush)).unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        assert_eq!(
            read::<Pending>(&dir.path().join("latest.json"))
                .unwrap()
                .unwrap()
                .report
                .id,
            current.id
        );
        assert!(
            messages
                .lock()
                .unwrap()
                .iter()
                .any(|s| s.contains("queued until the stream disconnects"))
        );
        streaming.store(false, Ordering::Relaxed);
        tx.send(Command::Wake).unwrap();
        let (flush, ready) = crossbeam_channel::bounded(1);
        tx.send(Command::Flush(flush)).unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(tx);
        worker.join().unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(
            messages
                .lock()
                .unwrap()
                .iter()
                .any(|s| s.contains("Configure GitHub"))
        );
    }

    #[test]
    fn full_or_stopped_worker_is_reported_without_claiming_a_queued_request() {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let reporter = Reporter {
            tx,
            status: Arc::default(),
            enabled: Arc::default(),
            streaming: Arc::default(),
        };
        assert!(reporter.enqueue(Command::Wake));
        assert!(!reporter.enqueue(Command::Submit));
        assert!(reporter.status().contains("busy"));
        drop(rx);
        assert!(!reporter.enqueue(Command::Submit));
        assert!(reporter.status().contains("unavailable"));
    }

    #[test]
    fn explicit_probe_and_device_copy_use_worker_without_upload_or_secret_status() {
        struct Fake {
            copied: std::sync::Mutex<bool>,
        }
        impl Credentials for Fake {
            fn load(&self) -> Result<String, String> {
                Ok(format!("github_pat_{}", "a".repeat(40)))
            }
            fn save(&self, _: &str) -> Result<(), String> {
                panic!("wallet save not requested")
            }
            fn remove(&self) -> Result<(), String> {
                panic!("remove not requested")
            }
            fn save_device(&self, token: &str) -> Result<(), String> {
                assert!(valid_token(token));
                *self.copied.lock().unwrap() = true;
                Ok(())
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let fake = Fake {
            copied: std::sync::Mutex::new(false),
        };
        let statuses = std::sync::Mutex::new(Vec::new());
        let (tx, rx) = crossbeam_channel::bounded(4);
        tx.send(Command::Probe).unwrap();
        tx.send(Command::UseSavedOnDevice).unwrap();
        drop(tx);
        let enabled = AtomicBool::new(false);
        run(
            rx,
            dir.path(),
            rt.handle(),
            &enabled,
            &AtomicBool::new(false),
            &|s| statuses.lock().unwrap().push(s),
            &fake,
        );
        assert!(*fake.copied.lock().unwrap());
        assert!(!enabled.load(Ordering::Relaxed));
        let statuses = statuses.lock().unwrap();
        assert!(
            statuses
                .iter()
                .any(|s| s.contains("accessible in this session"))
        );
        assert!(statuses.iter().any(|s| s.contains("private local file")));
        assert!(statuses.iter().all(|s| !s.contains("github_pat_")));
        assert!(!dir.path().join("uploads.json").exists());
    }

    #[test]
    fn rate_limit_survives_serialization_and_clock_rollback() {
        let mut l = Ledger::default();
        assert!(l.allowed(10000));
        l.attempts.push(10000);
        assert!(!l.allowed(10001));
        assert!(!l.allowed(9999));
        assert!(l.allowed(13600));
        l.attempts.extend([13600, 17200]);
        let mut restored: Ledger =
            serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
        assert!(!restored.allowed(30000));
        assert!(restored.allowed(110000));
    }
    #[test]
    fn retry_wait_tracks_real_caps_server_backoff_and_clock_rollback() {
        let mut ledger = Ledger {
            attempts: vec![10_000],
            not_before: 0,
        };
        assert_eq!(ledger.retry_wait(10_100), Duration::from_secs(3500));
        assert_eq!(ledger.retry_wait(9999), Duration::from_secs(3601));
        ledger.attempts = vec![100, 4000, 8000];
        assert_eq!(
            ledger.retry_wait(12_000),
            Duration::from_secs(100 + DAY - 12_000)
        );
        ledger.not_before = 120_000;
        assert_eq!(ledger.retry_wait(50_000), Duration::from_secs(70_000));
        ledger.not_before = 0;
        assert_eq!(ledger.retry_wait(100_000), Duration::from_secs(1));
        assert!(ledger.allowed(100_000));
    }

    #[test]
    fn activity_changes_wake_an_idle_reporter_without_a_periodic_timer() {
        struct MissingCredentials;
        impl Credentials for MissingCredentials {
            fn load(&self) -> Result<String, String> {
                Err("missing".into())
            }
            fn save(&self, _: &str) -> Result<(), String> {
                panic!("not requested")
            }
            fn remove(&self) -> Result<(), String> {
                panic!("not requested")
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let handle = runtime.handle().clone();
        let path = dir.path().to_owned();
        let (tx, rx) = crossbeam_channel::bounded(4);
        let enabled = Arc::new(AtomicBool::new(false));
        let streaming = Arc::new(AtomicBool::new(true));
        let reporter = Reporter {
            tx,
            status: Arc::default(),
            enabled: enabled.clone(),
            streaming: streaming.clone(),
        };
        let (status_tx, status_rx) = crossbeam_channel::unbounded();
        let worker = std::thread::spawn(move || {
            run(
                rx,
                &path,
                &handle,
                &enabled,
                &streaming,
                &|status| {
                    let _ = status_tx.send(status);
                },
                &MissingCredentials,
            )
        });
        let mut monitor = crate::stutter::Monitor::default();
        monitor.begin(0.0, "0.1.28", true, 50, 60);
        monitor.mark(1.0);
        reporter.send(Command::Capture(Box::new(monitor.finish().unwrap())));
        let first = status_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(first.contains("saved locally"));
        reporter.set_activity(true, true);
        assert!(status_rx.recv_timeout(Duration::from_millis(30)).is_err());
        reporter.set_activity(true, false);
        let status = status_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(status.contains("Configure GitHub"), "{status}");
        drop(reporter);
        worker.join().unwrap();
    }

    #[test]
    fn only_accepts_bounded_fine_grained_credentials() {
        assert!(!valid_token("ghp_do_not_use_broad_credentials"));
        assert!(!valid_token(&format!("github_pat_{}\n", "x".repeat(80))));
        assert!(valid_token(&format!("github_pat_{}", "x".repeat(80))));
    }

    #[test]
    fn capture_is_private_and_does_not_upload_without_opt_in_or_during_gameplay() {
        for (opt_in, gameplay) in [(false, false), (true, true)] {
            let dir = tempfile::tempdir().unwrap();
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let handle = runtime.handle().clone();
            let path = dir.path().to_owned();
            let (tx, rx) = crossbeam_channel::bounded(4);
            let worker = std::thread::spawn(move || {
                run(
                    rx,
                    &path,
                    &handle,
                    &AtomicBool::new(opt_in),
                    &AtomicBool::new(gameplay),
                    &|_| {},
                    &NoCredentials,
                )
            });
            let mut monitor = crate::stutter::Monitor::default();
            monitor.begin(0.0, "0.1.27", true, 50, 60);
            monitor.mark(1.0);
            tx.send(Command::Capture(Box::new(monitor.finish().unwrap())))
                .unwrap();
            let (flushed, reply) = crossbeam_channel::bounded(1);
            tx.send(Command::Flush(flushed)).unwrap();
            reply.recv_timeout(Duration::from_secs(5)).unwrap();
            let pending: Pending = read(&dir.path().join("latest.json")).unwrap().unwrap();
            assert!(!pending.attempted);
            assert!(!dir.path().join("uploads.json").exists());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    std::fs::metadata(dir.path().join("latest.json"))
                        .unwrap()
                        .permissions()
                        .mode()
                        & 0o777,
                    0o600
                );
            }
            drop(tx);
            worker.join().unwrap();
        }
    }

    #[test]
    fn attempted_report_survives_restart_without_accessing_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let mut monitor = crate::stutter::Monitor::default();
        monitor.begin(0.0, "0.1.27", true, 50, 60);
        monitor.mark(1.0);
        write(
            &dir.path().join("latest.json"),
            &Pending {
                report: monitor.finish().unwrap(),
                attempted: true,
                blocked: false,
                rejection: None,
            },
        )
        .unwrap();
        for _ in 0..2 {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let handle = runtime.handle().clone();
            let path = dir.path().to_owned();
            let (tx, rx) = crossbeam_channel::bounded(4);
            let worker = std::thread::spawn(move || {
                run(
                    rx,
                    &path,
                    &handle,
                    &AtomicBool::new(true),
                    &AtomicBool::new(false),
                    &|_| {},
                    &NoCredentials,
                )
            });
            tx.send(Command::Submit).unwrap();
            let (flushed, reply) = crossbeam_channel::bounded(1);
            tx.send(Command::Flush(flushed)).unwrap();
            reply.recv_timeout(Duration::from_secs(5)).unwrap();
            drop(tx);
            worker.join().unwrap();
            let pending: Pending = read(&dir.path().join("latest.json")).unwrap().unwrap();
            assert!(pending.attempted);
            assert!(!dir.path().join("uploads.json").exists());
        }
    }

    #[test]
    fn invalid_saved_metadata_blocks_before_keyring_access() {
        let dir = tempfile::tempdir().unwrap();
        let mut monitor = crate::stutter::Monitor::default();
        monitor.begin(0.0, "invalid-metadata", true, 50, 60);
        monitor.mark(1.0);
        write(
            &dir.path().join("latest.json"),
            &Pending {
                report: monitor.finish().unwrap(),
                attempted: false,
                blocked: false,
                rejection: None,
            },
        )
        .unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let handle = runtime.handle().clone();
        let path = dir.path().to_owned();
        let (tx, rx) = crossbeam_channel::bounded(4);
        let worker = std::thread::spawn(move || {
            run(
                rx,
                &path,
                &handle,
                &AtomicBool::new(true),
                &AtomicBool::new(false),
                &|_| {},
                &NoCredentials,
            )
        });
        tx.send(Command::Submit).unwrap();
        let (flushed, reply) = crossbeam_channel::bounded(1);
        tx.send(Command::Flush(flushed)).unwrap();
        reply.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(tx);
        worker.join().unwrap();
        let pending: Pending = read(&dir.path().join("latest.json")).unwrap().unwrap();
        assert!(pending.blocked);
        assert!(!pending.attempted);
        assert!(!dir.path().join("uploads.json").exists());
    }

    #[tokio::test]
    async fn issue_post_uses_expected_payload_and_respects_server_backoff() {
        use std::io::{Read, Write};
        for (code, expected_success) in [
            (201, true),
            (401, false),
            (403, false),
            (404, false),
            (422, false),
            (429, false),
            (500, false),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let endpoint = format!("http://{}/issues", listener.local_addr().unwrap());
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = Vec::new();
                loop {
                    let mut chunk = [0; 2048];
                    let n = stream.read(&mut chunk).unwrap();
                    assert!(n > 0);
                    request.extend_from_slice(&chunk[..n]);
                    assert!(request.len() < 40_000);
                    if let Some(at) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&request[..at]).to_ascii_lowercase();
                        let length: usize = headers
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length: "))
                            .unwrap()
                            .parse()
                            .unwrap();
                        if request.len() >= at + 4 + length {
                            break;
                        }
                    }
                }
                let text = String::from_utf8(request).unwrap();
                assert!(text.contains("NexusOS stutter report"));
                assert!(text.contains("structured test report"));
                let response = format!(
                    "HTTP/1.1 {code} Test\r\nContent-Length: 2\r\nRetry-After: 120\r\nConnection: close\r\n\r\n{{}}"
                );
                stream.write_all(response.as_bytes()).unwrap();
            });
            let started = now();
            let result = post(
                &endpoint,
                "test-credential",
                "0.1.27",
                "structured test report",
            )
            .await;
            assert_eq!(result.is_ok(), expected_success);
            if matches!(code, 401 | 403 | 404 | 422 | 429) {
                assert!(
                    matches!(result, Err(UploadError::Rejected(actual, at)) if actual == code && at >= started + 120)
                );
            }
            if code == 500 {
                assert!(matches!(result, Err(UploadError::Uncertain)));
            }
            server.join().unwrap();
        }
    }
}
