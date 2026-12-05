use crate::geometry::Bounds;
use crate::{codes, corners, grid_index, grid_len, unit, valid_position, GiError, MeshSdf, Ray};
use glam::{DQuat, DVec3, IVec3, Quat, Vec3};
use std::sync::Arc;

const FAR: f32 = 8.0e9;
const HALF_DIAGONAL: f32 = 0.866_025_4;

/// A reusable mesh SDF placed with a rigid transform and positive uniform scale.
#[derive(Debug)]
pub struct SdfInstance {
    field: Arc<MeshSdf>,
    translation: DVec3,
    inverse_rotation: DQuat,
    scale: f64,
}

impl SdfInstance {
    pub fn new(
        field: Arc<MeshSdf>,
        translation: Vec3,
        rotation: Quat,
        scale: f32,
    ) -> Result<Self, GiError> {
        let rotation = rotation.as_dquat();
        let radius = (field.layout().1 * field.layout().2.into_iter().max().unwrap() as f64)
            * f64::from(scale);
        if !valid_position(translation)
            || !rotation.is_finite()
            || (rotation.length_squared() - 1.0).abs() > 1.0e-4
            || !scale.is_finite()
            || scale <= 0.0
            || !(1.0e-8..=1.0e9).contains(&radius)
        {
            return Err(GiError::new(
                codes::GI_VOLUME,
                "invalid SDF instance translation, rotation, or scaled extent",
            ));
        }
        Ok(Self {
            field,
            translation: translation.as_dvec3(),
            inverse_rotation: rotation.normalize().conjugate(),
            scale: f64::from(scale),
        })
    }

    fn sample(&self, p: DVec3) -> f64 {
        let local = self.inverse_rotation * (p - self.translation) / self.scale;
        self.scale * self.field.sample_local(local)
    }
}

/// One camera-relative clipmap level, backed by a world-indexed ring.
#[derive(Debug)]
pub struct ClipLevel {
    origin: IVec3,
    edge: i32,
    spacing: f32,
    values: Vec<f32>,
}

impl ClipLevel {
    /// Minimum covered integer cell, in world grid coordinates.
    pub fn origin_cell(&self) -> IVec3 {
        self.origin
    }

    pub fn spacing(&self) -> f32 {
        self.spacing
    }

    pub fn edge(&self) -> u32 {
        self.edge as u32
    }

    /// X-major ring storage. Wrap each world grid coordinate by the level edge to index.
    pub fn values(&self) -> &[f32] {
        &self.values
    }

    fn ring_index(&self, p: IVec3) -> usize {
        let dim = self.edge as usize;
        grid_index(
            (p & (self.edge - 1)).to_array().map(|i| i as usize),
            [dim; 3],
        )
    }

    fn bounds(&self) -> Bounds {
        let spacing = f64::from(self.spacing);
        Bounds {
            min: self.origin.as_dvec3() * spacing,
            max: (self.origin + self.edge - 1).as_dvec3() * spacing,
        }
    }

    fn sample(&self, p: DVec3) -> Option<f32> {
        let grid = p / f64::from(self.spacing);
        let end = self.origin + self.edge - 1;
        if grid.cmplt(self.origin.as_dvec3()).any() || grid.cmpgt(end.as_dvec3()).any() {
            return None;
        }
        let base = grid.floor().as_ivec3().min(end - 1);
        Some(
            corners((grid - base.as_dvec3()).as_vec3())
                .map(|(b, w)| {
                    let p = base + IVec3::from_array(b.map(|i| i as i32));
                    self.values[self.ring_index(p)] * w
                })
                .sum(),
        )
    }

    fn fill(&mut self, origin: IVec3, previous: Option<IVec3>, instances: &[SdfInstance]) -> usize {
        let mut updated = 0;
        let old_end = previous.map(|p| p + self.edge);
        for z in origin.z..origin.z + self.edge {
            for y in origin.y..origin.y + self.edge {
                for x in origin.x..origin.x + self.edge {
                    let cell = IVec3::new(x, y, z);
                    if let Some((old, end)) = previous.zip(old_end) {
                        if cell.cmpge(old).all() && cell.cmplt(end).all() {
                            continue;
                        }
                    }
                    let p = cell.as_dvec3() * f64::from(self.spacing);
                    let value = instances
                        .iter()
                        .fold(f64::from(FAR), |d, object| d.min(object.sample(p)));
                    let index = self.ring_index(cell);
                    self.values[index] = value as f32;
                    updated += 1;
                }
            }
        }
        self.origin = origin;
        updated
    }
}

/// Sample of the finest level that covers a query position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipSample {
    pub distance: f32,
    pub spacing: f32,
    pub level: usize,
}

/// Approximate surface hit with its world-space localization tolerance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SdfHit {
    pub position: Vec3,
    pub normal: Vec3,
    pub distance: f32,
    pub tolerance: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SdfTrace {
    Hit(SdfHit),
    Miss,
    Uncovered,
    StepLimit,
}

/// Nested camera-relative SDF grids, composed by the union minimum of mesh instances.
#[derive(Debug)]
pub struct GlobalSdf {
    levels: Vec<ClipLevel>,
    instances: Vec<SdfInstance>,
    mesh_error: f32,
}

impl GlobalSdf {
    pub fn new(
        center: Vec3,
        edge: u32,
        level_count: u32,
        base_spacing: f32,
        instances: Vec<SdfInstance>,
    ) -> Result<Self, GiError> {
        let error = GiError::new(
            codes::GI_VOLUME,
            "invalid clipmap resolution, level count, or spacing",
        );
        if !(4..=128).contains(&edge)
            || !edge.is_power_of_two()
            || !(1..=8).contains(&level_count)
            || !base_spacing.is_finite()
            || base_spacing < 1.0e-8
            || base_spacing * (1 << (level_count - 1)) as f32 * edge as f32 > 2.0e9
        {
            return Err(error);
        }
        let n = grid_len([edge as usize; 3], (8 * 1024 * 1024) / level_count as usize)?;
        let mut levels = Vec::with_capacity(level_count as usize);
        for index in 0..level_count {
            let spacing = base_spacing * (1 << index) as f32;
            let origin = snapped_origin(center, spacing, edge as i32)?;
            levels.push(ClipLevel {
                origin,
                edge: edge as i32,
                spacing,
                values: vec![FAR; n],
            });
        }
        let mut field = Self {
            levels,
            instances: Vec::new(),
            mesh_error: 0.0,
        };
        field.replace_instances(instances);
        Ok(field)
    }

    pub fn levels(&self) -> &[ClipLevel] {
        &self.levels
    }

    /// Maximum interpolation uncertainty of the input mesh fields, in world-space metres.
    pub fn mesh_error(&self) -> f32 {
        self.mesh_error
    }

    /// Recompose every level after instance additions, moves or removals.
    pub fn replace_instances(&mut self, instances: Vec<SdfInstance>) {
        self.mesh_error = instances
            .iter()
            .map(|object| (object.field.layout().1 * object.scale) as f32 * HALF_DIAGONAL)
            .fold(0.0, f32::max);
        for level in &mut self.levels {
            level.fill(level.origin, None, &instances);
        }
        self.instances = instances;
    }

    /// Snap levels to the new camera center and return the number of refreshed samples.
    pub fn recenter(&mut self, center: Vec3) -> Result<usize, GiError> {
        let origins: Vec<_> = self
            .levels
            .iter()
            .map(|level| snapped_origin(center, level.spacing, level.edge))
            .collect::<Result<_, _>>()?;
        Ok(self
            .levels
            .iter_mut()
            .zip(origins)
            .filter(|(level, origin)| level.origin != *origin)
            .map(|(level, origin)| level.fill(origin, Some(level.origin), &self.instances))
            .sum())
    }

    pub fn sample(&self, position: Vec3) -> Option<ClipSample> {
        position
            .is_finite()
            .then(|| self.sample_at(position.as_dvec3()))
            .flatten()
    }

    fn sample_at(&self, position: DVec3) -> Option<ClipSample> {
        self.levels.iter().enumerate().find_map(|(level, grid)| {
            grid.sample(position).map(|distance| ClipSample {
                distance,
                spacing: grid.spacing,
                level,
            })
        })
    }

    /// March the covered part of a ray with an interpolation-aware step bound.
    pub fn trace(&self, ray: Ray, max_steps: u32) -> SdfTrace {
        let coarse = self.levels.last().unwrap();
        let Some((mut t, end)) = coarse.bounds().ray_interval(ray, f64::from(ray.max)) else {
            return SdfTrace::Uncovered;
        };
        let miss = if t > f64::from(ray.min) || end < f64::from(ray.max) {
            SdfTrace::Uncovered
        } else {
            SdfTrace::Miss
        };
        let origin = ray.origin.as_dvec3();
        let direction = ray.direction.as_dvec3();
        let bounds = coarse.bounds();
        for _ in 0..max_steps {
            let p = (origin + direction * t).clamp(bounds.min, bounds.max);
            let sample = self.sample_at(p).unwrap();
            let tolerance = self.mesh_error + HALF_DIAGONAL * sample.spacing;
            let absolute = sample.distance.abs();
            if absolute <= tolerance {
                let level = &self.levels[sample.level];
                let gradient = DVec3::from_array(std::array::from_fn(|axis| {
                    let mut offset = DVec3::ZERO;
                    offset[axis] = f64::from(sample.spacing);
                    let a = level.sample(p - offset).unwrap_or(sample.distance);
                    let b = level.sample(p + offset).unwrap_or(sample.distance);
                    f64::from(b - a)
                }));
                let normal = unit(gradient.as_vec3()).unwrap_or(-ray.direction);
                let normal = if normal.dot(ray.direction) > 0.0 {
                    -normal
                } else {
                    normal
                };
                return SdfTrace::Hit(SdfHit {
                    position: p.as_vec3(),
                    normal,
                    distance: t as f32,
                    tolerance,
                });
            }
            t += f64::from((absolute - tolerance).max(sample.spacing * 0.125));
            if t > end {
                return miss;
            }
        }
        SdfTrace::StepLimit
    }
}

fn snapped_origin(center: Vec3, spacing: f32, edge: i32) -> Result<IVec3, GiError> {
    let grid = center.as_dvec3() / f64::from(spacing);
    if !valid_position(center) || grid.abs().max_element() >= f64::from(1 << 22) {
        return Err(GiError::new(
            codes::GI_VOLUME,
            "clipmap center exceeds representable cell coordinates",
        ));
    }
    Ok(grid.floor().as_ivec3() - edge / 2)
}
