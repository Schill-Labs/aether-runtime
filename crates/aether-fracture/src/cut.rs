use std::collections::{BTreeMap, VecDeque};

use glam::{DVec2, DVec3};
use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};

use crate::mesh::{edge, valid_position, Seam, Solid};
use crate::{Error, Interior, Triangle, CUT, LIMIT, MAX_TRIANGLES, SETTINGS};

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    point: DVec3,
    normal: DVec3,
    u: DVec3,
    v: DVec3,
}

impl Frame {
    pub(crate) fn new(point: DVec3, normal: DVec3) -> Result<Self, Error> {
        let scale = normal.abs().max_element();
        if !valid_position(point) || !normal.is_finite() || scale == 0.0 {
            return Err(Error::new(
                SETTINGS,
                "plane needs a finite, in-range point and nonzero finite normal",
            ));
        }
        let normal = (normal / scale).normalize();
        let axis = if normal.x.abs() < 0.8 {
            DVec3::X
        } else {
            DVec3::Y
        };
        let u = axis.cross(normal).normalize();
        let v = normal.cross(u);
        Ok(Self {
            point,
            normal,
            u,
            v,
        })
    }

    pub(crate) fn project(&self, point: DVec3) -> DVec2 {
        self.project_relative(point, self.point)
    }

    pub(crate) fn project_relative(&self, point: DVec3, origin: DVec3) -> DVec2 {
        let delta = point - origin;
        DVec2::new(delta.dot(self.u), delta.dot(self.v))
    }

    fn distances(&self, solid: &Solid, eps: f64) -> Vec<f64> {
        solid
            .mesh
            .positions
            .iter()
            .map(|&p| {
                let distance = (DVec3::from(p) - self.point).dot(self.normal);
                if distance.abs() <= eps {
                    0.0
                } else {
                    distance
                }
            })
            .collect()
    }

    pub(crate) fn split(
        self,
        solid: &Solid,
        cut: usize,
        interior: Interior,
        eps: f64,
    ) -> Result<Option<(Solid, Solid)>, Error> {
        let distances = self.distances(solid, eps);
        if !distances.iter().any(|&d| d < 0.0) || !distances.iter().any(|&d| d > 0.0) {
            return Ok(None);
        }
        let negative = self.clip(
            solid,
            &distances,
            Seam {
                cut,
                negative: true,
            },
            interior,
        )?;
        let positive = self.clip(
            solid,
            &distances,
            Seam {
                cut,
                negative: false,
            },
            interior,
        )?;
        Ok(Some((negative, positive)))
    }

    pub(crate) fn keep(
        self,
        solid: Solid,
        cut: usize,
        negative: bool,
        interior: Interior,
        eps: f64,
    ) -> Result<Solid, Error> {
        let distances = self.distances(&solid, eps);
        let sign = if negative { 1.0 } else { -1.0 };
        if !distances.iter().any(|&d| d * sign > 0.0) {
            return Ok(solid);
        }
        if !distances.iter().any(|&d| d * sign < 0.0) {
            return Ok(Solid::empty());
        }
        self.clip(&solid, &distances, Seam { cut, negative }, interior)
    }

    fn clip(
        self,
        solid: &Solid,
        distances: &[f64],
        seam: Seam,
        interior: Interior,
    ) -> Result<Solid, Error> {
        let mut clipped = Solid::with_positions(solid.mesh.positions.clone());
        let mut boundary = BTreeMap::new();
        let mut intersections = BTreeMap::new();
        let sign = if seam.negative { 1.0 } else { -1.0 };
        for (triangle, &provenance) in solid.mesh.triangles.iter().zip(&solid.seams) {
            let ds = triangle.indices.map(|id| sign * distances[id as usize]);
            if ds == [0.0; 3] {
                let [a, b, c] = triangle.indices.map(|id| solid.mesh.point(id));
                if (b - a).cross(c - a).dot(self.normal) * sign <= 0.0 {
                    continue;
                }
            }
            let mut polygon = [(0, [0.0; 2]); 4];
            let mut count = 0;
            for i in 0..3 {
                let j = (i + 1) % 3;
                let [a, b] = [triangle.indices[i], triangle.indices[j]];
                if ds[i] <= 0.0 {
                    polygon[count] = (a, triangle.uv[i]);
                    count += 1;
                }
                if (ds[i] < 0.0 && ds[j] > 0.0) || (ds[i] > 0.0 && ds[j] < 0.0) {
                    let key = edge(a, b);
                    let id = *intersections.entry(key).or_insert_with(|| {
                        let (lo, hi) = key;
                        let d = distances[lo as usize];
                        let t = d / (d - distances[hi as usize]);
                        let p = solid.mesh.point(lo).lerp(solid.mesh.point(hi), t);
                        let id = clipped.mesh.positions.len() as u32;
                        clipped.mesh.positions.push(p.into());
                        id
                    });
                    let t = ds[i] / (ds[i] - ds[j]);
                    let uv = std::array::from_fn(|k| {
                        triangle.uv[i][k] * (1.0 - t) + triangle.uv[j][k] * t
                    });
                    polygon[count] = (id, uv);
                    count += 1;
                }
            }
            if count < 3 {
                continue;
            }
            let polygon = &polygon[..count];
            for i in 0..count {
                let a = polygon[i].0;
                let b = polygon[(i + 1) % count].0;
                let on_plane = |id: u32| distances.get(id as usize).is_none_or(|&d| d == 0.0);
                if on_plane(a) && on_plane(b) {
                    let direction = if a < b { 1_i32 } else { -1 };
                    *boundary.entry(edge(a, b)).or_default() += direction;
                }
            }
            for pair in polygon[1..].windows(2) {
                let corners = [polygon[0], pair[0], pair[1]];
                clipped.push(
                    Triangle {
                        indices: corners.map(|corner| corner.0),
                        uv: corners.map(|corner| corner.1),
                        ..*triangle
                    },
                    provenance,
                );
            }
        }
        boundary.retain(|_, direction| *direction != 0);
        self.cap(&mut clipped, &boundary, seam, interior)?;
        if clipped.mesh.triangles.len() > MAX_TRIANGLES {
            return Err(Error::new(LIMIT, "too many triangles in a clipped piece"));
        }
        clipped.compact();
        Ok(clipped)
    }

    fn cap(
        self,
        solid: &mut Solid,
        boundary: &BTreeMap<(u32, u32), i32>,
        seam: Seam,
        interior: Interior,
    ) -> Result<(), Error> {
        let Some((&(first, _), _)) = boundary.first_key_value() else {
            return Ok(());
        };
        let origin = solid.mesh.point(first);
        let mut cdt = ConstrainedDelaunayTriangulation::<Point2<f64>>::new();
        let mut handles = BTreeMap::new();
        let mut vertices = Vec::new();
        for (&(a, b), &direction) in boundary {
            if direction.abs() != 1 {
                return Err(Error::new(CUT, "non-manifold section edge"));
            }
            for id in [a, b] {
                let (_, degree) = match handles.entry(id) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let p = self.project_relative(solid.mesh.point(id), origin);
                        let handle = cdt
                            .insert(Point2::new(p.x, p.y))
                            .map_err(|e| Error::new(CUT, e.to_string()))?;
                        if handle.index() != vertices.len() {
                            return Err(Error::new(CUT, "coincident section vertices"));
                        }
                        vertices.push(id);
                        entry.insert((handle, 0_u32))
                    }
                };
                *degree += 1;
            }
        }
        if handles.values().any(|(_, degree)| *degree != 2) {
            return Err(Error::new(
                CUT,
                "section boundary does not form disjoint loops",
            ));
        }
        for &(a, b) in boundary.keys() {
            let from = handles[&a].0;
            let to = handles[&b].0;
            if !cdt.can_add_constraint(from, to)
                || !cdt.add_constraint(from, to)
                || !cdt.exists_constraint(from, to)
            {
                return Err(Error::new(CUT, "section edges intersect or overlap"));
            }
        }

        // Crossing a boundary flips parity, including across nested loops.
        let outer = cdt.outer_face();
        let mut inside = vec![None; cdt.num_all_faces()];
        inside[outer.fix().index()] = Some(false);
        let mut pending = VecDeque::from([outer]);
        while let Some(face) = pending.pop_front() {
            let Some(first) = face.adjacent_edge() else {
                continue;
            };
            let mut edge = first;
            loop {
                let neighbor = edge.rev().face();
                let parity = inside[face.fix().index()].unwrap() ^ edge.is_constraint_edge();
                let state = &mut inside[neighbor.fix().index()];
                match *state {
                    Some(previous) if previous != parity => {
                        return Err(Error::new(CUT, "inconsistent section parity"));
                    }
                    Some(_) => {}
                    None => {
                        *state = Some(parity);
                        pending.push_back(neighbor);
                    }
                }
                edge = edge.next();
                if edge == first {
                    break;
                }
            }
        }
        for face in cdt.inner_faces() {
            if inside[face.fix().index()] != Some(true) {
                continue;
            }
            let mut indices = face.vertices().map(|vertex| vertices[vertex.fix().index()]);
            if !seam.negative {
                indices.swap(1, 2);
            }
            let uv = indices
                .map(|id| (self.project(solid.mesh.point(id)) * interior.uv_per_unit).to_array());
            if uv.iter().flatten().any(|value| !value.is_finite()) {
                return Err(Error::new(SETTINGS, "interior UV projection overflowed"));
            }
            solid.push(
                Triangle {
                    indices,
                    uv,
                    material: interior.material,
                    interior: true,
                },
                Some(seam),
            );
        }
        Ok(())
    }
}

pub(crate) fn charge(budget: &mut usize, work: usize) -> Result<(), Error> {
    *budget = budget
        .checked_sub(work)
        .ok_or_else(|| Error::new(LIMIT, "authoring work budget exhausted"))?;
    Ok(())
}
