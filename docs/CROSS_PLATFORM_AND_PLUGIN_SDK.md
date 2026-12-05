# AetherEngine Cross-Platform Export, Multiplayer & Plugin SDK v1

## 1. Plugin System (`aether_core::plugin`, `aether-plugin-sdk`)
There is no WASM plugin tier. Earlier text claimed WASM plugins; the workspace has no WASM runtime, so none exist. The sandboxed tier is a reserved slot (work package X2).
- **Manifest** (`aether-plugin.json`): id, semver version, engine range, dependencies with version constraints (optional ones allowed), capabilities, per-target and per-OS gating (editor, client, dedicated server), entry points.
- **Three tiers, one registry** (`PluginRegistry`): static Rust plugins (implement `AetherPlugin`), native C-ABI plugins (`.dll`/`.so`/`.dylib`, ABI v2, legacy v1 still loads), and a sandbox slot that reports "not available" until X2.
- **Native ABI**: append-only `AetherHostV2` / `AetherPluginV2` tables carrying `struct_size` and `abi_version`; entry symbol `aether_plugin_entry`. The C header is generated: `crates/aether-plugin-sdk/include/aether_plugin.h`. Rust authors use `aether-plugin-sdk` (`Plugin` trait, `export_plugin!`).
- **Host API**: log, register tick systems (pre_update/update/post_update), register agent/MCP tools, read and write the scene through handles, register asset importers. Systems run through a scheduling shim until the engine scheduler (WP1) takes over registration.
- **Capabilities**: `world.read`, `world.write`, `systems.register`, `tools.register`, `assets.import`, `editor.ui`, `render.pass`, `audio.dsp`, `net.http:<host>`. Effective permissions are the declared set intersected with what the project grants; refused calls are counted and return an error code.
- **Lifecycle**: resolved in dependency order (backtracking semver resolver, clear errors, `aether-plugins.lock`), initialised and ticked by both the editor and `aether-player`, shut down in reverse. A faulting plugin is disabled together with its dependents; the rest keep running.
- **Hot reload**: native plugins are loaded from a shadow copy; `save_state`/`load_state` carry state across the swap, a failed reload rolls back, and the measured time is reported.
- **Signing**: Ed25519 (the verifier shared with the license system). Packages carry a detached signature over the manifest and file digests. Unsigned plugins load only when the project setting `allow_unsigned` is on.
- **Project settings**: `aether-plugins.json` stores enable/disable per project. Shipped players open it read-only.
- **Studio and agents**: the Plugins panel (Ship panel, `Plugins` button) lists, enables, disables and reloads. MCP tools: `native_plugins_list`, `native_plugins_reload`, `native_plugins_enable`, `native_plugins_disable`, `native_plugin_call`.
- **Samples**: `examples/plugins/sample-native` (native), `aether_core::plugin::stats::StatsPlugin` (static, read-only scene stats).

## 2. Multiplayer Dedicated Server & Client Workflow
- Attach `NetworkReplicationComponent` (`replicated`, `owner_peer`, `sync_transform`, `sync_rate_hz`, `interpolation_ms`) to any `UnifiedEntity` in `.aether` scenes or via Studio's **Ship → Toggle Replicate** button.
- Launch a dedicated server:
  ```powershell
  aether-player.exe --pak MyGame.apak --dedicated-server 127.0.0.1:7777
  ```
- Connect local or remote clients:
  ```powershell
  aether-player.exe --pak MyGame.apak --connect 127.0.0.1:7777 --player-name Player1
  ```

## 3. Cross-Platform Standalone Export & Installers
- **One-Click Standalone Export** (Studio **Ship** panel or MCP `native_export_standalone`): packages `game.apak` + `aether-player` binary + launcher + `game_manifest.json` with zero editor code.
- **Multi-Target Export**:
  ```powershell
  .\scripts\export-cross-platform.ps1 -Target windows-x64 -PakPath .\MyGame.apak -GameName MyGame
  ```
  Supported targets: `windows-x64` (DX12), `linux-x64` (Vulkan), `macos-arm64` (Metal), `android` (Vulkan), `ios` (Metal), `wasm-webgpu` (WebGPU). The script stages an export folder (`.apak`, launcher script, `export_manifest.json`); only `windows-x64` also copies a built `aether-player.exe`. The other targets need an `aether-player` build for that platform, and the `android` and `wasm-webgpu` targets have no player build in this repository.
- **Windows MSIX / Inno Setup Installer Staging**:
  ```powershell
  .\scripts\build-installer.ps1 -Version 0.1.0
  ```
