// NexusOS — GPL-3.0-only.
//! Explicit, on-demand BlueZ operations. No background polling or default-agent takeover.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub adapters: Vec<Adapter>,
    pub devices: Vec<Device>,
}
#[derive(Debug, Clone)]
pub struct Adapter {
    pub path: String,
    pub name: String,
    pub powered: bool,
    pub discovering: bool,
}
#[derive(Debug, Clone)]
pub struct Device {
    pub path: String,
    pub adapter: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    pub battery: Option<u8>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Refresh,
    Discover,
    Connect(String),
    Disconnect(String),
    Pair(String),
    Forget(String),
}
pub fn run(action: Action, allowed: impl Fn() -> bool) -> Result<Snapshot, String> {
    if !allowed() {
        return Err("Finish the current game before changing Bluetooth devices.".into());
    }
    #[cfg(target_os = "linux")]
    {
        imp::run(action, allowed)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = action;
        Err("Bluetooth controls require Linux with BlueZ and system D-Bus access.".into())
    }
}
#[cfg(any(target_os = "linux", test))]
fn selected<'a>(snapshot: &'a Snapshot, path: &str) -> Result<&'a Device, String> {
    snapshot
        .devices
        .iter()
        .find(|device| {
            device.path == path
                && snapshot
                    .adapters
                    .iter()
                    .any(|a| a.path == device.adapter && a.powered)
        })
        .ok_or_else(|| "Device or powered adapter changed. Refresh Bluetooth devices.".into())
}
#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use std::{
        collections::HashMap,
        time::{Duration, Instant},
    };
    use zbus::{
        blocking::{Connection, Proxy},
        zvariant::{OwnedObjectPath, OwnedValue},
    };
    const SERVICE: &str = "org.bluez";
    const ADAPTER: &str = "org.bluez.Adapter1";
    const DEVICE: &str = "org.bluez.Device1";
    const AGENT: &str = "/org/nexusos/BluetoothAgent";
    type Props = HashMap<String, OwnedValue>;
    type Objects = HashMap<OwnedObjectPath, HashMap<String, Props>>;
    fn error(_: impl std::fmt::Display) -> String {
        "BlueZ could not complete the request. Check Bluetooth power, device pairing mode and this session's permissions; PIN/passkey pairing needs Desktop Mode.".into()
    }
    fn proxy<'a>(conn: &'a Connection, path: &str, interface: &str) -> Result<Proxy<'a>, String> {
        zbus::blocking::proxy::Builder::<Proxy<'a>>::new(conn)
            .destination(SERVICE)
            .and_then(|b| b.path(path.to_owned()))
            .and_then(|b| b.interface(interface.to_owned()))
            .map(|b| b.cache_properties(zbus::proxy::CacheProperties::No))
            .and_then(|b| b.build())
            .map_err(error)
    }
    fn name(props: &Props) -> String {
        props
            .get("Alias")
            .or_else(|| props.get("Name"))
            .and_then(|v| <&str>::try_from(v).ok())
            .unwrap_or("Bluetooth device")
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect()
    }
    fn flag(props: &Props, key: &str) -> bool {
        props
            .get(key)
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false)
    }
    fn inspect(conn: &Connection) -> Result<Snapshot, String> {
        let objects: Objects = proxy(conn, "/", "org.freedesktop.DBus.ObjectManager")?
            .call("GetManagedObjects", &())
            .map_err(error)?;
        let mut snapshot = Snapshot::default();
        for (path, interfaces) in &objects {
            if let Some(props) = interfaces.get(ADAPTER)
                && snapshot.adapters.len() < 8
            {
                snapshot.adapters.push(Adapter {
                    path: path.to_string(),
                    name: name(props),
                    powered: flag(props, "Powered"),
                    discovering: flag(props, "Discovering"),
                });
            }
        }
        snapshot.adapters.sort_by(|a, b| a.path.cmp(&b.path));
        for (path, interfaces) in &objects {
            let Some(props) = interfaces.get(DEVICE) else {
                continue;
            };
            let Some(adapter) = props
                .get("Adapter")
                .and_then(|v| <&zbus::zvariant::ObjectPath<'_>>::try_from(v).ok())
                .map(ToString::to_string)
            else {
                continue;
            };
            if snapshot.devices.len() >= 128 || !snapshot.adapters.iter().any(|a| a.path == adapter)
            {
                continue;
            }
            let battery = interfaces
                .get("org.bluez.Battery1")
                .and_then(|p| p.get("Percentage"))
                .and_then(|v| u8::try_from(v).ok())
                .filter(|v| *v <= 100);
            snapshot.devices.push(Device {
                path: path.to_string(),
                adapter,
                name: name(props),
                paired: flag(props, "Paired"),
                connected: flag(props, "Connected"),
                battery,
            });
        }
        snapshot.devices.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then_with(|| b.paired.cmp(&a.paired))
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(snapshot)
    }
    #[derive(Debug, zbus::DBusError)]
    #[zbus(prefix = "org.bluez.Error")]
    enum PairError {
        Rejected(String),
    }
    struct Agent {
        selected: String,
    }
    impl Agent {
        fn allow(&self, device: &OwnedObjectPath) -> Result<(), PairError> {
            if device.as_str() == self.selected {
                Ok(())
            } else {
                Err(PairError::Rejected(
                    "Only the selected device is authorised".into(),
                ))
            }
        }
        fn reject<T>() -> Result<T, PairError> {
            Err(PairError::Rejected(
                "PIN/passkey pairing is not supported by this agent".into(),
            ))
        }
    }
    #[zbus::interface(name = "org.bluez.Agent1")]
    impl Agent {
        fn release(&self) {}
        fn cancel(&self) {}
        fn request_pin_code(&self, _device: OwnedObjectPath) -> Result<String, PairError> {
            Self::reject()
        }
        fn display_pin_code(
            &self,
            _device: OwnedObjectPath,
            _pincode: String,
        ) -> Result<(), PairError> {
            Self::reject()
        }
        fn request_passkey(&self, _device: OwnedObjectPath) -> Result<u32, PairError> {
            Self::reject()
        }
        fn display_passkey(
            &self,
            _device: OwnedObjectPath,
            _passkey: u32,
            _entered: u16,
        ) -> Result<(), PairError> {
            Self::reject()
        }
        fn request_confirmation(
            &self,
            _device: OwnedObjectPath,
            _passkey: u32,
        ) -> Result<(), PairError> {
            Self::reject()
        }
        fn request_authorization(&self, device: OwnedObjectPath) -> Result<(), PairError> {
            self.allow(&device)
        }
        fn authorize_service(
            &self,
            device: OwnedObjectPath,
            _uuid: String,
        ) -> Result<(), PairError> {
            self.allow(&device)
        }
    }
    pub fn run(action: Action, allowed: impl Fn() -> bool) -> Result<Snapshot, String> {
        let conn = zbus::blocking::connection::Builder::system()
            .map_err(error)?
            .method_timeout(Duration::from_secs(25))
            .build()
            .map_err(error)?;
        let before = inspect(&conn)?;
        if !allowed() {
            return Err("Bluetooth request cancelled because gaming started.".into());
        }
        let kind = action_kind(&action);
        match action {
            Action::Refresh => {}
            Action::Discover => {
                let adapter = before.adapters.iter().find(|a| a.powered).ok_or(
                    "No powered Bluetooth adapter. Enable Bluetooth in system settings first.",
                )?;
                let adapter = proxy(&conn, &adapter.path, ADAPTER)?;
                adapter
                    .call::<_, _, ()>("StartDiscovery", &())
                    .map_err(error)?;
                let started = Instant::now();
                while allowed() && started.elapsed() < Duration::from_secs(15) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                // Release only this connection's lease, including interruption; never stop another client's session.
                adapter
                    .call::<_, _, ()>("StopDiscovery", &())
                    .map_err(error)?;
            }
            Action::Connect(path)
            | Action::Disconnect(path)
            | Action::Pair(path)
            | Action::Forget(path) => {
                let device = selected(&before, &path)?;
                let remote = proxy(&conn, &path, DEVICE)?;
                match kind {
                    0 => remote.call::<_, _, ()>("Connect", &()).map_err(error)?,
                    1 => remote.call::<_, _, ()>("Disconnect", &()).map_err(error)?,
                    2 => {
                        conn.object_server()
                            .at(
                                AGENT,
                                Agent {
                                    selected: path.clone(),
                                },
                            )
                            .map_err(error)?;
                        let manager = proxy(&conn, "/org/bluez", "org.bluez.AgentManager1")?;
                        let agent = zbus::zvariant::ObjectPath::try_from(AGENT).map_err(error)?;
                        manager
                            .call::<_, _, ()>("RegisterAgent", &(agent.clone(), "NoInputNoOutput"))
                            .map_err(error)?;
                        let result = remote.call::<_, _, ()>("Pair", &());
                        if result.is_err() {
                            let _ = remote.call::<_, _, ()>("CancelPairing", &());
                        }
                        let _ = manager.call::<_, _, ()>("UnregisterAgent", &(agent,));
                        result.map_err(error)?;
                        // No implicit trust or automatic connection after pairing.
                    }
                    _ => {
                        let path =
                            zbus::zvariant::ObjectPath::try_from(path.as_str()).map_err(error)?;
                        proxy(&conn, &device.adapter, ADAPTER)?
                            .call::<_, _, ()>("RemoveDevice", &(path,))
                            .map_err(error)?;
                    }
                }
            }
        }
        inspect(&conn)
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn pairing_agent_accepts_only_the_selected_device_and_rejects_confirmation() {
            let device = OwnedObjectPath::try_from("/org/bluez/hci0/dev_A").unwrap();
            let agent = Agent {
                selected: device.to_string(),
            };
            assert!(agent.request_authorization(device.clone()).is_ok());
            assert!(
                agent
                    .request_authorization(
                        OwnedObjectPath::try_from("/org/bluez/hci0/dev_B").unwrap()
                    )
                    .is_err()
            );
            assert!(agent.request_confirmation(device.clone(), 123456).is_err());
            assert!(agent.request_pin_code(device.clone()).is_err());
            assert!(agent.request_passkey(device).is_err());
        }
    }
    fn action_kind(action: &Action) -> u8 {
        match action {
            Action::Connect(_) => 0,
            Action::Disconnect(_) => 1,
            Action::Pair(_) => 2,
            _ => 3,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands_require_a_fresh_known_device_and_powered_adapter() {
        let mut snapshot = Snapshot {
            adapters: vec![Adapter {
                path: "/org/bluez/hci0".into(),
                name: "Adapter".into(),
                powered: true,
                discovering: false,
            }],
            devices: vec![Device {
                path: "/org/bluez/hci0/dev_A".into(),
                adapter: "/org/bluez/hci0".into(),
                name: "Controller".into(),
                paired: true,
                connected: false,
                battery: Some(50),
            }],
        };
        assert!(selected(&snapshot, "/org/bluez/hci0/dev_A").is_ok());
        assert!(selected(&snapshot, "/org/bluez/hci1/dev_A").is_err());
        assert!(selected(&snapshot, "/org/bluez/hci0/dev_A/other").is_err());
        snapshot.adapters[0].powered = false;
        assert!(selected(&snapshot, "/org/bluez/hci0/dev_A").is_err());
    }
    #[test]
    fn active_gaming_rejects_requests_before_connecting_to_the_system_bus() {
        assert!(
            run(Action::Discover, || false)
                .unwrap_err()
                .contains("current game")
        );
    }
}
