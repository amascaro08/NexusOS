#!/usr/bin/env bash
# UI tests in demo mode on an iPhone simulator (iPad off for now, see below).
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
  # Boot first and wait: a cold simulator often makes the test runner time out
  # before any test starts ("Timed out waiting for AX loaded notification").
  xcrun simctl boot "$udid" 2>/dev/null || true
  xcrun simctl bootstatus "$udid" -b > /dev/null 2>&1 || true
  sleep 20
  local rc attempt
  for attempt in 1 2; do
    rm -rf "build/uitest-$2.xcresult"
    xcodebuild test -project NexusOS.xcodeproj -scheme NexusOS \
      -destination "id=$udid" -derivedDataPath build/uitest \
      -resultBundlePath "build/uitest-$2.xcresult" \
      CODE_SIGNING_ALLOWED=NO > "uitest-$2.log" 2>&1
    rc=$?
    # Retry once only when the runner never got going (no test ran).
    if [ $rc -ne 0 ] && ! grep -q "Test Case" "uitest-$2.log"; then
      echo "   test runner didn't start (attempt $attempt):"
      grep -E "encountered an error|crashed" "uitest-$2.log" | head -3
      [ $attempt -eq 1 ] && { xcrun simctl shutdown "$udid" 2>/dev/null; xcrun simctl boot "$udid" 2>/dev/null; xcrun simctl bootstatus "$udid" -b > /dev/null 2>&1; sleep 30; continue; }
    fi
    break
  done
  grep -E "Test Case|error:|XCTAssert|RESULT" "uitest-$2.log" | grep -v "^\s*$" | head -80
  tail -n 5 "uitest-$2.log"
  if [ $rc -ne 0 ]; then
    status=1
    # The tree of the screen when a page didn't open, for diagnosis.
    grep -n -A140 "Attributes: Application" "uitest-$2.log" | head -300
  fi
}

# iPad skipped for now: its simulator takes ~25 minutes to start on CI.
# run '^iPad Pro .*1[13]' ipad
run '^iPhone 1[6-9] Pro$|^iPhone 2[0-9] Pro$' iphone
exit $status
