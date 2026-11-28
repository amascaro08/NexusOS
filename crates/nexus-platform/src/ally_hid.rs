//! ROG Ally joystick-ring lighting through the controller's own HID interface.
//!
//! On current Bazzite kernels the `ally:rgb:joystick_rings` LED lists one `rgb` channel per
//! zone and clamps each value to `max_brightness` (255), so it can set a brightness but not
//! a colour (every colour ends up blue). The colour is set the way Handheld Daemon and
//! ASUS's own software do it: HID feature reports with report id `0x5A` on the ASUS
//! N-KEY device (USB `0b05:1abe`, Ally X `0b05:1b4c`):
//!
//! * `5A B3 <zone> <mode> <r> <g> <b> <speed> <direction> 00 <r2> <g2> <b2>` — zone 0 is
//!   "all", mode 0 is static;
//! * `5A B5` — set; `5A B4` — apply;
//! * `5A BA C5 C4 <level>` — LED brightness level 0–3.
//!
//! Reports are zero-padded to 64 bytes. The hidraw node must be writable by the user;
//! Steam's udev rules usually grant that for the Ally, otherwise `nexusos --enable-rgb`.

use std::path::{Path, PathBuf};

use crate::SysRoot;
use crate::color::Rgb;

const REPORT_ID: u8 = 0x5A;
const REPORT_LEN: usize = 64;
/// `HID_ID` suffixes (bus 0003 = USB, vendor 0B05 = ASUS).
const PRODUCTS: [&str; 2] = ["00000B05:00001ABE", "00000B05:00001B4C"];
const SPEED_SLOW: u8 = 0xE1;

fn pad(bytes: &[u8]) -> [u8; REPORT_LEN] {
    let mut out = [0u8; REPORT_LEN];
    out[..bytes.len()].copy_from_slice(bytes);
    out
}

/// The reports that show `color` statically on all zones.
pub fn static_color_reports(color: Rgb) -> Vec<[u8; REPORT_LEN]> {
    vec![
        pad(&[REPORT_ID, 0xBA, 0xC5, 0xC4, 0x03]),
        pad(&[
            REPORT_ID, 0xB3, 0x00, 0x00, color.r, color.g, color.b, SPEED_SLOW, 0x00, 0x00,
            color.r, color.g, color.b,
        ]),
        pad(&[REPORT_ID, 0xB5]),
        pad(&[REPORT_ID, 0xB4]),
    ]
}

/// hidraw nodes of the Ally's ASUS N-KEY device that declare report id 0x5A, as
/// `/dev/hidrawN` paths (under `root`'s `/sys`).
pub fn find_nodes(root: &SysRoot) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in root.list("/sys/class/hidraw") {
        let Some(name) = entry.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        let uevent = root
            .read_trimmed(entry.join("device/uevent"))
            .unwrap_or_default()
            .to_ascii_uppercase();
        if !PRODUCTS.iter().any(|p| uevent.contains(p)) {
            continue;
        }
        let descriptor = std::fs::read(entry.join("device/report_descriptor")).unwrap_or_default();
        // Report ID item (0x85) with id 0x5A.
        if !descriptor.windows(2).any(|w| w == [0x85, REPORT_ID]) {
            continue;
        }
        out.push(Path::new("/dev").join(name));
    }
    out
}

#[cfg(target_os = "linux")]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::os::fd::AsRawFd;

    use super::REPORT_LEN;

    /// `HIDIOCSFEATURE(len)` = `_IOC(_IOC_READ | _IOC_WRITE, 'H', 0x06, len)`.
    const fn hidiocsfeature(len: usize) -> libc::c_ulong {
        ((3u64 << 30) | ((len as u64) << 16) | ((b'H' as u64) << 8) | 0x06) as libc::c_ulong
    }

    pub fn open(path: &std::path::Path) -> std::io::Result<File> {
        OpenOptions::new().read(true).write(true).open(path)
    }

    pub fn send_feature(file: &File, report: &[u8; REPORT_LEN]) -> std::io::Result<()> {
        // SAFETY: `report` is a valid buffer of REPORT_LEN bytes for the duration of the
        // call; HIDIOCSFEATURE only reads it.
        let r = unsafe {
            libc::ioctl(
                file.as_raw_fd(),
                hidiocsfeature(REPORT_LEN) as _,
                report.as_ptr(),
            )
        };
        if r < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

/// An open Ally HID lighting interface.
pub struct AllyHid {
    #[cfg(target_os = "linux")]
    file: std::fs::File,
    pub path: PathBuf,
}

impl AllyHid {
    /// The first openable node. `Err` explains why none could be used.
    pub fn open(root: &SysRoot) -> Result<Self, String> {
        let nodes = find_nodes(root);
        if nodes.is_empty() {
            return Err("no ROG Ally HID lighting interface found".into());
        }
        #[cfg(target_os = "linux")]
        {
            let mut errors = Vec::new();
            for path in nodes {
                match imp::open(&path) {
                    Ok(file) => return Ok(Self { file, path }),
                    Err(e) => errors.push(format!("{}: {e}", path.display())),
                }
            }
            Err(errors.join("; "))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = nodes;
            Err("unsupported".into())
        }
    }

    pub fn set_color(&self, color: Rgb) -> std::io::Result<()> {
        #[cfg(target_os = "linux")]
        {
            for report in static_color_reports(color) {
                imp::send_feature(&self.file, &report)?;
            }
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = color;
            Err(std::io::Error::other("unsupported"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write;

    #[test]
    fn reports_carry_the_colour() {
        let r = static_color_reports(Rgb::new(0x2d, 0x7f, 0xf9));
        assert_eq!(r.len(), 4);
        assert_eq!(
            &r[1][..13],
            &[
                0x5A, 0xB3, 0, 0, 0x2d, 0x7f, 0xf9, 0xE1, 0, 0, 0x2d, 0x7f, 0xf9
            ]
        );
        assert!(r[1][13..].iter().all(|&b| b == 0));
        assert_eq!(&r[2][..2], &[0x5A, 0xB5]);
        assert_eq!(&r[3][..2], &[0x5A, 0xB4]);
    }

    #[test]
    fn finds_the_nkey_node_with_report_5a() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(
            r,
            "sys/class/hidraw/hidraw0/device/uevent",
            "HID_ID=0003:00000B05:00001ABE\n",
        );
        std::fs::write(
            r.join("sys/class/hidraw/hidraw0/device/report_descriptor"),
            [0x06, 0x31, 0xFF, 0x85, 0x5A, 0x09, 0x01],
        )
        .unwrap();
        write(
            r,
            "sys/class/hidraw/hidraw1/device/uevent",
            "HID_ID=0003:00000B05:00001ABE\n",
        );
        std::fs::write(
            r.join("sys/class/hidraw/hidraw1/device/report_descriptor"),
            [0x85, 0x01],
        )
        .unwrap();
        write(
            r,
            "sys/class/hidraw/hidraw2/device/uevent",
            "HID_ID=0003:0000046D:0000C52B\n",
        );
        let nodes = find_nodes(&SysRoot::new(r));
        assert_eq!(nodes, vec![PathBuf::from("/dev/hidraw0")]);
    }
}
