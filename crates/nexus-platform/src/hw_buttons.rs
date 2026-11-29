//! Hardware buttons for the NexusOS Gaming Mode session: power and volume.
//!
//! In Bazzite's Gaming Mode Steam handles the power button (a short press suspends) and
//! the volume buttons. When NexusOS replaces Steam nobody does, so they appear dead. This
//! watches the devices that carry those keys (the kernel's "Power Button"/"Sleep Button"
//! and, on InputPlumber systems, the "InputPlumber Keyboard" it routes the handheld's
//! built-in keys to),
//! suspends through logind on a short power press (holding still forces power-off in
//! firmware) and steps the PipeWire volume on volume keys.
//!
//! The event nodes are usually root-only; `nexusos --enable-buttons` installs a udev rule
//! that lets the desktop user (group `wheel`) read exactly these devices.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const KEY_POWER: u16 = 116;
const KEY_SLEEP: u16 = 142;
const KEY_MUTE: u16 = 113;
const KEY_VOLUMEDOWN: u16 = 114;
const KEY_VOLUMEUP: u16 = 115;
/// Volume change per key press (and per auto-repeat).
const VOLUME_STEP: f32 = 0.05;
const EV_KEY: u16 = 1;
/// Presses held longer than this are left alone (long-press menus / forced power-off).
const SHORT_PRESS: Duration = Duration::from_millis(1500);

/// Input device names that carry the power, sleep or volume keys.
///
/// Not the raw "AT Translated Set 2 keyboard"/"Asus WMI hotkeys": InputPlumber hides
/// those and re-emits their keys on its keyboard, so reading both would double each press.
pub const NAMES: [&str; 3] = ["Power Button", "Sleep Button", "InputPlumber Keyboard"];

/// `/dev/input/eventN` nodes of the power/sleep button devices (under `/sys` of `root`).
pub fn find_nodes(root: &crate::SysRoot) -> Vec<PathBuf> {
    root.list("/sys/class/input")
        .into_iter()
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().into_owned();
            if !name.starts_with("event") {
                return None;
            }
            let dev_name = root.read_trimmed(p.join("device/name"))?;
            NAMES
                .contains(&dev_name.as_str())
                .then(|| Path::new("/dev/input").join(name))
        })
        .collect()
}

/// One line per node for `--diagnose`: readable or why not.
pub fn status(root: &crate::SysRoot) -> String {
    let nodes = find_nodes(root);
    if nodes.is_empty() {
        return "no power button input device found".into();
    }
    nodes
        .iter()
        .map(|n| match std::fs::File::open(n) {
            Ok(_) => format!("{}: readable", n.display()),
            Err(e) => format!(
                "{}: {e} (allow with `nexusos --enable-buttons`)",
                n.display()
            ),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `(type, code, value)` of one `struct input_event` (64-bit layout: 16-byte timeval).
pub fn parse_event(buf: &[u8; 24]) -> (u16, u16, i32) {
    let kind = u16::from_ne_bytes([buf[16], buf[17]]);
    let code = u16::from_ne_bytes([buf[18], buf[19]]);
    let value = i32::from_ne_bytes([buf[20], buf[21], buf[22], buf[23]]);
    (kind, code, value)
}

#[cfg(target_os = "linux")]
fn suspend() {
    let result = zbus::blocking::Connection::system().and_then(|conn| {
        conn.call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "Suspend",
            &(false,),
        )
        .map(|_| ())
    });
    match result {
        Ok(()) => tracing::info!(target: "Platform", "power button: suspending"),
        Err(e) => tracing::warn!(target: "Platform", "power button: suspend failed: {e}"),
    }
}

#[cfg(not(target_os = "linux"))]
fn suspend() {}

/// What a key event should do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Suspend,
    VolumeStep(f32),
    ToggleMute,
}

/// Tracks presses: power suspends on a short release; volume keys act on press and on
/// auto-repeat (value 2).
#[derive(Debug, Default)]
pub struct ButtonState {
    power_down: Option<Instant>,
}

impl ButtonState {
    pub fn handle(&mut self, code: u16, value: i32, now: Instant) -> Option<Action> {
        match code {
            KEY_POWER | KEY_SLEEP => match value {
                1 => {
                    self.power_down = Some(now);
                    None
                }
                0 => self
                    .power_down
                    .take()
                    .filter(|t| now.saturating_duration_since(*t) < SHORT_PRESS)
                    .map(|_| Action::Suspend),
                _ => None,
            },
            KEY_VOLUMEUP if value >= 1 => Some(Action::VolumeStep(VOLUME_STEP)),
            KEY_VOLUMEDOWN if value >= 1 => Some(Action::VolumeStep(-VOLUME_STEP)),
            KEY_MUTE if value == 1 => Some(Action::ToggleMute),
            _ => None,
        }
    }
}

fn perform(action: Action) {
    let mixer = crate::audio::detect_backend();
    match action {
        Action::Suspend => suspend(),
        Action::VolumeStep(step) => {
            let current = crate::audio::get_volume(mixer);
            let level = current.map_or(0.5, |v| v.level) + step;
            if current.is_some_and(|v| v.muted) {
                crate::audio::set_muted(mixer, false);
            }
            crate::audio::set_volume(mixer, level);
        }
        Action::ToggleMute => {
            let muted = crate::audio::get_volume(mixer).is_some_and(|v| v.muted);
            crate::audio::set_muted(mixer, !muted);
        }
    }
}

/// Starts one watcher thread per readable button device. Returns how many were started
/// (0 when none is readable; the reason is logged).
pub fn spawn(root: &crate::SysRoot) -> usize {
    let mut started = 0;
    for node in find_nodes(root) {
        let file = match std::fs::File::open(&node) {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!(target: "Platform", "button device {} not readable ({e}); run `nexusos --enable-buttons` once", node.display());
                continue;
            }
        };
        let spawned = std::thread::Builder::new()
            .name("nexus-hw-buttons".into())
            .spawn(move || {
                use std::io::Read;
                let mut file = file;
                let mut buf = [0u8; 24];
                let mut state = ButtonState::default();
                while file.read_exact(&mut buf).is_ok() {
                    let (kind, code, value) = parse_event(&buf);
                    if kind != EV_KEY {
                        continue;
                    }
                    if let Some(action) = state.handle(code, value, Instant::now()) {
                        tracing::info!(target: "Platform", "hardware button: {action:?}");
                        perform(action);
                    }
                }
            });
        if spawned.is_ok() {
            tracing::info!(target: "Platform", "hardware buttons: watching {}", node.display());
            started += 1;
        }
    }
    started
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write;

    #[test]
    fn parses_a_key_event() {
        let mut buf = [0u8; 24];
        buf[16..18].copy_from_slice(&EV_KEY.to_ne_bytes());
        buf[18..20].copy_from_slice(&KEY_POWER.to_ne_bytes());
        buf[20..24].copy_from_slice(&1i32.to_ne_bytes());
        assert_eq!(parse_event(&buf), (EV_KEY, KEY_POWER, 1));
    }

    #[test]
    fn power_short_press_suspends_long_does_not() {
        let t0 = Instant::now();
        let mut s = ButtonState::default();
        assert_eq!(s.handle(KEY_POWER, 1, t0), None);
        assert_eq!(
            s.handle(KEY_POWER, 0, t0 + Duration::from_millis(200)),
            Some(Action::Suspend)
        );
        assert_eq!(s.handle(KEY_POWER, 1, t0), None);
        assert_eq!(s.handle(KEY_POWER, 0, t0 + Duration::from_secs(3)), None);
    }

    #[test]
    fn volume_keys_step_on_press_and_repeat() {
        let t = Instant::now();
        let mut s = ButtonState::default();
        assert_eq!(
            s.handle(KEY_VOLUMEUP, 1, t),
            Some(Action::VolumeStep(VOLUME_STEP))
        );
        assert_eq!(
            s.handle(KEY_VOLUMEUP, 2, t),
            Some(Action::VolumeStep(VOLUME_STEP))
        );
        assert_eq!(s.handle(KEY_VOLUMEUP, 0, t), None);
        assert_eq!(
            s.handle(KEY_VOLUMEDOWN, 1, t),
            Some(Action::VolumeStep(-VOLUME_STEP))
        );
        assert_eq!(s.handle(KEY_MUTE, 1, t), Some(Action::ToggleMute));
    }

    #[test]
    fn finds_power_button_nodes() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "sys/class/input/event0/device/name", "Power Button\n");
        write(
            r,
            "sys/class/input/event5/device/name",
            "Microsoft X-Box 360 pad\n",
        );
        write(r, "sys/class/input/event1/device/name", "Sleep Button\n");
        let nodes = find_nodes(&crate::SysRoot::new(r));
        assert_eq!(
            nodes,
            vec![
                PathBuf::from("/dev/input/event0"),
                PathBuf::from("/dev/input/event1")
            ]
        );
    }
}
