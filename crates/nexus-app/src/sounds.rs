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
    /// The startup chime: a soft rising arpeggio, about a second and a half.
    Chime,
}

/// Focus ticks closer together than this are dropped, so holding the stick doesn't buzz.
const MOVE_GAP: Duration = Duration::from_millis(45);

/// Interleaved stereo i16 PCM for `sound`.
pub fn render(sound: Sound) -> Vec<i16> {
    if sound == Sound::Chime {
        return chime();
    }
    // (start Hz, end Hz, duration ms, gain)
    let parts: &[(f32, f32, f32, f32)] = match sound {
        Sound::Move => &[(1400.0, 1400.0, 18.0, 0.05)],
        Sound::Select => &[(880.0, 880.0, 35.0, 0.08), (1320.0, 1320.0, 55.0, 0.08)],
        Sound::Back => &[(990.0, 990.0, 35.0, 0.07), (660.0, 660.0, 55.0, 0.07)],
        Sound::Open => &[(520.0, 1040.0, 120.0, 0.07)],
        Sound::Chime => &[],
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

/// C5, E5, G5 then C6 ringing out, each note overlapping the next (as in the iOS app).
fn chime() -> Vec<i16> {
    // (start s, Hz, ring s, gain)
    const NOTES: [(f32, f32, f32, f32); 4] = [
        (0.00, 523.25, 0.55, 0.045),
        (0.16, 659.25, 0.55, 0.045),
        (0.32, 783.99, 0.60, 0.045),
        (0.48, 1046.50, 1.00, 0.040),
    ];
    let total = NOTES
        .iter()
        .map(|(at, _, ring, _)| at + ring)
        .fold(0.0f32, f32::max);
    let n = (RATE as f32 * total) as usize;
    let mut mix = vec![0.0f32; n];
    for (at, hz, ring, gain) in NOTES {
        let start = (RATE as f32 * at) as usize;
        let len = (RATE as f32 * ring) as usize;
        for i in 0..len.min(n.saturating_sub(start)) {
            let t = i as f32 / RATE as f32;
            let env = (t * 200.0).min(1.0) * (-4.5 * t / ring).exp();
            // A touch of the octave makes it bell-like rather than a pure beep.
            let w = std::f32::consts::TAU * hz * t;
            mix[start + i] += (w.sin() + 0.25 * (2.0 * w).sin()) * env * gain;
        }
    }
    let mut out = Vec::with_capacity(n * 2);
    for v in mix {
        let s = (v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        out.push(s);
        out.push(s);
    }
    out
}

pub struct UiSounds {
    out: Option<AudioOutput>,
    last: Option<Instant>,
    last_move: Option<Instant>,
    pub enabled: bool,
    /// Set while a game is on screen: no interface sounds over the game.
    pub quiet: bool,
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
            last_move: None,
            enabled: true,
            quiet: false,
        }
    }

    pub fn play(&mut self, sound: Sound) {
        if !self.enabled || self.quiet {
            return;
        }
        if sound == Sound::Move {
            let now = Instant::now();
            if self
                .last_move
                .is_some_and(|t| now.duration_since(t) < MOVE_GAP)
            {
                return;
            }
            self.last_move = Some(now);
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

    #[test]
    fn chime_is_soft_and_rings_out() {
        let pcm = render(Sound::Chime);
        let secs = pcm.len() as f32 / 2.0 / RATE as f32;
        assert!((1.2..2.2).contains(&secs), "{secs}");
        let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!(peak < (i16::MAX as u16) / 6, "quiet: {peak}");
        // Fades to silence.
        assert!(
            pcm[pcm.len() - 200..]
                .iter()
                .all(|v| v.unsigned_abs() < 400)
        );
    }

    #[test]
    fn quiet_and_disabled_play_nothing() {
        let mut s = UiSounds::new();
        s.quiet = true;
        s.play(Sound::Select);
        assert!(s.out.is_none());
        s.quiet = false;
        s.enabled = false;
        s.play(Sound::Select);
        assert!(s.out.is_none());
    }
}
