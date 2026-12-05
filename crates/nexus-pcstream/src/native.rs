// NexusOS — GPL-3.0-only.
//! Private FFI layout; native packet pointers never escape their synchronous callbacks.
use std::ffi::{c_char, c_void};
#[repr(C)]
struct Config {
    address: *const c_char,
    app_version: *const c_char,
    rtsp_url: *const c_char,
    codec_modes: u32,
    width: i32,
    height: i32,
    fps: i32,
    bitrate_kbps: i32,
    input_key: [u8; 16],
    input_iv: [u8; 16],
}
#[repr(C)]
struct Segment {
    data: *const u8,
    length: usize,
}
#[repr(C)]
struct Callbacks {
    context: *mut c_void,
    video_setup: Option<extern "C" fn(*mut c_void, i32, i32, i32) -> i32>,
    video: Option<
        extern "C" fn(*mut c_void, *const Segment, usize, usize, u32, u64, u64, u64, i32) -> i32,
    >,
    audio_setup: Option<extern "C" fn(*mut c_void, i32, i32, i32, i32, i32, *const u8) -> i32>,
    audio: Option<extern "C" fn(*mut c_void, *const u8, usize)>,
    event: Option<extern "C" fn(*mut c_void, i32, i32, i32, i32)>,
}
unsafe extern "C" {
    fn nexus_pc_abi() -> u32;
    fn nexus_pc_clock_us() -> u64;
    fn nexus_pc_config_size() -> usize;
    fn nexus_pc_callbacks_size() -> usize;
}
/// Link/ABI capability only; not a claim that any PC connection was tested.
pub fn transport_available() -> bool {
    // SAFETY: pure zero-argument native functions return constants/sizes, without
    // starting a session, accessing a pointer or changing process-global transport.
    unsafe {
        nexus_pc_abi() == 1
            && nexus_pc_config_size() == std::mem::size_of::<Config>()
            && nexus_pc_callbacks_size() == std::mem::size_of::<Callbacks>()
    }
}

use crossbeam_channel::{Receiver, Sender};
use parking_lot::{Mutex, RwLock};
use std::{
    ffi::{CStr, CString},
    net::IpAddr,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};
const MAX_AU: usize = 8 * 1024 * 1024;
const MAX_SEGMENTS: usize = 128;
static OWNER: Mutex<()> = Mutex::new(());
static INPUT: RwLock<(u64, bool)> = RwLock::new((0, false));
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug)]
pub struct VideoTiming {
    pub rtp_timestamp: u32,
    pub receive_us: u64,
    pub enqueue_us: u64,
    pub presentation_us: u64,
    /// Observed callback time in the same native monotonic clock as receive/enqueue.
    /// It is not compositor/display feedback or a Rust Instant epoch.
    pub callback_us: u64,
    pub keyframe: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples_per_frame: u32,
}
pub trait AudioSink: Send {
    fn configure(&mut self, format: AudioFormat) -> bool;
    /// None is upstream packet-loss concealment, not an empty encoded packet.
    fn packet(&mut self, packet: Option<&[u8]>);
}
pub type VideoSink = Box<dyn FnMut(&[u8], VideoTiming) -> bool + Send>;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    StageStarting(i32),
    StageComplete(i32),
    StageFailed {
        stage: i32,
        code: i32,
    },
    Connected,
    Terminated(i32),
    Quality(i32),
    Rumble {
        controller: u16,
        low: u16,
        high: u16,
    },
    Stopped,
    Failed,
}
#[derive(Default)]
pub struct Counters {
    pub video_submitted: AtomicU64,
    pub video_rejected: AtomicU64,
    pub audio_packets: AtomicU64,
    pub audio_concealments: AtomicU64,
    pub audio_rejected: AtomicU64,
    pub event_overflow: AtomicU64,
    pub callback_panics: AtomicU64,
}
/// Secrets deliberately have no Debug/Serialize implementation.
pub struct StartConfig {
    pub address: IpAddr,
    pub app_version: String,
    pub rtsp_url: String,
    pub codec_modes: u32,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub input_key: [u8; 16],
    pub input_iv: [u8; 16],
}
struct OwnedConfig {
    _address: CString,
    _version: CString,
    _rtsp: CString,
    raw: Config,
}
impl OwnedConfig {
    fn new(config: StartConfig) -> Result<Self, &'static str> {
        if config.address.is_unspecified()
            || config.address.is_multicast()
            || ![(1280, 720), (1920, 1080)].contains(&(config.width, config.height))
            || ![30, 60].contains(&config.fps)
            || !(1000..=50_000).contains(&config.bitrate_kbps)
            || config.codec_modes & 1 == 0
        {
            return Err("Unsupported PC stream configuration");
        }
        let parts: Vec<_> = config.app_version.split('.').collect();
        if parts.len() != 4
            || parts.iter().any(|p| p.parse::<i32>().is_err())
            || parts[0].parse::<u32>().unwrap_or(0) < 7
        {
            return Err("A compatible generation-7 Sunshine server is required");
        }
        if config.rtsp_url.len() > 1024 || config.rtsp_url.chars().any(char::is_control) {
            return Err("Invalid PC RTSP session URL");
        }
        let url = url::Url::parse(&config.rtsp_url).map_err(|_| "Invalid PC RTSP session URL")?;
        if !["rtsp", "rtspenc"].contains(&url.scheme())
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err("Invalid PC RTSP session URL");
        }
        let address = CString::new(config.address.to_string()).map_err(|_| "Invalid PC address")?;
        let version = CString::new(config.app_version).map_err(|_| "Invalid PC server version")?;
        let rtsp = CString::new(config.rtsp_url).map_err(|_| "Invalid PC RTSP session URL")?;
        let raw = Config {
            address: address.as_ptr(),
            app_version: version.as_ptr(),
            rtsp_url: rtsp.as_ptr(),
            codec_modes: config.codec_modes,
            width: config.width as i32,
            height: config.height as i32,
            fps: config.fps as i32,
            bitrate_kbps: config.bitrate_kbps as i32,
            input_key: config.input_key,
            input_iv: config.input_iv,
        };
        Ok(Self {
            _address: address,
            _version: version,
            _rtsp: rtsp,
            raw,
        })
    }
}
impl Drop for OwnedConfig {
    fn drop(&mut self) {
        self.raw.input_key.fill(0);
        self.raw.input_iv.fill(0);
    }
}
struct VideoState {
    bytes: Vec<u8>,
    sink: VideoSink,
}
struct Context {
    video: Mutex<VideoState>,
    audio: Mutex<Box<dyn AudioSink>>,
    events: Sender<Event>,
    terminated: Sender<()>,
    counters: Arc<Counters>,
}
impl Context {
    fn emit(&self, event: Event) {
        if self.events.try_send(event).is_err() {
            self.counters.event_overflow.fetch_add(1, Ordering::Relaxed);
        }
    }
}
// All native memory is borrowed for this synchronous call only. The session owner
// retains the boxed Context through failed-start cleanup or explicit stop/join.
fn with_context<T>(context: *mut c_void, fallback: T, work: impl FnOnce(&Context) -> T) -> T {
    if context.is_null() {
        return fallback;
    }
    // SAFETY: bridge callbacks receive only our own live boxed Context pointer.
    let context = unsafe { &*context.cast::<Context>() };
    match catch_unwind(AssertUnwindSafe(|| work(context))) {
        Ok(value) => value,
        Err(_) => {
            context
                .counters
                .callback_panics
                .fetch_add(1, Ordering::Relaxed);
            fallback
        }
    }
}
extern "C" fn setup_video(context: *mut c_void, width: i32, height: i32, fps: i32) -> i32 {
    with_context(context, -1, |_| {
        if (64..=4096).contains(&width) && (64..=2160).contains(&height) && (1..=120).contains(&fps)
        {
            0
        } else {
            -1
        }
    })
}
#[allow(clippy::too_many_arguments)] // Deliberate fixed C ABI, defined by native/bridge.h.
extern "C" fn video(
    context: *mut c_void,
    segments: *const Segment,
    count: usize,
    total: usize,
    rtp: u32,
    received: u64,
    enqueued: u64,
    presentation: u64,
    keyframe: i32,
) -> i32 {
    with_context(context, -1, |context| {
        let reject = || {
            context
                .counters
                .video_rejected
                .fetch_add(1, Ordering::Relaxed);
            -1
        };
        if segments.is_null() || count == 0 || count > MAX_SEGMENTS || total == 0 || total > MAX_AU
        {
            return reject();
        }
        // SAFETY: the C bridge supplies a live array of exactly count stack entries;
        // native buffers are valid until this callback returns. We never retain them.
        let segments = unsafe { std::slice::from_raw_parts(segments, count) };
        let mut checked = 0usize;
        for segment in segments {
            if segment.data.is_null() || segment.length == 0 || segment.length > MAX_AU - checked {
                return reject();
            }
            checked += segment.length;
        }
        if checked != total {
            return reject();
        }
        let Some(mut state) = context.video.try_lock() else {
            return reject();
        };
        state.bytes.clear();
        for segment in segments {
            // SAFETY: validated non-null length and aggregate bound; the bridge
            // owns the immutable segment bytes for this callback's lifetime.
            state.bytes.extend_from_slice(unsafe {
                std::slice::from_raw_parts(segment.data, segment.length)
            });
        }
        let timing = VideoTiming {
            rtp_timestamp: rtp,
            receive_us: received,
            enqueue_us: enqueued,
            presentation_us: presentation,
            // SAFETY: reads the native monotonic clock without changing session state.
            callback_us: unsafe { nexus_pc_clock_us() },
            keyframe: keyframe != 0,
        };
        let VideoState { bytes, sink } = &mut *state;
        if sink(bytes, timing) {
            context
                .counters
                .video_submitted
                .fetch_add(1, Ordering::Relaxed);
            0
        } else {
            reject()
        }
    })
}
#[allow(clippy::too_many_arguments)] // Fixed C ABI.
extern "C" fn setup_audio(
    context: *mut c_void,
    rate: i32,
    channels: i32,
    streams: i32,
    coupled: i32,
    samples: i32,
    mapping: *const u8,
) -> i32 {
    with_context(context, -1, |context| {
        if rate != 48000
            || channels != 2
            || streams != 1
            || coupled != 1
            || !(1..=5760).contains(&samples)
            || mapping.is_null()
        {
            return -1;
        }
        // SAFETY: bridge passes upstream's eight-byte mapping array; stereo uses two.
        if unsafe { *mapping != 0 || *mapping.add(1) != 1 } {
            return -1;
        }
        let Some(mut sink) = context.audio.try_lock() else {
            return -1;
        };
        if sink.configure(AudioFormat {
            sample_rate: rate as u32,
            channels: channels as u16,
            samples_per_frame: samples as u32,
        }) {
            0
        } else {
            -1
        }
    })
}
extern "C" fn audio(context: *mut c_void, data: *const u8, length: usize) {
    with_context(context, (), |context| {
        let concealment = data.is_null() && length == 0;
        if (!concealment && (data.is_null() || length == 0)) || length > 65536 {
            context
                .counters
                .audio_rejected
                .fetch_add(1, Ordering::Relaxed);
            return;
        }
        let Some(mut sink) = context.audio.try_lock() else {
            context
                .counters
                .audio_rejected
                .fetch_add(1, Ordering::Relaxed);
            return;
        };
        if concealment {
            sink.packet(None);
            context
                .counters
                .audio_concealments
                .fetch_add(1, Ordering::Relaxed);
            return;
        }
        // SAFETY: bridge owns length readable bytes until this synchronous callback ends.
        sink.packet(Some(unsafe { std::slice::from_raw_parts(data, length) }));
        context
            .counters
            .audio_packets
            .fetch_add(1, Ordering::Relaxed);
    });
}
extern "C" fn event(context: *mut c_void, kind: i32, a: i32, b: i32, c: i32) {
    with_context(context, (), |context| {
        let event = match kind {
            0 => Event::StageStarting(a),
            1 => Event::StageComplete(a),
            2 => Event::StageFailed { stage: a, code: b },
            3 => Event::Connected,
            4 => {
                let _ = context.terminated.try_send(());
                Event::Terminated(a)
            }
            5 => Event::Quality(a),
            6 if (0..=15).contains(&a) && (0..=65535).contains(&b) && (0..=65535).contains(&c) => {
                Event::Rumble {
                    controller: a as u16,
                    low: b as u16,
                    high: c as u16,
                }
            }
            _ => return,
        };
        context.emit(event);
    });
}
unsafe extern "C" {
    fn nexus_pc_start(config: *const Config, callbacks: *const Callbacks) -> i32;
    fn nexus_pc_stop();
    fn nexus_pc_interrupt();
    fn nexus_pc_controller(buttons: u32, lt: u8, rt: u8, lx: i16, ly: i16, rx: i16, ry: i16)
    -> i32;
    fn nexus_pc_controller_arrival() -> i32;
    fn nexus_pc_request_keyframe();
    fn nexus_pc_launch_parameters() -> *const c_char;
}
/// Protocol extension parameters from the pinned native library, not a host URL.
pub fn launch_parameters() -> &'static str {
    // SAFETY: upstream returns a process-lifetime static NUL-terminated literal.
    unsafe {
        CStr::from_ptr(nexus_pc_launch_parameters())
            .to_str()
            .unwrap_or("")
    }
}
#[derive(Clone)]
pub struct Controller {
    token: u64,
}
impl Controller {
    /// Local native ownership/readiness only; not acknowledgement by a host game.
    /// This survives a lost UI notification without bypassing the session token.
    pub fn ready(&self) -> bool {
        INPUT
            .try_read()
            .is_some_and(|state| *state == (self.token, true))
    }
    /// Asynchronous decoder failures may request IDR without waiting for another
    /// access unit. Callers must coalesce/throttle recovery feedback.
    pub fn request_keyframe(&self) -> bool {
        let Some(state) = INPUT.try_read() else {
            return false;
        };
        if *state != (self.token, true) {
            return false;
        }
        // SAFETY: the owned ready token and read lock exclude native teardown.
        unsafe {
            nexus_pc_request_keyframe();
        }
        true
    }
    pub fn send(&self, buttons: u32, triggers: [u8; 2], sticks: [i16; 4]) -> bool {
        let Some(state) = INPUT.try_read() else {
            return false;
        };
        if *state != (self.token, true) {
            return false;
        }
        // SAFETY: holding INPUT read access excludes teardown, and token ownership
        // proves this is the live session. Arguments are bounded scalar values.
        unsafe {
            nexus_pc_controller(
                buttons & 0x7fff,
                triggers[0],
                triggers[1],
                sticks[0],
                sticks[1],
                sticks[2],
                sticks[3],
            ) == 0
        }
    }
}
pub struct Session {
    pub events: Receiver<Event>,
    pub counters: Arc<Counters>,
    pub controller: Controller,
    cancelled: Arc<AtomicBool>,
    stop: Sender<()>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
}
impl Session {
    /// Preparation runs under the one-session lease, before native start. It may
    /// perform authenticated launch; cancellation must be checked in its I/O loops.
    pub fn spawn(
        prepare: impl FnOnce(Arc<AtomicBool>) -> Result<StartConfig, String> + Send + 'static,
        video_sink: VideoSink,
        audio_sink: Box<dyn AudioSink>,
    ) -> Result<Self, &'static str> {
        let token = loop {
            let current = NEXT_TOKEN.load(Ordering::Relaxed);
            let next = current
                .checked_add(1)
                .ok_or("Restart NexusOS before another PC session")?;
            if NEXT_TOKEN
                .compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
            {
                break current;
            }
        };
        let (events_tx, events) = crossbeam_channel::bounded(64);
        let (end_tx, end_rx) = crossbeam_channel::bounded(1);
        let (stop, stop_rx) = crossbeam_channel::bounded(1);
        let (done_tx, done) = crossbeam_channel::bounded(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancelled);
        let counters = Arc::new(Counters::default());
        let context = Box::new(Context {
            video: Mutex::new(VideoState {
                bytes: Vec::new(),
                sink: video_sink,
            }),
            audio: Mutex::new(audio_sink),
            events: events_tx,
            terminated: end_tx,
            counters: Arc::clone(&counters),
        });
        let thread = std::thread::Builder::new().name("nexus-pc-session".into()).spawn(move || {
            let Some(_owner) = OWNER.try_lock() else { context.emit(Event::Failed); let _ = done_tx.send(()); return; };
            let prepared = prepare(Arc::clone(&worker_cancel)).and_then(|config| OwnedConfig::new(config).map_err(str::to_owned));
            let Ok(config) = prepared else { context.emit(Event::Failed); let _ = done_tx.send(()); return; };
            if worker_cancel.load(Ordering::Acquire) { context.emit(Event::Stopped); let _ = done_tx.send(()); return; }
            let callbacks = Callbacks { context: (&*context as *const Context).cast_mut().cast(), video_setup: Some(setup_video), video: Some(video), audio_setup: Some(setup_audio), audio: Some(audio), event: Some(event) };
            *INPUT.write() = (token,false);
            let starting = Arc::new(AtomicBool::new(true));
            let interrupting = Arc::clone(&starting);
            let interrupt_cancel = Arc::clone(&worker_cancel);
            // No timer when idle/connected: this monitor exists only during the
            // blocking native start, and retries interruptions across its reset race.
            let monitor = std::thread::Builder::new().name("nexus-pc-start-cancel".into()).spawn(move || {
                while interrupting.load(Ordering::Acquire) {
                    if interrupt_cancel.load(Ordering::Acquire) {
                        let state = INPUT.read();
                        if state.0 == token && !state.1 {
                            // SAFETY: owner is currently starting this token. Upstream
                            // explicitly permits asynchronous start interruption.
                            unsafe { nexus_pc_interrupt(); }
                        }
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            });
            let Ok(monitor) = monitor else { *INPUT.write() = (0,false); context.emit(Event::Failed); let _ = done_tx.send(()); return; };
            // SAFETY: OWNER serialises the process-global C API. C strings, buffers,
            // callback table and boxed Context remain owned here through cleanup.
            let result = unsafe { nexus_pc_start(&config.raw, &callbacks) };
            starting.store(false, Ordering::Release);
            let _ = monitor.join();
            if result == 0 {
                { let mut state = INPUT.write(); *state = (token,true);
                  // SAFETY: native start succeeded; write lock excludes concurrent input.
                  unsafe { let _ = nexus_pc_controller_arrival(); }
                }
                if !worker_cancel.load(Ordering::Acquire) {
                    crossbeam_channel::select! { recv(stop_rx) -> _ => {}, recv(end_rx) -> _ => {} }
                }
                let mut state = INPUT.write();
                *state = (0,false);
                // SAFETY: write lock excludes input and OWNER excludes other starts;
                // upstream joins callback workers before stop returns.
                unsafe { nexus_pc_stop(); }
            } else {
                *INPUT.write() = (0,false); // upstream already cleaned up failed start.
                context.emit(Event::Failed);
            }
            context.emit(Event::Stopped);
            let _ = done_tx.send(());
        }).map_err(|_| "Cannot start the native PC session worker")?;
        Ok(Self {
            events,
            counters,
            controller: Controller { token },
            cancelled,
            stop,
            done,
            thread: Some(thread),
        })
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let _ = self.stop.try_send(());
    }
    pub fn is_finished(&self) -> bool {
        !self.done.is_empty() || self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
    pub fn join(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct SilentAudio;
    impl AudioSink for SilentAudio {
        fn configure(&mut self, _: AudioFormat) -> bool {
            true
        }
        fn packet(&mut self, _: Option<&[u8]>) {}
    }
    fn context(sink: VideoSink) -> (Box<Context>, Receiver<Event>, Receiver<()>) {
        let (tx, rx) = crossbeam_channel::bounded(2);
        let (end, ended) = crossbeam_channel::bounded(1);
        (
            Box::new(Context {
                video: Mutex::new(VideoState {
                    bytes: Vec::new(),
                    sink,
                }),
                audio: Mutex::new(Box::new(SilentAudio)),
                events: tx,
                terminated: end,
                counters: Arc::default(),
            }),
            rx,
            ended,
        )
    }
    fn pointer(context: &Context) -> *mut c_void {
        (context as *const Context).cast_mut().cast()
    }
    fn valid_config() -> StartConfig {
        StartConfig {
            address: "192.168.1.20".parse().unwrap(),
            app_version: "7.1.431.-1".into(),
            rtsp_url: "rtspenc://192.168.1.20:48010".into(),
            codec_modes: 1,
            width: 1920,
            height: 1080,
            fps: 60,
            bitrate_kbps: 20000,
            input_key: [0; 16],
            input_iv: [0; 16],
        }
    }
    #[test]
    fn configuration_rejects_unsupported_formats_and_unbounded_or_invalid_protocol_fields() {
        assert!(OwnedConfig::new(valid_config()).is_ok());
        let mut config = valid_config();
        config.address = "0.0.0.0".parse().unwrap();
        assert!(OwnedConfig::new(config).is_err());
        let mut config = valid_config();
        config.codec_modes = 0;
        assert!(OwnedConfig::new(config).is_err());
        let mut config = valid_config();
        config.width = 3840;
        assert!(OwnedConfig::new(config).is_err());
        let mut config = valid_config();
        config.app_version = "bad.version".into();
        assert!(OwnedConfig::new(config).is_err());
        for invalid in [
            "https://192.168.1.20:443",
            "rtsp://user:pass@192.168.1.20",
            "rtsp://192.168.1.20/\nsecret",
        ] {
            let mut config = valid_config();
            config.rtsp_url = invalid.into();
            assert!(OwnedConfig::new(config).is_err());
        }
    }
    #[test]
    fn video_boundaries_copy_only_valid_complete_units_and_preserve_native_timing() {
        let copied = Arc::new(Mutex::new(Vec::new()));
        let received = Arc::clone(&copied);
        let (context, _, _) = context(Box::new(move |bytes, timing| {
            received
                .lock()
                .push((bytes.to_vec(), timing.rtp_timestamp, timing.keyframe));
            true
        }));
        let bytes = [0, 0, 0, 1, 0x65, 42];
        let segments = [
            Segment {
                data: bytes.as_ptr(),
                length: 4,
            },
            Segment {
                data: bytes[4..].as_ptr(),
                length: 2,
            },
        ];
        assert_eq!(
            video(
                pointer(&context),
                segments.as_ptr(),
                2,
                6,
                u32::MAX,
                100,
                200,
                300,
                1
            ),
            0
        );
        assert_eq!(&*copied.lock(), &[(bytes.to_vec(), u32::MAX, true)]);
        assert_eq!(
            video(pointer(&context), segments.as_ptr(), 2, 7, 0, 0, 0, 0, 0),
            -1
        );
        assert_eq!(
            video(pointer(&context), std::ptr::null(), 0, 0, 0, 0, 0, 0, 0),
            -1
        );
        assert_eq!(
            video(
                pointer(&context),
                segments.as_ptr(),
                MAX_SEGMENTS + 1,
                6,
                0,
                0,
                0,
                0,
                0
            ),
            -1
        );
        assert_eq!(
            video(
                pointer(&context),
                segments.as_ptr(),
                2,
                MAX_AU + 1,
                0,
                0,
                0,
                0,
                0
            ),
            -1
        );
        let invalid = [Segment {
            data: std::ptr::null(),
            length: 1,
        }];
        assert_eq!(
            video(pointer(&context), invalid.as_ptr(), 1, 1, 0, 0, 0, 0, 0),
            -1
        );
        assert_eq!(context.counters.video_submitted.load(Ordering::Relaxed), 1);
        assert_eq!(context.counters.video_rejected.load(Ordering::Relaxed), 5);
    }
    #[test]
    fn callback_panics_are_contained_and_decoder_backpressure_requests_idr() {
        let (panicking, _, _) = context(Box::new(|_, _| panic!("synthetic decoder failure")));
        let bytes = [1u8];
        let segment = [Segment {
            data: bytes.as_ptr(),
            length: 1,
        }];
        assert_eq!(
            video(pointer(&panicking), segment.as_ptr(), 1, 1, 0, 0, 0, 0, 0),
            -1
        );
        assert_eq!(
            panicking.counters.callback_panics.load(Ordering::Relaxed),
            1
        );
        let (full, _, _) = context(Box::new(|_, _| false));
        assert_eq!(
            video(pointer(&full), segment.as_ptr(), 1, 1, 0, 0, 0, 0, 0),
            -1
        );
        assert_eq!(full.counters.video_rejected.load(Ordering::Relaxed), 1);
    }
    #[test]
    fn unsupported_audio_is_rejected_and_termination_survives_a_full_ui_event_queue() {
        let (context, events, ended) = context(Box::new(|_, _| true));
        let mapping = [0u8, 1];
        assert_eq!(
            setup_audio(pointer(&context), 48000, 2, 1, 1, 240, mapping.as_ptr()),
            0
        );
        assert_eq!(
            setup_audio(pointer(&context), 48000, 6, 4, 2, 240, mapping.as_ptr()),
            -1
        );
        audio(pointer(&context), std::ptr::null(), 0);
        assert_eq!(
            context.counters.audio_concealments.load(Ordering::Relaxed),
            1
        );
        audio(pointer(&context), std::ptr::null(), 1);
        assert_eq!(context.counters.audio_rejected.load(Ordering::Relaxed), 1);
        for _ in 0..10 {
            event(pointer(&context), 5, 0, 0, 0);
        }
        event(pointer(&context), 4, -1, 0, 0);
        assert_eq!(events.len(), 2);
        assert!(context.counters.event_overflow.load(Ordering::Relaxed) >= 9);
        assert!(
            ended.try_recv().is_ok(),
            "owner cleanup cannot depend on UI event capacity"
        );
        assert!(
            !Controller { token: 0 }.send(0, [0; 2], [0; 4]),
            "no owned live session means no native input call"
        );
    }
    #[test]
    fn preparation_failure_finishes_without_starting_transport_or_exposing_secrets() {
        let mut session = Session::spawn(
            |_| Err("sensitive preparation detail".into()),
            Box::new(|_, _| true),
            Box::new(SilentAudio),
        )
        .unwrap();
        assert_eq!(
            session.events.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::Failed
        );
        session.join();
        assert!(session.is_finished());
        assert!(
            session
                .events
                .try_iter()
                .all(|event| !format!("{event:?}").contains("sensitive"))
        );
    }
    #[test]
    fn pinned_native_transport_and_bridge_layout_link_without_starting_network_activity() {
        assert!(super::transport_available());
    }
}
