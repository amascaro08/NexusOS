// NexusOS — GPL-3.0-only.
//! Low-rate read-only observations. Busy sensors and temperature do not establish
//! thermal/power throttling. Missing/ambiguous observations stay unavailable.
use crate::SysRoot;
use serde::{Deserialize, Serialize};
use std::io::Read;

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Load {
    pub system_cpu_busy_percent: Option<f64>,
    pub amd_gpu_busy_percent: Option<u8>,
    pub cpu_pressure_some_avg10_percent: Option<f64>,
    pub highest_thermal_zone_celsius: Option<f64>,
}
#[derive(Default)]
pub struct Observer {
    previous: Option<(u64, u64)>,
}
fn cpu_times(text: &str) -> Option<(u64, u64)> {
    let mut fields = text.lines().next()?.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    let values: Vec<u64> = fields
        .take(8)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if values.len() < 4 {
        return None;
    }
    let total = values
        .iter()
        .try_fold(0u64, |sum, value| sum.checked_add(*value))?;
    Some((total, values[3].checked_add(*values.get(4).unwrap_or(&0))?))
}
impl Observer {
    pub fn sample(&mut self, root: &SysRoot) -> Load {
        let current = std::fs::File::open(root.join("/proc/stat"))
            .ok()
            .and_then(|file| {
                let mut text = String::new();
                file.take(4096).read_to_string(&mut text).ok().map(|_| text)
            })
            .as_deref()
            .and_then(cpu_times);
        let cpu = match (self.previous, current) {
            (Some((total, idle)), Some((next, next_idle))) if next > total && next_idle >= idle => {
                let elapsed = next - total;
                let waiting = next_idle - idle;
                (waiting <= elapsed)
                    .then_some((elapsed - waiting.min(elapsed)) as f64 * 100.0 / elapsed as f64)
            }
            _ => None,
        };
        self.previous = current;
        let mut gpu = root
            .list("/sys/class/drm")
            .into_iter()
            .take(32)
            .filter(|p| {
                p.file_name().is_some_and(|name| {
                    name.to_string_lossy()
                        .strip_prefix("card")
                        .is_some_and(|suffix| {
                            !suffix.is_empty() && suffix.bytes().all(|c| c.is_ascii_digit())
                        })
                })
            })
            .filter(|p| root.read_trimmed(p.join("device/vendor")).as_deref() == Some("0x1002"));
        let first = gpu.next();
        let gpu_busy = if gpu.next().is_none() {
            first
                .and_then(|p| root.read_u64(p.join("device/gpu_busy_percent")))
                .filter(|n| *n <= 100)
                .map(|n| n as u8)
        } else {
            None
        };
        let pressure = root
            .read_trimmed(root.join("/proc/pressure/cpu"))
            .and_then(|text| {
                text.lines()
                    .find(|line| line.starts_with("some "))?
                    .split_whitespace()
                    .find_map(|field| field.strip_prefix("avg10=")?.parse::<f64>().ok())
            })
            .filter(|n| n.is_finite() && (0.0..=100.0).contains(n));
        let thermal = root
            .list("/sys/class/thermal")
            .into_iter()
            .take(32)
            .filter(|p| {
                p.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("thermal_zone"))
            })
            .filter_map(|p| root.read_trimmed(p.join("temp"))?.parse::<i64>().ok())
            .filter(|temp| (-20_000..=125_000).contains(temp))
            .max()
            .map(|t| t as f64 / 1000.0);
        Load {
            system_cpu_busy_percent: cpu,
            amd_gpu_busy_percent: gpu_busy,
            cpu_pressure_some_avg10_percent: pressure,
            highest_thermal_zone_celsius: thermal,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write;
    #[test]
    fn counters_sensors_resets_and_ambiguous_adapters_remain_truthful() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        let root = SysRoot::new(r);
        let mut observer = Observer::default();
        assert_eq!(observer.sample(&root), Load::default());
        write(r, "proc/stat", "cpu 10 0 10 80 0 0 0 0 50 0\n");
        write(r, "sys/class/drm/card0/device/vendor", "0x1002");
        write(r, "sys/class/drm/card0/device/gpu_busy_percent", "23");
        write(
            r,
            "proc/pressure/cpu",
            "some avg10=3.25 avg60=1.0 total=10\n",
        );
        write(r, "sys/class/thermal/thermal_zone0/temp", "65000");
        assert!(observer.sample(&root).system_cpu_busy_percent.is_none());
        write(r, "proc/stat", "cpu 20 0 20 160 0 0 0 0 100 0\n");
        let load = observer.sample(&root);
        assert_eq!(load.system_cpu_busy_percent, Some(20.0));
        assert_eq!(load.amd_gpu_busy_percent, Some(23));
        assert_eq!(load.cpu_pressure_some_avg10_percent, Some(3.25));
        assert_eq!(load.highest_thermal_zone_celsius, Some(65.0));
        write(r, "sys/class/drm/card1/device/vendor", "0x1002");
        write(r, "sys/class/drm/card1/device/gpu_busy_percent", "50");
        write(r, "proc/stat", "cpu 1 0 1 2 0 0 0 0\n");
        assert!(observer.sample(&root).system_cpu_busy_percent.is_none());
        assert!(observer.sample(&root).amd_gpu_busy_percent.is_none());
    }
}
