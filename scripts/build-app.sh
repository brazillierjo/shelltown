#!/bin/zsh
# Builds Shelltown.app: web, then helper, engine, hook and MCP helper in pinning order, then host, assembly, signing, checks.
#
#   scripts/build-app.sh final   build to ship: no dev-ws, no test command, inspection forbidden
#   scripts/build-app.sh test    test build: SHELLTOWN_TEST_BUILD, dev-ws, web probes, .test identifiers. Never shipped.
#
# Variables: SHELLTOWN_SKIP_ENGINE=1 to skip building the engine (it is then missing from the bundle, with a warning).
#            SHELLTOWN_SIGNING_FILE to read the identity from somewhere other than .signing.local (/dev/null: ad hoc signature).
# Output: build/<final|test>/<name>.app. The name and identifiers come from shared/product.json.
#         build/<final|test>/dSYMs/: the debug symbols of each binary, kept out of the app.
#
# What the engine must read at compile time, in the final build:
#   SHELLTOWN_PIN_NOTCH_CDHASH    cdhash of the helper, for shelltown-engine
#   SHELLTOWN_PIN_ENGINE_CDHASH   cdhash of the engine, for shelltown-hook and shelltown-mcp
#   SHELLTOWN_MCP_ID              identifier the engine requires of the MCP helper that connects to it
set -euo pipefail

MODE=${1:-}
if [[ $MODE != final && $MODE != test ]]; then
  print -u2 "usage: scripts/build-app.sh <final|test>"
  exit 2
fi

ROOT=${0:A:h:h}
# Outputs go in build.noindex, which Spotlight does not index; build is a link to it (only the installed app shows up).
if [[ ! -e "$ROOT/build" ]]; then mkdir -p "$ROOT/build.noindex" && ln -s build.noindex "$ROOT/build"; fi
OUT="$ROOT/build/$MODE"
HOST_SRC="$ROOT/native/Host"
NOTCH_SRC="$ROOT/native/Notch"
SHARED_SRC="$ROOT/native/Shared"
ENGINE_SRC="$ROOT/engine"
WEB_SRC="$ROOT/web"
# The oldest macOS the app runs on: every binary is built for it, and the checks below hold the Rust helpers to it.
MIN_MACOS=14.0
TARGET=arm64-apple-macos$MIN_MACOS
# Team that signs the `claude` binary, read from the installed binary.
CLAUDE_TEAM_ID=Q6L2SF6YDW

info() { print -- "• $*"; }
warn() { print -u2 -- "WARNING: $*"; }
die() { print -u2 -- "ERROR: $*"; exit 1; }

product_value() { plutil -extract "$1" raw -o - "$ROOT/shared/product.json"; }
NAME=$(product_value name)
BUNDLE_ID=$(product_value bundleId)
NOTCH_ID=$(product_value notchBundleId)
ENGINE_ID=$(product_value engineIdentifier)
HOOK_ID=$(product_value hookIdentifier)
MCP_ID=$(product_value mcpIdentifier)
node "$ROOT/scripts/check-version.mjs" || die "the version is not consistent (see above)"
# Single source of the version: the VERSION file (SemVer). The build number grows with every commit.
VERSION=$(<"$ROOT/VERSION")
VERSION=${VERSION//[[:space:]]/}
[[ $VERSION =~ '^[0-9]+\.[0-9]+\.[0-9]+$' ]] || die "VERSION must be x.y.z, found \"$VERSION\""
BUILD=$(git -C "$ROOT" rev-list --count HEAD 2>/dev/null || true)
[[ $BUILD == <-> ]] || BUILD=1
export SHELLTOWN_BUILD=$BUILD   # read by web/vite.config.ts (Settings > General)
DATA_DIR=$(product_value dataDirName)
# The project's page: Help > Report a Problem opens its issues.
REPOSITORY=$(product_value repository)

# The test build has its own identifiers and its own folder: it inherits neither the permissions, nor the keychain, nor the
# product's data, and the final hook refuses it (decision 0004, point 13).
if [[ $MODE == test ]]; then
  BUNDLE_ID=$BUNDLE_ID.test
  NOTCH_ID=$NOTCH_ID.test
  ENGINE_ID=$ENGINE_ID.test
  HOOK_ID=$HOOK_ID.test
  MCP_ID=$MCP_ID.test
  # Same name as the engine compiled with dev-ws (engine/shelltown-engine/src/args.rs): otherwise the hook cannot find its socket.
  DATA_DIR="$DATA_DIR-test"
fi

# Signing identity: read without executing the file. It is never written to the repository.
SIGN_ID=${SHELLTOWN_SIGN_ID:-}
TEAM_ID=${SHELLTOWN_TEAM_ID:-}
SIGNING_FILE=${SHELLTOWN_SIGNING_FILE:-$ROOT/.signing.local}
if [[ -f "$SIGNING_FILE" ]]; then
  [[ -n $SIGN_ID ]] || SIGN_ID=$(sed -n 's/^SHELLTOWN_SIGN_ID=//p' "$SIGNING_FILE" | head -1)
  [[ -n $TEAM_ID ]] || TEAM_ID=$(sed -n 's/^SHELLTOWN_TEAM_ID=//p' "$SIGNING_FILE" | head -1)
fi
if [[ -z $SIGN_ID ]]; then
  warn "no signing identity: ad hoc signature, reduced guarantee (no team check between the host and its helpers, no launch constraint)."
  SIGN_ID=-
  TEAM_ID=
fi

# One build at a time for a given mode: other agents may run this script.
mkdir -p "$OUT"
LOCK="$OUT/.lock"
if ! mkdir "$LOCK" 2>/dev/null; then
  OTHER=$(cat "$LOCK/pid" 2>/dev/null || true)
  if [[ -n $OTHER ]] && kill -0 "$OTHER" 2>/dev/null; then
    die "a $MODE build is already running (pid $OTHER)"
  fi
  rm -rf "$LOCK"
  mkdir "$LOCK"
fi
print $$ > "$LOCK/pid"
WORK="$OUT/.assemble.$$"
cleanup() { rm -rf "$WORK" "$LOCK"; }
trap cleanup EXIT INT TERM

APP="$WORK/$NAME.app"
CONTENTS="$APP/Contents"
mkdir -p "$CONTENTS/MacOS" "$CONTENTS/Helpers" "$CONTENTS/Resources"

# Careful: in zsh, a variable named `path` would replace PATH.
sign() {
  local identifier=$1 code_path=$2
  shift 2
  # Without an alarm, a keychain prompt would block the whole night.
  perl -e 'alarm 120; exec @ARGV' codesign --force --options runtime --timestamp=none --identifier "$identifier" --sign "$SIGN_ID" "$@" "$code_path"
}

cdhash_of() { codesign -dvvv "$1" 2>&1 | sed -n 's/^CDHash=//p'; }

# Debug symbols never ship: before `strip -x`, each binary's .dSYM goes to $DSYMS (build/<mode>/dSYMs at the end), and the
# stripped binary must keep the dSYM's UUID, by which `atos` and `lldb` find it to symbolicate a crash log's offsets.
# The .dSYM swiftc writes beside its output is moved out of the bundle; cargo's (a link under target/release/) is copied.
DSYMS="$WORK/dSYMs"
mkdir -p "$DSYMS"
strip_keeping_symbols() {
  local binary=$1 dsym=$2 kept="$DSYMS/${1:t}.dSYM" uuids kept_uuids
  [[ -d $dsym ]] || die "no debug symbols for ${binary:t}: ${dsym:t} was not made"
  rm -rf "$kept"
  if [[ $dsym == "$binary.dSYM" ]]; then mv "$dsym" "$kept"; else cp -RL "$dsym" "$kept"; fi
  strip -x "$binary"
  uuids=$(dwarfdump --uuid "$binary" | awk '{print $2, $3}')
  kept_uuids=$(dwarfdump --uuid "$kept" | awk '{print $2, $3}')
  [[ -n $uuids && $uuids == "$kept_uuids" ]] || die "the debug symbols of ${binary:t} do not match it (UUID)"
}

# Launch constraints: the kernel kills the binary if its parent is not the right one. Final build, real identity.
HOST_CONSTRAINT=()
HOOK_CONSTRAINT=()
if [[ $MODE == final && -n $TEAM_ID ]]; then
  cat > "$WORK/parent-hote.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>team-identifier</key><string>$TEAM_ID</string><key>signing-identifier</key><string>$BUNDLE_ID</string></dict></plist>
PLIST
  cat > "$WORK/parent-claude.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>team-identifier</key><string>$CLAUDE_TEAM_ID</string></dict></plist>
PLIST
  HOST_CONSTRAINT=(--launch-constraint-parent "$WORK/parent-hote.plist")
  HOOK_CONSTRAINT=(--launch-constraint-parent "$WORK/parent-claude.plist")
  # Kept next to the build for the tests, which sign a fake engine the same way.
  cp "$WORK/parent-hote.plist" "$OUT/contrainte-parent-hote.plist"
fi

# The builder's own paths (their home folder's name, the clone's place) stay out of the binaries: the compilers write
# `shelltown/…` and `cargo/…` instead. The checks at the end look for what would be left.
CARGO_HOME_DIR=${CARGO_HOME:-$HOME/.cargo}
SWIFT_PATHS=(-file-prefix-map "$ROOT=shelltown" -file-prefix-map "${WORK:A}=shelltown/build")
RUST_PATHS=("--remap-path-prefix=$HOME=home" "--remap-path-prefix=$CARGO_HOME_DIR=cargo" "--remap-path-prefix=$ROOT=shelltown")

# ---------------------------------------------------------------------------------------------------------------------
# Web
# ---------------------------------------------------------------------------------------------------------------------
info "web: vite build ($MODE)"
if [[ ! -f "$WEB_SRC/node_modules/.package-lock.json" || "$WEB_SRC/package-lock.json" -nt "$WEB_SRC/node_modules/.package-lock.json" ]]; then
  (cd "$WEB_SRC" && npm ci --ignore-scripts --no-audit --no-fund)
fi
VITE_MODE=production
[[ $MODE == test ]] && VITE_MODE=test
(cd "$WEB_SRC" && npx --no-install vite build --mode "$VITE_MODE" --outDir "$WORK/web" --emptyOutDir --logLevel warn)
node "$ROOT/scripts/web-manifest.mjs" "$WORK/web" "$WORK/GeneratedWebManifest.swift"
rm -rf "$WORK/web/.vite"
cp -R "$WORK/web" "$CONTENTS/Resources/web"

# ---------------------------------------------------------------------------------------------------------------------
# Notch helper: the first one, its digest goes into the engine
# ---------------------------------------------------------------------------------------------------------------------
SHARED_FILES=("$SHARED_SRC"/*.swift(N))
# -gline-tables-only: swiftc writes a .dSYM beside each output, file and line only, like the engine (strip_keeping_symbols
# takes it out of the bundle).
SWIFT_FLAGS=(-O -whole-module-optimization -gline-tables-only -swift-version 5 -target "$TARGET" "${SWIFT_PATHS[@]}")
# Icon: drawn by code (scripts/gen-icon.ts), converted by iconutil. Shared with the notch helper, which appears
# under its name in System Settings ("Input Monitoring"): it must be recognizable there.
info "icon: scripts/gen-icon.ts"
node "$ROOT/scripts/gen-icon.ts" "$WORK/icon" > /dev/null || die "icon generation"

NOTCH_APP=""
NOTCH_FILES=("$NOTCH_SRC"/*.swift(N))
if (( ${#NOTCH_FILES} > 0 )); then
  info "notch helper: swiftc ($MODE)"
  NOTCH_NAME="$NAME Notch"
  NOTCH_APP="$CONTENTS/Helpers/$NOTCH_NAME.app"
  mkdir -p "$NOTCH_APP/Contents/MacOS"
  NOTCH_FLAGS=()
  [[ $MODE == test ]] && NOTCH_FLAGS=(-D SHELLTOWN_TEST_BUILD -D SHELLTOWN_TEST_INPUT)
  swiftc "${SWIFT_FLAGS[@]}" "${NOTCH_FLAGS[@]}" "${NOTCH_FILES[@]}" "${SHARED_FILES[@]}" -o "$NOTCH_APP/Contents/MacOS/$NOTCH_NAME"
  strip_keeping_symbols "$NOTCH_APP/Contents/MacOS/$NOTCH_NAME" "$NOTCH_APP/Contents/MacOS/$NOTCH_NAME.dSYM"
  cat > "$NOTCH_APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>$NOTCH_ID</string>
  <key>CFBundleName</key><string>$NOTCH_NAME</string>
  <key>CFBundleDisplayName</key><string>$NOTCH_NAME</string>
  <key>CFBundleExecutable</key><string>$NOTCH_NAME</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$BUILD</string>
  <key>LSMinimumSystemVersion</key><string>$MIN_MACOS</string>
  <key>LSUIElement</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
  plutil -lint -s "$NOTCH_APP/Contents/Info.plist"
  mkdir -p "$NOTCH_APP/Contents/Resources"
  cp "$WORK/icon/AppIcon.icns" "$NOTCH_APP/Contents/Resources/AppIcon.icns"
  cp "$ROOT/shared/sounds.json" "$NOTCH_APP/Contents/Resources/sounds.json"
  # Helper strings: one .lproj folder per language (the language comes from Settings, through the engine).
  for lang in "$NOTCH_SRC"/Resources/*.lproj(N); do
    mkdir -p "$NOTCH_APP/Contents/Resources/${lang:t}"
    for strings in "$lang"/*.strings(N); do
      plutil -lint -s "$strings"
      plutil -convert binary1 -o "$NOTCH_APP/Contents/Resources/${lang:t}/${strings:t}" "$strings"
    done
  done
  sign "$NOTCH_ID" "$NOTCH_APP" "${HOST_CONSTRAINT[@]}"
else
  warn "native/Notch does not exist yet: the bundle has no notch helper."
fi

# ---------------------------------------------------------------------------------------------------------------------
# Engine, then hook: each one compiles in the digest of the previous one
# ---------------------------------------------------------------------------------------------------------------------
if [[ -n ${SHELLTOWN_SKIP_ENGINE:-} ]]; then
  warn "engine skipped (SHELLTOWN_SKIP_ENGINE): the bundle does not contain one."
elif [[ ! -f "$ENGINE_SRC/Cargo.toml" ]]; then
  warn "engine/ does not exist yet: the bundle has no engine, the host shows it as missing."
else
  info "engine: cargo build --release ($MODE)"
  export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
  # The target is outside engine/: this script writes nothing into the engine sources.
  export CARGO_TARGET_DIR="$ROOT/build/cargo-target-$MODE"
  # rustc keeps the last prefix that matches; the C that a crate compiles (SQLite) gets the same through `cc`.
  export CARGO_ENCODED_RUSTFLAGS=${(pj:\x1f:)RUST_PATHS}
  export CC_SHELL_ESCAPED_FLAGS=1 CFLAGS="${CFLAGS:-} ${(q)$(print -r -- "-ffile-prefix-map=$CARGO_HOME_DIR=cargo")} ${(q)$(print -r -- "-ffile-prefix-map=$ROOT=shelltown")}"
  LOCKED=(--locked)
  [[ -f "$ENGINE_SRC/Cargo.lock" ]] || { warn "engine/Cargo.lock missing: dependencies not locked."; LOCKED=(); }
  FEATURES=()
  if [[ $MODE == test ]]; then
    TEST_FEATURES=dev-ws
    # Options reserved for the engine tests, if they exist. Never in the final build.
    grep -q '^test-tools' "$ENGINE_SRC/shelltown-engine/Cargo.toml" && TEST_FEATURES=$TEST_FEATURES,test-tools
    FEATURES=(--features "$TEST_FEATURES")
  fi
  if [[ $MODE == final && -n $NOTCH_APP ]]; then
    export SHELLTOWN_PIN_NOTCH_CDHASH=$(cdhash_of "$NOTCH_APP")
  fi
  # The engine serves the MCP socket only to the helper signed with this identifier (and the team, when there is one).
  export SHELLTOWN_MCP_ID=$MCP_ID
  if [[ -n $TEAM_ID ]]; then export SHELLTOWN_TEAM_ID=$TEAM_ID; else unset SHELLTOWN_TEAM_ID; fi
  (cd "$ENGINE_SRC" && cargo build --release "${LOCKED[@]}" -p shelltown-engine "${FEATURES[@]}")
  cp "$CARGO_TARGET_DIR/release/shelltown-engine" "$CONTENTS/Helpers/shelltown-engine"
  strip_keeping_symbols "$CONTENTS/Helpers/shelltown-engine" "$CARGO_TARGET_DIR/release/shelltown-engine.dSYM"
  sign "$ENGINE_ID" "$CONTENTS/Helpers/shelltown-engine" "${HOST_CONSTRAINT[@]}"
  if grep -q 'shelltown-hook' "$ENGINE_SRC/Cargo.toml"; then
    [[ $MODE == final ]] && export SHELLTOWN_PIN_ENGINE_CDHASH=$(cdhash_of "$CONTENTS/Helpers/shelltown-engine")
    # The hook judges the engine by identifier (and team, and cdhash in the final build) and finds its socket by the data folder name.
    export SHELLTOWN_ENGINE_ID=$ENGINE_ID SHELLTOWN_DATA_DIR_NAME=$DATA_DIR
    [[ -n $TEAM_ID ]] && export SHELLTOWN_TEAM_ID=$TEAM_ID
    # The test build's hook honours `--socket`, which the engine writes into a hosted session's settings: a trial with its own
    # data folder (`--data-dir`, as `tools/driver/mt` launches) gets its hook frames. Never in the final build.
    HOOK_FEATURES=()
    [[ $MODE == test ]] && grep -q '^test-tools' "$ENGINE_SRC/shelltown-hook/Cargo.toml" && HOOK_FEATURES=(--features test-tools)
    (cd "$ENGINE_SRC" && cargo build --release "${LOCKED[@]}" -p shelltown-hook "${HOOK_FEATURES[@]}")
    cp "$CARGO_TARGET_DIR/release/shelltown-hook" "$CONTENTS/Helpers/shelltown-hook"
    strip_keeping_symbols "$CONTENTS/Helpers/shelltown-hook" "$CARGO_TARGET_DIR/release/shelltown-hook.dSYM"
    sign "$HOOK_ID" "$CONTENTS/Helpers/shelltown-hook" "${HOOK_CONSTRAINT[@]}"
    # The MCP helper (issue #90) judges the engine like the hook does (same identifier, team and pinned cdhash). Claude Code or
    # Codex runs it, so it has no parent constraint: what it may ask is closed by the engine. The test build's honours `--socket`.
    MCP_FEATURES=()
    [[ $MODE == test ]] && MCP_FEATURES=(--features test-tools)
    (cd "$ENGINE_SRC" && cargo build --release "${LOCKED[@]}" -p shelltown-mcp "${MCP_FEATURES[@]}")
    cp "$CARGO_TARGET_DIR/release/shelltown-mcp" "$CONTENTS/Helpers/shelltown-mcp"
    strip_keeping_symbols "$CONTENTS/Helpers/shelltown-mcp" "$CARGO_TARGET_DIR/release/shelltown-mcp.dSYM"
    sign "$MCP_ID" "$CONTENTS/Helpers/shelltown-mcp"
  else
    warn "shelltown-hook does not exist yet in engine/."
  fi
fi

# ---------------------------------------------------------------------------------------------------------------------
# Host
# ---------------------------------------------------------------------------------------------------------------------
HOST_FILES=("$HOST_SRC"/*.swift)
info "host: swiftc ($MODE)"
HOST_FLAGS=()
[[ $MODE == test ]] && HOST_FLAGS=(-D SHELLTOWN_TEST_BUILD)
swiftc "${SWIFT_FLAGS[@]}" "${HOST_FLAGS[@]}" "${HOST_FILES[@]}" "${SHARED_FILES[@]}" "$WORK/GeneratedWebManifest.swift" -o "$CONTENTS/MacOS/$NAME"
strip_keeping_symbols "$CONTENTS/MacOS/$NAME" "$CONTENTS/MacOS/$NAME.dSYM"

sed -e "s|@NAME@|$NAME|g" -e "s|@BUNDLE_ID@|$BUNDLE_ID|g" -e "s|@NOTCH_ID@|$NOTCH_ID|g" -e "s|@ENGINE_ID@|$ENGINE_ID|g" \
    -e "s|@HOOK_ID@|$HOOK_ID|g" -e "s|@VERSION@|$VERSION|g" -e "s|@BUILD@|$BUILD|g" -e "s|@DATA_DIR@|$DATA_DIR|g" -e "s|@REPOSITORY@|$REPOSITORY|g" \
    -e "s|@MIN_MACOS@|$MIN_MACOS|g" \
    "$HOST_SRC/Info.plist.in" > "$CONTENTS/Info.plist"
plutil -lint -s "$CONTENTS/Info.plist"
print -n "APPL????" > "$CONTENTS/PkgInfo"
# The icon comes at the end of the project: it will be picked up from here as soon as it exists.
# What the Help menu opens: the app's own licence, and the notices of the open-source software in this build.
info "notices: scripts/third-party.mjs"
node "$ROOT/scripts/third-party.mjs" "$CONTENTS/Resources/Acknowledgements.txt" > /dev/null || die "third-party notices"
cp "$WORK/icon/AppIcon.icns" "$CONTENTS/Resources/AppIcon.icns"
for lang in "$HOST_SRC"/Resources/*.lproj(N); do
  mkdir -p "$CONTENTS/Resources/${lang:t}"
  for strings in "$lang"/*.strings(N); do
    plutil -lint -s "$strings"
    plutil -convert binary1 -o "$CONTENTS/Resources/${lang:t}/${strings:t}" "$strings"
  done
done

# ---------------------------------------------------------------------------------------------------------------------
# Host signature last: its seal covers everything before it. Never --deep to sign.
# ---------------------------------------------------------------------------------------------------------------------
# The symbols stay out of the app: nothing of them may be under the seal.
[[ -z $(find "$APP" -name '*.dSYM' -print -quit) ]] || die "a .dSYM is inside the app: debug symbols must stay out of it"
info "signing: $([[ $SIGN_ID == - ]] && print 'ad hoc' || print 'identity from .signing.local')$([[ -n $TEAM_ID && $MODE == final ]] && print ', launch constraints')"
sign "$BUNDLE_ID" "$APP" --entitlements "$HOST_SRC/entitlements.plist"

# ---------------------------------------------------------------------------------------------------------------------
# Checks: a failure stops everything
# ---------------------------------------------------------------------------------------------------------------------
info "checks"
codesign --verify --strict --deep "$APP" || die "codesign --verify --strict --deep failed"
print -- "  codesign --verify --strict --deep: valid"

check_code() {
  local code_path=$1
  local details entitlements
  details=$(codesign -dv "$code_path" 2>&1)
  [[ $details == *flags=*runtime* ]] || die "hardened runtime missing: ${code_path:t}"
  entitlements=$(codesign -d --entitlements :- "$code_path" 2>/dev/null || true)
  [[ $entitlements != *get-task-allow* ]] || die "get-task-allow present: ${code_path:t}"
  print -- "  ${code_path:t}: hardened runtime, no get-task-allow"
}
check_code "$APP"
RUST_HELPERS=()
for helper in shelltown-engine shelltown-hook shelltown-mcp; do
  if [[ -f "$CONTENTS/Helpers/$helper" ]]; then RUST_HELPERS+=("$CONTENTS/Helpers/$helper"); fi
done
for helper in "${RUST_HELPERS[@]}"; do check_code "$helper"; done
[[ -n $NOTCH_APP ]] && check_code "$NOTCH_APP"
# Swift refuses an API newer than its target; Rust does not, and dyld then refuses to load the binary on an older macOS.
if (( ${#RUST_HELPERS} )); then
  "$ROOT/scripts/check-min-macos.sh" "$MIN_MACOS" "${RUST_HELPERS[@]}" || die "a helper needs a macOS newer than $MIN_MACOS"
  print -- "  Rust helpers: every import available on macOS $MIN_MACOS"
fi
# Nothing names the Mac it was built on: no path under the builder's home folder in a binary.
for binary in "$CONTENTS/MacOS/$NAME" "${RUST_HELPERS[@]}" ${NOTCH_APP:+"$NOTCH_APP/Contents/MacOS/$NAME Notch"}; do
  if strings -a "$binary" | grep -q -F -- "$HOME/"; then die "a path of this Mac is in ${binary:t} (strings -a, $HOME/)"; fi
done
print -- "  no path of this Mac in the binaries"

# The exact set of keys (codesign prints the plist on one line: count the keys, not the lines).
# audio-input: a CLI the engine starts answers to the host before macOS (the engine does not disclaim), so its own dictation
# (Claude Code's /voice) needs the host's entitlement and usage string; the page has no capture API (WebHost.turnOffCapture).
HOST_ENTITLEMENT_KEYS=$(codesign -d --entitlements :- "$APP" 2>/dev/null | grep -o '<key>[^<]*</key>' | sort | tr -d '\n' || true)
[[ $HOST_ENTITLEMENT_KEYS == '<key>com.apple.security.automation.apple-events</key><key>com.apple.security.device.audio-input</key>' ]] \
  || die "the host must have automation.apple-events and device.audio-input, and nothing else"
print -- "  host entitlements: automation.apple-events and device.audio-input only"
# Without its usage string, macOS refuses the microphone to the CLIs without asking.
[[ -n $(/usr/libexec/PlistBuddy -c "Print :NSMicrophoneUsageDescription" "$CONTENTS/Info.plist" 2>/dev/null || true) ]] \
  || die "the host's Info.plist must have NSMicrophoneUsageDescription"

WEB_OUT="$CONTENTS/Resources/web"
if [[ $MODE == final ]]; then
  # The final build must contain nothing that serves the tests.
  for marker in SHELLTOWN_TEST commande-de-test responsibility_get_pid_responsible_for_pid __shelltownProbe; do
    if strings -a "$CONTENTS/MacOS/$NAME" | grep -q -- "$marker"; then die "test trace in the final binary: $marker"; fi
  done
  for marker in __shelltownTest __shelltownPerf __anim page-probe frame-probe 'new WebSocket'; do
    if grep -R -q -- "$marker" "$WEB_OUT"; then die "test trace in the final web: $marker"; fi
  done
  print -- "  no test trace in the binary or in the web"
  # The final MCP helper reads no path argument: it finds its engine's socket by the data folder's name only.
  if [[ -f "$CONTENTS/Helpers/shelltown-mcp" ]] && strings -a "$CONTENTS/Helpers/shelltown-mcp" | grep -q -- '--socket'; then
    die "test trace in the final MCP helper: --socket"
  fi
  # The hardware input filter cannot be turned off in the final helper: no "test_build" proof, no test log, no invented track.
  if [[ -n $NOTCH_APP ]]; then
    for marker in test_build SHELLTOWN_NOTCH_LOG SHELLTOWN_TEST_MEDIA; do
      if strings -a "$NOTCH_APP/Contents/MacOS/$NAME Notch" | grep -q -- "$marker"; then die "test trace in the final notch helper: $marker"; fi
    done
    print -- "  notch helper: no trace of the test build"
  fi
fi

# No external resource in the documents and styles, no inline script.
if grep -R -E -l --include='*.html' --include='*.css' 'https?://' "$WEB_OUT" >/dev/null; then die "external resource in the web"; fi
if grep -R -E -l --include='*.html' '<script( [^>]*)?>[^<]' "$WEB_OUT" >/dev/null; then die "inline script in the web"; fi
print -- "  web: no external resource, no inline script"

# Information only: without notarization, Gatekeeper blocks a copy that was downloaded (README, "If you downloaded the app instead").
SPCTL=$(spctl --assess --type execute -vv "$APP" 2>&1 || true)
print -- "  spctl (for information): ${SPCTL//$'\n'/ | }" | sed -E -e "s#$WORK/##" -e 's/origin=.*/origin=(hidden)/'

# ---------------------------------------------------------------------------------------------------------------------
# Atomic replacement: the previous version stays in place until the last moment
# ---------------------------------------------------------------------------------------------------------------------
FINAL_APP="$OUT/$NAME.app"
# This build's symbols, beside the app and never in it.
rm -rf "$OUT/dSYMs"
mv "$DSYMS" "$OUT/dSYMs"
if [[ -e $FINAL_APP ]]; then
  OLD="$WORK/old.app"
  mv "$FINAL_APP" "$OLD"
fi
mv "$APP" "$FINAL_APP"
du -sh "$FINAL_APP" | sed 's/^/  size: /'
print -- "ready: $FINAL_APP"
