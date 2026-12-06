use crate::build::Triangle;
use crate::geometry::normal;
use glam::{DVec3, Vec3};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Default)]
struct Quadric([f64; 10]);

impl Quadric {
    fn terms([x, y, z, w]: [f64; 4]) -> [f64; 10] {
        [
            x * x,
            x * y,
            x * z,
            x * w,
            y * y,
            y * z,
            y * w,
            z * z,
            z * w,
            w * w,
        ]
    }

    fn add(&mut self, other: Self) {
        for (term, value) in self.0.iter_mut().zip(other.0) {
            *term += value;
        }
    }

    fn cost(self, point: DVec3) -> f64 {
        let [x, y, z] = point.to_array();
        let [a, b, c, d, e, f, g, h, i, j] = self.0;
        (a * x * x
            + e * y * y
            + h * z * z
            + j
            + 2.0 * (b * x * y + c * x * z + d * x + f * y * z + g * y + i * z))
            .max(0.0)
    }
}

#[derive(Default)]
struct Vertex {
    faces: BTreeSet<usize>,
    quadric: Quadric,
    radius: f64,
}

fn collapse_faces(
    faces: &[Option<Triangle>],
    from: u32,
    to: u32,
    from_vertex: &Vertex,
    to_vertex: &Vertex,
    positions: &[Vec3],
) -> Option<Vec<(usize, Option<Triangle>)>> {
    let mut link = BTreeMap::new();
    let mut material = None;
    for &index in &from_vertex.faces {
        let face = faces[index]?;
        if material
            .replace(face.material)
            .is_some_and(|id| id != face.material)
        {
            return None;
        }
        let i = face.vertices.iter().position(|&vertex| vertex == from)?;
        if link
            .insert(face.vertices[(i + 1) % 3], face.vertices[(i + 2) % 3])
            .is_some()
        {
            return None;
        }
    }
    // An interior vertex has one oriented cycle in its link. Open, nonmanifold and
    // disconnected vertex fans cannot be used as the source of a collapse.
    let mut current = to;
    for step in 0..link.len() {
        current = *link.get(&current)?;
        if current == to && step + 1 != link.len() {
            return None;
        }
    }
    if current != to || link.len() < 3 {
        return None;
    }
    let next = link[&to];
    let prev = *link.iter().find(|&(_, &v)| v == to)?.0;
    for &index in &to_vertex.faces {
        let face = faces[index]?;
        let shares_next = face.vertices.contains(&next);
        let shares_prev = face.vertices.contains(&prev);
        if !face.vertices.contains(&from)
            && (shares_next && shares_prev
                || face
                    .vertices
                    .iter()
                    .any(|&v| v != to && v != next && v != prev && link.contains_key(&v)))
        {
            return None;
        }
    }

    let mut edits = Vec::with_capacity(from_vertex.faces.len());
    for &index in &from_vertex.faces {
        let face = faces[index]?;
        if face.vertices.contains(&to) {
            edits.push((index, None));
            continue;
        }
        let vertices = face.vertices.map(|v| if v == from { to } else { v });
        let [a, b, c] = face.vertices.map(|v| positions[v as usize]);
        let [d, e, f] = vertices.map(|v| positions[v as usize]);
        let old = normal(a, b, c);
        let new = normal(d, e, f);
        if new.length_squared() == 0.0 || old.normalize().dot(new.normalize()) <= 0.1 {
            return None;
        }
        edits.push((index, Some(Triangle { vertices, ..face })));
    }
    Some(edits)
}

pub(crate) fn simplify(
    triangles: Vec<Triangle>,
    positions: &[Vec3],
    locked: &BTreeSet<u32>,
    budget: f64,
) -> (Vec<Triangle>, f64) {
    let mut vertices = BTreeMap::<u32, Vertex>::new();
    let origin = positions[triangles[0].vertices[0] as usize].as_dvec3();
    for (index, face) in triangles.iter().enumerate() {
        let [a, b, c] = face.vertices.map(|v| positions[v as usize]);
        let n = normal(a, b, c).normalize();
        let quadric = Quadric(Quadric::terms([
            n.x,
            n.y,
            n.z,
            -n.dot(a.as_dvec3() - origin),
        ]));
        for vertex in face.vertices {
            let data = vertices.entry(vertex).or_default();
            data.faces.insert(index);
            data.quadric.add(quadric);
        }
    }

    let target = triangles.len().div_ceil(2);
    let mut count = triangles.len();
    let mut faces: Vec<_> = triangles.into_iter().map(Some).collect();
    let mut error: f64 = 0.0;
    while count > target {
        let mut edges = BTreeSet::new();
        for face in faces.iter().flatten() {
            for (a, b) in face.edges() {
                if !locked.contains(&a) {
                    edges.insert((a, b));
                }
                if !locked.contains(&b) {
                    edges.insert((b, a));
                }
            }
        }
        let mut candidates = Vec::new();
        for (from, to) in edges {
            let a = positions[from as usize].as_dvec3();
            let b = positions[to as usize].as_dvec3();
            let travel = a.distance(b) * (1.0 + 8.0 * f64::EPSILON);
            let radius = (vertices[&from].radius + travel).next_up();
            // Each endpoint is retained verbatim. Summed travel bounds every original
            // vertex assigned to it, and barycentric correspondence bounds the faces.
            if radius <= budget {
                let mut q = vertices[&from].quadric;
                q.add(vertices[&to].quadric);
                candidates.push((q.cost(b - origin), radius, from, to));
            }
        }
        candidates.sort_unstable_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.total_cmp(&b.1))
                .then_with(|| (a.2, a.3).cmp(&(b.2, b.3)))
        });
        let mut touched = BTreeSet::new();
        let before = count;
        for (_, radius, from, to) in candidates {
            if count <= target {
                break;
            }
            if touched.contains(&from) || touched.contains(&to) {
                continue;
            }
            let Some(edits) = collapse_faces(
                &faces,
                from,
                to,
                &vertices[&from],
                &vertices[&to],
                positions,
            ) else {
                continue;
            };
            for (index, replacement) in edits {
                for vertex in faces[index].expect("live face").vertices {
                    touched.insert(vertex);
                    vertices
                        .get_mut(&vertex)
                        .expect("live vertex")
                        .faces
                        .remove(&index);
                }
                if let Some(replacement) = replacement {
                    for vertex in replacement.vertices {
                        vertices
                            .get_mut(&vertex)
                            .expect("live vertex")
                            .faces
                            .insert(index);
                    }
                } else {
                    count -= 1;
                }
                faces[index] = replacement;
            }
            let source = vertices.remove(&from).expect("collapse source");
            let destination = vertices.get_mut(&to).expect("collapse destination");
            destination.radius = destination.radius.max(radius);
            destination.quadric.add(source.quadric);
            error = error.max(radius);
            touched.insert(to);
        }
        if count == before {
            break;
        }
    }
    (faces.into_iter().flatten().collect(), error)
}
