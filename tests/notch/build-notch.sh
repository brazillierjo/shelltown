#!/bin/zsh
# Builds three variants of the notch helper for the tests, outside the bundle (build/notch-dev, ignored by git):
#   notch-final       like the product: full filter, IOHID witness required
#   notch-test        SHELLTOWN_TEST_INPUT: filter off, accepts a synthetic click (never shipped)
#   notch-nowitness   filter on except the IOHID witness: proves the filter itself rejects a synthetic click
set -euo pipefail
ROOT=${0:A:h:h:h}
OUT="$ROOT/build/notch-dev"
mkdir -p "$OUT"
SRC=("$ROOT"/native/Notch/*.swift)
FLAGS=(-O -swift-version 5 -target arm64-apple-macos14.0)
swiftc "${FLAGS[@]}" "${SRC[@]}" -o "$OUT/notch-final"
swiftc "${FLAGS[@]}" -D SHELLTOWN_TEST_BUILD -D SHELLTOWN_TEST_INPUT "${SRC[@]}" -o "$OUT/notch-test"
swiftc "${FLAGS[@]}" -D SHELLTOWN_TEST_BUILD -D SHELLTOWN_TEST_NOWITNESS "${SRC[@]}" -o "$OUT/notch-nowitness"
for b in notch-final notch-test notch-nowitness; do codesign --force --sign - --options runtime --identifier "app.shelltown.mac.notch.$b" "$OUT/$b" 2>/dev/null; done
print "variantes : $OUT/{notch-final,notch-test,notch-nowitness}"
