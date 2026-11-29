# Troubleshooting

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
