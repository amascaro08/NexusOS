//! Port of qt/src/streaming/SignalingOrchestrator.{h,cpp} ([`SignalingOrchestrator`]) and
//! qt/src/app/StreamController.{h,cpp} ([`StreamController`]).
//!
//! The C++ orchestrator is a `QObject` living on the GUI thread: every bridge signal,
//! timer and coroutine continuation runs serialised on that thread. Here:
//!
//! * All mutable state sits in one `Mutex<State>`; every entry point (public method,
//!   transport event, timer, connect step) locks it, mutates, collects the
//!   [`ChannelAction`]s the sans-IO channels return and executes them against the
//!   [`Transport`] before releasing the lock. The transport never calls back into the
//!   orchestrator synchronously (it only emits events on a channel), so holding the
//!   lock across `transport.send` is safe and keeps the C++ ordering.
//! * `runConnect` (a Qt coroutine) is a tokio task; `QTimer::singleShot(2000)` retries,
//!   the 1 s stats poll, the input flush loop and the control keyframe timer are tokio
//!   tasks too. Timers run on tokio's timer wheel: measured on this machine (macOS,
//!   8 ms deadline loop, two busy tasks as noise) `sleep_until` has a mean interval
//!   error of 0.24 ms, p99 2.0 ms, which equals a dedicated `std::thread` loop
//!   (0.52 ms mean, p99 1.9 ms). Nothing is gained by a thread, so the input loop
//!   stays on tokio.
//! * The transport's crossbeam event receiver is bridged by a dedicated std thread
//!   (`xcloud-orchestrator-events`) that blocks on `recv` and calls
//!   [`SignalingOrchestrator::handle_transport_event`] directly. It exits when the
//!   orchestrator is dropped or the transport closes its sender.
//! * Qt signals become [`OrchestratorEvent`]s on a `tokio::sync::broadcast` channel
//!   ([`SignalingOrchestrator::subscribe`]). Getters (`lifecycle`, `stats`, ...) read
//!   the latest value synchronously, as the Qt properties did.
//! * The media pipeline is not owned here (`pipeline.rs`): the host feeds
//!   [`RuntimeSignal`]s (`videoRecoveryNeeded`, decoded frame size) through
//!   [`SignalingOrchestrator::signal`].
//!
//! Time inside the orchestrator is `tokio::time::Instant` based so that
//! `tokio::time::pause()` tests run the 125 Hz loop and the 1 s poll in virtual time.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use nexus_proto::channels::chat::ChatChannel;
use nexus_proto::channels::control::{ChannelAction, ControlChannel};
use nexus_proto::channels::input::InputChannel;
use nexus_proto::channels::message::{MessageChannel, TitleInfo, TouchControlsHint};
use nexus_proto::input::packet::VibrationReport;
use nexus_proto::input::queue::InputQueue;
use nexus_proto::models::{IceCandidatePayload, StreamDimensions};
use nexus_proto::preferences::{
    StreamKind, StreamPreferences, StreamResolutionMode, stream_resolution_from_string,
};
use nexus_proto::sdp::ice::IceProcessor;
use nexus_proto::sdp::processor::{
    ProcessOptions, format_sdp_for_logging, process_local_sdp, process_remote_sdp,
};
use nexus_proto::sdp::utils::ufrag_from_sdp;
use nexus_proto::streaming_config::{StreamingConfig, quality_tier_profile, resolution_alias};
use nexus_proto::streaming_types::{
    DataChannelKind, PeerConnectionState, SessionDescription, StreamError, StreamErrorCode,
    StreamLifecycleState, StreamingStatsSnapshot, stream_lifecycle_name,
};
use nexus_webrtc::{Transport, TransportEvent};
use nexus_xbox::auth::MicrosoftAuthService;
use nexus_xbox::client::XCloudApiClient;
use nexus_xbox::session::{IntermediateState, SessionState, StreamSession};
use parking_lot::Mutex;
use tokio::runtime::Handle;
use tokio::sync::{Notify, broadcast, mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::startup::{History, Outcome, Stage, Tracker};
use crate::{Error, Result};

const LOG: &str = "Streaming";
const CONTROLLER_LOG: &str = "StreamController";

fn signaling_error_code(error: &nexus_xbox::Error) -> StreamErrorCode {
    match error {
        nexus_xbox::Error::Auth(_) | nexus_xbox::Error::Status { status: 401, .. } => {
            StreamErrorCode::Authentication
        }
        _ => StreamErrorCode::Signaling,
    }
}

/// `m_maxAttempts`: a session can come up with a dead media path (ICE connects, DTLS
/// never answers); a fresh session re-rolls that server-side fault.
pub const MAX_ATTEMPTS: u32 = 2;
/// `QTimer::singleShot(2000, startAttempt)`.
pub const RETRY_DELAY: Duration = Duration::from_millis(2000);
/// `m_statsTimer->setInterval(1000)`.
pub const STATS_INTERVAL: Duration = Duration::from_millis(1000);
/// `waitUntil*(pollIntervalMs = 1000, ...)`.
pub const SESSION_POLL_INTERVAL: Duration = Duration::from_millis(1000);
/// How long a pre-start "no active session" check stays valid.
pub const PREWARM_FRESH: Duration = Duration::from_secs(30);
/// Pre-start checks run at most this often.
pub const PREWARM_MIN_INTERVAL: Duration = Duration::from_secs(20);

/// NexusOS: outcome of [`SignalingOrchestrator::prewarm_home`].
#[derive(Debug, Clone, Copy)]
struct Prewarm {
    kind: StreamKind,
    at: std::time::Instant,
    clear: bool,
}

impl Prewarm {
    fn is_fresh_clear(&self, kind: StreamKind, now: std::time::Instant) -> bool {
        self.clear && self.kind == kind && now.saturating_duration_since(self.at) < PREWARM_FRESH
    }
}

/// Upper bound for the best-effort stale-session cleanup before a start.
pub const STALE_CLEANUP_TIMEOUT: Duration = Duration::from_secs(6);
/// `waitUntilReadyOrProvisioned(1000, 300000, ...)` for cloud sessions.
pub const CLOUD_PROVISION_TIMEOUT: Duration = Duration::from_millis(300_000);
/// `waitUntilProvisioned(1000, 60000, ...)` / `waitUntilReady(1000, 60000)`.
pub const PROVISIONED_TIMEOUT: Duration = Duration::from_millis(60_000);
/// `m_session->startKeepalive(30)`.
pub const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(30);
/// The `for (i < 300) delay(100)` wait for the peer connection to report connected.
pub const CONNECT_WAIT_TIMEOUT: Duration = Duration::from_millis(300 * 100);
/// NexusOS: the same wait on a Remote Play attempt that still has a retry left. A
/// working path confirms in under a second, so a first attempt that has found none
/// after this long gives way to the retry, which tries the other address strategy.
pub const FIRST_ATTEMPT_CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// NexusOS: how long the `/connect` step waits for a sign-in pass still being fetched.
pub const USER_TOKEN_WAIT: Duration = Duration::from_secs(20);
/// The poll step of that wait.
pub const CONNECT_WAIT_STEP: Duration = Duration::from_millis(100);
/// Capacity of the [`OrchestratorEvent`] broadcast channel.
pub const EVENT_CAPACITY: usize = 256;

/// The queue the input crate enqueues controller frames into and the input channel
/// flushes at 125 Hz. Same shape as `nexus_input::source::SharedInputQueue`.
pub type SharedInputQueue = Arc<Mutex<InputQueue>>;

/// `SignalingOrchestrator::DisconnectIntent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DisconnectIntent {
    #[default]
    Reconnectable,
    UserInitiated,
    ServerInitiated,
    ReconnectTransition,
}

/// Everything the C++ orchestrator emitted as a signal.
#[derive(Debug, Clone, PartialEq)]
pub enum OrchestratorEvent {
    /// `lifecycleChanged(state)`.
    Lifecycle(StreamLifecycleState),
    /// `waitingForResources(estimatedWaitSeconds)`.
    WaitingForResources(i32),
    /// `statsChanged()`, carrying the snapshot `stats()` now returns.
    StatsChanged(StreamingStatsSnapshot),
    /// `errorOccurred(error)`.
    Error(StreamError),
    /// `serverInitiatedDisconnect()` (the message channel's
    /// `/streaming/sessionLifetimeManagement/serverInitiatedDisconnect`).
    ServerInitiatedDisconnect,
    /// `videoTrackAvailable()`.
    VideoTrackAvailable,
    /// The failed peer is closed; the host can now flush any last media callbacks.
    FailedMediaStopped,
    /// The `setVibrationHandler` callback.
    Vibration(VibrationReport),
    /// NexusOS: the game asked for a touch layout (only sent while touch input is
    /// reported on).
    TouchControls(TouchControlsHint),
    /// NexusOS: the console named the running title. `home` is true on Remote Play.
    TitleInfo { info: TitleInfo, home: bool },
}

/// Signals the host feeds from the media pipeline / renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeSignal {
    /// `WebRtcBridge::videoRecoveryNeeded`: the decoder lost sync; ask for a keyframe
    /// over the control channel (once the control startup completed).
    VideoRecoveryNeeded,
    /// Dimensions of the latest decoded frame, for a decoder that runs outside the
    /// transport. Picked up by the next stats poll: it fills `negotiated_width/height`
    /// when the transport's `collect_stats` reports none, and is authoritative over
    /// the input channel's server metadata, which may describe a different server
    /// surface or an earlier stream size. It never changes `stats()` on its own.
    DecodedResolution { width: u32, height: u32 },
}

/// `optionsFromConfig(config, native)`.
fn options_from_config(config: &StreamingConfig, native: bool) -> ProcessOptions {
    let mut options = ProcessOptions {
        stereo_audio: config.stereo_audio_enabled,
        ..ProcessOptions::default()
    };
    if !native {
        options.max_video_bitrate_kbps = config.max_video_bitrate_kbps;
        options.max_audio_bitrate_kbps = config.max_audio_bitrate_kbps;
        options.preferred_video_codec = config.preferred_sdp_codec.clone();
        options.max_video_frame_rate = config.requested_video_max_frame_rate;
        options.h264_profile_level_id_override = config.h264_fallback_profile_level_id.clone();
    } else {
        // The native client declares its capability through the message channel
        // rather than `b=AS`, and its offer template must stay intact.
        options.inject_bitrate_lines = false;
        options.max_video_frame_rate = 0;
        options.scale_video_caps_to_1080 = config.scale_video_caps_to_1080;
        options.h264_profile_level_id = config.h264_profile_level_id.clone();
    }
    options
}

/// `QUuid::createUuid()` folded into the `MessageChannel::with_seed` seed.
fn random_seed() -> u64 {
    let (hi, lo) = uuid::Uuid::new_v4().as_u64_pair();
    hi ^ lo.rotate_left(17)
}

#[derive(Default)]
struct Tasks {
    connect: Option<JoinHandle<()>>,
    retry: Option<JoinHandle<()>>,
    stats: Option<JoinHandle<()>>,
    channel_timer: Option<JoinHandle<()>>,
    intermediate: Option<JoinHandle<()>>,
}

impl Tasks {
    fn abort_all(&mut self) {
        for handle in [
            self.connect.take(),
            self.retry.take(),
            self.stats.take(),
            self.channel_timer.take(),
            self.intermediate.take(),
        ]
        .into_iter()
        .flatten()
        {
            handle.abort();
        }
    }
}

fn replace_task(slot: &mut Option<JoinHandle<()>>, handle: Option<JoinHandle<()>>) {
    if let Some(old) = slot.take() {
        old.abort();
    }
    *slot = handle;
}

/// Client-side input readiness. Accepted sends are transport enqueues, not Xbox ACKs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct InputPathStats {
    pub control_open: bool,
    pub input_open: bool,
    pub message_ready: bool,
    pub authorization_started: bool,
    pub flush_running: bool,
    pub enqueue_successes: u64,
    pub enqueue_failures: u64,
}

/// The members of the C++ class, guarded by one mutex.
struct State {
    config: StreamingConfig,
    preferences: StreamPreferences,

    session: Option<Arc<StreamSession>>,
    control: Option<ControlChannel>,
    input: Option<InputChannel>,
    message: Option<MessageChannel>,
    chat: Option<ChatChannel>,
    /// NexusOS: whether on-screen touch input is reported to the game.
    touch_input_enabled: bool,
    /// NexusOS: the official touch bundle loaded for this stream's game.
    touch_bundle: Option<(String, String)>,

    lifecycle: StreamLifecycleState,
    last_error: StreamError,
    disconnect_intent: DisconnectIntent,
    stats: StreamingStatsSnapshot,

    diagnostics_polling: bool,
    control_startup_completed: bool,
    control_open: bool,
    input_open: bool,
    message_ready: bool,
    cancelled: bool,
    /// `QHash<int, bool>`; a BTreeMap keeps the replay order deterministic.
    desired_gamepad_state: BTreeMap<i32, bool>,
    server_width: u32,
    server_height: u32,
    decoded_width: u32,
    decoded_height: u32,

    kind: StreamKind,
    target_id: String,
    user_token: String,
    /// NexusOS: the `/connect` sign-in pass when it is fetched alongside the start.
    user_token_source: Option<watch::Receiver<Option<String>>>,
    /// NexusOS: STUN servers from the last Remote Play session's traversal hints, used
    /// by the next offer, which is gathered before this session's hints arrive.
    home_stun_servers: Vec<String>,
    attempt: u32,
    max_attempts: u32,
    failure_cleaned: bool,
    browser_ice_retry: bool,
    /// NexusOS: a Remote Play attempt offering High profile failed; later attempts of
    /// this connect offer the standard profile.
    high_profile_fallback: bool,
    /// NexusOS: result of the last pre-start check that no session is active.
    prewarm: Option<Prewarm>,
    /// NexusOS: this attempt reached the wait for a network path (candidates from both
    /// sides applied). Only a failure from there on says the address strategy is wrong.
    path_checked: bool,
    /// NexusOS: this attempt's answer could not be applied.
    answer_rejected: bool,
    /// NexusOS: consoles whose answer to a High-profile offer could not be applied;
    /// later connects to them offer the standard profile from the first attempt.
    high_profile_refused: std::collections::HashSet<String>,

    tasks: Tasks,
    startup: Tracker,
}

impl State {
    fn new() -> Self {
        Self {
            config: StreamingConfig::defaults(),
            preferences: StreamPreferences::default(),
            session: None,
            control: None,
            input: None,
            message: None,
            chat: None,
            touch_input_enabled: false,
            touch_bundle: None,
            lifecycle: StreamLifecycleState::Idle,
            last_error: StreamError::default(),
            disconnect_intent: DisconnectIntent::Reconnectable,
            stats: StreamingStatsSnapshot::default(),
            diagnostics_polling: false,
            control_startup_completed: false,
            control_open: false,
            input_open: false,
            message_ready: false,
            cancelled: false,
            desired_gamepad_state: BTreeMap::new(),
            server_width: 0,
            server_height: 0,
            decoded_width: 0,
            decoded_height: 0,
            kind: StreamKind::Cloud,
            target_id: String::new(),
            user_token: String::new(),
            user_token_source: None,
            home_stun_servers: Vec::new(),
            attempt: 0,
            max_attempts: MAX_ATTEMPTS,
            failure_cleaned: false,
            browser_ice_retry: false,
            high_profile_fallback: false,
            prewarm: None,
            path_checked: false,
            answer_rejected: false,
            high_profile_refused: Default::default(),
            tasks: Tasks::default(),
            startup: Tracker::default(),
        }
    }

    /// Earliest deadline of the input flush loop and the control keyframe timer.
    fn next_timer_due_ms(&self) -> Option<u64> {
        let input = self.input.as_ref().and_then(InputChannel::next_tick_due_ms);
        let control = self
            .control
            .as_ref()
            .and_then(ControlChannel::next_keyframe_request_due_ms);
        match (input, control) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}

struct Shared {
    api: Option<Arc<XCloudApiClient>>,
    /// NexusOS: the xHome (Remote Play) API client. Uses the `xhome` GSSV offering's host
    /// and token, which differ from the xCloud ones `api` carries.
    home_api: Mutex<Option<Arc<XCloudApiClient>>>,
    auth: Option<Arc<MicrosoftAuthService>>,
    transport: Arc<dyn Transport>,
    runtime: Handle,
    input_queue: SharedInputQueue,
    events: broadcast::Sender<OrchestratorEvent>,
    state: Mutex<State>,
    /// Latest `ConnectionStateChanged`, for the connect task's wait.
    peer_state: watch::Sender<PeerConnectionState>,
    /// Serialize peer creation/closure, always before taking the state lock.
    peer_lifecycle: Mutex<()>,
    /// NexusOS: held for a whole offer (create + local description + gathering), so a
    /// retry's offer never interleaves with a previous attempt's still-running one.
    offer_gate: Mutex<()>,
    /// Woken whenever a channel deadline may have changed.
    timers_changed: Notify,
    clock_start: tokio::time::Instant,
}

impl Shared {
    /// Milliseconds since construction on the (pausable) tokio clock. Replaces the
    /// `uptime()` QElapsedTimer the channels were fed.
    fn now_ms(&self) -> u64 {
        tokio::time::Instant::now()
            .saturating_duration_since(self.clock_start)
            .as_millis() as u64
    }

    fn emit(&self, event: OrchestratorEvent) {
        // No subscriber is not an error: the Qt signal had no slots either.
        let _ = self.events.send(event);
    }

    fn set_lifecycle(&self, state: &mut State, lifecycle: StreamLifecycleState) {
        if state.lifecycle == lifecycle {
            return;
        }
        state.lifecycle = lifecycle;
        self.emit(OrchestratorEvent::Lifecycle(lifecycle));
    }

    /// `fail(code, message)`: retries a dead media path with a fresh session (the
    /// native client's policy); authentication and configuration failures are not
    /// retryable.
    fn fail(
        self: &Arc<Self>,
        state: &mut State,
        code: StreamErrorCode,
        message: impl Into<String>,
    ) {
        let message = message.into();
        let retryable = matches!(
            code,
            StreamErrorCode::WebRtc | StreamErrorCode::Signaling | StreamErrorCode::Network
        );
        let retrying = retryable && !state.cancelled && state.attempt < state.max_attempts;
        state.startup.finish(
            if retrying {
                Outcome::Retrying
            } else {
                Outcome::Failed
            },
            tokio::time::Instant::now(),
        );
        if let Some(attempt) = state.startup.current() {
            tracing::info!(target: LOG, "Connection timing (attempt {}, failed): {}", attempt.number, attempt.summary());
        }
        if retrying {
            if state.kind == StreamKind::Home
                && state.path_checked
                && self.transport.connection_state() != PeerConnectionState::Connected
            {
                // Try the other strategy: all families after IPv4-first, or the
                // IPv4-first baseline after an all-families start. Only when no path
                // was found: a failure before that (a rejected answer, say) says
                // nothing about which addresses work, so the strategy stays.
                state.browser_ice_retry = !state.config.dual_stack_first;
            } else if state.kind == StreamKind::Home {
                tracing::info!(target: LOG, "Failure before the path check; keeping the address strategy for the retry");
            }
            if state.kind == StreamKind::Home && !state.config.h264_profile_level_id.is_empty() {
                if state.answer_rejected && !state.high_profile_fallback {
                    tracing::info!(target: LOG, "The console's answer to the High profile offer was unusable; using the standard profile for it from now on");
                    let target = state.target_id.clone();
                    state.high_profile_refused.insert(target);
                }
                state.high_profile_fallback = true;
            }
            tracing::warn!(
                target: LOG,
                "attempt {} failed ({}); retrying",
                state.attempt,
                message
            );
            state.last_error = StreamError::new(code, message);
            self.set_lifecycle(state, StreamLifecycleState::Provisioning);
            let shared = Arc::clone(self);
            let retry = self.runtime.spawn(async move {
                tokio::time::sleep(RETRY_DELAY).await;
                shared.start_attempt();
            });
            replace_task(&mut state.tasks.retry, Some(retry));
            return;
        }

        // Stop asynchronous progress from promoting a real failed session back to Connected.
        if state.session.is_some() {
            state.cancelled = true;
        }
        state.last_error = StreamError::new(code, message);
        tracing::error!(
            target: LOG,
            "Stream failed [{}]: {}",
            state.last_error.code_name(),
            state.last_error.message
        );
        self.set_lifecycle(state, StreamLifecycleState::Failed);
        self.emit(OrchestratorEvent::Error(state.last_error.clone()));
    }

    /// `installChannels`.
    fn install_channels(self: &Arc<Self>, state: &mut State) {
        self.teardown_channels(state);
        state.control_startup_completed = false;

        let profile = quality_tier_profile(state.preferences.resolution);
        state
            .config
            .apply_quality_tier(state.preferences.resolution);

        let mut control = ControlChannel::new(
            i32::try_from(state.config.keyframe_request_interval_seconds).unwrap_or(i32::MAX),
        );
        control.configure_video_preference(
            state.config.video_width_hint,
            state.config.video_height_hint,
            state.config.preferred_frame_rate,
            Some(state.config.preferred_color_range.as_str()),
        );
        state.control = Some(control);
        state.input = Some(InputChannel::new());

        let mut message = MessageChannel::new(StreamDimensions {
            width: profile.width,
            height: profile.height,
        })
        .with_seed(random_seed());
        let _ = message.set_touch_input_enabled(state.touch_input_enabled);
        let _ = message.set_touch_bundle(state.touch_bundle.clone());
        message.configure_device_capabilities(
            profile.width,
            profile.height,
            state.config.max_bitrate_kbps,
            state.config.preferred_frame_rate,
        );
        state.message = Some(message);
        state.chat = Some(ChatChannel::new());

        let shared = Arc::clone(self);
        let timer = self
            .runtime
            .spawn(async move { shared.channel_timer_loop().await });
        replace_task(&mut state.tasks.channel_timer, Some(timer));
    }

    /// `teardownChannels`.
    fn teardown_channels(&self, state: &mut State) {
        if let Some(control) = state.control.as_mut() {
            control.destroy();
        }
        if let Some(input) = state.input.as_mut() {
            input.destroy();
        }
        if let Some(message) = state.message.as_mut() {
            message.destroy();
        }
        if let Some(chat) = state.chat.as_mut() {
            chat.destroy();
        }
        state.control = None;
        state.input = None;
        state.message = None;
        state.chat = None;
        state.control_startup_completed = false;
        state.control_open = false;
        state.input_open = false;
        state.message_ready = false;
        replace_task(&mut state.tasks.channel_timer, None);
    }

    /// `startInputWhenReady`: SCTP association readiness alone does not mean the
    /// xCloud application handshake has completed. Match green-nx: authorize, attach,
    /// then input.
    fn start_input_when_ready(&self, state: &mut State) {
        if !state.message_ready || !state.control_open {
            return;
        }
        let now = self.now_ms();
        let mut actions = Vec::new();
        let (Some(control), Some(input)) = (state.control.as_mut(), state.input.as_mut()) else {
            return;
        };
        if !state.control_startup_completed {
            tracing::info!(
                target: LOG,
                "Message handshake acknowledged; authorizing controller input"
            );
            actions.extend(control.on_open(now));
            state.control_startup_completed = true;
            for (index, connected) in &state.desired_gamepad_state {
                actions.extend(control.send_gamepad_changed(*index, *connected));
            }
            actions
                .extend(control.send_user_requested_resolution(resolution_alias(
                    state.preferences.resolution,
                )));
        }
        if state.input_open {
            let mut queue = self.input_queue.lock();
            actions.extend(input.on_open(&mut *queue, now));
        }
        self.execute(state, actions);
        self.timers_changed.notify_one();
    }

    /// `onBridgeChannelOpened`.
    fn on_channel_opened(&self, state: &mut State, kind: DataChannelKind) {
        match kind {
            DataChannelKind::Control => {
                state.control_open = true;
                self.start_input_when_ready(state);
            }
            DataChannelKind::Input => {
                state.input_open = true;
                self.start_input_when_ready(state);
            }
            DataChannelKind::Message => {
                if let Some(message) = state.message.as_mut() {
                    let actions = message.on_channel_open();
                    self.execute(state, actions);
                }
            }
            DataChannelKind::Chat => {
                if let Some(chat) = state.chat.as_ref() {
                    let actions = chat.on_channel_open();
                    self.execute(state, actions);
                }
            }
        }
    }

    /// Performs the channels' actions: sends go to the transport (a binary send on
    /// the input channel is immediately completed with `on_send_result`, the
    /// `QFutureWatcher` of the C++), events are mapped onto the orchestrator's own
    /// handlers and signals. FIFO, so follow-up actions keep the C++ order.
    fn execute(&self, state: &mut State, actions: Vec<ChannelAction>) {
        let mut queue: VecDeque<ChannelAction> = actions.into();
        while let Some(action) = queue.pop_front() {
            match action {
                ChannelAction::SendText { kind, text } => {
                    if let Err(error) = self.transport.send_text(kind, &text) {
                        tracing::warn!(target: LOG, "send_text on {kind:?} failed: {error}");
                    }
                }
                ChannelAction::SendBinary { kind, bytes } => {
                    let ok = match self.transport.send(kind, &bytes) {
                        Ok(()) => true,
                        Err(error) => {
                            tracing::debug!(target: LOG, "send on {kind:?} failed: {error}");
                            false
                        }
                    };
                    if kind == DataChannelKind::Input
                        && let Some(input) = state.input.as_mut()
                    {
                        queue.extend(input.on_send_result(ok));
                    }
                }
                ChannelAction::HandshakeCompleted => {
                    state.message_ready = true;
                    self.start_input_when_ready(state);
                }
                ChannelAction::ServerMetadata { width, height } => {
                    state.server_width = width;
                    state.server_height = height;
                    if let Some(message) = state.message.as_mut() {
                        queue.extend(
                            message.send_dimensions_changed(StreamDimensions { width, height }),
                        );
                    }
                    self.emit(OrchestratorEvent::StatsChanged(state.stats.clone()));
                }
                ChannelAction::Vibration(report) => {
                    self.emit(OrchestratorEvent::Vibration(report));
                }
                ChannelAction::ServerInitiatedDisconnect => {
                    tracing::info!(target: LOG, "Server initiated disconnect");
                    self.emit(OrchestratorEvent::ServerInitiatedDisconnect);
                }
                ChannelAction::ProtocolMessage { target, payload } => {
                    if let Some(hint) = TouchControlsHint::parse(&target, &payload) {
                        tracing::info!(target: LOG, "Touch layout hint from the game: {hint:?}");
                        self.emit(OrchestratorEvent::TouchControls(hint));
                    } else if let Some(info) = TitleInfo::parse(&target, &payload) {
                        let home = state.kind == StreamKind::Home;
                        tracing::info!(target: LOG, "Running title: {info:?}");
                        self.emit(OrchestratorEvent::TitleInfo { info, home });
                    } else {
                        tracing::debug!(target: LOG, "Protocol message: {target}");
                    }
                }
                ChannelAction::MessageReceived { text } => {
                    tracing::trace!(target: LOG, "Message channel rx: {text}");
                }
                ChannelAction::FlushTelemetry { hz, jitter_ms } => {
                    tracing::debug!(
                        target: "InputChannel",
                        "input flush {hz:.1} Hz, jitter {jitter_ms:.2} ms"
                    );
                }
            }
        }
    }

    /// The bridge-signal slots of the C++ constructor.
    fn handle_transport_event(self: &Arc<Self>, event: TransportEvent) {
        match event {
            TransportEvent::ConnectionStateChanged(peer) => {
                tracing::info!(target: LOG, "Peer connection state: {peer:?}");
                self.peer_state.send_replace(peer);
            }
            TransportEvent::ChannelOpened(kind) => {
                let mut state = self.state.lock();
                self.on_channel_opened(&mut state, kind);
            }
            TransportEvent::DataReceived { kind, data } => {
                if kind != DataChannelKind::Input {
                    return;
                }
                let mut state = self.state.lock();
                if let Some(input) = state.input.as_mut() {
                    let actions = input.on_binary(&data);
                    self.execute(&mut state, actions);
                }
            }
            TransportEvent::TextReceived { kind, text } => {
                if kind != DataChannelKind::Message {
                    return;
                }
                let mut state = self.state.lock();
                if let Some(message) = state.message.as_mut() {
                    let actions = message.on_text_message(&text);
                    self.execute(&mut state, actions);
                }
            }
            TransportEvent::Failed(message) => {
                {
                    let mut state = self.state.lock();
                    if state.cancelled || state.failure_cleaned {
                        return;
                    }
                    self.fail(&mut state, StreamErrorCode::WebRtc, message);
                }
                self.finish_failed_attempt();
            }
            TransportEvent::CandidateGathered(_)
            | TransportEvent::VideoTrackReceived
            | TransportEvent::AudioTrackReceived => {}
        }
    }

    /// `WebRtcBridge::videoRecoveryNeeded` slot.
    fn video_recovery_needed(&self) {
        let mut state = self.state.lock();
        if !state.control_startup_completed {
            return;
        }
        let Some(control) = state.control.as_ref() else {
            return;
        };
        tracing::info!(
            target: LOG,
            "Video recovery: requesting keyframe over control channel"
        );
        let actions = control.request_keyframe(true);
        self.execute(&mut state, actions);
    }

    /// Records the latest decoded frame size. In the C++ the pipeline wrote it into
    /// the snapshot `collectStats` returns; here the decoder runs outside the
    /// transport, so the host feeds it and the stats timer slot ([`Self::poll_stats`])
    /// folds it in. Like the C++, nothing else touches `stats` or emits
    /// `statsChanged` between polls.
    fn decoded_resolution(&self, width: u32, height: u32) {
        let mut state = self.state.lock();
        state.decoded_width = width;
        state.decoded_height = height;
    }

    /// The `QTimer` replacement for `InputChannel::m_timer` (125 Hz flush) and
    /// `ControlChannel::m_keyframeTimer`: sleeps until the earliest channel deadline,
    /// ticks, repeats. Re-evaluated whenever `timers_changed` fires.
    async fn channel_timer_loop(self: Arc<Self>) {
        loop {
            let due = self.state.lock().next_timer_due_ms();
            match due {
                None => self.timers_changed.notified().await,
                Some(due) => {
                    let delay = due.saturating_sub(self.now_ms());
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(delay)) => self.tick_channels(),
                        _ = self.timers_changed.notified() => {}
                    }
                }
            }
        }
    }

    fn tick_channels(&self) {
        let mut state = self.state.lock();
        let now = self.now_ms();
        let mut actions = Vec::new();
        if let Some(input) = state.input.as_mut() {
            let mut queue = self.input_queue.lock();
            actions.extend(input.tick(&mut *queue, now));
        }
        if let Some(control) = state.control.as_mut() {
            actions.extend(control.tick(now));
        }
        self.execute(&mut state, actions);
    }

    /// `startStatsPolling`.
    fn start_stats_polling(self: &Arc<Self>, state: &mut State) {
        if state.tasks.stats.is_some() {
            return;
        }
        let shared = Arc::clone(self);
        let handle = self.runtime.spawn(async move {
            let mut interval = tokio::time::interval_at(
                tokio::time::Instant::now() + STATS_INTERVAL,
                STATS_INTERVAL,
            );
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                shared.poll_stats();
            }
        });
        state.tasks.stats = Some(handle);
    }

    fn stop_stats_polling(&self, state: &mut State) {
        replace_task(&mut state.tasks.stats, None);
    }

    /// The stats timer slot.
    fn poll_stats(&self) {
        let mut stats = self.transport.collect_stats();
        let mut state = self.state.lock();
        // Decoded frame dimensions are authoritative. Input-channel metadata may
        // describe a different server surface or an earlier stream size.
        //
        // The transport's snapshot carries them when its media sink decodes inline
        // (the C++ `NativeMediaPipeline` shape), so whatever it reports wins whenever
        // it is > 0: a later size change there must always show. The host-fed
        // [`RuntimeSignal::DecodedResolution`] stands in for that when the transport
        // reports nothing, and the server metadata is the last resort.
        if (stats.negotiated_width <= 0 || stats.negotiated_height <= 0)
            && state.decoded_width > 0
            && state.decoded_height > 0
        {
            stats.negotiated_width = i32::try_from(state.decoded_width).unwrap_or(i32::MAX);
            stats.negotiated_height = i32::try_from(state.decoded_height).unwrap_or(i32::MAX);
        }
        if (stats.negotiated_width <= 0 || stats.negotiated_height <= 0)
            && state.server_width > 0
            && state.server_height > 0
        {
            stats.negotiated_width = i32::try_from(state.server_width).unwrap_or(i32::MAX);
            stats.negotiated_height = i32::try_from(state.server_height).unwrap_or(i32::MAX);
        }
        if state.input.is_some() && stats.renderer_mode.is_empty() {
            stats.renderer_mode = "webrtc".to_owned();
        }
        state.stats = stats.clone();
        self.emit(OrchestratorEvent::StatsChanged(stats));
    }

    /// `resetForConnect`.
    fn reset_for_connect(self: &Arc<Self>, state: &mut State) {
        state.cancelled = false;
        state.path_checked = false;
        state.answer_rejected = false;
        state.failure_cleaned = false;
        state.last_error = StreamError::default();
        state.disconnect_intent = DisconnectIntent::Reconnectable;
        state.stats = StreamingStatsSnapshot::default();
        state.server_width = 0;
        state.server_height = 0;
        state.decoded_width = 0;
        state.decoded_height = 0;
        self.install_channels(state);
    }

    /// `startAttempt` plus the synchronous prologue of `runConnect` (everything up
    /// to its first `co_await` ran inline in the C++ too).
    fn start_attempt(self: &Arc<Self>) {
        let mut state = self.state.lock();
        if state.cancelled {
            tracing::debug!(
                target: LOG,
                "stream attempt {} skipped: connect was cancelled",
                state.attempt + 1
            );
            return;
        }
        state.attempt += 1;
        let attempt = state.attempt;
        let timing_token = state.startup.begin(attempt, tokio::time::Instant::now());
        tracing::info!(
            target: LOG,
            "starting stream attempt {} of {}",
            state.attempt,
            state.max_attempts
        );

        self.reset_for_connect(&mut state);
        self.set_lifecycle(&mut state, StreamLifecycleState::StartingSession);

        let api = match state.kind {
            StreamKind::Home => self.home_api.lock().clone(),
            StreamKind::Cloud => self.api.clone(),
        };
        let Some(api) = api else {
            self.fail(
                &mut state,
                StreamErrorCode::Unsupported,
                "Streaming is not configured",
            );
            drop(state);
            self.finish_failed_attempt();
            return;
        };

        let kind = state.kind;
        let target_id = state.target_id.clone();
        let user_token = state.user_token.clone();
        let shared = Arc::clone(self);
        let connect = self.runtime.spawn(async move {
            shared
                .run_connect(api, kind, target_id, user_token, timing_token)
                .await
        });
        replace_task(&mut state.tasks.connect, Some(connect));
    }

    fn cancelled(&self) -> bool {
        self.state.lock().cancelled
    }

    fn fail_now(self: &Arc<Self>, code: StreamErrorCode, message: impl Into<String>) {
        {
            let mut state = self.state.lock();
            if state.cancelled {
                return;
            }
            self.fail(&mut state, code, message);
        }
        self.finish_failed_attempt();
        self.close_orphan_offer();
    }

    /// NexusOS: the offer is made alongside the session start, so a start that failed
    /// before it had a session may still have a peer gathering; close it.
    fn close_orphan_offer(&self) {
        let _peer = self.peer_lifecycle.lock();
        {
            let mut state = self.state.lock();
            if state.lifecycle != StreamLifecycleState::Failed || state.session.is_some() {
                return;
            }
            state.cancelled = true;
        }
        self.transport.close();
    }

    /// Release terminal failure resources without replacing the error with Disconnected.
    /// The peer guard prevents a delayed cleanup from closing a newly created peer.
    fn finish_failed_attempt(self: &Arc<Self>) {
        let _peer = self.peer_lifecycle.lock();
        let session = {
            let mut state = self.state.lock();
            if state.lifecycle != StreamLifecycleState::Failed
                || state.failure_cleaned
                || state.session.is_none()
            {
                return;
            }
            state.failure_cleaned = true;
            state.cancelled = true;
            replace_task(&mut state.tasks.connect, None);
            replace_task(&mut state.tasks.retry, None);
            replace_task(&mut state.tasks.intermediate, None);
            self.stop_stats_polling(&mut state);
            self.teardown_channels(&mut state);
            state.session.take()
        };
        if let Some(session) = session {
            session.stop_keepalive();
            self.runtime.spawn(async move {
                // Best-effort server cleanup is bounded and never changes the visible error.
                if !matches!(
                    tokio::time::timeout(Duration::from_secs(5), session.stop()).await,
                    Ok(Ok(()))
                ) {
                    tracing::debug!(target: LOG, "Failed session server cleanup did not complete");
                }
            });
        }
        self.transport.close();
        self.emit(OrchestratorEvent::FailedMediaStopped);
        tracing::info!(target: LOG, "Stopped terminal stream background resources; error retained");
    }

    fn set_lifecycle_now(&self, lifecycle: StreamLifecycleState) {
        let mut state = self.state.lock();
        if state.cancelled
            && !matches!(
                lifecycle,
                StreamLifecycleState::Failed
                    | StreamLifecycleState::Disconnected
                    | StreamLifecycleState::Disconnecting
            )
        {
            return;
        }
        self.set_lifecycle(&mut state, lifecycle);
    }

    /// NexusOS: creates this attempt's offer and gathers its candidates on a blocking
    /// thread, so it overlaps the session start. `None` when the attempt was cancelled
    /// or superseded before the offer was made.
    fn spawn_offer(
        self: &Arc<Self>,
        kind: StreamKind,
    ) -> JoinHandle<Option<std::result::Result<String, String>>> {
        let (attempt, config, dual_stack, stun) = {
            let state = self.state.lock();
            let mut config = state.config.clone();
            if state.high_profile_fallback && !config.h264_profile_level_id.is_empty() {
                tracing::info!(target: LOG, "Retrying with the standard H.264 profile");
                config.h264_profile_level_id.clear();
            }
            // The Remote Play retry also offers IPv6 (or the first attempt, where IPv6
            // is known or likely to be the way home, such as on mobile data).
            let dual_stack = kind == StreamKind::Home && state.browser_ice_retry;
            let stun = if kind == StreamKind::Home {
                state.home_stun_servers.clone()
            } else {
                Vec::new()
            };
            (state.attempt, config, dual_stack, stun)
        };
        let shared = Arc::clone(self);
        self.runtime.spawn_blocking(move || {
            let _offer = shared.offer_gate.lock();
            let started = std::time::Instant::now();
            let native = shared.transport.rtcp_sender().is_some();
            let offered = {
                let _peer = shared.peer_lifecycle.lock();
                {
                    let state = shared.state.lock();
                    if state.cancelled || state.attempt != attempt {
                        return None;
                    }
                }
                shared.transport.configure_stun_servers(&stun);
                shared.transport.set_dual_stack(dual_stack);
                shared.transport.create_offer(&config)
            };
            let offer = match offered {
                Ok(offer) => offer,
                Err(error) => return Some(Err(error.to_string())),
            };
            let processed = process_local_sdp(&offer.sdp, &options_from_config(&config, native));
            if config.log_local_sdp_offer {
                tracing::info!(target: LOG, "{}", format_sdp_for_logging(&processed, true));
            }
            {
                let state = shared.state.lock();
                if state.cancelled || state.attempt != attempt {
                    return None;
                }
            }
            if let Err(error) = shared.transport.set_local_description(&SessionDescription {
                kind: "offer".to_owned(),
                sdp: processed.clone(),
            }) {
                return Some(Err(error.to_string()));
            }
            tracing::info!(
                target: LOG,
                "Offer and local candidates ready in {} ms (alongside session start)",
                started.elapsed().as_millis()
            );
            Some(Ok(processed))
        })
    }

    /// NexusOS: the sign-in pass fetched alongside the start, once it arrives. Empty
    /// when there is none or it took longer than [`USER_TOKEN_WAIT`].
    async fn wait_for_user_token(&self) -> String {
        let source = self.state.lock().user_token_source.clone();
        let Some(mut source) = source else {
            return String::new();
        };
        let token = tokio::time::timeout(USER_TOKEN_WAIT, async {
            source
                .wait_for(Option::is_some)
                .await
                .ok()
                .and_then(|value| value.clone())
        })
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
        if !token.is_empty() {
            self.state.lock().user_token = token.clone();
        }
        token
    }

    /// The asynchronous remainder of `runConnect`.
    async fn run_connect(
        self: Arc<Self>,
        api: Arc<XCloudApiClient>,
        kind: StreamKind,
        target_id: String,
        msa_user_token: String,
        timing_token: u64,
    ) {
        let timing = |stage: Stage| {
            let mut state = self.state.lock();
            if state
                .startup
                .mark(timing_token, stage, tokio::time::Instant::now())
            {
                tracing::info!(target: LOG, stage = ?stage, history = ?state.startup.snapshot(),
                    "Connection setup observation; not first displayed picture");
            }
        };
        // NexusOS: the offer (and candidate gathering) does not depend on the session,
        // so it runs while the session starts and the console gets ready.
        let early_offer = self.spawn_offer(kind);
        // The service allows one session per account; clear any left behind. NexusOS:
        // bounded, so a slow network can't hold the start at this best-effort step
        // until the HTTP timeout (the service answers a real conflict at start).
        // A fresh pre-start check (Play was focused moments ago) that found no active
        // session makes the cleanup redundant; used once, on the first attempt only.
        let checked_clear = {
            let mut state = self.state.lock();
            let first = state.attempt <= 1;
            state
                .prewarm
                .take()
                .is_some_and(|p| first && p.is_fresh_clear(kind, std::time::Instant::now()))
        };
        if checked_clear {
            tracing::info!(target: LOG, "No active session found moments ago; skipping cleanup");
        } else {
            match tokio::time::timeout(STALE_CLEANUP_TIMEOUT, api.cleanup_stale_sessions(kind))
                .await
            {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::debug!(target: LOG, "cleanupStaleSessions: {error}"),
                Err(_) => {
                    tracing::info!(target: LOG, "Stale-session cleanup took too long; continuing")
                }
            }
        }

        timing(Stage::CleanupFinished);
        let preferences = self.state.lock().preferences.clone();
        let start = api.start_stream(kind, &target_id, &preferences).await;
        if self.cancelled() {
            return;
        }
        let start = match start {
            Ok(response) => response,
            Err(error) => {
                self.fail_now(signaling_error_code(&error), error.to_string());
                return;
            }
        };

        timing(Stage::SessionCreated);
        let session = Arc::new(StreamSession::new(Arc::clone(&api), &start));
        let (intermediate_tx, mut intermediate_rx) = mpsc::unbounded_channel::<IntermediateState>();
        session.set_intermediate_state_sender(intermediate_tx);
        let intermediate_task = {
            let shared = Arc::clone(&self);
            self.runtime.spawn(async move {
                while let Some(intermediate) = intermediate_rx.recv().await {
                    let mut state = shared.state.lock();
                    if state.cancelled
                        || state.failure_cleaned
                        || state.lifecycle == StreamLifecycleState::Failed
                    {
                        continue;
                    }
                    shared.set_lifecycle(&mut state, StreamLifecycleState::WaitingForResources);
                    shared.emit(OrchestratorEvent::WaitingForResources(
                        intermediate.estimated_wait_seconds,
                    ));
                }
            })
        };
        {
            let mut state = self.state.lock();
            if let Some(previous) = state.session.take() {
                previous.stop_keepalive();
            }
            state.session = Some(Arc::clone(&session));
            replace_task(&mut state.tasks.intermediate, Some(intermediate_task));
            self.set_lifecycle(&mut state, StreamLifecycleState::Provisioning);
        }

        // NexusOS: console (xHome) sessions follow the same states as cloud ones —
        // `Provisioned` directly, or `ReadyToConnect` → `/connect` (LPT) → `Provisioned`.
        // The engine used to wait only for `ReadyToConnect` on home sessions, so a console
        // that went straight to `Provisioned` stayed on "provisioning" until a timeout.
        {
            let initial = session
                .wait_until_ready_or_provisioned(
                    SESSION_POLL_INTERVAL,
                    CLOUD_PROVISION_TIMEOUT,
                    &target_id,
                )
                .await;
            if self.cancelled() {
                return;
            }
            match initial {
                Err(error) => {
                    self.fail_now(signaling_error_code(&error), error.to_string());
                    return;
                }
                Ok(SessionState::ReadyToConnect) => {
                    self.set_lifecycle_now(StreamLifecycleState::ReadyToConnect);
                    let msa_user_token = if msa_user_token.is_empty() {
                        self.wait_for_user_token().await
                    } else {
                        msa_user_token.clone()
                    };
                    if self.cancelled() {
                        return;
                    }
                    if msa_user_token.is_empty() {
                        self.fail_now(
                            StreamErrorCode::Authentication,
                            "Missing MSA token for the /connect auth step",
                        );
                        return;
                    }
                    self.set_lifecycle_now(StreamLifecycleState::Provisioning);
                    if let Err(error) = session.send_msal_auth(&msa_user_token).await {
                        self.fail_now(StreamErrorCode::Authentication, error.to_string());
                        return;
                    }
                    if let Err(error) = session
                        .wait_until_provisioned(
                            SESSION_POLL_INTERVAL,
                            PROVISIONED_TIMEOUT,
                            &target_id,
                        )
                        .await
                    {
                        self.fail_now(signaling_error_code(&error), error.to_string());
                        return;
                    }
                }
                Ok(_) => self.set_lifecycle_now(StreamLifecycleState::Provisioning),
            }
        }

        let traversal = if kind == StreamKind::Home {
            // This envelope contains SRTP secrets. Do not log the response or its errors.
            match session.traversal().await {
                Ok(hints) => hints,
                Err(_) => {
                    tracing::info!(target: LOG, "Session traversal hints unavailable; retaining baseline ICE configuration");
                    Default::default()
                }
            }
        } else {
            nexus_proto::traversal::SessionTraversal::default()
        };
        if self.cancelled() {
            return;
        }
        tracing::info!(target: LOG, stun_servers = traversal.stun_servers.len(), console_endpoints = traversal.console_endpoints.len(), "Session traversal hints applied");
        timing(Stage::Provisioned);
        self.set_lifecycle_now(StreamLifecycleState::ConnectingWebRTC);

        if kind == StreamKind::Home {
            self.state.lock().home_stun_servers = traversal.stun_servers.clone();
        }
        let processed_sdp = match early_offer.await {
            Ok(Some(Ok(sdp))) => sdp,
            Ok(Some(Err(message))) => {
                self.fail_now(StreamErrorCode::WebRtc, message);
                return;
            }
            // Cancelled or superseded before the offer was made.
            Ok(None) | Err(_) => return,
        };
        if self.cancelled() {
            return;
        }
        timing(Stage::LocalCandidates);
        let answer_sdp = match session.exchange_sdp(&processed_sdp).await {
            Ok(answer) => answer,
            Err(error) => {
                self.fail_now(signaling_error_code(&error), error.to_string());
                return;
            }
        };
        let remote_sdp = process_remote_sdp(&answer_sdp);
        let remote_description = SessionDescription {
            kind: "answer".to_owned(),
            sdp: remote_sdp,
        };

        let ufrag = ufrag_from_sdp(&processed_sdp);
        let mut local_candidates: Vec<IceCandidatePayload> = self.transport.local_ice_candidates();
        for candidate in &mut local_candidates {
            if candidate.username_fragment.is_empty() && !ufrag.is_empty() {
                candidate.username_fragment = ufrag.clone();
            }
        }
        tracing::info!(
            target: LOG,
            "Local ICE candidates gathered: {} [{}]",
            local_candidates.len(),
            candidate_kinds(&local_candidates)
        );

        timing(Stage::SdpAnswer);
        let mode = if kind == StreamKind::Home && self.state.lock().browser_ice_retry {
            nexus_xbox::client::IceExchangeMode::BrowserCompatible
        } else {
            nexus_xbox::client::IceExchangeMode::LegacyPreferredFamily
        };
        let remote_candidates = session
            .exchange_ice_with_mode(&local_candidates, preferences.prefer_ipv6, mode)
            .await;
        if remote_candidates.is_ok() {
            timing(Stage::CandidatesExchanged);
        }

        // Some backends require candidates before the remote description.
        // The webrtc-rs backend needs the remote description first.
        let candidates_first = self
            .transport
            .requires_candidates_before_remote_description();
        if !candidates_first
            && let Err(error) = self.transport.set_remote_description(&remote_description)
        {
            self.state.lock().answer_rejected = true;
            self.fail_now(StreamErrorCode::WebRtc, error.to_string());
            return;
        }

        match remote_candidates {
            Ok(candidates) if !candidates.is_empty() => {
                let mut expanded = IceProcessor.expand_candidates(&candidates);
                let supplemental = traversal.supplement_candidates(&mut expanded);
                tracing::info!(target: LOG, supplemental, "Service console candidate alternatives added");
                tracing::info!(
                    target: LOG,
                    "Remote ICE candidates: {} (expanded {}) [{}]",
                    candidates.len(),
                    expanded.len(),
                    candidate_kinds(&expanded)
                );
                for candidate in &expanded {
                    if let Err(error) = self.transport.add_remote_ice_candidate(candidate) {
                        tracing::warn!(
                            target: LOG,
                            "Failed adding remote ICE candidate: {error}"
                        );
                    }
                }
            }
            Err(error) => {
                self.fail_now(
                    signaling_error_code(&error),
                    format!("ICE exchange failed: {error}"),
                );
                return;
            }
            Ok(_) => {
                self.fail_now(StreamErrorCode::Signaling, "Server sent no ICE candidates");
                return;
            }
        }

        if candidates_first
            && let Err(error) = self.transport.set_remote_description(&remote_description)
        {
            self.state.lock().answer_rejected = true;
            self.fail_now(StreamErrorCode::WebRtc, error.to_string());
            return;
        }

        session.start_keepalive(KEEPALIVE_INTERVAL);

        // Wait for the peer connection to report connected.
        let wait = {
            let mut state = self.state.lock();
            state.path_checked = true;
            if kind == StreamKind::Home && state.attempt < state.max_attempts {
                FIRST_ATTEMPT_CONNECT_TIMEOUT
            } else {
                CONNECT_WAIT_TIMEOUT
            }
        };
        let deadline = tokio::time::Instant::now() + wait;
        let mut peer_state = self.peer_state.subscribe();
        let connected = loop {
            if self.cancelled() {
                return;
            }
            // Notifications wake this wait, but may still describe the previous peer.
            // Only the currently active transport can confirm this attempt's path.
            let _ = peer_state.borrow_and_update();
            let current = self.transport.connection_state();
            if current == PeerConnectionState::Connected {
                break true;
            }
            // NexusOS: a failed peer connection does not recover; fail now (the attempt is
            // retried with a fresh session) instead of waiting out the 30 s.
            if current == PeerConnectionState::Failed {
                self.fail_now(
                    StreamErrorCode::WebRtc,
                    if kind == StreamKind::Home {
                        "No network path to your Xbox was established (ICE failed). Reconnect and check Network diagnostics. When away from home, the client and console must establish an internet media path; Open NAT on the console alone does not confirm it."
                    } else {
                        "No network path to the console or server (ICE failed)"
                    },
                );
                return;
            }
            if tokio::time::Instant::now() >= deadline {
                break false;
            }
            tokio::select! {
                _ = tokio::time::sleep(CONNECT_WAIT_STEP) => {}
                changed = peer_state.changed() => {
                    if changed.is_err() {
                        break false;
                    }
                }
            }
        };
        if !connected {
            self.fail_now(StreamErrorCode::WebRtc, format!("Could not establish the streaming network connection within {} seconds. The console session started, but no network path was confirmed. Try reconnecting; connection logs can help identify the failed stage.", wait.as_secs()));
            return;
        }
        timing(Stage::PeerConnected);

        let mut state = self.state.lock();
        if let Some(attempt) = state.startup.current() {
            tracing::info!(target: LOG, "Connection timing (attempt {}, connected): {}", attempt.number, attempt.summary());
        }
        if state.cancelled || state.failure_cleaned {
            return;
        }
        state.disconnect_intent = DisconnectIntent::Reconnectable;
        self.set_lifecycle(&mut state, StreamLifecycleState::Connected);
        self.emit(OrchestratorEvent::VideoTrackAvailable);
        if state.diagnostics_polling {
            self.start_stats_polling(&mut state);
        }
    }

    /// `disconnect(intent)`. Teardown order as in the C++: stats polling, channels
    /// (input loop stops with them), session keepalive + delete, then the transport.
    fn disconnect(self: &Arc<Self>, intent: DisconnectIntent) {
        let _peer = self.peer_lifecycle.lock();
        let session = {
            let mut state = self.state.lock();
            state.disconnect_intent = intent;
            state.prewarm = None;
            state
                .startup
                .finish(Outcome::Stopped, tokio::time::Instant::now());
            state.cancelled = true;
            self.set_lifecycle(&mut state, StreamLifecycleState::Disconnecting);

            replace_task(&mut state.tasks.connect, None);
            replace_task(&mut state.tasks.retry, None);
            self.stop_stats_polling(&mut state);
            self.teardown_channels(&mut state);
            replace_task(&mut state.tasks.intermediate, None);
            state.session.take()
        };
        if let Some(session) = session {
            session.stop_keepalive();
            // `m_session->stop()` + `deleteLater()`: the DELETE is best effort.
            self.runtime.spawn(async move {
                if let Err(error) = session.stop().await {
                    tracing::debug!(target: LOG, "session stop failed: {error}");
                }
            });
        }
        self.transport.close();
        self.set_lifecycle_now(StreamLifecycleState::Disconnected);
    }
}

/// Runs the full streaming startup sequence (provision, signal, connect) and owns
/// the four data channels. Mirrors the Swift StreamingRuntime.
pub struct SignalingOrchestrator {
    shared: Arc<Shared>,
    /// Dropping this stops the event bridge thread.
    _shutdown: Sender<()>,
}

impl std::fmt::Debug for SignalingOrchestrator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.shared.state.lock();
        f.debug_struct("SignalingOrchestrator")
            .field("lifecycle", &state.lifecycle)
            .field("attempt", &state.attempt)
            .field("last_error", &state.last_error)
            .finish_non_exhaustive()
    }
}

impl SignalingOrchestrator {
    /// `SignalingOrchestrator(api, auth, bridge)`. `api`/`auth` may be `None` like the
    /// C++ `nullptr` (tests drive the channels without a network session). Must be
    /// called inside a tokio runtime: the connect task, retries and timers are spawned
    /// on the current runtime's handle.
    pub fn new(
        api: Option<Arc<XCloudApiClient>>,
        auth: Option<Arc<MicrosoftAuthService>>,
        transport: Arc<dyn Transport>,
    ) -> Result<Self> {
        let runtime = Handle::try_current().map_err(|_| {
            Error::Other("SignalingOrchestrator::new requires a tokio runtime".to_owned())
        })?;
        let events = transport.events();
        let (event_tx, _) = broadcast::channel(EVENT_CAPACITY);
        let shared = Arc::new(Shared {
            api,
            home_api: Mutex::new(None),
            auth,
            transport,
            runtime,
            input_queue: Arc::new(Mutex::new(InputQueue::new())),
            events: event_tx,
            state: Mutex::new(State::new()),
            peer_state: watch::Sender::new(PeerConnectionState::New),
            peer_lifecycle: Mutex::new(()),
            offer_gate: Mutex::new(()),
            timers_changed: Notify::new(),
            clock_start: tokio::time::Instant::now(),
        });
        let (shutdown_tx, shutdown_rx) = unbounded::<()>();
        spawn_event_bridge(Arc::downgrade(&shared), events, shutdown_rx)?;
        Ok(Self {
            shared,
            _shutdown: shutdown_tx,
        })
    }

    pub fn set_config(&self, config: StreamingConfig) {
        self.shared.state.lock().config = config;
    }

    pub fn config(&self) -> StreamingConfig {
        self.shared.state.lock().config.clone()
    }

    pub fn set_preferences(&self, preferences: StreamPreferences) {
        self.shared.state.lock().preferences = preferences;
    }

    /// NexusOS: installs the xHome (Remote Play) API client used for `StreamKind::Home`.
    pub fn set_home_api(&self, api: Option<Arc<XCloudApiClient>>) {
        *self.shared.home_api.lock() = api;
    }

    /// NexusOS: the xHome API client, when Remote Play credentials are available.
    pub fn home_api(&self) -> Option<Arc<XCloudApiClient>> {
        self.shared.home_api.lock().clone()
    }

    /// NexusOS: called when Remote Play is about to be chosen (Play focused). Opens
    /// the connection to the Remote Play service early (TLS) and checks, read-only,
    /// that no session is active, so the start can skip its cleanup. Never runs during
    /// a stream, and at most every [`PREWARM_MIN_INTERVAL`].
    pub fn prewarm_home(&self) {
        let Some(api) = self.home_api() else {
            return;
        };
        let now = std::time::Instant::now();
        {
            let mut state = self.shared.state.lock();
            let idle = state.session.is_none()
                && matches!(
                    state.lifecycle,
                    StreamLifecycleState::Idle
                        | StreamLifecycleState::Disconnected
                        | StreamLifecycleState::Failed
                );
            let recent = state
                .prewarm
                .is_some_and(|p| now.saturating_duration_since(p.at) < PREWARM_MIN_INTERVAL);
            if !idle || recent {
                return;
            }
            // Mark it now (not yet clear) so focus changes don't stack requests.
            state.prewarm = Some(Prewarm {
                kind: StreamKind::Home,
                at: now,
                clear: false,
            });
        }
        let shared = Arc::clone(&self.shared);
        self.shared.runtime.spawn(async move {
            let clear = api
                .active_sessions(StreamKind::Home)
                .await
                .is_some_and(|paths| paths.is_empty());
            let mut state = shared.state.lock();
            if let Some(p) = state.prewarm.as_mut().filter(|p| p.at == now) {
                p.clear = clear;
                p.at = std::time::Instant::now();
            }
            tracing::info!(target: LOG, clear, "Remote Play pre-start check");
        });
    }

    pub fn preferences(&self) -> StreamPreferences {
        self.shared.state.lock().preferences.clone()
    }

    /// `connectStream`: begins the startup sequence. Progress is reported through
    /// [`OrchestratorEvent::Lifecycle`]. Ignored while a connection is in progress.
    pub fn connect_stream(&self, kind: StreamKind, target_id: &str, msa_user_token: &str) {
        self.connect_stream_inner(kind, target_id, msa_user_token, None);
    }

    /// NexusOS: [`Self::connect_stream`] while the `/connect` sign-in pass is still
    /// being fetched; the start waits for it only if the console asks for that step.
    pub fn connect_stream_with_token_source(
        &self,
        kind: StreamKind,
        target_id: &str,
        token: watch::Receiver<Option<String>>,
    ) {
        self.connect_stream_inner(kind, target_id, "", Some(token));
    }

    fn connect_stream_inner(
        &self,
        kind: StreamKind,
        target_id: &str,
        msa_user_token: &str,
        token_source: Option<watch::Receiver<Option<String>>>,
    ) {
        {
            let mut state = self.shared.state.lock();
            if matches!(
                state.lifecycle,
                StreamLifecycleState::StartingSession
                    | StreamLifecycleState::Provisioning
                    | StreamLifecycleState::ConnectingWebRTC
            ) {
                tracing::warn!(
                    target: LOG,
                    "connectStream ignored: a connection is already in progress"
                );
                return;
            }
            // A new connect supersedes the cancellation left by the previous
            // `disconnect`/`cancel_pending_connect`; otherwise every stream after the
            // first one in a process would stop silently in `start_attempt`.
            state.cancelled = false;
            state.kind = kind;
            state.target_id = target_id.to_owned();
            state.user_token = msa_user_token.to_owned();
            state.user_token_source = token_source;
            state.attempt = 0;
            // On networks with no home LAN path (mobile data) start with every address
            // family; the retry then falls back to the IPv4-first baseline.
            state.browser_ice_retry = kind == StreamKind::Home && state.config.dual_stack_first;
            if state.browser_ice_retry {
                tracing::info!(target: LOG, "Remote Play starts with IPv4 and IPv6 (no home network)");
            }
            state.high_profile_fallback = state.high_profile_refused.contains(target_id);
            state.startup.clear();
        }
        self.shared.start_attempt();
    }

    /// `disconnect(intent)`: tears down the active session. Idempotent.
    pub fn disconnect(&self, intent: DisconnectIntent) {
        self.shared.disconnect(intent);
    }

    /// `cancelPendingConnect`: cancels the current connection attempt (used when
    /// leaving the stream view).
    pub fn cancel_pending_connect(&self) {
        let mut state = self.shared.state.lock();
        state.cancelled = true;
        state
            .startup
            .finish(Outcome::Stopped, tokio::time::Instant::now());
    }

    pub fn lifecycle(&self) -> StreamLifecycleState {
        self.shared.state.lock().lifecycle
    }

    pub fn stats(&self) -> StreamingStatsSnapshot {
        self.shared.state.lock().stats.clone()
    }

    fn clear_startup_history(&self) {
        self.shared.state.lock().startup.clear();
    }

    pub fn input_path_stats(&self) -> InputPathStats {
        let state = self.shared.state.lock();
        InputPathStats {
            control_open: state.control_open,
            input_open: state.input_open,
            message_ready: state.message_ready,
            authorization_started: state.control_startup_completed,
            flush_running: state.input.as_ref().is_some_and(InputChannel::is_running),
            enqueue_successes: state.input.as_ref().map_or(0, InputChannel::send_successes),
            enqueue_failures: state.input.as_ref().map_or(0, InputChannel::send_failures),
        }
    }

    pub fn startup_history(&self) -> History {
        self.shared.state.lock().startup.snapshot()
    }

    pub fn last_error(&self) -> StreamError {
        self.shared.state.lock().last_error.clone()
    }

    pub fn disconnect_intent(&self) -> DisconnectIntent {
        self.shared.state.lock().disconnect_intent
    }

    /// `m_attempt`: the number of the attempt in progress (or last run).
    /// NexusOS: whether the current connect offers IPv6 as well as IPv4.
    pub fn dual_stack(&self) -> bool {
        self.shared.state.lock().browser_ice_retry
    }

    /// NexusOS: consoles known (from earlier runs) not to take a High-profile offer, so
    /// the first attempt goes straight to the standard profile.
    pub fn remember_high_profile_refused(&self, targets: &[String]) {
        let mut state = self.shared.state.lock();
        state.high_profile_refused.extend(targets.iter().cloned());
    }

    /// NexusOS: every console seen refusing a High-profile offer.
    pub fn high_profile_refused_targets(&self) -> Vec<String> {
        let mut targets: Vec<String> = self
            .shared
            .state
            .lock()
            .high_profile_refused
            .iter()
            .cloned()
            .collect();
        targets.sort();
        targets
    }

    /// NexusOS: whether this console could not use a High-profile offer.
    pub fn high_profile_refused(&self) -> bool {
        let state = self.shared.state.lock();
        state.high_profile_refused.contains(&state.target_id)
    }

    pub fn attempt(&self) -> u32 {
        self.shared.state.lock().attempt
    }

    /// `inputQueue()`: shared with the input crate, which enqueues controller frames.
    pub fn input_queue(&self) -> SharedInputQueue {
        Arc::clone(&self.shared.input_queue)
    }

    /// `bridge()`.
    pub fn transport(&self) -> Arc<dyn Transport> {
        Arc::clone(&self.shared.transport)
    }

    /// `session()`.
    pub fn session(&self) -> Option<Arc<StreamSession>> {
        self.shared.state.lock().session.clone()
    }

    pub fn auth(&self) -> Option<Arc<MicrosoftAuthService>> {
        self.shared.auth.clone()
    }

    pub fn api(&self) -> Option<Arc<XCloudApiClient>> {
        self.shared.api.clone()
    }

    /// True while the input channel's flush loop is running.
    pub fn input_running(&self) -> bool {
        self.shared
            .state
            .lock()
            .input
            .as_ref()
            .is_some_and(InputChannel::is_running)
    }

    /// The signal stream. Each receiver sees every event emitted after it subscribed.
    pub fn subscribe(&self) -> broadcast::Receiver<OrchestratorEvent> {
        self.shared.events.subscribe()
    }

    /// `setGamepadConnectionState`.
    pub fn set_gamepad_connection_state(&self, index: i32, connected: bool) {
        let mut state = self.shared.state.lock();
        state.desired_gamepad_state.insert(index, connected);
        if !state.control_startup_completed {
            return;
        }
        if let Some(control) = state.control.as_ref() {
            let actions = control.send_gamepad_changed(index, connected);
            self.shared.execute(&mut state, actions);
        }
    }

    /// NexusOS: reports whether on-screen touch controls are in use, so games built
    /// for touch send their layout hints. Kept across reconnects.
    pub fn set_touch_input_enabled(&self, enabled: bool) {
        let mut state = self.shared.state.lock();
        state.touch_input_enabled = enabled;
        if let Some(message) = state.message.as_mut() {
            let actions = message.set_touch_input_enabled(enabled);
            self.shared.execute(&mut state, actions);
        }
    }

    /// NexusOS: the official touch layout bundle (`version`, `versionName`) loaded
    /// for the game, reported to it so it can switch that bundle's layouts. `None`
    /// before a new stream, so one game's bundle isn't reported to the next.
    pub fn set_touch_bundle(&self, bundle: Option<(String, String)>) {
        let mut state = self.shared.state.lock();
        state.touch_bundle = bundle.clone();
        if let Some(message) = state.message.as_mut() {
            let actions = message.set_touch_bundle(bundle);
            self.shared.execute(&mut state, actions);
        }
    }

    /// `setDiagnosticsPollingEnabled`.
    pub fn set_diagnostics_polling_enabled(&self, enabled: bool) {
        let mut state = self.shared.state.lock();
        state.diagnostics_polling = enabled;
        if enabled {
            self.shared.start_stats_polling(&mut state);
        } else {
            self.shared.stop_stats_polling(&mut state);
        }
    }

    /// Fresh controller input was just queued: send it without waiting for the next
    /// regular input slot (see `InputChannel::input_ready`).
    pub fn input_ready(&self) {
        let moved = {
            let mut state = self.shared.state.lock();
            let now = self.shared.now_ms();
            state
                .input
                .as_mut()
                .is_some_and(|input| input.input_ready(now))
        };
        if moved {
            self.shared.timers_changed.notify_one();
        }
    }

    /// Feeds a signal from the media pipeline / renderer.
    pub fn signal(&self, signal: RuntimeSignal) {
        match signal {
            RuntimeSignal::VideoRecoveryNeeded => self.shared.video_recovery_needed(),
            RuntimeSignal::DecodedResolution { width, height } => {
                self.shared.decoded_resolution(width, height)
            }
        }
    }

    /// Delivers one transport event synchronously, exactly as the Qt direct
    /// connections ran the orchestrator's slots. The event bridge thread calls this
    /// for everything the transport emits; tests may call it directly.
    pub fn handle_transport_event(&self, event: TransportEvent) {
        self.shared.handle_transport_event(event);
    }
}

impl Drop for SignalingOrchestrator {
    fn drop(&mut self) {
        // Background tasks hold `Arc<Shared>`; stop them so the state is released.
        let mut state = self.shared.state.lock();
        state.tasks.abort_all();
        if let Some(session) = state.session.take() {
            session.stop_keepalive();
        }
    }
}

/// Bridges the transport's crossbeam receiver onto the orchestrator's handlers.
fn spawn_event_bridge(
    shared: std::sync::Weak<Shared>,
    events: Receiver<TransportEvent>,
    shutdown: Receiver<()>,
) -> Result<()> {
    std::thread::Builder::new()
        .name("xcloud-orchestrator-events".to_owned())
        .spawn(move || {
            loop {
                crossbeam_channel::select! {
                    recv(events) -> event => {
                        let Ok(event) = event else { break };
                        let Some(shared) = shared.upgrade() else { break };
                        shared.handle_transport_event(event);
                    }
                    recv(shutdown) -> _ => break,
                }
            }
        })
        .map(|_| ())
        .map_err(|error| Error::Other(format!("spawning the transport event bridge: {error}")))
}

// ---------------------------------------------------------------------------
// StreamController

/// The subset of `core/Settings` the stream controller reads. It lives here rather than in
/// the app crate because `nexus-app` depends on this crate (not the other way
/// round): the host converts its own `Settings` into this value, as `StreamController::
/// refreshPreferences` read them (see the app's `stream_settings()`).
#[derive(Debug, Clone, PartialEq)]
pub struct StreamSettings {
    /// `Settings::resolutionProfile()` ("auto", "p720", "p1080", "p1440", "p1080HQ").
    pub resolution_profile: String,
    pub locale: String,
    pub prefer_ipv6: bool,
    pub preferred_region: String,
    pub preferred_frame_rate: u32,
    pub hud_enabled: bool,
    /// NexusOS: upper limit for Remote Play (home) streams, same spelling as
    /// `resolution_profile`; empty = no limit. A 1080p handheld gains nothing from a
    /// 1440p console stream but pays for it in bandwidth and stutter.
    pub home_max_resolution: String,
    pub adaptive_network: bool,
    pub recovery_preference: String,
    pub bitrate_ceiling_kbps: u32,
    /// NexusOS: Remote Play bitrate request; 0 keeps the quality tier's.
    pub home_bitrate_kbps: u32,
    /// NexusOS (experimental): offer H.264 High profile to the console.
    pub home_high_profile: bool,
    /// NexusOS (experimental): see `StreamingConfig::fast_local_recovery`.
    pub fast_local_recovery: bool,
    /// NexusOS: see `StreamingConfig::dual_stack_first`.
    pub home_dual_stack_first: bool,
}

impl Default for StreamSettings {
    fn default() -> Self {
        Self {
            resolution_profile: "p1080".to_owned(),
            locale: "en-US".to_owned(),
            prefer_ipv6: false,
            preferred_region: String::new(),
            preferred_frame_rate: 60,
            hud_enabled: false,
            home_max_resolution: String::new(),
            adaptive_network: false,
            recovery_preference: "balanced".into(),
            bitrate_ceiling_kbps: 0,
            home_bitrate_kbps: 0,
            home_high_profile: false,
            fast_local_recovery: false,
            home_dual_stack_first: false,
        }
    }
}

struct ControllerState {
    lifecycle_state: StreamLifecycleState,
    status_text: String,
    title_id: String,
    title_name: String,
    hero_image: String,
    error: String,
    active: bool,
    /// `GamepadInputSource::active`: controller polling runs only while connected.
    input_active: bool,
    wait_seconds: i32,
    stats: StreamingStatsSnapshot,
    stream_ended: bool,
    lpt_task: Option<JoinHandle<()>>,
    preparation: crate::startup::PreparationTracker,
    /// NexusOS: the session is Remote Play to the user's console.
    home: bool,
}

/// UI-facing stream state: lifecycle text, performance overlay values and the
/// commands the stream view needs. Mirrors the Swift StreamController.
///
/// The QML-only members (frame provider, hero image provider, audio output) are not
/// ported; frames flow through the media pipeline and the GPU crate directly. The
/// host drains the orchestrator's events with [`StreamController::poll_events`] once
/// per frame (the queued-connection hop to the GUI thread).
pub struct StreamController {
    auth: Option<Arc<MicrosoftAuthService>>,
    api: Option<Arc<XCloudApiClient>>,
    orchestrator: Arc<SignalingOrchestrator>,
    settings: Mutex<StreamSettings>,
    state: Arc<Mutex<ControllerState>>,
    events: Mutex<broadcast::Receiver<OrchestratorEvent>>,
    runtime: Handle,
}

impl std::fmt::Debug for StreamController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.state.lock();
        f.debug_struct("StreamController")
            .field("lifecycle", &state.lifecycle_state)
            .field("active", &state.active)
            .field("title_id", &state.title_id)
            .finish_non_exhaustive()
    }
}

impl StreamController {
    /// `StreamController(auth, api, bridge, settings)`.
    pub fn new(
        auth: Option<Arc<MicrosoftAuthService>>,
        api: Option<Arc<XCloudApiClient>>,
        transport: Arc<dyn Transport>,
        settings: StreamSettings,
    ) -> Result<Self> {
        let orchestrator = Arc::new(SignalingOrchestrator::new(
            api.clone(),
            auth.clone(),
            transport,
        )?);
        let events = orchestrator.subscribe();
        let controller = Self {
            auth,
            api,
            runtime: Handle::try_current().map_err(|_| {
                Error::Other("StreamController::new requires a tokio runtime".to_owned())
            })?,
            orchestrator,
            settings: Mutex::new(settings),
            state: Arc::new(Mutex::new(ControllerState {
                lifecycle_state: StreamLifecycleState::Idle,
                status_text: String::new(),
                title_id: String::new(),
                title_name: String::new(),
                hero_image: String::new(),
                error: String::new(),
                active: false,
                input_active: false,
                wait_seconds: 0,
                home: false,
                stats: StreamingStatsSnapshot::default(),
                stream_ended: false,
                lpt_task: None,
                preparation: Default::default(),
            })),
            events: Mutex::new(events),
        };
        controller.refresh_preferences();
        Ok(controller)
    }

    pub fn orchestrator(&self) -> &Arc<SignalingOrchestrator> {
        &self.orchestrator
    }

    /// `lifecycle` property: the lifecycle name ("idle", "connected", ...).
    pub fn lifecycle(&self) -> &'static str {
        stream_lifecycle_name(self.state.lock().lifecycle_state)
    }

    pub fn lifecycle_state(&self) -> StreamLifecycleState {
        self.state.lock().lifecycle_state
    }

    pub fn status_text(&self) -> String {
        self.state.lock().status_text.clone()
    }

    pub fn title_id(&self) -> String {
        self.state.lock().title_id.clone()
    }

    pub fn title_name(&self) -> String {
        self.state.lock().title_name.clone()
    }

    pub fn hero_image(&self) -> String {
        self.state.lock().hero_image.clone()
    }

    pub fn error(&self) -> String {
        self.state.lock().error.clone()
    }

    pub fn active(&self) -> bool {
        self.state.lock().active
    }

    pub fn connected(&self) -> bool {
        self.state.lock().lifecycle_state == StreamLifecycleState::Connected
    }

    /// `input()->active()`: whether controller polling should run.
    pub fn input_active(&self) -> bool {
        self.state.lock().input_active
    }

    /// `input()->inputQueue()`: the queue the input source should enqueue into.
    pub fn input_queue(&self) -> SharedInputQueue {
        self.orchestrator.input_queue()
    }

    pub fn hud_enabled(&self) -> bool {
        self.settings.lock().hud_enabled
    }

    pub fn set_hud_enabled(&self, enabled: bool) {
        self.settings.lock().hud_enabled = enabled;
    }

    pub fn settings(&self) -> StreamSettings {
        self.settings.lock().clone()
    }

    /// Replaces the settings; call [`StreamController::apply_settings`] to push them.
    pub fn set_settings(&self, settings: StreamSettings) {
        *self.settings.lock() = settings;
    }

    pub fn stats(&self) -> StreamingStatsSnapshot {
        self.state.lock().stats.clone()
    }

    pub fn resolution_height(&self) -> i32 {
        self.state.lock().stats.negotiated_height
    }

    pub fn resolution_width(&self) -> i32 {
        self.state.lock().stats.negotiated_width
    }

    pub fn frames_per_second(&self) -> f64 {
        self.state.lock().stats.frames_per_second
    }

    pub fn bitrate_mbps(&self) -> f64 {
        f64::from(self.state.lock().stats.bitrate_kbps) / 1000.0
    }

    pub fn round_trip_ms(&self) -> f64 {
        self.state.lock().stats.round_trip_time_ms
    }

    pub fn packets_lost(&self) -> i32 {
        self.state.lock().stats.packets_lost
    }

    pub fn renderer_mode(&self) -> String {
        self.state.lock().stats.renderer_mode.clone()
    }

    /// `nativeVideo`: true when the transport owns the media pipeline (native transport path).
    pub fn native_video(&self) -> bool {
        self.orchestrator.transport().rtcp_sender().is_some()
    }

    /// The `streamEnded` signal, latched until read.
    pub fn take_stream_ended(&self) -> bool {
        std::mem::take(&mut self.state.lock().stream_ended)
    }

    /// `refreshPreferences`.
    fn refresh_preferences(&self) {
        let settings = self.settings.lock().clone();
        let mut resolution = stream_resolution_from_string(
            &settings.resolution_profile,
            StreamResolutionMode::P1080,
        );
        let home = self.state.lock().home;
        if home && !settings.home_max_resolution.is_empty() {
            let cap = stream_resolution_from_string(
                &settings.home_max_resolution,
                StreamResolutionMode::P1080,
            );
            if quality_tier_profile(resolution).height > quality_tier_profile(cap).height {
                tracing::info!(target: CONTROLLER_LOG, "Remote Play limited to {} (setting)", settings.home_max_resolution);
                resolution = cap;
            }
        }
        let preferences = StreamPreferences {
            resolution,
            locale: settings.locale.clone(),
            prefer_ipv6: settings.prefer_ipv6,
            preferred_region_id: settings.preferred_region.clone(),
            ..StreamPreferences::default()
        };
        self.orchestrator.set_preferences(preferences.clone());

        if let Some(api) = &self.api {
            api.set_preferences(&preferences);
            api.update_credentials(&api.base_host(), &api.gs_token());
        }
        if let Some(api) = self.orchestrator.home_api() {
            api.set_preferences(&preferences);
            api.update_credentials(&api.base_host(), &api.gs_token());
        }

        let mut config = StreamingConfig::defaults();
        config.preferred_frame_rate = settings.preferred_frame_rate;
        config.requested_video_max_frame_rate = settings.preferred_frame_rate;
        let profile = quality_tier_profile(preferences.resolution);
        config.video_width_hint = profile.width;
        config.video_height_hint = profile.height;
        config.max_bitrate_kbps = profile.max_bitrate_kbps;
        if home && settings.home_bitrate_kbps > 0 {
            config.bitrate_override_kbps = settings.home_bitrate_kbps;
            config.max_bitrate_kbps = settings.home_bitrate_kbps;
            tracing::info!(target: CONTROLLER_LOG, "Remote Play bitrate request {} kbps (setting)", settings.home_bitrate_kbps);
        }
        config.max_video_bitrate_kbps = config.max_bitrate_kbps;
        if home && settings.home_high_profile {
            config.h264_profile_level_id =
                nexus_proto::streaming_config::H264_HIGH_PROFILE_LEVEL_ID.to_owned();
        }
        config.fast_local_recovery = settings.fast_local_recovery;
        config.dual_stack_first = home && settings.home_dual_stack_first;
        if settings.bitrate_ceiling_kbps > 0 {
            config.max_bitrate_kbps = config.max_bitrate_kbps.min(settings.bitrate_ceiling_kbps);
            config.max_video_bitrate_kbps = config.max_bitrate_kbps;
        }
        config.adaptive_network = settings.adaptive_network;
        config.recovery_preference = settings.recovery_preference.clone();
        config.bitrate_ceiling_kbps = settings.bitrate_ceiling_kbps;
        self.orchestrator.set_config(config);
    }

    /// `applySettings`: re-applies live settings before the next launch.
    pub fn apply_settings(&self) {
        self.refresh_preferences();
    }

    fn set_lifecycle(state: &mut ControllerState, lifecycle: StreamLifecycleState) {
        if lifecycle == StreamLifecycleState::Failed && state.lifecycle_state != lifecycle {
            // Flush host audio/video once while leaving the failure view available.
            state.stream_ended = true;
        }
        state.input_active = lifecycle == StreamLifecycleState::Connected;
        state.lifecycle_state = lifecycle;
        Self::update_status_text(state);
    }

    fn update_status_text(state: &mut ControllerState) {
        let name = if state.title_name.is_empty() {
            "the game"
        } else {
            state.title_name.as_str()
        };
        let text = match state.lifecycle_state {
            StreamLifecycleState::Idle | StreamLifecycleState::StartingSession => {
                format!("Starting {name}")
            }
            StreamLifecycleState::Provisioning if state.home => {
                "Connecting to your Xbox".to_owned()
            }
            StreamLifecycleState::Provisioning => "Provisioning a cloud console".to_owned(),
            StreamLifecycleState::WaitingForResources => {
                if state.wait_seconds > 0 {
                    format!("In queue, about {} min", state.wait_seconds / 60)
                } else {
                    "Waiting for a free console".to_owned()
                }
            }
            StreamLifecycleState::ReadyToConnect | StreamLifecycleState::ConnectingWebRTC => {
                "Connecting".to_owned()
            }
            StreamLifecycleState::Connected => "Waiting for video".to_owned(),
            StreamLifecycleState::Disconnecting | StreamLifecycleState::Disconnected => {
                "Disconnected".to_owned()
            }
            StreamLifecycleState::Failed => format!("Stream failed: {}", state.error),
        };
        state.status_text = text;
    }

    fn set_error(state: &mut ControllerState, error: String) {
        state.error = error;
    }

    /// Drains and handles every pending orchestrator event, returning them so the
    /// host can react too (vibration, video track). Call once per UI frame.
    pub fn poll_events(&self) -> Vec<OrchestratorEvent> {
        let mut drained = Vec::new();
        loop {
            let next = self.events.lock().try_recv();
            match next {
                Ok(event) => {
                    self.handle_event(event.clone());
                    drained.push(event);
                }
                Err(broadcast::error::TryRecvError::Lagged(skipped)) => {
                    tracing::warn!(target: CONTROLLER_LOG, "dropped {skipped} orchestrator events");
                }
                Err(_) => break,
            }
        }
        drained
    }

    /// `wireOrchestrator`: the slots connected to the orchestrator's signals.
    pub fn handle_event(&self, event: OrchestratorEvent) {
        match event {
            OrchestratorEvent::Lifecycle(lifecycle) => {
                let mut state = self.state.lock();
                Self::set_lifecycle(&mut state, lifecycle);
                if matches!(
                    lifecycle,
                    StreamLifecycleState::Disconnected | StreamLifecycleState::Failed
                ) {
                    state.input_active = false;
                }
            }
            OrchestratorEvent::StatsChanged(stats) => {
                self.state.lock().stats = stats;
            }
            OrchestratorEvent::WaitingForResources(seconds) => {
                let mut state = self.state.lock();
                state.wait_seconds = seconds;
                Self::update_status_text(&mut state);
            }
            OrchestratorEvent::Error(error) => {
                let mut state = self.state.lock();
                Self::set_error(&mut state, error.description());
                Self::update_status_text(&mut state);
            }
            OrchestratorEvent::FailedMediaStopped => {
                // Do not let a delayed old completion clear a newly started stream.
                let mut state = self.state.lock();
                if state.lifecycle_state == StreamLifecycleState::Failed {
                    state.stream_ended = true;
                }
            }
            OrchestratorEvent::ServerInitiatedDisconnect => self.stop_streaming(),
            OrchestratorEvent::VideoTrackAvailable
            | OrchestratorEvent::Vibration(_)
            | OrchestratorEvent::TouchControls(_)
            | OrchestratorEvent::TitleInfo { .. } => {}
        }
    }

    /// `startCloudStream`: launches a cloud title. Progress is reported through the
    /// lifecycle property.
    /// NexusOS: starts Xbox Remote Play to the console `server_id` (from
    /// `GET /v6/servers/home`). Home sessions skip the cloud `/connect` (LPT) step: the
    /// xHome gsToken authorises the session on its own.
    pub fn start_home_stream(&self, server_id: &str, console_name: &str) {
        let preparation_token = {
            let mut state = self.state.lock();
            if state.active {
                tracing::warn!(
                    target: CONTROLLER_LOG,
                    "startHomeStream ignored: a stream is already active"
                );
                return;
            }
            state.title_id = server_id.to_owned();
            state.title_name = console_name.to_owned();
            state.hero_image.clear();
            state.error.clear();
            state.wait_seconds = 0;
            state.stats = StreamingStatsSnapshot::default();
            state.active = true;
            state.home = true;
            state.preparation.begin(Instant::now())
        };

        self.orchestrator.clear_startup_history();
        self.refresh_preferences();
        self.orchestrator.set_diagnostics_polling_enabled(true);
        self.orchestrator.set_gamepad_connection_state(0, true);

        let mut state = self.state.lock();
        state.input_active = false;
        if self.orchestrator.home_api().is_none() {
            state.preparation.finish(
                preparation_token,
                crate::startup::PreparationOutcome::Failed,
                Instant::now(),
            );
            Self::set_error(
                &mut state,
                "Remote Play is not available for this account (no xHome token)".to_owned(),
            );
            Self::set_lifecycle(&mut state, StreamLifecycleState::Failed);
            return;
        }
        Self::set_lifecycle(&mut state, StreamLifecycleState::StartingSession);

        // Console sessions can also report `ReadyToConnect`, which needs the `/connect`
        // step with an MSA user token (as the reference clients do). Fetch it first; if
        // that fails, still try: many consoles go straight to `Provisioned`.
        // NexusOS: the session starts at once; the pass is fetched alongside it and is
        // only waited for if the console asks for the `/connect` step.
        let auth = self.auth.clone();
        let shared_state = Arc::clone(&self.state);
        let (token_tx, token_rx) = watch::channel(None::<String>);
        let task = self.runtime.spawn(async move {
            let token = match auth {
                Some(auth) => match auth.fetch_lpt_for_cloud_connect().await {
                    Ok(token) => token,
                    Err(error) => {
                        tracing::warn!(target: CONTROLLER_LOG, "no /connect token for Remote Play: {error}");
                        String::new()
                    }
                },
                None => String::new(),
            };
            {
                let mut state = shared_state.lock();
                let outcome = if token.is_empty() { crate::startup::PreparationOutcome::WithoutOptionalToken }
                    else { crate::startup::PreparationOutcome::Ready };
                if !state.active { return; }
                state.preparation.finish(preparation_token, outcome, Instant::now());
            }
            let _ = token_tx.send(Some(token));
        });
        drop(state);
        self.orchestrator
            .connect_stream_with_token_source(StreamKind::Home, server_id, token_rx);
        let mut state = self.state.lock();
        replace_task(&mut state.lpt_task, Some(task));
    }

    /// NexusOS: installs the xHome API client (see [`SignalingOrchestrator::set_home_api`]).
    pub fn set_home_api(&self, api: Option<Arc<XCloudApiClient>>) {
        self.orchestrator.set_home_api(api);
    }

    pub fn start_cloud_stream(&self, title_id: &str, title_name: &str, hero_image: &str) {
        let preparation_token = {
            let mut state = self.state.lock();
            if state.active {
                tracing::warn!(
                    target: CONTROLLER_LOG,
                    "startCloudStream ignored: a stream is already active"
                );
                return;
            }
            state.title_id = title_id.to_owned();
            state.title_name = title_name.to_owned();
            state.hero_image = hero_image.to_owned();
            state.home = false;
            state.error.clear();
            state.wait_seconds = 0;
            state.stats = StreamingStatsSnapshot::default();
            state.active = true;
            state.preparation.begin(Instant::now())
        };

        self.orchestrator.clear_startup_history();
        self.refresh_preferences();
        self.orchestrator.set_diagnostics_polling_enabled(true);
        // One logical Xbox controller supports both physical and keyboard input.
        self.orchestrator.set_gamepad_connection_state(0, true);

        let mut state = self.state.lock();
        state.input_active = false;
        Self::set_lifecycle(&mut state, StreamLifecycleState::StartingSession);

        let Some(auth) = self.auth.clone() else {
            state.preparation.finish(
                preparation_token,
                crate::startup::PreparationOutcome::Failed,
                Instant::now(),
            );
            Self::set_error(&mut state, "Authentication service unavailable".to_owned());
            Self::set_lifecycle(&mut state, StreamLifecycleState::Failed);
            return;
        };

        let shared_state = Arc::clone(&self.state);
        let orchestrator = Arc::clone(&self.orchestrator);
        let title_id = title_id.to_owned();
        let task = self.runtime.spawn(async move {
            let result = auth.fetch_lpt_for_cloud_connect().await;
            {
                let mut state = shared_state.lock();
                let outcome = if result.is_ok() {
                    crate::startup::PreparationOutcome::Ready
                } else {
                    crate::startup::PreparationOutcome::Failed
                };
                if !state.active
                    || !state
                        .preparation
                        .finish(preparation_token, outcome, Instant::now())
                {
                    return;
                }
                match &result {
                    Ok(_) => {}
                    Err(error) => {
                        // Without a cloud transfer token the /connect step cannot run.
                        Self::set_error(&mut state, error.to_string());
                        Self::set_lifecycle(&mut state, StreamLifecycleState::Failed);
                        return;
                    }
                }
            }
            if let Ok(token) = result {
                orchestrator.connect_stream(StreamKind::Cloud, &title_id, &token);
            }
        });
        replace_task(&mut state.lpt_task, Some(task));
    }

    /// `stopStreaming`: stops the active stream and returns to the library.
    pub fn stop_streaming(&self) {
        {
            let mut state = self.state.lock();
            if !state.active {
                return;
            }
            state.input_active = false;
            replace_task(&mut state.lpt_task, None);
            state.preparation.cancel(Instant::now());
        }
        self.orchestrator.cancel_pending_connect();
        self.orchestrator.set_diagnostics_polling_enabled(false);
        self.orchestrator
            .disconnect(DisconnectIntent::UserInitiated);
        let mut state = self.state.lock();
        state.active = false;
        Self::set_lifecycle(&mut state, StreamLifecycleState::Disconnected);
        state.stream_ended = true;
    }
}

impl StreamController {
    pub fn startup_preparation(&self) -> Option<crate::startup::Preparation> {
        self.state.lock().preparation.snapshot()
    }
}

impl Drop for StreamController {
    fn drop(&mut self) {
        replace_task(&mut self.state.lock().lpt_task, None);
    }
}

/// "udp host ipv4, udp srflx ipv4, …" for the log: candidate kinds only, never addresses.
fn candidate_kinds(candidates: &[IceCandidatePayload]) -> String {
    candidates
        .iter()
        .map(|c| {
            let parts: Vec<&str> = c
                .candidate
                .trim_start_matches("a=")
                .split_whitespace()
                .collect();
            let proto = parts.get(2).copied().unwrap_or("?").to_ascii_lowercase();
            let address = parts.get(4).copied().unwrap_or("");
            let family = if address.ends_with(".local") {
                "mdns"
            } else if address.contains(':') {
                if address.to_ascii_lowercase().starts_with("2001:0:")
                    || address.starts_with("2001::")
                {
                    "teredo"
                } else {
                    "ipv6"
                }
            } else {
                "ipv4"
            };
            let kind = parts
                .iter()
                .position(|p| *p == "typ")
                .and_then(|i| parts.get(i + 1))
                .copied()
                .unwrap_or("?");
            format!("{proto} {kind} {family}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    //! Port of qt/tests/tst_streamcontroller.cpp. Ported: inputWaitsForHandshake (all
    //! three data rows), decodedResolutionOverridesServerMetadata and
    //! pollingFollowsStreamLifecycle. Not applicable (QML engine / QImage provider
    //! specific): framesSurviveEngineOwnershipAndTeardown, bufferCanBeClearedAfterTransfer.
    //!
    //! Where the C++ passed `nullptr` for the API client the tests pass `None`; the
    //! full `runConnect` path is exercised against `nexus_xbox::transport::FakeTransport`.
    use std::sync::Arc;
    use std::time::Duration;

    use nexus_proto::preferences::StreamResolutionMode;
    use nexus_webrtc::fake::FakeTransport;
    use nexus_xbox::transport::{FakeTransport as FakeHttp, Reply};
    use serde_json::Value;

    use super::*;

    fn orchestrator(fake: &Arc<FakeTransport>) -> SignalingOrchestrator {
        SignalingOrchestrator::new(None, None, Arc::clone(fake) as Arc<dyn Transport>)
            .expect("orchestrator")
    }

    fn json(text: &str) -> Value {
        serde_json::from_str(text).unwrap_or(Value::Null)
    }

    fn string_field(value: &Value, key: &str) -> String {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    fn int_field(value: &Value, key: &str) -> i64 {
        value.get(key).and_then(Value::as_i64).unwrap_or_default()
    }

    /// A connect after a user disconnect must start a new attempt instead of being
    /// swallowed by the previous stream's cancellation.
    #[tokio::test]
    async fn connect_after_disconnect_starts_a_new_attempt() {
        let fake = Arc::new(FakeTransport::new());
        let orchestrator = orchestrator(&fake);
        orchestrator.connect_stream(StreamKind::Cloud, "first", "");
        assert_eq!(orchestrator.lifecycle(), StreamLifecycleState::Failed);

        orchestrator.cancel_pending_connect();
        orchestrator.disconnect(DisconnectIntent::UserInitiated);
        assert_eq!(orchestrator.lifecycle(), StreamLifecycleState::Disconnected);

        // Without an API the attempt fails right away, which proves it ran.
        orchestrator.connect_stream(StreamKind::Cloud, "second", "");
        assert_eq!(orchestrator.lifecycle(), StreamLifecycleState::Failed);
        assert_eq!(orchestrator.last_error().code, StreamErrorCode::Unsupported);
    }

    /// `inputWaitsForHandshake` for one data row.
    fn input_waits_for_handshake(ack_first: bool, use_1440: bool) {
        let fake = Arc::new(FakeTransport::new());
        let orchestrator = orchestrator(&fake);
        let preferences = StreamPreferences {
            resolution: if use_1440 {
                StreamResolutionMode::P1440
            } else {
                StreamResolutionMode::P1080
            },
            ..StreamPreferences::default()
        };
        orchestrator.set_preferences(preferences);
        orchestrator.set_gamepad_connection_state(0, true);
        // Channel setup happens before the absent API terminates provisioning.
        // Drive transport events directly without a network session.
        orchestrator.connect_stream(StreamKind::Cloud, "test", "");
        assert_eq!(orchestrator.lifecycle(), StreamLifecycleState::Failed);
        assert_eq!(orchestrator.last_error().code, StreamErrorCode::Unsupported);

        let open = |kind| orchestrator.handle_transport_event(TransportEvent::ChannelOpened(kind));
        let ack = || {
            orchestrator.handle_transport_event(TransportEvent::TextReceived {
                kind: DataChannelKind::Message,
                text: r#"{"type":"HandshakeAck"}"#.to_owned(),
            })
        };

        open(DataChannelKind::Message);
        if ack_first {
            ack();
        } else {
            open(DataChannelKind::Control);
            open(DataChannelKind::Input);
        }
        for entry in fake.sent() {
            assert!(
                entry.kind != DataChannelKind::Control && entry.kind != DataChannelKind::Input,
                "nothing may be sent on control/input before handshake + channels: {entry:?}"
            );
        }
        if ack_first {
            open(DataChannelKind::Input);
            open(DataChannelKind::Control);
        } else {
            ack();
        }

        let mut control_messages = Vec::new();
        let (mut metadata, mut capabilities, mut dimensions) = (0, 0, 0);
        let width = if use_1440 { 2560 } else { 1920 };
        let height = if use_1440 { 1440 } else { 1080 };
        for entry in fake.sent() {
            if entry.kind == DataChannelKind::Input {
                metadata += 1;
                assert!(entry.is_binary());
            }
            if entry.kind == DataChannelKind::Message {
                assert!(entry.is_text());
                let envelope = json(&entry.text());
                let content = json(&string_field(&envelope, "content"));
                let target = string_field(&envelope, "target");
                if target == "/streaming/characteristics/clientdevicecapabilities" {
                    capabilities += 1;
                    assert_eq!(int_field(&content, "maxWidth"), width);
                    assert_eq!(int_field(&content, "maxHeight"), height);
                    assert_eq!(
                        int_field(&content, "maxBitrateKbps"),
                        if use_1440 { 30000 } else { 20000 }
                    );
                    assert_eq!(int_field(&content, "supportsFps"), 60);
                    assert_eq!(content["supportsHevc"], Value::Bool(false));
                    assert_eq!(content["supportsHdr"], Value::Bool(false));
                    assert_eq!(int_field(&content["video"], "width"), width);
                    assert_eq!(int_field(&content["video"], "maxHeight"), height);
                }
                if target == "/streaming/characteristics/dimensionschanged" {
                    dimensions += 1;
                    assert_eq!(int_field(&content, "horizontal"), width);
                    assert_eq!(int_field(&content, "vertical"), height);
                }
            }
            if entry.kind != DataChannelKind::Control {
                assert!(!entry.text().contains("userRequestedResolutionUpdate"));
                continue;
            }
            assert!(entry.is_text());
            let object = json(&entry.text());
            let message = string_field(&object, "message");
            if message == "userRequestedResolutionUpdate" {
                assert_eq!(
                    string_field(&object, "resolutionAlias"),
                    if use_1440 { "1440" } else { "1080" }
                );
            }
            if message == "gamepadChanged" {
                assert_eq!(object["wasAdded"], Value::Bool(true));
            }
            control_messages.push(message);
        }
        assert_eq!(
            control_messages.first().map(String::as_str),
            Some("authorizationRequest")
        );
        assert_eq!(
            control_messages
                .iter()
                .filter(|m| *m == "gamepadChanged")
                .count(),
            1
        );
        assert_eq!(
            control_messages
                .iter()
                .filter(|m| *m == "userRequestedResolutionUpdate")
                .count(),
            1
        );
        let index_of = |needle: &str| control_messages.iter().position(|m| m == needle);
        assert!(index_of("userRequestedResolutionUpdate") > index_of("gamepadChanged"));
        assert_eq!(metadata, 1);
        assert_eq!(capabilities, 1);
        assert_eq!(dimensions, 1);
        assert!(orchestrator.input_running());

        let count = fake.sent_count();
        ack();
        open(DataChannelKind::Control);
        open(DataChannelKind::Input);
        assert_eq!(fake.sent_count(), count);
    }

    #[tokio::test(start_paused = true)]
    async fn input_waits_for_handshake_channels_before_ack() {
        input_waits_for_handshake(false, false);
    }

    #[tokio::test(start_paused = true)]
    async fn input_waits_for_handshake_ack_before_channels() {
        input_waits_for_handshake(true, false);
    }

    #[tokio::test(start_paused = true)]
    async fn input_waits_for_handshake_1440p() {
        input_waits_for_handshake(false, true);
    }

    /// `QTRY_COMPARE` over virtual time: lets the 1 s stats timer fire.
    /// The offer is made alongside the session start, so a stopped start may have
    /// made one; it must have been closed again.
    async fn no_peer_left(fake: &FakeTransport) -> bool {
        try_until(|| fake.offers_created() == 0 || fake.close_count() > 0).await
    }

    async fn try_until(mut condition: impl FnMut() -> bool) -> bool {
        for _ in 0..10 {
            if condition() {
                return true;
            }
            tokio::time::sleep(STATS_INTERVAL).await;
            tokio::task::yield_now().await;
        }
        condition()
    }

    #[tokio::test(start_paused = true)]
    async fn decoded_resolution_overrides_server_metadata() {
        let fake = Arc::new(FakeTransport::new());
        let orchestrator = orchestrator(&fake);
        orchestrator.connect_stream(StreamKind::Cloud, "test", "");
        // ServerMetadata: type=16, height=1080, width=1920, little endian.
        orchestrator.handle_transport_event(TransportEvent::DataReceived {
            kind: DataChannelKind::Input,
            data: vec![0x10, 0x00, 0x38, 0x04, 0x00, 0x00, 0x80, 0x07, 0x00, 0x00],
        });
        orchestrator.set_diagnostics_polling_enabled(true);
        assert!(try_until(|| orchestrator.stats().negotiated_height == 1080).await);
        assert_eq!(orchestrator.stats().negotiated_width, 1920);
        assert_eq!(orchestrator.stats().renderer_mode, "webrtc");

        fake.set_stats(StreamingStatsSnapshot {
            negotiated_width: 2560,
            negotiated_height: 1440,
            ..StreamingStatsSnapshot::default()
        });
        assert!(try_until(|| orchestrator.stats().negotiated_height == 1440).await);
        assert_eq!(orchestrator.stats().negotiated_width, 2560);

        // A real resolution change in the decoded stream must still be shown.
        fake.set_stats(StreamingStatsSnapshot {
            negotiated_width: 1280,
            negotiated_height: 720,
            ..StreamingStatsSnapshot::default()
        });
        assert!(try_until(|| orchestrator.stats().negotiated_height == 720).await);
        orchestrator.set_diagnostics_polling_enabled(false);

        // A host-fed decoded size is only folded in by the stats timer slot: while
        // polling is off it neither changes `stats()` nor emits `statsChanged`
        // (the C++ has no such path; the pipeline wrote into the bridge snapshot).
        let mut events = orchestrator.subscribe();
        orchestrator.signal(RuntimeSignal::DecodedResolution {
            width: 3840,
            height: 2160,
        });
        assert_eq!(orchestrator.stats().negotiated_width, 1280);
        assert_eq!(orchestrator.stats().negotiated_height, 720);
        assert!(events.try_recv().is_err());

        // With polling back on, the transport's collectStats dimensions stay
        // authoritative over the host-fed size whenever they are > 0 ...
        orchestrator.set_diagnostics_polling_enabled(true);
        tokio::time::sleep(STATS_INTERVAL * 2).await;
        tokio::task::yield_now().await;
        assert_eq!(orchestrator.stats().negotiated_width, 1280);
        assert_eq!(orchestrator.stats().negotiated_height, 720);
        // ... and a later transport-reported change is never masked by it.
        fake.set_stats(StreamingStatsSnapshot {
            negotiated_width: 1920,
            negotiated_height: 1080,
            ..StreamingStatsSnapshot::default()
        });
        assert!(try_until(|| orchestrator.stats().negotiated_width == 1920).await);
        assert_eq!(orchestrator.stats().negotiated_height, 1080);

        // When the transport reports no dimensions (decoder outside the transport),
        // the host-fed decoded size wins over the server metadata ...
        fake.set_stats(StreamingStatsSnapshot::default());
        assert!(try_until(|| orchestrator.stats().negotiated_height == 2160).await);
        assert_eq!(orchestrator.stats().negotiated_width, 3840);
        // ... and tracks later decoded size changes too.
        orchestrator.signal(RuntimeSignal::DecodedResolution {
            width: 2560,
            height: 1440,
        });
        assert!(try_until(|| orchestrator.stats().negotiated_height == 1440).await);
        assert_eq!(orchestrator.stats().negotiated_width, 2560);

        // Without either, the input-channel server metadata (1920x1080) is the fallback.
        orchestrator.signal(RuntimeSignal::DecodedResolution {
            width: 0,
            height: 0,
        });
        assert!(try_until(|| orchestrator.stats().negotiated_height == 1080).await);
        assert_eq!(orchestrator.stats().negotiated_width, 1920);
        orchestrator.set_diagnostics_polling_enabled(false);
    }

    #[tokio::test(start_paused = true)]
    async fn old_media_cleanup_does_not_flush_a_new_connection() {
        let fake = Arc::new(FakeTransport::new());
        let controller = StreamController::new(
            None,
            None,
            fake as Arc<dyn Transport>,
            StreamSettings::default(),
        )
        .unwrap();
        controller.handle_event(OrchestratorEvent::Lifecycle(StreamLifecycleState::Failed));
        assert!(controller.take_stream_ended());
        controller.handle_event(OrchestratorEvent::Lifecycle(
            StreamLifecycleState::StartingSession,
        ));
        controller.handle_event(OrchestratorEvent::FailedMediaStopped);
        assert!(!controller.take_stream_ended());
        controller.handle_event(OrchestratorEvent::Lifecycle(
            StreamLifecycleState::Connected,
        ));
        controller.handle_event(OrchestratorEvent::FailedMediaStopped);
        assert!(!controller.take_stream_ended());
    }

    #[tokio::test(start_paused = true)]
    async fn polling_follows_stream_lifecycle() {
        let fake = Arc::new(FakeTransport::unavailable());
        let controller = StreamController::new(
            None,
            None,
            Arc::clone(&fake) as Arc<dyn Transport>,
            StreamSettings::default(),
        )
        .expect("controller");
        assert!(!controller.input_active());
        controller.handle_event(OrchestratorEvent::Lifecycle(
            StreamLifecycleState::Connected,
        ));
        assert!(controller.input_active());
        assert_eq!(controller.lifecycle(), "connected");
        assert!(controller.connected());
        assert_eq!(controller.status_text(), "Waiting for video");
        controller.handle_event(OrchestratorEvent::Lifecycle(
            StreamLifecycleState::Disconnected,
        ));
        assert!(!controller.input_active());
        assert_eq!(controller.lifecycle(), "disconnected");

        // Events emitted by the orchestrator itself arrive through poll_events.
        controller
            .orchestrator()
            .connect_stream(StreamKind::Cloud, "test", "");
        let drained = controller.poll_events();
        assert!(drained.contains(&OrchestratorEvent::Lifecycle(StreamLifecycleState::Failed)));
        assert_eq!(controller.lifecycle(), "failed");
        assert_eq!(
            controller.status_text(),
            "Stream failed: unsupported: Streaming is not configured"
        );
        assert!(!controller.input_active());
    }

    #[tokio::test(start_paused = true)]
    async fn remote_play_resolution_ceiling_never_upgrades_a_lower_profile() {
        for (profile, home, expected) in [
            ("p720", true, StreamResolutionMode::P720),
            ("p1440", true, StreamResolutionMode::P1080),
            ("p1440", false, StreamResolutionMode::P1440),
        ] {
            let fake = Arc::new(FakeTransport::new());
            let controller = StreamController::new(
                None,
                None,
                fake as Arc<dyn Transport>,
                StreamSettings {
                    resolution_profile: profile.to_owned(),
                    home_max_resolution: "p1080".into(),
                    ..Default::default()
                },
            )
            .unwrap();
            controller.state.lock().home = home;
            controller.refresh_preferences();
            assert_eq!(controller.orchestrator().preferences().resolution, expected);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn bitrate_ceiling_survives_channel_install_and_never_upgrades_quality_tiers() {
        for (profile, requested, expected) in [
            ("p720", 30_000, 10_000),
            ("p1440", 5_000, 5_000),
            ("p1080", 0, 20_000),
        ] {
            let controller = StreamController::new(
                None,
                None,
                Arc::new(FakeTransport::new()) as Arc<dyn Transport>,
                StreamSettings {
                    resolution_profile: profile.into(),
                    bitrate_ceiling_kbps: requested,
                    adaptive_network: true,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(
                controller.orchestrator().config().max_bitrate_kbps,
                expected
            );
            let mut state = controller.orchestrator.shared.state.lock();
            controller.orchestrator.shared.install_channels(&mut state);
            assert_eq!(state.config.max_bitrate_kbps, expected);
            assert_eq!(state.config.max_video_bitrate_kbps, expected);
            assert!(state.config.adaptive_network);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn remote_play_bitrate_and_high_profile_apply_to_home_streams_only() {
        for (home, ceiling, expected) in [
            (true, 0, 40_000),
            (true, 15_000, 15_000),
            (false, 0, 20_000),
        ] {
            let controller = StreamController::new(
                None,
                None,
                Arc::new(FakeTransport::new()) as Arc<dyn Transport>,
                StreamSettings {
                    resolution_profile: "p1080".into(),
                    bitrate_ceiling_kbps: ceiling,
                    home_bitrate_kbps: 40_000,
                    home_high_profile: true,
                    fast_local_recovery: true,
                    ..Default::default()
                },
            )
            .unwrap();
            controller.state.lock().home = home;
            controller.refresh_preferences();
            let config = controller.orchestrator().config();
            assert_eq!(config.max_bitrate_kbps, expected);
            assert_eq!(config.h264_profile_level_id.is_empty(), !home);
            assert!(config.fast_local_recovery);
            // Survives the tier being re-applied when channels are installed.
            let mut state = controller.orchestrator.shared.state.lock();
            controller.orchestrator.shared.install_channels(&mut state);
            assert_eq!(state.config.max_bitrate_kbps, expected);
            assert_eq!(state.config.max_video_bitrate_kbps, expected);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_high_profile_attempt_retries_with_the_standard_profile() {
        let fake = Arc::new(FakeTransport::new());
        let o = orchestrator(&fake);
        {
            let mut state = o.shared.state.lock();
            state.kind = StreamKind::Home;
            state.attempt = 1;
            state.config.h264_profile_level_id =
                nexus_proto::streaming_config::H264_HIGH_PROFILE_LEVEL_ID.into();
            o.shared
                .fail(&mut state, StreamErrorCode::WebRtc, "answer rejected");
            assert!(state.high_profile_fallback);
        }
        // A new connect (after the user stops this one) starts with High profile again.
        o.disconnect(DisconnectIntent::UserInitiated);
        o.connect_stream(StreamKind::Home, "console", "");
        assert!(!o.shared.state.lock().high_profile_fallback);
    }

    #[tokio::test(start_paused = true)]
    async fn a_rejected_high_profile_answer_keeps_the_strategy_and_is_remembered() {
        let fake = Arc::new(FakeTransport::new());
        let o = orchestrator(&fake);
        {
            let mut state = o.shared.state.lock();
            state.kind = StreamKind::Home;
            state.target_id = "console".into();
            state.attempt = 1;
            state.config.dual_stack_first = true;
            state.browser_ice_retry = true;
            state.lifecycle = StreamLifecycleState::ConnectingWebRTC;
            state.config.h264_profile_level_id =
                nexus_proto::streaming_config::H264_HIGH_PROFILE_LEVEL_ID.into();
            state.answer_rejected = true;
            o.shared.fail(
                &mut state,
                StreamErrorCode::WebRtc,
                "conflicting ice-ufrag values",
            );
            // Mobile data stays on IPv4 + IPv6: the failure said nothing about paths.
            assert!(state.browser_ice_retry);
            assert!(state.high_profile_fallback);
        }
        o.disconnect(DisconnectIntent::UserInitiated);
        o.connect_stream(StreamKind::Home, "console", "");
        assert!(o.shared.state.lock().high_profile_fallback);
        assert!(o.high_profile_refused());
        o.disconnect(DisconnectIntent::UserInitiated);
        o.connect_stream(StreamKind::Home, "other", "");
        assert!(!o.shared.state.lock().high_profile_fallback);
    }

    #[tokio::test(start_paused = true)]
    async fn a_refusal_saved_by_an_earlier_run_skips_the_high_profile_offer() {
        let fake = Arc::new(FakeTransport::new());
        let o = orchestrator(&fake);
        assert!(o.high_profile_refused_targets().is_empty());
        o.remember_high_profile_refused(&["console".to_owned()]);
        assert_eq!(o.high_profile_refused_targets(), vec!["console".to_owned()]);
        o.connect_stream(StreamKind::Home, "console", "");
        assert!(o.shared.state.lock().high_profile_fallback);
    }

    #[tokio::test(start_paused = true)]
    async fn a_path_failure_switches_the_strategy_for_the_retry() {
        let fake = Arc::new(FakeTransport::new());
        let o = orchestrator(&fake);
        let mut state = o.shared.state.lock();
        state.kind = StreamKind::Home;
        state.attempt = 1;
        state.config.dual_stack_first = true;
        state.browser_ice_retry = true;
        state.path_checked = true;
        o.shared
            .fail(&mut state, StreamErrorCode::WebRtc, "no path");
        assert!(!state.browser_ice_retry);
    }

    #[test]
    fn prewarm_counts_only_when_fresh_clear_and_for_the_same_kind() {
        let t = std::time::Instant::now();
        let p = Prewarm {
            kind: StreamKind::Home,
            at: t,
            clear: true,
        };
        assert!(p.is_fresh_clear(StreamKind::Home, t + Duration::from_secs(5)));
        assert!(!p.is_fresh_clear(StreamKind::Cloud, t));
        assert!(!p.is_fresh_clear(StreamKind::Home, t + PREWARM_FRESH));
        assert!(!Prewarm { clear: false, ..p }.is_fresh_clear(StreamKind::Home, t));
    }

    #[tokio::test(start_paused = true)]
    async fn start_cloud_stream_without_auth_fails_and_stop_tears_down() {
        let fake = Arc::new(FakeTransport::new());
        let controller = StreamController::new(
            None,
            None,
            Arc::clone(&fake) as Arc<dyn Transport>,
            StreamSettings {
                resolution_profile: "p1440".to_owned(),
                preferred_frame_rate: 30,
                ..StreamSettings::default()
            },
        )
        .expect("controller");
        assert_eq!(
            controller.orchestrator().preferences().resolution,
            StreamResolutionMode::P1440
        );
        assert_eq!(controller.orchestrator().config().preferred_frame_rate, 30);
        assert_eq!(controller.orchestrator().config().max_bitrate_kbps, 30000);

        controller.start_cloud_stream("9PABC", "Halo", "hero.png");
        assert!(controller.active());
        assert_eq!(controller.lifecycle(), "failed");
        assert_eq!(controller.error(), "Authentication service unavailable");
        assert_eq!(
            controller.status_text(),
            "Stream failed: Authentication service unavailable"
        );
        assert_eq!(controller.title_name(), "Halo");
        // A second start while active is ignored.
        controller.start_cloud_stream("other", "", "");
        assert_eq!(controller.title_id(), "9PABC");

        controller.stop_streaming();
        assert!(!controller.active());
        assert_eq!(controller.lifecycle(), "disconnected");
        assert!(controller.take_stream_ended());
        assert!(!controller.take_stream_ended());
        assert_eq!(fake.close_count(), 1);
        assert_eq!(
            controller.orchestrator().lifecycle(),
            StreamLifecycleState::Disconnected
        );
        assert_eq!(
            controller.orchestrator().disconnect_intent(),
            DisconnectIntent::UserInitiated
        );
    }

    #[tokio::test(start_paused = true)]
    async fn video_recovery_requests_keyframe_only_after_control_startup() {
        let fake = Arc::new(FakeTransport::new());
        let orchestrator = orchestrator(&fake);
        orchestrator.connect_stream(StreamKind::Cloud, "test", "");
        orchestrator.signal(RuntimeSignal::VideoRecoveryNeeded);
        assert!(fake.sent_on(DataChannelKind::Control).is_empty());

        orchestrator
            .handle_transport_event(TransportEvent::ChannelOpened(DataChannelKind::Message));
        orchestrator
            .handle_transport_event(TransportEvent::ChannelOpened(DataChannelKind::Control));
        orchestrator.handle_transport_event(TransportEvent::TextReceived {
            kind: DataChannelKind::Message,
            text: r#"{"type":"HandshakeAck"}"#.to_owned(),
        });
        let before = fake.sent_on(DataChannelKind::Control).len();
        orchestrator.signal(RuntimeSignal::VideoRecoveryNeeded);
        let control = fake.sent_on(DataChannelKind::Control);
        assert_eq!(control.len(), before + 1);
        assert_eq!(
            control.last().map(Sent::text),
            Some(r#"{"ifrRequested":true,"message":"videoKeyframeRequested"}"#.to_owned())
        );

        // Late gamepad changes go straight out once the control startup completed.
        orchestrator.set_gamepad_connection_state(1, false);
        let last = fake
            .sent_on(DataChannelKind::Control)
            .pop()
            .map(|s| s.text());
        assert_eq!(
            last,
            Some(r#"{"gamepadIndex":1,"message":"gamepadChanged","wasAdded":false}"#.to_owned())
        );

        // Vibration reports and server-initiated disconnects become events.
        let mut events = orchestrator.subscribe();
        orchestrator.handle_transport_event(TransportEvent::TextReceived {
            kind: DataChannelKind::Message,
            text: r#"{"type":"TransactionStart","id":"tx-1","target":"/streaming/sessionLifetimeManagement/serverInitiatedDisconnect","content":"{}"}"#.to_owned(),
        });
        assert_eq!(
            events.try_recv(),
            Ok(OrchestratorEvent::ServerInitiatedDisconnect)
        );
        // The transaction was acknowledged on the message channel.
        let last = fake
            .sent_on(DataChannelKind::Message)
            .pop()
            .map(|s| s.text());
        assert_eq!(
            last,
            Some(r#"{"content":"","cv":"","id":"tx-1","type":"TransactionComplete"}"#.to_owned())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn input_loop_flushes_queued_frames_at_125hz() {
        let fake = Arc::new(FakeTransport::new());
        let orchestrator = orchestrator(&fake);
        orchestrator.connect_stream(StreamKind::Cloud, "test", "");
        orchestrator
            .handle_transport_event(TransportEvent::ChannelOpened(DataChannelKind::Message));
        orchestrator
            .handle_transport_event(TransportEvent::ChannelOpened(DataChannelKind::Control));
        orchestrator.handle_transport_event(TransportEvent::ChannelOpened(DataChannelKind::Input));
        orchestrator.handle_transport_event(TransportEvent::TextReceived {
            kind: DataChannelKind::Message,
            text: r#"{"type":"HandshakeAck"}"#.to_owned(),
        });
        assert_eq!(
            fake.sent_on(DataChannelKind::Input).len(),
            1,
            "ClientMetadata"
        );

        // Two frames queued inside one 8 ms window coalesce into one packet.
        {
            let queue = orchestrator.input_queue();
            let mut queue = queue.lock();
            queue.enqueue_gamepad_frame(nexus_proto::input::models::GamepadInputFrame::default());
            queue.enqueue_gamepad_frame(nexus_proto::input::models::GamepadInputFrame::default());
        }
        tokio::time::sleep(Duration::from_millis(InputChannel::LOOP_INTERVAL_MS + 1)).await;
        tokio::task::yield_now().await;
        assert_eq!(fake.sent_on(DataChannelKind::Input).len(), 2);

        // Nothing queued: the loop ticks but sends nothing.
        tokio::time::sleep(Duration::from_millis(100)).await;
        tokio::task::yield_now().await;
        assert_eq!(fake.sent_on(DataChannelKind::Input).len(), 2);

        // The control keyframe timer fires every 5 s after the open sequence.
        let control_before = fake.sent_on(DataChannelKind::Control).len();
        tokio::time::sleep(Duration::from_millis(5_100)).await;
        tokio::task::yield_now().await;
        let control = fake.sent_on(DataChannelKind::Control);
        assert_eq!(control.len(), control_before + 1);
        assert!(
            control
                .last()
                .map(Sent::text)
                .unwrap_or_default()
                .contains("videoKeyframeRequested")
        );

        // Disconnect stops the loop: no more sends afterwards.
        orchestrator.disconnect(DisconnectIntent::UserInitiated);
        assert!(!orchestrator.input_running());
        let count = fake.sent_count();
        orchestrator
            .input_queue()
            .lock()
            .enqueue_gamepad_frame(nexus_proto::input::models::GamepadInputFrame::default());
        tokio::time::sleep(Duration::from_millis(100)).await;
        tokio::task::yield_now().await;
        assert_eq!(fake.sent_count(), count);
        assert_eq!(orchestrator.lifecycle(), StreamLifecycleState::Disconnected);
    }

    use nexus_webrtc::fake::Sent;

    const PLAY_RESPONSE: &str =
        r#"{"sessionPath":"/v5/sessions/cloud/ABCD","sessionId":"ABCD","state":"Provisioning"}"#;
    const ICE_RESPONSE: &str = r#"{"exchangeResponse":[{"candidate":"candidate:1 1 UDP 2130706431 10.0.0.1 9 typ host","sdpMid":"0","sdpMLineIndex":0}]}"#;

    fn api_with(http: &Arc<FakeHttp>) -> Arc<XCloudApiClient> {
        let api =
            XCloudApiClient::new(Arc::clone(http) as Arc<dyn nexus_xbox::transport::HttpTransport>);
        api.update_credentials("https://example.test", "gs-token");
        Arc::new(api)
    }

    /// Queues the replies of one successful cloud session (Provisioned without the
    /// ReadyToConnect/connect step).
    fn enqueue_happy_session(http: &FakeHttp) {
        http.enqueue_json("/play", PLAY_RESPONSE, 200);
        http.enqueue_json("/state", r#"{"state":"WaitingForResources"}"#, 200);
        http.enqueue_json(
            "/waittime",
            r#"{"estimatedTotalWaitTimeInSeconds":120}"#,
            200,
        );
        http.enqueue_json("/state", r#"{"state":"Provisioned"}"#, 200);
        http.enqueue_for(
            "POST",
            "/sdp",
            Reply::new(200, br#"{"sdp":"ANSWER"}"#.to_vec()),
        );
        http.enqueue_for("POST", "/ice", Reply::new(200, Vec::new()));
        http.enqueue_for(
            "GET",
            "/ice",
            Reply::new(200, ICE_RESPONSE.as_bytes().to_vec()),
        );
    }

    async fn wait_for_lifecycle(
        events: &mut broadcast::Receiver<OrchestratorEvent>,
        wanted: StreamLifecycleState,
    ) -> Vec<OrchestratorEvent> {
        let mut seen = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
        loop {
            let next = tokio::time::timeout_at(deadline, events.recv()).await;
            match next {
                Ok(Ok(event)) => {
                    let done = event == OrchestratorEvent::Lifecycle(wanted);
                    seen.push(event);
                    if done {
                        // Signals emitted right after the lifecycle change
                        // (errorOccurred, videoTrackAvailable) are already queued.
                        while let Ok(event) = events.try_recv() {
                            seen.push(event);
                        }
                        return seen;
                    }
                }
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                _ => panic!("lifecycle {wanted:?} not reached; saw {seen:?}"),
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn home_traversal_stun_reaches_the_next_offer_and_supplements_original_candidates() {
        let http = Arc::new(FakeHttp::new());
        enqueue_happy_session(&http);
        http.enqueue_json("/configuration", r#"{"serverDetails":{"stunServerAddresses":["stun:example.test:3478"],"ipV4Address":"192.0.2.45","ipV4Port":9002}}"#, 200);
        let fake = Arc::new(FakeTransport::new());
        fake.set_connection_state_silently(PeerConnectionState::Connected);
        let o = SignalingOrchestrator::new(
            Some(api_with(&http)),
            None,
            fake.clone() as Arc<dyn Transport>,
        )
        .unwrap();
        o.set_home_api(Some(api_with(&http)));
        let mut events = o.subscribe();
        o.connect_stream(StreamKind::Home, "console", "");
        wait_for_lifecycle(&mut events, StreamLifecycleState::Connected).await;
        // The first offer is made before this session's hints arrive.
        assert_eq!(fake.offer_stun_servers(), [Vec::<String>::new()]);
        let candidates = fake.remote_candidates();
        assert_eq!(candidates.len(), 2);
        assert!(candidates[0].candidate.contains("10.0.0.1"));
        assert!(candidates[1].candidate.contains("192.0.2.45 9002"));
        o.disconnect(DisconnectIntent::UserInitiated);
        enqueue_happy_session(&http);
        fake.set_connection_state_silently(PeerConnectionState::Connected);
        let mut again = o.subscribe();
        o.connect_stream(StreamKind::Home, "console", "");
        wait_for_lifecycle(&mut again, StreamLifecycleState::Connected).await;
        o.disconnect(DisconnectIntent::UserInitiated);
        enqueue_happy_session(&http);
        fake.set_connection_state_silently(PeerConnectionState::Connected);
        let mut next = o.subscribe();
        o.connect_stream(StreamKind::Cloud, "cloud", "");
        wait_for_lifecycle(&mut next, StreamLifecycleState::Connected).await;
        assert_eq!(
            fake.offer_stun_servers(),
            [
                Vec::<String>::new(),
                vec!["stun:example.test:3478".to_owned()],
                Vec::<String>::new()
            ]
        );
        assert_eq!(
            http.requests()
                .iter()
                .filter(|r| r.url.ends_with("/configuration"))
                .count(),
            2
        );
    }

    #[tokio::test(start_paused = true)]
    async fn missing_or_slow_home_configuration_preserves_baseline_and_cloud_skips_fetch() {
        for (kind, delay) in [
            (StreamKind::Home, 0),
            (StreamKind::Home, 10000),
            (StreamKind::Cloud, 0),
        ] {
            let http = Arc::new(FakeHttp::new());
            enqueue_happy_session(&http);
            if delay > 0 {
                http.enqueue_json_delayed("/configuration", "{}", delay);
            }
            let fake = Arc::new(FakeTransport::new());
            fake.set_connection_state_silently(PeerConnectionState::Connected);
            let api = api_with(&http);
            let o = SignalingOrchestrator::new(
                Some(api.clone()),
                None,
                fake.clone() as Arc<dyn Transport>,
            )
            .unwrap();
            o.set_home_api(Some(api));
            let mut events = o.subscribe();
            o.connect_stream(kind, "target", "");
            wait_for_lifecycle(&mut events, StreamLifecycleState::Connected).await;
            assert_eq!(fake.offer_stun_servers(), [Vec::<String>::new()]);
            assert_eq!(fake.remote_candidates().len(), 1);
            assert_eq!(
                http.requests()
                    .iter()
                    .any(|r| r.url.ends_with("/configuration")),
                kind == StreamKind::Home
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn cancellation_during_configuration_does_not_create_a_peer() {
        let http = Arc::new(FakeHttp::new());
        enqueue_happy_session(&http);
        http.enqueue_json_delayed("/configuration", "{}", 10000);
        let fake = Arc::new(FakeTransport::new());
        let o = SignalingOrchestrator::new(None, None, fake.clone() as Arc<dyn Transport>).unwrap();
        o.set_home_api(Some(api_with(&http)));
        o.connect_stream(StreamKind::Home, "console", "");
        assert!(
            try_until(|| http
                .requests()
                .iter()
                .any(|r| r.url.ends_with("/configuration")))
            .await
        );
        o.disconnect(DisconnectIntent::UserInitiated);
        tokio::time::advance(Duration::from_secs(3)).await;
        tokio::task::yield_now().await;
        assert!(no_peer_left(&fake).await);
        assert_eq!(o.lifecycle(), StreamLifecycleState::Disconnected);
        let attempt = o.startup_history().attempts[0].unwrap();
        assert_eq!(attempt.outcome, Outcome::Stopped);
        assert!(attempt.stages_ms[Stage::PeerConnected as usize].is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn input_path_readiness_distinguishes_open_channels_from_application_authorization() {
        let fake = Arc::new(FakeTransport::new());
        let o = SignalingOrchestrator::new(None, None, fake as Arc<dyn Transport>).unwrap();
        assert_eq!(o.input_path_stats(), InputPathStats::default());
        {
            let mut state = o.shared.state.lock();
            o.shared.install_channels(&mut state);
            o.shared
                .on_channel_opened(&mut state, DataChannelKind::Control);
            o.shared
                .on_channel_opened(&mut state, DataChannelKind::Input);
        }
        let waiting = o.input_path_stats();
        assert!(waiting.control_open && waiting.input_open);
        assert!(!waiting.message_ready && !waiting.authorization_started && !waiting.flush_running);
        assert_eq!(waiting.enqueue_successes, 0);
        {
            let mut state = o.shared.state.lock();
            o.shared
                .execute(&mut state, vec![ChannelAction::HandshakeCompleted]);
        }
        let ready = o.input_path_stats();
        assert!(ready.message_ready && ready.authorization_started && ready.flush_running);
        assert!(ready.enqueue_successes + ready.enqueue_failures > 0);
        o.disconnect(DisconnectIntent::UserInitiated);
        let ended = o.input_path_stats();
        assert!(!ended.authorization_started && !ended.flush_running);
    }

    #[tokio::test(start_paused = true)]
    async fn peer_timeout_never_claims_connected_or_video_available() {
        let http = Arc::new(FakeHttp::new());
        enqueue_happy_session(&http);
        enqueue_happy_session(&http);
        let fake = Arc::new(FakeTransport::new());
        let o = SignalingOrchestrator::new(Some(api_with(&http)), None, fake as Arc<dyn Transport>)
            .unwrap();
        // A delayed notification from a previous session must not confirm this peer.
        o.shared
            .peer_state
            .send_replace(PeerConnectionState::Connected);
        let mut events = o.subscribe();
        o.connect_stream(StreamKind::Cloud, "target", "");
        let seen = wait_for_lifecycle(&mut events, StreamLifecycleState::Failed).await;
        assert!(!seen.contains(&OrchestratorEvent::Lifecycle(
            StreamLifecycleState::Connected
        )));
        assert!(!seen.contains(&OrchestratorEvent::VideoTrackAvailable));
        assert!(
            o.last_error()
                .message
                .contains("no network path was confirmed")
        );
        let history = o.startup_history();
        let attempts: Vec<_> = history.attempts.into_iter().flatten().collect();
        assert_eq!(attempts.len(), MAX_ATTEMPTS as usize);
        assert!(
            attempts
                .iter()
                .all(|a| a.stages_ms[Stage::PeerConnected as usize].is_none())
        );
        assert_eq!(attempts.last().unwrap().outcome, Outcome::Failed);
        assert!(attempts.iter().all(|a| a.ended_ms.is_some()));
    }

    #[tokio::test(start_paused = true)]
    async fn terminal_failure_stops_background_work_preserves_error_and_allows_new_session() {
        let http = Arc::new(FakeHttp::new());
        enqueue_happy_session(&http);
        let fake = Arc::new(FakeTransport::new());
        fake.set_connection_state_silently(PeerConnectionState::Connected);
        let o = SignalingOrchestrator::new(
            Some(api_with(&http)),
            None,
            fake.clone() as Arc<dyn Transport>,
        )
        .unwrap();
        o.shared.state.lock().max_attempts = 1;
        o.set_diagnostics_polling_enabled(true);
        let mut events = o.subscribe();
        o.connect_stream(StreamKind::Cloud, "target", "");
        wait_for_lifecycle(&mut events, StreamLifecycleState::Connected).await;
        let session = o.session().unwrap();
        assert!(session.keepalive_running());
        for kind in [
            DataChannelKind::Message,
            DataChannelKind::Control,
            DataChannelKind::Input,
        ] {
            o.handle_transport_event(TransportEvent::ChannelOpened(kind));
        }
        o.handle_transport_event(TransportEvent::TextReceived {
            kind: DataChannelKind::Message,
            text: r#"{"type":"HandshakeAck"}"#.into(),
        });
        assert!(o.shared.state.lock().tasks.channel_timer.is_some());
        o.handle_transport_event(TransportEvent::Failed("test network failure".into()));
        assert_eq!(o.lifecycle(), StreamLifecycleState::Failed);
        assert_eq!(o.last_error().message, "test network failure");
        o.shared
            .set_lifecycle_now(StreamLifecycleState::ConnectingWebRTC);
        assert_eq!(
            o.lifecycle(),
            StreamLifecycleState::Failed,
            "late progress must not revive a failed session"
        );
        assert!(o.session().is_none());
        assert!(!session.keepalive_running());
        assert_eq!(fake.close_count(), 1);
        let sent = fake.sent_count();
        {
            let state = o.shared.state.lock();
            assert!(state.tasks.stats.is_none() && state.tasks.channel_timer.is_none());
            assert!(state.control.is_none() && state.input.is_none());
        }
        tokio::time::advance(KEEPALIVE_INTERVAL * 3).await;
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        assert_eq!(fake.sent_count(), sent);
        assert!(
            !http
                .requests()
                .iter()
                .any(|r| r.url.ends_with("/keepalive"))
        );
        o.handle_transport_event(TransportEvent::Failed("late old error".into()));
        assert_eq!(o.last_error().message, "test network failure");
        assert_eq!(fake.close_count(), 1);
        enqueue_happy_session(&http);
        fake.set_connection_state_silently(PeerConnectionState::Connected);
        let mut next = o.subscribe();
        o.connect_stream(StreamKind::Cloud, "fresh", "");
        wait_for_lifecycle(&mut next, StreamLifecycleState::Connected).await;
        let closed = fake.close_count();
        o.shared.finish_failed_attempt(); // A delayed request must not close a fresh peer.
        assert_eq!(fake.close_count(), closed);
        assert!(o.session().unwrap().keepalive_running());
        assert_eq!(o.last_error(), StreamError::default());
    }

    #[tokio::test(start_paused = true)]
    async fn only_unconfirmed_home_retry_uses_browser_ice_while_cloud_keeps_legacy() {
        for (kind, dual_first) in [
            (StreamKind::Home, false),
            (StreamKind::Cloud, false),
            (StreamKind::Home, true),
        ] {
            let http = Arc::new(FakeHttp::new());
            enqueue_happy_session(&http); // First attempt never confirms a peer.
            http.enqueue_json("/play", PLAY_RESPONSE, 200);
            http.enqueue_json("/state", r#"{"state":"Provisioned"}"#, 200);
            http.enqueue_for(
                "POST",
                "/sdp",
                Reply::new(200, br#"{"sdp":"ANSWER"}"#.to_vec()),
            );
            http.enqueue_for("POST", "/ice", Reply::new(200, Vec::new()));
            http.enqueue_for(
                "GET",
                "/ice",
                Reply {
                    delay_ms: 250,
                    ..Reply::new(200, ICE_RESPONSE.as_bytes().to_vec())
                },
            );
            let fake = Arc::new(FakeTransport::new());
            fake.set_local_candidates(vec![
                IceCandidatePayload::new("candidate:1 1 UDP 1 192.0.2.1 5000 typ host"),
                IceCandidatePayload::new("candidate:2 1 UDP 1 2001:db8::1 5000 typ host"),
            ]);
            let api = api_with(&http);
            let o = SignalingOrchestrator::new(
                Some(api.clone()),
                None,
                fake.clone() as Arc<dyn Transport>,
            )
            .unwrap();
            o.set_home_api(Some(api));
            if dual_first {
                let mut config = StreamingConfig::defaults();
                config.dual_stack_first = true;
                o.set_config(config);
            }
            let observed = http.clone();
            let next_peer = fake.clone();
            tokio::spawn(async move {
                loop {
                    if observed
                        .requests()
                        .iter()
                        .filter(|r| r.method == "POST" && r.url.ends_with("/ice"))
                        .count()
                        >= 2
                    {
                        next_peer.set_connection_state_silently(PeerConnectionState::Connected);
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            });
            let mut events = o.subscribe();
            o.connect_stream(kind, "target", "");
            wait_for_lifecycle(&mut events, StreamLifecycleState::Connected).await;
            let posts: Vec<Value> = http
                .requests()
                .iter()
                .filter(|r| r.method == "POST" && r.url.ends_with("/ice"))
                .map(|r| serde_json::from_slice(&r.body).unwrap())
                .collect();
            assert_eq!(posts.len(), 2);
            assert_eq!(o.attempt(), MAX_ATTEMPTS);
            let dual: Vec<bool> = fake
                .offer_dual_stack()
                .into_iter()
                .rev()
                .take(2)
                .rev()
                .collect();
            if dual_first {
                // Mobile data: every family first, then the IPv4-first baseline.
                assert_eq!(dual, [true, false]);
                assert_eq!(posts[0]["candidates"].as_array().unwrap().len(), 3);
                assert_eq!(posts[1]["messageType"], "iceCandidate");
                o.disconnect(DisconnectIntent::UserInitiated);
                continue;
            }
            assert_eq!(posts[0]["messageType"], "iceCandidate");
            assert_eq!(posts[0]["candidate"].as_array().unwrap().len(), 2);
            // Only the Remote Play retry gathers IPv6 as well.
            assert_eq!(dual, [false, kind == StreamKind::Home]);
            if kind == StreamKind::Home {
                let candidates = posts[1]["candidates"].as_array().unwrap();
                assert_eq!(candidates.len(), 3);
                assert_eq!(candidates[2], "a=end-of-candidates");
            } else {
                assert_eq!(posts[1]["messageType"], "iceCandidate");
                assert_eq!(posts[1]["candidate"].as_array().unwrap().len(), 2);
            }
            o.disconnect(DisconnectIntent::UserInitiated);
            o.connect_stream(kind, "fresh", "");
            assert!(
                !o.shared.state.lock().browser_ice_retry,
                "a new launch must start with the working baseline"
            );
            o.disconnect(DisconnectIntent::UserInitiated);
        }
        let fake = Arc::new(FakeTransport::new());
        fake.set_connection_state_silently(PeerConnectionState::Connected);
        let o = orchestrator(&fake);
        {
            let mut state = o.shared.state.lock();
            state.kind = StreamKind::Home;
            state.lifecycle = StreamLifecycleState::ConnectingWebRTC;
            state.attempt = 1;
        }
        o.shared.fail_now(
            StreamErrorCode::WebRtc,
            "late startup error after peer connected",
        );
        assert!(!o.shared.state.lock().browser_ice_retry);
    }

    /// NexusOS regression: a Remote Play (home) session whose console goes straight to
    /// `Provisioned` must connect, not wait for `ReadyToConnect` until it times out.
    #[tokio::test(start_paused = true)]
    async fn home_session_connects_when_console_is_provisioned_directly() {
        let http = Arc::new(FakeHttp::new());
        http.enqueue_json("/play", PLAY_RESPONSE, 200);
        http.enqueue_json("/state", r#"{"state":"Provisioning"}"#, 200);
        http.enqueue_json("/state", r#"{"state":"Provisioned"}"#, 200);
        http.enqueue_for(
            "POST",
            "/sdp",
            Reply::new(200, br#"{"sdp":"ANSWER"}"#.to_vec()),
        );
        http.enqueue_for("POST", "/ice", Reply::new(200, Vec::new()));
        http.enqueue_for(
            "GET",
            "/ice",
            Reply::new(200, ICE_RESPONSE.as_bytes().to_vec()),
        );
        let fake = Arc::new(FakeTransport::new());
        fake.set_requires_candidates_before_remote_description(true);
        fake.set_local_candidates(vec![IceCandidatePayload::new(
            "candidate:7 1 UDP 2130706431 192.168.1.2 50000 typ host",
        )]);
        let orchestrator =
            SignalingOrchestrator::new(None, None, Arc::clone(&fake) as Arc<dyn Transport>)
                .expect("orchestrator");
        orchestrator.set_home_api(Some(api_with(&http)));
        let mut events = orchestrator.subscribe();
        fake.set_connection_state_silently(PeerConnectionState::Connected);
        orchestrator.connect_stream(StreamKind::Home, "F4000000", "");
        wait_for_lifecycle(&mut events, StreamLifecycleState::Connected).await;
        let play = http
            .requests()
            .into_iter()
            .find(|r| r.url.ends_with("/play"))
            .expect("play request");
        assert!(play.url.contains("/v5/sessions/home/play"));
        assert!(play.body_text().contains("F4000000"));
    }

    #[tokio::test(start_paused = true)]
    async fn run_connect_reaches_connected_over_fake_http() {
        let http = Arc::new(FakeHttp::new());
        enqueue_happy_session(&http);
        let api = api_with(&http);
        let fake = Arc::new(FakeTransport::new());
        fake.set_requires_candidates_before_remote_description(true);
        fake.set_local_candidates(vec![IceCandidatePayload::new(
            "candidate:7 1 UDP 2130706431 192.168.1.2 50000 typ host",
        )]);
        let orchestrator = SignalingOrchestrator::new(
            Some(Arc::clone(&api)),
            None,
            Arc::clone(&fake) as Arc<dyn Transport>,
        )
        .expect("orchestrator");
        orchestrator.set_diagnostics_polling_enabled(true);
        let mut events = orchestrator.subscribe();

        // The peer reports connected once the remote description is in.
        fake.set_connection_state_silently(PeerConnectionState::Connected);
        orchestrator.connect_stream(StreamKind::Cloud, "9PABC", "msa-token");
        assert_eq!(
            orchestrator.lifecycle(),
            StreamLifecycleState::StartingSession
        );

        let seen = wait_for_lifecycle(&mut events, StreamLifecycleState::Connected).await;
        let lifecycles: Vec<_> = seen
            .iter()
            .filter_map(|event| match event {
                OrchestratorEvent::Lifecycle(state) => Some(*state),
                _ => None,
            })
            .collect();
        assert_eq!(
            lifecycles,
            vec![
                StreamLifecycleState::StartingSession,
                StreamLifecycleState::Provisioning,
                StreamLifecycleState::WaitingForResources,
                StreamLifecycleState::Provisioning,
                StreamLifecycleState::ConnectingWebRTC,
                StreamLifecycleState::Connected,
            ]
        );
        assert!(seen.contains(&OrchestratorEvent::WaitingForResources(120)));
        assert!(seen.contains(&OrchestratorEvent::VideoTrackAvailable));
        assert_eq!(
            orchestrator.disconnect_intent(),
            DisconnectIntent::Reconnectable
        );
        assert_eq!(orchestrator.attempt(), 1);

        // Offer processed with the SdpProcessor (stereo) and set locally.
        let local = fake.local_description().expect("local description");
        assert_eq!(local.kind, "offer");
        assert!(local.sdp.contains("stereo=1"));
        let remote = fake.remote_description().expect("remote description");
        assert_eq!(remote.kind, "answer");
        assert_eq!(remote.sdp, "ANSWER");
        // Candidates-first backend: every candidate before the remote description.
        assert_eq!(fake.remote_candidates().len(), 1);
        assert_eq!(fake.candidates_added_before_remote_description(), 1);

        let startup = orchestrator.startup_history();
        let attempt = startup.attempts[0].expect("retained setup history");
        assert_eq!(attempt.number, 1);
        assert_eq!(attempt.outcome, Outcome::PeerConnected);
        assert!(attempt.stages_ms.iter().all(Option::is_some));
        assert!(attempt.stages_ms.windows(2).all(|pair| pair[0] <= pair[1]));

        // The local candidate was tagged with the offer's ufrag and posted.
        let ice_post = http
            .requests()
            .into_iter()
            .find(|request| request.method == "POST" && request.url.ends_with("/ice"))
            .expect("ICE post");
        assert!(ice_post.body_text().contains("fakeufrag"));

        let session = orchestrator.session().expect("session");
        assert_eq!(session.session_path(), "/v5/sessions/cloud/ABCD");
        assert!(session.keepalive_running());

        // Stats polling was requested before connecting and starts on Connected.
        fake.set_stats(StreamingStatsSnapshot {
            negotiated_width: 1920,
            negotiated_height: 1080,
            frames_per_second: 59.9,
            ..StreamingStatsSnapshot::default()
        });
        assert!(try_until(|| orchestrator.stats().frames_per_second > 59.0).await);

        // Teardown: channels, keepalive, session delete (best effort), transport.
        http.enqueue_for(
            "DELETE",
            "/v5/sessions/cloud/ABCD",
            Reply::new(204, Vec::new()),
        );
        orchestrator.disconnect(DisconnectIntent::UserInitiated);
        assert_eq!(orchestrator.lifecycle(), StreamLifecycleState::Disconnected);
        assert!(orchestrator.session().is_none());
        assert!(!session.keepalive_running());
        assert_eq!(fake.close_count(), 1);
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        assert!(
            http.requests()
                .iter()
                .any(|request| request.method == "DELETE")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ready_to_connect_sends_msal_auth_and_waits_for_provisioned() {
        let http = Arc::new(FakeHttp::new());
        http.enqueue_json("/play", PLAY_RESPONSE, 200);
        http.enqueue_json("/state", r#"{"state":"ReadyToConnect"}"#, 200);
        http.enqueue_for("POST", "/connect", Reply::new(202, Vec::new()));
        http.enqueue_json("/state", r#"{"state":"Provisioned"}"#, 200);
        http.enqueue_for(
            "POST",
            "/sdp",
            Reply::new(200, br#"{"sdp":"ANSWER"}"#.to_vec()),
        );
        http.enqueue_for("POST", "/ice", Reply::new(200, Vec::new()));
        http.enqueue_for(
            "GET",
            "/ice",
            Reply::new(200, ICE_RESPONSE.as_bytes().to_vec()),
        );
        let api = api_with(&http);
        let fake = Arc::new(FakeTransport::new());
        let orchestrator =
            SignalingOrchestrator::new(Some(api), None, Arc::clone(&fake) as Arc<dyn Transport>)
                .expect("orchestrator");
        let mut events = orchestrator.subscribe();
        orchestrator.connect_stream(StreamKind::Cloud, "9PABC", "msa-token");
        // Chromium order: remote description first, then candidates; the peer only
        // reports connected a while later.
        let later = Arc::clone(&fake);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(750)).await;
            later.set_connection_state(PeerConnectionState::Connected);
        });
        let seen = wait_for_lifecycle(&mut events, StreamLifecycleState::Connected).await;
        assert!(seen.contains(&OrchestratorEvent::Lifecycle(
            StreamLifecycleState::ReadyToConnect
        )));
        let connect = http
            .requests()
            .into_iter()
            .find(|request| request.url.ends_with("/connect"))
            .expect("connect request");
        assert!(connect.body_text().contains("msa-token"));
        assert_eq!(fake.candidates_added_before_remote_description(), 0);
        assert_eq!(fake.remote_candidates().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn home_first_attempt_gives_way_after_eight_seconds_and_the_retry_gets_thirty() {
        let http = Arc::new(FakeHttp::new());
        enqueue_happy_session(&http);
        enqueue_happy_session(&http);
        let fake = Arc::new(FakeTransport::new());
        let o = SignalingOrchestrator::new(None, None, fake as Arc<dyn Transport>).unwrap();
        o.set_home_api(Some(api_with(&http)));
        let mut events = o.subscribe();
        o.connect_stream(StreamKind::Home, "console", "");
        wait_for_lifecycle(&mut events, StreamLifecycleState::Failed).await;
        let attempts: Vec<_> = o.startup_history().attempts.into_iter().flatten().collect();
        assert_eq!(attempts.len(), 2);
        let waited = |a: &crate::startup::Attempt| {
            a.ended_ms.unwrap() - a.stages_ms[Stage::CandidatesExchanged as usize].unwrap()
        };
        assert!(
            (8_000..9_000).contains(&waited(&attempts[0])),
            "{:?}",
            attempts[0]
        );
        assert!(
            (30_000..31_000).contains(&waited(&attempts[1])),
            "{:?}",
            attempts[1]
        );
        assert!(o.last_error().message.contains("within 30 seconds"));
    }

    #[tokio::test(start_paused = true)]
    async fn connect_step_waits_for_a_sign_in_pass_fetched_alongside_the_start() {
        let http = Arc::new(FakeHttp::new());
        http.enqueue_json("/play", PLAY_RESPONSE, 200);
        http.enqueue_json("/state", r#"{"state":"ReadyToConnect"}"#, 200);
        http.enqueue_for("POST", "/connect", Reply::new(202, Vec::new()));
        http.enqueue_json("/state", r#"{"state":"Provisioned"}"#, 200);
        http.enqueue_for(
            "POST",
            "/sdp",
            Reply::new(200, br#"{"sdp":"ANSWER"}"#.to_vec()),
        );
        http.enqueue_for("POST", "/ice", Reply::new(200, Vec::new()));
        http.enqueue_for(
            "GET",
            "/ice",
            Reply::new(200, ICE_RESPONSE.as_bytes().to_vec()),
        );
        let fake = Arc::new(FakeTransport::new());
        fake.set_connection_state_silently(PeerConnectionState::Connected);
        let o = SignalingOrchestrator::new(None, None, fake as Arc<dyn Transport>).unwrap();
        o.set_home_api(Some(api_with(&http)));
        let mut events = o.subscribe();
        let (token_tx, token_rx) = watch::channel(None::<String>);
        o.connect_stream_with_token_source(StreamKind::Home, "console", token_rx);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let _ = token_tx.send(Some("late-pass".to_owned()));
        });
        wait_for_lifecycle(&mut events, StreamLifecycleState::Connected).await;
        let connect = http
            .requests()
            .into_iter()
            .find(|request| request.url.ends_with("/connect"))
            .expect("connect request");
        assert!(connect.body_text().contains("late-pass"));
    }

    #[tokio::test(start_paused = true)]
    async fn rejected_login_is_not_retried_as_a_network_failure() {
        let http = Arc::new(FakeHttp::new());
        http.enqueue_json("/play", "{}", 401);
        let fake = Arc::new(FakeTransport::new());
        let orchestrator =
            SignalingOrchestrator::new(Some(api_with(&http)), None, fake.clone()).unwrap();
        orchestrator.set_home_api(Some(api_with(&http)));
        let mut events = orchestrator.subscribe();
        orchestrator.connect_stream(StreamKind::Home, "CONSOLE", "msa-token");
        wait_for_lifecycle(&mut events, StreamLifecycleState::Failed).await;
        assert_eq!(
            orchestrator.last_error().code,
            StreamErrorCode::Authentication
        );
        assert_eq!(orchestrator.attempt(), 1);
        assert!(no_peer_left(&fake).await);
    }

    #[tokio::test(start_paused = true)]
    async fn connect_step_preserves_transfer_token_when_msa_login_renews() {
        use nexus_xbox::token_store::{MemoryTokenStore, TokenStore};
        let http = Arc::new(FakeHttp::new());
        http.enqueue_json("/play", PLAY_RESPONSE, 200);
        http.enqueue_json("/state", r#"{"state":"ReadyToConnect"}"#, 200);
        http.enqueue_for("POST", "/connect", Reply::new(202, Vec::new()));
        http.enqueue_json("/state", r#"{"state":"Provisioned"}"#, 200);
        let store = Arc::new(MemoryTokenStore::default());
        store.save_msa_token("renewed-msa").unwrap();
        let auth = Arc::new(MicrosoftAuthService::new(http.clone(), store));
        let fake = Arc::new(FakeTransport::new());
        fake.set_offer_error(Some("stop after provisioning"));
        let orchestrator =
            SignalingOrchestrator::new(Some(api_with(&http)), Some(auth), fake).unwrap();
        orchestrator.set_home_api(Some(api_with(&http)));
        orchestrator.shared.state.lock().max_attempts = 1;
        let mut events = orchestrator.subscribe();
        orchestrator.connect_stream(StreamKind::Home, "CONSOLE", "captured-transfer-token");
        wait_for_lifecycle(&mut events, StreamLifecycleState::Failed).await;
        let connect = http
            .requests()
            .into_iter()
            .find(|r| r.url.ends_with("/connect"))
            .unwrap();
        assert!(connect.body_text().contains("captured-transfer-token"));
        assert!(!connect.body_text().contains("renewed-msa"));
    }

    #[tokio::test(start_paused = true)]
    async fn missing_msa_token_is_an_authentication_failure_without_retry() {
        let http = Arc::new(FakeHttp::new());
        http.enqueue_json("/play", PLAY_RESPONSE, 200);
        http.enqueue_json("/state", r#"{"state":"ReadyToConnect"}"#, 200);
        let api = api_with(&http);
        let fake = Arc::new(FakeTransport::new());
        let orchestrator =
            SignalingOrchestrator::new(Some(api), None, Arc::clone(&fake) as Arc<dyn Transport>)
                .expect("orchestrator");
        let mut events = orchestrator.subscribe();
        orchestrator.connect_stream(StreamKind::Cloud, "9PABC", "");
        let seen = wait_for_lifecycle(&mut events, StreamLifecycleState::Failed).await;
        let error = orchestrator.last_error();
        assert_eq!(error.code, StreamErrorCode::Authentication);
        assert_eq!(
            error.message,
            "Missing MSA token for the /connect auth step"
        );
        assert!(seen.contains(&OrchestratorEvent::Error(error)));
        assert_eq!(orchestrator.attempt(), 1);
        assert!(no_peer_left(&fake).await);
    }

    #[tokio::test(start_paused = true)]
    async fn webrtc_failure_rerolls_the_session_once() {
        let http = Arc::new(FakeHttp::new());
        for _ in 0..2 {
            http.enqueue_json("/play", PLAY_RESPONSE, 200);
            http.enqueue_json("/state", r#"{"state":"Provisioned"}"#, 200);
        }
        let api = api_with(&http);
        let fake = Arc::new(FakeTransport::new());
        fake.set_offer_error(Some("peer_connection_create_offer failed"));
        let orchestrator =
            SignalingOrchestrator::new(Some(api), None, Arc::clone(&fake) as Arc<dyn Transport>)
                .expect("orchestrator");
        let mut events = orchestrator.subscribe();
        orchestrator.connect_stream(StreamKind::Cloud, "9PABC", "msa-token");
        let seen = wait_for_lifecycle(&mut events, StreamLifecycleState::Failed).await;

        // Two /play requests: the second attempt re-rolled the session.
        let plays = http
            .requests()
            .iter()
            .filter(|request| request.url.ends_with("/play"))
            .count();
        assert_eq!(plays, 2);
        assert_eq!(orchestrator.attempt(), 2);
        assert_eq!(fake.offers_created(), 2);
        assert_eq!(orchestrator.last_error().code, StreamErrorCode::WebRtc);
        // The first failure only reports Provisioning (retrying), not an error event.
        let errors = seen
            .iter()
            .filter(|event| matches!(event, OrchestratorEvent::Error(_)))
            .count();
        assert_eq!(errors, 1);
        let connecting = seen
            .iter()
            .filter(|event| {
                **event == OrchestratorEvent::Lifecycle(StreamLifecycleState::ConnectingWebRTC)
            })
            .count();
        assert_eq!(connecting, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_pending_connect_stops_the_attempt_quietly() {
        let http = Arc::new(FakeHttp::new());
        http.enqueue_json("/play", PLAY_RESPONSE, 200);
        http.enqueue_json("/state", r#"{"state":"Provisioning"}"#, 200);
        http.enqueue_json("/state", r#"{"state":"Provisioned"}"#, 200);
        let api = api_with(&http);
        let fake = Arc::new(FakeTransport::new());
        let orchestrator =
            SignalingOrchestrator::new(Some(api), None, Arc::clone(&fake) as Arc<dyn Transport>)
                .expect("orchestrator");
        orchestrator.connect_stream(StreamKind::Cloud, "9PABC", "msa-token");
        // A second connect while one is in progress is ignored.
        orchestrator.connect_stream(StreamKind::Cloud, "other", "msa-token");
        orchestrator.cancel_pending_connect();
        tokio::time::sleep(Duration::from_secs(5)).await;
        tokio::task::yield_now().await;
        // Cancelled before the session became Provisioned: no offer, no failure.
        assert_eq!(fake.offers_created(), 0);
        assert_ne!(orchestrator.lifecycle(), StreamLifecycleState::Failed);
        assert_ne!(orchestrator.lifecycle(), StreamLifecycleState::Connected);
        assert_eq!(orchestrator.last_error(), StreamError::default());
    }

    #[test]
    fn transport_events_are_dispatched_by_the_bridge_thread() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let _guard = runtime.enter();
        let fake = Arc::new(FakeTransport::new());
        let orchestrator = orchestrator(&fake);
        orchestrator.connect_stream(StreamKind::Cloud, "test", "");
        fake.push_event(TransportEvent::ChannelOpened(DataChannelKind::Message));
        fake.set_connection_state(PeerConnectionState::Connected);
        fake.push_event(TransportEvent::Failed("dtls timeout".to_owned()));

        // QTRY_VERIFY: the bridge thread delivers asynchronously.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline
            && orchestrator.last_error().message != "dtls timeout"
        {
            std::thread::sleep(Duration::from_millis(1));
        }
        let message = fake.sent_on(DataChannelKind::Message);
        assert_eq!(message.len(), 1);
        assert!(message[0].text().contains("\"type\":\"Handshake\""));
        assert_eq!(orchestrator.last_error().message, "dtls timeout");
        // Attempt 1 of 2 failed with a retryable code: the orchestrator is retrying.
        assert_eq!(orchestrator.lifecycle(), StreamLifecycleState::Provisioning);
        assert_eq!(orchestrator.attempt(), 1);
        drop(orchestrator);
    }

    #[test]
    fn options_from_config_mirror_the_cpp() {
        let mut config = StreamingConfig::defaults();
        config.preferred_sdp_codec = "VP9".to_owned();
        config.scale_video_caps_to_1080 = true;
        config.h264_profile_level_id = "42e020".to_owned();

        let web = options_from_config(&config, false);
        assert_eq!(web.max_video_bitrate_kbps, 120_000);
        assert_eq!(web.max_audio_bitrate_kbps, 48_000);
        assert_eq!(web.preferred_video_codec, "VP9");
        assert_eq!(web.max_video_frame_rate, 60);
        assert_eq!(web.h264_profile_level_id_override, "640029");
        assert!(web.inject_bitrate_lines);
        assert!(!web.scale_video_caps_to_1080);
        assert!(web.h264_profile_level_id.is_empty());
        assert!(web.stereo_audio);

        let native = options_from_config(&config, true);
        assert_eq!(native.max_video_bitrate_kbps, 0);
        assert_eq!(native.max_video_frame_rate, 0);
        assert!(!native.inject_bitrate_lines);
        assert!(native.scale_video_caps_to_1080);
        assert_eq!(native.h264_profile_level_id, "42e020");
        assert!(native.preferred_video_codec.is_empty());
    }

    #[test]
    fn new_outside_a_runtime_is_an_error() {
        let fake = Arc::new(FakeTransport::new());
        assert!(SignalingOrchestrator::new(None, None, fake as Arc<dyn Transport>).is_err());
    }
}
