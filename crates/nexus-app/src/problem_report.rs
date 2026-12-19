// NexusOS — GPL-3.0-only.
//! "Report a problem": a link to a pre-filled GitHub problem report, shown as a QR code so
//! it can be opened on a phone while the log file is saved on the handheld.
//!
//! The link only carries what the report form asks for and the user would type anyway:
//! the NexusOS version, the device name, how NexusOS runs (Game Mode or Desktop Mode),
//! the install type and the system name. Never account, console or network details.

use qrcodegen::{QrCode, QrCodeEcc};

/// The repository's issue form (`.github/ISSUE_TEMPLATE/bug_report.yml`).
pub const NEW_ISSUE: &str = "https://github.com/amascaro08/NexusOS/issues/new";

/// What goes into the form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportFields {
    pub version: String,
    pub device: String,
    /// One of the form's options: "Game Mode (from Steam)", "NexusOS Game Mode session",
    /// "Desktop Mode" or "Not sure".
    pub mode: String,
    /// "AppImage", "Flatpak", "Built from source" or "Not sure".
    pub install: String,
    pub system: String,
}

impl ReportFields {
    /// The fields for this run: the device and system come from platform detection.
    pub fn current(version: &str, device: &str, system: &str, gamescope: bool) -> Self {
        let env = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
        let mode = if !gamescope {
            "Desktop Mode"
        } else if env("SteamGameId") || env("SteamAppId") {
            "Game Mode (from Steam)"
        } else {
            "NexusOS Game Mode session"
        };
        let install = if env("FLATPAK_ID") {
            "Flatpak"
        } else if env("APPIMAGE") {
            "AppImage"
        } else {
            "Built from source"
        };
        Self {
            version: version.to_owned(),
            device: device.to_owned(),
            mode: mode.to_owned(),
            install: install.to_owned(),
            system: system.to_owned(),
        }
    }

    /// The pre-filled form link (GitHub fills form fields from query parameters named
    /// after their ids).
    pub fn url(&self) -> String {
        let mut url = format!("{NEW_ISSUE}?template=bug_report.yml");
        for (key, value) in [
            ("version", &self.version),
            ("device", &self.device),
            ("mode", &self.mode),
            ("install", &self.install),
            ("system", &self.system),
        ] {
            if !value.trim().is_empty() {
                url.push('&');
                url.push_str(key);
                url.push('=');
                url.push_str(&encode(value.trim()));
            }
        }
        url
    }
}

/// Percent-encodes a query value (RFC 3986 unreserved characters stay as they are).
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len() * 3);
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A QR code as rows of dark (true) and light modules, without the quiet zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    pub size: usize,
    modules: Vec<bool>,
}

impl QrMatrix {
    pub fn encode(text: &str) -> Option<Self> {
        let qr = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
        let size = qr.size() as usize;
        let mut modules = Vec::with_capacity(size * size);
        for y in 0..size as i32 {
            for x in 0..size as i32 {
                modules.push(qr.get_module(x, y));
            }
        }
        Some(Self { size, modules })
    }

    pub fn dark(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.modules[y * self.size + x]
    }
}

/// Paints `qr` into `rect` (a square), black on white with a 4-module quiet zone, as
/// phone cameras expect.
pub fn paint_qr(painter: &egui::Painter, rect: egui::Rect, qr: &QrMatrix) {
    use egui::{Color32, CornerRadius, Rect, pos2, vec2};
    painter.rect_filled(rect, CornerRadius::same(8), Color32::WHITE);
    let total = qr.size as f32 + 8.0;
    let module = (rect.width().min(rect.height()) / total).floor().max(1.0);
    let drawn = module * qr.size as f32;
    let origin = pos2(
        (rect.center().x - drawn / 2.0).round(),
        (rect.center().y - drawn / 2.0).round(),
    );
    for y in 0..qr.size {
        for x in 0..qr.size {
            if qr.dark(x, y) {
                painter.rect_filled(
                    Rect::from_min_size(
                        pos2(origin.x + x as f32 * module, origin.y + y as f32 * module),
                        vec2(module, module),
                    ),
                    CornerRadius::ZERO,
                    Color32::BLACK,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_prefills_the_form_and_encodes_values() {
        let f = ReportFields {
            version: "0.9.11".into(),
            device: "ROG Ally".into(),
            mode: "Game Mode (from Steam)".into(),
            install: "AppImage".into(),
            system: "Bazzite 43".into(),
        };
        assert_eq!(
            f.url(),
            "https://github.com/amascaro08/NexusOS/issues/new?template=bug_report.yml&version=0.9.11&device=ROG%20Ally&mode=Game%20Mode%20%28from%20Steam%29&install=AppImage&system=Bazzite%2043"
        );
    }

    #[test]
    fn empty_fields_are_left_out() {
        let f = ReportFields {
            version: "1.0".into(),
            ..Default::default()
        };
        assert_eq!(
            f.url(),
            format!("{NEW_ISSUE}?template=bug_report.yml&version=1.0")
        );
    }

    #[test]
    fn the_link_fits_in_a_qr_code() {
        let f = ReportFields {
            version: "0.9.11".into(),
            device: "ROG Ally X".into(),
            mode: "NexusOS Game Mode session".into(),
            install: "AppImage".into(),
            system: "Bazzite 43.20261201".into(),
        };
        let qr = QrMatrix::encode(&f.url()).expect("encodes");
        assert!(qr.size >= 21 && qr.size <= 97, "size {}", qr.size);
        // Finder pattern corners are dark.
        assert!(qr.dark(0, 0) && qr.dark(qr.size - 1, 0) && qr.dark(0, qr.size - 1));
    }
}
