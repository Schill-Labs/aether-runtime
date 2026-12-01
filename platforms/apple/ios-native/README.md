# Native Orb Rush for iPhone and iPad

Both iOS builds use the same Metal renderer, Rust Orb Rush scene, and asset exporter as the [native macOS window](../macos/metal/README.md). Use the touch buttons to move and drag the scene to look around.

## iPhone or iPad

Build on a Mac with Xcode and its iOS device SDK. The bundle targets arm64 on iOS and iPadOS 16 or later and declares both device families.

~~~sh
rustup target add aarch64-apple-ios --toolchain 1.99.1
npm ci
RUSTUP_TOOLCHAIN=1.99.1 sh platforms/apple/ios-native/build-device.sh /tmp/aether-native-device
~~~

The script builds /tmp/aether-native-device/AetherNativeOrbRush.app. An exported scene JSON is an optional second argument. To build a signed development bundle in one step, supply these environment variables before running the same command.

| Variable | Value |
| --- | --- |
| AETHER_IOS_BUNDLE_ID | Your development App ID's bundle identifier |
| AETHER_IOS_SIGN_IDENTITY | Installed Apple Development signing identity |
| AETHER_IOS_PROFILE | Development provisioning profile covering the App ID and device |
| AETHER_IOS_ENTITLEMENTS | Entitlements plist matching that identity and profile |

When the signing inputs are omitted, the device bundle is unsigned. For a signed build, use Xcode Device Hub or the following on the paired device.

~~~sh
xcrun devicectl device install app --device DEVICE_ID /tmp/aether-native-device/AetherNativeOrbRush.app
~~~

Enable Developer Mode on the device. See [Apple's development provisioning instructions](https://developer.apple.com/help/account/provisioning-profiles/create-a-development-provisioning-profile) and [paired-device setup](https://developer.apple.com/documentation/xcode/running-your-app-on-simulated-or-physical-devices).

## Apple silicon simulator

~~~sh
rustup target add aarch64-apple-ios-sim --toolchain 1.99.1
npm ci
RUSTUP_TOOLCHAIN=1.99.1 sh platforms/apple/ios-native/build-simulator.sh /tmp/aether-native-ios
xcrun simctl install booted /tmp/aether-native-ios/AetherNativeOrbRush.app
xcrun simctl launch booted com.aetherruntime.nativeorbrush
~~~

Pass --smoke after the bundle identifier to send the forward button's touch-down action and check for a win. The app logs the actual render backend, player and goal IDs, and completion of the Metal command for the winning frame. Use simctl io screenshot to inspect the result.

The tested Xcode 27.1 simulator SDK renders at native resolution because it lacks an importable MetalFX module. Device builds choose MetalFX when the SDK exposes it and the GPU supports it, with the native-resolution renderer available on other devices. An iPhone or iPad build, install, and play test require Xcode's device SDK and real hardware.
