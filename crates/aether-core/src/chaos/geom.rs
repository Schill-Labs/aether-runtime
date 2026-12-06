//! Convex polyhedron clipping and mass properties used by fracture authoring.

use glam::{Mat3, Vec3};
use serde::{Deserialize, Serialize};

const EPS: f32 = 1.0e-5;

/// One polygonal face of a convex polyhedron, wound counter-clockwise seen from outside.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Face {
    pub verts: Vec<Vec3>,
    /// `true` when the face was created by a fracture cut (interior material), `false` for
    /// faces that belong to the original outer surface.
    pub interior: bool,
    /// Index of the neighbouring site that produced this cut, or -1.
    pub neighbor: i32,
}

impl Face {
    pub fn normal_and_area(&self) -> (Vec3, f32) {
        let mut n = Vec3::ZERO;
        let v0 = self.verts[0];
        for i in 1..self.verts.len().saturating_sub(1) {
            n += (self.verts[i] - v0).cross(self.verts[i + 1] - v0);
        }
        let area = n.length() * 0.5;
        (n.normalize_or_zero(), area)
    }

    pub fn centroid(&self) -> Vec3 {
        let mut c = Vec3::ZERO;
        for v in &self.verts {
            c += *v;
        }
        c / self.verts.len().max(1) as f32
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConvexPoly {
    pub faces: Vec<Face>,
}

/// Volume, centroid and inertia (about the centroid, unit density) of a convex polyhedron.
#[derive(Clone, Copy, Debug)]
pub struct MassProps {
    pub volume: f32,
    pub centroid: Vec3,
    pub inertia: Mat3,
}

impl ConvexPoly {
    pub fn from_aabb(min: Vec3, max: Vec3) -> Self {
        let c = |x: bool, y: bool, z: bool| {
            Vec3::new(
                if x { max.x } else { min.x },
                if y { max.y } else { min.y },
                if z { max.z } else { min.z },
            )
        };
        let quad = |a: Vec3, b: Vec3, cc: Vec3, d: Vec3| Face {
            verts: vec![a, b, cc, d],
            interior: false,
            neighbor: -1,
        };
        Self {
            faces: vec![
                // -X
                quad(c(false, false, false), c(false, false, true), c(false, true, true), c(false, true, false)),
                // +X
                quad(c(true, false, false), c(true, true, false), c(true, true, true), c(true, false, true)),
                // -Y
                quad(c(false, false, false), c(true, false, false), c(true, false, true), c(false, false, true)),
                // +Y
                quad(c(false, true, false), c(false, true, true), c(true, true, true), c(true, true, false)),
                // -Z
                quad(c(false, false, false), c(false, true, false), c(true, true, false), c(true, false, false)),
                // +Z
                quad(c(false, false, true), c(true, false, true), c(true, true, true), c(false, true, true)),
            ],
        }
    }

    /// Convex hull of a point set (brute-force plane enumeration; intended for small inputs).
    /// Returns `None` when the points are degenerate or exceed `max_points`.
    pub fn from_points(points: &[Vec3], max_points: usize) -> Option<Self> {
        let mut pts: Vec<Vec3> = Vec::new();
        for p in points {
            if !p.is_finite() {
                return None;
            }
            if !pts.iter().any(|q| q.distance_squared(*p) < 1.0e-10) {
                pts.push(*p);
            }
        }
        if pts.len() < 4 || pts.len() > max_points {
            return None;
        }
        let mut planes: Vec<(Vec3, f32)> = Vec::new();
        let n = pts.len();
        for i in 0..n {
            for j in (i + 1)..n {
                for k in (j + 1)..n {
                    let nrm = (pts[j] - pts[i]).cross(pts[k] - pts[i]);
                    if nrm.length_squared() < 1.0e-12 {
                        continue;
                    }
                    let nrm = nrm.normalize();
                    let d = nrm.dot(pts[i]);
                    let (mut pos, mut neg) = (false, false);
                    for p in &pts {
                        let s = nrm.dot(*p) - d;
                        if s > 1.0e-4 {
                            pos = true;
                        } else if s < -1.0e-4 {
                            neg = true;
                        }
                        if pos && neg {
                            break;
                        }
                    }
                    if pos && neg {
                        continue;
                    }
                    let (nrm, d) = if pos { (-nrm, -d) } else { (nrm, d) };
                    if !planes
                        .iter()
                        .any(|(pn, pd)| pn.dot(nrm) > 0.9999 && (pd - d).abs() < 1.0e-3)
                    {
                        planes.push((nrm, d));
                    }
                }
            }
        }
        if planes.len() < 4 {
            return None;
        }
        let mut min = pts[0];
        let mut max = pts[0];
        for p in &pts {
            min = min.min(*p);
            max = max.max(*p);
        }
        let pad = (max - min).max_element().max(1.0) * 2.0;
        let mut poly = Self::from_aabb(min - Vec3::splat(pad), max + Vec3::splat(pad));
        for (nrm, d) in planes {
            if !poly.clip(nrm, d, false, -1) {
                return None;
            }
        }
        Some(poly)
    }

    /// Keep the half-space `n . x <= d`. The new cap face is tagged `interior` and
    /// `neighbor`. Returns `false` when the polyhedron becomes empty.
    pub fn clip(&mut self, n: Vec3, d: f32, cap_interior: bool, cap_neighbor: i32) -> bool {
        let mut out_faces: Vec<Face> = Vec::with_capacity(self.faces.len() + 1);
        let mut cut_pts: Vec<Vec3> = Vec::new();
        let mut any_cut = false;
        for f in &self.faces {
            let m = f.verts.len();
            let mut poly: Vec<Vec3> = Vec::with_capacity(m + 2);
            for i in 0..m {
                let a = f.verts[i];
                let b = f.verts[(i + 1) % m];
                let sa = n.dot(a) - d;
                let sb = n.dot(b) - d;
                if sa <= EPS {
                    poly.push(a);
                }
                if (sa < -EPS && sb > EPS) || (sa > EPS && sb < -EPS) {
                    let t = sa / (sa - sb);
                    let p = a + (b - a) * t;
                    poly.push(p);
                    cut_pts.push(p);
                    any_cut = true;
                }
                if sa.abs() <= EPS {
                    cut_pts.push(a);
                }
            }
            // Drop consecutive duplicates.
            poly.dedup_by(|a, b| a.distance_squared(*b) < 1.0e-10);
            if poly.len() >= 2 && poly[0].distance_squared(*poly.last().unwrap()) < 1.0e-10 {
                poly.pop();
            }
            if poly.len() >= 3 {
                out_faces.push(Face {
                    verts: poly,
                    interior: f.interior,
                    neighbor: f.neighbor,
                });
            }
        }
        if out_faces.len() < 3 {
            self.faces.clear();
            return false;
        }
        if any_cut {
            let mut uniq: Vec<Vec3> = Vec::new();
            for p in cut_pts {
                if !uniq.iter().any(|q| q.distance_squared(p) < 1.0e-8) {
                    uniq.push(p);
                }
            }
            if uniq.len() >= 3 {
                let mut c = Vec3::ZERO;
                for p in &uniq {
                    c += *p;
                }
                c /= uniq.len() as f32;
                let u = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
                let e1 = n.cross(u).normalize();
                let e2 = n.cross(e1);
                uniq.sort_by(|a, b| {
                    let aa = (*a - c).dot(e2).atan2((*a - c).dot(e1));
                    let bb = (*b - c).dot(e2).atan2((*b - c).dot(e1));
                    aa.partial_cmp(&bb).unwrap_or(std::cmp::Ordering::Equal)
                });
                out_faces.push(Face {
                    verts: uniq,
                    interior: cap_interior,
                    neighbor: cap_neighbor,
                });
            }
        }
        if out_faces.len() < 4 {
            self.faces.clear();
            return false;
        }
        self.faces = out_faces;
        true
    }

    pub fn unique_vertices(&self) -> Vec<Vec3> {
        let mut out: Vec<Vec3> = Vec::new();
        for f in &self.faces {
            for v in &f.verts {
                if !out.iter().any(|q| q.distance_squared(*v) < 1.0e-8) {
                    out.push(*v);
                }
            }
        }
        out
    }

    pub fn aabb(&self) -> (Vec3, Vec3) {
        let mut mn = Vec3::splat(f32::MAX);
        let mut mx = Vec3::splat(f32::MIN);
        for f in &self.faces {
            for v in &f.verts {
                mn = mn.min(*v);
                mx = mx.max(*v);
            }
        }
        (mn, mx)
    }

    pub fn max_distance_from(&self, p: Vec3) -> f32 {
        let mut m = 0.0f32;
        for f in &self.faces {
            for v in &f.verts {
                m = m.max(v.distance(p));
            }
        }
        m
    }

    /// Outward plane `(normal, d)` for every face.
    pub fn planes(&self) -> Vec<(Vec3, f32)> {
        self.faces
            .iter()
            .map(|f| {
                let (n, _) = f.normal_and_area();
                (n, n.dot(f.verts[0]))
            })
            .collect()
    }

    pub fn mass_props(&self) -> MassProps {
        let mut ref_p = Vec3::ZERO;
        let mut cnt = 0.0;
        for f in &self.faces {
            for v in &f.verts {
                ref_p += *v;
                cnt += 1.0;
            }
        }
        if cnt > 0.0 {
            ref_p /= cnt;
        }
        let mut vol = 0.0f32;
        let mut cen = Vec3::ZERO;
        let mut cov = Mat3::ZERO;
        for f in &self.faces {
            let a = f.verts[0] - ref_p;
            for i in 1..f.verts.len() - 1 {
                let b = f.verts[i] - ref_p;
                let c = f.verts[i + 1] - ref_p;
                let v = a.dot(b.cross(c)) / 6.0;
                vol += v;
                cen += (a + b + c) * (v * 0.25);
                // Tetra (0,a,b,c): int x x^T = V/20 (sum x_i x_i^T + (sum x_i)(sum x_i)^T)
                let s = a + b + c;
                let outer = |p: Vec3, q: Vec3| {
                    Mat3::from_cols(p * q.x, p * q.y, p * q.z)
                };
                let m = outer(a, a) + outer(b, b) + outer(c, c) + outer(s, s);
                cov += m * (v / 20.0);
            }
        }
        if vol.abs() < 1.0e-12 {
            return MassProps {
                volume: 0.0,
                centroid: ref_p,
                inertia: Mat3::IDENTITY * 1.0e-6,
            };
        }
        let c_rel = cen / vol;
        let outer = |p: Vec3, q: Vec3| Mat3::from_cols(p * q.x, p * q.y, p * q.z);
        let cov_c = cov - outer(c_rel, c_rel) * vol;
        let tr = cov_c.x_axis.x + cov_c.y_axis.y + cov_c.z_axis.z;
        let inertia = Mat3::IDENTITY * tr - cov_c;
        MassProps {
            volume: vol,
            centroid: ref_p + c_rel,
            inertia,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_mass_props_match_analytic() {
        let p = ConvexPoly::from_aabb(Vec3::new(-1.0, -0.5, -0.25), Vec3::new(1.0, 0.5, 0.25));
        let m = p.mass_props();
        assert!((m.volume - 1.0).abs() < 1e-4, "volume {}", m.volume);
        assert!(m.centroid.length() < 1e-4);
        // Box 2 x 1 x 0.5, unit density: Ixx = V/12 (h^2 + d^2)
        let ixx = 1.0 / 12.0 * (1.0 + 0.25);
        assert!((m.inertia.x_axis.x - ixx).abs() < 1e-4, "ixx {}", m.inertia.x_axis.x);
    }

    #[test]
    fn clip_halves_volume_and_tags_cap() {
        let mut p = ConvexPoly::from_aabb(Vec3::splat(-1.0), Vec3::splat(1.0));
        assert!(p.clip(Vec3::X, 0.0, true, 7));
        let m = p.mass_props();
        assert!((m.volume - 4.0).abs() < 1e-3, "volume {}", m.volume);
        assert!(p.faces.iter().any(|f| f.interior && f.neighbor == 7));
        assert!(!p.clip(Vec3::X, -2.0, true, 1), "fully clipped is empty");
    }

    #[test]
    fn hull_of_cube_points() {
        let mut pts = Vec::new();
        for i in 0..8 {
            pts.push(Vec3::new((i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32));
        }
        let h = ConvexPoly::from_points(&pts, 32).unwrap();
        assert!((h.mass_props().volume - 1.0).abs() < 1e-3);
    }
}

