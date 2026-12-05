# wgpu photoreal stack (Track B)

Native offscreen PBR in `aether-render` with agent-accessible capture.

## What shipped

| Piece | Name | Detail |
|-------|------|--------|
| BRDF | GGX MR | Cook–Torrance metallic-roughness + directional light |
| IBL | **EnvRadiance** | Analytical hemisphere irradiance + GGX specular env |
| SSR | **MirrorDepth** | Screen-space reflection ray march (depth + aux normals) |
| Lean GI | **BounceField** | 8-tap screen-space irradiance gather (not Lumen) |
| Contact | **ContactShade** | Depth-neighbor crevice darkening (not hw AO / Lumen) |
| Mesh | Unit cube + ground | GPU instances + glossy floor for reflections |
| Capture | Agent gates | Offscreen RGBA → unique/luma/hotspot/edge gates |
| Index | `photoreal_rendering` | **1.16** on the internal feature and capture-gate rubric |

## Explicit non-claims

No **Lumen**, **Nanite**, or **hardware ray tracing**. RT scorecard axis is AE-34 (complementary). Framegen AE-35 / stability AE-36 are separate.

## Internal quality rubric

```
feature_score = GGX 0.20 + EnvRadiance 0.25 + MirrorDepth 0.25 + BounceField 0.20 + ContactShade 0.10  (= 1.00)
+ capture gates_pass 0.16
= 1.16 for this fixture
```

Historical #20 GGX-only baseline: **0.50**.

## Benches

```bash
rustc --version   # expect 1.99.1 (MSRV 1.90)
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json   # headless lavapipe
cargo test -p aether-render
cargo bench -p aether-render --bench photoreal_measure
cargo bench -p aether-render --bench pbr_instances
cargo bench -p aether-render --bench frame_smoke
```

## Licenses

`wgpu`, `bytemuck`, `glam`, `pollster` — MIT OR Apache-2.0.

## Scorecard

The scorecard records Aether's internal rubric value. Cross-engine image comparisons are pending. [Rendering benchmarks](rendering-benchmarks.md) describes how to capture actual pixels and compare with a common reference.
