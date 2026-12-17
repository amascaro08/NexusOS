//! What system NexusOS is running on: device model, Bazzite release, session type and
//! which input/hardware manager owns the controller.
//!
//! Bazzite moved from Handheld Daemon (hhd) to InputPlumber + OpenGamepadUI-era
//! components in 2025; either may be present. Detection is read-only and never assumes
//! one configuration.

use serde::Serialize;

use crate::SysRoot;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Device {
    RogAlly,
    RogAllyX,
    /// Another handheld or PC; the DMI product name is kept for diagnostics.
    Other(String),
    Unknown,
}

impl Device {
    pub fn is_rog_ally(&self) -> bool {
        matches!(self, Device::RogAlly | Device::RogAllyX)
    }
    pub fn label(&self) -> String {
        match self {
            Device::RogAlly => "ROG Ally".into(),
            Device::RogAllyX => "ROG Ally X".into(),
            Device::Other(name) => name.clone(),
            Device::Unknown => "Unknown device".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Session {
    /// Inside gamescope (Steam Gaming Mode, or the optional NexusOS session).
    Gamescope,
    /// A desktop Wayland session (Bazzite Desktop Mode, KDE Plasma).
    DesktopWayland,
    DesktopX11,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum InputManager {
    InputPlumber,
    HandheldDaemon,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SystemInfo {
    pub device: Device,
    pub os_name: String,
    pub os_version: String,
    pub is_bazzite: bool,
    /// `rpm-ostree`/bootc image (immutable /usr).
    pub atomic: bool,
    pub session: Session,
    pub steam_running: bool,
    pub input_manager: InputManager,
    pub opengamepadui_installed: bool,
    pub flatpak: bool,
    pub appimage: bool,
}

/// `/sys/class/dmi/id/product_name` → device. Ally: `RC71L`, Ally X: `RC72LA`.
pub fn device_from_dmi(product_name: &str, board_name: &str) -> Device {
    let joined = format!("{product_name} {board_name}");
    if joined.contains("RC72L") {
        Device::RogAllyX
    } else if joined.contains("RC71L") || joined.contains("ROG Ally") {
        Device::RogAlly
    } else if product_name.is_empty() {
        Device::Unknown
    } else {
        Device::Other(product_name.to_owned())
    }
}

/// `KEY=value` pairs from os-release.
pub fn os_release_field(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        (k == key).then(|| v.trim_matches('"').to_owned())
    })
}

pub fn session_from_env(get: impl Fn(&str) -> Option<String>) -> Session {
    if get("GAMESCOPE_WAYLAND_DISPLAY").is_some()
        || get("XDG_CURRENT_DESKTOP").is_some_and(|d| d.eq_ignore_ascii_case("gamescope"))
        || get("SteamDeck").is_some_and(|v| v == "1") && get("GAMESCOPE_DISPLAY").is_some()
    {
        Session::Gamescope
    } else if get("WAYLAND_DISPLAY").is_some() {
        Session::DesktopWayland
    } else if get("DISPLAY").is_some() {
        Session::DesktopX11
    } else {
        Session::Unknown
    }
}

fn process_running(root: &SysRoot, names: &[&str]) -> bool {
    root.list("/proc").iter().any(|p| {
        p.file_name()
            .is_some_and(|n| n.to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
            && root
                .read_trimmed(p.join("comm"))
                .is_some_and(|comm| names.iter().any(|n| comm == *n))
    })
}

/// NexusOS: InputPlumber's composite devices and the virtual controllers each one
/// presents (e.g. `xbox-elite`, `deck-uhid`), read over D-Bus. `Err` explains why it
/// could not be read (not running, access denied).
#[cfg(target_os = "linux")]
pub fn inputplumber_targets() -> Result<Vec<(String, Vec<String>)>, String> {
    let conn = zbus::blocking::Connection::system().map_err(|e| e.to_string())?;
    crate::inputplumber::composites_public(&conn).map_err(|e| e.to_string())
}

#[cfg(not(target_os = "linux"))]
pub fn inputplumber_targets() -> Result<Vec<(String, Vec<String>)>, String> {
    Err("unsupported".into())
}

pub fn detect(root: &SysRoot) -> SystemInfo {
    let product = root
        .read_trimmed(root.join("/sys/class/dmi/id/product_name"))
        .unwrap_or_default();
    let board = root
        .read_trimmed(root.join("/sys/class/dmi/id/board_name"))
        .unwrap_or_default();
    let os_release = root
        .read_trimmed(root.join("/etc/os-release"))
        .or_else(|| root.read_trimmed(root.join("/usr/lib/os-release")))
        .unwrap_or_default();
    let os_id = os_release_field(&os_release, "ID").unwrap_or_default();
    let os_name = os_release_field(&os_release, "PRETTY_NAME")
        .or_else(|| os_release_field(&os_release, "NAME"))
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "macOS".into()
            } else {
                "Linux".into()
            }
        });
    let os_version = os_release_field(&os_release, "VERSION_ID").unwrap_or_default();
    let is_bazzite = os_id == "bazzite"
        || os_release_field(&os_release, "VARIANT_ID").is_some_and(|v| v.contains("bazzite"))
        || os_name.to_ascii_lowercase().contains("bazzite");
    let atomic = root.join("/run/ostree-booted").exists();

    let input_manager = if process_running(root, &["inputplumber"]) {
        InputManager::InputPlumber
    } else if process_running(root, &["hhd"]) || root.join("/run/hhd/api").exists() {
        InputManager::HandheldDaemon
    } else {
        InputManager::None
    };

    SystemInfo {
        device: device_from_dmi(&product, &board),
        os_name,
        os_version,
        is_bazzite,
        atomic,
        session: session_from_env(|k| std::env::var(k).ok()),
        steam_running: process_running(root, &["steam", "steamwebhelper"]),
        input_manager,
        opengamepadui_installed: crate::which("opengamepadui").is_some(),
        flatpak: root.join("/.flatpak-info").exists(),
        appimage: std::env::var_os("APPIMAGE").is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write;

    #[test]
    fn dmi_detection() {
        assert_eq!(
            device_from_dmi("ROG Ally RC71L_RC71L", "RC71L"),
            Device::RogAlly
        );
        assert_eq!(
            device_from_dmi("ROG Ally X RC72LA_RC72LA", "RC72LA"),
            Device::RogAllyX
        );
        assert_eq!(
            device_from_dmi("Jupiter", ""),
            Device::Other("Jupiter".into())
        );
        assert_eq!(device_from_dmi("", ""), Device::Unknown);
    }

    #[test]
    fn session_detection() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(
            session_from_env(env(&[("GAMESCOPE_WAYLAND_DISPLAY", "gamescope-0")])),
            Session::Gamescope
        );
        assert_eq!(
            session_from_env(env(&[("WAYLAND_DISPLAY", "wayland-0")])),
            Session::DesktopWayland
        );
        assert_eq!(session_from_env(env(&[])), Session::Unknown);
    }

    #[test]
    fn detects_bazzite_and_inputplumber() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "sys/class/dmi/id/product_name", "ROG Ally RC71L_RC71L");
        write(
            r,
            "etc/os-release",
            "NAME=\"Bazzite\"\nID=bazzite\nVERSION_ID=\"43\"\nPRETTY_NAME=\"Bazzite 43\"\n",
        );
        write(r, "run/ostree-booted", "");
        write(r, "proc/812/comm", "inputplumber\n");
        write(r, "proc/self/comm", "nexusos\n");
        let info = detect(&SysRoot::new(r));
        assert!(info.device.is_rog_ally());
        assert!(info.is_bazzite);
        assert!(info.atomic);
        assert_eq!(info.os_version, "43");
        assert_eq!(info.input_manager, InputManager::InputPlumber);
    }

    #[test]
    fn detects_hhd_socket() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "run/hhd/api", "");
        assert_eq!(
            detect(&SysRoot::new(dir.path())).input_manager,
            InputManager::HandheldDaemon
        );
    }
}
