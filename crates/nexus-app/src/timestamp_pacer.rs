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

/// "Ride out Wi-Fi pauses": a frame this late starts or grows the cushion. Ordinary
/// jitter and keyframes stay below it; the Ally's Wi-Fi pauses were 150 to 280 ms.
const CUSHION_TRIGGER: Duration = Duration::from_millis(80);
/// At most this many frames of cushion (0.2 s at 60 fps). Test 6 allowed 16; on the
/// Ally the pauses then felt like input lag, so it is smaller and drains sooner.
const MAX_CUSHION_FRAMES: u8 = 12;
/// Clean frames before the cushion starts to shrink (0.75 s), then one frame per this
/// many (12 a second): 12 frames of cushion are gone about 1.75 s after the last pause,
/// where test 6 took about 6 s.
const CUSHION_HOLD_FRAMES: u16 = 45;
const CUSHION_STEP_FRAMES: u16 = 5;
/// A cushion survives an arrival gap this long (the plain pacer resets after 200 ms).
const CUSHION_IDLE_RESET: Duration = Duration::from_secs(1);
/// Frames in a row at least [`EARLY_MIN`] ahead of their media time before the media
/// clock is moved back.
const EARLY_STREAK: u8 = 10;
const EARLY_MIN: Duration = Duration::from_millis(4);

static GAP_CUSHION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The "Ride out Wi-Fi pauses" setting: lets Adaptive pacing grow past two frames
/// during a run of Wi-Fi gaps. The Cushion preference always does.
pub fn set_gap_cushion(on: bool) {
    GAP_CUSHION.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn grows_in_gaps(preference: Preference, setting: Option<bool>) -> bool {
    preference == Preference::Cushion
        || (preference == Preference::Adaptive
            && setting.unwrap_or_else(|| GAP_CUSHION.load(std::sync::atomic::Ordering::Relaxed)))
}

/// Frames of cushion that cover `late`.
fn cushion_for(late: Duration, interval: Duration) -> u8 {
    let frames = late.as_micros().div_ceil(interval.as_micros().max(1));
    frames.min(u128::from(MAX_CUSHION_FRAMES)) as u8
}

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
    /// Times the media clock started over because frames kept arriving early.
    #[serde(default)]
    pub early_reanchors: u64,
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
    /// Clean frames since the cushion last grew.
    cushion_clean: u16,
    /// Frames in a row that arrived further ahead of their media time than the pacer
    /// would hold them.
    early_streak: u8,
    early_min: Duration,
    /// The Ride out Wi-Fi pauses setting for this pacer; `None` follows the app setting.
    gap_cushion: Option<bool>,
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
            cushion_clean: 0,
            early_streak: 0,
            early_min: Duration::MAX,
            gap_cushion: None,
            stats: Stats {
                target_frames: 1,
                ..Default::default()
            },
        }
    }
}
impl<T> TimestampPacer<T> {
    /// Fixes the Ride out Wi-Fi pauses setting for this pacer (tests).
    #[cfg(test)]
    fn with_gap_cushion(mut self, on: bool) -> Self {
        self.gap_cushion = Some(on);
        self
    }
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
        self.cushion_clean = 0;
        self.early_streak = 0;
        self.early_min = Duration::MAX;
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
        let cushion = grows_in_gaps(preference, self.gap_cushion);
        let idle = if cushion {
            CUSHION_IDLE_RESET
        } else {
            IDLE_RESET
        };
        let arrival_gap = self
            .last_arrival
            .map(|last| now.saturating_duration_since(last));
        if changed
            || arrival_gap.is_some_and(|gap| gap >= idle)
            || self.known.is_some_and(|known| known != source.is_some())
        {
            self.reset();
        }
        self.preference = preference;
        if changed || self.last_arrival.is_none() {
            self.stats.target_frames = match preference {
                Preference::UltraLowLatency | Preference::Direct | Preference::Cushion => 0,
                // With Ride out Wi-Fi pauses on, the cushion covers the pauses, so
                // Adaptive starts with no standing delay instead of one frame.
                Preference::Adaptive if cushion => 0,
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
            if cushion && mapped.event == ClockEvent::PhaseReanchor {
                // So late the clock starts over (over 250 ms): the arrival gap stands in
                // for how late it was.
                self.grow_cushion(arrival_gap.unwrap_or_default());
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
        let lateness = now.saturating_duration_since(nominal);
        let late = lateness > self.interval;
        if late {
            self.stats.late_arrivals += 1;
        }
        if cushion {
            if lateness >= CUSHION_TRIGGER {
                self.grow_cushion(lateness);
            } else if !late {
                self.shrink_cushion(preference);
            }
        }
        if matches!(
            preference,
            Preference::Balanced | Preference::Smooth | Preference::Adaptive
        ) {
            // Adaptive with the cushion: at most one frame for jitter; pauses are the
            // cushion's job.
            let ceiling = if preference == Preference::Balanced
                || (preference == Preference::Adaptive && cushion)
            {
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
        let early = nominal.saturating_duration_since(now);
        if early >= EARLY_MIN {
            self.early_streak = self.early_streak.saturating_add(1);
            self.early_min = self.early_min.min(early);
        } else {
            self.early_streak = 0;
            self.early_min = Duration::MAX;
        }
        let nominal = if self.early_streak >= EARLY_STREAK {
            // Frames keep arriving ahead of their media time: the clock was anchored on
            // a frame that came in late (the first keyframe, a burst after a Wi-Fi pause,
            // or just jitter). Their hold times then hit the limit and came out of order,
            // and every other frame was thrown away: about 25 fps for seconds on the Ally
            // (Dec 20 logs). Move the clock back by the smallest lead seen.
            let shift = self.early_min;
            self.clock.shift_earlier(shift);
            for pending in &mut self.queue {
                pending.nominal = pending
                    .nominal
                    .checked_sub(shift)
                    .unwrap_or(pending.nominal);
                pending.due = pending.due.checked_sub(shift).unwrap_or(now).max(now);
            }
            self.last_released = self
                .last_released
                .map(|last| last.checked_sub(shift).unwrap_or(last));
            self.early_streak = 0;
            self.early_min = Duration::MAX;
            self.stats.early_reanchors += 1;
            nominal.checked_sub(shift).unwrap_or(nominal)
        } else {
            nominal
        };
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
        let cap = if cushion {
            MAX_PENDING.max(usize::from(self.stats.target_frames) + 2)
        } else {
            MAX_PENDING
        };
        while self.queue.len() > cap {
            self.queue.pop_front();
            self.stats.evictions += 1;
        }
    }
    fn grow_cushion(&mut self, late: Duration) {
        let needed = cushion_for(late, self.interval);
        if needed > self.stats.target_frames {
            self.stats.target_frames = needed;
            self.stats.buffer_increases += 1;
        }
        self.cushion_clean = 0;
    }

    fn shrink_cushion(&mut self, preference: Preference) {
        // Adaptive keeps its own one-frame jitter allowance; the Wi-Fi part shrinks here.
        let floor = if preference == Preference::Adaptive {
            1
        } else {
            0
        };
        if self.stats.target_frames <= floor {
            return;
        }
        self.cushion_clean = self.cushion_clean.saturating_add(1);
        if self.cushion_clean >= CUSHION_HOLD_FRAMES + CUSHION_STEP_FRAMES {
            // Down one frame at a time: each step skips one picture, so keep them apart.
            self.cushion_clean = CUSHION_HOLD_FRAMES;
            self.stats.target_frames -= 1;
            self.stats.buffer_decreases += 1;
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
        let mut p = TimestampPacer::default().with_gap_cushion(false);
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

    #[test]
    fn a_wifi_gap_grows_a_cushion_that_plays_the_burst_evenly_then_shrinks() {
        let t = Instant::now();
        let mut pacer = TimestampPacer::default();
        let mode = Preference::Cushion;
        let mut released = Vec::new();
        let drain =
            |pacer: &mut TimestampPacer<u64>, at: Instant, out: &mut Vec<(u64, Instant)>| {
                while let (Some(id), _) = pacer.poll(at) {
                    out.push((id, at));
                }
            };
        // A clean second: no cushion, every frame out on arrival.
        for id in 0..60u64 {
            let at = t + Duration::from_micros(id * 16_667);
            pacer.push(at, source(id, id as u32 * 1500, 1), mode, id);
            drain(&mut pacer, at, &mut released);
        }
        assert_eq!(pacer.stats().target_frames, 0);
        assert_eq!(released.len(), 60);
        // A 200 ms Wi-Fi pause, then the twelve held-back frames at once.
        let burst = t + Duration::from_micros(59 * 16_667) + ms(200);
        for id in 60..72u64 {
            pacer.push(burst, source(id, id as u32 * 1500, 1), mode, id);
        }
        assert!(pacer.stats().target_frames >= 12, "{:?}", pacer.stats());
        let before = pacer.stats().evictions;
        // Played out one per frame time, none thrown away.
        for step in 0..40u64 {
            let at = burst + Duration::from_micros(step * 16_667);
            drain(&mut pacer, at, &mut released);
        }
        assert_eq!(pacer.stats().evictions, before);
        let ids: Vec<u64> = released.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids[60..72], (60..72).collect::<Vec<_>>()[..]);
        // A clean link again: the cushion shrinks back to nothing within seconds.
        for id in 72..72 + 60 * 6u64 {
            let at = burst + Duration::from_micros((id - 71) * 16_667);
            pacer.push(at, source(id, id as u32 * 1500, 1), mode, id);
            drain(&mut pacer, at, &mut released);
        }
        assert_eq!(pacer.stats().target_frames, 0, "{:?}", pacer.stats());
    }

    #[test]
    fn adaptive_only_grows_past_two_frames_with_the_setting_on() {
        let t = Instant::now();
        let mut pacer = TimestampPacer::<u64>::default().with_gap_cushion(false);
        pacer.push(t, source(0, 0, 1), Preference::Adaptive, 0);
        pacer.push(t + ms(217), source(1, 1500, 1), Preference::Adaptive, 1);
        assert!(pacer.stats().target_frames <= 2);
        let mut pacer = TimestampPacer::<u64>::default().with_gap_cushion(true);
        pacer.push(t, source(0, 0, 1), Preference::Adaptive, 0);
        assert_eq!(
            pacer.stats().target_frames,
            0,
            "no standing delay with the cushion"
        );
        pacer.push(t + ms(217), source(1, 1500, 1), Preference::Adaptive, 1);
        assert!(pacer.stats().target_frames > 2);
    }

    #[test]
    fn the_cushion_drains_within_two_seconds_of_the_last_pause() {
        let t = Instant::now();
        let frame = |id: u64| t + Duration::from_micros(id * 16_667);
        let mut pacer = TimestampPacer::<u64>::default();
        for id in 0..30u64 {
            pacer.push(
                frame(id),
                source(id, id as u32 * 1500, 1),
                Preference::Cushion,
                id,
            );
            pacer.poll(frame(id));
        }
        // A 200 ms pause, then the held-back frames at once: at most 12 frames of cushion.
        let burst = frame(42);
        for id in 30..42u64 {
            pacer.push(
                burst,
                source(id, id as u32 * 1500, 1),
                Preference::Cushion,
                id,
            );
        }
        let grown = pacer.stats().target_frames;
        assert!((10..=MAX_CUSHION_FRAMES).contains(&grown), "{grown}");
        // Back on schedule: the cushion is gone within two seconds.
        for id in 42..42 + 120u64 {
            pacer.push(
                frame(id),
                source(id, id as u32 * 1500, 1),
                Preference::Cushion,
                id,
            );
            pacer.poll(frame(id));
        }
        assert_eq!(pacer.stats().target_frames, 0, "{:?}", pacer.stats());
    }

    #[test]
    fn a_link_that_stays_later_after_a_pause_adds_no_delay() {
        // The pause shifts every later frame by 200 ms: the cushion absorbs the shift
        // and frames go out as they arrive.
        let t = Instant::now();
        let mut pacer = TimestampPacer::<u64>::default();
        pacer.push(t, source(0, 0, 1), Preference::Cushion, 0);
        pacer.poll(t);
        let mut held = Duration::ZERO;
        for id in 1..200u64 {
            let at = t + ms(200) + Duration::from_micros(id * 16_667);
            pacer.push(at, source(id, id as u32 * 1500, 1), Preference::Cushion, id);
            let mut now = at;
            while pacer.poll(now).0.is_none() {
                now += ms(1);
            }
            if id > 20 {
                held = held.max(now - at);
            }
        }
        assert!(held <= ms(17), "{held:?}");
    }
}

#[cfg(test)]
mod replay {
    use super::*;

    /// Releases per second when 900 frames at 60 fps with 0-24 ms of jitter arrive
    /// after a start-up burst (the first 30 at once), with a 100 ms and a 150 ms pause.
    fn releases_per_second(preference: Preference) -> Vec<usize> {
        let t0 = Instant::now();
        let mut pacer = TimestampPacer::<u64>::default();
        let mut seed: u64 = 12345;
        let mut jitter = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % 25
        };
        let mut arrivals: Vec<(Instant, u64)> = (0..900u64)
            .map(|id| {
                let mut at =
                    t0 + Duration::from_micros(id * 16_667) + Duration::from_millis(jitter());
                if id < 30 {
                    at = t0 + Duration::from_millis(500) + Duration::from_micros(id * 300);
                }
                if (300..306).contains(&id) {
                    at = t0 + Duration::from_micros(306 * 16_667);
                }
                if (600..609).contains(&id) {
                    at = t0 + Duration::from_micros(609 * 16_667);
                }
                (at, id)
            })
            .collect();
        arrivals.sort();
        let mut released = Vec::new();
        let mut wake: Option<Instant> = None;
        let mut next = arrivals.into_iter().peekable();
        loop {
            let now = match (next.peek().map(|a| a.0), wake) {
                (Some(a), Some(w)) if w < a => w,
                (Some(_), _) => {
                    let (at, id) = next.next().unwrap();
                    let timing = SourceTiming {
                        input_id: id,
                        generation: 1,
                        rtp_timestamp: id as u32 * 1500,
                        first_packet_ms: 0,
                        complete_ms: 0,
                        emitted_ms: 0,
                    };
                    pacer.push(at, Some(timing), preference, id);
                    at
                }
                (None, Some(w)) => w,
                (None, None) => break,
            };
            let (due, again) = pacer.poll(now);
            if due.is_some() {
                released.push(now);
            }
            wake = again;
        }
        (0..15u64)
            .map(|second| {
                let from = t0 + Duration::from_secs(second);
                let to = from + Duration::from_secs(1);
                released
                    .iter()
                    .filter(|at| **at >= from && **at < to)
                    .count()
            })
            .collect()
    }

    #[test]
    fn a_late_anchor_does_not_halve_the_frame_rate() {
        for preference in [
            Preference::Balanced,
            Preference::Adaptive,
            Preference::Smooth,
            Preference::Cushion,
        ] {
            let per_second = releases_per_second(preference);
            // Start-up second aside, nothing near the 25 fps the Ally showed.
            assert!(
                per_second[1..].iter().all(|&n| n >= 45),
                "{preference:?}: {per_second:?}"
            );
        }
    }
}
