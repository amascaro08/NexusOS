#!/usr/bin/env bash
# Builds the minimal FFmpeg NexusOS links statically into release builds:
# the H.264 decoder, VA-API hardware acceleration and swscale. LGPL-2.1+ only
# (no --enable-gpl / --enable-nonfree). Output: $PREFIX/{lib,include,lib/pkgconfig}.
#
#   PREFIX=$PWD/build/ffmpeg bash scripts/build-ffmpeg.sh
set -euo pipefail

FFMPEG_TAG="${FFMPEG_TAG:-n7.1.2}"
# Pinned commit of the tag, verified after checkout.
FFMPEG_COMMIT="${FFMPEG_COMMIT:-f893221c8d89cb798b829bebe71d55e1a3f242fd}"
PREFIX="${PREFIX:-$PWD/build/ffmpeg}"
SRC="${FFMPEG_SRC:-$PWD/build/ffmpeg-src}"

if [ -f "$PREFIX/lib/pkgconfig/libavcodec.pc" ]; then
  echo "FFmpeg already built in $PREFIX"
  exit 0
fi

if [ ! -d "$SRC/.git" ]; then
  git clone --quiet --depth 1 --branch "$FFMPEG_TAG" https://github.com/FFmpeg/FFmpeg.git "$SRC"
fi
actual="$(git -C "$SRC" rev-parse HEAD)"
if [ "$actual" != "$FFMPEG_COMMIT" ]; then
  echo "FFmpeg checkout $actual does not match pinned $FFMPEG_COMMIT" >&2
  exit 1
fi

cd "$SRC"
./configure \
  --prefix="$PREFIX" \
  --enable-static --disable-shared --enable-pic \
  --disable-programs --disable-doc --disable-network --disable-autodetect \
  --disable-everything \
  --enable-avcodec --enable-avformat --enable-avutil --enable-swscale \
  --disable-avdevice --disable-avfilter --disable-swresample --disable-postproc \
  --enable-decoder=h264 --enable-parser=h264 \
  --enable-vaapi --enable-hwaccel=h264_vaapi \
  --enable-libdrm --disable-iconv \
  --extra-cflags="-O2"
make -j"$(nproc)"
make install
echo "FFmpeg $FFMPEG_TAG installed to $PREFIX"
