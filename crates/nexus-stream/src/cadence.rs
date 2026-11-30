//! Bounded, single-owner cadence measurements. Recording is allocation-free and O(1);
//! sorting happens only when the transport publishes its periodic diagnostics.

/// Most recent intervals retained per stage (about 4 seconds at 60 FPS).
pub const CAPACITY: usize = 256;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CadenceStats {
    /// Zero means no interval has been observed, not a measured zero latency.
    pub samples: usize,
    pub avg_ms: f64,
    pub p50_ms: u64,
    pub p95_ms: u64,
    pub p99_ms: u64,
    pub max_ms: u64,
}

pub struct Cadence {
    last_ms: Option<u64>,
    intervals: [u64; CAPACITY],
    count: usize,
    next: usize,
}

impl Default for Cadence {
    fn default() -> Self {
        Self {
            last_ms: None,
            intervals: [0; CAPACITY],
            count: 0,
            next: 0,
        }
    }
}

impl Cadence {
    pub fn record(&mut self, now_ms: u64) {
        if let Some(last) = self.last_ms.replace(now_ms) {
            let Some(interval) = now_ms.checked_sub(last) else {
                // A discontinuous clock starts a fresh observation window.
                *self = Self::default();
                self.last_ms = Some(now_ms);
                return;
            };
            self.intervals[self.next] = interval;
            self.next = (self.next + 1) % CAPACITY;
            self.count = (self.count + 1).min(CAPACITY);
        }
    }

    pub fn snapshot(&self) -> CadenceStats {
        if self.count == 0 {
            return CadenceStats::default();
        }
        let mut sorted = self.intervals;
        let samples = &mut sorted[..self.count];
        samples.sort_unstable();
        // Nearest-rank percentiles; include zero-length intervals from burst releases.
        let percentile = |rank: usize| samples[(rank * self.count).div_ceil(100) - 1];
        CadenceStats {
            samples: self.count,
            avg_ms: samples.iter().map(|v| *v as f64).sum::<f64>() / self.count as f64,
            p50_ms: percentile(50),
            p95_ms: percentile(95),
            p99_ms: percentile(99),
            max_ms: samples[self.count - 1],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_and_stall_are_retained_without_inventing_display_measurements() {
        let mut cadence = Cadence::default();
        cadence.record(0);
        assert_eq!(cadence.snapshot(), CadenceStats::default());
        for t in [0, 16, 32, 132] {
            cadence.record(t);
        }
        let s = cadence.snapshot();
        assert_eq!(s.samples, 4);
        assert_eq!(s.avg_ms, 33.0);
        assert_eq!(
            (s.p50_ms, s.p95_ms, s.p99_ms, s.max_ms),
            (16, 100, 100, 100)
        );
    }

    #[test]
    fn old_stalls_are_evicted_and_clock_discontinuities_reset() {
        let mut cadence = Cadence::default();
        cadence.record(0);
        cadence.record(1000);
        for i in 1..=CAPACITY as u64 {
            cadence.record(1000 + i * 16);
        }
        let s = cadence.snapshot();
        assert_eq!(s.samples, CAPACITY);
        assert_eq!(s.max_ms, 16);
        cadence.record(1);
        assert_eq!(cadence.snapshot().samples, 0);
        cadence.record(18);
        assert_eq!(cadence.snapshot().avg_ms, 17.0);
    }
}
