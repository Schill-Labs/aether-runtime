# AetherEngine Cross-Platform Export, Multiplayer & Plugin SDK v1

## 1. Stable Plugin ABI v1 (`aether_core::plugin_abi`)
- **ABI Version**: `AETHER_PLUGIN_ABI_VERSION = 1`
- **C-ABI Structs**: `#[repr(C)] AetherPluginDescriptor` and `#[repr(C)] AetherHostApiV1` for native `.dll`/`.so`/`.dylib` and WASM plugins.
- **Rust Trait & Lifecycle**: Implement `aether_core::AetherPlugin` (`info`, `on_load`, `on_tick`, `on_unload`) and register via `PluginRegistry::register`. Incompatible ABI versions are rejected deterministically.
- **Capability Flags (`plugin_caps`)**: `SCENE_READ`, `SCENE_WRITE`, `RENDER_PASS`, `EDITOR_PANEL`, `MCP_TOOL`, `AUDIO_DSP`.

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
