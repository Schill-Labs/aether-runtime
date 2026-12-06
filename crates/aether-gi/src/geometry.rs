use crate::{codes, unit, valid_position, GiError, MAX_COORD};
use glam::{DVec2, DVec3, Vec3};

/// A normalized world-space ray with an inclusive distance interval in meters.
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub(crate) origin: Vec3,
    pub(crate) direction: Vec3,
    pub(crate) min: f32,
    pub(crate) max: f32,
}

impl Ray {
    pub fn new(origin: Vec3, direction: Vec3, min: f32, max: f32) -> Result<Self, GiError> {
        let error = GiError::new(
            codes::GI_QUERY,
            "invalid ray origin, direction, or interval",
        );
        let direction = unit(direction).ok_or(error)?;
        if !valid_position(origin)
            || !min.is_finite()
            || min < 0.0
            || max < min
            || !max.is_finite()
            || max > 2.0 * MAX_COORD
        {
            return Err(error);
        }
        Ok(Self {
            origin,
            direction,
            min,
            max,
        })
    }

    pub fn origin(self) -> Vec3 {
        self.origin
    }

    pub fn direction(self) -> Vec3 {
        self.direction
    }

    pub fn interval(self) -> [f32; 2] {
        [self.min, self.max]
    }

    pub fn at(self, distance: f32) -> Vec3 {
        self.origin + self.direction * distance
    }
}

/// The closest triangle hit. The normal faces against the incident ray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub triangle: usize,
    pub position: Vec3,
    pub normal: Vec3,
    pub distance: f32,
    /// Weights in input index order.
    pub barycentric: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    pub min: DVec3,
    pub max: DVec3,
}

impl Bounds {
    fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    pub fn distance_squared(self, p: DVec3) -> f64 {
        ((self.min - p).max(p - self.max).max(DVec3::ZERO)).length_squared()
    }

    pub fn ray_interval(self, ray: Ray, mut end: f64) -> Option<(f64, f64)> {
        let mut start = f64::from(ray.min);
        for axis in 0..3 {
            let origin = f64::from(ray.origin[axis]);
            let direction = f64::from(ray.direction[axis]);
            if direction == 0.0 {
                if origin < self.min[axis] || origin > self.max[axis] {
                    return None;
                }
                continue;
            }
            let a = (self.min[axis] - origin) / direction;
            let b = (self.max[axis] - origin) / direction;
            start = start.max(a.min(b));
            end = end.min(a.max(b));
            if start > end {
                return None;
            }
        }
        Some((start, end))
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Triangle {
    pub vertices: [DVec3; 3],
    pub normal: DVec3,
}

impl Triangle {
    fn x_crossing(self, y: f64, z: f64) -> Option<(f64, i64)> {
        if self.normal.x == 0.0 {
            return None;
        }
        let [a, b, c] = self.vertices.map(|v| DVec2::new(v.y - y, v.z - z));
        let orientation = self.normal.x.signum();
        let weight = |mut u: DVec2, mut v: DVec2| {
            if orientation < 0.0 {
                std::mem::swap(&mut u, &mut v);
            }
            let edge = u.perp_dot(v);
            // The half-open rule assigns an exact shared-edge crossing to one face.
            let inclusive = v.x > u.x || (v.x == u.x && v.y < u.y);
            (edge > 0.0 || (edge == 0.0 && inclusive)).then_some(edge)
        };
        let weights = DVec3::new(weight(b, c)?, weight(c, a)?, weight(a, b)?);
        let area = weights.element_sum();
        (area > 0.0).then(|| (self.point(weights / area).x, orientation as i64))
    }

    fn bounds(self) -> Bounds {
        let [a, b, c] = self.vertices;
        Bounds {
            min: a.min(b).min(c),
            max: a.max(b).max(c),
        }
    }

    pub fn point(self, barycentric: DVec3) -> DVec3 {
        let [a, b, c] = self.vertices;
        a + (b - a) * barycentric.y + (c - a) * barycentric.z
    }

    // Closest point on the plane if interior, otherwise the closest edge segment.
    fn closest(self, p: DVec3) -> (f64, DVec3) {
        let [a, b, c] = self.vertices;
        let cross = (b - a).cross(c - a);
        let n = cross.length();
        let y = (p - a).cross(c - a).dot(self.normal) / n;
        let z = (b - a).cross(p - a).dot(self.normal) / n;
        let bary = DVec3::new(1.0 - y - z, y, z);
        if bary.min_element() >= 0.0 {
            return (p.distance_squared(self.point(bary)), bary);
        }

        let mut best = (f64::INFINITY, DVec3::ZERO);
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let edge = self.vertices[j] - self.vertices[i];
            let t = ((p - self.vertices[i]).dot(edge) / edge.length_squared()).clamp(0.0, 1.0);
            let squared = p.distance_squared(self.vertices[i] + edge * t);
            if squared < best.0 {
                let mut bary = DVec3::ZERO;
                bary[i] = 1.0 - t;
                bary[j] = t;
                best = (squared, bary);
            }
        }
        best
    }

    // Project into the dominant-axis ray frame so shared edges use the same edge equations.
    fn intersect(self, ray: Ray, max: f64) -> Option<(f64, DVec3)> {
        let d = ray.direction.as_dvec3();
        let kz = d.abs().max_position();
        let kx = (kz + 1) % 3;
        let ky = (kz + 2) % 3;
        let [a, b, c] = self.vertices.map(|v| {
            let v = v - ray.origin.as_dvec3();
            DVec3::new(
                v[kx] - (d[kx] / d[kz]) * v[kz],
                v[ky] - (d[ky] / d[kz]) * v[kz],
                v[kz] / d[kz],
            )
        });
        let w = DVec3::new(
            b.x * c.y - b.y * c.x,
            c.x * a.y - c.y * a.x,
            a.x * b.y - a.y * b.x,
        );
        if w.min_element() < 0.0 && w.max_element() > 0.0 {
            return None;
        }
        let det = w.element_sum();
        if det == 0.0 {
            return None;
        }
        let bary = w / det;
        let t = bary.dot(DVec3::new(a.z, b.z, c.z));
        (t >= f64::from(ray.min) && t <= max).then_some((t, bary))
    }
}

#[derive(Debug)]
struct Node {
    bounds: Bounds,
    kind: NodeKind,
}

#[derive(Debug)]
enum NodeKind {
    Leaf(std::ops::Range<usize>),
    Split(usize, usize),
}

/// Validated indexed triangle geometry, with a deterministic closest-point and ray BVH.
#[derive(Debug)]
pub struct Mesh {
    pub(crate) triangles: Vec<Triangle>,
    pub(crate) indices: Vec<[u32; 3]>,
    order: Vec<usize>,
    nodes: Vec<Node>,
}

impl Mesh {
    /// Geometry uses metres. Empty geometry, invalid indices and zero-area faces are rejected.
    pub fn new(vertices: &[Vec3], indices: &[[u32; 3]]) -> Result<Self, GiError> {
        let error = GiError::new(
            codes::GI_MESH,
            "empty mesh, invalid coordinates or indices, or degenerate triangle",
        );
        if indices.is_empty() || !vertices.iter().copied().all(valid_position) {
            return Err(error);
        }
        let mut triangles = Vec::with_capacity(indices.len());
        for &[a, b, c] in indices {
            let get = |i: u32| vertices.get(i as usize).map(|v| v.as_dvec3()).ok_or(error);
            let [a, b, c] = [get(a)?, get(b)?, get(c)?];
            let normal = (b - a).cross(c - a).try_normalize().ok_or(error)?;
            triangles.push(Triangle {
                vertices: [a, b, c],
                normal,
            });
        }
        let mut mesh = Self {
            triangles,
            indices: indices.to_vec(),
            order: (0..indices.len()).collect(),
            nodes: Vec::new(),
        };
        mesh.build(0..indices.len());
        Ok(mesh)
    }

    fn build(&mut self, range: std::ops::Range<usize>) -> usize {
        let bounds = self.order[range.clone()]
            .iter()
            .map(|&i| self.triangles[i].bounds())
            .reduce(Bounds::union)
            .unwrap();
        let node = self.nodes.len();
        self.nodes.push(Node {
            bounds,
            kind: NodeKind::Leaf(range.clone()),
        });
        if range.len() > 4 {
            let axis = (bounds.max - bounds.min).max_position();
            let middle = range.len() / 2;
            self.order[range.clone()].select_nth_unstable_by(middle, |&a, &b| {
                let axis_center = |i: usize| {
                    let b = self.triangles[i].bounds();
                    b.min[axis] + b.max[axis]
                };
                axis_center(a).total_cmp(&axis_center(b)).then(a.cmp(&b))
            });
            let middle = middle + range.start;
            let left = self.build(range.start..middle);
            let right = self.build(middle..range.end);
            self.nodes[node].kind = NodeKind::Split(left, right);
        }
        node
    }

    pub(crate) fn bounds(&self) -> Bounds {
        self.nodes[0].bounds
    }

    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    pub(crate) fn x_crossings(&self, y: f64, z: f64, out: &mut Vec<(f64, i64)>) {
        out.clear();
        self.collect_x_crossings(0, y, z, out);
        out.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    }

    fn collect_x_crossings(&self, node: usize, y: f64, z: f64, out: &mut Vec<(f64, i64)>) {
        let Node { bounds, kind } = &self.nodes[node];
        if y < bounds.min.y || y > bounds.max.y || z < bounds.min.z || z > bounds.max.z {
            return;
        }
        match kind {
            NodeKind::Leaf(range) => {
                out.extend(
                    self.order[range.clone()]
                        .iter()
                        .filter_map(|&i| self.triangles[i].x_crossing(y, z)),
                );
            }
            NodeKind::Split(left, right) => {
                self.collect_x_crossings(*left, y, z, out);
                self.collect_x_crossings(*right, y, z, out);
            }
        }
    }

    // Median splits limit tree depth to the bit width of usize.
    fn search(
        &self,
        max: f64,
        bound: impl Fn(Bounds, f64) -> Option<f64>,
        mut visit: impl FnMut(usize, f64) -> Option<(f64, DVec3)>,
    ) -> Option<(usize, f64, DVec3)> {
        let mut best = None;
        let mut max = max;
        let mut stack = [(0, 0.0); usize::BITS as usize];
        stack[0] = (0, bound(self.bounds(), max)?);
        let mut count = 1;
        while count > 0 {
            count -= 1;
            let (index, distance) = stack[count];
            if distance > max {
                continue;
            }
            match &self.nodes[index].kind {
                NodeKind::Leaf(range) => {
                    for &i in &self.order[range.clone()] {
                        if let Some((d, bary)) = visit(i, max) {
                            if d < max || best.is_none_or(|(old, _, _)| i < old) {
                                best = Some((i, d, bary));
                                max = d;
                            }
                        }
                    }
                }
                NodeKind::Split(left, right) => {
                    let l = bound(self.nodes[*left].bounds, max);
                    let r = bound(self.nodes[*right].bounds, max);
                    for entry in if l <= r {
                        [(*right, r), (*left, l)]
                    } else {
                        [(*left, l), (*right, r)]
                    } {
                        if let (id, Some(d)) = entry {
                            stack[count] = (id, d);
                            count += 1;
                        }
                    }
                }
            }
        }
        best
    }

    pub(crate) fn closest(
        &self,
        p: DVec3,
        max: f64,
        accept: impl Fn(usize) -> bool,
    ) -> Option<(usize, f64, DVec3)> {
        self.search(
            max,
            |b, max| {
                let d = b.distance_squared(p);
                (d <= max).then_some(d)
            },
            |i, max| {
                if !accept(i) {
                    return None;
                }
                let (d, bary) = self.triangles[i].closest(p);
                (d <= max).then_some((d, bary))
            },
        )
    }

    pub fn trace(&self, ray: Ray) -> Option<Hit> {
        let (i, t, bary) = self.search(
            f64::from(ray.max),
            |b, max| b.ray_interval(ray, max).map(|(near, _)| near),
            |i, max| self.triangles[i].intersect(ray, max),
        )?;
        let triangle = self.triangles[i];
        let normal = triangle.normal.as_vec3();
        Some(Hit {
            triangle: i,
            position: triangle.point(bary).as_vec3(),
            normal: if normal.dot(ray.direction) > 0.0 {
                -normal
            } else {
                normal
            },
            distance: t as f32,
            barycentric: bary.as_vec3(),
        })
    }
}
