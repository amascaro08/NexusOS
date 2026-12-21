//! Port of qt/src/app/StreamController.{h,cpp} (the host side: bridge wiring, native
//! frame and audio plumbing, `setOutput`), qt/src/app/VideoFrameProvider.{h,cpp} (the
//! frame hand-off to the view), qt/src/app/AudioOutput.cpp (its use by the controller),
//! qt/src/app/GamepadInputSource.cpp (the 8 ms `QTimer`) and the renderer hand-off of
//! qt/src/app/MetalVideoItem.mm, onto the [`crate::state`] contract.
//!
//! The controller logic itself (`startCloudStream`, `stopStreaming`, `refreshPreferences`,
//! the lifecycle text) is `nexus_stream::orchestrator::StreamController`; this module is
//! what the Qt `StreamController` constructor wired around it and what QML pulled from it:
//!
//! * One [`FrameMailbox`] for the app lifetime. The reader is the [`VideoSource`] the
//!   stream view locks once per frame (the `VideoFrameProvider` / `MetalVideoItem` input);
//!   the writer sits behind a [`DecodeThread`] whose frame callback bumps
//!   `videoFrameSerial` and requests a repaint (the `nativePixelBuffer` queued connection).
//! * A [`NativeMediaPipeline`] installed as the transport's media sink, its audio sink
//!   feeding an [`AudioOutput`] (`nativeAudioFrame` -> `AudioOutput::push`).
//! * A 125 Hz input thread owning the [`GamepadInputSource`] (`updatePolling`'s timer),
//!   active only while the controller is `Connected`, that also plays server rumble on
//!   the physical controller scaled by `AppSettings::vibration_intensity`.
//! * A host thread that drains [`StreamCommand`]s and the orchestrator / pipeline events
//!   (the QML frame hop) and mirrors the controller into the [`StreamSnapshot`].
//!
//! Differences from the C++: `videoFrameSerial` restarts at 0 when a stream ends (the
//! snapshot documents "0 until the first frame" per stream); the C++ kept counting.
//! `gpuVideo` is derived from the frame type (`CvPixelBuffer`) rather than from which
//! bridge signal fired.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use nexus_input::source::{
    GamepadInputSource, POLL_INTERVAL_MS, Sampler, TriggerSide as InputTriggerSide,
};
use nexus_media::{AudioOutput, Frame, FrameMailbox, FrameSink, VideoDecoder};
use nexus_proto::input::models::ControllerSettings;
use nexus_proto::input::packet::VibrationReport;
use nexus_proto::preferences::stream_resolution_to_string;
use nexus_proto::streaming_config::StreamingConfig;
use nexus_proto::streaming_types::{StreamLifecycleState, StreamingStatsSnapshot};
use nexus_stream::decode_thread::{DecodeFeedback, DecodeThread, FrameCallback, SubmitOutcome};
use nexus_stream::orchestrator::{
    OrchestratorEvent, RuntimeSignal, SharedInputQueue, StreamController, StreamSettings,
};
use nexus_stream::pipeline::{AuSink, AudioSink, DecodeStats, NativeMediaPipeline, PipelineEvent};
use nexus_webrtc::ConfigurableMediaSink;
use nexus_webrtc::native::WebRtcTransport;
use nexus_webrtc::{MediaSink, Transport, now_ms};
use nexus_xbox::auth::MicrosoftAuthService;
use nexus_xbox::client::XCloudApiClient;
use parking_lot::{Mutex, RwLock};
use tokio::runtime::Handle as RuntimeHandle;

use crate::services::resolution_from_profile;
use crate::state::{
    AppSettings, Handle, Repaint, StreamCommand, StreamHandle, StreamSnapshot, TriggerSide,
    VideoSource,
};

const LOG: &str = "StreamController";
#[cfg(all(not(target_os = "macos"), not(feature = "ffmpeg")))]
const VIDEO_LOG: &str = "Video";
const CONTROLLER_LOG: &str = "Controller";

/// How often the host thread drains controller and pipeline events when no command
/// arrives (the QML frame hop; the CLI uses the same cadence).
pub const POLL_INTERVAL: Duration = Duration::from_millis(20);
/// Capacity of the pipeline event channel; the pipeline sends with `try_send`.
const PIPELINE_EVENT_CAPACITY: usize = 256;
/// Cadence of the decode-stats publish from the pump thread (the C++ `kBitrateWindowMs`).
const PUBLISH_INTERVAL_MS: u64 = 1000;

// ----------------------------------------------------------------------------- factories

/// Builds the video decoder on the decode thread, given the sink frames must go to.
pub type DecoderFactory = Box<dyn FnOnce(FrameSink) -> Box<dyn VideoDecoder> + Send>;

/// The platform decoder: VideoToolbox on macOS (`NEXUSOS_SOFTWARE_VIDEO` honoured), the
/// FFmpeg elsewhere when enabled (otherwise a counting null decoder). `hardware_decode`
/// (`AppSettings::hardware_decode`) selects the FFmpeg VAAPI hwaccel on Linux.
#[cfg_attr(
    not(all(target_os = "linux", feature = "ffmpeg")),
    allow(unused_variables)
)]
pub fn default_decoder_factory(hardware_decode: bool, zero_copy: bool) -> DecoderFactory {
    // `NEXUSOS_SOFTWARE_VIDEO=ffmpeg` selects the portable backend when it is compiled in.
    #[cfg(feature = "ffmpeg")]
    if ffmpeg_requested() {
        return ffmpeg_decoder_factory();
    }
    #[cfg(all(target_os = "macos", feature = "ffmpeg"))]
    {
        // VideoToolbox first; when it cannot decode (no session, repeated invalid
        // sessions, keyframes without output) FFmpeg software decoding takes over for the
        // rest of the stream (docs/archive/PORTING_PLAN.md 5.2, `nexus_media::fallback`). Software,
        // not the FFmpeg VideoToolbox hwaccel: that is the decoder that just failed.
        Box::new(|sink| {
            Box::new(nexus_media::FallbackDecoder::with_config(
                nexus_media::FallbackConfig::default().with_names("VideoToolbox", "FFmpeg"),
                sink,
                |sink| Box::new(nexus_media::vt::VtDecoder::with_defaults(sink)),
                |sink| {
                    let config = nexus_media::ffmpeg::FfmpegConfig {
                        hwaccel: nexus_media::ffmpeg::Hwaccel::None,
                        ..nexus_media::ffmpeg::FfmpegConfig::default()
                    };
                    Box::new(nexus_media::ffmpeg::FfmpegDecoder::new(config, sink))
                },
            ))
        })
    }
    #[cfg(all(target_os = "macos", not(feature = "ffmpeg")))]
    {
        Box::new(|sink| Box::new(nexus_media::vt::VtDecoder::with_defaults(sink)))
    }
    #[cfg(all(target_os = "linux", feature = "ffmpeg"))]
    if hardware_decode && std::env::var_os(nexus_media::ffmpeg::SOFTWARE_VIDEO_ENV).is_none() {
        // NexusOS: VA-API first; if it fails at runtime (driver errors, keyframes without
        // output) software decoding takes over for the rest of the stream. Device creation
        // failures already fall back inside the FFmpeg backend.
        if zero_copy {
            tracing::info!(target: "Video", "zero-copy video enabled (VA-API surfaces exported as DMA-BUF)");
        }
        return Box::new(move |sink| {
            Box::new(nexus_media::FallbackDecoder::with_config(
                nexus_media::FallbackConfig::default().with_names("VA-API", "FFmpeg software"),
                sink,
                move |sink| {
                    let config = nexus_media::ffmpeg::FfmpegConfig {
                        hwaccel: nexus_media::ffmpeg::Hwaccel::Vaapi,
                        native_frames: zero_copy,
                        ..nexus_media::ffmpeg::FfmpegConfig::default()
                    };
                    Box::new(nexus_media::ffmpeg::FfmpegDecoder::new(config, sink))
                },
                |sink| {
                    let config = nexus_media::ffmpeg::FfmpegConfig {
                        hwaccel: nexus_media::ffmpeg::Hwaccel::None,
                        ..nexus_media::ffmpeg::FfmpegConfig::default()
                    };
                    Box::new(nexus_media::ffmpeg::FfmpegDecoder::new(config, sink))
                },
            ))
        });
    }
    #[cfg(all(not(target_os = "macos"), feature = "ffmpeg"))]
    {
        ffmpeg_decoder_factory()
    }
    #[cfg(all(not(target_os = "macos"), not(feature = "ffmpeg")))]
    {
        Box::new(|sink| {
            drop(sink);
            tracing::warn!(target: VIDEO_LOG, "no video decoder on this platform (build with --features ffmpeg); access units are discarded");
            Box::new(NullDecoder)
        })
    }
}

#[cfg(feature = "ffmpeg")]
fn ffmpeg_requested() -> bool {
    std::env::var(nexus_media::ffmpeg::SOFTWARE_VIDEO_ENV)
        .is_ok_and(|value| value.trim().eq_ignore_ascii_case("ffmpeg"))
}

#[cfg(feature = "ffmpeg")]
fn ffmpeg_decoder_factory() -> DecoderFactory {
    Box::new(|sink| Box::new(nexus_media::ffmpeg::FfmpegDecoder::with_defaults(sink)))
}

/// Accepts every access unit and produces no frames (platforms without a decoder yet).
#[cfg(all(not(target_os = "macos"), not(feature = "ffmpeg")))]
struct NullDecoder;

#[cfg(all(not(target_os = "macos"), not(feature = "ffmpeg")))]
impl VideoDecoder for NullDecoder {
    fn decode(&mut self, _au: &[u8], _t_received: Instant) -> nexus_media::Result<()> {
        Ok(())
    }

    fn flush(&mut self) {}
}

/// Plays one server vibration report at the given intensity (`0.0..=1.0`); returns
/// whether a controller took it.
pub type RumbleSink = Box<dyn FnMut(&VibrationReport, f32) -> bool + Send>;

/// The physical controller as the input thread uses it: a sampler for
/// [`GamepadInputSource`] and the rumble path (`NativeGamepad::set_vibration`).
pub struct GamepadDevice {
    pub sampler: Sampler,
    pub rumble: RumbleSink,
}

/// Builds the [`GamepadDevice`] on the input thread.
pub type GamepadFactory = Box<dyn FnOnce() -> GamepadDevice + Send>;

/// The stream's view of the process's shared controller: its sampler and rumble.
pub fn shared_gamepad_factory(pad: nexus_input::native::SharedGamepad) -> GamepadFactory {
    Box::new(move || GamepadDevice {
        sampler: pad.sampler(),
        rumble: Box::new(
            move |report, intensity| match pad.set_vibration(report, intensity) {
                Ok(played) => played,
                Err(error) => {
                    tracing::warn!(target: CONTROLLER_LOG, "rumble failed: {error}");
                    false
                }
            },
        ),
    })
}

/// No physical controller: the keyboard virtual controller only, rumble ignored.
pub fn keyboard_only_device() -> GamepadDevice {
    GamepadDevice {
        sampler: Box::new(nexus_input::native::sample_stub),
        rumble: Box::new(|_, _| false),
    }
}

/// The WebRTC bridge the host wires its media sink into. The webrtc transport takes a
/// [`ConfigurableMediaSink`] so the pipeline sees the `StreamingConfig` of every offer
/// (`pipeline->configure(config)` in the C++ bridge); any other transport gets the plain
/// sink configured with the defaults.
pub enum HostTransport {
    WebRtc(Arc<WebRtcTransport>),
    Generic(Arc<dyn Transport>),
}

impl HostTransport {
    fn as_dyn(&self) -> Arc<dyn Transport> {
        match self {
            HostTransport::WebRtc(transport) => Arc::clone(transport) as Arc<dyn Transport>,
            HostTransport::Generic(transport) => Arc::clone(transport),
        }
    }

    fn install_sink(&self, mut sink: AppPipeline) {
        match self {
            HostTransport::WebRtc(transport) => {
                transport.set_configurable_media_sink(Box::new(sink));
            }
            HostTransport::Generic(transport) => {
                sink.configure(&StreamingConfig::defaults());
                transport.set_media_sink(Box::new(sink));
            }
        }
    }
}

/// Everything the Qt `StreamController` constructor received or created.
pub struct StreamHostConfig {
    pub transport: HostTransport,
    pub auth: Option<Arc<MicrosoftAuthService>>,
    pub api: Option<Arc<XCloudApiClient>>,
    /// NexusOS: the xHome (Remote Play) API client.
    pub home_api: Option<Arc<XCloudApiClient>>,
    /// The shared persisted settings (`Settings*`): read at start-up and on
    /// `ApplySettings`, written through by `SetHudEnabled` like the C++ `setHudEnabled`
    /// wrote `hud/enabled`. Same `Arc` as `Controllers::settings`.
    pub settings: Arc<RwLock<AppSettings>>,
    /// `egui::Context::request_repaint`.
    pub repaint: Repaint,
    pub decoder: DecoderFactory,
    /// `AudioOutput::new()` for the default device; a mock backend in tests.
    pub audio: AudioOutput,
    pub gamepad: GamepadFactory,
}

// ----------------------------------------------------------------------------- settings

/// `Settings` -> `StreamSettings`, as `StreamController::refreshPreferences` read them.
/// Accepts both the Qt profile spelling (`p1080`) and the UI one (`1080p`).
pub fn stream_settings(settings: &AppSettings) -> StreamSettings {
    StreamSettings {
        resolution_profile: stream_resolution_to_string(resolution_from_profile(
            &settings.resolution_profile,
        ))
        .to_owned(),
        locale: settings.locale.clone(),
        prefer_ipv6: settings.prefer_ipv6,
        preferred_region: settings.preferred_region.clone(),
        preferred_frame_rate: u32::try_from(settings.preferred_frame_rate)
            .unwrap_or(60)
            .max(1),
        hud_enabled: settings.hud_enabled,
        adaptive_network: settings.adaptive_network,
        recovery_preference: if settings.timestamp_pacing {
            settings.pacing_preference.clone()
        } else {
            "balanced".into()
        },
        bitrate_ceiling_kbps: settings.bitrate_ceiling_kbps,
        home_max_resolution: if settings.remote_play_1080p {
            "p1080".to_owned()
        } else {
            String::new()
        },
        home_bitrate_kbps: settings.remote_play_bitrate_kbps,
        home_high_profile: settings.remote_play_high_profile,
        fast_local_recovery: settings.fast_local_recovery,
        // A handheld on home Wi-Fi: keep the IPv4-first start (see the orchestrator).
        home_dual_stack_first: false,
    }
}

fn playback_preference(settings: &AppSettings) -> crate::frame_pacer::Preference {
    use crate::frame_pacer::Preference;
    if settings.timestamp_pacing {
        match settings.pacing_preference.as_str() {
            "ultra" => Preference::UltraLowLatency,
            "smooth" => Preference::Smooth,
            "adaptive" => Preference::Adaptive,
            _ => Preference::Balanced,
        }
    } else if settings.smooth_playback {
        Preference::Legacy
    } else if settings.gap_cushion {
        Preference::Cushion
    } else {
        Preference::Direct
    }
}

/// `Settings` -> the `GamepadInputSource` setters of `refreshPreferences` plus the
/// vibration scale the input thread applies to rumble.
pub fn controller_settings(settings: &AppSettings) -> ControllerSettings {
    ControllerSettings {
        deadzone: settings.deadzone as f32,
        invert_y: settings.invert_y,
        swap_ab: settings.swap_ab,
        trigger_sensitivity: settings.trigger_sensitivity as f32,
        vibration_intensity: settings.vibration_intensity.clamp(0.0, 1.0) as f32,
        ..ControllerSettings::default()
    }
}

/// NexusOS: guide / quick access / paddle handling during a stream (ROG Ally
/// Command Center, Armoury Crate, M1/M2; see `nexus_input::system_buttons`).
pub fn system_button_config(
    settings: &AppSettings,
) -> nexus_input::system_buttons::SystemButtonConfig {
    use nexus_input::system_buttons::{PaddleAction, SystemButtonConfig};
    SystemButtonConfig {
        intercept_guide: settings.guide_button != "console",
        view_menu_chord: settings.guide_chord,
        left_paddle: PaddleAction::from_id(&settings.paddle_left),
        right_paddle: PaddleAction::from_id(&settings.paddle_right),
        gyro: nexus_input::gyro::GyroConfig {
            mode: nexus_input::gyro::GyroMode::from_name(&settings.gyro_mode),
            sensitivity: settings.gyro_sensitivity.clamp(0.25, 4.0) as f32,
            invert_x: settings.gyro_invert_x,
            invert_y: settings.gyro_invert_y,
        },
        ..SystemButtonConfig::passthrough()
    }
}

fn input_trigger_side(side: TriggerSide) -> InputTriggerSide {
    match side {
        TriggerSide::Left => InputTriggerSide::Left,
        TriggerSide::Right => InputTriggerSide::Right,
    }
}

// ----------------------------------------------------------------------------- frames

/// NexusOS: the dominant colour of the live video, sampled for ambient RGB lighting.
/// Sampling is off unless the RGB mode asks for it.
#[derive(Default)]
pub struct AmbientSampler {
    pub enabled: AtomicBool,
    color: parking_lot::Mutex<Option<nexus_platform::color::Rgb>>,
    last: parking_lot::Mutex<Option<Instant>>,
}

/// How often a frame is sampled for the ambient colour.
const AMBIENT_INTERVAL: Duration = Duration::from_millis(200);

impl AmbientSampler {
    /// The latest sampled colour (`None` before the first sample or for grey scenes).
    pub fn color(&self) -> Option<nexus_platform::color::Rgb> {
        *self.color.lock()
    }

    fn sample(&self, frame: &Frame) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        {
            let mut last = self.last.lock();
            if last.is_some_and(|t| now.duration_since(t) < AMBIENT_INTERVAL) {
                return;
            }
            *last = Some(now);
        }
        #[allow(irrefutable_let_patterns)]
        if let nexus_media::NativeBuffer::Nv12Cpu {
            y,
            uv,
            y_stride,
            uv_stride,
        } = &frame.buf
        {
            let (tw, th) = (48, 27);
            let thumb = nexus_platform::color::nv12_thumbnail(
                y,
                uv,
                *y_stride,
                *uv_stride,
                frame.width as usize,
                frame.height as usize,
                tw,
                th,
            );
            *self.color.lock() = nexus_platform::color::dominant_color(&thumb, tw, th, 1);
        }
    }

    fn reset(&self) {
        *self.color.lock() = None;
        *self.last.lock() = None;
    }
}

/// What the decode thread's output callback records about frames, read by the host.
#[derive(Default)]
struct FrameMeta {
    interest: VideoInterest,
    /// `videoFrameSerial`.
    serial: AtomicU64,
    available_serial: AtomicU64,
    output_timing: crate::output_timing::OutputTiming,
    pacer_evictions: AtomicU64,
    /// `gpuVideo`: the latest frame is IOSurface-backed.
    gpu: AtomicBool,
    /// NexusOS: ambient colour sampling.
    ambient: Arc<AmbientSampler>,
    /// NexusOS: "Smooth playback" is on ([`crate::frame_pacer`]).
    smooth: crate::frame_pacer::PlaybackMode,
    timestamp_stats: Mutex<crate::timestamp_pacer::Stats>,
    /// Decoded frames omitted when the bounded pacer input was full (app lifetime).
    pacer_input_drops: AtomicU64,
    /// Times the pacer had held every frame for a while and was started over (app lifetime).
    pacer_rescues: AtomicU64,
    /// NexusOS: bumped when a stream ends, so paced frames of the old stream are dropped.
    epoch: AtomicU64,
}

struct VideoInterest(AtomicBool);
impl Default for VideoInterest {
    fn default() -> Self {
        Self(AtomicBool::new(true))
    }
}
impl VideoInterest {
    fn visible(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    fn set(&self, visible: bool) {
        self.0.store(visible, Ordering::Release);
    }
}

impl FrameMeta {
    fn published(&self, snapshot: &RwLock<StreamSnapshot>, repaint: &Repaint) {
        let serial = self.serial.fetch_add(1, Ordering::Relaxed) + 1;
        crate::presentation::monitor().video_published();
        if self.interest.visible() {
            let mut snapshot = snapshot.write();
            snapshot.video_frame_serial = serial;
            snapshot.gpu_video = self.gpu.load(Ordering::Relaxed);
            drop(snapshot);
            crate::repaint_gate::urgent(|| repaint());
        }
    }
    /// Runs on the decoder's output thread before the frame enters the mailbox.
    fn note(&self, frame: &Frame) {
        self.output_timing.record_source(
            self.epoch.load(Ordering::Relaxed),
            crate::output_timing::Stage::Decoded,
            frame.source,
        );
        self.available_serial.fetch_add(1, Ordering::Relaxed);
        let gpu = is_gpu_frame(frame);
        self.gpu.store(gpu, Ordering::Relaxed);
        self.ambient.sample(frame);
        if self.serial.load(Ordering::Relaxed) == 0 {
            tracing::info!(
                target: LOG,
                "First {} frame: {}x{}",
                if gpu { "VideoToolbox" } else { "decoded video" },
                frame.width,
                frame.height
            );
        }
    }

    fn reset(&self) {
        self.epoch.fetch_add(1, Ordering::Relaxed);
        self.serial.store(0, Ordering::Relaxed);
        self.available_serial.store(0, Ordering::Relaxed);
        self.gpu.store(false, Ordering::Relaxed);
        self.ambient.reset();
    }
}

fn is_gpu_frame(frame: &Frame) -> bool {
    #[cfg(target_os = "macos")]
    {
        matches!(frame.buf, nexus_media::NativeBuffer::CvPixelBuffer(_))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = frame;
        false
    }
}

/// Wraps the decode thread's sink so the host learns the frame type before the mailbox
/// publish (and the frame callback) run.
fn observe_frames(mut sink: FrameSink, frames: Arc<FrameMeta>) -> FrameSink {
    Box::new(move |frame| {
        frames.note(&frame);
        sink(frame);
    })
}

/// Serialize mode/epoch admission with publication through the shared sink.
fn publish_for_mode(
    sink: &Mutex<FrameSink>,
    frames: &FrameMeta,
    epoch: u64,
    mode: crate::frame_pacer::ModeToken,
    frame: Frame,
    paced: bool,
) {
    // Recheck *inside* the existing shared sink lock. An old paced callback which
    // waited behind newer direct output must not publish when it finally acquires it.
    let mut sink = sink.lock();
    if frames.smooth.token() != mode || frames.epoch.load(Ordering::Relaxed) != epoch {
        frames.pacer_evictions.fetch_add(1, Ordering::Relaxed);
        return;
    }
    if paced {
        frames
            .output_timing
            .record_source(epoch, crate::output_timing::Stage::Paced, frame.source);
    }
    sink(frame);
}

/// NexusOS "Smooth playback": with the setting on, frames go through a pacer thread that
/// keeps a one-frame cushion and releases them evenly; with it off they pass straight
/// through on the decoder's thread.
fn paced_frames(sink: FrameSink, frames: Arc<FrameMeta>) -> FrameSink {
    let sink = Arc::new(Mutex::new(sink));
    let (tx, rx) = crossbeam_channel::bounded::<(u64, crate::frame_pacer::ModeToken, Frame)>(2);
    {
        let sink = Arc::clone(&sink);
        let frames = Arc::clone(&frames);
        let spawned = std::thread::Builder::new()
            .name("nexus-pacer".into())
            .spawn(move || {
                let mut pacer = crate::frame_pacer::Pacer::default();
                let mut timestamp = crate::timestamp_pacer::TimestampPacer::default();
                let mut published_stats = Instant::now();
                let mut wake: Option<Instant> = None;
                let mut context = None;
                // Self-heal: frames keep coming in but none has gone out for a while.
                let mut last_release = Instant::now();
                let mut held_since_release = 0u32;
                loop {
                    let received = match wake {
                        Some(at) => match rx.recv_deadline(at) {
                            Ok(f) => Some(f),
                            Err(crossbeam_channel::RecvTimeoutError::Timeout) => None,
                            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                        },
                        None => match rx.recv() {
                            Ok(f) => Some(f),
                            Err(_) => break,
                        },
                    };
                    let now = Instant::now();
                    let current = (frames.epoch.load(Ordering::Relaxed), frames.smooth.token());
                    let before = pacer.dropped() + timestamp.dropped();
                    if context.is_some_and(|old| old != current || !current.1.enabled()) {
                        pacer.reset();
                        timestamp.reset();
                        context = None;
                    }
                    if let Some((epoch, mode, frame)) = received {
                        if (epoch, mode) == current && mode.enabled() {
                            if context != Some(current) {
                                pacer.reset();
                                timestamp.reset();
                                context = Some(current);
                                last_release = now;
                                held_since_release = 0;
                            }
                            held_since_release += 1;
                            if pacer_is_stuck(now, last_release, held_since_release) {
                                // An Ally log showed decoded frames arriving at 60 fps for
                                // seconds while almost none reached the screen. Start the
                                // pacer over and show this frame now rather than freeze.
                                tracing::warn!(target: LOG, held = held_since_release,
                                    "frame pacing held every frame for {} ms; starting it over",
                                    now.saturating_duration_since(last_release).as_millis());
                                pacer.reset();
                                timestamp.reset();
                                frames.pacer_rescues.fetch_add(1, Ordering::Relaxed);
                                last_release = now;
                                held_since_release = 0;
                                publish_for_mode(&sink, &frames, epoch, mode, frame, true);
                                wake = None;
                                continue;
                            }
                            if mode.preference() == crate::frame_pacer::Preference::Legacy {
                                pacer.push(now, (epoch, mode, frame));
                            } else {
                                timestamp.push(
                                    now,
                                    frame.source,
                                    mode.preference(),
                                    (epoch, mode, frame),
                                );
                            }
                        } else {
                            frames.pacer_evictions.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    let (due, next) =
                        if current.1.preference() == crate::frame_pacer::Preference::Legacy {
                            pacer.poll(now)
                        } else {
                            timestamp.poll(now)
                        };
                    frames.pacer_evictions.fetch_add(
                        pacer.dropped() + timestamp.dropped() - before,
                        Ordering::Relaxed,
                    );
                    if now.saturating_duration_since(published_stats)
                        >= Duration::from_millis(PUBLISH_INTERVAL_MS)
                    {
                        *frames.timestamp_stats.lock() = timestamp.stats();
                        published_stats = now;
                    }
                    if let Some((epoch, mode, frame)) = due {
                        last_release = now;
                        held_since_release = 0;
                        publish_for_mode(&sink, &frames, epoch, mode, frame, true);
                    }
                    wake = next;
                }
            });
        if spawned.is_err() {
            tracing::warn!(target: LOG, "frame pacer unavailable; frames are shown as they arrive");
        }
    }
    Box::new(move |frame| {
        let mode = frames.smooth.token();
        let epoch = frames.epoch.load(Ordering::Relaxed);
        if mode.enabled() {
            match tx.try_send((epoch, mode, frame)) {
                Ok(()) => {}
                Err(crossbeam_channel::TrySendError::Full(_)) => {
                    // Never block the decoder or grow another unbounded frame queue.
                    frames.pacer_input_drops.fetch_add(1, Ordering::Relaxed);
                }
                Err(crossbeam_channel::TrySendError::Disconnected((epoch, mode, frame))) => {
                    publish_for_mode(&sink, &frames, epoch, mode, frame, false);
                }
            }
        } else {
            publish_for_mode(&sink, &frames, epoch, mode, frame, false);
        }
    })
}

/// Frames have been coming in for [`PACER_STUCK_AFTER`] (at least
/// [`PACER_STUCK_FRAMES`] of them) and the pacer has released none.
const PACER_STUCK_AFTER: Duration = Duration::from_millis(400);
const PACER_STUCK_FRAMES: u32 = 12;

fn pacer_is_stuck(now: Instant, last_release: Instant, held: u32) -> bool {
    held >= PACER_STUCK_FRAMES && now.saturating_duration_since(last_release) >= PACER_STUCK_AFTER
}

/// `DecodeThread::spawn` wants a concrete `VideoDecoder`; this is the boxed one.
struct BoxedDecoder(Box<dyn VideoDecoder>);

impl VideoDecoder for BoxedDecoder {
    fn decode_traced(
        &mut self,
        au: &[u8],
        t_received: Instant,
        source: Option<nexus_media::SourceTiming>,
    ) -> nexus_media::Result<()> {
        self.0.decode_traced(au, t_received, source)
    }

    fn decode(&mut self, au: &[u8], t_received: Instant) -> nexus_media::Result<()> {
        self.0.decode(au, t_received)
    }

    fn flush(&mut self) {
        self.0.flush();
    }
}

/// `AuSink` over a shared `DecodeThread`, so the host keeps a handle (`reset` on stop)
/// while the pipeline owns the sink.
struct DecoderHandle(Arc<DecodeThread>, Arc<RwLock<bool>>);

impl AuSink for DecoderHandle {
    fn submit(&mut self, au: &[u8], _now_ms: u64) -> SubmitOutcome {
        let enabled = self.1.read();
        if !*enabled {
            return SubmitOutcome::Unavailable;
        }
        self.0.submit(au, Instant::now())
    }

    fn submit_observed(
        &mut self,
        au: &[u8],
        _now_ms: u64,
        source: nexus_proto::video_jitter::AccessUnitTiming,
    ) -> SubmitOutcome {
        let enabled = self.1.read();
        if !*enabled {
            return SubmitOutcome::Unavailable;
        }
        self.0.submit_observed(au, Instant::now(), Some(source))
    }

    fn take_feedback(&mut self) -> DecodeFeedback {
        let enabled = self.1.read();
        if !*enabled {
            return DecodeFeedback::default();
        }
        self.0.take_feedback()
    }

    fn reset(&mut self) {
        let enabled = self.1.read();
        if *enabled {
            self.0.reset();
        }
    }
}

// ----------------------------------------------------------------------------- pipeline

/// Decode-side counters published once per second from the pump thread for the HUD
/// (`decode_ms_avg` / `decode_ms_max`); the transport's `collect_stats` does not carry
/// them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PipelineReport {
    /// Bumped on every publish.
    pub generation: u64,
    pub decode: DecodeStats,
    pub video: nexus_proto::video_jitter::Stats,
    pub waiting_keyframe: bool,
}

type SharedPipelineReport = Arc<Mutex<PipelineReport>>;

/// `NativeMediaPipeline` as the transport's sink, publishing a [`PipelineReport`].
struct AppPipeline {
    pipeline: NativeMediaPipeline,
    report: SharedPipelineReport,
    last_publish_ms: Option<u64>,
    generation: u64,
}

impl AppPipeline {
    fn new(pipeline: NativeMediaPipeline, report: SharedPipelineReport) -> Self {
        Self {
            pipeline,
            report,
            last_publish_ms: None,
            generation: 0,
        }
    }

    fn publish(&mut self, now_ms: u64) {
        self.generation += 1;
        self.last_publish_ms = Some(now_ms);
        *self.report.lock() = PipelineReport {
            generation: self.generation,
            decode: self.pipeline.decode_stats(),
            video: self.pipeline.video_stats(),
            waiting_keyframe: self.pipeline.waiting_keyframe(),
        };
    }
}

impl MediaSink for AppPipeline {
    fn network_rtt(&mut self, rtt_ms: Option<f64>, now_ms: u64) {
        self.pipeline.set_network_rtt(rtt_ms, now_ms);
    }
    fn on_video_rtp(&mut self, packet: &[u8], now_ms: u64) {
        self.pipeline.push_video_rtp(packet, now_ms);
    }

    fn on_audio_rtp(&mut self, packet: &[u8], now_ms: u64) {
        self.pipeline.push_audio_rtp(packet, now_ms);
    }

    fn tick(&mut self, now_ms: u64) {
        self.pipeline.tick(now_ms);
        let due = self
            .last_publish_ms
            .is_none_or(|last| now_ms.saturating_sub(last) >= PUBLISH_INTERVAL_MS);
        if due {
            self.publish(now_ms);
        }
    }

    fn reset(&mut self) {
        self.pipeline.reset();
        self.last_publish_ms = None;
        *self.report.lock() = PipelineReport::default();
    }

    fn stats(&self) -> StreamingStatsSnapshot {
        self.pipeline.stats()
    }
}

impl ConfigurableMediaSink for AppPipeline {
    fn configure(&mut self, config: &StreamingConfig) {
        self.pipeline.configure(config);
    }
}

// ----------------------------------------------------------------------------- input thread

/// What the host forwards to the input thread (`GamepadInputSource`'s invokables plus
/// the settings and the rumble reports).
enum InputMsg {
    Key {
        name: String,
        pressed: bool,
    },
    LeftStick {
        x: f64,
        y: f64,
    },
    RightStick {
        x: f64,
        y: f64,
    },
    Trigger {
        side: InputTriggerSide,
        value: f64,
    },
    ReleaseAll,
    /// Wake the idle worker after its shared activity flag changes.
    ActivityChanged,
    Focus(bool),
    Settings(ControllerSettings),
    Guide(nexus_input::system_buttons::SystemButtonConfig),
    Vibration(VibrationReport),
    Output(Option<nexus_input::source::FrameSink>, SharedInputQueue),
    #[cfg(test)]
    Probe(Sender<InputProbe>),
}

/// Test window into the input thread's `GamepadInputSource`.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq)]
struct InputProbe {
    active: bool,
    focused: bool,
    pressed: Vec<&'static str>,
    connected: bool,
    controller_name: String,
    settings: ControllerSettings,
    vibration_intensity: f32,
}

/// `GamepadInputSource` + its 8 ms `QTimer`, on a dedicated thread. `active` follows the
/// controller's `input_active()` (polling only while `Connected`).
struct InputThread {
    tx: Option<Sender<InputMsg>>,
    active: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl InputThread {
    fn spawn(
        queue: SharedInputQueue,
        gamepad: GamepadFactory,
        settings: ControllerSettings,
        snapshot: Arc<RwLock<StreamSnapshot>>,
        repaint: Repaint,
    ) -> anyhow::Result<Self> {
        let (tx, rx) = crossbeam_channel::unbounded();
        let active = Arc::new(AtomicBool::new(false));
        let thread_active = Arc::clone(&active);
        let handle = std::thread::Builder::new()
            .name("nexus-input".to_owned())
            .spawn(move || {
                let GamepadDevice { sampler, rumble } = gamepad();
                let mut source = GamepadInputSource::new(sampler);
                source.set_input_queue(Some(queue));
                source.set_settings(settings);
                let worker = InputWorker {
                    source,
                    rumble,
                    vibration_intensity: settings.vibration_intensity,
                    snapshot,
                    repaint,
                    active: thread_active,
                };
                input_loop(worker, &rx);
            })
            .context("cannot spawn the input thread")?;
        Ok(Self {
            tx: Some(tx),
            active,
            handle: Some(handle),
        })
    }

    fn send(&self, message: InputMsg) {
        if let Some(tx) = &self.tx {
            // The thread is gone only after `stop`; nothing to forward to then.
            let _ = tx.send(message);
        }
    }

    fn set_active(&self, active: bool) {
        if self.active.swap(active, Ordering::Relaxed) != active {
            self.send(InputMsg::ActivityChanged);
        }
    }

    /// Closes the channel (the thread releases every input and exits) and joins.
    fn stop(&mut self) {
        self.tx = None;
        if let Some(handle) = self.handle.take()
            && handle.join().is_err()
        {
            tracing::error!(target: CONTROLLER_LOG, "input thread panicked");
        }
    }
}

impl Drop for InputThread {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The input thread's state.
struct InputWorker {
    source: GamepadInputSource,
    rumble: RumbleSink,
    vibration_intensity: f32,
    snapshot: Arc<RwLock<StreamSnapshot>>,
    repaint: Repaint,
    active: Arc<AtomicBool>,
}

impl InputWorker {
    fn publish_input_source(&self) {
        let (samples, button_samples) = self.source.sample_counts();
        let (physical_a_samples, filtered_a_samples, queued_a_samples) =
            self.source.a_sample_counts();
        self.snapshot.write().input_source = crate::state::InputSourceStats {
            active: self.source.active(),
            focused: self.source.input_focused(),
            connected: self.source.connected(),
            samples,
            button_samples,
            physical_a_samples,
            filtered_a_samples,
            queued_a_samples,
        };
    }

    fn handle(&mut self, message: InputMsg) {
        match message {
            InputMsg::Key { name, pressed } => self.source.set_key(&name, pressed),
            InputMsg::LeftStick { x, y } => self.source.set_left_stick(x, y),
            InputMsg::RightStick { x, y } => self.source.set_right_stick(x, y),
            InputMsg::Trigger { side, value } => self.source.set_trigger(side, value),
            InputMsg::ReleaseAll => self.source.release_all(),
            InputMsg::ActivityChanged => {
                self.source.set_active(self.active.load(Ordering::Relaxed));
                self.publish_input_source();
            }
            InputMsg::Focus(focused) => {
                self.source.set_input_focused(focused);
                self.publish_input_source();
            }
            InputMsg::Guide(config) => self.source.set_system_buttons(config),
            InputMsg::Settings(settings) => {
                self.source.set_settings(settings);
                self.vibration_intensity = settings.vibration_intensity;
            }
            InputMsg::Vibration(report) => {
                if !(self.rumble)(&report, self.vibration_intensity) {
                    tracing::trace!(target: CONTROLLER_LOG, ?report, "vibration report ignored (no rumble-capable controller)");
                }
            }
            InputMsg::Output(sink, queue) => {
                if let Some(sink) = sink {
                    self.source.set_frame_sink(Some(sink));
                } else {
                    self.source.set_input_queue(Some(queue));
                }
            }
            #[cfg(test)]
            InputMsg::Probe(reply) => {
                let _ = reply.send(InputProbe {
                    active: self.source.active(),
                    focused: self.source.input_focused(),
                    pressed: self.source.pressed_keys().collect(),
                    connected: self.source.connected(),
                    controller_name: self.source.controller_name().to_owned(),
                    settings: *self.source.settings(),
                    vibration_intensity: self.vibration_intensity,
                });
            }
        }
    }

    /// One timer tick: samples, enqueues, and mirrors `connectedChanged` into the snapshot.
    fn tick(&mut self) {
        self.source.set_active(self.active.load(Ordering::Relaxed));
        let report = self.source.tick(now_ms());
        if self.source.sample_counts().0.is_multiple_of(125) || report.connection_changed {
            self.publish_input_source();
        }
        if !report.system_events.is_empty() {
            {
                use nexus_input::system_buttons::SystemEvent;
                let mut snapshot = self.snapshot.write();
                for event in &report.system_events {
                    match event {
                        SystemEvent::Guide => snapshot.guide_requests += 1,
                        SystemEvent::MarkStutter => snapshot.stutter_mark_requests += 1,
                        SystemEvent::Screenshot => snapshot.screenshot_requests += 1,
                        SystemEvent::QuickAccess => snapshot.quick_requests += 1,
                        SystemEvent::ToggleDiagnostics => snapshot.diagnostics_requests += 1,
                    }
                }
            }
            (self.repaint)();
        }
        if report.connection_changed {
            {
                let mut snapshot = self.snapshot.write();
                snapshot.controller_connected = self.source.connected();
                snapshot.controller_name = self.source.controller_name().to_owned();
            }
            (self.repaint)();
        }
    }
}

fn input_loop(mut worker: InputWorker, rx: &Receiver<InputMsg>) {
    let period = Duration::from_millis(POLL_INTERVAL_MS);
    let mut next = Instant::now() + period;
    loop {
        // Inactive ticks are no-ops in GamepadInputSource. Sleep until a command;
        // activation wakes us immediately and starts a fresh 125 Hz schedule.
        let was_active = worker.active.load(Ordering::Relaxed);
        let message = if was_active {
            rx.recv_deadline(next)
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match message {
            Ok(message) => {
                worker.handle(message);
                if !was_active && worker.active.load(Ordering::Relaxed) {
                    next = Instant::now() + period;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                worker.tick();
                next += period;
                let now = Instant::now();
                if next < now {
                    next = now + period;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // `setActive(false)`: release everything (a neutral frame while the queue is attached).
    worker.source.set_active(false);
}

// ----------------------------------------------------------------------------- host core

/// The host state, owned by the host thread (or driven inline by tests).
struct HostCore {
    runtime: RuntimeHandle,
    controller: StreamController,
    transport: HostTransport,
    /// `m_settings`: the shared persisted settings the HUD toggle writes through to.
    settings: Arc<RwLock<AppSettings>>,
    snapshot: Arc<RwLock<StreamSnapshot>>,
    commands: Receiver<StreamCommand>,
    repaint: Repaint,
    pipeline_events: Receiver<PipelineEvent>,
    pipeline_report: SharedPipelineReport,
    decoder: Arc<DecodeThread>,
    audio: Arc<Mutex<AudioOutput>>,
    audio_counters: Arc<nexus_media::audio_out::AudioCounters>,
    frames: Arc<FrameMeta>,
    mailbox_guard: nexus_media::FrameGuard,
    mailbox_sample: std::cell::Cell<(Instant, Option<nexus_media::MailboxStats>)>,
    mailbox_logged_at: std::cell::Cell<Instant>,
    input: InputThread,
    /// NexusOS: automatic recovery of stalled or lost streams.
    watchdog: crate::stream_watchdog::Watchdog,
    /// NexusOS: a reconnect in progress: the start command and when to send it.
    restart: Option<(StreamCommand, Instant)>,
    xbox_media_enabled: Arc<RwLock<bool>>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pc: Option<crate::pc_playback::Playback>,
    pc_stopping: bool,
    pc_terminal_cleaned: bool,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pc_recovery: crate::pc_recovery::Recovery,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pc_root: Option<std::path::PathBuf>,
}

impl HostCore {
    /// The Qt `StreamController` constructor. Must run inside a tokio runtime context.
    fn build(
        config: StreamHostConfig,
        snapshot: Arc<RwLock<StreamSnapshot>>,
        commands: Receiver<StreamCommand>,
    ) -> anyhow::Result<(Self, VideoSource)> {
        let StreamHostConfig {
            transport,
            auth,
            api,
            home_api,
            settings: shared_settings,
            repaint,
            decoder,
            audio,
            gamepad,
        } = config;
        let settings = shared_settings.read().clone();
        let runtime = RuntimeHandle::try_current()
            .context("StreamHost must be built inside a tokio runtime")?;
        let transport_dyn = transport.as_dyn();
        let controller = StreamController::new(
            auth,
            api,
            Arc::clone(&transport_dyn),
            stream_settings(&settings),
        )
        .context("creating the stream controller")?;
        controller.set_home_api(home_api);

        // Frames: the mailbox lives as long as the app; the reader is the view's source.
        let frames = Arc::new(FrameMeta::default());
        let observed = Arc::clone(&frames);
        let observer: nexus_media::FrameObserver = Arc::new(move |stage, source, duration| {
            let stage = match stage {
                nexus_media::FrameStage::Published => crate::output_timing::Stage::Published,
                nexus_media::FrameStage::Consumed => crate::output_timing::Stage::Consumed,
                nexus_media::FrameStage::GpuPrepared => crate::output_timing::Stage::GpuPrepared,
            };
            observed.output_timing.record_work(
                observed.epoch.load(Ordering::Relaxed),
                stage,
                source,
                duration,
            );
        });
        let (writer, reader) = FrameMailbox::open_observed(Some(observer));
        let mailbox_guard = reader.frame_guard();
        crate::timestamp_pacer::set_gap_cushion(settings.gap_cushion);
        frames.smooth.set_preference(playback_preference(&settings));
        let on_frame: FrameCallback = {
            let frames = Arc::clone(&frames);
            let snapshot = Arc::clone(&snapshot);
            let repaint = Arc::clone(&repaint);
            Box::new(move || {
                frames.published(&snapshot, &repaint);
            })
        };
        let decode_thread = Arc::new(DecodeThread::spawn(writer, Some(on_frame), {
            let frames = Arc::clone(&frames);
            move |sink| {
                let paced = paced_frames(sink, Arc::clone(&frames));
                BoxedDecoder(decoder(observe_frames(paced, frames)))
            }
        }));

        // Audio: `nativeAudioFrame` -> `AudioOutput::push`, from the pump thread.
        let audio = Arc::new(Mutex::new(audio));
        let audio_counters = Arc::clone(audio.lock().counters());
        let xbox_media_enabled = Arc::new(RwLock::new(true));
        let audio_sink: AudioSink = {
            let audio = Arc::clone(&audio);
            let enabled = Arc::clone(&xbox_media_enabled);
            Box::new(move |pcm: &[i16], sample_rate: u32, channels: u32| {
                let admitted = enabled.read();
                if !*admitted {
                    return;
                }
                let channels = u16::try_from(channels).unwrap_or(2);
                audio.lock().push(pcm, sample_rate, channels);
            })
        };

        // The media pipeline, as the transport's sink.
        let (events_tx, pipeline_events) = crossbeam_channel::bounded(PIPELINE_EVENT_CAPACITY);
        let pipeline = NativeMediaPipeline::new(
            transport_dyn.rtcp_sender(),
            DecoderHandle(Arc::clone(&decode_thread), Arc::clone(&xbox_media_enabled)),
            audio_sink,
            events_tx,
        );
        let pipeline_report: SharedPipelineReport = Arc::default();
        transport.install_sink(AppPipeline::new(pipeline, Arc::clone(&pipeline_report)));

        // The gamepad source on its 125 Hz thread, enqueuing into the orchestrator's queue.
        let input = InputThread::spawn(
            controller.input_queue(),
            gamepad,
            controller_settings(&settings),
            Arc::clone(&snapshot),
            Arc::clone(&repaint),
        )?;
        input.send(InputMsg::Guide(system_button_config(&settings)));

        {
            let mut snapshot = snapshot.write();
            snapshot.hud_enabled = controller.hud_enabled();
            snapshot.native_video = controller.native_video();
            // `GamepadInputSource` starts focused; the view toggles it.
            snapshot.input_focused = true;
        }

        let core = Self {
            runtime,
            controller,
            transport,
            settings: shared_settings,
            snapshot,
            commands,
            repaint,
            pipeline_events,
            pipeline_report,
            decoder: decode_thread,
            mailbox_guard,
            mailbox_sample: std::cell::Cell::new((Instant::now(), None)),
            mailbox_logged_at: std::cell::Cell::new(Instant::now()),
            audio,
            audio_counters,
            frames,
            input,
            watchdog: Default::default(),
            restart: None,
            xbox_media_enabled,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            pc: None,
            pc_stopping: false,
            pc_terminal_cleaned: false,
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            pc_recovery: Default::default(),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            pc_root: None,
        };
        Ok((core, Arc::new(Mutex::new(reader))))
    }

    /// The host thread body: commands as they come, a poll every [`POLL_INTERVAL`].
    fn run(mut self, stop: &Receiver<()>) -> Self {
        let runtime = self.runtime.clone();
        let _guard = runtime.enter();
        let commands = self.commands.clone();
        loop {
            crossbeam_channel::select! {
                recv(commands) -> command => match command {
                    Ok(command) => self.handle_command(command),
                    // Every `StreamHandle` is gone: the UI has shut down.
                    Err(_) => break,
                },
                recv(stop) -> _ => break,
                default(POLL_INTERVAL) => {}
            }
            self.poll();
        }
        self
    }

    /// One `StreamCommand` (a QML invokable).
    /// NexusOS: native mouse and keyboard go only to cloud games (never Remote Play or
    /// PC streams), and only while the stream is connected.
    fn native_input_allowed(&self) -> bool {
        let s = self.snapshot.read();
        s.connected() && !s.is_home && !s.is_pc
    }

    fn handle_command(&mut self, command: StreamCommand) {
        match command {
            StreamCommand::StartCloudStream {
                title_id,
                title_name,
                hero_image,
            } => {
                if self.controller.active() || {
                    let s = self.snapshot.read();
                    s.is_pc && s.active
                } {
                    return;
                }
                *self.xbox_media_enabled.write() = true;
                self.watchdog.reset(false);
                self.frames
                    .output_timing
                    .begin_launch(self.frames.epoch.load(Ordering::Relaxed), Instant::now());
                {
                    let mut s = self.snapshot.write();
                    s.is_home = false;
                    s.is_pc = false;
                    s.pc_stats = None;
                    s.last_start = Some(StreamCommand::StartCloudStream {
                        title_id: title_id.clone(),
                        title_name: title_name.clone(),
                        hero_image: hero_image.clone(),
                    });
                }
                self.controller
                    .start_cloud_stream(&title_id, &title_name, &hero_image);
                self.capture_resolution_request();
            }
            StreamCommand::StartHomeStream {
                server_id,
                console_name,
            } => {
                if self.controller.active() || {
                    let s = self.snapshot.read();
                    s.is_pc && s.active
                } {
                    return;
                }
                *self.xbox_media_enabled.write() = true;
                self.watchdog.reset(false);
                {
                    let mut s = self.snapshot.write();
                    s.is_home = true;
                    s.is_pc = false;
                    s.pc_stats = None;
                    s.last_start = Some(StreamCommand::StartHomeStream {
                        server_id: server_id.clone(),
                        console_name: console_name.clone(),
                    });
                }
                self.controller.start_home_stream(&server_id, &console_name);
                self.capture_resolution_request();
            }
            StreamCommand::PrewarmRemotePlay => {
                if !self.controller.active() {
                    self.controller.orchestrator().prewarm_home();
                }
            }
            StreamCommand::StopStreaming => {
                self.restart = None;
                self.watchdog.reset(false);
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                if let Some(pc) = &self.pc {
                    self.input.set_active(false);
                    pc.cancel();
                    self.pc_stopping = true;
                    {
                        let mut s = self.snapshot.write();
                        s.lifecycle = StreamLifecycleState::Disconnecting;
                        s.status_text = "Closing PC stream…".into();
                    }
                    (self.repaint)();
                    return;
                }
                if self.snapshot.read().is_pc {
                    self.on_stream_ended();
                    self.input.set_active(false);
                    self.input
                        .send(InputMsg::Output(None, self.controller.input_queue()));
                    let mut s = self.snapshot.write();
                    s.active = false;
                    s.lifecycle = StreamLifecycleState::Disconnected;
                    s.last_start = None;
                    drop(s);
                    (self.repaint)();
                    return;
                }
                self.controller.stop_streaming();
            }
            StreamCommand::StartPcStream {
                host_id,
                app_id,
                title_name,
            } => {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                self.start_pc(host_id, app_id, title_name);
                #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                {
                    let _ = (host_id, app_id, title_name);
                    self.snapshot.write().error =
                        "Native PC streaming is unavailable on this platform".into();
                }
                return;
            }
            StreamCommand::SetHudEnabled(enabled) => self.set_hud_enabled(enabled),
            StreamCommand::ApplySettings(settings) => self.apply_settings(&settings),
            StreamCommand::SetKey { name, pressed } => {
                self.input.send(InputMsg::Key { name, pressed });
                return;
            }
            StreamCommand::SetLeftStick { x, y } => {
                self.input.send(InputMsg::LeftStick { x, y });
                return;
            }
            StreamCommand::SetRightStick { x, y } => {
                self.input.send(InputMsg::RightStick { x, y });
                return;
            }
            StreamCommand::SendMouse(frame) => {
                if self.native_input_allowed() {
                    self.controller
                        .input_queue()
                        .lock()
                        .enqueue_mouse_frame(frame);
                }
                return;
            }
            StreamCommand::SendKeyboard(frame) => {
                if self.native_input_allowed() {
                    self.controller
                        .input_queue()
                        .lock()
                        .enqueue_keyboard_frame(frame);
                }
                return;
            }
            StreamCommand::SetTrigger { side, value } => {
                self.input.send(InputMsg::Trigger {
                    side: input_trigger_side(side),
                    value,
                });
                return;
            }
            StreamCommand::ReleaseAll => {
                self.input.send(InputMsg::ReleaseAll);
                return;
            }
            StreamCommand::SetInputFocused(focused) => {
                self.input.send(InputMsg::Focus(focused));
                let changed = {
                    let mut snapshot = self.snapshot.write();
                    let changed = snapshot.input_focused != focused;
                    snapshot.input_focused = focused;
                    changed
                };
                if changed {
                    (self.repaint)();
                }
                return;
            }
            StreamCommand::SetVideoVisible(visible) => {
                self.frames.interest.set(visible);
                let mut snapshot = self.snapshot.write();
                let changed = snapshot.video_visible != Some(visible);
                snapshot.video_visible = Some(visible);
                if visible {
                    snapshot.video_frame_serial = self.frames.serial.load(Ordering::Relaxed);
                    snapshot.decoded_available_serial =
                        self.frames.available_serial.load(Ordering::Relaxed);
                    snapshot.gpu_video = self.frames.gpu.load(Ordering::Relaxed);
                }
                drop(snapshot);
                if changed {
                    (self.repaint)();
                }
                return;
            }
            StreamCommand::SetOutput {
                height,
                upscaled,
                upscaler_label,
                gpu_ms,
                frame_age_ms,
                present_ms,
            } => {
                self.set_output(
                    height,
                    upscaled,
                    upscaler_label,
                    gpu_ms,
                    frame_age_ms,
                    present_ms,
                );
                return;
            }
        }
        self.poll();
    }

    fn capture_resolution_request(&self) {
        let profile = nexus_proto::streaming_config::quality_tier_profile(
            self.controller.orchestrator().preferences().resolution,
        );
        self.snapshot.write().requested_size = Some((profile.width, profile.height));
        tracing::info!(target: "StreamResolution", requested_width = profile.width, requested_height = profile.height,
            "Local startup resolution request; service output may differ");
    }

    /// `setHudEnabled`: writes through to the shared persisted settings (`hud/enabled`)
    /// and the controller, so the toggle survives restarts and later `ApplySettings`.
    fn set_hud_enabled(&mut self, enabled: bool) {
        self.settings.write().hud_enabled = enabled;
        self.controller.set_hud_enabled(enabled);
    }

    /// `applySettings` / `refreshPreferences`: the orchestrator preferences/config and the
    /// input source settings (including the rumble scale). Like the C++ it never touches
    /// the HUD flag: that is owned by `setHudEnabled`, not by the settings panel.
    fn apply_settings(&mut self, settings: &AppSettings) {
        let stream = StreamSettings {
            hud_enabled: self.controller.hud_enabled(),
            ..stream_settings(settings)
        };
        self.controller.set_settings(stream);
        self.controller.apply_settings();
        self.controller
            .orchestrator()
            .remember_high_profile_refused(&settings.high_profile_refused);
        crate::timestamp_pacer::set_gap_cushion(settings.gap_cushion);
        self.frames
            .smooth
            .set_preference(playback_preference(settings));
        self.input
            .send(InputMsg::Settings(controller_settings(settings)));
        self.input
            .send(InputMsg::Guide(system_button_config(settings)));
    }

    /// `setOutput(height, scaled)` plus the renderer's upscaler label and per-frame timings.
    fn set_output(
        &self,
        height: u32,
        upscaled: bool,
        upscaler_label: &str,
        gpu_ms: f64,
        frame_age_ms: f64,
        present_ms: f64,
    ) {
        let changed = {
            let mut snapshot = self.snapshot.write();
            let changed = snapshot.output_height != height
                || snapshot.upscaled != upscaled
                || snapshot.upscaler_label != upscaler_label
                || snapshot.gpu_ms != gpu_ms
                || snapshot.frame_age_ms != frame_age_ms
                || snapshot.present_ms != present_ms;
            snapshot.output_height = height;
            snapshot.upscaled = upscaled;
            if snapshot.upscaler_label != upscaler_label {
                snapshot.upscaler_label = upscaler_label.to_owned();
            }
            snapshot.gpu_ms = gpu_ms;
            snapshot.frame_age_ms = frame_age_ms;
            snapshot.present_ms = present_ms;
            changed
        };
        if changed {
            (self.repaint)();
        }
    }

    /// Drains orchestrator and pipeline events and mirrors the controller into the
    /// snapshot. Called after every command and every [`POLL_INTERVAL`].
    fn poll(&mut self) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if self.snapshot.read().is_pc {
            self.poll_pc();
            return;
        }
        for event in self.controller.poll_events() {
            self.react(&event);
        }
        self.input.set_active(self.controller.input_active());
        if self.controller.take_stream_ended() {
            self.on_stream_ended();
        }
        for event in self.pipeline_events.try_iter() {
            Self::forward_pipeline_event(&self.controller, event);
        }
        self.supervise();
        self.keep_high_profile_refusals();
        self.sync_snapshot();
    }

    /// Saves consoles that refused a High-profile offer, so the next app start doesn't
    /// spend a failed first attempt (about 15 s on the Ally) finding out again.
    fn keep_high_profile_refusals(&mut self) {
        let known = self.settings.read().high_profile_refused.clone();
        let orchestrator = self.controller.orchestrator();
        let mut refused = orchestrator.high_profile_refused_targets();
        if known.iter().any(|id| !refused.contains(id)) {
            // Saved by an earlier run: the first attempt skips the High-profile offer.
            orchestrator.remember_high_profile_refused(&known);
            refused = orchestrator.high_profile_refused_targets();
        }
        if refused.is_empty() {
            return;
        }
        if refused.iter().all(|id| known.contains(id)) {
            return;
        }
        let mut settings = self.settings.write();
        for id in refused {
            if !settings.high_profile_refused.contains(&id) {
                tracing::info!(target: LOG, "remembering that this console refuses High-profile offers");
                settings.high_profile_refused.push(id);
            }
        }
    }

    /// NexusOS: automatic recovery ([`crate::stream_watchdog`]).
    fn supervise(&mut self) {
        use crate::stream_watchdog::Action;
        let now = Instant::now();
        if let Some((_, due)) = &self.restart {
            if now < *due || self.controller.active() {
                return;
            }
            let Some((command, _)) = self.restart.take() else {
                return;
            };
            tracing::info!(target: LOG, "reconnecting the stream");
            // A start resets the watchdog; keep the attempt count across the reconnect.
            let attempts = std::mem::take(&mut self.watchdog);
            self.handle_command(command);
            self.watchdog = attempts;
            self.watchdog.reset(true);
            self.frames
                .output_timing
                .begin_launch(self.frames.epoch.load(Ordering::Relaxed), Instant::now());
            return;
        }
        if !self.controller.active() || !self.settings.read().auto_reconnect {
            return;
        }
        let serial = self.frames.serial.load(Ordering::Relaxed);
        let remote_play = self.snapshot.read().is_home;
        let action = if remote_play {
            self.watchdog.observe_with_startup_recovery(
                now,
                self.controller.lifecycle_state(),
                serial,
                true,
            )
        } else {
            self.watchdog
                .observe(now, self.controller.lifecycle_state(), serial)
        };
        match action {
            Action::None => {}
            Action::RequestKeyframe => {
                tracing::info!(target: LOG, "video recovery requested; asking for a keyframe");
                self.controller
                    .orchestrator()
                    .signal(RuntimeSignal::VideoRecoveryNeeded);
            }
            Action::Reconnect(reason) => {
                let Some(command) = self.snapshot.read().last_start.clone() else {
                    return;
                };
                {
                    let s = self.snapshot.read();
                    tracing::warn!(target: LOG, video_serial = serial, stats_ready = s.pipeline_stats_ready,
                        packets = s.video_stats.packets, decode_errors = s.decode_stats.decode_errors,
                        decoded_available = s.decoded_available_serial,
                        "{reason}; reconnecting automatically");
                }
                self.controller.stop_streaming();
                if self.controller.take_stream_ended() {
                    self.on_stream_ended();
                }
                // Give the old session a moment to close on the server.
                self.restart = Some((command, now + Duration::from_secs(2)));
            }
        }
    }

    /// Delivers one orchestrator event the way the event bridge would (tests).
    #[cfg(test)]
    fn inject_event(&mut self, event: OrchestratorEvent) {
        self.controller.handle_event(event.clone());
        self.react(&event);
        self.poll();
    }

    /// The host's share of `wireOrchestrator`: what the controller does not handle itself.
    fn react(&self, event: &OrchestratorEvent) {
        match event {
            OrchestratorEvent::Vibration(report) => {
                self.input.send(InputMsg::Vibration(*report));
            }
            OrchestratorEvent::VideoTrackAvailable => {
                tracing::info!(target: LOG, "video track available");
            }
            OrchestratorEvent::Lifecycle(_)
            | OrchestratorEvent::WaitingForResources(_)
            | OrchestratorEvent::StatsChanged(_)
            | OrchestratorEvent::Error(_)
            | OrchestratorEvent::ServerInitiatedDisconnect
            | OrchestratorEvent::FailedMediaStopped
            | OrchestratorEvent::TouchControls(_)
            | OrchestratorEvent::TitleInfo { .. } => {}
        }
    }

    /// The pipeline's signals that went to the bridge in the C++ (`videoRecoveryNeeded`,
    /// the decoded size written into the stats) go to the orchestrator as
    /// [`RuntimeSignal`]s.
    fn forward_pipeline_event(controller: &StreamController, event: PipelineEvent) {
        match event {
            PipelineEvent::KeyframeRecoveryNeeded => {
                controller
                    .orchestrator()
                    .signal(RuntimeSignal::VideoRecoveryNeeded);
            }
            PipelineEvent::Resolution { width, height } => {
                controller
                    .orchestrator()
                    .signal(RuntimeSignal::DecodedResolution { width, height });
            }
            // The orchestrator's stats poll merges the transport's `collect_stats`, which
            // carries the pipeline's counters on the native path; the decode timings come
            // through the `PipelineReport`.
            PipelineEvent::StatsChanged(_) => {}
        }
    }

    /// The host half of `stopStreaming`, run after the controller emitted `streamEnded`
    /// (user stop or server-initiated disconnect): `m_audioOutput->stop()`,
    /// `m_frameBuffer->clear()`, `m_nativeFrame = {}`, `setOutput(0, false)`.
    fn on_stream_ended(&mut self) {
        self.audio.lock().stop();
        // Flushes the decoder and clears the mailbox so the view does not keep the last
        // picture of the ended stream.
        self.decoder.reset();
        self.frames.reset();
        let mut snapshot = self.snapshot.write();
        snapshot.video_frame_serial = 0;
        snapshot.requested_size = None;
        snapshot.decoded_size = None;
        snapshot.gpu_video = false;
        snapshot.output_height = 0;
        snapshot.upscaled = false;
        snapshot.upscaler_label.clear();
        snapshot.gpu_ms = 0.0;
        snapshot.frame_age_ms = 0.0;
        snapshot.present_ms = 0.0;
    }

    /// Mirrors the controller's properties into the snapshot; repaints on a change.
    fn sync_snapshot(&self) {
        let controller = &self.controller;
        let report = self.pipeline_report.lock().clone();
        let output_timing = self
            .frames
            .output_timing
            .snapshot(self.frames.epoch.load(Ordering::Relaxed));
        let (last, mut mailbox_stats) = self.mailbox_sample.get();
        let now = Instant::now();
        let diagnostics_due = now.saturating_duration_since(last) >= Duration::from_secs(1);
        let audio_health = diagnostics_due.then(|| crate::state::AudioHealth {
            underrun_samples: self.audio_counters.underrun_samples.load(Ordering::Relaxed),
            dropped_chunks: self.audio_counters.dropped_chunks.load(Ordering::Relaxed),
        });
        if diagnostics_due {
            let stats = self.mailbox_guard.stats();
            mailbox_stats = Some(stats);
            self.snapshot.write().input_path = Some(controller.orchestrator().input_path_stats());
            self.mailbox_sample.set((now, mailbox_stats));
            if self.controller.active()
                && now.saturating_duration_since(self.mailbox_logged_at.get())
                    >= Duration::from_secs(5)
            {
                self.mailbox_logged_at.set(now);
                tracing::info!(target: "VideoMailbox", published = stats.published, consumed = stats.consumed,
                    overwritten = stats.overwritten, cleared_unread = stats.cleared_unread,
                    stale_rejected = stats.stale_rejected, stale_render_skipped = stats.stale_render_skipped,
                    "Mailbox counters (app lifetime)");
            }
        }
        let changed = {
            let mut snapshot = self.snapshot.write();
            let before = snapshot.clone();
            if let Some(audio) = audio_health {
                snapshot.audio_health = Some(audio);
            }
            snapshot.lifecycle = controller.lifecycle_state();
            snapshot.status_text = controller.status_text();
            snapshot.title_id = controller.title_id();
            snapshot.title_name = controller.title_name();
            snapshot.hero_image = controller.hero_image();
            snapshot.error = controller.error();
            snapshot.active = controller.active() || self.restart.is_some();
            snapshot.reconnecting = self.restart.is_some();
            if self.restart.is_some() {
                snapshot.lifecycle = StreamLifecycleState::ConnectingWebRTC;
                snapshot.status_text = "Reconnecting…".to_owned();
                snapshot.error.clear();
            }
            snapshot.hud_enabled = controller.hud_enabled();
            snapshot.stats = controller.stats();
            snapshot.startup_history = controller.orchestrator().startup_history();
            snapshot.startup_preparation = controller.startup_preparation();
            snapshot.native_video = controller.native_video();
            snapshot.pipeline_stats_ready = report.generation > 0;
            snapshot.decode_stats = report.decode;
            snapshot.decoded_size = self.decoder.decoded_resolution();
            snapshot.video_stats = report.video;
            if self.frames.interest.visible() || diagnostics_due {
                snapshot.video_frame_serial = self.frames.serial.load(Ordering::Relaxed);
                snapshot.decoded_available_serial =
                    self.frames.available_serial.load(Ordering::Relaxed);
            }
            snapshot.pacer_input_drops = self.frames.pacer_input_drops.load(Ordering::Relaxed);
            snapshot.pacer_evictions = self.frames.pacer_evictions.load(Ordering::Relaxed);
            snapshot.timestamp_pacing_stats = *self.frames.timestamp_stats.lock();
            snapshot.output_timing = output_timing;
            let presentation = crate::presentation::monitor().snapshot();
            snapshot.presentation = presentation.configured.map(|_| presentation);
            snapshot.mailbox_stats = mailbox_stats;
            snapshot.decode_ms_avg = report.decode.decode.avg_ms;
            snapshot.decode_ms_max = report.decode.decode.max_ms;
            snapshot.jitter_ms_avg = report.decode.jitter.avg_ms;
            snapshot.jitter_ms_max = report.decode.jitter.max_ms;
            *snapshot != before
        };
        if changed {
            (self.repaint)();
        }
    }

    /// App exit: stop the stream, the input thread, the decoder and the audio device,
    /// then release the transport and stop its worker.
    fn teardown(mut self) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some(mut pc) = self.pc.take() {
            self.input.set_active(false);
            pc.cancel();
            pc.join();
            self.on_stream_ended();
        }
        self.controller.stop_streaming();
        if self.controller.take_stream_ended() {
            self.on_stream_ended();
        }
        self.sync_snapshot();
        self.input.stop();
        let Self {
            controller,
            decoder,
            audio,
            transport,
            ..
        } = self;
        drop(controller);
        drop(decoder);
        audio.lock().stop();
        drop(audio);
        drop(transport);
    }
}

// ----------------------------------------------------------------------------- host

/// The stream host as `services.rs` / `app.rs` own it: the UI side of the contract plus
/// the thread that runs the controller.
pub struct StreamHost {
    handle: StreamHandle,
    video: VideoSource,
    ambient: Arc<AmbientSampler>,
    stop: Sender<()>,
    thread: Option<JoinHandle<HostCore>>,
}

impl std::fmt::Debug for StreamHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamHost")
            .field("running", &self.thread.is_some())
            .finish_non_exhaustive()
    }
}

impl StreamHost {
    /// Builds the object graph (inside `runtime`) and starts the host thread.
    pub fn spawn(config: StreamHostConfig, runtime: &RuntimeHandle) -> anyhow::Result<Self> {
        let (handle, snapshot, commands) = Handle::new(StreamSnapshot::default());
        let (core, video) = {
            let _guard = runtime.enter();
            HostCore::build(config, snapshot, commands)?
        };
        let ambient = Arc::clone(&core.frames.ambient);
        let (stop, stop_rx) = crossbeam_channel::bounded(1);
        let thread = std::thread::Builder::new()
            .name("nexus-stream-host".to_owned())
            .spawn(move || core.run(&stop_rx))
            .context("cannot spawn the stream host thread")?;
        Ok(Self {
            handle,
            video,
            ambient,
            stop,
            thread: Some(thread),
        })
    }

    /// The UI side: snapshot reads and the command inbox.
    pub fn handle(&self) -> StreamHandle {
        self.handle.clone()
    }

    /// NexusOS: the live-video colour sampler for ambient RGB.
    pub fn ambient(&self) -> Arc<AmbientSampler> {
        Arc::clone(&self.ambient)
    }

    /// Where the stream view takes decoded frames from.
    pub fn video(&self) -> VideoSource {
        Arc::clone(&self.video)
    }

    /// App exit: stops the stream and joins the host thread, then tears the stack down
    /// in order (controller, decoder, audio, transport).
    pub fn shutdown(mut self) {
        let _ = self.stop.try_send(());
        if let Some(thread) = self.thread.take() {
            match thread.join() {
                Ok(core) => core.teardown(),
                Err(_) => tracing::error!(target: LOG, "stream host thread panicked"),
            }
        }
    }
}

impl Drop for StreamHost {
    fn drop(&mut self) {
        // Without `shutdown` the thread still exits; the stack is dropped with the core.
        let _ = self.stop.try_send(());
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl HostCore {
    fn start_pc(&mut self, host_id: String, app_id: u32, title_name: String) {
        if !self.settings.read().pc_streaming_enabled
            || self.controller.active()
            || self.snapshot.read().active
        {
            return;
        }
        let Some(root) = crate::settings::data_dir().map(|path| path.join("pc-streaming")) else {
            self.snapshot.write().error = "Cannot locate private PC settings".into();
            return;
        };
        self.start_pc_at(root, host_id, app_id, title_name);
    }

    fn start_pc_at(
        &mut self,
        root: std::path::PathBuf,
        host_id: String,
        app_id: u32,
        title_name: String,
    ) {
        if !self.settings.read().pc_streaming_enabled
            || self.controller.active()
            || self.snapshot.read().active
        {
            return;
        }
        self.pc_recovery = Default::default();
        self.pc_root = Some(root.clone());
        self.start_pc_attempt(root, host_id, app_id, title_name);
    }

    fn start_pc_attempt(
        &mut self,
        root: std::path::PathBuf,
        host_id: String,
        app_id: u32,
        title_name: String,
    ) {
        self.restart = None;
        self.watchdog.reset(false);
        self.input.set_active(false);
        *self.xbox_media_enabled.write() = false;
        self.on_stream_ended();
        if let Some(mut old) = self.pc.take() {
            old.cancel();
            old.join();
        }
        self.pc_stopping = false;
        self.pc_terminal_cleaned = false;
        self.frames
            .output_timing
            .begin_launch(self.frames.epoch.load(Ordering::Relaxed), Instant::now());
        let result = crate::pc_playback::Playback::spawn(
            root,
            host_id.clone(),
            app_id,
            Arc::clone(&self.decoder),
            Arc::clone(&self.audio),
        );
        {
            let mut s = self.snapshot.write();
            s.is_pc = true;
            s.reconnecting = false;
            s.is_home = false;
            s.active = true;
            s.lifecycle = StreamLifecycleState::StartingSession;
            s.status_text = "Connecting to paired PC…".into();
            s.error.clear();
            s.title_id = format!("pc:{host_id}:{app_id}");
            s.title_name = title_name.clone();
            s.hero_image.clear();
            s.pipeline_stats_ready = false;
            s.pc_stats = Some(Default::default());
            s.native_video = true;
            s.audio_health = None;
            s.mailbox_stats = None;
            s.stats = Default::default();
            s.decode_stats = Default::default();
            s.video_stats = Default::default();
            s.input_path = None;
            s.startup_history = Default::default();
            s.startup_preparation = None;
            s.last_start = Some(StreamCommand::StartPcStream {
                host_id,
                app_id,
                title_name,
            });
        }
        match result {
            Ok(pc) => {
                let controller = pc.session.controller.clone();
                self.input.send(InputMsg::Output(
                    Some(Box::new(move |frame| {
                        let state = nexus_input::pc::convert(frame);
                        controller.send(state.buttons, state.triggers, state.sticks);
                    })),
                    self.controller.input_queue(),
                ));
                self.pc = Some(pc);
            }
            Err(message) => {
                let mut s = self.snapshot.write();
                s.error = message.into();
                s.status_text = "PC connection failed".into();
                s.lifecycle = StreamLifecycleState::Failed;
            }
        }
        (self.repaint)();
    }

    fn poll_pc(&mut self) {
        use nexus_pcstream::native::Event;
        if let Some((_, due)) = &self.restart {
            let settings = self.settings.read();
            let enabled = settings.auto_reconnect && settings.pc_streaming_enabled;
            drop(settings);
            if !enabled || self.pc_stopping {
                self.restart = None;
                let mut s = self.snapshot.write();
                s.reconnecting = false;
                s.status_text = "PC reconnection cancelled".into();
                (self.repaint)();
            } else if Instant::now() >= *due {
                if let (
                    Some((
                        StreamCommand::StartPcStream {
                            host_id,
                            app_id,
                            title_name,
                        },
                        _,
                    )),
                    Some(root),
                ) = (self.restart.take(), self.pc_root.clone())
                {
                    // The old native session completed and joined before this was scheduled.
                    // A fresh authenticated launch/resume creates new per-attempt keys.
                    self.start_pc_attempt(root, host_id, app_id, title_name);
                }
                return;
            } else {
                return;
            }
        }
        let Some(pc) = &mut self.pc else {
            return;
        };
        let feedback = pc.feedback(Instant::now());
        let mut changed = false;
        {
            let mut s = self.snapshot.write();
            for event in pc.events() {
                let ui_event = matches!(
                    event,
                    Event::Connected
                        | Event::StageStarting(_)
                        | Event::StageFailed { .. }
                        | Event::Failed
                        | Event::Terminated(_)
                );
                match event {
                    Event::Connected
                        if !self.pc_stopping && s.lifecycle != StreamLifecycleState::Failed =>
                    {
                        if s.lifecycle != StreamLifecycleState::Connected {
                            s.status_text = "PC transport connected; preparing input…".into();
                        }
                    }
                    Event::StageStarting(stage)
                        if !self.pc_stopping && s.lifecycle != StreamLifecycleState::Failed =>
                    {
                        if s.lifecycle != StreamLifecycleState::Connected {
                            s.status_text = format!("Connecting to PC · stage {stage}");
                        }
                    }
                    Event::StageFailed { stage, code }
                        if !self.pc_stopping && s.lifecycle != StreamLifecycleState::Failed =>
                    {
                        s.error = format!("PC connection failed at stage {stage} (code {code})");
                        s.lifecycle = StreamLifecycleState::Failed;
                        s.status_text = "PC connection failed".into();
                        self.input.set_active(false);
                    }
                    Event::Failed
                        if !self.pc_stopping && s.lifecycle != StreamLifecycleState::Failed =>
                    {
                        s.error = pc
                            .error
                            .try_recv()
                            .unwrap_or_else(|_| "Native PC connection could not start".into());
                        s.lifecycle = StreamLifecycleState::Failed;
                        s.status_text = "PC connection failed".into();
                        self.input.set_active(false);
                    }
                    Event::Terminated(code)
                        if !self.pc_stopping && s.lifecycle != StreamLifecycleState::Failed =>
                    {
                        s.error = format!(
                            "PC stream disconnected (code {code}). Close this stream and select the app to reconnect."
                        );
                        s.lifecycle = StreamLifecycleState::Failed;
                        s.status_text = "PC disconnected".into();
                        self.input.set_active(false);
                    }
                    Event::Rumble {
                        controller: 0,
                        low,
                        high,
                    } if !self.pc_stopping => {
                        // Duration is deliberately short; repeated host messages refresh it.
                        self.input.send(InputMsg::Vibration(VibrationReport {
                            left_motor_percent: low as f32 / 65535.0,
                            right_motor_percent: high as f32 / 65535.0,
                            duration_ms: 100,
                            ..Default::default()
                        }));
                    }
                    _ => {}
                }
                changed |= ui_event;
            }
            if !self.pc_stopping
                && pc.session.controller.ready()
                && !matches!(
                    s.lifecycle,
                    StreamLifecycleState::Connected | StreamLifecycleState::Failed
                )
            {
                s.lifecycle = StreamLifecycleState::Connected;
                s.status_text = "PC connected".into();
                self.input.set_active(true);
                changed = true;
            }
            if s.lifecycle == StreamLifecycleState::Connected
                && !self.pc_stopping
                && pc.session.controller.ready()
                && !pc.finished()
            {
                self.pc_recovery
                    .observe(Instant::now(), self.frames.serial.load(Ordering::Relaxed));
            }
            s.decode_stats.frames_decoded = s
                .decode_stats
                .frames_decoded
                .saturating_add(feedback.frames);
            s.decode_stats.decode_errors =
                s.decode_stats.decode_errors.saturating_add(feedback.errors);
            if feedback.decode.samples > 0 {
                s.decode_stats.decode = feedback.decode;
                s.decode_ms_avg = feedback.decode.avg_ms;
                s.decode_ms_max = feedback.decode.max_ms;
            }
            if feedback.queue_wait.samples > 0 {
                s.decode_stats.queue_wait = feedback.queue_wait;
            }
            if feedback.decode_call.samples > 0 {
                s.decode_stats.decode_call = feedback.decode_call;
            }
            let diagnostics_due = Instant::now()
                .saturating_duration_since(self.mailbox_sample.get().0)
                >= Duration::from_secs(1);
            if self.frames.interest.visible() || diagnostics_due {
                let serial = self.frames.serial.load(Ordering::Relaxed);
                changed |= s.video_frame_serial != serial;
                s.video_frame_serial = serial;
                s.decoded_available_serial = self.frames.available_serial.load(Ordering::Relaxed);
            }
            s.decoded_size = self.decoder.decoded_resolution();
            s.pc_stats = Some(pc.stats());
            s.output_timing = self
                .frames
                .output_timing
                .snapshot(self.frames.epoch.load(Ordering::Relaxed));
            s.timestamp_pacing_stats = *self.frames.timestamp_stats.lock();
            s.gpu_video = self.frames.gpu.load(Ordering::Relaxed);
            s.hud_enabled = self.controller.hud_enabled();
            let now = Instant::now();
            if now.saturating_duration_since(self.mailbox_sample.get().0) >= Duration::from_secs(1)
            {
                s.mailbox_stats = Some(self.mailbox_guard.stats());
                s.audio_health = Some(crate::state::AudioHealth {
                    underrun_samples: self.audio_counters.underrun_samples.load(Ordering::Relaxed),
                    dropped_chunks: self.audio_counters.dropped_chunks.load(Ordering::Relaxed),
                });
                self.mailbox_sample.set((now, s.mailbox_stats));
            }
        }
        if pc.finished() {
            self.input.set_active(false);
            pc.join();
            if !self.pc_stopping {
                let mut s = self.snapshot.write();
                if s.lifecycle != StreamLifecycleState::Failed {
                    s.lifecycle = StreamLifecycleState::Failed;
                    match pc.error.try_recv() {
                        Ok(error) => {
                            s.status_text = "PC connection failed".into();
                            s.error = error;
                        }
                        Err(_) => {
                            s.status_text = "PC disconnected".into();
                            s.error = "PC session ended. Close this stream and select the app to reconnect.".into();
                        }
                    }
                    changed = true;
                }
            }
            if !self.pc_terminal_cleaned {
                self.audio.lock().stop();
                self.decoder.reset();
                self.frames.reset();
                self.pc_terminal_cleaned = true;
            }
            if !self.pc_stopping {
                let settings = self.settings.read();
                let enabled = settings.auto_reconnect && settings.pc_streaming_enabled;
                drop(settings);
                if let Some(due) = self.pc_recovery.interrupted(Instant::now(), enabled) {
                    let mut s = self.snapshot.write();
                    if let Some(command) = s.last_start.clone() {
                        self.restart = Some((command, due));
                        s.reconnecting = true;
                        s.status_text = format!(
                            "PC interrupted; retry {}/3 scheduled…",
                            self.pc_recovery.attempt()
                        );
                        s.error.clear();
                        changed = true;
                    }
                }
            }
            if self.pc_stopping {
                self.pc = None;
                self.pc_stopping = false;
                self.on_stream_ended();
                self.input
                    .send(InputMsg::Output(None, self.controller.input_queue()));
                let mut s = self.snapshot.write();
                s.active = false;
                s.lifecycle = StreamLifecycleState::Disconnected;
                s.status_text = "PC stream closed; the host app was left running".into();
                s.reconnecting = false;
                s.last_start = None;
                changed = true;
            }
        }
        if changed {
            (self.repaint)();
        }
    }
}

#[cfg(test)]
mod tests {
    //! Port of qt/tests/tst_streamcontroller.cpp at the host level. `inputWaitsForHandshake`
    //! and the orchestrator-only half of `decodedResolutionOverridesServerMetadata` live in
    //! `nexus_stream::orchestrator`; here the same scenario runs through the host's
    //! `RuntimeSignal` forwarding and the snapshot. `pollingFollowsStreamLifecycle` is
    //! `lifecycle_events_reach_the_snapshot` + `input_commands_reach_the_gamepad_source`.
    //! `framesSurviveEngineOwnershipAndTeardown` / `bufferCanBeClearedAfterTransfer` become
    //! `stop_streaming_clears_the_mailbox_and_deactivates` (the mailbox replaces the
    //! `VideoFrameBuffer`).

    #[test]
    fn the_pacer_counts_as_stuck_only_after_a_run_of_held_frames() {
        let t = Instant::now();
        assert!(!pacer_is_stuck(t + Duration::from_millis(500), t, 3));
        assert!(!pacer_is_stuck(t + Duration::from_millis(200), t, 30));
        assert!(pacer_is_stuck(t + Duration::from_millis(400), t, 12));
    }

    use std::sync::atomic::AtomicUsize;

    use nexus_input::source::NativeGamepadSample;
    use nexus_media::{AudioBackend, ColorInfo, NativeBuffer, OutputStream, PcmFormat, PcmSource};
    use nexus_proto::input::gamepad::RawGamepadState;
    use nexus_proto::input::models::GamepadButtons;
    use nexus_proto::input::packet::HEADER_SIZE;
    use nexus_proto::preferences::StreamKind;
    use nexus_proto::streaming_types::{DataChannelKind, StreamLifecycleState};
    use nexus_webrtc::TransportEvent;
    use nexus_webrtc::fake::FakeTransport;

    use super::*;

    /// Records every stream the "device" opened.
    #[derive(Clone, Default)]
    struct MockBackend {
        opened: Arc<Mutex<Vec<PcmFormat>>>,
    }

    struct MockStream(PcmFormat);

    impl OutputStream for MockStream {
        fn format(&self) -> PcmFormat {
            self.0
        }
    }

    impl AudioBackend for MockBackend {
        fn open(
            &mut self,
            wanted: PcmFormat,
            source: PcmSource,
        ) -> nexus_media::Result<Box<dyn OutputStream>> {
            drop(source);
            self.opened.lock().push(wanted);
            Ok(Box::new(MockStream(wanted)))
        }
    }

    /// Turns a two-byte access unit `[w/16, h/16]` into an NV12 frame of that size.
    struct FakeDecoder {
        sink: FrameSink,
        flushes: Arc<AtomicUsize>,
    }

    impl VideoDecoder for FakeDecoder {
        fn decode(&mut self, au: &[u8], t_received: Instant) -> nexus_media::Result<()> {
            let width = u32::from(au[0]) * 16;
            let height = u32::from(au[1]) * 16;
            let now = Instant::now();
            (self.sink)(Frame {
                source: None,
                buf: NativeBuffer::Nv12Cpu {
                    y: vec![0; (width * height) as usize],
                    uv: vec![0; (width * height / 2) as usize],
                    y_stride: width as usize,
                    uv_stride: width as usize,
                },
                width,
                height,
                color: ColorInfo::default(),
                t_received,
                t_submitted: now,
                t_decoded: now,
            });
            Ok(())
        }

        fn flush(&mut self) {
            self.flushes.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn queued_old_mode_cannot_overwrite_newer_unpaced_or_reenabled_output() {
        let frames = Arc::new(FrameMeta::default());
        frames.smooth.set_enabled(true);
        let old = frames.smooth.token();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::clone(&seen);
        let sink: Arc<Mutex<FrameSink>> = Arc::new(Mutex::new(Box::new(move |f: Frame| {
            observed.lock().push(f.width)
        })));
        let send = |token, paced, id| {
            let target = Arc::clone(&sink);
            let meta = Arc::clone(&frames);
            let mut decoder = FakeDecoder {
                sink: Box::new(move |f| publish_for_mode(&target, &meta, 0, token, f, paced)),
                flushes: Arc::new(AtomicUsize::new(0)),
            };
            decoder.decode(&[id, 1], Instant::now()).unwrap();
        };
        frames.smooth.set_enabled(false);
        send(frames.smooth.token(), false, 2);
        send(old, true, 1);
        assert_eq!(
            *seen.lock(),
            vec![32],
            "old paced output must not replace newer direct output"
        );
        frames.smooth.set_enabled(true);
        send(old, true, 1);
        send(frames.smooth.token(), true, 3);
        assert_eq!(
            *seen.lock(),
            vec![32, 48],
            "off/on must not revive an earlier revision"
        );
        assert_eq!(frames.pacer_evictions.load(Ordering::Relaxed), 2);
        let stats = frames
            .output_timing
            .snapshot_at(0, Instant::now() + Duration::from_secs(1));
        assert_eq!(
            stats.paced.unmapped_outputs, 1,
            "only the current paced picture is observed"
        );
    }

    #[test]
    fn queued_output_from_a_previous_stream_epoch_is_not_published_or_observed_as_paced() {
        let frames = FrameMeta::default();
        frames.smooth.set_enabled(true);
        let mode = frames.smooth.token();
        let seen = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&seen);
        let sink: Arc<Mutex<FrameSink>> = Arc::new(Mutex::new(Box::new(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
        })));
        // Capture real fake-decoder output without a timing-dependent worker race.
        let (tx, rx) = crossbeam_channel::bounded(1);
        let mut decoder = FakeDecoder {
            sink: Box::new(move |frame| tx.send(frame).unwrap()),
            flushes: Arc::new(AtomicUsize::new(0)),
        };
        decoder.decode(&[1, 1], Instant::now()).unwrap();
        let frame = rx.recv().unwrap();
        frames.reset();
        publish_for_mode(&sink, &frames, 0, mode, frame, true);
        assert_eq!(seen.load(Ordering::Relaxed), 0);
        assert_eq!(frames.pacer_evictions.load(Ordering::Relaxed), 1);
        let stats = frames
            .output_timing
            .snapshot_at(1, Instant::now() + Duration::from_secs(1));
        assert_eq!(stats.paced.intervals, 0);
    }

    #[test]
    fn unpaced_output_observations_remain_separate_from_the_optional_pacer() {
        let frames = Arc::new(FrameMeta::default());
        let published = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&published);
        let mut decoder = FakeDecoder {
            sink: observe_frames(
                paced_frames(
                    Box::new(move |_| {
                        count.fetch_add(1, Ordering::Relaxed);
                    }),
                    Arc::clone(&frames),
                ),
                Arc::clone(&frames),
            ),
            flushes: Arc::new(AtomicUsize::new(0)),
        };
        for _ in 0..3 {
            decoder.decode(&[1, 1], Instant::now()).unwrap();
        }
        assert_eq!(frames.available_serial.load(Ordering::Relaxed), 3);
        assert_eq!(published.load(Ordering::Relaxed), 3);
        // The callback adapter must not invent optional-pacer releases or publish
        // observations: the real mailbox's on_frame callback owns publication.
        let stats = frames
            .output_timing
            .snapshot_at(0, Instant::now() + Duration::from_secs(1));
        assert_eq!(stats.decoded.intervals, 2);
        assert!(stats.decoded.fps.unwrap() > 0.0);
        assert_eq!(stats.paced.fps, Some(0.0));
        assert_eq!(stats.published.fps, Some(0.0));
        assert_eq!(stats.paced.intervals, 0);
        assert_eq!(stats.published.intervals, 0);
        assert_eq!(frames.pacer_evictions.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn stalled_pacer_output_keeps_decoder_input_bounded_and_nonblocking() {
        let frames = Arc::new(FrameMeta::default());
        frames.smooth.set_enabled(true);
        let (entered, ready) = crossbeam_channel::bounded(1);
        let (release, resume) = crossbeam_channel::bounded(1);
        let mut first = true;
        let sink: FrameSink = Box::new(move |_| {
            if first {
                first = false;
                entered.send(()).unwrap();
                resume.recv_timeout(Duration::from_secs(5)).unwrap();
            }
        });
        let mut decoder = FakeDecoder {
            sink: paced_frames(sink, Arc::clone(&frames)),
            flushes: Arc::new(AtomicUsize::new(0)),
        };
        decoder.decode(&[1, 1], Instant::now()).unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        // The output thread is deliberately held. Only two decoded frames may wait
        // ahead of it; the rest are omitted without blocking this decoder caller.
        for _ in 0..32 {
            decoder.decode(&[1, 1], Instant::now()).unwrap();
        }
        let dropped = frames.pacer_input_drops.load(Ordering::Relaxed);
        release.send(()).unwrap();
        assert_eq!(dropped, 30);
    }

    /// The scripted physical controller plus every rumble it received.
    #[derive(Default)]
    struct Script {
        sample: NativeGamepadSample,
        samples: usize,
        rumbles: Vec<(VibrationReport, f32)>,
    }

    fn scripted_device(script: &Arc<Mutex<Script>>) -> GamepadFactory {
        let sampler_script = Arc::clone(script);
        let rumble_script = Arc::clone(script);
        Box::new(move || GamepadDevice {
            sampler: Box::new(move || {
                let mut script = sampler_script.lock();
                script.samples += 1;
                script.sample.clone()
            }),
            rumble: Box::new(move |report, intensity| {
                rumble_script.lock().rumbles.push((*report, intensity));
                true
            }),
        })
    }

    struct Harness {
        core: HostCore,
        handle: StreamHandle,
        video: VideoSource,
        /// The shared `AppSettings` the host writes the HUD flag through to.
        settings: Arc<RwLock<AppSettings>>,
        fake: Arc<FakeTransport>,
        script: Arc<Mutex<Script>>,
        flushes: Arc<AtomicUsize>,
        repaints: Arc<AtomicUsize>,
        audio_opened: Arc<Mutex<Vec<PcmFormat>>>,
        // Dropped last: the controller's tasks live on it.
        _runtime: tokio::runtime::Runtime,
    }

    fn harness() -> Harness {
        harness_with(AppSettings::default())
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn pc_start_requires_opt_in_and_local_start_failure_can_always_be_closed() {
        let command = StreamCommand::StartPcStream {
            host_id: "invalid".into(),
            app_id: 1,
            title_name: "Fixture".into(),
        };
        let mut h = harness();
        h.core.handle_command(command.clone());
        assert!(!h.handle.read().active);
        assert!(!h.handle.read().is_pc);
        h.settings.write().pc_streaming_enabled = true;
        h.core.handle_command(command);
        assert!(h.handle.read().active);
        assert!(h.handle.read().is_pc);
        assert!(!h.handle.read().pipeline_stats_ready);
        assert!(!h.handle.read().error.is_empty());
        assert!(!h.probe().active);
        h.core.handle_command(StreamCommand::StopStreaming);
        assert!(!h.handle.read().active);
        assert_eq!(
            h.handle.read().lifecycle,
            StreamLifecycleState::Disconnected
        );
        assert!(h.handle.read().last_start.is_none());
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn asynchronous_pc_preparation_failure_stops_input_and_can_return_to_xbox() {
        let root = tempfile::tempdir().unwrap();
        let mut h = harness_with(AppSettings {
            pc_streaming_enabled: true,
            ..Default::default()
        });
        h.core
            .start_pc_at(root.path().join("pc"), "a".repeat(32), 1, "Fixture".into());
        assert!(wait_for(|| h.core.pc.as_ref().unwrap().finished()));
        // Simulate notification loss/full-queue handling: completion and the safe
        // preparation error must be sufficient without any UI lifecycle events.
        h.core.pc.as_ref().unwrap().events().for_each(drop);
        h.core.snapshot.write().lifecycle = StreamLifecycleState::Connected;
        h.core.input.set_active(true);
        assert!(wait_for(|| {
            h.core.poll();
            h.handle.read().lifecycle == StreamLifecycleState::Failed
        }));
        assert!(h.handle.read().error.contains("Saved PC no longer exists"));
        assert_eq!(h.handle.read().status_text, "PC connection failed");
        assert!(
            h.core.restart.is_none(),
            "preparation errors must not retry"
        );
        assert!(!h.probe().active);
        h.core.handle_command(StreamCommand::StopStreaming);
        assert!(wait_for(|| {
            h.core.poll();
            !h.handle.read().active
        }));
        assert!(h.core.pc.is_none());
        h.start();
        assert!(!h.handle.read().is_pc);
        assert!(*h.core.xbox_media_enabled.read());
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn pc_retry_dispatch_keeps_budget_and_stop_cancels_pending_restart() {
        let root = tempfile::tempdir().unwrap();
        let mut h = harness_with(AppSettings {
            pc_streaming_enabled: true,
            auto_reconnect: true,
            ..Default::default()
        });
        h.core
            .start_pc_at(root.path().join("pc"), "a".repeat(32), 1, "Fixture".into());
        assert!(wait_for(|| h.core.pc.as_ref().unwrap().finished()));
        h.core.poll();
        // Model a connection that was observed before transport completion; no live host.
        h.core.pc_recovery.observe(Instant::now(), 60);
        h.core.poll();
        assert!(h.core.restart.is_some());
        assert!(h.handle.read().reconnecting);
        h.core.restart.as_mut().unwrap().1 = Instant::now();
        h.core.poll();
        assert_eq!(h.core.pc_recovery.attempt(), 1);
        assert!(!h.handle.read().reconnecting);
        assert!(wait_for(|| h.core.pc.as_ref().unwrap().finished()));
        h.core.poll();
        assert!(
            h.core.restart.is_none(),
            "retry preparation failure must stop"
        );
        h.core.pc_recovery.observe(Instant::now(), 60);
        h.core.poll();
        assert!(h.core.restart.is_some());
        h.core.handle_command(StreamCommand::StopStreaming);
        h.core.poll();
        assert!(h.core.restart.is_none());
        assert!(!h.handle.read().active);
        h.start();
        assert!(!h.handle.read().is_pc);
    }

    #[test]
    fn disabled_xbox_decoder_endpoint_cannot_submit_reset_or_steal_pc_feedback() {
        let h = harness();
        *h.core.xbox_media_enabled.write() = false;
        let mut xbox = DecoderHandle(
            Arc::clone(&h.core.decoder),
            Arc::clone(&h.core.xbox_media_enabled),
        );
        assert_eq!(xbox.submit(&[1, 1], 0), SubmitOutcome::Unavailable);
        assert_eq!(h.core.decoder.queue_len(), 0);
        assert_eq!(
            h.core.decoder.submit(&[1, 1], Instant::now()),
            SubmitOutcome::Accepted
        );
        assert!(wait_for(|| h.core.decoder.decoded_resolution().is_some()));
        xbox.reset();
        assert_eq!(xbox.take_feedback(), DecodeFeedback::default());
        let feedback = h.core.decoder.take_feedback();
        assert_eq!(feedback.frames, 1);
    }

    #[test]
    fn hidden_video_keeps_progress_without_frame_repaints_and_resume_needs_no_new_frame() {
        let mut h = harness();
        h.core.handle_command(StreamCommand::SetVideoVisible(false));
        let before = h.repaints.load(Ordering::Relaxed);
        for _ in 0..120 {
            h.core
                .frames
                .available_serial
                .fetch_add(1, Ordering::Relaxed);
            h.core.frames.published(&h.core.snapshot, &h.core.repaint);
        }
        assert_eq!(h.core.frames.serial.load(Ordering::Relaxed), 120);
        assert_eq!(h.repaints.load(Ordering::Relaxed), before);
        assert_eq!(h.handle.read().video_frame_serial, 0);
        h.core.sync_snapshot();
        assert_eq!(
            h.handle.read().video_frame_serial,
            0,
            "hidden counters wait for the existing diagnostics cadence"
        );
        h.core.handle_command(StreamCommand::SetVideoVisible(true));
        assert_eq!(h.handle.read().video_frame_serial, 120);
        assert_eq!(h.handle.read().decoded_available_serial, 120);
        let before = h.repaints.load(Ordering::Relaxed);
        h.core.frames.published(&h.core.snapshot, &h.core.repaint);
        assert_eq!(h.handle.read().video_frame_serial, 121);
        assert_eq!(h.repaints.load(Ordering::Relaxed), before + 1);
    }

    #[test]
    fn audio_health_samples_existing_atomics_only_on_the_diagnostics_gate() {
        let h = harness();
        h.core
            .audio_counters
            .underrun_samples
            .store(123, Ordering::Relaxed);
        h.core
            .audio_counters
            .dropped_chunks
            .store(7, Ordering::Relaxed);
        h.core.sync_snapshot();
        assert!(h.handle.read().audio_health.is_none());
        h.core
            .mailbox_sample
            .set((Instant::now() - Duration::from_secs(1), None));
        h.core.sync_snapshot();
        assert_eq!(
            h.handle.read().audio_health,
            Some(crate::state::AudioHealth {
                underrun_samples: 123,
                dropped_chunks: 7,
            })
        );
        h.core
            .audio_counters
            .underrun_samples
            .store(200, Ordering::Relaxed);
        h.core.sync_snapshot();
        assert_eq!(h.handle.read().audio_health.unwrap().underrun_samples, 123);
    }

    fn harness_with(settings: AppSettings) -> Harness {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        let fake = Arc::new(FakeTransport::new());
        let script = Arc::new(Mutex::new(Script::default()));
        let flushes = Arc::new(AtomicUsize::new(0));
        let repaints = Arc::new(AtomicUsize::new(0));
        let backend = MockBackend::default();
        let audio_opened = Arc::clone(&backend.opened);
        let decoder_flushes = Arc::clone(&flushes);
        let repaint_counter = Arc::clone(&repaints);
        let settings = Arc::new(RwLock::new(settings));
        let config = StreamHostConfig {
            transport: HostTransport::Generic(Arc::clone(&fake) as Arc<dyn Transport>),
            auth: None,
            api: None,
            home_api: None,
            settings: Arc::clone(&settings),
            repaint: Arc::new(move || {
                repaint_counter.fetch_add(1, Ordering::Relaxed);
            }),
            decoder: Box::new(move |sink| {
                Box::new(FakeDecoder {
                    sink,
                    flushes: decoder_flushes,
                })
            }),
            audio: AudioOutput::with_backend(Box::new(backend)),
            gamepad: scripted_device(&script),
        };
        let (handle, snapshot, commands) = Handle::new(StreamSnapshot::default());
        let (core, video) = {
            let _guard = runtime.enter();
            HostCore::build(config, snapshot, commands).expect("host")
        };
        Harness {
            core,
            handle,
            video,
            settings,
            fake,
            script,
            flushes,
            repaints,
            audio_opened,
            _runtime: runtime,
        }
    }

    impl Harness {
        fn probe(&self) -> InputProbe {
            let (tx, rx) = crossbeam_channel::bounded(1);
            self.core.input.send(InputMsg::Probe(tx));
            rx.recv_timeout(Duration::from_secs(5))
                .expect("the input thread answers")
        }

        fn start(&mut self) {
            self.core.handle_command(StreamCommand::StartCloudStream {
                title_id: "title-1".into(),
                title_name: "Halo".into(),
                hero_image: "hero.png".into(),
            });
        }
    }

    /// Polls `condition` for up to five seconds of real time.
    fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
        for _ in 0..500 {
            if condition() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        condition()
    }

    #[test]
    fn settings_map_to_stream_and_controller_settings() {
        let settings = AppSettings {
            resolution_profile: "1440p".into(),
            preferred_frame_rate: 0,
            preferred_region: "WestEurope".into(),
            prefer_ipv6: true,
            hud_enabled: true,
            deadzone: 0.3,
            invert_y: true,
            swap_ab: true,
            trigger_sensitivity: 0.75,
            vibration_intensity: 1.5,
            ..AppSettings::default()
        };
        let stream = stream_settings(&settings);
        assert_eq!(stream.resolution_profile, "p1440");
        assert_eq!(stream.preferred_frame_rate, 1, "clamped to at least 1");
        assert_eq!(stream.preferred_region, "WestEurope");
        assert!(stream.prefer_ipv6);
        assert!(stream.hud_enabled);
        assert_eq!(
            stream_settings(&AppSettings {
                resolution_profile: "p1080HQ".into(),
                ..AppSettings::default()
            })
            .resolution_profile,
            "p1080HQ"
        );
        // NexusOS defaults to 1080p (the Balanced profile).
        assert_eq!(
            stream_settings(&AppSettings::default()).resolution_profile,
            "p1080"
        );
        // `Settings::triggerSensitivity()` defaults to 0.5 (core/Settings.cpp).
        assert_eq!(
            controller_settings(&AppSettings::default()).trigger_sensitivity,
            0.5
        );
        assert_eq!(controller_settings(&AppSettings::default()).deadzone, 0.15);

        let controller = controller_settings(&settings);
        assert_eq!(controller.deadzone, 0.3);
        assert!(controller.invert_y);
        assert!(controller.swap_ab);
        assert_eq!(controller.trigger_sensitivity, 0.75);
        assert_eq!(controller.vibration_intensity, 1.0, "clamped to 0..=1");
    }

    /// `pollingFollowsStreamLifecycle` and the lifecycle/status/error properties: every
    /// controller change the orchestrator signals lands in the snapshot with a repaint.
    #[test]
    fn lifecycle_events_reach_the_snapshot() {
        let mut h = harness();
        let initial = h.handle.read();
        assert_eq!(initial.lifecycle, StreamLifecycleState::Idle);
        assert!(!initial.active);
        assert!(
            !initial.native_video,
            "the fake transport has no RTCP sender"
        );
        assert!(initial.input_focused);
        assert!(!h.probe().active);

        // Without an auth service `startCloudStream` fails synchronously; the controller
        // stays active (only `stopStreaming` clears it), as in the C++.
        h.start();
        let s = h.handle.read();
        assert!(s.active);
        assert_eq!(s.title_id, "title-1");
        assert_eq!(s.title_name, "Halo");
        assert_eq!(s.hero_image, "hero.png");
        assert_eq!(s.lifecycle, StreamLifecycleState::Failed);
        assert_eq!(s.error, "Authentication service unavailable");
        assert_eq!(
            s.status_text,
            "Stream failed: Authentication service unavailable"
        );
        assert!(h.repaints.load(Ordering::Relaxed) > 0);

        h.core.inject_event(OrchestratorEvent::Lifecycle(
            StreamLifecycleState::Connected,
        ));
        let s = h.handle.read();
        assert!(s.connected());
        assert_eq!(s.status_text, "Waiting for video");
        assert!(wait_for(|| h.probe().active), "polling starts on Connected");

        h.core.inject_event(OrchestratorEvent::Lifecycle(
            StreamLifecycleState::WaitingForResources,
        ));
        h.core
            .inject_event(OrchestratorEvent::WaitingForResources(120));
        assert_eq!(h.handle.read().status_text, "In queue, about 2 min");
        assert!(
            wait_for(|| !h.probe().active),
            "polling stops when not connected"
        );

        let repaints = h.repaints.load(Ordering::Relaxed);
        h.core
            .inject_event(OrchestratorEvent::StatsChanged(StreamingStatsSnapshot {
                negotiated_width: 2560,
                negotiated_height: 1440,
                bitrate_kbps: 12_500,
                ..StreamingStatsSnapshot::default()
            }));
        let s = h.handle.read();
        assert_eq!(s.resolution_width(), 2560);
        assert_eq!(s.resolution_height(), 1440);
        assert_eq!(s.bitrate_mbps(), 12.5);
        assert!(h.repaints.load(Ordering::Relaxed) > repaints);

        // A poll without changes does not repaint.
        let repaints = h.repaints.load(Ordering::Relaxed);
        h.core.poll();
        assert_eq!(h.repaints.load(Ordering::Relaxed), repaints);

        // The server's disconnect runs `stopStreaming` (controller) and the host teardown.
        h.core
            .inject_event(OrchestratorEvent::ServerInitiatedDisconnect);
        let s = h.handle.read();
        assert!(!s.active);
        assert_eq!(s.lifecycle, StreamLifecycleState::Disconnected);
        assert_eq!(s.status_text, "Disconnected");
        assert_eq!(h.fake.close_count(), 1, "the bridge was closed");
    }

    #[test]
    fn failure_flushes_media_once_while_retaining_the_error_view() {
        let mut h = harness();
        h.settings.write().auto_reconnect = false;
        h.start();
        h.core.inject_event(OrchestratorEvent::Lifecycle(
            StreamLifecycleState::Connected,
        ));
        h.core.audio.lock().push(&[0; 1920], 48_000, 2);
        h.core.decoder.submit(&[4, 2], Instant::now());
        assert!(wait_for(|| h.handle.read().video_frame_serial == 1));
        h.core.inject_event(OrchestratorEvent::Error(
            nexus_proto::streaming_types::StreamError::new(
                nexus_proto::streaming_types::StreamErrorCode::Network,
                "test failure",
            ),
        ));
        let before_failure = h.flushes.load(Ordering::Relaxed);
        h.core
            .inject_event(OrchestratorEvent::Lifecycle(StreamLifecycleState::Failed));
        assert_eq!(h.handle.read().lifecycle, StreamLifecycleState::Failed);
        assert!(h.handle.read().active);
        assert!(h.handle.read().error.contains("test failure"));
        assert_eq!(h.handle.read().video_frame_serial, 0);
        assert_eq!(h.core.audio.lock().format(), None);
        assert!(wait_for(
            || h.flushes.load(Ordering::Relaxed) > before_failure
        ));
        let flushes = h.flushes.load(Ordering::Relaxed);
        h.core
            .inject_event(OrchestratorEvent::Lifecycle(StreamLifecycleState::Failed));
        h.core.poll();
        assert_eq!(h.flushes.load(Ordering::Relaxed), flushes);
        // A last callback racing with closure must not leave audio reopened.
        h.core.audio.lock().push(&[0; 1920], 48_000, 2);
        assert!(h.core.audio.lock().format().is_some());
        h.core.inject_event(OrchestratorEvent::FailedMediaStopped);
        assert_eq!(h.core.audio.lock().format(), None);
        assert!(h.handle.read().active && h.handle.read().error.contains("test failure"));
    }

    /// `framesSurviveEngineOwnershipAndTeardown` / `bufferCanBeClearedAfterTransfer`:
    /// decoded frames reach the view through the mailbox with a serial bump and a
    /// repaint; `stopStreaming` clears the mailbox, stops audio and leaves `active` false
    /// after `streamEnded`.
    #[test]
    fn stop_streaming_clears_the_mailbox_and_deactivates() {
        let mut h = harness();
        h.start();
        assert!(h.handle.read().active);

        let repaints = h.repaints.load(Ordering::Relaxed);
        assert_eq!(
            h.core.decoder.submit(&[4, 2], Instant::now()),
            SubmitOutcome::Accepted
        );
        assert!(wait_for(|| h.handle.read().video_frame_serial == 1));
        assert!(
            h.repaints.load(Ordering::Relaxed) > repaints,
            "every frame repaints"
        );
        assert!(!h.handle.read().gpu_video, "CPU frames are not gpuVideo");
        let frame = h
            .video
            .lock()
            .take_latest()
            .expect("the frame reached the view");
        assert_eq!((frame.width, frame.height), (64, 32));
        assert!(!h.video.lock().has_new());

        assert_eq!(
            h.core.decoder.submit(&[4, 2], Instant::now()),
            SubmitOutcome::Accepted
        );
        assert!(wait_for(|| h.handle.read().video_frame_serial == 2));

        // Audio pushed from the pump thread opened the device.
        h.core.audio.lock().push(&[0; 1920], 48_000, 2);
        assert!(wait_for(|| !h.audio_opened.lock().is_empty()));
        assert_eq!(h.audio_opened.lock()[0], PcmFormat::new(48_000, 2));

        h.core.set_output(1440, true, "FX", 0.7, 12.0, 19.5);
        let s = h.handle.read();
        assert_eq!((s.output_height, s.upscaled), (1440, true));
        assert_eq!(s.upscaler_label, "FX");
        assert_eq!((s.gpu_ms, s.frame_age_ms, s.present_ms), (0.7, 12.0, 19.5));

        let before_stop = h.flushes.load(Ordering::Relaxed);
        h.core.handle_command(StreamCommand::StopStreaming);
        let s = h.handle.read();
        assert!(!s.active, "active is cleared after streamEnded");
        assert_eq!(s.lifecycle, StreamLifecycleState::Disconnected);
        assert_eq!(s.status_text, "Disconnected");
        assert_eq!(s.video_frame_serial, 0);
        assert!(!s.gpu_video);
        assert_eq!((s.output_height, s.upscaled), (0, false));
        assert!(s.upscaler_label.is_empty(), "label cleared with the output");
        assert_eq!((s.gpu_ms, s.frame_age_ms, s.present_ms), (0.0, 0.0, 0.0));
        assert!(
            h.core.audio.lock().format().is_none(),
            "audio output stopped"
        );
        assert_eq!(h.fake.close_count(), 1);

        // The decode thread flushed and published the clear: the pending frame is gone.
        assert!(wait_for(|| h.flushes.load(Ordering::Relaxed) > before_stop));
        assert!(wait_for(|| {
            let mut video = h.video.lock();
            video.has_new() && video.take_latest().is_none()
        }));

        // `stopStreaming` while inactive is a no-op.
        h.core.handle_command(StreamCommand::StopStreaming);
        assert_eq!(h.fake.close_count(), 1);
        assert!(!h.core.controller.take_stream_ended());

        // The next frame counts from 1 again.
        assert_eq!(
            h.core.decoder.submit(&[1, 1], Instant::now()),
            SubmitOutcome::Accepted
        );
        assert!(wait_for(|| h.handle.read().video_frame_serial == 1));
    }

    /// `decodedResolutionOverridesServerMetadata` through the host: the decode thread's
    /// size goes to the orchestrator as `RuntimeSignal::DecodedResolution`, is folded in
    /// by the stats poll and reaches the snapshot via `StatsChanged`.
    #[test]
    fn launch_request_is_captured_separately_from_later_preferences_and_output() {
        let mut h = harness();
        // Keep the fake auth failure unpolled while testing local launch metadata.
        h.core.controller.start_cloud_stream("test", "test", "");
        h.core.capture_resolution_request();
        assert_eq!(h.handle.read().requested_size, Some((1920, 1080)));
        let settings = AppSettings {
            resolution_profile: "720p".into(),
            ..Default::default()
        };
        h.core.apply_settings(&settings);
        h.core.handle_command(StreamCommand::StartHomeStream {
            server_id: "ignored".into(),
            console_name: "ignored".into(),
        });
        assert!(
            !h.handle.read().is_home,
            "an ignored duplicate start must preserve session context"
        );
        assert_eq!(h.handle.read().requested_size, Some((1920, 1080)));
        h.core.decoder.submit(&[80, 45], Instant::now());
        assert!(wait_for(|| h.core.decoder.decoded_resolution().is_some()));
        h.core.sync_snapshot();
        assert_eq!(h.handle.read().decoded_size, Some((1280, 720)));
        assert_eq!(h.handle.read().requested_size, Some((1920, 1080)));
        h.core.on_stream_ended();
        assert!(h.handle.read().requested_size.is_none());
        assert!(h.handle.read().decoded_size.is_none());
    }

    #[test]
    fn decoded_resolution_overrides_server_metadata() {
        let mut h = harness();
        let orchestrator = Arc::clone(h.core.controller.orchestrator());
        orchestrator.connect_stream(StreamKind::Cloud, "test", "");
        // ServerMetadata: type=16, height=1080, width=1920, little endian.
        orchestrator.handle_transport_event(TransportEvent::DataReceived {
            kind: DataChannelKind::Input,
            data: vec![0x10, 0x00, 0x38, 0x04, 0x00, 0x00, 0x80, 0x07, 0x00, 0x00],
        });
        orchestrator.set_diagnostics_polling_enabled(true);
        assert!(wait_for(|| {
            h.core.poll();
            h.handle.read().resolution_height() == 1080
        }));
        assert_eq!(h.handle.read().resolution_width(), 1920);

        // The transport reports no size: the decoded size wins over the server metadata.
        HostCore::forward_pipeline_event(
            &h.core.controller,
            PipelineEvent::Resolution {
                width: 2560,
                height: 1440,
            },
        );
        assert!(wait_for(|| {
            h.core.poll();
            h.handle.read().resolution_height() == 1440
        }));
        assert_eq!(h.handle.read().resolution_width(), 2560);

        // A size the transport reports stays authoritative.
        h.fake.set_stats(StreamingStatsSnapshot {
            negotiated_width: 1280,
            negotiated_height: 720,
            ..StreamingStatsSnapshot::default()
        });
        assert!(wait_for(|| {
            h.core.poll();
            h.handle.read().resolution_height() == 720
        }));
        assert_eq!(h.handle.read().resolution_width(), 1280);

        // Keyframe recovery is forwarded too (no control channel here: nothing is sent).
        let sent = h.fake.sent_count();
        HostCore::forward_pipeline_event(&h.core.controller, PipelineEvent::KeyframeRecoveryNeeded);
        assert_eq!(h.fake.sent_count(), sent);
        orchestrator.set_diagnostics_polling_enabled(false);
    }

    /// Keyboard commands, focus, settings and rumble reach the `GamepadInputSource` on the
    /// input thread; the merged keyboard + physical state is what the queue flushes.
    #[test]
    fn input_commands_reach_the_gamepad_source() {
        let mut h = harness();
        let queue = h.core.controller.input_queue();

        // Keyboard state is held while inactive, but nothing is enqueued.
        h.core.handle_command(StreamCommand::SetKey {
            name: "a".into(),
            pressed: true,
        });
        assert!(wait_for(|| h.probe().pressed == vec!["a"]));
        assert!(!queue.lock().has_pending());
        assert_eq!(h.script.lock().samples, 0, "no polling while inactive");

        h.script.lock().sample = NativeGamepadSample {
            connected: true,
            name: "Scripted Pad".into(),
            state: RawGamepadState {
                buttons: GamepadButtons::B,
                ..RawGamepadState::default()
            },
        };
        h.core.inject_event(OrchestratorEvent::Lifecycle(
            StreamLifecycleState::Connected,
        ));
        assert!(wait_for(|| h.handle.read().controller_connected));
        assert_eq!(h.handle.read().controller_name, "Scripted Pad");
        assert!(wait_for(|| queue.lock().has_pending()));
        let packet = queue.lock().flush(now_ms()).expect("a gamepad packet");
        // header, count byte, gamepad index, then the LE16 button mask.
        let buttons = u16::from_le_bytes([packet[HEADER_SIZE + 2], packet[HEADER_SIZE + 3]]);
        assert_ne!(buttons & GamepadButtons::A.bits(), 0, "keyboard A");
        assert_ne!(buttons & GamepadButtons::B.bits(), 0, "physical B");

        // Sticks and triggers.
        h.core
            .handle_command(StreamCommand::SetLeftStick { x: 0.5, y: -0.5 });
        h.core.handle_command(StreamCommand::SetTrigger {
            side: TriggerSide::Right,
            value: 1.0,
        });
        assert!(wait_for(|| {
            let mut queue = queue.lock();
            let Some(packet) = queue.flush(now_ms()) else {
                return false;
            };
            let left_x = i16::from_le_bytes([packet[HEADER_SIZE + 4], packet[HEADER_SIZE + 5]]);
            let right_trigger =
                u16::from_le_bytes([packet[HEADER_SIZE + 14], packet[HEADER_SIZE + 15]]);
            left_x > 0 && right_trigger == u16::MAX
        }));

        // Settings reach the source and set the rumble scale; `refreshPreferences` does
        // not touch the HUD flag.
        h.core
            .handle_command(StreamCommand::ApplySettings(AppSettings {
                deadzone: 0.3,
                swap_ab: true,
                vibration_intensity: 0.5,
                hud_enabled: true,
                ..AppSettings::default()
            }));
        assert!(wait_for(|| {
            let probe = h.probe();
            probe.settings.swap_ab
                && probe.settings.deadzone == 0.3
                && probe.vibration_intensity == 0.5
        }));
        assert!(!h.handle.read().hud_enabled);
        assert!(!h.core.controller.settings().hud_enabled);

        // Rumble: orchestrator event -> input thread -> the device, scaled.
        let report = VibrationReport {
            gamepad_index: 0,
            left_motor_percent: 0.8,
            right_motor_percent: 0.2,
            duration_ms: 100,
            ..VibrationReport::default()
        };
        h.core.inject_event(OrchestratorEvent::Vibration(report));
        assert!(wait_for(|| !h.script.lock().rumbles.is_empty()));
        assert_eq!(h.script.lock().rumbles[0], (report, 0.5));

        // Losing focus releases every held input; `SetInputFocused` mirrors into the snapshot.
        h.core.handle_command(StreamCommand::SetInputFocused(false));
        assert!(!h.handle.read().input_focused);
        assert!(wait_for(|| {
            let probe = h.probe();
            !probe.focused && probe.pressed.is_empty()
        }));
        assert!(!h.handle.read().input_source.focused);
        h.core.handle_command(StreamCommand::SetInputFocused(true));
        h.core.handle_command(StreamCommand::SetKey {
            name: "x".into(),
            pressed: true,
        });
        assert!(wait_for(|| h.probe().pressed == vec!["x"]));
        assert!(h.handle.read().input_source.focused);
        h.core.handle_command(StreamCommand::ReleaseAll);
        assert!(wait_for(|| h.probe().pressed.is_empty()));

        // Disconnected: polling stops.
        h.core.inject_event(OrchestratorEvent::Lifecycle(
            StreamLifecycleState::Disconnected,
        ));
        assert!(wait_for(|| !h.probe().active));
    }

    /// `setHudEnabled` writes through to the persisted `Settings` (`hud/enabled`) and
    /// `refreshPreferences` leaves the flag alone: a HUD toggled from the stream view
    /// survives the next `ApplySettings` from the settings panel and is what a restart
    /// reads back.
    #[test]
    fn hud_toggle_persists_and_survives_apply_settings() {
        let mut h = harness();
        assert!(!h.handle.read().hud_enabled);
        assert!(!h.settings.read().hud_enabled);

        h.core.handle_command(StreamCommand::SetHudEnabled(true));
        assert!(h.handle.read().hud_enabled);
        assert!(h.core.controller.settings().hud_enabled);
        assert!(h.settings.read().hud_enabled, "written through to Settings");

        // The settings panel sends its (stale) copy: the HUD flag is not reverted and the
        // other preferences still apply.
        h.core
            .handle_command(StreamCommand::ApplySettings(AppSettings {
                hud_enabled: false,
                resolution_profile: "720p".into(),
                ..AppSettings::default()
            }));
        assert!(h.handle.read().hud_enabled);
        let applied = h.core.controller.settings();
        assert!(applied.hud_enabled);
        assert_eq!(applied.resolution_profile, "p720");
        assert!(h.settings.read().hud_enabled);

        h.core.handle_command(StreamCommand::SetHudEnabled(false));
        assert!(!h.handle.read().hud_enabled);
        assert!(!h.settings.read().hud_enabled);

        // A host built from persisted settings starts with the persisted flag.
        let restarted = harness_with(AppSettings {
            hud_enabled: true,
            ..AppSettings::default()
        });
        assert!(restarted.handle.read().hud_enabled);
        assert!(restarted.core.controller.hud_enabled());
    }

    /// The threaded host: commands through the handle, snapshot updates, clean shutdown.
    #[test]
    fn spawned_host_runs_commands_and_shuts_down() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        let fake = Arc::new(FakeTransport::new());
        let flushes = Arc::new(AtomicUsize::new(0));
        let decoder_flushes = Arc::clone(&flushes);
        let config = StreamHostConfig {
            transport: HostTransport::Generic(Arc::clone(&fake) as Arc<dyn Transport>),
            auth: None,
            api: None,
            home_api: None,
            settings: Arc::new(RwLock::new(AppSettings::default())),
            repaint: crate::state::noop_repaint(),
            decoder: Box::new(move |sink| {
                Box::new(FakeDecoder {
                    sink,
                    flushes: decoder_flushes,
                })
            }),
            audio: AudioOutput::with_backend(Box::new(MockBackend::default())),
            gamepad: Box::new(keyboard_only_device),
        };
        let host = StreamHost::spawn(config, runtime.handle()).expect("host");
        let handle = host.handle();
        let video = host.video();
        assert!(fake.has_media_sink());

        handle.send(StreamCommand::StartCloudStream {
            title_id: "t".into(),
            title_name: "Forza".into(),
            hero_image: String::new(),
        });
        assert!(wait_for(|| handle.read().active));
        assert_eq!(handle.read().title_name, "Forza");
        assert_eq!(handle.read().lifecycle, StreamLifecycleState::Failed);
        handle.send(StreamCommand::SetHudEnabled(true));
        assert!(wait_for(|| handle.read().hud_enabled));
        handle.send(StreamCommand::StopStreaming);
        assert!(wait_for(|| !handle.read().active));

        host.shutdown();
        assert!(video.lock().take_latest().is_none());
        assert_eq!(fake.close_count(), 1);
    }
}
