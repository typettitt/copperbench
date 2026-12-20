#!/bin/bash
set -eu
cd "$(dirname "$0")"
app="${1:-$PWD/../build/CopperBench.app}"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
swiftc -parse-as-library CopperBench.swift -o "$contents/MacOS/CopperBench"
icon_dir="$(mktemp -d)/CopperBench.iconset"
mkdir "$icon_dir"
swift CableIcon.swift "$icon_dir"
iconutil -c icns "$icon_dir" -o "$contents/Resources/CopperBench.icns"
cp cable_test.py cable_speed.py "$contents/Resources/"
cat > "$contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>CopperBench</string>
<key>CFBundleName</key><string>CopperBench</string>
<key>CFBundleIdentifier</key><string>dev.copperbench.mac</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>CopperBench.icns</string>
<key>CFBundleVersion</key><string>1</string>
<key>NSLocalNetworkUsageDescription</key><string>Measure your Ethernet link to your router and local iPerf3 server.</string>
</dict></plist>
PLIST
codesign --force --sign - "$app"
codesign --verify "$app"
