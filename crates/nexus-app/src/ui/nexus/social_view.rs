//! Social: friends with presence and achievement progress (read-only Xbox Live data).

use egui::{Align2, Color32, CornerRadius, Rect, Ui, Vec2, pos2, vec2};

use super::screens::{group_label, hints, info, page, page_title, row_frame};
use super::style::{self, TEXT, TEXT_DIM};
use super::tiles::{empty_card, rail};
use super::{DashAction, DashCtx, Dashboard};
use crate::social::SocialCommand;
use crate::ui::icons::{self, Icon};
use crate::ui::widgets::ArtworkSource;

/// How often an open screen re-asks the (rate-limited) controller, in seconds.
const ASK_EVERY: f64 = 15.0;

fn xuid<'a>(cx: &'a DashCtx<'_>) -> &'a str {
    cx.consoles
        .profile
        .as_ref()
        .map(|p| p.xuid.as_str())
        .unwrap_or_default()
}

/// Requests what the Social screen shows (cheap: rate-limited twice).
pub fn request(dash: &mut Dashboard, cx: &DashCtx<'_>, now: f64, actions: &mut Vec<DashAction>) {
    if !cx.authenticated || !cx.settings.social_enabled {
        return;
    }
    if dash.ask_social("friends", now, ASK_EVERY) {
        actions.push(DashAction::Social(SocialCommand::Friends { force: false }));
    }
    let xuid = xuid(cx);
    if !xuid.is_empty() && dash.ask_social("titles", now, ASK_EVERY) {
        actions.push(DashAction::Social(SocialCommand::Titles {
            xuid: xuid.to_owned(),
            force: false,
        }));
    }
}

/// A round gamerpic with the initial underneath while loading.
pub fn avatar(
    ui: &Ui,
    artwork: &dyn ArtworkSource,
    url: &str,
    center: egui::Pos2,
    radius: f32,
    name: &str,
) {
    style::avatar_placeholder(ui, center, radius, name);
    if url.is_empty() {
        return;
    }
    let px = crate::ui::widgets::artwork_request_width(
        crate::artwork::ArtworkKind::Tile,
        radius * 2.0,
        ui.pixels_per_point(),
    );
    if let crate::artwork::ArtworkState::Ready(texture) =
        artwork.request(&[url.to_owned()], crate::artwork::ArtworkKind::Tile, px)
    {
        egui::Image::from_texture(&texture)
            .corner_radius(CornerRadius::same(radius as u8))
            .paint_at(
                ui,
                Rect::from_center_size(center, Vec2::splat(radius * 2.0)),
            );
    }
}

/// `5000` → `5,000`.
pub fn thousands(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A slim progress bar.
pub fn progress_bar(ui: &Ui, rect: Rect, fraction: f32) {
    ui.painter()
        .rect_filled(rect, CornerRadius::same(3), Color32::from_white_alpha(28));
    let w = rect.width() * fraction.clamp(0.0, 1.0);
    if w > 0.5 {
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min, vec2(w.max(6.0), rect.height())),
            CornerRadius::same(3),
            style::GREEN_BRIGHT,
        );
    }
}

fn friend_card(
    ui: &mut Ui,
    cx: &DashCtx<'_>,
    friend: &nexus_xbox::social::Friend,
) -> egui::Response {
    friend_tile(ui, cx, friend, None, vec2(260.0, 92.0))
}

/// A friend: avatar with presence, gamertag and what they're doing. With `join` (the
/// cloud game they're in, from your library) the game's art sits behind and a "Play
/// together" badge shows.
fn friend_tile(
    ui: &mut Ui,
    cx: &DashCtx<'_>,
    friend: &nexus_xbox::social::Friend,
    join: Option<&nexus_proto::models::LibraryCard>,
    size: Vec2,
) -> egui::Response {
    let (rect, response) = style::target(ui, size, &friend.gamertag);
    let hot = response.has_focus() || response.hovered();
    style::card(ui, rect, hot);
    if let Some(card) = join {
        let art = crate::living_home::card_art(card);
        if cx.hero_art()
            && crate::ui::widgets::remote_image_opacity(
                ui,
                cx.artwork,
                &art,
                crate::artwork::ArtworkKind::Hero,
                rect,
                f32::from(style::RADIUS),
                0.55,
            )
        {
            crate::ui::widgets::horizontal_gradient(
                ui,
                rect,
                &[
                    (0.0, Color32::from_black_alpha(210)),
                    (0.6, Color32::from_black_alpha(120)),
                    (1.0, Color32::from_black_alpha(40)),
                ],
            );
        }
        let badge_font = style::semibold(11.5);
        let text = "Play together";
        let w = ui
            .painter()
            .layout_no_wrap(text.to_owned(), badge_font.clone(), TEXT)
            .size()
            .x;
        let badge = Rect::from_min_size(
            pos2(rect.right() - w - 22.0, rect.top() + 8.0),
            vec2(w + 14.0, 20.0),
        );
        ui.painter()
            .rect_filled(badge, CornerRadius::same(3), style::GREEN);
        ui.painter().text(
            badge.center(),
            Align2::CENTER_CENTER,
            text,
            badge_font,
            TEXT,
        );
    }
    let c = pos2(rect.left() + 46.0, rect.center().y);
    avatar(
        ui,
        cx.artwork,
        &friend.gamerpic_url,
        c,
        26.0,
        &friend.gamertag,
    );
    // Presence dot on the avatar.
    ui.painter().circle_filled(
        c + vec2(19.0, 19.0),
        7.0,
        Color32::from_rgb(0x12, 0x15, 0x14),
    );
    ui.painter().circle_filled(
        c + vec2(19.0, 19.0),
        5.0,
        if friend.online {
            style::GREEN_BRIGHT
        } else {
            style::TEXT_FAINT
        },
    );
    crate::ui::widgets::paint_elided(
        ui,
        pos2(rect.left() + 86.0, rect.top() + 22.0),
        &friend.gamertag,
        style::bold(16.5),
        TEXT,
        rect.width() - 100.0,
    );
    let presence = if friend.presence_text.is_empty() {
        if friend.online { "Online" } else { "Offline" }
    } else {
        friend.presence_text.as_str()
    };
    crate::ui::widgets::paint_wrapped(
        ui,
        pos2(rect.left() + 86.0, rect.top() + 44.0),
        presence,
        style::font(13.0),
        if friend.online {
            style::GREEN_BRIGHT
        } else {
            TEXT_DIM
        },
        rect.width() - 100.0,
        2,
    );
    style::focus_outline(ui, &response, rect, style::RADIUS);
    response
}

/// Home's "Friends online" rail; nothing when no friend is online.
/// Friends you can play with come first; A plays together when you can (the cloud
/// game they're in), otherwise opens their profile; X always opens the profile.
pub fn friends_online_rail(
    ui: &mut Ui,
    dash: &mut Dashboard,
    cx: &DashCtx<'_>,
    actions: &mut Vec<DashAction>,
) {
    if !cx.settings.social_enabled {
        return;
    }
    let all = &cx.library.all_items;
    let everyone: Vec<&nexus_xbox::social::Friend> = cx.social.online_friends().collect();
    if everyone.is_empty() {
        return;
    }
    let in_game = everyone
        .iter()
        .filter(|f| !f.playing_title_id.is_empty())
        .count();
    let online = everyone.len();
    let ordered = crate::living_home::order_friends(everyone, all);
    style::heading(
        ui,
        &if in_game > 0 {
            format!("Friends online · {online} online · {in_game} in a game")
        } else {
            format!("Friends online · {online} online")
        },
    );
    let mut open = None;
    rail(ui, "home-friends", 124.0, |ui| {
        for friend in ordered.into_iter().take(12) {
            let join = crate::living_home::join_target(friend, all);
            let r = friend_tile(ui, cx, friend, join, vec2(280.0, 112.0));
            if r.has_focus()
                && (ui.input(|i| i.key_pressed(egui::Key::X) || i.key_pressed(egui::Key::F13)))
            {
                open = Some(friend.xuid.clone());
            }
            if r.clicked() {
                match join {
                    Some(card) => actions.push(DashAction::PlayTogether {
                        card: Box::new(card.clone()),
                        gamertag: friend.gamertag.clone(),
                    }),
                    None => open = Some(friend.xuid.clone()),
                }
            }
        }
    });
    if let Some(xuid) = open {
        dash.open_friend(ui.ctx(), &xuid);
    }
}

pub fn social(ui: &mut Ui, dash: &mut Dashboard, cx: &DashCtx<'_>, actions: &mut Vec<DashAction>) {
    let now = ui.input(|i| i.time);
    if let Some(title_id) = dash.achievements_title.clone() {
        achievements_page(ui, dash, cx, &title_id, now, actions);
        return;
    }
    if let Some(xuid) = dash.friend_view.clone() {
        friend_page(ui, dash, cx, &xuid, now, actions);
        return;
    }
    request(dash, cx, now, actions);
    let social = cx.social;
    page(ui, "social", |ui| {
        ui.add_space(4.0);
        if !cx.authenticated {
            page_title(ui, "Social", "");
            info(
                ui,
                "Sign in with Microsoft to see your friends and achievements.",
            );
            return;
        }
        if !cx.settings.social_enabled {
            page_title(ui, "Social", "Friends and achievements are turned off.");
            info(
                ui,
                "When on, NexusOS reads your friend list, their online status and your achievement progress from Xbox Live — only while you look at them. Nothing is posted or stored.",
            );
            if style::button(
                ui,
                "Show friends and achievements",
                Some(Icon::Users),
                true,
                48.0,
            )
            .clicked()
            {
                let mut settings = cx.settings.clone();
                settings.social_enabled = true;
                actions.push(DashAction::ApplySettings(settings));
            }
            return;
        }
        let online = social.online_friends().count();
        page_title(
            ui,
            "Social",
            &if social.friends_loaded {
                format!(
                    "{} friend{} · {online} online",
                    social.friends.len(),
                    if social.friends.len() == 1 { "" } else { "s" }
                )
            } else {
                "Loading your friends…".to_owned()
            },
        );

        group_label(ui, "Friends");
        if !social.friends_error.is_empty() {
            info(ui, &social.friends_error);
        }
        if social.friends_loaded && social.friends.is_empty() && social.friends_error.is_empty() {
            empty_card(
                ui,
                vec2(560.0, 90.0),
                "No friends yet. People you follow on Xbox appear here with what they're playing.",
            );
        } else if !social.friends.is_empty() {
            let mut open = None;
            rail(ui, "social-friends", 104.0, |ui| {
                for friend in social.friends.iter().take(60) {
                    if friend_card(ui, cx, friend).clicked() {
                        open = Some(friend.xuid.clone());
                    }
                }
            });
            if let Some(xuid) = open {
                dash.friend_view = Some(xuid);
                dash.mark_pending_focus();
            }
        }

        group_label(ui, "Achievements");
        if !social.titles_error.is_empty() {
            info(ui, &social.titles_error);
        }
        if social.titles_loaded && social.titles.is_empty() && social.titles_error.is_empty() {
            empty_card(
                ui,
                vec2(560.0, 90.0),
                "Games you play with achievements appear here with your progress.",
            );
        }
        for title in social.titles.iter().take(30) {
            let (rect, response, _) = row_frame(ui, &title.name, 76.0);
            let img = Rect::from_min_size(rect.min + vec2(12.0, 10.0), Vec2::splat(56.0));
            if !crate::ui::widgets::remote_image(
                ui,
                cx.artwork,
                std::slice::from_ref(&title.image_url),
                crate::artwork::ArtworkKind::Tile,
                img,
                8.0,
            ) {
                icons::paint(ui.painter(), img.shrink(14.0), Icon::Trophy, TEXT_DIM);
            }
            ui.painter().text(
                pos2(img.right() + 16.0, rect.top() + 22.0),
                Align2::LEFT_CENTER,
                &title.name,
                style::semibold(16.5),
                TEXT,
            );
            ui.painter().text(
                pos2(img.right() + 16.0, rect.top() + 44.0),
                Align2::LEFT_CENTER,
                format!(
                    "{} of {} achievements · {} / {} G",
                    title.current_achievements,
                    title.total_achievements,
                    thousands(title.current_gamerscore),
                    thousands(title.total_gamerscore)
                ),
                style::font(13.0),
                TEXT_DIM,
            );
            progress_bar(
                ui,
                Rect::from_min_size(
                    pos2(img.right() + 16.0, rect.top() + 58.0),
                    vec2((rect.width() - 200.0).max(80.0), 6.0),
                ),
                title.progress_percent as f32 / 100.0,
            );
            ui.painter().text(
                pos2(rect.right() - 18.0, rect.center().y),
                Align2::RIGHT_CENTER,
                format!("{}%", title.progress_percent),
                style::bold(16.0),
                TEXT,
            );
            if response.clicked() {
                dash.achievements_title = Some(title.title_id.clone());
                dash.mark_pending_focus();
            }
        }
        ui.add_space(6.0);
        if style::button(ui, "Refresh", Some(Icon::Refresh), false, 44.0).clicked() {
            actions.push(DashAction::Social(SocialCommand::Friends { force: true }));
            let xuid = xuid(cx);
            if !xuid.is_empty() {
                actions.push(DashAction::Social(SocialCommand::Titles {
                    xuid: xuid.to_owned(),
                    force: true,
                }));
            }
        }
        ui.label(
            egui::RichText::new(
                "Read-only Xbox Live data, loaded only while you look at it. Nothing is posted, and nothing is kept after NexusOS closes.",
            )
            .color(style::TEXT_FAINT)
            .size(12.5),
        );
    });
    hints(ui, &[("A", "Select"), ("B", "Home"), ("LB/RB", "Tabs")]);
}

fn friend_page(
    ui: &mut Ui,
    dash: &mut Dashboard,
    cx: &DashCtx<'_>,
    friend_xuid: &str,
    now: f64,
    actions: &mut Vec<DashAction>,
) {
    let mine = xuid(cx).to_owned();
    if cx.settings.social_enabled && dash.ask_social("friend", now, ASK_EVERY) {
        actions.push(DashAction::Social(SocialCommand::FriendTitles {
            xuid: friend_xuid.to_owned(),
        }));
        if !mine.is_empty() {
            actions.push(DashAction::Social(SocialCommand::Titles {
                xuid: mine,
                force: false,
            }));
        }
    }
    let friend = cx.social.friend(friend_xuid);
    let titles = cx.social.friend_titles.get(friend_xuid);
    let tag = friend
        .map(|f| f.gamertag.clone())
        .unwrap_or_else(|| "Friend".into());
    page(ui, &format!("friend-{friend_xuid}"), |ui| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if style::button(ui, "Back to Social", Some(Icon::ChevronLeft), false, 40.0).clicked() {
                dash.friend_view = None;
                dash.mark_pending_focus();
            }
        });
        // Header: avatar, gamertag, presence, Gamerscore, bio.
        let (head, _) = ui.allocate_exact_size(vec2(860.0, 110.0), egui::Sense::hover());
        let c = pos2(head.left() + 48.0, head.center().y);
        avatar(
            ui,
            cx.artwork,
            friend.map(|f| f.gamerpic_url.as_str()).unwrap_or_default(),
            c,
            44.0,
            &tag,
        );
        ui.painter().text(
            pos2(head.left() + 112.0, head.top() + 26.0),
            Align2::LEFT_CENTER,
            &tag,
            style::bold(style::TITLE),
            TEXT,
        );
        if let Some(f) = friend {
            let presence = if f.presence_text.is_empty() {
                if f.online { "Online" } else { "Offline" }
            } else {
                f.presence_text.as_str()
            };
            ui.painter().text(
                pos2(head.left() + 112.0, head.top() + 58.0),
                Align2::LEFT_CENTER,
                presence,
                style::font(15.0),
                if f.online {
                    style::GREEN_BRIGHT
                } else {
                    style::dim()
                },
            );
            let mut line = String::new();
            if f.gamerscore > 0 {
                line = format!("{} Gamerscore", thousands(f.gamerscore));
            }
            if !f.bio.is_empty() {
                if !line.is_empty() {
                    line.push_str("  ·  ");
                }
                line.push_str(&f.bio);
            }
            crate::ui::widgets::paint_elided(
                ui,
                pos2(head.left() + 112.0, head.top() + 76.0),
                &line,
                style::font(13.5),
                style::dim(),
                head.width() - 130.0,
            );
        }
        if let Some(f) = friend
            && let Some(card) = crate::living_home::join_target(f, &cx.library.all_items)
        {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if style::button(
                    ui,
                    &format!("Play together · {}", card.name),
                    Some(Icon::Play),
                    true,
                    48.0,
                )
                .clicked()
                {
                    actions.push(DashAction::PlayTogether {
                        card: Box::new(card.clone()),
                        gamertag: f.gamertag.clone(),
                    });
                }
            });
            info(
                ui,
                "Starts the game they're in. Once it's running, join them from the Xbox guide.",
            );
        }
        group_label(ui, "Games · you vs them");
        match titles {
            Some(l) if !l.error.is_empty() => info(ui, &l.error),
            None => info(ui, "Loading their games…"),
            Some(l) if l.loading && l.items.is_empty() => info(ui, "Loading their games…"),
            Some(l) if l.items.is_empty() => {
                empty_card(ui, vec2(560.0, 80.0), "No games with achievements to show.")
            }
            _ => {}
        }
        if let Some(l) = titles {
            for row in nexus_xbox::social::compare(&cx.social.titles, &l.items)
                .into_iter()
                .take(30)
            {
                let (rect, response, _) = row_frame(ui, &row.name, 84.0);
                let img = Rect::from_min_size(rect.min + vec2(12.0, 12.0), Vec2::splat(60.0));
                if !crate::ui::widgets::remote_image(
                    ui,
                    cx.artwork,
                    std::slice::from_ref(&row.image_url),
                    crate::artwork::ArtworkKind::Tile,
                    img,
                    8.0,
                ) {
                    icons::paint(ui.painter(), img.shrink(16.0), Icon::Trophy, TEXT_DIM);
                }
                let x = img.right() + 16.0;
                ui.painter().text(
                    pos2(x, rect.top() + 20.0),
                    Align2::LEFT_CENTER,
                    &row.name,
                    style::semibold(16.0),
                    TEXT,
                );
                let bar_w = ((rect.width() - 300.0) / 2.0).max(80.0);
                let bars = [
                    ("You", row.mine_percent, row.mine_gamerscore),
                    (
                        tag.as_str(),
                        Some(row.theirs_percent),
                        Some(row.theirs_gamerscore),
                    ),
                ];
                for (i, (who, pct, gs)) in bars.into_iter().enumerate() {
                    let bx = x + i as f32 * (bar_w + 40.0);
                    let label = match (pct, gs) {
                        (Some(p), Some(g)) => format!("{who}  {p}% · {} G", thousands(g)),
                        _ => format!("{who}  not played"),
                    };
                    crate::ui::widgets::paint_elided(
                        ui,
                        pos2(bx, rect.top() + 38.0),
                        &label,
                        style::font(12.5),
                        style::dim(),
                        bar_w + 30.0,
                    );
                    progress_bar(
                        ui,
                        Rect::from_min_size(pos2(bx, rect.top() + 60.0), vec2(bar_w, 6.0)),
                        pct.unwrap_or(0) as f32 / 100.0,
                    );
                }
                if response.clicked() {
                    dash.achievements_title = Some(row.title_id.clone());
                    dash.mark_pending_focus();
                }
            }
        }
        ui.label(
            egui::RichText::new(
                "What appears depends on their Xbox privacy settings. Select a game for your own achievements in it.",
            )
            .color(style::TEXT_FAINT)
            .size(12.5),
        );
    });
    hints(ui, &[("A", "Select"), ("B", "Back"), ("LB/RB", "Tabs")]);
}

fn achievements_page(
    ui: &mut Ui,
    dash: &mut Dashboard,
    cx: &DashCtx<'_>,
    title_id: &str,
    now: f64,
    actions: &mut Vec<DashAction>,
) {
    let xuid = xuid(cx).to_owned();
    if cx.settings.social_enabled
        && !xuid.is_empty()
        && dash.ask_social("achievements", now, ASK_EVERY)
    {
        actions.push(DashAction::Social(SocialCommand::Achievements {
            xuid: xuid.clone(),
            title_id: title_id.to_owned(),
        }));
        actions.push(DashAction::Social(SocialCommand::Titles {
            xuid,
            force: false,
        }));
    }
    let progress = cx.social.progress_for(title_id);
    let name = progress
        .map(|p| p.name.clone())
        .or_else(|| {
            cx.library
                .all_items
                .iter()
                .find(|c| c.xbox_title_id == title_id)
                .map(|c| c.name.clone())
        })
        .unwrap_or_else(|| "Achievements".to_owned());
    let list = cx.social.achievements.get(title_id);
    page(ui, &format!("achievements-{title_id}"), |ui| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if style::button(ui, "Back to Social", Some(Icon::ChevronLeft), false, 40.0).clicked() {
                dash.achievements_title = None;
                dash.mark_pending_focus();
            }
        });
        page_title(
            ui,
            &name,
            &progress
                .map(|p| {
                    format!(
                        "{} of {} achievements · {} / {} Gamerscore",
                        p.current_achievements,
                        p.total_achievements,
                        thousands(p.current_gamerscore),
                        thousands(p.total_gamerscore)
                    )
                })
                .unwrap_or_default(),
        );
        if let Some(p) = progress {
            let (r, _) = ui.allocate_exact_size(vec2(560.0, 8.0), egui::Sense::hover());
            progress_bar(ui, r, p.progress_percent as f32 / 100.0);
            ui.add_space(6.0);
        }
        match list {
            Some(l) if !l.error.is_empty() => info(ui, &l.error),
            Some(l) if l.loading && l.items.is_empty() => info(ui, "Loading achievements…"),
            None => info(ui, "Loading achievements…"),
            Some(l) if l.items.is_empty() => empty_card(
                ui,
                vec2(520.0, 80.0),
                "This game has no achievements to show.",
            ),
            _ => {}
        }
        if let Some(l) = list {
            for a in &l.items {
                let hidden = a.secret && !a.unlocked;
                let label = if hidden {
                    "Secret achievement"
                } else {
                    a.name.as_str()
                };
                let (rect, _response, _) = row_frame(ui, label, 72.0);
                let icon_rect = Rect::from_min_size(rect.min + vec2(12.0, 10.0), Vec2::splat(52.0));
                let drawn = a.unlocked
                    && !a.icon_url.is_empty()
                    && crate::ui::widgets::remote_image(
                        ui,
                        cx.artwork,
                        std::slice::from_ref(&a.icon_url),
                        crate::artwork::ArtworkKind::Tile,
                        icon_rect,
                        8.0,
                    );
                if !drawn {
                    style::icon_chip(
                        ui,
                        icon_rect,
                        Icon::Trophy,
                        if a.unlocked {
                            style::GREEN_BRIGHT
                        } else {
                            style::TEXT_FAINT
                        },
                    );
                }
                ui.painter().text(
                    pos2(icon_rect.right() + 16.0, rect.top() + 24.0),
                    Align2::LEFT_CENTER,
                    label,
                    style::semibold(16.0),
                    if a.unlocked { TEXT } else { TEXT_DIM },
                );
                let detail = if hidden {
                    "Keep playing to reveal this one.".to_owned()
                } else {
                    a.description.clone()
                };
                crate::ui::widgets::paint_elided(
                    ui,
                    pos2(icon_rect.right() + 16.0, rect.top() + 38.0),
                    &detail,
                    style::font(13.0),
                    TEXT_DIM,
                    rect.width() - 260.0,
                );
                let status = if a.unlocked {
                    a.unlocked_at
                        .get(..10)
                        .map(|d| format!("Unlocked {d}"))
                        .unwrap_or_else(|| "Unlocked".into())
                } else if a.in_progress {
                    "In progress".to_owned()
                } else {
                    "Locked".to_owned()
                };
                ui.painter().text(
                    pos2(rect.right() - 18.0, rect.top() + 24.0),
                    Align2::RIGHT_CENTER,
                    format!("{} G", a.gamerscore),
                    style::bold(15.0),
                    if a.unlocked {
                        style::GREEN_BRIGHT
                    } else {
                        TEXT
                    },
                );
                ui.painter().text(
                    pos2(rect.right() - 18.0, rect.top() + 46.0),
                    Align2::RIGHT_CENTER,
                    status,
                    style::font(12.5),
                    TEXT_DIM,
                );
            }
        }
    });
    hints(ui, &[("A", "Select"), ("B", "Back"), ("LB/RB", "Tabs")]);
}

#[cfg(test)]
mod tests {
    use super::thousands;

    #[test]
    fn thousands_separators() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(5000), "5,000");
        assert_eq!(thousands(1234567), "1,234,567");
    }
}
