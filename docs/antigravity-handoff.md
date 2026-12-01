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

## Native AI-first host control plane

- `aether-host` (`crates/aether-host/src/app.rs`, `src/main.rs`) now runs as a cross-platform Windows/macOS live native engine session via `--agent-stdio` (NDJSON JSON-RPC) or `--agent-http HOST:PORT` (stdlib HTTP/1.1 `GET /health`, `POST /aether/call`, `GET /frame.png`), bridging all `aether.agent.v1` tools directly to the live `wgpu` GPU renderer (`native_render_status`, `native_render_config`, `native_render_frame`, `native_capture_png`, `native_profile_gpu`).

These branches preserve the unfinished source so the next agent can inspect each patch against its parent. Rebase or merge selectively with `codex/browser-boot` as work is verified.
