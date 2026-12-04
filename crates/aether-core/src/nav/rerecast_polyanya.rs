//! Multi-level 3D NavMesh generation via `rerecast` voxelization/contouring and
//! `polyanya` anytime-funnel polygon pathfinding, with automatic step/ledge off-mesh links.

use super::recast3d::{NavPath3D, OffMeshLink};
use glam::{UVec3, Vec2, Vec3, Vec3A, Vec3Swizzles};
use polyanya::{Layer, Mesh as PolyanyaMesh, Polygon, Vertex};
use rerecast::{
    Aabb3d, AreaType, BuildContoursFlags, ConfigBuilder, DetailNavmesh, HeightfieldBuilder,
    PolygonNavmesh, TriMesh as RecastTriMesh,
};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, VecDeque};

/// Configuration for building a [`RerecastNavMesh`].
#[derive(Clone, Debug)]
pub struct RerecastNavConfig {
    pub agent_radius: f32,
    pub agent_height: f32,
    pub agent_climb: f32,
    pub max_slope_deg: f32,
    pub cell_size: Option<f32>,
    pub cell_height: Option<f32>,
    pub min_region_size: u16,
    pub merge_region_size: u16,
    pub auto_step_links: bool,
    pub max_step_link_horiz: f32,
    pub max_step_link_vert: f32,
}

impl Default for RerecastNavConfig {
    fn default() -> Self {
        Self {
            agent_radius: 0.35,
            agent_height: 1.8,
            agent_climb: 0.45,
            max_slope_deg: 46.0,
            cell_size: None,
            cell_height: None,
            min_region_size: 2,
            merge_region_size: 8,
            auto_step_links: true,
            max_step_link_horiz: 2.5,
            max_step_link_vert: 1.5,
        }
    }
}

impl RerecastNavConfig {
    /// Validate configuration parameters, returning an error on non-positive or non-finite inputs.
    pub fn validate(&self) -> Result<(), String> {
        if !self.agent_radius.is_finite() || self.agent_radius <= 0.0 {
            return Err(format!(
                "invalid agent_radius {}: must be finite and > 0.0",
                self.agent_radius
            ));
        }
        if !self.agent_height.is_finite() || self.agent_height <= 0.0 {
            return Err(format!(
                "invalid agent_height {}: must be finite and > 0.0",
                self.agent_height
            ));
        }
        if !self.agent_climb.is_finite() || self.agent_climb < 0.0 {
            return Err(format!(
                "invalid agent_climb {}: must be finite and >= 0.0",
                self.agent_climb
            ));
        }
        if !self.max_slope_deg.is_finite() || !(0.0..=89.9).contains(&self.max_slope_deg) {
            return Err(format!(
                "invalid max_slope_deg {}: must be finite and in [0.0, 89.9]",
                self.max_slope_deg
            ));
        }
        if let Some(cs) = self.cell_size {
            if !cs.is_finite() || cs <= 0.0 {
                return Err(format!("invalid cell_size {cs}: must be finite and > 0.0"));
            }
        }
        if let Some(ch) = self.cell_height {
            if !ch.is_finite() || ch <= 0.0 {
                return Err(format!(
                    "invalid cell_height {ch}: must be finite and > 0.0"
                ));
            }
        }
        if !self.max_step_link_horiz.is_finite() || self.max_step_link_horiz < 0.0 {
            return Err(format!(
                "invalid max_step_link_horiz {}: must be finite and >= 0.0",
                self.max_step_link_horiz
            ));
        }
        if !self.max_step_link_vert.is_finite() || self.max_step_link_vert < 0.0 {
            return Err(format!(
                "invalid max_step_link_vert {}: must be finite and >= 0.0",
                self.max_step_link_vert
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct NavTri {
    verts: [Vec3; 3],
    centroid: Vec3,
    bmin: Vec3,
    bmax: Vec3,
    island: usize,
}

#[derive(Clone, Debug)]
struct IslandLink {
    from_island: usize,
    to_island: usize,
    from_pt: Vec3,
    to_pt: Vec3,
    cost: f32,
}

/// Multi-level 3D navigation mesh built with `rerecast` and queried via `polyanya`.
#[derive(Clone, Debug)]
pub struct RerecastNavMesh {
    pub config: RerecastNavConfig,
    pub poly_navmesh: PolygonNavmesh,
    pub detail_navmesh: DetailNavmesh,
    pub polyanya_mesh: PolyanyaMesh,
    pub off_mesh_links: Vec<OffMeshLink>,
    tris: Vec<NavTri>,
    island_count: usize,
    island_links: Vec<IslandLink>,
}

const MAX_SAFE_NAV_COORD: f32 = 1.0e6;
const MAX_SAFE_NAV_SPAN: f32 = 2.0 * MAX_SAFE_NAV_COORD;

impl RerecastNavMesh {
    /// Build a multi-level `rerecast` + `polyanya` navmesh from world-space triangles.
    pub fn build(config: RerecastNavConfig, triangles: &[[Vec3; 3]]) -> Result<Self, String> {
        config.validate()?;

        let mut clean_tris: Vec<[Vec3; 3]> = Vec::with_capacity(triangles.len());
        let mut min_pt = Vec3::splat(f32::INFINITY);
        let mut max_pt = Vec3::splat(f32::NEG_INFINITY);

        for &tri in triangles {
            if !tri[0].is_finite() || !tri[1].is_finite() || !tri[2].is_finite() {
                continue;
            }
            for v in tri {
                if v.x.abs() > MAX_SAFE_NAV_COORD
                    || v.y.abs() > MAX_SAFE_NAV_COORD
                    || v.z.abs() > MAX_SAFE_NAV_COORD
                {
                    return Err(format!(
                        "RerecastNavMesh::build coordinate exceeds safe bound ({MAX_SAFE_NAV_COORD}): {v:?}"
                    ));
                }
            }
            let e1 = tri[1] - tri[0];
            let e2 = tri[2] - tri[0];
            if e1.cross(e2).length_squared() <= 1e-10 {
                continue;
            }
            for v in tri {
                min_pt = min_pt.min(v);
                max_pt = max_pt.max(v);
            }
            clean_tris.push(tri);
        }

        if clean_tris.is_empty() {
            return Ok(Self {
                config,
                poly_navmesh: PolygonNavmesh::default(),
                detail_navmesh: DetailNavmesh::default(),
                polyanya_mesh: PolyanyaMesh::default(),
                off_mesh_links: Vec::new(),
                tris: Vec::new(),
                island_count: 0,
                island_links: Vec::new(),
            });
        }

        let base_cs = config
            .cell_size
            .unwrap_or_else(|| (config.agent_radius * 0.5).clamp(0.08, 0.30));
        let base_ch = config
            .cell_height
            .unwrap_or_else(|| (base_cs * 0.5).clamp(0.05, 0.20));

        // Guard voxel grid dimensions against extreme scene spans (>512 cells per XZ axis or >30k Y cells).
        let raw_span = max_pt - min_pt;
        if !raw_span.is_finite()
            || raw_span.x > MAX_SAFE_NAV_SPAN
            || raw_span.y > MAX_SAFE_NAV_SPAN
            || raw_span.z > MAX_SAFE_NAV_SPAN
        {
            return Err(format!(
                "RerecastNavMesh::build span exceeds safe bound ({MAX_SAFE_NAV_SPAN}): {raw_span:?}"
            ));
        }
        let prelim_pad = config.agent_radius * 2.0 + base_cs * 6.0;
        let padded_xz = (raw_span.x + 2.0 * prelim_pad).max(raw_span.z + 2.0 * prelim_pad);
        let cs = if padded_xz / base_cs > 512.0 {
            (padded_xz / 512.0).max(base_cs)
        } else {
            base_cs
        };
        let padded_y = raw_span.y + config.agent_height + 3.0;
        let ch = if padded_y / base_ch > 30_000.0 {
            (padded_y / 30_000.0).max(base_ch)
        } else {
            base_ch
        };
        if !cs.is_finite()
            || !ch.is_finite()
            || cs <= 0.0
            || ch <= 0.0
            || (padded_xz / cs) > 1024.0
            || (padded_y / ch) > 32_768.0
        {
            return Err(format!(
                "RerecastNavMesh::build voxel grid exceeds safe limits (padded_xz={padded_xz}, cs={cs}, padded_y={padded_y}, ch={ch})"
            ));
        }

        let walkable_radius_vx = (config.agent_radius / cs).ceil().max(0.0);
        let border_pad = (walkable_radius_vx + 4.0) * cs;
        let aabb = Aabb3d {
            min: Vec3::new(min_pt.x - border_pad, min_pt.y - 1.0, min_pt.z - border_pad),
            max: Vec3::new(
                max_pt.x + border_pad,
                max_pt.y + config.agent_height + 2.0,
                max_pt.z + border_pad,
            ),
        };
        if !aabb.min.is_finite() || !aabb.max.is_finite() {
            return Err("RerecastNavMesh::build computed non-finite AABB".to_string());
        }

        let mut vertices = Vec::with_capacity(clean_tris.len() * 3);
        let mut indices = Vec::with_capacity(clean_tris.len());
        let mut area_types = Vec::with_capacity(clean_tris.len());
        for tri in &clean_tris {
            let base = vertices.len() as u32;
            vertices.push(Vec3A::from(tri[0]));
            vertices.push(Vec3A::from(tri[1]));
            vertices.push(Vec3A::from(tri[2]));
            indices.push(UVec3::new(base, base + 1, base + 2));
            area_types.push(AreaType::NOT_WALKABLE);
        }

        let mut recast_trimesh = RecastTriMesh {
            vertices,
            indices,
            area_types,
        };
        let slope_rad = config.max_slope_deg.to_radians();
        recast_trimesh.mark_walkable_triangles(slope_rad);

        let cell_size_fraction = (config.agent_radius / cs).max(0.25);
        let cell_height_fraction = (config.agent_radius / ch).max(0.25);

        let cb = ConfigBuilder {
            cell_size_fraction,
            cell_height_fraction,
            agent_height: config.agent_height,
            agent_radius: config.agent_radius,
            walkable_climb: config.agent_climb,
            walkable_slope_angle: slope_rad,
            min_region_size: config.min_region_size,
            merge_region_size: config.merge_region_size,
            max_vertices_per_polygon: 6,
            detail_sample_dist: 6.0,
            detail_sample_max_error: 1.0,
            aabb,
            tiling: false,
            contour_flags: BuildContoursFlags::TESSELLATE_SOLID_WALL_EDGES,
            ..Default::default()
        };
        let rc_cfg = cb.build();

        let mut hf = HeightfieldBuilder {
            aabb: rc_cfg.aabb,
            cell_size: rc_cfg.cell_size,
            cell_height: rc_cfg.cell_height,
        }
        .build()
        .map_err(|e| format!("rerecast HeightfieldBuilder error: {e}"))?;

        hf.populate_from_trimesh(recast_trimesh, rc_cfg.walkable_height, rc_cfg.walkable_climb)
            .map_err(|e| format!("rerecast rasterize error: {e}"))?;

        let mut chf = hf
            .into_compact(rc_cfg.walkable_height, rc_cfg.walkable_climb)
            .map_err(|e| format!("rerecast compact heightfield error: {e}"))?;

        chf.erode_walkable_area(rc_cfg.walkable_radius);
        chf.build_distance_field();
        chf.build_regions(
            rc_cfg.border_size,
            rc_cfg.min_region_area,
            rc_cfg.merge_region_area,
        )
        .map_err(|e| format!("rerecast build_regions error: {e}"))?;

        let cset = chf.build_contours(
            rc_cfg.max_simplification_error,
            rc_cfg.max_edge_len,
            rc_cfg.contour_flags,
        );
        let poly_navmesh = cset
            .into_polygon_mesh(rc_cfg.max_vertices_per_polygon)
            .map_err(|e| format!("rerecast polygon mesh error: {e}"))?;

        if poly_navmesh.polygon_count() == 0 {
            return Ok(Self {
                config,
                poly_navmesh,
                detail_navmesh: DetailNavmesh::default(),
                polyanya_mesh: PolyanyaMesh::default(),
                off_mesh_links: Vec::new(),
                tris: Vec::new(),
                island_count: 0,
                island_links: Vec::new(),
            });
        }

        let detail_navmesh = DetailNavmesh::new(
            &poly_navmesh,
            &chf,
            rc_cfg.detail_sample_dist,
            rc_cfg.detail_sample_max_error,
        )
        .map_err(|e| format!("rerecast detail mesh error: {e}"))?;

        let (polyanya_mesh, tris, island_count) =
            detail_to_polyanya(&detail_navmesh, &config)?;

        let mut nav = Self {
            config,
            poly_navmesh,
            detail_navmesh,
            polyanya_mesh,
            off_mesh_links: Vec::new(),
            tris,
            island_count,
            island_links: Vec::new(),
        };
        if nav.config.auto_step_links {
            nav.detect_auto_step_links();
        }
        Ok(nav)
    }

    /// Convenience builder from axis-aligned box `(min, max)` obstacles/platforms.
    pub fn build_from_aabbs(
        config: RerecastNavConfig,
        boxes: &[(Vec3, Vec3)],
    ) -> Result<Self, String> {
        let mut tris = Vec::with_capacity(boxes.len() * 12);
        for &(bmin, bmax) in boxes {
            let min = bmin.min(bmax);
            let max = bmin.max(bmax);
            if !min.is_finite() || !max.is_finite() {
                continue;
            }
            push_aabb_triangles(min, max, &mut tris);
        }
        Self::build(config, &tris)
    }

    /// Number of walkable polygons in the `polyanya` / `rerecast` navmesh.
    pub fn poly_count(&self) -> usize {
        self.tris.len()
    }

    /// Number of `rerecast` coarse convex polygons.
    pub fn recast_poly_count(&self) -> usize {
        self.poly_navmesh.polygon_count()
    }

    /// Number of disconnected walkable islands detected in the navmesh.
    pub fn island_count(&self) -> usize {
        self.island_count
    }

    /// Number of active inter-island step/off-mesh links.
    pub fn off_mesh_link_count(&self) -> usize {
        self.island_links.len()
    }

    /// Add an explicit off-mesh link (ladder, jump pad, portal) between two 3D points.
    pub fn add_off_mesh_link(&mut self, link: OffMeshLink) {
        let ext = Vec3::new(link.radius.max(1.0), 1.5, link.radius.max(1.0));
        if let (Some((ia, pa)), Some((ib, pb))) = (
            self.nearest_poly_tri(link.start, ext),
            self.nearest_poly_tri(link.end, ext),
        ) {
            if ia != ib {
                let cost = pa.distance(pb).max(0.1) * 1.15;
                self.island_links.push(IslandLink {
                    from_island: ia,
                    to_island: ib,
                    from_pt: pa,
                    to_pt: pb,
                    cost,
                });
                if link.bidirectional {
                    self.island_links.push(IslandLink {
                        from_island: ib,
                        to_island: ia,
                        from_pt: pb,
                        to_pt: pa,
                        cost,
                    });
                }
            }
        }
        self.off_mesh_links.push(link);
    }

    /// Snap a 3D world position to the nearest walkable triangle on the navmesh within `extents`.
    pub fn nearest_point(&self, pos: Vec3, extents: Vec3) -> Option<Vec3> {
        self.nearest_poly_tri(pos, extents).map(|(_, pt)| pt)
    }

    /// Find a 3D path from `start` to `goal` using `polyanya::Mesh` within each island and
    /// step/off-mesh links across multi-level islands.
    pub fn find_path(&self, start: Vec3, goal: Vec3, extents: Vec3) -> Option<NavPath3D> {
        if self.tris.is_empty() || !start.is_finite() || !goal.is_finite() || !extents.is_finite()
        {
            return None;
        }
        let (start_island, start_pt) = self.nearest_poly_tri(start, extents)?;
        let (goal_island, goal_pt) = self.nearest_poly_tri(goal, extents)?;

        if start_island == goal_island {
            return self.query_single_island_path(start_pt, goal_pt);
        }

        // Multi-island A*/Dijkstra over island step/off-mesh links.
        // Nodes:
        //   0 -> start_pt on start_island
        //   1 -> goal_pt on goal_island
        //   2 + 2*k -> link[k].from_pt on link[k].from_island
        //   2 + 2*k + 1 -> link[k].to_pt on link[k].to_island
        let node_count = 2 + self.island_links.len() * 2;
        let mut node_pos = Vec::with_capacity(node_count);
        let mut node_island = Vec::with_capacity(node_count);
        node_pos.push(start_pt);
        node_island.push(start_island);
        node_pos.push(goal_pt);
        node_island.push(goal_island);
        for lk in &self.island_links {
            node_pos.push(lk.from_pt);
            node_island.push(lk.from_island);
            node_pos.push(lk.to_pt);
            node_island.push(lk.to_island);
        }

        let mut dist = vec![f32::INFINITY; node_count];
        let mut prev = vec![usize::MAX; node_count];
        let mut heap = BinaryHeap::new();

        dist[0] = 0.0;
        heap.push(GraphState {
            idx: 0,
            f: start_pt.distance(goal_pt),
            g: 0.0,
        });

        while let Some(cur) = heap.pop() {
            if cur.idx == 1 {
                break;
            }
            if cur.g > dist[cur.idx] + 1e-4 {
                continue;
            }
            let cur_island = node_island[cur.idx];
            let cur_pos = node_pos[cur.idx];

            // Intra-island transitions to nodes on the same island
            for next_idx in 0..node_count {
                if next_idx == cur.idx || node_island[next_idx] != cur_island {
                    continue;
                }
                let next_pos = node_pos[next_idx];
                let leg_len = if let Some(sub) = self.query_single_island_path(cur_pos, next_pos) {
                    sub.total_length
                } else {
                    continue;
                };
                let ng = cur.g + leg_len;
                if ng < dist[next_idx] {
                    dist[next_idx] = ng;
                    prev[next_idx] = cur.idx;
                    heap.push(GraphState {
                        idx: next_idx,
                        f: ng + next_pos.distance(goal_pt),
                        g: ng,
                    });
                }
            }

            // Off-mesh / step link transition if `cur.idx` is a link entry node (2 + 2*k)
            if cur.idx >= 2 && (cur.idx - 2) % 2 == 0 {
                let k = (cur.idx - 2) / 2;
                let next_idx = 2 + 2 * k + 1;
                let ng = cur.g + self.island_links[k].cost;
                if ng < dist[next_idx] {
                    dist[next_idx] = ng;
                    prev[next_idx] = cur.idx;
                    heap.push(GraphState {
                        idx: next_idx,
                        f: ng + node_pos[next_idx].distance(goal_pt),
                        g: ng,
                    });
                }
            }
        }

        if !dist[1].is_finite() {
            return None;
        }

        let mut chain = Vec::new();
        let mut trace = 1usize;
        while trace != usize::MAX {
            chain.push(trace);
            trace = prev[trace];
        }
        chain.reverse();

        let mut waypoints: Vec<Vec3> = Vec::new();
        for pair in chain.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if node_island[a] == node_island[b] {
                if let Some(sub) = self.query_single_island_path(node_pos[a], node_pos[b]) {
                    for wp in sub.waypoints {
                        push_waypoint_dedup(&mut waypoints, wp);
                    }
                } else {
                    push_waypoint_dedup(&mut waypoints, node_pos[a]);
                    push_waypoint_dedup(&mut waypoints, node_pos[b]);
                }
            } else {
                push_waypoint_dedup(&mut waypoints, node_pos[a]);
                push_waypoint_dedup(&mut waypoints, node_pos[b]);
            }
        }
        if waypoints.is_empty() {
            waypoints.push(start_pt);
            if start_pt.distance(goal_pt) > 1e-4 {
                waypoints.push(goal_pt);
            }
        }
        let total_length = polyline_length(&waypoints);
        Some(NavPath3D {
            waypoints,
            poly_ids: Vec::new(),
            total_length,
        })
    }

    fn query_single_island_path(&self, start_pt: Vec3, goal_pt: Vec3) -> Option<NavPath3D> {
        if start_pt.distance_squared(goal_pt) <= 1e-6 {
            return Some(NavPath3D {
                waypoints: vec![start_pt, goal_pt],
                poly_ids: Vec::new(),
                total_length: start_pt.distance(goal_pt),
            });
        }

        let start_coords = self
            .polyanya_mesh
            .get_closest_point_at_height(start_pt, start_pt.y)?;
        let goal_coords = self
            .polyanya_mesh
            .get_closest_point_at_height(goal_pt, goal_pt.y)?;
        let path = self.polyanya_mesh.path(start_coords, goal_coords)?;

        let mut waypoints = Vec::with_capacity(path.path.len() + 2);
        waypoints.push(start_pt);
        if let Some(mut heighted) = path.path_with_height(start_pt, goal_pt, &self.polyanya_mesh) {
            for wp in heighted.drain(..) {
                push_waypoint_dedup(&mut waypoints, wp);
            }
        } else {
            for p2 in &path.path {
                let y = 0.5 * (start_pt.y + goal_pt.y);
                push_waypoint_dedup(&mut waypoints, Vec3::new(p2.x, y, p2.y));
            }
            push_waypoint_dedup(&mut waypoints, goal_pt);
        }
        if waypoints.len() < 2 {
            waypoints.push(goal_pt);
        }
        let total_length = polyline_length(&waypoints);
        let poly_ids = path.polygons().into_iter().map(|(_, p)| p).collect();
        Some(NavPath3D {
            waypoints,
            poly_ids,
            total_length,
        })
    }

    fn nearest_poly_tri(&self, pos: Vec3, extents: Vec3) -> Option<(usize, Vec3)> {
        let mut best: Option<(f32, usize, Vec3)> = None;
        for t in &self.tris {
            if pos.x + extents.x < t.bmin.x
                || pos.x - extents.x > t.bmax.x
                || pos.z + extents.z < t.bmin.z
                || pos.z - extents.z > t.bmax.z
                || pos.y + extents.y < t.bmin.y - 0.5
                || pos.y - extents.y > t.bmax.y + 0.5
            {
                continue;
            }
            let closest = closest_point_on_tri_3d(pos, t.verts[0], t.verts[1], t.verts[2]);
            let dx = closest.x - pos.x;
            let dz = closest.z - pos.z;
            let dy = (closest.y - pos.y).abs();
            if dx.abs() > extents.x || dz.abs() > extents.z || dy > extents.y {
                continue;
            }
            let score = dx * dx + dz * dz + (dy * 2.0) * (dy * 2.0);
            if best.is_none_or(|(bs, _, _)| score < bs) {
                // Nudge infinitesimally toward centroid so border points land cleanly inside polyanya polygons.
                let nudged = closest.lerp(t.centroid, 1e-3);
                best = Some((score, t.island, nudged));
            }
        }
        best.map(|(_, island, pt)| (island, pt))
    }

    fn detect_auto_step_links(&mut self) {
        if self.island_count <= 1 {
            return;
        }
        let max_h = self.config.max_step_link_horiz;
        let max_v = self.config.max_step_link_vert;
        if max_h <= 0.0 && max_v <= 0.0 {
            return;
        }

        // Collect sample points (nudge-inward edge midpoints & centroids) per island.
        let mut island_pts: Vec<Vec<Vec3>> = vec![Vec::new(); self.island_count];
        for t in &self.tris {
            let isl = t.island;
            island_pts[isl].push(t.centroid);
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let mid = (t.verts[a] + t.verts[b]) * 0.5;
                island_pts[isl].push(mid.lerp(t.centroid, 0.05));
            }
        }

        let max_h_sq = max_h * max_h;
        for ia in 0..self.island_count {
            for ib in (ia + 1)..self.island_count {
                let mut best: Option<(f32, Vec3, Vec3)> = None;
                for &pa in &island_pts[ia] {
                    for &pb in &island_pts[ib] {
                        let dy = (pa.y - pb.y).abs();
                        if dy > max_v {
                            continue;
                        }
                        let dx = pa.x - pb.x;
                        let dz = pa.z - pb.z;
                        let h2 = dx * dx + dz * dz;
                        if h2 > max_h_sq {
                            continue;
                        }
                        let score = h2 + dy * dy;
                        if best.is_none_or(|(bs, _, _)| score < bs) {
                            best = Some((score, pa, pb));
                        }
                    }
                }
                if let Some((_, pa, pb)) = best {
                    let cost = pa.distance(pb).max(0.1) * 1.15;
                    self.island_links.push(IslandLink {
                        from_island: ia,
                        to_island: ib,
                        from_pt: pa,
                        to_pt: pb,
                        cost,
                    });
                    self.island_links.push(IslandLink {
                        from_island: ib,
                        to_island: ia,
                        from_pt: pb,
                        to_pt: pa,
                        cost,
                    });
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct GraphState {
    idx: usize,
    f: f32,
    g: f32,
}

impl Eq for GraphState {}

impl Ord for GraphState {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f.total_cmp(&self.f).then_with(|| self.idx.cmp(&other.idx))
    }
}

impl PartialOrd for GraphState {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn detail_to_polyanya(
    detail: &DetailNavmesh,
    config: &RerecastNavConfig,
) -> Result<(PolyanyaMesh, Vec<NavTri>, usize), String> {
    if detail.meshes.is_empty() || detail.vertices.is_empty() || detail.triangles.is_empty() {
        return Ok((PolyanyaMesh::default(), Vec::new(), 0));
    }

    // Deduplicate 3D vertices (quantized to 0.5mm) so co-planar/connected triangles share vertices
    // while multi-story decks at distinct Y remain cleanly separated.
    let mut vert_map: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut unique_pts: Vec<Vec3> = Vec::new();
    let quantize = |v: Vec3| -> (i64, i64, i64) {
        (
            (v.x * 2000.0).round() as i64,
            (v.y * 2000.0).round() as i64,
            (v.z * 2000.0).round() as i64,
        )
    };
    let mut raw_to_unique = vec![0u32; detail.vertices.len()];
    for (i, &v) in detail.vertices.iter().enumerate() {
        let key = quantize(v);
        let idx = *vert_map.entry(key).or_insert_with(|| {
            let id = unique_pts.len() as u32;
            unique_pts.push(v);
            id
        });
        raw_to_unique[i] = idx;
    }

    let mut poly_indices: Vec<[u32; 3]> = Vec::new();
    for sm in &detail.meshes {
        let base_v = sm.base_vertex_index as usize;
        let base_t = sm.base_triangle_index as usize;
        let count_t = sm.triangle_count as usize;
        for tri in detail.triangles.iter().skip(base_t).take(count_t) {
            let r0 = base_v + tri[0] as usize;
            let r1 = base_v + tri[1] as usize;
            let r2 = base_v + tri[2] as usize;
            if r0 >= raw_to_unique.len()
                || r1 >= raw_to_unique.len()
                || r2 >= raw_to_unique.len()
            {
                continue;
            }
            let i0 = raw_to_unique[r0];
            let i1 = raw_to_unique[r1];
            let i2 = raw_to_unique[r2];
            if i0 == i1 || i1 == i2 || i0 == i2 {
                continue;
            }
            let p0 = unique_pts[i0 as usize].xz();
            let p1 = unique_pts[i1 as usize].xz();
            let p2 = unique_pts[i2 as usize].xz();
            let area2 = (p1 - p0).perp_dot(p2 - p0);
            if area2.abs() <= 1e-6 {
                continue;
            }
            // Ensure CCW winding in Vec2(x, z) for polyanya.
            if area2 > 0.0 {
                poly_indices.push([i0, i1, i2]);
            } else {
                poly_indices.push([i0, i2, i1]);
            }
        }
    }

    if poly_indices.is_empty() {
        return Ok((PolyanyaMesh::default(), Vec::new(), 0));
    }

    // Compact vertex list so every vertex belongs to at least one polygon (required by polyanya::Layer::new).
    let mut used_map: HashMap<u32, u32> = HashMap::new();
    let mut used_pts: Vec<Vec3> = Vec::new();
    let mut vert_polys: Vec<Vec<u32>> = Vec::new();

    for (pi, tri) in poly_indices.iter_mut().enumerate() {
        for v_slot in tri.iter_mut() {
            let compact = *used_map.entry(*v_slot).or_insert_with(|| {
                let id = used_pts.len() as u32;
                used_pts.push(unique_pts[*v_slot as usize]);
                vert_polys.push(Vec::new());
                id
            });
            *v_slot = compact;
            vert_polys[compact as usize].push(pi as u32);
        }
    }

    // Compute connected-component island ID per polygon via shared vertices.
    let mut poly_island = vec![usize::MAX; poly_indices.len()];
    let mut island_count = 0usize;
    let mut queue = VecDeque::new();
    for start in 0..poly_indices.len() {
        if poly_island[start] != usize::MAX {
            continue;
        }
        let isl = island_count;
        island_count += 1;
        poly_island[start] = isl;
        queue.push_back(start);
        while let Some(cur) = queue.pop_front() {
            for &vi in &poly_indices[cur] {
                for &nb in &vert_polys[vi as usize] {
                    let nbu = nb as usize;
                    if poly_island[nbu] == usize::MAX {
                        poly_island[nbu] = isl;
                        queue.push_back(nbu);
                    }
                }
            }
        }
    }

    let tris: Vec<NavTri> = poly_indices
        .iter()
        .enumerate()
        .map(|(pi, &[i0, i1, i2])| {
            let a = used_pts[i0 as usize];
            let b = used_pts[i1 as usize];
            let c = used_pts[i2 as usize];
            NavTri {
                verts: [a, b, c],
                centroid: (a + b + c) / 3.0,
                bmin: a.min(b).min(c),
                bmax: a.max(b).max(c),
                island: poly_island[pi],
            }
        })
        .collect();

    let vertices: Vec<Vertex> = used_pts
        .iter()
        .zip(vert_polys)
        .map(|(p, polys)| Vertex::new(Vec2::new(p.x, p.z), polys))
        .collect();
    let polygons: Vec<Polygon> = poly_indices
        .iter()
        .map(|&[i0, i1, i2]| Polygon::new(vec![i0, i1, i2], false))
        .collect();
    let heights: Vec<f32> = used_pts.iter().map(|p| p.y).collect();

    let mut layer =
        Layer::new(vertices, polygons).map_err(|e| format!("polyanya Layer::new error: {e}"))?;
    layer
        .set_heights(heights)
        .map_err(|e| format!("polyanya Layer::set_heights error: {e}"))?;

    let mut mesh = PolyanyaMesh {
        layers: vec![layer],
        search_delta: (config.agent_radius * 0.75).max(0.25),
        search_steps: 8,
    };
    mesh.reorder_neighbors_ccw_and_fix_corners();
    mesh.update_is_one_way();
    mesh.bake();

    Ok((mesh, tris, island_count))
}

fn push_waypoint_dedup(out: &mut Vec<Vec3>, pt: Vec3) {
    if let Some(last) = out.last() {
        if last.distance_squared(pt) <= 1e-6 {
            return;
        }
    }
    out.push(pt);
}

fn polyline_length(pts: &[Vec3]) -> f32 {
    pts.windows(2).map(|w| w[0].distance(w[1])).sum()
}

fn closest_point_on_tri_3d(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

fn push_aabb_triangles(min: Vec3, max: Vec3, out: &mut Vec<[Vec3; 3]>) {
    let p000 = Vec3::new(min.x, min.y, min.z);
    let p100 = Vec3::new(max.x, min.y, min.z);
    let p010 = Vec3::new(min.x, max.y, min.z);
    let p110 = Vec3::new(max.x, max.y, min.z);
    let p001 = Vec3::new(min.x, min.y, max.z);
    let p101 = Vec3::new(max.x, min.y, max.z);
    let p011 = Vec3::new(min.x, max.y, max.z);
    let p111 = Vec3::new(max.x, max.y, max.z);
    out.extend_from_slice(&[
        // +Y (top)
        [p010, p011, p111],
        [p010, p111, p110],
        // -Y (bottom)
        [p000, p100, p101],
        [p000, p101, p001],
        // +X
        [p100, p110, p111],
        [p100, p111, p101],
        // -X
        [p000, p001, p011],
        [p000, p011, p010],
        // +Z
        [p001, p101, p111],
        [p001, p111, p011],
        // -Z
        [p000, p010, p110],
        [p000, p110, p100],
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rerecast_polyanya_multi_level_steps_connects_t1_p15_01() {
        // LowerDeck: pos [-4,0,0], scale [4,0.5,4] -> [-6,-2] x [-0.25,0.25] x [-2,2]
        // BridgeRamp: pos [0,1,0], scale [4,0.5,2] -> [-2,2] x [0.75,1.25] x [-1,1]
        // UpperBalcony: pos [4,2,0], scale [4,0.5,4] -> [2,6] x [1.75,2.25] x [-2,2]
        let boxes = [
            (Vec3::new(-6.0, -0.25, -2.0), Vec3::new(-2.0, 0.25, 2.0)),
            (Vec3::new(-2.0, 0.75, -1.0), Vec3::new(2.0, 1.25, 1.0)),
            (Vec3::new(2.0, 1.75, -2.0), Vec3::new(6.0, 2.25, 2.0)),
        ];
        let nav = RerecastNavMesh::build_from_aabbs(RerecastNavConfig::default(), &boxes)
            .expect("valid build");
        assert!(nav.poly_count() >= 3, "expected >=3 polys, got {}", nav.poly_count());
        assert_eq!(nav.island_count(), 3);
        assert!(nav.off_mesh_link_count() >= 4);

        let path = nav
            .find_path(
                Vec3::new(-4.0, 0.5, 0.0),
                Vec3::new(4.0, 2.5, 0.0),
                Vec3::new(2.0, 2.0, 2.0),
            )
            .expect("multi-level path must succeed");
        assert!(path.waypoints.len() >= 2);
        assert!(path.total_length >= 8.0);
        assert!((path.waypoints.first().unwrap().y - 0.25).abs() < 0.35);
        assert!((path.waypoints.last().unwrap().y - 2.25).abs() < 0.35);
    }

    #[test]
    fn rerecast_polyanya_disconnected_islands_do_not_bridge_40m_gap_t2_p15_01() {
        let boxes = [
            (Vec3::new(-22.0, -0.25, -2.0), Vec3::new(-18.0, 0.25, 2.0)),
            (Vec3::new(18.0, -0.25, -2.0), Vec3::new(22.0, 0.25, 2.0)),
        ];
        let nav = RerecastNavMesh::build_from_aabbs(RerecastNavConfig::default(), &boxes)
            .expect("valid build");
        assert!(nav.poly_count() >= 2);
        assert_eq!(nav.island_count(), 2);
        assert_eq!(nav.off_mesh_link_count(), 0);
        let path = nav.find_path(
            Vec3::new(-20.0, 0.5, 0.0),
            Vec3::new(20.0, 0.5, 0.0),
            Vec3::new(2.0, 2.0, 2.0),
        );
        assert!(path.is_none(), "disconnected 40m islands must never connect");
    }

    #[test]
    fn rerecast_rejects_invalid_params_t2_p15_02() {
        let boxes = [(Vec3::new(-2.0, -0.25, -2.0), Vec3::new(2.0, 0.25, 2.0))];

        for radius in [-1.0, 0.0, f32::NAN, f32::INFINITY] {
            let cfg = RerecastNavConfig {
                agent_radius: radius,
                ..Default::default()
            };
            assert!(
                RerecastNavMesh::build_from_aabbs(cfg, &boxes).is_err(),
                "expected Err for agent_radius={radius}"
            );
        }

        for slope in [-5.0, 95.0, 120.0, f32::NAN] {
            let cfg = RerecastNavConfig {
                max_slope_deg: slope,
                ..Default::default()
            };
            assert!(
                RerecastNavMesh::build_from_aabbs(cfg, &boxes).is_err(),
                "expected Err for max_slope_deg={slope}"
            );
        }
    }

    #[test]
    fn rerecast_polyanya_routes_around_pillar_on_single_island() {
        let boxes = [
            (Vec3::new(-6.0, -0.5, -6.0), Vec3::new(6.0, 0.0, 6.0)),
            (Vec3::new(-1.0, 0.0, -1.5), Vec3::new(1.0, 3.0, 1.5)),
        ];
        let nav = RerecastNavMesh::build_from_aabbs(RerecastNavConfig::default(), &boxes)
            .expect("valid build");
        assert!(nav.poly_count() >= 2);
        let path = nav
            .find_path(
                Vec3::new(-4.0, 0.0, 0.0),
                Vec3::new(4.0, 0.0, 0.0),
                Vec3::new(1.5, 1.5, 1.5),
            )
            .expect("detour around central pillar");
        assert!(path.waypoints.len() >= 3);
        assert!(path.total_length > 8.0);
    }

    #[test]
    fn rerecast_filters_degenerate_and_non_finite_triangles() {
        let tris = [
            [Vec3::ZERO, Vec3::X, Vec3::new(2.0, 0.0, 0.0)], // collinear
            [Vec3::NAN, Vec3::Y, Vec3::Z],
        ];
        let nav = RerecastNavMesh::build(RerecastNavConfig::default(), &tris)
            .expect("degenerate mesh should succeed with 0 polys");
        assert_eq!(nav.poly_count(), 0);
    }

    #[test]
    fn rerecast_rejects_extreme_coordinates_promptly_t5() {
        let t0 = std::time::Instant::now();
        let extreme_tris = [[
            Vec3::new(-1.0e30, 0.0, 0.0),
            Vec3::new(1.0e30, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0e30),
        ]];
        let err = RerecastNavMesh::build(RerecastNavConfig::default(), &extreme_tris)
            .expect_err("extreme 1e30 coordinates must fail fast");
        assert!(
            err.contains("safe bound") || err.contains("exceeds"),
            "unexpected error: {err}"
        );
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(1),
            "took too long: {:?}",
            t0.elapsed()
        );

        let just_over_tris = [[
            Vec3::new(-2.0e6, 0.0, 0.0),
            Vec3::new(2.0e6, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 2.0e6),
        ]];
        assert!(RerecastNavMesh::build(RerecastNavConfig::default(), &just_over_tris).is_err());
    }
}
