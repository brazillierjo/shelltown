#!/bin/zsh
# Rust binaries for the notch tests, in build/notch-dev/rust (ignored by git), ad-hoc signed with the test engine identifier.
#   engine-harness   minimal engine (decisions module) with the same checks as the engine
#   engine-real      the real engine (test build) with the decisions module wired in
#   fake-engine      hostile fake engine (modes of fake_engine.rs), signed with the real test engine's identifier
#   hook-test        hook with --socket (test-tools), judges an engine whose identifier is app.shelltown.mac.engine.test
#   hook-final       hook like the product: no --socket, no test identifiers
set -euo pipefail
ROOT=${0:A:h:h:h}
OUT="$ROOT/build/notch-dev/rust"
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
export CARGO_TARGET_DIR="$ROOT/build/cargo-target-notch"
mkdir -p "$OUT"
cd "$ROOT/engine"
cargo build --offline --locked -p shelltown-engine --features test-tools --examples 2>&1 | tail -1
cp "$CARGO_TARGET_DIR/debug/examples/decisions_harness" "$OUT/engine-harness"
cp "$CARGO_TARGET_DIR/debug/examples/fake_engine" "$OUT/fake-engine"
SHELLTOWN_ENGINE_ID=app.shelltown.mac.engine.test SHELLTOWN_DATA_DIR_NAME="Shelltown Test" cargo build --offline --locked -p shelltown-hook --features test-tools 2>&1 | tail -1
cp "$CARGO_TARGET_DIR/debug/shelltown-hook" "$OUT/hook-test"
env -u SHELLTOWN_ENGINE_ID -u SHELLTOWN_DATA_DIR_NAME cargo build --offline --locked -p shelltown-hook 2>&1 | tail -1
touch "$ROOT/engine/shelltown-hook/src/main.rs"
SHELLTOWN_ENGINE_ID=app.shelltown.mac.engine cargo build --offline --locked -p shelltown-hook 2>&1 | tail -1
cp "$CARGO_TARGET_DIR/debug/shelltown-hook" "$OUT/hook-final"
cargo build --offline --locked -p shelltown-engine --features test-tools 2>&1 | tail -1
cp "$CARGO_TARGET_DIR/debug/shelltown-engine" "$OUT/engine-real"
for b in engine-harness fake-engine engine-real; do codesign --force --sign - --identifier app.shelltown.mac.engine.test "$OUT/$b" 2>/dev/null; done
codesign --force --sign - --identifier app.shelltown.mac.hook.test "$OUT/hook-test" 2>/dev/null
codesign --force --sign - --identifier app.shelltown.mac.hook "$OUT/hook-final" 2>/dev/null
print "binaires : $OUT"
