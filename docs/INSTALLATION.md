# Installation

NexusOS is a normal user application. Installing it needs **no root**, does not touch
`/usr` or `/etc`, and does not change Bazzite's image.

## AppImage (recommended)

1. Download `NexusOS-vX.Y.Z-linux-x86_64.AppImage` (and `SHA256SUMS`) from
   [Releases](https://github.com/amascaro08/NexusOS/releases). Optional check:
   `sha256sum -c SHA256SUMS --ignore-missing`.
2. In Desktop Mode:

   ```sh
   chmod +x NexusOS-v*-linux-x86_64.AppImage
   ./NexusOS-v*-linux-x86_64.AppImage --install           # app menu entry + launcher
   ./NexusOS-v*-linux-x86_64.AppImage --install --steam   # …and a Steam shortcut (close Steam first)
   ```

   Or run the AppImage directly without installing: double-click it, or
   `./NexusOS-v*.AppImage`.

What `--install` creates:

| Path | Purpose |
| --- | --- |
| `~/.local/share/nexusos/app/NexusOS.AppImage` | the application |
| `~/.local/bin/nexusos` | launcher (falls back to `--appimage-extract-and-run` without FUSE) |
| `~/.local/share/applications/io.github.amascaro08.NexusOS.desktop` | menu entry |
| `~/.local/share/icons/hicolor/*/apps/io.github.amascaro08.NexusOS.png` | icons |
| `~/.local/share/nexusos/support/` | installer, session wrapper, Steam helper |

Runtime data: settings `~/.config/nexusos/settings.json`, favourites/history
`~/.local/share/nexusos/user_data.json`, logs `~/.local/share/nexusos/nexusos.log*`,
artwork cache `~/.cache/nexusos/`. Sign-in tokens are stored in the desktop keyring
(Secret Service, KWallet on Bazzite KDE). If the keyring does not answer within a few
seconds at start-up (e.g. a locked wallet whose prompt cannot be shown in Gaming Mode),
NexusOS stores them in `~/.local/share/nexusos/credentials.json`, readable only by your user
(mode 0600). Delete that file to sign out and go back to the keyring.

**FUSE.** Bazzite ships FUSE 3, which the AppImage runtime uses. If an AppImage refuses to
start, run it with `--appimage-extract-and-run` (the installed launcher does this
automatically when FUSE is missing).

### Updating

From v0.1.6: **Settings › Updates › Check for updates**, then *Download and install* and
*Restart NexusOS now*. NexusOS checks GitHub at start-up (turn that off in the same place),
never installs without asking, and refuses a download whose SHA-256 doesn't match the
release's `SHA256SUMS`. From a terminal:

```sh
nexusos --update      # downloads the latest release, verifies SHA256SUMS, replaces the AppImage
```

or install a newer AppImage with `./NexusOS-vNEW.AppImage --install`. Settings, sign-in and
favourites are kept.

### Choose a previous build (from v0.1.40)

Open **Settings › Updates › Choose another build / roll back**, choose a version to
review, then **Download and install** and **Restart NexusOS now**. Selection alone does
not install anything. The latest 30 GitHub releases are filtered to published stable
builds with matching Linux x86_64 AppImage and SHA256SUMS assets. Older versions may be
absent if no compatible package remains available. Installation is pinned to the reviewed
tag and refuses a different response/version or missing/mismatched checksum.

Settings and sign-in are kept. Startup update checks only notify; they do not undo a
rollback automatically. Use the old build's update check to return to the latest release.
This requires internet access and a working NexusOS app. If the app cannot start, download
a previous AppImage from GitHub and use its normal installer/manual recovery instructions.
Flatpak/development builds retain their existing update methods. Same-release SHA-256
checks do not replace independently trusted signature verification.

### Uninstalling

```sh
nexusos --uninstall            # removes the app, menu entry, Steam shortcut, session override
nexusos --uninstall --purge    # …and settings, logs, caches and the stored sign-in
```

(Standalone: `bash nexusos-install.sh uninstall`.) Uninstalling never touches Bazzite itself.

## Steam Gaming Mode

`nexusos --steam-shortcut add` (with Steam closed) adds NexusOS as a non-Steam game; then
return to Gaming Mode and launch it from your library. Keep Steam Input enabled for it (the default), see
[ROG_ALLY_CONTROLS.md](ROG_ALLY_CONTROLS.md#steam-gaming-mode).
You can also add it manually in Desktop Mode: Steam › *Add a Non-Steam Game* ›
`~/.local/bin/nexusos`.

## Optional: start NexusOS instead of Steam in Gaming Mode

See [BAZZITE_INTEGRATION.md](BAZZITE_INTEGRATION.md#stage-c--nexusos-gaming-session). It is
off by default. From v0.1.6 turn it on or off in **Settings › Gaming Mode**, or with
`nexusos --enable-session` / `nexusos --disable-session`.

## Flatpak (secondary)

```sh
flatpak install --user ./NexusOS-vX.Y.Z-linux-x86_64.flatpak
flatpak run io.github.amascaro08.NexusOS
```

The Flatpak needs the Flathub `org.freedesktop.Platform//25.08` runtime (Bazzite has Flathub
configured).

### Flatpak permissions

| Permission | Why |
| --- | --- |
| `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc` | display |
| `--device=dri` | GPU rendering, VA-API decoding |
| `--device=input` | controllers (evdev) |
| `--share=network` | Xbox services and streaming |
| `--socket=pulseaudio` | audio |
| `--talk-name=org.freedesktop.secrets` | store sign-in tokens in the keyring |
| `--system-talk-name=org.freedesktop.login1` | screen brightness (logind) |
| `--system-talk-name=…PowerProfiles` | performance profiles |
| `--filesystem=/tmp/hhd:ro` | Handheld Daemon API token (RGB on hhd systems) |
| `--filesystem=/sys/class/power_supply:ro`, `/sys/class/backlight:ro` | battery and brightness level |

Limitations inside the sandbox (use the AppImage if you need them): system **volume** control
(`wpctl` is not in the sandbox; the guide hides the slider), the RGB kernel LED node (read-only
in the sandbox; hhd-based RGB works), the Steam shortcut and the NexusOS session installers.
NexusOS deliberately does not request `--talk-name=org.freedesktop.Flatpak` (host command
execution) to work around these.

## Mac (Apple silicon)

`NexusOS-vX.Y.Z-macos-arm64.dmg` from the `macos-vX.Y.Z` release runs on M1 and newer Macs
with macOS 13 or later. Open the DMG and drag NexusOS to Applications.

The app is ad-hoc signed, not signed with an Apple Developer ID or notarised. The first time
you open it, macOS says it can't check it: click Done, open System Settings > Privacy &
Security, click Open Anyway next to the NexusOS line and confirm. Sign-in tokens go in the
login Keychain, which may ask once to allow NexusOS.

Video is decoded by VideoToolbox (no FFmpeg) and MetalFX upscaling is available. The Mac app
doesn't update itself: download the newer DMG and drag it over the old copy. Handheld and
Bazzite features (Ally battery and fan, power modes, Gaming Mode session, Steam shortcut)
don't apply on a Mac. The DMG is built by `.github/workflows/macos.yml`
(`packaging/macos/build-dmg.sh`).

## Building from source

See [DEVELOPMENT.md](DEVELOPMENT.md).

### Gaming Mode update restart

From v0.1.27 onward, Restart after an in-app update closes the old window, restores
input/power state, shuts down the runtime, then replaces the process supervised by
the NexusOS Gaming Mode wrapper. The wrapper keeps waiting for NexusOS instead of
starting Steam while the replacement is opening. Ordinary Exit, Switch to Steam
and genuine startup failure retain the existing fallback behaviour.

An update started by an older running version still uses that version's restart
code; installing v0.1.27 may therefore need one final manual reopen. Subsequent
updates initiated from v0.1.27 use the corrected path. The process handoff has a
subprocess regression test; the complete AppImage/gamescope transition still needs
validation on the Ally.

## Independent recovery (v0.4+)

User-local AppImage installations include `~/.local/bin/nexusos-recovery`, independent
of the native UI. Updates retain the previous image and require candidate-specific
startup health before another install. Leave a new UI open at least twenty seconds.
Use `nexusos-recovery status`, `previous` or `restore-previous` if startup fails;
[recovery instructions](RECOVERY.md) explain failure counting, legacy versions,
filesystem hard-link requirements and settings/auth preservation. Close NexusOS before
reset/cleanup/uninstall operations. Flatpak remains managed by Flatpak rather than
AppImage self-update/recovery.

### Capture folder permission (v0.6)

Flatpak grants read/write/create access only to `xdg-pictures/NexusOS`, using the
supported [filesystem permission syntax](https://docs.flatpak.org/en/latest/sandbox-permissions-reference.html).
Screenshots are stored in its private `Screenshots` subfolder; the rest of Pictures
and home are not granted. AppImage uses the same XDG Pictures location. Existing
unsafe/shared capture-folder permissions produce a local error, not automatic
permission changes. See [capture limits](CAPTURES_AND_NOTIFICATIONS.md).
