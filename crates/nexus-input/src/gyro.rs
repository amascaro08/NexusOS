//! NexusOS: gyro aiming. Turns the handheld's motion sensor into right-stick movement,
//! so small turns of the device fine-tune aim in games that only know a controller
//! (the Xbox streaming protocol carries no motion data).
//!
//! The sensor is read from the kernel's IIO interface (`/sys/bus/iio/devices/*`), which
//! is world-readable on Bazzite and SteamOS: the ROG Ally's BMI323, the Steam Deck's
//! BMI260 and the Legion Go's sensors all appear there as `in_anglvel_{x,y,z}_raw` with a
//! scale in radians per second. A background thread samples it about every 4 ms, so the
//! input thread only reads the latest value and never waits on the sensor.
//!
//! Orientation: `in_mount_matrix` (when the driver provides one) turns sensor axes into
//! device axes (x right, y up, z out of the screen). Turning the device left/right is a
//! rotation about y, tilting it towards/away from you a rotation about x.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::Mutex;

/// When gyro aiming adds to the right stick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GyroMode {
    #[default]
    Off,
    /// Only while the left trigger is held (aim down sights).
    WhileAiming,
    Always,
}

impl GyroMode {
    pub const ALL: [Self; 3] = [Self::Off, Self::WhileAiming, Self::Always];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::WhileAiming => "aiming",
            Self::Always => "always",
        }
    }

    pub fn from_name(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|m| m.as_str() == name)
            .unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::WhileAiming => "While aiming (left trigger held)",
            Self::Always => "Always",
        }
    }
}

/// Gyro aiming settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GyroConfig {
    pub mode: GyroMode,
    /// Stick deflection per radian per second (1.0 ≈ a brisk 57°/s turn gives full tilt).
    pub sensitivity: f32,
    pub invert_x: bool,
    pub invert_y: bool,
}

impl Default for GyroConfig {
    fn default() -> Self {
        Self {
            mode: GyroMode::Off,
            sensitivity: 1.0,
            invert_x: false,
            invert_y: false,
        }
    }
}

/// Angular velocity in device axes, radians per second.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rates {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// Below this rate (rad/s, about 1.4°/s) the device counts as still: sensor noise and a
/// steady hand don't drift the aim.
const DEADBAND: f32 = 0.025;

/// The right stick after adding gyro movement. `aiming` is the left trigger held.
pub fn apply(config: &GyroConfig, rates: Rates, aiming: bool, stick: (f32, f32)) -> (f32, f32) {
    let active = match config.mode {
        GyroMode::Off => false,
        GyroMode::WhileAiming => aiming,
        GyroMode::Always => true,
    };
    if !active {
        return stick;
    }
    let shape = |r: f32| {
        if r.abs() < DEADBAND {
            0.0
        } else {
            r - DEADBAND * r.signum()
        }
    };
    // Turning left (positive rotation about +y) moves the view left: stick x negative.
    let mut dx = -shape(rates.y) * config.sensitivity;
    // Tilting the top away (positive rotation about +x) looks up: stick y positive.
    let mut dy = shape(rates.x) * config.sensitivity;
    if config.invert_x {
        dx = -dx;
    }
    if config.invert_y {
        dy = -dy;
    }
    (
        (stick.0 + dx).clamp(-1.0, 1.0),
        (stick.1 + dy).clamp(-1.0, 1.0),
    )
}

/// One IIO gyro: where its channels are and how to scale them.
#[derive(Debug, Clone, PartialEq)]
pub struct GyroDevice {
    pub dir: PathBuf,
    pub name: String,
    scale: [f32; 3],
    offset: [f32; 3],
    /// Row-major sensor→device matrix.
    mount: [[f32; 3]; 3],
}

const IDENTITY: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

impl GyroDevice {
    /// The first IIO device under `root` (normally `/sys/bus/iio/devices`) with angular
    /// velocity channels.
    pub fn find(root: &Path) -> Option<Self> {
        let mut dirs: Vec<PathBuf> = fs::read_dir(root)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("in_anglvel_x_raw").exists())
            .collect();
        dirs.sort();
        dirs.into_iter().find_map(|d| Self::open(&d))
    }

    fn open(dir: &Path) -> Option<Self> {
        let read = |f: &str| fs::read_to_string(dir.join(f)).ok();
        let num = |f: &str| read(f).and_then(|s| s.trim().parse::<f32>().ok());
        let shared = num("in_anglvel_scale");
        let mut scale = [0.0; 3];
        let mut offset = [0.0; 3];
        for (i, axis) in ["x", "y", "z"].iter().enumerate() {
            scale[i] = num(&format!("in_anglvel_{axis}_scale")).or(shared)?;
            offset[i] = num(&format!("in_anglvel_{axis}_offset"))
                .or_else(|| num("in_anglvel_offset"))
                .unwrap_or(0.0);
        }
        let mount = read("in_mount_matrix")
            .or_else(|| read("in_anglvel_mount_matrix"))
            .and_then(|m| parse_mount_matrix(&m))
            .unwrap_or(IDENTITY);
        Some(Self {
            dir: dir.to_path_buf(),
            name: read("name")
                .map(|s| s.trim().to_owned())
                .unwrap_or_default(),
            scale,
            offset,
            mount,
        })
    }

    /// Reads the three channels once and returns device-axis rates.
    pub fn read(&self) -> Option<Rates> {
        let mut raw = [0.0f32; 3];
        for (i, axis) in ["x", "y", "z"].iter().enumerate() {
            let text = fs::read_to_string(self.dir.join(format!("in_anglvel_{axis}_raw"))).ok()?;
            raw[i] = (text.trim().parse::<f32>().ok()? + self.offset[i]) * self.scale[i];
        }
        let m = &self.mount;
        let v = |r: usize| m[r][0] * raw[0] + m[r][1] * raw[1] + m[r][2] * raw[2];
        Some(Rates {
            x: v(0),
            y: v(1),
            z: v(2),
        })
    }
}

/// `in_mount_matrix`: three rows separated by `;`, values by `,`
/// (e.g. `"0, 1, 0; -1, 0, 0; 0, 0, 1"`).
pub fn parse_mount_matrix(text: &str) -> Option<[[f32; 3]; 3]> {
    let rows: Vec<&str> = text.trim().split(';').collect();
    if rows.len() != 3 {
        return None;
    }
    let mut m = [[0.0; 3]; 3];
    for (r, row) in rows.iter().enumerate() {
        let vals: Vec<f32> = row
            .split(',')
            .map(|v| v.trim().parse::<f32>())
            .collect::<Result<_, _>>()
            .ok()?;
        if vals.len() != 3 {
            return None;
        }
        m[r] = [vals[0], vals[1], vals[2]];
    }
    Some(m)
}

/// Samples the gyro on its own thread; dropping it stops the thread.
pub struct GyroReader {
    latest: Arc<Mutex<Rates>>,
    stop: Arc<AtomicBool>,
    pub device_name: String,
}

impl GyroReader {
    /// Starts reading the first gyro on this system, or `None` when there is none.
    pub fn start() -> Option<Self> {
        let device = GyroDevice::find(Path::new("/sys/bus/iio/devices"))?;
        // One read up front: a device that can't be read isn't worth a thread.
        device.read()?;
        tracing::info!(target: "Controller", "gyro aiming: using {} ({})", device.name, device.dir.display());
        let latest = Arc::new(Mutex::new(Rates::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (l, s) = (Arc::clone(&latest), Arc::clone(&stop));
        let device_name = device.name.clone();
        std::thread::Builder::new()
            .name("nexus-gyro".into())
            .spawn(move || {
                let mut failures = 0u32;
                while !s.load(Ordering::Relaxed) {
                    match device.read() {
                        Some(r) => {
                            failures = 0;
                            *l.lock() = r;
                        }
                        None => {
                            failures += 1;
                            *l.lock() = Rates::default();
                            if failures == 50 {
                                tracing::warn!(target: "Controller", "gyro aiming: sensor stopped answering");
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_millis(if failures > 50 { 500 } else { 4 }));
                }
            })
            .ok()?;
        Some(Self {
            latest,
            stop,
            device_name,
        })
    }

    pub fn rates(&self) -> Rates {
        *self.latest.lock()
    }
}

impl Drop for GyroReader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(mode: GyroMode) -> GyroConfig {
        GyroConfig {
            mode,
            ..Default::default()
        }
    }

    #[test]
    fn off_and_not_aiming_leave_the_stick_alone() {
        let r = Rates {
            x: 1.0,
            y: 1.0,
            z: 0.0,
        };
        assert_eq!(apply(&cfg(GyroMode::Off), r, true, (0.2, 0.1)), (0.2, 0.1));
        assert_eq!(
            apply(&cfg(GyroMode::WhileAiming), r, false, (0.2, 0.1)),
            (0.2, 0.1)
        );
    }

    #[test]
    fn turning_left_moves_the_stick_left_and_tilting_away_looks_up() {
        let (x, y) = apply(
            &cfg(GyroMode::Always),
            Rates {
                x: 0.525,
                y: 0.525,
                z: 0.0,
            },
            false,
            (0.0, 0.0),
        );
        assert!((x + 0.5).abs() < 1e-4, "{x}");
        assert!((y - 0.5).abs() < 1e-4, "{y}");
    }

    #[test]
    fn small_noise_is_ignored_and_output_is_clamped() {
        let still = Rates {
            x: 0.01,
            y: -0.02,
            z: 0.0,
        };
        assert_eq!(
            apply(&cfg(GyroMode::Always), still, false, (0.3, 0.0)),
            (0.3, 0.0)
        );
        let fast = Rates {
            x: 0.0,
            y: -10.0,
            z: 0.0,
        };
        assert_eq!(
            apply(&cfg(GyroMode::Always), fast, false, (0.5, 0.0)).0,
            1.0
        );
    }

    #[test]
    fn invert_flips_each_axis() {
        let c = GyroConfig {
            mode: GyroMode::Always,
            invert_x: true,
            invert_y: true,
            ..Default::default()
        };
        let (x, y) = apply(
            &c,
            Rates {
                x: 0.525,
                y: 0.525,
                z: 0.0,
            },
            false,
            (0.0, 0.0),
        );
        assert!(x > 0.0 && y < 0.0);
    }

    #[test]
    fn parses_mount_matrices() {
        assert_eq!(
            parse_mount_matrix("0, 1, 0; -1, 0, 0; 0, 0, 1\n"),
            Some([[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]])
        );
        assert_eq!(parse_mount_matrix("1, 0; 0, 1"), None);
    }

    #[test]
    fn finds_and_reads_an_iio_gyro() {
        let root = tempfile::tempdir().unwrap();
        let accel = root.path().join("iio:device0");
        fs::create_dir(&accel).unwrap();
        fs::write(accel.join("in_accel_x_raw"), "1").unwrap();
        let gyro = root.path().join("iio:device1");
        fs::create_dir(&gyro).unwrap();
        fs::write(gyro.join("name"), "bmi323-imu\n").unwrap();
        fs::write(gyro.join("in_anglvel_scale"), "0.001\n").unwrap();
        for (axis, v) in [("x", "100"), ("y", "-200"), ("z", "0")] {
            fs::write(gyro.join(format!("in_anglvel_{axis}_raw")), v).unwrap();
        }
        fs::write(gyro.join("in_mount_matrix"), "0, 1, 0; 1, 0, 0; 0, 0, 1").unwrap();
        let dev = GyroDevice::find(root.path()).expect("gyro");
        assert_eq!(dev.name, "bmi323-imu");
        let r = dev.read().unwrap();
        assert!(
            (r.x + 0.2).abs() < 1e-6 && (r.y - 0.1).abs() < 1e-6,
            "{r:?}"
        );
    }
}
