# NexusOS for iPhone and iPad

A native SwiftUI app that plays your Xbox over Remote Play. It runs on the same Rust
engine as the Linux shell (sign-in, console list, session setup, WebRTC, audio).
Only the front end is iOS-specific.

This folder stands on its own. The Linux workspace excludes `ios/`, so Linux builds,
CI and releases are unchanged. The iOS app is built by its own workflow,
`.github/workflows/ios.yml`.

> Status: early. It compiles in CI, but nobody has tested it on a real iPhone or iPad yet.

## How it fits together

```
SwiftUI views ── AppModel ── NexusEngine.swift ──C ABI (JSON)── nexus-ios (Rust)
                    │                                              │
          H264Renderer (AVSampleBufferDisplayLayer)  ◀── H.264 ──  nexus-stream / nexus-webrtc
          ControllerInput (GameController, ≤120 Hz)  ── pads ──▶   input channel
          Keychain.swift                             ◀─ tokens ─▶  nexus-xbox token store
                                                                   nexus-media audio (CoreAudio)
```

- **Video:** the engine passes H.264 access units to Swift. Swift wraps them as sample
  buffers and hands them to `AVSampleBufferDisplayLayer`, which uses the hardware
  decoder. A decode error flushes the layer and asks the console for a keyframe.
- **Audio:** decoded and played in Rust through CoreAudio (`cpal`).
- **Input:** controllers are read through GameController once per display refresh,
  up to 120 Hz on ProMotion screens.
- **Sign-in:** Microsoft's device-code flow. You enter the password on Microsoft's
  website, never in the app. Tokens are kept in the iOS Keychain (this device only,
  readable after first unlock).

## Screens

The same sections as the Linux dashboard, laid out for touch:

- **Home:** a hero carousel of your recent cloud games, your consoles, the games
  installed on them (*On your Xbox*), Jump back in, friends online, favourites, and
  (with no controller connected) games that have their own touch controls.
- **Cloud Gaming:** the whole catalogue as a poster grid. It has filters for recent,
  favourites, touch-ready and genres, and long-press for Play or Favourite.
- **Search:** searches cloud and console games by name, publisher and genre.
- **Game details:** art, where to play (*Play on* each console it's installed on,
  which starts the game there and opens Remote Play, and *Play from the cloud*),
  screenshots, description, and your achievement progress for that game.
- **My Xbox:** your consoles with Remote Play, Turn on (from Sleep), Turn off, live
  power state and the games installed on each.
- **Social:** your profile, friends with presence (and what they're playing, linked to
  the game), and achievements per game.
- **Settings:** a short main page with pages for picture and connection (quality,
  sharpening, fill the screen), controllers (dead zones, remapping), touch controls,
  motion and aiming, account, updates and about. It opens from your avatar, or from
  the sidebar on iPad.

### Demo mode and screenshots

Launch arguments fill the app with made-up data, with no account and no Xbox calls:
`-demo YES`, plus `-demoTab home|cloud|xbox|social|search` or
`-demoScreen detail|consolegame|settings|stream|menu|connecting|signin`.
`scripts/screenshots.sh` uses them to capture every screen on an iPhone and an iPad
simulator; CI uploads the result as `NexusOS-iOS-screenshots`.

## iPhone, iPad and iPhone Duo

The layout follows the window's size class, not the device model.

| | iPhone / Duo folded (cover) | iPad, wide windows, Duo unfolded |
|---|---|---|
| Navigation | Tab bar | Sidebar (the same tabs, adapted by the system) |
| Grids | Three posters across | Adaptive columns, pointer hover |
| Stream | Turns to landscape | Keeps the window's shape (Split View, Stage Manager) |
| Resolution | 720p / 1080p | Also 1440p |

**iPhone Duo.** The app is built with the iOS 27.1+ SDK (CI uses the `xcode-27`
runner), so it fills both displays with no letterboxing.

- During a stream, a `UIHingeInteraction` reports the hinge state.
  `reservedRegions(kind: .division)` gives the crease.
- Half-folded like a laptop, the game plays on the top half. The on-screen controller
  (or, with a controller connected, stream info) sits on the bottom half.
- Turn this off in Settings → Touch and fold, or from the stream menu.

**Touch.** Touch layouts are data, chosen per game:

- **Presets:** Standard (the full Xbox controller), Racing (big pedals, tilt to steer)
  and Shooter (swipe the right side to look, fire and aim within reach).
- **Made for the game:** community Touch Adaptation Kit layouts from the
  [Better xCloud](https://github.com/redphx/better-xcloud) project (MIT licence),
  fetched once per game and cached. Layers, latching buttons, swipe-to-look pads,
  stick actions (such as sprint when pulled past the rim) and layout gyro work.
  Microsoft's own per-game layouts are served only to Microsoft's apps, so a game
  Xbox marks as touch-ready but with no community layout gets a preset.
- **Your own:** edit any layout during play (stream menu → Edit layout). Drag
  controls, resize, hide, delete, or add buttons, sticks, a D-pad or a look pad. It is
  saved for that game.

Every control tracks its own finger, and presses give haptic feedback. Layouts are
pinned to screen corners and edges in design points, so they fit phones, tablets and
the Duo's folded half (which gets a slightly larger pad).

**Motion.** Gyro aiming (always, or while holding LT) and tilt steering work with touch
or a controller. Speed and vertical inversion are adjustable.

**In the stream menu:** screenshot (saved to Photos), mini player, picture presets
(Battery saver / Balanced / Best, applied by restarting the stream), system volume,
touch layout, gyro, friends playing the game and its achievements.

**Also:** queue position while waiting for a cloud machine; a draggable mini player
to browse while you wait or play; Reconnect after a dropped stream; achievement
toasts while playing; a connection check on game pages; the game's rumble on
controllers with motors, or on the phone when playing by touch; button remapping;
controller battery with low-battery warnings; external displays (USB-C or AirPlay)
show the game full screen while the phone stays the controller.

## Updates

The app checks GitHub Releases (at launch, at most every six hours, or from Settings →
Updates) for iPhone and iPad builds, tagged `ios-vX.Y.Z`. iOS doesn't let an app
replace itself, so Update opens SideStore or AltStore with the new build's link (they
re-sign and install it, keeping your data), or downloads the .ipa for Sideloadly and
similar tools.

**AltStore or SideStore source.** Add this source once to get update notifications
in AltStore (or SideStore), which also refreshes the app's 7-day signature:

    https://raw.githubusercontent.com/amascaro08/NexusOS/main/ios/altstore/source.json

The release workflow adds each new version to `altstore/source.json` on main.

To publish one: set `MARKETING_VERSION` in `project.yml`, add a section to
`CHANGELOG.md` (it becomes the release notes the app shows), then merge to main (or
push the tag `ios-vX.Y.Z`). The iOS workflow builds the app and publishes the release with
`NexusOS-iOS-vX.Y.Z.ipa`. iOS releases are never marked "latest", because the Linux
updater reads `releases/latest`.

## Engine interface

`nexus-ios/include/NexusCore.h` holds the C header. Commands go in as JSON with a
`cmd` field. Events come back as JSON with a `type` field.

| Command | Fields |
|---|---|
| `restore` | — |
| `signIn` | — |
| `cancelSignIn` | — |
| `signOut` | — |
| `consoles` | — |
| `prewarm` | — |
| `startHome` | `serverId`, `name` |
| `stop` | — |
| `videoRecovery` | — |
| `settings` | `resolution` (`p720` / `p1080` / `p1440`), `bitrateKbps`, `highProfile`, `fastLocalRecovery`, `hud`, `locale` |
| `startCloud` | `titleId`, `name`, `hero` |
| `library` | `licensedOnly` |
| `profile` | — |
| `friends` | — |
| `titleHistory` | `xuid` (optional) |
| `achievements` | `titleId`, `xuid` (optional) |
| `power` | `consoleId`, `on` |
| `gameLogo` | `productId`, `titleId` |
| `networkCheck` | — |
| `installedApps` | `consoleId` |
| `launch` | `consoleId`, `productId` (starts the game on the console) |

| Event | Fields |
|---|---|
| `signedOut` | `reason` |
| `restoring` | — |
| `deviceCode` | `userCode`, `verificationUri`, `verificationUriComplete`, `expiresIn` |
| `signedIn` | `remotePlay`, `cloud` |
| `consoles` | `items[]`: `serverId`, `name`, `powerState`, `consoleType`, `playPath`, `wirelessWarning`, `outOfHomeWarning`, `remoteManagement` |
| `stream` | `lifecycle`, `status`, `error`, `active`, `inputActive`, `titleName` |
| `library` | `items[]` (camelCase `CloudLibraryItem`), `complete`, `available`; sent again as catalog art arrives |
| `profile` | `xuid`, `gamertag`, `displayName`, `gamerpicUrl` |
| `friends` | `items[]` (snake_case `Friend`) |
| `titleHistory` | `xuid`, `items[]` (snake_case `TitleProgress`) |
| `achievements` | `titleId`, `items[]` (snake_case `Achievement`) |
| `power` | `consoleId`, `ok` |
| `stats` | `bitrateKbps`, `fps`, `rttMs`, `jitterMs`, `packetsLost`, `framesLost` |
| `resolution` | `width`, `height` |
| `streamEnded` | — |
| `gameLogo` | `titleId`, `url` |
| `network` | `ok`, `rttMs`, `jitterMs` (HTTP round trips to the streaming service) |
| `queue` | `seconds` (estimated wait for a cloud machine) |
| `installedApps` | `consoleId`, `ok`, `items[]`: `productId`, `titleId`, `name`, `publisher`, `summary`, `description`, `poster`, `hero`, `titledHero`, `logo`, `categories`, `lastActive` (games only) |
| `launch` | `consoleId`, `productId`, `ok` |
| `rumble` | `index`, `left`, `right`, `leftTrigger`, `rightTrigger` (0–1), `durationMs`, `delayMs`, `repeat` |
| `error` | `context`, `message` |

Gamepad frames use `nexus_core_gamepad`. Its button bits are the `NEXUS_BUTTON_*`
values in the header. Stick Y uses the GameController convention (up is +1), and the
engine flips it.

## Not done yet

- Microsoft's official per-game touch layouts (only available to Microsoft's apps)
- Party chat and game invites (friends playing the same game are shown, read-only)
- System Picture in Picture outside the app (the mini player works inside it)
- Testing the 0.3 and 0.4 features on real devices (sharpening, console launch and
  the dead zones are new and untested on hardware)
