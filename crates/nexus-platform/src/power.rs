//! Battery state from `/sys/class/power_supply` (read only).

use serde::Serialize;

use crate::SysRoot;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ChargeState {
    Charging,
    Discharging,
    Full,
    NotCharging,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BatteryStatus {
    /// 0–100.
    pub percent: u8,
    pub state: ChargeState,
    /// Instantaneous draw in watts, when the battery reports it.
    pub power_watts: Option<f32>,
    /// AC adapter online (from a `Mains`/`USB` supply), when known.
    pub ac_online: Option<bool>,
}

impl BatteryStatus {
    pub fn charging(&self) -> bool {
        matches!(self.state, ChargeState::Charging | ChargeState::Full)
            || self.ac_online == Some(true)
    }
}

fn parse_state(s: &str) -> ChargeState {
    match s {
        "Charging" => ChargeState::Charging,
        "Discharging" => ChargeState::Discharging,
        "Full" => ChargeState::Full,
        "Not charging" => ChargeState::NotCharging,
        _ => ChargeState::Unknown,
    }
}

/// Reads the first system battery. `None` on a device without one (desktop PC).
pub fn read_battery(root: &SysRoot) -> Option<BatteryStatus> {
    let supplies = root.list("/sys/class/power_supply");
    let battery = supplies.iter().find(|p| {
        root.read_trimmed(p.join("type")).as_deref() == Some("Battery")
            // Exclude controller/peripheral batteries (scope=Device).
            && root.read_trimmed(p.join("scope")).as_deref() != Some("Device")
    })?;
    let percent = root
        .read_u64(battery.join("capacity"))
        .map(|c| c.min(100) as u8)?;
    let state = root
        .read_trimmed(battery.join("status"))
        .map(|s| parse_state(&s))
        .unwrap_or(ChargeState::Unknown);
    let power_watts = root
        .read_u64(battery.join("power_now"))
        .map(|uw| uw as f32 / 1_000_000.0)
        .or_else(|| {
            let ua = root.read_u64(battery.join("current_now"))? as f32;
            let uv = root.read_u64(battery.join("voltage_now"))? as f32;
            Some(ua * uv / 1e12)
        })
        .filter(|w| *w > 0.0);
    let ac_online = supplies
        .iter()
        .filter(|p| {
            matches!(
                root.read_trimmed(p.join("type")).as_deref(),
                Some("Mains") | Some("USB")
            )
        })
        .filter_map(|p| root.read_u64(p.join("online")))
        .map(|v| v == 1)
        .reduce(|a, b| a || b);
    Some(BatteryStatus {
        percent,
        state,
        power_watts,
        ac_online,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write;

    #[test]
    fn reads_ally_style_battery() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "sys/class/power_supply/BAT0/type", "Battery\n");
        write(r, "sys/class/power_supply/BAT0/capacity", "76\n");
        write(r, "sys/class/power_supply/BAT0/status", "Discharging\n");
        write(r, "sys/class/power_supply/BAT0/power_now", "12500000\n");
        write(r, "sys/class/power_supply/ACAD/type", "Mains\n");
        write(r, "sys/class/power_supply/ACAD/online", "0\n");
        // A controller battery must be ignored.
        write(r, "sys/class/power_supply/AAA_hid/type", "Battery\n");
        write(r, "sys/class/power_supply/AAA_hid/scope", "Device\n");
        write(r, "sys/class/power_supply/AAA_hid/capacity", "5\n");
        let b = read_battery(&SysRoot::new(r)).unwrap();
        assert_eq!(b.percent, 76);
        assert_eq!(b.state, ChargeState::Discharging);
        assert_eq!(b.power_watts, Some(12.5));
        assert_eq!(b.ac_online, Some(false));
        assert!(!b.charging());
    }

    #[test]
    fn computes_power_from_current_and_voltage() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "sys/class/power_supply/BAT1/type", "Battery");
        write(r, "sys/class/power_supply/BAT1/capacity", "150");
        write(r, "sys/class/power_supply/BAT1/status", "Charging");
        write(r, "sys/class/power_supply/BAT1/current_now", "1000000");
        write(r, "sys/class/power_supply/BAT1/voltage_now", "15000000");
        let b = read_battery(&SysRoot::new(r)).unwrap();
        assert_eq!(b.percent, 100);
        assert_eq!(b.power_watts, Some(15.0));
        assert!(b.charging());
    }

    #[test]
    fn no_battery_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_battery(&SysRoot::new(dir.path())).is_none());
    }
}
