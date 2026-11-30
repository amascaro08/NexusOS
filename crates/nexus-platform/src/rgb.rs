//! Controller RGB lighting (ROG Ally joystick rings).
//!
//! Backends, in order of preference:
//!
//! 1. **Kernel LED class** — `/sys/class/leds/*:rgb:joystick_rings` (the `hid-asus-ally`
//!    driver) or `multicolor:chassis`, when `multi_intensity` is writable by the user.
//!    Bazzite does not grant this by default; `integrations/rog-ally/` documents an
//!    optional udev rule.
//! 2. **Handheld Daemon** — its local settings API (`rgb.handheld.mode.*`), on Bazzite
//!    releases that run hhd.
//! 3. **None** — InputPlumber (pinned research commit) has no D-Bus LED control; RGB is
//!    reported unavailable and nothing is touched.
//!
//! The controller remembers the lighting it found and restores it when NexusOS stops
//! driving the LEDs or exits. Writes are rate-limited per backend and skipped when the
//! colour barely changed.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::json;

use crate::SysRoot;
use crate::color::{Rgb, Smoother, distance_sq};
use crate::hhd::{HhdClient, lookup};

const LOG: &str = "Rgb";
const LED_NAMES: [&str; 2] = [":rgb:joystick_rings", "multicolor:chassis"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RgbBackendKind {
    AllyHid,
    Sysfs,
    HandheldDaemon,
    None,
}

impl RgbBackendKind {
    pub fn label(self) -> &'static str {
        match self {
            RgbBackendKind::AllyHid => "ROG Ally controller (HID)",
            RgbBackendKind::Sysfs => "Kernel LED driver",
            RgbBackendKind::HandheldDaemon => "Handheld Daemon",
            RgbBackendKind::None => "Unavailable",
        }
    }
    /// Minimum interval between hardware writes.
    fn min_interval(self) -> Duration {
        match self {
            RgbBackendKind::Sysfs => Duration::from_millis(66),
            RgbBackendKind::AllyHid => Duration::from_millis(100),
            // hhd applies settings on its own loop; do not flood it.
            RgbBackendKind::HandheldDaemon => Duration::from_millis(600),
            RgbBackendKind::None => Duration::from_secs(3600),
        }
    }
}

trait Backend: Send {
    fn kind(&self) -> RgbBackendKind;
    fn write(&mut self, color: Rgb) -> bool;
    fn restore(&mut self);
}

// ------------------------------------------------------------------ Ally HID

struct AllyHidBackend {
    hid: crate::ally_hid::AllyHid,
    logged: bool,
}

impl Backend for AllyHidBackend {
    fn kind(&self) -> RgbBackendKind {
        RgbBackendKind::AllyHid
    }

    fn write(&mut self, color: Rgb) -> bool {
        match self.hid.set_color(color) {
            Ok(()) => {
                if !self.logged {
                    self.logged = true;
                    tracing::info!(target: LOG, "Ally HID lighting: colour set through {}", self.hid.path.display());
                }
                true
            }
            Err(e) => {
                tracing::warn!(target: LOG, "Ally HID lighting write failed: {e}");
                false
            }
        }
    }

    /// The previous colour cannot be read back from the controller; it is left as set.
    fn restore(&mut self) {}
}

// ------------------------------------------------------------------ sysfs

struct SysfsLed {
    dir: PathBuf,
    channel_order: Vec<String>,
    saved_intensity: Option<String>,
    saved_brightness: Option<String>,
    max_brightness: u64,
    touched: bool,
    logged_ok: std::collections::HashSet<String>,
    logged_err: std::collections::HashSet<String>,
}

impl SysfsLed {
    fn find(root: &SysRoot) -> Option<Self> {
        let dir = root.list("/sys/class/leds").into_iter().find(|p| {
            p.file_name()
                .is_some_and(|n| LED_NAMES.iter().any(|l| n.to_string_lossy().contains(l)))
        })?;
        let writable = OpenOptions::new()
            .write(true)
            .open(dir.join("multi_intensity"))
            .is_ok();
        if !writable {
            tracing::info!(target: LOG, "LED {} found but not writable", dir.display());
            return None;
        }
        let channel_order: Vec<String> = root
            .read_trimmed(dir.join("multi_index"))
            .unwrap_or_else(|| "red green blue".into())
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        // Per-zone `rgb` channels whose values the LED class clamps to max_brightness
        // (current ROG Ally kernels): only a brightness gets through, shown as blue, so the
        // LED cannot show a colour. Don't pretend it can.
        let max = root.read_u64(dir.join("max_brightness")).unwrap_or(255);
        if !channel_order.is_empty() && channel_order.iter().all(|c| c == "rgb") && max <= 255 {
            tracing::info!(target: LOG, "LED {} takes one 0–{max} value per zone (brightness only); colour is not settable through it", dir.display());
            return None;
        }
        Some(Self {
            saved_intensity: root.read_trimmed(dir.join("multi_intensity")),
            saved_brightness: root.read_trimmed(dir.join("brightness")),
            max_brightness: root.read_u64(dir.join("max_brightness")).unwrap_or(255),
            channel_order,
            dir,
            touched: false,
            logged_ok: Default::default(),
            logged_err: Default::default(),
        })
    }

    /// [`Self::put`], logging the first failure of each attribute.
    fn put_logged(&mut self, file: &str, value: &str) -> bool {
        let result = OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(self.dir.join(file))
            .and_then(|mut f| f.write_all(value.as_bytes()));
        match result {
            Ok(()) => {
                if self.logged_ok.insert(file.to_owned()) {
                    tracing::info!(target: LOG, "LED {file} <- {value} ok");
                }
                true
            }
            Err(e) => {
                if self.logged_err.insert(file.to_owned()) {
                    tracing::warn!(target: LOG, "LED {file} <- {value} failed: {e}");
                }
                false
            }
        }
    }

    fn put(&self, file: &str, value: &str) -> bool {
        // O_TRUNC like `echo > attr`; sysfs ignores it, regular files (tests) need it.
        OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(self.dir.join(file))
            .and_then(|mut f| f.write_all(value.as_bytes()))
            .is_ok()
    }
}

/// `multi_intensity` value for `color` in the LED's `multi_index` channel order.
///
/// Per-channel LEDs (`red green blue`) take one 0–255 value per channel. The ROG Ally's
/// `ally:rgb:joystick_rings` instead lists one `rgb` entry per zone (`rgb rgb rgb rgb`)
/// and takes a packed `0xRRGGBB` value for each zone, written in decimal.
pub fn intensity_string(order: &[String], color: Rgb) -> String {
    let packed = (u32::from(color.r) << 16) | (u32::from(color.g) << 8) | u32::from(color.b);
    order
        .iter()
        .map(|c| match c.as_str() {
            "red" => color.r.to_string(),
            "green" => color.g.to_string(),
            "blue" => color.b.to_string(),
            "rgb" => packed.to_string(),
            _ => "0".to_owned(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl Backend for SysfsLed {
    fn kind(&self) -> RgbBackendKind {
        RgbBackendKind::Sysfs
    }
    fn write(&mut self, color: Rgb) -> bool {
        self.touched = true;
        // Colour first, then brightness: some multicolor LED drivers only push the
        // colour to the hardware when brightness is (re)written.
        let colour = self.put_logged(
            "multi_intensity",
            &intensity_string(&self.channel_order, color),
        );
        let level = self.put_logged("brightness", &self.max_brightness.to_string());
        colour && level
    }
    fn restore(&mut self) {
        if !self.touched {
            return;
        }
        if let Some(v) = &self.saved_intensity {
            self.put("multi_intensity", v);
        }
        if let Some(v) = &self.saved_brightness {
            self.put("brightness", v);
        }
        self.touched = false;
    }
}

/// NexusOS: `nexusos --test-rgb`. Shows red, green and blue for `step` each, reading the
/// attributes back after every write, then restores the original lighting. Every step is
/// reported through `report`.
pub fn self_test(root: &SysRoot, step: std::time::Duration, report: &mut dyn FnMut(String)) {
    match crate::ally_hid::AllyHid::open(root) {
        Ok(hid) => {
            report(format!(
                "Ally HID lighting interface: {}",
                hid.path.display()
            ));
            for (name, c) in [
                ("red", Rgb::new(255, 0, 0)),
                ("green", Rgb::new(0, 255, 0)),
                ("blue", Rgb::new(0, 0, 255)),
            ] {
                report(format!(
                    "HID {name}: {}",
                    match hid.set_color(c) {
                        Ok(()) => "sent".to_owned(),
                        Err(e) => format!("failed: {e}"),
                    }
                ));
                std::thread::sleep(step);
            }
            report(
                "(the HID path is what NexusOS uses; the LED-class test follows for comparison)"
                    .into(),
            );
        }
        Err(e) => report(format!("Ally HID lighting interface: {e}")),
    }
    let Some(mut led) = SysfsLed::find(root) else {
        report(led_status(root));
        if let Some(client) = HhdClient::discover() {
            report("Handheld Daemon API found; testing through hhd.".into());
            for (name, c) in [
                ("red", Rgb::new(255, 0, 0)),
                ("green", Rgb::new(0, 255, 0)),
                ("blue", Rgb::new(0, 0, 255)),
            ] {
                let ok = client.set_state(&hhd_solid_state(c)).is_ok();
                report(format!(
                    "hhd solid {name}: {}",
                    if ok { "accepted" } else { "rejected" }
                ));
                std::thread::sleep(step);
            }
        } else {
            report("No usable RGB backend (no writable LED, no Handheld Daemon API).".into());
        }
        return;
    };
    let dir = led.dir.clone();
    let read = |f: &str| root.read_trimmed(dir.join(f)).unwrap_or_else(|| "?".into());
    report(format!(
        "LED {} — multi_index [{}], max_brightness {}, before: multi_intensity [{}], brightness {}",
        led.dir.display(),
        read("multi_index"),
        led.max_brightness,
        read("multi_intensity"),
        read("brightness")
    ));
    for (name, c) in [
        ("red", Rgb::new(255, 0, 0)),
        ("green", Rgb::new(0, 255, 0)),
        ("blue", Rgb::new(0, 0, 255)),
    ] {
        let colour = led.put("multi_intensity", &intensity_string(&led.channel_order, c));
        let level = led.put("brightness", &led.max_brightness.to_string());
        led.touched = true;
        report(format!(
            "{name}: write colour {} brightness {} → reads back [{}], {}",
            if colour { "ok" } else { "FAILED" },
            if level { "ok" } else { "FAILED" },
            read("multi_intensity"),
            read("brightness")
        ));
        std::thread::sleep(step);
    }
    led.restore();
    report(format!(
        "restored: multi_intensity [{}], brightness {}",
        read("multi_intensity"),
        read("brightness")
    ));
}

/// NexusOS: a one-line description of the LED node for diagnostics.
pub fn led_status(root: &SysRoot) -> String {
    let dir = root.list("/sys/class/leds").into_iter().find(|p| {
        p.file_name()
            .is_some_and(|n| LED_NAMES.iter().any(|l| n.to_string_lossy().contains(l)))
    });
    match dir {
        None => "no controller RGB LED found in /sys/class/leds".to_owned(),
        Some(dir) => {
            let writable = OpenOptions::new()
                .write(true)
                .open(dir.join("multi_intensity"))
                .is_ok();
            let index = std::fs::read_to_string(dir.join("multi_index")).unwrap_or_default();
            let brightness_only = {
                let ch: Vec<&str> = index.split_whitespace().collect();
                !ch.is_empty() && ch.iter().all(|c| *c == "rgb")
            };
            format!(
                "{}: {}{}",
                dir.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                if writable {
                    "writable"
                } else {
                    "root-only (enable with `nexusos --enable-rgb`)"
                },
                if brightness_only {
                    "; per-zone brightness only (multi_index rgb…), no colour"
                } else {
                    ""
                }
            )
        }
    }
}

// ------------------------------------------------------------------ hhd

const HHD_MODE: &str = "rgb.handheld.mode.mode";
const HHD_KEYS: [&str; 4] = [
    "rgb.handheld.mode.mode",
    "rgb.handheld.mode.solid.hue",
    "rgb.handheld.mode.solid.saturation",
    "rgb.handheld.mode.solid.brightness",
];

struct HhdRgb {
    client: HhdClient,
    saved: Option<serde_json::Value>,
}

impl HhdRgb {
    fn find() -> Option<Self> {
        let client = HhdClient::discover()?;
        let state = client.get_state().ok()?;
        // Only when hhd exposes an RGB mode for this device.
        lookup(&state, HHD_MODE)?;
        let mut saved = serde_json::Map::new();
        for key in HHD_KEYS {
            if let Some(v) = lookup(&state, key) {
                saved.insert(key.to_owned(), v.clone());
            }
        }
        Some(Self {
            client,
            saved: Some(serde_json::Value::Object(saved)),
        })
    }
}

/// hhd's solid mode takes hue (0–360) and saturation/brightness (0–100).
pub fn hhd_solid_state(color: Rgb) -> serde_json::Value {
    let (h, s, v) = color.to_hsv();
    json!({
        "rgb.handheld.mode.mode": "solid",
        "rgb.handheld.mode.solid.hue": h.round() as i64,
        "rgb.handheld.mode.solid.saturation": (s * 100.0).round() as i64,
        "rgb.handheld.mode.solid.brightness": (v * 100.0).round() as i64,
    })
}

impl Backend for HhdRgb {
    fn kind(&self) -> RgbBackendKind {
        RgbBackendKind::HandheldDaemon
    }
    fn write(&mut self, color: Rgb) -> bool {
        self.client.set_state(&hhd_solid_state(color)).is_ok()
    }
    fn restore(&mut self) {
        if let Some(saved) = &self.saved
            && let Err(e) = self.client.set_state(saved)
        {
            tracing::warn!(target: LOG, "cannot restore hhd RGB: {e}");
        }
    }
}

// ------------------------------------------------------------------ controller

enum Msg {
    Target(Option<Rgb>),
    Stop,
}

/// Owns the LED backend on a background thread.
pub struct RgbController {
    tx: Option<Sender<Msg>>,
    kind: RgbBackendKind,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl RgbController {
    /// Detects a backend; without one the controller is inert.
    pub fn start(root: &SysRoot) -> Self {
        // Handheld Daemon owns the lights when it runs; otherwise the Ally's HID interface
        // (the only way to set a colour on current Ally kernels), then the LED class.
        let backend: Option<Box<dyn Backend>> = HhdRgb::find()
            .map(|b| Box::new(b) as Box<dyn Backend>)
            .or_else(|| match crate::ally_hid::AllyHid::open(root) {
                Ok(hid) => {
                    Some(Box::new(AllyHidBackend { hid, logged: false }) as Box<dyn Backend>)
                }
                Err(e) => {
                    tracing::info!(target: LOG, "Ally HID lighting unavailable: {e}");
                    None
                }
            })
            .or_else(|| SysfsLed::find(root).map(|b| Box::new(b) as Box<dyn Backend>));
        let Some(backend) = backend else {
            return Self {
                tx: None,
                kind: RgbBackendKind::None,
                thread: None,
            };
        };
        let kind = backend.kind();
        tracing::info!(target: LOG, "RGB backend: {}", kind.label());
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("nexus-rgb".into())
            .spawn(move || run(backend, &rx))
            .ok();
        Self {
            tx: Some(tx),
            kind,
            thread,
        }
    }

    pub fn backend(&self) -> RgbBackendKind {
        self.kind
    }

    pub fn available(&self) -> bool {
        self.kind != RgbBackendKind::None
    }

    /// Fades to `color`; `None` hands the LEDs back (restores the original lighting).
    pub fn set_target(&self, color: Option<Rgb>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Target(color));
        }
    }
}

impl Drop for RgbController {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Msg::Stop);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(mut backend: Box<dyn Backend>, rx: &Receiver<Msg>) {
    const TICK: Duration = Duration::from_millis(50);
    let mut target: Option<Rgb> = None;
    let mut smoother: Option<Smoother> = None;
    let mut last_written: Option<Rgb> = None;
    let mut last_write = Instant::now() - Duration::from_secs(10);
    let mut last_tick = Instant::now();
    loop {
        // No colour target means RGB control is disabled. Wait for a command instead
        // of waking twenty times a second to do nothing. Target changes and Stop still
        // wake the worker immediately; active fades retain their existing cadence.
        let message = if target.is_some() {
            rx.recv_timeout(TICK)
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match message {
            Ok(Msg::Target(t)) => {
                if t.is_none() && target.is_some() {
                    backend.restore();
                    smoother = None;
                    last_written = None;
                }
                target = t;
            }
            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = Instant::now();
        let dt = now.duration_since(last_tick).as_secs_f32();
        last_tick = now;
        let Some(goal) = target else { continue };
        let s = smoother.get_or_insert_with(|| Smoother::new(last_written.unwrap_or(goal), 3.0));
        let color = s.step(goal, dt);
        let changed = last_written.is_none_or(|w| distance_sq(w, color) > 12);
        if changed && now.duration_since(last_write) >= backend.kind().min_interval() {
            if backend.write(color) {
                last_written = Some(color);
            }
            last_write = now;
        }
    }
    if target.is_some() {
        backend.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write;

    #[test]
    fn intensity_follows_channel_order() {
        let order: Vec<String> = ["blue", "green", "red"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(intensity_string(&order, Rgb::new(1, 2, 3)), "3 2 1");
    }

    #[test]
    fn ally_zones_take_packed_rgb() {
        let order: Vec<String> = vec!["rgb".into(); 4];
        assert_eq!(
            intensity_string(&order, Rgb::new(255, 0, 0)),
            "16711680 16711680 16711680 16711680"
        );
        assert_eq!(
            intensity_string(&order, Rgb::new(0, 0, 255)),
            "255 255 255 255"
        );
    }

    #[test]
    fn hhd_payload_uses_hsv_percent() {
        let v = hhd_solid_state(Rgb::new(255, 0, 0));
        assert_eq!(v["rgb.handheld.mode.mode"], "solid");
        assert_eq!(v["rgb.handheld.mode.solid.hue"], 0);
        assert_eq!(v["rgb.handheld.mode.solid.saturation"], 100);
        assert_eq!(v["rgb.handheld.mode.solid.brightness"], 100);
    }

    #[test]
    fn self_test_reports_each_colour_and_restores() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        let led = "sys/class/leds/ally:rgb:joystick_rings";
        write(r, &format!("{led}/multi_index"), "red green blue");
        write(r, &format!("{led}/multi_intensity"), "1 2 3");
        write(r, &format!("{led}/brightness"), "7");
        write(r, &format!("{led}/max_brightness"), "255");
        let mut lines = Vec::new();
        self_test(&SysRoot::new(r), Duration::from_millis(1), &mut |l| {
            lines.push(l)
        });
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("red: write colour ok") && l.contains("[255 0 0]"))
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("blue:") && l.contains("[0 0 255]"))
        );
        assert!(
            lines.last().unwrap().contains("[1 2 3], brightness 7"),
            "{lines:?}"
        );
    }

    #[test]
    fn sysfs_backend_writes_and_restores() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        let led = "sys/class/leds/ally:rgb:joystick_rings";
        write(r, &format!("{led}/multi_index"), "red green blue");
        write(r, &format!("{led}/multi_intensity"), "10 20 30");
        write(r, &format!("{led}/brightness"), "40");
        write(r, &format!("{led}/max_brightness"), "255");
        let root = SysRoot::new(r);
        let mut b = SysfsLed::find(&root).expect("writable LED");
        assert!(b.write(Rgb::new(200, 100, 50)));
        let read = |f: &str| std::fs::read_to_string(r.join(format!("{led}/{f}"))).unwrap();
        assert_eq!(read("multi_intensity"), "200 100 50");
        assert_eq!(read("brightness"), "255");
        b.restore();
        assert_eq!(read("multi_intensity"), "10 20 30");
        assert_eq!(read("brightness"), "40");
    }

    #[test]
    fn controller_without_hardware_is_inert() {
        let dir = tempfile::tempdir().unwrap();
        // No LED, and hhd is not running in the test environment (or not on :5335).
        let c = RgbController {
            tx: None,
            kind: RgbBackendKind::None,
            thread: None,
        };
        c.set_target(Some(Rgb::XBOX_GREEN));
        assert!(!c.available());
        assert!(SysfsLed::find(&SysRoot::new(dir.path())).is_none());
    }

    #[test]
    fn controller_thread_drives_sysfs() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        let led = "sys/class/leds/ally:rgb:joystick_rings";
        write(r, &format!("{led}/multi_index"), "red green blue");
        write(r, &format!("{led}/multi_intensity"), "0 0 0");
        write(r, &format!("{led}/brightness"), "0");
        let c = RgbController::start(&SysRoot::new(r));
        assert_eq!(c.backend(), RgbBackendKind::Sysfs);
        c.set_target(Some(Rgb::new(0, 200, 0)));
        std::thread::sleep(Duration::from_millis(400));
        let v = std::fs::read_to_string(r.join(format!("{led}/multi_intensity"))).unwrap();
        assert_ne!(v, "0 0 0");
        drop(c);
        let v = std::fs::read_to_string(r.join(format!("{led}/multi_intensity"))).unwrap();
        assert_eq!(v, "0 0 0", "restored on exit");
    }
}
