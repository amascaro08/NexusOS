# Development

## Requirements

* Rust via rustup — the toolchain is pinned in `rust-toolchain.toml` (1.99.1) and installed
  automatically.
* Linux build dependencies (Ubuntu/Debian names; Fedora/Bazzite: use a distrobox):

  ```sh
  sudo apt-get install build-essential pkg-config cmake clang libclang-dev nasm \
    libasound2-dev libudev-dev libdbus-1-dev libdrm-dev libva-dev \
    libavcodec-dev libavformat-dev libavutil-dev libswscale-dev \
    libx11-dev libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libvulkan1 mesa-vulkan-drivers
  ```

  On Bazzite, develop inside a distrobox (`distrobox create -i ubuntu:24.04 nexus`), not on
  the immutable host. macOS can build and run most of the workspace (VideoToolbox path) for
  UI work; releases are built only for Linux x86_64.

## Everyday commands

```sh
bash scripts/generate-test-fixture.sh          # H.264 test clip used by media tests (needs ffmpeg)
cargo run -p nexus-app -- --windowed           # run (dynamic system FFmpeg)
NEXUSOS_MEMORY_TOKENS=1 cargo run -p nexus-app # don't touch the keyring
cargo run -p nexus-app -- --diagnose           # platform detection report, no window
cargo run -p nexus-app -- --smoke --windowed   # every screen for a few frames, exit 0/1

cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo test -p nexus-app render_dashboard_screens -- --ignored   # PNGs in target/screens/
python3 -m unittest discover -s tests/packaging
bash tests/packaging/test_install.sh            # as root: NEXUSOS_ALLOW_ROOT=1
```

Useful environment variables: `RUST_LOG`, `NEXUSOS_ZOOM` (UI scale), `NEXUSOS_SOFTWARE_VIDEO=1`
(force software decode), `NEXUSOS_UPSCALER=fsr|off`, `NEXUSOS_MEMORY_TOKENS=1`,
`HHD_TOKEN_FILE`.

## Release build (what CI ships)

```sh
PREFIX=$PWD/build/ffmpeg bash scripts/build-ffmpeg.sh          # minimal static LGPL FFmpeg
export FFMPEG_DIR=$PWD/build/ffmpeg PKG_CONFIG_PATH=$PWD/build/ffmpeg/lib/pkgconfig
cargo build --locked --release -p nexus-app --features static-ffmpeg
bash packaging/appimage/build-appimage.sh target/release/nexusos 0.1.0 dist
```

`build-appimage.sh` refuses binaries that link anything beyond glibc, libva, libdrm, libudev
and alsa-lib.

## Releasing

Every release must include version-specific `### Test on the ROG Ally` and
`### Risks and rollback` sections in its CHANGELOG entry. Explain what changed, why,
expected benefit, known risks, settings, previous-release comparison, diagnostics and
how to revert. Physical tests are performed by the owner; never mark them passed from
CI/simulation results. Both packaging tests and the release workflow enforce the headings
and substantive content before building/publishing. Check locally with
`python3 scripts/check-release-notes.py X.Y.Z`.

1. Update `version` in the root `Cargo.toml`, `CHANGELOG.md` and the `<releases>` entry in
   `packaging/linux/io.github.amascaro08.NexusOS.metainfo.xml`.
2. Commit, then `git tag vX.Y.Z && git push --tags`.
3. `.github/workflows/release.yml` builds on Ubuntu 22.04 (glibc 2.35 baseline), smoke-tests
   the binary and the AppImage headless, builds the Flatpak, and publishes the AppImage,
   Flatpak (if it built), `nexusos-install.sh`, `SHA256SUMS` and
   `RUST_DEPENDENCY_LICENSES.txt`. A tag that doesn't match `Cargo.toml` fails the build.

## Code layout and conventions

See [ARCHITECTURE.md](ARCHITECTURE.md). Rules of thumb:

* The UI thread never blocks: controllers publish snapshots and take commands.
* Every focusable widget registers with `focus_nav` (a test enforces controller reachability).
* Never log tokens, codes, gamertags, XUIDs or console ids; diagnostics go through
  `nexus_diagnostics::sanitize`.
* Hardware features detect and degrade; never assume InputPlumber, hhd or a specific Bazzite
  release.
* Code derived from OpenXCloud keeps its provenance comments.

## Research checkouts

Reference repositories are cloned outside the repository (e.g. `../research/`, git-ignored
as `/research`) at the commits listed in THIRD_PARTY_NOTICES.md. They are read for
behaviour only; see ADR 0001 for what is reused.
