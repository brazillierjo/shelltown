#!/bin/zsh
# Builds the probe's two bundles with the final identifiers.
# Usage: SHELLTOWN_SIGN_ID=<SHA-1 fingerprint of the identity> ./build.sh
set -euo pipefail

HERE=${0:A:h}
OUT="$HERE/../../build/probe"
SIGN_ID=${SHELLTOWN_SIGN_ID:?set SHELLTOWN_SIGN_ID}
BASE_ID=${SHELLTOWN_BUNDLE_ID:-app.shelltown.mac}

rm -rf "$OUT"
mkdir -p "$OUT"
swiftc -O -swift-version 5 "$HERE/main.swift" -o "$OUT/probe-bin"

make_bundle() {
  local name=$1 id=$2 ui=$3
  local app="$OUT/$name.app"
  mkdir -p "$app/Contents/MacOS"
  cp "$OUT/probe-bin" "$app/Contents/MacOS/Shelltown"
  cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>$id</string>
  <key>CFBundleName</key><string>$name</string>
  <key>CFBundleDisplayName</key><string>$name</string>
  <key>CFBundleExecutable</key><string>Shelltown</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.0.1</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>LSUIElement</key><$ui/>
  <key>NSAppleEventsUsageDescription</key><string>Shelltown brings an agent's terminal window to the front when you ask it to.</string>
  <key>NSDocumentsFolderUsageDescription</key><string>Shelltown reads the .git folders of your projects to group agents by project.</string>
  <key>NSDesktopFolderUsageDescription</key><string>Shelltown reads the .git folders of your projects to group agents by project.</string>
  <key>NSDownloadsFolderUsageDescription</key><string>Shelltown reads the .git folders of your projects to group agents by project.</string>
</dict></plist>
PLIST
  codesign --force --options runtime --timestamp=none \
    --entitlements "$HERE/entitlements.plist" --identifier "$id" --sign "$SIGN_ID" "$app"
  codesign --verify --strict "$app"
  echo "signed: $app ($id)"
}

make_bundle "Shelltown" "$BASE_ID" false
make_bundle "Shelltown Notch" "$BASE_ID.notch" true
rm -f "$OUT/probe-bin"
codesign -d -r- "$OUT/Shelltown.app" 2>&1 | grep -E '^designated' | sed -E 's/"[^"]*\([A-Z0-9]{10}\)"/"(masked)"/'
