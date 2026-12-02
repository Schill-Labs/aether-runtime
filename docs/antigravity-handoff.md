# Aether Runtime handoff for Antigravity

Start from `codex/browser-boot` in `daschill/aether-runtime`. The integrated code through `8fa5330` includes the Apple build entrypoints, the browser Studio, native HDR Studio with authored floor visibility and glTF normal maps, hardware sun shadows, and native Orb Rush with optional AMD, NVIDIA, and Intel providers.

## Continue on MikeTest

The reference Windows checkout is `C:/Users/mikes/Projects/AetherEngine/engine`. Local SDKs, recordings, GPU captures, and release archives are under the sibling `sdks` and `evidence` directories. The RTX 5060 Ti runs the hardware tests. Run desktop graphics and vendor swapchain tests in the interactive desktop session. Keep one GPU workload active at a time. The tracked Graphify index is in `graphify-out`.

The user requires strict **1:1 comparisons**. Match the observed geometry and material inputs, camera path, lights and decoded sky, dynamic lighting and shadows, every active effect, color and exposure, render/output resolution, history and warmup, presentation, and start/end timer scope. The older Studio measurements diagnose individual paths. They used different workloads and cannot support a speed ranking. Use the gate from the Sponza checkpoint before reporting a comparison. Native temporal AA and dynamic indirect lighting remain gaps against the observed Unreal profile.

## Verification and evidence

- On MikeTest, `8fa5330` built both native examples with all features. The integrated release library tests passed with 4 host and 18 render tests, plus one ignored hardware-only test. The exact integrated desktop smoke remains pending. See `evidence/aether-native-studio-parity`.
- Floor and signed tangent-space normal maps passed individual DX12 and Vulkan correctness checks. See [floor checks](native-studio-floor.md), [native Studio checks](native-textured-studio.md), and the MikeTest evidence folders `aether-native-studio-floor` and `aether-native-normal-maps`.
- A native Orb Rush build reported 120 rendered frames and 120 Streamline-generated frames across 240 presents in a foreground DX12 window. See the [build and launch recipe](rendering-benchmarks.md) and `evidence/nvidia-streamline-fg/orb-rush-window-diag.json`. Moving-input image quality and latency still need validation. The AMD generated-frame readback has its own [midpoint test](fsr-framegen-quality.md).
- Apple Swift/Metal sources and device/simulator build scripts are under [platforms/apple](../platforms/apple). The Rust arm64 bridges were built and inspected on MikeTest. Xcode linking, signing, and physical-device testing remain pending. The staged Apple source archive is under `evidence/apple-native-device/delivery`.

## Checkpoint branches

| Branch | Status / Resume point |
| --- | --- |
| `codex/native-ray-skylight` | **Integrated** into `codex/browser-boot`. Dynamic diffuse skylight visibility (`set_ray_traced_skylight_samples`, 0–64 rays, IGN + golden-ratio temporal rotation when TAA is active) plus hardware ray-traced specular reflections (`set_ray_traced_reflections`, 0–8 rays). Verified on RTX 5060 Ti Vulkan: mirror reflection occlusion `606 -> 0`, moving skylight blocker `[351, 546] <-> [546, 351]`, and 720p Photoreal Studio 4-ray temporal skylight + 1-ray RT reflections + TAA at `0.283 ms` PBR / `0.368 ms` total (**6.1x faster PBR** vs `1.740 ms` 32-ray static). |
| `codex/native-temporal-aa` | **Integrated** into `codex/browser-boot`. Halton-jittered depth-rejected TAA resolve (`TaaGpu`, `set_temporal_aa`, `open_offscreen_taa_on_adapter`, `SurfaceRenderer::open_pbr_taa`, `dx12_present --taa`), verified on RTX 5060 Ti Vulkan and DX12 (`0 -> 2,402` static edge smoothing, `0` trailing/disocclusion/camera-cut error, `0.038 ms` DX12 / `0.049 ms` Vulkan resolve cost). |
| `codex/unreal-sponza-traversal` | **Integrated** into `codex/browser-boot`. Strict 1:1 comparison preflight gate (`scripts/bench-render-match/preflight_test.py`, 6/6 passing) plus live Aether `aether.render-observation/1` emitter (`textured_studio --strict-capture`, verified positive `eligible: true` across independent runs and negative rejection on mismatched TAA). |
| `codex/intel-xefg` | **Integrated** into `codex/browser-boot` (`intel-xess-framegen` feature: `crates/aether-render/src/intel_framegen.rs`, `native/intel_framegen_dx12.cpp`, `dx12_present --xess-framegen`). Verified on RTX 5060 Ti DX12 (`libxess_fg.dll 1.3.1` + `libxell.dll 1.3.2`, `max_supported_interpolations: 1`, 29 interpolated frames logged across 30 rendered frames; unoccluded foreground session still needed to verify `DXGI_STATUS_OCCLUDED`-free present counters). |

## From-Scratch Graphics, FrameGen, Asset Import, Game Porting, and MCP/Studio Milestones

- **`c5de04c` — HW RT 1-Bounce GI, Hit-Shaded Specular Reflections & ACES Filmic**: `BounceMaterial` SSBO + `skylight_gi_radiance` + `specular_hit_radiance` (`crates/aether-render/src/ray_shadows.rs`, `pbr.rs`, `taa.rs`, `taa.wgsl`), verified emissive GI floor bleed (`gi_off: 0 -> gi_on: 33`) and colored mirror hits.
- **`3b02cb4` — Aether Cross-Platform Compute Multi-FrameGen (2×/3×/4×)**: `crates/aether-render/src/aether_fg.rs`, `aether_fg.wgsl`, `examples/aether_fg_quality.rs`, verified >56% RMSE reduction vs linear blend on both Vulkan (`0.855 ms`) and DX12 (`0.850 ms`) across 2× and 4× (`0.25 / 0.50 / 0.75`).
- **`682785e` + `7a21b2e` — Legal Asset Importer & Pure-Rust Parallel Baseline JPEG Decoder**: `crates/aether-host/src/asset_import.rs` + `crates/aether-host/src/jpeg.rs` (zero external runtime dependencies: pure-Rust PNG/JPEG/HDR/TGA/BMP, Unity MetallicSmoothness & Unreal DirectX normal Y-flip conversions, multi-mesh glTF/GLB & OBJ/MTL with auto smooth normals/tangents, strict DRM refusal, and verified 262,267-triangle Khronos Sponza rendering).
- **`62d8e8e` — Cross-Engine Game Porting**: `crates/aether-host/src/game_port.rs` parsing Godot `.tscn`, Unity `.unity` YAML (`LH +Z -> RH -Z`), Unreal `.t3d` (`cm Z-up LH -> m Y-up RH`), and Bevy `.scn.ron` into live `ToolRuntime` + GPU rendering with DRM package refusal.
- **`2fc5cac` — Standard MCP Server, Embedded Studio UI & Live Hotkeys**: `aether-host --mcp` JSON-RPC 2.0 server (`initialize`, `tools/list`, `tools/call` across 13 tools), `--agent-http` serving dark-mode `studio_ui.html` at `GET /` + `/agent/tools.json` + `/frame.png`, `native_list_providers`, and `dx12_present --rt-gi --aces` live `T`/`R`/`C` hotkeys.
- **Pure-Rust `aether-bench` CLI (`crates/aether-host/src/bin/aether-bench.rs`)**: Zero-dependency Rust ports of `preflight.py`, `audit_retained.py`, `compare.py` (8-bit PNG + `.rgba16f`; `.exr` and embedded ICC profiles remain on Python `compare.py`), and `measure-fsr-framegen-quality.py`, verified for exact JSON parity on `preflight`/`audit-retained` (`210 ms` Rust vs `441 ms` Python) and `< 1e-6` RMSE/MAE agreement on `amd-fsr-framegen-quality/quality.json`. Scripts under `scripts/bench-unreal-*` and `scripts/blender_export_headless.py` stay Python because Unreal Editor and Blender only embed Python.
- **Multi-Resolution RTX 5060 Ti Benchmarks**: `cargo run --locked --release -p aether-host --example native_benchmark` measured Photoreal Studio 720p–4K (`849.8 FPS` 4K Raster+TAA+ACES, `308.6 FPS` 4K 4-ray RT GI + 1-ray RT Refl) and 262k-triangle Khronos Sponza 720p–1080p (`862.9 FPS` 1080p Raster, `149.0 FPS` 1080p 2-ray RT GI + 1-ray RT Refl).

## Native AI-first host control plane

- `aether-host` (`crates/aether-host/src/app.rs`, `src/main.rs`) runs as a cross-platform Windows/macOS live native engine session via `--mcp` (MCP JSON-RPC 2.0 stdio), `--agent-stdio` (NDJSON JSON-RPC), or `--agent-http HOST:PORT` (`GET /` embedded Studio UI, `GET /health`, `GET /agent/tools.json`, `POST /aether/call`, `GET /frame.png`), bridging `native_import_asset`, `native_import_pack`, `native_port_game`, `native_list_providers`, rendering configuration, and all `aether.agent.v1` tools directly to hardware `wgpu`.

These branches preserve the unfinished source so the next agent can inspect each patch against its parent. Rebase or merge selectively with `codex/browser-boot` as work is verified.
