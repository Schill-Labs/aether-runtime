//! True 3D multi-layer Recast-style voxel NavMesh generator (`Heightfield` ->
//! `CompactHeightfield` -> tiled `NavMesh3D`), dynamic obstacle carving with dirty-tile
//! `rayon` rebuilds, `OffMeshLink` ledges/drop-downs, 3D A* + 3D portal funnel string-pulling,
//! `PathFollower3D`, and 2D `NavMesh` slice interoperability.

use super::grid::NavPoint;
use super::mesh::NavMesh;
use glam::Vec3;
use rayon::prelude::*;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, BTreeMap, HashMap, VecDeque};

const INVALID_CON: u32 = u32::MAX;

#[derive(Clone, Debug)]
pub struct RecastConfig {
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    pub cell_size: f32,
    pub cell_height: f32,
    pub tile_size: usize,
    pub agent_radius: f32,
    pub agent_height: f32,
    pub agent_climb: f32,
    pub max_slope_deg: f32,
}

impl Default for RecastConfig {
    fn default() -> Self {
        Self {
            bounds_min: Vec3::new(-32.0, -4.0, -32.0),
            bounds_max: Vec3::new(32.0, 32.0, 32.0),
            cell_size: 0.4,
            cell_height: 0.2,
            tile_size: 32,
            agent_radius: 0.35,
            agent_height: 1.8,
            agent_climb: 0.45,
            max_slope_deg: 46.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SolidSpan {
    pub min_y: u16,
    pub max_y: u16,
    pub area: u8,
}

#[derive(Clone, Debug)]
pub struct Heightfield {
    pub width: usize,
    pub height: usize,
    pub origin: Vec3,
    pub cell_size: f32,
    pub cell_height: f32,
    pub columns: Vec<Vec<SolidSpan>>,
}

impl Heightfield {
    pub fn new(width: usize, height: usize, origin: Vec3, cell_size: f32, cell_height: f32) -> Self {
        Self {
            width: width.max(1),
            height: height.max(1),
            origin,
            cell_size: cell_size.max(0.05),
            cell_height: cell_height.max(0.02),
            columns: vec![Vec::new(); width.max(1) * height.max(1)],
        }
    }

    pub fn add_solid_span(&mut self, x: usize, z: usize, min_y: u16, max_y: u16, area: u8) {
        if x >= self.width || z >= self.height || min_y >= max_y {
            return;
        }
        let col = &mut self.columns[z * self.width + x];
        let mut new_span = SolidSpan { min_y, max_y, area };
        let mut idx = 0usize;
        while idx < col.len() {
            let cur = col[idx];
            if cur.min_y > new_span.max_y {
                break;
            }
            if cur.max_y < new_span.min_y {
                idx += 1;
                continue;
            }
            // Overlapping or touching span: merge.
            if cur.max_y == new_span.max_y {
                new_span.area = new_span.area.max(cur.area);
            } else if cur.max_y > new_span.max_y {
                new_span.area = cur.area;
            }
            new_span.min_y = new_span.min_y.min(cur.min_y);
            new_span.max_y = new_span.max_y.max(cur.max_y);
            col.remove(idx);
        }
        col.insert(idx, new_span);
    }

    /// Rasterize triangles using exact Sutherland-Hodgman XZ cell clipping so slanted ramps
    /// and thin stairs produce gap-free multi-layer solid spans.
    pub fn rasterize_triangles(&mut self, tris: &[[Vec3; 3]], walkable_cos: f32) {
        self.rasterize_areas(tris.iter().map(|&tri| (tri, 1)), walkable_cos);
    }

    fn rasterize_areas(
        &mut self,
        tris: impl IntoIterator<Item = ([Vec3; 3], u8)>,
        walkable_cos: f32,
    ) {
        let max_voxels_y = u16::MAX - 2;
        for (tri, walkable_area) in tris {
            let e1 = tri[1] - tri[0];
            let e2 = tri[2] - tri[0];
            let n = e1.cross(e2).normalize_or_zero();
            if n.length_squared() < 0.5 {
                continue;
            }
            let area = if n.y >= walkable_cos { walkable_area } else { 0u8 };

            let tmin = tri[0].min(tri[1]).min(tri[2]);
            let tmax = tri[0].max(tri[1]).max(tri[2]);
            let gx0 = ((tmin.x - self.origin.x) / self.cell_size).floor() as isize;
            let gz0 = ((tmin.z - self.origin.z) / self.cell_size).floor() as isize;
            let gx1 = ((tmax.x - self.origin.x) / self.cell_size).floor() as isize;
            let gz1 = ((tmax.z - self.origin.z) / self.cell_size).floor() as isize;

            let x_start = gx0.max(0) as usize;
            let z_start = gz0.max(0) as usize;
            let x_end = (gx1.min(self.width as isize - 1)).max(-1);
            let z_end = (gz1.min(self.height as isize - 1)).max(-1);
            if x_end < x_start as isize || z_end < z_start as isize {
                continue;
            }

            for gz in z_start..=(z_end as usize) {
                let cz0 = self.origin.z + gz as f32 * self.cell_size;
                let cz1 = cz0 + self.cell_size;
                for gx in x_start..=(x_end as usize) {
                    let cx0 = self.origin.x + gx as f32 * self.cell_size;
                    let cx1 = cx0 + self.cell_size;
                    if let Some((y_min, y_max)) = clip_tri_to_cell_y(tri, cx0, cx1, cz0, cz1) {
                        let vy0 = ((y_min - self.origin.y) / self.cell_height)
                            .floor()
                            .clamp(0.0, (max_voxels_y - 1) as f32) as u16;
                        let vy1 = (((y_max - self.origin.y) / self.cell_height).ceil() as u16)
                            .max(vy0 + 1)
                            .min(max_voxels_y);
                        self.add_solid_span(gx, gz, vy0, vy1, area);
                    }
                }
            }
        }
    }

    pub fn rasterize_aabb(&mut self, min: Vec3, max: Vec3, area: u8) {
        let max_voxels_y = u16::MAX - 2;
        let gx0 = ((min.x - self.origin.x) / self.cell_size).floor() as isize;
        let gz0 = ((min.z - self.origin.z) / self.cell_size).floor() as isize;
        let gx1 = ((max.x - self.origin.x) / self.cell_size).floor() as isize;
        let gz1 = ((max.z - self.origin.z) / self.cell_size).floor() as isize;

        let x_start = gx0.max(0) as usize;
        let z_start = gz0.max(0) as usize;
        let x_end = gx1.min(self.width as isize - 1);
        let z_end = gz1.min(self.height as isize - 1);
        if x_end < x_start as isize || z_end < z_start as isize {
            return;
        }
        let vy0 = ((min.y - self.origin.y) / self.cell_height)
            .floor()
            .clamp(0.0, (max_voxels_y - 1) as f32) as u16;
        let vy1 = (((max.y - self.origin.y) / self.cell_height).ceil() as u16)
            .max(vy0 + 1)
            .min(max_voxels_y);
        for gz in z_start..=(z_end as usize) {
            for gx in x_start..=(x_end as usize) {
                self.add_solid_span(gx, gz, vy0, vy1, area);
            }
        }
    }
}

fn clip_tri_to_cell_y(
    tri: [Vec3; 3],
    cx0: f32,
    cx1: f32,
    cz0: f32,
    cz1: f32,
) -> Option<(f32, f32)> {
    let mut poly = [Vec3::ZERO; 12];
    poly[0] = tri[0];
    poly[1] = tri[1];
    poly[2] = tri[2];
    let mut len = 3usize;

    let clip_axis = |poly: &mut [Vec3; 12], len: &mut usize, plane: usize, limit: f32, keep_ge: bool| {
        if *len == 0 {
            return;
        }
        let mut out = [Vec3::ZERO; 12];
        let mut out_len = 0usize;
        let inside = |v: Vec3| -> bool {
            let val = if plane == 0 { v.x } else { v.z };
            if keep_ge { val >= limit - 1e-6 } else { val <= limit + 1e-6 }
        };
        let intersect = |a: Vec3, b: Vec3| -> Vec3 {
            let va = if plane == 0 { a.x } else { a.z };
            let vb = if plane == 0 { b.x } else { b.z };
            let denom = vb - va;
            let t = if denom.abs() > 1e-8 {
                ((limit - va) / denom).clamp(0.0, 1.0)
            } else {
                0.5
            };
            a.lerp(b, t)
        };
        let mut prev = poly[*len - 1];
        let mut prev_in = inside(prev);
        for &cur in &poly[..*len] {
            let cur_in = inside(cur);
            if cur_in {
                if !prev_in && out_len < 12 {
                    out[out_len] = intersect(prev, cur);
                    out_len += 1;
                }
                if out_len < 12 {
                    out[out_len] = cur;
                    out_len += 1;
                }
            } else if prev_in && out_len < 12 {
                out[out_len] = intersect(prev, cur);
                out_len += 1;
            }
            prev = cur;
            prev_in = cur_in;
        }
        poly[..out_len].copy_from_slice(&out[..out_len]);
        *len = out_len;
    };

    clip_axis(&mut poly, &mut len, 0, cx0, true);
    clip_axis(&mut poly, &mut len, 0, cx1, false);
    clip_axis(&mut poly, &mut len, 2, cz0, true);
    clip_axis(&mut poly, &mut len, 2, cz1, false);
    if len == 0 {
        return None;
    }
    let mut y_min = poly[0].y;
    let mut y_max = poly[0].y;
    for &v in &poly[1..len] {
        y_min = y_min.min(v.y);
        y_max = y_max.max(v.y);
    }
    Some((y_min, y_max))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CompactCell {
    pub index: u32,
    pub count: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct CompactSpan {
    pub y: u16,
    pub height: u16,
    pub con: [u32; 4],
    pub region: u32,
    pub dist: u16,
    pub area: u8,
}

#[derive(Clone, Debug)]
pub struct CompactHeightfield {
    pub width: usize,
    pub height: usize,
    pub origin: Vec3,
    pub cell_size: f32,
    pub cell_height: f32,
    pub walkable_height: u16,
    pub walkable_climb: u16,
    pub cells: Vec<CompactCell>,
    pub spans: Vec<CompactSpan>,
    pub max_regions: u32,
}

impl CompactHeightfield {
    pub fn build(hf: &Heightfield, walkable_height: u16, walkable_climb: u16) -> Self {
        let w = hf.width;
        let h = hf.height;
        let mut cells = vec![CompactCell::default(); w * h];
        let mut spans = Vec::new();

        for z in 0..h {
            for x in 0..w {
                let col_idx = z * w + x;
                let col = &hf.columns[col_idx];
                let start = spans.len() as u32;
                let mut count = 0u16;
                for (si, s) in col.iter().enumerate() {
                    if s.area == 0 {
                        continue;
                    }
                    let bot = s.max_y;
                    let top = col.get(si + 1).map(|n| n.min_y).unwrap_or(u16::MAX);
                    let open_h = top.saturating_sub(bot);
                    if open_h >= walkable_height {
                        spans.push(CompactSpan {
                            y: bot,
                            height: open_h,
                            con: [INVALID_CON; 4],
                            region: 0,
                            dist: 0,
                            area: s.area,
                        });
                        count = count.saturating_add(1);
                    }
                }
                cells[col_idx] = CompactCell {
                    index: start,
                    count,
                };
            }
        }

        let mut chf = Self {
            width: w,
            height: h,
            origin: hf.origin,
            cell_size: hf.cell_size,
            cell_height: hf.cell_height,
            walkable_height,
            walkable_climb,
            cells,
            spans,
            max_regions: 0,
        };
        chf.connect_neighbors();
        chf
    }

    fn connect_neighbors(&mut self) {
        let dirs: [(isize, isize); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
        let w = self.width;
        let h = self.height;
        for z in 0..h {
            for x in 0..w {
                let cell = self.cells[z * w + x];
                for i in 0..usize::from(cell.count) {
                    let s_idx = cell.index as usize + i;
                    let s = self.spans[s_idx];
                    let s_top = s.y.saturating_add(s.height);
                    for (dir, &(dx, dz)) in dirs.iter().enumerate() {
                        let nx = x as isize + dx;
                        let nz = z as isize + dz;
                        if nx < 0 || nz < 0 || nx >= w as isize || nz >= h as isize {
                            continue;
                        }
                        let ncell = self.cells[nz as usize * w + nx as usize];
                        let mut best_idx = INVALID_CON;
                        let mut best_dy = i32::MAX;
                        for ni in 0..usize::from(ncell.count) {
                            let ns_idx = ncell.index as usize + ni;
                            let ns = self.spans[ns_idx];
                            let dy = (ns.y as i32 - s.y as i32).abs();
                            if dy > self.walkable_climb as i32 {
                                continue;
                            }
                            let ns_top = ns.y.saturating_add(ns.height);
                            let bot = s.y.max(ns.y);
                            let top = s_top.min(ns_top);
                            if top.saturating_sub(bot) >= self.walkable_height && dy < best_dy {
                                best_dy = dy;
                                best_idx = ns_idx as u32;
                            }
                        }
                        self.spans[s_idx].con[dir] = best_idx;
                    }
                }
            }
        }
    }

    /// Erode walkable spans within `radius_voxels` of boundaries/walls.
    pub fn erode_walkable_area(&mut self, radius_voxels: u16) {
        if self.spans.is_empty() || radius_voxels == 0 {
            return;
        }
        let n = self.spans.len();
        let mut dist = vec![u16::MAX; n];
        let mut queue = VecDeque::new();
        for (i, s) in self.spans.iter().enumerate() {
            if s.area == 0 || s.con.contains(&INVALID_CON) {
                dist[i] = 0;
                queue.push_back(i);
            }
        }
        while let Some(idx) = queue.pop_front() {
            let d = dist[idx];
            for &nb in &self.spans[idx].con {
                if nb != INVALID_CON {
                    let ni = nb as usize;
                    if dist[ni] > d.saturating_add(1) {
                        dist[ni] = d.saturating_add(1);
                        queue.push_back(ni);
                    }
                }
            }
        }
        for (i, s) in self.spans.iter_mut().enumerate() {
            s.dist = dist[i];
            if dist[i] < radius_voxels {
                s.area = 0;
            }
        }
    }

    /// Build watershed/BFS regions respecting 3D layer neighbor connectivity.
    pub fn build_regions(&mut self) {
        let mut region_id = 0u32;
        let mut queue = VecDeque::new();
        for i in 0..self.spans.len() {
            if self.spans[i].area == 0 || self.spans[i].region != 0 {
                continue;
            }
            region_id += 1;
            self.spans[i].region = region_id;
            queue.push_back(i);
            while let Some(cur) = queue.pop_front() {
                let cons = self.spans[cur].con;
                for nb in cons {
                    if nb != INVALID_CON {
                        let ni = nb as usize;
                        if self.spans[ni].area != 0 && self.spans[ni].region == 0 {
                            self.spans[ni].region = region_id;
                            queue.push_back(ni);
                        }
                    }
                }
            }
        }
        self.max_regions = region_id;
    }
}

#[derive(Clone, Debug)]
pub struct NavLink3D {
    pub target_poly: u32,
    pub portal_a: Vec3,
    pub portal_b: Vec3,
    pub off_mesh: bool,
    pub cost_scale: f32,
}

#[derive(Clone, Debug)]
pub struct NavPoly3D {
    pub id: u32,
    pub tile: (i32, i32),
    pub layer: u16,
    pub region: u32,
    pub area: u8,
    pub verts: Vec<Vec3>,
    pub center: Vec3,
    pub normal: Vec3,
    pub neighbors: Vec<NavLink3D>,
}

#[derive(Clone, Debug)]
pub struct NavTile3D {
    pub tile: (i32, i32),
    pub polys: Vec<NavPoly3D>,
}

#[derive(Clone, Debug)]
pub struct OffMeshLink {
    pub id: u64,
    pub start: Vec3,
    pub end: Vec3,
    pub radius: f32,
    pub bidirectional: bool,
    pub area: u8,
    pub tag: String,
}

#[derive(Clone, Copy, Debug)]
pub enum ObstacleShape3D {
    Aabb,
    Cylinder { center: Vec3, radius: f32, height: f32 },
}

#[derive(Clone, Debug)]
pub struct DynamicObstacle3D {
    pub id: u64,
    pub min: Vec3,
    pub max: Vec3,
    pub shape: ObstacleShape3D,
}

impl DynamicObstacle3D {
    pub fn aabb(id: u64, min: Vec3, max: Vec3) -> Self {
        Self {
            id,
            min,
            max,
            shape: ObstacleShape3D::Aabb,
        }
    }

    pub fn cylinder(id: u64, center: Vec3, radius: f32, height: f32) -> Self {
        Self {
            id,
            min: Vec3::new(center.x - radius, center.y, center.z - radius),
            max: Vec3::new(center.x + radius, center.y + height, center.z + radius),
            shape: ObstacleShape3D::Cylinder {
                center,
                radius,
                height,
            },
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct NavPath3D {
    pub waypoints: Vec<Vec3>,
    pub poly_ids: Vec<u32>,
    pub total_length: f32,
}

pub(super) struct PolyRoute {
    pub start: Vec3,
    pub end: Vec3,
    pub polys: Vec<u32>,
    pub links: Vec<(NavLink3D, Option<u64>)>,
}

#[derive(Clone, Debug)]
pub struct NavMesh3D {
    pub config: RecastConfig,
    pub tiles: Vec<NavTile3D>,
    pub polys: Vec<NavPoly3D>,
    pub off_mesh_links: Vec<OffMeshLink>,
    pub dynamic_obstacles: Vec<DynamicObstacle3D>,
    source_tris: Vec<[Vec3; 3]>,
    tiles_x: usize,
    tiles_z: usize,
    poly_index: HashMap<u32, usize>,
    link_ids: HashMap<(u32, usize), u64>,
    streamed_leap_distance: Option<f32>,
}

impl NavMesh3D {
    /// Build a multi-layer tiled 3D Recast NavMesh from raw triangle soup (`TriMeshCollider::triangles`).
    pub fn build(config: RecastConfig, triangles: &[[Vec3; 3]]) -> Self {
        let tile_world = (config.tile_size.max(4) as f32) * config.cell_size.max(0.05);
        let span_x = (config.bounds_max.x - config.bounds_min.x).max(tile_world);
        let span_z = (config.bounds_max.z - config.bounds_min.z).max(tile_world);
        let tiles_x = (span_x / tile_world).ceil().max(1.0) as usize;
        let tiles_z = (span_z / tile_world).ceil().max(1.0) as usize;

        let mut coords = Vec::with_capacity(tiles_x * tiles_z);
        for tz in 0..tiles_z {
            for tx in 0..tiles_x {
                coords.push((tx as i32, tz as i32));
            }
        }

        let built_tiles: Vec<NavTile3D> = if coords.len() >= 4 {
            coords
                .par_iter()
                .map(|&(tx, tz)| build_single_tile(&config, tx, tz, triangles, &[]))
                .collect()
        } else {
            coords
                .iter()
                .map(|&(tx, tz)| build_single_tile(&config, tx, tz, triangles, &[]))
                .collect()
        };

        let mut nav = Self {
            config,
            tiles: built_tiles,
            polys: Vec::new(),
            off_mesh_links: Vec::new(),
            dynamic_obstacles: Vec::new(),
            source_tris: triangles.to_vec(),
            tiles_x,
            tiles_z,
            poly_index: HashMap::new(),
            link_ids: HashMap::new(),
            streamed_leap_distance: None,
        };
        nav.rebuild_global_poly_graph();
        nav
    }

    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    pub fn poly_count(&self) -> usize {
        self.polys.len()
    }

    /// Add an explicit ledge/ladder/jump-pad `OffMeshLink` and re-stitch portals.
    pub fn add_off_mesh_link(&mut self, link: OffMeshLink) {
        self.off_mesh_links.push(link);
        self.attach_off_mesh_links();
    }

    /// Carve a dynamic obstacle and rebuild ONLY the affected dirty tiles (using `rayon` for >= 4 dirty tiles).
    /// Returns the number of rebuilt tiles.
    pub fn carve_obstacle(&mut self, obstacle: DynamicObstacle3D) -> usize {
        self.dynamic_obstacles.retain(|o| o.id != obstacle.id);
        let min = obstacle.min;
        let max = obstacle.max;
        self.dynamic_obstacles.push(obstacle);
        self.rebuild_dirty_aabb(min, max)
    }

    /// Remove a dynamic obstacle by ID and rebuild ONLY the affected dirty tiles.
    pub fn uncarve_obstacle(&mut self, obstacle_id: u64) -> usize {
        let Some(pos) = self.dynamic_obstacles.iter().position(|o| o.id == obstacle_id) else {
            return 0;
        };
        let removed = self.dynamic_obstacles.remove(pos);
        self.rebuild_dirty_aabb(removed.min, removed.max)
    }

    fn rebuild_dirty_aabb(&mut self, min: Vec3, max: Vec3) -> usize {
        let pad = self.config.agent_radius + self.config.cell_size * 2.0;
        let tile_world = (self.config.tile_size.max(4) as f32) * self.config.cell_size.max(0.05);
        let tx0 = (((min.x - pad - self.config.bounds_min.x) / tile_world).floor() as isize)
            .clamp(0, self.tiles_x as isize - 1) as usize;
        let tz0 = (((min.z - pad - self.config.bounds_min.z) / tile_world).floor() as isize)
            .clamp(0, self.tiles_z as isize - 1) as usize;
        let tx1 = (((max.x + pad - self.config.bounds_min.x) / tile_world).floor() as isize)
            .clamp(0, self.tiles_x as isize - 1) as usize;
        let tz1 = (((max.z + pad - self.config.bounds_min.z) / tile_world).floor() as isize)
            .clamp(0, self.tiles_z as isize - 1) as usize;

        let mut dirty_indices = Vec::new();
        for tz in tz0..=tz1 {
            for tx in tx0..=tx1 {
                dirty_indices.push(tz * self.tiles_x + tx);
            }
        }
        let rebuilt = dirty_indices.len();
        let cfg = &self.config;
        let tris = &self.source_tris;
        let obs = &self.dynamic_obstacles;

        if dirty_indices.len() >= 4 {
            let new_tiles: Vec<(usize, NavTile3D)> = dirty_indices
                .par_iter()
                .map(|&idx| {
                    let (tx, tz) = self.tiles[idx].tile;
                    (idx, build_single_tile(cfg, tx, tz, tris, obs))
                })
                .collect();
            for (idx, tile) in new_tiles {
                self.tiles[idx] = tile;
            }
        } else {
            for &idx in &dirty_indices {
                let (tx, tz) = self.tiles[idx].tile;
                self.tiles[idx] = build_single_tile(cfg, tx, tz, tris, obs);
            }
        }
        self.rebuild_global_poly_graph();
        rebuilt
    }

    pub(super) fn streamed(config: RecastConfig, leap_distance: f32) -> Self {
        Self {
            config,
            tiles: Vec::new(),
            polys: Vec::new(),
            off_mesh_links: Vec::new(),
            dynamic_obstacles: Vec::new(),
            source_tris: Vec::new(),
            tiles_x: 0,
            tiles_z: 0,
            poly_index: HashMap::new(),
            link_ids: HashMap::new(),
            streamed_leap_distance: Some(leap_distance),
        }
    }

    pub(super) fn set_streamed_tiles(&mut self, tiles: Vec<NavTile3D>, links: Vec<OffMeshLink>) {
        self.tiles = tiles;
        self.off_mesh_links = links;
        self.rebuild_global_poly_graph();
    }

    fn rebuild_global_poly_graph(&mut self) {
        self.polys.clear();
        self.poly_index.clear();
        let mut next_id = 1u32;

        for tile in &mut self.tiles {
            for p in &mut tile.polys {
                p.id = next_id;
                p.neighbors.clear();
                next_id += 1;
                let idx = self.polys.len();
                self.poly_index.insert(p.id, idx);
                self.polys.push(p.clone());
            }
        }

        // Stitch portals within tiles and across adjacent tile borders
        let climb_tol = if self.tiles_x == 0 {
            self.config.agent_climb + 1e-4
        } else {
            self.config.agent_climb + self.config.cell_height * 1.5
        };
        let edge_tol = self.config.cell_size * 0.65;
        let mut by_tile = BTreeMap::<_, Vec<usize>>::new();
        for (index, poly) in self.polys.iter().enumerate() {
            by_tile.entry(poly.tile).or_default().push(index);
        }
        for i in 0..self.polys.len() {
            let (x, z) = self.polys[i].tile;
            let mut adjacent = Vec::new();
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if let Some(indices) = by_tile.get(&(x.saturating_add(dx), z.saturating_add(dz))) {
                        adjacent.extend(indices.iter().copied().filter(|&j| j > i));
                    }
                }
            }
            adjacent.sort_unstable();
            adjacent.dedup();
            for j in adjacent {
                if (self.polys[i].center.y - self.polys[j].center.y).abs() > climb_tol * 4.0 {
                    // Quick reject only when vertical separation exceeds tile slope span
                    let min_yi = self.polys[i].verts.iter().map(|v| v.y).fold(f32::INFINITY, f32::min);
                    let max_yi = self.polys[i].verts.iter().map(|v| v.y).fold(f32::NEG_INFINITY, f32::max);
                    let min_yj = self.polys[j].verts.iter().map(|v| v.y).fold(f32::INFINITY, f32::min);
                    let max_yj = self.polys[j].verts.iter().map(|v| v.y).fold(f32::NEG_INFINITY, f32::max);
                    if min_yi > max_yj + climb_tol || min_yj > max_yi + climb_tol {
                        continue;
                    }
                }
                if let Some((pa, pb)) = shared_portal_3d(&self.polys[i].verts, &self.polys[j].verts, edge_tol, climb_tol) {
                    let id_i = self.polys[i].id;
                    let id_j = self.polys[j].id;
                    self.polys[i].neighbors.push(NavLink3D {
                        target_poly: id_j,
                        portal_a: pa,
                        portal_b: pb,
                        off_mesh: false,
                        cost_scale: 1.0,
                    });
                    self.polys[j].neighbors.push(NavLink3D {
                        target_poly: id_i,
                        portal_a: pb,
                        portal_b: pa,
                        off_mesh: false,
                        cost_scale: 1.0,
                    });
                }
            }
        }
        self.attach_off_mesh_links();
    }

    fn attach_off_mesh_links(&mut self) {
        self.link_ids.clear();
        // Remove previous off-mesh links before re-attaching
        for p in &mut self.polys {
            p.neighbors.retain(|l| !l.off_mesh);
        }
        let links = self.off_mesh_links.clone();
        for link in links {
            let ext = if self.streamed_leap_distance.is_some() {
                Vec3::new(link.radius, self.config.cell_height + 1e-4, link.radius)
            } else {
                Vec3::new(link.radius.max(0.8), 1.5, link.radius.max(0.8))
            };
            let Some((start_id, start_pt)) = self.nearest_poly(link.start, ext) else {
                continue;
            };
            let Some((end_id, end_pt)) = self.nearest_poly(link.end, ext) else {
                continue;
            };
            if start_id == end_id
                || (link.tag == "leap" && self.streamed_leap_distance.is_some_and(|limit| start_pt.distance(end_pt) > limit + 1e-4))
                || (link.tag == "drop" && self.streamed_leap_distance.is_some() && end_pt.y >= start_pt.y)
            {
                continue;
            }
            if let Some(&si) = self.poly_index.get(&start_id) {
                self.link_ids.insert((start_id, self.polys[si].neighbors.len()), link.id);
                self.polys[si].neighbors.push(NavLink3D {
                    target_poly: end_id,
                    portal_a: start_pt,
                    portal_b: end_pt,
                    off_mesh: true,
                    cost_scale: 1.15,
                });
            }
            if link.bidirectional {
                if let Some(&ei) = self.poly_index.get(&end_id) {
                    self.link_ids.insert((end_id, self.polys[ei].neighbors.len()), link.id);
                    self.polys[ei].neighbors.push(NavLink3D {
                        target_poly: start_id,
                        portal_a: end_pt,
                        portal_b: start_pt,
                        off_mesh: true,
                        cost_scale: 1.15,
                    });
                }
            }
        }
    }

    /// Vertical-layer-aware nearest polygon lookup.
    /// Guarantees multi-story queries pick the floor matching `pos.y` within `extents.y`.
    pub fn nearest_poly(&self, pos: Vec3, extents: Vec3) -> Option<(u32, Vec3)> {
        let mut best: Option<(f32, u32, Vec3)> = None;
        for p in &self.polys {
            let mut bmin = p.verts[0];
            let mut bmax = p.verts[0];
            for &v in &p.verts[1..] {
                bmin = bmin.min(v);
                bmax = bmax.max(v);
            }
            if pos.x + extents.x < bmin.x
                || pos.x - extents.x > bmax.x
                || pos.z + extents.z < bmin.z
                || pos.z - extents.z > bmax.z
                || pos.y + extents.y < bmin.y - 0.5
                || pos.y - extents.y > bmax.y + 0.5
            {
                continue;
            }
            let closest = closest_point_on_poly_3d(pos, &p.verts);
            let dx = closest.x - pos.x;
            let dz = closest.z - pos.z;
            let dy = (closest.y - pos.y).abs();
            if dx.abs() > extents.x || dz.abs() > extents.z || dy > extents.y {
                continue;
            }
            let score = dx * dx + dz * dz + (dy * 2.0) * (dy * 2.0);
            if best.is_none_or(|(bs, _, _)| score < bs) {
                best = Some((score, p.id, closest));
            }
        }
        best.map(|(_, id, pt)| (id, pt))
    }

    pub(super) fn poly_normal(&self, id: u32) -> Vec3 {
        self.polys[self.poly_index[&id]].normal
    }

    /// 3D A* pathfinding across multi-story floors, stairs, ramps, and off-mesh links,
    /// followed by 3D portal funnel string-pulling.
    pub fn find_path(&self, start: Vec3, goal: Vec3, extents: Vec3) -> Option<NavPath3D> {
        let route = self.trace_path(start, goal, extents, [1.0; 3])?;
        let waypoints = if route.links.is_empty() {
            vec![route.start, route.end]
        } else {
            let links: Vec<_> = route.links.into_iter().map(|(link, _)| link).collect();
            self.string_pull_3d(route.start, route.end, &route.polys, &links)
        };
        let total_length = waypoints.windows(2).map(|w| w[0].distance(w[1])).sum();
        Some(NavPath3D { waypoints, poly_ids: route.polys, total_length })
    }

    pub(super) fn trace_path(
        &self,
        start: Vec3,
        goal: Vec3,
        extents: Vec3,
        area_costs: [f32; 3],
    ) -> Option<PolyRoute> {
        let (start_id, start_pt) = self.nearest_poly(start, extents)?;
        let (goal_id, goal_pt) = self.nearest_poly(goal, extents)?;

        #[derive(Copy, Clone, PartialEq)]
        struct Node {
            f: f32,
            id: u32,
        }
        impl Eq for Node {}
        impl Ord for Node {
            fn cmp(&self, other: &Self) -> Ordering {
                other.f.total_cmp(&self.f).then_with(|| other.id.cmp(&self.id))
            }
        }
        impl PartialOrd for Node {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }

        let mut g_score: HashMap<u32, f32> = HashMap::new();
        let mut came_from: HashMap<u32, (u32, usize)> = HashMap::new();
        let mut open = BinaryHeap::new();

        g_score.insert(start_id, 0.0);
        let heuristic = |center: Vec3| {
            if self.off_mesh_links.is_empty() { center.distance(self.polys[self.poly_index[&goal_id]].center) } else { 0.0 }
        };
        let h0 = heuristic(self.polys[*self.poly_index.get(&start_id)?].center);
        open.push(Node { f: h0, id: start_id });

        let mut found = false;
        while let Some(Node { id: cur, .. }) = open.pop() {
            if cur == goal_id {
                found = true;
                break;
            }
            let cur_g = g_score.get(&cur).copied().unwrap_or(f32::INFINITY);
            let cur_poly = &self.polys[*self.poly_index.get(&cur)?];
            for (index, link) in cur_poly.neighbors.iter().enumerate() {
                let mid = 0.5 * (link.portal_a + link.portal_b);
                let next = &self.polys[*self.poly_index.get(&link.target_poly)?];
                let here_cost = area_costs.get(usize::from(cur_poly.area)).copied().unwrap_or(1.0);
                let there_cost = area_costs.get(usize::from(next.area)).copied().unwrap_or(1.0);
                let step_cost = if link.off_mesh {
                    link.portal_a.distance(link.portal_b) * link.cost_scale
                } else {
                    (cur_poly.center.distance(mid) * here_cost
                        + mid.distance(next.center) * there_cost)
                        * link.cost_scale
                };
                let tent_g = cur_g + step_cost.max(1e-4);
                if tent_g < g_score.get(&link.target_poly).copied().unwrap_or(f32::INFINITY) {
                    g_score.insert(link.target_poly, tent_g);
                    came_from.insert(link.target_poly, (cur, index));
                    let h = heuristic(next.center);
                    open.push(Node {
                        f: tent_g + h,
                        id: link.target_poly,
                    });
                }
            }
        }
        if !found {
            return None;
        }

        let mut poly_ids = vec![goal_id];
        let mut links = Vec::new();
        let mut c = goal_id;
        while let Some(&(prev, index)) = came_from.get(&c) {
            let link = self.polys[*self.poly_index.get(&prev)?].neighbors[index].clone();
            links.push((link, self.link_ids.get(&(prev, index)).copied()));
            poly_ids.push(prev);
            c = prev;
        }
        poly_ids.reverse();
        links.reverse();

        Some(PolyRoute { start: start_pt, end: goal_pt, polys: poly_ids, links })
    }

    fn string_pull_3d(
        &self,
        start_pt: Vec3,
        goal_pt: Vec3,
        _poly_ids: &[u32],
        links: &[NavLink3D],
    ) -> Vec<Vec3> {
        let mut out = vec![start_pt];
        let mut seg_start = start_pt;
        let mut seg_portals: Vec<(Vec3, Vec3)> = Vec::new();

        let flush_funnel = |seg_from: Vec3, seg_to: Vec3, portals: &[(Vec3, Vec3)], out: &mut Vec<Vec3>| {
            if portals.is_empty() {
                if out.last().is_none_or(|p| p.distance(seg_to) > 1e-3) {
                    out.push(seg_to);
                }
                return;
            }
            // Orient each portal (left, right) consistently relative to path direction
            let mut oriented: Vec<(Vec3, Vec3)> = Vec::with_capacity(portals.len() + 1);
            let mut prev_mid = seg_from;
            for &(pa, pb) in portals {
                let mid = 0.5 * (pa + pb);
                let dir = mid - prev_mid;
                // In XZ, cross(dir, pa - prev_mid) > 0 => pa is on right in Y-down, or check tri_area_xz
                if tri_area_xz(prev_mid, pa, pb) >= 0.0 {
                    oriented.push((pa, pb));
                } else {
                    oriented.push((pb, pa));
                }
                let _ = dir;
                prev_mid = mid;
            }
            oriented.push((seg_to, seg_to));

            let mut apex = seg_from;
            let mut left = seg_from;
            let mut right = seg_from;
            let mut left_idx = 0usize;
            let mut right_idx = 0usize;
            let mut i = 0usize;

            while i < oriented.len() {
                let (p_left, p_right) = oriented[i];
                if tri_area_xz(apex, right, p_right) <= 0.0 {
                    if xz_eq(apex, right) || tri_area_xz(apex, left, p_right) > 0.0 {
                        right = p_right;
                        right_idx = i;
                    } else {
                        if out.last().is_none_or(|p| p.distance(left) > 1e-3) {
                            out.push(left);
                        }
                        apex = left;
                        i = left_idx;
                        left = apex;
                        right = apex;
                        left_idx = i;
                        right_idx = i;
                        i += 1;
                        continue;
                    }
                }
                if tri_area_xz(apex, left, p_left) >= 0.0 {
                    if xz_eq(apex, left) || tri_area_xz(apex, right, p_left) < 0.0 {
                        left = p_left;
                        left_idx = i;
                    } else {
                        if out.last().is_none_or(|p| p.distance(right) > 1e-3) {
                            out.push(right);
                        }
                        apex = right;
                        i = right_idx;
                        left = apex;
                        right = apex;
                        left_idx = i;
                        right_idx = i;
                        i += 1;
                        continue;
                    }
                }
                i += 1;
            }
            if out.last().is_none_or(|p| p.distance(seg_to) > 1e-3) {
                out.push(seg_to);
            }
        };

        for link in links {
            if link.off_mesh {
                flush_funnel(seg_start, link.portal_a, &seg_portals, &mut out);
                seg_portals.clear();
                if out.last().is_none_or(|p| p.distance(link.portal_b) > 1e-3) {
                    out.push(link.portal_b);
                }
                seg_start = link.portal_b;
            } else {
                seg_portals.push((link.portal_a, link.portal_b));
            }
        }
        flush_funnel(seg_start, goal_pt, &seg_portals, &mut out);
        out
    }

    /// Project a horizontal elevation band `[min_y, max_y]` into a 2D `NavMesh` slice
    /// for backwards compatibility with existing 2D consumers.
    pub fn to_2d_slice(&self, min_y: f32, max_y: f32) -> NavMesh {
        let mut nm = NavMesh::new();
        let mut id_map: HashMap<u32, i32> = HashMap::new();
        for p in &self.polys {
            if p.center.y >= min_y && p.center.y <= max_y {
                let verts: Vec<NavPoint> = p.verts.iter().map(|v| NavPoint::new(v.x, v.z)).collect();
                let id2 = nm.add_convex(verts, Vec::new());
                id_map.insert(p.id, id2);
            }
        }
        for p in &self.polys {
            if let Some(&id_a) = id_map.get(&p.id) {
                for l in &p.neighbors {
                    if let Some(&id_b) = id_map.get(&l.target_poly) {
                        nm.link(id_a, id_b);
                    }
                }
            }
        }
        nm
    }
}

fn build_single_tile(
    config: &RecastConfig,
    tx: i32,
    tz: i32,
    triangles: &[[Vec3; 3]],
    obstacles: &[DynamicObstacle3D],
) -> NavTile3D {
    bake_area_tile(config, (tx, tz), triangles.iter().map(|&tri| (tri, 1)), obstacles, false)
}

pub(super) fn bake_area_tile(
    config: &RecastConfig,
    (tx, tz): (i32, i32),
    triangles: impl IntoIterator<Item = ([Vec3; 3], u8)>,
    obstacles: &[DynamicObstacle3D],
    conservative_clearance: bool,
) -> NavTile3D {
    let cs = config.cell_size.max(0.05);
    let ch = config.cell_height.max(0.02);
    let ts = config.tile_size.max(4);
    let tile_world = ts as f32 * cs;
    let radius_cells = (config.agent_radius / cs).ceil() as usize;
    let border = if conservative_clearance {
        radius_cells + 1
    } else {
        radius_cells.clamp(1, 4)
    };

    let tile_min_x = config.bounds_min.x + tx as f32 * tile_world;
    let tile_min_z = config.bounds_min.z + tz as f32 * tile_world;
    let tile_max_x = tile_min_x + tile_world;
    let tile_max_z = tile_min_z + tile_world;

    let origin = Vec3::new(
        tile_min_x - border as f32 * cs,
        config.bounds_min.y,
        tile_min_z - border as f32 * cs,
    );
    let width = ts + border * 2;
    let height = ts + border * 2;
    let max_x = origin.x + width as f32 * cs;
    let max_z = origin.z + height as f32 * cs;

    let mut hf = Heightfield::new(width, height, origin, cs, ch);
    let walkable_cos = config.max_slope_deg.to_radians().cos();

    // Filter triangles overlapping this tile's padded XZ footprint
    let mut local_tris = Vec::new();
    for (tri, area) in triangles {
        let tmin = tri[0].min(tri[1]).min(tri[2]);
        let tmax = tri[0].max(tri[1]).max(tri[2]);
        if tmax.x >= origin.x && tmin.x <= max_x && tmax.z >= origin.z && tmin.z <= max_z {
            local_tris.push((tri, area));
        }
    }
    hf.rasterize_areas(local_tris, walkable_cos);
    for span in hf.columns.iter_mut().flatten() {
        if span.area == 3 {
            span.area = 0;
        }
    }

    // Rasterize dynamic obstacles overlapping this tile
    for obs in obstacles {
        if obs.max.x < origin.x || obs.min.x > max_x || obs.max.z < origin.z || obs.min.z > max_z {
            continue;
        }
        match obs.shape {
            ObstacleShape3D::Aabb => hf.rasterize_aabb(obs.min, obs.max, 0),
            ObstacleShape3D::Cylinder {
                center,
                radius,
                height: cyl_h,
            } => {
                let gx0 = ((center.x - radius - origin.x) / cs).floor().max(0.0) as usize;
                let gz0 = ((center.z - radius - origin.z) / cs).floor().max(0.0) as usize;
                let gx1 = (((center.x + radius - origin.x) / cs).floor() as usize).min(width - 1);
                let gz1 = (((center.z + radius - origin.z) / cs).floor() as usize).min(height - 1);
                let vy0 = ((center.y - origin.y) / ch).floor().max(0.0) as u16;
                let vy1 = (((center.y + cyl_h - origin.y) / ch).ceil() as u16).max(vy0 + 1);
                let r2 = radius * radius;
                for gz in gz0..=gz1 {
                    let cz = origin.z + (gz as f32 + 0.5) * cs;
                    for gx in gx0..=gx1 {
                        let cx = origin.x + (gx as f32 + 0.5) * cs;
                        let dx = cx - center.x;
                        let dz = cz - center.z;
                        if dx * dx + dz * dz <= r2 {
                            hf.add_solid_span(gx, gz, vy0, vy1, 0);
                        }
                    }
                }
            }
        }
    }

    let walk_h = (config.agent_height / ch).ceil().max(1.0) as u16;
    let min_climb = if conservative_clearance { 0.0 } else { 1.0 };
    let walk_c = (config.agent_climb / ch).floor().max(min_climb) as u16;
    let mut chf = CompactHeightfield::build(&hf, walk_h, walk_c);
    let erode_r = if conservative_clearance {
        radius_cells as u16
    } else {
        (config.agent_radius / cs).floor() as u16
    };
    chf.erode_walkable_area(erode_r);
    chf.build_regions();

    // Extract multi-layer planar convex quads inside the interior `[border .. border + ts]`
    let polys = extract_tile_polys(
        &chf,
        (tx, tz),
        border,
        border + ts,
        tile_min_x,
        tile_min_z,
        tile_max_x,
        tile_max_z,
        walk_c,
    );

    NavTile3D {
        tile: (tx, tz),
        polys,
    }
}

#[allow(clippy::too_many_arguments)]
fn extract_tile_polys(
    chf: &CompactHeightfield,
    tile: (i32, i32),
    min_c: usize,
    max_c: usize,
    _tile_min_x: f32,
    _tile_min_z: f32,
    _tile_max_x: f32,
    _tile_max_z: f32,
    walk_climb: u16,
) -> Vec<NavPoly3D> {
    let mut used = vec![false; chf.spans.len()];
    let mut polys = Vec::new();
    let cs = chf.cell_size;
    let ch = chf.cell_height;
    let climb_world = walk_climb as f32 * ch;

    for z in min_c..max_c {
        for x in min_c..max_c {
            let cell = chf.cells[z * chf.width + x];
            for si in 0..usize::from(cell.count) {
                let start_idx = cell.index as usize + si;
                let s0 = chf.spans[start_idx];
                if s0.area == 0 || used[start_idx] {
                    continue;
                }

                // Greedy rectangular span merge following 3D neighbor links within planar tolerance
                let mut x1 = x;
                let mut row_spans = vec![start_idx];
                let mut prev_idx = start_idx;
                while x1 + 1 < max_c {
                    let nb = chf.spans[prev_idx].con[0]; // +X
                    if nb == INVALID_CON {
                        break;
                    }
                    let ni = nb as usize;
                    let ns = chf.spans[ni];
                    if ns.area != s0.area || used[ni] || ns.region != s0.region {
                        break;
                    }
                    let step_dy = (ns.y as i32 - chf.spans[prev_idx].y as i32).abs();
                    if step_dy > walk_climb as i32 {
                        break;
                    }
                    let prev_total_dy = (chf.spans[prev_idx].y as i32 - s0.y as i32).abs();
                    let next_total_dy = (ns.y as i32 - s0.y as i32).abs();
                    if prev_total_dy == 0 && step_dy > 0 && x1 > x {
                        break;
                    }
                    if next_total_dy > (walk_climb as i32 * 2).max(2) {
                        break;
                    }
                    row_spans.push(ni);
                    prev_idx = ni;
                    x1 += 1;
                }

                let mut rows: Vec<Vec<usize>> = vec![row_spans];
                let mut z1 = z;
                while z1 + 1 < max_c {
                    let last_row = rows.last().unwrap();
                    let mut next_row: Vec<usize> = Vec::with_capacity(last_row.len());
                    let mut ok = true;
                    for (col_k, &above_idx) in last_row.iter().enumerate() {
                        let nb = chf.spans[above_idx].con[1]; // +Z
                        if nb == INVALID_CON {
                            ok = false;
                            break;
                        }
                        let ni = nb as usize;
                        let ns = chf.spans[ni];
                        if ns.area != s0.area || used[ni] || ns.region != s0.region {
                            ok = false;
                            break;
                        }
                        if col_k > 0 {
                            let left_nb = chf.spans[next_row[col_k - 1]].con[0];
                            if left_nb as usize != ni {
                                ok = false;
                                break;
                            }
                        }
                        next_row.push(ni);
                    }
                    if !ok {
                        break;
                    }
                    // Check planarity of combined quad corners so steep stairs split into connected steps/ramps
                    let y00 = chf.spans[rows[0][0]].y as f32 * ch;
                    let y10 = chf.spans[*rows[0].last().unwrap()].y as f32 * ch;
                    let y01 = chf.spans[next_row[0]].y as f32 * ch;
                    let y11 = chf.spans[*next_row.last().unwrap()].y as f32 * ch;
                    let pred_y11 = y10 + y01 - y00;
                    if (y11 - pred_y11).abs() > (climb_world * 0.8 + ch).max(ch * 1.5) {
                        break;
                    }
                    rows.push(next_row);
                    z1 += 1;
                }

                for r in &rows {
                    for &sidx in r {
                        used[sidx] = true;
                    }
                }

                let wx0 = chf.origin.x + x as f32 * cs;
                let wx1 = chf.origin.x + (x1 as f32 + 1.0) * cs;
                let wz0 = chf.origin.z + z as f32 * cs;
                let wz1 = chf.origin.z + (z1 as f32 + 1.0) * cs;

                let y00 = chf.origin.y + chf.spans[rows[0][0]].y as f32 * ch;
                let y10 = chf.origin.y + chf.spans[*rows[0].last().unwrap()].y as f32 * ch;
                let y11 = chf.origin.y + chf.spans[*rows.last().unwrap().last().unwrap()].y as f32 * ch;
                let y01 = chf.origin.y + chf.spans[rows.last().unwrap()[0]].y as f32 * ch;

                let verts = vec![
                    Vec3::new(wx0, y00, wz0),
                    Vec3::new(wx1, y10, wz0),
                    Vec3::new(wx1, y11, wz1),
                    Vec3::new(wx0, y01, wz1),
                ];
                let center = 0.25 * (verts[0] + verts[1] + verts[2] + verts[3]);
                let mut normal = (verts[2] - verts[0]).cross(verts[1] - verts[0]).normalize_or_zero();
                if normal.y < 0.0 {
                    normal = -normal;
                }
                if normal.length_squared() < 0.5 {
                    normal = Vec3::Y;
                }

                polys.push(NavPoly3D {
                    id: 0,
                    tile,
                    layer: 0,
                    region: s0.region,
                    area: s0.area,
                    verts,
                    center,
                    normal,
                    neighbors: Vec::new(),
                });
            }
        }
    }
    polys
}

fn shared_portal_3d(
    a: &[Vec3],
    b: &[Vec3],
    edge_tol: f32,
    climb_tol: f32,
) -> Option<(Vec3, Vec3)> {
    let mut best: Option<(f32, Vec3, Vec3)> = None;
    for i in 0..a.len() {
        let a0 = a[i];
        let a1 = a[(i + 1) % a.len()];
        for j in 0..b.len() {
            let b0 = b[j];
            let b1 = b[(j + 1) % b.len()];

            // Check collinear / overlapping edges in X or Z (axis-aligned tile/rectilinear quads)
            let a_dx = (a1.x - a0.x).abs();
            let a_dz = (a1.z - a0.z).abs();
            let b_dx = (b1.x - b0.x).abs();
            let b_dz = (b1.z - b0.z).abs();

            if a_dz < 1e-3 && b_dz < 1e-3 && (a0.z - b0.z).abs() <= edge_tol {
                let min_x = a0.x.min(a1.x).max(b0.x.min(b1.x));
                let max_x = a0.x.max(a1.x).min(b0.x.max(b1.x));
                let overlap = max_x - min_x;
                if overlap > 0.05 {
                    let ya0 = interp_edge_y_x(a0, a1, min_x);
                    let yb0 = interp_edge_y_x(b0, b1, min_x);
                    let ya1 = interp_edge_y_x(a0, a1, max_x);
                    let yb1 = interp_edge_y_x(b0, b1, max_x);
                    if (ya0 - yb0).abs() <= climb_tol && (ya1 - yb1).abs() <= climb_tol {
                        let p0 = Vec3::new(min_x, 0.5 * (ya0 + yb0), 0.5 * (a0.z + b0.z));
                        let p1 = Vec3::new(max_x, 0.5 * (ya1 + yb1), 0.5 * (a0.z + b0.z));
                        if best.is_none_or(|(bo, _, _)| overlap > bo) {
                            best = Some((overlap, p0, p1));
                        }
                    }
                }
            } else if a_dx < 1e-3 && b_dx < 1e-3 && (a0.x - b0.x).abs() <= edge_tol {
                let min_z = a0.z.min(a1.z).max(b0.z.min(b1.z));
                let max_z = a0.z.max(a1.z).min(b0.z.max(b1.z));
                let overlap = max_z - min_z;
                if overlap > 0.05 {
                    let ya0 = interp_edge_y_z(a0, a1, min_z);
                    let yb0 = interp_edge_y_z(b0, b1, min_z);
                    let ya1 = interp_edge_y_z(a0, a1, max_z);
                    let yb1 = interp_edge_y_z(b0, b1, max_z);
                    if (ya0 - yb0).abs() <= climb_tol && (ya1 - yb1).abs() <= climb_tol {
                        let p0 = Vec3::new(0.5 * (a0.x + b0.x), 0.5 * (ya0 + yb0), min_z);
                        let p1 = Vec3::new(0.5 * (a0.x + b0.x), 0.5 * (ya1 + yb1), max_z);
                        if best.is_none_or(|(bo, _, _)| overlap > bo) {
                            best = Some((overlap, p0, p1));
                        }
                    }
                }
            }
        }
    }
    best.map(|(_, p0, p1)| (p0, p1))
}

fn interp_edge_y_x(p0: Vec3, p1: Vec3, x: f32) -> f32 {
    let dx = p1.x - p0.x;
    if dx.abs() < 1e-5 {
        0.5 * (p0.y + p1.y)
    } else {
        let t = ((x - p0.x) / dx).clamp(0.0, 1.0);
        p0.y + (p1.y - p0.y) * t
    }
}

fn interp_edge_y_z(p0: Vec3, p1: Vec3, z: f32) -> f32 {
    let dz = p1.z - p0.z;
    if dz.abs() < 1e-5 {
        0.5 * (p0.y + p1.y)
    } else {
        let t = ((z - p0.z) / dz).clamp(0.0, 1.0);
        p0.y + (p1.y - p0.y) * t
    }
}

fn closest_point_on_poly_3d(pos: Vec3, verts: &[Vec3]) -> Vec3 {
    if verts.len() < 3 {
        return verts.first().copied().unwrap_or(pos);
    }
    // Axis-aligned quad fast path (typical Recast3D output) + general triangle fan
    let mut best = verts[0];
    let mut best_d2 = f32::INFINITY;
    for i in 1..(verts.len() - 1) {
        let a = verts[0];
        let b = verts[i];
        let c = verts[i + 1];
        // Project in XZ first for floor-layer snapping
        let cp = closest_point_in_tri_xz(pos, a, b, c);
        let d2 = (cp.x - pos.x).powi(2) + (cp.z - pos.z).powi(2) + (cp.y - pos.y).powi(2);
        if d2 < best_d2 {
            best_d2 = d2;
            best = cp;
        }
    }
    best
}

fn closest_point_in_tri_xz(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let v0 = (c.x - a.x, c.z - a.z);
    let v1 = (b.x - a.x, b.z - a.z);
    let v2 = (p.x - a.x, p.z - a.z);
    let dot00 = v0.0 * v0.0 + v0.1 * v0.1;
    let dot01 = v0.0 * v1.0 + v0.1 * v1.1;
    let dot02 = v0.0 * v2.0 + v0.1 * v2.1;
    let dot11 = v1.0 * v1.0 + v1.1 * v1.1;
    let dot12 = v1.0 * v2.0 + v1.1 * v2.1;
    let denom = dot00 * dot11 - dot01 * dot01;
    if denom.abs() > 1e-8 {
        let u = (dot11 * dot02 - dot01 * dot12) / denom;
        let v = (dot00 * dot12 - dot01 * dot02) / denom;
        if u >= -1e-4 && v >= -1e-4 && u + v <= 1.0 + 1e-4 {
            let uc = u.clamp(0.0, 1.0);
            let vc = v.clamp(0.0, 1.0 - uc);
            return a + (c - a) * uc + (b - a) * vc;
        }
    }
    // Clamp to triangle edges in XZ
    let mut best = a;
    let mut best_d2 = f32::INFINITY;
    for (ea, eb) in [(a, b), (b, c), (c, a)] {
        let ex = eb.x - ea.x;
        let ez = eb.z - ea.z;
        let len2 = ex * ex + ez * ez;
        let t = if len2 > 1e-8 {
            (((p.x - ea.x) * ex + (p.z - ea.z) * ez) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let cand = ea.lerp(eb, t);
        let d2 = (cand.x - p.x).powi(2) + (cand.z - p.z).powi(2);
        if d2 < best_d2 {
            best_d2 = d2;
            best = cand;
        }
    }
    best
}

fn tri_area_xz(a: Vec3, b: Vec3, c: Vec3) -> f32 {
    (b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x)
}

fn xz_eq(a: Vec3, b: Vec3) -> bool {
    (a.x - b.x).hypot(a.z - b.z) < 1e-5
}

// ============================================================================
// PathFollower3D
// ============================================================================

#[derive(Clone, Debug)]
struct Follow3D {
    waypoints: Vec<Vec3>,
    idx: usize,
    speed: f32,
    stuck_t: f32,
    last_pos: Option<Vec3>,
}

#[derive(Clone, Debug, Default)]
pub struct PathFollower3D {
    jobs: HashMap<i32, Follow3D>,
    arrived_total: u32,
    stuck_total: u32,
}

impl PathFollower3D {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn follow(&mut self, entity_id: i32, path: NavPath3D, speed: f32) {
        if path.waypoints.is_empty() {
            self.jobs.remove(&entity_id);
            return;
        }
        self.jobs.insert(
            entity_id,
            Follow3D {
                waypoints: path.waypoints,
                idx: 0,
                speed: speed.max(0.1),
                stuck_t: 0.0,
                last_pos: None,
            },
        );
    }

    pub fn clear(&mut self) {
        self.jobs.clear();
        self.arrived_total = 0;
        self.stuck_total = 0;
    }

    pub fn active(&self) -> usize {
        self.jobs.len()
    }

    pub fn following(&self, entity_id: i32) -> bool {
        self.jobs.contains_key(&entity_id)
    }

    pub fn stats(&self) -> (usize, u32, u32) {
        (self.jobs.len(), self.arrived_total, self.stuck_total)
    }

    pub fn tick(&mut self, dt: f32, positions: &HashMap<i32, Vec3>) -> Vec<(i32, Vec3)> {
        let mut updates = Vec::new();
        let mut finished = Vec::new();
        for (&id, f) in &mut self.jobs {
            let Some(&cur) = positions.get(&id) else {
                continue;
            };
            while f.idx < f.waypoints.len() && cur.distance(f.waypoints[f.idx]) < 0.35 {
                f.idx += 1;
            }
            if f.idx >= f.waypoints.len() {
                self.arrived_total += 1;
                finished.push(id);
                continue;
            }
            let target = f.waypoints[f.idx];
            let delta = target - cur;
            let dist = delta.length().max(1e-5);
            let step = dist.min(f.speed * dt.max(0.0));
            let next_pos = cur + (delta / dist) * step;

            if let Some(prev) = f.last_pos {
                if cur.distance(prev) < 1e-4 {
                    f.stuck_t += dt;
                    if f.stuck_t > 1.0 {
                        self.stuck_total += 1;
                        finished.push(id);
                        continue;
                    }
                } else {
                    f.stuck_t = 0.0;
                }
            }
            f.last_pos = Some(cur);
            updates.push((id, next_pos));
        }
        for id in finished {
            self.jobs.remove(&id);
        }
        updates
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad_tris(min: Vec3, max: Vec3, y: f32) -> [[Vec3; 3]; 2] {
        [
            [
                Vec3::new(min.x, y, min.z),
                Vec3::new(max.x, y, max.z),
                Vec3::new(max.x, y, min.z),
            ],
            [
                Vec3::new(min.x, y, min.z),
                Vec3::new(min.x, y, max.z),
                Vec3::new(max.x, y, max.z),
            ],
        ]
    }

    #[test]
    fn recast3d_multi_story_with_ramp_and_stairs_paths_across_layers() {
        let mut tris = Vec::new();
        // Ground floor: [-8..8, -8..8] at y = 0.0
        tris.extend_from_slice(&quad_tris(Vec3::new(-8.0, 0.0, -8.0), Vec3::new(8.0, 0.0, 8.0), 0.0));
        // Second floor: [-8..8, -8..8] at y = 3.2 with stairwell opening at x in [2..6], z in [-2..2]
        tris.extend_from_slice(&quad_tris(Vec3::new(-8.0, 0.0, -8.0), Vec3::new(2.0, 0.0, 8.0), 3.2));
        tris.extend_from_slice(&quad_tris(Vec3::new(2.0, 0.0, 2.0), Vec3::new(8.0, 0.0, 8.0), 3.2));
        tris.extend_from_slice(&quad_tris(Vec3::new(2.0, 0.0, -8.0), Vec3::new(8.0, 0.0, -2.0), 3.2));
        tris.extend_from_slice(&quad_tris(Vec3::new(6.0, 0.0, -2.0), Vec3::new(8.0, 0.0, 2.0), 3.2));

        // Connecting ramp inside the stairwell opening from (x=2, y=0) up to (x=6, y=3.2) inside z in [-2..2]
        tris.push([
            Vec3::new(2.0, 0.0, -2.0),
            Vec3::new(6.0, 3.2, 2.0),
            Vec3::new(6.0, 3.2, -2.0),
        ]);
        tris.push([
            Vec3::new(2.0, 0.0, -2.0),
            Vec3::new(2.0, 0.0, 2.0),
            Vec3::new(6.0, 3.2, 2.0),
        ]);

        let cfg = RecastConfig {
            bounds_min: Vec3::new(-10.0, -1.0, -10.0),
            bounds_max: Vec3::new(10.0, 8.0, 10.0),
            cell_size: 0.4,
            cell_height: 0.2,
            tile_size: 16,
            agent_radius: 0.3,
            agent_height: 1.8,
            agent_climb: 0.5,
            max_slope_deg: 46.0,
        };
        let nav = NavMesh3D::build(cfg, &tris);
        assert!(nav.poly_count() >= 4, "expected multi-layer polys");

        // Verify layer separation: querying (-5, 0.1, 0) vs (-5, 3.3, 0) returns distinct Y layers!
        let (_, p_low) = nav
            .nearest_poly(Vec3::new(-5.0, 0.1, 0.0), Vec3::new(1.5, 1.0, 1.5))
            .expect("ground floor");
        let (_, p_high) = nav
            .nearest_poly(Vec3::new(-5.0, 3.3, 0.0), Vec3::new(1.5, 1.0, 1.5))
            .expect("second floor");
        assert!(p_low.y < 0.5 && p_high.y > 2.8, "low={p_low:?} high={p_high:?}");

        // Path from ground floor (-6, 0, 0) up ramp to second floor (-6, 3.2, 5)
        let path = nav
            .find_path(
                Vec3::new(-6.0, 0.1, 0.0),
                Vec3::new(-6.0, 3.3, 5.0),
                Vec3::new(1.5, 1.2, 1.5),
            )
            .expect("multi-story path up ramp");
        assert!(path.waypoints.first().unwrap().y < 0.5);
        assert!(path.waypoints.last().unwrap().y > 2.8);
        assert!(path.total_length > 6.0);
    }

    #[test]
    fn recast3d_stairs_dynamic_carving_off_mesh_and_2d_slice() {
        let mut tris = Vec::new();
        // Flat floor + 4-step staircase (0.25m rise each -> total 1.0m) leading onto elevated platform
        tris.extend_from_slice(&quad_tris(Vec3::new(-8.0, 0.0, -4.0), Vec3::new(8.0, 0.0, 4.0), 0.0));
        for step in 0..4 {
            let x0 = 0.0 + step as f32 * 0.8;
            let x1 = x0 + 0.8;
            let y = (step + 1) as f32 * 0.25;
            tris.extend_from_slice(&quad_tris(Vec3::new(x0, 0.0, -1.5), Vec3::new(x1, 0.0, 1.5), y));
        }
        tris.extend_from_slice(&quad_tris(Vec3::new(3.2, 0.0, -4.0), Vec3::new(8.0, 0.0, 4.0), 1.0));

        let cfg = RecastConfig {
            bounds_min: Vec3::new(-8.0, -1.0, -8.0),
            bounds_max: Vec3::new(8.0, 6.0, 8.0),
            cell_size: 0.4,
            cell_height: 0.125,
            tile_size: 10, // 4m per tile -> 4x4 = 16 tiles
            agent_radius: 0.25,
            agent_height: 1.6,
            agent_climb: 0.35,
            max_slope_deg: 46.0,
        };
        let mut nav = NavMesh3D::build(cfg, &tris);
        assert_eq!(nav.tile_count(), 16);

        // Path up stairs
        let stair_path = nav
            .find_path(
                Vec3::new(-3.0, 0.1, 0.0),
                Vec3::new(5.5, 1.1, 0.0),
                Vec3::new(1.5, 1.0, 1.5),
            )
            .expect("stair path");
        assert!(stair_path.waypoints.last().unwrap().y > 0.85);

        // Carve dynamic obstacle blocking the corridor on x in [-1.5..-0.5], z in [-4..4]
        let rebuilt = nav.carve_obstacle(DynamicObstacle3D::aabb(
            42,
            Vec3::new(-1.5, 0.0, -4.0),
            Vec3::new(-0.5, 2.5, 4.0),
        ));
        assert!(rebuilt < nav.tile_count(), "dirty carving should only rebuild affected tiles: {rebuilt}/{}", nav.tile_count());
        assert!(
            nav.find_path(
                Vec3::new(-3.0, 0.1, 0.0),
                Vec3::new(5.5, 1.1, 0.0),
                Vec3::new(1.0, 1.0, 1.0),
            )
            .is_none(),
            "carved wall must block path"
        );

        // Uncarve restores path
        nav.uncarve_obstacle(42);
        assert!(
            nav.find_path(
                Vec3::new(-3.0, 0.1, 0.0),
                Vec3::new(5.5, 1.1, 0.0),
                Vec3::new(1.0, 1.0, 1.0),
            )
            .is_some()
        );

        // Off-mesh ledge jump link across an isolated platform at y = 2.5
        let mut ledge_tris = tris.clone();
        ledge_tris.extend_from_slice(&quad_tris(Vec3::new(10.0, 0.0, -2.0), Vec3::new(14.0, 0.0, 2.0), 2.5));
        let mut ledge_nav = NavMesh3D::build(
            RecastConfig {
                bounds_min: Vec3::new(-8.0, -1.0, -8.0),
                bounds_max: Vec3::new(16.0, 6.0, 8.0),
                cell_size: 0.4,
                cell_height: 0.125,
                tile_size: 16,
                agent_radius: 0.25,
                agent_height: 1.6,
                agent_climb: 0.35,
                max_slope_deg: 46.0,
            },
            &ledge_tris,
        );
        assert!(
            ledge_nav
                .find_path(Vec3::new(5.0, 1.0, 0.0), Vec3::new(12.0, 2.5, 0.0), Vec3::new(1.5, 1.0, 1.5))
                .is_none()
        );
        ledge_nav.add_off_mesh_link(OffMeshLink {
            id: 7,
            start: Vec3::new(7.0, 1.0, 0.0),
            end: Vec3::new(11.0, 2.5, 0.0),
            radius: 1.2,
            bidirectional: true,
            area: 1,
            tag: "ledge_vault".into(),
        });
        let off_path = ledge_nav
            .find_path(Vec3::new(5.0, 1.0, 0.0), Vec3::new(12.0, 2.5, 0.0), Vec3::new(1.5, 1.0, 1.5))
            .expect("off-mesh link should bridge gap");
        assert!(off_path.waypoints.last().unwrap().y > 2.2);

        // 2D slice interop + PathFollower3D
        let slice_2d = nav.to_2d_slice(-0.5, 0.5);
        assert!(slice_2d.poly_count() >= 1);
        let mut follower = PathFollower3D::new();
        follower.follow(1, stair_path, 4.0);
        let mut pos_map = HashMap::new();
        pos_map.insert(1, Vec3::new(-3.0, 0.0, 0.0));
        for _ in 0..120 {
            let ups = follower.tick(1.0 / 30.0, &pos_map);
            for (id, np) in ups {
                pos_map.insert(id, np);
            }
            if !follower.following(1) {
                break;
            }
        }
        assert!(!follower.following(1), "follower should reach goal");
    }
}
