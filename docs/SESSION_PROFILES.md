# Manual local session profiles (v0.3.1)

Settings → Session profiles provides Home Wi-Fi, Mobile hotspot, Cloud Gaming and
Battery setup slots. Names describe your intended use, not an automatically detected
network or a measured performance result. Profiles are selected manually before
connecting and apply to the next stream you choose. NexusOS does not store SSIDs,
BSSIDs, IP addresses, console/account identifiers, tokens or game names in profiles.

Optional [source/power prompts](PROFILE_MATCHING.md) can offer a remembered setup
before a fresh launch (v0.3.2). They still require explicit acceptance and do not
identify a Wi-Fi network. Manual selection remains the default.

## Save, review and apply

1. Finish testing a setup and disconnect the stream.
2. Open a slot with Review. The page shows the current requests to be saved and any
   saved requests that Apply would select. List and per-slot review scroll positions
   are separate. B / All profiles returns to the same slot.
3. Save the reviewed current setup, or explicitly replace that slot's saved setup.
4. To reuse it, open the review again and Apply reviewed saved setup. Later manual
   changes invalidate an old review; return to the list and reopen it.
5. If decoder, zero-copy, presentation or requested GPU queue latency changes,
   restart NexusOS to activate all selected settings. Streaming-request changes take
   effect on the next connection. Hardware and service capability fallbacks remain.

Save, Apply and Delete are refused while a stream, console wake or sleep recovery is pending.
There is no automatic network detection/selection and no disruptive live switch.
Saving/deleting metadata keeps adviser recommendations/undo valid and does not refresh
the streaming configuration. Saving a slot does not change the active streaming requests. Deleting a slot does
not change them either. The Previous setup slot is reserved for rollback.

## Persistent previous setup

Before applying a different saved setup, NexusOS saves the current stream/render
requests to Previous setup. Both the backup and selected settings are committed in
the same atomic settings document before publishing the change. Storage failure
keeps the current settings. A concurrent settings change during I/O cancels the
operation and restores the current settings document where the filesystem permits.
Actual recovery failure is reported; normal settings persistence retries afterwards.

Review/apply Previous setup to restore those requests after a restart. This swaps the
two setups; it is one level of history, not an unlimited archive. Applying already
matching values does not replace the previous backup. Saving/replacing another slot
also leaves that backup alone. Delete it explicitly when no longer needed.

Manual edits made before opening a new review are shown as the new current setup.
Accepting that review intentionally replaces the listed streaming requests; unrelated
settings are kept. An edit after opening a review requires a fresh review instead.

## Scope and storage

The fixed-size typed snapshot contains the quality preset, resolution/FPS requests,
bitrate ceiling, adaptive network recovery, legacy/timestamp pacing, upscaling target/
method/sharpness, hardware decode/zero-copy, presentation request/queue latency,
refresh matching, IPv6 preference and the Remote Play 1080p request cap.

Account authentication, locale/region, controller mappings, RGB, audio, reporting,
application updates, intelligence enable/preference, TDP and system power limits
are not restored by profiles. Battery setup does not impose a wattage or prove an
energy saving. Environment overrides and backend/service restrictions still apply.
Requested presentation and FSR output are not actual display/source measurements.

Five fixed slots are stored under `nexus.sessionProfiles` in the normal local
`settings.json`, using the existing atomic settings store. Enum/bounds checks reject
unsupported values; a malformed slot is ignored without resetting unrelated settings.
Unknown profile metadata is discarded. Cloning normal settings does not allocate
profile strings: values are small Copy types. Summaries are cached when opening a
review, and no polling worker, network probe or public report field is added.

Older releases may discard unknown settings fields when they rewrite settings.
Back up settings.json before downgrading if the new profile slots must be retained.
Authentication is stored separately. See INSTALLATION.md for application rollback.

## Acceptance and later work

Automated tests cover persistence, previous-setup swaps, invalid/unknown metadata,
restart notices, already-matching requests, stale/busy reviews, deletion, write
failure, concurrent edits without holding a settings lock during I/O, controller B
and D-pad access to lower actions. UI screenshot coverage includes list and review.

On the Ally, save different home/hotspot setups, apply each after disconnecting and
check the selected requests/source resolution. Restart and restore Previous setup.
Check B returns to the same row and D-pad scrolls to Apply/Delete. Change a control
while a review is open, then verify it cannot overwrite that edit. Confirm sign-in,
controls, reporting consent and system power settings stay intact. Keep v0.3.0 as the
comparison build, and record matched timing/power measurements rather than assuming
profiles improve performance.

Automatic matching, learned per-device/network/source/power profiles, outcome history,
automatic trial/rollback and comparative calibration remain later Phase Two work.

## Accepted adviser changes (v0.3.4)

Explicitly accepting Nexus Intelligence advice also saves the current typed tuning
to Previous setup before applying. The shared slot holds one last different setup,
not separate histories per feature. Save failure keeps the current settings and advice.
Session-only adviser Undo retains this backup and saved profile metadata. After an
app restart, review/apply Previous setup normally; its restart guidance still applies.
