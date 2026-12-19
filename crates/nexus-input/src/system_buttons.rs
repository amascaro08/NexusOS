//! NexusOS: handheld system buttons — the guide, quick access and rear paddles.
//!
//! The original ROG Ally has **no Xbox button**. Its system buttons reach applications
//! through InputPlumber (or Handheld Daemon in Xbox Elite mode) as:
//!
//! | Ally control | What NexusOS receives | Default NexusOS action |
//! | --- | --- | --- |
//! | Command Center (short press) | Guide (`BTN_MODE`) | open the NexusOS guide |
//! | Armoury Crate (short press) | Guide **+ A** chord (InputPlumber's QuickAccess) | open quick settings |
//! | M1 rear paddle | Elite paddle `BTN_TRIGGER_HAPPY7` | configurable (default: guide) |
//! | M2 rear paddle | Elite paddle `BTN_TRIGGER_HAPPY5` | configurable (default: none) |
//! | View + Menu | both buttons | open the NexusOS guide |
//!
//! Because Armoury Crate arrives as "Guide, then A", a guide tap is only acted on when
//! the Guide button is *released*: if A was pressed during the hold it was the quick
//! access chord, and that A is swallowed so it never activates a menu item or reaches
//! the console. Paddles have no equivalent in the Xbox streaming protocol, so they are
//! only ever remapped locally.

use nexus_proto::input::gamepad::Paddles;
use nexus_proto::input::models::GamepadButtons;

/// What a rear paddle does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaddleAction {
    #[default]
    None,
    /// Open the NexusOS guide.
    Guide,
    /// Open the guide's quick settings.
    QuickSettings,
    /// Show or hide the streaming diagnostics overlay.
    ToggleDiagnostics,
    MarkStutter,
    /// Save a screenshot of the stream (like the guide's Take screenshot).
    Screenshot,
    /// Act as a standard controller button (forwarded to the game).
    Button(GamepadButtons),
}

/// The selectable paddle actions as `(id, label)`.
pub const PADDLE_CHOICES: [(&str, &str); 20] = [
    ("none", "Nothing"),
    ("guide", "Open NexusOS guide"),
    ("quick", "Open quick settings"),
    ("diagnostics", "Toggle streaming diagnostics"),
    ("stutter", "Mark a stutter"),
    ("screenshot", "Take screenshot"),
    ("a", "A button"),
    ("b", "B button"),
    ("x", "X button"),
    ("y", "Y button"),
    ("lb", "Left bumper"),
    ("rb", "Right bumper"),
    ("ls", "Left stick click"),
    ("rs", "Right stick click"),
    ("view", "View button"),
    ("menu", "Menu button"),
    ("up", "D-pad up"),
    ("down", "D-pad down"),
    ("left", "D-pad left"),
    ("right", "D-pad right"),
];

impl PaddleAction {
    pub fn from_id(id: &str) -> Self {
        let b = |bits| PaddleAction::Button(bits);
        match id {
            "guide" => PaddleAction::Guide,
            "quick" => PaddleAction::QuickSettings,
            "diagnostics" => PaddleAction::ToggleDiagnostics,
            "stutter" => PaddleAction::MarkStutter,
            "screenshot" => PaddleAction::Screenshot,
            "a" => b(GamepadButtons::A),
            "b" => b(GamepadButtons::B),
            "x" => b(GamepadButtons::X),
            "y" => b(GamepadButtons::Y),
            "lb" => b(GamepadButtons::LEFT_SHOULDER),
            "rb" => b(GamepadButtons::RIGHT_SHOULDER),
            "ls" => b(GamepadButtons::LEFT_THUMB),
            "rs" => b(GamepadButtons::RIGHT_THUMB),
            "view" => b(GamepadButtons::VIEW),
            "menu" => b(GamepadButtons::MENU),
            "up" => b(GamepadButtons::DPAD_UP),
            "down" => b(GamepadButtons::DPAD_DOWN),
            "left" => b(GamepadButtons::DPAD_LEFT),
            "right" => b(GamepadButtons::DPAD_RIGHT),
            _ => PaddleAction::None,
        }
    }

    pub fn label_for(id: &str) -> &'static str {
        PADDLE_CHOICES
            .iter()
            .find(|(i, _)| *i == id)
            .map_or("Nothing", |(_, l)| l)
    }
}

/// How the system buttons behave.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SystemButtonConfig {
    /// Guide (Command Center) and the Guide+A chord (Armoury Crate) are handled by
    /// NexusOS instead of reaching the console.
    pub intercept_guide: bool,
    /// View + Menu opens the guide (works in Steam Gaming Mode, where Steam may take
    /// the Guide button).
    pub view_menu_chord: bool,
    pub left_paddle: PaddleAction,
    pub right_paddle: PaddleAction,
    pub left_paddle_2: PaddleAction,
    pub right_paddle_2: PaddleAction,
    /// Gyro aiming (kept with the button config because it travels the same way from
    /// Settings to the input thread).
    pub gyro: crate::gyro::GyroConfig,
}

impl Default for SystemButtonConfig {
    fn default() -> Self {
        Self {
            intercept_guide: true,
            view_menu_chord: true,
            left_paddle: PaddleAction::Guide,
            right_paddle: PaddleAction::None,
            left_paddle_2: PaddleAction::None,
            right_paddle_2: PaddleAction::None,
            gyro: crate::gyro::GyroConfig {
                mode: crate::gyro::GyroMode::Off,
                sensitivity: 1.0,
                invert_x: false,
                invert_y: false,
            },
        }
    }
}

impl SystemButtonConfig {
    /// Nothing intercepted or remapped: every button reaches the game unchanged.
    pub const fn passthrough() -> Self {
        Self {
            intercept_guide: false,
            view_menu_chord: false,
            left_paddle: PaddleAction::None,
            right_paddle: PaddleAction::None,
            left_paddle_2: PaddleAction::None,
            right_paddle_2: PaddleAction::None,
            gyro: crate::gyro::GyroConfig {
                mode: crate::gyro::GyroMode::Off,
                sensitivity: 1.0,
                invert_x: false,
                invert_y: false,
            },
        }
    }
}

/// A system-level request produced from the controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemEvent {
    Guide,
    QuickAccess,
    ToggleDiagnostics,
    MarkStutter,
    Screenshot,
}

/// Turns raw buttons into system events plus the buttons that may be forwarded.
#[derive(Debug, Clone, Default)]
pub struct SystemButtons {
    config: SystemButtonConfig,
    prev_buttons: GamepadButtons,
    prev_paddles: Paddles,
    guide_down: bool,
    guide_chorded: bool,
    suppress_a: bool,
    chord_down: bool,
}

impl SystemButtons {
    pub fn new(config: SystemButtonConfig) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }

    pub fn config(&self) -> SystemButtonConfig {
        self.config
    }

    pub fn set_config(&mut self, config: SystemButtonConfig) {
        if self.config != config {
            *self = Self::new(config);
        }
    }

    /// Forgets held state (after focus changes); the next sample starts fresh.
    pub fn reset(&mut self) {
        *self = Self::new(self.config);
    }

    /// Feeds one sample. Returns the events it triggers and the buttons to forward.
    pub fn process(
        &mut self,
        buttons: GamepadButtons,
        paddles: Paddles,
    ) -> (Vec<SystemEvent>, GamepadButtons) {
        let mut events = Vec::new();
        let mut forwarded = buttons;
        let without = |b: GamepadButtons, bit: GamepadButtons| GamepadButtons(b.0 & !bit.0);

        // Rear paddles.
        for (bit, action) in [
            (Paddles::LEFT_1, self.config.left_paddle),
            (Paddles::RIGHT_1, self.config.right_paddle),
            (Paddles::LEFT_2, self.config.left_paddle_2),
            (Paddles::RIGHT_2, self.config.right_paddle_2),
        ] {
            let held = paddles.contains(bit);
            let pressed = held && !self.prev_paddles.contains(bit);
            match action {
                PaddleAction::None => {}
                PaddleAction::Button(b) if held => forwarded = GamepadButtons(forwarded.0 | b.0),
                PaddleAction::Button(_) => {}
                PaddleAction::Guide if pressed => events.push(SystemEvent::Guide),
                PaddleAction::QuickSettings if pressed => events.push(SystemEvent::QuickAccess),
                PaddleAction::MarkStutter if pressed => events.push(SystemEvent::MarkStutter),
                PaddleAction::Screenshot if pressed => events.push(SystemEvent::Screenshot),
                PaddleAction::ToggleDiagnostics if pressed => {
                    events.push(SystemEvent::ToggleDiagnostics)
                }
                _ => {}
            }
        }
        self.prev_paddles = paddles;

        // Guide (Command Center) and Guide+A (Armoury Crate).
        if self.config.intercept_guide {
            let guide = buttons.contains(GamepadButtons::NEXUS);
            if guide {
                forwarded = without(forwarded, GamepadButtons::NEXUS);
                if !self.guide_down {
                    self.guide_down = true;
                    self.guide_chorded = false;
                }
                if buttons.contains(GamepadButtons::A) {
                    self.guide_chorded = true;
                    self.suppress_a = true;
                }
            } else if self.guide_down {
                self.guide_down = false;
                events.push(if self.guide_chorded {
                    SystemEvent::QuickAccess
                } else {
                    SystemEvent::Guide
                });
            }
        }
        if self.suppress_a {
            if buttons.contains(GamepadButtons::A) {
                forwarded = without(forwarded, GamepadButtons::A);
            } else if !self.guide_down {
                self.suppress_a = false;
            }
        }

        // View + Menu.
        let chord = GamepadButtons(GamepadButtons::VIEW.0 | GamepadButtons::MENU.0);
        if self.config.view_menu_chord && buttons.contains(chord) {
            forwarded = without(forwarded, chord);
            if !self.chord_down {
                self.chord_down = true;
                events.push(SystemEvent::Guide);
            }
        } else if self.chord_down {
            // Keep swallowing whichever half is still held.
            forwarded = without(forwarded, chord);
            if !buttons.contains(GamepadButtons::VIEW) && !buttons.contains(GamepadButtons::MENU) {
                self.chord_down = false;
            }
        }
        self.prev_buttons = buttons;
        (events, forwarded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(bits: &[GamepadButtons]) -> GamepadButtons {
        GamepadButtons(bits.iter().fold(0, |acc, x| acc | x.0))
    }
    const N: GamepadButtons = GamepadButtons::NEXUS;
    const A: GamepadButtons = GamepadButtons::A;

    #[test]
    fn command_center_tap_opens_guide_on_release() {
        let mut s = SystemButtons::new(SystemButtonConfig::default());
        let (e, f) = s.process(N, Paddles::NONE);
        assert!(
            e.is_empty(),
            "not on press: it may become the Armoury Crate chord"
        );
        assert_eq!(f, GamepadButtons::NONE, "Guide never reaches the console");
        let (e, _) = s.process(GamepadButtons::NONE, Paddles::NONE);
        assert_eq!(e, vec![SystemEvent::Guide]);
    }

    #[test]
    fn armoury_crate_chord_is_quick_access_and_swallows_a() {
        // InputPlumber: Guide down, A down, A up, Guide up.
        let mut s = SystemButtons::new(SystemButtonConfig::default());
        let seq = [N, b(&[N, A]), N, GamepadButtons::NONE];
        let mut all = Vec::new();
        for step in seq {
            let (e, f) = s.process(step, Paddles::NONE);
            assert!(!f.contains(A), "A of the chord must not leak");
            all.extend(e);
        }
        assert_eq!(all, vec![SystemEvent::QuickAccess]);
        // A afterwards works normally.
        let (_, f) = s.process(A, Paddles::NONE);
        assert!(f.contains(A));
    }

    #[test]
    fn changing_guide_policy_cannot_leave_a_permanently_suppressed() {
        let mut s = SystemButtons::new(SystemButtonConfig::default());
        s.process(N, Paddles::NONE);
        s.process(b(&[N, A]), Paddles::NONE);
        s.set_config(SystemButtonConfig::passthrough());
        s.process(GamepadButtons::NONE, Paddles::NONE);
        let (_, forwarded) = s.process(A, Paddles::NONE);
        assert!(
            forwarded.contains(A),
            "a previous Guide+A chord must not survive a policy change"
        );
    }

    #[test]
    fn unchanged_configuration_preserves_chord_suppression_until_release() {
        let config = SystemButtonConfig::default();
        let mut s = SystemButtons::new(config);
        s.process(b(&[N, A]), Paddles::NONE);
        s.set_config(config);
        let (_, forwarded) = s.process(A, Paddles::NONE);
        assert!(
            !forwarded.contains(A),
            "applying identical settings must not leak a held chord A"
        );
        s.process(GamepadButtons::NONE, Paddles::NONE);
        assert!(s.process(A, Paddles::NONE).1.contains(A));
    }

    #[test]
    fn guide_forwarded_when_not_intercepted() {
        let cfg = SystemButtonConfig {
            intercept_guide: false,
            ..SystemButtonConfig::default()
        };
        let mut s = SystemButtons::new(cfg);
        let (e, f) = s.process(N, Paddles::NONE);
        assert!(e.is_empty());
        assert_eq!(f, N);
        let (e, _) = s.process(GamepadButtons::NONE, Paddles::NONE);
        assert!(e.is_empty());
    }

    #[test]
    fn view_menu_chord() {
        let mut s = SystemButtons::new(SystemButtonConfig::default());
        let view = GamepadButtons::VIEW;
        let both = b(&[GamepadButtons::VIEW, GamepadButtons::MENU]);
        let (e, f) = s.process(view, Paddles::NONE);
        assert!(e.is_empty());
        assert_eq!(f, view);
        let (e, f) = s.process(both, Paddles::NONE);
        assert_eq!(e, vec![SystemEvent::Guide]);
        assert_eq!(f, GamepadButtons::NONE);
        // Releasing Menu first: View stays swallowed until released too.
        let (e, f) = s.process(view, Paddles::NONE);
        assert!(e.is_empty());
        assert_eq!(f, GamepadButtons::NONE);
        let (_, f) = s.process(GamepadButtons::NONE, Paddles::NONE);
        assert_eq!(f, GamepadButtons::NONE);
        let (_, f) = s.process(view, Paddles::NONE);
        assert_eq!(f, view, "a fresh View press is forwarded");
    }

    #[test]
    fn paddles_default_and_remap() {
        let mut s = SystemButtons::new(SystemButtonConfig::default());
        let (e, f) = s.process(GamepadButtons::NONE, Paddles::LEFT_1);
        assert_eq!(e, vec![SystemEvent::Guide], "M1 opens the guide by default");
        assert_eq!(f, GamepadButtons::NONE);
        let (e, _) = s.process(GamepadButtons::NONE, Paddles::LEFT_1);
        assert!(e.is_empty(), "edge only");

        let cfg = SystemButtonConfig {
            right_paddle: PaddleAction::from_id("a"),
            left_paddle: PaddleAction::from_id("diagnostics"),
            ..SystemButtonConfig::default()
        };
        let mut s = SystemButtons::new(cfg);
        let (e, f) = s.process(GamepadButtons::NONE, Paddles::RIGHT_1);
        assert!(e.is_empty());
        assert!(f.contains(A), "M2 mirrors A while held");
        let (e, _) = s.process(
            GamepadButtons::NONE,
            Paddles(Paddles::LEFT_1.0 | Paddles::RIGHT_1.0),
        );
        assert_eq!(e, vec![SystemEvent::ToggleDiagnostics]);
    }

    #[test]
    fn ids_round_trip() {
        assert_eq!(PaddleAction::from_id("none"), PaddleAction::None);
        assert_eq!(PaddleAction::from_id("bogus"), PaddleAction::None);
        assert_eq!(
            PaddleAction::from_id("right"),
            PaddleAction::Button(GamepadButtons::DPAD_RIGHT)
        );
        assert_eq!(PaddleAction::label_for("rb"), "Right bumper");
        assert_eq!(PaddleAction::label_for("right"), "D-pad right");
    }

    #[test]
    fn stutter_paddle_is_local_and_edge_triggered() {
        let mut buttons = SystemButtons::new(SystemButtonConfig {
            right_paddle: PaddleAction::from_id("stutter"),
            ..Default::default()
        });
        let (events, forwarded) = buttons.process(GamepadButtons::NONE, Paddles::RIGHT_1);
        assert_eq!(events, vec![SystemEvent::MarkStutter]);
        assert_eq!(
            PaddleAction::from_id("screenshot"),
            PaddleAction::Screenshot
        );
        assert_eq!(PaddleAction::label_for("screenshot"), "Take screenshot");
        assert_eq!(forwarded, GamepadButtons::NONE);
        assert!(
            buttons
                .process(GamepadButtons::NONE, Paddles::RIGHT_1)
                .0
                .is_empty()
        );
    }
}
