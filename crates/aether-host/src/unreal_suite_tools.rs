//! Unified MCP tool handlers for the AetherEngine Unreal-Parity Suite (Waves 2–4)
//! and Sentience-Interactive ETAS Protocol v11 tickless authoritative networking.

use aether_core::chaos_physics::{
    ChaosVehicleSim, SoftBodySim, StructuralMaterialPreset, VehiclePreset, VoronoiDestructible,
    XpbdClothSim,
};
use aether_core::cinematics::CinematicSequence;
use aether_core::control_rig::{ControlRig, ControlRigPreset, MotionMatchingRig};
use aether_core::etas_net::{
    face_ij_to_hilbert, hilbert_to_face_ij, ClaimedTime, EtasCellId, EtasClientAction,
    EtasCustodian, EtasCustodyLedger, EtasCustodyMove, EtasDecisionKey, EtasEntityHandoff,
    EtasEpoch, EtasInputPacket, EtasServerEngine, EtasShardId, EtasShardMachine, EtasTimingConfig,
    EtasZoneEntry, EtasZoneTable, EventTime, PosMm, VelMmS, ViewTime, WireTime,
    ETAS_PROTOCOL_VERSION,
};
use aether_core::net_crypto::{
    random_bytes_32, sha256_transcript, x25519_diffie_hellman, x25519_public_key,
    ServerIdentityKey, SessionCipher,
};
use aether_core::gameplay_systems::{AbilitySystemComponent, MassCrowdWorld, StateTreeGraph};
use aether_core::hair_groom::{HairGroomPreset, HairGroomSim};
use aether_core::insights_profiler::InsightsProfiler;
use aether_core::metahuman::{
    CharacterArchetype, CharacterDna, FacialExpressionPreset, SynthesizedCharacter,
};
use aether_core::metasounds::MetaSoundGraph;
use aether_core::platform_export::{ExportConfig, ExportTargetPlatform, PlatformExporter};
use aether_core::starter_vault::{GenreTemplateKind, ProceduralMeshKind, StarterContentVault};
use aether_core::world_doc::{MeshRef, SmartAnimComponent, UnifiedScene};
use aether_render::hair_groom::{hair_groom_wgsl, pack_groom_vertices, GpuHairVertex};
use aether_render::movie_render_queue::{
    MovieRenderQueue, MrqAovPass, MrqJobConfig, MrqOutputFormat,
};
use serde_json::{json, Value};
use std::path::PathBuf;

/// Persistent runtime state for all 11 Unreal-Suite & ETAS Protocol v11 MCP tools.
#[derive(Debug)]
pub struct UnrealSuiteState {
    // Wave 2: Chaos Physics, MetaHuman, Hair Groom, Control Rig & Motion Matching
    pub wall: VoronoiDestructible,
    pub cloth: XpbdClothSim,
    pub soft_body: SoftBodySim,
    pub vehicle: ChaosVehicleSim,
    pub character: SynthesizedCharacter,
    pub hair_groom: HairGroomSim,
    pub control_rig: ControlRig,
    pub motion_matcher: MotionMatchingRig,
    // Wave 3 + ETAS Protocol v11
    pub sequence: CinematicSequence,
    pub mrq: MovieRenderQueue,
    pub metasound: MetaSoundGraph,
    pub gas: AbilitySystemComponent,
    pub state_tree: StateTreeGraph,
    pub crowd: MassCrowdWorld,
    pub etas_server: EtasServerEngine,
    pub etas_shards: EtasShardMachine,
    pub etas_zones: EtasZoneTable,
    pub etas_custody: EtasCustodyLedger,
    pub etas_seq: u32,
    // Wave 4: Insights Profiler & Starter Content Vault
    pub profiler: InsightsProfiler,
    pub vault: StarterContentVault,
}

impl Default for UnrealSuiteState {
    fn default() -> Self {
        let mut etas_server = EtasServerEngine::new(EtasTimingConfig::STARTING);
        etas_server.spawn_entity(
            1,
            EventTime::from_millis(0),
            PosMm::new(0, 0, 0),
            VelMmS::default(),
        );
        etas_server.spawn_entity(
            2,
            EventTime::from_millis(0),
            PosMm::new(0, 0, 10_000),
            VelMmS::default(),
        );

        let mut etas_shards = EtasShardMachine::new(EtasShardId(1));
        etas_shards.add_entity(100, PosMm::new(0, 0, 0), VelMmS::default());
        etas_shards.advance_peer_frontier(EtasShardId(2), EventTime::from_millis(100));

        let mut etas_zones = EtasZoneTable::new();
        let _ = etas_zones.insert(EtasZoneEntry {
            face: 0,
            start_hilbert: 0,
            end_hilbert_exclusive: 1024,
            shard_id: EtasShardId(1),
            zone_tag: "central_plaza".to_string(),
        });
        let _ = etas_zones.insert(EtasZoneEntry {
            face: 0,
            start_hilbert: 1024,
            end_hilbert_exclusive: 4096,
            shard_id: EtasShardId(2),
            zone_tag: "outer_ring".to_string(),
        });

        let mut etas_custody = EtasCustodyLedger::new();
        etas_custody.register_item(1, EtasCustodian::WorldService);
        etas_custody.register_item(2, EtasCustodian::Player(1));

        Self {
            wall: VoronoiDestructible::default(),
            cloth: XpbdClothSim::default(),
            soft_body: SoftBodySim::default(),
            vehicle: ChaosVehicleSim::default(),
            character: SynthesizedCharacter::default(),
            hair_groom: HairGroomSim::default(),
            control_rig: ControlRig::default(),
            motion_matcher: MotionMatchingRig::default(),
            sequence: CinematicSequence::preset_hero_reveal(),
            mrq: MovieRenderQueue::new(),
            metasound: MetaSoundGraph::preset_sci_fi_laser(),
            gas: AbilitySystemComponent::preset_action_rpg_hero(),
            state_tree: StateTreeGraph::preset_tactical_soldier_tree(),
            crowd: MassCrowdWorld::new_crowd(2048, 120.0, 42),
            etas_server,
            etas_shards,
            etas_zones,
            etas_custody,
            etas_seq: 1,
            profiler: InsightsProfiler::new(),
            vault: StarterContentVault::new(),
        }
    }
}

impl UnrealSuiteState {
    /// Chaos-Class Physics: Voronoi destruction, XPBD tearable cloth, volumetric soft-body,
    /// and Pacejka multi-body vehicle simulation.
    pub fn handle_chaos_destruction(
        &mut self,
        args: &Value,
        scene: Option<&mut UnifiedScene>,
    ) -> Result<Value, String> {
        let action = arg_str(args, "action").unwrap_or("status");
        match action {
            "create_structure" => {
                let origin = arg_vec3(args, "origin", [0.0, 0.0, 0.0]);
                let size = arg_vec3(args, "size", [6.0, 4.0, 0.6]);
                let cell_count = arg_usize(args, "cell_count", 24);
                let preset = StructuralMaterialPreset::from_str_lossy(
                    arg_str(args, "material").unwrap_or("concrete"),
                );
                let seed = arg_u64(args, "seed", 42);
                self.wall = VoronoiDestructible::build_wall(origin, size, cell_count, preset, seed);
                Ok(json!({
                    "ok": true,
                    "action": "create_structure",
                    "material": preset.label(),
                    "stats": self.wall.stats(),
                }))
            }
            "apply_impact" => {
                let point = arg_vec3(args, "point", [0.0, 1.8, 0.0]);
                let radius = arg_f32(args, "radius", 2.5);
                let impulse = arg_f32(args, "impulse", 600.0);
                let newly_detached = self.wall.apply_impact(point, radius, impulse);
                Ok(json!({
                    "ok": true,
                    "action": "apply_impact",
                    "newly_detached": newly_detached,
                    "stats": self.wall.stats(),
                }))
            }
            "step" => {
                let steps = arg_u32(args, "steps", 1).clamp(1, 240);
                let dt = arg_f32(args, "dt", 1.0 / 60.0);
                let floor_y = arg_f32(args, "floor_y", 0.0);
                for _ in 0..steps {
                    self.wall.step(dt, floor_y);
                }
                Ok(json!({
                    "ok": true,
                    "action": "step",
                    "steps": steps,
                    "stats": self.wall.stats(),
                }))
            }
            "step_cloth" => {
                let steps = arg_u32(args, "steps", 1).clamp(1, 120);
                let dt = arg_f32(args, "dt", 1.0 / 60.0);
                let substeps = arg_u32(args, "substeps", 4);
                let torn_now = args
                    .get("tear_vertex")
                    .and_then(Value::as_u64)
                    .map(|idx| {
                        let radius = arg_f32(args, "tear_radius", 0.5);
                        self.cloth.tear_at_index(idx as usize, radius)
                    })
                    .unwrap_or(0);
                for _ in 0..steps {
                    self.cloth.step(dt, substeps);
                }
                Ok(json!({
                    "ok": true,
                    "action": "step_cloth",
                    "steps": steps,
                    "torn_now": torn_now,
                    "torn_count": self.cloth.torn_count(),
                    "max_strain": self.cloth.max_strain(),
                    "vertices": self.cloth.positions.len(),
                }))
            }
            "step_soft_body" => {
                let steps = arg_u32(args, "steps", 1).clamp(1, 120);
                let dt = arg_f32(args, "dt", 1.0 / 60.0);
                let floor_y = arg_f32(args, "floor_y", 0.0);
                for _ in 0..steps {
                    self.soft_body.step(dt, floor_y);
                }
                Ok(json!({
                    "ok": true,
                    "action": "step_soft_body",
                    "steps": steps,
                    "center_of_mass": self.soft_body.center_of_mass(),
                    "compression_ratio": self.soft_body.compression_ratio(),
                    "nodes": self.soft_body.positions.len(),
                }))
            }
            "step_vehicle" => {
                if let Some(preset_str) = arg_str(args, "preset") {
                    self.vehicle =
                        ChaosVehicleSim::from_preset(VehiclePreset::from_str_lossy(preset_str));
                }
                let steps = arg_u32(args, "steps", 1).clamp(1, 240);
                let dt = arg_f32(args, "dt", 1.0 / 60.0);
                let throttle = arg_f32(args, "throttle", 0.8);
                let brake = arg_f32(args, "brake", 0.0);
                let steer = arg_f32(args, "steer", 0.0);
                let handbrake = arg_bool(args, "handbrake", false);
                for _ in 0..steps {
                    self.vehicle.step(dt, throttle, brake, steer, handbrake);
                }
                Ok(json!({
                    "ok": true,
                    "action": "step_vehicle",
                    "preset": self.vehicle.preset.label(),
                    "steps": steps,
                    "position": self.vehicle.position,
                    "yaw_rad": self.vehicle.yaw_rad,
                    "telemetry": self.vehicle.telemetry(),
                }))
            }
            "spawn_shards" => {
                let scene = scene.ok_or_else(|| {
                    "spawn_shards requires an active UnifiedScene".to_string()
                })?;
                let only_detached = arg_bool(args, "only_detached", false);
                let max_shards = arg_usize(args, "max_shards", 32).clamp(1, 128);
                let mut entity_ids = Vec::new();
                for cell in &self.wall.cells {
                    if only_detached && !cell.detached {
                        continue;
                    }
                    if entity_ids.len() >= max_shards {
                        break;
                    }
                    let id = scene.spawn(format!("ChaosShard_{}", cell.id));
                    if let Some(ent) = scene.get_mut(id) {
                        ent.transform.translation = cell.position;
                        ent.transform.scale = [
                            (cell.half_extents[0] * 2.0).max(0.05),
                            (cell.half_extents[1] * 2.0).max(0.05),
                            (cell.half_extents[2] * 2.0).max(0.05),
                        ];
                        ent.mesh = Some(MeshRef {
                            asset_path: "primitive:cube".to_string(),
                            asset_id: Some(format!("chaos_shard_{}", cell.id)),
                            ..Default::default()
                        });
                        ent.tags.insert("chaos_shard".to_string());
                    }
                    entity_ids.push(id.0);
                }
                Ok(json!({
                    "ok": true,
                    "action": "spawn_shards",
                    "spawned_count": entity_ids.len(),
                    "entity_ids": entity_ids,
                }))
            }
            "status" => Ok(json!({
                "ok": true,
                "action": "status",
                "material": self.wall.preset.label(),
                "destruction": self.wall.stats(),
                "cloth_torn": self.cloth.torn_count(),
                "cloth_max_strain": self.cloth.max_strain(),
                "soft_body_com": self.soft_body.center_of_mass(),
                "vehicle": self.vehicle.telemetry(),
            })),
            other => Err(format!("unknown chaos_destruction action '{other}'")),
        }
    }

    /// 2. MetaHuman-Class Parametric Character & Facial DNA Creator.
    pub fn handle_metahuman_creator(
        &mut self,
        args: &Value,
        scene: Option<&mut UnifiedScene>,
    ) -> Result<Value, String> {
        let action = arg_str(args, "action").unwrap_or("status");
        match action {
            "load_archetype" => {
                let arch = CharacterArchetype::from_str_lossy(
                    arg_str(args, "archetype").unwrap_or("tactical_operator"),
                );
                let name = arg_str(args, "name").unwrap_or_else(|| arch.label());
                self.character =
                    SynthesizedCharacter::from_dna(name, CharacterDna::from_archetype(arch));
                Ok(json!({
                    "ok": true,
                    "action": "load_archetype",
                    "name": self.character.name,
                    "archetype": arch.label(),
                    "bone_count": self.character.bones.len(),
                    "bounds_height_m": self.character.bounds_height_m,
                }))
            }
            "blend_dna" => {
                let a = CharacterArchetype::from_str_lossy(
                    arg_str(args, "archetype_a").unwrap_or("heroic_knight"),
                );
                let b = CharacterArchetype::from_str_lossy(
                    arg_str(args, "archetype_b").unwrap_or("stylized_explorer"),
                );
                let t = arg_f32(args, "t", 0.5).clamp(0.0, 1.0);
                let name = arg_str(args, "name").unwrap_or("BlendedMetaHuman");
                let blended = CharacterDna::blend(
                    &CharacterDna::from_archetype(a),
                    &CharacterDna::from_archetype(b),
                    t,
                );
                self.character = SynthesizedCharacter::from_dna(name, blended);
                Ok(json!({
                    "ok": true,
                    "action": "blend_dna",
                    "name": self.character.name,
                    "archetype_a": a.label(),
                    "archetype_b": b.label(),
                    "t": t,
                    "height_cm": self.character.dna.height_cm,
                    "skin_base_rgb": self.character.skin_base_rgb,
                }))
            }
            "set_expression" => {
                let expr = FacialExpressionPreset::from_str_lossy(
                    arg_str(args, "expression").unwrap_or("smile"),
                );
                self.character.apply_expression(expr);
                if let Some(ch) = args.get("channel").and_then(Value::as_u64) {
                    let weight = arg_f32(args, "weight", 1.0);
                    self.character.set_facs_channel(ch as usize, weight);
                }
                Ok(json!({
                    "ok": true,
                    "action": "set_expression",
                    "expression": expr.label(),
                    "active_facs_count": self.character.active_facs_count(),
                }))
            }
            "synthesize" => {
                let name = arg_str(args, "name")
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| self.character.name.clone());
                let mut dna = self.character.dna.clone();
                if let Some(h) = args.get("height_cm").and_then(Value::as_f64) {
                    dna.height_cm = h as f32;
                }
                if let Some(m) = args.get("muscle_mass").and_then(Value::as_f64) {
                    dna.muscle_mass = m as f32;
                }
                if let Some(age) = args.get("age_years").and_then(Value::as_f64) {
                    dna.age_years = age as f32;
                }
                if let Some(mel) = args.get("melanin").and_then(Value::as_f64) {
                    dna.melanin = mel as f32;
                }
                self.character = SynthesizedCharacter::from_dna(name, dna);
                Ok(json!({
                    "ok": true,
                    "action": "synthesize",
                    "name": self.character.name,
                    "bone_count": self.character.bones.len(),
                    "vertex_count": self.character.vertex_count,
                    "triangle_count": self.character.triangle_count,
                    "bounds_height_m": self.character.bounds_height_m,
                    "skin_base_rgb": self.character.skin_base_rgb,
                    "skin_sss_rgb": self.character.skin_sss_rgb,
                    "skin_roughness": self.character.skin_roughness,
                }))
            }
            "spawn_into_scene" => {
                let scene = scene.ok_or_else(|| {
                    "spawn_into_scene requires an active UnifiedScene".to_string()
                })?;
                let position = arg_vec3(args, "position", [0.0, 0.0, 0.0]);
                let id = scene.spawn(self.character.name.clone());
                if let Some(ent) = scene.get_mut(id) {
                    // Skinned, animatable procedural humanoid scaled to the DNA height; not a
                    // MetaHuman. Authored glTF characters use `SmartAnimComponent::anim_model`.
                    let s = self.character.bounds_height_m / 1.8;
                    ent.transform.translation = position;
                    ent.transform.scale = [s, s, s];
                    ent.mesh = Some(MeshRef {
                        asset_path: "primitive:skinned_synthetic_coliseum_rig".to_string(),
                        asset_id: Some(format!("digital_human:{}", self.character.name)),
                        ..Default::default()
                    });
                    ent.smart_anim = Some(SmartAnimComponent {
                        enabled: true,
                        preset: "synthetic_coliseum_rig".to_string(),
                        archetype: "humanoid".to_string(),
                        ..Default::default()
                    });
                    ent.tags.insert("digital_human".to_string());
                }
                Ok(json!({
                    "ok": true,
                    "action": "spawn_into_scene",
                    "entity_id": id.0,
                    "name": self.character.name,
                    "position": position,
                    "bone_count": self.character.bones.len(),
                }))
            }
            "status" => Ok(json!({
                "ok": true,
                "action": "status",
                "name": self.character.name,
                "bone_count": self.character.bones.len(),
                "active_expression": self.character.active_expression.label(),
                "active_facs_count": self.character.active_facs_count(),
                "height_cm": self.character.dna.height_cm,
            })),
            other => Err(format!("unknown metahuman_creator action '{other}'")),
        }
    }

    /// 3. GPU Strand Hair & Fur Groom Simulation and Marschner/Kajiya-Kay Packing.
    pub fn handle_hair_groom(&mut self, args: &Value) -> Result<Value, String> {
        let action = arg_str(args, "action").unwrap_or("status");
        match action {
            "load_preset" => {
                let preset = HairGroomPreset::from_str_lossy(
                    arg_str(args, "preset").unwrap_or("long_wavy"),
                );
                self.hair_groom = HairGroomSim::from_preset(preset);
                Ok(json!({
                    "ok": true,
                    "action": "load_preset",
                    "preset": preset.label(),
                    "guide_strands": self.hair_groom.strands.len(),
                    "total_rendered_strands": self.hair_groom.total_rendered_strands(),
                }))
            }
            "step_sim" => {
                let steps = arg_u32(args, "steps", 1).clamp(1, 120);
                let dt = arg_f32(args, "dt", 1.0 / 60.0);
                let head_pos = arg_vec3(args, "head_pos", self.hair_groom.head_center);
                let head_vel = arg_vec3(args, "head_vel", [0.0, 0.0, 0.0]);
                for _ in 0..steps {
                    self.hair_groom.step(dt, head_pos, head_vel);
                }
                Ok(json!({
                    "ok": true,
                    "action": "step_sim",
                    "steps": steps,
                    "steps_executed": self.hair_groom.steps_executed,
                    "max_tip_displacement": self.hair_groom.max_tip_displacement(),
                    "avg_segment_length_error": self.hair_groom.avg_segment_length_error(),
                }))
            }
            "pack_gpu" => {
                let verts = pack_groom_vertices(&self.hair_groom);
                let stride = std::mem::size_of::<GpuHairVertex>();
                let wgsl_bytes = hair_groom_wgsl().len();
                Ok(json!({
                    "ok": true,
                    "action": "pack_gpu",
                    "gpu_vertex_count": verts.len(),
                    "vertex_stride_bytes": stride,
                    "total_buffer_bytes": verts.len() * stride,
                    "wgsl_bytes": wgsl_bytes,
                }))
            }
            "status" => Ok(json!({
                "ok": true,
                "action": "status",
                "preset": self.hair_groom.cfg.preset.label(),
                "guide_strands": self.hair_groom.strands.len(),
                "total_rendered_strands": self.hair_groom.total_rendered_strands(),
                "steps_executed": self.hair_groom.steps_executed,
            })),
            other => Err(format!("unknown hair_groom action '{other}'")),
        }
    }

    /// 4. Control Rig Full-Body IK & Motion Matching Authoring Engine.
    pub fn handle_control_rig(&mut self, args: &Value) -> Result<Value, String> {
        let action = arg_str(args, "action").unwrap_or("status");
        match action {
            "load_preset" => {
                let preset = ControlRigPreset::from_str_lossy(
                    arg_str(args, "preset").unwrap_or("biped_locomotion"),
                );
                self.control_rig = ControlRig::from_preset(preset);
                Ok(json!({
                    "ok": true,
                    "action": "load_preset",
                    "preset": preset.label(),
                    "joint_count": self.control_rig.joints.len(),
                    "effector_count": self.control_rig.effectors.len(),
                }))
            }
            "solve_ik" => {
                let mut effector_updated = false;
                if let Some(eff_name) = arg_str(args, "effector") {
                    let target_pos = arg_vec3(args, "target_pos", [0.25, 1.35, 0.4]);
                    let weight = arg_f32(args, "weight", 1.0);
                    effector_updated = self.control_rig.set_effector(eff_name, target_pos, weight);
                }
                let ground_y = arg_f32(args, "ground_y", 0.0);
                let iterations = arg_u32(args, "iterations", 8);
                let report = self.control_rig.solve_full_body_ik(ground_y, iterations);
                Ok(json!({
                    "ok": true,
                    "action": "solve_ik",
                    "effector_updated": effector_updated,
                    "report": report,
                }))
            }
            "query_motion_match" => {
                let velocity_xz = arg_vec2(args, "velocity_xz", [0.0, 2.0]);
                let yaw_rad = arg_f32(args, "yaw_rad", 0.0);
                let crouch = arg_f32(args, "crouch", 0.0);
                let result = self
                    .motion_matcher
                    .query_best_pose(velocity_xz, yaw_rad, crouch);
                Ok(json!({
                    "ok": true,
                    "action": "query_motion_match",
                    "clip": result.clip.label(),
                    "frame_time_s": result.frame_time_s,
                    "cost": result.cost,
                    "blend_time_s": result.blend_time_s,
                }))
            }
            "status" => Ok(json!({
                "ok": true,
                "action": "status",
                "preset": self.control_rig.preset.label(),
                "joint_count": self.control_rig.joints.len(),
                "effector_count": self.control_rig.effectors.len(),
                "motion_db_entries": self.motion_matcher.entries.len(),
                "last_match": self.motion_matcher.last_match,
            })),
            other => Err(format!("unknown control_rig action '{other}'")),
        }
    }

    /// 5. Sequencer Cinematics & Offline Multi-Sample Movie Render Queue (MRQ).
    pub fn handle_cinematics_mrq(&mut self, args: &Value) -> Result<Value, String> {
        let action = arg_str(args, "action").unwrap_or("status");
        match action {
            "load_preset" => {
                let preset = arg_str(args, "preset").unwrap_or("hero_reveal");
                self.sequence = match preset.trim().to_ascii_lowercase().as_str() {
                    "car_chase" | "chase" => CinematicSequence::preset_car_chase(),
                    "dialogue" | "dialogue_closeups" => {
                        CinematicSequence::preset_dialogue_closeups()
                    }
                    _ => CinematicSequence::preset_hero_reveal(),
                };
                Ok(json!({
                    "ok": true,
                    "action": "load_preset",
                    "name": self.sequence.name,
                    "duration_s": self.sequence.duration_s,
                    "camera_tracks": self.sequence.camera_tracks.len(),
                    "camera_cuts": self.sequence.camera_cuts.len(),
                }))
            }
            "evaluate" => {
                let time_s = arg_f32(args, "time_s", 0.0);
                let frame = self.sequence.evaluate(time_s);
                Ok(json!({
                    "ok": true,
                    "action": "evaluate",
                    "frame": frame,
                }))
            }
            "enqueue_mrq" => {
                let format = match arg_str(args, "format")
                    .unwrap_or("ppm")
                    .trim()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "exr" | "exr16" => MrqOutputFormat::Exr16,
                    "png" | "png8" => MrqOutputFormat::Png8,
                    _ => MrqOutputFormat::PpmRgb,
                };
                let aov_passes = parse_mrq_aov_passes(args);
                let cfg = MrqJobConfig {
                    job_name: arg_str(args, "job_name").unwrap_or("shot_010").to_string(),
                    width: arg_u32(args, "width", 64),
                    height: arg_u32(args, "height", 36),
                    fps: arg_f32(args, "fps", 24.0),
                    start_frame: arg_u32(args, "start_frame", 0),
                    end_frame: arg_u32(args, "end_frame", 2),
                    temporal_samples: arg_u32(args, "temporal_samples", 2),
                    spatial_samples: arg_u32(args, "spatial_samples", 2),
                    format,
                    aov_passes,
                    output_dir: arg_str(args, "output_dir").map(PathBuf::from),
                };
                self.mrq.enqueue(cfg);
                Ok(json!({
                    "ok": true,
                    "action": "enqueue_mrq",
                    "pending_jobs": self.mrq.pending_count(),
                }))
            }
            "run_mrq" => {
                let report = self.mrq.execute_next_job()?;
                Ok(json!({
                    "ok": true,
                    "action": "run_mrq",
                    "job_name": report.job_name,
                    "frames_rendered": report.frames_rendered,
                    "total_bytes": report.total_bytes,
                    "avg_luma": report.avg_luma,
                    "elapsed_ms": report.elapsed_ms,
                    "aov_passes_exported": report.aov_passes_exported,
                    "pending_jobs": self.mrq.pending_count(),
                }))
            }
            "status" => Ok(json!({
                "ok": true,
                "action": "status",
                "sequence_name": self.sequence.name,
                "duration_s": self.sequence.duration_s,
                "pending_mrq_jobs": self.mrq.pending_count(),
                "completed_mrq_jobs": self.mrq.completed_reports().len(),
            })),
            other => Err(format!("unknown cinematics_mrq action '{other}'")),
        }
    }

    /// 6. Visual MetaSounds Procedural DSP Audio Node Graph.
    pub fn handle_metasounds_dsp(&mut self, args: &Value) -> Result<Value, String> {
        let action = arg_str(args, "action").unwrap_or("status");
        match action {
            "load_preset" => {
                let preset = arg_str(args, "preset").unwrap_or("sci_fi_laser");
                self.metasound = match preset.trim().to_ascii_lowercase().as_str() {
                    "ambient" | "ambient_cavern_pad" | "pad" => {
                        MetaSoundGraph::preset_ambient_cavern_pad()
                    }
                    "combat" | "adaptive" | "adaptive_combat_music" => {
                        MetaSoundGraph::preset_adaptive_combat_music()
                    }
                    "wind" | "granular" | "granular_wind" => {
                        MetaSoundGraph::preset_granular_wind()
                    }
                    _ => MetaSoundGraph::preset_sci_fi_laser(),
                };
                Ok(json!({
                    "ok": true,
                    "action": "load_preset",
                    "name": self.metasound.name,
                    "node_count": self.metasound.nodes.len(),
                    "edge_count": self.metasound.edges.len(),
                }))
            }
            "render_stereo" => {
                let sample_rate = arg_u32(args, "sample_rate", 48_000);
                let duration_s = arg_f32(args, "duration_s", 0.25);
                let buf = self.metasound.render_stereo(sample_rate, duration_s)?;
                Ok(json!({
                    "ok": true,
                    "action": "render_stereo",
                    "graph": self.metasound.name,
                    "sample_rate": buf.sample_rate,
                    "frames": buf.left.len(),
                    "peak_db": buf.peak_db,
                    "rms_db": buf.rms_db,
                }))
            }
            "status" => {
                let topo_len = self
                    .metasound
                    .topological_order()
                    .map(|order| order.len())
                    .unwrap_or(0);
                Ok(json!({
                    "ok": true,
                    "action": "status",
                    "name": self.metasound.name,
                    "node_count": self.metasound.nodes.len(),
                    "edge_count": self.metasound.edges.len(),
                    "topological_nodes": topo_len,
                }))
            }
            other => Err(format!("unknown metasounds_dsp action '{other}'")),
        }
    }

    /// 7. Gameplay Ability System (GAS), StateTree AI, and 100k+ Mass Crowd SoA ECS.
    pub fn handle_gameplay_systems(&mut self, args: &Value) -> Result<Value, String> {
        let action = arg_str(args, "action").unwrap_or("status");
        match action {
            "activate_ability" => {
                let ability_id = arg_str(args, "ability_id").unwrap_or("Fireball");
                let now_s = arg_f32(args, "now_s", 0.0);
                let report = self.gas.try_activate_ability(ability_id, now_s)?;
                Ok(json!({
                    "ok": true,
                    "action": "activate_ability",
                    "report": report,
                }))
            }
            "tick_gas" => {
                let dt = arg_f32(args, "dt", 0.5);
                let now_s = arg_f32(args, "now_s", 1.0);
                self.gas.tick(dt, now_s);
                Ok(json!({
                    "ok": true,
                    "action": "tick_gas",
                    "health": self.gas.attributes.health,
                    "mana": self.gas.attributes.mana,
                    "stamina": self.gas.attributes.stamina,
                    "active_effects": self.gas.active_effects.len(),
                    "active_tags": self.gas.active_tags(),
                }))
            }
            "eval_state_tree" => {
                if let Some(preset) = arg_str(args, "preset") {
                    self.state_tree = match preset.trim().to_ascii_lowercase().as_str() {
                        "boss" | "boss_phase" | "boss_phase_tree" => {
                            StateTreeGraph::preset_boss_phase_tree()
                        }
                        _ => StateTreeGraph::preset_tactical_soldier_tree(),
                    };
                }
                let tags: Vec<String> = args
                    .get("tags")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(ToOwned::to_owned)
                            .collect()
                    })
                    .unwrap_or_else(|| self.gas.active_tags());
                let report = self.state_tree.evaluate(&tags);
                Ok(json!({
                    "ok": true,
                    "action": "eval_state_tree",
                    "report": report,
                }))
            }
            "step_crowd" => {
                if let Some(count) = args.get("agent_count").and_then(Value::as_u64) {
                    let clamped = (count as usize).clamp(1, 200_000);
                    if clamped != self.crowd.px.len() {
                        let extent = arg_f32(args, "arena_half_extent", 120.0);
                        let seed = arg_u64(args, "seed", 42);
                        self.crowd = MassCrowdWorld::new_crowd(clamped, extent, seed);
                    }
                }
                let dt = arg_f32(args, "dt", 1.0 / 60.0);
                let camera_xz = arg_vec2(args, "camera_xz", [0.0, 0.0]);
                let stats = self.crowd.step(dt, camera_xz);
                Ok(json!({
                    "ok": true,
                    "action": "step_crowd",
                    "stats": stats,
                }))
            }
            "status" => Ok(json!({
                "ok": true,
                "action": "status",
                "gas_abilities": self.gas.abilities.len(),
                "gas_active_tags": self.gas.active_tags(),
                "state_tree": self.state_tree.name,
                "crowd_agents": self.crowd.px.len(),
            })),
            other => Err(format!("unknown gameplay_systems action '{other}'")),
        }
    }

    /// 8. Sentience-Interactive ETAS Protocol v11 Tickless Event-Time Authoritative Networking.
    pub fn handle_etas_network(&mut self, args: &Value) -> Result<Value, String> {
        let action = arg_str(args, "action").unwrap_or("status");
        match action {
            "ingest_and_resolve" => {
                let client_id = arg_u32(args, "client_id", 1);
                let entity_id = arg_u32(args, "entity_id", 1);
                let arrival_ms = arg_i64(args, "arrival_ms", 50);
                let claimed_ms = arg_i64(args, "claimed_ms", arrival_ms - 2);
                let frontier_ms = arg_i64(args, "frontier_ms", arrival_ms + 5);
                let kind = arg_str(args, "kind").unwrap_or("move");
                let client_action = match kind.trim().to_ascii_lowercase().as_str() {
                    "fire" => {
                        let view_ms = arg_i64(args, "view_ms", claimed_ms);
                        let target_entity = arg_u32(args, "target_entity", 2);
                        let aim_dir_mm = arg_i64_vec3(args, "aim_dir_mm", [0, 0, 1_000]);
                        EtasClientAction::Fire {
                            view_time: ViewTime::from_millis(view_ms),
                            target_entity,
                            aim_dir_mm,
                        }
                    }
                    "world_edit" => {
                        let cell_hilbert = arg_u64(args, "cell_hilbert", 0);
                        let delta_mm = arg_i64(args, "delta_mm", 100)
                            .clamp(i64::from(i32::MIN), i64::from(i32::MAX))
                            as i32;
                        EtasClientAction::WorldEdit {
                            cell_hilbert,
                            delta_mm,
                        }
                    }
                    _ => {
                        let vel_mm_s = arg_i64_vec3(args, "vel_mm_s", [2_000, 0, 0]);
                        EtasClientAction::Move {
                            vel: VelMmS::new(vel_mm_s[0], vel_mm_s[1], vel_mm_s[2]),
                        }
                    }
                };
                let seq = self.next_etas_seq();
                let pkt = EtasInputPacket {
                    client_id,
                    entity_id,
                    seq,
                    claimed_time: ClaimedTime::from_millis(claimed_ms),
                    action: client_action,
                };
                let judged = self
                    .etas_server
                    .ingest_packet(WireTime::from_millis(arrival_ms), pkt);
                let resolved = self
                    .etas_server
                    .resolve_up_to(EventTime::from_millis(frontier_ms));
                Ok(json!({
                    "ok": true,
                    "action": "ingest_and_resolve",
                    "protocol_version": ETAS_PROTOCOL_VERSION,
                    "seq": seq,
                    "judged_ns": judged.get(),
                    "resolved_count": resolved.len(),
                    "resolved": resolved,
                    "replay_digest_hex": self.etas_server.decision_log.replay_digest_hex(),
                }))
            }
            "seal_roundtrip" => {
                let payload = arg_str(args, "payload").unwrap_or("etas-v12-frame");
                let session_key = random_bytes_32();
                let server_id = ServerIdentityKey::generate();
                let c_priv = random_bytes_32();
                let s_priv = random_bytes_32();
                let dh_ee = x25519_diffie_hellman(&c_priv, &x25519_public_key(&s_priv))
                    .map_err(|e| e.to_string())?;
                let dh_es = server_id
                    .dh(&x25519_public_key(&c_priv))
                    .map_err(|e| e.to_string())?;
                let cn = random_bytes_32();
                let sn = random_bytes_32();
                let sid = u64::from(self.next_etas_seq()).max(1);
                let transcript = sha256_transcript(&[&cn, &sn, &server_id.public_key()]);
                let mut client_cipher = SessionCipher::derive(
                    true,
                    &session_key,
                    &dh_ee,
                    &dh_es,
                    &server_id.public_key(),
                    &cn,
                    &sn,
                    sid,
                    &transcript,
                );
                let mut server_cipher = SessionCipher::derive(
                    false,
                    &session_key,
                    &dh_ee,
                    &dh_es,
                    &server_id.public_key(),
                    &cn,
                    &sn,
                    sid,
                    &transcript,
                );
                let (nonce, sealed) = client_cipher
                    .seal_packet(ETAS_PROTOCOL_VERSION, payload.as_bytes())
                    .map_err(|e| e.to_string())?;
                let opened_payload = server_cipher
                    .open_packet(ETAS_PROTOCOL_VERSION, nonce, &sealed)
                    .map_err(|e| e.to_string())?;
                let verified = opened_payload == payload.as_bytes();
                Ok(json!({
                    "ok": true,
                    "action": "seal_roundtrip",
                    "protocol_version": ETAS_PROTOCOL_VERSION,
                    "sealed_bytes": sealed.len(),
                    "nonce": nonce,
                    "payload_len": opened_payload.len(),
                    "verified": verified,
                }))
            }
            "shard_handoff" => {
                let entity_id = arg_u32(args, "entity_id", 100);
                let from_shard = arg_u32(args, "from_shard", self.etas_shards.shard_id.0);
                let to_shard = arg_u32(args, "to_shard", 2);
                let epoch = arg_u64(args, "epoch", self.etas_shards.epoch.0 + 1);
                let pos_mm = arg_i64_vec3(args, "pos_mm", [1_000, 0, 2_000]);
                let vel_mm_s = arg_i64_vec3(args, "vel_mm_s", [500, 0, 0]);
                let handoff = EtasEntityHandoff {
                    entity_id,
                    from_shard: EtasShardId(from_shard),
                    to_shard: EtasShardId(to_shard),
                    epoch: EtasEpoch(epoch),
                    pos: PosMm::new(pos_mm[0], pos_mm[1], pos_mm[2]),
                    vel: VelMmS::new(vel_mm_s[0], vel_mm_s[1], vel_mm_s[2]),
                };
                self.etas_shards.commit_handoff(handoff)?;
                Ok(json!({
                    "ok": true,
                    "action": "shard_handoff",
                    "entity_id": entity_id,
                    "from_shard": from_shard,
                    "to_shard": to_shard,
                    "shard_epoch": self.etas_shards.epoch.0,
                    "owned_entities": self.etas_shards.owned_entities.len(),
                }))
            }
            "hilbert_zone" => {
                let face = arg_u64(args, "face", 0) as u8;
                let order = (arg_u64(args, "order", 6) as u8).min(30);
                let i = arg_u32(args, "i", 4);
                let j = arg_u32(args, "j", 7);
                let hilbert = face_ij_to_hilbert(order, i, j);
                let (ri, rj) = hilbert_to_face_ij(order, hilbert);
                let cell = EtasCellId::new(face, order, hilbert)?;
                let zone = self
                    .etas_zones
                    .lookup(cell)
                    .map(|(sid, tag)| json!({ "shard_id": sid.0, "zone_tag": tag }));
                Ok(json!({
                    "ok": true,
                    "action": "hilbert_zone",
                    "face": face,
                    "order": order,
                    "hilbert": hilbert,
                    "roundtrip_ij": [ri, rj],
                    "zone": zone,
                }))
            }
            "custody_move" => {
                let item_id = arg_u64(args, "item_id", 1);
                let from = parse_custodian(arg_str(args, "from").unwrap_or("world"));
                let to = parse_custodian(arg_str(args, "to").unwrap_or("player:1"));
                let judged_ms = arg_i64(args, "judged_ms", 100);
                let client_id = arg_u32(args, "client_id", 1);
                let seq = args
                    .get("seq")
                    .and_then(Value::as_u64)
                    .map(|v| v as u32)
                    .unwrap_or_else(|| self.next_etas_seq());
                let mv = EtasCustodyMove {
                    key: EtasDecisionKey {
                        judged_time: EventTime::from_millis(judged_ms),
                        client_id,
                        seq,
                    },
                    item_id,
                    from,
                    to,
                };
                let outcome = self.etas_custody.apply_move(mv);
                Ok(json!({
                    "ok": true,
                    "action": "custody_move",
                    "item_id": item_id,
                    "seq": seq,
                    "outcome": outcome,
                    "current_owner": self.etas_custody.owner_of(item_id),
                }))
            }
            "status" => Ok(json!({
                "ok": true,
                "action": "status",
                "protocol_version": ETAS_PROTOCOL_VERSION,
                "judging_window_ns": self.etas_server.timing.judging_window.get(),
                "rewind_cap_ns": self.etas_server.timing.rewind_cap.get(),
                "decisions_logged": self.etas_server.decision_log.len(),
                "replay_digest_hex": self.etas_server.decision_log.replay_digest_hex(),
                "shard_id": self.etas_shards.shard_id.0,
                "shard_epoch": self.etas_shards.epoch.0,
                "zone_count": self.etas_zones.len(),
            })),
            other => Err(format!("unknown etas_network action '{other}'")),
        }
    }

    /// 9. Unreal-Insights-Class Frame Profiler (ring buffer, percentiles, Chrome Trace & CSV).
    pub fn handle_insights_profiler(&mut self, args: &Value) -> Result<Value, String> {
        let action = arg_str(args, "action").unwrap_or("status");
        match action {
            "capture_frame" => {
                let count = arg_u64(args, "count", 1).clamp(1, 240);
                let entity_count = arg_usize(args, "entity_count", 1200);
                let preset = arg_str(args, "preset").unwrap_or("DefaultIde");
                let start_idx = self.profiler.latest().map_or(0, |f| f.frame_index + 1);
                for offset in 0..count {
                    self.profiler
                        .record_synthetic_frame(start_idx + offset, entity_count, preset);
                }
                Ok(json!({
                    "ok": true,
                    "action": "capture_frame",
                    "captured": count,
                    "frames_buffered": self.profiler.frames().len(),
                    "latest": self.profiler.latest(),
                }))
            }
            "summary" => Ok(json!({
                "ok": true,
                "action": "summary",
                "summary": self.profiler.summary(),
            })),
            "export_chrome_trace" => {
                let trace_json = self.profiler.export_chrome_trace_json();
                Ok(json!({
                    "ok": true,
                    "action": "export_chrome_trace",
                    "bytes": trace_json.len(),
                    "frames": self.profiler.frames().len(),
                    "trace_json": trace_json,
                }))
            }
            "export_csv" => {
                let csv = self.profiler.export_csv();
                Ok(json!({
                    "ok": true,
                    "action": "export_csv",
                    "bytes": csv.len(),
                    "rows": self.profiler.frames().len(),
                    "csv": csv,
                }))
            }
            "status" => Ok(json!({
                "ok": true,
                "action": "status",
                "frames_captured": self.profiler.frames().len(),
                "summary": self.profiler.summary(),
            })),
            other => Err(format!("unknown insights_profiler action '{other}'")),
        }
    }

    /// 10. Built-In Starter Content Vault (12 PBR materials, 10 procedural meshes, 5 genre templates).
    pub fn handle_starter_vault(
        &mut self,
        args: &Value,
        scene: Option<&mut UnifiedScene>,
    ) -> Result<Value, String> {
        let action = arg_str(args, "action").unwrap_or("status");
        match action {
            "list_materials" => {
                let query = arg_str(args, "query").unwrap_or("");
                let mats = self.vault.search_materials(query);
                Ok(json!({
                    "ok": true,
                    "action": "list_materials",
                    "count": mats.len(),
                    "materials": mats,
                }))
            }
            "generate_mesh" => {
                let kind = ProceduralMeshKind::from_str_lossy(
                    arg_str(args, "kind").unwrap_or("sci_fi_crate"),
                );
                let mesh = StarterContentVault::generate_mesh(kind);
                Ok(json!({
                    "ok": true,
                    "action": "generate_mesh",
                    "kind": kind.id(),
                    "label": kind.label(),
                    "vertex_count": mesh.positions.len(),
                    "triangle_count": mesh.indices.len() / 3,
                    "bounds_min": mesh.bounds_min,
                    "bounds_max": mesh.bounds_max,
                }))
            }
            "spawn_mesh" => {
                let scene = scene.ok_or_else(|| {
                    "spawn_mesh requires an active UnifiedScene".to_string()
                })?;
                let kind = ProceduralMeshKind::from_str_lossy(
                    arg_str(args, "kind").unwrap_or("sci_fi_crate"),
                );
                let name = arg_str(args, "name").unwrap_or_else(|| kind.label());
                let position = arg_vec3(args, "position", [0.0, 0.0, 0.0]);
                let scale = arg_vec3(args, "scale", [1.0, 1.0, 1.0]);
                let mesh = StarterContentVault::generate_mesh(kind);
                let id = scene.spawn(name);
                if let Some(ent) = scene.get_mut(id) {
                    ent.transform.translation = position;
                    ent.transform.scale = scale;
                    ent.mesh = Some(MeshRef {
                        asset_path: "primitive:cube".to_string(),
                        asset_id: Some(format!("vault:{}", kind.id())),
                        bounds_min: mesh.bounds_min,
                        bounds_max: mesh.bounds_max,
                        ..Default::default()
                    });
                    ent.tags.insert("starter_vault".to_string());
                }
                Ok(json!({
                    "ok": true,
                    "action": "spawn_mesh",
                    "entity_id": id.0,
                    "name": name,
                    "kind": kind.id(),
                    "vertex_count": mesh.positions.len(),
                    "triangle_count": mesh.indices.len() / 3,
                }))
            }
            "load_template" => {
                let kind = GenreTemplateKind::from_str_lossy(
                    arg_str(args, "template").unwrap_or("fps_arena"),
                );
                let bp = StarterContentVault::generate_genre_template(kind);
                let mut spawned_entity_ids = Vec::new();
                if let Some(scene) = scene {
                    for item in &bp.entities {
                        let id = scene.spawn(item.name.clone());
                        if let Some(ent) = scene.get_mut(id) {
                            ent.transform.translation = item.position;
                            ent.transform.scale = item.scale;
                            ent.mesh = Some(MeshRef {
                                asset_path: "primitive:cube".to_string(),
                                asset_id: Some(format!("vault:{}", item.mesh_kind.id())),
                                ..Default::default()
                            });
                            ent.tags.insert("starter_template".to_string());
                        }
                        spawned_entity_ids.push(id.0);
                    }
                }
                Ok(json!({
                    "ok": true,
                    "action": "load_template",
                    "template": bp.kind.id(),
                    "name": bp.name,
                    "description": bp.description,
                    "recommended_preset": bp.recommended_preset,
                    "entity_count": bp.entities.len(),
                    "spawned_entity_ids": spawned_entity_ids,
                }))
            }
            "status" => Ok(json!({
                "ok": true,
                "action": "status",
                "material_count": self.vault.materials.len(),
                "mesh_count": self.vault.meshes.len(),
                "template_count": self.vault.templates.len(),
            })),
            other => Err(format!("unknown starter_vault action '{other}'")),
        }
    }

    /// 11. Cross-Platform Export Preflight & Staged Build Packaging.
    pub fn handle_platform_export(&mut self, args: &Value) -> Result<Value, String> {
        let action = arg_str(args, "action").unwrap_or("status");
        match action {
            "preflight" => {
                let cfg = parse_export_config(args);
                let checks = PlatformExporter::preflight(&cfg);
                let all_passed = checks.iter().all(|c| c.passed);
                let build_command = PlatformExporter::build_command(&cfg);
                Ok(json!({
                    "ok": true,
                    "action": "preflight",
                    "all_passed": all_passed,
                    "target": cfg.target.id(),
                    "build_command": build_command,
                    "checks": checks,
                }))
            }
            "stage_export" => {
                let cfg = parse_export_config(args);
                let report = PlatformExporter::stage_export(&cfg)?;
                Ok(json!({
                    "ok": true,
                    "action": "stage_export",
                    "report": report,
                }))
            }
            "list_targets" => {
                let targets: Vec<Value> = ExportTargetPlatform::ALL
                    .iter()
                    .map(|t| {
                        json!({
                            "id": t.id(),
                            "display_name": t.display_name(),
                            "target_triple": t.target_triple(),
                            "gpu_api": t.gpu_api(),
                            "texture_compression": t.texture_compression(),
                            "audio_codec": t.audio_codec(),
                            "executable_ext": t.executable_ext(),
                            "archive_ext": t.archive_ext(),
                            "supports_hardware_ray_tracing": t.supports_hardware_ray_tracing(),
                        })
                    })
                    .collect();
                Ok(json!({
                    "ok": true,
                    "action": "list_targets",
                    "targets": targets,
                }))
            }
            "status" => {
                let target_ids: Vec<&'static str> =
                    ExportTargetPlatform::ALL.iter().map(|t| t.id()).collect();
                Ok(json!({
                    "ok": true,
                    "action": "status",
                    "supported_targets": target_ids.len(),
                    "target_ids": target_ids,
                }))
            }
            other => Err(format!("unknown platform_export action '{other}'")),
        }
    }

    fn next_etas_seq(&mut self) -> u32 {
        let seq = self.etas_seq;
        self.etas_seq = self.etas_seq.wrapping_add(1).max(1);
        seq
    }
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn arg_f32(args: &Value, key: &str, default: f32) -> f32 {
    args.get(key)
        .and_then(Value::as_f64)
        .map_or(default, |v| v as f32)
}

fn arg_u32(args: &Value, key: &str, default: u32) -> u32 {
    args.get(key)
        .and_then(Value::as_u64)
        .map_or(default, |v| v as u32)
}

fn arg_u64(args: &Value, key: &str, default: u64) -> u64 {
    args.get(key).and_then(Value::as_u64).unwrap_or(default)
}

fn arg_usize(args: &Value, key: &str, default: usize) -> usize {
    args.get(key)
        .and_then(Value::as_u64)
        .map_or(default, |v| v as usize)
}

fn arg_i64(args: &Value, key: &str, default: i64) -> i64 {
    args.get(key).and_then(Value::as_i64).unwrap_or(default)
}

fn arg_bool(args: &Value, key: &str, default: bool) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn arg_vec2(args: &Value, key: &str, default: [f32; 2]) -> [f32; 2] {
    let Some(arr) = args.get(key).and_then(Value::as_array) else {
        return default;
    };
    if arr.len() < 2 {
        return default;
    }
    [
        arr[0].as_f64().map_or(default[0], |v| v as f32),
        arr[1].as_f64().map_or(default[1], |v| v as f32),
    ]
}

fn arg_vec3(args: &Value, key: &str, default: [f32; 3]) -> [f32; 3] {
    let Some(arr) = args.get(key).and_then(Value::as_array) else {
        return default;
    };
    if arr.len() < 3 {
        return default;
    }
    [
        arr[0].as_f64().map_or(default[0], |v| v as f32),
        arr[1].as_f64().map_or(default[1], |v| v as f32),
        arr[2].as_f64().map_or(default[2], |v| v as f32),
    ]
}

fn arg_i64_vec3(args: &Value, key: &str, default: [i64; 3]) -> [i64; 3] {
    let Some(arr) = args.get(key).and_then(Value::as_array) else {
        return default;
    };
    if arr.len() < 3 {
        return default;
    }
    [
        arr[0].as_i64().unwrap_or(default[0]),
        arr[1].as_i64().unwrap_or(default[1]),
        arr[2].as_i64().unwrap_or(default[2]),
    ]
}

fn parse_mrq_aov_passes(args: &Value) -> Vec<MrqAovPass> {
    let Some(arr) = args.get("aov_passes").and_then(Value::as_array) else {
        return vec![
            MrqAovPass::Beauty,
            MrqAovPass::Depth,
            MrqAovPass::WorldNormal,
        ];
    };
    let passes: Vec<MrqAovPass> = arr
        .iter()
        .filter_map(Value::as_str)
        .map(|s| match s.trim().to_ascii_lowercase().as_str() {
            "depth" => MrqAovPass::Depth,
            "normal" | "world_normal" => MrqAovPass::WorldNormal,
            "albedo" => MrqAovPass::Albedo,
            "roughness" => MrqAovPass::Roughness,
            "motion" | "motion_vectors" => MrqAovPass::MotionVectors,
            "cryptomatte" => MrqAovPass::Cryptomatte,
            _ => MrqAovPass::Beauty,
        })
        .collect();
    if passes.is_empty() {
        vec![MrqAovPass::Beauty]
    } else {
        passes
    }
}

fn parse_custodian(spec: &str) -> EtasCustodian {
    let norm = spec.trim().to_ascii_lowercase();
    if let Some(id_str) = norm.strip_prefix("player:") {
        let id = id_str.parse::<u32>().unwrap_or(1);
        EtasCustodian::Player(id)
    } else if let Some(id_str) = norm.strip_prefix("shard:") {
        let id = id_str.parse::<u32>().unwrap_or(1);
        EtasCustodian::Shard(EtasShardId(id))
    } else {
        EtasCustodian::WorldService
    }
}

fn parse_export_config(args: &Value) -> ExportConfig {
    let target = ExportTargetPlatform::from_str_lossy(
        arg_str(args, "target").unwrap_or("windows-x64"),
    );
    let output_dir = arg_str(args, "output_dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::temp_dir().join(format!("aether_export_{}", target.id()))
        });
    ExportConfig {
        project_name: arg_str(args, "project_name")
            .unwrap_or("AetherGame")
            .to_string(),
        bundle_id: arg_str(args, "bundle_id")
            .unwrap_or("com.aether.game")
            .to_string(),
        version: arg_str(args, "version").unwrap_or("0.1.0").to_string(),
        target,
        release_mode: arg_bool(args, "release_mode", true),
        include_symbols: arg_bool(args, "include_symbols", false),
        enable_ray_tracing: arg_bool(args, "enable_ray_tracing", false),
        output_dir,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_eleven_unreal_suite_and_etas_handlers_work_end_to_end() {
        let mut state = UnrealSuiteState::default();
        let mut scene = UnifiedScene::new("unreal_suite_e2e");

        // 1. Chaos Destruction (Voronoi, Cloth, Soft-Body, Vehicle, Spawn Shards)
        let r = state
            .handle_chaos_destruction(
                &json!({ "action": "create_structure", "material": "glass", "cell_count": 16 }),
                None,
            )
            .expect("create_structure");
        assert_eq!(r["ok"], true);
        let r = state
            .handle_chaos_destruction(
                &json!({ "action": "apply_impact", "point": [0.0, 1.5, 0.0], "radius": 3.0, "impulse": 500.0 }),
                None,
            )
            .expect("apply_impact");
        assert!(r["newly_detached"].as_u64().unwrap_or(0) > 0);
        let r = state
            .handle_chaos_destruction(&json!({ "action": "step", "steps": 5 }), None)
            .expect("step");
        assert_eq!(r["ok"], true);
        let r = state
            .handle_chaos_destruction(
                &json!({ "action": "step_cloth", "steps": 3, "tear_vertex": 35 }),
                None,
            )
            .expect("step_cloth");
        assert!(r["torn_count"].as_u64().unwrap_or(0) > 0);
        let r = state
            .handle_chaos_destruction(&json!({ "action": "step_soft_body", "steps": 5 }), None)
            .expect("step_soft_body");
        assert_eq!(r["ok"], true);
        let r = state
            .handle_chaos_destruction(
                &json!({ "action": "step_vehicle", "preset": "formula", "steps": 20, "throttle": 1.0 }),
                None,
            )
            .expect("step_vehicle");
        assert!(r["telemetry"]["speed_kmh"].as_f64().unwrap_or(0.0) > 0.0);
        let r = state
            .handle_chaos_destruction(
                &json!({ "action": "spawn_shards", "max_shards": 6 }),
                Some(&mut scene),
            )
            .expect("spawn_shards");
        assert!(r["spawned_count"].as_u64().unwrap_or(0) > 0);
        assert_eq!(
            state
                .handle_chaos_destruction(&json!({ "action": "status" }), None)
                .expect("chaos status")["ok"],
            true
        );

        // 2. MetaHuman Creator
        assert_eq!(
            state
                .handle_metahuman_creator(
                    &json!({ "action": "load_archetype", "archetype": "cyberpunk_runner" }),
                    None,
                )
                .expect("load_archetype")["bone_count"],
            24
        );
        assert_eq!(
            state
                .handle_metahuman_creator(
                    &json!({ "action": "blend_dna", "archetype_a": "heroic_knight", "archetype_b": "elder_sage", "t": 0.4 }),
                    None,
                )
                .expect("blend_dna")["ok"],
            true
        );
        let r = state
            .handle_metahuman_creator(
                &json!({ "action": "set_expression", "expression": "smile" }),
                None,
            )
            .expect("set_expression");
        assert!(r["active_facs_count"].as_u64().unwrap_or(0) >= 4);
        assert_eq!(
            state
                .handle_metahuman_creator(
                    &json!({ "action": "synthesize", "height_cm": 185.0 }),
                    None,
                )
                .expect("synthesize")["ok"],
            true
        );
        assert_eq!(
            state
                .handle_metahuman_creator(
                    &json!({ "action": "spawn_into_scene", "position": [1.0, 0.0, 2.0] }),
                    Some(&mut scene),
                )
                .expect("spawn_into_scene")["ok"],
            true
        );
        assert_eq!(
            state
                .handle_metahuman_creator(&json!({ "action": "status" }), None)
                .expect("metahuman status")["ok"],
            true
        );

        // 3. Hair Groom
        assert_eq!(
            state
                .handle_hair_groom(&json!({ "action": "load_preset", "preset": "ponytail" }))
                .expect("hair load_preset")["ok"],
            true
        );
        assert_eq!(
            state
                .handle_hair_groom(&json!({ "action": "step_sim", "steps": 4 }))
                .expect("hair step_sim")["ok"],
            true
        );
        let r = state
            .handle_hair_groom(&json!({ "action": "pack_gpu" }))
            .expect("hair pack_gpu");
        assert!(r["gpu_vertex_count"].as_u64().unwrap_or(0) > 0);
        assert_eq!(
            state
                .handle_hair_groom(&json!({ "action": "status" }))
                .expect("hair status")["ok"],
            true
        );

        // 4. Control Rig & Motion Matching
        assert_eq!(
            state
                .handle_control_rig(&json!({ "action": "load_preset", "preset": "rifle_aiming" }))
                .expect("rig load_preset")["ok"],
            true
        );
        assert_eq!(
            state
                .handle_control_rig(&json!({ "action": "solve_ik", "effector": "Hand_R", "target_pos": [0.2, 1.4, 0.35], "iterations": 6 }))
                .expect("rig solve_ik")["ok"],
            true
        );
        let r = state
            .handle_control_rig(
                &json!({ "action": "query_motion_match", "velocity_xz": [0.0, 5.5] }),
            )
            .expect("query_motion_match");
        assert_eq!(r["clip"], "RunFwd");
        assert_eq!(
            state
                .handle_control_rig(&json!({ "action": "status" }))
                .expect("rig status")["ok"],
            true
        );

        // 5. Cinematics & MRQ
        assert_eq!(
            state
                .handle_cinematics_mrq(&json!({ "action": "load_preset", "preset": "car_chase" }))
                .expect("cine load_preset")["ok"],
            true
        );
        assert_eq!(
            state
                .handle_cinematics_mrq(&json!({ "action": "evaluate", "time_s": 3.5 }))
                .expect("cine evaluate")["ok"],
            true
        );
        assert_eq!(
            state
                .handle_cinematics_mrq(&json!({
                    "action": "enqueue_mrq",
                    "job_name": "e2e_shot",
                    "width": 16,
                    "height": 9,
                    "start_frame": 0,
                    "end_frame": 1,
                    "temporal_samples": 1,
                    "spatial_samples": 1,
                    "format": "ppm"
                }))
                .expect("enqueue_mrq")["pending_jobs"],
            1
        );
        let r = state
            .handle_cinematics_mrq(&json!({ "action": "run_mrq" }))
            .expect("run_mrq");
        assert_eq!(r["frames_rendered"], 2);
        assert_eq!(
            state
                .handle_cinematics_mrq(&json!({ "action": "status" }))
                .expect("cine status")["ok"],
            true
        );

        // 6. MetaSounds DSP
        assert_eq!(
            state
                .handle_metasounds_dsp(&json!({ "action": "load_preset", "preset": "granular_wind" }))
                .expect("ms load_preset")["ok"],
            true
        );
        let r = state
            .handle_metasounds_dsp(
                &json!({ "action": "render_stereo", "sample_rate": 24000, "duration_s": 0.05 }),
            )
            .expect("ms render_stereo");
        assert_eq!(r["frames"], 1200);
        assert_eq!(
            state
                .handle_metasounds_dsp(&json!({ "action": "status" }))
                .expect("ms status")["ok"],
            true
        );

        // 7. Gameplay Systems (GAS, StateTree, Mass Crowd)
        let r = state
            .handle_gameplay_systems(
                &json!({ "action": "activate_ability", "ability_id": "Fireball", "now_s": 0.0 }),
            )
            .expect("activate_ability");
        assert_eq!(r["report"]["activated"], true);
        assert_eq!(
            state
                .handle_gameplay_systems(&json!({ "action": "tick_gas", "dt": 1.0, "now_s": 1.0 }))
                .expect("tick_gas")["ok"],
            true
        );
        let r = state
            .handle_gameplay_systems(
                &json!({ "action": "eval_state_tree", "tags": ["Perception.EnemyVisible"] }),
            )
            .expect("eval_state_tree");
        assert_eq!(r["report"]["active_task"], "SuppressiveFire");
        let r = state
            .handle_gameplay_systems(
                &json!({ "action": "step_crowd", "agent_count": 512, "dt": 0.016 }),
            )
            .expect("step_crowd");
        assert_eq!(r["stats"]["agent_count"], 512);
        assert_eq!(
            state
                .handle_gameplay_systems(&json!({ "action": "status" }))
                .expect("gameplay status")["ok"],
            true
        );

        // 8. ETAS Protocol v11 Tickless Networking
        let r = state
            .handle_etas_network(&json!({
                "action": "ingest_and_resolve",
                "kind": "fire",
                "client_id": 1,
                "entity_id": 1,
                "target_entity": 2,
                "arrival_ms": 50,
                "claimed_ms": 48,
                "view_ms": 48,
                "aim_dir_mm": [0, 0, 1000]
            }))
            .expect("etas ingest_and_resolve");
        assert_eq!(r["protocol_version"], ETAS_PROTOCOL_VERSION);
        assert_eq!(r["resolved_count"], 1);
        let r = state
            .handle_etas_network(
                &json!({ "action": "seal_roundtrip", "payload": "hello-etas-v11" }),
            )
            .expect("etas seal_roundtrip");
        assert_eq!(r["verified"], true);
        assert_eq!(
            state
                .handle_etas_network(&json!({ "action": "shard_handoff", "entity_id": 100, "from_shard": 1, "to_shard": 2 }))
                .expect("etas shard_handoff")["ok"],
            true
        );
        let r = state
            .handle_etas_network(
                &json!({ "action": "hilbert_zone", "face": 0, "order": 6, "i": 3, "j": 5 }),
            )
            .expect("etas hilbert_zone");
        assert_eq!(r["roundtrip_ij"], json!([3, 5]));
        let r = state
            .handle_etas_network(&json!({ "action": "custody_move", "item_id": 1, "from": "world", "to": "player:7", "seq": 99 }))
            .expect("etas custody_move");
        assert_eq!(r["outcome"], "Applied");
        let r_dup = state
            .handle_etas_network(&json!({ "action": "custody_move", "item_id": 1, "from": "world", "to": "player:7", "seq": 99 }))
            .expect("etas custody_move dup");
        assert_eq!(r_dup["outcome"], "DuplicateIdempotent");
        assert_eq!(
            state
                .handle_etas_network(&json!({ "action": "status" }))
                .expect("etas status")["ok"],
            true
        );

        // 9. Insights Profiler
        assert_eq!(
            state
                .handle_insights_profiler(
                    &json!({ "action": "capture_frame", "count": 5, "preset": "Cinematics" }),
                )
                .expect("capture_frame")["frames_buffered"],
            5
        );
        assert_eq!(
            state
                .handle_insights_profiler(&json!({ "action": "summary" }))
                .expect("profiler summary")["summary"]["frames_captured"],
            5
        );
        let r = state
            .handle_insights_profiler(&json!({ "action": "export_chrome_trace" }))
            .expect("export_chrome_trace");
        assert!(r["bytes"].as_u64().unwrap_or(0) > 20);
        let r = state
            .handle_insights_profiler(&json!({ "action": "export_csv" }))
            .expect("export_csv");
        assert_eq!(r["rows"], 5);
        assert_eq!(
            state
                .handle_insights_profiler(&json!({ "action": "status" }))
                .expect("profiler status")["ok"],
            true
        );

        // 10. Starter Content Vault
        let r = state
            .handle_starter_vault(&json!({ "action": "list_materials", "query": "steel" }), None)
            .expect("list_materials");
        assert!(r["count"].as_u64().unwrap_or(0) >= 1);
        let r = state
            .handle_starter_vault(&json!({ "action": "generate_mesh", "kind": "pine_tree" }), None)
            .expect("generate_mesh");
        assert!(r["triangle_count"].as_u64().unwrap_or(0) > 0);
        assert_eq!(
            state
                .handle_starter_vault(
                    &json!({ "action": "spawn_mesh", "kind": "sci_fi_crate", "position": [2.0, 0.0, 0.0] }),
                    Some(&mut scene),
                )
                .expect("spawn_mesh")["ok"],
            true
        );
        let r = state
            .handle_starter_vault(
                &json!({ "action": "load_template", "template": "fps_arena" }),
                Some(&mut scene),
            )
            .expect("load_template");
        assert!(r["entity_count"].as_u64().unwrap_or(0) >= 6);
        assert_eq!(
            state
                .handle_starter_vault(&json!({ "action": "status" }), None)
                .expect("vault status")["ok"],
            true
        );

        // 11. Platform Export
        let stage_dir = std::env::temp_dir().join(format!(
            "aether_unreal_suite_export_e2e_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&stage_dir);

        let r = state
            .handle_platform_export(&json!({ "action": "list_targets" }))
            .expect("list_targets");
        assert_eq!(r["targets"].as_array().map(Vec::len), Some(6));
        let r = state
            .handle_platform_export(&json!({
                "action": "preflight",
                "target": "webgpu-wasm",
                "project_name": "AetherSuiteDemo",
                "bundle_id": "com.aether.suitedemo",
                "version": "1.0.0"
            }))
            .expect("preflight");
        assert_eq!(r["all_passed"], true);
        let r = state
            .handle_platform_export(&json!({
                "action": "stage_export",
                "target": "webgpu-wasm",
                "project_name": "AetherSuiteDemo",
                "bundle_id": "com.aether.suitedemo",
                "version": "1.0.0",
                "output_dir": stage_dir.to_string_lossy()
            }))
            .expect("stage_export");
        assert_eq!(r["report"]["ok"], true);
        assert_eq!(
            state
                .handle_platform_export(&json!({ "action": "status" }))
                .expect("export status")["ok"],
            true
        );

        let _ = std::fs::remove_dir_all(&stage_dir);
    }
}
