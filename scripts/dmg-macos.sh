#!/bin/sh
# Make a drag-to-Applications disk image from Portal.app.
# Usage: scripts/dmg-macos.sh [path/to/Portal.app] [out.dmg]
set -eu
cd "$(dirname "$0")/.."
APP=${1:-target/Portal.app}
OUT=${2:-target/Portal.dmg}
STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
cp -R "$APP" "$STAGE/Portal.app"
ln -s /Applications "$STAGE/Applications"
rm -f "$OUT"
hdiutil create -quiet -volname Portal -srcfolder "$STAGE" -fs HFS+ -format UDZO -ov "$OUT"
echo "built $OUT"
