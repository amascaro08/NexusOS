# Phase One completion pass

Baseline: released v0.1.42, reviewed 2026-12-03. Scope is master-brief sections 5–14.
This pass groups software milestones into the next consolidated release. Hardware
acceptance is separate and cannot be inferred from CI or simulated timing.

| Section | Existing implementation | Remaining software work | External acceptance |
| --- | --- | --- | --- |
| 5 Instrumentation | Bounded transport/input/decode/pacer/mailbox/CPU preparation metrics, verified native identity, one-Hz summaries | Launch preparation and first recorded publication; complete measurement/capability inventory | Ally power/load and compositor feedback where supported |
| 6 Stutter evidence | Bounded samples/events, manual marker, typed redacted reports, export | GitHub authentication recovery/preflight; severity/attribution coverage and limitations | Owner reports correlated with observed pauses |
| 7 Pacing | Legacy bounded pacer, nominal RTP observations, mode/epoch admission | Four timestamp pacing preferences, bounded adaptation, source-clock/reconnect simulations, safe legacy fallback | Latency/smoothness comparison on Ally |
| 8 Jitter | Bounded assembly/ordered wait, NACK/IDR recovery, full-queue expiry | Adaptive RTT/jitter/retransmission recovery with deterministic impairment/backlog tests | Home/internet/cloud comparison |
| 9 Bitrate | Loss-aware bounded REMB ceiling | Network-evidence hysteresis/cooldowns and ceiling controls; rendering-only exclusions | Quality/stability comparison within service limits |
| 10 GPU presentation | Native egui/wgpu, reusable textures, GPU timing where available | Capability/effective-mode audit, safe preferences, latency selection, feedback availability | FIFO/Mailbox/Immediate/AutoNoVsync, latency 1/2, 60/120 Hz, VRR matrix |
| 11 Refresh management | Brightness/system detection | Supported rate detection, optional matching/restoration/rollback, refuse unsupported controls | Real display and black-screen rollback acceptance |
| 12 Decode | VA-API, optional DMA-BUF, fallback, source association, colour handling | Finish decode/colour/resolution/readback audit and regression gaps | Original Ally VA-API versus DMA-BUF and colour checks |
| 13 Background work | Parked idle input/UI/RGB/report workers; checkpoint adds hidden-video repaint suppression, artwork deferral and verified priority outcomes | Finish long-run workload/priority-lifecycle acceptance and any measured bottlenecks | Matched discharge/load/thermal measurements |
| 14 Network | NetworkManager selection, link history, AP/IP observations, reconnect/sleep, Wi-Fi tuning | Streaming-oriented diagnostic flow and recovery coverage; legitimate traversal capability audit | Mesh/DHCP/suspend/hotspot/strict-NAT matrix |

## Work order

1. Reporting authentication and startup evidence (no raw uploads or token sharing).
2. Bounded pacing, jitter and bitrate policies with deterministic identical-input simulations.
3. Presentation/display capability paths and rollback, decode/colour validation gaps.
4. Background/battery work and controller-friendly network diagnostics.
5. Consolidated Linux build, tests, licence/advisory checks, packaging and hardware checklist.

A section is not complete merely because a control or simulation exists. Unsupported
measurements stay unavailable, high-risk experiments stay independently gated, and any
hardware/service blocker must name its exact missing capability or observation. Do not
claim displayed FPS from submission or CPU callback completion. Do not claim measured
battery/latency gains without original Ally results. No release is published with failed
mandatory software validation.

## Working milestone: reporting authentication

- [x] Distinguish local storage checks from a read-only, explicitly requested GitHub authentication check.
- [x] Authenticate before eligible POSTs, with no account-body retention and no secret logging.
- [x] Keep known rejection guidance across pending-report saves/retries; preserve POST caps and uncertain-attempt guards.
- [x] Test rejected/renewed credentials, no POST on rejected authentication, explicit-check cooldowns, gameplay deferral and mock HTTP status handling.
- [ ] Complete Linux/full-workspace validation with the consolidated milestone.
- [ ] Owner validation with a valid reporting credential after the consolidated release.

This is not released independently and does not mark the rest of Phase One complete.

Checkpoint validation on macOS (Rust 1.100.0; repository pin remains 1.99.1):
1,011 workspace Rust tests and nine packaging Python tests pass; five explicitly
ignored hardware/benchmark tests are not counted as passes. Formatting and Clippy
pass with the existing macOS platform/manifest warnings and no new warnings. Linux
pinned-toolchain, native smoke, shell installer, licence/advisory and package gates
remain required. No real Xbox/GitHub credentials were used by the automated tests.
The first pushed checkpoint `b772458` passed Linux pinned-toolchain strict Clippy,
unit/integration tests, shell/installer checks, native smoke/screenshots and
licence/advisory gates in CI run `47052514292`. Follow-up audio/background changes
require their own Linux CI result; earlier success is not evidence for a later head.

## Unreleased software checkpoint

- Four independently selectable experimental pacing preferences are wired into the
  existing bounded worker. Ultra Low Latency bypasses the extra queue; Balanced,
  Smooth and Adaptive use verified RTP timestamps mapped to a monotonic clock.
  Source identity missing/reset, wraparound, reordering, discontinuity candidates,
  idle periods, late workers and mode changes have bounded fallback/retirement paths.
  The three-frame decoded queue and two-frame input channel cannot grow. The legacy
  Smooth toggle and default direct path remain available. Clock drift simulations
  establish bounded scheduling, not oscillator calibration or measured display gains.
- Experimental network recovery is off by default and applied on the next connection.
  Missing-packet arrival-delay observations adjust future incomplete-frame holds
  within 80–240 ms. Active frame/packet deadlines remain immutable. Repeated NACKs
  stay at least 40 ms apart and retain the five-request cap. The estimate includes
  reordered original packets; it is not RTT or proven retransmission success.
- The opt-in bitrate policy requires network evidence, uses sustained-pressure/clean
  windows and cooldowns, and ignores render/decode load as a standalone congestion
  signal. Manual ceilings survive quality-tier reinstall/reconnect and cannot raise
  selected profile limits. Native transport RTT remains unavailable: it is not
  fabricated or silently substituted with after-NACK delay.
- Preparation timing is independent of per-attempt clocks. The first recorded
  accepted mailbox-publication callback is measured from the host-accepted launch
  command; telemetry omissions can overestimate the first real publication. Neither
  measurement establishes the first visible/usable Xbox picture.
- Reports carry heuristic severity bands based on requested FPS, retaining the
  configurable event trigger and possible-contribution confidence. At requested
  60 FPS, microstutter/significant/short-freeze/extended-freeze ranges start at
  approximately 42/100/250/1000 ms. These label pipeline intervals, not perceived
  visibility or proven root causes. Existing exports remain readable.
  The public JSON cap stays 32 KB; an oversized compact report can round float
  observations to 0.001 units after omitting older setup attempts. Retained
  samples/events and exact integer identities/counters are preserved.
- The guide's Network page explicitly observes five fresh pipeline windows with no
  extra test traffic. Packet recovery, decoder queue pressure and unavailable RTT
  are shown separately; this is not a capacity, NAT or strict-NAT relay test.
- Hidden dashboard streams stop requesting a repaint on each mailbox publication.
  Serial progress, transport, audio, decoding and watchdog work continue. Existing
  one-second diagnostics mirror hidden progress; returning immediately mirrors the
  latest frame without needing a new arrival. This reduces scheduled UI work; watts
  and battery-runtime gains have not been measured.
- Desired wgpu frame latency 1/2 is selectable, defaults to 1, and requires restart.
  Presentation labels now explicitly describe requests and fallback rather than
  effective display modes. Radio choices register offscreen controller targets.
- The background/decode audit confirms ambient RGB skips native GPU buffers rather
  than forcing readback. Resident artwork remains usable during visible gameplay,
  while new artwork misses are deferred without leaving stuck Loading entries;
  admitted jobs finish normally and dashboard browsing resumes requests. Console
  wake polling is bounded and explicit; library refresh remains event-driven.
  RealtimeKit success is now verified with Linux thread nice levels after accepted
  requests; unverified/denied outcomes stay explicit, with no realtime scheduler use.
- Existing lock-free audio callback underrun-sample and input omitted-chunk atomics
  are sampled on the host's existing one-second diagnostics gate and exposed in HUD,
  local export and structured reports. Counters are app-lifetime; omitted chunks can
  reflect device-open failure as well as capacity. They do not measure A/V sync or
  end-to-end audio latency. The realtime callback is unchanged.

## Remaining before a consolidated release

1. Complete Linux/pinned-toolchain, licence/advisory, package and smoke validation.
   The checkpoint does not bump, tag, publish or replace the latest AppImage.
2. Complete effective surface-mode/capability and presentation-feedback integration.
   `egui-wgpu` owns/configures the surface internally; its exposed configuration is
   the request, not wgpu's resolved AutoNoVsync mode or physical presentation timing.
   Exact Mailbox/Immediate selection requires supported-mode discovery and safe
   fallback before exposing either control.
3. Implement supported physical refresh detection, matching/restoration and an
   independently recoverable rollback path. A nested X11/window mode is not proof
   of the physical panel refresh rate. Gamescope's current
   [control protocol](https://github.com/ValveSoftware/gamescope/blob/master/protocol/gamescope-control.xml)
   advertises display/rate capabilities but explicitly describes itself as private;
   its availability/version and restoration behaviour on Bazzite need validation.
   No unchecked XRandR, DRM, private-protocol writes or placeholder controls were added.
4. Complete the background/priority, decode/colour/readback and traversal audits;
   add regressions for any concrete gaps. Extend real RTT/jitter inputs and
   calibration where supported. Per-network learned preferences remain Phase Two.
5. Original Ally acceptance: compare legacy versus experimental pacing and network
   recovery independently on home Wi-Fi and hotspot; compare latency 1/2 after restart;
   run the guide's passive check, hide/resume the stream and export diagnostics after
   a marked pause. Compare VA-API/DMA-BUF, 60/120 Hz and VRR only where supported.
   Keep a known-good prior AppImage and use the existing alternate-build installer
   if playback/input regresses. Verify report authentication with a valid local
   GitHub credential; never share that credential or commit it.

## Decode/background audit findings

The FFmpeg conversion path reads colour tags from the original decoded frame before
hardware transfer; existing SDR matrix/range tests cover BT.709 limited/full metadata
and native/fallback output. Unspecified tags remain an explicit BT.709-limited
assumption, not discovered HDR support. Source association stays tied to verified
decoder generations/input identity through conversion. Resolution-dependent scaler
state is recreated when format/dimensions change. Hardware export retains ownership,
and copy fallback remains available. Original Ally import/driver acceptance and
actual copy/colour/power comparisons remain necessary; no new forced GPU readback
was introduced for RGB or diagnostics. True A/V drift/presentation timing remain
unavailable rather than inferred from callback counts.

Priority requests remain the existing negative nice request (no SCHED_FIFO/RR or
root helper); verification reads Linux thread priority once off the media/UI threads.
Verification failure is logged rather than claimed as a successful elevation.
In-flight artwork jobs are intentionally not cancelled/restarted and essential
network/authentication/keepalive/recovery processing remains active during gameplay.
