#!/bin/sh
set -eu

if [ "$(uname -s)" != Darwin ]; then
    echo 'The macOS export requires a Mac with the Xcode command-line tools.' >&2
    exit 1
fi

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
web="$here/../www"
if [ ! -s "$web/index.html" ] || [ ! -s "$web/scenes/agent_demo.json" ] || [ ! -s "$web/wasm/physics.wasm" ]; then
    echo 'Stage the game first with npm --prefix platforms/apple run stage.' >&2
    exit 1
fi

out="$here/dist"
mkdir -p "$out"
stage=$(mktemp -d "$out/.build.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
trap 'exit 1' HUP INT TERM
name='Aether Game.app'
contents="$stage/$name/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
cp "$here/Info.plist" "$contents/Info.plist"
ditto "$web" "$contents/Resources/www"
xcrun --sdk macosx swiftc -swift-version 6 -O -target "$(uname -m)-apple-macos14.0" \
    -parse-as-library "$here/AetherGame.swift" -o "$contents/MacOS/AetherGame"

rm -rf "$out/$name"
mv "$stage/$name" "$out/$name"
printf '%s\n' "$out/$name"
