// NexusOS — GPL-3.0-only.
//! Read-only atomic OS deployment visibility. No upgrade/rebase/rollback commands.
use serde_json::Value;
#[derive(Debug, Clone, Default)]
pub struct Deployment {
    pub version: Option<String>,
    pub booted: bool,
    pub staged: bool,
    pub pinned: bool,
}
#[derive(Debug, Clone, Default)]
pub struct Status {
    pub deployments: Vec<Deployment>,
    pub cached_update: Option<String>,
}
fn version(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 160 && !s.chars().any(char::is_control))
        .map(str::to_owned)
}
pub fn parse(bytes: &[u8]) -> Result<Status, String> {
    if bytes.len() > 1024 * 1024 {
        return Err("System deployment response exceeded the size limit.".into());
    }
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|_| "System deployment response was not valid JSON")?;
    let items = value
        .get("deployments")
        .and_then(Value::as_array)
        .filter(|v| !v.is_empty() && v.len() <= 16)
        .ok_or("No supported deployment list was reported")?;
    let mut status = Status::default();
    for item in items {
        if !item.is_object() {
            return Err("Invalid system deployment entry".into());
        }
        status.deployments.push(Deployment {
            version: item.get("version").and_then(version),
            booted: item.get("booted").and_then(Value::as_bool).unwrap_or(false),
            staged: item.get("staged").and_then(Value::as_bool).unwrap_or(false),
            pinned: item.get("pinned").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    if status.deployments.iter().filter(|d| d.booted).count() != 1 {
        return Err("The booted system deployment could not be identified uniquely.".into());
    }
    status.cached_update = value
        .get("cached-update")
        .and_then(|v| v.get("version"))
        .and_then(version);
    Ok(status)
}
pub fn inspect() -> Result<Status, String> {
    let info = crate::detect::detect(&crate::SysRoot::default());
    if !cfg!(target_os = "linux") || !info.is_bazzite || !info.atomic || info.flatpak {
        return Err(
            "Deployment inspection requires host access to an atomic Bazzite system.".into(),
        );
    }
    let program = crate::which("rpm-ostree").ok_or("This system does not expose rpm-ostree deployment status. Its update backend is not supported here.")?;
    let bytes = capture(
        &program,
        &["status", "--json"],
        std::time::Duration::from_secs(8),
    )?;
    parse(&bytes)
}
// File-backed output avoids pipe deadlocks and unbounded in-memory capture. No shell.
fn capture(
    program: &std::path::Path,
    args: &[&str],
    timeout: std::time::Duration,
) -> Result<Vec<u8>, String> {
    use std::{
        io::{Read, Seek},
        process::{Command, Stdio},
        time::Instant,
    };
    let mut output =
        tempfile::tempfile().map_err(|_| "Cannot create a private deployment-status buffer")?;
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(
            output
                .try_clone()
                .map_err(|_| "Cannot open deployment-status buffer")?,
        )
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Cannot start the system deployment query")?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err("The system deployment query failed; check the host update service and permissions.".into()),
            Ok(None) if start.elapsed() < timeout && output.metadata().is_ok_and(|m| m.len() <= 1024 * 1024) => std::thread::sleep(std::time::Duration::from_millis(25)),
            _ => { let _ = child.kill(); let _ = child.wait(); return Err("System deployment query timed out or exceeded its output limit.".into()); }
        }
    }
    output
        .rewind()
        .map_err(|_| "Cannot read deployment status")?;
    let mut bytes = Vec::new();
    output
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read deployment status")?;
    if bytes.len() > 1024 * 1024 {
        return Err("System deployment query exceeded its output limit.".into());
    }
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_only_actual_versions_and_explicit_flags_not_origins_or_private_metadata() {
        let status = parse(br#"{"deployments":[{"version":"44.20261204","booted":false,"staged":true},{"version":"44.20261130","booted":true,"pinned":true,"origin":"private","requested-packages":["secret"]}],"cached-update":{"version":"44.20261205","origin":"private"}}"#).unwrap();
        assert!(status.deployments[0].staged);
        assert!(status.deployments[1].booted && status.deployments[1].pinned);
        assert_eq!(status.cached_update.as_deref(), Some("44.20261205"));
        assert!(!format!("{status:?}").contains("private"));
        assert!(!format!("{status:?}").contains("secret"));
    }
    #[test]
    fn unknown_metadata_is_not_a_current_or_available_version() {
        let status = parse(br#"{"deployments":[{"booted":true,"version":"bad\nvalue"}]}"#).unwrap();
        assert!(status.deployments[0].version.is_none());
        assert!(status.cached_update.is_none());
        for bytes in [
            b"{}".as_slice(),
            br#"{"deployments":[]}"#,
            br#"{"deployments":[{"booted":true},{"booted":true}]}"#,
            br#"{"deployments":[null]}"#,
        ] {
            assert!(parse(bytes).is_err());
        }
        assert!(parse(&vec![b' '; 1024 * 1024 + 1]).is_err());
    }
    #[test]
    #[cfg(unix)]
    fn fixed_status_capture_is_bounded_and_reaps_timed_out_queries() {
        assert_eq!(
            capture(
                std::path::Path::new("/usr/bin/printf"),
                &["{}"],
                std::time::Duration::from_secs(1)
            )
            .unwrap(),
            b"{}"
        );
        assert!(
            capture(
                std::path::Path::new("/bin/sleep"),
                &["2"],
                std::time::Duration::from_millis(50)
            )
            .is_err()
        );
    }
}
