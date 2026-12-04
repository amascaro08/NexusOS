//! NexusOS application entry point.
//!
//! * `Logging::openLogFile()` → [`init_logging`]: `tracing-subscriber` with `RUST_LOG` to
//!   stderr and to `nexusos.log` under the data directory. Like the Qt logger
//!   (`g_level = LogLevel::Debug`, Logging.cpp) the default level is `debug`, so the
//!   on-disk log is a full trace of the app's own categories without a debugger attached;
//!   third-party crates (wgpu, hyper, winit, ...) are clamped to `info`/`warn` because the
//!   Qt logger never carried their output.
//! * The `QGuiApplication` + `QQmlApplicationEngine` → one tokio multi-thread runtime that
//!   lives for the whole process and `eframe::run_native` with the wgpu renderer.
//! * `--smoke`: instantiates every screen for a few frames in a real
//!   window on detached snapshots, prints `smoke: N failure(s)` and exits 0/1.
//! * `--present fifo|immediate` picks the surface present mode (default: the persisted
//!   `render/presentMode` setting, `immediate`).
//!
//! On exit the app stops the stream, joins the stream host and drops its transport.
//! The runtime is then shut down with a timeout so stray
//! keepalive tasks cannot keep the process alive.
//!
//! Windows release builds use the GUI subsystem (no console window next to the app) and
//! attach to the parent console when started from a terminal, so `--help`, `--smoke`
//! and the stderr log still show there.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::fs::File;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, ValueEnum};
use nexus_app::app::{
    APP_ID, App, DEFAULT_WINDOW_SIZE, MIN_WINDOW_SIZE, SmokeRunner, WINDOW_TITLE,
};
use nexus_app::services::APP_VERSION;
use nexus_app::settings::{self, SettingsStore, present_mode_from_name};
use nexus_app::theme;
use parking_lot::Mutex;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

const LOG: &str = "App";
/// `Logging::openLogFile`'s default file name.
const LOG_FILE_NAME: &str = "nexusos.log";
/// Keep app diagnostics at debug while dependencies default to info. Opting app
/// targets in avoids per-packet logs from newly introduced transport crates.
const DEFAULT_FILTER: &str = "info,\
    App=debug,Auth=debug,Session=debug,Library=debug,Artwork=debug,UserData=debug,\
    XCloudAPI=debug,Http=debug,StreamSession=debug,Streaming=debug,\
    StreamController=debug,WebRTC=debug,Video=debug,Audio=debug,\
    Controller=debug,InputChannel=debug,Settings=debug,\
    wgpu_core=warn,wgpu_hal=warn,naga=warn,\
    rtc::peer_connection::handler=error,\
    rtc::peer_connection::handler::dtls=warn,rtc::peer_connection::handler::sctp=warn,\
    rtc::peer_connection::handler::datachannel=warn,rtc::peer_connection::handler::ice=warn,\
    rtc::peer_connection::handler::srtp=warn,rtc::peer_connection::handler::endpoint=warn,\
    rtc_mdns=error";

/// The filter used when `RUST_LOG` is unset or invalid.
fn default_env_filter() -> EnvFilter {
    EnvFilter::new(DEFAULT_FILTER)
}

#[derive(Debug, Parser)]
#[command(name = "nexusos", version = APP_VERSION, about = "NexusOS: an Xbox-style gaming shell for Linux handhelds")]
struct Cli {
    /// Open a window, instantiate every screen for a few frames on detached snapshots,
    /// print `smoke: N failure(s)` and exit with 0 (none) or 1.
    #[arg(long)]
    smoke: bool,
    /// Surface present mode. Defaults to the persisted setting (`immediate`).
    #[arg(long, value_enum)]
    present: Option<PresentArg>,
    /// Start in a window even when the fullscreen setting is on.
    #[arg(long)]
    windowed: bool,
    /// Write a sanitised diagnostic report of the system (no sign-in) and exit.
    #[arg(long)]
    diagnose: bool,
    /// Flash the controller lights red, green and blue, report each step, then restore.
    #[arg(long)]
    test_rgb: bool,
    /// Store a reporting token using hidden terminal input for Desktop/Gaming Mode.
    #[arg(long)]
    configure_github_reporting: bool,
    #[arg(long, hide = true)]
    display_refresh_guardian: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum PresentArg {
    /// Vertical sync: no tearing, up to one frame of added latency.
    Fifo,
    /// Lowest latency; tearing is acceptable in a game stream.
    Immediate,
}

impl From<PresentArg> for wgpu::PresentMode {
    fn from(arg: PresentArg) -> Self {
        match arg {
            PresentArg::Fifo => wgpu::PresentMode::Fifo,
            PresentArg::Immediate => wgpu::PresentMode::AutoNoVsync,
        }
    }
}

fn main() -> ExitCode {
    #[cfg(all(windows, not(debug_assertions)))]
    // SAFETY: plain Win32 call; fails harmlessly when there is no parent console
    // (Explorer, Start menu) or the process already has one.
    unsafe {
        let _ = windows::Win32::System::Console::AttachConsole(
            windows::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
    let cli = Cli::parse();
    if cli.display_refresh_guardian {
        return match nexus_platform::refresh::guardian_main() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Display recovery: {error}");
                ExitCode::FAILURE
            }
        };
    }
    if cli.configure_github_reporting {
        return match nexus_app::reporting::configure_device_interactively() {
            Ok(()) => {
                println!(
                    "Reporting credential saved on this device. Open reporting setup to check it. Upload preference unchanged."
                );
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    let log_path = init_logging();
    tracing::info!(target: LOG, "NexusOS {APP_VERSION} starting");
    if let Some(path) = &log_path {
        tracing::info!(target: LOG, "log file {}", path.display());
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("nexus-app-tokio")
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("error: cannot start the tokio runtime: {error}");
            return ExitCode::FAILURE;
        }
    };

    if cli.diagnose {
        return diagnose(log_path.as_deref());
    }
    if cli.test_rgb {
        println!("Watch the joystick rings: red, green, blue for 2 seconds each.");
        nexus_platform::rgb::self_test(
            &nexus_platform::SysRoot::default(),
            Duration::from_secs(2),
            &mut |line| println!("{line}"),
        );
        return ExitCode::SUCCESS;
    }

    // Pick the credential store before any window exists (a KWallet prompt must be
    // visible; a keyring that never answers must not leave the UI on "Starting").
    if !cli.smoke {
        nexus_app::services::preselect_token_store();
    }

    if !cli.smoke {
        nexus_app::updater::capture_startup_health();
    }
    let store = SettingsStore::open();
    // Desktop Mode with Steam running: let Steam launch NexusOS so the controller uses
    // NexusOS's Steam configuration rather than Steam's Desktop Layout.
    if !cli.smoke {
        let plain = std::env::args_os().len() <= 1;
        match nexus_app::steam_launch::decide(store.settings().desktop_via_steam, plain) {
            nexus_app::steam_launch::Decision::HandOver(id) => {
                match nexus_app::steam_launch::hand_over(id) {
                    Ok(()) => {
                        tracing::info!(target: LOG, "Steam is running: handing the start over to the NexusOS Steam shortcut");
                        return ExitCode::SUCCESS;
                    }
                    Err(e) => {
                        tracing::warn!(target: LOG, "cannot ask Steam to launch NexusOS ({e}); starting directly")
                    }
                }
            }
            nexus_app::steam_launch::Decision::StartHere(why) => {
                tracing::info!(target: LOG, "starting directly: {why}")
            }
        }
    }
    let present_mode = cli.present.map(wgpu::PresentMode::from).unwrap_or_else(|| {
        present_mode_from_name(&store.settings().present_mode)
            .unwrap_or(wgpu::PresentMode::AutoNoVsync)
    });
    tracing::info!(target: LOG, requested_mode = ?present_mode,
        requested_frame_latency = store.settings().desired_frame_latency.clamp(1, 2),
        "Presentation requests; effective compositor mode is unavailable");
    let fullscreen = !cli.windowed && store.settings().fullscreen;
    let options = native_options(
        present_mode,
        fullscreen,
        store.settings().desired_frame_latency,
    );

    let code = if cli.smoke {
        run_smoke(options)
    } else {
        run_app(options, runtime.handle().clone(), store, log_path.clone())
    };

    // Tasks that outlive the window (keepalive, orchestrator timers) must not keep the
    // process alive.
    runtime.shutdown_timeout(Duration::from_secs(2));
    if let Err(error) = nexus_app::updater::complete_restart() {
        tracing::error!(target: LOG, "update restart failed: {error}");
        eprintln!("update restart failed: {error}");
        return ExitCode::FAILURE;
    }
    code
}

/// `Logging::openLogFile` + the stderr sink: installs the global subscriber. Returns the
/// log file path when one could be opened.
fn init_logging() -> Option<PathBuf> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| default_env_filter());
    let stderr = tracing_subscriber::fmt::layer()
        .with_target(true)
        .with_writer(std::io::stderr);
    let (file, path) = match open_log_file() {
        Some((file, path)) => (Some(file), Some(path)),
        None => (None, None),
    };
    let file_layer = file.map(|file| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_target(true)
            .with_writer(Arc::new(file))
    });
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(stderr)
        .with(file_layer)
        .try_init();
    // Panics also go to the log file, so a diagnostic report shows why NexusOS closed.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!(
            target: "Crash",
            "panic in thread {}: {info}\n{backtrace}",
            thread.name().unwrap_or("?")
        );
        default_hook(info);
    }));
    path
}

/// `<data dir>/nexusos.log`, falling back to `~/.nexusos/`.
fn open_log_file() -> Option<(File, PathBuf)> {
    let dir = settings::data_dir()
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".nexusos")))?;
    if let Err(error) = std::fs::create_dir_all(&dir) {
        eprintln!(
            "warning: cannot create log directory {}: {error}",
            dir.display()
        );
        return None;
    }
    let path = dir.join(LOG_FILE_NAME);
    // Keep three older logs of up to 8 MiB each (nexusos.log.1 … .3).
    if let Err(error) = nexus_diagnostics::rotate(&path, 3, 8 * 1024 * 1024) {
        eprintln!("warning: cannot rotate log {}: {error}", path.display());
    }
    let opened = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path);
    match opened {
        Ok(file) => Some((file, path)),
        Err(error) => {
            eprintln!("warning: cannot open log file {}: {error}", path.display());
            None
        }
    }
}

/// `wgpu::DeviceDescriptor` for eframe's device: egui's defaults plus every feature
/// `nexus-gpu` can use when the adapter has it (`TIMESTAMP_QUERY` for the HUD timings).
fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    let base_limits = if adapter.get_info().backend == wgpu::Backend::Gl {
        wgpu::Limits::downlevel_webgl2_defaults()
    } else {
        wgpu::Limits::default()
    };
    // DMA-BUF import is what the zero-copy video path needs (Linux, Vulkan).
    let desired = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
    let required_features = adapter.features() & desired;
    wgpu::DeviceDescriptor {
        label: Some("nexusos wgpu device"),
        required_features,
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: 8192,
            ..base_limits
        },
        ..Default::default()
    }
}

/// Adapter order for the VSR adapter selector (lower first): the GPU type the power
/// preference asks for (discrete for high performance, integrated for low power), then
/// DX12 before other backends of the same GPU.
fn adapter_rank(info: &wgpu::AdapterInfo, low_power: bool) -> (u8, bool) {
    let kind = match (info.device_type, low_power) {
        (wgpu::DeviceType::DiscreteGpu, false) | (wgpu::DeviceType::IntegratedGpu, true) => 0,
        (wgpu::DeviceType::IntegratedGpu, false) | (wgpu::DeviceType::DiscreteGpu, true) => 1,
        (wgpu::DeviceType::VirtualGpu, _) => 2,
        (wgpu::DeviceType::Other, _) => 3,
        (wgpu::DeviceType::Cpu, _) => 4,
    };
    (kind, info.backend != wgpu::Backend::Dx12)
}

/// `ApplicationWindow { width: 1360; height: 900; minimumWidth: 900; minimumHeight: 560 }`
/// with the wgpu renderer and the chosen present mode.
fn native_options(
    present_mode: wgpu::PresentMode,
    fullscreen: bool,
    desired_frame_latency: u32,
) -> eframe::NativeOptions {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.device_descriptor = Arc::new(device_descriptor);
    // Video super resolution shares its output with wgpu's D3D12 device, so a VSR build
    // prefers the DX12 adapter of the GPU it would pick anyway; Vulkan/GL stay available
    // as a fallback, and `WGPU_BACKEND` still narrows the choice.
    if cfg!(windows) && nexus_gpu::vsr::COMPILED {
        let low_power = setup.power_preference == wgpu::PowerPreference::LowPower;
        setup.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
            adapters
                .iter()
                .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
                .min_by_key(|a| adapter_rank(&a.get_info(), low_power))
                .inspect(|a| {
                    let info = a.get_info();
                    tracing::info!(target: LOG, "wgpu adapter {} ({:?}, {:?})", info.name, info.backend, info.device_type);
                })
                .cloned()
                .ok_or_else(|| "no wgpu adapter can present to this window".to_owned())
        }));
    }
    // Desktop Mode, launched by Steam: use Xwayland. Steam picks the controller
    // configuration from the focused X11 window; for a native Wayland window it keeps
    // applying its Desktop Layout (wrong buttons). Gaming Mode is X11 already.
    let steam_desktop = nexus_app::steam_launch::launched_by_steam()
        && std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_none();
    // NexusOS Gaming Mode session: gamescope shows the window only through X11 window
    // properties (`gamescope_focus`), so the window must be an X11 one.
    let gamescope_own = nexus_app::gamescope_focus::wanted();
    let force_x11 = cfg!(target_os = "linux")
        && (steam_desktop || gamescope_own)
        && std::env::var_os("DISPLAY").is_some()
        && std::env::var_os("NEXUSOS_WAYLAND").is_none();
    #[cfg(target_os = "linux")]
    let event_loop_builder: Option<eframe::EventLoopBuilderHook> = force_x11.then(|| {
        if gamescope_own {
            tracing::info!(target: LOG, "Gaming Mode without Steam: using X11 so gamescope can show NexusOS");
        } else {
            tracing::info!(target: LOG, "launched by Steam on the desktop: using X11 so Steam applies NexusOS's controller configuration");
        }
        Box::new(|builder: &mut winit::event_loop::EventLoopBuilder<eframe::UserEvent>| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            builder.with_x11();
        }) as eframe::EventLoopBuilderHook
    });
    #[cfg(not(target_os = "linux"))]
    let event_loop_builder = {
        let _ = force_x11;
        None
    };
    eframe::NativeOptions {
        event_loop_builder,
        viewport: egui::ViewportBuilder::default()
            .with_title(WINDOW_TITLE)
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!(
                    "../../../assets/icons/nexusos-256.png"
                ))
                .expect("embedded app icon is a valid PNG"),
            )
            .with_app_id(APP_ID)
            .with_inner_size(DEFAULT_WINDOW_SIZE)
            .with_min_inner_size(MIN_WINDOW_SIZE)
            .with_fullscreen(fullscreen),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            surface_observer: Some(nexus_app::presentation::monitor().clone()),
            surface: egui_wgpu::SurfaceConfig {
                present_mode,
                desired_maximum_frame_latency: Some(desired_frame_latency.clamp(1, 2)),
            },
            wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        centered: true,
        ..Default::default()
    }
}

fn run_app(
    options: eframe::NativeOptions,
    runtime: tokio::runtime::Handle,
    store: SettingsStore,
    log_path: Option<PathBuf>,
) -> ExitCode {
    let result = eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            let mut app = App::launch(cc, runtime, store)?;
            app.set_log_path(log_path);
            Ok(Box::new(app) as Box<dyn eframe::App>)
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(target: LOG, "eframe failed: {error}");
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The `--smoke` self-check in a real window: every screen for a few frames.
fn run_smoke(options: eframe::NativeOptions) -> ExitCode {
    let outcome: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
    let shared = Arc::clone(&outcome);
    let result = eframe::run_native(
        "NexusOS smoke",
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            let mut runner = SmokeRunner::new();
            if let Some(render_state) = &cc.wgpu_render_state {
                runner.app_mut().attach_gpu(render_state);
            }
            Ok(Box::new(SmokeApp {
                runner,
                outcome: shared,
            }) as Box<dyn eframe::App>)
        }),
    );
    let failures = match result {
        Ok(()) => outcome
            .lock()
            .take()
            .unwrap_or_else(|| vec!["window closed before every screen was drawn".to_owned()]),
        Err(error) => vec![format!("eframe failed: {error}")],
    };
    for failure in &failures {
        eprintln!("smoke: {failure}");
    }
    println!("smoke: {} failure(s)", failures.len());
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Drives a [`SmokeRunner`] frame by frame and closes the window when it is done.
struct SmokeApp {
    runner: SmokeRunner,
    outcome: Arc<Mutex<Option<Vec<String>>>>,
}

impl eframe::App for SmokeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        egui::Frame::new()
            .fill(theme::BACKGROUND)
            .show(ui, |ui| self.runner.step(ui));
        if self.runner.finished() {
            let mut outcome = self.outcome.lock();
            if outcome.is_none() {
                *outcome = Some(self.runner.failures().to_vec());
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

/// Every evdev node udev marks as a joystick: name, and whether this user can open it
/// read-write (what gilrs needs) or read-only.
fn gamepad_nodes() -> String {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/sys/class/input") else {
        return "no /sys/class/input".into();
    };
    let mut entries: Vec<_> = rd
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("event"))
        .collect();
    entries.sort_by_key(|n| n[5..].parse::<u32>().unwrap_or(0));
    for node in entries {
        let sys = std::path::Path::new("/sys/class/input").join(&node);
        let dev = std::fs::read_to_string(sys.join("dev")).unwrap_or_default();
        let udev =
            std::fs::read_to_string(format!("/run/udev/data/c{}", dev.trim())).unwrap_or_default();
        if !udev.contains("ID_INPUT_JOYSTICK=1") {
            continue;
        }
        let name = std::fs::read_to_string(sys.join("device/name")).unwrap_or_default();
        let path = format!("/dev/input/{node}");
        let open = |write: bool| match std::fs::OpenOptions::new()
            .read(true)
            .write(write)
            .open(&path)
        {
            Ok(_) => "ok".to_owned(),
            Err(e) => e.kind().to_string(),
        };
        out.push(format!(
            "{path}: {} (read-write: {}, read-only: {})",
            name.trim(),
            open(true),
            open(false)
        ));
    }
    if out.is_empty() {
        "none".into()
    } else {
        out.join("\n")
    }
}

/// `--diagnose`: platform detection and capabilities without opening a window.
fn diagnose(log: Option<&std::path::Path>) -> ExitCode {
    let root = nexus_platform::SysRoot::default();
    let system = nexus_platform::detect::detect(&root);
    let mut report = nexus_diagnostics::Report::new();
    report.section("Version", format!("NexusOS {APP_VERSION}"));
    report.section("System", format!("{system:#?}"));
    report.section(
        "Hardware",
        format!(
            "battery: {:?}\nnetwork: {:?}\nbacklight: {:?}\nmixer: {:?}\npower profiles: {:?}\npower limit (steamos-manager): {:?}",
            nexus_platform::power::read_battery(&root),
            nexus_platform::network::read_network(&root),
            nexus_platform::display::read_backlight(&root),
            nexus_platform::audio::detect_backend(),
            nexus_platform::perf::read_profiles(),
            nexus_platform::perf::read_tdp(),
        ),
    );
    let boot = nexus_app::boot_session::status();
    report.section(
        "Gaming Mode session",
        format!(
            "gamescope-session-plus: {}\ninstalled: {}\nNexusOS session enabled: {}\nsafe mode: {}",
            boot.available, boot.installed, boot.enabled, boot.safe_mode
        ),
    );
    report.section(
        "Updates",
        match nexus_app::updater::running_appimage() {
            Ok(path) => format!(
                "self-update: available ({})",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            Err(reason) => format!("self-update: {reason}"),
        },
    );
    report.section(
        "Steam",
        format!(
            "launched by Steam: {}\nSteam running: {}\nNexusOS shortcut in Steam: {}",
            nexus_app::steam_launch::launched_by_steam(),
            nexus_app::steam_launch::steam_running(),
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .and_then(|h| {
                    nexus_app::steam_launch::find_shortcut(&h, &h.join(".local/bin/nexusos"))
                })
                .is_some(),
        ),
    );
    report.section("Gamepad device nodes", gamepad_nodes());
    report.section(
        "Hardware buttons (power, volume)",
        nexus_platform::hw_buttons::status(&nexus_platform::SysRoot::default()),
    );
    report.section("Wi-Fi tuning", nexus_platform::wifi::status());
    report.section("Thread priority", nexus_platform::priority::status());
    report.section(
        "InputPlumber",
        match nexus_platform::detect::inputplumber_targets() {
            Ok(devs) if devs.is_empty() => "no composite devices".to_owned(),
            Ok(devs) => devs
                .iter()
                .map(|(name, targets)| format!("{name}: presents {}", targets.join(", ")))
                .collect::<Vec<_>>()
                .join("\n"),
            Err(e) => format!("not available: {e}"),
        },
    );
    report.section(
        "Input devices (/proc/bus/input/devices)",
        std::fs::read_to_string("/proc/bus/input/devices")
            .map(|t| {
                t.lines()
                    .filter_map(|l| l.strip_prefix("N: Name="))
                    .map(|n| n.trim_matches('"').to_owned())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default(),
    );
    #[cfg(target_os = "linux")]
    report.section(
        "Controllers (gilrs)",
        match nexus_input::native::gilrs_backend::list_gamepads() {
            Ok(pads) if pads.is_empty() => {
                "none visible — check /dev/input permissions and that the controller is in gamepad mode"
                    .to_owned()
            }
            Ok(pads) => pads
                .iter()
                .map(|(name, ff)| {
                    format!(
                        "{name} (rumble: {ff}, start priority {})",
                        nexus_input::native::gilrs_backend::controller_rank(name)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Err(e) => format!("gilrs unavailable: {e}"),
        },
    );
    let rgb = nexus_platform::rgb::RgbController::start(&root);
    report.section(
        "RGB",
        format!(
            "{}\n{}\nAlly HID lighting: {}",
            rgb.backend().label(),
            nexus_platform::rgb::led_status(&root),
            match nexus_platform::ally_hid::AllyHid::open(&root) {
                Ok(h) => format!("usable ({})", h.path.display()),
                Err(e) => e,
            }
        ),
    );
    drop(rgb);
    if let Some(log) = log {
        report.section(
            "Log (previous run, last 200 lines)",
            nexus_diagnostics::tail(log, 200),
        );
    }
    println!("{}", report.render());
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing::Level;

    #[test]
    fn adapter_rank_prefers_the_requested_gpu_then_dx12() {
        use wgpu::{AdapterInfo, Backend, DeviceType};
        let rank = |ty, backend, low_power| adapter_rank(&AdapterInfo::new(ty, backend), low_power);
        let discrete_dx12 = rank(DeviceType::DiscreteGpu, Backend::Dx12, false);
        let discrete_vk = rank(DeviceType::DiscreteGpu, Backend::Vulkan, false);
        let integrated_dx12 = rank(DeviceType::IntegratedGpu, Backend::Dx12, false);
        let warp = rank(DeviceType::Cpu, Backend::Dx12, false);
        assert!(discrete_dx12 < discrete_vk);
        assert!(
            discrete_vk < integrated_dx12,
            "GPU type outranks the backend"
        );
        assert!(integrated_dx12 < warp);
        // Low power flips discrete and integrated, DX12 still first within one GPU.
        assert!(
            rank(DeviceType::IntegratedGpu, Backend::Vulkan, true)
                < rank(DeviceType::DiscreteGpu, Backend::Dx12, true)
        );
        assert!(
            rank(DeviceType::IntegratedGpu, Backend::Dx12, true)
                < rank(DeviceType::IntegratedGpu, Backend::Vulkan, true)
        );
    }

    /// App diagnostics stay at debug while dependencies use quieter defaults.
    #[test]
    fn default_log_level_is_debug_for_the_qt_categories() {
        let subscriber = tracing_subscriber::registry().with(default_env_filter());
        // `event_enabled!` builds a static callsite, so the target must be a literal.
        macro_rules! debug_enabled {
            ($($category:literal),+) => {
                $(assert!(
                    tracing::event_enabled!(target: $category, Level::DEBUG),
                    "{} debug must be logged by default", $category
                );)+
            };
        }
        tracing::subscriber::with_default(subscriber, || {
            debug_enabled!("App", "Video", "WebRTC", "Auth", "Controller", "Settings");
            assert!(!tracing::event_enabled!(target: "App", Level::TRACE));
            assert!(!tracing::event_enabled!(target: "wgpu_core::device", Level::DEBUG));
            assert!(!tracing::event_enabled!(target: "wgpu_core::device", Level::INFO));
            assert!(tracing::event_enabled!(target: "wgpu_core::device", Level::WARN));
            assert!(!tracing::event_enabled!(target: "hyper::proto", Level::DEBUG));
            assert!(tracing::event_enabled!(target: "hyper::proto", Level::INFO));
            macro_rules! dependency_quiet {
                ($($target:literal),+) => {
                    $(
                        assert!(!tracing::event_enabled!(target: $target, Level::DEBUG));
                        assert!(!tracing::event_enabled!(target: $target, Level::TRACE));
                        assert!(tracing::event_enabled!(target: $target, Level::WARN));
                        assert!(tracing::event_enabled!(target: $target, Level::ERROR));
                    )+
                };
            }
            dependency_quiet!(
                "rtc::peer_connection::handler::dtls",
                "rtc::peer_connection::handler::sctp",
                "rtc::peer_connection::handler::datachannel",
                "rtc::peer_connection::handler::ice",
                "rtc::peer_connection::handler::srtp",
                "rtc::peer_connection::handler::endpoint",
                "rtc_sctp::association",
                "rtc_dtls::handshaker",
                "webrtc::peer_connection::transport::stun_gatherer",
                "some_future_dependency"
            );
        });
    }

    #[test]
    fn cli_parses_present_mode_and_smoke() {
        let cli = Cli::try_parse_from(["nexus-app"]).expect("defaults");
        assert!(!cli.smoke);
        assert_eq!(cli.present, None);

        let cli =
            Cli::try_parse_from(["nexus-app", "--smoke", "--present", "fifo"]).expect("flags");
        assert!(cli.smoke);
        assert_eq!(cli.present, Some(PresentArg::Fifo));
        assert_eq!(
            wgpu::PresentMode::from(PresentArg::Fifo),
            wgpu::PresentMode::Fifo
        );
        assert_eq!(
            wgpu::PresentMode::from(PresentArg::Immediate),
            wgpu::PresentMode::AutoNoVsync
        );
        assert!(Cli::try_parse_from(["nexus-app", "--present", "mailbox"]).is_err());
    }

    #[test]
    fn native_options_follow_main_qml() {
        let options = native_options(wgpu::PresentMode::Fifo, false, 1);
        assert_eq!(options.viewport.inner_size, Some(egui::vec2(1360.0, 900.0)));
        assert_eq!(
            options.viewport.min_inner_size,
            Some(egui::vec2(900.0, 560.0))
        );
        assert_eq!(options.viewport.title.as_deref(), Some("NexusOS"));
        assert_eq!(
            options.wgpu_options.surface.present_mode,
            wgpu::PresentMode::Fifo
        );
        assert!(matches!(options.renderer, eframe::Renderer::Wgpu));
        for (requested, expected) in [(0, 1), (1, 1), (2, 2), (u32::MAX, 2)] {
            assert_eq!(
                native_options(wgpu::PresentMode::Fifo, false, requested)
                    .wgpu_options
                    .surface
                    .desired_maximum_frame_latency,
                Some(expected)
            );
        }
    }
}
