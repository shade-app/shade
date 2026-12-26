#!/bin/sh
# Builds Shade.app next to this folder. Signed for this computer only, not by Apple.
set -e
cd "$(dirname "$0")"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# Keep the folder names of this computer out of the app
export RUSTFLAGS="--remap-path-prefix=$HOME=/build --remap-path-prefix=$PWD=/build/shade"
export CFLAGS="-ffile-prefix-map=$HOME=/build" CXXFLAGS="-ffile-prefix-map=$HOME=/build"
cargo build --release --bin shade
BIN=$(cargo metadata --format-version 1 --no-deps | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')/release/shade
APP="${APP:-../Shade.app}"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
rm -f "$APP/Contents/MacOS/shade" # A copy that is still open keeps working
cp "$BIN" "$APP/Contents/MacOS/shade"
cp assets/shade.icns "$APP/Contents/Resources/shade.icns"
cp LICENSE LICENSE-webrtc "$APP/Contents/Resources/"
cat > "$APP/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Shade</string><key>CFBundleExecutable</key><string>shade</string><key>CFBundleIdentifier</key><string>app.shade.desktop</string>
<key>CFBundleIconFile</key><string>shade</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleShortVersionString</key><string>$VERSION</string><key>CFBundleVersion</key><string>1</string>
<key>NSMicrophoneUsageDescription</key><string>For calls and the voice messages you record.</string>
<key>NSHighResolutionCapable</key><true/><key>LSMinimumSystemVersion</key><string>12.0</string>
</dict></plist>
P
codesign --force --sign - "$APP"
echo "Made $APP $VERSION"
