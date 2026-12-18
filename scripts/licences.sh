#!/bin/sh
set -e
cd "$(dirname "$0")/.."
cargo metadata --locked --format-version 1 | python3 -c '
import json, sys, re
m = json.load(sys.stdin)
ws = set(m["workspace_members"])
deps = sorted((p for p in m["packages"] if p["id"] not in ws), key=lambda p: p["name"].lower())
lines = []
for p in deps:
    lic = p.get("license") or "—"
    lines.append("| " + p["name"] + " | " + p["version"] + " | " + lic + " |")
print("| Package | Version | License |")
print("|---|---|---|")
print("\n".join(lines))
print(f"\nTotal: {len(deps)} packages", file=sys.stderr)
'
