# Source/power profile prompts (v0.3.2)

NexusOS can offer a remembered setup before a fresh dashboard connection. This is
an optional confirmation flow, not automatic tuning, network detection or proof
that a setup performs best. It uses four fixed contexts: Remote Play / Cloud Gaming,
each on AC or battery. No network/account/console identifiers are stored in bindings.

## Set up

1. Save a setup under Settings → Session profiles, then open its review.
2. Choose Remember for the appropriate source/power context. Home Wi-Fi and Mobile
   hotspot slots support Remote Play; Cloud Gaming supports cloud; Battery setup
   can be chosen for either source. Previous setup is reserved for rollback.
3. Turn on Ask about remembered profiles before connecting. It is off by default.
   The list shows remembered preferences and the latest available power reading.
4. Select a cloud game, connect to a console, or choose Wake and connect normally.
   When the remembered values differ, a native controller-friendly prompt offers
   Cancel, Use current settings and connect, or Apply saved setup and connect.

The prompt initially shows saved requests. Show current requests / Show saved requests
switches the readout through a controller-accessible button; details do not require
navigating a label-only scrolling section.

Cancel/B returns to the original screen and selection without waking/connecting.
Use current preserves tuning and overrides the remembered preference for this launch.
Apply saved persists the selected requests and Previous setup, then uses the normal
native launch/wake flow once. Source/service capability limits continue to apply.

A setting that needs application restart cannot be applied through Apply-and-connect.
Use current or cancel, apply that profile manually in Session profiles, restart and
connect. There is no automatic restart or disruptive mid-game setting change.

## Guardrails and limits

- Unknown power, an empty/unbound/deleted profile, disabled prompts or already
  matching values use the original connection flow with current settings.
- The app uses its existing power snapshot (normally sampled on the existing
  five-second platform cadence), not a new probe. A cable change can take time to
  appear. Applying rechecks the latest reading against the captured context; a
  changed/unknown context blocks Apply. Current remains an explicit option.
- AC/battery does not identify Wi-Fi. A remembered Home/Hotspot slot is your intent;
  use current or cancel if the intended network differs. Network-specific learning
  and automatic associations remain future work.
- Manual settings edits, profile edits, an active/pending connection, expired auth,
  failed persistence and restart-required settings cannot silently apply old advice.
  Repeated launch clicks cannot bypass the outstanding choice.
- Authentication loss and suspend discard an unconfirmed launch choice; it cannot
  reappear after sign-in or wake as an old connection intent.
- Reconnect, wake recovery after suspend and existing session retries do not show
  new prompts or select another profile. They keep the session's selected settings.
- Changing preferences only updates local metadata. It does not refresh the media
  configuration or discard adviser recommendations/undo. Tuning edits keep the
  existing stale-advice protection.

Four optional slot bindings and an enable flag live in the normal atomic settings
file. Invalid/unsupported bindings are ignored without resetting other settings.
Pending launch payloads exist only in memory; no private identifiers are copied to
profiles or public reports. No worker, timer, bandwidth test or telemetry upload is
added. The feature does not measure display timing or battery savings.

## Test on the Ally

Keep prompts off first and confirm the existing home/hotspot/cloud/wake flow. Save
a test profile with a different bitrate ceiling, leaving decoder and presentation
unchanged. Remember it for the current source/power context and enable prompts.

Test Cancel and B (same original screen/row, no wake/connect), Use current (unchanged
settings), and Apply saved (correct requested settings, one connection and Previous
setup saved). Repeat with Cloud Gaming and Wake and connect. A matching setup should
connect directly. Unplug/plug during a prompt and wait for the power display to
update; Apply should be unavailable for the old context. Test a restart-required
presentation profile and confirm the manual-restart guidance.

Run a sustained stream, open the guide and reconnect/suspend as before: no new
profile prompt should interrupt recovery. Compare actual negotiated stream settings,
not FSR output or requested resolution. Save marked stutter diagnostics for a problem.
A no-prompt result can mean missing power evidence, no binding or already-matching
values; inspect Session profiles rather than assuming detection of a home network.

Disable prompts or clear a context preference to return to manual selection. Saved
profiles and current settings remain. Older releases may discard new fields when
saving; back up settings.json before downgrading. See SESSION_PROFILES.md for the
persistent previous-setup scope and INSTALLATION.md for build rollback.
