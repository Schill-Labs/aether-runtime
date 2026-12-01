#!/bin/sh
set -eu

if [ "$(uname -s)-$(uname -m)" != Darwin-arm64 ] || [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
    echo "Usage on Apple silicon macOS: $0 <output-dir> [exported-scene.json]" >&2
    exit 2
fi

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
root=$(CDPATH='' cd -- "$here/../../.." && pwd)
metal="$root/platforms/apple/macos/metal"
mkdir -p "$1"
out=$(CDPATH='' cd -- "$1" && pwd)
app="$out/AetherNativeOrbRush.app"
if [ -e "$app" ]; then
    echo "Output already exists: $app" >&2
    exit 1
fi
stage=$(mktemp -d "$out/.orbrush.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
trap 'exit 1' HUP INT TERM
bundle="$stage/AetherNativeOrbRush.app"
mkdir "$bundle"

if [ "$#" -eq 2 ]; then
    cp "$2" "$bundle/orb-rush-metal.json"
else
    node --experimental-strip-types "$metal/export-scene.mjs" "$bundle/orb-rush-metal.json"
fi

export SDKROOT=$(xcrun --sdk iphonesimulator --show-sdk-path)
export IPHONEOS_DEPLOYMENT_TARGET=16.0
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/cargo}"
mkdir -p "$CARGO_TARGET_DIR"
CARGO_TARGET_DIR=$(CDPATH='' cd -- "$CARGO_TARGET_DIR" && pwd)
(cd "$root" && cargo build --locked --release -p aether-apple-orb-rush --target aarch64-apple-ios-sim)
bridge="$CARGO_TARGET_DIR/aarch64-apple-ios-sim/release/libaether_apple_orb_rush.a"
xcrun --sdk iphonesimulator swiftc -swift-version 6 -O -parse-as-library \
    -target arm64-apple-ios16.0-simulator -sdk "$SDKROOT" \
    -import-objc-header "$metal/bridge/OrbRushBridge.h" "$metal/OrbRush.swift" \
    "$here/OrbRushApp.swift" "$bridge" -liconv -o "$bundle/AetherNativeOrbRush"
cp "$here/Info.plist" "$metal/Scene.metal" "$bundle/"
plutil -lint "$bundle/Info.plist"
mv "$bundle" "$app"
printf '%s\n' "$app"
