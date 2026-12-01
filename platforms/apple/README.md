# Aether for iPhone and iPad

This profile packages the production Aether game and its scenes, WebAssembly, and agent schemas into a Capacitor iOS app. The project targets iPhone and iPad on iOS or iPadOS 15 and later. It uses the Aether icon and starts Orb Rush on launch. An explicit `first` or `boot` URL option keeps the browser’s first-session behavior. The optional `goal` query selects an existing playable scene. [Capacitor iOS requirements](https://capacitorjs.com/docs/v8/ios)

## Stage and copy the game

From the repository root with Node.js 22.12 or later:

```sh
npm ci
npm --prefix platforms/apple ci
npm --prefix platforms/apple run copy:ios
```

The copy command builds the game into `platforms/apple/www` and puts the packaged assets in `platforms/apple/ios/App/App/public`. Staging works on Windows. The app uses local assets and needs no game server. `npm --prefix platforms/apple run sync:ios` also refreshes the native Swift package integration. [Capacitor Swift Package Manager workflow](https://capacitorjs.com/docs/v8/ios/spm)

## Build and run on Apple hardware

Use a Mac with Xcode 26 or later. Run `npm --prefix platforms/apple run open:ios`, then select the App scheme and an iPhone or iPad simulator. For a device build, select your Apple development team in Signing & Capabilities. Check that the development bundle identifier `com.aetherruntime.game` matches your provisioning details.

The iPhone and iPad app can also be made available on supported Apple-silicon Macs through App Store Connect. A standalone macOS app is a separate target. Windows verification covers the generated Xcode project, assets, and browser gameplay at a phone viewport. An Xcode build and device verification require a Mac. [Apple on iPhone and iPad apps for Mac](https://developer.apple.com/help/app-store-connect/manage-your-apps-availability/manage-availability-of-iphone-and-ipad-apps-on-macs-with-apple-silicon/)
