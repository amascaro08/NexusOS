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
    Power { adapter: String, powered: bool },
    Connect(String),
    Disconnect(String),
    Pair(String),
    Forget(String),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveryEnd {
    Completed,
    Cancelled,
    GamingStarted,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveryPhase {
    Searching,
    Stopping,
}
#[derive(Debug)]
pub struct Report {
    pub snapshot: Snapshot,
    pub discovery_end: Option<DiscoveryEnd>,
}
pub fn run(action: Action, allowed: impl Fn() -> bool) -> Result<Snapshot, String> {
    run_cancellable(action, allowed, || false, |_| {}).map(|report| report.snapshot)
}
/// Cancellation applies to discovery, not an already submitted device mutation.
pub fn run_cancellable(
    action: Action,
    allowed: impl Fn() -> bool,
    cancelled: impl Fn() -> bool,
    progress: impl Fn(DiscoveryPhase),
) -> Result<Report, String> {
    if cancelled() {
        return Err("Bluetooth discovery cancelled before it started.".into());
    }
    if !allowed() {
        return Err("Finish the current game before changing Bluetooth devices.".into());
    }
    #[cfg(target_os = "linux")]
    {
        imp::run(action, allowed, cancelled, progress)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (action, progress);
        Err("Bluetooth controls require Linux with BlueZ and system D-Bus access.".into())
    }
}
#[cfg(any(target_os = "linux", test))]
fn power_change(snapshot: &Snapshot, path: &str, powered: bool) -> Result<bool, String> {
    snapshot
        .adapters
        .iter()
        .find(|adapter| adapter.path == path)
        .map(|adapter| adapter.powered != powered)
        .ok_or_else(|| "Bluetooth adapter changed. Refresh devices before changing power.".into())
}
/// One successful Start owns exactly one Stop, including cancellation and gaming.
#[cfg(any(target_os = "linux", test))]
fn discover(
    start: impl FnOnce() -> Result<(), String>,
    stop: impl FnOnce() -> Result<(), String>,
    allowed: impl Fn() -> bool,
    cancelled: impl Fn() -> bool,
    elapsed: impl Fn() -> std::time::Duration,
    mut wait: impl FnMut(),
    progress: impl Fn(DiscoveryPhase),
) -> Result<DiscoveryEnd, String> {
    start()?;
    progress(DiscoveryPhase::Searching);
    let end = loop {
        if cancelled() {
            break DiscoveryEnd::Cancelled;
        }
        if !allowed() {
            break DiscoveryEnd::GamingStarted;
        }
        if elapsed() >= std::time::Duration::from_secs(15) {
            break DiscoveryEnd::Completed;
        }
        wait();
    };
    progress(DiscoveryPhase::Stopping);
    stop()?;
    Ok(end)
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
    pub fn run(
        action: Action,
        allowed: impl Fn() -> bool,
        cancelled: impl Fn() -> bool,
        progress: impl Fn(DiscoveryPhase),
    ) -> Result<Report, String> {
        let conn = zbus::blocking::connection::Builder::system()
            .map_err(error)?
            .method_timeout(Duration::from_secs(25))
            .build()
            .map_err(error)?;
        let before = inspect(&conn)?;
        if cancelled() {
            return Err("Bluetooth discovery cancelled before it started.".into());
        }
        if !allowed() {
            return Err("Bluetooth request cancelled because gaming started.".into());
        }
        let mut discovery_end = None;
        let kind = action_kind(&action);
        match action {
            Action::Refresh => {}
            Action::Discover => {
                let adapter = before.adapters.iter().find(|a| a.powered).ok_or(
                    "No powered Bluetooth adapter. Enable Bluetooth in system settings first.",
                )?;
                let adapter = proxy(&conn, &adapter.path, ADAPTER)?;
                let began = Instant::now();
                discovery_end = Some(discover(
                    || {
                        adapter
                            .call::<_, _, ()>("StartDiscovery", &())
                            .map_err(error)
                    },
                    || {
                        adapter.call::<_, _, ()>("StopDiscovery", &()).map_err(|_| "Could not confirm the end of discovery. Refresh Bluetooth status; other system scanners may remain active.".into())
                    },
                    allowed,
                    cancelled,
                    || began.elapsed(),
                    || std::thread::sleep(Duration::from_millis(100)),
                    progress,
                )?);
            }
            Action::Power { adapter, powered } => {
                if power_change(&before, &adapter, powered)? {
                    proxy(&conn, &adapter, ADAPTER)?.set_property("Powered", powered)
                        .map_err(|_| "Bluetooth power could not be changed. Check the hardware radio switch and session permissions; refresh the reported state.".to_owned())?;
                }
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
        Ok(Report {
            snapshot: inspect(&conn)?,
            discovery_end,
        })
    }
    fn action_kind(action: &Action) -> u8 {
        match action {
            Action::Connect(_) => 0,
            Action::Disconnect(_) => 1,
            Action::Pair(_) => 2,
            _ => 3,
        }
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
    fn adapter_power_requires_a_current_exact_adapter_and_skips_redundant_writes() {
        let mut snapshot = Snapshot {
            adapters: vec![Adapter {
                path: "/org/bluez/hci0".into(),
                name: "Adapter".into(),
                powered: false,
                discovering: false,
            }],
            ..Default::default()
        };
        assert_eq!(power_change(&snapshot, "/org/bluez/hci0", true), Ok(true));
        assert_eq!(power_change(&snapshot, "/org/bluez/hci0", false), Ok(false));
        assert!(power_change(&snapshot, "/org/bluez/hci0/other", true).is_err());
        snapshot.adapters.clear();
        assert!(power_change(&snapshot, "/org/bluez/hci0", true).is_err());
    }
    #[test]
    fn discovery_deadline_cancel_and_gaming_release_exactly_the_owned_lease() {
        use std::{cell::Cell, time::Duration};
        for expected in [
            DiscoveryEnd::Completed,
            DiscoveryEnd::Cancelled,
            DiscoveryEnd::GamingStarted,
        ] {
            let ticks = Cell::new(0u64);
            let starts = Cell::new(0);
            let stops = Cell::new(0);
            let announced = Cell::new(false);
            let end = discover(
                || {
                    starts.set(starts.get() + 1);
                    Ok(())
                },
                || {
                    stops.set(stops.get() + 1);
                    Ok(())
                },
                || expected != DiscoveryEnd::GamingStarted || ticks.get() < 2,
                || expected == DiscoveryEnd::Cancelled && ticks.get() >= 2,
                || Duration::from_millis(ticks.get() * 100),
                || ticks.set(ticks.get() + 1),
                |phase| {
                    if phase == DiscoveryPhase::Searching {
                        announced.set(true);
                    }
                },
            )
            .unwrap();
            assert_eq!(end, expected);
            assert_eq!((starts.get(), stops.get(), announced.get()), (1, 1, true));
            assert_eq!(
                ticks.get(),
                if expected == DiscoveryEnd::Completed {
                    150
                } else {
                    2
                }
            );
        }
    }
    #[test]
    fn failed_start_owns_no_stop_and_failed_stop_is_not_reported_as_success() {
        use std::{cell::Cell, time::Duration};
        let stops = Cell::new(0);
        let announce = Cell::new(false);
        let result = discover(
            || Err("start failed".into()),
            || {
                stops.set(1);
                Ok(())
            },
            || true,
            || false,
            || Duration::ZERO,
            || panic!("must not wait"),
            |phase| {
                if phase == DiscoveryPhase::Searching {
                    announce.set(true);
                }
            },
        );
        assert_eq!(result.unwrap_err(), "start failed");
        assert_eq!((stops.get(), announce.get()), (0, false));
        let result = discover(
            || Ok(()),
            || Err("stop not confirmed".into()),
            || true,
            || true,
            || Duration::ZERO,
            || panic!("must not wait"),
            |_| {},
        );
        assert_eq!(result.unwrap_err(), "stop not confirmed");
    }
    #[test]
    fn cancellation_before_start_never_connects_to_the_system_bus() {
        let result = run_cancellable(
            Action::Discover,
            || panic!("already cancelled"),
            || true,
            |_| panic!("must not start"),
        );
        assert!(result.unwrap_err().contains("cancelled before"));
        assert!(
            run(
                Action::Power {
                    adapter: "/org/bluez/hci0".into(),
                    powered: false
                },
                || false
            )
            .unwrap_err()
            .contains("current game")
        );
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
