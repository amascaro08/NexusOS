# Flathub packaging (prepared, not submitted)

This folder has what a Flathub submission of NexusOS needs. Nothing here is published
until the maintainer submits it; submission is a public step.

## What's here

* `io.github.amascaro08.NexusOS.yml`: builds FFmpeg (the same minimal LGPL build as
  `scripts/build-ffmpeg.sh`) and NexusOS from source inside the Flatpak SDK, offline.
* `cargo-sources.json` is **not committed yet**: it lists every Rust crate for the offline
  build and is generated from `Cargo.lock` for the release being submitted.

## Test build (on a PC with Flatpak, or in Desktop Mode on Bazzite)

```sh
# 1. Crate list for the offline build (flatpak-builder-tools, from Flathub's GitHub).
git clone --depth 1 https://github.com/flatpak/flatpak-builder-tools
python3 flatpak-builder-tools/cargo/flatpak-cargo-generator.py Cargo.lock \
    -o packaging/flathub/cargo-sources.json

# 2. Build and install for your user (downloads the runtime, SDK and Rust/LLVM extensions).
flatpak install --user flathub org.flatpak.Builder
flatpak run org.flatpak.Builder --user --install --force-clean --install-deps-from=flathub \
    build-flathub packaging/flathub/io.github.amascaro08.NexusOS.yml

# 3. Lint what Flathub's checks will look at.
flatpak run --command=flatpak-builder-lint org.flatpak.Builder manifest \
    packaging/flathub/io.github.amascaro08.NexusOS.yml
flatpak run --command=flatpak-builder-lint org.flatpak.Builder repo repo
```

## Before submitting

* Point `tag:` at the release being submitted and add its `commit:`.
* Update `packaging/linux/io.github.amascaro08.NexusOS.metainfo.xml`: its `<releases>`
  list stops at 0.1.42, and Flathub shows it as the version history. Screenshots
  (`docs/images/`) need `<screenshots>` entries with stable URLs.
* Expect review questions about `--device=input`, `/sys/class` and `/tmp/hhd`: they're for
  controllers, battery/brightness readouts and Handheld Daemon RGB. Be ready to explain
  that NexusOS is an unofficial client of Microsoft's services.
* In-app updates already step aside in Flatpak builds (Settings › Updates says Flatpak
  handles them).

## Submitting (maintainer only)

Fork `flathub/flathub`, add the manifest and `cargo-sources.json` on a new branch from
`new-pr`, and open a pull request against `new-pr`, as described in Flathub's
submission docs. After approval Flathub hosts a repository `flathub/io.github.amascaro08.NexusOS`
and builds every update itself, so GitHub Actions isn't involved.
