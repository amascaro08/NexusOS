# Independent recovery — v0.4

Introduced in v0.4.0. The installed `nexusos-recovery` command uses bundled
Python standard-library code, independently of the Rust application. It is user-local
and has no root privilege. Existing Steam/Desktop fallback remains available.

```sh
~/.local/bin/nexusos-recovery status
~/.local/bin/nexusos-recovery previous
~/.local/bin/nexusos-recovery restore-previous
~/.local/bin/nexusos-recovery disable-session
~/.local/bin/nexusos-recovery steam-once
~/.local/bin/nexusos-recovery desktop
~/.local/bin/nexusos-recovery export-diagnostics
```

`previous` launches a disposable copy, keeping the retained backup intact. Recovery
copies from current builds disable self-updating. `restore-previous` atomically restores
the retained image, preserves that backup and clears the candidate's health marker.
Restart NexusOS afterward. These commands preserve settings and authentication.
The downloaded standalone installer and bundled AppImage provide the same helper.

**Close NexusOS first** before using the following explicit recovery operations:

```sh
~/.local/bin/nexusos-recovery reset-settings
~/.local/bin/nexusos-recovery clean-staging
~/.local/bin/nexusos-recovery uninstall
```

Settings reset renames only `settings.json` to a dated local backup. It does not erase
Microsoft credentials, reporting credentials or saved observations. Staging cleanup
only removes recognised installer/update staging files, never current/previous images.
Ordinary uninstall preserves user data; purge remains a separate existing installer
operation. Recovery export contains status metadata only, **not raw logs**: the native
sanitizer may be unavailable when the application is broken. Use the working app's
Save logs for sanitised stream diagnostics when possible. No recovery data is uploaded.

## Update retention and health

AppImage updates retain `NexusOS.AppImage.previous` before replacing the current file.
Downloads are bounded to 256 MiB, verified against the selected release checksum and
checked for a Linux executable header. Free space, ordinary-file/staging checks,
create-new staging, file/directory synchronization and atomic rename protect replacement.
Current user-local update/recovery retention requires hard-link support on that filesystem;
unsupported operations fail while preserving the current image. External AppImages keep
backup/marker siblings next to that image; installed recovery commands address the
installed copy in the user's XDG data directory.

A `.pending` file contains the candidate SHA-256. Startup captures it before the
window opens; after at least 20 seconds and multiple native UI ticks, matching image
identity/content evidence can acknowledge it on a one-shot worker. This only verifies
basic UI startup, not Xbox sign-in, streaming or hardware health. An older still-running
process cannot acknowledge a newly installed candidate. Further updates are refused
until the candidate starts successfully or recovery is performed.

The installed launcher counts nonzero graphical exits while a valid pending marker
and executable previous copy exist. Two such failures within three minutes restore
the previous image and retry at most once. Diagnostic/help/installer exits do not count.
Exec-based updates keep one launcher supervisor so Gaming Mode does not prematurely
fall back to Steam. Failed old copies still return through the existing Steam fallback.

Builds before v0.4.0 cannot acknowledge this protocol: selecting a legacy build retains
the previous copy but does not impose pending health checks. Legacy installers may
restore their older launcher behaviour. Manual recovery remains available where its
helper is retained. Checksums from the same GitHub release detect corruption and do
not provide independently trusted cryptographic signing.

## First upgrade from an older updater

A pre-v0.4 in-app updater cannot retroactively preserve the AppImage it already
replaced. For first-upgrade retention, download the newer AppImage and run its
bundled `--install` before replacing the installed copy through that old updater.
If already upgraded, a previous copy may be unavailable; select a previous build
through Settings → Updates instead. Subsequent updates/installs through the v0.4+
installer/updater use the new retention and health protocol.

## Acceptance and limits

Isolated tests cover old-copy retention, malformed/stale health, symlink/staging guards,
startup failure counting, legacy builds, one-retry supervision, settings/auth preservation
and metadata privacy. Linux installer/session checks and package validation are required
before release. They do not prove original Ally cold boot, process focus or update health.

On the Ally: update in NexusOS Gaming Mode, let the new UI run at least 20 seconds,
confirm it remains NexusOS, then test normal streaming. Inspect recovery status and
previous-copy availability. Use an isolated test installation for deliberately failed
startup tests; do not corrupt your live AppImage. Confirm Steam/Desktop escape and
manual rollback before relying on the custom session. Existing hardware interfaces,
FUSE, permissions, disk failure and whole-system failures remain outside a guarantee.
