# Roadmap

| Milestone | Scope | State |
| --- | --- | --- |
| 0 — Research & architecture | reference repos, licences, protocol notes, ADRs, workspace, CI, first build | ✅ done |
| 1 — Authentication | sign-in, Xbox tokens, secure storage, profile, console discovery, cloud catalogue | ✅ implemented · awaiting live validation |
| 2 — Remote Play PoC | connect to a physical Xbox, video/audio/input, clean disconnect, AppImage | ✅ implemented · awaiting hardware validation |
| 3 — Cloud Gaming | catalogue, launch, queue, errors, shared engine | ✅ implemented · awaiting live validation |
| 4 — Complete dashboard | Home, Cloud, My Xbox, details, search, favourites, recents, guide, settings | ✅ implemented |
| 5 — Performance & reliability | VA-API (done), profiles (done), diagnostics (done), rumble (done), **zero-copy DMA-BUF**, **suspend/resume**, battery measurements | 🚧 |
| 6 — Bazzite integration | desktop install, Steam shortcut, hardware integration, optional session, recovery | ✅ implemented · awaiting hardware validation |
| 7 — Production release | hardware-validated v1.0, security review, docs, licence audit | ⏳ after validation |

## Current owner priority — target v0.9.0 (social and UX shipped in 0.9.0; startup follows)

Chosen 2026-12-06 after v0.8.0 was published: Social part 2, UX polish round 2 and
faster Remote Play start. Library providers (Heroic/emulators) and audio stay later.

- [x] Social part 2: friend profile pages (gamercard, recent games, achievement
  comparison), "friends play this" on game pages, opt-in friend-online toasts that
  respect Do Not Disturb and gameplay, friends/achievements pages inside the guide
  without leaving the stream. Read-only, on demand, rate-limited as in v0.8.
- [x] UX polish round 2: one shared full on-screen keyboard (search, Wi-Fi, PC address),
  toggles with their description inside the row, customisable Home sections, a richer
  game page, smoother page transitions (respecting Reduced motion).
- [ ] Faster Remote Play start: use the retained setup-stage timings from an owner Save
  logs export (home Wi-Fi and hotspot) to remove the slowest waits, keeping today's path
  as a fallback; compare matched before/after timings on the Ally.
  v0.9.2 polls each setup step sooner (no limit shortened) and bounds stale-session
  cleanup; v0.9.3 adds an opt-in pre-start check on Play focus. Matched Ally timings
  remain open.
- [x] v0.9.3 opt-in Remote Play options (all off by default): bitrate request (25–50
  Mbps), H.264 High profile with standard-profile fallback on retry, faster repeat
  NACKs under 20 ms round trips. Ally comparison pending.
- Release gates as before: exact-head CI, package checks, Ally checklist and rollback.

## Current owner priority — target v0.8.0 (published 2026-12-06)

Updated 2026-12-06: the owner reported v0.7 working and asked for v0.8 covering Xbox
social, polish and a premium, clearer interface; gameplay recording is not wanted.

- [x] Premium visual refresh across Home, Cloud, My Xbox, Library, Settings and guide.
- [x] Menus and steps that make sense: grouped Settings home and long pages, primary
  action focused first, secondary sources below content.
- [x] Read-only friends/presence and achievements (Phase four, first part).
- [x] High contrast, menu A/B swap, repeat speed (Phase eight).
- [x] Unclean-shutdown prompt and idle-redraw regression test.
- [ ] Ally acceptance and live-service confirmation of the social endpoints.

### Previous milestone — v0.7.0

Updated 2026-12-05: v0.6.0 is published (PR #31), with all five downloads verified.
The owner authorised continuing through a completed v0.7 release. Audio remains last.

- [x] Optional private, account-bound connected-session memory and a reviewed Home
  Continue Playing flow, rechecking source availability and settings before launch.
- [x] Cancellable sleep/wake recovery that respects authentication, new user intent,
  network readiness and local-game/provider constraints.
- [x] Controller-friendly UI scaling, reduced motion and static dashboard backgrounds;
  avoid background artwork work in Endurance on battery without changing video quality.
- [x] Notification-category toast preferences with bounded local history retained.
- [x] Local persistence/privacy/lifecycle/navigation tests, 24 packaging checks and
  native visual review. Hardware tests and v0.6.0 recovery are in CHANGELOG.
- Publication requires exact-head Linux CI and AppImage/Flatpak preflight before
  merge/tag, then verification of all downloadable release assets.

Hardware acceptance remains separate. Resume restores connectivity/context, not remote
memory. No automatic launch after application restart. Each release includes Ally tests
and rollback. No measured battery or latency gains are inferred from simulations.

### Previous milestone — v0.6.0

Updated 2026-12-05: v0.5.0 is published (PR #30). The owner authorised
continuing through a completed v0.6 release. Audio enhancement remains last.

- [x] On-demand source-frame screenshots, bounded background PNG encoding and
  a controller-accessible gallery with preview and reviewed deletion.
- [x] Bounded local notification history, Do Not Disturb and session/battery/update
  events using existing observations, without new idle polling or uploads.
- [x] Bounded native PC reconnection with fresh launch credentials and explicit
  cancellation; preserve working Xbox recovery and input isolation.
- [x] Deterministic privacy/filesystem/lifecycle/navigation tests and native visual
  review. Current-version Ally tests and previous-version recovery are in CHANGELOG.
- Publication policy: exact-head Linux CI and AppImage/Flatpak preflight must pass
  before merging/tagging; verify all downloadable asset digests afterward. Release
  and job results are recorded in GitHub Actions/PR #31.

Hardware acceptance is separate. Screenshots are the decoded source picture;
recording/replay, social notifications and PC discovery remain later increments.
No claimed battery savings without physical measurements. Screenshot work occurs
only on an explicit request; gallery inspection is on demand.

### Previous milestone — v0.5.0

Updated 2026-12-05: the owner requested continuing until v0.5.0 is ready. Keep
new audio expansion last. Complete incremental controller/system-management work,
then native Sunshine/Moonlight-compatible PC streaming, measured-cost image
improvements and provider extensions. Do not replace the native Xbox path or claim
hardware validation from simulations. High-risk additions stay opt-in. Each release
must include concrete Ally tests and rollback instructions.

v0.5.0 software scope (release/package gates and hardware acceptance are separate):

- [x] Audit/pin native PC protocols and licences; exact vendored-source hash inventory.
- [x] Native host control, PIN proof, private trust/store, on-demand Library provider.
- [x] Shared decoder/RTP timing/mailbox/pacer/GPU/audio and exclusive controller input.
- [x] Cancel/failure/disconnect/return-to-Xbox handling, source-specific diagnostics.
- [x] Reversible Native / FSR gentle / FSR crisp image controls; current settings retained.
- [x] Investigate frame-generation requirements/licensing; keep it unimplemented until
  a suitable image-only experiment can be timed and validated. No inactive toggle.
- [x] Local workspace/controller/privacy/protocol tests and native UI visual review.
- Release policy: require exact-head Linux CI and AppImage/Flatpak preflight before
  publication; verify all published assets/checksums afterward.
- [ ] Actual Sunshine-PC/original-Ally streaming, quality and energy acceptance.

Further provider work: PC discovery/Wake-on-LAN, broader provider
integration, measured GPU-budget policies and image-only optical-flow experiments.
Initial bounded established-session recovery is added in v0.6. Do not mark remaining
provider work or the whole evolution brief complete from these releases.
Audio enhancement remains last. [PC scope](PC_STREAMING.md), [image scope/research](IMAGE_ENHANCEMENT.md).

### Previous milestone — v0.4.0

Updated 2026-12-04: new audio work is the lowest priority and is deferred until the
remaining non-audio evolution work. Preserve existing working audio and fix regressions.
The target is a validated v0.4 independent-shell milestone, delivered through small
working increments rather than a version-only bump. Physical Ally acceptance remains
separate from software validation.

v0.4.0 software scope (hardware acceptance pending):

- [x] Explicit Adaptive/Performance/Balanced/Endurance streaming power modes; Manual
  remains default, Adaptive is experimental and needs supported fresh evidence.
- [x] On-demand filesystem capacity and reviewed artwork-only cleanup.
- [x] Offline dashboard; opt-in installed Steam discovery, supported launch and
  experimental own-X11-session window focus/return. No process/play-time inference.
- [x] On-demand BlueZ discovery, no-PIN selected-device pairing, connect/disconnect,
  reported battery and reviewed Forget. No idle poll or default-agent replacement.
- [x] Read-only Bazzite deployment status, with separate application updates.
- [x] Previous AppImage retention, independent recovery and bounded startup rollback.
- [ ] Original Ally acceptance: controlled energy comparison, device/focus/escape,
  cold boot and Gaming Mode update/rollback tests in the release notes.

Subsequent independent-shell increments still need full Bluetooth PIN/passkey entry, supported native system update progress/cancellation, advanced
controller calibration, broader storage actions and additional launch environments.
Read-only deployment visibility is not complete Bazzite update management.

Automatic calibration, advanced providers/interpolation and remaining Xbox experience
features remain tracked below; v0.4 is not a claim that every later roadmap phase is done.
Audio DSP/profile/device expansion is last, regardless of historical phase numbering.

## Remote Play outside the home

The [native WAN audit](REMOTE_PLAY_WAN_AUDIT.md) records the phone/browser comparison,
verified traversal configuration gaps and the next native implementation/acceptance
steps. Remote Play remains inside NexusOS; the website is a diagnostic reference.

## Maintenance

* Recheck dependency advisories in cargo-deny. Its existing explicit exception for
  unmaintained chrono (RUSTSEC-2026-0543) is not a failing security check; migration
  to jiff remains planned and must be validated against current expiry/date behaviour.

## Historical follow-ups (rescheduled in the evolution plan)

* Library providers: Steam (installed games via `steam://rungameid`), Heroic (Epic/GOG),
  emulators (EmulationStation/ES-DE launch), each behind `providers::LibraryProvider`.
* Locally installed PC Game Pass titles (explicitly out of scope for the initial release).
* Achievements and friends (Xbox Live social APIs; included in the evolution plan below).
* Display refresh-rate selection inside gamescope; per-game performance profiles.
* Localisation of the NexusOS dashboard strings.

## Evolution plan

Reviewed 2026-12-01 against `cb45e3a` / released v0.1.35 and the complete
52-section evolution brief. The milestones above record the original
delivery plan. This section tracks the advanced streaming and gaming-shell brief.
Evidence and measurement boundaries: [STREAMING_AUDIT.md](STREAMING_AUDIT.md).

### Audit and baseline

- [x] Connect this workspace to the existing repository and fetch branches/tags.
- [x] Inspect workspace, architecture, five ADRs, release history, CI, packaging,
  updater, tests and the principal streaming paths.
- [x] Verify current published release and successful baseline GitHub workflow runs.
- [x] Correct misleading submission/presentation labels in the first working change.
- [x] Record existing functionality and documentation drift.
- [x] Complete Linux CI (clippy, tests, packaging and headless rendering) and
  validated AppImage/Flatpak release builds for v0.1.25 with the pinned toolchain.
- [ ] Capture original ROG Ally baseline: 60/120 Hz, power/thermal state, network
  type, negotiated stream settings, input latency and long-session frame timing.
- [ ] Refresh upstream research per implementation slice: record current commit,
  licence, relevant pattern and compatibility before incorporating any code.

### Phase one — streaming performance and reliability

v0.2.0 completes the Phase One software milestone for brief sections 5–14.
See [PHASE_ONE_COMPLETION.md](PHASE_ONE_COMPLETION.md) for the per-section inventory,
measurement boundaries, capability gates and owner acceptance checklist.

- [x] Bounded stage instrumentation, native RTT/jitter, keyframe/audio/resource evidence.
- [x] Rolling stutter events, concurrent possible contributors, marker/export and report authentication recovery.
- [x] Four optional RTP-clock pacing modes with bounded adaptation and deterministic timing simulations.
- [x] Optional adaptive jitter recovery, bounded NACKs and preserved reference/IDR integrity.
- [x] Network-evidence bitrate hysteresis/cooldowns and profile-bounded user ceilings.
- [x] Actual configured surface mode/capabilities, safe presentation choices and latency preference.
- [x] Supported KDE refresh matching/preview/independent rollback; refuse unsupported Gamescope changes.
- [x] Existing native decode/colour/readback audit, optional zero-copy fallback and regression coverage.
- [x] Background workload reduction, priority verification/restoration and passive network diagnostics.
- [ ] Owner acceptance: matched home/hotspot timing, presentation/refresh/VRR/decoder matrix, marked reports, long-run audio, load and battery measurements.

Actual compositor/display feedback and safe Gamescope refresh switching are blocked
by missing supported interface contracts, not implemented by estimating or guessing.
Per-network learned preferences are Phase Two. No measured hardware gains or
universal strict-NAT connectivity are claimed. Keep v0.1.42 for comparison/rollback.
Reports are reviewed only when requested; no scheduled review is configured.

### Phase two — Nexus Intelligence

First increment: v0.3.0 provides an opt-in local adviser with three preferences,
30-fresh-observation evidence, conservative explanations, explicit idle acceptance,
manual-override protection and session-only undo. See [NEXUS_INTELLIGENCE.md](NEXUS_INTELLIGENCE.md).
v0.3.1 adds reviewed manual session profiles and persistent Previous setup rollback,
with typed local storage and no network identifiers: [SESSION_PROFILES.md](SESSION_PROFILES.md).
v0.3.2 adds opt-in source/power preferences with guarded pre-launch confirmation:
[PROFILE_MATCHING.md](PROFILE_MATCHING.md). Automatic tuning, learned network matching
and comparative calibration remain planned.
v0.3.3 adds explicitly saved local observation history with bounded telemetry and setup
requests: [OBSERVATION_HISTORY.md](OBSERVATION_HISTORY.md). No automatic ranking or tuning
uses this notebook.
v0.3.4 strengthens adviser evidence with real observation/cooldown durations, retracts
stale advice, and persists Previous setup before explicit acceptance. Apply/Undo
retain their actions after failed persistence and reject pending wake/recovery.
Automatic trial evaluation and comparative calibration remain planned.
v0.3.5 adds read-only saved-observation comparisons with explicit matching-condition
confirmation, context/cadence guards, normalised rates and stale-selection rejection:
[OBSERVATION_COMPARISONS.md](OBSERVATION_COMPARISONS.md). No automatic ranking or
settings changes use these comparisons.


- [ ] Local deterministic optimiser with Responsiveness/Balanced/Smoothness, explicit
  overrides and explanations. Require observation windows, cooldown, hysteresis and
  rollback before automatic changes; avoid disruptive changes during play.
- [ ] Minimal local device/network/source/power profiles; opt out, reset and manual
  selection. Avoid unnecessary identifiers and telemetry uploads.
- [ ] Optional calibration outside normal gameplay with actual supported decode,
  pacing/presentation measurements and accept/reject recommendations.

Depends on reliable phase-one measurements; no synthetic hardware results.

### Battery efficiency — required across all phases

Minimise total battery energy while meeting the user's selected quality and latency
targets. Battery life is a primary acceptance measure, alongside smoothness and input
responsiveness. Optimise dashboard idle, connection setup, streaming and recovery;
do not limit this work to a lower-resolution preset.

- [x] Add passive bounded discharge observations and conditional remaining-use estimates
  in System settings (v0.3.6). No automatic tuning or measured gain;
  [sensor/estimate limits](BATTERY_MEASUREMENTS.md).
- [ ] Establish repeatable original Ally measurements: battery discharge watts/Wh,
  average and peak CPU/GPU load, temperatures, fan behaviour and frame timing. Separate
  battery power from APU TDP: a 7 W TDP setting does not mean 7 W total device draw.
  Estimate remaining runtime only from stable measured discharge and usable capacity;
  mark estimates and unavailable sensors clearly.
- [ ] Compare supported 60/120 Hz and VRR configurations for 60 FPS streams. Add an
  opt-in efficient refresh policy with rollback/restoration after validating smoothness.
  Offer brightness controls and clear user overrides; do not silently dim gameplay.
- [ ] Prefer validated hardware decode; measure standard VA-API against optional
  DMA-BUF including fallback costs. Avoid redundant uploads/conversions and keep
  textures/resources reusable. Confirm RGB/screenshots do not force CPU readback.
- [ ] Schedule rendering from new frames, input and visible animation deadlines; avoid
  continuous redraw of idle/hidden screens or rendering a stream faster than useful
  source/display cadence. Bound diagnostics, notification and background animation cost.
- [ ] Measure upscaling/sharpening/cleanup cost and bypass optional work for Battery
  Saver where it raises power without enough visual benefit. Keep interpolation off
  in efficiency presets unless device measurements demonstrate an acceptable tradeoff.
- [ ] Reduce/defer artwork/catalogue/update/social work during play; coalesce system
  polling, back off while idle and avoid repeated D-Bus/process launches. Retain
  essential battery/thermal warnings, controller handling, keepalives and reconnect.
- [ ] Measure ambient RGB sampling/LED power, rumble and UI/audio enhancement costs;
  expose opt-in efficiency controls with per-device/user overrides. Skip work entirely
  when features are disabled. Do not silently remove feedback or audio clarity.
- [x] Remove the RGB worker's periodic 50 ms timer while RGB control is disabled;
  wait for target/stop commands instead. Active fade cadence remains unchanged.
  This removes unnecessary wakeups; battery-life savings still need measurement.
- [x] Stop the disconnected streaming-input worker's no-op 125 Hz timer. Commands
  wake it immediately; connected gameplay retains its fixed 125 Hz schedule.
- [x] Park the paused dashboard controller worker on resume/shutdown signals instead
  of its 100 ms timer; preserve active UI and 125 Hz gameplay sampling. Reporting
  waits for commands when idle and real persisted retry deadlines when eligible.
  v0.1.28 adds deterministic pause/resume and deadline regressions; device power
  measurements remain outstanding.
- [x] Add supported streaming-only fixed power modes and conservative adaptive trials
  with evidence gates, ownership-preserving restoration, cooldowns and opt-out (v0.4.0).
  Fixed targets are explicit bounded preferences, not validated Ally efficiency results.
- [ ] Validate adaptive/fixed limits against real pauses, audio underruns, responsiveness
  and total energy; expand safe learned settings only after hardware evidence.
- [ ] Tune bitrate/resolution for energy as well as network quality. Compare 720p and
  1080p using actual negotiated settings; lower bitrate alone does not guarantee less
  decoder or display power. Preserve user quality overrides.
- [ ] Evaluate Wi-Fi power-saving tradeoffs using loss/retransmission/energy evidence.
  Existing streaming power-saving disablement addressed stalls; do not reverse it
  blindly. Restore the original network policy after streaming and test suspend/wake.
- [ ] Nexus Intelligence uses battery/AC/thermal state, observation periods and cooldowns
  to select proven efficient settings. Avoid profile oscillation and disruptive
  mid-session display/decoder changes; explain adjustments and allow opt-out/reset.
- [ ] Publish before/after comparisons at matched brightness, refresh, volume, network,
  game content, stream resolution/FPS, battery state and ambient temperature. Warm up,
  repeat runs, record variability and compare Wh per playback hour and stutter/latency
  distributions. No numerical battery-life improvement without physical measurements.

Already present: Battery Saver requests 720p/60, disables upscaling and prefers hardware
decode (`profiles.rs`); stream power-profile/TDP preferences and restore-on-exit logic
also exist. Audit and extend these implementations rather than creating competing
power managers. Any system change stays explicit, supported and reversible.

### Phase three — audio experience (deferred to last by owner priority)

- [ ] Diagnose application/PipeWire/mixer attenuation and existing speaker processing.
- [ ] Optional realtime-safe Rust EQ/compression/dialogue/bass/stereo/preamp chain,
  smooth transitions, clipping telemetry and final limiter. Original must bypass DSP.
- [ ] Original, Enhanced, Cinema, Night, Headphones and Custom profiles, with output
  awareness and conservative speaker tuning validated on original Ally hardware.
- [ ] Output/microphone selection, mute/volume, hotplug without ending video, drift,
  underrun/overrun diagnostics and guided quiet-speaker checks.

Acceptance: bounded callback work, no callback allocations/blocking, clean bypass,
safe peak behaviour and reversible explicit system changes.

### Phase four — complete Xbox experience

- [ ] Extend existing authenticated profile/account handling with fields actually
  available from the services; switching, sign-out, token recovery and entitlements.
- [ ] Read-only friends/presence/profiles/activity, then achievements and game-detail/
  guide integration. Respect privacy and poll conservatively; avoid duplicate toasts.
- [ ] Unified bounded notifications/history/centre, controller navigation, categories,
  Do Not Disturb and gameplay suppression; verify render cost while streaming.
- [ ] Smart Resume extends quick connect, recents and reconnect: restore source,
  preferences and connectivity after wake/network/restart with clear failure states.
  It cannot restore remote game memory or promise Xbox Quick Resume.
- [ ] Screenshots, recording and bounded 15/30/60-second replay. Investigate compressed
  H.264/audio remux first; preserve keyframe/parameter-set/timestamp/sync integrity
  across resolution changes and reconnect, and honour protected-content restrictions.
- [ ] Controller-friendly capture gallery with thumbnails, metadata, preview, delete,
  export and storage controls in standard user directories.
- [ ] Separately research supported invitations/messaging/party/voice/microphone;
  keep experimental until legitimate protocols and privacy behaviour are established.

### Phase five — advanced streaming

- [ ] Extend existing FSR with measured GPU sharpening/cleanup/upscaling profiles,
  colour accuracy, power budgets and bypass when costs outweigh benefits.
- [ ] Research optional 60→120 Hz interpolation and optical-flow/motion approaches;
  evaluate licence, artefacts, latency and GPU/power cost before implementation.

### Phase six — independent system management

- [ ] Audit cold boot, focus/input/audio/network ordering, suspend, desktop/Steam
  fallback and crash-loop recovery on supported Bazzite versions. Preserve user-local
  session installation and existing immutable OS infrastructure.
- [ ] Extend capability-driven controller settings: BlueZ pairing/device battery,
  display/VRR/refresh rollback, audio devices, power/charge limits, controller testing
  and supported calibration, storage/cache cleanup and personalisation. Hide unsupported
  actions; use existing services and narrow audited helpers with explicit consent.
- [ ] Bazzite update/version/progress/restart/rollback-deployment view using detected
  supported system tooling. Keep app updates separate; no automatic rebase/channel switch.
- [ ] AppImage free-space checks, previous known-good version retention, launch-health
  detection and rollback, interrupted updates, helper compatibility, and independently
  trusted signature verification. Existing same-release SHA256 is corruption detection.
- [ ] Independent recovery commands/UI: previous app, disable custom session, Steam,
  desktop, settings reset preserving auth, diagnostic export and uninstall. Test failures
  in isolated temporary homes; recovery must work when the main binary cannot start.

### Phase seven — universal library

- [ ] Extend the existing provider trait with capability-aware metadata/entitlements,
  installation and multiple play methods without merging incompatible editions.
- [ ] First additional provider: real installed Steam manifests/library folders/artwork,
  supported launching, recents/favourites, game exit/crash focus return to NexusOS.
  Retain Steam runtime/DRM; avoid unnecessary Big Picture transitions.
- [ ] Research native Sunshine/Moonlight-compatible discovery, pairing, Wake-on-LAN,
  app listing and streaming using shared media infrastructure with protocol separation.
- [ ] Preserve extension points for Epic/GOG, emulators and PlayStation streaming.
  Local PC Game Pass installation remains outside current scope.

### Phase eight — UX and accessibility

- [ ] Continue dashboard startup/animation/focus/artwork/spacing polish across seven-inch
  1080p, internal Gamescope resolutions, touch and external displays. Preserve the UI.
- [ ] Expand the existing guide into Home, active game, friends, achievements, captures,
  notifications, audio, performance, network and system; isolate remote input and restore focus.
- [ ] Extend existing quick connect/recents/favourites with useful local Continue Playing,
  installed games, friends playing, captures and settings recommendations. Allow section
  customisation; no ads or fabricated account/game state.
- [ ] UI scale, high contrast, reduced motion, colour-independent status, configurable
  navigation sounds/repeat timing/remapping and actionable errors. Full controller access.

### Cross-cutting acceptance and release series

- [ ] Complete SDR BT.709/full-limited range handling first. Research HDR only with
  verified source/transport/decode/compositor/display support; do not label the original
  Ally internal display HDR-capable.
- [ ] Reusable sanitised media replay and deterministic impairment fixtures, decoder/pacer/
  audio/controller/system/updater/recovery tests, plus Linux/UI/package validation.
- [ ] Security/privacy review of authentication, diagnostics and helpers; preserve GPL-3.0-only
  and compatible attribution. Record current source/licence before any upstream reuse.
- [ ] Matched physical tests with release instructions, expected benefit, risks, comparison,
  diagnostics and reversion. Do not substitute simulations for hardware performance evidence.

Suggested series are roadmap labels, not fixed promises: 0.2 streaming/audio/network;
0.3 Intelligence/Xbox/capture; 0.4 independent system/recovery/Steam; 0.5 advanced
providers/upscaling/interpolation; 1.0 only after comprehensive device acceptance.
Continue small working increments from the actual release rather than jumping versions
for unfinished features. Existing authorised release workflow remains in use: mandatory
checks must pass before merge/tag/publication, experimental features default off.

### Current next increment — output instrumentation

- [x] Verify released v0.1.35 source, assets and successful Linux CI/release baseline.
- [x] Review workspace, all five ADRs, media/pacer paths, tests, packaging and updater.
- [x] Add independent bounded decoded callback, optional pacer release and mailbox
  publication observations, microsecond-resolution interval percentiles, observed FPS,
  ongoing silence and telemetry omission counts. No frame identity/display claims.
- [x] Expose pacer queue evictions separately from input overflow.
- [x] Local validation: 747 selected Rust tests, six packaging tests, formatting and clippy.
- Linux CI, licence/advisory checks, smoke tests and AppImage/Flatpak build validation
  are required gates in the existing release workflow; see the milestone PR/run results.
- [ ] Physical comparison on Ally, including hotspot game loading and permission prompts.
- [x] v0.1.37: native decoder input/output association through fallback/pacer/mailbox,
  bounded unknown-on-miss metadata, corrected delayed-output input timestamps and
  deterministic B-frame/duplicate/RTP-wrap/reset tests. Physical VA-API validation pending.
- [x] v0.1.38: mailbox acquisition/residence, atomic unread overwrite counters, CPU
  GPU-preparation observations and known stale-generation rejection at mailbox/render
  boundaries. Physical acceptance and in-flight reset race validation remain pending.
- [x] v0.1.39: nominal RTP-clock observations at accepted publication; wrap, discontinuity,
  reordering, fractional timing, long-run and ±100 ppm simulated drift tests. No active
  timestamp scheduling or drift compensation yet. Separate requested/decoded/upscaled
  resolution, explain retained input maxima and improve manual-report feedback/export.
- [x] v0.1.40: explicit stable AppImage build chooser for manual rollback/reinstall;
  local input-path diagnostics. The owner's later all-input failure cleared after
  turning off the Xbox-connected controller; earlier button-specific attribution remains open.
- [x] v0.1.40: bounded setup milestone history across retries, exported independently
  of rolling logs. Pre-attempt authentication and first video/display timing remain open.
- [x] v0.1.41: clear obsolete decoded pacer backlog when a
  replacement arrives after the existing idle reset. Deterministic reproduction and
  resource-lifetime tests cover the change; original Ally acceptance remains pending.
- [x] v0.1.42: coherent pacing revisions and stream-epoch
  checks at the shared sink; discard obsolete queued output across Smooth off/on and
  reset the inherited cadence on playback/stream changes. Hardware acceptance pending.
- [x] v0.2.0: independent launch/publication evidence, optional timestamp pacing and
  actual configured surface/queue observations. Compositor feedback remains unavailable;
  hardware power comparison remains an acceptance test.

## UX evolution — v0.1.29

- [x] Replace the long Settings page with a controller-friendly category hub and Back navigation.
- [x] Separate guide Game/Quick Settings actions; retain return-to-play and direct quick-access entry.
- [x] Show truthful download, verification and installation states; defer restart during gameplay.
- [x] Add actionable browsing empty/error states, filter reset and Remote Play diagnostic actions.
- [x] Display report status beside setup; show feedback after a controller stutter marker.
- [ ] Validate controller flow and text at original Ally scale, including device brightness/volume controls.
- [ ] Continue frame identity propagation and separation of packet assembly from ordered release wait.

## Navigation and connection UX — v0.1.30

- [x] Reproduce/fix nested horizontal-rail scroll requests not reaching vertical pages.
- [x] Route controller B/Escape through dashboard Back; preserve game/search context.
- [x] Keep guide input and Back within the top overlay; remove hidden browse targets.
- [x] Offer visible wake cancellation and enforce a 45-second foreground wait deadline.
- [x] Clear stale wake intent on competing gameplay/sign-out; block duplicate wake requests.
- [x] Owner reported the v0.1.30 build worked well after the navigation fixes.
- [ ] Complete the detailed physical-control/live-wake matrix and measured power checks.

## Input timing observations — v0.1.31

- [x] Separate observed packet assembly time from waiting behind earlier incomplete AUs.
- [x] Carry raw RTP timestamp and transport-clock observations through accepted decode inputs.
- [x] Pair source metadata with bounded queue/call samples; filter old decoder generations.
- [x] Include bounded latest-input context and stage summaries in opt-in stutter reports.
- [x] Native source association implemented in v0.1.37; byte-stream/unsupported cases
  remain unknown. Timestamp-based pacing is independently optional in v0.2.0.
- [ ] Continue propagation through pacing, mailbox, GPU and actual compositor feedback where supported.

## Release hardware instructions — v0.1.37 onward

- [x] Require current-version Ally testing and risks/rollback sections before release builds.
- [x] Preserve the checklist in published notes through the existing CHANGELOG extraction.
- [ ] Owner validates each release when available; keep physical results separate from CI.
