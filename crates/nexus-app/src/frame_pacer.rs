// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! "Smooth playback": hold one decoded frame back and release frames at an even pace.
//!
//! Decoded output can arrive in bursts. The optional pacer keeps a one-frame cushion
//! and spaces its output callbacks using an arrival-based interval estimate. It bounds
//! waiting decoded frames to [`MAX_QUEUED`], dropping oldest output when necessary.
//! Late arrivals are released without another cushion when possible; after an arrival
//! gap of [`IDLE_RESET`] the cushion is rebuilt without pre-pause backlog. These are
//! client release boundaries, not measurements or guarantees of actual display timing.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const MAX_QUEUED: usize = 2;
pub const IDLE_RESET: Duration = Duration::from_millis(200);
const MIN_INTERVAL: Duration = Duration::from_millis(6);
const MAX_INTERVAL: Duration = Duration::from_millis(40);
const DEFAULT_INTERVAL: Duration = Duration::from_micros(16_667);

/// One coherent enabled flag and revision, so off/on cannot revive an old queued frame.
#[derive(Debug, Default)]
pub struct PlaybackMode(std::sync::atomic::AtomicU64);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeToken(u64);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u64)]
pub enum Preference {
    #[default]
    Direct = 0,
    Legacy = 1,
    UltraLowLatency = 2,
    Balanced = 3,
    Smooth = 4,
    Adaptive = 5,
    /// No added delay on a clean link; a short cushion grows only during Wi-Fi gaps
    /// ([`crate::timestamp_pacer`]).
    Cushion = 6,
}
impl ModeToken {
    pub fn enabled(self) -> bool {
        !matches!(
            self.preference(),
            Preference::Direct | Preference::UltraLowLatency
        )
    }
    pub fn preference(self) -> Preference {
        match self.0 & 7 {
            1 => Preference::Legacy,
            2 => Preference::UltraLowLatency,
            3 => Preference::Balanced,
            4 => Preference::Smooth,
            5 => Preference::Adaptive,
            6 => Preference::Cushion,
            _ => Preference::Direct,
        }
    }
}
impl PlaybackMode {
    pub fn token(&self) -> ModeToken {
        ModeToken(self.0.load(std::sync::atomic::Ordering::Acquire))
    }
    pub fn set_enabled(&self, enabled: bool) {
        self.set_preference(if enabled {
            Preference::Legacy
        } else {
            Preference::Direct
        });
    }
    pub fn set_preference(&self, preference: Preference) {
        use std::sync::atomic::Ordering::{AcqRel, Acquire};
        let mut value = self.0.load(Acquire);
        while value & 7 != preference as u64 {
            match self.0.compare_exchange_weak(
                value,
                ((value & !7).wrapping_add(8)) | preference as u64,
                AcqRel,
                Acquire,
            ) {
                Ok(_) => return,
                Err(current) => value = current,
            }
        }
    }
}

/// The pacing schedule, independent of threads and frame types (unit-tested).
#[derive(Debug)]
pub struct Pacer<T> {
    interval: Duration,
    last_arrival: Option<Instant>,
    next_release: Option<Instant>,
    queue: VecDeque<T>,
    dropped: u64,
}

impl<T> Default for Pacer<T> {
    fn default() -> Self {
        Self {
            interval: DEFAULT_INTERVAL,
            last_arrival: None,
            next_release: None,
            queue: VecDeque::new(),
            dropped: 0,
        }
    }
}

impl<T> Pacer<T> {
    pub fn interval(&self) -> Duration {
        self.interval
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    /// A different playback/stream context must not inherit queued output or cadence.
    /// Keep cumulative omission accounting while releasing old frame resources.
    pub fn reset(&mut self) {
        self.dropped += self.queue.len() as u64;
        self.queue.clear();
        self.interval = DEFAULT_INTERVAL;
        self.last_arrival = None;
        self.next_release = None;
    }

    /// A frame arrived.
    pub fn push(&mut self, now: Instant, item: T) {
        let gap = self.last_arrival.map(|t| now.saturating_duration_since(t));
        self.last_arrival = Some(now);
        match gap {
            Some(gap) if gap < IDLE_RESET => {
                // Smoothed source interval; bursts (tiny gaps) and stalls average out.
                let ema = self.interval.as_secs_f64() * 0.95 + gap.as_secs_f64() * 0.05;
                self.interval = Duration::from_secs_f64(ema).clamp(MIN_INTERVAL, MAX_INTERVAL);
            }
            _ => {
                // A replacement after an idle gap makes pre-pause decoded output
                // obsolete. Do not rebuild the cushion with an old picture in front.
                // This queue contains decoded frames, never compressed references.
                self.dropped += self.queue.len() as u64;
                self.queue.clear();
                self.next_release = Some(now + self.interval);
            }
        }
        if self.queue.is_empty()
            && let Some(at) = self.next_release
            && at < now
        {
            // Late frame: show it now and pace the following ones from here.
            self.next_release = Some(now);
        }
        self.queue.push_back(item);
        while self.queue.len() > MAX_QUEUED {
            self.queue.pop_front();
            self.dropped += 1;
        }
    }

    /// Frames due at `now` (at most one, normally) and when to call again.
    pub fn poll(&mut self, now: Instant) -> (Option<T>, Option<Instant>) {
        let Some(at) = self.next_release else {
            return (None, None);
        };
        if self.queue.is_empty() {
            return (None, None);
        }
        if at > now {
            return (None, Some(at));
        }
        let item = self.queue.pop_front();
        let mut next = at + self.interval;
        if next + self.interval < now {
            // Far behind (the thread was not scheduled): resynchronise.
            next = now + self.interval;
        }
        self.next_release = Some(next);
        let wake = (!self.queue.is_empty()).then_some(next);
        (item, wake)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn playback_mode_revision_changes_only_for_real_transitions() {
        let mode = PlaybackMode::default();
        let off = mode.token();
        assert!(!off.enabled());
        mode.set_enabled(false);
        assert_eq!(mode.token(), off);
        mode.set_enabled(true);
        let first = mode.token();
        assert!(first.enabled());
        mode.set_enabled(true);
        assert_eq!(mode.token(), first);
        mode.set_enabled(false);
        assert_ne!(mode.token(), off);
        mode.set_enabled(true);
        assert_ne!(mode.token(), first);
    }

    #[test]
    fn preference_changes_invalidate_queued_output_even_when_both_modes_are_paced() {
        let mode = PlaybackMode::default();
        mode.set_preference(Preference::Balanced);
        let balanced = mode.token();
        assert!(balanced.enabled());
        mode.set_preference(Preference::Smooth);
        let smooth = mode.token();
        assert!(smooth.enabled());
        assert_ne!(balanced, smooth);
        mode.set_preference(Preference::Balanced);
        assert_ne!(mode.token(), balanced);
        let repeated = mode.token();
        mode.set_preference(Preference::Balanced);
        assert_eq!(mode.token(), repeated);
        mode.set_preference(Preference::UltraLowLatency);
        assert!(!mode.token().enabled());
        assert_ne!(mode.token(), repeated);
    }

    #[test]
    fn context_reset_discards_backlog_and_rebuilds_a_fresh_schedule() {
        let t = Instant::now();
        let mut p = Pacer::default();
        p.push(t, 1);
        p.push(t, 2);
        p.push(t, 3);
        assert_eq!(p.dropped(), 1);
        p.reset();
        assert_eq!(p.dropped(), 3);
        assert_eq!(p.queued(), 0);
        assert_eq!(p.interval(), DEFAULT_INTERVAL);
        assert_eq!(p.poll(t + ms(10)), (None, None));
        p.push(t + ms(20), 4);
        assert_eq!(p.poll(t + ms(20)).0, None);
        assert_eq!(p.poll(t + ms(37)).0, Some(4));
    }

    #[test]
    fn bursts_come_out_evenly_spaced() {
        let t0 = Instant::now();
        let mut p = Pacer::default();
        // Frames in pairs: 0,0 then 33,33 then 66,66 …  (60 fps on average)
        let mut out = Vec::new();
        let mut arrivals: Vec<(Instant, u32)> = Vec::new();
        for i in 0..20u32 {
            let pair = u64::from(i / 2);
            arrivals.push((t0 + ms(pair * 33), i));
        }
        let mut t = t0;
        let end = t0 + ms(400);
        let mut a = 0;
        while t < end {
            while a < arrivals.len() && arrivals[a].0 <= t {
                p.push(t, arrivals[a].1);
                a += 1;
            }
            if let (Some(i), _) = p.poll(t) {
                out.push((t, i));
            }
            t += ms(1);
        }
        assert!(out.len() >= 18, "{}", out.len());
        // After the start-up, consecutive releases are 14–20 ms apart (not 0 / 33).
        for w in out[4..].windows(2) {
            let gap = w[1].0 - w[0].0;
            assert!(gap >= ms(12) && gap <= ms(22), "gap {gap:?}");
        }
    }

    #[test]
    fn adds_about_one_frame_and_drops_backlog() {
        let t0 = Instant::now();
        let mut p = Pacer::default();
        p.push(t0, 1);
        assert_eq!(p.poll(t0).0, None);
        let (first, _) = p.poll(t0 + ms(17));
        assert_eq!(first, Some(1));
        for i in 0..5 {
            p.push(t0 + ms(18), 10 + i);
        }
        assert_eq!(p.queued(), MAX_QUEUED);
        assert_eq!(p.dropped(), 3);
    }

    #[test]
    fn fresh_output_after_a_long_pause_replaces_queued_pre_pause_pictures() {
        let t = Instant::now();
        let mut p = Pacer::default();
        p.push(t, 1);
        p.push(t + ms(16), 2);
        // Simulate a pacer thread that could not poll before a new frame arrives.
        p.push(t + ms(415), 3);
        assert_eq!(p.queued(), 1);
        assert_eq!(p.dropped(), 2);
        assert_eq!(p.poll(t + ms(415)).0, None);
        assert_eq!(p.poll(t + ms(435)).0, Some(3));
        assert!(p.poll(t + ms(500)).0.is_none());
    }

    #[test]
    fn idle_recovery_uses_the_existing_threshold_and_releases_old_resources() {
        for (gap, expected) in [(199, 2), (200, 1)] {
            let t = Instant::now();
            let mut p = Pacer::default();
            let frame = std::sync::Arc::new(1);
            let weak = std::sync::Arc::downgrade(&frame);
            p.push(t, frame);
            p.push(t + ms(gap), std::sync::Arc::new(2));
            assert_eq!(p.queued(), expected);
            assert_eq!(weak.upgrade().is_some(), gap < 200);
        }
    }

    #[test]
    fn late_frames_are_shown_at_once_and_pauses_rebuild_the_cushion() {
        let t0 = Instant::now();
        let mut p = Pacer::default();
        p.push(t0, 1);
        assert_eq!(p.poll(t0 + ms(17)).0, Some(1));
        // Late by 30 ms, but within the idle window: shown at once.
        p.push(t0 + ms(64), 2);
        assert_eq!(p.poll(t0 + ms(64)).0, Some(2));
        // After a pause the cushion comes back.
        p.push(t0 + ms(500), 3);
        assert_eq!(p.poll(t0 + ms(500)).0, None);
        assert!(p.poll(t0 + ms(520)).0.is_some());
    }
}
