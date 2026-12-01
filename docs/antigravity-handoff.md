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

| Branch | Resume point |
| --- | --- |
| `codex/unreal-sponza-traversal` | Sponza import and camera tooling plus the strict comparison gate. The gate's six regression tests passed. The full matched capture still needs both live adapters and equivalent rendering. |
| `codex/native-temporal-aa` | Native TAA shader and resolve draft. Wire the pass into renderer and window paths, then test moving geometry, depth rejection, and camera cuts. |
| `codex/native-ray-skylight` | Ray-query diffuse skylight shader draft. Finish runtime configuration and test moving blockers. The shader estimates visibility for a diffuse sky contribution. |
| `codex/intel-xefg` | XeSS Frame Generation capability probe. The XeFG 1.3.1 runtime accepted the RTX 5060 Ti and reported one supported interpolation. Viewport integration and generated-frame verification remain pending. |

These branches preserve the unfinished source so the next agent can inspect each patch against its parent. Rebase or merge selectively with `codex/browser-boot` as work is verified.
