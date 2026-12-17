#!/usr/bin/env bash
# Wraps a macOS nexusos binary in NexusOS.app and a drag-to-Applications DMG.
#
#   bash packaging/macos/build-dmg.sh target/release/nexusos 0.9.10 dist
#
# Output: dist/NexusOS-v<version>-macos-arm64.dmg (arch from the binary).
# The app is ad-hoc signed only (no Apple Developer ID, not notarised), so macOS asks
# the user to allow it once in System Settings > Privacy & Security.
# Refuses binaries that link anything outside /System and /usr/lib, so the app runs on a
# Mac without Homebrew.
set -euo pipefail

bin="${1:?binary}"
version="${2:?version}"
out="${3:-dist}"
root="$(cd "$(dirname "$0")/../.." && pwd)"

arch="$(lipo -archs "$bin")"
case "$arch" in
  arm64) label=arm64 ;;
  x86_64) label=x86_64 ;;
  *) echo "Unexpected architectures in $bin: $arch" >&2; exit 1 ;;
esac

# Only system libraries and frameworks may be linked.
bad="$(otool -L "$bin" | tail -n +2 | awk '{print $1}' | grep -v -E '^(/System/|/usr/lib/)' || true)"
if [ -n "$bad" ]; then
  echo "nexusos links libraries a normal Mac doesn't have:" >&2
  echo "$bad" >&2
  exit 1
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
app="$work/NexusOS.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/nexusos"
chmod 755 "$app/Contents/MacOS/nexusos"

# Icon: every size iconutil wants, from the 1024 px source.
iconset="$work/NexusOS.iconset"
mkdir -p "$iconset"
src="$root/assets/icons/nexusos-source.png"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$src" --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" "$src" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/NexusOS.icns"

sed -e "s/@VERSION@/$version/g" "$root/packaging/macos/Info.plist" >"$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
printf 'APPL????' >"$app/Contents/PkgInfo"

# Ad-hoc signature: Apple silicon refuses to run unsigned code, and a bundle signature
# lets Keychain and Local Network permissions attach to the app.
codesign --force --deep --sign - "$app"
codesign --verify --strict --verbose=2 "$app"

# DMG: the app next to an Applications shortcut.
stage="$work/dmg"
mkdir -p "$stage"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
mkdir -p "$out"
dmg="$out/NexusOS-v$version-macos-$label.dmg"
rm -f "$dmg"
hdiutil create -volname "NexusOS $version" -srcfolder "$stage" -fs HFS+ -format UDZO \
  -imagekey zlib-level=9 -ov "$dmg" >/dev/null
hdiutil verify "$dmg" >/dev/null
echo "$dmg"
