//! System sleep notifications from logind.
//!
//! logind broadcasts `PrepareForSleep(true)` before suspending and `PrepareForSleep(false)`
//! after waking. NexusOS holds a *delay* inhibitor lock so that, when sleep starts, it gets
//! a moment to end a running stream cleanly (logind caps the delay, 5 s by default); the
//! lock is released [`GRACE`] after the notification and taken again after waking.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

/// How long sleep is held back after `PrepareForSleep(true)`.
pub const GRACE: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepEvent {
    /// The system is about to sleep.
    Suspending,
    /// The system woke up.
    Resumed,
}

pub struct SleepWatcher {
    rx: Receiver<SleepEvent>,
}

impl SleepWatcher {
    /// Starts watching; `None` without logind. `on_event` runs after each event (repaint).
    pub fn spawn(on_event: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        imp::spawn(tx, on_event)?;
        Some(Self { rx })
    }

    /// The next pending event, if any.
    pub fn poll(&self) -> Option<SleepEvent> {
        self.rx.try_recv().ok()
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::OwnedFd;

    fn manager(conn: &Connection) -> zbus::Result<Proxy<'static>> {
        zbus::blocking::proxy::Builder::<Proxy>::new(conn)
            .destination("org.freedesktop.login1")?
            .path("/org/freedesktop/login1")?
            .interface("org.freedesktop.login1.Manager")?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
    }

    fn inhibit(manager: &Proxy<'_>) -> Option<OwnedFd> {
        match manager.call::<_, _, OwnedFd>(
            "Inhibit",
            &(
                "sleep",
                "NexusOS",
                "End the stream cleanly before sleeping",
                "delay",
            ),
        ) {
            Ok(fd) => Some(fd),
            Err(e) => {
                tracing::info!(target: "Platform", "no sleep delay lock: {e}");
                None
            }
        }
    }

    pub fn spawn(
        tx: mpsc::Sender<SleepEvent>,
        on_event: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<()> {
        let conn = Connection::system().ok()?;
        let proxy = manager(&conn).ok()?;
        let signals = proxy.receive_signal("PrepareForSleep").ok()?;
        std::thread::Builder::new()
            .name("nexus-sleep".into())
            .spawn(move || {
                let mut lock = inhibit(&proxy);
                for message in signals {
                    let Ok(going) = message.body().deserialize::<bool>() else {
                        continue;
                    };
                    if going {
                        tracing::info!(target: "Platform", "system is going to sleep");
                        if tx.send(SleepEvent::Suspending).is_err() {
                            break;
                        }
                        on_event();
                        std::thread::sleep(GRACE);
                        lock = None;
                    } else {
                        tracing::info!(target: "Platform", "system woke up");
                        if tx.send(SleepEvent::Resumed).is_err() {
                            break;
                        }
                        on_event();
                        if lock.is_none() {
                            lock = inhibit(&proxy);
                        }
                    }
                }
                drop(lock);
            })
            .ok()?;
        Some(())
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::*;
    pub fn spawn(_: mpsc::Sender<SleepEvent>, _: Arc<dyn Fn() + Send + Sync>) -> Option<()> {
        None
    }
}
