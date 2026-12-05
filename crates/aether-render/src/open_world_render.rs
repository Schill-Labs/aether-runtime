//! GPU Open-World Renderer: camera-relative 8-layer CDLOD terrain, instanced conifer forests
//! (LOD0 / LOD1 / Impostors past 150 m / Stumps / Saplings) with wind & directional shadows,
//! and far HLOD / tall landmark proxies visible at 7+ km.

use crate::pso::PsoDeviceExt;
use crate::temporal::{HDR_FORMAT, MOTION_FORMAT};
use aether_core::forest::{TreeInstance, TreeSpeciesDef, TreeStage};
use aether_core::large_world::{camera_relative_view_proj, world_to_camera_relative, WorldPos};
use aether_core::open_terrain::{TerrainPatchVertex, MAX_TERRAIN_LAYERS};
use aether_core::world_stream::{CellHlodProxy, LandmarkProxy};
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::{DVec3, Mat4, Vec3};
use wgpu::util::DeviceExt;

const OPEN_WORLD_WGSL: &str = include_str!("open_world.wgsl");

/// Data-driven open-world render limits and LOD distances.
#[derive(Clone, Copy, Debug)]
pub struct OpenWorldRenderConfig {
    /// Maximum total forest instances uploaded per frame (replaces fixed frame cap).
    pub max_forest_instances: u32,
    pub lod1_distance_m: f32,
    pub impostor_distance_m: f32,
    pub max_impostor_distance_m: f32,
    pub zfar_m: f32,
    pub shadow_map_size: u32,
    pub shadow_distance_m: f32,
}

impl Default for OpenWorldRenderConfig {
    fn default() -> Self {
        Self {
            max_forest_instances: 262_144,
            lod1_distance_m: 45.0,
            impostor_distance_m: 150.0,
            max_impostor_distance_m: 2_200.0,
            zfar_m: 14_000.0,
            shadow_map_size: 2048,
            shadow_distance_m: 320.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct TerrainVertexGpu {
    pub pos_rel: [f32; 3],
    pub normal: [f32; 3],
    pub w03: [f32; 4],
    pub w47: [f32; 4],
}

impl From<TerrainPatchVertex> for TerrainVertexGpu {
    #[inline]
    fn from(v: TerrainPatchVertex) -> Self {
        Self {
            pos_rel: v.pos_rel,
            normal: v.normal,
            w03: v.weights_0_3,
            w47: v.weights_4_7,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct TreeMeshVertexGpu {
    pub local_pos: [f32; 3],
    pub local_normal: [f32; 3],
    pub vert_color: [f32; 3],
    pub wind_weight: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct TreeInstanceGpu {
    pub pos_rel_scale: [f32; 4],
    pub yaw_phase_height_tint: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct LandmarkVertexGpu {
    pub pos_rel: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OpenWorldUniformsGpu {
    view_proj: [[f32; 4]; 4],
    shadow_vp: [[f32; 4]; 4],
    camera_mod_time: [f32; 4],
    light_dir_intensity: [f32; 4],
    light_color_haze: [f32; 4],
    wind_params: [f32; 4],
    sky_horizon_bias: [f32; 4],
    layer_palette: [[f32; 4]; MAX_TERRAIN_LAYERS],
}

/// Complete per-frame camera-relative open-world payload submitted to `Renderer::set_open_world_frame`.
#[derive(Clone, Debug)]
pub struct OpenWorldFrameData {
    pub config: OpenWorldRenderConfig,
    pub camera_world: WorldPos,
    pub forward: DVec3,
    pub up: DVec3,
    pub fovy_deg: f32,
    pub znear: f32,
    pub zfar: f32,
    pub time_s: f32,
    pub wind_dir_xz: [f32; 2],
    pub wind_speed_mps: f32,
    pub light_dir: [f32; 3],
    pub light_color: [f32; 3],
    pub light_intensity: f32,
    pub aerial_haze_scale: f32,
    pub sky_horizon_color: [f32; 3],
    pub layer_palette: [[f32; 4]; MAX_TERRAIN_LAYERS],
    pub terrain_verts: Vec<TerrainVertexGpu>,
    pub terrain_indices: Vec<u32>,
    pub forest_lod0: Vec<TreeInstanceGpu>,
    pub forest_lod1: Vec<TreeInstanceGpu>,
    pub forest_impostors: Vec<TreeInstanceGpu>,
    pub forest_stumps: Vec<TreeInstanceGpu>,
    pub forest_saplings: Vec<TreeInstanceGpu>,
    pub landmark_verts: Vec<LandmarkVertexGpu>,
    pub landmark_indices: Vec<u32>,
}

/// Camera-frustum + distance LOD classifier for scattered forest trees.
#[derive(Clone, Copy, Debug, Default)]
pub struct ForestBucketCounts {
    pub lod0: usize,
    pub lod1: usize,
    pub impostors: usize,
    pub stumps: usize,
    pub saplings: usize,
    pub culled: usize,
}

/// Bin `trees` into camera-relative GPU instance arrays (`LOD0`, `LOD1`, `Impostor`, `Stump`, `Sapling`),
/// applying directional frustum cone culling and enforcing `config.max_forest_instances`.
#[allow(clippy::too_many_arguments)]
pub fn bin_forest_instances_camera_relative(
    trees: &[TreeInstance],
    species_list: &[TreeSpeciesDef],
    camera_world: WorldPos,
    forward: DVec3,
    fovy_deg: f32,
    aspect: f32,
    config: &OpenWorldRenderConfig,
    lod0: &mut Vec<TreeInstanceGpu>,
    lod1: &mut Vec<TreeInstanceGpu>,
    impostors: &mut Vec<TreeInstanceGpu>,
    stumps: &mut Vec<TreeInstanceGpu>,
    saplings: &mut Vec<TreeInstanceGpu>,
) -> ForestBucketCounts {
    let mut counts = ForestBucketCounts::default();
    let fwd = if forward.length_squared() > 1e-12 {
        forward.normalize()
    } else {
        DVec3::NEG_Z
    };
    let half_v = fovy_deg.clamp(10.0, 160.0).to_radians() * 0.5;
    let half_h = (half_v.tan() * aspect.max(0.5)).atan();
    let cos_cone = (half_h.hypot(half_v) + 0.22).min(1.5).cos();

    let max_d = config.max_impostor_distance_m.max(150.0);
    let max_d2 = max_d * max_d;
    let lod1_d2 = config.lod1_distance_m * config.lod1_distance_m;
    let imp_d2 = config.impostor_distance_m * config.impostor_distance_m;
    let cap = config.max_forest_instances as usize;

    let mut total_emitted = lod0.len() + lod1.len() + impostors.len() + stumps.len() + saplings.len();
    let default_sp = TreeSpeciesDef::default_conifer();

    for t in trees {
        if total_emitted >= cap {
            counts.culled += 1;
            continue;
        }
        let rel = world_to_camera_relative(t.pos, camera_world);
        let d2 = rel.length_squared();
        if d2 > max_d2 {
            counts.culled += 1;
            continue;
        }
        // Keep everything within 35 m (for shadows/peripheral view), cone-cull beyond 35 m.
        if d2 > 35.0 * 35.0 {
            let inv_d = d2.sqrt().recip();
            let dir = Vec3::new(rel.x * inv_d, rel.y * inv_d, rel.z * inv_d);
            let dot = dir.x * fwd.x as f32 + dir.y * fwd.y as f32 + dir.z * fwd.z as f32;
            if dot < cos_cone {
                counts.culled += 1;
                continue;
            }
        }

        let sp = species_list
            .get(t.species_idx as usize)
            .unwrap_or(&default_sp);
        let tint = 0.85 + 0.30 * ((t.wind_phase * 0.159_154_94).fract());
        let mut inst = TreeInstanceGpu {
            pos_rel_scale: [rel.x, rel.y, rel.z, t.scale],
            yaw_phase_height_tint: [t.yaw, t.wind_phase, sp.height_m, tint],
        };

        match t.stage {
            TreeStage::Stump | TreeStage::BlockedStump => {
                if d2 <= imp_d2 {
                    stumps.push(inst);
                    counts.stumps += 1;
                    total_emitted += 1;
                } else {
                    counts.culled += 1;
                }
            }
            TreeStage::Sapling => {
                if d2 <= imp_d2 {
                    let mut s_inst = inst;
                    s_inst.pos_rel_scale[3] *= 0.42 + 0.45 * t.growth_t;
                    saplings.push(s_inst);
                    counts.saplings += 1;
                    total_emitted += 1;
                } else {
                    counts.culled += 1;
                }
            }
            TreeStage::Intact => {
                if d2 <= lod1_d2 {
                    lod0.push(inst);
                    counts.lod0 += 1;
                    total_emitted += 1;
                } else if d2 <= imp_d2 {
                    lod1.push(inst);
                    counts.lod1 += 1;
                    total_emitted += 1;
                } else {
                    // Deterministic distance-based impostor thinning with canopy scale compensation
                    // preserves dense horizon coverage while avoiding sub-pixel 1080p overdraw.
                    let (keep, boost) = if d2 <= 360.0 * 360.0 {
                        (true, 1.0f32)
                    } else if d2 <= 650.0 * 650.0 {
                        ((t.id.local_idx & 1) == 0, 1.25f32)
                    } else if d2 <= 1050.0 * 1050.0 {
                        ((t.id.local_idx & 3) == 0, 1.55f32)
                    } else {
                        ((t.id.local_idx & 7) == 0, 1.90f32)
                    };
                    if keep {
                        inst.pos_rel_scale[3] *= boost;
                        impostors.push(inst);
                        counts.impostors += 1;
                        total_emitted += 1;
                    } else {
                        counts.culled += 1;
                    }
                }
            }
        }
    }
    counts
}

/// Build camera-relative landmark meshes (wide-profile twin-pillar survey arch with high-contrast
/// aviation cross-decks) plus real contoured low-LOD (`9x9`) far-cell heightfield meshes with
/// vertical boundary skirts so distant ridges out to 8-12 km have zero cracks and retain forest canopy.
pub fn build_landmarks_and_hlod_camera_relative(
    landmarks: &[&LandmarkProxy],
    far_proxies: &[&CellHlodProxy],
    tile_size_m: f64,
    camera_world: WorldPos,
) -> (Vec<LandmarkVertexGpu>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut indices = Vec::new();

    fn push_box(
        verts: &mut Vec<LandmarkVertexGpu>,
        indices: &mut Vec<u32>,
        center: Vec3,
        half: Vec3,
        color: [f32; 3],
    ) {
        let bv = verts.len() as u32;
        let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
            ([0.0, 0.0, 1.0], [[-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [1.0, 1.0, 1.0], [-1.0, 1.0, 1.0]]),
            ([0.0, 0.0, -1.0], [[1.0, -1.0, -1.0], [-1.0, -1.0, -1.0], [-1.0, 1.0, -1.0], [1.0, 1.0, -1.0]]),
            ([1.0, 0.0, 0.0], [[1.0, -1.0, 1.0], [1.0, -1.0, -1.0], [1.0, 1.0, -1.0], [1.0, 1.0, 1.0]]),
            ([-1.0, 0.0, 0.0], [[-1.0, -1.0, -1.0], [-1.0, -1.0, 1.0], [-1.0, 1.0, 1.0], [-1.0, 1.0, -1.0]]),
            ([0.0, 1.0, 0.0], [[-1.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, -1.0], [-1.0, 1.0, -1.0]]),
            ([0.0, -1.0, 0.0], [[-1.0, -1.0, -1.0], [1.0, -1.0, -1.0], [1.0, -1.0, 1.0], [-1.0, -1.0, 1.0]]),
        ];
        for (f_idx, (n, corners)) in faces.iter().enumerate() {
            let fbase = bv + (f_idx as u32) * 4;
            for c in corners {
                verts.push(LandmarkVertexGpu {
                    pos_rel: [
                        center.x + c[0] * half.x,
                        center.y + c[1] * half.y,
                        center.z + c[2] * half.z,
                    ],
                    normal: *n,
                    color,
                });
            }
            indices.extend_from_slice(&[fbase, fbase + 1, fbase + 2, fbase, fbase + 2, fbase + 3]);
        }
    }

    // 1. Wide-profile twin-pillar survey arch landmarks (unmistakable silhouette at 7+ km).
    for lm in landmarks {
        let base = world_to_camera_relative(lm.base_pos, camera_world);
        let span = lm.radius_m.max(16.0);
        let h = lm.height_m.max(40.0);
        let leg_w = (span * 0.28).max(7.0);
        let body_dark = [lm.color[0] * 0.78, lm.color[1] * 0.80, lm.color[2] * 0.84];
        let crown_orange = [0.98, 0.38, 0.12];
        // Left & right main pillars.
        push_box(
            &mut verts,
            &mut indices,
            base + Vec3::new(-span * 0.65, h * 0.5, 0.0),
            Vec3::new(leg_w, h * 0.5, leg_w),
            body_dark,
        );
        push_box(
            &mut verts,
            &mut indices,
            base + Vec3::new(span * 0.65, h * 0.5, 0.0),
            Vec3::new(leg_w, h * 0.5, leg_w),
            body_dark,
        );
        // Mid cross-bridge (white/light steel) + upper aviation-orange observation deck.
        push_box(
            &mut verts,
            &mut indices,
            base + Vec3::new(0.0, h * 0.58, 0.0),
            Vec3::new(span * 0.95, h * 0.08, leg_w * 1.15),
            lm.color,
        );
        push_box(
            &mut verts,
            &mut indices,
            base + Vec3::new(0.0, h * 0.90, 0.0),
            Vec3::new(span * 1.05, h * 0.11, leg_w * 1.3),
            crown_orange,
        );
    }

    // 2. Far unloaded cell real contoured low-LOD heightfield meshes (9x9) with 18 m edge skirts.
    for p in far_proxies {
        let ox = f64::from(p.cell.0) * tile_size_m;
        let oz = f64::from(p.cell.1) * tile_size_m;
        let n = p.hlod_grid_n as usize;
        if n >= 2 && p.hlod_heights.len() == n * n && p.hlod_colors.len() == n * n {
            let bv = verts.len() as u32;
            let step = tile_size_m / ((n - 1) as f64);
            let step_f = step as f32;
            for gz in 0..n {
                let wz = oz + (gz as f64) * step;
                for gx in 0..n {
                    let wx = ox + (gx as f64) * step;
                    let idx = gz * n + gx;
                    let h = p.hlod_heights[idx];
                    let hl = p.hlod_heights[gz * n + gx.saturating_sub(1)];
                    let hr = p.hlod_heights[gz * n + (gx + 1).min(n - 1)];
                    let hd = p.hlod_heights[gz.saturating_sub(1) * n + gx];
                    let hu = p.hlod_heights[(gz + 1).min(n - 1) * n + gx];
                    let dx = if gx == 0 || gx + 1 == n { step_f } else { 2.0 * step_f };
                    let dz = if gz == 0 || gz + 1 == n { step_f } else { 2.0 * step_f };
                    let normal = Vec3::new(-(hr - hl) / dx, 1.0, -(hu - hd) / dz)
                        .normalize_or_zero()
                        .to_array();
                    let pt = world_to_camera_relative(WorldPos::new(wx, f64::from(h), wz), camera_world);
                    verts.push(LandmarkVertexGpu {
                        pos_rel: pt.to_array(),
                        normal,
                        color: p.hlod_colors[idx],
                    });
                }
            }
            for gz in 0..(n - 1) {
                for gx in 0..(n - 1) {
                    let v00 = bv + (gz * n + gx) as u32;
                    let v10 = v00 + 1;
                    let v01 = v00 + n as u32;
                    let v11 = v01 + 1;
                    indices.extend_from_slice(&[v00, v01, v10, v10, v01, v11]);
                }
            }
            // Add 18 m vertical skirts along all 4 perimeter edges so LOD seams never crack.
            let skirt_drop = 18.0f32;
            let mut add_edge_skirt = |edge_indices: Vec<usize>, out_n: [f32; 3]| {
                let sbv = verts.len() as u32;
                for &ei in &edge_indices {
                    let top_v = verts[bv as usize + ei];
                    verts.push(LandmarkVertexGpu {
                        pos_rel: [top_v.pos_rel[0], top_v.pos_rel[1] - skirt_drop, top_v.pos_rel[2]],
                        normal: out_n,
                        color: [
                            top_v.color[0] * 0.78,
                            top_v.color[1] * 0.78,
                            top_v.color[2] * 0.80,
                        ],
                    });
                }
                for i in 0..(edge_indices.len() - 1) {
                    let t0 = bv + edge_indices[i] as u32;
                    let t1 = bv + edge_indices[i + 1] as u32;
                    let b0 = sbv + i as u32;
                    let b1 = sbv + (i + 1) as u32;
                    indices.extend_from_slice(&[t0, t1, b0, t1, b1, b0]);
                }
            };
            add_edge_skirt((0..n).collect(), [0.0, 0.2, -0.98]); // north edge
            add_edge_skirt((0..n).map(|gx| (n - 1) * n + gx).rev().collect(), [0.0, 0.2, 0.98]); // south edge
            add_edge_skirt((0..n).map(|gz| gz * n + (n - 1)).collect(), [0.98, 0.2, 0.0]); // east edge
            add_edge_skirt((0..n).map(|gz| gz * n).rev().collect(), [-0.98, 0.2, 0.0]); // west edge
        } else {
            // Fallback for legacy manifests without 9x9 hlod_heights.
            let y_top = f64::from(p.mean_height_m);
            let top = [
                world_to_camera_relative(WorldPos::new(ox, y_top, oz), camera_world),
                world_to_camera_relative(WorldPos::new(ox + tile_size_m, y_top, oz), camera_world),
                world_to_camera_relative(WorldPos::new(ox, y_top, oz + tile_size_m), camera_world),
                world_to_camera_relative(
                    WorldPos::new(ox + tile_size_m, y_top, oz + tile_size_m),
                    camera_world,
                ),
            ];
            let bv = verts.len() as u32;
            for pt in top {
                verts.push(LandmarkVertexGpu {
                    pos_rel: pt.to_array(),
                    normal: [0.0, 1.0, 0.0],
                    color: p.mean_color,
                });
            }
            indices.extend_from_slice(&[bv, bv + 2, bv + 1, bv + 1, bv + 2, bv + 3]);
        }
    }

    (verts, indices)
}

fn build_conifer_mesh(tiers: u32, radial_segs: u32, is_stump: bool) -> (Vec<TreeMeshVertexGpu>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    let bark = [0.24, 0.16, 0.10];
    let foliage_lo = [0.09, 0.21, 0.10];
    let foliage_hi = [0.16, 0.34, 0.15];

    // Trunk cylinder (normalized height 0..1, scaled by height_m in shader).
    let trunk_h = if is_stump { 0.06 } else { 0.26 };
    let r_bot = if is_stump { 0.36 } else { 0.28 };
    let r_top = if is_stump { 0.32 } else { 0.14 };
    let base_v = verts.len() as u32;
    for i in 0..radial_segs {
        let a = (i as f32 / radial_segs as f32) * std::f32::consts::TAU;
        let (ca, sa) = (a.cos(), a.sin());
        verts.push(TreeMeshVertexGpu {
            local_pos: [ca * r_bot, 0.0, sa * r_bot],
            local_normal: [ca, 0.0, sa],
            vert_color: bark,
            wind_weight: 0.0,
        });
        verts.push(TreeMeshVertexGpu {
            local_pos: [ca * r_top, trunk_h, sa * r_top],
            local_normal: [ca, 0.1, sa],
            vert_color: bark,
            wind_weight: trunk_h,
        });
    }
    for i in 0..radial_segs {
        let n = (i + 1) % radial_segs;
        let v0 = base_v + i * 2;
        let v1 = base_v + n * 2;
        indices.extend_from_slice(&[v0, v1, v0 + 1, v1, v1 + 1, v0 + 1]);
    }
    if is_stump {
        // Cap the cut stump top with lighter heartwood color.
        let center_idx = verts.len() as u32;
        verts.push(TreeMeshVertexGpu {
            local_pos: [0.0, trunk_h, 0.0],
            local_normal: [0.0, 1.0, 0.0],
            vert_color: [0.58, 0.44, 0.28],
            wind_weight: 0.0,
        });
        for i in 0..radial_segs {
            let n = (i + 1) % radial_segs;
            indices.extend_from_slice(&[center_idx, base_v + n * 2 + 1, base_v + i * 2 + 1]);
        }
        return (verts, indices);
    }

    // Layered conifer foliage cones.
    for t in 0..tiers {
        let tf = t as f32 / tiers.max(1) as f32;
        let y0 = 0.18 + tf * 0.62;
        let y1 = (y0 + 0.34 - tf * 0.10).min(1.0);
        let rad = 2.6 * (1.0 - tf * 0.62);
        let col = [
            foliage_lo[0] + (foliage_hi[0] - foliage_lo[0]) * tf,
            foliage_lo[1] + (foliage_hi[1] - foliage_lo[1]) * tf,
            foliage_lo[2] + (foliage_hi[2] - foliage_lo[2]) * tf,
        ];
        let apex_idx = verts.len() as u32;
        verts.push(TreeMeshVertexGpu {
            local_pos: [0.0, y1, 0.0],
            local_normal: [0.0, 1.0, 0.0],
            vert_color: [col[0] * 1.15, col[1] * 1.15, col[2] * 1.15],
            wind_weight: y1,
        });
        let ring_base = verts.len() as u32;
        for i in 0..radial_segs {
            let a = (i as f32 / radial_segs as f32) * std::f32::consts::TAU;
            let (ca, sa) = (a.cos(), a.sin());
            let n = Vec3::new(ca * 0.85, 0.52, sa * 0.85).normalize().to_array();
            verts.push(TreeMeshVertexGpu {
                local_pos: [ca * rad, y0, sa * rad],
                local_normal: n,
                vert_color: col,
                wind_weight: y0,
            });
        }
        for i in 0..radial_segs {
            let n = (i + 1) % radial_segs;
            indices.extend_from_slice(&[apex_idx, ring_base + i, ring_base + n]);
        }
    }

    (verts, indices)
}

struct MeshBuffers {
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    index_count: u32,
}

impl MeshBuffers {
    fn from_tree_mesh(device: &wgpu::Device, label: &str, verts: &[TreeMeshVertexGpu], indices: &[u32]) -> Self {
        let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: cast_slice(verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            vb,
            ib,
            index_count: indices.len() as u32,
        }
    }
}

/// GPU pipeline & dynamic buffer state for open-world terrain, forests, shadows, and far landmarks.
pub struct OpenWorldGpu {
    uniform_buf: wgpu::Buffer,
    bgl: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    shadow_bind_group: wgpu::BindGroup,
    light_vp_bgl: wgpu::BindGroupLayout,
    default_light_vp_buf: wgpu::Buffer,
    default_light_vp_bg: wgpu::BindGroup,
    shadow_samp: wgpu::Sampler,
    shadow_size: u32,
    _shadow_tex: wgpu::Texture,
    shadow_view: wgpu::TextureView,
    pipe_terrain_shadow: wgpu::RenderPipeline,
    pipe_tree_shadow: wgpu::RenderPipeline,
    pipe_landmark_shadow: wgpu::RenderPipeline,
    pipe_terrain: wgpu::RenderPipeline,
    pipe_tree: wgpu::RenderPipeline,
    pipe_impostor: wgpu::RenderPipeline,
    pipe_landmark: wgpu::RenderPipeline,
    mesh_lod0: MeshBuffers,
    mesh_lod1: MeshBuffers,
    mesh_stump: MeshBuffers,
    mesh_sapling: MeshBuffers,
    terrain_vb: wgpu::Buffer,
    terrain_ib: wgpu::Buffer,
    terrain_vb_cap: usize,
    terrain_ib_cap: usize,
    terrain_index_count: u32,
    inst_lod0_buf: wgpu::Buffer,
    inst_lod0_cap: usize,
    inst_lod0_count: u32,
    inst_lod1_buf: wgpu::Buffer,
    inst_lod1_cap: usize,
    inst_lod1_count: u32,
    inst_impostor_buf: wgpu::Buffer,
    inst_impostor_cap: usize,
    inst_impostor_count: u32,
    inst_stump_buf: wgpu::Buffer,
    inst_stump_cap: usize,
    inst_stump_count: u32,
    inst_sapling_buf: wgpu::Buffer,
    inst_sapling_cap: usize,
    inst_sapling_count: u32,
    landmark_vb: wgpu::Buffer,
    landmark_ib: wgpu::Buffer,
    landmark_vb_cap: usize,
    landmark_ib_cap: usize,
    landmark_index_count: u32,
    uniforms_cpu: OpenWorldUniformsGpu,
}

impl OpenWorldGpu {
    pub fn new(device: &wgpu::Device, temporal: bool, shadow_size: u32) -> Self {
        let shadow_size = shadow_size.clamp(512, 4096);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-open-world-wgsl"),
            source: wgpu::ShaderSource::Wgsl(OPEN_WORLD_WGSL.into()),
        });

        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-open-world-shadow"),
            size: wgpu::Extent3d {
                width: shadow_size,
                height: shadow_size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-open-world-shadow-samp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-open-world-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });

        let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-open-world-shadow-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let light_vp_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-open-world-light-vp-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let default_light_vp_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-open-world-default-light-vp"),
            size: std::mem::size_of::<[[f32; 4]; 4]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let default_light_vp_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-open-world-default-light-vp-bg"),
            layout: &light_vp_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: default_light_vp_buf.as_entire_binding(),
            }],
        });
        let shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-open-world-shadow-pl"),
            bind_group_layouts: &[Some(&shadow_bgl), Some(&light_vp_bgl)],
            immediate_size: 0,
        });

        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-open-world-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-open-world-uniforms"),
            size: std::mem::size_of::<OpenWorldUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-open-world-shadow-bg"),
            layout: &shadow_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-open-world-bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_samp),
                },
            ],
        });

        let mut targets = vec![
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
        ];
        if temporal {
            targets.push(Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }));
            targets.push(Some(wgpu::ColorTargetState {
                format: MOTION_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }));
        }

        let terrain_attrs = [
            wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 24, shader_location: 2, format: wgpu::VertexFormat::Float32x4 },
            wgpu::VertexAttribute { offset: 40, shader_location: 3, format: wgpu::VertexFormat::Float32x4 },
        ];
        let terrain_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TerrainVertexGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &terrain_attrs,
        };

        let tree_v_attrs = [
            wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 24, shader_location: 2, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 36, shader_location: 3, format: wgpu::VertexFormat::Float32 },
        ];
        let tree_v_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TreeMeshVertexGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &tree_v_attrs,
        };
        let tree_i_attrs = [
            wgpu::VertexAttribute { offset: 0, shader_location: 4, format: wgpu::VertexFormat::Float32x4 },
            wgpu::VertexAttribute { offset: 16, shader_location: 5, format: wgpu::VertexFormat::Float32x4 },
        ];
        let tree_i_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TreeInstanceGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &tree_i_attrs,
        };

        let lm_attrs = [
            wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x3 },
            wgpu::VertexAttribute { offset: 24, shader_location: 2, format: wgpu::VertexFormat::Float32x3 },
        ];
        let lm_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LandmarkVertexGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &lm_attrs,
        };

        let depth_state = Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        });
        let shadow_depth = Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 2.0,
                clamp: 0.0,
            },
        });

        let pipe_terrain_shadow = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-ow-terrain-shadow"),
            layout: Some(&shadow_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_terrain_shadow"),
                buffers: &[Some(terrain_layout.clone())],
                compilation_options: Default::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: shadow_depth.clone(),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let pipe_tree_shadow = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-ow-tree-shadow"),
            layout: Some(&shadow_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_tree_shadow"),
                buffers: &[Some(tree_v_layout.clone()), Some(tree_i_layout.clone())],
                compilation_options: Default::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: shadow_depth.clone(),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let pipe_landmark_shadow = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-ow-landmark-shadow"),
            layout: Some(&shadow_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_landmark_shadow"),
                buffers: &[Some(lm_layout.clone())],
                compilation_options: Default::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: shadow_depth,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let pipe_terrain = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-ow-terrain"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_terrain"),
                buffers: &[Some(terrain_layout)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if temporal { "fs_terrain_temporal" } else { "fs_terrain" }),
                targets: &targets,
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: depth_state.clone(),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let pipe_tree = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-ow-tree"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_tree"),
                buffers: &[Some(tree_v_layout), Some(tree_i_layout.clone())],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if temporal { "fs_tree_temporal" } else { "fs_tree" }),
                targets: &targets,
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: depth_state.clone(),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let pipe_impostor = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-ow-impostor"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_impostor"),
                buffers: &[Some(tree_i_layout)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if temporal { "fs_impostor_temporal" } else { "fs_impostor" }),
                targets: &targets,
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: depth_state.clone(),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let pipe_landmark = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-ow-landmark"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_landmark"),
                buffers: &[Some(lm_layout)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if temporal { "fs_landmark_temporal" } else { "fs_landmark" }),
                targets: &targets,
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: depth_state,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let (v0, i0) = build_conifer_mesh(4, 8, false);
        let (v1, i1) = build_conifer_mesh(2, 5, false);
        let (vs, is) = build_conifer_mesh(1, 6, true);
        let (vp_s, ip_s) = build_conifer_mesh(2, 5, false);

        let make_dyn_buf = |label: &str, bytes: usize, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (bytes.max(64)) as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };

        Self {
            uniform_buf,
            bgl,
            bind_group,
            shadow_bind_group,
            light_vp_bgl,
            default_light_vp_buf,
            default_light_vp_bg,
            shadow_samp,
            shadow_size,
            _shadow_tex: shadow_tex,
            shadow_view,
            pipe_terrain_shadow,
            pipe_tree_shadow,
            pipe_landmark_shadow,
            pipe_terrain,
            pipe_tree,
            pipe_impostor,
            pipe_landmark,
            mesh_lod0: MeshBuffers::from_tree_mesh(device, "ow-lod0", &v0, &i0),
            mesh_lod1: MeshBuffers::from_tree_mesh(device, "ow-lod1", &v1, &i1),
            mesh_stump: MeshBuffers::from_tree_mesh(device, "ow-stump", &vs, &is),
            mesh_sapling: MeshBuffers::from_tree_mesh(device, "ow-sapling", &vp_s, &ip_s),
            terrain_vb: make_dyn_buf("ow-terrain-vb", 64, wgpu::BufferUsages::VERTEX),
            terrain_ib: make_dyn_buf("ow-terrain-ib", 64, wgpu::BufferUsages::INDEX),
            terrain_vb_cap: 0,
            terrain_ib_cap: 0,
            terrain_index_count: 0,
            inst_lod0_buf: make_dyn_buf("ow-inst-lod0", 64, wgpu::BufferUsages::VERTEX),
            inst_lod0_cap: 0,
            inst_lod0_count: 0,
            inst_lod1_buf: make_dyn_buf("ow-inst-lod1", 64, wgpu::BufferUsages::VERTEX),
            inst_lod1_cap: 0,
            inst_lod1_count: 0,
            inst_impostor_buf: make_dyn_buf("ow-inst-imp", 64, wgpu::BufferUsages::VERTEX),
            inst_impostor_cap: 0,
            inst_impostor_count: 0,
            inst_stump_buf: make_dyn_buf("ow-inst-stump", 64, wgpu::BufferUsages::VERTEX),
            inst_stump_cap: 0,
            inst_stump_count: 0,
            inst_sapling_buf: make_dyn_buf("ow-inst-sapling", 64, wgpu::BufferUsages::VERTEX),
            inst_sapling_cap: 0,
            inst_sapling_count: 0,
            landmark_vb: make_dyn_buf("ow-lm-vb", 64, wgpu::BufferUsages::VERTEX),
            landmark_ib: make_dyn_buf("ow-lm-ib", 64, wgpu::BufferUsages::INDEX),
            landmark_vb_cap: 0,
            landmark_ib_cap: 0,
            landmark_index_count: 0,
            uniforms_cpu: OpenWorldUniformsGpu::zeroed(),
        }
    }

    pub fn shadow_size(&self) -> u32 {
        self.shadow_size
    }

    fn upload_slice<T: Pod>(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        buf: &mut wgpu::Buffer,
        cap: &mut usize,
        data: &[T],
        label: &str,
        usage: wgpu::BufferUsages,
    ) -> u32 {
        if data.is_empty() {
            return 0;
        }
        let bytes = cast_slice(data);
        if bytes.len() > *cap {
            let new_cap = bytes.len().next_power_of_two().max(256);
            *buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: new_cap as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            *cap = new_cap;
        }
        queue.write_buffer(buf, 0, bytes);
        data.len() as u32
    }

    /// Upload current frame's camera-relative terrain, forest LOD/impostor buckets, landmarks, and uniforms.
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        aspect: f32,
        frame: &OpenWorldFrameData,
    ) {
        let vp = camera_relative_view_proj(
            frame.forward,
            frame.up,
            frame.fovy_deg,
            aspect,
            frame.znear,
            frame.zfar.max(frame.config.zfar_m),
        );

        // Build orthographic directional shadow matrix centered around the camera (camera-relative).
        let ldir = Vec3::from_array(frame.light_dir).normalize_or_zero();
        let ldir = if ldir.length_squared() > 0.1 {
            ldir
        } else {
            Vec3::new(0.45, 0.80, 0.38).normalize()
        };
        let s_dist = frame.config.shadow_distance_m.clamp(60.0, 800.0);
        let s_up = if ldir.y.abs() > 0.96 { Vec3::X } else { Vec3::Y };
        let s_view = glam::camera::rh::view::look_at_mat4(ldir * (s_dist * 1.4), Vec3::ZERO, s_up);
        let s_proj = glam::camera::rh::proj::directx::orthographic(
            -s_dist,
            s_dist,
            -s_dist,
            s_dist,
            1.0,
            s_dist * 3.2,
        );
        let shadow_vp: Mat4 = s_proj * s_view;

        self.uniforms_cpu = OpenWorldUniformsGpu {
            view_proj: vp.to_cols_array_2d(),
            shadow_vp: shadow_vp.to_cols_array_2d(),
            camera_mod_time: [
                (frame.camera_world.0[0].rem_euclid(512.0)) as f32,
                (frame.camera_world.0[1].rem_euclid(512.0)) as f32,
                (frame.camera_world.0[2].rem_euclid(512.0)) as f32,
                frame.time_s,
            ],
            light_dir_intensity: [ldir.x, ldir.y, ldir.z, frame.light_intensity],
            light_color_haze: [
                frame.light_color[0],
                frame.light_color[1],
                frame.light_color[2],
                frame.aerial_haze_scale,
            ],
            wind_params: [
                frame.wind_dir_xz[0],
                frame.wind_dir_xz[1],
                frame.wind_speed_mps,
                frame.config.max_impostor_distance_m,
            ],
            sky_horizon_bias: [
                frame.sky_horizon_color[0],
                frame.sky_horizon_color[1],
                frame.sky_horizon_color[2],
                0.0012,
            ],
            layer_palette: frame.layer_palette,
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&self.uniforms_cpu));
        queue.write_buffer(
            &self.default_light_vp_buf,
            0,
            bytes_of(&self.uniforms_cpu.shadow_vp),
        );

        let _ = Self::upload_slice(
            device,
            queue,
            &mut self.terrain_vb,
            &mut self.terrain_vb_cap,
            &frame.terrain_verts,
            "ow-terrain-vb",
            wgpu::BufferUsages::VERTEX,
        );
        self.terrain_index_count = Self::upload_slice(
            device,
            queue,
            &mut self.terrain_ib,
            &mut self.terrain_ib_cap,
            &frame.terrain_indices,
            "ow-terrain-ib",
            wgpu::BufferUsages::INDEX,
        );

        self.inst_lod0_count = Self::upload_slice(
            device,
            queue,
            &mut self.inst_lod0_buf,
            &mut self.inst_lod0_cap,
            &frame.forest_lod0,
            "ow-inst-lod0",
            wgpu::BufferUsages::VERTEX,
        );
        self.inst_lod1_count = Self::upload_slice(
            device,
            queue,
            &mut self.inst_lod1_buf,
            &mut self.inst_lod1_cap,
            &frame.forest_lod1,
            "ow-inst-lod1",
            wgpu::BufferUsages::VERTEX,
        );
        self.inst_impostor_count = Self::upload_slice(
            device,
            queue,
            &mut self.inst_impostor_buf,
            &mut self.inst_impostor_cap,
            &frame.forest_impostors,
            "ow-inst-imp",
            wgpu::BufferUsages::VERTEX,
        );
        self.inst_stump_count = Self::upload_slice(
            device,
            queue,
            &mut self.inst_stump_buf,
            &mut self.inst_stump_cap,
            &frame.forest_stumps,
            "ow-inst-stump",
            wgpu::BufferUsages::VERTEX,
        );
        self.inst_sapling_count = Self::upload_slice(
            device,
            queue,
            &mut self.inst_sapling_buf,
            &mut self.inst_sapling_cap,
            &frame.forest_saplings,
            "ow-inst-sapling",
            wgpu::BufferUsages::VERTEX,
        );

        let _ = Self::upload_slice(
            device,
            queue,
            &mut self.landmark_vb,
            &mut self.landmark_vb_cap,
            &frame.landmark_verts,
            "ow-lm-vb",
            wgpu::BufferUsages::VERTEX,
        );
        self.landmark_index_count = Self::upload_slice(
            device,
            queue,
            &mut self.landmark_ib,
            &mut self.landmark_ib_cap,
            &frame.landmark_indices,
            "ow-lm-ib",
            wgpu::BufferUsages::INDEX,
        );
    }

    /// Lightweight per-frame uniform-only update for smooth camera flight & wind animation
    /// between origin rebases (avoids re-uploading static terrain/forest vertex & instance buffers).
    #[allow(clippy::too_many_arguments)]
    pub fn update_camera_and_time(
        &mut self,
        queue: &wgpu::Queue,
        aspect: f32,
        camera_offset_from_origin: Vec3,
        forward: DVec3,
        up: DVec3,
        fovy_deg: f32,
        znear: f32,
        zfar: f32,
        time_s: f32,
    ) {
        let fwd = forward.as_vec3().normalize_or_zero();
        let fwd = if fwd.length_squared() > 0.001 {
            fwd
        } else {
            Vec3::NEG_Z
        };
        let up_v = up.as_vec3().normalize_or_zero();
        let up_v = if up_v.length_squared() > 0.001 {
            up_v
        } else {
            Vec3::Y
        };
        let view = glam::camera::rh::view::look_at_mat4(
            camera_offset_from_origin,
            camera_offset_from_origin + fwd,
            up_v,
        );
        let proj = glam::camera::rh::proj::directx::perspective(
            fovy_deg.to_radians(),
            aspect.max(0.1),
            znear.max(0.05),
            zfar.max(znear + 1.0),
        );
        let vp = proj * view;
        self.uniforms_cpu.view_proj = vp.to_cols_array_2d();
        self.uniforms_cpu.camera_mod_time[3] = time_s;
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&self.uniforms_cpu));
        queue.write_buffer(
            &self.default_light_vp_buf,
            0,
            bytes_of(&self.uniforms_cpu.shadow_vp),
        );
    }

    /// Depth view used when no external CSM shadow target has been bound yet.
    pub fn shadow_depth_view(&self) -> &wgpu::TextureView {
        &self.shadow_view
    }

    /// Bind-group layout for `@group(1)` (`mat4x4<f32>` light-VP uniform) passed by external
    /// shared shadow passes (e.g. teamwork CSM).
    pub fn shadow_light_vp_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.light_vp_bgl
    }

    /// Rebind the open-world main shading pass to sample an external shared shadow depth target
    /// (e.g. teamwork CSM depth view) instead of the fallback shadow texture.
    pub fn bind_external_shadow_map(
        &mut self,
        device: &wgpu::Device,
        depth_view: &wgpu::TextureView,
    ) {
        self.bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-open-world-external-shadow-bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.shadow_samp),
                },
            ],
        });
    }

    /// Hook for shared external shadow passes (e.g., teamwork CSM): draws terrain, forest, and
    /// landmarks into the caller's depth target using the caller's `@group(1)` light-VP bind group
    /// (or the default directional light-VP when `None`).
    pub fn draw_into_external_shadow_pass<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        light_vp_bg: Option<&'a wgpu::BindGroup>,
    ) {
        let lvp = light_vp_bg.unwrap_or(&self.default_light_vp_bg);
        if self.terrain_index_count > 0 {
            pass.set_pipeline(&self.pipe_terrain_shadow);
            pass.set_bind_group(0, &self.shadow_bind_group, &[]);
            pass.set_bind_group(1, lvp, &[]);
            pass.set_vertex_buffer(0, self.terrain_vb.slice(..));
            pass.set_index_buffer(self.terrain_ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.terrain_index_count, 0, 0..1);
        }
        if self.inst_lod0_count > 0 || self.inst_lod1_count > 0 || self.inst_sapling_count > 0 {
            pass.set_pipeline(&self.pipe_tree_shadow);
            pass.set_bind_group(0, &self.shadow_bind_group, &[]);
            pass.set_bind_group(1, lvp, &[]);
            if self.inst_lod0_count > 0 {
                pass.set_vertex_buffer(0, self.mesh_lod0.vb.slice(..));
                pass.set_vertex_buffer(1, self.inst_lod0_buf.slice(..));
                pass.set_index_buffer(self.mesh_lod0.ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.mesh_lod0.index_count, 0, 0..self.inst_lod0_count);
            }
            if self.inst_lod1_count > 0 {
                pass.set_vertex_buffer(0, self.mesh_lod1.vb.slice(..));
                pass.set_vertex_buffer(1, self.inst_lod1_buf.slice(..));
                pass.set_index_buffer(self.mesh_lod1.ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.mesh_lod1.index_count, 0, 0..self.inst_lod1_count);
            }
            if self.inst_sapling_count > 0 {
                pass.set_vertex_buffer(0, self.mesh_sapling.vb.slice(..));
                pass.set_vertex_buffer(1, self.inst_sapling_buf.slice(..));
                pass.set_index_buffer(self.mesh_sapling.ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.mesh_sapling.index_count, 0, 0..self.inst_sapling_count);
            }
        }
        if self.landmark_index_count > 0 {
            pass.set_pipeline(&self.pipe_landmark_shadow);
            pass.set_bind_group(0, &self.shadow_bind_group, &[]);
            pass.set_bind_group(1, lvp, &[]);
            pass.set_vertex_buffer(0, self.landmark_vb.slice(..));
            pass.set_index_buffer(self.landmark_ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.landmark_index_count, 0, 0..1);
        }
    }

    /// Render terrain, instanced forest (LOD0, LOD1, Impostors, Stumps, Saplings), and far landmarks.
    pub fn draw_main_pass<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.terrain_index_count > 0 {
            pass.set_pipeline(&self.pipe_terrain);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.terrain_vb.slice(..));
            pass.set_index_buffer(self.terrain_ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.terrain_index_count, 0, 0..1);
        }
        if self.landmark_index_count > 0 {
            pass.set_pipeline(&self.pipe_landmark);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.landmark_vb.slice(..));
            pass.set_index_buffer(self.landmark_ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.landmark_index_count, 0, 0..1);
        }
        if self.inst_lod0_count > 0
            || self.inst_lod1_count > 0
            || self.inst_stump_count > 0
            || self.inst_sapling_count > 0
        {
            pass.set_pipeline(&self.pipe_tree);
            pass.set_bind_group(0, &self.bind_group, &[]);
            if self.inst_lod0_count > 0 {
                pass.set_vertex_buffer(0, self.mesh_lod0.vb.slice(..));
                pass.set_vertex_buffer(1, self.inst_lod0_buf.slice(..));
                pass.set_index_buffer(self.mesh_lod0.ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.mesh_lod0.index_count, 0, 0..self.inst_lod0_count);
            }
            if self.inst_lod1_count > 0 {
                pass.set_vertex_buffer(0, self.mesh_lod1.vb.slice(..));
                pass.set_vertex_buffer(1, self.inst_lod1_buf.slice(..));
                pass.set_index_buffer(self.mesh_lod1.ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.mesh_lod1.index_count, 0, 0..self.inst_lod1_count);
            }
            if self.inst_stump_count > 0 {
                pass.set_vertex_buffer(0, self.mesh_stump.vb.slice(..));
                pass.set_vertex_buffer(1, self.inst_stump_buf.slice(..));
                pass.set_index_buffer(self.mesh_stump.ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.mesh_stump.index_count, 0, 0..self.inst_stump_count);
            }
            if self.inst_sapling_count > 0 {
                pass.set_vertex_buffer(0, self.mesh_sapling.vb.slice(..));
                pass.set_vertex_buffer(1, self.inst_sapling_buf.slice(..));
                pass.set_index_buffer(self.mesh_sapling.ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.mesh_sapling.index_count, 0, 0..self.inst_sapling_count);
            }
        }
        if self.inst_impostor_count > 0 {
            pass.set_pipeline(&self.pipe_impostor);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.inst_impostor_buf.slice(..));
            // 2 crossed quads = 12 vertices per impostor instance.
            pass.draw(0..12, 0..self.inst_impostor_count);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{preferred_instance_descriptor, RenderBackend, Renderer};
    use aether_core::forest::scatter_cell_trees;
    use aether_core::open_terrain::{generate_test_world_heightmap_u16, OpenTerrain, TerrainConfig};

    #[test]
    fn gpu_open_world_renders_terrain_forest_and_7km_landmark_silhouette() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::VULKAN));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            println!("SKIPPED: no Vulkan GPU adapter available");
            return;
        };

        let mut renderer = pollster::block_on(Renderer::open_offscreen_on_adapter(
            640, 360, &adapter, false,
        ))
        .expect("open offscreen Vulkan renderer");
        assert_eq!(renderer.backend(), RenderBackend::Wgpu);
        renderer.set_snapshot_default_ground(false);

        let t_cfg = TerrainConfig {
            world_size_m: 8_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 33,
            ..TerrainConfig::default()
        };
        let hm = generate_test_world_heightmap_u16(65, 65, 2026, t_cfg.max_height_m);
        let mut terrain = OpenTerrain::from_heightmap_u16(&hm, 65, 65, t_cfg.clone()).unwrap();
        // Paint forest soil on foreground cell (6,6) so real trees scatter in front of the camera.
        let _ = terrain.paint_layer(6_500.0, 6_100.0, 450.0, 1, 1.0).unwrap();

        let pylon_y = terrain.height_at(1_700.0, 1_250.0);
        let cam_y = terrain.height_at(6_650.0, 6_200.0) + 120.0;
        let cam_world = WorldPos::new(6_650.0, f64::from(cam_y), 6_200.0);
        let pylon_mid = WorldPos::new(1_700.0, f64::from(pylon_y + 90.0), 1_250.0);
        let forward = (pylon_mid.to_dvec3() - cam_world.to_dvec3()).normalize();

        let (t_verts_raw, t_indices, _) = terrain.build_lod_mesh_camera_relative(cam_world, 12_000.0);
        let t_verts: Vec<TerrainVertexGpu> = t_verts_raw.into_iter().map(Into::into).collect();

        // Scatter a real forest in the foreground tile and bin into LOD0/LOD1/Impostors.
        let mut sp = TreeSpeciesDef::default_conifer();
        sp.density_per_km2 = 12_000.0;
        sp.max_slope_deg = 45.0;
        sp.allowed_layers_mask = 0xFF;
        let species = vec![sp];
        let trees = scatter_cell_trees(
            terrain.tiles.get(&(6, 6)).unwrap(),
            &t_cfg,
            &species,
            &[],
            2026,
            None,
            0.0,
        );
        let render_cfg = OpenWorldRenderConfig::default();
        let (mut lod0, mut lod1, mut impostors, mut stumps, mut saplings) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let counts = bin_forest_instances_camera_relative(
            &trees,
            &species,
            cam_world,
            forward,
            45.0,
            640.0 / 360.0,
            &render_cfg,
            &mut lod0,
            &mut lod1,
            &mut impostors,
            &mut stumps,
            &mut saplings,
        );
        assert!(
            counts.lod0 + counts.lod1 + counts.impostors > 50,
            "forest test must actually render trees (got {counts:?})"
        );

        let pylon = LandmarkProxy {
            id: "west_survey_pylon".into(),
            cell: (1, 1),
            base_pos: WorldPos::new(1_700.0, f64::from(pylon_y), 1_250.0),
            radius_m: 44.0,
            height_m: 165.0,
            color: [0.88, 0.90, 0.94],
            visible_distance_m: 10_000.0,
        };
        let (lm_verts, lm_indices) =
            build_landmarks_and_hlod_camera_relative(&[&pylon], &[], 1_000.0, cam_world);

        let mut frame = OpenWorldFrameData {
            config: render_cfg,
            camera_world: cam_world,
            forward,
            up: DVec3::Y,
            fovy_deg: 45.0,
            znear: 0.25,
            zfar: 14_000.0,
            time_s: 1.0,
            wind_dir_xz: [0.8, 0.6],
            wind_speed_mps: 6.0,
            light_dir: [0.45, 0.75, 0.45],
            light_color: [1.0, 0.96, 0.88],
            light_intensity: 3.2,
            aerial_haze_scale: 0.00010,
            sky_horizon_color: [0.58, 0.68, 0.80],
            layer_palette: t_cfg.layer_palette_rgba(),
            terrain_verts: t_verts,
            terrain_indices: t_indices,
            forest_lod0: lod0,
            forest_lod1: lod1,
            forest_impostors: impostors,
            forest_stumps: stumps,
            forest_saplings: saplings,
            landmark_verts: lm_verts,
            landmark_indices: lm_indices,
        };

        renderer.set_open_world_frame(Some(&frame));
        renderer.frame();
        let px_all = pollster::block_on(renderer.capture_rgba()).unwrap();

        // 1. Remove landmark only -> verify 7 km landmark pixels changed.
        frame.landmark_verts.clear();
        frame.landmark_indices.clear();
        renderer.set_open_world_frame(Some(&frame));
        renderer.frame();
        let px_no_landmark = pollster::block_on(renderer.capture_rgba()).unwrap();
        let landmark_diff_px: usize = px_all
            .as_chunks::<4>()
            .0
            .iter()
            .zip(px_no_landmark.as_chunks::<4>().0.iter())
            .filter(|(a, b)| {
                a[0].abs_diff(b[0]).max(a[1].abs_diff(b[1])).max(a[2].abs_diff(b[2])) > 10
            })
            .count();
        assert!(
            landmark_diff_px >= 40,
            "220 m survey pylon at 7 km must produce >= 40 silhouette pixels (got {landmark_diff_px})"
        );

        // 2. Remove forest -> verify forest instances actually rendered onto the terrain.
        frame.forest_lod0.clear();
        frame.forest_lod1.clear();
        frame.forest_impostors.clear();
        renderer.set_open_world_frame(Some(&frame));
        renderer.frame();
        let px_no_forest = pollster::block_on(renderer.capture_rgba()).unwrap();
        let forest_diff_px: usize = px_no_landmark
            .as_chunks::<4>()
            .0
            .iter()
            .zip(px_no_forest.as_chunks::<4>().0.iter())
            .filter(|(a, b)| {
                a[0].abs_diff(b[0]).max(a[1].abs_diff(b[1])).max(a[2].abs_diff(b[2])) > 8
            })
            .count();
        assert!(
            forest_diff_px >= 200,
            "scattered forest must visibly render >= 200 pixels (got {forest_diff_px})"
        );
    }
}
