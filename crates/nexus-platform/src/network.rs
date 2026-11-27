//! Network connectivity from `/sys/class/net` and `/proc/net/wireless` (read only).

use serde::Serialize;

use crate::SysRoot;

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

#[cfg(test)]
mod tests {
    use super::*;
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
}
