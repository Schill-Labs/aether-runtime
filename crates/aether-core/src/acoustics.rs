//! Spatial acoustics re-exports from [`aether_audio::acoustics`] plus physics-backed
//! [`AcousticRaycaster`] adapters for [`PhysicsWorld`], [`TriMeshCollider`], and
//! [`ConvexHullCollider`].

pub use aether_audio::acoustics::*;

use crate::physics::PhysicsWorld;
use crate::physics_ext::{ConvexHullCollider, TriMeshCollider};
use glam::Vec3;
use std::collections::HashMap;

#[inline]
fn sanitize_absorption(absorption: f32) -> f32 {
    if absorption.is_finite() {
        absorption.clamp(0.0, 1.0)
    } else {
        DEFAULT_ACOUSTIC_ABSORPTION
    }
}

#[inline]
fn orient_acoustic_normal(raw_normal: Vec3, ray_dir: Vec3) -> Vec3 {
    let mut n = raw_normal.normalize_or_zero();
    if !n.is_finite() || n.length_squared() < 0.5 {
        -ray_dir
    } else {
        if n.dot(ray_dir) > 0.0 {
            n = -n;
        }
        n
    }
}

impl AcousticRaycaster for TriMeshCollider {
    fn cast_ray(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<AcousticHit> {
        if !origin.is_finite()
            || !direction.is_finite()
            || !max_distance.is_finite()
            || max_distance <= 1.0e-6
        {
            return None;
        }
        let dir = direction.try_normalize()?;
        if !dir.is_finite() {
            return None;
        }
        let hit = self.raycast(origin, dir, max_distance)?;
        if !(hit.distance > 1.0e-6 && hit.distance <= max_distance) {
            return None;
        }
        Some(AcousticHit {
            distance: hit.distance,
            point: hit.point,
            normal: orient_acoustic_normal(hit.normal, dir),
            absorption: DEFAULT_ACOUSTIC_ABSORPTION,
        })
    }
}

impl AcousticRaycaster for ConvexHullCollider {
    fn cast_ray(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<AcousticHit> {
        if !origin.is_finite()
            || !direction.is_finite()
            || !max_distance.is_finite()
            || max_distance <= 1.0e-6
        {
            return None;
        }
        let dir = direction.try_normalize()?;
        if !dir.is_finite() {
            return None;
        }
        let (dist, raw_normal) = self.raycast(origin, dir, max_distance)?;
        if !(dist > 1.0e-6 && dist <= max_distance) {
            return None;
        }
        Some(AcousticHit {
            distance: dist,
            point: origin + dir * dist,
            normal: orient_acoustic_normal(raw_normal, dir),
            absorption: DEFAULT_ACOUSTIC_ABSORPTION,
        })
    }
}

impl AcousticRaycaster for PhysicsWorld {
    fn cast_ray(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<AcousticHit> {
        if !origin.is_finite()
            || !direction.is_finite()
            || !max_distance.is_finite()
            || max_distance <= 1.0e-6
        {
            return None;
        }
        let dir = direction.try_normalize()?;
        if !dir.is_finite() {
            return None;
        }
        let hit = self.raycast_filtered(
            origin.to_array(),
            dir.to_array(),
            max_distance,
            1.0e-6,
            true,
        )?;
        Some(AcousticHit {
            distance: hit.distance,
            point: Vec3::from_array(hit.point),
            normal: orient_acoustic_normal(Vec3::from_array(hit.normal), dir),
            absorption: DEFAULT_ACOUSTIC_ABSORPTION,
        })
    }
}

/// Configurable [`AcousticRaycaster`] adapter combining a [`PhysicsWorld`] and optional extra
/// [`TriMeshCollider`] surfaces with per-body / per-mesh surface absorption and trigger filtering.
#[derive(Clone, Debug)]
pub struct PhysicsAcousticRaycaster<'a> {
    pub physics: Option<&'a PhysicsWorld>,
    pub extra_trimeshes: Vec<(&'a TriMeshCollider, f32)>,
    pub body_absorptions: HashMap<u32, f32>,
    pub default_absorption: f32,
    pub ignore_triggers: bool,
}

impl<'a> Default for PhysicsAcousticRaycaster<'a> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> PhysicsAcousticRaycaster<'a> {
    pub fn new() -> Self {
        Self {
            physics: None,
            extra_trimeshes: Vec::new(),
            body_absorptions: HashMap::new(),
            default_absorption: DEFAULT_ACOUSTIC_ABSORPTION,
            ignore_triggers: true,
        }
    }

    pub fn from_physics(physics: &'a PhysicsWorld) -> Self {
        Self {
            physics: Some(physics),
            ..Self::new()
        }
    }

    pub fn from_trimesh(mesh: &'a TriMeshCollider, absorption: f32) -> Self {
        let mut out = Self::new();
        out.add_trimesh(mesh, absorption);
        out
    }

    pub fn with_default_absorption(mut self, absorption: f32) -> Self {
        self.default_absorption = sanitize_absorption(absorption);
        self
    }

    pub fn with_body_absorption(mut self, body_id: u32, absorption: f32) -> Self {
        self.body_absorptions
            .insert(body_id, sanitize_absorption(absorption));
        self
    }

    pub fn set_body_absorption(&mut self, body_id: u32, absorption: f32) {
        self.body_absorptions
            .insert(body_id, sanitize_absorption(absorption));
    }

    pub fn add_trimesh(&mut self, mesh: &'a TriMeshCollider, absorption: f32) {
        self.extra_trimeshes
            .push((mesh, sanitize_absorption(absorption)));
    }

    pub fn with_ignore_triggers(mut self, ignore_triggers: bool) -> Self {
        self.ignore_triggers = ignore_triggers;
        self
    }
}

impl<'a> AcousticRaycaster for PhysicsAcousticRaycaster<'a> {
    fn cast_ray(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<AcousticHit> {
        if !origin.is_finite()
            || !direction.is_finite()
            || !max_distance.is_finite()
            || max_distance <= 1.0e-6
        {
            return None;
        }
        let dir = direction.try_normalize()?;
        if !dir.is_finite() {
            return None;
        }

        let mut best_t = max_distance;
        let mut best: Option<AcousticHit> = None;

        if let Some(world) = self.physics {
            if let Some(hit) = world.raycast_filtered(
                origin.to_array(),
                dir.to_array(),
                best_t,
                1.0e-6,
                self.ignore_triggers,
            ) {
                if hit.distance > 1.0e-6 && hit.distance <= best_t {
                    best_t = hit.distance;
                    let abs = self
                        .body_absorptions
                        .get(&hit.body_id)
                        .copied()
                        .unwrap_or(self.default_absorption);
                    best = Some(AcousticHit {
                        distance: hit.distance,
                        point: Vec3::from_array(hit.point),
                        normal: orient_acoustic_normal(Vec3::from_array(hit.normal), dir),
                        absorption: sanitize_absorption(abs),
                    });
                }
            }
        }

        for &(mesh, absorption) in &self.extra_trimeshes {
            if let Some(hit) = mesh.raycast(origin, dir, best_t) {
                if hit.distance > 1.0e-6 && hit.distance <= best_t {
                    best_t = hit.distance;
                    best = Some(AcousticHit {
                        distance: hit.distance,
                        point: hit.point,
                        normal: orient_acoustic_normal(hit.normal, dir),
                        absorption: sanitize_absorption(absorption),
                    });
                }
            }
        }

        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physics_and_trimesh_acoustic_raycaster_edge_cases_and_per_body_absorption() {
        use crate::physics::{Collider, RigidBody};

        // Wall TriMesh at z = 0 spanning x in [-4, 4], y in [0, 4]
        let wall_tris = vec![
            [
                Vec3::new(-4.0, 0.0, 0.0),
                Vec3::new(4.0, 0.0, 0.0),
                Vec3::new(4.0, 4.0, 0.0),
            ],
            [
                Vec3::new(-4.0, 0.0, 0.0),
                Vec3::new(4.0, 4.0, 0.0),
                Vec3::new(-4.0, 4.0, 0.0),
            ],
        ];
        let wall_mesh = TriMeshCollider::new(wall_tris);

        // Unnormalized dir, zero dir, NaN dir, max_distance <= 0
        assert!(wall_mesh
            .cast_ray(Vec3::new(0.0, 1.0, 2.0), Vec3::new(0.0, 0.0, -5.0), 4.0)
            .is_some());
        assert!(wall_mesh
            .cast_ray(Vec3::new(0.0, 1.0, 2.0), Vec3::ZERO, 4.0)
            .is_none());
        assert!(wall_mesh
            .cast_ray(Vec3::new(0.0, 1.0, 2.0), Vec3::new(f32::NAN, 0.0, -1.0), 4.0)
            .is_none());
        assert!(wall_mesh
            .cast_ray(Vec3::new(0.0, 1.0, 2.0), Vec3::NEG_Z, 0.0)
            .is_none());
        assert!(wall_mesh
            .cast_ray(Vec3::new(0.0, 1.0, 2.0), Vec3::NEG_Z, -1.0)
            .is_none());

        // Grazing axis-aligned ray on TriMesh AABB boundary (y = 0, dir = -Z)
        let grazing_mesh_hit = wall_mesh
            .cast_ray(Vec3::new(0.0, 0.0, 2.0), Vec3::NEG_Z, 5.0)
            .expect("grazing ray on TriMesh AABB boundary must hit");
        assert!((grazing_mesh_hit.distance - 2.0).abs() < 1e-4);
        assert!(grazing_mesh_hit.normal.dot(Vec3::NEG_Z) <= 0.0);

        // PhysicsWorld with box, trigger, sphere, and convex hull
        let mut world = PhysicsWorld::default();
        let mut trigger = RigidBody::static_body(
            1,
            [0.0, 1.0, 1.0],
            Collider::Box {
                half_extents: [1.0, 1.0, 0.25],
            },
        );
        trigger.is_trigger = true;
        world.add_body(trigger);

        world.add_body(RigidBody::static_body(
            2,
            [0.0, 1.0, -1.0],
            Collider::Box {
                half_extents: [2.0, 1.0, 0.5],
            },
        ));
        world.add_body(RigidBody::static_body(
            3,
            [6.0, 1.0, 0.0],
            Collider::Sphere { radius: 1.0 },
        ));
        world.add_convex_hull(
            4,
            [-6.0, 1.0, 0.0],
            ConvexHullCollider::from_box(Vec3::ZERO, Vec3::ONE),
        );

        // PhysicsWorld::cast_ray ignores trigger (id 1) and hits solid box (id 2) at z = -0.5
        let hit = world
            .cast_ray(Vec3::new(0.0, 1.0, 3.0), Vec3::NEG_Z, 10.0)
            .expect("solid box behind trigger must be hit");
        assert!((hit.distance - 3.5).abs() < 1e-4);
        assert!((hit.normal - Vec3::Z).length() < 1e-4);
        assert!((hit.absorption - DEFAULT_ACOUSTIC_ABSORPTION).abs() < 1e-6);

        // Grazing axis-aligned ray along box AABB top face (y = 2.0, dir = -Z)
        let grazing_box_hit = world
            .cast_ray(Vec3::new(0.0, 2.0, 3.0), Vec3::NEG_Z, 10.0)
            .expect("grazing ray on Box AABB boundary must not NaN-miss");
        assert!((grazing_box_hit.distance - 3.5).abs() < 1e-4);

        // Ray starting directly on Box +X face (x = 2.0) pointing inward (-X) in raycast() gets true +X normal
        let face_hit = world
            .raycast([2.0, 1.0, -1.0], [-1.0, 0.0, 0.0], 5.0)
            .expect("ray starting on box face");
        assert_eq!(face_hit.body_id, 2);
        assert!(face_hit.distance.abs() < 1e-5);
        assert!((Vec3::from_array(face_hit.normal) - Vec3::X).length() < 1e-4);

        // Ray starting inside Sphere (id 3 at [6,1,0], r=1): exit hit has normal oriented against ray
        let inside_sphere = world
            .cast_ray(Vec3::new(6.0, 1.0, 0.0), Vec3::X, 5.0)
            .expect("ray inside sphere exits at r=1");
        assert!((inside_sphere.distance - 1.0).abs() < 1e-4);
        assert!(inside_sphere.normal.dot(Vec3::X) <= 0.0);

        // ConvexHullCollider AcousticRaycaster ignores t == 0 at center and hits when outside
        let hull = ConvexHullCollider::from_box(Vec3::ZERO, Vec3::ONE);
        assert!(hull.cast_ray(Vec3::ZERO, Vec3::X, 5.0).is_none());
        let hull_hit = hull
            .cast_ray(Vec3::new(-3.0, 0.0, 0.0), Vec3::X, 5.0)
            .expect("convex hull hit from outside");
        assert!((hull_hit.distance - 2.0).abs() < 1e-3);
        assert!(hull_hit.normal.dot(Vec3::X) <= 0.0);

        // PhysicsAcousticRaycaster per-body absorption + extra trimesh + trigger toggle
        let mut adapter = PhysicsAcousticRaycaster::from_physics(&world)
            .with_default_absorption(0.3)
            .with_body_absorption(2, 0.85);
        adapter.add_trimesh(&wall_mesh, 0.6);

        let mesh_first = adapter
            .cast_ray(Vec3::new(0.0, 1.0, 3.0), Vec3::NEG_Z, 10.0)
            .expect("wall_mesh at z=0 is closer than box at z=-0.5");
        assert!((mesh_first.distance - 3.0).abs() < 1e-4);
        assert!((mesh_first.absorption - 0.6).abs() < 1e-5);

        let box_hit = PhysicsAcousticRaycaster::from_physics(&world)
            .with_body_absorption(2, 0.85)
            .cast_ray(Vec3::new(0.0, 1.0, 3.0), Vec3::NEG_Z, 10.0)
            .expect("box hit with custom absorption");
        assert!((box_hit.absorption - 0.85).abs() < 1e-5);

        let trigger_hit = PhysicsAcousticRaycaster::from_physics(&world)
            .with_ignore_triggers(false)
            .cast_ray(Vec3::new(0.0, 1.0, 3.0), Vec3::NEG_Z, 10.0)
            .expect("trigger hit when ignore_triggers=false");
        assert!((trigger_hit.distance - 1.75).abs() < 1e-4);

        // AcousticWorld occlusion & trace directly against PhysicsWorld
        let aw = AcousticWorld::default();
        let occ = aw.trace_occlusion(&world, Vec3::new(0.0, 1.0, 2.0), Vec3::new(0.0, 1.0, -3.0));
        assert!(occ > 0.65, "box should occlude AcousticWorld ray bundle: {occ}");
        let trace = aw.trace_acoustics(
            &world,
            Vec3::new(0.0, 1.0, 2.0),
            Vec3::new(0.0, 1.0, -3.0),
            None,
            DirectivityPattern::Omnidirectional,
            48_000.0,
        );
        assert!(trace.occlusion > 0.65);
        assert!(trace.enclosure_ratio > 0.0);
    }
}
