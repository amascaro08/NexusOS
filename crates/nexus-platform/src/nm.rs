//! Wi-Fi networks through NetworkManager (system D-Bus, `org.freedesktop.NetworkManager`).
//!
//! Bazzite manages networks with NetworkManager; its polkit policy lets the user of the
//! active local session scan, connect and save networks without a password, in Desktop
//! and Gaming Mode alike. Passwords go to NetworkManager over D-Bus only: never on a
//! command line, never into NexusOS's settings or log.

/// How a network is secured, from the access point's flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Open,
    /// WPA/WPA2 personal (`wpa-psk`).
    Psk,
    /// WPA3 personal only (`sae`).
    Sae,
    /// Enhanced open (`owe`).
    Owe,
    /// WPA enterprise (802.1X): needs a username/certificate setup NexusOS doesn't offer.
    Enterprise,
    /// WEP: obsolete; not offered.
    Wep,
}

/// NetworkManager's ActiveConnection state belongs to the requested activation,
/// unlike Device.State, which also describes the departing connection.
#[cfg(any(target_os = "linux", test))]
fn activation_result(
    state: u32,
    owns_device: bool,
    expected_ssid: bool,
) -> Option<Result<(), String>> {
    match state {
        2 if owns_device && expected_ssid => Some(Ok(())),
        3 | 4 => Some(Err(
            "Couldn't connect to the selected network. Try again or check its saved password."
                .into(),
        )),
        _ => None,
    }
}

#[cfg(any(target_os = "linux", test))]
fn compatible_saved_connection(
    known: &[(String, String)],
    available: &[String],
    ssid: &str,
) -> Result<Option<String>, String> {
    let matching: Vec<_> = known.iter().filter(|(s, _)| s == ssid).collect();
    if let Some((_, path)) = matching.iter().find(|(_, path)| available.contains(path)) {
        return Ok(Some(path.clone()));
    }
    if !matching.is_empty() {
        return Err("The saved profile for this network doesn't match this Wi-Fi adapter. Forget this network and reconnect, or repair its profile in Desktop Mode.".into());
    }
    Ok(None)
}

impl Security {
    pub fn needs_password(self) -> bool {
        matches!(self, Security::Psk | Security::Sae)
    }
    pub fn supported(self) -> bool {
        !matches!(self, Security::Enterprise | Security::Wep)
    }
    pub fn label(self) -> &'static str {
        match self {
            Security::Open | Security::Owe => "Open",
            Security::Psk => "WPA2",
            Security::Sae => "WPA3",
            Security::Enterprise => "Enterprise",
            Security::Wep => "WEP",
        }
    }
}

const PRIVACY: u32 = 0x1;
const KEY_PSK: u32 = 0x100;
const KEY_8021X: u32 = 0x200;
const KEY_SAE: u32 = 0x400;
const KEY_OWE: u32 = 0x800;

/// `Flags`, `WpaFlags`, `RsnFlags` of an access point → its security.
pub fn security_from_flags(flags: u32, wpa: u32, rsn: u32) -> Security {
    let keys = wpa | rsn;
    if keys & KEY_8021X != 0 {
        Security::Enterprise
    } else if keys & KEY_PSK != 0 {
        Security::Psk
    } else if keys & KEY_SAE != 0 {
        Security::Sae
    } else if keys & KEY_OWE != 0 {
        Security::Owe
    } else if flags & PRIVACY != 0 {
        Security::Wep
    } else {
        Security::Open
    }
}

/// One network: the associated access point when connected, otherwise the strongest.
#[derive(Debug, Clone, PartialEq)]
pub struct WifiNetwork {
    pub ssid: String,
    /// 0–100.
    pub strength: u8,
    pub security: Security,
    /// MHz of the associated access point, or strongest visible one when disconnected.
    pub frequency: u32,
    /// The device is connected to it.
    pub active: bool,
    /// NetworkManager has a saved connection for it.
    pub known: bool,
}

impl WifiNetwork {
    pub fn band(&self) -> &'static str {
        match self.frequency {
            0 => "",
            f if f >= 5925 => "6 GHz",
            f if f >= 4900 => "5 GHz",
            _ => "2.4 GHz",
        }
    }
}

/// Current association and IPv4 configuration. Local memory only: identifiers are not
/// persisted or included in diagnostic summaries. None means a property was unavailable.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WifiLink {
    pub interface: String,
    pub bssid: String,
    pub strength: Option<u8>,
    pub frequency: Option<u32>,
    pub ipv4: Vec<String>,
    pub gateway: Option<String>,
    /// A saved BSSID lock prevents normal roaming; never silently change that setting.
    pub bssid_locked: Option<bool>,
}

impl WifiLink {
    /// No SSID, BSSID, address or gateway is emitted into exported diagnostics.
    pub fn diagnostic_summary(&self) -> String {
        format!(
            "signal: {}; frequency: {}; IPv4 addresses: {}; gateway present: {}; BSSID lock: {}",
            self.strength.map_or("unknown".into(), |v| format!("{v}%")),
            self.frequency
                .map_or("unknown".into(), |v| format!("{v} MHz")),
            self.ipv4.len(),
            self.gateway.is_some(),
            match self.bssid_locked {
                Some(true) => "on",
                Some(false) => "off",
                None => "unknown",
            }
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WifiList {
    /// Wi-Fi radio switched on (`WirelessEnabled`).
    pub enabled: bool,
    /// A Wi-Fi device exists.
    pub has_device: bool,
    /// Strongest first; the connected one on top.
    pub networks: Vec<WifiNetwork>,
}

/// Merges access points `(ssid, strength, security, frequency, is_active)` into networks.
pub fn merge_access_points(
    aps: impl IntoIterator<Item = (String, u8, Security, u32, bool)>,
    known: &[String],
) -> Vec<WifiNetwork> {
    let mut out: Vec<WifiNetwork> = Vec::new();
    for (ssid, strength, security, frequency, active) in aps {
        if ssid.is_empty() {
            continue; // hidden network
        }
        match out.iter_mut().find(|n| n.ssid == ssid) {
            Some(n) => {
                // The strongest sibling must not impersonate the AP actually in use.
                if active || (!n.active && strength > n.strength) {
                    n.strength = strength;
                    n.frequency = frequency;
                    n.security = security;
                }
                n.active |= active;
            }
            None => out.push(WifiNetwork {
                known: known.contains(&ssid),
                ssid,
                strength,
                security,
                frequency,
                active,
            }),
        }
    }
    out.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then(b.known.cmp(&a.known))
            .then(b.strength.cmp(&a.strength))
    });
    out
}

#[cfg(target_os = "linux")]
mod imp {
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    use super::*;

    const SERVICE: &str = "org.freedesktop.NetworkManager";
    const ROOT: &str = "/org/freedesktop/NetworkManager";
    const SETTINGS: &str = "/org/freedesktop/NetworkManager/Settings";
    const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
    const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
    const AP: &str = "org.freedesktop.NetworkManager.AccessPoint";
    const CONNECTION: &str = "org.freedesktop.NetworkManager.Settings.Connection";

    const DEVICE_TYPE_WIFI: u32 = 2;
    const STATE_ACTIVATED: u32 = 100;
    const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";

    type Settings = HashMap<String, HashMap<String, OwnedValue>>;

    fn e(err: impl std::fmt::Display) -> String {
        let text = err.to_string();
        if text.contains("NotAuthorized") || text.contains("not authorized") {
            "NetworkManager refused: this account isn't allowed to change networks".into()
        } else {
            text
        }
    }

    fn proxy<'a>(
        conn: &'a Connection,
        path: &str,
        iface: &'static str,
    ) -> Result<Proxy<'a>, String> {
        zbus::blocking::proxy::Builder::<Proxy<'a>>::new(conn)
            .destination(SERVICE)
            .and_then(|b| b.path(path.to_owned()))
            .and_then(|b| b.interface(iface))
            .map(|b| b.cache_properties(zbus::proxy::CacheProperties::No))
            .and_then(|b| b.build())
            .map_err(e)
    }

    pub struct Nm {
        conn: Connection,
    }

    impl Nm {
        pub fn connect() -> Result<Self, String> {
            Ok(Self {
                conn: Connection::system().map_err(e)?,
            })
        }

        fn root(&self) -> Result<Proxy<'_>, String> {
            proxy(&self.conn, ROOT, SERVICE)
        }

        /// The first Wi-Fi device.
        fn device(&self) -> Result<Option<String>, String> {
            let devices: Vec<OwnedObjectPath> = self.root()?.call("GetDevices", &()).map_err(e)?;
            for d in devices {
                let ty: u32 = proxy(&self.conn, d.as_str(), DEVICE)?
                    .get_property("DeviceType")
                    .unwrap_or(0);
                if ty == DEVICE_TYPE_WIFI {
                    return Ok(Some(d.to_string()));
                }
            }
            Ok(None)
        }

        fn ssid_of_settings(settings: &Settings) -> Option<String> {
            let wifi = settings.get("802-11-wireless")?;
            let bytes: Vec<u8> = wifi.get("ssid")?.try_clone().ok()?.try_into().ok()?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }

        /// Saved Wi-Fi connections: `(ssid, connection path)`.
        fn known(&self) -> Result<Vec<(String, String)>, String> {
            let paths: Vec<OwnedObjectPath> = proxy(
                &self.conn,
                SETTINGS,
                "org.freedesktop.NetworkManager.Settings",
            )?
            .call("ListConnections", &())
            .map_err(e)?;
            let mut out = Vec::new();
            for p in paths {
                let Ok(c) = proxy(&self.conn, p.as_str(), CONNECTION) else {
                    continue;
                };
                let Ok(settings) = c.call::<_, _, Settings>("GetSettings", &()) else {
                    continue;
                };
                if let Some(ssid) = Self::ssid_of_settings(&settings) {
                    out.push((ssid, p.to_string()));
                }
            }
            Ok(out)
        }

        fn ap_info(&self, path: &str) -> Option<(String, u8, Security, u32)> {
            let p = proxy(&self.conn, path, AP).ok()?;
            let ssid: Vec<u8> = p.get_property("Ssid").ok()?;
            let strength: u8 = p.get_property("Strength").unwrap_or(0);
            let flags: u32 = p.get_property("Flags").unwrap_or(0);
            let wpa: u32 = p.get_property("WpaFlags").unwrap_or(0);
            let rsn: u32 = p.get_property("RsnFlags").unwrap_or(0);
            let freq: u32 = p.get_property("Frequency").unwrap_or(0);
            Some((
                String::from_utf8_lossy(&ssid).into_owned(),
                strength,
                security_from_flags(flags, wpa, rsn),
                freq,
            ))
        }

        /// Asks for a fresh scan (NetworkManager rate-limits these; a refusal is fine).
        pub fn request_scan(&self) -> Result<(), String> {
            let Some(dev) = self.device()? else {
                return Ok(());
            };
            let options: HashMap<&str, Value<'_>> = HashMap::new();
            let _ = proxy(&self.conn, &dev, WIRELESS)?.call_method("RequestScan", &(options,));
            Ok(())
        }

        pub fn list(&self) -> Result<WifiList, String> {
            let enabled: bool = self
                .root()?
                .get_property("WirelessEnabled")
                .unwrap_or(false);
            let Some(dev) = self.device()? else {
                return Ok(WifiList {
                    enabled,
                    has_device: false,
                    networks: Vec::new(),
                });
            };
            let wireless = proxy(&self.conn, &dev, WIRELESS)?;
            let active: OwnedObjectPath = wireless
                .get_property("ActiveAccessPoint")
                .unwrap_or_else(|_| OwnedObjectPath::try_from("/").expect("valid path"));
            let aps: Vec<OwnedObjectPath> = wireless.call("GetAllAccessPoints", &()).map_err(e)?;
            let known: Vec<String> = self.known()?.into_iter().map(|(s, _)| s).collect();
            let infos = aps.iter().filter_map(|ap| {
                self.ap_info(ap.as_str())
                    .map(|(s, st, sec, f)| (s, st, sec, f, ap.as_str() == active.as_str()))
            });
            Ok(WifiList {
                enabled,
                has_device: true,
                networks: merge_access_points(infos.collect::<Vec<_>>(), &known),
            })
        }

        /// Read association details without requesting a scan or changing the network.
        pub fn link(&self) -> Result<Option<WifiLink>, String> {
            let Some(dev) = self.device()? else {
                return Ok(None);
            };
            let device = proxy(&self.conn, &dev, DEVICE)?;
            if device.get_property::<u32>("State").map_err(e)? != STATE_ACTIVATED {
                return Ok(None);
            }
            let wireless = proxy(&self.conn, &dev, WIRELESS)?;
            let active: OwnedObjectPath = wireless.get_property("ActiveAccessPoint").map_err(e)?;
            if active.as_str() == "/" {
                return Ok(None);
            }
            let ap = proxy(&self.conn, active.as_str(), AP)?;
            let mut link = WifiLink {
                interface: device.get_property("Interface").unwrap_or_default(),
                bssid: ap.get_property("HwAddress").unwrap_or_default(),
                strength: ap.get_property("Strength").ok(),
                frequency: ap.get_property("Frequency").ok(),
                ..Default::default()
            };
            if let Ok(path) = device.get_property::<OwnedObjectPath>("Ip4Config")
                && path.as_str() != "/"
                && let Ok(ip) = proxy(
                    &self.conn,
                    path.as_str(),
                    "org.freedesktop.NetworkManager.IP4Config",
                )
            {
                if let Ok(data) = ip.get_property::<Vec<HashMap<String, OwnedValue>>>("AddressData")
                {
                    for entry in data {
                        let address = entry.get("address").and_then(|v| <&str>::try_from(v).ok());
                        let prefix = entry.get("prefix").and_then(|v| u32::try_from(v).ok());
                        if let (Some(address), Some(prefix)) = (address, prefix)
                            && address.parse::<std::net::Ipv4Addr>().is_ok()
                            && prefix <= 32
                        {
                            link.ipv4.push(format!("{address}/{prefix}"));
                        }
                    }
                    link.ipv4.sort();
                    link.ipv4.dedup();
                }
                link.gateway = ip
                    .get_property::<String>("Gateway")
                    .ok()
                    .filter(|s| !s.is_empty());
            }
            if let Ok(path) = device.get_property::<OwnedObjectPath>("ActiveConnection")
                && path.as_str() != "/"
                && let Ok(active) = proxy(
                    &self.conn,
                    path.as_str(),
                    "org.freedesktop.NetworkManager.Connection.Active",
                )
                && let Ok(saved) = active.get_property::<OwnedObjectPath>("Connection")
                && let Ok(connection) = proxy(&self.conn, saved.as_str(), CONNECTION)
                && let Ok(settings) = connection.call::<_, _, Settings>("GetSettings", &())
                && let Some(wifi) = settings.get("802-11-wireless")
            {
                link.bssid_locked = match wifi.get("bssid") {
                    None => Some(false),
                    Some(v) => v
                        .try_clone()
                        .ok()
                        .and_then(|v| Vec::<u8>::try_from(v).ok())
                        .map(|bytes| !bytes.is_empty()),
                };
            }
            Ok(Some(link))
        }

        pub fn set_enabled(&self, on: bool) -> Result<(), String> {
            self.root()?.set_property("WirelessEnabled", on).map_err(e)
        }

        pub fn disconnect(&self) -> Result<(), String> {
            let Some(dev) = self.device()? else {
                return Ok(());
            };
            proxy(&self.conn, &dev, DEVICE)?
                .call_method("Disconnect", &())
                .map(|_| ())
                .map_err(e)
        }

        pub fn forget(&self, ssid: &str) -> Result<(), String> {
            for (s, path) in self.known()? {
                if s == ssid {
                    proxy(&self.conn, &path, CONNECTION)?
                        .call_method("Delete", &())
                        .map_err(e)?;
                }
            }
            Ok(())
        }

        /// The strongest access point named `ssid`.
        fn find_ap(&self, dev: &str, ssid: &str) -> Result<Option<(String, Security)>, String> {
            let aps: Vec<OwnedObjectPath> = proxy(&self.conn, dev, WIRELESS)?
                .call("GetAllAccessPoints", &())
                .map_err(e)?;
            let mut best: Option<(String, Security, u8)> = None;
            for ap in aps {
                if let Some((s, strength, sec, _)) = self.ap_info(ap.as_str())
                    && s == ssid
                    && best.as_ref().is_none_or(|b| strength > b.2)
                {
                    best = Some((ap.to_string(), sec, strength));
                }
            }
            Ok(best.map(|(p, s, _)| (p, s)))
        }

        /// Connects to `ssid`: its saved connection if there is one (and no new password
        /// was given), else a new saved connection with `password`. Waits up to 40 s for
        /// the result.
        pub fn connect_to(&self, ssid: &str, password: Option<&str>) -> Result<(), String> {
            let dev = self.device()?.ok_or("No Wi-Fi adapter found")?;
            let (ap, security) = self
                .find_ap(&dev, ssid)?
                .ok_or("That network is out of range")?;
            if !security.supported() {
                return Err(format!(
                    "{} networks can't be set up here; add it once in Desktop Mode",
                    security.label()
                ));
            }
            let root = self.root()?;
            let known = self.known()?;
            let available: Vec<OwnedObjectPath> = proxy(&self.conn, &dev, DEVICE)?
                .get_property("AvailableConnections")
                .map_err(e)?;
            let available: Vec<String> = available.iter().map(ToString::to_string).collect();
            let saved = match compatible_saved_connection(&known, &available, ssid) {
                Ok(saved) => saved,
                // A newly supplied password can create a profile for this adapter
                // without changing profiles tied to another adapter.
                Err(_) if password.is_some() => None,
                Err(error) => return Err(error),
            };
            let active: OwnedObjectPath = match (&saved, password) {
                (Some(path), None) => {
                    let conn = OwnedObjectPath::try_from(path.as_str()).map_err(e)?;
                    let dev_path = OwnedObjectPath::try_from(dev.as_str()).map_err(e)?;
                    let ap_path = OwnedObjectPath::try_from(ap.as_str()).map_err(e)?;
                    root.call("ActivateConnection", &(conn, dev_path, ap_path))
                        .map_err(e)?
                }
                _ => {
                    if security.needs_password() && password.unwrap_or_default().len() < 8 {
                        return Err("Wi-Fi passwords are at least 8 characters".into());
                    }
                    // Replace only the selected compatible profile, never every
                    // same-SSID profile (some may belong to another adapter).
                    if let Some(path) = &saved {
                        proxy(&self.conn, path, CONNECTION)?
                            .call_method("Delete", &())
                            .map_err(e)?;
                    }
                    let mut settings: HashMap<&str, HashMap<&str, Value<'_>>> = HashMap::new();
                    let mut conn_s: HashMap<&str, Value<'_>> = HashMap::new();
                    conn_s.insert("id", Value::from(ssid));
                    conn_s.insert("type", Value::from("802-11-wireless"));
                    settings.insert("connection", conn_s);
                    let mut wifi: HashMap<&str, Value<'_>> = HashMap::new();
                    wifi.insert("ssid", Value::from(ssid.as_bytes().to_vec()));
                    wifi.insert("mode", Value::from("infrastructure"));
                    settings.insert("802-11-wireless", wifi);
                    let key_mgmt = match security {
                        Security::Psk => Some("wpa-psk"),
                        Security::Sae => Some("sae"),
                        Security::Owe => Some("owe"),
                        _ => None,
                    };
                    if let Some(km) = key_mgmt {
                        let mut sec: HashMap<&str, Value<'_>> = HashMap::new();
                        sec.insert("key-mgmt", Value::from(km));
                        if security.needs_password() {
                            let pw = password.unwrap_or_default();
                            if pw.len() < 8 {
                                return Err("Wi-Fi passwords are at least 8 characters".into());
                            }
                            sec.insert("psk", Value::from(pw));
                        }
                        settings.insert("802-11-wireless-security", sec);
                    }
                    let dev_path = OwnedObjectPath::try_from(dev.as_str()).map_err(e)?;
                    let ap_path = OwnedObjectPath::try_from(ap.as_str()).map_err(e)?;
                    let (_path, active): (OwnedObjectPath, OwnedObjectPath) = root
                        .call("AddAndActivateConnection", &(settings, dev_path, ap_path))
                        .map_err(e)?;
                    active
                }
            };
            self.wait_connected(&dev, active.as_str(), ssid)
        }

        fn wait_connected(&self, dev: &str, active_path: &str, ssid: &str) -> Result<(), String> {
            let device = proxy(&self.conn, dev, DEVICE)?;
            let active = proxy(&self.conn, active_path, ACTIVE)?;
            let deadline = Instant::now() + Duration::from_secs(40);
            while Instant::now() < deadline {
                // Track the requested activation, not the old network's device states
                // during handover (deactivating -> disconnected is normal).
                let state: u32 = active.get_property("State").map_err(|_| {
                    "The requested Wi-Fi connection ended. Try connecting again.".to_owned()
                })?;
                let owner = device
                    .get_property::<OwnedObjectPath>("ActiveConnection")
                    .ok();
                let ap = proxy(&self.conn, dev, WIRELESS)?
                    .get_property::<OwnedObjectPath>("ActiveAccessPoint")
                    .ok();
                let current = ap.and_then(|p| self.ap_info(p.as_str()).map(|a| a.0));
                if let Some(result) = activation_result(
                    state,
                    owner.as_ref().is_some_and(|p| p.as_str() == active_path),
                    current.as_deref() == Some(ssid),
                ) {
                    return result;
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            Err("Connecting took too long. Move closer to the router and try again.".into())
        }
    }
}

#[cfg(target_os = "linux")]
pub use imp::Nm;

/// Stand-in elsewhere: NetworkManager is Linux-only.
#[cfg(not(target_os = "linux"))]
pub struct Nm;

#[cfg(not(target_os = "linux"))]
impl Nm {
    pub fn connect() -> Result<Self, String> {
        Err("Wi-Fi settings are only available on Linux".into())
    }
    pub fn request_scan(&self) -> Result<(), String> {
        Ok(())
    }
    pub fn list(&self) -> Result<WifiList, String> {
        Ok(WifiList::default())
    }
    pub fn link(&self) -> Result<Option<WifiLink>, String> {
        Ok(None)
    }
    pub fn set_enabled(&self, _: bool) -> Result<(), String> {
        Err("unsupported".into())
    }
    pub fn disconnect(&self) -> Result<(), String> {
        Err("unsupported".into())
    }
    pub fn forget(&self, _: &str) -> Result<(), String> {
        Err("unsupported".into())
    }
    pub fn connect_to(&self, _: &str, _: Option<&str>) -> Result<(), String> {
        Err("unsupported".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_ssid_selects_profile_available_on_the_current_adapter() {
        let profiles = vec![
            ("Home".into(), "/wrong-interface".into()),
            ("Home".into(), "/current-interface".into()),
            ("Hotspot".into(), "/hotspot".into()),
        ];
        let available = vec!["/current-interface".into(), "/hotspot".into()];
        assert_eq!(
            compatible_saved_connection(&profiles, &available, "Home").unwrap(),
            Some("/current-interface".into())
        );
        assert_eq!(
            compatible_saved_connection(&profiles, &[], "New").unwrap(),
            None
        );
        assert!(
            compatible_saved_connection(&profiles, &[], "Home")
                .unwrap_err()
                .contains("doesn't match")
        );
        assert!(compatible_saved_connection(&profiles, &["/hotspot".into()], "Home").is_err());
    }

    #[test]
    fn handover_tracks_requested_activation_and_confirms_association() {
        // The departing network can be active/disconnecting while the new one queues.
        assert_eq!(activation_result(1, false, false), None);
        assert_eq!(activation_result(1, true, false), None);
        assert_eq!(activation_result(2, false, true), None);
        assert_eq!(activation_result(2, true, false), None);
        assert_eq!(activation_result(2, true, true), Some(Ok(())));
        assert!(activation_result(3, false, false).unwrap().is_err());
        assert!(activation_result(4, false, false).unwrap().is_err());
    }

    #[test]
    fn security_from_ap_flags() {
        assert_eq!(security_from_flags(0, 0, 0), Security::Open);
        assert_eq!(security_from_flags(1, 0, 0x188), Security::Psk);
        assert_eq!(security_from_flags(1, 0, 0x400), Security::Sae);
        assert_eq!(
            security_from_flags(1, 0, 0x500),
            Security::Psk,
            "WPA2/3 mixed"
        );
        assert_eq!(security_from_flags(1, 0, 0x200), Security::Enterprise);
        assert_eq!(security_from_flags(1, 0, 0), Security::Wep);
        assert_eq!(security_from_flags(0, 0, 0x800), Security::Owe);
    }

    #[test]
    fn merges_by_name_strongest_first_connected_on_top() {
        let aps = vec![
            ("Home".to_owned(), 40, Security::Psk, 2412, false),
            ("Home".to_owned(), 70, Security::Psk, 5180, true),
            ("Cafe".to_owned(), 90, Security::Open, 2437, false),
            ("".to_owned(), 99, Security::Psk, 2437, false),
            ("Neighbour".to_owned(), 30, Security::Psk, 2462, false),
        ];
        let nets = merge_access_points(aps, &["Neighbour".to_owned()]);
        let names: Vec<&str> = nets.iter().map(|n| n.ssid.as_str()).collect();
        assert_eq!(names, ["Home", "Neighbour", "Cafe"]);
        assert_eq!(nets[0].strength, 70);
        assert_eq!(nets[0].band(), "5 GHz");
        assert!(nets[0].active && nets[1].known);
    }

    #[test]
    fn mesh_list_shows_actual_association_even_when_sibling_is_stronger() {
        let connected = ("Home".to_owned(), 25, Security::Psk, 2412, true);
        let sibling = ("Home".to_owned(), 90, Security::Sae, 5180, false);
        for aps in [
            vec![connected.clone(), sibling.clone()],
            vec![sibling, connected],
        ] {
            let list = merge_access_points(aps, &[]);
            assert_eq!(list.len(), 1);
            assert!(list[0].active);
            assert_eq!(list[0].strength, 25);
            assert_eq!(list[0].frequency, 2412);
            assert_eq!(list[0].security, Security::Psk);
        }
    }

    #[test]
    fn exported_link_summary_omits_network_identifiers() {
        let link = WifiLink {
            bssid: "aa:bb:cc:dd:ee:ff".into(),
            ipv4: vec!["192.168.1.25/24".into()],
            gateway: Some("192.168.1.1".into()),
            bssid_locked: Some(true),
            ..Default::default()
        };
        let summary = link.diagnostic_summary();
        assert!(!summary.contains("aa:bb") && !summary.contains("192.168"));
        assert!(summary.contains("BSSID lock: on"));
    }
}
