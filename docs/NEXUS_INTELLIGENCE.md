# Nexus Intelligence — first Phase Two increment

v0.3.0 introduces an optional deterministic local adviser, not a chatbot or an
automatic tuner. It reuses Phase One telemetry on the existing one-second diagnostics
gate. It adds no network probes, background thread, service, account or uploads.
Existing report consent and contents are unchanged.

## Use

Open Settings → Nexus Intelligence, enable advice and choose Responsiveness,
Balanced or Smoothness. Connect normally and allow at least 30 uninterrupted fresh
video observations (roughly 30 seconds after the first baseline observation).
Review the result in Settings after disconnecting. A result may recommend no change.

Advice never changes the running stream. Apply explicitly for the next connection,
or dismiss it. Apply checks that settings still match the observation baseline and
that streaming, pending console wake and sleep recovery are inactive. A stale
recommendation cannot overwrite manual settings. Reset observations after changing
settings. Recommendations are heuristic possible improvements, not proven causes
or claims of hardware performance gains.

Undo last adviser change is available after disconnecting, during the current app
run, only while settings still match the accepted change. Later manual edits are
preserved. Reset observations/undo history or disabling advice clears this in-memory
history. Disabling does not undo an accepted change. Accepted settings and the enable/preference controls persist through the
normal atomic settings store; recommendations, counters and undo do not survive an
application restart. No network names, addresses, console/account identifiers or
learned profiles are stored by the adviser.

## Initial rules and bounds

- A baseline plus 30 fresh observations is required. Duplicate/too-fast observations
  cannot accelerate the minimum window. Video stalls, counter resets, source changes,
  settings changes and observation gaps over 2.5 seconds break accumulated evidence.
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
  a 60-fresh-observation cooldown before another assessment.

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
