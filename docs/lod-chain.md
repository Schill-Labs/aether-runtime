# Automatic LOD Chains & Runtime LOD Selection

Aether's discrete mesh LOD pipeline consists of two complementary pieces:

1. **Offline multi-level LOD chain generation** in `crates/aether-assetkit/src/gameready/lod_chain.rs` (re-exported via `aether_assetkit::gameready`).
2. **Runtime LOD selection** in `crates/aether-core/src/lod.rs` (re-exported via `aether_core::lod`).

Both components connect cleanly through `LodChain::to_lod_group`, sharing the same bounding-sphere and perspective screen-size conventions as `meshlet_cull.wgsl` and `world_partition::HlodTier`.

---

## Offline LOD Chain Generation (`aether-assetkit`)

Entry point: `generate_lod_chain(asset: &GameAsset, config: &LodChainConfig) -> LodChain`.

- **Simplifier**: Calls `aether_render::simplify_mesh_lod` (`meshopt` QEM edge collapse + cache/overdraw/fetch optimization). Default schedule is 4 levels (`1.0 / 0.5 / 0.25 / 0.125`), configurable via `LodChainConfig::ratios` or `LodChainConfig::with_level_count(n)`.
- **Strict monotonicity & early stop**: Every level `k >= 1` must strictly reduce triangle count below level `k - 1`. If direct simplification from LOD0 stalls, the generator retries once from level `k - 1` at the relative ratio; if that still cannot reduce further (or drops below `min_triangles`), chain generation stops early and records `stopped_early = true` + `stop_reason`.
- **Measured geometric error**: For each simplified level, `LodErrorMetrics` measures deterministic symmetric Hausdorff-style surface distance (`max_error` and `rms_error`) across both directions (`LOD -> source` and `source -> LOD`). Sampling combines strided vertices with area-weighted R2 low-discrepancy barycentric samples (zero RNG) queried against `parry3d::shape::TriMesh` BVHs (`enhanced-determinism`).
- **Screen-size threshold derivation**: At distance $d$, world geometric error $e$ projects to $\text{err}_{\text{px}} = \frac{1}{2} H \frac{e}{R} S$, where $R$ is the bounding-sphere radius, $H$ is the reference viewport height (default `1080.0`), and $S = \frac{R}{d \tan(\text{fov}_y / 2)}$ is the normalized projected sphere diameter. Solving $\text{err}_{\text{px}} \le \text{tol}_{\text{px}}$ (default `1.5` px) yields:
  $$S_k = \frac{2\,\text{tol}_{\text{px}}}{H} \cdot \frac{R}{e_k}$$
  Flat/zero-error meshes fall back to a ratio-scaled schedule, and thresholds are clamped to remain strictly decreasing (`1.0 = S_0 > S_1 > \dots > S_{n-1} > 0`).
- **UV seams and open borders**: `LodChain::seam_report` inspects geometric open borders and interior UV seam edges on the source mesh and every generated LOD level. Because `aether_render::simplify_mesh_lod` currently invokes `meshopt::simplify_decoder` with `SimplifyOptions::Permissive` (without `LockBorder` or UV attribute weights), LOD0 preserves seams/borders verbatim while simplified levels may alter them. `seam_report.api_supports_seam_lock` honestly reports `false` along with per-level drift measurements and warning notes whenever seams or borders are present.
- **Deterministic hash & manifest**: `LodChain::content_hash` is a SHA-256 digest over bounds, level buffers, errors, and thresholds. `lod_chain_json` writes a `aether.lod_chain.v1` JSON manifest (`.lods.json`) containing the serialized runtime `LodGroup`.

---

## Runtime LOD Selection (`aether-core`)

Module: `crates/aether-core/src/lod.rs`.

- **`LodGroup`**: Component data storing local `LodBoundingSphere`, ordered `Vec<LodLevelDesc>`, relative `hysteresis` band (default `0.05` = ±5%), group `lod_bias`, optional `cross_fade_width`, optional `cull_screen_size`, and debug `forced_lod: Option<u32>`.
- **Perspective projection**: `compute_projected_screen_size(world_bounds, camera)` computes normalized screen-height fraction $S = R / (\max(d, z_{\text{near}}) \tan(\text{fov}_y / 2))$ and projected pixel diameter $S \cdot \text{viewport\_height}$.
- **`lod_bias` integration**: `LodGroup::select_for_mesh` and `LodGroup::select_for_entity` wire directly to `world_doc::MeshRef::lod_bias` (and `bounds_min`/`bounds_max` fallback). Effective screen size scales as $S_{\text{eff}} = S \cdot 2^{-\text{bias}}$ (matching `aether-host`'s `2^bias` error scaling): positive bias picks coarser LODs; negative bias picks finer LODs.
- **Hysteresis anti-popping**: With persistent `LodSelectionState`, stepping coarser (`k -> k + 1`) requires $S_{\text{eff}} \le T_{k+1}(1 - h)$ while stepping finer (`k -> k - 1`) requires $S_{\text{eff}} > T_k(1 + h)$, eliminating oscillation near boundaries.
- **Dithered cross-fade**: When `cross_fade_width > 0`, `LodSelection::cross_fade` emits `Some(LodCrossFade { secondary_lod, factor })` across non-overlapping bands around each transition threshold, maintaining continuous visual weights across hysteresis switches.
- **Forced-LOD override**: Setting `LodGroup::forced_lod = Some(idx)` pins selection to `idx` (clamped to valid levels), bypasses culling/cross-fade, and sets `LodSelection::forced = true`.

---

## `aether-asset fix` Gate Integration

`crates/aether-assetkit/src/fix.rs` wires LOD chains into two auto-fix appliers:

- **`AE-VAL-0405` / `AE-GEN-0204` (`generate_lods`)**: Generates a monotonic LOD chain using `generate_lod_chain`, writes `_LOD1.obj`, `_LOD2.obj`, ... siblings, and emits `<mesh>.obj.lods.json`. On trivial irreducible meshes (e.g., 1-triangle fixtures) where the chain stops early, sibling slots up to `min - 1` are filled with the coarsest real level while `.lods.json` truthfully records `stopped_early: true`.
- **`AE-VAL-0201` (`decimate_to_budget`)**: Decimates over-budget OBJ meshes down to `<= max_tris`, updates LOD0 atomically (refreshing `.aether.meta`), and emits the full `_LOD*` chain and `.lods.json` manifest.

---

## Known Limits

- `aether_render::simplify_mesh_lod` does not expose `SimplifyOptions::LockBorder` or UV attribute weights (`meshopt::simplify_with_attributes`), so UV seams and open borders cannot be strictly locked on LOD1+ without extending `crates/aether-render/src/asset_cook.rs`.
- `fix.rs` auto-appliers operate on Wavefront OBJ meshes (matching the existing `aether-asset fix` pipeline); glTF/GLB assets still require an upstream export/cook step for writing LOD siblings.
- `UnifiedEntity` in `world_doc.rs` does not yet embed an optional `LodGroup` field in the `.aether` text schema; runtime callers pair a `LodGroup` with `UnifiedEntity` via `LodGroup::select_for_entity`.
