# Development status

_Last reviewed: 2026-12-06 · implementation version 0.9.0_

v0.9.0 adds friend profiles with progress comparison, playing-now on game pages, opt-in
friend-online notifications, a guide Friends page, one shared on-screen keyboard,
descriptions inside settings rows, customisable Home rails, a richer game page and short
page fades. Faster Remote Play start awaits owner startup-timing exports. Live social
responses and Ally acceptance remain pending.

v0.8.0 refreshes the dashboard design (bundled Inter font for real weights on Linux,
glass cards, focus glow, per-category icons, Home greeting/primary actions, grouped
Settings/Streaming/Controller pages, games-first Library) and adds a read-only Social
tab (friends/presence, achievement progress and lists, on demand, memory only), high
contrast, menu A/B swap and repeat speed, an unclean-shutdown Save logs prompt and an
idle-redraw regression test. Software validation covers unit/UI tests and native
visual review; live Xbox Live social responses and Ally acceptance remain pending.
[Social](SOCIAL.md), [accessibility](ACCESSIBILITY.md).

v0.4.1 is published with native adapter power review/confirmation and cancellable
Bluetooth discovery. Strict Linux CI, AppImage/Flatpak validation and all five
published asset hashes passed. Original Ally acceptance remains pending.

v0.5.0 is published (PR #30), with exact-head Linux CI, AppImage/Flatpak preflight,
tagged release and all five downloaded asset digests verified. It adds opt-in native
PC streaming, private pairing/trust and reversible Native/FSR image presets using the
existing media/input paths. Real Sunshine-PC/original-Ally acceptance remains pending.

v0.6.0 is published (PR #31): screenshots/gallery, bounded local notifications and
conservative native PC recovery. All five downloadable assets were verified.

v0.7.0 adds optional private account-bound Smart Resume, reviewed continuation,
guarded wake recovery, UI sizing/reduced motion/static artwork and category toast
preferences. Local validation passes 1,236 workspace tests (5 intentionally ignored), strict
Clippy/formatting, 24 packaging checks and native UI visual review. Exact-head
Linux/package gates are required before merge/tag; GitHub Actions/PR record results. Physical Ally acceptance and measured energy
remain separate. [Resume](SMART_RESUME.md), [accessibility](ACCESSIBILITY.md).

v0.4.0 begins independent-shell management: explicit streaming power modes (Adaptive
experimental/opt-in), on-demand storage with reviewed artwork cleanup, offline access,
experimental installed Steam discovery/launch, scoped no-PIN BlueZ device management,
read-only Bazzite deployments and independent AppImage retention/startup recovery.
See [release tests and rollback](../CHANGELOG.md), [POWER_MODES.md](POWER_MODES.md),
[STEAM_LIBRARY.md](STEAM_LIBRARY.md), [BLUETOOTH.md](BLUETOOTH.md),
[SYSTEM_UPDATES.md](SYSTEM_UPDATES.md), [STORAGE_MANAGEMENT.md](STORAGE_MANAGEMENT.md)
and [RECOVERY.md](RECOVERY.md). Software gates are required before publication;
original Ally acceptance and measured efficiency remain pending. New audio expansion
is last by owner priority. Full Bluetooth PIN/passkey entry, native OS update progress, advanced
controller calibration and remaining roadmap features are not claimed complete.

v0.3.6 adds passive battery discharge measurements and conditional remaining-use
estimates in System settings, reusing the existing poll. Freshness, stable workload,
known discharge and reported energy gate predictions. No automatic tuning or extra
telemetry export is introduced. [Use and limits](BATTERY_MEASUREMENTS.md). Actual
original Ally sensor support, accuracy and efficiency gains remain unverified.

v0.3.5 adds read-only saved-observation comparisons. Source/power/decoded-size/cadence
guards and explicit conditions confirmation protect interpretation of normalised
telemetry; stale selections hide cached results. No new collection, file schema,
automatic ranking or tuning is introduced. See
[OBSERVATION_COMPARISONS.md](OBSERVATION_COMPARISONS.md). Ally acceptance remains pending.

v0.3.4 strengthens the optional adviser: real observation/cooldown time gates, stale
advice retraction and persist-before-apply/undo. Accepted advice saves a validated
Previous setup for rollback after app restart; failed writes keep current tuning and
pending actions. See [NEXUS_INTELLIGENCE.md](NEXUS_INTELLIGENCE.md). Automatic tuning,
trial evaluation and measured original Ally gains remain unimplemented/unverified.

v0.3.3 adds explicitly saved local observation history. Bounded counters use the
existing diagnostics gate while advice is enabled; idle review saves up to eight
typed records to a separate private file. No uploads, automatic ranking or tuning
uses this history. See [OBSERVATION_HISTORY.md](OBSERVATION_HISTORY.md). Original Ally
telemetry and controller acceptance remain pending; no hardware gains are claimed.

v0.3.2 adds optional remembered source/power profile prompts before fresh dashboard
launches. Manual acceptance, current-settings override and cancellation protect user
choices; reconnect and sleep recovery retain the original flow. Known power evidence
is required and Wi-Fi is not inferred. See [PROFILE_MATCHING.md](PROFILE_MATCHING.md).

v0.3.1 adds manual local session profiles and persistent Previous setup rollback.
Requests are reviewed and applied only while idle; unrelated settings and manual
edits are protected. Fixed typed slots store no network/account identifiers. See
[SESSION_PROFILES.md](SESSION_PROFILES.md). Automatic selection/learning remains planned.

v0.3.0 begins Phase Two with optional local Nexus Intelligence advice. It observes
existing telemetry, requires explicit acceptance after disconnecting and supports
session-only undo without overwriting manual changes. Automatic tuning, learned
profiles and comparative calibration remain planned. See
[NEXUS_INTELLIGENCE.md](NEXUS_INTELLIGENCE.md).

v0.2.0 is the consolidated Phase One software milestone: native measured network
inputs, independently gated pacing/recovery/bitrate policies, truthful presentation
capabilities and boundaries, supported KDE refresh with independent rollback,
background/priority lifecycle improvements and GitHub report 401 recovery.
The working native path is preserved. Experiments remain off by default.

[Phase One completion and acceptance](PHASE_ONE_COMPLETION.md) records implemented
features, unsupported capabilities and owner hardware tests. Gamescope refresh
switching, actual compositor/display timing and measured Ally performance are not
claimed. Follow the release checklist before choosing new defaults.

v0.1.42: coherent playback revisions and stream-epoch
admission prevent old queued Smooth output from replacing newer direct output across
mode changes. Identical settings preserve scheduling; new contexts clear old cadence
and backlog. Local validation: 982 Rust tests and nine packaging tests pass, with
formatting/clippy passing under the existing macOS warnings. Original Ally
transition/reconnect acceptance remains pending. v0.1.42 was published after
pre-merge Linux CI and package validation passed. See its release checklist.

v0.1.41: discard pre-pause decoded pacer backlog when a
replacement arrives after the existing idle-reset threshold. Reproductions fail before
and pass after the fix, including resource lifetime and 199/200 ms boundary coverage.
Local validation: 978 Rust tests pass; formatting/clippy pass with existing macOS
warnings. v0.1.41 is published with successful Linux CI and validated AppImage/Flatpak
packages; original Ally pacing acceptance remains pending. This change is separate from the v0.1.40 comparison binaries and does not establish the cause of the
owner's visible pause or a measured hardware improvement.

v0.1.40 adds an explicit stable-build chooser for AppImage rollback/reinstall, using
exact selected tags and the existing checksum/atomic replacement path. It also adds
local input sampler/channel/handshake/enqueue diagnostics. The owner reports Remote
Play input fails in GTA VI while NexusOS menus and Cloud Gaming (including A) work.
Later testing found Xbox dashboard sticks/B work but A does not; reconnecting and
tapping did not restore it. A guide-policy-change suppression defect is reproduced
and fixed, but its relationship to the owner incident remains unconfirmed. No new
incident export has been received. On December 2 a later all-input failure persisted
across the owner's build comparison, then cleared when the controller connected directly
to the Xbox was turned off (the TV was also being used during testing). This is the
observed resolution of that later case; the earlier button-specific report and the
separately reproduced Guide+A defect are not thereby proven to have the same cause.

v0.1.40 retains bounded connection setup milestones for the latest four orchestrator
attempts, with explicit retry/failure/stop outcomes and stale timing-update guards.
Detailed stats shows the latest reached stage; Save logs and opt-in reports retain
numeric history after disconnect. Earlier authentication, retry delays and first
video/display timing remain outside these measurements. No startup or battery gain
is claimed; owner hotspot/home comparison remains pending (CHANGELOG checklist).
Local validation: 976 workspace Rust tests and nine packaging tests pass; formatting
and workspace clippy pass with existing macOS warnings. Linux/package gates remain
required before publication.

v0.1.39 adds observation-only nominal RTP mapping with bounded wrap/reorder/reset
handling; playback scheduling remains unchanged. Startup requested size, accepted
decoded size and local FSR output are separate, and the input-gap label explains
its retained ~5-second window. Manual reporting now shows immediate feedback/status,
queues previewed data and preserves attempt guards; Save logs includes the structured
report without GitHub setup. See CHANGELOG for the physical checklist. Local validation: 964 workspace Rust tests
and nine packaging tests pass; formatting and workspace clippy pass with existing
macOS warnings. Linux CI/package validation remain required publication gates.

Latest owner observations: the latest installed build sustained hotspot Remote Play,
but startup was slower than the website and the HUD showed 720p → 1440p FSR. Selected
profile was uncertain; no timed comparison or new export establishes the negotiated
request or cause. A local visible picture pause coincided with a retained 415 ms
input maximum. Preview opens a report, but Submit showed no feedback and no issue
was found when checked. Upload failure and stutter causes remain unconfirmed; the
new reporting feedback and local export path need original Ally validation. These
observations do not establish measured battery savings or complete timing acceptance.

v0.1.38 observes mailbox acquisition/handoff and CPU GPU-preparation work, counts
unread overwrite/clear events, and rejects verified stale generations at mailbox and
queued render boundaries. Already submitted GPU/compositor work and unknown metadata
retain existing behaviour. CPU preparation is not GPU execution/display timing;
original Ally acceptance remains pending. Local validation: 946 workspace Rust tests
and nine packaging tests pass; formatting and workspace clippy pass with existing
macOS warnings. Linux CI and package validation remain required release gates.
See the current CHANGELOG test checklist.

v0.1.37 preserves native decoder source context through delayed/reordered output,
fallback, the existing pacer and mailbox. Mapped/unknown counts are exposed without
inventing display timing. Real H.264 B-frame content and native macOS callback tests
validate association; original Ally VA-API acceptance remains pending. Release automation
now requires an explicit current-version device test checklist and rollback instructions.
Local validation: 939 workspace Rust tests and nine packaging tests pass; formatting
and workspace clippy pass with existing macOS warnings. Linux CI/package checks are
required release gates. See CHANGELOG and
[measurement boundaries](PERFORMANCE_INSTRUMENTATION.md).

v0.1.34 adds one-shot xHome HTTP 401 credential recovery and tracks each selected
Wi-Fi activation through NetworkManager rather than the departing adapter state.
Mock HTTP/state regressions cover these paths; physical Ally retesting is pending.
On December 1 the owner reported normal connection after reconnecting in Desktop
Mode, while the hotspot still times out before peer confirmation. A subsequently supplied export is from v0.1.32: both failed attempts receive
SDP/ICE responses but remain in ICE Checking until Failed; an earlier successful
stream reaches ICE Connected. A newer v0.1.33 export subsequently confirmed that both LegacyPreferredFamily and
BrowserCompatible attempts stall in ICE Checking. It also captured the 401 errors,
an adapter-incompatible saved Wi-Fi profile, and rapid console-list retries.
v0.1.34 filters saved profiles by the adapter’s AvailableConnections and preserves
retry backoff across in-flight loads. Later owner testing confirmed initial v0.1.34 hotspot playback, as detailed below.

v0.1.35 addresses a reproduced full video jitter-queue stall and upgrades the
native WebRTC stack to 0.21.2 after two ICE interoperability reproductions failed
on 0.21.1 and passed on 0.21.2. Automatic Wi-Fi tuning now prechecks authorization
without interaction, bounds helper execution, and matches canonical helper paths.
The owner subsequently confirmed Edge and native v0.1.34 hotspot connections, but
native startup was slow and a later video stall triggered an unsuccessful reconnect.
The new export shows RTP continuing while assembly/decoder progress stops; the
queue fix is consistent with that symptom, but queue fullness was not captured.
New-build hardware acceptance, sustained hotspot playback, and measured gains
remain pending; this does not establish the cause of every prior ICE failure.

The complete 52-section evolution brief was reconciled on December 1. The next
increment instruments decoded callbacks, optional pacer releases and mailbox publish
cadence independently, with bounded non-blocking producers and ongoing silence.
This is measurement infrastructure, not an asserted pacing or battery improvement.
See [instrumentation boundaries](PERFORMANCE_INSTRUMENTATION.md) and the refreshed
[roadmap](ROADMAP.md). Local validation: 747 selected Rust tests and six packaging tests pass; workspace
clippy and formatting pass with existing macOS warnings. Linux CI and package
validation remain required release gates, reported by the linked GitHub workflows.

The owner reports working Remote Play on physical original ROG Ally hardware, with
occasional video stutters. The feature table below is the original implementation
inventory; its validation markers are not a new hardware acceptance report. See the
[current audit](STREAMING_AUDIT.md) and [evolution plan](ROADMAP.md#evolution-plan).
v0.1.25 adds bounded stage cadence/decoder timings and idle-worker improvements;
these are incremental enhancements, with no measured battery-life claim.
v0.1.26 adds mesh association diagnostics and corrects connected AP signal/band
reporting. An upstairs connection recovered after restarting; the cause is unconfirmed.
v0.1.27 adds bounded stutter observations, controller markers and opt-in public GitHub
issue reports. See [setup and privacy](STUTTER_REPORTING.md). Mock upload and local
controller tests cover the implementation; Ally/keyring/live-upload validation remains.
v0.1.27 also fixes update relaunch supervision: after teardown, Gaming Mode uses
process replacement so the session wrapper keeps waiting instead of starting Steam.
An update initiated by an older running version can still require one manual reopen.
v0.1.28 removes paused-controller polling and no-work report timers. Active input
cadences are preserved; total battery savings have not been measured on hardware.
v0.1.29 adds a Settings category hub, separate Game/Quick Settings guide pages,
clear update stages and browsing recovery actions. Controller reachability and
native rendering are tested; physical Ally UX validation remains outstanding.
v0.1.30 fixes nested-rail D-pad scrolling and dashboard B/Back routing, preserves
Search and game focus on return, isolates overlay input, and adds bounded cancellable
wake-and-connect intent. Deterministic UI/state tests cover the reported regressions;
The owner subsequently reported that the new build worked well. Detailed live-wake
coverage and measured performance/battery acceptance remain pending.
v0.1.31 separates observed packet assembly from ordered-release waiting and carries
RTP/transport-clock evidence into paired decoder-input timing. It does not associate
identity with decoder output, pacing, mailbox or display; device power/timing
measurements remain pending. It also adds explicit credential accessibility checks
and an opt-in private device token copy for Desktop/Gaming Mode wallet differences,
plus visible first-video status and bounded Remote Play startup keyframe requests.
The owner reports no Xbox picture over an iPhone/Optus hotspot (Xbox NAT Open);
root cause remains unconfirmed pending local logs and physical retesting.
v0.1.32 implements optional bounded session traversal hints in the native Remote
Play pipeline, preserves baseline fallback/cloud settings, and stops falsely
reporting Connected after the peer wait expires. Cancellation and fake/local
transport coverage validate the implementation; live Ally/hotspot acceptance is pending.
v0.1.33 adds a native browser-compatible ICE envelope/all-family retry after an
unconfirmed home peer, within the existing attempt budget; initial/cloud defaults
are retained. B/Back cancels connecting/failed views, with live B input preserved.
It also stops real failed sessions' keepalive, statistics/input timers, peer and
host media without replacing their errors with Disconnected. Tests cover idle
traffic after failure, late callbacks/progress, stale cleanup and fresh sessions.
The owner subsequently retested v0.1.32 on the hotspot and reached a peer timeout
(session started, no confirmed network path); the WAN issue remains unresolved.
The sign-in cancellation fixture now avoids its virtual-clock/OS-thread race;
authentication behavior is unchanged. No hardware battery-life gain is claimed.
Existing reconnect, frame pacing, Wi-Fi settings/tuning and quick connect are already
implemented; they must be extended rather than rebuilt.

Legend: ✅ implemented and covered by automated tests · 🧪 implemented, needs real-hardware /
live-service validation · 🚧 in progress · ⏳ planned

## Completed

| Feature | State |
| --- | --- |
| Research of reference projects, licences, pinned commits | ✅ (THIRD_PARTY_NOTICES, ADRs) |
| Cargo workspace, CI (fmt, clippy, tests, cargo-deny, smoke, screenshots) | ✅ |
| Microsoft device-code sign-in, Xbox/XSTS/GSSV tokens, refresh, keyring storage | ✅ engine tests · 🧪 live |
| Gamertag/gamerpic, console list, power state, wake | ✅ parsing/requests · 🧪 live |
| Cloud catalogue, artwork, categories, search, favourites, recently played | ✅ · 🧪 live |
| Cloud Gaming sessions (queue, connect, WebRTC, H.264, Opus, input, rumble) | ✅ engine · 🧪 live |
| Remote Play sessions (xHome) on the shared engine | ✅ wiring/tests · 🧪 live |
| VA-API decode with automatic software fallback; FSR upscaling | ✅ headless · 🧪 Ally |
| Xbox-style dashboard: Home, Cloud Gaming, My Xbox, Library, details, search (on-screen keyboard), Settings | ✅ |
| Controller-first navigation, focus restore, reachability test, LB/RB/X/Y/View | ✅ |
| NexusOS guide (return, home-while-streaming, volume, brightness, performance, diagnostics, disconnect, exit) | ✅ · 🧪 |
| No input leak while the guide/dashboard is over a stream | ✅ logic · 🧪 |
| ROG Ally Command Center / Armoury Crate (Guide+A chord) / M1–M2 paddles / View+Menu | ✅ logic · 🧪 Ally |
| Streaming profiles (Battery saver, Balanced, Maximum quality, Custom) | ✅ |
| Diagnostics overlay with measured values; sanitised report export; rotating logs | ✅ |
| Platform: battery, Wi-Fi, brightness (logind), volume (PipeWire), power profiles, InputPlumber/hhd detection | ✅ fixtures · 🧪 Ally |
| Ambient RGB (static, match game artwork, match screen) via sysfs or hhd | ✅ fixtures · 🧪 Ally |
| UI sounds (synthesised) | ✅ |
| AppImage (static minimal FFmpeg, host GPU drivers), Flatpak manifest | ✅ CI · 🧪 Bazzite |
| User-local installer, updater, uninstaller, Steam shortcut | ✅ temp-HOME tests · 🧪 Bazzite |
| Optional NexusOS Gaming Mode session with Steam fallback, safe mode, recovery | ✅ tests · 🧪 Bazzite |

## Known limitations

* Remote Play has owner-reported hardware validation; repeatable timing, battery,
  thermal and compositor measurements are still needed. Cloud and experimental paths
  require their own validation.
* DMA-BUF zero-copy video is experimental and off by default (Settings › Streaming); not
  yet verified on the Ally. The default path copies VA-API frames through system memory.
* Remote Play cannot start a specific game on the console (not a Remote Play capability).
* No TURN relay: some strict-NAT networks can't do out-of-home Remote Play.
* Refresh changes require a detected supported, restorable interface; unsupported
  sessions expose no active switching control. TDP control needs steamos-manager
  (Bazzite 45+); not yet verified on the Ally.
* Flatpak: no system volume control, no direct LED access, no installers (documented).
* Steam Gaming Mode keeps Command Center/Armoury Crate; use View+Menu or M1 there.
* Sleep/wake: the stream is ended before sleep and restarted after wake (logind
  `PrepareForSleep`); not hardware-verified.

## Outstanding blockers

None for building and packaging. Validation needs a ROG Ally, an Xbox account with
Cloud Gaming, and an Xbox console — see [TESTING.md](TESTING.md).

## Hardware testing required

All 🧪 rows; the checklist is in [TESTING.md](TESTING.md#real-rog-ally-hardware-checklist).

## Next priorities

1. Hardware validation feedback loop (v0.1.x fixes).
2. Verify on the Ally: zero-copy video, power limit, sleep/wake reconnect, in-app updates.
3. Touch-first polish (larger hit targets in the guide; swipe rails).
4. Additional library providers (Steam installed games first).
