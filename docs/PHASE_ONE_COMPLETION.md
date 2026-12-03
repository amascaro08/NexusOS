# Phase One — v0.2.0 software completion and hardware acceptance

Scope: evolution brief sections 5–14, reviewed 2026-12-03 against the working
v0.1.42 baseline. v0.2.0 completes the software milestone through supported native
interfaces. It does not establish physical Ally performance or promise unsupported
service/compositor features. Experiments remain independently disabled by default.

| Brief section | Implemented / audited | Capability or physical acceptance boundary |
| --- | --- | --- |
| 5 Instrumentation | Bounded RTP/assembly/ordered-wait, decode queue/call/output, pacer, mailbox, GPU preparation, UI queue/request timings; stage cadence distributions, independent rates/counters, startup milestones, fresh selected-pair RTT, packet jitter, audio health and available system load/power | Decoder calls can include driver waits, not isolated GPU execution. UI queue requests are not displayed video. A/V drift and actual compositor/display FPS are unavailable. |
| 6 Stutter | Rolling bounded pre/post context, cadence-relative severity, controller marker, export, consented redacted reports, concurrent possible contributors and confidence/Unknown, GitHub 401 recovery | Attribution is evidence of possible contribution, not proven causality. Owner should correlate marked visible pauses with reports. |
| 7 Pacing | Four optional RTP-clock modes, monotonic mapping, wrap/reorder/duplicate/discontinuity/reconnect handling, bounded queues, drift simulations, pressure/cooldown adaptation, stable-input reduction to zero additional target | Defaults preserve the legacy/direct path. Real latency/smoothness comparisons remain hardware tests; no generated display-feedback claims. |
| 8 Jitter | Bounded adaptive holds/NACK timing from fresh RTT, packet jitter and after-NACK arrival observations; responsiveness/balanced/smooth limits; immutable active deadlines, capped feedback and IDR/reference recovery | Late arrivals may be reordered originals, not confirmed retransmission success. Home/internet/cloud comparisons remain service/hardware tests. |
| 9 Bitrate | Network-evidence hysteresis, controlled recovery/increase, cooldowns, profile-bounded user ceilings; render load alone excluded | Cannot override Microsoft capabilities. Learned per-network preference storage is Phase Two; no capacity estimate is fabricated. |
| 10 Presentation | Surface capability query, concrete configured mode and latency, safe exact-mode fallback, optional FIFO/automatic/Mailbox/Immediate, bounded atomic UI submission/request observations | Actual compositor/scanout feedback unavailable on current eframe/X11 path. 60/120 Hz, VRR and latency 1/2 benchmark matrix requires hardware. |
| 11 Refresh | KScreen advertised same-resolution modes, optional integer-multiple matching, explicit previews/confirmation, independent timeout/EOF/crash rollback and external-change-aware restoration | Single-active-output KDE Desktop only. Gamescope private global override lacks readable previous state/restoration contract: switching unavailable there. No custom modelines, DRM writes or guessed panel modes. |
| 12 Decode | Existing VA-API, optional DMA-BUF export/import, automatic copy fallback, source identity/generation, resolution-dependent scaler, SDR matrix/range and resource-lifetime tests; no forced RGB readback for native buffers | Original Ally import/driver/colour/power comparison pending. Unspecified SDR metadata explicitly assumes BT.709 limited. No HDR claim. |
| 13 Background/battery | Hidden-video repaint suppression, gameplay artwork deferral, parked idle workers, one-Hz counters and five-second optional load sensors, bounded wake polling; verified nice elevation and identity-safe restoration | Essential authentication/media/recovery stays active. No unrestricted realtime scheduler. Watts/runtime and long-run thermal comparison require physical measurements. |
| 14 Network | NetworkManager link/association/address history, saved-network selection, explicit reconnect, suspend/network recovery, configurable power-saving; passive guide check and native service-provided traversal preserved | Passive check adds no traffic and does not measure capacity/NAT. No invented relay/credentials. Strict-NAT outcomes depend on service/network. |

## Measurement inventory

- **Measured boundaries:** packet arrival and RFC 3550 packet interarrival jitter;
  assembly and ordered-wait observations; decoder input queue waits and synchronous
  decode-call duration; decoded availability; RTP source identity when verified;
  pacer scheduling/release/eviction; mailbox publication/consumption; CPU preparation;
  actual root-window wgpu queue submit and present request calls. Existing bounded
  histograms report average/p50/p95/p99/max for their named stage, not the display.
- **Fresh transport evidence:** RTT comes only from the selected, nominated,
  successful ICE pair with a real positive STUN response sample. Collection uses
  the existing WebRTC runtime, at most once a second, with a timeout; unchanged
  response counters do not renew freshness and evidence expires after 30 seconds.
  ICE RTT is connectivity-check RTT, not a per-media-packet latency measurement.
- **Keyframe evidence:** enqueue count, observed decoder keyframe-gate wait (current
  and accumulated), not server acknowledgement or a measurement of screen freeze.
  NACK counts and missing-packet recovery remain distinct from proven RTX success.
- **Audio/resource evidence:** app-lifetime zero-filled underrun samples and omitted
  input chunks; five-second system CPU deltas, single-AMD-device busy percentage,
  CPU pressure and highest available thermal-zone temperature. First CPU sample,
  missing/ambiguous hardware or invalid sensors remain unavailable. Temperature is
  not proof of throttling. Existing battery/power interfaces are capability-gated.
- **Estimated or heuristic:** source cadence, severity bands based on requested FPS,
  adaptive recovery observations and possible-contribution attribution. Concurrent
  evidence can retain a secondary contributor. No automatic Wi-Fi blame.
- **Unavailable:** actual presented-video FPS/scanout/compositor deadlines on the
  current backend, isolated GPU decoder execution, true end-to-end input latency,
  A/V drift, exact retransmission success and hardware benchmark results. CPU
  present-call completion and GPU completion are not substituted for these.

Preparation timing uses the accepted launch origin independently of attempt setup.
The first recorded accepted mailbox publication may overestimate the first real
publication if bounded telemetry omitted observations; it is not the first visible
Xbox picture. Audio counters include startup and device-open failures. UI queue
rates include root-window UI work, not uniquely rendered video frames.

## Bounded and reversible behaviour

Timestamp pacing uses a three-frame decoded queue and existing two-frame input
channel. It never indiscriminately discards compressed references. RTP identities,
stream epochs and playback revisions prevent obsolete output crossing mode/session
changes. Stable Balanced/Smooth targets can decrease to zero; pressure increases
stay bounded with cooldowns. Network adaptation changes only future packet/frame
recovery windows; repeat feedback remains capped. Manual ceilings cannot raise a
service/profile limit. Policies apply on the next connection where indicated.

Stutter reports retain bounded samples/events and a 32 KB public JSON limit. The
serializer may omit older setup attempts and round float observations to 0.001 units;
integer identities/counters and retained events/samples stay exact. Authentication
checks are read-only; rejected credentials are replaced locally. Existing uncertain
POST guards, consent, gameplay deferral and upload caps remain. Reports are reviewed
when requested, with no scheduled reviewer.

The presentation observer is a narrowly documented patch to the existing
MIT/Apache-2.0 egui-wgpu 0.37.0, not a second renderer. See
[ADR 0006](adr/0006-presentation-observation.md) and vendored provenance/licences.
KScreen changes run off the media/UI threads. The guardian starts before applying a
known mode, requires confirmation within 15 seconds and restores on parent EOF/crash
or stream stop. It refuses stale plans and preserves external changes. OS/display
service failure can still prevent restoration. Gamescope's
[private protocol](https://github.com/ValveSoftware/gamescope/blob/master/protocol/gamescope-control.xml)
does not supply a verified readable/restorable previous override; capability
advertisement alone does not make changing that global state safe.

## Acceptance and release gates

Mandatory software gates: pinned Linux formatting/strict Clippy, workspace tests,
installer and native UI smoke/screenshots, licence/advisory checks, release-note
validation, AppImage build/launch and Flatpak build. Five additional Linux process
tests use the exact built guardian binary and simulated KScreen, covering partial
apply, stale plans, 15-second timeout/partial input, confirmation, EOF and parent
SIGKILL. macOS skips those five tests and is not evidence for their success.

Physical acceptance remains with the owner after release. Follow the complete
[v0.2.0 release checklist](../CHANGELOG.md) and [testing guide](TESTING.md): stable
baseline first, one experimental setting at a time, matched home/hotspot tests,
marked pause/report/export, presentation/decoder matrix, refresh preview/restore
on KDE, network/suspend recovery, audio and matched power/runtime measurements.
Keep v0.1.42 for rollback via the existing alternate-build installer. No CI or
simulation result is represented as measured original Ally performance.
