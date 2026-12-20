// NexusOS — GPL-3.0-only.
//! Nominal RTP-clock observations. This module does not schedule or discard video.
//! Arrival phase includes transport, decoding, pacing and scheduling effects; it is
//! neither display latency nor a measurement of the sender's oscillator drift.
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

const MAX_STEP: Duration = Duration::from_secs(2);
const MAX_IDLE: Duration = Duration::from_secs(2);
const MAX_PHASE: Duration = Duration::from_millis(250);
const REBASE_AFTER: Duration = Duration::from_secs(30);
const RECENT: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClockEvent {
    InitialAnchor,
    Forward,
    ReorderedTimestamp,
    RepeatedTimestamp,
    GenerationReset,
    IdleReset,
    DiscontinuityCandidate,
    ConfirmedDiscontinuity,
    PhaseReanchor,
    ArithmeticReanchor,
    BackwardsObservation,
    MissingSource,
}

impl ClockEvent {
    pub fn label(self) -> &'static str {
        match self {
            Self::InitialAnchor => "Initial reference",
            Self::Forward => "Forward step",
            Self::ReorderedTimestamp => "Reordered timestamp",
            Self::RepeatedTimestamp => "Repeated timestamp",
            Self::GenerationReset => "Decoder reset",
            Self::IdleReset => "Observation gap",
            Self::DiscontinuityCandidate => "Unmapped jump",
            Self::ConfirmedDiscontinuity => "Confirmed jump",
            Self::PhaseReanchor => "Phase reference reset",
            Self::ArithmeticReanchor => "Projection unavailable",
            Self::BackwardsObservation => "Backwards observation ignored",
            Self::MissingSource => "Source metadata unavailable",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockStats {
    pub nominal_rate_hz: u32,
    pub known_observations: u64,
    pub missing_source: u64,
    pub repeated_timestamps: u64,
    pub repeated_inputs: u64,
    pub reordered: u64,
    pub discontinuity_candidates: u64,
    pub discontinuity_resets: u64,
    pub generation_resets: u64,
    pub idle_resets: u64,
    pub phase_reanchors: u64,
    pub arithmetic_reanchors: u64,
    pub backwards_observations: u64,
    pub rebases: u64,
    pub last_event: Option<ClockEvent>,
    /// Latest distinct forward RTP step, not a measured source FPS.
    pub last_step_ms: Option<f64>,
    pub max_step_ms: Option<f64>,
    /// Observed callback time minus the nominal mapping, not network/display latency.
    pub last_phase_ms: Option<f64>,
    pub max_abs_phase_ms: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
pub struct Mapping {
    pub nominal_at: Option<Instant>,
    pub event: ClockEvent,
}

struct Anchor {
    generation: u32,
    at: Instant,
    high_rtp: u32,
    high_ticks: i64,
    last_arrival: Instant,
}

pub struct RtpClock {
    rate: u32,
    anchor: Option<Anchor>,
    candidate: Option<u32>,
    recent: [Option<(u32, u64)>; RECENT],
    next: usize,
    stats: ClockStats,
}

impl RtpClock {
    pub fn new(rate: u32) -> Option<Self> {
        if rate == 0 {
            return None;
        }
        Some(Self {
            rate,
            anchor: None,
            candidate: None,
            recent: [None; RECENT],
            next: 0,
            stats: ClockStats {
                nominal_rate_hz: rate,
                ..Default::default()
            },
        })
    }
    /// Moves the media-to-arrival mapping earlier by `by`, for when frames keep arriving
    /// ahead of it: the anchor frame itself was late.
    pub fn shift_earlier(&mut self, by: Duration) {
        if let Some(anchor) = self.anchor.as_mut()
            && let Some(at) = anchor.at.checked_sub(by)
        {
            anchor.at = at;
        }
    }

    pub fn stats(&self) -> ClockStats {
        self.stats
    }
    pub fn missing_source(&mut self) {
        self.stats.missing_source += 1;
        self.stats.last_event = Some(ClockEvent::MissingSource);
        self.stats.last_step_ms = None;
        self.stats.last_phase_ms = None;
    }
    fn remember(&mut self, rtp: u32, input: u64) {
        self.recent[self.next] = Some((rtp, input));
        self.next = (self.next + 1) % RECENT;
    }
    fn seed(
        &mut self,
        now: Instant,
        generation: u32,
        input: u64,
        rtp: u32,
        event: ClockEvent,
    ) -> Mapping {
        self.anchor = Some(Anchor {
            generation,
            at: now,
            high_rtp: rtp,
            high_ticks: 0,
            last_arrival: now,
        });
        self.candidate = None;
        self.recent.fill(None);
        self.next = 0;
        self.remember(rtp, input);
        self.stats.last_event = Some(event);
        self.stats.last_step_ms = None;
        self.stats.last_phase_ms = None; // A newly chosen origin is not a measured zero delay.
        Mapping {
            nominal_at: Some(now),
            event,
        }
    }
    fn step(&self, delta: i64) -> Duration {
        let ns = u128::from(delta.unsigned_abs()) * 1_000_000_000 / u128::from(self.rate);
        Duration::from_nanos(ns.min(u128::from(u64::MAX)) as u64)
    }
    fn project(&self, at: Instant, ticks: i64) -> Option<Instant> {
        let duration = self.step(ticks);
        if ticks < 0 {
            at.checked_sub(duration)
        } else {
            at.checked_add(duration)
        }
    }
    /// Nearest signed 32-bit difference. Only short steps are admitted; a distant
    /// half-range ambiguity becomes an unmapped candidate rather than a long delay.
    fn delta(rtp: u32, high: u32) -> i64 {
        i64::from(rtp.wrapping_sub(high) as i32)
    }

    pub fn observe(&mut self, now: Instant, generation: u32, input: u64, rtp: u32) -> Mapping {
        self.stats.known_observations += 1;
        self.stats.last_step_ms = None;
        self.stats.last_phase_ms = None;
        let Some(anchor) = self.anchor.as_ref() else {
            return self.seed(now, generation, input, rtp, ClockEvent::InitialAnchor);
        };
        if now < anchor.last_arrival {
            self.stats.backwards_observations += 1;
            self.stats.last_event = Some(ClockEvent::BackwardsObservation);
            return Mapping {
                nominal_at: None,
                event: ClockEvent::BackwardsObservation,
            };
        }
        if generation != anchor.generation {
            self.stats.generation_resets += 1;
            return self.seed(now, generation, input, rtp, ClockEvent::GenerationReset);
        }
        if now.duration_since(anchor.last_arrival) > MAX_IDLE {
            self.stats.idle_resets += 1;
            return self.seed(now, generation, input, rtp, ClockEvent::IdleReset);
        }
        let delta = Self::delta(rtp, anchor.high_rtp);
        if self.step(delta) > MAX_STEP {
            // One old/corrupt observation must not reset an otherwise stable clock.
            let confirmed = self.candidate.is_some_and(|previous| {
                let step = Self::delta(rtp, previous);
                step > 0 && self.step(step) <= MAX_STEP
            });
            if confirmed {
                self.stats.discontinuity_resets += 1;
                return self.seed(
                    now,
                    generation,
                    input,
                    rtp,
                    ClockEvent::ConfirmedDiscontinuity,
                );
            }
            self.candidate = Some(rtp);
            self.stats.discontinuity_candidates += 1;
            self.stats.last_event = Some(ClockEvent::DiscontinuityCandidate);
            self.anchor.as_mut().unwrap().last_arrival = now;
            return Mapping {
                nominal_at: None,
                event: ClockEvent::DiscontinuityCandidate,
            };
        }
        self.candidate = None;
        let repeated = self
            .recent
            .iter()
            .flatten()
            .any(|(timestamp, _)| *timestamp == rtp);
        let repeated_input = self.recent.iter().flatten().any(|(_, id)| *id == input);
        self.stats.repeated_timestamps += u64::from(repeated);
        self.stats.repeated_inputs += u64::from(repeated_input);
        let Some(ticks) = anchor.high_ticks.checked_add(delta) else {
            self.stats.arithmetic_reanchors += 1;
            return self.seed(now, generation, input, rtp, ClockEvent::ArithmeticReanchor);
        };
        let Some(nominal) = self.project(anchor.at, ticks) else {
            self.stats.arithmetic_reanchors += 1;
            return self.seed(now, generation, input, rtp, ClockEvent::ArithmeticReanchor);
        };
        if delta > 0 {
            let step_ms = delta as f64 * 1000.0 / f64::from(self.rate);
            self.stats.max_step_ms = Some(self.stats.max_step_ms.unwrap_or(0.0).max(step_ms));
        }
        let phase = if now >= nominal {
            now.duration_since(nominal).as_secs_f64()
        } else {
            -nominal.duration_since(now).as_secs_f64()
        };
        let phase_ms = phase * 1000.0;
        self.stats.max_abs_phase_ms = Some(
            self.stats
                .max_abs_phase_ms
                .unwrap_or(0.0)
                .max(phase_ms.abs()),
        );
        // Only new forward progress may re-anchor a large phase difference. A
        // delayed old/repeated timestamp must not pull the high-water mapping back.
        if delta > 0 && phase.abs() > MAX_PHASE.as_secs_f64() {
            self.stats.phase_reanchors += 1;
            return self.seed(now, generation, input, rtp, ClockEvent::PhaseReanchor);
        }
        let event = if repeated || delta == 0 {
            ClockEvent::RepeatedTimestamp
        } else if delta < 0 {
            self.stats.reordered += 1;
            ClockEvent::ReorderedTimestamp
        } else {
            ClockEvent::Forward
        };
        self.stats.last_phase_ms = Some(phase_ms);
        self.stats.last_event = Some(event);
        if delta > 0 {
            self.stats.last_step_ms = Some(delta as f64 * 1000.0 / f64::from(self.rate));
        }
        let anchor = self.anchor.as_mut().unwrap();
        anchor.last_arrival = now;
        if delta > 0 {
            anchor.high_rtp = rtp;
            anchor.high_ticks = ticks;
            if now.saturating_duration_since(anchor.at) >= REBASE_AFTER {
                // Preserve the nominal mapping, not the jittery arrival clock.
                anchor.at = nominal;
                anchor.high_ticks = 0;
                self.stats.rebases += 1;
            }
        }
        self.remember(rtp, input);
        Mapping {
            nominal_at: Some(nominal),
            event,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn clock() -> RtpClock {
        RtpClock::new(90_000).unwrap()
    }
    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn burst_arrivals_preserve_fractional_source_spacing_across_rtp_wrap() {
        let t = Instant::now();
        let mut c = clock();
        let start = u32::MAX - 1000;
        c.observe(t, 0, 1, start);
        for i in 1..=10u32 {
            let mapping = c.observe(
                t + ms(u64::from(i / 2) * 33),
                0,
                u64::from(i + 1),
                start.wrapping_add(i * 1500),
            );
            assert_eq!(mapping.event, ClockEvent::Forward);
            assert_eq!(
                mapping.nominal_at,
                t.checked_add(Duration::from_nanos(u64::from(i) * 1_000_000_000 / 60))
            );
        }
        assert_eq!(c.stats().discontinuity_resets, 0);
        assert!((c.stats().last_step_ms.unwrap() - 16.6666667).abs() < 0.0001);
    }

    #[test]
    fn reordering_and_repeats_do_not_move_the_forward_watermark() {
        let t = Instant::now();
        let mut c = clock();
        c.observe(t, 1, 1, 0);
        c.observe(t + ms(33), 1, 2, 3000);
        assert_eq!(
            c.observe(t + ms(34), 1, 3, 1500).event,
            ClockEvent::ReorderedTimestamp
        );
        assert_eq!(
            c.observe(t + ms(35), 1, 3, 1500).event,
            ClockEvent::RepeatedTimestamp
        );
        let forward = c.observe(t + ms(50), 1, 4, 4500);
        assert_eq!(forward.nominal_at, Some(t + ms(50)));
        assert_eq!(c.stats().repeated_inputs, 1);
        assert_eq!(c.stats().repeated_timestamps, 1);
        assert_eq!(c.stats().reordered, 1);
    }

    #[test]
    fn one_outlier_is_unmapped_but_progressing_discontinuities_reanchor() {
        let t = Instant::now();
        let mut c = clock();
        c.observe(t, 1, 1, 0);
        assert!(c.observe(t + ms(16), 1, 2, 5_000_000).nominal_at.is_none());
        assert_eq!(c.observe(t + ms(33), 1, 3, 3000).event, ClockEvent::Forward);
        assert_eq!(c.stats().discontinuity_resets, 0);
        c.observe(t + ms(50), 1, 4, 7_000_000);
        let reset = c.observe(t + ms(66), 1, 5, 7_001_500);
        assert_eq!(reset.event, ClockEvent::ConfirmedDiscontinuity);
        assert_eq!(reset.nominal_at, Some(t + ms(66)));
        assert!(c.stats().last_phase_ms.is_none());
    }

    #[test]
    fn backwards_reset_generation_idle_and_missing_metadata_are_distinct() {
        let t = Instant::now();
        let mut c = clock();
        assert!(RtpClock::new(0).is_none());
        c.observe(t, 1, 1, 5000);
        c.missing_source();
        assert!(c.stats().last_phase_ms.is_none());
        assert_eq!(
            c.observe(t + ms(16), 2, 2, 0).event,
            ClockEvent::GenerationReset
        );
        assert_eq!(
            c.observe(t + ms(3000), 2, 3, 1500).event,
            ClockEvent::IdleReset
        );
        assert_eq!(
            c.observe(t + ms(2999), 2, 4, 3000).event,
            ClockEvent::BackwardsObservation
        );
        assert_eq!(c.stats().generation_resets, 1);
        assert_eq!(c.stats().idle_resets, 1);
    }

    #[test]
    fn variable_steps_and_source_rate_changes_do_not_require_arrival_ema() {
        let t = Instant::now();
        let mut c = clock();
        let mut ticks = 0u32;
        c.observe(t, 0, 1, ticks);
        for (i, step) in [1500, 1500, 3000, 3000, 750, 2250].into_iter().enumerate() {
            ticks += step;
            let at = t + Duration::from_nanos(u64::from(ticks) * 1_000_000_000 / 90_000);
            assert_eq!(c.observe(at, 0, i as u64 + 2, ticks).nominal_at, Some(at));
        }
        assert_eq!(c.stats().last_step_ms, Some(25.0));
        assert_eq!(c.stats().phase_reanchors, 0);
    }

    #[test]
    fn simulated_drift_stays_visible_without_claiming_to_measure_sender_drift() {
        for ppm in [-100i64, 100] {
            let t = Instant::now();
            let mut c = clock();
            c.observe(t, 0, 1, 0);
            for i in 1..=36_000u32 {
                let nominal_ns = u64::from(i) * 1_000_000_000 / 60;
                let arrival_ns =
                    (nominal_ns as i128 * i128::from(1_000_000 + ppm) / 1_000_000) as u64;
                c.observe(
                    t + Duration::from_nanos(arrival_ns),
                    0,
                    u64::from(i + 1),
                    i * 1500,
                );
            }
            assert!(c.stats().last_phase_ms.unwrap().abs() > 59.9);
            assert_eq!(c.stats().phase_reanchors, 0);
            assert!(c.stats().rebases > 10);
        }
    }

    #[test]
    fn large_phase_offsets_reanchor_without_accumulating_unbounded_mapping_error() {
        let t = Instant::now();
        let mut c = clock();
        c.observe(t, 0, 1, 0);
        let mapping = c.observe(t + ms(500), 0, 2, 1500);
        assert_eq!(mapping.event, ClockEvent::PhaseReanchor);
        assert_eq!(mapping.nominal_at, Some(t + ms(500)));
        let next = c.observe(t + ms(517), 0, 3, 3000);
        assert!(next.nominal_at.unwrap().duration_since(t + ms(500)) < ms(17));
        // A delayed repeated timestamp may have a large phase; it must not reanchor.
        c.observe(t + ms(1000), 0, 3, 3000);
        assert_eq!(c.stats().phase_reanchors, 1);
    }

    #[test]
    fn repeated_outliers_do_not_confirm_a_new_clock() {
        let t = Instant::now();
        let mut c = clock();
        c.observe(t, 0, 1, 0);
        for i in 1..10 {
            c.observe(t + ms(i * 16), 0, i + 1, 0x8000_0000);
        }
        assert_eq!(c.stats().discontinuity_resets, 0);
        assert_eq!(c.stats().discontinuity_candidates, 9);
    }
    #[test]
    fn long_sessions_rebase_without_losing_wrap_continuity() {
        let t = Instant::now();
        let mut c = clock();
        let start = u32::MAX - 500;
        c.observe(t, 0, 1, start);
        for seconds in 1..=100_000u64 {
            let rtp = start.wrapping_add((seconds * 90_000) as u32);
            let actual = t + Duration::from_secs(seconds);
            assert_eq!(
                c.observe(actual, 0, seconds + 1, rtp).nominal_at,
                Some(actual)
            );
        }
        assert!(c.stats().rebases > 3000);
        assert_eq!(c.stats().discontinuity_resets, 0);
    }

    #[test]
    fn backwards_source_discontinuities_require_confirmation_and_overflow_is_safe() {
        let t = Instant::now();
        let mut c = clock();
        c.observe(t, 0, 1, 10_000_000);
        assert!(c.observe(t + ms(17), 0, 2, 100).nominal_at.is_none());
        assert_eq!(
            c.observe(t + ms(33), 0, 3, 1600).event,
            ClockEvent::ConfirmedDiscontinuity
        );
        c.anchor.as_mut().unwrap().high_ticks = i64::MAX;
        assert_eq!(
            c.observe(t + ms(50), 0, 4, 3100).event,
            ClockEvent::ArithmeticReanchor
        );
    }
}
