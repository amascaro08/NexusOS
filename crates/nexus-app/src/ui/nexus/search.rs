//! Controller-friendly search: an on-screen keyboard plus live results from the real
//! cloud catalogue. A physical keyboard types into the same query.

use egui::{Align2, CornerRadius, Rect, Ui, pos2, vec2};
use nexus_proto::models::LibraryCard;

use super::style::{self, TEXT, TEXT_DIM};
use super::tiles;
use crate::ui::widgets::ArtworkSource;

#[derive(Debug, Default)]
pub struct Search {
    pub query: String,
    keyboard: super::osk::Keyboard,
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

        // Keyboard (shared with Wi-Fi passwords: capitals, digits and symbols).
        let key = 50.0;
        let kb = self.keyboard.show(
            ui,
            "search",
            pos2(left, field.bottom() + 24.0),
            key,
            &mut self.query,
            64,
            true,
            &[("clear", "Clear", 1.6), ("done", "Done", 2.0)],
        );
        let first_key = kb.first_key;
        match kb.extra {
            Some("clear") => self.query.clear(),
            Some("done") => out = SearchOut::Close,
            _ => {}
        }
        if !self.focus_set {
            if let Some(id) = first_key {
                ui.memory_mut(|m| m.request_focus(id));
            }
            self.focus_set = true;
        }

        // Results.
        let results_left = left + super::osk::Keyboard::width(key) + 40.0;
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
