#!/bin/sh
# Pack the program for Debian and Ubuntu, with its entry in the menu of the applications.
# Usage: packaging/deb.sh PROGRAM VERSION OUTPUT.deb
set -eu
program=$1 version=$2 output=$3
source=$(cd "$(dirname "$0")/.." && pwd)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
chmod 755 "$root"
install -D -s -m 755 "$program" "$root/usr/bin/capio-tools"
install -D -m 644 "$source/packaging/capio-tools.desktop" "$root/usr/share/applications/capio-tools.desktop"
install -D -m 644 "$source/src/page/icon.svg" "$root/usr/share/icons/hicolor/scalable/apps/capio-tools.svg"
cat "$source/LICENSE" "$source/native/licenses.txt" "$source/src/page/vendor/licenses.txt" > "$root/copyright"
install -D -m 644 "$root/copyright" "$root/usr/share/doc/capio-tools/copyright"
rm "$root/copyright"
mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: capio-tools
Version: $version
Architecture: $(dpkg --print-architecture)
Maintainer: High-Performance-IO <https://github.com/High-Performance-IO/capio-tools/issues>
Section: devel
Priority: optional
Depends: libc6 (>= 2.39), libstdc++6 (>= 13), libwebkit2gtk-4.1-0 (>= 2.40)
Homepage: https://github.com/High-Performance-IO/capio-tools
Description: Tools for CAPIO
 Describe a workflow for CAPIO, configure its servers, and watch and steer them, in a window or with
 commands.
CONTROL
dpkg-deb --root-owner-group --build "$root" "$output" >/dev/null
