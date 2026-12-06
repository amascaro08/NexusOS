//! Artwork tiles and horizontal rails.

use egui::{Align2, Color32, CornerRadius, Rect, Response, Sense, Ui, Vec2, pos2, vec2};
use nexus_proto::models::LibraryCard;

use super::style::{self, TEXT, TEXT_DIM};
use crate::artwork::ArtworkKind;
use crate::ui::icons::{self, Icon};
use crate::ui::kit;
use crate::ui::widgets::{ArtworkSource, remote_image};

/// What happened to a tile this frame.
#[derive(Debug, Default, Clone, Copy)]
pub struct TileOut {
    pub activated: bool,
    pub focused: bool,
}

/// A square box-art tile. The focused tile grows slightly and shows its name below,
/// like a console dashboard.
pub fn game_tile(
    ui: &mut Ui,
    card: &LibraryCard,
    size: f32,
    artwork: &dyn ArtworkSource,
    favorite: bool,
) -> (TileOut, Response) {
    let caption_h = 26.0;
    let (_, rect) = ui.allocate_space(vec2(size, size + caption_h));
    let response = ui.interact(
        rect,
        ui.unique_id().with(("game", &card.title_id)),
        Sense::click(),
    );
    let name = card.name.clone();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
    let selected = style::nav(ui, &response);
    let t = crate::theme::animate(ui.ctx(), response.id.with("grow"), selected, 0.12);
    let art = Rect::from_min_size(rect.min, Vec2::splat(size)).expand(t * 5.0);
    if ui.is_rect_visible(rect.expand(8.0)) {
        // Soft drop shadow, deeper when selected: tiles sit above the background.
        let shadow = egui::epaint::Shadow {
            offset: [0, (4.0 + 6.0 * t) as i8],
            blur: (14.0 + 14.0 * t) as u8,
            spread: 0,
            color: Color32::from_black_alpha((110.0 + 70.0 * t) as u8),
        };
        ui.painter()
            .add(shadow.as_shape(art, CornerRadius::same(style::RADIUS)));
        ui.painter()
            .rect_filled(art, CornerRadius::same(style::RADIUS), style::TILE);
        let urls = kit::box_art_urls(card);
        let drawn = remote_image(
            ui,
            artwork,
            &urls,
            ArtworkKind::Tile,
            art,
            f32::from(style::RADIUS),
        );
        if !drawn {
            crate::ui::widgets::paint_wrapped(
                ui,
                art.min + vec2(12.0, 12.0),
                &card.name,
                style::semibold(16.0),
                TEXT,
                art.width() - 24.0,
                4,
            );
        }
        if favorite {
            let r = Rect::from_min_size(art.right_top() + vec2(-30.0, 8.0), Vec2::splat(22.0));
            ui.painter()
                .circle_filled(r.center(), 13.0, Color32::from_black_alpha(160));
            icons::paint(
                ui.painter(),
                r.shrink(3.0),
                Icon::HeartFilled,
                style::GREEN_BRIGHT,
            );
        }
        style::focus_outline(ui, &response, art, style::RADIUS);
        if selected {
            crate::ui::widgets::paint_elided(
                ui,
                pos2(rect.left(), art.bottom() + 6.0),
                &card.name,
                style::semibold(14.0),
                TEXT,
                size + 10.0,
            );
        }
    }
    (
        TileOut {
            activated: response.clicked(),
            focused: response.has_focus(),
        },
        response,
    )
}

/// A wide shortcut tile ("My Xbox", "Cloud Gaming", …).
pub fn shortcut_tile(
    ui: &mut Ui,
    size: Vec2,
    icon: Icon,
    title: &str,
    subtitle: &str,
    accent: Color32,
) -> Response {
    let (rect, response) = style::target(ui, size, title);
    let selected = response.has_focus() || response.hovered();
    let t = crate::theme::animate(ui.ctx(), response.id.with("sel"), selected, 0.12);
    let r = rect.expand(t * 4.0);
    let fill = kit::mix(
        Color32::from_rgba_premultiplied(0x1e, 0x22, 0x21, 0xe8),
        accent,
        0.25 + t * 0.6,
    );
    ui.painter()
        .rect_filled(r, CornerRadius::same(style::RADIUS), fill);
    let icon_rect = Rect::from_min_size(r.min + vec2(16.0, 16.0), Vec2::splat(34.0));
    icons::paint(ui.painter(), icon_rect, icon, TEXT);
    ui.painter().text(
        pos2(r.left() + 16.0, r.bottom() - 34.0),
        Align2::LEFT_CENTER,
        title,
        style::semibold(17.0),
        TEXT,
    );
    if !subtitle.is_empty() {
        ui.painter().text(
            pos2(r.left() + 16.0, r.bottom() - 14.0),
            Align2::LEFT_CENTER,
            subtitle,
            style::font(13.0),
            TEXT_DIM,
        );
    }
    style::focus_outline(ui, &response, r, style::RADIUS);
    response
}

/// A horizontally scrolling rail. `add` lays out the items left to right.
pub fn rail<R>(ui: &mut Ui, id: &str, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let result = egui::ScrollArea::horizontal()
        .id_salt(style::id(id))
        .max_height(height)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            // Top-aligned: a large first tile and smaller ones share a top edge.
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                // Room for the focus growth and outline on the first tile.
                ui.add_space(8.0);
                let r = add(ui);
                ui.add_space(40.0);
                r
            })
            .inner
        })
        .inner;
    crate::ui::focus_nav::forward_reveal_to_parent(ui);
    result
}

/// An empty-state card with a message.
pub fn empty_card(ui: &mut Ui, size: Vec2, text: &str) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    style::card(ui, rect, false);
    crate::ui::widgets::paint_wrapped(
        ui,
        rect.min + vec2(18.0, 18.0),
        text,
        style::font(15.0),
        TEXT_DIM,
        rect.width() - 36.0,
        5,
    );
}
