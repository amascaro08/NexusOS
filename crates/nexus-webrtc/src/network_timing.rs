// NexusOS — GPL-3.0-only.
//! Bounded local stats queries. No STUN probes, account data or candidate addresses
//! are added to diagnostics. RTT is the selected pair's reported STUN measurement.
use rtc::statistics::{
    report::{RTCStatsReport, RTCStatsReportEntry},
    stats::ice_candidate_pair::RTCStatsIceCandidatePairState,
};
use std::time::{Duration, Instant};

const QUERY_INTERVAL: Duration = Duration::from_secs(1);
const MAX_AGE: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(crate) struct TimingCache {
    requested: Option<Instant>,
    pending: bool,
    observed: Option<Instant>,
    response: Option<(u64, u64)>,
    rtt_ms: Option<f64>,
}
impl TimingCache {
    pub fn request(&mut self, now: Instant) -> bool {
        if self.pending
            || self
                .requested
                .is_some_and(|last| now.saturating_duration_since(last) < QUERY_INTERVAL)
        {
            return false;
        }
        self.requested = Some(now);
        self.pending = true;
        true
    }
    pub fn complete(&mut self, now: Instant, sample: Option<(u64, u64, f64)>) {
        self.pending = false;
        if let Some((pair, responses, rtt)) = sample {
            if self.response != Some((pair, responses)) {
                self.response = Some((pair, responses));
                self.observed = Some(now);
                self.rtt_ms = Some(rtt);
            }
        } else {
            self.rtt_ms = None;
            self.observed = None;
        }
    }
    pub fn value(&self, now: Instant) -> Option<f64> {
        self.observed
            .filter(|at| now >= *at && now.duration_since(*at) <= MAX_AGE)
            .and(self.rtt_ms)
    }
}

fn valid_rtt(seconds: f64, succeeded: bool, nominated: bool, responses: u64) -> Option<f64> {
    (succeeded
        && nominated
        && responses > 0
        && seconds.is_finite()
        && seconds > 0.0
        && seconds <= 60.0)
        .then_some(seconds * 1000.0)
}

pub(crate) fn selected_rtt(report: &RTCStatsReport) -> Option<(u64, u64, f64)> {
    use std::hash::{Hash, Hasher};
    let id = &report.transport()?.selected_candidate_pair_id;
    let RTCStatsReportEntry::IceCandidatePair(pair) = report.get(id)? else {
        return None;
    };
    let rtt = valid_rtt(
        pair.current_round_trip_time,
        pair.state == RTCStatsIceCandidatePairState::Succeeded,
        pair.nominated,
        pair.responses_received,
    )?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut hash);
    Some((hash.finish(), pair.responses_received, rtt))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stats_query_is_single_flight_bounded_and_repeated_reports_do_not_refresh_age() {
        let now = Instant::now();
        let mut c = TimingCache::default();
        assert!(c.request(now));
        assert!(!c.request(now + Duration::from_secs(2)));
        c.complete(now, Some((1, 1, 25.0)));
        assert_eq!(c.value(now), Some(25.0));
        assert!(!c.request(now + Duration::from_millis(999)));
        assert!(c.request(now + Duration::from_secs(1)));
        c.complete(now + Duration::from_secs(1), Some((1, 1, 25.0)));
        assert_eq!(c.value(now + Duration::from_secs(31)), None);
        c.complete(now + Duration::from_secs(32), Some((1, 2, 40.0)));
        assert_eq!(c.value(now + Duration::from_secs(32)), Some(40.0));
        c.complete(now + Duration::from_secs(33), None);
        assert_eq!(c.value(now + Duration::from_secs(33)), None);
        assert!(c.request(now + Duration::from_secs(33)));
    }
    #[test]
    fn unconfirmed_zero_and_invalid_measurements_remain_unavailable() {
        assert_eq!(selected_rtt(&RTCStatsReport::default()), None);
        assert_eq!(valid_rtt(0.025, true, true, 1), Some(25.0));
        for v in [0.0, -1.0, f64::NAN, f64::INFINITY, 61.0] {
            assert_eq!(valid_rtt(v, true, true, 1), None);
        }
        assert_eq!(valid_rtt(0.025, false, true, 1), None);
        assert_eq!(valid_rtt(0.025, true, false, 1), None);
        assert_eq!(valid_rtt(0.025, true, true, 0), None);
    }
}
