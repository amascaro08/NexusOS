//! Network connectivity from `/sys/class/net` and `/proc/net/wireless` (read only).

use serde::Serialize;

use crate::SysRoot;

/// Observed association changes only; no network identifiers are retained in history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum WifiEventKind {
    LinkLost,
    LinkRestored,
    AccessPointChanged,
    Ipv4Changed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WifiEvent {
    pub seconds_since_monitor_start: u64,
    pub kind: WifiEventKind,
}

/// Five-second observations can miss brief roaming interruptions. Events describe
/// observed link changes, not proof that a change caused a streaming failure.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct WifiHistory {
    pub access_point_changes: u32,
    pub ipv4_changes: u32,
    pub interruptions: u32,
    pub events: std::collections::VecDeque<WifiEvent>,
}

#[derive(Default)]
pub struct WifiObserver {
    previous: Option<crate::nm::WifiLink>,
    ever_connected: bool,
    history: WifiHistory,
}

impl WifiObserver {
    pub fn observe(&mut self, seconds: u64, link: Option<&crate::nm::WifiLink>) -> &WifiHistory {
        let mut events = Vec::with_capacity(2);
        match (&self.previous, link) {
            (Some(_), None) => {
                self.history.interruptions = self.history.interruptions.saturating_add(1);
                events.push(WifiEventKind::LinkLost);
            }
            (None, Some(_)) if self.ever_connected => events.push(WifiEventKind::LinkRestored),
            (Some(old), Some(new)) => {
                if !old.bssid.is_empty() && !new.bssid.is_empty() && old.bssid != new.bssid {
                    self.history.access_point_changes =
                        self.history.access_point_changes.saturating_add(1);
                    events.push(WifiEventKind::AccessPointChanged);
                }
                // Missing properties are unknown, not evidence of a route change.
                if !old.ipv4.is_empty()
                    && !new.ipv4.is_empty()
                    && (old.ipv4 != new.ipv4
                        || matches!((&old.gateway, &new.gateway), (Some(a), Some(b)) if a != b))
                {
                    self.history.ipv4_changes = self.history.ipv4_changes.saturating_add(1);
                    events.push(WifiEventKind::Ipv4Changed);
                }
            }
            _ => {}
        }
        for kind in events {
            if self.history.events.len() == 16 {
                self.history.events.pop_front();
            }
            self.history.events.push_back(WifiEvent {
                seconds_since_monitor_start: seconds,
                kind,
            });
        }
        self.ever_connected |= link.is_some();
        self.previous = link.cloned();
        &self.history
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NetworkStatus {
    pub interface: String,
    pub wireless: bool,
    pub connected: bool,
    /// Wi-Fi link quality 0–100, from `/proc/net/wireless`.
    pub signal_percent: Option<u8>,
}

impl NetworkStatus {
    /// 0–4 bars for the status bar icon.
    pub fn bars(&self) -> u8 {
        match self.signal_percent {
            None => {
                if self.connected {
                    4
                } else {
                    0
                }
            }
            Some(p) if p >= 75 => 4,
            Some(p) if p >= 50 => 3,
            Some(p) if p >= 25 => 2,
            Some(_) => 1,
        }
    }
}

/// `/proc/net/wireless`: `iface: status link level noise …`; link is out of 70.
fn wireless_quality(root: &SysRoot, iface: &str) -> Option<u8> {
    let text = root.read_trimmed(root.join("/proc/net/wireless"))?;
    text.lines().skip(2).find_map(|line| {
        let (name, rest) = line.split_once(':')?;
        if name.trim() != iface {
            return None;
        }
        let link: f32 = rest
            .split_whitespace()
            .nth(1)?
            .trim_end_matches('.')
            .parse()
            .ok()?;
        Some(((link / 70.0) * 100.0).clamp(0.0, 100.0) as u8)
    })
}

/// The preferred active interface: a connected Wi-Fi link first, then wired.
pub fn read_network(root: &SysRoot) -> Option<NetworkStatus> {
    let mut candidates: Vec<NetworkStatus> = root
        .list("/sys/class/net")
        .into_iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_string_lossy().into_owned();
            if name == "lo" || name.starts_with("veth") || name.starts_with("docker") {
                return None;
            }
            // Virtual devices have no `device` link.
            if !path.join("device").exists() {
                return None;
            }
            let wireless = path.join("wireless").exists() || path.join("phy80211").exists();
            let connected = root.read_trimmed(path.join("operstate")).as_deref() == Some("up");
            let signal_percent = if wireless && connected {
                wireless_quality(root, &name)
            } else {
                None
            };
            Some(NetworkStatus {
                interface: name,
                wireless,
                connected,
                signal_percent,
            })
        })
        .collect();
    candidates.sort_by_key(|n| (!n.connected, !n.wireless));
    candidates.into_iter().next()
}

/// The largest receive buffer a program may ask for (`net.core.rmem_max`), in bytes.
pub fn receive_buffer_limit(root: &SysRoot) -> Option<u64> {
    root.read_u64(root.join("/proc/sys/net/core/rmem_max"))
}

/// What a stream socket needs room for: a keyframe burst at Wi-Fi speed.
pub const STREAM_RECEIVE_BUFFER: u64 = 4 * 1024 * 1024;

/// UDP packets the kernel dropped because a socket's receive buffer was full, for IPv4
/// and IPv6 together, since boot (`RcvbufErrors` in `/proc/net/snmp` and
/// `/proc/net/snmp6`). System-wide; `None` when neither file can be read.
pub fn udp_receive_buffer_drops(root: &SysRoot) -> Option<u64> {
    let v4 = std::fs::read_to_string(root.join("/proc/net/snmp"))
        .ok()
        .and_then(|text| snmp_value(&text, "Udp:", "RcvbufErrors"));
    let v6 = std::fs::read_to_string(root.join("/proc/net/snmp6"))
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                let mut parts = line.split_whitespace();
                (parts.next() == Some("Udp6RcvbufErrors"))
                    .then(|| parts.next()?.parse::<u64>().ok())
                    .flatten()
            })
        });
    match (v4, v6) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
    }
}

/// A value from `/proc/net/snmp`, where each protocol has a header line of names and a
/// line of numbers, both starting with `prefix`.
fn snmp_value(text: &str, prefix: &str, name: &str) -> Option<u64> {
    let mut lines = text.lines().filter(|l| l.starts_with(prefix));
    let names = lines.next()?;
    let values = lines.next()?;
    let index = names.split_whitespace().position(|n| n == name)?;
    values.split_whitespace().nth(index)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_udp_receive_buffer_drops_for_both_ip_versions() {
        let dir = tempfile::tempdir().unwrap();
        let root = SysRoot::new(dir.path());
        assert_eq!(udp_receive_buffer_drops(&root), None);
        crate::testutil::write(
            dir.path(),
            "proc/net/snmp",
            "Udp: InDatagrams NoPorts InErrors OutDatagrams RcvbufErrors SndbufErrors\n\
             Udp: 900 1 40 300 37 0\n\
             UdpLite: InDatagrams NoPorts InErrors OutDatagrams RcvbufErrors SndbufErrors\n\
             UdpLite: 0 0 0 0 99 0\n",
        );
        assert_eq!(udp_receive_buffer_drops(&root), Some(37));
        crate::testutil::write(
            dir.path(),
            "proc/net/snmp6",
            "Udp6InDatagrams                 \t10\nUdp6RcvbufErrors                \t5\n",
        );
        assert_eq!(udp_receive_buffer_drops(&root), Some(42));
    }
    use crate::testutil::write;

    #[test]
    fn prefers_connected_wifi_with_quality() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "sys/class/net/lo/operstate", "unknown");
        write(r, "sys/class/net/wlan0/operstate", "up");
        write(r, "sys/class/net/wlan0/device/uevent", "");
        write(r, "sys/class/net/wlan0/wireless/x", "");
        write(r, "sys/class/net/enp1/operstate", "down");
        write(r, "sys/class/net/enp1/device/uevent", "");
        write(
            r,
            "proc/net/wireless",
            "Inter-| sta-|   Quality        |   Discarded packets\n face | tus | link level noise |  nwid  crypt\n wlan0: 0000   56.  -54.  -256        0      0\n",
        );
        let n = read_network(&SysRoot::new(r)).unwrap();
        assert_eq!(n.interface, "wlan0");
        assert!(n.wireless && n.connected);
        assert_eq!(n.signal_percent, Some(80));
        assert_eq!(n.bars(), 4);
    }

    #[test]
    fn disconnected_reports_zero_bars() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "sys/class/net/wlan0/operstate", "down");
        write(r, "sys/class/net/wlan0/device/uevent", "");
        write(r, "sys/class/net/wlan0/wireless/x", "");
        let n = read_network(&SysRoot::new(r)).unwrap();
        assert!(!n.connected);
        assert_eq!(n.bars(), 0);
    }

    #[test]
    fn roaming_history_distinguishes_association_address_and_link_changes() {
        let mut observer = WifiObserver::default();
        let mut link = crate::nm::WifiLink {
            bssid: "downstairs".into(),
            ipv4: vec!["192.168.1.10/24".into()],
            gateway: Some("192.168.1.1".into()),
            ..Default::default()
        };
        assert!(observer.observe(0, Some(&link)).events.is_empty());
        link.bssid = "upstairs".into();
        let h = observer.observe(5, Some(&link));
        assert_eq!((h.access_point_changes, h.ipv4_changes), (1, 0));
        link.ipv4 = vec!["192.168.2.10/24".into()];
        assert_eq!(observer.observe(10, Some(&link)).ipv4_changes, 1);
        assert_eq!(observer.observe(15, None).interruptions, 1);
        let h = observer.observe(20, Some(&link));
        assert_eq!(h.events.back().unwrap().kind, WifiEventKind::LinkRestored);
        for second in 21..100 {
            observer.observe(second, None);
            observer.observe(second, Some(&link));
        }
        let history = observer.observe(100, Some(&link));
        assert_eq!(history.events.len(), 16);
        let exported = serde_json::to_string(history).unwrap();
        assert!(!exported.contains("upstairs") && !exported.contains("192.168"));
    }
}
