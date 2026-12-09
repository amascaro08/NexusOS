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

## iPhone and iPad

| | iPhone | iPad |
|---|---|---|
| Layout | Tabs (compact width) | Sidebar (`NavigationSplitView`); falls back to tabs in narrow Slide Over / Split View windows |
| Console grid | One column | Adaptive multi-column; pointer hover lift |
| Stream | Full screen, either orientation, picture kept clear of the Dynamic Island | Full screen, Split View and Stage Manager windows; aspect kept in any window shape |
| Resolution | 720p / 1080p | 720p / 1080p / 1440p |
| Default bitrate | Console decides | 30 Mbps |
| Keyboard | — | ⌘R refresh consoles, Esc end stream, Return to sign in |

Both: haptics on Play and when connected, controller input sampled at up to 120 Hz on
ProMotion screens, edge swipes held back while streaming so a thumb on the screen edge
doesn't leave the game, and the Home/Menu buttons go to the game during a stream.

The layout adapts to the window's size class, not to the device model. Any iPhone
size, a foldable, or a resized iPad window gets the layout that fits its width.

## Build and install

You need a Mac with Xcode 16 or later, plus Rust. The repo's `rust-toolchain.toml`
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

| Event | Fields |
|---|---|
| `signedOut` | `reason` |
| `restoring` | — |
| `deviceCode` | `userCode`, `verificationUri`, `verificationUriComplete`, `expiresIn` |
| `signedIn` | `remotePlay`, `cloud` |
| `consoles` | `items[]`: `serverId`, `name`, `powerState`, `consoleType`, `playPath`, `wirelessWarning`, `outOfHomeWarning` |
| `stream` | `lifecycle`, `status`, `error`, `active`, `inputActive` |
| `stats` | `bitrateKbps`, `fps`, `rttMs`, `jitterMs`, `packetsLost`, `framesLost` |
| `resolution` | `width`, `height` |
| `streamEnded` | — |
| `error` | `context`, `message` |

Gamepad frames use `nexus_core_gamepad`. Its button bits are the `NEXUS_BUTTON_*`
values in the header. Stick Y uses the GameController convention (up is +1), and the
engine flips it.

## Not done yet

- On-screen touch controls for playing without a controller
- Rumble
- Cloud gaming (xCloud)
- Picture in Picture
- Live Activity
- Testing on real devices
