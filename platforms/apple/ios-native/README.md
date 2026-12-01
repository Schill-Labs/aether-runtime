# Native Orb Rush for iOS Simulator

The UIKit window uses the same Rust OrbRushScene and asset exporter as the macOS Metal window. Touch buttons drive the shared player input. Drag the scene to look around.

Use an Apple silicon Mac with Xcode and Rust 1.99.1. Install the Rust aarch64-apple-ios-sim target for your toolchain and the repository's Node packages before building.

~~~sh
rustup target add aarch64-apple-ios-sim --toolchain 1.99.1
npm ci
RUSTUP_TOOLCHAIN=1.99.1 sh platforms/apple/ios-native/build-simulator.sh /tmp/aether-native-ios
xcrun simctl install booted /tmp/aether-native-ios/AetherNativeOrbRush.app
xcrun simctl launch booted com.aetherruntime.nativeorbrush
~~~

Pass --smoke to simctl launch after the bundle identifier to send the forward button's touch-down action and check for a win. The app logs the actual render backend, player and goal IDs, and completion of the Metal command for the winning frame. Use simctl io screenshot to inspect the result.

The iPhone Simulator SDK in Xcode 27.1 lacks an importable MetalFX module. The simulator app renders directly at its selected drawable size. This profile targets arm64 simulators. The existing Capacitor profile remains the Apple game export for devices.
