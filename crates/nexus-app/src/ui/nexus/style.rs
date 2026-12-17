//! NexusOS dashboard look: an original, Xbox-console-inspired dark theme with green
//! accents, large artwork tiles and strong controller focus. Everything is drawn with
//! egui primitives; no Microsoft assets are used.

use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo, pos2, vec2,
};

use crate::theme::{self, Weight};
use crate::ui::focus_nav;
use crate::ui::icons::{self, Icon};
use crate::ui::kit::mix;

pub const GREEN: Color32 = Color32::from_rgb(0x10, 0x7c, 0x10);
pub const GREEN_BRIGHT: Color32 = Color32::from_rgb(0x2e, 0xcc, 0x40);
pub const GREEN_DARK: Color32 = Color32::from_rgb(0x0b, 0x52, 0x0b);
pub const BG: Color32 = Color32::from_rgb(0x0a, 0x0c, 0x0b);
pub const PANEL: Color32 = Color32::from_rgba_premultiplied(0x16, 0x19, 0x18, 0xe6);
pub const TILE: Color32 = Color32::from_rgb(0x1e, 0x22, 0x21);
pub const TILE_HIGH: Color32 = Color32::from_rgb(0x2a, 0x2f, 0x2d);
pub const TEXT: Color32 = Color32::from_rgb(0xf2, 0xf4, 0xf3);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xa7, 0xae, 0xab);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x6f, 0x77, 0x74);
pub const FOCUS: Color32 = Color32::WHITE;
pub const WARN: Color32 = Color32::from_rgb(0xf2, 0xc0, 0x6b);
pub const DANGER: Color32 = Color32::from_rgb(0xff, 0x7a, 0x6e);

/// Glass card surface (premultiplied white over the dark canvas) and its hairline border.
pub const SURFACE: Color32 = Color32::from_rgba_premultiplied(0x15, 0x18, 0x17, 0xd8);
pub const SURFACE_HOT: Color32 = Color32::from_rgba_premultiplied(0x2b, 0x31, 0x2e, 0xf0);
pub const BORDER: Color32 = Color32::from_rgba_premultiplied(0x16, 0x16, 0x16, 0x16);
pub const BORDER_HOT: Color32 = Color32::from_rgba_premultiplied(0x30, 0x30, 0x30, 0x30);

/// Tiles, cards and buttons: tight corners, as on a console dashboard.
pub const RADIUS: u8 = 6;
pub const PAD: f32 = 40.0;

static HIGH_CONTRAST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SWAP_AB: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Applies the accessibility presentation settings (read by the painters below).
pub fn set_presentation(high_contrast: bool, swap_ab: bool) {
    use std::sync::atomic::Ordering::Relaxed;
    HIGH_CONTRAST.store(high_contrast, Relaxed);
    SWAP_AB.store(swap_ab, Relaxed);
}

pub fn high_contrast() -> bool {
    HIGH_CONTRAST.load(std::sync::atomic::Ordering::Relaxed)
}

/// Secondary text: brighter in high contrast.
pub fn dim() -> Color32 {
    if high_contrast() {
        Color32::from_rgb(0xd8, 0xdd, 0xdb)
    } else {
        TEXT_DIM
    }
}

/// Type scale (logical px): page title, section, body, caption.
pub const TITLE: f32 = 30.0;
pub const SECTION: f32 = 21.0;
pub const BODY: f32 = 16.0;
pub const CAPTION: f32 = 13.5;

pub fn font(px: f32) -> FontId {
    theme::font(px)
}
pub fn bold(px: f32) -> FontId {
    theme::font_w(px, Weight::Bold)
}
pub fn semibold(px: f32) -> FontId {
    theme::font_w(px, Weight::Semibold)
}

/// Accent colour derived from a game's artwork, kept readable on the dark theme.
pub fn tint_from(rgb: Option<nexus_platform::color::Rgb>) -> Color32 {
    match rgb {
        Some(c) => {
            let (h, s, v) = c.to_hsv();
            let c =
                nexus_platform::color::Rgb::from_hsv(h, s.clamp(0.35, 0.9), v.clamp(0.45, 0.85));
            Color32::from_rgb(c.r, c.g, c.b)
        }
        None => GREEN,
    }
}

/// A glass card: translucent surface with a hairline border, lighter when `hot`.
pub fn card(ui: &Ui, rect: Rect, hot: bool) {
    card_radius(ui, rect, hot, RADIUS);
}

pub fn card_radius(ui: &Ui, rect: Rect, hot: bool, radius: u8) {
    let (fill, stroke) = if high_contrast() {
        (
            if hot {
                Color32::from_rgb(0x26, 0x2c, 0x29)
            } else {
                Color32::from_rgb(0x0b, 0x0d, 0x0c)
            },
            Stroke::new(
                if hot { 2.0 } else { 1.5 },
                if hot {
                    Color32::WHITE
                } else {
                    Color32::from_white_alpha(110)
                },
            ),
        )
    } else {
        (
            if hot { SURFACE_HOT } else { SURFACE },
            Stroke::new(1.0, if hot { BORDER_HOT } else { BORDER }),
        )
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(radius),
        fill,
        stroke,
        StrokeKind::Inside,
    );
}

/// A rounded "icon chip": the icon on a tinted square, used to give categories and
/// shortcuts a recognisable mark.
pub fn icon_chip(ui: &Ui, rect: Rect, icon: Icon, tint: Color32) {
    ui.painter().rect_filled(
        rect,
        CornerRadius::same((rect.height() * 0.28) as u8),
        tint.gamma_multiply(0.22),
    );
    icons::paint(ui.painter(), rect.shrink(rect.height() * 0.22), icon, tint);
}

/// The white focus outline used on every focused element, slightly outside `rect`,
/// with a soft accent glow behind it.
pub fn focus_outline(ui: &Ui, response: &Response, rect: Rect, radius: u8) {
    if response.has_focus() && high_contrast() {
        // Thick white ring with a dark inner edge: visible on any background.
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(radius.saturating_add(2)),
            Stroke::new(2.0, Color32::BLACK),
            StrokeKind::Outside,
        );
        ui.painter().rect_stroke(
            rect.expand(4.0),
            CornerRadius::same(radius.saturating_add(4)),
            Stroke::new(4.0, FOCUS),
            StrokeKind::Outside,
        );
        focus_nav::ring_drawn(ui.ctx(), response.id);
        return;
    }
    if response.has_focus() {
        let t = crate::theme::animate(ui.ctx(), response.id.with("pulse"), true, 0.15);
        let rect = glide(ui.ctx(), response.id, rect);
        // Outer glow only (never painted over the element's own content/artwork).
        for i in 1..=5u8 {
            let k = f32::from(i);
            ui.painter().rect_stroke(
                rect.expand(3.0 + 2.0 * k),
                CornerRadius::same(radius.saturating_add(3 + 2 * i)),
                Stroke::new(2.0, GREEN_BRIGHT.gamma_multiply(0.10 * t * (1.0 - k / 6.0))),
                StrokeKind::Outside,
            );
        }
        ui.painter().rect_stroke(
            rect.expand(2.0 + t),
            CornerRadius::same(radius.saturating_add(3)),
            Stroke::new(3.0, FOCUS),
            StrokeKind::Outside,
        );
        focus_nav::ring_drawn(ui.ctx(), response.id);
    }
}

/// How long the focus ring takes to slide from one item to the next.
const GLIDE_SECS: f64 = 0.12;

#[derive(Clone, Copy)]
struct Glide {
    id: Id,
    from: Rect,
    to: Rect,
    since: f64,
    frame: u64,
}

/// The focus ring slides from the previous item to the new one (as in the iOS app),
/// instead of jumping. It snaps with Reduce motion, after a pause, or across a long
/// distance (a new page or tab).
fn glide(ctx: &egui::Context, id: Id, rect: Rect) -> Rect {
    let key = self::id("focus-glide");
    let now = ctx.input(|i| i.time);
    let frame = ctx.cumulative_frame_nr();
    let prev: Option<Glide> = ctx.data(|d| d.get_temp(key));
    let next = match prev {
        Some(g) if g.id == id => Glide {
            to: rect,
            frame,
            ..g
        },
        Some(g)
            if !crate::theme::reduced_motion(ctx)
                && frame.saturating_sub(g.frame) <= 2
                && g.to.center().distance(rect.center()) < 900.0 =>
        {
            Glide {
                id,
                from: glide_at(&g, now),
                to: rect,
                since: now,
                frame,
            }
        }
        _ => Glide {
            id,
            from: rect,
            to: rect,
            since: f64::NEG_INFINITY,
            frame,
        },
    };
    ctx.data_mut(|d| d.insert_temp(key, next));
    if now - next.since < GLIDE_SECS {
        ctx.request_repaint();
    }
    glide_at(&next, now)
}

fn glide_at(g: &Glide, now: f64) -> Rect {
    let t = ((now - g.since) / GLIDE_SECS).clamp(0.0, 1.0) as f32;
    // Ease out: quick start, gentle landing.
    let e = 1.0 - (1.0 - t) * (1.0 - t);
    Rect::from_min_max(g.from.min.lerp(g.to.min, e), g.from.max.lerp(g.to.max, e))
}

/// Registers a response for controller navigation and returns whether it is focused
/// (focus or hover both count as "selected" visually).
pub fn nav(ui: &Ui, response: &Response) -> bool {
    focus_nav::register(ui, response);
    response.has_focus() || response.hovered()
}

/// A click-and-focus target. Returns the response; the caller paints.
pub fn target(ui: &mut Ui, size: Vec2, label: &str) -> (Rect, Response) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let label = label.to_owned();
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
    focus_nav::register(ui, &response);
    (rect, response)
}

/// A pill button (primary = green). Returns the response; activated on click or A.
pub fn button(ui: &mut Ui, text: &str, icon: Option<Icon>, primary: bool, height: f32) -> Response {
    let font = semibold(height * 0.38);
    let text_w = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), TEXT)
        .size()
        .x;
    let icon_w = if icon.is_some() {
        height * 0.5 + 10.0
    } else {
        0.0
    };
    let width = (text_w + icon_w + height * 0.9).max(height * 2.6);
    let (rect, response) = target(ui, vec2(width, height), text);
    let selected = response.has_focus() || response.hovered();
    let t = crate::theme::animate(ui.ctx(), response.id.with("sel"), selected, 0.12);
    let (base, hot, fg) = if primary {
        (GREEN, GREEN_BRIGHT, Color32::WHITE)
    } else {
        (SURFACE_HOT, Color32::from_rgb(0xe8, 0xec, 0xea), TEXT)
    };
    let fill = mix(base, hot, t);
    let fg = if !primary && t > 0.5 { BG } else { fg };
    ui.painter().rect(
        rect,
        CornerRadius::same(RADIUS),
        fill,
        Stroke::new(
            1.0,
            if primary {
                Color32::TRANSPARENT
            } else {
                BORDER_HOT
            },
        ),
        StrokeKind::Inside,
    );
    focus_outline(ui, &response, rect, RADIUS);
    let mut x = rect.center().x - (text_w + icon_w) / 2.0;
    if let Some(icon) = icon {
        let s = height * 0.5;
        icons::paint(
            ui.painter(),
            Rect::from_center_size(pos2(x + s / 2.0, rect.center().y), Vec2::splat(s)),
            icon,
            fg,
        );
        x += icon_w;
    }
    ui.painter().text(
        pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        font,
        fg,
    );
    response
}

/// Paints a full-rect vertical gradient.
pub fn vgradient(ui: &Ui, rect: Rect, top: Color32, bottom: Color32) {
    crate::ui::widgets::vertical_gradient(ui, rect, top, bottom);
}

/// Controller glyph (A/B/X/Y/LB/RB/≡/⧉) for hints.
pub fn glyph(ui: &Ui, center: Pos2, label: &str, size: f32) -> Rect {
    // Menus with A and B swapped show the button that actually does the action.
    let label = match (SWAP_AB.load(std::sync::atomic::Ordering::Relaxed), label) {
        (true, "A") => "B",
        (true, "B") => "A",
        _ => label,
    };
    let color = match label {
        "A" => Color32::from_rgb(0x5c, 0xc1, 0x4e),
        "B" => Color32::from_rgb(0xe2, 0x4b, 0x3f),
        "X" => Color32::from_rgb(0x3b, 0x8e, 0xea),
        "Y" => Color32::from_rgb(0xf0, 0xc0, 0x2f),
        _ => TEXT_DIM,
    };
    let wide = label.chars().count() > 1;
    let rect = Rect::from_center_size(center, vec2(if wide { size * 1.6 } else { size }, size));
    let radius = if wide { 5 } else { (size / 2.0) as u8 };
    if wide || color == TEXT_DIM {
        // Shoulder/system buttons: a neutral key cap.
        ui.painter().rect(
            rect,
            CornerRadius::same(radius),
            SURFACE_HOT,
            Stroke::new(1.0, BORDER_HOT),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            bold(size * 0.46),
            TEXT,
        );
    } else {
        // Face buttons: filled in their colour, dark letter.
        ui.painter().circle_filled(rect.center(), size / 2.0, color);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            bold(size * 0.55),
            BG,
        );
    }
    rect
}

/// A row of controller hints, right-aligned at `right_bottom`.
pub fn hints(ui: &Ui, right_bottom: Pos2, items: &[(&str, &str)]) {
    let mut x = right_bottom.x;
    let y = right_bottom.y - 14.0;
    for (button, text) in items.iter().rev() {
        let galley = ui
            .painter()
            .layout_no_wrap((*text).to_owned(), font(14.0), dim());
        x -= galley.size().x;
        ui.painter()
            .galley(pos2(x, y - galley.size().y / 2.0), galley, dim());
        x -= 8.0;
        let w = if button.chars().count() > 1 {
            22.0 * 1.6
        } else {
            22.0
        };
        glyph(ui, pos2(x - w / 2.0, y), button, 22.0);
        x -= w + 24.0;
    }
}

/// Section heading above a rail.
pub fn heading(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    ui.painter().text(
        pos2(rect.left(), rect.center().y + 2.0),
        Align2::LEFT_CENTER,
        text,
        bold(SECTION),
        TEXT,
    );
}

/// Battery icon with fill level.
pub fn battery_icon(ui: &Ui, rect: Rect, percent: u8, charging: bool) {
    let body = Rect::from_min_max(rect.min, pos2(rect.max.x - 3.0, rect.max.y));
    let color = if percent <= 15 && !charging {
        DANGER
    } else {
        TEXT
    };
    ui.painter().rect_stroke(
        body,
        CornerRadius::same(3),
        Stroke::new(1.5, color),
        StrokeKind::Inside,
    );
    ui.painter().rect_filled(
        Rect::from_center_size(
            pos2(rect.max.x - 1.5, rect.center().y),
            vec2(3.0, rect.height() * 0.4),
        ),
        1.0,
        color,
    );
    let inner = body.shrink(3.0);
    let fill_w = inner.width() * f32::from(percent.min(100)) / 100.0;
    ui.painter().rect_filled(
        Rect::from_min_size(inner.min, vec2(fill_w, inner.height())),
        1.0,
        if charging { GREEN_BRIGHT } else { color },
    );
}

/// Wi-Fi strength bars (0–4).
pub fn wifi_icon(ui: &Ui, rect: Rect, bars: u8, connected: bool) {
    for i in 0..4u8 {
        let h = rect.height() * (0.3 + 0.7 * f32::from(i) / 3.0);
        let w = rect.width() / 5.0;
        let x = rect.left() + f32::from(i) * (w + w / 3.0);
        let bar = Rect::from_min_max(pos2(x, rect.bottom() - h), pos2(x + w, rect.bottom()));
        let on = connected && i < bars;
        ui.painter().rect_filled(
            bar,
            1.0,
            if on {
                TEXT
            } else {
                TEXT_FAINT.gamma_multiply(0.5)
            },
        );
    }
}

/// Circular avatar with initials (the gamerpic image is painted over it when loaded).
pub fn avatar_placeholder(ui: &Ui, center: Pos2, radius: f32, name: &str) {
    ui.painter().circle_filled(center, radius, GREEN_DARK);
    let initial = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into());
    ui.painter()
        .text(center, Align2::CENTER_CENTER, initial, bold(radius), TEXT);
}

/// A coloured status dot.
pub fn dot(ui: &Ui, center: Pos2, color: Color32) {
    ui.painter().circle_filled(center, 5.0, color);
}

/// Stable id helper.
pub fn id(parts: &str) -> Id {
    Id::unique(("nexus", parts))
}
