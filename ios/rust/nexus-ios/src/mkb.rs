//! NexusOS: mouse and keyboard play for the iPad (and iPhone) app.
//!
//! The same virtual controller and key map as the Linux app
//! ([`nexus_proto::input::mkb`]). The Swift host reads the keyboard and mouse with
//! GameController, passes key names in (`nexus_key_name_for_hid`), and samples the
//! controller state with `nexus_mkb_sample` alongside its real controllers. Games with
//! native mouse and keyboard skip this and use `nexus_core_keyboard`/`nexus_core_mouse`.

use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char};

use nexus_proto::input::keys::{display_name, name_from_hid, vk_from_name};
use nexus_proto::input::mkb::{
    ACTIONS, KeyMap, MkbController, MkbOutput, MouseLook, PadState, action_label,
};
use serde_json::{Value, json};

/// The virtual controller made from the keyboard and mouse.
pub struct NexusMkb {
    controller: MkbController,
    pad: PadState,
    sensitivity: f32,
    invert_y: bool,
}

/// The sampled virtual controller. Sticks follow GameController (up = +1).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NexusPadState {
    pub buttons: u16,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
    pub left_trigger: f32,
    pub right_trigger: f32,
}

impl Default for NexusMkb {
    fn default() -> Self {
        Self::new()
    }
}

impl NexusMkb {
    pub fn new() -> Self {
        Self {
            controller: MkbController::new(KeyMap::default(), MouseLook::new(1.0, false)),
            pad: PadState::default(),
            sensitivity: 1.0,
            invert_y: false,
        }
    }

    fn apply(&mut self, out: Vec<MkbOutput>) {
        self.pad.apply(&out);
    }

    /// `{"sensitivity":1.0,"invertY":false,"keyMap":{"Space":"a",…}}`; missing fields
    /// keep their value, an empty or missing key map is the default one.
    pub fn configure(&mut self, config: &Value) {
        if let Some(v) = config.get("sensitivity").and_then(Value::as_f64) {
            self.sensitivity = if v.is_finite() {
                v.clamp(0.1, 5.0) as f32
            } else {
                1.0
            };
        }
        if let Some(v) = config.get("invertY").and_then(Value::as_bool) {
            self.invert_y = v;
        }
        let map = match config.get("keyMap") {
            Some(Value::Object(saved)) => KeyMap::from_saved(
                &saved
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                    .collect(),
            ),
            None => self.controller.map().clone(),
            Some(_) => KeyMap::default(),
        };
        let mut out = Vec::new();
        self.controller.configure(
            map,
            MouseLook::new(self.sensitivity, self.invert_y),
            &mut out,
        );
        self.apply(out);
    }

    /// The settings screen's view of the key map.
    pub fn describe(&self) -> Value {
        let map = self.controller.map();
        let actions: Vec<Value> = ACTIONS
            .iter()
            .map(|action| {
                let keys: Vec<String> = map
                    .keys_for(action.id)
                    .iter()
                    .map(|k| display_name(k))
                    .collect();
                json!({ "id": action.id, "label": action.label, "keys": keys })
            })
            .collect();
        json!({
            "keyMap": map.to_saved(),
            "isDefault": map.is_default(),
            "actions": actions,
        })
    }

    /// Binds `key` to `action` (the key leaves any other action); false when refused.
    pub fn rebind(&mut self, action: &str, key: &str) -> bool {
        if action_label(action).is_none() {
            return false;
        }
        let mut map = self.controller.map().clone();
        if !map.rebind(action, key) {
            return false;
        }
        let mut out = Vec::new();
        self.controller.configure(
            map,
            MouseLook::new(self.sensitivity, self.invert_y),
            &mut out,
        );
        self.apply(out);
        true
    }

    pub fn reset_keys(&mut self) {
        let mut out = Vec::new();
        self.controller.configure(
            KeyMap::default(),
            MouseLook::new(self.sensitivity, self.invert_y),
            &mut out,
        );
        self.apply(out);
    }

    /// Returns whether the key is bound (the game uses it).
    pub fn key(&mut self, name: &str, pressed: bool) -> bool {
        if !self.controller.binds(name) {
            return false;
        }
        let mut out = Vec::new();
        self.controller.key(name, pressed, &mut out);
        self.apply(out);
        true
    }

    pub fn wheel(&mut self, notches: f32, now: f64) {
        let mut out = Vec::new();
        self.controller.wheel(notches, now, &mut out);
        self.apply(out);
    }

    /// Mouse movement, x right and y down.
    pub fn motion(&mut self, dx: f32, dy: f32) {
        self.controller.mouse_motion(dx, dy);
    }

    pub fn release_all(&mut self) {
        let mut out = Vec::new();
        self.controller.release_all(&mut out);
        self.apply(out);
    }

    /// The controller now; false when it is at rest with nothing pending.
    pub fn sample(&mut self, now: f64) -> (NexusPadState, bool) {
        let mut out = Vec::new();
        let busy = self.controller.tick(now, &mut out);
        self.apply(out);
        let p = self.pad;
        (
            NexusPadState {
                buttons: p.buttons.0,
                left_x: p.left.x,
                left_y: p.left.y,
                right_x: p.right.x,
                right_y: p.right.y,
                left_trigger: p.left_trigger,
                right_trigger: p.right_trigger,
            },
            busy || !p.at_rest(),
        )
    }
}

/// SAFETY: `ptr` must be NULL or a valid C string.
unsafe fn str_arg<'a>(ptr: *const c_char) -> &'a str {
    if ptr.is_null() {
        return "";
    }
    // SAFETY: caller contract.
    unsafe { CStr::from_ptr(ptr) }.to_str().unwrap_or("")
}

fn owned_c_string(value: String) -> *mut c_char {
    CString::new(value).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Creates the keyboard and mouse controller (default keys, look speed 1).
#[unsafe(no_mangle)]
pub extern "C" fn nexus_mkb_new() -> *mut NexusMkb {
    Box::into_raw(Box::new(NexusMkb::new()))
}

/// # Safety
/// `mkb` must come from `nexus_mkb_new` and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_mkb_free(mkb: *mut NexusMkb) {
    if !mkb.is_null() {
        // SAFETY: created by Box::into_raw in nexus_mkb_new.
        drop(unsafe { Box::from_raw(mkb) });
    }
}

/// # Safety
/// `mkb` must come from `nexus_mkb_new`; `config_json` a valid C string or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_mkb_configure(mkb: *mut NexusMkb, config_json: *const c_char) {
    // SAFETY: caller contract.
    let (Some(mkb), text) = (unsafe { mkb.as_mut() }, unsafe { str_arg(config_json) }) else {
        return;
    };
    if let Ok(config) = serde_json::from_str::<Value>(text) {
        mkb.configure(&config);
    }
}

/// The key map for the settings screen as JSON; free it with `nexus_string_free`.
///
/// # Safety
/// `mkb` must come from `nexus_mkb_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_mkb_describe(mkb: *const NexusMkb) -> *mut c_char {
    // SAFETY: caller contract.
    match unsafe { mkb.as_ref() } {
        Some(mkb) => owned_c_string(mkb.describe().to_string()),
        None => std::ptr::null_mut(),
    }
}

/// # Safety
/// `mkb` must come from `nexus_mkb_new`; the strings must be valid C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_mkb_rebind(
    mkb: *mut NexusMkb,
    action: *const c_char,
    key: *const c_char,
) -> bool {
    // SAFETY: caller contract.
    let Some(mkb) = (unsafe { mkb.as_mut() }) else {
        return false;
    };
    // SAFETY: caller contract.
    let (action, key) = unsafe { (str_arg(action), str_arg(key)) };
    mkb.rebind(action, key)
}

/// # Safety
/// `mkb` must come from `nexus_mkb_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_mkb_reset_keys(mkb: *mut NexusMkb) {
    // SAFETY: caller contract.
    if let Some(mkb) = unsafe { mkb.as_mut() } {
        mkb.reset_keys();
    }
}

/// A key or mouse button by name; returns whether the game uses it.
///
/// # Safety
/// `mkb` must come from `nexus_mkb_new`; `name` must be a valid C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_mkb_key(
    mkb: *mut NexusMkb,
    name: *const c_char,
    pressed: bool,
) -> bool {
    // SAFETY: caller contract.
    let Some(mkb) = (unsafe { mkb.as_mut() }) else {
        return false;
    };
    // SAFETY: caller contract.
    mkb.key(unsafe { str_arg(name) }, pressed)
}

/// Wheel notches (up positive) at `now` seconds.
///
/// # Safety
/// `mkb` must come from `nexus_mkb_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_mkb_wheel(mkb: *mut NexusMkb, notches: f32, now: f64) {
    // SAFETY: caller contract.
    if let Some(mkb) = unsafe { mkb.as_mut() } {
        mkb.wheel(notches, now);
    }
}

/// Mouse movement, x right and y down.
///
/// # Safety
/// `mkb` must come from `nexus_mkb_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_mkb_motion(mkb: *mut NexusMkb, dx: f32, dy: f32) {
    // SAFETY: caller contract.
    if let Some(mkb) = unsafe { mkb.as_mut() } {
        mkb.motion(dx, dy);
    }
}

/// # Safety
/// `mkb` must come from `nexus_mkb_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_mkb_release_all(mkb: *mut NexusMkb) {
    // SAFETY: caller contract.
    if let Some(mkb) = unsafe { mkb.as_mut() } {
        mkb.release_all();
    }
}

/// Samples the virtual controller at `now` seconds into `out`; returns false when it
/// is at rest with nothing pending.
///
/// # Safety
/// `mkb` must come from `nexus_mkb_new`; `out` must be valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_mkb_sample(
    mkb: *mut NexusMkb,
    now: f64,
    out: *mut NexusPadState,
) -> bool {
    // SAFETY: caller contract.
    let (Some(mkb), Some(out)) = (unsafe { mkb.as_mut() }, unsafe { out.as_mut() }) else {
        return false;
    };
    let (pad, busy) = mkb.sample(now);
    *out = pad;
    busy
}

/// The key-map name of a keyboard key by its HID usage (GCKeyCode), or NULL.
/// The string is static.
#[unsafe(no_mangle)]
pub extern "C" fn nexus_key_name_for_hid(usage: u16) -> *const c_char {
    // Static NUL-terminated copies of the names, built once.
    static NAMES: std::sync::OnceLock<BTreeMap<u16, CString>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| {
        (0..=0xFFu16)
            .filter_map(|u| Some((u, CString::new(name_from_hid(u)?).ok()?)))
            .collect()
    });
    names.get(&usage).map_or(std::ptr::null(), |n| n.as_ptr())
}

/// The Windows key code a native mouse-and-keyboard game expects for a key name, or 0.
///
/// # Safety
/// `name` must be a valid C string or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_key_vk(name: *const c_char) -> u8 {
    // SAFETY: caller contract.
    vk_from_name(unsafe { str_arg(name) }).unwrap_or(0)
}

/// A key name as people read it ("Left Shift", "Left click"); free with
/// `nexus_string_free`.
///
/// # Safety
/// `name` must be a valid C string or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_key_display_name(name: *const c_char) -> *mut c_char {
    // SAFETY: caller contract.
    owned_c_string(display_name(unsafe { str_arg(name) }))
}

/// Frees a string the core returned.
///
/// # Safety
/// `ptr` must come from this library (or be NULL) and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nexus_string_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        // SAFETY: created by CString::into_raw here.
        drop(unsafe { CString::from_raw(ptr) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_mouse_make_a_controller() {
        let mut mkb = NexusMkb::new();
        assert!(mkb.key("Space", true));
        assert!(mkb.key("W", true));
        assert!(mkb.key("MouseLeft", true));
        assert!(!mkb.key("P", true), "unbound keys stay with the app");
        let (pad, busy) = mkb.sample(0.0);
        assert!(busy);
        assert_eq!(pad.buttons, 1 << 4, "A");
        assert_eq!((pad.left_x, pad.left_y), (0.0, 1.0));
        assert_eq!(pad.right_trigger, 1.0);
        mkb.motion(30.0, 0.0);
        let (pad, _) = mkb.sample(0.016);
        assert!(pad.right_x > 0.0);
        mkb.release_all();
        let (pad, _) = mkb.sample(1.0);
        assert_eq!(
            NexusPadState {
                right_x: 0.0,
                right_y: 0.0,
                ..pad
            },
            NexusPadState::default()
        );
    }

    #[test]
    fn rebinding_and_settings_round_trip() {
        let mut mkb = NexusMkb::new();
        assert!(mkb.rebind("a", "J"));
        assert!(!mkb.rebind("a", "F1"), "the guide key can't be bound");
        assert!(!mkb.rebind("fly", "K"));
        let described = mkb.describe();
        assert_eq!(described["isDefault"], false);
        let a = described["actions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == "a")
            .unwrap();
        assert_eq!(a["keys"], json!(["J"]));

        let mut again = NexusMkb::new();
        again.configure(&json!({ "keyMap": described["keyMap"], "sensitivity": 2.0 }));
        assert!(again.key("J", true));
        assert!(!again.key("Space", true));
        again.reset_keys();
        assert!(again.describe()["isDefault"].as_bool().unwrap());
    }

    #[test]
    fn c_helpers_name_keys() {
        // HID 0x2C is the space bar, 0x04 is A.
        let space = nexus_key_name_for_hid(0x2C);
        // SAFETY: static C string.
        assert_eq!(unsafe { CStr::from_ptr(space) }.to_str().unwrap(), "Space");
        assert!(nexus_key_name_for_hid(0x00).is_null());
        let a = c"A";
        // SAFETY: valid C string.
        assert_eq!(unsafe { nexus_key_vk(a.as_ptr()) }, 0x41);
        // SAFETY: valid C string; freed below.
        let shown = unsafe { nexus_key_display_name(c"ShiftLeft".as_ptr()) };
        // SAFETY: returned above.
        assert_eq!(
            unsafe { CStr::from_ptr(shown) }.to_str().unwrap(),
            "Left Shift"
        );
        // SAFETY: returned by nexus_key_display_name.
        unsafe { nexus_string_free(shown) };
    }
}
