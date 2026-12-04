//! Procedural Content Generation (PCG) Directed Acyclic Node Graph.
//!
//! Non-destructive, deterministically seeded point-cloud graph for biomes, spline roads/rivers,
//! distance exclusions, and procedural city blocks.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

/// Biome classification tag assigned by `BiomeClassifier`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PcgBiome {
    Beach,
    #[default]
    Meadow,
    Forest,
    Alpine,
    Rock,
    Urban,
}

impl PcgBiome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Beach => "Beach",
            Self::Meadow => "Meadow",
            Self::Forest => "Forest",
            Self::Alpine => "Alpine",
            Self::Rock => "Rock",
            Self::Urban => "Urban",
        }
    }
}

/// Single point flowing through a PCG graph.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PcgPoint {
    pub position: [f32; 3],
    pub rotation_yaw_rad: f32,
    pub scale: [f32; 3],
    pub bounds_half: [f32; 3],
    pub density: f32,
    pub steepness_deg: f32,
    pub seed: u64,
    pub biome: PcgBiome,
    pub asset_id: String,
}

impl Default for PcgPoint {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            rotation_yaw_rad: 0.0,
            scale: [1.0; 3],
            bounds_half: [0.5; 3],
            density: 1.0,
            steepness_deg: 0.0,
            seed: 1,
            biome: PcgBiome::Meadow,
            asset_id: "prop_default".to_string(),
        }
    }
}

/// World-space spline used by `SplineSampler` (roads, rivers, walls, fences).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PcgSpline {
    pub name: String,
    pub points: Vec<[f32; 3]>,
    pub half_width: f32,
}

/// Terrain height/slope provider for `SurfaceSampler`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PcgHeightfield {
    pub grid_size: usize,
    pub world_extent: f32,
    pub heights: Vec<f32>,
}

impl PcgHeightfield {
    /// Sample height and slope angle (degrees) at world `(x, z)`.
    /// Falls back to a deterministic analytical mountain/valley heightfield when empty.
    pub fn sample_height_and_slope(&self, x: f32, z: f32) -> (f32, f32) {
        let h = |px: f32, pz: f32| -> f32 {
            if self.grid_size >= 2 && self.heights.len() == self.grid_size * self.grid_size && self.world_extent > 0.1 {
                let half = self.world_extent * 0.5;
                let u = ((px + half) / self.world_extent).clamp(0.0, 1.0) * (self.grid_size - 1) as f32;
                let v = ((pz + half) / self.world_extent).clamp(0.0, 1.0) * (self.grid_size - 1) as f32;
                let x0 = u.floor() as usize;
                let z0 = v.floor() as usize;
                let x1 = (x0 + 1).min(self.grid_size - 1);
                let z1 = (z0 + 1).min(self.grid_size - 1);
                let fx = u - x0 as f32;
                let fz = v - z0 as f32;
                let h00 = self.heights[z0 * self.grid_size + x0];
                let h10 = self.heights[z0 * self.grid_size + x1];
                let h01 = self.heights[z1 * self.grid_size + x0];
                let h11 = self.heights[z1 * self.grid_size + x1];
                let a = h00 + (h10 - h00) * fx;
                let b = h01 + (h11 - h01) * fx;
                a + (b - a) * fz
            } else {
                // Analytical rolling terrain: coastal beach -> meadow -> forest hills -> alpine ridge
                let ridge = (px * 0.045).sin() * (pz * 0.038).cos() * 7.5;
                let hills = ((px * 0.11 + 1.3).cos() + (pz * 0.09 - 0.7).sin()) * 2.4;
                (ridge + hills + 4.5).max(0.0)
            }
        };
        let eps = 0.5f32;
        let center = h(x, z);
        let dx = (h(x + eps, z) - h(x - eps, z)) / (2.0 * eps);
        let dz = (h(x, z + eps) - h(x, z - eps)) / (2.0 * eps);
        let slope_deg = (dx * dx + dz * dz).sqrt().atan().to_degrees();
        (center, slope_deg)
    }
}

/// Evaluation context passed into `PcgGraph::evaluate`.
#[derive(Clone, Debug, Default)]
pub struct PcgContext {
    pub heightfield: PcgHeightfield,
    pub splines: Vec<PcgSpline>,
}

/// PCG node operations.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PcgNodeKind {
    SurfaceSampler {
        origin_xz: [f32; 2],
        extent_xz: [f32; 2],
        spacing: f32,
        seed: u64,
    },
    SplineSampler {
        spline_index: usize,
        spacing: f32,
        lateral_offset: f32,
        align_to_tangent: bool,
    },
    GridSampler {
        origin: [f32; 3],
        counts: [u32; 3],
        spacing: [f32; 3],
    },
    DensityNoise {
        frequency: f32,
        octaves: u32,
        seed: u64,
        threshold: f32,
    },
    SlopeHeightFilter {
        min_height: f32,
        max_height: f32,
        min_slope_deg: f32,
        max_slope_deg: f32,
    },
    DistanceExclusion {
        min_distance: f32,
    },
    TransformJitter {
        pos_jitter: f32,
        yaw_range_deg: f32,
        scale_min: f32,
        scale_max: f32,
        seed: u64,
    },
    BiomeClassifier {
        beach_max_h: f32,
        forest_max_h: f32,
        alpine_min_h: f32,
        rock_min_slope_deg: f32,
    },
    CityBlockGenerator {
        origin_xz: [f32; 2],
        blocks_x: u32,
        blocks_z: u32,
        block_size: f32,
        road_width: f32,
        min_floors: u32,
        max_floors: u32,
        seed: u64,
    },
    Union,
    MeshSpawner {
        biome_filter: Option<PcgBiome>,
        asset_id: String,
        uniform_scale: f32,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PcgNode {
    pub id: u32,
    pub name: String,
    pub kind: PcgNodeKind,
    pub ui_pos: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PcgEdge {
    pub from: u32,
    pub to: u32,
    pub to_slot: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PcgEvalResult {
    pub spawned: Vec<PcgPoint>,
    pub node_point_counts: BTreeMap<u32, usize>,
    pub eval_ms: f64,
    pub deterministic_hash: u64,
}

/// Directed acyclic Procedural Content Generation graph.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PcgGraph {
    pub name: String,
    pub seed: u64,
    pub nodes: Vec<PcgNode>,
    pub edges: Vec<PcgEdge>,
}

fn hash_u64(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^= x >> 33;
    x
}

fn rand01(seed: u64) -> f32 {
    ((hash_u64(seed) >> 40) as f32) * (1.0 / 16_777_215.0)
}

fn value_noise_2d(x: f32, z: f32, seed: u64) -> f32 {
    let xi = x.floor() as i64;
    let zi = z.floor() as i64;
    let xf = x - xi as f32;
    let zf = z - zi as f32;
    let u = xf * xf * (3.0 - 2.0 * xf);
    let v = zf * zf * (3.0 - 2.0 * zf);
    let corner = |cx: i64, cz: i64| -> f32 {
        let h = hash_u64(
            seed ^ (cx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (cz as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9),
        );
        ((h >> 40) as f32) * (1.0 / 16_777_215.0)
    };
    let a = corner(xi, zi);
    let b = corner(xi + 1, zi);
    let c = corner(xi, zi + 1);
    let d = corner(xi + 1, zi + 1);
    let x0 = a + (b - a) * u;
    let x1 = c + (d - c) * u;
    x0 + (x1 - x0) * v
}

fn fbm_2d(x: f32, z: f32, freq: f32, octaves: u32, seed: u64) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut norm = 0.0f32;
    let mut f = freq.max(1.0e-4);
    for oct in 0..octaves.clamp(1, 8) {
        sum += amp * value_noise_2d(x * f, z * f, seed.wrapping_add(oct as u64 * 1013));
        norm += amp;
        amp *= 0.5;
        f *= 2.03;
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

impl PcgGraph {
    pub fn preset_alpine_forest(seed: u64) -> Self {
        Self {
            name: "AlpineForestBiome".to_string(),
            seed,
            nodes: vec![
                PcgNode {
                    id: 1,
                    name: "TerrainSampler".to_string(),
                    kind: PcgNodeKind::SurfaceSampler {
                        origin_xz: [-24.0, -24.0],
                        extent_xz: [48.0, 48.0],
                        spacing: 3.5,
                        seed,
                    },
                    ui_pos: [20.0, 40.0],
                },
                PcgNode {
                    id: 2,
                    name: "ForestNoise".to_string(),
                    kind: PcgNodeKind::DensityNoise {
                        frequency: 0.08,
                        octaves: 3,
                        seed: seed.wrapping_add(17),
                        threshold: 0.36,
                    },
                    ui_pos: [180.0, 40.0],
                },
                PcgNode {
                    id: 3,
                    name: "SlopeFilter".to_string(),
                    kind: PcgNodeKind::SlopeHeightFilter {
                        min_height: 0.2,
                        max_height: 18.0,
                        min_slope_deg: 0.0,
                        max_slope_deg: 36.0,
                    },
                    ui_pos: [340.0, 40.0],
                },
                PcgNode {
                    id: 4,
                    name: "BiomeClassify".to_string(),
                    kind: PcgNodeKind::BiomeClassifier {
                        beach_max_h: 1.5,
                        forest_max_h: 9.0,
                        alpine_min_h: 9.0,
                        rock_min_slope_deg: 28.0,
                    },
                    ui_pos: [500.0, 40.0],
                },
                PcgNode {
                    id: 5,
                    name: "Jitter".to_string(),
                    kind: PcgNodeKind::TransformJitter {
                        pos_jitter: 1.1,
                        yaw_range_deg: 360.0,
                        scale_min: 0.75,
                        scale_max: 1.45,
                        seed: seed.wrapping_add(31),
                    },
                    ui_pos: [660.0, 40.0],
                },
                PcgNode {
                    id: 6,
                    name: "PineSpawner".to_string(),
                    kind: PcgNodeKind::MeshSpawner {
                        biome_filter: None,
                        asset_id: "pcg_pine_tree".to_string(),
                        uniform_scale: 1.0,
                    },
                    ui_pos: [820.0, 40.0],
                },
            ],
            edges: vec![
                PcgEdge { from: 1, to: 2, to_slot: 0 },
                PcgEdge { from: 2, to: 3, to_slot: 0 },
                PcgEdge { from: 3, to: 4, to_slot: 0 },
                PcgEdge { from: 4, to: 5, to_slot: 0 },
                PcgEdge { from: 5, to: 6, to_slot: 0 },
            ],
        }
    }

    pub fn preset_spline_highway(seed: u64) -> Self {
        Self {
            name: "SplineHighwayAndTrees".to_string(),
            seed,
            nodes: vec![
                PcgNode {
                    id: 1,
                    name: "Surface".to_string(),
                    kind: PcgNodeKind::SurfaceSampler {
                        origin_xz: [-28.0, -28.0],
                        extent_xz: [56.0, 56.0],
                        spacing: 4.0,
                        seed,
                    },
                    ui_pos: [20.0, 20.0],
                },
                PcgNode {
                    id: 2,
                    name: "HighwaySpline".to_string(),
                    kind: PcgNodeKind::SplineSampler {
                        spline_index: 0,
                        spacing: 3.0,
                        lateral_offset: 0.0,
                        align_to_tangent: true,
                    },
                    ui_pos: [20.0, 110.0],
                },
                PcgNode {
                    id: 3,
                    name: "ClearRoad".to_string(),
                    kind: PcgNodeKind::DistanceExclusion { min_distance: 6.0 },
                    ui_pos: [220.0, 20.0],
                },
                PcgNode {
                    id: 4,
                    name: "RoadLamps".to_string(),
                    kind: PcgNodeKind::SplineSampler {
                        spline_index: 0,
                        spacing: 8.0,
                        lateral_offset: 4.5,
                        align_to_tangent: true,
                    },
                    ui_pos: [220.0, 110.0],
                },
                PcgNode {
                    id: 5,
                    name: "TreeSpawner".to_string(),
                    kind: PcgNodeKind::MeshSpawner {
                        biome_filter: None,
                        asset_id: "pcg_roadside_tree".to_string(),
                        uniform_scale: 1.0,
                    },
                    ui_pos: [420.0, 20.0],
                },
                PcgNode {
                    id: 6,
                    name: "LampSpawner".to_string(),
                    kind: PcgNodeKind::MeshSpawner {
                        biome_filter: None,
                        asset_id: "pcg_street_lamp".to_string(),
                        uniform_scale: 0.9,
                    },
                    ui_pos: [420.0, 110.0],
                },
            ],
            edges: vec![
                PcgEdge { from: 1, to: 3, to_slot: 0 },
                PcgEdge { from: 2, to: 3, to_slot: 1 },
                PcgEdge { from: 3, to: 5, to_slot: 0 },
                PcgEdge { from: 4, to: 6, to_slot: 0 },
            ],
        }
    }

    pub fn preset_city_district(seed: u64) -> Self {
        Self {
            name: "ProceduralCityDistrict".to_string(),
            seed,
            nodes: vec![
                PcgNode {
                    id: 1,
                    name: "CityBlocks".to_string(),
                    kind: PcgNodeKind::CityBlockGenerator {
                        origin_xz: [-24.0, -24.0],
                        blocks_x: 3,
                        blocks_z: 3,
                        block_size: 14.0,
                        road_width: 4.0,
                        min_floors: 2,
                        max_floors: 10,
                        seed,
                    },
                    ui_pos: [40.0, 40.0],
                },
                PcgNode {
                    id: 2,
                    name: "BuildingSpawner".to_string(),
                    kind: PcgNodeKind::MeshSpawner {
                        biome_filter: Some(PcgBiome::Urban),
                        asset_id: "pcg_city_building".to_string(),
                        uniform_scale: 1.0,
                    },
                    ui_pos: [280.0, 40.0],
                },
            ],
            edges: vec![PcgEdge { from: 1, to: 2, to_slot: 0 }],
        }
    }

    /// Topologically sort node IDs via Kahn's algorithm; errors if a cycle exists.
    pub fn topological_order(&self) -> Result<Vec<u32>, String> {
        let mut in_deg: BTreeMap<u32, usize> = self.nodes.iter().map(|n| (n.id, 0)).collect();
        let mut adj: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for e in &self.edges {
            if in_deg.contains_key(&e.from) && in_deg.contains_key(&e.to) {
                *in_deg.entry(e.to).or_insert(0) += 1;
                adj.entry(e.from).or_default().push(e.to);
            }
        }
        let mut q: VecDeque<u32> = in_deg
            .iter()
            .filter_map(|(&id, &deg)| (deg == 0).then_some(id))
            .collect();
        let mut order = Vec::with_capacity(self.nodes.len());
        while let Some(id) = q.pop_front() {
            order.push(id);
            if let Some(nexts) = adj.get(&id) {
                for &nx in nexts {
                    if let Some(d) = in_deg.get_mut(&nx) {
                        *d -= 1;
                        if *d == 0 {
                            q.push_back(nx);
                        }
                    }
                }
            }
        }
        if order.len() != self.nodes.len() {
            return Err("PCG graph contains a cycle".to_string());
        }
        Ok(order)
    }

    /// Evaluate the entire PCG graph deterministically against `ctx`.
    pub fn evaluate(&self, ctx: &PcgContext) -> Result<PcgEvalResult, String> {
        let t0 = Instant::now();
        let order = self.topological_order()?;
        let node_map: BTreeMap<u32, &PcgNode> = self.nodes.iter().map(|n| (n.id, n)).collect();
        let mut outputs: BTreeMap<u32, Vec<PcgPoint>> = BTreeMap::new();
        let mut node_point_counts = BTreeMap::new();
        let mut spawned = Vec::new();

        for node_id in order {
            let node = node_map[&node_id];
            let mut slot0 = Vec::new();
            let mut slot1 = Vec::new();
            for e in self.edges.iter().filter(|e| e.to == node_id) {
                if let Some(pts) = outputs.get(&e.from) {
                    if e.to_slot == 0 {
                        slot0.extend(pts.iter().cloned());
                    } else {
                        slot1.extend(pts.iter().cloned());
                    }
                }
            }

            let out = match &node.kind {
                PcgNodeKind::SurfaceSampler { origin_xz, extent_xz, spacing, seed } => {
                    let sp = spacing.max(0.5);
                    let nx = ((extent_xz[0].max(sp) / sp).floor() as usize).min(128);
                    let nz = ((extent_xz[1].max(sp) / sp).floor() as usize).min(128);
                    let mut pts = Vec::with_capacity(nx * nz);
                    for iz in 0..=nz {
                        for ix in 0..=nx {
                            let x = origin_xz[0] + ix as f32 * sp;
                            let z = origin_xz[1] + iz as f32 * sp;
                            let (y, slope) = ctx.heightfield.sample_height_and_slope(x, z);
                            let pt_seed = hash_u64(
                                seed ^ self.seed
                                    ^ (ix as u64).wrapping_mul(73_856_093)
                                    ^ (iz as u64).wrapping_mul(19_349_663),
                            );
                            pts.push(PcgPoint {
                                position: [x, y, z],
                                steepness_deg: slope,
                                seed: pt_seed,
                                ..PcgPoint::default()
                            });
                        }
                    }
                    pts
                }
                PcgNodeKind::SplineSampler { spline_index, spacing, lateral_offset, align_to_tangent } => {
                    let mut pts = Vec::new();
                    let default_spline = PcgSpline {
                        name: "DefaultRoad".to_string(),
                        points: vec![[-24.0, 0.0, -6.0], [0.0, 0.0, 0.0], [24.0, 0.0, 8.0]],
                        half_width: 4.0,
                    };
                    let spline = ctx.splines.get(*spline_index).unwrap_or(&default_spline);
                    let sp = spacing.max(0.5);
                    for seg in spline.points.windows(2) {
                        let a = glam::Vec3::from_array(seg[0]);
                        let b = glam::Vec3::from_array(seg[1]);
                        let delta = b - a;
                        let len = delta.length();
                        if len < 1.0e-3 {
                            continue;
                        }
                        let dir = delta / len;
                        let right = glam::Vec3::new(-dir.z, 0.0, dir.x).try_normalize().unwrap_or(glam::Vec3::X);
                        let yaw = if *align_to_tangent { dir.x.atan2(dir.z) } else { 0.0 };
                        let steps = (len / sp).ceil().max(1.0) as usize;
                        for s in 0..steps {
                            let t = s as f32 / steps as f32;
                            let base = a + delta * t + right * *lateral_offset;
                            let (y, slope) = ctx.heightfield.sample_height_and_slope(base.x, base.z);
                            pts.push(PcgPoint {
                                position: [base.x, y, base.z],
                                rotation_yaw_rad: yaw,
                                steepness_deg: slope,
                                seed: hash_u64(self.seed ^ (s as u64 * 0x517c_c1b7)),
                                ..PcgPoint::default()
                            });
                        }
                    }
                    pts
                }
                PcgNodeKind::GridSampler { origin, counts, spacing } => {
                    let mut pts = Vec::new();
                    for iz in 0..counts[2].min(32) {
                        for iy in 0..counts[1].min(32) {
                            for ix in 0..counts[0].min(32) {
                                pts.push(PcgPoint {
                                    position: [
                                        origin[0] + ix as f32 * spacing[0],
                                        origin[1] + iy as f32 * spacing[1],
                                        origin[2] + iz as f32 * spacing[2],
                                    ],
                                    seed: hash_u64(self.seed ^ ((ix as u64) << 16) ^ ((iy as u64) << 8) ^ iz as u64),
                                    ..PcgPoint::default()
                                });
                            }
                        }
                    }
                    pts
                }
                PcgNodeKind::DensityNoise { frequency, octaves, seed, threshold } => {
                    slot0
                        .into_iter()
                        .filter_map(|mut p| {
                            let d = fbm_2d(p.position[0], p.position[2], *frequency, *octaves, seed ^ self.seed);
                            if d >= *threshold {
                                p.density = d;
                                Some(p)
                            } else {
                                None
                            }
                        })
                        .collect()
                }
                PcgNodeKind::SlopeHeightFilter { min_height, max_height, min_slope_deg, max_slope_deg } => {
                    slot0
                        .into_iter()
                        .filter(|p| {
                            p.position[1] >= *min_height
                                && p.position[1] <= *max_height
                                && p.steepness_deg >= *min_slope_deg
                                && p.steepness_deg <= *max_slope_deg
                        })
                        .collect()
                }
                PcgNodeKind::DistanceExclusion { min_distance } => {
                    let min_sq = min_distance * min_distance;
                    slot0
                        .into_iter()
                        .filter(|p| {
                            !slot1.iter().any(|ex| {
                                let dx = p.position[0] - ex.position[0];
                                let dz = p.position[2] - ex.position[2];
                                dx * dx + dz * dz < min_sq
                            })
                        })
                        .collect()
                }
                PcgNodeKind::TransformJitter { pos_jitter, yaw_range_deg, scale_min, scale_max, seed } => {
                    let smin = scale_min.max(0.1);
                    let smax = scale_max.max(smin);
                    slot0
                        .into_iter()
                        .map(|mut p| {
                            let h0 = p.seed ^ seed ^ self.seed;
                            let jx = (rand01(h0.wrapping_add(1)) * 2.0 - 1.0) * pos_jitter;
                            let jz = (rand01(h0.wrapping_add(2)) * 2.0 - 1.0) * pos_jitter;
                            let yaw = (rand01(h0.wrapping_add(3)) * yaw_range_deg).to_radians();
                            let sc = smin + rand01(h0.wrapping_add(4)) * (smax - smin);
                            p.position[0] += jx;
                            p.position[2] += jz;
                            let (y, slope) = ctx.heightfield.sample_height_and_slope(p.position[0], p.position[2]);
                            p.position[1] = y;
                            p.steepness_deg = slope;
                            p.rotation_yaw_rad += yaw;
                            p.scale = [p.scale[0] * sc, p.scale[1] * sc, p.scale[2] * sc];
                            p
                        })
                        .collect()
                }
                PcgNodeKind::BiomeClassifier { beach_max_h, forest_max_h, alpine_min_h, rock_min_slope_deg } => {
                    slot0
                        .into_iter()
                        .map(|mut p| {
                            p.biome = if p.steepness_deg >= *rock_min_slope_deg {
                                PcgBiome::Rock
                            } else if p.position[1] <= *beach_max_h {
                                PcgBiome::Beach
                            } else if p.position[1] >= *alpine_min_h {
                                PcgBiome::Alpine
                            } else if p.position[1] <= *forest_max_h {
                                PcgBiome::Forest
                            } else {
                                PcgBiome::Meadow
                            };
                            p
                        })
                        .collect()
                }
                PcgNodeKind::CityBlockGenerator {
                    origin_xz,
                    blocks_x,
                    blocks_z,
                    block_size,
                    road_width,
                    min_floors,
                    max_floors,
                    seed,
                } => {
                    let mut pts = Vec::new();
                    let stride = block_size.max(4.0) + road_width.max(2.0);
                    let fmin = (*min_floors).max(1);
                    let fmax = (*max_floors).max(fmin);
                    for bz in 0..(*blocks_z).min(16) {
                        for bx in 0..(*blocks_x).min(16) {
                            let block_cx = origin_xz[0] + bx as f32 * stride;
                            let block_cz = origin_xz[1] + bz as f32 * stride;
                            // 2x2 building parcels per city block
                            for pz in 0..2 {
                                for px in 0..2 {
                                    let idx_seed = hash_u64(
                                        seed ^ self.seed
                                            ^ ((bx as u64) << 24)
                                            ^ ((bz as u64) << 16)
                                            ^ ((px as u64) << 8)
                                            ^ pz as u64,
                                    );
                                    let sub = block_size * 0.25;
                                    let x = block_cx + (if px == 0 { -sub } else { sub });
                                    let z = block_cz + (if pz == 0 { -sub } else { sub });
                                    let floors = fmin + ((rand01(idx_seed) * (fmax - fmin + 1) as f32) as u32).min(fmax - fmin);
                                    let height = floors as f32 * 3.2;
                                    let footprint = (block_size * 0.36).max(2.0);
                                    pts.push(PcgPoint {
                                        position: [x, height * 0.5, z],
                                        rotation_yaw_rad: 0.0,
                                        scale: [footprint, height, footprint],
                                        bounds_half: [footprint * 0.5, height * 0.5, footprint * 0.5],
                                        density: 1.0,
                                        steepness_deg: 0.0,
                                        seed: idx_seed,
                                        biome: PcgBiome::Urban,
                                        asset_id: "pcg_city_building".to_string(),
                                    });
                                }
                            }
                        }
                    }
                    pts
                }
                PcgNodeKind::Union => {
                    slot0.extend(slot1);
                    slot0
                }
                PcgNodeKind::MeshSpawner { biome_filter, asset_id, uniform_scale } => {
                    let s = uniform_scale.max(0.05);
                    let mut out_pts = Vec::new();
                    for mut p in slot0 {
                        if biome_filter.is_some_and(|b| p.biome != b) {
                            continue;
                        }
                        p.asset_id = asset_id.clone();
                        p.scale = [p.scale[0] * s, p.scale[1] * s, p.scale[2] * s];
                        out_pts.push(p);
                    }
                    spawned.extend(out_pts.iter().cloned());
                    out_pts
                }
            };

            node_point_counts.insert(node_id, out.len());
            outputs.insert(node_id, out);
        }

        let mut det_hash = 0xcbf2_9ce4_8422_2325u64;
        for p in &spawned {
            det_hash ^= p.seed;
            det_hash = det_hash.wrapping_mul(0x0000_0100_0000_01b3);
            det_hash ^= p.position[0].to_bits() as u64;
            det_hash = det_hash.wrapping_mul(0x0000_0100_0000_01b3);
        }

        Ok(PcgEvalResult {
            spawned,
            node_point_counts,
            eval_ms: t0.elapsed().as_secs_f64() * 1000.0,
            deterministic_hash: det_hash,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_three_pcg_presets_evaluate_deterministically() {
        let ctx = PcgContext::default();
        for graph in [
            PcgGraph::preset_alpine_forest(42),
            PcgGraph::preset_spline_highway(42),
            PcgGraph::preset_city_district(42),
        ] {
            let r1 = graph.evaluate(&ctx).expect("preset should evaluate");
            let r2 = graph.evaluate(&ctx).expect("preset should re-evaluate");
            assert!(!r1.spawned.is_empty(), "{} must spawn points", graph.name);
            assert_eq!(r1.deterministic_hash, r2.deterministic_hash);
            assert_eq!(r1.spawned.len(), r2.spawned.len());
        }
    }

    #[test]
    fn distance_exclusion_clears_trees_from_highway_spline() {
        let ctx = PcgContext::default();
        let g = PcgGraph::preset_spline_highway(7);
        let res = g.evaluate(&ctx).unwrap();
        let trees: Vec<&PcgPoint> = res.spawned.iter().filter(|p| p.asset_id == "pcg_roadside_tree").collect();
        assert!(!trees.is_empty());
        // Highway passes through (0, 0, 0) with exclusion radius 6.0m
        for t in trees {
            let d = (t.position[0].powi(2) + t.position[2].powi(2)).sqrt();
            assert!(d >= 5.5, "tree spawned too close to highway origin: d={d}");
        }
    }

    #[test]
    fn cycle_detection_rejects_cyclic_graph() {
        let g = PcgGraph {
            name: "Cyclic".to_string(),
            seed: 1,
            nodes: vec![
                PcgNode { id: 1, name: "A".into(), kind: PcgNodeKind::Union, ui_pos: [0.0; 2] },
                PcgNode { id: 2, name: "B".into(), kind: PcgNodeKind::Union, ui_pos: [0.0; 2] },
            ],
            edges: vec![
                PcgEdge { from: 1, to: 2, to_slot: 0 },
                PcgEdge { from: 2, to: 1, to_slot: 0 },
            ],
        };
        assert!(g.evaluate(&PcgContext::default()).is_err());
    }
}
