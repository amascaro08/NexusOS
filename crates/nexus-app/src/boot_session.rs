// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! "Start NexusOS instead of Steam in Gaming Mode" (Bazzite integration stage C).
//!
//! The work is done by the installer (`nexusos-install.sh enable-session` /
//! `disable-session`), which writes or removes a user-level gamescope-session-plus
//! override and keeps the automatic fall-back to Steam. This module reads the state and
//! runs the installer for the Settings toggle.

use std::path::{Path, PathBuf};

/// The marker the installer writes into its override file.
const MARKER: &str = "# nexusos-session-override";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BootSessionStatus {
    /// gamescope-session-plus is present (a Bazzite Gaming Mode image).
    pub available: bool,
    /// NexusOS is installed (`~/.local/bin/nexusos`), which the session needs.
    pub installed: bool,
    pub enabled: bool,
    /// NexusOS failed repeatedly at session start and Steam is used instead.
    pub safe_mode: bool,
}

fn config_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config")))
}

/// Reads the state from `config` (normally `~/.config`) and the system.
pub fn status_in(config: &Path, home: &Path) -> BootSessionStatus {
    let sessions = config.join("gamescope-session-plus/sessions.d");
    let enabled = std::fs::read_dir(&sessions)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .any(|e| std::fs::read_to_string(e.path()).is_ok_and(|text| text.contains(MARKER)))
        })
        .unwrap_or(false);
    BootSessionStatus {
        available: Path::new("/usr/share/gamescope-session-plus/sessions.d").is_dir()
            && nexus_platform::which("gamescope").is_some(),
        installed: home.join(".local/bin/nexusos").is_file(),
        enabled,
        safe_mode: config.join("nexusos/session-safe-mode").is_file(),
    }
}

pub fn status() -> BootSessionStatus {
    match (config_dir(), std::env::var_os("HOME")) {
        (Some(config), Some(home)) => status_in(&config, Path::new(&home)),
        _ => BootSessionStatus::default(),
    }
}

/// The installer script: bundled in the AppImage, else the installed support copy.
fn installer() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(appdir) = std::env::var_os("APPDIR") {
        candidates.push(Path::new(&appdir).join("usr/share/nexusos/nexusos-install.sh"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(prefix) = exe.parent().and_then(Path::parent)
    {
        candidates.push(prefix.join("share/nexusos/nexusos-install.sh"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(Path::new(&home).join(".local/share/nexusos/support/nexusos-install.sh"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Turns the NexusOS Gaming Mode session on or off (blocking; run off the UI thread).
/// Returns the installer's message.
pub fn set_enabled(enable: bool) -> Result<String, String> {
    let script = installer().ok_or("the NexusOS installer was not found; reinstall NexusOS")?;
    let command = if enable {
        "enable-session"
    } else {
        "disable-session"
    };
    let out = std::process::Command::new("bash")
        .arg(&script)
        .arg(command)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    let strip = |b: &[u8]| {
        let text = String::from_utf8_lossy(b);
        // Drop the installer's colour codes.
        let mut clean = String::new();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\u{1b}' {
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                clean.push(c);
            }
        }
        clean.trim().to_owned()
    };
    if out.status.success() {
        let text = strip(&out.stdout);
        Ok(text
            .lines()
            .next()
            .unwrap_or_default()
            .trim_start_matches("==> ")
            .to_owned())
    } else {
        Err(strip(&out.stderr).trim_start_matches("error: ").to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_override_and_safe_mode() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let home = dir.path().join("home");
        let st = status_in(&config, &home);
        assert!(!st.enabled && !st.safe_mode && !st.installed);

        let sessions = config.join("gamescope-session-plus/sessions.d");
        std::fs::create_dir_all(&sessions).unwrap();
        std::fs::write(sessions.join("ogui-steam"), "export X=1\n").unwrap();
        assert!(
            !status_in(&config, &home).enabled,
            "foreign override is not ours"
        );
        std::fs::write(
            sessions.join("ogui-steam"),
            format!("{MARKER}\nexport CLIENTCMD=x\n"),
        )
        .unwrap();
        std::fs::create_dir_all(config.join("nexusos")).unwrap();
        std::fs::write(config.join("nexusos/session-safe-mode"), "").unwrap();
        std::fs::create_dir_all(home.join(".local/bin")).unwrap();
        std::fs::write(home.join(".local/bin/nexusos"), "").unwrap();
        let st = status_in(&config, &home);
        assert!(st.enabled && st.safe_mode && st.installed);
    }
}
