//! Wi-Fi power saving while streaming.
//!
//! Linux Wi-Fi drivers doze between packets ("power save"), which shows up in a game
//! stream as 20–40 ms hitches and occasional longer stalls. NexusOS turns it off while a
//! stream runs and restores the previous state afterwards (and on exit).
//!
//! Reading the state needs no privileges (`iw dev <if> get power_save`); changing it
//! does. `nexusos --enable-wifi-tuning` installs a root-owned helper that can only do
//! `iw dev <wifi interfaces> set power_save on|off`, plus a polkit rule letting the
//! desktop user (group `wheel`, local, active session) run that one helper through
//! `pkexec` without a password. Without it nothing changes and the log says how to enable.

use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// The privileged helper installed by `nexusos --enable-wifi-tuning`.
pub const HELPER: &str = "/usr/local/libexec/nexusos-wifi-powersave";

/// Wireless interfaces (`/sys/class/net/*/wireless`).
pub fn interfaces() -> Vec<String> {
    std::fs::read_dir("/sys/class/net")
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| e.path().join("wireless").is_dir())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// `Power save: on` → `Some(true)`.
pub fn parse_power_save(output: &str) -> Option<bool> {
    let value = output
        .lines()
        .find_map(|l| l.trim().strip_prefix("Power save:"))?
        .trim();
    match value {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

/// Whether power save is on for any wireless interface (`None`: unknown / no `iw`).
pub fn power_save() -> Option<bool> {
    let mut any = None;
    for iface in interfaces() {
        // Steam's launch environment can leave /usr/sbin out of PATH.
        let iw = if Path::new("/usr/sbin/iw").is_file() {
            "/usr/sbin/iw"
        } else {
            "iw"
        };
        let out = Command::new(iw)
            .args(["dev", &iface, "get", "power_save"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if let Some(on) = parse_power_save(&String::from_utf8_lossy(&out.stdout)) {
            any = Some(any.unwrap_or(false) || on);
        }
    }
    any
}

/// Whether the helper is installed.
pub fn helper_installed() -> bool {
    Path::new(HELPER).is_file()
}

/// Turns power save on or off through the helper (no password with the polkit rule).
pub fn set_power_save(on: bool) -> Result<(), String> {
    set_power_save_with(
        Path::new(HELPER),
        Path::new("pkcheck"),
        Path::new("pkexec"),
        on,
        Duration::from_secs(3),
    )
}

/// Check the existing polkit grant without allowing an authentication dialog before
/// invoking pkexec. stdin=null alone does not suppress a desktop authentication agent.
fn set_power_save_with(
    helper: &Path,
    checker: &Path,
    executor: &Path,
    on: bool,
    timeout: Duration,
) -> Result<(), String> {
    if !helper.is_file() {
        return Err("Wi-Fi tuning is not enabled (run `nexusos --enable-wifi-tuning` once)".into());
    }
    // pkexec checks the real path. Bazzite redirects /usr/local into /var/usrlocal.
    let helper = helper
        .canonicalize()
        .map_err(|_| "Wi-Fi tuning helper is unavailable".to_owned())?;
    let mut check = Command::new(checker);
    check
        .args(["--action-id", "org.freedesktop.policykit.exec", "--process"])
        .arg(std::process::id().to_string())
        .args(["--detail", "program"])
        .arg(&helper)
        .args(["--detail", "user", "root"]);
    // Deliberately omit --allow-user-interaction and --enable-internal-agent.
    let allowed = bounded_status(&mut check, timeout)
        .map_err(|_| "Wi-Fi tuning permission could not be checked without prompting".to_owned())?;
    if !allowed.success() {
        return Err("Wi-Fi tuning needs its one-time setup; automatic tuning skipped without asking for a password".into());
    }
    let status = bounded_status(
        Command::new(executor)
            .arg("--disable-internal-agent")
            .arg(&helper)
            .arg(if on { "on" } else { "off" }),
        timeout,
    )
    .map_err(|e| format!("pkexec: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("the Wi-Fi helper failed ({status})"))
    }
}

fn bounded_status(command: &mut Command, timeout: Duration) -> std::io::Result<ExitStatus> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + timeout;
    loop {
        let status = match child.try_wait() {
            Ok(status) => status,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        if let Some(status) = status {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "Wi-Fi tuning helper timed out",
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Turns power save off for the duration of a stream and restores it.
#[derive(Debug, Default)]
pub struct PowerSaveGuard {
    /// Power save was on and NexusOS turned it off.
    changed: bool,
}

impl PowerSaveGuard {
    /// Turns power save off if it is on. Errors are logged, never fatal.
    pub fn disable(&mut self) {
        if self.changed {
            return;
        }
        match power_save() {
            Some(true) => match set_power_save(false) {
                Ok(()) => {
                    self.changed = true;
                    tracing::info!(target: "Platform", "Wi-Fi power saving off while streaming");
                }
                Err(e) => tracing::info!(target: "Platform", "Wi-Fi power saving left on: {e}"),
            },
            Some(false) => {
                tracing::info!(target: "Platform", "Wi-Fi power saving already off")
            }
            None => tracing::debug!(target: "Platform", "Wi-Fi power-save state unknown"),
        }
    }

    pub fn restore(&mut self) {
        if !self.changed {
            return;
        }
        self.changed = false;
        match set_power_save(true) {
            Ok(()) => tracing::info!(target: "Platform", "Wi-Fi power saving restored"),
            Err(e) => tracing::warn!(target: "Platform", "cannot restore Wi-Fi power saving: {e}"),
        }
    }
}

impl Drop for PowerSaveGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

/// One line for `--diagnose`.
pub fn status() -> String {
    let ifaces = interfaces();
    format!(
        "interfaces: {}; power save: {}; tuning helper: {}",
        if ifaces.is_empty() {
            "none".to_owned()
        } else {
            ifaces.join(", ")
        },
        match power_save() {
            Some(true) => "on",
            Some(false) => "off",
            None => "unknown",
        },
        if helper_installed() {
            "installed"
        } else {
            "not installed (nexusos --enable-wifi-tuning)"
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_iw_output() {
        assert_eq!(parse_power_save("Power save: on\n"), Some(true));
        assert_eq!(parse_power_save("\tPower save: off"), Some(false));
        assert_eq!(parse_power_save("command failed"), None);
    }

    #[cfg(unix)]
    #[test]
    fn denied_or_unavailable_permission_never_launches_the_privileged_helper() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let helper = dir.path().join("helper");
        let checker = dir.path().join("checker");
        let executor = dir.path().join("executor");
        std::fs::write(&helper, "test helper").unwrap();
        std::fs::write(
            &checker,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\nexit 2\n",
        )
        .unwrap();
        std::fs::write(&executor, "#!/bin/sh\ntouch \"$0.called\"\n").unwrap();
        for path in [&checker, &executor] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        assert!(
            set_power_save_with(&helper, &checker, &executor, false, Duration::from_secs(1))
                .is_err()
        );
        assert!(!executor.with_extension("called").exists());
        let args = std::fs::read_to_string(checker.with_extension("args")).unwrap();
        assert!(args.contains("org.freedesktop.policykit.exec"));
        assert!(args.contains(helper.canonicalize().unwrap().to_str().unwrap()));
        assert!(
            !args.contains("--allow-user-interaction") && !args.contains("--enable-internal-agent")
        );
        std::fs::remove_file(&checker).unwrap();
        assert!(
            set_power_save_with(&helper, &checker, &executor, true, Duration::from_secs(1))
                .is_err()
        );
        assert!(!executor.with_extension("called").exists());
    }

    #[cfg(unix)]
    #[test]
    fn an_existing_grant_allows_tuning_but_a_hung_check_is_bounded() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let helper = dir.path().join("helper");
        let checker = dir.path().join("checker");
        let executor = dir.path().join("executor");
        std::fs::write(&helper, "test helper").unwrap();
        std::fs::write(
            &checker,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\nexit 0\n",
        )
        .unwrap();
        std::fs::write(
            &executor,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\n",
        )
        .unwrap();
        for path in [&checker, &executor] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let alias = dir.path().join("symlinked-helper");
        std::os::unix::fs::symlink(&helper, &alias).unwrap();
        set_power_save_with(&alias, &checker, &executor, false, Duration::from_secs(1)).unwrap();
        let check_args = std::fs::read_to_string(checker.with_extension("args")).unwrap();
        assert!(check_args.contains(helper.canonicalize().unwrap().to_str().unwrap()));
        assert!(!check_args.contains("symlinked-helper"));
        let args = std::fs::read_to_string(executor.with_extension("args")).unwrap();
        assert_eq!(
            args.lines().collect::<Vec<_>>(),
            vec![
                "--disable-internal-agent",
                helper.canonicalize().unwrap().to_str().unwrap(),
                "off"
            ]
        );
        std::fs::remove_file(executor.with_extension("args")).unwrap();
        std::fs::write(&checker, "#!/bin/sh\nexec sleep 10\n").unwrap();
        let started = Instant::now();
        assert!(
            set_power_save_with(
                &helper,
                &checker,
                &executor,
                true,
                Duration::from_millis(60)
            )
            .is_err()
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(!executor.with_extension("args").exists());
    }
}
