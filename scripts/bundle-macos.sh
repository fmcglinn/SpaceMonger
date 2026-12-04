#!/bin/sh
# Build SpaceMonger.app from the release binary.
#
# macOS names an unbundled program after its executable, so the app switcher
# and Dock would show "spacemonger". The bundle's Info.plist gives it its
# proper name. The executable inside keeps the CLI name.
#
# Usage:
#   scripts/bundle-macos.sh               host architecture only
#   scripts/bundle-macos.sh --universal   arm64 + x86_64 (needs both rustup targets)
#
# Output: target/release/SpaceMonger.app
set -eu

cd "$(dirname "$0")/.."

# Oldest macOS the bundle claims to run on. Rust's aarch64-apple-darwin
# target starts at 11.0; build x86_64 for the same floor.
min_macos=11.0
export MACOSX_DEPLOYMENT_TARGET="$min_macos"

# Crash-report backtraces need the line tables. By default macOS leaves
# them in the object files under target/, which users don't have. Pack
# them into a .dSYM instead; std's backtrace finds it only when it sits
# beside the executable, so it goes in Contents/MacOS.
export CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO=packed

bin=target/release/spacemonger
dsym=target/release/spacemonger.dSYM
case "${1:-}" in
    --universal)
        for t in aarch64-apple-darwin x86_64-apple-darwin; do
            cargo build --release --locked -p spacemonger --target "$t"
        done
        mkdir -p target/release
        bin=target/release/spacemonger-universal
        lipo -create -output "$bin" \
            target/aarch64-apple-darwin/release/spacemonger \
            target/x86_64-apple-darwin/release/spacemonger
        dsym=target/release/spacemonger-universal.dSYM
        rm -rf "$dsym"
        cp -RL target/aarch64-apple-darwin/release/spacemonger.dSYM "$dsym"
        lipo -create -output "$dsym/Contents/Resources/DWARF/spacemonger" \
            target/aarch64-apple-darwin/release/spacemonger.dSYM/Contents/Resources/DWARF/spacemonger \
            target/x86_64-apple-darwin/release/spacemonger.dSYM/Contents/Resources/DWARF/spacemonger
        ;;
    "")
        cargo build --release --locked -p spacemonger
        ;;
    *)
        echo "usage: $0 [--universal]" >&2
        exit 2
        ;;
esac

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
app=target/release/SpaceMonger.app

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/spacemonger"
cp -RL "$dsym" "$app/Contents/MacOS/spacemonger.dSYM"
cp assets/icon.icns "$app/Contents/Resources/SpaceMonger.icns"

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
    <key>CFBundleIconFile</key>
    <string>SpaceMonger</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${version}</string>
    <key>CFBundleVersion</key>
    <string>${version}</string>
    <key>LSMinimumSystemVersion</key>
    <string>${min_macos}</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSAppleEventsUsageDescription</key>
    <string>SpaceMonger asks Finder to open Get Info windows.</string>
</dict>
</plist>
EOF

plutil -lint "$app/Contents/Info.plist" >/dev/null
# Re-sign ad hoc: copying the binary into the bundle leaves its linker
# signature describing a bare executable, not the bundle.
codesign --force --sign - "$app"
echo "$app"
