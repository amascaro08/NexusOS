//! The contract between the egui UI and the controllers.
//!
//! The Qt app exposed `QObject`s with `Q_PROPERTY`s and signals to QML. Here every
//! controller publishes an immutable-by-the-UI *snapshot* behind a lock and accepts
//! *commands* over a channel. The UI thread reads snapshots once per frame and never
//! blocks on a controller; controllers run on tokio (or their own threads) and call
//! [`Repaint`] after changing a snapshot so eframe redraws.
//!
//! Field names follow the `Q_PROPERTY` names of `SessionController`, `LibraryController`
//! and `StreamController` (snake_case) so the QML ports map one to one.

use std::collections::HashMap;
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};
use nexus_proto::library_filter::LibraryFilter;
use nexus_proto::models::LibraryCard;
use nexus_proto::streaming_types::{StreamLifecycleState, StreamingStatsSnapshot};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

/// Asks the UI to redraw. Controllers call it after every snapshot change.
/// Backed by `egui::Context::request_repaint` in the app and by a no-op in tests.
pub type Repaint = Arc<dyn Fn() + Send + Sync>;

pub fn noop_repaint() -> Repaint {
    Arc::new(|| {})
}

/// A controller as the UI sees it: the latest snapshot plus a command inbox.
#[derive(Clone)]
pub struct Handle<S, C> {
    snapshot: Arc<RwLock<S>>,
    commands: Sender<C>,
}

impl<S: Clone, C> Handle<S, C> {
    /// Creates the UI side; the controller keeps the returned `Receiver` and the
    /// `Arc<RwLock<S>>` it writes to.
    pub fn new(initial: S) -> (Self, Arc<RwLock<S>>, Receiver<C>) {
        let snapshot = Arc::new(RwLock::new(initial));
        let (tx, rx) = crossbeam_channel::unbounded();
        (
            Self {
                snapshot: snapshot.clone(),
                commands: tx,
            },
            snapshot,
            rx,
        )
    }

    /// A handle with no controller behind it (smoke mode, UI tests, previews).
    pub fn detached(initial: S) -> Self {
        Self::new(initial).0
    }

    pub fn read(&self) -> S {
        self.snapshot.read().clone()
    }

    pub fn with<R>(&self, f: impl FnOnce(&S) -> R) -> R {
        f(&self.snapshot.read())
    }

    /// Sends a command; a detached handle silently drops it.
    pub fn send(&self, command: C) {
        let _ = self.commands.send(command);
    }
}

// ----------------------------------------------------------------------------- session

/// `SessionController::AuthState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AuthState {
    #[default]
    Unknown,
    Unauthenticated,
    Authenticating,
    Authenticated,
    Error,
}

impl AuthState {
    /// The string the QML switched on (`session.state`).
    pub fn name(self) -> &'static str {
        match self {
            AuthState::Unknown => "unknown",
            AuthState::Unauthenticated => "unauthenticated",
            AuthState::Authenticating => "authenticating",
            AuthState::Authenticated => "authenticated",
            AuthState::Error => "error",
        }
    }
}

/// `SessionController` properties.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionSnapshot {
    pub state: AuthState,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    /// `DeviceCodeInfo::signInUrl()`: the URL the UI opens.
    pub sign_in_url: String,
    pub last_error: String,
    pub is_busy: bool,
    pub status_text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SessionCommand {
    RestoreSession,
    BeginSignIn,
    CancelSignIn,
    SignOut,
}

pub type SessionHandle = Handle<SessionSnapshot, SessionCommand>;

// ----------------------------------------------------------------------------- library

/// One row of `LibraryController::shelves`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shelf {
    pub id: String,
    pub title: String,
    pub items: Vec<LibraryCard>,
}

/// One entry of `LibraryController::featureGroups`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FeatureGroup {
    pub id: String,
    pub title: String,
    pub count: usize,
    /// The group's feature names, sorted case-insensitively (`features` in the
    /// `QVariantMap`); `FilterMenu` lists them under the group title.
    pub features: Vec<String>,
}

/// `LibraryController` properties.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LibrarySnapshot {
    /// Changes whenever the controller publishes a new library snapshot.
    pub revision: u64,
    /// `items` / `gameModel`: the filtered, sorted cards for the grid.
    pub items: Vec<LibraryCard>,
    /// `allItems`.
    pub all_items: Vec<LibraryCard>,
    /// `shelfModel` content: the cards of the shelf chosen with `SetBrowseShelf`.
    pub browse_shelf: String,
    /// `shelves`: id/title plus a ≤20-card preview (`items.mid(0, 20)`) per shelf.
    pub shelves: Vec<Shelf>,
    /// `m_shelfItems`: the full card list of every shelf, by shelf id; what the
    /// Q_INVOKABLE `shelfItems(shelfId)` returned.
    pub shelf_items: HashMap<String, Vec<LibraryCard>>,
    pub feature_groups: Vec<FeatureGroup>,
    pub query: String,
    pub filter: LibraryFilter,
    pub is_loading: bool,
    pub status_text: String,
    pub last_error: String,
    /// The server rejected the session; offer sign-in instead of retrying stale credentials.
    pub authentication_required: bool,
}

impl LibrarySnapshot {
    pub fn is_empty(&self) -> bool {
        self.all_items.is_empty()
    }
    pub fn game_count(&self) -> usize {
        self.items.len()
    }
    /// `shelfItems(shelfId)`: the full list, not the preview in [`Shelf::items`].
    pub fn shelf_items(&self, shelf_id: &str) -> &[LibraryCard] {
        self.shelf_items
            .get(shelf_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
    pub fn item_by_id(&self, title_id: &str) -> Option<&LibraryCard> {
        self.all_items.iter().find(|c| c.title_id == title_id)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LibraryCommand {
    /// `refresh(force)`.
    Refresh {
        force: bool,
    },
    SetQuery(String),
    SetFilter(LibraryFilter),
    SetBrowseShelf(String),
    /// Store language/market for catalog text (`de-DE`); reloads a loaded library.
    SetLocale(String),
    /// Hide titles the account is not entitled to; reloads a loaded library.
    SetLicensedOnly(bool),
    /// The account signed out: drop what is kept on disk for its next launch.
    ForgetAccount,
}

pub type LibraryHandle = Handle<LibrarySnapshot, LibraryCommand>;

// ----------------------------------------------------------------------------- stream

/// Local sampler observations, never proof of remote delivery.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputSourceStats {
    pub active: bool,
    pub focused: bool,
    pub connected: bool,
    pub samples: u64,
    pub button_samples: u64,
    pub physical_a_samples: u64,
    pub filtered_a_samples: u64,
    pub queued_a_samples: u64,
}

/// Native PC counters; no host identity or transport secrets.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct PcTransportStats {
    /// Accepted decoder queue submissions, never presented/received packet counts.
    pub decoder_submitted: u64,
    pub decoder_queue_full: u64,
    pub decoder_unavailable: u64,
    pub recovery_gated: u64,
    pub audio_decode_errors: u64,
    pub audio_output_busy: u64,
    pub audio_concealment_requests: u64,
    pub callback_panics: u64,
    pub keyframe_requests: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StreamSnapshot {
    pub lifecycle: StreamLifecycleState,
    pub status_text: String,
    pub title_id: String,
    pub title_name: String,
    pub hero_image: String,
    pub error: String,
    /// `active`: the stream view is shown (from launch until the user closes it).
    pub active: bool,
    pub hud_enabled: bool,
    pub stats: StreamingStatsSnapshot,
    pub pipeline_stats_ready: bool,
    pub startup_history: nexus_stream::startup::History,
    pub startup_preparation: Option<nexus_stream::startup::Preparation>,
    pub input_source: InputSourceStats,
    pub input_path: Option<nexus_stream::orchestrator::InputPathStats>,
    /// Local request captured at launch; not server acknowledgement.
    pub requested_size: Option<(u32, u32)>,
    /// Latest accepted decoded output, independently of server metadata.
    pub decoded_size: Option<(u32, u32)>,
    pub decode_stats: nexus_stream::pipeline::DecodeStats,
    pub video_stats: nexus_proto::video_jitter::Stats,
    /// `nativeVideo`: the transport owns the media pipeline (native path).
    pub native_video: bool,
    /// `gpuVideo`: frames are IOSurface-backed and drawn through nexus-gpu.
    pub gpu_video: bool,
    /// `videoFrameSerial`: increments on mailbox publication after optional pacing;
    /// not mailbox consumption, GPU rendering or presentation. Zero until first publish.
    pub video_frame_serial: u64,
    pub video_visible: Option<bool>,
    /// Decoder callback outputs before the optional frame pacer.
    pub decoded_available_serial: u64,
    /// Cumulative bounded-pacer input drops since application start, not frame loss.
    pub pacer_input_drops: u64,
    pub pacer_evictions: u64,
    pub timestamp_pacing_stats: crate::timestamp_pacer::Stats,
    pub audio_health: Option<AudioHealth>,
    pub presentation: Option<crate::presentation::Snapshot>,
    pub output_timing: crate::output_timing::OutputStats,
    pub mailbox_stats: Option<nexus_media::MailboxStats>,
    /// `outputHeight` / `upscaled` as reported by the renderer.
    pub output_height: u32,
    pub upscaled: bool,
    /// The upscaler actually running, as the HUD prints it after the output height:
    /// `"FSR"`, `"FX"` (MetalFX) or empty (`VideoRenderer::upscaler_label`).
    pub upscaler_label: String,
    /// Per-stage latency for the HUD (ms). Zero when unknown.
    pub decode_ms_avg: f64,
    pub decode_ms_max: f64,
    pub gpu_ms: f64,
    pub frame_age_ms: f64,
    /// Jitter wait (first RTP packet of the access unit → access unit emitted), average
    /// and maximum over the pipeline's 1 s stats window.
    pub jitter_ms_avg: f64,
    pub jitter_ms_max: f64,
    /// Estimated render-completion age: decoder output → GPU completed submission for the
    /// frame (`VideoRenderer::last_present_latency_ms`). wgpu runs that completion callback
    /// only when the device is polled, i.e. on the next UI frame's submit, so the value is
    /// an upper bound quantised to the UI frame period (docs/perf.md, "frame age at GPU
    /// done"). This does not measure compositor presentation or actual display timing.
    pub present_ms: f64,
    /// `GamepadInputSource::connected` / `controllerName`.
    pub controller_connected: bool,
    pub controller_name: String,
    pub input_focused: bool,
    /// NexusOS: incremented each time the controller asked for the local guide
    /// (Command Center, View+Menu or a paddle set to "guide").
    pub guide_requests: u64,
    /// NexusOS: incremented for quick access (Armoury Crate's Guide+A chord, or a paddle).
    pub quick_requests: u64,
    /// NexusOS: incremented when a paddle asked to toggle the diagnostics overlay.
    pub diagnostics_requests: u64,
    pub stutter_mark_requests: u64,
    /// NexusOS: incremented when a paddle asked for a screenshot of the stream.
    pub screenshot_requests: u64,
    /// NexusOS: the active stream is Remote Play to a console (not Cloud Gaming).
    pub is_home: bool,
    /// Native PC stream; Xbox service/network metrics are unavailable for this source.
    pub is_pc: bool,
    pub pc_stats: Option<PcTransportStats>,
    /// NexusOS: the command that started the current stream (to reconnect after sleep).
    pub last_start: Option<StreamCommand>,
    /// NexusOS: the stream is being reconnected automatically.
    pub reconnecting: bool,
}

impl StreamSnapshot {
    pub fn connected(&self) -> bool {
        self.lifecycle == StreamLifecycleState::Connected
    }
    pub fn resolution_height(&self) -> i32 {
        self.stats.negotiated_height
    }
    pub fn resolution_width(&self) -> i32 {
        self.stats.negotiated_width
    }
    pub fn bitrate_mbps(&self) -> f64 {
        f64::from(self.stats.bitrate_kbps) / 1000.0
    }
}

/// Which trigger a keyboard/pointer command addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerSide {
    Left,
    Right,
}

// `ApplySettings` carries the whole settings struct; commands are rare (user actions),
// so boxing it would only add noise.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum StreamCommand {
    StartCloudStream {
        title_id: String,
        title_name: String,
        hero_image: String,
    },
    /// NexusOS: Xbox Remote Play to `server_id` (from `/v6/servers/home`).
    StartHomeStream {
        server_id: String,
        console_name: String,
    },
    /// Saved host identifier only: private addresses, pins and keys stay off the UI contract.
    StartPcStream {
        host_id: String,
        app_id: u32,
        title_name: String,
    },
    StopStreaming,
    /// Play on a console was focused: check ahead (read-only) so the start is quicker.
    PrewarmRemotePlay,
    SetHudEnabled(bool),
    /// Re-apply live settings before the next launch (`applySettings`).
    ApplySettings(AppSettings),
    /// `GamepadInputSource` keyboard entry points. `name` uses the C++ button names
    /// (a, b, x, y, menu, view, dpad-up/down/left/right, left-shoulder, right-shoulder,
    /// left-thumb, right-thumb, left-trigger, right-trigger).
    SetKey {
        name: String,
        pressed: bool,
    },
    SetLeftStick {
        x: f64,
        y: f64,
    },
    SetRightStick {
        x: f64,
        y: f64,
    },
    /// NexusOS: native mouse input for a cloud game that supports mouse and keyboard.
    SendMouse(nexus_proto::input::models::MouseFrame),
    /// NexusOS: a native key press or release for such a game.
    SendKeyboard(nexus_proto::input::models::KeyboardFrame),
    SetTrigger {
        side: TriggerSide,
        value: f64,
    },
    ReleaseAll,
    SetInputFocused(bool),
    /// Suppress per-frame UI work while streaming behind the dashboard. Media,
    /// watchdog and network work continue; returning mirrors the latest frame.
    SetVideoVisible(bool),
    /// Reported by the stream view after the renderer ran (`setOutput`). `present_ms` is
    /// the renderer's last present latency (see [`StreamSnapshot::present_ms`]);
    /// `upscaler_label` is the renderer's HUD suffix (see [`StreamSnapshot::upscaler_label`]).
    SetOutput {
        height: u32,
        upscaled: bool,
        upscaler_label: &'static str,
        gpu_ms: f64,
        frame_age_ms: f64,
        present_ms: f64,
    },
}

pub type StreamHandle = Handle<StreamSnapshot, StreamCommand>;

/// App-lifetime atomic audio counters, sampled on the existing one-Hz host gate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioHealth {
    /// Output samples zero-filled by the callback when its ring ran dry.
    pub underrun_samples: u64,
    /// Chunks omitted for ring capacity or device-open failure; not solely overflow.
    pub dropped_chunks: u64,
}

/// Where the stream view gets decoded frames: the reader half of the media mailbox.
/// Only the UI thread locks it, once per frame.
pub type VideoSource = Arc<parking_lot::Mutex<nexus_media::MailboxReader>>;

// ----------------------------------------------------------------------------- settings

/// `core/Settings.h` keys. Persisted as JSON by `settings.rs`; the UI edits a copy and
/// sends it back with `StreamCommand::ApplySettings` / `SettingsCommand`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub hud_enabled: bool,
    /// "auto" | "720p" | "1080p" | "1440p" | "1080pHQ" (see `StreamResolutionMode`).
    pub resolution_profile: String,
    pub preferred_frame_rate: i32,
    pub locale: String,
    pub preferred_region: String,
    pub prefer_ipv6: bool,
    pub deadzone: f64,
    pub invert_y: bool,
    pub swap_ab: bool,
    pub trigger_sensitivity: f64,
    pub vibration_intensity: f64,
    /// New in the Rust port: "immediate" (default for the stream view) | "fifo".
    pub present_mode: String,
    /// wgpu request, not a measurement of the compositor's queue depth.
    pub desired_frame_latency: u32,
    pub match_stream_refresh: bool,
    /// New in the Rust port: FSR sharpness 0..2 and an upscaler on/off switch.
    pub upscale_enabled: bool,
    /// Local GPU output target height (1080, 1440 or 2160).
    pub upscale_height: u32,
    pub sharpness: f32,
    /// New in the Rust port: which upscaler runs when `upscale_enabled`: "fsr" (default)
    /// or "metalfx" (macOS, `--features metalfx`; falls back to FSR when unavailable).
    /// `NEXUSOS_UPSCALER` overrides it (`nexus_gpu::UPSCALER_ENV`).
    pub upscaler: String,
    /// New in the Rust port: decode with VAAPI on Linux (opt-in, read at start-up).
    /// `NEXUSOS_SOFTWARE_VIDEO` still forces software decoding.
    pub hardware_decode: bool,
    /// New in the Rust port: list only titles the account is entitled to (subscription
    /// or purchase).
    pub licensed_only: bool,
    // ---- NexusOS additions ----
    /// `battery`, `balanced`, `quality` or `custom` (see `profiles::StreamProfile`).
    pub stream_profile: String,
    /// Xbox button during a stream: `guide` (NexusOS guide) or `console` (forward it).
    pub guide_button: String,
    /// View+Menu opens the NexusOS guide during a stream.
    pub guide_chord: bool,
    /// ROG Ally M1 (left rear paddle) action id (see `nexus_input::system_buttons`).
    pub paddle_left: String,
    /// ROG Ally M2 (right rear paddle) action id.
    pub paddle_right: String,
    /// Gyro aiming: `off`, `aiming` (left trigger held) or `always`.
    pub gyro_mode: String,
    /// Gyro aiming strength (stick tilt per rad/s), 0.25–4.
    pub gyro_sensitivity: f64,
    pub gyro_invert_x: bool,
    pub gyro_invert_y: bool,
    /// NexusOS session only: ask gamescope for 60 Hz while a stream plays.
    pub stream_refresh_60: bool,
    /// `off`, `static`, `game` (artwork colour) or `screen` (live video colour).
    pub rgb_mode: String,
    /// The static RGB colour, `#rrggbb`.
    pub rgb_color: String,
    /// Power profile to switch to while streaming (`""` = leave it alone).
    pub stream_power_profile: String,
    /// Navigation sounds.
    pub ui_sounds: bool,
    /// A short chime when NexusOS starts (only with navigation sounds on).
    pub startup_sound: bool,
    /// A light controller rumble when you press A or B in menus (never in a game).
    pub menu_rumble: bool,
    /// Start in fullscreen.
    pub fullscreen: bool,
    /// Power limit (watts) to set through steamos-manager while streaming (0 = leave it).
    pub stream_tdp_watts: u32,
    /// Explicit streaming efficiency policy; existing manual behaviour is the default.
    pub power_mode: crate::power_policy::Mode,
    /// Experimental installed Steam provider; no scans until explicitly enabled.
    pub local_steam_enabled: bool,
    /// Experimental native Sunshine provider; no host requests while disabled.
    pub pc_streaming_enabled: bool,
    pub notification_dnd: bool,
    pub notification_categories: u8,
    pub smart_resume: bool,
    pub ui_scale_percent: u32,
    pub reduced_motion: bool,
    pub dashboard_artwork: bool,
    /// Before the system sleeps, end the stream cleanly; after waking, reconnect.
    pub sleep_reconnect: bool,
    /// Experimental: show VA-API frames without copying them through system memory.
    pub zero_copy_video: bool,
    /// Check GitHub for a newer NexusOS release at start-up.
    pub update_check: bool,
    /// Desktop Mode: start through Steam's NexusOS shortcut so Steam applies NexusOS's
    /// controller configuration instead of its Desktop Layout.
    pub desktop_via_steam: bool,
    /// Cap Remote Play requests at 1080p; lower profiles remain lower and service output may differ.
    pub remote_play_1080p: bool,
    /// Remote Play bitrate request in kbps; 0 keeps the quality profile's.
    pub remote_play_bitrate_kbps: u32,
    /// Experimental: offer H.264 High profile to the console (falls back on retry).
    pub remote_play_high_profile: bool,
    /// Experimental: faster repeat requests for lost video on home networks.
    pub fast_local_recovery: bool,
    /// "Ride out Wi-Fi pauses": no added delay on a clean link; a short video cushion
    /// grows during a run of Wi-Fi gaps and shrinks again once the link is clean.
    pub gap_cushion: bool,
    /// Consoles whose answer to a High-profile offer was unusable: every start then
    /// lost about 15 s to a failed first attempt. Kept so later starts skip it.
    pub high_profile_refused: Vec<String>,
    /// Check ahead, when Play on a console is focused, so the start skips a step.
    pub prewarm_remote_play: bool,
    /// Reconnect automatically when the stream freezes or the connection drops.
    pub auto_reconnect: bool,
    /// Hold one frame back for evenly spaced frames (about one frame of extra delay).
    pub smooth_playback: bool,
    /// Experimental receiver network policy, applied on the next connection.
    pub adaptive_network: bool,
    /// 0 uses the selected profile ceiling; never raises that profile's ceiling.
    pub bitrate_ceiling_kbps: u32,
    pub timestamp_pacing: bool,
    pub pacing_preference: String,
    /// Turn Wi-Fi power saving off while streaming (needs `nexusos --enable-wifi-tuning`).
    pub wifi_tuning: bool,
    /// Show friends, presence and achievements (read-only Xbox Live data, on demand).
    pub social_enabled: bool,
    /// High-contrast interface: stronger borders, brighter secondary text.
    pub high_contrast: bool,
    /// FSR presets: sharpen streams already at display size with one RCAS pass.
    pub sharpen_native: bool,
    /// Home rails in order (`home_layout` ids) and the hidden ones.
    pub home_order: Vec<String>,
    pub home_hidden: Vec<String>,
    /// Menus only: B confirms and A goes back.
    pub menu_swap_ab: bool,
    /// Menus only: held-direction repeat speed (`slow`, `normal`, `fast`).
    pub nav_repeat: String,
    /// Explicit opt-in to public, structured GitHub diagnostics after a stream ends.
    pub auto_submit_stutters: bool,
    pub stutter_threshold_ms: u32,
    pub profile_prompts: bool,
    pub profile_bindings: crate::profile_matching::Bindings,
    pub session_profiles: crate::session_profiles::Profiles,
    pub intelligence_enabled: bool,
    pub intelligence_preference: crate::intelligence::Preference,
    /// Mouse and keyboard in games: `auto` (native where the cloud game supports it,
    /// a mapped controller elsewhere), `controller` or `off` (`nexus_input::mkb::MkbMode`).
    pub mkb_mode: String,
    /// Mouse look speed for the mapped controller (1.0 = default).
    pub mouse_sensitivity: f64,
    /// Mouse forward looks down on the mapped controller.
    pub mouse_invert_y: bool,
    /// Your key map (key name → action id); empty = the default map.
    pub key_map: std::collections::BTreeMap<String, String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            hud_enabled: false,
            // `Settings::resolutionProfile()` defaults to "p1440" (core/Settings.cpp:21).
            resolution_profile: "1080p".into(),
            preferred_frame_rate: 60,
            locale: "en-US".into(),
            preferred_region: String::new(),
            prefer_ipv6: false,
            deadzone: 0.15,
            invert_y: false,
            swap_ab: false,
            // `Settings::triggerSensitivity()` defaults to 0.5 (core/Settings.cpp:89).
            trigger_sensitivity: 0.5,
            vibration_intensity: 1.0,
            present_mode: "immediate".into(),
            desired_frame_latency: 1,
            match_stream_refresh: false,
            upscale_enabled: true,
            upscale_height: 1080,
            sharpness: 0.25,
            upscaler: "fsr".into(),
            // VA-API on AMD is the point of a handheld build; the decoder falls back to
            // software when VA-API cannot open.
            hardware_decode: true,
            licensed_only: false,
            stream_profile: "balanced".into(),
            guide_button: "guide".into(),
            guide_chord: true,
            paddle_left: "guide".into(),
            paddle_right: "none".into(),
            gyro_mode: "off".into(),
            gyro_sensitivity: 1.0,
            gyro_invert_x: false,
            gyro_invert_y: false,
            stream_refresh_60: false,
            rgb_mode: "off".into(),
            rgb_color: "#107c10".into(),
            stream_power_profile: String::new(),
            ui_sounds: true,
            startup_sound: true,
            menu_rumble: true,
            fullscreen: true,
            stream_tdp_watts: 0,
            power_mode: Default::default(),
            local_steam_enabled: false,
            pc_streaming_enabled: false,
            notification_dnd: false,
            notification_categories: 15,
            smart_resume: false,
            ui_scale_percent: 100,
            reduced_motion: false,
            dashboard_artwork: true,
            sleep_reconnect: true,
            zero_copy_video: false,
            update_check: true,
            desktop_via_steam: true,
            remote_play_1080p: true,
            remote_play_bitrate_kbps: 0,
            remote_play_high_profile: false,
            fast_local_recovery: false,
            gap_cushion: true,
            high_profile_refused: Vec::new(),
            prewarm_remote_play: true,
            wifi_tuning: true,
            social_enabled: true,
            high_contrast: false,
            sharpen_native: true,
            home_order: crate::home_layout::default_order(),
            home_hidden: Vec::new(),
            menu_swap_ab: false,
            nav_repeat: "normal".into(),
            auto_submit_stutters: false,
            stutter_threshold_ms: 50,
            profile_prompts: false,
            profile_bindings: Default::default(),
            session_profiles: Default::default(),
            intelligence_enabled: false,
            intelligence_preference: Default::default(),
            mkb_mode: "auto".into(),
            mouse_sensitivity: 1.0,
            mouse_invert_y: false,
            key_map: Default::default(),
            auto_reconnect: true,
            smooth_playback: false,
            adaptive_network: false,
            bitrate_ceiling_kbps: 0,
            timestamp_pacing: false,
            pacing_preference: "balanced".into(),
        }
    }
}

// ----------------------------------------------------------------------------- app

/// Everything the UI needs, built by `services.rs` / `app.rs`.
#[derive(Clone)]
pub struct Controllers {
    pub session: SessionHandle,
    pub library: LibraryHandle,
    pub stream: StreamHandle,
    pub video: VideoSource,
    pub settings: Arc<RwLock<AppSettings>>,
    /// `AppController::streamingAvailable`.
    pub streaming_available: bool,
    pub app_version: String,
}
