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

The same release binary ran with matching scene and sample counts on both machines. Use the adapter and API printed by the benchmark to verify the actual route. An unpinned MikePC run chose the integrated Radeon.

| Machine and Vulkan adapter | Shadows p50, three runs | Observed path |
| --- | ---: | --- |
| MikePC, Radeon RX 7900 XTX | 0.170–0.183 ms | Hardware ray query |
| MikeTest, GeForce RTX 5060 Ti, driver 596.49 | 0.109–0.115 ms | Hardware ray query |

The timings include each host's submission and readback. Both machines used the compute fallback when pinned to DX12 through the current wgpu backend. MikeTest ran the headless workload through SSH. Its SSH session rejected Win32 swapchain configuration, which returns a handled renderer error. These are small Aether fixture measurements. The scorecard's cross-engine comparison remains pending. [Rendering benchmarks](rendering-benchmarks.md)

```powershell
$env:WGPU_BACKEND = 'vulkan'
$env:WGPU_ADAPTER_NAME = 'RTX 5060 Ti' # Use '7900 XTX' on MikePC.
cargo bench --locked -p aether-render --bench trace_seal
```

```bash
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json   # headless
cargo bench -p aether-render --bench trace_seal
cargo test -p aether-render
```

TraceSeal exercises its own scene and readback. The separate [PBR fixture](pbr.md) evaluates raster image output.
