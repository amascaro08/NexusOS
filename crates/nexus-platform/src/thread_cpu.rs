// NexusOS — GPL-3.0-only.
//! Which of this process's threads used the CPU, and how hard the CPU was clocked,
//! between two samples. Read-only `/proc` and `/sys` reads, for the start-of-stream log.
use std::collections::HashMap;

use crate::SysRoot;

/// CPU time per thread group (thread name without its trailing number) at one moment.
#[derive(Debug, Default, Clone)]
pub struct Sample {
    /// Clock ticks used, by group name. The main (UI) thread is named `UI`.
    pub ticks: HashMap<String, u64>,
}

/// The thread's name with a trailing number and separator removed, so
/// `artwork-decode-0` and `artwork-decode-1` count together.
pub fn group_name(comm: &str) -> String {
    let trimmed = comm.trim_end_matches(|c: char| c.is_ascii_digit());
    let trimmed = trimmed.trim_end_matches(['-', '_', ' ', '#']);
    if trimmed.is_empty() {
        comm.to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// `utime + stime` (fields 14 and 15) of a `/proc/.../stat` line, in clock ticks.
pub fn stat_ticks(stat: &str) -> Option<u64> {
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    // After the name: field 3 (state) is index 0, so utime (14) is index 11.
    let utime: u64 = fields.nth(11)?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some(utime + stime)
}

impl Sample {
    /// This process's threads, now.
    pub fn now(root: &SysRoot) -> Self {
        let pid = std::process::id().to_string();
        let mut ticks: HashMap<String, u64> = HashMap::new();
        for task in root.list("/proc/self/task").into_iter().take(512) {
            let Some(tid) = task.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                continue;
            };
            let Some(used) = root
                .read_trimmed(task.join("stat"))
                .as_deref()
                .and_then(stat_ticks)
            else {
                continue;
            };
            let name = if tid == pid {
                "UI".to_owned()
            } else {
                group_name(&root.read_trimmed(task.join("comm")).unwrap_or_default())
            };
            *ticks.entry(name).or_default() += used;
        }
        Self { ticks }
    }

    /// Percent of one core used by each group since `earlier`, busiest first. A thread
    /// that ended in between is left out (its time can't be told apart from a reset).
    pub fn busiest_since(
        &self,
        earlier: &Self,
        seconds: f64,
        ticks_per_second: u64,
    ) -> Vec<(String, f64)> {
        if seconds <= 0.0 || ticks_per_second == 0 {
            return Vec::new();
        }
        let mut out: Vec<(String, f64)> = self
            .ticks
            .iter()
            .filter_map(|(name, now)| {
                let before = earlier.ticks.get(name).copied().unwrap_or(0);
                let used = now.checked_sub(before)?;
                Some((
                    name.clone(),
                    used as f64 * 100.0 / ticks_per_second as f64 / seconds,
                ))
            })
            .collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out
    }
}

/// The kernel's clock ticks per second (`USER_HZ`), usually 100.
pub fn ticks_per_second() -> u64 {
    #[cfg(unix)]
    {
        // SAFETY: sysconf has no preconditions.
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        if hz > 0 {
            return hz as u64;
        }
    }
    100
}

/// Average current CPU clock across cores, in MHz.
pub fn cpu_mhz(root: &SysRoot) -> Option<u32> {
    let khz: Vec<u64> = root
        .list("/sys/devices/system/cpu")
        .into_iter()
        .take(256)
        .filter(|p| {
            p.file_name().is_some_and(|n| {
                n.to_string_lossy()
                    .strip_prefix("cpu")
                    .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
            })
        })
        .filter_map(|p| root.read_u64(p.join("cpufreq/scaling_cur_freq")))
        .collect();
    if khz.is_empty() {
        return None;
    }
    Some((khz.iter().sum::<u64>() / khz.len() as u64 / 1000) as u32)
}

/// The active AMD graphics clock (`pp_dpm_sclk`, the line marked `*`), in MHz.
pub fn gpu_mhz(root: &SysRoot) -> Option<u32> {
    root.list("/sys/class/drm")
        .into_iter()
        .take(32)
        .filter(|p| {
            p.file_name().is_some_and(|n| {
                n.to_string_lossy()
                    .strip_prefix("card")
                    .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
            })
        })
        .find_map(|p| {
            let text = root.read_trimmed(p.join("device/pp_dpm_sclk"))?;
            let line = text.lines().find(|l| l.trim_end().ends_with('*'))?;
            let mhz = line
                .split_whitespace()
                .find_map(|w| w.to_ascii_lowercase().strip_suffix("mhz")?.parse().ok())?;
            Some(mhz)
        })
}

/// Number of online CPUs (for "percent of all cores").
pub fn cpu_count() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write;

    #[test]
    fn groups_drop_trailing_numbers() {
        assert_eq!(group_name("artwork-decode-1"), "artwork-decode");
        assert_eq!(group_name("tokio-runtime-w"), "tokio-runtime-w");
        assert_eq!(group_name("xcloud-video-de"), "xcloud-video-de");
        assert_eq!(group_name("123"), "123");
    }

    #[test]
    fn stat_ticks_reads_user_and_system_time() {
        let line = "42 (my (odd) name) S 1 2 3 4 5 6 7 8 9 10 150 25 0 0 20 0 1 0";
        assert_eq!(stat_ticks(line), Some(175));
        assert_eq!(stat_ticks("garbage"), None);
    }

    #[test]
    fn busiest_first_as_percent_of_a_core() {
        let mut a = Sample::default();
        a.ticks.insert("UI".into(), 100);
        a.ticks.insert("webrtc".into(), 10);
        let mut b = a.clone();
        b.ticks.insert("UI".into(), 140);
        b.ticks.insert("webrtc".into(), 70);
        b.ticks.insert("new".into(), 5);
        let top = b.busiest_since(&a, 1.0, 100);
        assert_eq!(top[0], ("webrtc".to_owned(), 60.0));
        assert_eq!(top[1], ("UI".to_owned(), 40.0));
        assert_eq!(top[2], ("new".to_owned(), 5.0));
    }

    #[test]
    fn clocks_come_from_sysfs() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(
            r,
            "sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq",
            "1600000",
        );
        write(
            r,
            "sys/devices/system/cpu/cpu1/cpufreq/scaling_cur_freq",
            "3200000",
        );
        write(r, "sys/devices/system/cpu/cpufreq/policy0/x", "");
        write(
            r,
            "sys/class/drm/card1/device/pp_dpm_sclk",
            "0: 800Mhz\n1: 1600Mhz *\n2: 2700Mhz",
        );
        let root = SysRoot::new(r);
        assert_eq!(cpu_mhz(&root), Some(2400));
        assert_eq!(gpu_mhz(&root), Some(1600));
    }

    #[test]
    fn this_process_has_a_ui_thread() {
        let s = Sample::now(&SysRoot::default());
        if std::path::Path::new("/proc/self/task").is_dir() {
            assert!(s.ticks.contains_key("UI"));
        }
    }
}
