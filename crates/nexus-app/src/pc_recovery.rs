// NexusOS — GPL-3.0-only.
//! Conservative retry budget. Setup/authentication failures never start a loop.
use std::time::{Duration, Instant};
#[derive(Default)]
pub struct Recovery {
    retries: u8,
    connected: Option<Instant>,
    stable_since: Option<Instant>,
    last_serial: u64,
    fresh: Option<Instant>,
}
impl Recovery {
    pub fn observe(&mut self, now: Instant, serial: u64) {
        if self.connected.is_none() {
            self.connected = Some(now);
        }
        if serial > 0 && self.last_serial != serial {
            if self
                .fresh
                .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(2))
            {
                self.stable_since = Some(now);
            }
            self.last_serial = serial;
            self.fresh = Some(now);
        }
        if self
            .fresh
            .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(2))
        {
            self.stable_since = None;
        }
        if self
            .stable_since
            .is_some_and(|at| now.saturating_duration_since(at) >= Duration::from_secs(30))
        {
            self.retries = 0;
        }
    }
    pub fn interrupted(&mut self, now: Instant, enabled: bool) -> Option<Instant> {
        self.connected.take()?;
        self.stable_since = None;
        self.last_serial = 0;
        self.fresh = None;
        if !enabled || self.retries >= 3 {
            return None;
        }
        let delay = [1, 3, 7][usize::from(self.retries)];
        self.retries += 1;
        Some(now + Duration::from_secs(delay))
    }
    pub fn attempt(&self) -> u8 {
        self.retries
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_retries_setup_and_bounds_repeated_interruptions() {
        let now = Instant::now();
        let mut r = Recovery::default();
        assert!(r.interrupted(now, true).is_none());
        for delay in [1, 3, 7] {
            r.observe(now, 1);
            assert_eq!(
                r.interrupted(now, true),
                Some(now + Duration::from_secs(delay))
            );
            assert!(r.interrupted(now, true).is_none());
        }
        r.observe(now, 1);
        assert!(r.interrupted(now, true).is_none());
    }
    #[test]
    fn stable_fresh_video_rearms_but_stale_video_does_not() {
        let now = Instant::now();
        let mut r = Recovery::default();
        r.observe(now, 1);
        r.interrupted(now, true);
        r.observe(now, 1);
        r.observe(now + Duration::from_secs(31), 1);
        assert_eq!(r.attempt(), 1);
        r.observe(now + Duration::from_secs(32), 60);
        assert_eq!(
            r.attempt(),
            1,
            "one fresh frame after a stall is not stability"
        );
        for second in 33..=62 {
            r.observe(now + Duration::from_secs(second), second + 60);
        }
        assert_eq!(r.attempt(), 0);
        assert!(r.interrupted(now, false).is_none());
    }
}
