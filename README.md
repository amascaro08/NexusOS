<div align="center">

# NexusOS

**An Xbox-style, controller-first gaming shell for Linux handhelds.**
Xbox Cloud Gaming and Xbox Remote Play with a native streaming engine, built for the
ASUS ROG Ally on Bazzite.

</div>

> NexusOS is an independent open-source project. It is **not** affiliated with or endorsed
> by Microsoft, Xbox, ASUS, Valve or the Bazzite project. You need your own Microsoft
> account and, for Cloud Gaming, a subscription that includes it.

Stutter reporting is available as an opt-in enhancement: [setup, privacy and limits](docs/STUTTER_REPORTING.md).

v0.2.0 consolidates streaming diagnostics and optional tuning. See the
[Phase One inventory and limits](docs/PHASE_ONE_COMPLETION.md) and
[release test/rollback instructions](CHANGELOG.md). Hardware performance gains
remain to be measured on the original Ally; the stable native path stays available.

Optional [Nexus Intelligence advice](docs/NEXUS_INTELLIGENCE.md) helps review
supported tuning choices using local streaming observations. It never changes live
settings automatically. Accepted advice saves Previous setup for rollback after restart;
learned profiles and full calibration remain planned.

[Manual session profiles](docs/SESSION_PROFILES.md) save reviewed home/hotspot/cloud/
battery setups, with a persistent Previous setup for restoring stream/render requests.

Optional [source/power profile prompts](docs/PROFILE_MATCHING.md) offer remembered
setups before fresh connections, with explicit acceptance and a current-settings override.

[Local observation history](docs/OBSERVATION_HISTORY.md) lets you explicitly save
bounded telemetry summaries and setup requests after disconnecting, without uploads.
[Saved observation comparisons](docs/OBSERVATION_COMPARISONS.md) show guarded, read-only
differences between two records after you confirm matching test conditions.

v0.4 adds [streaming power modes](docs/POWER_MODES.md), optional
[installed Steam access and an offline dashboard](docs/STEAM_LIBRARY.md),
[Bluetooth management](docs/BLUETOOTH.md), [storage cleanup](docs/STORAGE_MANAGEMENT.md),
[system deployment status](docs/SYSTEM_UPDATES.md) and [independent recovery](docs/RECOVERY.md).
Adaptive power and local Steam focus are opt-in experiments. Hardware tests and rollback
instructions accompany each [release](CHANGELOG.md); battery improvements remain unmeasured.

## What it does

* **Console-style dashboard.** Home, Cloud Gaming, My Xbox, Library and Settings with large
  artwork tiles, dynamic backgrounds and full D-pad/stick navigation (LB/RB switch tabs,
  Y searches, X favourites).
* **Xbox Cloud Gaming.** Browse your real cloud catalogue (featured, categories, search,
  favourites, recently played) and stream directly — no browser, no web wrapper.
* **Xbox Remote Play.** See the consoles on your account with their power state, **wake and
  connect**, and stream your own Xbox.
* **Native streaming engine** (Rust): WebRTC (webrtc-rs), H.264 with **VA-API hardware
  decoding**, Opus audio, wgpu rendering with optional AMD FSR 1.0 upscaling, controller
  input and rumble, live diagnostics.
* **NexusOS guide** during play: return to game, go Home without ending the stream,
  volume, brightness, performance profile, diagnostics, disconnect.
* **Optional Smart Resume and accessibility.** Review a remembered connected session
  from Home; choose readable UI sizes, reduced motion and static backgrounds.
  [Resume](docs/SMART_RESUME.md) · [interface controls](docs/ACCESSIBILITY.md).
* **Captures and notifications.** Guide screenshots, a controller-friendly local gallery,
  reviewed deletion and session notification history with Do Not Disturb.
  [Scope and limits](docs/CAPTURES_AND_NOTIFICATIONS.md).
* **ROG Ally aware.** Works with the original Ally (no Xbox button): **Command Center**
  opens the guide, **Armoury Crate** opens quick settings, **M1/M2 paddles** are
  configurable. See [docs/ROG_ALLY_CONTROLS.md](docs/ROG_ALLY_CONTROLS.md).
* **Ambient RGB.** The Ally's joystick lights can follow the selected game's artwork or
  the colours on screen.
* **Bazzite integration.** Desktop Mode, Steam Gaming Mode, and an optional, reversible
  NexusOS Gaming Mode session — all installed per user, nothing in `/usr`.

## Install on a ROG Ally (Bazzite)

1. Download `NexusOS-vX.Y.Z-linux-x86_64.AppImage` from
   [Releases](https://github.com/amascaro08/NexusOS/releases).
2. In Desktop Mode, open a terminal in the download folder:

   ```sh
   chmod +x NexusOS-v*-linux-x86_64.AppImage
   ./NexusOS-v*-linux-x86_64.AppImage --install --steam
   ```

   This installs NexusOS for your user, adds it to the app menu and (with Steam closed)
   to Steam as a non-Steam game.
3. Launch **NexusOS**, choose *Sign in*, and complete Microsoft sign-in on your phone or
   in the browser with the code shown.

Details, the Flatpak, updating, uninstalling and the optional Gaming Mode session:
[docs/INSTALLATION.md](docs/INSTALLATION.md).

## Status

NexusOS is evolving from its working v0.1.24 baseline. The project owner reports
successful Xbox Remote Play on a physical original ROG Ally, with occasional video
stutters remaining. This does not validate every feature or experimental decoding path.
Save logs from Settings › About & diagnostics when reporting problems. Current state:
[docs/STATUS.md](docs/STATUS.md) · plan: [docs/ROADMAP.md](docs/ROADMAP.md).

## Documentation

| | |
| --- | --- |
| [Installation](docs/INSTALLATION.md) | AppImage, Flatpak, Steam, updates, removal |
| [Bazzite integration](docs/BAZZITE_INTEGRATION.md) | Desktop/Gaming Mode, NexusOS session, recovery |
| [ROG Ally controls](docs/ROG_ALLY_CONTROLS.md) | Command Center, Armoury Crate, paddles, RGB |
| [Architecture](docs/ARCHITECTURE.md) | Crates, threads, data flow, decisions |
| [Streaming protocols](docs/STREAMING_PROTOCOLS.md) | Microsoft/Xbox endpoints used (unofficial) |
| [Development](docs/DEVELOPMENT.md) | Building, running, releasing |
| [Testing](docs/TESTING.md) | Automated tests and the hardware checklist |
| [Troubleshooting](docs/TROUBLESHOOTING.md) | Common problems |
| [Status](docs/STATUS.md) · [Roadmap](docs/ROADMAP.md) · [Changelog](CHANGELOG.md) | |
| [Third-party notices](THIRD_PARTY_NOTICES.md) | Licences and attributions |

## Licence

GPL-3.0-only. NexusOS builds on the native xCloud engine of
[OpenXCloud](https://github.com/shyim/openxcloud) (GPL-3.0-only); see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Passive [battery measurements](docs/BATTERY_MEASUREMENTS.md) in Settings → System show
recent discharge and conditional remaining-use estimates. Hardware accuracy and battery
savings remain to be measured. The meter itself does not change power; Adaptive is a
separate, opt-in mode.

Native PC streaming is an opt-in v0.5 feature: [setup and limits](docs/PC_STREAMING.md). [Local image presets and interpolation research](docs/IMAGE_ENHANCEMENT.md) keep manual image processing distinct from stream quality.
