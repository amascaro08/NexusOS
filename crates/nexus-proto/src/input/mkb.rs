//! NexusOS: mouse and keyboard play.
//!
//! Two ways to play with a mouse and keyboard:
//!
//! - **Native**: cloud games that list mouse and keyboard support get the real keys and
//!   mouse movement (the protocol's mouse and keyboard reports, see
//!   [`super::keys`]). The host does that itself; this module only decides
//!   when ([`MkbMode::native_for`]).
//! - **Controller**: everything else (Remote Play, PC streaming, cloud games without
//!   mouse and keyboard support) sees a virtual controller. [`MkbController`] turns key
//!   presses, mouse buttons, the wheel and mouse movement into that controller's buttons
//!   and sticks through a remappable [`KeyMap`].
//!
//! Key names are egui's `Key::name()` spellings plus the mouse names in
//! [`super::keys::MOUSE_NAMES`]; the iOS app uses the same names.

use std::collections::{BTreeMap, BTreeSet};

use super::keys::is_mouse_name;
use super::models::{GamepadButtons, Vec2};

// ----------------------------------------------------------------------------- mode

/// When mouse and keyboard reach games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MkbMode {
    /// Native mouse and keyboard for cloud games that support it, a mapped controller
    /// everywhere else.
    #[default]
    Auto,
    /// Always a mapped controller, even for games with native support.
    Controller,
    /// Mouse and keyboard don't control games.
    Off,
}

impl MkbMode {
    pub const ALL: [MkbMode; 3] = [MkbMode::Auto, MkbMode::Controller, MkbMode::Off];

    /// The settings-file spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            MkbMode::Auto => "auto",
            MkbMode::Controller => "controller",
            MkbMode::Off => "off",
        }
    }

    /// Parses the settings-file spelling; anything unknown is [`MkbMode::Auto`].
    pub fn from_name(name: &str) -> Self {
        match name {
            "controller" => MkbMode::Controller,
            "off" => MkbMode::Off,
            _ => MkbMode::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MkbMode::Auto => "Auto",
            MkbMode::Controller => "Always as a controller",
            MkbMode::Off => "Off",
        }
    }

    /// Whether this stream gets native mouse and keyboard: only cloud games whose title
    /// details list `"MKB"`, and only in [`MkbMode::Auto`].
    pub fn native_for(self, cloud: bool, supports_mkb: bool) -> bool {
        self == MkbMode::Auto && cloud && supports_mkb
    }

    /// Whether mouse and keyboard reach the game at all.
    pub fn enabled(self) -> bool {
        self != MkbMode::Off
    }
}

/// Whether a title's `supportedInputTypes` lists native mouse and keyboard.
pub fn supports_native_mkb<S: AsRef<str>>(input_types: &[S]) -> bool {
    input_types
        .iter()
        .any(|t| t.as_ref().eq_ignore_ascii_case("MKB"))
}

// ----------------------------------------------------------------------------- actions

/// One thing a key can do on the virtual controller: its id (stored in settings) and
/// its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub id: &'static str,
    pub label: &'static str,
}

/// Every action, in the order the settings screen lists them. Button ids are the
/// `GamepadInputSource::set_key` names; the stick ids are handled here.
pub const ACTIONS: [Action; 24] = [
    Action {
        id: "left-stick-up",
        label: "Move forward",
    },
    Action {
        id: "left-stick-down",
        label: "Move back",
    },
    Action {
        id: "left-stick-left",
        label: "Move left",
    },
    Action {
        id: "left-stick-right",
        label: "Move right",
    },
    Action {
        id: "a",
        label: "A",
    },
    Action {
        id: "b",
        label: "B",
    },
    Action {
        id: "x",
        label: "X",
    },
    Action {
        id: "y",
        label: "Y",
    },
    Action {
        id: "left-trigger",
        label: "LT",
    },
    Action {
        id: "right-trigger",
        label: "RT",
    },
    Action {
        id: "left-shoulder",
        label: "LB",
    },
    Action {
        id: "right-shoulder",
        label: "RB",
    },
    Action {
        id: "left-thumb",
        label: "Left stick click",
    },
    Action {
        id: "right-thumb",
        label: "Right stick click",
    },
    Action {
        id: "menu",
        label: "Menu",
    },
    Action {
        id: "view",
        label: "View",
    },
    Action {
        id: "dpad-up",
        label: "D-pad up",
    },
    Action {
        id: "dpad-down",
        label: "D-pad down",
    },
    Action {
        id: "dpad-left",
        label: "D-pad left",
    },
    Action {
        id: "dpad-right",
        label: "D-pad right",
    },
    Action {
        id: "right-stick-up",
        label: "Look up",
    },
    Action {
        id: "right-stick-down",
        label: "Look down",
    },
    Action {
        id: "right-stick-left",
        label: "Look left",
    },
    // Look right is the last action; mouse movement usually covers looking.
    Action {
        id: "right-stick-right",
        label: "Look right",
    },
];

/// The canonical `&'static str` for an action id, or `None` for an unknown id.
pub fn action_id(id: &str) -> Option<&'static str> {
    ACTIONS.iter().find(|a| a.id == id).map(|a| a.id)
}

/// The label for an action id.
pub fn action_label(id: &str) -> Option<&'static str> {
    ACTIONS.iter().find(|a| a.id == id).map(|a| a.label)
}

/// The key that opens the NexusOS guide and frees the mouse. Never sent to games and
/// can't be bound.
pub const GUIDE_KEY: &str = "F1";

/// The default key map: WASD moves, the mouse looks, left click fires (RT), right click
/// aims (LT), with the rest laid out like most console shooters.
pub const DEFAULT_BINDINGS: [(&str, &str); 28] = [
    ("W", "left-stick-up"),
    ("S", "left-stick-down"),
    ("A", "left-stick-left"),
    ("D", "left-stick-right"),
    ("MouseLeft", "right-trigger"),
    ("MouseRight", "left-trigger"),
    ("MouseMiddle", "right-thumb"),
    ("WheelUp", "y"),
    ("WheelDown", "y"),
    ("Space", "a"),
    ("Enter", "a"),
    ("ControlLeft", "b"),
    ("C", "b"),
    ("Backspace", "b"),
    ("R", "x"),
    ("E", "x"),
    ("1", "y"),
    ("Q", "left-shoulder"),
    ("F", "right-shoulder"),
    ("ShiftLeft", "left-thumb"),
    ("V", "right-thumb"),
    ("Escape", "menu"),
    ("Tab", "view"),
    ("M", "view"),
    ("Up", "dpad-up"),
    ("Down", "dpad-down"),
    ("Left", "dpad-left"),
    ("Right", "dpad-right"),
];

// ----------------------------------------------------------------------------- key map

/// Which key does what. Keys are key or mouse names, values action ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyMap {
    bindings: BTreeMap<String, &'static str>,
}

impl Default for KeyMap {
    fn default() -> Self {
        Self {
            bindings: DEFAULT_BINDINGS
                .iter()
                .map(|(key, action)| ((*key).to_owned(), *action))
                .collect(),
        }
    }
}

impl KeyMap {
    /// The saved map, or the defaults when nothing is saved. Unknown actions and the
    /// guide key are dropped.
    pub fn from_saved(saved: &BTreeMap<String, String>) -> Self {
        if saved.is_empty() {
            return Self::default();
        }
        Self {
            bindings: saved
                .iter()
                .filter(|(key, _)| key.as_str() != GUIDE_KEY)
                .filter_map(|(key, action)| Some((key.clone(), action_id(action)?)))
                .collect(),
        }
    }

    /// The map as saved; empty when it is the default map, so a later change to the
    /// defaults reaches people who never remapped.
    pub fn to_saved(&self) -> BTreeMap<String, String> {
        if self.is_default() {
            return BTreeMap::new();
        }
        self.bindings
            .iter()
            .map(|(k, v)| (k.clone(), (*v).to_owned()))
            .collect()
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// What `key` does, if anything.
    pub fn action(&self, key: &str) -> Option<&'static str> {
        self.bindings.get(key).copied()
    }

    /// The keys bound to `action`, keyboard keys first.
    pub fn keys_for(&self, action: &str) -> Vec<&str> {
        let mut keys: Vec<&str> = self
            .bindings
            .iter()
            .filter(|(_, a)| **a == action)
            .map(|(k, _)| k.as_str())
            .collect();
        keys.sort_by_key(|k| (is_mouse_name(k), k.len(), k.to_string()));
        keys
    }

    /// Makes `key` the only key for `action`: the action's old keys are unbound and the
    /// key stops doing whatever it did before. Returns false (and changes nothing) for an
    /// unknown action or the guide key.
    pub fn rebind(&mut self, action: &str, key: &str) -> bool {
        let Some(action) = action_id(action) else {
            return false;
        };
        if key == GUIDE_KEY || key.is_empty() {
            return false;
        }
        self.bindings.retain(|_, a| *a != action);
        self.bindings.insert(key.to_owned(), action);
        true
    }

    /// Unbinds every key of `action`.
    pub fn clear(&mut self, action: &str) {
        self.bindings.retain(|_, a| *a != action);
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &'static str)> {
        self.bindings.iter().map(|(k, v)| (k.as_str(), *v))
    }
}

// ----------------------------------------------------------------------------- mouse look

/// Mouse speed (counts per second) that gives a full right-stick deflection at
/// sensitivity 1.
pub const FULL_DEFLECTION_SPEED: f32 = 1500.0;
/// Smallest stick deflection once the mouse moves at all, so slow movement gets past the
/// game's own stick dead zone.
pub const LOOK_ANTI_DEADZONE: f32 = 0.2;
/// Smoothing time constant for the look stick, in seconds.
pub const LOOK_SMOOTHING_SECS: f32 = 0.025;
/// How long a wheel notch holds its button down, in seconds.
pub const WHEEL_PRESS_SECS: f64 = 0.08;

/// Turns mouse movement into a right-stick deflection.
#[derive(Debug, Clone, PartialEq)]
pub struct MouseLook {
    /// Multiplier on [`FULL_DEFLECTION_SPEED`]; 1.0 is the default.
    pub sensitivity: f32,
    pub invert_y: bool,
    pending: (f32, f32),
    value: Vec2,
    last_tick: Option<f64>,
}

impl MouseLook {
    pub fn new(sensitivity: f32, invert_y: bool) -> Self {
        Self {
            sensitivity: sensitivity.clamp(0.1, 5.0),
            invert_y,
            pending: (0.0, 0.0),
            value: Vec2::ZERO,
            last_tick: None,
        }
    }

    /// Raw mouse movement (x right, y down) since the last call.
    pub fn add_motion(&mut self, dx: f32, dy: f32) {
        self.pending.0 += dx;
        self.pending.1 += dy;
    }

    /// The stick deflection (y up) at `now` (seconds), from the movement since the last
    /// tick.
    pub fn tick(&mut self, now: f64) -> Vec2 {
        let dt = self
            .last_tick
            .map_or(1.0 / 60.0, |last| (now - last).clamp(0.001, 0.1) as f32);
        self.last_tick = Some(now);
        let (dx, dy) = std::mem::take(&mut self.pending);
        let scale = self.sensitivity / (FULL_DEFLECTION_SPEED * dt);
        let y_sign = if self.invert_y { 1.0 } else { -1.0 };
        let mut target = Vec2::new(dx * scale, dy * scale * y_sign);
        let magnitude = target.x.hypot(target.y);
        if magnitude > 0.0 {
            let shaped = LOOK_ANTI_DEADZONE + (1.0 - LOOK_ANTI_DEADZONE) * magnitude.min(1.0);
            target = Vec2::new(target.x / magnitude * shaped, target.y / magnitude * shaped);
        }
        let alpha = 1.0 - (-dt / LOOK_SMOOTHING_SECS).exp();
        let mut value = Vec2::new(
            self.value.x + (target.x - self.value.x) * alpha,
            self.value.y + (target.y - self.value.y) * alpha,
        );
        if magnitude == 0.0 && value.x.hypot(value.y) < LOOK_ANTI_DEADZONE * 0.5 {
            value = Vec2::ZERO;
        }
        self.value = value;
        value
    }

    /// Whether the stick is still moving or deflected (the host keeps ticking).
    pub fn active(&self) -> bool {
        self.pending != (0.0, 0.0) || self.value != Vec2::ZERO
    }

    pub fn reset(&mut self) {
        self.pending = (0.0, 0.0);
        self.value = Vec2::ZERO;
        self.last_tick = None;
    }
}

// ----------------------------------------------------------------------------- controller

/// What the virtual controller should do next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MkbOutput {
    /// A `GamepadInputSource::set_key` name (triggers included) went down or up.
    Button {
        name: &'static str,
        pressed: bool,
    },
    LeftStick(Vec2),
    RightStick(Vec2),
}

/// Keys, mouse buttons, the wheel and mouse movement as a virtual controller.
#[derive(Debug, Clone)]
pub struct MkbController {
    map: KeyMap,
    look: MouseLook,
    held: BTreeSet<String>,
    /// How many held keys press each button, so two keys on one button behave.
    buttons: BTreeMap<&'static str, u32>,
    wheel_releases: Vec<(&'static str, f64)>,
    left: Vec2,
    right: Vec2,
}

impl MkbController {
    pub fn new(map: KeyMap, look: MouseLook) -> Self {
        Self {
            map,
            look,
            held: BTreeSet::new(),
            buttons: BTreeMap::new(),
            wheel_releases: Vec::new(),
            left: Vec2::ZERO,
            right: Vec2::ZERO,
        }
    }

    pub fn map(&self) -> &KeyMap {
        &self.map
    }

    /// Swaps in new settings. Everything held is released first.
    pub fn configure(&mut self, map: KeyMap, look: MouseLook, out: &mut Vec<MkbOutput>) {
        self.release_all(out);
        self.map = map;
        self.look = look;
    }

    /// Whether `key` is bound (the host consumes bound keys so menus don't see them).
    pub fn binds(&self, key: &str) -> bool {
        self.map.action(key).is_some()
    }

    /// A key or mouse button went down or up. Repeats and unbound keys do nothing.
    pub fn key(&mut self, key: &str, pressed: bool, out: &mut Vec<MkbOutput>) {
        let Some(action) = self.map.action(key) else {
            return;
        };
        let changed = if pressed {
            self.held.insert(key.to_owned())
        } else {
            self.held.remove(key)
        };
        if changed {
            self.apply(action, pressed, out);
        }
    }

    /// Wheel notches (positive up). Each notch taps its bound button.
    pub fn wheel(&mut self, notches: f32, now: f64, out: &mut Vec<MkbOutput>) {
        if notches == 0.0 {
            return;
        }
        let name = if notches > 0.0 {
            "WheelUp"
        } else {
            "WheelDown"
        };
        let Some(action) = self.map.action(name) else {
            return;
        };
        if self.wheel_releases.iter().any(|(a, _)| *a == action) {
            // Still held from the last notch; extend it.
            for release in &mut self.wheel_releases {
                if release.0 == action {
                    release.1 = now + WHEEL_PRESS_SECS;
                }
            }
            return;
        }
        self.wheel_releases.push((action, now + WHEEL_PRESS_SECS));
        self.apply(action, true, out);
    }

    /// Mouse movement (x right, y down).
    pub fn mouse_motion(&mut self, dx: f32, dy: f32) {
        self.look.add_motion(dx, dy);
    }

    /// Updates the look stick and releases finished wheel taps. Returns true while the
    /// host should keep ticking (the stick is moving or a wheel tap is held).
    pub fn tick(&mut self, now: f64, out: &mut Vec<MkbOutput>) -> bool {
        let due: Vec<&'static str> = self
            .wheel_releases
            .iter()
            .filter(|(_, at)| *at <= now)
            .map(|(a, _)| *a)
            .collect();
        self.wheel_releases.retain(|(_, at)| *at > now);
        for action in due {
            self.apply(action, false, out);
        }
        let moving = self.look.active();
        self.look.tick(now);
        if moving {
            self.update_right(out);
        }
        self.look.active() || !self.wheel_releases.is_empty()
    }

    /// Lets go of everything (focus loss, guide, mode change).
    pub fn release_all(&mut self, out: &mut Vec<MkbOutput>) {
        let held: Vec<String> = self.held.iter().cloned().collect();
        for key in held {
            self.key(&key, false, out);
        }
        let wheel: Vec<&'static str> = self.wheel_releases.drain(..).map(|(a, _)| a).collect();
        for action in wheel {
            self.apply(action, false, out);
        }
        self.look.reset();
        self.update_right(out);
    }

    fn apply(&mut self, action: &'static str, pressed: bool, out: &mut Vec<MkbOutput>) {
        if action.starts_with("left-stick-") {
            self.update_left(out);
        } else if action.starts_with("right-stick-") {
            self.update_right(out);
        } else {
            let count = self.buttons.entry(action).or_insert(0);
            let was = *count;
            if pressed {
                *count += 1;
            } else {
                *count = count.saturating_sub(1);
            }
            if (was == 0) != (*count == 0) {
                out.push(MkbOutput::Button {
                    name: action,
                    pressed: *count > 0,
                });
            }
            if *count == 0 {
                self.buttons.remove(action);
            }
        }
    }

    /// Summed direction of the held keys bound to `prefix-up/down/left/right`, plus the
    /// held wheel taps. Opposite keys cancel; the result is clamped.
    fn stick_from_keys(&self, prefix: &str) -> Vec2 {
        let mut x = 0.0f32;
        let mut y = 0.0f32;
        let actions = self
            .held
            .iter()
            .filter_map(|k| self.map.action(k))
            .chain(self.wheel_releases.iter().map(|(a, _)| *a));
        for action in actions {
            match action.strip_prefix(prefix) {
                Some("up") => y += 1.0,
                Some("down") => y -= 1.0,
                Some("left") => x -= 1.0,
                Some("right") => x += 1.0,
                _ => {}
            }
        }
        clamp_unit(Vec2::new(x, y))
    }

    fn update_left(&mut self, out: &mut Vec<MkbOutput>) {
        let left = self.stick_from_keys("left-stick-");
        if left != self.left {
            self.left = left;
            out.push(MkbOutput::LeftStick(left));
        }
    }

    fn update_right(&mut self, out: &mut Vec<MkbOutput>) {
        let keys = self.stick_from_keys("right-stick-");
        let look = self.look.value;
        let right = clamp_unit(Vec2::new(keys.x + look.x, keys.y + look.y));
        if right != self.right {
            self.right = right;
            out.push(MkbOutput::RightStick(right));
        }
    }
}

/// Clamps a stick vector to the unit circle (diagonals don't exceed full deflection).
fn clamp_unit(v: Vec2) -> Vec2 {
    let magnitude = v.x.hypot(v.y);
    if magnitude > 1.0 {
        Vec2::new(v.x / magnitude, v.y / magnitude)
    } else {
        v
    }
}

/// The controller button an action presses (sticks and triggers have none).
pub fn button_for(action: &str) -> Option<GamepadButtons> {
    Some(match action {
        "a" => GamepadButtons::A,
        "b" => GamepadButtons::B,
        "x" => GamepadButtons::X,
        "y" => GamepadButtons::Y,
        "menu" => GamepadButtons::MENU,
        "view" => GamepadButtons::VIEW,
        "nexus" => GamepadButtons::NEXUS,
        "dpad-up" => GamepadButtons::DPAD_UP,
        "dpad-down" => GamepadButtons::DPAD_DOWN,
        "dpad-left" => GamepadButtons::DPAD_LEFT,
        "dpad-right" => GamepadButtons::DPAD_RIGHT,
        "left-shoulder" => GamepadButtons::LEFT_SHOULDER,
        "right-shoulder" => GamepadButtons::RIGHT_SHOULDER,
        "left-thumb" => GamepadButtons::LEFT_THUMB,
        "right-thumb" => GamepadButtons::RIGHT_THUMB,
        _ => return None,
    })
}

/// The whole virtual controller, for hosts that send full controller states (iOS)
/// instead of individual changes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PadState {
    pub buttons: GamepadButtons,
    /// Sticks, up = +1.
    pub left: Vec2,
    pub right: Vec2,
    pub left_trigger: f32,
    pub right_trigger: f32,
}

impl PadState {
    /// Applies the controller's changes.
    pub fn apply(&mut self, out: &[MkbOutput]) {
        for output in out {
            match *output {
                MkbOutput::Button { name, pressed } => {
                    let value = if pressed { 1.0 } else { 0.0 };
                    match name {
                        "left-trigger" => self.left_trigger = value,
                        "right-trigger" => self.right_trigger = value,
                        _ => {
                            if let Some(bit) = button_for(name) {
                                if pressed {
                                    self.buttons.0 |= bit.0;
                                } else {
                                    self.buttons.0 &= !bit.0;
                                }
                            }
                        }
                    }
                }
                MkbOutput::LeftStick(v) => self.left = v,
                MkbOutput::RightStick(v) => self.right = v,
            }
        }
    }

    /// Nothing pressed or moved.
    pub fn at_rest(&self) -> bool {
        *self == Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button_from_name(action: &str) -> Option<GamepadButtons> {
        button_for(action)
    }

    fn controller() -> MkbController {
        MkbController::new(KeyMap::default(), MouseLook::new(1.0, false))
    }

    fn press(c: &mut MkbController, key: &str, pressed: bool) -> Vec<MkbOutput> {
        let mut out = Vec::new();
        c.key(key, pressed, &mut out);
        out
    }

    #[test]
    fn every_default_binding_is_a_known_action_and_every_button_reaches_the_source() {
        for (key, action) in DEFAULT_BINDINGS {
            assert!(action_id(action).is_some(), "{key} → {action}");
            if !action.contains("-stick-") && !action.ends_with("-trigger") {
                assert!(button_from_name(action).is_some(), "{action}");
            }
            assert_ne!(key, GUIDE_KEY);
        }
        for action in ACTIONS {
            assert!(action_label(action.id).is_some());
        }
    }

    #[test]
    fn mode_names_round_trip_and_native_needs_a_supporting_cloud_game() {
        for mode in MkbMode::ALL {
            assert_eq!(MkbMode::from_name(mode.as_str()), mode);
        }
        assert_eq!(MkbMode::from_name("nonsense"), MkbMode::Auto);
        assert!(MkbMode::Auto.native_for(true, true));
        assert!(!MkbMode::Auto.native_for(false, true), "Remote Play never");
        assert!(!MkbMode::Auto.native_for(true, false));
        assert!(!MkbMode::Controller.native_for(true, true));
        assert!(!MkbMode::Off.native_for(true, true));
        assert!(supports_native_mkb(&["Gamepad", "MKB"]));
        assert!(supports_native_mkb(&["mkb"]));
        assert!(!supports_native_mkb(&["Gamepad", "CustomTouchOverlay"]));
    }

    #[test]
    fn buttons_and_triggers_press_and_release() {
        let mut c = controller();
        assert_eq!(
            press(&mut c, "Space", true),
            vec![MkbOutput::Button {
                name: "a",
                pressed: true
            }]
        );
        assert_eq!(press(&mut c, "Space", true), vec![], "repeats do nothing");
        assert_eq!(
            press(&mut c, "Space", false),
            vec![MkbOutput::Button {
                name: "a",
                pressed: false
            }]
        );
        assert_eq!(
            press(&mut c, "MouseLeft", true),
            vec![MkbOutput::Button {
                name: "right-trigger",
                pressed: true
            }]
        );
        assert_eq!(
            press(&mut c, "MouseRight", true),
            vec![MkbOutput::Button {
                name: "left-trigger",
                pressed: true
            }]
        );
        assert_eq!(press(&mut c, "K", true), vec![], "unbound keys do nothing");
    }

    #[test]
    fn two_keys_on_one_button_release_only_when_both_are_up() {
        let mut c = controller();
        assert_eq!(press(&mut c, "Space", true).len(), 1);
        assert_eq!(press(&mut c, "Enter", true), vec![]);
        assert_eq!(press(&mut c, "Space", false), vec![]);
        assert_eq!(
            press(&mut c, "Enter", false),
            vec![MkbOutput::Button {
                name: "a",
                pressed: false
            }]
        );
    }

    #[test]
    fn wasd_sums_into_the_left_stick_and_opposites_cancel() {
        let mut c = controller();
        assert_eq!(
            press(&mut c, "W", true),
            vec![MkbOutput::LeftStick(Vec2::new(0.0, 1.0))]
        );
        let diagonal = press(&mut c, "D", true);
        let MkbOutput::LeftStick(v) = diagonal[0] else {
            panic!("{diagonal:?}")
        };
        assert!(
            (v.x - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3
                && (v.y - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3
        );
        press(&mut c, "S", true);
        assert_eq!(
            press(&mut c, "D", false),
            vec![MkbOutput::LeftStick(Vec2::ZERO)]
        );
    }

    #[test]
    fn mouse_movement_deflects_the_right_stick_then_settles() {
        let mut c = controller();
        let mut out = Vec::new();
        c.tick(0.0, &mut out);
        // 25 counts right and 10 up in one 60 Hz frame (1500 and 600 counts a second).
        c.mouse_motion(25.0, -10.0);
        assert!(c.tick(1.0 / 60.0, &mut out));
        let MkbOutput::RightStick(first) = *out.last().unwrap() else {
            panic!("{out:?}")
        };
        assert!(first.x > 0.0 && first.y > 0.0, "right and up: {first:?}");
        // Keep moving: approaches full deflection.
        for frame in 2..10 {
            c.mouse_motion(25.0, 0.0);
            c.tick(f64::from(frame) / 60.0, &mut out);
        }
        let MkbOutput::RightStick(steady) = *out.last().unwrap() else {
            panic!()
        };
        assert!(steady.x > 0.9, "{steady:?}");
        // Stop: returns to centre and stops asking for ticks.
        let mut t = 10.0 / 60.0;
        while c.tick(t, &mut out) {
            t += 1.0 / 60.0;
            assert!(t < 1.0, "settles within a second");
        }
        assert_eq!(*out.last().unwrap(), MkbOutput::RightStick(Vec2::ZERO));
    }

    #[test]
    fn slow_mouse_movement_gets_past_the_games_dead_zone_and_invert_flips_y() {
        let mut look = MouseLook::new(1.0, false);
        look.tick(0.0);
        let mut v = Vec2::ZERO;
        for frame in 1..20 {
            look.add_motion(0.0, 1.0);
            v = look.tick(f64::from(frame) / 60.0);
        }
        assert!(
            v.y < -0.15,
            "slow downward movement still looks down: {v:?}"
        );

        let mut inverted = MouseLook::new(1.0, true);
        inverted.tick(0.0);
        inverted.add_motion(0.0, 20.0);
        assert!(inverted.tick(1.0 / 60.0).y > 0.0);
    }

    #[test]
    fn wheel_notches_tap_their_button() {
        let mut c = controller();
        let mut out = Vec::new();
        c.wheel(1.0, 0.0, &mut out);
        assert_eq!(
            out,
            vec![MkbOutput::Button {
                name: "y",
                pressed: true
            }]
        );
        out.clear();
        assert!(c.tick(0.05, &mut out));
        assert!(out.is_empty());
        assert!(!c.tick(0.1, &mut out));
        assert_eq!(
            out,
            vec![MkbOutput::Button {
                name: "y",
                pressed: false
            }]
        );
    }

    #[test]
    fn release_all_lets_go_of_everything() {
        let mut c = controller();
        let mut out = Vec::new();
        c.key("W", true, &mut out);
        c.key("MouseLeft", true, &mut out);
        c.wheel(-1.0, 0.0, &mut out);
        c.mouse_motion(50.0, 0.0);
        c.tick(0.016, &mut out);
        out.clear();
        c.release_all(&mut out);
        assert!(out.contains(&MkbOutput::LeftStick(Vec2::ZERO)));
        assert!(out.contains(&MkbOutput::Button {
            name: "right-trigger",
            pressed: false
        }));
        assert!(out.contains(&MkbOutput::Button {
            name: "y",
            pressed: false
        }));
        assert!(out.contains(&MkbOutput::RightStick(Vec2::ZERO)));
    }

    #[test]
    fn rebinding_moves_a_key_and_saves_only_changes() {
        let mut map = KeyMap::default();
        assert!(map.to_saved().is_empty());
        assert_eq!(map.keys_for("a"), vec!["Enter", "Space"]);
        assert!(map.rebind("a", "J"));
        assert_eq!(map.keys_for("a"), vec!["J"]);
        assert_eq!(map.action("Space"), None);
        // J now does only A; binding it elsewhere moves it.
        assert!(map.rebind("b", "J"));
        assert_eq!(map.keys_for("a"), Vec::<&str>::new());
        assert_eq!(map.keys_for("b"), vec!["J"]);
        assert!(!map.rebind("b", GUIDE_KEY), "the guide key stays free");
        assert!(!map.rebind("jump", "K"));

        let saved = map.to_saved();
        assert_eq!(saved.get("J").map(String::as_str), Some("b"));
        assert_eq!(KeyMap::from_saved(&saved), map);
        assert_eq!(KeyMap::from_saved(&BTreeMap::new()), KeyMap::default());

        let mut odd = BTreeMap::new();
        odd.insert("K".to_owned(), "fly".to_owned());
        odd.insert("F1".to_owned(), "a".to_owned());
        odd.insert("L".to_owned(), "x".to_owned());
        let loaded = KeyMap::from_saved(&odd);
        assert_eq!(loaded.action("K"), None);
        assert_eq!(loaded.action("F1"), None);
        assert_eq!(loaded.action("L"), Some("x"));
    }

    #[test]
    fn keys_for_lists_keyboard_keys_before_mouse_buttons() {
        let map = KeyMap::default();
        assert_eq!(map.keys_for("y"), vec!["1", "WheelUp", "WheelDown"]);
        assert_eq!(map.keys_for("right-thumb"), vec!["V", "MouseMiddle"]);
    }

    #[test]
    fn pad_state_follows_the_controller() {
        let mut c = controller();
        let mut pad = PadState::default();
        let mut out = Vec::new();
        c.key("Space", true, &mut out);
        c.key("W", true, &mut out);
        c.key("MouseLeft", true, &mut out);
        pad.apply(&out);
        assert_eq!(pad.buttons, GamepadButtons::A);
        assert_eq!(pad.left, Vec2::new(0.0, 1.0));
        assert_eq!(pad.right_trigger, 1.0);
        out.clear();
        c.release_all(&mut out);
        pad.apply(&out);
        assert!(pad.at_rest(), "{pad:?}");
    }
}
