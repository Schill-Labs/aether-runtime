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
| `codex/native-ray-skylight` | **Integrated** into `codex/browser-boot`. Dynamic 32-ray diffuse skylight visibility on HDR cubemaps and analytic skies (`set_ray_traced_skylight`), verified on RTX 5060 Ti Vulkan (`textured_studio --skylight`, moving-blocker shadow swap `[351, 546]` <-> `[546, 351]`, 720p PBR median `1.739 ms`, evidence in `evidence/aether-integrated-99eb3e6/skylight`) and windowed Vulkan Studio (`dx12_present --studio --ray-shadows --taa`). |
| `codex/native-temporal-aa` | **Integrated** into `codex/browser-boot`. Halton-jittered depth-rejected TAA resolve (`TaaGpu`, `set_temporal_aa`, `open_offscreen_taa_on_adapter`, `SurfaceRenderer::open_pbr_taa`, `dx12_present --taa`), verified on RTX 5060 Ti Vulkan and DX12 (`textured_studio --taa`: static edge `0 -> 2,402` intermediate pixels, `0` trailing/disocclusion/camera-cut error, 720p TAA cost `0.038 ms` DX12 / `0.049 ms` Vulkan, evidence in `evidence/aether-integrated-99eb3e6/taa-{vulkan,dx12}`). |
| `codex/unreal-sponza-traversal` | **Integrated** into `codex/browser-boot`. Strict 1:1 comparison preflight gate (`scripts/bench-render-match/preflight_test.py`, 6/6 passing) and Sponza import/camera tooling. Live capture adapters for strict matched Aether vs Unreal runs remain the next benchmark step. |
| `codex/intel-xefg` | XeSS Frame Generation capability probe. The XeFG 1.3.1 runtime accepted the RTX 5060 Ti and reported one supported interpolation. Viewport integration and generated-frame verification remain pending. |

These branches preserve the unfinished source so the next agent can inspect each patch against its parent. Rebase or merge selectively with `codex/browser-boot` as work is verified.
