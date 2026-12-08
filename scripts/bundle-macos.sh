#!/bin/sh
# Wrap the release binary in Portal.app so macOS gives it its own Screen Recording grant.
# The bundle also lets you start it from an SSH session: `open -a ~/Applications/Portal.app`.
set -eu
cd "$(dirname "$0")/.."
BIN=${1:-target/release/portal}
OUT=${2:-target/Portal.app}
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rm -rf "$OUT"
mkdir -p "$OUT/Contents/MacOS" "$OUT/Contents/Resources"
cp assets/icon.icns "$OUT/Contents/Resources/portal.icns"
cp "$BIN" "$OUT/Contents/MacOS/portal"
cat > "$OUT/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Portal</string>
  <key>CFBundleIdentifier</key><string>dev.portal-mcp.app</string>
  <key>CFBundleExecutable</key><string>portal</string>
  <key>CFBundleIconFile</key><string>portal</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>12.3</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSScreenCaptureUsageDescription</key><string>Portal shares the screen area you frame with your AI agent.</string>
</dict></plist>
PLIST
codesign --force --sign - "$OUT" >/dev/null 2>&1 || echo "note: codesign not available; bundle is unsigned"
echo "built $OUT"
