#!/usr/bin/env bash
# Assembles NexusOS-v<version>-linux-x86_64.AppImage from a release binary.
#
#   bash packaging/appimage/build-appimage.sh <path/to/nexusos> <version> [outdir]
#
# Nothing but NexusOS itself is bundled: FFmpeg is linked statically (LGPL build from
# scripts/build-ffmpeg.sh), and the binary's remaining dependencies (glibc, libva,
# libdrm, libudev, alsa-lib, OpenSSL 3; Vulkan/Wayland/X11 loaded at runtime) are provided by the
# host so the host's GPU and VA-API drivers are always used.
set -euo pipefail

BIN="${1:?path to the nexusos binary}"
VERSION="${2:?version, e.g. 0.1.0}"
OUT="${3:-dist}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
APPDIR="${APPDIR:-$OUT/NexusOS.AppDir}"
ID=io.github.amascaro08.NexusOS

APPIMAGETOOL_URL="https://github.com/AppImage/appimagetool/releases/download/1.9.0/appimagetool-x86_64.AppImage"
APPIMAGETOOL_SHA256="46fdd785094c7f6e545b61afcfb0f3d98d8eab243f644b4b17698c01d06083d1"

rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/metainfo" \
  "$APPDIR/usr/share/licenses/nexusos" "$APPDIR/usr/share/icons/hicolor/256x256/apps"
install -m 0755 "$BIN" "$APPDIR/usr/bin/nexusos"
strip --strip-unneeded "$APPDIR/usr/bin/nexusos" || true
install -m 0755 "$ROOT/packaging/appimage/AppRun" "$APPDIR/AppRun"
install -m 0644 "$ROOT/packaging/linux/$ID.desktop" "$APPDIR/usr/share/applications/$ID.desktop"
install -m 0644 "$ROOT/packaging/linux/$ID.metainfo.xml" "$APPDIR/usr/share/metainfo/$ID.appdata.xml"
for size in 16 32 48 64 128 256 512; do
  mkdir -p "$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps"
  install -m 0644 "$ROOT/assets/icons/nexusos-$size.png" \
    "$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps/$ID.png"
done
cp "$APPDIR/usr/share/applications/$ID.desktop" "$APPDIR/$ID.desktop"
cp "$ROOT/assets/icons/nexusos-256.png" "$APPDIR/$ID.png"
ln -sf "$ID.png" "$APPDIR/.DirIcon"
install -m 0644 "$ROOT/LICENSE" "$ROOT/THIRD_PARTY_NOTICES.md" "$APPDIR/usr/share/licenses/nexusos/"
mkdir -p "$APPDIR/usr/share/licenses/nexusos/egui-wgpu"
install -m 0644 "$ROOT/vendor/egui-wgpu/LICENSE-MIT" "$ROOT/vendor/egui-wgpu/LICENSE-APACHE" "$APPDIR/usr/share/licenses/nexusos/egui-wgpu/"
mkdir -p "$APPDIR/usr/share/licenses/nexusos/moonlight"
install -m 0644 "$ROOT/vendor/moonlight-common-c/LICENSE.txt" "$APPDIR/usr/share/licenses/nexusos/moonlight/LICENSE-core.txt"
install -m 0644 "$ROOT/vendor/moonlight-common-c/enet/LICENSE" "$APPDIR/usr/share/licenses/nexusos/moonlight/LICENSE-enet.txt"
install -m 0644 "$ROOT/vendor/moonlight-common-c/nanors/LICENSE" "$APPDIR/usr/share/licenses/nexusos/moonlight/LICENSE-nanors.txt"
mkdir -p "$APPDIR/usr/share/nexusos"
install -m 0755 "$ROOT/packaging/linux/nexusos-install.sh" "$ROOT/packaging/linux/nexusos-session" \
  "$APPDIR/usr/share/nexusos/"
install -m 0644 "$ROOT/packaging/linux/steam_shortcut.py" "$ROOT/packaging/linux/nexusos-recovery.py" "$APPDIR/usr/share/nexusos/"

# Refuse to package a binary that would need libraries Bazzite does not ship.
allowed='^(linux-vdso|libc|libm|libgcc_s|libdl|libpthread|librt|ld-linux-x86-64|libva|libva-drm|libdrm|libudev|libasound|libcap)\.so|^lib(ssl|crypto)\.so\.3$'
unexpected="$(ldd "$APPDIR/usr/bin/nexusos" | awk '{print $1}' | sed 's#.*/##' | grep -Ev "$allowed" || true)"
if [ -n "$unexpected" ]; then
  echo "Unexpected shared library dependencies:" >&2
  echo "$unexpected" >&2
  exit 1
fi

if [ "${SKIP_APPIMAGETOOL:-0}" = "1" ]; then
  echo "AppDir ready at $APPDIR (appimagetool skipped)"
  exit 0
fi

TOOL="$OUT/appimagetool"
if [ ! -x "$TOOL" ]; then
  curl -sSfL -o "$TOOL" "$APPIMAGETOOL_URL"
  echo "$APPIMAGETOOL_SHA256  $TOOL" | sha256sum -c -
  chmod +x "$TOOL"
fi
NAME="NexusOS-v${VERSION}-linux-x86_64.AppImage"
ARCH=x86_64 VERSION="$VERSION" "$TOOL" --appimage-extract-and-run --no-appstream "$APPDIR" "$OUT/$NAME"
echo "Built $OUT/$NAME"
