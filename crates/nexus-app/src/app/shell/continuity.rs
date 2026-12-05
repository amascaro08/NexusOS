// NexusOS — GPL-3.0-only.
use super::*;
use crate::{
    smart_resume::{Record, Source},
    state::AuthState,
};
impl App {
    fn resume_account(&self) -> Option<&str> {
        (!self.guest
            && self
                .controllers
                .session
                .with(|s| s.state == AuthState::Authenticated))
        .then_some(self.nexus.resume_owner.as_deref())
        .flatten()
    }
    pub(super) fn smart_resume_tick(&mut self, ctx: &egui::Context, settings: &AppSettings) {
        if settings.smart_resume
            && self.nexus.smart.is_none()
            && self.services.is_some()
            && !self.nexus.smart_start_attempted
            && let Some(root) = crate::settings::data_dir().map(|p| p.join("resume"))
        {
            self.nexus.smart_start_attempted = true;
            let repaint = ctx.clone();
            match crate::smart_resume::Service::spawn(
                root,
                Arc::new(move || repaint.request_repaint()),
            ) {
                Ok(service) => self.nexus.smart = Some(service),
                Err(_) => self
                    .nexus
                    .dashboard
                    .show_toast("Cannot start private session memory", ctx.input(|i| i.time)),
            }
        }
        if !settings.smart_resume {
            self.nexus.smart_start_attempted = false;
            self.nexus.resume_review = None;
            self.nexus.smart_recorded = false;
            if self.nexus.smart_enabled {
                if let Some(service) = &self.nexus.smart
                    && !service.forget()
                {
                    return;
                }
                self.nexus.smart_enabled = false;
            }
            return;
        }
        self.nexus.smart_enabled = true;
        let connected = self
            .controllers
            .stream
            .with(|s| s.connected() && s.video_frame_serial > 0);
        if !connected {
            self.nexus.smart_recorded = false;
            return;
        }
        if self.nexus.smart_recorded {
            return;
        }
        if let Some(command) = self.controllers.stream.with(|s| s.last_start.clone())
            && let Some(record) = Record::connected(&command, self.resume_account(), settings)
            && let Some(service) = &self.nexus.smart
        {
            self.nexus.smart_recorded = service.remember(record);
        }
    }
    fn resume_action(&self, record: &Record) -> Result<DashAction, &'static str> {
        let settings = self.controllers.settings.read();
        if !settings.smart_resume
            || !record
                .source
                .available_to(self.resume_account(), settings.pc_streaming_enabled)
        {
            return Err("Sign in with the matching Xbox account, or enable the required provider.");
        }
        if self.controllers.stream.with(|s| s.active) || crate::local_game::status().active() {
            return Err("Finish the active game or stream before reconnecting.");
        }
        if self
            .nexus
            .platform
            .as_ref()
            .is_some_and(|p| p.with(|s| s.network.as_ref().is_some_and(|n| !n.connected)))
        {
            return Err("Network is offline. Reconnect before continuing.");
        }
        match &record.source {
            Source::Home{id,..}=>self.nexus.consoles.with(|s| {
                if s.loading || !s.loaded_once {return Err("Refresh Xbox availability before continuing.");}
                let console=s.consoles.iter().find(|c|c.server_id==*id && c.remote_play).ok_or("The remembered Xbox is unavailable. Refresh or choose another console.")?;
                if console.can_wake && !console.is_on() {Ok(DashAction::WakeAndConnect(id.clone()))}
                else if console.is_on() || console.power_state.eq_ignore_ascii_case("Unknown") {Ok(DashAction::ConnectConsole{server_id:id.clone(),name:console.name.clone()})}
                else {Err("Turn on the Xbox or enable remote wake, then refresh availability.")}
            }),
            Source::Cloud{id,..}=>self.controllers.library.with(|s| {
                if s.is_loading || !s.last_error.is_empty() || s.authentication_required {return Err("Refresh the cloud catalogue after signing in before continuing.");}
                s.item_by_id(id).map(|c|DashAction::Play(c.clone())).ok_or("This title is not in the current cloud catalogue. Refresh or choose another game.")
            }),
            Source::Pc{id,app,label}=>Ok(DashAction::PlayPc{host_id:id.clone(),app_id:*app,title_name:label.clone()}),
        }
    }
    pub(super) fn resume_review_window(&mut self, ctx: &egui::Context) {
        let Some((record, baseline)) = self.nexus.resume_review.clone() else {
            return;
        };
        let current = self.controllers.settings.read().clone();
        let still_saved = self
            .nexus
            .smart
            .as_ref()
            .and_then(|s| s.snapshot().record)
            .is_some_and(|r| *r == *record);
        if !current.smart_resume
            || !still_saved
            || !record
                .source
                .available_to(self.resume_account(), current.pc_streaming_enabled)
            || self.controllers.stream.with(|s| s.active)
            || crate::local_game::status().active()
        {
            self.nexus.resume_review = None;
            self.pad_nav.suspend();
            return;
        }
        let launch = self.resume_action(&record);
        let restore = record.restore(&current);
        let changed = current != baseline;
        let mut choice = 0;
        let response=egui::Modal::new(egui::Id::unique("continue-playing-review")).show(ctx,|ui| {
            ui.set_width((ctx.content_rect().width()-80.0).clamp(240.0,820.0));
            egui::ScrollArea::vertical().id_salt("resume-review-scroll").max_height((ctx.content_rect().height()-100.0).max(150.0)).show(ui,|ui| {
            ui.heading("Continue Playing");ui.label(record.source.label());ui.label(record.source.provider());
            ui.label("NexusOS starts a new connection. The console/service controls the game state; game memory is not restored by NexusOS.");
            if matches!(record.source,Source::Pc{..}) {ui.label("The saved host, certificate and app are rechecked during connection. Current per-host PC preferences are used.");}
            else {for line in record.settings.summary(){ui.label(line);}}
            if let Err(error)=&launch {ui.label(*error);}
            if let Err(error)=&restore {ui.label(*error);}
            if changed {ui.label("Settings changed since this review opened. Cancel and reopen to review the new setup.");}
            let cancel=profile_button(ui,"Cancel continuation");
            if self.nexus.resume_review_focus {crate::ui::focus_nav::focus_target(ctx,cancel.id);self.nexus.resume_review_focus=false;}
            if cancel.clicked(){choice=1;}
            ui.add_enabled_ui(launch.is_ok() && !changed,|ui|{
                if profile_button(ui,"Connect using current settings").clicked(){choice=2;}
            });
            ui.add_enabled_ui(launch.is_ok() && restore.is_ok() && !changed,|ui|{
                if profile_button(ui,"Restore saved setup and connect").clicked(){choice=3;}
            });
            if !matches!(record.source,Source::Pc{..}) && profile_button(ui,"Refresh Xbox and cloud availability").clicked(){choice=4;}
            if profile_button(ui,"Forget this remembered session").clicked(){choice=5;}
            });
        });
        if response.should_close() || choice == 1 {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            self.nexus.resume_review = None;
            self.nexus.dashboard.restore_external_focus(ctx, None);
            self.pad_nav.suspend();
        } else if choice == 4 {
            self.nexus.consoles.send(ConsoleCommand::Refresh);
            self.controllers
                .library
                .send(LibraryCommand::Refresh { force: true });
        } else if choice == 5 {
            if let Some(service) = &self.nexus.smart {
                service.forget();
            }
            self.nexus.resume_review = None;
        } else if choice == 2 || choice == 3 {
            // Re-resolve after the click; stale source/settings actions cannot launch.
            let Ok(action) = self.resume_action(&record) else {
                return;
            };
            if *self.controllers.settings.read() != baseline {
                return;
            }
            if choice == 3 {
                let Ok(next) = record.restore(&baseline) else {
                    return;
                };
                if self.settings_store.save_if_changed(&next).is_err() {
                    self.nexus.dashboard.show_toast(
                        "Cannot save the restored setup; nothing was launched",
                        ctx.input(|i| i.time),
                    );
                    return;
                }
                self.apply_settings(next);
            }
            self.nexus.resume_review = None;
            self.nexus.resume = None;
            self.nexus.wake_owner = None;
            self.dash_action_inner(ctx, action, true);
        }
    }
}
