//! NexusOS: subtle navigation sounds, synthesised at runtime (no bundled audio assets).
//!
//! The output device is opened on the first sound and released after a short idle
//! period so the audio stack can power down.

use std::time::{Duration, Instant};

use nexus_media::AudioOutput;

const RATE: u32 = 48_000;
const IDLE_RELEASE: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    Move,
    Select,
    Back,
    Open,
}

/// Interleaved stereo i16 PCM for `sound`.
pub fn render(sound: Sound) -> Vec<i16> {
    // (start Hz, end Hz, duration ms, gain)
    let parts: &[(f32, f32, f32, f32)] = match sound {
        Sound::Move => &[(1400.0, 1400.0, 18.0, 0.05)],
        Sound::Select => &[(880.0, 880.0, 35.0, 0.08), (1320.0, 1320.0, 55.0, 0.08)],
        Sound::Back => &[(990.0, 990.0, 35.0, 0.07), (660.0, 660.0, 55.0, 0.07)],
        Sound::Open => &[(520.0, 1040.0, 120.0, 0.07)],
    };
    let mut out = Vec::new();
    for &(f0, f1, ms, gain) in parts {
        let n = (RATE as f32 * ms / 1000.0) as usize;
        let mut phase = 0.0f32;
        for i in 0..n {
            let t = i as f32 / n as f32;
            let f = f0 + (f1 - f0) * t;
            phase += std::f32::consts::TAU * f / RATE as f32;
            // Short attack, exponential release: a soft "tick", never a beep.
            let env = (t * 40.0).min(1.0) * (-5.0 * t).exp();
            let s = (phase.sin() * env * gain * i16::MAX as f32) as i16;
            out.push(s);
            out.push(s);
        }
    }
    out
}

pub struct UiSounds {
    out: Option<AudioOutput>,
    last: Option<Instant>,
    pub enabled: bool,
}

impl Default for UiSounds {
    fn default() -> Self {
        Self::new()
    }
}

impl UiSounds {
    pub fn new() -> Self {
        Self {
            out: None,
            last: None,
            enabled: true,
        }
    }

    pub fn play(&mut self, sound: Sound) {
        if !self.enabled {
            return;
        }
        let out = self.out.get_or_insert_with(AudioOutput::new);
        out.push(&render(sound), RATE, 2);
        self.last = Some(Instant::now());
    }

    /// Releases the device after [`IDLE_RELEASE`] without sounds. Call once per frame.
    pub fn tick(&mut self) {
        if self.last.is_some_and(|t| t.elapsed() > IDLE_RELEASE) {
            if let Some(out) = &mut self.out {
                out.stop();
            }
            self.last = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_short_and_quiet() {
        for s in [Sound::Move, Sound::Select, Sound::Back, Sound::Open] {
            let pcm = render(s);
            assert!(!pcm.is_empty());
            assert!(pcm.len() < (RATE as usize) * 2 / 4, "under 250 ms");
            let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap();
            assert!(peak < (i16::MAX as u16) / 8, "quiet: {peak}");
        }
    }
}
