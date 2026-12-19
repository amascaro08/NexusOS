// NexusOS — nexus-app
// Derived from OpenXCloud (https://github.com/shyim/openxcloud, commit 3e42bbc5ac8d76f4febc3a2cd3662d4b533872fe),
// Copyright (C) OpenXCloud contributors; modifications Copyright (C) NexusOS contributors.
// Licensed under GPL-3.0-only. See THIRD_PARTY_NOTICES.md.

//! NexusOS desktop client: egui/eframe shell and application controllers.
//! Ports `qt/src/app/*Controller*`, `qt/src/core/Settings`, `qt/src/app/ArtworkProvider`
//! and the QML screens under `qt/qml/`. The UI reads snapshots and sends commands
//! through the contract in [`state`]; controllers run on tokio and never touch egui
//! except to request a repaint.

pub mod app;
pub mod artwork;
pub mod boot_session;
pub mod captures;
pub mod consoles;
pub mod frame_pacer;
pub mod gamescope_focus;
pub mod gamescope_refresh;
pub mod home_layout;
pub mod image_profiles;
pub mod intelligence;
pub mod library;
pub mod living_home;
pub mod local_game;
pub mod maintenance;
pub mod network_check;
pub mod notifications;
pub mod observation_history;
pub mod output_timing;
pub mod pc_hosts;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod pc_playback;
pub mod pc_recovery;
pub mod power_policy;
pub mod presentation;
pub mod problem_report;
pub mod profile_matching;
pub mod profiles;
pub mod providers;
pub mod repaint_gate;
pub mod reporting;
pub mod rtp_clock;
pub mod run_marker;
pub mod self_install;
pub mod services;
pub mod session;
pub mod session_escape;
pub mod session_profiles;
pub mod settings;
pub mod smart_resume;
pub mod social;
pub mod sounds;
pub mod state;
pub mod steam_launch;
pub mod steam_library;
pub mod storage;
pub mod stream;
pub mod stream_watchdog;
pub mod stutter;
pub mod stutter_log;
pub mod theme;
pub mod timestamp_pacer;
pub mod ui;
pub mod updater;
pub mod user_data;
pub mod wifi;
