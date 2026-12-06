//! The shared on-screen keyboard: letters, capitals, digits and symbols, controller
//! first. Used by search and Wi-Fi passwords so every text entry behaves the same.

use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Ui, Vec2, pos2, vec2};

use super::style::{self, TEXT};

pub const LOWER: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl@", "zxcvbnm-_."];
pub const UPPER: [&str; 4] = ["1234567890", "QWERTYUIOP", "ASDFGHJKL@", "ZXCVBNM-_."];
pub const SYMBOLS: [&str; 4] = ["!@#$%^&*()", "~`=+[]{}\\|", ";:'\",<>/?€", "£¥§°•¿¡«»¬"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layer {
    #[default]
    Lower,
    Upper,
    Symbols,
}

/// One extra key on the bottom row: `(id, label, width in key units)`.
pub type Extra<'a> = (&'static str, &'a str, f32);

#[derive(Debug, Default, Clone)]
pub struct Keyboard {
    pub layer: Layer,
}

/// What a frame of the keyboard produced.
#[derive(Debug, Default)]
pub struct Output {
    /// The id of an extra key that was pressed.
    pub extra: Option<&'static str>,
    /// The first letter key (to focus when the keyboard opens).
    pub first_key: Option<egui::Id>,
    /// The bottom of the keyboard.
    pub bottom: f32,
}

impl Keyboard {
    /// Draws the keyboard at `origin` with `key`-sized keys and edits `text` (at most
    /// `max_len` characters). `id` keeps key ids stable per screen; they are positional,
    /// so focus stays put when the layer changes. Disabled while `!enabled`.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        id: &str,
        origin: Pos2,
        key: f32,
        text: &mut String,
        max_len: usize,
        enabled: bool,
        extras: &[Extra<'_>],
    ) -> Output {
        let gap = 6.0;
        let mut out = Output::default();
        let rows = match self.layer {
            Layer::Lower => LOWER,
            Layer::Upper => UPPER,
            Layer::Symbols => SYMBOLS,
        };
        for (r, row) in rows.iter().enumerate() {
            for (c, ch) in row.chars().enumerate() {
                let rect = Rect::from_min_size(
                    origin + vec2(c as f32 * (key + gap), r as f32 * (key + gap)),
                    Vec2::splat(key),
                );
                let resp = key_button(ui, rect, &format!("{id}-key-{r}-{c}"), &ch.to_string());
                out.first_key.get_or_insert(resp.id);
                if resp.clicked() && enabled && text.chars().count() < max_len {
                    text.push(ch);
                }
            }
        }
        let y = origin.y + 4.0 * (key + gap);
        let mut specials: Vec<Extra<'_>> = vec![
            (
                "shift",
                if self.layer == Layer::Upper {
                    "abc"
                } else {
                    "⇧ ABC"
                },
                1.6,
            ),
            (
                "symbols",
                if self.layer == Layer::Symbols {
                    "abc"
                } else {
                    "#+="
                },
                1.4,
            ),
            ("space", "Space", 2.2),
            ("delete", "⌫", 1.2),
        ];
        specials.extend_from_slice(extras);
        let mut x = origin.x;
        for (key_id, label, w) in specials {
            let width = key * w + gap * (w - 1.0);
            let rect = Rect::from_min_size(pos2(x, y), vec2(width, key));
            let resp = key_button(ui, rect, &format!("{id}-key-{key_id}"), label);
            if resp.clicked() && enabled {
                match key_id {
                    "shift" => {
                        self.layer = if self.layer == Layer::Upper {
                            Layer::Lower
                        } else {
                            Layer::Upper
                        }
                    }
                    "symbols" => {
                        self.layer = if self.layer == Layer::Symbols {
                            Layer::Lower
                        } else {
                            Layer::Symbols
                        }
                    }
                    "space" => {
                        if text.chars().count() < max_len {
                            text.push(' ');
                        }
                    }
                    "delete" => {
                        text.pop();
                    }
                    other => out.extra = Some(other),
                }
            }
            x += width + gap;
        }
        out.bottom = y + key;
        out
    }

    /// Width of the letter area for `key`-sized keys.
    pub fn width(key: f32) -> f32 {
        10.0 * key + 9.0 * 6.0
    }
}

pub fn key_button(ui: &mut Ui, rect: Rect, id: &str, label: &str) -> egui::Response {
    let response = ui.interact(rect, style::id(id), egui::Sense::click());
    let name = label.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
    crate::ui::focus_nav::register(ui, &response);
    let sel = response.has_focus() || response.hovered();
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        if sel {
            Color32::from_rgb(0xe8, 0xec, 0xea)
        } else {
            style::SURFACE_HOT
        },
        egui::Stroke::new(1.0, style::BORDER),
        egui::StrokeKind::Inside,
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
    style::focus_outline(ui, &response, rect, 6);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_have_ten_unique_keys_per_row() {
        for layer in [LOWER, UPPER, SYMBOLS] {
            let mut all: Vec<char> = Vec::new();
            for row in layer {
                assert_eq!(row.chars().count(), 10, "{row}");
                all.extend(row.chars());
            }
            let mut dedup = all.clone();
            dedup.sort_unstable();
            dedup.dedup();
            assert_eq!(dedup.len(), all.len());
        }
    }
}
