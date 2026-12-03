#!/usr/bin/env bash
# Lists every Rust dependency of the release binary with its declared licence.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo metadata --locked --format-version 1 --filter-platform x86_64-unknown-linux-gnu \
  | python3 -c '
import json, sys
meta = json.load(sys.stdin)
rows = sorted((p["name"], p["version"], p.get("license") or "UNKNOWN", p.get("repository") or "")
              for p in meta["packages"] if p["id"] not in set(meta["workspace_members"]))
print("Rust dependencies of NexusOS (name version licence repository)\n")
for r in rows:
    print("  ".join(r))
'
