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

The consolidated completion pass is tracked in [PHASE_ONE_COMPLETION.md](PHASE_ONE_COMPLETION.md),
including the GitHub reporting authentication fix and explicit hardware-only gates.

v0.1.27 increment: bounded one-Hz stutter observations, retained pre/post-event context,
configurable thresholds and controller markers; structured, opt-in public GitHub issue
submission with OS-keyring credentials, gameplay deferral and persistent upload caps.
See [STUTTER_REPORTING.md](STUTTER_REPORTING.md). Reports distinguish available decoder
output from delivery after pacing, and preserve Unknown rather than inventing a cause.
Actual display timing, full RTP identity and measured Ally battery impact remain open.
Review submitted issues when requested; no scheduled reviewer is configured.

v0.1.26 increment: truthful mesh AP signal/band, current association/IP details,
saved BSSID-lock warning, explicit Wi-Fi reconnect and bounded identifier-free
association/address-change history. ASUS upstairs Remote Play behaviour remains a
hardware/network validation item; no speculative transport defaults are changed.

v0.1.25 increment: bounded 256-interval assembly/submission cadence statistics,
independent assembly/decoded-output rates, paired queue-wait/decode-call timings,
bounded pacer input with overflow diagnostics, and truthful HUD/health-log labels.
The existing engine and default streaming settings are preserved. End-to-end RTP
identity, actual compositor timing, event attribution and new pacing modes remain next.

1. **Truthful end-to-end telemetry.** First correct existing labels; then propagate
   RTP identity/timestamps through assembly, decode, pacer, mailbox and GPU work.
   Separate assembly duration from waiting behind earlier incomplete frames and queue
   wait from decode execution. Add bounded per-stage interval distributions (average,
   p50/p95/p99/max), independent FPS, queue/counter events, audio health and measured
   resource metrics. Report unavailable compositor/display feedback explicitly.
2. **Stutter diagnostics.** Bounded pre/post-event history, configurable severity
   thresholds scaled to source FPS, controller marker and sanitised report export.
   Evidence-based attribution with confidence and an Unknown fallback; network loss
   and a local decoder backlog must be distinguishable in deterministic tests.
3. **Timestamp pacing.** Preserve the existing opt-in pacer while introducing Ultra
   Low Latency, Balanced, Smooth and Adaptive modes. Test RTP wrap, duplicates,
   reordering, clock drift, discontinuities, reconnect and source-rate changes. Bound
   delay and queues; discard only obsolete decoded output safely.
4. **Adaptive jitter recovery.** Retain IDR/reference integrity and bounded feedback.
   Add RTT/jitter/retransmission observations, LAN/internet/cloud preferences and
   bounded adaptive hold/NACK timing. Extend existing tests with burst release into
   a saturated decoder, late recovery, timestamp wrap and prolonged missing markers.
5. **Bitrate control.** Extend the existing REMB loss controller with network evidence,
   hysteresis, stability windows, cooldowns and per-network ceilings. Test recovery
   and ensure local rendering delay alone does not reduce network bitrate.
6. **Rendering and display.** Inspect effective supported present mode and frame
   latency; benchmark FIFO/Mailbox/Immediate/AutoNoVsync, latency 1/2, 60/120 Hz and
   VRR on the Ally. Add optional refresh matching only through supported interfaces,
   with timeout rollback and restoration. No benchmark winner is assumed yet.
7. **Decode and background work.** Validate existing VA-API and opt-in DMA-BUF with
   fallback, colour range/space, resolution changes, resource lifetime and screenshot/
   RGB interaction. Profile background polling, catalogue/artwork, logging, RGB and
   RealtimeKit before tuning; preserve essential service responsiveness.
8. **Network resilience.** Extend current NetworkManager, Wi-Fi tuning and reconnect
   logic with quality history, address/AP changes, suspend/resume and a bounded
   controller-friendly streaming diagnostic test. Investigate strict NAT using only
   service-provided traversal/relay capabilities.

Acceptance: deterministic loss/backlog/recovery tests plus comparable device reports;
no claim of displayed FPS from decoder submissions or GPU completion callbacks.

### Phase two — Nexus Intelligence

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
- [ ] Extend the existing Battery Saver profile with supported streaming-only power
  preferences and learned safe limits. Use service-supported profiles/TDP with
  restoration and rollback; reject reductions that cause sustained frame misses,
  audio underruns or poor responsiveness. Never hard-code an unvalidated Ally wattage.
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

### Phase three — audio experience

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
- [ ] Next: correlate pre-attempt authentication and first media with setup history;
  timestamp pacing experiments require an independent disabled-by-default option.
  Actual GPU submission/compositor feedback and hardware power comparison remain open.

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
  remain unknown. Timestamp-based pacing is still separate and unimplemented.
- [ ] Continue propagation through pacing, mailbox, GPU and actual compositor feedback where supported.

## Release hardware instructions — v0.1.37 onward

- [x] Require current-version Ally testing and risks/rollback sections before release builds.
- [x] Preserve the checklist in published notes through the existing CHANGELOG extraction.
- [ ] Owner validates each release when available; keep physical results separate from CI.
