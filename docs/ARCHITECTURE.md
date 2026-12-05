# Architecture

NexusOS is a single native Rust application (egui/eframe on wgpu) built from a Cargo
workspace. The streaming engine is shared by Cloud Gaming and Remote Play and is independent
of the dashboard UI.

```text
                     ┌───────────────────────────── nexus-app ─────────────────────────────┐
 controller ─gilrs─▶ │ PadNav + SystemButtons ─▶ focus_nav ─▶ Dashboard (ui::nexus)          │
                     │                               │            │  Home/Cloud/My Xbox/…     │
                     │                               ▼            ▼                           │
                     │                       App shell (app.rs, app/shell.rs) ◀── Guide        │
                     │   Session ctl   Library ctl   Console ctl   Platform monitor   RGB ctl  │
                     └──────┬───────────────┬────────────┬──────────────┬─────────────┬──────┘
                            │               │            │              │             │
                       nexus-xbox      nexus-xbox    nexus-xbox    nexus-platform  nexus-platform
                    (MSA/Xbox auth) (titles, catalog) (xhome, xccs) (sysfs, D-Bus)  (LED, hhd)
                            │
                            ▼
   StreamHost thread ── nexus-stream (signalling orchestrator: /v5/sessions/{cloud|home})
        │                    │
        │                    ├── nexus-webrtc (webrtc-rs worker: ICE, DTLS/SRTP, data channels)
        │                    └── nexus-proto  (SDP munging, input/control/message channels,
        │                                      jitter buffers, input packet encoding)
        ├── input thread (125 Hz): nexus-input GamepadInputSource + SystemButtons
        ├── decode thread: nexus-media (FFmpeg H.264, VA-API → NV12) ─▶ frame mailbox
        └── audio: nexus-media (Opus → cpal/ALSA → PipeWire)
   UI thread: nexus-gpu (NV12 → RGB, FSR 1.0 EASU/RCAS) presents the newest frame via wgpu
```

## Crates

| Crate | Responsibility | Origin |
| --- | --- | --- |
| `nexus-app` | Binary `nexusos`: dashboard, guide, controllers, settings, Remote Play, RGB/power policy, sounds, diagnostics export | OpenXCloud `xcloud-app`, extended |
| `nexus-xbox` | Microsoft/Xbox authentication (device code → MSA → XBL → XSTS → GSSV), token storage (keyring), xCloud/xHome APIs, catalogue, Xbox Live web APIs (`xbl`) | OpenXCloud `xcloud-api` + NexusOS `xbl.rs` |
| `nexus-stream` | Session orchestration (`/v5/sessions/{cloud,home}`), reconnection, bitrate, media pipeline | OpenXCloud, + xHome client |
| `nexus-webrtc` | webrtc-rs transport worker, RTP/RTCP, data channels | OpenXCloud |
| `nexus-proto` | Wire formats, SDP, channels, input packets, jitter buffers | OpenXCloud |
| `nexus-media` | H.264 decode (FFmpeg, VA-API), Opus, audio output | OpenXCloud |
| `nexus-gpu` | Video import, colour conversion, FSR upscaling, presentation | OpenXCloud |
| `nexus-input` | Controller sampling, rumble, **SystemButtons** (Ally guide/quick access/paddles) | OpenXCloud + NexusOS |
| `nexus-platform` | Device/session detection, battery, network, brightness, volume, power profiles, RGB, colour extraction | NexusOS |
| `nexus-diagnostics` | Log rotation, secret redaction, diagnostic reports | NexusOS |

The prompt's suggested split (`nexus-auth`, `nexus-xhome`, `nexus-xcloud`, `nexus-video`,
`nexus-audio`, `nexus-library`, `nexus-storage`, `nexus-ui`) was adapted: authentication,
xCloud and xHome share one HTTP/token layer and one session protocol, so they live in
`nexus-xbox` + `nexus-stream`; video and audio share the media pipeline (`nexus-media`); the
library/provider model (`providers.rs`), persistence (`settings.rs`, `user_data.rs`) and the
dashboard (`ui/nexus`) are modules of `nexus-app` because they are only used there. See
[ADR 0002](adr/0002-workspace-layout.md).

## Threads

| Thread | Work |
| --- | --- |
| UI (eframe) | input hooks, dashboard/guide, wgpu presentation; never blocks |
| tokio runtime | HTTP (reqwest/rustls), auth, catalogue, consoles, signalling |
| `nexus-stream-host` | stream commands and lifecycle |
| `nexus-input` | 125 Hz controller sampling → input queue; system-button events |
| decode | H.264 decode (VA-API or software) → mailbox (latest frame wins) |
| `audio-device` | cpal stream |
| `ui-gamepad` | samples the controller for UI navigation (paused while a game owns it) |
| `nexus-platform`, `nexus-rgb`, `nexus-consoles` | system polling (5 s), LED fades, console API |

Controllers publish immutable snapshots behind `RwLock`s and receive commands over channels
(`state.rs`); the UI reads snapshots once per frame.

## Remote Play vs Cloud Gaming

Both use `POST /v5/sessions/{home|cloud}/play`, then state polling, SDP and ICE exchange, then
the same WebRTC session and channels. Differences handled in the orchestrator:

* Different GSSV offering token/host: `xgpuweb` (cloud) vs `xhome` (Remote Play) — two API
  clients (`Services::api`, `Services::home_api`).
* Cloud sessions need the `/connect` step with an MSA user token (LPT); home sessions don't.
* Home ICE candidates often carry Teredo addresses; they are expanded to the embedded IPv4
  endpoint (`nexus-proto/src/sdp/ice.rs`).
* Consoles come from `GET /v6/servers/home`; power state and wake from SmartGlass
  (`xccs.xboxlive.com`).

## Input path and the guide

`GamepadInputSource::tick` runs `SystemButtons::process` on the raw controller state first:
system events (guide, quick access, diagnostics) are reported to the UI and their buttons are
removed before the frame is encoded. While the guide is open or the stream is minimised the
source is *unfocused*: it sends one neutral frame and then nothing, so no input leaks to the
console; the UI poller takes over navigation. See [ROG_ALLY_CONTROLS.md](ROG_ALLY_CONTROLS.md).

## Video path

The v0.2.0 Phase One milestone adds independently gated RTP timestamp pacing
to the existing pacer worker (bounded decoded queue 3, existing input channel 2).
Legacy pacing/default direct output remain selectable; no compressed references are
dropped by the scheduler. Adaptive receiver recovery/bitrate runs on existing media
ticks and REMB intervals, with no additional worker or polling timer. Hidden streams
retain media/watchdog progress while frame-driven UI repaint requests are suppressed.
See [completion limits and acceptance](PHASE_ONE_COMPLETION.md).

The decode thread produces NV12 in CPU memory (software decode, or VA-API with
`av_hwframe_transfer_data`), the UI thread uploads it and converts/upscales on the GPU.
This is one GPU→CPU→GPU round trip per frame with VA-API; experimental opt-in DMA-BUF export/import also exists with copy fallback; its
original Ally validation remains pending (see
[ADR 0003](adr/0003-video-path.md)). The ambient-RGB sampler reads a 48×27 thumbnail from the
same NV12 buffers at 5 Hz when enabled.

The optional presentation observer runs inside the existing surface owner, resolving
requests against actual capabilities and recording queue/request boundaries without
claiming display feedback. A separate KScreen guardian handles supported Desktop
refresh previews/restoration; unsupported Gamescope switching is refused. Platform
workers collect sparse read-only load sensors and restore verified thread priorities.
Fresh RTT queries run asynchronously on the existing WebRTC runtime.

## Decisions

* [ADR 0001 — Build on OpenXCloud's GPL-3.0 engine](adr/0001-openxcloud-engine.md)
* [ADR 0002 — Workspace layout](adr/0002-workspace-layout.md)
* [ADR 0003 — Video path and FFmpeg build](adr/0003-video-path.md)
* [ADR 0004 — Frontend technology (egui/wgpu)](adr/0004-frontend.md)
* [ADR 0005 — User-local Bazzite integration](adr/0005-bazzite-session.md)
* [ADR 0006 — Presentation observation](adr/0006-presentation-observation.md)

## Output measurement boundaries

`output_timing.rs` observes decoded callbacks, releases by the optional pacer and
mailbox publication independently. Callback producers use bounded `try_send`; the
host aggregates fixed 256-interval rings and publishes one-second observed rates.
Native complete-AU FFmpeg and VideoToolbox output now preserve verified input context
through fallback, the existing pacer and mailbox. Missing/evicted metadata stays unknown.
Mailbox acquisition/residence, unread overwrites and CPU GPU-preparation time are
now observed. Known old-generation output is rejected at mailbox/render admission
boundaries. v0.2.0 observes actual root-window GPU queue submissions and present
requests through the existing surface owner; these include UI work and are not
uniquely presented video. Compositor presentation and display scanout remain
unavailable. RTP timestamp pacing is independently optional.
See [performance instrumentation](PERFORMANCE_INSTRUMENTATION.md).

## Local streaming advice (v0.3.0)

`intelligence.rs` consumes existing one-Hz video/counter snapshots and optional battery
state from the shell diagnostics gate. Fixed counters, one recommendation and one
session-only undo entry bound memory. It adds no timer/thread/network probe or public
report fields. The dashboard sends explicit acceptance/undo actions; the shell rejects
active/pending sessions and stale settings before using the existing settings store.
Automatic tuning, learned profiles and comparative calibration remain subsequent work.

## Manual session profiles (v0.3.1)

`session_profiles.rs` defines five fixed slots with typed Copy values, no free-form
identifiers and forgiving per-slot load validation. Values cover only supported
stream/render requests. Reviews capture a baseline and cached summaries; mutations
are rejected if playback/recovery is busy or settings changed. The existing atomic
settings store commits a previous-setup snapshot with the selected requests before
publishing them. Write failures retain current settings; concurrent edits trigger
restoration of the current document and explicit error reporting. No lock spans I/O.
The dashboard owns review/return-focus state; B and category changes retire old
focus targets. There is no automatic selection or extra background workload.

## Pre-launch profile prompts (v0.3.2)

`profile_matching.rs` uses four fixed source/power contexts and compatible saved-slot
bindings. Dashboard launch intents can create a pending in-memory modal before any
stream/wake command. Cancel preserves the original dashboard route and focus. Apply
rechecks context/settings/auth/busy state, commits through the existing profile
transaction, then dispatches the original action once with prompt bypass. Explicit
current-settings override uses that same original route. Reconnect/sleep recovery
commands bypass this dashboard-only feature. Power comes from the existing snapshot;
unknown readings never imply AC or battery. No network identity matching is added.

## Local observation history (v0.3.3)

`observation_history` keeps fixed-size per-segment counters on the existing diagnostics
gate while advice is enabled. An explicit idle review can save at most eight typed
records to a separate, size-limited, versioned `observations.json`. It never changes
tuning, creates a worker/probe, stores identifiers or adds fields to public reports.
Persistence precedes in-memory mutation; unsupported/corrupt files require explicit
reset. Review modals isolate controller navigation and preserve cancellation focus.
See [OBSERVATION_HISTORY.md](OBSERVATION_HISTORY.md) for measurement boundaries.

## Adviser persistence and evidence guards (v0.3.4)

Explicit Apply/Undo stage an adviser clone and route selected settings through the
existing save/recheck/publish transaction. Only successful persistence publishes either
tuning or staged adviser state. Accepted advice validates typed setup requests and
saves Previous setup in that same settings document. No schema/dependency is added.
The existing diagnostics gate enforces sample counts plus elapsed monotonic time;
bounded counters, discontinuity/retraction and restartable cooldown guards prevent
fast samples, stale sessions or later decoder pressure from authorising old advice.

## Saved observation comparisons (v0.3.5)

`Notebook` keeps a session-only selected slot and runtime revision outside its saved
document. Successful history mutations clear selection; read-only comparisons cache
fixed-size readouts and validate revision, slot and contents before exposing data.
Compatibility checks precede rate calculations; integer cadence bounds and explicit
conditions confirmation prevent incompatible or unconfirmed numerical comparisons.
Saved rows have stable explicit egui scopes so adding/removing baseline controls
does not move return focus. The existing history modal owns nested Back and input
isolation. No new worker, probe, dependency, settings field or report payload is added.

## Passive battery observations

`nexus-platform::discharge` uses a fixed 13-sample tracker on the existing platform
worker. Freshness and synchronous invalidation prevent cached estimates surviving
workload transitions. UI-only sensor energy, observation and timestamps are skipped
in serialization; history/comparison/report schemas are unchanged. See
[BATTERY_MEASUREMENTS.md](BATTERY_MEASUREMENTS.md) for gates and limitations.

## Independent shell and power modes (v0.4)

`power_policy.rs` separates pure deterministic mode/trial decisions from platform
control. Existing five-second battery/load snapshots feed the policy; successful
request receipts and fresh effective limits gate evaluation. `TdpGuard` retains only
owned successful changes and conditionally restores them. Adaptive never changes
codec, source quality or presentation settings; missing evidence means no reduction.
See POWER_MODES.md for thresholds and the measurement boundary.

`maintenance.rs` is a bounded command worker sleeping without idle timers. Explicit
requests inspect storage, Steam manifests, BlueZ devices or system deployment status.
Immutable snapshots return to the UI; media/render threads perform no discovery or
cleanup. Private review tokens, file identity and session epochs protect artwork
deletion. Gaming blocks device mutations, scanning and update installation.

`steam_library.rs` bounds parsing, entries, libraries and total bytes. Provider IDs
remain distinct and fixed Steam URI arguments are constructed from validated numeric
IDs; manifest launch arguments are never executed. Experimental `local_game.rs` tracks
bounded X11 window trees only while a game is tracked, not process lifetime. The
Gamescope focus keeper responds to target changes. The quiet dashboard poller caches
input at 10 Hz without repainting so the two-second return chord remains available.

`nexus-platform::bluetooth` uses a temporary per-call system-bus connection and a
selected-device no-I/O agent. Discovery owns one short lease; normal idle has no
Bluetooth connection, poll or timer. `system_updates` makes a bounded read-only
rpm-ostree status request; it is not an OS updater. Neither snapshot is serialised
into reports or settings.

The AppImage updater and independent Python helper share SHA-256 candidate markers,
previous-image retention and atomic replacement. Startup captures image identity
before UI creation and acknowledges it only on a matching one-shot health check.
The generated launcher supervises graphical exits across exec-based updates, with
a bounded rollback/retry policy. Recovery commands remain usable without the UI.
See RECOVERY.md for legacy behaviour and filesystem assumptions.

## Native PC provider (v0.5)

`nexus-pcstream` owns pinned C transport integration, typed bounded host control,
PIN/certificate proof and private host records. `pc_hosts` is an on-demand UI worker;
`pc_playback` adapts to the same DecodeThread, mailbox/pacer, GPU and Opus/output used
by Xbox. The stream host serialises provider transitions; decoder/audio admission
locks prevent late Xbox callbacks from crossing into PC media, and native input
tokens prevent stale controller handles from reaching another PC session. Source
RTP timestamps retain decoder-generation identity. PC counters have independent
labels and are excluded from Xbox learned profiles/public Xbox stutter capture.
See [PC_STREAMING.md](PC_STREAMING.md) and [PC_STREAMING_AUDIT.md](PC_STREAMING_AUDIT.md).

## On-demand captures and local events (v0.6)

`captures::Service` admits one job, retains one source-frame Arc and starts a short-lived
worker; no capture worker remains awake while idle. Pixel conversion/VA-API readback,
PNG encoding, bounded filesystem scans and preview decoding stay off render/transport
threads. Gallery snapshots contain at most 100 entries and one bounded preview;
publication uses a private temporary file and a no-overwrite hard link. Unix ownership,
permissions, regular-file/link checks and no-follow opens constrain gallery operations.
No capture pixels or event history enter diagnostics. See [limits](CAPTURES_AND_NOTIFICATIONS.md).

`notifications::Centre` consumes existing platform/session/update observations and
capture completion edges. It retains 64 in-memory entries, deduplicates events and
suppresses routine gameplay toasts. Do Not Disturb is persisted; history is not.
`pc_recovery::Recovery` is a deterministic bounded policy; HostCore cancels/joins the
old native session and resets shared media before an internal fresh attempt. Public
provider admission checks remain in force. Setup failures do not recursively retry.

## Connected-session continuity and interface policy (v0.7)

`smart_resume::Service` starts only after Remember is enabled, performs bounded private
bookmark I/O on a sleeping worker and publishes an Arc snapshot. Connected video
triggers one save; failed launches are not remembered. The record contains no tokens,
URLs or network addresses and never enters diagnostics. Xbox ownership is an opaque
binding from the authenticated user-hash claim, cleared on sign-out; PC is scoped to
the existing private saved-host identity. Continuation resolves current availability,
reviews an immutable settings baseline and persists before applying supported setup
requests. `app/shell/continuity.rs` handles UI and source admission. No restart auto-launch.

Wake intent is ephemeral, account/provider constrained, explicitly cancellable and
bounded to one minute. Existing platform observations provide readiness; there is no
new network probe/poll. UI motion policy is distinct from video scheduling. Scaling
retains small-window layout bounds. Static/Endurance-on-battery backgrounds skip hero
requests/rendering without changing stream quality. Toast categories retain bounded
history independently of display preferences. [Use and limits](SMART_RESUME.md).
