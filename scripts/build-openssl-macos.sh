#!/usr/bin/env bash
# Builds a static OpenSSL (libcrypto + libssl) for the macOS app, so the PC-streaming
# transport (nexus-pcstream) links it into the binary instead of a Homebrew dylib that a
# normal Mac doesn't have. Apache-2.0. Output: $PREFIX/{lib,include,lib/pkgconfig}.
#
#   PREFIX=$PWD/build/openssl bash scripts/build-openssl-macos.sh
set -euo pipefail

OPENSSL_VERSION="${OPENSSL_VERSION:-3.5.10}"
# sha256 of openssl-$OPENSSL_VERSION.tar.gz from the official GitHub release.
OPENSSL_SHA256="${OPENSSL_SHA256:-809c73022dfbda5dc7c6c6908cb838d59cbbace61c02f4e6b5cbf0b3c456ca03}"
PREFIX="${PREFIX:-$PWD/build/openssl}"
WORK="${OPENSSL_WORK:-$PWD/build/openssl-src}"
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-13.0}"

if [ -f "$PREFIX/lib/libcrypto.a" ] && [ -f "$PREFIX/lib/pkgconfig/openssl.pc" ]; then
  echo "OpenSSL already built in $PREFIX"
  exit 0
fi

case "$(uname -m)" in
  arm64) target=darwin64-arm64-cc ;;
  x86_64) target=darwin64-x86_64-cc ;;
  *) echo "Unsupported Mac architecture $(uname -m)" >&2; exit 1 ;;
esac

mkdir -p "$WORK"
tarball="$WORK/openssl-$OPENSSL_VERSION.tar.gz"
if [ ! -f "$tarball" ]; then
  curl -fsSL -o "$tarball" \
    "https://github.com/openssl/openssl/releases/download/openssl-$OPENSSL_VERSION/openssl-$OPENSSL_VERSION.tar.gz"
fi
actual="$(shasum -a 256 "$tarball" | cut -d' ' -f1)"
if [ "$actual" != "$OPENSSL_SHA256" ]; then
  echo "OpenSSL tarball $actual does not match pinned $OPENSSL_SHA256" >&2
  exit 1
fi

rm -rf "$WORK/src"
mkdir -p "$WORK/src"
tar -xzf "$tarball" -C "$WORK/src" --strip-components=1
cd "$WORK/src"
./Configure "$target" no-shared no-tests no-docs no-apps --prefix="$PREFIX" --libdir=lib
make -j"$(sysctl -n hw.ncpu)"
make install_sw
echo "OpenSSL $OPENSSL_VERSION installed to $PREFIX"
