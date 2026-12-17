#!/usr/bin/env bash
# UI tests in demo mode on an iPhone and an iPad simulator.
#
#   ios/scripts/ui-tests.sh            (from the repo root, after build-rust.sh and
#                                       xcodegen generate)
set -uo pipefail
cd "$(dirname "$0")/.."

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

status=0
run() { # pattern name
  local udid
  udid=$(pick "$1")
  if [ -z "$udid" ]; then echo "No simulator matching $1"; status=1; return; fi
  echo "== UI tests on $2 ($udid)"
  xcodebuild test -project NexusOS.xcodeproj -scheme NexusOS \
    -destination "id=$udid" -derivedDataPath build/uitest \
    -resultBundlePath "build/uitest-$2.xcresult" \
    CODE_SIGNING_ALLOWED=NO > "uitest-$2.log" 2>&1
  local rc=$?
  grep -E "Test Case|error:|XCTAssert|failed|passed|Neon|Hollow|Pocket" "uitest-$2.log" | grep -v "^\s*$" | head -80
  tail -n 5 "uitest-$2.log"
  if [ $rc -ne 0 ]; then
    status=1
    # The tree of the screen when a page didn't open, for diagnosis.
    grep -n -A60 "Attributes: Application" "uitest-$2.log" | head -150
  fi
}

run '^iPhone 1[6-9] Pro$|^iPhone 2[0-9] Pro$' iphone
run '^iPad Pro .*1[13]' ipad
exit $status
