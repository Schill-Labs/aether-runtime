//! Chunked quadtree CDLOD (Filip Strugar 2009/2010) and Geometry Clipmap (Losasso & Hoppe 2004)
//! level-of-detail selection from a camera position.
//!
//! CDLOD selection uses exact sub-quadrant fallback at the parent LOD level so selected patch LOD
//! levels are strictly monotonic with respect to camera distance (`d1 < d2 => lod1 <= lod2`) and
//! every patch carries exact continuous geomorphing parameters (`morph_factor` and shader
//! `morph_constants`).

use crate::heightmap::TiledHeightmap;
use aether_diag::{codes, Diagnostic, Report};
use serde::{Deserialize, Serialize};

/// Six view-frustum planes `(nx, ny, nz, d)` where `n.dot(p) + d >= 0` is inside.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrustumPlanes {
    /// Planes `[left, right, bottom, top, near, far]` in world space.
    pub planes: [[f64; 4]; 6],
}

impl FrustumPlanes {
    /// Returns false when the AABB lies completely outside any frustum plane.
    pub fn intersects_aabb(&self, min: [f64; 3], max: [f64; 3]) -> bool {
        for &[nx, ny, nz, d] in &self.planes {
            let px = if nx >= 0.0 { max[0] } else { min[0] };
            let py = if ny >= 0.0 { max[1] } else { min[1] };
            let pz = if nz >= 0.0 { max[2] } else { min[2] };
            if nx * px + ny * py + nz * pz + d < 0.0 {
                return false;
            }
        }
        true
    }
}

/// One node in the terrain CDLOD quadtree.
#[derive(Clone, Debug, PartialEq)]
pub struct QuadNode {
    /// LOD level (`0` = finest leaf patch, increases upward toward root).
    pub lod_level: u32,
    /// Global heightmap quad origin `[gx, gz]` of this node's minimum corner.
    pub quad_origin: [i64; 2],
    /// Width/depth of this node in finest-level heightfield quads (`leaf_quads << lod_level`).
    pub world_quads: u32,
    /// World-space AABB minimum `[x, y, z]`.
    pub aabb_min: [f64; 3],
    /// World-space AABB maximum `[x, y, z]`.
    pub aabb_max: [f64; 3],
    /// Maximum vertical geometric error in meters between this node's LOD stride and full detail.
    pub max_error_m: f32,
    /// Indices of up to 4 children (`[NW, NE, SW, SE]`) in [`TerrainQuadtree::nodes`].
    pub children: [Option<usize>; 4],
}

/// Spatial quadtree over a [`TiledHeightmap`] supporting fast frustum-culled CDLOD selection.
#[derive(Clone, Debug)]
pub struct TerrainQuadtree {
    /// Leaf patch size in finest-resolution quads (even power of two `>= 4`).
    pub leaf_quads: u32,
    /// Highest LOD level present at the root.
    pub max_lod: u32,
    /// Flat node storage (root at `nodes[0]`).
    pub nodes: Vec<QuadNode>,
    /// World cell spacing copied from the heightmap spec.
    pub cell_size_m: f32,
}

/// Configuration for a CDLOD camera selection pass.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CdlodConfig {
    /// Distance in meters at which LOD 0 transitions to LOD 1.
    pub base_lod_range_m: f32,
    /// Geometric multiplier per LOD level (`>= 1.5`, typically `2.0`).
    pub lod_distance_ratio: f32,
    /// Fraction of each LOD range where continuous vertex morphing begins (`0.1..=0.95`, default `0.66`).
    pub morph_start_ratio: f32,
    /// Optional explicit LOD switch distances (must be strictly increasing if set).
    #[serde(default)]
    pub lod_ranges_override: Option<Vec<f32>>,
    /// Optional view-frustum planes for AABB culling.
    #[serde(default)]
    pub frustum: Option<FrustumPlanes>,
}

impl Default for CdlodConfig {
    fn default() -> Self {
        Self {
            base_lod_range_m: 96.0,
            lod_distance_ratio: 2.0,
            morph_start_ratio: 0.66,
            lod_ranges_override: None,
            frustum: None,
        }
    }
}

impl CdlodConfig {
    /// Resolve the strictly increasing LOD range table up to `max_lod`.
    pub fn resolve_ranges(&self, max_lod: u32) -> Vec<f32> {
        let count = (max_lod as usize) + 1;
        if let Some(ref custom) = self.lod_ranges_override {
            if custom.len() >= count
                && custom.iter().all(|v| v.is_finite() && *v > 0.0)
                && custom.windows(2).all(|w| w[1] > w[0])
            {
                return custom[..count].to_vec();
            }
        }
        let base = if self.base_lod_range_m.is_finite() && self.base_lod_range_m > 1.0 {
            self.base_lod_range_m
        } else {
            64.0
        };
        let ratio = if self.lod_distance_ratio.is_finite() && self.lod_distance_ratio >= 1.25 {
            self.lod_distance_ratio
        } else {
            2.0
        };
        let mut ranges = Vec::with_capacity(count);
        let mut r = base;
        for _ in 0..count {
            ranges.push(r);
            r *= ratio;
        }
        ranges
    }
}

/// One selected terrain patch emitted by [`TerrainQuadtree::select_patches`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SelectedPatch {
    /// Selected LOD level (`0` = finest).
    pub lod_level: u32,
    /// Global heightmap quad origin `[gx, gz]` of this patch's minimum corner.
    pub quad_origin: [i64; 2],
    /// Number of rendered quads along each edge of this patch (always even `>= 2`).
    pub patch_quads: u32,
    /// Heightmap sample stride per patch quad (`1 << lod_level`).
    pub sample_stride: u32,
    /// World-space minimum `[x, z]` corner of this patch.
    pub world_min_xz: [f64; 2],
    /// Physical extent of this patch along X and Z in meters.
    pub world_size_m: f32,
    /// Exact world-space AABB minimum `[x, y, z]`.
    pub aabb_min: [f64; 3],
    /// Exact world-space AABB maximum `[x, y, z]`.
    pub aabb_max: [f64; 3],
    /// Shortest 3D Euclidean distance from the camera to this patch's AABB (meters).
    pub distance_m: f32,
    /// Continuous CDLOD morph factor in `[0.0, 1.0]` (`0.0` = unmorphed, `1.0` = snapped to LOD+1).
    pub morph_factor: f32,
    /// Strugar CDLOD vertex-shader morph constants `[morph_end / span, 1.0 / span]`.
    pub morph_constants: [f32; 2],
    /// True when this patch represents a sub-quadrant fallback rendered at its parent's LOD.
    pub is_sub_quad: bool,
}

/// Result of one CDLOD camera selection pass.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CdlodSelection {
    /// Camera world position used for this selection.
    pub camera_pos: [f64; 3],
    /// Resolved LOD distance thresholds in meters.
    pub lod_ranges_m: Vec<f32>,
    /// Selected patches in deterministic quadtree traversal order.
    pub patches: Vec<SelectedPatch>,
    /// Count of selected patches per LOD level.
    pub counts_per_lod: Vec<u32>,
}

impl TerrainQuadtree {
    /// Build a CDLOD quadtree over all loaded tiles in `heightmap`.
    ///
    /// `leaf_quads` must be a power of two `>= 4` (e.g. `8`, `16`, `32`) and `<= quads_per_tile`.
    pub fn build(heightmap: &TiledHeightmap, leaf_quads: u32) -> Result<Self, Report> {
        let q = heightmap.spec.quads_per_tile();
        if leaf_quads < 4 || !leaf_quads.is_power_of_two() || leaf_quads > q {
            return Err(Report::single(
                Diagnostic::new(
                    &codes::TER_HEIGHTMAP_DIM,
                    format!(
                        "CDLOD leaf_quads must be a power of two in 4..={q} (got {leaf_quads})"
                    ),
                )
                .with_span("cdlod.leaf_quads"),
            ));
        }
        let Some((min_c, max_c)) = heightmap.tile_bounds() else {
            return Err(Report::single(
                Diagnostic::new(
                    &codes::TER_HEIGHTMAP_DIM,
                    "cannot build CDLOD quadtree for an empty heightmap",
                )
                .with_span("tiles"),
            ));
        };

        let tiles_x = (max_c.x - min_c.x + 1) as u32;
        let tiles_z = (max_c.z - min_c.z + 1) as u32;
        let total_qx = tiles_x * q;
        let total_qz = tiles_z * q;
        let leaves_x = total_qx.div_ceil(leaf_quads);
        let leaves_z = total_qz.div_ceil(leaf_quads);
        let leaves_axis = leaves_x.max(leaves_z).next_power_of_two();
        let max_lod = leaves_axis.trailing_zeros();

        let base_gx = i64::from(min_c.x) * i64::from(q);
        let base_gz = i64::from(min_c.z) * i64::from(q);
        let domain_max_gx = base_gx + i64::from(total_qx);
        let domain_max_gz = base_gz + i64::from(total_qz);

        let mut nodes = Vec::new();
        build_node_recursive(
            heightmap,
            &mut nodes,
            max_lod,
            leaf_quads,
            base_gx,
            base_gz,
            domain_max_gx,
            domain_max_gz,
        );

        Ok(Self {
            leaf_quads,
            max_lod,
            nodes,
            cell_size_m: heightmap.spec.cell_size_m(),
        })
    }

    /// Select visible CDLOD patches for `camera_pos` under `cfg`.
    pub fn select_patches(&self, camera_pos: [f64; 3], cfg: &CdlodConfig) -> CdlodSelection {
        let lod_ranges = cfg.resolve_ranges(self.max_lod);
        let mut patches = Vec::new();
        let mut counts_per_lod = vec![0u32; (self.max_lod as usize) + 1];

        if !self.nodes.is_empty() {
            self.select_node(
                0,
                camera_pos,
                cfg,
                &lod_ranges,
                &mut patches,
                &mut counts_per_lod,
            );
        }

        CdlodSelection {
            camera_pos,
            lod_ranges_m: lod_ranges,
            patches,
            counts_per_lod,
        }
    }

    fn select_node(
        &self,
        node_idx: usize,
        camera_pos: [f64; 3],
        cfg: &CdlodConfig,
        lod_ranges: &[f32],
        out: &mut Vec<SelectedPatch>,
        counts: &mut [u32],
    ) {
        let node = &self.nodes[node_idx];
        if let Some(ref frustum) = cfg.frustum {
            if !frustum.intersects_aabb(node.aabb_min, node.aabb_max) {
                return;
            }
        }

        let dist = aabb_distance(camera_pos, node.aabb_min, node.aabb_max);
        let lod = node.lod_level;

        if lod == 0 {
            self.emit_patch(
                node,
                0,
                self.leaf_quads,
                dist,
                false,
                cfg,
                lod_ranges,
                out,
                counts,
            );
            return;
        }

        let child_range = lod_ranges[(lod - 1) as usize];
        if dist >= child_range || node.children.iter().all(Option::is_none) {
            self.emit_patch(
                node,
                lod,
                self.leaf_quads,
                dist,
                false,
                cfg,
                lod_ranges,
                out,
                counts,
            );
            return;
        }

        // Node intersects finer LOD sphere: refine children that are within `child_range`,
        // and render out-of-range sibling quadrants at THIS node's `lod` level (Strugar CDLOD).
        for child_opt in node.children {
            let Some(child_idx) = child_opt else {
                continue;
            };
            let child = &self.nodes[child_idx];
            if let Some(ref frustum) = cfg.frustum {
                if !frustum.intersects_aabb(child.aabb_min, child.aabb_max) {
                    continue;
                }
            }
            let cdist = aabb_distance(camera_pos, child.aabb_min, child.aabb_max);
            if cdist < child_range {
                self.select_node(child_idx, camera_pos, cfg, lod_ranges, out, counts);
            } else {
                // Render this child's spatial extent at the parent's coarser `lod` stride!
                self.emit_patch(
                    child,
                    lod,
                    self.leaf_quads / 2,
                    cdist,
                    true,
                    cfg,
                    lod_ranges,
                    out,
                    counts,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_patch(
        &self,
        node: &QuadNode,
        lod_level: u32,
        patch_quads: u32,
        distance_m: f32,
        is_sub_quad: bool,
        cfg: &CdlodConfig,
        lod_ranges: &[f32],
        out: &mut Vec<SelectedPatch>,
        counts: &mut [u32],
    ) {
        let stride = 1u32 << lod_level;
        let world_size_m = (patch_quads * stride) as f32 * self.cell_size_m;
        let (morph_factor, morph_constants) = if lod_level >= self.max_lod {
            (0.0, [0.0, 0.0])
        } else {
            let morph_end = lod_ranges[lod_level as usize];
            let ratio = cfg.morph_start_ratio.clamp(0.1, 0.98);
            let morph_start = morph_end * ratio;
            let span = (morph_end - morph_start).max(1e-4);
            let factor = ((distance_m - morph_start) / span).clamp(0.0, 1.0);
            (factor, [morph_end / span, 1.0 / span])
        };

        out.push(SelectedPatch {
            lod_level,
            quad_origin: node.quad_origin,
            patch_quads,
            sample_stride: stride,
            world_min_xz: [node.aabb_min[0], node.aabb_min[2]],
            world_size_m,
            aabb_min: node.aabb_min,
            aabb_max: node.aabb_max,
            distance_m,
            morph_factor,
            morph_constants,
            is_sub_quad,
        });
        if let Some(slot) = counts.get_mut(lod_level as usize) {
            *slot += 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_node_recursive(
    heightmap: &TiledHeightmap,
    nodes: &mut Vec<QuadNode>,
    lod: u32,
    leaf_quads: u32,
    qx: i64,
    qz: i64,
    domain_max_gx: i64,
    domain_max_gz: i64,
) -> Option<usize> {
    let world_quads = leaf_quads << lod;
    let qx_end = qx + i64::from(world_quads);
    let qz_end = qz + i64::from(world_quads);

    // Prune branches completely outside loaded tile domain.
    if qx >= domain_max_gx || qz >= domain_max_gz {
        return None;
    }

    let cell = f64::from(heightmap.spec.cell_size_m());
    let origin_x = heightmap.spec.world_origin_xz[0];
    let origin_z = heightmap.spec.world_origin_xz[1];

    let idx = nodes.len();
    nodes.push(QuadNode {
        lod_level: lod,
        quad_origin: [qx, qz],
        world_quads,
        aabb_min: [0.0; 3],
        aabb_max: [0.0; 3],
        max_error_m: 0.0,
        children: [None; 4],
    });

    if lod == 0 {
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut any_in = false;
        let sx_end = qx_end.min(domain_max_gx);
        let sz_end = qz_end.min(domain_max_gz);
        for gz in qz..=sz_end {
            for gx in qx..=sx_end {
                if let Some(raw) = heightmap.sample_u16_global(gx, gz) {
                    let h = heightmap.spec.u16_to_height(raw);
                    min_y = min_y.min(h);
                    max_y = max_y.max(h);
                    any_in = true;
                }
            }
        }
        if !any_in {
            min_y = heightmap.spec.min_height_m;
            max_y = heightmap.spec.min_height_m;
        }
        nodes[idx].aabb_min = [
            origin_x + qx as f64 * cell,
            f64::from(min_y),
            origin_z + qz as f64 * cell,
        ];
        nodes[idx].aabb_max = [
            origin_x + sx_end as f64 * cell,
            f64::from(max_y),
            origin_z + sz_end as f64 * cell,
        ];
        nodes[idx].max_error_m = 0.0;
        return Some(idx);
    }

    let half = i64::from(world_quads / 2);
    let child_origins = [
        (qx, qz),
        (qx + half, qz),
        (qx, qz + half),
        (qx + half, qz + half),
    ];

    let mut min_aabb = [f64::INFINITY; 3];
    let mut max_aabb = [f64::NEG_INFINITY; 3];
    let mut children = [None; 4];
    let mut max_child_err = 0.0f32;
    let mut has_child = false;

    for (slot, (cx, cz)) in child_origins.into_iter().enumerate() {
        if let Some(cidx) = build_node_recursive(
            heightmap,
            nodes,
            lod - 1,
            leaf_quads,
            cx,
            cz,
            domain_max_gx,
            domain_max_gz,
        ) {
            children[slot] = Some(cidx);
            has_child = true;
            let c = &nodes[cidx];
            for k in 0..3 {
                min_aabb[k] = min_aabb[k].min(c.aabb_min[k]);
                max_aabb[k] = max_aabb[k].max(c.aabb_max[k]);
            }
            max_child_err = max_child_err.max(c.max_error_m);
        }
    }

    if !has_child {
        return None;
    }

    // Estimate vertical midpoint error between this node's coarse stride and its immediate finer stride.
    let stride = i64::from(1u32 << lod);
    let half_stride = stride / 2;
    let mut local_err = 0.0f32;
    let sx_end = qx_end.min(domain_max_gx);
    let sz_end = qz_end.min(domain_max_gz);
    let mut gz = qz;
    while gz + stride <= sz_end {
        let mut gx = qx;
        while gx + stride <= sx_end {
            let h00 = heightmap.sample_discrete_clamped(gx, gz);
            let h10 = heightmap.sample_discrete_clamped(gx + stride, gz);
            let h01 = heightmap.sample_discrete_clamped(gx, gz + stride);
            let h11 = heightmap.sample_discrete_clamped(gx + stride, gz + stride);
            let hm_x = heightmap.sample_discrete_clamped(gx + half_stride, gz);
            let hm_z = heightmap.sample_discrete_clamped(gx, gz + half_stride);
            let hm_c = heightmap.sample_discrete_clamped(gx + half_stride, gz + half_stride);
            local_err = local_err
                .max((hm_x - 0.5 * (h00 + h10)).abs())
                .max((hm_z - 0.5 * (h00 + h01)).abs())
                .max((hm_c - 0.5 * (h00 + h11)).abs());
            gx += stride;
        }
        gz += stride;
    }

    nodes[idx].aabb_min = min_aabb;
    nodes[idx].aabb_max = max_aabb;
    nodes[idx].children = children;
    nodes[idx].max_error_m = max_child_err.max(local_err);
    Some(idx)
}

/// Shortest 3D Euclidean distance from `point` to an axis-aligned box `[min, max]`.
#[inline]
pub fn aabb_distance(point: [f64; 3], min: [f64; 3], max: [f64; 3]) -> f32 {
    let dx = if point[0] < min[0] {
        min[0] - point[0]
    } else if point[0] > max[0] {
        point[0] - max[0]
    } else {
        0.0
    };
    let dy = if point[1] < min[1] {
        min[1] - point[1]
    } else if point[1] > max[1] {
        point[1] - max[1]
    } else {
        0.0
    };
    let dz = if point[2] < min[2] {
        min[2] - point[2]
    } else if point[2] > max[2] {
        point[2] - max[2]
    } else {
        0.0
    };
    (dx * dx + dy * dy + dz * dz).sqrt() as f32
}

/// Configuration for nested Geometry Clipmap rings (Losasso & Hoppe, SIGGRAPH 2004).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipmapConfig {
    /// Number of nested clipmap levels (`1..=10`).
    pub levels: u32,
    /// Quads per ring edge (even number `>= 8`, e.g. `64` or `128`).
    pub grid_quads: u32,
    /// Width of the smooth outer morph transition band as a fraction of half-ring extent (`0.05..=0.3`).
    pub transition_fraction: f32,
}

impl Default for ClipmapConfig {
    fn default() -> Self {
        Self {
            levels: 5,
            grid_quads: 64,
            transition_fraction: 0.15,
        }
    }
}

/// One nested geoclipmap level descriptor ready for GPU ring rendering.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipmapRing {
    /// Clipmap level (`0` = finest center grid).
    pub level: u32,
    /// Quads along one full outer edge of this ring.
    pub grid_quads: u32,
    /// World spacing per quad at this level (`base_cell_size * 2^level`).
    pub cell_size_m: f32,
    /// Snapped world-space minimum `[x, z]` corner (snapped to `2 * cell_size` to prevent vertex swim).
    pub origin_xz: [f64; 2],
    /// Outer world XZ bounds `[min_x, min_z, max_x, max_z]`.
    pub outer_bounds_xz: [f64; 4],
    /// Inner cut-out hole bounds covered by level `level - 1`, or `None` for level `0`.
    pub inner_hole_bounds_xz: Option<[f64; 4]>,
    /// Outer morph transition band width in meters.
    pub transition_width_m: f32,
}

/// Complete camera-centered geoclipmap ring stack.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipmapSelection {
    /// Camera world position.
    pub camera_pos: [f64; 3],
    /// Ordered rings from finest (`0`) to coarsest (`levels - 1`).
    pub rings: Vec<ClipmapRing>,
}

impl ClipmapConfig {
    /// Compute camera-snapped nested geometry clipmap rings for `camera_pos`.
    pub fn select(&self, camera_pos: [f64; 3], heightmap: &TiledHeightmap) -> ClipmapSelection {
        let levels = self.levels.clamp(1, 10);
        let grid_quads = (self.grid_quads.max(8) / 2) * 2;
        let base_cell = f64::from(heightmap.spec.cell_size_m());
        let frac = self.transition_fraction.clamp(0.05, 0.35);

        let mut rings = Vec::with_capacity(levels as usize);
        let mut prev_outer: Option<[f64; 4]> = None;

        for level in 0..levels {
            let scale = f64::from(1u32 << level);
            let cell = base_cell * scale;
            let extent = cell * f64::from(grid_quads);
            // Snap center to next coarser grid spacing (2 * cell) so vertices never swim.
            let snap = cell * 2.0;
            let center_x = (camera_pos[0] / snap).floor() * snap;
            let center_z = (camera_pos[2] / snap).floor() * snap;
            let min_x = center_x - extent * 0.5;
            let min_z = center_z - extent * 0.5;
            let outer = [min_x, min_z, min_x + extent, min_z + extent];

            rings.push(ClipmapRing {
                level,
                grid_quads,
                cell_size_m: cell as f32,
                origin_xz: [min_x, min_z],
                outer_bounds_xz: outer,
                inner_hole_bounds_xz: prev_outer,
                transition_width_m: (extent * 0.5) as f32 * frac,
            });
            prev_outer = Some(outer);
        }

        ClipmapSelection { camera_pos, rings }
    }
}
