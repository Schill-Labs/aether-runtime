use glam::{Quat, Vec3};
use parry3d::{
    math::{Pose, Rotation, Vector},
    query::{Ray, ShapeCastOptions, cast_shapes, contact},
    shape::{Shape, SharedShape},
};

use crate::ParryPhysicsWorld;

#[derive(Clone, Copy)]
pub struct Cast<'a> {
    pub shape: &'a dyn Shape,
    pub origin: Vec3,
    pub orientation: Quat,
    /// Translation over the full sweep. Rotation remains fixed during the sweep.
    pub displacement: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct CastHit {
    pub fraction: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub material: u32,
    /// Stable collider identity for the lifetime of the query world.
    pub collider: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Buoyancy {
    pub depth: f32,
    pub force: Vec3,
    pub point: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct Overlap {
    pub depth: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub material: u32,
}

pub trait VehicleWorld {
    fn gravity(&self) -> Vec3;
    fn ray_cast(&self, origin: Vec3, displacement: Vec3) -> Option<CastHit>;
    fn shape_cast(&self, cast: Cast<'_>) -> Option<CastHit>;
    fn overlap(&self, _shape: &dyn Shape, _origin: Vec3, _orientation: Quat) -> Option<Overlap> {
        None
    }
    fn buoyancy(&self, _vehicle: &super::ChassisState, _wading_depth: f32) -> Option<Buoyancy> {
        None
    }
}

struct Collider {
    shape: SharedShape,
    pose: Pose,
    material: u32,
}

/// Explicit static query geometry. The runtime world currently exposes gravity,
/// body states and raycasts, but no shape access for a swept collider query.
/// Register the same static shapes here until that query is exposed.
pub struct ParryVehicleWorld<'a> {
    world: &'a ParryPhysicsWorld,
    colliders: Vec<Collider>,
}

impl<'a> ParryVehicleWorld<'a> {
    pub fn new(world: &'a ParryPhysicsWorld) -> Self {
        Self {
            world,
            colliders: Vec::new(),
        }
    }

    pub fn add_static(&mut self, shape: SharedShape, pose: Pose, material: u32) {
        self.colliders.push(Collider {
            shape,
            pose,
            material,
        });
    }
}

impl VehicleWorld for ParryVehicleWorld<'_> {
    fn gravity(&self) -> Vec3 {
        Vec3::from_array(self.world.gravity)
    }

    fn ray_cast(&self, origin: Vec3, displacement: Vec3) -> Option<CastHit> {
        let ray = Ray::new(vector(origin), vector(displacement));
        self.colliders
            .iter()
            .enumerate()
            .filter_map(|(id, collider)| {
                let hit =
                    collider
                        .shape
                        .cast_ray_and_get_normal(&collider.pose, &ray, 1.0, false)?;
                Some(CastHit {
                    fraction: hit.time_of_impact,
                    point: origin + displacement * hit.time_of_impact,
                    normal: vec3(hit.normal),
                    material: collider.material,
                    collider: id as u64,
                })
            })
            .min_by(|a, b| a.fraction.total_cmp(&b.fraction))
    }

    fn shape_cast(&self, cast: Cast<'_>) -> Option<CastHit> {
        let pose = pose(cast.origin, cast.orientation);
        let options = ShapeCastOptions {
            max_time_of_impact: 1.0,
            stop_at_penetration: false,
            ..Default::default()
        };
        self.colliders
            .iter()
            .enumerate()
            .filter_map(|(id, collider)| {
                let hit = cast_shapes(
                    &collider.pose,
                    Vector::ZERO,
                    collider.shape.as_ref(),
                    &pose,
                    vector(cast.displacement),
                    cast.shape,
                    options,
                )
                .ok()??;
                let normal = vec3(collider.pose.rotation * hit.normal1).try_normalize()?;
                if normal.dot(cast.displacement) >= -1e-6 {
                    return None;
                }
                Some(CastHit {
                    fraction: hit.time_of_impact,
                    point: vec3(collider.pose * hit.witness1),
                    normal,
                    material: collider.material,
                    collider: id as u64,
                })
            })
            .min_by(|a, b| a.fraction.total_cmp(&b.fraction))
    }

    fn overlap(&self, shape: &dyn Shape, origin: Vec3, orientation: Quat) -> Option<Overlap> {
        let pose = pose(origin, orientation);
        self.colliders
            .iter()
            .filter_map(|collider| {
                let hit =
                    contact(&collider.pose, collider.shape.as_ref(), &pose, shape, 0.0).ok()??;
                let depth = -hit.dist;
                (depth > 1e-4).then_some(Overlap {
                    depth,
                    point: vec3(hit.point2),
                    normal: vec3(hit.normal1),
                    material: collider.material,
                })
            })
            .max_by(|a, b| a.depth.total_cmp(&b.depth))
    }
}

fn pose(origin: Vec3, q: Quat) -> Pose {
    Pose::from_parts(vector(origin), Rotation::from_xyzw(q.x, q.y, q.z, q.w))
}

fn vector(v: Vec3) -> Vector {
    Vector::new(v.x, v.y, v.z)
}

fn vec3(v: Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use parry3d::shape::Ball;

    #[test]
    fn sphere_catches_kerb_outside_ray_centerline() {
        let physics = ParryPhysicsWorld::default();
        let mut world = ParryVehicleWorld::new(&physics);
        world.add_static(
            SharedShape::cuboid(0.1, 0.1, 0.3),
            Pose::translation(0.3, 0.1, 0.0),
            4,
        );
        assert!(world.ray_cast(Vec3::Y, -2.0 * Vec3::Y).is_none());
        let hit = world
            .shape_cast(Cast {
                shape: &Ball::new(0.3),
                origin: Vec3::Y,
                orientation: Quat::IDENTITY,
                displacement: -2.0 * Vec3::Y,
            })
            .unwrap();
        assert_eq!(hit.material, 4);
        assert!((0.25..0.35).contains(&hit.fraction));
        assert!(hit.normal.x < -0.5 && hit.normal.y > 0.6);
    }
}
