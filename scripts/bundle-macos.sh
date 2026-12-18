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
  <key>LSUIElement</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Portal listens only when you turn Listen on. Speech is turned into text on this Mac and the audio is never saved.</string>
  <key>NSScreenCaptureUsageDescription</key><string>Portal shares the screen area you frame with your AI agent.</string>
</dict></plist>
PLIST
# Sign with a real identity when there is one (PORTAL_SIGN_IDENTITY, else the first
# Developer ID / Apple Development identity). macOS ties Screen Recording permission to
# the signature: an ad-hoc signature changes every build, so the permission is lost on
# each rebuild; a real identity keeps it.
ID=${PORTAL_SIGN_IDENTITY:-$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/.*"\(Developer ID Application:.*\)"/\1/p' | head -1)}
[ -z "$ID" ] && ID=$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/.*"\(Apple Development:.*\)"/\1/p' | head -1)
if [ -n "$ID" ] && codesign --force --timestamp=none --sign "$ID" "$OUT" >/dev/null 2>&1; then
  echo "signed with a stable identity"
else
  codesign --force --sign - "$OUT" >/dev/null 2>&1 || echo "note: codesign not available; bundle is unsigned"
  echo "note: ad-hoc signature; Screen Recording must be re-allowed after each rebuild"
fi
echo "built $OUT"
