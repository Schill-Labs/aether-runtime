# TraceSeal — agent-first hybrid RT

Hardware ray queries and software ray traversal in `aether-render`.

## Backends (labeled)

| Backend | When |
|---------|------|
| `HwRayQuery` | Adapter has `Features::EXPERIMENTAL_RAY_QUERY`; BLAS/TLAS + `ray_query` compute |
| `ComputeRt` | GPU without HW RT — WGSL OBB software traversal |
| `CpuFallback` | Stub / GPU dispatch failure — CPU OBB path tracer |

## Modes

- `Shadows { soft_samples }` — primary + soft shadow rays (hybrid)
- `Bounce1 { spp }` — + one diffuse bounce

API: `set_rt_mode` → `frame_stats` / `agent_rt_verify` → `capture_rgba`.

## Agent verification benchmark

`agent_rt_verify_ms` (lower better): TraceSeal frame+capture at **64×64 / 16 cubes / Shadows×1**.

On the RX 7900 XTX using Vulkan, the 64×64 Aether fixture measured 0.167 ms p50 for shadows and 0.192 ms p50 for one bounce. The scorecard's cross-engine comparison remains pending. [Rendering benchmarks](rendering-benchmarks.md)

```bash
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json   # headless
cargo bench -p aether-render --bench trace_seal
cargo test -p aether-render
```

TraceSeal exercises its own scene and readback. The separate [PBR fixture](pbr.md) evaluates raster image output.
