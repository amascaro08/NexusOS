#!/usr/bin/env bash
# Screenshots of every screen in demo mode (made-up data, no account), on an iPhone
# and an iPad simulator. Used by CI so the design can be checked without a device.
#
#   ios/scripts/screenshots.sh path/to/NexusOS.app out-dir
set -uo pipefail

app=$1
out=$2
bundle=com.nexusos.ios
mkdir -p "$out"

# The newest simulator whose name matches a pattern.
pick() {
  xcrun simctl list devices available -j | python3 -c '
import json, re, sys
want = sys.argv[1]
best = None
for runtime, devices in json.load(sys.stdin)["devices"].items():
    if "iOS" not in runtime:
        continue
    version = tuple(int(x) for x in re.findall(r"\d+", runtime.split("iOS")[-1]))
    for d in devices:
        if re.match(want, d["name"]) and (best is None or version > best[0]):
            best = (version, d["udid"])
print(best[1] if best else "")' "$1"
}

shoot() { # udid prefix name [args...]
  local udid=$1 prefix=$2 name=$3
  shift 3
  xcrun simctl terminate "$udid" "$bundle" >/dev/null 2>&1
  xcrun simctl launch "$udid" "$bundle" -demo YES "$@" >/dev/null
  sleep 7
  xcrun simctl io "$udid" screenshot "$out/$prefix-$name.png" >/dev/null || return
  echo "  $prefix-$name"
  # A small JPEG copy in the log, for reviewers who can't download artifacts.
  sips -s format jpeg -s formatOptions 55 -Z 1100 "$out/$prefix-$name.png" --out "/tmp/$prefix-$name.jpg" >/dev/null 2>&1 || return
  echo "SHOT-BEGIN $prefix-$name"
  base64 -i "/tmp/$prefix-$name.jpg" | fold -w 4000
  echo "SHOT-END $prefix-$name"
}

run_device() { # pattern prefix
  local udid
  udid=$(pick "$1")
  if [ -z "$udid" ]; then echo "No simulator matching $1"; return; fi
  echo "== $2 ($udid)"
  xcrun simctl boot "$udid" 2>/dev/null
  xcrun simctl bootstatus "$udid" -b >/dev/null
  xcrun simctl ui "$udid" appearance dark
  xcrun simctl status_bar "$udid" override --time 9:41 --batteryState charged --batteryLevel 100 \
    --wifiBars 3 --cellularBars 4 >/dev/null 2>&1
  xcrun simctl install "$udid" "$app"

  shoot "$udid" "$2" 00-splash -demoScreen splash
  shoot "$udid" "$2" 01-signin -demoScreen signin
  shoot "$udid" "$2" 02-home -demoTab home
  shoot "$udid" "$2" 02b-home-controller -demoTab home -demoPad YES
  shoot "$udid" "$2" 03-cloud -demoTab cloud
  shoot "$udid" "$2" 03b-cloud-controller -demoTab cloud -demoPad YES
  shoot "$udid" "$2" 04-xbox -demoTab xbox
  shoot "$udid" "$2" 05-social -demoTab social
  shoot "$udid" "$2" 06-search -demoTab search
  shoot "$udid" "$2" 07-detail -demoScreen detail
  shoot "$udid" "$2" 07b-console-game -demoScreen consolegame
  shoot "$udid" "$2" 08-settings -demoScreen settings
  shoot "$udid" "$2" 09-connecting -demoScreen connecting
  shoot "$udid" "$2" 10-stream -demoScreen stream
  shoot "$udid" "$2" 11-menu -demoScreen menu
  xcrun simctl shutdown "$udid"
}

run_device '^iPhone 1[6-9] Pro$|^iPhone 2[0-9] Pro$' iphone
run_device '^iPad Pro .*1[13]' ipad
ls -la "$out"

