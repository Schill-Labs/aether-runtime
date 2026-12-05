use std::sync::OnceLock;

use glam::{Quat, Vec3};
use parry3d::{
    bounding_volume::Aabb,
    math::{Pose, Rotation, Vector},
    partitioning::{Bvh, BvhBuildStrategy},
    query::{cast_shapes, contact, PointQuery, Ray, RayCast, ShapeCastOptions},
    shape::{Capsule, HeightField, Shape, SharedShape, Triangle},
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

#[derive(Default)]
struct StaticIndex {
    bvh: Bvh,
    bounded: Vec<usize>,
    planes: Vec<(usize, Vector, f32)>,
}

impl StaticIndex {
    fn new(colliders: &[Collider]) -> Self {
        let mut index = Self::default();
        let mut bounds = Vec::new();
        for (id, collider) in colliders.iter().enumerate() {
            if let Some(plane) = collider.shape.as_halfspace() {
                let normal = collider.pose.rotation * plane.normal;
                index
                    .planes
                    .push((id, normal, normal.dot(collider.pose.translation)));
            } else {
                index.bounded.push(id);
                bounds.push(collider.shape.compute_aabb(&collider.pose));
            }
        }
        index.bvh = Bvh::from_leaves(BvhBuildStrategy::Binned, &bounds);
        index
    }
}

/// Explicit static query geometry. The runtime world currently exposes gravity,
/// body states and raycasts, but no shape access for a swept collider query.
/// Register the same static shapes here until that query is exposed.
pub struct ParryVehicleWorld<'a> {
    world: &'a ParryPhysicsWorld,
    colliders: Vec<Collider>,
    index: OnceLock<StaticIndex>,
}

impl<'a> ParryVehicleWorld<'a> {
    pub fn new(world: &'a ParryPhysicsWorld) -> Self {
        Self {
            world,
            colliders: Vec::new(),
            index: OnceLock::new(),
        }
    }

    pub fn add_static(&mut self, shape: SharedShape, pose: Pose, material: u32) {
        self.index.take();
        self.colliders.push(Collider {
            shape,
            pose,
            material,
        });
    }
    fn candidates<'q>(
        &'q self,
        bounds: &'q Aabb,
    ) -> impl Iterator<Item = (usize, &'q Collider)> + 'q {
        let index = self.index.get_or_init(|| StaticIndex::new(&self.colliders));
        let planes = index.planes.iter().filter_map(|&(id, normal, offset)| {
            let support =
                normal.max(Vector::ZERO) * bounds.mins + normal.min(Vector::ZERO) * bounds.maxs;
            (support.element_sum() <= offset).then_some(id)
        });
        index
            .bvh
            .intersect_aabb(bounds)
            .map(|id| index.bounded[id as usize])
            .chain(planes)
            .map(|id| (id, &self.colliders[id]))
    }
}

impl VehicleWorld for ParryVehicleWorld<'_> {
    fn gravity(&self) -> Vec3 {
        Vec3::from_array(self.world.gravity)
    }

    fn ray_cast(&self, origin: Vec3, displacement: Vec3) -> Option<CastHit> {
        let ray = Ray::new(vector(origin), vector(displacement));
        let bounds = swept_bounds(Aabb::new(ray.origin, ray.origin), ray.dir);
        self.candidates(&bounds)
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
            .min_by(|a, b| {
                a.fraction
                    .total_cmp(&b.fraction)
                    .then(a.collider.cmp(&b.collider))
            })
    }

    fn shape_cast(&self, cast: Cast<'_>) -> Option<CastHit> {
        let pose = pose(cast.origin, cast.orientation);
        let options = ShapeCastOptions {
            max_time_of_impact: 1.0,
            stop_at_penetration: false,
            ..Default::default()
        };
        let bounds = swept_bounds(cast.shape.compute_aabb(&pose), vector(cast.displacement));
        self.candidates(&bounds)
            .filter_map(|(id, collider)| {
                if let (Some(terrain), Some(ball)) =
                    (collider.shape.as_heightfield(), cast.shape.as_ball())
                {
                    return sweep_terrain_ball(collider, id, terrain, ball.radius, cast);
                }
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
            .min_by(|a, b| {
                a.fraction
                    .total_cmp(&b.fraction)
                    .then(a.collider.cmp(&b.collider))
            })
    }

    fn overlap(&self, shape: &dyn Shape, origin: Vec3, orientation: Quat) -> Option<Overlap> {
        let pose = pose(origin, orientation);
        let bounds = shape.compute_aabb(&pose);
        self.candidates(&bounds)
            .filter_map(|(id, collider)| {
                let hit =
                    contact(&collider.pose, collider.shape.as_ref(), &pose, shape, 0.0).ok()??;
                let depth = -hit.dist;
                (depth > 1e-4).then_some((
                    id,
                    Overlap {
                        depth,
                        point: vec3(hit.point2),
                        normal: vec3(hit.normal1),
                        material: collider.material,
                    },
                ))
            })
            .max_by(|(a_id, a), (b_id, b)| a.depth.total_cmp(&b.depth).then(a_id.cmp(b_id)))
            .map(|(_, hit)| hit)
    }
}

fn sweep_terrain_ball(
    collider: &Collider,
    id: usize,
    terrain: &HeightField,
    radius: f32,
    cast: Cast<'_>,
) -> Option<CastHit> {
    let inverse = collider.pose.inverse();
    let ray = Ray::new(
        inverse * vector(cast.origin),
        inverse.rotation * vector(cast.displacement),
    );
    // The triangles are static. Casting the sphere is equivalent to casting its
    // center against offset triangle faces and radius-expanded edges.
    let extent = Vector::splat(radius + 1e-5);
    let bounds = swept_bounds(Aabb::new(ray.origin - extent, ray.origin + extent), ray.dir);
    let mut best = None;
    let mut limit = 1.0;
    terrain.map_elements_in_local_aabb(&bounds, &mut |triangle_id, triangle| {
        let Some((fraction, normal)) = sweep_triangle_ball(triangle, &ray, radius, limit) else {
            return;
        };
        if normal.dot(ray.dir) < -1e-6
            && (best.is_none_or(|(prev, _)| triangle_id < prev) || fraction < limit)
        {
            limit = fraction;
            best = Some((triangle_id, normal));
        }
    });
    let (triangle_id, normal) = best?;
    let point = if limit == 0.0 {
        terrain
            .triangle_at_id(triangle_id)?
            .project_local_point(ray.origin, false)
            .point
    } else {
        ray.origin + ray.dir * limit - normal * radius
    };
    Some(CastHit {
        fraction: limit,
        point: vec3(collider.pose * point),
        normal: vec3(collider.pose.rotation * normal),
        material: collider.material,
        collider: id as u64,
    })
}

fn sweep_triangle_ball(
    triangle: &Triangle,
    ray: &Ray,
    radius: f32,
    limit: f32,
) -> Option<(f32, Vector)> {
    let normal = triangle.normal()?;
    let signed_distance = (ray.origin - triangle.a).dot(normal);
    if signed_distance.abs() <= radius {
        let nearest = triangle.project_local_point(ray.origin, false).point;
        let offset = ray.origin - nearest;
        if offset.length_squared() <= radius * radius {
            let side = if signed_distance < 0.0 {
                -normal
            } else {
                normal
            };
            return Some((0.0, offset.try_normalize().unwrap_or(side)));
        }
    } else {
        let side = if signed_distance < 0.0 {
            -normal
        } else {
            normal
        };
        let approach = -side.dot(ray.dir);
        if approach <= 0.0 || signed_distance.abs() - radius > approach * limit {
            return None;
        }
        let face = Ray::new(ray.origin - side * radius, ray.dir);
        if let Some(hit) = triangle.cast_local_ray(&face, limit, false) {
            return Some((hit, side));
        }
    }
    triangle
        .edges()
        .into_iter()
        .filter_map(|edge| {
            Capsule::new(edge.a, edge.b, radius).cast_local_ray_and_get_normal(ray, limit, true)
        })
        .filter(|hit| hit.normal.dot(ray.dir) < -1e-6)
        .min_by(|a, b| a.time_of_impact.total_cmp(&b.time_of_impact))
        .map(|hit| (hit.time_of_impact, hit.normal))
}

fn swept_bounds(bounds: Aabb, displacement: Vector) -> Aabb {
    Aabb::new(
        bounds.mins + displacement.min(Vector::ZERO),
        bounds.maxs + displacement.max(Vector::ZERO),
    )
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
    fn static_index_prunes_distant_geometry_and_preserves_collider_order() {
        let physics = ParryPhysicsWorld::default();
        let mut world = ParryVehicleWorld::new(&physics);
        let shape = SharedShape::cuboid(0.5, 0.5, 0.5);
        for i in 0..498 {
            world.add_static(
                shape.clone(),
                Pose::translation(3.0 + i as f32 * 2.0, 0.0, 0.0),
                1,
            );
        }
        let bounds = Aabb::new(-Vector::ONE, Vector::ONE);
        assert_eq!(world.candidates(&bounds).count(), 0);
        for material in [2, 3] {
            world.add_static(shape.clone(), Pose::IDENTITY, material);
        }
        assert_eq!(world.candidates(&bounds).count(), 2);
        let hit = world.ray_cast(Vec3::Y, -2.0 * Vec3::Y).unwrap();
        assert_eq!((hit.collider, hit.material), (498, 2));
        let overlap = world
            .overlap(&Ball::new(0.5), Vec3::Y * 0.75, Quat::IDENTITY)
            .unwrap();
        assert_eq!(overlap.material, 3);
    }

    #[test]
    fn heightfield_sphere_hits_its_face_and_rounded_edge() {
        let physics = ParryPhysicsWorld::default();
        let mut world = ParryVehicleWorld::new(&physics);
        world.add_static(
            SharedShape::heightfield(
                parry3d::utils::Array2::new(2, 2, vec![0.0; 4]),
                Vector::new(2.0, 1.0, 2.0),
            ),
            Pose::IDENTITY,
            super::super::Surface::DIRT,
        );
        let ball = Ball::new(0.3);
        let cast = |x| Cast {
            shape: &ball,
            origin: Vec3::new(x, 1.0, 0.0),
            orientation: Quat::IDENTITY,
            displacement: -2.0 * Vec3::Y,
        };
        let face = world.shape_cast(cast(0.0)).unwrap();
        assert!((face.fraction - 0.35).abs() < 1e-5 && face.normal == Vec3::Y);
        assert!(world.ray_cast(cast(1.2).origin, -2.0 * Vec3::Y).is_none());
        let edge = world.shape_cast(cast(1.2)).unwrap();
        assert!((edge.fraction - (1.0 - 0.05_f32.sqrt()) / 2.0).abs() < 1e-5);
        assert!(edge.normal.x > 0.6 && edge.normal.y > 0.7);
        assert!((edge.point.x - 1.0).abs() < 1e-5);
    }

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
