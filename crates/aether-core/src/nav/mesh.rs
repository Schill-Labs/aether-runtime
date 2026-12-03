//! Polygonal navmesh with portal funnel — TS `NavMesh` port (demo arena bake).

use super::grid::NavPoint;
use super::recast3d::{NavMesh3D, RecastConfig};
use glam::Vec3;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct NavPoly {
    pub id: i32,
    pub verts: Vec<NavPoint>,
    pub neighbors: Vec<i32>,
}

#[derive(Clone, Debug, Default)]
pub struct NavMesh {
    polys: Vec<NavPoly>,
    next_id: i32,
}

impl NavMesh {
    pub fn new() -> Self {
        Self {
            polys: Vec::new(),
            next_id: 1,
        }
    }

    pub fn clear(&mut self) {
        self.polys.clear();
        self.next_id = 1;
    }

    pub fn add_convex(&mut self, verts: Vec<NavPoint>, neighbors: Vec<i32>) -> i32 {
        let id = self.next_id;
        self.next_id += 1;
        self.polys.push(NavPoly {
            id,
            verts,
            neighbors,
        });
        id
    }

    pub fn link(&mut self, a: i32, b: i32) {
        let Some(pa) = self.polys.iter_mut().find(|p| p.id == a) else {
            return;
        };
        if !pa.neighbors.contains(&b) {
            pa.neighbors.push(b);
        }
        let Some(pb) = self.polys.iter_mut().find(|p| p.id == b) else {
            return;
        };
        if !pb.neighbors.contains(&a) {
            pb.neighbors.push(a);
        }
    }

    pub fn list(&self) -> Vec<(i32, usize, Vec<i32>)> {
        self.polys
            .iter()
            .map(|p| (p.id, p.verts.len(), p.neighbors.clone()))
            .collect()
    }

    pub fn poly_count(&self) -> usize {
        self.polys.len()
    }

    pub fn poly_at(&self, x: f32, z: f32) -> Option<&NavPoly> {
        self.polys
            .iter()
            .find(|p| point_in_convex(x, z, &p.verts))
    }

    pub fn path(&self, from: NavPoint, to: NavPoint) -> Option<Vec<NavPoint>> {
        let start = self.poly_at(from.x, from.z)?;
        let goal = self.poly_at(to.x, to.z)?;
        if start.id == goal.id {
            return Some(vec![from, to]);
        }

        let mut came: HashMap<i32, i32> = HashMap::new();
        let mut g: HashMap<i32, f32> = HashMap::new();
        g.insert(start.id, 0.0);
        let mut open = vec![start.id];
        let goal_c = centroid(&goal.verts);

        while !open.is_empty() {
            let mut bi = 0usize;
            for i in 1..open.len() {
                let fa = g.get(&open[i]).copied().unwrap_or(f32::INFINITY)
                    + heuristic(open[i], &goal_c, &self.polys);
                let fb = g.get(&open[bi]).copied().unwrap_or(f32::INFINITY)
                    + heuristic(open[bi], &goal_c, &self.polys);
                if fa < fb {
                    bi = i;
                }
            }
            let cur = open.remove(bi);
            if cur == goal.id {
                let mut chain = vec![cur];
                let mut c = cur;
                while let Some(&prev) = came.get(&c) {
                    c = prev;
                    chain.push(c);
                }
                chain.reverse();
                return Some(self.funnel(from, to, &chain));
            }
            let poly = self.polys.iter().find(|p| p.id == cur)?;
            for &nid in &poly.neighbors {
                let tent = g.get(&cur).copied().unwrap_or(f32::INFINITY) + 1.0;
                if tent >= g.get(&nid).copied().unwrap_or(f32::INFINITY) {
                    continue;
                }
                came.insert(nid, cur);
                g.insert(nid, tent);
                if !open.contains(&nid) {
                    open.push(nid);
                }
            }
        }
        None
    }

    /// Ring of quads around origin — demo navmesh for atrium-scale scenes.
    pub fn build_demo_arena(&mut self, radius: f32, cells: usize) -> usize {
        self.clear();
        let step = (radius * 2.0) / cells as f32;
        let mut ids = vec![vec![0i32; cells]; cells];
        for (z, row) in ids.iter_mut().enumerate() {
            for (x, cell_id) in row.iter_mut().enumerate() {
                let x0 = -radius + x as f32 * step;
                let z0 = -radius + z as f32 * step;
                let id = self.add_convex(
                    vec![
                        NavPoint::new(x0, z0),
                        NavPoint::new(x0 + step, z0),
                        NavPoint::new(x0 + step, z0 + step),
                        NavPoint::new(x0, z0 + step),
                    ],
                    Vec::new(),
                );
                *cell_id = id;
            }
        }
        for z in 0..cells {
            for x in 0..cells {
                let id = ids[z][x];
                if x + 1 < cells {
                    self.link(id, ids[z][x + 1]);
                }
                if z + 1 < cells {
                    self.link(id, ids[z + 1][x]);
                }
            }
        }
        self.polys.len()
    }

    fn funnel(&self, from: NavPoint, to: NavPoint, poly_ids: &[i32]) -> Vec<NavPoint> {
        let mut portals: Vec<(NavPoint, NavPoint)> = Vec::new();
        for i in 0..poly_ids.len().saturating_sub(1) {
            let a = self.polys.iter().find(|p| p.id == poly_ids[i]).unwrap();
            let b = self
                .polys
                .iter()
                .find(|p| p.id == poly_ids[i + 1])
                .unwrap();
            if let Some(portal) = shared_edge(&a.verts, &b.verts) {
                portals.push(portal);
            }
        }
        let mut path = vec![from];
        let mut apex = from;
        let mut left = from;
        let mut right = from;
        let mut left_idx = 0usize;
        let mut right_idx = 0usize;
        let mut i = 0usize;
        while i < portals.len() {
            let (p_left, p_right) = portals[i];
            if tri_area(apex, right, p_right) <= 0.0 {
                if points_eq(apex, right) || tri_area(apex, left, p_right) > 0.0 {
                    right = p_right;
                    right_idx = i;
                } else {
                    path.push(left);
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
            if tri_area(apex, left, p_left) >= 0.0 {
                if points_eq(apex, left) || tri_area(apex, right, p_left) < 0.0 {
                    left = p_left;
                    left_idx = i;
                } else {
                    path.push(right);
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
        path.push(to);
        path
    }

    /// Lift this 2D polygon navmesh into a 3D `NavMesh3D` at elevation `y`.
    pub fn to_navmesh_3d(&self, y: f32) -> NavMesh3D {
        let mut tris = Vec::new();
        let mut min_x = f32::INFINITY;
        let mut min_z = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_z = f32::NEG_INFINITY;
        for p in &self.polys {
            if p.verts.len() < 3 {
                continue;
            }
            for v in &p.verts {
                min_x = min_x.min(v.x);
                min_z = min_z.min(v.z);
                max_x = max_x.max(v.x);
                max_z = max_z.max(v.z);
            }
            let v0 = Vec3::new(p.verts[0].x, y, p.verts[0].z);
            for i in 1..(p.verts.len() - 1) {
                let v1 = Vec3::new(p.verts[i].x, y, p.verts[i].z);
                let v2 = Vec3::new(p.verts[i + 1].x, y, p.verts[i + 1].z);
                // Ensure +Y upward winding
                if (v1 - v0).cross(v2 - v0).y >= 0.0 {
                    tris.push([v0, v1, v2]);
                } else {
                    tris.push([v0, v2, v1]);
                }
            }
        }
        let cfg = if min_x.is_finite() {
            RecastConfig {
                bounds_min: Vec3::new(min_x - 2.0, y - 2.0, min_z - 2.0),
                bounds_max: Vec3::new(max_x + 2.0, y + 4.0, max_z + 2.0),
                ..RecastConfig::default()
            }
        } else {
            RecastConfig::default()
        };
        NavMesh3D::build(cfg, &tris)
    }
}

fn centroid(verts: &[NavPoint]) -> NavPoint {
    let mut x = 0.0;
    let mut z = 0.0;
    for v in verts {
        x += v.x;
        z += v.z;
    }
    let n = verts.len().max(1) as f32;
    NavPoint::new(x / n, z / n)
}

fn heuristic(id: i32, goal: &NavPoint, polys: &[NavPoly]) -> f32 {
    let Some(p) = polys.iter().find(|q| q.id == id) else {
        return 0.0;
    };
    let c = centroid(&p.verts);
    (c.x - goal.x).hypot(c.z - goal.z)
}

fn point_in_convex(x: f32, z: f32, verts: &[NavPoint]) -> bool {
    if verts.len() < 3 {
        return false;
    }
    let mut sign = 0i32;
    for i in 0..verts.len() {
        let a = verts[i];
        let b = verts[(i + 1) % verts.len()];
        let cross = (b.x - a.x) * (z - a.z) - (b.z - a.z) * (x - a.x);
        if cross == 0.0 {
            continue;
        }
        let s = if cross > 0.0 { 1 } else { -1 };
        if sign == 0 {
            sign = s;
        } else if s != sign {
            return false;
        }
    }
    true
}

fn shared_edge(a: &[NavPoint], b: &[NavPoint]) -> Option<(NavPoint, NavPoint)> {
    let mut hits = Vec::new();
    for va in a {
        for vb in b {
            if (va.x - vb.x).hypot(va.z - vb.z) < 1e-4 {
                hits.push(*va);
            }
        }
    }
    if hits.len() >= 2 {
        return Some((hits[0], hits[1]));
    }
    let mut best: Option<(NavPoint, NavPoint)> = None;
    let mut best_d = f32::INFINITY;
    for i in 0..a.len() {
        let a0 = a[i];
        let a1 = a[(i + 1) % a.len()];
        let am = NavPoint::new((a0.x + a1.x) / 2.0, (a0.z + a1.z) / 2.0);
        for j in 0..b.len() {
            let b0 = b[j];
            let b1 = b[(j + 1) % b.len()];
            let bm = NavPoint::new((b0.x + b1.x) / 2.0, (b0.z + b1.z) / 2.0);
            let d = (am.x - bm.x).hypot(am.z - bm.z);
            if d < best_d && d < 0.15 {
                best_d = d;
                best = Some((a0, a1));
            }
        }
    }
    best
}

fn tri_area(a: NavPoint, b: NavPoint, c: NavPoint) -> f32 {
    (b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x)
}

fn points_eq(a: NavPoint, b: NavPoint) -> bool {
    (a.x - b.x).hypot(a.z - b.z) < 1e-6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_arena_paths() {
        let mut mesh = NavMesh::new();
        assert_eq!(mesh.build_demo_arena(14.0, 4), 16);
        let path = mesh
            .path(NavPoint::new(-10.0, -10.0), NavPoint::new(10.0, 10.0))
            .expect("mesh path");
        assert!(path.len() >= 2);
    }
}
