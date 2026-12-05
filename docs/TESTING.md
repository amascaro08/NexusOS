# Testing

## v0.7 continuity and accessibility acceptance

Use the v0.7.0 Ally checklist and rollback in [CHANGELOG](../CHANGELOG.md).
Tests cover bounded/private bookmark persistence, account/provider/source guards,
malformed/linked/oversized data, ordered worker completion, explicit review/cancel,
stale source/settings and failed-write protection, wake gates/deadline/new-intent
cancellation, UI-scale bounds, controller navigation, static-background request
suppression and category notification preferences. Native screenshots include the
actual continuation review at Largest size and new Settings categories. These are
software/fixture results, not real account/Ally energy or suspend acceptance.

## v0.6 capture, notification and continuity acceptance

Use the v0.6.0 Ally checklist and risks/rollback in [CHANGELOG](../CHANGELOG.md).
Automated coverage includes source-colour PNG roundtrips, dimensions, bounded scan,
unsafe/symlink/hardlink rejection, malformed preview, worker completion/busy admission,
controller gallery/delete Back, persisted Do Not Disturb, notification/battery edges,
PC retry budgets, stable-video rearming, preparation-failure stop and user cancellation.
Native screenshot rendering covers Settings → Captures/Notifications as real panels.
Hardware capture/readback, power and real PC reconnection remain owner acceptance.

## v0.5 native PC and image changes

Run the workspace and packaging suites plus the release's explicit Ally checklist.
Offline fixtures cover complete PIN proofs and tampering, pinned mutual TLS and
cancellation, bounded HTTP/XML, native ABI/pointer and panic boundaries, decoder
backpressure, exclusive controller mapping/focus release, cross-provider media
admission, failed PC preparation/return to Xbox, private store mutations and PIN
exclusion from diagnostic export. UI fixtures render disabled, pairing and app-list
PC states without real credentials. Image presets are tested to modify only local
image fields. These are software tests; real Sunshine-PC/Ally playback and power
measurements remain separate acceptance work. Follow [PC_STREAMING.md](PC_STREAMING.md)
and [IMAGE_ENHANCEMENT.md](IMAGE_ENHANCEMENT.md).

## Saved observation comparisons (v0.3.5)

Follow OBSERVATION_COMPARISONS.md and the release checklist. Deterministic tests cover
normalised duration rates, explicit confirmation/withdrawal, compatibility gates,
exact cadence/duration boundaries, invalid and missing data, stale and identical
replacement/reselection, read-only file behaviour and non-persistent selection.
Controller tests verify stable row focus, D-pad confirmation, both setup pages,
nested B, clear selection, incompatible-source refusal and stale result suppression.
Native screenshot fixtures cover confirmation, results, both setups and refusal.
These fixtures are simulated evidence, not original Ally performance measurements.

## Guarded adviser acceptance (v0.3.4)

Follow NEXUS_INTELLIGENCE.md and the current release checklist. Deterministic tests
exercise 750 ms samples versus real-time minimums, observation/cooldown separation,
interrupted cooldowns, later stalls/decoder pressure, invalid clocks, source/auth
changes, persistent Previous setup, unsupported requests, unrelated settings and
metadata. Apply/Undo tests cover failed writes, concurrent edits, active streaming,
pending wake/recovery and preservation of the available action after storage failure.
Controller Apply/Undo navigation remains covered; owner restart/rollback acceptance
and measured hardware performance remain pending.

## Local observation history (v0.3.3)

Follow OBSERVATION_HISTORY.md and the release checklist. Deterministic tests cover
real-duration/fresh-window gates, stale windows, resets, power context, bounded
collection/storage, private atomic persistence, malformed/oversized input, failed
writes, stale/duplicate saves and delete guards. Controller tests cover safe review
focus, request/telemetry switching, B return, explicit save and reviewed deletion.
Real Ally telemetry and input acceptance remain required.

## Source/power profile prompts (v0.3.2)

Follow PROFILE_MATCHING.md and the current release checklist. Test default-off flow,
source/power binding, current override, one-shot saved application, Cancel/B route
and focus restoration, power/settings/auth changes, empty/matching profiles and
restart-required settings. Reconnect/resume should remain prompt-free. Tests use
explicit simulated power readings rather than presenting fixture data as real hardware.

## Manual session profiles (v0.3.1)

Follow SESSION_PROFILES.md and the release checklist. Compare different home/hotspot
requests, restart and restore Previous setup, check stale-review protection, B/list
focus and D-pad scrolling to lower actions. Confirm deletion preserves current
settings and that authentication/controls/reporting/power preferences remain intact.
Automated failure/race tests use temporary settings paths with no real credentials.

## Nexus Intelligence adviser (v0.3.0)

Follow [NEXUS_INTELLIGENCE.md](NEXUS_INTELLIGENCE.md) and the current release checklist.
Exercise default-off streaming, preference persistence, at least 30 fresh observations,
no-change results, explicit idle acceptance/undo and stale manual-setting protection.
No recommendation establishes displayed FPS, a network cause or battery improvement.
Automatic tuning, learned profiles and comparative calibration are not implemented
by this first increment.

## v0.2.0 Phase One acceptance

Use the current CHANGELOG checklist and PHASE_ONE_COMPLETION.md inventory. Compare
against v0.1.42 with unchanged profile/network, then enable one experiment at a time.
Capture startup milestones, actual source resolution, marked pause reports, stage
p95/p99, available load/power/audio counters, configured presentation mode and
reconnection time. Record visible pauses and session duration separately. Do not
interpret UI submission/request FPS as displayed video FPS or FSR output as source
resolution. No original Ally performance gain is established by automated tests.

Linux CI and release builds run five additional real guardian-process tests with
`NEXUSOS_TEST_BINARY` explicitly pointing to that build:
`python3 -m unittest discover -s tests/display -v`. They use simulated KScreen in a
temporary directory, require no credentials/display/root, and include real timeout,
partial command input, parent SIGKILL and stale-plan/partial-apply recovery. A skip
on macOS is not success. Physical refresh acceptance requires a single-output KDE
Desktop session, advertised modes and a tested automatic rollback before confirming.

## Automated (CI on every push)

| Area | Where | What |
| --- | --- | --- |
| Authentication state, token expiry/refresh, keyring store | `nexus-xbox` (auth, token_store) | fake HTTP transport, recorded sanitised fixtures |
| Xbox Live web APIs | `nexus-xbox/src/xbl.rs` | profile/device parsing, wake command shape, error bodies hidden |
| Catalogue parsing | `nexus-xbox` (catalog), `nexus-app` (library) | fixtures for titles, products, shelves, filters |
| Session lifecycle & reconnection | `nexus-stream` (orchestrator), `nexus-xbox` (session) | scripted signalling, timeouts, server errors |
| WebRTC transport | `nexus-webrtc` | local UDP loopback |
| Media | `nexus-media` | H.264 decode of a generated clip, Opus, audio ring |
| Rendering | `nexus-gpu`, `--smoke` | NV12 conversion, FSR, presentation on software Vulkan |
| Controller mapping & input serialisation | `nexus-proto`, `nexus-input` | packet bytes, deadzones, triggers, chords |
| ROG Ally system buttons | `nexus-input/src/system_buttons.rs` | Command Center tap, Armoury Crate Guide+A chord (A swallowed), View+Menu, paddle remaps, paddle evdev codes |
| Streaming settings & profiles | `nexus-app` (settings, profiles) | round trip, defaults, presets |
| Local persistence | `nexus-app` (settings, user_data) | atomic save, favourites, history, consoles |
| Controller focus | `nexus-app` (`every_focusable_widget_is_reachable_by_controller`) | every focusable widget on every screen is registered |
| Platform capability detection | `nexus-platform` | sysfs/procfs fixtures: battery, Wi-Fi, backlight, DMI, os-release, InputPlumber/hhd |
| RGB | `nexus-platform` (rgb, color, hhd) | LED writes + restore on fixtures, hhd HTTP round trip, colour extraction |
| Diagnostics | `nexus-diagnostics` | token/e-mail/XUID/IP redaction, log rotation |
| Installer, session, Steam shortcut | `tests/packaging` | temp-HOME install/uninstall, session override + fallback + safe mode, shortcuts.vdf |
| UI | `--smoke`, `render_dashboard_screens` | every screen renders; screenshots uploaded as a CI artifact |

Mocks and fixtures are only used in tests; production builds talk to the real services.
Automated tests are **not** a substitute for live streaming tests on hardware.

## Real ROG Ally hardware checklist

Record: Bazzite version (`rpm-ostree status`), InputPlumber or hhd, NexusOS version, network
(5 GHz/6 GHz Wi-Fi, distance), console model and connection (wired/Wi-Fi). Attach the
diagnostic report (Settings › About & diagnostics › Export).

| # | Test | Expected | Result |
| --- | --- | --- | --- |
| 1 | Clean install: `./NexusOS…AppImage --install --steam` | menu entry, launcher, Steam shortcut | |
| 2 | Launch in Desktop Mode | fullscreen dashboard, readable at arm's length | |
| 3 | Microsoft sign-in (device code on phone) | returns to dashboard, gamertag shown | |
| 4 | Restart NexusOS | still signed in (keyring) | |
| 5 | My Xbox: console discovery | console listed with correct power state | |
| 6 | Wake & connect from Sleep | console wakes, stream starts | |
| 7 | Local-network Remote Play | video, audio, controller; diagnostics plausible | |
| 8 | Internet Remote Play (phone hotspot) | connects or fails with a clear message | |
| 9 | Cloud Gaming: browse, search, favourite, details | real catalogue and artwork | |
| 10 | Cloud Gaming launch incl. queue | queue/progress shown, game plays | |
| 11 | Video: 1080p60, VA-API active (diagnostics "decoder") | smooth, no corruption | |
| 12 | Audio | in sync, no crackle | |
| 13 | Controller: all buttons, sticks, triggers, rumble | correct in game | |
| 14 | Command Center | opens/closes guide; never reaches console | |
| 15 | Armoury Crate | quick settings; no stray A in game or guide | |
| 16 | M1 / M2 | default M1 opens guide; remaps work | |
| 17 | Guide: volume, brightness, performance profile | applied; restored after stream/exit | |
| 18 | Guide › Home, then Return to game | stream continues, no input leaked | |
| 19 | Disconnect | dashboard; console session ends | |
| 20 | Wi-Fi off/on mid-stream | reconnects or clear error | |
| 21 | Suspend/resume (idle dashboard and mid-stream) | recovers or reconnects | |
| 22 | Battery: 30 min Cloud Gaming at Balanced and Battery saver | note W (diagnostics) and % used | |
| 23 | RGB: static, match game, match screen | colours change; restored on exit | |
| 24 | Steam Gaming Mode launch (Steam Input disabled) | works; exit returns to Steam | |
| 25 | NexusOS session: enable, reboot | Gaming Mode boots NexusOS | |
| 26 | Session: Switch to Steam / Switch to Desktop | both work | |
| 27 | Session: `--disable-session` | Gaming Mode boots Steam | |
| 28 | Uninstall `--purge` | everything removed, Bazzite unchanged | |
| 29 | Flatpak install and launch | works with documented limitations | |

No row is considered passed until performed on real hardware.

## Output cadence increment

See [instrumentation and matched hardware comparison](PERFORMANCE_INSTRUMENTATION.md).
Deterministic tests cover independent burst/paced/published boundaries, fractional
16.667 ms timing, stalled-stage zero rates and growing silence, unchanged snapshots
between one-second publications, bounded history/channel overflow, old epochs and
backwards observations. Public report tests exercise a populated latest output summary at the
existing size limit and migrate older reports with missing fields.

## Decoder identity and release instructions

`nexus-media` source-association tests include deterministic real B-frame luma/content,
opaque-metadata loss, byte-stream non-attribution, bounded table eviction/duplicate RTP/
wrap/reset, native VideoToolbox callbacks and runtime fallback forwarding. Decode-thread
tests verify actual queue/mailbox identity and distinct input IDs across reset.
`tests/packaging/test_release_notes.py` rejects missing/empty testing or rollback sections
and prevents an older version's instructions from satisfying a new release.
Each published CHANGELOG entry contains the owner’s physical test checklist.

## Mailbox/render boundaries (0.1.38)

Tests distinguish redraws, unread frames and clear markers; concurrent publication and
acquisition counts balance after final drain. A synchronized decoder test resets while
an input is held and verifies late known output cannot publish or repaint. Queued GPU
callback tests check old generations do not encode or trigger GPU failure/fallback.
Bounded telemetry tests separate residence from CPU preparation, retain one-Hz publication
and mark idle work measurements unavailable. Maximal reports exercise all five stages
and counter fields within the existing 32 KB limit; older report fields remain optional.

## Clock observations and report submission (0.1.39)

Deterministic nominal-clock tests cover fractional frame intervals, wrap, outliers versus
confirmed discontinuities, missing metadata, repeated/reordered input, generation/idle/
backwards observations, variable source steps, ±100 ppm simulated drift, phase reanchor,
periodic rebasing through multiple wraps and checked projection overflow. These are
algorithm simulations, not measured hardware oscillator/display performance. Collector
tests ensure only accepted publications advance the map and one-Hz snapshots remain stable.

Resolution tests distinguish local request, accepted decoded frame and local upscale output;
cap tests keep lower profiles unchanged. Manual-report tests use no real credentials or
HTTP: no saved report, duplicate-attempt preservation, current report replacement with
manual intent, active-session credential deferral, full/disconnected workers and structured
local export without GitHub setup. Original Ally controller feedback/upload status and
matched stutter/startup/power comparisons remain physical acceptance tasks (CHANGELOG).

## Setup history (0.1.40)

Tracker tests cover cumulative observations, repeated/missing milestones, backwards time,
old attempt tokens across retries/new flows, terminal outcomes and fixed retention through
100 attempts. Existing fake-HTTP startup tests assert complete successful milestones;
peer-timeout and cancellation regressions assert that unconfirmed paths remain unconfirmed.
HUD tests select the latest retained attempt and preserve unavailable values. Maximal stutter
reports populate all four slots with maximum numeric fields, verify the existing size cap
and migrate older reports without history. No real Xbox credentials or hardware are required.

Build-picker tests reject mismatched selected tags, malformed version tags, drafts,
prereleases, untrusted/mismatched asset URLs and missing checksums. They cover numeric
ordering, duplicate filtering, list/note bounds and selection without installation or
startup-check replacement. Existing atomic replacement/checksum/restart tests remain.
Input-path tests distinguish open channels from application handshake/authorization and
flush readiness; focus regression tests verify observed source state tracks loss/recovery.
Maximal report tests preserve samples/events/input fields when omitting older setup history.
Original Ally rollback/reinstall and Remote Play input comparison remain hardware tasks.

A regression fails before the Guide+A policy-change fix and passes afterwards. A second
case preserves held-chord suppression when applying identical settings. Source-counter
tests distinguish physical A, focus suppression and A/B remapping. Owner GTA VI/dashboard
A failure still requires a matching export/device comparison; it is not identified solely
by this reproduced configuration-transition defect.

## Pacer idle-backlog recovery (0.1.41)

Two deterministic tests fail before the fix and pass after it: a queued pair of pre-pause
pictures must not be released ahead of fresh decoded output after a 415 ms arrival gap;
the existing 199/200 ms threshold distinguishes normal backlog from idle reset, with
weak references confirming old queued resources are released. Existing burst cadence,
queue limits and ordinary late/idle recovery tests remain. This tests a specific delayed
pacer scenario, not the cause of an owner incident or an end-to-end hardware improvement.
Compare Smooth playback on under matched settings, especially following
loading/stalls; retain v0.1.40 for rollback and save logs around visible pauses.

## Pacing mode transitions (0.1.42)

A deterministic delivery-order reproduction fails before the sink admission guard and
passes afterwards: newer unpaced output cannot be overwritten by an older paced picture,
including rapid off/on changes. Tests also reject prior stream epochs, avoid recording
rejected frames as paced output, preserve revision/schedule on identical settings, and
reset queue/cadence with cumulative omission accounting. Existing bounded-worker and
unpaced-observation tests remain. These are client admission boundaries, not cancellation
of GPU/compositor work already submitted or proof of an owner incident's cause.
Physical tests: toggle Smooth off/on during moving video, apply unrelated
settings, reconnect quickly and compare with v0.1.41; save logs around regressions. No
real Xbox account, sleeps or timing-dependent race is required for the new simulations.

## Battery measurement acceptance (v0.3.6)

Deterministic platform tests cover weighting, bounded collection, fast refreshes,
variable draw, missing/invalid power and energy, clock/gap discontinuities, reset
publication guards and serialization privacy. UI tests verify estimate withdrawal
and keyboard-accessible measurement reset. Native screenshot fixtures cover stable,
variable, charging, stale and missing-energy states; these are synthetic. Follow
[BATTERY_MEASUREMENTS.md](BATTERY_MEASUREMENTS.md) for actual original Ally tests.

## v0.4 independent-shell acceptance

Follow the seven-step v0.4.0 CHANGELOG checklist and POWER_MODES.md, STEAM_LIBRARY.md,
BLUETOOTH.md, STORAGE_MANAGEMENT.md, SYSTEM_UPDATES.md and RECOVERY.md. Keep Manual
power/default-off Steam as the streaming baseline. Fixed modes need effective-cap
and restoration checks; Adaptive needs matched, stable battery workloads over minutes.
No software fixture establishes real energy savings or displayed FPS.

Deterministic tests cover fresh/absent power evidence, trial acknowledgement and
rollback ownership, bounded VDF scans, malformed shared-budget reads, source isolation,
offline late-auth behaviour, quiet input sampling, nested Forget/cleanup Back navigation,
BlueZ selected-device validation/agent refusal, deployment JSON privacy and timeout,
update staging/health and independent installer/launcher recovery. Native screenshots
include offline access, installed Steam fixtures and Bluetooth review states. Run
`python3 -m unittest discover -s tests/packaging -v` as well as Rust workspace checks.
Full Linux CI also runs strict clippy, shellcheck, actual installer/session tests, native
UI smoke/screenshots, five independent display rollback tests and licence/advisory checks.
The release pipeline builds and smoke-tests AppImage and Flatpak.

Device pairing/focus, actual audio routing, OS service permissions and independent
Gaming Mode startup still need original Ally validation. Use an isolated installation
for deliberately failed starts; never damage the live image to test rollback.
