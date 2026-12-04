# AetherEngine (`aether-runtime`)

**Native AAA 3D game engine, desktop Studio IDE, standalone Player, and AI-agent MCP host in Rust + wgpu (DX12 / Vulkan / Metal).**

~35 MB native executable · 0% royalty · Hardware Ray Tracing & ReSTIR DI/GI · Pure-Rust DLSS 3.10 / FSR 3.1 / XeSS 2.0 FFI · Authoritative Binary UDP Multiplayer · Hot-Reloadable C-ABI v1 Plugins.

---

## Quick Start

### Option 1 — Download Prebuilt Release (Windows x64, Zero Build Required)
1. Download from [Releases (`v2.0.0`)](https://github.com/Schill-Labs/aether-runtime/releases/latest):
   - **`AetherEngine-v2.0.0-windows-x64.zip`** — Full Portable Suite (Engine + Native Studio + Host + Player + ETAS v11 Networking + Pipeline + Harness v1.2).
   - **`AetherStudio-Setup-2.0.0-x64.exe`** — Windows x64 Inno Setup Installer (Start Menu, Desktop shortcut, `.aether`/`.apak` file associations).
   - **`AetherStudio-2.0.0-x64.msix`** — Windows 11 MSIX Package.
2. Unzip the portable suite (or run the installer) and double-click:
   - **`Launch Aether Studio.cmd`** — Native Win32 + DX12 Studio IDE (`--dx12 --ray-shadows --ultra`).
   - **`Start Local Agent Host.cmd`** — Starts `aether-host.exe` on `http://127.0.0.1:8088` (Browser Studio + MCP API).
   - **`Aether Pipeline Doctor.cmd`** / **`New Aether Game Project.cmd`** — Windows Pipeline diagnostics & project scaffolder.

### Option 2 — Clone & Run From Source
Prerequisites: [Rust](https://rustup.rs/) (toolchain is automatically pinned by [`rust-toolchain.toml`](./rust-toolchain.toml), MSRV **1.90**) and a DX12 / Vulkan / Metal GPU.

```powershell
git clone https://github.com/Schill-Labs/aether-runtime.git
cd aether-runtime

# Launch Native Desktop Studio (DX12 + Hardware Ray Tracing + Ultra Cinema)
cargo run --release --bin aether-studio -- --dx12 --ray-shadows --ultra
```

#### Launch Browser Studio & AI-Agent MCP Server (`http://127.0.0.1:8088`)
```powershell
cargo run --release --bin aether-host -- --http 127.0.0.1:8088 --dx12 --ray-shadows --taa
```
The control plane has no login on loopback. To expose it on a LAN, bind a non-loopback address and set `AETHER_HOST_TOKEN` (e.g. `$env:AETHER_HOST_TOKEN="<long random string>"` then `--http 0.0.0.0:8088`); clients must send `Authorization: Bearer <token>` on every route except `GET /health` and `GET /agent/tools.json`. If no token is set on a non-loopback bind, the host generates one and prints it once to stderr.

#### Run Standalone Games & Local Binary UDP Multiplayer
```powershell
# Terminal 1 — Authoritative UDP Dedicated Server (ETAS v11, tickless)
cargo run --release --bin aether-player -- --dedicated-server 127.0.0.1:7777

# Terminal 2 & 3 — Connected Players (WASD + Space, live remote avatars & interpolation)
cargo run --release --bin aether-player -- --connect 127.0.0.1:7777 --player-name Player1 --dx12
cargo run --release --bin aether-player -- --connect 127.0.0.1:7777 --player-name Player2 --dx12
```

#### Compile & Hot-Reload a Native C-ABI v1 Plugin
```powershell
mkdir plugins -Force | Out-Null
rustc --crate-type cdylib -O examples/plugins/hello_aether_plugin.rs -o plugins/hello_aether_plugin.dll
```
Click **`Plugins`** in Studio's `Ship` toolbar (or call MCP `native_plugins_reload`). Recompiling over the same `.dll` while Aether is running triggers live shadow-copy hot reload with zero restart.

#### Windows Pipeline, Companion DCCs & Custom Game Harness (`pipeline/`)
All pipeline & harness tooling is bundled directly in [`pipeline/`](./pipeline/) and wired into native Studio's **`Ship`** panel buttons:
```powershell
# Probe GPU VRAM, release EXEs, Blender, ComfyUI, Ollama, Material Maker, Inno Setup, Windows SDK
.\pipeline\aether-pipeline.cmd doctor --json

# Switch 16 GB VRAM profiles cleanly (studio_rt | comfyui_pbr | forge3d_3d | ollama_llm)
.\pipeline\aether-pipeline.cmd vram-switch studio_rt

# Scaffold a new project + HARNESS Protocol v1.2 verification suite
.\pipeline\aether-pipeline.cmd new-project MyGame --dir "$env:USERPROFILE\Documents\AetherProjects" --template fps

# Run HARNESS Protocol v1.2 gate & fast verification
.\pipeline\aether-harness.cmd gate --project .
.\pipeline\aether-harness.cmd verify --fast --project .

# Build full Windows Portable Suite + Inno Setup .exe + MSIX package
powershell -ExecutionPolicy Bypass -File .\pipeline\build_windows_suite.ps1
```

---

## Core Capabilities

| Subsystem | Highlights |
|-----------|------------|
| **Ultra Cinema Rendering** (`aether-render`) | Hardware RT Shadows, Multi-Bounce RT GI, RT Glossy Reflections (SVGF), RTAO, Volumetric RT God-Rays, ReSTIR DI/GI (reservoir resampling) + a progressive multi-bounce Path Tracer with temporal reprojection and an SVGF-style bilateral denoiser, Bruneton Physical Sky + 8-step Volumetric Cumulus Clouds, Beer-Lambert OIT Glass, Shoreline Water Foam, CinemaPost (Auto-Exposure, Karis Bloom, Anamorphic, DoF, Motion Blur, SSSS, AgX) |
| **Pure-Rust Hardware Upscaling** | Runtime DLL-loading DX12 FFI written in Rust (no C++ build step; the optional `amd-fsr` / `nvidia-dlss` / frame-generation cargo features instead compile C++ shims against the vendor SDKs) for **NVIDIA DLSS 3.10** (`sl.interposer.dll` / `nvngx_dlss.dll`), **AMD FSR 3.1** (`amd_fidelityfx_loader_dx12.dll`), and **Intel XeSS 2.0** (`libxess.dll`), with built-in zero-DLL **Aether TSR + RCAS** fallback on every DX12 / Vulkan / Metal GPU |
| **Virtualized Geometry** | 64 KB Meshlet Cluster DAG with continuous screen-space error LOD cut, GPU compute culling (`DrawIndexedIndirect`), and an `.apak` page format with strict-budget LRU residency tracking (`MeshletPageStreamer`; live disk streaming / GPU page upload is planned) |
| **Native Desktop Studio** (`aether-studio`) | 5 Starter Game Templates (default **Photoreal Courtyard Showcase**), interactive **Material Graph** (`Mat` — draggable nodes, Bezier pin wiring, Naga WGSL compiler, shaded preview sphere), **Animation Sequencer** (`Anim` — playhead scrubbing, draggable keyframes, 52-FACS + IK), **Live Viewport Terrain Sculpt & Foliage Paint** (`Terr` — raycast brush cursor), **Ship / Porter / MP PIE / Plugin Hub** (`Ship`), and **CineCamera** (`Cine`) |
| **Multiplayer & Physics** (`aether-core`, `aether-player`) | Authoritative UDP `DedicatedServer` + `NetSession` (`aether-core::netcode`: quantized delta snapshots, client prediction & reconciliation) and the ETAS v11 tickless sealed-UDP server behind `aether-player --dedicated-server`, `parry3d` + SoA physics, `rerecast` 3D navmesh, `cpal`/`symphonia` HRTF spatial audio |
| **AI-Agent & MCP Native** (`aether-host`, `aether-agent`) | Full HTTP/stdio MCP tool surface (`/aether/call`, `/agent/tools.json`), deterministic `world_hash`, undo transactions, Unity/Unreal project porting, one-click encrypted `.apak` standalone export |
| **Cross-Platform & Installers** | [`scripts/build-installer.ps1`](./scripts/build-installer.ps1) (MSIX + Inno Setup), [`scripts/export-cross-platform.ps1`](./scripts/export-cross-platform.ps1) (stages a per-target export folder for `windows-x64`, `linux-x64`, `macos-arm64`, `android`, `ios`, `wasm-webgpu`: `.apak`, launcher and manifest; only `windows-x64` copies a built `aether-player.exe`, other targets need a player build for that platform), [`docs/CROSS_PLATFORM_AND_PLUGIN_SDK.md`](./docs/CROSS_PLATFORM_AND_PLUGIN_SDK.md) |

### Optional Hardware Upscaler SDKs
AetherEngine runs out of the box with zero external DLLs using built-in **Aether TSR + RCAS**. To enable native Tensor-Core / vendor DLL upscaling on Windows DX12, drop the vendor redistributables beside the executable, into `./sdks/`, or point `AETHER_SDK_DIR` to them:
- **NVIDIA DLSS 3.10 / Streamline**: `sl.interposer.dll`, `sl.common.dll`, `sl.dlss.dll`, `nvngx_dlss.dll`
- **AMD FidelityFX FSR 3.1**: `amd_fidelityfx_loader_dx12.dll`, `amd_fidelityfx_upscaler_dx12.dll`
- **Intel XeSS 2.0**: `libxess.dll`

---

## Verification & Benchmarks

```powershell
# Workspace lint & unit tests
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --release --locked -p aether-core --lib plugin_abi
cargo test --release --locked -p aether-player
cargo test --release --locked -p aether-studio --lib
cargo test --release --locked -p aether-host --lib mcp_schemas

# Agent & rendering benchmarks
cargo bench-agent
cargo bench-stability
cargo bench -p aether-render --bench density_fps -- --json
```

See [`docs/rendering-benchmarks.md`](./docs/rendering-benchmarks.md), [`docs/engine-competitors.md`](./docs/engine-competitors.md), and [`COMPETITIVE.md`](./COMPETITIVE.md) for detailed comparisons.

## License

- **Dual MIT OR Apache-2.0** — [`LICENSE-MIT`](./LICENSE-MIT), [`LICENSE-APACHE`](./LICENSE-APACHE).
- Commercial / hosted SaaS terms — [`COMMERCIAL.md`](./COMMERCIAL.md).
