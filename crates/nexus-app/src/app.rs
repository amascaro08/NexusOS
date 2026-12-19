//! Port of qt/qml/Main.qml and the `AppController` glue of qt/src/app/AppController.{h,cpp}:
//! the `eframe::App`, screen routing, the window-level shortcut and the `--smoke`
//! self-check of qt/src/main.cpp.
//!
//! `Main.qml` was an `ApplicationWindow` with two `Loader`s: one switched on
//! `session.state` (`"authenticated"` → `LibraryView`, `"authenticating"` →
//! `DeviceCodeView`, `"unknown"` → a busy indicator, anything else → `SignInView`), the
//! other showed `StreamView` on top while `stream.active`. Both are [`App::show_in`] here;
//! the routing is the pure [`route_for`].
//!
//! What `AppController` and the QML did between the controllers also lives here, once per
//! frame, never blocking:
//!
//! * `playRequested(item)` → `stream.startCloudStream(titleId, name, heroImageUrl || artUrl)`
//!   ([`hero_image_for`]).
//! * The `authenticated` / `tokensChanged` signals ([`SessionEvent`]) are drained from the
//!   session controller's channel and handed to [`Services::handle_session_event`]
//!   (credentials + `library.refresh(true)`).
//! * `Shortcut { sequences: ["Ctrl+Shift+I", "Meta+Shift+I"] }` toggles the HUD. While the
//!   stream view is shown it consumes the shortcut itself; otherwise the shell does.
//! * The settings sheet (`ui::settings_sheet`) is opened from the top-bar gear or the
//!   account menu; a change is written to the shared
//!   `Controllers::settings`, sent to the stream host (`StreamCommand::ApplySettings`),
//!   applied to the API preferences and saved. Settings the controllers change themselves
//!   (`setHudEnabled` writes `hud/enabled`) are saved by the per-frame comparison in
//!   [`App::sync_settings`].
//!
//! The production graph is built by [`App::launch`] from the `eframe::CreationContext`
//! (the repaint callback needs the `egui::Context`); [`App::detached`] builds the same
//! shell on `Handle::detached` snapshots for the smoke run and the tests.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use anyhow::Context as _;
use crossbeam_channel::Receiver;
use egui::{Key, Ui, pos2, vec2};
use nexus_media::{AudioOutput, FrameMailbox};
use nexus_proto::models::LibraryCard;
use nexus_proto::streaming_types::StreamLifecycleState;
use parking_lot::RwLock;
use tokio::runtime::Handle as RuntimeHandle;

use crate::artwork::{ArtworkCache, ArtworkConfig, ReqwestFetcher};
use crate::library::LibraryController;
use crate::services::{APP_VERSION, Services};
use crate::session::{self, SessionEvent};
use crate::settings::SettingsStore;
use crate::state::{
    AppSettings, AuthState, Controllers, Handle, LibraryCommand, LibraryHandle, LibrarySnapshot,
    Repaint, SessionCommand, SessionHandle, SessionSnapshot, Shelf, StreamCommand, StreamHandle,
    StreamSnapshot, VideoSource,
};
use crate::stream::{HostTransport, StreamHost, StreamHostConfig, default_decoder_factory};
use crate::theme;
use crate::ui::device_code::DeviceCodeView;
use crate::ui::focus_nav;
use crate::ui::library_view::LibraryView;
use crate::ui::pad_nav::{self, NavAction};
use crate::ui::settings_sheet::SettingsSheet;
use crate::ui::signin::SignInView;
use crate::ui::stream_view::{GpuVideo, HUD_SHORTCUTS, StreamView};
use crate::ui::widgets::{ArtworkSource, NoArtwork};
use crate::user_data::{self, UserData, UserDataHandle, UserDataStore};

const LOG: &str = "App";

mod shell;

/// `ApplicationWindow.title`.
pub const WINDOW_TITLE: &str = "NexusOS";
/// `width: 1360; height: 900`.
pub const DEFAULT_WINDOW_SIZE: [f32; 2] = [1360.0, 900.0];
/// `minimumWidth: 900; minimumHeight: 560`.
pub const MIN_WINDOW_SIZE: [f32; 2] = [900.0, 560.0];
/// Reverse-DNS id for the window class / bundle.
pub const APP_ID: &str = "io.github.amascaro08.NexusOS";

/// The loading screen text (`loadingComponent`).
pub const LOADING_TEXT: &str = "Starting";
/// Title of the settings window.
pub const SETTINGS_TITLE: &str = "Settings";

/// Which component Main.qml's first `Loader` shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// `"unknown"`: the busy indicator with "Starting".
    Loading,
    /// `"authenticating"`: `DeviceCodeView`.
    DeviceCode,
    /// `"authenticated"`: `LibraryView`.
    Library,
    /// Everything else (`unauthenticated`, `error`): `SignInView`.
    SignIn,
}

/// The `switch (session.state)` of Main.qml.
pub fn route_for(state: AuthState) -> Route {
    match state {
        AuthState::Authenticated => Route::Library,
        AuthState::Authenticating => Route::DeviceCode,
        AuthState::Unknown => Route::Loading,
        AuthState::Unauthenticated | AuthState::Error => Route::SignIn,
    }
}

/// `item.heroImageUrl && item.heroImageUrl.length > 0 ? item.heroImageUrl : item.artUrl`.
pub fn hero_image_for(card: &LibraryCard) -> &str {
    if card.hero_image_url.is_empty() {
        &card.art_url
    } else {
        &card.hero_image_url
    }
}

/// `stream.startCloudStream(item.titleId, item.name, hero)` as a command.
pub fn play_command(card: &LibraryCard) -> StreamCommand {
    StreamCommand::StartCloudStream {
        title_id: card.title_id.clone(),
        title_name: card.name.clone(),
        hero_image: hero_image_for(card).to_owned(),
    }
}

// ----------------------------------------------------------------------------- app

/// The NexusOS window: Main.qml as an `eframe::App`.
pub struct App {
    controllers: Controllers,
    /// `None` on a detached shell (smoke run, tests).
    services: Option<Services>,
    session_events: Option<Receiver<SessionEvent>>,
    stream_host: Option<StreamHost>,
    artwork: Box<dyn ArtworkSource>,
    sign_in: SignInView,
    device_code: DeviceCodeView,
    library: LibraryView,
    stream_view: StreamView,
    settings_store: SettingsStore,
    settings_open: bool,
    settings_sheet: SettingsSheet,
    /// Samples the shared controller for UI navigation and the settings sheet's
    /// controller test; paused while a stream reads it. `None` without controllers
    /// (tests, the smoke run).
    pad_poller: Option<nexus_input::poller::GamepadPoller>,
    /// NexusOS: the controller, for the light rumble on A and B in menus.
    menu_pad: Option<nexus_input::native::SharedGamepad>,
    /// Running inside gamescope (Gaming Mode), where window focus isn't reported.
    in_gamescope: bool,
    /// Controller-to-keys translation for navigating the UI.
    pad_nav: pad_nav::PadNav,
    /// The controller's Menu button was pressed: toggle the settings sheet this frame.
    pad_menu: bool,
    /// Keeps macOS from opening Games/Arcade on the controller Home button mid-stream.
    system_gestures: nexus_input::system_gestures::SystemGestureGuard,
    /// `streamLoader.active` in the previous frame, to notice the view going away.
    stream_was_active: bool,
    /// NexusOS: the streamed title id and whether it lists native mouse and keyboard.
    mkb_title: (String, bool),
    /// The last settings save error, logged once.
    save_error_logged: bool,
    /// The route drawn last frame, to log screen changes once.
    last_route: Option<Route>,
    guest: bool,
    /// Favourites and play history (`user_data.json`; in memory when detached).
    user_data: UserDataStore,
    /// The title streaming right now and when its play time was last booked.
    playing: Option<(String, std::time::Instant)>,
    /// NexusOS: how the connected session is going (Home's connection light), and the
    /// console it is to, if any.
    session_meter: Option<(crate::living_home::SessionMeter, Option<String>)>,
    session_started: Option<std::time::Instant>,
    /// NexusOS: dashboard, guide, Remote Play, platform and RGB state.
    nexus: shell::NexusShell,
}

/// How often connected time is booked while a stream runs, so a crash loses little.
const PLAY_TIME_TICK: std::time::Duration = std::time::Duration::from_secs(30);

/// The menu taps (iOS: A 0.55 for 45 ms, B 0.3 for 30 ms).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuRumble {
    Select,
    Back,
}

impl MenuRumble {
    fn feel(self) -> (f32, u16) {
        match self {
            Self::Select => (0.55, 45),
            Self::Back => (0.3, 30),
        }
    }
}

impl App {
    /// Builds the production object graph (the `AppController` constructor plus
    /// `main.cpp`'s wiring) on eframe's context: controllers on `runtime`, the GPU video
    /// path on eframe's wgpu device when there is one, then `bootstrap()`.
    pub fn launch(
        cc: &eframe::CreationContext<'_>,
        runtime: RuntimeHandle,
        store: SettingsStore,
    ) -> anyhow::Result<Self> {
        let ctx = cc.egui_ctx.clone();
        theme::apply(&ctx);
        // NexusOS Gaming Mode session (no Steam): tell gamescope to show this window.
        if crate::gamescope_focus::wanted() {
            match crate::gamescope_focus::x11_window(cc) {
                Some(window) => crate::gamescope_focus::announce(window),
                None => {
                    tracing::warn!(target: LOG, "inside gamescope but the window is not X11; cannot announce focus")
                }
            }
        }
        // Gated: while a stream plays with nothing over it, only video frames redraw at
        // once (see `repaint_gate`).
        let repaint: Repaint = Arc::new(crate::repaint_gate::callback(ctx.clone()));

        let services = Services::new(runtime.clone()).context("cannot build the services")?;
        let settings = Arc::new(RwLock::new(store.settings().clone()));

        // SessionController.
        let (session, session_events) = session::spawn(&services, Arc::clone(&repaint));

        // LibraryController, on its own thread like the C++ ran it on the GUI thread's
        // event loop (network work goes to the runtime).
        let (library, library_snapshot, library_commands) = Handle::new(LibrarySnapshot::default());
        // Store text in the user's language (queued before the first refresh).
        library.send(LibraryCommand::SetLocale(settings.read().locale.clone()));
        library.send(LibraryCommand::SetLicensedOnly(
            settings.read().licensed_only,
        ));
        LibraryController::new(
            Arc::clone(&services.api),
            Some(Arc::clone(&services.catalog)),
            library_snapshot,
            library_commands,
            Arc::clone(&repaint),
            runtime.clone(),
        )
        .with_catalog_cache_dir(crate::library::default_catalog_cache_dir())
        .spawn()
        .context("cannot start the library controller")?;

        // StreamController and everything it owned.
        let transport = match &services.webrtc {
            Some(webrtc) => HostTransport::WebRtc(Arc::clone(webrtc)),
            None => HostTransport::Generic(Arc::clone(&services.transport)),
        };
        // The one controller: the stream reads it while a game runs, the UI otherwise.
        let gamepad = nexus_input::native::SharedGamepad::new();
        let host = StreamHost::spawn(
            StreamHostConfig {
                transport,
                auth: Some(Arc::clone(&services.auth)),
                api: Some(Arc::clone(&services.api)),
                home_api: Some(Arc::clone(&services.home_api)),
                settings: Arc::clone(&settings),
                repaint,
                decoder: default_decoder_factory(
                    settings.read().hardware_decode,
                    settings.read().zero_copy_video,
                ),
                audio: AudioOutput::new(),
                gamepad: crate::stream::shared_gamepad_factory(gamepad.clone()),
            },
            &runtime,
        )
        .context("cannot start the stream host")?;

        // ArtworkProvider.
        let fetcher = ReqwestFetcher::new().context("cannot build the artwork HTTP client")?;
        let artwork = ArtworkCache::new(
            ctx.clone(),
            runtime.clone(),
            Arc::new(fetcher),
            ArtworkConfig::default(),
        );

        let controllers = Controllers {
            session,
            library,
            stream: host.handle(),
            video: host.video(),
            settings,
            streaming_available: services.streaming_available,
            app_version: services.app_version.clone(),
        };

        let gpu = cc
            .wgpu_render_state
            .as_ref()
            .map(|render_state| GpuVideo::new(render_state, &controllers.settings.read()));
        if gpu.is_none() {
            tracing::warn!(target: LOG, "no wgpu render state; video uses the CPU image path");
        }

        let mut app = Self::assemble(controllers, Box::new(artwork), store, gpu);
        app.set_user_data(UserDataStore::open());
        app.nexus.attach(
            &services,
            Arc::new(crate::repaint_gate::callback(ctx.clone())),
            host.ambient(),
        );
        app.services = Some(services);
        app.session_events = Some(session_events);
        app.stream_host = Some(host);
        app.menu_pad = Some(gamepad.clone());
        match nexus_input::poller::GamepadPoller::spawn(
            gamepad,
            {
                let ctx = ctx.clone();
                move || ctx.request_repaint()
            },
            pad_nav::is_engaged,
        ) {
            Ok(poller) => {
                if std::env::var_os("NEXUSOS_SESSION").is_some() {
                    crate::session_escape::spawn(poller.sampler());
                }
                app.pad_poller = Some(poller)
            }
            Err(err) => {
                tracing::warn!(target: LOG, "no controller navigation: cannot start the poller: {err}");
            }
        }

        // `AppController::bootstrap` + the preferences half of `refreshPreferences`.
        if let Some(services) = &app.services {
            services.apply_preferences(&app.controllers.settings.read());
            services.bootstrap(&app.controllers.session);
        }
        tracing::info!(
            target: LOG,
            "NexusOS {} ready streamingAvailable={}",
            app.controllers.app_version,
            app.controllers.streaming_available
        );
        Ok(app)
    }

    /// The shell on handles without controllers (`Handle::detached`): the smoke run and
    /// the UI tests. The device-code view does not open a browser.
    pub fn detached(controllers: Controllers, store: SettingsStore) -> Self {
        let mut app = Self::assemble(controllers, Box::new(NoArtwork), store, None);
        app.device_code = DeviceCodeView::new().without_auto_open();
        app
    }

    fn assemble(
        controllers: Controllers,
        artwork: Box<dyn ArtworkSource>,
        store: SettingsStore,
        gpu: Option<GpuVideo>,
    ) -> Self {
        let stream_view = StreamView::new(
            controllers.stream.clone(),
            Arc::clone(&controllers.video),
            Arc::clone(&controllers.settings),
        )
        .with_gpu(gpu);
        let mut nexus = shell::NexusShell::detached();
        nexus.observations = crate::observation_history::Notebook::open(
            store.path().map(|p| p.with_file_name("observations.json")),
        );
        Self {
            controllers,
            services: None,
            session_events: None,
            stream_host: None,
            artwork,
            sign_in: SignInView::new(),
            device_code: DeviceCodeView::new(),
            library: LibraryView::new(),
            stream_view,
            settings_store: store,
            settings_open: false,
            settings_sheet: SettingsSheet::new(),
            pad_poller: None,
            menu_pad: None,
            in_gamescope: std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_some(),
            pad_nav: pad_nav::PadNav::new(),
            pad_menu: false,
            system_gestures: nexus_input::system_gestures::SystemGestureGuard::new(),
            stream_was_active: false,
            mkb_title: (String::new(), false),
            save_error_logged: false,
            last_route: None,
            guest: false,
            user_data: UserDataStore::in_memory(UserData::default()),
            playing: None,
            session_meter: None,
            session_started: None,
            nexus,
        }
    }

    /// Swaps the favourites/history store (the launch path opens the file).
    pub fn set_user_data(&mut self, store: UserDataStore) {
        self.library.set_user_data(store.handle());
        self.user_data = store;
    }

    pub fn user_data(&self) -> UserDataHandle {
        self.user_data.handle()
    }

    /// Books connected streaming time on the playing title and writes the store
    /// when anything changed.
    fn track_play(&mut self, now: std::time::Instant) {
        let (connected, title_id) = self.controllers.stream.with(|s| {
            (
                s.active && s.lifecycle == StreamLifecycleState::Connected,
                s.title_id.clone(),
            )
        });
        let handle = self.user_data.handle();
        match &mut self.playing {
            Some((title, since)) if connected && *title == title_id => {
                if now.duration_since(*since) >= PLAY_TIME_TICK {
                    handle
                        .write()
                        .add_play_time(title, now.duration_since(*since).as_secs());
                    *since = now;
                }
            }
            playing => {
                if let Some((title, since)) = playing.take() {
                    handle
                        .write()
                        .add_play_time(&title, now.duration_since(since).as_secs());
                }
                if connected && !title_id.is_empty() {
                    *playing = Some((title_id, now));
                }
            }
        }
        self.track_session_health(now);
        if let Err(err) = self.user_data.save_if_changed() {
            tracing::warn!(target: LOG, "cannot save user data: {err}");
        }
    }

    /// Measures each connected Xbox or cloud session (one reading a second) and keeps
    /// a summary per console or cloud and link kind, for Home's connection light.
    fn track_session_health(&mut self, now: std::time::Instant) {
        use crate::living_home::{Link, SessionMeter, Target, health_key};
        let (connected, target, stats) = self.controllers.stream.with(|s| {
            let target = match &s.last_start {
                Some(StreamCommand::StartHomeStream { server_id, .. }) if s.is_home => {
                    Some(Some(server_id.clone()))
                }
                _ if !s.is_home && !s.is_pc => Some(None),
                _ => None,
            };
            (
                s.active && s.lifecycle == StreamLifecycleState::Connected,
                target,
                s.stats.clone(),
            )
        });
        let started = *self.session_started.get_or_insert(now);
        let t = now.duration_since(started).as_secs_f64();
        if connected {
            if self.session_meter.is_none()
                && let Some(target) = target
            {
                let link = self
                    .nexus
                    .platform
                    .as_ref()
                    .map(|p| p.with(|s| Link::of(Some(s))))
                    .unwrap_or(Link::Unknown);
                let key = match &target {
                    Some(id) => health_key(Target::Console(id), link),
                    None => health_key(Target::Cloud, link),
                };
                if let Some(key) = key {
                    self.session_meter = Some((SessionMeter::new(key), target));
                }
            }
            if let Some((meter, _)) = &mut self.session_meter {
                meter.sample(
                    t,
                    stats.round_trip_time_ms,
                    stats.jitter_ms,
                    stats.packets_lost,
                    stats.frames_per_second,
                );
            }
        } else if let Some((meter, console)) = self.session_meter.take() {
            let at = crate::user_data::now_secs();
            let handle = self.user_data.handle();
            let mut user = handle.write();
            user.record_session_health(&meter.key, meter.finish(at));
            if let Some(id) = console {
                user.console_session_ended(&id, at);
            }
        }
    }

    /// Wires a `Services` and the session event channel into a detached shell (tests of
    /// the `wireSession` path without a real controller).
    pub fn attach_services(&mut self, services: Services, events: Receiver<SessionEvent>) {
        self.services = Some(services);
        self.session_events = Some(events);
    }

    /// Attaches the wgpu video path after construction (smoke run).
    pub fn attach_gpu(&mut self, render_state: &egui_wgpu::RenderState) {
        let settings = self.controllers.settings.read().clone();
        self.stream_view
            .set_gpu(Some(GpuVideo::new(render_state, &settings)));
    }

    pub fn controllers(&self) -> &Controllers {
        &self.controllers
    }

    pub fn settings_store(&self) -> &SettingsStore {
        &self.settings_store
    }

    /// Whether the settings window is open.
    pub fn settings_open(&self) -> bool {
        self.settings_open
    }

    /// Opens or closes the settings window (the sidebar gear does this on click).
    pub fn set_settings_open(&mut self, open: bool) {
        self.settings_open = open;
    }

    /// The route the shell draws this frame.
    pub fn route(&self) -> Route {
        if self.guest {
            Route::Library
        } else {
            route_for(self.controllers.session.with(|s| s.state))
        }
    }

    fn browse_offline(&mut self, ctx: &egui::Context) {
        self.guest = true;
        self.controllers.session.send(SessionCommand::CancelSignIn);
        self.nexus
            .dashboard
            .set_tab(ctx, crate::ui::nexus::Tab::Home);
        self.pad_nav.suspend();
        ctx.request_repaint();
    }

    /// `onPlayRequested`: starts the cloud stream of `card`.
    pub fn play(&self, card: &LibraryCard) {
        tracing::info!(target: LOG, "play requested titleId={} name={}", card.title_id, card.name);
        self.user_data
            .handle()
            .write()
            .record_launch(&card.title_id, user_data::now_secs());
        self.controllers.stream.send(play_command(card));
    }

    /// `wireSession`: drains the session controller's events.
    fn drain_session_events(&mut self) {
        let (Some(events), Some(services)) = (&self.session_events, &self.services) else {
            return;
        };
        while let Ok(event) = events.try_recv() {
            tracing::debug!(target: LOG, event = match &event {
                SessionEvent::TokensRestored(_) => "tokens restored",
                SessionEvent::Authenticated(_) => "authenticated",
                SessionEvent::SignedOut => "signed out",
            }, "session event");
            services.handle_session_event(&event, &self.controllers.library);
            match event {
                SessionEvent::Authenticated(tokens) => {
                    let owner = crate::smart_resume::account_binding(&tokens.web_token_uhs);
                    if self.nexus.resume_owner.is_some()
                        && self.nexus.resume_owner != owner
                        && self.controllers.stream.with(|s| s.active && !s.is_pc)
                    {
                        self.controllers.stream.send(StreamCommand::ReleaseAll);
                        self.controllers.stream.send(StreamCommand::StopStreaming);
                        self.nexus.smart_recorded = true;
                        self.nexus.resume = None;
                    }
                    self.nexus.resume_owner = owner;
                    self.nexus.resume_review = None;
                    self.nexus
                        .consoles
                        .send(crate::consoles::ConsoleCommand::Refresh);
                }
                SessionEvent::TokensRestored(_) => {
                    self.nexus.resume_owner = None;
                    self.nexus
                        .consoles
                        .send(crate::consoles::ConsoleCommand::Refresh);
                }
                SessionEvent::SignedOut => {
                    if self.controllers.stream.with(|s| s.active && !s.is_pc) {
                        self.controllers.stream.send(StreamCommand::ReleaseAll);
                        self.controllers.stream.send(StreamCommand::StopStreaming);
                        self.nexus.smart_recorded = true;
                    }
                    self.nexus.resume_owner = None;
                    self.nexus.resume_review = None;
                    self.nexus.resume = None;
                    self.nexus
                        .consoles
                        .send(crate::consoles::ConsoleCommand::Forget);
                    self.nexus.social.send(crate::social::SocialCommand::Forget);
                }
            }
        }
    }

    /// Saves the shared settings when anything changed them since the last save
    /// (`QSettings::sync` on every setter).
    ///
    /// The settings lock is shared with the stream host (`setHudEnabled` writes it), so
    /// the guard is held only for the clone and released before any disk I/O. `QSettings`
    /// also wrote synchronously on the GUI thread, but held no lock another thread took.
    fn sync_settings(&mut self) {
        let current = self.controllers.settings.read().clone();
        match self.settings_store.save_if_changed(&current) {
            Ok(_) => self.save_error_logged = false,
            Err(error) => {
                if !self.save_error_logged {
                    tracing::error!(target: LOG, "cannot save settings: {error}");
                    self.save_error_logged = true;
                }
            }
        }
    }

    /// A settings-panel change: publish it, re-apply the live settings
    /// (`StreamController::applySettings` / `refreshPreferences`) and save.
    fn apply_settings(&mut self, mut settings: AppSettings) {
        if self.controllers.stream.with(|stream| stream.active) {
            // Mode changes are launch-scoped even if a stale settings action arrives.
            settings.power_mode = self.controllers.settings.read().power_mode;
        }
        let (locale_changed, licensed_only_changed) = {
            let current = self.controllers.settings.read();
            // Which fields changed, for the log (diagnostic reports show what was toggled).
            let before = format!("{:#?}", *current);
            let after = format!("{settings:#?}");
            let changed: Vec<&str> = after
                .lines()
                .zip(before.lines())
                .filter(|(a, b)| a != b)
                .map(|(a, _)| a.trim().trim_end_matches(','))
                .collect();
            if !changed.is_empty() {
                tracing::info!(target: LOG, "settings changed: {}", changed.join("; "));
            }
            (
                current.locale != settings.locale,
                current.licensed_only != settings.licensed_only,
            )
        };
        *self.controllers.settings.write() = settings.clone();
        if locale_changed {
            self.controllers
                .library
                .send(LibraryCommand::SetLocale(settings.locale.clone()));
        }
        if licensed_only_changed {
            self.controllers
                .library
                .send(LibraryCommand::SetLicensedOnly(settings.licensed_only));
        }
        if let Some(services) = &self.services {
            services.apply_preferences(&settings);
        }
        self.controllers
            .stream
            .send(StreamCommand::ApplySettings(settings));
        self.sync_settings();
    }

    /// One frame of Main.qml inside `ui` (eframe's central panel, or a test harness).
    pub fn show_in(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.drain_session_events();
        self.sync_settings();
        self.track_play(std::time::Instant::now());

        self.nexus_tick(&ctx);
        self.poll_stream_requests(&ctx);

        // Loader { active: stream.active; sourceComponent: streamSurfaceComponent }.
        let stream_active = self.controllers.stream.with(|s| s.active);
        let video_visible = !self.nexus.minimised;
        self.artwork.defer_new_requests(
            video_visible
                && self
                    .controllers
                    .stream
                    .with(|s| s.connected() && s.video_frame_serial > 0),
        );
        if self
            .controllers
            .stream
            .with(|s| s.video_visible.unwrap_or(true))
            != video_visible
        {
            self.controllers
                .stream
                .send(StreamCommand::SetVideoVisible(video_visible));
        }
        self.system_gestures
            .update(stream_active, std::time::Instant::now());
        if stream_active && !self.nexus.minimised {
            self.stream_was_active = true;
            if !self.nexus.guide_open
                && !self.settings_open
                && !self.controllers.stream.with(|s| s.connected())
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
            {
                self.controllers.stream.send(StreamCommand::ReleaseAll);
                self.controllers.stream.send(StreamCommand::StopStreaming);
                self.pad_nav.suspend();
            }
            let title_id = self.controllers.stream.with(|s| s.title_id.clone());
            if title_id != self.mkb_title.0 {
                let supports = !title_id.is_empty()
                    && self.controllers.library.with(|l| {
                        l.all_items.iter().any(|card| {
                            card.title_id == title_id
                                && nexus_input::mkb::supports_native_mkb(
                                    &card.supported_input_types,
                                )
                        })
                    });
                self.mkb_title = (title_id, supports);
            }
            self.stream_view.set_title_supports_mkb(self.mkb_title.1);
            self.stream_view.show(ui, self.artwork.as_ref());
            if self.stream_view.take_guide_request() {
                self.set_guide(&ctx, true);
            }
            if self.nexus.guide_open {
                self.show_guide(ui);
            }
            if self.settings_open {
                self.settings_window(&ctx);
            }
            focus_nav::end_frame(&ctx);
            return;
        }
        if self.stream_was_active {
            self.stream_was_active = false;
            self.stream_view.reset();
        }

        // Shortcut { sequences: ["Ctrl+Shift+I", "Meta+Shift+I"] }.
        if ctx.input_mut(|i| HUD_SHORTCUTS.iter().any(|s| i.consume_shortcut(s))) {
            let hud = self.controllers.stream.with(|s| s.hud_enabled);
            self.controllers
                .stream
                .send(StreamCommand::SetHudEnabled(!hud));
        }

        let route = self.route();
        if self.last_route != Some(route) {
            tracing::info!(target: LOG, "screen {route:?}");
            self.last_route = Some(route);
        }
        match route {
            Route::Loading => {
                // Only a wait that is not the normal start-up gets a line of its own.
                let note = self.controllers.session.with(|s| {
                    (s.status_text == session::STATUS_WAITING_FOR_NETWORK)
                        .then(|| s.status_text.clone())
                });
                loading_screen(ui, note.as_deref());
                let rect = egui::Rect::from_center_size(
                    ui.max_rect().center() + vec2(0.0, 125.0),
                    vec2(360.0, 48.0),
                );
                let mut local = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                if crate::ui::kit::Button::new("Browse NexusOS offline")
                    .height(46.0)
                    .min_width(350.0)
                    .show(&mut local)
                    .clicked()
                {
                    self.browse_offline(&ctx);
                }
            }
            Route::SignIn => {
                if self.sign_in.show_with_offline(
                    ui,
                    &self.controllers.session,
                    self.controllers.streaming_available,
                ) {
                    self.browse_offline(&ctx);
                }
                self.sign_in_install_offer(ui, &ctx);
            }
            Route::DeviceCode => self.device_code.show(ui, &self.controllers.session),
            Route::Library => self.show_dashboard(ui),
        }
        if std::mem::take(&mut self.pad_menu)
            && route == Route::Library
            && self.nexus.resume_review.is_none()
        {
            self.settings_open = !self.settings_open;
        }
        if self.settings_open {
            self.settings_window(&ctx);
        }
        self.feed_controller_test();
        focus_nav::end_frame(&ctx);
    }

    /// First run from a downloaded AppImage: an Install button under the sign-in card, so
    /// nobody needs a terminal to keep NexusOS in the app menu and Game Mode.
    fn sign_in_install_offer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let status = self.nexus.installer.status();
        if !status.offer && status.result.is_none() && !status.busy {
            return;
        }
        let full = ui.max_rect();
        let rect = egui::Rect::from_center_size(
            egui::pos2(full.center().x, full.bottom() - 70.0),
            vec2(560.0_f32.min(full.width() - 32.0), 80.0),
        );
        let mut local = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        let text = match (&status.result, status.busy) {
            (_, true) => "Installing NexusOS…".to_owned(),
            (Some(Ok(_)), _) => "Installed. Open NexusOS from your app menu from now on.".to_owned(),
            (Some(Err(e)), _) => format!("Install didn't finish: {e}"),
            (None, false) => "Running from the download. Install NexusOS to keep it in your app menu and get updates.".to_owned(),
        };
        local.label(
            egui::RichText::new(text)
                .font(crate::theme::font(13.5))
                .color(crate::theme::TEXT_SECONDARY),
        );
        if status.offer && !status.busy {
            local.add_space(8.0);
            if crate::ui::kit::Button::new("Install NexusOS")
                .height(40.0)
                .min_width(260.0)
                .show(&mut local)
                .clicked()
            {
                let repaint = ctx.clone();
                self.nexus.installer.start(
                    false,
                    std::sync::Arc::new(move || repaint.request_repaint()),
                );
            }
        }
    }

    /// Hands the controller state to the sheet's controller test while it is on screen.
    fn feed_controller_test(&mut self) {
        if let Some(poller) = &self.pad_poller {
            let testing = self.settings_open && self.settings_sheet.wants_gamepad();
            poller.set_live(testing);
            if testing {
                self.settings_sheet.set_gamepad(poller.sample());
            }
        }
    }

    /// Moves focus for the keyboard's arrow keys with the same search the controller
    /// uses, instead of egui's own (which gets stuck between rows and lands on buttons
    /// nested in a tile). The handled key presses are removed from `raw_input`.
    pub fn keyboard_navigation(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        // NexusOS: F1 opens and closes the guide everywhere, in a stream too (it frees the
        // mouse there); Page Up and Page Down switch tabs like LB and RB.
        // Settings › Mouse & keyboard waiting for a key gets every key itself.
        if self.nexus.dashboard.mkb_listening() {
            return;
        }
        let mut actions = Vec::new();
        let in_stream = self.controllers.stream.with(|s| s.active)
            && !self.nexus.guide_open
            && !self.nexus.minimised;
        raw_input.events.retain(|event| {
            let egui::Event::Key {
                key,
                pressed,
                repeat,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            let action = match key {
                Key::F1 => NavAction::Guide,
                Key::PageUp if !in_stream => NavAction::PrevTab,
                Key::PageDown if !in_stream => NavAction::NextTab,
                _ => return true,
            };
            if modifiers.any() {
                return true;
            }
            if *pressed && !*repeat {
                actions.push(action);
            }
            false
        });
        for action in actions {
            let _ = self.nexus_nav(ctx, action);
        }
        // In a stream the arrow keys are the virtual controller's D-pad (unless the guide
        // or the dashboard is shown over it).
        if self.controllers.stream.with(|s| s.active)
            && !self.nexus.guide_open
            && !self.nexus.minimised
        {
            return;
        }
        let editing = ctx.text_edit_focused();
        raw_input.events.retain(|event| {
            let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            let direction = match key {
                _ if modifiers.any() => return true,
                Key::ArrowUp => focus_nav::Direction::Up,
                Key::ArrowDown => focus_nav::Direction::Down,
                // A text field moves its caret with these.
                Key::ArrowLeft | Key::ArrowRight if editing => return true,
                Key::ArrowLeft => focus_nav::Direction::Left,
                Key::ArrowRight => focus_nav::Direction::Right,
                _ => return true,
            };
            // A slider keeps Left and Right for its value.
            matches!(
                focus_nav::move_focus(ctx, direction),
                focus_nav::Move::Key(_)
            )
        });
    }

    fn stream_owns_controller(&self) -> bool {
        self.controllers.stream.with(|s| s.active && s.connected())
            && !self.nexus.guide_open
            && !self.nexus.minimised
    }

    /// A light tap on the controller's motors for A (firmer) and B (softer) in menus, as
    /// in the iOS app. Only called from menu navigation, which never runs while a game
    /// owns the controller.
    fn menu_rumble(&self, kind: MenuRumble) {
        let settings = self.controllers.settings.read();
        if !settings.menu_rumble || settings.vibration_intensity <= 0.0 {
            return;
        }
        let intensity = settings.vibration_intensity as f32;
        drop(settings);
        let Some(pad) = &self.menu_pad else {
            return;
        };
        let (strength, ms) = kind.feel();
        let report = nexus_proto::input::packet::VibrationReport {
            gamepad_index: 0,
            left_motor_percent: strength,
            right_motor_percent: strength,
            left_trigger_motor_percent: 0.0,
            right_trigger_motor_percent: 0.0,
            duration_ms: ms,
            delay_ms: 0,
            repeat_count: 0,
        };
        if let Err(err) = pad.set_vibration(&report, intensity) {
            tracing::debug!(target: LOG, "menu rumble unavailable: {err}");
        }
    }

    /// Translates the controller into the keys egui navigates with (see
    /// [`pad_nav`]). `raw_input` is the frame's input before egui sees it.
    pub fn controller_input(
        &mut self,
        ctx: &egui::Context,
        raw_input: &mut egui::RawInput,
        sample: &nexus_input::source::NativeGamepadSample,
    ) {
        // A stream reads the controller itself (unless the guide or the dashboard is on
        // top of it); an unfocused window must not react.
        let stream_owns_pad = self.stream_owns_controller();
        if stream_owns_pad
            || crate::local_game::status().captures_input()
            || !raw_input.focused
            || !sample.connected
        {
            self.pad_nav.suspend();
            return;
        }
        let now = raw_input.time.unwrap_or_else(|| ctx.input(|i| i.time));
        // On the controller test B is being tested, not closing the sheet.
        let testing = self.settings_open && self.settings_sheet.wants_gamepad();
        for action in self.pad_nav.update(&sample.state, now) {
            let key = match action {
                NavAction::Back if testing => continue,
                NavAction::Back => {
                    self.menu_rumble(MenuRumble::Back);
                    Key::Escape
                }
                NavAction::Menu => {
                    if self.nexus.resume_review.is_some() {
                        continue;
                    }
                    self.pad_menu = true;
                    continue;
                }
                NavAction::Accept => {
                    self.nexus.sounds.play(crate::sounds::Sound::Select);
                    self.menu_rumble(MenuRumble::Select);
                    Key::Enter
                }
                other @ (NavAction::X
                | NavAction::Y
                | NavAction::PrevTab
                | NavAction::NextTab
                | NavAction::View
                | NavAction::Guide
                | NavAction::QuickAccess
                | NavAction::Diagnostics
                | NavAction::MarkStutter) => match self.nexus_nav(ctx, other) {
                    Some(key) => key,
                    None => continue,
                },
                NavAction::Move(direction) => match focus_nav::move_focus(ctx, direction) {
                    focus_nav::Move::Key(key) => key,
                    focus_nav::Move::Handled => continue,
                },
            };
            raw_input.events.extend(pad_nav::key_tap(key));
        }
        if let Some(due) = self.pad_nav.repeat_due(now) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(due));
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut draft = self.controllers.settings.read().clone();
        let out = self.settings_sheet.show(
            ctx,
            &mut draft,
            &self.controllers.app_version,
            self.controllers.streaming_available,
        );
        if out.changed {
            self.apply_settings(draft);
        }
        if out.refresh {
            self.controllers
                .library
                .send(LibraryCommand::Refresh { force: true });
        }
        if out.sign_out {
            self.guest = false;
            self.controllers.session.send(SessionCommand::SignOut);
            self.settings_open = false;
        }
        if out.close {
            self.settings_open = false;
        }
    }

    /// App exit: stop the stream, tear the host down, release the webrtc bridge and
    /// save. Called by `eframe::App::on_exit`.
    pub fn shutdown(&mut self) {
        tracing::info!(target: LOG, "shutting down");
        self.finish_stutter_report();
        if let Some(reporter) = &self.nexus.reporter {
            reporter.pause_and_flush();
        }
        // Put InputPlumber's controller presentation back (if NexusOS changed it).
        // Restore in reverse order: the earliest guard holds the original targets.
        let guards: Vec<_> = self.nexus.ip_guard.lock().drain(..).collect();
        for guard in guards.into_iter().rev() {
            drop(guard);
        }
        self.controllers.stream.send(StreamCommand::StopStreaming);
        if let Some(host) = self.stream_host.take() {
            host.shutdown();
        }
        // Put the power profile and power limit back before the process exits.
        if let Some(platform) = self.nexus.platform.as_mut() {
            platform.finish(std::time::Duration::from_secs(3));
        }
        // Dropping the last transport handle stops its owned WebRTC worker.
        self.services = None;
        self.session_events = None;
        if let Some((title, since)) = self.playing.take() {
            self.user_data
                .handle()
                .write()
                .add_play_time(&title, since.elapsed().as_secs());
        }
        if let Err(err) = self.user_data.save_if_changed() {
            tracing::warn!(target: LOG, "cannot save user data: {err}");
        }
        self.sync_settings();
        if self.nexus.run_marked {
            crate::run_marker::finish();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        egui::Frame::new()
            .fill(theme::BACKGROUND)
            .show(ui, |ui| self.show_in(ui));
    }

    fn on_exit(&mut self) {
        self.shutdown();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        // Inside gamescope NexusOS is the only visible app, but without Steam nothing
        // gives its X11 window input focus, so it never reports "focused" and the
        // controller (gated on focus) would be ignored. Treat it as focused there.
        let local_game = crate::local_game::status().captures_input();
        if self.in_gamescope && !local_game {
            raw_input.focused = true;
            let id = raw_input.viewport_id;
            if let Some(v) = raw_input.viewports.get_mut(&id) {
                v.focused = Some(true);
            }
        }
        self.ally_keys(ctx, raw_input);
        self.keyboard_navigation(ctx, raw_input);
        if let Some(poller) = &self.pad_poller {
            poller.set_paused(self.stream_owns_controller());
            poller.set_quiet(local_game || !raw_input.focused);
            let sample = poller.sample();
            self.controller_input(ctx, raw_input, &sample);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let [r, g, b, _] = theme::BACKGROUND.to_normalized_gamma_f32();
        [r, g, b, 1.0]
    }
}

/// `loadingComponent`: a busy indicator with "Starting" 24 pt below the centre.
pub fn loading_screen(ui: &mut Ui, note: Option<&str>) {
    let full = ui.available_rect_before_wrap();
    ui.painter().rect_filled(full, 0.0, theme::BACKGROUND);
    let centre = full.center();
    let spinner = egui::Rect::from_center_size(centre, vec2(40.0, 40.0));
    ui.put(
        spinner,
        egui::Spinner::new().size(40.0).color(theme::ACCENT),
    );
    let text =
        egui::Rect::from_min_size(pos2(full.left(), centre.y + 24.0), vec2(full.width(), 24.0));
    ui.put(
        text,
        egui::Label::new(
            egui::RichText::new(LOADING_TEXT)
                .size(theme::FONT_BODY)
                .color(theme::TEXT_PRIMARY),
        ),
    );
    if let Some(note) = note {
        let line =
            egui::Rect::from_min_size(pos2(full.left(), centre.y + 52.0), vec2(full.width(), 22.0));
        ui.put(
            line,
            egui::Label::new(
                egui::RichText::new(note)
                    .size(theme::FONT_BODY - 2.0)
                    .color(theme::TEXT_SECONDARY),
            ),
        );
    }
}

// ----------------------------------------------------------------------------- detached

/// Snapshots and command inboxes of a controller-less shell: what `Handle::new` returns
/// for the three controllers, kept so a smoke run or a test can drive the screens.
pub struct Detached {
    pub controllers: Controllers,
    pub session: Arc<RwLock<SessionSnapshot>>,
    pub library: Arc<RwLock<LibrarySnapshot>>,
    pub stream: Arc<RwLock<StreamSnapshot>>,
    pub session_commands: Receiver<SessionCommand>,
    pub library_commands: Receiver<LibraryCommand>,
    pub stream_commands: Receiver<StreamCommand>,
    /// The writer half of the video mailbox (frames pushed here reach the stream view).
    pub video_writer: nexus_media::MailboxWriter,
}

impl Detached {
    pub fn new(settings: AppSettings) -> Self {
        let (session, session_snapshot, session_commands): (SessionHandle, _, _) =
            Handle::new(SessionSnapshot::default());
        let (library, library_snapshot, library_commands): (LibraryHandle, _, _) =
            Handle::new(LibrarySnapshot::default());
        let (stream, stream_snapshot, stream_commands): (StreamHandle, _, _) =
            Handle::new(StreamSnapshot::default());
        let (video_writer, reader) = FrameMailbox::open();
        let video: VideoSource = Arc::new(parking_lot::Mutex::new(reader));
        Self {
            controllers: Controllers {
                session,
                library,
                stream,
                video,
                settings: Arc::new(RwLock::new(settings)),
                streaming_available: true,
                app_version: APP_VERSION.to_owned(),
            },
            session: session_snapshot,
            library: library_snapshot,
            stream: stream_snapshot,
            session_commands,
            library_commands,
            stream_commands,
            video_writer,
        }
    }

    pub fn set_auth_state(&self, state: AuthState) {
        self.session.write().state = state;
    }
}

// ----------------------------------------------------------------------------- smoke

/// The application states exercised by the `--smoke` run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmokeScreen {
    /// `session.state == "unknown"`: the loading component.
    Loading,
    /// `SignInView`, idle.
    SignIn,
    /// `SignInView` with `lastError` and streaming unavailable text paths.
    SignInError,
    /// `DeviceCodeView` with a code.
    DeviceCode,
    /// `LibraryView` home with shelves, feature groups and tiles (`HomeShelvesView`,
    /// `GameShelves`, `GameTile`, `RemoteImage`, `FilterMenu`).
    Library,
    /// `LibraryView` plus the settings window.
    LibrarySettings,
    /// `StreamView` while connecting (hero placeholder, controls).
    StreamConnecting,
    /// `StreamView` connected with the HUD (`StreamHUD`) and a decoded frame.
    StreamConnected,
}

impl SmokeScreen {
    pub const ALL: [SmokeScreen; 8] = [
        SmokeScreen::Loading,
        SmokeScreen::SignIn,
        SmokeScreen::SignInError,
        SmokeScreen::DeviceCode,
        SmokeScreen::Library,
        SmokeScreen::LibrarySettings,
        SmokeScreen::StreamConnecting,
        SmokeScreen::StreamConnected,
    ];
}

/// Frames each screen is drawn for.
pub const SMOKE_FRAMES_PER_SCREEN: usize = 3;

/// A sample library for the smoke run: two shelves, a feature group, a few cards.
pub fn smoke_library() -> LibrarySnapshot {
    let card = |id: &str, name: &str| {
        LibraryCard {
        title_id: id.to_owned(),
        product_id: format!("P{id}"),
        name: name.to_owned(),
        short_description: "A sample title for the smoke run.".to_owned(),
        art_url: format!("https://example.invalid/{id}/art.png"),
        poster_image_url: format!("https://example.invalid/{id}/poster.png"),
        hero_image_url: format!("https://example.invalid/{id}/hero.png"),
        publisher_name: "RayLabs".to_owned(),
        is_in_mru: id == "T1",
        xbox_title_id: if id == "T2" {
            "2030093255".to_owned()
        } else {
            String::new()
        },
        categories: vec!["Racing & flying".to_owned(), "Sports".to_owned()],
        release_date: "2021-11-09".to_owned(),
        max_players: 12,
        gallery_image_urls: vec![
            format!("https://example.invalid/{id}/shot1.png"),
            format!("https://example.invalid/{id}/shot2.png"),
            format!("https://example.invalid/{id}/shot3.png"),
        ],
        description: "Explore vibrant open-world landscapes in a sample title used to check the game page layout with a longer description that wraps over several lines.".to_owned(),
        ..LibraryCard::default()
    }
    };
    let cards = vec![
        card("T1", "Halo Infinite"),
        card("T2", "Forza Horizon 5"),
        card("T3", "Sea of Thieves"),
        card("T4", "Starfield"),
    ];
    let shelves = vec![
        Shelf {
            id: crate::library::SHELF_MRU.to_owned(),
            title: crate::library::SHELF_MRU_TITLE.to_owned(),
            items: cards[..1].to_vec(),
        },
        Shelf {
            id: crate::library::SHELF_RECENTLY_ADDED.to_owned(),
            title: crate::library::SHELF_RECENTLY_ADDED_TITLE.to_owned(),
            items: cards.clone(),
        },
    ];
    let shelf_items = shelves
        .iter()
        .map(|s| (s.id.clone(), s.items.clone()))
        .collect();
    LibrarySnapshot {
        items: cards.clone(),
        all_items: cards,
        shelves,
        shelf_items,
        feature_groups: vec![crate::state::FeatureGroup {
            id: "play-together".to_owned(),
            title: crate::library::GROUP_PLAY_TOGETHER.to_owned(),
            count: 2,
            features: vec!["Online co-op".to_owned(), "Cross-platform".to_owned()],
        }],
        status_text: "4 games".to_owned(),
        ..LibrarySnapshot::default()
    }
}

/// Drives one detached [`App`] through every [`SmokeScreen`], counting panics.
pub struct SmokeRunner {
    app: App,
    fixture: Detached,
    screens: Vec<SmokeScreen>,
    index: usize,
    frame: usize,
    failures: Vec<String>,
    /// Test hook: a screen that panics instead of drawing.
    #[cfg(test)]
    panic_on: Option<SmokeScreen>,
}

impl SmokeRunner {
    pub fn new() -> Self {
        let fixture = Detached::new(AppSettings::default());
        let app = App::detached(
            fixture.controllers.clone(),
            SettingsStore::in_memory(AppSettings::default()),
        );
        Self {
            app,
            fixture,
            screens: SmokeScreen::ALL.to_vec(),
            index: 0,
            frame: 0,
            failures: Vec::new(),
            #[cfg(test)]
            panic_on: None,
        }
    }

    pub fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    pub fn finished(&self) -> bool {
        self.index >= self.screens.len()
    }

    pub fn failures(&self) -> &[String] {
        &self.failures
    }

    /// The screen being drawn, `None` once finished.
    pub fn current(&self) -> Option<SmokeScreen> {
        self.screens.get(self.index).copied()
    }

    /// Puts the snapshots into the state `screen` needs.
    fn enter(&mut self, screen: SmokeScreen) {
        {
            let mut session = self.fixture.session.write();
            *session = SessionSnapshot::default();
            session.state = match screen {
                SmokeScreen::Loading => AuthState::Unknown,
                SmokeScreen::SignIn => AuthState::Unauthenticated,
                SmokeScreen::SignInError => AuthState::Error,
                SmokeScreen::DeviceCode => AuthState::Authenticating,
                _ => AuthState::Authenticated,
            };
            match screen {
                SmokeScreen::SignInError => {
                    session.last_error = "Token refresh failed (smoke)".to_owned();
                }
                SmokeScreen::DeviceCode => {
                    session.user_code = "ABCD-EFGH".to_owned();
                    session.verification_uri = "https://microsoft.com/link".to_owned();
                    session.sign_in_url = "https://microsoft.com/link?otc=ABCDEFGH".to_owned();
                    session.status_text = "Waiting for you to finish signing in".to_owned();
                    session.is_busy = true;
                }
                _ => {}
            }
        }
        *self.fixture.library.write() = match screen {
            SmokeScreen::Library | SmokeScreen::LibrarySettings => smoke_library(),
            _ => LibrarySnapshot::default(),
        };
        {
            let mut stream = self.fixture.stream.write();
            *stream = StreamSnapshot::default();
            match screen {
                SmokeScreen::StreamConnecting => {
                    stream.active = true;
                    stream.lifecycle = StreamLifecycleState::ConnectingWebRTC;
                    stream.status_text = "Connecting".to_owned();
                    stream.title_id = "T1".to_owned();
                    stream.title_name = "Halo Infinite".to_owned();
                    stream.hero_image = "https://example.invalid/T1/hero.png".to_owned();
                }
                SmokeScreen::StreamConnected => {
                    stream.active = true;
                    stream.lifecycle = StreamLifecycleState::Connected;
                    stream.status_text = "Connected".to_owned();
                    stream.title_id = "T1".to_owned();
                    stream.title_name = "Halo Infinite".to_owned();
                    stream.hud_enabled = true;
                    stream.native_video = true;
                    stream.video_frame_serial = 1;
                    stream.stats.negotiated_width = 1920;
                    stream.stats.negotiated_height = 1080;
                    stream.stats.frames_per_second = 60.0;
                    stream.stats.bitrate_kbps = 18_000;
                    stream.stats.round_trip_time_ms = 23.0;
                    stream.stats.has_latency = true;
                    stream.controller_connected = true;
                    stream.controller_name = "Smoke Controller".to_owned();
                    stream.decode_ms_avg = 4.2;
                    stream.decode_ms_max = 7.9;
                    stream.jitter_ms_avg = 1.9;
                    stream.jitter_ms_max = 12.0;
                    stream.present_ms = 18.0;
                }
                _ => {}
            }
        }
        if screen == SmokeScreen::StreamConnected {
            self.fixture.video_writer.submit(smoke_frame(64, 36));
        }
        self.app
            .set_settings_open(screen == SmokeScreen::LibrarySettings);
    }

    /// Draws one frame. A panic inside a screen is caught, recorded and the run moves
    /// on to the next screen.
    pub fn step(&mut self, ui: &mut Ui) {
        let Some(screen) = self.current() else {
            return;
        };
        if self.frame == 0 {
            self.enter(screen);
        }
        let app = &mut self.app;
        #[cfg(test)]
        let panic_on = self.panic_on;
        let result = catch_unwind(AssertUnwindSafe(|| {
            #[cfg(test)]
            if panic_on == Some(screen) {
                panic!("injected smoke panic");
            }
            app.show_in(ui)
        }));
        if let Err(payload) = result {
            let message = panic_message(payload.as_ref());
            tracing::error!(target: LOG, "smoke: {screen:?} panicked: {message}");
            self.failures.push(format!("{screen:?}: {message}"));
            self.frame = 0;
            self.index += 1;
        } else {
            self.frame += 1;
            if self.frame >= SMOKE_FRAMES_PER_SCREEN {
                tracing::info!(target: LOG, "smoke: {screen:?} ok");
                self.frame = 0;
                self.index += 1;
            }
        }
        ui.ctx().request_repaint();
    }
}

impl Default for SmokeRunner {
    fn default() -> Self {
        Self::new()
    }
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_owned()
    }
}

/// A grey NV12 frame for the connected smoke screen.
fn smoke_frame(width: u32, height: u32) -> nexus_media::Frame {
    use std::time::Instant;
    let now = Instant::now();
    let uv_w = width.div_ceil(2);
    let uv_h = height.div_ceil(2);
    nexus_media::Frame {
        source: None,
        buf: nexus_media::NativeBuffer::Nv12Cpu {
            y: vec![0x80; (width * height) as usize],
            uv: vec![0x80; (uv_w * uv_h * 2) as usize],
            y_stride: width as usize,
            uv_stride: (uv_w * 2) as usize,
        },
        width,
        height,
        color: nexus_media::ColorInfo::default(),
        t_received: now,
        t_submitted: now,
        t_decoded: now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::signin::sign_in_button_text;
    use crate::ui::stream_view::SURFACE_LABEL;
    use egui::{Key, Modifiers};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use nexus_input::source::NativeGamepadSample;
    use nexus_webrtc::null::NullTransport;
    use nexus_xbox::token_store::MemoryTokenStore;
    use nexus_xbox::transport::FakeTransport;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn harness<'a>(app: &'a mut App) -> Harness<'a> {
        Harness::builder()
            .with_size(vec2(1360.0, 900.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui(move |ui| app.show_in(ui))
    }

    fn detached(state: AuthState) -> (Detached, App) {
        let fixture = Detached::new(AppSettings::default());
        fixture.set_auth_state(state);
        let app = App::detached(
            fixture.controllers.clone(),
            SettingsStore::in_memory(AppSettings::default()),
        );
        (fixture, app)
    }

    #[test]
    fn continue_playing_is_account_bound_reviewed_and_controller_accessible() {
        let (fixture, mut app) = detached(AuthState::Authenticated);
        fixture.controllers.settings.write().smart_resume = true;
        let owner = crate::smart_resume::account_binding("owner").unwrap();
        let record = crate::smart_resume::Record::connected(
            &StreamCommand::StartHomeStream {
                server_id: "A".into(),
                console_name: "Living Room".into(),
            },
            Some(&owner),
            &AppSettings::default(),
        )
        .unwrap();
        app.nexus.smart = Some(crate::smart_resume::Service::fixture(record));
        app.nexus.resume_owner = Some(owner);
        let (handle, consoles, _) = Handle::new(crate::consoles::ConsoleSnapshot {
            loaded_once: true,
            consoles: vec![crate::consoles::ConsoleEntry {
                server_id: "A".into(),
                name: "Living Room".into(),
                remote_play: true,
                power_state: "On".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        app.nexus.consoles = handle;
        let mut h = harness(&mut app);
        h.run_steps(3);
        assert!(fixture.stream_commands.try_recv().is_err());
        h.get_by_label("Continue: Living Room").click_accesskit();
        h.run_steps(3);
        h.get_by_label("Cancel continuation");
        h.get_by_label("Connect using current settings");
        assert!(crate::ui::focus_nav::unreachable_by_controller(&h).is_empty());
        h.key_press(Key::Escape);
        h.run_steps(3);
        drop(h);
        assert!(app.nexus.resume_review.is_none());
        let mut h = harness(&mut app);
        h.run_steps(3);
        h.get_by_label("Continue: Living Room").click_accesskit();
        h.run_steps(3);
        // Availability changing after review opens prevents an obsolete launch.
        consoles.write().consoles.clear();
        h.run_steps(3);
        assert!(fixture.stream_commands.try_recv().is_err());
        h.get_by_label("The remembered Xbox is unavailable. Refresh or choose another console.");
        drop(h);
        app.nexus.resume_owner = crate::smart_resume::account_binding("other");
        let mut h = harness(&mut app);
        h.run_steps(3);
        assert!(h.query_by_label("Continue: Living Room").is_none());
        drop(h);
        assert!(app.nexus.resume_review.is_none());
    }
    #[test]
    fn continuation_launches_only_after_confirmation_and_failed_restore_does_not_launch() {
        for failed_write in [false, true] {
            let (fixture, mut app) = detached(AuthState::Authenticated);
            fixture.controllers.settings.write().smart_resume = true;
            let owner = crate::smart_resume::account_binding("owner").unwrap();
            let saved = AppSettings {
                resolution_profile: "720p".into(),
                ..Default::default()
            };
            let record = crate::smart_resume::Record::connected(
                &StreamCommand::StartHomeStream {
                    server_id: "A".into(),
                    console_name: "Xbox".into(),
                },
                Some(&owner),
                &saved,
            )
            .unwrap();
            app.nexus.smart = Some(crate::smart_resume::Service::fixture(record));
            app.nexus.resume_owner = Some(owner);
            let (consoles, _, _) = Handle::new(crate::consoles::ConsoleSnapshot {
                loaded_once: true,
                consoles: vec![crate::consoles::ConsoleEntry {
                    server_id: "A".into(),
                    name: "Xbox".into(),
                    remote_play: true,
                    power_state: "On".into(),
                    ..Default::default()
                }],
                ..Default::default()
            });
            app.nexus.consoles = consoles;
            let dir = tempfile::tempdir().unwrap();
            if failed_write {
                let blocker = dir.path().join("file");
                fs::write(&blocker, b"blocker").unwrap();
                app.settings_store = SettingsStore::at(blocker.join("settings.json"));
            }
            let mut h = harness(&mut app);
            h.run_steps(3);
            assert!(fixture.stream_commands.try_recv().is_err());
            h.get_by_label("Continue: Xbox").click_accesskit();
            h.run_steps(3);
            h.get_by_label(if failed_write {
                "Restore saved setup and connect"
            } else {
                "Connect using current settings"
            })
            .click_accesskit();
            h.run_steps(3);
            let commands: Vec<_> = fixture.stream_commands.try_iter().collect();
            assert_eq!(
                commands.iter().any(
                    |c| matches!(c,StreamCommand::StartHomeStream{server_id,..} if server_id=="A")
                ),
                !failed_write
            );
            assert_eq!(
                fixture.controllers.settings.read().resolution_profile,
                "1080p"
            );
        }
    }
    #[test]
    fn static_dashboard_does_not_request_hero_images() {
        struct Count(std::sync::Arc<AtomicU64>);
        impl ArtworkSource for Count {
            fn request(
                &self,
                _: &[String],
                kind: crate::artwork::ArtworkKind,
                _: u32,
            ) -> crate::ui::widgets::ArtworkState {
                if kind == crate::artwork::ArtworkKind::Hero {
                    self.0.fetch_add(1, Ordering::Relaxed);
                }
                crate::ui::widgets::ArtworkState::Failed
            }
        }
        let (fixture, mut app) = detached(AuthState::Authenticated);
        let library = smoke_library();
        let card = library.all_items[0].clone();
        *fixture.library.write() = library;
        fixture.controllers.settings.write().dashboard_artwork = false;
        let count = Arc::new(AtomicU64::new(0));
        app.artwork = Box::new(Count(count.clone()));
        app.nexus.dashboard.note_selected(&card);
        let mut h = harness(&mut app);
        h.run_steps(4);
        assert_eq!(count.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn accessibility_controls_scale_and_remain_reachable_with_reduced_motion() {
        let (fixture, mut app) = detached(AuthState::Authenticated);
        app.nexus.dashboard.open_settings_section(
            &egui::Context::default(),
            crate::ui::nexus::screens::SettingsSection::Accessibility,
        );
        let mut h = harness(&mut app);
        h.run_steps(3);
        h.get_by_label("Reduced interface motion").click_accesskit();
        h.run_steps(3);
        h.get_by_label("UI size: Largest").click_accesskit();
        h.run_steps(4);
        assert!(fixture.controllers.settings.read().reduced_motion);
        assert_eq!(fixture.controllers.settings.read().ui_scale_percent, 120);
        assert!(crate::ui::focus_nav::unreachable_by_controller(&h).is_empty());
        h.get_by_label("Dynamic dashboard artwork")
            .click_accesskit();
        h.run_steps(3);
        assert!(!fixture.controllers.settings.read().dashboard_artwork);
    }

    #[test]
    fn capture_preview_delete_review_and_notifications_are_controller_accessible() {
        use crate::ui::nexus::screens::SettingsSection;
        use crate::ui::nexus::{DashNav, Tab};
        let (fixture, mut app) = detached(AuthState::Authenticated);
        let id = "NexusOS-20261205-120000-000000000.png".to_owned();
        app.nexus.captures = crate::captures::Service::fixture(crate::captures::Snapshot {
            loaded: true,
            entries: Arc::new(vec![crate::captures::Entry {
                id: id.clone(),
                bytes: 4096,
            }]),
            preview: Some((
                id.clone(),
                Arc::new(egui::ColorImage::filled([2, 2], egui::Color32::GREEN)),
            )),
            ..Default::default()
        });
        let ctx = egui::Context::default();
        app.nexus
            .dashboard
            .open_settings_section(&ctx, SettingsSection::Captures);
        let mut h = harness(&mut app);
        h.run_steps(3);
        h.get_by_label(&format!("{id} · 0.0 MiB")).click_accesskit();
        h.run_steps(3);
        h.get_by_label("Review deletion").click_accesskit();
        h.run_steps(3);
        h.get_by_label("Keep screenshot");
        assert!(crate::ui::focus_nav::unreachable_by_controller(&h).is_empty());
        drop(h);
        app.nexus.dashboard.on_nav(&ctx, DashNav::Back);
        let mut h = harness(&mut app);
        h.run_steps(3);
        h.get_by_label("Back to gallery");
        assert!(h.query_by_label("Delete screenshot permanently").is_none());
        drop(h);
        app.nexus.dashboard.on_nav(&ctx, DashNav::Back);
        app.nexus.dashboard.on_nav(&ctx, DashNav::Back);
        assert_eq!(app.nexus.dashboard.tab(), Tab::Settings);
        assert!(app.nexus.dashboard.settings_section.is_none());
        app.nexus
            .dashboard
            .open_settings_section(&ctx, SettingsSection::Notifications);
        let mut h = harness(&mut app);
        h.run_steps(3);
        h.get_by_label("Do Not Disturb").click_accesskit();
        h.run_steps(3);
        assert!(fixture.controllers.settings.read().notification_dnd);
        assert!(crate::ui::focus_nav::unreachable_by_controller(&h).is_empty());
    }

    #[test]
    fn mouse_and_keyboard_settings_change_a_key_and_reset() {
        use crate::ui::nexus::screens::SettingsSection;
        let (fixture, mut app) = detached(AuthState::Authenticated);
        let ctx = egui::Context::default();
        app.nexus
            .dashboard
            .open_settings_section(&ctx, SettingsSection::MouseKeyboard);
        let mut h = harness(&mut app);
        h.run_steps(3);
        h.get_by_label("Always as a controller").click_accesskit();
        h.run_steps(2);
        assert_eq!(fixture.controllers.settings.read().mkb_mode, "controller");
        assert!(crate::ui::focus_nav::unreachable_by_controller(&h).is_empty());

        h.get_by_label("Look up").click_accesskit();
        h.run_steps(2);
        h.get_by_label("Waiting for a key");
        h.key_press(egui::Key::J);
        h.run_steps(3);
        assert!(h.query_by_label("Waiting for a key").is_none());
        assert_eq!(
            fixture
                .controllers
                .settings
                .read()
                .key_map
                .get("J")
                .map(String::as_str),
            Some("right-stick-up")
        );
        // F1 can't be taken: it cancels.
        h.get_by_label("Look down").click_accesskit();
        h.run_steps(2);
        h.key_press(egui::Key::F1);
        h.run_steps(3);
        assert!(h.query_by_label("Waiting for a key").is_none());
        assert!(
            !fixture
                .controllers
                .settings
                .read()
                .key_map
                .contains_key("F1")
        );

        h.get_by_label("Reset keys to default").click_accesskit();
        h.run_steps(3);
        assert!(fixture.controllers.settings.read().key_map.is_empty());
        assert!(h.query_by_label("Reset keys to default").is_none());
    }

    #[test]
    fn pc_library_opt_in_and_back_are_available_without_microsoft_login() {
        use crate::ui::nexus::{DashNav, Tab};
        let (fixture, mut app) = detached(AuthState::Unauthenticated);
        let ctx = egui::Context::default();
        app.browse_offline(&ctx);
        app.nexus.dashboard.set_tab(&ctx, Tab::Library);
        let mut h = harness(&mut app);
        h.run_steps(2);
        h.get_by_label("PC streaming (experimental)")
            .click_accesskit();
        h.run_steps(2);
        h.get_by_label("Enable native PC streaming")
            .click_accesskit();
        h.run_steps(2);
        assert!(fixture.controllers.settings.read().pc_streaming_enabled);
        assert!(h.query_by_label("Pair with PC").is_some());
        drop(h);
        app.nexus.dashboard.on_nav(&ctx, DashNav::Back);
        assert!(!app.nexus.dashboard.pc_open());
        assert!(
            app.nexus.pc.is_none(),
            "detached UI must not start disk/network workers"
        );
        assert!(
            fixture
                .stream_commands
                .try_iter()
                .all(|c| !matches!(c, StreamCommand::StartPcStream { .. }))
        );
    }

    #[test]
    fn pc_pairing_pin_and_host_details_are_absent_from_exported_diagnostics() {
        let (_, mut app) = detached(AuthState::Unauthenticated);
        app.nexus.pc = Some(crate::pc_hosts::Service::fixture(
            crate::pc_hosts::Snapshot {
                busy: true,
                pin: Some("secret-pairing-pin".into()),
                hosts: vec![crate::pc_hosts::Host {
                    id: "a".repeat(32),
                    name: "private-machine-name".into(),
                    address: "192.0.2.222".into(),
                    preferences: Default::default(),
                }],
                ..Default::default()
            },
        ));
        let report = app.diagnostics_report().render();
        for private in ["secret-pairing-pin", "private-machine-name", "192.0.2.222"] {
            assert!(!report.contains(private));
        }
    }

    #[test]
    fn pc_nested_back_closes_only_the_current_review_and_requests_cancellation() {
        use crate::ui::nexus::{DashNav, Tab};
        let (_, mut app) = detached(AuthState::Unauthenticated);
        let ctx = egui::Context::default();
        app.nexus.dashboard.set_tab(&ctx, Tab::Library);
        app.nexus.dashboard.pc_panel = true;
        app.nexus.dashboard.pc_edit = Some("a".repeat(32));
        app.nexus.dashboard.pc_forget = Some("a".repeat(32));
        app.nexus.dashboard.on_nav(&ctx, DashNav::Back);
        assert!(app.nexus.dashboard.pc_forget.is_none());
        assert!(app.nexus.dashboard.pc_edit.is_some());
        assert!(app.nexus.dashboard.take_pc_cancel());
        app.nexus.dashboard.on_nav(&ctx, DashNav::Back);
        assert!(app.nexus.dashboard.pc_edit.is_none());
        assert!(app.nexus.dashboard.pc_open());
        app.nexus.dashboard.pc_add = true;
        app.nexus.dashboard.on_nav(&ctx, DashNav::Back);
        assert!(!app.nexus.dashboard.pc_add);
        assert!(app.nexus.dashboard.pc_open());
        app.nexus.dashboard.on_nav(&ctx, DashNav::Back);
        assert!(!app.nexus.dashboard.pc_open());
    }

    fn drain<T>(rx: &Receiver<T>) -> Vec<T> {
        rx.try_iter().collect()
    }

    fn temp_path(name: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("xcloud-rs-app-{}-{n}-{name}", std::process::id()))
    }

    #[test]
    fn play_records_the_launch_and_connected_time() {
        let (fixture, mut app) = detached(AuthState::Authenticated);
        let card = LibraryCard {
            title_id: "T9".into(),
            name: "Forza".into(),
            ..LibraryCard::default()
        };
        app.play(&card);
        let user = app.user_data();
        assert_eq!(user.read().history[0].title_id, "T9");
        assert_eq!(user.read().history[0].sessions, 1);

        let t0 = std::time::Instant::now();
        {
            let mut stream = fixture.stream.write();
            stream.active = true;
            stream.lifecycle = StreamLifecycleState::Connected;
            stream.title_id = "T9".into();
        }
        app.track_play(t0);
        app.track_play(t0 + std::time::Duration::from_secs(40));
        assert_eq!(user.read().history[0].seconds_played, 40);
        fixture.stream.write().active = false;
        app.track_play(t0 + std::time::Duration::from_secs(55));
        assert_eq!(user.read().history[0].seconds_played, 55);
        assert!(app.playing.is_none());
    }

    fn pad_sample(buttons: nexus_proto::input::models::GamepadButtons) -> NativeGamepadSample {
        NativeGamepadSample {
            connected: true,
            name: "Test Pad".into(),
            state: nexus_proto::input::gamepad::RawGamepadState {
                buttons,
                ..Default::default()
            },
        }
    }

    fn pressed_keys(raw: &egui::RawInput) -> Vec<Key> {
        raw.events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Key {
                    key, pressed: true, ..
                } => Some(*key),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn controller_input_becomes_navigation_keys() {
        use nexus_proto::input::models::GamepadButtons as B;
        let (fixture, mut app) = detached(AuthState::Authenticated);
        let ctx = egui::Context::default();
        let mut at = 0.0;
        let mut feed = |app: &mut App, sample: &NativeGamepadSample, focused: bool| {
            at += 1.0;
            let mut raw = egui::RawInput {
                focused,
                time: Some(at),
                ..Default::default()
            };
            app.controller_input(&ctx, &mut raw, sample);
            pressed_keys(&raw)
        };
        let rest = pad_sample(B::NONE);

        // Directions move focus directly; they are not keys.
        assert!(feed(&mut app, &pad_sample(B::DPAD_DOWN), true).is_empty());
        assert!(feed(&mut app, &rest, true).is_empty());
        assert_eq!(feed(&mut app, &pad_sample(B::A), true), [Key::Enter]);
        assert_eq!(feed(&mut app, &pad_sample(B::B), true), [Key::Escape]);
        assert!(feed(&mut app, &rest, true).is_empty());
        assert!(feed(&mut app, &pad_sample(B::MENU), true).is_empty());
        assert!(app.pad_menu, "Menu asks for the settings sheet");
        feed(&mut app, &rest, true);

        // On the controller test B is under test and must not close the sheet.
        app.set_settings_open(true);
        app.settings_sheet
            .set_category(crate::ui::settings_sheet::Category::Controller);
        assert!(feed(&mut app, &pad_sample(B::B), true).is_empty());
        app.set_settings_open(false);
        feed(&mut app, &rest, true);

        // A window in the background and a running stream leave the controller alone,
        // and a button still held afterwards is not replayed.
        assert!(feed(&mut app, &pad_sample(B::A), false).is_empty());
        assert!(feed(&mut app, &pad_sample(B::A), true).is_empty());
        feed(&mut app, &rest, true);
        {
            let mut stream = fixture.stream.write();
            stream.active = true;
            stream.lifecycle = StreamLifecycleState::Connected;
        }
        assert!(feed(&mut app, &pad_sample(B::A), true).is_empty());
    }

    #[test]
    fn controller_back_cancels_connecting_and_failed_streams_without_game_input() {
        use nexus_proto::input::models::GamepadButtons as B;
        for lifecycle in [
            StreamLifecycleState::Provisioning,
            StreamLifecycleState::ConnectingWebRTC,
            StreamLifecycleState::Failed,
        ] {
            let (fixture, app) = detached(AuthState::Authenticated);
            {
                let mut stream = fixture.stream.write();
                stream.active = true;
                stream.lifecycle = lifecycle;
            }
            let mut h = Harness::builder()
                .with_size(egui::vec2(1280.0, 800.0))
                .with_context_setup(theme::apply)
                .build_ui_state(|ui, app: &mut App| app.show_in(ui), app);
            h.run_steps(2);
            drain(&fixture.stream_commands);
            for buttons in [B::NONE, B::B] {
                let ctx = h.ctx.clone();
                let mut raw = std::mem::take(h.input_mut());
                h.state_mut()
                    .controller_input(&ctx, &mut raw, &pad_sample(buttons));
                *h.input_mut() = raw;
                h.run_steps(2);
            }
            let commands = drain(&fixture.stream_commands);
            assert_eq!(
                commands
                    .iter()
                    .filter(|c| matches!(c, StreamCommand::StopStreaming))
                    .count(),
                1
            );
            assert!(
                !commands
                    .iter()
                    .any(|c| matches!(c, StreamCommand::SetKey { name, .. } if name == "b"))
            );
        }
    }

    #[test]
    fn the_controller_opens_navigates_and_closes_settings() {
        use nexus_proto::input::models::GamepadButtons as B;
        let (_fixture, app) = detached(AuthState::Authenticated);
        let mut h = Harness::builder()
            .with_size(egui::vec2(1280.0, 860.0))
            .with_context_setup(theme::apply)
            .build_ui_state(|ui, app: &mut App| app.show_in(ui), app);
        let press = |h: &mut Harness<'_, App>, buttons: B| {
            for buttons in [buttons, B::NONE] {
                let ctx = h.ctx.clone();
                let mut raw = std::mem::take(h.input_mut());
                h.state_mut()
                    .controller_input(&ctx, &mut raw, &pad_sample(buttons));
                *h.input_mut() = raw;
                h.run_steps(2);
            }
        };
        h.run_steps(2);
        press(&mut h, B::MENU);
        assert!(h.state().settings_open(), "Menu opens the settings sheet");

        // The first direction focuses a widget of the sheet, not the scrim around it.
        press(&mut h, B::DPAD_DOWN);
        let first = h.ctx.memory(|m| m.focused()).expect("something is focused");
        press(&mut h, B::DPAD_DOWN);
        let second = h.ctx.memory(|m| m.focused()).expect("focus moved on");
        assert_ne!(first, second);
        press(&mut h, B::A);
        assert!(
            h.state().settings_open(),
            "A never closes the sheet by itself"
        );

        press(&mut h, B::B);
        assert!(!h.state().settings_open(), "B closes the settings sheet");
    }

    #[test]
    fn arrow_keys_move_focus_like_the_controller() {
        let (fixture, app) = detached(AuthState::Authenticated);
        let mut h = Harness::builder()
            .with_size(egui::vec2(1280.0, 860.0))
            .with_context_setup(theme::apply)
            .build_ui_state(|ui, app: &mut App| app.show_in(ui), app);
        h.state_mut().set_settings_open(true);
        h.run_steps(2);
        // Feeds a key press through the shell's input hook; returns whether the key
        // was left for egui.
        let press = |h: &mut Harness<'_, App>, key: Key, modifiers: Modifiers| {
            let ctx = h.ctx.clone();
            let mut raw = std::mem::take(h.input_mut());
            raw.events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            });
            h.state_mut().keyboard_navigation(&ctx, &mut raw);
            let kept = !pressed_keys(&raw).is_empty();
            raw.events.clear();
            *h.input_mut() = raw;
            h.run_steps(2);
            kept
        };
        let focused = |h: &Harness<'_, App>| h.ctx.memory(|m| m.focused());

        assert!(!press(&mut h, Key::ArrowDown, Modifiers::NONE), "handled");
        let first = focused(&h).expect("the first press focuses a widget");
        assert!(!press(&mut h, Key::ArrowDown, Modifiers::NONE));
        let second = focused(&h).expect("focus moved on");
        assert_ne!(first, second);
        assert!(!press(&mut h, Key::ArrowUp, Modifiers::NONE));
        assert_eq!(focused(&h), Some(first), "and back");

        // Shortcuts and other keys are not navigation.
        assert!(press(&mut h, Key::ArrowDown, Modifiers::COMMAND));
        assert!(press(&mut h, Key::Tab, Modifiers::NONE));
        // In a stream the arrow keys belong to the virtual controller.
        fixture.stream.write().active = true;
        assert!(press(&mut h, Key::ArrowDown, Modifiers::NONE));
    }

    /// Every widget that takes keyboard focus must also be a controller target, or a
    /// controller user cannot reach it. A new focusable widget fails here until it calls
    /// `focus_nav::register`.
    #[test]
    fn every_focusable_widget_is_reachable_by_controller() {
        use crate::ui::settings_sheet::Category;
        let screens: Vec<(&str, AuthState, Option<Category>)> = [
            ("sign in", AuthState::Unauthenticated, None),
            ("device code", AuthState::Authenticating, None),
            ("library", AuthState::Authenticated, None),
        ]
        .into_iter()
        .chain(
            Category::ALL
                .into_iter()
                .map(|c| (c.title(), AuthState::Authenticated, Some(c))),
        )
        .collect();
        for (name, state, category) in screens {
            let (_fixture, mut app) = detached(state);
            if let Some(category) = category {
                app.set_settings_open(true);
                app.settings_sheet.set_category(category);
            }
            let mut h = harness(&mut app);
            h.run_steps(3);
            let missing = focus_nav::unreachable_by_controller(&h);
            assert!(missing.is_empty(), "{name}: not registered: {missing:#?}");
        }
    }

    #[test]
    fn offline_browsing_preserves_credentials_and_survives_late_account_results() {
        let (fixture, mut app) = detached(AuthState::Authenticating);
        app.browse_offline(&egui::Context::default());
        assert_eq!(app.route(), Route::Library);
        assert_eq!(
            drain(&fixture.session_commands),
            [SessionCommand::CancelSignIn]
        );
        fixture.set_auth_state(AuthState::Authenticated);
        assert_eq!(app.route(), Route::Library);
        assert!(
            app.guest,
            "late account restoration cannot exit the offline choice"
        );
        fixture.set_auth_state(AuthState::Error);
        assert_eq!(app.route(), Route::Library);
        app.guest = false;
        assert_eq!(app.route(), Route::SignIn);
    }

    #[test]
    fn routes_follow_main_qml() {
        assert_eq!(route_for(AuthState::Unknown), Route::Loading);
        assert_eq!(route_for(AuthState::Authenticating), Route::DeviceCode);
        assert_eq!(route_for(AuthState::Authenticated), Route::Library);
        assert_eq!(route_for(AuthState::Unauthenticated), Route::SignIn);
        assert_eq!(route_for(AuthState::Error), Route::SignIn);
    }

    #[test]
    fn hero_falls_back_to_art_url() {
        let mut card = LibraryCard {
            title_id: "T1".into(),
            name: "Halo".into(),
            art_url: "art".into(),
            hero_image_url: "hero".into(),
            ..LibraryCard::default()
        };
        assert_eq!(hero_image_for(&card), "hero");
        card.hero_image_url.clear();
        assert_eq!(hero_image_for(&card), "art");
        assert_eq!(
            play_command(&card),
            StreamCommand::StartCloudStream {
                title_id: "T1".into(),
                title_name: "Halo".into(),
                hero_image: "art".into(),
            }
        );
    }

    #[test]
    fn unknown_state_shows_loading() {
        let (_fixture, mut app) = detached(AuthState::Unknown);
        let mut h = harness(&mut app);
        h.run_steps(2);
        h.get_by_label(LOADING_TEXT);
    }

    #[test]
    fn unauthenticated_and_error_show_sign_in() {
        for state in [AuthState::Unauthenticated, AuthState::Error] {
            let (fixture, mut app) = detached(state);
            let mut h = harness(&mut app);
            h.run_steps(2);
            let text = sign_in_button_text(&fixture.session.read());
            h.get_by_label(text);
        }
    }

    #[test]
    fn authenticating_shows_device_code() {
        let (fixture, mut app) = detached(AuthState::Authenticating);
        fixture.session.write().user_code = "ABCD-EFGH".into();
        let mut h = harness(&mut app);
        h.run_steps(2);
        h.get_by_label("ABCD-EFGH");
    }

    #[test]
    fn authenticated_shows_library_with_gear() {
        let (fixture, mut app) = detached(AuthState::Authenticated);
        *fixture.library.write() = smoke_library();
        let mut h = harness(&mut app);
        h.run_steps(2);
        h.get_by_label("Home");
        // NexusOS: Settings is a dashboard tab; the advanced sheet opens from it.
        h.get_all_by_label("Settings")
            .next()
            .expect("settings tab")
            .click();
        h.run_steps(2);
        h.get_by_label("Streaming").click();
        h.run_steps(2);
        // The Streaming category scrolls and the row can sit below the visible area, so
        // activate it through accessibility (as a screen reader or controller would)
        // rather than a pointer click at its position.
        h.get_by_label("Advanced streaming & controller settings")
            .click_accesskit();
        h.run_steps(2);
        drop(h);
        assert!(app.settings_open());
    }

    #[test]
    fn settings_categories_are_reachable_and_back_returns_to_hub() {
        use crate::ui::nexus::screens::SettingsSection;
        use crate::ui::nexus::{DashNav, Tab};
        for section in SettingsSection::ALL {
            let (_fixture, mut app) = detached(AuthState::Authenticated);
            app.nexus
                .dashboard
                .set_tab(&egui::Context::default(), Tab::Settings);
            let mut h = harness(&mut app);
            h.run_steps(3);
            h.get_by_label(section.title()).focus();
            h.run_steps(2);
            h.get_by_label(section.title()).click_accesskit();
            h.run_steps(3);
            h.get_by_label("All settings");
            assert!(
                focus_nav::unreachable_by_controller(&h).is_empty(),
                "{section:?}"
            );
            h.get_by_label("All settings").click();
            h.run_steps(3);
            assert!(
                h.get_by_label(section.title()).is_focused(),
                "return to {section:?}"
            );
            h.get_by_label(section.title()).click_accesskit();
            h.run_steps(3);
            drop(h);
            assert_eq!(app.nexus.dashboard.settings_section, Some(section));
            app.nexus
                .dashboard
                .on_nav(&egui::Context::default(), DashNav::Back);
            assert_eq!(app.nexus.dashboard.tab(), Tab::Settings);
            assert!(app.nexus.dashboard.settings_section.is_none());
            let mut h = harness(&mut app);
            h.run_steps(2);
            h.get_by_label("Network");
            h.get_by_label("Controller");
        }
    }

    /// Battery: an idle dashboard must stop redrawing (no immediate repaint loop) on every
    /// tab. Delayed repaints (a clock tick, a pending job) are fine.
    #[test]
    fn idle_dashboard_stops_redrawing() {
        use crate::ui::nexus::Tab;
        let (_fixture, app) = detached(AuthState::Authenticated);
        let mut h = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .with_context_setup(theme::apply)
            .with_max_steps(90)
            .build_ui_state(|ui, app: &mut App| app.show_in(ui), app);
        h.run_steps(3);
        for tab in Tab::ALL {
            let ctx = h.ctx.clone();
            h.state_mut().nexus.dashboard.set_tab(&ctx, tab);
            if let Err(e) = h.try_run() {
                panic!("{tab:?} keeps redrawing while idle: {e}");
            }
        }
    }

    #[test]
    fn social_tab_is_reachable_and_back_leaves_achievements() {
        use crate::ui::nexus::{DashNav, Tab};
        use nexus_xbox::social::{Friend, TitleProgress};
        let (_fixture, mut app) = detached(AuthState::Authenticated);
        let (social, snap, rx) =
            crate::state::Handle::new(crate::social::SocialSnapshot::default());
        *snap.write() = crate::social::SocialSnapshot {
            friends: vec![
                Friend {
                    gamertag: "AvaRacer".into(),
                    online: true,
                    presence_text: "Playing Forza Horizon 5".into(),
                    ..Friend::default()
                },
                Friend {
                    gamertag: "Kestrel".into(),
                    ..Friend::default()
                },
            ],
            friends_loaded: true,
            titles: vec![TitleProgress {
                title_id: "2030093255".into(),
                name: "Forza Horizon 5".into(),
                total_achievements: 160,
                ..TitleProgress::default()
            }],
            titles_loaded: true,
            ..Default::default()
        };
        app.nexus.social = social;
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Social);
        {
            let mut h = harness(&mut app);
            h.run_steps(3);
            h.get_by_label("AvaRacer");
            h.get_by_label("Kestrel");
            assert!(focus_nav::unreachable_by_controller(&h).is_empty());
            h.get_by_label("Forza Horizon 5").click_accesskit();
            h.run_steps(3);
            h.get_by_label("Back to Social");
            assert!(focus_nav::unreachable_by_controller(&h).is_empty());
        }
        assert_eq!(
            app.nexus.dashboard.achievements_title.as_deref(),
            Some("2030093255")
        );
        // Opening the screens asked the controller (rate-limited) for data.
        let asked: Vec<crate::social::SocialCommand> = rx.try_iter().collect();
        assert!(asked.contains(&crate::social::SocialCommand::Friends { force: false }));
        app.nexus
            .dashboard
            .on_nav(&egui::Context::default(), DashNav::Back);
        assert!(app.nexus.dashboard.achievements_title.is_none());
        assert_eq!(app.nexus.dashboard.tab(), Tab::Social);
    }

    #[test]
    fn controller_b_returns_from_game_details_and_preserves_search() {
        use crate::ui::nexus::{DashNav, Tab};
        use nexus_proto::input::models::GamepadButtons as B;
        let (fixture, mut app) = detached(AuthState::Authenticated);
        *fixture.library.write() = smoke_library();
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Cloud);
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui_state(|ui, app: &mut App| app.show_in(ui), app);
        let back = |h: &mut Harness<'_, App>| {
            for buttons in [B::NONE, B::B, B::NONE] {
                let ctx = h.ctx.clone();
                let mut raw = std::mem::take(h.input_mut());
                h.state_mut()
                    .controller_input(&ctx, &mut raw, &pad_sample(buttons));
                *h.input_mut() = raw;
                h.run_steps(2);
            }
        };
        h.run_steps(3);
        h.get_all_by_label("Forza Horizon 5")
            .next()
            .unwrap()
            .focus();
        h.run_steps(2);
        h.get_all_by_label("Forza Horizon 5")
            .next()
            .unwrap()
            .click_accesskit();
        h.run_steps(3);
        h.get_by_label("Play with Cloud Gaming");
        // A catalogue refresh may reorder games while details is open. Back must
        // return to the same title rather than the old position's replacement.
        {
            let mut library = fixture.library.write();
            library.all_items.reverse();
            for cards in library.shelf_items.values_mut() {
                cards.reverse();
            }
        }
        back(&mut h);
        assert_eq!(h.state().nexus.dashboard.tab(), Tab::Cloud);
        assert!(h.query_by_label("Play with Cloud Gaming").is_none());
        assert!(
            h.get_all_by_label("Forza Horizon 5")
                .any(|n| n.is_focused())
        );
        let ctx = h.ctx.clone();
        h.state_mut().nexus.dashboard.on_nav(&ctx, DashNav::Search);
        h.run_steps(2);
        h.input_mut().events.push(egui::Event::Text("Halo".into()));
        h.run_steps(3);
        assert!(
            h.query_by_label("Cloud Gaming").is_none(),
            "hidden navigation is not focusable behind Search"
        );
        h.get_by_label("Halo Infinite").focus();
        h.run_steps(2);
        h.get_by_label("Halo Infinite").click_accesskit();
        h.run_steps(3);
        h.get_by_label("Play with Cloud Gaming");
        back(&mut h);
        assert!(h.state().nexus.dashboard.overlay_open());
        assert!(
            h.get_by_label("Halo Infinite").is_focused(),
            "query and selected result survive Back"
        );
        assert!(h.query_by_label("Forza Horizon 5").is_none());
        let ctx = h.ctx.clone();
        h.state_mut().set_guide(&ctx, true);
        h.run_steps(3);
        for _ in 0..4 {
            focus_nav::move_focus(&h.ctx, focus_nav::Direction::Up);
            h.run_steps(2);
            let focused = h.ctx.memory(|m| m.focused()).unwrap();
            assert_eq!(
                h.ctx.read_response(focused).unwrap().layer_id.order,
                egui::Order::Foreground,
                "D-pad must stay in the guide, not hidden Search controls"
            );
        }
        h.state_mut().set_settings_open(true);
        h.run_steps(3);
        back(&mut h);
        assert!(!h.state().settings_open());
        assert!(
            h.state().nexus.guide_open,
            "Back from advanced settings must preserve the guide underneath"
        );
        back(&mut h);
        assert!(!h.state().nexus.guide_open);
        assert!(
            h.state().nexus.dashboard.overlay_open(),
            "Back closes only the top guide"
        );
        back(&mut h);
        assert!(!h.state().nexus.dashboard.overlay_open());
        assert_eq!(
            h.state().nexus.dashboard.tab(),
            Tab::Cloud,
            "one Back closes only Search"
        );
    }

    #[test]
    fn dpad_keeps_focused_rows_visible_on_home_and_cloud() {
        use crate::ui::nexus::Tab;
        for tab in [Tab::Home, Tab::Cloud] {
            let (fixture, mut app) = detached(AuthState::Authenticated);
            *fixture.library.write() = smoke_library();
            app.user_data().write().toggle_favorite("T2");
            app.nexus.dashboard.set_tab(&egui::Context::default(), tab);
            let mut h = Harness::builder()
                .with_size(vec2(1280.0, 720.0))
                .with_context_setup(theme::apply)
                .allow_missing_glyphs()
                .build_ui(|ui| app.show_in(ui));
            h.run_steps(3);
            for _ in 0..7 {
                focus_nav::move_focus(&h.ctx, focus_nav::Direction::Down);
                h.run_steps(30);
                let id = h.ctx.memory(|m| m.focused()).unwrap();
                let rect = h.ctx.read_response(id).unwrap().rect;
                assert!(
                    rect.top() >= 80.0 && rect.bottom() <= 675.0,
                    "{tab:?}: D-pad focused an offscreen game/row: {rect:?}"
                );
            }
        }
    }

    #[test]
    fn empty_browsing_offers_recovery_and_library_filter_reset() {
        use crate::ui::nexus::Tab;
        let (fixture, mut app) = detached(AuthState::Authenticated);
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Cloud);
        fixture.library.write().last_error = "offline".into();
        let mut h = harness(&mut app);
        h.run_steps(3);
        h.get_by_label("Try again").click();
        h.run_steps(2);
        assert!(
            drain(&fixture.library_commands)
                .iter()
                .any(|c| matches!(c, LibraryCommand::Refresh { force: true }))
        );
        h.get_by_label("Network settings").click();
        h.run_steps(2);
        h.get_by_label("All settings");
        drop(h);
        assert_eq!(
            app.nexus.dashboard.settings_section,
            Some(crate::ui::nexus::screens::SettingsSection::Network)
        );
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Library);
        app.nexus.dashboard.library_filter =
            crate::ui::nexus::screens::LibraryFilterKind::Favourites;
        let mut h = harness(&mut app);
        h.run_steps(3);
        h.get_by_label("Show full library").click();
        h.run_steps(2);
        drop(h);
        assert_eq!(
            app.nexus.dashboard.library_filter,
            crate::ui::nexus::screens::LibraryFilterKind::All
        );
    }

    #[test]
    fn route_switches_when_the_session_changes() {
        let (fixture, mut app) = detached(AuthState::Unknown);
        let mut h = harness(&mut app);
        h.run_steps(1);
        h.get_by_label(LOADING_TEXT);
        fixture.set_auth_state(AuthState::Unauthenticated);
        h.run_steps(1);
        assert!(h.query_by_label(LOADING_TEXT).is_none());
        h.get_by_label("Sign in with Microsoft");
        fixture.set_auth_state(AuthState::Authenticated);
        h.run_steps(1);
        h.get_by_label("Home");
    }

    #[test]
    fn stream_view_overlays_while_active_and_resets_after() {
        let (fixture, mut app) = detached(AuthState::Authenticated);
        {
            let mut stream = fixture.stream.write();
            stream.active = true;
            stream.lifecycle = StreamLifecycleState::ConnectingWebRTC;
            stream.title_name = "Halo".into();
        }
        let mut h = harness(&mut app);
        h.run_steps(2);
        h.get_by_label(SURFACE_LABEL);
        assert!(h.query_by_label("Home").is_none(), "library hidden");

        fixture.stream.write().active = false;
        h.run_steps(2);
        assert!(h.query_by_label(SURFACE_LABEL).is_none());
        h.get_by_label("Home");
    }

    #[test]
    fn play_sends_start_cloud_stream() {
        let (fixture, app) = detached(AuthState::Authenticated);
        let card = LibraryCard {
            title_id: "T2".into(),
            name: "Forza".into(),
            art_url: "art".into(),
            ..LibraryCard::default()
        };
        app.play(&card);
        assert_eq!(
            drain(&fixture.stream_commands),
            [StreamCommand::StartCloudStream {
                title_id: "T2".into(),
                title_name: "Forza".into(),
                hero_image: "art".into(),
            }]
        );
    }

    #[test]
    fn hud_shortcut_toggles_without_a_stream() {
        let (fixture, mut app) = detached(AuthState::Unauthenticated);
        let mut h = harness(&mut app);
        h.run_steps(1);
        h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::I);
        h.run_steps(1);
        assert_eq!(
            drain(&fixture.stream_commands),
            [StreamCommand::SetHudEnabled(true)]
        );
        fixture.stream.write().hud_enabled = true;
        h.key_press_modifiers(Modifiers::CTRL | Modifiers::SHIFT, Key::I);
        h.run_steps(1);
        assert_eq!(
            drain(&fixture.stream_commands),
            [StreamCommand::SetHudEnabled(false)]
        );
    }

    #[test]
    fn observation_history_controller_review_save_delete_and_back() {
        use crate::ui::nexus::{Tab, screens::SettingsSection};
        use nexus_proto::input::models::GamepadButtons as B;
        let (fixture, mut app) = detached(AuthState::Authenticated);
        let cfg = AppSettings {
            intelligence_enabled: true,
            ..Default::default()
        };
        *fixture.controllers.settings.write() = cfg.clone();
        let mut s = StreamSnapshot {
            active: true,
            is_home: true,
            pipeline_stats_ready: true,
            lifecycle: StreamLifecycleState::Connected,
            ..Default::default()
        };
        for second in 0..=30 {
            s.video_frame_serial += 60;
            s.decoded_available_serial += 60;
            app.nexus
                .observations
                .observe(f64::from(second), &s, &cfg, Some(false));
        }
        app.nexus.observations.idle();
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Settings);
        app.nexus.dashboard.settings_section = Some(SettingsSection::Intelligence);
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui_state(|ui, app: &mut App| app.show_in(ui), app);
        h.run_steps(3);
        h.get_by_label("Review latest observation").focus();
        h.run_steps(2);
        h.get_by_label("Review latest observation")
            .click_accesskit();
        h.run_steps(3);
        assert!(h.get_by_label("Back to observation history").is_focused());
        assert!(focus_nav::unreachable_by_controller(&h).is_empty());
        h.get_by_label("Show setup requests").click_accesskit();
        h.run_steps(2);
        h.get_by_label("Show observed telemetry").click_accesskit();
        h.run_steps(2);
        for buttons in [B::NONE, B::B, B::NONE] {
            let ctx = h.ctx.clone();
            let mut raw = std::mem::take(h.input_mut());
            h.state_mut()
                .controller_input(&ctx, &mut raw, &pad_sample(buttons));
            *h.input_mut() = raw;
            h.run_steps(2);
        }
        assert!(h.get_by_label("Review latest observation").is_focused());
        h.get_by_label("Review latest observation")
            .click_accesskit();
        h.run_steps(2);
        h.get_by_label("Save reviewed observation locally")
            .click_accesskit();
        h.run_steps(3);
        assert!(h.query_by_label("Review latest observation").is_none());
        let saved = "Review saved observation 1 · Remote Play · battery · 30 s";
        h.get_by_label(saved).focus();
        h.run_steps(2);
        h.get_by_label(saved).click_accesskit();
        h.run_steps(2);
        h.get_by_label("Back to observation history")
            .click_accesskit();
        h.run_steps(2);
        h.run_steps(4);
        assert!(h.get_by_label(saved).is_focused());
        h.get_by_label("Review delete all saved observations")
            .click_accesskit();
        h.run_steps(2);
        assert!(h.get_by_label("Back to observation history").is_focused());
        h.get_by_label("Back to observation history")
            .click_accesskit();
        h.run_steps(2);
        h.get_by_label(saved).click_accesskit();
        h.run_steps(2);
        h.get_by_label("Delete reviewed observation")
            .click_accesskit();
        h.run_steps(3);
        assert!(h.query_by_label(saved).is_none());
        drop(h);
        assert_eq!(*fixture.controllers.settings.read(), cfg);
        assert!(fixture.stream_commands.try_iter().all(|c| !matches!(
            c,
            StreamCommand::StartHomeStream { .. } | StreamCommand::StartCloudStream { .. }
        )));
    }

    fn saved_comparison_fixture(candidate_cloud: bool) -> (Detached, App, AppSettings) {
        use crate::ui::nexus::{Tab, screens::SettingsSection};
        let (fixture, mut app) = detached(AuthState::Authenticated);
        let mut cfg = AppSettings {
            intelligence_enabled: true,
            ..Default::default()
        };
        let mut observed = StreamSnapshot {
            active: true,
            is_home: true,
            pipeline_stats_ready: true,
            decoded_size: Some((1280, 720)),
            lifecycle: StreamLifecycleState::Connected,
            ..Default::default()
        };
        for pass in 0..2 {
            for n in 0..=30 {
                observed.video_frame_serial += 60;
                observed.decoded_available_serial += 60;
                app.nexus
                    .observations
                    .observe(f64::from(n), &observed, &cfg, Some(true));
            }
            app.nexus.observations.idle();
            let entry = app.nexus.observations.latest.unwrap();
            app.nexus.observations.save(entry, false).unwrap();
            if pass == 0 {
                cfg.bitrate_ceiling_kbps = 5000;
                observed.is_home = !candidate_cloud;
            }
        }
        *fixture.controllers.settings.write() = cfg.clone();
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Settings);
        app.nexus.dashboard.settings_section = Some(SettingsSection::Intelligence);
        (fixture, app, cfg)
    }
    #[test]
    fn saved_observation_comparison_controller_confirmation_b_and_read_only_guards() {
        use nexus_proto::input::models::GamepadButtons as B;
        let (fixture, app, cfg) = saved_comparison_fixture(false);
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui_state(|ui, app: &mut App| app.show_in(ui), app);
        h.run_steps(3);
        let baseline = "Review saved observation 1 · Remote Play · AC · 30 s";
        let candidate = "Review saved observation 2 · Remote Play · AC · 30 s";
        h.get_by_label(baseline).focus();
        h.run_steps(2);
        h.get_by_label(baseline).click_accesskit();
        h.run_steps(3);
        h.get_by_label("Use this record as comparison baseline")
            .click_accesskit();
        h.run_steps(6);
        assert!(
            h.get_by_label(baseline).is_focused(),
            "adding the clear-baseline row cannot shift the saved row identity"
        );
        h.get_by_label(candidate).focus();
        h.run_steps(2);
        h.get_by_label(candidate).click_accesskit();
        h.run_steps(3);
        h.get_by_label("Compare with selected baseline")
            .click_accesskit();
        h.run_steps(3);
        assert!(h.get_by_label("Back to saved observation").is_focused());
        h.get_by_label("Confirm matching test conditions to view numerical differences.");
        assert!(h.query_by_label_contains("NACKs/min:").is_none());
        assert!(focus_nav::unreachable_by_controller(&h).is_empty());
        for buttons in [B::NONE, B::DPAD_DOWN, B::NONE] {
            let ctx = h.ctx.clone();
            let mut raw = std::mem::take(h.input_mut());
            h.state_mut()
                .controller_input(&ctx, &mut raw, &pad_sample(buttons));
            *h.input_mut() = raw;
            h.run_steps(2);
        }
        assert!(
            h.get_by_label("Confirm matching test conditions")
                .is_focused()
        );
        h.get_by_label("Confirm matching test conditions")
            .click_accesskit();
        h.run_steps(2);
        h.get_by_label_contains("NACKs/min:");
        h.get_by_label("Show baseline setup").click_accesskit();
        h.run_steps(2);
        h.get_by_label("Show comparison setup").click_accesskit();
        h.run_steps(2);
        h.get_by_label("Show observed differences")
            .click_accesskit();
        h.run_steps(2);
        h.get_by_label("Withdraw conditions confirmation")
            .click_accesskit();
        h.run_steps(2);
        assert!(h.query_by_label_contains("NACKs/min:").is_none());
        for _ in 0..2 {
            for buttons in [B::NONE, B::B, B::NONE] {
                let ctx = h.ctx.clone();
                let mut raw = std::mem::take(h.input_mut());
                h.state_mut()
                    .controller_input(&ctx, &mut raw, &pad_sample(buttons));
                *h.input_mut() = raw;
                h.run_steps(2);
            }
        }
        h.run_steps(4);
        assert!(h.get_by_label(candidate).is_focused());
        h.get_by_label("Clear comparison baseline")
            .click_accesskit();
        h.run_steps(4);
        assert!(h.query_by_label("Clear comparison baseline").is_none());
        assert_eq!(*fixture.controllers.settings.read(), cfg);
        assert_eq!(h.state().nexus.observations.entries().count(), 2);
        assert!(fixture.stream_commands.try_iter().next().is_none());
    }
    #[test]
    fn comparison_ui_refuses_incompatible_sources_without_a_confirmation_button() {
        let (fixture, mut app, cfg) = saved_comparison_fixture(true);
        let before = app.nexus.observations.entry(0).unwrap();
        app.nexus.observations.pin(0, before, false).unwrap();
        app.open_observation_review(&egui::Context::default(), Some(1), false);
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui_state(|ui, app: &mut App| app.show_in(ui), app);
        h.run_steps(3);
        h.get_by_label("Compare with selected baseline")
            .click_accesskit();
        h.run_steps(3);
        h.get_by_label_contains("Sources differ.");
        assert!(
            h.query_by_label("Confirm matching test conditions")
                .is_none()
        );
        assert!(h.query_by_label_contains("NACKs/min:").is_none());
        h.get_by_label("Show baseline setup").click_accesskit();
        h.run_steps(2);
        h.get_by_label("Baseline requested setup");
        assert_eq!(*fixture.controllers.settings.read(), cfg);
        assert!(fixture.stream_commands.try_iter().next().is_none());
    }
    #[test]
    fn comparison_ui_hides_confirmed_results_when_either_selection_changes() {
        let (fixture, mut app, cfg) = saved_comparison_fixture(false);
        let before = app.nexus.observations.entry(0).unwrap();
        app.nexus.observations.pin(0, before, false).unwrap();
        app.open_observation_review(&egui::Context::default(), Some(1), false);
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui_state(|ui, app: &mut App| app.show_in(ui), app);
        h.run_steps(3);
        h.get_by_label("Compare with selected baseline")
            .click_accesskit();
        h.run_steps(3);
        h.get_by_label("Confirm matching test conditions")
            .click_accesskit();
        h.run_steps(2);
        h.get_by_label_contains("NACKs/min:");
        h.state_mut()
            .nexus
            .observations
            .clear_baseline(false)
            .unwrap();
        h.run_steps(2);
        h.get_by_label("History or baseline changed. Select the records again.");
        assert!(h.query_by_label_contains("NACKs/min:").is_none());
        assert!(
            h.query_by_label("Confirm matching test conditions")
                .is_none()
        );
        assert_eq!(*fixture.controllers.settings.read(), cfg);
        assert!(fixture.stream_commands.try_iter().next().is_none());
    }
    #[test]
    fn intelligence_advice_is_controller_accessible_accepts_and_undoes_after_disconnect() {
        use crate::ui::nexus::{Tab, screens::SettingsSection};
        let (fixture, mut app) = detached(AuthState::Authenticated);
        let mut cfg = AppSettings {
            intelligence_enabled: true,
            ..Default::default()
        };
        *fixture.controllers.settings.write() = cfg.clone();
        let mut stream = StreamSnapshot {
            lifecycle: StreamLifecycleState::Connected,
            active: true,
            pipeline_stats_ready: true,
            ..Default::default()
        };
        for second in 0..31 {
            stream.video_frame_serial += 60;
            stream.decoded_available_serial += 60;
            stream.video_stats.nacks += 1;
            app.nexus
                .intelligence
                .observe(second as f64, &stream, &cfg, None);
        }
        assert!(app.nexus.intelligence.recommendation.is_some());
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Settings);
        app.nexus.dashboard.settings_section = Some(SettingsSection::Intelligence);
        let mut h = harness(&mut app);
        h.run_steps(3);
        h.get_by_label("Apply recommendation for next connection")
            .focus();
        h.run_steps(2);
        assert!(focus_nav::unreachable_by_controller(&h).is_empty());
        h.get_by_label("Apply recommendation for next connection")
            .click_accesskit();
        h.run_steps(3);
        assert!(fixture.controllers.settings.read().adaptive_network);
        cfg.session_profiles = fixture.controllers.settings.read().session_profiles;
        h.get_by_label("Undo last adviser change").focus();
        h.run_steps(2);
        h.get_by_label("Undo last adviser change").click_accesskit();
        h.run_steps(3);
        assert_eq!(*fixture.controllers.settings.read(), cfg);
        drop(h);
        assert_eq!(app.settings_store().settings(), &cfg);
    }

    #[test]
    fn session_profiles_controller_review_back_save_apply_and_restore() {
        use crate::session_profiles::{Slot, Values};
        use crate::ui::nexus::{Tab, screens::SettingsSection};
        use nexus_proto::input::models::GamepadButtons as B;
        let (fixture, mut app) = detached(AuthState::Authenticated);
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Settings);
        app.nexus.dashboard.settings_section = Some(SettingsSection::Profiles);
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui_state(|ui, app: &mut App| app.show_in(ui), app);
        h.run_steps(3);
        h.get_by_label("Review Cloud Gaming").focus();
        h.run_steps(2);
        h.get_by_label("Review Cloud Gaming").click_accesskit();
        h.run_steps(3);
        assert!(h.get_by_label("All profiles").is_focused());
        assert!(h.query_by_label("Review Home Wi-Fi").is_none());
        let press = |h: &mut Harness<'_, App>, button: B| {
            for buttons in [B::NONE, button, B::NONE] {
                let ctx = h.ctx.clone();
                let mut raw = std::mem::take(h.input_mut());
                h.state_mut()
                    .controller_input(&ctx, &mut raw, &pad_sample(buttons));
                *h.input_mut() = raw;
                h.run_steps(2);
            }
        };
        press(&mut h, B::B);
        assert!(h.get_by_label("Review Cloud Gaming").is_focused());
        h.get_by_label("Review Home Wi-Fi").click_accesskit();
        h.run_steps(3);
        h.get_by_label("Save reviewed current setup").focus();
        h.run_steps(2);
        assert!(focus_nav::unreachable_by_controller(&h).is_empty());
        drain(&fixture.stream_commands);
        h.get_by_label("Save reviewed current setup")
            .click_accesskit();
        h.run_steps(3);
        assert!(
            fixture
                .controllers
                .settings
                .read()
                .session_profiles
                .get(Slot::Home)
                .is_some()
        );
        assert!(
            !drain(&fixture.stream_commands)
                .iter()
                .any(|command| matches!(command, StreamCommand::ApplySettings(_))),
            "metadata save does not refresh the streaming configuration"
        );
        fixture.controllers.settings.write().bitrate_ceiling_kbps = 5000;
        h.run_steps(2);
        let manual = fixture.controllers.settings.read().clone();
        h.get_by_label("Review Home Wi-Fi").click_accesskit();
        h.run_steps(3);
        for _ in 0..4 {
            if h.get_by_label("Apply reviewed saved setup").is_focused() {
                break;
            }
            press(&mut h, B::DPAD_DOWN);
        }
        assert!(
            h.get_by_label("Apply reviewed saved setup").is_focused(),
            "D-pad reaches the lower Apply action"
        );
        h.get_by_label("Apply reviewed saved setup")
            .click_accesskit();
        h.run_steps(3);
        assert_eq!(fixture.controllers.settings.read().bitrate_ceiling_kbps, 0);
        assert_eq!(
            fixture
                .controllers
                .settings
                .read()
                .session_profiles
                .get(Slot::Previous),
            Some(Values::capture(&manual).unwrap())
        );
        h.get_by_label("Review Previous setup").click_accesskit();
        h.run_steps(3);
        h.get_by_label("Apply reviewed saved setup").focus();
        h.run_steps(2);
        h.get_by_label("Apply reviewed saved setup")
            .click_accesskit();
        h.run_steps(3);
        assert_eq!(
            fixture.controllers.settings.read().bitrate_ceiling_kbps,
            5000
        );
        assert_eq!(
            h.state().settings_store().settings(),
            &*fixture.controllers.settings.read()
        );
    }

    #[test]
    fn session_profiles_failed_storage_keeps_current_settings() {
        use crate::session_profiles::{Review, Slot};
        use crate::ui::nexus::{Tab, screens::SettingsSection};
        let parent = temp_path("profiles-not-directory");
        fs::write(&parent, b"not a directory").unwrap();
        let fixture = Detached::new(AppSettings::default());
        fixture.set_auth_state(AuthState::Authenticated);
        let mut app = App::detached(
            fixture.controllers.clone(),
            SettingsStore::at(parent.join("settings.json")),
        );
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Settings);
        app.nexus.dashboard.settings_section = Some(SettingsSection::Profiles);
        app.nexus.dashboard.open_profile_review(
            &egui::Context::default(),
            Review::new(Slot::Home, &AppSettings::default()).unwrap(),
        );
        let mut h = harness(&mut app);
        h.run_steps(3);
        h.get_by_label("Save reviewed current setup").focus();
        h.run_steps(2);
        h.get_by_label("Save reviewed current setup")
            .click_accesskit();
        h.run_steps(3);
        assert_eq!(*fixture.controllers.settings.read(), AppSettings::default());
        drop(h);
        fs::remove_file(parent).unwrap();
    }

    #[test]
    fn session_profiles_io_preserves_concurrent_settings_without_holding_the_lock() {
        use crate::session_profiles::{Review, Slot};
        use crate::ui::nexus::{Tab, screens::SettingsSection};
        let dir = temp_path("profiles-concurrent");
        let path = dir.join("settings.json");
        let fixture = Detached::new(AppSettings::default());
        fixture.set_auth_state(AuthState::Authenticated);
        let mut store = SettingsStore::at(path.clone());
        let settings = fixture.controllers.settings.clone();
        store.save_probe = Some(std::sync::Arc::new(move || {
            settings
                .try_write()
                .expect("no settings lock spans I/O")
                .hud_enabled = true;
        }));
        let mut app = App::detached(fixture.controllers.clone(), store);
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Settings);
        app.nexus.dashboard.settings_section = Some(SettingsSection::Profiles);
        app.nexus.dashboard.open_profile_review(
            &egui::Context::default(),
            Review::new(Slot::Home, &AppSettings::default()).unwrap(),
        );
        let mut h = harness(&mut app);
        h.run_steps(3);
        h.get_by_label("Save reviewed current setup").focus();
        h.run_steps(2);
        h.get_by_label("Save reviewed current setup")
            .click_accesskit();
        h.run_steps(3);
        assert!(fixture.controllers.settings.read().hud_enabled);
        assert!(
            fixture
                .controllers
                .settings
                .read()
                .session_profiles
                .get(Slot::Home)
                .is_none()
        );
        assert_eq!(
            crate::settings::load_from(&path),
            *fixture.controllers.settings.read()
        );
        drop(h);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn profile_matching_modal_blocks_background_and_b_restores_the_selected_row() {
        use crate::profile_matching::{Context, Intent};
        use crate::session_profiles::{Operation, Review, Slot};
        use crate::ui::nexus::{Tab, screens::SettingsSection};
        use nexus_proto::input::models::GamepadButtons as B;
        let base = AppSettings::default();
        let mut cfg = Review::new(Slot::Home, &base)
            .unwrap()
            .commit(&base, false, Operation::Save)
            .unwrap();
        cfg.bitrate_ceiling_kbps = 5000;
        cfg.profile_prompts = true;
        cfg.profile_bindings
            .toggle(Context::RemoteAc, Slot::Home)
            .unwrap();
        let fixture = Detached::new(cfg.clone());
        fixture.set_auth_state(AuthState::Authenticated);
        let mut app = App::detached(
            fixture.controllers.clone(),
            SettingsStore::in_memory(cfg.clone()),
        );
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Settings);
        app.nexus.dashboard.settings_section = Some(SettingsSection::Profiles);
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui_state(|ui, app: &mut App| app.show_in(ui), app);
        h.run_steps(3);
        h.get_by_label("Review Home Wi-Fi").focus();
        h.run_steps(2);
        let ctx = h.ctx.clone();
        assert!(h.state_mut().prepare_profile_launch(
            &ctx,
            Intent::Console {
                server_id: "A".into(),
                name: "Xbox".into()
            },
            Some(true)
        ));
        h.run_steps(3);
        assert!(h.get_by_label("Cancel connection").is_focused());
        assert!(
            h.query_by_label("Apply saved setup and connect").is_none(),
            "unknown current power cannot silently reuse the captured AC state"
        );
        let press = |h: &mut Harness<'_, App>, button: B| {
            for buttons in [button, B::NONE] {
                let ctx = h.ctx.clone();
                let mut raw = std::mem::take(h.input_mut());
                h.state_mut()
                    .controller_input(&ctx, &mut raw, &pad_sample(buttons));
                *h.input_mut() = raw;
                h.run_steps(2);
            }
        };
        press(&mut h, B::DPAD_DOWN);
        assert!(
            h.get_by_label("Use current settings and connect")
                .is_focused()
        );
        press(&mut h, B::RIGHT_SHOULDER);
        assert_eq!(h.state().nexus.dashboard.tab(), Tab::Settings);
        press(&mut h, B::B);
        h.run_steps(3);
        assert!(h.query_by_label("Cancel connection").is_none());
        assert!(h.get_by_label("Review Home Wi-Fi").is_focused());
        assert_eq!(
            h.state().nexus.dashboard.settings_section,
            Some(SettingsSection::Profiles)
        );
        assert_eq!(*fixture.controllers.settings.read(), cfg);
        assert!(!fixture.stream_commands.try_iter().any(|c| matches!(
            c,
            StreamCommand::StartCloudStream { .. } | StreamCommand::StartHomeStream { .. }
        )));
    }

    #[test]
    fn controller_settings_changes_are_saved() {
        let dir = temp_path("hud");
        let path = dir.join("settings.json");
        let fixture = Detached::new(AppSettings::default());
        fixture.set_auth_state(AuthState::Unauthenticated);
        let mut app = App::detached(fixture.controllers.clone(), SettingsStore::at(path.clone()));
        let mut h = harness(&mut app);
        h.run_steps(1);
        assert!(!path.exists(), "nothing changed yet");
        // `StreamController::setHudEnabled` writes `hud/enabled` on the shared settings.
        fixture.controllers.settings.write().hud_enabled = true;
        h.run_steps(1);
        assert!(crate::settings::load_from(&path).hud_enabled);
        let _ = fs::remove_dir_all(&dir);
    }

    /// The settings lock is shared with the stream host thread (`setHudEnabled`), so the
    /// per-frame save must not hold it while the store writes the disk.
    #[test]
    fn sync_settings_releases_the_lock_before_writing_the_disk() {
        let dir = temp_path("lock");
        let path = dir.join("settings.json");
        let fixture = Detached::new(AppSettings::default());
        fixture.set_auth_state(AuthState::Unauthenticated);
        let mut store = SettingsStore::at(path.clone());
        let shared = fixture.controllers.settings.clone();
        let writer_blocked = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let probe_hits = std::sync::Arc::new(AtomicU64::new(0));
        store.save_probe = Some(std::sync::Arc::new({
            let shared = shared.clone();
            let writer_blocked = writer_blocked.clone();
            let probe_hits = probe_hits.clone();
            move || {
                probe_hits.fetch_add(1, Ordering::SeqCst);
                // What the stream host does from its own thread: a write that must not
                // wait for the save.
                match shared.try_write() {
                    Some(mut guard) => guard.hud_enabled = true,
                    None => writer_blocked.store(true, Ordering::SeqCst),
                }
            }
        }));
        let mut app = App::detached(fixture.controllers.clone(), store);
        let mut h = harness(&mut app);
        h.run_steps(1);
        fixture.controllers.settings.write().swap_ab = true;
        h.run_steps(1);
        drop(h);
        assert_eq!(
            probe_hits.load(Ordering::SeqCst),
            1,
            "one save for one change"
        );
        assert!(
            !writer_blocked.load(Ordering::SeqCst),
            "a writer was blocked by the UI thread during the disk write"
        );
        let saved = crate::settings::load_from(&path);
        assert!(saved.swap_ab);
        assert!(
            fixture.controllers.settings.try_write().is_some(),
            "the UI frame left the lock free"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_panel_change_is_applied_and_saved() {
        let dir = temp_path("panel");
        let path = dir.join("settings.json");
        let fixture = Detached::new(AppSettings::default());
        fixture.set_auth_state(AuthState::Authenticated);
        *fixture.library.write() = smoke_library();
        let mut app = App::detached(fixture.controllers.clone(), SettingsStore::at(path.clone()));
        app.set_settings_open(true);
        let mut h = harness(&mut app);
        h.run_steps(2);
        h.get_by_label("Controller").click();
        h.run_steps(2);
        h.get_by_label(crate::settings::LABEL_SWAP_AB).click();
        h.run_steps(2);
        drop(h);
        assert!(fixture.controllers.settings.read().swap_ab);
        let commands = drain(&fixture.stream_commands);
        assert!(
            commands.iter().any(|c| matches!(
                c,
                StreamCommand::ApplySettings(s) if s.swap_ab
            )),
            "ApplySettings carries the change: {commands:?}"
        );
        assert!(crate::settings::load_from(&path).swap_ab);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn account_change_or_signout_stops_xbox_streams_without_stopping_offline_pc() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        for (pc, signout) in [(false, false), (false, true), (true, true)] {
            let services = Services::with_parts(
                Arc::new(FakeTransport::new()),
                Arc::new(MemoryTokenStore::new()),
                Arc::new(NullTransport::new()),
                runtime.handle().clone(),
            );
            let (fixture, mut app) = detached(AuthState::Authenticated);
            fixture.stream.write().active = true;
            fixture.stream.write().is_pc = pc;
            app.nexus.resume_owner = crate::smart_resume::account_binding("before");
            let (tx, rx) = crossbeam_channel::unbounded();
            app.attach_services(services, rx);
            tx.send(if signout {
                SessionEvent::SignedOut
            } else {
                SessionEvent::Authenticated(Box::new(nexus_xbox::auth::StreamTokens {
                    web_token_uhs: "after".into(),
                    ..Default::default()
                }))
            })
            .unwrap();
            app.drain_session_events();
            let commands: Vec<_> = fixture.stream_commands.try_iter().collect();
            assert_eq!(
                commands
                    .iter()
                    .any(|c| matches!(c, StreamCommand::StopStreaming)),
                !pc
            );
            if signout {
                assert!(app.nexus.resume_owner.is_none());
            }
        }
    }

    #[test]
    fn authenticated_event_updates_credentials_and_refreshes_library() {
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let services = Services::with_parts(
            Arc::new(FakeTransport::new()),
            Arc::new(MemoryTokenStore::new()),
            Arc::new(NullTransport::new()),
            runtime.handle().clone(),
        );
        let (fixture, mut app) = detached(AuthState::Authenticated);
        let (events_tx, events_rx) = crossbeam_channel::unbounded();
        app.attach_services(services.clone(), events_rx);
        let tokens = nexus_xbox::auth::StreamTokens {
            xcloud_host: "cloud.example".into(),
            xcloud_token: "cloud-token".into(),
            ..Default::default()
        };
        events_tx
            .send(SessionEvent::Authenticated(Box::new(tokens)))
            .expect("send");
        let mut h = harness(&mut app);
        h.run_steps(1);
        drop(h);
        assert_eq!(services.api.base_host(), "cloud.example");
        assert_eq!(services.api.gs_token(), "cloud-token");
        assert_eq!(
            drain(&fixture.library_commands),
            [LibraryCommand::Refresh { force: true }]
        );
    }

    #[test]
    fn smoke_runner_passes_every_screen() {
        let mut runner = SmokeRunner::new();
        let mut h = Harness::builder()
            .with_size(vec2(1360.0, 900.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui(|ui| runner.step(ui));
        let mut guard = 0;
        while guard < SmokeScreen::ALL.len() * SMOKE_FRAMES_PER_SCREEN + 4 {
            h.run_steps(1);
            guard += 1;
        }
        drop(h);
        assert!(runner.finished(), "ran out of frames");
        assert_eq!(runner.failures(), &[] as &[String]);
    }

    #[test]
    fn smoke_runner_records_a_panic_and_moves_on() {
        let mut runner = SmokeRunner::new();
        runner.panic_on = Some(SmokeScreen::SignIn);
        let mut h = Harness::builder()
            .with_size(vec2(1360.0, 900.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui(|ui| runner.step(ui));
        let mut guard = 0;
        while guard < SmokeScreen::ALL.len() * SMOKE_FRAMES_PER_SCREEN + 4 {
            h.run_steps(1);
            guard += 1;
        }
        drop(h);
        assert!(runner.finished(), "the run continues past the failure");
        assert_eq!(
            runner.failures(),
            ["SignIn: injected smoke panic".to_owned()]
        );
        assert_eq!(panic_message(&"boom"), "boom");
        assert_eq!(panic_message(&String::from("bang")), "bang");
    }

    #[test]
    fn streaming_power_modes_are_keyboard_accessible_and_do_not_change_picture_settings() {
        use crate::power_policy::Mode;
        let mut cfg = AppSettings::default();
        let before = cfg.clone();
        let limits = nexus_platform::perf::TdpLimits {
            current: 15,
            min: 5,
            max: 30,
        };
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 900.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui(|ui| {
                ui.set_width(860.0);
                crate::ui::nexus::screens::power_modes(ui, &mut cfg, Some(limits), false, "");
                crate::ui::focus_nav::end_frame(ui.ctx());
            });
        h.run_steps(2);
        for mode in Mode::ALL {
            h.get_by_label(mode.label());
        }
        h.get_by_label(Mode::Adaptive.label()).focus();
        h.key_press_modifiers(Modifiers::NONE, Key::Enter);
        h.run_steps(2);
        drop(h);
        assert_eq!(cfg.power_mode, Mode::Adaptive);
        cfg.power_mode = Mode::Manual;
        assert_eq!(cfg, before);
    }
    #[test]
    fn unavailable_power_controls_and_active_streams_do_not_offer_mode_changes() {
        use crate::power_policy::Mode;
        for (limits, active) in [
            (None, false),
            (
                Some(nexus_platform::perf::TdpLimits {
                    current: 15,
                    min: 0,
                    max: 0,
                }),
                false,
            ),
            (
                Some(nexus_platform::perf::TdpLimits {
                    current: 15,
                    min: 5,
                    max: 30,
                }),
                true,
            ),
        ] {
            let mut cfg = AppSettings::default();
            let mut h = Harness::builder()
                .with_size(vec2(1280.0, 900.0))
                .with_context_setup(theme::apply)
                .allow_missing_glyphs()
                .build_ui(|ui| {
                    crate::ui::nexus::screens::power_modes(ui, &mut cfg, limits, active, "");
                });
            h.run_steps(2);
            assert!(h.query_by_label(Mode::Adaptive.label()).is_none());
            assert!(h.query_by_label(Mode::Performance.label()).is_none());
            drop(h);
            assert_eq!(cfg.power_mode, Mode::Manual);
        }
    }
    #[test]
    fn stale_settings_actions_cannot_switch_power_mode_during_a_stream() {
        let (fixture, mut app) = detached(AuthState::Authenticated);
        fixture.stream.write().active = true;
        let mut changed = app.controllers.settings.read().clone();
        changed.power_mode = crate::power_policy::Mode::Adaptive;
        app.apply_settings(changed);
        assert_eq!(
            app.controllers.settings.read().power_mode,
            crate::power_policy::Mode::Manual
        );
    }

    #[test]
    fn storage_cleanup_review_has_a_safe_keyboard_cancel_and_requires_explicit_delete() {
        let snapshot = crate::maintenance::Snapshot {
            review: Some(crate::maintenance::Review {
                token: 42,
                files: 2,
                bytes: 1000,
                truncated: false,
            }),
            ..Default::default()
        };
        let mut open = true;
        let mut actions = Vec::new();
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui(|ui| {
                ui.set_width(860.0);
                crate::ui::nexus::screens::storage_panel(
                    ui,
                    &mut open,
                    &snapshot,
                    false,
                    &mut actions,
                );
                crate::ui::focus_nav::end_frame(ui.ctx());
            });
        h.run_steps(2);
        h.get_by_label("Delete reviewed artwork files");
        h.get_by_label("Cancel artwork cleanup").focus();
        h.key_press_modifiers(Modifiers::NONE, Key::Enter);
        h.run_steps(2);
        drop(h);
        assert!(!open);
        assert_eq!(
            actions,
            vec![crate::ui::nexus::DashAction::Maintenance(
                crate::maintenance::Command::CancelCleanup
            )]
        );
    }
    #[test]
    fn storage_review_is_not_deletable_during_streaming_and_b_returns_to_storage_first() {
        let snapshot = crate::maintenance::Snapshot {
            review: Some(crate::maintenance::Review {
                token: 42,
                files: 2,
                bytes: 1000,
                truncated: false,
            }),
            ..Default::default()
        };
        let mut open = true;
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui(|ui| {
                crate::ui::nexus::screens::storage_panel(
                    ui,
                    &mut open,
                    &snapshot,
                    true,
                    &mut Vec::new(),
                );
            });
        h.run_steps(2);
        assert!(h.query_by_label("Delete reviewed artwork files").is_none());
        let mut dash = crate::ui::nexus::Dashboard::new();
        dash.set_tab(&h.ctx, crate::ui::nexus::Tab::Settings);
        dash.settings_section = Some(crate::ui::nexus::screens::SettingsSection::Storage);
        dash.cleanup_review = true;
        dash.on_nav(&h.ctx, crate::ui::nexus::DashNav::Back);
        assert!(!dash.cleanup_review);
        assert_eq!(
            dash.settings_section,
            Some(crate::ui::nexus::screens::SettingsSection::Storage)
        );
        dash.on_nav(&h.ctx, crate::ui::nexus::DashNav::Back);
        assert!(dash.settings_section.is_none());
    }

    fn bluetooth_fixture() -> nexus_platform::bluetooth::Snapshot {
        use nexus_platform::bluetooth::{Adapter, Device, Snapshot};
        Snapshot {
            adapters: vec![Adapter {
                path: "/org/bluez/hci0".into(),
                name: "Bluetooth adapter".into(),
                powered: true,
                discovering: false,
            }],
            devices: vec![Device {
                path: "/org/bluez/hci0/dev_TEST".into(),
                adapter: "/org/bluez/hci0".into(),
                name: "Test controller".into(),
                paired: true,
                connected: false,
                battery: Some(70),
            }],
        }
    }
    #[test]
    fn bluetooth_forget_requires_review_and_back_cancels_before_leaving_settings() {
        use crate::ui::nexus::{DashNav, Tab, screens::SettingsSection};
        let (_, mut app) = detached(AuthState::Authenticated);
        app.nexus.maintenance.snapshot.write().bluetooth = Some(Arc::new(bluetooth_fixture()));
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Settings);
        app.nexus.dashboard.settings_section = Some(SettingsSection::Bluetooth);
        let mut h = harness(&mut app);
        h.run_steps(3);
        assert!(focus_nav::unreachable_by_controller(&h).is_empty());
        h.get_by_label("Forget Test controller…").click();
        h.run_steps(3);
        h.get_by_label("Confirm forget Test controller");
        h.get_by_label("Cancel forgetting device");
        let ctx = h.ctx.clone();
        drop(h);
        app.nexus.dashboard.on_nav(&ctx, DashNav::Back);
        assert!(app.nexus.dashboard.bluetooth_forget.is_none());
        assert_eq!(
            app.nexus.dashboard.settings_section,
            Some(SettingsSection::Bluetooth)
        );
        app.nexus.dashboard.on_nav(&ctx, DashNav::Back);
        assert!(app.nexus.dashboard.settings_section.is_none());
    }

    #[test]
    fn bluetooth_power_off_requires_confirmation_and_back_preserves_navigation() {
        use crate::maintenance::Command;
        use crate::ui::nexus::{Tab, screens::SettingsSection};
        use nexus_platform::bluetooth::Action;
        let (_, mut app) = detached(AuthState::Authenticated);
        let (service, commands) = crate::maintenance::Maintenance::detached_with_commands();
        app.nexus.maintenance = service;
        app.nexus.maintenance.snapshot.write().bluetooth = Some(Arc::new(bluetooth_fixture()));
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Settings);
        app.nexus.dashboard.settings_section = Some(SettingsSection::Bluetooth);
        let mut h = harness(&mut app);
        h.run_steps(3);
        h.get_by_label("Turn off Bluetooth adapter…").click();
        h.run_steps(3);
        h.get_by_label("Confirm turn off Bluetooth adapter");
        assert!(commands.try_recv().is_err(), "review is not a power change");
        h.key_press_modifiers(Modifiers::NONE, Key::Escape);
        h.run_steps(2);
        h.get_by_label("All settings");
        h.get_by_label("Turn off Bluetooth adapter…").click();
        h.run_steps(2);
        h.get_by_label("Keep Bluetooth on").click();
        h.run_steps(2);
        assert!(commands.try_recv().is_err(), "cancel preserves power");
        h.get_by_label("Turn off Bluetooth adapter…").click();
        h.run_steps(2);
        h.get_by_label("Confirm turn off Bluetooth adapter").click();
        h.run_steps(2);
        assert_eq!(
            commands.try_recv().unwrap(),
            Command::Bluetooth(Action::Power {
                adapter: "/org/bluez/hci0".into(),
                powered: false
            })
        );
        assert!(commands.try_recv().is_err());
        drop(h);
        assert!(
            app.nexus.maintenance.read().bluetooth.unwrap().adapters[0].powered,
            "request alone must not invent a changed adapter state"
        );
        assert_eq!(
            app.nexus.dashboard.settings_section,
            Some(SettingsSection::Bluetooth)
        );
    }
    #[test]
    fn bluetooth_cancel_remains_reachable_while_busy_and_leaving_the_page_stops_search() {
        use crate::maintenance::Discovery;
        use crate::ui::nexus::{Tab, screens::SettingsSection};
        let (_, mut app) = detached(AuthState::Authenticated);
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Settings);
        app.nexus.dashboard.settings_section = Some(SettingsSection::Bluetooth);
        {
            let mut snapshot = app.nexus.maintenance.snapshot.write();
            snapshot.busy = true;
            snapshot.bluetooth_discovery = Some(Discovery::Scanning);
        }
        let mut h = harness(&mut app);
        h.run_steps(2);
        h.get_by_label("Cancel Bluetooth discovery").focus();
        h.key_press_modifiers(Modifiers::NONE, Key::Enter);
        h.run_steps(2);
        assert!(h.query_by_label("Cancel Bluetooth discovery").is_none());
        drop(h);
        assert_eq!(
            app.nexus.maintenance.read().bluetooth_discovery,
            Some(Discovery::Stopping)
        );
        // Simulate another scan and navigate away; no worker/radio is involved.
        app.nexus.maintenance.snapshot.write().bluetooth_discovery = Some(Discovery::Scanning);
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Home);
        let mut h = harness(&mut app);
        h.run_steps(2);
        drop(h);
        assert_eq!(
            app.nexus.maintenance.read().bluetooth_discovery,
            Some(Discovery::Stopping)
        );
    }

    // Synthetic telemetry exercises the real System panel without touching hardware.
    fn battery_fixture() -> (
        nexus_platform::power::BatteryStatus,
        nexus_platform::discharge::Observation,
    ) {
        let battery = nexus_platform::power::BatteryStatus {
            percent: 50,
            state: nexus_platform::power::ChargeState::Discharging,
            power_watts: Some(10.0),
            ac_online: Some(false),
            remaining_energy_wh: Some(20.0),
        };
        let mut tracker = nexus_platform::discharge::Tracker::default();
        let mut observation = Default::default();
        for sample in 0..13 {
            observation = tracker.observe(f64::from(sample) * 5.0, Some(&battery));
        }
        (battery, observation)
    }

    #[test]
    fn battery_panel_reset_is_keyboard_accessible_and_only_resets_measurements() {
        let (battery, observation) = battery_fixture();
        let mut actions = Vec::new();
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .build_ui(|ui| {
                ui.set_width(860.0);
                crate::ui::nexus::screens::battery_measurements(
                    ui,
                    Some(&battery),
                    observation,
                    true,
                    &mut actions,
                );
                crate::ui::focus_nav::end_frame(ui.ctx());
            });
        h.run_steps(2);
        h.get_by_label("Estimated remaining use at recent draw: 2 h 0 min");
        h.get_by_label("Reset battery measurement").focus();
        h.key_press_modifiers(Modifiers::NONE, Key::Enter);
        h.run_steps(2);
        drop(h);
        assert_eq!(actions.len(), 1);
        assert!(matches!(
            actions[0],
            crate::ui::nexus::DashAction::Platform(
                nexus_platform::status::PlatformCommand::ResetBatteryObservation
            )
        ));
    }

    #[test]
    fn battery_panel_withdraws_cached_estimates_and_preserves_unavailable_evidence() {
        use nexus_platform::discharge::State;
        let (battery, observation) = battery_fixture();
        for case in 0..4 {
            let mut b = battery.clone();
            let mut o = observation;
            let fresh = case != 0;
            match case {
                1 => {
                    b.ac_online = Some(true);
                    b.state = nexus_platform::power::ChargeState::Charging;
                }
                2 => {
                    b.remaining_energy_wh = None;
                    o.state = State::MissingEnergy;
                    o.remaining_minutes = None;
                }
                3 => {
                    o.state = State::Variable;
                    o.remaining_minutes = None;
                }
                _ => {}
            }
            let mut h = Harness::builder()
                .with_size(vec2(1280.0, 720.0))
                .with_context_setup(theme::apply)
                .allow_missing_glyphs()
                .build_ui(|ui| {
                    crate::ui::nexus::screens::battery_measurements(
                        ui,
                        Some(&b),
                        o,
                        fresh,
                        &mut Vec::new(),
                    )
                });
            h.run_steps(2);
            assert!(
                h.query_by_label_contains("Estimated remaining use at recent draw:")
                    .is_none()
            );
            if case <= 1 {
                assert!(
                    h.query_by_label_contains("Latest battery discharge sensor:")
                        .is_none()
                );
                assert!(
                    h.query_by_label_contains("Recent battery discharge:")
                        .is_none()
                );
            } else {
                h.get_by_label_contains("Recent battery discharge:");
            }
        }
    }

    /// Renders the NexusOS dashboard screens to `target/screens/*.png` for visual review.
    /// `cargo test -p nexus-app render_dashboard_screens -- --ignored`
    #[test]
    #[ignore = "writes screenshots; needs a wgpu adapter"]
    fn render_dashboard_screens() {
        use crate::consoles::{ConsoleEntry, ConsoleSnapshot};
        use crate::ui::nexus::Tab;
        let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/screens");
        std::fs::create_dir_all(&out).unwrap();
        crate::ui::nexus::capture_panel::render_fixtures(&out);
        // Synthetic states of the actual System battery panel, not hardware results.
        for case in ["stable", "variable", "charging", "stale", "no-energy"] {
            let (mut battery, mut observation) = battery_fixture();
            match case {
                "variable" => {
                    observation.state = nexus_platform::discharge::State::Variable;
                    observation.max_watts = Some(16.0);
                    observation.remaining_minutes = None;
                }
                "charging" => {
                    battery.ac_online = Some(true);
                    battery.state = nexus_platform::power::ChargeState::Charging;
                }
                "no-energy" => {
                    battery.remaining_energy_wh = None;
                    observation.state = nexus_platform::discharge::State::MissingEnergy;
                    observation.remaining_minutes = None;
                }
                _ => {}
            }
            let mut h = Harness::builder()
                .with_size(vec2(1280.0, 720.0))
                .with_context_setup(theme::apply)
                .allow_missing_glyphs()
                .wgpu()
                .build_ui(|ui| {
                    ui.add_space(24.0);
                    ui.set_width(860.0);
                    crate::ui::nexus::screens::battery_measurements(
                        ui,
                        Some(&battery),
                        observation,
                        case != "stale",
                        &mut Vec::new(),
                    );
                });
            h.run_steps(3);
            h.render()
                .unwrap()
                .save(out.join(format!("battery-{case}.png")))
                .unwrap();
        }
        let mut power_settings = AppSettings {
            power_mode: crate::power_policy::Mode::Adaptive,
            ..Default::default()
        };
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .wgpu()
            .build_ui(|ui| {
                ui.set_max_width(900.0);
                crate::ui::nexus::screens::power_modes(
                    ui,
                    &mut power_settings,
                    Some(nexus_platform::perf::TdpLimits {
                        min: 7,
                        max: 30,
                        current: 15,
                    }),
                    false,
                    "",
                );
            });
        h.run_steps(14);
        h.render()
            .unwrap()
            .save(out.join("power-modes.png"))
            .unwrap();
        drop(h);
        let (fixture, mut app) = detached(AuthState::Authenticated);
        *fixture.library.write() = smoke_library();
        {
            let user = app.user_data();
            let mut u = user.write();
            u.toggle_favorite("T2");
            u.record_launch("T1", 1_700_000_000);
            u.record_console("F400", "Living Room", 1_700_000_000);
        }
        let (consoles, snap, _rx) = crate::state::Handle::new(ConsoleSnapshot::default());
        *snap.write() = ConsoleSnapshot {
            consoles: vec![
                ConsoleEntry {
                    server_id: "F400".into(),
                    name: "Living Room".into(),
                    console_type: "XboxSeriesX".into(),
                    power_state: "On".into(),
                    remote_play: true,
                    ..ConsoleEntry::default()
                },
                ConsoleEntry {
                    server_id: "F401".into(),
                    name: "Bedroom".into(),
                    console_type: "XboxOneX".into(),
                    power_state: "ConnectedStandby".into(),
                    remote_play: true,
                    can_wake: true,
                    wireless_warning: true,
                    ..ConsoleEntry::default()
                },
            ],
            profile: Some(nexus_xbox::xbl::XboxProfile {
                gamertag: "NexusPlayer".into(),
                ..Default::default()
            }),
            loaded_once: true,
            ..ConsoleSnapshot::default()
        };
        app.nexus.consoles = consoles;
        {
            use nexus_xbox::social::{Achievement, Friend, TitleProgress};
            let (social, snap, _rx) =
                crate::state::Handle::new(crate::social::SocialSnapshot::default());
            let friend = |tag: &str, online: bool, presence: &str| Friend {
                xuid: "1".into(),
                gamertag: tag.into(),
                online,
                presence_text: presence.into(),
                ..Friend::default()
            };
            let mut achievements = std::collections::HashMap::new();
            achievements.insert(
                "2030093255".to_owned(),
                crate::social::AchievementList {
                    items: vec![
                        Achievement {
                            name: "Welcome to Mexico".into(),
                            description: "Complete the opening drive.".into(),
                            unlocked: true,
                            unlocked_at: "2026-11-20T18:00:00Z".into(),
                            gamerscore: 10,
                            ..Achievement::default()
                        },
                        Achievement {
                            name: "Road Trip".into(),
                            description: "Drive 100 miles.".into(),
                            in_progress: true,
                            gamerscore: 30,
                            ..Achievement::default()
                        },
                        Achievement {
                            name: "Hidden".into(),
                            secret: true,
                            gamerscore: 50,
                            ..Achievement::default()
                        },
                    ],
                    ..Default::default()
                },
            );
            *snap.write() = crate::social::SocialSnapshot {
                friends: vec![
                    Friend {
                        playing_title_id: "2030093255".into(),
                        ..friend("AvaRacer", true, "Playing Forza Horizon 5")
                    },
                    friend("Mossy", true, "Online"),
                    friend("Kestrel", false, "Last seen 2h ago: Xbox App"),
                ],
                friends_loaded: true,
                titles: vec![TitleProgress {
                    title_id: "2030093255".into(),
                    name: "Forza Horizon 5".into(),
                    current_achievements: 12,
                    total_achievements: 160,
                    current_gamerscore: 245,
                    total_gamerscore: 5000,
                    progress_percent: 8,
                    ..TitleProgress::default()
                }],
                titles_loaded: true,
                achievements,
                ..Default::default()
            };
            app.nexus.social = social;
        }
        let shots: [(&str, Option<Tab>, bool); 11] = [
            ("details", Some(Tab::Cloud), false),
            ("home-unclean-exit", Some(Tab::Home), false),
            ("home-high-contrast", Some(Tab::Home), false),
            ("home", Some(Tab::Home), false),
            ("cloud", Some(Tab::Cloud), false),
            ("myxbox", Some(Tab::MyXbox), false),
            ("social", Some(Tab::Social), false),
            ("social-achievements", Some(Tab::Social), false),
            ("library", Some(Tab::Library), false),
            ("settings", Some(Tab::Settings), false),
            ("guide", Some(Tab::Home), true),
        ];
        for (name, tab, guide) in shots {
            let ctx = egui::Context::default();
            if let Some(tab) = tab {
                app.nexus.dashboard.set_tab(&ctx, tab);
            }
            if name == "social-achievements" {
                app.nexus.dashboard.open_achievements(&ctx, "2030093255");
            }
            if name == "details" {
                app.nexus.dashboard.open_details(&ctx, "T2");
            }
            app.nexus.unclean_exit = name == "home-unclean-exit";
            fixture.controllers.settings.write().high_contrast = name == "home-high-contrast";
            app.nexus.guide_open = guide;
            let mut h = Harness::builder()
                .with_size(vec2(1280.0, 720.0))
                .with_context_setup(theme::apply)
                .allow_missing_glyphs()
                .wgpu()
                .build_ui(|ui| app.show_in(ui));
            h.run_steps(14);
            match h.render() {
                Ok(image) => image.save(out.join(format!("{name}.png"))).unwrap(),
                Err(e) => panic!("render failed: {e}"),
            }
        }
        app.nexus.notifications.push(
            crate::notifications::Category::Capture,
            "Screenshot saved — Guide › Capture gallery",
            0.0,
            true,
            false,
        );
        app.nexus.notifications.push(
            crate::notifications::Category::Connection,
            "Stream connected",
            11.0,
            true,
            true,
        );
        {
            let owner = crate::smart_resume::account_binding("synthetic-owner").unwrap();
            let record = crate::smart_resume::Record::connected(
                &StreamCommand::StartHomeStream {
                    server_id: "F400".into(),
                    console_name: "Living Room".into(),
                },
                Some(&owner),
                &AppSettings::default(),
            )
            .unwrap();
            app.nexus.guide_open = false;
            app.nexus.resume_owner = Some(owner);
            app.nexus.smart = Some(crate::smart_resume::Service::fixture(record));
            {
                let mut s = fixture.controllers.settings.write();
                s.smart_resume = true;
                s.ui_scale_percent = 120;
                s.reduced_motion = true;
            }
            app.nexus
                .dashboard
                .set_tab(&egui::Context::default(), Tab::Home);
            let mut h = Harness::builder()
                .with_size(vec2(1280.0, 720.0))
                .with_context_setup(theme::apply)
                .allow_missing_glyphs()
                .wgpu()
                .build_ui(|ui| app.show_in(ui));
            h.run_steps(14);
            h.render()
                .unwrap()
                .save(out.join("continue-home-large.png"))
                .unwrap();
            h.get_by_label("Continue: Living Room").click_accesskit();
            h.run_steps(14);
            h.render()
                .unwrap()
                .save(out.join("continue-review-large.png"))
                .unwrap();
            for _ in 0..4 {
                focus_nav::move_focus(&h.ctx, focus_nav::Direction::Down);
                h.run_steps(3);
            }
            assert!(
                h.get_by_label("Forget this remembered session")
                    .is_focused()
            );
            h.render()
                .unwrap()
                .save(out.join("continue-review-actions-large.png"))
                .unwrap();
            assert!(crate::ui::focus_nav::unreachable_by_controller(&h).is_empty());
            h.key_press(Key::Escape);
            h.run_steps(3);
            drop(h);
            *fixture.controllers.settings.write() = AppSettings::default();
        }
        for section in crate::ui::nexus::screens::SettingsSection::ALL {
            if section == crate::ui::nexus::screens::SettingsSection::Intelligence {
                let cfg = AppSettings {
                    intelligence_enabled: true,
                    ..Default::default()
                };
                *app.controllers.settings.write() = cfg.clone();
                let mut observed = StreamSnapshot {
                    lifecycle: StreamLifecycleState::Connected,
                    active: true,
                    pipeline_stats_ready: true,
                    ..Default::default()
                };
                for second in 0..31 {
                    observed.video_frame_serial += 60;
                    observed.decoded_available_serial += 60;
                    observed.video_stats.nacks += 1;
                    app.nexus
                        .intelligence
                        .observe(second as f64, &observed, &cfg, None);
                }
            }
            app.nexus.guide_open = false;
            app.nexus
                .dashboard
                .set_tab(&egui::Context::default(), Tab::Settings);
            app.nexus.dashboard.settings_section = Some(section);
            let mut h = Harness::builder()
                .with_size(vec2(1280.0, 720.0))
                .with_context_setup(theme::apply)
                .allow_missing_glyphs()
                .wgpu()
                .build_ui(|ui| app.show_in(ui));
            h.run_steps(14);
            h.render()
                .unwrap()
                .save(out.join(format!("settings-{section:?}.png")))
                .unwrap();
            if section == crate::ui::nexus::screens::SettingsSection::Intelligence {
                h.get_by_label("Apply recommendation for next connection")
                    .focus();
                h.run_steps(2);
                let id = h.ctx.memory(|m| m.focused()).expect("Apply has focus");
                crate::ui::focus_nav::focus_target(&h.ctx, id);
                h.run_steps(14);
                h.render()
                    .unwrap()
                    .save(out.join("settings-Intelligence-apply.png"))
                    .unwrap();
            }
        }
        // Synthetic independent-shell states, never hardware results.
        for name in [
            "bluetooth-devices",
            "bluetooth-forget",
            "bluetooth-power-off",
            "bluetooth-searching",
            "bluetooth-stopping",
            "offline-home",
            "steam-library",
            "pc-disabled",
            "pc-pairing",
            "pc-library",
        ] {
            let (_, mut shell) = detached(AuthState::Unauthenticated);
            shell.browse_offline(&egui::Context::default());
            if name.starts_with("pc-") {
                shell
                    .nexus
                    .dashboard
                    .set_tab(&egui::Context::default(), Tab::Library);
                shell.nexus.dashboard.pc_panel = true;
                shell.controllers.settings.write().pc_streaming_enabled = name != "pc-disabled";
                let host_id = "a".repeat(32);
                shell.nexus.pc = Some(crate::pc_hosts::Service::fixture(
                    crate::pc_hosts::Snapshot {
                        busy: name == "pc-pairing",
                        pin: (name == "pc-pairing").then(|| "1234".into()),
                        hosts: if name == "pc-library" {
                            vec![crate::pc_hosts::Host {
                                id: host_id.clone(),
                                name: "Example Sunshine PC".into(),
                                address: "192.0.2.10".into(),
                                preferences: Default::default(),
                            }]
                        } else {
                            Vec::new()
                        },
                        apps_host: (name == "pc-library").then_some(host_id),
                        apps: vec![crate::pc_hosts::App {
                            id: 1,
                            title: "Desktop".into(),
                        }],
                        ..Default::default()
                    },
                ));
            } else if name.starts_with("bluetooth") {
                shell.nexus.maintenance.snapshot.write().bluetooth =
                    Some(Arc::new(bluetooth_fixture()));
                shell
                    .nexus
                    .dashboard
                    .set_tab(&egui::Context::default(), Tab::Settings);
                shell.nexus.dashboard.settings_section =
                    Some(crate::ui::nexus::screens::SettingsSection::Bluetooth);
                if name.ends_with("forget") {
                    shell.nexus.dashboard.bluetooth_forget =
                        Some("/org/bluez/hci0/dev_TEST".into());
                }
                if name == "bluetooth-power-off" {
                    shell.nexus.dashboard.bluetooth_power_off = Some("/org/bluez/hci0".into());
                }
                if name == "bluetooth-searching" || name == "bluetooth-stopping" {
                    let mut snapshot = shell.nexus.maintenance.snapshot.write();
                    snapshot.busy = true;
                    snapshot.bluetooth_discovery = Some(if name == "bluetooth-searching" {
                        crate::maintenance::Discovery::Scanning
                    } else {
                        crate::maintenance::Discovery::Stopping
                    });
                }
            } else if name == "steam-library" {
                shell.controllers.settings.write().local_steam_enabled = true;
                shell
                    .nexus
                    .dashboard
                    .set_tab(&egui::Context::default(), Tab::Library);
                let mut maintenance = shell.nexus.maintenance.snapshot.write();
                maintenance.steam_loaded = true;
                maintenance.steam = Some(Arc::new(crate::steam_library::Catalog {
                    games: vec![crate::steam_library::Installed {
                        app_id: 42,
                        card: LibraryCard {
                            title_id: "steam:42".into(),
                            name: "Example installed app".into(),
                            ..Default::default()
                        },
                        manifest: PathBuf::from("/fixture/appmanifest_42.acf"),
                        update_required: false,
                    }],
                    libraries: 1,
                    ..Default::default()
                }));
            }
            let mut h = Harness::builder()
                .with_size(vec2(1280.0, 720.0))
                .with_context_setup(theme::apply)
                .allow_missing_glyphs()
                .wgpu()
                .build_ui(|ui| shell.show_in(ui));
            h.run_steps(14);
            h.render()
                .unwrap()
                .save(out.join(format!("{name}.png")))
                .unwrap();
        }
        // Explicitly simulated telemetry, not physical hardware measurements.
        let cfg = AppSettings {
            intelligence_enabled: true,
            ..Default::default()
        };
        let mut observed = StreamSnapshot {
            active: true,
            is_home: true,
            pipeline_stats_ready: true,
            decoded_size: Some((1280, 720)),
            lifecycle: StreamLifecycleState::Connected,
            ..Default::default()
        };
        for second in 0..=35 {
            if !(15..20).contains(&second) {
                observed.video_frame_serial += 60;
                observed.decoded_available_serial += 60;
            }
            observed.video_stats.nacks += 1;
            observed.decode_stats.window_assembly_gap_ms = if second == 15 { 415 } else { 17 };
            app.nexus
                .observations
                .observe(f64::from(second), &observed, &cfg, Some(false));
        }
        app.nexus.observations.idle();
        app.open_observation_review(&egui::Context::default(), None, false);
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .wgpu()
            .build_ui(|ui| {
                app.observation_history_window(ui.ctx());
                crate::ui::focus_nav::end_frame(ui.ctx());
            });
        h.run_steps(14);
        h.render()
            .unwrap()
            .save(out.join("observation-history-review.png"))
            .unwrap();
        h.get_by_label("Show setup requests").click_accesskit();
        h.run_steps(3);
        h.render()
            .unwrap()
            .save(out.join("observation-history-requests.png"))
            .unwrap();
        h.get_by_label("Back to observation history")
            .click_accesskit();
        h.run_steps(3);
        drop(h);
        for incompatible in [false, true] {
            let (_, mut compared, _) = saved_comparison_fixture(incompatible);
            let baseline = compared.nexus.observations.entry(0).unwrap();
            compared.nexus.observations.pin(0, baseline, false).unwrap();
            compared.open_observation_review(&egui::Context::default(), Some(1), false);
            let mut h = Harness::builder()
                .with_size(vec2(1280.0, 720.0))
                .with_context_setup(theme::apply)
                .allow_missing_glyphs()
                .wgpu()
                .build_ui(|ui| {
                    compared.observation_history_window(ui.ctx());
                    crate::ui::focus_nav::end_frame(ui.ctx());
                });
            h.run_steps(14);
            h.get_by_label("Compare with selected baseline")
                .click_accesskit();
            h.run_steps(14);
            if incompatible {
                h.render()
                    .unwrap()
                    .save(out.join("comparison-incompatible.png"))
                    .unwrap();
            } else {
                h.render()
                    .unwrap()
                    .save(out.join("comparison-confirmation.png"))
                    .unwrap();
                h.get_by_label("Confirm matching test conditions")
                    .click_accesskit();
                h.run_steps(14);
                h.render()
                    .unwrap()
                    .save(out.join("comparison-differences.png"))
                    .unwrap();
                h.get_by_label("Show baseline setup").click_accesskit();
                h.run_steps(3);
                h.render()
                    .unwrap()
                    .save(out.join("comparison-baseline-setup.png"))
                    .unwrap();
                h.get_by_label("Show comparison setup").click_accesskit();
                h.run_steps(3);
                h.render()
                    .unwrap()
                    .save(out.join("comparison-candidate-setup.png"))
                    .unwrap();
            }
        }
        let baseline = AppSettings::default();
        let mut reviewed =
            crate::session_profiles::Review::new(crate::session_profiles::Slot::Home, &baseline)
                .unwrap()
                .commit(&baseline, false, crate::session_profiles::Operation::Save)
                .unwrap();
        reviewed.bitrate_ceiling_kbps = 5000;
        *app.controllers.settings.write() = reviewed.clone();
        app.nexus
            .dashboard
            .set_tab(&egui::Context::default(), Tab::Settings);
        app.nexus.dashboard.settings_section =
            Some(crate::ui::nexus::screens::SettingsSection::Profiles);
        app.nexus.dashboard.open_profile_review(
            &egui::Context::default(),
            crate::session_profiles::Review::new(crate::session_profiles::Slot::Home, &reviewed)
                .unwrap(),
        );
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .wgpu()
            .build_ui(|ui| app.show_in(ui));
        h.run_steps(14);
        h.render()
            .unwrap()
            .save(out.join("session-profile-review.png"))
            .unwrap();
        drop(h);
        reviewed.profile_prompts = true;
        reviewed
            .profile_bindings
            .toggle(
                crate::profile_matching::Context::RemoteAc,
                crate::session_profiles::Slot::Home,
            )
            .unwrap();
        *app.controllers.settings.write() = reviewed;
        assert!(app.prepare_profile_launch(
            &egui::Context::default(),
            crate::profile_matching::Intent::Console {
                server_id: "fixture-console".into(),
                name: "Fixture Xbox".into()
            },
            Some(true)
        ));
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 720.0))
            .with_context_setup(theme::apply)
            .allow_missing_glyphs()
            .wgpu()
            .build_ui(|ui| {
                app.profile_launch_window(ui.ctx(), Some(true));
                crate::ui::focus_nav::end_frame(ui.ctx());
            });
        h.run_steps(14);
        h.render()
            .unwrap()
            .save(out.join("profile-before-connection.png"))
            .unwrap();
    }

    /// Frame cost of the dashboard with a large catalogue (prints ms/frame).
    /// `cargo test --release -p nexus-app dashboard_frame_cost -- --ignored --nocapture`
    #[test]
    #[ignore = "timing benchmark"]
    fn dashboard_frame_cost() {
        use crate::ui::nexus::Tab;
        let (fixture, mut app) = detached(AuthState::Authenticated);
        let mut lib = smoke_library();
        let base = lib.all_items[0].clone();
        lib.all_items = (0..600)
            .map(|i| LibraryCard {
                title_id: format!("T{i}"),
                name: format!("Game number {i}"),
                description: "x".repeat(1500),
                categories: vec![["Shooter", "Racing", "RPG", "Puzzle"][i % 4].into()],
                ..base.clone()
            })
            .collect();
        for shelf in [
            "mru",
            "recentlyAdded",
            "feature:A",
            "feature:B",
            "feature:C",
        ] {
            lib.shelf_items.insert(shelf.into(), lib.all_items.clone());
        }
        let start = std::time::Instant::now();
        for _ in 0..20 {
            std::hint::black_box(lib.clone());
        }
        println!(
            "old per-frame cost (2 snapshot copies): {:.2} ms",
            start.elapsed().as_secs_f64() * 1000.0 / 20.0 * 2.0
        );
        *fixture.library.write() = lib;
        for tab in [Tab::Home, Tab::Cloud, Tab::Library] {
            let ctx = egui::Context::default();
            app.nexus.dashboard.set_tab(&ctx, tab);
            let mut h = Harness::builder()
                .with_size(vec2(1280.0, 720.0))
                .with_context_setup(theme::apply)
                .allow_missing_glyphs()
                .build_ui(|ui| app.show_in(ui));
            h.run_steps(14);
            let start = std::time::Instant::now();
            h.run_steps(60);
            let ms = start.elapsed().as_secs_f64() * 1000.0 / 60.0;
            println!("{tab:?}: {ms:.2} ms/frame (UI build + tessellation, no GPU)");
        }
    }
}
