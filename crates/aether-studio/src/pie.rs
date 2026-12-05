use crate::input_bridge::GamepadSnapshot;
use crate::subsystems::{EditorSubsystem, PieCommand, StudioTab, SubsystemContext};
use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::audio::{synth_sfx, AudioEngine, AudioListener, AudioSource, SfxPreset};
use aether_core::audio_device::{
    AudioBackendKind, AudioDeviceConfig, AudioOutputDevice, AudioRenderStats,
};
use aether_core::nav::recast3d::{DynamicObstacle3D, NavMesh3D, PathFollower3D, RecastConfig};
use aether_core::physics::{BodyType, Collider, PhysicsWorld, RigidBody};
use aether_core::physics_ext::{
    CharacterCollisionWorld, CharacterController, CharacterStance, ObstacleAabb, TriMeshCollider,
};
use aether_core::scene::{LogicAction, LogicContext, LogicTrigger};
use aether_core::scripting::{CompiledScript, LogicContextHost};
use aether_core::world_doc::{EntityId, UnifiedEntity, UnifiedScene};
use aether_host::HostCore;
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::any::Any;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Live Play-In-Editor simulation telemetry displayed in the viewport HUD and verified by tests.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PieTelemetry {
    pub player_pos: [f32; 3],
    pub grounded: bool,
    pub stance: String,
    pub physics_bodies: usize,
    pub physics_contacts: usize,
    pub navmesh_polys: usize,
    pub nav_agents_active: usize,
    pub audio_backend: String,
    pub audio_frames_rendered: u64,
    pub audio_sources: usize,
    pub script_actions_executed: usize,
    pub script_events: Vec<String>,
    pub gamepad_connected: bool,
    pub gamepad_index: u32,
}

#[derive(Clone, Debug)]
pub struct PieScriptInstance {
    pub entity_id: Option<EntityId>,
    pub compiled: CompiledScript,
}

/// Play-In-Editor runtime subsystem (`M4.2-F5`) wired to `PhysicsWorld`, `CharacterController`,
/// `NavMesh3D`, `AudioEngine`/`AudioOutputDevice`, and `ScriptVm`.
pub struct PieSubsystem {
    pub physics: PhysicsWorld,
    pub obstacles: Vec<ObstacleAabb>,
    pub trimeshes: Vec<TriMeshCollider>,
    pub floor_y: Option<f32>,
    pub controller: CharacterController,
    pub player_entity: Option<EntityId>,
    pub body_to_entity: Vec<(u32, EntityId)>,
    pub navmesh: Option<NavMesh3D>,
    pub path_follower: PathFollower3D,
    pub nav_agents: Vec<(EntityId, i32, f32)>,
    pub audio_engine: Arc<Mutex<AudioEngine>>,
    pub audio_device: Option<AudioOutputDevice>,
    pub scripts: Vec<PieScriptInstance>,
    pub telemetry: PieTelemetry,
    pub vertical_vel: f32,
    pub player_yaw: f32,
    pub step_once_requested: bool,
}

impl Default for PieSubsystem {
    fn default() -> Self {
        Self::new()
    }
}

/// What the editor hands to whatever runs the game while playing in the editor.
pub struct PlayStart<'a> {
    pub scene: &'a UnifiedScene,
    /// No window or audio device is available.
    pub headless: bool,
    pub blueprint_source: &'a str,
}

/// The whole of what entering and leaving play mode asks of a runtime. Another runtime replaces
/// [`PieSubsystem`] by implementing this (and advancing itself from its own subsystem hook) and
/// changing `StudioApp::play_session`. The editor snapshots and restores the scene itself.
pub trait PlaySession {
    fn begin(&mut self, start: PlayStart<'_>);
    /// Advance exactly one tick on the next frame, while paused.
    fn step_once(&mut self);
    fn end(&mut self);
}

/// Everything a running tick may write to the world it plays in. A runtime with its own world
/// implements its own; the preview runtime writes to the editor's scene through
/// [`HostPlayWorld`], which the editor snapshots and restores.
pub trait PlayWorld {
    fn translation(&self, id: EntityId) -> Option<[f32; 3]>;
    /// Does nothing if the entity does not exist.
    fn set_translation(&mut self, id: EntityId, translation: [f32; 3]);
    /// Called once after a tick's writes.
    fn finish_tick(&mut self);
}

pub struct HostPlayWorld<'a>(pub &'a mut HostCore);

impl PlayWorld for HostPlayWorld<'_> {
    fn translation(&self, id: EntityId) -> Option<[f32; 3]> {
        self.0.unified().scene.get(id).map(|e| e.transform.translation)
    }

    fn set_translation(&mut self, id: EntityId, translation: [f32; 3]) {
        if let Some(e) = self.0.unified_mut().scene.get_mut(id) {
            e.transform.translation = translation;
        }
    }

    fn finish_tick(&mut self) {
        self.0.unified_mut().scene.propagate_transforms();
    }
}

impl PlaySession for PieSubsystem {
    fn begin(&mut self, start: PlayStart<'_>) {
        self.start_runtime(start.scene, start.headless, Some(start.blueprint_source));
    }

    fn step_once(&mut self) {
        self.step_once_requested = true;
    }

    fn end(&mut self) {
        self.stop_runtime();
    }
}

impl PieSubsystem {
    pub fn new() -> Self {
        Self {
            physics: PhysicsWorld::new([0.0, -9.81, 0.0]),
            obstacles: Vec::new(),
            trimeshes: Vec::new(),
            floor_y: None,
            controller: CharacterController::new(Vec3::new(0.0, 1.0, 0.0)),
            player_entity: None,
            body_to_entity: Vec::new(),
            navmesh: None,
            path_follower: PathFollower3D::new(),
            nav_agents: Vec::new(),
            audio_engine: Arc::new(Mutex::new(AudioEngine::new(48_000))),
            audio_device: None,
            scripts: Vec::new(),
            telemetry: PieTelemetry::default(),
            vertical_vel: 0.0,
            player_yaw: 0.0,
            step_once_requested: false,
        }
    }

    pub fn start_runtime(
        &mut self,
        scene: &UnifiedScene,
        headless: bool,
        active_blueprint_source: Option<&str>,
    ) {
        self.stop_runtime();

        self.physics = PhysicsWorld::new([0.0, -9.81, 0.0]);
        self.obstacles.clear();
        self.trimeshes.clear();
        self.body_to_entity.clear();
        self.nav_agents.clear();
        self.path_follower.clear();
        self.scripts.clear();
        self.vertical_vel = 0.0;
        self.player_yaw = 0.0;

        let mut walkable_tris: Vec<[Vec3; 3]> = Vec::new();
        let mut detected_floor_y: Option<f32> = None;
        let mut chosen_player: Option<EntityId> = None;
        let mut next_body_id = 1u32;

        // Clear and re-seed audio engine
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.clear();
        }
        let mut next_audio_id = 1u32;

        let mut sorted_ids: Vec<EntityId> = scene.entities.keys().copied().collect();
        sorted_ids.sort_by_key(|e| e.0);

        for eid in sorted_ids {
            let Some(ent) = scene.entities.get(&eid) else {
                continue;
            };
            if ent.parent.is_none() && ent.mesh.is_none() && ent.name == "Root" {
                continue;
            }

            let lower = ent.name.to_ascii_lowercase();
            let is_player_named =
                lower.contains("player") || lower.contains("character") || ent.tags.contains("player");
            if is_player_named && chosen_player.is_none() {
                chosen_player = Some(eid);
            }

            let is_ground = lower.contains("ground") || lower.contains("floor") || ent.tags.contains("ground");
            let (aabb_min, aabb_max) = entity_world_aabb(ent);
            let center = (aabb_min + aabb_max) * 0.5;
            let half = ((aabb_max - aabb_min) * 0.5).max(Vec3::splat(0.05));

            if is_ground {
                detected_floor_y = Some(match detected_floor_y {
                    Some(prev) => prev.max(aabb_max.y),
                    None => aabb_max.y,
                });
            }

            if ent.mesh.is_some() {
                let tris = aabb_to_triangles(aabb_min, aabb_max);
                walkable_tris.extend_from_slice(&tris);
                if is_ground {
                    self.trimeshes.push(TriMeshCollider::new(tris));
                    let bid = next_body_id;
                    next_body_id += 1;
                    self.physics.add_body(RigidBody::static_body(
                        bid,
                        center.to_array(),
                        Collider::Box {
                            half_extents: half.to_array(),
                        },
                    ));
                } else if !is_player_named {
                    self.obstacles.push(ObstacleAabb {
                        min: aabb_min,
                        max: aabb_max,
                    });
                }
            }

            if let Some(phys) = &ent.physics {
                let collider = match phys.collider_shape.to_ascii_lowercase().as_str() {
                    "sphere" => Collider::Sphere {
                        radius: phys.radius.max(0.05),
                    },
                    "capsule" => Collider::Capsule {
                        radius: phys.radius.max(0.05),
                        half_height: phys.half_extents[1].max(0.1),
                    },
                    _ => Collider::Box {
                        half_extents: [
                            phys.half_extents[0].max(0.05),
                            phys.half_extents[1].max(0.05),
                            phys.half_extents[2].max(0.05),
                        ],
                    },
                };
                let bid = next_body_id;
                next_body_id += 1;
                let mut body = match phys.body_type.to_ascii_lowercase().as_str() {
                    "dynamic" => RigidBody::dynamic(
                        bid,
                        ent.transform.translation,
                        phys.mass.max(0.1),
                        collider,
                    ),
                    "kinematic" => RigidBody::kinematic(bid, ent.transform.translation, collider),
                    _ => RigidBody::static_body(bid, ent.transform.translation, collider),
                };
                body.restitution = phys.restitution;
                body.friction = phys.friction;
                body.is_trigger = phys.is_trigger;
                let is_dyn = body.body_type == BodyType::Dynamic;
                self.physics.add_body(body);
                if is_dyn {
                    self.body_to_entity.push((bid, eid));
                }
            }

            if let Some(nav) = &ent.nav {
                if nav.max_speed > 0.0 && (!nav.carves_navmesh || nav.target.is_some()) {
                    self.nav_agents.push((eid, eid.0 as i32, nav.max_speed));
                }
            }

            if let Some(aud) = &ent.audio {
                if let Ok(mut eng) = self.audio_engine.lock() {
                    let preset = match aud.clip_or_preset.to_ascii_lowercase().as_str() {
                        "fire" | "fire_crackle" => SfxPreset::FireCrackle,
                        "chime" => SfxPreset::Chime,
                        "whoosh" => SfxPreset::Whoosh,
                        "footstep" => SfxPreset::Footstep,
                        _ => SfxPreset::Impact,
                    };
                    let samples = synth_sfx(preset, eng.sample_rate);
                    let mut src = AudioSource::new(next_audio_id, center.to_array(), samples, eng.sample_rate);
                    src.volume = aud.volume;
                    src.pitch = aud.pitch;
                    src.min_dist = aud.min_dist;
                    src.max_dist = aud.max_dist;
                    src.looping = aud.looping;
                    eng.add_source(src);
                    next_audio_id += 1;
                }
            }

            if let Some(sc) = &ent.script {
                if sc.enabled {
                    let src_text = sc
                        .source_path
                        .as_deref()
                        .and_then(|p| std::fs::read_to_string(p).ok())
                        .unwrap_or_default();
                    if !src_text.trim().is_empty() {
                        if let Ok(mut compiled) = CompiledScript::from_source(&src_text) {
                            for (k, v) in &sc.vars {
                                compiled.vm.vars.insert(k.clone(), *v);
                            }
                            self.scripts.push(PieScriptInstance {
                                entity_id: Some(eid),
                                compiled,
                            });
                        }
                    }
                }
            }
        }

        // Also wire active Blueprint script buffer if valid
        if let Some(bp_src) = active_blueprint_source {
            if !bp_src.trim().is_empty() {
                if let Ok(compiled) = CompiledScript::from_source(bp_src) {
                    self.scripts.push(PieScriptInstance {
                        entity_id: None,
                        compiled,
                    });
                }
            }
        }

        // Fallback walkable floor if scene had no floor triangles
        let floor_y = detected_floor_y.unwrap_or(-0.375);
        self.floor_y = Some(floor_y);
        if walkable_tris.is_empty() {
            let fmin = Vec3::new(-16.0, floor_y - 0.25, -16.0);
            let fmax = Vec3::new(16.0, floor_y, 16.0);
            let tris = aabb_to_triangles(fmin, fmax);
            walkable_tris.extend_from_slice(&tris);
            self.trimeshes.push(TriMeshCollider::new(tris));
        }

        // Ensure PhysicsWorld has a floor plane matching `floor_y`
        if self.physics.bodies().is_empty() {
            let bid = next_body_id;
            self.physics.add_body(RigidBody::static_body(
                bid,
                [0.0, floor_y, 0.0],
                Collider::Plane {
                    normal: [0.0, 1.0, 0.0],
                    offset: floor_y,
                },
            ));
        }

        // Build NavMesh3D from walkable geometry and schedule NavAgent paths
        let nav_cfg = RecastConfig {
            bounds_min: Vec3::new(-24.0, floor_y - 2.0, -24.0),
            bounds_max: Vec3::new(24.0, floor_y + 16.0, 24.0),
            cell_size: 0.5,
            cell_height: 0.25,
            tile_size: 24,
            ..RecastConfig::default()
        };
        let mut nav = NavMesh3D::build(nav_cfg, &walkable_tris);
        // Carve any dynamic nav obstacles BEFORE initial pathfinding so initial paths avoid them
        for (idx, eid) in scene.entities.keys().enumerate() {
            if let Some(ent) = scene.entities.get(eid) {
                if ent.nav.as_ref().is_some_and(|n| n.carves_navmesh) {
                    let (min, max) = entity_world_aabb(ent);
                    nav.carve_obstacle(DynamicObstacle3D::aabb(
                        idx as u64 + 1,
                        min,
                        max,
                    ));
                }
            }
        }
        for &(eid, agent_id, speed) in &self.nav_agents {
            if let Some(ent) = scene.entities.get(&eid) {
                let start = Vec3::from_array(ent.transform.translation);
                let goal = ent
                    .nav
                    .as_ref()
                    .and_then(|n| n.target)
                    .map(Vec3::from_array)
                    .unwrap_or(start + Vec3::new(3.0, 0.0, 0.0));
                if let Some(path) = nav.find_path(start, goal, Vec3::new(4.0, 4.0, 4.0)) {
                    self.path_follower.follow(agent_id, path, speed);
                }
            }
        }
        self.navmesh = Some(nav);

        // Initialize CharacterController above floor or at player entity
        let start_pos = if let Some(pid) = chosen_player {
            self.player_entity = Some(pid);
            let p = scene
                .entities
                .get(&pid)
                .map_or(Vec3::new(0.0, floor_y + 0.95, 2.5), |e| {
                    Vec3::from_array(e.transform.translation)
                });
            Vec3::new(p.x, p.y.max(floor_y + 0.92), p.z)
        } else {
            self.player_entity = None;
            Vec3::new(0.0, floor_y + 0.92, 3.0)
        };
        let mut ctrl = CharacterController::new(start_pos);
        ctrl.floor_y_limit = self.floor_y;
        self.controller = ctrl;

        // Open OS / HeadlessNull audio output device
        let dev_cfg = AudioDeviceConfig {
            sample_rate: 48_000,
            channels: 2,
            buffer_frames: 480,
            prefer_headless: headless,
        };
        self.audio_device = AudioOutputDevice::open_engine(dev_cfg, Arc::clone(&self.audio_engine)).ok();

        // Execute BeginPlay scripts
        self.telemetry.script_actions_executed = 0;
        self.telemetry.script_events.clear();
        let begin_actions = self.dispatch_script_trigger(&LogicTrigger::BeginPlay);
        self.apply_script_actions_to_physics(&begin_actions);

        self.refresh_telemetry(GamepadSnapshot::default());
    }

    pub fn stop_runtime(&mut self) {
        if let Some(mut dev) = self.audio_device.take() {
            dev.stop();
        }
        self.scripts.clear();
        self.body_to_entity.clear();
        self.nav_agents.clear();
        self.path_follower.clear();
        self.navmesh = None;
        self.obstacles.clear();
        self.trimeshes.clear();
    }

    pub fn reload_active_blueprint(&mut self, source: &str) {
        if source.trim().is_empty() {
            return;
        }
        if let Some(inst) = self.scripts.iter_mut().find(|s| s.entity_id.is_none()) {
            let _ = inst.compiled.hot_reload(source);
        } else if let Ok(compiled) = CompiledScript::from_source(source) {
            self.scripts.push(PieScriptInstance {
                entity_id: None,
                compiled,
            });
        }
    }

    pub fn step_simulation(
        &mut self,
        ctx: &mut SubsystemContext<'_>,
        dt_sec: f32,
    ) {
        let mut play_world = HostPlayWorld(&mut *ctx.host);
        let camera = &mut *ctx.camera;
        let input = ctx.input;
        let gamepad = &ctx.gamepad;
        let pie_state = &mut *ctx.pie;
        let headless = ctx.headless;
        let dt = dt_sec.clamp(1.0 / 240.0, 0.05);
        pie_state.gamepad_connected = gamepad.connected;
        pie_state.elapsed_sec += dt;
        pie_state.frame_count += 1;

        // 1. Gather keyboard + mouse + gamepad controls
        let w = input.pressed_keys.contains(&0x57); // W
        let s = input.pressed_keys.contains(&0x53); // S
        let a = input.pressed_keys.contains(&0x41); // A
        let d = input.pressed_keys.contains(&0x44); // D
        let jump = input.just_pressed_keys.contains(&0x20) || gamepad.a; // Space / A
        let crouch_held =
            input.pressed_keys.contains(&0x43) || input.pressed_keys.contains(&0x11) || gamepad.b; // C / Ctrl / B
        let mantle_pressed =
            input.just_pressed_keys.contains(&0x45) || input.just_pressed_keys.contains(&0x56) || gamepad.x; // E / V / X
        let cover_pressed = input.just_pressed_keys.contains(&0x46) || gamepad.y; // F / Y
        let sprint = input.pressed_keys.contains(&0x10) || gamepad.lb; // Shift / LB

        // Yaw look from mouse delta or gamepad right stick (sanitized against non-finite inputs)
        let mouse_dx = if input.mouse_dx.is_finite() {
            input.mouse_dx.clamp(-5000.0, 5000.0)
        } else {
            0.0
        };
        let rs_x = if gamepad.right_stick[0].is_finite() {
            gamepad.right_stick[0].clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let ls_x = if gamepad.left_stick[0].is_finite() {
            gamepad.left_stick[0].clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let ls_y = if gamepad.left_stick[1].is_finite() {
            gamepad.left_stick[1].clamp(-1.0, 1.0)
        } else {
            0.0
        };
        if !self.player_yaw.is_finite() {
            self.player_yaw = 0.0;
        }
        self.player_yaw -= mouse_dx * 0.004 + rs_x * 2.2 * dt;

        let kb_fwd = (if w { 1.0 } else { 0.0 }) - (if s { 1.0 } else { 0.0 });
        let kb_right = (if d { 1.0 } else { 0.0 }) - (if a { 1.0 } else { 0.0 });
        let move_fwd = (kb_fwd + ls_y).clamp(-1.0, 1.0);
        let move_right = (kb_right + ls_x).clamp(-1.0, 1.0);

        let (sy, cy) = self.player_yaw.sin_cos();
        let forward_dir = Vec3::new(sy, 0.0, -cy).normalize_or_zero();
        let right_dir = Vec3::new(cy, 0.0, sy).normalize_or_zero();
        let planar = forward_dir * move_fwd + right_dir * move_right;
        let planar_dir = if planar.length_squared() > 1.0 {
            planar.normalize()
        } else {
            planar
        };

        let trimesh_refs: Vec<&TriMeshCollider> = self.trimeshes.iter().collect();
        let world = CharacterCollisionWorld {
            obstacles: &self.obstacles,
            trimeshes: &trimesh_refs,
            hulls: &[],
            floor_y: self.floor_y,
        };

        let _ = self.controller.set_crouch(crouch_held, &world);
        if mantle_pressed {
            let _ = self.controller.try_mantle_or_vault(forward_dir, &world);
        }
        if cover_pressed {
            let _ = self.controller.detect_cover(forward_dir, &world);
        }

        if self.controller.grounded && self.vertical_vel < 0.0 {
            self.vertical_vel = 0.0;
        }
        if jump && self.controller.grounded {
            self.vertical_vel = 5.4;
        } else if !self.controller.grounded {
            self.vertical_vel = (self.vertical_vel - 9.81 * dt).max(-25.0);
        }

        let speed = if self.controller.crouching {
            2.6
        } else if sprint {
            8.2
        } else {
            5.2
        };
        let desired_move = planar_dir * (speed * dt) + Vec3::Y * (self.vertical_vel * dt);
        let _actual = self
            .controller
            .move_and_slide_world(desired_move, dt, &world, Vec3::ZERO);

        // Sync player entity transform directly inside UnifiedScene (NO UndoStack push)
        if let Some(pid) = self.player_entity {
            play_world.set_translation(pid, self.controller.pos.to_array());
        }

        // 2. Step PhysicsWorld & sync dynamic bodies to UnifiedScene (NO UndoStack push)
        self.physics.step(dt);
        for &(bid, eid) in &self.body_to_entity {
            if let Some(body) = self.physics.body(bid) {
                play_world.set_translation(eid, body.position);
            }
        }

        // 3. Step NavMesh PathFollower3D agents (NO UndoStack push)
        if !self.nav_agents.is_empty() {
            let mut positions = HashMap::new();
            for &(eid, aid, _) in &self.nav_agents {
                if let Some(t) = play_world.translation(eid) {
                    positions.insert(aid, Vec3::from_array(t));
                }
            }
            let updates = self.path_follower.tick(dt, &positions);
            for (aid, next_pos) in updates {
                if let Some(&(eid, _, _)) = self.nav_agents.iter().find(|&&(_, id, _)| id == aid) {
                    play_world.set_translation(eid, next_pos.to_array());
                }
            }
        }

        // 4. Execute Tick & InputAction triggers on compiled scripts
        let mut actions = self.dispatch_script_trigger(&LogicTrigger::Tick);
        if jump {
            actions.extend(self.dispatch_script_trigger(&LogicTrigger::InputAction("jump".to_string())));
        }
        if mantle_pressed {
            actions.extend(
                self.dispatch_script_trigger(&LogicTrigger::InputAction("interact".to_string())),
            );
        }
        self.apply_script_actions_to_world_and_physics(&mut play_world, &actions);

        play_world.finish_tick();

        // 5. Update spatial audio listener and render deterministic headless frames if headless
        if let Ok(mut eng) = self.audio_engine.lock() {
            eng.listener = AudioListener {
                position: self.controller.pos.to_array(),
                forward: forward_dir.to_array(),
                right: right_dir.to_array(),
                velocity: (planar_dir * speed).to_array(),
            };
        }
        if headless {
            if let Some(dev) = self.audio_device.as_mut() {
                if dev.backend() == AudioBackendKind::HeadlessNull {
                    let _ = dev.render_headless_frames(480);
                }
            }
        }

        // 6. Follow player smoothly with viewport camera
        camera.target = [
            self.controller.pos.x,
            self.controller.pos.y + 0.65,
            self.controller.pos.z,
        ];
        camera.yaw_rad = -self.player_yaw;

        self.refresh_telemetry(*gamepad);
    }

    fn dispatch_script_trigger(&mut self, trigger: &LogicTrigger) -> Vec<LogicAction> {
        let mut all_actions = Vec::new();
        for inst in &mut self.scripts {
            let mut lctx = LogicContext::default();
            let mut host_adapter = LogicContextHost::new(&mut lctx);
            if inst
                .compiled
                .run_trigger(trigger, &mut host_adapter)
                .is_ok()
            {
                self.telemetry.script_actions_executed += lctx.actions.len();
                for ev in lctx.events {
                    if self.telemetry.script_events.len() < 32 {
                        self.telemetry.script_events.push(ev);
                    }
                }
                all_actions.extend(lctx.actions);
            }
        }
        all_actions
    }

    fn apply_script_actions_to_physics(&mut self, actions: &[LogicAction]) {
        for act in actions {
            match act {
                LogicAction::ApplyImpulse { entity, impulse } => {
                    if let Some((bid, _)) = self
                        .body_to_entity
                        .iter()
                        .find(|(_, eid)| eid.0 as u32 == *entity)
                    {
                        if let Some(body) = self.physics.body_mut(*bid) {
                            body.velocity[0] += impulse[0];
                            body.velocity[1] += impulse[1];
                            body.velocity[2] += impulse[2];
                        }
                    }
                }
                LogicAction::PlaySound { preset } => {
                    if let Ok(mut eng) = self.audio_engine.lock() {
                        let p = match preset.to_ascii_lowercase().as_str() {
                            "fire" | "fire_crackle" => SfxPreset::FireCrackle,
                            "chime" => SfxPreset::Chime,
                            "whoosh" => SfxPreset::Whoosh,
                            "footstep" => SfxPreset::Footstep,
                            _ => SfxPreset::Impact,
                        };
                        let id = eng.sources().iter().map(|s| s.id).max().unwrap_or(0) + 1;
                        let samples = synth_sfx(p, eng.sample_rate);
                        let src = AudioSource::new(id, self.controller.pos.to_array(), samples, eng.sample_rate);
                        eng.add_source(src);
                    }
                }
                _ => {}
            }
        }
    }

    fn apply_script_actions_to_world_and_physics(
        &mut self,
        play_world: &mut dyn PlayWorld,
        actions: &[LogicAction],
    ) {
        self.apply_script_actions_to_physics(actions);
        for act in actions {
            if let LogicAction::SetTransform { entity, delta_pos } = act {
                let target_id = if *entity == 0 {
                    self.player_entity
                } else {
                    Some(EntityId(u64::from(*entity)))
                };
                if let Some(eid) = target_id {
                    if let Some(mut t) = play_world.translation(eid) {
                        for (v, d) in t.iter_mut().zip(delta_pos) {
                            *v += d;
                        }
                        play_world.set_translation(eid, t);
                    }
                }
            }
        }
    }

    fn refresh_telemetry(&mut self, gamepad: GamepadSnapshot) {
        let stats: AudioRenderStats = self
            .audio_device
            .as_ref()
            .map(AudioOutputDevice::stats)
            .unwrap_or(AudioRenderStats {
                backend: AudioBackendKind::HeadlessNull,
                sample_rate: 48_000,
                channels: 2,
                frames_rendered: 0,
                callbacks: 0,
                device_errors: 0,
            });
        let audio_sources = self.audio_engine.lock().map_or(0, |e| e.sources().len());
        self.telemetry.player_pos = self.controller.pos.to_array();
        self.telemetry.grounded = self.controller.grounded;
        self.telemetry.stance = match self.controller.stance {
            CharacterStance::Standing => "Standing",
            CharacterStance::Crouching => "Crouching",
            CharacterStance::Mantling => "Mantling",
            CharacterStance::Vaulting => "Vaulting",
            CharacterStance::InCover => "InCover",
        }
        .to_string();
        self.telemetry.physics_bodies = self.physics.bodies().len();
        self.telemetry.physics_contacts = self.physics.last_contacts();
        self.telemetry.navmesh_polys = self.navmesh.as_ref().map_or(0, NavMesh3D::poly_count);
        self.telemetry.nav_agents_active = self.path_follower.active();
        self.telemetry.audio_backend = format!("{:?}", stats.backend);
        self.telemetry.audio_frames_rendered = stats.frames_rendered;
        self.telemetry.audio_sources = audio_sources;
        self.telemetry.gamepad_connected = gamepad.connected;
        self.telemetry.gamepad_index = gamepad.controller_index;
    }
}

impl EditorSubsystem for PieSubsystem {
    fn id(&self) -> &'static str {
        "m4_2_2_pie"
    }

    fn tab(&self) -> StudioTab {
        StudioTab::SceneViewport
    }

    fn update(&mut self, ctx: &mut SubsystemContext<'_>, dt_sec: f32) {
        let run_step = ctx.pie.active && (!ctx.pie.paused || self.step_once_requested);
        if run_step {
            self.step_once_requested = false;
            self.step_simulation(ctx, dt_sec);
        } else {
            ctx.pie.gamepad_connected = ctx.gamepad.connected;
        }
    }

    fn render_panel(
        &mut self,
        ui: &mut UiBuilder,
        ctx: &mut SubsystemContext<'_>,
        bounds: Rect,
    ) {
        // Keep ALL PieSubsystem hit regions in a compact top strip (never overlapping viewport center!).
        let strip_y = bounds.y + 22.0;
        let btn_h = 18.0;
        let max_strip_bottom = bounds.y + bounds.h * 0.44;
        if strip_y + btn_h > bounds.bottom() || strip_y + btn_h > max_strip_bottom {
            return;
        }

        let mut bx = bounds.x + 8.0;
        if !ctx.pie.active {
            let bw = 64.0;
            if bx + bw <= bounds.right()
                && ui.button(
                    PanelId::Viewport,
                    "pie.play",
                    Rect::new(bx, strip_y, bw, btn_h),
                    "Play",
                    false,
                )
            {
                *ctx.pie_command = Some(PieCommand::Enter);
            }
        } else {
            let pause_label = if ctx.pie.paused { "Resume" } else { "Pause" };
            let controls = [
                ("pie.pause", pause_label, 68.0, ctx.pie.paused, PieCommand::TogglePause),
                ("pie.stop", "Stop", 56.0, false, PieCommand::Exit),
                ("pie.step", "Step", 56.0, false, PieCommand::StepTick),
            ];
            for (id, label, bw, active, cmd) in controls {
                if bx + bw > bounds.right() {
                    break;
                }
                if ui.button(
                    PanelId::Viewport,
                    id,
                    Rect::new(bx, strip_y, bw, btn_h),
                    label,
                    active,
                ) {
                    *ctx.pie_command = Some(cmd);
                }
                bx += bw + 4.0;
            }

            if bounds.h >= 84.0 {
                let hud_line = format!(
                    "PIE {} | Pos ({:.1},{:.1},{:.1}) {} | Phys {} | Nav {} | Aud {} | Pad {}",
                    if ctx.pie.paused { "PAUSED" } else { "LIVE" },
                    self.telemetry.player_pos[0],
                    self.telemetry.player_pos[1],
                    self.telemetry.player_pos[2],
                    if self.telemetry.grounded { "Gnd" } else { "Air" },
                    self.telemetry.physics_bodies,
                    self.telemetry.navmesh_polys,
                    self.telemetry.audio_frames_rendered,
                    if self.telemetry.gamepad_connected { "ON" } else { "OFF" }
                );
                ui.label(
                    bounds.x + 8.0,
                    strip_y + btn_h + 4.0,
                    ui.palette.accent_cyan,
                    &hud_line,
                );
            }
        }
    }

    fn on_scene_reloaded(&mut self, _scene: &UnifiedScene) {
        self.stop_runtime();
    }

    fn on_pie_state_changed(&mut self, running: bool) {
        if !running {
            self.stop_runtime();
        }
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

fn entity_world_aabb(ent: &UnifiedEntity) -> (Vec3, Vec3) {
    let mat = Mat4::from_cols_array_2d(&ent.world_matrix);
    let center = mat.col(3).truncate();
    let sx = mat.col(0).truncate().length().max(0.1);
    let sy = mat.col(1).truncate().length().max(0.1);
    let sz = mat.col(2).truncate().length().max(0.1);
    let half = Vec3::new(sx * 0.5, sy * 0.5, sz * 0.5);
    (center - half, center + half)
}

fn aabb_to_triangles(min: Vec3, max: Vec3) -> Vec<[Vec3; 3]> {
    let p000 = Vec3::new(min.x, min.y, min.z);
    let p100 = Vec3::new(max.x, min.y, min.z);
    let p110 = Vec3::new(max.x, max.y, min.z);
    let p010 = Vec3::new(min.x, max.y, min.z);
    let p001 = Vec3::new(min.x, min.y, max.z);
    let p101 = Vec3::new(max.x, min.y, max.z);
    let p111 = Vec3::new(max.x, max.y, max.z);
    let p011 = Vec3::new(min.x, max.y, max.z);

    vec![
        // Top (+Y)
        [p010, p111, p110],
        [p010, p011, p111],
        // Bottom (-Y)
        [p000, p100, p101],
        [p000, p101, p001],
        // Front (+Z)
        [p001, p101, p111],
        [p001, p111, p011],
        // Back (-Z)
        [p000, p110, p100],
        [p000, p010, p110],
        // Right (+X)
        [p100, p110, p111],
        [p100, p111, p101],
        // Left (-X)
        [p000, p011, p010],
        [p000, p001, p011],
    ]
}
