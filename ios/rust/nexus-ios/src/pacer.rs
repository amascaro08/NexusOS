// NexusOS for iPhone and iPad
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! Frame pacing for the Swift display layer.
//!
//! The display layer shows every access unit as soon as it is decoded, so Wi-Fi arrival
//! jitter (two frames together, then a gap) shows up as uneven motion. With pacing on,
//! each picture is released at its sender time (RTP timestamp) plus the stream's usual
//! delay plus a small cushion that grows only as far as recent arrivals need it, so
//! frames that arrive in bunches leave evenly spaced.
//!
//! These are compressed pictures that later pictures reference, so nothing is ever
//! dropped here: a backlog is released at once instead, and a late frame goes straight
//! through. Off ([`Smoothness::Off`]) is the old path, untouched.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

/// How much delay the pacer may add to even out arrivals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Smoothness {
    /// No pacing: every frame goes to the display layer the moment it is complete.
    Off,
    /// Up to about one frame of cushion.
    #[default]
    Balanced,
    /// Enough cushion to ride out short Wi-Fi pauses (up to about 120 ms).
    Smooth,
}

impl Smoothness {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "off" | "latency" | "lowest" => Some(Self::Off),
            "balanced" => Some(Self::Balanced),
            "smooth" | "smoothest" => Some(Self::Smooth),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Balanced => "balanced",
            Self::Smooth => "smooth",
        }
    }

    /// The largest cushion (ms) this setting may add on top of the stream's base delay.
    pub fn max_cushion_ms(self) -> f64 {
        match self {
            Self::Off => 0.0,
            Self::Balanced => 17.0,
            Self::Smooth => 120.0,
        }
    }

    /// Recent arrivals (frames) the cushion is measured over.
    fn window(self) -> usize {
        match self {
            Self::Smooth => SMOOTH_WINDOW,
            _ => WINDOW,
        }
    }

    /// The share of those arrivals the cushion covers. Smoothest covers all of them,
    /// because a pause once a second is only about one frame in sixty.
    fn quantile(self) -> f64 {
        match self {
            Self::Smooth => 1.0,
            _ => CUSHION_QUANTILE,
        }
    }

    /// More frames than this waiting means the schedule is wrong: release them all.
    /// Smoothest holds up to a tenth of a second of pictures on purpose.
    fn max_queued(self) -> usize {
        match self {
            Self::Smooth => 12,
            _ => MAX_QUEUED,
        }
    }
}

/// RTP video clock rate.
const TICKS_PER_MS: f64 = 90.0;
/// Arrival history kept for the base delay and the cushion (about two seconds at 60 fps).
const WINDOW: usize = 120;
/// Smoothest's history: about five seconds, so pauses a second or more apart all count.
const SMOOTH_WINDOW: usize = 300;
/// An arrival gap this long between pictures counts as a pause in the summary.
const PAUSE_MS: f64 = 50.0;
/// Samples needed before the cushion is trusted; until then frames go straight through.
const WARMUP: usize = 12;
/// A timestamp jump or an arrival pause beyond these starts the timing afresh.
const MAX_MEDIA_STEP_MS: f64 = 1000.0;
const IDLE_RESET_MS: f64 = 500.0;
/// More frames than this waiting means the schedule is wrong: release them all.
const MAX_QUEUED: usize = 4;
/// The share of recent arrivals the cushion covers.
const CUSHION_QUANTILE: f64 = 0.95;

struct Item<T> {
    due_ms: f64,
    value: T,
}

/// The pacing schedule: pure timing, no threads (unit-tested).
pub struct Pacer<T> {
    smoothness: Smoothness,
    last_rtp: Option<u32>,
    media_ms: f64,
    last_arrival_ms: Option<f64>,
    /// Arrival time minus sender time for recent frames (ms).
    offsets: VecDeque<f64>,
    scratch: Vec<f64>,
    queue: VecDeque<Item<T>>,
    last_due_ms: f64,
    /// Frames released later than they arrived, and the delay they were given (ms).
    pub paced: u64,
    pub added_ms_sum: f64,
    pub added_ms_max: f64,
    pub flushed: u64,
    /// Arrival pauses longer than [`PAUSE_MS`] since the last summary, the longest,
    /// and the time between the first and the last (for how regular they are).
    pub pauses: u64,
    pub pause_max_ms: f64,
    pause_first_ms: Option<f64>,
    pause_last_ms: f64,
    last_seen_ms: Option<f64>,
}

impl<T> Default for Pacer<T> {
    fn default() -> Self {
        Self {
            smoothness: Smoothness::default(),
            last_rtp: None,
            media_ms: 0.0,
            last_arrival_ms: None,
            offsets: VecDeque::with_capacity(SMOOTH_WINDOW),
            scratch: Vec::with_capacity(SMOOTH_WINDOW),
            queue: VecDeque::new(),
            last_due_ms: f64::MIN,
            paced: 0,
            added_ms_sum: 0.0,
            added_ms_max: 0.0,
            flushed: 0,
            pauses: 0,
            pause_max_ms: 0.0,
            pause_first_ms: None,
            pause_last_ms: 0.0,
            last_seen_ms: None,
        }
    }
}

impl<T> Pacer<T> {
    pub fn smoothness(&self) -> Smoothness {
        self.smoothness
    }

    /// A new setting keeps queued frames (they go out on their schedule or sooner)
    /// but restarts the timing history.
    pub fn set_smoothness(&mut self, smoothness: Smoothness) {
        if smoothness != self.smoothness {
            self.smoothness = smoothness;
            self.restart_timing();
            if smoothness == Smoothness::Off {
                for item in &mut self.queue {
                    item.due_ms = f64::MIN;
                }
            }
        }
    }

    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    /// The stream restarts: forget queued frames and timing.
    pub fn reset(&mut self) -> usize {
        let dropped = self.queue.len();
        self.queue.clear();
        self.restart_timing();
        dropped
    }

    fn restart_timing(&mut self) {
        self.last_rtp = None;
        self.media_ms = 0.0;
        self.last_arrival_ms = None;
        self.offsets.clear();
        self.last_due_ms = f64::MIN;
    }

    /// One access unit arrived at `now_ms`. `rtp` is its sender timestamp; `None` for
    /// data with no picture timing (parameter sets on their own), which keeps its place
    /// in line but is otherwise due at once.
    pub fn push(&mut self, now_ms: f64, rtp: Option<u32>, value: T) {
        if rtp.is_some() {
            self.note_arrival(now_ms);
        }
        let due_ms = match (self.smoothness, rtp) {
            (Smoothness::Off, _) | (_, None) => now_ms,
            (smoothness, Some(rtp)) => self.schedule(now_ms, rtp, smoothness),
        };
        // First in, first out: a picture never overtakes an earlier one.
        let due_ms = due_ms.max(self.last_due_ms);
        self.last_due_ms = due_ms;
        let added = due_ms - now_ms;
        if added > 0.5 {
            self.paced += 1;
            self.added_ms_sum += added;
            self.added_ms_max = self.added_ms_max.max(added);
        }
        self.queue.push_back(Item { due_ms, value });
        if self.queue.len() > self.smoothness.max_queued() {
            // Something is off (a stall, a clock jump): never let pictures pile up.
            self.flushed += 1;
            for item in &mut self.queue {
                item.due_ms = now_ms;
            }
            self.last_due_ms = now_ms;
            self.restart_timing();
        }
    }

    fn note_arrival(&mut self, now_ms: f64) {
        if let Some(last) = self.last_seen_ms {
            let gap = now_ms - last;
            if gap > PAUSE_MS && gap <= IDLE_RESET_MS {
                self.pauses += 1;
                self.pause_max_ms = self.pause_max_ms.max(gap);
                self.pause_first_ms.get_or_insert(now_ms);
                self.pause_last_ms = now_ms;
            }
        }
        self.last_seen_ms = Some(now_ms);
    }

    /// Average time between arrival pauses since the last summary, when there were two
    /// or more (about 1000 means once a second).
    pub fn pause_every_ms(&self) -> Option<f64> {
        let first = self.pause_first_ms?;
        (self.pauses >= 2).then(|| (self.pause_last_ms - first) / (self.pauses - 1) as f64)
    }

    /// Clears the counters the summary reports.
    pub fn clear_summary(&mut self) {
        self.paced = 0;
        self.added_ms_sum = 0.0;
        self.added_ms_max = 0.0;
        self.flushed = 0;
        self.pauses = 0;
        self.pause_max_ms = 0.0;
        self.pause_first_ms = None;
        self.pause_last_ms = 0.0;
    }

    fn schedule(&mut self, now_ms: f64, rtp: u32, smoothness: Smoothness) -> f64 {
        let fresh = match (self.last_rtp, self.last_arrival_ms) {
            (Some(last_rtp), Some(last_arrival)) => {
                let step = f64::from(rtp.wrapping_sub(last_rtp) as i32) / TICKS_PER_MS;
                if step <= 0.0 || step > MAX_MEDIA_STEP_MS || now_ms - last_arrival > IDLE_RESET_MS
                {
                    true
                } else {
                    self.media_ms += step;
                    false
                }
            }
            _ => true,
        };
        if fresh {
            self.offsets.clear();
            self.media_ms = 0.0;
        }
        self.last_rtp = Some(rtp);
        self.last_arrival_ms = Some(now_ms);

        let offset = now_ms - self.media_ms;
        while self.offsets.len() >= smoothness.window() {
            self.offsets.pop_front();
        }
        self.offsets.push_back(offset);
        if self.offsets.len() < WARMUP {
            return now_ms;
        }

        // The earliest a frame has arrived recently is the stream's base delay; how much
        // later than that most frames arrive is the cushion that evens them out.
        let base = self.offsets.iter().copied().fold(f64::INFINITY, f64::min);
        self.scratch.clear();
        self.scratch.extend(self.offsets.iter().map(|o| o - base));
        self.scratch.sort_by(f64::total_cmp);
        let index = ((self.scratch.len() - 1) as f64 * smoothness.quantile()).round() as usize;
        let cushion = self.scratch[index].clamp(0.0, smoothness.max_cushion_ms());
        let due = self.media_ms + base + cushion;
        // Late (or the cushion shrank): show it now. Never hold beyond the setting's cap.
        due.clamp(now_ms, now_ms + smoothness.max_cushion_ms())
    }

    /// Takes the next frame due by `now_ms`, if any.
    pub fn pop_due(&mut self, now_ms: f64) -> Option<T> {
        // Half a millisecond early is close enough; it saves a needless wake-up.
        if self
            .queue
            .front()
            .is_some_and(|item| item.due_ms <= now_ms + 0.5)
        {
            self.queue.pop_front().map(|item| item.value)
        } else {
            None
        }
    }

    /// When the next queued frame is due.
    pub fn next_due_ms(&self) -> Option<f64> {
        self.queue.front().map(|item| item.due_ms)
    }
}

// ---------------------------------------------------------------------------- thread

/// Hands access units to the host, paced by [`Pacer`] on a thread of its own.
///
/// With pacing off and nothing queued, a frame is delivered on the caller's thread
/// exactly as before; otherwise it is copied once and released by the pacing thread.
#[derive(Clone)]
pub struct FramePacing {
    shared: Arc<Shared>,
}

type Deliver = Box<dyn Fn(&[u8]) + Send + Sync>;

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    deliver: Deliver,
    epoch: Instant,
}

struct State {
    pacer: Pacer<Vec<u8>>,
    /// The pacing thread has taken a frame and is handing it over right now.
    delivering: bool,
    thread_started: bool,
    stop: bool,
    spare: Vec<Vec<u8>>,
    last_summary_ms: f64,
    /// Pictures since the last summary, and how many were far smaller than usual. A
    /// 30 fps game in a 60 fps stream shows up as about half small (repeated) frames.
    frames: u64,
    small_frames: u64,
    size_avg: f64,
}

impl State {
    fn note_size(&mut self, len: usize) {
        let len = len as f64;
        self.frames += 1;
        if self.size_avg > 0.0 && len < self.size_avg * SMALL_FRAME_SHARE {
            self.small_frames += 1;
        } else {
            // Track the size of ordinary pictures only, so repeats don't drag it down.
            self.size_avg = if self.size_avg == 0.0 {
                len
            } else {
                self.size_avg + (len - self.size_avg) / 32.0
            };
        }
    }
}

/// A picture under this share of the usual size counts as a small (likely repeated) one.
const SMALL_FRAME_SHARE: f64 = 0.15;

/// Pacing summary in the log at most this often.
const SUMMARY_EVERY_MS: f64 = 10_000.0;
const MAX_SPARE: usize = 8;

impl FramePacing {
    pub fn new(deliver: impl Fn(&[u8]) + Send + Sync + 'static) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    pacer: Pacer::default(),
                    delivering: false,
                    thread_started: false,
                    stop: false,
                    spare: Vec::new(),
                    last_summary_ms: 0.0,
                    frames: 0,
                    small_frames: 0,
                    size_avg: 0.0,
                }),
                wake: Condvar::new(),
                deliver: Box::new(deliver),
                epoch: Instant::now(),
            }),
        }
    }

    fn now_ms(&self) -> f64 {
        self.shared.epoch.elapsed().as_secs_f64() * 1000.0
    }

    pub fn set_smoothness(&self, smoothness: Smoothness) {
        let mut state = self.shared.state.lock();
        if state.pacer.smoothness() != smoothness {
            tracing::info!(target: "Video", smoothness = smoothness.id(), "frame pacing");
            state.pacer.set_smoothness(smoothness);
            self.shared.wake.notify_one();
        }
    }

    /// One access unit; `rtp` is its sender timestamp (`None` for parameter sets alone).
    pub fn submit(&self, au: &[u8], rtp: Option<u32>) {
        let now = self.now_ms();
        let mut state = self.shared.state.lock();
        if state.stop {
            return;
        }
        if rtp.is_some() {
            state.note_size(au.len());
        }
        if state.pacer.smoothness() == Smoothness::Off
            && state.pacer.queued() == 0
            && !state.delivering
        {
            drop(state);
            (self.shared.deliver)(au);
            return;
        }
        let mut copy = state.spare.pop().unwrap_or_default();
        copy.clear();
        copy.extend_from_slice(au);
        state.pacer.push(now, rtp, copy);
        if !state.thread_started {
            state.thread_started = true;
            let shared = Arc::clone(&self.shared);
            let spawned = std::thread::Builder::new()
                .name("nexus-ios-pacing".into())
                .spawn(move || run(&shared));
            if let Err(error) = spawned {
                // Without the thread, pacing cannot work: fall back to the direct path.
                tracing::warn!(target: "Video", %error, "frame pacing thread failed; pacing off");
                state.pacer.set_smoothness(Smoothness::Off);
                let queued: Vec<Vec<u8>> =
                    std::iter::from_fn(|| state.pacer.pop_due(f64::MAX)).collect();
                drop(state);
                for au in queued {
                    (self.shared.deliver)(&au);
                }
                return;
            }
        }
        self.shared.wake.notify_one();
    }

    /// The stream restarts: queued pictures belong to the old one.
    pub fn reset(&self) {
        let mut state = self.shared.state.lock();
        state.pacer.reset();
    }

    /// Stops the pacing thread (the core is going away) and waits for a frame that is
    /// being handed over, so the host is never called after this returns.
    pub fn shutdown(&self) {
        let mut state = self.shared.state.lock();
        state.stop = true;
        state.pacer.reset();
        self.shared.wake.notify_all();
        while state.delivering {
            self.shared
                .wake
                .wait_for(&mut state, Duration::from_millis(5));
        }
    }
}

fn run(shared: &Shared) {
    raise_thread_priority();
    let now_ms = || shared.epoch.elapsed().as_secs_f64() * 1000.0;
    let mut state = shared.state.lock();
    loop {
        if state.stop {
            return;
        }
        let now = now_ms();
        if let Some(au) = state.pacer.pop_due(now) {
            state.delivering = true;
            drop(state);
            (shared.deliver)(&au);
            state = shared.state.lock();
            state.delivering = false;
            if state.stop {
                shared.wake.notify_all();
            }
            if state.spare.len() < MAX_SPARE {
                state.spare.push(au);
            }
            continue;
        }
        if now - state.last_summary_ms >= SUMMARY_EVERY_MS {
            state.last_summary_ms = now;
            let state = &mut *state;
            let pacer = &mut state.pacer;
            if pacer.paced > 0 || pacer.flushed > 0 || pacer.pauses > 0 {
                let every = pacer.pause_every_ms().map_or(0.0, f64::round);
                tracing::info!(
                    target: "Video",
                    smoothness = pacer.smoothness().id(),
                    frames_paced = pacer.paced,
                    added_avg_ms = format_args!("{:.1}", pacer.added_ms_sum / pacer.paced.max(1) as f64),
                    added_max_ms = format_args!("{:.1}", pacer.added_ms_max),
                    backlog_flushes = pacer.flushed,
                    arrival_pauses = pacer.pauses,
                    pause_max_ms = format_args!("{:.0}", pacer.pause_max_ms),
                    pause_every_ms = every,
                    small_frames = state.small_frames,
                    frames = state.frames,
                    "frame pacing summary"
                );
                pacer.clear_summary();
            }
            state.small_frames = 0;
            state.frames = 0;
        }
        match state.pacer.next_due_ms() {
            Some(due) => {
                let wait = Duration::from_secs_f64(((due - now).max(0.0) / 1000.0).min(1.0));
                shared.wake.wait_for(&mut state, wait);
            }
            None => {
                shared.wake.wait_for(&mut state, Duration::from_secs(1));
            }
        }
    }
}

/// Frame release is display work: run it at the same priority as the video queue.
fn raise_thread_priority() {
    #[cfg(target_vendor = "apple")]
    // SAFETY: changes only the calling thread's scheduling class.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME_TICKS: u32 = 1500; // 60 fps at 90 kHz

    #[test]
    fn off_releases_everything_at_once() {
        let mut p = Pacer::default();
        p.set_smoothness(Smoothness::Off);
        for i in 0..30u32 {
            p.push(f64::from(i) * 16.0, Some(i * FRAME_TICKS), i);
            assert_eq!(p.pop_due(f64::from(i) * 16.0), Some(i));
        }
        assert_eq!(p.paced, 0);
    }

    #[test]
    fn steady_arrivals_add_almost_no_delay() {
        let mut p = Pacer::default();
        for i in 0..200u32 {
            let now = f64::from(i) * 1000.0 / 60.0 + 5.0;
            p.push(now, Some(i * FRAME_TICKS), i);
            assert_eq!(p.pop_due(now), Some(i), "frame {i} held on a steady stream");
        }
    }

    #[test]
    fn bunched_arrivals_leave_evenly_spaced() {
        // Wi-Fi style: every other frame arrives 12 ms late, so pairs arrive together.
        let mut p = Pacer::default();
        let mut arrivals: Vec<(f64, u32)> = (0..240u32)
            .map(|i| {
                let ideal = f64::from(i) * 1000.0 / 60.0;
                let late = if i % 2 == 1 { 0.0 } else { 12.0 };
                (ideal + late, i)
            })
            .collect();
        arrivals.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Vec::new();
        let mut t = 0.0;
        let mut next = 0;
        while t < 4100.0 {
            while next < arrivals.len() && arrivals[next].0 <= t {
                let (_, i) = arrivals[next];
                p.push(t, Some(i * FRAME_TICKS), i);
                next += 1;
            }
            while let Some(v) = p.pop_due(t) {
                out.push((t, v));
            }
            t += 0.25;
        }
        // In order, nothing lost.
        assert_eq!(
            out.iter().map(|o| o.1).collect::<Vec<_>>(),
            (0..240).collect::<Vec<_>>()
        );
        // After warm-up the spacing is even: every gap within 2 ms of 16.7 ms.
        let gaps: Vec<f64> = out[40..].windows(2).map(|w| w[1].0 - w[0].0).collect();
        for gap in gaps {
            assert!((gap - 16.67).abs() < 2.0, "uneven gap {gap}");
        }
        assert!(p.added_ms_max <= Smoothness::Balanced.max_cushion_ms() + 0.01);
    }

    /// Runs `arrivals` (time, frame) through a pacer on a 0.25 ms clock and returns the
    /// release times in order.
    fn simulate(p: &mut Pacer<u32>, mut arrivals: Vec<(f64, u32)>, until: f64) -> Vec<(f64, u32)> {
        arrivals.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Vec::new();
        let mut t = 0.0;
        let mut next = 0;
        while t < until {
            while next < arrivals.len() && arrivals[next].0 <= t {
                let (_, i) = arrivals[next];
                p.push(t, Some(i * FRAME_TICKS), i);
                next += 1;
            }
            while let Some(v) = p.pop_due(t) {
                out.push((t, v));
            }
            t += 0.25;
        }
        out
    }

    /// 60 fps where the network stops for 100 ms once a second, then delivers what it
    /// held all at once (what the 0.6.2 log shows on the iPad).
    fn pause_every_second(frames: u32) -> Vec<(f64, u32)> {
        (0..frames)
            .map(|i| {
                let ideal = f64::from(i) * 1000.0 / 60.0 + 3.0;
                let in_second = ideal % 1000.0;
                let second = (ideal / 1000.0).floor() * 1000.0;
                // Frames due in [500, 600) of each second all arrive at 600.
                if (500.0..600.0).contains(&in_second) {
                    (second + 600.0, i)
                } else {
                    (ideal, i)
                }
            })
            .collect()
    }

    #[test]
    fn smoothest_rides_out_a_pause_once_a_second() {
        let mut p = Pacer::default();
        p.set_smoothness(Smoothness::Smooth);
        let out = simulate(&mut p, pause_every_second(600), 10_500.0);
        assert_eq!(
            out.iter().map(|o| o.1).collect::<Vec<_>>(),
            (0..600).collect::<Vec<_>>()
        );
        // Once a pause has been seen (after the first second) motion stays even.
        let settled: Vec<&(f64, u32)> = out.iter().filter(|o| o.0 > 1700.0).collect();
        for w in settled.windows(2) {
            let gap = w[1].0 - w[0].0;
            assert!((gap - 16.67).abs() < 2.0, "uneven gap {gap} at {}", w[1].0);
        }
        assert!(p.added_ms_max <= Smoothness::Smooth.max_cushion_ms() + 0.01);
    }

    #[test]
    fn balanced_cannot_hide_a_long_pause_but_counts_it() {
        let mut p = Pacer::default();
        let out = simulate(&mut p, pause_every_second(600), 10_500.0);
        let longest = out
            .windows(2)
            .filter(|w| w[0].0 > 1700.0)
            .map(|w| w[1].0 - w[0].0)
            .fold(0.0, f64::max);
        assert!(
            longest > 60.0,
            "balanced should still show the pause ({longest})"
        );
        // Nine full pauses after the first second, about a second apart.
        assert!(p.pauses >= 9, "pauses {}", p.pauses);
        assert!(p.pause_max_ms >= 95.0);
        let every = p.pause_every_ms().unwrap();
        assert!((every - 1000.0).abs() < 20.0, "pause every {every}");
        p.clear_summary();
        assert_eq!(p.pauses, 0);
        assert_eq!(p.pause_every_ms(), None);
    }

    #[test]
    fn repeated_frames_are_counted_as_small() {
        let mut state = State {
            pacer: Pacer::default(),
            delivering: false,
            thread_started: false,
            stop: false,
            spare: Vec::new(),
            last_summary_ms: 0.0,
            frames: 0,
            small_frames: 0,
            size_avg: 0.0,
        };
        // A 30 fps game in a 60 fps stream: a real picture, then a tiny repeat.
        for i in 0..120 {
            state.note_size(if i % 2 == 0 { 40_000 } else { 300 });
        }
        assert_eq!(state.frames, 120);
        assert_eq!(state.small_frames, 60);
        // Ordinary size variation is not mistaken for repeats.
        state.frames = 0;
        state.small_frames = 0;
        for i in 0..120 {
            state.note_size(30_000 + (i % 7) * 4_000);
        }
        assert_eq!(state.small_frames, 0);
    }

    #[test]
    fn a_late_frame_goes_straight_through_and_holds_nothing_back() {
        let mut p = Pacer::default();
        for i in 0..60u32 {
            let now = f64::from(i) * 1000.0 / 60.0;
            p.push(now, Some(i * FRAME_TICKS), i);
            assert_eq!(p.pop_due(now), Some(i));
        }
        // Frame 60 arrives 80 ms late: no waiting on top of that.
        let now = 60.0 * 1000.0 / 60.0 + 80.0;
        p.push(now, Some(60 * FRAME_TICKS), 60);
        assert_eq!(p.pop_due(now), Some(60));
    }

    #[test]
    fn cushion_never_exceeds_the_setting() {
        for smoothness in [Smoothness::Balanced, Smoothness::Smooth] {
            let mut p = Pacer::default();
            p.set_smoothness(smoothness);
            for i in 0..300u32 {
                // Very noisy arrivals: 0 to 60 ms late.
                let now = f64::from(i) * 1000.0 / 60.0 + f64::from((i * 37) % 61);
                p.push(now, Some(i * FRAME_TICKS), i);
                if let Some(due) = p.next_due_ms() {
                    assert!(due <= now + smoothness.max_cushion_ms() + 0.01);
                }
                while p.pop_due(now + 100.0).is_some() {}
            }
            assert!(p.added_ms_max <= smoothness.max_cushion_ms() + 0.01);
        }
    }

    #[test]
    fn a_backlog_is_released_at_once_and_order_is_kept() {
        let mut p = Pacer::default();
        p.set_smoothness(Smoothness::Smooth);
        for i in 0..40u32 {
            let now = f64::from(i) * 1000.0 / 60.0 + f64::from(i % 3) * 20.0;
            p.push(now, Some(i * FRAME_TICKS), i);
            while p.pop_due(now + 200.0).is_some() {}
        }
        // Nobody drains for a while: more frames pile up than Smoothest ever holds.
        let now = 2000.0;
        let extra = Smoothness::Smooth.max_queued() as u32 + 1;
        for i in 40..40 + extra {
            p.push(now, Some(i * FRAME_TICKS), i);
        }
        assert_eq!(p.flushed, 1);
        let released: Vec<u32> = std::iter::from_fn(|| p.pop_due(now)).collect();
        assert_eq!(released, (40..40 + extra).collect::<Vec<_>>());
    }

    #[test]
    fn timestamp_wrap_and_parameter_sets_keep_order() {
        let mut p = Pacer::default();
        let start = u32::MAX - 20 * FRAME_TICKS;
        let mut expected = Vec::new();
        let mut out = Vec::new();
        for i in 0..60u32 {
            let now = f64::from(i) * 1000.0 / 60.0 + if i % 2 == 0 { 8.0 } else { 0.0 };
            if i == 30 {
                p.push(now, None, 1000);
                expected.push(1000);
            }
            p.push(now, Some(start.wrapping_add(i * FRAME_TICKS)), i);
            expected.push(i);
            while let Some(v) = p.pop_due(now) {
                out.push(v);
            }
        }
        out.extend(std::iter::from_fn(|| p.pop_due(f64::MAX)));
        assert_eq!(out, expected);
    }

    #[test]
    fn a_pause_restarts_the_timing() {
        let mut p = Pacer::default();
        for i in 0..60u32 {
            let now = f64::from(i) * 1000.0 / 60.0;
            p.push(now, Some(i * FRAME_TICKS), i);
            while p.pop_due(now + 50.0).is_some() {}
        }
        // Two seconds of nothing (a menu, a stall), then a keyframe with a new timeline.
        let now = 3000.0;
        p.push(now, Some(7), 99);
        assert_eq!(p.pop_due(now), Some(99));
    }

    #[test]
    fn switching_off_releases_queued_frames() {
        let mut p = Pacer::default();
        p.set_smoothness(Smoothness::Smooth);
        for i in 0..30u32 {
            let now = f64::from(i) * 1000.0 / 60.0 + f64::from(i % 2) * 30.0;
            p.push(now, Some(i * FRAME_TICKS), i);
        }
        let queued = p.queued();
        assert!(queued > 0);
        p.set_smoothness(Smoothness::Off);
        let released: Vec<u32> = std::iter::from_fn(|| p.pop_due(0.0)).collect();
        assert_eq!(released.len(), queued);
        assert_eq!(p.queued(), 0);
    }

    #[test]
    fn parse_round_trips() {
        for s in [Smoothness::Off, Smoothness::Balanced, Smoothness::Smooth] {
            assert_eq!(Smoothness::parse(s.id()), Some(s));
        }
        assert_eq!(Smoothness::parse("nope"), None);
    }

    #[test]
    fn the_thread_delivers_every_frame_in_order() {
        let seen = Arc::new(Mutex::new(Vec::<u8>::new()));
        let pacing = {
            let seen = Arc::clone(&seen);
            FramePacing::new(move |au: &[u8]| seen.lock().push(au[0]))
        };
        pacing.set_smoothness(Smoothness::Smooth);
        for i in 0..40u8 {
            pacing.submit(&[i], Some(u32::from(i) * FRAME_TICKS));
            if i % 2 == 0 {
                std::thread::sleep(Duration::from_millis(4));
            } else {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        pacing.set_smoothness(Smoothness::Off);
        for i in 40..50u8 {
            pacing.submit(&[i], Some(u32::from(i) * FRAME_TICKS));
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while seen.lock().len() < 50 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        pacing.shutdown();
        assert_eq!(*seen.lock(), (0..50).collect::<Vec<u8>>());
    }
}
