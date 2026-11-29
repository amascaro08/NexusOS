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

/// Child node names in D-Bus introspection XML.
pub fn child_nodes(xml: &str) -> Vec<String> {
    xml.match_indices("<node name=\"")
        .filter_map(|(i, m)| {
            let rest = &xml[i + m.len()..];
            rest.find('"').map(|end| rest[..end].to_owned())
        })
        .filter(|n| !n.is_empty() && !n.contains('/'))
        .collect()
}

/// A target type from its object path when the object doesn't report one:
/// `.../target/xbox_elite0` → `xbox-elite`.
pub fn type_from_path(path: &str) -> String {
    let leaf = path.rsplit('/').next().unwrap_or_default();
    leaf.trim_end_matches(|c: char| c.is_ascii_digit())
        .replace('_', "-")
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
    const COMPOSITE: &str = "org.shadowblip.Input.CompositeDevice";

    /// A proxy that reads properties on demand (no `GetAll` cache, which logged a
    /// warning for every missing object).
    fn proxy<'a>(conn: &'a Connection, path: &str, iface: &'static str) -> zbus::Result<Proxy<'a>> {
        zbus::blocking::proxy::Builder::<Proxy<'a>>::new(conn)
            .destination(SERVICE)?
            .path(path.to_owned())?
            .interface(iface)?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
    }

    fn introspect(conn: &Connection, path: &str) -> zbus::Result<String> {
        zbus::blocking::fdo::IntrospectableProxy::builder(conn)
            .destination(SERVICE)?
            .path(path.to_owned())?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()?
            .introspect()
            .map_err(Into::into)
    }

    /// Every object path below InputPlumber's root that implements the composite device
    /// interface. Found by walking the object tree: the numbering of composite devices
    /// grows as devices are re-created, so guessing paths does not work.
    fn composite_paths(conn: &Connection) -> zbus::Result<Vec<String>> {
        let mut found = Vec::new();
        let mut queue = vec![("/org/shadowblip/InputPlumber".to_owned(), 0u8)];
        let mut visited = 0;
        while let Some((path, depth)) = queue.pop() {
            visited += 1;
            if visited > 300 {
                break;
            }
            let Ok(xml) = introspect(conn, &path) else {
                continue;
            };
            // Only the CompositeDeviceN objects themselves (the root can mention the
            // interface name too, but does not implement it).
            let leaf = path.rsplit('/').next().unwrap_or_default();
            if leaf.starts_with("CompositeDevice")
                && xml.contains(&format!("interface name=\"{COMPOSITE}\""))
            {
                found.push(path.clone());
            }
            if depth >= 4 {
                continue;
            }
            for child in super::child_nodes(&xml) {
                let child_path = if path.ends_with('/') {
                    format!("{path}{child}")
                } else {
                    format!("{path}/{child}")
                };
                queue.push((child_path, depth + 1));
            }
        }
        found.sort();
        Ok(found)
    }

    /// `(path, target types)` of every composite device.
    pub fn composites(conn: &Connection) -> zbus::Result<Vec<(String, Vec<String>)>> {
        let mut out = Vec::new();
        for path in composite_paths(conn)? {
            // InputPlumber publishes `TargetDevices` as `as` (strings); older releases
            // used `ao`. Accept both.
            let p = proxy(conn, &path, COMPOSITE)?;
            let targets: Vec<String> = match p.get_property::<Vec<String>>("TargetDevices") {
                Ok(t) => t,
                Err(first) => match p.get_property::<Vec<OwnedObjectPath>>("TargetDevices") {
                    Ok(t) => t.into_iter().map(|o| o.to_string()).collect(),
                    Err(_) => {
                        tracing::warn!(target: "Platform", "cannot read TargetDevices of {path}: {first}");
                        continue;
                    }
                },
            };
            let types = targets
                .iter()
                .map(|t| {
                    proxy(conn, t, "org.shadowblip.Input.Target")
                        .and_then(|p| p.get_property::<String>("DeviceType"))
                        .unwrap_or_else(|_| super::type_from_path(t))
                })
                .collect();
            out.push((path, types));
        }
        Ok(out)
    }

    fn set_targets(conn: &Connection, path: &str, types: &[String]) -> zbus::Result<()> {
        proxy(conn, path, COMPOSITE)?.call_method("SetTargetDevices", &(types.to_vec(),))?;
        Ok(())
    }

    impl XboxTargetGuard {
        /// Presents an Xbox Elite gamepad on every composite device that has no
        /// readable gamepad. Returns a guard that restores the originals.
        pub fn ensure() -> Result<Self, String> {
            let conn = Connection::system().map_err(|e| e.to_string())?;
            let mut guard = Self::default();
            let devices = composites(&conn).map_err(|e| e.to_string())?;
            if devices.is_empty() {
                return Err("InputPlumber reported no composite devices".into());
            }
            tracing::debug!(target: "Platform", ?devices, "InputPlumber composite devices");
            for (path, types) in devices {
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

/// Calls `on_change` (from a background thread) whenever InputPlumber adds, removes or
/// re-targets a composite device, or restarts — debounced by a second — and at least
/// every [`WATCH_FALLBACK`] in case a signal was missed. Input events (the `dbus`
/// target's per-button signals) are not matched.
pub const WATCH_FALLBACK: std::time::Duration = std::time::Duration::from_secs(60);

#[cfg(target_os = "linux")]
pub fn watch(mut on_change: Box<dyn FnMut() + Send>) {
    use std::time::Duration;
    use zbus::blocking::{Connection, MessageIterator};
    use zbus::message::Type;

    const SERVICE: &str = "org.shadowblip.InputPlumber";
    let conn = match Connection::system() {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(target: "Platform", "InputPlumber watch unavailable: {e}");
            return;
        }
    };
    let rules = [
        zbus::MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(SERVICE)
            .and_then(|b| b.interface("org.freedesktop.DBus.ObjectManager"))
            .map(|b| b.build()),
        zbus::MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(SERVICE)
            .and_then(|b| b.interface("org.freedesktop.DBus.Properties"))
            .and_then(|b| b.member("PropertiesChanged"))
            .and_then(|b| b.arg(0, "org.shadowblip.Input.CompositeDevice"))
            .map(|b| b.build()),
        zbus::MatchRule::builder()
            .msg_type(Type::Signal)
            .sender("org.freedesktop.DBus")
            .and_then(|b| b.member("NameOwnerChanged"))
            .and_then(|b| b.arg(0, SERVICE))
            .map(|b| b.build()),
    ];
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    for rule in rules.into_iter().flatten() {
        let Ok(iter) = MessageIterator::for_match_rule(rule, &conn, Some(64)) else {
            continue;
        };
        let tx = tx.clone();
        let _ = std::thread::Builder::new()
            .name("ip-watch".into())
            .spawn(move || {
                for _ in iter.flatten() {
                    if tx.send(()).is_err() {
                        break;
                    }
                }
            });
    }
    drop(tx);
    let _ = std::thread::Builder::new()
        .name("ip-watch".into())
        .spawn(move || {
            // Keep the connection (and with it the match rules) alive.
            let _conn = conn;
            loop {
                match rx.recv_timeout(WATCH_FALLBACK) {
                    Ok(()) => {
                        // Let a burst of changes (a device being re-created) settle.
                        std::thread::sleep(Duration::from_secs(1));
                        while rx.try_recv().is_ok() {}
                        tracing::debug!(target: "Platform", "InputPlumber devices changed");
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        // No signal subscription worked: fall back to the periodic check.
                        std::thread::sleep(WATCH_FALLBACK);
                    }
                }
                on_change();
            }
        });
}

#[cfg(not(target_os = "linux"))]
pub fn watch(_on_change: Box<dyn FnMut() + Send>) {}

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
    fn parses_introspection_children() {
        let xml = r#"<node><interface name="x"/><node name="CompositeDevice12"/><node name="devices"/></node>"#;
        assert_eq!(child_nodes(xml), v(&["CompositeDevice12", "devices"]));
    }

    #[test]
    fn type_from_target_path() {
        assert_eq!(
            type_from_path("/org/shadowblip/InputPlumber/devices/target/deck_uhid0"),
            "deck-uhid"
        );
        assert_eq!(type_from_path("/x/target/gamepad3"), "gamepad");
    }

    #[test]
    fn xbox_targets_are_left_alone() {
        assert!(has_readable_gamepad(&v(&["xbox-elite", "mouse"])));
        assert!(has_readable_gamepad(&v(&["ds5-edge"])));
    }
}
