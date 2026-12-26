#!/bin/zsh
# Builds and runs the tests of the host's pure logic. The tested files only import Foundation and Darwin.
set -euo pipefail
ROOT=${0:A:h:h:h}
OUT="$ROOT/build/test-tools"
mkdir -p "$OUT"
HOST="$ROOT/native/Host"
swiftc -swift-version 5 -target arm64-apple-macos14.0 \
  "$ROOT/tests/host/unit/main.swift" \
  "$HOST/ResourcePolicy.swift" "$HOST/NavigationPolicy.swift" "$HOST/BridgePolicy.swift" \
  "$HOST/LineFramer.swift" "$HOST/WindowPlacement.swift" "$HOST/Language.swift" \
  "$HOST/ProblemReport.swift" "$HOST/DragHoles.swift" "$HOST/DropPolicy.swift" "$HOST/QuitPolicy.swift" "$HOST/QuitProbe.swift" "$HOST/HostScreenReport.swift" "$HOST/NativeInput.swift" "$HOST/BrowserPolicy.swift" "$HOST/DictationPolicy.swift" "$HOST/SimulatorPolicy.swift" "$HOST/SettingsSchema.swift" "$HOST/WeatherPolicy.swift" "$HOST/StrictValue.swift" "$HOST/PrivateSession.swift" "$ROOT/native/Notch/NotchScreenChoice.swift" "$ROOT/native/Notch/NotchContentLayout.swift" "$ROOT/native/Notch/SoundBank.swift" "$ROOT/native/Notch/NowPlaying.swift" \
  "$ROOT/native/Notch/DisplayModel.swift" "$ROOT/native/Notch/StrictJSON.swift" "$ROOT/native/Notch/NotchText.swift" \
  -o "$OUT/host-unit"
"$OUT/host-unit" "$ROOT/shared/sounds.json" "$ROOT/engine/shelltown-engine/src/hidden_scalars.txt"
python3 "$ROOT/tests/host/check-strings.py"
