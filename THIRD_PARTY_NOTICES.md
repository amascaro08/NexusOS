# Third-party notices

NexusOS is licensed under **GPL-3.0-only** (see [LICENSE](LICENSE)). Third-party
components keep their own licences and notices, listed below. NexusOS is an
independent project and is not affiliated with or endorsed by Microsoft, Xbox,
ASUS, Valve or the Bazzite / Universal Blue projects. "Xbox", "ROG Ally" and game
names, logos and artwork belong to their respective owners; game artwork is fetched
at runtime from Microsoft's public catalogue services and is not redistributed.

## OpenXCloud (GPL-3.0-only) — code reused and modified

The following NexusOS crates are derived from OpenXCloud,
<https://github.com/shyim/openxcloud>, commit `3e42bbc5ac8d76f4febc3a2cd3662d4b533872fe`,
Copyright (C) OpenXCloud contributors, licensed GPL-3.0-only:

| NexusOS crate | OpenXCloud crate | NexusOS modifications |
| --- | --- | --- |
| `nexus-proto` | `xcloud-proto` | renamed; `Paddles` in the raw gamepad state |
| `nexus-xbox` | `xcloud-api` | renamed; Xbox Live web client (`xbl.rs`: profile, console list, power commands) |
| `nexus-webrtc` | `xcloud-webrtc` | renamed |
| `nexus-stream` | `xcloud-stream` | renamed; xHome (Remote Play) API client and `start_home_stream` |
| `nexus-media` | `xcloud-media` | renamed; `static-ffmpeg` feature |
| `nexus-gpu` | `xcloud-gpu` | renamed |
| `nexus-input` | `xcloud-input` | renamed; `system_buttons` (ROG Ally guide / quick access / paddles), paddle reading |
| `nexus-app` | `xcloud-app` | renamed and extended: NexusOS dashboard, guide, Remote Play, platform, RGB, sounds, diagnostics |

Each derived crate's `lib.rs` carries a provenance header. OpenXCloud itself is a port
of an earlier Qt client; its source comments keep those provenance notes.

## Reference projects (studied; no code copied)

Behaviour of the Xbox services was cross-checked against these projects. No source
code from them is included in NexusOS.

| Project | Licence | Commit studied | Used for |
| --- | --- | --- | --- |
| Greenlight (unknownskl/greenlight) | MIT | `ea0f9ec3fbc6657ad1396f40fb5274d0096a90b6` | xHome/xCloud flow, SmartGlass commands |
| XStreaming Desktop (Geocld/XStreamingDesktop) | MIT | `6906a2db5c4e127aefe23e597b8d0ad7000eee5d` | `/v6/servers/home`, `xccs` power commands, Teredo ICE |
| XStreaming (Geocld/XStreaming) | AGPL-3.0 | `7fc4e41b5c3e6d08f4bb032820d461c6699e6adc` | read only (not used) |
| greenlight-native | (no licence file) | `58ed29866ec30b25fb0cb732791990ac6a3f2988` | read only (not used) |
| InputPlumber (ShadowBlip) | GPL-3.0 | `0f4b1995e9427463ac8af68ddcf316d07ca8a4dd` | ROG Ally button/paddle mapping, D-Bus interfaces |
| Handheld Daemon (hhd-dev/hhd) | LGPL-2.1 | `144dd638dc50aa214939fe17c1983895556e0468` | local settings API, RGB settings keys, paddle codes |

## AMD FidelityFX Super Resolution 1.0

The EASU and RCAS WGSL shaders in `crates/nexus-gpu/src/shaders/` are ports of
AMD's `ffx_fsr1.h`. Both source files retain this notice:

```text
Copyright (c) 2021 Advanced Micro Devices, Inc. All rights reserved.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

## FFmpeg (LGPL-2.1-or-later)

Release builds statically link a minimal FFmpeg (`n7.1.2`, commit
`f893221c8d89cb798b829bebe71d55e1a3f242fd`) built by `scripts/build-ffmpeg.sh` with
only the H.264 decoder/parser, VA-API hwaccel and swscale enabled, and without
`--enable-gpl` or `--enable-nonfree`. FFmpeg is Copyright (C) the FFmpeg developers,
<https://ffmpeg.org/>, and licensed under the GNU LGPL 2.1 or later. Its corresponding
source is the pinned upstream tag above; the exact configure flags are in the script.
H.264 decoding may be subject to patents in some jurisdictions; NexusOS ships no
encoder and relies on the host's VA-API driver for hardware decoding.

## Opus (BSD-3-Clause)

Opus audio decoding uses libopus (built by the `opusic-sys` crate), Copyright Xiph.Org
Foundation and contributors, BSD-3-Clause.

## Fonts

* Inter 4.1 (variable) — SIL Open Font License 1.1, see `assets/fonts/Inter-LICENSE.txt`.
* DejaVu Sans 2.37 — Bitstream Vera / DejaVu licence, see `assets/fonts/DejaVu-LICENSE.txt`.
* Noto Sans CJK KR — SIL Open Font License 1.1, see `assets/fonts/NotoSansCJK-LICENSE.txt`.

## Icons and artwork

The NexusOS icon (`assets/icons/`) and all UI glyphs are original to NexusOS. UI
sounds are synthesised at runtime. No Microsoft or Xbox assets are bundled.

## Rust dependencies

NexusOS vendors the same **egui-wgpu 0.37.0** dependency under
`vendor/egui-wgpu`, licensed **MIT OR Apache-2.0**, with optional surface/queue
observer hooks. This preserves egui/wgpu rendering and adapter selection; it exposes
configuration/capabilities and submission/request boundaries without claiming display
feedback. The published crate records upstream revision
`7c0b40402271e8d40cda69f87cf3c2617c2e4382`; its registry checksum was
`0309cbe1febed48af5b974e4bcc424b35e9664863a4d402697147b57a488c864`.
Upstream: <https://github.com/emilk/egui>. Licence texts are retained in
`vendor/egui-wgpu/LICENSE-MIT` and `LICENSE-APACHE`, and included in Linux packages.
See `vendor/egui-wgpu/NEXUSOS_PATCH.md` for the exact scope and maintenance policy.

Rust crate versions are pinned in `Cargo.lock`. `scripts/rust-licenses.sh` lists every
crate with its declared licence; release CI attaches that list
(`RUST_DEPENDENCY_LICENSES.txt`) to each GitHub Release. All dependencies are under
licences compatible with GPL-3.0-only (MIT, Apache-2.0, BSD, ISC, Zlib, MPL-2.0,
Unicode-3.0, LGPL, GPL-3.0); `cargo deny` (`deny.toml`) enforces this in CI.

## v0.4 system integrations

The installed-Steam manifest reader, focus observer, guarded power policy and
independent recovery helper are original NexusOS implementations. Steam, BlueZ and
rpm-ostree remain external system services/runtimes, not bundled replacement engines.
No additional reference-project source or dependency was incorporated for this slice.
Protocol/interface references and capability limits are recorded in
`docs/STEAM_LIBRARY.md`, `docs/BLUETOOTH.md` and `docs/SYSTEM_UPDATES.md`.

## Native PC-streaming foundation (v0.5 development)

`vendor/moonlight-common-c` contains Moonlight's core streaming library, commit
`f007641bd148a0d2f3b611178f4f606facb9156b`, under GPL version 3. Its required ENet fork
is pinned to `dc2b340ad5014bdda041b331a118410569475e04` (MIT, Lee Salzman and
contributors); nanors is pinned to `5438d0e7a3740edd3986b3d844a0988113bfa228` (MIT,
Joseph Calderon), including its bundled OBL implementation. Full notices remain in
those directories and are copied into AppImage/Flatpak licence directories. The
vendored source is unchanged; the NexusOS C shim is separate. Provenance and source
checksums are recorded alongside the vendor copy. Do not replace the pinned ENet
with an ABI-incompatible system library.

PC pairing logic is informed by `app/backend/nvpairingmanager.cpp` from Moonlight Qt,
commit `141ac1a289c8d42d009eac23a48ae877c3d3ed34` (GPL version 3, Moonlight
contributors). NexusOS's Rust implementation and native integration remain
GPL-3.0-only. Qt itself is not linked or required. OpenSSL is a system/runtime
cryptography dependency (OpenSSL 3+ is Apache-2.0); Rust bindings and their declared
licences are included in the dependency list. No Sunshine server source is bundled.

Upstreams: https://github.com/moonlight-stream/moonlight-common-c,
https://github.com/cgutman/enet, https://github.com/sleepybishop/nanors,
https://github.com/moonlight-stream/moonlight-qt, https://www.openssl.org/.
