#!/usr/bin/env bash
# Builds Notes.app (and the standalone server) into target/release/bundle/.
#   scripts/bundle-macos.sh            # then: open target/release/bundle/Notes.app
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release -p note-app -p note-server

OUT=target/release/bundle
APP="$OUT/Notes.app"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/notes "$APP/Contents/MacOS/Notes"
cp target/release/note-server "$OUT/note-server"

# Icon: the app scales its assets/icon.png; iconutil packs the sizes macOS wants.
WORK=$(mktemp -d)
target/release/notes --write-icon "$WORK/png"
ICONSET="$WORK/Notes.iconset"
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  cp "$WORK/png/icon_$s.png" "$ICONSET/icon_${s}x${s}.png"
  cp "$WORK/png/icon_$((s * 2)).png" "$ICONSET/icon_${s}x${s}@2x.png"
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Notes.icns"
rm -rf "$WORK"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Notes</string>
  <key>CFBundleDisplayName</key><string>Notes</string>
  <key>CFBundleIdentifier</key><string>app.notes.Notes</string>
  <key>CFBundleExecutable</key><string>Notes</string>
  <key>CFBundleIconFile</key><string>Notes</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
</dict>
</plist>
PLIST

echo "Built $APP and $OUT/note-server"
