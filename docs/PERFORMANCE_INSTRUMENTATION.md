# Performance instrumentation

## Current output increment

Three independent callback boundaries are observed:

| Boundary | Meaning | Does not measure |
| --- | --- | --- |
| Decoded | Entry to decoder output callback, before RGB/pacer work | Source frame identity, asynchronous hardware execution time |
| Optional pacer release | Due decoded output accepted for delivery by the pacer | Unpaced bypass, GPU/display timing |
| Mailbox publish | Decode-thread mailbox callback after writing a frame | Mailbox consumption, GPU upload/submission, compositor or scanout |

Each stage retains the last 256 intervals in microseconds and reports milliseconds:
average, nearest-rank p50/p95/p99/max. Zero intervals from bursts are retained.
A full one-second observation window is required before observed FPS is available.
One frame gives a rate but no interval distribution. During a stopped stage the last
interval distribution remains historical, observed FPS becomes zero and time since
last callback grows. Silence is sampled at one Hz; it is not an exact freeze onset.
An entirely unobserved stage has no silence measurement. Optional-pacer output is
zero when bypassed; it must not be interpreted as a failed video stage.

A fixed 256-event channel serves all three producers. `try_send` never waits for the
host; overflow drops only telemetry. App-lifetime omissions explicitly make callback
counts incomplete. The host drains at most 256 events per existing poll and sorts fixed
arrays only at one-second publication. No new timer/thread, GPU readback, network
request or dependency is introduced. Snapshot values stay unchanged between windows,
avoiding additional continuous UI repaints. Recording uses monotonic `Instant`; stale
events from an earlier epoch are ignored and stage history resets on session change.
This cannot identify old asynchronous decoder output that the backend itself fails
to distinguish; source/output association remains a separate task.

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

## Remaining stage coverage

- RTP timing/assembly/ordered release and paired decoder input queue/call timing exist.
- Exact source identity through asynchronous or reordered output is still incomplete.
- Mailbox consumption/overwrites, GPU texture/import and render submission cadence need
  independent observations; existing render-completion age is an upper-bound estimate.
- Actual presentation/displayed FPS and compositor feedback are **unavailable**.
- Adaptive pacing/jitter/bitrate changes depend on trustworthy observations and
  deterministic impairment comparisons; this increment does not change those policies.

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
