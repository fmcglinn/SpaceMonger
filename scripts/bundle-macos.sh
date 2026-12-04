#!/bin/sh
# Build SpaceMonger.app from the release binary.
#
# macOS names an unbundled program after its executable, so the app switcher
# and Dock would show "spacemonger". The bundle's Info.plist gives it its
# proper name. The executable inside keeps the CLI name.
#
# Usage: scripts/bundle-macos.sh    -> target/release/SpaceMonger.app
set -eu

cd "$(dirname "$0")/.."

cargo build --release -p spacemonger

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
app=target/release/SpaceMonger.app

rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp target/release/spacemonger "$app/Contents/MacOS/spacemonger"

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>SpaceMonger</string>
    <key>CFBundleDisplayName</key>
    <string>SpaceMonger</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.fmcglinn.spacemonger</string>
    <key>CFBundleExecutable</key>
    <string>spacemonger</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${version}</string>
    <key>CFBundleVersion</key>
    <string>${version}</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSAppleEventsUsageDescription</key>
    <string>SpaceMonger asks Finder to open Get Info windows.</string>
</dict>
</plist>
EOF

plutil -lint "$app/Contents/Info.plist" >/dev/null
echo "$app"
