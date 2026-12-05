// NexusOS — GPL-3.0-only.
use super::{DashAction, style};
use crate::captures::{Command, Snapshot};
use crate::ui::icons::Icon;
#[derive(Default)]
pub struct Gallery {
    delete: Option<String>,
    preview: Option<String>,
    texture: Option<(String, egui::TextureHandle)>,
}
impl Gallery {
    pub fn back(&mut self) -> bool {
        if self.delete.take().is_some() {
            return true;
        }
        if self.preview.take().is_some() {
            self.texture = None;
            return true;
        }
        false
    }
    pub fn view_key(&self) -> (Option<&str>, Option<&str>) {
        (self.preview.as_deref(), self.delete.as_deref())
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}
fn button(ui: &mut egui::Ui, label: &str, icon: Icon) -> bool {
    style::button(ui, label, Some(icon), false, 48.0).clicked()
}
pub fn show(
    ui: &mut egui::Ui,
    state: &mut Gallery,
    snapshot: &Snapshot,
    actions: &mut Vec<DashAction>,
) {
    ui.label("Screenshots save the decoded source picture, before FSR and without NexusOS overlays. Use the in-game guide to take one. No automatic recording or uploads.");
    ui.label(&snapshot.message);
    if let Some(id) = state.delete.clone() {
        ui.heading("Delete this screenshot?");
        ui.label(&id);
        ui.label("This permanently removes this file from Pictures/NexusOS/Screenshots.");
        ui.add_enabled_ui(!snapshot.busy, |ui| {
            if button(ui, "Keep screenshot", Icon::ChevronLeft) {
                state.delete = None;
            }
            if button(ui, "Delete screenshot permanently", Icon::Close) {
                actions.push(DashAction::Capture(Command::Delete(id)));
                state.reset();
            }
        });
        return;
    }
    if let Some(id) = state.preview.clone() {
        if button(ui, "Back to gallery", Icon::ChevronLeft) {
            state.reset();
            return;
        }
        ui.label(&id);
        if let Some((loaded, image)) = &snapshot.preview
            && *loaded == id
        {
            if state.texture.as_ref().is_none_or(|(key, _)| key != loaded) {
                state.texture = Some((
                    loaded.clone(),
                    ui.ctx().load_texture(
                        "capture-preview",
                        image.as_ref().clone(),
                        egui::TextureOptions::LINEAR,
                    ),
                ));
            }
            if let Some((_, texture)) = &state.texture {
                ui.add(
                    egui::Image::from_texture(texture)
                        .max_size(egui::vec2(ui.available_width().min(900.0), 480.0)),
                );
            }
        } else {
            ui.label(if snapshot.busy {
                "Loading preview…"
            } else {
                "Preview unavailable. Return to the gallery and retry."
            });
        }
        if !snapshot.busy && button(ui, "Review deletion", Icon::Close) {
            state.delete = Some(id);
        }
        return;
    }
    ui.add_enabled_ui(!snapshot.busy,|ui| {
        if button(ui,if snapshot.loaded {"Refresh gallery"} else {"Load captures"},Icon::Refresh) { actions.push(DashAction::Capture(Command::Refresh)); }
        if button(ui,"Open Pictures/NexusOS/Screenshots",Icon::External) { actions.push(DashAction::Capture(Command::OpenFolder)); }
        if snapshot.loaded && snapshot.entries.is_empty() { ui.label("No screenshots yet. Connect a stream, open the guide and choose Take screenshot."); }
        if snapshot.truncated { ui.label("Showing up to 100 captures from a bounded folder scan. Open the folder to manage older files."); }
        for entry in snapshot.entries.iter() {
            if button(ui,&format!("{} · {:.1} MiB",entry.id,entry.bytes as f64/(1024.0*1024.0)),Icon::Monitor) {
                state.preview=Some(entry.id.clone()); state.texture=None;
                actions.push(DashAction::Capture(Command::Preview(entry.id.clone())));
            }
        }
    });
}
#[cfg(test)]
pub(crate) fn render_fixtures(out: &std::path::Path) {
    use egui_kittest::Harness;
    let id = "NexusOS-20261205-120000-000000000.png".to_owned();
    let mut pixels = Vec::new();
    for y in 0..216 {
        for x in 0..384 {
            pixels.push(egui::Color32::from_rgb(
                (x * 255 / 384) as u8,
                (y * 255 / 216) as u8,
                100,
            ));
        }
    }
    let snapshot = Snapshot {
        loaded: true,
        entries: std::sync::Arc::new(vec![crate::captures::Entry {
            id: id.clone(),
            bytes: 163840,
        }]),
        preview: Some((
            id.clone(),
            std::sync::Arc::new(egui::ColorImage::new([384, 216], pixels)),
        )),
        message: "Synthetic UI fixture — no real gameplay or hardware result".into(),
        ..Default::default()
    };
    for case in ["gallery", "preview", "delete"] {
        let mut state = Gallery::default();
        if case != "gallery" {
            state.preview = Some(id.clone());
        }
        if case == "delete" {
            state.delete = Some(id.clone());
        }
        let mut h = Harness::builder()
            .with_size(egui::vec2(1280.0, 720.0))
            .with_context_setup(crate::theme::apply)
            .allow_missing_glyphs()
            .wgpu()
            .build_ui(|ui| {
                ui.add_space(20.0);
                ui.heading("Captures");
                show(ui, &mut state, &snapshot, &mut Vec::new());
                crate::ui::focus_nav::end_frame(ui.ctx());
            });
        h.run_steps(3);
        h.render()
            .unwrap()
            .save(out.join(format!("capture-{case}.png")))
            .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn back_cancels_delete_before_closing_preview() {
        let mut ui = Gallery {
            delete: Some("capture".into()),
            preview: Some("capture".into()),
            ..Default::default()
        };
        assert!(ui.back());
        assert!(ui.delete.is_none());
        assert!(ui.preview.is_some());
        assert!(ui.back());
        assert!(!ui.back());
    }
}
