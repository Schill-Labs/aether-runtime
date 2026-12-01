#!/bin/sh
set -eu

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
    echo "Usage on macOS: $0 <iphoneos|iphonesimulator> <output-dir> [exported-scene.json]" >&2
    exit 2
fi

sdk=$1
shift
case "$sdk" in
    iphoneos)
        rust_target=aarch64-apple-ios
        swift_target=arm64-apple-ios16.0
        bundle_platform=iPhoneOS
        ;;
    iphonesimulator)
        rust_target=aarch64-apple-ios-sim
        swift_target=arm64-apple-ios16.0-simulator
        bundle_platform=iPhoneSimulator
        ;;
    *)
        echo "Expected iphoneos or iphonesimulator" >&2
        exit 2
        ;;
esac

if [ "$(uname -s)" != Darwin ]; then
    echo "This build requires macOS with Xcode and the $sdk SDK" >&2
    exit 2
fi
if [ "$sdk" = iphonesimulator ] && [ "$(uname -m)" != arm64 ]; then
    echo "The simulator build requires an Apple silicon Mac" >&2
    exit 2
fi
if [ "$#" -eq 2 ] && [ ! -f "$2" ]; then
    echo "Scene export not found: $2" >&2
    exit 2
fi

bundle_id=com.aetherruntime.nativeorbrush
identity=
if [ "$sdk" = iphoneos ]; then
    bundle_id=${AETHER_IOS_BUNDLE_ID:-$bundle_id}
    case "$bundle_id" in
        *[!a-zA-Z0-9.-]*) echo "Invalid iOS bundle identifier: $bundle_id" >&2; exit 2 ;;
    esac
    identity=${AETHER_IOS_SIGN_IDENTITY:-}
    profile=${AETHER_IOS_PROFILE:-}
    entitlements=${AETHER_IOS_ENTITLEMENTS:-}
    if [ -n "$identity$profile$entitlements" ]; then
        if [ -z "$identity" ] || [ ! -f "$profile" ] || [ ! -f "$entitlements" ]; then
            echo "Signing requires AETHER_IOS_SIGN_IDENTITY, AETHER_IOS_PROFILE and AETHER_IOS_ENTITLEMENTS" >&2
            exit 2
        fi
        plutil -lint "$entitlements" >/dev/null
    fi
fi

SDKROOT=$(xcrun --sdk "$sdk" --show-sdk-path)
export SDKROOT
export IPHONEOS_DEPLOYMENT_TARGET=16.0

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

if [ -n "${AETHER_IOS_PREBUILT_DIR:-}" ]; then
    bridge="$AETHER_IOS_PREBUILT_DIR/$rust_target/release/libaether_apple_orb_rush.a"
    if [ ! -f "$bridge" ]; then
        echo "Prebuilt Rust bridge not found: $bridge" >&2
        exit 2
    fi
else
    CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$out/cargo}"
    mkdir -p "$CARGO_TARGET_DIR"
    CARGO_TARGET_DIR=$(CDPATH='' cd -- "$CARGO_TARGET_DIR" && pwd)
    export CARGO_TARGET_DIR
    (cd "$root" && cargo build --locked --release -p aether-apple-orb-rush --target "$rust_target")
    bridge="$CARGO_TARGET_DIR/$rust_target/release/libaether_apple_orb_rush.a"
fi
xcrun --sdk "$sdk" swiftc -swift-version 6 -O -parse-as-library \
    -target "$swift_target" -sdk "$SDKROOT" \
    -import-objc-header "$metal/bridge/OrbRushBridge.h" "$metal/OrbRush.swift" \
    "$here/OrbRushApp.swift" "$bridge" -liconv -o "$bundle/AetherNativeOrbRush"
sed -e "s|<string>iPhoneSimulator</string>|<string>$bundle_platform</string>|" \
    -e "s|<string>com.aetherruntime.nativeorbrush</string>|<string>$bundle_id</string>|" \
    "$here/Info.plist" > "$bundle/Info.plist"
cp "$metal/Scene.metal" "$bundle/"
plutil -lint "$bundle/Info.plist"
if [ -n "$identity" ]; then
    cp "$profile" "$bundle/embedded.mobileprovision"
    codesign --force --sign "$identity" --entitlements "$entitlements" "$bundle"
    codesign --verify --strict "$bundle"
fi
mv "$bundle" "$app"
printf '%s\n' "$app"
