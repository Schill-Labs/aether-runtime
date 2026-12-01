# wgpu PBR mesh / instancing (Track B)

First real GPU fidelity path in `aether-render` — **not** a Three.js port.

## What shipped

| Piece | Detail |
|-------|--------|
| BRDF | Cook–Torrance GGX metallic-roughness + directional light + ambient |
| Mesh | Unit cube (36 verts), one draw with GPU instances |
| API | `set_instances` / `set_camera` / `set_light` → `frame_stats` |
| Capture | Offscreen `Rgba8UnormSrgb` + RGBA readback (agent verify) |
| Fallback | `RenderBackend::Stub` when no adapter — never fake GPU pixels |

## Explicit non-claims

No **IBL**, **SSR**, **VSM**, **GTAO**, **Lumen**, **Nanite**, or photoreal parity with Unreal/Unity. Scorecard `photoreal_rendering` still loses.

## Benches

```bash
rustc --version   # 1.87.x
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json   # headless lavapipe
cargo bench -p aether-render --bench frame_smoke
cargo bench -p aether-render --bench pbr_instances
```

`pbr_instances` reports per-frame ms at 1 / 256 / 1k / 4k cubes. Numbers are machine-local; publish trends, not marketing absolutes.

## Licenses

`wgpu`, `bytemuck`, `glam`, `pollster` — MIT OR Apache-2.0.

## Scorecard honesty

`scorecard` / `list_catalog` keep `photoreal` in `loses_at`. Axis note cites wgpu GGX MR + GPU instances and names the gaps.
