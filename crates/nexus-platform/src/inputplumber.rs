//! NexusOS: InputPlumber controller presentation.
//!
//! InputPlumber turns the handheld's built-in controller into one or more virtual
//! "target" devices. On some Bazzite setups the gamepad target is a Steam Deck controller
//! (`deck-uhid`), which only Steam can read; other applications then see no controller at
//! all. When NexusOS finds no usable controller, [`XboxTargetGuard::ensure`] asks
//! InputPlumber to present an Xbox Elite controller instead (keeping the mouse, keyboard
//! and touch targets) and puts the original targets back when the guard is dropped — on
//! NexusOS exit.
//!
//! InputPlumber's polkit rules allow members of `wheel` (the Bazzite desktop user) to do
//! this without a password; anyone else gets an error and nothing changes.

/// Target types that applications can read as an evdev gamepad.
const READABLE_GAMEPADS: [&str; 8] = [
    "xbox-elite",
    "xbox-series",
    "xb360",
    "gamepad",
    "ds5",
    "ds5-edge",
    "ds5-edge-bt",
    "horipad-steam",
];

/// Target types to keep when swapping the gamepad (non-gamepad roles).
const KEEP: [&str; 5] = ["mouse", "keyboard", "touchscreen", "touchpad", "dbus"];

/// Whether a composite device's targets already include a gamepad apps can read.
pub fn has_readable_gamepad(types: &[String]) -> bool {
    types
        .iter()
        .any(|t| READABLE_GAMEPADS.contains(&t.as_str()))
}

/// The target list with the gamepad replaced by an Xbox Elite controller.
pub fn with_xbox_gamepad(types: &[String]) -> Vec<String> {
    let mut out = vec!["xbox-elite".to_owned()];
    for t in types {
        if KEEP.contains(&t.as_str()) && t != "dbus" && !out.contains(t) {
            out.push(t.clone());
        }
    }
    out
}

/// Restores InputPlumber's original targets when dropped.
#[derive(Debug, Default)]
pub struct XboxTargetGuard {
    /// `(composite device path, original target types)`.
    changed: Vec<(String, Vec<String>)>,
}

impl XboxTargetGuard {
    pub fn changed_anything(&self) -> bool {
        !self.changed.is_empty()
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::OwnedObjectPath;

    const SERVICE: &str = "org.shadowblip.InputPlumber";

    fn composite<'a>(conn: &'a Connection, path: &str) -> zbus::Result<Proxy<'a>> {
        Proxy::new(
            conn,
            SERVICE,
            path.to_owned(),
            "org.shadowblip.Input.CompositeDevice",
        )
    }

    /// `(path, target types)` of every composite device.
    pub fn composites(conn: &Connection) -> zbus::Result<Vec<(String, Vec<String>)>> {
        let mut out = Vec::new();
        for i in 0..8 {
            let path = format!("/org/shadowblip/InputPlumber/CompositeDevice{i}");
            let proxy = composite(conn, &path)?;
            let Ok(targets) = proxy.get_property::<Vec<OwnedObjectPath>>("TargetDevices") else {
                continue;
            };
            let types = targets
                .iter()
                .filter_map(|t| {
                    Proxy::new(
                        conn,
                        SERVICE,
                        t.as_str().to_owned(),
                        "org.shadowblip.Input.Target",
                    )
                    .ok()?
                    .get_property::<String>("DeviceType")
                    .ok()
                })
                .collect();
            out.push((path, types));
        }
        Ok(out)
    }

    fn set_targets(conn: &Connection, path: &str, types: &[String]) -> zbus::Result<()> {
        composite(conn, path)?.call_method("SetTargetDevices", &(types.to_vec(),))?;
        Ok(())
    }

    impl XboxTargetGuard {
        /// Presents an Xbox Elite gamepad on every composite device that has no
        /// readable gamepad. Returns a guard that restores the originals.
        pub fn ensure() -> Result<Self, String> {
            let conn = Connection::system().map_err(|e| e.to_string())?;
            let mut guard = Self::default();
            for (path, types) in composites(&conn).map_err(|e| e.to_string())? {
                if types.is_empty() || has_readable_gamepad(&types) {
                    continue;
                }
                let wanted = with_xbox_gamepad(&types);
                tracing::info!(
                    target: "Platform",
                    "InputPlumber presents {types:?}; switching to {wanted:?} while NexusOS runs"
                );
                set_targets(&conn, &path, &wanted).map_err(|e| e.to_string())?;
                guard.changed.push((path, types));
            }
            Ok(guard)
        }
    }

    impl Drop for XboxTargetGuard {
        fn drop(&mut self) {
            if self.changed.is_empty() {
                return;
            }
            let Ok(conn) = Connection::system() else {
                return;
            };
            for (path, types) in self.changed.drain(..) {
                match set_targets(&conn, &path, &types) {
                    Ok(()) => {
                        tracing::info!(target: "Platform", "InputPlumber targets restored to {types:?}")
                    }
                    Err(e) => {
                        tracing::warn!(target: "Platform", "cannot restore InputPlumber targets: {e}")
                    }
                }
            }
        }
    }
}

/// `(composite device path, target types)` for diagnostics.
#[cfg(target_os = "linux")]
pub fn composites_public(
    conn: &zbus::blocking::Connection,
) -> zbus::Result<Vec<(String, Vec<String>)>> {
    imp::composites(conn)
}

#[cfg(not(target_os = "linux"))]
impl XboxTargetGuard {
    pub fn ensure() -> Result<Self, String> {
        Err("unsupported".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn deck_target_is_swapped_keeping_mouse_and_keyboard() {
        let t = v(&["deck-uhid", "mouse", "keyboard", "dbus"]);
        assert!(!has_readable_gamepad(&t));
        assert_eq!(
            with_xbox_gamepad(&t),
            v(&["xbox-elite", "mouse", "keyboard"])
        );
    }

    #[test]
    fn xbox_targets_are_left_alone() {
        assert!(has_readable_gamepad(&v(&["xbox-elite", "mouse"])));
        assert!(has_readable_gamepad(&v(&["ds5-edge"])));
    }
}
