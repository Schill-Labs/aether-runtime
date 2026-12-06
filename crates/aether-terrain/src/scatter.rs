//! Data-driven procedural foliage & prop scatter with tile-boundary-seamless Poisson-disk
//! placement (Wei 2008 9-phase parallel grid + exact 16-cell halo), organic clumping, exclusion
//! masks, normal alignment, LOD/impostor classification, spatial hashing, and wind parameters.

use crate::heightmap::{SampleMode, TileCoord, TiledHeightmap};
use crate::noise::{fbm_2d, fnv1a_64, hash_2d, hash_3d, splitmix64, FbmConfig, Rng64};
use crate::spatial_hash::SpatialHashGrid;
use crate::splat::{SplatMap, MAX_SPLAT_LAYERS};
use crate::wind::SpeciesWindParams;
use bytemuck::{Pod, Zeroable};
use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f64::consts::SQRT_2;

/// Wire schema identifier for JSON scatter rule documents.
pub const SCATTER_SCHEMA: &str = "aether.terrain.scatter.v1";

/// Coarse semantic category for scattered assets (aids culling, shadow budgets, and editor filters).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScatterCategory {
    /// Canopy and understory trees.
    #[default]
    Tree,
    /// Bushes, ferns, and medium woody vegetation.
    Shrub,
    /// Grass tufts, sedge, and dense ground-cover blades.
    Grass,
    /// Boulders, scree rocks, and cliff outcrops.
    Rock,
    /// General environmental props (fallen logs, ruins, debris).
    Prop,
    /// Low ground-cover decals/clusters (flowers, moss, mushrooms).
    GroundCover,
}

/// Spatial placement distribution algorithm for a species.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum PlacementMode {
    /// Deterministic tile-seamless blue-noise Poisson-disk sampling (Wei 2008 9-phase grid).
    PoissonDisk {
        /// Strict minimum Euclidean XZ spacing between any two instances of this species (meters).
        min_distance_m: f32,
        /// Candidate dart attempts per Poisson cell (`1..=32`, typically `6..=12`).
        #[serde(default = "default_poisson_attempts")]
        attempts: u32,
    },
    /// Organic clumped groves/clusters backed by tile-seamless Poisson-disk minimum spacing.
    ClumpedPoisson {
        /// Strict minimum Euclidean XZ spacing between instances (meters).
        min_distance_m: f32,
        /// Characteristic clump radius in meters (sets world-space clump noise wavelength).
        cluster_radius_m: f32,
        /// Density boost inside clump zones (`>= 1.0`, e.g. `2.5`).
        cluster_density_scale: f32,
        /// Density multiplier outside clump zones (`0.0..=1.0`, e.g. `0.08` for distinct groves).
        #[serde(default = "default_background_density_scale")]
        background_density_scale: f32,
        /// Normalized noise threshold above which a clump forms (`0.1..=0.9`, default `0.52`).
        #[serde(default = "default_cluster_threshold")]
        cluster_threshold: f32,
        /// Candidate dart attempts per Poisson cell (`1..=32`).
        #[serde(default = "default_poisson_attempts")]
        attempts: u32,
    },
    /// Fast stratified jittered grid for ultra-dense grass carpets.
    JitteredGrid {
        /// Base grid cell spacing in meters.
        cell_size_m: f32,
        /// Jitter fraction in `0.0..=1.0` (`0.0` = regular lattice, `0.9` = organic).
        jitter: f32,
    },
}

fn default_poisson_attempts() -> u32 {
    8
}
fn default_background_density_scale() -> f32 {
    0.08
}
fn default_cluster_threshold() -> f32 {
    0.52
}

impl PlacementMode {
    /// Minimum spacing enforced by this mode (if Poisson-backed).
    pub fn min_distance_m(&self) -> Option<f32> {
        match *self {
            Self::PoissonDisk { min_distance_m, .. }
            | Self::ClumpedPoisson { min_distance_m, .. } => Some(min_distance_m),
            Self::JitteredGrid { .. } => None,
        }
    }
}

/// Terrain splat-layer eligibility filter (`weights[layer_index] >= min_weight`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerWeightFilter {
    /// Splat channel index (`0..MAX_SPLAT_LAYERS`).
    pub layer_index: usize,
    /// Minimum normalized layer weight required (`0.0..=1.0`).
    pub min_weight: f32,
}

/// World-space or material-driven exclusion mask preventing scatter placement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExclusionMask {
    /// Circular exclusion disc in world XZ (buildings, campfires, clearings).
    Circle {
        /// Mask identifier.
        id: String,
        /// World `[x, z]` center in meters.
        center_xz: [f64; 2],
        /// Exclusion radius in meters.
        radius_m: f32,
        /// Optional semantic tags (empty applies to all species).
        #[serde(default)]
        tags: Vec<String>,
    },
    /// Axis-aligned world XZ rectangle.
    Rect {
        /// Mask identifier.
        id: String,
        /// Minimum `[x, z]` corner.
        min_xz: [f64; 2],
        /// Maximum `[x, z]` corner.
        max_xz: [f64; 2],
        /// Optional semantic tags.
        #[serde(default)]
        tags: Vec<String>,
    },
    /// Arbitrary closed 2D XZ polygon (non-self-intersecting, `>= 3` vertices).
    Polygon {
        /// Mask identifier.
        id: String,
        /// Ordered polygon vertices `[x, z]`.
        vertices_xz: Vec<[f64; 2]>,
        /// Optional semantic tags.
        #[serde(default)]
        tags: Vec<String>,
    },
    /// Polyline corridor with half-width (roads, rivers, hiking trails).
    SplineCorridor {
        /// Mask identifier.
        id: String,
        /// Ordered polyline control points `[x, z]` (`>= 2` points).
        points_xz: Vec<[f64; 2]>,
        /// Half-width in meters on either side of the centerline.
        half_width_m: f32,
        /// Optional semantic tags.
        #[serde(default)]
        tags: Vec<String>,
    },
    /// Exclude whenever a terrain splat channel meets or exceeds `min_weight`.
    LayerExclusion {
        /// Mask identifier.
        id: String,
        /// Splat layer channel (`0..MAX_SPLAT_LAYERS`).
        layer_index: usize,
        /// Weight threshold in `(0.0, 1.0]`.
        min_weight: f32,
        /// Optional semantic tags.
        #[serde(default)]
        tags: Vec<String>,
    },
}

impl ExclusionMask {
    /// Identifier of this exclusion mask.
    pub fn id(&self) -> &str {
        match self {
            Self::Circle { id, .. }
            | Self::Rect { id, .. }
            | Self::Polygon { id, .. }
            | Self::SplineCorridor { id, .. }
            | Self::LayerExclusion { id, .. } => id,
        }
    }

    /// Semantic tags attached to this mask.
    pub fn tags(&self) -> &[String] {
        match self {
            Self::Circle { tags, .. }
            | Self::Rect { tags, .. }
            | Self::Polygon { tags, .. }
            | Self::SplineCorridor { tags, .. }
            | Self::LayerExclusion { tags, .. } => tags,
        }
    }

    /// Whether this mask applies to a species whose `excluded_mask_tags` list is `species_tags`.
    pub fn applies_to(&self, species_tags: &[String]) -> bool {
        if species_tags.is_empty() || self.tags().is_empty() {
            return true;
        }
        self.tags()
            .iter()
            .any(|t| species_tags.iter().any(|st| st == t))
    }

    /// True if world `(x, z)` (with optional sampled splat `weights`) is excluded by this mask.
    pub fn excludes(&self, x: f64, z: f64, weights: Option<[f32; MAX_SPLAT_LAYERS]>) -> bool {
        match self {
            Self::Circle {
                center_xz,
                radius_m,
                ..
            } => {
                let r = f64::from(*radius_m);
                let dx = x - center_xz[0];
                let dz = z - center_xz[1];
                dx * dx + dz * dz <= r * r
            }
            Self::Rect { min_xz, max_xz, .. } => {
                x >= min_xz[0] && x <= max_xz[0] && z >= min_xz[1] && z <= max_xz[1]
            }
            Self::Polygon { vertices_xz, .. } => point_in_polygon(x, z, vertices_xz),
            Self::SplineCorridor {
                points_xz,
                half_width_m,
                ..
            } => {
                let hw2 = f64::from(*half_width_m).powi(2);
                points_xz
                    .windows(2)
                    .any(|seg| point_segment_dist_sq(x, z, seg[0], seg[1]) <= hw2)
            }
            Self::LayerExclusion {
                layer_index,
                min_weight,
                ..
            } => {
                if let Some(w) = weights {
                    *layer_index < MAX_SPLAT_LAYERS && w[*layer_index] >= *min_weight
                } else {
                    false
                }
            }
        }
    }
}

/// Per-species LOD transition and impostor configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScatterLodConfig {
    /// Strictly increasing distance thresholds (meters) transitioning LOD 0 -> LOD 1 -> ... -> LOD N.
    pub lod_distances_m: Vec<f32>,
    /// Maximum render distance in meters beyond which instances are culled.
    pub cull_distance_m: f32,
    /// Enable octahedral/billboard impostor substitution at far distances.
    pub use_impostor: bool,
    /// Distance in meters at which impostors replace the coarsest 3D mesh LOD (required when `use_impostor`).
    #[serde(default)]
    pub impostor_distance_m: Option<f32>,
    /// Highest mesh LOD index allowed to cast directional shadows (`0` = LOD0 only).
    #[serde(default)]
    pub cast_shadows_max_lod: u8,
}

impl Default for ScatterLodConfig {
    fn default() -> Self {
        Self {
            lod_distances_m: vec![35.0, 90.0],
            cull_distance_m: 600.0,
            use_impostor: true,
            impostor_distance_m: Some(160.0),
            cast_shadows_max_lod: 1,
        }
    }
}

/// Evaluated render bucket for one scattered instance at a given camera distance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InstanceLod {
    /// Render 3D mesh at LOD index `0..=N`.
    MeshLod(u8),
    /// Render billboard/octahedral impostor proxy.
    Impostor,
    /// Beyond `cull_distance_m`; skip rendering.
    Culled,
}

impl ScatterLodConfig {
    /// Classify an instance at `distance_m` from the camera into a mesh LOD, impostor, or culled.
    pub fn classify(&self, distance_m: f32) -> InstanceLod {
        if !distance_m.is_finite() || distance_m < 0.0 || distance_m >= self.cull_distance_m {
            return InstanceLod::Culled;
        }
        if self.use_impostor {
            if let Some(imp_d) = self.impostor_distance_m {
                if distance_m >= imp_d {
                    return InstanceLod::Impostor;
                }
            }
        }
        let mut lod: u8 = 0;
        for &thresh in &self.lod_distances_m {
            if distance_m >= thresh {
                lod = lod.saturating_add(1);
            } else {
                break;
            }
        }
        InstanceLod::MeshLod(lod)
    }
}

/// Data-driven placement, transform, LOD, and wind rule for one foliage or prop species.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpeciesRule {
    /// Unique species identifier (e.g. `"douglas_fir"`).
    pub id: String,
    /// Asset path or GUID reference for the mesh/prefab.
    pub asset_id: String,
    /// Semantic asset category.
    #[serde(default)]
    pub category: ScatterCategory,
    /// Optional explicit seed salt (`0` auto-derives from `fnv1a_64(id)`).
    #[serde(default)]
    pub seed_salt: u64,
    /// Placement priority (higher priority species spawn first and can block lower priorities).
    #[serde(default)]
    pub priority: i32,
    /// Target density in instances per square meter (`>= 0.0`, e.g. `0.02` trees/m² = 200/ha).
    pub density_per_m2: f32,
    /// Minimum allowed surface slope in degrees (`0.0..=90.0`).
    pub min_slope_deg: f32,
    /// Maximum allowed surface slope in degrees (`0.0..=90.0`).
    pub max_slope_deg: f32,
    /// Minimum allowed terrain elevation in meters.
    pub min_altitude_m: f32,
    /// Maximum allowed terrain elevation in meters.
    pub max_altitude_m: f32,
    /// Optional normalized curvature band `[-1.0, 1.0]` (`None` allows any curvature).
    #[serde(default)]
    pub curvature_range: Option<[f32; 2]>,
    /// Allowed terrain splat layers (any match passes; empty allows all layers).
    #[serde(default)]
    pub allowed_layers: Vec<LayerWeightFilter>,
    /// Semantic tags of exclusion masks to respect (empty respects ALL masks).
    #[serde(default)]
    pub excluded_mask_tags: Vec<String>,
    /// Spatial placement mode (Poisson-disk, clumped Poisson, or jittered grid).
    pub placement: PlacementMode,
    /// Minimum XZ clearance radius from already-placed higher-priority species (meters).
    #[serde(default)]
    pub avoid_higher_priority_radius_m: f32,
    /// Uniform scale jitter range `[min, max]` (`min > 0`, `min <= max`).
    pub scale_range: [f32; 2],
    /// Optional non-uniform per-axis scale variation fraction (`0.0..=0.5`).
    #[serde(default)]
    pub non_uniform_scale_jitter: f32,
    /// Yaw rotation jitter range in degrees (default `[0.0, 360.0]`).
    #[serde(default = "default_yaw_range")]
    pub yaw_range_deg: [f32; 2],
    /// Random pitch and roll lean jitter in degrees (`0.0..=90.0`).
    #[serde(default)]
    pub pitch_roll_jitter_deg: f32,
    /// Blend toward terrain surface normal (`0.0` = world upright +Y, `1.0` = flush with normal).
    #[serde(default)]
    pub align_to_normal: f32,
    /// Vertical sink into terrain surface in meters (positive sinks roots/rocks into slopes).
    #[serde(default)]
    pub sink_offset_m: f32,
    /// LOD transition and impostor configuration.
    #[serde(default)]
    pub lod: ScatterLodConfig,
    /// Per-species wind simulation parameters feeding jiggle/wind & GPU foliage shaders.
    #[serde(default)]
    pub wind: SpeciesWindParams,
}

fn default_yaw_range() -> [f32; 2] {
    [0.0, 360.0]
}

impl SpeciesRule {
    /// Deterministic salt for this species (explicit `seed_salt` when non-zero, else FNV-1a of `id`).
    #[inline]
    pub fn effective_seed_salt(&self) -> u64 {
        if self.seed_salt != 0 {
            self.seed_salt
        } else {
            fnv1a_64(self.id.as_bytes())
        }
    }
}

/// Complete JSON-authored scatter rule set (`schema = "aether.terrain.scatter.v1"`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScatterRuleSet {
    /// Must equal [`SCATTER_SCHEMA`] (`"aether.terrain.scatter.v1"`).
    pub schema: String,
    /// Master deterministic world seed.
    pub world_seed: u64,
    /// Scatter chunk edge length in meters (e.g. `64.0` or `128.0`).
    pub scatter_tile_size_m: f32,
    /// Safety cap on emitted instances per scatter tile (default `50_000`).
    #[serde(default = "default_max_instances_per_tile")]
    pub max_instances_per_tile: u32,
    /// Shared world-space and material exclusion masks.
    #[serde(default)]
    pub exclusion_masks: Vec<ExclusionMask>,
    /// Species placement rules.
    pub species: Vec<SpeciesRule>,
}

fn default_max_instances_per_tile() -> u32 {
    50_000
}

/// One deterministically scattered foliage or prop instance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScatterInstance {
    /// Stable 64-bit deterministic instance ID derived from world seed, species, and global cell.
    pub stable_id: u64,
    /// Index into [`ScatterRuleSet::species`].
    pub species_index: u16,
    /// World-space `[x, y, z]` position in meters (includes `sink_offset_m`).
    pub position: [f64; 3],
    /// Unit orientation quaternion `[x, y, z, w]` incorporating `align_to_normal`, yaw, and lean jitter.
    pub rotation: [f32; 4],
    /// Non-uniform or uniform `[sx, sy, sz]` scale.
    pub scale: [f32; 3],
    /// Deterministic per-instance wind phase offset in `[0.0, TAU)`.
    pub wind_phase: f32,
    /// Surface slope at spawn point in degrees.
    pub slope_deg: f32,
    /// Impostor capability flag copied from the species LOD rule.
    pub impostor_enabled: bool,
}

impl ScatterInstance {
    /// Convert this instance into a camera-relative GPU instance payload (`Pod` + `Zeroable`).
    pub fn to_gpu(
        &self,
        camera_pos: [f64; 3],
        lod_cfg: &ScatterLodConfig,
    ) -> Option<ScatterInstanceGpu> {
        let dx = self.position[0] - camera_pos[0];
        let dy = self.position[1] - camera_pos[1];
        let dz = self.position[2] - camera_pos[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt() as f32;
        let lod_code = match lod_cfg.classify(dist) {
            InstanceLod::Culled => return None,
            InstanceLod::MeshLod(n) => f32::from(n),
            InstanceLod::Impostor => 255.0,
        };
        let uniform_scale = (self.scale[0] + self.scale[1] + self.scale[2]) / 3.0;
        Some(ScatterInstanceGpu {
            pos_rel_scale: [dx as f32, dy as f32, dz as f32, uniform_scale],
            rotation_quat: self.rotation,
            scale_xyz_phase: [self.scale[0], self.scale[1], self.scale[2], self.wind_phase],
            species_lod_flags: [
                f32::from(self.species_index),
                lod_code,
                if self.impostor_enabled { 1.0 } else { 0.0 },
                dist,
            ],
        })
    }
}

/// GPU-ready camera-relative scatter instance buffer element (`#[repr(C)]`, 64 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct ScatterInstanceGpu {
    /// `[rel_x, rel_y, rel_z, mean_scale]`.
    pub pos_rel_scale: [f32; 4],
    /// Unit quaternion `[x, y, z, w]`.
    pub rotation_quat: [f32; 4],
    /// `[scale_x, scale_y, scale_z, wind_phase_rad]`.
    pub scale_xyz_phase: [f32; 4],
    /// `[species_index, lod_code (255 = impostor), impostor_enabled, camera_dist_m]`.
    pub species_lod_flags: [f32; 4],
}

/// Output of deterministic scatter generation for one scatter tile.
#[derive(Clone, Debug)]
pub struct ScatterTileOutput {
    /// Scatter tile coordinate.
    pub tile: TileCoord,
    /// World-space XZ minimum corner of this tile.
    pub min_xz: [f64; 2],
    /// World-space XZ maximum corner of this tile.
    pub max_xz: [f64; 2],
    /// Deterministic tile seed digest.
    pub tile_seed: u64,
    /// Generated instances strictly inside `[min_xz, max_xz)` sorted deterministically.
    pub instances: Vec<ScatterInstance>,
    /// Per-species instance counts matching [`ScatterRuleSet::species`].
    pub counts_by_species: Vec<usize>,
    /// True if `max_instances_per_tile` cap was reached.
    pub truncated_by_budget: bool,
    /// Spatial hash grid indexed over `instances` for O(1) runtime neighborhood queries.
    pub spatial_index: SpatialHashGrid<usize>,
}

/// Deterministic procedural scatter generator bound to a validated [`ScatterRuleSet`].
#[derive(Clone, Debug)]
pub struct ScatterGenerator<'a> {
    rules: &'a ScatterRuleSet,
    /// Species indices sorted by descending priority, tie-broken by original order.
    ordered_species: Vec<usize>,
    /// Exact extra halo padding (meters) required per species in `ordered_species` order so
    /// cross-species priority avoidance is 100% seamless across tile boundaries.
    cross_species_pad_m: Vec<f64>,
}

impl<'a> ScatterGenerator<'a> {
    /// Build a scatter generator from `rules`.
    pub fn new(rules: &'a ScatterRuleSet) -> Self {
        let mut ordered_species: Vec<usize> = (0..rules.species.len()).collect();
        ordered_species.sort_by(|&a, &b| {
            rules.species[b]
                .priority
                .cmp(&rules.species[a].priority)
                .then_with(|| a.cmp(&b))
        });

        // Compute backward-propagated padding so higher-priority species cover lower-priority halos.
        let n = ordered_species.len();
        let mut pads = vec![0.0f64; n];
        for i in (0..n).rev() {
            let mut max_needed = 0.0f64;
            for j in (i + 1)..n {
                let lower = &rules.species[ordered_species[j]];
                if lower.avoid_higher_priority_radius_m > 0.0 {
                    let lower_internal_halo = internal_poisson_halo_m(&lower.placement);
                    let req = pads[j]
                        + lower_internal_halo
                        + f64::from(lower.avoid_higher_priority_radius_m);
                    max_needed = max_needed.max(req);
                }
            }
            pads[i] = max_needed;
        }

        Self {
            rules,
            ordered_species,
            cross_species_pad_m: pads,
        }
    }

    /// Generate deterministic scatter instances for scatter tile `tile_coord`.
    ///
    /// Identical inputs always yield bit-identical `ScatterInstance` lists regardless of load order
    /// or neighboring tile state, with zero seams or spacing violations across tile boundaries.
    pub fn generate_tile(
        &self,
        heightmap: &TiledHeightmap,
        splat: Option<&SplatMap>,
        tile_coord: TileCoord,
    ) -> ScatterTileOutput {
        let ts = f64::from(self.rules.scatter_tile_size_m);
        let origin = heightmap.spec.world_origin_xz;
        let tile_min = [
            origin[0] + f64::from(tile_coord.x) * ts,
            origin[1] + f64::from(tile_coord.z) * ts,
        ];
        let tile_max = [tile_min[0] + ts, tile_min[1] + ts];
        let tile_seed = hash_2d(
            i64::from(tile_coord.x),
            i64::from(tile_coord.z),
            self.rules.world_seed,
        );

        let mut instances = Vec::new();
        let mut counts_by_species = vec![0usize; self.rules.species.len()];

        // Cross-species blocker grid storing accepted higher-priority positions (with priority).
        let blocker_cell = self
            .rules
            .species
            .iter()
            .map(|s| f64::from(s.avoid_higher_priority_radius_m))
            .fold(2.0f64, f64::max);
        let mut higher_priority_grid: SpatialHashGrid<i32> = SpatialHashGrid::new(blocker_cell);

        for (order_pos, &species_idx) in self.ordered_species.iter().enumerate() {
            let rule = &self.rules.species[species_idx];
            if rule.density_per_m2 <= 0.0 {
                continue;
            }
            let pad = self.cross_species_pad_m[order_pos];
            let eval_min = [tile_min[0] - pad, tile_min[1] - pad];
            let eval_max = [tile_max[0] + pad, tile_max[1] + pad];

            let placed = self.generate_species_in_rect(
                heightmap,
                splat,
                species_idx,
                rule,
                eval_min,
                eval_max,
                &higher_priority_grid,
            );

            // Register all accepted positions in the higher-priority grid for subsequent lower-priority species.
            let need_as_blocker = self.ordered_species[(order_pos + 1)..]
                .iter()
                .any(|&j| self.rules.species[j].avoid_higher_priority_radius_m > 0.0);

            for inst in placed {
                if need_as_blocker {
                    higher_priority_grid.insert(inst.position[0], inst.position[2], rule.priority);
                }
                // Emit strictly those instances inside [tile_min, tile_max) (half-open avoids double-spawning on shared borders!).
                if inst.position[0] >= tile_min[0]
                    && inst.position[0] < tile_max[0]
                    && inst.position[2] >= tile_min[1]
                    && inst.position[2] < tile_max[1]
                {
                    counts_by_species[species_idx] += 1;
                    instances.push(inst);
                }
            }
        }

        // Enforce deterministic budget cap if exceeded.
        let cap = self.rules.max_instances_per_tile as usize;
        let truncated_by_budget = if instances.len() > cap {
            instances.truncate(cap);
            counts_by_species.fill(0);
            for inst in &instances {
                counts_by_species[inst.species_index as usize] += 1;
            }
            true
        } else {
            false
        };

        // Build spatial hash over the emitted tile instances for O(1) runtime lookups.
        let index_cell = (ts / 16.0).clamp(2.0, 16.0);
        let mut spatial_index = SpatialHashGrid::new(index_cell);
        for (idx, inst) in instances.iter().enumerate() {
            spatial_index.insert(inst.position[0], inst.position[2], idx);
        }

        ScatterTileOutput {
            tile: tile_coord,
            min_xz: tile_min,
            max_xz: tile_max,
            tile_seed,
            instances,
            counts_by_species,
            truncated_by_budget,
            spatial_index,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn generate_species_in_rect(
        &self,
        heightmap: &TiledHeightmap,
        splat: Option<&SplatMap>,
        species_idx: usize,
        rule: &SpeciesRule,
        rect_min: [f64; 2],
        rect_max: [f64; 2],
        higher_priority_grid: &SpatialHashGrid<i32>,
    ) -> Vec<ScatterInstance> {
        let species_seed = splitmix64(self.rules.world_seed ^ rule.effective_seed_salt());

        match rule.placement {
            PlacementMode::JitteredGrid {
                cell_size_m,
                jitter,
            } => self.generate_jittered_grid(
                heightmap,
                splat,
                species_idx,
                rule,
                species_seed,
                rect_min,
                rect_max,
                f64::from(cell_size_m),
                f64::from(jitter.clamp(0.0, 1.0)),
                higher_priority_grid,
            ),
            PlacementMode::PoissonDisk {
                min_distance_m,
                attempts,
            } => self.generate_wei_poisson(
                heightmap,
                splat,
                species_idx,
                rule,
                species_seed,
                rect_min,
                rect_max,
                f64::from(min_distance_m),
                attempts.clamp(1, 32),
                None,
                higher_priority_grid,
            ),
            PlacementMode::ClumpedPoisson {
                min_distance_m,
                cluster_radius_m,
                cluster_density_scale,
                background_density_scale,
                cluster_threshold,
                attempts,
            } => self.generate_wei_poisson(
                heightmap,
                splat,
                species_idx,
                rule,
                species_seed,
                rect_min,
                rect_max,
                f64::from(min_distance_m),
                attempts.clamp(1, 32),
                Some(ClumpParams {
                    radius_m: f64::from(cluster_radius_m.max(1.0)),
                    density_scale: cluster_density_scale.max(1.0),
                    background_scale: background_density_scale.clamp(0.0, 1.0),
                    threshold: cluster_threshold.clamp(0.05, 0.95),
                    seed: splitmix64(species_seed ^ 0xC10B_BEEF_1234_5678),
                }),
                higher_priority_grid,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn generate_jittered_grid(
        &self,
        heightmap: &TiledHeightmap,
        splat: Option<&SplatMap>,
        species_idx: usize,
        rule: &SpeciesRule,
        species_seed: u64,
        rect_min: [f64; 2],
        rect_max: [f64; 2],
        cell_size: f64,
        jitter: f64,
        higher_priority_grid: &SpatialHashGrid<i32>,
    ) -> Vec<ScatterInstance> {
        let cell_area = cell_size * cell_size;
        let accept_prob = (f64::from(rule.density_per_m2) * cell_area).clamp(0.0, 1.0);
        let min_gx = (rect_min[0] / cell_size).floor() as i64;
        let max_gx = (rect_max[0] / cell_size).floor() as i64;
        let min_gz = (rect_min[1] / cell_size).floor() as i64;
        let max_gz = (rect_max[1] / cell_size).floor() as i64;

        let mut out = Vec::new();
        for gz in min_gz..=max_gz {
            for gx in min_gx..=max_gx {
                let cell_hash = hash_2d(gx, gz, species_seed);
                let mut rng = Rng64::new(cell_hash);
                if rng.next_f64() > accept_prob {
                    continue;
                }
                let ox = 0.5 + (rng.next_f64() - 0.5) * jitter;
                let oz = 0.5 + (rng.next_f64() - 0.5) * jitter;
                let wx = (gx as f64 + ox) * cell_size;
                let wz = (gz as f64 + oz) * cell_size;
                if wx < rect_min[0] || wx >= rect_max[0] || wz < rect_min[1] || wz >= rect_max[1] {
                    continue;
                }
                if let Some(inst) = self.try_build_instance(
                    heightmap,
                    splat,
                    species_idx,
                    rule,
                    cell_hash,
                    wx,
                    wz,
                    higher_priority_grid,
                ) {
                    out.push(inst);
                }
            }
        }
        out
    }

    /// Wei (2008) 9-phase parallel Poisson-disk sampling over an exact 16-cell halo.
    ///
    /// Each global cell of width `c = min_dist / sqrt(2)` can hold at most one sample and belongs
    /// to one of `3 x 3 = 9` conflict-free phases. Evaluating phases `0..9` sequentially over a
    /// `16`-cell halo (`2 * (9 - 1)`) guarantees mathematically exact global equivalence inside
    /// `[rect_min, rect_max)` with zero tile-boundary seams or spacing violations.
    #[allow(clippy::too_many_arguments)]
    fn generate_wei_poisson(
        &self,
        heightmap: &TiledHeightmap,
        splat: Option<&SplatMap>,
        species_idx: usize,
        rule: &SpeciesRule,
        species_seed: u64,
        rect_min: [f64; 2],
        rect_max: [f64; 2],
        min_dist: f64,
        attempts: u32,
        clump: Option<ClumpParams>,
        higher_priority_grid: &SpatialHashGrid<i32>,
    ) -> Vec<ScatterInstance> {
        let cell_size = min_dist / SQRT_2;
        let min_dist_sq = min_dist * min_dist;
        // Exact dependency radius for 9 phases (Chebyshev check radius = 2 per phase).
        const HALO_CELLS: i64 = 16;

        let core_min_gx = (rect_min[0] / cell_size).floor() as i64;
        let core_max_gx = (rect_max[0] / cell_size).floor() as i64;
        let core_min_gz = (rect_min[1] / cell_size).floor() as i64;
        let core_max_gz = (rect_max[1] / cell_size).floor() as i64;

        let win_min_gx = core_min_gx - HALO_CELLS;
        let win_max_gx = core_max_gx + HALO_CELLS;
        let win_min_gz = core_min_gz - HALO_CELLS;
        let win_max_gz = core_max_gz + HALO_CELLS;

        let w = (win_max_gx - win_min_gx + 1) as usize;
        let h = (win_max_gz - win_min_gz + 1) as usize;
        let mut accepted: Vec<Option<(f64, f64, u64)>> = vec![None; w * h];

        let natural_density = 0.65 / (min_dist * min_dist);

        // Execute 9 phases in exact global order; shrink active window by 2 cells each phase.
        for phase in 0..9i64 {
            let phase_x = phase % 3;
            let phase_z = phase / 3;
            let shrink = 2 * phase;
            let cur_min_gx = win_min_gx + shrink;
            let cur_max_gx = win_max_gx - shrink;
            let cur_min_gz = win_min_gz + shrink;
            let cur_max_gz = win_max_gz - shrink;

            // Advance to first global coordinate matching `(phase_x, phase_z) mod 3`.
            let start_gx = cur_min_gx + (phase_x - cur_min_gx.rem_euclid(3)).rem_euclid(3);
            let start_gz = cur_min_gz + (phase_z - cur_min_gz.rem_euclid(3)).rem_euclid(3);

            let mut gz = start_gz;
            while gz <= cur_max_gz {
                let mut gx = start_gx;
                while gx <= cur_max_gx {
                    let cell_hash = hash_2d(gx, gz, species_seed);

                    // Compute calibrated cell activation probability (including optional clumping).
                    let cell_center_x = (gx as f64 + 0.5) * cell_size;
                    let cell_center_z = (gz as f64 + 0.5) * cell_size;
                    let local_density = match clump {
                        Some(cp) => {
                            let n = fbm_2d(
                                cell_center_x,
                                cell_center_z,
                                &FbmConfig {
                                    seed: cp.seed,
                                    frequency: 0.5 / cp.radius_m,
                                    octaves: 3,
                                    lacunarity: 2.0,
                                    persistence: 0.5,
                                    warp_strength_m: 0.0,
                                    warp_frequency: 0.0,
                                },
                            ) as f32;
                            if n >= cp.threshold {
                                let t = ((n - cp.threshold) / (1.0 - cp.threshold)).clamp(0.0, 1.0);
                                f64::from(rule.density_per_m2)
                                    * f64::from(1.0 + (cp.density_scale - 1.0) * t)
                            } else {
                                f64::from(rule.density_per_m2) * f64::from(cp.background_scale)
                            }
                        }
                        None => f64::from(rule.density_per_m2),
                    };

                    let cell_prob = if local_density >= natural_density {
                        1.0
                    } else {
                        // Compensate smoothly for Poisson neighbor rejection at intermediate densities.
                        let d_r2 = local_density * min_dist * min_dist;
                        (0.5 * d_r2 / (1.0 - 0.85 * d_r2).max(0.15)).clamp(0.0, 1.0)
                    };

                    let mut cell_rng = Rng64::new(cell_hash);
                    if cell_rng.next_f64() <= cell_prob {
                        for attempt in 0..u64::from(attempts) {
                            let ah = hash_3d(gx, gz, attempt, species_seed);
                            let mut arng = Rng64::new(ah);
                            let wx = (gx as f64 + arng.next_f64()) * cell_size;
                            let wz = (gz as f64 + arng.next_f64()) * cell_size;

                            // Check 5x5 neighborhood (Chebyshev distance <= 2) for Poisson violations.
                            // Phase 0 has no prior phases; later phases shrink by >= 2 cells so neighbors stay in-window.
                            let mut conflict = false;
                            if phase > 0 {
                                'nbr: for dz in -2..=2i64 {
                                    let n_gz = gz + dz;
                                    if n_gz < win_min_gz || n_gz > win_max_gz {
                                        continue;
                                    }
                                    let nz = (n_gz - win_min_gz) as usize;
                                    for dx in -2..=2i64 {
                                        if dx == 0 && dz == 0 {
                                            continue;
                                        }
                                        let n_gx = gx + dx;
                                        if n_gx < win_min_gx || n_gx > win_max_gx {
                                            continue;
                                        }
                                        let nx = (n_gx - win_min_gx) as usize;
                                        if let Some((ox, oz, _)) = accepted[nz * w + nx] {
                                            let ddx = wx - ox;
                                            let ddz = wz - oz;
                                            if ddx * ddx + ddz * ddz < min_dist_sq {
                                                conflict = true;
                                                break 'nbr;
                                            }
                                        }
                                    }
                                }
                            }
                            if conflict {
                                continue;
                            }

                            // Verify terrain/mask/cross-species eligibility so rejected points do not block valid neighbors.
                            if !self.passes_filters(
                                heightmap,
                                splat,
                                rule,
                                wx,
                                wz,
                                higher_priority_grid,
                            ) {
                                continue;
                            }

                            let lx = (gx - win_min_gx) as usize;
                            let lz = (gz - win_min_gz) as usize;
                            accepted[lz * w + lx] = Some((wx, wz, ah));
                            break;
                        }
                    }

                    gx += 3;
                }
                gz += 3;
            }
        }

        // Collect all accepted points inside `[rect_min, rect_max)` in deterministic cell order.
        let mut out = Vec::new();
        for gz in core_min_gz..=core_max_gz {
            let lz = (gz - win_min_gz) as usize;
            for gx in core_min_gx..=core_max_gx {
                let lx = (gx - win_min_gx) as usize;
                let Some((wx, wz, seed_id)) = accepted[lz * w + lx] else {
                    continue;
                };
                if wx < rect_min[0] || wx >= rect_max[0] || wz < rect_min[1] || wz >= rect_max[1] {
                    continue;
                }
                if let Some(inst) = self.build_instance_unchecked_filters(
                    heightmap,
                    species_idx,
                    rule,
                    seed_id,
                    wx,
                    wz,
                ) {
                    out.push(inst);
                }
            }
        }
        out
    }

    fn passes_filters(
        &self,
        heightmap: &TiledHeightmap,
        splat: Option<&SplatMap>,
        rule: &SpeciesRule,
        wx: f64,
        wz: f64,
        higher_priority_grid: &SpatialHashGrid<i32>,
    ) -> bool {
        if !heightmap.contains_world_xz(wx, wz) {
            return false;
        }
        let surface = heightmap.sample_surface(wx, wz, SampleMode::Bilinear);
        if surface.height_m < rule.min_altitude_m || surface.height_m > rule.max_altitude_m {
            return false;
        }
        if surface.slope_deg < rule.min_slope_deg || surface.slope_deg > rule.max_slope_deg {
            return false;
        }
        if let Some([cmin, cmax]) = rule.curvature_range {
            if surface.curvature.normalized < cmin || surface.curvature.normalized > cmax {
                return false;
            }
        }

        let weights = splat.map(|sm| sm.sample_weights(wx, wz));
        if !rule.allowed_layers.is_empty() {
            if let Some(w) = weights {
                let ok = rule
                    .allowed_layers
                    .iter()
                    .any(|f| f.layer_index < MAX_SPLAT_LAYERS && w[f.layer_index] >= f.min_weight);
                if !ok {
                    return false;
                }
            }
        }

        for mask in &self.rules.exclusion_masks {
            if mask.applies_to(&rule.excluded_mask_tags) && mask.excludes(wx, wz, weights) {
                return false;
            }
        }

        if rule.avoid_higher_priority_radius_m > 0.0
            && higher_priority_grid.has_neighbor_within(
                wx,
                wz,
                f64::from(rule.avoid_higher_priority_radius_m),
            )
        {
            return false;
        }

        true
    }

    #[allow(clippy::too_many_arguments)]
    fn try_build_instance(
        &self,
        heightmap: &TiledHeightmap,
        splat: Option<&SplatMap>,
        species_idx: usize,
        rule: &SpeciesRule,
        seed_id: u64,
        wx: f64,
        wz: f64,
        higher_priority_grid: &SpatialHashGrid<i32>,
    ) -> Option<ScatterInstance> {
        if !self.passes_filters(heightmap, splat, rule, wx, wz, higher_priority_grid) {
            return None;
        }
        self.build_instance_unchecked_filters(heightmap, species_idx, rule, seed_id, wx, wz)
    }

    fn build_instance_unchecked_filters(
        &self,
        heightmap: &TiledHeightmap,
        species_idx: usize,
        rule: &SpeciesRule,
        seed_id: u64,
        wx: f64,
        wz: f64,
    ) -> Option<ScatterInstance> {
        let surface = heightmap.sample_surface(wx, wz, SampleMode::Bilinear);
        let mut rng = Rng64::new(splitmix64(seed_id ^ 0x5CA7_7E00_0001));

        let base_scale = rng.range_f32(rule.scale_range[0], rule.scale_range[1]);
        let nu = rule.non_uniform_scale_jitter.clamp(0.0, 0.5);
        let scale = if nu > 0.0 {
            let jx = 1.0 + (rng.next_f32() * 2.0 - 1.0) * nu;
            let jy = 1.0 + (rng.next_f32() * 2.0 - 1.0) * nu;
            let jz = 1.0 + (rng.next_f32() * 2.0 - 1.0) * nu;
            [base_scale * jx, base_scale * jy, base_scale * jz]
        } else {
            [base_scale, base_scale, base_scale]
        };

        let yaw_deg = rng.range_f32(rule.yaw_range_deg[0], rule.yaw_range_deg[1]);
        let lean = rule.pitch_roll_jitter_deg.clamp(0.0, 90.0);
        let pitch_rad = ((rng.next_f32() * 2.0 - 1.0) * lean).to_radians();
        let roll_rad = ((rng.next_f32() * 2.0 - 1.0) * lean).to_radians();

        let surf_n = Vec3::from_array(surface.normal).normalize_or(Vec3::Y);
        let blended_up = Vec3::Y
            .lerp(surf_n, rule.align_to_normal.clamp(0.0, 1.0))
            .normalize_or(Vec3::Y);
        let align_q = Quat::from_rotation_arc(Vec3::Y, blended_up);
        let yaw_q = Quat::from_rotation_y(yaw_deg.to_radians());
        let tilt_q = Quat::from_euler(EulerRot::XYZ, pitch_rad, 0.0, roll_rad);
        let rotation = (align_q * yaw_q * tilt_q).normalize();

        let wind_phase = rng.next_f32() * std::f32::consts::TAU;

        Some(ScatterInstance {
            stable_id: seed_id,
            species_index: species_idx as u16,
            position: [wx, f64::from(surface.height_m - rule.sink_offset_m), wz],
            rotation: rotation.to_array(),
            scale,
            wind_phase,
            slope_deg: surface.slope_deg,
            impostor_enabled: rule.lod.use_impostor,
        })
    }
}

#[derive(Clone, Copy)]
struct ClumpParams {
    radius_m: f64,
    density_scale: f32,
    background_scale: f32,
    threshold: f32,
    seed: u64,
}

fn internal_poisson_halo_m(mode: &PlacementMode) -> f64 {
    match *mode {
        PlacementMode::PoissonDisk { min_distance_m, .. }
        | PlacementMode::ClumpedPoisson { min_distance_m, .. } => {
            16.0 * (f64::from(min_distance_m) / SQRT_2)
        }
        PlacementMode::JitteredGrid { .. } => 0.0,
    }
}

/// Even-odd ray-casting point-in-polygon test in 2D XZ.
fn point_in_polygon(x: f64, z: f64, poly: &[[f64; 2]]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let xi = poly[i][0];
        let zi = poly[i][1];
        let xj = poly[j][0];
        let zj = poly[j][1];
        let intersects =
            ((zi > z) != (zj > z)) && (x < (xj - xi) * (z - zi) / (zj - zi + 1e-30) + xi);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Squared Euclidean distance from `(x, z)` to 2D line segment `a..b`.
fn point_segment_dist_sq(x: f64, z: f64, a: [f64; 2], b: [f64; 2]) -> f64 {
    let abx = b[0] - a[0];
    let abz = b[1] - a[1];
    let len2 = abx * abx + abz * abz;
    let t = if len2 <= 1e-12 {
        0.0
    } else {
        (((x - a[0]) * abx + (z - a[1]) * abz) / len2).clamp(0.0, 1.0)
    };
    let px = a[0] + abx * t;
    let pz = a[1] + abz * t;
    let dx = x - px;
    let dz = z - pz;
    dx * dx + dz * dz
}
