<div align="center">

# NexusOS

**An Xbox-style, controller-first gaming shell for Linux handhelds.**

Play Xbox Cloud Gaming and stream your own Xbox with Remote Play, from a console-like
dashboard built for the ROG Ally on Bazzite. Native app, no browser.

<img src="docs/images/home.png" alt="NexusOS Home with Jump back in and Play on Living Room" width="720">

</div>

> NexusOS is an independent open-source project. It is **not** affiliated with or endorsed
> by Microsoft, Xbox, ASUS, Valve or the Bazzite project. You need your own Microsoft
> account and, for Cloud Gaming, a subscription that includes it.

## What you get

* **A console-style dashboard.** Home, Cloud Gaming, My Xbox, Social, Library and Settings,
  all driven with the D-pad and sticks. LB/RB switch tabs, Y searches, X favourites.
* **Xbox Cloud Gaming** from your real catalogue, streamed natively with hardware decoding.
* **Xbox Remote Play.** Wake your console and play it from anywhere in the house.
* **A guide you can open mid-game**: volume, brightness, performance profile, friends,
  screenshots and diagnostics, without ending the stream.
* **Handheld extras**: ROG Ally Command Center and Armoury Crate buttons, M1/M2 back
  buttons you can remap, joystick lighting that follows the game, battery estimates.
* **Mouse and keyboard play**, a startup chime, menu rumble and a living Home background
  you can turn off.

<p align="center">
  <img src="docs/images/signin.png" alt="Sign-in screen" width="360">
  <img src="docs/images/settings.png" alt="Streaming settings" width="360">
</p>

## Devices

| Device | Status |
| --- | --- |
| ROG Ally (original) on Bazzite | Main device. Tested by the maintainer in Game Mode and Desktop Mode. |
| ROG Ally X | Recognised. Not tested by the maintainer yet. |
| Steam Deck, Legion Go and other handhelds on Bazzite or SteamOS | Should work; community-tested. Reports welcome. |
| Desktop Linux (x86_64) | Works with a controller, or a mouse and keyboard. |

Tried it on something else? [Tell us how it went](https://github.com/amascaro08/NexusOS/issues/new/choose).

## Install

1. Download `NexusOS-vX.Y.Z-linux-x86_64.AppImage` from
   [Releases](https://github.com/amascaro08/NexusOS/releases).
2. In Desktop Mode, open a terminal in the download folder and run:

   ```sh
   chmod +x NexusOS-v*-linux-x86_64.AppImage
   ./NexusOS-v*-linux-x86_64.AppImage --install --steam
   ```

   This installs NexusOS for your user, adds it to the app menu and, with Steam closed,
   adds it to Steam so it shows up in Game Mode. Nothing goes into `/usr`.
3. Open **NexusOS**, choose **Sign in with Microsoft**, and enter the code it shows at
   microsoft.com/link on your phone.

NexusOS updates itself from **Settings › Updates**, and can roll back to an earlier build
there too. The Flatpak, uninstalling and the optional NexusOS Game Mode session are in
[docs/INSTALLATION.md](docs/INSTALLATION.md).

## Something not working?

1. Right after it happens, open **Settings › About & diagnostics › Save logs**. One file
   goes to your Downloads folder, with sign-in details and network names removed.
2. [Open a problem report](https://github.com/amascaro08/NexusOS/issues/new?template=bug_report.yml)
   and attach the file. Say what you were doing and what you expected.

Common fixes are in [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md). Security problems:
see [docs/SECURITY.md](docs/SECURITY.md) instead of opening a public issue.

## Status

NexusOS is a working personal project shared as-is. Xbox Remote Play and Cloud Gaming
run on the maintainer's ROG Ally; some streams still show occasional stutter, and the
fix is in progress. Current state: [docs/STATUS.md](docs/STATUS.md) · plan:
[docs/ROADMAP.md](docs/ROADMAP.md) · what changed: [CHANGELOG.md](CHANGELOG.md).

## Contributing

Bug reports, device reports and pull requests are welcome. Start with
[CONTRIBUTING.md](CONTRIBUTING.md).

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
| [Power modes](docs/POWER_MODES.md) · [PC streaming](docs/PC_STREAMING.md) · [Social](docs/SOCIAL.md) | More features in detail |

## Licence

GPL-3.0-only. NexusOS builds on the native xCloud engine of
[OpenXCloud](https://github.com/shyim/openxcloud) (GPL-3.0-only); see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
