// NexusOS — nexus-app
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! Automatic stream recovery.
//!
//! Watches a running stream and decides when to step in:
//!
//! * connected, frames were arriving, none for [`KEYFRAME_AFTER`] → ask for a keyframe,
//!   and again every [`KEYFRAME_REPEAT`] while the picture stays frozen;
//! * still none after [`RECONNECT_AFTER`] → reconnect;
//! * connected for [`NO_VIDEO_AFTER`] without a single frame (grey screen) → reconnect;
//! * the stream failed after it had been connected (connection lost) → reconnect.
//!
//! A failure before the stream ever connected is a start-up error the player should see,
//! so it is left alone. At most [`MAX_RECONNECTS`] reconnects per [`RECONNECT_WINDOW`].

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use nexus_proto::streaming_types::StreamLifecycleState;

/// One second, not three: an Ally log showed a freeze where the first keyframe asks were
/// lost and nothing asked again until this watchdog did, seven seconds in.
pub const KEYFRAME_AFTER: Duration = Duration::from_secs(1);
/// A keyframe ask can be lost on a bad link like the frames were, so keep asking.
pub const KEYFRAME_REPEAT: Duration = Duration::from_secs(2);
pub const RECONNECT_AFTER: Duration = Duration::from_secs(10);
pub const NO_VIDEO_AFTER: Duration = Duration::from_secs(20);
pub const MAX_RECONNECTS: usize = 3;
pub const RECONNECT_WINDOW: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    RequestKeyframe,
    Reconnect(&'static str),
}

#[derive(Debug, Default)]
pub struct Watchdog {
    last_serial: u64,
    progress_at: Option<Instant>,
    connected_at: Option<Instant>,
    keyframe_asked_at: Option<Instant>,
    startup_requests: usize,
    was_connected: bool,
    attempts: VecDeque<Instant>,
    gave_up_logged: bool,
}

impl Watchdog {
    /// Forget the current stream (a new start, or the player stopped it). Reconnect
    /// attempts are kept with `keep_attempts` (a reconnect is not a fresh start).
    pub fn reset(&mut self, keep_attempts: bool) {
        let attempts = std::mem::take(&mut self.attempts);
        *self = Self::default();
        if keep_attempts {
            self.attempts = attempts;
        }
    }

    /// One observation of the stream; `serial` counts decoded frames (0 before the first).
    pub fn observe(
        &mut self,
        now: Instant,
        lifecycle: StreamLifecycleState,
        serial: u64,
    ) -> Action {
        self.observe_with_startup_recovery(now, lifecycle, serial, false)
    }

    /// Remote Play may need a fresh picture after control startup. This uses the
    /// existing supervisor tick and keyframe signal, with at most three requests.
    pub fn observe_with_startup_recovery(
        &mut self,
        now: Instant,
        lifecycle: StreamLifecycleState,
        serial: u64,
        recover_first_video: bool,
    ) -> Action {
        match lifecycle {
            StreamLifecycleState::Connected => {
                let connected_at = *self.connected_at.get_or_insert(now);
                self.was_connected = true;
                if serial != self.last_serial {
                    self.last_serial = serial;
                    self.progress_at = Some(now);
                    self.keyframe_asked_at = None;
                    return Action::None;
                }
                if serial == 0 {
                    if now.duration_since(connected_at) >= NO_VIDEO_AFTER {
                        return self.reconnect(now, "no video arrived");
                    }
                    let thresholds = [3, 10, 17];
                    if recover_first_video
                        && self.startup_requests < thresholds.len()
                        && now.duration_since(connected_at)
                            >= Duration::from_secs(thresholds[self.startup_requests])
                    {
                        self.startup_requests += 1;
                        return Action::RequestKeyframe;
                    }
                    return Action::None;
                }
                let stalled = self
                    .progress_at
                    .map_or(Duration::ZERO, |t| now.duration_since(t));
                if stalled >= RECONNECT_AFTER {
                    return self.reconnect(now, "video stopped");
                }
                let ask_again = self
                    .keyframe_asked_at
                    .is_none_or(|at| now.duration_since(at) >= KEYFRAME_REPEAT);
                if stalled >= KEYFRAME_AFTER && ask_again {
                    self.keyframe_asked_at = Some(now);
                    return Action::RequestKeyframe;
                }
                Action::None
            }
            StreamLifecycleState::Failed if self.was_connected => {
                self.was_connected = false;
                self.reconnect(now, "connection lost")
            }
            _ => Action::None,
        }
    }

    fn reconnect(&mut self, now: Instant, reason: &'static str) -> Action {
        while self
            .attempts
            .front()
            .is_some_and(|t| now.duration_since(*t) > RECONNECT_WINDOW)
        {
            self.attempts.pop_front();
        }
        // Whatever happens, this stream is done being watched.
        self.connected_at = None;
        self.progress_at = None;
        self.last_serial = 0;
        self.was_connected = false;
        self.keyframe_asked_at = None;
        self.startup_requests = 0;
        if self.attempts.len() >= MAX_RECONNECTS {
            if !self.gave_up_logged {
                self.gave_up_logged = true;
                tracing::warn!(
                    target: "Stream",
                    "{reason}; not reconnecting again ({MAX_RECONNECTS} attempts in 5 minutes)"
                );
            }
            return Action::None;
        }
        self.attempts.push_back(now);
        Action::Reconnect(reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use StreamLifecycleState::*;

    #[test]
    fn first_video_requests_are_bounded_and_do_not_extend_deadline() {
        let t = Instant::now();
        let mut w = Watchdog::default();
        let mut requests = Vec::new();
        for sec in 0..20 {
            if w.observe_with_startup_recovery(t + Duration::from_secs(sec), Connected, 0, true)
                == Action::RequestKeyframe
            {
                requests.push(sec);
            }
        }
        assert_eq!(requests, [3, 10, 17]);
        assert_eq!(
            w.observe_with_startup_recovery(t + Duration::from_secs(20), Connected, 0, true),
            Action::Reconnect("no video arrived")
        );
        w.reset(true);
        assert_eq!(
            w.observe_with_startup_recovery(t + Duration::from_secs(21), Connected, 0, true),
            Action::None
        );
        assert_eq!(
            w.observe_with_startup_recovery(t + Duration::from_secs(24), Connected, 1, true),
            Action::None
        );
        assert_eq!(
            w.observe_with_startup_recovery(t + Duration::from_secs(27), Connected, 1, true),
            Action::RequestKeyframe
        );
    }

    #[test]
    fn stall_asks_for_a_keyframe_then_reconnects() {
        let t0 = Instant::now();
        let mut w = Watchdog::default();
        assert_eq!(w.observe(t0, Connected, 1), Action::None);
        assert_eq!(
            w.observe(t0 + Duration::from_millis(900), Connected, 1),
            Action::None
        );
        assert_eq!(
            w.observe(t0 + Duration::from_secs(1), Connected, 1),
            Action::RequestKeyframe
        );
        assert_eq!(
            w.observe(t0 + Duration::from_secs(2), Connected, 1),
            Action::None
        );
        // Still frozen: ask again rather than wait for the reconnect.
        assert_eq!(
            w.observe(t0 + Duration::from_secs(3), Connected, 1),
            Action::RequestKeyframe
        );
        assert_eq!(
            w.observe(t0 + Duration::from_secs(4), Connected, 1),
            Action::None
        );
        assert_eq!(
            w.observe(t0 + Duration::from_secs(10), Connected, 1),
            Action::Reconnect("video stopped")
        );
    }

    #[test]
    fn frames_resume_and_reset_the_stall() {
        let t0 = Instant::now();
        let mut w = Watchdog::default();
        w.observe(t0, Connected, 1);
        assert_eq!(
            w.observe(t0 + Duration::from_secs(4), Connected, 1),
            Action::RequestKeyframe
        );
        assert_eq!(
            w.observe(t0 + Duration::from_secs(5), Connected, 2),
            Action::None
        );
        assert_eq!(
            w.observe(t0 + Duration::from_secs(12), Connected, 3),
            Action::None
        );
    }

    #[test]
    fn grey_screen_reconnects_after_twenty_seconds() {
        let t0 = Instant::now();
        let mut w = Watchdog::default();
        assert_eq!(w.observe(t0, Connected, 0), Action::None);
        assert_eq!(
            w.observe(t0 + Duration::from_secs(19), Connected, 0),
            Action::None
        );
        assert_eq!(
            w.observe(t0 + Duration::from_secs(20), Connected, 0),
            Action::Reconnect("no video arrived")
        );
    }

    #[test]
    fn only_failures_after_connecting_reconnect() {
        let t0 = Instant::now();
        let mut w = Watchdog::default();
        assert_eq!(w.observe(t0, ConnectingWebRTC, 0), Action::None);
        assert_eq!(w.observe(t0, Failed, 0), Action::None);
        w.observe(t0, Connected, 5);
        assert_eq!(
            w.observe(t0, Failed, 5),
            Action::Reconnect("connection lost")
        );
        assert_eq!(w.observe(t0, Failed, 5), Action::None, "once per loss");
    }

    #[test]
    fn reconnects_are_limited() {
        let t0 = Instant::now();
        let mut w = Watchdog::default();
        for i in 0..MAX_RECONNECTS {
            w.observe(t0, Connected, 1);
            assert!(
                matches!(w.observe(t0, Failed, 1), Action::Reconnect(_)),
                "{i}"
            );
            w.reset(true);
        }
        w.observe(t0, Connected, 1);
        assert_eq!(w.observe(t0, Failed, 1), Action::None);
        let later = t0 + RECONNECT_WINDOW + Duration::from_secs(1);
        w.observe(later, Connected, 1);
        assert!(matches!(w.observe(later, Failed, 1), Action::Reconnect(_)));
    }
}
