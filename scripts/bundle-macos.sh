#!/bin/sh
# Wrap the release binary in Porthole.app so macOS gives it its own Screen Recording grant.
# The bundle also lets you start it from an SSH session: `open -a ~/Applications/Porthole.app`.
set -eu
cd "$(dirname "$0")/.."
BIN=${1:-target/release/porthole}
OUT=${2:-target/Porthole.app}
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rm -rf "$OUT"
mkdir -p "$OUT/Contents/MacOS"
cp "$BIN" "$OUT/Contents/MacOS/porthole"
cat > "$OUT/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Porthole</string>
  <key>CFBundleIdentifier</key><string>dev.porthole.app</string>
  <key>CFBundleExecutable</key><string>porthole</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>12.3</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSScreenCaptureUsageDescription</key><string>Porthole shares the screen area you frame with your AI agent.</string>
</dict></plist>
PLIST
codesign --force --sign - "$OUT" >/dev/null 2>&1 || echo "note: codesign not available; bundle is unsigned"
echo "built $OUT"
