# Orb Rush MetalFX preview

This native macOS preview exports the shipped Orb Rush scene through Aether's Three.js prefab, material, and ground builders. It rasterizes the exported geometry into 640 × 360 HDR color, depth, and motion targets, then runs MetalFX temporal upscaling to 1280 × 720. The preview uses its own lighting and camera navigation. The WKWebView app remains the default Apple game.

From the repository root on a Mac with Node.js 22.12 or later, Xcode 27.1, and a MetalFX temporal-capable GPU, run the following.

~~~sh
npm ci
metal=platforms/apple/macos/metal
node --experimental-strip-types "$metal/export-scene.mjs" /tmp/orb-rush-metal.json
xcrun --sdk macosx swiftc -swift-version 6 -O -parse-as-library "$metal/OrbRush.swift" -o /tmp/aether-orb-rush-metal
/tmp/aether-orb-rush-metal /tmp/orb-rush-metal.json "$metal/Scene.metal" /tmp/orb-rush-metalfx.png
~~~

Pass --window in place of the PNG path to open the native Metal window. Use WASD to move and the arrow keys to look. Pass --window-smoke to check the Metal drawable presentation callback and exit.

On Apple M5, the capture rendered four frames from the exported scene. Readback found 156,137 depth-covered pixels, the same number of pixels with nonzero motion, and a finite HDR peak of 1.8759766. The existing Apple game provides the playable Orb Rush loop, animations, and effects.
