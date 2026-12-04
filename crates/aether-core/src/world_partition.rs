//! World Partition spatial grid cell streamer (with load/unload hysteresis) and pure-Rust
//! spatial vertex-clustering Mesh LOD Decimator preserving normals, UVs, and valid topology.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CellCoord {
    pub x: i32,
    pub z: i32,
}

#[derive(Clone, Debug, Default)]
pub struct PartitionDelta {
    pub loaded_cells: Vec<CellCoord>,
    pub unloaded_cells: Vec<CellCoord>,
    pub loaded_entities: Vec<u32>,
    pub unloaded_entities: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct WorldPartition {
    pub cell_size: f32,
    pub load_radius: f32,
    pub unload_radius: f32,
    cells: HashMap<CellCoord, Vec<u32>>,
    loaded: HashSet<CellCoord>,
}

impl WorldPartition {
    pub fn new(cell_size: f32, load_radius: f32, unload_radius: f32) -> Self {
        let cs = cell_size.max(1.0);
        let lr = load_radius.max(cs);
        let ur = unload_radius.max(lr);
        Self {
            cell_size: cs,
            load_radius: lr,
            unload_radius: ur,
            cells: HashMap::new(),
            loaded: HashSet::new(),
        }
    }

    pub fn cell_of(&self, position: [f32; 3]) -> CellCoord {
        CellCoord {
            x: (position[0] / self.cell_size).floor() as i32,
            z: (position[2] / self.cell_size).floor() as i32,
        }
    }

    pub fn register_entity(&mut self, entity_id: u32, position: [f32; 3]) -> CellCoord {
        let cell = self.cell_of(position);
        self.cells.entry(cell).or_default().push(entity_id);
        cell
    }

    pub fn loaded_cell_count(&self) -> usize {
        self.loaded.len()
    }

    pub fn update(&mut self, camera_pos: [f32; 3]) -> PartitionDelta {
        let mut delta = PartitionDelta::default();
        let cam_x = camera_pos[0];
        let cam_z = camera_pos[2];
        let load_sq = self.load_radius * self.load_radius;
        let unload_sq = self.unload_radius * self.unload_radius;

        let all_cells: Vec<CellCoord> = self.cells.keys().copied().collect();
        for cell in all_cells {
            let cx = (cell.x as f32 + 0.5) * self.cell_size;
            let cz = (cell.z as f32 + 0.5) * self.cell_size;
            let dist_sq = (cx - cam_x).powi(2) + (cz - cam_z).powi(2);
            let is_loaded = self.loaded.contains(&cell);
            if !is_loaded && dist_sq <= load_sq {
                self.loaded.insert(cell);
                delta.loaded_cells.push(cell);
                if let Some(ids) = self.cells.get(&cell) {
                    delta.loaded_entities.extend(ids.iter().copied());
                }
            } else if is_loaded && dist_sq > unload_sq {
                self.loaded.remove(&cell);
                delta.unloaded_cells.push(cell);
                if let Some(ids) = self.cells.get(&cell) {
                    delta.unloaded_entities.extend(ids.iter().copied());
                }
            }
        }
        delta
    }
}

#[derive(Clone, Debug)]
pub struct DecimatedMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// Pure-Rust Mesh LOD Decimator using adaptive spatial vertex clustering.
/// Reduces triangle count toward `target_ratio` in `(0.05, 1.0)`, removes degenerate triangles,
/// and averages clustered positions, unit normals, and UVs cleanly.
pub fn decimate_mesh_lod(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
    target_ratio: f32,
) -> DecimatedMesh {
    let ratio = target_ratio.clamp(0.05, 1.0);
    if positions.is_empty() || indices.len() < 3 || ratio >= 0.99 {
        return DecimatedMesh {
            positions: positions.to_vec(),
            normals: normals.to_vec(),
            uvs: uvs.to_vec(),
            indices: indices.to_vec(),
        };
    }

    let mut min_p = Vec3::splat(f32::INFINITY);
    let mut max_p = Vec3::splat(f32::NEG_INFINITY);
    for &p in positions {
        let v = Vec3::from_array(p);
        min_p = min_p.min(v);
        max_p = max_p.max(v);
    }
    let extent = (max_p - min_p).max(Vec3::splat(1.0e-4));
    let max_dim = extent.x.max(extent.y).max(extent.z);
    // Target grid resolution scales with cube-root of desired vertex count.
    let target_verts = ((positions.len() as f32) * ratio).max(4.0);
    let grid_res = target_verts.cbrt().mul_add(1.65, 2.0).clamp(3.0, 256.0);
    let cell_size = (max_dim / grid_res).max(1.0e-5);

    struct Accum {
        pos: Vec3,
        norm: Vec3,
        uv: [f32; 2],
        count: u32,
        new_index: u32,
    }

    let mut clusters: HashMap<(i32, i32, i32), Accum> = HashMap::new();
    let mut remap = vec![0u32; positions.len()];
    let mut next_index = 0u32;

    for i in 0..positions.len() {
        let p = Vec3::from_array(positions[i]);
        let n = normals.get(i).copied().map_or(Vec3::Y, Vec3::from_array);
        let uv = uvs.get(i).copied().unwrap_or([0.0; 2]);
        let key = (
            ((p.x - min_p.x) / cell_size).floor() as i32,
            ((p.y - min_p.y) / cell_size).floor() as i32,
            ((p.z - min_p.z) / cell_size).floor() as i32,
        );
        let entry = clusters.entry(key).or_insert_with(|| {
            let idx = next_index;
            next_index += 1;
            Accum {
                pos: Vec3::ZERO,
                norm: Vec3::ZERO,
                uv: [0.0; 2],
                count: 0,
                new_index: idx,
            }
        });
        entry.pos += p;
        entry.norm += n;
        entry.uv[0] += uv[0];
        entry.uv[1] += uv[1];
        entry.count += 1;
        remap[i] = entry.new_index;
    }

    let vert_count = next_index as usize;
    let mut out_pos = vec![[0.0; 3]; vert_count];
    let mut out_norm = vec![[0.0, 1.0, 0.0]; vert_count];
    let mut out_uv = vec![[0.0; 2]; vert_count];
    for acc in clusters.values() {
        let idx = acc.new_index as usize;
        let inv = 1.0 / acc.count.max(1) as f32;
        out_pos[idx] = (acc.pos * inv).to_array();
        out_norm[idx] = acc.norm.try_normalize().unwrap_or(Vec3::Y).to_array();
        out_uv[idx] = [acc.uv[0] * inv, acc.uv[1] * inv];
    }

    let mut out_indices = Vec::with_capacity(indices.len());
    let (tris, _) = indices.as_chunks::<3>();
    for tri in tris {
        let a = remap.get(tri[0] as usize).copied().unwrap_or(0);
        let b = remap.get(tri[1] as usize).copied().unwrap_or(0);
        let c = remap.get(tri[2] as usize).copied().unwrap_or(0);
        if a != b && b != c && c != a {
            out_indices.extend_from_slice(&[a, b, c]);
        }
    }

    DecimatedMesh {
        positions: out_pos,
        normals: out_norm,
        uvs: out_uv,
        indices: out_indices,
    }
}

/// Runtime activation state for a World Partition Data Layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DataLayerState {
    Unloaded,
    LoadedRuntime,
    #[default]
    Activated,
}

/// Named World Partition Data Layer (e.g. Base, Gameplay, Cinematics, Destruction, NightLighting).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataLayerDesc {
    pub id: String,
    pub state: DataLayerState,
    pub description: String,
}

/// Streaming lifecycle state of a spatial World Partition cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CellStreamState {
    #[default]
    Unloaded,
    HlodProxy,
    Loading,
    Loaded,
}

/// Deterministic One-File-Per-Actor (OFPA) manifest record for conflict-free multi-dev editing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfpaActorRecord {
    pub entity_id: u32,
    pub cell: CellCoord,
    pub data_layer: String,
    pub relative_path: String,
    pub content_hash: u64,
}

impl OfpaActorRecord {
    pub fn new(entity_id: u32, cell: CellCoord, data_layer: impl Into<String>, payload_bytes: &[u8]) -> Self {
        let data_layer = data_layer.into();
        let relative_path = format!("actors/{}_{}/{entity_id:08x}.aether.actor", cell.x, cell.z);
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for &b in payload_bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        Self {
            entity_id,
            cell,
            data_layer,
            relative_path,
            content_hash: h,
        }
    }
}

/// Input world-space mesh submitted to `HlodClusterBaker`.
#[derive(Clone, Debug, Default)]
pub struct HlodInputMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// Single baked HLOD simplification tier for a spatial cell.
#[derive(Clone, Debug)]
pub struct HlodTier {
    pub level: u8,
    pub screen_size_threshold: f32,
    pub target_ratio: f32,
    pub mesh: DecimatedMesh,
    pub original_triangles: usize,
    pub reduced_triangles: usize,
}

/// Complete multi-tier HLOD proxy bundle for one World Partition cell.
#[derive(Clone, Debug)]
pub struct CellHlodBundle {
    pub cell: CellCoord,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub tiers: Vec<HlodTier>,
    pub total_original_triangles: usize,
}

/// Merges all geometry in a cell and bakes multi-tier HLOD proxy meshes.
pub struct HlodClusterBaker;

impl HlodClusterBaker {
    pub fn bake_cell_hlod(cell: CellCoord, meshes: &[HlodInputMesh]) -> CellHlodBundle {
        let mut merged_pos = Vec::new();
        let mut merged_norm = Vec::new();
        let mut merged_uv = Vec::new();
        let mut merged_idx = Vec::new();
        let mut bmin = Vec3::splat(f32::INFINITY);
        let mut bmax = Vec3::splat(f32::NEG_INFINITY);

        for m in meshes {
            let base = merged_pos.len() as u32;
            for (i, &p) in m.positions.iter().enumerate() {
                let v = Vec3::from_array(p);
                bmin = bmin.min(v);
                bmax = bmax.max(v);
                merged_pos.push(p);
                merged_norm.push(m.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]));
                merged_uv.push(m.uvs.get(i).copied().unwrap_or([0.0, 0.0]));
            }
            for &idx in &m.indices {
                if (idx as usize) < m.positions.len() {
                    merged_idx.push(base + idx);
                }
            }
        }
        if !bmin.x.is_finite() {
            bmin = Vec3::ZERO;
            bmax = Vec3::ZERO;
        }
        let orig_tris = merged_idx.len() / 3;
        let specs = [(1u8, 0.35f32, 0.45f32), (2, 0.14, 0.18), (3, 0.04, 0.06)];
        let mut tiers = Vec::with_capacity(specs.len());
        for (level, screen_size_threshold, target_ratio) in specs {
            let mesh = decimate_mesh_lod(&merged_pos, &merged_norm, &merged_uv, &merged_idx, target_ratio);
            let reduced_triangles = mesh.indices.len() / 3;
            tiers.push(HlodTier {
                level,
                screen_size_threshold,
                target_ratio,
                mesh,
                original_triangles: orig_tris,
                reduced_triangles,
            });
        }
        CellHlodBundle {
            cell,
            bounds_min: bmin.to_array(),
            bounds_max: bmax.to_array(),
            tiers,
            total_original_triangles: orig_tris,
        }
    }
}

/// Per-frame streaming delta produced by `StreamingWorldPartition`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamingPartitionDelta {
    pub loaded_cells: Vec<CellCoord>,
    pub hlod_cells: Vec<CellCoord>,
    pub unloaded_cells: Vec<CellCoord>,
    pub loaded_entities: Vec<u32>,
    pub unloaded_entities: Vec<u32>,
    pub evicted_for_budget: Vec<CellCoord>,
}

/// Production World Partition streamer with Data Layers, OFPA manifests, HLOD proxies,
/// velocity-predicted loading, and LRU cell memory budget eviction.
#[derive(Clone, Debug)]
pub struct StreamingWorldPartition {
    pub cell_size: f32,
    pub load_radius: f32,
    pub unload_radius: f32,
    pub hlod_radius: f32,
    pub max_loaded_cells: usize,
    pub data_layers: BTreeMap<String, DataLayerDesc>,
    cells: BTreeMap<CellCoord, Vec<OfpaActorRecord>>,
    cell_states: BTreeMap<CellCoord, CellStreamState>,
    last_touched_tick: HashMap<CellCoord, u64>,
    hlod_bundles: BTreeMap<CellCoord, CellHlodBundle>,
    tick_counter: u64,
}

impl Default for StreamingWorldPartition {
    fn default() -> Self {
        Self::new(32.0, 48.0, 72.0, 160.0, 16)
    }
}

impl StreamingWorldPartition {
    pub fn new(
        cell_size: f32,
        load_radius: f32,
        unload_radius: f32,
        hlod_radius: f32,
        max_loaded_cells: usize,
    ) -> Self {
        let cs = cell_size.max(1.0);
        let lr = load_radius.max(cs);
        let ur = unload_radius.max(lr);
        let hr = hlod_radius.max(ur);
        let mut data_layers = BTreeMap::new();
        for (id, state, desc) in [
            ("Base", DataLayerState::Activated, "Core static world geometry"),
            ("Gameplay", DataLayerState::Activated, "Interactive gameplay actors & triggers"),
            ("Cinematics", DataLayerState::LoadedRuntime, "Sequencer cameras & cinematic props"),
            ("Destruction", DataLayerState::Activated, "Fracturable structures & debris"),
            ("NightLighting", DataLayerState::Unloaded, "Nocturnal streetlamps & emissive volumes"),
        ] {
            data_layers.insert(
                id.to_string(),
                DataLayerDesc {
                    id: id.to_string(),
                    state,
                    description: desc.to_string(),
                },
            );
        }
        Self {
            cell_size: cs,
            load_radius: lr,
            unload_radius: ur,
            hlod_radius: hr,
            max_loaded_cells: max_loaded_cells.max(1),
            data_layers,
            cells: BTreeMap::new(),
            cell_states: BTreeMap::new(),
            last_touched_tick: HashMap::new(),
            hlod_bundles: BTreeMap::new(),
            tick_counter: 0,
        }
    }

    pub fn cell_of(&self, position: [f32; 3]) -> CellCoord {
        CellCoord {
            x: (position[0] / self.cell_size).floor() as i32,
            z: (position[2] / self.cell_size).floor() as i32,
        }
    }

    pub fn set_data_layer_state(&mut self, id: &str, state: DataLayerState) {
        let entry = self.data_layers.entry(id.to_string()).or_insert_with(|| DataLayerDesc {
            id: id.to_string(),
            state,
            description: "Custom data layer".to_string(),
        });
        entry.state = state;
    }

    pub fn is_layer_active(&self, id: &str) -> bool {
        self.data_layers
            .get(id)
            .is_some_and(|l| l.state == DataLayerState::Activated)
    }

    pub fn register_actor(
        &mut self,
        entity_id: u32,
        position: [f32; 3],
        data_layer: &str,
        payload_bytes: &[u8],
    ) -> OfpaActorRecord {
        let cell = self.cell_of(position);
        let rec = OfpaActorRecord::new(entity_id, cell, data_layer, payload_bytes);
        self.cells.entry(cell).or_default().push(rec.clone());
        self.cell_states.entry(cell).or_insert(CellStreamState::Unloaded);
        rec
    }

    pub fn register_hlod_bundle(&mut self, bundle: CellHlodBundle) {
        self.hlod_bundles.insert(bundle.cell, bundle);
    }

    pub fn hlod_bundle(&self, cell: CellCoord) -> Option<&CellHlodBundle> {
        self.hlod_bundles.get(&cell)
    }

    pub fn cell_state(&self, cell: CellCoord) -> CellStreamState {
        self.cell_states.get(&cell).copied().unwrap_or(CellStreamState::Unloaded)
    }

    pub fn cell_states(&self) -> &BTreeMap<CellCoord, CellStreamState> {
        &self.cell_states
    }

    pub fn loaded_cell_count(&self) -> usize {
        self.cell_states
            .values()
            .filter(|&&s| s == CellStreamState::Loaded)
            .count()
    }

    pub fn hlod_cell_count(&self) -> usize {
        self.cell_states
            .values()
            .filter(|&&s| s == CellStreamState::HlodProxy)
            .count()
    }

    pub fn actor_count(&self) -> usize {
        self.cells.values().map(Vec::len).sum()
    }

    /// Update streaming states using camera position + velocity lookahead prediction and LRU eviction.
    pub fn update_with_velocity(
        &mut self,
        camera_pos: [f32; 3],
        camera_vel: [f32; 3],
        lookahead_s: f32,
    ) -> StreamingPartitionDelta {
        self.tick_counter = self.tick_counter.wrapping_add(1);
        let mut delta = StreamingPartitionDelta::default();
        let look = lookahead_s.clamp(0.0, 4.0);
        let pred_x = camera_pos[0] + camera_vel[0] * look;
        let pred_z = camera_pos[2] + camera_vel[2] * look;

        let load_sq = self.load_radius * self.load_radius;
        let unload_sq = self.unload_radius * self.unload_radius;
        let hlod_sq = self.hlod_radius * self.hlod_radius;

        let all_cells: Vec<CellCoord> = self.cells.keys().copied().collect();
        for cell in all_cells {
            let cx = (cell.x as f32 + 0.5) * self.cell_size;
            let cz = (cell.z as f32 + 0.5) * self.cell_size;
            let dist_now_sq = (cx - camera_pos[0]).powi(2) + (cz - camera_pos[2]).powi(2);
            let dist_pred_sq = (cx - pred_x).powi(2) + (cz - pred_z).powi(2);
            let dist_sq = dist_now_sq.min(dist_pred_sq);

            let prev = self.cell_state(cell);
            let next = match prev {
                CellStreamState::Loaded => {
                    if dist_sq <= unload_sq {
                        CellStreamState::Loaded
                    } else if dist_sq <= hlod_sq {
                        CellStreamState::HlodProxy
                    } else {
                        CellStreamState::Unloaded
                    }
                }
                CellStreamState::HlodProxy | CellStreamState::Loading | CellStreamState::Unloaded => {
                    if dist_sq <= load_sq {
                        CellStreamState::Loaded
                    } else if dist_sq <= hlod_sq {
                        CellStreamState::HlodProxy
                    } else {
                        CellStreamState::Unloaded
                    }
                }
            };

            if next == CellStreamState::Loaded {
                self.last_touched_tick.insert(cell, self.tick_counter);
            }

            if next != prev {
                self.cell_states.insert(cell, next);
                match next {
                    CellStreamState::Loaded => {
                        delta.loaded_cells.push(cell);
                        if let Some(actors) = self.cells.get(&cell) {
                            for a in actors {
                                if self.is_layer_active(&a.data_layer) {
                                    delta.loaded_entities.push(a.entity_id);
                                }
                            }
                        }
                    }
                    CellStreamState::HlodProxy => {
                        delta.hlod_cells.push(cell);
                        if prev == CellStreamState::Loaded {
                            if let Some(actors) = self.cells.get(&cell) {
                                delta.unloaded_entities.extend(actors.iter().map(|a| a.entity_id));
                            }
                        }
                    }
                    CellStreamState::Unloaded => {
                        delta.unloaded_cells.push(cell);
                        if prev == CellStreamState::Loaded {
                            if let Some(actors) = self.cells.get(&cell) {
                                delta.unloaded_entities.extend(actors.iter().map(|a| a.entity_id));
                            }
                        }
                    }
                    CellStreamState::Loading => {}
                }
            }
        }

        // Enforce max_loaded_cells LRU memory budget by demoting farthest/oldest loaded cells to HlodProxy.
        let mut loaded_list: Vec<(CellCoord, u64, f32)> = self
            .cell_states
            .iter()
            .filter_map(|(&c, &s)| {
                if s == CellStreamState::Loaded {
                    let cx = (c.x as f32 + 0.5) * self.cell_size;
                    let cz = (c.z as f32 + 0.5) * self.cell_size;
                    let d2 = (cx - pred_x).powi(2) + (cz - pred_z).powi(2);
                    let tick = self.last_touched_tick.get(&c).copied().unwrap_or(0);
                    Some((c, tick, d2))
                } else {
                    None
                }
            })
            .collect();

        if loaded_list.len() > self.max_loaded_cells {
            // Evict oldest / farthest first
            loaded_list.sort_by(|a, b| {
                a.1.cmp(&b.1)
                    .then_with(|| b.2.total_cmp(&a.2))
            });
            let evict_count = loaded_list.len() - self.max_loaded_cells;
            for (cell, _, _) in loaded_list.into_iter().take(evict_count) {
                self.cell_states.insert(cell, CellStreamState::HlodProxy);
                delta.evicted_for_budget.push(cell);
                if let Some(actors) = self.cells.get(&cell) {
                    delta.unloaded_entities.extend(actors.iter().map(|a| a.entity_id));
                }
            }
        }

        delta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_partition_hysteresis_load_and_unload() {
        let mut wp = WorldPartition::new(16.0, 24.0, 40.0);
        wp.register_entity(1, [4.0, 0.0, 4.0]);
        wp.register_entity(2, [50.0, 0.0, 4.0]);
        let d0 = wp.update([0.0, 0.0, 0.0]);
        assert!(d0.loaded_entities.contains(&1));
        assert!(!d0.loaded_entities.contains(&2));
        // Move to x=35: cell 0 is within unload_radius (40), stays loaded; cell 3 loads.
        let d1 = wp.update([35.0, 0.0, 4.0]);
        assert!(d1.loaded_entities.contains(&2));
        assert!(d1.unloaded_entities.is_empty());
        // Move far away: cell 0 unloads.
        let d2 = wp.update([70.0, 0.0, 4.0]);
        assert!(d2.unloaded_entities.contains(&1));
    }

    #[test]
    fn decimate_mesh_lod_reduces_grid_triangles_with_valid_normals() {
        let side = 16usize;
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uvs = Vec::new();
        let mut indices = Vec::new();
        for z in 0..=side {
            for x in 0..=side {
                positions.push([x as f32, 0.0, z as f32]);
                normals.push([0.0, 1.0, 0.0]);
                uvs.push([x as f32 / side as f32, z as f32 / side as f32]);
            }
        }
        let stride = (side + 1) as u32;
        for z in 0..side as u32 {
            for x in 0..side as u32 {
                let i = z * stride + x;
                indices.extend_from_slice(&[i, i + stride, i + 1, i + 1, i + stride, i + stride + 1]);
            }
        }
        let lod = decimate_mesh_lod(&positions, &normals, &uvs, &indices, 0.35);
        assert!(lod.indices.len() < indices.len(), "expected fewer triangles");
        assert!(lod.indices.len() >= 12, "expected non-empty simplified mesh");
        assert!(lod.indices.iter().all(|&i| (i as usize) < lod.positions.len()));
        assert!(lod.normals.iter().all(|n| (Vec3::from_array(*n).length() - 1.0).abs() < 1e-3));
    }

    #[test]
    fn streaming_world_partition_data_layers_hlod_and_budget_eviction() {
        let mut swp = StreamingWorldPartition::new(16.0, 20.0, 32.0, 80.0, 2);
        let r1 = swp.register_actor(10, [4.0, 0.0, 4.0], "Base", b"house");
        let r2 = swp.register_actor(11, [4.0, 0.0, 4.0], "NightLighting", b"lamp");
        swp.register_actor(12, [45.0, 0.0, 4.0], "Base", b"barn");
        swp.register_actor(13, [20.0, 0.0, 4.0], "Base", b"tree");
        swp.register_actor(14, [4.0, 0.0, 20.0], "Base", b"rock");
        assert!(r1.relative_path.contains("0000000a.aether.actor"));
        assert_ne!(r1.content_hash, r2.content_hash);

        let d0 = swp.update_with_velocity([8.0, 0.0, 8.0], [0.0; 3], 0.0);
        assert!(d0.loaded_entities.contains(&10));
        assert!(!d0.loaded_entities.contains(&11));
        assert_eq!(swp.cell_state(swp.cell_of([45.0, 0.0, 4.0])), CellStreamState::HlodProxy);
        assert!(swp.loaded_cell_count() <= 2);

        let mut pos = Vec::new();
        let mut norm = Vec::new();
        let mut uv = Vec::new();
        let mut idx = Vec::new();
        let side = 12usize;
        for z in 0..=side {
            for x in 0..=side {
                pos.push([x as f32, 0.0, z as f32]);
                norm.push([0.0, 1.0, 0.0]);
                uv.push([x as f32 / side as f32, z as f32 / side as f32]);
            }
        }
        let st = (side + 1) as u32;
        for z in 0..side as u32 {
            for x in 0..side as u32 {
                let i = z * st + x;
                idx.extend_from_slice(&[i, i + st, i + 1, i + 1, i + st, i + st + 1]);
            }
        }
        let bundle = HlodClusterBaker::bake_cell_hlod(
            CellCoord { x: 0, z: 0 },
            &[HlodInputMesh { positions: pos, normals: norm, uvs: uv, indices: idx }],
        );
        assert_eq!(bundle.tiers.len(), 3);
        assert!(bundle.tiers[2].reduced_triangles < bundle.total_original_triangles);
    }
}
