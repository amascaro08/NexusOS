//! System volume through PipeWire's `wpctl` (WirePlumber), with `pactl` as a fallback.
//! Both ship with Bazzite; nothing here talks to the audio hardware directly.

use serde::Serialize;

use crate::{run_capture, which};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Volume {
    /// 0–1 (PipeWire allows boost above 1; it is clamped for the UI).
    pub level: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MixerBackend {
    Wpctl,
    Pactl,
    None,
}

pub fn detect_backend() -> MixerBackend {
    if which("wpctl").is_some() {
        MixerBackend::Wpctl
    } else if which("pactl").is_some() {
        MixerBackend::Pactl
    } else {
        MixerBackend::None
    }
}

/// `wpctl get-volume`: `Volume: 0.45` or `Volume: 0.45 [MUTED]`.
pub fn parse_wpctl(text: &str) -> Option<Volume> {
    let rest = text.trim().strip_prefix("Volume:")?.trim();
    let mut parts = rest.split_whitespace();
    let level: f32 = parts.next()?.parse().ok()?;
    Some(Volume {
        level: level.clamp(0.0, 1.0),
        muted: rest.contains("[MUTED]"),
    })
}

/// `pactl get-sink-volume @DEFAULT_SINK@`: the first `NN%`.
pub fn parse_pactl_volume(text: &str) -> Option<f32> {
    text.split_whitespace()
        .find_map(|w| w.strip_suffix('%')?.parse::<f32>().ok())
        .map(|p| (p / 100.0).clamp(0.0, 1.0))
}

pub fn get_volume(backend: MixerBackend) -> Option<Volume> {
    match backend {
        MixerBackend::Wpctl => parse_wpctl(&run_capture(
            "wpctl",
            &["get-volume", "@DEFAULT_AUDIO_SINK@"],
        )?),
        MixerBackend::Pactl => {
            let level = parse_pactl_volume(&run_capture(
                "pactl",
                &["get-sink-volume", "@DEFAULT_SINK@"],
            )?)?;
            let muted = run_capture("pactl", &["get-sink-mute", "@DEFAULT_SINK@"])
                .is_some_and(|t| t.contains("yes"));
            Some(Volume { level, muted })
        }
        MixerBackend::None => None,
    }
}

pub fn set_volume(backend: MixerBackend, level: f32) -> bool {
    let level = level.clamp(0.0, 1.0);
    match backend {
        MixerBackend::Wpctl => run_capture(
            "wpctl",
            &["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{level:.2}")],
        )
        .is_some(),
        MixerBackend::Pactl => run_capture(
            "pactl",
            &[
                "set-sink-volume",
                "@DEFAULT_SINK@",
                &format!("{}%", (level * 100.0).round() as u32),
            ],
        )
        .is_some(),
        MixerBackend::None => false,
    }
}

pub fn set_muted(backend: MixerBackend, muted: bool) -> bool {
    let flag = if muted { "1" } else { "0" };
    match backend {
        MixerBackend::Wpctl => {
            run_capture("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", flag]).is_some()
        }
        MixerBackend::Pactl => {
            run_capture("pactl", &["set-sink-mute", "@DEFAULT_SINK@", flag]).is_some()
        }
        MixerBackend::None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_output() {
        assert_eq!(
            parse_wpctl("Volume: 0.45\n"),
            Some(Volume {
                level: 0.45,
                muted: false
            })
        );
        assert_eq!(
            parse_wpctl("Volume: 1.30 [MUTED]"),
            Some(Volume {
                level: 1.0,
                muted: true
            })
        );
        assert_eq!(parse_wpctl("garbage"), None);
    }

    #[test]
    fn parses_pactl_output() {
        let t =
            "Volume: front-left: 39321 /  60% / -13.31 dB,   front-right: 39321 /  60% / -13.31 dB";
        assert_eq!(parse_pactl_volume(t), Some(0.6));
    }
}
