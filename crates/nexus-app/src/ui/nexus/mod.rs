//! The NexusOS dashboard: an Xbox-console-inspired, controller-first shell.
//!
//! Screens: Home, Cloud Gaming, My Xbox, Library, Settings, plus game details and
//! search overlays. Every interactive element registers with `focus_nav`, so the
//! D-pad/left stick move focus, A activates, B goes back, LB/RB switch tabs, Y opens
//! search and X runs the screen's context action.
//!
//! The dashboard owns no data: it renders snapshots ([`DashCtx`]) and returns
//! [`DashAction`]s for the app shell to carry out.

pub(crate) mod capture_panel;
pub mod guide;
pub mod living;
pub mod osk;
pub mod screens;
pub mod search;
pub mod social_view;
pub mod style;
pub mod tiles;
pub mod wifi_panel;

use egui::{Align2, Color32, Id, Rect, Ui, pos2, vec2};
use nexus_proto::models::LibraryCard;

use crate::consoles::ConsoleSnapshot;
use crate::state::{AppSettings, LibrarySnapshot, StreamSnapshot};
use crate::ui::kit;
use crate::ui::widgets::{ArtworkSource, remote_image_opacity};
use crate::user_data::UserData;
use nexus_platform::status::{PlatformCommand, StatusSnapshot};
use style::{TEXT, TEXT_DIM};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    Home,
    Cloud,
    MyXbox,
    Social,
    Library,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::Home,
        Tab::Cloud,
        Tab::MyXbox,
        Tab::Social,
        Tab::Library,
        Tab::Settings,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Cloud => "Cloud Gaming",
            Tab::MyXbox => "My Xbox",
            Tab::Social => "Social",
            Tab::Library => "Library",
            Tab::Settings => "Settings",
        }
    }
    fn index(self) -> usize {
        Tab::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }
}

/// Everything the dashboard reads in one frame.
pub struct DashCtx<'a> {
    pub library: &'a LibrarySnapshot,
    pub authenticated: bool,
    pub gaming_active: bool,
    pub user: &'a UserData,
    pub consoles: &'a ConsoleSnapshot,
    pub platform: Option<&'a StatusSnapshot>,
    pub maintenance: &'a crate::maintenance::Snapshot,
    pub pc: &'a crate::pc_hosts::Snapshot,
    pub captures: &'a crate::captures::Snapshot,
    pub resume: &'a crate::smart_resume::Snapshot,
    pub resume_owner: Option<&'a str>,
    pub wake_pending: bool,
    pub notifications: &'a crate::notifications::Centre,
    pub settings: &'a AppSettings,
    pub stream: &'a StreamSnapshot,
    pub artwork: &'a dyn ArtworkSource,
    pub rgb_backend: &'a str,
    pub app_version: &'a str,
    pub log_path: Option<&'a std::path::Path>,
    /// A stream is running in the background (guide "Home").
    pub stream_minimised: bool,
    /// In-app update state (Settings › Updates).
    pub update: &'a crate::updater::UpdateStatus,
    /// "Start NexusOS in Gaming Mode" state.
    pub boot_session: &'a crate::boot_session::BootSessionStatus,
    /// A boot-session change is running.
    pub boot_session_busy: bool,
    /// Wi-Fi networks (Settings › Wi-Fi).
    pub wifi: &'a crate::wifi::WifiSnapshot,
    pub intelligence: &'a crate::intelligence::Adviser,
    pub power_status: &'a str,
    pub observations: &'a crate::observation_history::Notebook,
    pub reporting_status: &'a str,
    /// How NexusOS was installed (AppImage, Flatpak, other).
    pub install: &'a str,
    /// Stutter check of the current or last stream, empty when none yet.
    pub stream_check: &'a str,
    /// Friends, presence and achievements (read-only, on demand).
    pub social: &'a crate::social::SocialSnapshot,
    /// The previous run did not shut down normally.
    pub unclean_exit: bool,
    /// Installing a downloaded AppImage from Settings › Updates.
    pub self_install: &'a crate::self_install::InstallStatus,
}

impl DashCtx<'_> {
    /// Large hero art is allowed (off with static artwork, high contrast and battery
    /// saver on battery).
    pub fn hero_art(&self) -> bool {
        background_artwork(
            self.settings,
            self.platform.and_then(|p| p.battery.as_ref()),
        )
    }
}

// Short-lived per-frame actions; boxing the settings copy would only add noise.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum DashAction {
    Play(LibraryCard),
    /// Start the cloud game a friend is playing ("Play together"). NexusOS can't join
    /// their session directly yet, so the shell adds a tip to join from the Xbox guide.
    PlayTogether {
        card: Box<LibraryCard>,
        gamertag: String,
    },
    ToggleFavorite(String),
    ConnectConsole {
        server_id: String,
        name: String,
    },
    WakeAndConnect(String),
    /// Play on a console got focus (see `StreamCommand::PrewarmRemotePlay`).
    PrewarmRemotePlay,
    CancelPendingConnection,
    RefreshConsoles,
    RefreshLibrary,
    ApplySettings(AppSettings),
    OpenAdvancedSettings,
    SetProfilePrompts(bool),
    BindProfile {
        review: Box<crate::session_profiles::Review>,
        context: crate::profile_matching::Context,
    },
    ReviewObservation(Option<usize>),
    ReviewClearObservations,
    ClearObservationBaseline,
    ResetIntelligence,
    DismissIntelligence,
    ApplyIntelligence,
    RestoreIntelligence,
    SessionProfile {
        review: Box<crate::session_profiles::Review>,
        operation: crate::session_profiles::Operation,
    },
    Platform(PlatformCommand),
    Maintenance(crate::maintenance::Command),
    Pc(crate::pc_hosts::Command),
    PcCancel,
    Capture(crate::captures::Command),
    ClearNotifications,
    ReviewResume,
    ForgetResume,
    CancelResumeWake,
    PlayPc {
        host_id: String,
        app_id: u32,
        title_name: String,
    },
    SignOut,
    SignIn,
    ExportDiagnostics,
    /// Install this downloaded AppImage for the user (`--install`, with `--steam` too).
    SelfInstall {
        steam: bool,
    },
    /// Save logs and show a QR code for a pre-filled GitHub problem report.
    ReportProblem,
    ConfigureReporting,
    PreviewStutterReport,
    SubmitStutterReport,
    ResumeStream,
    CheckForUpdate,
    BrowseBuilds,
    SelectBuild(String),
    InstallUpdate,
    RestartForUpdate,
    SetBootSession(bool),
    Wifi(crate::wifi::WifiCommand),
    Social(crate::social::SocialCommand),
    DismissUncleanExit,
    Exit,
}

/// Opacity of a page `elapsed` seconds after it appeared: an eased 0.16 s fade.
pub fn page_fade(elapsed: f64, reduced_motion: bool) -> f32 {
    if reduced_motion || !elapsed.is_finite() {
        return 1.0;
    }
    let t = (elapsed / 0.16).clamp(0.0, 1.0) as f32;
    // Ease out; start from 0.35 so focus rings are never invisible.
    0.35 + 0.65 * (1.0 - (1.0 - t).powi(3))
}

pub(super) fn background_artwork(
    settings: &AppSettings,
    battery: Option<&nexus_platform::power::BatteryStatus>,
) -> bool {
    settings.dashboard_artwork
        && !settings.high_contrast
        && !(settings.power_mode == crate::power_policy::Mode::Endurance
            && battery.is_some_and(|b| {
                !b.charging() && b.state == nexus_platform::power::ChargeState::Discharging
            }))
}

/// Controller/keyboard commands the shell forwards to the dashboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DashNav {
    PrevTab,
    NextTab,
    Search,
    Context,
    Back,
    View,
}

#[derive(Default)]
struct Background {
    current: Vec<String>,
    previous: Vec<String>,
    since: f64,
    /// Home's living colours (see `living`).
    living: living::Living,
}

pub struct Dashboard {
    tab: Tab,
    details: Option<String>,
    details_return_focus: Option<Id>,
    details_search: Option<search::Search>,
    search: Option<search::Search>,
    wifi: Option<wifi_panel::WifiPanel>,
    /// Title id of the focused tile: drives the background and accent.
    selected: Option<String>,
    bg: Background,
    /// The last focused widget per tab, restored when coming back.
    focus_memory: std::collections::HashMap<Tab, Id>,
    pending_focus: bool,
    external_return_focus: Option<Id>,
    /// Category filter on the Cloud Gaming screen.
    pub category: Option<String>,
    pub settings_section: Option<screens::SettingsSection>,
    pub cleanup_review: bool,
    pub capture_ui: capture_panel::Gallery,
    pub bluetooth_forget: Option<String>,
    pub bluetooth_power_off: Option<String>,
    pub profile_review: Option<crate::session_profiles::Review>,
    profile_return_focus: Option<Id>,
    profile_enter_focus: bool,
    /// Library sort/filter.
    pub library_filter: screens::LibraryFilterKind,
    pub steam_tools: bool,
    pub pc_panel: bool,
    pub pc_address: String,
    pub pc_forget: Option<String>,
    pub pc_add: bool,
    pub pc_edit: Option<String>,
    pc_cancel_requested: bool,
    /// A console the user asked to wake and then connect to.
    pub pending_connect: Option<String>,
    pub toast: Option<(String, f64)>,
    /// Social › the title whose achievements are shown (Xbox Live title id).
    pub achievements_title: Option<String>,
    /// Social › a friend's profile (xuid).
    pub friend_view: Option<String>,
    /// When each kind of social data was last requested (UI time), so screens ask the
    /// rate-limited controller at most every few seconds instead of every frame.
    social_asked: std::collections::HashMap<&'static str, f64>,
    /// Page transitions: the shown page's identity and when it appeared.
    view_key: u64,
    view_since: f64,
    /// Settings › Mouse & keyboard: the action waiting for a key, and since when.
    pub mkb_rebind: Option<(&'static str, f64)>,
    /// Settings › Diagnostics › Report a problem: the pre-filled report link and its QR.
    pub report_link: Option<(String, crate::problem_report::QrMatrix)>,
}

impl Default for Dashboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Dashboard {
    /// Settings › Mouse & keyboard is waiting for a key: the next key or mouse button
    /// belongs to it, not to menu navigation.
    pub fn mkb_listening(&self) -> bool {
        self.mkb_rebind.is_some()
            && self.settings_section == Some(screens::SettingsSection::MouseKeyboard)
    }

    pub fn new() -> Self {
        Self {
            tab: Tab::Home,
            details: None,
            details_return_focus: None,
            details_search: None,
            search: None,
            wifi: None,
            selected: None,
            bg: Background::default(),
            focus_memory: Default::default(),
            pending_focus: true,
            external_return_focus: None,
            category: None,
            settings_section: None,
            cleanup_review: false,
            capture_ui: Default::default(),
            bluetooth_forget: None,
            bluetooth_power_off: None,
            profile_review: None,
            profile_return_focus: None,
            profile_enter_focus: false,
            library_filter: screens::LibraryFilterKind::All,
            steam_tools: false,
            pc_panel: false,
            pc_address: String::new(),
            pc_forget: None,
            pc_add: false,
            pc_edit: None,
            pc_cancel_requested: false,
            pending_connect: None,
            toast: None,
            achievements_title: None,
            friend_view: None,
            social_asked: Default::default(),
            view_key: 0,
            view_since: f64::NEG_INFINITY,
            mkb_rebind: None,
            report_link: None,
        }
    }

    /// Whether a screen should (re)request social data of `kind` now: at most every
    /// `every` seconds of UI time. The controller rate-limits network requests itself.
    pub fn ask_social(&mut self, kind: &'static str, now: f64, every: f64) -> bool {
        let due = self
            .social_asked
            .get(kind)
            .is_none_or(|t| now - t >= every || now < *t);
        if due {
            self.social_asked.insert(kind, now);
        }
        due
    }

    /// Re-establish focus on the next frame (after a sub-page change).
    pub fn mark_pending_focus(&mut self) {
        self.pending_focus = true;
    }

    /// Opens Social › a friend's profile.
    pub fn open_friend(&mut self, ctx: &egui::Context, xuid: &str) {
        self.set_tab(ctx, Tab::Social);
        self.friend_view = Some(xuid.to_owned());
        self.pending_focus = true;
    }

    /// Opens Social › achievements of `xbox_title_id`.
    pub fn open_achievements(&mut self, ctx: &egui::Context, xbox_title_id: &str) {
        self.set_tab(ctx, Tab::Social);
        self.achievements_title = Some(xbox_title_id.to_owned());
        self.pending_focus = true;
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn set_tab(&mut self, ctx: &egui::Context, tab: Tab) {
        if let Some(id) = ctx.memory(|m| m.focused()) {
            self.focus_memory.insert(self.tab, id);
        }
        self.tab = tab;
        self.achievements_title = None;
        self.friend_view = None;
        self.capture_ui.reset();
        self.pc_panel = false;
        self.pc_forget = None;
        self.pc_add = false;
        self.pc_edit = None;
        self.bluetooth_forget = None;
        self.bluetooth_power_off = None;
        self.cleanup_review = false;
        self.profile_review = None;
        self.profile_return_focus = None;
        self.profile_enter_focus = false;
        self.details = None;
        self.details_return_focus = None;
        self.details_search = None;
        self.pending_focus = true;
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }

    pub fn restore_external_focus(&mut self, ctx: &egui::Context, id: Option<Id>) {
        self.external_return_focus = id;
        self.pending_focus = true;
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }

    pub fn show_toast(&mut self, text: impl Into<String>, now: f64) {
        self.toast = Some((text.into(), now));
    }

    /// The selected game (for "match game" RGB), as artwork URLs.
    /// The title the dashboard is showing (details page, else the focused tile).
    pub fn selected_id(&self) -> Option<String> {
        self.details.clone().or_else(|| self.selected.clone())
    }

    /// Opens the Wi-Fi settings overlay.
    pub fn open_wifi(&mut self) {
        self.wifi = Some(wifi_panel::WifiPanel::default());
    }

    pub fn wifi_open(&self) -> bool {
        self.wifi.is_some()
    }

    pub fn pc_open(&self) -> bool {
        self.pc_panel && self.tab == Tab::Library
    }

    fn pc_back(&mut self) {
        self.pc_cancel_requested = true;
        if self.pc_forget.is_some() {
            self.pc_forget = None;
        } else if self.pc_edit.is_some() {
            self.pc_edit = None;
        } else if self.pc_add {
            self.pc_add = false;
        } else {
            self.pc_panel = false;
        }
        self.pending_focus = true;
    }

    pub fn take_pc_cancel(&mut self) -> bool {
        std::mem::take(&mut self.pc_cancel_requested)
    }

    pub fn overlay_open(&self) -> bool {
        self.search.is_some() || self.wifi.is_some()
    }

    pub fn on_nav(&mut self, ctx: &egui::Context, nav: DashNav) {
        if let Some(panel) = &mut self.wifi {
            if nav == DashNav::Back && !panel.back() {
                self.wifi = None;
                self.pending_focus = true;
            }
            return;
        }
        if self.search.is_some() {
            if nav == DashNav::Back {
                self.search = None;
                self.pending_focus = true;
            }
            return;
        }
        match nav {
            DashNav::PrevTab => {
                let i = (self.tab.index() + Tab::ALL.len() - 1) % Tab::ALL.len();
                self.set_tab(ctx, Tab::ALL[i]);
            }
            DashNav::NextTab => {
                let i = (self.tab.index() + 1) % Tab::ALL.len();
                self.set_tab(ctx, Tab::ALL[i]);
            }
            DashNav::Search => {
                if let Some(id) = ctx.memory(|m| m.focused()) {
                    self.focus_memory.insert(self.tab, id);
                }
                let mut s = search::Search::default();
                s.reset();
                self.search = Some(s);
            }
            DashNav::Back => {
                if self.tab == Tab::Settings
                    && self.settings_section == Some(screens::SettingsSection::Captures)
                    && self.capture_ui.back()
                {
                    self.pending_focus = true;
                    ctx.request_repaint();
                    return;
                }
                if self.pc_panel {
                    self.pc_back();
                    return;
                }
                if self.bluetooth_power_off.take().is_some() {
                    self.pending_focus = true;
                    ctx.request_repaint();
                    return;
                }
                if self.bluetooth_forget.take().is_some() {
                    self.pending_focus = true;
                    ctx.request_repaint();
                    return;
                }
                if self.cleanup_review {
                    self.bluetooth_forget = None;
                    self.bluetooth_power_off = None;
                    self.cleanup_review = false;
                    self.pending_focus = true;
                    return;
                }
                if self.tab == Tab::Settings && self.profile_review.is_some() {
                    self.close_profile_review(ctx);
                    return;
                }
                if self.tab == Tab::Social
                    && (self.achievements_title.take().is_some()
                        || self.friend_view.take().is_some())
                {
                    self.pending_focus = true;
                    ctx.request_repaint();
                    return;
                }
                let was_details = self.details.take().is_some();
                if was_details {
                    if let Some(mut search) = self.details_search.take() {
                        search.restore_focus(self.details_return_focus.take());
                        self.search = Some(search);
                    } else if let Some(id) = self.details_return_focus.take() {
                        self.focus_memory.insert(self.tab, id);
                    }
                }
                if was_details
                    || (self.tab == Tab::Settings && self.settings_section.take().is_some())
                {
                    self.pending_focus = true;
                    ctx.memory_mut(|m| {
                        if let Some(id) = m.focused() {
                            m.surrender_focus(id);
                        }
                    });
                } else if self.tab != Tab::Home {
                    self.set_tab(ctx, Tab::Home);
                }
            }
            DashNav::View => self.set_tab(ctx, Tab::MyXbox),
            DashNav::Context => {}
        }
    }

    pub fn open_settings_section(
        &mut self,
        ctx: &egui::Context,
        section: screens::SettingsSection,
    ) {
        if self.tab != Tab::Settings {
            self.set_tab(ctx, Tab::Settings);
        } else if let Some(id) = ctx.memory(|m| m.focused()) {
            self.focus_memory.insert(Tab::Settings, id);
        }
        self.settings_section = Some(section);
        self.mkb_rebind = None;
        self.capture_ui.reset();
        self.bluetooth_forget = None;
        self.bluetooth_power_off = None;
        self.cleanup_review = false;
        self.profile_review = None;
        self.profile_return_focus = None;
        self.profile_enter_focus = false;
        self.pending_focus = true;
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }

    pub fn open_profile_review(
        &mut self,
        ctx: &egui::Context,
        review: crate::session_profiles::Review,
    ) {
        self.profile_return_focus = ctx.memory(|m| m.focused());
        self.profile_review = Some(review);
        self.profile_enter_focus = true;
        self.pending_focus = true;
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }
    pub fn close_profile_review(&mut self, ctx: &egui::Context) {
        self.profile_review = None;
        self.profile_enter_focus = false;
        self.pending_focus = true;
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }

    pub fn open_details(&mut self, ctx: &egui::Context, title_id: &str) {
        self.details_return_focus = ctx.memory(|m| m.focused());
        self.details_search = None;
        self.details = Some(title_id.to_owned());
        self.selected = Some(title_id.to_owned());
        self.pending_focus = true;
    }

    /// One frame of the dashboard in `ui`.
    pub fn show(&mut self, ui: &mut Ui, cx: &DashCtx<'_>) -> Vec<DashAction> {
        let mut actions = Vec::new();
        let area = ui.max_rect();
        let now = ui.ctx().input(|i| i.time);
        self.paint_background(ui, area, cx, now);

        let bar = Rect::from_min_size(area.min, vec2(area.width(), 84.0));
        if !self.overlay_open() {
            self.top_bar(ui, bar, cx);
        }

        let content = Rect::from_min_max(pos2(area.left(), bar.bottom()), area.max);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(content);
        // A short fade-in when the page changes (tab, details, sub-pages); none with
        // Reduced motion.
        {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.tab.hash(&mut h);
            format!("{:?}", self.settings_section).hash(&mut h);
            self.details.hash(&mut h);
            self.achievements_title.hash(&mut h);
            self.friend_view.hash(&mut h);
            self.pc_panel.hash(&mut h);
            let key = h.finish();
            if key != self.view_key {
                self.view_key = key;
                self.view_since = now;
            }
            let t = page_fade(
                now - self.view_since,
                crate::theme::reduced_motion(ui.ctx()),
            );
            if t < 1.0 {
                child.set_opacity(t);
                ui.ctx().request_repaint();
            }
        }

        let rendered_view = (
            self.tab,
            self.settings_section,
            self.details.clone(),
            self.profile_review.as_ref().map(|r| r.slot),
            self.cleanup_review,
            self.bluetooth_forget.clone(),
            self.bluetooth_power_off.clone(),
            (
                self.capture_ui.view_key().0.map(str::to_owned),
                self.capture_ui.view_key().1.map(str::to_owned),
            ),
        );
        // The Wi-Fi overlay covers the screen; drawing the page under it would let the
        // D-pad move focus onto controls that can't be seen.
        if self.overlay_open() {
        } else if let Some(title_id) = self.details.clone() {
            let card = cx
                .library
                .item_by_id(&title_id)
                .filter(|_| cx.authenticated)
                .or_else(|| {
                    cx.maintenance
                        .steam
                        .as_ref()
                        .filter(|_| cx.settings.local_steam_enabled)
                        .and_then(|catalog| {
                            catalog
                                .games
                                .iter()
                                .find(|game| game.card.title_id == title_id)
                                .map(|game| &game.card)
                        })
                });
            match card {
                Some(card) => {
                    let card = card.clone();
                    screens::details(&mut child, self, cx, &card, &mut actions);
                }
                None => self.details = None,
            }
        } else {
            match self.tab {
                Tab::Home => screens::home(&mut child, self, cx, &mut actions),
                Tab::Cloud => screens::cloud(&mut child, self, cx, &mut actions),
                Tab::MyXbox => screens::my_xbox(&mut child, self, cx, &mut actions),
                Tab::Social => social_view::social(&mut child, self, cx, &mut actions),
                Tab::Library => screens::library(&mut child, self, cx, &mut actions),
                Tab::Settings => screens::settings(&mut child, self, cx, &mut actions),
            }
        }

        // Clicks can switch views in the middle of layout. Restore focus on the
        // next layout, when the new view's targets actually exist.
        let changed_during_layout = rendered_view
            != (
                self.tab,
                self.settings_section,
                self.details.clone(),
                self.profile_review.as_ref().map(|r| r.slot),
                self.cleanup_review,
                self.bluetooth_forget.clone(),
                self.bluetooth_power_off.clone(),
                (
                    self.capture_ui.view_key().0.map(str::to_owned),
                    self.capture_ui.view_key().1.map(str::to_owned),
                ),
            );
        if changed_during_layout {
            self.pending_focus = true;
            ui.ctx().memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            ui.ctx().request_repaint();
        }
        // Restore or establish focus after a screen change.
        if self.pending_focus
            && self.wifi.is_none()
            && !changed_during_layout
            && ui.ctx().memory(|m| m.allows_interaction(ui.layer_id()))
        {
            let remembered = if self.external_return_focus.is_some() {
                self.external_return_focus.take()
            } else if self.tab == Tab::Settings
                && self.settings_section == Some(screens::SettingsSection::Profiles)
                && self.profile_review.is_none()
                && self.profile_return_focus.is_some()
            {
                self.profile_return_focus.take()
            } else if self.details.is_none()
                && !(self.tab == Tab::Settings && self.settings_section.is_some())
            {
                self.focus_memory.get(&self.tab).copied()
            } else {
                None
            };
            let ctx = ui.ctx().clone();
            let target = remembered.filter(|id| ctx.read_response(*id).is_some());
            match target {
                Some(id) => {
                    crate::ui::focus_nav::focus_target(&ctx, id);
                    self.pending_focus = false;
                }
                None => {
                    if ctx.memory(|m| m.focused()).is_some() {
                        self.pending_focus = false;
                    } else {
                        // Focus the first target of the page on the next layout.
                        crate::ui::focus_nav::move_focus(
                            &ctx,
                            crate::ui::focus_nav::Direction::Down,
                        );
                        if ctx.memory(|m| m.focused()).is_some() {
                            self.pending_focus = false;
                        }
                    }
                }
            }
        }

        if let Some(search) = &mut self.search {
            let mut overlay = ui.new_child(egui::UiBuilder::new().max_rect(area));
            let user = cx.user;
            let fav = |id: &str| user.is_favorite(id);
            let mut cards: Vec<&LibraryCard> = if cx.authenticated {
                cx.library.all_items.iter().collect()
            } else {
                Vec::new()
            };
            if cx.settings.local_steam_enabled
                && let Some(steam) = &cx.maintenance.steam
            {
                cards.extend(steam.games.iter().map(|game| &game.card));
            }
            match search.show(&mut overlay, &cards, cx.artwork, &fav) {
                search::SearchOut::None => {}
                search::SearchOut::Close => {
                    self.search = None;
                    self.pending_focus = true;
                }
                search::SearchOut::Open(id) => {
                    let search = self.search.take();
                    self.open_details(ui.ctx(), &id);
                    self.details_search = search;
                }
            }
        }

        if let Some(panel) = &mut self.wifi {
            let mut overlay = ui.new_child(egui::UiBuilder::new().max_rect(area));
            match panel.show(&mut overlay, cx.wifi) {
                wifi_panel::WifiOut::None => {}
                wifi_panel::WifiOut::Close => {
                    self.wifi = None;
                    self.pending_focus = true;
                }
                wifi_panel::WifiOut::Command(c) => actions.push(DashAction::Wifi(c)),
            }
        }

        if let Some((text, since)) = &self.toast {
            if now - since > 4.0 {
                self.toast = None;
            } else {
                let galley = ui
                    .painter()
                    .layout_no_wrap(text.clone(), style::font(16.0), TEXT);
                let r = Rect::from_center_size(
                    pos2(area.center().x, area.bottom() - 70.0),
                    galley.size() + vec2(40.0, 24.0),
                );
                ui.painter().rect_filled(
                    r,
                    egui::CornerRadius::same(style::RADIUS),
                    style::TILE_HIGH,
                );
                ui.painter()
                    .galley(r.center() - galley.size() / 2.0, galley, TEXT);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        actions
    }

    pub(crate) fn note_selected(&mut self, card: &LibraryCard) {
        if self.selected.as_deref() != Some(card.title_id.as_str()) {
            self.selected = Some(card.title_id.clone());
        }
    }

    fn paint_background(&mut self, ui: &mut Ui, area: Rect, cx: &DashCtx<'_>, now: f64) {
        ui.painter().rect_filled(area, 0.0, style::BG);
        if !background_artwork(cx.settings, cx.platform.and_then(|p| p.battery.as_ref())) {
            self.bg.current.clear();
            self.bg.previous.clear();
            return;
        }
        let id = self.details.as_ref().or(self.selected.as_ref());
        let card = id.and_then(|id| cx.library.item_by_id(id));
        let urls: Vec<String> = card.map(|c| kit::hero_urls(c).to_vec()).unwrap_or_default();
        // Home without a game page open: the living colour field, from the tile you're
        // on or else what you played last.
        let living = self.tab == Tab::Home && self.details.is_none() && cx.authenticated;
        if living {
            let palette = card
                .and_then(|c| cx.artwork.palette(&kit::box_art_urls(c)))
                .or_else(|| {
                    screens::last_played(cx).and_then(|l| {
                        // Ask for the art so its colours become known.
                        let _ = cx
                            .artwork
                            .request(&l.art, crate::artwork::ArtworkKind::Hero, 800);
                        cx.artwork.palette(&l.art)
                    })
                })
                .map(living::to_f)
                .unwrap_or(living::FALLBACK);
            self.bg.living.target(palette, now);
            let drifting = !cx.settings.reduced_motion
                && !cx.gaming_active
                && !cx.stream_minimised
                && !self.overlay_open()
                && ui.input(|i| i.viewport().focused.unwrap_or(true));
            // Still: a fixed moment of the drift. Moving: about 20 frames a second,
            // which is plenty for a drift this slow.
            let t = if drifting { now as f32 } else { 40.0 };
            living::paint(ui, area, self.bg.living.current(now), t, style::BG, 1.0);
            if self.bg.living.blending(now) {
                ui.ctx().request_repaint();
            } else if drifting {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50));
            }
        }
        if urls != self.bg.current {
            self.bg.previous = std::mem::replace(&mut self.bg.current, urls);
            self.bg.since = now;
        }
        let t = if cx.settings.reduced_motion {
            1.0
        } else {
            ((now - self.bg.since) / 0.45).clamp(0.0, 1.0) as f32
        };
        if t < 1.0 {
            ui.ctx().request_repaint();
        }
        let tint = style::tint_from(card.and_then(|c| cx.artwork.color(&kit::box_art_urls(c))));
        // Accent glow behind everything (the living field already carries the colour).
        if !living {
            crate::ui::widgets::radial_glow(
                ui,
                pos2(
                    area.right() - area.width() * 0.25,
                    area.top() + area.height() * 0.3,
                ),
                vec2(area.width() * 0.6, area.height() * 0.7),
                tint.gamma_multiply(0.55),
                1.0,
            );
        }
        let art = if living { 0.35 } else { 0.55 };
        if !self.bg.previous.is_empty() && t < 1.0 {
            remote_image_opacity(
                ui,
                cx.artwork,
                &self.bg.previous,
                crate::artwork::ArtworkKind::Hero,
                area,
                0.0,
                art * (1.0 - t),
            );
        }
        if !self.bg.current.is_empty() {
            remote_image_opacity(
                ui,
                cx.artwork,
                &self.bg.current,
                crate::artwork::ArtworkKind::Hero,
                area,
                0.0,
                art * t,
            );
        }
        // Scrims: darker on the left and bottom where text sits (lighter over the
        // living field, which is already dark).
        let (left, mid, right, bottom) = if living {
            (150, 80, 10, 170)
        } else {
            (235, 150, 40, 230)
        };
        crate::ui::widgets::horizontal_gradient(
            ui,
            area,
            &[
                (0.0, Color32::from_black_alpha(left)),
                (0.45, Color32::from_black_alpha(mid)),
                (1.0, Color32::from_black_alpha(right)),
            ],
        );
        style::vgradient(
            ui,
            Rect::from_min_max(pos2(area.left(), area.center().y), area.max),
            Color32::TRANSPARENT,
            Color32::from_black_alpha(bottom),
        );
    }

    fn top_bar(&mut self, ui: &mut Ui, bar: Rect, cx: &DashCtx<'_>) {
        let left = bar.left() + style::PAD;
        let cy = bar.top() + 42.0;
        // Profile.
        let gamertag = cx
            .consoles
            .profile
            .as_ref()
            .filter(|_| cx.authenticated)
            .map(|p| p.gamertag.clone())
            .unwrap_or_default();
        let avatar_c = pos2(left + 20.0, cy);
        style::avatar_placeholder(ui, avatar_c, 20.0, &gamertag);
        if let Some(p) = &cx.consoles.profile
            && cx.authenticated
            && !p.gamerpic_url.is_empty()
        {
            let r = Rect::from_center_size(avatar_c, egui::Vec2::splat(40.0));
            crate::ui::widgets::remote_image(
                ui,
                cx.artwork,
                std::slice::from_ref(&p.gamerpic_url),
                crate::artwork::ArtworkKind::Tile,
                r,
                20.0,
            );
        }
        let name_rect = crate::ui::widgets::paint_elided(
            ui,
            pos2(left + 50.0, cy - 10.0),
            if !cx.authenticated {
                "Offline"
            } else if gamertag.is_empty() {
                "NexusOS"
            } else {
                &gamertag
            },
            style::semibold(17.0),
            TEXT,
            180.0,
        );

        // Tabs.
        let mut x = left + 50.0 + name_rect.width().max(80.0) + 40.0;
        style::glyph(ui, pos2(x + 14.0, cy), "LB", 22.0);
        x += 44.0;
        for tab in Tab::ALL {
            let selected = tab == self.tab;
            let galley = ui.painter().layout_no_wrap(
                tab.label().to_owned(),
                if selected {
                    style::semibold(17.0)
                } else {
                    style::font(17.0)
                },
                if selected { TEXT } else { TEXT_DIM },
            );
            let r = Rect::from_min_size(pos2(x, cy - 18.0), vec2(galley.size().x + 28.0, 36.0));
            let response = ui.interact(
                r,
                style::id(&format!("tab-{}", tab.label())),
                egui::Sense::click(),
            );
            let label = tab.label();
            response
                .widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, label));
            crate::ui::focus_nav::register(ui, &response);
            style::focus_outline(ui, &response, r, 18);
            if response.clicked() {
                self.set_tab(ui.ctx(), tab);
            }
            if selected {
                ui.painter().rect_filled(
                    r,
                    egui::CornerRadius::same(18),
                    Color32::from_white_alpha(28),
                );
                ui.painter().rect_filled(
                    Rect::from_center_size(pos2(r.center().x, r.bottom() + 5.0), vec2(26.0, 3.0)),
                    1.5,
                    style::GREEN_BRIGHT,
                );
            } else if response.hovered() {
                ui.painter().rect_filled(
                    r,
                    egui::CornerRadius::same(18),
                    Color32::from_white_alpha(12),
                );
            }
            let text_color = if selected { TEXT } else { TEXT_DIM };
            ui.painter().galley(
                pos2(r.left() + 14.0, cy - galley.size().y / 2.0),
                galley,
                text_color,
            );
            x = r.right() + 4.0;
        }
        style::glyph(ui, pos2(x + 20.0, cy), "RB", 22.0);

        // Status: Wi-Fi, battery, clock.
        let mut right = bar.right() - style::PAD;
        let clock = clock_text();
        let galley = ui
            .painter()
            .layout_no_wrap(clock, style::semibold(17.0), TEXT);
        right -= galley.size().x;
        ui.painter()
            .galley(pos2(right, cy - galley.size().y / 2.0), galley, TEXT);
        right -= 24.0;
        if let Some(p) = cx.platform {
            if let Some(b) = &p.battery {
                let text = format!("{}%", b.percent);
                let g = ui.painter().layout_no_wrap(text, style::font(15.0), TEXT);
                right -= g.size().x;
                ui.painter()
                    .galley(pos2(right, cy - g.size().y / 2.0), g, TEXT);
                right -= 34.0;
                style::battery_icon(
                    ui,
                    Rect::from_min_size(pos2(right, cy - 7.0), vec2(28.0, 14.0)),
                    b.percent,
                    b.charging(),
                );
                right -= 20.0;
            }
            if let Some(n) = &p.network {
                right -= 22.0;
                style::wifi_icon(
                    ui,
                    Rect::from_min_size(pos2(right, cy - 8.0), vec2(22.0, 16.0)),
                    n.bars(),
                    n.connected,
                );
            }
        }
        if cx.stream_minimised {
            let text = format!("● Streaming {}", cx.stream.title_name);
            ui.painter().text(
                pos2(bar.right() - style::PAD, bar.bottom() - 6.0),
                Align2::RIGHT_CENTER,
                text,
                style::font(13.0),
                style::GREEN_BRIGHT,
            );
        }
    }
}

/// Local wall-clock time.
pub fn clock_text() -> String {
    chrono::Local::now().format("%H:%M").to_string()
}

#[cfg(test)]
mod efficiency_tests {
    use super::*;
    #[test]
    fn endurance_uses_static_artwork_only_on_known_battery_discharge() {
        use nexus_platform::power::{BatteryStatus, ChargeState};
        let mut settings = AppSettings {
            power_mode: crate::power_policy::Mode::Endurance,
            ..Default::default()
        };
        let mut battery = BatteryStatus {
            percent: 50,
            state: ChargeState::Discharging,
            ac_online: Some(false),
            power_watts: None,
            remaining_energy_wh: None,
        };
        assert!(!background_artwork(&settings, Some(&battery)));
        assert!(background_artwork(&settings, None));
        battery.ac_online = Some(true);
        assert!(background_artwork(&settings, Some(&battery)));
        settings.dashboard_artwork = false;
        assert!(!background_artwork(&settings, Some(&battery)));
    }

    #[test]
    fn page_fade_is_short_and_off_with_reduced_motion() {
        assert!(super::page_fade(0.0, false) < 0.5);
        assert_eq!(super::page_fade(0.2, false), 1.0);
        assert_eq!(super::page_fade(0.0, true), 1.0);
        assert_eq!(super::page_fade(f64::INFINITY, false), 1.0);
    }
}
