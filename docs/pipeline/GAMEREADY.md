# Game-ready gate (C5)

`gameready` turns an AI or DCC mesh into something the cooker can ship: metres, Y-up, a base-center pivot, a topology report, a budget LOD, convex collision, and lightmap UVs that are either good enough or absent.

```rust
let report = aether_assetkit::gameready::gameready(&mut asset, "hero", false);
```

`apply` copies the prepared mesh back onto `asset`. The CLI is `aether-asset gameready` ([CLI.md](CLI.md)).

Diagnostics are `aether.diag.v1`. The `AE-GEN` block lives in `crates/aether-diag/src/codes.rs`. `stats` adds `budget`, `lod_triangles`, `hulls`, `extent_m`, `humanoid_coverage`, `uv2_quality`, `uv2_shipped`, and `hash`. `hash` is SHA-256 of the findings and the prepared LOD, hulls, extent, and coverage. Three runs on the same input produce the same hash.

The report lists what was wrong on the way in. `ok` follows those findings, including after `--apply`.

## Steps

| step | what it does | code when it fails |
|---|---|---|
| `normalize` | Rotates the declared up axis to Y. Scales the longest extent into the class band below. If dividing by 100 or 1000 lands in the band, that conversion is used (centimetres or millimetres to metres). Otherwise the extent is fitted to the near edge. The pivot moves to the center of the base (XZ center, Y at the bottom). | `AE-GEN-0101` scale, `AE-GEN-0102` up axis, `AE-GEN-0103` pivot |
| `topology_report` | Non-manifold edges (a boundary edge counts), degenerate or zero-area triangles (cross product under `1e-12`), flipped-normal ratio above 0.05, triangle count against the class budget. | `AE-GEN-0202`, `AE-GEN-0201`, `AE-GEN-0203`, `AE-GEN-0204` |
| `auto_lod` | `aether_render::simplify_mesh_lod`. Over budget, the ratio starts at `budget / triangles` and retries up to four times to land within ±5%. The simplifier clamps ratios to `0.05..=1.0`, so a budget under 5% of the source cannot be hit. | the budget finding is `AE-GEN-0204` |
| `collision` | Box when the axes are uneven, sphere when they are within 1.6×, capsule when one axis is longer than 2.2× the other two. Convex hulls come from `parry3d` on a voxel split of at most 16 cells. | `AE-GEN-0301` when no hull is produced |
| `uv2` | Charts grow across edges whose normals agree (`dot > 0.5`), project onto the chart's dominant plane, and shelf-pack. Quality is the fraction of triangles that are not zero-area in UV and not in a self-overlapping chart. Below 0.85 the UVs are not stored and the code is `AE-GEN-0410`. | `AE-GEN-0410` |
| `delight_check` | Pearson correlation of per-vertex albedo luminance against `normal.y`. `\|r\| >= 0.85` with at least six samples. Same threshold as `AE-VAL-0305`. | `AE-GEN-0501` |
| `rig_check` | Bone count above 256, or a `character` with no bones. Humanoid coverage is how many of the 21 distinct Mixamo body roles `aether_core::canonical_mixamo_role` hits. Zero-weight vertices are weights that sum to about 0. | `AE-GEN-0601`, `AE-GEN-0602` under 0.95, `AE-GEN-0603` |

Triangle budgets are `aether_validate::Rules::standard().tris_max` (prop 20000, hero 120000, character 80000, foliage 8000, ui 2000, default 20000).

Class size bands, metres, longest axis:

| class | min | max |
|---|---|---|
| prop, default, anything else | 0.05 | 4 |
| character | 1.0 | 2.5 |
| hero | 0.5 | 25 |
| foliage | 0.2 | 30 |
| ui | 0.01 | 1 |

## Collision file

`<asset>.collision.json`, schema `aether.collision.v1`: `fit`, `center`, `half_extents`, `radius`, `hulls`, `vertices`. Hull vertices are rounded to 6 decimals and sorted.

`fix` writes this for source OBJs that lack one, and writes `Name_LOD*.obj` for `generate_lods`. `plan` lists both.

## Limits

- Collision samples at most 8192 vertices before the voxel split.
- `uv2` splits vertices per chart when it ships. A chart that projects onto itself is rejected instead of written.
- OBJ is parsed by this crate. glTF and the other host formats go through `import_asset` on the CLI only.
- The gate does not edit `asset_cook.rs`. LOD uses the public `simplify_mesh_lod`.
