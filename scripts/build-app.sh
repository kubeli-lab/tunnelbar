#!/usr/bin/env bash
# Builds dist/TunnelBar.app (ad hoc signed) for this Mac's architecture.
# ARCHS: architectures to build (default: this Mac's; "arm64 x86_64" for a universal app).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="$(tr -d '[:space:]' < "$ROOT/version.txt")"
DIST="$ROOT/dist"
APP="$DIST/TunnelBar.app"

rm -rf "$DIST"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

python3 -I "$ROOT/scripts/check-l10n.py"
export ARCHS="${ARCHS:-$(uname -m)}"
"$ROOT/scripts/build-ffi.sh" >/dev/null
SWIFT_BUILD=(swift build -c release --package-path "$ROOT/app")
for arch in $ARCHS; do SWIFT_BUILD+=(--arch "$arch"); done
"${SWIFT_BUILD[@]}"
BIN_DIR="$("${SWIFT_BUILD[@]}" --show-bin-path)"

cp "$BIN_DIR/Tunnelbar" "$APP/Contents/MacOS/Tunnelbar"
cp "$ROOT/app/Info.plist" "$APP/Contents/Info.plist"
cp -R "$ROOT/app/Resources/"*.lproj "$APP/Contents/Resources/"
cp "$ROOT/app/Resources/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
cp "$ROOT/LICENSE" "$ROOT/NOTICE" "$APP/Contents/Resources/"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$APP/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $VERSION" "$APP/Contents/Info.plist"

codesign --force --deep --sign - "$APP"
echo "$APP"
