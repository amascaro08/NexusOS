# Bazzite integration

## v0.2.0 display capability boundary

Settings → Display detects advertised KScreen modes only in supported KDE Desktop
sessions with one active output. It preserves resolution and uses a 15-second
confirmation preview plus a separate rollback guardian. Stream end, app exit or
parent failure closes the guardian channel and restores the previous known mode,
provided the user/display service has not changed it externally. Whole-OS/display
service failure remains outside this guarantee. Detection/change operations run on
the platform worker. No root helper or custom modeline is introduced.

Gamescope's private global refresh override has no verified query/restoration
contract for the previous override. NexusOS therefore does not expose automatic
refresh switching there; use supported Bazzite controls. VRR capability reporting
is not a VRR toggle. Review PHASE_ONE_COMPLETION.md for hardware acceptance.

NexusOS integrates in three stages. Stages A and B are ordinary application installs;
Stage C is optional and explicitly opt-in. The core session/application install is **user-local**. Optional explicitly enabled
Wi-Fi and controller helpers can install narrow system helpers/rules; these are
separate from ordinary installation and updates. See the installer enable/disable
commands before enabling them.

Research basis: ublue-os/bazzite `b42cdec6`, ChimeraOS/gamescope-session `73d2da84`,
InputPlumber `0f4b1995`, Handheld Daemon `144dd638`.

## How Bazzite's Gaming Mode works (handheld/deck images)

* SDDM auto-logs into `gamescope-session-ogui-steam.desktop` (`/usr/lib/sddm/sddm.conf.d/holo.conf`,
  `/usr/libexec/bazzite-autologin`). Older releases used the `steam` client.
* That runs `gamescope-session-plus ogui-steam` → the user unit
  `gamescope-session-plus@ogui-steam.service`, which starts gamescope and then `$CLIENTCMD`.
* `$CLIENTCMD` comes from session files sourced in order:
  `/usr/share/gamescope-session-plus/sessions.d/<client>`,
  `/etc/gamescope-session-plus/sessions.d/<client>`,
  **`~/.config/gamescope-session-plus/sessions.d/<client>`** (user override — Bazzite's own
  `ujust configure-opengamepadui` and `_toggle-steamdeck-alias` use it).
* Desktop ⇄ Gaming Mode switching is done by steamos-manager (`steamosctl
  switch-to-desktop-mode` / `switch-to-game-mode`; `return-to-gamemode` on the desktop).

## Stage A — standalone application (Desktop Mode)

Install the AppImage ([INSTALLATION.md](INSTALLATION.md)) and launch *NexusOS* from the app
menu. It opens fullscreen (Settings › System › *Start in fullscreen*; `--windowed` to override)
and works without Steam.

## Stage B — Steam Gaming Mode

```sh
nexusos --steam-shortcut add     # with Steam closed; writes a backup of shortcuts.vdf first
```

Return to Gaming Mode and start NexusOS from the library. NexusOS runs inside Steam's
gamescope session; quitting it (guide › *Exit NexusOS*) returns to Steam. Keep Steam Input
enabled for NexusOS (see ROG_ALLY_CONTROLS.md).

## Stage C — NexusOS Gaming Session

Opt-in. Gaming Mode then starts NexusOS instead of Steam, with Steam one action away.

```sh
nexusos --enable-session      # takes effect the next time Gaming Mode starts
nexusos --session-status
nexusos --disable-session     # back to Steam
nexusos --steam-once          # next Gaming Mode start uses Steam once
```

What `--enable-session` does:

1. Detects the Gaming Mode client (`ogui-steam`, or `steam` on older images) from SDDM's
   configuration.
2. Backs up any existing user override for that client to `~/.config/nexusos/session-backup/`.
3. Writes `~/.config/gamescope-session-plus/sessions.d/<client>` that keeps Bazzite's Steam
   command as `NEXUSOS_FALLBACK_CMD` and sets `CLIENTCMD` to `~/.local/bin/nexusos-session`.

[`nexusos-session`](../packaging/linux/nexusos-session) then runs NexusOS inside gamescope and:

| Event | Result |
| --- | --- |
| Guide › **Switch to Steam** | Steam starts in the same gamescope session |
| Guide › **Switch to Desktop** | `steamosctl switch-to-desktop-mode` (fallback: `steamos-session-select plasma`) |
| NexusOS exits normally | Steam starts |
| NexusOS crashes | Steam starts; after **3 failures within 3 minutes** NexusOS enters *safe mode* and Gaming Mode uses Steam until `--enable-session` is run again |
| `~/.config/nexusos/boot-steam-once` exists | Steam starts once |
| NexusOS launcher missing (uninstalled) | Steam starts |

There is therefore always a path back to Steam and Desktop Mode without a terminal.

### Recovery

* From NexusOS: guide › *Switch to Steam* / *Switch to Desktop*.
* From Steam (after a fallback): *Power › Switch to Desktop*, then `nexusos --disable-session`.
* From a TTY (Ctrl+Alt+F3 on a keyboard, or SSH):
  `rm ~/.config/gamescope-session-plus/sessions.d/ogui-steam` (restore
  `~/.config/nexusos/session-backup/ogui-steam` if you had your own override), then reboot.
* Booting a previous Bazzite deployment does not undo this (it lives in your home
  directory); use one of the above.

### What is not done

* The core session install never edits SDDM configuration or the OS image, and never removes
  Steam, gamescope, InputPlumber/hhd or the desktop, and never changes the default login
  session. A separate "NexusOS" entry in the SDDM session list would require writing to
  `/usr/local/share/wayland-sessions` as root; it is not needed and not offered.

Optional Wi-Fi tuning uses a fixed helper and a narrow polkit rule installed only
through the explicit enable command. Automatic runtime tuning first checks existing
authorization without interaction and skips unavailable grants; app updates do not
automatically install this rule. Optional controller mappings are also separate.

## Hardware services used

| Feature | Interface | Notes |
| --- | --- | --- |
| Battery, charging | `/sys/class/power_supply` | read only |
| Wi-Fi | `/sys/class/net`, `/proc/net/wireless` | read only |
| Brightness | logind `Session.SetBrightness` | no root; restored values are the user's own |
| Volume | `wpctl` (PipeWire) | `pactl` fallback |
| Performance | power-profiles-daemon D-Bus (Bazzite: tuned-ppd), else steamos-manager `PerformanceProfile1` | optional "while streaming" profile, restored after the stream and on exit |
| Power limit (TDP) | steamos-manager `TdpLimit1` (session bus; what Steam's Quick Access menu uses) | optional "while streaming" watts, restored after the stream and on exit |
| Sleep | logind `PrepareForSleep` + a short delay inhibitor | optional: end the stream before sleep, reconnect after wake |
| Controller | evdev via gilrs; InputPlumber/hhd detected, never reconfigured | |
| RGB | kernel LED class or hhd settings API | off by default; original lighting restored |

NexusOS installs no daemons and does not take exclusive control of any device.

## v0.4 system integration boundaries

The native Bluetooth panel uses installed BlueZ without replacing the default agent
or installing daemons. Discovery is short and explicit; no-PIN pairing is supported,
while PIN/adapter power controls remain in Desktop Mode. See BLUETOOTH.md.
System deployment inspection is read-only rpm-ostree status on a detected atomic
Bazzite host. Native OS update progress/cancellation is not included: continue using
Bazzite's supported updater and boot recovery. See SYSTEM_UPDATES.md.

Experimental local Steam focus supports the AppImage in NexusOS's own X11 session,
with Steam installed, not a shortcut running inside Steam Gaming Mode. Keep View +
Menu escape available and validate the launch/return path before relying on it.
See STEAM_LIBRARY.md. The independent installed recovery helper and supervised
exec-based restart are documented in RECOVERY.md. These integrations retain the
existing OS/session infrastructure; physical cold-boot acceptance is still required.
