// NexusOS — GPL-3.0-only.
//! Supported KScreen mode selection with a separate crash/timeout rollback process.
//! No custom modelines, DRM writes, root commands or private Gamescope overrides.
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Seek, SeekFrom, Write},
    process::{Child, ChildStdin, Command, Stdio},
    time::{Duration, Instant},
};
const LIMIT: u64 = 128 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mode {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub millihz: u32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub output: u32,
    pub name: String,
    pub current: Mode,
    pub modes: Vec<Mode>,
    pub vrr_capable: Option<bool>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub output: u32,
    pub before: Mode,
    pub after: Mode,
}
#[derive(Debug, Default, Clone, Serialize)]
pub struct Status {
    pub available: bool,
    pub display: Option<Display>,
    pub guard_active: bool,
    pub preview: bool,
    pub message: String,
}
pub struct Controller {
    guard: Option<Guard>,
    pub status: Status,
}
impl Default for Controller {
    fn default() -> Self {
        Self {
            guard: None,
            status: Status {
                available: KScreen::available(),
                ..Default::default()
            },
        }
    }
}
impl Controller {
    pub fn query(&mut self) -> Result<(), String> {
        self.status.available = KScreen::available();
        self.status.display = Some(KScreen.query()?);
        Ok(())
    }
    pub fn preview(&mut self, hz: u32, match_stream: bool) -> Result<(), String> {
        if self.guard.is_some() {
            return Err("Restore the current refresh preview before choosing another mode".into());
        }
        self.query()?;
        let plan = self
            .status
            .display
            .as_ref()
            .and_then(|d| d.choose(hz, match_stream))
            .ok_or("No supported same-resolution refresh rate matches this request")?;
        if plan.before == plan.after {
            self.status.message = "Current refresh already matches this request".into();
            return Ok(());
        }
        self.guard = Some(Guard::start(&plan)?);
        self.status.guard_active = true;
        self.status.preview = true;
        self.status.message =
            "Refresh preview: confirm within 15 seconds or it will restore automatically".into();
        Ok(())
    }
    pub fn confirm(&mut self) -> Result<(), String> {
        self.query()?;
        let guard = self.guard.as_mut().ok_or("No active display preview")?;
        if self
            .status
            .display
            .as_ref()
            .is_none_or(|d| d.current != guard.plan.after || d.output != guard.plan.output)
        {
            return Err("Selected refresh has not been confirmed by the display service".into());
        }
        guard.confirm()?;
        self.status.preview = false;
        self.status.message = "Refresh kept until the stream ends or NexusOS exits".into();
        Ok(())
    }
    pub fn restore(&mut self) -> Result<(), String> {
        if let Some(guard) = self.guard.take() {
            let plan = guard.plan.clone();
            drop(guard);
            self.status.guard_active = false;
            self.status.preview = false;
            // Also covers an unexpected guardian exit while the parent still runs.
            if let Err(error) = restore(&KScreen, &plan) {
                self.status.message =
                    "Refresh restoration failed; use the system display settings".into();
                return Err(error);
            }
            self.query()?;
            self.status.message = if self
                .status
                .display
                .as_ref()
                .is_some_and(|d| d.current == plan.before)
            {
                "Previous refresh restored".into()
            } else {
                "Display changed elsewhere; current mode was left unchanged".into()
            };
        }
        Ok(())
    }
    pub fn poll(&mut self) -> Result<(), String> {
        if self.guard.as_mut().is_some_and(|g| !g.alive()) {
            return self.restore();
        }
        if self.guard.as_ref().is_some_and(|g| !g.confirmed()) {
            self.query()?;
        }
        Ok(())
    }
}
fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-@".contains(&c))
}
impl Plan {
    pub fn validate(&self) -> Result<(), String> {
        if self.output == 0
            || !safe_id(&self.before.id)
            || !safe_id(&self.after.id)
            || self.before.width == 0
            || self.before.width != self.after.width
            || self.before.height == 0
            || self.before.height != self.after.height
            || !(20_000..=360_000).contains(&self.before.millihz)
            || !(20_000..=360_000).contains(&self.after.millihz)
        {
            return Err("Display plan is not a supported same-resolution refresh change".into());
        }
        Ok(())
    }
}
impl Display {
    pub fn choose(&self, target_hz: u32, match_multiple: bool) -> Option<Plan> {
        if !(20..=120).contains(&target_hz) {
            return None;
        }
        let target = target_hz * 1000;
        let mode = self
            .modes
            .iter()
            .filter(|m| m.width == self.current.width && m.height == self.current.height)
            .filter(|m| {
                if match_multiple {
                    let multiple = ((m.millihz + target / 2) / target).max(1);
                    m.millihz.abs_diff(target.saturating_mul(multiple)) <= 500
                } else {
                    m.millihz.abs_diff(target) <= 500
                }
            })
            .min_by_key(|m| (m.millihz, m.id != self.current.id))?;
        let plan = Plan {
            output: self.output,
            before: self.current.clone(),
            after: mode.clone(),
        };
        plan.validate().ok()?;
        Some(plan)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOutput {
    id: u32,
    name: String,
    connected: bool,
    enabled: Option<bool>,
    current_mode_id: String,
    modes: Vec<RawMode>,
    vrr_policy: Option<u32>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMode {
    id: String,
    size: Size,
    refresh_rate: f64,
}
#[derive(Deserialize)]
struct Size {
    width: u32,
    height: u32,
}
#[derive(Deserialize)]
struct RawConfig {
    outputs: Vec<RawOutput>,
}
pub fn parse(json: &[u8]) -> Result<Display, String> {
    if json.len() > LIMIT as usize {
        return Err("Display response exceeded its bound".into());
    }
    let raw: RawConfig =
        serde_json::from_slice(json).map_err(|_| "Display service returned unsupported data")?;
    if raw.outputs.len() > 16 {
        return Err("Too many display outputs".into());
    }
    let mut active = raw
        .outputs
        .into_iter()
        .filter(|o| o.connected && o.enabled.unwrap_or(true));
    let output = active.next().ok_or("No active display")?;
    if active.next().is_some() {
        return Err("Refresh control requires one active display; configure multiple displays in system settings".into());
    }
    if output.id == 0 || output.modes.len() > 128 || output.name.len() > 128 {
        return Err("Display capabilities exceeded their bounds".into());
    }
    let modes: Vec<Mode> = output
        .modes
        .into_iter()
        .filter(|m| {
            safe_id(&m.id)
                && m.size.width > 0
                && m.size.height > 0
                && m.refresh_rate.is_finite()
                && (20.0..=360.0).contains(&m.refresh_rate)
        })
        .map(|m| Mode {
            id: m.id,
            width: m.size.width,
            height: m.size.height,
            millihz: (m.refresh_rate * 1000.0).round() as u32,
        })
        .collect();
    let current = modes
        .iter()
        .find(|m| m.id == output.current_mode_id)
        .cloned()
        .ok_or("Current refresh mode cannot be restored safely")?;
    Ok(Display {
        output: output.id,
        name: output.name,
        current,
        modes,
        vrr_capable: output.vrr_policy.map(|_| true),
    })
}

pub trait Backend {
    fn query(&self) -> Result<Display, String>;
    fn set(&self, output: u32, mode: &str) -> Result<(), String>;
}
pub struct KScreen;
impl KScreen {
    pub fn available() -> bool {
        cfg!(target_os = "linux")
            && !matches!(
                crate::detect::session_from_env(|key| std::env::var(key).ok()),
                crate::detect::Session::Gamescope
            )
            && std::env::var("XDG_CURRENT_DESKTOP")
                .is_ok_and(|desktop| desktop.to_ascii_lowercase().contains("kde"))
            && crate::which("kscreen-doctor").is_some()
    }
}
impl Backend for KScreen {
    fn query(&self) -> Result<Display, String> {
        if !Self::available() {
            return Err(
                "A restorable KScreen display interface is unavailable in this session".into(),
            );
        }
        parse(&run_doctor(&["--json".into()])?)
    }
    fn set(&self, output: u32, mode: &str) -> Result<(), String> {
        if !Self::available() || output == 0 || !safe_id(mode) {
            return Err("Unsupported display target".into());
        }
        run_doctor(&[format!("output.{output}.mode.{mode}")]).map(|_| ())
    }
}
fn run_doctor(args: &[String]) -> Result<Vec<u8>, String> {
    // Anonymous private capture avoids pipe backpressure and reader-thread joins
    // waiting indefinitely for an inherited stdout descriptor in another process.
    let mut capture = tempfile::tempfile().map_err(|_| "Display capture unavailable")?;
    let output = capture
        .try_clone()
        .map_err(|_| "Display capture unavailable")?;
    let mut child = Command::new("kscreen-doctor")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(output))
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Could not start display service")?;
    let deadline = Instant::now() + Duration::from_secs(3);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Display service timed out".into());
            }
        }
    };
    capture
        .seek(SeekFrom::Start(0))
        .map_err(|_| "Display response failed")?;
    let mut bytes = Vec::new();
    capture
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Display response failed")?;
    if !status.success() || bytes.len() > LIMIT as usize {
        return Err("Display service rejected the operation".into());
    }
    Ok(bytes)
}

/// Narrow reversible operation, independently unit-tested with a fake backend.
pub fn apply(backend: &impl Backend, plan: &Plan) -> Result<(), String> {
    plan.validate()?;
    let current = backend.query()?;
    if current.output != plan.output
        || current.current != plan.before
        || !current.modes.contains(&plan.after)
    {
        return Err("Display changed; refresh capabilities again".into());
    }
    if plan.before == plan.after {
        return Ok(());
    }
    let operation = backend.set(plan.output, &plan.after.id).and_then(|_| {
        let actual = backend.query()?;
        if actual.output == plan.output && actual.current == plan.after {
            Ok(())
        } else {
            Err("Display service did not confirm the selected mode".into())
        }
    });
    if operation.is_err() {
        restore(backend, plan)?;
    }
    operation
}
pub fn restore(backend: &impl Backend, plan: &Plan) -> Result<(), String> {
    plan.validate()?;
    let current = backend.query()?;
    if current.output != plan.output || !current.modes.contains(&plan.before) {
        return Err("Previous display mode is no longer available".into());
    }
    if current.current != plan.after {
        // Respect a user/system change after our preview. Never change another mode.
        return Ok(());
    }
    backend.set(plan.output, &plan.before.id)
}

pub struct Guard {
    child: Child,
    control: Option<ChildStdin>,
    started: Instant,
    confirmed: bool,
    pub plan: Plan,
}
impl Guard {
    pub fn start(plan: &Plan) -> Result<Self, String> {
        plan.validate()?;
        let exe = std::env::current_exe().map_err(|_| "Display recovery executable unavailable")?;
        let mut child = Command::new(exe)
            .arg("--display-refresh-guardian")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Could not start independent display recovery")?;
        let mut control = child
            .stdin
            .take()
            .ok_or("Display recovery pipe unavailable")?;
        let result = serde_json::to_writer(&mut control, plan)
            .map_err(|_| "Could not send display plan".to_owned())
            .and_then(|_| {
                control
                    .write_all(b"\n")
                    .map_err(|_| "Could not send display plan".to_owned())
            });
        if let Err(error) = result {
            drop(control);
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok(Self {
            child,
            control: Some(control),
            started: Instant::now(),
            confirmed: false,
            plan: plan.clone(),
        })
    }
    pub fn confirm(&mut self) -> Result<(), String> {
        if self.started.elapsed() >= Duration::from_secs(15) {
            return Err("Display preview expired; refresh capabilities again".into());
        }
        self.control
            .as_mut()
            .ok_or("Display recovery pipe closed")?
            .write_all(b"confirm\n")
            .map_err(|_| "Display preview is no longer active")?;
        self.confirmed = true;
        Ok(())
    }
    pub fn alive(&mut self) -> bool {
        self.child.try_wait().ok().flatten().is_none()
    }
    pub fn confirmed(&self) -> bool {
        self.confirmed
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.control.take(); // EOF rolls back even if the main application crashed.
        // Do not kill the independent rollback process while it may be restoring.
        // This guard is owned by the background platform worker. No media/UI
        // thread waits for the display service.
        let child = &mut self.child;
        let deadline = Instant::now() + Duration::from_secs(10);
        while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Internal child entrypoint. No arbitrary executable/path/command is accepted.
#[cfg(target_os = "linux")]
pub fn guardian_main() -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let first = read_guard_line(Some(deadline), 4096)?.ok_or("Display plan unavailable")?;
    let plan: Plan = serde_json::from_str(&first).map_err(|_| "Invalid display plan")?;
    plan.validate()?;
    let backend = KScreen;
    // apply handles its own partial-change rollback. A rejected stale plan must
    // never trigger a restore of another application's mode selection.
    apply(&backend, &plan)?;
    let operation = (|| {
        let mut confirmed = false;
        loop {
            let Some(line) = read_guard_line((!confirmed).then_some(deadline), 32)? else {
                break;
            };
            if line.trim() != "confirm" {
                break;
            }
            if Instant::now() >= deadline && !confirmed {
                break;
            }
            confirmed = true;
        }
        Ok(())
    })();
    let restored = restore(&backend, &plan);
    operation.and(restored)
}
#[cfg(target_os = "linux")]
fn read_guard_line(deadline: Option<Instant>, limit: usize) -> Result<Option<String>, String> {
    let mut bytes = Vec::new();
    loop {
        let timeout = deadline.map_or(-1, |at| {
            at.saturating_duration_since(Instant::now())
                .as_millis()
                .min(i32::MAX as u128) as i32
        });
        if deadline.is_some_and(|at| Instant::now() >= at) {
            return Ok(None);
        }
        let mut fd = libc::pollfd {
            fd: 0,
            events: libc::POLLIN | libc::POLLHUP,
            revents: 0,
        };
        // SAFETY: valid stack pollfd and one-byte output; this child owns stdin.
        let ready = unsafe { libc::poll(&mut fd, 1, timeout) };
        if ready == 0 {
            return Ok(None);
        }
        if ready < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err("Display recovery pipe failed".into());
        }
        let mut byte = 0u8;
        let count = unsafe { libc::read(0, (&mut byte as *mut u8).cast(), 1) };
        if count == 0 {
            return Ok(None);
        }
        if count < 0 {
            return Err("Display recovery input failed".into());
        }
        if byte == b'\n' {
            return String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| "Invalid display recovery input".into());
        }
        bytes.push(byte);
        if bytes.len() > limit {
            return Err("Display recovery input exceeded its bound".into());
        }
    }
}
#[cfg(not(target_os = "linux"))]
pub fn guardian_main() -> Result<(), String> {
    Err("Display refresh control is only available on supported Linux sessions".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    fn display() -> Display {
        let mode = |id: &str, hz: u32| Mode {
            id: id.into(),
            width: 1920,
            height: 1080,
            millihz: hz * 1000,
        };
        Display {
            output: 1,
            name: "eDP-1".into(),
            current: mode("1", 120),
            modes: vec![mode("1", 120), mode("2", 60), mode("3", 40)],
            vrr_capable: Some(true),
        }
    }
    struct Fake {
        display: RefCell<Display>,
        calls: RefCell<Vec<String>>,
        fail_after_set: Cell<bool>,
    }
    impl Fake {
        fn new() -> Self {
            Self {
                display: RefCell::new(display()),
                calls: Default::default(),
                fail_after_set: Cell::new(false),
            }
        }
    }
    impl Backend for Fake {
        fn query(&self) -> Result<Display, String> {
            Ok(self.display.borrow().clone())
        }
        fn set(&self, output: u32, id: &str) -> Result<(), String> {
            assert_eq!(output, 1);
            let mode = self
                .display
                .borrow()
                .modes
                .iter()
                .find(|m| m.id == id)
                .cloned()
                .unwrap();
            self.display.borrow_mut().current = mode;
            self.calls.borrow_mut().push(id.into());
            if self.fail_after_set.replace(false) {
                Err("injected partial failure".into())
            } else {
                Ok(())
            }
        }
    }
    #[test]
    fn selection_preserves_resolution_and_prefers_lowest_integer_multiple() {
        let mut d = display();
        assert_eq!(d.choose(30, true).unwrap().after.millihz, 60_000);
        assert_eq!(d.choose(40, true).unwrap().after.millihz, 40_000);
        assert_eq!(d.choose(120, false).unwrap().after.millihz, 120_000);
        d.modes.push(Mode {
            id: "unsafe-resolution".into(),
            width: 1280,
            height: 720,
            millihz: 30_000,
        });
        assert!(d.choose(30, false).is_none());
        let mut plan = d.choose(60, false).unwrap();
        plan.after.id = "2;execute".into();
        assert!(plan.validate().is_err());
        plan.after.id = "2.mode.1".into();
        assert!(plan.validate().is_err());
    }
    #[test]
    fn partial_changes_roll_back_and_stale_or_external_modes_are_not_overwritten() {
        let backend = Fake::new();
        let plan = display().choose(60, false).unwrap();
        backend.fail_after_set.set(true);
        assert!(apply(&backend, &plan).is_err());
        assert_eq!(backend.display.borrow().current, plan.before);
        assert_eq!(&*backend.calls.borrow(), &["2", "1"]);
        backend.calls.borrow_mut().clear();
        apply(&backend, &plan).unwrap();
        let external = backend.display.borrow().modes[2].clone();
        backend.display.borrow_mut().current = external.clone();
        restore(&backend, &plan).unwrap();
        assert_eq!(backend.display.borrow().current, external);
        assert!(apply(&backend, &plan).is_err());
        assert_eq!(&*backend.calls.borrow(), &["2"]);
    }
    #[test]
    fn service_parser_requires_a_restorable_single_output_and_known_modes() {
        let data = br#"{"outputs":[{"id":1,"name":"eDP-1","connected":true,"enabled":true,"currentModeId":"1","vrrPolicy":0,"modes":[{"id":"1","size":{"width":1920,"height":1080},"refreshRate":120.0},{"id":"2","size":{"width":1920,"height":1080},"refreshRate":59.94}]}]}"#;
        let d = parse(data).unwrap();
        assert_eq!(d.choose(60, false).unwrap().after.millihz, 59_940);
        let mut value: serde_json::Value = serde_json::from_slice(data).unwrap();
        let copy = value["outputs"][0].clone();
        value["outputs"].as_array_mut().unwrap().push(copy);
        assert!(parse(&serde_json::to_vec(&value).unwrap()).is_err());
        value["outputs"].as_array_mut().unwrap().pop();
        value["outputs"][0]["currentModeId"] = "missing".into();
        assert!(parse(&serde_json::to_vec(&value).unwrap()).is_err());
        assert!(parse(&vec![0; LIMIT as usize + 1]).is_err());
    }
}
