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
    /// Reported remaining energy above the reported empty threshold, in Wh.
    /// Do not derive this from percentage, charge or design capacity.
    #[serde(skip)]
    pub remaining_energy_wh: Option<f64>,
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
    // Kernel power-supply ABI: ENERGY_* uses micro-watt-hours, not charge units.
    // https://docs.kernel.org/power/power_supply_class.html
    let remaining_energy_wh = root.read_u64(battery.join("energy_now")).and_then(|now| {
        let empty = match root.read_trimmed(battery.join("energy_empty")) {
            Some(text) => text.parse::<u64>().ok()?,
            None => 0,
        };
        if let Some(text) = root.read_trimmed(battery.join("energy_full")) {
            let full = text.parse::<u64>().ok()?;
            if full == 0 || now > full {
                return None;
            }
        }
        now.checked_sub(empty)
            .map(|remaining| remaining as f64 / 1_000_000.0)
            .filter(|wh| (0.0..=10_000.0).contains(wh))
    });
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
        remaining_energy_wh,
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
    fn reads_energy_units_and_empty_threshold_without_a_percentage_or_charge_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        for (name, value) in [
            ("type", "Battery"),
            ("capacity", "50"),
            ("energy_now", "20500000"),
            ("energy_empty", "500000"),
            ("energy_full", "40000000"),
        ] {
            write(r, &format!("sys/class/power_supply/BAT0/{name}"), value);
        }
        let root = SysRoot::new(r);
        let b = read_battery(&root).unwrap();
        assert_eq!(b.remaining_energy_wh, Some(20.0));
        assert!(
            serde_json::to_value(&b)
                .unwrap()
                .get("remaining_energy_wh")
                .is_none(),
            "existing serialized telemetry stays unchanged"
        );
        std::fs::remove_file(r.join("sys/class/power_supply/BAT0/energy_now")).unwrap();
        write(r, "sys/class/power_supply/BAT0/charge_now", "2000000");
        write(
            r,
            "sys/class/power_supply/BAT0/energy_full_design",
            "40000000",
        );
        assert!(read_battery(&root).unwrap().remaining_energy_wh.is_none());
    }
    #[test]
    fn malformed_inconsistent_or_implausible_energy_is_unavailable() {
        for (now, empty, full) in [
            ("10", "20", "40"),
            ("50", "0", "40"),
            ("20", "0", "0"),
            ("20", "bad", "40"),
            ("20", "0", "bad"),
            ("bad", "0", "40"),
            ("18446744073709551615", "0", "18446744073709551615"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let r = dir.path();
            for (name, value) in [
                ("type", "Battery"),
                ("capacity", "50"),
                ("energy_now", now),
                ("energy_empty", empty),
                ("energy_full", full),
            ] {
                write(r, &format!("sys/class/power_supply/BAT0/{name}"), value);
            }
            assert!(
                read_battery(&SysRoot::new(r))
                    .unwrap()
                    .remaining_energy_wh
                    .is_none()
            );
        }
    }
    #[test]
    fn no_battery_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_battery(&SysRoot::new(dir.path())).is_none());
    }
}
