//! Bounded callback observations, independent of source-frame identity and display timing.
//! Producers only try_send; aggregation and percentile sorting run on the host thread.
use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const CAPACITY: usize = 256;
const WINDOW: Duration = Duration::from_secs(1);

#[derive(Clone, Copy)]
pub(crate) enum Stage {
    Decoded = 0,
    Paced = 1,
    Published = 2,
}

/// Numeric transport observations copied from a backend-verified input association.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceTrace {
    pub input_id: u64,
    pub generation: u32,
    pub rtp_timestamp: u32,
    pub first_packet_ms: u64,
    pub complete_ms: u64,
    pub emitted_ms: u64,
}
impl From<nexus_media::SourceTiming> for SourceTrace {
    fn from(s: nexus_media::SourceTiming) -> Self {
        Self {
            input_id: s.input_id,
            generation: s.generation,
            rtp_timestamp: s.rtp_timestamp,
            first_packet_ms: s.first_packet_ms,
            complete_ms: s.complete_ms,
            emitted_ms: s.emitted_ms,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageStats {
    pub mapped_outputs: u64,
    pub unmapped_outputs: u64,
    pub last_source: Option<SourceTrace>,
    pub intervals: usize,
    pub avg_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    /// Observed callbacks / elapsed host window. None until a full window elapsed.
    pub fps: Option<f64>,
    /// Time since the last observed callback, not a frame interval or display freeze.
    pub silence_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct OutputStats {
    pub decoded: StageStats,
    /// Only releases by the optional pacer; bypassed frames do not count here.
    pub paced: StageStats,
    pub published: StageStats,
    /// App-lifetime telemetry omissions, not lost video frames.
    pub omitted: u64,
}

struct Event {
    epoch: u64,
    stage: Stage,
    at: Instant,
    source: Option<SourceTrace>,
}

pub(crate) struct OutputTiming {
    tx: Sender<Event>,
    rx: Receiver<Event>,
    omitted: AtomicU64,
    // Only the host locks this. Decode and pacer callbacks never acquire this lock.
    collector: Mutex<Collector>,
}

impl Default for OutputTiming {
    fn default() -> Self {
        let (tx, rx) = crossbeam_channel::bounded(CAPACITY);
        Self {
            tx,
            rx,
            omitted: AtomicU64::new(0),
            collector: Mutex::new(Collector::new(0, Instant::now())),
        }
    }
}

impl OutputTiming {
    #[cfg(test)]
    pub fn record(&self, epoch: u64, stage: Stage) {
        self.record_source(epoch, stage, None);
    }
    pub fn record_source(
        &self,
        epoch: u64,
        stage: Stage,
        source: Option<nexus_media::SourceTiming>,
    ) {
        if self
            .tx
            .try_send(Event {
                epoch,
                stage,
                at: Instant::now(),
                source: source.map(SourceTrace::from),
            })
            .is_err()
        {
            self.omitted.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn snapshot(&self, epoch: u64) -> OutputStats {
        self.snapshot_at(epoch, Instant::now())
    }

    pub(crate) fn snapshot_at(&self, epoch: u64, now: Instant) -> OutputStats {
        let mut c = self.collector.lock();
        if c.epoch != epoch {
            *c = Collector::new(epoch, now);
        }
        // Bounded work even if producers continuously refill the channel.
        for _ in 0..CAPACITY {
            let Ok(event) = self.rx.try_recv() else {
                break;
            };
            c.record(event);
        }
        let mut stats = c.snapshot(now);
        stats.omitted = self.omitted.load(Ordering::Relaxed);
        if now >= c.next_log && stats.decoded.silence_ms.is_some() {
            c.next_log = now + WINDOW * 5;
            tracing::info!(target: "VideoOutputTiming",
                decoded = ?stats.decoded, pacer_release = ?stats.paced,
                mailbox_publish = ?stats.published, telemetry_omitted = stats.omitted,
                "Callback cadence (not display timing)");
        }
        stats
    }
}

struct History {
    last: Option<Instant>,
    intervals_us: [u64; CAPACITY],
    count: usize,
    next: usize,
    window_count: u64,
    stats: StageStats,
    mapped_outputs: u64,
    unmapped_outputs: u64,
    last_source: Option<SourceTrace>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            last: None,
            intervals_us: [0; CAPACITY],
            count: 0,
            next: 0,
            window_count: 0,
            stats: StageStats::default(),
            mapped_outputs: 0,
            unmapped_outputs: 0,
            last_source: None,
        }
    }
}

impl History {
    fn record(&mut self, at: Instant) {
        if let Some(last) = self.last {
            let Some(gap) = at.checked_duration_since(last) else {
                return;
            };
            self.intervals_us[self.next] = gap.as_micros().min(u128::from(u64::MAX)) as u64;
            self.next = (self.next + 1) % CAPACITY;
            self.count = (self.count + 1).min(CAPACITY);
        }
        self.last = Some(at);
        self.window_count += 1;
    }

    fn summarize(&mut self, elapsed: Duration, now: Instant) -> StageStats {
        if elapsed >= WINDOW {
            let mut sorted = self.intervals_us;
            let samples = &mut sorted[..self.count];
            samples.sort_unstable();
            self.stats = StageStats {
                mapped_outputs: self.mapped_outputs,
                unmapped_outputs: self.unmapped_outputs,
                last_source: self.last_source,
                intervals: self.count,
                fps: Some(self.window_count as f64 / elapsed.as_secs_f64()),
                ..StageStats::default()
            };
            if !samples.is_empty() {
                let percentile =
                    |rank: usize| samples[(rank * samples.len()).div_ceil(100) - 1] as f64 / 1000.0;
                self.stats.avg_ms =
                    samples.iter().map(|v| *v as f64 / 1000.0).sum::<f64>() / samples.len() as f64;
                self.stats.p50_ms = percentile(50);
                self.stats.p95_ms = percentile(95);
                self.stats.p99_ms = percentile(99);
                self.stats.max_ms = samples[samples.len() - 1] as f64 / 1000.0;
            }
            self.window_count = 0;
            // Publish silence at the same one-Hz cadence. Updating it on every host
            // poll would cause snapshot changes and unnecessary UI repaints at 50 Hz.
            self.stats.silence_ms = self.last.map(|at| {
                now.saturating_duration_since(at)
                    .as_millis()
                    .min(u128::from(u64::MAX)) as u64
            });
        }
        self.stats
    }
}

struct Collector {
    epoch: u64,
    window_start: Instant,
    next_log: Instant,
    stages: [History; 3],
}

impl Collector {
    fn new(epoch: u64, now: Instant) -> Self {
        Self {
            epoch,
            window_start: now,
            next_log: now + WINDOW * 5,
            stages: std::array::from_fn(|_| History::default()),
        }
    }
    fn record(&mut self, event: Event) {
        if event.epoch == self.epoch {
            let stage = &mut self.stages[event.stage as usize];
            stage.record(event.at);
            stage.mapped_outputs += u64::from(event.source.is_some());
            stage.unmapped_outputs += u64::from(event.source.is_none());
            stage.last_source = event.source;
        }
    }
    fn snapshot(&mut self, now: Instant) -> OutputStats {
        let elapsed = now.saturating_duration_since(self.window_start);
        let [decoded, paced, published] = self.stages.each_mut().map(|s| s.summarize(elapsed, now));
        if elapsed >= WINDOW {
            self.window_start = now;
        }
        OutputStats {
            decoded,
            paced,
            published,
            omitted: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded_bursts_and_even_pacer_releases_are_independent_of_publication() {
        let t = Instant::now();
        let mut c = Collector::new(7, t);
        for (stage, times) in [
            (Stage::Decoded, vec![0, 0, 33_334]),
            (Stage::Paced, vec![16_667, 33_334, 50_001]),
            (Stage::Published, vec![16_700]),
        ] {
            for us in times {
                c.record(Event {
                    source: None,
                    epoch: 7,
                    stage,
                    at: t + Duration::from_micros(us),
                });
            }
        }
        let s = c.snapshot(t + WINDOW);
        assert_eq!(s.decoded.p50_ms, 0.0);
        assert_eq!(s.decoded.p99_ms, 33.334);
        assert_eq!(s.paced.avg_ms, 16.667);
        assert_eq!(s.published.fps, Some(1.0));
        assert_eq!(s.published.intervals, 0);
        assert_eq!(c.snapshot(t + WINDOW + Duration::from_millis(20)), s);
        let stalled = c.snapshot(t + WINDOW * 2);
        assert_eq!(stalled.decoded.fps, Some(0.0));
        assert_eq!(stalled.decoded.max_ms, s.decoded.max_ms);
        assert!(stalled.decoded.silence_ms.unwrap() > 1900);
    }

    #[test]
    fn old_generation_and_backwards_samples_cannot_pollute_the_window() {
        let t = Instant::now();
        let mut c = Collector::new(2, t);
        for (epoch, ms) in [(1, 100), (2, 20), (2, 10), (2, 40)] {
            c.record(Event {
                source: None,
                epoch,
                stage: Stage::Decoded,
                at: t + Duration::from_millis(ms),
            });
        }
        let s = c.snapshot(t + WINDOW);
        assert_eq!(s.decoded.fps, Some(2.0));
        assert_eq!(s.decoded.avg_ms, 20.0);
        assert_eq!(s.paced.silence_ms, None);
    }

    #[test]
    fn mapped_and_unknown_outputs_remain_separate_and_keep_the_last_actual_identity() {
        let t = Instant::now();
        let source = SourceTrace {
            input_id: 1,
            generation: 10,
            rtp_timestamp: u32::MAX,
            first_packet_ms: 1,
            complete_ms: 2,
            emitted_ms: 3,
        };
        let mut c = Collector::new(2, t);
        for stage in [Stage::Decoded, Stage::Paced, Stage::Published] {
            c.record(Event {
                epoch: 2,
                stage,
                at: t,
                source: Some(source),
            });
        }
        let s = c.snapshot(t + WINDOW);
        assert_eq!(s.decoded.last_source, Some(source));
        assert_eq!(s.paced.last_source, s.published.last_source);
        assert_eq!(s.published.mapped_outputs, 1);
        c.record(Event {
            epoch: 2,
            stage: Stage::Decoded,
            at: t + WINDOW,
            source: None,
        });
        let s = c.snapshot(t + WINDOW * 2);
        assert_eq!(s.decoded.unmapped_outputs, 1);
        assert_eq!(
            s.decoded.last_source, None,
            "unknown output must not inherit the preceding identity"
        );
        let old = r#"{"intervals":2,"avg_ms":16.0,"p50_ms":16.0,"p95_ms":16.0,"p99_ms":16.0,"max_ms":16.0,"fps":60.0,"silence_ms":1}"#;
        let migrated: StageStats = serde_json::from_str(old).unwrap();
        assert!(migrated.last_source.is_none());
        assert_eq!(migrated.mapped_outputs, 0);
    }

    #[test]
    fn history_and_channel_remain_bounded_when_host_is_stalled() {
        let timing = OutputTiming::default();
        for _ in 0..CAPACITY + 9 {
            timing.record(0, Stage::Decoded);
        }
        assert_eq!(timing.rx.len(), CAPACITY);
        assert_eq!(timing.snapshot(0).omitted, 9);
        let t = Instant::now();
        let mut h = History::default();
        h.record(t);
        h.record(t + WINDOW);
        for i in 1..=CAPACITY {
            h.record(t + WINDOW + Duration::from_micros(i as u64 * 16_667));
        }
        let s = h.summarize(WINDOW * 6, t + WINDOW * 6);
        assert_eq!(s.intervals, CAPACITY);
        assert_eq!(s.max_ms, 16.667);
        timing.record(0, Stage::Published);
        assert_eq!(timing.snapshot(1).published.silence_ms, None);
    }
}
