// NexusOS — GPL-3.0-only.
//! On-demand native PC catalogue worker. No discovery timer, idle host polling,
//! Microsoft credentials, raw protocol logs or secrets in serialised settings.
use crate::state::Repaint;
use crossbeam_channel::Sender;
use parking_lot::RwLock;
use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            height: 1080,
            fps: 60,
            bitrate_kbps: 20000,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Load,
    Pair(SocketAddr),
    Apps(String),
    Forget(String),
    Preferences(String, Preferences),
}
// No Debug/Serialize: the one-time PIN is UI-only, never a diagnostic field.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub busy: bool,
    pub status: String,
    pub error: String,
    pub pin: Option<String>,
    pub hosts: Vec<Host>,
    pub apps_host: Option<String>,
    pub apps: Vec<App>,
}
#[derive(Clone, PartialEq, Eq)]
pub struct Host {
    pub id: String,
    pub name: String,
    pub address: String,
    pub preferences: Preferences,
}
#[derive(Clone, PartialEq, Eq)]
pub struct App {
    pub id: u32,
    pub title: String,
}
pub struct Service {
    tx: Option<Sender<Command>>,
    snapshot: Arc<RwLock<Snapshot>>,
    cancel: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    repaint: Repaint,
}
pub fn available() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos"))
}
impl Service {
    pub fn spawn(root: PathBuf, repaint: Repaint) -> std::io::Result<Self> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let snapshot = Arc::new(RwLock::new(Snapshot::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let busy = Arc::new(AtomicBool::new(false));
        let state = Arc::clone(&snapshot);
        let cancelled = Arc::clone(&cancel);
        let working = Arc::clone(&busy);
        let paint = Arc::clone(&repaint);
        let thread = std::thread::Builder::new()
            .name("nexus-pc-hosts".into())
            .spawn(move || {
                while let Ok(command) = rx.recv() {
                    #[cfg(any(target_os = "linux", target_os = "macos"))]
                    let result = run(&root, command, &cancelled, &state, &paint);
                    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                    let result: Result<(), String> = {
                        let _ = (&root, command);
                        Err("Native PC streaming is unavailable on this platform".into())
                    };
                    {
                        let mut state = state.write();
                        state.busy = false;
                        state.pin = None;
                        if cancelled.load(Ordering::Acquire) {
                            state.status = "PC request cancelled".into();
                            state.error.clear();
                        } else if let Err(error) = result {
                            state.error = error;
                            state.status = "PC request failed".into();
                        }
                    }
                    working.store(false, Ordering::Release);
                    paint();
                }
            })?;
        Ok(Self {
            tx: Some(tx),
            snapshot,
            cancel,
            busy,
            thread: Some(thread),
            repaint,
        })
    }
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.read().clone()
    }
    pub fn request(&self, command: Command) -> bool {
        if self
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        self.cancel.store(false, Ordering::Release);
        {
            let mut state = self.snapshot.write();
            state.busy = true;
            state.pin = None;
            state.error.clear();
            state.status = "Working…".into();
        }
        if self
            .tx
            .as_ref()
            .is_none_or(|tx| tx.try_send(command).is_err())
        {
            self.busy.store(false, Ordering::Release);
            self.snapshot.write().busy = false;
            return false;
        }
        (self.repaint)();
        true
    }
    pub fn cancel(&self) {
        if !self.cancel.swap(true, Ordering::AcqRel) && self.busy.load(Ordering::Acquire) {
            let mut state = self.snapshot.write();
            state.pin = None;
            state.status = "Cancelling PC request…".into();
            drop(state);
            (self.repaint)();
        }
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.cancel();
        self.tx = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn run(
    root: &std::path::Path,
    command: Command,
    cancel: &AtomicBool,
    snapshot: &RwLock<Snapshot>,
    repaint: &Repaint,
) -> Result<(), String> {
    use nexus_pcstream::{client::Client, identity, store};
    fn check(cancel: &AtomicBool) -> Result<(), String> {
        if cancel.load(Ordering::Acquire) {
            Err("PC request cancelled".into())
        } else {
            Ok(())
        }
    }
    check(cancel)?;
    let identity = store::identity(root).map_err(|e| e.to_string())?;
    let mut hosts = store::hosts(root, &identity).map_err(|e| e.to_string())?;
    let client = Client::new(&identity, cancel);
    match command {
        Command::Load => {
            snapshot.write().status =
                "Saved PCs loaded; hosts are checked only when requested".into();
        }
        Command::Pair(address) => {
            if hosts.len() >= 16 {
                return Err("Saved PC limit reached; forget an unused PC first".into());
            }
            let pin = identity::new_pin().map_err(|e| e.to_string())?;
            {
                let mut state = snapshot.write();
                check(cancel)?;
                state.pin = Some(pin.clone());
                state.status = "Enter this PIN in Sunshine on your PC".into();
            }
            repaint();
            let host = client.pair(address, &pin).map_err(|e| e.to_string())?;
            check(cancel)?;
            if let Some(existing) = hosts
                .iter_mut()
                .find(|existing| existing.server_id == host.server_id)
            {
                let old_id = existing.id.clone();
                *existing = host;
                existing.id = old_id;
            } else {
                hosts.push(host);
            }
            store::save_hosts(root, &identity, &hosts).map_err(|e| e.to_string())?;
            snapshot.write().status = "PC paired. Choose it to load its apps.".into();
        }
        Command::Apps(id) => {
            let host = hosts
                .iter()
                .find(|h| h.id == id)
                .ok_or("Saved PC no longer exists")?;
            let apps = client.apps(host).map_err(|e| e.to_string())?;
            check(cancel)?;
            let mut state = snapshot.write();
            state.apps = apps
                .into_iter()
                .map(|app| App {
                    id: app.id,
                    title: app.title,
                })
                .collect();
            state.apps_host = Some(id);
            state.status = "PC apps refreshed".into();
        }
        Command::Forget(id) => {
            let before = hosts.len();
            hosts.retain(|h| h.id != id);
            check(cancel)?;
            if hosts.len() != before {
                store::save_hosts(root, &identity, &hosts).map_err(|e| e.to_string())?;
            }
            let mut state = snapshot.write();
            if state.apps_host.as_ref() == Some(&id) {
                state.apps.clear();
                state.apps_host = None;
            }
            state.status = "PC removed locally. Sunshine pairing was left unchanged.".into();
        }
        Command::Preferences(id, preferences) => {
            let host = hosts
                .iter_mut()
                .find(|h| h.id == id)
                .ok_or("Saved PC no longer exists")?;
            let preferences = store::Preferences {
                height: preferences.height,
                fps: preferences.fps,
                bitrate_kbps: preferences.bitrate_kbps,
            };
            if !preferences.valid() {
                return Err("Choose 720p/1080p, 30/60 FPS and 1–50 Mbps".into());
            }
            host.preferences = preferences;
            check(cancel)?;
            store::save_hosts(root, &identity, &hosts).map_err(|e| e.to_string())?;
            snapshot.write().status = "PC stream preferences saved for the next connection".into();
        }
    }
    check(cancel)?;
    snapshot.write().hosts = hosts
        .into_iter()
        .map(|host| Host {
            id: host.id,
            name: host.name,
            address: host.address.to_string(),
            preferences: Preferences {
                height: host.preferences.height,
                fps: host.preferences.fps,
                bitrate_kbps: host.preferences.bitrate_kbps,
            },
        })
        .collect();
    Ok(())
}

#[cfg(test)]
impl Service {
    pub(crate) fn fixture(snapshot: Snapshot) -> Self {
        let busy = snapshot.busy;
        Self {
            tx: None,
            snapshot: Arc::new(RwLock::new(snapshot)),
            cancel: Arc::new(AtomicBool::new(false)),
            busy: Arc::new(AtomicBool::new(busy)),
            thread: None,
            repaint: Arc::new(|| {}),
        }
    }
}
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;
    use nexus_pcstream::{identity::Identity, store};
    #[test]
    fn cancel_hides_the_pin_immediately_without_waiting_for_the_worker() {
        let service = Service::fixture(Snapshot {
            busy: true,
            pin: Some("1234".into()),
            ..Default::default()
        });
        service.cancel();
        assert!(service.snapshot().pin.is_none());
        assert_eq!(service.snapshot().status, "Cancelling PC request…");
        assert!(
            service.snapshot().busy,
            "only worker completion clears busy"
        );
        service.cancel();
        assert!(service.snapshot().pin.is_none());
    }
    #[test]
    fn local_host_changes_preserve_identity_and_other_hosts_without_network_requests() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("pc");
        let identity = store::identity(&root).unwrap();
        let certificate =
            String::from_utf8(Identity::generate().unwrap().certificate_pem().unwrap()).unwrap();
        let host = |ch: char| store::Host {
            id: ch.to_string().repeat(32),
            name: "Fixture".into(),
            address: "127.0.0.1".parse().unwrap(),
            http_port: 47989,
            https_port: 47984,
            server_id: Some(ch.to_string()),
            certificate_pem: certificate.clone(),
            preferences: Default::default(),
        };
        store::save_hosts(&root, &identity, &[host('a'), host('b')]).unwrap();
        let before = identity.certificate_pem().unwrap();
        let state = RwLock::new(Snapshot::default());
        let cancel = AtomicBool::new(false);
        let paint: Repaint = Arc::new(|| {});
        run(&root, Command::Load, &cancel, &state, &paint).unwrap();
        assert_eq!(state.read().hosts.len(), 2);
        run(
            &root,
            Command::Preferences(
                "a".repeat(32),
                Preferences {
                    height: 720,
                    fps: 30,
                    bitrate_kbps: 10000,
                },
            ),
            &cancel,
            &state,
            &paint,
        )
        .unwrap();
        run(
            &root,
            Command::Forget("a".repeat(32)),
            &cancel,
            &state,
            &paint,
        )
        .unwrap();
        let remaining = store::hosts(&root, &identity).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "b".repeat(32));
        assert_eq!(
            store::identity(&root).unwrap().certificate_pem().unwrap(),
            before
        );
        assert!(state.read().pin.is_none());
        cancel.store(true, Ordering::Release);
        assert!(
            run(
                &root,
                Command::Forget("b".repeat(32)),
                &cancel,
                &state,
                &paint
            )
            .is_err()
        );
        assert_eq!(store::hosts(&root, &identity).unwrap().len(), 1);
    }
}
