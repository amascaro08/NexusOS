#!/usr/bin/env bash
# Builds the Rust engine (ios/rust) into ios/build/NexusCore.xcframework.
# Needs a Mac with Xcode and the iOS Rust targets:
#   rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
# Usage: ios/scripts/build-rust.sh [--debug] [--device-only]
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
profile=release
device_only=0
for arg in "$@"; do
  case "$arg" in
    --debug) profile=debug ;;
    --device-only) device_only=1 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done
flag=(); [ "$profile" = release ] && flag=(--release)

export IPHONEOS_DEPLOYMENT_TARGET=17.0
manifest="$here/rust/Cargo.toml"
target_dir="$here/rust/target"
out="$here/build"
lib=libnexus_ios.a

targets=(aarch64-apple-ios)
[ "$device_only" = 0 ] && targets+=(aarch64-apple-ios-sim x86_64-apple-ios)
for t in "${targets[@]}"; do
  echo "==> cargo build $t ($profile)"
  cargo build --manifest-path "$manifest" --target "$t" "${flag[@]}" -p nexus-ios
done

rm -rf "$out/NexusCore.xcframework" "$out/headers" "$out/sim"
mkdir -p "$out/headers" "$out/sim"
cp "$here/rust/nexus-ios/include/NexusCore.h" "$out/headers/"
cat > "$out/headers/module.modulemap" <<'MAP'
module NexusCore {
    header "NexusCore.h"
    export *
}
MAP

args=(-library "$target_dir/aarch64-apple-ios/$profile/$lib" -headers "$out/headers")
if [ "$device_only" = 0 ]; then
  lipo -create \
    "$target_dir/aarch64-apple-ios-sim/$profile/$lib" \
    "$target_dir/x86_64-apple-ios/$profile/$lib" \
    -output "$out/sim/$lib"
  args+=(-library "$out/sim/$lib" -headers "$out/headers")
fi
xcodebuild -create-xcframework "${args[@]}" -output "$out/NexusCore.xcframework"
echo "==> $out/NexusCore.xcframework"
