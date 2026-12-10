//! NexusOS: Xbox Live web APIs used by the dashboard.
//!
//! All requests use the `http://xboxlive.com` XSTS token ("web token") that
//! [`crate::auth::MicrosoftAuthService::exchange_for_stream_tokens`] already obtains,
//! sent as `Authorization: XBL3.0 x=<uhs>;<token>`.
//!
//! * Profile (gamertag, gamerpic): `profile.xboxlive.com/users/me/profile/settings`.
//! * Console list with power state: `xccs.xboxlive.com/lists/devices`.
//! * Console power commands (wake / turn off): `xccs.xboxlive.com/commands`, the
//!   SmartGlass "Remote Management" skill the Xbox app uses. The console must have
//!   "Remote features" enabled and the "Sleep" power mode for wake to work.
//! * Games installed on a console: `xccs.xboxlive.com/lists/installedApps`, and
//!   starting one remotely (the same `/commands` skill, `Shell` / `ActivationRequest`).
//!
//! These are unofficial service endpoints (documented in docs/STREAMING_PROTOCOLS.md);
//! they authenticate as the signed-in user and never bypass any entitlement.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::transport::{HttpRequest, HttpResponse, HttpTransport};
use crate::{Error, Result};

const LOG: &str = "XboxLive";
pub const PROFILE_URL: &str = "https://profile.xboxlive.com/users/me/profile/settings?settings=Gamertag,GameDisplayPicRaw,GameDisplayName";
pub const DEVICES_URL: &str =
    "https://xccs.xboxlive.com/lists/devices?queryCurrentDevice=false&includeStorageDevices=true";
pub const COMMANDS_URL: &str = "https://xccs.xboxlive.com/commands";
pub const INSTALLED_URL: &str = "https://xccs.xboxlive.com/lists/installedApps";

/// A game or app installed on a console.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledApp {
    /// Microsoft Store product id (used to launch it and to look up its art).
    pub product_id: String,
    /// Xbox title id, in decimal.
    pub title_id: String,
    pub name: String,
    pub is_game: bool,
    /// When it was last played (ISO 8601), if the console reports it.
    pub last_active: String,
}

/// The signed-in user's public profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct XboxProfile {
    pub xuid: String,
    pub gamertag: String,
    pub display_name: String,
    pub gamerpic_url: String,
}

/// A console registered to the account, as SmartGlass reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct XboxDevice {
    pub id: String,
    pub name: String,
    pub console_type: String,
    /// `On`, `ConnectedStandby`, `Off`, `Unknown` …
    pub power_state: String,
    pub remote_management_enabled: bool,
    pub console_streaming_enabled: bool,
}

impl XboxDevice {
    pub fn is_on(&self) -> bool {
        self.power_state.eq_ignore_ascii_case("On")
    }
    /// Sleeping consoles in "Sleep"/instant-on mode can be woken remotely.
    pub fn can_wake(&self) -> bool {
        self.remote_management_enabled && self.power_state.eq_ignore_ascii_case("ConnectedStandby")
    }
}

/// A SmartGlass power command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerCommand {
    WakeUp,
    TurnOff,
}

impl PowerCommand {
    fn name(self) -> &'static str {
        match self {
            PowerCommand::WakeUp => "WakeUp",
            PowerCommand::TurnOff => "TurnOff",
        }
    }
}

/// Xbox Live web API client.
pub struct XboxLiveClient {
    transport: Arc<dyn HttpTransport>,
}

impl XboxLiveClient {
    pub fn new(transport: Arc<dyn HttpTransport>) -> Self {
        Self { transport }
    }

    fn auth_header(uhs: &str, token: &str) -> String {
        format!("XBL3.0 x={uhs};{token}")
    }

    /// `XBL3.0` authorization for the web token (shared with [`crate::social`]).
    pub(crate) fn xbl_auth(uhs: &str, token: &str) -> String {
        Self::auth_header(uhs, token)
    }

    /// [`Self::send`] for sibling modules.
    pub(crate) async fn send_checked(&self, request: HttpRequest) -> Result<HttpResponse> {
        self.send(request).await
    }

    async fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
        let response = self.transport.send(request).await?;
        if !response.is_success() {
            // The body may echo identifiers; only the status is surfaced.
            return Err(Error::Status {
                status: response.status,
                body: String::new(),
            });
        }
        Ok(response)
    }

    /// Gamertag, display name and gamerpic of the signed-in user.
    pub async fn profile(&self, uhs: &str, token: &str) -> Result<XboxProfile> {
        if token.is_empty() {
            return Err(Error::Auth("Xbox Live web token unavailable".into()));
        }
        let response = self
            .send(HttpRequest {
                method: "GET".into(),
                url: PROFILE_URL.into(),
                headers: vec![
                    ("Authorization".into(), Self::auth_header(uhs, token)),
                    ("x-xbl-contract-version".into(), "3".into()),
                    ("Accept".into(), "application/json".into()),
                    ("Accept-Language".into(), "en-US".into()),
                ],
                ..HttpRequest::default()
            })
            .await?;
        let value: Value = serde_json::from_slice(&response.body)?;
        Ok(parse_profile(&value))
    }

    /// Consoles registered to the account with their power state.
    pub async fn devices(&self, uhs: &str, token: &str) -> Result<Vec<XboxDevice>> {
        if token.is_empty() {
            return Err(Error::Auth("Xbox Live web token unavailable".into()));
        }
        let response = self
            .send(HttpRequest {
                method: "GET".into(),
                url: DEVICES_URL.into(),
                headers: smartglass_headers(uhs, token),
                ..HttpRequest::default()
            })
            .await?;
        let value: Value = serde_json::from_slice(&response.body)?;
        Ok(parse_devices(&value))
    }

    /// Games and apps installed on `console_id` (the console reports this while it is
    /// on or asleep with Remote features enabled).
    pub async fn installed_apps(
        &self,
        uhs: &str,
        token: &str,
        console_id: &str,
    ) -> Result<Vec<InstalledApp>> {
        if token.is_empty() {
            return Err(Error::Auth("Xbox Live web token unavailable".into()));
        }
        let response = self
            .send(HttpRequest {
                method: "GET".into(),
                url: format!("{INSTALLED_URL}?deviceId={console_id}"),
                headers: smartglass_headers(uhs, token),
                ..HttpRequest::default()
            })
            .await?;
        let value: Value = serde_json::from_slice(&response.body)?;
        Ok(parse_installed(&value))
    }

    /// Starts the game `product_id` on `console_id` (it must be installed there).
    pub async fn launch(
        &self,
        uhs: &str,
        token: &str,
        console_id: &str,
        product_id: &str,
    ) -> Result<()> {
        if token.is_empty() {
            return Err(Error::Auth("Xbox Live web token unavailable".into()));
        }
        let body = launch_body(console_id, product_id, &uuid::Uuid::new_v4().to_string());
        tracing::info!(target: LOG, "console launch command");
        self.post_command(uhs, token, &body).await
    }

    async fn post_command(&self, uhs: &str, token: &str, body: &Value) -> Result<()> {
        let response = self
            .send(HttpRequest {
                method: "POST".into(),
                url: COMMANDS_URL.into(),
                headers: {
                    let mut h = smartglass_headers(uhs, token);
                    h.push(("Content-Type".into(), "application/json".into()));
                    h
                },
                body: body.to_string().into_bytes(),
                ..HttpRequest::default()
            })
            .await?;
        let reply: Value = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
        match command_error(&reply) {
            None => Ok(()),
            Some(code) => {
                tracing::warn!(target: LOG, code, "console command refused");
                Err(Error::Other(format!(
                    "the console refused the command ({code})"
                )))
            }
        }
    }

    /// Sends a power command to `console_id`.
    pub async fn power(
        &self,
        uhs: &str,
        token: &str,
        console_id: &str,
        command: PowerCommand,
    ) -> Result<()> {
        if token.is_empty() {
            return Err(Error::Auth("Xbox Live web token unavailable".into()));
        }
        let body = command_body(console_id, command, &uuid::Uuid::new_v4().to_string());
        tracing::info!(target: LOG, command = command.name(), "console power command");
        self.post_command(uhs, token, &body).await
    }
}

fn smartglass_headers(uhs: &str, token: &str) -> Vec<(String, String)> {
    vec![
        (
            "Authorization".into(),
            XboxLiveClient::auth_header(uhs, token),
        ),
        ("Accept-Language".into(), "en-US".into()),
        ("skillplatform".into(), "RemoteManagement".into()),
        ("x-xbl-contract-version".into(), "4".into()),
        ("x-xbl-client-name".into(), "XboxApp".into()),
        ("x-xbl-client-type".into(), "UWA".into()),
        ("x-xbl-client-version".into(), "39.39.22001.0".into()),
    ]
}

/// The `/commands` body.
pub fn command_body(console_id: &str, command: PowerCommand, session_id: &str) -> Value {
    json!({
        "destination": "Xbox",
        "type": "Power",
        "command": command.name(),
        "sessionId": session_id,
        "sourceId": "com.microsoft.smartglass",
        "parameters": [],
        "linkedXboxId": console_id,
    })
}

/// The `/commands` body that starts a game on the console.
/// The `status.errorCode` of a `/commands` reply when it isn't `OK` (an HTTP 200 can
/// still carry a refusal, e.g. the console is off or remote features are disabled).
/// Only short alphanumeric codes are returned, never other reply text.
pub fn command_error(reply: &Value) -> Option<String> {
    let code = reply["status"]["errorCode"].as_str()?;
    if code.eq_ignore_ascii_case("OK") {
        return None;
    }
    let safe: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(48)
        .collect();
    Some(if safe.is_empty() {
        "unknown".into()
    } else {
        safe
    })
}

pub fn launch_body(console_id: &str, product_id: &str, session_id: &str) -> Value {
    json!({
        "destination": "Xbox",
        "type": "Shell",
        "command": "ActivationRequest",
        "sessionId": session_id,
        "sourceId": "com.microsoft.smartglass",
        "parameters": [{ "oneStoreProductId": product_id }],
        "linkedXboxId": console_id,
    })
}

/// `lists/installedApps`: games first (most recently played first), then apps.
/// Entries without a store product id can't be launched and are left out.
pub fn parse_installed(value: &Value) -> Vec<InstalledApp> {
    let mut apps: Vec<InstalledApp> = value["result"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    let product_id = a["oneStoreProductId"].as_str().unwrap_or_default();
                    if product_id.is_empty() {
                        return None;
                    }
                    let title_id = match &a["titleId"] {
                        Value::Number(n) => n.to_string(),
                        Value::String(s) => s.clone(),
                        _ => String::new(),
                    };
                    Some(InstalledApp {
                        product_id: product_id.to_owned(),
                        title_id,
                        name: a["name"].as_str().unwrap_or_default().to_owned(),
                        is_game: a["isGame"]
                            .as_bool()
                            .unwrap_or_else(|| a["contentType"].as_str() == Some("Game")),
                        last_active: a["lastActiveTime"].as_str().unwrap_or_default().to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    apps.sort_by(|a, b| {
        b.is_game
            .cmp(&a.is_game)
            .then_with(|| b.last_active.cmp(&a.last_active))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    apps.dedup_by(|a, b| a.product_id == b.product_id);
    apps
}

pub fn parse_profile(value: &Value) -> XboxProfile {
    let user = &value["profileUsers"][0];
    let mut profile = XboxProfile {
        xuid: user["id"].as_str().unwrap_or_default().to_owned(),
        ..XboxProfile::default()
    };
    if let Some(settings) = user["settings"].as_array() {
        for setting in settings {
            let v = setting["value"].as_str().unwrap_or_default().to_owned();
            match setting["id"].as_str().unwrap_or_default() {
                "Gamertag" => profile.gamertag = v,
                "GameDisplayName" => profile.display_name = v,
                "GameDisplayPicRaw" => profile.gamerpic_url = v,
                _ => {}
            }
        }
    }
    profile
}

pub fn parse_devices(value: &Value) -> Vec<XboxDevice> {
    value["result"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|d| XboxDevice {
                    id: d["id"].as_str().unwrap_or_default().to_owned(),
                    name: d["name"].as_str().unwrap_or_default().to_owned(),
                    console_type: d["consoleType"].as_str().unwrap_or_default().to_owned(),
                    power_state: d["powerState"].as_str().unwrap_or("Unknown").to_owned(),
                    remote_management_enabled: d["remoteManagementEnabled"]
                        .as_bool()
                        .unwrap_or(false),
                    console_streaming_enabled: d["consoleStreamingEnabled"]
                        .as_bool()
                        .unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::FakeTransport;

    #[test]
    fn parses_profile_settings() {
        let v: Value = serde_json::from_str(
            r#"{"profileUsers":[{"id":"123","settings":[
                {"id":"Gamertag","value":"Player One"},
                {"id":"GameDisplayPicRaw","value":"https://images.example/pic.png"},
                {"id":"GameDisplayName","value":"P1"}]}]}"#,
        )
        .unwrap();
        let p = parse_profile(&v);
        assert_eq!(p.xuid, "123");
        assert_eq!(p.gamertag, "Player One");
        assert_eq!(p.display_name, "P1");
        assert_eq!(p.gamerpic_url, "https://images.example/pic.png");
    }

    #[test]
    fn malformed_profile_is_empty() {
        assert_eq!(parse_profile(&json!({})), XboxProfile::default());
    }

    #[test]
    fn parses_devices_and_wake_rules() {
        let v: Value = serde_json::from_str(
            r#"{"result":[
              {"id":"F4000","name":"Living Room","consoleType":"XboxSeriesX","powerState":"ConnectedStandby","remoteManagementEnabled":true,"consoleStreamingEnabled":true},
              {"id":"F4001","name":"Den","consoleType":"XboxOne","powerState":"On","remoteManagementEnabled":false}
            ]}"#,
        )
        .unwrap();
        let d = parse_devices(&v);
        assert_eq!(d.len(), 2);
        assert!(d[0].can_wake());
        assert!(!d[0].is_on());
        assert!(d[1].is_on());
        assert!(!d[1].can_wake());
        assert!(!d[1].console_streaming_enabled);
    }

    #[test]
    fn parses_installed_games_first() {
        let v: Value = serde_json::from_str(
            r#"{"result":[
              {"oneStoreProductId":"9APP","titleId":1,"name":"Media Player","isGame":false,"lastActiveTime":"2026-12-01T00:00:00Z"},
              {"oneStoreProductId":"9OLD","titleId":"22","name":"Old Game","isGame":true,"lastActiveTime":"2026-01-01T00:00:00Z"},
              {"oneStoreProductId":"9NEW","titleId":333,"name":"New Game","contentType":"Game","lastActiveTime":"2026-12-09T00:00:00Z"},
              {"oneStoreProductId":null,"titleId":4,"name":"System thing","isGame":false}
            ]}"#,
        )
        .unwrap();
        let apps = parse_installed(&v);
        let ids: Vec<&str> = apps.iter().map(|a| a.product_id.as_str()).collect();
        assert_eq!(ids, ["9NEW", "9OLD", "9APP"]);
        assert_eq!(apps[0].title_id, "333");
        assert_eq!(apps[1].title_id, "22");
        assert!(apps[0].is_game && !apps[2].is_game);
    }

    #[test]
    fn command_errors_come_from_the_reply_status() {
        assert_eq!(command_error(&json!({"status": {"errorCode": "OK"}})), None);
        assert_eq!(command_error(&json!({})), None);
        assert_eq!(
            command_error(&json!({"status": {"errorCode": "TitleNotFound", "errorMessage": "x"}})),
            Some("TitleNotFound".into())
        );
        assert_eq!(
            command_error(&json!({"status": {"errorCode": "a b<c>"}})),
            Some("abc".into())
        );
    }

    #[test]
    fn launch_body_shape() {
        let b = launch_body("F4000", "9NXYZ", "S");
        assert_eq!(b["type"], "Shell");
        assert_eq!(b["command"], "ActivationRequest");
        assert_eq!(b["parameters"][0]["oneStoreProductId"], "9NXYZ");
        assert_eq!(b["linkedXboxId"], "F4000");
    }

    #[test]
    fn command_body_shape() {
        let b = command_body("F4000", PowerCommand::WakeUp, "S");
        assert_eq!(b["type"], "Power");
        assert_eq!(b["command"], "WakeUp");
        assert_eq!(b["linkedXboxId"], "F4000");
        assert_eq!(b["sourceId"], "com.microsoft.smartglass");
    }

    #[tokio::test]
    async fn power_posts_with_xbl_auth() {
        let fake = Arc::new(FakeTransport::new());
        fake.enqueue_json("xccs.xboxlive.com/commands", r#"{"result":"ok"}"#, 200);
        let client = XboxLiveClient::new(fake.clone());
        client
            .power("UHS", "TOKEN", "F4000", PowerCommand::WakeUp)
            .await
            .unwrap();
        let req = &fake.requests()[0];
        assert_eq!(req.method, "POST");
        assert!(
            req.headers
                .iter()
                .any(|(k, v)| k == "Authorization" && v == "XBL3.0 x=UHS;TOKEN")
        );
    }

    #[tokio::test]
    async fn missing_token_is_auth_error() {
        let client = XboxLiveClient::new(Arc::new(FakeTransport::new()));
        assert!(matches!(client.devices("", "").await, Err(Error::Auth(_))));
    }

    #[tokio::test]
    async fn http_error_hides_body() {
        let fake = Arc::new(FakeTransport::new());
        fake.enqueue_json("profile.xboxlive.com", r#"{"secret":"x"}"#, 401);
        let client = XboxLiveClient::new(fake);
        match client.profile("U", "T").await {
            Err(Error::Status { status, body }) => {
                assert_eq!(status, 401);
                assert!(body.is_empty());
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
