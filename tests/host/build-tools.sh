#!/bin/zsh
# Builds what tests/host/e2e.py needs: the driver, the fake engine, the recorder and the drag source.
set -euo pipefail
ROOT=${0:A:h:h:h}
OUT="$ROOT/build/test-tools"
mkdir -p "$OUT"
SWIFT=(swiftc -O -swift-version 5 -target arm64-apple-macos14.0)
"${SWIFT[@]}" "$ROOT/tools/driver/drive.swift" -o "$OUT/drive.new"
mv "$OUT/drive.new" "$ROOT/build/drive"
"${SWIFT[@]}" "$ROOT/tests/host/fake_engine.swift" -o "$OUT/fake-engine"
"${SWIFT[@]}" "$ROOT/tests/host/flashwatch.swift" -o "$OUT/flashwatch"
"${SWIFT[@]}" "$ROOT/tests/host/dragsource.swift" -o "$OUT/dragsource"
print -- "tools ready in $OUT"
