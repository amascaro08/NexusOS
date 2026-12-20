// NexusOS — GPL-3.0-only.
//! Real wgpu surface configuration and UI queue boundaries. These are not
//! compositor presentation/scanout feedback or uniquely displayed video frames.
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    AutoNoVsync,
    AutoVsync,
    Fifo,
    FifoRelaxed,
    Mailbox,
    Immediate,
}
impl From<wgpu::PresentMode> for Mode {
    fn from(mode: wgpu::PresentMode) -> Self {
        match mode {
            wgpu::PresentMode::AutoNoVsync => Self::AutoNoVsync,
            wgpu::PresentMode::AutoVsync => Self::AutoVsync,
            wgpu::PresentMode::Fifo => Self::Fifo,
            wgpu::PresentMode::FifoRelaxed => Self::FifoRelaxed,
            wgpu::PresentMode::Mailbox => Self::Mailbox,
            wgpu::PresentMode::Immediate => Self::Immediate,
        }
    }
}
fn bit(mode: wgpu::PresentMode) -> u8 {
    1 << Mode::from(mode) as u8
}
pub fn resolve(requested: wgpu::PresentMode, supported: &[wgpu::PresentMode]) -> wgpu::PresentMode {
    use wgpu::PresentMode::*;
    let preference: &[wgpu::PresentMode] = match requested {
        AutoNoVsync => &[Immediate, Mailbox, Fifo],
        AutoVsync => &[FifoRelaxed, Fifo],
        _ if supported.contains(&requested) => return requested,
        _ => &[Fifo],
    };
    preference
        .iter()
        .copied()
        .find(|mode| supported.contains(mode))
        .unwrap_or(Fifo)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    pub requested: Option<Mode>,
    pub configured: Option<Mode>,
    /// Bits correspond to Mode variants. Auto modes are requests, not capability bits.
    pub supported_mask: u8,
    pub configured_frame_latency: Option<u32>,
    pub ui_queue_submissions: u64,
    pub ui_present_requests: u64,
    pub ui_submission_fps: Option<f64>,
    pub ui_present_request_fps: Option<f64>,
    pub max_submit_interval_ms: Option<f64>,
    pub max_present_request_interval_ms: Option<f64>,
    pub max_cpu_submit_ms: f64,
    pub max_cpu_present_request_ms: f64,
    /// Never inferred from queue submissions or present requests.
    pub actual_presented_fps: Option<f64>,
}
#[derive(Default)]
struct Boundary {
    count: AtomicU64,
    last_us: AtomicU64,
    max_gap_us: AtomicU64,
    max_cpu_us: AtomicU64,
    /// Like the two above, but cleared by each [`Monitor::take_window`].
    window_gap_us: AtomicU64,
    window_cpu_us: AtomicU64,
}

/// UI frames submitted since the previous [`Monitor::take_window`] call. Queue
/// submissions, not what the compositor showed.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Window {
    pub frames: u64,
    pub max_gap_ms: f64,
    pub max_cpu_ms: f64,
}
impl Boundary {
    fn record(&self, now_us: u64, cpu_seconds: f32) {
        let previous = self.last_us.swap(now_us, Ordering::Relaxed);
        let count = self.count.fetch_add(1, Ordering::Relaxed);
        if count > 0 {
            let gap = now_us.saturating_sub(previous);
            self.max_gap_us.fetch_max(gap, Ordering::Relaxed);
            self.window_gap_us.fetch_max(gap, Ordering::Relaxed);
        }
        if cpu_seconds.is_finite() && cpu_seconds >= 0.0 {
            let cpu = (f64::from(cpu_seconds) * 1_000_000.0) as u64;
            self.max_cpu_us.fetch_max(cpu, Ordering::Relaxed);
            self.window_cpu_us.fetch_max(cpu, Ordering::Relaxed);
        }
    }
}
struct Aggregate {
    at: Instant,
    snapshot: Snapshot,
}
pub struct Monitor {
    origin: Instant,
    aggregate: Mutex<Aggregate>,
    submits: Boundary,
    presents: Boundary,
    gate: Gate,
}

/// While a stream plays, the window presents once per new video frame (and at least
/// every [`Gate::UI_INTERVAL_US`], so overlays and menus still move), the way iOS shows
/// each frame once through its display layer. Everything else asks egui for repaints far
/// more often (200 to 370 a second on the Ally), and each extra present can wait on the
/// compositor.
#[derive(Default)]
struct Gate {
    on: AtomicBool,
    /// A stream plays under an open menu or guide: present at most [`Gate::OVERLAY_INTERVAL_US`].
    overlay: AtomicBool,
    video_serial: AtomicU64,
    presented_serial: AtomicU64,
    last_present_us: AtomicU64,
    skipped: AtomicU64,
}

impl Gate {
    const UI_INTERVAL_US: u64 = 33_000;
    /// About 60 a second. An Ally log showed 125 to 332 presents a second with the guide
    /// open over a stream, all of them competing with the video for the GPU.
    const OVERLAY_INTERVAL_US: u64 = 16_000;

    fn allow(&self, now_us: u64) -> bool {
        if !self.on.load(Ordering::Acquire) {
            if self.overlay.load(Ordering::Acquire) {
                let last = self.last_present_us.load(Ordering::Relaxed);
                if now_us.saturating_sub(last) < Self::OVERLAY_INTERVAL_US {
                    self.skipped.fetch_add(1, Ordering::Relaxed);
                    return false;
                }
            }
            return true;
        }
        let video = self.video_serial.load(Ordering::Acquire);
        if video != self.presented_serial.swap(video, Ordering::AcqRel) {
            return true;
        }
        let last = self.last_present_us.load(Ordering::Relaxed);
        if now_us.saturating_sub(last) >= Self::UI_INTERVAL_US {
            return true;
        }
        self.skipped.fetch_add(1, Ordering::Relaxed);
        false
    }
}
impl Default for Monitor {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            origin: now,
            aggregate: Mutex::new(Aggregate {
                at: now,
                snapshot: Snapshot::default(),
            }),
            submits: Boundary::default(),
            presents: Boundary::default(),
            gate: Gate::default(),
        }
    }
}
impl Monitor {
    /// Turns video-paced presenting on (a stream shows video with no overlay open) or off.
    pub fn pace_to_video(&self, on: bool) {
        self.gate.on.store(on, Ordering::Release);
    }

    /// Caps presenting at about 60 a second while a menu or the guide is open over a
    /// playing stream. Video keeps asking for redraws, so the menu stays current.
    pub fn cap_overlay(&self, on: bool) {
        self.gate.overlay.store(on, Ordering::Release);
    }

    /// Called when a decoded video frame is published for display.
    pub fn video_published(&self) {
        self.gate.video_serial.fetch_add(1, Ordering::AcqRel);
    }

    /// Repaint requests skipped by video pacing since start.
    pub fn skipped_presents(&self) -> u64 {
        self.gate.skipped.load(Ordering::Relaxed)
    }

    fn now_us(&self) -> u64 {
        self.origin.elapsed().as_micros().min(u128::from(u64::MAX)) as u64
    }

    /// UI submissions since the last call: count, longest gap between two, and the
    /// longest CPU time one took. `since_count` is the count the last call returned.
    pub fn take_window(&self, since_count: u64) -> (u64, Window) {
        let count = self.submits.count.load(Ordering::Relaxed);
        let window = Window {
            frames: count.saturating_sub(since_count),
            max_gap_ms: self.submits.window_gap_us.swap(0, Ordering::Relaxed) as f64 / 1000.0,
            max_cpu_ms: self.submits.window_cpu_us.swap(0, Ordering::Relaxed) as f64 / 1000.0,
        };
        (count, window)
    }

    pub fn snapshot(&self) -> Snapshot {
        let now = Instant::now();
        let mut aggregate = self.aggregate.lock();
        let elapsed = now.saturating_duration_since(aggregate.at);
        if elapsed >= Duration::from_secs(1) {
            let s = &mut aggregate.snapshot;
            let submitted = self.submits.count.load(Ordering::Relaxed);
            let presented = self.presents.count.load(Ordering::Relaxed);
            s.ui_submission_fps = Some(
                submitted.saturating_sub(s.ui_queue_submissions) as f64 / elapsed.as_secs_f64(),
            );
            s.ui_present_request_fps = Some(
                presented.saturating_sub(s.ui_present_requests) as f64 / elapsed.as_secs_f64(),
            );
            s.ui_queue_submissions = submitted;
            s.ui_present_requests = presented;
            s.max_submit_interval_ms = (submitted > 1)
                .then(|| self.submits.max_gap_us.load(Ordering::Relaxed) as f64 / 1000.0);
            s.max_present_request_interval_ms = (presented > 1)
                .then(|| self.presents.max_gap_us.load(Ordering::Relaxed) as f64 / 1000.0);
            s.max_cpu_submit_ms = self.submits.max_cpu_us.load(Ordering::Relaxed) as f64 / 1000.0;
            s.max_cpu_present_request_ms =
                self.presents.max_cpu_us.load(Ordering::Relaxed) as f64 / 1000.0;
            aggregate.at = now;
        }
        aggregate.snapshot
    }
}
impl egui_wgpu::SurfaceObserver for Monitor {
    fn configure(&self, caps: &wgpu::SurfaceCapabilities, config: &mut wgpu::SurfaceConfiguration) {
        let requested = config.present_mode;
        let supported_mask = caps
            .present_modes
            .iter()
            .fold(0, |mask, mode| mask | bit(*mode));
        config.present_mode = resolve(requested, &caps.present_modes);
        let mut aggregate = self.aggregate.lock();
        aggregate.snapshot.requested = Some(requested.into());
        aggregate.snapshot.supported_mask = supported_mask;
    }
    fn configured(&self, config: &wgpu::SurfaceConfiguration) {
        let mut aggregate = self.aggregate.lock();
        let changed = aggregate.snapshot.configured != Some(config.present_mode.into())
            || aggregate.snapshot.configured_frame_latency
                != Some(config.desired_maximum_frame_latency);
        aggregate.snapshot.configured = Some(config.present_mode.into());
        aggregate.snapshot.configured_frame_latency = Some(config.desired_maximum_frame_latency);
        let snapshot = aggregate.snapshot;
        drop(aggregate);
        if changed {
            tracing::info!(target: "Presentation", requested = ?snapshot.requested,
            configured = ?snapshot.configured, supported = snapshot.supported_mask,
            frame_latency = config.desired_maximum_frame_latency,
            "Configured wgpu surface; compositor/scanout timing unavailable");
        }
    }
    fn submitted(&self, root_viewport: bool, cpu_seconds: f32) {
        if root_viewport {
            self.submits.record(
                self.origin.elapsed().as_micros().min(u128::from(u64::MAX)) as u64,
                cpu_seconds,
            );
        }
    }
    fn present_requested(&self, root_viewport: bool, cpu_seconds: f32) {
        if root_viewport {
            let now = self.now_us();
            self.gate.last_present_us.store(now, Ordering::Relaxed);
            self.presents.record(now, cpu_seconds);
        }
    }
    fn should_present(&self, root_viewport: bool) -> bool {
        !root_viewport || self.gate.allow(self.now_us())
    }
}
pub fn monitor() -> &'static Arc<Monitor> {
    static MONITOR: OnceLock<Arc<Monitor>> = OnceLock::new();
    MONITOR.get_or_init(|| Arc::new(Monitor::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_presents_once_per_video_frame_and_still_updates_the_ui() {
        let gate = Gate::default();
        assert!(gate.allow(0), "off: every repaint presents");
        gate.on.store(true, Ordering::Release);
        gate.last_present_us.store(1_000, Ordering::Relaxed);
        assert!(!gate.allow(2_000), "no new video frame: skip");
        gate.video_serial.fetch_add(1, Ordering::AcqRel);
        assert!(gate.allow(3_000), "a new video frame presents");
        gate.last_present_us.store(3_000, Ordering::Relaxed);
        assert!(!gate.allow(4_000), "the same frame presents once");
        assert!(
            gate.allow(3_000 + Gate::UI_INTERVAL_US),
            "menus still move at 30 fps"
        );
        assert_eq!(gate.skipped.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_menu_over_a_stream_presents_about_sixty_times_a_second() {
        let gate = Gate::default();
        gate.overlay.store(true, Ordering::Release);
        gate.last_present_us.store(10_000, Ordering::Relaxed);
        assert!(!gate.allow(15_000), "5 ms after the last present: skip");
        assert!(gate.allow(10_000 + Gate::OVERLAY_INTERVAL_US));
        gate.overlay.store(false, Ordering::Release);
        assert!(gate.allow(15_000), "no stream: every repaint presents");
        assert_eq!(gate.skipped.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn window_reports_the_longest_gap_since_the_last_take() {
        let monitor = Monitor::default();
        monitor.submits.record(1_000, 0.002);
        monitor.submits.record(17_000, 0.003);
        monitor.submits.record(90_000, 0.001);
        let (count, window) = monitor.take_window(0);
        assert_eq!(count, 3);
        assert_eq!(window.frames, 3);
        assert_eq!(window.max_gap_ms, 73.0);
        assert_eq!(window.max_cpu_ms, 3.0);
        monitor.submits.record(106_000, 0.001);
        let (count, window) = monitor.take_window(count);
        assert_eq!((count, window.frames), (4, 1));
        assert_eq!(window.max_gap_ms, 16.0);
    }
    #[test]
    fn explicit_and_auto_preferences_fall_back_only_to_supported_modes() {
        use wgpu::PresentMode::*;
        for requested in [
            Fifo,
            FifoRelaxed,
            Immediate,
            Mailbox,
            AutoNoVsync,
            AutoVsync,
        ] {
            assert_eq!(resolve(requested, &[Fifo]), Fifo);
        }
        assert_eq!(resolve(AutoNoVsync, &[Fifo, Mailbox]), Mailbox);
        assert_eq!(resolve(AutoNoVsync, &[Fifo, Mailbox, Immediate]), Immediate);
        assert_eq!(resolve(AutoVsync, &[Fifo, FifoRelaxed]), FifoRelaxed);
        assert_eq!(resolve(Mailbox, &[Fifo, Mailbox, Immediate]), Mailbox);
    }
    #[test]
    fn queue_and_present_requests_do_not_become_displayed_video_fps() {
        use egui_wgpu::SurfaceObserver;
        let monitor = Monitor::default();
        monitor.submitted(true, 0.001);
        monitor.present_requested(true, 0.002);
        monitor.submitted(false, 0.003);
        monitor.aggregate.lock().at -= Duration::from_secs(1);
        let s = monitor.snapshot();
        assert_eq!(s.ui_queue_submissions, 1);
        assert_eq!(s.ui_present_requests, 1);
        assert_eq!(s.actual_presented_fps, None);
        assert_eq!(s.configured, None);
        assert!(s.ui_submission_fps.is_some());
    }
}
