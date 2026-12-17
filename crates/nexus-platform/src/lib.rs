// NexusOS — nexus-platform
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! Handheld hardware and system integration for NexusOS.
//!
//! Everything here *detects* what the running system offers and degrades gracefully:
//! no module installs daemons, takes exclusive control of hardware Bazzite already
//! manages, or writes to immutable system paths. The supported interfaces are:
//!
//! | Feature | Interface |
//! | --- | --- |
//! | Battery | `/sys/class/power_supply` (read only) |
//! | Network | `/sys/class/net`, `/proc/net/wireless` (read only) |
//! | Brightness | read: `/sys/class/backlight`; write: logind `Session.SetBrightness` (D-Bus, no root) |
//! | Volume | PipeWire `wpctl` (fallback: `pactl`) |
//! | Performance | power-profiles-daemon D-Bus (`org.freedesktop.UPower.PowerProfiles` / `net.hadess.PowerProfiles`), else steamos-manager |
//! | Power limit | steamos-manager `TdpLimit1` (session bus) |
//! | Sleep | logind `PrepareForSleep` (system bus) |
//! | RGB | kernel LED class (`multi_intensity`) when writable, else Handheld Daemon's local API |
//! | Input stack | InputPlumber / Handheld Daemon / OpenGamepadUI detection |
//!
//! [`SysRoot`] lets tests point every sysfs/procfs read at a fixture directory.

pub mod ally_hid;
pub mod audio;
pub mod bluetooth;
pub mod color;
pub mod detect;
pub mod discharge;
pub mod display;
pub mod hhd;
pub mod hw_buttons;
pub mod inputplumber;
pub mod load;
pub mod network;
pub mod nm;
pub mod perf;
pub mod power;
pub mod priority;
pub mod refresh;
pub mod rgb;
pub mod sleep;
pub mod status;
pub mod storage_info;
pub mod system_updates;
pub mod thread_cpu;
pub mod wifi;

use std::path::{Path, PathBuf};

/// Root for sysfs/procfs lookups (`/` in production, a temp dir in tests).
#[derive(Debug, Clone)]
pub struct SysRoot(PathBuf);

impl Default for SysRoot {
    fn default() -> Self {
        Self(PathBuf::from("/"))
    }
}

impl SysRoot {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self(root.into())
    }

    /// `path` (absolute, e.g. `/sys/class/leds`) under this root.
    pub fn join(&self, path: &str) -> PathBuf {
        self.0.join(path.trim_start_matches('/'))
    }

    pub fn read_trimmed(&self, path: impl AsRef<Path>) -> Option<String> {
        std::fs::read_to_string(path)
            .ok()
            .map(|s| s.trim().to_owned())
    }

    pub fn read_u64(&self, path: impl AsRef<Path>) -> Option<u64> {
        self.read_trimmed(path)?.parse().ok()
    }

    /// Entries of the directory `path` (under the root), sorted by name.
    pub fn list(&self, path: &str) -> Vec<PathBuf> {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(self.join(path))
            .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        entries.sort();
        entries
    }
}

/// Finds an executable on `PATH`.
pub fn which(binary: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(binary))
        .find(|candidate| candidate.is_file())
}

/// Runs `program args…` with a short timeout-free capture; `None` on any failure.
pub(crate) fn run_capture(program: &str, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::Path;

    pub fn write(root: &Path, rel: &str, content: &str) {
        let path = root.join(rel.trim_start_matches('/'));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
}
