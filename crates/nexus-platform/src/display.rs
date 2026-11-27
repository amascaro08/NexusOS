//! Screen brightness.
//!
//! Reads `/sys/class/backlight/<dev>/{brightness,max_brightness}`. Writes go through
//! systemd-logind's `org.freedesktop.login1.Session.SetBrightness`, which lets the user
//! of the active session change the backlight without root or udev rules (systemd ≥ 243,
//! present on every Bazzite release).

use serde::Serialize;

use crate::SysRoot;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Backlight {
    pub device: String,
    pub current: u64,
    pub max: u64,
}

impl Backlight {
    pub fn fraction(&self) -> f32 {
        if self.max == 0 {
            0.0
        } else {
            self.current as f32 / self.max as f32
        }
    }

    /// The raw value for `fraction`, never fully off (a black screen with no way back
    /// is worse than a slightly lit one).
    pub fn raw_for(&self, fraction: f32) -> u64 {
        let min = (self.max / 100).max(1);
        ((fraction.clamp(0.0, 1.0) * self.max as f32).round() as u64).clamp(min, self.max)
    }
}

/// The internal panel's backlight (`amdgpu_bl*` on the ROG Ally), if any.
pub fn read_backlight(root: &SysRoot) -> Option<Backlight> {
    let devices = root.list("/sys/class/backlight");
    // Prefer firmware/raw panel devices over platform ones, like most desktops do.
    let pick = devices
        .iter()
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("amdgpu_bl"))
        })
        .or_else(|| devices.first())?;
    Some(Backlight {
        device: pick.file_name()?.to_string_lossy().into_owned(),
        current: root.read_u64(pick.join("brightness"))?,
        max: root.read_u64(pick.join("max_brightness"))?,
    })
}

#[derive(Debug, thiserror::Error)]
pub enum BrightnessError {
    #[error("no backlight device")]
    NoDevice,
    #[error("logind: {0}")]
    Logind(String),
    #[error("brightness control is only available on Linux")]
    Unsupported,
}

/// Sets the backlight to `fraction` (0–1) through logind.
pub fn set_brightness(root: &SysRoot, fraction: f32) -> Result<Backlight, BrightnessError> {
    let mut backlight = read_backlight(root).ok_or(BrightnessError::NoDevice)?;
    let raw = backlight.raw_for(fraction);
    logind_set_brightness(&backlight.device, raw)?;
    backlight.current = raw;
    Ok(backlight)
}

#[cfg(target_os = "linux")]
fn logind_set_brightness(device: &str, raw: u64) -> Result<(), BrightnessError> {
    let err = |e: zbus::Error| BrightnessError::Logind(e.to_string());
    let conn = zbus::blocking::Connection::system().map_err(err)?;
    let value = u32::try_from(raw).unwrap_or(u32::MAX);
    conn.call_method(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1/session/auto",
        Some("org.freedesktop.login1.Session"),
        "SetBrightness",
        &("backlight", device, value),
    )
    .map_err(err)?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn logind_set_brightness(_device: &str, _raw: u64) -> Result<(), BrightnessError> {
    Err(BrightnessError::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write;

    #[test]
    fn prefers_amdgpu_backlight() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "sys/class/backlight/acpi_video0/brightness", "5");
        write(r, "sys/class/backlight/acpi_video0/max_brightness", "10");
        write(r, "sys/class/backlight/amdgpu_bl1/brightness", "128");
        write(r, "sys/class/backlight/amdgpu_bl1/max_brightness", "255");
        let b = read_backlight(&SysRoot::new(r)).unwrap();
        assert_eq!(b.device, "amdgpu_bl1");
        assert!((b.fraction() - 0.502).abs() < 0.01);
    }

    #[test]
    fn raw_value_never_goes_dark() {
        let b = Backlight {
            device: "x".into(),
            current: 0,
            max: 255,
        };
        assert_eq!(b.raw_for(0.0), 2);
        assert_eq!(b.raw_for(1.0), 255);
        assert_eq!(b.raw_for(2.0), 255);
        assert_eq!(b.raw_for(0.5), 128);
    }
}
