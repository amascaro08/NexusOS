//! NexusOS: the key names shared by the Linux and iOS apps, and their Windows
//! virtual-key codes for native keyboard input.
//!
//! Key names are egui's `Key::name()` spellings (`"W"`, `"Space"`, `"ShiftLeft"`,
//! `"Up"`, `"1"`, ...). The iOS app turns GameController key codes (HID usages) into
//! the same names with [`name_from_hid`], so key maps and defaults read the same on
//! both platforms. Mouse buttons and the wheel use the extra names in [`MOUSE_NAMES`].
//!
//! Virtual-key codes follow the browser's `KeyboardEvent.keyCode`, which is what the
//! cloud service's web client sends: modifiers use the side-less codes (Shift 0x10,
//! Control 0x11, Alt 0x12).

/// Names for mouse buttons and wheel notches in key maps.
pub const MOUSE_NAMES: [&str; 7] = [
    "MouseLeft",
    "MouseRight",
    "MouseMiddle",
    "MouseBack",
    "MouseForward",
    "WheelUp",
    "WheelDown",
];

/// Whether `name` is a mouse button or wheel name rather than a key.
pub fn is_mouse_name(name: &str) -> bool {
    MOUSE_NAMES.contains(&name)
}

/// The Windows virtual-key code for a key name; `None` for names the cloud keyboard
/// report can't carry (mouse names, media keys).
pub fn vk_from_name(name: &str) -> Option<u8> {
    let bytes = name.as_bytes();
    // Single letters and digits are their ASCII codes.
    if bytes.len() == 1 && (bytes[0].is_ascii_uppercase() || bytes[0].is_ascii_digit()) {
        return Some(bytes[0]);
    }
    // F1…F24 are 0x70…0x87.
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok())
        && (1..=24).contains(&n)
    {
        return Some(0x6F + n);
    }
    if let Some(n) = name
        .strip_prefix("Numpad")
        .and_then(|n| n.parse::<u8>().ok())
        && n <= 9
    {
        return Some(0x60 + n);
    }
    Some(match name {
        "Backspace" => 0x08,
        "Tab" => 0x09,
        "Enter" | "NumpadEnter" => 0x0D,
        "ShiftLeft" | "ShiftRight" => 0x10,
        "ControlLeft" | "ControlRight" => 0x11,
        "AltLeft" | "AltRight" => 0x12,
        "Pause" => 0x13,
        "CapsLock" => 0x14,
        "Escape" => 0x1B,
        "Space" => 0x20,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "End" => 0x23,
        "Home" => 0x24,
        "Left" => 0x25,
        "Up" => 0x26,
        "Right" => 0x27,
        "Down" => 0x28,
        "PrintScreen" => 0x2C,
        "Insert" => 0x2D,
        "Delete" => 0x2E,
        "SuperLeft" => 0x5B,
        "SuperRight" => 0x5C,
        "Menu" => 0x5D,
        "NumpadMultiply" => 0x6A,
        "NumpadAdd" => 0x6B,
        "NumpadSubtract" => 0x6D,
        "NumpadDecimal" => 0x6E,
        "NumpadDivide" => 0x6F,
        "NumLock" => 0x90,
        "ScrollLock" => 0x91,
        "Semicolon" | "Colon" => 0xBA,
        "Equals" | "Plus" => 0xBB,
        "Comma" => 0xBC,
        "Minus" => 0xBD,
        "Period" => 0xBE,
        "Slash" | "Questionmark" => 0xBF,
        "Backtick" => 0xC0,
        "OpenBracket" | "OpenCurlyBracket" => 0xDB,
        "Backslash" | "Pipe" => 0xDC,
        "CloseBracket" | "CloseCurlyBracket" => 0xDD,
        "Quote" => 0xDE,
        "IntlBackslash" => 0xE2,
        _ => return None,
    })
}

/// The key name for a USB HID keyboard usage (GameController's `GCKeyCode` values).
pub fn name_from_hid(usage: u16) -> Option<&'static str> {
    const LETTERS: [&str; 26] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R",
        "S", "T", "U", "V", "W", "X", "Y", "Z",
    ];
    const DIGITS: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
    const FKEYS: [&str; 12] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    ];
    const FKEYS_HIGH: [&str; 12] = [
        "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
    ];
    const NUMPAD: [&str; 10] = [
        "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6", "Numpad7", "Numpad8",
        "Numpad9", "Numpad0",
    ];
    let index = |base: u16| usize::from(usage - base);
    Some(match usage {
        0x04..=0x1D => LETTERS[index(0x04)],
        0x1E..=0x27 => DIGITS[index(0x1E)],
        0x28 => "Enter",
        0x29 => "Escape",
        0x2A => "Backspace",
        0x2B => "Tab",
        0x2C => "Space",
        0x2D => "Minus",
        0x2E => "Equals",
        0x2F => "OpenBracket",
        0x30 => "CloseBracket",
        0x31 | 0x32 => "Backslash",
        0x33 => "Semicolon",
        0x34 => "Quote",
        0x35 => "Backtick",
        0x36 => "Comma",
        0x37 => "Period",
        0x38 => "Slash",
        0x39 => "CapsLock",
        0x3A..=0x45 => FKEYS[index(0x3A)],
        0x46 => "PrintScreen",
        0x47 => "ScrollLock",
        0x48 => "Pause",
        0x49 => "Insert",
        0x4A => "Home",
        0x4B => "PageUp",
        0x4C => "Delete",
        0x4D => "End",
        0x4E => "PageDown",
        0x4F => "Right",
        0x50 => "Left",
        0x51 => "Down",
        0x52 => "Up",
        0x53 => "NumLock",
        0x54 => "NumpadDivide",
        0x55 => "NumpadMultiply",
        0x56 => "NumpadSubtract",
        0x57 => "NumpadAdd",
        0x58 => "NumpadEnter",
        0x59..=0x62 => NUMPAD[index(0x59)],
        0x63 => "NumpadDecimal",
        0x64 => "IntlBackslash",
        0x65 => "Menu",
        0x68..=0x73 => FKEYS_HIGH[index(0x68)],
        0xE0 => "ControlLeft",
        0xE1 => "ShiftLeft",
        0xE2 => "AltLeft",
        0xE3 => "SuperLeft",
        0xE4 => "ControlRight",
        0xE5 => "ShiftRight",
        0xE6 => "AltRight",
        0xE7 => "SuperRight",
        _ => return None,
    })
}

/// A short label for a key or mouse name, for settings screens.
pub fn display_name(name: &str) -> String {
    match name {
        "MouseLeft" => "Left click".into(),
        "MouseRight" => "Right click".into(),
        "MouseMiddle" => "Middle click".into(),
        "MouseBack" => "Mouse back".into(),
        "MouseForward" => "Mouse forward".into(),
        "WheelUp" => "Wheel up".into(),
        "WheelDown" => "Wheel down".into(),
        "ShiftLeft" => "Left Shift".into(),
        "ShiftRight" => "Right Shift".into(),
        "ControlLeft" => "Left Ctrl".into(),
        "ControlRight" => "Right Ctrl".into(),
        "AltLeft" => "Left Alt".into(),
        "AltRight" => "Right Alt".into(),
        "Escape" => "Esc".into(),
        "Up" => "Up arrow".into(),
        "Down" => "Down arrow".into(),
        "Left" => "Left arrow".into(),
        "Right" => "Right arrow".into(),
        other => other.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_and_function_keys_use_their_windows_codes() {
        assert_eq!(vk_from_name("W"), Some(0x57));
        assert_eq!(vk_from_name("0"), Some(0x30));
        assert_eq!(vk_from_name("9"), Some(0x39));
        assert_eq!(vk_from_name("F1"), Some(0x70));
        assert_eq!(vk_from_name("F12"), Some(0x7B));
        assert_eq!(vk_from_name("F24"), Some(0x87));
        assert_eq!(vk_from_name("F25"), None);
        assert_eq!(vk_from_name("Numpad7"), Some(0x67));
    }

    #[test]
    fn modifiers_use_the_sideless_browser_codes() {
        assert_eq!(vk_from_name("ShiftLeft"), Some(0x10));
        assert_eq!(vk_from_name("ShiftRight"), Some(0x10));
        assert_eq!(vk_from_name("ControlLeft"), Some(0x11));
        assert_eq!(vk_from_name("AltRight"), Some(0x12));
    }

    #[test]
    fn named_and_punctuation_keys() {
        for (name, vk) in [
            ("Space", 0x20),
            ("Enter", 0x0D),
            ("Escape", 0x1B),
            ("Tab", 0x09),
            ("Up", 0x26),
            ("Left", 0x25),
            ("Semicolon", 0xBA),
            ("Slash", 0xBF),
            ("Backtick", 0xC0),
            ("Quote", 0xDE),
        ] {
            assert_eq!(vk_from_name(name), Some(vk), "{name}");
        }
        assert_eq!(vk_from_name("MouseLeft"), None);
        assert_eq!(vk_from_name("w"), None, "names are case-sensitive");
    }

    #[test]
    fn hid_usages_map_to_the_same_names() {
        assert_eq!(name_from_hid(0x04), Some("A"));
        assert_eq!(name_from_hid(0x1A), Some("W"));
        assert_eq!(name_from_hid(0x1D), Some("Z"));
        assert_eq!(name_from_hid(0x1E), Some("1"));
        assert_eq!(name_from_hid(0x27), Some("0"));
        assert_eq!(name_from_hid(0x2C), Some("Space"));
        assert_eq!(name_from_hid(0x3A), Some("F1"));
        assert_eq!(name_from_hid(0x45), Some("F12"));
        assert_eq!(name_from_hid(0x52), Some("Up"));
        assert_eq!(name_from_hid(0x62), Some("Numpad0"));
        assert_eq!(name_from_hid(0xE1), Some("ShiftLeft"));
        assert_eq!(name_from_hid(0xE7), Some("SuperRight"));
        assert_eq!(name_from_hid(0x00), None);
        // Every named usage has a virtual key.
        for usage in 0..=0xFFu16 {
            if let Some(name) = name_from_hid(usage) {
                assert!(vk_from_name(name).is_some(), "{usage:#x} {name}");
            }
        }
    }

    #[test]
    fn mouse_names_are_recognised_and_labelled() {
        assert!(is_mouse_name("MouseLeft"));
        assert!(is_mouse_name("WheelDown"));
        assert!(!is_mouse_name("W"));
        assert_eq!(display_name("MouseRight"), "Right click");
        assert_eq!(display_name("Q"), "Q");
    }
}
