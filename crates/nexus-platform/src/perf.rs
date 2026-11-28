//! Performance profiles through power-profiles-daemon's D-Bus API.
//!
//! Bazzite ships power-profiles-daemon (or `tuned-ppd`, which implements the same API).
//! Handheld Daemon's TDP controls integrate with it as well, so switching the PPD
//! profile is the least invasive "performance mode" control. NexusOS only changes the
//! profile when the user opts in, remembers the previous one, and restores it on exit.

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PowerProfiles {
    pub active: String,
    pub available: Vec<String>,
}

/// Human label for a PPD profile id.
pub fn profile_label(id: &str) -> &str {
    match id {
        "power-saver" => "Battery saver",
        "balanced" => "Balanced",
        "performance" => "Performance",
        other => other,
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::PowerProfiles;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{OwnedValue, Value};

    /// Newer releases use the UPower name; older ones only the hadess one.
    const SERVICES: [(&str, &str, &str); 2] = [
        (
            "org.freedesktop.UPower.PowerProfiles",
            "/org/freedesktop/UPower/PowerProfiles",
            "org.freedesktop.UPower.PowerProfiles",
        ),
        (
            "net.hadess.PowerProfiles",
            "/net/hadess/PowerProfiles",
            "net.hadess.PowerProfiles",
        ),
    ];

    fn proxy(conn: &Connection) -> Option<Proxy<'static>> {
        SERVICES.iter().find_map(|(name, path, iface)| {
            // No `GetAll` property cache: on systems without power-profiles-daemon it
            // logged a warning on every 5-second poll.
            let p = zbus::blocking::proxy::Builder::<Proxy>::new(conn)
                .destination(*name)
                .ok()?
                .path(*path)
                .ok()?
                .interface(*iface)
                .ok()?
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .ok()?;
            p.get_property::<String>("ActiveProfile").ok()?;
            Some(p)
        })
    }

    pub fn read() -> Option<PowerProfiles> {
        let conn = Connection::system().ok()?;
        let p = proxy(&conn)?;
        let active: String = p.get_property("ActiveProfile").ok()?;
        let raw: Vec<std::collections::HashMap<String, OwnedValue>> =
            p.get_property("Profiles").unwrap_or_default();
        let available = raw
            .iter()
            .filter_map(|m| {
                let v = m.get("Profile")?;
                String::try_from(v.try_clone().ok()?).ok()
            })
            .collect();
        Some(PowerProfiles { active, available })
    }

    pub fn set(profile: &str) -> Result<(), String> {
        let conn = Connection::system().map_err(|e| e.to_string())?;
        let p = proxy(&conn).ok_or("power-profiles-daemon not available")?;
        p.set_property("ActiveProfile", Value::from(profile))
            .map_err(|e| e.to_string())
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::PowerProfiles;
    pub fn read() -> Option<PowerProfiles> {
        None
    }
    pub fn set(_: &str) -> Result<(), String> {
        Err("unsupported".into())
    }
}

/// The current profiles, or `None` without power-profiles-daemon.
pub fn read_profiles() -> Option<PowerProfiles> {
    imp::read()
}

/// Switches the active profile.
pub fn set_profile(profile: &str) -> Result<(), String> {
    imp::set(profile)
}

/// Remembers the profile active before NexusOS changed it and puts it back.
#[derive(Debug, Default)]
pub struct ProfileGuard {
    previous: Option<String>,
}

impl ProfileGuard {
    /// Switches to `profile`, remembering the first profile seen.
    pub fn apply(&mut self, profile: &str) -> Result<(), String> {
        if self.previous.is_none() {
            self.previous = read_profiles().map(|p| p.active);
        }
        set_profile(profile)
    }

    pub fn restore(&mut self) {
        if let Some(previous) = self.previous.take()
            && let Err(error) = set_profile(&previous)
        {
            tracing::warn!(target: "Platform", "cannot restore power profile: {error}");
        }
    }

    pub fn changed(&self) -> bool {
        self.previous.is_some()
    }
}

impl Drop for ProfileGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(profile_label("power-saver"), "Battery saver");
        assert_eq!(profile_label("custom"), "custom");
    }

    #[test]
    fn untouched_guard_restores_nothing() {
        let g = ProfileGuard::default();
        assert!(!g.changed());
    }
}
