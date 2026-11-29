//! The gilrs backend (Windows and Linux): every controller gilrs can read through XInput
//! and evdev, with rumble through gilrs force feedback.
//!
//! gilrs normalises stick Y so up is `+1`, like GameController, so the values pass
//! through untouched; `GamepadHandler::read_frame` performs the protocol flip.
//!
//! The D-pad is read from the hat switch (`Axis::DPadX/DPadY`) whenever the controller has
//! one, and only from the `DPad*` buttons otherwise. gilrs's default `axis_dpad_to_button`
//! filter is disabled because it names the hat buttons with the generic native codes
//! (HID button usages 16..19), which collide with real buttons on some pads: the Google
//! Stadia controller reports its trigger "click" at usages 19/20, so with the filter every
//! right-trigger pull also pressed D-pad Right (radio station changes in racing games).

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Repeat, Replay, Ticks};
use gilrs::{Axis, Button, EventType, Gamepad, GamepadId, Gilrs, GilrsBuilder};
use nexus_proto::input::gamepad::{Paddles, RawGamepadState};
use nexus_proto::input::models::{GamepadButtons, Vec2};
use nexus_proto::input::packet::VibrationReport;
use tracing::{info, warn};

use super::{Backend, Error, FALLBACK_CONTROLLER_NAME, Result};
use crate::source::NativeGamepadSample;

/// A `GCControllerButtonInput.isPressed` style read: gilrs reports analog triggers
/// as buttons with a value, so `pressed` is its own threshold.
fn trigger(pad: &Gamepad<'_>, button: Button) -> (f32, bool) {
    match pad.button_data(button) {
        Some(data) => (data.value().clamp(0.0, 1.0), data.is_pressed()),
        None => (0.0, false),
    }
}

/// A trigger that arrives as an absolute axis (gilrs normalises it to -1 at rest and +1
/// fully pressed) as `(0..1 value, pressed)`.
fn axis_trigger(pad: &Gamepad<'_>, axis: Axis) -> (f32, bool) {
    // No data yet (no event since connect): treat as released, not as the 0.0 midpoint.
    let Some(data) = pad.axis_data(axis) else {
        return (0.0, false);
    };
    let value = axis_to_trigger(data.value());
    (value, value > 0.1)
}

/// `-1..1` axis value to a `0..1` trigger value.
pub fn axis_to_trigger(v: f32) -> f32 {
    ((v + 1.0) / 2.0).clamp(0.0, 1.0)
}

/// Whether the controller exposes its D-pad as a hat switch (macOS IOKit, evdev).
fn has_hat(pad: &Gamepad<'_>) -> bool {
    pad.axis_code(Axis::DPadX).is_some() || pad.axis_code(Axis::DPadY).is_some()
}

/// Hat axes to D-pad bits. gilrs normalises the hat like a stick: `x` right is `+1`,
/// `y` up is `+1` (the sign its own `axis_dpad_to_button` filter uses).
pub fn dpad_from_hat(x: f32, y: f32) -> GamepadButtons {
    let mut bits = GamepadButtons::default();
    if x > 0.5 {
        bits.insert(GamepadButtons::DPAD_RIGHT);
    } else if x < -0.5 {
        bits.insert(GamepadButtons::DPAD_LEFT);
    }
    if y > 0.5 {
        bits.insert(GamepadButtons::DPAD_UP);
    } else if y < -0.5 {
        bits.insert(GamepadButtons::DPAD_DOWN);
    }
    bits
}

/// `NativeGamepad.mm` body: one `GCExtendedGamepad` to raw state.
pub fn map_gamepad(pad: &Gamepad<'_>) -> RawGamepadState {
    const BUTTONS: [(Button, GamepadButtons); 11] = [
        (Button::South, GamepadButtons::A),
        (Button::East, GamepadButtons::B),
        (Button::West, GamepadButtons::X),
        (Button::North, GamepadButtons::Y),
        (Button::Start, GamepadButtons::MENU),
        (Button::Select, GamepadButtons::VIEW),
        (Button::Mode, GamepadButtons::NEXUS),
        (Button::LeftTrigger, GamepadButtons::LEFT_SHOULDER),
        (Button::RightTrigger, GamepadButtons::RIGHT_SHOULDER),
        (Button::LeftThumb, GamepadButtons::LEFT_THUMB),
        (Button::RightThumb, GamepadButtons::RIGHT_THUMB),
    ];
    const DPAD_BUTTONS: [(Button, GamepadButtons); 4] = [
        (Button::DPadUp, GamepadButtons::DPAD_UP),
        (Button::DPadDown, GamepadButtons::DPAD_DOWN),
        (Button::DPadLeft, GamepadButtons::DPAD_LEFT),
        (Button::DPadRight, GamepadButtons::DPAD_RIGHT),
    ];
    let mut state = RawGamepadState::default();
    // No SDL mapping for this controller (e.g. InputPlumber's "Xbox One Elite 2" pad in
    // a Gaming Mode session without Steam): gilrs falls back to evdev names. The kernel
    // reports the Xbox X button as BTN_X == BTN_NORTH and Y as BTN_Y == BTN_WEST, so the
    // fallback swaps them, and the triggers arrive as plain ABS_Z/ABS_RZ axes.
    let unmapped = pad.mapping_source() == gilrs::MappingSource::Driver;
    for (button, bit) in BUTTONS {
        if pad.is_pressed(button) {
            let bit = match (unmapped, bit) {
                (true, b) if b == GamepadButtons::X => GamepadButtons::Y,
                (true, b) if b == GamepadButtons::Y => GamepadButtons::X,
                (_, b) => b,
            };
            state.buttons.insert(bit);
        }
    }
    if has_hat(pad) {
        state.buttons.insert(dpad_from_hat(
            pad.value(Axis::DPadX),
            pad.value(Axis::DPadY),
        ));
    } else {
        for (button, bit) in DPAD_BUTTONS {
            if pad.is_pressed(button) {
                state.buttons.insert(bit);
            }
        }
    }
    state.left_thumb = Vec2::new(
        pad.value(Axis::LeftStickX).clamp(-1.0, 1.0),
        pad.value(Axis::LeftStickY).clamp(-1.0, 1.0),
    );
    state.right_thumb = Vec2::new(
        pad.value(Axis::RightStickX).clamp(-1.0, 1.0),
        pad.value(Axis::RightStickY).clamp(-1.0, 1.0),
    );
    let (mut left, mut left_pressed) = trigger(pad, Button::LeftTrigger2);
    let (mut right, mut right_pressed) = trigger(pad, Button::RightTrigger2);
    if unmapped && pad.button_data(Button::LeftTrigger2).is_none() {
        (left, left_pressed) = axis_trigger(pad, Axis::LeftZ);
    }
    if unmapped && pad.button_data(Button::RightTrigger2).is_none() {
        (right, right_pressed) = axis_trigger(pad, Axis::RightZ);
    }
    state.left_trigger = left;
    state.right_trigger = right;
    state.left_trigger_pressed = left_pressed;
    state.right_trigger_pressed = right_pressed;
    state.paddles = paddles_from_codes(
        pad.state()
            .buttons()
            .filter(|(_, data)| data.is_pressed())
            .map(|(code, _)| code.into_u32()),
    );
    state
}

/// evdev `EV_KEY` codes of the rear paddles, as InputPlumber's and hhd's Xbox Elite
/// emulation emit them (gilrs has no named paddle buttons). `(EV_KEY << 16) | code`.
const EV_KEY: u32 = 1;
pub const PADDLE_CODES: [(u32, Paddles); 4] = [
    ((EV_KEY << 16) | 0x2c6, Paddles::LEFT_1), // BTN_TRIGGER_HAPPY7 — Ally M1
    ((EV_KEY << 16) | 0x2c4, Paddles::RIGHT_1), // BTN_TRIGGER_HAPPY5 — Ally M2
    ((EV_KEY << 16) | 0x2c7, Paddles::LEFT_2), // BTN_TRIGGER_HAPPY8
    ((EV_KEY << 16) | 0x2c5, Paddles::RIGHT_2), // BTN_TRIGGER_HAPPY6
];

/// Paddle bits from the raw codes of the pressed buttons.
pub fn paddles_from_codes(codes: impl Iterator<Item = u32>) -> Paddles {
    let mut paddles = Paddles::NONE;
    for code in codes {
        if let Some((_, bit)) = PADDLE_CODES.iter().find(|(c, _)| *c == code) {
            paddles.insert(*bit);
        }
    }
    paddles
}

/// `controller.vendorName ?: @"Game controller"`.
fn controller_name(pad: &Gamepad<'_>) -> String {
    let name = pad.name().trim();
    if name.is_empty() {
        FALLBACK_CONTROLLER_NAME.to_string()
    } else {
        name.to_string()
    }
}

/// NexusOS: which controller to start with before any input arrives (lower is better).
/// Steam's virtual pads only carry input for games Steam launched itself.
/// Rank of Steam's virtual gamepad (and anything worse is never preferred).
pub const STEAM_VIRTUAL_RANK: u8 = 4;

pub fn controller_rank(name: &str) -> u8 {
    let n = name.to_ascii_lowercase();
    if n.contains("steam virtual") || n.contains("steam deck") && n.contains("virtual") {
        STEAM_VIRTUAL_RANK
    } else if n.contains("elite") {
        // InputPlumber's / Handheld Daemon's emulation of the handheld's own controller
        // (with the paddles): the one to start with.
        0
    } else if n.contains("x-box") || n.contains("xbox") || n.contains("ally") {
        1
    } else if n.contains("keyboard") || n.contains("mouse") {
        3
    } else {
        2
    }
}

/// NexusOS: every gamepad gilrs can see, for `nexusos --diagnose`: `(name, force feedback)`.
pub fn list_gamepads() -> std::result::Result<Vec<(String, bool)>, String> {
    let mut gilrs = GilrsBuilder::new()
        .with_default_filters(false)
        .build()
        .map_err(|e| e.to_string())?;
    let until = std::time::Instant::now() + std::time::Duration::from_millis(500);
    while std::time::Instant::now() < until {
        while gilrs.next_event().is_some() {}
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Ok(gilrs
        .gamepads()
        .map(|(_, pad)| (pad.name().to_owned(), pad.is_ff_supported()))
        .collect())
}

/// The gilrs context plus the controller currently mapped to the stream.
///
/// `GCController.controllers` picked the first extended gamepad on every poll; this
/// port sticks to the first controller it saw until it disconnects, then takes the
/// next connected one, so a second controller joining does not steal the stream.
pub struct GilrsBackend {
    gilrs: Option<Gilrs>,
    active: Option<GamepadId>,
    rumble: Option<Effect>,
}

impl Default for GilrsBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl GilrsBackend {
    /// Initialises gilrs once. When the platform has no backend the dummy context
    /// gilrs hands back is used (never connected); any other failure is logged and the
    /// sampler reports "no controller" forever.
    pub fn new() -> Self {
        // No default filters: the hat->button filter is what collides with real
        // buttons (module doc); the deadzone is applied by `GamepadHandler` anyway.
        let gilrs = match GilrsBuilder::new().with_default_filters(false).build() {
            Ok(gilrs) => Some(gilrs),
            Err(gilrs::Error::NotImplemented(dummy)) => {
                info!(target: "Controller", "gilrs has no backend on this platform; keyboard only");
                Some(dummy)
            }
            Err(error) => {
                warn!(target: "Controller", "gilrs init failed: {error}; keyboard only");
                None
            }
        };
        Self {
            gilrs,
            active: None,
            rumble: None,
        }
    }

    /// Drains the gilrs event queue so cached state and connection flags are fresh.
    fn pump_events(&mut self) {
        let Some(gilrs) = self.gilrs.as_mut() else {
            return;
        };
        while let Some(event) = gilrs.next_event() {
            // NexusOS: follow the controller the player actually uses. Handhelds expose
            // several gamepads at once (InputPlumber's virtual pad, a hidden source pad,
            // Steam's "Steam Virtual Gamepad"); the first one listed is often silent.
            let used = match event.event {
                EventType::ButtonPressed(..) => true,
                EventType::ButtonChanged(_, value, _) => value > 0.5,
                EventType::AxisChanged(_, value, _) => value.abs() > 0.6,
                _ => false,
            };
            // Never hand control to a worse-ranked pad (Steam's virtual gamepad, which
            // echoes the real controller with Steam's remapping) while a better one is
            // connected; and prefer a better pad as soon as it appears.
            let rank_of = |id: GamepadId| {
                gilrs
                    .connected_gamepad(id)
                    .map_or(u8::MAX, |p| controller_rank(p.name()))
            };
            let best_connected = gilrs
                .gamepads()
                .map(|(_, p)| controller_rank(p.name()))
                .min()
                .unwrap_or(u8::MAX);
            let candidate_rank = rank_of(event.id);
            let better_arrived = matches!(event.event, EventType::Connected)
                && self.active.is_some_and(|a| candidate_rank < rank_of(a));
            // Any real Xbox-type pad the player uses may take over (e.g. a controller
            // plugged in next to the handheld); worse pads only when nothing better is
            // connected.
            let used = (used && (candidate_rank <= best_connected || candidate_rank <= 1))
                || better_arrived;
            if used && self.active != Some(event.id) {
                info!(
                    target: "Controller",
                    "switching to the controller in use: {}",
                    gilrs.gamepad(event.id).name()
                );
                self.active = Some(event.id);
                self.rumble = None;
            }
            match event.event {
                EventType::Connected => {
                    info!(target: "Controller", "gilrs: {} connected", gilrs.gamepad(event.id).name());
                }
                EventType::Disconnected => {
                    info!(target: "Controller", "gilrs: gamepad {:?} disconnected", event.id);
                    if self.active == Some(event.id) {
                        self.active = None;
                        self.rumble = None;
                    }
                }
                _ => {}
            }
        }
    }

    /// `sampleNativeGamepad()`: the current state of the mapped controller.
    pub fn sample(&mut self) -> NativeGamepadSample {
        self.pump_events();
        let Some(gilrs) = self.gilrs.as_ref() else {
            return NativeGamepadSample::default();
        };
        let active = self
            .active
            .and_then(|id| gilrs.connected_gamepad(id).map(|_| id))
            .or_else(|| {
                gilrs
                    .gamepads()
                    .min_by_key(|(_, pad)| controller_rank(pad.name()))
                    .map(|(id, _)| id)
            });
        if active != self.active {
            self.rumble = None;
            self.active = active;
        }
        let Some(pad) = active.and_then(|id| gilrs.connected_gamepad(id)) else {
            return NativeGamepadSample::default();
        };
        NativeGamepadSample {
            connected: true,
            name: controller_name(&pad),
            state: map_gamepad(&pad),
        }
    }

    /// Plays a server vibration report on the mapped controller.
    ///
    /// Returns `Ok(false)` when there is no gilrs context, no controller, or the
    /// controller has no force feedback (the Qt app never rumbled at all), `Ok(true)`
    /// when an effect was started and `Err` when gilrs refused one it should play.
    /// `intensity` is the user's `vibration_intensity` scale (`0.0..=1.0`); the trigger
    /// motors have no gilrs equivalent and are folded into the body motors.
    pub fn set_vibration(&mut self, report: &VibrationReport, intensity: f32) -> Result<bool> {
        let Some(gilrs) = self.gilrs.as_mut() else {
            return Ok(false);
        };
        let Some(id) = self.active else {
            return Ok(false);
        };
        let Some(pad) = gilrs.connected_gamepad(id) else {
            return Ok(false);
        };
        if !pad.is_ff_supported() {
            return Ok(false);
        }
        // Stop whatever is still playing: a new report replaces the previous one.
        self.rumble = None;

        let scale = intensity.clamp(0.0, 1.0);
        let strong = report
            .left_motor_percent
            .max(report.left_trigger_motor_percent);
        let weak = report
            .right_motor_percent
            .max(report.right_trigger_motor_percent);
        let magnitude =
            |percent: f32| (percent.clamp(0.0, 1.0) * scale * f32::from(u16::MAX)) as u16;
        if (magnitude(strong) == 0 && magnitude(weak) == 0) || report.duration_ms == 0 {
            return Ok(true);
        }

        let scheduling = Replay {
            after: Ticks::from_ms(u32::from(report.delay_ms)),
            play_for: Ticks::from_ms(u32::from(report.duration_ms)),
            with_delay: Ticks::from_ms(u32::from(report.delay_ms)),
        };
        let cycles = u32::from(report.repeat_count) + 1;
        let total_ms = cycles * (u32::from(report.duration_ms) + u32::from(report.delay_ms));
        let effect = EffectBuilder::new()
            .add_effect(BaseEffect {
                kind: BaseEffectType::Strong {
                    magnitude: magnitude(strong),
                },
                scheduling,
                ..BaseEffect::default()
            })
            .add_effect(BaseEffect {
                kind: BaseEffectType::Weak {
                    magnitude: magnitude(weak),
                },
                scheduling,
                ..BaseEffect::default()
            })
            .gamepads(&[id])
            .repeat(Repeat::For(Ticks::from_ms(total_ms)))
            .finish(gilrs)
            .map_err(|error| Error::ForceFeedback(error.to_string()))?;
        effect
            .play()
            .map_err(|error| Error::ForceFeedback(error.to_string()))?;
        self.rumble = Some(effect);
        Ok(true)
    }

    /// Stops any running rumble.
    pub fn stop_vibration(&mut self) {
        self.rumble = None;
    }
}

impl Backend for GilrsBackend {
    fn name(&self) -> &'static str {
        "gilrs"
    }

    fn sample(&mut self) -> NativeGamepadSample {
        GilrsBackend::sample(self)
    }

    fn set_vibration(&mut self, report: &VibrationReport, intensity: f32) -> Result<bool> {
        GilrsBackend::set_vibration(self, report, intensity)
    }

    fn stop_vibration(&mut self) {
        GilrsBackend::stop_vibration(self);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn trigger_axis_rest_is_zero_and_full_is_one() {
        assert_eq!(super::axis_to_trigger(-1.0), 0.0);
        assert_eq!(super::axis_to_trigger(1.0), 1.0);
        assert_eq!(super::axis_to_trigger(0.0), 0.5);
    }

    use super::*;

    #[test]
    fn steam_virtual_pads_rank_last() {
        assert!(
            controller_rank("Steam Virtual Gamepad")
                > controller_rank("Microsoft X-Box One Elite 2 pad")
        );
        assert_eq!(controller_rank("Microsoft X-Box One Elite 2 pad"), 0);
        assert_eq!(controller_rank("Microsoft X-Box 360 pad"), 1);
        assert_eq!(controller_rank("Some Pad"), 2);
        assert_eq!(controller_rank("Steam Virtual Gamepad"), STEAM_VIRTUAL_RANK);
    }

    #[test]
    fn ally_paddle_codes() {
        let p = paddles_from_codes([0x1_02c6, 0x1_0130].into_iter());
        assert!(p.contains(Paddles::LEFT_1));
        assert!(!p.contains(Paddles::RIGHT_1));
        let p = paddles_from_codes([0x1_02c4].into_iter());
        assert_eq!(p, Paddles::RIGHT_1);
        assert!(paddles_from_codes(std::iter::empty()).is_empty());
    }

    #[test]
    fn hat_axes_map_to_dpad_bits() {
        assert_eq!(dpad_from_hat(0.0, 0.0), GamepadButtons::default());
        assert_eq!(dpad_from_hat(1.0, 0.0), GamepadButtons::DPAD_RIGHT);
        assert_eq!(dpad_from_hat(-1.0, 0.0), GamepadButtons::DPAD_LEFT);
        assert_eq!(dpad_from_hat(0.0, 1.0), GamepadButtons::DPAD_UP);
        assert_eq!(dpad_from_hat(0.0, -1.0), GamepadButtons::DPAD_DOWN);
        assert_eq!(
            dpad_from_hat(1.0, -1.0),
            GamepadButtons::DPAD_RIGHT | GamepadButtons::DPAD_DOWN
        );
        // Centre jitter never registers.
        assert_eq!(dpad_from_hat(0.3, -0.4), GamepadButtons::default());
    }

    #[test]
    fn the_backend_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<GilrsBackend>();
    }

    #[test]
    fn samples_without_hardware_report_disconnected() {
        // Headless CI has no controller; gilrs may or may not initialise, but the
        // sampler must never claim a connection it does not have.
        let mut backend = GilrsBackend::new();
        let sample = backend.sample();
        if backend.gilrs.is_none() || sample.name.is_empty() {
            assert_eq!(sample, NativeGamepadSample::default());
        }
        assert_eq!(backend.sample().connected, sample.connected);
    }

    #[test]
    fn vibration_without_controller_is_unsupported() {
        let mut backend = GilrsBackend::new();
        backend.active = None;
        let report = VibrationReport {
            left_motor_percent: 1.0,
            duration_ms: 100,
            ..VibrationReport::default()
        };
        assert!(matches!(backend.set_vibration(&report, 1.0), Ok(false)));
        backend.stop_vibration();
    }
}
