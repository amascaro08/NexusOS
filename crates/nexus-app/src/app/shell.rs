//! NexusOS shell behaviour layered on the app: the dashboard, the in-stream guide,
//! Remote Play, ROG Ally system buttons, ambient RGB, power profiles, sounds and
//! diagnostics export.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use egui::Ui;
use nexus_platform::rgb::RgbController;
use nexus_platform::status::{PlatformCommand, PlatformMonitor};

use super::App;
use crate::consoles::{ConsoleCommand, ConsoleController, ConsoleHandle, ConsoleSnapshot};
use crate::services::Services;
use crate::sounds::{Sound, UiSounds};
use crate::state::{AppSettings, Handle, LibraryCommand, Repaint, SessionCommand, StreamCommand};
use crate::stream::AmbientSampler;
use crate::ui::nexus::guide::{Guide, GuideAction};
use crate::ui::nexus::{DashAction, DashCtx, DashNav, Dashboard, Tab};
use crate::ui::pad_nav::NavAction;
use crate::user_data;

mod continuity;

const LOG: &str = "Shell";

/// The result slot of a running boot-session change.
type BootJob = Arc<parking_lot::Mutex<Option<Result<String, String>>>>;

pub struct NexusShell {
    pub dashboard: Dashboard,
    pub maintenance: crate::maintenance::Maintenance,
    pub consoles: ConsoleHandle,
    pub platform: Option<PlatformMonitor>,
    pub adaptive_power: crate::power_policy::Adaptive,
    last_power_status: String,
    last_steam_request: u64,
    power_health: crate::power_policy::Health,
    power_tick_at: Option<Instant>,
    power_overlay: bool,
    pub rgb: Option<RgbController>,
    pub ambient: Option<Arc<AmbientSampler>>,
    pub sounds: UiSounds,
    /// The startup chime has had its chance (it plays once, on the first dashboard frame).
    chime_played: bool,
    pub guide: Guide,
    pub guide_open: bool,
    /// The stream keeps running while the dashboard is shown ("Home" in the guide).
    pub minimised: bool,
    seen_guide: u64,
    seen_quick: u64,
    seen_diag: u64,
    seen_stutter: u64,
    seen_screenshot: u64,
    pub stutter: crate::stutter::Monitor,
    stutter_log: crate::stutter_log::StutterLog,
    pub intelligence: crate::intelligence::Adviser,
    pub observations: crate::observation_history::Notebook,
    observation_review: Option<crate::observation_history::Review>,
    last_stutter_report: Option<crate::stutter::StutterReport>,
    pub(super) reporter: Option<crate::reporting::Reporter>,
    report_setup: bool,
    report_token: String,
    report_upper: bool,
    report_preview: Option<String>,
    profile_launch: Option<crate::profile_matching::Pending>,
    pub log_path: Option<PathBuf>,
    was_streaming: bool,
    /// The stream was connected at the last tick (to raise thread priority once connected).
    was_connected: bool,
    was_display_preview: bool,
    /// Retrying library / console loads that failed (offline at start): when to try next
    /// and the current back-off.
    load_retry: Option<(Instant, std::time::Duration)>,
    was_online: bool,
    /// The window size (physical pixels) the zoom was last computed for.
    zoom_for: Option<egui::Vec2>,
    zoom_preference: (u32, bool),
    last_focus: Option<egui::Id>,
    pending_since: Option<Instant>,
    exit: bool,
    /// When no controller has been visible since (for the InputPlumber check).
    no_pad_since: Option<Instant>,
    /// The InputPlumber Xbox-controller switch was attempted (once per run).
    ip_tried: bool,
    /// Restores InputPlumber's original controller presentation on drop (exit).
    pub ip_guard: Arc<parking_lot::Mutex<Vec<nexus_platform::inputplumber::XboxTargetGuard>>>,
    /// NexusOS session: the InputPlumber check and watch were started.
    ip_session_checks: u8,
    /// logind sleep notifications.
    pub sleep: Option<nexus_platform::sleep::SleepWatcher>,
    /// The stream ended for sleep, to restart after waking (and when the system woke).
    pub(super) resume: Option<(StreamCommand, Option<Instant>)>,
    /// In-app updates (production only).
    pub updater: Option<crate::updater::Updater>,
    started: Instant,
    startup_health_checked: bool,
    startup_frames: u8,
    update_checked: bool,
    update_announced: bool,
    boot: crate::boot_session::BootSessionStatus,
    boot_read: Option<Instant>,
    boot_job: Option<BootJob>,
    /// "Save logs" in progress.
    export_job: Option<BootJob>,
    /// Installing a downloaded AppImage from inside the app (no terminal).
    pub installer: crate::self_install::SelfInstaller,
    /// The "install NexusOS" offer was shown once this run.
    install_announced: bool,
    /// A 60 Hz request left by a run that ended mid-stream was cleared at start-up.
    refresh_cleared: bool,
    /// Wi-Fi settings (NetworkManager).
    pub wifi: crate::wifi::WifiHandle,
    /// Friends and achievements (read-only, on demand).
    pub social: crate::social::SocialHandle,
    /// Friends seen online at the last friend-list update (for "came online" toasts).
    friends_online_seen: Option<std::collections::HashSet<String>>,
    friends_polled_at: Option<f64>,
    /// This run wrote the "running" marker (production only).
    pub run_marked: bool,
    /// The previous run did not shut down normally (crash, killed, power loss).
    pub unclean_exit: bool,
    pub pc: Option<crate::pc_hosts::Service>,
    pub captures: crate::captures::Service,
    pub notifications: crate::notifications::Centre,
    capture_completion: u64,
    pub smart: Option<crate::smart_resume::Service>,
    pub resume_owner: Option<String>,
    pub resume_review: Option<(Arc<crate::smart_resume::Record>, AppSettings)>,
    pub(super) smart_recorded: bool,
    smart_enabled: bool,
    smart_start_attempted: bool,
    resume_review_focus: bool,
    wake_owner: Option<String>,
}

impl NexusShell {
    pub fn detached() -> Self {
        Self {
            dashboard: Dashboard::new(),
            maintenance: Default::default(),
            consoles: Handle::detached(ConsoleSnapshot::default()),
            platform: None,
            adaptive_power: Default::default(),
            last_power_status: String::new(),
            last_steam_request: 0,
            power_health: Default::default(),
            power_tick_at: None,
            power_overlay: false,
            rgb: None,
            ambient: None,
            sounds: UiSounds::new(),
            chime_played: false,
            guide: Guide::default(),
            guide_open: false,
            minimised: false,
            seen_guide: 0,
            seen_quick: 0,
            seen_diag: 0,
            seen_stutter: 0,
            seen_screenshot: 0,
            stutter: Default::default(),
            stutter_log: Default::default(),
            intelligence: Default::default(),
            observations: Default::default(),
            observation_review: None,
            last_stutter_report: None,
            reporter: None,
            report_setup: false,
            report_token: String::new(),
            report_upper: false,
            report_preview: None,
            profile_launch: None,
            log_path: None,
            was_streaming: false,
            was_connected: false,
            was_display_preview: false,
            load_retry: None,
            was_online: true,
            zoom_for: None,
            zoom_preference: (0, false),
            last_focus: None,
            pending_since: None,
            exit: false,
            no_pad_since: None,
            ip_tried: false,
            ip_guard: Arc::default(),
            ip_session_checks: 0,
            sleep: None,
            resume: None,
            updater: None,
            started: Instant::now(),
            startup_health_checked: false,
            startup_frames: 0,
            update_checked: false,
            update_announced: false,
            boot: Default::default(),
            boot_read: None,
            boot_job: None,
            export_job: None,
            installer: Default::default(),
            install_announced: false,
            refresh_cleared: false,
            wifi: Handle::detached(Default::default()),
            social: Handle::detached(Default::default()),
            run_marked: false,
            friends_online_seen: None,
            friends_polled_at: None,
            unclean_exit: false,
            pc: None,
            captures: crate::captures::Service::new(),
            notifications: Default::default(),
            capture_completion: 0,
            smart: None,
            resume_owner: None,
            resume_review: None,
            smart_recorded: false,
            smart_enabled: false,
            smart_start_attempted: false,
            resume_review_focus: false,
            wake_owner: None,
        }
    }

    /// Production wiring: console controller, platform monitor, RGB and the ambient
    /// sampler.
    pub fn attach(&mut self, services: &Services, repaint: Repaint, ambient: Arc<AmbientSampler>) {
        self.consoles = ConsoleController::spawn(
            Arc::clone(&services.home_api),
            Arc::clone(&services.xbl),
            Arc::clone(&services.web_token),
            Arc::clone(&repaint),
            services.runtime.clone(),
        );
        let root = nexus_platform::SysRoot::default();
        self.sleep = nexus_platform::sleep::SleepWatcher::spawn(Arc::clone(&repaint));
        // NexusOS Gaming Mode session: Steam isn't there to handle power and volume keys.
        if std::env::var_os("NEXUSOS_SESSION").is_some() {
            nexus_platform::hw_buttons::spawn(&root);
        }
        self.updater = Some(crate::updater::Updater::new(
            services.runtime.clone(),
            Arc::clone(&repaint),
            &services.app_version,
        ));
        self.reporter = Some(crate::reporting::Reporter::spawn(
            services.runtime.clone(),
            Arc::clone(&repaint),
        ));
        self.unclean_exit = crate::run_marker::start();
        self.run_marked = true;
        if self.unclean_exit {
            tracing::warn!(target: LOG, "the previous NexusOS run did not shut down normally");
        }
        self.wifi = crate::wifi::spawn(Arc::clone(&repaint));
        self.social = crate::social::spawn(
            Arc::clone(&services.xbl),
            Arc::clone(&services.web_token),
            Arc::clone(&repaint),
            services.runtime.clone(),
        );
        self.maintenance = crate::maintenance::Maintenance::spawn(Arc::clone(&repaint));
        self.platform = Some(PlatformMonitor::spawn(root.clone(), repaint));
        // Controller lighting is not offered: on current Bazzite InputPlumber owns the
        // ROG Ally's light rings and no colour route is available to other apps.
        let _ = &root;
        self.ambient = Some(ambient);
    }
}

impl App {
    pub fn set_log_path(&mut self, path: Option<PathBuf>) {
        self.nexus.log_path = path;
    }

    /// Whether the user asked to quit (guide or settings "Exit").
    pub fn exit_requested(&self) -> bool {
        self.nexus.exit
    }

    /// Per-frame housekeeping: zoom, sounds, RGB, power profile, wake-and-connect.
    pub(super) fn nexus_tick(&mut self, ctx: &egui::Context) {
        let pc_cancel = self.nexus.dashboard.take_pc_cancel();
        if let Some(pc) = &self.nexus.pc
            && (pc_cancel
                || !self.controllers.settings.read().pc_streaming_enabled
                || self.controllers.stream.with(|s| s.active)
                || crate::local_game::status().active()
                || !self.nexus.dashboard.pc_open()
                || self.settings_open
                || self.nexus.guide_open)
        {
            pc.cancel();
        }
        // Cancel even when authentication routes away from the dashboard, where
        // the modal itself is no longer rendered.
        if self.nexus.profile_launch.is_some()
            && (self
                .controllers
                .session
                .with(|s| s.state != crate::state::AuthState::Authenticated)
                || self.controllers.stream.with(|s| s.active))
        {
            self.nexus.profile_launch = None;
        }
        if self.nexus.observation_review.is_some()
            && (self
                .controllers
                .session
                .with(|s| s.state != crate::state::AuthState::Authenticated)
                || self.controllers.stream.with(|s| s.active))
        {
            self.nexus.observation_review = None;
        }
        if self.nexus.intelligence.has_observation()
            && self
                .controllers
                .session
                .with(|s| s.state != crate::state::AuthState::Authenticated)
        {
            self.nexus.intelligence.invalidate_observation();
        }
        self.nexus.startup_frames = self.nexus.startup_frames.saturating_add(1);
        if !self.nexus.startup_health_checked
            && self.nexus.startup_frames >= 3
            && self.nexus.started.elapsed() >= std::time::Duration::from_secs(20)
        {
            self.nexus.startup_health_checked = true;
            crate::updater::confirm_startup_health();
        }
        let settings = self.controllers.settings.read().clone();
        crate::theme::set_reduced_motion(ctx, settings.reduced_motion);
        self.nexus
            .notifications
            .configure(settings.notification_categories);
        self.nexus.sounds.enabled = settings.ui_sounds;
        // No interface sounds over a game (the guide on top of it included).
        self.nexus.sounds.quiet =
            self.controllers.stream.with(|s| s.active) && !self.nexus.minimised;
        if !self.nexus.chime_played && self.route() == crate::app::Route::Library {
            self.nexus.chime_played = true;
            if settings.ui_sounds && settings.startup_sound {
                self.nexus.sounds.play(Sound::Chime);
            }
        }
        self.nexus.sounds.tick();
        self.smart_resume_tick(ctx, &settings);
        self.pad_nav
            .set_system_config(crate::stream::system_button_config(&settings));
        self.pad_nav.set_prefs(crate::ui::pad_nav::NavPrefs {
            swap_ab: settings.menu_swap_ab,
            repeat: crate::ui::pad_nav::RepeatSpeed::from_id(&settings.nav_repeat),
        });
        crate::ui::nexus::style::set_presentation(settings.high_contrast, settings.menu_swap_ab);
        self.apply_zoom(ctx, &settings);
        let local = self.nexus.maintenance.read();
        if local.steam_request > self.nexus.last_steam_request {
            self.nexus.last_steam_request = local.steam_request;
            if let Some((id, _)) = &local.last_steam {
                self.user_data
                    .handle()
                    .write()
                    .record_launch(&format!("steam:{id}"), crate::user_data::now_secs());
            }
        }
        self.stutter_tick(ctx, &settings);

        // Focus-move sound.
        let focus = ctx.memory(|m| m.focused());
        if focus != self.nexus.last_focus {
            if focus.is_some() && self.nexus.last_focus.is_some() {
                self.nexus.sounds.play(Sound::Move);
            }
            self.nexus.last_focus = focus;
        }

        // Stream start/stop edges: power profile and the guide.
        let streaming = self.controllers.stream.with(|s| s.active);
        self.nexus.maintenance.set_streaming(streaming);
        let hud = self.controllers.stream.with(|s| s.hud_enabled);
        crate::repaint_gate::set_streaming_without_overlay(
            streaming
                && !self.nexus.minimised
                && !self.nexus.guide_open
                && !self.settings_open
                && !hud,
        );
        let discovery = self.nexus.maintenance.snapshot.read().bluetooth_discovery;
        if discovery.is_some_and(|phase| phase != crate::maintenance::Discovery::Stopping)
            && (self.route() != crate::app::Route::Library
                || self.nexus.dashboard.tab() != crate::ui::nexus::Tab::Settings
                || self.nexus.dashboard.settings_section
                    != Some(crate::ui::nexus::screens::SettingsSection::Bluetooth)
                || self.nexus.dashboard.overlay_open()
                || self.settings_open
                || self.nexus.guide_open)
        {
            let _ = self
                .nexus
                .maintenance
                .send(crate::maintenance::Command::CancelBluetoothDiscovery);
        }

        if !self.nexus.refresh_cleared {
            self.nexus.refresh_cleared = true;
            if settings.stream_refresh_60 && !streaming {
                crate::gamescope_refresh::request(0);
            }
        }
        if streaming != self.nexus.was_streaming {
            self.nexus.was_streaming = streaming;
            if settings.stream_refresh_60 {
                crate::gamescope_refresh::request(if streaming {
                    crate::gamescope_refresh::STREAM_HZ
                } else {
                    0
                });
            }
            if !streaming && !self.nexus.adaptive_power.status.is_empty() {
                self.nexus.last_power_status = format!(
                    "Last session: {} Stream ended; the platform was asked to restore the original owned power limit.",
                    self.nexus.adaptive_power.status
                );
            }
            self.nexus.adaptive_power.reset();
            self.nexus.power_health = Default::default();
            self.nexus.power_tick_at = None;
            self.nexus.power_overlay = false;
            if let Some(platform) = &self.nexus.platform {
                if streaming
                    && settings.power_mode == crate::power_policy::Mode::Manual
                    && !settings.stream_power_profile.is_empty()
                {
                    platform.send(PlatformCommand::SetProfile(
                        settings.stream_power_profile.clone(),
                    ));
                } else if !streaming {
                    platform.send(PlatformCommand::RestoreProfile);
                }
                if streaming && settings.power_mode != crate::power_policy::Mode::Manual {
                    if let Some(watts) = platform
                        .with(|p| p.tdp)
                        .and_then(|l| settings.power_mode.fixed_watts(l))
                    {
                        platform.send(PlatformCommand::SetTdp(watts));
                    }
                } else if streaming && settings.stream_tdp_watts > 0 {
                    platform.send(PlatformCommand::SetTdp(settings.stream_tdp_watts));
                } else if !streaming {
                    platform.send(PlatformCommand::RestoreTdp);
                }
                if streaming && settings.wifi_tuning {
                    platform.send(PlatformCommand::WifiStreaming);
                } else if !streaming {
                    platform.send(PlatformCommand::RestoreWifi);
                    platform.send(PlatformCommand::RestoreThreadPriority);
                }
                if streaming
                    && settings.match_stream_refresh
                    && !self.controllers.stream.with(|s| s.is_pc)
                    && platform.with(|p| p.refresh.available)
                {
                    platform.send(PlatformCommand::PreviewRefresh {
                        hz: settings.preferred_frame_rate.clamp(20, 120) as u32,
                        match_stream: true,
                    });
                } else if !streaming {
                    platform.send(PlatformCommand::RestoreRefresh);
                }
                platform.send(PlatformCommand::ResetBatteryObservation);
            }
            if !streaming {
                self.nexus.guide_open = false;
                self.nexus.minimised = false;
            }
        }

        if let Some(platform) = &self.nexus.platform {
            platform.set_streaming(
                streaming,
                settings.power_mode == crate::power_policy::Mode::Adaptive,
            );
        }
        // Present once per video frame while the picture plays with nothing over it.
        let playing = self
            .controllers
            .stream
            .with(|s| s.connected() && s.video_frame_serial > 0);
        let overlay = self.nexus.guide_open || self.settings_open;
        crate::presentation::monitor()
            .pace_to_video(streaming && playing && !overlay && !self.nexus.minimised);
        crate::presentation::monitor()
            .cap_overlay(streaming && playing && overlay && !self.nexus.minimised);
        // Connected: the stream's threads all exist now (audio starts with the stream).
        self.power_tick(&settings);
        let connected = self.controllers.stream.with(|s| s.connected());
        if connected
            && !self.nexus.was_connected
            && let Some(platform) = &self.nexus.platform
        {
            platform.send(PlatformCommand::BoostStreamThreads);
        }
        self.nexus.was_connected = connected;
        let battery = self
            .nexus
            .platform
            .as_ref()
            .and_then(|p| p.with(|s| s.battery.clone()));
        self.nexus.notifications.observe(
            streaming,
            connected,
            battery.as_ref(),
            ctx.input(|i| i.time),
            settings.notification_dnd,
        );
        self.watch_friends(ctx, &settings, streaming);
        let (completion, saved) = self.nexus.captures.completion();
        if completion != self.nexus.capture_completion {
            self.nexus.capture_completion = completion;
            self.nexus.notifications.push(
                crate::notifications::Category::Capture,
                if saved {
                    "Screenshot saved — Guide › Capture gallery"
                } else {
                    "Screenshot failed — check Captures in Settings"
                },
                ctx.input(|i| i.time),
                settings.notification_dnd,
                false,
            );
        }
        self.nexus
            .notifications
            .paint(ctx, ctx.input(|i| i.time), settings.notification_dnd);

        let preview = self
            .nexus
            .platform
            .as_ref()
            .is_some_and(|p| p.with(|s| s.refresh.preview));
        if preview && !self.nexus.was_display_preview && streaming {
            self.nexus.guide.focus_quick_settings();
            self.set_guide(ctx, true);
        }
        self.nexus.was_display_preview = preview;

        self.handle_sleep(ctx, &settings, streaming);
        self.retry_failed_loads(ctx);
        self.update_housekeeping(ctx, &settings, streaming);

        self.poll_pending_console(ctx);

        self.check_controller_visibility();

        if self.nexus.exit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn clear_pending_connection(&mut self) {
        self.nexus.dashboard.pending_connect = None;
        self.nexus.pending_since = None;
    }

    fn poll_pending_console(&mut self, ctx: &egui::Context) {
        let Some(id) = self.nexus.dashboard.pending_connect.clone() else {
            self.nexus.pending_since = None;
            return;
        };
        // A different stream or sign-out takes precedence over an old wake request.
        if self.controllers.stream.with(|s| s.active)
            || self
                .controllers
                .session
                .with(|s| s.state != crate::state::AuthState::Authenticated)
        {
            self.clear_pending_connection();
            return;
        }
        let since = *self.nexus.pending_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= std::time::Duration::from_secs(45) {
            self.clear_pending_connection();
            self.nexus.dashboard.show_toast(
                "Stopped waiting for the Xbox. It may still wake; refresh My Xbox and connect when it is ready.",
                ctx.input(|i| i.time));
            return;
        }
        let console = self
            .nexus
            .consoles
            .with(|s| s.consoles.iter().find(|c| c.server_id == id).cloned());
        match console {
            Some(c) if !c.remote_play => {
                self.clear_pending_connection();
                self.nexus.dashboard.show_toast("Remote features are off on this Xbox. Enable them on the console, then try again.", ctx.input(|i| i.time));
            }
            Some(c) if c.is_on() => self.connect_console(&c.server_id, &c.name),
            _ => ctx.request_repaint_after(std::time::Duration::from_secs(1)),
        }
    }

    /// Start-up update check, the "update available" toast, and the boot-session job.
    fn update_housekeeping(
        &mut self,
        ctx: &egui::Context,
        settings: &AppSettings,
        streaming: bool,
    ) {
        let now = ctx.input(|i| i.time);
        if let Some(updater) = &self.nexus.updater {
            if settings.update_check
                && !self.nexus.update_checked
                && self.nexus.started.elapsed().as_secs() >= 8
            {
                self.nexus.update_checked = true;
                updater.check();
            } else if !self.nexus.update_checked && settings.update_check {
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
            if !self.nexus.install_announced
                && self.nexus.started.elapsed().as_secs() >= 3
                && self.nexus.installer.status().offer
            {
                self.nexus.install_announced = true;
                self.nexus.notifications.push(
                    crate::notifications::Category::Update,
                    "NexusOS isn't installed yet — install it in Settings › Updates",
                    now,
                    settings.notification_dnd,
                    streaming,
                );
            }
            if matches!(
                updater.status(),
                crate::updater::UpdateStatus::Available { .. }
            ) && !self.nexus.update_announced
            {
                self.nexus.update_announced = true;
                self.nexus.notifications.push(
                    crate::notifications::Category::Update,
                    "NexusOS update available — Settings › Updates",
                    now,
                    settings.notification_dnd,
                    streaming,
                );
            }
        }
        // Boot session: re-read the state every few seconds while visible, and report a
        // finished enable/disable.
        if self
            .nexus
            .boot_read
            .is_none_or(|t| t.elapsed().as_secs() >= 5)
        {
            self.nexus.boot = crate::boot_session::status();
            self.nexus.boot_read = Some(Instant::now());
        }
        let finished = self
            .nexus
            .boot_job
            .as_ref()
            .and_then(|job| job.lock().take());
        if let Some(result) = finished {
            self.nexus.boot_job = None;
            self.nexus.boot = crate::boot_session::status();
            self.nexus.boot_read = Some(Instant::now());
            let text = match result {
                Ok(msg) if msg.is_empty() => "Done.".to_owned(),
                Ok(msg) => msg,
                Err(e) => format!("Couldn't change the Gaming Mode session: {e}"),
            };
            self.nexus.dashboard.show_toast(text, now);
        } else if self.nexus.boot_job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        let saved = self
            .nexus
            .export_job
            .as_ref()
            .and_then(|job| job.lock().take());
        if let Some(result) = saved {
            self.nexus.export_job = None;
            let text = result.unwrap_or_else(|e| format!("Couldn't save the logs: {e}"));
            self.nexus.dashboard.show_toast(text, now);
        } else if self.nexus.export_job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn set_boot_session(&mut self, enable: bool) {
        if self.nexus.boot_job.is_some() {
            return;
        }
        let slot = Arc::new(parking_lot::Mutex::new(None));
        self.nexus.boot_job = Some(Arc::clone(&slot));
        let _ = std::thread::Builder::new()
            .name("nexus-boot-session".into())
            .spawn(move || {
                *slot.lock() = Some(crate::boot_session::set_enabled(enable));
            });
    }

    /// The guide's Friends page: online friends and the streamed cloud game's
    /// achievements. Data is requested only while that page is open (rate-limited).
    fn prepare_guide_social(
        &mut self,
        ctx: &egui::Context,
        stream: &crate::state::StreamSnapshot,
        settings: &AppSettings,
    ) {
        use crate::social::SocialCommand;
        let enabled = settings.social_enabled && !self.guest;
        let xbox_title = (stream.active && !stream.is_home && !stream.is_pc)
            .then(|| {
                self.controllers.library.with(|l| {
                    l.item_by_id(&stream.title_id)
                        .map(|c| (c.xbox_title_id.clone(), c.name.clone()))
                        .filter(|(id, _)| !id.is_empty())
                })
            })
            .flatten();
        if enabled && self.nexus.guide.on_friends_page() {
            let now = ctx.input(|i| i.time);
            let xuid = self
                .nexus
                .consoles
                .with(|c| c.profile.as_ref().map(|p| p.xuid.clone()))
                .unwrap_or_default();
            if self.nexus.dashboard.ask_social("guide-friends", now, 30.0) {
                self.nexus
                    .social
                    .send(SocialCommand::Friends { force: false });
                if !xuid.is_empty() {
                    self.nexus.social.send(SocialCommand::Titles {
                        xuid: xuid.clone(),
                        force: false,
                    });
                    if let Some((id, _)) = &xbox_title {
                        self.nexus.social.send(SocialCommand::Achievements {
                            xuid,
                            title_id: id.clone(),
                        });
                    }
                }
            }
        }
        let guide_social = self.nexus.social.with(|s| {
            let game = xbox_title
                .as_ref()
                .and_then(|(id, name)| s.progress_for(id).map(|p| (name.clone(), p.clone())));
            crate::ui::nexus::guide::GuideSocial {
                enabled,
                online: s
                    .online_friends()
                    .take(12)
                    .map(|f| (f.gamertag.clone(), f.presence_text.clone()))
                    .collect(),
                achievements: xbox_title
                    .as_ref()
                    .and_then(|(id, _)| s.achievements.get(id))
                    .map(|l| l.items.iter().take(40).cloned().collect())
                    .unwrap_or_default(),
                game,
            }
        });
        self.nexus.guide.social = guide_social;
    }

    /// Opt-in "friend came online" notifications (Settings › Notifications › Friends
    /// online). Only while that category and Social are on: the friend list is refreshed
    /// every three minutes on the dashboard — never while streaming — and friends who
    /// were offline at the previous update and are online now are announced. During a
    /// stream nothing is polled; changes noticed afterwards enter history quietly.
    fn watch_friends(&mut self, ctx: &egui::Context, settings: &AppSettings, streaming: bool) {
        use crate::notifications::Category;
        const EVERY: f64 = 180.0;
        let authenticated = !self.guest
            && self
                .controllers
                .session
                .with(|s| s.state == crate::state::AuthState::Authenticated);
        let enabled = authenticated
            && settings.social_enabled
            && settings.notification_categories & Category::Social.bit() != 0;
        if !enabled {
            self.nexus.friends_online_seen = None;
            self.nexus.friends_polled_at = None;
            return;
        }
        let now = ctx.input(|i| i.time);
        let current = self.nexus.social.with(|s| {
            s.friends_loaded.then(|| {
                s.friends
                    .iter()
                    .filter(|f| f.online)
                    .map(|f| (f.xuid.clone(), f.gamertag.clone(), f.presence_text.clone()))
                    .collect::<Vec<_>>()
            })
        });
        if let Some(current) = current {
            let ids: std::collections::HashSet<String> =
                current.iter().map(|(x, _, _)| x.clone()).collect();
            for text in came_online(self.nexus.friends_online_seen.as_ref(), &current) {
                self.nexus.notifications.push(
                    Category::Social,
                    text,
                    now,
                    settings.notification_dnd,
                    streaming,
                );
            }
            self.nexus.friends_online_seen = Some(ids);
        }
        if !streaming
            && self
                .nexus
                .friends_polled_at
                .is_none_or(|t| now - t >= EVERY || now < t)
        {
            self.nexus.friends_polled_at = Some(now);
            self.nexus
                .social
                .send(crate::social::SocialCommand::Friends { force: false });
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(EVERY));
    }

    /// Sleep and wake: end the stream cleanly before the system sleeps (the console or
    /// cloud server would otherwise wait for a peer that vanished), then start it again
    /// once the network is back after waking.
    fn handle_sleep(&mut self, ctx: &egui::Context, settings: &AppSettings, streaming: bool) {
        while let Some(event) = self.nexus.sleep.as_ref().and_then(|w| w.poll()) {
            match event {
                nexus_platform::sleep::SleepEvent::Suspending => {
                    let _ = self
                        .nexus
                        .maintenance
                        .send(crate::maintenance::Command::CancelBluetoothDiscovery);
                    self.nexus.adaptive_power.reset();
                    self.nexus.power_health = Default::default();
                    self.nexus.power_tick_at = None;
                    if self.controllers.settings.read().power_mode
                        != crate::power_policy::Mode::Manual
                        && let Some(platform) = &self.nexus.platform
                    {
                        platform.send(PlatformCommand::RestoreTdp);
                    }
                    if let Some(platform) = &self.nexus.platform {
                        platform.send(PlatformCommand::ResetBatteryObservation);
                    }
                    self.nexus.observations.discard_pending();
                    self.nexus.intelligence.invalidate_observation();
                    self.nexus.observation_review = None;
                    if let Some(pending) = self.nexus.profile_launch.take() {
                        self.nexus
                            .dashboard
                            .restore_external_focus(ctx, pending.return_focus);
                    }
                    self.nexus.resume_review = None;
                    self.nexus.resume = None;
                    if streaming {
                        let last = self.controllers.stream.with(|s| s.last_start.clone());
                        self.nexus.wake_owner = self.nexus.resume_owner.clone();
                        tracing::info!(target: LOG, "ending the stream before sleep");
                        self.controllers.stream.send(StreamCommand::ReleaseAll);
                        self.controllers.stream.send(StreamCommand::StopStreaming);
                        if settings.sleep_reconnect {
                            self.nexus.resume = last.map(|c| (c, None));
                        }
                    }
                }
                nexus_platform::sleep::SleepEvent::Resumed => {
                    self.nexus.adaptive_power.reset();
                    self.nexus.power_health = Default::default();
                    self.nexus.power_tick_at = None;
                    if let Some(platform) = &self.nexus.platform {
                        platform.send(PlatformCommand::ResetBatteryObservation);
                    }
                    if let Some((_, woke)) = &mut self.nexus.resume {
                        *woke = Some(Instant::now());
                    }
                }
            }
        }
        if !settings.sleep_reconnect || crate::local_game::status().active() {
            self.nexus.resume = None;
            self.nexus.wake_owner = None;
        }
        let Some((command, Some(woke))) = &self.nexus.resume else {
            return;
        };
        let pc = matches!(command, StreamCommand::StartPcStream { .. });
        let account = self.nexus.resume_owner.as_deref();
        if (!pc
            && (self.nexus.wake_owner.is_none()
                || (account.is_some() && account != self.nexus.wake_owner.as_deref())))
            || (pc && !settings.pc_streaming_enabled)
        {
            self.nexus.resume = None;
            self.nexus.wake_owner = None;
            return;
        }
        let authenticated = pc
            || (!self.guest
                && self
                    .controllers
                    .session
                    .with(|s| s.state == crate::state::AuthState::Authenticated)
                && account == self.nexus.wake_owner.as_deref());
        let online = self
            .nexus
            .platform
            .as_ref()
            .is_some_and(|p| p.with(|s| s.network.as_ref().is_some_and(|n| n.connected)));
        let waited = woke.elapsed();
        // Give Wi-Fi a moment even when sysfs already says "up"; give up after 60 s.
        if crate::smart_resume::wake_action(
            waited,
            online,
            authenticated,
            self.controllers.stream.with(|s| s.active),
        ) == crate::smart_resume::WakeAction::Expired
        {
            self.nexus.resume = None;
            let now = ctx.input(|i| i.time);
            self.nexus.dashboard.show_toast(
                "Wake reconnection stopped. Check network/sign-in, then choose Continue Playing or connect again.",
                now,
            );
            return;
        }
        if crate::smart_resume::wake_action(
            waited,
            online,
            authenticated,
            self.controllers.stream.with(|s| s.active),
        ) != crate::smart_resume::WakeAction::Connect
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
            return;
        }
        let command = command.clone();
        self.nexus.resume = None;
        if self.controllers.stream.with(|s| s.active) {
            return;
        }
        tracing::info!(target: LOG, "reconnecting the stream after sleep");
        let now = ctx.input(|i| i.time);
        self.nexus
            .dashboard
            .show_toast("Reconnecting after sleep…", now);
        self.controllers.stream.send(command);
    }

    /// The library or console list failed to load (typically: NexusOS started before Wi-Fi
    /// connected, as at boot into the NexusOS session). Retry when the network comes up,
    /// then with a growing pause (5 s … 60 s) while it keeps failing.
    fn retry_failed_loads(&mut self, ctx: &egui::Context) {
        use std::time::Duration;
        let library_failed = self
            .controllers
            .library
            .with(|l| !l.is_loading && !l.last_error.is_empty() && !l.authentication_required);
        let consoles_failed = self
            .nexus
            .consoles
            .with(|c| !c.loading && c.error.starts_with("Couldn't load"));
        let online = self
            .nexus
            .platform
            .as_ref()
            .is_none_or(|p| p.with(|s| s.network.as_ref().is_none_or(|n| n.connected)));
        let back_online = online && !self.nexus.was_online;
        self.nexus.was_online = online;
        if !(library_failed || consoles_failed) {
            // Controllers clear the error while loading. Keep the deadline during
            // that in-flight request, otherwise every failed response resets backoff.
            let loading = self.controllers.library.with(|l| l.is_loading)
                || self.nexus.consoles.with(|c| c.loading);
            if !loading {
                self.nexus.load_retry = None;
            }
            return;
        }
        // Not while streaming: the stream needs the bandwidth more.
        if self.controllers.stream.with(|s| s.active) {
            return;
        }
        ctx.request_repaint_after(Duration::from_secs(1));
        if !online {
            return;
        }
        let now = Instant::now();
        let (due, delay) = match self.nexus.load_retry {
            None => (true, Duration::from_secs(5)),
            Some((at, delay)) => (back_online || now >= at, delay),
        };
        if !due {
            return;
        }
        tracing::info!(
            target: LOG,
            library = library_failed,
            consoles = consoles_failed,
            "retrying what failed to load"
        );
        if library_failed {
            self.controllers
                .library
                .send(LibraryCommand::Refresh { force: true });
        }
        if consoles_failed {
            self.nexus.consoles.send(ConsoleCommand::Refresh);
        }
        let next = if self.nexus.load_retry.is_none() {
            delay
        } else {
            (delay * 2).min(Duration::from_secs(60))
        };
        self.nexus.load_retry = Some((now + next, next));
    }

    /// If no controller (or only Steam's virtual gamepad) is visible 2 s after start and
    /// InputPlumber is presenting a
    /// gamepad only Steam can read (Steam Deck type), ask it to present an Xbox Elite
    /// controller while NexusOS runs. Done once; restored on exit. Disable with
    /// `NEXUSOS_NO_INPUTPLUMBER_SWITCH=1`.
    fn check_controller_visibility(&mut self) {
        if std::env::var_os("NEXUSOS_NO_INPUTPLUMBER_SWITCH").is_some() {
            return;
        }
        // NexusOS Gaming Mode session (no Steam): only an InputPlumber Xbox target works,
        // and whether "a controller is visible" says nothing (InputPlumber also exposes
        // silent pads, and a NexusOS closing on the desktop may still be restoring
        // InputPlumber's Steam-only target). Ask for a readable pad 2, 6 and 15 s after
        // start; each request changes nothing when one is already presented.
        if std::env::var_os("NEXUSOS_SESSION").is_some() {
            if self.nexus.ip_session_checks > 0 || self.nexus.started.elapsed().as_secs() < 2 {
                return;
            }
            self.nexus.ip_session_checks = 1;
            self.ensure_xbox_target();
            // From now on, re-check whenever InputPlumber changes its devices (a closing
            // desktop NexusOS restoring them, a controller re-created after sleep).
            let slot = Arc::clone(&self.nexus.ip_guard);
            // Something else switching it back each time must not turn into a tug of war.
            let mut switches: std::collections::VecDeque<Instant> = Default::default();
            nexus_platform::inputplumber::watch(Box::new(move || {
                let now = Instant::now();
                switches.retain(|t| now.duration_since(*t).as_secs() < 60);
                if switches.len() >= 5 {
                    return;
                }
                match nexus_platform::inputplumber::XboxTargetGuard::ensure() {
                    Ok(guard) if guard.changed_anything() => {
                        switches.push_back(now);
                        if switches.len() == 5 {
                            tracing::warn!(target: LOG, "InputPlumber keeps changing back; pausing the controller check for a minute");
                        }
                        slot.lock().push(guard);
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!(target: LOG, "InputPlumber check failed: {e}"),
                }
            }));
            return;
        }
        if self.nexus.ip_tried {
            return;
        }
        let Some(poller) = &self.pad_poller else {
            return;
        };
        let inputplumber = self.nexus.platform.as_ref().is_some_and(|p| {
            p.with(|s| s.system.input_manager == nexus_platform::detect::InputManager::InputPlumber)
        });
        let sample = poller.sample();
        // Steam's virtual gamepad doesn't count: it carries the controller with Steam
        // Input's remapping (e.g. its desktop layout), so the controls come out wrong.
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        let steam_virtual = sample.connected
            && nexus_input::native::gilrs_backend::controller_rank(&sample.name)
                >= nexus_input::native::gilrs_backend::STEAM_VIRTUAL_RANK;
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        let steam_virtual = false;
        if sample.connected && !steam_virtual {
            self.nexus.ip_tried = true;
            return;
        }
        let since = *self.nexus.no_pad_since.get_or_insert_with(Instant::now);
        if !inputplumber || since.elapsed() < std::time::Duration::from_secs(2) {
            return;
        }
        self.nexus.ip_tried = true;
        self.ensure_xbox_target();
    }

    /// Asks InputPlumber (off the UI thread) to present a readable Xbox controller; the
    /// guard that restores the original targets on exit is kept.
    fn ensure_xbox_target(&self) {
        let slot = Arc::clone(&self.nexus.ip_guard);
        let _ = std::thread::Builder::new()
            .name("inputplumber".into())
            .spawn(move || match nexus_platform::inputplumber::XboxTargetGuard::ensure() {
                Ok(guard) => {
                    if guard.changed_anything() {
                        slot.lock().push(guard);
                    } else {
                        tracing::info!(target: LOG, "InputPlumber already presents a readable gamepad");
                    }
                }
                Err(e) => tracing::warn!(target: LOG, "cannot switch InputPlumber to an Xbox controller: {e}"),
            });
    }

    /// Handheld screens are small and dense: lay the UI out for 720p logical pixels when
    /// fullscreen (1.5× on the ROG Ally's 1080p panel).
    /// UI scale for the window's real size. In Gaming Mode gamescope may give the app a
    /// smaller internal resolution (e.g. 1280×800) than the panel and scale it up, so the
    /// zoom follows the window, not the monitor, and is recomputed when the window changes.
    fn apply_zoom(&mut self, ctx: &egui::Context, settings: &AppSettings) {
        let fullscreen =
            settings.fullscreen || std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_some();
        let preference = (settings.ui_scale_percent.clamp(100, 120), fullscreen);
        let ppp = ctx.pixels_per_point();
        let screen = ctx.input(|i| i.viewport_rect());
        let physical = screen.size() * ppp;
        if physical.x < 1.0 || physical.y < 1.0 {
            return;
        }
        if self.nexus.zoom_preference == preference
            && self
                .nexus
                .zoom_for
                .is_some_and(|last| (last - physical).length() < 2.0)
        {
            return;
        }
        self.nexus.zoom_for = Some(physical);
        self.nexus.zoom_preference = preference;
        let native = ctx.input(|i| i.viewport().native_pixels_per_point.unwrap_or(1.0));
        if let Ok(v) = std::env::var("NEXUSOS_ZOOM")
            && let Ok(z) = v.parse::<f32>()
        {
            ctx.set_zoom_factor(z.clamp(0.2, 3.0));
            return;
        }
        let base = if fullscreen {
            ui_zoom(physical.x, physical.y, native)
        } else {
            1.0
        };
        let zoom = accessible_zoom(base, physical.x, physical.y, native, preference.0);
        tracing::info!(
            target: LOG,
            "UI zoom {zoom:.2} for a {:.0}x{:.0} px window",
            physical.x,
            physical.y
        );
        ctx.set_zoom_factor(zoom);
    }

    pub(super) fn connect_console(&mut self, server_id: &str, name: &str) {
        self.clear_pending_connection();
        tracing::info!(target: LOG, "Remote Play requested");
        self.user_data
            .handle()
            .write()
            .record_console(server_id, name, user_data::now_secs());
        self.nexus.sounds.play(Sound::Select);
        self.controllers
            .stream
            .send(StreamCommand::StartHomeStream {
                server_id: server_id.to_owned(),
                console_name: name.to_owned(),
            });
    }

    /// The dashboard (route `Library`) for one frame.
    pub(super) fn show_dashboard(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.nexus.resume_review.is_some() {
            self.resume_review_window(&ctx);
        }
        if self.nexus.observation_review.is_some() {
            self.observation_history_window(&ctx);
        }
        if self.nexus.profile_launch.is_some() {
            self.profile_launch_window(&ctx, self.profile_power());
        }
        if self.nexus.guide_open {
            ctx.memory_mut(|m| {
                m.set_modal_layer(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::unique("nexus-guide"),
                ))
            });
        }
        if !self.nexus.guide_open
            && !self.settings_open
            && ctx.memory(|m| m.allows_interaction(ui.layer_id()))
            && !self.nexus.dashboard.overlay_open()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if self.nexus.maintenance.read().bluetooth_discovery.is_some()
                && self.nexus.dashboard.settings_section
                    == Some(crate::ui::nexus::screens::SettingsSection::Bluetooth)
            {
                let _ = self
                    .nexus
                    .maintenance
                    .send(crate::maintenance::Command::CancelBluetoothDiscovery);
            }
            self.nexus.dashboard.on_nav(&ctx, DashNav::Back);
            self.nexus.sounds.play(Sound::Back);
        }
        let consoles = self.nexus.consoles.read();
        let stream = self.controllers.stream.read();
        let settings = self.controllers.settings.read().clone();
        let platform = self.nexus.platform.as_ref().map(|p| p.snapshot());
        let maintenance = self.nexus.maintenance.read();
        let rgb_label = self
            .nexus
            .rgb
            .as_ref()
            .map_or("Unavailable", |r| r.backend().label());
        let update = self
            .nexus
            .updater
            .as_ref()
            .map(|u| u.status())
            .unwrap_or_default();
        // Borrow the library and user data in place: the library snapshot holds every card
        // (several times over, per shelf), so cloning it each frame made scrolling stutter.
        let library_handle = self.controllers.library.clone();
        let user_handle = self.user_data.handle();
        let wifi = self.nexus.wifi.read();
        let social = self.nexus.social.read();
        let stream_check = self.nexus.stutter_log.check_text().unwrap_or_default();
        let reporting_status = self.nexus.reporter.as_ref().map_or_else(
            || "Reporting is unavailable in this build.".to_owned(),
            |r| r.status(),
        );
        let pc = self
            .nexus
            .pc
            .as_ref()
            .map(|pc| pc.snapshot())
            .unwrap_or_default();
        let captures = self.nexus.captures.snapshot();
        let resume = self
            .nexus
            .smart
            .as_ref()
            .map(|s| s.snapshot())
            .unwrap_or_else(|| crate::smart_resume::Snapshot {
                message: if settings.smart_resume && self.nexus.smart_start_attempted {
                    "Session memory is unavailable. Toggle Remember off/on or restart to retry."
                } else {
                    ""
                },
                ..Default::default()
            });
        let install = self.nexus.installer.status();
        let actions = library_handle.with(|library| {
            let user = user_handle.read();
            let cx = DashCtx {
                library,
                gaming_active: stream.active || crate::local_game::status().active(),
                authenticated: !self.guest
                    && self
                        .controllers
                        .session
                        .with(|s| s.state == crate::state::AuthState::Authenticated),
                user: &user,
                consoles: &consoles,
                platform: platform.as_ref(),
                maintenance: &maintenance,
                pc: &pc,
                captures: &captures,
                resume: &resume,
                resume_owner: self.nexus.resume_owner.as_deref(),
                wake_pending: self.nexus.resume.is_some(),
                notifications: &self.nexus.notifications,
                settings: &settings,
                stream: &stream,
                artwork: self.artwork.as_ref(),
                rgb_backend: rgb_label,
                app_version: &self.controllers.app_version,
                log_path: self.nexus.log_path.as_deref(),
                stream_minimised: self.nexus.minimised,
                update: &update,
                boot_session: &self.nexus.boot,
                boot_session_busy: self.nexus.boot_job.is_some(),
                wifi: &wifi,
                social: &social,
                unclean_exit: self.nexus.unclean_exit,
                reporting_status: &reporting_status,
                install: crate::updater::install_kind(),
                stream_check: &stream_check,
                intelligence: &self.nexus.intelligence,
                power_status: if stream.active {
                    &self.nexus.adaptive_power.status
                } else {
                    &self.nexus.last_power_status
                },
                observations: &self.nexus.observations,
                self_install: &install,
            };
            self.nexus.dashboard.show(ui, &cx)
        });
        // My Xbox needs data: load it the first time the tab is shown.
        if !self.guest
            && self
                .controllers
                .session
                .with(|s| s.state == crate::state::AuthState::Authenticated)
            && self.nexus.dashboard.tab() == Tab::MyXbox
            && !consoles.loaded_once
            && !consoles.loading
        {
            self.nexus.consoles.send(ConsoleCommand::Refresh);
        }
        for action in actions {
            self.dash_action(&ctx, action);
        }
        if self.nexus.guide_open {
            self.show_guide(ui);
        }
    }

    pub(super) fn open_observation_review(
        &mut self,
        ctx: &egui::Context,
        index: Option<usize>,
        clear: bool,
    ) {
        use crate::observation_history::{Review, ReviewKind};
        if self.profile_busy() {
            self.nexus.dashboard.show_toast(
                "Finish the current connection or recovery before reviewing history.",
                ctx.input(|i| i.time),
            );
            return;
        }
        if self.nexus.profile_launch.is_some()
            || self.nexus.observation_review.is_some()
            || self.nexus.resume_review.is_some()
        {
            return;
        }
        let (kind, entry) = if clear {
            (ReviewKind::Clear, None)
        } else if let Some(index) = index {
            let Some(entry) = self.nexus.observations.entry(index) else {
                return;
            };
            (ReviewKind::Saved(index, entry), Some(entry))
        } else {
            let Some(entry) = self.nexus.observations.latest else {
                return;
            };
            (ReviewKind::Latest(entry), Some(entry))
        };
        self.nexus.observation_review = Some(Review {
            kind,
            return_focus: ctx.memory(|m| m.focused()),
            focus_back: true,
            requests: false,
            error: None,
            metrics: entry.map(|e| e.summary()).unwrap_or_default(),
            setup: entry.map(|e| e.requests.summary()).unwrap_or_default(),
            comparison: None,
        });
    }
    pub(super) fn observation_history_window(&mut self, ctx: &egui::Context) {
        use crate::observation_history::{ComparisonPage, ReviewKind};
        let busy = self.profile_busy();
        let book = &self.nexus.observations;
        let Some(review) = &mut self.nexus.observation_review else {
            return;
        };
        let mut apply = false;
        let mut pin = None;
        let mut compare = None;
        let comparing = review.comparison.is_some();
        let response = egui::Modal::new(egui::Id::unique("observation-history-review")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width()-80.0).clamp(240.0,820.0));
            ui.heading(if comparing { "Compare saved observations" } else if matches!(review.kind,ReviewKind::Clear) { "Delete all saved observations?" } else { "Review local observation" });
            let back=profile_button(ui,if comparing { "Back to saved observation" } else { "Back to observation history" });
            if review.focus_back { crate::ui::focus_nav::focus_target(ctx,back.id); review.focus_back=false; }
            let back_clicked=back.clicked();
            if let Some(comparison)=&mut review.comparison {
                if busy { ui.label("Finish the current connection or recovery before comparing."); }
                else if !comparison.is_current(book) { ui.label("History or baseline changed. Select the records again."); }
                else {
                    for label in &comparison.labels { ui.label(label); }
                    ui.label(&comparison.context);
                    ui.label(if comparison.confirmed() { "Matching test conditions were confirmed by you." } else if comparison.page == ComparisonPage::Differences { "Match the device, game scene, network, brightness, refresh and audio settings. NexusOS cannot verify these conditions." } else { "Conditions are not confirmed; numerical differences remain hidden." });
                    ui.label("This read-only comparison does not rank setups or change tuning.");
                    if let Some(reason)=comparison.reason() { ui.label(reason); }
                    else if !comparison.confirmed() {
                        if profile_button(ui,"Confirm matching test conditions").clicked() && !back_clicked
                            && let Err(error)=comparison.confirm(book) { review.error=Some(error); }
                    } else if profile_button(ui,"Withdraw conditions confirmation").clicked() { comparison.withdraw(); }
                    let next=match comparison.page { ComparisonPage::Differences=>"Show baseline setup",ComparisonPage::Baseline=>"Show comparison setup",ComparisonPage::Candidate=>"Show observed differences" };
                    if profile_button(ui,next).clicked() { comparison.cycle(); }
                    ui.strong(match comparison.page { ComparisonPage::Differences=>"Baseline → comparison · observed differences",ComparisonPage::Baseline=>"Baseline requested setup",ComparisonPage::Candidate=>"Comparison requested setup" });
                    if let Some(lines)=comparison.lines(book) { for line in lines { ui.label(line); } }
                    else if comparison.reason().is_none() && comparison.page == ComparisonPage::Differences { ui.label("Confirm matching test conditions to view numerical differences."); }
                    if comparison.page == ComparisonPage::Differences { ui.label("Display timing, input latency and power measurements are unavailable."); }
                }
            } else {
                let label=match review.kind { ReviewKind::Latest(_)=>"Save reviewed observation locally",ReviewKind::Saved(_,_)=>"Delete reviewed observation",ReviewKind::Clear=>"Delete all saved observations" };
                if !busy { apply=profile_button(ui,label).clicked() && !back_clicked; }
                else { ui.label("Finish the current connection or recovery before changing history."); }
                if let ReviewKind::Saved(index,entry)=review.kind
                    && !busy && book.entry(index)==Some(entry) {
                    if profile_button(ui,"Use this record as comparison baseline").clicked() && !back_clicked { pin=Some((index,entry)); }
                    if let Some(baseline)=book.baseline() {
                        if baseline.0 != index && profile_button(ui,"Compare with selected baseline").clicked() && !back_clicked { compare=Some((index,entry)); }
                        else if baseline.0 == index { ui.label("This is the selected baseline. Open another saved record to compare."); }
                    }
                }
                match review.kind {
                    ReviewKind::Clear=>{ ui.label("This only clears the local observation file. Current tuning, saved profiles, authentication and diagnostic reports stay unchanged."); }
                    ReviewKind::Latest(entry)|ReviewKind::Saved(_,entry)=>{
                        ui.label(entry.label());
                        ui.label("An observed segment, not a controlled benchmark. Compare the same game and conditions; requests are not negotiated quality. No automatic tuning uses this history.");
                        if profile_button(ui,if review.requests { "Show observed telemetry" } else { "Show setup requests" }).clicked() { review.requests = !review.requests; }
                        ui.strong(if review.requests { "Requested setup" } else { "Observed telemetry" });
                        for line in if review.requests { &review.setup } else { &review.metrics } { ui.label(line); }
                    }
                }
            }
            if let Some(error)=review.error { ui.label(error); }
            back_clicked
        });
        if response.should_close() || response.inner {
            if comparing {
                let review = self.nexus.observation_review.as_mut().unwrap();
                review.comparison = None;
                review.focus_back = true;
                review.error = None;
            } else {
                let review = self.nexus.observation_review.take().unwrap();
                self.nexus
                    .dashboard
                    .restore_external_focus(ctx, review.return_focus);
            }
        } else if let Some((index, entry)) = compare {
            let comparison = self.nexus.observations.comparison(index, entry);
            let review = self.nexus.observation_review.as_mut().unwrap();
            review.comparison = comparison;
            review.focus_back = true;
            review.error = None;
        } else if let Some((index, entry)) = pin {
            match self.nexus.observations.pin(index, entry, busy) {
                Ok(()) => {
                    let review = self.nexus.observation_review.take().unwrap();
                    self.nexus
                        .dashboard
                        .restore_external_focus(ctx, review.return_focus);
                    self.nexus.dashboard.show_toast(
                        "Baseline selected. Open another saved observation to compare.",
                        ctx.input(|i| i.time),
                    );
                }
                Err(error) => self.nexus.observation_review.as_mut().unwrap().error = Some(error),
            }
        } else if apply {
            let kind = self.nexus.observation_review.as_ref().unwrap().kind;
            let result = match kind {
                ReviewKind::Latest(entry) => self.nexus.observations.save(entry, busy),
                ReviewKind::Saved(index, entry) => {
                    self.nexus.observations.delete(index, entry, busy)
                }
                ReviewKind::Clear => self.nexus.observations.clear(busy),
            };
            match result {
                Ok(()) => {
                    self.nexus.observation_review = None;
                    self.nexus.dashboard.restore_external_focus(ctx, None);
                    self.nexus
                        .dashboard
                        .show_toast("Local observation history updated.", ctx.input(|i| i.time));
                }
                Err(error) => self.nexus.observation_review.as_mut().unwrap().error = Some(error),
            }
        }
    }

    fn commit_adviser_change(&mut self, ctx: &egui::Context, restore: bool) {
        let now = ctx.input(|i| i.time);
        let result = (|| -> Result<(), &'static str> {
            if self.nexus.profile_launch.is_some()
                || self.nexus.observation_review.is_some()
                || self.nexus.resume_review.is_some()
            {
                return Err("Finish the current review before changing advice settings.");
            }
            let current = self.controllers.settings.read().clone();
            let mut staged = self.nexus.intelligence.clone();
            let next = if restore {
                staged.restore(&current, self.profile_busy())?
            } else {
                staged.accept(&current, self.profile_busy())?
            };
            // Persist and recheck concurrent edits before publishing either tuning
            // or adviser state. A failed write must not consume advice/undo.
            self.profile_transaction(&current, next, true)?;
            self.nexus.intelligence = staged;
            Ok(())
        })();
        let message = result.err().unwrap_or(if restore {
            "Previous tuning restored. Persistent Previous setup remains available."
        } else {
            "Advice selected for the next connection. Previous setup saved for rollback after restart."
        });
        self.nexus.dashboard.show_toast(message, now);
    }

    fn profile_busy(&self) -> bool {
        self.controllers.stream.with(|s| s.active)
            || self.nexus.dashboard.pending_connect.is_some()
            || self.nexus.resume.is_some()
            || self.nexus.consoles.with(|s| s.waking.is_some())
    }
    fn profile_power(&self) -> Option<bool> {
        self.nexus
            .platform
            .as_ref()
            .and_then(|p| p.with(|s| s.battery.as_ref().and_then(|b| b.ac_online)))
    }
    fn profile_transaction(
        &mut self,
        current: &AppSettings,
        next: AppSettings,
        tuning: bool,
    ) -> Result<bool, &'static str> {
        if next == *current {
            return Ok(false);
        }
        self.settings_store
            .save_if_changed(&next)
            .map_err(|_| "Could not save. Current settings were kept.")?;
        let actual = self.controllers.settings.read().clone();
        let changed = actual != *current;
        let became_busy = tuning && self.profile_busy();
        if changed || became_busy {
            return Err(if self.settings_store.save_if_changed(&actual).is_ok() {
                if changed {
                    "Settings changed while saving. Review again."
                } else {
                    "A connection started while saving. Current tuning was kept."
                }
            } else {
                "Disk recovery failed. Current settings were kept in memory."
            });
        }
        if tuning {
            self.apply_settings(next);
        } else {
            self.nexus.intelligence.profile_metadata_changed(&next);
            *self.controllers.settings.write() = next;
        }
        Ok(true)
    }
    fn commit_profile_review(
        &mut self,
        review: &crate::session_profiles::Review,
        operation: crate::session_profiles::Operation,
    ) -> Result<bool, &'static str> {
        let current = self.controllers.settings.read().clone();
        let next = review.commit(&current, self.profile_busy(), operation)?;
        let restart = operation == crate::session_profiles::Operation::Apply
            && review
                .saved
                .is_some_and(|s| s.restart_required(review.current));
        self.profile_transaction(
            &current,
            next,
            operation == crate::session_profiles::Operation::Apply,
        )?;
        Ok(restart)
    }
    pub(super) fn prepare_profile_launch(
        &mut self,
        ctx: &egui::Context,
        intent: crate::profile_matching::Intent,
        power: Option<bool>,
    ) -> bool {
        if self.profile_busy() || self.nexus.profile_launch.is_some() {
            return false;
        }
        let settings = self.controllers.settings.read().clone();
        let Some((context, review)) =
            crate::profile_matching::suggestion(&settings, intent.source(), power)
        else {
            return false;
        };
        self.nexus.profile_launch = Some(crate::profile_matching::Pending {
            intent,
            context,
            review,
            return_focus: ctx.memory(|m| m.focused()),
            focus_cancel: true,
            show_saved: true,
            error: None,
        });
        true
    }
    fn finish_profile_launch(&mut self, ctx: &egui::Context, apply: bool, power: Option<bool>) {
        if self
            .controllers
            .session
            .with(|s| s.state != crate::state::AuthState::Authenticated)
        {
            self.nexus.profile_launch = None;
            return;
        }
        let Some(pending) = &self.nexus.profile_launch else {
            return;
        };
        if self.profile_busy() {
            self.nexus.profile_launch.as_mut().unwrap().error =
                Some("Another connection or recovery is already pending.");
            return;
        }
        if apply {
            if crate::profile_matching::Context::from_power(pending.intent.source(), power)
                != Some(pending.context)
            {
                self.nexus.profile_launch.as_mut().unwrap().error = Some(
                    "Power state changed or is unavailable. Use current settings or cancel and try again.",
                );
                return;
            }
            if pending
                .review
                .saved
                .is_some_and(|s| s.restart_required(pending.review.current))
            {
                self.nexus.profile_launch.as_mut().unwrap().error = Some(
                    "This setup needs a restart. Apply it manually from Session profiles first.",
                );
                return;
            }
            let review = pending.review.clone();
            if let Err(message) =
                self.commit_profile_review(&review, crate::session_profiles::Operation::Apply)
            {
                self.nexus.profile_launch.as_mut().unwrap().error = Some(message);
                return;
            }
        }
        let pending = self.nexus.profile_launch.take().unwrap();
        self.dash_action_inner(ctx, pending.intent.action(), true);
    }
    pub(super) fn profile_launch_window(&mut self, ctx: &egui::Context, power: Option<bool>) {
        if self.nexus.profile_launch.is_some()
            && (self
                .controllers
                .session
                .with(|s| s.state != crate::state::AuthState::Authenticated)
                || self.controllers.stream.with(|s| s.active))
        {
            self.nexus.profile_launch = None;
        }
        let Some(pending) = &mut self.nexus.profile_launch else {
            return;
        };
        let mut choice = None;
        let response = egui::Modal::new(egui::Id::unique("profile-before-launch")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 80.0).clamp(240.0, 820.0));
            ui.heading("Choose a setup before connecting");
            ui.label(format!("{} → {}", pending.context.label(), pending.review.slot.label()));
            ui.label("This is your remembered source/power preference, not Wi-Fi detection or a measured best setup.");
            let cancel = profile_button(ui, "Cancel connection");
            if pending.focus_cancel { crate::ui::focus_nav::focus_target(ctx, cancel.id); pending.focus_cancel = false; }
            if cancel.clicked() { choice = Some(0); }
            if profile_button(ui, "Use current settings and connect").clicked() && choice != Some(0) { choice = Some(1); }
            let current = self.controllers.settings.read();
            let fresh = pending.review.is_current(&current);
            let restart = pending.review.saved.is_some_and(|s| s.restart_required(pending.review.current));
            let context_current = crate::profile_matching::Context::from_power(pending.intent.source(), power) == Some(pending.context);
            if !context_current { ui.label("Power state changed or is unavailable. Use current settings or cancel and try again."); }
            if fresh && context_current && !restart && profile_button(ui, "Apply saved setup and connect").clicked() && choice != Some(0) { choice = Some(2); }
            if !fresh { ui.label("Settings changed. Use current settings or cancel and open a fresh connection review."); }
            if restart { ui.label("Decoder/presentation changes require restart. Apply this setup manually in Session profiles before connecting."); }
            if let Some(error) = pending.error { ui.label(error); }
            let toggle = if pending.show_saved { "Show current requests" } else { "Show saved requests" };
            if profile_button(ui, toggle).clicked() { pending.show_saved = !pending.show_saved; }
            ui.strong(if pending.show_saved { "Saved requests" } else { "Current requests" });
            let lines = if pending.show_saved { pending.review.saved_summary.as_ref().unwrap_or(&pending.review.current_summary) } else { &pending.review.current_summary };
            for line in lines { ui.label(line); }
        });
        if response.should_close() || choice == Some(0) {
            let pending = self.nexus.profile_launch.take().unwrap();
            self.nexus
                .dashboard
                .restore_external_focus(ctx, pending.return_focus);
        } else if let Some(choice) = choice {
            self.finish_profile_launch(ctx, choice == 2, power);
        }
    }

    fn dash_action(&mut self, ctx: &egui::Context, action: DashAction) {
        self.dash_action_inner(ctx, action, false);
    }
    fn dash_action_inner(&mut self, ctx: &egui::Context, action: DashAction, bypass_profile: bool) {
        let action = match action {
            DashAction::PlayTogether { card, gamertag } => {
                let settings = self.controllers.settings.read().clone();
                self.nexus.notifications.push(
                    crate::notifications::Category::Connection,
                    format!("Join {gamertag} from the Xbox guide once you're in."),
                    ctx.input(|i| i.time),
                    settings.notification_dnd,
                    false,
                );
                DashAction::Play(*card)
            }
            other => other,
        };
        let is_launch = matches!(
            &action,
            DashAction::Play(_) | DashAction::ConnectConsole { .. } | DashAction::WakeAndConnect(_)
        );
        if is_launch
            || matches!(
                &action,
                DashAction::PlayPc { .. }
                    | DashAction::Maintenance(crate::maintenance::Command::LaunchSteam(_))
            )
        {
            self.nexus.resume = None;
            self.nexus.wake_owner = None;
            self.nexus.resume_review = None;
        }
        if is_launch
            && (self.guest
                || !self
                    .controllers
                    .session
                    .with(|s| s.state == crate::state::AuthState::Authenticated))
        {
            self.nexus.dashboard.show_toast(
                "Sign in with Microsoft to use Xbox streaming.",
                ctx.input(|i| i.time),
            );
            return;
        }
        if matches!(&action, DashAction::Play(card) if crate::steam_library::app_id(&card.title_id).is_some())
        {
            self.nexus.dashboard.show_toast(
                "Use Launch with Steam from the local game's details.",
                ctx.input(|i| i.time),
            );
            return;
        }
        if !bypass_profile
            && is_launch
            && (self.nexus.profile_launch.is_some()
                || self.nexus.observation_review.is_some()
                || self.nexus.resume_review.is_some())
        {
            return;
        }
        if !bypass_profile
            && is_launch
            && self.controllers.settings.read().profile_prompts
            && !self.profile_busy()
        {
            use crate::profile_matching::Intent;
            let intent = match &action {
                DashAction::Play(card) => Some(Intent::Cloud(Box::new(card.clone()))),
                DashAction::ConnectConsole { server_id, name } => Some(Intent::Console {
                    server_id: server_id.clone(),
                    name: name.clone(),
                }),
                DashAction::WakeAndConnect(id) => Some(Intent::Wake(id.clone())),
                _ => None,
            };
            if let Some(intent) = intent
                && self.prepare_profile_launch(ctx, intent, self.profile_power())
            {
                return;
            }
        }
        let now = ctx.input(|i| i.time);
        if is_launch {
            self.nexus.resume = None;
            self.nexus.wake_owner = None;
        }
        if is_launch && crate::local_game::status().active() {
            self.nexus.dashboard.show_toast(
                "Close the local Steam game before starting an Xbox stream.",
                now,
            );
            return;
        }
        match action {
            // Turned into `Play` at the top of this function.
            DashAction::PlayTogether { .. } => {}
            DashAction::Play(card) => {
                if self.controllers.stream.with(|s| s.active) {
                    self.nexus
                        .dashboard
                        .show_toast("Disconnect the current stream first (open the guide).", now);
                    return;
                }
                self.clear_pending_connection();
                self.nexus.sounds.play(Sound::Select);
                self.play(&card);
            }
            DashAction::ToggleFavorite(id) => {
                let now_fav = self.user_data.handle().write().toggle_favorite(&id);
                self.nexus.dashboard.show_toast(
                    if now_fav {
                        "Added to favourites"
                    } else {
                        "Removed from favourites"
                    },
                    now,
                );
            }
            DashAction::PrewarmRemotePlay => {
                if self.controllers.settings.read().prewarm_remote_play
                    && !self.controllers.stream.with(|s| s.active)
                {
                    self.controllers
                        .stream
                        .send(StreamCommand::PrewarmRemotePlay);
                }
            }
            DashAction::ConnectConsole { server_id, name } => {
                if self.controllers.stream.with(|s| s.active) {
                    self.nexus
                        .dashboard
                        .show_toast("Disconnect the current stream first (open the guide).", now);
                    return;
                }
                self.connect_console(&server_id, &name);
            }
            DashAction::WakeAndConnect(id) => {
                if self.controllers.stream.with(|s| s.active) {
                    self.nexus.dashboard.show_toast(
                        "Finish the current stream before connecting to another Xbox.",
                        now,
                    );
                    return;
                }
                if self.nexus.dashboard.pending_connect.is_some() {
                    self.nexus.dashboard.show_toast("Already waiting for an Xbox. Cancel that connection before choosing another.", now);
                    return;
                }
                if self.nexus.consoles.with(|s| s.waking.is_some()) {
                    self.nexus.dashboard.show_toast(
                        "An Xbox is already waking. Wait for it to finish before trying again.",
                        now,
                    );
                    return;
                }
                self.nexus.consoles.send(ConsoleCommand::Wake(id.clone()));
                self.nexus.dashboard.pending_connect = Some(id);
                self.nexus.pending_since = Some(Instant::now());
            }
            DashAction::CancelPendingConnection => {
                if self.nexus.dashboard.pending_connect.is_some() {
                    self.clear_pending_connection();
                    self.nexus.dashboard.show_toast(
                        "Automatic connection cancelled. Your Xbox may still finish waking.",
                        now,
                    );
                }
            }
            DashAction::RefreshConsoles => self.nexus.consoles.send(ConsoleCommand::Refresh),
            DashAction::RefreshLibrary => self
                .controllers
                .library
                .send(LibraryCommand::Refresh { force: true }),
            DashAction::ApplySettings(settings) => self.apply_settings(settings),
            DashAction::SetProfilePrompts(enabled) => {
                let current = self.controllers.settings.read().clone();
                let mut next = current.clone();
                next.profile_prompts = enabled;
                let result = if self.profile_busy() || self.nexus.profile_launch.is_some() {
                    Err("Finish the current or pending connection first.")
                } else {
                    self.profile_transaction(&current, next, false)
                };
                if let Err(message) = result {
                    self.nexus.dashboard.show_toast(message, now);
                }
            }
            DashAction::BindProfile { review, context } => {
                let current = self.controllers.settings.read().clone();
                let mut next = current.clone();
                let result = if self.profile_busy() || self.nexus.profile_launch.is_some() {
                    Err("Finish the current or pending connection first.")
                } else if !review.is_current(&current) || review.saved.is_none() {
                    Err("Settings changed or the profile is empty. Open a fresh review.")
                } else {
                    next.profile_bindings
                        .toggle(context, review.slot)
                        .and_then(|_| self.profile_transaction(&current, next, false))
                };
                match result {
                    Ok(_) => {
                        self.nexus.dashboard.close_profile_review(ctx);
                        self.nexus.dashboard.show_toast(
                            "Source/power preference updated. Wi-Fi network is not inferred.",
                            now,
                        );
                    }
                    Err(message) => self.nexus.dashboard.show_toast(message, now),
                }
            }
            DashAction::SessionProfile { review, operation } => {
                let result = if self.nexus.profile_launch.is_some() {
                    Err("Finish the connection profile review first.")
                } else {
                    self.commit_profile_review(&review, operation)
                };
                match result {
                    Ok(restart) => {
                        self.nexus.dashboard.close_profile_review(ctx);
                        self.nexus.dashboard.show_toast(
                            if restart {
                                "Setup selected. Restart NexusOS for decoder/presentation changes."
                            } else {
                                "Session profile updated locally."
                            },
                            now,
                        );
                    }
                    Err(message) => self.nexus.dashboard.show_toast(message, now),
                }
            }
            DashAction::ReviewObservation(index) => self.open_observation_review(ctx, index, false),
            DashAction::ReviewClearObservations => self.open_observation_review(ctx, None, true),
            DashAction::ClearObservationBaseline => {
                match self.nexus.observations.clear_baseline(self.profile_busy()) {
                    Ok(()) => {
                        self.nexus.dashboard.restore_external_focus(ctx, None);
                        self.nexus
                            .dashboard
                            .show_toast("Comparison baseline cleared.", now);
                    }
                    Err(error) => self.nexus.dashboard.show_toast(error, now),
                }
            }
            DashAction::ResetIntelligence => {
                self.nexus.intelligence.reset();
                self.nexus.observations.discard_pending();
            }
            DashAction::DismissIntelligence => self.nexus.intelligence.dismiss(),
            DashAction::RestoreIntelligence => self.commit_adviser_change(ctx, true),
            DashAction::ApplyIntelligence => self.commit_adviser_change(ctx, false),
            DashAction::OpenAdvancedSettings => self.settings_open = true,
            DashAction::Capture(command) => {
                let repaint_ctx = ctx.clone();
                self.nexus
                    .captures
                    .command(command, Arc::new(move || repaint_ctx.request_repaint()));
            }
            DashAction::ReviewResume => {
                if !self.nexus.guide_open
                    && !self.settings_open
                    && !self.profile_busy()
                    && self.controllers.settings.read().smart_resume
                    && let Some(record) =
                        self.nexus.smart.as_ref().and_then(|s| s.snapshot().record)
                {
                    self.nexus.resume_review =
                        Some((record, self.controllers.settings.read().clone()));
                    self.nexus.resume_review_focus = true;
                    self.pad_nav.suspend();
                }
            }
            DashAction::ForgetResume => {
                self.nexus.resume_review = None;
                if let Some(service) = &self.nexus.smart {
                    service.forget();
                }
            }
            DashAction::CancelResumeWake => {
                self.nexus.resume = None;
                self.nexus.wake_owner = None;
            }
            DashAction::ClearNotifications => self.nexus.notifications.clear(),
            DashAction::PcCancel => {
                if let Some(pc) = &self.nexus.pc {
                    pc.cancel();
                }
            }
            DashAction::Pc(command) => {
                if !self.controllers.settings.read().pc_streaming_enabled
                    || self.controllers.stream.with(|s| s.active)
                    || crate::local_game::status().active()
                {
                    return;
                }
                if self.nexus.pc.is_none() && self.services.is_some() {
                    let Some(root) = crate::settings::data_dir().map(|p| p.join("pc-streaming"))
                    else {
                        return;
                    };
                    let ctx = ctx.clone();
                    match crate::pc_hosts::Service::spawn(
                        root,
                        Arc::new(move || ctx.request_repaint()),
                    ) {
                        Ok(pc) => self.nexus.pc = Some(pc),
                        Err(_) => {
                            self.nexus
                                .dashboard
                                .show_toast("Cannot start PC host worker", now);
                            return;
                        }
                    }
                }
                if let Some(pc) = &self.nexus.pc {
                    pc.request(command);
                }
            }
            DashAction::PlayPc {
                host_id,
                app_id,
                title_name,
            } => {
                self.nexus.resume = None;
                self.nexus.wake_owner = None;
                if self.controllers.settings.read().pc_streaming_enabled
                    && !self.controllers.stream.with(|s| s.active)
                    && !crate::local_game::status().active()
                {
                    if let Some(pc) = &self.nexus.pc {
                        pc.cancel();
                    }
                    self.nexus.minimised = false;
                    self.controllers.stream.send(StreamCommand::StartPcStream {
                        host_id,
                        app_id,
                        title_name,
                    });
                }
            }
            DashAction::Maintenance(command) => {
                self.nexus
                    .maintenance
                    .set_streaming(self.controllers.stream.with(|s| s.active));
                if let Err(error) = self.nexus.maintenance.send(command) {
                    self.nexus.dashboard.show_toast(error, now);
                }
            }
            DashAction::Platform(command) => {
                if let Some(p) = &self.nexus.platform {
                    p.send(command);
                }
            }
            DashAction::SignIn => {
                self.guest = false;
                self.pad_nav.suspend();
            }
            DashAction::SignOut => {
                self.guest = false;
                self.nexus.intelligence.invalidate_observation();
                self.nexus.profile_launch = None;
                self.clear_pending_connection();
                self.controllers.stream.send(StreamCommand::StopStreaming);
                self.nexus.consoles.send(ConsoleCommand::Forget);
                self.nexus.social.send(crate::social::SocialCommand::Forget);
                self.controllers.session.send(SessionCommand::SignOut);
            }
            DashAction::ExportDiagnostics => self.save_logs(now),
            DashAction::SelfInstall { steam } => {
                let repaint_ctx = ctx.clone();
                self.nexus
                    .installer
                    .start(steam, Arc::new(move || repaint_ctx.request_repaint()));
            }
            DashAction::ReportProblem => {
                self.save_logs(now);
                let (device, system, gamescope) = match &self.nexus.platform {
                    Some(p) => {
                        let sys = p.snapshot().system;
                        (
                            sys.device.label(),
                            format!("{} {}", sys.os_name, sys.os_version)
                                .trim()
                                .to_owned(),
                            sys.session == nexus_platform::detect::Session::Gamescope,
                        )
                    }
                    None => (String::new(), String::new(), false),
                };
                let fields = crate::problem_report::ReportFields::current(
                    &self.controllers.app_version,
                    &device,
                    &system,
                    gamescope,
                );
                let url = fields.url();
                tracing::info!(target: LOG, "problem report link shown: {url}");
                self.nexus.dashboard.report_link =
                    crate::problem_report::QrMatrix::encode(&url).map(|qr| (url, qr));
            }
            DashAction::ConfigureReporting => {
                self.nexus.report_setup = true;
                if let Some(r) = &self.nexus.reporter {
                    r.send(crate::reporting::Command::Probe);
                }
            }
            DashAction::PreviewStutterReport => {
                self.nexus.report_preview = self
                    .nexus
                    .stutter
                    .snapshot()
                    .or_else(|| self.nexus.last_stutter_report.clone())
                    .and_then(|r| r.markdown().ok());
                if self.nexus.report_preview.is_none() {
                    self.nexus
                        .dashboard
                        .show_toast("No stutter report captured yet", now);
                }
            }
            DashAction::SubmitStutterReport => {
                let active = self.controllers.stream.with(|s| s.active);
                let report = active.then(|| self.nexus.stutter.snapshot()).flatten();
                let feedback = if let Some(r) = &self.nexus.reporter {
                    if active {
                        if let Some(report) = report {
                            if r.enqueue(crate::reporting::Command::SubmitReport(Box::new(report)))
                            {
                                "Current report queued; upload waits until disconnect".to_owned()
                            } else {
                                r.status()
                            }
                        } else {
                            "No current report yet; mark a stutter first".to_owned()
                        }
                    } else {
                        let saved = self.nexus.last_stutter_report.clone();
                        let command = saved.map_or(crate::reporting::Command::Submit, |report| {
                            crate::reporting::Command::SubmitReport(Box::new(report))
                        });
                        if r.enqueue(command) {
                            "Checking saved report; upload status is shown below Submit".to_owned()
                        } else {
                            r.status()
                        }
                    }
                } else {
                    "Reporting is unavailable; use Save logs for diagnostics".to_owned()
                };
                self.nexus.dashboard.show_toast(&feedback, now);
            }
            DashAction::Wifi(command) => self.nexus.wifi.send(command),
            DashAction::Social(command) => self.nexus.social.send(command),
            DashAction::DismissUncleanExit => self.nexus.unclean_exit = false,
            DashAction::ResumeStream => self.resume_stream(ctx),
            DashAction::CheckForUpdate => {
                if let Some(u) = &self.nexus.updater {
                    u.check();
                }
            }
            DashAction::BrowseBuilds => {
                if !self.controllers.stream.with(|s| s.active)
                    && let Some(u) = &self.nexus.updater
                {
                    u.browse_builds();
                }
            }
            DashAction::SelectBuild(tag) => {
                if let Some(u) = &self.nexus.updater {
                    u.select_build(&tag);
                }
            }
            DashAction::InstallUpdate => {
                if self.controllers.stream.with(|s| s.active) {
                    self.nexus
                        .dashboard
                        .show_toast("Finish your game first, then install the update.", now);
                } else if let Some(u) = &self.nexus.updater {
                    u.install();
                }
            }
            DashAction::RestartForUpdate
                if self.controllers.stream.with(|s| s.active)
                    || crate::local_game::status().active() =>
            {
                self.nexus
                    .dashboard
                    .show_toast("Finish your game first, then restart to update.", now);
            }
            DashAction::RestartForUpdate => match crate::updater::restart() {
                Ok(()) => self.nexus.exit = true,
                Err(e) => self.nexus.dashboard.show_toast(
                    format!("Couldn't restart: {e}. Close and reopen NexusOS."),
                    now,
                ),
            },
            DashAction::SetBootSession(enable) => self.set_boot_session(enable),
            DashAction::Exit => self.nexus.exit = true,
        }
    }

    /// Opens or closes the guide over a stream or the dashboard.
    pub(super) fn set_guide(&mut self, ctx: &egui::Context, open: bool) {
        if self.nexus.guide_open == open {
            return;
        }
        self.nexus.guide_open = open;
        let streaming = self.controllers.stream.with(|s| s.active);
        if open {
            self.nexus.guide.on_open();
            self.nexus.sounds.play(Sound::Open);
            if streaming && !self.nexus.minimised {
                self.stream_view.set_overlay(ctx, true);
            }
        } else {
            self.nexus.sounds.play(Sound::Back);
            if streaming && !self.nexus.minimised {
                self.stream_view.set_overlay(ctx, false);
            }
        }
        self.pad_nav.suspend();
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }

    fn resume_stream(&mut self, ctx: &egui::Context) {
        self.nexus.minimised = false;
        self.nexus.guide_open = false;
        self.stream_view.set_overlay(ctx, false);
        self.pad_nav.suspend();
    }

    /// Saves the current stream picture to the capture gallery (guide row or a paddle).
    pub(super) fn take_stream_screenshot(
        &mut self,
        ctx: &egui::Context,
        settings: &crate::state::AppSettings,
    ) {
        if let Some(frame) = self.stream_view.capture_frame() {
            let repaint_ctx = ctx.clone();
            if !self
                .nexus
                .captures
                .save(frame, Arc::new(move || repaint_ctx.request_repaint()))
            {
                self.nexus.notifications.push(
                    crate::notifications::Category::Capture,
                    "Capture action already running — please wait",
                    ctx.input(|i| i.time),
                    settings.notification_dnd,
                    false,
                );
            }
        } else {
            self.nexus.notifications.push(
                crate::notifications::Category::Capture,
                "No recent video frame available for capture",
                ctx.input(|i| i.time),
                settings.notification_dnd,
                false,
            );
        }
    }

    /// Reacts to guide / quick access / diagnostics requests from the stream's input
    /// thread (Command Center, Armoury Crate, M1/M2, View+Menu).
    pub(super) fn poll_stream_requests(&mut self, ctx: &egui::Context) {
        let (guide, quick, diag, hud, marker, shots) = self.controllers.stream.with(|s| {
            (
                s.guide_requests,
                s.quick_requests,
                s.diagnostics_requests,
                s.hud_enabled,
                s.stutter_mark_requests,
                s.screenshot_requests,
            )
        });
        if shots != self.nexus.seen_screenshot {
            self.nexus.seen_screenshot = shots;
            let settings = self.controllers.settings.read().clone();
            self.take_stream_screenshot(ctx, &settings);
        }
        if marker != self.nexus.seen_stutter {
            self.nexus.seen_stutter = marker;
            self.nexus.stutter.mark(ctx.input(|i| i.time));
        }
        if diag != self.nexus.seen_diag {
            self.nexus.seen_diag = diag;
            self.controllers
                .stream
                .send(StreamCommand::SetHudEnabled(!hud));
        }
        let mut toggle = false;
        if guide != self.nexus.seen_guide {
            self.nexus.seen_guide = guide;
            toggle = true;
        }
        if quick != self.nexus.seen_quick {
            self.nexus.seen_quick = quick;
            toggle = true;
            self.nexus.guide.focus_quick_settings();
        }
        if toggle {
            if self.nexus.minimised {
                // From the dashboard, the guide button returns to the game.
                self.resume_stream(ctx);
            } else {
                let open = !self.nexus.guide_open;
                self.set_guide(ctx, open);
            }
        }
    }

    /// The guide over the current screen.
    pub(super) fn show_guide(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let stream = self.controllers.stream.read();
        let settings = self.controllers.settings.read().clone();
        let platform = self.nexus.platform.as_ref().map(|p| p.snapshot());
        let gamertag = self
            .nexus
            .consoles
            .with(|c| c.profile.as_ref().map(|p| p.gamertag.clone()))
            .unwrap_or_default();
        let area = ctx.content_rect();
        let mut overlay = ui.new_child(egui::UiBuilder::new().max_rect(area).layer_id(
            egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("nexus-guide")),
        ));
        ctx.memory_mut(|m| m.set_modal_layer(overlay.layer_id()));
        self.prepare_guide_social(&ctx, &stream, &settings);
        let action = self.nexus.guide.show(
            &mut overlay,
            stream.active.then_some(&stream),
            platform.as_ref(),
            &settings,
            &gamertag,
            &crate::ui::nexus::clock_text(),
        );
        let Some(action) = action else { return };
        match action {
            GuideAction::Resume => {
                if stream.active {
                    self.resume_stream(&ctx);
                } else {
                    self.set_guide(&ctx, false);
                }
            }
            GuideAction::Home => {
                self.nexus.guide_open = false;
                if stream.active {
                    // Keep the session; stop forwarding input while on the dashboard.
                    self.nexus.minimised = true;
                    self.controllers
                        .stream
                        .send(StreamCommand::SetInputFocused(false));
                    self.controllers.stream.send(StreamCommand::ReleaseAll);
                }
                self.nexus.dashboard.set_tab(&ctx, Tab::Home);
                self.pad_nav.suspend();
            }
            GuideAction::Disconnect => {
                self.nexus.resume = None;
                self.nexus.wake_owner = None;
                self.nexus.guide_open = false;
                self.nexus.minimised = false;
                self.controllers.stream.send(StreamCommand::StopStreaming);
            }
            GuideAction::SendXboxButton => {
                // A tap of the console's own Xbox button.
                self.resume_stream(&ctx);
                let stream = self.controllers.stream.clone();
                stream.send(StreamCommand::SetKey {
                    name: "nexus".into(),
                    pressed: true,
                });
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(120));
                    stream.send(StreamCommand::SetKey {
                        name: "nexus".into(),
                        pressed: false,
                    });
                });
            }
            GuideAction::Screenshot => {
                self.take_stream_screenshot(&ctx, &settings);
                self.resume_stream(&ctx);
            }
            GuideAction::Social => {
                self.nexus.guide_open = false;
                if stream.active {
                    self.nexus.minimised = true;
                    self.controllers
                        .stream
                        .send(StreamCommand::SetInputFocused(false));
                    self.controllers.stream.send(StreamCommand::ReleaseAll);
                }
                // A cloud game with a known Xbox title opens straight to its achievements.
                let xbox_title = (stream.active && !stream.is_home && !stream.is_pc)
                    .then(|| {
                        self.controllers.library.with(|l| {
                            l.item_by_id(&stream.title_id)
                                .map(|c| c.xbox_title_id.clone())
                                .filter(|id| !id.is_empty())
                        })
                    })
                    .flatten();
                match xbox_title {
                    Some(id) => self.nexus.dashboard.open_achievements(&ctx, &id),
                    None => self.nexus.dashboard.set_tab(&ctx, Tab::Social),
                }
                self.pad_nav.suspend();
            }
            GuideAction::Captures | GuideAction::Notifications => {
                let gallery = action == GuideAction::Captures;
                self.nexus.guide_open = false;
                self.nexus.minimised = stream.active;
                self.controllers
                    .stream
                    .send(StreamCommand::SetInputFocused(false));
                self.controllers.stream.send(StreamCommand::ReleaseAll);
                self.nexus.dashboard.open_settings_section(
                    &ctx,
                    if gallery {
                        crate::ui::nexus::screens::SettingsSection::Captures
                    } else {
                        crate::ui::nexus::screens::SettingsSection::Notifications
                    },
                );
                if gallery {
                    let repaint_ctx = ctx.clone();
                    self.nexus.captures.command(
                        crate::captures::Command::Refresh,
                        Arc::new(move || repaint_ctx.request_repaint()),
                    );
                }
                self.pad_nav.suspend();
            }
            GuideAction::MarkStutter => self.nexus.stutter.mark(ctx.input(|i| i.time)),
            GuideAction::ToggleDiagnostics => self
                .controllers
                .stream
                .send(StreamCommand::SetHudEnabled(!stream.hud_enabled)),
            GuideAction::SetVolume(v) => self.platform_send(PlatformCommand::SetVolume(v)),
            GuideAction::SetBrightness(v) => self.platform_send(PlatformCommand::SetBrightness(v)),
            GuideAction::ConfirmRefresh => self.platform_send(PlatformCommand::ConfirmRefresh),
            GuideAction::RestoreRefresh => self.platform_send(PlatformCommand::RestoreRefresh),
            GuideAction::SetPowerProfile(p) => self.platform_send(PlatformCommand::SetProfile(p)),
            GuideAction::CycleStreamProfile => {
                use crate::profiles::StreamProfile;
                let mut s = settings.clone();
                let current = StreamProfile::from_id(&s.stream_profile);
                let i = StreamProfile::ALL
                    .iter()
                    .position(|p| *p == current)
                    .unwrap_or(0);
                let next = StreamProfile::ALL[(i + 1) % 3];
                next.apply(&mut s);
                self.apply_settings(s);
            }
            GuideAction::OpenSettings => {
                self.nexus.guide_open = false;
                if stream.active {
                    self.nexus.minimised = true;
                    self.controllers
                        .stream
                        .send(StreamCommand::SetInputFocused(false));
                }
                self.nexus.dashboard.set_tab(&ctx, Tab::Settings);
                self.pad_nav.suspend();
            }
            GuideAction::SwitchToSteam => self.session_request("steam"),
            GuideAction::SwitchToDesktop => self.session_request("desktop"),
            GuideAction::Exit => self.nexus.exit = true,
        }
    }

    /// Asks `nexusos-session` (the Gaming Mode wrapper) to start Steam or Desktop Mode,
    /// then exits so it can act.
    fn session_request(&mut self, what: &str) {
        let dir = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| directories::UserDirs::new().map(|u| u.home_dir().join(".local/state")))
            .map(|d| d.join("nexusos"));
        if let Some(dir) = dir {
            let _ = std::fs::create_dir_all(&dir);
            if let Err(e) = std::fs::write(dir.join("session-request"), what) {
                tracing::warn!(target: LOG, "cannot write the session request: {e}");
            }
        }
        self.controllers.stream.send(StreamCommand::StopStreaming);
        self.nexus.exit = true;
    }

    fn platform_send(&self, command: PlatformCommand) {
        if let Some(p) = &self.nexus.platform {
            p.send(command);
        }
    }

    /// Controller navigation outside the stream: NexusOS-specific actions. Returns the
    /// key to synthesise, if any.
    pub(super) fn nexus_nav(
        &mut self,
        ctx: &egui::Context,
        action: NavAction,
    ) -> Option<egui::Key> {
        let streaming = self.controllers.stream.with(|s| s.active);
        if self.nexus.profile_launch.is_some()
            || self.nexus.observation_review.is_some()
            || self.nexus.resume_review.is_some()
        {
            return None;
        }
        match action {
            NavAction::Guide => {
                if self.nexus.minimised && !self.nexus.guide_open {
                    self.resume_stream(ctx);
                } else {
                    let open = !self.nexus.guide_open;
                    self.set_guide(ctx, open);
                }
                None
            }
            NavAction::QuickAccess => {
                if !self.nexus.guide_open {
                    self.nexus.guide.focus_quick_settings();
                    self.set_guide(ctx, true);
                } else {
                    self.set_guide(ctx, false);
                }
                None
            }
            NavAction::MarkStutter => {
                self.nexus.stutter.mark(ctx.input(|i| i.time));
                None
            }
            NavAction::Diagnostics => {
                if streaming {
                    let hud = self.controllers.stream.with(|s| s.hud_enabled);
                    self.controllers
                        .stream
                        .send(StreamCommand::SetHudEnabled(!hud));
                }
                None
            }
            _ if self.nexus.guide_open || self.settings_open => None,
            NavAction::PrevTab => {
                self.nexus.dashboard.on_nav(ctx, DashNav::PrevTab);
                self.nexus.sounds.play(Sound::Move);
                None
            }
            NavAction::NextTab => {
                self.nexus.dashboard.on_nav(ctx, DashNav::NextTab);
                self.nexus.sounds.play(Sound::Move);
                None
            }
            NavAction::Y => {
                self.nexus.dashboard.on_nav(ctx, DashNav::Search);
                self.nexus.sounds.play(Sound::Open);
                None
            }
            NavAction::View => {
                self.nexus.dashboard.on_nav(ctx, DashNav::View);
                None
            }
            // Screens read X as F13 (their context action, e.g. favourite).
            NavAction::X => Some(egui::Key::F13),
            _ => None,
        }
    }

    /// The ROG Ally's extra keys when no controller manager remaps them (the kernel
    /// keyboard device reports them as F-keys): Command Center F16, Armoury Crate F19 /
    /// Prog1, M1 F14, M2 F15 (hhd firmware remap: F17/F18).
    pub(super) fn ally_keys(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        use egui::Key;
        let settings = self.controllers.settings.read().clone();
        let mut actions = Vec::new();
        raw_input.events.retain(|event| {
            let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                ..
            } = event
            else {
                return true;
            };
            let paddle = |id: &str| match id {
                "guide" => Some(NavAction::Guide),
                "quick" => Some(NavAction::QuickAccess),
                "diagnostics" => Some(NavAction::Diagnostics),
                "stutter" => Some(NavAction::MarkStutter),
                _ => None,
            };
            let action = match key {
                Key::F16 if settings.guide_button != "console" => Some(NavAction::Guide),
                Key::F19 if settings.guide_button != "console" => Some(NavAction::QuickAccess),
                Key::F14 | Key::F17 => paddle(&settings.paddle_left),
                Key::F15 | Key::F18 => paddle(&settings.paddle_right),
                _ => return true,
            };
            if let Some(a) = action {
                actions.push(a);
            }
            false
        });
        let streaming = self.controllers.stream.with(|s| s.active);
        for action in actions {
            if streaming && !self.nexus.guide_open && !self.nexus.minimised {
                match action {
                    NavAction::Guide | NavAction::QuickAccess => {
                        if action == NavAction::QuickAccess {
                            self.nexus.guide.focus_quick_settings();
                        }
                        self.set_guide(ctx, true);
                    }
                    _ => {
                        let _ = self.nexus_nav(ctx, action);
                    }
                }
            } else {
                let _ = self.nexus_nav(ctx, action);
            }
        }
    }

    /// "Save logs": the app's view (settings, last stream, log) plus the full system check
    /// (`--diagnose`, run as a child process off the UI thread), launch log and previous
    /// run's log, sanitised into one file in ~/Downloads. The toast names the file.
    fn save_logs(&mut self, now: f64) {
        if self.nexus.export_job.is_some() {
            return;
        }
        let report = self.diagnostics_report();
        let log = self.nexus.log_path.clone();
        let slot: BootJob = Arc::default();
        self.nexus.export_job = Some(Arc::clone(&slot));
        self.nexus.dashboard.show_toast("Saving logs…", now);
        let _ = std::thread::Builder::new()
            .name("nexus-save-logs".into())
            .spawn(move || {
                let result = write_full_report(report, log.as_deref())
                    .map(|p| format!("Logs saved to {}", p.display()))
                    .map_err(|e| e.to_string());
                *slot.lock() = Some(result);
            });
    }

    /// The parts of the report only the running app knows.
    pub(super) fn diagnostics_report(&self) -> nexus_diagnostics::Report {
        let mut report = nexus_diagnostics::Report::new();
        report.section(
            "Version",
            format!("NexusOS {}", self.controllers.app_version),
        );
        if let Some(p) = &self.nexus.platform {
            let s = p.snapshot();
            report.section("System", format!("{:#?}", s.system));
            report.section(
                "Wi-Fi association observations",
                format!(
                    "{}\nHistory (5 s sampling; may miss brief roams): {:#?}",
                    s.wifi_link
                        .as_ref()
                        .map_or("Current association unavailable".to_owned(), |l| l
                            .diagnostic_summary()),
                    s.wifi_history
                ),
            );
            report.section(
                "Power & network",
                format!(
                    "battery: {:?}\nnetwork: {:?}\nprofiles: {:?}\nbacklight: {:?}\nmixer: {:?}",
                    s.battery, s.network, s.profiles, s.backlight, s.mixer
                ),
            );
        }
        let settings = self.controllers.settings.read().clone();
        report.section("Settings", format!("{settings:#?}"));
        report.section(
            "RGB",
            self.nexus
                .rgb
                .as_ref()
                .map_or("not started".into(), |r| r.backend().label().to_owned()),
        );
        if let Some(stutter) = self
            .nexus
            .stutter
            .snapshot()
            .or_else(|| self.nexus.last_stutter_report.clone())
            && let Ok(body) = stutter.markdown()
        {
            report.section("Structured stutter report (local)", body);
        }
        let stream = self.controllers.stream.read().clone();
        if stream.is_pc {
            report.section("Native PC streaming counters (no host address, PIN, certificate, key or URL)", format!(
                "{:?}\nDecoder outputs/errors: {}/{}\nRTT, packet loss, measured bitrate and actual display timing: unavailable", stream.pc_stats,
                stream.decode_stats.frames_decoded, stream.decode_stats.decode_errors));
        }
        report.section("Receiver network recovery observations", format!(
            "incomplete-frame window: {:?}\npackets arriving after NACK (not confirmed retransmissions): {}\nafter-NACK delay sum/max ms: {}/{}",
            stream.decode_stats.recovery_window, stream.video_stats.arrivals_after_nack,
            stream.video_stats.after_nack_delay_sum_ms, stream.video_stats.after_nack_delay_max_ms));
        report.section(
            "Timestamp pacer callbacks (not display timing)",
            format!("{:?}", stream.timestamp_pacing_stats),
        );
        report.section(
            "Audio counters (app lifetime; not A/V synchronisation)",
            format!("{:?}", stream.audio_health),
        );
        if let Ok(history) = serde_json::to_string_pretty(&stream.startup_history) {
            report.section("Connection setup history (not first picture)", history);
        }
        report.section("Launch observations (separate timing origins; not first displayed picture)", format!(
            "preparation: {:?}\nlaunch to first recorded accepted mailbox publication ms: {:?}\ncallback telemetry omissions (app lifetime): {}",
            stream.startup_preparation, stream.output_timing.launch_to_first_recorded_publication_ms, stream.output_timing.omitted));
        report.section(
            "Controller input observations (not Xbox acknowledgements)",
            format!(
                "source: {:?}\npath: {:?}",
                stream.input_source, stream.input_path
            ),
        );
        report.section(
            "Last stream",
            format!(
                "active: {}\nremote play: {}\nlifecycle: {:?}\nerror: {}\nstats: {:#?}\ndecode avg/max ms: {:.1}/{:.1}\nupscaler: {}\ncontroller: {}",
                stream.active,
                stream.is_home,
                stream.lifecycle,
                stream.error,
                stream.stats,
                stream.decode_ms_avg,
                stream.decode_ms_max,
                stream.upscaler_label,
                stream.controller_name
            ),
        );
        report
    }
}

impl App {
    pub(super) fn finish_stutter_report(&mut self) {
        self.nexus.stutter_log.finish();
        if let Some(report) = self.nexus.stutter.finish() {
            if let Some(reporter) = &self.nexus.reporter {
                reporter.send(crate::reporting::Command::Capture(Box::new(report.clone())));
            }
            self.nexus.last_stutter_report = Some(report);
        }
    }

    fn power_tick(&mut self, settings: &AppSettings) {
        let overlay = self.nexus.guide_open || self.nexus.minimised || self.settings_open;
        let changed = overlay != self.nexus.power_overlay;
        if settings.power_mode != crate::power_policy::Mode::Adaptive
            || !self.controllers.stream.with(|s| s.active)
            || (!changed
                && self
                    .nexus
                    .power_tick_at
                    .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(1)))
        {
            return;
        }
        self.nexus.power_tick_at = Some(Instant::now());
        self.nexus.power_overlay = overlay;
        let Some(platform) = &self.nexus.platform else {
            return;
        };
        let p = platform.snapshot();
        let healthy = self.nexus.power_health.observe(
            &self.controllers.stream.read(),
            settings.preferred_frame_rate,
        );
        let fresh = p
            .load_sampled_at
            .is_some_and(|at| at.elapsed().as_secs_f64() <= 12.5)
            && p.battery_sampled_at
                .is_some_and(|at| at.elapsed().as_secs_f64() <= 12.5);
        let thermal = p
            .load
            .highest_thermal_zone_celsius
            .filter(|t| t.is_finite() && (-20.0..=125.0).contains(t));
        let headroom = p
            .load
            .system_cpu_busy_percent
            .is_some_and(|cpu| cpu.is_finite() && (0.0..50.0).contains(&cpu))
            && p.load.amd_gpu_busy_percent.is_some_and(|gpu| gpu < 55)
            && p.load
                .cpu_pressure_some_avg10_percent
                .is_some_and(|psi| psi.is_finite() && (0.0..5.0).contains(&psi))
            && thermal.is_some_and(|t| t < 80.0);
        let stable_draw = matches!(
            p.battery_discharge.state,
            nexus_platform::discharge::State::Estimate
                | nexus_platform::discharge::State::MissingEnergy
        );
        let now = self.nexus.started.elapsed().as_secs_f64();
        let evidence = crate::power_policy::Evidence {
            now,
            control: p.power_ack.and_then(|ack| {
                ack.requested_at
                    .checked_duration_since(self.nexus.started)
                    .map(|dt| crate::power_policy::ControlAck {
                        requested: dt.as_secs_f64(),
                        watts: ack.watts,
                        accepted: ack.accepted,
                    })
            }),
            sample: p
                .load_sampled_at
                .and_then(|at| at.checked_duration_since(self.nexus.started))
                .map_or(0.0, |dt| dt.as_secs_f64()),
            fresh,
            limits: p.tdp,
            unplugged: p.battery.as_ref().is_some_and(|b| {
                b.ac_online == Some(false)
                    && b.state == nexus_platform::power::ChargeState::Discharging
            }),
            healthy,
            headroom,
            safe_to_restore: fresh && thermal.is_some_and(|t| t < 85.0),
            battery_watts: stable_draw
                .then_some(p.battery_discharge.mean_watts)
                .flatten(),
        };
        if changed {
            platform.send(PlatformCommand::ResetBatteryObservation);
        }
        let step = if overlay {
            self.nexus.adaptive_power.pause(evidence)
        } else {
            self.nexus.adaptive_power.observe(evidence)
        };
        if let Some(step) = step {
            tracing::info!(target: "Power", from_watts = step.expected, target_watts = step.watts, "adaptive streaming power request; not a battery-life measurement");
            platform.send(PlatformCommand::AdaptiveTdp {
                expected: step.expected,
                watts: step.watts,
                requested_at: Instant::now(),
            });
        }
    }

    fn stutter_tick(&mut self, ctx: &egui::Context, settings: &AppSettings) {
        if self.controllers.stream.with(|s| s.is_pc) {
            // Xbox pipeline/loss/REMB evidence does not describe PC transport.
            // Keep learned Xbox profiles and public Xbox stutter reports isolated.
            self.nexus.observations.idle();
            self.nexus.intelligence.idle();
            if let Some(reporter) = &self.nexus.reporter {
                reporter.set_activity(false, self.controllers.stream.with(|s| s.active));
            }
            return;
        }
        let now = ctx.input(|i| i.time);
        let (active, home) = self.controllers.stream.with(|s| (s.active, s.is_home));
        if active && !self.nexus.was_streaming {
            // Even a failed new launch must not offer the previous unsaved segment
            // as though it came from this connection attempt.
            self.nexus.observations.discard_pending();
            self.nexus.intelligence.invalidate_observation();
        }
        if let Some(reporter) = &self.nexus.reporter {
            reporter.set_activity(settings.auto_submit_stutters, active);
        }
        if active && self.nexus.stutter.report().is_none() {
            self.nexus.stutter.begin(
                now,
                &self.controllers.app_version,
                home,
                settings.stutter_threshold_ms,
                settings.preferred_frame_rate,
            );
        }
        if active && self.nexus.stutter_log.active() {
            self.nexus.stutter_log.note_redraws(&ctx.repaint_causes());
        }
        if active && self.nexus.stutter.due(now) {
            let platform = self.nexus.platform.as_ref().map(|p| p.snapshot());
            self.nexus.stutter.preferences(settings);
            self.nexus.stutter.observe_with_platform(
                now,
                &self.controllers.stream.read(),
                platform.as_ref(),
            );
            self.nexus.stutter_log.second(
                self.nexus.stutter.report(),
                &self.controllers.stream.read(),
                platform.as_ref(),
                crate::presentation::monitor(),
                settings.preferred_frame_rate,
            );
            let battery = platform
                .as_ref()
                .and_then(|p| p.battery.as_ref())
                .and_then(|b| Some((b.percent, b.ac_online?)));
            self.nexus.observations.observe(
                now,
                &self.controllers.stream.read(),
                settings,
                battery.map(|(_, ac)| ac),
            );
            self.nexus.intelligence.observe(
                now,
                &self.controllers.stream.read(),
                settings,
                battery,
            );
        } else if !active {
            self.nexus.observations.idle();
            self.nexus.intelligence.idle();
            self.finish_stutter_report();
        }
        if !settings.intelligence_enabled {
            self.nexus.observations.discard_pending();
            self.nexus.intelligence.reset();
        }
        self.reporting_windows(ctx);
    }

    fn reporting_windows(&mut self, ctx: &egui::Context) {
        if let Some(preview) = &self.nexus.report_preview {
            let mut close = false;
            let modal = egui::Modal::new(egui::Id::unique("stutter-report-preview")).show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 80.0).clamp(240.0, 720.0));
                ui.heading("Stutter report preview");
                ui.label("Only structured measurements in this preview are eligible for automatic public upload.");
                egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| { ui.monospace(preview); });
                close = reporting_button(ui, "Close preview").clicked();
            });
            if close || modal.should_close() {
                self.nexus.report_preview = None;
            }
        }
        if !self.nexus.report_setup {
            return;
        }
        let status = self
            .nexus
            .reporter
            .as_ref()
            .map_or("Reporting unavailable in this build".into(), |r| r.status());
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("github-report-setup")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 80.0).clamp(240.0, 720.0));
            let height = (ctx.content_rect().height() - 120.0).max(240.0);
            ui.set_height(height);
            ui.heading("GitHub stutter reporting");
            egui::ScrollArea::vertical().max_height(height - 40.0).show(ui, |ui| {
            ui.label("Reports are PUBLIC issues in amascaro08/NexusOS, submitted using your GitHub account. They contain structured timing/counter and battery/network-quality measurements, app version and OS. Automatic uploads are off until you enable them in Settings.");
            ui.label(status);
            if reporting_button(ui, "Check saved credential").clicked()
                && let Some(r) = &self.nexus.reporter { r.send(crate::reporting::Command::Probe); }
            if reporting_button(ui, "Test GitHub sign-in (no upload)").clicked()
                && let Some(r) = &self.nexus.reporter { r.send(crate::reporting::Command::CheckAuthentication); }
            ui.small("The local credential check only checks storage. Test GitHub sign-in checks authentication without posting a report; it cannot confirm Issues write permission.");
            ui.small("If the desktop wallet cannot unlock in Gaming Mode, you can explicitly keep a copy in a local file readable only by your Linux user. It is not encrypted. It is never included in logs, reports or builds. Use the same NexusOS installation in both modes.");
            if reporting_button(ui, "Use saved token in Gaming Mode").clicked()
                && let Some(r) = &self.nexus.reporter { r.send(crate::reporting::Command::UseSavedOnDevice); }
            if reporting_button(ui, "Create a fine-grained GitHub token").clicked() {
                let _ = open::that_in_background("https://github.com/settings/personal-access-tokens/new");
            }
            ui.small("Select only the NexusOS repository and grant Issues: Read and write. Use an expiry. The token is stored in the OS credential store, separate from Xbox sign-in.");
            let edit = ui.add(egui::TextEdit::singleline(&mut self.nexus.report_token).password(true).char_limit(256).hint_text("Fine-grained token (github_pat_…)"));
            crate::ui::focus_nav::register(ui, &edit);
            ui.horizontal(|ui| {
                if reporting_button(ui, "Paste token").clicked() { edit.request_focus(); ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste); }
                if reporting_button(ui, "Backspace").clicked() { self.nexus.report_token.pop(); }
                if reporting_button(ui, "Upper / lower case").clicked() { self.nexus.report_upper = !self.nexus.report_upper; }
            });
            let rows = if self.nexus.report_upper { ["1234567890", "QWERTYUIOP", "ASDFGHJKL_", "ZXCVBNM"] } else { ["1234567890", "qwertyuiop", "asdfghjkl_", "zxcvbnm"] };
            for row in rows {
                ui.horizontal(|ui| { for ch in row.chars() {
                    ui.push_id(ch, |ui| { if reporting_button(ui, &ch.to_string()).clicked() && self.nexus.report_token.len() < 256 { self.nexus.report_token.push(ch); } });
                } });
            }
            ui.horizontal(|ui| {
                if reporting_button(ui, "Save credential").clicked()
                    && let Some(r) = &self.nexus.reporter {
                    r.send(crate::reporting::Command::Configure(std::mem::take(&mut self.nexus.report_token)));
                }
                if reporting_button(ui, "Save token on this device").clicked()
                    && let Some(r) = &self.nexus.reporter {
                    r.send(crate::reporting::Command::ConfigureDevice(std::mem::take(&mut self.nexus.report_token)));
                }
                if reporting_button(ui, "Remove credential").clicked() {
                    let mut settings = self.controllers.settings.read().clone();
                    settings.auto_submit_stutters = false;
                    self.apply_settings(settings);
                    if let Some(r) = &self.nexus.reporter { r.send(crate::reporting::Command::Forget); }
                }
            });
            });
            close = reporting_button(ui, "Close reporting setup").clicked();
        });
        if close || modal.should_close() {
            self.nexus.report_setup = false;
            self.nexus.report_token.clear();
        }
    }
}

fn reporting_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let response = ui.button(label);
    crate::ui::focus_nav::register(ui, &response);
    response
}

/// Adds the system check and logs to `report` and writes it (blocking).
fn write_full_report(
    mut report: nexus_diagnostics::Report,
    log: Option<&std::path::Path>,
) -> std::io::Result<PathBuf> {
    report.section("System check (--diagnose)", run_diagnose());
    if let Some(log) = log {
        // A long stream outlasts the 1500-line tail; keep its stutter lines whole.
        report.section(
            "Stutter and recovery lines (this run, up to 600)",
            nexus_diagnostics::matching_tail(
                log,
                &[
                    "Stutter:",
                    "Video recovery",
                    "video recovery requested",
                    "frame pacing held",
                    "queue full",
                    "Input focus",
                    "dropping incomplete frame",
                    "audio buffer full",
                ],
                600,
            ),
        );
        report.section(
            "Log (this run, last 1500 lines)",
            nexus_diagnostics::tail(log, 1500),
        );
        let mut previous = log.as_os_str().to_owned();
        previous.push(".1");
        let previous = PathBuf::from(previous);
        if previous.is_file() {
            report.section(
                "Log (earlier, last 400 lines)",
                nexus_diagnostics::tail(&previous, 400),
            );
        }
    }
    if let Some(state) = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
    {
        let launch = state.join("nexusos/launch.log");
        if launch.is_file() {
            report.section("Launch log", nexus_diagnostics::tail(&launch, 200));
        }
    }
    let dir = directories::UserDirs::new()
        .and_then(|u| {
            u.download_dir()
                .map(std::path::Path::to_path_buf)
                .or_else(|| Some(u.home_dir().to_path_buf()))
        })
        .unwrap_or_else(std::env::temp_dir);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let path = report.write_to(&dir, &stamp)?;
    tracing::info!(target: LOG, "diagnostic report written");
    Ok(path)
}

/// `nexusos --diagnose` as a child process (at most 30 s).
fn run_diagnose() -> String {
    use std::io::Read;
    let Ok(exe) = std::env::current_exe() else {
        return "unavailable (no executable path)".into();
    };
    let child = std::process::Command::new(exe)
        .arg("--diagnose")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return format!("could not run: {e}"),
    };
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        if let Some(s) = stdout.as_mut() {
            let _ = s.read_to_string(&mut out);
        }
        out
    });
    let deadline = Instant::now() + std::time::Duration::from_secs(30);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let out = reader.join().unwrap_or_default();
    // The child's own report header is repeated in ours.
    out.lines()
        .skip_while(|l| !l.starts_with("=="))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Messages for friends online now who were not online at the previous update.
/// Nothing on the first update (`previous` is `None`): that is not "coming online".
/// `current`: `(xuid, gamertag, presence text)` of online friends.
pub(crate) fn came_online(
    previous: Option<&std::collections::HashSet<String>>,
    current: &[(String, String, String)],
) -> Vec<String> {
    let Some(previous) = previous else {
        return Vec::new();
    };
    current
        .iter()
        .filter(|(xuid, _, _)| !previous.contains(xuid))
        .map(|(_, tag, presence)| {
            if presence.is_empty() || presence == "Online" {
                format!("{tag} is online")
            } else {
                format!("{tag} · {presence}")
            }
        })
        .collect()
}

/// The zoom that fits the dashboard (laid out for about 1200×720 points) into a window of
/// `w`×`h` physical pixels: never wider than the window allows, never below 1×.
///
/// The result is relative to `native` (the window system's scale factor), so it can be
/// below 1: under gamescope's Xwayland winit guesses a scale of 3 for the Ally's 1080p
/// panel, and the UI must then shrink to 0.5× of that.
pub(super) fn ui_zoom(w: f32, h: f32, native: f32) -> f32 {
    let wanted = (h / 720.0).min(w / 1200.0).clamp(1.0, 2.5);
    wanted / native.max(0.1)
}

fn accessible_zoom(base: f32, w: f32, h: f32, native: f32, percent: u32) -> f32 {
    let wanted = base * percent.clamp(100, 120) as f32 / 100.0;
    // Keep the controller shell reachable even in a small internal Gamescope mode.
    let limit = (w / 960.0).min(h / 480.0) / native.max(0.1);
    wanted.min(limit.max(base)).clamp(0.2, 3.0)
}

fn profile_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let response = ui.add_sized([ui.available_width(), 42.0], egui::Button::new(label));
    crate::ui::focus_nav::register(ui, &response);
    response
}

#[cfg(test)]
mod zoom_tests {
    use super::*;

    #[test]
    fn offline_and_steam_actions_cannot_start_an_xbox_stream_or_profile_prompt() {
        let (fixture, mut app, _, _) = connection_fixture();
        let ctx = egui::Context::default();
        app.guest = true;
        app.controllers.settings.write().profile_prompts = true;
        app.dash_action(
            &ctx,
            DashAction::Play(nexus_proto::models::LibraryCard {
                title_id: "XBOX".into(),
                ..Default::default()
            }),
        );
        assert!(fixture.stream_commands.try_recv().is_err());
        assert!(app.nexus.profile_launch.is_none());
        app.guest = false;
        app.dash_action(
            &ctx,
            DashAction::Play(nexus_proto::models::LibraryCard {
                title_id: "steam:42".into(),
                ..Default::default()
            }),
        );
        assert!(fixture.stream_commands.try_recv().is_err());
        assert!(app.nexus.profile_launch.is_none());
    }

    #[test]
    fn local_diagnostic_export_includes_the_report_without_github_setup() {
        let (_fixture, mut app, _, _) = connection_fixture();
        assert!(app.nexus.reporter.is_none());
        app.nexus.stutter.begin(0.0, "0.1.39", true, 50, 60);
        app.nexus.stutter.mark(1.0);
        app.finish_stutter_report();
        let text = app.diagnostics_report().render();
        assert!(text.contains("Structured stutter report (local)"));
        assert!(text.contains("UserMarker"));
    }

    #[test]
    fn failed_console_load_keeps_backoff_across_in_flight_refresh() {
        use std::time::Duration;
        let (_fixture, mut app, snapshot, commands) = connection_fixture();
        let ctx = egui::Context::default();
        snapshot.write().error = "Couldn't load consoles".into();
        app.retry_failed_loads(&ctx);
        assert_eq!(commands.try_recv().unwrap(), ConsoleCommand::Refresh);
        let scheduled = app.nexus.load_retry.unwrap();
        assert_eq!(scheduled.1, Duration::from_secs(5));
        snapshot.write().loading = true;
        snapshot.write().error.clear();
        app.retry_failed_loads(&ctx);
        assert_eq!(app.nexus.load_retry, Some(scheduled));
        snapshot.write().loading = false;
        snapshot.write().error = "Couldn't load consoles".into();
        app.retry_failed_loads(&ctx);
        assert!(commands.try_recv().is_err());
        app.nexus.load_retry = Some((Instant::now() - Duration::from_secs(1), scheduled.1));
        app.retry_failed_loads(&ctx);
        assert_eq!(commands.try_recv().unwrap(), ConsoleCommand::Refresh);
        assert_eq!(app.nexus.load_retry.unwrap().1, Duration::from_secs(10));
        snapshot.write().error.clear();
        app.retry_failed_loads(&ctx);
        assert_eq!(app.nexus.load_retry, None);
    }

    #[test]
    fn accessibility_zoom_keeps_small_modes_reachable() {
        assert!((accessible_zoom(1.5, 1920.0, 1080.0, 1.0, 120) - 1.8).abs() < 0.001);
        assert_eq!(accessible_zoom(1.0, 960.0, 540.0, 1.0, 120), 1.0);
        assert!((accessible_zoom(0.5, 1920.0, 1080.0, 3.0, 120) - 0.6).abs() < 0.001);
    }
    #[test]
    fn wake_intent_is_cancelled_by_new_launch_preference_or_account_change() {
        for mode in ["launch", "disabled", "account", "pc-disabled", "cancel"] {
            let (fixture, mut app, _, _) = connection_fixture();
            let ctx = egui::Context::default();
            app.nexus.resume_owner = crate::smart_resume::account_binding("current");
            app.nexus.wake_owner = app.nexus.resume_owner.clone();
            app.nexus.resume = Some((
                StreamCommand::StartHomeStream {
                    server_id: "A".into(),
                    console_name: "Xbox".into(),
                },
                Some(Instant::now() - std::time::Duration::from_secs(5)),
            ));
            let mut settings = fixture.controllers.settings.read().clone();
            match mode {
                "launch" => app.dash_action(
                    &ctx,
                    DashAction::Play(nexus_proto::models::LibraryCard {
                        title_id: "cloud".into(),
                        ..Default::default()
                    }),
                ),
                "disabled" => settings.sleep_reconnect = false,
                "account" => app.nexus.resume_owner = crate::smart_resume::account_binding("other"),
                "pc-disabled" => {
                    app.nexus.resume = Some((
                        StreamCommand::StartPcStream {
                            host_id: "a".repeat(32),
                            app_id: 1,
                            title_name: "PC".into(),
                        },
                        Some(Instant::now()),
                    ))
                }
                _ => app.dash_action(&ctx, DashAction::CancelResumeWake),
            }
            app.handle_sleep(&ctx, &settings, false);
            assert!(app.nexus.resume.is_none(), "{mode}");
        }
    }

    #[test]
    fn zoom_follows_the_window() {
        assert_eq!(ui_zoom(1920.0, 1080.0, 1.0), 1.5);
        // gamescope internal resolution on the Ally.
        assert!((ui_zoom(1280.0, 800.0, 1.0) - 1.0667).abs() < 0.01);
        assert_eq!(ui_zoom(1280.0, 720.0, 1.0), 1.0);
        // 4K at a 2x desktop scale: 2.5x effective (the maximum).
        assert_eq!(ui_zoom(3840.0, 2160.0, 2.0), 1.25);
        // gamescope Xwayland: winit guesses a scale factor of 3 → 1.5 effective.
        assert_eq!(ui_zoom(1920.0, 1080.0, 3.0), 0.5);
    }

    fn connection_fixture() -> (
        crate::app::Detached,
        super::App,
        Arc<parking_lot::RwLock<ConsoleSnapshot>>,
        crossbeam_channel::Receiver<ConsoleCommand>,
    ) {
        let settings = crate::state::AppSettings::default();
        let fixture = crate::app::Detached::new(settings.clone());
        fixture.set_auth_state(crate::state::AuthState::Authenticated);
        let mut app = super::App::detached(
            fixture.controllers.clone(),
            crate::settings::SettingsStore::in_memory(settings),
        );
        let (handle, snapshot, commands) = Handle::new(ConsoleSnapshot {
            loaded_once: true,
            consoles: vec![crate::consoles::ConsoleEntry {
                server_id: "A".into(),
                name: "Living Room".into(),
                remote_play: true,
                can_wake: true,
                power_state: "ConnectedStandby".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        app.nexus.consoles = handle;
        (fixture, app, snapshot, commands)
    }

    #[test]
    fn cancelled_or_expired_wake_never_connects_when_xbox_later_comes_online() {
        for cancel in [true, false] {
            let (fixture, mut app, snapshot, commands) = connection_fixture();
            let ctx = egui::Context::default();
            app.dash_action(
                &ctx,
                crate::ui::nexus::DashAction::WakeAndConnect("A".into()),
            );
            assert_eq!(
                commands.try_recv().unwrap(),
                ConsoleCommand::Wake("A".into())
            );
            snapshot.write().waking = Some("A".into());
            if cancel {
                app.dash_action(&ctx, crate::ui::nexus::DashAction::CancelPendingConnection);
            } else {
                app.nexus.pending_since = Some(Instant::now() - std::time::Duration::from_secs(46));
                app.poll_pending_console(&ctx);
            }
            assert!(app.nexus.dashboard.pending_connect.is_none());
            assert!(app.nexus.pending_since.is_none());
            snapshot.write().consoles[0].power_state = "On".into();
            app.poll_pending_console(&ctx);
            assert!(
                fixture.stream_commands.try_recv().is_err(),
                "late wake must not reconnect"
            );
        }
    }

    #[test]
    fn ready_wake_connects_once_and_competing_actions_cancel_old_intent() {
        for mode in ["ready", "cloud", "active", "signed-out", "disabled"] {
            let (fixture, mut app, snapshot, _commands) = connection_fixture();
            let ctx = egui::Context::default();
            app.dash_action(
                &ctx,
                crate::ui::nexus::DashAction::WakeAndConnect("A".into()),
            );
            snapshot.write().consoles[0].power_state = "On".into();
            match mode {
                "cloud" => app.dash_action(
                    &ctx,
                    crate::ui::nexus::DashAction::Play(nexus_proto::models::LibraryCard {
                        title_id: "cloud".into(),
                        ..Default::default()
                    }),
                ),
                "active" => fixture.stream.write().active = true,
                "signed-out" => fixture.set_auth_state(crate::state::AuthState::Unauthenticated),
                "disabled" => snapshot.write().consoles[0].remote_play = false,
                _ => {}
            }
            app.poll_pending_console(&ctx);
            app.poll_pending_console(&ctx);
            let sent: Vec<_> = fixture.stream_commands.try_iter().collect();
            if mode == "ready" {
                assert!(
                    matches!(sent.as_slice(), [StreamCommand::StartHomeStream { server_id, .. }] if server_id == "A")
                );
            } else if mode == "cloud" {
                assert!(matches!(
                    sent.as_slice(),
                    [StreamCommand::StartCloudStream { .. }]
                ));
            } else {
                assert!(sent.is_empty(), "{mode}: {sent:?}");
            }
            assert!(app.nexus.dashboard.pending_connect.is_none());
        }
    }

    #[test]
    fn wake_requests_do_not_duplicate_or_interrupt_an_active_stream() {
        let (fixture, mut app, snapshot, commands) = connection_fixture();
        let ctx = egui::Context::default();
        app.dash_action(&ctx, DashAction::WakeAndConnect("A".into()));
        commands.try_recv().unwrap();
        app.dash_action(&ctx, DashAction::WakeAndConnect("B".into()));
        assert_eq!(app.nexus.dashboard.pending_connect.as_deref(), Some("A"));
        assert!(commands.try_recv().is_err());
        app.dash_action(&ctx, DashAction::CancelPendingConnection);
        snapshot.write().waking = Some("A".into());
        app.dash_action(&ctx, DashAction::WakeAndConnect("B".into()));
        assert!(commands.try_recv().is_err());
        snapshot.write().waking = None;
        fixture.stream.write().active = true;
        app.dash_action(&ctx, DashAction::WakeAndConnect("B".into()));
        assert!(commands.try_recv().is_err());
        assert!(app.nexus.dashboard.pending_connect.is_none());
    }

    #[test]
    fn pending_connection_can_be_cancelled_from_home_and_my_xbox() {
        use egui_kittest::{Harness, kittest::Queryable};
        for tab in [Tab::Home, Tab::MyXbox] {
            let (fixture, mut app, _snapshot, _commands) = connection_fixture();
            app.nexus.dashboard.set_tab(&egui::Context::default(), tab);
            app.dash_action(
                &egui::Context::default(),
                DashAction::WakeAndConnect("A".into()),
            );
            let mut h = Harness::builder()
                .with_size(egui::vec2(1280.0, 720.0))
                .with_context_setup(crate::theme::apply)
                .allow_missing_glyphs()
                .build_ui_state(|ui, app: &mut super::App| app.show_in(ui), app);
            h.run_steps(3);
            h.get_by_label("Cancel connection");
            let missing = crate::ui::focus_nav::unreachable_by_controller(&h);
            assert!(missing.is_empty(), "{tab:?}: {missing:?}");
            if let Ok(dir) = std::env::var("NEXUSOS_SHOT_DIR") {
                std::fs::create_dir_all(&dir).unwrap();
                h.render()
                    .unwrap()
                    .save(std::path::Path::new(&dir).join(format!("pending-{tab:?}.png")))
                    .unwrap();
            }
            h.get_by_label("Cancel connection").click();
            h.run_steps(3);
            assert!(h.state().nexus.dashboard.pending_connect.is_none());
            assert!(fixture.stream_commands.try_recv().is_err());
        }
    }

    #[test]
    fn update_restart_is_deferred_while_a_stream_is_active() {
        let settings = crate::state::AppSettings::default();
        let fixture = crate::app::Detached::new(settings.clone());
        fixture.stream.write().active = true;
        let mut app = super::App::detached(
            fixture.controllers,
            crate::settings::SettingsStore::in_memory(settings),
        );
        app.dash_action(
            &egui::Context::default(),
            crate::ui::nexus::DashAction::RestartForUpdate,
        );
        assert!(!app.nexus.exit);
        assert!(
            app.nexus
                .dashboard
                .toast
                .as_ref()
                .unwrap()
                .0
                .contains("Finish your game")
        );
    }

    #[test]
    fn reporting_modal_is_controller_reachable_and_clears_token_on_close() {
        use egui_kittest::kittest::Queryable;
        let settings = crate::state::AppSettings::default();
        let fixture = crate::app::Detached::new(settings.clone());
        let mut app = super::App::detached(
            fixture.controllers,
            crate::settings::SettingsStore::in_memory(settings),
        );
        app.nexus.report_setup = true;
        app.nexus.report_token.clear();
        let mut pasted = false;
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .with_context_setup(crate::theme::apply)
            .build_ui(|ui| {
                app.reporting_windows(ui.ctx());
                pasted |= app.nexus.report_token == "github_pat_privateDraft";
                crate::ui::focus_nav::end_frame(ui.ctx());
            });
        h.run_steps(3);
        assert!(crate::ui::focus_nav::unreachable_by_controller(&h).is_empty());
        h.get_by_label("Paste token").click();
        h.run_steps(2);
        h.input_mut()
            .events
            .push(egui::Event::Paste("github_pat_privateDraft".into()));
        h.run_steps(2);
        h.get_by_label("Save credential");
        h.get_by_label("Use saved token in Gaming Mode");
        h.get_by_label("Check saved credential");
        h.get_by_label("Test GitHub sign-in (no upload)");
        if let Ok(dir) = std::env::var("NEXUSOS_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            h.render()
                .unwrap()
                .save(std::path::Path::new(&dir).join("github-reporting.png"))
                .unwrap();
        }
        h.get_by_label("Close reporting setup").click();
        h.run_steps(2);
        drop(h);
        assert!(pasted, "Paste must reach the focused password field");
        assert!(!app.nexus.report_setup && app.nexus.report_token.is_empty());
    }
    fn matching_fixture() -> (
        crate::app::Detached,
        super::App,
        crossbeam_channel::Receiver<ConsoleCommand>,
    ) {
        use crate::profile_matching::Context;
        use crate::session_profiles::{Operation, Review, Slot};
        let (fixture, mut app, _, commands) = connection_fixture();
        let base = crate::state::AppSettings::default();
        let home = Review::new(Slot::Home, &base)
            .unwrap()
            .commit(&base, false, Operation::Save)
            .unwrap();
        let mut cfg = Review::new(Slot::Cloud, &home)
            .unwrap()
            .commit(&home, false, Operation::Save)
            .unwrap();
        cfg.bitrate_ceiling_kbps = 5000;
        cfg.profile_prompts = true;
        cfg.profile_bindings
            .toggle(Context::RemoteAc, Slot::Home)
            .unwrap();
        cfg.profile_bindings
            .toggle(Context::CloudAc, Slot::Cloud)
            .unwrap();
        *fixture.controllers.settings.write() = cfg.clone();
        app.settings_store = crate::settings::SettingsStore::in_memory(cfg);
        (fixture, app, commands)
    }
    fn matching_intent() -> crate::profile_matching::Intent {
        crate::profile_matching::Intent::Console {
            server_id: "A".into(),
            name: "Living Room".into(),
        }
    }

    #[test]
    fn profile_matching_cancel_has_no_connection_or_wake_side_effects() {
        use crate::profile_matching::Intent;
        use egui_kittest::kittest::Queryable;
        for intent in [
            matching_intent(),
            Intent::Wake("A".into()),
            Intent::Cloud(Box::new(nexus_proto::models::LibraryCard {
                title_id: "T1".into(),
                name: "Game".into(),
                ..Default::default()
            })),
        ] {
            let (fixture, mut app, commands) = matching_fixture();
            let ctx = egui::Context::default();
            assert!(app.prepare_profile_launch(&ctx, intent, Some(true)));
            let mut h = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1280.0, 720.0))
                .with_context_setup(crate::theme::apply)
                .build_ui(|ui| {
                    app.profile_launch_window(ui.ctx(), Some(true));
                    crate::ui::focus_nav::end_frame(ui.ctx());
                });
            h.run_steps(3);
            assert!(h.get_by_label("Cancel connection").is_focused());
            h.get_by_label("Saved requests");
            h.get_by_label("Show current requests").focus();
            h.run_steps(2);
            h.get_by_label("Show current requests").click_accesskit();
            h.run_steps(2);
            h.get_by_label("Current requests");
            h.get_by_label("Show saved requests").click_accesskit();
            h.run_steps(2);
            h.get_by_label("Saved requests");
            h.get_by_label("Cancel connection").click_accesskit();
            h.run_steps(2);
            drop(h);
            assert!(app.nexus.profile_launch.is_none());
            assert!(fixture.stream_commands.try_iter().next().is_none());
            assert!(commands.try_iter().next().is_none());
        }
    }
    #[test]
    fn profile_matching_apply_rechecks_power_saves_previous_and_starts_once() {
        use crate::session_profiles::{Slot, Values};
        let (fixture, mut app, _) = matching_fixture();
        let ctx = egui::Context::default();
        let before = fixture.controllers.settings.read().clone();
        assert!(app.prepare_profile_launch(&ctx, matching_intent(), Some(true)));
        app.finish_profile_launch(&ctx, true, Some(false));
        assert_eq!(*fixture.controllers.settings.read(), before);
        assert!(fixture.stream_commands.try_iter().next().is_none());
        assert!(app.nexus.profile_launch.as_ref().unwrap().error.is_some());
        app.finish_profile_launch(&ctx, true, Some(true));
        assert_eq!(fixture.controllers.settings.read().bitrate_ceiling_kbps, 0);
        assert_eq!(
            fixture
                .controllers
                .settings
                .read()
                .session_profiles
                .get(Slot::Previous),
            Some(Values::capture(&before).unwrap())
        );
        let sent: Vec<_> = fixture.stream_commands.try_iter().collect();
        assert_eq!(
            sent.iter()
                .filter(|c| matches!(c, StreamCommand::StartHomeStream { .. }))
                .count(),
            1
        );
        app.finish_profile_launch(&ctx, true, Some(true));
        assert!(fixture.stream_commands.try_iter().next().is_none());
        assert_eq!(
            app.settings_store.settings(),
            &*fixture.controllers.settings.read()
        );
    }
    #[test]
    fn observation_history_modal_isolates_launch_and_guide_and_cancels_on_auth_loss() {
        let (fixture, mut app, commands) = matching_fixture();
        let ctx = egui::Context::default();
        let mut cfg = fixture.controllers.settings.read().clone();
        cfg.intelligence_enabled = true;
        *fixture.controllers.settings.write() = cfg.clone();
        let mut stream = crate::state::StreamSnapshot {
            active: true,
            is_home: true,
            pipeline_stats_ready: true,
            lifecycle: nexus_proto::streaming_types::StreamLifecycleState::Connected,
            ..Default::default()
        };
        for second in 0..=30 {
            stream.video_frame_serial += 60;
            stream.decoded_available_serial += 60;
            app.nexus
                .observations
                .observe(f64::from(second), &stream, &cfg, Some(true));
        }
        app.nexus.observations.idle();
        app.dash_action(&ctx, DashAction::ReviewObservation(None));
        assert!(app.nexus.observation_review.is_some());
        app.nexus_nav(&ctx, NavAction::Guide);
        assert!(!app.nexus.guide_open);
        app.dash_action(&ctx, matching_intent().action());
        assert!(fixture.stream_commands.try_iter().next().is_none());
        assert!(commands.try_iter().next().is_none());
        fixture.set_auth_state(crate::state::AuthState::Unauthenticated);
        app.nexus_tick(&ctx);
        assert!(app.nexus.observation_review.is_none());
        assert!(app.nexus.observations.latest.is_some());
        fixture.stream.write().active = true;
        app.nexus_tick(&ctx);
        assert!(
            app.nexus.observations.latest.is_none(),
            "a failed/connecting new launch cannot relabel the previous unsaved result"
        );
    }

    fn prepare_adviser(app: &mut App) -> AppSettings {
        let mut cfg = app.controllers.settings.read().clone();
        cfg.intelligence_enabled = true;
        *app.controllers.settings.write() = cfg.clone();
        let mut stream = crate::state::StreamSnapshot {
            active: true,
            pipeline_stats_ready: true,
            lifecycle: nexus_proto::streaming_types::StreamLifecycleState::Connected,
            ..Default::default()
        };
        for second in 0..=30 {
            stream.video_frame_serial += 60;
            stream.decoded_available_serial += 60;
            stream.video_stats.nacks += 1;
            app.nexus
                .intelligence
                .observe(f64::from(second), &stream, &cfg, None);
        }
        app.nexus.intelligence.idle();
        assert!(app.nexus.intelligence.recommendation.is_some());
        cfg
    }
    #[test]
    fn adviser_atomic_apply_and_undo_preserve_restart_backup_and_failed_write_actions() {
        use crate::session_profiles::{Slot, Values};
        let (fixture, mut app, _) = matching_fixture();
        let ctx = egui::Context::default();
        let cfg = prepare_adviser(&mut app);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let blocker = dir.path().join("file");
        std::fs::write(&blocker, b"not a directory").unwrap();
        app.settings_store = crate::settings::SettingsStore::at(blocker.join("settings.json"));
        app.commit_adviser_change(&ctx, false);
        assert_eq!(*fixture.controllers.settings.read(), cfg);
        assert!(app.nexus.intelligence.recommendation.is_some());
        assert!(!app.nexus.intelligence.can_undo(&cfg));
        assert!(fixture.stream_commands.try_iter().next().is_none());
        app.settings_store = crate::settings::SettingsStore::at(path.clone());
        app.commit_adviser_change(&ctx, false);
        let applied = fixture.controllers.settings.read().clone();
        assert!(applied.adaptive_network);
        assert_eq!(
            applied.session_profiles.get(Slot::Previous),
            Some(Values::capture(&cfg).unwrap())
        );
        assert_eq!(crate::settings::load_from(&path), applied);
        assert!(app.nexus.intelligence.can_undo(&applied));
        let _ = fixture.stream_commands.try_iter().collect::<Vec<_>>();
        app.settings_store = crate::settings::SettingsStore::at(blocker.join("settings.json"));
        app.commit_adviser_change(&ctx, true);
        assert_eq!(*fixture.controllers.settings.read(), applied);
        assert!(app.nexus.intelligence.can_undo(&applied));
        assert!(fixture.stream_commands.try_iter().next().is_none());
        app.settings_store = crate::settings::SettingsStore::at(path.clone());
        app.commit_adviser_change(&ctx, true);
        let restored = fixture.controllers.settings.read().clone();
        assert_eq!(
            Values::capture(&restored).unwrap(),
            Values::capture(&cfg).unwrap()
        );
        assert_eq!(restored.session_profiles, applied.session_profiles);
        assert_eq!(crate::settings::load_from(&path), restored);
        assert!(!app.nexus.intelligence.can_undo(&restored));
    }
    #[test]
    fn adviser_rejects_active_wake_recovery_and_manual_overrides_without_consuming_advice() {
        for scenario in 0..4 {
            let (fixture, mut app, _) = matching_fixture();
            let ctx = egui::Context::default();
            let cfg = prepare_adviser(&mut app);
            match scenario {
                0 => fixture.stream.write().active = true,
                1 => {
                    let (handle, _, _) = ConsoleHandle::new(crate::consoles::ConsoleSnapshot {
                        waking: Some("fixture".into()),
                        ..Default::default()
                    });
                    app.nexus.consoles = handle;
                }
                2 => app.nexus.resume = Some((StreamCommand::StopStreaming, None)),
                _ => fixture.controllers.settings.write().deadzone = 0.3,
            }
            let before = fixture.controllers.settings.read().clone();
            app.commit_adviser_change(&ctx, false);
            assert_eq!(*fixture.controllers.settings.read(), before);
            assert!(app.nexus.intelligence.recommendation.is_some());
            assert!(!app.nexus.intelligence.can_undo(&before));
            assert!(fixture.stream_commands.try_iter().next().is_none());
            assert!(
                cfg.session_profiles
                    .get(crate::session_profiles::Slot::Previous)
                    .is_none()
            );
        }
    }
    #[test]
    fn adviser_new_connection_and_auth_loss_discard_old_advice_without_changing_tuning() {
        let (fixture, mut app, _) = matching_fixture();
        let ctx = egui::Context::default();
        let cfg = prepare_adviser(&mut app);
        fixture.set_auth_state(crate::state::AuthState::Unauthenticated);
        app.nexus_tick(&ctx);
        assert!(app.nexus.intelligence.recommendation.is_none());
        assert_eq!(*fixture.controllers.settings.read(), cfg);
        fixture.set_auth_state(crate::state::AuthState::Authenticated);
        prepare_adviser(&mut app);
        fixture.stream.write().active = true;
        app.nexus_tick(&ctx);
        assert!(app.nexus.intelligence.recommendation.is_none());
        assert_eq!(*fixture.controllers.settings.read(), cfg);
    }
    #[test]
    fn adviser_connection_start_during_persistence_keeps_runtime_and_disk_baseline() {
        let (fixture, mut app, _) = matching_fixture();
        let ctx = egui::Context::default();
        let cfg = prepare_adviser(&mut app);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let stream = fixture.stream.clone();
        app.settings_store = crate::settings::SettingsStore::at(path.clone());
        app.settings_store.save_probe = Some(std::sync::Arc::new(move || {
            stream.write().active = true;
        }));
        app.commit_adviser_change(&ctx, false);
        assert_eq!(*fixture.controllers.settings.read(), cfg);
        assert_eq!(crate::settings::load_from(&path), cfg);
        assert!(app.nexus.intelligence.recommendation.is_some());
        assert!(!app.nexus.intelligence.can_undo(&cfg));
        assert!(fixture.stream_commands.try_iter().next().is_none());
    }
    #[test]
    fn adviser_concurrent_manual_edit_restores_disk_without_publishing_staged_advice() {
        let (fixture, mut app, _) = matching_fixture();
        let ctx = egui::Context::default();
        prepare_adviser(&mut app);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let handle = fixture.controllers.settings.clone();
        app.settings_store = crate::settings::SettingsStore::at(path.clone());
        app.settings_store.save_probe = Some(std::sync::Arc::new(move || {
            handle
                .try_write()
                .expect("no settings lock spans persistence")
                .deadzone = 0.29;
        }));
        app.commit_adviser_change(&ctx, false);
        let actual = fixture.controllers.settings.read().clone();
        assert!(!actual.adaptive_network);
        assert_eq!(actual.deadzone, 0.29);
        assert_eq!(crate::settings::load_from(&path), actual);
        assert!(app.nexus.intelligence.recommendation.is_some());
        assert!(!app.nexus.intelligence.can_undo(&actual));
        assert!(fixture.stream_commands.try_iter().next().is_none());
    }

    #[test]
    fn profile_matching_current_override_keeps_tuning_and_wake_behavior() {
        let (fixture, mut app, commands) = matching_fixture();
        let ctx = egui::Context::default();
        let before = fixture.controllers.settings.read().clone();
        assert!(app.prepare_profile_launch(
            &ctx,
            crate::profile_matching::Intent::Wake("A".into()),
            Some(true)
        ));
        app.finish_profile_launch(&ctx, false, None);
        assert_eq!(*fixture.controllers.settings.read(), before);
        assert!(matches!(commands.try_recv().unwrap(),ConsoleCommand::Wake(id) if id=="A"));
        assert!(fixture.stream_commands.try_iter().next().is_none());
        assert_eq!(app.nexus.dashboard.pending_connect.as_deref(), Some("A"));
    }
    #[test]
    fn profile_matching_stale_restart_storage_busy_and_auth_failures_do_not_launch() {
        use crate::session_profiles::{Operation, Review, Slot};
        for scenario in 0..5 {
            let (fixture, mut app, commands) = matching_fixture();
            let ctx = egui::Context::default();
            if scenario == 1 {
                let mut saved = fixture.controllers.settings.read().clone();
                saved.present_mode = "fifo".into();
                saved.bitrate_ceiling_kbps = 0;
                let mut cfg = Review::new(Slot::Home, &saved)
                    .unwrap()
                    .commit(&saved, false, Operation::Save)
                    .unwrap();
                cfg.present_mode = "immediate".into();
                cfg.bitrate_ceiling_kbps = 5000;
                *fixture.controllers.settings.write() = cfg;
            }
            let directory = tempfile::tempdir().unwrap();
            if scenario == 2 {
                let file = directory.path().join("file");
                std::fs::write(&file, b"not a directory").unwrap();
                app.settings_store = crate::settings::SettingsStore::at(file.join("settings.json"));
            }
            assert!(app.prepare_profile_launch(&ctx, matching_intent(), Some(true)));
            if scenario == 0 {
                fixture.controllers.settings.write().deadzone = 0.27;
            }
            if scenario == 3 {
                fixture.stream.write().active = true;
            }
            if scenario == 4 {
                fixture.set_auth_state(crate::state::AuthState::Unauthenticated);
            }
            let before = fixture.controllers.settings.read().clone();
            app.finish_profile_launch(&ctx, true, Some(true));
            assert_eq!(*fixture.controllers.settings.read(), before);
            assert!(fixture.stream_commands.try_iter().next().is_none());
            assert!(commands.try_iter().next().is_none());
        }
    }
    #[test]
    fn profile_matching_repeated_launch_action_cannot_bypass_pending_choice() {
        let (fixture, mut app, commands) = matching_fixture();
        let ctx = egui::Context::default();
        assert!(app.prepare_profile_launch(&ctx, matching_intent(), Some(true)));
        app.dash_action(&ctx, DashAction::WakeAndConnect("A".into()));
        assert!(commands.try_iter().next().is_none());
        assert!(fixture.stream_commands.try_iter().next().is_none());
        assert!(app.nexus.profile_launch.is_some());
    }
    #[test]
    fn profile_matching_bindings_are_metadata_only_and_idle_guarded() {
        use crate::profile_matching::Context;
        use crate::session_profiles::{Review, Slot};
        let (fixture, mut app, _) = matching_fixture();
        let ctx = egui::Context::default();
        let before = fixture.controllers.settings.read().clone();
        let review = Review::new(Slot::Cloud, &before).unwrap();
        app.dash_action(
            &ctx,
            DashAction::BindProfile {
                review: Box::new(review),
                context: Context::CloudBattery,
            },
        );
        assert_eq!(
            fixture
                .controllers
                .settings
                .read()
                .profile_bindings
                .get(Context::CloudBattery),
            Some(Slot::Cloud)
        );
        assert_eq!(
            fixture.controllers.settings.read().bitrate_ceiling_kbps,
            before.bitrate_ceiling_kbps
        );
        assert!(fixture.stream_commands.try_iter().next().is_none());
        fixture.stream.write().active = true;
        app.dash_action(&ctx, DashAction::SetProfilePrompts(false));
        assert!(fixture.controllers.settings.read().profile_prompts);
    }
    #[test]
    fn profile_matching_auth_route_change_cancels_intent_before_sign_in_returns() {
        let (fixture, mut app, _) = matching_fixture();
        let ctx = egui::Context::default();
        assert!(app.prepare_profile_launch(&ctx, matching_intent(), Some(true)));
        fixture.set_auth_state(crate::state::AuthState::Unauthenticated);
        app.nexus_tick(&ctx);
        assert!(app.nexus.profile_launch.is_none());
        fixture.set_auth_state(crate::state::AuthState::Authenticated);
        app.nexus_tick(&ctx);
        assert!(app.nexus.profile_launch.is_none());
        assert!(!fixture.stream_commands.try_iter().any(|c| matches!(
            c,
            StreamCommand::StartHomeStream { .. } | StreamCommand::StartCloudStream { .. }
        )));
    }

    #[test]
    fn only_friends_who_were_offline_are_announced() {
        let row = |x: &str, tag: &str, p: &str| (x.to_owned(), tag.to_owned(), p.to_owned());
        let current = vec![
            row("1", "Ava", "Playing Forza Horizon 5"),
            row("2", "Mo", "Online"),
        ];
        assert!(
            super::came_online(None, &current).is_empty(),
            "first update is quiet"
        );
        let previous: std::collections::HashSet<String> = ["2".to_owned()].into();
        assert_eq!(
            super::came_online(Some(&previous), &current),
            ["Ava · Playing Forza Horizon 5"]
        );
        let previous: std::collections::HashSet<String> = std::collections::HashSet::new();
        assert_eq!(
            super::came_online(Some(&previous), &current)[1],
            "Mo is online"
        );
    }
}
