//! Loss-aware bitrate limit for the REMB the pipeline sends.
//!
//! The sender treats REMB as a ceiling. Asking for the configured maximum regardless of
//! the link leaves any reduction to the sender, which only sees the loss the receiver
//! reports after retransmits repaired it. On a lossy link that keeps the stream at a
//! bitrate where every frame is many packets and a single unrecovered one freezes the
//! picture until a keyframe. This controller lowers the ceiling while packets are being
//! lost and raises it again when the link is clean, trading sharpness for a picture that
//! keeps moving.
//!
//! It is the classic loss-based rule (multiplicative decrease, slow increase) once per
//! REMB interval:
//!
//! | interval                                              | limit                         |
//! |-------------------------------------------------------|-------------------------------|
//! | loss at or above [`HIGH_LOSS`]                        | lowered                       |
//! | a frame was dropped and loss is above [`LOW_LOSS`]    | lowered                       |
//! | loss at or below [`LOW_LOSS`]                         | raised by 8 % plus 100 kbit/s |
//! | otherwise                                             | held                          |

/// Loss at or below this is a clean link: the limit climbs.
pub const LOW_LOSS: f32 = 0.01;
/// Loss at or above this lowers the limit.
pub const HIGH_LOSS: f32 = 0.05;
/// Loss at or above this lowers the limit harder.
const HEAVY_LOSS: f32 = 0.20;
/// The limit never goes below this (or the configured maximum, when that is lower).
const FLOOR_BPS: u32 = 2_000_000;

/// What the link did during one REMB interval.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Interval {
    /// Fraction of video packets that did not arrive first time (`0.0..=1.0`),
    /// before retransmits.
    pub loss: f32,
    /// Frames given up on (each one froze the picture until a keyframe).
    pub frames_dropped: u32,
    /// Bitrate that actually arrived, 0 when unknown.
    pub received_bps: u32,
}

/// The bitrate ceiling to ask the sender for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BitrateController {
    max_bps: u32,
    target_bps: u32,
}

impl BitrateController {
    pub fn new(max_bps: u32) -> Self {
        Self {
            max_bps,
            target_bps: max_bps,
        }
    }

    /// Changes the configured maximum; the limit starts over from it.
    pub fn set_max(&mut self, max_bps: u32) {
        *self = Self::new(max_bps);
    }

    /// Forgets the link's history (a new stream).
    pub fn reset(&mut self) {
        self.target_bps = self.max_bps;
    }

    /// The ceiling to send.
    pub fn target_bps(&self) -> u32 {
        self.target_bps
    }

    pub fn max_bps(&self) -> u32 {
        self.max_bps
    }

    /// Whether the ceiling is below the configured maximum.
    pub fn is_limiting(&self) -> bool {
        self.target_bps < self.max_bps
    }

    /// Folds one interval in and returns the new ceiling.
    pub fn update(&mut self, interval: Interval) -> u32 {
        let floor = FLOOR_BPS.min(self.max_bps);
        let lossy =
            interval.loss >= HIGH_LOSS || (interval.frames_dropped > 0 && interval.loss > LOW_LOSS);
        if lossy {
            // Start from what actually arrived: lowering a ceiling the sender is not
            // reaching changes nothing. A stalled interval reads artificially low, so
            // one step never more than halves the base.
            let base = match interval.received_bps {
                0 => self.target_bps,
                received => self.target_bps.min(received.max(self.target_bps / 2)),
            };
            let factor = if interval.loss >= HEAVY_LOSS {
                0.7
            } else {
                0.85
            };
            self.target_bps = ((f64::from(base) * factor) as u32).max(floor);
        } else if interval.loss <= LOW_LOSS {
            let raised = (f64::from(self.target_bps) * 1.08) as u32 + 100_000;
            self.target_bps = raised.min(self.max_bps);
        }
        self.target_bps = self.target_bps.clamp(floor, self.max_bps);
        self.target_bps
    }
}

/// Receiver evidence for one sampled REMB interval. No render/decode workload is
/// accepted here: a local GPU stall alone must never be called network congestion.
#[derive(Debug, Clone, Copy, Default)]
pub struct NetworkInterval {
    pub rtt_ms: Option<f64>,
    pub packets: u32,
    pub lost: u32,
    /// Generic NACK feedback items, not a count of retransmitted packets.
    pub nack_items: u32,
    pub frames_dropped: u32,
    pub received_bps: u32,
    /// First observed RTP packet to assemblable access unit; includes source pacing.
    pub assembly_ms: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Decision {
    #[default]
    Hold,
    Loss,
    SustainedRecoveryPressure,
    StableRecovery,
    InsufficientEvidence,
}

/// Experimental network-only policy, sampled at the existing one-second REMB
/// cadence. Two pressured windows are required without high loss. Increases need
/// three clean windows and a three-window recovery cooldown; decreases have a
/// three-window cooldown except for heavy loss. All memory and arithmetic are bounded.
#[derive(Debug, Clone)]
pub struct AdaptiveBitrate {
    baseline_rtt: Option<f64>,
    legacy: BitrateController,
    pressure: u8,
    clean: u8,
    cooldown: u8,
    decision: Decision,
}

impl AdaptiveBitrate {
    pub fn new(max_bps: u32) -> Self {
        Self {
            baseline_rtt: None,
            legacy: BitrateController::new(max_bps),
            pressure: 0,
            clean: 0,
            cooldown: 0,
            decision: Decision::Hold,
        }
    }

    pub fn target_bps(&self) -> u32 {
        self.legacy.target_bps()
    }
    pub fn decision(&self) -> Decision {
        self.decision
    }

    pub fn update(&mut self, sample: NetworkInterval) -> u32 {
        self.decision = Decision::Hold;
        let total = u64::from(sample.packets) + u64::from(sample.lost);
        // Empty/undersampled windows do not age cooldowns or qualify as clean.
        if total < 50 || !sample.assembly_ms.is_finite() || sample.assembly_ms < 0.0 {
            self.clean = 0;
            self.pressure = 0;
            self.decision = Decision::InsufficientEvidence;
            return self.target_bps();
        }
        let loss = f64::from(sample.lost) / total as f64;
        let rtt_rising = sample
            .rtt_ms
            .filter(|rtt| rtt.is_finite() && *rtt > 0.0 && *rtt <= 60_000.0)
            .is_some_and(|rtt| {
                let baseline = self.baseline_rtt.get_or_insert(rtt);
                let rising = rtt > *baseline * 1.5 && rtt > *baseline + 15.0;
                *baseline = baseline.min(rtt);
                rising
            });
        let recovery = (sample.nack_items >= 2 && sample.assembly_ms >= 20.0)
            || (rtt_rising && (sample.nack_items > 0 || loss > 0.005));
        let pressured = recovery || (sample.frames_dropped > 0 && loss > 0.01);
        self.pressure = if pressured {
            self.pressure.saturating_add(1).min(2)
        } else {
            0
        };
        let high_loss = loss >= 0.05;
        let heavy_loss = loss >= 0.20;
        let cooling = self.cooldown > 0;
        self.cooldown = self.cooldown.saturating_sub(1);
        if (high_loss || self.pressure >= 2) && (!cooling || heavy_loss) {
            let current = self.target_bps();
            let base = if sample.received_bps == 0 {
                current
            } else {
                current.min(sample.received_bps.max(current / 2))
            };
            let percent = if heavy_loss { 70 } else { 85 };
            self.legacy.target_bps = ((u64::from(base) * percent / 100) as u32)
                .clamp(FLOOR_BPS.min(self.legacy.max_bps), self.legacy.max_bps);
            self.cooldown = 3;
            self.clean = 0;
            self.pressure = 0;
            self.decision = if high_loss {
                Decision::Loss
            } else {
                Decision::SustainedRecoveryPressure
            };
        } else if loss <= 0.01 && sample.nack_items == 0 && sample.frames_dropped == 0 {
            self.clean = self.clean.saturating_add(1).min(3);
            if !cooling && self.clean >= 3 {
                self.legacy.target_bps = (u64::from(self.target_bps()) * 103 / 100 + 50_000)
                    .min(u64::from(self.legacy.max_bps))
                    as u32;
                self.decision = Decision::StableRecovery;
            }
        } else {
            self.clean = 0;
        }
        self.target_bps()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: u32 = 20_000_000;

    #[test]
    fn rising_rtt_requires_correlated_network_evidence_before_lowering() {
        let mut c = AdaptiveBitrate::new(MAX);
        let mut sample = network(0, 0, 0.0);
        sample.rtt_ms = Some(20.0);
        assert_eq!(c.update(sample), MAX);
        sample.rtt_ms = Some(100.0);
        for _ in 0..8 {
            assert_eq!(c.update(sample), MAX);
        }
        sample.nack_items = 1;
        assert_eq!(c.update(sample), MAX);
        assert!(c.update(sample) < MAX);
    }

    fn network(lost: u32, nacks: u32, assembly_ms: f64) -> NetworkInterval {
        NetworkInterval {
            packets: 1000 - lost,
            lost,
            nack_items: nacks,
            assembly_ms,
            received_bps: 15_000_000,
            ..Default::default()
        }
    }

    #[test]
    fn adaptive_requires_sustained_recovery_pressure_and_ignores_local_stalls() {
        let mut c = AdaptiveBitrate::new(MAX);
        // A source/decoder/render pause alone is not network congestion.
        for _ in 0..30 {
            assert_eq!(c.update(network(0, 0, 415.0)), MAX);
        }
        assert_eq!(c.update(network(0, 4, 30.0)), MAX);
        assert_eq!(c.update(network(0, 0, 30.0)), MAX);
        assert_eq!(c.update(network(0, 4, 30.0)), MAX);
        assert_eq!(c.update(network(0, 4, 30.0)), 12_750_000);
        assert_eq!(c.decision(), Decision::SustainedRecoveryPressure);
        let lowered = c.target_bps();
        for _ in 0..3 {
            assert_eq!(c.update(network(0, 4, 30.0)), lowered);
        }
        assert!(c.update(network(0, 4, 30.0)) < lowered);
    }

    #[test]
    fn adaptive_cooldown_and_clean_windows_prevent_a_sawtooth() {
        let mut c = AdaptiveBitrate::new(MAX);
        let lowered = c.update(network(50, 3, 0.0));
        assert!(lowered < MAX, "exact 5% boundary is lossy");
        for _ in 0..3 {
            assert_eq!(c.update(network(0, 0, 0.0)), lowered);
        }
        let next = c.update(network(0, 0, 0.0));
        assert_eq!(next, lowered * 103 / 100 + 50_000);
        assert_eq!(c.decision(), Decision::StableRecovery);
        for _ in 0..100 {
            c.update(network(0, 0, 0.0));
        }
        assert_eq!(c.target_bps(), MAX);
        for _ in 0..100 {
            c.update(network(0, 4, 40.0));
            c.update(network(0, 0, 0.0));
        }
        assert_eq!(
            c.target_bps(),
            MAX,
            "isolated pressure must not ratchet the limit down"
        );
    }

    #[test]
    fn adaptive_invalid_or_missing_samples_cannot_count_towards_recovery() {
        let mut c = AdaptiveBitrate::new(MAX);
        let lowered = c.update(network(200, 4, 50.0));
        for bad in [f64::NAN, f64::INFINITY, -1.0] {
            assert_eq!(c.update(network(0, 0, bad)), lowered);
            assert_eq!(c.decision(), Decision::InsufficientEvidence);
        }
        for _ in 0..100 {
            assert_eq!(c.update(NetworkInterval::default()), lowered);
        }
        for _ in 0..3 {
            assert_eq!(c.update(network(0, 0, 0.0)), lowered);
        }
        assert!(c.update(network(0, 0, 0.0)) > lowered);
    }

    #[test]
    fn adaptive_heavy_loss_bypasses_cooldown_and_ceiling_arithmetic_cannot_overflow() {
        for max in [0, 1_500_000, MAX, u32::MAX] {
            let mut c = AdaptiveBitrate::new(max);
            c.update(network(50, 2, 30.0));
            let before = c.target_bps();
            let after = c.update(network(200, 4, 80.0));
            assert!(after <= before);
            assert!(after >= FLOOR_BPS.min(max));
            for _ in 0..1000 {
                assert!(c.update(network(0, 0, 0.0)) <= max);
            }
        }
    }

    fn interval(loss: f32, frames_dropped: u32, received_bps: u32) -> Interval {
        Interval {
            loss,
            frames_dropped,
            received_bps,
        }
    }

    #[test]
    fn a_clean_link_keeps_the_maximum() {
        let mut c = BitrateController::new(MAX);
        for _ in 0..10 {
            assert_eq!(c.update(interval(0.0, 0, 15_000_000)), MAX);
        }
        assert!(!c.is_limiting());
        // A stray lost frame without measurable loss is not a lossy link.
        assert_eq!(c.update(interval(0.002, 1, 15_000_000)), MAX);
        // Moderate loss holds.
        assert_eq!(c.update(interval(0.03, 0, 15_000_000)), MAX);
    }

    #[test]
    fn loss_lowers_the_limit_from_what_arrives() {
        let mut c = BitrateController::new(MAX);
        // 8 % loss while 12 Mbit/s arrive: 85 % of that, not of the 20 Mbit/s ceiling.
        assert_eq!(c.update(interval(0.08, 0, 12_000_000)), 10_200_000);
        assert!(c.is_limiting());
        // Heavy loss cuts harder.
        assert_eq!(c.update(interval(0.25, 0, 10_000_000)), 7_000_000);
        // A dropped frame with some loss lowers it too.
        assert_eq!(c.update(interval(0.02, 1, 7_000_000)), 5_950_000);
        // Without a measurement the previous limit is the base.
        assert_eq!(c.update(interval(0.08, 0, 0)), 5_057_500);
    }

    #[test]
    fn a_stalled_interval_cannot_collapse_the_limit() {
        let mut c = BitrateController::new(MAX);
        // Almost nothing arrived during a freeze: the base is half the limit at worst.
        assert_eq!(c.update(interval(0.10, 3, 500_000)), 8_500_000);
    }

    #[test]
    fn the_limit_has_a_floor_and_climbs_back() {
        let mut c = BitrateController::new(MAX);
        for _ in 0..40 {
            c.update(interval(0.30, 2, 1_000_000));
        }
        assert_eq!(c.target_bps(), FLOOR_BPS);
        // Clean again: 8 % plus 100 kbit/s a second, back to the maximum.
        assert_eq!(c.update(interval(0.0, 0, 2_000_000)), 2_260_000);
        let mut seconds = 1;
        while c.is_limiting() {
            c.update(interval(0.0, 0, c.target_bps()));
            seconds += 1;
        }
        assert_eq!(c.target_bps(), MAX);
        assert!((20..=30).contains(&seconds), "took {seconds} s");
    }

    #[test]
    fn a_low_maximum_is_its_own_floor() {
        let mut c = BitrateController::new(1_500_000);
        assert_eq!(c.update(interval(0.5, 5, 1_000_000)), 1_500_000);
        assert!(!c.is_limiting());
        c.set_max(MAX);
        assert_eq!(c.target_bps(), MAX);
        c.update(interval(0.10, 0, 10_000_000));
        c.reset();
        assert_eq!(c.target_bps(), MAX);
    }
}
