# Troubleshooting

## v0.2.0 reporting and display checks

For a reporting 401, use the explicit GitHub sign-in test in Diagnostics. Replace
expired/rejected credentials in the local reporting setup, then retry after the
shown cooldown. The local secure-storage check is distinct from GitHub accepting
the credential. Never send the token in a screenshot, issue or diagnostic export.
The sign-in test creates no issue; actual report submission remains opt-in and
is deferred during gameplay. Preview/export remains available after a failed upload.

Refresh controls require detected advertised modes in supported KDE Desktop with
one active output. Unconfirmed changes revert after 15 seconds. If the display
service itself fails, recover using the OS display tools; the guardian cannot repair
an unavailable compositor. Automatic switching is unavailable in Gamescope, where
Bazzite's supported controls should be used. See INSTALLATION.md for application
rollback if the new build cannot launch.

## Remote Play works downstairs but fails upstairs on mesh Wi-Fi

Internet access does not prove the Ally can reach the Xbox across mesh nodes. First
identify the actual association; a network name or a strong visible signal alone
does not identify which access point is carrying traffic.

1. In the ASUS Router app's AiMesh client list, check the node used by the Ally and
   Xbox while downstairs, then upstairs. The portable Ally should normally be free
   to roam. A stationary Xbox can remain bound to the downstairs node if its signal
   is good; that binding alone does not establish the cause of a cross-node failure.
2. Keep both devices on the same trusted main network. Check the relevant network/
   bands for **Set AP Isolated** and guest/SDN intranet restrictions. ASUS documents
   that these settings can prevent wireless devices from communicating even when
   internet access works. Record current settings before changing anything.
3. In NexusOS, open Settings › Network › Wi-Fi and select the connected network.
   Compare **Access point**, actual signal/band, **Local IPv4** and **Gateway** on
   each floor. The access-point identifier is a radio BSSID, which may differ from a
   mesh node's displayed chassis MAC. The connected row now uses the actual active
   AP; earlier versions could incorrectly show a stronger sibling's signal/band.
4. A **saved BSSID lock** warning refers to the Ally's NetworkManager profile, not
   an ASUS router-side binding. Review that profile in Desktop Mode if unintended;
   NexusOS does not silently remove restrictions. Router-side bindings must be
   checked in the ASUS app separately.
5. For a controlled comparison, stop gameplay and use **Reconnect Wi-Fi** upstairs.
   It briefly interrupts networking and reactivates the saved connection using the
   strongest visible AP known to NetworkManager, subject to saved settings and
   driver/router policy. It does not promise the nearest node or force roaming.
6. Try Remote Play and save logs after one successful downstairs attempt and one
   failed upstairs attempt. Reports include identifier-free association/address-change
   history sampled at most once per five seconds. Brief roams can be missed. History
   is evidence to correlate with connection stages, not automatic proof of causation.

An unchanged BSSID upstairs can indicate that roaming has not occurred; a changed
IPv4 subnet/gateway suggests a network-boundary change that needs investigation.
If the Ally is on the upstairs node, addresses remain on the intended LAN and
NexusOS still cannot form an ICE path, investigate local client isolation, node
backhaul/forwarding and the Xbox's connectivity. Do not assume packet loss is the
cause or change STUN, address-family defaults, port forwarding or router security
settings indiscriminately. No Ethernet connection is required for these checks.

Sources checked 2026-11-30:
[ASUS node binding](https://www.asus.com/us/support/faq/1046957/),
[ASUS AP isolation](https://www.asus.com/us/support/faq/1044821/),
[ASUS guest intranet access](https://www.asus.com/support/faq/1009857/),
[NetworkManager BSSID locking](https://networkmanager.dev/docs/api/latest/settings-802-11-wireless.html).

Start with **Settings › About & diagnostics › Export diagnostic report** (or
`nexusos --diagnose` in a terminal). Reports are sanitised: no tokens, account ids, console
ids, e-mail or IP addresses. Logs: `~/.local/share/nexusos/nexusos.log` (+ `.1`–`.3`).

## Installation

* **AppImage does nothing / FUSE error** — run `./NexusOS….AppImage --appimage-extract-and-run`.
  The installed `nexusos` launcher does this automatically when FUSE is missing.
* **`nexusos: command not found`** — `~/.local/bin` is not on `PATH`; use the app menu entry or
  `~/.local/bin/nexusos`.
* **Steam shortcut not added** — Steam must be closed (it rewrites `shortcuts.vdf` on exit).
  Quit Steam in Desktop Mode, then `nexusos --steam-shortcut add`.

* **Doesn't start from Steam Gaming Mode** — fixed in v0.1.3. If it still fails, send
  `~/.local/state/nexusos/launch.log` (records each launch's environment and exit status).

## Sign-in

* **Stuck on the spinning "Starting" screen (v0.1.0)** — fixed in v0.1.1: KWallet was
  waiting on a hidden unlock prompt. Update to v0.1.1 or newer. Quit a stuck instance with
  Alt+F4 (keyboard) or, in Gaming Mode, the Steam button › Exit game.

* **Code expired** — choose Sign in again; codes last ~15 minutes.
* **Signed out after every restart** — the keyring is locked or unavailable. On Bazzite KDE,
  make sure KWallet (Secret Service) is enabled. As a test, `NEXUSOS_MEMORY_TOKENS=1` keeps
  tokens in memory only.
* **"Remote Play is not available for this account"** — the xHome login failed; sign out and
  in again. Check that the account owns the console.

## Remote Play

* **No consoles listed** — on the Xbox: *Settings › Devices & connections › Remote features ›
  Enable remote features*, and sign in with the same account. Press Refresh.
* **Wake doesn't work** — the console must use the *Sleep* power mode (not *Shutdown (energy
  saving)*) and have remote features on.
* **Out-of-home connection fails** — both networks must allow UDP. NexusOS connects
  directly (no relay server), so it needs at least one side reachable: turn on **UPnP** on the
  home router (or forward UDP 3074 to the Xbox), check the Xbox's *Settings › Network › Test
  NAT type* says **Open**, and prefer a network with IPv6 (many phone hotspots have it).
  Strict NAT on both ends (CGNAT at home *and* away) cannot connect without a relay.

## Cloud Gaming

* **Catalogue empty** — Cloud Gaming must be available in your region and included in your
  subscription. *Licensed only* (advanced settings) hides titles you can't play.
* **Stuck in queue** — server capacity; the estimated wait comes from Microsoft.

## Video and audio

* **Black video or corruption** — try Settings › Streaming › turn off *Hardware video
  decoding*, or `NEXUSOS_SOFTWARE_VIDEO=1`. Report the log; NexusOS also falls back to software
  automatically after repeated VA-API failures.
* **Stutter** — prefer 5/6 GHz Wi-Fi close to the router; the *Battery saver* profile lowers
  the requested resolution; check RTT/jitter/loss in the diagnostics overlay.
* **Judder although the frame rate is fine** — try Settings › Streaming › *Smooth
  playback* (v0.1.21+): one frame of extra delay for evenly spaced frames.
* **Sending a report** — Settings › About & diagnostics › *Save logs* writes one sanitised file to
  your Downloads folder (v0.1.21+).
* **Stalls of a few seconds on Wi-Fi** — run `nexusos --enable-wifi-tuning` once (v0.1.20+):
  NexusOS then switches Wi-Fi power saving off while streaming and back on afterwards.
  `nexusos --diagnose` shows "Wi-Fi tuning: … power save: off" during a stream.
* **Zero-copy video shows nothing or garbage** — turn off Settings › Streaming ›
  *Zero-copy video (experimental)* and restart NexusOS; please send the log (it names the
  DMA-BUF import error).
* **Stream didn't come back after sleep** — it waits up to 60 s for the network; start the
  game again if Wi-Fi took longer. Turn off *End the stream on sleep, reconnect on wake* to
  get the previous behaviour.
* **No sound** — check the system output device; NexusOS uses the default PipeWire sink.

## Controller

* **Guide doesn't open in Steam Gaming Mode** — Steam keeps Command Center/Armoury Crate; use
  **View + Menu**; keep Steam Input enabled for NexusOS.
* **Wrong buttons in Desktop Mode, fine in Gaming Mode** — Steam's Desktop Layout is
  remapping the controller. From v0.1.7 NexusOS asks Steam to start it when Steam is
  running; this needs the Steam shortcut (`nexusos --steam-shortcut add` with Steam
  closed). Or start NexusOS from your Steam library in Desktop Mode.
* **"No controller detected"** — update to v0.1.2 or newer (NexusOS then asks InputPlumber to
  present an Xbox controller while it runs) and send `nexusos --diagnose` if it persists.
* **Paddles do nothing** — they need InputPlumber, or Handheld Daemon in *Xbox Elite*
  emulation (DualSense emulation hides them).
* **Buttons reach the game while the guide is open** — this must not happen; please report
  with the diagnostic report.

## Updates

* **"Only the AppImage can update itself"** — Flatpak builds update through Discover or
  `flatpak update`; source builds through git.
* **Update failed** — the message says why (no network, GitHub unreachable, checksum
  mismatch). Nothing is changed on failure; `nexusos --update` in a terminal does the same.

## NexusOS session

* **Power / volume buttons do nothing** — run `nexusos --enable-buttons` once in Desktop
  Mode (v0.1.17+). Steam handles them in normal Gaming Mode; in the NexusOS session
  NexusOS does, and needs read access to those buttons.
* **Black screen / stuck** — hold **View + Menu for 5 seconds**: NexusOS exits and Gaming
  Mode starts Steam (v0.1.9+). Without that: Ctrl+Alt+F3 on a keyboard, log in, run
  `nexusos --disable-session` and reboot.

* **Gaming Mode boots Steam instead of NexusOS** — NexusOS may be in safe mode after repeated
  failures: `nexusos --session-status`, then `nexusos --enable-session` to retry.
* **Get back to normal** — guide › Switch to Steam/Desktop, or `nexusos --disable-session`.
  From a TTY: `rm ~/.config/gamescope-session-plus/sessions.d/ogui-steam`. See
  [BAZZITE_INTEGRATION.md](BAZZITE_INTEGRATION.md#recovery).

## RGB

* **Lights don't change** — pick a mode in Settings › Lighting (default Off), then run
  `nexusos --test-rgb` in Desktop Mode and send its output.

* **"Controller RGB: Unavailable"** — on InputPlumber-only systems the LED sysfs node is
  root-only; install the optional udev rule in `integrations/rog-ally/`, or use hhd.

## A works in NexusOS or Cloud Gaming but fails in Remote Play

On December 2 the owner resolved a later all-input failure by turning off the physical
controller connected directly to the Xbox, which was also being used on the TV during
testing. Remote Play input then worked again. Try that comparison first when the console
controller is on; this is an observed resolution in that test, not a rule that every
physical/remote controller combination conflicts. NexusOS does not change console
controller assignments or turn off other controllers automatically.

First distinguish a single game from the Xbox dashboard, and a single button from all
controls. In the December 1 owner report, GTA VI input failed, while Xbox dashboard
sticks/B worked but A did not. A worked in NexusOS and Cloud Gaming. Reconnecting and
tapping the picture did not help. No incident export has yet established a root cause.

Version 0.1.40 fixes one separately reproduced defect: a Guide+A suppression latch could
survive a change in guide-button policy. Applying identical settings keeps suppression
until release, so held shortcut buttons do not leak. This does not prove the owner's
incident has that cause. Test A with the guide closed, inspect the aggregate physical,
filtered and queued A counts in Detailed stats, and Save logs while failure is active.
Counts are local observations, not Xbox receipt. Record the game and whether the Xbox
dashboard and Cloud Gaming respond. Use Settings → Updates → Choose another build /
roll back for a controlled comparison; install an older AppImage manually if NexusOS
cannot start. Keep the same settings and save progress before restarting a game.

## v0.4 power, devices and local games

If Adaptive does not lower the APU limit, read its explanation: fresh discharge,
load/thermal sensors, valid service limits and sustained healthy media are required.
Use Manual to compare baseline behaviour. APU watts and battery watts differ; no
estimate or automated test proves longer runtime. See POWER_MODES.md.

For Steam, explicitly enable and refresh Library, set Steam up once, and use a
supported Desktop or own-X11-session AppImage launch. Native Wayland game-window
tracking and nested Steam Gaming Mode launch are not claimed. A manifest reports
installation, not verified files/ownership. Hold View + Menu two seconds then release
to return; five seconds switches to Steam. See STEAM_LIBRARY.md.

Bluetooth failure can mean an off/blocked radio, missing BlueZ, sandbox/permissions,
or unsupported PIN/confirmation pairing. Pair those devices in Desktop Mode once,
then use native reconnect here. Refresh after changes; actual sound still depends on
PipeWire routing. See BLUETOOTH.md. B cancels Forget without removing a device.

System deployment inspection does not check internet availability or install updates.
An absent cached version is unknown, never proof the host is current. Use Bazzite's
updater for system changes. If the main application fails, use the independent
`nexusos-recovery` command: RECOVERY.md lists rollback and safe session escape.
