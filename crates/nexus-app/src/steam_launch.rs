// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! Start NexusOS through Steam when it is opened from the desktop while Steam runs.
//!
//! In Desktop Mode, Steam reads the ROG Ally's built-in controller and re-emits it with its
//! *Desktop Layout* (buttons partly turned into keyboard and mouse input) to every app that
//! Steam did not launch. Apps Steam launches get their own controller configuration
//! instead — that is why the controller behaves correctly in Gaming Mode. So when NexusOS
//! is started from the application menu while Steam is running and the NexusOS Steam
//! shortcut exists, it asks Steam to launch that shortcut and exits.
//!
//! Loop guard: a marker file is written before handing over; a start within
//! [`GUARD`] of that marker without Steam's launch environment means Steam did not
//! launch us, and NexusOS starts directly.

use std::path::{Path, PathBuf};
use std::time::Duration;

const APP_NAME: &str = "NexusOS";
const GUARD: Duration = Duration::from_secs(30);

/// CRC-32 (IEEE 802.3), as Python's `binascii.crc32`.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// The 64-bit game id Steam uses in `steam://rungameid/` for a non-Steam shortcut whose
/// `Exe` field is `exe_field` (including its quotes).
pub fn shortcut_game_id(exe_field: &str) -> u64 {
    let appid = crc32(format!("{exe_field}{APP_NAME}").as_bytes()) | 0x8000_0000;
    (u64::from(appid) << 32) | 0x0200_0000
}

/// Steam set its launch environment for this process.
pub fn launched_by_steam() -> bool {
    ["SteamGameId", "SteamAppId", "SteamClientLaunch"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty() && v != "0"))
}

/// A process named `steam` is running for anyone (`/proc/*/comm`).
pub fn steam_running() -> bool {
    std::fs::read_dir("/proc")
        .map(|rd| {
            rd.filter_map(Result::ok).any(|e| {
                std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim() == "steam")
            })
        })
        .unwrap_or(false)
}

fn steam_roots(home: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for c in [
        ".local/share/Steam",
        ".steam/steam",
        ".var/app/com.valvesoftware.Steam/data/Steam",
    ] {
        if let Ok(real) = std::fs::canonicalize(home.join(c))
            && real.join("userdata").is_dir()
            && !out.contains(&real)
        {
            out.push(real);
        }
    }
    out
}

/// The installer's Steam shortcut for `launcher`, if present: its game id.
pub fn find_shortcut(home: &Path, launcher: &Path) -> Option<u64> {
    let exe_field = format!("\"{}\"", launcher.display());
    for root in steam_roots(home) {
        let Ok(users) = std::fs::read_dir(root.join("userdata")) else {
            continue;
        };
        for user in users.filter_map(Result::ok) {
            let vdf = user.path().join("config/shortcuts.vdf");
            if let Ok(bytes) = std::fs::read(&vdf)
                && bytes
                    .windows(exe_field.len())
                    .any(|w| w == exe_field.as_bytes())
            {
                return Some(shortcut_game_id(&exe_field));
            }
        }
    }
    None
}

fn marker() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/state")))?;
    Some(state.join("nexusos/steam-handover"))
}

/// What [`decide`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Ask Steam to launch this game id.
    HandOver(u64),
    /// Start here, with the reason (for the log).
    StartHere(&'static str),
}

/// Whether this desktop start should go through Steam.
pub fn decide(enabled: bool, plain_start: bool) -> Decision {
    if !cfg!(target_os = "linux") {
        return Decision::StartHere("not Linux");
    }
    if !enabled {
        return Decision::StartHere("turned off in Settings");
    }
    if !plain_start {
        return Decision::StartHere("started with command-line options");
    }
    if launched_by_steam() {
        if let Some(m) = marker() {
            let _ = std::fs::remove_file(m);
        }
        return Decision::StartHere("launched by Steam");
    }
    if std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_some() {
        return Decision::StartHere("inside gamescope");
    }
    if let Some(m) = marker()
        && let Ok(meta) = std::fs::metadata(&m)
    {
        let _ = std::fs::remove_file(&m);
        if meta
            .modified()
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < GUARD)
        {
            return Decision::StartHere("Steam did not launch NexusOS a moment ago");
        }
    }
    if !steam_running() {
        return Decision::StartHere("Steam is not running");
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Decision::StartHere("no HOME");
    };
    let launcher = home.join(".local/bin/nexusos");
    match find_shortcut(&home, &launcher) {
        Some(id) => Decision::HandOver(id),
        None => Decision::StartHere("no NexusOS shortcut in Steam"),
    }
}

/// Asks Steam to launch the shortcut. `Err` when Steam could not be asked.
pub fn hand_over(game_id: u64) -> Result<(), String> {
    if let Some(m) = marker() {
        if let Some(dir) = m.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&m, b"");
    }
    let url = format!("steam://rungameid/{game_id}");
    let spawn = |program: &str| {
        std::process::Command::new(program)
            .arg(&url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
    };
    spawn("steam")
        .or_else(|_| spawn("xdg-open"))
        .map(|_| ())
        .map_err(|e| {
            if let Some(m) = marker() {
                let _ = std::fs::remove_file(m);
            }
            e.to_string()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_python() {
        // binascii.crc32(b"123456789") == 0xCBF43926
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn game_id_matches_the_installer() {
        // python3 -c 'import binascii;print((binascii.crc32(b"\"/home/deck/.local/bin/nexusos\"NexusOS")|0x80000000)<<32|0x02000000)'
        let id = shortcut_game_id("\"/home/deck/.local/bin/nexusos\"");
        let crc = crc32(b"\"/home/deck/.local/bin/nexusos\"NexusOS") | 0x8000_0000;
        assert_eq!(id, (u64::from(crc) << 32) | 0x0200_0000);
        assert_eq!(id & 0xFFFF_FFFF, 0x0200_0000);
        assert_eq!(id, 10_120_893_014_885_793_792);
    }

    #[test]
    fn finds_the_shortcut_in_shortcuts_vdf() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let cfg = home.join(".local/share/Steam/userdata/1234/config");
        std::fs::create_dir_all(&cfg).unwrap();
        let launcher = home.join(".local/bin/nexusos");
        let mut vdf = b"\x00shortcuts\x00\x00\x30\x00\x01Exe\x00".to_vec();
        vdf.extend_from_slice(format!("\"{}\"", launcher.display()).as_bytes());
        vdf.extend_from_slice(b"\x00\x08\x08");
        std::fs::write(cfg.join("shortcuts.vdf"), &vdf).unwrap();
        assert!(find_shortcut(home, &launcher).is_some());
        assert!(find_shortcut(home, &home.join("other")).is_none());
    }
}
