#!/usr/bin/env bash
# Integration test for the user-local installer and the Gaming Mode session wrapper.
# Runs entirely inside a temporary HOME; never touches the real system.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
export HOME="$T/home" XDG_DATA_HOME="" XDG_CONFIG_HOME="" XDG_STATE_HOME="" XDG_CACHE_HOME=""
unset XDG_DATA_HOME XDG_CONFIG_HOME XDG_STATE_HOME XDG_CACHE_HOME
mkdir -p "$HOME" "$T/bin"
export PATH="$T/bin:$PATH" NEXUSOS_ALLOW_ROOT=1
fail() { echo "FAIL: $*" >&2; exit 1; }

# A fake AppImage: supports --appimage-extract like the real runtime.
FAKE="$T/NexusOS-test.AppImage"
cat >"$FAKE" <<FAKEEOF
#!/usr/bin/env bash
if [ "\${1:-}" = "--version" ]; then echo 'nexusos 0.4.0'; exit 0; fi
if [ "\${1:-}" = "--appimage-extract" ]; then
  mkdir -p squashfs-root/usr/share/icons/hicolor/256x256/apps squashfs-root/usr/share/nexusos
  echo png > squashfs-root/usr/share/icons/hicolor/256x256/apps/io.github.amascaro08.NexusOS.png
  cp "$ROOT/packaging/linux/"{nexusos-install.sh,nexusos-session,steam_shortcut.py,nexusos-recovery.py} squashfs-root/usr/share/nexusos/
  exit 0
fi
echo "fake nexusos \$*"
FAKEEOF
chmod +x "$FAKE"

INSTALL="$ROOT/packaging/linux/nexusos-install.sh"
bash "$INSTALL" install --appimage "$FAKE" >/dev/null
[ -x "$HOME/.local/share/nexusos/app/NexusOS.AppImage" ] || fail "AppImage not installed"
[ -x "$HOME/.local/bin/nexusos" ] || fail "launcher missing"
grep -q "Exec=$HOME/.local/bin/nexusos" "$HOME/.local/share/applications/io.github.amascaro08.NexusOS.desktop" || fail "desktop entry"
[ -f "$HOME/.local/share/icons/hicolor/256x256/apps/io.github.amascaro08.NexusOS.png" ] || fail "icon"
[ -f "$HOME/.local/share/nexusos/support/steam_shortcut.py" ] || fail "support files"

# Steam shortcut against a fake Steam profile (Steam not running in CI).
mkdir -p "$HOME/.local/share/Steam/userdata/42/config"
bash "$INSTALL" steam-shortcut add >/dev/null
bash "$INSTALL" steam-shortcut status | grep present >/dev/null || fail "shortcut not added"

# Session override with an existing user override that must be preserved.
printf '#!/bin/sh\ncat > /dev/null\n' >"$T/bin/gamescope"; chmod +x "$T/bin/gamescope"
export NEXUSOS_SESSION_CLIENT=ogui-steam
mkdir -p "$HOME/.config/gamescope-session-plus/sessions.d"
echo 'export CLIENTCMD="steam -gamepadui custom"' >"$HOME/.config/gamescope-session-plus/sessions.d/ogui-steam"
bash "$INSTALL" enable-session >/dev/null
OVR="$HOME/.config/gamescope-session-plus/sessions.d/ogui-steam"
grep -q nexusos-session-override "$OVR" || fail "override not written"
# Source it like gamescope-session-plus does and check the captured fallback.
( set -a; CLIENTCMD="steam -gamepadui system"; . "$OVR"; set +a
  [ "$CLIENTCMD" = "$HOME/.local/bin/nexusos-session" ] || fail "CLIENTCMD=$CLIENTCMD"
  [ "$NEXUSOS_FALLBACK_CMD" = "steam -gamepadui custom" ] || fail "fallback=$NEXUSOS_FALLBACK_CMD" )
status_out="$(bash "$INSTALL" session-status)"; case "$status_out" in *enabled*) ;; *) fail "status: $status_out" ;; esac

# Session wrapper: a crashing NexusOS falls back to Steam and enters safe mode after 3.
printf '#!/bin/sh\nexit 3\n' >"$T/bin/crashy"; chmod +x "$T/bin/crashy"
printf '#!/bin/sh\necho STEAM-STARTED\n' >"$T/bin/fake-steam"; chmod +x "$T/bin/fake-steam"
for i in 1 2 3; do
  out="$(NEXUSOS_BIN="$T/bin/crashy" NEXUSOS_FALLBACK_CMD="$T/bin/fake-steam" bash "$HOME/.local/bin/nexusos-session")"
  [ "$out" = "STEAM-STARTED" ] || fail "no fallback on crash $i"
done
[ -f "$HOME/.config/nexusos/session-safe-mode" ] || fail "safe mode not entered"
# A healthy run that requests Steam.
rm -f "$HOME/.config/nexusos/session-safe-mode"
printf '#!/bin/sh\necho steam > "$HOME/.local/state/nexusos/session-request"\n' >"$T/bin/ok"; chmod +x "$T/bin/ok"
out="$(NEXUSOS_BIN="$T/bin/ok" NEXUSOS_FALLBACK_CMD="$T/bin/fake-steam" bash "$HOME/.local/bin/nexusos-session")"
[ "$out" = "STEAM-STARTED" ] || fail "switch-to-steam request"

# Disable restores the user's previous override; uninstall --purge removes everything.
bash "$INSTALL" disable-session >/dev/null
grep -q 'steam -gamepadui custom' "$OVR" || fail "previous override not restored"
bash "$INSTALL" uninstall --purge >/dev/null
[ ! -e "$HOME/.local/bin/nexusos" ] || fail "launcher left behind"
[ ! -e "$HOME/.local/share/nexusos" ] || fail "data left behind"
python3 "$ROOT/packaging/linux/steam_shortcut.py" status | grep absent >/dev/null || fail "shortcut left behind"
echo "installer integration test: OK"
