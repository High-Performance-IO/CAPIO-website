#!/bin/sh
# Pack the program for macOS: capio-tools.app, with its icon, in a disk image to drag to Applications,
# or the app alone when OUTPUT ends in .app. The program carries all it needs: the manual, the fonts
# and the icons are in it. Needs rsvg-convert (brew install librsvg) for the icon.
# Usage: packaging/macos.sh PROGRAM VERSION OUTPUT.dmg|OUTPUT.app
set -eu
program=$1 version=$2 output=$3
source=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
volume="$work/capio-tools"
case $output in
*.app)
    app=$output
    rm -rf "$app"
    ;;
*) app="$volume/capio-tools.app" ;;
esac
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$program" "$app/Contents/MacOS/capio-tools"
strip -x "$app/Contents/MacOS/capio-tools"
cat "$source/LICENSE" "$source/native/licenses.txt" "$source/assets/licenses.txt" > "$app/Contents/Resources/LICENSES.txt"

# The icon, at each size that macOS asks for
icons="$work/capio-tools.iconset"
mkdir "$icons"
for size in 16 32 128 256 512; do
    rsvg-convert -w "$size" -h "$size" "$source/assets/icons/app.svg" -o "$icons/icon_${size}x${size}.png"
    double=$((size * 2))
    rsvg-convert -w "$double" -h "$double" "$source/assets/icons/app.svg" -o "$icons/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/capio-tools.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>capio-tools</string>
    <key>CFBundleDisplayName</key>
    <string>capio-tools</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.high-performance-io.capio-tools</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleExecutable</key>
    <string>capio-tools</string>
    <key>CFBundleIconFile</key>
    <string>capio-tools</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST

# Signed for this bundle, by nobody: macOS runs no code without a signature, and Gatekeeper asks once
codesign --force --sign - "$app"
case $output in *.app) exit 0 ;; esac
ln -s /Applications "$volume/Applications"
hdiutil create -quiet -volname capio-tools -srcfolder "$volume" -format UDZO -ov "$output"
