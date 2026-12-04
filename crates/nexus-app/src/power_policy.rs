// NexusOS — GPL-3.0-only.
//! Explicit streaming power modes. Adaptive trials preserve requested video quality.
//! No synthetic value is reported as measured battery-life improvement.
use nexus_platform::perf::TdpLimits;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Adaptive,
    Performance,
    Balanced,
    Endurance,
    #[default]
    #[serde(other)]
    Manual,
}
impl Mode {
    pub const ALL: [Self; 5] = [
        Self::Manual,
        Self::Adaptive,
        Self::Performance,
        Self::Balanced,
        Self::Endurance,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Adaptive => "adaptive",
            Self::Performance => "performance",
            Self::Balanced => "balanced",
            Self::Endurance => "endurance",
        }
    }
    pub fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|m| m.id() == id)
            .unwrap_or_default()
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual power settings",
            Self::Adaptive => "Adaptive (experimental)",
            Self::Performance => "Performance",
            Self::Balanced => "Balanced",
            Self::Endurance => "Endurance",
        }
    }
    /// Explicit fixed streaming targets, bounded by valid advertised hardware limits.
    pub fn fixed_watts(self, limits: TdpLimits) -> Option<u32> {
        if !valid_limits(limits) {
            return None;
        }
        let watts = match self {
            Self::Performance => 25,
            Self::Balanced => 15,
            Self::Endurance => 10,
            _ => return None,
        };
        Some(watts.clamp(limits.min, limits.max))
    }
}
fn valid_limits(l: TdpLimits) -> bool {
    l.min > 0 && l.min < l.max && l.max <= 100 && (l.min..=l.max).contains(&l.current)
}

#[derive(Debug, Clone, Copy)]
pub struct ControlAck {
    pub requested: f64,
    pub watts: u32,
    pub accepted: bool,
}
/// An input is freshly sampled existing telemetry, never inferred display timing.
#[derive(Debug, Clone, Copy)]
pub struct Evidence {
    pub now: f64,
    pub control: Option<ControlAck>,
    pub sample: f64,
    pub fresh: bool,
    pub limits: Option<TdpLimits>,
    pub unplugged: bool,
    pub healthy: bool,
    pub headroom: bool,
    pub safe_to_restore: bool,
    pub battery_watts: Option<f64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub expected: u32,
    pub watts: u32,
}
#[derive(Debug, Clone, Copy)]
struct Trial {
    before: u32,
    after: u32,
    baseline: f64,
    started: f64,
    acknowledged: bool,
}
#[derive(Debug, Default, Clone)]
pub struct Adaptive {
    pub status: String,
    last_sample: Option<f64>,
    last_now: Option<f64>,
    good_since: Option<f64>,
    trial: Option<Trial>,
    expected: Option<u32>,
    cooldown_until: f64,
    stopped: bool,
    anchor: Option<u32>,
    trials: u8,
    resume_after: f64,
}
impl Adaptive {
    /// Menus change the local rendering workload. Discard a trial instead of
    /// treating hidden video as playback failure or learning from menu power draw.
    pub fn pause(&mut self, mut e: Evidence) -> Option<Step> {
        if !e.now.is_finite() || !e.sample.is_finite() {
            self.stop("Adaptive paused: invalid measurement clock.");
            return None;
        }
        e.safe_to_restore &= e.fresh && e.sample <= e.now && e.now - e.sample <= 12.5;
        self.good_since = None;
        self.last_sample = None;
        self.resume_after = e.now + 3.0;
        if self.stopped {
            return None;
        }
        if let Some(trial) = self.trial {
            let step = self.rollback(trial, e, "Local menus interrupted the trial.");
            if step.is_some() {
                self.status = "A local menu interrupted the trial. Restoring the pre-trial cap; further trials stop for this session.".into();
            }
            return step;
        }
        self.status = "Adaptive paused in local menus. Requested stream quality is unchanged; fresh gameplay evidence is required after returning.".into();
        None
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    fn stop(&mut self, reason: &str) {
        self.stopped = true;
        self.trial = None;
        self.good_since = None;
        self.status = reason.into();
    }
    fn rollback(&mut self, trial: Trial, e: Evidence, reason: &str) -> Option<Step> {
        // Never overwrite an external power change or increase power during thermal uncertainty.
        if e.safe_to_restore
            && e.limits.is_some_and(|l| {
                valid_limits(l)
                    && (l.current == trial.after
                        || (!trial.acknowledged && l.current == trial.before))
            })
        {
            self.trial = None;
            self.good_since = None;
            self.expected = Some(trial.before);
            self.cooldown_until = e.now + 180.0;
            self.stopped = true;
            self.status = format!(
                "{reason} Restoring {} W; adaptive trials stop for this session.",
                trial.before
            );
            Some(Step {
                expected: trial.after,
                watts: trial.before,
            })
        } else {
            self.stop("Adaptive paused: thermal evidence is unavailable/hot or power was changed externally. No automatic power increase.");
            None
        }
    }
    pub fn observe(&mut self, mut e: Evidence) -> Option<Step> {
        if self.stopped {
            return None;
        }
        if !e.now.is_finite()
            || !e.sample.is_finite()
            || self.last_now.is_some_and(|last| e.now < last)
        {
            self.stop("Adaptive paused: invalid measurement clock.");
            return None;
        }
        self.last_now = Some(e.now);
        if e.now < self.resume_after {
            return None;
        }
        e.fresh &= e.sample <= e.now && e.now - e.sample <= 12.5;
        e.safe_to_restore &= e.fresh;
        if let Some(trial) = self.trial
            && (!e.fresh || !e.unplugged || !e.healthy || !e.headroom)
        {
            return self.rollback(trial, e, "Playback, power or sensor conditions changed.");
        }
        let Some(limits) = e.limits.filter(|l| valid_limits(*l)) else {
            self.good_since = None;
            self.status = "Adaptive waiting: valid supported power limits are unavailable.".into();
            return None;
        };
        if let Some(mut trial) = self.trial {
            if !trial.acknowledged {
                let acknowledgement = e.control.filter(|a| {
                    a.requested.is_finite()
                        && a.requested >= trial.started
                        && a.requested <= e.now
                        && a.watts == trial.after
                });
                if acknowledgement.is_some_and(|a| !a.accepted) {
                    self.stop("Adaptive stopped: the power change failed. No lower limit is treated as an accepted trial.");
                    return None;
                }
                if acknowledgement.is_none() {
                    if e.now - trial.started > 15.0 {
                        return self.rollback(trial, e, "No matching control acknowledgement arrived; cancelling a possibly queued trial.");
                    }
                    return None;
                }
            }
            if limits.current == trial.before && !trial.acknowledged {
                if e.now - trial.started > 15.0 {
                    return self.rollback(trial, e, "The trial was not confirmed within 15 seconds; cancelling any queued change.");
                }
                return None;
            }
            if limits.current != trial.after {
                self.stop("Adaptive stopped: another power control changed the limit. Manual changes are preserved.");
                return None;
            }
            if !trial.acknowledged {
                trial.acknowledged = true;
                trial.started = e.now;
                self.trial = Some(trial);
            }
            if e.now - trial.started < 65.0 {
                return None;
            }
            let Some(watts) = e.battery_watts.filter(|w| w.is_finite() && *w >= 0.1) else {
                if e.now - trial.started > 120.0 {
                    return self.rollback(
                        trial,
                        e,
                        "No stable post-change battery observation became available.",
                    );
                }
                return None;
            };
            // At least 0.3 W AND 3% of baseline, observational evidence only.
            if trial.baseline - watts < 0.3_f64.max(trial.baseline * 0.03) {
                return self.rollback(
                    trial,
                    e,
                    "Battery draw did not show a meaningful reduction under observed conditions.",
                );
            }
            self.trial = None;
            self.expected = Some(trial.after);
            self.good_since = None;
            self.cooldown_until = e.now + 90.0;
            self.status = format!(
                "Keeping {} W: stable playback and lower observed battery draw. This is not a controlled battery-life result.",
                trial.after
            );
            return None;
        }
        if self
            .expected
            .is_some_and(|expected| limits.current != expected)
        {
            self.stop("Adaptive stopped: power was changed externally or a restore failed. Manual changes are preserved.");
            return None;
        }
        if (!e.fresh || !e.unplugged || !e.healthy || !e.headroom)
            && let Some(anchor) = self.anchor.filter(|anchor| *anchor > limits.current)
        {
            return self.rollback(
                Trial {
                    before: anchor,
                    after: limits.current,
                    baseline: 0.0,
                    started: e.now,
                    acknowledged: true,
                },
                e,
                "Conditions worsened after an accepted trial.",
            );
        }
        if !e.fresh || !e.unplugged || !e.healthy || !e.headroom {
            self.good_since = None;
            self.status = "Adaptive observing: fresh unplugged sensors and stable playback with spare CPU/GPU capacity are required.".into();
            return None;
        }
        if e.now < self.cooldown_until {
            return None;
        }
        if self.last_sample.is_some_and(|last| e.sample <= last) {
            return None;
        }
        if self.last_sample.is_some_and(|last| e.sample - last > 12.5) {
            self.good_since = None;
        }
        self.last_sample = Some(e.sample);
        let since = *self.good_since.get_or_insert(e.now);
        self.status = "Adaptive observing stable playback before a one-watt trial; video quality settings are preserved.".into();
        if e.now - since < 60.0 {
            return None;
        }
        if self.trials >= 3 {
            self.status = "Adaptive completed its three-trial session budget. Monitoring continues; no more power reductions.".into();
            return None;
        }
        let floor = limits.min.max(7);
        if limits.current <= floor {
            self.status = "Adaptive reached its supported conservative streaming floor. Quality settings are unchanged.".into();
            return None;
        }
        let baseline = e.battery_watts.filter(|w| w.is_finite() && *w >= 0.1)?;
        let after = limits.current - 1;
        self.anchor.get_or_insert(limits.current);
        self.trials += 1;
        self.trial = Some(Trial {
            before: limits.current,
            after,
            baseline,
            started: e.now,
            acknowledged: false,
        });
        self.status = format!(
            "Trying {after} W with unchanged stream quality; checking playback and battery draw before keeping it."
        );
        Some(Step {
            expected: limits.current,
            watts: after,
        })
    }
}

/// Local cadence/recovery evidence is never called presented FPS or network causality.
type HealthContext = (bool, Option<(u32, u32)>, i32);
#[derive(Debug, Default)]
pub struct Health {
    previous: Option<[u64; 8]>,
    context: Option<HealthContext>,
}
impl Health {
    pub fn observe(&mut self, stream: &crate::state::StreamSnapshot, requested_fps: i32) -> bool {
        let context = (stream.is_home, stream.decoded_size, requested_fps);
        let same_context = self.context.replace(context) == Some(context);
        let counters = [
            u64::from(stream.decode_stats.dropped_full),
            u64::from(stream.decode_stats.decode_errors),
            u64::from(stream.video_stats.nacks),
            stream.pacer_input_drops,
            u64::from(stream.video_stats.dropped),
            stream.decode_stats.keyframe_requests,
            u64::from(stream.decode_stats.gated),
            u64::from(stream.decode_stats.unavailable),
        ];
        let unchanged = self
            .previous
            .replace(counters)
            .is_some_and(|before| before == counters);
        let minimum = f64::from(requested_fps.clamp(20, 120)) * 0.9;
        let timely = |stage: crate::output_timing::StageStats| {
            stage
                .fps
                .is_some_and(|fps| fps.is_finite() && fps >= minimum)
                && stage.silence_ms.is_some_and(|ms| ms <= 100)
        };
        let budget = 1000.0 / f64::from(requested_fps.clamp(20, 120));
        let decode = stream.decode_stats.decode;
        let queue = stream.decode_stats.queue_wait;
        stream.active
            && (20..=120).contains(&requested_fps)
            && decode.samples > 0
            && decode.avg_ms.is_finite()
            && (0.0..budget * 0.65).contains(&decode.avg_ms)
            && queue.samples > 0
            && queue.avg_ms.is_finite()
            && (0.0..budget * 0.25).contains(&queue.avg_ms)
            && stream.decode_stats.keyframe_wait_current_ms == 0
            && stream.connected()
            && !stream.reconnecting
            && stream.pipeline_stats_ready
            && stream.decoded_size.is_some()
            && unchanged
            && same_context
            && timely(stream.output_timing.decoded)
            && timely(stream.output_timing.published)
            && timely(stream.output_timing.gpu_prepared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn evidence(now: f64) -> Evidence {
        Evidence {
            now,
            control: None,
            sample: now,
            fresh: true,
            limits: Some(TdpLimits {
                current: 15,
                min: 5,
                max: 30,
            }),
            unplugged: true,
            healthy: true,
            headroom: true,
            safe_to_restore: true,
            battery_watts: Some(12.0),
        }
    }
    fn trial(a: &mut Adaptive) -> Step {
        for t in (0..60).step_by(5) {
            assert!(a.observe(evidence(f64::from(t))).is_none());
        }
        a.observe(evidence(60.0)).unwrap()
    }
    fn after(now: f64) -> Evidence {
        let mut e = evidence(now);
        e.limits.as_mut().unwrap().current = 14;
        e.control = Some(ControlAck {
            requested: 60.0,
            watts: 14,
            accepted: true,
        });
        e
    }
    #[test]
    fn modes_are_explicit_and_targets_obey_real_supported_limits() {
        assert_eq!(Mode::default(), Mode::Manual);
        assert_eq!(Mode::from_id("future"), Mode::Manual);
        let l = evidence(0.0).limits.unwrap();
        assert_eq!(Mode::Performance.fixed_watts(l), Some(25));
        assert_eq!(Mode::Balanced.fixed_watts(l), Some(15));
        assert_eq!(Mode::Endurance.fixed_watts(l), Some(10));
        assert_eq!(Mode::Adaptive.fixed_watts(l), None);
        assert_eq!(
            Mode::Endurance.fixed_watts(TdpLimits { min: 12, ..l }),
            Some(12)
        );
        for l in [
            TdpLimits { min: 0, ..l },
            TdpLimits { current: 31, ..l },
            TdpLimits { max: 200, ..l },
        ] {
            assert!(Mode::Performance.fixed_watts(l).is_none());
        }
    }
    #[test]
    fn fast_or_repeated_observations_cannot_accelerate_real_baseline_time() {
        let mut a = Adaptive::default();
        for n in 0..10_000 {
            assert!(a.observe(evidence(f64::from(n) / 1000.0)).is_none());
        }
        let mut e = evidence(70.0);
        e.sample = 9.0;
        assert!(a.observe(e).is_none());
        assert!(a.trial.is_none());
        let mut a = Adaptive::default();
        assert_eq!(
            trial(&mut a),
            Step {
                expected: 15,
                watts: 14
            }
        );
    }
    #[test]
    fn missing_or_invalid_gates_never_request_a_reduction() {
        for case in 0..8 {
            let mut a = Adaptive::default();
            for t in (0..100).step_by(5) {
                let mut e = evidence(f64::from(t));
                match case {
                    0 => e.limits = None,
                    1 => e.fresh = false,
                    2 => e.unplugged = false,
                    3 => e.healthy = false,
                    4 => e.headroom = false,
                    5 => e.battery_watts = None,
                    6 => e.battery_watts = Some(f64::NAN),
                    _ => e.limits.as_mut().unwrap().current = 5,
                }
                assert!(a.observe(e).is_none(), "gate {case}");
            }
        }
    }
    #[test]
    fn trial_needs_acknowledgement_real_post_change_time_and_lower_measured_draw() {
        let mut a = Adaptive::default();
        trial(&mut a);
        assert!(a.observe(after(65.0)).is_none());
        let mut e = after(129.9);
        e.battery_watts = Some(11.0);
        assert!(a.observe(e).is_none());
        assert!(a.trial.is_some());
        e.now = 130.0;
        e.sample = 130.0;
        assert!(a.observe(e).is_none());
        assert!(a.trial.is_none());
        assert!(a.status.contains("Keeping 14 W"));
        assert!(a.status.contains("not a controlled"));
        // Accepted lower cap is still monitored; worsening playback restores the anchor.
        e.now = 131.0;
        e.sample = 131.0;
        e.healthy = false;
        assert_eq!(
            a.observe(e),
            Some(Step {
                expected: 14,
                watts: 15
            })
        );
    }
    #[test]
    fn no_improvement_rolls_back_and_never_repeats_failed_trial_in_the_session() {
        let mut a = Adaptive::default();
        trial(&mut a);
        a.observe(after(65.0));
        assert_eq!(
            a.observe(after(130.0)),
            Some(Step {
                expected: 14,
                watts: 15
            })
        );
        for t in (135..1000).step_by(5) {
            assert!(a.observe(evidence(f64::from(t))).is_none());
        }
        assert!(a.stopped);
    }
    #[test]
    fn late_or_failed_acknowledgement_queues_a_conditional_cancel() {
        let mut a = Adaptive::default();
        trial(&mut a);
        assert!(a.observe(evidence(75.0)).is_none());
        assert_eq!(
            a.observe(evidence(76.0)),
            Some(Step {
                expected: 14,
                watts: 15
            })
        );
        assert!(a.stopped);
        // A quality failure before acknowledgement must cancel the queued reduction too.
        let mut a = Adaptive::default();
        trial(&mut a);
        let mut e = evidence(61.0);
        e.healthy = false;
        assert_eq!(
            a.observe(e),
            Some(Step {
                expected: 14,
                watts: 15
            })
        );
    }
    #[test]
    fn missing_post_change_energy_does_not_invent_savings() {
        let mut a = Adaptive::default();
        trial(&mut a);
        a.observe(after(65.0));
        let mut e = after(186.0);
        e.battery_watts = None;
        assert_eq!(
            a.observe(e),
            Some(Step {
                expected: 14,
                watts: 15
            })
        );
    }
    #[test]
    fn thermal_uncertainty_and_external_changes_never_raise_power() {
        for case in 0..3 {
            let mut a = Adaptive::default();
            trial(&mut a);
            a.observe(after(65.0));
            let mut e = after(70.0);
            e.healthy = false;
            match case {
                0 => e.safe_to_restore = false,
                1 => e.limits.as_mut().unwrap().current = 17,
                _ => e.limits = None,
            }
            assert!(a.observe(e).is_none());
            assert!(a.stopped);
        }
        let mut a = Adaptive::default();
        trial(&mut a);
        let mut e = after(65.0);
        e.limits.as_mut().unwrap().current = 17;
        assert!(a.observe(e).is_none());
        assert!(a.stopped);
    }
    #[test]
    fn a_sensor_gap_or_clock_reversal_breaks_qualification() {
        let mut a = Adaptive::default();
        a.observe(evidence(0.0));
        a.observe(evidence(5.0));
        assert!(a.observe(evidence(65.0)).is_none());
        assert!(a.trial.is_none());
        assert!(a.observe(evidence(64.0)).is_none());
        assert!(a.stopped);
        a.reset();
        assert!(!a.stopped);
        assert!(a.status.is_empty());
    }
    #[test]
    fn local_menus_cancel_trials_and_do_not_mistake_renderer_warmup_for_regression() {
        let mut a = Adaptive::default();
        trial(&mut a);
        a.observe(after(65.0));
        assert_eq!(
            a.pause(after(70.0)),
            Some(Step {
                expected: 14,
                watts: 15
            })
        );
        assert!(a.stopped);
        assert!(a.trial.is_none());
        let mut a = Adaptive::default();
        trial(&mut a);
        a.observe(after(65.0));
        let mut e = after(130.0);
        e.battery_watts = Some(11.0);
        a.observe(e);
        assert!(a.pause(after(135.0)).is_none());
        e.now = 136.0;
        e.sample = 136.0;
        e.healthy = false;
        assert!(a.observe(e).is_none());
        assert!(!a.stopped);
    }
    #[test]
    fn matching_numeric_limit_without_successful_control_receipt_is_not_acknowledgement() {
        let mut a = Adaptive::default();
        trial(&mut a);
        let mut e = after(65.0);
        e.control = None;
        a.observe(e);
        assert!(!a.trial.unwrap().acknowledged);
        e.control = Some(ControlAck {
            requested: 60.0,
            watts: 14,
            accepted: false,
        });
        assert!(a.observe(e).is_none());
        assert!(a.stopped);
    }

    #[test]
    fn successful_trials_have_real_cooldowns_and_a_bounded_session_budget() {
        let mut a = Adaptive::default();
        trial(&mut a);
        a.observe(after(65.0));
        let mut e = after(130.0);
        e.battery_watts = Some(11.0);
        a.observe(e);
        for t in (135..220).step_by(5) {
            e.now = f64::from(t);
            e.sample = e.now;
            assert!(a.observe(e).is_none());
        }
        assert_eq!(a.trials, 1);
        // Even with excellent evidence, the explicit bounded trial budget wins.
        a.trials = 3;
        for t in (220..500).step_by(5) {
            e.now = f64::from(t);
            e.sample = e.now;
            assert!(a.observe(e).is_none());
        }
        assert!(a.status.contains("three-trial"));
    }
    #[test]
    fn health_requires_real_cadence_and_rejects_recovery_context_changes_or_silence() {
        use nexus_proto::streaming_types::StreamLifecycleState;
        let stage = crate::output_timing::StageStats {
            fps: Some(60.0),
            silence_ms: Some(0),
            ..Default::default()
        };
        let mut stream = crate::state::StreamSnapshot {
            active: true,
            lifecycle: StreamLifecycleState::Connected,
            pipeline_stats_ready: true,
            decoded_size: Some((1920, 1080)),
            output_timing: crate::output_timing::OutputStats {
                decoded: stage,
                published: stage,
                gpu_prepared: stage,
                ..Default::default()
            },
            ..Default::default()
        };
        stream.decode_stats.decode.samples = 60;
        stream.decode_stats.decode.avg_ms = 2.0;
        stream.decode_stats.queue_wait.samples = 60;
        stream.decode_stats.queue_wait.avg_ms = 0.1;
        let mut h = Health::default();
        assert!(!h.observe(&stream, 60));
        assert!(h.observe(&stream, 60));
        stream.video_stats.nacks += 1;
        assert!(!h.observe(&stream, 60));
        assert!(h.observe(&stream, 60));
        stream.output_timing.gpu_prepared.silence_ms = Some(101);
        assert!(!h.observe(&stream, 60));
        stream.output_timing.gpu_prepared = stage;
        stream.decoded_size = Some((1280, 720));
        assert!(!h.observe(&stream, 60));
        stream.reconnecting = true;
        assert!(!h.observe(&stream, 60));
    }
}
