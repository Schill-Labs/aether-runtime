//! World Partition spatial grid cell streamer (with load/unload hysteresis) and pure-Rust
//! spatial vertex-clustering Mesh LOD Decimator preserving normals, UVs, and valid topology.

use glam::Vec3;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
}
