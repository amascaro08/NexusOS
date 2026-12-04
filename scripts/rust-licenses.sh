#!/usr/bin/env bash
# Lists locked workspace Rust dependencies and vendored native component licences.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo metadata --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu \
  | python3 -c '
import json, sys
from pathlib import Path
meta = json.load(sys.stdin)
rows = sorted((p["name"], p["version"], p.get("license") or "UNKNOWN", p.get("repository") or "")
              for p in meta["packages"] if p["id"] not in set(meta["workspace_members"]))
print("Rust dependencies of NexusOS (name version licence repository)\n")
for r in rows:
    print("  ".join(r))
native = Path("vendor/moonlight-common-c/NEXUSOS_VENDOR.json")
if native.exists():
    versions = json.loads(native.read_text())["commits"]
    print("\nVendored native PC-streaming components (see packaged full notices):")
    for name, key, license in [("moonlight-common-c", "core", "GPL-3.0"), ("moonlight-enet", "enet", "MIT"), ("nanors", "nanors", "MIT")]:
        print("  ".join((name, versions[key], license)))

'
