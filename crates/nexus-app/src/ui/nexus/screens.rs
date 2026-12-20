//! The dashboard screens. Each lays out into the content area below the top bar and
//! pushes [`DashAction`]s.

use egui::{Align2, Color32, CornerRadius, Rect, Ui, Vec2, pos2, vec2};
use nexus_proto::models::LibraryCard;

use super::style::{self, TEXT, TEXT_DIM};
use super::tiles::{empty_card, game_tile, rail};
use super::{DashAction, DashCtx, Dashboard, Tab};
use crate::library::{SHELF_MRU, SHELF_RECENTLY_ADDED};
use crate::profiles::StreamProfile;
use crate::ui::icons::Icon;
use crate::user_data::jump_back_in;
use nexus_platform::status::PlatformCommand;

const TILE: f32 = 150.0;
const BIG_TILE: f32 = 230.0;

/// Common page scaffolding: left padding and a vertical scroll area.
pub(super) fn page(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    let height = (ui.available_height() - 48.0).max(100.0);
    egui::ScrollArea::vertical()
        .id_salt(style::id(id))
        .max_height(height)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(style::PAD);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width() - style::PAD + 20.0);
                    ui.spacing_mut().item_spacing.y = 10.0;
                    add(ui);
                    ui.add_space(80.0);
                });
            });
        });
}

/// A rail of game tiles. A opens details (or plays, when `play_on_a`).
#[allow(clippy::too_many_arguments)]
fn game_rail(
    ui: &mut Ui,
    dash: &mut Dashboard,
    cx: &DashCtx<'_>,
    id: &str,
    cards: &[&LibraryCard],
    first_big: bool,
    play_on_a: bool,
    actions: &mut Vec<DashAction>,
) {
    let height = if first_big {
        BIG_TILE + 40.0
    } else {
        TILE + 40.0
    };
    rail(ui, id, height, |ui| {
        for (i, card) in cards.iter().enumerate() {
            let size = if first_big && i == 0 { BIG_TILE } else { TILE };
            let (out, response) = game_tile(
                ui,
                card,
                size,
                cx.artwork,
                cx.user.is_favorite(&card.title_id),
            );
            if out.focused {
                dash.note_selected(card);
                if ui.input(|i| i.key_pressed(egui::Key::X)) || x_pressed(ui) {
                    actions.push(DashAction::ToggleFavorite(card.title_id.clone()));
                }
            }
            if out.activated {
                if play_on_a {
                    actions.push(DashAction::Play((*card).clone()));
                } else {
                    dash.open_details(ui.ctx(), &card.title_id);
                }
            }
            let _ = response;
        }
    });
}

/// The controller X button arrives as a synthetic key from the shell (F13).
fn x_pressed(ui: &Ui) -> bool {
    ui.input(|i| i.key_pressed(egui::Key::F13))
}

fn status_line(ui: &mut Ui, text: &str, color: Color32) {
    ui.label(egui::RichText::new(text).color(color).size(15.0));
}

fn continue_playing(ui: &mut Ui, cx: &DashCtx<'_>, actions: &mut Vec<DashAction>) {
    if cx.wake_pending {
        info(
            ui,
            "Waiting to reconnect after wake. You can cancel or choose a different game.",
        );
        if row_button(ui, "Cancel wake reconnection", Icon::Close).clicked() {
            actions.push(DashAction::CancelResumeWake);
        }
    }
    if !cx.settings.smart_resume || cx.gaming_active {
        return;
    }
    if let Some(record) = &cx.resume.record
        && record.source.available_to(
            if cx.authenticated {
                cx.resume_owner
            } else {
                None
            },
            cx.settings.pc_streaming_enabled,
        )
    {
        style::heading(ui, "Continue Playing");
        info(ui, record.source.provider());
        if row_button(
            ui,
            &format!("Continue: {}", record.source.label()),
            Icon::Play,
        )
        .clicked()
        {
            actions.push(DashAction::ReviewResume);
        }
    }
}

// ----------------------------------------------------------------------------- home

pub fn home(ui: &mut Ui, dash: &mut Dashboard, cx: &DashCtx<'_>, actions: &mut Vec<DashAction>) {
    if !cx.authenticated {
        page(ui, "offline-home", |ui| {
            continue_playing(ui, cx, actions);
            ui.heading("NexusOS offline");
            info(
                ui,
                "Local library and system settings are available without a Microsoft sign-in. Xbox streaming still requires your authenticated account.",
            );
            if row_button(ui, "Installed Steam apps", Icon::Library).clicked() {
                dash.set_tab(ui.ctx(), Tab::Library);
            }
            if row_button(ui, "System settings", Icon::Settings).clicked() {
                dash.set_tab(ui.ctx(), Tab::Settings);
            }
            if row_button(ui, "Sign in with Microsoft", Icon::External).clicked() {
                actions.push(DashAction::SignIn);
            }
        });
        return;
    }
    let lib = cx.library;
    page(ui, "home", |ui| {
        ui.add_space(4.0);
        home_hero(ui, dash, cx, actions);
        if cx.unclean_exit {
            unclean_exit_card(ui, actions);
        }
        continue_playing(ui, cx, actions);
        pending_connection(ui, dash, cx, actions);
        {
            // Social data is requested whether or not the friends rail is shown: game
            // pages and the guide use it too (rate-limited).
            let now = ui.input(|i| i.time);
            super::social_view::request(dash, cx, now, actions);
        }
        use crate::home_layout::Section;
        for section in
            crate::home_layout::visible(&cx.settings.home_order, &cx.settings.home_hidden)
        {
            match section {
                Section::JumpBackIn => {
                    style::heading(ui, "Jump back in");
                    let recent =
                        jump_back_in(cx.user, lib.shelf_items(SHELF_MRU), &lib.all_items, 8);
                    if recent.is_empty() {
                        if lib.is_loading {
                            empty_card(ui, vec2(BIG_TILE * 2.0, 110.0), "Loading your games…");
                        } else if !lib.last_error.is_empty() {
                            empty_card(
                                ui,
                                vec2(BIG_TILE * 2.0, 110.0),
                                "Couldn't load the cloud catalogue. Check your connection; NexusOS will retry.",
                            );
                            catalogue_recovery(ui, dash, cx, actions);
                        } else {
                            empty_card(
                                ui,
                                vec2(BIG_TILE * 2.0, 110.0),
                                "Games you play appear here. Browse Cloud Gaming to get started.",
                            );
                        }
                    } else {
                        game_rail(ui, dash, cx, "home-jump", &recent, true, true, actions);
                    }
                }
                Section::FriendsOnline => {
                    super::social_view::friends_online_rail(ui, dash, cx, actions)
                }
                Section::Favourites => {
                    let favs: Vec<&LibraryCard> = lib
                        .all_items
                        .iter()
                        .filter(|c| cx.user.is_favorite(&c.title_id))
                        .collect();
                    if !favs.is_empty() {
                        style::heading(ui, "Favourites");
                        game_rail(ui, dash, cx, "home-favs", &favs, false, false, actions);
                    }
                }
                Section::RecentlyAdded => {
                    let added: Vec<&LibraryCard> = lib
                        .shelf_items(SHELF_RECENTLY_ADDED)
                        .iter()
                        .take(20)
                        .collect();
                    if !added.is_empty() {
                        style::heading(ui, "Recently added to Cloud Gaming");
                        game_rail(ui, dash, cx, "home-added", &added, false, false, actions);
                    }
                }
            }
        }
    });
    hints(
        ui,
        &[
            ("A", "Select"),
            ("X", "Favourite"),
            ("Y", "Search"),
            ("≡", "Settings"),
        ],
    );
}

/// Shown once after a run that did not shut down normally.
fn unclean_exit_card(ui: &mut Ui, actions: &mut Vec<DashAction>) {
    let width = ui.available_width().min(860.0);
    egui::Frame::new()
        .fill(style::WARN.gamma_multiply(0.12))
        .stroke(egui::Stroke::new(1.0, style::WARN.gamma_multiply(0.6)))
        .corner_radius(CornerRadius::same(style::RADIUS))
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(width - 32.0);
            ui.horizontal(|ui| {
                crate::ui::icons::paint(
                    ui.painter(),
                    Rect::from_min_size(ui.cursor().min + vec2(0.0, 2.0), Vec2::splat(22.0)),
                    Icon::Info,
                    style::WARN,
                );
                ui.add_space(30.0);
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("NexusOS didn't close normally last time")
                            .font(style::semibold(16.5))
                            .color(TEXT),
                    );
                    ui.label(
                        egui::RichText::new(
                            "If something went wrong, saving logs now keeps the details. Nothing is sent anywhere.",
                        )
                        .font(style::font(13.5))
                        .color(style::dim()),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        if style::button(ui, "Save logs", Some(Icon::Download), false, 40.0)
                            .clicked()
                        {
                            actions.push(DashAction::ExportDiagnostics);
                            actions.push(DashAction::DismissUncleanExit);
                        }
                        if style::button(ui, "Dismiss", Some(Icon::Close), false, 40.0).clicked() {
                            actions.push(DashAction::DismissUncleanExit);
                        }
                    });
                });
            });
        });
    ui.add_space(6.0);
}

/// "Good evening" plus the one or two things most likely wanted next: return to the
/// running game, or play on the console used last; and browsing cloud games.
fn home_hero(ui: &mut Ui, dash: &mut Dashboard, cx: &DashCtx<'_>, actions: &mut Vec<DashAction>) {
    use chrono::Timelike as _;
    let hour = chrono::Local::now().hour();
    let greeting = match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    };
    let name = cx
        .consoles
        .profile
        .as_ref()
        .map(|p| p.gamertag.as_str())
        .filter(|g| !g.is_empty());
    let title = match name {
        Some(n) => format!("{greeting}, {n}"),
        None => greeting.to_owned(),
    };
    let quick = if cx.stream_minimised {
        None
    } else {
        quick_console(cx.user, cx.consoles)
    };
    let subtitle = if cx.stream_minimised {
        format!(
            "{} is still running in the background.",
            if cx.stream.title_name.is_empty() {
                "Your game"
            } else {
                &cx.stream.title_name
            }
        )
    } else if let Some(q) = &quick {
        if q.wake {
            format!("{} is asleep. It wakes up when you press Play.", q.name)
        } else {
            format!("{} is ready for Remote Play.", q.name)
        }
    } else {
        "Pick up a game from the cloud, or connect to your Xbox.".to_owned()
    };
    let last = if cx.stream_minimised {
        None
    } else {
        last_played(cx)
    };
    ui.label(
        egui::RichText::new(title)
            .font(style::bold(style::TITLE + 4.0))
            .color(TEXT),
    );
    if last.is_none() {
        ui.label(
            egui::RichText::new(subtitle)
                .font(style::font(style::BODY))
                .color(style::dim()),
        );
    }
    ui.add_space(12.0);
    if let Some(last) = &last {
        resume_card(ui, dash, cx, last, quick.as_ref(), actions);
        ui.add_space(14.0);
        return;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        if cx.stream_minimised {
            let r = style::button(
                ui,
                &format!(
                    "Return to {}",
                    if cx.stream.title_name.is_empty() {
                        "game"
                    } else {
                        &cx.stream.title_name
                    }
                ),
                Some(Icon::Play),
                true,
                56.0,
            );
            if r.clicked() {
                actions.push(DashAction::ResumeStream);
            }
        } else if let Some(quick) = &quick {
            let waking = cx.consoles.waking.as_deref() == Some(quick.server_id.as_str())
                || dash.pending_connect.as_deref() == Some(quick.server_id.as_str());
            let (label, icon) = if waking {
                (format!("Waking {}…", quick.name), Icon::Clock)
            } else if quick.wake {
                (format!("Wake & play on {}", quick.name), Icon::Sparkle)
            } else {
                (format!("Play on {}", quick.name), Icon::Gamepad)
            };
            let r = ui
                .add_enabled_ui(!waking, |ui| {
                    style::button(ui, &label, Some(icon), true, 56.0)
                })
                .inner;
            if r.gained_focus() && !quick.wake {
                actions.push(DashAction::PrewarmRemotePlay);
            }
            if r.clicked() {
                actions.push(if quick.wake {
                    DashAction::WakeAndConnect(quick.server_id.clone())
                } else {
                    DashAction::ConnectConsole {
                        server_id: quick.server_id.clone(),
                        name: quick.name.clone(),
                    }
                });
            }
        } else if style::button(ui, "Play on my Xbox", Some(Icon::Gamepad), true, 56.0).clicked() {
            dash.set_tab(ui.ctx(), Tab::MyXbox);
        }
        if style::button(ui, "Browse cloud games", Some(Icon::Cloud), false, 56.0).clicked() {
            dash.set_tab(ui.ctx(), Tab::Cloud);
        }
    });
    ui.add_space(14.0);
}

/// What Home offers to resume (the Jump back in card), from this device's history.
pub(super) fn last_played(cx: &DashCtx<'_>) -> Option<crate::living_home::LastPlayed> {
    let lib = cx.library;
    crate::living_home::last_played(
        cx.user,
        &lib.all_items,
        lib.shelf_items(SHELF_MRU),
        cx.consoles,
        &cx.social.titles,
        unix_now(),
    )
}

pub(super) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The connection light for playing on `server_id` (or in the cloud).
pub(super) fn health_for(cx: &DashCtx<'_>, server_id: Option<&str>) -> crate::living_home::Health {
    use crate::living_home::{Link, Target, connection_health};
    let link = Link::of(cx.platform);
    match server_id {
        Some(id) => {
            let console = cx.consoles.consoles.iter().find(|c| c.server_id == id);
            connection_health(Target::Console(id), console, link, cx.user, unix_now())
        }
        None => connection_health(Target::Cloud, None, link, cx.user, unix_now()),
    }
}

pub(super) fn light_color(level: crate::living_home::Level) -> Color32 {
    use crate::living_home::Level;
    match level {
        Level::Good => style::GREEN_BRIGHT,
        Level::Fair => style::WARN,
        Level::Poor => style::DANGER,
        Level::Unknown => style::TEXT_FAINT,
    }
}

/// A coloured dot and what it means ("Smooth last time on Wi-Fi"), plus an optional
/// trailing note.
pub(super) fn light_row(ui: &mut Ui, health: &crate::living_home::Health, extra: Option<&str>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (r, _) = ui.allocate_exact_size(vec2(12.0, 18.0), egui::Sense::hover());
        style::dot(ui, r.center(), light_color(health.level));
        let text = match extra {
            Some(e) if !e.is_empty() => format!("{} · {e}", health.text),
            _ => health.text.clone(),
        };
        ui.label(
            egui::RichText::new(text)
                .font(style::font(style::CAPTION + 0.5))
                .color(style::dim()),
        );
    });
}

/// Jump back in: what you played last, where, how long ago, and how the connection
/// looks, with Resume one press away (as in the iOS app).
fn resume_card(
    ui: &mut Ui,
    dash: &mut Dashboard,
    cx: &DashCtx<'_>,
    last: &crate::living_home::LastPlayed,
    quick: Option<&QuickConsole>,
    actions: &mut Vec<DashAction>,
) {
    use crate::living_home::Place;
    let width = ui.available_width().min(1180.0);
    let height = 232.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), egui::Sense::hover());
    let radius = CornerRadius::same(style::RADIUS);
    ui.painter().rect_filled(rect, radius, style::SURFACE);
    let art = Rect::from_min_max(pos2(rect.left() + width * 0.36, rect.top()), rect.max);
    if !last.art.is_empty() && cx.hero_art() {
        crate::ui::widgets::remote_image_opacity(
            ui,
            cx.artwork,
            &last.art,
            crate::artwork::ArtworkKind::Hero,
            art,
            f32::from(style::RADIUS),
            0.92,
        );
        let fade = Rect::from_min_max(art.min, pos2(art.left() + art.width() * 0.55, art.bottom()));
        crate::ui::widgets::horizontal_gradient(
            ui,
            fade,
            &[
                (0.0, style::SURFACE),
                (0.45, style::SURFACE.gamma_multiply(0.6)),
                (1.0, Color32::TRANSPARENT),
            ],
        );
    }
    ui.painter().rect_stroke(
        rect,
        radius,
        egui::Stroke::new(1.0, style::BORDER_HOT),
        egui::StrokeKind::Inside,
    );

    let server_id = match &last.place {
        Place::Console { server_id, .. } => Some(server_id.as_str()),
        Place::Cloud => None,
    };
    let health = health_for(cx, server_id);
    let profile = StreamProfile::from_id(&cx.settings.stream_profile).label();
    let inner = rect.shrink2(vec2(26.0, 22.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(
            egui::RichText::new("JUMP BACK IN")
                .font(style::semibold(style::CAPTION))
                .color(style::GREEN_BRIGHT),
        );
        ui.add(
            egui::Label::new(
                egui::RichText::new(&last.title)
                    .font(style::bold(style::SECTION + 5.0))
                    .color(TEXT),
            )
            .truncate(),
        );
        ui.label(
            egui::RichText::new(last.subtitle(unix_now()))
                .font(style::font(style::BODY - 1.0))
                .color(TEXT),
        );
        light_row(ui, &health, Some(profile));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            match &last.place {
                Place::Console {
                    server_id,
                    name,
                    wake,
                } => {
                    let waking = cx.consoles.waking.as_deref() == Some(server_id.as_str())
                        || dash.pending_connect.as_deref() == Some(server_id.as_str());
                    let (label, icon) = if waking {
                        (format!("Waking {name}…"), Icon::Clock)
                    } else if *wake {
                        ("Wake & resume".to_owned(), Icon::Sparkle)
                    } else {
                        ("Resume".to_owned(), Icon::Play)
                    };
                    let r = ui
                        .add_enabled_ui(!waking, |ui| {
                            style::button(ui, &label, Some(icon), true, 56.0)
                        })
                        .inner;
                    if r.gained_focus() && !*wake {
                        actions.push(DashAction::PrewarmRemotePlay);
                    }
                    if r.clicked() {
                        actions.push(if *wake {
                            DashAction::WakeAndConnect(server_id.clone())
                        } else {
                            DashAction::ConnectConsole {
                                server_id: server_id.clone(),
                                name: name.clone(),
                            }
                        });
                    }
                }
                Place::Cloud => {
                    if let Some(card) = &last.card
                        && style::button(ui, "Resume", Some(Icon::Play), true, 56.0).clicked()
                    {
                        actions.push(DashAction::Play(card.clone()));
                    }
                    if let Some(q) = quick {
                        let label = if q.wake {
                            format!("Wake & play on {}", q.name)
                        } else {
                            format!("Play on {}", q.name)
                        };
                        if style::button(ui, &label, Some(Icon::Gamepad), false, 56.0).clicked() {
                            actions.push(if q.wake {
                                DashAction::WakeAndConnect(q.server_id.clone())
                            } else {
                                DashAction::ConnectConsole {
                                    server_id: q.server_id.clone(),
                                    name: q.name.clone(),
                                }
                            });
                        }
                    }
                }
            }
            if let Some(card) = &last.card
                && style::button(ui, "Details", Some(Icon::Info), false, 56.0).clicked()
            {
                dash.open_details(ui.ctx(), &card.title_id);
            }
            // The Cloud Gaming tab is one press away anyway: leave this out when the
            // row would spill out of the card.
            if ui.available_width() > 300.0
                && style::button(ui, "Browse cloud games", Some(Icon::Cloud), false, 56.0).clicked()
            {
                dash.set_tab(ui.ctx(), Tab::Cloud);
            }
        });
    });
}

fn pending_connection(
    ui: &mut Ui,
    dash: &Dashboard,
    cx: &DashCtx<'_>,
    actions: &mut Vec<DashAction>,
) {
    let Some(id) = &dash.pending_connect else {
        return;
    };
    let name = cx
        .consoles
        .consoles
        .iter()
        .find(|c| &c.server_id == id)
        .map(|c| c.name.as_str())
        .unwrap_or("your Xbox");
    info(
        ui,
        &format!("Waiting for {name}. We’ll connect when it is ready (up to 45 seconds)."),
    );
    if style::button(ui, "Cancel connection", Some(Icon::Close), false, 44.0).clicked() {
        actions.push(DashAction::CancelPendingConnection);
    }
    ui.add_space(8.0);
}

/// The console behind Home's quick-connect button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickConsole {
    pub server_id: String,
    pub name: String,
    /// In standby and wakeable: wake it first.
    pub wake: bool,
}

/// The console used most recently that still has Remote Play on, else the only console
/// with Remote Play. Before the console list has loaded, the last-used record is offered
/// as is (connecting reports clearly if it is off).
pub fn quick_console(
    user: &crate::user_data::UserData,
    consoles: &crate::consoles::ConsoleSnapshot,
) -> Option<QuickConsole> {
    let mut records: Vec<&crate::user_data::ConsoleRecord> = user.consoles.iter().collect();
    records.sort_by_key(|r| std::cmp::Reverse(r.last_used));
    let from_entry = |c: &crate::consoles::ConsoleEntry| QuickConsole {
        server_id: c.server_id.clone(),
        name: c.name.clone(),
        wake: !c.is_on() && c.can_wake,
    };
    let playable: Vec<&crate::consoles::ConsoleEntry> =
        consoles.consoles.iter().filter(|c| c.remote_play).collect();
    for r in &records {
        if let Some(c) = playable.iter().find(|c| c.server_id == r.server_id) {
            return Some(from_entry(c));
        }
    }
    if playable.len() == 1 {
        return Some(from_entry(playable[0]));
    }
    if !consoles.loaded_once {
        return records.first().map(|r| QuickConsole {
            server_id: r.server_id.clone(),
            name: r.name.clone(),
            wake: false,
        });
    }
    None
}

pub(super) fn hints(ui: &Ui, items: &[(&str, &str)]) {
    let r = ui.max_rect();
    style::hints(ui, pos2(r.right() - style::PAD, r.bottom() - 14.0), items);
}

// ----------------------------------------------------------------------------- cloud

fn catalogue_recovery(
    ui: &mut Ui,
    dash: &mut Dashboard,
    cx: &DashCtx<'_>,
    actions: &mut Vec<DashAction>,
) {
    ui.horizontal_wrapped(|ui| {
        if cx.library.authentication_required {
            if style::button(ui, "Account settings", Some(Icon::Settings), true, 44.0).clicked() {
                dash.open_settings_section(ui.ctx(), SettingsSection::Account);
            }
        } else if style::button(ui, "Try again", Some(Icon::Refresh), true, 44.0).clicked() {
            actions.push(DashAction::RefreshLibrary);
        }
        if style::button(ui, "Network settings", Some(Icon::Globe), false, 44.0).clicked() {
            dash.open_settings_section(ui.ctx(), SettingsSection::Network);
        }
    });
}

fn categories(all: &[LibraryCard]) -> Vec<(String, usize)> {
    let mut map: std::collections::BTreeMap<String, usize> = Default::default();
    for c in all {
        for cat in &c.categories {
            *map.entry(cat.clone()).or_default() += 1;
        }
    }
    let mut v: Vec<(String, usize)> = map.into_iter().filter(|(_, n)| *n >= 3).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

pub fn cloud(ui: &mut Ui, dash: &mut Dashboard, cx: &DashCtx<'_>, actions: &mut Vec<DashAction>) {
    if !cx.authenticated {
        page(ui, "xbox-sign-in-required", |ui| {
            info(
                ui,
                "Sign in with Microsoft to use Xbox streaming. Local Steam apps and system settings remain available offline.",
            );
            if row_button(ui, "Sign in with Microsoft", Icon::External).clicked() {
                actions.push(DashAction::SignIn);
            }
        });
        return;
    }
    let lib = cx.library;
    page(ui, "cloud", |ui| {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if style::button(ui, "Search", Some(Icon::Search), false, 44.0).clicked() {
                dash.on_nav(ui.ctx(), super::DashNav::Search);
            }
            if style::button(ui, "Refresh", Some(Icon::Refresh), false, 44.0).clicked() {
                actions.push(DashAction::RefreshLibrary);
            }
            if lib.is_loading {
                ui.label(egui::RichText::new("Updating catalogue…").color(TEXT_DIM));
            }
        });
        if lib.authentication_required {
            status_line(
                ui,
                "Sign in again to load the cloud catalogue.",
                style::WARN,
            );
        } else if !lib.last_error.is_empty() && lib.all_items.is_empty() {
            status_line(
                ui,
                "The cloud catalogue is unavailable right now.",
                style::WARN,
            );
        }

        if lib.all_items.is_empty() {
            empty_card(
                ui,
                vec2(ui.available_width().min(640.0), 100.0),
                if lib.is_loading {
                    "Loading your cloud games. You can switch to My Xbox while this finishes."
                } else if lib.authentication_required {
                    "Your cloud sign-in needs attention. Open Account settings to sign out and sign in again."
                } else if !lib.last_error.is_empty() {
                    "Your games could not be loaded. Try again or check your network."
                } else {
                    "No cloud games are available for this account and region."
                },
            );
            if !lib.is_loading {
                catalogue_recovery(ui, dash, cx, actions);
            }
            return;
        }
        if !lib.last_error.is_empty() {
            status_line(
                ui,
                "Showing saved games. The catalogue could not be refreshed.",
                style::WARN,
            );
        }

        // Featured: the service's "recently added" list, large.
        let featured: Vec<&LibraryCard> = lib
            .shelf_items(SHELF_RECENTLY_ADDED)
            .iter()
            .take(12)
            .collect();
        if !featured.is_empty() {
            style::heading(ui, "Featured");
            game_rail(
                ui,
                dash,
                cx,
                "cloud-featured",
                &featured,
                true,
                false,
                actions,
            );
        }
        let recent: Vec<&LibraryCard> = cx
            .user
            .history
            .iter()
            .filter_map(|r| lib.item_by_id(&r.title_id))
            .take(20)
            .collect();
        if !recent.is_empty() {
            style::heading(ui, "Recently played");
            game_rail(ui, dash, cx, "cloud-recent", &recent, false, false, actions);
        }
        let favs: Vec<&LibraryCard> = lib
            .all_items
            .iter()
            .filter(|c| cx.user.is_favorite(&c.title_id))
            .collect();
        if !favs.is_empty() {
            style::heading(ui, "Favourites");
            game_rail(ui, dash, cx, "cloud-favs", &favs, false, false, actions);
        }
        for shelf in &lib.shelves {
            if shelf.id == SHELF_RECENTLY_ADDED || shelf.id == SHELF_MRU {
                continue;
            }
            let cards: Vec<&LibraryCard> = shelf.items.iter().collect();
            if cards.is_empty() {
                continue;
            }
            style::heading(ui, &shelf.title);
            game_rail(
                ui,
                dash,
                cx,
                &format!("cloud-shelf-{}", shelf.id),
                &cards,
                false,
                false,
                actions,
            );
        }

        // Categories.
        let cats = categories(&lib.all_items);
        if !cats.is_empty() {
            style::heading(ui, "Categories");
            rail(ui, "cloud-cats", 56.0, |ui| {
                let all_sel = dash.category.is_none();
                if chip(ui, "All games", all_sel).clicked() {
                    dash.category = None;
                }
                for (cat, n) in &cats {
                    let sel = dash.category.as_deref() == Some(cat.as_str());
                    if chip(ui, &format!("{cat} ({n})"), sel).clicked() {
                        dash.category = Some(cat.clone());
                    }
                }
            });
        }
        let grid: Vec<&LibraryCard> = lib
            .all_items
            .iter()
            .filter(|c| {
                dash.category
                    .as_ref()
                    .is_none_or(|cat| c.categories.contains(cat))
            })
            .collect();
        style::heading(
            ui,
            &format!(
                "{} · {} games",
                dash.category.as_deref().unwrap_or("All cloud games"),
                grid.len()
            ),
        );
        if grid.is_empty() && dash.category.is_some() {
            info(ui, "No games match this category in the current catalogue.");
            if style::button(ui, "Show all games", Some(Icon::Library), true, 44.0).clicked() {
                dash.category = None;
            }
        } else {
            grid_of(ui, dash, cx, &grid, actions);
        }
    });
    hints(
        ui,
        &[
            ("A", "Details"),
            ("X", "Favourite"),
            ("Y", "Search"),
            ("LB/RB", "Tabs"),
        ],
    );
}

fn chip(ui: &mut Ui, text: &str, selected: bool) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), style::font(15.0), TEXT);
    let (rect, response) = style::target(ui, vec2(galley.size().x + 32.0, 40.0), text);
    let hot = response.has_focus() || response.hovered();
    let fill = if selected {
        style::GREEN
    } else if hot {
        style::TILE_HIGH
    } else {
        Color32::from_rgba_premultiplied(0x1e, 0x22, 0x21, 0xd0)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(20), fill);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, TEXT);
    style::focus_outline(ui, &response, rect, 20);
    response
}

fn grid_of(
    ui: &mut Ui,
    dash: &mut Dashboard,
    cx: &DashCtx<'_>,
    cards: &[&LibraryCard],
    actions: &mut Vec<DashAction>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(18.0, 14.0);
        for card in cards {
            let (out, _) = game_tile(
                ui,
                card,
                TILE,
                cx.artwork,
                cx.user.is_favorite(&card.title_id),
            );
            if out.focused {
                dash.note_selected(card);
                if ui.input(|i| i.key_pressed(egui::Key::X)) || x_pressed(ui) {
                    actions.push(DashAction::ToggleFavorite(card.title_id.clone()));
                }
            }
            if out.activated {
                dash.open_details(ui.ctx(), &card.title_id);
            }
        }
    });
}

// ----------------------------------------------------------------------------- library

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryFilterKind {
    All,
    Favourites,
    Recent,
}

pub fn library(ui: &mut Ui, dash: &mut Dashboard, cx: &DashCtx<'_>, actions: &mut Vec<DashAction>) {
    if dash.pc_panel {
        page(ui, "pc-library", |ui| pc_library(ui, dash, cx, actions));
        return;
    }
    let lib = cx.library;
    let steam = cx.maintenance.steam.as_deref();
    let catalogs = crate::providers::Catalogs { cloud: lib, steam };
    let mut available: Vec<&LibraryCard> = if cx.authenticated {
        lib.all_items.iter().collect()
    } else {
        Vec::new()
    };
    if cx.settings.local_steam_enabled
        && let Some(steam) = steam
    {
        available.extend(
            steam
                .games
                .iter()
                .filter(|game| dash.steam_tools || !crate::steam_library::runtime_hint(game))
                .map(|game| &game.card),
        );
    }
    page(ui, "library", |ui| {
        ui.add_space(4.0);
        for provider in crate::providers::registered(
            cx.settings.local_steam_enabled,
            cx.maintenance.steam_launcher,
        ) {
            if provider.id() == "xcloud" && !cx.authenticated {
                continue;
            }
            info(
                ui,
                &format!(
                    "{} · {}",
                    provider.name(),
                    provider.summary(&catalogs, cx.user)
                ),
            );
        }
        ui.horizontal(|ui| {
            for (kind, label) in [
                (LibraryFilterKind::All, "Full library"),
                (LibraryFilterKind::Favourites, "Favourites"),
                (LibraryFilterKind::Recent, "Recently launched"),
            ] {
                if chip(ui, label, dash.library_filter == kind).clicked() {
                    dash.library_filter = kind;
                }
            }
        });
        let cards: Vec<&LibraryCard> = match dash.library_filter {
            LibraryFilterKind::All => available,
            LibraryFilterKind::Favourites => available
                .into_iter()
                .filter(|card| cx.user.is_favorite(&card.title_id))
                .collect(),
            LibraryFilterKind::Recent => cx
                .user
                .history
                .iter()
                .filter_map(|record| {
                    available
                        .iter()
                        .find(|card| card.title_id == record.title_id)
                        .copied()
                })
                .collect(),
        };
        if cards.is_empty() {
            empty_card(
                ui,
                vec2(520.0, 100.0),
                match dash.library_filter {
                    LibraryFilterKind::Favourites => {
                        "Press X on an available game to add it to favourites."
                    }
                    LibraryFilterKind::Recent => {
                        "No launch records for the currently available sources."
                    }
                    LibraryFilterKind::All if !cx.authenticated => {
                        "Offline: enable and refresh installed Steam apps, or sign in to use Xbox streaming."
                    }
                    LibraryFilterKind::All if lib.is_loading => "Loading the cloud catalogue…",
                    LibraryFilterKind::All => "No games are available in the loaded catalogues.",
                },
            );
            if dash.library_filter != LibraryFilterKind::All
                && row_button(ui, "Show full library", Icon::Library).clicked()
            {
                dash.library_filter = LibraryFilterKind::All;
            }
            if cx.authenticated && dash.library_filter == LibraryFilterKind::All && !lib.is_loading
            {
                catalogue_recovery(ui, dash, cx, actions);
            }
        } else {
            grid_of(ui, dash, cx, &cards, actions);
        }
        // Sources other than Xbox Cloud Gaming: below the games, not in front of them.
        group_label(ui, "More sources");
        if crate::pc_hosts::available()
            && row_button(ui, "PC streaming (experimental)", Icon::Monitor).clicked()
        {
            dash.pc_panel = true;
            if cx.settings.pc_streaming_enabled {
                actions.push(DashAction::Pc(crate::pc_hosts::Command::Load));
            }
        }
        if !cx.settings.local_steam_enabled {
            if row_button(
                ui,
                "Enable installed Steam library (experimental)",
                Icon::Library,
            )
            .clicked()
            {
                let mut settings = cx.settings.clone();
                settings.local_steam_enabled = true;
                actions.push(DashAction::ApplySettings(settings));
                if !cx.gaming_active {
                    actions.push(DashAction::Maintenance(
                        crate::maintenance::Command::RefreshSteam,
                    ));
                }
            }
        } else {
            if !crate::local_game::status().active()
                && !cx.maintenance.busy
                && row_button(ui, "Disable experimental Steam library", Icon::Library).clicked()
            {
                let mut settings = cx.settings.clone();
                settings.local_steam_enabled = false;
                actions.push(DashAction::ApplySettings(settings));
            }
            ui.add_enabled_ui(!cx.maintenance.busy && !cx.gaming_active, |ui| {
                if row_button(ui, "Refresh installed Steam apps", Icon::Refresh).clicked() {
                    actions.push(DashAction::Maintenance(
                        crate::maintenance::Command::RefreshSteam,
                    ));
                }
            });
            if toggle_row(ui, "Include known Steam runtime tools", dash.steam_tools).clicked() {
                dash.steam_tools = !dash.steam_tools;
            }
            if !cx.maintenance.steam_error.is_empty() {
                info(ui, &cx.maintenance.steam_error);
            }
            if let Some((id, name)) = &cx.maintenance.last_steam {
                info(
                    ui,
                    &format!(
                        "Last Steam launch request: {name}. Steam validates installation and ownership; process/play time is not inferred."
                    ),
                );
                let local_status = crate::local_game::status();
                info(
                    ui,
                    &format!(
                        "{} Hold View + Menu for 2 seconds then release to return; 5 seconds switches to Steam.",
                        local_status.description()
                    ),
                );
                if !cx.stream.active
                    && cx.maintenance.steam_launcher
                    && !cx.maintenance.busy
                    && row_button(ui, "Show last launched Steam app", Icon::Play).clicked()
                {
                    actions.push(DashAction::Maintenance(
                        crate::maintenance::Command::LaunchSteam(*id),
                    ));
                }
            }
            if cx.maintenance.busy {
                info(ui, "A local maintenance operation is running…");
            }
            if !cx.maintenance.steam_loaded {
                info(
                    ui,
                    "Refresh to inspect local Steam manifests. No account files are read and no periodic scans run.",
                );
            } else if !cx.maintenance.steam_launcher {
                info(
                    ui,
                    "No supported Steam launcher is available here. Use the AppImage in Desktop Mode or NexusOS's own X11 Gaming Mode with Steam installed.",
                );
            }
            if let Some(steam) = steam
                && steam.skipped > 0
            {
                info(
                    ui,
                    &format!(
                        "{} incomplete, unsupported or inaccessible manifest entries were skipped.",
                        steam.skipped
                    ),
                );
            }
        }
    });
    hints(ui, &[("A", "Details"), ("X", "Favourite"), ("Y", "Search")]);
}

// ----------------------------------------------------------------------------- details

fn format_duration(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{m} min")
    }
}

pub fn details(
    ui: &mut Ui,
    dash: &mut Dashboard,
    cx: &DashCtx<'_>,
    card: &LibraryCard,
    actions: &mut Vec<DashAction>,
) {
    let steam_id = crate::steam_library::app_id(&card.title_id);
    let area = ui.max_rect();
    let left = area.left() + style::PAD;
    let width = (area.width() * 0.5).max(520.0);
    let mut y = area.top() + 30.0;
    // Box art.
    let art = Rect::from_min_size(pos2(left, y), Vec2::splat(180.0));
    crate::ui::widgets::remote_image(
        ui,
        cx.artwork,
        &crate::ui::kit::box_art_urls(card),
        crate::artwork::ArtworkKind::Tile,
        art,
        f32::from(style::RADIUS),
    );
    let tx = art.right() + 28.0;
    let title = crate::ui::widgets::paint_wrapped(
        ui,
        pos2(tx, y),
        &card.name,
        style::bold(34.0),
        TEXT,
        width - 200.0,
        2,
    );
    y = title.bottom() + 8.0;
    if !card.publisher_name.is_empty() {
        ui.painter().text(
            pos2(tx, y + 10.0),
            Align2::LEFT_CENTER,
            &card.publisher_name,
            style::font(15.0),
            style::dim(),
        );
        y += 26.0;
    }
    // Chips: genres, players, release year.
    let mut chips: Vec<String> = card.categories.iter().take(3).cloned().collect();
    if card.max_players > 1 {
        chips.push(format!("Up to {} players", card.max_players));
    }
    if let Some(year) = card
        .release_date
        .get(..4)
        .filter(|y| y.chars().all(|c| c.is_ascii_digit()))
    {
        chips.push(year.to_owned());
    }
    if !chips.is_empty() {
        let mut x = tx;
        for chip in &chips {
            let galley = ui
                .painter()
                .layout_no_wrap(chip.clone(), style::semibold(12.5), TEXT);
            let r = Rect::from_min_size(pos2(x, y), vec2(galley.size().x + 20.0, 24.0));
            ui.painter().rect(
                r,
                CornerRadius::same(12),
                style::SURFACE_HOT,
                egui::Stroke::new(1.0, style::BORDER_HOT),
                egui::StrokeKind::Inside,
            );
            ui.painter()
                .galley(r.center() - galley.size() / 2.0, galley, TEXT);
            x = r.right() + 8.0;
        }
        y += 34.0;
    }
    // Play methods: only those genuinely available.
    ui.painter().text(
        pos2(tx, y + 12.0),
        Align2::LEFT_CENTER,
        if steam_id.is_some() {
            "Steam · reported installed locally"
        } else {
            "☁  Available with Xbox Cloud Gaming"
        },
        style::font(14.0),
        style::GREEN_BRIGHT,
    );
    if steam_id.is_none() {
        // The connection light for the cloud.
        y += 28.0;
        let health = health_for(cx, None);
        style::dot(ui, pos2(tx + 5.0, y + 12.0), light_color(health.level));
        ui.painter().text(
            pos2(tx + 18.0, y + 12.0),
            Align2::LEFT_CENTER,
            &health.text,
            style::font(13.5),
            style::dim(),
        );
    }
    y = art.bottom().max(y + 30.0) + 26.0;

    // Buttons.
    let buttons = Rect::from_min_size(pos2(left, y), vec2(width, 56.0));
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(buttons)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 14.0;
    let play = row
        .add_enabled_ui(
            steam_id.is_none()
                || (cx.maintenance.steam_launcher && !cx.stream.active && !cx.maintenance.busy),
            |row| {
                style::button(
                    row,
                    if steam_id.is_some() {
                        "Launch with Steam"
                    } else {
                        "Play with Cloud Gaming"
                    },
                    Some(Icon::Play),
                    true,
                    52.0,
                )
            },
        )
        .inner;
    if dash.pending_focus {
        ui.memory_mut(|m| m.request_focus(play.id));
        dash.pending_focus = false;
    }
    if play.clicked() {
        if let Some(app_id) = steam_id {
            if cx.maintenance.steam_launcher && !cx.stream.active {
                actions.push(DashAction::Maintenance(
                    crate::maintenance::Command::LaunchSteam(app_id),
                ));
            } else {
                dash.show_toast(
                    "Disconnect any stream and use a supported installed Steam runtime.",
                    ui.ctx().input(|i| i.time),
                );
            }
        } else {
            actions.push(DashAction::Play(card.clone()));
        }
    }
    let fav = cx.user.is_favorite(&card.title_id);
    if style::button(
        &mut row,
        if fav {
            "Remove favourite"
        } else {
            "Add to favourites"
        },
        Some(if fav { Icon::HeartFilled } else { Icon::Heart }),
        false,
        52.0,
    )
    .clicked()
    {
        actions.push(DashAction::ToggleFavorite(card.title_id.clone()));
    }
    // Achievements (read-only Xbox Live data), when the catalogue links the title.
    let social_title =
        (cx.authenticated && cx.settings.social_enabled && !card.xbox_title_id.is_empty())
            .then_some(card.xbox_title_id.as_str());
    if let Some(id) = social_title {
        let now = ui.input(|i| i.time);
        super::social_view::request(dash, cx, now, actions);
        if style::button(&mut row, "Achievements", Some(Icon::Trophy), false, 52.0).clicked() {
            dash.open_achievements(ui.ctx(), id);
        }
    }
    if style::button(&mut row, "Back", Some(Icon::ChevronLeft), false, 52.0).clicked() {
        dash.on_nav(ui.ctx(), super::DashNav::Back);
    }
    y = buttons.bottom() + 24.0;
    let info_top = y;
    if let Some(p) = social_title.and_then(|id| cx.social.progress_for(id)) {
        ui.painter().text(
            pos2(left, y),
            Align2::LEFT_TOP,
            format!(
                "Achievements  ·  {} of {}  ·  {} / {} G",
                p.current_achievements,
                p.total_achievements,
                super::social_view::thousands(p.current_gamerscore),
                super::social_view::thousands(p.total_gamerscore)
            ),
            style::semibold(14.5),
            TEXT,
        );
        super::social_view::progress_bar(
            ui,
            Rect::from_min_size(pos2(left, y + 24.0), vec2(width.min(520.0), 6.0)),
            p.progress_percent as f32 / 100.0,
        );
        y += 44.0;
    }
    if let Some(id) = social_title {
        let playing: Vec<&nexus_xbox::social::Friend> = cx.social.playing(id).take(5).collect();
        if !playing.is_empty() {
            let mut x = left + 16.0;
            for f in &playing {
                super::social_view::avatar(
                    ui,
                    cx.artwork,
                    &f.gamerpic_url,
                    pos2(x, y + 14.0),
                    14.0,
                    &f.gamertag,
                );
                x += 22.0;
            }
            let total = cx.social.playing(id).count();
            let text = match total {
                1 => format!("{} is playing this now", playing[0].gamertag),
                2 => format!(
                    "{} and {} are playing this now",
                    playing[0].gamertag, playing[1].gamertag
                ),
                n => format!(
                    "{} and {} other friends are playing this now",
                    playing[0].gamertag,
                    n - 1
                ),
            };
            ui.painter().text(
                pos2(x + 12.0, y + 14.0),
                Align2::LEFT_CENTER,
                text,
                style::semibold(14.0),
                style::GREEN_BRIGHT,
            );
            y += 40.0;
        }
    }

    if let Some(record) = cx.user.record(&card.title_id) {
        let when = chrono::DateTime::from_timestamp(record.last_played as i64, 0)
            .map(|d| {
                d.with_timezone(&chrono::Local)
                    .format("%e %b %Y")
                    .to_string()
            })
            .unwrap_or_default();
        let text = if steam_id.is_some() {
            format!(
                "Last launch request {when} · {} request(s); gameplay duration is unavailable",
                record.sessions
            )
        } else {
            format!(
                "Last played {when}  ·  {} session{}  ·  {} on this device",
                record.sessions,
                if record.sessions == 1 { "" } else { "s" },
                format_duration(record.seconds_played)
            )
        };
        ui.painter().text(
            pos2(left, y),
            Align2::LEFT_TOP,
            text,
            style::font(14.0),
            TEXT_DIM,
        );
        y += 30.0;
    }
    let description = if card.description.is_empty() {
        &card.short_description
    } else {
        &card.description
    };
    if !description.is_empty() {
        ui.painter().text(
            pos2(left, y),
            Align2::LEFT_TOP,
            "About",
            style::bold(style::SECTION - 2.0),
            TEXT,
        );
        y += 30.0;
        let r = crate::ui::widgets::paint_wrapped(
            ui,
            pos2(left, y),
            description,
            style::font(16.0),
            Color32::from_rgb(0xd6, 0xd9, 0xd8),
            width,
            6,
        );
        y = r.bottom() + 22.0;
    }
    // Store screenshots: stacked in the free column to the right of the text, or in a
    // row below it on narrow windows; only as many as fit.
    let shots: Vec<&String> = card.gallery_image_urls.iter().take(4).collect();
    let column_x = left + width + 48.0;
    let column_w = (area.right() - style::PAD - column_x).min(420.0);
    if !shots.is_empty() && column_w >= 260.0 {
        let size = vec2(column_w, column_w * 9.0 / 16.0);
        let mut sy = info_top;
        for url in shots {
            if sy + size.y > area.bottom() - 50.0 {
                break;
            }
            crate::ui::widgets::remote_image(
                ui,
                cx.artwork,
                std::slice::from_ref(url),
                crate::artwork::ArtworkKind::Hero,
                Rect::from_min_size(pos2(column_x, sy), size),
                f32::from(style::RADIUS),
            );
            sy += size.y + 12.0;
        }
    } else if !shots.is_empty() {
        let size = vec2(288.0, 162.0);
        let mut x = left;
        for url in shots {
            if x + size.x > area.right() - style::PAD || y + size.y > area.bottom() - 50.0 {
                break;
            }
            crate::ui::widgets::remote_image(
                ui,
                cx.artwork,
                std::slice::from_ref(url),
                crate::artwork::ArtworkKind::Hero,
                Rect::from_min_size(pos2(x, y), size),
                f32::from(style::RADIUS),
            );
            x += size.x + 14.0;
        }
    }
    hints(ui, &[("A", "Select"), ("B", "Back")]);
}

// ----------------------------------------------------------------------------- my xbox

pub fn my_xbox(ui: &mut Ui, dash: &mut Dashboard, cx: &DashCtx<'_>, actions: &mut Vec<DashAction>) {
    if !cx.authenticated {
        page(ui, "xbox-sign-in-required", |ui| {
            info(
                ui,
                "Sign in with Microsoft to use Xbox streaming. Local Steam apps and system settings remain available offline.",
            );
            if row_button(ui, "Sign in with Microsoft", Icon::External).clicked() {
                actions.push(DashAction::SignIn);
            }
        });
        return;
    }
    let snap = cx.consoles;
    page(ui, "myxbox", |ui| {
        ui.add_space(4.0);
        page_title(
            ui,
            "Your consoles",
            if snap.loading {
                "Looking for consoles…"
            } else {
                "Stream your Xbox to this device. Asleep consoles wake when you connect."
            },
        );
        pending_connection(ui, dash, cx, actions);
        if !snap.error.is_empty() {
            status_line(ui, &snap.error, style::WARN);
        }
        if !cx.stream.active && cx.stream.is_home && !cx.stream.error.is_empty() {
            status_line(
                ui,
                "The last Remote Play attempt needs attention.",
                style::WARN,
            );
            info(ui, &cx.stream.error);
            ui.horizontal_wrapped(|ui| {
                if style::button(ui, "Network settings", Some(Icon::Globe), false, 44.0).clicked() {
                    dash.open_settings_section(ui.ctx(), SettingsSection::Network);
                }
                if style::button(ui, "Save diagnostics", Some(Icon::Gauge), false, 44.0).clicked() {
                    actions.push(DashAction::ExportDiagnostics);
                }
            });
        }
        if !snap.status.is_empty() {
            status_line(ui, &snap.status, TEXT_DIM);
        }
        if snap.consoles.is_empty() && snap.loaded_once {
            empty_card(
                ui,
                vec2(620.0, 120.0),
                "No consoles are linked for Remote Play. On your Xbox, open Settings › Devices & connections › Remote features and turn on Enable remote features, then press Refresh.",
            );
        }
        rail(ui, "consoles", 250.0, |ui| {
            for console in &snap.consoles {
                console_card(ui, dash, cx, console, actions);
            }
        });
        ui.add_enabled_ui(!snap.loading, |ui| {
            if style::button(ui, "Refresh consoles", Some(Icon::Refresh), false, 44.0).clicked() {
                actions.push(DashAction::RefreshConsoles);
            }
        });
        if !cx.user.consoles.is_empty() {
            style::heading(ui, "Previously used");
            for record in &cx.user.consoles {
                let when = chrono::DateTime::from_timestamp(record.last_used as i64, 0)
                    .map(|d| {
                        d.with_timezone(&chrono::Local)
                            .format("%e %b %Y %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                ui.label(
                    egui::RichText::new(format!(
                        "{}  ·  last connected {}  ·  {} session{}",
                        record.name,
                        when,
                        record.sessions,
                        if record.sessions == 1 { "" } else { "s" }
                    ))
                    .color(TEXT_DIM)
                    .size(15.0),
                );
            }
        }
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(
                "Remote Play streams your own console's screen. Launch games from the console's own dashboard once connected.",
            )
            .color(style::TEXT_FAINT)
            .size(13.0),
        );
    });
    hints(ui, &[("A", "Connect"), ("LB/RB", "Tabs")]);
}

fn ui_waking(ui: &mut Ui) {
    ui.label(
        egui::RichText::new("Xbox is waking…")
            .color(TEXT_DIM)
            .size(16.0),
    );
}

fn console_card(
    ui: &mut Ui,
    dash: &mut Dashboard,
    cx: &DashCtx<'_>,
    c: &crate::consoles::ConsoleEntry,
    actions: &mut Vec<DashAction>,
) {
    let size = vec2(360.0, 220.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };
    ui.painter()
        .add(shadow.as_shape(rect, CornerRadius::same(style::RADIUS)));
    style::card(ui, rect, false);
    // A large faint console mark gives each card some presence.
    crate::ui::icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.right_top() + vec2(-62.0, 64.0), Vec2::splat(72.0)),
        Icon::Tv,
        Color32::from_white_alpha(18),
    );
    let p = rect.min + vec2(20.0, 20.0);
    ui.painter().text(
        p,
        Align2::LEFT_TOP,
        c.type_label(),
        style::font(14.0),
        TEXT_DIM,
    );
    crate::ui::widgets::paint_elided(
        ui,
        p + vec2(0.0, 22.0),
        &c.name,
        style::bold(24.0),
        TEXT,
        size.x - 40.0,
    );
    let color = match c.power_state.as_str() {
        "On" => style::GREEN_BRIGHT,
        "ConnectedStandby" => style::WARN,
        "Off" => style::DANGER,
        _ => TEXT_DIM,
    };
    // Status pill.
    let label_w = ui
        .painter()
        .layout_no_wrap(c.status_label().to_owned(), style::semibold(13.5), TEXT)
        .size()
        .x;
    let pill = Rect::from_min_size(p + vec2(0.0, 56.0), vec2(label_w + 34.0, 26.0));
    ui.painter()
        .rect_filled(pill, CornerRadius::same(13), color.gamma_multiply(0.18));
    style::dot(ui, pill.left_center() + vec2(13.0, 0.0), color);
    ui.painter().text(
        pill.left_center() + vec2(24.0, 0.0),
        Align2::LEFT_CENTER,
        c.status_label(),
        style::semibold(13.5),
        TEXT,
    );
    if !c.remote_play {
        crate::ui::widgets::paint_wrapped(
            ui,
            p + vec2(0.0, 86.0),
            "Remote features are off on this console",
            style::font(13.0),
            style::WARN,
            size.x - 40.0,
            2,
        );
    } else {
        // The connection light: how playing on this console is likely to go.
        let health = health_for(cx, Some(&c.server_id));
        style::dot(ui, p + vec2(5.0, 96.0), light_color(health.level));
        crate::ui::widgets::paint_wrapped(
            ui,
            p + vec2(18.0, 88.0),
            &health.text,
            style::font(13.0),
            style::dim(),
            size.x - 58.0,
            2,
        );
    }

    let buttons = Rect::from_min_size(
        pos2(rect.left() + 20.0, rect.bottom() - 70.0),
        vec2(size.x - 40.0, 52.0),
    );
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(buttons)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let waking = cx.consoles.waking.as_deref() == Some(c.server_id.as_str())
        || dash.pending_connect.as_deref() == Some(c.server_id.as_str());
    if c.remote_play {
        if c.is_on() || !c.can_wake {
            let r = style::button(&mut row, "Connect", Some(Icon::Play), true, 48.0);
            if r.gained_focus() {
                actions.push(DashAction::PrewarmRemotePlay);
            }
            if r.clicked() {
                actions.push(DashAction::ConnectConsole {
                    server_id: c.server_id.clone(),
                    name: c.name.clone(),
                });
            }
        } else if waking {
            ui_waking(&mut row);
        } else if style::button(&mut row, "Wake & connect", Some(Icon::Sparkle), true, 48.0)
            .clicked()
        {
            actions.push(DashAction::WakeAndConnect(c.server_id.clone()));
        }
    }
}

pub(crate) fn battery_measurements(
    ui: &mut Ui,
    battery: Option<&nexus_platform::power::BatteryStatus>,
    observation: nexus_platform::discharge::Observation,
    fresh: bool,
    actions: &mut Vec<DashAction>,
) {
    use nexus_platform::power::ChargeState;
    ui.heading("Battery measurements");
    let Some(battery) = battery else {
        info(ui, "Battery telemetry is unavailable.");
        return;
    };
    let eligible = battery.ac_online == Some(false)
        && battery.state == ChargeState::Discharging
        && battery
            .power_watts
            .is_some_and(|w| w.is_finite() && (0.1..=1000.0).contains(&w));
    let observation = if eligible {
        observation
    } else {
        nexus_platform::discharge::Observation {
            state: if battery.ac_online == Some(true) {
                nexus_platform::discharge::State::ExternalPower
            } else if battery.ac_online != Some(false) || battery.state != ChargeState::Discharging
            {
                nexus_platform::discharge::State::NotDischarging
            } else {
                nexus_platform::discharge::State::MissingPower
            },
            ..Default::default()
        }
    };
    let state = match battery.state {
        ChargeState::Charging => "Charging",
        ChargeState::Discharging => "Discharging",
        ChargeState::Full => "Full",
        ChargeState::NotCharging => "Not charging",
        ChargeState::Unknown => "Unknown",
    };
    info(
        ui,
        &format!("Last observed battery: {}% · {state}", battery.percent),
    );
    if !fresh {
        info(
            ui,
            "Waiting for a fresh battery reading. Cached discharge and runtime estimates are hidden.",
        );
    } else {
        if battery.ac_online == Some(false)
            && battery.state == ChargeState::Discharging
            && let Some(watts) = battery
                .power_watts
                .filter(|w| w.is_finite() && (0.1..=1000.0).contains(w))
        {
            info(
                ui,
                &format!("Latest battery discharge sensor: {watts:.1} W"),
            );
        }
        if let Some(wh) = battery.remaining_energy_wh {
            info(ui, &format!("Reported remaining energy: {wh:.1} Wh"));
        }
        info(ui, observation.explanation());
        if let (Some(mean), Some(min), Some(max)) = (
            observation.mean_watts,
            observation.min_watts,
            observation.max_watts,
        ) {
            info(
                ui,
                &format!(
                    "Recent battery discharge: {mean:.1} W · range {min:.1}–{max:.1} W · {:.0} s / {} samples",
                    observation.seconds, observation.samples
                ),
            );
        } else if observation.state == nexus_platform::discharge::State::Collecting {
            info(
                ui,
                &format!(
                    "Measurement progress: {}/13 fresh samples · {:.0}/60 seconds",
                    observation.samples,
                    observation.seconds.min(60.0)
                ),
            );
        }
        if observation.state == nexus_platform::discharge::State::Estimate
            && let Some(minutes) = observation.remaining_minutes
        {
            let duration = if minutes == 0 {
                "less than 1 minute".into()
            } else {
                format!("{} h {} min", minutes / 60, minutes % 60)
            };
            info(
                ui,
                &format!("Estimated remaining use at recent draw: {duration}"),
            );
        }
        info(
            ui,
            "Battery draw covers the battery-powered device; it is separate from the APU power limit. These samples are not stored in observation comparisons or uploaded.",
        );
    }
    if row_button(ui, "Reset battery measurement", Icon::Refresh).clicked() {
        actions.push(DashAction::Platform(
            nexus_platform::status::PlatformCommand::ResetBatteryObservation,
        ));
    }
}

pub(crate) fn storage_panel(
    ui: &mut Ui,
    review_open: &mut bool,
    snapshot: &crate::maintenance::Snapshot,
    active: bool,
    actions: &mut Vec<DashAction>,
) {
    use crate::maintenance::Command;
    let size = |bytes: u64| format!("{:.2} GiB", bytes as f64 / (1024.0 * 1024.0 * 1024.0));
    if !snapshot.message.is_empty() {
        info(ui, &snapshot.message);
    }
    if *review_open && snapshot.review.is_none() && !snapshot.busy {
        *review_open = false;
    }
    if *review_open {
        if let Some(review) = &snapshot.review {
            ui.heading("Review artwork cleanup");
            info(
                ui,
                &format!(
                    "Delete {} unchanged cached image files ({} of file data)? Images can download again. Settings, sign-in, logs and captures are preserved.",
                    review.files,
                    size(review.bytes)
                ),
            );
            if review.truncated {
                info(
                    ui,
                    "This review is limited to the first 4096 entries. Inspect again afterward for remaining files.",
                );
            }
            ui.add_enabled_ui(!snapshot.busy, |ui| {
                if row_button(ui, "Cancel artwork cleanup", Icon::ChevronLeft).clicked() {
                    *review_open = false;
                    actions.push(DashAction::Maintenance(Command::CancelCleanup));
                }
                if !active
                    && row_button(ui, "Delete reviewed artwork files", Icon::Refresh).clicked()
                {
                    *review_open = false;
                    actions.push(DashAction::Maintenance(Command::ConfirmArtworkCleanup(
                        review.token,
                    )));
                }
            });
        } else {
            info(ui, "Preparing the cleanup review…");
        }
        return;
    }
    if let Some(storage) = &snapshot.storage {
        ui.heading("At last inspection");
        if storage.volumes.is_empty() {
            info(ui, "Filesystem capacity reporting is unavailable.");
        }
        for volume in &storage.volumes {
            info(
                ui,
                &format!(
                    "{} · {} available / {} total",
                    volume.path.display(),
                    size(volume.space.available),
                    size(volume.space.total)
                ),
            );
        }
        if let Some(artwork) = &storage.artwork {
            info(
                ui,
                &format!(
                    "Recognised artwork cache: {} files · {}. Skipped entries: {}{}.",
                    artwork.recognised_files,
                    size(artwork.recognised_bytes),
                    artwork.skipped_entries,
                    if artwork.truncated {
                        " · scan limited to 4096 entries"
                    } else {
                        ""
                    }
                ),
            );
        } else {
            info(ui, "No artwork cache is present.");
        }
    } else {
        info(
            ui,
            "Inspect storage to read filesystem capacity and artwork-cache usage. No background scan runs automatically.",
        );
    }
    if active {
        info(
            ui,
            "Disconnect before reviewing or deleting artwork. Capacity inspection remains available.",
        );
    }
    ui.add_enabled_ui(!snapshot.busy, |ui| {
        if row_button(ui, "Inspect storage", Icon::Refresh).clicked() {
            actions.push(DashAction::Maintenance(Command::InspectStorage));
        }
        if !active
            && snapshot
                .storage
                .as_ref()
                .and_then(|s| s.artwork.as_ref())
                .is_some_and(|a| a.recognised_files > 0)
            && row_button(ui, "Review artwork cleanup", Icon::External).clicked()
        {
            *review_open = true;
            actions.push(DashAction::Maintenance(Command::ReviewArtworkCleanup));
        }
    });
}

pub(crate) fn power_modes(
    ui: &mut Ui,
    s: &mut crate::state::AppSettings,
    limits: Option<nexus_platform::perf::TdpLimits>,
    active: bool,
    status: &str,
) -> bool {
    let available = limits
        .and_then(|l| crate::power_policy::Mode::Performance.fixed_watts(l))
        .is_some();
    let mut changed = false;
    ui.heading("Streaming power mode");
    info(
        ui,
        "Separate from stream picture-quality profiles. Fixed targets are Performance 25 W, Balanced 15 W and Endurance 10 W, clamped to advertised limits. Adaptive trials keep requested video quality unchanged. Choose while disconnected; previous power is restored when streaming ends if NexusOS still owns the limit.",
    );
    if !active {
        for mode in crate::power_policy::Mode::ALL {
            if mode != crate::power_policy::Mode::Manual && !available {
                continue;
            }
            if option_row(ui, mode.label(), "", s.power_mode == mode).clicked() {
                s.power_mode = mode;
                changed = true;
            }
        }
    } else {
        info(
            ui,
            &format!(
                "Active power mode: {}. Disconnect before changing modes.",
                s.power_mode.label()
            ),
        );
    }
    if !available {
        info(
            ui,
            "Supported power-limit control is unavailable. Existing manual power-profile preferences remain available.",
        );
    }
    if s.power_mode == crate::power_policy::Mode::Adaptive {
        info(
            ui,
            if status.is_empty() {
                "Experimental and opt-in: observe first, then try at most three one-watt reductions. Missing sensors prevent reductions. Battery-life gains require hardware measurement."
            } else {
                status
            },
        );
    }
    changed
}

fn profile_settings(
    ui: &mut Ui,
    dash: &mut Dashboard,
    cx: &DashCtx<'_>,
    actions: &mut Vec<DashAction>,
) {
    use crate::session_profiles::{Operation, Review, Slot};
    info(
        ui,
        "Manual local setups. No network names are stored or detected. Saving records your choices, not a verified performance result. Profiles apply to the next connection you choose.",
    );
    info(
        ui,
        "Account, controls, audio, power limits and reporting preferences are kept separately.",
    );
    if dash.profile_review.is_none() {
        if !cx.stream.active
            && toggle_row(
                ui,
                "Ask about remembered profiles before connecting",
                cx.settings.profile_prompts,
            )
            .clicked()
        {
            actions.push(DashAction::SetProfilePrompts(!cx.settings.profile_prompts));
        }
        info(
            ui,
            "Off by default. Remember a saved setup for a source and AC/battery state inside its review. Fresh dashboard launches ask before applying; automatic reconnect and sleep recovery keep their existing settings.",
        );
        if cx.settings.profile_prompts {
            info(
                ui,
                match cx
                    .platform
                    .and_then(|p| p.battery.as_ref())
                    .and_then(|b| b.ac_online)
                {
                    Some(true) => "Latest power reading: AC connected.",
                    Some(false) => "Latest power reading: battery.",
                    None => {
                        "Power state is unavailable. Connections keep current settings until a known reading is available."
                    }
                },
            );
        }
        for context in crate::profile_matching::Context::ALL {
            if let Some(slot) = cx.settings.profile_bindings.get(context) {
                info(ui, &format!("{} → {}", context.label(), slot.label()));
            }
        }
    }
    if let Some(review) = &dash.profile_review {
        ui.heading(review.slot.label());
        info(ui, review.slot.purpose());
        info(
            ui,
            if review.slot == Slot::Previous {
                "Current setup · compare with the saved requests below:"
            } else {
                "Current setup · Save/Replace records these requests:"
            },
        );
        for line in &review.current_summary {
            info(ui, line);
        }
        if let Some(lines) = &review.saved_summary {
            info(ui, "Saved setup · Apply selects these requests:");
            for line in lines {
                info(ui, line);
            }
        } else {
            info(ui, "No setup is saved in this slot.");
        }
        info(
            ui,
            "The service decides actual quality. Presentation is a request with capability fallback. Restart after changing decoder, zero-copy, presentation or queue latency.",
        );
        if !review.is_current(cx.settings) {
            info(
                ui,
                "Settings changed. Return to All profiles and review again.",
            );
            return;
        }
        if cx.stream.active {
            info(
                ui,
                "Disconnect before saving, applying or deleting a profile.",
            );
            return;
        }
        if review.slot != Slot::Previous {
            let label = if review.saved.is_some() {
                "Replace saved profile with reviewed current setup"
            } else {
                "Save reviewed current setup"
            };
            if row_button(ui, label, Icon::Refresh).clicked() {
                actions.push(DashAction::SessionProfile {
                    review: Box::new(review.clone()),
                    operation: Operation::Save,
                });
            }
        }
        if review.saved.is_some() {
            for context in crate::profile_matching::Context::ALL {
                if context.supports(review.slot) {
                    let bound = cx.settings.profile_bindings.get(context) == Some(review.slot);
                    let label = format!(
                        "{} {}",
                        if bound {
                            "Clear remembered"
                        } else {
                            "Remember for"
                        },
                        context.label()
                    );
                    if row_button(ui, &label, Icon::Gamepad).clicked() {
                        actions.push(DashAction::BindProfile {
                            review: Box::new(review.clone()),
                            context,
                        });
                    }
                }
            }
            if row_button(ui, "Apply reviewed saved setup", Icon::Play).clicked() {
                actions.push(DashAction::SessionProfile {
                    review: Box::new(review.clone()),
                    operation: Operation::Apply,
                });
            }
            if row_button(ui, "Delete this saved profile", Icon::Refresh).clicked() {
                actions.push(DashAction::SessionProfile {
                    review: Box::new(review.clone()),
                    operation: Operation::Delete,
                });
            }
        }
    } else {
        for slot in Slot::ALL {
            let response = row_button(ui, &format!("Review {}", slot.label()), Icon::Gamepad);
            if response.clicked() {
                match Review::new(slot, cx.settings) {
                    Ok(review) => {
                        dash.open_profile_review(ui.ctx(), review);
                        dash.profile_return_focus = Some(response.id);
                    }
                    Err(message) => dash.show_toast(message, ui.ctx().input(|i| i.time)),
                }
            }
            info(
                ui,
                if cx.settings.session_profiles.get(slot).is_some() {
                    "Saved locally"
                } else {
                    "No saved setup"
                },
            );
        }
    }
}

// ----------------------------------------------------------------------------- settings

fn bluetooth_panel(
    ui: &mut Ui,
    dash: &mut Dashboard,
    cx: &DashCtx<'_>,
    actions: &mut Vec<DashAction>,
) {
    use crate::maintenance::{Command, Discovery};
    use nexus_platform::bluetooth::Action;
    let send = |actions: &mut Vec<DashAction>, action| {
        actions.push(DashAction::Maintenance(Command::Bluetooth(action)))
    };
    info(
        ui,
        "Device information stays here and refreshes on request. Discovery uses a 15-second search window; Cancel, leaving this page or starting a game requests it to stop. System confirmation can take longer.",
    );
    if !cx.maintenance.bluetooth_message.is_empty() {
        info(ui, &cx.maintenance.bluetooth_message);
    }
    if let Some(phase) = cx.maintenance.bluetooth_discovery {
        info(
            ui,
            match phase {
                Discovery::Starting => "Starting discovery…",
                Discovery::Scanning => "Searching for nearby devices…",
                Discovery::Stopping => "Stopping discovery… Waiting for confirmation.",
            },
        );
        if phase != Discovery::Stopping
            && row_button(ui, "Cancel Bluetooth discovery", Icon::Close).clicked()
        {
            actions.push(DashAction::Maintenance(Command::CancelBluetoothDiscovery));
        }
    }
    if cx.gaming_active {
        info(
            ui,
            "Finish your game before changing Bluetooth devices or power. Discovery cancellation remains available.",
        );
    }
    ui.add_enabled_ui(!cx.maintenance.busy && !cx.gaming_active, |ui| {
        if row_button(ui, "Refresh Bluetooth devices", Icon::Refresh).clicked() {
            dash.bluetooth_forget = None;
            dash.bluetooth_power_off = None;
            send(actions, Action::Refresh);
        }
        let Some(snapshot) = &cx.maintenance.bluetooth else { return };
        info(ui, "Reported at last refresh");
        for adapter in &snapshot.adapters {
            info(ui, &format!("{} · {}{}", adapter.name, if adapter.powered { "on" } else { "off or blocked" }, if adapter.discovering { " · system reports discovery active" } else { "" }));
            if dash.bluetooth_power_off.as_deref() == Some(&adapter.path) {
                let connected = snapshot.devices.iter().filter(|d| d.adapter == adapter.path && d.connected).count();
                info(ui, &format!("Turn off {}? All devices on this adapter can disconnect, including controllers and headphones. {connected} connected devices were reported. Keep touch or built-in controls available.", adapter.name));
                if row_button(ui, &format!("Confirm turn off {}", adapter.name), Icon::Close).clicked() {
                    send(actions, Action::Power { adapter: adapter.path.clone(), powered: false });
                    dash.bluetooth_power_off = None;
                }
                if row_button(ui, "Keep Bluetooth on", Icon::ChevronLeft).clicked() { dash.bluetooth_power_off = None; }
                continue;
            }
            if adapter.powered {
                if row_button(ui, &format!("Turn off {}…", adapter.name), Icon::Close).clicked() {
                    dash.bluetooth_forget = None;
                    dash.bluetooth_power_off = Some(adapter.path.clone());
                }
            } else if row_button(ui, &format!("Turn on {}", adapter.name), Icon::Refresh).clicked() {
                dash.bluetooth_power_off = None;
                dash.bluetooth_forget = None;
                send(actions, Action::Power { adapter: adapter.path.clone(), powered: true });
            }
        }
        if dash.bluetooth_power_off.is_some() { return; }
        if snapshot.adapters.iter().any(|a| a.powered) && row_button(ui, "Discover nearby devices (15 seconds)", Icon::Refresh).clicked() {
            dash.bluetooth_forget = None;
            send(actions, Action::Discover);
        }
        if snapshot.adapters.is_empty() { info(ui, "No Bluetooth adapter was reported. Check hardware, service permissions or the sandbox."); }
        for device in &snapshot.devices {
            ui.separator();
            info(ui, &format!("{} · {} · {}{}", device.name, if device.paired { "paired" } else { "not paired" }, if device.connected { "connected" } else { "disconnected" }, device.battery.map(|v| format!(" · battery {v}%")).unwrap_or_default()));
            if !snapshot.adapters.iter().any(|a| a.path == device.adapter && a.powered) { continue; }
            if dash.bluetooth_forget.as_deref() == Some(&device.path) {
                info(ui, "Forgetting removes saved pairing. Pair again to use this device; this may disconnect your controller or headphones.");
                if row_button(ui, &format!("Confirm forget {}", device.name), Icon::Close).clicked() { send(actions, Action::Forget(device.path.clone())); dash.bluetooth_forget = None; }
                if row_button(ui, "Cancel forgetting device", Icon::Settings).clicked() { dash.bluetooth_forget = None; }
                continue;
            }
            if !device.paired && row_button(ui, &format!("Pair {} (no PIN)", device.name), Icon::Gamepad).clicked() { send(actions, Action::Pair(device.path.clone())); }
            if device.paired && !device.connected && row_button(ui, &format!("Connect {}", device.name), Icon::Gamepad).clicked() { send(actions, Action::Connect(device.path.clone())); }
            if device.connected && row_button(ui, &format!("Disconnect {}", device.name), Icon::Gamepad).clicked() { send(actions, Action::Disconnect(device.path.clone())); }
            if device.paired && row_button(ui, &format!("Forget {}…", device.name), Icon::Close).clicked() { dash.bluetooth_forget = Some(device.path.clone()); }
        }
    });
    info(
        ui,
        "PIN/passkey pairing still requires Desktop Mode. A hardware radio block or denied permission can prevent power changes; the reported state is shown without assuming success. Power is never changed automatically, and no battery saving is claimed.",
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    Network,
    Bluetooth,
    Streaming,
    Intelligence,
    Profiles,
    Display,
    Controller,
    MouseKeyboard,
    System,
    Storage,
    GamingMode,
    Updates,
    Account,
    Diagnostics,
    Captures,
    Notifications,
    Accessibility,
    Continuity,
    HomeScreen,
}
impl SettingsSection {
    pub const ALL: [Self; 19] = [
        Self::Network,
        Self::Bluetooth,
        Self::Streaming,
        Self::Intelligence,
        Self::Profiles,
        Self::Display,
        Self::Controller,
        Self::MouseKeyboard,
        Self::System,
        Self::Storage,
        Self::GamingMode,
        Self::Updates,
        Self::Account,
        Self::Diagnostics,
        Self::Captures,
        Self::Notifications,
        Self::Accessibility,
        Self::Continuity,
        Self::HomeScreen,
    ];
    /// The Settings home page, grouped so related categories sit together.
    pub const GROUPS: [(&'static str, &'static [Self]); 6] = [
        (
            "Play",
            &[Self::Streaming, Self::Continuity, Self::HomeScreen],
        ),
        (
            "Device",
            &[
                Self::Controller,
                Self::MouseKeyboard,
                Self::Display,
                Self::System,
                Self::Accessibility,
            ],
        ),
        ("Connections", &[Self::Network, Self::Bluetooth]),
        ("Media & alerts", &[Self::Captures, Self::Notifications]),
        (
            "System",
            &[
                Self::GamingMode,
                Self::Updates,
                Self::Storage,
                Self::Account,
            ],
        ),
        (
            "Advanced",
            &[Self::Profiles, Self::Intelligence, Self::Diagnostics],
        ),
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Network => "Network",
            Self::Bluetooth => "Bluetooth",
            Self::Streaming => "Streaming",
            Self::Intelligence => "Nexus Intelligence",
            Self::Profiles => "Session profiles",
            Self::Display => "Display",
            Self::Controller => "Controller",
            Self::MouseKeyboard => "Mouse & keyboard",
            Self::System => "Power & appearance",
            Self::Storage => "Storage",
            Self::GamingMode => "Gaming Mode",
            Self::Updates => "Updates",
            Self::Account => "Account",
            Self::Diagnostics => "About & diagnostics",
            Self::Captures => "Captures",
            Self::Notifications => "Notifications",
            Self::Accessibility => "Accessibility",
            Self::Continuity => "Smart Resume",
            Self::HomeScreen => "Home screen",
        }
    }
    fn description(self) -> &'static str {
        match self {
            Self::Network => "Wi-Fi connections and saved networks",
            Self::Bluetooth => "Discover, pair and manage supported BlueZ devices",
            Self::Streaming => "Picture quality, decoding and playback",
            Self::Intelligence => "Optional local streaming advice",
            Self::Profiles => "Save, review and restore streaming setups",
            Self::Display => "Supported refresh modes and automatic restoration",
            Self::Controller => "Buttons, paddles and guide shortcuts",
            Self::MouseKeyboard => "Play with a mouse and keyboard, and change the keys",
            Self::System => "Streaming power limits, brightness and fullscreen",
            Self::Storage => "Filesystem space and reviewed artwork cleanup",
            Self::GamingMode => "Start NexusOS in Bazzite Gaming Mode",
            Self::Updates => "Version, download progress and restart",
            Self::Account => "Your Microsoft account and sign-out",
            Self::Diagnostics => "Stutter reports, troubleshooting and app details",
            Self::Captures => "Source screenshots, preview and reviewed deletion",
            Self::Notifications => "Local history and Do Not Disturb",
            Self::Accessibility => "Text size, contrast, motion, menu buttons and sounds",
            Self::Continuity => "Remember a connected session and review before reconnecting",
            Self::HomeScreen => "Choose which rails Home shows and in what order",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Network => Icon::Wifi,
            Self::Bluetooth => Icon::Bluetooth,
            Self::Streaming => Icon::Cloud,
            Self::Intelligence => Icon::Sparkle,
            Self::Profiles => Icon::Sliders,
            Self::Display => Icon::Monitor,
            Self::Controller => Icon::Gamepad,
            Self::MouseKeyboard => Icon::Keyboard,
            Self::System => Icon::Battery,
            Self::Storage => Icon::Drive,
            Self::GamingMode => Icon::Tv,
            Self::Updates => Icon::Download,
            Self::Account => Icon::Person,
            Self::Diagnostics => Icon::Info,
            Self::Captures => Icon::Camera,
            Self::Notifications => Icon::Bell,
            Self::Accessibility => Icon::Accessibility,
            Self::Continuity => Icon::Resume,
            Self::HomeScreen => Icon::Home,
        }
    }
}

pub fn settings(
    ui: &mut Ui,
    dash: &mut Dashboard,
    cx: &DashCtx<'_>,
    actions: &mut Vec<DashAction>,
) {
    let mut s = cx.settings.clone();
    let mut changed = false;
    let mut open_wifi = false;
    let selected = dash.settings_section;
    if selected.is_none() {
        page(ui, "settings-categories", |ui| {
            ui.set_max_width(900.0);
            page_title(ui, "Settings", "Changes save automatically.");
            let columns = if ui.available_width() >= 700.0 { 2 } else { 1 };
            let width =
                (ui.available_width().min(860.0) - 12.0 * (columns - 1) as f32) / columns as f32;
            for (group, sections) in SettingsSection::GROUPS {
                group_label(ui, group);
                for row in sections.chunks(columns) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        for &section in row {
                            ui.allocate_ui(vec2(width, 82.0), |ui| {
                                let description = if section == SettingsSection::Updates {
                                    update_text(cx.update, cx.app_version)
                                } else {
                                    section.description().to_owned()
                                };
                                if settings_card(ui, section.title(), &description, section.icon())
                                    .clicked()
                                {
                                    dash.open_settings_section(ui.ctx(), section);
                                }
                            });
                        }
                    });
                }
            }
        });
        hints(
            ui,
            &[("A", "Open category"), ("B", "Home"), ("LB/RB", "Tabs")],
        );
        return;
    }
    let selected = selected.unwrap();
    ui.horizontal(|ui| {
        ui.add_space(style::PAD);
        let back_label =
            if selected == SettingsSection::Captures && dash.capture_ui.view_key().0.is_some() {
                "Back"
            } else if selected == SettingsSection::Bluetooth
                && (dash.bluetooth_forget.is_some() || dash.bluetooth_power_off.is_some())
            {
                "Back to Bluetooth"
            } else if selected == SettingsSection::Storage && dash.cleanup_review {
                "Back to storage"
            } else if selected == SettingsSection::Profiles && dash.profile_review.is_some() {
                "All profiles"
            } else {
                "All settings"
            };
        let back = style::button(ui, back_label, Some(Icon::ChevronLeft), false, 40.0);
        if dash.profile_enter_focus {
            crate::ui::focus_nav::focus_target(ui.ctx(), back.id);
            dash.profile_enter_focus = false;
            dash.pending_focus = false;
        }
        if back.clicked() {
            if selected == SettingsSection::Bluetooth
                && cx.maintenance.bluetooth_discovery.is_some()
            {
                actions.push(DashAction::Maintenance(
                    crate::maintenance::Command::CancelBluetoothDiscovery,
                ));
            }
            dash.on_nav(ui.ctx(), super::DashNav::Back);
        }
        ui.add_space(6.0);
        style::icon_chip(
            ui,
            Rect::from_min_size(ui.cursor().min + vec2(0.0, 2.0), Vec2::splat(36.0)),
            selected.icon(),
            style::GREEN_BRIGHT,
        );
        ui.add_space(46.0);
        ui.label(
            egui::RichText::new(selected.title())
                .font(style::bold(26.0))
                .color(TEXT),
        );
    });
    let page_id = if selected == SettingsSection::Storage && dash.cleanup_review {
        "settings-storage-review".into()
    } else if selected == SettingsSection::Profiles {
        dash.profile_review
            .as_ref()
            .map(|review| format!("settings-Profiles-review-{:?}", review.slot))
            .unwrap_or_else(|| "settings-Profiles".into())
    } else {
        format!("settings-{selected:?}")
    };
    page(ui, &page_id, |ui| {
        ui.set_max_width(900.0);
        info(ui, selected.description());
        if selected == SettingsSection::Accessibility {
            for (percent, label) in [
                (100, "UI size: Standard"),
                (110, "UI size: Larger"),
                (120, "UI size: Largest"),
            ] {
                if option_row(
                    ui,
                    label,
                    "Applies immediately; small windows retain a reachable layout.",
                    s.ui_scale_percent == percent,
                )
                .clicked()
                {
                    s.ui_scale_percent = percent;
                    changed = true;
                }
            }
            if toggle_row(ui, "Reduced interface motion", s.reduced_motion).clicked() {
                s.reduced_motion = !s.reduced_motion;
                changed = true;
            }
            if toggle_row(ui, "Dynamic dashboard artwork", s.dashboard_artwork).clicked() {
                s.dashboard_artwork = !s.dashboard_artwork;
                changed = true;
            }
            if toggle_row_desc(ui, "High contrast", "Solid panels with bright borders, a thicker focus ring, brighter secondary text and a plain background.", s.high_contrast).clicked() {
                s.high_contrast = !s.high_contrast;
                changed = true;
            }
            group_label(ui, "Menu controls");
            if toggle_row_desc(ui, "Swap A and B in menus", "B selects and A goes back, in NexusOS menus only. Button hints follow; games are not affected (see Controller for in-game options).", s.menu_swap_ab).clicked() {
                s.menu_swap_ab = !s.menu_swap_ab;
                changed = true;
            }
            let repeat = crate::ui::pad_nav::RepeatSpeed::from_id(&s.nav_repeat);
            if cycle_row(
                ui,
                "Scrolling speed when holding a direction",
                repeat.label(),
            )
            .clicked()
            {
                s.nav_repeat = repeat.next().id().to_owned();
                changed = true;
            }
            if toggle_row_desc(ui, "Navigation sounds", "Soft ticks when you move around the dashboard, select or go back. They stay quiet while a game is on screen.", s.ui_sounds).clicked() {
                s.ui_sounds = !s.ui_sounds;
                changed = true;
            }
            if s.ui_sounds
                && toggle_row_desc(
                    ui,
                    "Startup sound",
                    "A short chime when NexusOS opens.",
                    s.startup_sound,
                )
                .clicked()
            {
                s.startup_sound = !s.startup_sound;
                changed = true;
            }
            if toggle_row_desc(ui, "Controller rumble in menus", "A light buzz when you press A or B in the dashboard, so selections feel physical. Never during a game.", s.menu_rumble).clicked() {
                s.menu_rumble = !s.menu_rumble;
                changed = true;
            }
        }
        if selected == SettingsSection::HomeScreen {
            info(
                ui,
                "Your greeting and Play buttons always come first. Rails with nothing to show stay hidden automatically.",
            );
            let order = crate::home_layout::normalized(&s.home_order);
            let last = order.len() - 1;
            for (i, section) in order.into_iter().enumerate() {
                let shown = !s.home_hidden.iter().any(|h| h == section.id());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.allocate_ui(vec2(560.0, 56.0), |ui| {
                        if toggle_row(ui, section.label(), shown).clicked() {
                            s.home_hidden = crate::home_layout::toggled(&s.home_hidden, section);
                            changed = true;
                        }
                    });
                    ui.add_enabled_ui(i > 0, |ui| {
                        if style::button(ui, "Up", Some(Icon::ChevronUp), false, 50.0).clicked() {
                            s.home_order = crate::home_layout::moved(&s.home_order, section, true);
                            changed = true;
                        }
                    });
                    ui.add_enabled_ui(i < last, |ui| {
                        if style::button(ui, "Down", Some(Icon::ChevronDown), false, 50.0).clicked()
                        {
                            s.home_order = crate::home_layout::moved(&s.home_order, section, false);
                            changed = true;
                        }
                    });
                });
            }
        }
        if selected == SettingsSection::Continuity {
            if toggle_row_desc(ui, "Remember connected session", "Optional local memory for the last successfully connected Xbox, cloud or PC session. Continue Playing always asks before connecting after app restart. Disabling removes the remembered session. This restores connectivity and settings, not remote game memory.", s.smart_resume).clicked() {
                s.smart_resume = !s.smart_resume;
                changed = true;
            }
            info(ui, cx.resume.message);
            if s.smart_resume && row_button(ui, "Forget remembered session", Icon::Close).clicked()
            {
                actions.push(DashAction::ForgetResume);
            }
            if toggle_row_desc(ui, "Reconnect after sleep", "Wake reconnection waits for network and matching authentication, stops after one minute, and is cancelled by a new launch. A Continue Playing request after application restart always requires review.", s.sleep_reconnect).clicked() {
                s.sleep_reconnect = !s.sleep_reconnect;
                changed = true;
            }
        }
        if selected == SettingsSection::Captures {
            super::capture_panel::show(ui, &mut dash.capture_ui, cx.captures, actions);
        }
        if selected == SettingsSection::Notifications {
            let mut settings = cx.settings.clone();
            if toggle_row_desc(ui, "Do Not Disturb", "History stays in this app session. Routine connection toasts are suppressed during gameplay. Do Not Disturb hides all notification toasts, including battery warnings; history is retained.", settings.notification_dnd).clicked() {
                settings.notification_dnd = !settings.notification_dnd;
                actions.push(DashAction::ApplySettings(settings.clone()));
            }
            for category in crate::notifications::Category::ALL {
                if toggle_row(
                    ui,
                    &format!("{} toasts", category.label()),
                    settings.notification_categories & category.bit() != 0,
                )
                .clicked()
                {
                    settings.notification_categories ^= category.bit();
                    actions.push(DashAction::ApplySettings(settings.clone()));
                }
            }
            if row_button(ui, "Clear notification history", Icon::Close).clicked() {
                actions.push(DashAction::ClearNotifications);
            }
            if cx.notifications.history.is_empty() {
                info(ui, "No notifications yet.");
            }
            for notice in cx.notifications.history.iter().rev() {
                ui.label(format!("{} · {}", notice.time, notice.category.label()));
                ui.label(&notice.text);
                ui.separator();
            }
        }
        if selected == SettingsSection::Bluetooth {
            bluetooth_panel(ui, dash, cx, actions);
        }
        if selected == SettingsSection::Storage {
            storage_panel(
                ui,
                &mut dash.cleanup_review,
                cx.maintenance,
                cx.gaming_active,
                actions,
            );
        }
        if selected == SettingsSection::Network {
            let wifi_label = match cx.wifi.current() {
                Some(n) => format!("Wi-Fi: {}", n.ssid),
                None => match cx.platform.and_then(|p| p.network.as_ref()) {
                    Some(n) if n.connected && !n.wireless => {
                        "Wi-Fi: not used (wired network)".to_owned()
                    }
                    _ => "Wi-Fi: not connected".to_owned(),
                },
            };
            if row_button(ui, &wifi_label, Icon::Globe).clicked() {
                open_wifi = true;
            }
            info(
                ui,
                "Choose a network, join a new one with the on-screen keyboard, or forget saved ones.",
            );
        }
        if selected == SettingsSection::Profiles {
            profile_settings(ui, dash, cx, actions);
        }
        if selected == SettingsSection::Intelligence {
            info(
                ui,
                "Local advice after at least 30 fresh stream observations and 30 seconds. No uploads, network probes or automatic changes. This does not benchmark the display or learn network profiles.",
            );
            if toggle_row_desc(ui, "Enable Nexus Intelligence advice", "Disabling advice clears observations and session undo. Accepted settings and any saved Previous setup are kept.", s.intelligence_enabled).clicked() {
                s.intelligence_enabled = !s.intelligence_enabled;
                changed = true;
            }
            if s.intelligence_enabled {
                for preference in crate::intelligence::Preference::ALL {
                    if option_row(ui, preference.label(), "Preference for future recommendations; individual settings stay under your control.", s.intelligence_preference == preference).clicked() && s.intelligence_preference != preference {
                        s.intelligence_preference = preference;
                        changed = true;
                    }
                }
                info(
                    ui,
                    if cx.intelligence.status.is_empty() {
                        "Connect a stream to begin observing. Review advice here after disconnecting."
                    } else {
                        &cx.intelligence.status
                    },
                );
                if let Some(recommendation) = &cx.intelligence.recommendation {
                    info(ui, recommendation.title());
                    info(ui, recommendation.explanation());
                    if !recommendation.is_current(&s) {
                        info(
                            ui,
                            "Settings changed. Reset observations before requesting new advice.",
                        );
                    }
                    info(
                        ui,
                        "Applying saves your current stream/render requests to Session profiles → Previous setup, replacing its older backup. Nothing changes if saving fails.",
                    );
                    if !cx.stream.active
                        && recommendation.is_current(&s)
                        && row_button(
                            ui,
                            "Apply recommendation for next connection",
                            Icon::Refresh,
                        )
                        .clicked()
                    {
                        actions.push(DashAction::ApplyIntelligence);
                    }
                    if cx.stream.active {
                        info(
                            ui,
                            "Disconnect before applying. No live settings will change.",
                        );
                    }
                    if row_button(ui, "Dismiss recommendation", Icon::Refresh).clicked() {
                        actions.push(DashAction::DismissIntelligence);
                    }
                }
                if !cx.stream.active
                    && cx.intelligence.can_undo(&s)
                    && row_button(ui, "Undo last adviser change", Icon::Refresh).clicked()
                {
                    actions.push(DashAction::RestoreIntelligence);
                }
                if row_button(ui, "Reset observations and undo history", Icon::Refresh).clicked() {
                    actions.push(DashAction::ResetIntelligence);
                }
            }
            ui.heading("Local observation history");
            info(
                ui,
                "Keep up to eight session observations on this device. Save both runs before choosing a comparison baseline. Nothing is uploaded or used for automatic tuning.",
            );
            if !cx.observations.persistent() {
                info(
                    ui,
                    "History is in memory only because this session has no settings file. It will not survive restart.",
                );
            }
            if cx.observations.load_failed {
                info(
                    ui,
                    "Saved history could not be read. The existing file was kept. Delete all explicitly to reset it.",
                );
            }
            if cx.stream.active {
                info(
                    ui,
                    "Disconnect to review or save history. Nothing is written during streaming.",
                );
            } else {
                if cx.observations.latest.is_some()
                    && row_button(ui, "Review latest observation", Icon::Sparkle).clicked()
                {
                    actions.push(DashAction::ReviewObservation(None));
                }
                if cx.observations.latest.is_none() {
                    info(
                        ui,
                        "With advice enabled, allow at least 30 fresh windows and 30 seconds in one uninterrupted observation segment, then disconnect. Gaps, counter resets, source or setup changes start a new segment.",
                    );
                }
                if let Some((index, entry)) = cx.observations.baseline() {
                    info(
                        ui,
                        &format!(
                            "Comparison baseline {} (cleared on restart) · {}",
                            index + 1,
                            entry.label()
                        ),
                    );
                    if row_button(ui, "Clear comparison baseline", Icon::Refresh).clicked() {
                        actions.push(DashAction::ClearObservationBaseline);
                    }
                }
                for (index, entry) in cx.observations.entries().rev() {
                    if ui
                        .scope_builder(
                            egui::UiBuilder::new()
                                .scope_id(egui::Id::unique("saved-observation-row").with(index)),
                            |ui| {
                                row_button(
                                    ui,
                                    &format!(
                                        "Review saved observation {} · {}",
                                        index + 1,
                                        entry.label()
                                    ),
                                    Icon::Sparkle,
                                )
                            },
                        )
                        .inner
                        .clicked()
                    {
                        actions.push(DashAction::ReviewObservation(Some(index)));
                    }
                }
                if (cx.observations.entries().next().is_some() || cx.observations.load_failed)
                    && row_button(ui, "Review delete all saved observations", Icon::Refresh)
                        .clicked()
                {
                    actions.push(DashAction::ReviewClearObservations);
                }
            }
        }
        if selected == SettingsSection::Streaming {
            group_label(ui, "Quality");
            info(
                ui,
                "Profiles request a quality from the Xbox service; the service decides what it actually sends.",
            );
            for p in StreamProfile::ALL {
                let selected = StreamProfile::from_id(&s.stream_profile) == p;
                if option_row(ui, p.label(), p.description(), selected).clicked() && !selected {
                    p.apply(&mut s);
                    changed = true;
                }
            }
            group_label(ui, "Remote Play");
            if toggle_row_desc(ui, "Limit Remote Play requests to 1080p", "Caps Remote Play requests at 1080p, which matches the built-in screen. Turn off and choose Maximum quality to request 1440p from your console on an external display; the console may still send less. Cloud Gaming keeps its selected profile.", s.remote_play_1080p).clicked() {
                s.remote_play_1080p = !s.remote_play_1080p;
                changed = true;
            }
            if toggle_row_desc(ui, "60 Hz screen while streaming", "In the NexusOS Gaming Mode session, asks the display for 60 Hz while a game streams, so each video frame gets one refresh and the screen uses less power. Back to normal when the stream ends. In Steam Gaming Mode, use Steam's refresh slider instead. Experimental.", s.stream_refresh_60).clicked() {
                s.stream_refresh_60 = !s.stream_refresh_60;
                changed = true;
            }
            let rates: [(u32, &str); 5] = [
                (0, "Profile default"),
                (25_000, "25 Mbps"),
                (30_000, "30 Mbps"),
                (40_000, "40 Mbps"),
                (50_000, "50 Mbps"),
            ];
            let current = rates
                .iter()
                .position(|(k, _)| *k == s.remote_play_bitrate_kbps)
                .unwrap_or(0);
            if cycle_row_desc(
                ui,
                "Remote Play bitrate",
                "Asks your console for more data per second: a sharper picture in fast scenes on strong home Wi-Fi. Profile default is 20 Mbps at 1080p. The console decides the final rate; the bitrate ceiling below still applies. Lower it if the picture stutters.",
                rates[current].1,
            )
            .clicked()
            {
                s.remote_play_bitrate_kbps = rates[(current + 1) % rates.len()].0;
                changed = true;
            }
            if toggle_row_desc(ui, "Get ready when Play is selected", "When Play on a console is highlighted, NexusOS connects to the Remote Play service early and checks that no old session is in the way, so starting is a little quicker. One small request at most every 20 seconds, never during a stream.", s.prewarm_remote_play).clicked() {
                s.prewarm_remote_play = !s.prewarm_remote_play;
                changed = true;
            }
            group_label(ui, "Playback");
            if toggle_row_desc(ui, "Reconnect automatically", "If the picture freezes, NexusOS first asks for a fresh picture; if it stays frozen for 10 seconds, or the connection drops, it reconnects on its own (up to 3 times in 5 minutes).", s.auto_reconnect).clicked() {
                s.auto_reconnect = !s.auto_reconnect;
                changed = true;
            }
            if toggle_row_desc(ui, "Smooth playback", "Holds one frame back so frames are shown evenly spaced even when Wi-Fi delivers them in bursts. Adds about one frame (17 ms at 60 fps) of delay; leave off for the lowest latency.", s.smooth_playback).clicked() {
                s.smooth_playback = !s.smooth_playback;
                changed = true;
            }
            if toggle_row(
                ui,
                "End the stream on sleep, reconnect on wake",
                s.sleep_reconnect,
            )
            .clicked()
            {
                s.sleep_reconnect = !s.sleep_reconnect;
                changed = true;
            }
            group_label(ui, "Network");
            if toggle_row_desc(
                ui,
                "Wi-Fi tuning while streaming",
                if !cfg!(target_os = "linux") || nexus_platform::wifi::helper_installed() {
                    "Turns Wi-Fi power saving off while a stream runs and back on afterwards. Power saving makes the adapter doze between packets, which shows up as stutters."
                } else {
                    "Turns Wi-Fi power saving off while a stream runs and back on afterwards. Needs a one-time setup: run `nexusos --enable-wifi-tuning` in a terminal (asks for your password once)."
                },
                s.wifi_tuning,
            )
            .clicked()
            {
                s.wifi_tuning = !s.wifi_tuning;
                changed = true;
            }
            let ceilings: [(u32, &str); 6] = [
                (0, "Profile default"),
                (5_000, "5 Mbps"),
                (10_000, "10 Mbps"),
                (15_000, "15 Mbps"),
                (20_000, "20 Mbps"),
                (30_000, "30 Mbps"),
            ];
            let current = ceilings
                .iter()
                .position(|(k, _)| *k == s.bitrate_ceiling_kbps)
                .unwrap_or(0);
            if cycle_row_desc(
                ui,
                "Bitrate ceiling",
                "A lower ceiling can steady a weak connection. Applies on the next connection; the selected profile and the Xbox service still decide the final rate.",
                ceilings[current].1,
            )
            .clicked()
            {
                s.bitrate_ceiling_kbps = ceilings[(current + 1) % ceilings.len()].0;
                changed = true;
            }
            group_label(ui, "Decoding");
            if toggle_row(ui, "Hardware video decoding (VA-API)", s.hardware_decode).clicked() {
                s.hardware_decode = !s.hardware_decode;
                s.stream_profile = "custom".into();
                changed = true;
            }
            if toggle_row_desc(ui, "Zero-copy video (experimental)", "Attempts to show hardware-decoded frames without copying them through system memory. Intended to reduce transfers; latency and battery gains need device testing. Takes effect after restarting NexusOS; it falls back to the normal path if your GPU driver refuses.", s.zero_copy_video).clicked() {
                s.zero_copy_video = !s.zero_copy_video;
                changed = true;
            }
            group_label(ui, "Experimental");
            if toggle_row_desc(ui, "High-quality video profile for Remote Play (experimental)", "Offers your console H.264 High profile, the one Cloud Gaming uses, for more detail at the same bitrate. If the console refuses, the automatic retry connects with the standard profile, so a start can take a few seconds longer.", s.remote_play_high_profile).clicked() {
                s.remote_play_high_profile = !s.remote_play_high_profile;
                changed = true;
            }
            if toggle_row_desc(
                ui,
                "Ride out Wi-Fi pauses",
                "No added delay while the connection is clean. When Wi-Fi pauses, the frames that arrive late are played out evenly instead of dropped, so the next pauses don't freeze the picture. The picture runs up to a quarter second behind during the rough patch, then catches up over a few seconds. Also works with RTP timestamp pacing set to Adaptive; other pacing choices turn it off.",
                s.gap_cushion,
            )
            .clicked()
            {
                s.gap_cushion = !s.gap_cushion;
                changed = true;
            }
            if toggle_row_desc(ui, "Faster loss recovery on home networks (experimental)", "When the connection round trip is under 20 ms, lost video packets are asked for again after 20\u{2013}40 ms instead of 40 ms, so brief glitches clear sooner. Longer connections are unchanged.", s.fast_local_recovery).clicked() {
                s.fast_local_recovery = !s.fast_local_recovery;
                changed = true;
            }
            if toggle_row_desc(
                ui,
                "RTP timestamp pacing (experimental)",
                "Timestamp pacing overrides Smooth playback while enabled. Frames without verified timestamps use bounded arrival timing. Changes clear old queued output; actual display timing depends on the compositor.",
                s.timestamp_pacing,
            )
            .clicked()
            {
                s.timestamp_pacing = !s.timestamp_pacing;
                changed = true;
            }
            if s.timestamp_pacing {
                for (id, label, detail) in [
                    (
                        "ultra",
                        "Ultra Low Latency",
                        "Release decoded frames immediately, with no extra pacing queue.",
                    ),
                    (
                        "balanced",
                        "Balanced pacing",
                        "Map media timestamps to release deadlines, with at most one frame of extra holding.",
                    ),
                    (
                        "smooth",
                        "Smooth pacing",
                        "Allow up to two frames of extra holding for a steadier release cadence.",
                    ),
                    (
                        "adaptive",
                        "Adaptive pacing",
                        "Adjust between zero and two frames with observation windows and cooldowns.",
                    ),
                ] {
                    if option_row(ui, label, detail, s.pacing_preference == id).clicked()
                        && s.pacing_preference != id
                    {
                        s.pacing_preference = id.into();
                        changed = true;
                    }
                }
            }
            if toggle_row_desc(ui, "Adaptive network recovery (experimental)", "Uses repeated packet loss, recovery requests and assembly delays to adjust the bitrate ceiling. Learns bounded incomplete-frame recovery windows from packets arriving after NACK. Includes stability windows and cooldowns. Off by default; applies on the next connection.", s.adaptive_network).clicked() {
                s.adaptive_network = !s.adaptive_network;
                changed = true;
            }
            group_label(ui, "Diagnostics");
            if toggle_row(ui, "Show streaming diagnostics", s.hud_enabled).clicked() {
                s.hud_enabled = !s.hud_enabled;
                changed = true;
            }
            if row_button(
                ui,
                "Advanced streaming & controller settings",
                Icon::Settings,
            )
            .clicked()
            {
                actions.push(DashAction::OpenAdvancedSettings);
            }
        }
        if selected == SettingsSection::Controller {
            group_label(ui, "In games");
            if toggle_row(ui, "Swap A and B in games", s.swap_ab).clicked() {
                s.swap_ab = !s.swap_ab;
                changed = true;
            }
            if s.swap_ab {
                info(
                    ui,
                    "On: A acts as B and B as A inside games (the NexusOS menus are unchanged).",
                );
            }
            info(
                ui,
                "If Remote Play ignores handheld input, try turning off any controller connected directly to the Xbox. For menu buttons, see Accessibility.",
            );
            group_label(ui, "Guide button");
            let intercept = s.guide_button != "console";
            if option_row(
            ui,
            "Guide button opens the NexusOS guide",
            "Command Center / Xbox button. Use \"Press Xbox button on console\" in the guide for the console's own guide.",
            intercept,
        )
        .clicked()
        {
            s.guide_button = "guide".into();
            changed = true;
        }
            if option_row(
                ui,
                "Guide button goes to the console",
                "Open the NexusOS guide with View + Menu instead.",
                !intercept,
            )
            .clicked()
            {
                s.guide_button = "console".into();
                s.guide_chord = true;
                changed = true;
            }
            if toggle_row(ui, "View + Menu opens the NexusOS guide", s.guide_chord).clicked() {
                s.guide_chord = !s.guide_chord;
                if !s.guide_chord && s.guide_button == "console" {
                    // Keep at least one way into the guide.
                    s.guide_button = "guide".into();
                }
                changed = true;
            }
            group_label(ui, "Back paddles");
            for (label, value) in [
                ("M1 paddle (left, rear)", &mut s.paddle_left),
                ("M2 paddle (right, rear)", &mut s.paddle_right),
            ] {
                let current = nexus_input::system_buttons::PaddleAction::label_for(value);
                if cycle_row(ui, label, current).clicked() {
                    let choices = &nexus_input::system_buttons::PADDLE_CHOICES;
                    let i = choices
                        .iter()
                        .position(|(id, _)| *id == value.as_str())
                        .unwrap_or(0);
                    *value = choices[(i + 1) % choices.len()].0.to_owned();
                    changed = true;
                }
            }
            info(
                ui,
                "ROG Ally: Command Center opens the guide, Armoury Crate opens quick settings. Paddles need InputPlumber or Handheld Daemon in Xbox Elite mode.",
            );
            group_label(ui, "Gyro aiming (experimental)");
            {
                use nexus_input::gyro::GyroMode;
                let mode = GyroMode::from_name(&s.gyro_mode);
                if cycle_row(ui, "Gyro aiming", mode.label()).clicked() {
                    let i = GyroMode::ALL.iter().position(|m| *m == mode).unwrap_or(0);
                    s.gyro_mode = GyroMode::ALL[(i + 1) % GyroMode::ALL.len()]
                        .as_str()
                        .to_owned();
                    changed = true;
                }
                if mode != GyroMode::Off {
                    if cycle_row(ui, "Gyro strength", &format!("{:.2}×", s.gyro_sensitivity))
                        .clicked()
                    {
                        const STEPS: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0];
                        let i = STEPS
                            .iter()
                            .position(|v| (*v - s.gyro_sensitivity).abs() < 1e-6)
                            .unwrap_or(3);
                        s.gyro_sensitivity = STEPS[(i + 1) % STEPS.len()];
                        changed = true;
                    }
                    if toggle_row(ui, "Invert gyro left and right", s.gyro_invert_x).clicked() {
                        s.gyro_invert_x = !s.gyro_invert_x;
                        changed = true;
                    }
                    if toggle_row(ui, "Invert gyro up and down", s.gyro_invert_y).clicked() {
                        s.gyro_invert_y = !s.gyro_invert_y;
                        changed = true;
                    }
                }
                info(
                    ui,
                    "Turn and tilt the handheld to nudge the right stick, for fine aiming in games that only know a controller. Uses the built-in motion sensor (ROG Ally, Steam Deck, Legion Go). In Steam Game Mode, turn off Steam's own gyro for NexusOS so the two don't add up. Not tested on every device yet.",
                );
            }
            info(
                ui,
                "In Steam Gaming Mode, Steam may capture the Xbox button; use View + Menu there.",
            );
            group_label(ui, "Desktop Mode");
            if toggle_row_desc(ui, "Desktop Mode: open through Steam", "In Desktop Mode Steam applies its desktop controller layout to apps it didn't start, so buttons act wrongly. With this on, NexusOS asks Steam to start it (needs the NexusOS Steam shortcut).", s.desktop_via_steam).clicked() {
                s.desktop_via_steam = !s.desktop_via_steam;
                changed = true;
            }
        }
        if selected == SettingsSection::MouseKeyboard {
            changed |= mouse_keyboard_settings(ui, dash, &mut s);
        }
        if selected == SettingsSection::Display {
            info(ui, "Local image processing · stream quality is unchanged");
            for preset in crate::image_profiles::Preset::ALL {
                let selected = crate::image_profiles::Preset::selected(&s) == Some(preset);
                if option_row(ui, preset.label(), preset.description(), selected).clicked()
                    && !selected
                {
                    preset.apply(&mut s);
                    changed = true;
                }
            }
            if s.upscale_enabled
                && toggle_row_desc(
                    ui,
                    "Sharpen when not upscaling",
                    "When the stream already matches your screen (1080p on a 1080p handheld) FSR has nothing to upscale; this still applies its RCAS sharpening in one light pass.",
                    s.sharpen_native,
                )
                .clicked()
            {
                s.sharpen_native = !s.sharpen_native;
                changed = true;
            }
            if crate::image_profiles::Preset::selected(&s).is_none() {
                info(
                    ui,
                    "Custom image settings are active. Advanced settings keep their existing values until you choose a preset.",
                );
            }
            info(
                ui,
                "Compare GPU timing and battery discharge under the same scene. These presets do not claim measured battery savings or change settings automatically.",
            );
            if let Some(platform) = cx.platform {
                let refresh = &platform.refresh;
                if refresh.available {
                    if row_button(ui, "Detect supported refresh rates", Icon::Refresh).clicked() {
                        actions.push(DashAction::Platform(
                            nexus_platform::status::PlatformCommand::QueryRefresh,
                        ));
                    }
                    if let Some(display) = &refresh.display {
                        info(
                            ui,
                            &format!(
                                "{}×{} · {:.3} Hz (reported by KScreen)",
                                display.current.width,
                                display.current.height,
                                f64::from(display.current.millihz) / 1000.0
                            ),
                        );
                        if display.vrr_capable == Some(true) {
                            info(
                                ui,
                                "VRR capability reported. NexusOS leaves VRR policy unchanged.",
                            );
                        }
                        if !refresh.guard_active {
                            for hz in [40, 60, 120] {
                                if display.choose(hz, false).is_some()
                                    && row_button(ui, &format!("Preview {hz} Hz"), Icon::Monitor)
                                        .clicked()
                                {
                                    actions.push(DashAction::Platform(
                                        nexus_platform::status::PlatformCommand::PreviewRefresh {
                                            hz,
                                            match_stream: false,
                                        },
                                    ));
                                }
                            }
                        }
                    }
                    if refresh.preview
                        && row_button(ui, "Keep refresh for this session", Icon::Check).clicked()
                    {
                        actions.push(DashAction::Platform(
                            nexus_platform::status::PlatformCommand::ConfirmRefresh,
                        ));
                    }
                    if refresh.guard_active
                        && row_button(ui, "Restore previous refresh", Icon::Refresh).clicked()
                    {
                        actions.push(DashAction::Platform(
                            nexus_platform::status::PlatformCommand::RestoreRefresh,
                        ));
                    }
                    if (refresh.display.is_some() || s.match_stream_refresh)
                        && toggle_row(
                            ui,
                            "Match stream refresh (preview on connection)",
                            s.match_stream_refresh,
                        )
                        .clicked()
                    {
                        s.match_stream_refresh = !s.match_stream_refresh;
                        changed = true;
                    }
                    info(
                        ui,
                        "Uses a supported integer multiple at the current resolution, preferring the lowest rate to limit display work. Confirm in the guide within 15 seconds. Previous refresh returns when the stream ends or NexusOS exits, including a main-app crash.",
                    );
                    if !refresh.message.is_empty() {
                        info(ui, &refresh.message);
                    }
                } else {
                    info(
                        ui,
                        "Refresh switching is unavailable in this session: a supported restorable display interface was not detected. Use system display settings. NexusOS does not write Gamescope's global private refresh override.",
                    );
                }
            } else {
                info(ui, "Display capability information is unavailable.");
            }
        }
        if selected == SettingsSection::System {
            if let Some(platform) = cx.platform {
                battery_measurements(
                    ui,
                    platform.battery.as_ref(),
                    platform.battery_discharge,
                    platform
                        .battery_sampled_at
                        .is_some_and(|at| at.elapsed() <= std::time::Duration::from_secs(15)),
                    actions,
                );
                changed |= power_modes(ui, &mut s, platform.tdp, cx.stream.active, cx.power_status);
                if s.power_mode == crate::power_policy::Mode::Manual
                    && let Some(profiles) = &platform.profiles
                {
                    info(
                        ui,
                        &format!(
                            "Current power profile: {}",
                            nexus_platform::perf::profile_label(&profiles.active)
                        ),
                    );
                    let mut options =
                        vec![(String::new(), "Don't change while streaming".to_owned())];
                    options.extend(profiles.available.iter().map(|p| {
                        (
                            p.clone(),
                            format!(
                                "While streaming: {}",
                                nexus_platform::perf::profile_label(p)
                            ),
                        )
                    }));
                    for (id, label) in options {
                        if option_row(ui, &label, "", s.stream_power_profile == id).clicked() {
                            s.stream_power_profile = id;
                            changed = true;
                        }
                    }
                } else if s.power_mode == crate::power_policy::Mode::Manual {
                    info(
                        ui,
                        "Power profiles are unavailable through supported system services.",
                    );
                }
                if let Some(tdp) = &platform.tdp {
                    info(
                        ui,
                        &format!(
                            "Power limit now: {} W{}",
                            tdp.current,
                            if tdp.max > tdp.min {
                                format!(" (this device: {}–{} W)", tdp.min, tdp.max)
                            } else {
                                String::new()
                            }
                        ),
                    );
                    let choices = tdp_choices(tdp);
                    let label = if s.stream_tdp_watts == 0 {
                        "Don't change".to_owned()
                    } else {
                        format!("{} W", s.stream_tdp_watts)
                    };
                    if s.power_mode == crate::power_policy::Mode::Manual
                        && cycle_row(ui, "Power limit while streaming", &label).clicked()
                    {
                        let i = choices
                            .iter()
                            .position(|w| *w == s.stream_tdp_watts)
                            .unwrap_or(0);
                        s.stream_tdp_watts = choices[(i + 1) % choices.len()];
                        changed = true;
                    }
                    info(
                        ui,
                        "This sets the APU power limit, not total battery draw. It is restored when the stream ends. Choose a limit that keeps playback smooth.",
                    );
                } else if s.stream_tdp_watts > 0 {
                    info(
                        ui,
                        "Power limit: not available on this system (steamos-manager not found).",
                    );
                }
                if let Some(b) = &platform.backlight {
                    info(
                        ui,
                        &format!(
                            "Brightness {:.0}% — adjust in the guide during play.",
                            b.fraction() * 100.0
                        ),
                    );
                }
            }
            if toggle_row(ui, "Start in fullscreen", s.fullscreen).clicked() {
                s.fullscreen = !s.fullscreen;
                changed = true;
            }
        }
        if selected == SettingsSection::GamingMode {
            let boot = cx.boot_session;
            if !boot.available {
                info(
                    ui,
                    "Starting NexusOS instead of Steam needs Bazzite's Gaming Mode (gamescope-session-plus); not found on this system.",
                );
            } else if !boot.installed && !boot.enabled {
                info(
                    ui,
                    "Install NexusOS first (in Desktop Mode: run the AppImage with --install), then this option appears.",
                );
            } else {
                let label = if cx.boot_session_busy {
                    "Start NexusOS instead of Steam (working…)"
                } else {
                    "Start NexusOS instead of Steam in Gaming Mode"
                };
                if toggle_row(ui, label, boot.enabled).clicked() && !cx.boot_session_busy {
                    actions.push(DashAction::SetBootSession(!boot.enabled));
                }
                info(
                    ui,
                    "Takes effect the next time Gaming Mode starts. Steam is always one step away: guide › Switch to Steam, and NexusOS falls back to Steam automatically if it fails to start three times.",
                );
                if boot.enabled && boot.safe_mode {
                    info(
                        ui,
                        "Safe mode: NexusOS failed to start repeatedly, so Gaming Mode is using Steam. Turn this off and on again to retry.",
                    );
                }
            }
        }
        if selected == SettingsSection::Updates {
            install_offer(ui, cx, actions);
            ui.heading("NexusOS application updates");

            info(ui, &update_text(cx.update, cx.app_version));
            if let crate::updater::UpdateStatus::Downloading { done, total, .. } = cx.update
                && *total > 0
            {
                ui.add(
                    egui::ProgressBar::new((*done as f64 / *total as f64).clamp(0.0, 1.0) as f32)
                        .show_percentage()
                        .desired_width(ui.available_width().min(860.0)),
                );
            }
            if cx.gaming_active {
                info(
                    ui,
                    "Finish your game before installing or restarting. You can keep browsing these settings.",
                );
            }
            match cx.update {
                crate::updater::UpdateStatus::Builds(choices) => {
                    info(
                        ui,
                        "Choose a stable build to review. Selecting a build does not install it.",
                    );
                    for choice in choices {
                        let label = if choice.tag.trim_start_matches('v') == cx.app_version {
                            format!("Review {} · current build", choice.tag)
                        } else {
                            format!("Review {}", choice.tag)
                        };
                        if row_button(ui, &label, Icon::Refresh).clicked() {
                            actions.push(DashAction::SelectBuild(choice.tag.clone()));
                        }
                    }
                }
                crate::updater::UpdateStatus::Available { notes, .. }
                | crate::updater::UpdateStatus::Selected { notes, .. } => {
                    if !notes.trim().is_empty() {
                        info(ui, notes.trim());
                    }
                    if ui
                        .add_enabled_ui(!cx.gaming_active, |ui| {
                            row_button(ui, "Download and install", Icon::External)
                        })
                        .inner
                        .clicked()
                    {
                        actions.push(DashAction::InstallUpdate);
                    }
                }
                crate::updater::UpdateStatus::Ready { .. } => {
                    if ui
                        .add_enabled_ui(!cx.gaming_active, |ui| {
                            row_button(ui, "Restart NexusOS now", Icon::Play)
                        })
                        .inner
                        .clicked()
                    {
                        actions.push(DashAction::RestartForUpdate);
                    }
                }
                crate::updater::UpdateStatus::Checking
                | crate::updater::UpdateStatus::Downloading { .. }
                | crate::updater::UpdateStatus::Verifying { .. }
                | crate::updater::UpdateStatus::Installing { .. }
                | crate::updater::UpdateStatus::Unsupported(_) => {}
                _ => {
                    if row_button(ui, "Check for updates", Icon::Refresh).clicked() {
                        actions.push(DashAction::CheckForUpdate);
                    }
                }
            }
            let can_browse = !cx.gaming_active
                && !matches!(
                    cx.update,
                    crate::updater::UpdateStatus::Checking
                        | crate::updater::UpdateStatus::Downloading { .. }
                        | crate::updater::UpdateStatus::Verifying { .. }
                        | crate::updater::UpdateStatus::Installing { .. }
                        | crate::updater::UpdateStatus::Ready { .. }
                        | crate::updater::UpdateStatus::Unsupported(_)
                );
            if ui
                .add_enabled_ui(can_browse, |ui| {
                    row_button(ui, "Choose another build / roll back", Icon::Refresh)
                })
                .inner
                .clicked()
            {
                actions.push(DashAction::BrowseBuilds);
            }
            info(
                ui,
                "Startup update checks only notify you. Older builds are installed only when you choose Download and install; your settings and sign-in are kept.",
            );
            if toggle_row_desc(ui, "Check for updates at start-up", "Updates come from the project's GitHub releases and are only installed when you choose; each download is checked against the release's SHA-256 checksum.", s.update_check).clicked() {
                s.update_check = !s.update_check;
                changed = true;
            }
            ui.separator();
            ui.heading("Bazzite system deployments");
            info(
                ui,
                "Separate from NexusOS application updates. Read-only status uses the host's supported rpm-ostree interface; it does not download, deploy or rebase the OS.",
            );
            ui.add_enabled_ui(!cx.gaming_active && !cx.maintenance.busy, |ui| {
                if row_button(ui, "Inspect Bazzite deployments", Icon::Refresh).clicked() {
                    actions.push(DashAction::Maintenance(
                        crate::maintenance::Command::InspectSystemUpdates,
                    ));
                }
            });
            if !cx.maintenance.system_updates_message.is_empty() {
                info(ui, &cx.maintenance.system_updates_message);
            }
            if let Some(status) = &cx.maintenance.system_updates {
                for deployment in &status.deployments {
                    info(
                        ui,
                        &format!(
                            "{} · {}{}{}",
                            deployment
                                .version
                                .as_deref()
                                .unwrap_or("Version unavailable"),
                            if deployment.booted {
                                "running"
                            } else {
                                "saved deployment"
                            },
                            if deployment.staged {
                                " · staged for restart"
                            } else {
                                ""
                            },
                            if deployment.pinned { " · pinned" } else { "" }
                        ),
                    );
                }
                if let Some(version) = &status.cached_update {
                    info(
                        ui,
                        &format!(
                            "Cached update metadata: {version}. Its age and current remote availability are unknown."
                        ),
                    );
                }
            }
            info(
                ui,
                "For system upgrades or rollback use Bazzite's installed updater. Saved deployments can be selected from the supported boot recovery menu. NexusOS does not switch OS channels or automatically restart the device.",
            );
        }
        if selected == SettingsSection::Account {
            if cx.authenticated {
                let who = cx
                    .consoles
                    .profile
                    .as_ref()
                    .map(|p| format!("Signed in as {}", p.gamertag))
                    .unwrap_or_else(|| "Signed in with Microsoft".into());
                info(ui, &who);
                if toggle_row_desc(ui, "Show friends and achievements", "Reads your friend list, their online status and your achievements from Xbox Live while you look at them. Nothing is posted or stored.", s.social_enabled).clicked() {
                    s.social_enabled = !s.social_enabled;
                    changed = true;
                    if !s.social_enabled {
                        actions.push(DashAction::Social(crate::social::SocialCommand::Forget));
                    }
                }
                if row_button(ui, "Sign out", Icon::SignOut).clicked() {
                    actions.push(DashAction::SignOut);
                }
            } else {
                info(
                    ui,
                    "Offline access. Stored Microsoft credentials are preserved; sign in to use Xbox services.",
                );
                if row_button(ui, "Sign in with Microsoft", Icon::External).clicked() {
                    actions.push(DashAction::SignIn);
                }
            }
        }
        if selected == SettingsSection::Diagnostics {
            info(ui, &format!("NexusOS {}", cx.app_version));
            info(ui, &format!("Install: {}", cx.install));
            if cfg!(target_os = "linux") {
                info(
                    ui,
                    if nexus_platform::wifi::helper_installed() {
                        "Wi-Fi tuning: set up, power saving goes off while you stream"
                    } else {
                        "Wi-Fi tuning: not set up, so Wi-Fi power saving stays on during streams \
                         and can cause stutters. Run `nexusos --enable-wifi-tuning` once in Desktop Mode."
                    },
                );
            }
            if let Some(limit) =
                nexus_platform::network::receive_buffer_limit(&nexus_platform::SysRoot::default())
            {
                let kb = limit / 1024;
                if limit >= nexus_platform::network::STREAM_RECEIVE_BUFFER {
                    info(
                        ui,
                        &format!("Network receive buffer limit: {kb} KB, enough for streams"),
                    );
                } else {
                    info(
                        ui,
                        &format!(
                            "Network receive buffer limit: {kb} KB, too small for a keyframe burst. \
                             Run `nexusos --enable-network-buffers` once in Desktop Mode to allow 4 MB."
                        ),
                    );
                }
            }
            if !cx.stream_check.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("Stream check")
                        .font(style::font(16.0))
                        .strong(),
                );
                for line in cx.stream_check.lines() {
                    info(ui, line);
                }
                info(
                    ui,
                    "Measurements only, kept on this device. A photo of this is enough to tell what caused the stutters.",
                );
                ui.add_space(6.0);
            }
            report_problem(ui, dash, actions);
            if row_button(
                ui,
                &format!("Stutter trigger: {} ms", s.stutter_threshold_ms),
                Icon::Gauge,
            )
            .clicked()
            {
                s.stutter_threshold_ms = match s.stutter_threshold_ms {
                    50 => 100,
                    100 => 250,
                    _ => 50,
                };
                changed = true;
            }
            info(
                ui,
                "Record pipeline gaps at or above this limit, with a minimum of two requested frame intervals. Actual display timing is unavailable. Mark perceived stutters from the guide or a configured paddle.",
            );

            if let Some(p) = cx.platform {
                let sys = &p.system;
                info(
                    ui,
                    &format!(
                        "{} · {} {} · session: {:?} · input: {:?}",
                        sys.device.label(),
                        sys.os_name,
                        sys.os_version,
                        sys.session,
                        sys.input_manager
                    ),
                );
            }
            if let Some(path) = cx.log_path {
                info(ui, &format!("Log: {}", path.display()));
            }
            if toggle_row_desc(ui, "Automatically submit stutter reports", "Opt-in public GitHub issues with structured timing/counter and battery/network-quality measurements, version and OS. No account/network identifiers or gameplay media. Uploads wait until gameplay ends; limited to one per hour and three per day. GitHub setup is required.", s.auto_submit_stutters).clicked() {
                s.auto_submit_stutters = !s.auto_submit_stutters;
                changed = true;
            }
            if row_button(ui, "Set up GitHub reporting", Icon::External).clicked() {
                actions.push(DashAction::ConfigureReporting);
            }
            if row_button(ui, "Preview stutter report", Icon::Gauge).clicked() {
                actions.push(DashAction::PreviewStutterReport);
            }
            if row_button(
                ui,
                if cx.stream.active {
                    "Queue current stutter report"
                } else {
                    "Submit saved stutter report"
                },
                Icon::External,
            )
            .clicked()
            {
                actions.push(DashAction::SubmitStutterReport);
            }
            info(ui, &format!("Upload status: {}", cx.reporting_status));
            if row_button(ui, "Save logs", Icon::External).clicked() {
                actions.push(DashAction::ExportDiagnostics);
            }
            info(
                ui,
                "Saves a system check and the recent logs into one file in your Downloads folder, to send when something goes wrong. Never includes tokens, account identifiers or console IDs.",
            );
            if row_button(ui, "Exit NexusOS", Icon::Close).clicked() {
                actions.push(DashAction::Exit);
            }
            info(
                ui,
                "NexusOS is an independent project. It is not affiliated with or endorsed by Microsoft, Xbox, ASUS or Bazzite.",
            );
        }
    });
    if changed {
        actions.push(DashAction::ApplySettings(s));
    }
    if open_wifi {
        dash.open_wifi();
        actions.push(DashAction::Wifi(crate::wifi::WifiCommand::Refresh));
    }
    let _ = PlatformCommand::Refresh;
    hints(ui, &[("A", "Select"), ("B", "Back"), ("LB/RB", "Tabs")]);
}

/// Settings › Updates: install a downloaded AppImage without a terminal.
fn install_offer(ui: &mut Ui, cx: &DashCtx<'_>, actions: &mut Vec<DashAction>) {
    let status = cx.self_install;
    if !status.offer && status.result.is_none() && !status.busy {
        return;
    }
    group_label(ui, "Install");
    if status.busy {
        info(ui, "Installing NexusOS…");
    } else if status.offer {
        info(
            ui,
            "You're running NexusOS straight from the download. Install it to keep it in your app menu, update it from here and roll back if a build misbehaves. Everything stays in your home folder.",
        );
        if row_button(ui, "Install NexusOS", Icon::Download).clicked() {
            actions.push(DashAction::SelfInstall { steam: false });
        }
        if row_button(ui, "Install and add to Steam Game Mode", Icon::Download).clicked() {
            actions.push(DashAction::SelfInstall { steam: true });
        }
        info(
            ui,
            "Adding to Steam needs Steam closed: in Desktop Mode, quit Steam first. NexusOS then shows up in your Game Mode library.",
        );
    }
    match &status.result {
        Some(Ok(text)) => info(
            ui,
            &format!("{text}\nOpen NexusOS from your app menu or Game Mode from now on."),
        ),
        Some(Err(text)) => info(ui, &format!("Install didn't finish: {text}")),
        None => {}
    }
}

/// Settings › Diagnostics: save logs and show a QR code for a pre-filled problem report.
fn report_problem(ui: &mut Ui, dash: &mut Dashboard, actions: &mut Vec<DashAction>) {
    if row_button(ui, "Report a problem", Icon::External).clicked() {
        actions.push(DashAction::ReportProblem);
    }
    let Some((url, qr)) = &dash.report_link else {
        info(
            ui,
            "Saves your logs and shows a code to scan with your phone. It opens a problem report on GitHub with your device and version filled in; attach the log file from Downloads.",
        );
        return;
    };
    let side = 236.0_f32;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().min(860.0), side + 20.0),
        egui::Sense::hover(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Image, true, "QR code for a problem report")
    });
    let square =
        egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 10.0), egui::vec2(side, side));
    crate::problem_report::paint_qr(ui.painter(), square, qr);
    let text_rect = egui::Rect::from_min_max(
        egui::pos2(square.right() + 28.0, square.top() + 6.0),
        egui::pos2(rect.right(), square.bottom()),
    );
    let mut text_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    text_ui.label(
        egui::RichText::new("Scan with your phone")
            .font(crate::theme::font_w(18.0, crate::theme::Weight::Bold)),
    );
    text_ui.add_space(8.0);
    text_ui.label(
        egui::RichText::new("1. The code opens a problem report with your device and version filled in.\n2. Your logs are saved to the Downloads folder on this device. Look the file over, then attach it to the report.\n3. Say what you were doing and what went wrong.")
            .font(crate::theme::font(14.0))
            .color(crate::theme::TEXT_SECONDARY),
    );
    text_ui.add_space(8.0);
    text_ui.label(
        egui::RichText::new(url.as_str())
            .font(crate::theme::font(11.0))
            .color(crate::theme::TEXT_TERTIARY),
    );
}

/// Power limits to cycle through: "don't change", then common values in the device range.
/// Mouse look speeds Settings cycles through.
pub const MOUSE_SPEEDS: [f64; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
/// How long a key row waits for a key.
pub const REBIND_WAIT_SECS: f64 = 6.0;

/// Settings › Mouse & keyboard. Returns true when a setting changed.
fn mouse_keyboard_settings(
    ui: &mut Ui,
    dash: &mut Dashboard,
    s: &mut crate::state::AppSettings,
) -> bool {
    use nexus_input::mkb::{ACTIONS, KeyMap, MkbMode};
    use nexus_proto::input::keys::display_name;
    let mut changed = false;
    let mut map = KeyMap::from_saved(&s.key_map);

    // A key row is waiting: the next key, mouse button or wheel notch is its new key.
    if let Some((action, since)) = dash.mkb_rebind {
        let now = ui.input(|i| i.time);
        let pressed = ui.input_mut(take_rebind_key);
        match pressed {
            Some(key) if map.rebind(action, key) => {
                s.key_map = map.to_saved();
                changed = true;
                dash.mkb_rebind = None;
            }
            // F1 (the guide key) can't be bound: it cancels.
            Some(_) => dash.mkb_rebind = None,
            None if now - since > REBIND_WAIT_SECS => dash.mkb_rebind = None,
            None => ui
                .ctx()
                .request_repaint_after(std::time::Duration::from_millis(250)),
        }
    }

    group_label(ui, "In games");
    let mode = MkbMode::from_name(&s.mkb_mode);
    for (choice, detail) in [
        (
            MkbMode::Auto,
            "The real mouse and keyboard in cloud games that support them, a controller everywhere else.",
        ),
        (
            MkbMode::Controller,
            "Keys and the mouse always act as a controller, using the keys below.",
        ),
        (MkbMode::Off, "Only controllers play games."),
    ] {
        if option_row(ui, choice.label(), detail, mode == choice).clicked() && mode != choice {
            s.mkb_mode = choice.as_str().into();
            changed = true;
        }
    }
    info(
        ui,
        "In a stream, click the game to hand it your mouse. F1 opens the guide and frees the mouse. Xbox Remote Play only takes a controller, so there keys and the mouse always act as one.",
    );
    if mode != MkbMode::Off {
        group_label(ui, "Mouse as the right stick");
        let speed = format!("{:.2}×", s.mouse_sensitivity)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned();
        let speed = if speed.ends_with('×') {
            speed
        } else {
            format!("{speed}×")
        };
        if cycle_row_desc(
            ui,
            "Look speed",
            "How fast the mouse turns the camera when it acts as a controller.",
            &speed,
        )
        .clicked()
        {
            let i = MOUSE_SPEEDS
                .iter()
                .position(|v| *v > s.mouse_sensitivity + 1e-6)
                .unwrap_or(0);
            s.mouse_sensitivity = MOUSE_SPEEDS[i];
            changed = true;
        }
        if toggle_row(ui, "Invert mouse look", s.mouse_invert_y).clicked() {
            s.mouse_invert_y = !s.mouse_invert_y;
            changed = true;
        }
        group_label(ui, "Keys");
        info(
            ui,
            "Select an action, then press the key or mouse button for it. F1 cancels. These keys apply whenever keys act as a controller.",
        );
        for action in ACTIONS {
            let waiting = dash.mkb_rebind.map(|(a, _)| a) == Some(action.id);
            let keys = map.keys_for(action.id);
            let value = if waiting {
                "Press a key…".to_owned()
            } else if keys.is_empty() {
                "Not set".to_owned()
            } else {
                keys.iter()
                    .map(|k| display_name(k))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            if cycle_row(ui, action.label, &value).clicked() && dash.mkb_rebind.is_none() {
                dash.mkb_rebind = Some((action.id, ui.input(|i| i.time)));
            }
        }
        if !map.is_default() && row_button(ui, "Reset keys to default", Icon::Refresh).clicked() {
            map = KeyMap::default();
            s.key_map = map.to_saved();
            dash.mkb_rebind = None;
            changed = true;
        }
    }
    if let Some((action, _)) = dash.mkb_rebind {
        rebind_overlay(ui, nexus_input::mkb::action_label(action).unwrap_or(action));
    }
    changed
}

/// Takes the first key press, mouse button press or wheel notch out of the frame's
/// input, by key-map name.
fn take_rebind_key(input: &mut egui::InputState) -> Option<&'static str> {
    let mut found = None;
    input.events.retain(|event| {
        if found.is_some() {
            return true;
        }
        found = match event {
            egui::Event::Key {
                key,
                physical_key,
                pressed: true,
                repeat: false,
                ..
            } => Some(crate::ui::stream_view::key_name(*key, *physical_key)),
            egui::Event::PointerButton {
                button,
                pressed: true,
                ..
            } => Some(crate::ui::stream_view::mouse_button_name(*button)),
            egui::Event::MouseWheel { delta, .. } if delta.y > 0.0 => Some("WheelUp"),
            egui::Event::MouseWheel { delta, .. } if delta.y < 0.0 => Some("WheelDown"),
            _ => return true,
        };
        false
    });
    found
}

/// Covers the screen while a key row waits, so the click that sets a mouse button
/// doesn't also press a row.
fn rebind_overlay(ui: &mut Ui, action: &str) {
    let screen = ui.ctx().content_rect();
    egui::Area::new(egui::Id::unique("nexus-mkb-rebind"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ui.ctx(), |ui| {
            let response = ui.allocate_rect(screen, egui::Sense::click());
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha(170));
            let text = format!("Press the key or mouse button for {action}");
            ui.painter().text(
                screen.center() - vec2(0.0, 14.0),
                Align2::CENTER_CENTER,
                text,
                style::font(22.0),
                TEXT,
            );
            ui.painter().text(
                screen.center() + vec2(0.0, 22.0),
                Align2::CENTER_CENTER,
                "F1 cancels",
                style::font(15.0),
                TEXT_DIM,
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Label, true, "Waiting for a key")
            });
        });
}

fn tdp_choices(tdp: &nexus_platform::perf::TdpLimits) -> Vec<u32> {
    let mut v = vec![0];
    for w in [6, 8, 10, 12, 15, 18, 20, 25, 30, 35] {
        if tdp.max <= tdp.min || (tdp.min..=tdp.max).contains(&w) {
            v.push(w);
        }
    }
    v
}

fn update_text(status: &crate::updater::UpdateStatus, current: &str) -> String {
    use crate::updater::UpdateStatus as U;
    match status {
        U::Idle => format!("NexusOS {current}."),
        U::Checking => "Checking GitHub releases…".into(),
        U::Builds(_) => format!("Choose a build · currently running {current}."),
        U::Selected { tag, .. } => format!(
            "Selected {tag} · currently running {current}. Review, then Download and install to confirm."
        ),
        U::UpToDate => format!("NexusOS {current} is the latest version."),
        U::Available { version, .. } => {
            format!("NexusOS {version} is available (you have {current}).")
        }
        U::Downloading {
            version,
            done,
            total,
        } => {
            if *total > 0 {
                format!(
                    "Downloading NexusOS {version}: {:.0}% of {:.0} MB",
                    *done as f64 * 100.0 / *total as f64,
                    *total as f64 / 1e6
                )
            } else {
                "Downloading…".into()
            }
        }
        U::Verifying { version } => format!("Download complete. Checking NexusOS {version}…"),
        U::Installing { version } => {
            format!("Installing NexusOS {version}… Keep NexusOS open until this finishes.")
        }
        U::Ready { version } => format!("NexusOS {version} is installed. Restart to use it."),
        U::Unsupported(reason) => reason.clone(),
        U::Failed(e) => format!("Update failed: {e}"),
    }
}

/// A page title with an optional one-line subtitle.
pub(super) fn page_title(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(title)
            .font(style::bold(style::TITLE))
            .color(TEXT),
    );
    if !subtitle.is_empty() {
        ui.label(
            egui::RichText::new(subtitle)
                .font(style::font(style::CAPTION + 1.0))
                .color(style::dim()),
        );
    }
    ui.add_space(6.0);
}

/// A small uppercase group label inside a page.
pub(super) fn group_label(ui: &mut Ui, text: &str) {
    ui.add_space(12.0);
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .font(style::semibold(12.5))
            .color(style::GREEN_BRIGHT)
            .extra_letter_spacing(1.2),
    );
    ui.add_space(2.0);
}

pub(super) fn info(ui: &mut Ui, text: &str) {
    let width = ui.available_width().min(860.0);
    ui.allocate_ui(vec2(width, 0.0), |ui| {
        ui.set_max_width(width);
        ui.add(egui::Label::new(egui::RichText::new(text).color(style::dim()).size(14.0)).wrap());
    });
}

fn settings_card(ui: &mut Ui, title: &str, description: &str, icon: Icon) -> egui::Response {
    let (rect, response, _) = row_frame(ui, title, 82.0);
    style::icon_chip(
        ui,
        Rect::from_center_size(pos2(rect.left() + 36.0, rect.center().y), Vec2::splat(44.0)),
        icon,
        style::GREEN_BRIGHT,
    );
    ui.painter().text(
        pos2(rect.left() + 72.0, rect.top() + 22.0),
        Align2::LEFT_CENTER,
        title,
        style::semibold(18.0),
        TEXT,
    );
    crate::ui::widgets::paint_wrapped(
        ui,
        pos2(rect.left() + 72.0, rect.top() + 39.0),
        description,
        style::font(style::CAPTION),
        TEXT_DIM,
        rect.width() - 96.0,
        2,
    );
    response
}

pub(super) fn row_frame(ui: &mut Ui, label: &str, height: f32) -> (Rect, egui::Response, bool) {
    let w = ui.available_width().min(860.0);
    let (rect, response) = style::target(ui, vec2(w, height), label);
    let hot = response.has_focus() || response.hovered();
    style::card(ui, rect, hot);
    style::focus_outline(ui, &response, rect, style::RADIUS);
    (rect, response, hot)
}

fn row_button(ui: &mut Ui, label: &str, icon: Icon) -> egui::Response {
    let (rect, response, _) = row_frame(ui, label, 50.0);
    crate::ui::icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 26.0, rect.center().y), Vec2::splat(22.0)),
        icon,
        TEXT,
    );
    ui.painter().text(
        pos2(rect.left() + 52.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        style::font(16.0),
        TEXT,
    );
    response
}

fn toggle_row(ui: &mut Ui, label: &str, on: bool) -> egui::Response {
    let (rect, response, _) = row_frame(ui, label, 50.0);
    ui.painter().text(
        pos2(rect.left() + 18.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        style::font(16.0),
        TEXT,
    );
    let sw = Rect::from_center_size(pos2(rect.right() - 40.0, rect.center().y), vec2(44.0, 24.0));
    ui.painter().rect_filled(
        sw,
        CornerRadius::same(12),
        if on { style::GREEN } else { style::TILE_HIGH },
    );
    let knob_x = if on {
        sw.right() - 12.0
    } else {
        sw.left() + 12.0
    };
    ui.painter()
        .circle_filled(pos2(knob_x, sw.center().y), 9.0, TEXT);
    response
}

/// A toggle with its explanation inside the row, under the label.
fn toggle_row_desc(ui: &mut Ui, label: &str, desc: &str, on: bool) -> egui::Response {
    let w = ui.available_width().min(860.0);
    let text_w = w - 18.0 - 90.0;
    let galley = ui
        .painter()
        .layout(desc.to_owned(), style::font(13.0), style::dim(), text_w);
    let height = (34.0 + galley.size().y + 14.0).max(56.0);
    let (rect, response, _) = row_frame(ui, label, height);
    ui.painter().text(
        pos2(rect.left() + 18.0, rect.top() + 22.0),
        Align2::LEFT_CENTER,
        label,
        style::font(16.0),
        TEXT,
    );
    ui.painter().galley(
        pos2(rect.left() + 18.0, rect.top() + 36.0),
        galley,
        style::dim(),
    );
    paint_switch(ui, pos2(rect.right() - 40.0, rect.top() + 22.0), on);
    response
}

/// A value that cycles on A, with its explanation inside the row.
fn cycle_row_desc(ui: &mut Ui, label: &str, desc: &str, value: &str) -> egui::Response {
    let w = ui.available_width().min(860.0);
    let galley = ui.painter().layout(
        desc.to_owned(),
        style::font(13.0),
        style::dim(),
        w - 18.0 - 170.0,
    );
    let height = (34.0 + galley.size().y + 14.0).max(56.0);
    let (rect, response, _) = row_frame(ui, label, height);
    ui.painter().text(
        pos2(rect.left() + 18.0, rect.top() + 22.0),
        Align2::LEFT_CENTER,
        label,
        style::font(16.0),
        TEXT,
    );
    ui.painter().galley(
        pos2(rect.left() + 18.0, rect.top() + 36.0),
        galley,
        style::dim(),
    );
    ui.painter().text(
        pos2(rect.right() - 18.0, rect.top() + 22.0),
        Align2::RIGHT_CENTER,
        format!("{value}  ›"),
        style::font(15.0),
        style::GREEN_BRIGHT,
    );
    response
}

fn paint_switch(ui: &Ui, center: egui::Pos2, on: bool) {
    let sw = Rect::from_center_size(center, vec2(44.0, 24.0));
    ui.painter().rect_filled(
        sw,
        CornerRadius::same(12),
        if on { style::GREEN } else { style::TILE_HIGH },
    );
    let knob_x = if on {
        sw.right() - 12.0
    } else {
        sw.left() + 12.0
    };
    ui.painter()
        .circle_filled(pos2(knob_x, sw.center().y), 9.0, TEXT);
}

fn cycle_row(ui: &mut Ui, label: &str, value: &str) -> egui::Response {
    let (rect, response, _) = row_frame(ui, label, 50.0);
    ui.painter().text(
        pos2(rect.left() + 18.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        style::font(16.0),
        TEXT,
    );
    ui.painter().text(
        pos2(rect.right() - 18.0, rect.center().y),
        Align2::RIGHT_CENTER,
        format!("{value}  ›"),
        style::font(15.0),
        style::GREEN_BRIGHT,
    );
    response
}

fn option_row(ui: &mut Ui, label: &str, desc: &str, selected: bool) -> egui::Response {
    let h = if desc.is_empty() { 50.0 } else { 64.0 };
    let (rect, response, _) = row_frame(ui, label, h);
    let c = pos2(rect.left() + 26.0, rect.center().y);
    ui.painter().circle_stroke(
        c,
        10.0,
        egui::Stroke::new(
            2.0,
            if selected {
                style::GREEN_BRIGHT
            } else {
                TEXT_DIM
            },
        ),
    );
    if selected {
        ui.painter().circle_filled(c, 5.5, style::GREEN_BRIGHT);
    }
    let ty = if desc.is_empty() {
        rect.center().y
    } else {
        rect.top() + 22.0
    };
    ui.painter().text(
        pos2(rect.left() + 50.0, ty),
        Align2::LEFT_CENTER,
        label,
        style::font(16.0),
        TEXT,
    );
    if !desc.is_empty() {
        ui.painter().text(
            pos2(rect.left() + 50.0, rect.top() + 44.0),
            Align2::LEFT_CENTER,
            desc,
            style::font(13.0),
            TEXT_DIM,
        );
    }
    response
}

pub fn parse_hex(hex: &str) -> Option<Color32> {
    let h = hex.trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn pc_library(ui: &mut Ui, dash: &mut Dashboard, cx: &DashCtx<'_>, actions: &mut Vec<DashAction>) {
    use crate::pc_hosts::Command;
    let back = if dash.pc_add || dash.pc_edit.is_some() || dash.pc_forget.is_some() {
        "Back to saved PCs"
    } else {
        "Back to game library"
    };
    if row_button(ui, back, Icon::ChevronLeft).clicked() {
        dash.pc_back();
        actions.push(DashAction::PcCancel);
        return;
    }
    info(ui, "Native PC streaming · experimental");
    info(
        ui,
        "Install Sunshine on your PC. NexusOS plays the stream here using native H.264 SDR video and stereo audio.",
    );
    if !cx.settings.pc_streaming_enabled {
        if row_button(ui, "Enable native PC streaming", Icon::Gamepad).clicked() {
            let mut settings = cx.settings.clone();
            settings.pc_streaming_enabled = true;
            actions.push(DashAction::ApplySettings(settings));
            actions.push(DashAction::Pc(Command::Load));
        }
        return;
    }
    if !cx.pc.error.is_empty() {
        info(ui, &cx.pc.error);
    }
    if !cx.pc.status.is_empty() {
        info(ui, &cx.pc.status);
    }
    if cx.pc.busy {
        if let Some(pin) = &cx.pc.pin {
            ui.label(
                egui::RichText::new(format!("Pairing PIN: {pin}"))
                    .size(32.0)
                    .color(TEXT),
            );
            info(
                ui,
                "Enter this PIN in Sunshine's web interface on your PC. It expires when this attempt ends.",
            );
        }
        if row_button(ui, "Cancel PC request", Icon::Close).clicked() {
            actions.push(DashAction::PcCancel);
        }
        return;
    }
    if cx.gaming_active {
        info(
            ui,
            "Close the current stream or local game before changing PC hosts.",
        );
        return;
    }
    if let Some(id) = dash.pc_forget.clone() {
        info(
            ui,
            "Remove this saved PC from NexusOS? Sunshine's pairing and running apps will be left unchanged.",
        );
        if row_button(ui, "Keep saved PC", Icon::ChevronLeft).clicked() {
            dash.pc_forget = None;
        }
        if row_button(ui, "Remove saved PC", Icon::Close).clicked() {
            actions.push(DashAction::Pc(Command::Forget(id)));
            dash.pc_forget = None;
        }
        return;
    }
    if let Some(id) = &dash.pc_edit {
        if let Some(host) = cx.pc.hosts.iter().find(|host| &host.id == id) {
            pc_host_settings(ui, dash, host, actions);
        } else {
            dash.pc_edit = None;
        }
        return;
    }
    if dash.pc_add || cx.pc.hosts.is_empty() {
        pc_address(ui, dash, actions);
    } else if row_button(ui, "Add another PC", Icon::Gamepad).clicked() {
        dash.pc_add = true;
        dash.pending_focus = true;
    }
    if !dash.pc_add {
        if row_button(ui, "Reload saved PCs", Icon::Refresh).clicked() {
            actions.push(DashAction::Pc(Command::Load));
        }
        for host in &cx.pc.hosts {
            ui.push_id(&host.id, |ui| {
                info(ui, &format!("{} · {}", host.name, host.address));
                if row_button(ui, &format!("Load apps from {}", host.name), Icon::Library).clicked()
                {
                    actions.push(DashAction::Pc(Command::Apps(host.id.clone())));
                }
                if row_button(
                    ui,
                    &format!("Stream settings for {}", host.name),
                    Icon::Settings,
                )
                .clicked()
                {
                    dash.pc_edit = Some(host.id.clone());
                    dash.pending_focus = true;
                }
            });
        }
        if let Some(id) = &cx.pc.apps_host {
            info(ui, "PC apps · disconnect leaves the host app running");
            for app in &cx.pc.apps {
                ui.push_id(app.id, |ui| {
                    if row_button(ui, &format!("Play {}", app.title), Icon::Gamepad).clicked() {
                        actions.push(DashAction::PlayPc {
                            host_id: id.clone(),
                            app_id: app.id,
                            title_name: app.title.clone(),
                        });
                    }
                });
            }
            if cx.pc.apps.is_empty() {
                info(
                    ui,
                    "This host did not return any apps. Configure its app list in Sunshine, then refresh.",
                );
            }
        }
    }
    if row_button(ui, "Disable native PC streaming", Icon::Close).clicked() {
        let mut settings = cx.settings.clone();
        settings.pc_streaming_enabled = false;
        actions.push(DashAction::PcCancel);
        actions.push(DashAction::ApplySettings(settings));
    }
}

fn pc_address(ui: &mut Ui, dash: &mut Dashboard, actions: &mut Vec<DashAction>) {
    use crate::pc_hosts::Command;
    ui.add_space(12.0);
    info(
        ui,
        "Pair another PC · enter its numeric IP address. Default GameStream HTTP port: 47989. Use IP:port for a custom port.",
    );
    ui.label(
        egui::RichText::new(if dash.pc_address.is_empty() {
            "PC address"
        } else {
            &dash.pc_address
        })
        .size(22.0)
        .color(TEXT),
    );
    // Controller keypad and physical keyboard share the bounded numeric address.
    let typed = ui.ctx().input(|i| {
        i.events
            .iter()
            .filter_map(|event| {
                if let egui::Event::Text(text) | egui::Event::Paste(text) = event {
                    Some(text.clone())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    });
    for text in typed {
        for ch in text.chars() {
            if dash.pc_address.len() < 64 && (ch.is_ascii_hexdigit() || ".:[]".contains(ch)) {
                dash.pc_address.push(ch);
            }
        }
    }
    for row in ["1234567", "890.:[]", "abcdef"] {
        ui.horizontal(|ui| {
            for ch in row.chars() {
                if crate::ui::kit::Button::new(&ch.to_string())
                    .min_width(48.0)
                    .height(44.0)
                    .show(ui)
                    .clicked()
                    && dash.pc_address.len() < 64
                {
                    dash.pc_address.push(ch);
                }
            }
        });
    }
    ui.horizontal(|ui| {
        if crate::ui::kit::Button::new("Delete address character")
            .show(ui)
            .clicked()
        {
            dash.pc_address.pop();
        }
        if crate::ui::kit::Button::new("Clear PC address")
            .show(ui)
            .clicked()
        {
            dash.pc_address.clear();
        }
    });
    let address = dash
        .pc_address
        .parse::<std::net::SocketAddr>()
        .ok()
        .or_else(|| {
            dash.pc_address
                .parse::<std::net::IpAddr>()
                .ok()
                .map(|ip| std::net::SocketAddr::new(ip, 47989))
        })
        .filter(|a| a.port() > 0 && !a.ip().is_multicast() && !a.ip().is_unspecified());
    ui.add_enabled_ui(address.is_some(), |ui| {
        if row_button(ui, "Pair with PC", Icon::Gamepad).clicked()
            && let Some(address) = address
        {
            actions.push(DashAction::Pc(Command::Pair(address)));
        }
    });
    if !dash.pc_address.is_empty() && address.is_none() {
        info(
            ui,
            "Enter a valid numeric IP address, optionally followed by its port.",
        );
    }
}

fn pc_host_settings(
    ui: &mut Ui,
    dash: &mut Dashboard,
    host: &crate::pc_hosts::Host,
    actions: &mut Vec<DashAction>,
) {
    use crate::pc_hosts::{Command, Preferences};
    info(
        ui,
        &format!("{} · applies on the next connection", host.name),
    );
    let pref = host.preferences;
    if row_button(
        ui,
        &format!("PC resolution: {}p · change", pref.height),
        Icon::Settings,
    )
    .clicked()
    {
        actions.push(DashAction::Pc(Command::Preferences(
            host.id.clone(),
            Preferences {
                height: if pref.height == 1080 { 720 } else { 1080 },
                ..pref
            },
        )));
    }
    if row_button(
        ui,
        &format!("PC frame rate: {} FPS · change", pref.fps),
        Icon::Settings,
    )
    .clicked()
    {
        actions.push(DashAction::Pc(Command::Preferences(
            host.id.clone(),
            Preferences {
                fps: if pref.fps == 60 { 30 } else { 60 },
                ..pref
            },
        )));
    }
    if row_button(
        ui,
        &format!("PC bitrate: {} Mbps · change", pref.bitrate_kbps / 1000),
        Icon::Settings,
    )
    .clicked()
    {
        let steps = [5000, 10000, 15000, 20000, 30000, 40000, 50000];
        let next = steps
            .iter()
            .copied()
            .find(|value| *value > pref.bitrate_kbps)
            .unwrap_or(5000);
        actions.push(DashAction::Pc(Command::Preferences(
            host.id.clone(),
            Preferences {
                bitrate_kbps: next,
                ..pref
            },
        )));
    }
    if row_button(ui, &format!("Review removal of {}", host.name), Icon::Close).clicked() {
        dash.pc_forget = Some(host.id.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parsing() {
        assert_eq!(
            parse_hex("#107c10"),
            Some(Color32::from_rgb(0x10, 0x7c, 0x10))
        );
        assert_eq!(parse_hex("zzz"), None);
    }

    #[test]
    fn categories_need_three_games() {
        let mk = |cats: &[&str]| LibraryCard {
            categories: cats.iter().map(|s| s.to_string()).collect(),
            ..LibraryCard::default()
        };
        let all = vec![
            mk(&["Shooter"]),
            mk(&["Shooter", "Racing"]),
            mk(&["Shooter"]),
            mk(&["Racing"]),
        ];
        let cats = categories(&all);
        assert_eq!(cats, vec![("Shooter".to_string(), 3)]);
    }

    #[test]
    fn quick_console_prefers_the_last_used_and_wakes_from_standby() {
        use crate::consoles::{ConsoleEntry, ConsoleSnapshot};
        use crate::user_data::{ConsoleRecord, UserData};
        let entry = |id: &str, state: &str| ConsoleEntry {
            server_id: id.into(),
            name: format!("Xbox {id}"),
            power_state: state.into(),
            remote_play: true,
            can_wake: true,
            ..ConsoleEntry::default()
        };
        let mut user = UserData::default();
        let mut consoles = ConsoleSnapshot::default();
        assert_eq!(quick_console(&user, &consoles), None);

        // Not loaded yet: the last-used record.
        user.consoles = vec![
            ConsoleRecord {
                server_id: "A".into(),
                name: "Old".into(),
                last_used: 1,
                sessions: 1,
                ..ConsoleRecord::default()
            },
            ConsoleRecord {
                server_id: "B".into(),
                name: "Lounge".into(),
                last_used: 9,
                sessions: 3,
                ..ConsoleRecord::default()
            },
        ];
        assert_eq!(quick_console(&user, &consoles).unwrap().server_id, "B");

        // Loaded: the last-used console that is listed; in standby → wake.
        consoles.loaded_once = true;
        consoles.consoles = vec![entry("A", "On"), entry("B", "ConnectedStandby")];
        let q = quick_console(&user, &consoles).unwrap();
        assert_eq!((q.server_id.as_str(), q.wake), ("B", true));

        // Never used, but only one console: that one.
        user.consoles.clear();
        consoles.consoles = vec![entry("C", "On")];
        let q = quick_console(&user, &consoles).unwrap();
        assert_eq!((q.server_id.as_str(), q.wake), ("C", false));

        // Several and none used before: no guess.
        consoles.consoles.push(entry("D", "On"));
        assert_eq!(quick_console(&user, &consoles), None);
    }

    #[test]
    fn settings_groups_list_every_category_once() {
        let mut grouped: Vec<SettingsSection> = SettingsSection::GROUPS
            .iter()
            .flat_map(|(_, s)| s.iter().copied())
            .collect();
        assert_eq!(grouped.len(), SettingsSection::ALL.len());
        for s in SettingsSection::ALL {
            let n = grouped.iter().filter(|g| **g == s).count();
            assert_eq!(n, 1, "{s:?}");
        }
        grouped.dedup();
    }

    #[test]
    fn durations() {
        assert_eq!(format_duration(59), "0 min");
        assert_eq!(format_duration(3720), "1 h 2 min");
    }
}
