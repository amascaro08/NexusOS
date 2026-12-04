//! Performance profiles through power-profiles-daemon's D-Bus API.
//!
//! Bazzite ships power-profiles-daemon (or `tuned-ppd`, which implements the same API).
//! Handheld Daemon's TDP controls integrate with it as well, so switching the PPD
//! profile is the least invasive "performance mode" control. NexusOS only changes the
//! profile when the user opts in, remembers the previous one, and restores it on exit.
//!
//! Bazzite 45 and newer run steamos-manager instead (the service Steam's Quick Access
//! menu uses). Its user daemon on the session bus offers the same profiles
//! (`PerformanceProfile1`) and a power limit in watts (`TdpLimit1`); both are used here
//! when power-profiles-daemon is missing.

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

    pub(crate) fn steamos_proxy<'a>(
        conn: &'a Connection,
        iface: &'static str,
    ) -> Option<Proxy<'a>> {
        zbus::blocking::proxy::Builder::<Proxy>::new(conn)
            .destination(super::STEAMOS_MANAGER)
            .ok()?
            .path(super::STEAMOS_MANAGER_PATH)
            .ok()?
            .interface(iface)
            .ok()?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .ok()
    }

    fn steamos_read() -> Option<PowerProfiles> {
        let conn = Connection::session().ok()?;
        let p = steamos_proxy(&conn, super::STEAMOS_PROFILE_IFACE)?;
        let active: String = p.get_property("PerformanceProfile").ok()?;
        let available: Vec<String> = p
            .get_property("AvailablePerformanceProfiles")
            .unwrap_or_default();
        Some(PowerProfiles { active, available })
    }

    fn steamos_set(profile: &str) -> Result<(), String> {
        let conn = Connection::session().map_err(|e| e.to_string())?;
        let p = steamos_proxy(&conn, super::STEAMOS_PROFILE_IFACE)
            .ok_or("steamos-manager not available")?;
        p.set_property("PerformanceProfile", Value::from(profile))
            .map_err(|e| e.to_string())
    }

    pub fn read() -> Option<PowerProfiles> {
        ppd_read().or_else(steamos_read)
    }

    pub fn set(profile: &str) -> Result<(), String> {
        match ppd_set(profile) {
            Ok(()) => Ok(()),
            Err(ppd) => steamos_set(profile).map_err(|e| format!("{ppd}; {e}")),
        }
    }

    pub fn tdp_read() -> Option<super::TdpLimits> {
        let conn = Connection::session().ok()?;
        let p = steamos_proxy(&conn, super::STEAMOS_TDP_IFACE)?;
        let current: u32 = p.get_property("TdpLimit").ok()?;
        let min: u32 = p.get_property("TdpLimitMin").unwrap_or(0);
        let max: u32 = p.get_property("TdpLimitMax").unwrap_or(0);
        Some(super::TdpLimits { current, min, max })
    }

    pub fn tdp_set(watts: u32) -> Result<(), String> {
        let conn = Connection::session().map_err(|e| e.to_string())?;
        let p = steamos_proxy(&conn, super::STEAMOS_TDP_IFACE)
            .ok_or("steamos-manager power limit not available")?;
        p.set_property("TdpLimit", Value::from(watts))
            .map_err(|e| e.to_string())
    }

    fn ppd_read() -> Option<PowerProfiles> {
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

    fn ppd_set(profile: &str) -> Result<(), String> {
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
    pub fn tdp_read() -> Option<super::TdpLimits> {
        None
    }
    pub fn tdp_set(_: u32) -> Result<(), String> {
        Err("unsupported".into())
    }
}

#[cfg(any(target_os = "linux", test))]
pub(crate) const STEAMOS_MANAGER: &str = "com.steampowered.SteamOSManager1";
#[cfg(any(target_os = "linux", test))]
pub(crate) const STEAMOS_MANAGER_PATH: &str = "/com/steampowered/SteamOSManager1";
#[cfg(any(target_os = "linux", test))]
pub(crate) const STEAMOS_PROFILE_IFACE: &str =
    "com.steampowered.SteamOSManager1.PerformanceProfile1";
#[cfg(any(target_os = "linux", test))]
pub(crate) const STEAMOS_TDP_IFACE: &str = "com.steampowered.SteamOSManager1.TdpLimit1";

/// The power limit steamos-manager reports, in watts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TdpLimits {
    pub current: u32,
    pub min: u32,
    pub max: u32,
}

impl TdpLimits {
    /// `watts` clamped to the device's range (when the range is known).
    pub fn clamp(&self, watts: u32) -> u32 {
        if self.max > self.min {
            watts.clamp(self.min, self.max)
        } else {
            watts
        }
    }
}

/// The power limit, or `None` without steamos-manager's `TdpLimit1`.
pub fn read_tdp() -> Option<TdpLimits> {
    imp::tdp_read()
}

/// Sets the power limit (watts, clamped to the device's range).
pub fn set_tdp(watts: u32) -> Result<(), String> {
    let watts = read_tdp().map_or(watts, |l| l.clamp(watts));
    imp::tdp_set(watts)
}

/// Remembers the power limit before NexusOS changed it and puts it back.
#[derive(Debug, Default)]
pub struct TdpGuard {
    previous: Option<u32>,
    last_set: Option<u32>,
}

impl TdpGuard {
    pub fn apply(&mut self, watts: u32) -> Result<(), String> {
        self.apply_with(None, watts, read_tdp, imp::tdp_set)
    }

    /// Compare the freshly read limit before an adaptive change. Never overwrite a
    /// different user/daemon limit observed since the preceding sample.
    pub fn apply_if(&mut self, expected: u32, watts: u32) -> Result<(), String> {
        self.apply_with(Some(expected), watts, read_tdp, imp::tdp_set)
    }

    pub fn restore_step(&mut self, expected: u32, watts: u32) -> Result<(), String> {
        if self.last_set != Some(expected) || self.previous.is_none() {
            return Err("Adaptive rollback has no matching owned power change; preserving external settings".into());
        }
        self.apply_if(expected, watts)
    }

    fn apply_with(
        &mut self,
        expected: Option<u32>,
        watts: u32,
        mut read: impl FnMut() -> Option<TdpLimits>,
        mut write: impl FnMut(u32) -> Result<(), String>,
    ) -> Result<(), String> {
        let limits = read().ok_or("Power limit unavailable; cannot retain a restore point")?;
        if expected.is_some_and(|value| value != limits.current) {
            return Err("Power changed externally; adaptive change cancelled".into());
        }
        if expected.is_some()
            && (limits.min == 0
                || limits.max <= limits.min
                || !(limits.min..=limits.max).contains(&watts))
        {
            return Err("Adaptive target is outside valid advertised power limits".into());
        }
        let target = limits.clamp(watts);
        write(target)?;
        if self.previous.is_none() || self.last_set.is_some_and(|last| last != limits.current) {
            self.previous = Some(limits.current);
        }
        self.last_set = Some(target);
        Ok(())
    }

    fn restore_with(
        &mut self,
        mut read: impl FnMut() -> Option<TdpLimits>,
        mut write: impl FnMut(u32) -> Result<(), String>,
    ) -> Result<(), String> {
        let (Some(previous), Some(last)) = (self.previous.take(), self.last_set.take()) else {
            return Ok(());
        };
        let Some(limits) = read() else {
            return Err("Cannot verify power ownership for restoration".into());
        };
        if limits.current != last {
            return Ok(());
        }
        if limits.max > limits.min && !(limits.min..=limits.max).contains(&previous) {
            return Err("Previous power limit is no longer advertised; not restored".into());
        }
        write(previous)
    }

    pub fn restore(&mut self) {
        if let Err(error) = self.restore_with(read_tdp, imp::tdp_set) {
            tracing::warn!(target: "Platform", "cannot restore owned power limit: {error}");
        }
    }
}

impl Drop for TdpGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

/// The current profiles (power-profiles-daemon, else steamos-manager), or `None`.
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
    fn power_guard_preserves_external_changes_and_only_retains_successful_writes() {
        let l = TdpLimits {
            current: 15,
            min: 5,
            max: 30,
        };
        let mut guard = TdpGuard::default();
        assert!(
            guard
                .apply_with(Some(15), 14, || Some(l), |_| Err("denied".into()))
                .is_err()
        );
        assert!(guard.previous.is_none());
        assert!(
            guard
                .apply_with(
                    Some(14),
                    13,
                    || Some(l),
                    |_| panic!("external change must not be overwritten")
                )
                .is_err()
        );
        guard
            .apply_with(
                Some(15),
                14,
                || Some(l),
                |w| {
                    assert_eq!(w, 14);
                    Ok(())
                },
            )
            .unwrap();
        guard
            .restore_with(
                || Some(TdpLimits { current: 17, ..l }),
                |_| panic!("preserve external override"),
            )
            .unwrap();
        assert!(guard.previous.is_none());
    }
    #[test]
    fn power_guard_restores_original_across_multiple_trials_and_queued_cancellation() {
        let l = TdpLimits {
            current: 15,
            min: 5,
            max: 30,
        };
        let mut guard = TdpGuard::default();
        let mut current = 15;
        for (expected, watts) in [(15, 14), (14, 13), (13, 14)] {
            let reading = TdpLimits { current, ..l };
            guard
                .apply_with(
                    Some(expected),
                    watts,
                    || Some(reading),
                    |w| {
                        current = w;
                        Ok(())
                    },
                )
                .unwrap();
        }
        let reading = TdpLimits { current, ..l };
        guard
            .restore_with(
                || Some(reading),
                |w| {
                    current = w;
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(current, 15);
        guard
            .restore_with(
                || panic!("already restored"),
                |_| panic!("already restored"),
            )
            .unwrap();
    }
    #[test]
    fn unsupported_adaptive_targets_and_lost_restore_capabilities_do_not_write() {
        let l = TdpLimits {
            current: 15,
            min: 5,
            max: 30,
        };
        let mut guard = TdpGuard::default();
        for reading in [
            None,
            Some(TdpLimits {
                min: 0,
                max: 0,
                ..l
            }),
            Some(l),
        ] {
            assert!(
                guard
                    .apply_with(Some(15), 100, || reading, |_| panic!("unsupported"))
                    .is_err()
            );
        }
        guard.apply_with(None, 10, || Some(l), |_| Ok(())).unwrap();
        assert!(
            guard
                .restore_with(
                    || Some(TdpLimits {
                        current: 10,
                        max: 12,
                        ..l
                    }),
                    |_| panic!("original no longer supported")
                )
                .is_err()
        );
    }
    #[test]
    fn labels() {
        assert_eq!(profile_label("power-saver"), "Battery saver");
        assert_eq!(profile_label("custom"), "custom");
    }

    #[test]
    fn tdp_clamps_to_device_range() {
        let l = TdpLimits {
            current: 15,
            min: 5,
            max: 30,
        };
        assert_eq!(l.clamp(40), 30);
        assert_eq!(l.clamp(2), 5);
        assert_eq!(l.clamp(20), 20);
        let unknown = TdpLimits {
            current: 15,
            min: 0,
            max: 0,
        };
        assert_eq!(unknown.clamp(40), 40);
    }

    #[test]
    fn untouched_guard_restores_nothing() {
        let g = ProfileGuard::default();
        assert!(!g.changed());
    }
}
