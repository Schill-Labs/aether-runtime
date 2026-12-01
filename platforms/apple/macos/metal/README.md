# Native Orb Rush with MetalFX

The native macOS window plays Orb Rush using the shared Rust OrbRushScene and ToolRuntime. It draws Aether's exported prefab and material geometry with native lighting, cross-frame entity identities, and MetalFX temporal upscaling from 640 × 360 to 1280 × 720. The WKWebView app remains the default Apple game.

The verified toolchains are Rust 1.99.1 and Xcode 27.1. Run the following from the repository root on a Mac with a MetalFX temporal-capable GPU and Node.js 22.12 or later.

~~~sh
npm ci
metal=platforms/apple/macos/metal
node --experimental-strip-types "$metal/export-scene.mjs" /tmp/orb-rush-metal.json
cargo build --locked --release -p aether-apple-orb-rush
xcrun --sdk macosx swiftc -swift-version 6 -O -parse-as-library \
  -import-objc-header "$metal/bridge/OrbRushBridge.h" "$metal/OrbRush.swift" \
  "${CARGO_TARGET_DIR:-target}/release/libaether_apple_orb_rush.a" -liconv \
  -o /tmp/aether-orb-rush-metal
/tmp/aether-orb-rush-metal /tmp/orb-rush-metal.json "$metal/Scene.metal" --window
~~~

Use WASD to move toward the orb and the arrow keys to look. The window displays the shared runtime's goal distance and win state. Pass a PNG path in place of --window for an authored-camera capture.

Pass --window-smoke followed by an optional PNG path to hold W through the preview's key responder. The smoke check verifies stable player and goal IDs, moved player and camera, a win from ToolRuntime, and presentation of the winning MetalFX drawable.
