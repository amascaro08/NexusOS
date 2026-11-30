//! Wi-Fi settings overlay: the network list, a password page with a full on-screen
//! keyboard (letters, capitals, digits, symbols) and options for saved networks. Driven
//! entirely by controller focus; a physical keyboard types into the password too.

use egui::{Align2, Color32, CornerRadius, Rect, Ui, Vec2, pos2, vec2};
use nexus_platform::nm::WifiNetwork;

use super::style::{self, TEXT, TEXT_DIM};
use crate::wifi::{WifiCommand, WifiSnapshot};

const LOWER: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl@", "zxcvbnm-_."];
const UPPER: [&str; 4] = ["1234567890", "QWERTYUIOP", "ASDFGHJKL@", "ZXCVBNM-_."];
const SYMBOLS: [&str; 4] = ["!@#$%^&*()", "~`=+[]{}\\|", ";:'\",<>/?€", "£¥§°•¿¡«»¬"];
/// Re-scan this often while the list is shown (seconds).
const REFRESH_EVERY: f64 = 15.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Layer {
    #[default]
    Lower,
    Upper,
    Symbols,
}

#[derive(Debug, Clone, PartialEq)]
enum Stage {
    List,
    Password {
        ssid: String,
        text: String,
        visible: bool,
        layer: Layer,
    },
    Options {
        ssid: String,
    },
}

pub enum WifiOut {
    None,
    Close,
    Command(WifiCommand),
}

pub struct WifiPanel {
    stage: Stage,
    focus_set: bool,
    last_refresh: f64,
    /// A connect sent from the password page: the snapshot generation at that time.
    pending: Option<u64>,
}

impl Default for WifiPanel {
    fn default() -> Self {
        Self {
            stage: Stage::List,
            focus_set: false,
            last_refresh: f64::NEG_INFINITY,
            pending: None,
        }
    }
}

impl Drop for WifiPanel {
    fn drop(&mut self) {
        // Don't leave a typed password in memory longer than needed.
        if let Stage::Password { text, .. } = &mut self.stage {
            text.clear();
        }
    }
}

fn bars(strength: u8) -> u8 {
    match strength {
        0..=24 => 1,
        25..=49 => 2,
        50..=74 => 3,
        _ => 4,
    }
}

fn subtitle(n: &WifiNetwork, connecting: bool) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if connecting {
        parts.push("Connecting…");
    } else if n.active {
        parts.push("Connected");
    } else if n.known {
        parts.push("Saved");
    }
    let band = n.band();
    if !band.is_empty() {
        parts.push(band);
    }
    parts.push(n.security.label());
    parts.join(" · ")
}

impl WifiPanel {
    fn go(&mut self, stage: Stage) {
        self.stage = stage;
        self.focus_set = false;
    }

    /// B: one step back. `false` when the panel should close.
    pub fn back(&mut self) -> bool {
        if self.stage == Stage::List {
            return false;
        }
        self.go(Stage::List);
        true
    }

    pub fn show(&mut self, ui: &mut Ui, wifi: &WifiSnapshot) -> WifiOut {
        let mut out = WifiOut::None;
        let area = ui.max_rect();
        ui.painter()
            .rect_filled(area, 0.0, Color32::from_black_alpha(225));
        let left = area.left() + style::PAD;
        let top = area.top() + 70.0;
        let now = ui.ctx().input(|i| i.time);

        let stage = self.stage.clone();
        match stage {
            Stage::List => {
                if now - self.last_refresh > REFRESH_EVERY && wifi.connecting.is_none() {
                    self.last_refresh = now;
                    out = WifiOut::Command(WifiCommand::Refresh);
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(1));
                if let Some(cmd) = self.list(ui, wifi, left, top, area) {
                    out = cmd;
                }
            }
            Stage::Password { ssid, .. } => {
                if let Some(cmd) = self.password(ui, &ssid, wifi, left, top) {
                    out = cmd;
                }
            }
            Stage::Options { ssid } => {
                if let Some(cmd) = self.options(ui, &ssid, wifi, left, top) {
                    out = cmd;
                }
            }
        }

        if matches!(out, WifiOut::Command(WifiCommand::Connect { .. }))
            && matches!(self.stage, Stage::Password { .. })
        {
            self.pending = Some(wifi.generation);
        }
        // A connection attempt from the password page finished: back to the list when it
        // worked; stay (showing the error) when it didn't.
        if let Some(sent) = self.pending
            && wifi.generation > sent
            && wifi.connecting.is_none()
        {
            self.pending = None;
            if wifi.error.is_empty() && matches!(self.stage, Stage::Password { .. }) {
                self.go(Stage::List);
            }
        }

        style::hints(
            ui,
            pos2(area.right() - style::PAD, area.bottom() - 16.0),
            &[("A", "Select"), ("B", "Back")],
        );
        if ui.ctx().memory(|m| m.allows_interaction(ui.layer_id()))
            && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape))
            && !self.back()
        {
            out = WifiOut::Close;
        }
        out
    }

    fn header(ui: &Ui, left: f32, top: f32, title: &str, sub: &str) {
        ui.painter().text(
            pos2(left, top),
            Align2::LEFT_TOP,
            title,
            style::bold(30.0),
            TEXT,
        );
        if !sub.is_empty() {
            ui.painter().text(
                pos2(left, top + 42.0),
                Align2::LEFT_TOP,
                sub,
                style::font(15.0),
                TEXT_DIM,
            );
        }
    }

    fn status_line(ui: &Ui, pos: egui::Pos2, wifi: &WifiSnapshot) {
        let (text, color) = if let Some(ssid) = &wifi.connecting {
            (format!("Connecting to {ssid}…"), TEXT)
        } else if !wifi.error.is_empty() {
            (wifi.error.clone(), style::DANGER)
        } else if !wifi.message.is_empty() {
            (wifi.message.clone(), style::GREEN_BRIGHT)
        } else if wifi.scanning {
            ("Looking for networks…".to_owned(), TEXT_DIM)
        } else {
            (String::new(), TEXT_DIM)
        };
        ui.painter()
            .text(pos, Align2::LEFT_TOP, text, style::font(15.0), color);
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        wifi: &WifiSnapshot,
        left: f32,
        top: f32,
        area: Rect,
    ) -> Option<WifiOut> {
        let mut out = None;
        let sub = match wifi.current() {
            Some(n) => format!("Connected to {}", n.ssid),
            None if !wifi.enabled && wifi.available => "Wi-Fi is off".to_owned(),
            None => "Not connected".to_owned(),
        };
        Self::header(ui, left, top, "Wi-Fi", &sub);
        Self::status_line(ui, pos2(left, top + 70.0), wifi);
        let width = 760.0_f32.min(area.width() - 2.0 * style::PAD);
        let body = Rect::from_min_max(
            pos2(left, top + 100.0),
            pos2(left + width, area.bottom() - 50.0),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let mut first = None;
        egui::ScrollArea::vertical()
            .id_salt(style::id("wifi-list"))
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.horizontal(|ui| {
                    let toggle = style::button(
                        ui,
                        if wifi.enabled {
                            "Turn Wi-Fi off"
                        } else {
                            "Turn Wi-Fi on"
                        },
                        None,
                        false,
                        44.0,
                    );
                    first.get_or_insert(toggle.id);
                    if toggle.clicked() {
                        out = Some(WifiOut::Command(WifiCommand::SetEnabled(!wifi.enabled)));
                    }
                    let refresh = style::button(
                        ui,
                        "Refresh",
                        Some(crate::ui::icons::Icon::Refresh),
                        false,
                        44.0,
                    );
                    if refresh.clicked() {
                        self.last_refresh = ui.ctx().input(|i| i.time);
                        out = Some(WifiOut::Command(WifiCommand::Refresh));
                    }
                });
                ui.add_space(6.0);
                if !wifi.available && wifi.generation > 0 {
                    ui.label(
                        egui::RichText::new("No Wi-Fi adapter found.")
                            .color(TEXT_DIM)
                            .size(15.0),
                    );
                }
                for n in &wifi.networks {
                    let connecting = wifi.connecting.as_deref() == Some(n.ssid.as_str());
                    let (rect, resp) = style::target(ui, vec2(width - 16.0, 64.0), &n.ssid);
                    let hot = resp.has_focus() || resp.hovered();
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(style::RADIUS),
                        if hot {
                            style::TILE_HIGH
                        } else {
                            Color32::from_rgba_premultiplied(0x1a, 0x1e, 0x1d, 0xd8)
                        },
                    );
                    style::focus_outline(ui, &resp, rect, style::RADIUS);
                    style::wifi_icon(
                        ui,
                        Rect::from_center_size(
                            pos2(rect.left() + 30.0, rect.center().y),
                            vec2(24.0, 18.0),
                        ),
                        bars(n.strength),
                        true,
                    );
                    ui.painter().text(
                        pos2(rect.left() + 60.0, rect.top() + 12.0),
                        Align2::LEFT_TOP,
                        &n.ssid,
                        style::semibold(17.0),
                        TEXT,
                    );
                    ui.painter().text(
                        pos2(rect.left() + 60.0, rect.top() + 36.0),
                        Align2::LEFT_TOP,
                        subtitle(n, connecting),
                        style::font(13.0),
                        if n.active {
                            style::GREEN_BRIGHT
                        } else {
                            TEXT_DIM
                        },
                    );
                    if n.active {
                        crate::ui::icons::paint(
                            ui.painter(),
                            Rect::from_center_size(
                                pos2(rect.right() - 30.0, rect.center().y),
                                Vec2::splat(20.0),
                            ),
                            crate::ui::icons::Icon::Check,
                            style::GREEN_BRIGHT,
                        );
                    }
                    if resp.clicked() && wifi.connecting.is_none() {
                        if n.active || n.known {
                            self.go(Stage::Options {
                                ssid: n.ssid.clone(),
                            });
                        } else if n.security.needs_password() {
                            self.go(Stage::Password {
                                ssid: n.ssid.clone(),
                                text: String::new(),
                                visible: false,
                                layer: Layer::Lower,
                            });
                        } else {
                            out = Some(WifiOut::Command(WifiCommand::Connect {
                                ssid: n.ssid.clone(),
                                password: None,
                            }));
                        }
                    }
                }
            });
        if !self.focus_set
            && let Some(id) = first
        {
            ui.memory_mut(|m| m.request_focus(id));
            self.focus_set = true;
        }
        out
    }

    fn options(
        &mut self,
        ui: &mut Ui,
        ssid: &str,
        wifi: &WifiSnapshot,
        left: f32,
        top: f32,
    ) -> Option<WifiOut> {
        let network = wifi.networks.iter().find(|n| n.ssid == ssid);
        let active = network.is_some_and(|n| n.active);
        let sub = network.map(|n| subtitle(n, false)).unwrap_or_default();
        Self::header(ui, left, top, ssid, &sub);
        Self::status_line(ui, pos2(left, top + 70.0), wifi);
        let height = (ui.max_rect().bottom() - top - 160.0).max(120.0);
        let body = Rect::from_min_size(pos2(left, top + 110.0), vec2(520.0, height));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let mut out = None;
        let mut first = None;
        child.spacing_mut().item_spacing.y = 12.0;
        egui::ScrollArea::vertical().max_height(height).show(&mut child, |child| {
        if active {
            association_details(child, wifi.link.as_ref());
            child.small("Mesh Wi-Fi: compare this access point downstairs and upstairs. A stronger visible node does not mean you are connected to it.");
            child.small("Reconnect briefly interrupts networking and uses your saved connection.");
            let b = style::button(child, "Reconnect Wi-Fi", None, true, 50.0);
            first.get_or_insert(b.id);
            if b.clicked() && wifi.connecting.is_none() {
                out = Some(WifiOut::Command(WifiCommand::Connect { ssid: ssid.to_owned(), password: None }));
                self.go(Stage::List);
            }
            let b = style::button(child, "Disconnect", None, false, 50.0);
            first.get_or_insert(b.id);
            if b.clicked() {
                out = Some(WifiOut::Command(WifiCommand::Disconnect));
                self.go(Stage::List);
            }
        } else {
            let b = style::button(child, "Connect", None, true, 50.0);
            first.get_or_insert(b.id);
            if b.clicked() {
                out = Some(WifiOut::Command(WifiCommand::Connect {
                    ssid: ssid.to_owned(),
                    password: None,
                }));
                self.go(Stage::List);
            }
        }
        if network.is_some_and(|n| n.security.needs_password()) {
            let b = style::button(child, "Change password", None, false, 50.0);
            if b.clicked() {
                self.go(Stage::Password {
                    ssid: ssid.to_owned(),
                    text: String::new(),
                    visible: false,
                    layer: Layer::Lower,
                });
            }
        }
        let b = style::button(child, "Forget this network", None, false, 50.0);
        if b.clicked() {
            out = Some(WifiOut::Command(WifiCommand::Forget(ssid.to_owned())));
            self.go(Stage::List);
        }
        });
        if !self.focus_set
            && let Some(id) = first
        {
            ui.memory_mut(|m| m.request_focus(id));
            self.focus_set = true;
        }
        out
    }

    fn password(
        &mut self,
        ui: &mut Ui,
        ssid: &str,
        wifi: &WifiSnapshot,
        left: f32,
        top: f32,
    ) -> Option<WifiOut> {
        let Stage::Password {
            text,
            visible,
            layer,
            ..
        } = &mut self.stage
        else {
            return None;
        };
        let busy = wifi.connecting.is_some() || self.pending.is_some();
        // Physical keyboard.
        if !busy && ui.ctx().memory(|m| m.allows_interaction(ui.layer_id())) {
            ui.ctx().input(|i| {
                for e in &i.events {
                    if let egui::Event::Text(t) = e {
                        text.push_str(t);
                    }
                }
            });
            if ui.ctx().input(|i| i.key_pressed(egui::Key::Backspace)) {
                text.pop();
            }
        }
        Self::header(
            ui,
            left,
            top,
            &format!("Password for {ssid}"),
            "At least 8 characters. Case matters.",
        );
        Self::status_line(ui, pos2(left, top + 70.0), wifi);

        let field = Rect::from_min_size(pos2(left, top + 100.0), vec2(616.0, 52.0));
        ui.painter()
            .rect_filled(field, CornerRadius::same(style::RADIUS), style::TILE_HIGH);
        let shown = if text.is_empty() {
            "Password".to_owned()
        } else if *visible {
            text.clone()
        } else {
            "•".repeat(text.chars().count())
        };
        ui.painter().text(
            pos2(field.left() + 18.0, field.center().y),
            Align2::LEFT_CENTER,
            shown,
            style::font(20.0),
            if text.is_empty() { TEXT_DIM } else { TEXT },
        );

        let rows = match layer {
            Layer::Lower => LOWER,
            Layer::Upper => UPPER,
            Layer::Symbols => SYMBOLS,
        };
        let key = 56.0;
        let gap = 6.0;
        let kb_top = field.bottom() + 22.0;
        let mut first_key = None;
        let mut out = None;
        for (r, row) in rows.iter().enumerate() {
            for (c, ch) in row.chars().enumerate() {
                let rect = Rect::from_min_size(
                    pos2(
                        left + c as f32 * (key + gap),
                        kb_top + r as f32 * (key + gap),
                    ),
                    Vec2::splat(key),
                );
                // Ids by position: focus stays put when the layer changes.
                let resp = key_button(ui, rect, &format!("wifi-key-{r}-{c}"), &ch.to_string());
                first_key.get_or_insert(resp.id);
                if resp.clicked() && !busy {
                    text.push(ch);
                }
            }
        }
        let bottom = kb_top + 4.0 * (key + gap);
        let specials: [(&str, &str, f32); 6] = [
            (
                "shift",
                if *layer == Layer::Upper {
                    "abc"
                } else {
                    "⇧ ABC"
                },
                1.6,
            ),
            (
                "symbols",
                if *layer == Layer::Symbols {
                    "abc"
                } else {
                    "#+="
                },
                1.4,
            ),
            ("space", "Space", 2.2),
            ("delete", "⌫", 1.2),
            ("show", if *visible { "Hide" } else { "Show" }, 1.6),
            ("connect", "Connect", 2.0),
        ];
        let mut x = left;
        for (id, label, w) in specials {
            let width = key * w + gap * (w - 1.0);
            let rect = Rect::from_min_size(pos2(x, bottom), vec2(width, key));
            let resp = key_button(ui, rect, &format!("wifi-key-{id}"), label);
            if resp.clicked() && !busy {
                match id {
                    "shift" => {
                        *layer = if *layer == Layer::Upper {
                            Layer::Lower
                        } else {
                            Layer::Upper
                        }
                    }
                    "symbols" => {
                        *layer = if *layer == Layer::Symbols {
                            Layer::Lower
                        } else {
                            Layer::Symbols
                        }
                    }
                    "space" => text.push(' '),
                    "delete" => {
                        text.pop();
                    }
                    "show" => *visible = !*visible,
                    _ => {
                        out = Some(WifiOut::Command(WifiCommand::Connect {
                            ssid: ssid.to_owned(),
                            password: Some(text.clone()),
                        }));
                    }
                }
            }
            x += width + gap;
        }
        if ui.ctx().memory(|m| m.allows_interaction(ui.layer_id()))
            && ui.ctx().input(|i| i.key_pressed(egui::Key::Enter))
            && !busy
            && !text.is_empty()
        {
            out = Some(WifiOut::Command(WifiCommand::Connect {
                ssid: ssid.to_owned(),
                password: Some(text.clone()),
            }));
        }
        if !self.focus_set
            && let Some(id) = first_key
        {
            ui.memory_mut(|m| m.request_focus(id));
            self.focus_set = true;
        }
        out
    }
}

fn association_details(ui: &mut Ui, link: Option<&nexus_platform::nm::WifiLink>) {
    if let Some(link) = link {
        ui.label(format!(
            "Access point: {}",
            if link.bssid.is_empty() {
                "Unknown"
            } else {
                &link.bssid
            }
        ));
        ui.label(format!(
            "Current signal: {} · {}",
            link.strength.map_or("Unknown".into(), |v| format!("{v}%")),
            link.frequency
                .map_or("Unknown".into(), |v| format!("{v} MHz"))
        ));
        ui.label(format!(
            "Local IPv4: {}",
            if link.ipv4.is_empty() {
                "Unknown".into()
            } else {
                link.ipv4.join(", ")
            }
        ));
        ui.label(format!(
            "Gateway: {}",
            link.gateway.as_deref().unwrap_or("Unknown")
        ));
        if link.bssid_locked == Some(true) {
            ui.colored_label(style::DANGER, "Saved connection is locked to one access point. Check its BSSID setting in Desktop Mode to allow roaming.");
        }
    }
}

fn key_button(ui: &mut Ui, rect: Rect, id: &str, label: &str) -> egui::Response {
    let response = ui.interact(rect, style::id(id), egui::Sense::click());
    let name = label.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
    crate::ui::focus_nav::register(ui, &response);
    let sel = response.has_focus() || response.hovered();
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(4),
        if sel {
            Color32::from_rgb(0xe8, 0xec, 0xea)
        } else {
            style::TILE
        },
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        style::semibold(if label.chars().count() > 1 {
            15.0
        } else {
            21.0
        }),
        if sel { style::BG } else { TEXT },
    );
    style::focus_outline(ui, &response, rect, 4);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_have_ten_keys_per_row_and_no_duplicates_within_a_layer() {
        for layer in [LOWER, UPPER, SYMBOLS] {
            let mut all: Vec<char> = Vec::new();
            for row in layer {
                assert_eq!(row.chars().count(), 10, "{row}");
                all.extend(row.chars());
            }
            let mut dedup = all.clone();
            dedup.sort_unstable();
            dedup.dedup();
            // The digit row repeats in LOWER/UPPER only across layers, not within one.
            assert_eq!(dedup.len(), all.len(), "{layer:?}");
        }
    }

    fn snapshot() -> WifiSnapshot {
        use nexus_platform::nm::Security;
        let net = |ssid: &str, strength, security, active, known| WifiNetwork {
            ssid: ssid.into(),
            strength,
            security,
            frequency: 5180,
            active,
            known,
        };
        WifiSnapshot {
            available: true,
            enabled: true,
            networks: vec![
                net("Home", 80, Security::Psk, true, true),
                net("Cafe Guest", 55, Security::Open, false, false),
                net("Neighbour", 30, Security::Sae, false, false),
            ],
            generation: 1,
            ..Default::default()
        }
    }

    #[test]
    fn connected_mesh_details_expose_association_and_saved_reconnect() {
        use egui_kittest::kittest::Queryable;
        let mut wifi = snapshot();
        wifi.link = Some(nexus_platform::nm::WifiLink {
            bssid: "aa:bb:cc:dd:ee:ff".into(),
            strength: Some(30),
            frequency: Some(2412),
            ipv4: vec!["192.168.1.25/24".into()],
            gateway: Some("192.168.1.1".into()),
            bssid_locked: Some(true),
            ..Default::default()
        });
        let mut panel = WifiPanel {
            stage: Stage::Options {
                ssid: "Home".into(),
            },
            ..Default::default()
        };
        let out = std::cell::RefCell::new(Vec::new());
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(1280.0, 800.0))
            .with_context_setup(crate::theme::apply)
            .build_ui(|ui| {
                if let WifiOut::Command(command) = panel.show(ui, &wifi) {
                    out.borrow_mut().push(command);
                }
            });
        h.run_steps(3);
        h.get_by_label("Access point: aa:bb:cc:dd:ee:ff");
        h.get_by_label("Current signal: 30% · 2412 MHz");
        h.get_by_label_contains("Saved connection is locked to one access point");
        h.get_by_label("Reconnect Wi-Fi").click();
        h.run_steps(2);
        drop(h);
        assert!(out.into_inner().contains(&WifiCommand::Connect {
            ssid: "Home".into(),
            password: None
        }));
    }

    fn save(h: &mut egui_kittest::Harness<'_>, name: &str) {
        if let Ok(dir) = std::env::var("NEXUSOS_SHOT_DIR")
            && let Ok(img) = h.render()
        {
            let _ = img.save(std::path::Path::new(&dir).join(name));
        }
    }

    #[test]
    fn new_secured_network_asks_for_a_password_and_connects_with_it() {
        let wifi = snapshot();
        let mut panel = WifiPanel::default();
        let out = std::cell::RefCell::new(Vec::new());
        {
            let mut h = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1280.0, 800.0))
                .with_context_setup(crate::theme::apply)
                .allow_missing_glyphs()
                .build_ui(|ui| {
                    if let WifiOut::Command(c) = panel.show(ui, &wifi) {
                        out.borrow_mut().push(c);
                    }
                });
            h.run_steps(3);
            save(&mut h, "wifi-list.png");
            use egui_kittest::kittest::Queryable;
            h.get_by_label("Neighbour").click();
            h.run_steps(3);
            // Shift, then type "Pw", back to lower case, then "12345678".
            h.get_by_label("⇧ ABC").click();
            h.run_steps(2);
            h.get_by_label("P").click();
            h.run_steps(2);
            h.get_by_label("abc").click();
            h.run_steps(2);
            for c in "w1234567".chars() {
                h.get_by_label(&c.to_string()).click();
                h.run_steps(2);
            }
            h.get_by_label("Show").click();
            h.run_steps(2);
            save(&mut h, "wifi-password.png");
            h.get_by_label("Connect").click();
            h.run_steps(2);
        }
        let out = out.into_inner();
        assert!(
            out.iter().any(|c| *c
                == WifiCommand::Connect {
                    ssid: "Neighbour".into(),
                    password: Some("Pw1234567".into()),
                }),
            "{out:?}"
        );
    }

    #[test]
    fn signal_bars() {
        assert_eq!(bars(10), 1);
        assert_eq!(bars(60), 3);
        assert_eq!(bars(100), 4);
    }
}
