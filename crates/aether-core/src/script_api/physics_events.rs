//! Spatial queries and overlap (trigger) detection over the single `ParryPhysicsWorld`.
//!
//! Everything here reads the live physics world; nothing keeps a second spatial structure.
//! The player has no physics body (it is moved by the swept character controller), so it takes
//! part as a virtual box at its scene position.

use super::{RayHit, WorldError, WorldResult};
use crate::physics_parry::{ParryBody, ParryPhysicsWorld};
use crate::world_doc::{EntityId, UnifiedScene};
use glam::Vec3;
use parry3d::math::{Pose, Vector};
use parry3d::query::{intersection_test, Ray};
use parry3d::shape::{Ball, Cuboid, SharedShape};
use std::collections::BTreeSet;

/// Half extents of the player's virtual box (matches the character sweep in `sim.rs`).
pub const PLAYER_HALF_EXTENTS: [f32; 3] = [0.35, 0.9, 0.35];

/// Owner used by [`RayHit`] for static world geometry that has no entity (ground, terrain).
pub const WORLD_GEOMETRY: EntityId = EntityId(0);

fn pose_at(position: [f32; 3]) -> Pose {
    Pose::translation(position[0], position[1], position[2])
}

fn body_aabb(body: &ParryBody) -> Option<(Vec3, Vec3)> {
    // Infinite shapes (ground planes) never take part in overlap queries.
    let aabb = body.shape.compute_aabb(&pose_at(body.position));
    let (min, max) = (
        Vec3::new(aabb.mins.x, aabb.mins.y, aabb.mins.z),
        Vec3::new(aabb.maxs.x, aabb.maxs.y, aabb.maxs.z),
    );
    (min.is_finite() && max.is_finite() && (max - min).max_element() < 1.0e6).then_some((min, max))
}

struct Candidate {
    entity: u64,
    min: Vec3,
    max: Vec3,
    position: [f32; 3],
    shape: SharedShape,
}

fn player_candidate(scene: &UnifiedScene, player: Option<EntityId>) -> Option<Candidate> {
    let entity = scene.get(player?)?;
    let position = entity.transform.translation;
    let half = Vec3::from_array(PLAYER_HALF_EXTENTS);
    let center = Vec3::from_array(position);
    Some(Candidate {
        entity: entity.id.0,
        min: center - half,
        max: center + half,
        position,
        shape: SharedShape::new(Cuboid::new(Vector::new(half.x, half.y, half.z))),
    })
}

fn shapes_touch(a: &Candidate, b: &Candidate) -> bool {
    if a.min.cmpgt(b.max).any() || b.min.cmpgt(a.max).any() {
        return false;
    }
    intersection_test(&pose_at(a.position), &*a.shape, &pose_at(b.position), &*b.shape)
        .map(|hit| hit.intersecting)
        .unwrap_or(false)
}

/// Set of `(trigger entity, other entity)` pairs that touch right now, in ascending order.
///
/// A trigger is a non-solid entity body. The other side is the player, a dynamic body, or an
/// entity that opted in with a script component or the `actor` tag. Static solid geometry never
/// produces events, so a wall inside a zone is not an endless overlap.
pub fn overlap_pairs(
    parry: &ParryPhysicsWorld,
    scene: &UnifiedScene,
    player: Option<EntityId>,
) -> BTreeSet<(u64, u64)> {
    let mut triggers: Vec<Candidate> = Vec::new();
    let mut actors: Vec<Candidate> = Vec::new();
    for body in parry.bodies() {
        let Some(entity) = body.entity_id else { continue };
        let Some((min, max)) = body_aabb(body) else {
            continue;
        };
        let candidate = |body: &ParryBody| Candidate {
            entity,
            min,
            max,
            position: body.position,
            shape: body.shape.clone(),
        };
        if !body.solid {
            if scene.get(EntityId(entity)).is_some_and(|e| e.visible) {
                triggers.push(candidate(body));
            }
        } else if body.dynamic
            || scene
                .get(EntityId(entity))
                .is_some_and(|e| e.visible && (e.script.is_some() || e.tags.contains("actor")))
        {
            actors.push(candidate(body));
        }
    }
    if let Some(player) = player_candidate(scene, player) {
        if !actors.iter().any(|a| a.entity == player.entity) {
            actors.push(player);
        }
    }
    let mut pairs = BTreeSet::new();
    if triggers.is_empty() || actors.is_empty() {
        return pairs;
    }
    actors.sort_by(|a, b| a.min.x.total_cmp(&b.min.x).then(a.entity.cmp(&b.entity)));
    let widest = actors
        .iter()
        .map(|a| a.max.x - a.min.x)
        .fold(0.0_f32, f32::max);
    for trigger in &triggers {
        // Sweep only actors whose x interval can reach this trigger.
        let start = actors.partition_point(|a| a.min.x < trigger.min.x - widest);
        for actor in &actors[start..] {
            if actor.min.x > trigger.max.x {
                break;
            }
            if actor.entity != trigger.entity && shapes_touch(trigger, actor) {
                pairs.insert((trigger.entity, actor.entity));
            }
        }
    }
    pairs
}

/// Entities whose body (or the player) intersects a sphere, in ascending id order.
pub fn overlap_sphere(
    parry: &ParryPhysicsWorld,
    scene: &UnifiedScene,
    player: Option<EntityId>,
    center: Vec3,
    radius: f32,
) -> Vec<EntityId> {
    let probe = Candidate {
        entity: 0,
        min: center - Vec3::splat(radius),
        max: center + Vec3::splat(radius),
        position: center.to_array(),
        shape: SharedShape::new(Ball::new(radius.max(1.0e-4))),
    };
    let mut found = BTreeSet::new();
    for body in parry.bodies() {
        let Some(entity) = body.entity_id else { continue };
        let Some((min, max)) = body_aabb(body) else {
            continue;
        };
        let other = Candidate {
            entity,
            min,
            max,
            position: body.position,
            shape: body.shape.clone(),
        };
        if shapes_touch(&probe, &other) && scene.get(EntityId(entity)).is_some_and(|e| e.visible) {
            found.insert(entity);
        }
    }
    if let Some(player) = player_candidate(scene, player) {
        if shapes_touch(&probe, &player) {
            found.insert(player.entity);
        }
    }
    found.into_iter().map(EntityId).collect()
}

/// Closest solid hit along a ray. Triggers are transparent to rays.
pub fn raycast_solid(
    parry: &ParryPhysicsWorld,
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
) -> WorldResult<Option<RayHit>> {
    let direction = direction
        .try_normalize()
        .ok_or_else(|| WorldError("raycast direction must be non-zero".into()))?;
    if max_distance <= 0.0 {
        return Ok(None);
    }
    let ray = Ray::new(
        Vector::new(origin.x, origin.y, origin.z),
        Vector::new(direction.x, direction.y, direction.z),
    );
    let mut best: Option<RayHit> = None;
    let mut best_toi = max_distance;
    for body in parry.bodies().iter().filter(|b| b.solid) {
        let Some(hit) = body
            .shape
            .cast_ray_and_get_normal(&pose_at(body.position), &ray, best_toi, true)
        else {
            continue;
        };
        let toi = hit.time_of_impact;
        if !toi.is_finite() || toi < 0.0 || toi > best_toi {
            continue;
        }
        let normal = Vec3::new(hit.normal.x, hit.normal.y, hit.normal.z).normalize_or_zero();
        best_toi = toi;
        best = Some(RayHit {
            entity: body.entity_id.map_or(WORLD_GEOMETRY, EntityId),
            position: origin + direction * toi,
            normal,
            distance: toi,
        });
    }
    Ok(best)
}
