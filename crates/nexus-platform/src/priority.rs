//! Higher scheduling priority for the streaming threads.
//!
//! A background job (a Steam or Flatpak update, a shader compile) competing for the CPU
//! shows up in a stream as a hitch. While a stream runs NexusOS asks RealtimeKit
//! (`org.freedesktop.RealtimeKit1`, the system service PipeWire uses for the same thing)
//! to raise the priority of the threads that receive, decode and present the stream.
//! Only the "high priority" (negative nice level) request is used, never real-time
//! scheduling: a real-time thread that spins would be killed by the kernel's RLIMIT_RTTIME.
//! No password is involved; when RealtimeKit is missing or refuses, nothing changes.

/// Thread names (`/proc/self/task/*/comm`, truncated to 15 bytes by the kernel).
pub const STREAM_THREADS: [&str; 6] = [
    "xcloud-video-de", // xcloud-video-decode
    "nexus-input",
    "webrtc",
    "audio-device",
    "nexus-stream-ho", // nexus-stream-host
    "nexus-pacer",
];

/// Nice level asked for (RealtimeKit's default floor is -15).
pub const NICE: i32 = -10;

/// The thread ids of this process whose name is in `names`, plus the main thread (the
/// UI and presentation thread) when `main` is set.
pub fn stream_thread_ids(names: &[&str], main: bool) -> Vec<(u64, String)> {
    let pid = std::process::id() as u64;
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/proc/self/task") else {
        return out;
    };
    for entry in rd.filter_map(Result::ok) {
        let Some(tid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u64>().ok())
        else {
            continue;
        };
        let comm = std::fs::read_to_string(entry.path().join("comm"))
            .unwrap_or_default()
            .trim()
            .to_owned();
        if (main && tid == pid) || names.contains(&comm.as_str()) {
            out.push((tid, comm));
        }
    }
    out
}

/// Raises the streaming threads' priority. Returns how many were verified at the
/// requested nice level or better. A D-Bus acknowledgement alone is not verification. Blocking (a few
/// D-Bus calls): call from a background thread.
#[cfg(target_os = "linux")]
pub fn boost_stream_threads() -> usize {
    use zbus::blocking::{Connection, Proxy};
    let threads = stream_thread_ids(&STREAM_THREADS, true);
    if threads.is_empty() {
        return 0;
    }
    // A Flatpak can't reach RealtimeKit on the system bus. The desktop portal's
    // Realtime interface passes the same request on, translating the sandbox's
    // process and thread ids.
    let flatpak = std::path::Path::new("/.flatpak-info").exists();
    let proxy = if flatpak {
        Connection::session().and_then(|c| {
            zbus::blocking::proxy::Builder::<Proxy>::new(&c)
                .destination("org.freedesktop.portal.Desktop")?
                .path("/org/freedesktop/portal/desktop")?
                .interface("org.freedesktop.portal.Realtime")?
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
        })
    } else {
        Connection::system().and_then(|c| {
            zbus::blocking::proxy::Builder::<Proxy>::new(&c)
                .destination("org.freedesktop.RealtimeKit1")?
                .path("/org/freedesktop/RealtimeKit1")?
                .interface("org.freedesktop.RealtimeKit1")?
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
        })
    };
    let service = if flatpak {
        "Realtime portal"
    } else {
        "RealtimeKit"
    };
    let proxy = match proxy {
        Ok(p) => p,
        Err(e) => {
            tracing::info!(target: "Platform", "thread priority unchanged ({service}: {e})");
            return 0;
        }
    };
    let pid = u64::from(std::process::id());
    let mut raised = 0;
    let mut failed = Vec::new();
    for (tid, name) in &threads {
        if effective_nice(*tid).is_some_and(|nice| nice <= NICE) {
            raised += 1;
            continue;
        }
        let reply = if flatpak {
            proxy.call_method("MakeThreadHighPriorityWithPID", &(pid, *tid, NICE))
        } else {
            proxy.call_method("MakeThreadHighPriority", &(*tid, NICE))
        };
        match reply {
            Ok(_) => match effective_nice(*tid) {
                Some(nice) if nice <= NICE => raised += 1,
                Some(nice) => {
                    failed.push(format!("{name}: request accepted, effective nice {nice}"))
                }
                None => failed.push(format!(
                    "{name}: request accepted, effective priority unavailable"
                )),
            },
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    if failed.is_empty() {
        tracing::info!(target: "Platform", "verified {raised} streaming threads at the requested nice level or better (via {service})");
    } else {
        tracing::info!(
            target: "Platform",
            "raised the priority of {raised} streaming threads via {service}; not raised: {}",
            failed.join("; ")
        );
    }
    raised
}

#[derive(Default)]
pub struct PriorityGuard {
    #[cfg(target_os = "linux")]
    previous: Vec<PreviousPriority>,
}
#[cfg(target_os = "linux")]
struct PreviousPriority {
    tid: u64,
    start: u64,
    original: i32,
    applied: i32,
}
#[cfg(target_os = "linux")]
fn thread_start(tid: u64) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/self/task/{tid}/stat")).ok()?;
    // /proc stat field 22, after the parenthesised comm and field 3 (state).
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}
impl PriorityGuard {
    pub fn apply(&mut self) {
        #[cfg(target_os = "linux")]
        {
            if !self.previous.is_empty() {
                return;
            }
            let before: Vec<_> = stream_thread_ids(&STREAM_THREADS, true)
                .into_iter()
                .filter_map(|(tid, _)| Some((tid, thread_start(tid)?, effective_nice(tid)?)))
                .collect();
            boost_stream_threads();
            for (tid, start, original) in before {
                if thread_start(tid) == Some(start)
                    && let Some(applied) = effective_nice(tid)
                    && applied < original
                    && applied <= NICE
                {
                    self.previous.push(PreviousPriority {
                        tid,
                        start,
                        original,
                        applied,
                    });
                }
            }
        }
    }
    pub fn restore(&mut self) {
        #[cfg(target_os = "linux")]
        for old in self.previous.drain(..) {
            if thread_start(old.tid) == Some(old.start)
                && effective_nice(old.tid) == Some(old.applied)
                && let Ok(tid) = u32::try_from(old.tid)
            {
                // SAFETY: verified current-process thread identity and unchanged
                // applied level. Increasing nice relinquishes priority; no root.
                if unsafe { libc::setpriority(libc::PRIO_PROCESS, tid, old.original) } != 0 {
                    tracing::info!(target: "Platform", "stream thread nice restoration was not accepted");
                }
            }
        }
    }
}
impl Drop for PriorityGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

#[cfg(target_os = "linux")]
fn effective_nice(tid: u64) -> Option<i32> {
    let tid = u32::try_from(tid).ok()?;
    // Linux getpriority accepts a thread ID with PRIO_PROCESS. -1 is also a valid
    // nice level, so its thread-local errno must be cleared/checked separately.
    unsafe {
        *libc::__errno_location() = 0;
        let nice = libc::getpriority(libc::PRIO_PROCESS, tid);
        (*libc::__errno_location() == 0).then_some(nice)
    }
}

#[cfg(not(target_os = "linux"))]
pub fn boost_stream_threads() -> usize {
    0
}

/// Nice level for background helpers (artwork decoding) so they yield to the stream.
pub const BACKGROUND_NICE: i32 = 10;

/// Moves the calling thread behind normal-priority threads (nice [`BACKGROUND_NICE`]).
/// Raising a nice level needs no privileges. Returns whether the kernel took it.
#[cfg(target_os = "linux")]
pub fn lower_current_thread() -> bool {
    // SAFETY: gettid has no preconditions.
    let tid = unsafe { libc::syscall(libc::SYS_gettid) };
    let Ok(tid) = u32::try_from(tid) else {
        return false;
    };
    // SAFETY: setpriority on our own thread id with a valid nice level.
    unsafe { libc::setpriority(libc::PRIO_PROCESS, tid, BACKGROUND_NICE) == 0 }
}

#[cfg(not(target_os = "linux"))]
pub fn lower_current_thread() -> bool {
    false
}

/// One line for `--diagnose`.
pub fn status() -> String {
    let rtkit = std::path::Path::new("/usr/libexec/rtkit-daemon").exists()
        || crate::which("rtkit-daemon").is_some();
    format!(
        "RealtimeKit: {}; streaming threads ask for nice {NICE} while a stream runs",
        if rtkit { "installed" } else { "not found" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_background_thread_lowers_only_itself() {
        let main = effective_nice(u64::from(std::process::id())).unwrap();
        let lowered = std::thread::spawn(|| {
            let ok = lower_current_thread();
            // SAFETY: gettid has no preconditions.
            let tid = unsafe { libc::syscall(libc::SYS_gettid) } as u64;
            (ok, effective_nice(tid))
        })
        .join()
        .unwrap();
        // A sandbox may already run us above nice 10; then the request can't lower it.
        if main < BACKGROUND_NICE {
            assert_eq!(lowered, (true, Some(BACKGROUND_NICE)));
        }
        assert_eq!(effective_nice(u64::from(std::process::id())), Some(main));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn priority_verification_reads_own_thread_and_rejects_invalid_ids() {
        assert!((-20..=19).contains(&effective_nice(u64::from(std::process::id())).unwrap()));
        assert_eq!(effective_nice(u64::MAX), None);
    }

    #[test]
    fn finds_named_threads_and_main() {
        let handle = std::thread::Builder::new()
            .name("nexus-input".into())
            .spawn(|| std::thread::sleep(std::time::Duration::from_millis(300)))
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        let found = stream_thread_ids(&STREAM_THREADS, true);
        if cfg!(target_os = "linux") {
            assert!(found.iter().any(|(_, n)| n == "nexus-input"), "{found:?}");
            assert!(
                found
                    .iter()
                    .any(|(t, _)| *t == u64::from(std::process::id()))
            );
        }
        handle.join().unwrap();
    }
}
