#!/usr/bin/env bash
# NexusOS user-local installer for Bazzite and other Linux distributions.
#
# Nothing here needs root or touches /usr or /etc. Everything lives under XDG user
# directories and is removed by `uninstall`.
#
# Usage (from the AppImage):   ./NexusOS-vX.Y.Z-linux-x86_64.AppImage --install [options]
# Usage (standalone script):   bash nexusos-install.sh <command> [options]
#
# Commands:
#   install [--appimage PATH] [--steam]   Install (or update) NexusOS for this user.
#                                         Without --appimage, uses the AppImage this
#                                         script runs from, or downloads the latest release.
#   update                                Download and install the latest release.
#   uninstall [--purge]                   Remove NexusOS (--purge: also settings, logs,
#                                         caches and stored sign-in tokens).
#   steam-shortcut add|remove|status      Add NexusOS to Steam as a non-Steam game.
#   enable-session                        OPTIONAL: run NexusOS instead of Steam in Gaming
#                                         Mode (falls back to Steam on failure).
#   disable-session                       Restore the original Gaming Mode session.
#   session-status                        Show whether the NexusOS session is enabled.
#   steam-once                            Boot Gaming Mode into Steam on the next start only.
#   enable-rgb                            OPTIONAL, asks for your password: let NexusOS set
#                                         the ROG Ally joystick-ring colour (udev rule).
#   disable-rgb                           Remove that rule again.
#   enable-buttons                        PRIVILEGED (pkexec): let the desktop user read the
#                                         power/volume key devices, so the NexusOS Gaming
#                                         Mode session can handle them without Steam.
#   disable-buttons                       Remove that rule again.
#   enable-wifi-tuning                    PRIVILEGED (pkexec): install a helper that can only
#                                         switch Wi-Fi power saving on/off, and a polkit
#                                         rule so NexusOS can run it while streaming.
#   disable-wifi-tuning                   Remove the helper and rule again.
#   enable-network-buffers                PRIVILEGED (pkexec): let programs ask for network
#                                         receive buffers up to 4 MB (net.core.rmem_max), so
#                                         a stream's keyframe bursts are not dropped. Kept
#                                         across reboots in /etc/sysctl.d.
#   disable-network-buffers               Remove that setting again (back after a reboot).
set -euo pipefail

REPO="amascaro08/NexusOS"
ID="io.github.amascaro08.NexusOS"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG="${XDG_CONFIG_HOME:-$HOME/.config}"
BIN_DIR="$HOME/.local/bin"
APP_DIR="$DATA/nexusos/app"
APPIMAGE_DEST="$APP_DIR/NexusOS.AppImage"
SUPPORT_DIR="$DATA/nexusos/support"
LAUNCHER="$BIN_DIR/nexusos"
DESKTOP_FILE="$DATA/applications/$ID.desktop"
SESSION_DIR="$CONFIG/gamescope-session-plus/sessions.d"
SESSION_BACKUP_DIR="$CONFIG/nexusos/session-backup"
SELF_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

say() { printf '\033[1;32m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33mwarning:\033[0m %s\n' "$*" >&2; }
die() { printf '\033[1;31merror:\033[0m %s\n' "$*" >&2; exit 1; }

# NEXUSOS_ALLOW_ROOT is for the automated tests only (they run in root containers).
if [ "$(id -u)" -eq 0 ] && [ "${NEXUSOS_ALLOW_ROOT:-0}" != 1 ]; then
  die "run this as your normal user, not root"
fi

support_file() {
  # Bundled helper files: next to this script (AppImage or repo checkout), or the
  # installed support copy.
  for dir in "$SELF_DIR" "$SUPPORT_DIR"; do
    [ -f "$dir/$1" ] && { echo "$dir/$1"; return 0; }
  done
  return 1
}

download_latest() {
  local dest="$1" tmp api url sums name
  tmp="$(mktemp -d)"
  api="https://api.github.com/repos/$REPO/releases/latest"
  say "Looking up the latest NexusOS release"
  url="$(curl -fsSL "$api" | python3 -c '
import json, sys
assets = json.load(sys.stdin).get("assets", [])
for a in assets:
    if a["name"].endswith("-linux-x86_64.AppImage"):
        print(a["browser_download_url"]); break
')" || die "cannot reach GitHub releases"
  [ -n "$url" ] || die "the latest release has no AppImage"
  name="$(basename "$url")"
  sums="$(dirname "$url")/SHA256SUMS"
  say "Downloading $name"
  curl -fL --progress-bar -o "$tmp/$name" "$url"
  curl -fsSL -o "$tmp/SHA256SUMS" "$sums" || die "release has no SHA256SUMS; refusing to install"
  (cd "$tmp" && grep " $name\$" SHA256SUMS | sha256sum -c -) || die "checksum mismatch for $name"
  mv "$tmp/$name" "$dest"
  rm -rf "$tmp"
}

write_launcher() {
  mkdir -p "$BIN_DIR"
  {
    echo '#!/usr/bin/env bash'
    printf 'APPIMAGE=%q\n' "$APPIMAGE_DEST"
    printf 'RECOVERY=%q\n' "$SUPPORT_DIR/nexusos-recovery.py"
    cat <<'LAUNCHER_BODY'
# Keep one supervisor across exec-based updates; preserve the session wrapper's PID.
run_image() {
  if command -v fusermount3 >/dev/null 2>&1 || command -v fusermount >/dev/null 2>&1; then
    "$APPIMAGE" "$@"
  else
    "$APPIMAGE" --appimage-extract-and-run "$@"
  fi
}
exec_image() {
  if command -v fusermount3 >/dev/null 2>&1 || command -v fusermount >/dev/null 2>&1; then
    exec "$APPIMAGE" "$@"
  fi
  exec "$APPIMAGE" --appimage-extract-and-run "$@"
}
# Installer, diagnostic and help exits are not graphical startup failures.
case "${1:-}" in
  --install|--update|--uninstall|--steam-shortcut|--enable-*|--disable-*|--session-status|--steam-once|--diagnose|--help|--version|--smoke|--test-rgb|--configure-github-reporting|--display-refresh-guardian) exec_image "$@" ;;
esac
if [ "${NEXUSOS_LAUNCH_SUPERVISED:-0}" = 1 ]; then exec_image "$@"; fi
export NEXUSOS_LAUNCH_SUPERVISED=1
run_image "$@"
status=$?
if [ "$status" -ne 0 ] && [ -f "$RECOVERY" ]; then
  python3 "$RECOVERY" startup-failed
  recovered=$?
  if [ "$recovered" -eq 10 ]; then
    # At most one retry; an unhealthy previous copy still exits to Steam safely.
    run_image "$@"
    status=$?
  fi
fi
exit "$status"
LAUNCHER_BODY
  } >"$LAUNCHER"
  chmod +x "$LAUNCHER"
  {
    echo '#!/usr/bin/env bash'
    printf 'exec python3 %q "$@"\n' "$SUPPORT_DIR/nexusos-recovery.py"
  } >"$BIN_DIR/nexusos-recovery"
  chmod +x "$BIN_DIR/nexusos-recovery"
}

install_icons_and_desktop() {
  local tmp
  tmp="$(mktemp -d)"
  (cd "$tmp" && "$APPIMAGE_DEST" --appimage-extract 'usr/share/icons/*' >/dev/null 2>&1 \
     && "$APPIMAGE_DEST" --appimage-extract 'usr/share/nexusos/*' >/dev/null 2>&1) || true
  if [ -d "$tmp/squashfs-root/usr/share/icons" ]; then
    mkdir -p "$DATA/icons"
    cp -r "$tmp/squashfs-root/usr/share/icons/." "$DATA/icons/"
  fi
  mkdir -p "$SUPPORT_DIR"
  if [ -d "$tmp/squashfs-root/usr/share/nexusos" ]; then
    cp -r "$tmp/squashfs-root/usr/share/nexusos/." "$SUPPORT_DIR/"
  else
    for f in steam_shortcut.py nexusos-session nexusos-install.sh nexusos-recovery.py; do
      [ -f "$SELF_DIR/$f" ] && cp "$SELF_DIR/$f" "$SUPPORT_DIR/"
    done
  fi
  chmod +x "$SUPPORT_DIR"/nexusos-session "$SUPPORT_DIR"/nexusos-install.sh 2>/dev/null || true
  rm -rf "$tmp"
  mkdir -p "$(dirname "$DESKTOP_FILE")"
  cat >"$DESKTOP_FILE" <<EOF
[Desktop Entry]
Type=Application
Name=NexusOS
GenericName=Xbox gaming shell
Comment=Xbox Cloud Gaming and Remote Play for Linux handhelds
Exec=$LAUNCHER
Icon=$ID
Terminal=false
Categories=Game;
StartupWMClass=$ID
EOF
  command -v update-desktop-database >/dev/null && update-desktop-database "$DATA/applications" || true
  command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$DATA/icons/hicolor" || true
}

cmd_install() {
  local source="" steam=0 recovery="" extract="" downloaded=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --appimage) source="$2"; shift 2 ;;
      --steam) steam=1; shift ;;
      *) die "unknown option $1" ;;
    esac
  done
  [ -z "$source" ] && [ -n "${APPIMAGE:-}" ] && source="$APPIMAGE"
  mkdir -p "$APP_DIR"
  if [ -z "$source" ]; then
    downloaded="$(mktemp "$APP_DIR/.download-XXXXXX")"
    download_latest "$downloaded"
    chmod +x "$downloaded"
    source="$downloaded"
  fi
  [ -f "$source" ] || die "$source not found"
  source="$(readlink -f "$source")" || die "cannot resolve the AppImage path"
  recovery="$(support_file nexusos-recovery.py || true)"
  if [ -z "$recovery" ]; then
    # Standalone installer: obtain the helper from the selected verified AppImage.
    extract="$(mktemp -d)"
    if ! (cd "$extract" && "$source" --appimage-extract 'usr/share/nexusos/nexusos-recovery.py' >/dev/null 2>&1); then
      rm -rf "$extract"
      die "selected AppImage has no recovery helper; use its bundled installer for legacy builds"
    fi
    recovery="$extract/squashfs-root/usr/share/nexusos/nexusos-recovery.py"
  fi
  [ -f "$recovery" ] || die "recovery helper missing; current AppImage preserved"
  [ "$(python3 "$recovery" api-version)" = 1 ] || die "unsupported recovery helper version"
  if ! python3 "$recovery" install "$source"; then
    [ -n "$extract" ] && rm -rf "$extract"
    [ -n "$downloaded" ] && rm -f "$downloaded"
    die "installation failed; current/previous copies remain available"
  fi
  install_icons_and_desktop
  # Keep recovery available even if extraction of ancillary icons failed.
  if ! [ "$recovery" -ef "$SUPPORT_DIR/nexusos-recovery.py" ]; then
    install -m 0644 "$recovery" "$SUPPORT_DIR/nexusos-recovery.py"
  fi
  write_launcher
  [ -n "$extract" ] && rm -rf "$extract"
  [ -n "$downloaded" ] && rm -f "$downloaded"
  say "NexusOS installed. Launch it from your application menu or run: $LAUNCHER"
  case ":$PATH:" in *":$BIN_DIR:"*) ;; *) warn "$BIN_DIR is not on your PATH" ;; esac
  if [ "$steam" -eq 1 ]; then cmd_steam_shortcut add
  else echo "Tip: add NexusOS to Steam Gaming Mode with:  $LAUNCHER --install --steam"; fi
}

cmd_update() {
  APPIMAGE="" cmd_install
}

cmd_steam_shortcut() {
  local action="${1:-add}" helper
  helper="$(support_file steam_shortcut.py)" || die "steam_shortcut.py not found; reinstall NexusOS"
  case "$action" in
    add) python3 "$helper" add --exe "$LAUNCHER" --icon "$DATA/icons/hicolor/256x256/apps/$ID.png" ;;
    remove|status) python3 "$helper" "$action" ;;
    *) die "steam-shortcut add|remove|status" ;;
  esac
  if [ "$action" = add ]; then
    echo "In Gaming Mode keep Steam Input enabled for NexusOS (the default). Steam keeps the"
    echo "Command Center and Armoury Crate buttons there; open the NexusOS guide with View + Menu."
  fi
}

# The Gaming Mode client name: Bazzite handheld images use "ogui-steam" (older: "steam").
session_client() {
  local conf session
  if [ -n "${NEXUSOS_SESSION_CLIENT:-}" ]; then
    echo "$NEXUSOS_SESSION_CLIENT"
    return 0
  fi
  for conf in /etc/sddm.conf.d/zz-holo-autologin.conf /usr/lib/sddm/sddm.conf.d/holo.conf /etc/sddm.conf.d/*.conf; do
    [ -f "$conf" ] || continue
    session="$(sed -n 's/^Session=gamescope-session-\(.*\)\.desktop$/\1/p' "$conf" | head -n1)"
    if [ -n "$session" ]; then
      echo "$session"
      return 0
    fi
  done
  for c in ogui-steam steam; do
    [ -f "/usr/share/gamescope-session-plus/sessions.d/$c" ] && { echo "$c"; return 0; }
  done
  return 1
}

session_marker='# nexusos-session-override'

cmd_enable_session() {
  local client file helper
  command -v gamescope >/dev/null 2>&1 || die "gamescope is not installed; the NexusOS session needs Bazzite's Gaming Mode"
  client="$(session_client)" || die "no gamescope-session-plus Gaming Mode session found (is this a Bazzite handheld/deck image?)"
  [ -x "$LAUNCHER" ] || die "install NexusOS first"
  helper="$(support_file nexusos-session)" || die "nexusos-session not found; reinstall NexusOS"
  install -m 0755 "$helper" "$BIN_DIR/nexusos-session"
  file="$SESSION_DIR/$client"
  mkdir -p "$SESSION_DIR" "$SESSION_BACKUP_DIR"
  if [ -f "$file" ] && ! grep -q "$session_marker" "$file"; then
    cp "$file" "$SESSION_BACKUP_DIR/$client"
    say "Backed up your existing $file"
  fi
  cat >"$file" <<EOF
#!/usr/bin/bash
$session_marker
# Written by \`nexusos-install enable-session\`. Remove with \`nexusos-install disable-session\`.
# gamescope-session-plus sources this after the system session file, so CLIENTCMD is the
# Steam command Bazzite configured; keep it as NexusOS's fallback.
if [ -f "$SESSION_BACKUP_DIR/$client" ]; then
  . "$SESSION_BACKUP_DIR/$client"
fi
export NEXUSOS_FALLBACK_CMD="\${CLIENTCMD:-steam -gamepadui -steamos3 -steampal -steamdeck}"
export CLIENTCMD="$BIN_DIR/nexusos-session"
EOF
  chmod +x "$file"
  rm -f "$CONFIG/nexusos/session-safe-mode"
  say "NexusOS will start instead of Steam the next time Gaming Mode starts (session: $client)."
  cat <<EOF
Recovery:
  * NexusOS's guide offers "Switch to Steam" and "Switch to Desktop".
  * If NexusOS fails three times in a row, Gaming Mode falls back to Steam automatically.
  * To undo at any time:  nexusos-install disable-session   (or delete $file)
  * From a TTY (Ctrl+Alt+F3):  rm "$file"
EOF
}

cmd_disable_session() {
  local client file
  client="$(session_client)" || client="ogui-steam"
  file="$SESSION_DIR/$client"
  if [ -f "$file" ] && grep -q "$session_marker" "$file"; then
    rm -f "$file"
    if [ -f "$SESSION_BACKUP_DIR/$client" ]; then
      mv "$SESSION_BACKUP_DIR/$client" "$file"
      say "Restored your previous $file"
    fi
    say "Gaming Mode will start Steam again."
  else
    say "The NexusOS session is not enabled."
  fi
  rm -f "$BIN_DIR/nexusos-session" "$CONFIG/nexusos/session-safe-mode"
}

cmd_session_status() {
  local client
  client="$(session_client)" || { echo "no Gaming Mode session on this system"; return 0; }
  if [ -f "$SESSION_DIR/$client" ] && grep -q "$session_marker" "$SESSION_DIR/$client"; then
    echo "NexusOS session: enabled (client $client)"
    if [ -f "$CONFIG/nexusos/session-safe-mode" ]; then
      echo "  safe mode active: NexusOS failed repeatedly; Steam is used. Re-run enable-session to retry."
    fi
  else
    echo "NexusOS session: disabled (Gaming Mode starts Steam)"
  fi
}

RGB_RULE=/etc/udev/rules.d/99-nexusos-ally-led.rules

cmd_enable_rgb() {
  local led found=0
  for led in /sys/class/leds/*:rgb:joystick_rings; do
    [ -e "$led" ] && found=1
  done
  [ "$found" -eq 1 ] || die "no ROG Ally joystick-ring LED found (/sys/class/leds/*:rgb:joystick_rings)"
  command -v pkexec >/dev/null 2>&1 || die "pkexec is not available; see integrations/rog-ally/README.md"
  say "Installing $RGB_RULE (you will be asked for your password)"
  # The rule gives the 'wheel' group (the Bazzite desktop user) write access to the LED's
  # colour and brightness. It changes nothing else and is removed by disable-rgb.
  pkexec /bin/sh -c "cat > '$RGB_RULE' <<'RULE'
# Installed by nexusos-install enable-rgb: lets the desktop user set the ROG Ally
# joystick-ring colour. Remove with: nexusos --disable-rgb
ACTION==\"add|change\", SUBSYSTEM==\"leds\", KERNEL==\"*:rgb:joystick_rings\", RUN+=\"/usr/bin/chgrp wheel /sys%p/multi_intensity /sys%p/brightness\", RUN+=\"/usr/bin/chmod g+w /sys%p/multi_intensity /sys%p/brightness\"
# The Ally's HID lighting interface (colour is set there on current kernels).
ACTION==\"add|change\", SUBSYSTEM==\"hidraw\", ATTRS{idVendor}==\"0b05\", ATTRS{idProduct}==\"1abe|1b4c\", GROUP=\"wheel\", MODE=\"0660\"
RULE
udevadm control --reload && udevadm trigger --subsystem-match=leds --action=change && udevadm trigger --subsystem-match=hidraw --action=change" \
    || die "cancelled or failed"
  say "Done. Restart NexusOS, then pick a mode in Settings › Lighting."
}

BUTTONS_RULE=/etc/udev/rules.d/99-nexusos-buttons.rules
BUTTON_NAMES='Power Button|Sleep Button|InputPlumber Keyboard'
# The same names as a quoted shell case pattern.
BUTTON_CASE='"Power Button"|"Sleep Button"|"InputPlumber Keyboard"'

cmd_enable_buttons() {
  command -v pkexec >/dev/null 2>&1 || die "pkexec is not available"
  say "Installing $BUTTONS_RULE (you will be asked for your password)"
  # Read access for the 'wheel' group (the Bazzite desktop user) to the devices that carry
  # the handheld's power, sleep and volume keys, so the NexusOS Gaming Mode session can act
  # on them when Steam isn't running. External keyboards are not included. The rule takes
  # effect on the next boot; the matching nodes are also adjusted right away (no udev
  # re-trigger, which would make InputPlumber re-create its devices).
  local script
  script=$(cat <<SCRIPT
set -e
cat > '$BUTTONS_RULE' <<'RULE'
# Installed by nexusos-install enable-buttons: lets the NexusOS Gaming Mode session see
# power/volume key presses. Remove with: nexusos --disable-buttons
ACTION=="add|change", SUBSYSTEM=="input", KERNEL=="event*", ATTRS{name}=="$BUTTON_NAMES", GROUP="wheel", MODE="0640"
RULE
udevadm control --reload
for d in /sys/class/input/event*; do
  n=\$(cat "\$d/device/name" 2>/dev/null || true)
  case "\$n" in
    $BUTTON_CASE) chgrp wheel "/dev/input/\${d##*/}" && chmod g+r "/dev/input/\${d##*/}" || true ;;
  esac
done
SCRIPT
)
  pkexec /bin/sh -c "$script" || die "cancelled or failed"
  say "Done. Restart NexusOS."
}

cmd_disable_buttons() {
  if [ -f "$BUTTONS_RULE" ]; then
    pkexec /bin/sh -c "rm -f '$BUTTONS_RULE' && udevadm control --reload" || die "cancelled or failed"
    say "Removed $BUTTONS_RULE (takes full effect after a reboot)."
  else
    say "The buttons rule is not installed."
  fi
}

WIFI_HELPER=/usr/local/libexec/nexusos-wifi-powersave
WIFI_RULE=/etc/polkit-1/rules.d/49-nexusos-wifi.rules

cmd_enable_wifi_tuning() {
  command -v pkexec >/dev/null 2>&1 || die "pkexec is not available"
  command -v iw >/dev/null 2>&1 || [ -x /usr/sbin/iw ] || die "iw is not installed"
  say "Installing $WIFI_HELPER and $WIFI_RULE (you will be asked for your password)"
  # The helper accepts exactly "on" or "off" and only runs `iw dev <wifi> set power_save`.
  # The polkit rule lets a local, active member of 'wheel' run that one program through
  # pkexec without a password; nothing else is allowed.
  local script
  script=$(cat <<SCRIPT
set -e
mkdir -p "\$(dirname '$WIFI_HELPER')"
cat > '$WIFI_HELPER' <<'HELPER'
#!/bin/sh
# Installed by nexusos-install enable-wifi-tuning. Remove with: nexusos --disable-wifi-tuning
PATH=/usr/sbin:/usr/bin:/sbin:/bin
case "\$1" in on|off) ;; *) echo "usage: \$0 on|off" >&2; exit 2 ;; esac
status=0
for d in /sys/class/net/*; do
  [ -d "\$d/wireless" ] || continue
  iw dev "\${d##*/}" set power_save "\$1" || status=1
done
exit \$status
HELPER
chown root:root '$WIFI_HELPER'
chmod 0755 '$WIFI_HELPER'
mkdir -p "\$(dirname '$WIFI_RULE')"
cat > '$WIFI_RULE' <<'RULE'
// Installed by nexusos-install enable-wifi-tuning: lets NexusOS switch Wi-Fi power
// saving off while streaming. Remove with: nexusos --disable-wifi-tuning
polkit.addRule(function(action, subject) {
  if (action.id == "org.freedesktop.policykit.exec" &&
      (action.lookup("program") == "$WIFI_HELPER" ||
       action.lookup("program") == "/var/usrlocal/libexec/nexusos-wifi-powersave") &&
      subject.isInGroup("wheel") && subject.local && subject.active) {
    return polkit.Result.YES;
  }
});
RULE
chmod 0644 '$WIFI_RULE'
SCRIPT
)
  pkexec /bin/sh -c "$script" || die "cancelled or failed"
  say "Done. NexusOS now turns Wi-Fi power saving off while you stream."
}

cmd_disable_wifi_tuning() {
  if [ -e "$WIFI_HELPER" ] || [ -e "$WIFI_RULE" ]; then
    pkexec /bin/sh -c "rm -f '$WIFI_HELPER' '$WIFI_RULE'" || die "cancelled or failed"
    say "Removed the Wi-Fi tuning helper and rule."
  else
    say "Wi-Fi tuning is not installed."
  fi
}

NET_CONF=/etc/sysctl.d/99-nexusos-network.conf
NET_RMEM_MAX=4194304

cmd_enable_network_buffers() {
  command -v pkexec >/dev/null 2>&1 || die "pkexec is not available"
  say "Writing $NET_CONF (you will be asked for your password)"
  # Only raises the ceiling a program may ask for; the default size every other
  # socket gets is left alone.
  local script
  script=$(cat <<SCRIPT
set -e
mkdir -p "\$(dirname '$NET_CONF')"
cat > '$NET_CONF' <<'CONF'
# Installed by nexusos-install enable-network-buffers. Remove with: nexusos --disable-network-buffers
# Lets NexusOS give its stream sockets room for a whole keyframe burst.
net.core.rmem_max = $NET_RMEM_MAX
CONF
chmod 0644 '$NET_CONF'
current=\$(cat /proc/sys/net/core/rmem_max)
if [ "\$current" -lt $NET_RMEM_MAX ]; then
  sysctl -q -w net.core.rmem_max=$NET_RMEM_MAX
fi
SCRIPT
)
  pkexec /bin/sh -c "$script" || die "cancelled or failed"
  say "Done. Streams started from now on get a 4 MB network receive buffer."
}

cmd_disable_network_buffers() {
  if [ -e "$NET_CONF" ]; then
    pkexec /bin/sh -c "rm -f '$NET_CONF'" || die "cancelled or failed"
    say "Removed $NET_CONF; the system's own limit returns after a reboot."
  else
    say "The network buffer setting is not installed."
  fi
}

cmd_disable_rgb() {
  [ -f "$RGB_RULE" ] || { say "RGB rule not installed."; return 0; }
  pkexec /bin/sh -c "rm -f '$RGB_RULE' && udevadm control --reload" || die "cancelled or failed"
  say "Removed $RGB_RULE (takes full effect after a reboot)."
}

cmd_uninstall() {
  local purge=0
  [ "${1:-}" = "--purge" ] && purge=1
  cmd_disable_session || true
  if [ -f "$(support_file steam_shortcut.py 2>/dev/null || echo /nonexistent)" ]; then
    python3 "$(support_file steam_shortcut.py)" remove || warn "could not remove the Steam shortcut (is Steam running?)"
  fi
  rm -f "$LAUNCHER" "$DESKTOP_FILE" "$BIN_DIR/nexusos-session" "$BIN_DIR/nexusos-recovery"
  find "$DATA/icons/hicolor" -name "$ID.png" -delete 2>/dev/null || true
  rm -rf "$DATA/nexusos/app" "$SUPPORT_DIR"
  if [ "$purge" -eq 1 ]; then
    rm -rf "$CONFIG/nexusos" "$DATA/nexusos" "${XDG_STATE_HOME:-$HOME/.local/state}/nexusos" \
      "${XDG_CACHE_HOME:-$HOME/.cache}/nexusos"
    if command -v secret-tool >/dev/null 2>&1; then
      secret-tool clear service nexusos 2>/dev/null || true
    fi
    say "Removed NexusOS, its settings, logs, caches and stored sign-in."
  else
    say "Removed NexusOS. Settings and sign-in were kept (use --purge to remove them)."
  fi
}

main() {
  local cmd="${1:-install}"
  [ $# -gt 0 ] && shift
  case "$cmd" in
    install|--install) cmd_install "$@" ;;
    update|--update) cmd_update ;;
    uninstall|--uninstall) cmd_uninstall "$@" ;;
    steam-shortcut|--steam-shortcut) cmd_steam_shortcut "$@" ;;
    enable-session|--enable-session) cmd_enable_session ;;
    enable-buttons|--enable-buttons|enable-power-button|--enable-power-button) cmd_enable_buttons ;;
    disable-buttons|--disable-buttons|disable-power-button|--disable-power-button) cmd_disable_buttons ;;
    enable-wifi-tuning|--enable-wifi-tuning) cmd_enable_wifi_tuning ;;
    disable-wifi-tuning|--disable-wifi-tuning) cmd_disable_wifi_tuning ;;
    enable-network-buffers|--enable-network-buffers) cmd_enable_network_buffers ;;
    disable-network-buffers|--disable-network-buffers) cmd_disable_network_buffers ;;
    disable-session|--disable-session) cmd_disable_session ;;
    session-status|--session-status) cmd_session_status ;;
    enable-rgb|--enable-rgb) cmd_enable_rgb ;;
    disable-rgb|--disable-rgb) cmd_disable_rgb ;;
    steam-once|--steam-once) mkdir -p "$CONFIG/nexusos" && touch "$CONFIG/nexusos/boot-steam-once" && say "Next Gaming Mode start uses Steam." ;;
    -h|--help|help) sed -n '2,33p' "${BASH_SOURCE[0]}" ;;
    *) die "unknown command $cmd (try --help)" ;;
  esac
}

main "$@"
