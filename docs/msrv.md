# Rust MSRV — Aether Track B

| Pin | Value | Why |
|-----|-------|-----|
| Workspace `rust-version` | **1.87** | Matches `wgpu` crate advertised MSRV (wgpu 29+/30) |
| `rust-toolchain.toml` | **1.87.0** | Reproducible CI / agent hosts |
| Transitive pin | `ordered-float = 5.1.0` | Latest 5.5.x wants rustc ≥1.90; pin keeps advertised wgpu MSRV |
| Prior foundation | 1.83 | Pre-wgpu stub era (P0) |

## wgpu gate

- **License:** MIT OR Apache-2.0 (`wgpu`, `bytemuck`); `pollster` MIT OR Apache-2.0 (host/bench only)
- **MSRV:** wgpu 30 → rustc ≥1.87 (crates.io); **effective** with current lockfile pins: 1.87
- **Env was 1.83** during P0 → render stayed stub-only (see Project `docs/free-stack-research.md`)
- **P2:** toolchain bumped; `aether-render` owns a real headless clear/readback path

## Progressive honesty

| Backend | When | Claims |
|---------|------|--------|
| `Wgpu` | Adapter + device succeed (Vulkan/Metal/DX12/GL, or lavapipe) | Offscreen clear + RGBA readback — **not** PBR / Lumen / Nanite |
| `Stub` | No adapter / device init fail | CPU no-op; `frame()` reports no GPU |

`Renderer::open` tries wgpu then falls back to stub. Never pretend pixels came from GPU when on stub.

## Local / CI smoke

```bash
rustc --version   # expect 1.87.x via rust-toolchain.toml
cargo test -p aether-render
cargo bench -p aether-render --bench frame_smoke
# headless Linux without GPU: mesa lavapipe ICD
#   sudo apt-get install -y mesa-vulkan-drivers
#   export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json
```
