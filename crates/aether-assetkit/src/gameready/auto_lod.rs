//! Budget LOD through [`aether_render::simplify_mesh_lod`] only.

use aether_render::{simplify_mesh_lod, CookedMeshLod};

use super::mesh::GameAsset;
use super::topology::class_budget;

/// Prepared LOD. `triangle_count` is what the gate compares to the class budget.
#[derive(Clone, Debug)]
pub struct LodMesh {
    /// Positions after meshopt pack.
    pub positions: Vec<[f32; 3]>,
    /// Normals, parallel to positions.
    pub normals: Vec<[f32; 3]>,
    /// UVs, parallel to positions. Empty when the source had none.
    pub uvs: Vec<[f32; 2]>,
    /// Triangle indices.
    pub indices: Vec<u32>,
    /// `indices.len() / 3` after simplification.
    pub triangle_count: usize,
}

/// Simplify to within ±5% of the class budget when the mesh is over it.
///
/// Under budget, the call is `simplify_mesh_lod(..., 1.0)`, which packs without a target cut.
/// The ratio search stops after four retries. `simplify_mesh_lod` itself refuses ratios under 0.05,
/// so a budget below 5% of the source cannot be hit.
pub fn auto_lod(asset: &GameAsset, class: &str) -> LodMesh {
    let budget = class_budget(class);
    let cooked = simplify_to_budget(
        &asset.positions,
        &asset.normals,
        &asset.uvs,
        &asset.indices,
        budget,
    );
    LodMesh {
        triangle_count: cooked.triangle_count,
        positions: cooked.positions,
        normals: cooked.normals,
        uvs: cooked.uvs,
        indices: cooked.indices,
    }
}

/// Simplify to within ±5% of `budget` triangles (reuses `simplify_mesh_lod`).
pub fn lod_to_budget(asset: &GameAsset, budget: u64) -> LodMesh {
    let cooked = simplify_to_budget(
        &asset.positions,
        &asset.normals,
        &asset.uvs,
        &asset.indices,
        budget,
    );
    LodMesh {
        triangle_count: cooked.triangle_count,
        positions: cooked.positions,
        normals: cooked.normals,
        uvs: cooked.uvs,
        indices: cooked.indices,
    }
}

/// One LOD at `ratio` of the current mesh. Used by `fix` for `_LOD` siblings.
pub fn lod_at_ratio(asset: &GameAsset, ratio: f32) -> LodMesh {
    let cooked = simplify_mesh_lod(
        &asset.positions,
        &asset.normals,
        &asset.uvs,
        &asset.indices,
        ratio,
    );
    LodMesh {
        triangle_count: cooked.triangle_count,
        positions: cooked.positions,
        normals: cooked.normals,
        uvs: cooked.uvs,
        indices: cooked.indices,
    }
}

fn simplify_to_budget(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
    budget: u64,
) -> CookedMeshLod {
    let tris = indices.len() / 3;
    if tris == 0 || budget == 0 || tris as u64 <= budget {
        return simplify_mesh_lod(positions, normals, uvs, indices, 1.0);
    }
    let target = budget as f64;
    let mut ratio = ((target / tris as f64) as f32).clamp(0.05, 1.0);
    let mut best = simplify_mesh_lod(positions, normals, uvs, indices, ratio);
    for _ in 0..4 {
        let count = best.triangle_count as f64;
        if count <= 0.0 {
            break;
        }
        if (count - target).abs() / target <= 0.05 {
            break;
        }
        let next_ratio = (best.ratio * (target / count) as f32).clamp(0.05, 1.0);
        if (next_ratio - ratio).abs() < 1e-4 {
            break;
        }
        ratio = next_ratio;
        let next = simplify_mesh_lod(positions, normals, uvs, indices, ratio);
        let next_err = (next.triangle_count as f64 - target).abs();
        let best_err = (count - target).abs();
        if next.triangle_count > 0 && next_err <= best_err {
            best = next;
        } else {
            break;
        }
    }
    best
}

/// Copy a LOD back onto the asset positions the later steps read.
pub fn apply_lod(asset: &mut GameAsset, lod: &LodMesh) {
    asset.positions = lod.positions.clone();
    asset.normals = lod.normals.clone();
    asset.uvs = lod.uvs.clone();
    asset.indices = lod.indices.clone();
    asset.uv2.clear();
}
