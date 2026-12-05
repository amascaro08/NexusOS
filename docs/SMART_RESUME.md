# Smart Resume — v0.7

Enable **Settings → Smart Resume → Remember connected session**. It is off by
default. NexusOS remembers one session only after connected video is observed:
Xbox Remote Play, Cloud Gaming, or the optional native PC provider. Failed launches
are not remembered. There are no additional service requests or periodic file scans.
A bounded sleeping worker reads/writes one private bookmark; normal frames do not
perform filesystem I/O for this feature.

**Home → Continue Playing** opens a controller-friendly review. B cancels before
anything launches. Xbox continuations require the matching authenticated account;
the console must still appear with Remote Play enabled, and the cloud title must
still be in the current catalogue. Refresh availability explicitly if needed. An
awake console connects; a remotely wakeable console uses the existing cancellable
wake flow. Missing/unavailable sources produce feedback rather than guessed state.
The service still checks current entitlements and credentials. PC continuation
rechecks the private saved host/certificate/app during connection and uses current
per-host preferences. It also works through Browse offline when PC streaming is enabled.

Choose **Connect using current settings** or, for Xbox sources, **Restore saved
setup and connect**. Saved values are requests, not measured or negotiated quality.
Restoration preserves current power, UI, privacy and account preferences and retains
the Previous setup. Decoder/presentation changes that require restart cannot be
restored through this flow: review/apply them in Session profiles and restart first.
A changed review baseline or failed settings write cannot silently apply settings or
launch a stream. A PC bookmark does not overwrite its separate host preferences.

No stream starts automatically after application restart. NexusOS restores connection
context; Xbox, the cloud service or PC controls the actual game state. This is not
Xbox Quick Resume and does not save remote game memory.

## Sleep and wake

**Reconnect after sleep** remains separate from remembered-session storage. Existing
behaviour is retained by default: cleanly release input and stop a stream before
suspend, then wait at least three seconds for networking/authentication and complete
old-session teardown before connecting once. Disabling wake reconnection still stops
the stream cleanly before sleep. Waiting expires at one minute; choosing another
source, cancelling on Home, sign-out, account change or a disabled PC provider cancels
old intent. It does not automatically power on a console whose wake is unsupported.
Lost authentication waits for matching sign-in within that deadline. PC uses its
existing private pairing. Normal reconnect policies apply after a new session starts.
Original-Ally suspend/service ordering and live recovery remain hardware acceptance.

## Privacy and recovery

The bounded file is `resume/last-session.json` under NexusOS's standard per-user data
directory (normally `$XDG_DATA_HOME/nexusos`, or `~/.local/share/nexusos`). It contains
one provider/source identifier, a short title/console label, saved streaming requests,
UTC save time, and an opaque hash binding Xbox records to the authenticated user-hash
claim. No access/refresh tokens, credentials, network addresses or artwork URLs are
stored. A changed service account binding safely hides the old record; play a new
session to replace it. AppImage Desktop/Gaming Mode use the same data directory;
Flatpak has its own sandbox data. Unix roots/files are owner-private (0700/0600).
Links, insecure ownership/permissions, unsupported versions, oversized/corrupt data
and unsupported values are refused. Corrupt/unsafe files are preserved for deliberate
manual recovery. This bookmark is excluded from diagnostic exports and GitHub reports.

**Forget remembered session**, or disabling Remember through the UI, requests removal
without affecting authentication, console/PC data or captures. Storage errors appear
in Smart Resume settings. If the store is corrupt, close NexusOS and deliberately
remove only `resume/last-session.json` after inspecting/backing it up; never paste its
private identifiers into a public report. Restoring v0.6.0 leaves the separate file
on disk but does not load it. No automatic tuning learns from this bookmark.
