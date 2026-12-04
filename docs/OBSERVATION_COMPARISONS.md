# Saved observation comparisons (v0.3.5)

Settings → Nexus Intelligence can compare two explicitly saved observations without
changing tuning. It reuses existing local history and adds no sampling, workers,
network probes or uploads. This is a read-only view of sampled evidence, not controlled
calibration, an automatic trial, statistical significance or a ranking of setups.

## Use

1. Enable advice and save two observations after disconnecting, as described in
   [OBSERVATION_HISTORY.md](OBSERVATION_HISTORY.md). Use similar durations, the same
   device, game scene, network, brightness, display refresh and audio settings.
2. Open the first saved record and choose Use this record as comparison baseline.
   The list shows the selected baseline. Open another saved record and choose
   Compare with selected baseline.
3. Review the observed source/power/decoded-size context and any compatibility reason.
   Confirm matching test conditions only if they actually matched. NexusOS does not
   detect the game/network or verify that affirmation.
4. Switch between observed differences, baseline setup and comparison setup. Requests
   remain separate from observed decoded size and output rates. No Apply or automatic
   winner is offered. Withdraw confirmation to hide the numerical differences again.
5. B/Back first returns to the saved-record review, then to the original list row.
   Clear comparison baseline returns to a valid settings focus. Restart clears the
   selection and confirmation; explicitly saved records remain.

Any successful history Save/Delete/Delete all clears the selected baseline. Save both
records before selecting the pair. A runtime revision plus exact slot/content checks
invalidate open comparisons after edits or reselection, including replacement with
identical values. A failed history write keeps existing records/selection. Pinning,
clearing selection, confirmation and comparison do not write any files.

## Compatibility guards

Both records must be valid completed segments. The view refuses numerical differences
for the same record, different streaming sources, unknown/mixed/different AC/battery
states, unavailable/changed/different decoded sizes, or different requested frame rates.
Durations may differ by at most two times. Sample cadences (windows per elapsed time)
may differ by at most 25%; integer cross-products make those boundaries deterministic.
These are conservative eligibility rules, not confidence estimates or proof of matching
conditions. Stable AC/battery does not identify a Wi-Fi network or measure watts.

An incompatible pair still permits reviewing both requested setups. There is no
confirmation button that bypasses a compatibility guard. A stale pair hides cached
readouts and asks for fresh selection. Streaming/pending recovery blocks opening
reviews; auth loss, suspend or a new active stream closes the existing history modal.
Input remains isolated from the dashboard/guide while navigating the modal.

## Measurement boundaries

Numbers are shown as baseline → comparison:

- Durations and percentages of stale sampled windows; these are not freeze durations
  or counts of visible stutters.
- Average decoded-output and mailbox-publication FPS; neither measures presentation
  or the game's simulation frame rate.
- NACKs, incomplete frames, decoder queue drops and decode errors per observed minute.
  Different duration counts are normalised; NACKs are not unique packet losses.
- Maximum sampled AU-release window gap, labelled unavailable if missing. These raw
  window maxima are not percentiles, compositor cadence or display timing.

Decoded size is actual observed decoder output, separate from requested resolution
and FSR output. Display timing, input latency and power measurements are unavailable.
Similar averages do not prove equal smoothness or battery life, and different numbers
do not establish that a changed setting caused them. Keep marked full diagnostics
for faults and use repeated matched hardware tests before choosing a default.

## Ally acceptance and rollback

Save two 40–60-second home Remote Play observations under matched conditions, using
a small manually chosen setup difference if desired. Check baseline selection,
confirmation/withdrawal, all three readouts and B navigation. Confirm incompatible
source/power/size pairs give an explanation; do not force a network fault. Saving or
deleting history should clear selection. Restart must retain saved records while
clearing the baseline. Verify current tuning, profiles, sign-in and reporting consent
stay unchanged and normal hotspot/cloud/suspend recovery still works.

No original Ally performance or battery gain is claimed. Existing Previous setup and
adviser Undo remain independent. Build rollback is Settings → Updates → Choose another
build → v0.3.4; the history/settings file formats are unchanged.
