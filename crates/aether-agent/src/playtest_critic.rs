//! PlaytestCritic — agent-native fail→repair plan + real physics/NavMesh playtest simulation.
//!
//! Preserves [`playtest_critic`] for legacy failure-recipe calls while providing
//! [`run_unified_playtest_critic`] backed by real `PhysicsWorld`, `TriMeshCollider`,
//! `CharacterController`, `NavMesh3D`, and [`audit_overlaps`].

use crate::ease::{measure_self_heal_rate, repair_plan};
use crate::hash::fnv_digest;
use crate::spatial::{audit_overlaps, AuditOverlapsRequest, SceneSpatialIndex};
use aether_core::world_doc::UnifiedScene;
use aether_core::{
    CharacterCollisionWorld, CharacterController, NavMesh3D, RecastConfig, TriMeshCollider,
};
use glam::Vec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;

/// Literature playtest→fix outer steps (Unity UTF / UE Gauntlet / Godot ad-hoc).
pub const PLAYTEST_LIT_STEPS: f64 = 6.0;

pub fn playtest_critic(failures: &[Value]) -> Value {
    let mut plans = Vec::new();
    let mut matched = 0u32;
    for f in failures {
        let msg = f
            .get("error")
            .or_else(|| f.get("message"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let p = repair_plan(msg);
        if p.matched {
            matched += 1;
        }
        plans.push(json!({
            "error": msg,
            "matched": p.matched,
            "kind": p.kind,
            "tip": p.tip,
            "steps": p.steps,
        }));
    }
    let rate = if failures.is_empty() {
        1.0
    } else {
        matched as f64 / failures.len() as f64
    };
    let digest = fnv_digest(&format!("playtest|{matched}|{}", failures.len()));
    let heal = measure_self_heal_rate();
    json!({
        "ok": true,
        "invention": "playtest_critic",
        "not": "unity_test_runner",
        "failures": failures.len(),
        "matched": matched,
        "repair_rate": rate,
        "self_heal_rate": heal,
        "outer_steps": 1.0,
        "lit_steps": PLAYTEST_LIT_STEPS,
        "margin_x": PLAYTEST_LIT_STEPS,
        "plans": plans,
        "critic_hash": digest,
        "one_shot": true,
    })
}

fn default_agent_radius() -> f32 {
    0.35
}

fn default_agent_height() -> f32 {
    1.8
}

fn default_step_height() -> f32 {
    0.45
}

fn default_max_slope() -> f32 {
    46.0
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaytestSeverity {
    Info,
    Warning,
    Error,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlaytestCriticRequest {
    #[serde(default, alias = "spawn")]
    pub spawn_point: Option<[f32; 3]>,
    #[serde(default)]
    pub goal_points: Vec<[f32; 3]>,
    #[serde(default = "default_agent_radius")]
    pub agent_radius: f32,
    #[serde(default = "default_agent_height")]
    pub agent_height: f32,
    #[serde(default = "default_step_height")]
    pub step_height: f32,
    #[serde(default = "default_max_slope", alias = "slope_deg")]
    pub max_slope_deg: f32,
    #[serde(default = "default_true")]
    pub check_crouch_clearance: bool,
    #[serde(default = "default_true")]
    pub check_overlaps: bool,
    #[serde(default)]
    pub fall_kill_y: Option<f32>,
}

impl Default for PlaytestCriticRequest {
    fn default() -> Self {
        Self {
            spawn_point: None,
            goal_points: Vec::new(),
            agent_radius: default_agent_radius(),
            agent_height: default_agent_height(),
            step_height: default_step_height(),
            max_slope_deg: default_max_slope(),
            check_crouch_clearance: true,
            check_overlaps: true,
            fall_kill_y: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlaytestCriticOptions {
    #[serde(default)]
    pub crouch_height: Option<f32>,
    #[serde(default)]
    pub goal_label: Option<String>,
    #[serde(default = "default_true")]
    pub check_navmesh: bool,
    #[serde(default = "default_true")]
    pub check_physics: bool,
}

impl Default for PlaytestCriticOptions {
    fn default() -> Self {
        Self {
            crouch_height: None,
            goal_label: None,
            check_navmesh: true,
            check_physics: true,
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct VisualIssueFlag {
    pub kind: String,
    pub severity: PlaytestSeverity,
    pub description: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct VlmInspectionSummary {
    pub provider_used: String,
    pub model_used: String,
    pub fallback_used: bool,
    pub fallback_reason: Option<String>,
    pub passed: bool,
    pub summary: String,
    pub visual_issues: Vec<VisualIssueFlag>,
}

/// Merge VLM visual critique findings into a [`PlaytestCriticReport`] and recompute `passed`/`score`.
#[allow(dead_code)]
pub fn merge_vlm_inspection_into_report(
    report: &mut PlaytestCriticReport,
    vlm: &VlmInspectionSummary,
) {
    for vi in &vlm.visual_issues {
        let code = format!(
            "VLM_{}",
            vi.kind
                .trim()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() {
                    c.to_ascii_uppercase()
                } else {
                    '_'
                })
                .collect::<String>()
        );
        report.issues.push(PlaytestIssue {
            code,
            severity: vi.severity,
            message: vi.description.clone(),
            affected_entities: Vec::new(),
            position: None,
        });
    }
    if !vlm.passed && vlm.visual_issues.is_empty() {
        report.issues.push(PlaytestIssue {
            code: "VLM_VISUAL_FAILURE".to_string(),
            severity: PlaytestSeverity::Error,
            message: vlm.summary.clone(),
            affected_entities: Vec::new(),
            position: None,
        });
    }
    report.passed = !report
        .issues
        .iter()
        .any(|i| matches!(i.severity, PlaytestSeverity::Error | PlaytestSeverity::Critical));
    let penalty: f64 = report
        .issues
        .iter()
        .map(|i| match i.severity {
            PlaytestSeverity::Critical => 0.35,
            PlaytestSeverity::Error => 0.25,
            PlaytestSeverity::Warning => 0.08,
            PlaytestSeverity::Info => 0.0,
        })
        .sum();
    report.score = (1.0 - penalty).clamp(0.0, 1.0);
    if !vlm.summary.trim().is_empty() {
        report.summary = format!("{} | VLM ({}): {}", report.summary, vlm.model_used, vlm.summary);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlaytestIssue {
    pub code: String,
    pub severity: PlaytestSeverity,
    pub message: String,
    pub affected_entities: Vec<u64>,
    pub position: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlaytestRepairStep {
    pub tool: String,
    pub args: Value,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlaytestCriticReport {
    pub passed: bool,
    pub score: f64,
    pub summary: String,
    pub navmesh_polys: usize,
    pub paths_checked: usize,
    pub paths_reachable: usize,
    pub traversal_steps: usize,
    pub max_slope_encountered_deg: f32,
    pub issues: Vec<PlaytestIssue>,
    pub repair_plan: Vec<PlaytestRepairStep>,
}

fn is_actor_or_marker(ent: &aether_core::world_doc::UnifiedEntity) -> bool {
    let n = ent.name.to_ascii_lowercase();
    let has_tag = |t: &str| ent.tags.contains(t);
    has_tag("player")
        || has_tag("spawn")
        || has_tag("goal")
        || has_tag("exit")
        || has_tag("actor")
        || has_tag("agent")
        || has_tag("npc")
        || has_tag("enemy")
        || n.contains("player")
        || n.contains("spawn")
        || n.contains("goal")
        || n.contains("exit")
        || ent.nav.as_ref().is_some_and(|nav| !nav.carves_navmesh)
}

fn is_player_or_spawn(ent: &aether_core::world_doc::UnifiedEntity) -> bool {
    let n = ent.name.to_ascii_lowercase();
    ent.tags.contains("player")
        || ent.tags.contains("spawn")
        || n.contains("player")
        || n.contains("spawn")
}

fn is_goal_entity(ent: &aether_core::world_doc::UnifiedEntity) -> bool {
    let n = ent.name.to_ascii_lowercase();
    ent.tags.contains("goal")
        || ent.tags.contains("exit")
        || ent.tags.contains("objective")
        || n.contains("goal")
        || n.contains("exit")
}

fn simulate_traversal(
    start: Vec3,
    waypoints: &[Vec3],
    trimesh: &TriMeshCollider,
    req: &PlaytestCriticRequest,
    crouch_height: f32,
    fall_kill_y: f32,
) -> (usize, f32, bool, bool, bool, Vec3, Option<Vec3>) {
    // Returns: (steps, max_slope_deg, fell_oob, blocked, used_crouch, final_pos, issue_pos)
    let half_h = (req.agent_height * 0.5).max(req.agent_radius + 0.05);
    let crouch_hh = (crouch_height * 0.5).max(req.agent_radius + 0.05);
    let mut ctrl = CharacterController::new(Vec3::new(
        start.x,
        start.y + half_h + 0.1,
        start.z,
    ));
    ctrl.radius = req.agent_radius.max(0.15);
    ctrl.half_height = half_h;
    ctrl.standing_half_height = half_h;
    ctrl.crouch_half_height = crouch_hh;
    ctrl.step_height = req.step_height.max(0.05);
    ctrl.max_slope_deg = req.max_slope_deg.clamp(5.0, 85.0);
    ctrl.floor_y_limit = None;

    let world = CharacterCollisionWorld {
        obstacles: &[],
        trimeshes: &[trimesh],
        hulls: &[],
        floor_y: None,
    };

    // Initial settle downward onto real scene geometry (no fake y=0 floor)
    let mut steps = 0usize;
    let mut max_slope_deg = 0.0f32;
    for _ in 0..8 {
        steps += 1;
        ctrl.move_and_slide_world(Vec3::new(0.0, -0.35, 0.0), 1.0 / 60.0, &world, Vec3::ZERO);
        if ctrl.grounded {
            break;
        }
        if ctrl.pos.y < fall_kill_y {
            return (steps, max_slope_deg, true, false, false, ctrl.pos, Some(ctrl.pos));
        }
    }
    if !ctrl.grounded {
        // Fall further to verify whether there is a floor or an infinite pit
        for _ in 0..20 {
            steps += 1;
            ctrl.move_and_slide_world(Vec3::new(0.0, -0.5, 0.0), 1.0 / 60.0, &world, Vec3::ZERO);
            if ctrl.grounded {
                break;
            }
            if ctrl.pos.y < fall_kill_y {
                return (steps, max_slope_deg, true, false, false, ctrl.pos, Some(ctrl.pos));
            }
        }
        if !ctrl.grounded {
            return (steps, max_slope_deg, true, false, false, ctrl.pos, Some(ctrl.pos));
        }
    }

    let mut used_crouch = false;
    let mut crouch_pos: Option<Vec3> = None;

    for &wp in waypoints {
        let mut stall_count = 0usize;
        for _ in 0..140 {
            let to_wp = Vec3::new(wp.x - ctrl.pos.x, 0.0, wp.z - ctrl.pos.z);
            let dist = to_wp.length();
            if dist <= (ctrl.radius * 0.75).max(0.25) {
                if ctrl.crouching {
                    let _ = ctrl.set_crouch(false, &world);
                }
                break;
            }
            steps += 1;
            let step_len = dist.min(ctrl.radius * 0.65).max(0.05);
            let dir = to_wp / dist;
            let desired = dir * step_len + Vec3::new(0.0, -0.25, 0.0);
            let moved = ctrl.move_and_slide_world(desired, 1.0 / 60.0, &world, Vec3::ZERO);

            if ctrl.pos.y < fall_kill_y {
                return (
                    steps,
                    max_slope_deg,
                    true,
                    false,
                    used_crouch,
                    ctrl.pos,
                    Some(ctrl.pos),
                );
            }
            if !ctrl.grounded {
                // Probe slightly downward to see if character stepped off a pit/edge
                let pre_y = ctrl.pos.y;
                ctrl.move_and_slide_world(Vec3::new(0.0, -0.5, 0.0), 1.0 / 60.0, &world, Vec3::ZERO);
                if !ctrl.grounded && (pre_y - ctrl.pos.y) > 0.45 {
                    for _ in 0..12 {
                        ctrl.move_and_slide_world(
                            Vec3::new(0.0, -0.5, 0.0),
                            1.0 / 60.0,
                            &world,
                            Vec3::ZERO,
                        );
                        if ctrl.grounded {
                            break;
                        }
                    }
                    if !ctrl.grounded || ctrl.pos.y < fall_kill_y {
                        return (
                            steps,
                            max_slope_deg,
                            true,
                            false,
                            used_crouch,
                            ctrl.pos,
                            Some(ctrl.pos),
                        );
                    }
                }
            }

            if ctrl.grounded {
                let slope = ctrl
                    .ground_normal
                    .y
                    .clamp(-1.0, 1.0)
                    .acos()
                    .to_degrees();
                max_slope_deg = max_slope_deg.max(slope);
            }

            let horiz_moved = Vec3::new(moved.x, 0.0, moved.z).length();
            if horiz_moved < step_len * 0.15 {
                stall_count += 1;
                if stall_count >= 2
                    && req.check_crouch_clearance
                    && !ctrl.crouching
                    && ctrl.set_crouch(true, &world)
                {
                    let crouch_try = ctrl.move_and_slide_world(
                        dir * step_len + Vec3::new(0.0, -0.1, 0.0),
                        1.0 / 60.0,
                        &world,
                        Vec3::ZERO,
                    );
                    if Vec3::new(crouch_try.x, 0.0, crouch_try.z).length() > step_len * 0.25 {
                        used_crouch = true;
                        crouch_pos = Some(ctrl.pos);
                        stall_count = 0;
                        continue;
                    } else {
                        let _ = ctrl.set_crouch(false, &world);
                    }
                }
                if stall_count >= 5 {
                    return (
                        steps,
                        max_slope_deg,
                        false,
                        true,
                        used_crouch,
                        ctrl.pos,
                        Some(ctrl.pos),
                    );
                }
            } else {
                stall_count = 0;
                if ctrl.crouching {
                    let _ = ctrl.set_crouch(false, &world);
                }
            }
        }
    }

    (
        steps,
        max_slope_deg,
        false,
        false,
        used_crouch,
        ctrl.pos,
        crouch_pos,
    )
}

fn validate_playtest_request(req: &PlaytestCriticRequest) -> Result<(), String> {
    if let Some(sp) = req.spawn_point {
        for (idx, &c) in sp.iter().enumerate() {
            if !c.is_finite() {
                return Err(format!("spawn_point[{idx}] must be finite (got {c})"));
            }
        }
    }
    for (gi, g) in req.goal_points.iter().enumerate() {
        for (idx, &c) in g.iter().enumerate() {
            if !c.is_finite() {
                return Err(format!("goal_points[{gi}][{idx}] must be finite (got {c})"));
            }
        }
    }
    for (name, val) in [
        ("agent_radius", req.agent_radius),
        ("agent_height", req.agent_height),
        ("step_height", req.step_height),
        ("max_slope_deg", req.max_slope_deg),
    ] {
        if !val.is_finite() {
            return Err(format!("{name} must be finite (got {val})"));
        }
    }
    if req.agent_radius <= 0.0 || req.agent_height <= 0.0 || req.step_height < 0.0 {
        return Err("agent_radius/agent_height must be > 0 and step_height >= 0".to_string());
    }
    if !(0.0..=89.9).contains(&req.max_slope_deg) {
        return Err(format!(
            "max_slope_deg must be in [0.0, 89.9] (got {})",
            req.max_slope_deg
        ));
    }
    if let Some(fky) = req.fall_kill_y {
        if !fky.is_finite() {
            return Err(format!("fall_kill_y must be finite (got {fky})"));
        }
    }
    Ok(())
}

/// Checks whether a floating overhead obstacle (e.g., low ceiling or lintel) restricts vertical
/// clearance below `required_height` along the direct horizontal corridor `[spawn, goal]`.
fn check_corridor_overhead_clearance(
    spawn: Vec3,
    goal: Vec3,
    req: &PlaytestCriticRequest,
    required_height: f32,
    physics: &aether_core::PhysicsWorld,
) -> Option<(f32, f32, Vec3)> {
    let horiz = Vec3::new(goal.x - spawn.x, 0.0, goal.z - spawn.z).length();
    if horiz < 0.1 || (spawn.y - goal.y).abs() > req.step_height.max(0.5) + 0.5 {
        return None;
    }
    let samples = ((horiz / 0.25).ceil() as usize).clamp(4, 64);
    let ref_y = spawn.y.max(goal.y) + 0.35;
    let min_floor_y = spawn.y.min(goal.y) - 1.5;

    for i in 0..=samples {
        let t = i as f32 / samples as f32;
        let x = spawn.x + (goal.x - spawn.x) * t;
        let z = spawn.z + (goal.z - spawn.z) * t;

        let mut floor_y: Option<f32> = None;
        let mut ceilings: Vec<f32> = Vec::new();

        for entry in physics.trimeshes() {
            let (bmin, bmax) = entry.bounds;
            if x < bmin.x - 0.01 || x > bmax.x + 0.01 || z < bmin.z - 0.01 || z > bmax.z + 0.01 {
                continue;
            }
            let top_hit = entry
                .collider
                .raycast(Vec3::new(x, bmax.y + 0.1, z), Vec3::NEG_Y, (bmax.y - bmin.y) + 0.25);
            let bot_hit = entry
                .collider
                .raycast(Vec3::new(x, bmin.y - 0.1, z), Vec3::Y, (bmax.y - bmin.y) + 0.25);
            if let Some(th) = top_hit {
                let top_y = th.point.y;
                if top_y <= ref_y && top_y >= min_floor_y {
                    floor_y = Some(floor_y.map_or(top_y, |prev| prev.max(top_y)));
                } else if let Some(bh) = bot_hit {
                    ceilings.push(bh.point.y);
                }
            }
        }

        if let Some(fy) = floor_y {
            for ceil_bot_y in ceilings {
                let clearance = ceil_bot_y - fy;
                if clearance > 0.02 && clearance < required_height - 1e-3 {
                    return Some((clearance, required_height, Vec3::new(x, fy, z)));
                }
            }
        }
    }
    None
}

pub fn run_unified_playtest_critic(
    scene: &UnifiedScene,
    req: PlaytestCriticRequest,
) -> PlaytestCriticReport {
    run_unified_playtest_critic_with_options(scene, req, PlaytestCriticOptions::default())
}

pub fn run_unified_playtest_critic_with_options(
    scene: &UnifiedScene,
    req: PlaytestCriticRequest,
    opts: PlaytestCriticOptions,
) -> PlaytestCriticReport {
    if let Err(err_msg) = validate_playtest_request(&req) {
        return PlaytestCriticReport {
            passed: false,
            score: 0.0,
            summary: format!("Playtest aborted: invalid non-finite input ({err_msg})"),
            navmesh_polys: 0,
            paths_checked: 0,
            paths_reachable: 0,
            traversal_steps: 0,
            max_slope_encountered_deg: 0.0,
            issues: vec![PlaytestIssue {
                code: "INVALID_INPUT".to_string(),
                severity: PlaytestSeverity::Critical,
                message: err_msg,
                affected_entities: Vec::new(),
                position: None,
            }],
            repair_plan: Vec::new(),
        };
    }
    if let Some(ch) = opts.crouch_height {
        if !ch.is_finite() || ch <= 0.0 {
            return PlaytestCriticReport {
                passed: false,
                score: 0.0,
                summary: format!("Playtest aborted: invalid crouch_height ({ch})"),
                navmesh_polys: 0,
                paths_checked: 0,
                paths_reachable: 0,
                traversal_steps: 0,
                max_slope_encountered_deg: 0.0,
                issues: vec![PlaytestIssue {
                    code: "INVALID_INPUT".to_string(),
                    severity: PlaytestSeverity::Critical,
                    message: format!("crouch_height must be finite and > 0 (got {ch})"),
                    affected_entities: Vec::new(),
                    position: None,
                }],
                repair_plan: Vec::new(),
            };
        }
    }
    let resolved_crouch_height = opts
        .crouch_height
        .unwrap_or_else(|| (req.agent_height * 0.58).max(req.agent_radius * 2.0 + 0.1));

    let index = SceneSpatialIndex::build(scene, 0.0);

    let mut actor_ids = HashSet::new();
    for (&eid, ent) in &scene.entities {
        if is_actor_or_marker(ent) {
            actor_ids.insert(eid.0);
        }
    }

    let (physics, _phys_map) = index.build_physics_world(&actor_ids, None, false);
    let (nav, trimesh) = index.build_navmesh(
        req.agent_radius,
        req.agent_height,
        req.step_height,
        req.max_slope_deg,
        &actor_ids,
        &HashSet::new(),
    );

    let mut scene_min_y = f32::INFINITY;
    for (&eid, geom) in &index.entities {
        if !actor_ids.contains(&eid) && !geom.is_trigger {
            scene_min_y = scene_min_y.min(geom.world_min.y);
        }
    }
    let fall_kill_y = req.fall_kill_y.unwrap_or_else(|| {
        if scene_min_y.is_finite() {
            scene_min_y - 3.0
        } else {
            -10.0
        }
    });

    let mut issues: Vec<PlaytestIssue> = Vec::new();
    let mut repair_plan_steps: Vec<PlaytestRepairStep> = Vec::new();
    let mut traversal_steps = 0usize;
    let mut max_slope_encountered_deg = 0.0f32;
    let mut paths_checked = 0usize;
    let mut paths_reachable = 0usize;

    let navmesh_polys = nav.poly_count();
    if navmesh_polys == 0 {
        issues.push(PlaytestIssue {
            code: "NO_WALKABLE_SURFACE".to_string(),
            severity: PlaytestSeverity::Critical,
            message: "NavMesh3D generated 0 walkable polygons from scene geometry".to_string(),
            affected_entities: Vec::new(),
            position: None,
        });
    }

    // Ground-check actors/dynamic entities against real PhysicsWorld
    let mut spawn_entity_id: Option<u64> = None;
    let mut resolved_spawn: Option<Vec3> = req.spawn_point.map(Vec3::from_array);
    let mut resolved_goals: Vec<Vec3> = req.goal_points.iter().copied().map(Vec3::from_array).collect();

    for (&eid, ent) in &scene.entities {
        if !ent.visible {
            continue;
        }
        let Some(geom) = index.entities.get(&eid.0) else {
            continue;
        };
        let is_dynamic = ent
            .physics
            .as_ref()
            .is_some_and(|p| p.body_type.eq_ignore_ascii_case("Dynamic"));
        let check_ground = is_player_or_spawn(ent) || is_dynamic || ent.nav.is_some();

        if is_player_or_spawn(ent) && spawn_entity_id.is_none() {
            spawn_entity_id = Some(eid.0);
            if resolved_spawn.is_none() {
                let c = 0.5 * (geom.world_min + geom.world_max);
                resolved_spawn = Some(Vec3::new(c.x, geom.world_min.y, c.z));
            }
        }
        if is_goal_entity(ent) && req.goal_points.is_empty() {
            let c = 0.5 * (geom.world_min + geom.world_max);
            resolved_goals.push(Vec3::new(c.x, geom.world_min.y, c.z));
        }
        if req.goal_points.is_empty() {
            if let Some(nav_ref) = &ent.nav {
                if let Some(t) = nav_ref.target {
                    resolved_goals.push(Vec3::from_array(t));
                }
            }
        }

        if check_ground {
            let c = 0.5 * (geom.world_min + geom.world_max);
            let origin = [c.x, geom.world_max.y + 0.25, c.z];
            let hit = physics.raycast_filtered(origin, [0.0, -1.0, 0.0], 50.0, 0.0, true);
            let ungrounded = match hit {
                Some(h) if h.normal[1] > 0.1 => (geom.world_min.y - h.point[1]).abs() > 0.25,
                _ => true,
            };
            if ungrounded {
                issues.push(PlaytestIssue {
                    code: "UNGROUNDED_ACTOR".to_string(),
                    severity: PlaytestSeverity::Error,
                    message: format!(
                        "Entity '{}' ({}) is floating or lacks solid ground support underneath",
                        ent.name, eid.0
                    ),
                    affected_entities: vec![eid.0],
                    position: Some([c.x, geom.world_min.y, c.z]),
                });
                repair_plan_steps.push(PlaytestRepairStep {
                    tool: "place_on_ground".to_string(),
                    args: json!({ "entity_id": eid.0 }),
                    rationale: format!("Ground '{}' onto supporting geometry", ent.name),
                });
            }
        }
    }

    let search_extents = Vec3::new(
        req.agent_radius.max(0.5) * 3.0,
        req.agent_height.max(1.0) * 1.5,
        req.agent_radius.max(0.5) * 3.0,
    );

    if let Some(spawn) = resolved_spawn {
        if navmesh_polys > 0 && nav.nearest_poly(spawn, search_extents).is_none() {
            issues.push(PlaytestIssue {
                code: "SPAWN_OFF_NAVMESH".to_string(),
                severity: PlaytestSeverity::Error,
                message: format!(
                    "Spawn position ({:.2}, {:.2}, {:.2}) is not on any walkable NavMesh3D polygon",
                    spawn.x, spawn.y, spawn.z
                ),
                affected_entities: spawn_entity_id.into_iter().collect(),
                position: Some(spawn.to_array()),
            });
        }

        for &goal in &resolved_goals {
            paths_checked += 1;
            let required_clear_h = if req.check_crouch_clearance {
                resolved_crouch_height
            } else {
                req.agent_height
            };
            if let Some((clearance, req_h, issue_pos)) = check_corridor_overhead_clearance(
                spawn,
                goal,
                &req,
                required_clear_h,
                &physics,
            ) {
                issues.push(PlaytestIssue {
                    code: "LOW_CEILING_BLOCKED".to_string(),
                    severity: PlaytestSeverity::Critical,
                    message: format!(
                        "Overhead ceiling blocks corridor with {:.2}m clearance (< required {:.2}m)",
                        clearance, req_h
                    ),
                    affected_entities: spawn_entity_id.into_iter().collect(),
                    position: Some(issue_pos.to_array()),
                });
                issues.push(PlaytestIssue {
                    code: "UNREACHABLE_GOAL".to_string(),
                    severity: PlaytestSeverity::Critical,
                    message: format!(
                        "Goal ({:.2},{:.2},{:.2}) unreachable from ({:.2},{:.2},{:.2}) due to low ceiling clearance ({:.2}m < {:.2}m)",
                        goal.x, goal.y, goal.z, spawn.x, spawn.y, spawn.z, clearance, req_h
                    ),
                    affected_entities: spawn_entity_id.into_iter().collect(),
                    position: Some(goal.to_array()),
                });
                repair_plan_steps.push(PlaytestRepairStep {
                    tool: "keep_walkable_clearance".to_string(),
                    args: json!({
                        "start": spawn.to_array(),
                        "goal": goal.to_array(),
                        "min_clearance_radius": req.agent_radius,
                    }),
                    rationale: "Raise or relocate low ceiling blocking corridor clearance"
                        .to_string(),
                });
                continue;
            }
            let found_path = nav.find_path(spawn, goal, search_extents);

            if let Some(path) = found_path {
                paths_reachable += 1;
                let (steps, max_slope, fell_oob, blocked, used_crouch, _final_pos, issue_pos) =
                    simulate_traversal(
                        spawn,
                        &path.waypoints,
                        &trimesh,
                        &req,
                        resolved_crouch_height,
                        fall_kill_y,
                    );
                traversal_steps += steps;
                max_slope_encountered_deg = max_slope_encountered_deg.max(max_slope);

                if fell_oob {
                    issues.push(PlaytestIssue {
                        code: "FALL_OOB".to_string(),
                        severity: PlaytestSeverity::Critical,
                        message: "Character fell out of bounds or into an unguarded pit during traversal"
                            .to_string(),
                        affected_entities: spawn_entity_id.into_iter().collect(),
                        position: issue_pos.map(|p| p.to_array()),
                    });
                }
                if used_crouch {
                    issues.push(PlaytestIssue {
                        code: "LOW_HEADROOM_CROUCH_REQUIRED".to_string(),
                        severity: PlaytestSeverity::Warning,
                        message: "Corridor ceiling forces character to crouch below standing height"
                            .to_string(),
                        affected_entities: spawn_entity_id.into_iter().collect(),
                        position: issue_pos.map(|p| p.to_array()),
                    });
                }
                if blocked {
                    issues.push(PlaytestIssue {
                        code: "CHARACTER_BLOCKED".to_string(),
                        severity: PlaytestSeverity::Error,
                        message: "CharacterController capsule became blocked while traversing NavMesh path"
                            .to_string(),
                        affected_entities: spawn_entity_id.into_iter().collect(),
                        position: issue_pos.map(|p| p.to_array()),
                    });
                    repair_plan_steps.push(PlaytestRepairStep {
                        tool: "keep_walkable_clearance".to_string(),
                        args: json!({
                            "start": spawn.to_array(),
                            "goal": goal.to_array(),
                            "min_clearance_radius": req.agent_radius,
                        }),
                        rationale: "Clear obstacles blocking capsule traversal along path".to_string(),
                    });
                }
                if max_slope > req.max_slope_deg + 0.5 {
                    issues.push(PlaytestIssue {
                        code: "STEEP_SLOPE".to_string(),
                        severity: PlaytestSeverity::Warning,
                        message: format!(
                            "Traversal encountered slope {:.1} deg exceeding limit {:.1} deg",
                            max_slope, req.max_slope_deg
                        ),
                        affected_entities: Vec::new(),
                        position: Some(spawn.to_array()),
                    });
                }
            } else {
                // Standing NavMesh path failed — check whether crouching fits (low headroom tunnel)
                let crouch_height = resolved_crouch_height.max(req.agent_radius * 2.0 + 0.05);
                let (crouch_nav, _) = if req.check_crouch_clearance {
                    index.build_navmesh(
                        req.agent_radius,
                        crouch_height,
                        req.step_height,
                        req.max_slope_deg,
                        &actor_ids,
                        &HashSet::new(),
                    )
                } else {
                    (
                        NavMesh3D::build(RecastConfig::default(), &[]),
                        TriMeshCollider::new(Vec::new()),
                    )
                };

                let crouch_path = if req.check_crouch_clearance {
                    crouch_nav.find_path(spawn, goal, search_extents)
                } else {
                    None
                };

                if let Some(cpath) = crouch_path {
                    let (steps, max_slope, fell_oob, blocked, used_crouch, _fp, ipos) =
                        simulate_traversal(
                            spawn,
                            &cpath.waypoints,
                            &trimesh,
                            &req,
                            resolved_crouch_height,
                            fall_kill_y,
                        );
                    traversal_steps += steps;
                    max_slope_encountered_deg = max_slope_encountered_deg.max(max_slope);
                    if !fell_oob && !blocked && used_crouch {
                        paths_reachable += 1;
                        issues.push(PlaytestIssue {
                            code: "LOW_HEADROOM_CROUCH_REQUIRED".to_string(),
                            severity: PlaytestSeverity::Warning,
                            message: format!(
                                "Path from ({:.2},{:.2},{:.2}) to ({:.2},{:.2},{:.2}) has low ceiling requiring crouch",
                                spawn.x, spawn.y, spawn.z, goal.x, goal.y, goal.z
                            ),
                            affected_entities: spawn_entity_id.into_iter().collect(),
                            position: ipos.map(|p| p.to_array()),
                        });
                    } else {
                        issues.push(PlaytestIssue {
                            code: "UNREACHABLE_GOAL".to_string(),
                            severity: PlaytestSeverity::Critical,
                            message: format!(
                                "No walkable NavMesh3D path from ({:.2},{:.2},{:.2}) to ({:.2},{:.2},{:.2})",
                                spawn.x, spawn.y, spawn.z, goal.x, goal.y, goal.z
                            ),
                            affected_entities: spawn_entity_id.into_iter().collect(),
                            position: Some(goal.to_array()),
                        });
                        repair_plan_steps.push(PlaytestRepairStep {
                            tool: "keep_walkable_clearance".to_string(),
                            args: json!({
                                "start": spawn.to_array(),
                                "goal": goal.to_array(),
                                "min_clearance_radius": req.agent_radius,
                            }),
                            rationale: "Relocate obstacles blocking NavMesh path to goal".to_string(),
                        });
                    }
                } else {
                    // Direct walk probe to distinguish pit fall vs blocked corridor
                    let (steps, max_slope, fell_oob, _blocked, _uc, _fp, ipos) =
                        simulate_traversal(
                            spawn,
                            &[goal],
                            &trimesh,
                            &req,
                            resolved_crouch_height,
                            fall_kill_y,
                        );
                    traversal_steps += steps;
                    max_slope_encountered_deg = max_slope_encountered_deg.max(max_slope);
                    if fell_oob {
                        issues.push(PlaytestIssue {
                            code: "FALL_OOB".to_string(),
                            severity: PlaytestSeverity::Critical,
                            message: "Character fell out of bounds or off missing floor geometry"
                                .to_string(),
                            affected_entities: spawn_entity_id.into_iter().collect(),
                            position: ipos.map(|p| p.to_array()),
                        });
                    }
                    issues.push(PlaytestIssue {
                        code: "UNREACHABLE_GOAL".to_string(),
                        severity: PlaytestSeverity::Critical,
                        message: format!(
                            "No walkable NavMesh3D path from ({:.2},{:.2},{:.2}) to ({:.2},{:.2},{:.2})",
                            spawn.x, spawn.y, spawn.z, goal.x, goal.y, goal.z
                        ),
                        affected_entities: spawn_entity_id.into_iter().collect(),
                        position: Some(goal.to_array()),
                    });
                    repair_plan_steps.push(PlaytestRepairStep {
                        tool: "keep_walkable_clearance".to_string(),
                        args: json!({
                            "start": spawn.to_array(),
                            "goal": goal.to_array(),
                            "min_clearance_radius": req.agent_radius,
                        }),
                        rationale: "Relocate obstacles blocking NavMesh path to goal".to_string(),
                    });
                }
            }
        }
    }

    if req.check_overlaps {
        if let Ok(audit) = audit_overlaps(
            scene,
            AuditOverlapsRequest {
                entity_ids: None,
                ignore_parent_child: true,
                tolerance: 0.005,
                check_triggers: false,
            },
        ) {
            for ov in audit.overlaps {
                let sev = if ov.severity == "minor" {
                    PlaytestSeverity::Warning
                } else {
                    PlaytestSeverity::Error
                };
                issues.push(PlaytestIssue {
                    code: "ENTITY_OVERLAP".to_string(),
                    severity: sev,
                    message: format!(
                        "Overlapping colliders '{}' ({}) and '{}' ({}) depth={:.3}m",
                        ov.name_a, ov.entity_a, ov.name_b, ov.entity_b, ov.penetration_depth
                    ),
                    affected_entities: vec![ov.entity_a, ov.entity_b],
                    position: Some(ov.contact_point),
                });
                repair_plan_steps.push(PlaytestRepairStep {
                    tool: "audit_overlaps".to_string(),
                    args: json!({ "entity_ids": [ov.entity_a, ov.entity_b] }),
                    rationale: format!("Separate overlapping entities {} and {}", ov.entity_a, ov.entity_b),
                });
            }
        }
    }

    let passed = !issues
        .iter()
        .any(|i| matches!(i.severity, PlaytestSeverity::Error | PlaytestSeverity::Critical));
    let penalty: f64 = issues
        .iter()
        .map(|i| match i.severity {
            PlaytestSeverity::Critical => 0.35,
            PlaytestSeverity::Error => 0.25,
            PlaytestSeverity::Warning => 0.08,
            PlaytestSeverity::Info => 0.0,
        })
        .sum();
    let score = (1.0 - penalty).clamp(0.0, 1.0);
    let summary = if passed {
        format!(
            "Playtest passed ({}/{} paths reachable, {} NavMesh polys, {} steps)",
            paths_reachable, paths_checked, navmesh_polys, traversal_steps
        )
    } else {
        format!(
            "Playtest failed with {} issue(s) ({}/{} paths reachable)",
            issues.len(),
            paths_reachable,
            paths_checked
        )
    };

    PlaytestCriticReport {
        passed,
        score,
        summary,
        navmesh_polys,
        paths_checked,
        paths_reachable,
        traversal_steps,
        max_slope_encountered_deg,
        issues,
        repair_plan: repair_plan_steps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn critic_matches_fixture() {
        let out = playtest_critic(&[json!({"error":"entity 99 not found"})]);
        assert_eq!(out["ok"], true);
        assert_eq!(out["matched"], 1);
        assert_eq!(out["outer_steps"], 1.0);
    }

    #[test]
    fn empty_scene_reports_no_walkable_surface() {
        let scene = UnifiedScene::new("empty");
        let rep = run_unified_playtest_critic(&scene, PlaytestCriticRequest::default());
        assert!(!rep.passed);
        assert_eq!(rep.navmesh_polys, 0);
        assert!(rep.issues.iter().any(|i| i.code == "NO_WALKABLE_SURFACE"));
    }

    #[test]
    fn stairs_traversal_passes_unified_critic() {
        use aether_core::world_doc::{MeshRef, PhysicsComponentRef, Transform};
        use glam::Quat;

        let mut scene = UnifiedScene::new("stairs");
        // Lower platform: x in [-4, 0], top y = 0.0
        let low = scene.spawn("LowerFloor");
        if let Some(e) = scene.get_mut(low) {
            e.transform = Transform::from_trs(Vec3::new(-2.0, -0.25, 0.0), Quat::IDENTITY, Vec3::ONE);
            e.mesh = Some(MeshRef {
                bounds_min: [-2.0, -0.25, -2.0],
                bounds_max: [2.0, 0.25, 2.0],
                ..Default::default()
            });
            e.physics = Some(PhysicsComponentRef {
                half_extents: [2.0, 0.25, 2.0],
                ..Default::default()
            });
        }
        // Step 1: x in [0, 1.5], top y = 0.30
        let s1 = scene.spawn("Step1");
        if let Some(e) = scene.get_mut(s1) {
            e.transform = Transform::from_trs(Vec3::new(0.75, 0.05, 0.0), Quat::IDENTITY, Vec3::ONE);
            e.mesh = Some(MeshRef {
                bounds_min: [-0.75, -0.25, -2.0],
                bounds_max: [0.75, 0.25, 2.0],
                ..Default::default()
            });
            e.physics = Some(PhysicsComponentRef {
                half_extents: [0.75, 0.25, 2.0],
                ..Default::default()
            });
        }
        // Upper platform: x in [1.5, 5.5], top y = 0.60
        let high = scene.spawn("UpperFloor");
        if let Some(e) = scene.get_mut(high) {
            e.transform = Transform::from_trs(Vec3::new(3.5, 0.35, 0.0), Quat::IDENTITY, Vec3::ONE);
            e.mesh = Some(MeshRef {
                bounds_min: [-2.0, -0.25, -2.0],
                bounds_max: [2.0, 0.25, 2.0],
                ..Default::default()
            });
            e.physics = Some(PhysicsComponentRef {
                half_extents: [2.0, 0.25, 2.0],
                ..Default::default()
            });
        }
        scene.propagate_transforms();

        let rep = run_unified_playtest_critic(
            &scene,
            PlaytestCriticRequest {
                spawn_point: Some([-2.5, 0.0, 0.0]),
                goal_points: vec![[4.0, 0.6, 0.0]],
                ..Default::default()
            },
        );
        assert!(rep.passed, "stairs level should pass: {:?}", rep.issues);
        assert_eq!(rep.paths_reachable, 1);
    }

    #[test]
    fn crouch_height_option_blocks_low_ceiling_and_rejects_non_finite() {
        use aether_core::world_doc::{MeshRef, PhysicsComponentRef, Transform};
        use glam::Quat;

        let mut scene = UnifiedScene::new("low_ceiling");
        let floor = scene.spawn("Floor");
        if let Some(e) = scene.get_mut(floor) {
            e.transform = Transform::from_trs(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY, Vec3::ONE);
            e.mesh = Some(MeshRef {
                bounds_min: [-5.0, -0.5, -5.0],
                bounds_max: [5.0, 0.5, 5.0],
                ..Default::default()
            });
            e.physics = Some(PhysicsComponentRef {
                half_extents: [5.0, 0.5, 5.0],
                ..Default::default()
            });
        }
        // Very low full-width overhang (0.4m clearance above floor y=0.0) blocks crouch_height = 1.1
        let ceil = scene.spawn("LowCeiling");
        if let Some(e) = scene.get_mut(ceil) {
            e.transform = Transform::from_trs(Vec3::new(0.0, 0.65, -2.0), Quat::IDENTITY, Vec3::ONE);
            e.mesh = Some(MeshRef {
                bounds_min: [-5.5, -0.25, -1.0],
                bounds_max: [5.5, 0.25, 1.0],
                ..Default::default()
            });
            e.physics = Some(PhysicsComponentRef {
                half_extents: [5.5, 0.25, 1.0],
                ..Default::default()
            });
        }
        scene.propagate_transforms();

        let rep = run_unified_playtest_critic_with_options(
            &scene,
            PlaytestCriticRequest {
                spawn_point: Some([0.0, 0.0, 0.0]),
                goal_points: vec![[0.0, 0.0, -4.0]],
                ..Default::default()
            },
            PlaytestCriticOptions {
                crouch_height: Some(1.1),
                ..Default::default()
            },
        );
        assert!(
            !rep.passed,
            "low 0.4m overhang must block crouch_height=1.1 (got {:?})",
            rep
        );
        assert!(rep.issues.iter().any(|i| i.code == "UNREACHABLE_GOAL"));

        let bad = run_unified_playtest_critic_with_options(
            &scene,
            PlaytestCriticRequest::default(),
            PlaytestCriticOptions {
                crouch_height: Some(f32::NAN),
                ..Default::default()
            },
        );
        assert!(!bad.passed);
        assert!(bad.issues.iter().any(|i| i.code == "INVALID_INPUT"));
    }

    #[test]
    fn merge_vlm_inspection_appends_visual_issues_and_updates_pass_state() {
        let mut rep = PlaytestCriticReport {
            passed: true,
            score: 1.0,
            summary: "Playtest passed".to_string(),
            navmesh_polys: 4,
            paths_checked: 1,
            paths_reachable: 1,
            traversal_steps: 10,
            max_slope_encountered_deg: 0.0,
            issues: Vec::new(),
            repair_plan: Vec::new(),
        };
        let vlm = VlmInspectionSummary {
            provider_used: "local_ollama".to_string(),
            model_used: "qwen2.5vl:7b".to_string(),
            fallback_used: false,
            fallback_reason: None,
            passed: false,
            summary: "HUD overlaps minimap".to_string(),
            visual_issues: vec![VisualIssueFlag {
                kind: "hud_overlap".to_string(),
                severity: PlaytestSeverity::Error,
                description: "Top-right HUD overlaps quest tracker".to_string(),
            }],
        };
        merge_vlm_inspection_into_report(&mut rep, &vlm);
        assert!(!rep.passed);
        assert!(rep.score < 1.0);
        assert!(rep.issues.iter().any(|i| i.code == "VLM_HUD_OVERLAP"));
        assert!(rep.summary.contains("qwen2.5vl:7b"));
    }

    #[test]
    fn narrow_low_ceiling_overhang_blocks_direct_corridor_t2_p15_05() {
        use aether_core::world_doc::{MeshRef, PhysicsComponentRef, Transform};
        use glam::Quat;

        let mut scene = UnifiedScene::new("t2_p15_05");
        let floor = scene.spawn("Floor");
        if let Some(e) = scene.get_mut(floor) {
            e.transform = Transform::from_trs(
                Vec3::new(0.0, -0.5, 0.0),
                Quat::IDENTITY,
                Vec3::new(10.0, 1.0, 10.0),
            );
            e.mesh = Some(MeshRef {
                asset_path: "primitive:cube".to_string(),
                bounds_min: [-0.5, -0.5, -0.5],
                bounds_max: [0.5, 0.5, 0.5],
                ..Default::default()
            });
            e.physics = Some(PhysicsComponentRef {
                body_type: "Static".to_string(),
                half_extents: [5.0, 0.5, 5.0],
                ..Default::default()
            });
        }
        // Exact T2_P15_05 LowCeiling: pos=[0, 0.65, -2], scale=[6, 0.5, 2]
        let ceil = scene.spawn("LowCeiling");
        if let Some(e) = scene.get_mut(ceil) {
            e.transform = Transform::from_trs(
                Vec3::new(0.0, 0.65, -2.0),
                Quat::IDENTITY,
                Vec3::new(6.0, 0.5, 2.0),
            );
            e.mesh = Some(MeshRef {
                asset_path: "primitive:cube".to_string(),
                bounds_min: [-0.5, -0.5, -0.5],
                bounds_max: [0.5, 0.5, 0.5],
                ..Default::default()
            });
            e.physics = Some(PhysicsComponentRef {
                body_type: "Static".to_string(),
                half_extents: [3.0, 0.25, 1.0],
                ..Default::default()
            });
        }
        scene.propagate_transforms();

        let rep = run_unified_playtest_critic_with_options(
            &scene,
            PlaytestCriticRequest {
                spawn_point: Some([0.0, 0.5, 0.0]),
                goal_points: vec![[0.0, 0.5, -4.0]],
                ..Default::default()
            },
            PlaytestCriticOptions {
                crouch_height: Some(1.1),
                check_navmesh: true,
                check_physics: true,
                ..Default::default()
            },
        );
        assert!(!rep.passed, "LowCeiling 0.40m clearance must fail crouch_height=1.1");
        assert_eq!(rep.paths_reachable, 0);
        assert!(rep.issues.iter().any(|i| i.code == "LOW_CEILING_BLOCKED"));
    }

    #[test]
    fn slope_deg_alias_deserializes_and_validates() {
        let req: PlaytestCriticRequest = serde_json::from_value(json!({
            "slope_deg": 35.0,
            "step_height": 0.35,
            "spawn": [0.0, 0.5, 0.0]
        }))
        .unwrap();
        assert_eq!(req.max_slope_deg, 35.0);
        assert_eq!(req.step_height, 0.35);
        assert_eq!(req.spawn_point, Some([0.0, 0.5, 0.0]));
    }
}
