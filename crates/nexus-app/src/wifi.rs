// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! Wi-Fi settings: a controller thread in front of NetworkManager
//! ([`nexus_platform::nm`]). The UI reads [`WifiSnapshot`] and sends [`WifiCommand`]s.

use std::time::Duration;

use nexus_platform::nm::{Nm, WifiNetwork};

use crate::state::{Handle, Repaint};

const LOG: &str = "WiFi";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WifiSnapshot {
    pub available: bool,
    pub enabled: bool,
    pub networks: Vec<WifiNetwork>,
    pub link: Option<nexus_platform::nm::WifiLink>,
    pub scanning: bool,
    /// The network a connection attempt is running for.
    pub connecting: Option<String>,
    /// The last error, for the panel.
    pub error: String,
    /// The last success, for the panel.
    pub message: String,
    /// Bumped by every finished list (the panel can tell fresh results).
    pub generation: u64,
}

impl WifiSnapshot {
    pub fn current(&self) -> Option<&WifiNetwork> {
        self.networks.iter().find(|n| n.active)
    }
}

#[derive(Clone, PartialEq)]
pub enum WifiCommand {
    /// Scan and list.
    Refresh,
    /// `password: None` uses the saved connection (or none for open networks).
    Connect {
        ssid: String,
        password: Option<String>,
    },
    Forget(String),
    Disconnect,
    SetEnabled(bool),
}

// Never print passwords.
impl std::fmt::Debug for WifiCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WifiCommand::Refresh => write!(f, "Refresh"),
            WifiCommand::Connect { password, .. } => write!(
                f,
                "Connect {{ password: {} }}",
                if password.is_some() { "<set>" } else { "none" }
            ),
            WifiCommand::Forget(_) => write!(f, "Forget"),
            WifiCommand::Disconnect => write!(f, "Disconnect"),
            WifiCommand::SetEnabled(on) => write!(f, "SetEnabled({on})"),
        }
    }
}

pub type WifiHandle = Handle<WifiSnapshot, WifiCommand>;

/// Applies a change to the snapshot and repaints.
type Update<'a> = &'a dyn Fn(&mut dyn FnMut(&mut WifiSnapshot));

/// Starts the controller thread.
pub fn spawn(repaint: Repaint) -> WifiHandle {
    let (handle, snapshot, commands) = Handle::new(WifiSnapshot::default());
    let _ = std::thread::Builder::new()
        .name("nexus-wifi".into())
        .spawn(move || {
            let update = |f: &mut dyn FnMut(&mut WifiSnapshot)| {
                f(&mut snapshot.write());
                repaint();
            };
            let nm = match Nm::connect() {
                Ok(nm) => nm,
                Err(e) => {
                    tracing::warn!(target: LOG, "NetworkManager unavailable: {e}");
                    update(&mut |s| s.error = format!("Wi-Fi settings unavailable: {e}"));
                    return;
                }
            };
            let list = |update: Update<'_>| {
                let link = nm.link().ok().flatten();
                match nm.list() {
                    Ok(l) => update(&mut |s| {
                        s.available = l.has_device;
                        s.enabled = l.enabled;
                        s.networks = l.networks.clone();
                        s.link = link.clone();
                        s.scanning = false;
                        s.generation += 1;
                    }),
                    Err(e) => update(&mut |s| {
                        s.scanning = false;
                        s.error = e.clone();
                    }),
                };
            };
            while let Ok(command) = commands.recv() {
                tracing::debug!(target: LOG, ?command, "Wi-Fi command");
                match command {
                    WifiCommand::Refresh => {
                        update(&mut |s| {
                            s.scanning = true;
                            s.error.clear();
                        });
                        // Show what NetworkManager already knows, then the fresh scan.
                        list(&update);
                        update(&mut |s| s.scanning = true);
                        if nm.request_scan().is_ok() {
                            std::thread::sleep(Duration::from_secs(3));
                        }
                        list(&update);
                    }
                    WifiCommand::Connect { ssid, password } => {
                        update(&mut |s| {
                            s.connecting = Some(ssid.clone());
                            s.error.clear();
                            s.message.clear();
                        });
                        let result = nm.connect_to(&ssid, password.as_deref());
                        drop(password);
                        match &result {
                            Ok(()) => tracing::info!(target: LOG, "connected to a Wi-Fi network"),
                            Err(e) => tracing::warn!(target: LOG, "Wi-Fi connection failed: {e}"),
                        }
                        update(&mut |s| {
                            s.connecting = None;
                            match &result {
                                Ok(()) => s.message = format!("Connected to {ssid}"),
                                Err(e) => s.error = e.clone(),
                            }
                        });
                        list(&update);
                    }
                    WifiCommand::Forget(ssid) => {
                        let result = nm.forget(&ssid);
                        update(&mut |s| match &result {
                            Ok(()) => s.message = format!("Forgot {ssid}"),
                            Err(e) => s.error = e.clone(),
                        });
                        list(&update);
                    }
                    WifiCommand::Disconnect => {
                        let result = nm.disconnect();
                        update(&mut |s| match &result {
                            Ok(()) => s.message = "Disconnected".into(),
                            Err(e) => s.error = e.clone(),
                        });
                        list(&update);
                    }
                    WifiCommand::SetEnabled(on) => {
                        let result = nm.set_enabled(on);
                        update(&mut |s| {
                            if let Err(e) = &result {
                                s.error = e.clone();
                            }
                        });
                        if on {
                            std::thread::sleep(Duration::from_secs(2));
                            let _ = nm.request_scan();
                            std::thread::sleep(Duration::from_secs(3));
                        }
                        list(&update);
                    }
                }
            }
        });
    handle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_the_password() {
        let c = WifiCommand::Connect {
            ssid: "Home".into(),
            password: Some("hunter22".into()),
        };
        let text = format!("{c:?}");
        assert!(!text.contains("hunter22") && !text.contains("Home"));
    }
}
