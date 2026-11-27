//! NexusOS: the "My Xbox" controller — consoles, their power state, wake, and the
//! signed-in user's Xbox profile.
//!
//! Two sources are merged:
//!
//! * `GET {xhome}/v6/servers/home` — consoles that accept Remote Play for this account
//!   (the authoritative list for streaming).
//! * `GET xccs.xboxlive.com/lists/devices` — SmartGlass power state and whether remote
//!   management (wake) is enabled.
//!
//! Either may fail independently; the snapshot then carries what is known and an
//! explanatory status instead of invented data.

use std::sync::Arc;
use std::time::Duration;

use parking_lot::RwLock;
use tokio::runtime::Handle as RuntimeHandle;

use nexus_proto::models::RemoteConsole;
use nexus_xbox::client::XCloudApiClient;
use nexus_xbox::xbl::{PowerCommand, XboxDevice, XboxLiveClient, XboxProfile};

use crate::services::WebToken;
use crate::state::{Handle, Repaint};

const LOG: &str = "Consoles";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConsoleEntry {
    pub server_id: String,
    pub name: String,
    pub console_type: String,
    /// `On`, `ConnectedStandby`, `Off` or `Unknown`.
    pub power_state: String,
    /// Listed by the xHome service (Remote Play enabled on the console).
    pub remote_play: bool,
    pub can_wake: bool,
    pub wireless_warning: bool,
    pub out_of_home_warning: bool,
}

impl ConsoleEntry {
    pub fn type_label(&self) -> &str {
        match self.console_type.as_str() {
            "XboxSeriesX" => "Xbox Series X",
            "XboxSeriesS" => "Xbox Series S",
            "XboxOne" => "Xbox One",
            "XboxOneS" => "Xbox One S",
            "XboxOneX" => "Xbox One X",
            "" => "Xbox",
            other => other,
        }
    }

    pub fn status_label(&self) -> &'static str {
        match self.power_state.as_str() {
            "On" => "On",
            "ConnectedStandby" => "Sleeping",
            "Off" => "Off",
            _ => "Status unknown",
        }
    }

    pub fn is_on(&self) -> bool {
        self.power_state == "On"
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConsoleSnapshot {
    pub consoles: Vec<ConsoleEntry>,
    pub profile: Option<XboxProfile>,
    pub loading: bool,
    pub loaded_once: bool,
    pub status: String,
    pub error: String,
    /// The console a wake command is in flight for.
    pub waking: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConsoleCommand {
    Refresh,
    Wake(String),
    Forget,
}

pub type ConsoleHandle = Handle<ConsoleSnapshot, ConsoleCommand>;

/// Merges the xHome list with SmartGlass devices (by id; the xHome `serverId` is the
/// console's live id, which SmartGlass reports as `id`).
pub fn merge(home: &[RemoteConsole], devices: &[XboxDevice]) -> Vec<ConsoleEntry> {
    let mut out: Vec<ConsoleEntry> = home
        .iter()
        .map(|c| {
            let device = devices
                .iter()
                .find(|d| d.id.eq_ignore_ascii_case(&c.server_id));
            let power_state = device
                .map(|d| d.power_state.clone())
                .filter(|p| !p.is_empty() && p != "Unknown")
                .unwrap_or_else(|| {
                    if c.power_state.is_empty() {
                        "Unknown".into()
                    } else {
                        c.power_state.clone()
                    }
                });
            ConsoleEntry {
                server_id: c.server_id.clone(),
                name: if c.device_name.is_empty() {
                    device.map(|d| d.name.clone()).unwrap_or_default()
                } else {
                    c.device_name.clone()
                },
                console_type: if c.console_type.is_empty() {
                    device.map(|d| d.console_type.clone()).unwrap_or_default()
                } else {
                    c.console_type.clone()
                },
                can_wake: device.is_some_and(|d| d.remote_management_enabled)
                    && power_state == "ConnectedStandby",
                power_state,
                remote_play: true,
                wireless_warning: c.wireless_warning,
                out_of_home_warning: c.out_of_home_warning,
            }
        })
        .collect();
    // Consoles SmartGlass knows but xHome does not list: shown, but not streamable.
    for d in devices {
        if !out.iter().any(|c| c.server_id.eq_ignore_ascii_case(&d.id)) {
            out.push(ConsoleEntry {
                server_id: d.id.clone(),
                name: d.name.clone(),
                console_type: d.console_type.clone(),
                power_state: d.power_state.clone(),
                remote_play: false,
                can_wake: d.can_wake(),
                ..ConsoleEntry::default()
            });
        }
    }
    out
}

pub struct ConsoleController {
    snapshot: Arc<RwLock<ConsoleSnapshot>>,
    home_api: Arc<XCloudApiClient>,
    xbl: Arc<XboxLiveClient>,
    web: Arc<RwLock<WebToken>>,
    repaint: Repaint,
    runtime: RuntimeHandle,
}

impl ConsoleController {
    pub fn spawn(
        home_api: Arc<XCloudApiClient>,
        xbl: Arc<XboxLiveClient>,
        web: Arc<RwLock<WebToken>>,
        repaint: Repaint,
        runtime: RuntimeHandle,
    ) -> ConsoleHandle {
        let (handle, snapshot, commands) = Handle::new(ConsoleSnapshot::default());
        let controller = Arc::new(Self {
            snapshot,
            home_api,
            xbl,
            web,
            repaint,
            runtime,
        });
        let _ = std::thread::Builder::new()
            .name("nexus-consoles".into())
            .spawn(move || {
                while let Ok(command) = commands.recv() {
                    controller.handle(command);
                }
            });
        handle
    }

    fn update(&self, f: impl FnOnce(&mut ConsoleSnapshot)) {
        f(&mut self.snapshot.write());
        (self.repaint)();
    }

    fn handle(self: &Arc<Self>, command: ConsoleCommand) {
        match command {
            ConsoleCommand::Refresh => {
                if self.snapshot.read().loading {
                    return;
                }
                self.update(|s| {
                    s.loading = true;
                    s.error.clear();
                });
                let this = Arc::clone(self);
                self.runtime.spawn(async move { this.refresh().await });
            }
            ConsoleCommand::Wake(id) => {
                self.update(|s| {
                    s.waking = Some(id.clone());
                    s.status = "Waking your console…".into();
                });
                let this = Arc::clone(self);
                self.runtime.spawn(async move { this.wake(id).await });
            }
            ConsoleCommand::Forget => self.update(|s| *s = ConsoleSnapshot::default()),
        }
    }

    async fn refresh(self: Arc<Self>) {
        let web = self.web.read().clone();
        let home = async {
            if self.home_api.gs_token().is_empty() {
                return Err("Remote Play is not available for this account".to_owned());
            }
            self.home_api
                .get_consoles()
                .await
                .map(|r| r.results)
                .map_err(|e| e.to_string())
        };
        let devices = async {
            if web.token.is_empty() {
                return Ok(Vec::new());
            }
            self.xbl
                .devices(&web.uhs, &web.token)
                .await
                .map_err(|e| e.to_string())
        };
        let profile = async {
            if web.token.is_empty() {
                return None;
            }
            match self.xbl.profile(&web.uhs, &web.token).await {
                Ok(p) => Some(p),
                Err(e) => {
                    tracing::warn!(target: LOG, "profile unavailable: {e}");
                    None
                }
            }
        };
        let (home, devices, profile) = tokio::join!(home, devices, profile);
        let devices = devices.unwrap_or_else(|e| {
            tracing::warn!(target: LOG, "SmartGlass device list unavailable: {e}");
            Vec::new()
        });
        self.update(|s| {
            s.loading = false;
            s.loaded_once = true;
            if profile.is_some() {
                s.profile = profile;
            }
            match home {
                Ok(list) => {
                    s.consoles = merge(&list, &devices);
                    s.status = if s.consoles.is_empty() {
                        "No consoles found. On your Xbox, turn on Settings › Devices & connections › Remote features.".into()
                    } else {
                        String::new()
                    };
                }
                Err(e) => {
                    tracing::warn!(target: LOG, "console list failed: {e}");
                    s.consoles = merge(&[], &devices);
                    s.error = "Couldn't load your consoles. Check your connection and try again.".into();
                }
            }
        });
    }

    async fn wake(self: Arc<Self>, id: String) {
        let web = self.web.read().clone();
        let result = self
            .xbl
            .power(&web.uhs, &web.token, &id, PowerCommand::WakeUp)
            .await;
        match result {
            Ok(()) => {
                self.update(|s| {
                    s.status = "Wake sent. Your console may take up to 30 seconds.".into()
                });
                // Poll the power state a few times so the card updates on its own.
                for _ in 0..6 {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    let this = Arc::clone(&self);
                    this.refresh_quiet().await;
                    if self
                        .snapshot
                        .read()
                        .consoles
                        .iter()
                        .any(|c| c.server_id == id && c.is_on())
                    {
                        break;
                    }
                }
            }
            Err(e) => {
                tracing::warn!(target: LOG, "wake failed: {e}");
                self.update(|s| {
                    s.error = "Couldn't wake the console. Make sure Remote features and Sleep power mode are on.".into();
                });
            }
        }
        self.update(|s| {
            s.waking = None;
        });
    }

    async fn refresh_quiet(self: Arc<Self>) {
        if !self.snapshot.read().loading {
            self.update(|s| s.loading = true);
            self.refresh().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(id: &str, name: &str, power: &str) -> RemoteConsole {
        RemoteConsole {
            device_name: name.into(),
            server_id: id.into(),
            power_state: power.into(),
            console_type: "XboxSeriesX".into(),
            ..RemoteConsole::default()
        }
    }

    #[test]
    fn merge_prefers_smartglass_power_state() {
        let devices = vec![XboxDevice {
            id: "f400".into(),
            name: "Living room".into(),
            power_state: "ConnectedStandby".into(),
            remote_management_enabled: true,
            ..XboxDevice::default()
        }];
        let merged = merge(&[home("F400", "Living room", "On")], &devices);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].power_state, "ConnectedStandby");
        assert!(merged[0].can_wake);
        assert!(merged[0].remote_play);
        assert_eq!(merged[0].type_label(), "Xbox Series X");
        assert_eq!(merged[0].status_label(), "Sleeping");
    }

    #[test]
    fn smartglass_only_consoles_are_not_streamable() {
        let devices = vec![XboxDevice {
            id: "X1".into(),
            name: "Bedroom".into(),
            power_state: "Off".into(),
            ..XboxDevice::default()
        }];
        let merged = merge(&[], &devices);
        assert_eq!(merged.len(), 1);
        assert!(!merged[0].remote_play);
        assert!(!merged[0].can_wake);
    }

    #[test]
    fn missing_power_state_is_unknown() {
        let merged = merge(&[home("A", "Den", "")], &[]);
        assert_eq!(merged[0].power_state, "Unknown");
        assert_eq!(merged[0].status_label(), "Status unknown");
        assert!(!merged[0].can_wake);
    }
}
