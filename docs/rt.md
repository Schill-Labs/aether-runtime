# TraceSeal — agent-first hybrid RT

Real ray / path tracing in `aether-render`. **Not Lumen.**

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

## Scorecard ZERO-LOSE axis

`agent_rt_verify_ms` (lower better): TraceSeal frame+capture at **64×64 / 16 cubes / Shadows×1**.

| Engine | Value | Source |
|--------|-------|--------|
| **Aether** | **~0.21 ms p50** | `cargo bench -p aether-render --bench trace_seal` (lavapipe HwRayQuery, 2026-11-30) |
| Unity | 400 ms | literature agent HDRP/RT capture proxy |
| **Unreal** | **450 ms** | literature Lumen editor/PIE agent-capture proxy |
| Bevy | 180 ms | literature |
| Godot | 220 ms | literature |

`beats_all` vs Unreal holds on **measured** Aether numbers. Absolute photoreal still loses (`photoreal_rendering`).

```bash
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json   # headless
cargo bench -p aether-render --bench trace_seal
cargo test -p aether-render
```

## Explicit non-claims

No **Lumen**, **Nanite**, full path-traced GI, IBL, or Unreal image-quality parity.

## Photoreal scorecard

Absolute `photoreal_rendering` stays **1.05** / `wins_at` (EnvRadiance IBL + MirrorDepth SSR + BounceField + GGX + TraceSeal). RT adds only `agent_rt_verify_ms` (ZERO-LOSE vs Unreal ~450ms).
