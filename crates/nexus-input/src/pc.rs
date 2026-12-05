// NexusOS — GPL-3.0-only.
//! Protocol conversion for NexusOS's native PC bridge, after shared controller
//! settings, focus and shortcut filtering. These are bridge semantic bits, not
//! Xbox wire bits or native Moonlight constants.
use nexus_proto::input::models::{GamepadButtons as B, GamepadInputFrame};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub buttons: u32,
    pub triggers: [u8; 2],
    /// Left X/Y, right X/Y; the native PC protocol expects positive Y upwards.
    pub sticks: [i16; 4],
}
fn axis(value: f32) -> i16 {
    if !value.is_finite() {
        return 0;
    }
    let value = value.clamp(-1.0, 1.0);
    (value * if value < 0.0 { 32768.0 } else { 32767.0 }).round() as i16
}
fn trigger(value: f32) -> u8 {
    if value.is_finite() {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        0
    }
}
pub fn convert(frame: GamepadInputFrame) -> State {
    let mapping = [
        B::A,
        B::B,
        B::X,
        B::Y,
        B::DPAD_UP,
        B::DPAD_DOWN,
        B::DPAD_LEFT,
        B::DPAD_RIGHT,
        B::LEFT_SHOULDER,
        B::RIGHT_SHOULDER,
        B::MENU,
        B::VIEW,
        B::LEFT_THUMB,
        B::RIGHT_THUMB,
        B::NEXUS,
    ];
    let buttons = mapping
        .into_iter()
        .enumerate()
        .fold(0, |mask, (bit, button)| {
            mask | if frame.buttons.contains(button) {
                1 << bit
            } else {
                0
            }
        });
    State {
        buttons,
        triggers: [trigger(frame.triggers.x), trigger(frame.triggers.y)],
        sticks: [
            axis(frame.left_thumb.x),
            axis(-frame.left_thumb.y),
            axis(frame.right_thumb.x),
            axis(-frame.right_thumb.y),
        ],
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use nexus_proto::input::models::Vec2;
    #[test]
    fn every_semantic_button_maps_independently_and_neutral_is_zero() {
        assert_eq!(convert(GamepadInputFrame::default()), State::default());
        let mapping = [
            B::A,
            B::B,
            B::X,
            B::Y,
            B::DPAD_UP,
            B::DPAD_DOWN,
            B::DPAD_LEFT,
            B::DPAD_RIGHT,
            B::LEFT_SHOULDER,
            B::RIGHT_SHOULDER,
            B::MENU,
            B::VIEW,
            B::LEFT_THUMB,
            B::RIGHT_THUMB,
            B::NEXUS,
        ];
        for (bit, button) in mapping.into_iter().enumerate() {
            assert_eq!(
                convert(GamepadInputFrame {
                    buttons: button,
                    ..Default::default()
                })
                .buttons,
                1 << bit
            );
        }
    }
    #[test]
    fn y_is_flipped_once_and_signed_extremes_triggers_and_nonfinite_values_are_safe() {
        let frame = GamepadInputFrame {
            left_thumb: Vec2::new(-1.0, -1.0),
            right_thumb: Vec2::new(1.0, 1.0),
            triggers: Vec2::new(0.0, 1.0),
            ..Default::default()
        };
        assert_eq!(
            convert(frame).sticks,
            [i16::MIN, i16::MAX, i16::MAX, i16::MIN]
        );
        assert_eq!(convert(frame).triggers, [0, 255]);
        let invalid = GamepadInputFrame {
            left_thumb: Vec2::new(f32::NAN, f32::INFINITY),
            right_thumb: Vec2::new(-2.0, 2.0),
            triggers: Vec2::new(f32::NAN, 2.0),
            ..Default::default()
        };
        assert_eq!(convert(invalid).sticks, [0, 0, i16::MIN, i16::MIN]);
        assert_eq!(convert(invalid).triggers, [0, 255]);
    }
}
