//! Controller-friendly search: an on-screen keyboard plus live results from the real
//! cloud catalogue. A physical keyboard types into the same query.

use egui::{Align2, CornerRadius, Rect, Ui, Vec2, pos2, vec2};
use nexus_proto::models::LibraryCard;

use super::style::{self, TEXT, TEXT_DIM};
use super::tiles;
use crate::ui::widgets::ArtworkSource;

const ROWS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl'", "zxcvbnm-:&"];

#[derive(Debug, Default)]
pub struct Search {
    pub query: String,
    focus_set: bool,
    return_focus: Option<egui::Id>,
}

pub enum SearchOut {
    None,
    Close,
    Open(String),
}

/// Case-insensitive match on every word of `query` against the title name.
pub fn matches(card: &LibraryCard, query: &str) -> bool {
    let name = card.name.to_lowercase();
    query
        .split_whitespace()
        .all(|w| name.contains(&w.to_lowercase()))
}

impl Search {
    pub fn reset(&mut self) {
        self.query.clear();
        self.focus_set = false;
        self.return_focus = None;
    }

    pub fn restore_focus(&mut self, id: Option<egui::Id>) {
        self.return_focus = id;
        self.focus_set = id.is_some();
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        all: &[&LibraryCard],
        artwork: &dyn ArtworkSource,
        is_favorite: &dyn Fn(&str) -> bool,
    ) -> SearchOut {
        let mut out = SearchOut::None;
        // Physical keyboard text.
        if ui.is_enabled() && ui.ctx().memory(|m| m.allows_interaction(ui.layer_id())) {
            ui.ctx().input(|i| {
                for e in &i.events {
                    if let egui::Event::Text(t) = e {
                        self.query.push_str(t);
                    }
                }
            });
            if ui.ctx().input(|i| i.key_pressed(egui::Key::Backspace)) {
                self.query.pop();
            }
        }

        let area = ui.max_rect();
        ui.painter()
            .rect_filled(area, 0.0, egui::Color32::from_black_alpha(215));
        let left = area.left() + style::PAD;
        // Query field.
        let field = Rect::from_min_size(pos2(left, area.top() + 90.0), vec2(560.0, 52.0));
        ui.painter()
            .rect_filled(field, CornerRadius::same(style::RADIUS), style::TILE_HIGH);
        let shown = if self.query.is_empty() {
            "Search games"
        } else {
            &self.query
        };
        ui.painter().text(
            pos2(field.left() + 18.0, field.center().y),
            Align2::LEFT_CENTER,
            shown,
            style::font(20.0),
            if self.query.is_empty() {
                TEXT_DIM
            } else {
                TEXT
            },
        );

        // Keyboard.
        let key = 50.0;
        let gap = 6.0;
        let mut first_key = None;
        let kb_top = field.bottom() + 24.0;
        for (r, row) in ROWS.iter().enumerate() {
            for (c, ch) in row.chars().enumerate() {
                let rect = Rect::from_min_size(
                    pos2(
                        left + c as f32 * (key + gap),
                        kb_top + r as f32 * (key + gap),
                    ),
                    Vec2::splat(key),
                );
                if let Some(resp) = self.key(ui, rect, &ch.to_string()) {
                    if first_key.is_none() {
                        first_key = Some(resp.id);
                    }
                    if resp.clicked() {
                        self.query.push(ch);
                    }
                }
            }
        }
        let bottom_y = kb_top + 4.0 * (key + gap);
        let specials: [(&str, f32); 4] = [
            ("Space", 3.0),
            ("⌫ Delete", 2.5),
            ("Clear", 2.0),
            ("Done", 2.0),
        ];
        let mut x = left;
        for (label, w) in specials {
            let width = key * w + gap * (w - 1.0);
            let rect = Rect::from_min_size(pos2(x, bottom_y), vec2(width, key));
            if let Some(resp) = self.key(ui, rect, label)
                && resp.clicked()
            {
                match label {
                    "Space" => self.query.push(' '),
                    "Clear" => self.query.clear(),
                    "Done" => out = SearchOut::Close,
                    _ => {
                        self.query.pop();
                    }
                }
            }
            x += width + gap;
        }
        if !self.focus_set {
            if let Some(id) = first_key {
                ui.memory_mut(|m| m.request_focus(id));
            }
            self.focus_set = true;
        }

        // Results.
        let results_left = left + 10.0 * (key + gap) + 40.0;
        let results = Rect::from_min_max(
            pos2(results_left, area.top() + 90.0),
            pos2(area.right() - style::PAD, area.bottom() - 60.0),
        );
        let hits: Vec<&LibraryCard> = if self.query.trim().is_empty() {
            Vec::new()
        } else {
            all.iter()
                .copied()
                .filter(|c| matches(c, &self.query))
                .take(60)
                .collect()
        };
        ui.painter().text(
            pos2(results.left(), results.top() - 30.0),
            Align2::LEFT_CENTER,
            if self.query.trim().is_empty() {
                "Start typing to search available game sources".to_owned()
            } else {
                format!(
                    "{} result{}",
                    hits.len(),
                    if hits.len() == 1 { "" } else { "s" }
                )
            },
            style::font(15.0),
            TEXT_DIM,
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(results));
        egui::ScrollArea::vertical()
            .id_salt(style::id("search-results"))
            .show(&mut child, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(18.0, 18.0);
                    for card in hits {
                        let (t, response) =
                            tiles::game_tile(ui, card, 132.0, artwork, is_favorite(&card.title_id));
                        if self.return_focus == Some(response.id) {
                            response.request_focus();
                            response.scroll_to_me(Some(egui::Align::Center));
                            self.return_focus = None;
                        }
                        if t.activated {
                            out = SearchOut::Open(card.title_id.clone());
                        }
                    }
                });
            });
        if self.return_focus.take().is_some() {
            // The selected game disappeared while its details were open.
            if let Some(id) = first_key {
                ui.memory_mut(|m| m.request_focus(id));
            }
        }
        style::hints(
            ui,
            pos2(area.right() - style::PAD, area.bottom() - 16.0),
            &[("A", "Select"), ("B", "Close")],
        );
        if ui.ctx().memory(|m| m.allows_interaction(ui.layer_id()))
            && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape))
        {
            out = SearchOut::Close;
        }
        out
    }

    fn key(&self, ui: &mut Ui, rect: Rect, label: &str) -> Option<egui::Response> {
        let id = style::id(&format!("osk-{label}"));
        let response = ui.interact(rect, id, egui::Sense::click());
        crate::ui::focus_nav::register(ui, &response);
        let sel = response.has_focus() || response.hovered();
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(4),
            if sel {
                egui::Color32::from_rgb(0xe8, 0xec, 0xea)
            } else {
                style::TILE
            },
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            style::semibold(if label.len() > 1 { 15.0 } else { 20.0 }),
            if sel { style::BG } else { TEXT },
        );
        style::focus_outline(ui, &response, rect, 4);
        Some(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_matching() {
        let card = LibraryCard {
            name: "Forza Horizon 5".into(),
            ..LibraryCard::default()
        };
        assert!(matches(&card, "forza"));
        assert!(matches(&card, "horizon  forza"));
        assert!(!matches(&card, "halo"));
    }
}
