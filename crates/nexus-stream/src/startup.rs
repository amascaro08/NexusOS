// NexusOS — GPL-3.0-only.
//! Bounded control-plane observations, independent of connection policy.
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

pub const RETAINED_ATTEMPTS: usize = 4;
pub const STAGES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Stage {
    Started,
    CleanupFinished,
    SessionCreated,
    Provisioned,
    LocalCandidates,
    SdpAnswer,
    CandidatesExchanged,
    PeerConnected,
}
impl Stage {
    pub const ALL: [Self; STAGES] = [
        Self::Started,
        Self::CleanupFinished,
        Self::SessionCreated,
        Self::Provisioned,
        Self::LocalCandidates,
        Self::SdpAnswer,
        Self::CandidatesExchanged,
        Self::PeerConnected,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Started => "Attempt started",
            Self::CleanupFinished => "Stale-session cleanup finished · best effort",
            Self::SessionCreated => "Session creation response",
            Self::Provisioned => "Provisioned + traversal preparation",
            Self::LocalCandidates => "Local description / candidates ready",
            Self::SdpAnswer => "SDP answer received",
            Self::CandidatesExchanged => "Candidate exchange succeeded",
            Self::PeerConnected => "Peer path confirmed · not first picture",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    InProgress,
    PeerConnected,
    Retrying,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    pub number: u32,
    /// Cumulative milliseconds since this attempt began. Missing is unobserved.
    pub stages_ms: [Option<u64>; STAGES],
    /// Time of terminal failure/retry/stop, not a connection latency measurement.
    pub ended_ms: Option<u64>,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    /// Oldest retained first, followed by empty slots. No identifiers or error text.
    pub attempts: [Option<Attempt>; RETAINED_ATTEMPTS],
    pub omitted_attempts: u64,
}

#[derive(Default)]
pub struct Tracker {
    history: History,
    token: u64,
    current: Option<(u64, Instant, usize)>,
}
impl Tracker {
    pub fn clear(&mut self) {
        self.history = History::default();
        self.current = None;
    }
    pub fn begin(&mut self, number: u32, now: Instant) -> u64 {
        self.token = self.token.wrapping_add(1);
        let slot = self
            .history
            .attempts
            .iter()
            .position(Option::is_none)
            .unwrap_or_else(|| {
                self.history.attempts.rotate_left(1);
                self.history.omitted_attempts = self.history.omitted_attempts.saturating_add(1);
                RETAINED_ATTEMPTS - 1
            });
        let mut stages_ms = [None; STAGES];
        stages_ms[Stage::Started as usize] = Some(0);
        self.history.attempts[slot] = Some(Attempt {
            number,
            stages_ms,
            ended_ms: None,
            outcome: Outcome::InProgress,
        });
        self.current = Some((self.token, now, slot));
        self.token
    }
    pub fn snapshot(&self) -> History {
        self.history
    }
    pub fn mark(&mut self, token: u64, stage: Stage, now: Instant) -> bool {
        let Some((current, start, slot)) = self.current else {
            return false;
        };
        if token != current || now < start {
            return false;
        }
        let attempt = self.history.attempts[slot].as_mut().unwrap();
        if attempt.ended_ms.is_some() || attempt.stages_ms[stage as usize].is_some() {
            return false;
        }
        let ms = millis(now.duration_since(start));
        if attempt
            .stages_ms
            .iter()
            .flatten()
            .any(|previous| *previous > ms)
        {
            return false;
        }
        attempt.stages_ms[stage as usize] = Some(ms);
        if stage == Stage::PeerConnected {
            attempt.outcome = Outcome::PeerConnected;
        }
        true
    }
    pub fn finish(&mut self, outcome: Outcome, now: Instant) {
        let Some((_, start, slot)) = self.current else {
            return;
        };
        let attempt = self.history.attempts[slot].as_mut().unwrap();
        if attempt.ended_ms.is_some() || now < start {
            return;
        }
        let ms = millis(now.duration_since(start));
        if attempt
            .stages_ms
            .iter()
            .flatten()
            .any(|previous| *previous > ms)
        {
            return;
        }
        attempt.ended_ms = Some(ms);
        attempt.outcome = outcome;
    }
}
fn millis(duration: std::time::Duration) -> u64 {
    duration.as_millis().min(u128::from(u64::MAX)) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn cumulative_milestones_are_once_only_and_missing_is_not_zero() {
        let t = Instant::now();
        let mut tracker = Tracker::default();
        let token = tracker.begin(1, t);
        assert!(tracker.mark(
            token,
            Stage::CleanupFinished,
            t + Duration::from_millis(100)
        ));
        assert!(!tracker.mark(token, Stage::CleanupFinished, t + Duration::from_secs(2)));
        assert!(!tracker.mark(token, Stage::SessionCreated, t + Duration::from_millis(50)));
        assert!(tracker.mark(token, Stage::PeerConnected, t + Duration::from_millis(750)));
        let a = tracker.snapshot().attempts[0].unwrap();
        assert_eq!(a.stages_ms[1], Some(100));
        assert_eq!(a.stages_ms[2], None);
        assert_eq!(a.stages_ms[7], Some(750));
        assert_eq!(a.ended_ms, None);
        assert_eq!(a.outcome, Outcome::PeerConnected);
    }
    #[test]
    fn stale_async_milestones_cannot_modify_retry_or_new_flow() {
        let t = Instant::now();
        let mut tracker = Tracker::default();
        let old = tracker.begin(1, t);
        tracker.finish(Outcome::Retrying, t + Duration::from_secs(1));
        let next = tracker.begin(2, t + Duration::from_secs(3));
        assert!(!tracker.mark(old, Stage::PeerConnected, t + Duration::from_secs(4)));
        assert!(tracker.mark(next, Stage::CleanupFinished, t + Duration::from_secs(4)));
        assert_eq!(
            tracker.snapshot().attempts[0].unwrap().outcome,
            Outcome::Retrying
        );
        assert_eq!(
            tracker.snapshot().attempts[1].unwrap().stages_ms[1],
            Some(1000)
        );
        tracker.clear();
        let fresh = tracker.begin(1, t);
        assert_ne!(fresh, old);
        assert_ne!(fresh, next);
        assert!(!tracker.mark(next, Stage::PeerConnected, t));
    }
    #[test]
    fn failure_and_disconnect_retain_last_reached_stage_without_fabricating_success() {
        let t = Instant::now();
        let mut tracker = Tracker::default();
        let token = tracker.begin(1, t);
        tracker.mark(token, Stage::SdpAnswer, t + Duration::from_secs(2));
        tracker.finish(Outcome::Failed, t + Duration::from_secs(3));
        tracker.finish(Outcome::Stopped, t + Duration::from_secs(4));
        assert!(!tracker.mark(
            token,
            Stage::CandidatesExchanged,
            t + Duration::from_secs(5)
        ));
        let a = tracker.snapshot().attempts[0].unwrap();
        assert_eq!(a.outcome, Outcome::Failed);
        assert_eq!(a.ended_ms, Some(3000));
        assert_eq!(a.stages_ms[6], None);
        assert_eq!(a.stages_ms[7], None);
    }
    #[test]
    fn history_has_fixed_capacity_and_retains_latest_attempts() {
        let t = Instant::now();
        let mut tracker = Tracker::default();
        for i in 1..=100 {
            tracker.begin(i, t);
            tracker.finish(Outcome::Failed, t);
        }
        let history = tracker.snapshot();
        assert_eq!(history.omitted_attempts, 96);
        assert_eq!(
            history.attempts.map(|a| a.unwrap().number),
            [97, 98, 99, 100]
        );
        let json = serde_json::to_string(&history).unwrap();
        assert_eq!(serde_json::from_str::<History>(&json).unwrap(), history);
        assert!(json.len() < 1500);
    }
}
