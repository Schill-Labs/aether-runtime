use std::collections::BTreeMap;

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::{cut, Error, LIMIT, MAX_OPERATIONS, MAX_PIECES, MAX_TRIANGLES, MESH};

/// Indexed surface topology with independent UVs at each triangle corner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mesh {
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<Triangle>,
}

/// Counterclockwise as seen from outside the solid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Triangle {
    pub indices: [u32; 3],
    pub uv: [[f64; 2]; 3],
    pub material: u32,
    pub interior: bool,
}

impl Mesh {
    /// Checks indexed topology, attributes, and winding of closed solid shells.
    pub fn validate(&self) -> Result<(), Error> {
        let eps = self.extent()? * 1e-10;
        Solid::source(self).components(eps, MESH)?;
        Ok(())
    }

    pub(crate) fn extent(&self) -> Result<f64, Error> {
        if self.positions.len() > MAX_TRIANGLES || self.triangles.len() > MAX_TRIANGLES {
            return Err(Error::new(
                LIMIT,
                "mesh exceeds the vertex or triangle limit",
            ));
        }
        let Some(&first) = self.positions.first() else {
            return Err(Error::new(MESH, "mesh has no positions"));
        };
        let mut min = DVec3::from(first);
        let mut max = min;
        for &position in &self.positions {
            let point = DVec3::from(position);
            if !valid_position(point) {
                return Err(Error::new(
                    MESH,
                    "position must be finite and within ±1e12 units",
                ));
            }
            min = min.min(point);
            max = max.max(point);
        }
        let extent = (max - min).max_element();
        if extent == 0.0 || self.triangles.is_empty() {
            return Err(Error::new(
                MESH,
                "mesh must have nonzero extent and a surface",
            ));
        }
        Ok(extent)
    }

    pub(crate) fn point(&self, id: u32) -> DVec3 {
        self.positions[id as usize].into()
    }

    pub(crate) fn signed_volume(&self) -> f64 {
        let origin = DVec3::from(self.positions[0]);
        self.triangles
            .iter()
            .map(|triangle| {
                let [a, b, c] = triangle.indices.map(|id| self.point(id) - origin);
                a.dot(b.cross(c))
            })
            .sum::<f64>()
            / 6.0
    }
}

pub(crate) fn valid_position(point: DVec3) -> bool {
    point.is_finite() && point.abs().max_element() <= 1e12
}

pub(crate) fn edge(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

#[derive(Clone, Copy)]
pub(crate) struct Seam {
    pub(crate) cut: usize,
    pub(crate) negative: bool,
}

#[derive(Clone)]
pub(crate) struct Solid {
    pub(crate) mesh: Mesh,
    pub(crate) seams: Vec<Option<Seam>>,
}

impl Solid {
    pub(crate) fn source(mesh: &Mesh) -> Self {
        Self {
            mesh: mesh.clone(),
            seams: vec![None; mesh.triangles.len()],
        }
    }

    pub(crate) fn empty() -> Self {
        Self {
            mesh: Mesh {
                positions: Vec::new(),
                triangles: Vec::new(),
            },
            seams: Vec::new(),
        }
    }

    pub(crate) fn with_positions(positions: Vec<[f64; 3]>) -> Self {
        Self {
            mesh: Mesh {
                positions,
                triangles: Vec::new(),
            },
            seams: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, triangle: Triangle, seam: Option<Seam>) {
        self.mesh.triangles.push(triangle);
        self.seams.push(seam);
    }

    pub(crate) fn compact(&mut self) {
        let mut remap = vec![u32::MAX; self.mesh.positions.len()];
        let mut positions = Vec::new();
        for triangle in &mut self.mesh.triangles {
            remap_triangle(triangle, &mut remap, &self.mesh.positions, &mut positions);
        }
        self.mesh.positions = positions;
    }

    pub(crate) fn components(&self, eps: f64, code: &'static str) -> Result<Vec<Self>, Error> {
        let mesh = &self.mesh;
        let mut edges = BTreeMap::new();
        let mut adjacency = vec![[usize::MAX; 3]; mesh.triangles.len()];
        let mut incidence = vec![0; mesh.positions.len()];
        for (i, triangle) in mesh.triangles.iter().enumerate() {
            let ids = triangle.indices;
            if ids.iter().any(|&id| id as usize >= mesh.positions.len())
                || triangle.uv.iter().flatten().any(|value| !value.is_finite())
            {
                return Err(Error::new(
                    code,
                    format!("invalid index or UV in triangle {i}"),
                ));
            }
            let [a, b, c] = ids.map(|id| mesh.point(id));
            if (b - a).cross(c - a).length() <= eps * eps {
                return Err(Error::new(code, format!("degenerate triangle {i}")));
            }
            for k in 0..3 {
                let (a, b) = (ids[k], ids[(k + 1) % 3]);
                incidence[a as usize] += 1;
                let entry = edges.entry(edge(a, b)).or_insert((a, i, k));
                let (first, other, slot) = *entry;
                if other != i {
                    if a == first || adjacency[other][slot] != usize::MAX {
                        return Err(Error::new(
                            code,
                            format!("inconsistent winding or non-manifold edge {a}/{b}"),
                        ));
                    }
                    adjacency[other][slot] = i;
                    adjacency[i][k] = other;
                }
            }
        }
        if adjacency.iter().flatten().any(|&face| face == usize::MAX) {
            return Err(Error::new(code, "open boundary in mesh"));
        }

        for (i, triangle) in mesh.triangles.iter().enumerate() {
            for (slot, &vertex) in triangle.indices.iter().enumerate() {
                let count = std::mem::take(&mut incidence[vertex as usize]);
                if count == 0 {
                    continue;
                }
                let mut next = adjacency[i][slot];
                let mut visited = 1;
                while next != i && visited < count {
                    let outgoing = mesh.triangles[next]
                        .indices
                        .iter()
                        .position(|&id| id == vertex)
                        .unwrap();
                    next = adjacency[next][outgoing];
                    visited += 1;
                }
                if visited != count || next != i {
                    return Err(Error::new(code, format!("non-manifold vertex {vertex}")));
                }
            }
        }

        let mut visited = vec![false; mesh.triangles.len()];
        let mut remap = vec![u32::MAX; mesh.positions.len()];
        let mut parts = Vec::new();
        let mut cavities = Vec::new();
        for start in 0..mesh.triangles.len() {
            if std::mem::replace(&mut visited[start], true) {
                continue;
            }
            let mut part = Self::empty();
            let mut pending = vec![start];
            while let Some(i) = pending.pop() {
                let mut triangle = mesh.triangles[i].clone();
                remap_triangle(
                    &mut triangle,
                    &mut remap,
                    &mesh.positions,
                    &mut part.mesh.positions,
                );
                part.push(triangle, self.seams[i]);
                for &neighbor in &adjacency[i] {
                    if !std::mem::replace(&mut visited[neighbor], true) {
                        pending.push(neighbor);
                    }
                }
            }
            let volume = part.mesh.signed_volume();
            if !volume.is_finite() || volume.abs() <= eps.powi(3) {
                return Err(Error::new(code, "shell must enclose a measurable volume"));
            }
            if volume > 0.0 {
                parts.push((volume, part));
            } else {
                cavities.push((volume, part));
            }
            if parts.len() + cavities.len() > MAX_PIECES {
                return Err(Error::new(LIMIT, "too many connected shells"));
            }
        }

        let mut budget = MAX_OPERATIONS;
        for (volume, mut cavity) in cavities {
            let point = cavity.mesh.point(0);
            let mut owner = None;
            let mut smallest = f64::INFINITY;
            for (id, (outer_volume, outer)) in parts.iter().enumerate() {
                if *outer_volume <= -volume || *outer_volume >= smallest {
                    continue;
                }
                cut::charge(&mut budget, outer.mesh.triangles.len())?;
                if contains(&outer.mesh, point) {
                    owner = Some(id);
                    smallest = *outer_volume;
                }
            }
            let id = owner
                .ok_or_else(|| Error::new(code, "inward shell needs an enclosing outward shell"))?;
            let outer = &mut parts[id].1;
            let offset = outer.mesh.positions.len() as u32;
            for triangle in &mut cavity.mesh.triangles {
                triangle.indices = triangle.indices.map(|index| index + offset);
            }
            outer.mesh.positions.append(&mut cavity.mesh.positions);
            outer.mesh.triangles.append(&mut cavity.mesh.triangles);
            outer.seams.append(&mut cavity.seams);
        }
        let solids: Vec<_> = parts.into_iter().map(|(_, part)| part).collect();
        if solids
            .iter()
            .any(|part| part.mesh.signed_volume() <= eps.powi(3))
        {
            return Err(Error::new(
                code,
                "cavities must leave positive solid volume",
            ));
        }
        Ok(solids)
    }
}

fn contains(mesh: &Mesh, point: DVec3) -> bool {
    // Oriented solid angle cancels outside a shell and winds by 4π inside.
    let half_angle: f64 = mesh
        .triangles
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle
                .indices
                .map(|id| (mesh.point(id) - point).normalize());
            a.dot(b.cross(c))
                .atan2(1.0 + a.dot(b) + b.dot(c) + c.dot(a))
        })
        .sum();
    half_angle > std::f64::consts::PI
}

fn remap_triangle(
    triangle: &mut Triangle,
    remap: &mut [u32],
    source: &[[f64; 3]],
    positions: &mut Vec<[f64; 3]>,
) {
    for id in &mut triangle.indices {
        let slot = &mut remap[*id as usize];
        if *slot == u32::MAX {
            *slot = positions.len() as u32;
            positions.push(source[*id as usize]);
        }
        *id = *slot;
    }
}
