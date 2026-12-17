// NexusOS — nexus-ios
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! The Rust core behind the NexusOS iPhone/iPad app, exposed as a small C ABI
//! (`include/NexusCore.h`).
//!
//! The Swift app owns the interface, the video layer (`AVSampleBufferDisplayLayer`
//! decodes the H.264 access units handed over here), the Keychain and controller input.
//! Everything else is the shared NexusOS engine: Microsoft sign-in (device code, no
//! password is ever seen by the app), Remote Play console discovery, the xHome
//! signalling, WebRTC, jitter buffers, Opus audio and the input protocol.
//!
//! Commands go in as JSON (`nexus_core_command`), results come back as JSON events on
//! the `on_event` callback. Callbacks may run on any thread.

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossbeam_channel::Receiver;
use nexus_media::AudioOutput;
use nexus_proto::auth_types::StreamTokens;
use nexus_proto::channels::message::TouchControlsHint;
use nexus_proto::input::models::{GamepadButtons, GamepadInputFrame, Vec2};
use nexus_proto::streaming_config::StreamingConfig;
use nexus_proto::streaming_types::StreamingStatsSnapshot;
use nexus_stream::decode_thread::SubmitOutcome;
use nexus_stream::orchestrator::{
    OrchestratorEvent, RuntimeSignal, StreamController, StreamSettings,
};
use nexus_stream::pipeline::{AuSink, NativeMediaPipeline, PipelineEvent};
use nexus_webrtc::native::WebRtcTransport;
use nexus_webrtc::{ConfigurableMediaSink, MediaSink, Transport};
use nexus_xbox::auth::MicrosoftAuthService;
use nexus_xbox::catalog::GamePassCatalogClient;
use nexus_xbox::client::XCloudApiClient;
use nexus_xbox::token_store::{CredentialBackend, KeyringTokenStore, TokenStore};
use nexus_xbox::transport::{HttpTransport, ReqwestTransport};
use nexus_xbox::xbl::XboxLiveClient;
use parking_lot::Mutex;
use serde_json::{Value, json};

const LOG: &str = "NexusIOS";

pub mod mkb;
mod official_touch;
mod pacer;
mod renewal;
mod touch_bundle;
mod xbox;
/// How often the host loop drains engine events and reports status.
const PUMP_INTERVAL: Duration = Duration::from_millis(33);
/// Stats events at most this often while streaming.
const STATS_EVERY: u32 = 30;

// ---------------------------------------------------------------------------- C ABI types

/// Callbacks from the Swift host. `context` is passed back unchanged; the host keeps it
/// alive until `nexus_core_free` returns. All callbacks may be called from any thread.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NexusCallbacks {
    pub context: *mut c_void,
    /// A UTF-8 JSON event. The string is only valid during the call.
    pub on_event: Option<unsafe extern "C" fn(*mut c_void, *const c_char)>,
    /// One complete Annex-B H.264 access unit. Only valid during the call.
    pub on_video: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize)>,
    /// Keychain read: a `malloc`ed UTF-8 string (freed here with `free`), or NULL when
    /// there is no item.
    pub keychain_read: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_char>,
    /// Keychain write; returns false on failure.
    pub keychain_write:
        Option<unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> bool>,
    /// Keychain delete; a missing item is success.
    pub keychain_remove: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> bool>,
}

#[derive(Clone, Copy)]
struct Host(NexusCallbacks);
// SAFETY: the host promises the callbacks and their context are thread-safe and live
// until `nexus_core_free` (documented in NexusCore.h).
unsafe impl Send for Host {}
unsafe impl Sync for Host {}

impl Host {
    fn event(&self, value: &Value) {
        let Some(cb) = self.0.on_event else { return };
        if let Ok(text) = CString::new(value.to_string()) {
            // SAFETY: valid NUL-terminated string for the duration of the call.
            unsafe { cb(self.0.context, text.as_ptr()) };
        }
    }

    fn video(&self, au: &[u8]) {
        if let Some(cb) = self.0.on_video {
            // SAFETY: pointer/length describe a live slice for the duration of the call.
            unsafe { cb(self.0.context, au.as_ptr(), au.len()) };
        }
    }
}

// ---------------------------------------------------------------------------- Keychain

/// The token bundle lives in the app's Keychain through the Swift host.
struct Keychain(Host);

fn store_error(what: &str, key: &str) -> nexus_xbox::Error {
    nexus_xbox::Error::TokenStore(format!("keychain {what} {key} failed"))
}

impl CredentialBackend for Keychain {
    fn read(&self, key: &str) -> nexus_xbox::Result<String> {
        let Some(cb) = self.0.0.keychain_read else {
            return Ok(String::new());
        };
        let key_c = CString::new(key).map_err(|_| store_error("read", key))?;
        // SAFETY: the host returns NULL or a malloc'ed NUL-terminated string we own.
        unsafe {
            let raw = cb(self.0.0.context, key_c.as_ptr());
            if raw.is_null() {
                return Ok(String::new());
            }
            let value = CStr::from_ptr(raw).to_string_lossy().into_owned();
            libc::free(raw.cast());
            Ok(value)
        }
    }

    fn write(&self, key: &str, value: &str) -> nexus_xbox::Result<()> {
        let Some(cb) = self.0.0.keychain_write else {
            return Err(store_error("write", key));
        };
        let key_c = CString::new(key).map_err(|_| store_error("write", key))?;
        let value_c = CString::new(value).map_err(|_| store_error("write", key))?;
        // SAFETY: both strings are valid for the call.
        if unsafe { cb(self.0.0.context, key_c.as_ptr(), value_c.as_ptr()) } {
            Ok(())
        } else {
            Err(store_error("write", key))
        }
    }

    fn remove(&self, key: &str) -> nexus_xbox::Result<()> {
        let Some(cb) = self.0.0.keychain_remove else {
            return Ok(());
        };
        let key_c = CString::new(key).map_err(|_| store_error("remove", key))?;
        // SAFETY: valid string for the call.
        if unsafe { cb(self.0.0.context, key_c.as_ptr()) } {
            Ok(())
        } else {
            Err(store_error("remove", key))
        }
    }
}

// ---------------------------------------------------------------------------- media

/// Access units go to Swift (`AVSampleBufferDisplayLayer` decodes them with the
/// hardware decoder and presents them in sync with the display), through the frame
/// pacer that evens out Wi-Fi arrival jitter (off: straight through, as before).
struct SwiftVideo(pacer::FramePacing);

impl AuSink for SwiftVideo {
    fn submit(&mut self, au: &[u8], _now_ms: u64) -> SubmitOutcome {
        // Parameter sets alone: no picture time, kept in order with the pictures.
        self.0.submit(au, None);
        SubmitOutcome::Accepted
    }

    fn submit_observed(
        &mut self,
        au: &[u8],
        _now_ms: u64,
        source: nexus_proto::video_jitter::AccessUnitTiming,
    ) -> SubmitOutcome {
        self.0.submit(au, Some(source.rtp_timestamp));
        SubmitOutcome::Accepted
    }

    fn reset(&mut self) {
        self.0.reset();
    }
}

/// Applies the "smoothness" setting: frame pacing plus how the stream recovers from loss.
/// "off" keeps the stream exactly as it was before pacing existed.
fn apply_smoothness(settings: &mut StreamSettings, smoothness: pacer::Smoothness) {
    settings.adaptive_network = smoothness != pacer::Smoothness::Off;
    settings.recovery_preference = match smoothness {
        pacer::Smoothness::Smooth => "smooth",
        _ => "balanced",
    }
    .into();
}

/// The engine's media pipeline as the WebRTC transport's sink.
struct Pipeline(NativeMediaPipeline);

impl MediaSink for Pipeline {
    fn on_video_rtp(&mut self, packet: &[u8], now_ms: u64) {
        self.0.push_video_rtp(packet, now_ms);
    }
    fn on_audio_rtp(&mut self, packet: &[u8], now_ms: u64) {
        self.0.push_audio_rtp(packet, now_ms);
    }
    fn tick(&mut self, now_ms: u64) {
        self.0.tick(now_ms);
    }
    fn reset(&mut self) {
        self.0.reset();
    }
    fn stats(&self) -> StreamingStatsSnapshot {
        self.0.stats()
    }
    fn network_rtt(&mut self, rtt_ms: Option<f64>, now_ms: u64) {
        self.0.set_network_rtt(rtt_ms, now_ms);
    }
}

impl ConfigurableMediaSink for Pipeline {
    fn configure(&mut self, config: &StreamingConfig) {
        self.0.configure(config);
    }
}

// ---------------------------------------------------------------------------- core

struct Inner {
    host: Host,
    runtime: tokio::runtime::Handle,
    auth: Arc<MicrosoftAuthService>,
    api: Arc<XCloudApiClient>,
    home_api: Arc<XCloudApiClient>,
    xbl: Arc<XboxLiveClient>,
    catalog: Arc<GamePassCatalogClient>,
    http: Arc<dyn HttpTransport>,
    /// The Xbox Live web token `(uhs, token)`; never logged.
    web_token: Mutex<(String, String)>,
    /// The signed-in user's XUID, once the profile has loaded.
    xuid: Mutex<String>,
    controller: StreamController,
    audio: Arc<Mutex<AudioOutput>>,
    pipeline_events: Receiver<PipelineEvent>,
    sign_in: Mutex<Option<tokio::task::JoinHandle<()>>>,
    signed_in: AtomicBool,
    settings: Mutex<StreamSettings>,
    /// Frame pacing between the pipeline and the Swift display layer.
    pacing: pacer::FramePacing,
    /// The running game's official touch layouts.
    touch: Mutex<official_touch::TouchState>,
    /// When the logins in use expire, and their renewal.
    renewal: renewal::Renewal,
    stop: AtomicBool,
    /// The running stream is a cloud game (native mouse and keyboard can go to it).
    cloud_stream: AtomicBool,
}

/// Opaque handle owned by the Swift host.
pub struct NexusCore {
    runtime: tokio::runtime::Runtime,
    inner: Arc<Inner>,
    pump: Option<std::thread::JoinHandle<()>>,
}

/// The default stream settings for a phone or tablet screen.
fn default_settings() -> StreamSettings {
    StreamSettings {
        resolution_profile: "p1080".into(),
        // Matches the frame pacer's default (Balanced); "smoothness" changes both.
        adaptive_network: true,
        recovery_preference: "balanced".into(),
        ..StreamSettings::default()
    }
}

/// The host/token pair the API client uses: xCloud, free-to-play, then xHome (as the
/// Linux app's `services::api_credentials`).
fn api_credentials(tokens: &StreamTokens) -> (String, String) {
    for (host, token) in [
        (&tokens.xcloud_host, &tokens.xcloud_token),
        (&tokens.xcloud_f2p_host, &tokens.xcloud_f2p_token),
        (&tokens.xhome_host, &tokens.xhome_token),
    ] {
        if !host.is_empty() && !token.is_empty() {
            return (host.clone(), token.clone());
        }
    }
    (tokens.xhome_host.clone(), tokens.xhome_token.clone())
}

impl Inner {
    fn apply_tokens(&self, tokens: &StreamTokens) {
        let (host, token) = api_credentials(tokens);
        self.api.update_credentials(&host, &token);
        self.home_api
            .update_credentials(&tokens.xhome_host, &tokens.xhome_token);
        *self.web_token.lock() = (tokens.web_token_uhs.clone(), tokens.web_token.clone());
        self.renewal.note_applied(tokens);
        let remote_play = !tokens.xhome_token.is_empty();
        self.signed_in.store(true, Ordering::Release);
        if tokens.expires_at > 0 {
            tracing::info!(
                target: LOG,
                "Sign-in: login in place; {} min left",
                (tokens.expires_at - renewal::unix_now()) / 60
            );
        }
        self.host.event(&json!({
            "type": "signedIn",
            "remotePlay": remote_play,
            "cloud": !tokens.xcloud_token.is_empty(),
        }));
    }

    fn signed_out(&self, reason: &str) {
        self.signed_in.store(false, Ordering::Release);
        self.host
            .event(&json!({ "type": "signedOut", "reason": reason }));
    }

    fn error(&self, context: &str, message: impl std::fmt::Display) {
        self.host.event(&json!({
            "type": "error",
            "context": context,
            "message": message.to_string(),
        }));
    }

    fn command(self: &Arc<Self>, command: Value) {
        let name = command.get("cmd").and_then(Value::as_str).unwrap_or("");
        let text = |key: &str| {
            command
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        match name {
            "restore" => self.restore(),
            // The app came back to the foreground: renew the logins if they ran out
            // while it was suspended.
            "resume" => {
                let this = Arc::clone(self);
                self.runtime.spawn(async move {
                    this.ensure_fresh("back in the foreground", true).await;
                });
            }
            "signIn" => self.sign_in(),
            "cancelSignIn" => {
                if let Some(task) = self.sign_in.lock().take() {
                    task.abort();
                }
                self.signed_out("cancelled");
            }
            "signOut" => {
                self.controller.stop_streaming();
                if let Err(e) = self.auth.clear_session() {
                    tracing::warn!(target: LOG, "clear session: {e}");
                }
                self.api.update_credentials("", "");
                self.home_api.update_credentials("", "");
                *self.web_token.lock() = Default::default();
                self.renewal.clear();
                self.xuid.lock().clear();
                self.signed_out("signedOut");
            }
            "consoles" => self.consoles(),
            "startHome" => {
                let server_id = text("serverId");
                if server_id.is_empty() {
                    return self.error("stream", "No console selected");
                }
                let name = text("name");
                self.with_fresh_tokens("starting Remote Play", move |this| {
                    this.touch_reset();
                    this.cloud_stream.store(false, Ordering::Relaxed);
                    this.controller.set_settings(this.settings.lock().clone());
                    this.controller.start_home_stream(&server_id, &name);
                });
            }
            "startCloud" => {
                let title_id = text("titleId");
                if title_id.is_empty() {
                    return self.error("stream", "No game selected");
                }
                if self.api.gs_token().is_empty() {
                    return self.error(
                        "stream",
                        "Cloud gaming isn't available for this account (it needs Game Pass Ultimate).",
                    );
                }
                let (name, hero) = (text("name"), text("hero"));
                self.with_fresh_tokens("starting a cloud game", move |this| {
                    this.touch_cloud(&title_id);
                    this.cloud_stream.store(true, Ordering::Relaxed);
                    this.controller.set_settings(this.settings.lock().clone());
                    this.controller.start_cloud_stream(&title_id, &name, &hero);
                });
            }
            "library" => self.library(
                command
                    .get("licensedOnly")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            ),
            "profile" => self.profile(),
            "gameLogo" => self.game_logo(text("productId"), text("titleId")),
            "friends" => self.friends(),
            "titleHistory" => self.title_history(text("xuid")),
            "achievements" => self.achievements(text("titleId"), text("xuid")),
            "power" => {
                let id = text("consoleId");
                if id.is_empty() {
                    return self.error("power", "No console selected");
                }
                self.power(
                    id,
                    command.get("on").and_then(Value::as_bool).unwrap_or(true),
                );
            }
            "installedApps" => self.installed_apps(text("consoleId")),
            "launch" => {
                let (id, product) = (text("consoleId"), text("productId"));
                if id.is_empty() || product.is_empty() {
                    return self.error("launch", "No console or game selected");
                }
                self.launch(id, product);
            }
            "stop" => self.controller.stop_streaming(),
            "exportLog" => {
                let event = match export_log() {
                    Ok(path) => {
                        json!({ "type": "log", "ok": true, "path": path.to_string_lossy() })
                    }
                    Err(error) => json!({ "type": "log", "ok": false, "message": error }),
                };
                self.host.event(&event);
            }
            "touchInput" => {
                let enabled = command
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.controller
                    .orchestrator()
                    .set_touch_input_enabled(enabled);
            }
            "videoRecovery" => self
                .controller
                .orchestrator()
                .signal(RuntimeSignal::VideoRecoveryNeeded),
            "settings" => {
                let mut s = self.settings.lock();
                if let Some(v) = command.get("resolution").and_then(Value::as_str) {
                    s.resolution_profile = v.to_owned();
                }
                if let Some(v) = command.get("bitrateKbps").and_then(Value::as_u64) {
                    s.home_bitrate_kbps = u32::try_from(v).unwrap_or(0);
                }
                if let Some(v) = command.get("highProfile").and_then(Value::as_bool) {
                    s.home_high_profile = v;
                }
                if let Some(v) = command.get("fastLocalRecovery").and_then(Value::as_bool) {
                    s.fast_local_recovery = v;
                }
                if let Some(v) = command.get("dualStackFirst").and_then(Value::as_bool) {
                    s.home_dual_stack_first = v;
                }
                if let Some(v) = command.get("frameRate").and_then(Value::as_u64) {
                    // The console fixes the rate when a stream starts: 30 or 60.
                    s.preferred_frame_rate = if v <= 30 { 30 } else { 60 };
                }
                if let Some(v) = command.get("hud").and_then(Value::as_bool) {
                    s.hud_enabled = v;
                }
                if let Some(v) = command.get("locale").and_then(Value::as_str) {
                    s.locale = v.to_owned();
                }
                if let Some(smoothness) = command
                    .get("smoothness")
                    .and_then(Value::as_str)
                    .and_then(pacer::Smoothness::parse)
                {
                    apply_smoothness(&mut s, smoothness);
                    self.pacing.set_smoothness(smoothness);
                }
                self.controller.set_settings(s.clone());
            }
            // A line from the app for the log (external display, etc.).
            "note" => {
                let line = text("text");
                if !line.is_empty() {
                    tracing::info!(target: LOG, "App: {line}");
                }
            }
            "networkCheck" => self.network_check(),
            "prewarm" => {
                if !self.controller.active() {
                    self.controller.orchestrator().prewarm_home();
                }
            }
            other => self.error("command", format!("Unknown command {other:?}")),
        }
    }

    fn restore(self: &Arc<Self>) {
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            match this.auth.has_stored_session() {
                Ok(true) => {}
                Ok(false) => return this.signed_out("none"),
                Err(e) => {
                    tracing::warn!(target: LOG, "keychain: {e}");
                    return this.signed_out("none");
                }
            }
            this.host.event(&json!({ "type": "restoring" }));
            match this.auth.refresh_stream_tokens().await {
                Ok(tokens) => this.apply_tokens(&tokens),
                Err(e) => {
                    // Offline start: use the stored bundle; the engine renews on 401.
                    match this.auth.restore_stream_tokens() {
                        Ok(tokens) if !tokens.xhome_token.is_empty() => {
                            tracing::warn!(target: LOG, "token refresh failed, using stored tokens: {e}");
                            this.apply_tokens(&tokens);
                        }
                        _ => {
                            this.error("signIn", &e);
                            this.signed_out("expired");
                        }
                    }
                }
            }
        });
    }

    fn sign_in(self: &Arc<Self>) {
        let this = Arc::clone(self);
        let task = self.runtime.spawn(async move {
            let info = match this.auth.request_device_code().await {
                Ok(info) => info,
                Err(e) => {
                    this.error("signIn", &e);
                    return this.signed_out("failed");
                }
            };
            this.host.event(&json!({
                "type": "deviceCode",
                "userCode": info.user_code,
                "verificationUri": info.verification_uri,
                "verificationUriComplete": info.verification_uri_complete,
                "expiresIn": info.expires_in,
            }));
            let msa = match this
                .auth
                .poll_for_msa_token(
                    &info.device_code,
                    u64::try_from(info.interval).unwrap_or(5),
                    u64::try_from(info.expires_in).unwrap_or(900),
                )
                .await
            {
                Ok(token) => token,
                Err(e) => {
                    this.error("signIn", &e);
                    return this.signed_out("failed");
                }
            };
            this.host.event(&json!({ "type": "restoring" }));
            match this.auth.exchange_for_stream_tokens(&msa).await {
                Ok(tokens) => this.apply_tokens(&tokens),
                Err(e) => {
                    this.error("signIn", &e);
                    this.signed_out("failed");
                }
            }
        });
        if let Some(previous) = self.sign_in.lock().replace(task) {
            previous.abort();
        }
    }

    fn consoles(self: &Arc<Self>) {
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            if this.home_api.gs_token().is_empty() {
                return this.host.event(&json!({ "type": "consoles", "items": [] }));
            }
            let list = this.authorized("console list", || {
                let api = Arc::clone(&this.home_api);
                async move { api.get_consoles().await }
            });
            let devices = this.authorized("console power states", || {
                let (uhs, token) = this.web();
                let xbl = Arc::clone(&this.xbl);
                async move { xbl.devices(&uhs, &token).await }
            });
            let (list, devices) = tokio::join!(list, devices);
            // SmartGlass knows the live power state (and whether the console can be
            // woken remotely); xHome knows what can stream.
            let devices = devices.unwrap_or_default();
            match list {
                Ok(list) => {
                    let items: Vec<Value> = list
                        .results
                        .iter()
                        .map(|c| {
                            let device = devices
                                .iter()
                                .find(|d| d.id.eq_ignore_ascii_case(&c.server_id));
                            let power = device
                                .map(|d| d.power_state.clone())
                                .filter(|p| !p.is_empty())
                                .unwrap_or_else(|| c.power_state.clone());
                            json!({
                                "serverId": c.server_id,
                                "name": c.device_name,
                                "powerState": power,
                                "consoleType": c.console_type,
                                "playPath": c.play_path,
                                "wirelessWarning": c.wireless_warning,
                                "outOfHomeWarning": c.out_of_home_warning,
                                "remoteManagement": device.is_some_and(|d| d.remote_management_enabled),
                            })
                        })
                        .collect();
                    this.host
                        .event(&json!({ "type": "consoles", "items": items }));
                }
                Err(e) => this.error("consoles", &e),
            }
        });
    }

    /// The host loop: engine events, pipeline signals, status and stats for Swift.
    fn pump(self: Arc<Self>) {
        let _guard = self.runtime.enter();
        let mut last_status = Value::Null;
        let mut tick: u32 = 0;
        while !self.stop.load(Ordering::Acquire) {
            std::thread::sleep(PUMP_INTERVAL);
            for event in self.controller.poll_events() {
                self.forward(&event);
            }
            while let Ok(event) = self.pipeline_events.try_recv() {
                match event {
                    PipelineEvent::KeyframeRecoveryNeeded => self
                        .controller
                        .orchestrator()
                        .signal(RuntimeSignal::VideoRecoveryNeeded),
                    PipelineEvent::Resolution { width, height } => {
                        self.controller
                            .orchestrator()
                            .signal(RuntimeSignal::DecodedResolution { width, height });
                        self.host.event(&json!({
                            "type": "resolution", "width": width, "height": height,
                        }));
                    }
                    PipelineEvent::StatsChanged(_) => {}
                }
            }
            if self.controller.take_stream_ended() {
                self.audio.lock().stop();
                self.host.event(&json!({ "type": "streamEnded" }));
            }
            let status = json!({
                "type": "stream",
                "lifecycle": self.controller.lifecycle(),
                "status": self.controller.status_text(),
                "error": self.controller.error(),
                "active": self.controller.active(),
                "inputActive": self.controller.input_active(),
                "titleName": self.controller.title_name(),
                "attempt": self.controller.orchestrator().attempt(),
                "dualStack": self.controller.orchestrator().dual_stack(),
                "highProfileRefused": self.controller.orchestrator().high_profile_refused(),
            });
            if status != last_status {
                self.host.event(&status);
                last_status = status;
            }
            tick = tick.wrapping_add(1);
            if self.controller.active() && tick.is_multiple_of(STATS_EVERY) {
                let s = self.controller.stats();
                self.host.event(&json!({
                    "type": "stats",
                    "bitrateKbps": s.bitrate_kbps,
                    "fps": s.frames_per_second,
                    "rttMs": s.round_trip_time_ms,
                    "jitterMs": s.jitter_ms,
                    "packetsLost": s.packets_lost,
                    "framesLost": s.frames_lost,
                }));
            }
        }
    }

    /// Orchestrator events the app reacts to: rumble and the cloud queue.
    fn forward(self: &Arc<Self>, event: &OrchestratorEvent) {
        match event {
            OrchestratorEvent::Vibration(r) => self.host.event(&json!({
                "type": "rumble",
                "index": r.gamepad_index,
                "left": r.left_motor_percent,
                "right": r.right_motor_percent,
                "leftTrigger": r.left_trigger_motor_percent,
                "rightTrigger": r.right_trigger_motor_percent,
                "durationMs": r.duration_ms,
                "delayMs": r.delay_ms,
                "repeat": r.repeat_count,
            })),
            OrchestratorEvent::WaitingForResources(seconds) => self
                .host
                .event(&json!({ "type": "queue", "seconds": seconds })),
            OrchestratorEvent::TouchControls(hint) => {
                let (action, layout) = match hint {
                    TouchControlsHint::Show(id) => ("show", id.as_str()),
                    TouchControlsHint::Default => ("default", ""),
                    TouchControlsHint::Hide => ("hide", ""),
                    TouchControlsHint::PatchState(patch) => return self.touch_patch(patch),
                };
                self.host.event(&json!({
                    "type": "touchHint", "action": action, "layoutId": layout,
                }));
            }
            OrchestratorEvent::TitleInfo { info, home: true } => self.touch_remote(info),
            _ => {}
        }
    }

    /// Times a few small requests to the streaming service, for the Play button's
    /// connection check. HTTP round trips (connection reused), so a little above ping.
    fn network_check(self: &Arc<Self>) {
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            let host = this.api.base_host();
            if host.is_empty() {
                return;
            }
            let url = format!("https://{}/", host.trim_start_matches("https://"));
            let mut samples = Vec::new();
            for _ in 0..5 {
                let started = std::time::Instant::now();
                // Any answer (even an error status) is a completed round trip.
                if this.http.get(&url, Vec::new()).await.is_ok() {
                    samples.push(started.elapsed().as_secs_f64() * 1000.0);
                }
            }
            // The first request also opens the connection; leave it out when we can.
            if samples.len() > 2 {
                samples.remove(0);
            }
            let (rtt, jitter) = rtt_and_jitter(&samples);
            this.host.event(&json!({
                "type": "network",
                "ok": !samples.is_empty(),
                "rttMs": rtt,
                "jitterMs": jitter,
            }));
        });
    }

    /// GameController semantics in (stick up = +1), xCloud wire semantics out.
    fn gamepad(&self, index: u8, buttons: u16, sticks: [f32; 4], triggers: [f32; 2]) {
        if !self.controller.input_active() {
            return;
        }
        let frame = gamepad_frame(index, buttons, sticks, triggers);
        self.controller
            .input_queue()
            .lock()
            .enqueue_gamepad_frame(frame);
        // Send it now rather than at the next 8 ms input slot.
        self.controller.orchestrator().input_ready();
    }
}

impl Inner {
    /// NexusOS: one key of a native mouse-and-keyboard cloud game.
    fn keyboard(&self, vkey: u8, pressed: bool) {
        if vkey == 0
            || !self.cloud_stream.load(Ordering::Relaxed)
            || !self.controller.input_active()
        {
            return;
        }
        self.controller
            .input_queue()
            .lock()
            .enqueue_keyboard_frame(nexus_proto::input::models::KeyboardFrame { vkey, pressed });
        self.controller.orchestrator().input_ready();
    }

    /// NexusOS: mouse movement (y down), wheel (120 a notch, up positive) and buttons of
    /// a native mouse-and-keyboard cloud game.
    fn mouse(&self, dx: i32, dy: i32, wheel: i32, buttons: u8) {
        if !self.cloud_stream.load(Ordering::Relaxed) || !self.controller.input_active() {
            return;
        }
        self.controller.input_queue().lock().enqueue_mouse_frame(
            nexus_proto::input::models::MouseFrame {
                dx,
                dy,
                wheel_y: wheel,
                buttons,
                ..Default::default()
            },
        );
        self.controller.orchestrator().input_ready();
    }
}

/// Median round trip and mean absolute difference between neighbours.
pub fn rtt_and_jitter(samples: &[f64]) -> (f64, f64) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let median = sorted[sorted.len() / 2];
    let jitter = if samples.len() < 2 {
        0.0
    } else {
        samples.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (samples.len() - 1) as f64
    };
    (median, jitter)
}

/// Builds one input frame; flips the Y axes (GameController up = +1, protocol up = -1).
pub fn gamepad_frame(
    index: u8,
    buttons: u16,
    sticks: [f32; 4],
    triggers: [f32; 2],
) -> GamepadInputFrame {
    let c = |v: f32| {
        if v.is_finite() {
            v.clamp(-1.0, 1.0)
        } else {
            0.0
        }
    };
    let t = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    GamepadInputFrame {
        gamepad_index: index,
        buttons: GamepadButtons(buttons & !1),
        left_thumb: Vec2::new(c(sticks[0]), -c(sticks[1])),
        right_thumb: Vec2::new(c(sticks[2]), -c(sticks[3])),
        triggers: Vec2::new(t(triggers[0]), t(triggers[1])),
    }
}

impl NexusCore {
    fn build(host: Host, config: &Value) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .thread_name("nexus-ios")
            .enable_all()
            .build()
            .map_err(|e| format!("runtime: {e}"))?;
        let _guard = runtime.enter();

        let http: Arc<dyn HttpTransport> =
            Arc::new(ReqwestTransport::new().map_err(|e| format!("http: {e}"))?);
        let store: Arc<dyn TokenStore> = Arc::new(KeyringTokenStore::with_backend(
            "ios-keychain",
            Arc::new(Keychain(host)),
        ));
        let auth = Arc::new(MicrosoftAuthService::new(Arc::clone(&http), store));
        let api = Arc::new(XCloudApiClient::new(Arc::clone(&http)));
        let home_api =
            Arc::new(XCloudApiClient::new(Arc::clone(&http)).with_home_auth(Arc::clone(&auth)));
        let xbl = Arc::new(XboxLiveClient::new(Arc::clone(&http)));
        let catalog = Arc::new(GamePassCatalogClient::new(Arc::clone(&http)));

        let webrtc = Arc::new(WebRtcTransport::new());
        let transport: Arc<dyn Transport> = Arc::clone(&webrtc) as Arc<dyn Transport>;
        let mut settings = default_settings();
        if let Some(locale) = config.get("locale").and_then(Value::as_str) {
            settings.locale = locale.to_owned();
        }
        let controller = StreamController::new(
            Some(Arc::clone(&auth)),
            Some(Arc::clone(&api)),
            Arc::clone(&transport),
            settings.clone(),
        )
        .map_err(|e| format!("stream controller: {e}"))?;
        controller.set_home_api(Some(Arc::clone(&home_api)));

        // Audio plays from Rust (CoreAudio through cpal); the Swift host sets the
        // AVAudioSession category before the first stream.
        let audio = Arc::new(Mutex::new(AudioOutput::new()));
        let audio_sink = {
            let audio = Arc::clone(&audio);
            Box::new(move |pcm: &[i16], rate: u32, channels: u32| {
                audio
                    .lock()
                    .push(pcm, rate, u16::try_from(channels).unwrap_or(2));
            })
        };
        let (events_tx, pipeline_events) = crossbeam_channel::bounded(64);
        let pacing = pacer::FramePacing::new(move |au: &[u8]| host.video(au));
        pacing.set_smoothness(pacer::Smoothness::default());
        let pipeline = NativeMediaPipeline::new(
            transport.rtcp_sender(),
            SwiftVideo(pacing.clone()),
            audio_sink,
            events_tx,
        );
        webrtc.set_configurable_media_sink(Box::new(Pipeline(pipeline)));

        let inner = Arc::new(Inner {
            host,
            runtime: runtime.handle().clone(),
            auth,
            api,
            home_api,
            xbl,
            catalog,
            http,
            web_token: Mutex::new(Default::default()),
            xuid: Mutex::new(String::new()),
            controller,
            audio,
            pipeline_events,
            sign_in: Mutex::new(None),
            signed_in: AtomicBool::new(false),
            settings: Mutex::new(settings),
            pacing,
            touch: Mutex::new(Default::default()),
            renewal: renewal::Renewal::default(),
            stop: AtomicBool::new(false),
            cloud_stream: AtomicBool::new(false),
        });
        let pump = {
            let inner = Arc::clone(&inner);
            std::thread::Builder::new()
                .name("nexus-ios-pump".into())
                .spawn(move || inner.pump())
                .map_err(|e| format!("pump thread: {e}"))?
        };
        drop(_guard);
        Ok(Self {
            runtime,
            inner,
            pump: Some(pump),
        })
    }
}

impl Drop for NexusCore {
    fn drop(&mut self) {
        let _guard = self.runtime.enter();
        self.inner.stop.store(true, Ordering::Release);
        self.inner.controller.stop_streaming();
        self.inner.pacing.shutdown();
        if let Some(pump) = self.pump.take() {
            let _ = pump.join();
        }
    }
}

/// The engine's log file (this launch), set from `logPath` in the config.
static LOG_FILE: std::sync::OnceLock<parking_lot::Mutex<Option<(std::fs::File, u64)>>> =
    std::sync::OnceLock::new();
static LOG_PATH: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
/// Stop writing past this so the log can't grow without bound.
const LOG_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Writes log lines to stderr and, when set up, to the log file.
struct LogWriter;

impl std::io::Write for LogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        if let Some(file) = LOG_FILE.get() {
            let mut file = file.lock();
            if let Some((handle, written)) = file.as_mut()
                && *written < LOG_MAX_BYTES
                && handle.write_all(buf).is_ok()
            {
                *written += buf.len() as u64;
            }
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn init_logging(log_path: Option<std::path::PathBuf>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Some(path) = log_path {
            // Keep the previous launch's log as `.1`.
            let mut previous = path.as_os_str().to_owned();
            previous.push(".1");
            let _ = std::fs::rename(&path, previous);
            let file = std::fs::File::create(&path).ok().map(|f| (f, 0));
            let _ = LOG_FILE.set(parking_lot::Mutex::new(file));
            let _ = LOG_PATH.set(path);
        }
        let filter = tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(|| LogWriter)
            .try_init();
    });
}

/// A copy of this launch's and the previous launch's log with tokens, account and
/// console ids, e-mail and IP addresses removed, written next to the log.
fn export_log() -> Result<std::path::PathBuf, String> {
    let path = LOG_PATH.get().ok_or("Logging isn't set up")?;
    let mut previous = path.as_os_str().to_owned();
    previous.push(".1");
    let older = std::fs::read_to_string(std::path::PathBuf::from(previous)).unwrap_or_default();
    let current = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut report = nexus_diagnostics::Report::new();
    report.section(
        "App",
        format!("NexusOS for iOS, engine {}", env!("CARGO_PKG_VERSION")),
    );
    report.section("This launch", current);
    if !older.is_empty() {
        report.section("Previous launch", older);
    }
    let out = path.with_file_name("NexusOS-log.txt");
    std::fs::write(&out, report.render()).map_err(|e| e.to_string())?;
    Ok(out)
}

unsafe fn json_arg(text: *const c_char) -> Value {
    if text.is_null() {
        return Value::Null;
    }
    // SAFETY: the caller passes a valid NUL-terminated string.
    let raw = unsafe { CStr::from_ptr(text) };
    serde_json::from_slice(raw.to_bytes()).unwrap_or(Value::Null)
}

// ---------------------------------------------------------------------------- exports

/// Creates the core. `config_json` may be NULL or `{"locale":"en-GB"}`. Returns NULL on
/// failure (an `error` event explains why).
///
/// # Safety
/// `callbacks` must point to a valid struct; see `NexusCore.h` for lifetime rules.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_core_new(
    config_json: *const c_char,
    callbacks: *const NexusCallbacks,
) -> *mut NexusCore {
    // SAFETY: forwarded from the caller.
    let config = unsafe { json_arg(config_json) };
    init_logging(
        config["logPath"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(std::path::PathBuf::from),
    );
    if callbacks.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: checked non-null; the struct is copied.
    let host = Host(unsafe { *callbacks });
    match std::panic::catch_unwind(|| NexusCore::build(host, &config)) {
        Ok(Ok(core)) => Box::into_raw(Box::new(core)),
        Ok(Err(message)) => {
            host.event(&json!({ "type": "error", "context": "start", "message": message }));
            std::ptr::null_mut()
        }
        Err(_) => std::ptr::null_mut(),
    }
}

/// Runs one JSON command, e.g. `{"cmd":"signIn"}`. Never blocks on the network.
///
/// # Safety
/// `core` must come from `nexus_core_new`; `command_json` must be a valid C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_core_command(core: *mut NexusCore, command_json: *const c_char) {
    // SAFETY: caller contract.
    let Some(core) = (unsafe { core.as_ref() }) else {
        return;
    };
    // SAFETY: caller contract.
    let command = unsafe { json_arg(command_json) };
    let _guard = core.runtime.enter();
    core.inner.command(command);
}

/// Controller state, sampled by the host (about 125 times a second while streaming).
/// `buttons` uses the xCloud bit layout in `NexusCore.h`; sticks follow GameController
/// (up = +1); triggers are 0…1.
///
/// # Safety
/// `core` must come from `nexus_core_new`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nexus_core_gamepad(
    core: *mut NexusCore,
    index: u8,
    buttons: u16,
    left_x: f32,
    left_y: f32,
    right_x: f32,
    right_y: f32,
    left_trigger: f32,
    right_trigger: f32,
) {
    // SAFETY: caller contract.
    if let Some(core) = unsafe { core.as_ref() } {
        core.inner.gamepad(
            index,
            buttons,
            [left_x, left_y, right_x, right_y],
            [left_trigger, right_trigger],
        );
    }
}

/// NexusOS: a key for a cloud game with native mouse and keyboard (Windows key code,
/// see `nexus_key_vk`). Ignored outside cloud streams.
///
/// # Safety
/// `core` must come from `nexus_core_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_core_keyboard(core: *mut NexusCore, vkey: u8, pressed: bool) {
    // SAFETY: caller contract.
    if let Some(core) = unsafe { core.as_ref() } {
        core.inner.keyboard(vkey, pressed);
    }
}

/// NexusOS: mouse input for a cloud game with native mouse and keyboard: movement in
/// pixels (y down), the wheel (120 per notch, up positive) and the held buttons
/// (1 left, 2 right, 4 middle, 8 back, 16 forward). Ignored outside cloud streams.
///
/// # Safety
/// `core` must come from `nexus_core_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_core_mouse(
    core: *mut NexusCore,
    dx: i32,
    dy: i32,
    wheel: i32,
    buttons: u8,
) {
    // SAFETY: caller contract.
    if let Some(core) = unsafe { core.as_ref() } {
        core.inner.mouse(dx, dy, wheel, buttons);
    }
}

/// Stops any stream and frees the core. Waits for the host loop to finish, so no
/// callback runs after this returns.
///
/// # Safety
/// `core` must come from `nexus_core_new` and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_core_free(core: *mut NexusCore) {
    if !core.is_null() {
        // SAFETY: created by Box::into_raw in nexus_core_new.
        drop(unsafe { Box::from_raw(core) });
    }
}

/// The engine version string (static, do not free).
#[unsafe(no_mangle)]
pub extern "C" fn nexus_core_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast()
}

#[cfg(test)]
mod tests;
