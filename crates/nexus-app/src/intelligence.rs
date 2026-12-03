// NexusOS — GPL-3.0-only.
//! Opt-in deterministic local advice. Uses existing observations, never probes,
//! uploads telemetry or changes a running stream. No learned-network claims.
use crate::state::{AppSettings, StreamSnapshot};

const WINDOWS: u32 = 30;
const PRESSURE_WINDOWS: u32 = 6;
const OBSERVATION_SECONDS: f64 = 30.0;
const COOLDOWN_SECONDS: f64 = 60.0;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Preference {
    Responsiveness,
    #[default]
    Balanced,
    Smoothness,
}
impl Preference {
    pub const ALL: [Self; 3] = [Self::Responsiveness, Self::Balanced, Self::Smoothness];
    pub fn id(self) -> &'static str {
        match self {
            Self::Responsiveness => "responsiveness",
            Self::Balanced => "balanced",
            Self::Smoothness => "smoothness",
        }
    }
    pub fn from_id(id: &str) -> Self {
        match id {
            "responsiveness" => Self::Responsiveness,
            "smoothness" => Self::Smoothness,
            _ => Self::Balanced,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Responsiveness => "Responsiveness",
            Self::Balanced => "Balanced",
            Self::Smoothness => "Smoothness",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    AdaptiveRecovery,
    Pacing(Preference),
    DisableUpscaling,
}
#[derive(Debug, Clone)]
pub struct Recommendation {
    pub change: Change,
    baseline: AppSettings,
}
impl Recommendation {
    pub fn title(&self) -> &'static str {
        match self.change {
            Change::AdaptiveRecovery => "Enable adaptive recovery and bitrate control",
            Change::Pacing(Preference::Responsiveness) => "Use Ultra Low Latency RTP pacing",
            Change::Pacing(Preference::Balanced) => "Use Balanced RTP pacing",
            Change::Pacing(Preference::Smoothness) => "Use Smooth RTP pacing",
            Change::DisableUpscaling => "Disable optional upscaling",
        }
    }
    pub fn explanation(&self) -> &'static str {
        match self.change {
            Change::AdaptiveRecovery => {
                "Repeated packet recovery was observed without decoder queue/errors. Try adaptive network recovery and bitrate control on the next connection. Your bitrate ceiling is preserved. This is possible network pressure, not proof of Wi-Fi congestion."
            }
            Change::Pacing(_) => {
                "Repeated uneven media arrivals were observed without packet recovery or decoder errors. Try RTP pacing on the next connection. Actual display timing and latency benefits remain unmeasured."
            }
            Change::DisableUpscaling => {
                "Battery is low and optional upscaling is enabled. Reduce that GPU work on the next connection. Received stream quality stays unchanged; battery savings are not measured."
            }
        }
    }
    pub fn is_current(&self, current: &AppSettings) -> bool {
        self.baseline == *current
    }
    fn apply(&self, current: &AppSettings) -> Option<AppSettings> {
        if *current != self.baseline {
            return None;
        }
        let mut next = current.clone();
        match self.change {
            Change::AdaptiveRecovery => next.adaptive_network = true,
            Change::Pacing(preference) => {
                next.timestamp_pacing = true;
                next.pacing_preference = match preference {
                    Preference::Responsiveness => "ultra",
                    Preference::Balanced => "balanced",
                    Preference::Smoothness => "smooth",
                }
                .into();
            }
            Change::DisableUpscaling => {
                next.upscale_enabled = false;
                next.stream_profile = "custom".into();
            }
        }
        Some(next)
    }
}

#[derive(Debug, Clone, Copy)]
struct Counters {
    published: u64,
    decoded: u64,
    nacks: u32,
    incomplete: u32,
    queue_drops: u32,
    errors: u32,
}
#[derive(Debug, Default, Clone)]
pub struct Adviser {
    pub recommendation: Option<Recommendation>,
    pub observed: u32,
    pub status: String,
    baseline: Option<AppSettings>,
    home: Option<bool>,
    previous: Option<Counters>,
    network: u32,
    uneven: u32,
    local_pressure: bool,
    cooldown: u32,
    assessed: bool,
    last_at: Option<f64>,
    started_at: Option<f64>,
    cooldown_started_at: Option<f64>,
    undo: Option<(AppSettings, AppSettings)>,
}
impl Adviser {
    /// Saving/deleting profile metadata is not a tuning override. Preserve the
    /// current observation/undo while retaining the user's latest saved profiles.
    pub fn profile_metadata_changed(&mut self, settings: &AppSettings) {
        if let Some(baseline) = &mut self.baseline {
            baseline.session_profiles = settings.session_profiles;
            baseline.profile_prompts = settings.profile_prompts;
            baseline.profile_bindings = settings.profile_bindings;
        }
        if let Some(recommendation) = &mut self.recommendation {
            recommendation.baseline.session_profiles = settings.session_profiles;
            recommendation.baseline.profile_prompts = settings.profile_prompts;
            recommendation.baseline.profile_bindings = settings.profile_bindings;
        }
        if let Some((before, applied)) = &mut self.undo {
            before.session_profiles = settings.session_profiles;
            before.profile_prompts = settings.profile_prompts;
            before.profile_bindings = settings.profile_bindings;
            applied.session_profiles = settings.session_profiles;
            applied.profile_prompts = settings.profile_prompts;
            applied.profile_bindings = settings.profile_bindings;
        }
    }
    pub fn has_observation(&self) -> bool {
        self.baseline.is_some() || self.recommendation.is_some() || self.previous.is_some()
    }
    pub fn invalidate_observation(&mut self) {
        if !self.has_observation() {
            return;
        }
        let undo = self.undo.take();
        let cooldown = if self.cooldown > 0 { 60 } else { 0 };
        self.reset();
        self.undo = undo;
        self.cooldown = cooldown;
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn dismiss(&mut self) {
        let undo = self.undo.take();
        self.reset();
        self.undo = undo;
        self.cooldown = 60;
        self.status =
            "Dismissed. Waiting for 60 fresh stream observations and at least 60 seconds before checking again.".into();
    }
    /// Retain completed advice after disconnect, but never combine sessions.
    pub fn idle(&mut self) {
        if self.observed > 0 && !self.assessed && self.recommendation.is_none() {
            self.status = "Session ended before the observation completed. Connect again to start a fresh check.".into();
        }
        self.baseline = None;
        self.previous = None;
        self.last_at = None;
        self.started_at = None;
        self.cooldown_started_at = None;
        if self.cooldown > 0 {
            self.cooldown = 60;
        }
        self.home = None;
        self.observed = 0;
        self.network = 0;
        self.uneven = 0;
        self.local_pressure = false;
        self.assessed = false;
    }
    pub fn can_undo(&self, current: &AppSettings) -> bool {
        self.undo
            .as_ref()
            .is_some_and(|(_, applied)| applied == current)
    }
    pub fn restore(
        &mut self,
        current: &AppSettings,
        active: bool,
    ) -> Result<AppSettings, &'static str> {
        if active || !self.can_undo(current) {
            return Err("Disconnect first; manual changes cannot be overwritten by undo.");
        }
        let (before, _) = self
            .undo
            .take()
            .ok_or("No previous adviser change available.")?;
        self.dismiss();
        self.status = "Previous settings restored for the next connection.".into();
        Ok(before)
    }
    pub fn accept(
        &mut self,
        current: &AppSettings,
        active: bool,
    ) -> Result<AppSettings, &'static str> {
        if active {
            return Err("Disconnect before applying this recommendation.");
        }
        if !current.intelligence_enabled {
            return Err("Nexus Intelligence is disabled.");
        }
        let next = self
            .recommendation
            .as_ref()
            .and_then(|r| r.apply(current))
            .ok_or(
                "Settings changed or no recommendation is available. Observe another session.",
            )?;
        if next == *current {
            return Err("Settings already match this advice. Observe a new session.");
        }
        let next = crate::session_profiles::with_previous(current, next)?;
        let mut before = current.clone();
        // Undo changes tuning, retaining the new persistent backup and all saved slots.
        before.session_profiles = next.session_profiles;
        self.dismiss();
        self.undo = Some((before, next.clone()));
        self.status =
            "Recommendation applied for the next connection. Previous setup is saved for rollback after restart."
                .into();
        Ok(next)
    }
    /// Called on the existing one-second diagnostic gate. Cumulative counters
    /// establish deltas; stale video, discontinuities and counter resets break a run.
    pub fn observe(
        &mut self,
        now: f64,
        s: &StreamSnapshot,
        settings: &AppSettings,
        battery: Option<(u8, bool)>,
    ) {
        if !settings.intelligence_enabled {
            self.reset();
            return;
        }
        if !s.active {
            self.idle();
            return;
        }
        if !s.connected() || !s.pipeline_stats_ready {
            self.invalidate_observation();
            return;
        }
        if self.baseline.as_ref() != Some(settings) || self.home != Some(s.is_home) {
            let cooldown = if self.cooldown > 0 { 60 } else { 0 };
            let undo = self.undo.take();
            self.reset();
            self.cooldown = cooldown;
            self.undo = undo;
            self.baseline = Some(settings.clone());
            self.home = Some(s.is_home);
        }
        if !now.is_finite() {
            self.invalidate_observation();
            return;
        }
        if self
            .last_at
            .is_some_and(|last| now >= last && now - last < 0.75)
        {
            return;
        }
        if self
            .last_at
            .is_some_and(|last| now < last || now - last > 2.5)
        {
            self.previous = None;
            self.started_at = None;
            self.cooldown_started_at = None;
            if self.cooldown > 0 {
                self.cooldown = 60;
            }
            self.observed = 0;
            self.network = 0;
            self.uneven = 0;
            self.local_pressure = false;
            self.recommendation = None;
            self.assessed = false;
        }
        self.last_at = Some(now);
        let d = s.decode_stats;
        let v = s.video_stats;
        let next = Counters {
            published: s.video_frame_serial,
            decoded: s.decoded_available_serial,
            nacks: v.nacks,
            incomplete: v.dropped,
            queue_drops: d.dropped_full,
            errors: d.decode_errors,
        };
        let Some(prior) = self.previous.replace(next) else {
            self.started_at = Some(now);
            if self.cooldown > 0 {
                self.cooldown_started_at = Some(now);
            }
            return;
        };
        if next.published <= prior.published
            || next.decoded <= prior.decoded
            || next.nacks < prior.nacks
            || next.incomplete < prior.incomplete
            || next.queue_drops < prior.queue_drops
            || next.errors < prior.errors
        {
            // A stall also retracts completed advice; it must not survive later
            // evidence that the formerly assessed stream is no longer fresh.
            self.recommendation = None;
            self.assessed = false;
            self.started_at = Some(now);
            self.cooldown_started_at = None;
            if self.cooldown > 0 {
                self.cooldown = 60;
            }
            self.observed = 0;
            self.network = 0;
            self.uneven = 0;
            self.local_pressure = false;
            self.status = "Waiting for uninterrupted fresh video observations.".into();
            return;
        }
        if self.cooldown > 0 {
            let start = *self.cooldown_started_at.get_or_insert(now);
            if self.cooldown > 1 {
                self.cooldown -= 1;
            } else if now - start >= COOLDOWN_SECONDS {
                self.cooldown = 0;
                self.cooldown_started_at = None;
                self.started_at = Some(now);
            }
            self.status = "Cooling down: require 60 fresh windows and at least 60 uninterrupted seconds before another observation.".into();
            return;
        }
        if self.assessed || self.recommendation.is_some() {
            if self.recommendation.is_some()
                && (next.queue_drops > prior.queue_drops || next.errors > prior.errors)
            {
                self.recommendation = None;
                self.status = "Later decoder pressure retracted the recommendation. Export diagnostics or reset observations for a new check.".into();
            }
            return;
        }
        self.observed = self.observed.saturating_add(1).min(WINDOWS);
        self.network = (self.network
            + u32::from(next.nacks > prior.nacks || next.incomplete > prior.incomplete))
        .min(WINDOWS);
        self.local_pressure |= next.queue_drops > prior.queue_drops || next.errors > prior.errors;
        let frame_ms = 1000 / settings.preferred_frame_rate.clamp(1, 240) as u64;
        self.uneven =
            (self.uneven + u32::from(d.window_assembly_gap_ms > frame_ms * 5 / 2)).min(WINDOWS);
        let elapsed = now - *self.started_at.get_or_insert(now);
        self.status = format!(
            "Observing existing stream telemetry: {}/{WINDOWS} fresh windows · {:.0}/30 seconds.",
            self.observed,
            elapsed.min(OBSERVATION_SECONDS)
        );
        if self.observed < WINDOWS || elapsed < OBSERVATION_SECONDS {
            return;
        }
        self.assessed = true;
        let change = if self.local_pressure {
            self.status = "Decoder pressure was observed. No network or pacing change suggested; export diagnostics to investigate the local pipeline.".into();
            None
        } else if self.network >= PRESSURE_WINDOWS && !settings.adaptive_network {
            Some(Change::AdaptiveRecovery)
        } else if self.network == 0
            && self.uneven >= PRESSURE_WINDOWS
            && !settings.timestamp_pacing
            && settings.intelligence_preference != Preference::Responsiveness
        {
            Some(Change::Pacing(settings.intelligence_preference))
        } else if battery.is_some_and(|(percent, ac)| percent <= 20 && !ac)
            && settings.upscale_enabled
        {
            Some(Change::DisableUpscaling)
        } else {
            self.status = "Observation complete. No supported change suggested. This is not display calibration or a network speed test.".into();
            None
        };
        if let Some(change) = change {
            self.recommendation = Some(Recommendation {
                change,
                baseline: settings.clone(),
            });
            self.status = "Recommendation ready. Review it after disconnecting; nothing has changed automatically.".into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn settings() -> AppSettings {
        AppSettings {
            intelligence_enabled: true,
            ..Default::default()
        }
    }
    fn stream() -> StreamSnapshot {
        StreamSnapshot {
            lifecycle: nexus_proto::streaming_types::StreamLifecycleState::Connected,
            active: true,
            pipeline_stats_ready: true,
            ..Default::default()
        }
    }
    fn step(a: &mut Adviser, s: &mut StreamSnapshot, cfg: &AppSettings, network: bool) {
        s.video_frame_serial += 60;
        s.decoded_available_serial += 60;
        s.video_stats.nacks += u32::from(network);
        a.observe(s.video_frame_serial as f64 / 60.0, s, cfg, None);
    }
    #[test]
    fn sustained_recovery_requires_thirty_fresh_windows_and_explicit_idle_acceptance() {
        let cfg = settings();
        let mut s = stream();
        let mut a = Adviser::default();
        for _ in 0..30 {
            step(&mut a, &mut s, &cfg, true);
        }
        assert!(a.recommendation.is_none());
        step(&mut a, &mut s, &cfg, true);
        assert_eq!(
            a.recommendation.as_ref().unwrap().change,
            Change::AdaptiveRecovery
        );
        assert!(a.accept(&cfg, true).is_err());
        a.idle();
        let next = a.accept(&cfg, false).unwrap();
        assert!(next.adaptive_network);
        let mut expected = cfg.clone();
        expected.adaptive_network = true;
        let expected = crate::session_profiles::with_previous(&cfg, expected).unwrap();
        assert_eq!(next, expected);
    }
    #[test]
    fn stale_video_local_pressure_and_manual_overrides_cannot_trigger_a_network_change() {
        let cfg = settings();
        let mut s = stream();
        let mut a = Adviser::default();
        for _ in 0..40 {
            a.observe(0.0, &s, &cfg, None);
        }
        assert_eq!(a.observed, 0);
        for i in 0..31 {
            if i == 10 {
                s.decode_stats.dropped_full += 1;
            }
            step(&mut a, &mut s, &cfg, true);
        }
        assert!(a.recommendation.is_none());
        a.reset();
        for _ in 0..31 {
            step(&mut a, &mut s, &cfg, true);
        }
        let mut manual = cfg.clone();
        manual.bitrate_ceiling_kbps = 5000;
        assert!(a.accept(&manual, false).is_err());
        assert_eq!(manual.bitrate_ceiling_kbps, 5000);
    }
    #[test]
    fn disabled_missing_and_rtt_only_data_do_not_suggest_changes() {
        let mut cfg = settings();
        let mut s = stream();
        let mut a = Adviser::default();
        s.stats.round_trip_time_ms = 300.0;
        for _ in 0..31 {
            step(&mut a, &mut s, &cfg, false);
        }
        assert!(a.recommendation.is_none());
        cfg.intelligence_enabled = false;
        step(&mut a, &mut s, &cfg, true);
        assert!(a.baseline.is_none());
    }
    #[test]
    fn source_changes_resets_and_dismissal_require_new_evidence() {
        let cfg = settings();
        let mut s = stream();
        let mut a = Adviser::default();
        for _ in 0..31 {
            step(&mut a, &mut s, &cfg, true);
        }
        a.dismiss();
        for _ in 0..61 {
            step(&mut a, &mut s, &cfg, true);
        }
        assert!(a.recommendation.is_none());
        for _ in 0..30 {
            step(&mut a, &mut s, &cfg, true);
        }
        assert!(a.recommendation.is_some());
        s.is_home = !s.is_home;
        step(&mut a, &mut s, &cfg, true);
        assert!(a.recommendation.is_none());
        assert_eq!(a.observed, 0);
    }
    #[test]
    fn pacing_respects_preference_and_battery_requires_known_unplugged_state() {
        for preference in Preference::ALL {
            let cfg = AppSettings {
                intelligence_preference: preference,
                ..settings()
            };
            let mut s = stream();
            let mut a = Adviser::default();
            s.decode_stats.window_assembly_gap_ms = 80;
            for _ in 0..31 {
                step(&mut a, &mut s, &cfg, false);
            }
            assert_eq!(
                a.recommendation.as_ref().map(|r| r.change),
                (preference != Preference::Responsiveness).then_some(Change::Pacing(preference))
            );
        }
        for battery in [None, Some((10, true)), Some((80, false)), Some((10, false))] {
            let cfg = settings();
            let mut s = stream();
            let mut a = Adviser::default();
            for second in 0..31 {
                s.video_frame_serial += 60;
                s.decoded_available_serial += 60;
                a.observe(second as f64, &s, &cfg, battery);
            }
            assert_eq!(
                a.recommendation.as_ref().map(|r| r.change),
                (battery == Some((10, false))).then_some(Change::DisableUpscaling)
            );
        }
    }
    #[test]
    fn interruption_cannot_join_old_evidence_and_undo_preserves_later_manual_changes() {
        let cfg = settings();
        let mut s = stream();
        let mut a = Adviser::default();
        for _ in 0..20 {
            step(&mut a, &mut s, &cfg, true);
        }
        s.video_frame_serial += 6000;
        for _ in 0..20 {
            step(&mut a, &mut s, &cfg, true);
        }
        assert!(a.recommendation.is_none());
        for _ in 0..11 {
            step(&mut a, &mut s, &cfg, true);
        }
        a.idle();
        let applied = a.accept(&cfg, false).unwrap();
        assert!(a.restore(&applied, true).is_err());
        let mut manual = applied.clone();
        manual.upscale_enabled = false;
        assert!(a.restore(&manual, false).is_err());
        let mut restored = cfg;
        restored.session_profiles = applied.session_profiles;
        assert_eq!(a.restore(&applied, false).unwrap(), restored);
    }
    #[test]
    fn fast_callers_and_counter_resets_cannot_reuse_a_completed_assessment() {
        let cfg = settings();
        let mut s = stream();
        let mut a = Adviser::default();
        for tick in 0..50 {
            s.video_frame_serial += 1;
            s.decoded_available_serial += 1;
            s.video_stats.nacks += 1;
            a.observe(tick as f64 / 1000.0, &s, &cfg, None);
        }
        assert_eq!(a.observed, 0);
        a.reset();
        for _ in 0..31 {
            step(&mut a, &mut s, &cfg, true);
        }
        assert!(a.recommendation.is_some());
        s.video_stats.nacks = 0;
        step(&mut a, &mut s, &cfg, false);
        assert!(a.recommendation.is_none());
        assert_eq!(a.observed, 0);
    }
    #[test]
    fn observation_requires_thirty_real_seconds_and_bounds_fast_valid_samples() {
        let cfg = settings();
        let mut s = stream();
        let mut a = Adviser::default();
        for n in 0..=40 {
            s.video_frame_serial += 60;
            s.decoded_available_serial += 60;
            s.video_stats.nacks += 1;
            a.observe(f64::from(n) * 0.75, &s, &cfg, None);
            if n < 40 {
                assert!(a.recommendation.is_none());
            }
            assert!(a.observed <= WINDOWS && a.network <= WINDOWS && a.uneven <= WINDOWS);
        }
        assert!(a.recommendation.is_some());
    }
    #[test]
    fn cooldown_requires_real_time_then_a_separate_full_observation() {
        let cfg = settings();
        let mut s = stream();
        let mut a = Adviser::default();
        a.dismiss();
        for n in 0..=120 {
            s.video_frame_serial += 60;
            s.decoded_available_serial += 60;
            s.video_stats.nacks += 1;
            a.observe(f64::from(n) * 0.75, &s, &cfg, None);
            if n < 120 {
                assert!(
                    a.recommendation.is_none(),
                    "at {} seconds",
                    f64::from(n) * 0.75
                );
            }
            if n == 60 {
                assert!(a.cooldown > 0);
                assert_eq!(a.observed, 0);
            }
            if n == 80 {
                assert_eq!(a.cooldown, 0);
                assert_eq!(a.observed, 0);
            }
        }
        assert!(a.recommendation.is_some());
    }
    #[test]
    fn later_stalls_decoder_pressure_and_recovery_retract_completed_advice() {
        for cause in 0..5 {
            let cfg = settings();
            let mut s = stream();
            let mut a = Adviser::default();
            for _ in 0..31 {
                step(&mut a, &mut s, &cfg, true);
            }
            assert!(a.recommendation.is_some());
            if cause > 0 {
                s.video_frame_serial += 60;
                s.decoded_available_serial += 60;
            }
            if cause == 1 {
                s.decode_stats.dropped_full += 1;
            }
            if cause == 2 {
                s.decode_stats.decode_errors += 1;
            }
            if cause == 3 {
                s.lifecycle = nexus_proto::streaming_types::StreamLifecycleState::ConnectingWebRTC;
            }
            if cause == 4 {
                s.pipeline_stats_ready = false;
            }
            a.observe(32.0, &s, &cfg, None);
            assert!(a.recommendation.is_none(), "cause {cause}");
        }
    }
    #[test]
    fn accepted_advice_has_restart_safe_rollback_and_invalidation_keeps_explicit_undo() {
        use crate::session_profiles::{Operation, Review, Slot, Values};
        let cfg = settings();
        let mut s = stream();
        let mut a = Adviser::default();
        for _ in 0..31 {
            step(&mut a, &mut s, &cfg, true);
        }
        a.idle();
        let applied = a.accept(&cfg, false).unwrap();
        let loaded = crate::settings::from_json(&crate::settings::to_json(&applied)).unwrap();
        assert_eq!(
            loaded.session_profiles.get(Slot::Previous),
            Some(Values::capture(&cfg).unwrap())
        );
        let restored = Review::new(Slot::Previous, &loaded)
            .unwrap()
            .commit(&loaded, false, Operation::Apply)
            .unwrap();
        assert_eq!(
            Values::capture(&restored).unwrap(),
            Values::capture(&cfg).unwrap()
        );
        let mut previous = s.clone();
        previous.video_frame_serial += 60;
        previous.decoded_available_serial += 60;
        a.observe(33.0, &previous, &applied, None);
        a.invalidate_observation();
        assert!(a.can_undo(&applied));
        assert!(a.recommendation.is_none());
        let mut changed = applied.clone();
        changed.deadzone = 0.3;
        assert!(a.restore(&changed, false).is_err());
    }
    #[test]
    fn every_supported_advice_change_preserves_restart_rollback_and_unrelated_preferences() {
        use crate::session_profiles::{Slot, Values};
        let cfg = AppSettings {
            deadzone: 0.27,
            auto_submit_stutters: true,
            stream_tdp_watts: 9,
            ..settings()
        };
        for change in [
            Change::AdaptiveRecovery,
            Change::Pacing(Preference::Balanced),
            Change::Pacing(Preference::Smoothness),
            Change::DisableUpscaling,
        ] {
            let mut a = Adviser {
                recommendation: Some(Recommendation {
                    change,
                    baseline: cfg.clone(),
                }),
                ..Default::default()
            };
            let next = a.accept(&cfg, false).unwrap();
            assert_eq!(
                next.session_profiles.get(Slot::Previous),
                Some(Values::capture(&cfg).unwrap())
            );
            assert_eq!(next.deadzone, cfg.deadzone);
            assert_eq!(next.auto_submit_stutters, cfg.auto_submit_stutters);
            assert_eq!(next.stream_tdp_watts, cfg.stream_tdp_watts);
            assert_eq!(next.profile_bindings, cfg.profile_bindings);
        }
    }
    #[test]
    fn interrupted_cooldown_and_non_finite_clock_cannot_preserve_old_evidence() {
        let cfg = settings();
        let mut s = stream();
        let mut a = Adviser::default();
        a.dismiss();
        for n in 0..=40 {
            s.video_frame_serial += 60;
            s.decoded_available_serial += 60;
            a.observe(f64::from(n), &s, &cfg, None);
        }
        assert_eq!(a.cooldown, 20);
        a.idle();
        assert_eq!(a.cooldown, 60);
        for n in 0..=30 {
            s.video_frame_serial += 60;
            s.decoded_available_serial += 60;
            s.video_stats.nacks += 1;
            a.observe(50.0 + f64::from(n), &s, &cfg, None);
        }
        assert!(a.recommendation.is_none());
        a.reset();
        for _ in 0..31 {
            step(&mut a, &mut s, &cfg, true);
        }
        assert!(a.recommendation.is_some());
        a.observe(f64::NAN, &s, &cfg, None);
        assert!(a.recommendation.is_none());
        assert_eq!(a.observed, 0);
    }
    #[test]
    fn unsupported_current_requests_keep_advice_and_previous_backup_unchanged() {
        let mut cfg = settings();
        cfg.resolution_profile = "unsupported".into();
        let mut s = stream();
        let mut a = Adviser::default();
        for _ in 0..31 {
            step(&mut a, &mut s, &cfg, true);
        }
        assert!(a.recommendation.is_some());
        assert!(a.accept(&cfg, false).is_err());
        assert!(a.recommendation.is_some());
        assert!(!a.can_undo(&cfg));
    }
    #[test]
    fn saving_session_profiles_keeps_advice_valid_and_undo_preserves_new_profiles() {
        use crate::session_profiles::{Operation, Review, Slot};
        let cfg = settings();
        let mut s = stream();
        let mut a = Adviser::default();
        for _ in 0..31 {
            step(&mut a, &mut s, &cfg, true);
        }
        let saved = Review::new(Slot::Home, &cfg)
            .unwrap()
            .commit(&cfg, false, Operation::Save)
            .unwrap();
        a.profile_metadata_changed(&saved);
        let applied = a.accept(&saved, false).unwrap();
        assert!(applied.adaptive_network);
        let extra = Review::new(Slot::Hotspot, &applied)
            .unwrap()
            .commit(&applied, false, Operation::Save)
            .unwrap();
        let mut extra = extra;
        extra.profile_prompts = true;
        extra
            .profile_bindings
            .toggle(crate::profile_matching::Context::RemoteAc, Slot::Home)
            .unwrap();
        a.profile_metadata_changed(&extra);
        let undone = a.restore(&extra, false).unwrap();
        assert!(!undone.adaptive_network);
        assert_eq!(undone.session_profiles, extra.session_profiles);
        assert!(undone.profile_prompts);
        assert_eq!(undone.profile_bindings, extra.profile_bindings);
    }
}
