//! Semantic spatial placement & overlap auditing over `aether_core::world_doc::UnifiedScene`.
//!
//! Backed by real `aether-core` transforms, BVH-accelerated `PhysicsWorld`,
//! `TriMeshCollider`, `ConvexHullCollider`, `gjk_intersects`, `CharacterController`,
//! and 3D Recast `NavMesh3D`.

use aether_core::world_doc::{
    EntityId, MeshRef, PhysicsComponentRef, Transform, UnifiedEntity, UnifiedScene,
};
use aether_core::{
    gjk_intersects, CharacterCollisionWorld, CharacterController, Collider, ConvexHullCollider,
    DynamicObstacle3D, NavMesh3D, PhysicsWorld, RecastConfig, RigidBody, TriMeshCollider,
};
use glam::{Mat3, Mat4, Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

fn default_true() -> bool {
    true
}

fn default_half_extents() -> [f32; 3] {
    [0.5, 0.5, 0.5]
}

fn default_one_u32() -> u32 {
    1
}

fn default_role_wall() -> String {
    "wall".to_string()
}

fn default_layout_style() -> String {
    "perimeter".to_string()
}

fn default_spacing() -> f32 {
    0.4
}

fn default_corridor() -> f32 {
    1.2
}

fn default_seed() -> u64 {
    1
}

fn default_clearance_radius() -> f32 {
    0.45
}

fn default_agent_height() -> f32 {
    1.8
}

fn default_agent_climb() -> f32 {
    0.45
}

fn default_max_slope() -> f32 {
    46.0
}

fn default_azimuth() -> f32 {
    35.0
}

fn default_elevation() -> f32 {
    20.0
}

fn default_fill_ratio() -> f32 {
    0.65
}

fn default_overlap_tol() -> f32 {
    0.005
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlacementReport {
    pub applied: bool,
    pub entity_id: u64,
    pub previous_translation: [f32; 3],
    pub new_translation: [f32; 3],
    pub previous_rotation: [f32; 4],
    pub new_rotation: [f32; 4],
    pub support_entity_id: Option<u64>,
    pub contact_point: Option<[f32; 3]>,
    pub contact_normal: Option<[f32; 3]>,
    pub clearance_ok: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlaceOnGroundRequest {
    pub entity_id: u64,
    #[serde(default)]
    pub ray_start_height: Option<f32>,
    #[serde(default)]
    pub max_ray_distance: Option<f32>,
    #[serde(default)]
    pub offset_y: f32,
    #[serde(default)]
    pub align_to_normal: bool,
    #[serde(default)]
    pub ignore_entities: Vec<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SnapAgainstWallRequest {
    pub entity_id: u64,
    #[serde(default)]
    pub direction: Option<[f32; 3]>,
    #[serde(default)]
    pub wall_entity_id: Option<u64>,
    #[serde(default)]
    pub max_distance: Option<f32>,
    #[serde(default)]
    pub gap: f32,
    #[serde(default = "default_true")]
    pub align_to_wall_normal: bool,
    #[serde(default)]
    pub keep_on_ground: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoomLayoutItemSpec {
    pub name: String,
    #[serde(default)]
    pub asset_path: Option<String>,
    #[serde(default)]
    pub prefab_name: Option<String>,
    #[serde(default = "default_half_extents")]
    pub half_extents: [f32; 3],
    #[serde(default = "default_one_u32")]
    pub count: u32,
    #[serde(default = "default_role_wall")]
    pub placement_role: String,
    #[serde(default)]
    pub tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FillRoomLayoutRequest {
    #[serde(default)]
    pub room_entity_id: Option<u64>,
    #[serde(default)]
    pub room_bounds_min: Option<[f32; 3]>,
    #[serde(default)]
    pub room_bounds_max: Option<[f32; 3]>,
    #[serde(default = "default_layout_style")]
    pub layout_style: String,
    pub items: Vec<RoomLayoutItemSpec>,
    #[serde(default = "default_spacing")]
    pub min_spacing: f32,
    #[serde(default = "default_corridor")]
    pub walkable_corridor_width: f32,
    #[serde(default = "default_seed")]
    pub seed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FillRoomLayoutReport {
    pub spawned_entity_ids: Vec<u64>,
    pub placed_count: usize,
    pub rejected_count: usize,
    pub navmesh_polys: usize,
    pub walkable_verified: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WalkableClearanceRequest {
    pub start: [f32; 3],
    pub goal: [f32; 3],
    #[serde(default = "default_clearance_radius")]
    pub min_clearance_radius: f32,
    #[serde(default = "default_agent_height")]
    pub agent_height: f32,
    #[serde(default = "default_agent_climb")]
    pub agent_climb: f32,
    #[serde(default = "default_max_slope")]
    pub max_slope_deg: f32,
    #[serde(default)]
    pub movable_entity_ids: Vec<u64>,
    #[serde(default = "default_true")]
    pub auto_relocate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RelocatedEntityInfo {
    pub entity_id: u64,
    pub previous_translation: [f32; 3],
    pub new_translation: [f32; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WalkableClearanceReport {
    pub clear: bool,
    pub path_waypoints: Vec<[f32; 3]>,
    pub path_length: f32,
    pub navmesh_polys: usize,
    pub relocated_entities: Vec<RelocatedEntityInfo>,
    pub blocking_entities: Vec<u64>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FrameCameraRequest {
    pub target_entity_id: u64,
    #[serde(default)]
    pub camera_entity_id: Option<u64>,
    #[serde(default = "default_azimuth")]
    pub azimuth_deg: f32,
    #[serde(default = "default_elevation")]
    pub elevation_deg: f32,
    #[serde(default = "default_fill_ratio")]
    pub fill_ratio: f32,
    #[serde(default)]
    pub fov_deg: Option<f32>,
    #[serde(default = "default_true")]
    pub avoid_occlusion: bool,
    #[serde(default = "default_true")]
    pub set_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AuditOverlapsRequest {
    #[serde(default)]
    pub entity_ids: Option<Vec<u64>>,
    #[serde(default = "default_true")]
    pub ignore_parent_child: bool,
    #[serde(default = "default_overlap_tol")]
    pub tolerance: f32,
    #[serde(default)]
    pub check_triggers: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OverlapPairReport {
    pub entity_a: u64,
    pub entity_b: u64,
    pub name_a: String,
    pub name_b: String,
    pub penetration_depth: f32,
    pub contact_point: [f32; 3],
    pub severity: String,
    pub suggested_separation: [f32; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OverlapAuditReport {
    pub ok: bool,
    pub checked_entities: usize,
    pub overlap_count: usize,
    pub overlaps: Vec<OverlapPairReport>,
}

// ============================================================================
// Shared Scene Spatial Index (World Matrices, AABBs, TriMeshes, Hulls, NavMesh)
// ============================================================================

#[derive(Clone, Debug)]
pub(crate) struct EntityGeometry {
    pub id: u64,
    pub name: String,
    pub parent: Option<u64>,
    pub local_min: Vec3,
    pub local_max: Vec3,
    pub world_min: Vec3,
    pub world_max: Vec3,
    pub shrunk_min: Vec3,
    pub shrunk_max: Vec3,
    pub shrunk_hull: ConvexHullCollider,
    pub triangles: Vec<[Vec3; 3]>,
    pub is_trigger: bool,
    pub carves_navmesh: bool,
}

pub(crate) struct SceneSpatialIndex {
    pub entities: BTreeMap<u64, EntityGeometry>,
}

impl SceneSpatialIndex {
    pub fn build(scene: &UnifiedScene, tolerance: f32) -> Self {
        let mut world_mats = BTreeMap::new();
        for &eid in scene.entities.keys() {
            let mut visited = HashSet::new();
            let m = resolve_world_mat_recursive(scene, eid, &mut world_mats, &mut visited);
            world_mats.insert(eid.0, m);
        }

        let mut entities = BTreeMap::new();
        for (&eid, ent) in &scene.entities {
            if !ent.visible {
                continue;
            }
            let Some((local_min, local_max)) = extract_local_bounds(ent) else {
                continue;
            };
            let world_mat = world_mats.get(&eid.0).copied().unwrap_or(Mat4::IDENTITY);
            let (world_min, world_max) = transform_aabb(world_mat, local_min, local_max);
            let shrunk_hull = build_shrunk_hull(world_mat, local_min, local_max, tolerance);
            let (shrunk_min, shrunk_max) = shrunk_hull.aabb();
            let triangles = box_world_triangles(world_mat, local_min, local_max);
            let is_trigger = ent.physics.as_ref().is_some_and(|p| p.is_trigger);
            let carves_navmesh = ent.nav.as_ref().is_some_and(|n| n.carves_navmesh);

            entities.insert(
                eid.0,
                EntityGeometry {
                    id: eid.0,
                    name: ent.name.clone(),
                    parent: ent.parent.map(|p| p.0),
                    local_min,
                    local_max,
                    world_min,
                    world_max,
                    shrunk_min,
                    shrunk_max,
                    shrunk_hull,
                    triangles,
                    is_trigger,
                    carves_navmesh,
                },
            );
        }

        Self { entities }
    }

    pub fn build_physics_world(
        &self,
        exclude: &HashSet<u64>,
        only: Option<&HashSet<u64>>,
        include_triggers: bool,
    ) -> (PhysicsWorld, HashMap<u32, u64>) {
        let mut world = PhysicsWorld::new([0.0, -9.81, 0.0]);
        let mut phys_to_entity = HashMap::new();
        let mut next_phys_id = 1u32;

        for (&eid, geom) in &self.entities {
            if exclude.contains(&eid) {
                continue;
            }
            if let Some(allow) = only {
                if !allow.contains(&eid) {
                    continue;
                }
            }
            if geom.is_trigger && !include_triggers {
                continue;
            }
            let phys_id = next_phys_id;
            next_phys_id = next_phys_id.wrapping_add(1).max(1);
            phys_to_entity.insert(phys_id, eid);
            if geom.is_trigger {
                let center = 0.5 * (geom.world_min + geom.world_max);
                let he = (0.5 * (geom.world_max - geom.world_min)).max(Vec3::splat(0.01));
                let mut body = RigidBody::static_body(
                    phys_id,
                    center.to_array(),
                    Collider::Box {
                        half_extents: he.to_array(),
                    },
                );
                body.is_trigger = true;
                world.add_body(body);
            } else {
                world.add_trimesh(phys_id, TriMeshCollider::new(geom.triangles.clone()));
            }
        }
        (world, phys_to_entity)
    }

    pub fn build_combined_trimesh(&self, exclude: &HashSet<u64>) -> TriMeshCollider {
        let mut tris = Vec::new();
        for (&eid, geom) in &self.entities {
            if exclude.contains(&eid) || geom.is_trigger {
                continue;
            }
            tris.extend_from_slice(&geom.triangles);
        }
        TriMeshCollider::new(tris)
    }

    pub fn build_navmesh(
        &self,
        agent_radius: f32,
        agent_height: f32,
        agent_climb: f32,
        max_slope_deg: f32,
        exclude: &HashSet<u64>,
        carve_ids: &HashSet<u64>,
    ) -> (NavMesh3D, TriMeshCollider) {
        let mut tris = Vec::new();
        let mut bmin = Vec3::splat(f32::INFINITY);
        let mut bmax = Vec3::splat(f32::NEG_INFINITY);

        for (&eid, geom) in &self.entities {
            if exclude.contains(&eid) || geom.is_trigger {
                continue;
            }
            bmin = bmin.min(geom.world_min);
            bmax = bmax.max(geom.world_max);
            if !carve_ids.contains(&eid) {
                tris.extend_from_slice(&geom.triangles);
            }
        }

        if tris.is_empty() {
            let cfg = RecastConfig {
                bounds_min: Vec3::new(-4.0, -2.0, -4.0),
                bounds_max: Vec3::new(4.0, 4.0, 4.0),
                cell_size: nav_cell_size(agent_radius),
                cell_height: 0.15,
                tile_size: 32,
                agent_radius: agent_radius.max(0.1),
                agent_height: agent_height.max(0.4),
                agent_climb: agent_climb.max(0.05),
                max_slope_deg: max_slope_deg.clamp(5.0, 85.0),
            };
            return (NavMesh3D::build(cfg, &[]), TriMeshCollider::new(Vec::new()));
        }

        let cell_size = nav_cell_size(agent_radius);
        let cfg = RecastConfig {
            bounds_min: bmin - Vec3::new(1.0, 1.0, 1.0),
            bounds_max: bmax + Vec3::new(1.0, agent_height + 2.0, 1.0),
            cell_size,
            cell_height: 0.15,
            tile_size: 32,
            agent_radius: agent_radius.max(0.1),
            agent_height: agent_height.max(0.4),
            agent_climb: agent_climb.max(0.05),
            max_slope_deg: max_slope_deg.clamp(5.0, 85.0),
        };
        let mut nav = NavMesh3D::build(cfg, &tris);

        for (&eid, geom) in &self.entities {
            if exclude.contains(&eid) || geom.is_trigger {
                continue;
            }
            if carve_ids.contains(&eid) || geom.carves_navmesh {
                nav.carve_obstacle(DynamicObstacle3D::aabb(eid, geom.world_min, geom.world_max));
            }
        }

        (nav, self.build_combined_trimesh(exclude))
    }
}

pub fn build_navmesh_for_scene(
    scene: &UnifiedScene,
    agent_radius: f32,
    agent_height: f32,
    agent_climb: f32,
    max_slope_deg: f32,
) -> NavMesh3D {
    let idx = SceneSpatialIndex::build(scene, 0.0);
    let empty = HashSet::new();
    idx.build_navmesh(agent_radius, agent_height, agent_climb, max_slope_deg, &empty, &empty)
        .0
}

pub(crate) fn nav_cell_size(agent_radius: f32) -> f32 {
    let r = agent_radius.max(0.1);
    let upper = (r * 0.45).min(0.35);
    upper.max(0.05)
}

fn resolve_world_mat_recursive(
    scene: &UnifiedScene,
    eid: EntityId,
    cache: &mut BTreeMap<u64, Mat4>,
    visiting: &mut HashSet<u64>,
) -> Mat4 {
    if let Some(&m) = cache.get(&eid.0) {
        return m;
    }
    let Some(ent) = scene.entities.get(&eid) else {
        return Mat4::IDENTITY;
    };
    if !visiting.insert(eid.0) {
        return ent.transform.local_matrix();
    }
    let parent_mat = match ent.parent {
        Some(pid) if pid != eid => resolve_world_mat_recursive(scene, pid, cache, visiting),
        _ => Mat4::IDENTITY,
    };
    visiting.remove(&eid.0);
    let world = parent_mat * ent.transform.local_matrix();
    cache.insert(eid.0, world);
    world
}

pub(crate) fn extract_local_bounds(ent: &UnifiedEntity) -> Option<(Vec3, Vec3)> {
    let mesh_box = ent.mesh.as_ref().map(|m| {
        let bmin = Vec3::from_array(m.bounds_min);
        let bmax = Vec3::from_array(m.bounds_max);
        (bmin.min(bmax), bmin.max(bmax))
    });
    let phys_box = ent.physics.as_ref().map(|p| {
        if p.collider_shape.eq_ignore_ascii_case("Sphere") {
            let r = p.radius.abs().max(0.01);
            (-Vec3::splat(r), Vec3::splat(r))
        } else if p.collider_shape.eq_ignore_ascii_case("Capsule") {
            let r = p.radius.abs().max(0.01);
            let hh = p.half_extents[1].abs().max(r);
            (-Vec3::new(r, hh, r), Vec3::new(r, hh, r))
        } else {
            let he = Vec3::from_array(p.half_extents).abs().max(Vec3::splat(0.005));
            (-he, he)
        }
    });

    match (&ent.mesh, &ent.physics) {
        (Some(m), Some(p)) => {
            let mb = mesh_box.expect("mesh present");
            let pb = phys_box.expect("physics present");
            let default_mesh =
                m.bounds_min == [-0.5, -0.5, -0.5] && m.bounds_max == [0.5, 0.5, 0.5];
            let default_phys =
                p.collider_shape.eq_ignore_ascii_case("Box") && p.half_extents == [0.5, 0.5, 0.5];
            let scale = Vec3::from_array(ent.transform.scale).abs();
            let non_unit_scale = (scale - Vec3::ONE).abs().max_element() > 1e-3;
            let phys_matches_half_scale = p.collider_shape.eq_ignore_ascii_case("Box")
                && (Vec3::from_array(p.half_extents).abs() - (scale * 0.5).max(Vec3::splat(0.005)))
                    .abs()
                    .max_element()
                    <= 1e-3;
            if default_mesh
                && !default_phys
                && !(non_unit_scale
                    && m.asset_path.starts_with("primitive:")
                    && phys_matches_half_scale)
            {
                Some(pb)
            } else {
                Some(mb)
            }
        }
        (Some(_), None) => mesh_box,
        (None, Some(_)) => phys_box,
        (None, None) => {
            if let Some(w) = &ent.water_volume {
                let he = Vec3::from_array(w.half_extents).abs().max(Vec3::splat(0.01));
                Some((-he, he))
            } else if let Some(n) = &ent.nav {
                let r = n.radius.abs().max(0.1);
                let hh = (n.height.abs() * 0.5).max(0.1);
                Some((-Vec3::new(r, hh, r), Vec3::new(r, hh, r)))
            } else {
                None
            }
        }
    }
}

fn transform_aabb(world_mat: Mat4, local_min: Vec3, local_max: Vec3) -> (Vec3, Vec3) {
    let mut wmin = Vec3::splat(f32::INFINITY);
    let mut wmax = Vec3::splat(f32::NEG_INFINITY);
    for ix in [local_min.x, local_max.x] {
        for iy in [local_min.y, local_max.y] {
            for iz in [local_min.z, local_max.z] {
                let p = world_mat.transform_point3(Vec3::new(ix, iy, iz));
                wmin = wmin.min(p);
                wmax = wmax.max(p);
            }
        }
    }
    (wmin, wmax)
}

fn build_shrunk_hull(
    world_mat: Mat4,
    local_min: Vec3,
    local_max: Vec3,
    tolerance: f32,
) -> ConvexHullCollider {
    let tol = tolerance.max(0.0);
    let center = 0.5 * (local_min + local_max);
    let half = 0.5 * (local_max - local_min);
    let sx = world_mat.x_axis.truncate().length().max(1e-4);
    let sy = world_mat.y_axis.truncate().length().max(1e-4);
    let sz = world_mat.z_axis.truncate().length().max(1e-4);
    let local_shrink = Vec3::new(tol / sx, tol / sy, tol / sz);
    let shrunk_half = (half - local_shrink).max(half * 0.1).max(Vec3::splat(1e-4));
    let smin = center - shrunk_half;
    let smax = center + shrunk_half;

    let mut verts = Vec::with_capacity(8);
    for ix in [smin.x, smax.x] {
        for iy in [smin.y, smax.y] {
            for iz in [smin.z, smax.z] {
                verts.push(world_mat.transform_point3(Vec3::new(ix, iy, iz)));
            }
        }
    }
    ConvexHullCollider::new(verts)
}

fn box_world_triangles(world_mat: Mat4, lmin: Vec3, lmax: Vec3) -> Vec<[Vec3; 3]> {
    let p000 = world_mat.transform_point3(Vec3::new(lmin.x, lmin.y, lmin.z));
    let p100 = world_mat.transform_point3(Vec3::new(lmax.x, lmin.y, lmin.z));
    let p010 = world_mat.transform_point3(Vec3::new(lmin.x, lmax.y, lmin.z));
    let p110 = world_mat.transform_point3(Vec3::new(lmax.x, lmax.y, lmin.z));
    let p001 = world_mat.transform_point3(Vec3::new(lmin.x, lmin.y, lmax.z));
    let p101 = world_mat.transform_point3(Vec3::new(lmax.x, lmin.y, lmax.z));
    let p011 = world_mat.transform_point3(Vec3::new(lmin.x, lmax.y, lmax.z));
    let p111 = world_mat.transform_point3(Vec3::new(lmax.x, lmax.y, lmax.z));

    let mut tris = vec![
        // +Y (top)
        [p010, p011, p111],
        [p010, p111, p110],
        // -Y (bottom)
        [p000, p100, p101],
        [p000, p101, p001],
        // +X
        [p100, p110, p111],
        [p100, p111, p101],
        // -X
        [p000, p001, p011],
        [p000, p011, p010],
        // +Z
        [p001, p101, p111],
        [p001, p111, p011],
        // -Z
        [p000, p010, p110],
        [p000, p110, p100],
    ];
    if world_mat.determinant() < 0.0 {
        for tri in &mut tris {
            tri.swap(1, 2);
        }
    }
    tris
}

fn collect_descendants(scene: &UnifiedScene, root: EntityId, out: &mut HashSet<u64>) {
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if !out.insert(id.0) {
            continue;
        }
        if let Some(ent) = scene.entities.get(&id) {
            for &c in &ent.children {
                stack.push(c);
            }
        }
    }
}

fn apply_world_trs(scene: &mut UnifiedScene, entity_id: EntityId, world_pos: Vec3, world_rot: Quat, world_scale: Vec3) {
    let parent_world = scene
        .entities
        .get(&entity_id)
        .and_then(|e| e.parent)
        .and_then(|pid| scene.entities.get(&pid))
        .map(|p| Mat4::from_cols_array_2d(&p.world_matrix))
        .unwrap_or(Mat4::IDENTITY);
    let target_world = Mat4::from_scale_rotation_translation(world_scale, world_rot.normalize(), world_pos);
    let local_mat = parent_world.inverse() * target_world;
    if let Some(ent) = scene.get_mut(entity_id) {
        ent.transform = Transform::from_mat4(local_mat);
    }
    scene.propagate_transforms();
}

fn world_trs_of(scene: &UnifiedScene, entity_id: EntityId) -> Option<(Vec3, Quat, Vec3)> {
    let ent = scene.entities.get(&entity_id)?;
    let mat = Mat4::from_cols_array_2d(&ent.world_matrix);
    let (scale, rot, pos) = mat.to_scale_rotation_translation();
    Some((pos, rot, scale))
}

fn entity_world_bounds_or_unit(ent: &UnifiedEntity, world_mat: Mat4) -> (Vec3, Vec3) {
    let (lmin, lmax) = extract_local_bounds(ent)
        .unwrap_or((Vec3::splat(-0.5), Vec3::splat(0.5)));
    transform_aabb(world_mat, lmin, lmax)
}

fn check_entity_clearance(scene: &UnifiedScene, entity_id: u64, tol: f32) -> bool {
    let Ok(audit) = audit_overlaps(
        scene,
        AuditOverlapsRequest {
            entity_ids: None,
            ignore_parent_child: true,
            tolerance: tol,
            check_triggers: false,
        },
    ) else {
        return true;
    };
    !audit
        .overlaps
        .iter()
        .any(|o| o.entity_a == entity_id || o.entity_b == entity_id)
}

fn check_finite(name: &str, v: f32) -> Result<(), String> {
    if !v.is_finite() {
        return Err(format!("{name} must be finite (got {v})"));
    }
    Ok(())
}

fn check_finite_opt(name: &str, v: Option<f32>) -> Result<(), String> {
    if let Some(val) = v {
        check_finite(name, val)?;
    }
    Ok(())
}

fn check_finite_vec3(name: &str, v: [f32; 3]) -> Result<(), String> {
    for (idx, &c) in v.iter().enumerate() {
        if !c.is_finite() {
            return Err(format!("{name}[{idx}] must be finite (got {c})"));
        }
    }
    Ok(())
}

fn enclosing_trimesh_top(physics: &PhysicsWorld, x: f32, y: f32, z: f32) -> Option<f32> {
    let origin = Vec3::new(x, y, z);
    let mut max_top: Option<f32> = None;
    for entry in physics.trimeshes() {
        let (bmin, bmax) = entry.bounds;
        if x < bmin.x - 1e-4
            || x > bmax.x + 1e-4
            || z < bmin.z - 1e-4
            || z > bmax.z + 1e-4
            || y < bmin.y - 1e-4
            || y > bmax.y + 1e-4
        {
            continue;
        }
        let Some(up_hit) = entry.collider.raycast(origin, Vec3::Y, 50.0) else {
            continue;
        };
        if up_hit.distance <= 1e-6 {
            continue;
        }
        let Some(dn_hit) = entry.collider.raycast(origin, Vec3::NEG_Y, 50.0) else {
            continue;
        };
        if dn_hit.distance <= 1e-6 {
            continue;
        }
        let top_y = up_hit.point.y;
        // Confirm `top_y` exits this collider rather than hitting a lower interior face.
        if entry
            .collider
            .raycast(Vec3::new(x, top_y + 0.0005, z), Vec3::Y, 50.0)
            .is_some()
        {
            continue;
        }
        max_top = Some(max_top.map_or(top_y, |prev: f32| prev.max(top_y)));
    }
    max_top
}

fn ceiling_safe_ray_start_y(
    physics: &PhysicsWorld,
    x: f32,
    z: f32,
    probe_base_y: f32,
    wmax_y: f32,
    explicit_height: Option<f32>,
) -> f32 {
    if let Some(h) = explicit_height {
        return wmax_y + h.max(0.1);
    }
    let default_y = wmax_y + 10.0;
    let mut cur_y = probe_base_y.min(wmax_y);
    let max_probe_top = wmax_y + 20.0;

    for _ in 0..16 {
        // Exit any enclosing floor/prop collider first using its isolated TriMeshCollider
        // so flush-stacked props on top cannot occlude the enclosing slab's top face.
        if let Some(top_y) = enclosing_trimesh_top(physics, x, cur_y, z) {
            cur_y = top_y + 0.002;
            continue;
        }
        let rem = max_probe_top - cur_y;
        if rem <= 0.01 {
            break;
        }
        let Some(ceil_hit) =
            physics.raycast_filtered([x, cur_y, z], [0.0, 1.0, 0.0], rem, 0.0, true)
        else {
            break;
        };
        let y_hit = ceil_hit.point[1];

        // Distinguish exiting the top face of a floor/terrain slab (e.g. an entity
        // partially or fully embedded in a floor) from entering a ceiling underside.
        let body_continues_above = physics
            .raycast_filtered([x, y_hit + 0.0005, z], [0.0, 1.0, 0.0], rem, 0.0, true)
            .is_some_and(|next_hit| next_hit.body_id == ceil_hit.body_id);
        let enclosed_in_ceil_body = physics
            .trimeshes()
            .iter()
            .find(|t| t.id == ceil_hit.body_id)
            .is_some_and(|entry| {
                entry
                    .collider
                    .raycast(Vec3::new(x, cur_y, z), Vec3::NEG_Y, 50.0)
                    .is_some()
            });
        let exiting_enclosing_body = !body_continues_above
            && (y_hit < wmax_y - 1e-4
                || enclosed_in_ceil_body
                || physics
                    .raycast_filtered([x, cur_y, z], [0.0, -1.0, 0.0], 50.0, 0.0, true)
                    .is_some_and(|dn| dn.body_id == ceil_hit.body_id));
        if exiting_enclosing_body {
            cur_y = y_hit + 0.002;
            continue;
        }

        let candidate_y = if y_hit > cur_y + 0.04 {
            default_y.max(cur_y + 0.02).min(y_hit - 0.02)
        } else {
            let mid = 0.5 * (cur_y + y_hit);
            (wmax_y + 0.25)
                .min(y_hit - 0.005)
                .max(mid.min(y_hit - 0.001))
        };
        if let Some(top_y) = enclosing_trimesh_top(physics, x, candidate_y, z) {
            cur_y = top_y + 0.002;
            continue;
        }
        return candidate_y;
    }

    default_y.max(cur_y)
}

// ============================================================================
// Tool 1: place_on_ground
// ============================================================================

pub fn place_on_ground(
    scene: &mut UnifiedScene,
    req: PlaceOnGroundRequest,
) -> Result<PlacementReport, String> {
    check_finite_opt("place_on_ground.ray_start_height", req.ray_start_height)?;
    check_finite_opt("place_on_ground.max_ray_distance", req.max_ray_distance)?;
    check_finite("place_on_ground.offset_y", req.offset_y)?;

    scene.propagate_transforms();
    let eid = EntityId(req.entity_id);
    let ent = scene
        .entities
        .get(&eid)
        .ok_or_else(|| format!("entity {} not found", req.entity_id))?
        .clone();
    let prev_translation = ent.transform.translation;
    let prev_rotation = ent.transform.rotation;

    let mut exclude = HashSet::new();
    collect_descendants(scene, eid, &mut exclude);
    for &ig in &req.ignore_entities {
        exclude.insert(ig);
    }

    let index = SceneSpatialIndex::build(scene, 0.0);
    let (physics, phys_map) = index.build_physics_world(&exclude, None, false);

    let (world_pos, world_rot, world_scale) =
        world_trs_of(scene, eid).ok_or_else(|| format!("entity {} missing", req.entity_id))?;
    let world_mat = Mat4::from_scale_rotation_translation(world_scale, world_rot, world_pos);
    let (lmin, lmax) = extract_local_bounds(&ent).unwrap_or((Vec3::splat(-0.5), Vec3::splat(0.5)));
    let (wmin, wmax) = transform_aabb(world_mat, lmin, lmax);
    let probe_base_y = (0.5 * (wmin.y + wmax.y)).min(wmax.y);

    let max_dist = req.max_ray_distance.unwrap_or(200.0).max(1.0);

    let half_x = ((wmax.x - wmin.x) * 0.4).max(0.0);
    let half_z = ((wmax.z - wmin.z) * 0.4).max(0.0);
    let sample_offsets = [
        (0.0, 0.0),
        (half_x, half_z),
        (-half_x, half_z),
        (half_x, -half_z),
        (-half_x, -half_z),
    ];

    let mut center_hit: Option<(Vec3, Vec3, Option<u64>)> = None;
    let mut best_hit: Option<(f32, Vec3, Vec3, Option<u64>)> = None;
    for (idx, (ox, oz)) in sample_offsets.into_iter().enumerate() {
        let sx = world_pos.x + ox;
        let sz = world_pos.z + oz;
        let ray_y = ceiling_safe_ray_start_y(
            &physics,
            sx,
            sz,
            probe_base_y,
            wmax.y,
            req.ray_start_height,
        );
        let origin = [sx, ray_y, sz];
        if let Some(hit) = physics.raycast_filtered(origin, [0.0, -1.0, 0.0], max_dist, 0.0, true) {
            if hit.normal[1] > 0.1 {
                let hit_y = hit.point[1];
                let hit_pt = Vec3::from_array(hit.point);
                let hit_norm = Vec3::from_array(hit.normal).normalize_or_zero();
                let hit_sup = phys_map.get(&hit.body_id).copied();
                if idx == 0 {
                    center_hit = Some((hit_pt, hit_norm, hit_sup));
                }
                if best_hit.as_ref().is_none_or(|(by, _, _, _)| hit_y > *by) {
                    best_hit = Some((hit_y, hit_pt, hit_norm, hit_sup));
                }
            }
        }
    }

    let Some((p_c, n, support_id)) = center_hit.or_else(|| {
        best_hit.map(|(_, pt, norm, sid)| (pt, norm, sid))
    }) else {
        return Err(format!(
            "place_on_ground: no supporting ground collider found below entity {} at ({:.2}, {:.2})",
            req.entity_id, world_pos.x, world_pos.z
        ));
    };

    let new_world_rot = if req.align_to_normal && n.length_squared() > 0.5 {
        let align = Quat::from_rotation_arc(Vec3::Y, n);
        (align * world_rot).normalize()
    } else {
        world_rot
    };

    let rot_scale_mat = Mat4::from_scale_rotation_translation(world_scale, new_world_rot, Vec3::ZERO);
    let mut min_proj = f32::INFINITY;
    for ix in [lmin.x, lmax.x] {
        for iy in [lmin.y, lmax.y] {
            for iz in [lmin.z, lmax.z] {
                let rel_corner = rot_scale_mat.transform_point3(Vec3::new(ix, iy, iz));
                min_proj = min_proj.min(rel_corner.dot(n));
            }
        }
    }
    let target_y = p_c.y
        - ((world_pos.x - p_c.x) * n.x + (world_pos.z - p_c.z) * n.z + min_proj) / n.y
        + req.offset_y;
    let new_world_pos = Vec3::new(world_pos.x, target_y, world_pos.z);

    apply_world_trs(scene, eid, new_world_pos, new_world_rot, world_scale);

    let updated = scene
        .entities
        .get(&eid)
        .ok_or_else(|| "entity missing after update".to_string())?;
    let clearance_ok = check_entity_clearance(scene, req.entity_id, 0.005);

    Ok(PlacementReport {
        applied: true,
        entity_id: req.entity_id,
        previous_translation: prev_translation,
        new_translation: updated.transform.translation,
        previous_rotation: prev_rotation,
        new_rotation: updated.transform.rotation,
        support_entity_id: support_id,
        contact_point: Some(p_c.to_array()),
        contact_normal: Some(n.to_array()),
        clearance_ok,
        notes: vec![format!(
            "Grounded entity {} onto support {:?} at y={:.3}",
            req.entity_id, support_id, p_c.y
        )],
    })
}

// ============================================================================
// Tool 2: snap_against_wall
// ============================================================================

pub fn snap_against_wall(
    scene: &mut UnifiedScene,
    req: SnapAgainstWallRequest,
) -> Result<PlacementReport, String> {
    if let Some(d) = req.direction {
        check_finite_vec3("snap_against_wall.direction", d)?;
    }
    check_finite_opt("snap_against_wall.max_distance", req.max_distance)?;
    check_finite("snap_against_wall.gap", req.gap)?;

    scene.propagate_transforms();
    let eid = EntityId(req.entity_id);
    let ent = scene
        .entities
        .get(&eid)
        .ok_or_else(|| format!("entity {} not found", req.entity_id))?
        .clone();
    let prev_translation = ent.transform.translation;
    let prev_rotation = ent.transform.rotation;

    let mut exclude = HashSet::new();
    collect_descendants(scene, eid, &mut exclude);

    let only_set = req.wall_entity_id.map(|wid| {
        let mut s = HashSet::new();
        s.insert(wid);
        s
    });
    if let Some(wid) = req.wall_entity_id {
        if !scene.entities.contains_key(&EntityId(wid)) {
            return Err(format!("wall_entity_id {wid} not found"));
        }
    }

    let index = SceneSpatialIndex::build(scene, 0.0);
    let (physics, phys_map) = index.build_physics_world(&exclude, only_set.as_ref(), false);

    let (world_pos, world_rot, world_scale) =
        world_trs_of(scene, eid).ok_or_else(|| format!("entity {} missing", req.entity_id))?;
    let world_mat = Mat4::from_scale_rotation_translation(world_scale, world_rot, world_pos);
    let (lmin, lmax) = extract_local_bounds(&ent).unwrap_or((Vec3::splat(-0.5), Vec3::splat(0.5)));
    let (wmin, wmax) = transform_aabb(world_mat, lmin, lmax);
    let center = 0.5 * (wmin + wmax);

    let max_dist = req.max_distance.unwrap_or(25.0).max(0.1);
    let candidate_dirs: Vec<Vec3> = if let Some(d) = req.direction {
        let v = Vec3::from_array(d);
        let n = v
            .try_normalize()
            .ok_or_else(|| "snap_against_wall: direction must be non-zero".to_string())?;
        vec![n]
    } else {
        vec![
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Z,
            Vec3::NEG_Z,
            Vec3::new(1.0, 0.0, 1.0).normalize(),
            Vec3::new(-1.0, 0.0, 1.0).normalize(),
            Vec3::new(1.0, 0.0, -1.0).normalize(),
            Vec3::new(-1.0, 0.0, -1.0).normalize(),
        ]
    };

    let y_samples = [
        center.y,
        (wmin.y + 0.25 * (wmax.y - wmin.y)).min(wmax.y),
        (wmax.y - 0.25 * (wmax.y - wmin.y)).max(wmin.y),
    ];

    let mut best_hit: Option<(f32, Vec3, Vec3, Option<u64>)> = None;
    for dir in candidate_dirs {
        for &sy in &y_samples {
            let origin = [center.x, sy, center.z];
            if let Some(hit) = physics.raycast_filtered(origin, dir.to_array(), max_dist, 0.0, true) {
                let hn = Vec3::from_array(hit.normal).normalize_or_zero();
                if hn.y.abs() < 0.5
                    && best_hit.as_ref().is_none_or(|(bd, _, _, _)| hit.distance < *bd)
                {
                    best_hit = Some((
                        hit.distance,
                        Vec3::from_array(hit.point),
                        hn,
                        phys_map.get(&hit.body_id).copied(),
                    ));
                }
            }
        }
    }

    let Some((_, hit_point, hit_normal, wall_id)) = best_hit else {
        return Err(format!(
            "snap_against_wall: no vertical wall hit within {:.2}m for entity {}",
            max_dist, req.entity_id
        ));
    };

    let horiz_normal = Vec3::new(hit_normal.x, 0.0, hit_normal.z)
        .try_normalize()
        .unwrap_or(hit_normal);
    let new_world_rot = if req.align_to_wall_normal {
        let target_quat = Quat::from_rotation_arc(Vec3::NEG_Z, horiz_normal);
        target_quat.normalize()
    } else {
        world_rot
    };

    let rot_mat = Mat4::from_scale_rotation_translation(world_scale, new_world_rot, world_pos);
    let mut center_to_wall_face = 0.0f32;
    for ix in [lmin.x, lmax.x] {
        for iy in [lmin.y, lmax.y] {
            for iz in [lmin.z, lmax.z] {
                let corner_world = rot_mat.transform_point3(Vec3::new(ix, iy, iz));
                let proj = (corner_world - world_pos).dot(-horiz_normal);
                if proj > center_to_wall_face {
                    center_to_wall_face = proj;
                }
            }
        }
    }

    let delta_along_n =
        (hit_point - world_pos).dot(horiz_normal) + center_to_wall_face + req.gap;
    let new_world_pos = world_pos + horiz_normal * delta_along_n;
    apply_world_trs(scene, eid, new_world_pos, new_world_rot, world_scale);

    let mut notes = vec![format!(
        "Snapped entity {} against wall {:?} at ({:.3}, {:.3}, {:.3})",
        req.entity_id, wall_id, hit_point.x, hit_point.y, hit_point.z
    )];

    if req.keep_on_ground {
        let ground_rep = place_on_ground(
            scene,
            PlaceOnGroundRequest {
                entity_id: req.entity_id,
                ray_start_height: None,
                max_ray_distance: Some(100.0),
                offset_y: 0.0,
                align_to_normal: false,
                ignore_entities: Vec::new(),
            },
        )?;
        notes.extend(ground_rep.notes);
    }

    let updated = scene
        .entities
        .get(&eid)
        .ok_or_else(|| "entity missing after wall snap".to_string())?;
    let clearance_ok = check_entity_clearance(scene, req.entity_id, 0.005);

    Ok(PlacementReport {
        applied: true,
        entity_id: req.entity_id,
        previous_translation: prev_translation,
        new_translation: updated.transform.translation,
        previous_rotation: prev_rotation,
        new_rotation: updated.transform.rotation,
        support_entity_id: wall_id,
        contact_point: Some(hit_point.to_array()),
        contact_normal: Some(hit_normal.to_array()),
        clearance_ok,
        notes,
    })
}

// ============================================================================
// Tool 3: fill_room_layout
// ============================================================================

struct XorShift(u64);
impl XorShift {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn next_f32(&mut self) -> f32 {
        (self.next_u64() as f32) / (u64::MAX as f32)
    }
}

pub fn fill_room_layout(
    scene: &mut UnifiedScene,
    req: FillRoomLayoutRequest,
) -> Result<FillRoomLayoutReport, String> {
    if let Some(v) = req.room_bounds_min {
        check_finite_vec3("fill_room_layout.room_bounds_min", v)?;
    }
    if let Some(v) = req.room_bounds_max {
        check_finite_vec3("fill_room_layout.room_bounds_max", v)?;
    }
    check_finite("fill_room_layout.min_spacing", req.min_spacing)?;
    check_finite(
        "fill_room_layout.walkable_corridor_width",
        req.walkable_corridor_width,
    )?;
    for (i, item) in req.items.iter().enumerate() {
        check_finite_vec3(
            &format!("fill_room_layout.items[{i}].half_extents"),
            item.half_extents,
        )?;
    }

    scene.propagate_transforms();

    let (room_min, room_max) = if let (Some(bmin), Some(bmax)) =
        (req.room_bounds_min, req.room_bounds_max)
    {
        (Vec3::from_array(bmin), Vec3::from_array(bmax))
    } else if let Some(rid) = req.room_entity_id {
        let ent = scene
            .entities
            .get(&EntityId(rid))
            .ok_or_else(|| format!("room_entity_id {rid} not found"))?;
        let wm = Mat4::from_cols_array_2d(&ent.world_matrix);
        let (wmin, wmax) = entity_world_bounds_or_unit(ent, wm);
        (
            Vec3::new(wmin.x, wmax.y, wmin.z),
            Vec3::new(wmax.x, wmax.y + 3.0, wmax.z),
        )
    } else {
        return Err(
            "fill_room_layout requires room_entity_id or both room_bounds_min and room_bounds_max"
                .to_string(),
        );
    };

    if room_max.x <= room_min.x + 0.5 || room_max.z <= room_min.z + 0.5 {
        return Err("fill_room_layout: room XZ dimensions too small".to_string());
    }

    let index = SceneSpatialIndex::build(scene, 0.0);
    let empty_set = HashSet::new();
    let (physics, _) = index.build_physics_world(&empty_set, None, false);

    let agent_radius = (req.walkable_corridor_width.max(0.4) * 0.5).max(0.2);
    let (mut nav, _) = index.build_navmesh(agent_radius, 1.8, 0.45, 46.0, &empty_set, &empty_set);

    let room_center = Vec3::new(
        0.5 * (room_min.x + room_max.x),
        room_min.y,
        0.5 * (room_min.z + room_max.z),
    );
    let corridor_start = Vec3::new(room_min.x + agent_radius + 0.3, room_min.y, room_center.z);
    let corridor_goal = Vec3::new(room_max.x - agent_radius - 0.3, room_min.y, room_center.z);
    let path_extents = Vec3::new(2.0, 2.0, 2.0);
    let initial_nav_ok = nav.poly_count() > 0
        && nav
            .find_path(corridor_start, corridor_goal, path_extents)
            .is_some();

    let mut existing_hulls: Vec<ConvexHullCollider> = index
        .entities
        .values()
        .filter(|g| !g.is_trigger && g.world_max.y > room_min.y + 0.15)
        .map(|g| g.shrunk_hull.clone())
        .collect();

    let mut rng = XorShift::new(req.seed);
    let mut spawned_ids = Vec::new();
    let mut placed_count = 0usize;
    let mut rejected_count = 0usize;
    let mut notes = Vec::new();
    let spacing = req.min_spacing.max(0.05);

    let sample_floor_y = |x: f32, z: f32| -> f32 {
        let probe_base_y = (room_min.y + 0.5).min((room_max.y - 0.05).max(room_min.y + 0.05));
        let start_y = ceiling_safe_ray_start_y(
            &physics,
            x,
            z,
            probe_base_y,
            (room_min.y + 0.2).max(probe_base_y),
            None,
        )
        .min((room_max.y - 0.05).max(room_min.y + 0.2));
        let origin = [x, start_y, z];
        let max_d = (start_y - room_min.y) + 6.0;
        if let Some(hit) = physics.raycast_filtered(origin, [0.0, -1.0, 0.0], max_d, 0.0, true) {
            if hit.normal[1] > 0.2 {
                return hit.point[1];
            }
        }
        room_min.y
    };

    let mut temp_obs_id = 10_000_000u64;
    for spec in &req.items {
        let he = Vec3::from_array(spec.half_extents).abs().max(Vec3::splat(0.1));
        let role = if spec.placement_role.is_empty() {
            req.layout_style.as_str()
        } else {
            spec.placement_role.as_str()
        };

        for idx in 0..spec.count {
            let mut candidates: Vec<(Vec3, f32)> = Vec::new();
            let margin_x = he.x + 0.15;
            let margin_z = he.z + 0.15;
            let usable_min_x = room_min.x + margin_x;
            let usable_max_x = room_max.x - margin_x;
            let usable_min_z = room_min.z + margin_z;
            let usable_max_z = room_max.z - margin_z;

            if usable_max_x <= usable_min_x || usable_max_z <= usable_min_z {
                rejected_count += 1;
                notes.push(format!("Item {} does not fit in room bounds", spec.name));
                continue;
            }

            match role {
                "corner" => {
                    let corners = [
                        (Vec3::new(usable_min_x, room_min.y, usable_min_z), 0.0),
                        (Vec3::new(usable_max_x, room_min.y, usable_min_z), -std::f32::consts::FRAC_PI_2),
                        (Vec3::new(usable_max_x, room_min.y, usable_max_z), std::f32::consts::PI),
                        (Vec3::new(usable_min_x, room_min.y, usable_max_z), std::f32::consts::FRAC_PI_2),
                    ];
                    let start_c = (idx as usize + (rng.next_u64() as usize)) % 4;
                    for c_off in 0..4 {
                        candidates.push(corners[(start_c + c_off) % 4]);
                    }
                }
                "center" => {
                    candidates.push((room_center, 0.0));
                    for _ in 0..16 {
                        let rx = (rng.next_f32() - 0.5) * (usable_max_x - usable_min_x) * 0.5;
                        let rz = (rng.next_f32() - 0.5) * (usable_max_z - usable_min_z) * 0.5;
                        candidates.push((
                            Vec3::new(
                                (room_center.x + rx).clamp(usable_min_x, usable_max_x),
                                room_min.y,
                                (room_center.z + rz).clamp(usable_min_z, usable_max_z),
                            ),
                            0.0,
                        ));
                    }
                }
                "grid" | "cluster" => {
                    let step_x = (he.x * 2.0 + spacing).max(0.5);
                    let step_z = (he.z * 2.0 + spacing).max(0.5);
                    let mut x = usable_min_x;
                    while x <= usable_max_x {
                        let mut z = usable_min_z;
                        while z <= usable_max_z {
                            candidates.push((Vec3::new(x, room_min.y, z), 0.0));
                            z += step_z;
                        }
                        x += step_x;
                    }
                    // Deterministic shuffle via seed
                    let n = candidates.len();
                    if n > 1 {
                        for i in (1..n).rev() {
                            let j = (rng.next_u64() as usize) % (i + 1);
                            candidates.swap(i, j);
                        }
                    }
                }
                _ => {
                    // "wall" / "perimeter" / "office" / "arena": sample perimeter walls first, then interior grid
                    let step_x = (he.x * 2.0 + spacing).max(0.5);
                    let step_z = (he.z * 2.0 + spacing).max(0.5);
                    let mut x = usable_min_x;
                    while x <= usable_max_x {
                        candidates.push((Vec3::new(x, room_min.y, usable_min_z), 0.0));
                        candidates.push((Vec3::new(x, room_min.y, usable_max_z), std::f32::consts::PI));
                        x += step_x;
                    }
                    let mut z = usable_min_z + step_z;
                    while z < usable_max_z {
                        candidates.push((Vec3::new(usable_min_x, room_min.y, z), std::f32::consts::FRAC_PI_2));
                        candidates.push((Vec3::new(usable_max_x, room_min.y, z), -std::f32::consts::FRAC_PI_2));
                        z += step_z;
                    }
                    let start_rot = (idx as usize * 3 + (rng.next_u64() as usize)) % candidates.len().max(1);
                    if !candidates.is_empty() {
                        candidates.rotate_left(start_rot);
                    }
                }
            }

            let mut placed_pose: Option<(Vec3, Quat)> = None;
            for (cand_xz, yaw) in candidates {
                let floor_y = sample_floor_y(cand_xz.x, cand_xz.z);
                let pos = Vec3::new(cand_xz.x, floor_y + he.y, cand_xz.z);
                let rot = Quat::from_rotation_y(yaw);
                let mat = Mat4::from_scale_rotation_translation(Vec3::ONE, rot, pos);
                let (cmin, cmax) = transform_aabb(mat, -he, he);
                if cmin.x < room_min.x - 1e-3
                    || cmax.x > room_max.x + 1e-3
                    || cmin.z < room_min.z - 1e-3
                    || cmax.z > room_max.z + 1e-3
                {
                    continue;
                }
                let padded_hull = build_shrunk_hull(
                    mat,
                    -he - Vec3::new(spacing * 0.5, 0.0, spacing * 0.5),
                    he + Vec3::new(spacing * 0.5, 0.0, spacing * 0.5),
                    0.0,
                );
                if existing_hulls.iter().any(|h| gjk_intersects(&padded_hull, h)) {
                    continue;
                }

                if initial_nav_ok {
                    temp_obs_id += 1;
                    nav.carve_obstacle(DynamicObstacle3D::aabb(temp_obs_id, cmin, cmax));
                    let ok = nav
                        .find_path(corridor_start, corridor_goal, path_extents)
                        .is_some();
                    if !ok {
                        nav.uncarve_obstacle(temp_obs_id);
                        continue;
                    }
                }

                existing_hulls.push(build_shrunk_hull(mat, -he, he, 0.0));
                placed_pose = Some((pos, rot));
                break;
            }

            if let Some((pos, rot)) = placed_pose {
                let ent_name = if spec.count > 1 {
                    format!("{}_{}", spec.name, idx + 1)
                } else {
                    spec.name.clone()
                };
                let tr = Transform::from_trs(pos, rot, Vec3::ONE);
                let spawned_id = if let Some(prefab) = &spec.prefab_name {
                    let ids = scene.spawn_prefab(prefab, idx, Some(tr));
                    if let Some(&first) = ids.first() {
                        first
                    } else {
                        spawn_layout_entity(scene, &ent_name, spec, tr, he)
                    }
                } else {
                    spawn_layout_entity(scene, &ent_name, spec, tr, he)
                };
                spawned_ids.push(spawned_id.0);
                placed_count += 1;
            } else {
                rejected_count += 1;
                notes.push(format!(
                    "Could not place {} instance {} without overlap or blocking corridor",
                    spec.name,
                    idx + 1
                ));
            }
        }
    }

    scene.propagate_transforms();
    let walkable_verified = if initial_nav_ok {
        nav.find_path(corridor_start, corridor_goal, path_extents)
            .is_some()
    } else {
        true
    };

    Ok(FillRoomLayoutReport {
        spawned_entity_ids: spawned_ids,
        placed_count,
        rejected_count,
        navmesh_polys: nav.poly_count(),
        walkable_verified,
        notes,
    })
}

fn spawn_layout_entity(
    scene: &mut UnifiedScene,
    name: &str,
    spec: &RoomLayoutItemSpec,
    tr: Transform,
    he: Vec3,
) -> EntityId {
    let eid = scene.spawn(name.to_string());
    if let Some(ent) = scene.get_mut(eid) {
        ent.transform = tr;
        ent.tags.insert("prop".to_string());
        if let Some(tag) = &spec.tag {
            ent.tags.insert(tag.clone());
        }
        ent.mesh = Some(MeshRef {
            asset_path: spec
                .asset_path
                .clone()
                .unwrap_or_else(|| "primitive:cube".to_string()),
            bounds_min: (-he).to_array(),
            bounds_max: he.to_array(),
            ..Default::default()
        });
        ent.physics = Some(PhysicsComponentRef {
            half_extents: he.to_array(),
            ..Default::default()
        });
    }
    eid
}

// ============================================================================
// Tool 4: keep_walkable_clearance
// ============================================================================

fn verify_corridor(
    nav: &NavMesh3D,
    trimesh: &TriMeshCollider,
    start: Vec3,
    goal: Vec3,
    req: &WalkableClearanceRequest,
) -> Option<(Vec<Vec3>, f32)> {
    let radius = req.min_clearance_radius;
    let height = req.agent_height;
    let climb = req.agent_climb;
    let max_slope_deg = req.max_slope_deg;
    let extents = Vec3::new(radius.max(0.5) * 3.0, height.max(1.0) * 1.5, radius.max(0.5) * 3.0);
    let path = nav.find_path(start, goal, extents)?;
    if path.waypoints.is_empty() {
        return None;
    }

    let half_h = (height * 0.5).max(radius + 0.05);
    let first_wp = path.waypoints[0];
    let mut ctrl = CharacterController::new(Vec3::new(first_wp.x, first_wp.y + half_h + 0.05, first_wp.z));
    ctrl.radius = radius.max(0.15);
    ctrl.half_height = half_h;
    ctrl.standing_half_height = half_h;
    ctrl.step_height = climb.max(0.1);
    ctrl.max_slope_deg = max_slope_deg.clamp(5.0, 85.0);
    ctrl.floor_y_limit = None;

    let world = CharacterCollisionWorld {
        obstacles: &[],
        trimeshes: &[trimesh],
        hulls: &[],
        floor_y: None,
    };

    // Settle onto floor
    ctrl.move_and_slide_world(Vec3::new(0.0, -0.25, 0.0), 1.0 / 60.0, &world, Vec3::ZERO);

    for wp in path.waypoints.iter().skip(1) {
        let init_dist = Vec3::new(wp.x - ctrl.pos.x, 0.0, wp.z - ctrl.pos.z).length();
        let nominal_step = (ctrl.radius * 0.6).max(0.05);
        let max_steps = ((init_dist / nominal_step).ceil() as usize)
            .saturating_mul(3)
            .max(120);
        let mut steps = 0usize;
        while steps < max_steps {
            steps += 1;
            let to_wp = Vec3::new(wp.x - ctrl.pos.x, 0.0, wp.z - ctrl.pos.z);
            let dist = to_wp.length();
            if dist <= (ctrl.radius * 0.75).max(0.2) {
                break;
            }
            let step_len = dist.min(nominal_step).max(0.05);
            let dir = to_wp / dist;
            let desired = dir * step_len + Vec3::new(0.0, -0.15, 0.0);
            let moved = ctrl.move_and_slide_world(desired, 1.0 / 60.0, &world, Vec3::ZERO);
            let horiz_moved = Vec3::new(moved.x, 0.0, moved.z).length();
            if horiz_moved < step_len * 0.15 {
                return None;
            }
        }
    }

    let last = *path.waypoints.last()?;
    let final_dist = Vec3::new(ctrl.pos.x - last.x, 0.0, ctrl.pos.z - last.z).length();
    if final_dist > (ctrl.radius * 1.5).max(0.6) {
        return None;
    }

    Some((path.waypoints, path.total_length))
}

fn dist_sq_point_to_polyline_xz(p: Vec3, poly: &[Vec3]) -> (f32, Vec3) {
    if poly.is_empty() {
        return (f32::INFINITY, Vec3::X);
    }
    if poly.len() == 1 {
        let d = Vec3::new(p.x - poly[0].x, 0.0, p.z - poly[0].z);
        return (d.length_squared(), d.normalize_or_zero());
    }
    let mut best_sq = f32::INFINITY;
    let mut best_seg_dir = Vec3::Z;
    for w in poly.windows(2) {
        let a = Vec3::new(w[0].x, 0.0, w[0].z);
        let b = Vec3::new(w[1].x, 0.0, w[1].z);
        let ab = b - a;
        let ab_len_sq = ab.length_squared();
        let t = if ab_len_sq > 1e-8 {
            ((Vec3::new(p.x, 0.0, p.z) - a).dot(ab) / ab_len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let closest = a + ab * t;
        let sq = Vec3::new(p.x, 0.0, p.z).distance_squared(closest);
        if sq < best_sq {
            best_sq = sq;
            best_seg_dir = ab.try_normalize().unwrap_or(Vec3::Z);
        }
    }
    (best_sq, best_seg_dir)
}

pub fn keep_walkable_clearance(
    scene: &mut UnifiedScene,
    req: WalkableClearanceRequest,
) -> Result<WalkableClearanceReport, String> {
    check_finite_vec3("keep_walkable_clearance.start", req.start)?;
    check_finite_vec3("keep_walkable_clearance.goal", req.goal)?;
    check_finite(
        "keep_walkable_clearance.min_clearance_radius",
        req.min_clearance_radius,
    )?;
    check_finite("keep_walkable_clearance.agent_height", req.agent_height)?;
    check_finite("keep_walkable_clearance.agent_climb", req.agent_climb)?;
    check_finite("keep_walkable_clearance.max_slope_deg", req.max_slope_deg)?;

    scene.propagate_transforms();
    let start = Vec3::from_array(req.start);
    let goal = Vec3::from_array(req.goal);

    let has_explicit_floor = scene.entities.values().any(|e| {
        let low = e.name.to_ascii_lowercase();
        e.tags.contains("floor")
            || e.tags.contains("ground")
            || e.tags.contains("terrain")
            || low.contains("floor")
            || low.contains("ground")
            || low.contains("terrain")
            || low.contains("courtyard")
            || low.contains("platform")
            || low.contains("slab")
    });
    let mut eval_owned: Option<UnifiedScene> = if !has_explicit_floor {
        let mut cloned = scene.clone();
        let pre_idx = SceneSpatialIndex::build(&cloned, 0.0);
        let mut min_x = start.x.min(goal.x);
        let mut max_x = start.x.max(goal.x);
        let mut min_z = start.z.min(goal.z);
        let mut max_z = start.z.max(goal.z);
        let mut min_y = f32::INFINITY;
        for geom in pre_idx.entities.values() {
            min_x = min_x.min(geom.world_min.x);
            max_x = max_x.max(geom.world_max.x);
            min_z = min_z.min(geom.world_min.z);
            max_z = max_z.max(geom.world_max.z);
            if geom.world_min.y <= start.y.min(goal.y) + 0.05 {
                min_y = min_y.min(geom.world_min.y);
            }
        }
        let cx = 0.5 * (min_x + max_x);
        let cz = 0.5 * (min_z + max_z);
        let hx = (0.5 * (max_x - min_x) + 12.0).max(16.0);
        let hz = (0.5 * (max_z - min_z) + 12.0).max(16.0);
        let floor_top_y = if min_y.is_finite() {
            min_y.min(start.y.min(goal.y)) - 0.01
        } else {
            (start.y.min(goal.y) - 0.5).min(0.0) - 0.01
        };
        let fid = cloned.spawn("__Eval_Implicit_Floor");
        if let Some(ent) = cloned.get_mut(fid) {
            ent.transform = aether_core::world_doc::Transform::from_trs(
                Vec3::new(cx, floor_top_y - 0.5, cz),
                glam::Quat::IDENTITY,
                Vec3::ONE,
            );
            ent.tags.insert("floor".into());
            ent.mesh = Some(aether_core::world_doc::MeshRef {
                asset_path: "primitive:plane".into(),
                bounds_min: [-hx, -0.5, -hz],
                bounds_max: [hx, 0.5, hz],
                ..Default::default()
            });
            ent.physics = Some(aether_core::world_doc::PhysicsComponentRef {
                body_type: "Static".into(),
                half_extents: [hx, 0.5, hz],
                ..Default::default()
            });
        }
        cloned.propagate_transforms();
        Some(cloned)
    } else {
        None
    };
    let eval_scene: &mut UnifiedScene = eval_owned.as_mut().unwrap_or(scene);

    let is_static_structure = |s: &UnifiedScene, eid: u64| -> bool {
        s.entities.get(&EntityId(eid)).is_some_and(|e| {
            let low = e.name.to_ascii_lowercase();
            e.tags.contains("floor")
                || e.tags.contains("ground")
                || e.tags.contains("terrain")
                || e.tags.contains("root")
                || e.tags.contains("wall")
                || low.contains("floor")
                || low.contains("ground")
                || low.contains("terrain")
                || low.contains("courtyard")
                || low.contains("slab")
                || low == "world"
        })
    };

    let index = SceneSpatialIndex::build(eval_scene, 0.0);
    let empty_set = HashSet::new();
    let (nav, trimesh) = index.build_navmesh(
        req.min_clearance_radius,
        req.agent_height,
        req.agent_climb,
        req.max_slope_deg,
        &empty_set,
        &empty_set,
    );

    // Build baseline NavMesh without movable entities to find ideal corridor
    let movable_set: HashSet<u64> = req.movable_entity_ids.iter().copied().collect();
    let baseline_exclude: HashSet<u64> = if !movable_set.is_empty() {
        movable_set.clone()
    } else {
        index
            .entities
            .iter()
            .filter(|(&eid, geom)| !geom.is_trigger && !is_static_structure(eval_scene, eid))
            .map(|(&eid, _)| eid)
            .collect()
    };
    let (baseline_nav, _) = index.build_navmesh(
        req.min_clearance_radius,
        req.agent_height,
        req.agent_climb,
        req.max_slope_deg,
        &baseline_exclude,
        &empty_set,
    );
    let extents = Vec3::new(
        req.min_clearance_radius.max(0.5) * 3.0,
        req.agent_height.max(1.0) * 1.5,
        req.min_clearance_radius.max(0.5) * 3.0,
    );
    let ideal_path = baseline_nav
        .find_path(start, goal, extents)
        .map(|p| p.waypoints)
        .unwrap_or_else(|| vec![start, goal]);

    let mut blocking_entities = Vec::new();
    for (&eid, geom) in &index.entities {
        if geom.is_trigger || is_static_structure(eval_scene, eid) {
            continue;
        }
        // Only consider entities at walkable height overlapping the corridor
        if geom.world_max.y < start.y.min(goal.y) + 0.05
            || geom.world_min.y > start.y.max(goal.y) + req.agent_height
        {
            continue;
        }
        let center = 0.5 * (geom.world_min + geom.world_max);
        let half_diag_xz = Vec3::new(
            0.5 * (geom.world_max.x - geom.world_min.x),
            0.0,
            0.5 * (geom.world_max.z - geom.world_min.z),
        )
        .length();
        let (d_sq, _) = dist_sq_point_to_polyline_xz(center, &ideal_path);
        let thresh = req.min_clearance_radius + half_diag_xz + 0.1;
        if d_sq <= thresh * thresh && (movable_set.is_empty() || movable_set.contains(&eid)) {
            blocking_entities.push(eid);
        }
    }

    if blocking_entities.is_empty() {
        if let Some((wps, len)) = verify_corridor(&nav, &trimesh, start, goal, &req) {
            return Ok(WalkableClearanceReport {
                clear: true,
                path_waypoints: wps.into_iter().map(|v| v.to_array()).collect(),
                path_length: len,
                navmesh_polys: nav.poly_count(),
                relocated_entities: Vec::new(),
                blocking_entities: Vec::new(),
                notes: vec!["Corridor already clear and traversable".to_string()],
            });
        }
    }

    let mut relocated = Vec::new();
    let mut notes = Vec::new();

    let candidate_movables: Vec<u64> = if !req.movable_entity_ids.is_empty() {
        req.movable_entity_ids.clone()
    } else {
        blocking_entities.clone()
    };

    if req.auto_relocate && !candidate_movables.is_empty() {
        for &mid in &candidate_movables {
            if !blocking_entities.is_empty() && !blocking_entities.contains(&mid) {
                continue;
            }
            let Some(ent_snap) = eval_scene.entities.get(&EntityId(mid)).cloned() else {
                continue;
            };
            let prev_trans = ent_snap.transform.translation;
            let Some((world_pos, world_rot, world_scale)) =
                world_trs_of(eval_scene, EntityId(mid))
            else {
                continue;
            };
            let cur_index = SceneSpatialIndex::build(eval_scene, 0.0);
            let Some(geom) = cur_index.entities.get(&mid).cloned() else {
                continue;
            };
            let center = 0.5 * (geom.world_min + geom.world_max);
            let (_, seg_dir) = dist_sq_point_to_polyline_xz(center, &ideal_path);
            let perp = Vec3::new(-seg_dir.z, 0.0, seg_dir.x).normalize_or_zero();
            let half_xz = Vec3::new(
                0.5 * (geom.world_max.x - geom.world_min.x),
                0.0,
                0.5 * (geom.world_max.z - geom.world_min.z),
            )
            .length();
            let base_push = req.min_clearance_radius + half_xz + 0.25;

            let mut exclude = HashSet::new();
            collect_descendants(eval_scene, EntityId(mid), &mut exclude);
            let (physics, _) = cur_index.build_physics_world(&exclude, None, false);

            let mut moved = false;
            let mut best_fallback: Option<(f32, Vec3)> = None;
            'search: for mul in [0.25f32, 0.45, 0.7, 1.0, 1.4, 2.0, 3.0] {
                for sign in [1.0f32, -1.0] {
                    let cand_pos = world_pos + perp * (base_push * mul * sign);
                    let cand_mat =
                        Mat4::from_scale_rotation_translation(world_scale, world_rot, cand_pos);
                    let cand_hull = build_shrunk_hull(
                        cand_mat,
                        geom.local_min,
                        geom.local_max,
                        0.005,
                    );
                    let overlaps_any = cur_index
                        .entities
                        .iter()
                        .filter(|(&oid, og)| {
                            !exclude.contains(&oid)
                                && !og.is_trigger
                                && og.world_max.y > geom.world_min.y + 0.05
                        })
                        .any(|(_, og)| gjk_intersects(&cand_hull, &og.shrunk_hull));
                    if overlaps_any {
                        continue;
                    }
                    let (cand_wmin, cand_wmax) =
                        transform_aabb(cand_mat, geom.local_min, geom.local_max);
                    let cand_probe_y = (0.5 * (cand_wmin.y + cand_wmax.y)).min(cand_wmax.y);
                    let cand_ray_y = ceiling_safe_ray_start_y(
                        &physics,
                        cand_pos.x,
                        cand_pos.z,
                        cand_probe_y,
                        cand_wmax.y,
                        None,
                    );
                    let has_ground = physics
                        .raycast_filtered(
                            [cand_pos.x, cand_ray_y, cand_pos.z],
                            [0.0, -1.0, 0.0],
                            25.0,
                            0.0,
                            true,
                        )
                        .is_some_and(|h| h.normal[1] > 0.2);
                    if !has_ground {
                        continue;
                    }

                    let (cand_d_sq, _) = dist_sq_point_to_polyline_xz(cand_pos, &ideal_path);
                    if best_fallback.is_none_or(|(bd, _)| cand_d_sq > bd) {
                        best_fallback = Some((cand_d_sq, cand_pos));
                    }

                    // Test if this candidate immediately clears the corridor
                    apply_world_trs(eval_scene, EntityId(mid), cand_pos, world_rot, world_scale);
                    let _ = place_on_ground(
                        eval_scene,
                        PlaceOnGroundRequest {
                            entity_id: mid,
                            ray_start_height: None,
                            max_ray_distance: Some(25.0),
                            offset_y: 0.0,
                            align_to_normal: false,
                            ignore_entities: Vec::new(),
                        },
                    );
                    let cand_index = SceneSpatialIndex::build(eval_scene, 0.0);
                    let (cand_nav, cand_tri) = cand_index.build_navmesh(
                        req.min_clearance_radius,
                        req.agent_height,
                        req.agent_climb,
                        req.max_slope_deg,
                        &empty_set,
                        &empty_set,
                    );
                    if cand_d_sq >= (req.min_clearance_radius + half_xz).powi(2)
                        && verify_corridor(&cand_nav, &cand_tri, start, goal, &req).is_some()
                    {
                        let new_trans = eval_scene
                            .entities
                            .get(&EntityId(mid))
                            .map(|e| e.transform.translation)
                            .unwrap_or(prev_trans);
                        relocated.push(RelocatedEntityInfo {
                            entity_id: mid,
                            previous_translation: prev_trans,
                            new_translation: new_trans,
                        });
                        notes.push(format!("Relocated blocking entity {mid} out of corridor"));
                        moved = true;
                        break 'search;
                    }
                    // Restore before trying larger offset
                    apply_world_trs(eval_scene, EntityId(mid), world_pos, world_rot, world_scale);
                }
            }
            if !moved {
                if let Some((_, best_pos)) = best_fallback {
                    apply_world_trs(eval_scene, EntityId(mid), best_pos, world_rot, world_scale);
                    let _ = place_on_ground(
                        eval_scene,
                        PlaceOnGroundRequest {
                            entity_id: mid,
                            ray_start_height: None,
                            max_ray_distance: Some(25.0),
                            offset_y: 0.0,
                            align_to_normal: false,
                            ignore_entities: Vec::new(),
                        },
                    );
                    let new_trans = eval_scene
                        .entities
                        .get(&EntityId(mid))
                        .map(|e| e.transform.translation)
                        .unwrap_or(prev_trans);
                    relocated.push(RelocatedEntityInfo {
                        entity_id: mid,
                        previous_translation: prev_trans,
                        new_translation: new_trans,
                    });
                    notes.push(format!("Relocated blocking entity {mid} away from corridor"));
                } else {
                    notes.push(format!(
                        "Unable to find valid non-overlapping ground spot for entity {mid}"
                    ));
                }
            }
        }
    }

    let post_index = SceneSpatialIndex::build(eval_scene, 0.0);
    let (post_nav, post_tri) = post_index.build_navmesh(
        req.min_clearance_radius,
        req.agent_height,
        req.agent_climb,
        req.max_slope_deg,
        &empty_set,
        &empty_set,
    );

    if let Some(ref eval_s) = eval_owned {
        for r in &relocated {
            if let (Some(src), Some(dst)) = (
                eval_s.entities.get(&EntityId(r.entity_id)),
                scene.entities.get_mut(&EntityId(r.entity_id)),
            ) {
                dst.transform = src.transform;
            }
        }
        scene.propagate_transforms();
    }

    if let Some((wps, len)) = verify_corridor(&post_nav, &post_tri, start, goal, &req) {
        Ok(WalkableClearanceReport {
            clear: true,
            path_waypoints: wps.into_iter().map(|v| v.to_array()).collect(),
            path_length: len,
            navmesh_polys: post_nav.poly_count(),
            relocated_entities: relocated,
            blocking_entities: Vec::new(),
            notes,
        })
    } else {
        Ok(WalkableClearanceReport {
            clear: false,
            path_waypoints: Vec::new(),
            path_length: 0.0,
            navmesh_polys: post_nav.poly_count(),
            relocated_entities: relocated,
            blocking_entities,
            notes,
        })
    }
}

// ============================================================================
// Tool 5: frame_camera_on_actor
// ============================================================================

pub fn frame_camera_on_actor(
    scene: &mut UnifiedScene,
    req: FrameCameraRequest,
) -> Result<PlacementReport, String> {
    check_finite("frame_camera_on_actor.azimuth_deg", req.azimuth_deg)?;
    check_finite("frame_camera_on_actor.elevation_deg", req.elevation_deg)?;
    check_finite("frame_camera_on_actor.fill_ratio", req.fill_ratio)?;
    check_finite_opt("frame_camera_on_actor.fov_deg", req.fov_deg)?;

    scene.propagate_transforms();
    let tid = EntityId(req.target_entity_id);
    let target = scene
        .entities
        .get(&tid)
        .ok_or_else(|| format!("target_entity_id {} not found", req.target_entity_id))?
        .clone();
    let target_mat = Mat4::from_cols_array_2d(&target.world_matrix);
    let (wmin, wmax) = entity_world_bounds_or_unit(&target, target_mat);
    let center = 0.5 * (wmin + wmax);
    let radius = ((wmax - wmin).length() * 0.5).max(0.5);

    let cam_id_existing = req.camera_entity_id.map(EntityId).or(scene.active_camera);
    let (prev_trans, prev_rot, existing_fov) = cam_id_existing
        .and_then(|cid| scene.entities.get(&cid))
        .map(|c| {
            (
                c.transform.translation,
                c.transform.rotation,
                c.camera.as_ref().map(|d| d.fov_deg),
            )
        })
        .unwrap_or(([0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], None));

    let fov_deg = req.fov_deg.or(existing_fov).unwrap_or(55.0).clamp(15.0, 120.0);
    let fill = req.fill_ratio.clamp(0.15, 0.95);
    let half_fov = (fov_deg * 0.5).to_radians();
    let dist = (radius / (fill * half_fov.sin())).max(radius + 1.0);

    let mut exclude = HashSet::new();
    collect_descendants(scene, tid, &mut exclude);
    if let Some(cid) = cam_id_existing {
        collect_descendants(scene, cid, &mut exclude);
    }

    let index = SceneSpatialIndex::build(scene, 0.0);
    let (physics, _) = index.build_physics_world(&exclude, None, false);

    let az_offsets: &[f32] = if req.avoid_occlusion {
        &[0.0, 30.0, -30.0, 60.0, -60.0, 90.0, -90.0, 135.0, -135.0, 180.0]
    } else {
        &[0.0]
    };

    let elev_rad = req.elevation_deg.clamp(-80.0, 80.0).to_radians();
    let cos_el = elev_rad.cos();
    let sin_el = elev_rad.sin();

    let mut chosen_eye = None;
    let mut best_occluded: Option<(f32, Vec3)> = None;
    let mut notes = Vec::new();

    for &off in az_offsets {
        let az_rad = (req.azimuth_deg + off).to_radians();
        let dir = Vec3::new(az_rad.sin() * cos_el, sin_el, az_rad.cos() * cos_el).normalize();
        let candidate_eye = center + dir * dist;

        if req.avoid_occlusion {
            if let Some(hit) = physics.raycast_filtered(
                center.to_array(),
                dir.to_array(),
                dist + 0.15,
                0.05,
                true,
            ) {
                if best_occluded.is_none_or(|(bd, _)| hit.distance > bd) {
                    let pulled = center + dir * (hit.distance * 0.88).max(0.4);
                    best_occluded = Some((hit.distance, pulled));
                }
                continue;
            }
        }
        if off.abs() > 1e-3 {
            notes.push(format!(
                "Adjusted azimuth by {off:+.0} deg to avoid camera occlusion"
            ));
        }
        chosen_eye = Some(candidate_eye);
        break;
    }

    let eye = match chosen_eye {
        Some(e) => e,
        None => {
            let (_, pulled) = best_occluded.unwrap_or((dist, center + Vec3::Z * dist));
            notes.push("All candidate azimuths occluded; pulled camera inside occluder".to_string());
            pulled
        }
    };

    // RH Y-up -Z forward orientation looking from `eye` toward `center`
    let fwd = (center - eye).try_normalize().unwrap_or(Vec3::NEG_Z);
    let world_up = if fwd.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let right = fwd.cross(world_up).normalize_or_zero();
    let up = right.cross(fwd).normalize_or_zero();
    let rot = Quat::from_mat3(&Mat3::from_cols(right, up, -fwd)).normalize();

    let cam_eid = match cam_id_existing {
        Some(cid) if scene.entities.contains_key(&cid) => cid,
        _ => scene.spawn(format!("Camera_{}", target.name)),
    };

    apply_world_trs(scene, cam_eid, eye, rot, Vec3::ONE);
    if let Some(cam_ent) = scene.get_mut(cam_eid) {
        let mut def = cam_ent.camera.unwrap_or_default();
        def.fov_deg = fov_deg;
        if req.set_active {
            def.is_primary = true;
        }
        cam_ent.camera = Some(def);
    }
    if req.set_active {
        scene.active_camera = Some(cam_eid);
    }
    scene.propagate_transforms();

    let updated = scene
        .entities
        .get(&cam_eid)
        .ok_or_else(|| "camera entity missing after update".to_string())?;

    notes.push(format!(
        "Framed camera {} on target {} at distance {:.2}m",
        cam_eid.0, req.target_entity_id, (eye - center).length()
    ));

    Ok(PlacementReport {
        applied: true,
        entity_id: cam_eid.0,
        previous_translation: prev_trans,
        new_translation: updated.transform.translation,
        previous_rotation: prev_rot,
        new_rotation: updated.transform.rotation,
        support_entity_id: Some(req.target_entity_id),
        contact_point: Some(center.to_array()),
        contact_normal: Some(fwd.to_array()),
        clearance_ok: true,
        notes,
    })
}

// ============================================================================
// Tool 6: audit_overlaps
// ============================================================================

pub fn audit_overlaps(
    scene: &UnifiedScene,
    req: AuditOverlapsRequest,
) -> Result<OverlapAuditReport, String> {
    check_finite("audit_overlaps.tolerance", req.tolerance)?;
    let tol = req.tolerance.max(0.0);
    let index = SceneSpatialIndex::build(scene, tol);
    let filter_set: Option<HashSet<u64>> = req
        .entity_ids
        .as_ref()
        .map(|ids| ids.iter().copied().collect());

    let items: Vec<&EntityGeometry> = index
        .entities
        .values()
        .filter(|g| {
            if !req.check_triggers && g.is_trigger {
                return false;
            }
            filter_set
                .as_ref()
                .is_none_or(|set| set.contains(&g.id))
        })
        .collect();

    let mut overlaps = Vec::new();
    for i in 0..items.len() {
        for j in (i + 1)..items.len() {
            let a = items[i];
            let b = items[j];
            if req.ignore_parent_child
                && (a.parent == Some(b.id) || b.parent == Some(a.id))
            {
                continue;
            }
            if a.shrunk_max.x <= b.shrunk_min.x
                || b.shrunk_max.x <= a.shrunk_min.x
                || a.shrunk_max.y <= b.shrunk_min.y
                || b.shrunk_max.y <= a.shrunk_min.y
                || a.shrunk_max.z <= b.shrunk_min.z
                || b.shrunk_max.z <= a.shrunk_min.z
            {
                continue;
            }
            if !gjk_intersects(&a.shrunk_hull, &b.shrunk_hull) {
                continue;
            }

            let ox = (a.shrunk_max.x.min(b.shrunk_max.x) - a.shrunk_min.x.max(b.shrunk_min.x))
                .max(0.0);
            let oy = (a.shrunk_max.y.min(b.shrunk_max.y) - a.shrunk_min.y.max(b.shrunk_min.y))
                .max(0.0);
            let oz = (a.shrunk_max.z.min(b.shrunk_max.z) - a.shrunk_min.z.max(b.shrunk_min.z))
                .max(0.0);

            let (pen_depth, sep_dir) = if ox <= oy && ox <= oz {
                let sign = if a.shrunk_hull.center().x >= b.shrunk_hull.center().x {
                    1.0
                } else {
                    -1.0
                };
                (ox, Vec3::new(sign * ox, 0.0, 0.0))
            } else if oy <= oz {
                let sign = if a.shrunk_hull.center().y >= b.shrunk_hull.center().y {
                    1.0
                } else {
                    -1.0
                };
                (oy, Vec3::new(0.0, sign * oy, 0.0))
            } else {
                let sign = if a.shrunk_hull.center().z >= b.shrunk_hull.center().z {
                    1.0
                } else {
                    -1.0
                };
                (oz, Vec3::new(0.0, 0.0, sign * oz))
            };

            if pen_depth <= 1e-5 {
                continue;
            }

            let contact = 0.5
                * (a.shrunk_min.max(b.shrunk_min) + a.shrunk_max.min(b.shrunk_max));
            let severity = if pen_depth < 0.05 {
                "minor"
            } else if pen_depth < 0.25 {
                "major"
            } else {
                "critical"
            };

            overlaps.push(OverlapPairReport {
                entity_a: a.id,
                entity_b: b.id,
                name_a: a.name.clone(),
                name_b: b.name.clone(),
                penetration_depth: pen_depth,
                contact_point: contact.to_array(),
                severity: severity.to_string(),
                suggested_separation: sep_dir.to_array(),
            });
        }
    }

    Ok(OverlapAuditReport {
        ok: overlaps.is_empty(),
        checked_entities: items.len(),
        overlap_count: overlaps.len(),
        overlaps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_cell_size_enforces_erosion_ratio() {
        for r in [0.15_f32, 0.35, 0.45, 0.8, 1.2] {
            let cs = nav_cell_size(r);
            assert!(
                cs <= r * 0.45 + 1e-5,
                "cell_size {cs} must be <= 0.45 * {r}"
            );
        }
    }

    #[test]
    fn negative_scale_winding_and_trigger_ignore() {
        let mut scene = UnifiedScene::new("unit");
        // Mirrored floor (negative X scale -> negative determinant)
        let floor_id = scene.spawn("MirroredFloor");
        if let Some(f) = scene.get_mut(floor_id) {
            f.transform = Transform::from_trs(
                Vec3::new(0.0, -0.5, 0.0),
                Quat::IDENTITY,
                Vec3::new(-10.0, 1.0, 10.0),
            );
            f.mesh = Some(MeshRef::default());
            f.physics = Some(PhysicsComponentRef::default());
        }
        // Trigger volume above floor should be ignored by place_on_ground & audit_overlaps
        let trig_id = scene.spawn("TriggerZone");
        if let Some(t) = scene.get_mut(trig_id) {
            t.transform = Transform::from_trs(Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, Vec3::ONE);
            t.mesh = Some(MeshRef::default());
            t.physics = Some(PhysicsComponentRef {
                is_trigger: true,
                ..Default::default()
            });
        }
        let prop_id = scene.spawn("Prop");
        if let Some(p) = scene.get_mut(prop_id) {
            p.transform = Transform::from_trs(Vec3::new(0.0, 4.0, 0.0), Quat::IDENTITY, Vec3::ONE);
            p.mesh = Some(MeshRef::default());
            p.physics = Some(PhysicsComponentRef::default());
        }

        let rep = place_on_ground(
            &mut scene,
            PlaceOnGroundRequest {
                entity_id: prop_id.0,
                ray_start_height: None,
                max_ray_distance: None,
                offset_y: 0.0,
                align_to_normal: false,
                ignore_entities: Vec::new(),
            },
        )
        .expect("place on mirrored floor");
        assert_eq!(rep.support_entity_id, Some(floor_id.0));
        assert!((rep.new_translation[1] - 0.5).abs() < 0.02);
    }

    #[test]
    fn non_unit_scale_primitive_does_not_double_scale_bounds() {
        let mut scene = UnifiedScene::new("non_unit_scale");
        let floor_id = scene.spawn("Floor");
        if let Some(f) = scene.get_mut(floor_id) {
            f.transform = Transform::from_trs(
                Vec3::new(0.0, -0.5, 0.0),
                Quat::IDENTITY,
                Vec3::new(10.0, 1.0, 10.0),
            );
            f.mesh = Some(MeshRef {
                asset_path: "primitive:cube".to_string(),
                bounds_min: [-0.5, -0.5, -0.5],
                bounds_max: [0.5, 0.5, 0.5],
                ..Default::default()
            });
            f.physics = Some(PhysicsComponentRef {
                body_type: "Static".to_string(),
                half_extents: [5.0, 0.5, 5.0],
                ..Default::default()
            });
        }
        let ceil_id = scene.spawn("LowCeiling");
        if let Some(c) = scene.get_mut(ceil_id) {
            c.transform = Transform::from_trs(
                Vec3::new(0.0, 0.65, -2.0),
                Quat::IDENTITY,
                Vec3::new(6.0, 0.5, 2.0),
            );
            c.mesh = Some(MeshRef {
                asset_path: "primitive:cube".to_string(),
                bounds_min: [-0.5, -0.5, -0.5],
                bounds_max: [0.5, 0.5, 0.5],
                ..Default::default()
            });
            c.physics = Some(PhysicsComponentRef {
                body_type: "Static".to_string(),
                half_extents: [3.0, 0.25, 1.0],
                ..Default::default()
            });
        }
        scene.propagate_transforms();

        let idx = SceneSpatialIndex::build(&scene, 0.0);
        let floor_geom = idx.entities.get(&floor_id.0).unwrap();
        assert!((floor_geom.world_min - Vec3::new(-5.0, -1.0, -5.0)).length() < 1e-4);
        assert!((floor_geom.world_max - Vec3::new(5.0, 0.0, 5.0)).length() < 1e-4);

        let ceil_geom = idx.entities.get(&ceil_id.0).unwrap();
        assert!((ceil_geom.world_min - Vec3::new(-3.0, 0.40, -3.0)).length() < 1e-4);
        assert!((ceil_geom.world_max - Vec3::new(3.0, 0.90, -1.0)).length() < 1e-4);
    }
}
