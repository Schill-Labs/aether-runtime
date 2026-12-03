# Rust MSRV — Aether Engine

| Pin | Value | Why |
|-----|-------|-----|
| Workspace `rust-version` | **1.90** | Minimum supported Rust version for Phase 1–3 pipeline crates (`wgpu` 30 + audio/asset/nav upgrades) |
| `rust-toolchain.toml` | **1.99.1** | Reproducible CI / agent hosts (`>= 1.90`) |
| Transitive pin | `ordered-float = 5.1.0` | Compatible with `rustc >= 1.90`; 5.5+ also requires `rustc >= 1.90` |
| Prior foundation | 1.87 / 1.83 | Legacy `wgpu` 30 baseline (1.87) and pre-wgpu stub era (1.83) |

## wgpu gate

- **License:** MIT OR Apache-2.0 (`wgpu`, `bytemuck`); `pollster` MIT OR Apache-2.0 (host/bench only)
- **MSRV:** Workspace minimum `1.90` (verified on `rustc 1.99.1`)
- **Env was 1.83** during P0 → render stayed stub-only (see Project `docs/free-stack-research.md`)
- **P2:** toolchain bumped; `aether-render` owns clear/readback + GGX MR PBR mesh/GPU instances ([`docs/pbr.md`](./pbr.md))

## Progressive honesty

| Backend | When | Claims |
|---------|------|--------|
| `Wgpu` | Adapter + device succeed (Vulkan/Metal/DX12/GL, or lavapipe) | Clear + **GGX MR PBR mesh/GPU instances** + RGBA readback — **not** IBL/SSR/Lumen/Nanite |
| `Stub` | No adapter / device init fail | CPU no-op; `frame()` reports no GPU |

`Renderer::open` tries wgpu then falls back to stub. Never pretend pixels came from GPU when on stub. Details: [`docs/pbr.md`](./pbr.md).

## Local / CI smoke

```bash
rustc --version   # expect 1.99.1 (>= 1.90) via rust-toolchain.toml
cargo test -p aether-render
cargo bench -p aether-render --bench frame_smoke
cargo bench -p aether-render --bench pbr_instances
cargo bench -p aether-render --bench density_fps -- --json
# headless Linux without GPU: mesa lavapipe ICD (required for density zero-lose)
#   sudo apt-get install -y mesa-vulkan-drivers
#   export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json
# npm run bench:density  # prefers wgpu density_fps; auto-sets VK_ICD when lvp ICD exists
# CPU proxy path: gpu_measured=false → scorecard force_lose (honest; no fake FPS)
# CI job density-fps-lavapipe installs mesa-vulkan-drivers and gates beats_all_density
```
