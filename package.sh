#!/bin/sh
# Build capio-tools and package it for this system, in target/package.
#   macOS: capio-tools.app, to open or to drag to Applications.
#   Linux: not yet (packaging/deb.sh makes the .deb of the releases).
# Usage: ./package.sh
set -eu
cd "$(dirname "$0")"
version=$(cargo metadata --no-deps --format-version 1 |
    sed -n 's/.*"name":"capio-tools","version":"\([^"]*\)".*/\1/p')
out=target/package
mkdir -p "$out"
case $(uname -s) in
Darwin)
    command -v rsvg-convert >/dev/null || {
        echo "package.sh: rsvg-convert is needed for the icon: brew install librsvg" >&2
        exit 1
    }
    cargo build --release
    packaging/macos.sh target/release/capio-tools "$version" "$out/capio-tools.app"
    echo "$out/capio-tools.app"
    ;;
*)
    echo "package.sh: packaging for $(uname -s) is not here yet" >&2
    exit 1
    ;;
esac
