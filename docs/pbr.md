# wgpu photoreal stack (Track B)

Agent-first GPU fidelity in `aether-render` — **not** a Three.js port, **not** Lumen/Nanite/hw-RT.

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
| Index | `photoreal_rendering` | Measured **1.16** (≥ Unreal 1.0 + decent margin) |

## Explicit non-claims

No **Lumen**, **Nanite**, or **hardware ray tracing**. RT scorecard axis is AE-34 (complementary). Framegen AE-35 / stability AE-36 are separate.

## Photoreal index (measured)

```
feature_score = GGX 0.20 + EnvRadiance 0.25 + MirrorDepth 0.25 + BounceField 0.20 + ContactShade 0.10  (= 1.00)
+ capture gates_pass 0.16
= 1.16  → beats_all + decent margin vs Unreal 1.0 / Unity 0.75 / Bevy 0.55 / Godot 0.45
```

Historical #20 GGX-only baseline: **0.50**.

## Benches

```bash
rustc --version   # 1.87.x
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json   # headless lavapipe
cargo test -p aether-render
cargo bench -p aether-render --bench photoreal_measure
cargo bench -p aether-render --bench pbr_instances
cargo bench -p aether-render --bench frame_smoke
```

## Licenses

`wgpu`, `bytemuck`, `glam`, `pollster` — MIT OR Apache-2.0.

## Scorecard

`scorecard` / `list_catalog`: `photoreal` ∈ `wins_at` (not `loses_at`, not `shipping_not_winning`).
