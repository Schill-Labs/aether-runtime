# Aether Terrain & Procedural Scatter (`aether-terrain`)

`crates/aether-terrain` is a pure-Rust, zero-GPU, deterministic heightmap terrain and procedural foliage/prop scatter library for Aether. Every subsystem runs offline or at runtime on the CPU with fixed 64-bit seeds, reproducible floating-point/integer layouts, and `bytemuck::Pod` render-ready vertex and instance buffers ready for direct GPU upload.

Coordinate convention matches the rest of Aether: **right-handed Y-up in meters** (`+X` east, `+Y` up, `+Z` south; front-facing CCW triangle winding).

---

## 1. Crate Layout & Dependencies

| Module | Responsibility |
| --- | --- |
| `heightmap.rs` | 16-bit tiled heightfield storage (`TiledHeightmap`, `HeightTile`, `TerrainSpec`), cross-tile border stitching, bilinear & Catmull-Rom bicubic sampling, normals, slope, Zevenbergen–Thorne curvature. |
| `noise.rs` | Platform-independent `SplitMix64` PRNG/hashing, 2D quintic gradient noise, domain-warped fBm, Musgrave ridged multifractal synthesis. |
| `import.rs` | Lossless & resampled 16-bit raw (`.r16`/`.raw` LE/BE) and 16-bit grayscale PNG (`png` crate) import and export. |
| `erosion.rs` | Deterministic Hans Beyer Lagrangian droplet hydraulic erosion and mass-conserving Musgrave talus-angle thermal erosion across tile boundaries. |
| `lod.rs` | Chunked quadtree CDLOD (Filip Strugar) with exact sub-quadrant LOD monotonicity, frustum AABB culling, continuous morph constants, and Losasso–Hoppe Geometry Clipmap rings. |
| `mesh.rs` | Render-ready `TerrainVertex` (`#[repr(C)]`, 76 bytes, `Pod`/`Zeroable`) mesh builder with per-vertex CDLOD `morph_delta` and optional crack-hiding perimeter skirts. |
| `collision.rs` | Triangle-consistent barycentric height/normal queries, 2D Amanatides–Woo DDA + Möller–Trumbore raycasting, AABB overlap, sphere contact, and Parry-ready `PhysicsHeightfieldData` export. |
| `splat.rs` | 8-layer material splat maps (`SplatRuleSet`, `SplatMap`), height/slope/curvature/noise auto-layering with height-blend contrast, sum-to-255 largest-remainder quantization, and manual brush painting. |
| `spatial_hash.rs` | Deterministic `BTreeMap`-backed 2D XZ `SpatialHashGrid<T>` for radius, AABB, nearest, and clearance queries. |
| `wind.rs` | `SpeciesWindParams`, `JiggleWindParams` (matching `aether-core::jiggle::EDITOR_PARAMS`), and `GpuFoliageWindUniform` (`Pod`, 32 bytes). |
| `scatter.rs` | Data-driven procedural foliage/prop scatter (`ScatterRuleSet`, `ScatterGenerator`) with Wei 2008 9-phase parallel Poisson-disk + exact 16-cell halo for tile-boundary seamlessness, clumping, exclusion masks, normal alignment, and LOD/impostor classification. |
| `validation.rs` | JSON load/save (`TerrainProjectDoc`, `SplatRuleSet`, `ScatterRuleSet`) and `aether-diag` coded validation (`AE-TER-0001`..`AE-TER-0402`). |

Dependencies are intentionally lean (`aether-diag`, `bytemuck`, `glam`, `png`, `serde`, `serde_json` — zero `wgpu`, zero `parry3d`, zero `aether-core`, zero new external crates).

---

## 2. Heightmaps, Derivatives, Import & Procedural Erosion

### 16-Bit Tiled Storage
- Each `HeightTile` stores `resolution * resolution` `u16` samples (`0..=65535`) mapped linearly onto `[min_height_m, max_height_m]`.
- `tile_resolution` must satisfy $2^k + 1 \in [5, 1025]$ (e.g., `17`, `33`, `65`, `129`, `257`, `513`). Adjacent tiles share their boundary row/column (`ix = resolution - 1` on tile `(tx, tz)` equals `ix = 0` on tile `(tx + 1, tz)`).
- `TiledHeightmap::stitch_tile_borders()` symmetrically averages shared edges and 4-way tile corners and refreshes cached `min_u16`/`max_u16` bounds.

### Seamless Cross-Tile Sampling & Derivatives
- `SampleMode::Bilinear`: 2x2 neighborhood interpolation resolved via global sample coordinates `(gx, gz)` across tile borders.
- `SampleMode::Bicubic`: separable 4x4 Catmull-Rom cubic interpolation ($a = -0.5$). Passes strictly through grid vertices, reproduces constant and linear planes exactly, and eliminates grid-line normal faceting.
- `sample_normal` / `sample_slope_deg`: central finite differences across global cross-tile neighbors (one-sided only on outer world limits), producing seamless normals across interior tile seams.
- `sample_curvature`: 3x3 Zevenbergen & Thorne (1987) stencil yielding `mean_convexity`, `profile`, `plan`, and scale-normalized `normalized` in `[-1.0, 1.0]` (`+` = convex ridge/crest, `-` = concave valley/gully).

### Raw16 & PNG16 I/O
- `import_raw16` / `export_raw16` support little-endian and big-endian `.r16`/`.raw`.
- `import_png16` / `export_png16` use workspace `png = "0.17.16"` with `Transformations::IDENTITY` so 16-bit grayscale samples stay lossless (also accepts 16-bit `GrayscaleAlpha` and 8-bit grayscale expanded by `×257`; rejects RGB/Indexed/corrupt inputs with `AE-TER-0103`).

### Procedural Synthesis & Erosion
- `ProceduralTerrainConfig` combines 64-bit world-coordinate domain-warped fBm with Musgrave ridged multifractals so individual tiles generated independently match bit-for-bit along shared borders.
- `erode_hydraulic`: Hans Beyer (2015) Lagrangian droplet erosion operating on a contiguous floating-point grid spanning all loaded tiles with a precomputed circular erosion brush. Guarantees fixed-seed determinism, exact no-op on flat planes, clamped elevation bounds, and mass balance (`total_deposited_m <= total_eroded_m`).
- `erode_thermal`: Musgrave (1989) talus-angle double-buffered Jacobi slope relaxation (`rate <= 0.5`). Guarantees exact mass conservation (`mass_after_m == mass_before_m`), strict no-op below `talus_angle_deg`, and monotonic peak-slope reduction on steep cliffs.

---

## 3. CDLOD Quadtree, Geoclipmaps, Mesh Data & Collision API

### Chunked Quadtree CDLOD (`TerrainQuadtree`)
- Built over the loaded tile domain with power-of-two `leaf_quads >= 4` (e.g., `16` or `32`). Each node caches its exact world-space 3D AABB from the underlying 16-bit heights plus vertical geometric error `max_error_m`.
- `select_patches(camera_pos, &CdlodConfig)` implements Filip Strugar's top-down selection with sub-quadrant fallback: when a parent at LOD `L` intersects `lod_ranges[L - 1]`, any child quadrant outside `lod_ranges[L - 1]` is emitted as a half-width sub-patch at level `L` (`patch_quads = leaf_quads / 2`, still even).
- **Strict Monotonicity Invariant:** every emitted patch at level `L > 0` satisfies `distance_m >= lod_ranges[L - 1]`, and every patch at `L < max_lod` satisfies `distance_m < lod_ranges[L]`. Thus `p1.distance_m < p2.distance_m` mathematically implies `p1.lod_level <= p2.lod_level`.
- Each `SelectedPatch` includes `morph_factor` (`0.0..=1.0`) and Strugar's GPU shader `morph_constants = [morph_end / span, 1.0 / span]`.

### Render-Ready Mesh & Geomorphing (`mesh.rs`)
- `TerrainVertex` (`#[repr(C)]`, 76 bytes, `Pod`/`Zeroable`):
  - `position: [f32; 3]` (camera-relative to prevent large-world f32 jitter)
  - `normal: [f32; 3]`
  - `uv: [f32; 2]`
  - `morph_delta: [f32; 3]` — exact vertical offset from fine height to the coarser LOD edge/diagonal midpoint on odd vertices (`[0, 0, 0]` on even-even vertices). At `morph_factor = 1.0`, every boundary edge and interior diagonal snaps cleanly onto LOD `L + 1` with zero T-junction cracks.
  - `splat_weights_0_3: [f32; 4]`, `splat_weights_4_7: [f32; 4]` (8-layer layout matching `aether-render`).
- `SkirtConfig` optionally appends outward-facing vertical skirts dropped by `base_depth_m * (1 << lod)` along all 4 patch edges for renderers that disable shader morphing.

### Geoclipmaps (`ClipmapConfig`)
- Produces nested concentric `ClipmapRing` descriptors snapped to `2 * cell_size` at each level (Losasso & Hoppe 2004) to prevent vertex swimming during camera motion, with `inner_hole_bounds_xz` and `transition_width_m`.

### Collision Heightfield Query API (`TerrainCollider`)
- Uses the exact same `(v00, v01, v11)` / `(v00, v11, v10)` quad diagonal split as `mesh.rs`.
- `height_at` / `surface_at`: exact barycentric triangle elevation and geometric normal.
- `raycast`: double-precision slab AABB clip + 2D Amanatides–Woo DDA grid traversal + Möller–Trumbore triangle intersection (with O(1) fast path for vertical rays).
- `aabb_overlaps_terrain` and `sphere_contact`: exact closest-point-on-triangle checks (Ericson).
- `extract_physics_heightfield`: exports row-major `f32` `PhysicsHeightfieldData` ready for `ParryPhysicsWorld::add_heightfield`.

---

## 4. Splat / Material Layers (`aether.terrain.splat.v1`)

Up to `MAX_SPLAT_LAYERS = 8` channels per vertex. Each `SplatLayerRule` combines:
- Smoothstep altitude band (`height_range_m`, `height_falloff_m`)
- Smoothstep slope band (`slope_range_deg`, `slope_falloff_deg`)
- Optional normalized curvature band (`curvature_range`, `curvature_falloff`)
- Optional deterministic world-space fBm breakup (`noise_modulation`)
- Height-based blend bias & sharpness contrast (`height_blend_bias`, `height_blend_contrast`)
- `paint_only` flag for roads/trails/art overrides

`quantize_weights_u8` uses deterministic largest-remainder apportionment so every vertex's 8 `u8` weights sum **strictly to `255`**. `SplatMap::paint_circle` supports non-destructive manual overrides across tile borders while maintaining the `sum == 255` invariant.

Sample rule file: [sample-splat-rules.json](sample-splat-rules.json).

---

## 5. Procedural Foliage & Prop Scatter (`aether.terrain.scatter.v1`)

### Tile-Boundary-Seamless Poisson-Disk & Clumping
Naive per-tile Bridson Poisson-disk sampling creates seams and spacing violations whenever adjacent tiles generate independently. `aether-terrain` adopts **Wei (2008) 9-Phase Parallel Poisson-Disk Sampling** on a global cell grid of width $c = r / \sqrt{2}$:
1. Every global cell $(gx, gz)$ belongs to one of $3 \times 3 = 9$ conflict-free phase classes `(gx mod 3, gz mod 3)`. Two cells of the same phase are separated by at least $2c = \sqrt{2}\,r > r$, so they never conflict.
2. Evaluating phases `0..9` sequentially over an exact **16-cell halo** ($2 \times (9 - 1)$ cells, since each phase reads only Chebyshev distance $\le 2$ from prior phases) shrinks the exact region by 2 cells per phase, guaranteeing that every cell inside the target tile produces the **exact same global result as an infinite world**.
3. Cross-species priority avoidance (`avoid_higher_priority_radius_m`) backward-propagates exact halo padding to higher-priority species (e.g., canopy trees before boulders before grass), ensuring zero cross-species overlap across tile boundaries.
4. `PlacementMode::ClumpedPoisson` modulates per-cell activation density using continuous world-space fBm noise while preserving the strict `min_distance_m` floor and 16-cell halo exactness.
5. `PlacementMode::JitteredGrid` provides zero-halo stratified placement for dense grass fields.

### Rules, Exclusion Masks, Transforms, LOD & Wind
- **Filters:** altitude band, slope band, curvature band, splat layer weight filters (`allowed_layers`), cross-species avoidance, and 5 exclusion mask types (`circle`, `rect`, `polygon`, `spline_corridor`, `layer_exclusion`) with tag routing.
- **Transforms:** deterministic scale jitter (uniform + optional non-uniform), yaw range, pitch/roll lean jitter, `align_to_normal` (`0.0` = upright world +Y for conifers, `1.0` = flush with surface normal for grass/rocks), and `sink_offset_m`.
- **LOD & Impostors:** `ScatterLodConfig::classify` transitions monotonically across `MeshLod(0..N)` -> `Impostor` -> `Culled`, and `ScatterInstance::to_gpu` packs camera-relative `ScatterInstanceGpu` (`Pod`, 64 bytes).
- **Spatial Hashing:** every `ScatterTileOutput` builds a deterministic `SpatialHashGrid<usize>` for O(1) radius/AABB/nearest queries.
- **Wind Parameters:** `SpeciesWindParams` carries both spring-dynamics fields aligned to `aether-core::jiggle::EDITOR_PARAMS` (`stiffness`, `damping`, `drag`, `inertia`, `wind_scale`, `wind_variation`, `lod_distance_m`) via `to_jiggle_params(world_wind, gust)` and hierarchical shader bending parameters (`trunk_bend`, `branch_amplitude/frequency`, `leaf_flutter_amplitude/frequency`, `gust_response`, `pivot_height_m`) via `to_gpu_uniform()`.

Sample rule file (forest, rocks, grass): [sample-scatter-rules.json](sample-scatter-rules.json).

---

## 6. Validation & `AE-TER-*` Diagnostics

All JSON documents validate into typed `aether_diag::Report` values registered in `crates/aether-diag/src/codes.rs` and `docs/diag/codes.json`:

| Code | Severity | Meaning |
| --- | --- | --- |
| `AE-TER-0001` | Error | Terrain or scatter JSON could not be parsed. |
| `AE-TER-0002` | Error | Unsupported schema string. |
| `AE-TER-0101` | Error | Invalid heightmap/tile dimensions or CDLOD `leaf_quads`. |
| `AE-TER-0102` | Error | Non-finite or inverted elevation range, tile size, or origin. |
| `AE-TER-0103` | Error | Corrupt, truncated, or unsupported Raw16/PNG16 payload. |
| `AE-TER-0201` | Error | Invalid splat layer rule (empty/duplicate id, inverted range, bad blend contrast). |
| `AE-TER-0202` | Error | Splat layer count is 0 or exceeds `MAX_SPLAT_LAYERS` (8). |
| `AE-TER-0301` | Error | Invalid scatter species rule (density, slope, altitude, scale, spacing, jitter). |
| `AE-TER-0302` | Error | Duplicate species id in scatter rule set. |
| `AE-TER-0303` | Error | Non-finite, negative, or non-monotonic LOD / impostor distances. |
| `AE-TER-0304` | Error | Species wind parameter outside physical / jiggle bounds. |
| `AE-TER-0305` | Error | Invalid exclusion mask geometry, radius, or weight threshold. |
| `AE-TER-0401` | Warning | Requested `density_per_m2` exceeds hexagonal packing limit for `min_distance_m`. |
| `AE-TER-0402` | Warning | Scatter rule references a splat layer index absent from `SplatRuleSet`. |

---

## 7. AAA Studio Practice Adopted & Citations

1. **CDLOD Quadtree & Vertex Geomorphing:** Filip Strugar, *"Continuous Distance-Dependent Level of Detail for Rendering Heightmaps (CDLOD)"* (2009/2010). Adopted top-down AABB distance selection, sub-quadrant parent-LOD fallback for strict monotonicity, odd-vertex geomorphing deltas, and shader morph constants (`[morph_end / span, 1 / span]`).
2. **Geometry Clipmaps:** Frank Losasso & Hugues Hoppe, *"Geometry Clipmaps: Terrain Rendering Using Nested Regular Grids"* (SIGGRAPH 2004). Adopted `2 * cell_size` camera-origin snapping and concentric nested ring descriptors.
3. **Deterministic Tiled Procedural Scatter:** Jaap van Muijden (Guerrilla Games), *"GPU-Based Procedural Placement in Horizon Zero Dawn"* (GDC 2017), and Unreal Engine PCG / Sucker Punch *Ghost of Tsushima* procedural grass pipelines (GDC 2021). Adopted position-derived per-tile deterministic regeneration with zero baked instance coordinate files on disk.
4. **Seamless Parallel Poisson-Disk Sampling:** Li-Yi Wei, *"Parallel Poisson Disk Sampling"* (SIGGRAPH 2008). Adopted $3 \times 3$ conflict-free phase groups with an exact 16-cell halo window so independent tiles match global blue-noise spacing seamlessly across every tile edge and corner.
5. **Hydraulic & Thermal Erosion:** Hans Theobald Beyer, *"Implementation of a Method for Hydraulic Erosion"* (2015) for Lagrangian droplet inertia, capacity, evaporation, and circular erosion brushes; F. Kent Musgrave, Craig E. Kolb & Robert S. Mace, *"The Synthesis and Rendering of Eroded Fractal Terrains"* (SIGGRAPH 1989) and Musgrave (1993) for talus-angle thermal relaxation and ridged multifractals.
6. **Terrain Curvature & Auto-Layering:** Lyle W. Zevenbergen & Colin R. Thorne, *"Quantitative Analysis of Land Surface Topography"* (Earth Surface Processes and Landforms, 1987) for 3x3 profile/plan curvature; Unreal Engine Landscape `LB_HeightBlend` height-contrast auto-material layering.
7. **Hierarchical Foliage Wind:** Unreal Engine Pivot Painter 2.0 / SpeedTree multi-frequency trunk/branch/leaf wind parameters bridged to Aether's spring-chain `jiggle` parameters.

---

## 8. Known Gaps & Limits

- **No GPU upload / rendering pass:** By scope, `aether-terrain` does not depend on `wgpu`; callers upload `TerrainVertex` / `ScatterInstanceGpu` / `GpuFoliageWindUniform` buffers into `aether-render`.
- **No terrain holes / caves or spline height grading yet:** Heightfields are single-valued 2.5D functions (tunnel holes and road/river height-carving splines currently live in `aether-core::open_terrain` and can be unified in a follow-up).
- **16-bit quantization ceiling:** Erosion runs internally in `f32` and quantizes back to `u16`; extremely large elevation spans (e.g., `> 4000 m`) have ~6 cm vertical quantization steps.
- **CPU-only scatter evaluation:** Dense `min_distance_m < 0.25 m` grass carpets over large tiles should prefer `PlacementMode::JitteredGrid` (zero halo) or be offloaded to a GPU compute pass using the same `ScatterRuleSet` schema.
- **No live editor/MCP tool wiring in this PR:** Wiring `aether-terrain` into `aether-host` MCP tools, `aether-core::open_terrain`, `aether-core::jiggle`, and `aether-render` is deferred to lead follow-up per repository isolation rules.
