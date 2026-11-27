//! NexusOS streaming profiles.
//!
//! A profile is a preset over the individual stream settings. These are *requests*:
//! the Xbox service decides the resolution, frame rate and bitrate it actually sends
//! (the diagnostics overlay shows the negotiated values), and client-side upscaling
//! only changes how the received video is scaled to the panel.

use crate::state::AppSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamProfile {
    BatterySaver,
    Balanced,
    MaximumQuality,
    Custom,
}

impl StreamProfile {
    pub const ALL: [StreamProfile; 4] = [
        StreamProfile::BatterySaver,
        StreamProfile::Balanced,
        StreamProfile::MaximumQuality,
        StreamProfile::Custom,
    ];

    pub fn id(self) -> &'static str {
        match self {
            StreamProfile::BatterySaver => "battery",
            StreamProfile::Balanced => "balanced",
            StreamProfile::MaximumQuality => "quality",
            StreamProfile::Custom => "custom",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "battery" => StreamProfile::BatterySaver,
            "quality" => StreamProfile::MaximumQuality,
            "custom" => StreamProfile::Custom,
            _ => StreamProfile::Balanced,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StreamProfile::BatterySaver => "Battery saver",
            StreamProfile::Balanced => "Balanced",
            StreamProfile::MaximumQuality => "Maximum quality",
            StreamProfile::Custom => "Custom",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            StreamProfile::BatterySaver => {
                "Requests 720p with a conservative bitrate and skips upscaling to save power."
            }
            StreamProfile::Balanced => {
                "Requests 1080p at 60 FPS where the service supports it. Recommended."
            }
            StreamProfile::MaximumQuality => {
                "Requests the highest resolution the service offers, with FSR sharpening."
            }
            StreamProfile::Custom => "Use the individual settings below.",
        }
    }

    /// Applies the preset to `settings` (no-op for Custom). Returns whether anything
    /// changed.
    pub fn apply(self, settings: &mut AppSettings) -> bool {
        let before = settings.clone();
        settings.stream_profile = self.id().to_owned();
        match self {
            StreamProfile::BatterySaver => {
                settings.resolution_profile = "720p".into();
                settings.preferred_frame_rate = 60;
                settings.upscale_enabled = false;
                settings.hardware_decode = true;
            }
            StreamProfile::Balanced => {
                settings.resolution_profile = "1080p".into();
                settings.preferred_frame_rate = 60;
                settings.upscale_enabled = true;
                settings.upscale_height = 1080;
                settings.upscaler = "fsr".into();
                settings.sharpness = 0.25;
                settings.hardware_decode = true;
            }
            StreamProfile::MaximumQuality => {
                settings.resolution_profile = "1440p".into();
                settings.preferred_frame_rate = 60;
                settings.upscale_enabled = true;
                settings.upscale_height = 1440;
                settings.upscaler = "fsr".into();
                settings.sharpness = 0.4;
                settings.hardware_decode = true;
            }
            StreamProfile::Custom => {}
        }
        *settings != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for p in StreamProfile::ALL {
            assert_eq!(StreamProfile::from_id(p.id()), p);
        }
        assert_eq!(StreamProfile::from_id("garbage"), StreamProfile::Balanced);
    }

    #[test]
    fn battery_saver_lowers_resolution() {
        let mut s = AppSettings::default();
        assert!(StreamProfile::BatterySaver.apply(&mut s));
        assert_eq!(s.resolution_profile, "720p");
        assert!(!s.upscale_enabled);
        assert_eq!(s.stream_profile, "battery");
    }

    #[test]
    fn custom_keeps_settings() {
        let mut s = AppSettings {
            resolution_profile: "1440p".into(),
            ..AppSettings::default()
        };
        StreamProfile::Custom.apply(&mut s);
        assert_eq!(s.resolution_profile, "1440p");
        assert_eq!(s.stream_profile, "custom");
    }

    #[test]
    fn balanced_is_default() {
        let mut s = AppSettings::default();
        assert!(
            !StreamProfile::Balanced.apply(&mut s),
            "defaults are the Balanced preset"
        );
    }
}
