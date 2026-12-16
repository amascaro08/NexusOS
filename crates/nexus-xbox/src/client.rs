//! Port of qt/src/xcloud/XCloudApiClient.{h,cpp} (`XCloudApiClient`).
//!
//! HTTP client for the xCloud/xHome streaming APIs: console discovery, the
//! title library, session start/state/wait-time, the SDP and ICE signaling
//! exchanges with their polling loops, MSAL auth, keepalive and session
//! teardown. Mirrors xbox-xcloud-player's `apiclient.ts` plus the pieces the
//! Qt app added. The Game Pass catalog client lives in [`crate::catalog`].
//!
//! Differences from the C++:
//! - `QFuture<Result<T>>` becomes `async fn -> Result<T>`; the hand-rolled
//!   `QTimer::singleShot` polling loops are plain `loop { tokio::time::sleep }`.
//!   Attempt counts and intervals are passed as a [`PollPolicy`] so tests can
//!   use a 1 ms interval.
//! - Credentials and preferences live behind a `Mutex` so one client can be
//!   shared (`Arc<XCloudApiClient>`) between the session, the keepalive task
//!   and the UI.
//! - A transport failure propagates as the transport's `Error::Http`/`Timeout`;
//!   a non-2xx status becomes `Error::Status { status, body }`; signaling error
//!   envelopes and malformed ICE payloads become `Error::Other` with the C++
//!   message text.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use nexus_proto::models::{
    ConsoleListResponse, IceCandidatePayload, StreamSessionStartResponse, StreamStateResponse,
    WaitTimeResponse, XCloudTitlesResponse, dedupe_ice_candidates,
    is_preferred_outbound_ice_candidate, make_sdp_offer_body, make_start_stream_body,
    normalize_outbound_ice_candidate, sort_ice_candidates,
};
use nexus_proto::preferences::{StreamKind, StreamPreferences, make_device_info, stream_kind_name};
use serde_json::Value;

use crate::transport::{Headers, HttpRequest, HttpResponse, HttpTransport};
use crate::{Error, Result};

const LOG: &str = "XCloudAPI";

/// Default `getCloudTitlesMru(limit = 25)`.
pub const DEFAULT_MRU_LIMIT: u32 = 25;

/// Legacy defaults are retained; native xHome retries can match the current web client.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum IceExchangeMode {
    #[default]
    LegacyPreferredFamily,
    BrowserCompatible,
}

/// Attempt count and delay between polls of the `/sdp` and `/ice` endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PollPolicy {
    pub max_attempts: u32,
    pub interval: Duration,
}

impl PollPolicy {
    /// `sendSdpOffer(maxAttempts = 60, pollIntervalMs = 500)`.
    pub const SDP: PollPolicy = PollPolicy {
        max_attempts: 60,
        interval: Duration::from_millis(500),
    };

    /// `sendIceCandidates(maxAttempts = 30, pollIntervalMs = 1000)`.
    pub const ICE: PollPolicy = PollPolicy {
        max_attempts: 30,
        interval: Duration::from_millis(1000),
    };

    pub const fn new(max_attempts: u32, interval: Duration) -> Self {
        Self {
            max_attempts,
            interval,
        }
    }

    /// Delay before poll number `attempt` (from 0); see [`ramped_delay`].
    pub fn delay(&self, attempt: u32) -> Duration {
        ramped_delay(self.interval, attempt)
    }
}

/// Polls that come early, before the regular interval applies. They are extra: they
/// don't count against `max_attempts`, so a policy never gives up sooner than before.
pub const RAMP_POLLS: u32 = 6;

/// NexusOS: the delay before poll number `attempt` (from 0) of something expected
/// soon. The first four polls come a quarter-interval apart and the next two at half,
/// then every `interval` — so an answer that is ready after 300 ms is seen at ~300 ms
/// rather than a full interval later. That is a handful of extra small GETs per
/// connection step, at most.
pub fn ramped_delay(interval: Duration, attempt: u32) -> Duration {
    match attempt {
        0..4 => interval / 4,
        4..RAMP_POLLS => interval / 2,
        _ => interval,
    }
}

#[derive(Debug, Clone, Default)]
struct Credentials {
    base_host: String,
    gs_token: String,
    preferences: StreamPreferences,
    /// Cached `X-MS-Device-Info` built from preferences at credential update time.
    device_info: String,
}

/// HTTP client for the xCloud/xHome streaming surface.
pub struct XCloudApiClient {
    transport: Arc<dyn HttpTransport>,
    credentials: Mutex<Credentials>,
    home_auth: Option<Arc<crate::auth::MicrosoftAuthService>>,
    recovery: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for XCloudApiClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let credentials = self.lock();
        f.debug_struct("XCloudApiClient")
            .field("base_host", &credentials.base_host)
            .field("preferences", &credentials.preferences)
            .finish_non_exhaustive()
    }
}

impl XCloudApiClient {
    pub fn new(transport: Arc<dyn HttpTransport>) -> Self {
        Self {
            transport,
            credentials: Mutex::new(Credentials::default()),
            home_auth: None,
            recovery: tokio::sync::Mutex::new(()),
        }
    }

    /// xHome-only recovery; cloud clients retain their existing offering selection.
    pub fn with_home_auth(mut self, auth: Arc<crate::auth::MicrosoftAuthService>) -> Self {
        self.home_auth = Some(auth);
        self
    }

    fn lock(&self) -> MutexGuard<'_, Credentials> {
        self.credentials
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// `updateCredentials`: stores the regional host (trailing slashes removed)
    /// and the GSSV token, and refreshes the cached device-info header.
    pub fn update_credentials(&self, base_host: &str, gs_token: &str) {
        let mut credentials = self.lock();
        credentials.base_host = base_host.trim_end_matches('/').to_owned();
        credentials.gs_token = gs_token.to_owned();
        credentials.device_info = device_info_for(&credentials.preferences);
    }

    pub fn base_host(&self) -> String {
        self.lock().base_host.clone()
    }

    pub fn gs_token(&self) -> String {
        self.lock().gs_token.clone()
    }

    pub fn set_preferences(&self, preferences: &StreamPreferences) {
        let mut credentials = self.lock();
        credentials.preferences = preferences.clone();
        credentials.device_info = device_info_for(&credentials.preferences);
    }

    pub fn preferences(&self) -> StreamPreferences {
        self.lock().preferences.clone()
    }

    /// `authHeaders`: the header set every streaming-API request carries.
    pub fn auth_headers(&self) -> Headers {
        let credentials = self.lock();
        let device_info = if credentials.device_info.is_empty() {
            device_info_for(&credentials.preferences)
        } else {
            credentials.device_info.clone()
        };
        vec![
            ("Accept".to_owned(), "application/json".to_owned()),
            ("Content-Type".to_owned(), "application/json".to_owned()),
            ("X-Gssv-Client".to_owned(), "XboxComBrowser".to_owned()),
            ("X-MS-Device-Info".to_owned(), device_info),
            (
                "Authorization".to_owned(),
                format!("Bearer {}", credentials.gs_token),
            ),
        ]
    }

    /// `authorizedRequest`: `method` on `base_host + path` with the auth headers
    /// (or the slimmer `Accept`/`Authorization` pair the library endpoints get).
    async fn authorized_request(
        &self,
        method: &str,
        path: &str,
        body: Vec<u8>,
        library_style_headers: bool,
    ) -> Result<HttpResponse> {
        let (response, rejected, original_host) = self
            .request_once(method, path, body.clone(), library_style_headers, None)
            .await?;
        if response.status != 401 || rejected.is_empty() || self.home_auth.is_none() {
            return Ok(response);
        }
        let _recovery = self.recovery.lock().await;
        // A simultaneous request can finish recovery while this one waits.
        if self.gs_token() == rejected {
            let auth = self.home_auth.as_ref().expect("checked above");
            let tokens = auth.renew_rejected_home_token(&rejected).await.map_err(|_| {
                Error::Auth("Xbox rejected the Remote Play login and it could not be renewed. Check your connection, then sign out and sign in again if this continues.".into())
            })?;
            if tokens.xhome_token.is_empty() || tokens.xhome_host.is_empty() {
                return Err(Error::Auth(
                    "Remote Play login is unavailable. Sign out and sign in again.".into(),
                ));
            }
            // Sign-out may have cleared the client while renewal was in flight.
            if self.gs_token().is_empty() {
                return Err(Error::Auth("Remote Play sign-in was cancelled.".into()));
            }
            let existing_session = path.contains("/sessions/") && !path.ends_with("/play");
            let host = if existing_session {
                &original_host
            } else {
                &tokens.xhome_host
            };
            self.update_credentials(host, &tokens.xhome_token);
            tracing::info!(target: LOG, "Renewed rejected Remote Play credentials; retrying request once");
        }
        if self.gs_token().is_empty() {
            return Err(Error::Auth("Remote Play sign-in was cancelled.".into()));
        }
        // Never recursively recover: a second 401 must reach the caller.
        // An existing session belongs to its original regional host, even if renewal
        // selected a different default region. New /play requests use the new host.
        let host = (path.contains("/sessions/") && !path.ends_with("/play"))
            .then_some(original_host.as_str());
        let (response, _, _) = self
            .request_once(method, path, body, library_style_headers, host)
            .await?;
        if response.status == 401 {
            return Err(Error::Auth("Xbox still rejected the Remote Play login after renewal. Sign out and sign in again.".into()));
        }
        Ok(response)
    }

    async fn request_once(
        &self,
        method: &str,
        path: &str,
        body: Vec<u8>,
        library_style_headers: bool,
        host: Option<&str>,
    ) -> Result<(HttpResponse, String, String)> {
        let (url, headers, token, base_host) = {
            let credentials = self.lock();
            let base_host = host.unwrap_or(&credentials.base_host).to_owned();
            let token = credentials.gs_token.clone();
            let url = format!("{base_host}{path}");
            let headers = if library_style_headers {
                vec![
                    ("Accept".to_owned(), "application/json".to_owned()),
                    (
                        "Authorization".to_owned(),
                        format!("Bearer {}", credentials.gs_token),
                    ),
                ]
            } else {
                vec![
                    ("Accept".to_owned(), "application/json".to_owned()),
                    ("Content-Type".to_owned(), "application/json".to_owned()),
                    ("X-Gssv-Client".to_owned(), "XboxComBrowser".to_owned()),
                    (
                        "X-MS-Device-Info".to_owned(),
                        if credentials.device_info.is_empty() {
                            device_info_for(&credentials.preferences)
                        } else {
                            credentials.device_info.clone()
                        },
                    ),
                    ("Authorization".to_owned(), format!("Bearer {token}")),
                ]
            };
            (url, headers, token, base_host)
        };
        let response = self
            .transport
            .send(HttpRequest {
                method: method.to_owned(),
                url,
                headers,
                body,
                ..HttpRequest::default()
            })
            .await?;
        Ok((response, token, base_host))
    }

    // ------------------------------------------------------------------
    // Console discovery (home streaming).

    /// `GET /v6/servers/home`.
    pub async fn get_consoles(&self) -> Result<ConsoleListResponse> {
        let response = self
            .authorized_request("GET", "/v6/servers/home", Vec::new(), false)
            .await?;
        let object = success_json(&response)?;
        Ok(ConsoleListResponse::from_json(&object))
    }

    // ------------------------------------------------------------------
    // Library.

    /// `GET /v2/titles`.
    pub async fn get_cloud_titles(&self) -> Result<XCloudTitlesResponse> {
        let response = self
            .authorized_request("GET", "/v2/titles", Vec::new(), true)
            .await?;
        let object = success_json(&response)?;
        Ok(XCloudTitlesResponse::from_json(&object))
    }

    /// `GET /v2/titles/mru?mr=<limit>`: most recently used titles.
    pub async fn get_cloud_titles_mru(&self, limit: u32) -> Result<XCloudTitlesResponse> {
        let path = format!("/v2/titles/mru?mr={limit}");
        let response = self
            .authorized_request("GET", &path, Vec::new(), true)
            .await?;
        let object = success_json(&response)?;
        Ok(XCloudTitlesResponse::from_json(&object))
    }

    /// `POST /v2/titles/inputconfigs`: the official touch layouts (`supportedTabs`)
    /// and input types the service lists for these Xbox title ids (decimal, as
    /// the web player sends them). Returns the reply as parsed JSON.
    pub async fn get_input_configs(&self, xbox_title_ids: &[String]) -> Result<Value> {
        let body = serde_json::json!({
            "titleIds": xbox_title_ids,
            "titleIdType": "xboxTitleId",
        })
        .to_string();
        let response = self
            .authorized_request("POST", "/v2/titles/inputconfigs", body.into_bytes(), false)
            .await?;
        expect_success(&response)?;
        Ok(json_root(&response.body))
    }

    /// `GET /v1/sessions/tabs/<tabId>/download?noRedirect=true`: where to download
    /// an official touch layout bundle. The service answers with the address as
    /// plain text.
    pub async fn get_touch_bundle_url(&self, tab_id: &str) -> Result<String> {
        let safe: String = tab_id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .collect();
        let path = format!("/v1/sessions/tabs/{safe}/download?noRedirect=true");
        let response = self
            .authorized_request("GET", &path, Vec::new(), false)
            .await?;
        expect_success(&response)?;
        Ok(response.body_text().trim().trim_matches('"').to_owned())
    }

    // ------------------------------------------------------------------
    // Stream lifecycle.

    /// `POST /v5/sessions/<kind>/play`. Also adopts `preferences` for the
    /// device-info header of every later request.
    pub async fn start_stream(
        &self,
        kind: StreamKind,
        target_id: &str,
        preferences: &StreamPreferences,
    ) -> Result<StreamSessionStartResponse> {
        self.set_preferences(preferences);
        let path = format!("/v5/sessions/{}/play", stream_kind_name(kind));
        let body = make_start_stream_body(kind, target_id, preferences).to_string();
        tracing::info!(target: LOG, "startStream path={path} body={body}");

        let response = self
            .authorized_request("POST", &path, body.into_bytes(), false)
            .await?;
        let object = success_json(&response)?;
        Ok(StreamSessionStartResponse::from_json(&object))
    }

    /// `GET <sessionPath>/state`.
    pub async fn get_session_state(&self, session_path: &str) -> Result<StreamStateResponse> {
        let path = format!("{session_path}/state");
        let response = self
            .authorized_request("GET", &path, Vec::new(), false)
            .await?;
        let object = success_json(&response)?;
        Ok(StreamStateResponse::from_json(&object))
    }

    /// Optional xHome hints only: discard media keys and never expose raw response/errors.
    /// Duration and response limits also apply when the service lacks this endpoint.
    pub async fn session_traversal(
        &self,
        session_path: &str,
    ) -> Result<nexus_proto::traversal::SessionTraversal> {
        let request = HttpRequest {
            url: format!("{}{session_path}/configuration", self.base_host()),
            headers: self.auth_headers(),
            timeout: Duration::from_secs(2),
            response_limit: Some(64 * 1024),
            ..Default::default()
        };
        let response = tokio::time::timeout(Duration::from_secs(2), self.transport.send(request))
            .await
            .map_err(|_| Error::Other("Traversal configuration unavailable".into()))?
            .map_err(|_| Error::Other("Traversal configuration unavailable".into()))?;
        if response.status != 200 || response.body.len() > 64 * 1024 {
            return Err(Error::Other("Traversal configuration unavailable".into()));
        }
        let value = serde_json::from_slice::<Value>(&response.body)
            .map_err(|_| Error::Other("Traversal configuration unavailable".into()))?;
        Ok(nexus_proto::traversal::SessionTraversal::from_configuration(&value))
    }

    /// `GET <sessionPath>/waittime/<titleId>`. A 204, a 404 or an empty body
    /// means "no estimate" and yields the default response.
    pub async fn get_wait_time(
        &self,
        session_path: &str,
        title_id: &str,
    ) -> Result<WaitTimeResponse> {
        let path = format!("{session_path}/waittime/{title_id}");
        let response = self
            .authorized_request("GET", &path, Vec::new(), false)
            .await?;
        if response.status == 204 || response.status == 404 || response.body.is_empty() {
            return Ok(WaitTimeResponse::default());
        }
        let object = success_json(&response)?;
        Ok(WaitTimeResponse::from_json(&object))
    }

    // ------------------------------------------------------------------
    // Signaling.

    /// `sendSdpOffer`: posts the offer to `<sessionPath>/sdp` and, when the
    /// answer is not returned inline, polls `GET <sessionPath>/sdp` up to
    /// `policy.max_attempts` times, `policy.interval` apart.
    pub async fn send_sdp_offer(
        &self,
        session_path: &str,
        sdp: &str,
        policy: PollPolicy,
    ) -> Result<String> {
        let path = format!("{session_path}/sdp");
        let body = make_sdp_offer_body(sdp).to_string();

        let response = self
            .authorized_request("POST", &path, body.into_bytes(), false)
            .await?;
        if let Some(answer) = sdp_answer_from_response(&response)? {
            return Ok(answer);
        }

        // Poll until the server publishes the answer.
        let mut remaining = policy.max_attempts;
        let mut attempt = 0;
        loop {
            if remaining == 0 {
                return Err(Error::Timeout("Request timed out".to_owned()));
            }
            tokio::time::sleep(policy.delay(attempt)).await;
            let poll = self
                .authorized_request("GET", &path, Vec::new(), false)
                .await?;
            if let Some(answer) = sdp_answer_from_response(&poll)? {
                return Ok(answer);
            }
            if attempt >= RAMP_POLLS {
                remaining -= 1;
            }
            attempt += 1;
        }
    }

    /// `sendIceCandidates`: normalises, dedupes and sorts the local candidates,
    /// posts them in the official wire shape and polls `GET <sessionPath>/ice`
    /// for the remote candidates. Running out of attempts is not fatal and
    /// yields an empty list.
    pub async fn send_ice_candidates(
        &self,
        session_path: &str,
        candidates: &[IceCandidatePayload],
        prefer_ipv6: bool,
        policy: PollPolicy,
    ) -> Result<Vec<IceCandidatePayload>> {
        self.send_ice_candidates_with_mode(
            session_path,
            candidates,
            prefer_ipv6,
            IceExchangeMode::LegacyPreferredFamily,
            policy,
        )
        .await
    }

    pub async fn send_ice_candidates_with_mode(
        &self,
        session_path: &str,
        candidates: &[IceCandidatePayload],
        prefer_ipv6: bool,
        mode: IceExchangeMode,
        policy: PollPolicy,
    ) -> Result<Vec<IceCandidatePayload>> {
        // Normalise, dedupe, then prefer the family the caller asked for.
        let normalized: Vec<IceCandidatePayload> = candidates
            .iter()
            .filter_map(|candidate| {
                normalize_outbound_ice_candidate(&candidate.candidate).map(|line| {
                    IceCandidatePayload {
                        candidate: line,
                        ..candidate.clone()
                    }
                })
            })
            .collect();
        let deduped = dedupe_ice_candidates(&normalized);
        let sorted = sort_ice_candidates(&deduped, prefer_ipv6);
        let preferred: Vec<IceCandidatePayload> = sorted
            .iter()
            .filter(|candidate| {
                is_preferred_outbound_ice_candidate(&candidate.candidate, prefer_ipv6)
            })
            .cloned()
            .collect();
        // One address family only (IPv4 unless "Prefer IPv6"): offering both to an
        // Xbox console made it pick a pair that passed ICE checks but carried no media.
        let to_send = if mode == IceExchangeMode::BrowserCompatible || preferred.is_empty() {
            &sorted
        } else {
            &preferred
        };

        // Current public Xbox web client posts plural `candidates`, retaining all
        // gathered families and using a bare end marker. Preserve the working legacy
        // envelope by default; the orchestrator selects compatibility only on xHome retry.
        let mut wire: Vec<Value> = to_send
            .iter()
            .map(|candidate| Value::String(candidate.to_json().to_string()))
            .collect();
        let body = match mode {
            IceExchangeMode::BrowserCompatible => {
                wire.push(Value::String("a=end-of-candidates".into()));
                serde_json::json!({"candidates": wire})
            }
            IceExchangeMode::LegacyPreferredFamily => {
                wire.push(Value::String(serde_json::json!({"candidate":"a=end-of-candidates","sdpMid":"0","sdpMLineIndex":0}).to_string()));
                serde_json::json!({"messageType":"iceCandidate", "candidate":wire})
            }
        }.to_string();
        tracing::info!(target: LOG, ?mode, "ICE exchange mode");

        tracing::info!(
            target: LOG,
            "ICE exchange posting {} candidate(s) (normalized {} / gathered {})",
            to_send.len(),
            deduped.len(),
            candidates.len()
        );

        let path = format!("{session_path}/ice");
        self.authorized_request("POST", &path, body.into_bytes(), false)
            .await?;

        let max_attempts = policy.max_attempts;
        let mut remaining = max_attempts;
        let mut attempt = 0;
        loop {
            if remaining == 0 {
                // No remote candidates published; not fatal.
                return Ok(Vec::new());
            }
            tokio::time::sleep(policy.delay(attempt)).await;
            attempt += 1;
            let poll = self
                .authorized_request("GET", &path, Vec::new(), false)
                .await?;
            if poll.status == 204 || poll.body.is_empty() {
                if attempt > RAMP_POLLS {
                    remaining -= 1;
                }
                continue;
            }
            let root = json_root(&poll.body);
            if let Some((code, message)) = extract_signaling_error(&root) {
                return Err(Error::Other(format!("ICE server error {code}: {message}")));
            }
            let Some(remote) = extract_ice(&root) else {
                return Err(Error::Other(format!(
                    "Malformed ICE envelope: {}",
                    truncated_body(&poll.body, 256)
                )));
            };
            // Give a placeholder one extra poll to be replaced. Priority is
            // a preference, not proof of reachability: low-priority
            // candidates must still be tried instead of waiting 30s.
            let high_priority = has_high_priority_remote_candidate(&remote);
            tracing::info!(
                target: LOG,
                "ICE poll {}: HTTP {}, {} candidate(s), high priority: {}",
                attempt,
                poll.status,
                remote.len(),
                high_priority
            );
            if !remote.is_empty() && (high_priority || remaining < max_attempts || remaining <= 1) {
                return Ok(remote);
            }
            remaining -= 1;
        }
    }

    /// `POST <sessionPath>/connect` with the MSAL user token.
    pub async fn send_msal_auth(&self, session_path: &str, user_token: &str) -> Result<()> {
        let path = format!("{session_path}/connect");
        let body = serde_json::json!({ "userToken": user_token }).to_string();
        let response = self
            .authorized_request("POST", &path, body.into_bytes(), false)
            .await?;
        expect_success(&response).map(|_| ())
    }

    /// `POST <sessionPath>/keepalive`.
    pub async fn send_keepalive(&self, session_path: &str) -> Result<()> {
        let path = format!("{session_path}/keepalive");
        let response = self
            .authorized_request("POST", &path, b"{}".to_vec(), false)
            .await?;
        expect_success(&response).map(|_| ())
    }

    /// `DELETE <sessionPath>`. A failed delete is best effort (the session
    /// expires server side anyway), so only a transport failure is an error.
    pub async fn stop_session(&self, session_path: &str) -> Result<()> {
        self.authorized_request("DELETE", session_path, Vec::new(), false)
            .await?;
        Ok(())
    }

    /// `cleanupStaleSessions`: closes any sessions left on the account (the
    /// service allows only one). Mirrors green-nx's cleanup_stale_sessions;
    /// failures are ignored.
    pub async fn cleanup_stale_sessions(&self, platform: StreamKind) -> Result<()> {
        for raw in self.active_sessions(platform).await.unwrap_or_default() {
            let full = if raw.starts_with('/') {
                raw
            } else {
                format!("/{raw}")
            };
            let _ = self
                .authorized_request("DELETE", &full, Vec::new(), false)
                .await;
        }
        Ok(())
    }

    /// NexusOS: the account's active session paths (read-only); `None` when the
    /// lookup failed (a 404 means there is no active-session endpoint).
    pub async fn active_sessions(&self, platform: StreamKind) -> Option<Vec<String>> {
        let path = format!("/v5/sessions/{}/active", stream_kind_name(platform));
        match self
            .authorized_request("GET", &path, Vec::new(), false)
            .await
        {
            Ok(response) if response.is_success() => {
                let mut paths = Vec::new();
                collect_session_paths(&json_root(&response.body), &mut paths);
                Some(paths)
            }
            _ => None,
        }
    }
}

// ----------------------------------------------------------------------
// Helpers

fn device_info_for(preferences: &StreamPreferences) -> String {
    make_device_info(
        &preferences.locale,
        preferences.resolution,
        &preferences.os_name_override,
    )
}

/// `HTTP %1: %2` failure for a non-2xx response.
fn expect_success(response: &HttpResponse) -> Result<&HttpResponse> {
    if response.is_success() {
        Ok(response)
    } else {
        Err(Error::Status {
            status: response.status,
            body: response.body_text(),
        })
    }
}

/// `QJsonDocument::fromJson(body).object()` after the success check: a non-2xx
/// is an error; an empty, malformed or non-object body reads as an empty
/// object (and so as a default-constructed DTO), never as a parse error.
fn success_json(response: &HttpResponse) -> Result<Value> {
    expect_success(response)?;
    Ok(match serde_json::from_slice::<Value>(&response.body) {
        Ok(value @ Value::Object(_)) => value,
        _ => Value::Object(Default::default()),
    })
}

/// `QJsonDocument::fromJson` followed by the `isObject() ? object() : array()`
/// dance: a malformed or scalar document reads as an empty array.
fn json_root(body: &[u8]) -> Value {
    match serde_json::from_slice::<Value>(body) {
        Ok(value @ (Value::Object(_) | Value::Array(_))) => value,
        _ => Value::Array(Vec::new()),
    }
}

/// `QJsonDocument::fromJson(text)`: `None` when the document is null.
fn json_root_text(text: &str) -> Option<Value> {
    match serde_json::from_str::<Value>(text) {
        Ok(value @ (Value::Object(_) | Value::Array(_))) => Some(value),
        _ => None,
    }
}

fn str_field<'a>(object: &'a Value, key: &str) -> &'a str {
    object.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Evaluates one `/sdp` response: `Ok(Some(answer))` when it carries the SDP,
/// `Err` for a signaling error envelope, `Ok(None)` to keep polling.
fn sdp_answer_from_response(response: &HttpResponse) -> Result<Option<String>> {
    if response.status == 204 || response.body.is_empty() {
        return Ok(None);
    }
    let root = json_root(&response.body);
    if let Some((code, message)) = extract_signaling_error(&root) {
        return Err(Error::Other(format!("SDP server error {code}: {message}")));
    }
    Ok(extract_sdp(&root))
}

/// `extractSdp`: the answer may be inline (`{"sdp"}`), nested under
/// `exchangeResponse`, or a stringified JSON document holding either.
fn extract_sdp(value: &Value) -> Option<String> {
    match value {
        Value::Object(object) => {
            let sdp = str_field(value, "sdp");
            if !sdp.is_empty() {
                return Some(sdp.to_owned());
            }
            object.get("exchangeResponse").and_then(extract_sdp)
        }
        Value::String(text) => json_root_text(text).and_then(|root| extract_sdp(&root)),
        _ => None,
    }
}

/// `decodeCandidate`: the service returns candidates as objects or as
/// stringified JSON objects. Strips a leading "a=" and drops the
/// end-of-candidates sentinel and anything that is not a `candidate:` line.
fn decode_candidate(object: &Value) -> Option<IceCandidatePayload> {
    let mut candidate = str_field(object, "candidate").trim();
    if let Some(rest) = candidate.strip_prefix("a=") {
        candidate = rest;
    }
    if candidate.contains("end-of-candidates") {
        return None;
    }
    let candidate = candidate.trim();
    if !candidate.starts_with("candidate:") {
        return None;
    }
    let index = match object.get("sdpMLineIndex") {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|value| value as i64))
            .map(|value| value as i32)?,
        Some(Value::String(text)) => text.parse::<i32>().ok()?,
        _ => return None,
    };

    Some(IceCandidatePayload {
        candidate: candidate.to_owned(),
        sdp_mline_index: index,
        sdp_mid: object
            .get("sdpMid")
            .and_then(Value::as_str)
            .unwrap_or("0")
            .to_owned(),
        username_fragment: str_field(object, "usernameFragment").to_owned(),
    })
}

/// `candidateObjectFromValue`: entries may be objects or strings containing a JSON object.
fn candidate_object_from_value(value: &Value) -> Option<Value> {
    match value {
        Value::Object(_) => Some(value.clone()),
        Value::String(text) => match serde_json::from_str::<Value>(text) {
            Ok(object @ Value::Object(_)) => Some(object),
            _ => None,
        },
        _ => None,
    }
}

fn decode_candidate_array(array: &[Value]) -> Vec<IceCandidatePayload> {
    array
        .iter()
        // end-of-candidates and malformed entries are skipped
        .filter_map(candidate_object_from_value)
        .filter_map(|object| decode_candidate(&object))
        .collect()
}

/// `extractIce`: remote candidates arrive as a bare array, nested under
/// `exchangeResponse` / `iceCandidates` / `candidates` (possibly stringified),
/// or as a single candidate object. `None` means the envelope is unrecognised.
fn extract_ice(value: &Value) -> Option<Vec<IceCandidatePayload>> {
    match value {
        Value::Array(array) => Some(decode_candidate_array(array)),
        Value::Object(object) => {
            for key in ["exchangeResponse", "iceCandidates", "candidates"] {
                if let Some(nested) = object.get(key) {
                    return extract_ice(nested);
                }
            }
            decode_candidate(value).map(|single| vec![single])
        }
        Value::String(text) => json_root_text(text).and_then(|root| extract_ice(&root)),
        _ => None,
    }
}

/// `extractSignalingError`: `(code, message)` when the payload carries an
/// `errorDetails` envelope.
fn extract_signaling_error(value: &Value) -> Option<(String, String)> {
    if !value.is_object() {
        return None;
    }
    let details = value.get("errorDetails").unwrap_or(&Value::Null);
    let code = str_field(details, "code");
    let message = str_field(details, "message");
    if code.is_empty() && message.is_empty() {
        return None;
    }
    Some((code.to_owned(), message.to_owned()))
}

fn truncated_body(body: &[u8], max_chars: usize) -> String {
    let text = String::from_utf8_lossy(body);
    if text.chars().count() <= max_chars {
        text.into_owned()
    } else {
        let mut truncated: String = text.chars().take(max_chars).collect();
        truncated.push_str("...");
        truncated
    }
}

/// A high-priority candidate lets us skip the brief grace period for the
/// initial front-door candidate. Low priority alone does not imply unusable.
fn has_high_priority_remote_candidate(candidates: &[IceCandidatePayload]) -> bool {
    candidates.iter().any(|candidate| {
        candidate
            .candidate
            .split(' ')
            .filter(|part| !part.is_empty())
            .nth(3)
            .and_then(|priority| priority.parse::<u64>().ok())
            .is_some_and(|priority| priority > 1000)
    })
}

/// `collectPaths`: every `sessionPath`/`path` string anywhere in the response.
fn collect_session_paths(value: &Value, paths: &mut Vec<String>) {
    match value {
        Value::Array(array) => {
            for item in array {
                collect_session_paths(item, paths);
            }
        }
        Value::Object(object) => {
            for (key, item) in object {
                if (key == "sessionPath" || key == "path")
                    && let Value::String(path) = item
                {
                    paths.push(path.clone());
                }
                collect_session_paths(item, paths);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    //! Port of qt/tests/tst_xcloudapi.cpp (the `XCloudApiClient` cases;
    //! `catalogReleasesBatchCallback` lives in `catalog.rs`).
    use std::sync::Arc;

    use nexus_proto::models::{
        IceCandidatePayload, dedupe_ice_candidates, is_preferred_outbound_ice_candidate,
        make_sdp_offer_body, normalize_outbound_ice_candidate, sort_ice_candidates,
    };
    use nexus_proto::preferences::{
        StreamKind, StreamPreferences, StreamResolutionMode, make_device_info,
    };
    use serde_json::Value;

    use super::*;
    use crate::transport::{FakeTransport, Reply};

    fn client(transport: &Arc<FakeTransport>) -> XCloudApiClient {
        let client = XCloudApiClient::new(transport.clone());
        client.update_credentials("https://host", "GS");
        client
    }

    fn recovering_home(
        fake: &Arc<FakeTransport>,
    ) -> (XCloudApiClient, Arc<crate::token_store::MemoryTokenStore>) {
        use crate::token_store::TokenStore;
        let store = Arc::new(crate::token_store::MemoryTokenStore::default());
        store.save_refresh_token("REFRESH").unwrap();
        store
            .save_stream_tokens(&crate::auth::StreamTokens {
                xhome_token: "GS".into(),
                xhome_host: "https://host".into(),
                ..Default::default()
            })
            .unwrap();
        let auth = Arc::new(crate::auth::MicrosoftAuthService::new(
            fake.clone(),
            store.clone(),
        ));
        (client(fake).with_home_auth(auth), store)
    }

    fn queue_home_renewal(fake: &FakeTransport) {
        fake.enqueue_json(
            "oauth2/v2.0/token",
            r#"{"access_token":"MSA","refresh_token":"ROTATED"}"#,
            200,
        );
        fake.enqueue_json("user.auth.xboxlive.com", r#"{"Token":"USER"}"#, 200);
        fake.enqueue_json("xsts.auth.xboxlive.com", r#"{"Token":"WEB"}"#, 200);
        fake.enqueue_json("xsts.auth.xboxlive.com", r#"{"Token":"STREAM"}"#, 200);
        fake.enqueue_json("xhome.gssv", r#"{"gsToken":"NEW","offeringSettings":{"regions":[{"baseUri":"https://renewed","isDefault":true}]}}"#, 200);
        fake.enqueue_json("xgpuweb.gssv", r#"{"gsToken":"CLOUD"}"#, 200);
        fake.enqueue_json("xgpuwebf2p.gssv", r#"{"gsToken":"F2P"}"#, 200);
    }

    #[tokio::test]
    async fn input_configs_and_touch_bundle_url() {
        let fake = Arc::new(FakeTransport::new());
        let client = client(&fake);
        fake.enqueue_json(
            "/v2/titles/inputconfigs",
            r#"[{"supportedTabs":[{"id":"tab-1"}],"supportedInputTypes":["CustomTouchOverlay"]}]"#,
            200,
        );
        fake.enqueue_json("/download", "https://cdn.example/bundle.zip\n", 200);
        let configs = client
            .get_input_configs(&["1234".to_owned()])
            .await
            .unwrap();
        assert_eq!(configs[0]["supportedTabs"][0]["id"], "tab-1");
        let url = client.get_touch_bundle_url("tab-1").await.unwrap();
        assert_eq!(url, "https://cdn.example/bundle.zip");
        let requests = fake.requests();
        assert_eq!(requests[0].method, "POST");
        let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert_eq!(body["titleIds"][0], "1234");
        assert_eq!(body["titleIdType"], "xboxTitleId");
        assert_eq!(
            requests[1].url,
            "https://host/v1/sessions/tabs/tab-1/download?noRedirect=true"
        );
        assert_eq!(header(&requests[1].headers, "Authorization"), "Bearer GS");
    }

    #[tokio::test]
    async fn home_401_renews_and_replays_rejected_request_once() {
        use crate::token_store::TokenStore;
        let fake = Arc::new(FakeTransport::new());
        let (client, store) = recovering_home(&fake);
        fake.enqueue_json("/play", "{}", 401);
        queue_home_renewal(&fake);
        fake.enqueue_json(
            "/play",
            r#"{"sessionId":"S","sessionPath":"/v5/sessions/home/S"}"#,
            200,
        );
        client
            .start_stream(StreamKind::Home, "CONSOLE", &StreamPreferences::default())
            .await
            .unwrap();
        let requests = fake.requests();
        let play: Vec<_> = requests
            .iter()
            .filter(|r| r.url.ends_with("/play"))
            .collect();
        assert_eq!(play.len(), 2);
        assert_eq!(header(&play[0].headers, "Authorization"), "Bearer GS");
        assert_eq!(header(&play[1].headers, "Authorization"), "Bearer NEW");
        assert!(play[1].url.starts_with("https://renewed/"));
        assert_eq!(play[0].body, play[1].body);
        assert_eq!(store.load_refresh_token().unwrap(), "ROTATED");
    }

    #[tokio::test]
    async fn existing_session_keeps_regional_host_after_recovery() {
        let fake = Arc::new(FakeTransport::new());
        let (client, _) = recovering_home(&fake);
        fake.enqueue_json("/state", "{}", 401);
        queue_home_renewal(&fake);
        fake.enqueue_json("/state", r#"{"state":"Provisioned"}"#, 200);
        client
            .get_session_state("/v5/sessions/home/S")
            .await
            .unwrap();
        assert_eq!(client.base_host(), "https://host");
        for request in fake.requests().iter().filter(|r| r.url.ends_with("/state")) {
            assert!(request.url.starts_with("https://host/"));
        }
    }

    #[tokio::test]
    async fn repeated_401_stops_with_sign_in_guidance_and_no_loop() {
        let fake = Arc::new(FakeTransport::new());
        let (client, _) = recovering_home(&fake);
        fake.enqueue_json("/home", "{}", 401);
        queue_home_renewal(&fake);
        fake.enqueue_json("/home", r#"{"secret":"MUST_NOT_SURFACE"}"#, 401);
        let error = client.get_consoles().await.unwrap_err();
        assert!(matches!(error, Error::Auth(_)));
        assert!(error.to_string().contains("Sign out and sign in"));
        assert!(!error.to_string().contains("MUST_NOT_SURFACE"));
        assert_eq!(
            fake.requests()
                .iter()
                .filter(|r| r.url.contains("oauth2/v2.0/token"))
                .count(),
            1
        );
        assert_eq!(
            fake.requests()
                .iter()
                .filter(|r| r.url.ends_with("/home"))
                .count(),
            2
        );
    }

    #[tokio::test]
    async fn renewal_failure_preserves_saved_login_and_does_not_replay() {
        use crate::token_store::TokenStore;
        let fake = Arc::new(FakeTransport::new());
        let (client, store) = recovering_home(&fake);
        fake.enqueue_json("/home", "{}", 401);
        fake.enqueue_error("oauth2/v2.0/token", "private upstream details");
        let error = client.get_consoles().await.unwrap_err();
        assert!(matches!(error, Error::Auth(_)));
        assert!(!error.to_string().contains("private upstream"));
        assert_eq!(store.load_refresh_token().unwrap(), "REFRESH");
        assert_eq!(fake.request_count(), 2);
    }

    #[tokio::test]
    async fn newer_stored_home_token_is_reused_without_rotating_again() {
        use crate::token_store::TokenStore;
        let fake = Arc::new(FakeTransport::new());
        let (client, store) = recovering_home(&fake);
        let mut tokens = store.load_stream_tokens().unwrap();
        tokens.xhome_token = "ALREADY_RENEWED".into();
        store.save_stream_tokens(&tokens).unwrap();
        fake.enqueue_json("/home", "{}", 401);
        fake.enqueue_json("/home", r#"{"results":[]}"#, 200);
        client.get_consoles().await.unwrap();
        assert_eq!(fake.request_count(), 2);
        assert_eq!(
            header(&fake.requests()[1].headers, "Authorization"),
            "Bearer ALREADY_RENEWED"
        );
    }

    #[tokio::test]
    async fn concurrent_rejections_share_one_refresh_token_rotation() {
        let fake = Arc::new(FakeTransport::new());
        let (client, _) = recovering_home(&fake);
        queue_home_renewal(&fake);
        let auth = client.home_auth.as_ref().unwrap();
        let (a, b) = tokio::join!(
            auth.renew_rejected_home_token("GS"),
            auth.renew_rejected_home_token("GS")
        );
        assert_eq!(a.unwrap().xhome_token, "NEW");
        assert_eq!(b.unwrap().xhome_token, "NEW");
        assert_eq!(
            fake.requests()
                .iter()
                .filter(|r| r.url.contains("oauth2/v2.0/token"))
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn non_401_and_unconfigured_cloud_do_not_renew() {
        for status in [403, 500] {
            let fake = Arc::new(FakeTransport::new());
            let (client, _) = recovering_home(&fake);
            fake.enqueue_json("/home", "{}", status);
            assert!(
                matches!(client.get_consoles().await, Err(Error::Status { status: code, .. }) if code == status)
            );
            assert_eq!(fake.request_count(), 1);
        }
        let fake = Arc::new(FakeTransport::new());
        fake.enqueue_json("/titles", "{}", 401);
        assert!(matches!(
            client(&fake).get_cloud_titles().await,
            Err(Error::Status { status: 401, .. })
        ));
        assert_eq!(fake.request_count(), 1);
    }

    fn request_body(transport: &FakeTransport, url_part: &str) -> Vec<u8> {
        transport
            .requests()
            .into_iter()
            .find(|request| request.url.contains(url_part))
            .map(|request| request.body)
            .unwrap_or_default()
    }

    fn header<'a>(headers: &'a Headers, name: &str) -> &'a str {
        headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .unwrap_or("")
    }

    fn fast(max_attempts: u32) -> PollPolicy {
        PollPolicy::new(max_attempts, Duration::from_millis(1))
    }

    #[test]
    fn auth_headers_carry_device_info() {
        let transport = Arc::new(FakeTransport::new());
        let client = XCloudApiClient::new(transport);
        let preferences = StreamPreferences {
            resolution: StreamResolutionMode::P1080,
            ..StreamPreferences::default()
        };
        client.set_preferences(&preferences);
        client.update_credentials("https://westus.gssv-play-prod.xboxlive.com/", "GS");

        let headers = client.auth_headers();
        assert_eq!(header(&headers, "Authorization"), "Bearer GS");
        assert_eq!(header(&headers, "X-Gssv-Client"), "XboxComBrowser");
        assert_eq!(
            header(&headers, "X-MS-Device-Info"),
            make_device_info("en-US", StreamResolutionMode::P1080, "")
        );
        assert_eq!(
            client.base_host(),
            "https://westus.gssv-play-prod.xboxlive.com"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn traversal_is_bounded_optional_and_never_returns_raw_service_errors() {
        let http = Arc::new(FakeTransport::new());
        let api = client(&http);
        http.enqueue_json("/configuration", r#"{"serverDetails":{"stunServerAddresses":["stun:example.test:3478"],"srtp":{"key":"SECRET"}}}"#, 200);
        assert_eq!(
            api.session_traversal("/v5/sessions/home/ABC")
                .await
                .unwrap()
                .stun_servers,
            ["stun:example.test:3478"]
        );
        let req = http.requests().pop().unwrap();
        assert_eq!(req.response_limit, Some(65536));
        assert!(req.url.ends_with("/v5/sessions/home/ABC/configuration"));
        for body in ["SECRET".into(), "x".repeat(65537)] {
            http.enqueue_json("/configuration", &body, 200);
            let error = api
                .session_traversal("/v5/sessions/home/ABC")
                .await
                .err()
                .unwrap()
                .to_string();
            assert!(!error.contains("SECRET"));
        }
        http.enqueue_json("/configuration", "SECRET", 403);
        assert!(
            !api.session_traversal("/v5/sessions/home/ABC")
                .await
                .err()
                .unwrap()
                .to_string()
                .contains("SECRET")
        );
        http.enqueue_json_delayed("/configuration", "{}", 10000);
        let start = tokio::time::Instant::now();
        assert!(
            api.session_traversal("/v5/sessions/home/ABC")
                .await
                .is_err()
        );
        assert_eq!(start.elapsed(), Duration::from_secs(2));
    }

    #[tokio::test]
    async fn start_stream_body_matches_reference() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);

        transport.enqueue_json(
            "/v5/sessions/cloud/play",
            r#"{"sessionPath":"v5/sessions/cloud/ABC","sessionId":"ABC","state":"Provisioning"}"#,
            200,
        );

        let preferences = StreamPreferences {
            resolution: StreamResolutionMode::P720,
            fallback_region_names: vec!["eastus".to_owned()],
            ..StreamPreferences::default()
        };
        let result = client
            .start_stream(StreamKind::Cloud, "TITLE", &preferences)
            .await
            .unwrap();
        assert_eq!(result.session_path, "v5/sessions/cloud/ABC");

        let body: Value = serde_json::from_slice(&request_body(&transport, "/play")).unwrap();
        assert_eq!(body["titleId"], "TITLE");
        assert_eq!(body["serverId"], "");
        assert_eq!(body["clientSessionId"], "");
        let settings = &body["settings"];
        assert_eq!(settings["osName"], "xbox");
        assert_eq!(settings["nanoVersion"], "V3;WebrtcTransport.dll");
        assert_eq!(body["fallbackRegionNames"][0], "eastus");
    }

    #[test]
    fn sdp_offer_body_shape() {
        let body = make_sdp_offer_body("v=0");
        assert_eq!(body["messageType"], "offer");
        assert_eq!(body["sdp"], "v=0");
        assert_eq!(body["requestId"], "1");
        let configuration = &body["configuration"];
        assert_eq!(configuration["input"]["maxVersion"], 9);
        assert_eq!(configuration["reliableinput"]["minVersion"], 9);
        let chat = &configuration["chatConfiguration"];
        assert_eq!(chat["sampleFrequencyHz"], 24000);
        assert_eq!(chat["format"]["codec"], "opus");
    }

    #[tokio::test]
    async fn sdp_immediate_answer() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);
        transport.enqueue_json("/sessions/cloud/ABC/sdp", r#"{"sdp":"ANSWER"}"#, 200);

        let answer = client
            .send_sdp_offer("/v5/sessions/cloud/ABC", "v=0", PollPolicy::SDP)
            .await
            .unwrap();
        assert_eq!(answer, "ANSWER");
    }

    #[tokio::test]
    async fn sdp_polling_answer() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);
        // POST answers with 204, the follow-up GET carries the nested answer.
        transport.enqueue("/sessions/cloud/ABC/sdp", Reply::new(204, Vec::new()));
        transport.enqueue_json(
            "/sessions/cloud/ABC/sdp",
            r#"{"exchangeResponse":{"sdp":"POLLED"}}"#,
            200,
        );

        let answer = client
            .send_sdp_offer("/v5/sessions/cloud/ABC", "v=0", fast(5))
            .await
            .unwrap();
        assert_eq!(answer, "POLLED");
    }

    #[test]
    fn ice_candidate_normalization() {
        assert_eq!(
            normalize_outbound_ice_candidate("a=candidate:1 1 UDP 1 1.2.3.4 9 typ host"),
            Some("candidate:1 1 UDP 1 1.2.3.4 9 typ host".to_owned())
        );
        assert_eq!(normalize_outbound_ice_candidate("end-of-candidates"), None);
        assert_eq!(normalize_outbound_ice_candidate("not-a-candidate"), None);

        assert!(is_preferred_outbound_ice_candidate(
            "candidate:1 1 UDP 1 1.2.3.4 9 typ host",
            false
        ));
        assert!(!is_preferred_outbound_ice_candidate(
            "candidate:1 1 UDP 1 2001:db8::1 9 typ host",
            false
        ));
        assert!(is_preferred_outbound_ice_candidate(
            "candidate:1 1 UDP 1 2001:db8::1 9 typ host",
            true
        ));

        let first = IceCandidatePayload::new("candidate:1 1 UDP 1 1.2.3.4 9 typ host");
        let duplicate = first.clone();
        let second = IceCandidatePayload::new("candidate:2 1 UDP 1 5.6.7.8 9 typ host");
        let deduped = dedupe_ice_candidates(&[first.clone(), duplicate, second]);
        assert_eq!(deduped.len(), 2);

        let tcp_candidate = IceCandidatePayload::new("candidate:3 1 TCP 1 9.9.9.9 9 typ host");
        let sorted = sort_ice_candidates(&[tcp_candidate, first], false);
        assert_eq!(sorted.len(), 2);
        // UDP candidates sort ahead of TCP ones.
        assert!(sorted[0].candidate.contains("1.2.3.4"));
    }

    #[tokio::test]
    async fn ice_exchange_posts_normalized_candidates() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);

        transport.enqueue("/sessions/cloud/ABC/ice", Reply::new(200, Vec::new()));
        transport.enqueue_json(
            "/sessions/cloud/ABC/ice",
            r#"[{"candidate":"candidate:9 1 UDP 2122260223 10.0.0.1 5000 typ host","sdpMLineIndex":0,"sdpMid":"0"}]"#,
            200,
        );

        let candidate = IceCandidatePayload {
            candidate: "a=candidate:1 1 UDP 1 192.168.1.5 54321 typ host".to_owned(),
            sdp_mid: "0".to_owned(),
            sdp_mline_index: 0,
            ..IceCandidatePayload::default()
        };

        let result = client
            .send_ice_candidates("/v5/sessions/cloud/ABC", &[candidate], false, fast(3))
            .await
            .unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(
            result[0].candidate,
            "candidate:9 1 UDP 2122260223 10.0.0.1 5000 typ host"
        );

        // The preserved legacy wire shape: messageType iceCandidate, a singular "candidate"
        // array of stringified objects, terminated by end-of-candidates.
        let posted: Value = serde_json::from_slice(&request_body(&transport, "/ice")).unwrap();
        assert_eq!(posted["messageType"], "iceCandidate");
        let candidates = posted["candidate"].as_array().unwrap();
        assert_eq!(candidates.len(), 2);
        let first: Value = serde_json::from_str(candidates[0].as_str().unwrap()).unwrap();
        assert_eq!(
            first["candidate"],
            "candidate:1 1 UDP 1 192.168.1.5 54321 typ host"
        );
        let end: Value = serde_json::from_str(candidates[1].as_str().unwrap()).unwrap();
        assert_eq!(end["candidate"], "a=end-of-candidates");
    }

    #[tokio::test]
    async fn browser_ice_envelope_retains_both_families_and_bare_end_marker() {
        let transport = Arc::new(FakeTransport::new());
        let api = client(&transport);
        transport.enqueue_for("POST", "/ice", Reply::new(200, Vec::new()));
        transport.enqueue_json("/ice", r#"{"exchangeResponse":[]}"#, 200);
        let mut v4 = IceCandidatePayload::new("a=candidate:1 1 UDP 1 192.0.2.1 9002 typ srflx");
        v4.username_fragment = "testufrag".into();
        let v6 = IceCandidatePayload::new("candidate:2 1 UDP 1 2001:db8::1 9002 typ host");
        api.send_ice_candidates_with_mode(
            "/v5/sessions/home/ABC",
            &[v4.clone(), v4, v6],
            false,
            IceExchangeMode::BrowserCompatible,
            fast(1),
        )
        .await
        .unwrap();
        let body: Value = serde_json::from_slice(&request_body(&transport, "/ice")).unwrap();
        assert!(body.get("messageType").is_none() && body.get("candidate").is_none());
        let entries = body["candidates"].as_array().unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[2], "a=end-of-candidates");
        let first: Value = serde_json::from_str(entries[0].as_str().unwrap()).unwrap();
        let second: Value = serde_json::from_str(entries[1].as_str().unwrap()).unwrap();
        assert!(
            first["candidate"]
                .as_str()
                .unwrap()
                .starts_with("candidate:")
        );
        assert_eq!(first["usernameFragment"], "testufrag");
        assert!(
            second["candidate"]
                .as_str()
                .unwrap()
                .contains("2001:db8::1")
        );
    }

    #[tokio::test]
    async fn ice_parses_stringified_exchange_response() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);

        // Real server shape: exchangeResponse is a string holding an array whose
        // entries are themselves stringified candidate objects.
        let exchange = serde_json::json!([
            serde_json::json!({
                "candidate": "candidate:2 1 UDP 2122260223 203.0.113.7 9000 typ srflx",
                "sdpMLineIndex": 0,
                "sdpMid": "0",
            })
            .to_string(),
            serde_json::json!({
                "candidate": "a=end-of-candidates",
                "sdpMLineIndex": 0,
                "sdpMid": "0",
            })
            .to_string(),
        ])
        .to_string();

        transport.enqueue("/sessions/cloud/ABC/ice", Reply::new(200, Vec::new()));
        transport.enqueue_json(
            "/sessions/cloud/ABC/ice",
            &serde_json::json!({ "exchangeResponse": exchange }).to_string(),
            200,
        );

        let candidate =
            IceCandidatePayload::new("candidate:9 1 UDP 2122260223 192.168.1.5 54321 typ host");
        let result = client
            .send_ice_candidates("/v5/sessions/cloud/ABC", &[candidate], false, fast(3))
            .await
            .unwrap();
        assert_eq!(result.len(), 1);
        assert!(result[0].candidate.contains("203.0.113.7"));
    }

    #[tokio::test]
    async fn ice_polls_past_placeholder_candidate() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);

        // POST, then two GET polls: a dead front-door placeholder first, then the
        // real candidate.
        transport.enqueue("/sessions/cloud/ABC/ice", Reply::new(200, Vec::new()));
        transport.enqueue_json(
            "/sessions/cloud/ABC/ice",
            r#"[{"candidate":"candidate:1 1 UDP 100 13.104.0.1 9000 typ host","sdpMLineIndex":0,"sdpMid":"0"}]"#,
            200,
        );
        transport.enqueue_json(
            "/sessions/cloud/ABC/ice",
            r#"[{"candidate":"candidate:2 1 UDP 2122260223 203.0.113.7 9000 typ srflx","sdpMLineIndex":0,"sdpMid":"0"}]"#,
            200,
        );

        let candidate =
            IceCandidatePayload::new("candidate:9 1 UDP 2122260223 192.168.1.5 54321 typ host");
        let result = client
            .send_ice_candidates("/v5/sessions/cloud/ABC", &[candidate], false, fast(3))
            .await
            .unwrap();
        assert_eq!(result.len(), 1);
        assert!(result[0].candidate.contains("203.0.113.7"));
    }

    #[tokio::test]
    async fn ice_tries_low_priority_candidates_promptly() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);
        transport.enqueue("/sessions/cloud/ABC/ice", Reply::new(200, Vec::new()));
        for _ in 0..2 {
            transport.enqueue_json(
                "/sessions/cloud/ABC/ice",
                r#"[{"candidate":"candidate:1 1 UDP 100 203.0.113.7 9000 typ host","sdpMLineIndex":0,"sdpMid":"0"}]"#,
                200,
            );
        }
        let result = client
            .send_ice_candidates("/v5/sessions/cloud/ABC", &[], false, fast(30))
            .await
            .unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(transport.requests().len(), 3);
    }

    #[tokio::test]
    async fn wait_time_handles_no_content() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);
        transport.enqueue("/waittime/", Reply::new(204, Vec::new()));

        let result = client
            .get_wait_time("/v5/sessions/cloud/ABC", "TITLE")
            .await
            .unwrap();
        assert_eq!(result.estimated_total_wait_time_in_seconds, 0);
    }

    /// `QJsonDocument::fromJson(body).object()` on a 2xx with a malformed,
    /// truncated or scalar body yields an empty object, so every endpoint
    /// returns a default DTO rather than a JSON parse error.
    #[tokio::test]
    async fn malformed_success_body_reads_as_default_dto() {
        let bodies: [&[u8]; 4] = [
            b"<html><body>Service Unavailable</body></html>",
            b"{",
            b"42",
            b"[{\"state\":\"ReadyToConnect\"}]",
        ];
        for body in bodies {
            let transport = Arc::new(FakeTransport::new());
            let client = client(&transport);
            transport.enqueue("/v6/servers/home", Reply::new(200, body.to_vec()));
            transport.enqueue("/v2/titles/mru", Reply::new(200, body.to_vec()));
            transport.enqueue("/v2/titles", Reply::new(200, body.to_vec()));
            transport.enqueue("/play", Reply::new(200, body.to_vec()));
            transport.enqueue("/state", Reply::new(200, body.to_vec()));
            transport.enqueue("/waittime/", Reply::new(200, body.to_vec()));

            let label = String::from_utf8_lossy(body).into_owned();
            assert_eq!(
                client.get_consoles().await.unwrap(),
                ConsoleListResponse::default(),
                "{label}"
            );
            assert_eq!(
                client.get_cloud_titles_mru(10).await.unwrap(),
                XCloudTitlesResponse::default(),
                "{label}"
            );
            assert_eq!(
                client.get_cloud_titles().await.unwrap(),
                XCloudTitlesResponse::default(),
                "{label}"
            );
            assert_eq!(
                client
                    .start_stream(StreamKind::Cloud, "TITLE", &StreamPreferences::default())
                    .await
                    .unwrap(),
                StreamSessionStartResponse::default(),
                "{label}"
            );
            let state = client
                .get_session_state("/v5/sessions/cloud/ABC")
                .await
                .unwrap();
            assert_eq!(state, StreamStateResponse::default(), "{label}");
            assert!(!state.has_error(), "{label}");
            assert_eq!(
                client
                    .get_wait_time("/v5/sessions/cloud/ABC", "TITLE")
                    .await
                    .unwrap(),
                WaitTimeResponse::default(),
                "{label}"
            );
        }
    }

    /// The success check still comes first: a non-2xx with a malformed body
    /// is an `HTTP <status>: <body>` error, not an empty DTO.
    #[tokio::test]
    async fn malformed_failure_body_is_still_a_status_error() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);
        transport.enqueue("/state", Reply::new(503, b"<html>down</html>".to_vec()));

        let err = client
            .get_session_state("/v5/sessions/cloud/ABC")
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Status { status: 503, .. }), "{err}");
        assert!(err.to_string().contains("<html>down</html>"), "{err}");
    }

    #[tokio::test]
    async fn stop_session_issues_delete() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);
        transport.enqueue("/v5/sessions/cloud/ABC", Reply::new(204, Vec::new()));

        client.stop_session("/v5/sessions/cloud/ABC").await.unwrap();
        assert!(
            transport
                .requests()
                .iter()
                .any(|request| request.method == "DELETE")
        );
    }

    #[tokio::test]
    async fn cleanup_stale_sessions_deletes_old_sessions() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);

        transport.enqueue_json(
            "/v5/sessions/cloud/active",
            r#"{"results":[{"sessionPath":"v5/sessions/cloud/OLD"}]}"#,
            200,
        );
        transport.enqueue("/v5/sessions/cloud/OLD", Reply::new(204, Vec::new()));

        client
            .cleanup_stale_sessions(StreamKind::Cloud)
            .await
            .unwrap();

        assert!(transport.requests().iter().any(|request| {
            request.method == "DELETE" && request.url.contains("v5/sessions/cloud/OLD")
        }));
    }

    // -- Rust-side coverage of behaviour the C++ exercised only end to end. --

    #[tokio::test]
    async fn sdp_polling_times_out_after_max_attempts() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);
        transport.enqueue("/sdp", Reply::new(204, Vec::new()));
        for _ in 0..3 + RAMP_POLLS {
            transport.enqueue("/sdp", Reply::new(204, Vec::new()));
        }
        let err = client
            .send_sdp_offer("/v5/sessions/cloud/ABC", "v=0", fast(3))
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Timeout(_)), "{err}");
        // The POST, the early (ramp) polls, then the counted attempts.
        assert_eq!(transport.requests().len(), 1 + RAMP_POLLS as usize + 3);
    }

    #[tokio::test]
    async fn sdp_surfaces_signaling_error_envelope() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);
        transport.enqueue_json(
            "/sdp",
            r#"{"errorDetails":{"code":"SdpFailed","message":"bad offer"}}"#,
            200,
        );
        let err = client
            .send_sdp_offer("/v5/sessions/cloud/ABC", "v=0", fast(3))
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "SDP server error SdpFailed: bad offer");
    }

    #[tokio::test]
    async fn ice_gives_up_quietly_after_max_attempts() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);
        transport.enqueue("/ice", Reply::new(200, Vec::new()));
        for _ in 0..2 + RAMP_POLLS {
            transport.enqueue("/ice", Reply::new(204, Vec::new()));
        }
        let result = client
            .send_ice_candidates("/v5/sessions/cloud/ABC", &[], false, fast(2))
            .await
            .unwrap();
        assert!(result.is_empty());
        assert_eq!(transport.requests().len(), 1 + RAMP_POLLS as usize + 2);
    }

    #[test]
    fn early_polls_come_sooner_and_never_shorten_the_wait() {
        let i = Duration::from_millis(1000);
        let delays: Vec<u64> = (0..8)
            .map(|n| ramped_delay(i, n).as_millis() as u64)
            .collect();
        assert_eq!(delays, [250, 250, 250, 250, 500, 500, 1000, 1000]);
        // Ramp polls are extra, so the total patience is at least the old
        // `max_attempts * interval`.
        let ramp: Duration = (0..RAMP_POLLS).map(|n| ramped_delay(i, n)).sum();
        assert_eq!(ramp, Duration::from_millis(2000));
    }

    #[tokio::test]
    async fn ice_rejects_malformed_envelope() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);
        transport.enqueue("/ice", Reply::new(200, Vec::new()));
        transport.enqueue_json("/ice", r#"{"unexpected":true}"#, 200);
        let err = client
            .send_ice_candidates("/v5/sessions/cloud/ABC", &[], false, fast(2))
            .await
            .unwrap_err();
        assert!(
            err.to_string().starts_with("Malformed ICE envelope: "),
            "{err}"
        );
    }

    #[tokio::test]
    async fn non_success_status_is_reported() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);
        transport.enqueue_json("/state", r#"{"error":"nope"}"#, 500);
        let err = client
            .get_session_state("/v5/sessions/cloud/ABC")
            .await
            .unwrap_err();
        assert!(
            matches!(&err, Error::Status { status: 500, body } if body == r#"{"error":"nope"}"#),
            "{err}"
        );
    }

    #[tokio::test]
    async fn library_requests_use_slim_headers() {
        let transport = Arc::new(FakeTransport::new());
        let client = client(&transport);
        transport.enqueue_json("/v2/titles/mru?mr=7", r#"{"results":[]}"#, 200);
        transport.enqueue_json("/v2/titles", r#"{"results":[]}"#, 200);
        client.get_cloud_titles_mru(7).await.unwrap();
        client.get_cloud_titles().await.unwrap();
        for request in transport.requests() {
            assert_eq!(request.header("Authorization"), Some("Bearer GS"));
            assert_eq!(request.header("Accept"), Some("application/json"));
            assert_eq!(request.header("X-MS-Device-Info"), None);
        }
    }

    #[test]
    fn extract_ice_handles_nested_and_single_shapes() {
        let single = serde_json::json!({
            "candidate": "candidate:1 1 UDP 5 1.2.3.4 9 typ host",
            "sdpMLineIndex": "0",
            "sdpMid": "0",
        });
        assert_eq!(extract_ice(&single).unwrap().len(), 1);
        let nested = serde_json::json!({ "iceCandidates": [single.clone(), "garbage"] });
        assert_eq!(extract_ice(&nested).unwrap().len(), 1);
        let candidates = serde_json::json!({ "candidates": [single] });
        assert_eq!(extract_ice(&candidates).unwrap().len(), 1);
        assert!(extract_ice(&serde_json::json!({ "nope": 1 })).is_none());
        assert!(extract_ice(&Value::String("not json".to_owned())).is_none());
        assert!(!has_high_priority_remote_candidate(&[
            IceCandidatePayload::new("candidate:1 1 UDP 1000 1.2.3.4 9 typ host")
        ]));
    }

    #[test]
    fn truncated_body_adds_ellipsis() {
        assert_eq!(truncated_body(b"abc", 5), "abc");
        assert_eq!(truncated_body(b"abcdef", 3), "abc...");
    }
}
