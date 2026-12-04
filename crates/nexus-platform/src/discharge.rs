// NexusOS — GPL-3.0-only.
//! Passive bounded battery observations on the existing platform polling cadence.
use crate::power::{BatteryStatus, ChargeState};

const SAMPLES: usize = 13;
const MIN_INTERVAL: f64 = 5.0;
const MAX_GAP: f64 = 12.5;
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum State {
    #[default]
    Unavailable,
    ExternalPower,
    NotDischarging,
    MissingPower,
    Collecting,
    Variable,
    MissingEnergy,
    Estimate,
}
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Observation {
    pub state: State,
    pub samples: usize,
    pub seconds: f64,
    pub mean_watts: Option<f64>,
    pub min_watts: Option<f64>,
    pub max_watts: Option<f64>,
    pub remaining_minutes: Option<u32>,
}
impl Observation {
    pub fn explanation(self) -> &'static str {
        match self.state {
            State::Unavailable => "Battery telemetry is unavailable.",
            State::ExternalPower => {
                "External power is connected. Battery charging power is not device discharge power."
            }
            State::NotDischarging => {
                "A known unplugged, discharging battery is required for a remaining-use estimate."
            }
            State::MissingPower => "Battery discharge power is unavailable or invalid.",
            State::Collecting => {
                "Collecting 13 fresh sensor readings over at least 60 seconds before estimating remaining use."
            }
            State::Variable => {
                "Recent discharge varies too much for a remaining-use estimate. Keep workload and brightness steady."
            }
            State::MissingEnergy => {
                "Recent draw is stable, but usable remaining energy or a supported estimate is unavailable."
            }
            State::Estimate => {
                "Estimated remaining use at recent battery draw. Workload, brightness and battery conditions can change it."
            }
        }
    }
}
#[derive(Debug, Clone, Copy, Default)]
struct Sample {
    at: f64,
    watts: f64,
    energy: Option<f64>,
}
#[derive(Default)]
pub struct Tracker {
    samples: [Sample; SAMPLES],
    count: usize,
    observation: Observation,
}
impl Tracker {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    fn unavailable(&mut self, state: State) -> Observation {
        self.reset();
        self.observation.state = state;
        self.observation
    }
    pub fn observe(&mut self, now: f64, battery: Option<&BatteryStatus>) -> Observation {
        let Some(battery) = battery else {
            return self.unavailable(State::Unavailable);
        };
        if battery.ac_online == Some(true) {
            return self.unavailable(State::ExternalPower);
        }
        if battery.ac_online != Some(false) || battery.state != ChargeState::Discharging {
            return self.unavailable(State::NotDischarging);
        }
        let Some(watts) = battery
            .power_watts
            .map(f64::from)
            .filter(|w| w.is_finite() && (0.1..=1000.0).contains(w))
        else {
            return self.unavailable(State::MissingPower);
        };
        if !now.is_finite() {
            return self.unavailable(State::Unavailable);
        }
        let energy = battery
            .remaining_energy_wh
            .filter(|wh| wh.is_finite() && *wh >= 0.0);
        if self.count > 0 {
            let last = self.samples[self.count - 1];
            let dt = now - last.at;
            let power_jump = self.observation.mean_watts.is_some_and(|mean| {
                self.observation.max_watts.unwrap_or(watts).max(watts)
                    - self.observation.min_watts.unwrap_or(watts).min(watts)
                    > mean * 0.2
            });
            let energy_jump = match (last.energy, energy) {
                (Some(before), Some(after)) => {
                    after - before > 0.05
                        || before - after
                            > (last.watts.max(watts) * dt.max(0.0) / 3600.0 * 5.0).max(0.5)
                }
                _ => false,
            };
            if dt < 0.0 || dt > MAX_GAP || energy_jump || (dt < MIN_INTERVAL && power_jump) {
                self.reset();
            } else if dt < MIN_INTERVAL {
                // Fast manual refreshes cannot count as independent sensor samples.
                // Do not retain a runtime estimate after energy evidence disappears.
                if energy.is_none() {
                    self.observation.remaining_minutes = None;
                    if self.observation.mean_watts.is_some() {
                        self.observation.state = State::MissingEnergy;
                    }
                }
                return self.observation;
            }
        }
        if self.count == SAMPLES {
            self.samples.rotate_left(1);
            self.count -= 1;
        }
        self.samples[self.count] = Sample {
            at: now,
            watts,
            energy,
        };
        self.count += 1;
        let seconds = now - self.samples[0].at;
        self.observation = Observation {
            state: State::Collecting,
            samples: self.count,
            seconds,
            ..Default::default()
        };
        if self.count < SAMPLES || seconds < 60.0 {
            return self.observation;
        }
        let mut weighted = 0.0;
        let mut min = watts;
        let mut max = watts;
        for pair in self.samples.windows(2) {
            weighted += (pair[0].watts + pair[1].watts) * 0.5 * (pair[1].at - pair[0].at);
        }
        for sample in &self.samples {
            min = min.min(sample.watts);
            max = max.max(sample.watts);
        }
        let mean = weighted / seconds;
        self.observation.mean_watts = Some(mean);
        self.observation.min_watts = Some(min);
        self.observation.max_watts = Some(max);
        if max - min > mean * 0.2 {
            self.observation.state = State::Variable;
            return self.observation;
        }
        self.observation.state = State::MissingEnergy;
        if let Some(minutes) = energy
            .map(|wh| wh / mean * 60.0)
            .filter(|m| m.is_finite() && (0.0..=1440.0).contains(m))
        {
            self.observation.state = State::Estimate;
            self.observation.remaining_minutes = Some(minutes.floor() as u32);
        }
        self.observation
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn battery() -> BatteryStatus {
        BatteryStatus {
            percent: 50,
            state: ChargeState::Discharging,
            power_watts: Some(10.0),
            ac_online: Some(false),
            remaining_energy_wh: Some(20.0),
        }
    }
    fn ready(tracker: &mut Tracker, battery: &BatteryStatus) -> Observation {
        let mut result = Observation::default();
        for n in 0..=12 {
            result = tracker.observe(f64::from(n) * 5.0, Some(battery));
        }
        result
    }
    #[test]
    fn requires_thirteen_fresh_reads_and_sixty_real_seconds_with_bounded_storage() {
        let b = battery();
        let mut t = Tracker::default();
        for n in 0..12 {
            let o = t.observe(f64::from(n) * 5.0, Some(&b));
            assert!(o.remaining_minutes.is_none());
            assert!(o.mean_watts.is_none());
        }
        for n in 0..50 {
            t.observe(55.0 + f64::from(n) * 0.01, Some(&b));
        }
        assert_eq!(t.count, 12);
        let o = t.observe(60.0, Some(&b));
        assert_eq!(o.state, State::Estimate);
        assert_eq!(o.samples, 13);
        assert_eq!(o.seconds, 60.0);
        assert_eq!(o.mean_watts, Some(10.0));
        assert_eq!(o.remaining_minutes, Some(120));
        for n in 13..10_000 {
            let o = t.observe(f64::from(n) * 5.0, Some(&b));
            assert_eq!(o.samples, 13);
            assert_eq!(o.seconds, 60.0);
        }
    }
    #[test]
    fn weighted_average_uses_actual_intervals_instead_of_an_arithmetic_sample_mean() {
        let mut b = battery();
        let mut t = Tracker::default();
        for n in 0..12 {
            t.observe(f64::from(n) * 5.0, Some(&b));
        }
        b.power_watts = Some(12.0);
        let o = t.observe(62.0, Some(&b));
        assert!((o.mean_watts.unwrap() - 627.0 / 62.0).abs() < 1e-10);
        assert_eq!(o.min_watts, Some(10.0));
        assert_eq!(o.max_watts, Some(12.0));
        assert_eq!(o.remaining_minutes, Some(118));
    }
    #[test]
    fn variable_draw_suppresses_runtime_until_old_spikes_leave_the_window() {
        let mut b = battery();
        let mut t = Tracker::default();
        ready(&mut t, &b);
        b.power_watts = Some(40.0);
        let o = t.observe(65.0, Some(&b));
        assert_eq!(o.state, State::Variable);
        assert!(o.remaining_minutes.is_none());
        assert!(o.mean_watts.is_some());
        b.power_watts = Some(10.0);
        for n in 1..13 {
            assert!(
                t.observe(65.0 + f64::from(n) * 5.0, Some(&b))
                    .remaining_minutes
                    .is_none()
            );
        }
        assert_eq!(t.observe(130.0, Some(&b)).remaining_minutes, Some(120));
    }
    #[test]
    fn charging_unknown_ac_state_or_invalid_power_immediately_removes_an_estimate() {
        for cause in 0..11 {
            let mut b = battery();
            let mut t = Tracker::default();
            ready(&mut t, &b);
            match cause {
                0 => b.ac_online = Some(true),
                1 => b.ac_online = None,
                2 => b.state = ChargeState::Charging,
                3 => b.state = ChargeState::Full,
                4 => b.state = ChargeState::NotCharging,
                5 => b.state = ChargeState::Unknown,
                6 => b.power_watts = None,
                7 => b.power_watts = Some(0.0),
                8 => b.power_watts = Some(-1.0),
                9 => b.power_watts = Some(f32::NAN),
                _ => b.power_watts = Some(f32::INFINITY),
            }
            let o = t.observe(60.01, Some(&b));
            assert!(o.remaining_minutes.is_none(), "cause {cause}");
            assert_eq!(t.count, 0);
        }
        let mut t = Tracker::default();
        ready(&mut t, &battery());
        assert_eq!(t.observe(61.0, None).state, State::Unavailable);
    }
    #[test]
    fn missing_energy_never_uses_percentage_or_design_capacity_to_manufacture_runtime() {
        for energy in [None, Some(f64::NAN), Some(-1.0), Some(1_000_000.0)] {
            let mut b = battery();
            b.remaining_energy_wh = energy;
            b.percent = 100;
            let o = ready(&mut Tracker::default(), &b);
            assert_eq!(o.state, State::MissingEnergy);
            assert_eq!(o.mean_watts, Some(10.0));
            assert!(o.remaining_minutes.is_none());
        }
        let mut b = battery();
        b.remaining_energy_wh = Some(0.0);
        assert_eq!(
            ready(&mut Tracker::default(), &b).remaining_minutes,
            Some(0)
        );
    }
    #[test]
    fn clock_gaps_reversal_energy_discontinuities_and_resets_start_new_evidence() {
        for cause in 0..5 {
            let mut b = battery();
            let mut t = Tracker::default();
            ready(&mut t, &b);
            let now = match cause {
                0 => 59.0,
                1 => 80.0,
                2 => {
                    b.remaining_energy_wh = Some(20.1);
                    65.0
                }
                3 => {
                    b.remaining_energy_wh = Some(19.0);
                    65.0
                }
                _ => f64::NAN,
            };
            let o = t.observe(now, Some(&b));
            assert!(o.remaining_minutes.is_none());
            assert!(t.count <= 1);
        }
        let mut t = Tracker::default();
        ready(&mut t, &battery());
        t.reset();
        assert!(t.observation.remaining_minutes.is_none());
        assert_eq!(t.count, 0);
    }
    #[test]
    fn fast_refresh_cannot_retain_runtime_after_a_power_jump_or_missing_energy() {
        let mut b = battery();
        let mut t = Tracker::default();
        ready(&mut t, &b);
        b.power_watts = Some(30.0);
        let o = t.observe(60.1, Some(&b));
        assert_eq!(o.state, State::Collecting);
        assert!(o.remaining_minutes.is_none());
        assert_eq!(o.samples, 1);
        let mut b = battery();
        let mut t = Tracker::default();
        ready(&mut t, &b);
        b.remaining_energy_wh = None;
        assert!(t.observe(60.1, Some(&b)).remaining_minutes.is_none());
        b.remaining_energy_wh = Some(20.0);
        assert!(t.observe(60.2, Some(&b)).remaining_minutes.is_none());
        assert_eq!(t.observe(65.0, Some(&b)).remaining_minutes, Some(120));
    }
}
