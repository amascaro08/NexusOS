// NexusOS — GPL-3.0-only.
//! Session-local bounded events from existing observations; no polling or uploads.
use std::collections::VecDeque;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Capture,
    Connection,
    Battery,
    Update,
    /// Friends coming online (opt-in: not in the default enabled set).
    Social,
}
impl Category {
    pub const ALL: [Self; 5] = [
        Self::Capture,
        Self::Connection,
        Self::Battery,
        Self::Update,
        Self::Social,
    ];
    pub fn bit(self) -> u8 {
        match self {
            Self::Capture => 1,
            Self::Connection => 2,
            Self::Battery => 4,
            Self::Update => 8,
            Self::Social => 16,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Capture => "Capture",
            Self::Connection => "Connection",
            Self::Battery => "Battery",
            Self::Update => "Update",
            Self::Social => "Friends online",
        }
    }
}
#[derive(Clone, Debug)]
pub struct Notice {
    pub category: Category,
    pub text: String,
    pub time: String,
}
#[derive(Default)]
pub struct Centre {
    pub history: VecDeque<Notice>,
    toast: Option<(Category, String, f64)>,
    disabled: u8,
    last: Option<(Category, String, f64)>,
    active: bool,
    connected: bool,
    battery_level: u8,
}
impl Centre {
    pub fn configure(&mut self, enabled: u8) {
        self.disabled = !enabled & 31;
        if self
            .toast
            .as_ref()
            .is_some_and(|(category, _, _)| self.disabled & category.bit() != 0)
        {
            self.toast = None;
        }
    }
    pub fn push(
        &mut self,
        category: Category,
        text: impl Into<String>,
        now: f64,
        dnd: bool,
        suppress: bool,
    ) {
        let text = text.into();
        if category != Category::Capture
            && self
                .last
                .as_ref()
                .is_some_and(|(c, t, at)| *c == category && *t == text && now - at < 10.0)
        {
            return;
        }
        if self.history.len() == 64 {
            self.history.pop_front();
        }
        self.history.push_back(Notice {
            category,
            text: text.clone(),
            time: chrono::Local::now().format("%H:%M").to_string(),
        });
        self.last = Some((category, text.clone(), now));
        if !dnd && !suppress && self.disabled & category.bit() == 0 {
            self.toast = Some((category, text, now + 4.0));
        }
    }
    pub fn observe(
        &mut self,
        active: bool,
        connected: bool,
        battery: Option<&nexus_platform::power::BatteryStatus>,
        now: f64,
        dnd: bool,
    ) {
        if connected && !self.connected {
            self.push(Category::Connection, "Stream connected", now, dnd, true);
        }
        if active && self.active && self.connected && !connected {
            self.push(
                Category::Connection,
                "Stream interrupted; open the guide for connection status",
                now,
                dnd,
                true,
            );
        }
        if !active && self.active {
            self.push(Category::Connection, "Stream closed", now, dnd, false);
        }
        self.active = active;
        self.connected = connected;
        if let Some(b) = battery {
            if b.charging() || b.percent > 25 {
                self.battery_level = 0;
            } else {
                let level = if b.percent <= 5 {
                    3
                } else if b.percent <= 10 {
                    2
                } else if b.percent <= 20 {
                    1
                } else {
                    0
                };
                if level > self.battery_level {
                    self.battery_level = level;
                    self.push(
                        Category::Battery,
                        match level {
                            3 => "Battery at 5% or less — connect power soon",
                            2 => "Battery at 10% or less",
                            _ => "Battery at 20% or less",
                        },
                        now,
                        dnd,
                        false,
                    );
                }
            }
        }
    }
    pub fn clear(&mut self) {
        self.history.clear();
        self.toast = None;
    }
    pub fn paint(&mut self, ctx: &egui::Context, now: f64, dnd: bool) {
        if dnd {
            self.toast = None;
            return;
        }
        let Some((_, text, until)) = self.toast.clone() else {
            return;
        };
        if now >= until {
            self.toast = None;
            return;
        }
        egui::Area::new(egui::Id::unique("nexus-notification-toast"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-24.0, 24.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(360.0);
                    ui.label(text);
                });
            });
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((until - now).max(0.01)));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn category_preferences_suppress_only_toasts_and_clear_disabled_visible_toasts() {
        let mut c = Centre::default();
        c.configure(Category::Battery.bit());
        c.push(Category::Capture, "Saved", 0.0, false, false);
        assert!(c.toast.is_none());
        assert_eq!(c.history.len(), 1);
        c.push(Category::Battery, "Low", 1.0, false, false);
        assert!(c.toast.is_some());
        c.configure(0);
        assert!(c.toast.is_none());
        assert_eq!(c.history.len(), 2);
        c.configure(15);
        c.push(Category::Capture, "Saved", 2.0, false, false);
        assert!(c.toast.is_some());
    }

    #[test]
    fn bounded_deduplicated_and_do_not_disturb_retains_history() {
        let mut c = Centre::default();
        c.push(Category::Connection, "Saved", 0.0, true, false);
        assert!(c.toast.is_none());
        c.push(Category::Connection, "Saved", 1.0, false, false);
        assert_eq!(c.history.len(), 1);
        for i in 1..100 {
            c.push(
                Category::Connection,
                "Saved",
                f64::from(i) * 11.0,
                true,
                false,
            );
        }
        assert_eq!(c.history.len(), 64);
        c.clear();
        assert!(c.history.is_empty());
    }
    #[test]
    fn connection_edges_are_observed_once_and_gameplay_suppresses_toasts() {
        let mut c = Centre::default();
        for _ in 0..5 {
            c.observe(true, true, None, 0.0, false);
        }
        assert_eq!(c.history.len(), 1);
        assert!(c.toast.is_none());
        c.observe(true, false, None, 1.0, false);
        assert_eq!(c.history.len(), 2);
        c.observe(false, false, None, 2.0, false);
        assert_eq!(c.history.len(), 3);
    }
    #[test]
    fn battery_hysteresis_and_ac_rearm() {
        use nexus_platform::power::{BatteryStatus, ChargeState};
        let mut c = Centre::default();
        let mut b = BatteryStatus {
            percent: 20,
            state: ChargeState::Discharging,
            power_watts: None,
            ac_online: Some(false),
            remaining_energy_wh: None,
        };
        for percent in [20, 19, 21, 20, 10, 11, 10, 5] {
            b.percent = percent;
            c.observe(false, false, Some(&b), 0.0, false);
        }
        assert_eq!(c.history.len(), 3);
        b.ac_online = Some(true);
        c.observe(false, false, Some(&b), 20.0, false);
        b.ac_online = Some(false);
        c.observe(false, false, Some(&b), 21.0, false);
        assert_eq!(c.history.len(), 4);
    }
}
