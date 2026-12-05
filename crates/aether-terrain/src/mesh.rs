//! Render-ready terrain patch mesh generation with CDLOD vertex morph deltas and optional skirts.
//!
//! Emits tightly packed `#[repr(C)]` `Pod`/`Zeroable` vertex buffers ready for direct GPU upload
//! without depending on any graphics API. Every odd-indexed vertex carries its exact geomorphing
//! delta (`coarse_pos - fine_pos`) so applying `pos + morph_delta * morph_factor` seamlessly snaps
//! boundary edges and interior diagonals onto LOD `L + 1` with zero cracks or T-junctions.

use crate::heightmap::{SampleMode, TiledHeightmap};
use crate::lod::{CdlodSelection, SelectedPatch};
use crate::splat::SplatMap;
use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

/// Render-ready terrain vertex (`#[repr(C)]`, 76 bytes, `Pod` + `Zeroable`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct TerrainVertex {
    /// Vertex position in camera-relative (or world) space, Y-up in meters.
    pub position: [f32; 3],
    /// Unit surface normal (Y-up).
    pub normal: [f32; 3],
    /// Normalized world-domain UV coordinates `[u, v]`.
    pub uv: [f32; 2],
    /// Exact CDLOD geomorphing offset (`coarse_position - position`) applied as `pos + morph_delta * morph`.
    pub morph_delta: [f32; 3],
    /// Material splat blend weights for layers `0..4`.
    pub splat_weights_0_3: [f32; 4],
    /// Material splat blend weights for layers `4..8`.
    pub splat_weights_4_7: [f32; 4],
}

/// Configuration for optional crack-hiding perimeter skirts around each terrain patch.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkirtConfig {
    /// Whether to append perimeter skirt geometry along all four patch edges.
    pub enabled: bool,
    /// Base vertical drop of the skirt below surface edge vertices at LOD 0 (meters).
    pub base_depth_m: f32,
    /// Scale skirt drop with LOD stride (`base_depth_m * (1 << lod)`) to hide coarser seams.
    pub scale_with_lod: bool,
}

impl Default for SkirtConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            base_depth_m: 1.5,
            scale_with_lod: true,
        }
    }
}

impl SkirtConfig {
    /// Disabled skirt configuration (rely purely on CDLOD geomorphing).
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            base_depth_m: 0.0,
            scale_with_lod: false,
        }
    }

    /// Compute the effective vertical drop in meters for a given `lod_level`.
    #[inline]
    pub fn depth_for_lod(self, lod_level: u32) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let mult = if self.scale_with_lod {
            (1u32 << lod_level.min(16)) as f32
        } else {
            1.0
        };
        self.base_depth_m.max(0.0) * mult
    }
}

/// Render-ready indexed triangle mesh for one [`SelectedPatch`].
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainPatchMesh {
    /// Patch LOD level.
    pub lod_level: u32,
    /// Continuous CDLOD morph factor (`0.0..=1.0`).
    pub morph_factor: f32,
    /// Vertex shader morph constants `[morph_end / span, 1.0 / span]`.
    pub morph_constants: [f32; 2],
    /// Quads along each patch axis.
    pub patch_quads: u32,
    /// Interleaved vertex buffer (base grid vertices followed by optional skirt vertices).
    pub vertices: Vec<TerrainVertex>,
    /// Triangle index list (CCW front-facing in right-handed Y-up coordinates).
    pub indices: Vec<u32>,
    /// Number of base terrain grid vertices (`(patch_quads + 1)^2`).
    pub base_vertex_count: u32,
    /// Number of appended skirt vertices (`0` if skirts disabled).
    pub skirt_vertex_count: u32,
    /// Number of base terrain grid triangle indices.
    pub base_index_count: u32,
    /// Number of appended skirt triangle indices (`0` if skirts disabled).
    pub skirt_index_count: u32,
}

impl TerrainPatchMesh {
    /// Total triangle count (base + skirt).
    #[inline]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Evaluate CPU-morphed vertex positions at an arbitrary `morph_factor` in `[0.0, 1.0]`.
    pub fn apply_morph_cpu(&self, morph_factor: f32) -> Vec<[f32; 3]> {
        let m = morph_factor.clamp(0.0, 1.0);
        self.vertices
            .iter()
            .map(|v| {
                [
                    v.position[0] + v.morph_delta[0] * m,
                    v.position[1] + v.morph_delta[1] * m,
                    v.position[2] + v.morph_delta[2] * m,
                ]
            })
            .collect()
    }
}

/// Aggregate mesh batch for an entire [`CdlodSelection`].
#[derive(Clone, Debug)]
pub struct TerrainMeshBatch {
    /// Per-patch meshes in selection order.
    pub patches: Vec<TerrainPatchMesh>,
    /// Total vertex count across all patches.
    pub total_vertices: usize,
    /// Total triangle count across all patches (including skirts).
    pub total_triangles: usize,
    /// Total skirt triangle count across all patches.
    pub skirt_triangles: usize,
}

/// Build render-ready vertex/index buffers with CDLOD morph deltas and optional skirts for `patch`.
///
/// Positions are emitted relative to `camera_origin_xz` (pass `[0.0, 0.0]` for world space) to
/// preserve f32 precision across multi-kilometer worlds.
pub fn build_patch_mesh(
    heightmap: &TiledHeightmap,
    splat: Option<&SplatMap>,
    patch: &SelectedPatch,
    camera_origin_xz: [f64; 2],
    skirts: SkirtConfig,
) -> TerrainPatchMesh {
    let q = patch.patch_quads;
    let verts_side = q + 1;
    let stride = i64::from(patch.sample_stride);
    let cell = f64::from(heightmap.spec.cell_size_m());
    let origin_x = heightmap.spec.world_origin_xz[0];
    let origin_z = heightmap.spec.world_origin_xz[1];

    let (world_min, world_span) = match heightmap.world_bounds_xz() {
        Some((mn, mx)) => (mn, [(mx[0] - mn[0]).max(1.0), (mx[1] - mn[1]).max(1.0)]),
        None => ([0.0, 0.0], [1.0, 1.0]),
    };

    let base_vertex_count = verts_side * verts_side;
    let mut vertices = Vec::with_capacity(
        base_vertex_count as usize
            + if skirts.enabled {
                (4 * verts_side) as usize
            } else {
                0
            },
    );

    // Pre-sample grid elevations so odd-vertex CDLOD morph deltas match exact even neighbors.
    let mut grid_heights = vec![0.0f32; base_vertex_count as usize];
    for iz in 0..verts_side {
        let gz = patch.quad_origin[1] + i64::from(iz) * stride;
        for ix in 0..verts_side {
            let gx = patch.quad_origin[0] + i64::from(ix) * stride;
            grid_heights[(iz * verts_side + ix) as usize] =
                heightmap.sample_discrete_clamped(gx, gz);
        }
    }

    for iz in 0..verts_side {
        let gz = patch.quad_origin[1] + i64::from(iz) * stride;
        let wz = origin_z + gz as f64 * cell;
        for ix in 0..verts_side {
            let gx = patch.quad_origin[0] + i64::from(ix) * stride;
            let wx = origin_x + gx as f64 * cell;
            let h = grid_heights[(iz * verts_side + ix) as usize];

            // Compute exact coarse-LOD height for odd vertices (matches diagonal split (0,0)-(1,1)).
            let odd_x = (ix & 1) == 1;
            let odd_z = (iz & 1) == 1;
            let coarse_h = match (odd_x, odd_z) {
                (false, false) => h,
                (true, false) => {
                    let hl = grid_heights[(iz * verts_side + (ix - 1)) as usize];
                    let hr = grid_heights[(iz * verts_side + (ix + 1)) as usize];
                    0.5 * (hl + hr)
                }
                (false, true) => {
                    let hu = grid_heights[((iz - 1) * verts_side + ix) as usize];
                    let hd = grid_heights[((iz + 1) * verts_side + ix) as usize];
                    0.5 * (hu + hd)
                }
                (true, true) => {
                    let h00 = grid_heights[((iz - 1) * verts_side + (ix - 1)) as usize];
                    let h11 = grid_heights[((iz + 1) * verts_side + (ix + 1)) as usize];
                    0.5 * (h00 + h11)
                }
            };

            let normal = heightmap.sample_normal(wx, wz, SampleMode::Bilinear);
            let uv = [
                ((wx - world_min[0]) / world_span[0]) as f32,
                ((wz - world_min[1]) / world_span[1]) as f32,
            ];
            let weights = match splat {
                Some(sm) => sm.sample_weights(wx, wz),
                None => [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            };

            vertices.push(TerrainVertex {
                position: [
                    (wx - camera_origin_xz[0]) as f32,
                    h,
                    (wz - camera_origin_xz[1]) as f32,
                ],
                normal: normal.to_array(),
                uv,
                morph_delta: [0.0, coarse_h - h, 0.0],
                splat_weights_0_3: [weights[0], weights[1], weights[2], weights[3]],
                splat_weights_4_7: [weights[4], weights[5], weights[6], weights[7]],
            });
        }
    }

    // Build CCW (+Y front-facing) triangle indices matching collision.rs diagonal (v00 - v11).
    let base_index_count = q * q * 6;
    let mut indices = Vec::with_capacity(
        base_index_count as usize
            + if skirts.enabled {
                (4 * q * 6) as usize
            } else {
                0
            },
    );
    for iz in 0..q {
        for ix in 0..q {
            let v00 = iz * verts_side + ix;
            let v10 = v00 + 1;
            let v01 = (iz + 1) * verts_side + ix;
            let v11 = v01 + 1;
            // Lower-left triangle (v00, v01, v11) and upper-right triangle (v00, v11, v10).
            indices.extend_from_slice(&[v00, v01, v11, v00, v11, v10]);
        }
    }

    // Optional perimeter skirts on all four edges (N, S, W, E).
    let mut skirt_vertex_count = 0u32;
    let mut skirt_index_count = 0u32;
    let drop = skirts.depth_for_lod(patch.lod_level);
    if skirts.enabled && drop > 0.0 {
        let mut append_edge = |top_indices: Vec<u32>, flip_winding: bool| {
            let start = vertices.len() as u32;
            for &ti in &top_indices {
                let mut sv = vertices[ti as usize];
                sv.position[1] -= drop;
                vertices.push(sv);
            }
            let len = top_indices.len() as u32;
            skirt_vertex_count += len;
            for i in 0..(len - 1) {
                let t0 = top_indices[i as usize];
                let t1 = top_indices[(i + 1) as usize];
                let b0 = start + i;
                let b1 = start + i + 1;
                if flip_winding {
                    indices.extend_from_slice(&[t0, t1, b1, t0, b1, b0]);
                } else {
                    indices.extend_from_slice(&[t0, b1, t1, t0, b0, b1]);
                }
                skirt_index_count += 6;
            }
        };

        // North edge (iz = 0, ix = 0..=q) -> outward normal -Z.
        let north: Vec<u32> = (0..verts_side).collect();
        append_edge(north, true);

        // South edge (iz = q, ix = 0..=q) -> outward normal +Z.
        let south: Vec<u32> = (0..verts_side).map(|ix| q * verts_side + ix).collect();
        append_edge(south, false);

        // West edge (ix = 0, iz = 0..=q) -> outward normal -X.
        let west: Vec<u32> = (0..verts_side).map(|iz| iz * verts_side).collect();
        append_edge(west, false);

        // East edge (ix = q, iz = 0..=q) -> outward normal +X.
        let east: Vec<u32> = (0..verts_side).map(|iz| iz * verts_side + q).collect();
        append_edge(east, true);
    }

    TerrainPatchMesh {
        lod_level: patch.lod_level,
        morph_factor: patch.morph_factor,
        morph_constants: patch.morph_constants,
        patch_quads: q,
        vertices,
        indices,
        base_vertex_count,
        skirt_vertex_count,
        base_index_count,
        skirt_index_count,
    }
}

/// Build render-ready patch meshes for every patch in `selection`.
pub fn build_selection_meshes(
    heightmap: &TiledHeightmap,
    splat: Option<&SplatMap>,
    selection: &CdlodSelection,
    skirts: SkirtConfig,
) -> TerrainMeshBatch {
    let camera_origin_xz = [selection.camera_pos[0], selection.camera_pos[2]];
    let mut patches = Vec::with_capacity(selection.patches.len());
    let mut total_vertices = 0usize;
    let mut total_triangles = 0usize;
    let mut skirt_triangles = 0usize;

    for sp in &selection.patches {
        let mesh = build_patch_mesh(heightmap, splat, sp, camera_origin_xz, skirts);
        total_vertices += mesh.vertices.len();
        total_triangles += mesh.triangle_count();
        skirt_triangles += (mesh.skirt_index_count / 3) as usize;
        patches.push(mesh);
    }

    TerrainMeshBatch {
        patches,
        total_vertices,
        total_triangles,
        skirt_triangles,
    }
}
