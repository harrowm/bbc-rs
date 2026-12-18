#!/bin/sh
# Per-module line coverage must not fall below coverage-floors.txt ("path percent" per line).
# Usage: scripts/check_coverage.sh  (needs cargo-llvm-cov)
set -e
cd "$(dirname "$0")/.."
# Only the fast tests: instrumenting the ROM-driven game tests makes them very slow.
cargo llvm-cov --release --no-default-features --lib --test hardware --test api --summary-only --json --output-path target/cov.json
python3 - <<'PY'
import json, sys
data = json.load(open("target/cov.json"))["data"][0]["files"]
floors = {}
for line in open("coverage-floors.txt"):
    line = line.split("#")[0].strip()
    if line:
        path, pct = line.split()
        floors[path] = float(pct)
bad = 0
for f in data:
    name = f["filename"].split("/bbc-rs/")[-1]
    if name in floors:
        pct = f["summary"]["lines"]["percent"]
        if pct + 0.05 < floors[name]:
            print(f"FAIL {name}: {pct:.1f}% < floor {floors[name]}")
            bad = 1
sys.exit(bad)
PY
