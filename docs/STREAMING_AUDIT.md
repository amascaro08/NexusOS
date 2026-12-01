# Streaming evolution audit

## Current audit — 2026-12-01

The complete 52-section brief supersedes the truncated initial attachment. Current
baseline is released v0.1.35, `cb45e3a66af1771b4c09a11167a7db6fd832aabe`, with a clean
main at audit start. Origin branches/tags were fetched; retained enhancement branches
are historical work, not unreleased proof of functionality. GitHub latest release
and its AppImage/Flatpak/installer/checksum/licence assets were rechecked. Baseline
[Linux CI](https://github.com/amascaro08/NexusOS/actions/runs/46520388755) and
[release packaging](https://github.com/amascaro08/NexusOS/actions/runs/46557607275)
are successful at that exact source. Workspace has ten crates; toolchain remains
1.99.1, egui/wgpu native, WebRTC is now 0.21.2. All five ADRs and relevant architecture,
protocol, status, controls/testing, installation/integration/recovery and CI paths
were reviewed. No new library or external source is incorporated in this increment.

Implemented since the original audit: one-Hz redacted stutter evidence/markers/opt-in
issue upload; idle-worker parking; controller Settings/scroll/Back fixes; paired
assembly/ordered wait/decode input timing; bounded first-video and native traversal
recovery; serialized auth renewal; compatible saved Wi-Fi activation; full jitter
queue expiry recovery and noninteractive Wi-Fi permission prechecks. Initial native
hotspot playback on v0.1.34 was confirmed by the owner, followed by a stall and failed
reconnect. v0.1.35 sustained playback/hardware acceptance remains pending.

At the audited v0.1.35 baseline: pacer still estimates decoded-arrival EMA, jitter hold/NACK constants
remain 200/40 ms with 32 frames/five requests, bitrate remains loss-based REMB.
RTP identity ends at decoder input. GPU/display feedback and hardware power baselines
remain incomplete. Updater verifies same-release SHA256 and atomically replaces the
AppImage, but does not retain a known-good previous binary or perform health-based
rollback/independently trusted signature verification. Existing session crash-loop
Steam fallback is not binary rollback. Only Xbox Cloud is registered as a library
provider; Steam, Bluetooth management, Intelligence, audio DSP, capture, system update
UI and advanced providers remain roadmap work rather than completed features.

Documentation drift corrected: incomplete roadmap scope, stale hotspot failure claim,
shader attribution path, old deferred-DMA-BUF statement, Immediate vs AutoNoVsync
request, optional privileged helpers and client bitrate ceiling. The original ADR
context and audit below are preserved as dated evidence, not current acceptance.

Current local increment baseline: 747 selected Rust tests pass (four ignored), six
Python packaging tests pass, and workspace clippy/format checks pass. Existing macOS
unused SteamOS constants and newer-toolchain manifest warnings remain. Linux CI,
licence/advisory and software-Vulkan/package checks run through the existing workflow;
physical results are still separate and pending.

This increment fills callback cadence gaps without changing stable transport/media
policies: see [instrumentation boundaries](PERFORMANCE_INSTRUMENTATION.md). Its
non-blocking bounded event channel and fixed interval histories add no worker/timer
or network traffic. Existing tests, Linux CI and hardware validation are separate
acceptance gates; source inspection does not establish measured performance.

## v0.1.37 source-association update

Native complete-AU FFmpeg and VideoToolbox input context now survives delayed/reordered
output, runtime fallback, the existing pacer and mailbox. This supersedes the v0.1.35
input-only identity finding above. FFmpeg COPY_OPAQUE uses an integer token and bounded
128-entry context table without changing PTS/DTS. Byte-stream parsing, missing metadata,
eviction or ID exhaustion remain unknown. Matched FFmpeg output uses its own input times;
legacy unknown timings remain estimates. No new pacing/quality policy or display feedback.

939 local workspace Rust tests and nine packaging tests pass; formatting and workspace
clippy pass. Generated real B-frame luma, native macOS callbacks, fallback resubmission,
actual decode queue/mailbox reset and repeated/wrapping RTP metadata are covered. Linux
CI, static FFmpeg/package validation and original Ally VA-API acceptance are separate
release gates. Device performance/battery gains are not established.

The release workflow and packaging tests now reject current-version CHANGELOG entries
without substantive Ally testing and risks/rollback sections. Future releases must include
these instructions, and physical results must remain separate from simulations/CI.
See [instrumentation](PERFORMANCE_INSTRUMENTATION.md) and the published checklist.

## v0.1.38 mailbox/render admission update

Native decoder generation is shared with mailbox publication/acquisition and queued
GPU preparation checks. Verified old output is rejected; unknown metadata preserves
the existing fallback, and previously submitted GPU/compositor work cannot be cancelled.
Skipping a known stale GPU callback does not count as a GPU failure or trigger fallback.

Mailbox overwrite counts now use triple_buffer's pinned atomic unread result, separating
unread pictures from clear markers. Acquisition is counted once per publication rather
than once per redraw. Entry-ready-to-reader handoff is an upper bound on post-publication
residence; successful GPU preparation measures CPU call time, not actual queue submission,
GPU execution or display feedback. The existing bounded channel covers five boundaries;
metadata-only observers add no pixel access, extra frame retention, timer or worker.
Counter publication remains one Hz with bounded active-session logs and optional reports.

Tests cover synchronized reset during decoding, cached stale pictures, queued stale GPU
callbacks, concurrent overwrite accounting, redraws/clear markers, independent measured
work, old-report migration and maximal five-stage report bounds. 946 local workspace Rust tests and nine packaging tests pass; formatting and workspace
clippy pass with existing macOS warnings. Linux CI/package checks remain release gates.
Physical Ally acceptance is pending; no measured wattage, latency or smoothness
improvement is inferred.

## Historical initial audit

Reviewed 2026-11-30. Baseline: `d1771d9b7563329ce47391792a3557a9b5b1048e`,
workspace v0.1.24, GPL-3.0-only. This is a source/automation audit, not a new hardware
performance report. Remaining work is tracked in [ROADMAP.md](ROADMAP.md#evolution-plan).

## Repository and delivery

- Origin: <https://github.com/amascaro08/NexusOS>, default branch `main`. Fetched tags
  v0.1.0–v0.1.24; `origin/claude/sleepy-wright-cmhqyq` has no commits ahead of main.
- [Latest release](https://github.com/amascaro08/NexusOS/releases/tag/v0.1.24)
  was verified through GitHub, rather than inferred from the prompt. It includes an
  AppImage, Flatpak, installer, checksums and Rust dependency licence list.
- Baseline [CI](https://github.com/amascaro08/NexusOS/actions/runs/46330539013)
  and [release](https://github.com/amascaro08/NexusOS/actions/runs/46330539316)
  succeeded for this commit. This does not validate subsequent local changes.
- Ten crates; native egui 0.37 / wgpu 30, webrtc 0.21.1, FFmpeg 9 bindings, CPAL 0.18.
  The root manifest requires Rust 1.99 and the toolchain file pins 1.99.1.
- All five ADRs reviewed: OpenXCloud engine reuse, workspace boundaries, video path,
  native frontend and reversible Bazzite session. Retain those decisions.
- CI covers fmt, clippy, workspace tests, cargo-deny, packaging, software-Vulkan smoke
  and dashboard screenshots. Release builds minimal static FFmpeg on Ubuntu 22.04,
  validates/runs the AppImage, optionally attaches Flatpak and publishes checksums.
- User-local install/update/session recovery exists in `packaging/linux`. Updates
  download release assets and verify checksums; session wrapper preserves Steam
  fallback and a crash-loop safe mode. Do not replace those flows during streaming work.

## Existing functionality to preserve

The source and changelog already implement authentication/token refresh, cloud
catalogue, console discovery/wake, shared Remote Play/cloud transport, controller-first
dashboard/guide, NV12 GPU rendering/FSR, VA-API fallback, experimental opt-in DMA-BUF,
diagnostic export, Wi-Fi settings with keyboard, Wi-Fi power-saving policy,
RealtimeKit priority requests, freeze/reconnect watchdog, sleep/wake recovery,
one-frame smooth-playback pacer, 125 Hz input, RGB, system profiles and quick connect.

The owner reports successful physical original ROG Ally Remote Play with occasional
stutter. No new device measurements, live account tests or performance gains were
produced by this audit. Features such as zero-copy, cloud service behaviour and system
recovery need separate acceptance evidence.

## Measurement findings

| Existing observation | Actual measurement boundary | Limitation / next work |
| --- | --- | --- |
| `pipeline.rs` frame gap | Interval between `SubmitOutcome::Accepted` access units | Includes gating/backpressure; neither decode output nor displayed cadence. Renamed `max_submit_gap_ms` in the first change. |
| `frames_per_second` | Accepted decoder submissions in the bitrate window | HUD now says input FPS; add independent assembly/decode/pacer/render rates. |
| `renderer_frames_drawn` | Cumulative accepted submissions | Legacy serialised name retained for compatibility and documented; never treat as actual draws. |
| Jitter wait | First packet seen → AU emitted | Includes assembly and head-of-line waiting; cannot separate them yet. |
| Decode latency | Submit → decoder output callback | Queue and asynchronous execution may contribute. |
| Queue latency | Queue wait + synchronous decode call | Not independent queue wait and decoder execution. |
| `present_ms` | Decode output → GPU-work completion callback observed on device poll | Upper-bound render age quantised by polling. HUD now labels it `render ≤… ms`; no compositor/scanout feedback. |
| GPU time | Optional GPU timestamp queries | Not total display latency or utilisation. |

`max_submit_gap_ms` is published at health windows (~5 seconds); it is not a rolling
stutter detector. Its clock only advances the gap when another submission arrives, so
an ongoing complete freeze is not represented until recovery. Existing watchdogs must
remain active. The new labels alone do not improve frame pacing or fix stutters.

No reliable actual displayed/presented FPS or compositor timing is wired into the
current HUD. Report these as unavailable. Remove the assumption that a gap implies
Wi-Fi: local queue rejection, decode errors and recovery gating also create gaps.

## Streaming algorithms

- `nexus-app/src/frame_pacer.rs` estimates intervals from decoded arrival EMA (0.05),
  clamps to 6–40 ms, bounds queued decoded frames at two and resets after 200 ms idle.
  This is a useful existing opt-in path, not timestamp-based or four-mode pacing.
- `nexus-proto/src/video_jitter.rs` still uses HOLD_MS=200, RENACK_INTERVAL_MS=40,
  MAX_FRAMES=32 and MAX_NACKS_PER_PACKET=5. It has IDR gating, bounded missing-packet
  tracking and retransmission tests. Adaptive recovery must retain reference safety.
- `nexus-stream/src/decode_thread.rs` bounds compressed-AU queue depth at four.
  Overflow gates pictures until IDR while forwarding parameter sets and rate-limiting
  keyframe recovery. Bursts released by jitter recovery can interact with this gate.
- `nexus-stream/src/bitrate.rs` already adjusts REMB ceilings using loss, dropped
  frames and received bitrate, with a floor and gradual recovery. It lacks RTT/jitter
  evidence, stability windows and explicit cooldowns. Do not replace it blindly.
- Presentation preferences already exist in settings/CLI; requested mode is not proof
  of the effective surface mode. Refresh/VRR/display switching requires further work.

## Documentation drift and debt

Battery scope added at the owner's request: minimise energy across the application,
not just streaming resolution. `profiles.rs` already supplies a Battery Saver preset
(720p/60 request, upscaling off, hardware decode preferred). Power-profile/TDP settings
and restoration exist separately. No battery savings have been measured here; see the
[battery workstream](ROADMAP.md#battery-efficiency--required-across-all-phases) for
device measurements, redraw/polling, decoder/copy, display, RGB/audio and network work.

First battery change: the RGB worker in `nexus-platform/src/rgb.rs` previously woke
every 50 ms even with no colour target. It now blocks on its command channel while
disabled, and resumes the existing timed fade loop when a target arrives. Stop/channel
disconnect still wake the worker. This removes that idle timer; it does not establish
a measured wattage or runtime improvement.

- README and STATUS still described v0.1.0 and no hardware use. Updated to the verified
  release and owner-reported testing, without claiming universal acceptance.
- ARCHITECTURE/ADR 0003 describe DMA-BUF as deferred even though an experimental option
  exists. Keep it optional; update the detailed path documentation with device proof.
- BAZZITE_INTEGRATION says no polkit or controller reconfiguration, but newer optional
  buttons/Wi-Fi helpers and session InputPlumber integration exist. Its original
  user-local installation statement does not describe all optional privileged helpers.
- STREAMING_PROTOCOLS describes bitrate as server-only adaptation although a REMB
  client ceiling now exists. The server still decides actual capabilities/bitrate.
- THIRD_PARTY_NOTICES has an old `crates/xcloud-gpu` shader path; actual code is under
  `crates/nexus-gpu`. Do not confuse historical research with current upstream review.
- Roadmap lists a chrono advisory; recheck current cargo-deny output before treating
  this historical statement as a verified current vulnerability.

Upstream references in the brief are research inputs, not dependencies. This first
change incorporates no external code or new dependency. Refresh availability, exact
commit, licence and applicability for each later slice before reuse; the existing
third-party pinned research alone does not establish current upstream behaviour.

## Local baseline and outstanding validation

- macOS host, no ROG Ally attached for these checks. Rust was outside PATH; installed
  Rust 1.100.0 was used explicitly without changing the pinned project toolchain.
- Protocol baseline: 192 tests passed using locked dependencies. Cargo reported
  existing unused-dependency warnings for `bytes` and `url` under this newer compiler.
- Python packaging baseline: five tests passed, with existing unclosed-file warnings.
- Application compilation exposed an existing macOS regression: `app/shell.rs`
  referenced `gilrs_backend`, which is compiled out on Apple targets. The first change
  guards that classification to the platforms that provide gilrs; Linux behaviour is
  preserved. This was needed to run application tests on this host.
- Changed platform suite: 48 tests passed with local socket access (the sandbox denied
  the mock HTTP server on the first attempt), including existing RGB write/restore
  worker coverage. macOS reports four existing unused SteamOS-constant warnings.
- Installer shell integration did not run: macOS bundled Bash rejected the nested
  heredoc/command substitution near installer line 333. Linux CI passed at baseline;
  rerun with the supported Linux environment before concluding it is a regression.
- Changed application suite: 241 passed, three ignored (timing/GPU-related checks).
  Streaming suite: 52 passed, including the regression proving that local queue
  rejection can increase submission gaps without any decoded/displayed output.
- `cargo +1.100.0 fmt --all -- --check` and `git diff --check` passed.
- Full Linux clippy, packaging/AppImage build, GPU smoke and hardware timing/power/
  thermal benchmarks remain required. Successful macOS/unit tests cannot substitute
  for them. No release, installation on the Ally or upstream push was performed.

Reproduction on this host uses `PATH=/Users/alvaromascaro/.cargo/bin:$PATH`,
`CARGO_HOME=/private/tmp/nexusos-cargo` and the installed `+1.100.0` toolchain:

```sh
cargo +1.100.0 test --locked -p nexus-proto
cargo +1.100.0 test --locked -p nexus-app -p nexus-stream --lib
cargo +1.100.0 test --locked -p nexus-platform --lib
cargo +1.100.0 fmt --all -- --check
python3 -m unittest discover -s tests/packaging -v
```

The HTTP mock tests need local socket access. The temporary dependency cache and ignored
build/fixture outputs are not source deliverables. The pinned toolchain and dependency
versions remain unchanged; workspace package versions advance together for releases.

## v0.1.25 enhancement increment

The working v0.1.24 release is the baseline, not a replacement target. No default
streaming quality, decoder backend, power limit, refresh rate or connection protocol
changes in this increment.

- Assembly and accepted-submission cadence retain exactly the most recent 256
  observed intervals in fixed arrays. Recording allocates nothing; periodic snapshots
  sort fixed stack copies. Average, nearest-rank p50/p95/p99 and max are observed
  transport-clock intervals (millisecond resolution), never display measurements.
  Rings reset per session and after a backwards clock discontinuity. During a stopped
  stage they retain historical samples; independent per-window rates show zero output.
- The decoder records paired queue wait and synchronous decode-call duration through
  a bounded 64-sample non-blocking channel. Overflow drops telemetry and is counted;
  it does not drop video or block the decoder. Samples carry a session generation so
  an old in-flight call cannot leak these timings into the next session.
- Detailed stats expose assembled AU and decoded-output rates, cadence, separate
  wait/call timings, omitted telemetry and pacer input drops. Periodic health logs
  include input percentiles, decoded FPS and queue/call averages for Save logs.
- The opt-in pacer's previously unbounded incoming queue is now bounded at two
  decoded frames, in addition to its existing two-frame internal queue. Overflow
  safely omits incoming decoded output and increments an app-lifetime counter.
  Compressed reference frames and default unpaced playback are unaffected.
- The streaming input worker blocks on commands while disconnected rather than
  taking 125 no-op timer ticks per second. Activity transitions wake it and connected
  gameplay keeps the existing fixed-rate schedule. The separate dashboard controller
  worker remains responsible for navigation while disconnected.
- Local updated suites: application 242 passed / three ignored, streaming 55 passed,
  platform 48 passed. The new stalled-output test verifies the pacer cannot accumulate
  decoded frames while its output is blocked. The initial protocol and Python baseline
  remain 192 and five passing tests. Linux CI and release validation are required
  before publication; hardware battery/performance acceptance remains outstanding.

## v0.1.26 mesh-network diagnostics increment

Reported case: internet continued to work upstairs on an ASUS mesh while Remote Play
would not connect; the Wi-Fi Xbox was bound downstairs. A later upstairs attempt
worked after restarting NexusOS. This supports investigating transient connection/
handoff state but does not identify a root cause or prove client isolation. Keep
the known-working transport configuration; no automatic router/node changes.

Source finding: the Wi-Fi list merged every same-name AP's strongest signal/band into
one row and marked that row connected if *any* sibling was active. The displayed
signal and band could therefore belong to a node the Ally was not using. Connected
rows now retain the actual active AP's values independent of scan ordering.

The new local association view uses NetworkManager's ActiveAccessPoint, AP HwAddress,
Strength/Frequency, device IPv4 configuration and active connection GetSettings to
identify a saved BSSID lock. It reads no password and changes no saved restrictions.
NetworkManager locks and ASUS router-side bindings are distinct. Unknown properties
are not evidence of a failed link or a measured zero signal.

The platform monitor reuses one NetworkManager connection and its existing poll:
association reads run at most once per five seconds, including while controls are
being adjusted. There are no new background scans or high-frequency timers. A
16-event history records observed AP/address changes and link interruptions/recovery.
Raw identifiers remain in local UI state; exported history/summaries contain no SSID,
BSSID, local IP or gateway. Failed diagnostic reads do not generate link-loss events.
Sampling can miss brief roams, and observations do not establish causation.

The connected-network options offer an explicit saved-connection reconnect. It can
briefly interrupt networking, respects existing NetworkManager/driver/router policy
and does not guarantee attachment to a particular mesh node. The existing connection
path, STUN server, address family, stream settings and automatic recovery policy stay
unchanged. Detailed ASUS checks and primary-source links are in
[TROUBLESHOOTING.md](TROUBLESHOOTING.md#remote-play-works-downstairs-but-fails-upstairs-on-mesh-wi-fi).

Local regression targets: actual weaker active AP versus stronger sibling (both
arrival orders), bounded roaming history and identifier-free exports, controller
navigation/details/reconnect, and the existing platform/streaming/application suites.
Local suites pass: application 243 / three ignored, platform 51 and streaming 55;
formatting and diff checks also pass. Linux CI must validate the D-Bus implementation;
hardware recurrence remains needed to diagnose the original intermittent issue.

## v0.1.27 reporting increment

Bounded one-Hz pipeline observations and controller markers now retain local event
context. Opt-in public issue submission uses allowlisted typed fields, a separate
OS-keyring credential, a bounded background worker, gameplay deferral, persisted
caps/backoff and no blind retry after an uncertain POST. See
[setup, privacy and measurement limits](STUTTER_REPORTING.md). Local tests cover
history retention, stale windows, confidence labels, credential-free opt-out,
private storage, mock HTTP outcomes and controller modal navigation/rendering.
No live issue was posted during these tests. Handheld/keyring validation, measured
power impact and actual display feedback remain outstanding; this increment makes
future investigation reproducible without claiming a stutter root-cause fix.

## v0.1.31 input-timing increment

The jitter buffer now records when its current received packet set became internally
assemblable, separately from later ordered release. New data such as a late prefix
updates completion; duplicate packets do not. This does not prove every sender packet arrived. Only the frame changed by a
packet is checked; ordering scratch is reused and payloads are not copied for this
observation. Existing emission, 200 ms recovery hold, NACK and IDR behaviour remain.
RTP/transport-clock metadata then stays paired with input queue/call timing through
the bounded 64-sample diagnostic channel, with generation filtering and omission counts.

This is input-side correlation only. FFmpeg currently labels frames received from a
decode call with that call's timestamps; this cannot establish source identity for
buffered/reordered output. VideoToolbox's per-submission callback context is a useful
future propagation point. Neither backend has the complete RTP identity path yet.
Keep callback-age estimates distinct from exact source/output/display association;
implement backend mapping before changing timestamp pacing.

Tests cover blocked later frames, duplicates, sequence/RTP wrap, late recovery, timeout
and IDR recovery, window reset, generation/diagnostic overflow pairing, actual decode
thread handoff, report bounds and older cached-report compatibility. The owner reported
v0.1.30 worked well; no new hardware power or timing measurements were supplied.

## v0.1.39 observation and reporting increment

The new nominal RTP clock consumes accepted publication metadata only and does not
replace decoded-arrival pacing. Deterministic drift/wrap/discontinuity simulations
precede any active timestamp scheduler. GPU/display feedback remains unavailable.
Requested, decoded and upscaled resolution and retained input-gap windows are distinct.
Owner feedback reports sustained hotspot playback with slow startup, 720p → 1440p FSR,
and a local visible pause with a retained 415 ms input maximum; causes and power impact
remain unmeasured. Manual report feedback/local export now make missing GitHub reports
investigable without publishing raw logs or weakening token/duplicate-attempt controls.
See PERFORMANCE_INSTRUMENTATION, STUTTER_REPORTING and the current release checklist.

## v0.1.40 retained setup history

Fixed numeric history retains four connection attempts and success/failure/retry/stop
boundaries independently of the rolling log tail. Late timing updates require the current
attempt token. This guards observations without changing protocol execution or timeouts.
Direct fake-HTTP tests cover complete setup, unconfirmed peer timeout and cancellation.
Pre-attempt authentication, retry delay, first video/display and actual hardware startup
latency remain outside the model. See PERFORMANCE_INSTRUMENTATION and CHANGELOG.
