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
    Consumed = 3,
    GpuPrepared = 4,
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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WorkStats {
    pub samples: u64,
    pub avg_ms: f64,
    pub max_ms: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageStats {
    /// Mailbox residence or CPU command-preparation duration, depending on stage.
    pub work: Option<WorkStats>,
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
#[serde(default)]
pub struct OutputStats {
    /// Host-accepted launch command to first *recorded* accepted mailbox publication.
    /// Omitted telemetry can make this later than the real first publication. Not
    /// a usable picture, GPU completion or compositor/display measurement.
    pub launch_to_first_recorded_publication_ms: Option<u64>,
    pub decoded: StageStats,
    /// Only releases by the optional pacer; bypassed frames do not count here.
    pub paced: StageStats,
    pub published: StageStats,
    pub consumed: StageStats,
    pub gpu_prepared: StageStats,
    /// Observation-only nominal RTP mapping at accepted mailbox publication.
    pub rtp_clock: Option<crate::rtp_clock::ClockStats>,
    /// App-lifetime telemetry omissions, not lost video frames.
    pub omitted: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailboxCounts {
    pub published: u64,
    pub consumed: u64,
    pub overwritten: u64,
    pub cleared_unread: u64,
    pub stale_rejected: u64,
    pub stale_render_skipped: u64,
}
impl From<nexus_media::MailboxStats> for MailboxCounts {
    fn from(s: nexus_media::MailboxStats) -> Self {
        Self {
            published: s.published,
            consumed: s.consumed,
            overwritten: s.overwritten,
            cleared_unread: s.cleared_unread,
            stale_rejected: s.stale_rejected,
            stale_render_skipped: s.stale_render_skipped,
        }
    }
}

struct Event {
    epoch: u64,
    stage: Stage,
    at: Instant,
    source: Option<SourceTrace>,
    duration: Option<Duration>,
}

pub(crate) struct OutputTiming {
    tx: Sender<Event>,
    rx: Receiver<Event>,
    omitted: AtomicU64,
    // Only the host locks this. Decode and pacer callbacks never acquire this lock.
    collector: Mutex<Collector>,
    launch: Mutex<Option<Launch>>,
}

struct Launch {
    epoch: u64,
    at: Instant,
    first_ms: Option<u64>,
}

impl Default for OutputTiming {
    fn default() -> Self {
        let (tx, rx) = crossbeam_channel::bounded(CAPACITY);
        Self {
            tx,
            rx,
            omitted: AtomicU64::new(0),
            collector: Mutex::new(Collector::new(0, Instant::now())),
            launch: Mutex::new(None),
        }
    }
}

impl OutputTiming {
    /// Host-only. Producers continue to use bounded try_send without taking locks.
    pub fn begin_launch(&self, epoch: u64, at: Instant) {
        *self.launch.lock() = Some(Launch {
            epoch,
            at,
            first_ms: None,
        });
    }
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
        self.record_work(epoch, stage, source, None);
    }
    pub fn record_work(
        &self,
        epoch: u64,
        stage: Stage,
        source: Option<nexus_media::SourceTiming>,
        duration: Option<Duration>,
    ) {
        if self
            .tx
            .try_send(Event {
                epoch,
                stage,
                at: Instant::now(),
                source: source.map(SourceTrace::from),
                duration,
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
        let mut launch = self.launch.lock();
        if c.epoch != epoch {
            *c = Collector::new(epoch, now);
        }
        // Bounded work even if producers continuously refill the channel.
        for _ in 0..CAPACITY {
            let Ok(event) = self.rx.try_recv() else {
                break;
            };
            if let Some(launch) = launch.as_mut()
                && launch.first_ms.is_none()
                && launch.epoch == event.epoch
                && matches!(event.stage, Stage::Published)
                && event.at >= launch.at
            {
                launch.first_ms = Some(
                    event
                        .at
                        .duration_since(launch.at)
                        .as_millis()
                        .min(u128::from(u64::MAX)) as u64,
                );
            }
            c.record(event);
        }
        let mut stats = c.snapshot(now);
        stats.launch_to_first_recorded_publication_ms =
            launch.as_ref().and_then(|launch| launch.first_ms);
        stats.omitted = self.omitted.load(Ordering::Relaxed);
        if now >= c.next_log && stats.decoded.silence_ms.is_some() {
            c.next_log = now + WINDOW * 5;
            tracing::info!(target: "VideoOutputTiming",
                decoded = ?stats.decoded, pacer_release = ?stats.paced,
                mailbox_publish = ?stats.published, mailbox_consume = ?stats.consumed,
                gpu_prepared = ?stats.gpu_prepared, nominal_rtp_clock = ?stats.rtp_clock, telemetry_omitted = stats.omitted,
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
    work_sum_ms: f64,
    work_max_ms: f64,
    work_count: u64,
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
            work_sum_ms: 0.0,
            work_max_ms: 0.0,
            work_count: 0,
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
                work: (self.work_count > 0).then(|| WorkStats {
                    samples: self.work_count,
                    avg_ms: self.work_sum_ms / self.work_count as f64,
                    max_ms: self.work_max_ms,
                }),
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
            self.work_count = 0;
            self.work_sum_ms = 0.0;
            self.work_max_ms = 0.0;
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
    stages: [History; 5],
    clock: crate::rtp_clock::RtpClock,
    clock_snapshot: Option<crate::rtp_clock::ClockStats>,
}

impl Collector {
    fn new(epoch: u64, now: Instant) -> Self {
        Self {
            epoch,
            window_start: now,
            next_log: now + WINDOW * 5,
            stages: std::array::from_fn(|_| History::default()),
            clock: crate::rtp_clock::RtpClock::new(nexus_proto::streaming_types::H264_RTP_CLOCK_HZ)
                .expect("the registered H264 clock rate is nonzero"),
            clock_snapshot: None,
        }
    }
    fn record(&mut self, event: Event) {
        if event.epoch == self.epoch {
            if matches!(event.stage, Stage::Published) {
                if let Some(source) = event.source {
                    self.clock.observe(
                        event.at,
                        source.generation,
                        source.input_id,
                        source.rtp_timestamp,
                    );
                } else {
                    self.clock.missing_source();
                }
            }
            let stage = &mut self.stages[event.stage as usize];
            stage.record(event.at);
            stage.mapped_outputs += u64::from(event.source.is_some());
            stage.unmapped_outputs += u64::from(event.source.is_none());
            stage.last_source = event.source;
            if let Some(duration) = event.duration {
                let ms = duration.as_secs_f64() * 1000.0;
                stage.work_count += 1;
                stage.work_sum_ms += ms;
                stage.work_max_ms = stage.work_max_ms.max(ms);
            }
        }
    }
    fn snapshot(&mut self, now: Instant) -> OutputStats {
        let elapsed = now.saturating_duration_since(self.window_start);
        let [decoded, paced, published, consumed, gpu_prepared] =
            self.stages.each_mut().map(|s| s.summarize(elapsed, now));
        if elapsed >= WINDOW {
            self.window_start = now;
            let clock = self.clock.stats();
            self.clock_snapshot =
                (clock.known_observations > 0 || clock.missing_source > 0).then_some(clock);
        }
        OutputStats {
            launch_to_first_recorded_publication_ms: None,
            decoded,
            paced,
            published,
            consumed,
            gpu_prepared,
            rtp_clock: self.clock_snapshot,
            omitted: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_recorded_publication_uses_launch_origin_and_survives_stream_end() {
        let t = Instant::now();
        let timing = OutputTiming::default();
        timing.begin_launch(2, t);
        for (epoch, stage, at) in [
            (2, Stage::Published, t - Duration::from_millis(1)),
            (1, Stage::Published, t + Duration::from_millis(10)),
            (2, Stage::Decoded, t + Duration::from_millis(20)),
            (2, Stage::Published, t + Duration::from_millis(25)),
            (2, Stage::Published, t + Duration::from_millis(40)),
        ] {
            timing
                .tx
                .try_send(Event {
                    epoch,
                    stage,
                    at,
                    source: None,
                    duration: None,
                })
                .unwrap();
        }
        assert_eq!(
            timing
                .snapshot_at(2, t + WINDOW)
                .launch_to_first_recorded_publication_ms,
            Some(25)
        );
        assert_eq!(
            timing
                .snapshot_at(3, t + WINDOW * 2)
                .launch_to_first_recorded_publication_ms,
            Some(25)
        );
        timing.begin_launch(3, t + WINDOW * 3);
        assert_eq!(
            timing
                .snapshot_at(3, t + WINDOW * 3)
                .launch_to_first_recorded_publication_ms,
            None
        );
    }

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
                    duration: None,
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
                duration: None,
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
                duration: None,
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
            duration: None,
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
    fn residence_and_cpu_work_are_observed_independently_then_become_unavailable_when_idle() {
        let t = Instant::now();
        let mut c = Collector::new(1, t);
        for (stage, us) in [(Stage::Consumed, 1500), (Stage::GpuPrepared, 200)] {
            c.record(Event {
                epoch: 1,
                stage,
                at: t,
                source: None,
                duration: Some(Duration::from_micros(us)),
            });
        }
        let s = c.snapshot(t + WINDOW);
        assert_eq!(s.consumed.work.unwrap().avg_ms, 1.5);
        assert_eq!(s.gpu_prepared.work.unwrap().max_ms, 0.2);
        assert!(s.published.work.is_none());
        assert_eq!(c.snapshot(t + WINDOW + Duration::from_millis(20)), s);
        let idle = c.snapshot(t + WINDOW * 2);
        assert_eq!(idle.consumed.fps, Some(0.0));
        assert!(idle.consumed.work.is_none());
        let old = r#"{"decoded":{},"paced":{},"published":{},"omitted":0}"#;
        let migrated: OutputStats = serde_json::from_str(old).unwrap();
        assert!(migrated.consumed.fps.is_none());
        assert!(migrated.gpu_prepared.work.is_none());
    }

    #[test]
    fn source_clock_observes_only_accepted_publications_and_publishes_at_one_hz() {
        let t = Instant::now();
        let mut c = Collector::new(1, t);
        let mut source = SourceTrace {
            input_id: 1,
            generation: 0,
            rtp_timestamp: 0,
            first_packet_ms: 0,
            complete_ms: 1,
            emitted_ms: 2,
        };
        c.record(Event {
            epoch: 1,
            stage: Stage::Published,
            source: Some(source),
            at: t,
            duration: None,
        });
        source.input_id = 2;
        source.rtp_timestamp = 1500;
        c.record(Event {
            epoch: 1,
            stage: Stage::Published,
            source: Some(source),
            at: t + Duration::from_millis(17),
            duration: None,
        });
        // Old decoded output that never publishes must not reset the nominal model.
        source.generation = 99;
        c.record(Event {
            epoch: 1,
            stage: Stage::Decoded,
            source: Some(source),
            at: t + Duration::from_millis(18),
            duration: None,
        });
        assert!(
            c.snapshot(t + Duration::from_millis(20))
                .rtp_clock
                .is_none()
        );
        let snapshot = c.snapshot(t + WINDOW);
        let clock = snapshot.rtp_clock.unwrap();
        assert_eq!(clock.known_observations, 2);
        assert_eq!(clock.generation_resets, 0);
        assert_eq!(
            clock.last_event,
            Some(crate::rtp_clock::ClockEvent::Forward)
        );
        assert!(clock.last_phase_ms.unwrap().abs() < 0.34);
        c.record(Event {
            epoch: 1,
            stage: Stage::Published,
            source: None,
            at: t + WINDOW,
            duration: None,
        });
        assert_eq!(c.snapshot(t + WINDOW + Duration::from_millis(20)), snapshot);
        assert_eq!(
            c.snapshot(t + WINDOW * 2).rtp_clock.unwrap().missing_source,
            1
        );
        let old: OutputStats = serde_json::from_str(r#"{"decoded":{},"published":{}}"#).unwrap();
        assert!(old.rtp_clock.is_none());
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
