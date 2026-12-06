//! The NexusOS guide: a side panel opened over a running stream with the Xbox button
//! (or View+Menu). While it is open no controller input reaches the console.

use egui::{Align2, Color32, CornerRadius, Rect, Ui, pos2, vec2};

use super::style::{self, TEXT, TEXT_DIM};
use crate::state::{AppSettings, StreamSnapshot};
use crate::ui::icons::Icon;
use nexus_platform::status::StatusSnapshot;

#[derive(Debug, Clone, PartialEq)]
pub enum GuideAction {
    Resume,
    Home,
    Disconnect,
    SendXboxButton,
    ToggleDiagnostics,
    MarkStutter,
    Screenshot,
    Captures,
    Notifications,
    /// Social: friends and achievements (opens the dashboard; the stream keeps running).
    Social,
    SetVolume(f32),
    SetBrightness(f32),
    ConfirmRefresh,
    RestoreRefresh,
    SetPowerProfile(String),
    CycleStreamProfile,
    OpenSettings,
    /// NexusOS session only: hand Gaming Mode over to Steam.
    SwitchToSteam,
    /// NexusOS session only: switch to Bazzite's Desktop Mode.
    SwitchToDesktop,
    Exit,
}

/// Whether NexusOS runs as the Gaming Mode session (set by `nexusos-session`).
pub fn in_nexus_session() -> bool {
    std::env::var_os("NEXUSOS_SESSION").is_some()
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum GuidePage {
    #[default]
    Game,
    QuickSettings,
    Network,
    Friends,
}

/// What the guide's Friends page shows, prepared by the shell each frame (a few
/// cloned items; the social controller owns the data).
#[derive(Debug, Clone, Default)]
pub struct GuideSocial {
    pub enabled: bool,
    /// Online friends: gamertag and presence.
    pub online: Vec<(String, String)>,
    /// The streamed cloud game, when linked to an Xbox title: its name and progress.
    pub game: Option<(String, nexus_xbox::social::TitleProgress)>,
    /// That game's achievements (unlocked newest first).
    pub achievements: Vec<nexus_xbox::social::Achievement>,
}

#[derive(Debug, Default)]
pub struct Guide {
    /// Set by the shell before [`Guide::show`].
    pub social: GuideSocial,
    opened_frame: Option<u64>,
    volume: Option<f32>,
    brightness: Option<f32>,
    /// Open on the quick settings (Armoury Crate) instead of the first item.
    quick: bool,
    page: GuidePage,
    marker_notice: bool,
    network_check: crate::network_check::NetworkCheck,
}

impl Guide {
    pub fn on_open(&mut self) {
        self.opened_frame = None;
        self.page = if self.quick {
            GuidePage::QuickSettings
        } else {
            GuidePage::Game
        };
        self.marker_notice = false;
        self.network_check = Default::default();
        self.volume = None;
        self.brightness = None;
    }

    /// The next open focuses the quick settings (volume, brightness, performance).
    /// Whether the Friends page is showing (the shell then asks for its data).
    pub fn on_friends_page(&self) -> bool {
        self.page == GuidePage::Friends
    }

    pub fn focus_quick_settings(&mut self) {
        self.quick = true;
        self.opened_frame = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        stream: Option<&StreamSnapshot>,
        platform: Option<&StatusSnapshot>,
        settings: &AppSettings,
        gamertag: &str,
        clock: &str,
    ) -> Option<GuideAction> {
        let mut action = None;
        let area = ui.max_rect();
        ui.painter()
            .rect_filled(area, 0.0, Color32::from_black_alpha(150));
        let panel = Rect::from_min_size(area.min, vec2(460.0, area.height()));
        let shadow = egui::epaint::Shadow {
            offset: [8, 0],
            blur: 40,
            spread: 0,
            color: Color32::from_black_alpha(160),
        };
        ui.painter().add(shadow.as_shape(panel, CornerRadius::ZERO));
        ui.painter()
            .rect_filled(panel, 0.0, Color32::from_rgb(0x12, 0x15, 0x14));
        crate::ui::widgets::vertical_gradient(
            ui,
            Rect::from_min_size(panel.min, vec2(panel.width(), 180.0)),
            style::GREEN.gamma_multiply(0.22),
            Color32::TRANSPARENT,
        );
        ui.painter().line_segment(
            [panel.right_top(), panel.right_bottom()],
            egui::Stroke::new(1.0, style::BORDER_HOT),
        );

        // Header.
        let mut y = panel.top() + 28.0;
        style::avatar_placeholder(ui, pos2(panel.left() + 44.0, y + 18.0), 20.0, gamertag);
        ui.painter().text(
            pos2(panel.left() + 76.0, y + 8.0),
            Align2::LEFT_CENTER,
            if gamertag.is_empty() {
                "NexusOS"
            } else {
                gamertag
            },
            style::bold(19.0),
            TEXT,
        );
        let mut status = clock.to_owned();
        if let Some(p) = platform {
            if let Some(b) = &p.battery {
                status.push_str(&format!(
                    " · {}%{}",
                    b.percent,
                    if b.charging() { " charging" } else { "" }
                ));
            }
            if let Some(n) = &p.network {
                status.push_str(&format!(
                    " · {}",
                    if !n.connected {
                        "Offline".to_owned()
                    } else if let Some(s) = n.signal_percent {
                        format!("Wi-Fi {s}%")
                    } else {
                        "Connected".to_owned()
                    }
                ));
            }
        }
        ui.painter().text(
            pos2(panel.left() + 76.0, y + 30.0),
            Align2::LEFT_CENTER,
            status,
            style::font(12.0),
            TEXT_DIM,
        );
        y += 70.0;
        let caption = match stream {
            Some(stream) => format!(
                "{} · {}",
                if stream.is_pc {
                    "PC streaming"
                } else if stream.is_home {
                    "Remote Play"
                } else {
                    "Cloud Gaming"
                },
                if stream.title_name.is_empty() {
                    "Streaming"
                } else {
                    &stream.title_name
                }
            ),
            None => "NexusOS guide".to_owned(),
        };
        crate::ui::widgets::paint_wrapped(
            ui,
            pos2(panel.left() + 24.0, y - 8.0),
            &caption,
            style::font(14.0),
            TEXT_DIM,
            panel.width() - 48.0,
            2,
        );
        y += 38.0;

        let content = Rect::from_min_max(
            pos2(panel.left() + 24.0, y),
            pos2(panel.right() - 24.0, panel.bottom() - 50.0),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        egui::ScrollArea::vertical()
            .id_salt(style::id("guide"))
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                let w = content.width() - 8.0;
                // Segmented page switcher.
                let pages = [(GuidePage::Game, "Game"), (GuidePage::QuickSettings, "Quick settings"), (GuidePage::Network, "Network"), (GuidePage::Friends, "Friends")];
                let seg_h = 40.0;
                let (bar, _) = ui.allocate_exact_size(vec2(w, seg_h + 8.0), egui::Sense::hover());
                ui.painter().rect(
                    bar,
                    CornerRadius::same(12),
                    style::SURFACE,
                    egui::Stroke::new(1.0, style::BORDER_HOT),
                    egui::StrokeKind::Inside,
                );
                let seg_w = (bar.width() - 8.0) / pages.len() as f32;
                for (i, (page, label)) in pages.into_iter().enumerate() {
                    let r = Rect::from_min_size(
                        bar.min + vec2(4.0 + i as f32 * seg_w, 4.0),
                        vec2(seg_w, seg_h),
                    );
                    let resp = ui.interact(r, style::id(&format!("guide-page-{label}")), egui::Sense::click());
                    let name = label.to_owned();
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
                    crate::ui::focus_nav::register(ui, &resp);
                    let current = self.page == page;
                    let hot = resp.has_focus() || resp.hovered();
                    if current {
                        ui.painter().rect_filled(r, CornerRadius::same(9), style::GREEN);
                    } else if hot {
                        ui.painter().rect_filled(r, CornerRadius::same(9), style::SURFACE_HOT);
                    }
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        label,
                        style::semibold(13.0),
                        if current || hot { TEXT } else { TEXT_DIM },
                    );
                    style::focus_outline(ui, &resp, r, 9);
                    if resp.clicked() && self.page != page {
                        self.page = page;
                        self.opened_frame = None;
                        self.quick = page == GuidePage::QuickSettings;
                    }
                }
                if self.marker_notice {
                    ui.label(egui::RichText::new("Stutter marked. Your report is ready after you end the stream.").color(style::GREEN_BRIGHT).size(14.0));
                }
                let mut first = None;
                let mut row = |ui: &mut Ui,
                               icon: Icon,
                               label: &str,
                               a: GuideAction,
                               action: &mut Option<GuideAction>| {
                    let r = row_button(ui, w, icon, label);
                    if first.is_none() {
                        first = Some(r.id);
                    }
                    if r.clicked() {
                        *action = Some(a);
                    }
                };
                let streaming = stream.is_some();
                if streaming {
                    row(
                        ui,
                        Icon::Play,
                        "Return to game",
                        GuideAction::Resume,
                        &mut action,
                    );
                    row(
                        ui,
                        Icon::Home,
                        "Home (keep streaming)",
                        GuideAction::Home,
                        &mut action,
                    );
                } else {
                    // B closes the guide; no separate "Close" entry.
                    row(ui, Icon::Home, "Home", GuideAction::Home, &mut action);
                }
                if let Some(platform) = platform {
                    if platform.refresh.preview {
                        ui.label("Display refresh preview: confirm within 15 seconds or the previous mode returns.");
                        row(ui, Icon::Check, "Keep refresh for this session", GuideAction::ConfirmRefresh, &mut action);
                    }
                    if platform.refresh.guard_active {
                        row(ui, Icon::Refresh, "Restore previous refresh", GuideAction::RestoreRefresh, &mut action);
                    }
                }
                if self.page == GuidePage::Game {
                if streaming && !stream.is_some_and(|s| s.is_pc) && settings.guide_button != "console" {
                    row(
                        ui,
                        Icon::Gamepad,
                        "Press Xbox button on console",
                        GuideAction::SendXboxButton,
                        &mut action,
                    );
                }
                if streaming {
                    row(
                        ui,
                        Icon::Gauge,
                        if stream.is_some_and(|s| s.hud_enabled) {
                            "Hide streaming diagnostics"
                        } else {
                            "Show streaming diagnostics"
                        },
                        GuideAction::ToggleDiagnostics,
                        &mut action,
                    );
                }
                if stream.is_some_and(|s| s.connected() && s.video_frame_serial > 0) {
                    row(ui, Icon::Camera, "Take screenshot", GuideAction::Screenshot, &mut action);
                }
                if settings.social_enabled {
                    row(ui, Icon::Users, "Friends & achievements", GuideAction::Social, &mut action);
                }
                row(ui, Icon::Camera, "Capture gallery", GuideAction::Captures, &mut action);
                row(ui, Icon::Bell, "Notifications", GuideAction::Notifications, &mut action);
                if streaming && !stream.is_some_and(|s| s.is_pc) {
                    row(
                        ui,
                        Icon::Gauge,
                        "Mark a stutter",
                        GuideAction::MarkStutter,
                        &mut action,
                    );
                }
                }
                if self.page == GuidePage::QuickSettings && !stream.is_some_and(|s| s.is_pc) {
                let profile = crate::profiles::StreamProfile::from_id(&settings.stream_profile);
                row(
                    ui,
                    Icon::Monitor,
                    &format!("Stream quality: {}", profile.label()),
                    GuideAction::CycleStreamProfile,
                    &mut action,
                );

                }
                let mut quick_first = None;
                if self.page == GuidePage::QuickSettings {
                if let Some(p) = platform {
                    ui.add_space(6.0);
                    if let Some(v) = p.volume {
                        let value = self.volume.get_or_insert(v.level);
                        let (r, new) = slider(ui, w, "Volume", value);
                        quick_first.get_or_insert(r);
                        if let Some(new) = new {
                            action = Some(GuideAction::SetVolume(new));
                        }
                    }
                    if let Some(b) = &p.backlight {
                        let value = self.brightness.get_or_insert(b.fraction());
                        let (r, new) = slider(ui, w, "Brightness", value);
                        quick_first.get_or_insert(r);
                        if let Some(new) = new {
                            action = Some(GuideAction::SetBrightness(new));
                        }
                    }
                    if let Some(profiles) = &p.profiles {
                        let label = format!(
                            "Performance: {}",
                            nexus_platform::perf::profile_label(&profiles.active)
                        );
                        let r = row_button(ui, w, Icon::Sparkle, &label);
                        quick_first.get_or_insert(r.id);
                        if r.clicked() && !profiles.available.is_empty() {
                            let i = profiles
                                .available
                                .iter()
                                .position(|x| *x == profiles.active)
                                .map_or(0, |i| (i + 1) % profiles.available.len());
                            action =
                                Some(GuideAction::SetPowerProfile(profiles.available[i].clone()));
                        }
                    }
                }
                if platform.is_none() { ui.label(egui::RichText::new("Volume, brightness and performance controls appear when available on your device.").color(TEXT_DIM)); }
                }
                if self.page == GuidePage::Game {
                ui.add_space(6.0);
                if let Some(stream) = stream {
                    let stats = &stream.stats;
                    let net = if stats.round_trip_time_ms > 0.0 {
                        format!(
                            "{}×{} · {:.1} Mbps · RTT {:.0} ms · {} packets lost",
                            stats.negotiated_width,
                            stats.negotiated_height,
                            f64::from(stats.bitrate_kbps) / 1000.0,
                            stats.round_trip_time_ms,
                            stats.packets_lost
                        )
                    } else {
                        "Waiting for network statistics".to_owned()
                    };
                    ui.label(egui::RichText::new(net).color(TEXT_DIM).size(13.0));
                }
                ui.add_space(6.0);
                row(
                    ui,
                    Icon::Settings,
                    "Settings",
                    GuideAction::OpenSettings,
                    &mut action,
                );
                if streaming {
                    row(
                        ui,
                        Icon::Close,
                        "Disconnect",
                        GuideAction::Disconnect,
                        &mut action,
                    );
                }
                if in_nexus_session() {
                    row(
                        ui,
                        Icon::Gamepad,
                        "Switch to Steam",
                        GuideAction::SwitchToSteam,
                        &mut action,
                    );
                    row(
                        ui,
                        Icon::Monitor,
                        "Switch to Desktop",
                        GuideAction::SwitchToDesktop,
                        &mut action,
                    );
                } else {
                    row(
                        ui,
                        Icon::SignOut,
                        "Exit NexusOS",
                        GuideAction::Exit,
                        &mut action,
                    );
                }

                }
                if self.page == GuidePage::Friends {
                    let social = self.social.clone();
                    if !social.enabled {
                        ui.label(egui::RichText::new("Friends and achievements are off. Turn them on in Settings › Account.").color(TEXT_DIM).size(14.0));
                    } else {
                        if let Some((name, p)) = &social.game {
                            ui.label(egui::RichText::new(name).font(style::semibold(16.0)).color(TEXT));
                            ui.label(egui::RichText::new(format!(
                                "{} of {} achievements · {} / {} G",
                                p.current_achievements,
                                p.total_achievements,
                                super::social_view::thousands(p.current_gamerscore),
                                super::social_view::thousands(p.total_gamerscore)
                            )).color(TEXT_DIM).size(13.0));
                            let (bar, _) = ui.allocate_exact_size(vec2(w, 6.0), egui::Sense::hover());
                            super::social_view::progress_bar(ui, bar, p.progress_percent as f32 / 100.0);
                            let recent: Vec<_> = social.achievements.iter().filter(|a| a.unlocked).take(2).collect();
                            let next: Vec<_> = social.achievements.iter().filter(|a| !a.unlocked && !a.secret).take(3).collect();
                            for (heading, list) in [("Recently unlocked", recent), ("Up next", next)] {
                                if list.is_empty() { continue; }
                                ui.label(egui::RichText::new(heading.to_uppercase()).font(style::semibold(11.5)).color(style::GREEN_BRIGHT));
                                for a in list {
                                    ui.label(egui::RichText::new(format!("{} · {} G", a.name, a.gamerscore)).color(TEXT).size(14.0));
                                    if !a.description.is_empty() {
                                        ui.label(egui::RichText::new(&a.description).color(TEXT_DIM).size(12.5));
                                    }
                                }
                            }
                            ui.add_space(6.0);
                        }
                        ui.label(egui::RichText::new(format!("ONLINE NOW · {}", social.online.len())).font(style::semibold(11.5)).color(style::GREEN_BRIGHT));
                        if social.online.is_empty() {
                            ui.label(egui::RichText::new("None of your friends are online.").color(TEXT_DIM).size(13.5));
                        }
                        for (tag, presence) in social.online.iter().take(8) {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), egui::Sense::hover());
                                style::avatar_placeholder(ui, r.center(), 14.0, tag);
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new(tag).font(style::semibold(14.0)).color(TEXT));
                                    ui.label(egui::RichText::new(if presence.is_empty() { "Online" } else { presence.as_str() }).color(style::GREEN_BRIGHT).size(12.0));
                                });
                            });
                        }
                        ui.add_space(4.0);
                        row(ui, Icon::Users, "Open Social", GuideAction::Social, &mut action);
                    }
                }
                if self.page == GuidePage::Network {
                    use crate::network_check::State;
                    ui.heading("Streaming network check");
                    ui.label("Observes five fresh stream windows. Uses the current stream only; no download or extra traffic.");
                    if let Some(s) = stream {
                        let now = ui.input(|i| i.time);
                        self.network_check.observe(now, s);
                        let start = row_button(ui, w, Icon::Gauge, "Start network observation");
                        if start.clicked() { self.network_check.start(now, s); }
                        ui.label(match self.network_check.state {
                            State::Idle => "Connect to a stream with available measurements first.".into(),
                            State::Observing => format!("Observing: {}/5 fresh windows", self.network_check.samples),
                            State::Complete => "Observation complete. This is not a bandwidth-capacity or NAT test.".into(),
                            State::Interrupted => "Stream changed or measurements reset. Start a new observation.".into(),
                        });
                        let check = &self.network_check;
                        ui.label(format!("Packets observed: {} · missing sequence observations: {} · NACK feedback items: {}", check.packets, check.missing, check.nack_items));
                        ui.label(format!("Max packet assembly: {} · decoder queue omissions: {}", check.assembly_max_ms.map_or("not sampled".into(), |ms| format!("{ms:.1} ms")), check.decoder_drops));
                        if check.state == State::Complete && check.packets == 0 {
                            ui.label("No video packets were observed in this check. Link quality cannot be concluded from these windows.");
                        }
                        ui.label(if s.stats.round_trip_time_ms.is_finite() && s.stats.round_trip_time_ms > 0.0 {
                            format!("Transport RTT: {:.1} ms", s.stats.round_trip_time_ms)
                        } else { "Transport RTT: unavailable".into() });
                        if check.nack_items > 0 || check.missing > 0 {
                            ui.label("Packet recovery was observed. Compare a lower bitrate ceiling on the same network; these counters do not identify Wi-Fi as the cause.");
                        }
                        if check.decoder_drops > 0 {
                            ui.label("Local decoder queue pressure was also observed. A decode backlog alone does not establish network congestion.");
                        }
                    } else { ui.label("Connect to a stream first, then open this check."); }
                }
                let frame = ui.ctx().cumulative_frame_nr();
                if self.opened_frame.is_none() {
                    self.opened_frame = Some(frame);
                    let target = if std::mem::take(&mut self.quick) {
                        quick_first.or(first)
                    } else {
                        first
                    };
                    if let Some(id) = target {
                        ui.memory_mut(|m| m.request_focus(id));
                    }
                }
            });
        style::hints(
            ui,
            pos2(panel.right() - 20.0, panel.bottom() - 16.0),
            &[("A", "Select"), ("B", "Back"), ("CC", "Close")],
        );
        if ui.ctx().memory(|m| m.allows_interaction(ui.layer_id()))
            && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape))
            && action.is_none()
        {
            action = Some(GuideAction::Resume);
        }
        if action == Some(GuideAction::MarkStutter) {
            self.marker_notice = true;
        }
        action
    }
}

fn row_button(ui: &mut Ui, width: f32, icon: Icon, label: &str) -> egui::Response {
    let (rect, response) = style::target(ui, vec2(width, 48.0), label);
    let sel = response.has_focus() || response.hovered();
    let t = crate::theme::animate(ui.ctx(), response.id.with("s"), sel, 0.1);
    let fill = crate::ui::kit::mix(style::SURFACE, Color32::from_rgb(0xe8, 0xec, 0xea), t);
    let fg = if t > 0.5 { style::BG } else { TEXT };
    ui.painter().rect(
        rect,
        CornerRadius::same(style::RADIUS),
        fill,
        egui::Stroke::new(1.0, style::BORDER),
        egui::StrokeKind::Inside,
    );
    crate::ui::icons::paint(
        ui.painter(),
        Rect::from_center_size(
            pos2(rect.left() + 26.0, rect.center().y),
            egui::Vec2::splat(22.0),
        ),
        icon,
        fg,
    );
    ui.painter().text(
        pos2(rect.left() + 50.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        style::font(16.0),
        fg,
    );
    style::focus_outline(ui, &response, rect, style::RADIUS);
    response
}

/// A labelled 0–1 slider adjustable with Left/Right. Returns its id and the new value
/// once changed.
fn slider(ui: &mut Ui, width: f32, label: &str, value: &mut f32) -> (egui::Id, Option<f32>) {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 52.0), egui::Sense::click_and_drag());
    let lbl = label.to_owned();
    let v = *value;
    response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(v), lbl.clone()));
    crate::ui::focus_nav::register_adjustable(ui, &response);
    let mut changed = None;
    if response.has_focus() {
        let (l, r) = ui.ctx().input(|i| {
            (
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
            )
        });
        if l || r {
            *value = (*value + if r { 0.1 } else { -0.1 }).clamp(0.0, 1.0);
            changed = Some(*value);
        }
    }
    let track = Rect::from_min_max(
        pos2(rect.left() + 130.0, rect.center().y - 3.0),
        pos2(rect.right() - 50.0, rect.center().y + 3.0),
    );
    if let Some(p) = response.interact_pointer_pos()
        && (response.dragged() || response.clicked())
    {
        *value = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
        changed = Some(*value);
    }
    ui.painter()
        .rect_filled(rect, CornerRadius::same(style::RADIUS), style::TILE);
    ui.painter().text(
        pos2(rect.left() + 16.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        style::font(16.0),
        TEXT,
    );
    ui.painter().rect_filled(track, 3.0, style::TILE_HIGH);
    let filled = Rect::from_min_max(
        track.min,
        pos2(track.left() + track.width() * *value, track.max.y),
    );
    ui.painter().rect_filled(filled, 3.0, style::GREEN_BRIGHT);
    ui.painter()
        .circle_filled(pos2(filled.right(), track.center().y), 9.0, TEXT);
    ui.painter().text(
        pos2(rect.right() - 14.0, rect.center().y),
        Align2::RIGHT_CENTER,
        format!("{:.0}%", *value * 100.0),
        style::font(14.0),
        TEXT_DIM,
    );
    style::focus_outline(ui, &response, rect, style::RADIUS);
    (response.id, changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn capture_actions_require_recent_stream_state_and_are_controller_reachable() {
        let mut guide = Guide::default();
        guide.on_open();
        let stream = StreamSnapshot {
            active: true,
            lifecycle: nexus_proto::streaming_types::StreamLifecycleState::Connected,
            video_frame_serial: 1,
            ..Default::default()
        };
        let settings = AppSettings::default();
        let mut actions = Vec::new();
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(crate::theme::apply)
            .allow_missing_glyphs()
            .build_ui(|ui| {
                if let Some(action) =
                    guide.show(ui, Some(&stream), None, &settings, "Player", "12:34")
                {
                    actions.push(action);
                }
                crate::ui::focus_nav::end_frame(ui.ctx());
            });
        h.run_steps(3);
        h.get_by_label("Take screenshot").click_accesskit();
        h.run_steps(2);
        h.get_by_label("Capture gallery");
        h.get_by_label("Notifications");
        assert!(crate::ui::focus_nav::unreachable_by_controller(&h).is_empty());
        drop(h);
        assert!(actions.contains(&GuideAction::Screenshot));
    }

    #[test]
    fn guide_pages_keep_resume_and_mark_feedback_reachable() {
        let mut guide = Guide::default();
        guide.on_open();
        let stream = StreamSnapshot {
            active: true,
            is_home: true,
            title_name: "Living Room".into(),
            ..Default::default()
        };
        let settings = AppSettings::default();
        let mut actions = Vec::new();
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(crate::theme::apply)
            .allow_missing_glyphs()
            .build_ui(|ui| {
                if let Some(action) =
                    guide.show(ui, Some(&stream), None, &settings, "Player", "12:34")
                {
                    actions.push(action);
                }
                crate::ui::focus_nav::end_frame(ui.ctx());
            });
        h.run_steps(3);
        h.get_by_label("Return to game");
        h.get_by_label("Quick settings").click();
        h.run_steps(3);
        assert!(h.query_by_label("Mark a stutter").is_none());
        h.get_by_label(&format!(
            "Stream quality: {}",
            crate::profiles::StreamProfile::from_id(&settings.stream_profile).label()
        ));
        h.get_by_label("Return to game");
        assert!(crate::ui::focus_nav::unreachable_by_controller(&h).is_empty());
        if let Ok(dir) = std::env::var("NEXUSOS_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            h.render()
                .unwrap()
                .save(std::path::Path::new(&dir).join("guide-quick.png"))
                .unwrap();
        }
        h.get_by_label("Game").click();
        h.run_steps(3);
        h.get_by_label("Mark a stutter").click_accesskit();
        h.run_steps(2);
        h.get_by_label("Stutter marked. Your report is ready after you end the stream.");
        assert!(crate::ui::focus_nav::unreachable_by_controller(&h).is_empty());
        h.get_by_label("Network").click();
        h.run_steps(3);
        h.get_by_label("Start network observation");
        h.get_by_label("Return to game");
        assert!(crate::ui::focus_nav::unreachable_by_controller(&h).is_empty());
        drop(h);
        assert!(actions.contains(&GuideAction::MarkStutter));
        guide.focus_quick_settings();
        guide.on_open();
        assert_eq!(
            guide.page,
            GuidePage::QuickSettings,
            "Armoury Crate opens quick controls directly"
        );
    }

    #[test]
    fn friends_page_shows_game_progress_and_online_friends() {
        use nexus_xbox::social::{Achievement, TitleProgress};
        let mut guide = Guide::default();
        guide.on_open();
        guide.social = GuideSocial {
            enabled: true,
            online: vec![("AvaRacer".into(), "Playing Forza Horizon 5".into())],
            game: Some((
                "Forza Horizon 5".into(),
                TitleProgress {
                    current_achievements: 12,
                    total_achievements: 160,
                    progress_percent: 8,
                    ..Default::default()
                },
            )),
            achievements: vec![
                Achievement {
                    name: "Welcome to Mexico".into(),
                    unlocked: true,
                    gamerscore: 10,
                    ..Default::default()
                },
                Achievement {
                    name: "Road Trip".into(),
                    gamerscore: 30,
                    ..Default::default()
                },
                Achievement {
                    name: "Hidden one".into(),
                    secret: true,
                    ..Default::default()
                },
            ],
        };
        let stream = StreamSnapshot {
            active: true,
            title_name: "Forza Horizon 5".into(),
            ..Default::default()
        };
        let settings = AppSettings::default();
        let mut actions = Vec::new();
        {
            let mut h = Harness::builder()
                .with_size(vec2(1280.0, 720.0))
                .with_context_setup(crate::theme::apply)
                .allow_missing_glyphs()
                .build_ui(|ui| {
                    if let Some(action) =
                        guide.show(ui, Some(&stream), None, &settings, "Player", "12:34")
                    {
                        actions.push(action);
                    }
                    crate::ui::focus_nav::end_frame(ui.ctx());
                });
            h.run_steps(3);
            h.get_by_label("Friends").click();
            h.run_steps(3);
            h.get_by_label("Welcome to Mexico · 10 G");
            h.get_by_label("Road Trip · 30 G");
            assert!(
                h.query_by_label("Hidden one · 0 G").is_none(),
                "secret stays hidden"
            );
            h.get_by_label("AvaRacer");
            assert!(crate::ui::focus_nav::unreachable_by_controller(&h).is_empty());
            if let Ok(dir) = std::env::var("NEXUSOS_SHOT_DIR") {
                std::fs::create_dir_all(&dir).unwrap();
                h.render()
                    .unwrap()
                    .save(std::path::Path::new(&dir).join("guide-friends.png"))
                    .unwrap();
            }
            h.get_by_label("Open Social").click();
            h.run_steps(2);
        }
        assert!(guide.on_friends_page());
        assert!(actions.contains(&GuideAction::Social));
    }
}
