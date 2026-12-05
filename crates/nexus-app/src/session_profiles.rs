// NexusOS — GPL-3.0-only.
//! Fixed, identifier-free local streaming setups. Explicit review/apply only.
use crate::state::AppSettings;
use serde::{Deserialize, Deserializer, Serialize};

macro_rules! choices {
    ($name:ident { $($variant:ident => $id:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $id)] $variant),+ }
        impl $name {
            fn parse(id: &str) -> Result<Self, &'static str> {
                match id { $($id => Ok(Self::$variant),)+ _ => Err("Unsupported current setting; review Streaming settings first.") }
            }
            pub fn id(self) -> &'static str { match self { $(Self::$variant => $id),+ } }
        }
    }
}
choices!(Resolution { Auto => "auto", P720 => "720p", P1080 => "1080p", P1440 => "1440p", P1080Hq => "1080pHQ" });
choices!(Pacing { Ultra => "ultra", Balanced => "balanced", Smooth => "smooth", Adaptive => "adaptive" });
choices!(Presentation { Automatic => "immediate", Fifo => "fifo", Mailbox => "mailbox", Immediate => "immediate-exact", AutoVsync => "auto-vsync" });
choices!(Upscaler { Fsr => "fsr", MetalFx => "metalfx", Vsr => "vsr" });
choices!(Quality { Battery => "battery", Balanced => "balanced", Maximum => "quality", Custom => "custom" });

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Slot {
    Home,
    Hotspot,
    Cloud,
    Battery,
    Previous,
}
impl Slot {
    pub const ALL: [Self; 5] = [
        Self::Home,
        Self::Hotspot,
        Self::Cloud,
        Self::Battery,
        Self::Previous,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "Home Wi-Fi",
            Self::Hotspot => "Mobile hotspot",
            Self::Cloud => "Cloud Gaming",
            Self::Battery => "Battery setup",
            Self::Previous => "Previous setup",
        }
    }
    pub fn purpose(self) -> &'static str {
        match self {
            Self::Home | Self::Hotspot => {
                "Intended for Remote Play; select manually before connecting."
            }
            Self::Cloud => "Intended for Cloud Gaming; select manually before connecting.",
            Self::Battery => "Your battery-use setup; no power limit is imposed.",
            Self::Previous => {
                "Saved automatically before a different profile is applied; survives restarting NexusOS."
            }
        }
    }
}

/// Plain Copy data keeps cloning per-frame settings cheap. No free-form names,
/// account/console/network identifiers, tokens, or arbitrary command strings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Values {
    quality: Quality,
    resolution: Resolution,
    frame_rate: i32,
    bitrate_ceiling_kbps: u32,
    adaptive_network: bool,
    timestamp_pacing: bool,
    pacing: Pacing,
    smooth_playback: bool,
    upscale_enabled: bool,
    upscale_height: u32,
    sharpness: f32,
    upscaler: Upscaler,
    hardware_decode: bool,
    zero_copy: bool,
    presentation: Presentation,
    queue_latency: u32,
    match_refresh: bool,
    prefer_ipv6: bool,
    remote_play_1080p: bool,
}
impl Presentation {
    fn label(self) -> &'static str {
        match self {
            Self::Automatic => "AutoNoVsync",
            Self::Fifo => "FIFO",
            Self::Mailbox => "Mailbox request",
            Self::Immediate => "Immediate request",
            Self::AutoVsync => "AutoVsync",
        }
    }
}
impl Values {
    pub(crate) fn requested_frame_rate(self) -> i32 {
        self.frame_rate
    }
    pub fn capture(s: &AppSettings) -> Result<Self, &'static str> {
        let values = Self {
            quality: Quality::parse(&s.stream_profile)?,
            resolution: Resolution::parse(&s.resolution_profile)?,
            frame_rate: s.preferred_frame_rate,
            bitrate_ceiling_kbps: s.bitrate_ceiling_kbps,
            adaptive_network: s.adaptive_network,
            timestamp_pacing: s.timestamp_pacing,
            pacing: Pacing::parse(&s.pacing_preference)?,
            smooth_playback: s.smooth_playback,
            upscale_enabled: s.upscale_enabled,
            upscale_height: s.upscale_height,
            sharpness: s.sharpness,
            upscaler: Upscaler::parse(&s.upscaler)?,
            hardware_decode: s.hardware_decode,
            zero_copy: s.zero_copy_video,
            presentation: Presentation::parse(&s.present_mode)?,
            queue_latency: s.desired_frame_latency,
            match_refresh: s.match_stream_refresh,
            prefer_ipv6: s.prefer_ipv6,
            remote_play_1080p: s.remote_play_1080p,
        };
        values.validate()?;
        Ok(values)
    }
    pub(crate) fn validate(self) -> Result<(), &'static str> {
        if ![30, 60].contains(&self.frame_rate)
            || self.bitrate_ceiling_kbps > 30_000
            || ![1080, 1440, 2160].contains(&self.upscale_height)
            || ![1, 2].contains(&self.queue_latency)
            || !self.sharpness.is_finite()
            || !(0.0..=2.0).contains(&self.sharpness)
        {
            return Err("Unsupported profile values; review Streaming settings first.");
        }
        Ok(())
    }
    pub(crate) fn apply(self, next: &mut AppSettings) {
        next.stream_profile = self.quality.id().into();
        next.resolution_profile = self.resolution.id().into();
        next.preferred_frame_rate = self.frame_rate;
        next.bitrate_ceiling_kbps = self.bitrate_ceiling_kbps;
        next.adaptive_network = self.adaptive_network;
        next.timestamp_pacing = self.timestamp_pacing;
        next.pacing_preference = self.pacing.id().into();
        next.smooth_playback = self.smooth_playback;
        next.upscale_enabled = self.upscale_enabled;
        next.upscale_height = self.upscale_height;
        next.sharpness = self.sharpness;
        next.upscaler = self.upscaler.id().into();
        next.hardware_decode = self.hardware_decode;
        next.zero_copy_video = self.zero_copy;
        next.present_mode = self.presentation.id().into();
        next.desired_frame_latency = self.queue_latency;
        next.match_stream_refresh = self.match_refresh;
        next.prefer_ipv6 = self.prefer_ipv6;
        next.remote_play_1080p = self.remote_play_1080p;
    }
    pub fn restart_required(self, current: Self) -> bool {
        self.hardware_decode != current.hardware_decode
            || self.zero_copy != current.zero_copy
            || self.presentation != current.presentation
            || self.queue_latency != current.queue_latency
    }
    pub fn summary(self) -> [String; 5] {
        let on = |flag| if flag { "on" } else { "off" };
        [
            format!(
                "Quality preset: {} · request {} at {} FPS · bitrate ceiling: {}",
                self.quality.id(),
                self.resolution.id(),
                self.frame_rate,
                if self.bitrate_ceiling_kbps == 0 {
                    "profile limit".into()
                } else {
                    format!("{} Mbps", self.bitrate_ceiling_kbps as f32 / 1000.0)
                }
            ),
            format!(
                "RTP pacing: {} ({}) · legacy Smooth: {} · adaptive network: {}",
                on(self.timestamp_pacing),
                self.pacing.id(),
                on(self.smooth_playback),
                on(self.adaptive_network)
            ),
            format!(
                "Upscaling: {} · {} to {}p · sharpness {:.2}",
                on(self.upscale_enabled),
                self.upscaler.id(),
                self.upscale_height,
                self.sharpness
            ),
            format!(
                "Hardware decode: {} · zero-copy: {} · presentation: {} · queue latency {}",
                on(self.hardware_decode),
                on(self.zero_copy),
                self.presentation.label(),
                self.queue_latency
            ),
            format!(
                "Refresh matching: {} · prefer IPv6: {} · Remote Play 1080p cap: {}",
                on(self.match_refresh),
                on(self.prefer_ipv6),
                on(self.remote_play_1080p)
            ),
        ]
    }
}

fn valid_slot<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Values>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<Values>(value)
        .ok()
        .filter(|v| v.validate().is_ok()))
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Profiles {
    #[serde(deserialize_with = "valid_slot")]
    home: Option<Values>,
    #[serde(deserialize_with = "valid_slot")]
    hotspot: Option<Values>,
    #[serde(deserialize_with = "valid_slot")]
    cloud: Option<Values>,
    #[serde(deserialize_with = "valid_slot")]
    battery: Option<Values>,
    #[serde(deserialize_with = "valid_slot")]
    previous: Option<Values>,
}
/// A malformed profile container cannot reset unrelated application preferences.
pub fn forgiving<'de, D: Deserializer<'de>>(d: D) -> Result<Profiles, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}
impl Profiles {
    pub fn get(self, slot: Slot) -> Option<Values> {
        match slot {
            Slot::Home => self.home,
            Slot::Hotspot => self.hotspot,
            Slot::Cloud => self.cloud,
            Slot::Battery => self.battery,
            Slot::Previous => self.previous,
        }
    }
    fn set(&mut self, slot: Slot, value: Option<Values>) {
        *match slot {
            Slot::Home => &mut self.home,
            Slot::Hotspot => &mut self.hotspot,
            Slot::Cloud => &mut self.cloud,
            Slot::Battery => &mut self.battery,
            Slot::Previous => &mut self.previous,
        } = value;
    }
}
/// Preserve a validated tuning baseline before an explicitly accepted adviser change.
/// The shared Previous slot is overwritten only for a different supported setup.
pub fn with_previous(
    current: &AppSettings,
    mut next: AppSettings,
) -> Result<AppSettings, &'static str> {
    let before = Values::capture(current)?;
    if Values::capture(&next)? != before {
        next.session_profiles.set(Slot::Previous, Some(before));
    }
    Ok(next)
}
#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    pub slot: Slot,
    pub saved: Option<Values>,
    pub current: Values,
    pub current_summary: [String; 5],
    pub saved_summary: Option<[String; 5]>,
    baseline: AppSettings,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Save,
    Apply,
    Delete,
}
impl Review {
    pub fn new(slot: Slot, settings: &AppSettings) -> Result<Self, &'static str> {
        let current = Values::capture(settings)?;
        let saved = settings.session_profiles.get(slot);
        Ok(Self {
            slot,
            saved,
            current,
            current_summary: current.summary(),
            saved_summary: saved.map(Values::summary),
            baseline: settings.clone(),
        })
    }
    pub fn is_current(&self, settings: &AppSettings) -> bool {
        self.baseline == *settings
    }
    pub fn commit(
        &self,
        settings: &AppSettings,
        busy: bool,
        operation: Operation,
    ) -> Result<AppSettings, &'static str> {
        if busy {
            return Err(
                "Disconnect and finish pending connections before changing a session profile.",
            );
        }
        if !self.is_current(settings) {
            return Err("Settings changed. Open the profile review again.");
        }
        let mut next = settings.clone();
        match operation {
            Operation::Save => {
                if self.slot == Slot::Previous {
                    return Err("Previous setup is reserved for profile rollback.");
                }
                next.session_profiles.set(self.slot, Some(self.current));
            }
            Operation::Delete => next.session_profiles.set(self.slot, None),
            Operation::Apply => {
                let saved = self.saved.ok_or("This profile has no saved setup yet.")?;
                saved.validate()?;
                if saved != self.current {
                    next.session_profiles
                        .set(Slot::Previous, Some(self.current));
                    saved.apply(&mut next);
                }
            }
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviewed_profiles_preserve_unrelated_preferences_and_previous_survives_serialization() {
        let original = AppSettings {
            locale: "de-DE".into(),
            deadzone: 0.27,
            intelligence_enabled: true,
            ..Default::default()
        };
        let saved = Review::new(Slot::Home, &original)
            .unwrap()
            .commit(&original, false, Operation::Save)
            .unwrap();
        let mut custom = saved.clone();
        custom.bitrate_ceiling_kbps = 5000;
        custom.upscale_enabled = false;
        let applied = Review::new(Slot::Home, &custom)
            .unwrap()
            .commit(&custom, false, Operation::Apply)
            .unwrap();
        assert_eq!(
            Values::capture(&applied).unwrap(),
            Values::capture(&original).unwrap()
        );
        assert_eq!(applied.locale, "de-DE");
        assert_eq!(applied.deadzone, 0.27);
        assert!(applied.intelligence_enabled);
        let loaded = crate::settings::from_json(&crate::settings::to_json(&applied)).unwrap();
        assert_eq!(loaded, applied);
        let restored = Review::new(Slot::Previous, &loaded)
            .unwrap()
            .commit(&loaded, false, Operation::Apply)
            .unwrap();
        assert_eq!(
            Values::capture(&restored).unwrap(),
            Values::capture(&custom).unwrap()
        );
        assert!(restored.session_profiles.get(Slot::Home).is_some());
    }
    #[test]
    fn busy_and_stale_review_cannot_overwrite_manual_edits_or_profiles() {
        let settings = AppSettings::default();
        let review = Review::new(Slot::Hotspot, &settings).unwrap();
        for op in [Operation::Save, Operation::Apply, Operation::Delete] {
            assert!(review.commit(&settings, true, op).is_err());
            let mut edited = settings.clone();
            edited.bitrate_ceiling_kbps = 7000;
            assert!(review.commit(&edited, false, op).is_err());
        }
        assert!(
            Review::new(Slot::Previous, &settings)
                .unwrap()
                .commit(&settings, false, Operation::Save)
                .is_err()
        );
    }
    #[test]
    fn invalid_slots_and_containers_do_not_reset_other_settings() {
        for raw in [
            r#"{"nexus":{"sessionProfiles":42},"stream":{"frameRate":30}}"#,
            r#"{"nexus":{"sessionProfiles":{"home":{"resolution":"private-input"}}},"stream":{"frameRate":30}}"#,
        ] {
            let s = crate::settings::from_json(raw).unwrap();
            assert_eq!(s.preferred_frame_rate, 30);
            assert_eq!(s.session_profiles, Profiles::default());
        }
        let mut settings = AppSettings {
            sharpness: f32::NAN,
            ..Default::default()
        };
        assert!(Values::capture(&settings).is_err());
        settings.sharpness = 0.25;
        settings.bitrate_ceiling_kbps = 30001;
        assert!(Values::capture(&settings).is_err());
    }
    #[test]
    fn already_matching_apply_preserves_previous_and_delete_keeps_live_values() {
        let s = AppSettings::default();
        let saved = Review::new(Slot::Cloud, &s)
            .unwrap()
            .commit(&s, false, Operation::Save)
            .unwrap();
        let same = Review::new(Slot::Cloud, &saved)
            .unwrap()
            .commit(&saved, false, Operation::Apply)
            .unwrap();
        assert_eq!(same, saved);
        assert!(same.session_profiles.get(Slot::Previous).is_none());
        let deleted = Review::new(Slot::Cloud, &same)
            .unwrap()
            .commit(&same, false, Operation::Delete)
            .unwrap();
        assert!(deleted.session_profiles.get(Slot::Cloud).is_none());
        assert_eq!(
            Values::capture(&deleted).unwrap(),
            Values::capture(&same).unwrap()
        );
    }
    #[test]
    fn invalid_neighbor_slot_and_unrecognised_metadata_do_not_survive_reload() {
        let s = AppSettings {
            locale: "en-AU".into(),
            ..Default::default()
        };
        let saved = Review::new(Slot::Home, &s)
            .unwrap()
            .commit(&s, false, Operation::Save)
            .unwrap();
        let mut json: serde_json::Value =
            serde_json::from_str(&crate::settings::to_json(&saved)).unwrap();
        json["nexus"]["sessionProfiles"]["home"]["ssid"] = "private-marker-not-retained".into();
        json["nexus"]["sessionProfiles"]["hotspot"] =
            serde_json::json!({"resolution":"unsupported"});
        let loaded = crate::settings::from_json(&json.to_string()).unwrap();
        assert_eq!(loaded.locale, "en-AU");
        assert_eq!(
            loaded.session_profiles.get(Slot::Home),
            saved.session_profiles.get(Slot::Home)
        );
        assert!(loaded.session_profiles.get(Slot::Hotspot).is_none());
        assert!(!crate::settings::to_json(&loaded).contains("private-marker"));
    }
    #[test]
    fn restart_notice_is_reserved_for_decoder_and_surface_changes() {
        let s = AppSettings::default();
        let before = Values::capture(&s).unwrap();
        let mut changed = s.clone();
        changed.bitrate_ceiling_kbps = 5000;
        assert!(!Values::capture(&changed).unwrap().restart_required(before));
        for field in 0..4 {
            let mut changed = s.clone();
            match field {
                0 => changed.hardware_decode = false,
                1 => changed.zero_copy_video = true,
                2 => changed.present_mode = "fifo".into(),
                _ => changed.desired_frame_latency = 2,
            }
            assert!(Values::capture(&changed).unwrap().restart_required(before));
        }
    }
}
