//! Procedural open-world forests (100,000+ trees/km²) with rule-based scatter,
//! LOD/impostor classification, and sparse delta persistence for cutting, regrowth,
//! and building-proximity exclusion.

use crate::large_world::WorldPos;
use crate::open_terrain::{TerrainConfig, TerrainTile};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Species placement, rendering, and regrowth rules supplied as data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TreeSpeciesDef {
    pub id: String,
    pub min_height_m: f32,
    pub max_height_m: f32,
    pub max_slope_deg: f32,
    /// Bitmask of allowed terrain layers (`bit i` = layer `i` in `0..8`).
    pub allowed_layers_mask: u8,
    /// Target trees per square kilometre before slope/mask/exclusion filtering.
    pub density_per_km2: f32,
    pub min_scale: f32,
    pub max_scale: f32,
    pub trunk_radius_m: f32,
    pub height_m: f32,
    pub canopy_radius_m: f32,
    pub lod1_distance_m: f32,
    pub impostor_distance_m: f32,
    /// Simulation seconds from cut to full regrowth (supplied by game data).
    pub regrow_duration_s: f64,
    /// Fraction of `regrow_duration_s` at which a stump grows into a sapling (e.g. `0.5`).
    pub sapling_fraction: f32,
    /// Radius around any building exclusion blocker where cut trees cannot regrow.
    pub regrow_block_radius_m: f32,
    pub foliage_color: [f32; 3],
    pub bark_color: [f32; 3],
}

impl TreeSpeciesDef {
    pub fn default_conifer() -> Self {
        Self {
            id: "conifer_tall".into(),
            min_height_m: 35.0,
            max_height_m: 620.0,
            max_slope_deg: 30.0,
            allowed_layers_mask: (1 << 1) | (1 << 2), // forest_soil + meadow_grass
            density_per_km2: 110_000.0,
            min_scale: 0.75,
            max_scale: 1.45,
            trunk_radius_m: 0.35,
            height_m: 14.0,
            canopy_radius_m: 3.2,
            lod1_distance_m: 45.0,
            impostor_distance_m: 150.0,
            regrow_duration_s: 600.0,
            sapling_fraction: 0.5,
            regrow_block_radius_m: 6.0,
            foliage_color: [0.11, 0.24, 0.12],
            bark_color: [0.24, 0.16, 0.10],
        }
    }

    pub fn default_understory() -> Self {
        Self {
            id: "understory_pine".into(),
            min_height_m: 30.0,
            max_height_m: 540.0,
            max_slope_deg: 34.0,
            allowed_layers_mask: (1 << 1) | (1 << 2),
            density_per_km2: 24_000.0,
            min_scale: 0.45,
            max_scale: 0.85,
            trunk_radius_m: 0.18,
            height_m: 6.5,
            canopy_radius_m: 1.9,
            lod1_distance_m: 35.0,
            impostor_distance_m: 130.0,
            regrow_duration_s: 600.0,
            sapling_fraction: 0.5,
            regrow_block_radius_m: 6.0,
            foliage_color: [0.15, 0.30, 0.14],
            bark_color: [0.26, 0.18, 0.12],
        }
    }
}

/// Kind of exclusion zone blocking tree scatter and/or tree regrowth.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExclusionKind {
    BuildingFoundation,
    Road,
    River,
    Clearing,
}

/// Circular exclusion zone in 64-bit world coordinates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExclusionZone {
    pub id: String,
    pub center: WorldPos,
    pub radius_m: f32,
    pub kind: ExclusionKind,
}

impl ExclusionZone {
    #[inline]
    pub fn contains_xz(&self, pos: WorldPos, extra_radius_m: f32) -> bool {
        let r = f64::from((self.radius_m + extra_radius_m).max(0.0));
        let dx = pos.0[0] - self.center.0[0];
        let dz = pos.0[2] - self.center.0[2];
        dx * dx + dz * dz <= r * r
    }
}

/// Stable deterministic identifier for a procedurally scattered tree instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TreeInstanceId {
    pub cell_x: i32,
    pub cell_z: i32,
    pub local_idx: u32,
}

/// Live visual/gameplay lifecycle stage of a tree instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeStage {
    Intact,
    Stump,
    Sapling,
    BlockedStump,
}

/// Sparse delta record stored ONLY for trees that have been cut (zero records for untouched trees).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TreeDeltaRecord {
    pub cut_at_sim_time_s: f64,
    pub regrow_duration_s: f64,
    pub sapling_fraction: f32,
    pub regrow_block_radius_m: f32,
    pub world_pos: WorldPos,
}

/// One scattered tree instance in a loaded cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeInstance {
    pub id: TreeInstanceId,
    pub pos: WorldPos,
    pub scale: f32,
    pub yaw: f32,
    pub species_idx: u8,
    pub wind_phase: f32,
    pub stage: TreeStage,
    pub growth_t: f32,
}

/// Sparse persistence store for forest state across an entire open world.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ForestDeltaStore {
    /// Sparse map containing ONLY modified (cut) trees.
    pub deltas: BTreeMap<TreeInstanceId, TreeDeltaRecord>,
    /// Building foundations / structures that prevent nearby stumps from regrowing.
    pub building_blockers: Vec<ExclusionZone>,
}

impl ForestDeltaStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn delta_count(&self) -> usize {
        self.deltas.len()
    }

    pub fn add_building_blocker(
        &mut self,
        id: impl Into<String>,
        center: WorldPos,
        radius_m: f32,
    ) -> Result<(), String> {
        if !center.0[0].is_finite()
            || !center.0[1].is_finite()
            || !center.0[2].is_finite()
            || !radius_m.is_finite()
            || radius_m < 0.0
            || radius_m > 2_000.0
        {
            return Err(format!(
                "building blocker requires finite center and radius_m in 0..=2000 (got {radius_m})"
            ));
        }
        self.building_blockers.push(ExclusionZone {
            id: id.into(),
            center,
            radius_m,
            kind: ExclusionKind::BuildingFoundation,
        });
        Ok(())
    }

    pub fn remove_building_blocker(&mut self, id: &str) -> bool {
        let before = self.building_blockers.len();
        self.building_blockers.retain(|b| b.id != id);
        self.building_blockers.len() != before
    }

    /// Record a tree as cut down at `sim_time_s`.
    pub fn cut_tree(
        &mut self,
        id: TreeInstanceId,
        world_pos: WorldPos,
        species: &TreeSpeciesDef,
        sim_time_s: f64,
    ) {
        self.deltas.insert(
            id,
            TreeDeltaRecord {
                cut_at_sim_time_s: sim_time_s,
                regrow_duration_s: species.regrow_duration_s.max(1.0),
                sapling_fraction: species.sapling_fraction.clamp(0.05, 0.95),
                regrow_block_radius_m: species.regrow_block_radius_m.max(0.0),
                world_pos,
            },
        );
    }

    /// Find and cut the nearest intact tree within `max_dist_m` of `world_pos`.
    pub fn cut_nearest_tree(
        &mut self,
        trees: &mut [TreeInstance],
        species_list: &[TreeSpeciesDef],
        world_pos: WorldPos,
        max_dist_m: f64,
        sim_time_s: f64,
    ) -> Option<TreeInstanceId> {
        if !max_dist_m.is_finite()
            || max_dist_m < 0.0
            || !sim_time_s.is_finite()
            || !world_pos.0[0].is_finite()
            || !world_pos.0[2].is_finite()
        {
            return None;
        }
        let mut best_idx = None;
        let mut best_d2 = max_dist_m * max_dist_m;
        for (i, t) in trees.iter().enumerate() {
            if t.stage != TreeStage::Intact {
                continue;
            }
            let dx = t.pos.0[0] - world_pos.0[0];
            let dz = t.pos.0[2] - world_pos.0[2];
            let d2 = dx * dx + dz * dz;
            if d2 <= best_d2 {
                best_d2 = d2;
                best_idx = Some(i);
            }
        }
        let idx = best_idx?;
        let t = &mut trees[idx];
        let sp = species_list
            .get(t.species_idx as usize)
            .cloned()
            .unwrap_or_else(TreeSpeciesDef::default_conifer);
        self.cut_tree(t.id, t.pos, &sp, sim_time_s);
        t.stage = TreeStage::Stump;
        t.growth_t = 0.0;
        Some(t.id)
    }

    #[inline]
    pub fn is_blocked_by_building(&self, pos: WorldPos, block_radius_m: f32) -> bool {
        self.building_blockers
            .iter()
            .any(|b| b.contains_xz(pos, block_radius_m))
    }

    /// Evaluate the current stage `(TreeStage, growth_t)` of a tree at `sim_time_s`.
    pub fn evaluate_stage(&self, id: TreeInstanceId, sim_time_s: f64) -> (TreeStage, f32) {
        let Some(rec) = self.deltas.get(&id) else {
            return (TreeStage::Intact, 1.0);
        };
        let elapsed = (sim_time_s - rec.cut_at_sim_time_s).max(0.0);
        if self.is_blocked_by_building(rec.world_pos, rec.regrow_block_radius_m) {
            return (TreeStage::BlockedStump, 0.0);
        }
        let progress = (elapsed / rec.regrow_duration_s.max(1.0)) as f32;
        if progress >= 1.0 {
            (TreeStage::Intact, 1.0)
        } else if progress >= rec.sapling_fraction {
            (TreeStage::Sapling, progress)
        } else {
            (TreeStage::Stump, progress)
        }
    }

    /// Prune any cut-tree deltas that have finished regrowing (and are not blocked by a building).
    /// Returns the number of trees that transitioned back to `Intact`.
    pub fn tick_regrowth(&mut self, sim_time_s: f64) -> usize {
        let mut regrown = Vec::new();
        for (&id, rec) in &self.deltas {
            if self.is_blocked_by_building(rec.world_pos, rec.regrow_block_radius_m) {
                continue;
            }
            if sim_time_s - rec.cut_at_sim_time_s >= rec.regrow_duration_s {
                regrown.push(id);
            }
        }
        let count = regrown.len();
        for id in regrown {
            self.deltas.remove(&id);
        }
        count
    }

    /// Apply current delta states to a slice of scattered trees for a loaded cell.
    pub fn apply_to_instances(&self, trees: &mut [TreeInstance], sim_time_s: f64) {
        for t in trees.iter_mut() {
            let (stage, growth_t) = self.evaluate_stage(t.id, sim_time_s);
            t.stage = stage;
            t.growth_t = growth_t;
        }
    }

    /// True O(deltas_in_cell * log N) fast path: touches ONLY trees that have a sparse delta
    /// in `cell` (works on either globally sorted slices or 4x4 sub-cell partitioned slices).
    pub fn apply_to_cell_instances(
        &self,
        cell: (i32, i32),
        trees: &mut [TreeInstance],
        subcell_offsets: Option<&[usize; 17]>,
        sim_time_s: f64,
    ) -> usize {
        if self.deltas.is_empty() || trees.is_empty() {
            return 0;
        }
        let lo = TreeInstanceId {
            cell_x: cell.0,
            cell_z: cell.1,
            local_idx: 0,
        };
        let hi = TreeInstanceId {
            cell_x: cell.0,
            cell_z: cell.1,
            local_idx: u32::MAX,
        };
        let mut updated = 0usize;
        for (&id, _) in self.deltas.range(lo..=hi) {
            let (stage, growth_t) = self.evaluate_stage(id, sim_time_s);
            if let Some(offsets) = subcell_offsets {
                for b in 0..16 {
                    let slice = &mut trees[offsets[b]..offsets[b + 1]];
                    if let Ok(pos) = slice.binary_search_by_key(&id.local_idx, |t| t.id.local_idx) {
                        slice[pos].stage = stage;
                        slice[pos].growth_t = growth_t;
                        updated += 1;
                        break;
                    }
                }
            } else if let Ok(pos) = trees.binary_search_by_key(&id.local_idx, |t| t.id.local_idx) {
                trees[pos].stage = stage;
                trees[pos].growth_t = growth_t;
                updated += 1;
            }
        }
        updated
    }

    pub fn save_json(&self, path: &Path) -> Result<usize, String> {
        #[derive(Serialize)]
        struct DiskForestDeltas<'a> {
            deltas: Vec<(TreeInstanceId, &'a TreeDeltaRecord)>,
            building_blockers: &'a [ExclusionZone],
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| format!("create forest delta dir: {e}"))?;
        }
        let disk = DiskForestDeltas {
            deltas: self.deltas.iter().map(|(&k, v)| (k, v)).collect(),
            building_blockers: &self.building_blockers,
        };
        let data = serde_json::to_vec_pretty(&disk)
            .map_err(|e| format!("serialize forest deltas: {e}"))?;
        fs::write(path, &data).map_err(|e| format!("write forest deltas: {e}"))?;
        Ok(data.len())
    }

    pub fn load_json(path: &Path) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct DiskForestDeltas {
            deltas: Vec<(TreeInstanceId, TreeDeltaRecord)>,
            building_blockers: Vec<ExclusionZone>,
        }
        let data = fs::read(path).map_err(|e| format!("read forest deltas: {e}"))?;
        let disk: DiskForestDeltas =
            serde_json::from_slice(&data).map_err(|e| format!("parse forest deltas: {e}"))?;
        Ok(Self {
            deltas: disk.deltas.into_iter().collect(),
            building_blockers: disk.building_blockers,
        })
    }
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[inline]
fn hash_f32(h: u64) -> f32 {
    ((h >> 40) as f32) * (1.0 / 16_777_216.0)
}

/// Deterministically scatter procedural forest trees across one terrain tile from species rules
/// and exclusion zones, without needing any saved per-tree records.
///
/// Supports `100,000+` trees per 1 km² cell via stratified jittered grid hashing.
pub fn scatter_cell_trees(
    tile: &TerrainTile,
    config: &TerrainConfig,
    species_list: &[TreeSpeciesDef],
    exclusions: &[ExclusionZone],
    world_seed: u64,
    deltas: Option<&ForestDeltaStore>,
    sim_time_s: f64,
) -> Vec<TreeInstance> {
    let (ox, oz) = config.tile_origin_world(tile.coord);
    let tile_size = config.tile_size_m;
    let area_km2 = (tile_size * tile_size) / 1_000_000.0;
    let q = tile.quad_count_per_axis();
    let spacing = (tile_size / f64::from(q)) as f32;

    let mut out = Vec::new();

    for (sp_idx, sp) in species_list.iter().enumerate().take(64) {
        let target_count = ((f64::from(sp.density_per_km2.max(0.0)) * area_km2).round() as usize).min(250_000);
        if target_count == 0 {
            continue;
        }
        let grid_n = ((target_count as f64).sqrt().round().max(1.0) as u32).min(4096);
        let cell_step = tile_size / f64::from(grid_n);
        let sp_seed = splitmix64(
            world_seed
                ^ ((tile.coord.0 as i64 as u64).wrapping_mul(0x517c_c1b7_2722_0a95))
                ^ ((tile.coord.1 as i64 as u64).wrapping_mul(0x94d0_49bb_1331_11eb))
                ^ ((sp_idx as u64).wrapping_mul(0x2545_f491_4f6c_dd1d)),
        );

        for gz in 0..grid_n {
            for gx in 0..grid_n {
                let h0 = splitmix64(sp_seed ^ ((u64::from(gz) << 32) | u64::from(gx)));
                let h1 = splitmix64(h0);
                let h2 = splitmix64(h1);

                let jx = f64::from(hash_f32(h0));
                let jz = f64::from(hash_f32(h1));
                let wx = ox + (f64::from(gx) + jx) * cell_step;
                let wz = oz + (f64::from(gz) + jz) * cell_step;
                let u = ((wx - ox) / tile_size).clamp(0.0, 1.0);
                let v = ((wz - oz) / tile_size).clamp(0.0, 1.0);

                // Skip cave/tunnel holes.
                let qx = ((u * f64::from(q)).floor() as u32).min(q - 1);
                let qz = ((v * f64::from(q)).floor() as u32).min(q - 1);
                if tile.is_hole(qx, qz) {
                    continue;
                }

                // Height & slope filter.
                let wy = tile.height_at_uv(u, v);
                if wy < sp.min_height_m || wy > sp.max_height_m {
                    continue;
                }
                let ix = ((u * f64::from(q)).round() as u32).min(tile.samples - 1);
                let iz = ((v * f64::from(q)).round() as u32).min(tile.samples - 1);
                let normal = tile.normal_at_grid(ix, iz, spacing);
                let slope_deg = normal[1].clamp(-1.0, 1.0).acos().to_degrees();
                if slope_deg > sp.max_slope_deg {
                    continue;
                }

                // Terrain layer bitmask filter (dominant layer must be allowed).
                let lw = tile.layer_weights[tile.sample_idx(ix, iz)];
                let mut dom_layer = 0usize;
                let mut dom_val = 0u8;
                for (li, &w) in lw.iter().enumerate() {
                    if w > dom_val {
                        dom_val = w;
                        dom_layer = li;
                    }
                }
                if (sp.allowed_layers_mask & (1u8 << (dom_layer as u8))) == 0 {
                    continue;
                }

                let pos = WorldPos::new(wx, f64::from(wy), wz);
                if exclusions.iter().any(|ex| ex.contains_xz(pos, 0.0)) {
                    continue;
                }

                // Stable ID keyed strictly on (species_idx, gz, gx) so terrain edits, holes,
                // splines, or exclusions elsewhere in the cell NEVER renumber surviving trees.
                let stable_local_idx =
                    (((sp_idx as u32) & 0x3F) << 26) | ((gz & 0x1FFF) << 13) | (gx & 0x1FFF);
                let id = TreeInstanceId {
                    cell_x: tile.coord.0,
                    cell_z: tile.coord.1,
                    local_idx: stable_local_idx,
                };

                let (stage, growth_t) = match deltas {
                    Some(store) => store.evaluate_stage(id, sim_time_s),
                    None => (TreeStage::Intact, 1.0),
                };

                let scale = sp.min_scale + hash_f32(h2) * (sp.max_scale - sp.min_scale);
                let yaw = hash_f32(h2.rotate_left(17)) * std::f32::consts::TAU;
                let wind_phase = hash_f32(h1.rotate_left(29)) * std::f32::consts::TAU;

                out.push(TreeInstance {
                    id,
                    pos,
                    scale,
                    yaw,
                    species_idx: sp_idx as u8,
                    wind_phase,
                    stage,
                    growth_t,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_terrain::OpenTerrain;

    #[test]
    fn forest_100k_trees_per_km2_uses_sparse_deltas_and_regrowth_rules() {
        let cfg = TerrainConfig {
            world_size_m: 1_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 65,
            ..TerrainConfig::default()
        };
        let terrain = OpenTerrain::new_flat(cfg.clone(), 120.0).unwrap();
        let tile = terrain.tiles.get(&(0, 0)).unwrap();
        let species = vec![TreeSpeciesDef::default_conifer()];
        let mut store = ForestDeltaStore::new();

        // Scatter 110,000 trees in 1 km² with ZERO saved delta records.
        let mut trees = scatter_cell_trees(tile, &cfg, &species, &[], 99, Some(&store), 0.0);
        assert!(
            trees.len() >= 100_000,
            "expected >= 100,000 trees in 1 km² forest tile, got {}",
            trees.len()
        );
        assert_eq!(store.delta_count(), 0, "untouched forest must store 0 delta records");

        // Cut one tree -> exactly 1 sparse delta record stored.
        let target_pos = trees[500].pos;
        let cut_id = store
            .cut_nearest_tree(&mut trees, &species, target_pos, 5.0, 100.0)
            .expect("must cut target tree");
        assert_eq!(store.delta_count(), 1);
        assert_eq!(store.evaluate_stage(cut_id, 100.0).0, TreeStage::Stump);

        // Save sparse deltas to disk and reload in a fresh store: stays cut with tiny file size.
        let tmp = std::env::temp_dir().join(format!("aether_forest_deltas_{}.json", std::process::id()));
        let bytes = store.save_json(&tmp).unwrap();
        assert!(bytes < 2048, "1 cut tree delta file should be < 2 KiB, got {bytes}");
        let mut reloaded = ForestDeltaStore::load_json(&tmp).unwrap();
        let _ = fs::remove_file(&tmp);
        assert_eq!(reloaded.delta_count(), 1);
        assert_eq!(reloaded.evaluate_stage(cut_id, 250.0).0, TreeStage::Stump);

        // Building within regrow block radius blocks regrowth even past regrow_duration_s!
        reloaded
            .add_building_blocker("cabin_1", target_pos, 3.0)
            .unwrap();
        let past_regrow = 100.0 + species[0].regrow_duration_s + 500.0;
        assert_eq!(reloaded.evaluate_stage(cut_id, past_regrow).0, TreeStage::BlockedStump);
        assert_eq!(reloaded.tick_regrowth(past_regrow), 0);

        // Removing the building blocker allows sapling at 50% and full regrowth at 100% (pruning delta).
        assert!(reloaded.remove_building_blocker("cabin_1"));
        let mid_time = 100.0 + species[0].regrow_duration_s * 0.6;
        assert_eq!(reloaded.evaluate_stage(cut_id, mid_time).0, TreeStage::Sapling);
        assert_eq!(reloaded.evaluate_stage(cut_id, past_regrow).0, TreeStage::Intact);
        assert_eq!(reloaded.tick_regrowth(past_regrow), 1);
        assert_eq!(reloaded.delta_count(), 0, "regrown tree delta must be pruned");
    }

    #[test]
    fn challenger_edge_cases_double_cut_negative_radius_and_overlapping_blockers() {
        let cfg = TerrainConfig {
            world_size_m: 1_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 33,
            ..TerrainConfig::default()
        };
        let terrain = OpenTerrain::new_flat(cfg.clone(), 50.0).unwrap();
        let tile = terrain.tiles.get(&(0, 0)).unwrap();
        let mut sp = TreeSpeciesDef::default_conifer();
        sp.density_per_km2 = 2_000.0;
        let species = vec![sp];
        let mut store = ForestDeltaStore::new();
        let mut trees = scatter_cell_trees(tile, &cfg, &species, &[], 42, Some(&store), 0.0);
        assert!(!trees.is_empty());

        let target = trees[0].pos;
        // Negative or NaN max_dist_m must NEVER cut a tree.
        assert!(store.cut_nearest_tree(&mut trees, &species, target, -10.0, 10.0).is_none());
        assert!(store.cut_nearest_tree(&mut trees, &species, target, f64::NAN, 10.0).is_none());
        assert_eq!(store.delta_count(), 0);

        // Far away position with no tree within 1 m returns None.
        assert!(store
            .cut_nearest_tree(&mut trees, &species, WorldPos::new(-5_000.0, 0.0, -5_000.0), 1.0, 10.0)
            .is_none());

        // Cutting the exact tree twice does not double-cut the same stump.
        let cut_id = store
            .cut_nearest_tree(&mut trees, &species, target, 0.05, 10.0)
            .expect("first cut must succeed");
        assert!(
            store
                .cut_nearest_tree(&mut trees, &species, target, 0.05, 11.0)
                .is_none(),
            "already-stump tree must not be cut a second time"
        );
        assert_eq!(store.delta_count(), 1);

        // Two overlapping building blockers: removing only one must still block regrowth.
        store.add_building_blocker("hut_a", target, 4.0).unwrap();
        store.add_building_blocker("hut_b", target, 4.0).unwrap();
        // Non-finite or negative building blockers must be rejected.
        assert!(store
            .add_building_blocker("bad_nan", WorldPos::new(f64::NAN, 0.0, 0.0), 4.0)
            .is_err());
        assert!(store
            .add_building_blocker("bad_neg", target, -1.0)
            .is_err());
        assert!(store
            .add_building_blocker("bad_inf", target, f32::INFINITY)
            .is_err());
        let past_regrow = 10.0 + species[0].regrow_duration_s + 100.0;
        assert!(store.remove_building_blocker("hut_a"));
        assert_eq!(store.evaluate_stage(cut_id, past_regrow).0, TreeStage::BlockedStump);
        assert_eq!(store.tick_regrowth(past_regrow), 0);
        assert!(store.remove_building_blocker("hut_b"));
        assert_eq!(store.tick_regrowth(past_regrow), 1);
        assert_eq!(store.delta_count(), 0);
    }

    #[test]
    fn forest_stable_tree_ids_survive_terrain_edit_and_rescatter() {
        let cfg = TerrainConfig {
            world_size_m: 1_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 65,
            ..TerrainConfig::default()
        };
        let mut terrain = OpenTerrain::new_flat(cfg.clone(), 120.0).unwrap();
        let mut sp = TreeSpeciesDef::default_conifer();
        sp.density_per_km2 = 4_000.0;
        let species = vec![sp];
        let mut store = ForestDeltaStore::new();

        let mut trees_before = scatter_cell_trees(
            terrain.tiles.get(&(0, 0)).unwrap(),
            &cfg,
            &species,
            &[],
            1234,
            Some(&store),
            0.0,
        );
        let count_before = trees_before.len();
        assert!(count_before > 3_000);

        // Pick 3 intact trees in the south half (z > 600 m) and cut them.
        let targets: Vec<(TreeInstanceId, WorldPos)> = trees_before
            .iter()
            .filter(|t| t.pos.0[2] > 600.0)
            .take(3)
            .map(|t| (t.id, t.pos))
            .collect();
        assert_eq!(targets.len(), 3);
        for &(_, pos) in &targets {
            store
                .cut_nearest_tree(&mut trees_before, &species, pos, 0.2, 50.0)
                .expect("cut target tree");
        }
        assert_eq!(store.delta_count(), 3);

        // Save deltas, then heavily edit terrain in the north half (z < 400 m):
        // punch a huge cave hole + paint asphalt, removing hundreds of earlier-index trees!
        let tmp = std::env::temp_dir().join(format!(
            "aether_stable_ids_{}.json",
            std::process::id()
        ));
        store.save_json(&tmp).unwrap();
        let reloaded = ForestDeltaStore::load_json(&tmp).unwrap();
        let _ = fs::remove_file(&tmp);

        let _ = terrain.set_hole_circle(250.0, 200.0, 140.0, true).unwrap();
        let _ = terrain.paint_layer(700.0, 200.0, 140.0, 6, 1.0).unwrap();

        // Re-scatter the edited cell with reloaded deltas.
        let trees_after = scatter_cell_trees(
            terrain.tiles.get(&(0, 0)).unwrap(),
            &cfg,
            &species,
            &[],
            1234,
            Some(&reloaded),
            60.0,
        );
        assert!(
            trees_after.len() < count_before - 100,
            "terrain edits must remove > 100 trees so a running counter would have shifted IDs"
        );

        // Verify the EXACT 3 cut trees at the exact same (x, z) positions are Stump, and ONLY those 3!
        let stumps: Vec<&TreeInstance> = trees_after
            .iter()
            .filter(|t| t.stage == TreeStage::Stump)
            .collect();
        assert_eq!(stumps.len(), 3, "exactly the 3 cut trees must be stumps after edit + rescatter");
        for (orig_id, orig_pos) in targets {
            let found = stumps
                .iter()
                .find(|t| t.id == orig_id)
                .expect("cut tree ID must survive terrain edit");
            assert!(
                found.pos.horizontal_distance_m(orig_pos) < 1e-6,
                "stump ID landed on a different tree after terrain edit"
            );
        }
    }
}
