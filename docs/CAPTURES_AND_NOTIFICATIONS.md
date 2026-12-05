# Captures and notifications — v0.6

Open the in-game guide → **Take screenshot**. NexusOS retains one recent decoded
frame (less than two seconds old), releases the video-mailbox lock, then reads back
hardware pixels and encodes PNG on a separate background thread. The saved image is
at source resolution, before FSR/display scaling. It never includes NexusOS guides,
authentication panels, diagnostics or notifications. Remote console/game overlays
already present in the video can appear. Capture only content you are permitted to
save; no protected-content bypass is implemented.

**Guide → Capture gallery**, or **Settings → Captures**, offers on-demand refresh,
preview, opening the folder, and reviewed permanent deletion. B first cancels deletion,
then closes preview, then returns to Settings. Going Home keeps streaming with remote
input disabled; use Return to game when finished. In Gaming Mode the file-manager
handoff may be unavailable; files remain accessible in Desktop Mode.

Files live under the system XDG Pictures directory in **NexusOS/Screenshots** (normally
`~/Pictures/NexusOS/Screenshots`). There is no proprietary catalogue or title/account
metadata. Names contain UTC capture time. PNG files can be copied/exported with a file
manager. Root folders/files are owner-private on Unix; symlinks, hardlinked files,
foreign owners and unsafe names are rejected. Existing unrelated files are left alone.
An existing shared/insecure Screenshots folder causes an access error; choose ordinary
private permissions in Desktop Mode if you want NexusOS to manage it. Flatpak receives
only `xdg-pictures/NexusOS:create`, following the supported [filesystem permission
syntax](https://docs.flatpak.org/en/latest/sandbox-permissions-reference.html).

Resource limits: one admitted background action and one retained frame; dimensions
up to 3840×2160, with a free-space reserve of 128 MiB plus worst-case raw RGBA size;
48 MiB maximum file for gallery actions; PNG decoding bounded to 64 MiB; one 960×540
preview. Refresh scans at most 4,096 directory entries and lists up to 100 matching
captures; when limited, use Open folder for older files. No automatic capture,
replay buffer, video recording, periodic scanning or uploads. Hardware readback can
briefly cost CPU/GPU/energy when requested; no zero-cost or power improvement claim.
VA-API/DMA-BUF capture still needs original-Ally testing. Unsupported readback or
unknown/low free space produces a local failure message and notification.

**Settings → Notifications** contains the latest 64 events for this app session.
Events currently cover capture results, stream connection/interruption/closure,
battery thresholds (20%, 10%, 5%), and available NexusOS updates. Battery warnings
rearm after AC or charge above 25%; duplicate events are suppressed. No extra network
requests, monitoring thread or idle poll is added. Routine connection/update toasts
are suppressed during gameplay. Explicit capture outcomes and low-battery warnings
can show briefly; they do not take controller focus. Settings → **Do Not Disturb**
hides all these toasts, including battery warnings, while retaining history. It is
persisted in ordinary settings. Clear history affects only this session; notifications
are neither saved to disk nor included in diagnostic reports. Existing actionable
UI errors/guide feedback remain visible independently of Do Not Disturb.

Xbox friends/achievements, notification audio and recording/replay remain later work.
New audio enhancement remains deferred. Test the current-version checklist in
[CHANGELOG.md](../CHANGELOG.md) before relying on capture or PC recovery on the Ally.

## Category controls — v0.7

Settings → Notifications now has per-category toast switches in addition to Do Not
Disturb. Disabling a toast category keeps its events in the same bounded session
history and removes a currently visible toast from that category. Battery includes
critical warnings; leave it enabled to see those popups. See [interface controls](ACCESSIBILITY.md).
