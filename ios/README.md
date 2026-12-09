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

- **Home:** a hero carousel of your recent cloud games, your consoles, Jump back in,
  friends online, favourites, and (with no controller connected) games that have their
  own touch controls.
- **Cloud Gaming:** the whole catalogue as a poster grid. It has filters for recent,
  favourites, touch-ready and genres, and long-press for Play or Favourite.
- **Search:** searches game names, publishers and genres.
- **Game details:** art, Play, favourite, screenshots, description, and your
  achievement progress for that game.
- **My Xbox:** your consoles with Remote Play, Turn on (from Sleep), Turn off and
  live power state.
- **Social:** your profile, friends with presence (and what they're playing, linked to
  the game), and achievements per game.
- **Settings:** picture, connection, touch and fold, cloud library and account. It
  opens from your avatar, or from the sidebar on iPad.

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

**Touch.** The on-screen controller has:

- two analogue sticks (tap to click L3 or R3);
- a sliding D-pad;
- A/B/X/Y, LB/RB, LT/RT, and View, Xbox and Menu.

Every control tracks its own finger, and presses give haptic feedback. It appears
automatically when no controller is connected (or always, or never). Opacity and size
are adjustable. With a controller connected, both feed player one.

## Build and install

You need a Mac with Xcode 27.1 or later (older SDKs letterbox the app on iPhone Duo), plus Rust. The repo's `rust-toolchain.toml`
selects the right Rust version.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
brew install xcodegen
ios/scripts/build-rust.sh          # -> ios/build/NexusCore.xcframework
cd ios && xcodegen generate        # -> ios/NexusOS.xcodeproj
open NexusOS.xcodeproj
```

In Xcode, open the **NexusOS** target, go to **Signing & Capabilities**, choose your
team (a free Apple ID works), connect your iPhone or iPad, and press Run.

- With a free Apple ID, the app has to be reinstalled every 7 days.
- On iOS 16 and later, turn on **Settings → Privacy & Security → Developer Mode**.
- Add `--device-only` to the build script to skip the simulator slices.

**Without a Mac:** every run of the iOS workflow uploads `NexusOS-iOS-unsigned`, an
unsigned `.ipa`. Sideloadly or AltStore can sign it with your Apple ID and install it.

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
| `error` | `context`, `message` |

Gamepad frames use `nexus_core_gamepad`. Its button bits are the `NEXUS_BUTTON_*`
values in the header. Stick Y uses the GameController convention (up is +1), and the
engine flips it.

## Not done yet

- Rumble
- Picture in Picture
- Live Activity
- Moving and resizing individual touch buttons
- The games' own touch layouts (cloud games that have one still get the on-screen controller)
- Testing on real devices: only the first build has been installed so far
