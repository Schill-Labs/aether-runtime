//! Transform math shared by gizmo drags, commands and picking.

use aether_core::world_doc::{EntityId, Transform, UnifiedEntity, UnifiedScene};
use glam::{EulerRot, Mat4, Quat, Vec3};

/// World matrix composed from the parent chain (does not trust the cached `world_matrix`).
pub fn world_matrix(scene: &UnifiedScene, id: EntityId) -> Mat4 {
    let mut chain = Vec::new();
    let mut cur = Some(id);
    while let Some(c) = cur {
        let Some(e) = scene.entities.get(&c) else {
            break;
        };
        chain.push(e.transform.local_matrix());
        if chain.len() > scene.entities.len() {
            break;
        }
        cur = e.parent;
    }
    chain.iter().rev().fold(Mat4::IDENTITY, |acc, m| acc * *m)
}

pub fn parent_world(scene: &UnifiedScene, id: EntityId) -> Mat4 {
    match scene.entities.get(&id).and_then(|e| e.parent) {
        Some(p) => world_matrix(scene, p),
        None => Mat4::IDENTITY,
    }
}

/// Local transform that places a child of `parent` at `world`. The flag is `true` when the exact
/// matrix cannot be expressed as translate-rotate-scale (a rotated child of a non-uniformly scaled
/// parent would need shear), in which case the nearest TRS is returned.
pub fn local_for_world(parent: Mat4, world: Mat4) -> (Transform, bool) {
    let local = parent.inverse() * world;
    let t = Transform::from_mat4(local);
    let back = parent * t.local_matrix();
    let err = back
        .to_cols_array()
        .iter()
        .zip(world.to_cols_array())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    (t, err > 1.0e-3)
}

pub fn quat_from_euler_deg(deg: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::YXZ,
        deg[1].to_radians(),
        deg[0].to_radians(),
        deg[2].to_radians(),
    )
    .normalize()
}

/// `[pitch(x), yaw(y), roll(z)]` in degrees.
pub fn euler_deg_from_quat(q: [f32; 4]) -> [f32; 3] {
    let raw = Quat::from_array(q);
    let q = if raw.is_finite() && raw.length_squared() > 1e-12 {
        raw.normalize()
    } else {
        Quat::IDENTITY
    };
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    [x.to_degrees(), y.to_degrees(), z.to_degrees()]
}

pub fn snap(v: f32, step: f32) -> f32 {
    if step > 0.0 {
        (v / step).round() * step
    } else {
        v
    }
}

/// World-space axis-aligned bounds of an entity. Entities without a mesh (lights, cameras,
/// empties) get a small box so they can still be picked.
pub fn world_aabb(entity: &UnifiedEntity, world: Mat4) -> (Vec3, Vec3) {
    let (lo, hi) = match &entity.mesh {
        Some(m) => (
            Vec3::from_array(m.bounds_min),
            Vec3::from_array(m.bounds_max),
        ),
        None => (Vec3::splat(-0.2), Vec3::splat(0.2)),
    };
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for i in 0..8 {
        let corner = Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
        let p = world.transform_point3(corner);
        min = min.min(p);
        max = max.max(p);
    }
    (min, max)
}

pub fn position(m: Mat4) -> Vec3 {
    m.w_axis.truncate()
}
