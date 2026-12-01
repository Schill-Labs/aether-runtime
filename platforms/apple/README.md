# Aether for Apple platforms

This profile packages the production Aether game and its scenes, WebAssembly, and agent schemas into a Capacitor iOS app. The project targets iPhone and iPad on iOS or iPadOS 15 and later. It uses the Aether icon and starts Orb Rush on launch. An explicit `first` or `boot` URL option keeps the browser’s first-session behavior. The optional `goal` query selects an existing playable scene. [Capacitor iOS requirements](https://capacitorjs.com/docs/v8/ios)

The optional [native macOS MetalFX preview](macos/metal/README.md) renders the exported Orb Rush meshes and supports camera navigation. The packaged game uses the existing WKWebView runtime for gameplay.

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

## Build the macOS app

Use a Mac with Node.js 22.12 or later and the Xcode command-line tools. Run these commands from the repository root.

```sh
npm ci
npm --prefix platforms/apple run build:macos
open 'platforms/apple/macos/dist/Aether Game.app'
```

The standalone AppKit app uses the same offline game assets in a WebKit view. It targets macOS 14 or later and builds for the architecture of the Mac running the command. The bundle is for local use. Distribution signing and notarization are separate steps.

With a Mac desktop session active, run the startup smoke check using `'platforms/apple/macos/dist/Aether Game.app/Contents/MacOS/AetherGame' --smoke`. It checks that the app automatically launches Orb Rush, renders the scene, moves the player, and loads the bundled WebAssembly.
