// NexusOS — GPL-3.0-only.
//! Experimental decoded-frame release scheduler. Nominal 90 kHz media time is
//! mapped to a monotonic client clock; deadlines are not display/compositor times.
//! Only decoded frames are discarded. No compressed reference data is touched.

use crate::{
    frame_pacer::{IDLE_RESET, Preference},
    rtp_clock::{ClockEvent, RtpClock},
};
use nexus_media::SourceTiming;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const MAX_PENDING: usize = 3;
const DEFAULT_INTERVAL: Duration = Duration::from_micros(16_667);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stats {
    pub evictions: u64,
    pub late_arrivals: u64,
    pub missed_release_deadlines: u64,
    pub missing_source: u64,
    pub resets: u64,
    pub buffer_increases: u64,
    pub buffer_decreases: u64,
    pub target_frames: u8,
}

struct Pending<T> {
    due: Instant,
    nominal: Instant,
    item: T,
}
pub struct TimestampPacer<T> {
    clock: RtpClock,
    queue: VecDeque<Pending<T>>,
    last_arrival: Option<Instant>,
    known: Option<bool>,
    last_released: Option<Instant>,
    interval: Duration,
    interval_candidate: Option<(Duration, u8)>,
    preference: Preference,
    stable: u16,
    pressure: u8,
    cooldown: u16,
    stats: Stats,
}
impl<T> Default for TimestampPacer<T> {
    fn default() -> Self {
        Self {
            clock: RtpClock::new(90_000).unwrap(),
            queue: VecDeque::with_capacity(MAX_PENDING),
            last_arrival: None,
            known: None,
            last_released: None,
            interval: DEFAULT_INTERVAL,
            interval_candidate: None,
            preference: Preference::Balanced,
            stable: 0,
            pressure: 0,
            cooldown: 0,
            stats: Stats {
                target_frames: 1,
                ..Default::default()
            },
        }
    }
}
impl<T> TimestampPacer<T> {
    pub fn stats(&self) -> Stats {
        self.stats
    }
    pub fn dropped(&self) -> u64 {
        self.stats.evictions
    }
    pub fn queued(&self) -> usize {
        self.queue.len()
    }
    pub fn reset(&mut self) {
        self.stats.evictions += self.queue.len() as u64;
        self.queue.clear();
        self.clock = RtpClock::new(90_000).unwrap();
        self.last_arrival = None;
        self.known = None;
        self.last_released = None;
        self.interval = DEFAULT_INTERVAL;
        self.interval_candidate = None;
        self.stable = 0;
        self.pressure = 0;
        self.cooldown = 0;
        self.stats.resets += 1;
    }
    pub fn push(
        &mut self,
        now: Instant,
        source: Option<SourceTiming>,
        preference: Preference,
        item: T,
    ) {
        let changed = self.preference != preference;
        if changed
            || self
                .last_arrival
                .is_some_and(|last| now.saturating_duration_since(last) >= IDLE_RESET)
            || self.known.is_some_and(|known| known != source.is_some())
        {
            self.reset();
        }
        self.preference = preference;
        if changed || self.last_arrival.is_none() {
            self.stats.target_frames = match preference {
                Preference::UltraLowLatency | Preference::Direct => 0,
                Preference::Smooth => 2,
                _ => 1,
            };
        }
        self.last_arrival = Some(now);
        self.known = Some(source.is_some());
        let nominal = if let Some(source) = source {
            let mapped = self.clock.observe(
                now,
                source.generation,
                source.input_id,
                source.rtp_timestamp,
            );
            if matches!(
                mapped.event,
                ClockEvent::RepeatedTimestamp
                    | ClockEvent::DiscontinuityCandidate
                    | ClockEvent::BackwardsObservation
            ) {
                self.stats.evictions += 1;
                return;
            }
            if !matches!(
                mapped.event,
                ClockEvent::Forward | ClockEvent::ReorderedTimestamp | ClockEvent::InitialAnchor
            ) {
                // A new decoder generation or discontinuity cannot inherit old output.
                self.stats.evictions += self.queue.len() as u64;
                self.queue.clear();
                self.last_released = None;
                self.stable = 0;
                self.pressure = 0;
                self.cooldown = 0;
                self.interval = DEFAULT_INTERVAL;
                self.interval_candidate = None;
                self.stats.resets += 1;
            }
            if let Some(step) = self.clock.stats().last_step_ms {
                // RTP steps, not bursty decode arrivals, determine the cushion. Long
                // skipped-frame steps cannot inflate the target beyond 40 ms/frame.
                let interval = Duration::from_secs_f64(step / 1000.0)
                    .clamp(Duration::from_millis(6), Duration::from_millis(40));
                if interval.abs_diff(self.interval) <= self.interval / 20 {
                    self.interval_candidate = None;
                } else {
                    let count = self
                        .interval_candidate
                        .filter(|(prior, _)| prior.abs_diff(interval) <= interval / 20)
                        .map_or(1, |(_, count)| count + 1);
                    if count >= 3 {
                        self.interval = interval;
                        self.interval_candidate = None;
                    } else {
                        self.interval_candidate = Some((interval, count));
                    }
                }
            }
            mapped.nominal_at.unwrap_or(now)
        } else {
            self.stats.missing_source += 1;
            // No invented timestamp identity. Bounded arrival-clock fallback.
            now
        };
        if self.last_released.is_some_and(|last| nominal <= last) {
            self.stats.evictions += 1;
            return;
        }
        let late = now.saturating_duration_since(nominal) > self.interval;
        if late {
            self.stats.late_arrivals += 1;
        }
        if matches!(
            preference,
            Preference::Balanced | Preference::Smooth | Preference::Adaptive
        ) {
            let ceiling = if preference == Preference::Balanced {
                1
            } else {
                2
            };
            let cooling = self.cooldown > 0;
            self.cooldown = self.cooldown.saturating_sub(1);
            if late {
                self.stable = 0;
                self.pressure = self.pressure.saturating_add(1);
                if !cooling && self.pressure >= 3 && self.stats.target_frames < ceiling {
                    self.stats.target_frames += 1;
                    self.stats.buffer_increases += 1;
                    self.cooldown = 120;
                    self.pressure = 0;
                }
            } else {
                self.pressure = 0;
                self.stable = self.stable.saturating_add(1);
                if !cooling && self.stable >= 300 && self.stats.target_frames > 0 {
                    self.stats.target_frames -= 1;
                    self.stats.buffer_decreases += 1;
                    self.stable = 0;
                    self.cooldown = 120;
                }
            }
        }
        let budget = self.interval * u32::from(self.stats.target_frames);
        // Targets are upper limits on additional holding, never compulsory delays
        // for late data. Clamp future media projections to prevent latency growth.
        // A decoded burst can already contain up to two future media frames;
        // preserve their spacing as well as the selected *additional* cushion.
        let horizon = self.interval * (2 + u32::from(self.stats.target_frames));
        let due = nominal
            .checked_add(budget)
            .unwrap_or(now)
            .clamp(now, now + horizon);
        let position = self
            .queue
            .iter()
            .position(|p| p.nominal > nominal)
            .unwrap_or(self.queue.len());
        self.queue.insert(position, Pending { due, nominal, item });
        while self.queue.len() > MAX_PENDING {
            self.queue.pop_front();
            self.stats.evictions += 1;
        }
    }
    pub fn poll(&mut self, now: Instant) -> (Option<T>, Option<Instant>) {
        let Some(next) = self.queue.iter().map(|p| p.due).min() else {
            return (None, None);
        };
        let Some(newest_due) = self.queue.iter().rposition(|p| p.due <= now) else {
            return (None, Some(next));
        };
        // A delayed worker releases the newest due decoded picture instead of
        // replaying an obsolete burst through the single-frame mailbox.
        for _ in 0..newest_due {
            self.queue.pop_front();
            self.stats.evictions += 1;
        }
        let frame = self.queue.pop_front().unwrap();
        if now.saturating_duration_since(frame.due) > self.interval {
            self.stats.missed_release_deadlines += 1;
        }
        self.last_released = Some(frame.nominal);
        (Some(frame.item), self.queue.iter().map(|p| p.due).min())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }
    fn source(id: u64, rtp: u32, generation: u32) -> Option<SourceTiming> {
        Some(SourceTiming {
            input_id: id,
            generation,
            rtp_timestamp: rtp,
            first_packet_ms: 0,
            complete_ms: 0,
            emitted_ms: 0,
        })
    }
    #[test]
    fn balanced_and_smooth_targets_are_limits_not_permanent_clean_link_delays() {
        let t = Instant::now();
        for mode in [Preference::Balanced, Preference::Smooth] {
            let mut pacer = TimestampPacer::default();
            for id in 0..1000 {
                let now = t + Duration::from_micros(id * 16_667);
                pacer.push(now, source(id, id as u32 * 1500, 1), mode, id);
                pacer.poll(now);
            }
            assert_eq!(pacer.stats().target_frames, 0);
        }
    }
    #[test]
    fn burst_deadlines_follow_rtp_spacing_instead_of_decode_arrivals() {
        let t = Instant::now();
        let mut p = TimestampPacer::default();
        for (id, at) in [(0, 0), (1, 2), (2, 3)] {
            p.push(
                t + ms(at),
                source(id, id as u32 * 1500, 1),
                Preference::Balanced,
                id,
            );
        }
        assert_eq!(p.poll(t + ms(16)).0, None);
        assert_eq!(p.poll(t + ms(17)).0, Some(0));
        assert_eq!(p.poll(t + ms(32)).0, None);
        assert_eq!(p.poll(t + ms(34)).0, Some(1));
        assert_eq!(p.poll(t + ms(51)).0, Some(2));
        assert_eq!(p.dropped(), 0);
    }
    #[test]
    fn delayed_worker_releases_latest_due_picture_and_keeps_memory_bounded() {
        let t = Instant::now();
        let mut p = TimestampPacer::default();
        for id in 0..8 {
            p.push(
                t + ms(id),
                source(id, id as u32 * 1500, 1),
                Preference::Smooth,
                id,
            );
            assert!(p.queued() <= MAX_PENDING);
        }
        assert_eq!(p.poll(t + ms(180)).0, Some(7));
        assert_eq!(p.dropped(), 7);
        assert_eq!(p.stats().missed_release_deadlines, 1);
    }
    #[test]
    fn wrap_reordering_and_duplicates_do_not_rewind_released_output() {
        let t = Instant::now();
        let mut p = TimestampPacer::default();
        let rtp = u32::MAX - 3000;
        p.push(t, source(0, rtp, 1), Preference::Smooth, 0);
        p.push(
            t + ms(1),
            source(2, rtp.wrapping_add(3000), 1),
            Preference::Smooth,
            2,
        );
        p.push(
            t + ms(2),
            source(1, rtp.wrapping_add(1500), 1),
            Preference::Smooth,
            1,
        );
        assert_eq!(p.poll(t + ms(34)).0, Some(0));
        assert_eq!(p.poll(t + ms(51)).0, Some(1));
        assert_eq!(p.poll(t + ms(68)).0, Some(2));
        p.push(
            t + ms(69),
            source(1, rtp.wrapping_add(1500), 1),
            Preference::Smooth,
            99,
        );
        assert!(p.poll(t + ms(100)).0.is_none());
        p.push(
            t + ms(100),
            source(3, rtp.wrapping_add(4500), 1),
            Preference::Smooth,
            3,
        );
        assert_eq!(
            p.poll(t + ms(101)).0,
            Some(3),
            "late frames add no compulsory cushion"
        );
    }
    #[test]
    fn idle_generation_and_preference_changes_retire_old_decoded_frames() {
        let t = Instant::now();
        let mut p = TimestampPacer::default();
        p.push(t, source(0, 0, 1), Preference::Smooth, 0);
        p.push(t + ms(200), source(1, 1500, 1), Preference::Smooth, 1);
        assert_eq!(p.queued(), 1);
        p.push(t + ms(201), source(2, 0, 2), Preference::Smooth, 2);
        assert_eq!(p.queued(), 1);
        p.push(t + ms(202), source(3, 1500, 2), Preference::Balanced, 3);
        assert_eq!(p.queued(), 1);
        assert_eq!(p.poll(t + ms(219)).0, Some(3));
        assert_eq!(p.dropped(), 3);
    }
    #[test]
    fn missing_identity_falls_back_and_cannot_join_a_previous_clock_mapping() {
        let t = Instant::now();
        let mut p = TimestampPacer::default();
        p.push(t, source(0, 0, 1), Preference::Balanced, 0);
        p.push(t + ms(1), None, Preference::Balanced, 1);
        assert_eq!(p.queued(), 1);
        assert_eq!(p.poll(t + ms(18)).0, Some(1));
        assert_eq!(p.stats().missing_source, 1);
        p.push(t + ms(20), source(2, 3000, 1), Preference::Balanced, 2);
        assert_eq!(p.poll(t + ms(36)).0, None);
        assert_eq!(p.poll(t + ms(37)).0, Some(2));
    }
    #[test]
    fn adaptive_target_has_hysteresis_cooldown_and_never_exceeds_two_frames() {
        let t = Instant::now();
        let mut p = TimestampPacer::default();
        p.push(t, source(0, 0, 1), Preference::Adaptive, 0);
        for i in 1..10 {
            let now = t + Duration::from_micros(i * 16_667) + ms(25);
            p.push(now, source(i, i as u32 * 1500, 1), Preference::Adaptive, i);
            p.poll(now);
        }
        assert_eq!(p.stats().target_frames, 2);
        assert_eq!(p.stats().buffer_increases, 1);
        for i in 10..1000 {
            let now = t + Duration::from_micros(i * 16_667);
            p.push(now, source(i, i as u32 * 1500, 1), Preference::Adaptive, i);
            p.poll(now);
            assert!(p.stats().target_frames <= 2);
        }
        assert_eq!(p.stats().target_frames, 0);
        assert_eq!(p.stats().buffer_decreases, 2);
    }
    #[test]
    fn long_clock_drift_and_frame_rate_changes_cannot_accumulate_unbounded_latency() {
        let t = Instant::now();
        for drift in [-100.0, 100.0] {
            let mut p = TimestampPacer::default();
            for i in 0..36_000u64 {
                let seconds = i as f64 / 60.0 * (1.0 + drift / 1_000_000.0);
                let now = t + Duration::from_secs_f64(seconds);
                p.push(
                    now,
                    source(i, (i as u32).wrapping_mul(1500), 1),
                    Preference::Balanced,
                    i,
                );
                let (_, next) = p.poll(now);
                assert!(p.queued() <= MAX_PENDING);
                if let Some(due) = next {
                    assert!(due <= now + ms(120));
                }
            }
            let now = t + Duration::from_secs(601);
            p.push(now, source(36_000, 0, 2), Preference::Balanced, 36_000);
            p.push(
                now + ms(33),
                source(36_001, 3000, 2),
                Preference::Balanced,
                36_001,
            );
            for step in 2..=3 {
                p.push(
                    now + ms(step * 33),
                    source(36_000 + step, step as u32 * 3000, 2),
                    Preference::Balanced,
                    36_000 + step,
                );
            }
            assert!((p.interval.as_secs_f64() * 1000.0 - 33.333).abs() < 0.01);
        }
    }
}
