# Local observation history (v0.3.3)

Settings → Nexus Intelligence can retain up to eight explicitly saved observations
on this device. Enable advice, stream for at least 30 seconds with at least 30 fresh
sampled windows, then disconnect and choose Review latest observation. Compare the
observed telemetry and setup requests using the controller-accessible selector.
Save reviewed observation locally is explicit; streaming never writes this file.

The collector reuses the existing diagnostics gate, normally once a second. It adds
no thread, polling timer, network test or upload. A fixed-size in-memory accumulator
covers at most the first ten minutes of a continuous segment. Once capped, later
samples do not extend its metrics. No full stream, packet trace or screenshot is
stored. Saving a ninth record evicts the oldest saved record; deleting a record
allows another to fill the space. Unsaved observations do not survive an app restart. A new connection attempt clears
the previous unsaved candidate, including when the new attempt fails.

## Compare two saved records (v0.3.5)

[Saved observation comparisons](OBSERVATION_COMPARISONS.md) add a session-only baseline
selection and guarded read-only pair view. Save both runs first, select a baseline,
open another saved record and explicitly confirm matching conditions. No settings,
file formats or automatic tuning decisions change.

## What the record means

- Remote Play or Cloud Gaming source; sampled AC/battery state, with unknown or
  mixed/unavailable power labelled explicitly. Power is a context, not measured watts.
- The typed stream/render requests selected during the observation. Service limits,
  hardware fallbacks and actual decoded quality can differ from these requests.
- Observed duration; fresh/stale sampled windows. A stale window means decoded or
  mailbox-publication counters did not advance between observations. It is not a
  count of visible stutters or proof of a display freeze.
- Latest observed decoded size, marked if it changed within the segment. This is
  separate from FSR output and requested resolution.
- Average decoded-output and mailbox-publication rates from counter deltas divided
  by observed duration. Neither is rendered/presented FPS or end-to-end latency.
- NACK, incomplete-frame, decoder queue-drop and decoder-error counter deltas.
  NACKs are not unique packet losses or proof of Wi-Fi congestion.
- Maximum sampled access-unit-release window gap. This retains the measurement
  boundary of the existing decoder-input telemetry, not actual display timing.

Too-fast/duplicate calls cannot accelerate the duration requirement. Time gaps over
2.5 seconds, clock reversal, counter resets, source changes or supported stream/render
request changes start a new segment. Profile metadata changes do not. Stale-video
windows remain in the segment and lower its rates; a segment still needs 30 fresh
windows to qualify. Unsupported current requests produce no candidate.

Only the final qualifying segment is offered when the connection ends. Suspend discards
the unsaved segment before recovery. Reset observations clears the unsaved candidate;
disabling advice clears in-memory collection and adviser undo but preserves explicitly
saved history. Existing settings and profile selection remain independent.

## Privacy, storage and recovery

`observations.json` lives beside `settings.json` in the NexusOS configuration directory
(normally `~/.config/nexusos` on Linux). It is independent of
authentication and saved profile settings. Its fixed schema contains no free-form
names, game/account/console IDs, SSIDs, addresses, credentials or report data. It is
not included in public stutter reports. This history never drives automatic tuning.

Loading is capped at 64 KiB, accepts only the supported schema and validated requests,
and leaves unreadable/unsupported files untouched. The screen reports read failure;
Review delete all observations explicitly resets the file. Save/Delete commit through
an exclusive private temporary file and atomic rename before changing in-memory saved
history. Failed writes retain existing records and the unsaved candidate. Unix files
are created with mode 0600. In-memory/smoke settings stores retain history in memory
only. No files are written while a stream or pending connection/recovery is active.

Open a saved record to review or delete it. Review delete all observations requires
a separate confirmation, initially focused on Back. B returns to the original row.
Save/Delete restores a valid settings focus when the old row disappears. Current
tuning, saved profiles, tokens and diagnostic reports are unaffected by deletion.

## Compare on the Ally

1. First leave advice off and confirm normal home/hotspot/cloud streaming and recovery.
2. Enable advice, play the same scene for at least 35 seconds and disconnect. Review
   telemetry versus requested setup, cancel with B, reopen and explicitly save.
3. Restart NexusOS and verify the saved entry remains. Try another setup under matched
   network, game, brightness, refresh and power conditions; save a second observation.
4. Check that stalls contribute stale windows and lower sampled output rates, while
   gaps/reconnects/settings changes do not combine unrelated segments. Do not interpret
   a source/frame-rate change as proof of better performance.
5. Test single Delete, cancel Delete all, then confirm Delete all. Verify settings,
   profiles and authentication remain. Suspend/reconnect should stay free of new prompts.

The original Ally must validate controller focus and real telemetry. No battery,
connection-time, visible-stutter or display-cadence improvement is claimed. This is
an evidence notebook, not controlled calibration, a learned network profile, an
automatic optimiser or a quality score. Retain full marked stutter reports for faults.

Build rollback is Settings → Updates → Choose another build → v0.3.2. The separate
history file can remain; v0.3.2 does not use it. Disable advice to stop new collection.
