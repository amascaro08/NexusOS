// NexusOS — GPL-3.0-only.
//! Reversible presets for the existing FSR 1.0 path. They change only local image
//! processing requests, never stream resolution, bitrate, colour range or power.
use crate::state::AppSettings;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Native,
    Gentle,
    Crisp,
}
impl Preset {
    pub const ALL: [Self; 3] = [Self::Native, Self::Gentle, Self::Crisp];
    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "Native · no FSR passes",
            Self::Gentle => "FSR gentle · up to 1080p",
            Self::Crisp => "FSR crisp · up to 1440p",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Native => {
                "Bypass spatial upscaling. The display still scales the picture to fit."
            }
            Self::Gentle => {
                "Conservative sharpening with the existing FSR noise damping. Never downscales."
            }
            Self::Crisp => {
                "Higher local output target and stronger sharpening. More GPU work may be required."
            }
        }
    }
    pub fn apply(self, settings: &mut AppSettings) {
        settings.upscale_enabled = self != Self::Native;
        if self != Self::Native {
            settings.upscaler = "fsr".into();
            settings.upscale_height = if self == Self::Gentle { 1080 } else { 1440 };
            settings.sharpness = if self == Self::Gentle { 1.0 } else { 0.5 };
        }
    }
    pub fn selected(settings: &AppSettings) -> Option<Self> {
        if !settings.upscale_enabled {
            return Some(Self::Native);
        }
        if settings.upscaler != "fsr" {
            return None;
        }
        [Self::Gentle, Self::Crisp].into_iter().find(|preset| {
            let mut expected = settings.clone();
            preset.apply(&mut expected);
            settings.upscale_height == expected.upscale_height
                && settings.sharpness == expected.sharpness
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_only_change_reversible_local_image_fields() {
        let before = AppSettings {
            resolution_profile: "720p".into(),
            bitrate_ceiling_kbps: 8000,
            power_mode: crate::power_policy::Mode::Endurance,
            ..Default::default()
        };
        for preset in Preset::ALL {
            let mut settings = before.clone();
            preset.apply(&mut settings);
            assert_eq!(Preset::selected(&settings), Some(preset));
            settings.upscale_enabled = before.upscale_enabled;
            settings.upscale_height = before.upscale_height;
            settings.upscaler = before.upscaler.clone();
            settings.sharpness = before.sharpness;
            assert_eq!(settings, before);
        }
        assert_eq!(
            Preset::selected(&AppSettings::default()),
            None,
            "preserve existing custom/default image choices"
        );
    }
}
