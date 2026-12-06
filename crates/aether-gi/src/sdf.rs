use crate::geometry::Bounds;
use crate::{codes, corners, grid_index, grid_len, GiError, Mesh};
use glam::{DVec3, Vec3};
use std::collections::BTreeMap;

const MAX_VOXELS: usize = 128 * 128 * 128;

/// Sign convention for a mesh field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistanceKind {
    /// Closed, consistently oriented, welded indexed shells. Oppositely wound inner shells create cavities.
    Solid,
    /// Open sheets and other triangle soups. All distances are nonnegative.
    Unsigned,
}

/// A dense mesh-local distance field with a one-voxel exterior border.
#[derive(Debug)]
pub struct MeshSdf {
    origin: DVec3,
    spacing: f64,
    dimensions: [usize; 3],
    values: Vec<f32>,
    bounds: Bounds,
}

impl MeshSdf {
    pub fn bake(
        mesh: &Mesh,
        kind: DistanceKind,
        longest_axis_cells: usize,
    ) -> Result<Self, GiError> {
        if !(2..=125).contains(&longest_axis_cells) {
            return Err(GiError::new(
                codes::GI_VOLUME,
                "mesh SDF requires 2 through 125 cells on its longest axis",
            ));
        }
        if kind == DistanceKind::Solid {
            let mut edges = BTreeMap::<(u32, u32), (usize, i64)>::new();
            for &[a, b, c] in &mesh.indices {
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    let edge = edges.entry((u.min(v), u.max(v))).or_default();
                    edge.0 += 1;
                    edge.1 += if u < v { 1 } else { -1 };
                }
            }
            if edges.values().any(|&edge| edge != (2, 0)) {
                return Err(GiError::new(
                    codes::GI_MESH,
                    "solid SDF requires each welded edge twice with opposite orientation",
                ));
            }
        }

        let bounds = mesh.bounds();
        let extent = bounds.max - bounds.min;
        let spacing = extent.max_element() / longest_axis_cells as f64;
        let origin = bounds.min - spacing;
        let dimensions = (extent / spacing)
            .to_array()
            .map(|n| n.min(longest_axis_cells as f64).ceil() as usize + 3);
        let mut values = Vec::with_capacity(grid_len(dimensions, MAX_VOXELS)?);
        let [width, height, depth] = dimensions;
        let mut crossings = Vec::new();
        for z in 0..depth {
            for y in 0..height {
                let mut p = origin + spacing * DVec3::new(0.0, y as f64, z as f64);
                if kind == DistanceKind::Solid {
                    mesh.x_crossings(p.y, p.z, &mut crossings);
                }
                let mut remaining = crossings.as_slice();
                let mut winding = 0;
                for x in 0..width {
                    p.x = origin.x + spacing * x as f64;
                    while let Some((&(t, orientation), rest)) = remaining.split_first() {
                        if t > p.x {
                            break;
                        }
                        winding += orientation;
                        remaining = rest;
                    }
                    let d = mesh.closest(p, f64::INFINITY, |_| true).unwrap().1.sqrt();
                    let inside = winding != 0 && d > 0.0 && bounds.distance_squared(p) == 0.0;
                    values.push(if inside { -d } else { d } as f32);
                }
            }
        }
        Ok(Self {
            origin,
            dimensions,
            spacing,
            values,
            bounds,
        })
    }

    /// First sample center, sample spacing and x-major dimensions.
    pub fn layout(&self) -> (glam::DVec3, f64, [usize; 3]) {
        (self.origin, self.spacing, self.dimensions)
    }

    pub fn values(&self) -> &[f32] {
        &self.values
    }

    /// Trilinear distance inside the grid, with an AABB and border distance bound outside.
    pub fn sample(&self, p: Vec3) -> Option<f32> {
        p.is_finite()
            .then(|| self.sample_local(p.as_dvec3()) as f32)
            .filter(|v| v.is_finite())
    }

    pub(crate) fn sample_local(&self, p: DVec3) -> f64 {
        let grid = (p - self.origin) / self.spacing;
        let last = DVec3::from_array(self.dimensions.map(|n| (n - 1) as f64));
        let clamped = grid.clamp(DVec3::ZERO, last);
        if clamped != grid {
            // Continue from the border using the distance function's unit Lipschitz bound.
            let outside = (grid - clamped).length() * self.spacing;
            let bound = self.bounds.distance_squared(p).sqrt();
            return bound.max(self.interpolate(clamped) - outside);
        }
        self.interpolate(clamped)
    }

    fn interpolate(&self, p: DVec3) -> f64 {
        let base = std::array::from_fn(|i| (p[i] as usize).min(self.dimensions[i] - 2));
        let frac = p - DVec3::from_array(base.map(|i| i as f64));
        corners(frac.as_vec3())
            .map(|(offset, w)| {
                let i = grid_index(
                    std::array::from_fn(|i| base[i] + offset[i]),
                    self.dimensions,
                );
                f64::from(self.values[i]) * f64::from(w)
            })
            .sum()
    }
}
