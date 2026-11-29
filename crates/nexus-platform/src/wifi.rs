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
use std::process::{Command, Stdio};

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
    if !helper_installed() {
        return Err("Wi-Fi tuning is not enabled (run `nexusos --enable-wifi-tuning` once)".into());
    }
    let status = Command::new("pkexec")
        .arg(HELPER)
        .arg(if on { "on" } else { "off" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("pkexec: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("the Wi-Fi helper failed ({status})"))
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
}
