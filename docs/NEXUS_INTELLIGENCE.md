# Nexus Intelligence

v0.3.0 introduces an optional deterministic local adviser, not a chatbot or an
automatic tuner. It reuses Phase One telemetry on the existing one-second diagnostics
gate. It adds no network probes, background thread, service, account or uploads.
Existing report consent and contents are unchanged.

## Use

Open Settings → Nexus Intelligence, enable advice and choose Responsiveness,
Balanced or Smoothness. Connect normally and allow at least 30 uninterrupted fresh
video observations and at least 30 elapsed seconds after the first baseline observation.
Review the result in Settings after disconnecting. A result may recommend no change.

Advice never changes the running stream. Apply explicitly for the next connection,
or dismiss it. Apply checks that settings still match the observation baseline and
that streaming, pending console wake and sleep recovery are inactive. A stale
recommendation cannot overwrite manual settings. Reset observations after changing
settings. Recommendations are heuristic possible improvements, not proven causes
or claims of hardware performance gains.

Undo last adviser change is available after disconnecting, during the current app
run, only while settings still match the accepted change. Later manual tuning edits
are preserved. Undo restores the before-change tuning and keeps the persistent backup
and current saved-profile metadata. Reset observations/undo or disabling advice clears
this session-only undo, without reverting selected settings or deleting saved profiles.

Since v0.3.4, accepting a different supported recommendation also writes the current
stream/render requests into Session profiles → Previous setup. The selected requests
and backup are saved atomically before either runtime tuning or adviser state changes.
Failed writes retain the recommendation or undo action; concurrent manual edits are
rechecked and restored to disk before returning an error. A connection starting during
persistence also prevents runtime publication and restores the baseline on disk. Streaming, console wake,
pending connection/recovery and open profile/history reviews block Apply/Undo.

After restarting, review/apply Previous setup through Session profiles for persistent
rollback. This shared slot retains one prior different setup: applying another profile
or recommendation replaces it. It contains stream/render requests, not a full settings,
authentication, system-power or account backup. Applying it manually uses the existing
restart guidance. Recommendations, counters and session undo still do not survive app
restart; accepted settings and the backup do. No network/account identifiers are added.

## Initial rules and bounds

- A baseline plus 30 fresh observations and at least 30 elapsed seconds is required. Duplicate/too-fast observations
  cannot accelerate the minimum window; accepted 750 ms sampling still needs 30 real seconds. Video stalls, counter resets, source changes,
  settings changes and observation gaps over 2.5 seconds break accumulated evidence.
  A later video stall or loss of connection/media evidence retracts completed advice; later decoder queue/error evidence
  retracts an outstanding recommendation without suggesting a network fix. New launch,
  suspend or authentication loss discards pending advice, retaining selected settings
  and any accepted undo. Non-finite/reversed clocks cannot reuse earlier evidence.
- At least six windows containing increases in NACK/incomplete-frame counters, with
  no decoder queue overflow/error evidence, can suggest enabling the existing optional
  adaptive recovery/bitrate policy. High RTT alone does not qualify. A user bitrate
  ceiling is preserved; service/profile limits still apply.
- With no packet-recovery evidence or decoder errors, six uneven assembly-release
  observations can suggest optional timestamp pacing: Balanced or Smooth according
  to the selected preference. Responsiveness avoids suggesting additional buffering.
  Already enabled pacing is not silently retuned. Assembly-release gaps are not
  display timing or proof of a network problem.
- With low battery (20% or less), explicitly known unplugged state and upscaling
  enabled, advice can suggest reducing optional upscaling work. Resolution, bitrate,
  decoder and power limits remain unchanged. Battery savings are unmeasured.
- Decoder queue/errors suppress network/pacing recommendations and direct the user
  toward diagnostics. At most one recommendation is retained; after assessment the
  adviser waits for a new session, reset or dismissal. Dismissal/acceptance introduces
  a cooldown of at least 60 fresh observations and 60 uninterrupted elapsed seconds,
  followed by a separate 30-window/30-second observation. An interrupted cooldown
  starts over; no running stream is changed. Counters remain bounded.

The rule order is local pipeline pressure, network recovery, pacing, then optional
upscaling work. Counters saturate at the assessment window; no unbounded history,
per-frame processing, synthetic speed test or display calibration is introduced.

## Manual session profiles (v0.3.1)

The separate Settings → Session profiles page saves reviewed stream/render setups
and a persistent Previous setup backup. It works independently of the adviser and
stores no network identifiers. See [SESSION_PROFILES.md](SESSION_PROFILES.md).
These are manual presets, not learned outcomes or automatic network associations.

## Remembered source/power preferences (v0.3.2)

[Profile prompts](PROFILE_MATCHING.md) offer a manually remembered setup before a
fresh connection using known power/source context. They are optional and require
confirmation, with a current-settings override. This does not implement learning,
automatic trial tuning or comparative hardware calibration.

## Local observation history (v0.3.3)

[Observation history](OBSERVATION_HISTORY.md) reuses the existing diagnostics gate while
advice is enabled. After disconnecting, review and explicitly save up to eight records
of bounded telemetry and typed setup requests. Saved entries survive restart; advice
and undo remain session-only. Saved history is separate from settings, contains no
network/account identifiers, and is not uploaded or used for automatic decisions.

## Guarded adviser acceptance (v0.3.4)

The timing and persistence guards above strengthen explicit adviser acceptance before
any future automatic trials. Nothing applies on a timer or chooses a learned best
setup. Reuse the saved observation history for manual comparisons; no measured original
Ally performance, battery savings or display calibration is claimed.

## Read-only observation comparisons (v0.3.5)

[Saved observation comparisons](OBSERVATION_COMPARISONS.md) show normalised evidence
from two saved segments, with source/power/size/cadence guards and explicit user
confirmation of external conditions. They neither rank setups nor apply tuning.
This is a manual evidence view; automatic trial evaluation and actual hardware
calibration remain future work.

## Remaining Phase Two work

Automatic adjustments require additional observation/cooldown/rollback acceptance
and independent opt-in. Automatic device/source/power/network profile matching, comparison
history, minimum useful sample counts and reset/manual controls remain subsequent
increments. They must minimise retained identifiers and never leak into public
reports. Guided calibration comparing supported decoding/presentation paths remains
separate work; these recommendations do not perform that experiment.

## Validation

Deterministic tests cover observation duration, duplicate/stale video, high RTT alone,
source/counter/time discontinuities, decoder pressure, preferences, missing/plugged
battery evidence, disabled operation, explicit acceptance, undo and manual override
protection. The controller integration test navigates Apply and Undo and verifies the
settings store. Existing category/navigation and screenshot tests include the new page.

On the Ally, start with advice disabled and confirm unchanged streaming. Enable it,
observe home/hotspot sessions, and verify no setting changes during play. After
reviewing a recommendation, disconnect, apply, reconnect and compare the same game
under the same conditions. Undo after disconnecting if it worsens results; mark a
pause and export diagnostics. An unchanged or no-change result is valid. Check that
new manual settings suppress stale Apply/Undo, and that disabling clears advice.

## Passive battery measurements (v0.3.6)

System settings now offer [local battery observations](BATTERY_MEASUREMENTS.md),
independently of advice. They are not saved into observation comparisons or used to
automatically tune settings. Sensor support, estimate accuracy and efficiency gains
require original Ally measurements. Learned efficiency optimisation remains planned.
