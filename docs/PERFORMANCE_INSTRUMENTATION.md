# Performance instrumentation

## v0.2.0 consolidated instrumentation

Preparation duration uses the controller's accepted-launch origin and has explicit
ready/optional-token-missing/failed/cancelled outcomes. Per-attempt setup milestones
retain their own attempt origin. The host separately records accepted launch → first
**recorded accepted mailbox publication** using the existing bounded observation
channel. It excludes UI command-queue delay, may overestimate the first publication
when telemetry is omitted, and does not establish a visible/usable first picture.

Optional timestamp-pacing counters describe decoded-frame scheduling/eviction and
missed client release deadlines, not compositor deadlines. Experimental recovery
windows are reported separately from packet-assembly time. Packets arriving after a
NACK may be reordered originals: their delay and count are neither RTT nor confirmed
retransmission success. Selected-pair STUN RTT is measured asynchronously with response freshness and expiry;
RFC 3550 packet jitter is distinct from ordered buffer wait. The surface observer
records concrete configured modes/capabilities and UI queue/request boundaries.
KScreen reports refresh only on supported Desktop sessions. Actual compositor/display
feedback remains unavailable. Requested wgpu queue latency 1/2 is not measured display
latency. The full measured/estimated/unavailable inventory is in the completion guide.

Heuristic event bands scale with requested FPS (not claimed source/display FPS).
The configurable trigger still controls which anomalies create events. Pipeline
severity is not a claim that an irregularity was perceptible. Hidden streams retain
callback telemetry; host UI progress counters mirror at the existing one-Hz cadence
until the stream is shown again. No per-frame redraw is required while hidden.

Audio health is sampled from existing atomic output counters once per diagnostics
window: output samples zero-filled on underrun and input chunks omitted for capacity
or device-open failure. These are app-lifetime counts and can include startup; they
do not establish audio latency, A/V drift or a cause for a contemporaneous video gap.
Counter sampling does not take the audio-output mutex or change the realtime callback.

See [the completion checklist](PHASE_ONE_COMPLETION.md) for limits and acceptance.

## Current output increment

Five independent callback boundaries are observed:

| Boundary | Meaning | Does not measure |
| --- | --- | --- |
| Decoded | Entry to decoder output callback, before RGB/pacer work; verified source metadata when supplied | Isolated asynchronous GPU decode execution time |
| Optional pacer release | Due decoded output accepted for delivery by the pacer | Unpaced bypass, GPU/display timing |
| Mailbox publish | Immediately after accepted triple-buffer publication | Mailbox consumption, GPU upload/submission, compositor or scanout |
| Mailbox acquisition | First reader update that acquires a newly published frame | Redraws of retained frames, rendering or display |
| GPU preparation | Successful renderer prepare callback; CPU duration of preparation | Actual queue submission, GPU execution or display |

Each stage retains the last 256 intervals in microseconds and reports milliseconds:
average, nearest-rank p50/p95/p99/max. Zero intervals from bursts are retained.
A full one-second observation window is required before observed FPS is available.
One frame gives a rate but no interval distribution. During a stopped stage the last
interval distribution remains historical, observed FPS becomes zero and time since
last callback grows. Silence is sampled at one Hz; it is not an exact freeze onset.
An entirely unobserved stage has no silence measurement. Optional-pacer output is
zero when bypassed; it must not be interpreted as a failed video stage.

A fixed 256-event channel serves all observed boundaries. `try_send` never waits for the
host; overflow drops only telemetry. App-lifetime omissions explicitly make callback
counts incomplete. The host drains at most 256 events per existing poll and sorts fixed
arrays only at one-second publication. No new timer/thread, GPU readback, network
request or dependency is introduced. Snapshot values stay unchanged between windows,
avoiding additional continuous UI repaints. Recording uses monotonic `Instant`; stale
events from an earlier epoch are ignored and stage history resets on session change.
Source metadata now retains its decoder generation independently of the app epoch;
these counters must not be equated. Backend association and reset handling are described
below; unknown output must not acquire a previous frame’s identity.

Pacer input overflow and internal oldest-decoded-frame eviction are separate
app-lifetime counters. Neither counts discarded compressed reference frames.
The working stream settings and pacer algorithm remain unchanged.

## Access and export

Guide/HUD detailed statistics show callback rates, p95/p99/max, silence and omission/
eviction counters. Full output summaries are written to existing local logs at most
once per five seconds after an observed decoder output. Save logs exports them through
the existing bounded log tail; it is not an unlimited recording of the whole session.

Opt-in stutter issues retain the latest numeric output summary and per-sample
eviction counts alongside the existing bounded history, within the same 32 KB issue
limit. The latest summary is not historical per-event output evidence. No new identifiers, raw log upload or automatic review are introduced.
Older cached reports remain readable. Existing confidence/attribution rules are
unchanged: a cadence gap alone does not prove Wi-Fi, GPU or display failure.

## Stage coverage and limits

- RTP timing/assembly/ordered release and paired decoder input queue/call timing exist.
- Native FFmpeg complete-AU and VideoToolbox paths preserve verified input association.
  Arbitrary byte-stream parsing or a backend that omits metadata remains unknown.
- Mailbox acquisition, exact unread overwrites and CPU GPU-preparation work are observed.
  CPU preparation spans import/upload work as a combined boundary. The presentation
  observer adds actual root-window queue submission/request cadence, including UI;
  it cannot identify unique displayed video. Render-completion age is an upper-bound
  estimate, not scanout timing.
- Actual presentation/displayed FPS and compositor feedback are **unavailable**.
- Optional v0.2.0 pacing/jitter/bitrate policies have deterministic impairment and
  timing comparisons; defaults preserve existing behaviour. See the completion
  inventory for measured network inputs and policy bounds.

## Hardware comparison

Compare the previous release with this increment using the same game, Wi-Fi/hotspot,
brightness, refresh rate, decoder, audio and power profile. Test Smooth playback both
off and on. Play for at least ten minutes, including the loading transition that
previously stalled, and mark any perceived stutter using the configured shortcut.
Capture Save logs after a problem and note whether audio/input continued. Include
connection time, reconnect result and whether Wi-Fi authorization prompts appeared.

Compare decoded versus publish cadence/silence; use omission/eviction counters to
qualify interpretations. No submitted/published callback is proof of a displayed
frame. No performance, latency or battery improvement is claimed without original
Ally measurements. Reinstall the previous release AppImage to compare/revert; automatic
known-good AppImage retention/rollback remains planned.

## Source association (0.1.37)

`SourceTiming` contains a monotonic admitted-input ID, decoder generation, raw RTP
timestamp and observed first-packet/packet-set-completion/ordered-release times.
The transport observations are not wall clocks or proven sender encode times. Input
IDs distinguish duplicate/wrapping RTP timestamps and remain monotonic across reset;
ID exhaustion disables association rather than reusing an identity.

FFmpeg 7.1's [COPY_OPAQUE API](https://ffmpeg.org/doxygen/7.1/group__lavc__core.html)
propagates a caller-owned opaque value from a packet to associated output frames.
The implementation copies only an integer token, never dereferences it, leaves PTS/DTS
unchanged and retains a fixed 128-entry token/context table. No per-packet bookkeeping
allocation or compressed-payload copy is added. Entries can match reordered or multiple
outputs; absent/evicted entries are unknown and do not discard video. Reset clears entries
without reusing tokens. This is packet/input association, not a guarantee that every
input produces exactly one frame. Native streaming supplies complete access units;
arbitrary byte-stream parser mode deliberately supplies no exact association.

VideoToolbox carries the same source context in its existing per-submission callback
reference. Fallback forwards it unchanged, including resubmission of the failing input.
The immutable Frame retains context through the existing pacer and mailbox. Output
stats show per-epoch observed mapped/unknown counts and the latest actual identity;
unknown output clears the latest identity. Omitted telemetry qualifies these counts.
The report retains only the latest summary, not a per-frame identity timeline.

Matching FFmpeg output also restores its own input received/submitted times instead
of using whichever later call happens to release it. Without verified association,
legacy latency values remain estimates. None of this implements an RTP clock mapping,
new pacing policy, source encode timing, mailbox consumption or display feedback.

Tests use a generated twelve-frame H.264 sequence with deterministic B-frame reordering.
Independent solid-luma content verifies the identity and timestamps, including delayed
drain, reset and RTP wrap. Additional tests cover duplicate timestamps, bounded eviction,
unknown backend metadata, arbitrary byte streams, fallback resubmission, queue/reset
handoff, native macOS callbacks and old-report compatibility. Original Ally VA-API
validation and matched battery/performance measurements remain pending.

## Mailbox and generation boundaries (0.1.38)

The triple buffer's atomic publish result counts an overwritten unread value. The
writer separately tracks whether that value was a frame or a clear marker. Publishing
a new frame over an unread frame increments overwrites; clearing an unread frame
increments cleared-unread; replacing a clear marker increments neither. Consumer
acquisition is counted once per new published frame, including `latest`; repeated
redraws of its retained Arc do not count again. Concurrent counters are sampled
independently, so only a quiescent final snapshot supports exact accounting identities.

Each entry carries an entry-ready Instant captured immediately before publication.
First acquisition measures entry-ready-to-reader handoff; it can include producer
pre-publication scheduling and UI delay. This is an upper bound on residence after
the atomic publication, not total decoder-to-display latency. Publication cadence
likewise observes the post-publication callback, rather than timing the atomic exchange.
GPU callback timing covers CPU renderer preparation, including resource lookup/import/
upload/encoding work inside that call. It excludes separate UI target setup and does
not isolate GPU execution, actual queue submission or compositor timing. Failed/skipped
preparation is not counted as successful preparation. GPU timing remains unavailable
on the CPU image fallback. Per-window work samples become unavailable when none occur.

The decoder and mailbox share the same generation counter. Known old output is rejected
at publication; cached known-old pictures are hidden on reader acquisition, and queued
old GPU callbacks are skipped before touching the renderer. Such skips do not increment
GPU errors or cause CPU fallback. Earlier decoder/pacer observations can still record
an old output before the mailbox rejects it. Checks are admission boundaries, not a
cancellation barrier for work already submitted or a guarantee against every in-flight
reset race. Unknown source identity preserves the existing flush/clear fallback.

Mailbox counts are app-lifetime atomics sampled at most once per second using the
existing host poll; their first sample is unavailable until observed. Logs include
bounded five-second summaries during an active session, and reports include only the
latest numeric counter snapshot. Observers copy only source/timing metadata and never access pixels or retain an
extra frame. No new timer/thread, readback, network request or unbounded queue is introduced. Original Ally performance/power acceptance is pending.

## Nominal RTP clock and resolution (0.1.39)

Only accepted mailbox publications with verified native H.264 source metadata advance
an observation-only clock at the negotiated path's nominal 90 kHz rate. This follows
[RFC 6184 §5.1](https://www.rfc-editor.org/rfc/rfc6184#section-5.1); no new protocol
negotiation, RTCP synchronization or playback scheduling is introduced. Raw wrap is
unwrapped using bounded signed differences, with a 64-entry identity cache. Repeated
input IDs/timestamps are metadata observations, not proof of duplicate displayed pixels.
Reordering does not rewind the forward watermark. Missing metadata remains unavailable.

Two progressing distant observations confirm a discontinuity; a single outlier does
not reset the map. Generation changes and observation gaps over two seconds reanchor.
A phase magnitude above 250 ms resets the local diagnostic reference on forward
progress. Thirty-second rebases preserve nominal projected time. Phase is callback
arrival minus the local nominal map, combining transport, decode, pacer and scheduling
effects; it is neither latency nor proof of sender oscillator drift. Maximum phase/step
and reset counters are retained in the session summary. Overflow can omit observations.
The existing one-Hz publication and bounded channel/log/report limits remain unchanged;
there is no new worker, timer, GPU readback or automatic settings change.

Startup request snapshots the effective local resolution preference, not server
acknowledgement. Latest decoded size comes from accepted decoder output. Reported
stream metadata and local upscale target remain separate. The compact HUD prefers
available decoded dimensions. A 720p → 1440p FSR label describes local output, not
native 1440p detail. The Remote Play 1080p toggle is a maximum request: 720p profiles
stay 720p and the service may send less than requested.

“Input max (~5s)” is the maximum accepted decoder-input interval in the last published
approximately five-second health window. It remains visible until that summary changes;
it is not continuous delay or actual presentation. Detailed stats also show the latest
input-window maximum. A visible pause needs surrounding evidence for attribution.

## Retained setup history (0.1.40)

The latest four orchestrator attempts retain fixed numeric milestone fields and outcomes,
oldest first. `stages_ms` contains cumulative milliseconds since that attempt began, in
this order: start, stale-session cleanup finished (best effort), session creation response,
provisioned plus traversal preparation, local description/candidates ready, SDP answer
received, successful candidate exchange, peer path confirmed. `None` is unobserved; zero
is a valid observation under clock resolution. These are client call boundaries, not
isolated server latencies. Candidate exchange errors do not mark success. A fixed outcome
identifies in-progress, peer-connected, retrying, failed or stopped. `ended_ms` is the
terminal observation time, potentially including gameplay; never call it connection latency.

The pausable monotonic clock supports deterministic tests. Milestones record once, reject
backwards observations and require the current attempt token; late work cannot rewrite a
new attempt's timing. This guards diagnostic metadata, not every protocol race. Four slots
bound storage; `omitted_attempts` counts older attempts. A new launch clears previous history,
even if authentication fails before an attempt starts. Disconnect preserves current history.

Detailed stats shows the latest reached milestone. Explicit Save logs includes full history,
and the one-Hz typed stutter snapshot includes its latest available history within the same
32 KB bound. No raw errors, targets, tokens, IPs or SSIDs are added. No new polling timer,
thread, media event or GPU readback is needed. Snapshot changes only at milestones/outcomes.
Earlier transfer-token authentication and retry delays are outside each attempt's origin.
First RTP/decoded/mailbox/display correlation is future work; peer confirmation is not a
picture. Use a stopwatch alongside exports for a paired startup comparison on the Ally.

### Controller forwarding observations

During active input polling, local source state/counters are sampled every 125 existing
input ticks (nominally one second), and on focus/activity/device changes. Counters are
app-lifetime; button samples exclude stick-only movement and do not prove forwarding.
The existing one-second host sampling gate records control/input open, message handshake,
authorization sequence issued, input flush running and transport enqueue acceptance/failure.
These are not service authorization acknowledgements, wire delivery or remote input effect.
No extra hardware polling, network probe, timer/thread or controller values are uploaded.
Detailed stats and explicit Save logs expose current observations; opt-in structured reports
retain their latest one-Hz sample. A frozen sampler count can have several causes and does
not independently prove a thread failure. Compare while the failure is active.

Aggregate A counts separately observe physical detection, merged A after shortcut/focus
filtering, and A queued after game-button remapping. Keyboard/paddle A can contribute
after filtering; swapping A/B changes the queued A count. These are cumulative counts,
not captured button values or a gameplay input trace, and never prove remote receipt.

## Pacer idle backlog (0.1.41)

When fresh decoded output arrives after the existing 200 ms arrival-gap reset, the pacer
clears its pre-pause decoded queue before rebuilding the existing cushion. These omissions
contribute to the existing pacer eviction count. They are intentional obsolete decoded
output, distinct from compressed input overflow, packet loss or decoder failure. No new
telemetry channel, timer, thread or GPU readback is added. Steady-state pacing, estimated
interval, queue bound and defaults are unchanged. A specific delayed-pacer reproduction
is fixed; the owner's visible pause and actual hardware/power gains remain unconfirmed.

## Pacing mode admission (0.1.42)

Each queued decoded frame carries a playback revision and stream epoch. An atomic word
combines the enabled bit and transition revision so off/on cannot restore an old token;
reapplying identical settings does not change it. The worker clears obsolete context and
cadence on its existing wake, without an extra timer or polling. Final admission checks
run inside the existing sink mutex shared with direct output. This prevents an old queued
picture waiting behind newer direct output from publishing after it. Already entered sink/
GPU/compositor work is not cancelled. Decoder-generation admission remains the separate
mailbox guard; stream epoch is not a decoder generation. Obsolete mode/epoch omissions
contribute to the existing pacing eviction counter, never network/codec loss. Mode/epoch-rejected
pictures are omitted from pacer-stage observations; downstream mailbox-generation
admission remains separate. Queue bounds remain two input frames
plus the existing two-frame pacer; no pixel access, new thread or timer is introduced.
