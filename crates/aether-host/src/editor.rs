//! Phase 3 Editor & AI-Agent-First Backend Integration (`EditorState`).
//!
//! Unifies `SceneGraph` + `UndoStack`, `LogicGraph` Blueprints, `Sequencer` cutscenes,
//! `TerrainSystem` + `FoliageField`, `MorphTargetRig` + `AnimStateMachine` + `BehaviorTree` +
//! `AiPerception`, `CharacterController` + `JointSolver` + `VehicleRig` + CCD + Fracture,
//! `GpuParticleConfig` + `WaterWakeSim`, `HrtfSpatializer` + `AcousticWorld` + `AudioMixer` +
//! IMA-ADPCM, `NetSession`, `UiLayoutEngine` + `LocaleTable` + `ColorblindMode`,
//! BC7 + `.apak` Standalone Game Packaging, and Live Telemetry Profiling.

use aether_core::world_doc::{
    EntityId, MaterialGraphDef, MaterialShaderModel, MeshRef, UnifiedEntity, UnifiedScene,
};
use aether_core::{
    decode_ima_adpcm, encode_ima_adpcm, fracture_box_mesh, lock_feet_to_ground, ccd_sweep_sphere,
    AcousticWorld, AiPerception, AnimChannel, AnimStateMachine, AnimTransition, AnimationClip,
    AudioCue, AudioMixer, BehaviorTree, Blackboard, BtNode, CameraKeyframe, ChannelValues,
    CharacterController, ClientInput, ColorblindMode, CompareOp, EditorCommand, EntityNode,
    EventCue, FocusDir, HrtfSpatializer, InputSystem, Interpolation, Joint, JointConstraint,
    JointKind, JointSolver, LogicAction, LogicContext, LogicGraph, LogicNodeKind, LogicTrigger,
    MathOpKind, MixerBus, MorphTargetRig, NetSession, ObstacleAabb, PrefabDef, PrefabNodeSpec,
    PrefabOverride, QuantizedDelta, ReplicatedEntity, ReverbZone, SceneGraph, SensorConfig,
    Sequencer, Skeleton, UiLayoutEngine, UiNode, UiNodeKind, UndoStack, VehicleRig, WeatherCue,
    Anchor,
};
use aether_render::{
    compile_material_graph, compress_rgb_f32_to_bc6h_ufloat, compress_rgba_to_bc7_mode6,
    cook_audio_bytes, find_windows_dxc_exe, ApakReader, ApakWriter, Camera, FoliageField,
    FoliageInstance, GpuParticleConfig, MaterialCompileTarget, MaterialEdge, MaterialGraph,
    MaterialNode, MaterialNodeKind, MaterialShadingModel, PlatformTarget,
    PrecompiledShaderBundle, Renderer, TerrainSystem, WaterWakeSim, MAX_GPU_PARTICLES,
};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{compiler_fence, Ordering};
use std::time::Instant;

/// Audio asset input passed into `.apak` cooking during `native_cook_and_package`.
#[derive(Clone, Debug)]
pub struct CookableAudioClip {
    pub name: String,
    pub ext: String,
    pub raw_bytes: Option<Vec<u8>>,
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
}

/// Full editor and gameplay subsystem state embedded in `NativeAgentSession`.
pub struct EditorState {
    pub scene: SceneGraph,
    pub undo: UndoStack,
    pub selected_entity: Option<u32>,
    pub blueprint: LogicGraph,
    pub input: InputSystem,
    pub ui_hud: UiLayoutEngine,
    pub sequencer: Sequencer,
    pub anim_sm: AnimStateMachine,
    pub morph_rig: MorphTargetRig,
    pub behavior_tree: BehaviorTree,
    pub blackboard: Blackboard,
    pub perception: AiPerception,
    pub char_ctrl: CharacterController,
    pub joints: JointSolver,
    pub vehicle: VehicleRig,
    pub net: NetSession,
    pub acoustics: AcousticWorld,
    pub mixer: AudioMixer,
    pub terrain: Option<TerrainSystem>,
    pub foliage: Vec<FoliageInstance>,
    pub gpu_particles_count: u32,
    pub water_sim: WaterWakeSim,
    pub vram_uncompressed_bytes: u64,
    pub vram_bc7_bytes: u64,
    pub last_cpu_tick_ms: f64,
    pub anim_editor: aether_core::AnimEditorState,
    pub motion_matcher: Option<aether_core::MotionMatcher>,
    pub water_world: aether_core::WaterWorld,
    pub water_render_cfg: aether_render::WaterRenderConfig,
    pub buoyancy_body: aether_core::BuoyancyBody,
    pub pcg_graph: aether_core::PcgGraph,
    pub streaming_partition: aether_core::StreamingWorldPartition,
    pub substrate_material: aether_render::SubstrateMaterial,
    pub vfx_system: aether_render::VfxSystem,
    pub fluid_solver: aether_render::FluidGridSolver,

    // Internal bookkeeping for deterministic inspection & animation/netcode stepping
    root_id: u32,
    known_ids: BTreeSet<u32>,
    next_bp_node_id: u32,
    skeleton: Skeleton,
    net_tick: u32,
}

impl Default for EditorState {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorState {
    pub fn new() -> Self {
        let mut scene = SceneGraph::new();
        let root_id = scene.spawn("World");
        if let Some(root) = scene.get_mut(root_id) {
            root.tags.push("root".to_string());
        }
        scene.propagate_transforms();

        let mut known_ids = BTreeSet::new();
        known_ids.insert(root_id);

        // Starter Blueprint: OnTick(1) -> Branch(2) -> SetTransform(3)
        let mut blueprint = LogicGraph::new();
        blueprint.add_node(1, LogicNodeKind::OnTick);
        blueprint.add_node(2, LogicNodeKind::Branch);
        blueprint.add_node(
            3,
            LogicNodeKind::SetTransform {
                entity: root_id,
                delta_pos: [0.0, 0.0, 0.0],
            },
        );
        blueprint.add_edge(1, 2, None);
        blueprint.add_edge(2, 3, Some(true));

        // Starter HUD with localization
        let mut ui_hud = UiLayoutEngine::new();
        ui_hud.locale.insert("en", "hud.title", "Aether Engine");
        ui_hud.locale.insert("es", "hud.title", "Motor Aether");
        ui_hud.locale.insert("ja", "hud.title", "Aether Enjin");
        ui_hud.locale.insert("en", "hud.play", "Play");
        ui_hud.locale.insert("es", "hud.play", "Jugar");
        ui_hud.locale.insert("ja", "hud.play", "Purei");
        ui_hud.add_node(UiNode {
            id: 1,
            kind: UiNodeKind::Text {
                key: "hud.title".into(),
                font_size: 20.0,
            },
            anchor: Anchor::TopLeft,
            offset: [16.0, 16.0],
            size: [240.0, 32.0],
            color: [0.95, 0.97, 1.0, 1.0],
            focusable: false,
            visible: true,
        });
        ui_hud.add_node(UiNode {
            id: 2,
            kind: UiNodeKind::ProgressBar { value: 0.85 },
            anchor: Anchor::BottomLeft,
            offset: [16.0, -40.0],
            size: [220.0, 18.0],
            color: [0.22, 0.82, 0.45, 1.0],
            focusable: false,
            visible: true,
        });
        ui_hud.add_node(UiNode {
            id: 3,
            kind: UiNodeKind::Button {
                label_key: "hud.play".into(),
            },
            anchor: Anchor::BottomRight,
            offset: [-140.0, -52.0],
            size: [120.0, 36.0],
            color: [0.18, 0.56, 0.94, 1.0],
            focusable: true,
            visible: true,
        });

        // Starter Sequencer with a default 10s camera arc
        let mut sequencer = Sequencer::new();
        sequencer.camera_keys.push(CameraKeyframe {
            time: 0.0,
            pos: Vec3::new(0.0, 4.5, 11.0),
            target: Vec3::new(0.0, 1.2, 0.0),
            fov_deg: 50.0,
            aperture: 0.0,
        });
        sequencer.camera_keys.push(CameraKeyframe {
            time: 10.0,
            pos: Vec3::new(8.0, 5.5, 7.0),
            target: Vec3::new(0.0, 1.2, 0.0),
            fov_deg: 46.0,
            aperture: 1.5,
        });

        // Starter Skeleton + AnimStateMachine (Idle <-> Run)
        let skeleton = Skeleton {
            joints: vec![
                Joint {
                    name: "Hips".into(),
                    parent: None,
                    rest_translation: Vec3::new(0.0, 1.0, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "Spine".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(0.0, 0.5, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "Head".into(),
                    parent: Some(1),
                    rest_translation: Vec3::new(0.0, 0.4, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
            ],
            inverse_bind_matrices: vec![Mat4::IDENTITY; 3],
        };
        let idle_clip = AnimationClip {
            name: "Idle".into(),
            duration: 2.0,
            channels: vec![AnimChannel {
                joint_index: 0,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 1.0, 2.0],
                values: ChannelValues::Translation(vec![
                    Vec3::new(0.0, 1.0, 0.0),
                    Vec3::new(0.0, 1.04, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                ]),
            }],
        };
        let run_clip = AnimationClip {
            name: "Run".into(),
            duration: 0.8,
            channels: vec![AnimChannel {
                joint_index: 0,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 0.4, 0.8],
                values: ChannelValues::Translation(vec![
                    Vec3::new(0.0, 0.96, 0.0),
                    Vec3::new(0.0, 1.12, 0.0),
                    Vec3::new(0.0, 0.96, 0.0),
                ]),
            }],
        };
        let mut anim_sm = AnimStateMachine::new("Idle", idle_clip);
        anim_sm.add_state("Run", run_clip);
        anim_sm.add_transition(AnimTransition {
            from: "Idle".into(),
            to: "Run".into(),
            param: "speed".into(),
            threshold: 0.5,
            greater_than: true,
            crossfade_sec: 0.2,
        });
        anim_sm.add_transition(AnimTransition {
            from: "Run".into(),
            to: "Idle".into(),
            param: "speed".into(),
            threshold: 0.5,
            greater_than: false,
            crossfade_sec: 0.2,
        });

        // Starter BehaviorTree: Selector(Sequence(enemy_visible -> chase), patrol)
        let behavior_tree = BehaviorTree::new(BtNode::Selector(vec![
            BtNode::Sequence(vec![
                BtNode::Condition("enemy_visible".into()),
                BtNode::Action("pursue_target".into()),
            ]),
            BtNode::Action("patrol_route".into()),
        ]));

        // Starter JointSolver: 3-body pendulum/ragdoll chain
        let mut joints = JointSolver::new(Vec3::new(0.0, -9.81, 0.0));
        let b0 = joints.add_body(Vec3::new(0.0, 3.0, 0.0), 0.0);
        let b1 = joints.add_body(Vec3::new(0.8, 2.2, 0.0), 1.5);
        let b2 = joints.add_body(Vec3::new(1.5, 1.4, 0.0), 1.2);
        joints.add_joint(JointConstraint {
            body_a: b0,
            body_b: b1,
            anchor_a: Vec3::ZERO,
            anchor_b: Vec3::ZERO,
            kind: JointKind::Distance { rest_len: 1.0 },
        });
        joints.add_joint(JointConstraint {
            body_a: b1,
            body_b: b2,
            anchor_a: Vec3::ZERO,
            anchor_b: Vec3::ZERO,
            kind: JointKind::Hinge {
                axis: Vec3::Z,
                min_angle: -1.2,
                max_angle: 1.2,
            },
        });

        // Starter AcousticWorld with a courtyard reverb zone
        let mut acoustics = AcousticWorld::default();
        acoustics.add_zone(ReverbZone::new(Vec3::ZERO, 40.0, 0.72, 0.35));

        // Starter NetSession with local player + 1 remote NPC
        let mut net = NetSession::new(1, 60.0);
        net.upsert_entity(
            0,
            ReplicatedEntity {
                id: 1,
                pos: Vec3::new(0.0, 0.0, 0.0),
                vel: Vec3::ZERO,
                rot_yaw: 0.0,
                health: 100.0,
            },
        );
        net.upsert_entity(
            0,
            ReplicatedEntity {
                id: 2,
                pos: Vec3::new(6.0, 0.0, -4.0),
                vel: Vec3::ZERO,
                rot_yaw: 0.5,
                health: 100.0,
            },
        );

        Self {
            scene,
            undo: UndoStack::new(),
            selected_entity: Some(root_id),
            blueprint,
            input: InputSystem::default(),
            ui_hud,
            sequencer,
            anim_sm,
            morph_rig: MorphTargetRig::new(),
            behavior_tree,
            blackboard: Blackboard::default(),
            perception: AiPerception::new(SensorConfig::default()),
            char_ctrl: CharacterController::new(Vec3::new(0.0, 1.0, 0.0)),
            joints,
            vehicle: VehicleRig::new(Vec3::new(0.0, 1.2, 0.0)),
            net,
            acoustics,
            mixer: AudioMixer::new(),
            terrain: None,
            foliage: Vec::new(),
            gpu_particles_count: 0,
            water_sim: WaterWakeSim::new(64, 64, 32.0),
            vram_uncompressed_bytes: 0,
            vram_bc7_bytes: 0,
            last_cpu_tick_ms: 0.0,
            anim_editor: aether_core::AnimEditorState::new(),
            motion_matcher: None,
            water_world: aether_core::WaterWorld::with_ocean(aether_core::SeaStatePreset::CoastalSwell),
            water_render_cfg: aether_render::WaterRenderConfig::default(),
            buoyancy_body: aether_core::BuoyancyBody::default(),
            pcg_graph: aether_core::PcgGraph::preset_alpine_forest(42),
            streaming_partition: aether_core::StreamingWorldPartition::default(),
            substrate_material: aether_render::SubstrateMaterial::default(),
            vfx_system: aether_render::VfxSystem::default(),
            fluid_solver: aether_render::FluidGridSolver::default(),
            root_id,
            known_ids,
            next_bp_node_id: 4,
            skeleton,
            net_tick: 0,
        }
    }

    pub fn root_id(&self) -> u32 {
        self.root_id
    }

    /// Clear all non-root entities from the scene graph and reset undo history.
    pub fn reset_scene_to_root(&mut self) {
        self.scene = SceneGraph::new();
        self.undo = UndoStack::new();
        let root_id = self.scene.spawn("World");
        if let Some(root) = self.scene.get_mut(root_id) {
            root.tags.push("root".to_string());
        }
        self.scene.propagate_transforms();
        self.root_id = root_id;
        self.selected_entity = Some(root_id);
        self.known_ids.clear();
        self.known_ids.insert(root_id);
    }

    /// Spawn a node into the scene graph directly (helper for `native_agent_build_game`).
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_scene_node(
        &mut self,
        name: &str,
        parent: Option<u32>,
        pos: [f32; 3],
        rot_deg: [f32; 3],
        scale: [f32; 3],
        material_preset: &str,
        tags: Vec<String>,
    ) -> u32 {
        let id = self.scene.spawn(name);
        if let Some(node) = self.scene.get_mut(id) {
            node.local_pos = Vec3::from_array(pos);
            node.local_rot = euler_deg_to_quat(rot_deg);
            node.local_scale = Vec3::from_array(scale);
            node.material_preset = material_preset.to_string();
            node.tags = tags;
        }
        if let Some(pid) = parent {
            self.scene.reparent(id, Some(pid));
        }
        self.scene.propagate_transforms();
        self.known_ids.insert(id);
        id
    }

    /// Serialize all live nodes in `SceneGraph` for World Outliner & MCP responses.
    pub fn scene_nodes_json(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for &id in &self.known_ids {
            if let Some(n) = self.scene.get(id) {
                let (rx, ry, rz) = n.local_rot.to_euler(EulerRot::YXZ);
                let rot_deg = [ry.to_degrees(), rx.to_degrees(), rz.to_degrees()];
                let pos = n.local_pos.to_array();
                let scale = n.local_scale.to_array();
                let world_pos = n.world_matrix.col(3).truncate().to_array();
                let kind = n
                    .tags
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "Actor".to_string());
                out.push(json!({
                    "id": n.id,
                    "name": n.name,
                    "kind": kind,
                    "parent": n.parent,
                    "children": n.children,
                    "pos": pos,
                    "position": pos,
                    "rot": rot_deg,
                    "rotation": rot_deg,
                    "scale": scale,
                    "world_pos": world_pos,
                    "material_preset": n.material_preset,
                    "tags": n.tags,
                    "visible": n.visible,
                    "prefab_source": n.prefab_source,
                }));
            }
        }
        out
    }

    /// 1. `native_scene_graph`
    pub fn handle_scene_graph(&mut self, args: &Value) -> Result<Value, String> {
        let t0 = Instant::now();
        let action = args["action"].as_str().unwrap_or("inspect");
        let mut extra = json!({});

        match action {
            "inspect" => {}
            "spawn" | "add" => {
                let name = args["name"].as_str().unwrap_or("Actor");
                let pos = read_vec3_any(args, &["pos", "position"]).unwrap_or([0.0, 0.0, 0.0]);
                let rot = read_vec3_any(args, &["rot", "rotation"]).unwrap_or([0.0, 0.0, 0.0]);
                let scale = read_vec3_any(args, &["scale"]).unwrap_or([1.0, 1.0, 1.0]);
                let mat = args["material_preset"]
                    .as_str()
                    .or_else(|| args["preset"].as_str())
                    .unwrap_or("default")
                    .to_string();
                let mut tags: Vec<String> = args["tags"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(kind) = args["kind"].as_str() {
                    if !tags.iter().any(|t| t == kind) {
                        tags.insert(0, kind.to_string());
                    }
                }
                let parent = if args.get("parent").is_some_and(Value::is_null) {
                    None
                } else {
                    parse_u32_id(args.get("parent")).or(Some(self.root_id))
                };

                // Allocate a fresh unique ID via SceneGraph, then record as an undoable command
                let next_id = self.known_ids.iter().next_back().copied().unwrap_or(0) + 1;
                let mut node = EntityNode::new(next_id, name);
                node.parent = parent.filter(|&pid| self.scene.get(pid).is_some());
                node.local_pos = Vec3::from_array(pos);
                node.local_rot = euler_deg_to_quat(rot);
                node.local_scale = Vec3::from_array(scale);
                node.material_preset = mat;
                node.tags = tags;

                self.undo
                    .execute(&mut self.scene, EditorCommand::Spawn { node });
                self.known_ids.insert(next_id);
                self.selected_entity = Some(next_id);
                extra = json!({ "spawned_id": next_id });
            }
            "transform" | "set_transform" => {
                let id = parse_u32_id(args.get("id"))
                    .or(self.selected_entity)
                    .ok_or_else(|| "missing entity id".to_string())?;
                let existing = self
                    .scene
                    .get(id)
                    .ok_or_else(|| format!("entity {id} not found"))?;
                let old_pos = existing.local_pos;
                let old_rot = existing.local_rot;
                let old_scale = existing.local_scale;
                let new_pos = read_vec3_any(args, &["pos", "position"])
                    .map(Vec3::from_array)
                    .unwrap_or(old_pos);
                let new_rot = read_vec3_any(args, &["rot", "rotation"])
                    .map(euler_deg_to_quat)
                    .unwrap_or(old_rot);
                let new_scale = read_vec3_any(args, &["scale"])
                    .map(Vec3::from_array)
                    .unwrap_or(old_scale);
                self.undo.execute(
                    &mut self.scene,
                    EditorCommand::SetTransform {
                        entity: id,
                        old_pos,
                        old_rot,
                        old_scale,
                        new_pos,
                        new_rot,
                        new_scale,
                    },
                );
                extra = json!({ "transformed_id": id });
            }
            "reparent" => {
                let id = parse_u32_id(args.get("id"))
                    .or(self.selected_entity)
                    .ok_or_else(|| "missing entity id".to_string())?;
                let old_parent = self
                    .scene
                    .get(id)
                    .ok_or_else(|| format!("entity {id} not found"))?
                    .parent;
                let new_parent = parse_u32_id(args.get("parent"));
                self.undo.execute(
                    &mut self.scene,
                    EditorCommand::Reparent {
                        entity: id,
                        old_parent,
                        new_parent,
                    },
                );
                extra = json!({ "reparented_id": id, "parent": new_parent });
            }
            "delete" | "remove" => {
                let id = parse_u32_id(args.get("id"))
                    .or(self.selected_entity)
                    .ok_or_else(|| "missing entity id".to_string())?;
                if id == self.root_id {
                    return Err("cannot delete root World node".into());
                }
                let node = self
                    .scene
                    .get(id)
                    .ok_or_else(|| format!("entity {id} not found"))?
                    .clone();
                let former_children = node.children.clone();
                self.undo.execute(
                    &mut self.scene,
                    EditorCommand::Delete {
                        node,
                        former_children,
                    },
                );
                if self.selected_entity == Some(id) {
                    self.selected_entity = Some(self.root_id);
                }
                extra = json!({ "deleted_id": id });
            }
            "select" => {
                let id = parse_u32_id(args.get("id"));
                if let Some(eid) = id {
                    if self.scene.get(eid).is_none() {
                        return Err(format!("entity {eid} not found"));
                    }
                }
                self.selected_entity = id;
            }
            "set_material_preset" => {
                let id = parse_u32_id(args.get("id"))
                    .or(self.selected_entity)
                    .ok_or_else(|| "missing entity id".to_string())?;
                let preset = args["preset"]
                    .as_str()
                    .or_else(|| args["material_preset"].as_str())
                    .unwrap_or("default")
                    .to_string();
                let node = self
                    .scene
                    .get_mut(id)
                    .ok_or_else(|| format!("entity {id} not found"))?;
                node.material_preset = preset.clone();
                extra = json!({ "entity_id": id, "material_preset": preset });
            }
            "undo" => {
                let undone = self.undo.undo(&mut self.scene);
                extra = json!({ "undone": undone });
            }
            "redo" => {
                let redone = self.undo.redo(&mut self.scene);
                extra = json!({ "redone": redone });
            }
            "spawn_prefab" => {
                let prefab_name = args["prefab"].as_str().unwrap_or("guard_tower");
                let root_name = args["name"].as_str().unwrap_or(prefab_name);
                let pos = read_vec3_any(args, &["pos", "position"]).unwrap_or([0.0, 0.0, 0.0]);
                let prefab = PrefabDef {
                    name: prefab_name.to_string(),
                    nodes: vec![
                        PrefabNodeSpec {
                            name: root_name.to_string(),
                            parent_index: None,
                            local_pos: Vec3::ZERO,
                            local_rot: Quat::IDENTITY,
                            local_scale: Vec3::ONE,
                            tags: vec!["prefab".into(), prefab_name.into()],
                            material_preset: "stone_moss".into(),
                        },
                        PrefabNodeSpec {
                            name: format!("{root_name}_Beacon"),
                            parent_index: Some(0),
                            local_pos: Vec3::new(0.0, 2.5, 0.0),
                            local_rot: Quat::IDENTITY,
                            local_scale: Vec3::splat(0.5),
                            tags: vec!["light".into()],
                            material_preset: "gold_polished".into(),
                        },
                    ],
                };
                let overrides = PrefabOverride {
                    root_pos: Some(Vec3::from_array(pos)),
                    root_rot: None,
                    root_scale: None,
                    material_overrides: HashMap::new(),
                    extra_tags: Vec::new(),
                };
                let ids = self.scene.spawn_prefab(&prefab, &overrides);
                if let Some(&prefab_root) = ids.first() {
                    self.scene.reparent(prefab_root, Some(self.root_id));
                    self.selected_entity = Some(prefab_root);
                }
                for &id in &ids {
                    self.known_ids.insert(id);
                }
                extra = json!({ "prefab": prefab_name, "spawned_ids": ids });
            }
            other => {
                return Err(format!("unknown native_scene_graph action '{other}'"));
            }
        }

        self.scene.propagate_transforms();
        self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let nodes = self.scene_nodes_json();
        Ok(json!({
            "ok": true,
            "action": action,
            "selected_entity": self.selected_entity,
            "entity_count": self.scene.len(),
            "undo_depth": self.undo.undo_len(),
            "redo_depth": self.undo.redo_len(),
            "extra": extra,
            "nodes": nodes,
        }))
    }

    /// 2. `native_blueprint_graph`
    pub fn handle_blueprint_graph(&mut self, args: &Value) -> Result<Value, String> {
        let t0 = Instant::now();
        let action = args["action"].as_str().unwrap_or("inspect");
        let mut executed_nodes = 0usize;
        let mut actions_json: Vec<Value> = Vec::new();
        let mut events: Vec<String> = Vec::new();
        let mut vars_out: HashMap<String, f32> = HashMap::new();
        let mut hot_reloaded = false;
        let mut script_source: Option<String> = None;
        let mut bytecode_len: Option<usize> = None;

        match action {
            "inspect" | "compile" => {}
            "add_node" => {
                let kind_str = args["kind"].as_str().unwrap_or("emit_event");
                let params = args.get("params").unwrap_or(args);
                let mut kind = parse_logic_node_kind(kind_str, params);
                if let LogicNodeKind::OnInputAction(ref mut act) = kind {
                    if params.get("action_name").and_then(|v| v.as_str()).is_none() {
                        if let Some(top_act) = args.get("action_name").and_then(|v| v.as_str()) {
                            *act = top_act.to_string();
                        }
                    }
                }
                let id = args["id"]
                    .as_u64()
                    .map(|v| v as u32)
                    .unwrap_or_else(|| {
                        let id = self.next_bp_node_id;
                        self.next_bp_node_id += 1;
                        id
                    });
                if id >= self.next_bp_node_id {
                    self.next_bp_node_id = id + 1;
                }
                self.blueprint.add_node(id, kind);
            }
            "connect" => {
                let from = args["from"]
                    .as_u64()
                    .ok_or_else(|| "missing 'from' node id".to_string())?
                    as u32;
                let to = args["to"]
                    .as_u64()
                    .ok_or_else(|| "missing 'to' node id".to_string())?
                    as u32;
                let branch_match = args["branch_match"].as_bool();
                self.blueprint.add_edge(from, to, branch_match);
            }
            "hot_reload" => {
                let node_id = args["node_id"]
                    .as_u64()
                    .or_else(|| args["id"].as_u64())
                    .ok_or_else(|| "missing 'node_id'".to_string())?
                    as u32;
                let kind_str = args["kind"].as_str().unwrap_or("emit_event");
                let params = args.get("params").unwrap_or(args);
                let new_kind = parse_logic_node_kind(kind_str, params);
                hot_reloaded = self.blueprint.hot_reload_node(node_id, new_kind);
                if !hot_reloaded {
                    return Err(format!("blueprint node {node_id} not found"));
                }
            }
            "tick" | "hot_reload_and_tick" => {
                if action == "hot_reload_and_tick" {
                    if let (Some(nid), Some(kstr)) = (
                        args["node_id"].as_u64().or_else(|| args["id"].as_u64()),
                        args["kind"].as_str(),
                    ) {
                        let params = args.get("params").unwrap_or(args);
                        hot_reloaded = self
                            .blueprint
                            .hot_reload_node(nid as u32, parse_logic_node_kind(kstr, params));
                    } else {
                        hot_reloaded = true;
                    }
                }
                let dt = args["dt"].as_f64().unwrap_or(1.0 / 60.0) as f32;
                let event = args["event"]
                    .as_str()
                    .or_else(|| args["trigger_event"].as_str())
                    .unwrap_or("tick");
                let trigger = match event {
                    "tick" | "on_tick" => LogicTrigger::Tick,
                    "begin_play" | "on_begin_play" => LogicTrigger::BeginPlay,
                    other if other.starts_with("input:") => {
                        LogicTrigger::InputAction(other.trim_start_matches("input:").to_string())
                    }
                    other if other.starts_with("overlap:") => {
                        let eid = other
                            .trim_start_matches("overlap:")
                            .parse::<u32>()
                            .unwrap_or(1);
                        LogicTrigger::Overlap(eid)
                    }
                    other => LogicTrigger::InputAction(other.to_string()),
                };
                let mut ctx = LogicContext {
                    condition: args["condition"].as_bool().unwrap_or(true),
                    accumulator: dt,
                    ..LogicContext::default()
                };
                ctx.vars.insert("dt".into(), dt);
                if let Some(obj) = args["vars"].as_object() {
                    for (k, v) in obj {
                        if let Some(num) = v.as_f64() {
                            ctx.vars.insert(k.clone(), num as f32);
                        }
                    }
                }
                executed_nodes = self.blueprint.execute_event(&trigger, &mut ctx);
                actions_json = ctx.actions.iter().map(logic_action_to_json).collect();
                events = ctx.events;
                vars_out = ctx.vars;
            }
            "to_script_source" => {
                let src = self.blueprint.to_script_source().map_err(|e| e.to_string())?;
                script_source = Some(src);
            }
            "from_script_source" => {
                let src = args["source"]
                    .as_str()
                    .ok_or_else(|| "from_script_source requires string 'source'".to_string())?;
                let rebuilt = LogicGraph::from_script_source(src).map_err(|e| e.to_string())?;
                let max_id = rebuilt.nodes.iter().map(|n| n.id).max().unwrap_or(0);
                self.next_bp_node_id = self.next_bp_node_id.max(max_id + 1);
                self.blueprint = rebuilt;
                hot_reloaded = true;
                script_source = Some(src.to_string());
            }
            "compile_bytecode" => {
                let bc = self.blueprint.compile_bytecode().map_err(|e| e.to_string())?;
                bytecode_len = Some(bc.code.len());
                script_source = self.blueprint.to_script_source().ok();
            }
            other => {
                return Err(format!("unknown native_blueprint_graph action '{other}'"));
            }
        }

        self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let nodes_json: Vec<Value> = self
            .blueprint
            .nodes
            .iter()
            .map(|n| {
                json!({
                    "id": n.id,
                    "kind": format!("{:?}", n.kind),
                })
            })
            .collect();
        let edges_json: Vec<Value> = self
            .blueprint
            .edges
            .iter()
            .map(|e| {
                json!({
                    "from": e.from,
                    "to": e.to,
                    "branch_match": e.branch_match,
                })
            })
            .collect();

        Ok(json!({
            "ok": true,
            "action": action,
            "hot_reloaded": hot_reloaded,
            "node_count": nodes_json.len(),
            "edge_count": edges_json.len(),
            "executed_nodes": executed_nodes,
            "nodes": nodes_json,
            "edges": edges_json,
            "actions": actions_json,
            "events": events,
            "vars": vars_out,
            "source": script_source,
            "bytecode_len": bytecode_len,
        }))
    }

    /// 3. `native_sequencer`
    ///
    /// Returns `(json, optional_camera, optional_weather_preset)` so `NativeAgentSession`
    /// can apply live camera/weather updates to the renderer.
    pub fn handle_sequencer(
        &mut self,
        args: &Value,
    ) -> Result<(Value, Option<Camera>, Option<String>), String> {
        let t0 = Instant::now();
        let action = args["action"].as_str().unwrap_or("inspect");
        let mut eval_time = args["time"].as_f64().unwrap_or(0.0) as f32;
        let mut sampled_frames = 0u32;
        let mut update_live = false;

        match action {
            "inspect" => {}
            "add_camera_key" => {
                let pos = read_vec3_any(args, &["pos", "position"]).unwrap_or([0.0, 4.0, 10.0]);
                let target = read_vec3_any(args, &["target"]).unwrap_or([0.0, 1.0, 0.0]);
                let fov_deg = args["fov_deg"].as_f64().unwrap_or(50.0) as f32;
                let aperture = args["aperture"].as_f64().unwrap_or(0.0) as f32;
                self.sequencer.camera_keys.push(CameraKeyframe {
                    time: eval_time,
                    pos: Vec3::from_array(pos),
                    target: Vec3::from_array(target),
                    fov_deg,
                    aperture,
                });
            }
            "add_weather_cue" => {
                let preset = args["preset"].as_str().unwrap_or("rain").to_string();
                self.sequencer.weather_cues.push(WeatherCue {
                    time: eval_time,
                    preset,
                });
            }
            "add_audio_cue" => {
                let clip = args["sound"]
                    .as_str()
                    .or_else(|| args["clip"].as_str())
                    .unwrap_or("chime")
                    .to_string();
                let volume = args["volume"].as_f64().unwrap_or(1.0) as f32;
                self.sequencer.audio_cues.push(AudioCue {
                    time: eval_time,
                    clip,
                    volume,
                });
            }
            "add_keyframe" => {
                // Studio UI convenience action
                let track = args["track"].as_str().unwrap_or("camera");
                match track {
                    "weather" => {
                        let preset = args["preset"].as_str().unwrap_or("thunderstorm").to_string();
                        self.sequencer.weather_cues.push(WeatherCue {
                            time: eval_time,
                            preset,
                        });
                    }
                    "audio" => {
                        let clip = args["sound"]
                            .as_str()
                            .or_else(|| args["clip"].as_str())
                            .unwrap_or("chime")
                            .to_string();
                        self.sequencer.audio_cues.push(AudioCue {
                            time: eval_time,
                            clip,
                            volume: 1.0,
                        });
                    }
                    "event" => {
                        let name = args["name"].as_str().unwrap_or("cutscene_cue").to_string();
                        self.sequencer.event_cues.push(EventCue {
                            time: eval_time,
                            name,
                        });
                    }
                    _ => {
                        let angle = eval_time * 0.4;
                        self.sequencer.camera_keys.push(CameraKeyframe {
                            time: eval_time,
                            pos: Vec3::new(angle.sin() * 10.0, 4.5, angle.cos() * 10.0),
                            target: Vec3::new(0.0, 1.2, 0.0),
                            fov_deg: 50.0,
                            aperture: 0.5,
                        });
                    }
                }
            }
            "scrub" => {
                update_live = true;
            }
            "play" => {
                let duration = args["duration"].as_f64().unwrap_or(5.0).max(0.1) as f32;
                let fps = args["fps"].as_f64().unwrap_or(30.0).clamp(1.0, 120.0) as f32;
                let steps = ((duration * fps).ceil() as u32).clamp(1, 600);
                for i in 0..=steps {
                    let t = duration * (i as f32 / steps as f32);
                    let _ = self.sequencer.evaluate(t);
                    sampled_frames += 1;
                }
                eval_time = duration;
                update_live = true;
            }
            other => {
                return Err(format!("unknown native_sequencer action '{other}'"));
            }
        }

        let frame = self.sequencer.evaluate(eval_time);
        self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let cam_out = if update_live && !self.sequencer.camera_keys.is_empty() {
            Some(Camera {
                eye: frame.camera_pos.to_array(),
                target: frame.camera_target.to_array(),
                up: [0.0, 1.0, 0.0],
                fovy_deg: frame.fov_deg.clamp(15.0, 120.0),
                znear: 0.1,
                zfar: 400.0,
            })
        } else {
            None
        };
        let weather_out = if update_live {
            frame.active_weather.clone()
        } else {
            None
        };

        let val = json!({
            "ok": true,
            "action": action,
            "time": frame.time,
            "sampled_frames": sampled_frames,
            "camera_key_count": self.sequencer.camera_keys.len(),
            "weather_cue_count": self.sequencer.weather_cues.len(),
            "audio_cue_count": self.sequencer.audio_cues.len(),
            "frame": {
                "camera_pos": frame.camera_pos.to_array(),
                "camera_target": frame.camera_target.to_array(),
                "fov_deg": frame.fov_deg,
                "aperture": frame.aperture,
                "active_weather": frame.active_weather,
                "audio_cues": frame.audio_cues,
                "events": frame.events,
            }
        });
        Ok((val, cam_out, weather_out))
    }

    /// 4. `native_terrain_foliage`
    pub fn handle_terrain_foliage(
        &mut self,
        args: &Value,
        renderer: &mut Renderer,
    ) -> Result<Value, String> {
        let t0 = Instant::now();
        let action = args["action"].as_str().unwrap_or("generate");

        match action {
            "generate" => {
                let w = args["width"].as_u64().unwrap_or(65).clamp(9, 257) as u32;
                let d = args["depth"].as_u64().unwrap_or(65).clamp(9, 257) as u32;
                let seed = args["seed"].as_u64().unwrap_or(42) as u32;
                let foliage_count = args["foliage_count"]
                    .as_u64()
                    .unwrap_or(256)
                    .min(16_384) as usize;
                let terrain = TerrainSystem::generate_mountain_valley(w, d, seed);
                let foliage = FoliageField::scatter_on_terrain(&terrain, foliage_count, seed);
                renderer.set_terrain(Some(&terrain));
                renderer.set_foliage(&foliage);
                self.terrain = Some(terrain);
                self.foliage = foliage;
            }
            "sculpt" => {
                if self.terrain.is_none() {
                    self.terrain = Some(TerrainSystem::generate_mountain_valley(65, 65, 42));
                }
                let brush = args["brush"].as_str().unwrap_or("raise");
                let parse_finite_f32 = |key: &str, default: f64| -> Result<f32, String> {
                    let val = match args.get(key) {
                        None | Some(Value::Null) => default,
                        Some(v) => v
                            .as_f64()
                            .ok_or_else(|| format!("terrain sculpt '{key}' must be a finite number"))?,
                    };
                    if !val.is_finite() || val.abs() > f32::MAX as f64 {
                        return Err(format!(
                            "terrain sculpt '{key}' ({val}) is non-finite or overflows f32"
                        ));
                    }
                    Ok(val as f32)
                };
                let x = parse_finite_f32("x", 0.0)?;
                let z = parse_finite_f32("z", 0.0)?;
                let radius = parse_finite_f32("radius", 6.0)?;
                if radius < 0.0 {
                    return Err(format!("terrain sculpt 'radius' ({radius}) must be >= 0.0"));
                }
                let strength = parse_finite_f32("strength", 1.5)?;
                let target_h = parse_finite_f32("target_h", 2.0)?;
                if let Some(terrain) = self.terrain.as_mut() {
                    match brush {
                        "raise" => terrain.try_sculpt_raise(x, z, radius, strength)?,
                        "flatten" => terrain.try_sculpt_flatten(x, z, radius, target_h, strength)?,
                        "smooth" => terrain.try_sculpt_smooth(x, z, radius, strength)?,
                        other => return Err(format!("unknown terrain brush '{other}'")),
                    }
                    renderer.set_terrain(Some(terrain));
                }
            }
            "scatter_foliage" => {
                if self.terrain.is_none() {
                    let t = TerrainSystem::generate_mountain_valley(65, 65, 42);
                    renderer.set_terrain(Some(&t));
                    self.terrain = Some(t);
                }
                let count = args["count"].as_u64().unwrap_or(256).min(16_384) as usize;
                let seed = args["seed"].as_u64().unwrap_or(42) as u32;
                if let Some(terrain) = self.terrain.as_ref() {
                    self.foliage = FoliageField::scatter_on_terrain(terrain, count, seed);
                    renderer.set_foliage(&self.foliage);
                }
            }
            "clear" => {
                self.terrain = None;
                self.foliage.clear();
                renderer.set_terrain(None);
                renderer.set_foliage(&[]);
            }
            "import_heightfield" => {
                let hf_raw = args["heightfield_path"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "import_heightfield requires non-empty 'heightfield_path'".to_string())?;
                let hf_path = Path::new(hf_raw);
                let world_size = args["world_size"].as_f64().unwrap_or(128.0) as f32;
                let height_scale = args["height_scale"].as_f64().unwrap_or(18.0) as f32;
                if !world_size.is_finite() || world_size <= 0.0 {
                    return Err(format!("world_size must be finite and > 0 (got {world_size})"));
                }
                if !height_scale.is_finite() || height_scale <= 0.0 {
                    return Err(format!("height_scale must be finite and > 0 (got {height_scale})"));
                }

                let req_w = args["width"].as_u64().map(|v| v as u32);
                let req_d = args["depth"].as_u64().map(|v| v as u32);
                let (w, d, heights) = load_heightfield_samples(hf_path, height_scale, req_w, req_d)?;

                let splat_weights = if let Some(splat_raw) = args["splatmap_path"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(load_splatmap_weights(Path::new(splat_raw), w, d)?)
                } else {
                    None
                };

                let terrain = TerrainSystem::from_heightfield(
                    w,
                    d,
                    world_size,
                    height_scale,
                    heights,
                    splat_weights,
                )?;
                let foliage_count = args["foliage_count"]
                    .as_u64()
                    .unwrap_or(0)
                    .min(16_384) as usize;
                let foliage = if foliage_count > 0 {
                    let seed = args["seed"].as_u64().unwrap_or(42) as u32;
                    FoliageField::scatter_on_terrain(&terrain, foliage_count, seed)
                } else {
                    Vec::new()
                };
                renderer.set_terrain(Some(&terrain));
                renderer.set_foliage(&foliage);
                self.terrain = Some(terrain);
                self.foliage = foliage;
            }
            other => {
                return Err(format!("unknown native_terrain_foliage action '{other}'"));
            }
        }

        self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let (width, depth, has_splatmap, min_height, max_height, center_height, center_normal) =
            match self.terrain.as_ref() {
                Some(t) => {
                    let mut min_h = f32::INFINITY;
                    let mut max_h = f32::NEG_INFINITY;
                    for &h in &t.heights {
                        if h < min_h {
                            min_h = h;
                        }
                        if h > max_h {
                            max_h = h;
                        }
                    }
                    if !min_h.is_finite() {
                        min_h = 0.0;
                    }
                    if !max_h.is_finite() {
                        max_h = 0.0;
                    }
                    (
                        t.width,
                        t.depth,
                        t.splat_weights.is_some(),
                        min_h,
                        max_h,
                        t.height_at(0.0, 0.0),
                        t.normal_at(0.0, 0.0),
                    )
                }
                None => (0, 0, false, 0.0, 0.0, 0.0, [0.0, 1.0, 0.0]),
            };

        Ok(json!({
            "ok": true,
            "action": action,
            "has_terrain": self.terrain.is_some(),
            "width": width,
            "depth": depth,
            "has_splatmap": has_splatmap,
            "min_height": min_height,
            "max_height": max_height,
            "center_height": center_height,
            "center_normal": center_normal,
            "foliage_count": self.foliage.len(),
        }))
    }

    /// 5. `native_character_ai`
    pub fn handle_character_ai(&mut self, args: &Value) -> Result<Value, String> {
        let t0 = Instant::now();
        let dt = args["dt"].as_f64().unwrap_or(1.0 / 60.0) as f32;

        // 1) FACS morph targets + lip sync
        if let Some(facs) = args["facs"].as_object() {
            for (name, val) in facs {
                if let Some(w) = val.as_f64() {
                    self.morph_rig.set_weight_by_name(name, w as f32);
                }
            }
        }
        let lip_time = args["lip_sync_time"].as_f64().unwrap_or(0.05) as f32;
        let phonemes: Vec<(f32, char)> = if let Some(arr) = args["phonemes"].as_array() {
            arr.iter()
                .filter_map(|item| {
                    let t = item["time"].as_f64()? as f32;
                    let ch = item["phoneme"].as_str()?.chars().next()?;
                    Some((t, ch))
                })
                .collect()
        } else {
            vec![(0.0, 'a'), (0.15, 'o'), (0.3, 'm')]
        };
        self.morph_rig.lip_sync_from_phonemes(&phonemes, lip_time);
        let active_facs = self
            .morph_rig
            .weights
            .iter()
            .filter(|&&w| w > 1e-4)
            .count();

        // 2) Animation state machine + foot locking
        let speed = args["speed"].as_f64().unwrap_or(1.2) as f32;
        self.anim_sm.set_param("speed", speed);
        let poses = self.anim_sm.update(dt, &self.skeleton);
        let ground_y = self
            .terrain
            .as_ref()
            .map(|t| t.height_at(self.char_ctrl.pos.x, self.char_ctrl.pos.z))
            .unwrap_or_else(|| args["ground_y"].as_f64().unwrap_or(0.0) as f32);
        let foot_ik = lock_feet_to_ground(
            Vec3::new(0.0, ground_y + 0.72, 0.0),
            Vec3::new(0.0, ground_y + 0.38, 0.25),
            Vec3::new(0.0, ground_y + 0.02, 0.0),
            Vec3::new(0.0, ground_y + 0.38, 1.0),
            ground_y,
        );

        // 3) CharacterController move_and_slide (accepts [x, z] with ground-snap gravity or [x, y, z])
        self.char_ctrl.floor_y_limit = Some(ground_y);
        let mut desired_move = read_vec2_or_vec3_xz(args, &["desired_move", "move_vec", "move"], -0.1)
            .map(Vec3::from_array)
            .unwrap_or(Vec3::new(0.4, -0.1, 0.0));
        if desired_move.y.abs() < 1.0e-6 {
            desired_move.y = -0.25;
        }
        let obstacles = vec![ObstacleAabb {
            min: Vec3::new(2.0, 0.0, -2.0),
            max: Vec3::new(4.0, 0.35, 2.0),
        }];
        let moved = self
            .char_ctrl
            .move_and_slide(desired_move, dt, &obstacles, Vec3::ZERO);

        // 4) AI Perception
        let obs_pos = read_vec3_any(args, &["observer_pos"])
            .map(Vec3::from_array)
            .unwrap_or(self.char_ctrl.pos);
        let obs_fwd = read_vec3_any(args, &["observer_fwd"])
            .map(Vec3::from_array)
            .unwrap_or(Vec3::NEG_Z);
        let target_pos = read_vec3_any(args, &["target_pos"])
            .map(Vec3::from_array)
            .unwrap_or(obs_pos + Vec3::new(0.0, 0.0, -5.0));
        self.perception.update(
            obs_pos,
            obs_fwd,
            &[(99, target_pos)],
            &[(99, target_pos, 1.0)],
            dt,
        );
        let any_seen = self.perception.targets.values().any(|t| t.seen || t.heard);
        self.blackboard
            .bools
            .insert("enemy_visible".into(), any_seen);

        // 5) BehaviorTree tick
        let prev_actions = self.blackboard.executed_actions.len();
        let bt_status = self.behavior_tree.tick(dt, &mut self.blackboard);
        let new_actions: Vec<String> = self.blackboard.executed_actions[prev_actions..].to_vec();

        self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;

        Ok(json!({
            "ok": true,
            "active_facs_channels": active_facs,
            "anim_state": self.anim_sm.current_state,
            "pose_joints": poses.len(),
            "foot_ik_reached": foot_ik.reached,
            "foot_ik_end": foot_ik.end_pos.to_array(),
            "controller_pos": self.char_ctrl.pos.to_array(),
            "controller_moved": moved.to_array(),
            "controller_grounded": self.char_ctrl.grounded,
            "perceived_targets": self.perception.targets.len(),
            "enemy_visible": any_seen,
            "bt_status": format!("{bt_status:?}"),
            "bt_actions": new_actions,
        }))
    }

    /// 6. `native_physics_advanced`
    pub fn handle_physics_advanced(&mut self, args: &Value) -> Result<Value, String> {
        let t0 = Instant::now();
        let dt = args["dt"].as_f64().unwrap_or(1.0 / 60.0) as f32;
        let steps = args["steps"].as_u64().unwrap_or(10).clamp(1, 240) as u32;

        // 1) JointSolver (ragdoll/hinge)
        for _ in 0..steps {
            self.joints.step(dt, 6);
        }
        let joint_positions: Vec<[f32; 3]> = self
            .joints
            .bodies
            .iter()
            .map(|b| b.pos.to_array())
            .collect();

        // 2) VehicleRig (4-wheel suspension)
        self.vehicle.throttle = args["throttle"].as_f64().unwrap_or(0.6) as f32;
        self.vehicle.steer_angle = args["steer_angle"].as_f64().unwrap_or(0.1) as f32;
        self.vehicle.brake = args["brake"].as_f64().unwrap_or(0.0) as f32;
        let terrain_ref = self.terrain.as_ref();
        for _ in 0..steps {
            self.vehicle.step(dt, |x, z| {
                terrain_ref.map(|t| t.height_at(x, z)).unwrap_or(0.0)
            });
        }
        let grounded_wheels = self.vehicle.wheels.iter().filter(|w| w.grounded).count();

        // 3) Analytic CCD sweep sphere
        let ccd_start = read_vec3_any(args, &["ccd_start"])
            .map(Vec3::from_array)
            .unwrap_or(Vec3::new(0.0, 5.0, 0.0));
        let ccd_end = read_vec3_any(args, &["ccd_end"])
            .map(Vec3::from_array)
            .unwrap_or(Vec3::new(0.0, -5.0, 0.0));
        let ccd_radius = args["ccd_radius"].as_f64().unwrap_or(0.25) as f32;
        let ccd_toi = ccd_sweep_sphere(ccd_start, ccd_end, ccd_radius, Vec3::Y, 0.0);

        // 4) Deterministic box fracture
        let shard_count = args["shard_count"].as_u64().unwrap_or(8).clamp(1, 64) as usize;
        let shards = fracture_box_mesh(
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::splat(1.0),
            Vec3::new(0.2, 1.0, 0.0),
            shard_count,
            args["seed"].as_u64().unwrap_or(1337),
        );

        self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;

        Ok(json!({
            "ok": true,
            "steps": steps,
            "joint_bodies": joint_positions.len(),
            "joint_positions": joint_positions,
            "vehicle_pos": self.vehicle.pos.to_array(),
            "vehicle_vel": self.vehicle.vel.to_array(),
            "vehicle_speed_mps": self.vehicle.vel.length(),
            "vehicle_grounded_wheels": grounded_wheels,
            "ccd_toi": ccd_toi,
            "fracture_shards": shards.len(),
            "fracture_first_vel": shards.first().map(|s| s.velocity.to_array()),
        }))
    }

    /// 7. `native_gpu_particles`
    pub fn handle_gpu_particles(
        &mut self,
        args: &Value,
        renderer: &mut Renderer,
    ) -> Result<Value, String> {
        let t0 = Instant::now();
        let clear = args["clear"].as_bool().unwrap_or(false);
        let count = if clear {
            0
        } else {
            args["count"]
                .as_u64()
                .unwrap_or(16_384)
                .min(MAX_GPU_PARTICLES as u64) as u32
        };

        if count == 0 {
            renderer.configure_gpu_particles(None);
            self.gpu_particles_count = 0;
        } else {
            let mut cfg = GpuParticleConfig {
                count,
                ..GpuParticleConfig::default()
            };
            if let Some(o) = read_vec3_any(args, &["emitter_origin", "origin"]) {
                cfg.emitter_origin = o;
            }
            if let Some(g) = args["gravity"].as_f64() {
                cfg.gravity = g as f32;
            }
            if let Some(w) = read_vec3_any(args, &["wind"]) {
                cfg.wind = w;
            }
            if let Some(c) = args["curl_strength"].as_f64() {
                cfg.curl_strength = c as f32;
            }
            if let Some(fy) = args["floor_y"].as_f64() {
                cfg.floor_y = fy as f32;
            }
            if let Some(sz) = args["size"].as_f64() {
                cfg.size = sz as f32;
            }
            renderer.configure_gpu_particles(Some(cfg));
            self.gpu_particles_count = count;
        }

        // Step WaterWakeSim splash & buoyancy
        let splash_x = args["splash_x"].as_f64().unwrap_or(0.0) as f32;
        let splash_z = args["splash_z"].as_f64().unwrap_or(0.0) as f32;
        let splash_radius = args["splash_radius"].as_f64().unwrap_or(2.0) as f32;
        let splash_strength = args["splash_strength"].as_f64().unwrap_or(0.6) as f32;
        self.water_sim
            .add_splash(splash_x, splash_z, splash_radius, splash_strength);
        let water_steps = args["water_steps"].as_u64().unwrap_or(5).clamp(1, 60) as u32;
        for _ in 0..water_steps {
            self.water_sim.step(1.0 / 60.0);
        }
        let water_h = self.water_sim.height_at(splash_x, splash_z);
        let buoyancy = self
            .water_sim
            .buoyancy_force([splash_x, water_h - 0.3, splash_z], 0.5, 1000.0);

        self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;

        Ok(json!({
            "ok": true,
            "gpu_particles": self.gpu_particles_count,
            "max_gpu_particles": MAX_GPU_PARTICLES,
            "water_height_at_splash": water_h,
            "buoyancy_force": buoyancy,
        }))
    }

    /// 8. `native_audio_acoustics`
    pub fn handle_audio_acoustics(&mut self, args: &Value) -> Result<Value, String> {
        let t0 = Instant::now();
        let samples = args["samples"].as_u64().unwrap_or(1024).clamp(64, 16384) as usize;
        let pan = args["pan"].as_f64().unwrap_or(0.45) as f32;
        let distance = args["distance"].as_f64().unwrap_or(4.0) as f32;
        let occlusion = args["occlusion"].as_f64().unwrap_or(0.25) as f32;
        let source_pos = read_vec3_any(args, &["source_pos"])
            .map(Vec3::from_array)
            .unwrap_or(Vec3::new(3.0, 1.5, -2.0));

        // Synthesize 440Hz mono signal
        let mono: Vec<f32> = (0..samples)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * (i as f32 / 48_000.0)).sin() * 0.5)
            .collect();
        let voice: Vec<f32> = (0..samples)
            .map(|i| (2.0 * std::f32::consts::PI * 220.0 * (i as f32 / 48_000.0)).sin() * 0.35)
            .collect();

        // AcousticWorld occlusion + Schroeder ReverbZone
        let wet = self.acoustics.process_source(source_pos, occlusion, &mono);

        // HRTF ITD/ILD stereo spatializer
        let hrtf = HrtfSpatializer::new(48_000.0);
        let stereo = hrtf.spatialize_mono_to_stereo(&wet, pan, distance);

        // AudioMixer with Voice-Over ducking
        self.mixer.set_bus_gain(MixerBus::Master, 1.0);
        let mixed = self.mixer.mix_frame(&wet, &voice, &mono, &[]);

        // IMA-ADPCM 4:1 compression round-trip + SNR
        let pcm16: Vec<i16> = mixed
            .iter()
            .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
            .collect();
        let raw_bytes = pcm16.len() * 2;
        let encoded = encode_ima_adpcm(&pcm16);
        let decoded = decode_ima_adpcm(&encoded, pcm16.len());
        let mut sig_pow = 0.0f64;
        let mut err_pow = 0.0f64;
        for (&a, &b) in pcm16.iter().zip(decoded.iter()) {
            let af = a as f64;
            let diff = af - b as f64;
            sig_pow += af * af;
            err_pow += diff * diff;
        }
        let snr_db = if err_pow > 1e-9 {
            10.0 * (sig_pow / err_pow).log10()
        } else {
            96.0
        };
        let compression_ratio = raw_bytes as f64 / encoded.len().max(1) as f64;

        self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;

        Ok(json!({
            "ok": true,
            "mono_samples": samples,
            "stereo_samples": stereo.len(),
            "reverb_zones": self.acoustics.zones.len(),
            "vo_duck_gain": self.mixer.current_duck,
            "adpcm_raw_bytes": raw_bytes,
            "adpcm_compressed_bytes": encoded.len(),
            "adpcm_compression_ratio": compression_ratio,
            "adpcm_snr_db": snr_db,
        }))
    }

    /// 9. `native_netcode_sim`
    pub fn handle_netcode_sim(&mut self, args: &Value) -> Result<Value, String> {
        let t0 = Instant::now();
        let ticks = args["ticks"].as_u64().unwrap_or(10).clamp(1, 120) as u32;
        let move_x = args["move_x"].as_f64().unwrap_or(1.0) as f32;
        let move_z = args["move_z"].as_f64().unwrap_or(0.0) as f32;
        let interest_radius = args["interest_radius"].as_f64().unwrap_or(20.0) as f32;

        let start_tick = self.net_tick;
        let prev_entity = self
            .net
            .entities
            .get(&self.net.local_entity_id)
            .copied()
            .unwrap_or(ReplicatedEntity {
                id: self.net.local_entity_id,
                pos: Vec3::ZERO,
                vel: Vec3::ZERO,
                rot_yaw: 0.0,
                health: 100.0,
            });

        // Client prediction for `ticks` frames
        for _ in 0..ticks {
            self.net_tick += 1;
            self.net.predict_local_input(ClientInput {
                tick: self.net_tick,
                move_x,
                move_z,
                jump: false,
            });
            if let Some(&cur) = self.net.entities.get(&self.net.local_entity_id) {
                self.net.upsert_entity(self.net_tick, cur);
            }
        }

        // Simulate authoritative server ack from 3 ticks ago with slight correction, then reconcile
        let auth_tick = self.net_tick.saturating_sub(3.min(ticks));
        let auth_state = self
            .net
            .rewind_entity_to_tick(self.net.local_entity_id, auth_tick)
            .unwrap_or(prev_entity);
        let replayed = self.net.reconcile_with_server(
            auth_tick,
            auth_state.pos + Vec3::new(0.05, 0.0, 0.0),
            auth_state.vel,
        );

        let cur_entity = self
            .net
            .entities
            .get(&self.net.local_entity_id)
            .copied()
            .unwrap_or(prev_entity);
        let delta = QuantizedDelta::encode(&prev_entity, &cur_entity);
        let reconstructed = delta.apply(&prev_entity);

        let rewind_tick = start_tick + (ticks / 2);
        let rewound = self
            .net
            .rewind_entity_to_tick(self.net.local_entity_id, rewind_tick);
        let relevant = self.net.relevant_entities(cur_entity.pos, interest_radius);

        self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;

        Ok(json!({
            "ok": true,
            "current_tick": self.net_tick,
            "replayed_inputs": replayed,
            "local_pos": cur_entity.pos.to_array(),
            "reconstructed_pos": reconstructed.pos.to_array(),
            "rewound_tick": rewind_tick,
            "rewound_pos": rewound.map(|e| e.pos.to_array()),
            "relevant_entities": relevant,
            "entity_count": self.net.entities.len(),
        }))
    }

    /// 10. `native_ui_hud`
    pub fn handle_ui_hud(&mut self, args: &Value) -> Result<Value, String> {
        let t0 = Instant::now();
        if let Some(locale) = args["locale"].as_str() {
            self.ui_hud.locale.set_locale(locale);
        }
        if let Some(cb) = args["colorblind_mode"].as_str() {
            self.ui_hud.colorblind_mode = match cb.to_ascii_lowercase().as_str() {
                "protanopia" => ColorblindMode::Protanopia,
                "deuteranopia" => ColorblindMode::Deuteranopia,
                "tritanopia" => ColorblindMode::Tritanopia,
                _ => ColorblindMode::None,
            };
        }
        if let Some(fs) = args["font_scale"].as_f64() {
            self.ui_hud.font_scale = (fs as f32).clamp(0.5, 3.0);
        }
        if let Some(add) = args["add_node"].as_object() {
            let next_id = self
                .ui_hud
                .nodes
                .iter()
                .map(|n| n.id)
                .max()
                .unwrap_or(0)
                + 1;
            let text_key = add
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("hud.title")
                .to_string();
            let focusable = add
                .get("focusable")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let kind = match add.get("kind").and_then(Value::as_str).unwrap_or("text") {
                "button" => UiNodeKind::Button {
                    label_key: text_key,
                },
                "progress_bar" => UiNodeKind::ProgressBar {
                    value: add.get("value").and_then(Value::as_f64).unwrap_or(0.75) as f32,
                },
                "panel" => UiNodeKind::Panel,
                _ => UiNodeKind::Text {
                    key: text_key,
                    font_size: 16.0,
                },
            };
            self.ui_hud.add_node(UiNode {
                id: next_id,
                kind,
                anchor: Anchor::TopCenter,
                offset: [0.0, 24.0 + (next_id as f32 * 28.0)],
                size: [180.0, 32.0],
                color: [0.9, 0.92, 0.98, 1.0],
                focusable,
                visible: true,
            });
        }

        let vw = args["viewport"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(Value::as_f64)
            .unwrap_or(1280.0) as f32;
        let vh = args["viewport"]
            .as_array()
            .and_then(|a| a.get(1))
            .and_then(Value::as_f64)
            .unwrap_or(720.0) as f32;

        if let Some(dir_str) = args["move_focus"].as_str() {
            let dir = match dir_str.to_ascii_lowercase().as_str() {
                "up" => FocusDir::Up,
                "down" => FocusDir::Down,
                "left" => FocusDir::Left,
                _ => FocusDir::Right,
            };
            self.ui_hud.move_focus(dir, vw, vh);
        }

        let quads = self.ui_hud.layout(vw, vh);
        self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let quads_json: Vec<Value> = quads
            .iter()
            .map(|q| {
                json!({
                    "node_id": q.node_id,
                    "x": q.x,
                    "y": q.y,
                    "w": q.w,
                    "h": q.h,
                    "color": q.color,
                    "text": q.text,
                    "font_size": q.font_size,
                    "focused": q.focused,
                })
            })
            .collect();

        Ok(json!({
            "ok": true,
            "quad_count": quads_json.len(),
            "focused_id": self.ui_hud.focused_id,
            "colorblind_mode": format!("{:?}", self.ui_hud.colorblind_mode),
            "font_scale": self.ui_hud.font_scale,
            "quads": quads_json,
        }))
    }

    /// Cook a standalone package directly from a typed [`UnifiedScene`] and optional [`PrecompiledShaderBundle`].
    pub fn cook_scene_package(
        &mut self,
        output_dir: &Path,
        unified_scene: &UnifiedScene,
        shader_bundle: Option<&PrecompiledShaderBundle>,
        title_key: Option<&[u8; 32]>,
        platform_target: PlatformTarget,
        texture_dim: u32,
    ) -> Result<Value, String> {
        let tex_dim = (texture_dim.clamp(16, 256) / 4).max(1) * 4;
        let snapshot = json!({
            "entity_count": unified_scene.len(),
            "platform_target": platform_target.profile().display_name,
        });
        let key_source = if title_key.is_some() {
            "explicit"
        } else {
            "none"
        };
        self.cook_scene_package_internal(
            output_dir,
            unified_scene,
            shader_bundle,
            title_key,
            platform_target,
            tex_dim,
            &snapshot,
            key_source,
            None,
            &[],
            false,
            false,
            0,
            None,
        )
    }

    /// Cook a package holding the scene's real geometry, textures and sky, as gathered by
    /// [`crate::shipped::collect`]. This is the export the editor viewport shows.
    pub fn cook_shipped_scene(
        &mut self,
        output_dir: &Path,
        shipped: &crate::shipped::ShippedAssets,
        title_key: Option<&[u8; 32]>,
        platform_target: PlatformTarget,
    ) -> Result<Value, String> {
        let snapshot = json!({
            "entity_count": shipped.scene.len(),
            "platform_target": platform_target.profile().display_name,
        });
        let key_source = if title_key.is_some() {
            "explicit"
        } else {
            "none"
        };
        let bundle = scene_shader_bundle(&shipped.scene)?;
        self.cook_scene_package_internal(
            output_dir,
            &shipped.scene,
            Some(&bundle),
            title_key,
            platform_target,
            4,
            &snapshot,
            key_source,
            None,
            &[],
            false,
            false,
            0,
            Some(shipped),
        )
    }

    /// Cook a ChaCha20-Poly1305 encrypted `.apak` v2 standalone package from a typed [`UnifiedScene`].
    pub fn cook_unified_encrypted_package(
        &mut self,
        output_dir: &Path,
        unified_scene: &UnifiedScene,
        shader_bundle: Option<&PrecompiledShaderBundle>,
        title_key: &[u8; 32],
        platform_target: PlatformTarget,
        texture_dim: u32,
    ) -> Result<Value, String> {
        self.cook_scene_package(
            output_dir,
            unified_scene,
            shader_bundle,
            Some(title_key),
            platform_target,
            texture_dim,
        )
    }

    /// 11. `native_cook_and_package`
    pub fn handle_cook_and_package(
        &mut self,
        args: &Value,
        project_snapshot: Value,
        platform_target: PlatformTarget,
    ) -> Result<Value, String> {
        let provenance = args["provenance"].as_bool().unwrap_or(false);
        self.handle_cook_and_package_full(
            args,
            project_snapshot,
            None,
            None,
            platform_target,
            &[],
            provenance,
        )
    }

    /// `native_cook_and_package` with optional live [`UnifiedScene`] and [`PrecompiledShaderBundle`].
    pub fn handle_cook_and_package_with_scene(
        &mut self,
        args: &Value,
        project_snapshot: Value,
        unified_scene: Option<&UnifiedScene>,
        shader_bundle: Option<&PrecompiledShaderBundle>,
        platform_target: PlatformTarget,
    ) -> Result<Value, String> {
        let provenance = args["provenance"].as_bool().unwrap_or(false);
        self.handle_cook_and_package_full(
            args,
            project_snapshot,
            unified_scene,
            shader_bundle,
            platform_target,
            &[],
            provenance,
        )
    }

    pub fn handle_cook_and_package_with_audio(
        &mut self,
        args: &Value,
        project_snapshot: Value,
        platform_target: PlatformTarget,
        audio_clips: &[CookableAudioClip],
    ) -> Result<Value, String> {
        let provenance = args["provenance"].as_bool().unwrap_or(false);
        self.handle_cook_and_package_full(
            args,
            project_snapshot,
            None,
            None,
            platform_target,
            audio_clips,
            provenance,
        )
    }

    pub fn handle_cook_and_package_with_options(
        &mut self,
        args: &Value,
        project_snapshot: Value,
        platform_target: PlatformTarget,
        audio_clips: &[CookableAudioClip],
        provenance: bool,
    ) -> Result<Value, String> {
        self.handle_cook_and_package_full(
            args,
            project_snapshot,
            None,
            None,
            platform_target,
            audio_clips,
            provenance,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_cook_and_package_full(
        &mut self,
        args: &Value,
        project_snapshot: Value,
        unified_scene: Option<&UnifiedScene>,
        shader_bundle: Option<&PrecompiledShaderBundle>,
        platform_target: PlatformTarget,
        audio_clips: &[CookableAudioClip],
        provenance: bool,
    ) -> Result<Value, String> {
        let t0 = Instant::now();
        let validate_orm = args["validate_orm"].as_bool().unwrap_or(false);
        let out_dir = resolve_package_dir(args);
        let mut orm_checked_files = 0usize;
        if validate_orm {
            let mut roots: Vec<std::path::PathBuf> = Vec::new();
            if let Ok(cwd) = std::env::current_dir() {
                roots.push(cwd);
            }
            if let Some(parent) = out_dir.parent() {
                if parent.is_dir() && !roots.iter().any(|r| r == parent) {
                    roots.push(parent.to_path_buf());
                }
            }
            for root in roots {
                orm_checked_files += aether_render::validate_orm_directory(&root)?;
            }
        }
        let tex_dim = args["texture_dim"].as_u64().unwrap_or(64).clamp(16, 256) as u32;
        // Align to multiple of 4 for BC7 blocks
        let tex_dim = (tex_dim / 4).max(1) * 4;

        let encrypt_flag = args["encrypt"].as_bool();
        let explicit_key_raw = ["title_key", "key_hex", "encryption_key"]
            .iter()
            .find_map(|k| args[*k].as_str().map(str::trim).filter(|s| !s.is_empty()));
        let explicit_key = match explicit_key_raw {
            Some(hex) => Some(parse_title_key_hex(hex)?),
            None => None,
        };
        let env_key_raw = std::env::var("AETHER_PAK_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let cook_scene_flag = args["cook_scene"].as_bool().unwrap_or(false);
        let unified_has_non_root = unified_scene.is_some_and(|s| {
            s.entities.values().any(|e| {
                !(e.parent.is_none()
                    && e.tags.contains("root")
                    && e.name.eq_ignore_ascii_case("World"))
            })
        });
        let has_real_scene = cook_scene_flag
            || unified_has_non_root
            || self.scene.len() > 1
            || self.terrain.is_some()
            || project_snapshot.get("unified_aether").is_some();

        let use_real_cook = encrypt_flag == Some(true)
            || explicit_key.is_some()
            || env_key_raw.is_some()
            || has_real_scene;
        let use_encryption = match encrypt_flag {
            Some(b) => b,
            None => explicit_key.is_some() || env_key_raw.is_some(),
        };

        let out_dir = resolve_package_dir(args);

        if !use_real_cook && !use_encryption && audio_clips.is_empty() && !provenance {
            // Preserve the exact 5-entry unencrypted APAK v1 baseline for legacy callers
            // that omit encryption flags/keys on an empty/root-only scene.
            let (albedo_rgba, normal_rgba, orm_rgba) = synthesize_pbr_textures(tex_dim);
            let bc7_albedo = compress_rgba_to_bc7_mode6(tex_dim, tex_dim, &albedo_rgba);
            let bc7_normal = compress_rgba_to_bc7_mode6(tex_dim, tex_dim, &normal_rgba);
            let bc7_orm = compress_rgba_to_bc7_mode6(tex_dim, tex_dim, &orm_rgba);

            let raw_total = (albedo_rgba.len() + normal_rgba.len() + orm_rgba.len()) as u64;
            let bc7_total = (bc7_albedo.len() + bc7_normal.len() + bc7_orm.len()) as u64;
            self.vram_uncompressed_bytes = raw_total;
            self.vram_bc7_bytes = bc7_total;
            let savings_ratio = raw_total as f64 / bc7_total.max(1) as f64;

            let scene_json = serde_json::to_vec_pretty(&json!({
                "nodes": self.scene_nodes_json(),
                "foliage_count": self.foliage.len(),
                "gpu_particles": self.gpu_particles_count,
            }))
            .map_err(|e| e.to_string())?;
            let project_bytes =
                serde_json::to_vec_pretty(&project_snapshot).map_err(|e| e.to_string())?;

            let mut writer = ApakWriter::new();
            writer.add_entry("textures/albedo.bc7", &bc7_albedo);
            writer.add_entry("textures/normal.bc7", &bc7_normal);
            writer.add_entry("textures/orm.bc7", &bc7_orm);
            writer.add_entry("project.aether.json", &project_bytes);
            writer.add_entry("scene_graph.json", &scene_json);
            let apak_bytes = writer.finish();

            let reader = ApakReader::open(&apak_bytes)?;
            reader.verify_all()?;
            let entry_count = reader.len();

            fs::create_dir_all(&out_dir)
                .map_err(|e| format!("create package dir {}: {e}", out_dir.display()))?;
            let apak_path = out_dir.join("game.apak");
            fs::write(&apak_path, &apak_bytes)
                .map_err(|e| format!("write {}: {e}", apak_path.display()))?;

            let profile = platform_target.profile();
            let manifest = json!({
                "engine": "Aether Engine",
                "version": env!("CARGO_PKG_VERSION"),
                "apak_file": "game.apak",
                "apak_version": 1,
                "encrypted": false,
                "tex_dim": tex_dim,
                "apak_bytes": apak_bytes.len(),
                "apak_entries": entry_count,
                "vram_uncompressed_bytes": raw_total,
                "vram_bc7_bytes": bc7_total,
                "vram_savings_ratio": savings_ratio,
                "entity_count": self.scene.len(),
                "foliage_count": self.foliage.len(),
                "gpu_particles": self.gpu_particles_count,
            });
            write_package_sidecars(&out_dir, &manifest, &profile, false)?;
            self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;

            return Ok(json!({
                "ok": true,
                "verified": true,
                "encrypted": false,
                "apak_version": 1,
                "validate_orm": validate_orm,
                "provenance": provenance,
                "provenance_manifest_path": Value::Null,
                "orm_checked_files": orm_checked_files,
                "cooked_audio_count": 0,
                "output_dir": out_dir.display().to_string(),
                "apak_path": apak_path.display().to_string(),
                "apak_bytes": apak_bytes.len(),
                "apak_entries": entry_count,
                "vram_uncompressed_bytes": raw_total,
                "vram_bc7_bytes": bc7_total,
                "vram_savings_ratio": savings_ratio,
                "platform_target": profile.display_name,
                "files_written": [
                    "game.apak",
                    "aether_manifest.json",
                    "platform_config.json",
                    "run_game.bat",
                    "run_game.sh"
                ]
            }));
        }

        let (resolved_key, key_source) = if use_encryption {
            if let Some(k) = explicit_key {
                (Some(k), "arg")
            } else if let Some(env_hex) = env_key_raw.as_deref() {
                (Some(parse_title_key_hex(env_hex)?), "env:AETHER_PAK_KEY")
            } else {
                return Err("encryption enabled (encrypt=true) requires title_key, key_hex, encryption_key, or AETHER_PAK_KEY".into());
            }
        } else {
            (None, "none")
        };

        let unified = if let Some(us) = unified_scene {
            let mut cloned = us.clone();
            for ent in cloned.entities.values_mut() {
                let is_root = ent.parent.is_none()
                    && ent.tags.contains("root")
                    && ent.name.eq_ignore_ascii_case("World");
                if !is_root && ent.mesh.is_none() && ent.light.is_none() && ent.camera.is_none() {
                    ent.mesh = Some(MeshRef {
                        asset_path: infer_primitive_mesh_key(&ent.name),
                        ..Default::default()
                    });
                }
            }
            cloned.propagate_transforms();
            cloned
        } else {
            self.build_unified_scene_for_cook(&project_snapshot)?
        };
        self.cook_scene_package_internal(
            &out_dir,
            &unified,
            shader_bundle,
            resolved_key.as_ref().map(|k| k.as_bytes()),
            platform_target,
            tex_dim,
            &project_snapshot,
            key_source,
            Some(args),
            audio_clips,
            provenance,
            validate_orm,
            orm_checked_files,
            None,
        )
    }

    fn build_unified_scene_for_cook(
        &self,
        project_snapshot: &Value,
    ) -> Result<UnifiedScene, String> {
        if let Some(aether_txt) = project_snapshot.get("unified_aether").and_then(Value::as_str) {
            let mut scene = UnifiedScene::from_aether_text(aether_txt)
                .map_err(|e| format!("parse unified_aether snapshot failed: {e}"))?;
            scene.propagate_transforms();
            return Ok(scene);
        }

        let mut unified = UnifiedScene::from_scene_graph(&self.scene);
        if unified.len() <= 1 {
            if let Some(entities) = project_snapshot
                .get("world_scene")
                .and_then(|w| w.get("entities"))
                .and_then(Value::as_array)
            {
                let default_mid = unified
                    .materials
                    .keys()
                    .next()
                    .copied()
                    .unwrap_or_else(|| unified.alloc_material("default"));
                for (idx, item) in entities.iter().enumerate() {
                    let eid = EntityId(
                        item.get("id")
                            .and_then(Value::as_u64)
                            .unwrap_or((idx + 2) as u64),
                    );
                    if unified.entities.contains_key(&eid) {
                        continue;
                    }
                    let kind = item
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("cube");
                    let mut ent = UnifiedEntity::new(eid, format!("{kind}_{}", eid.0));
                    if let Some(pos) = read_vec3_any(item, &["pos", "position"]) {
                        ent.transform.translation = pos;
                    }
                    ent.material = Some(default_mid);
                    ent.mesh = Some(MeshRef {
                        asset_path: infer_primitive_mesh_key(kind),
                        ..Default::default()
                    });
                    unified.entities.insert(eid, ent);
                }
            }
        }

        for ent in unified.entities.values_mut() {
            let is_root = ent.parent.is_none()
                && ent.tags.contains("root")
                && ent.name.eq_ignore_ascii_case("World");
            if !is_root && ent.mesh.is_none() && ent.light.is_none() && ent.camera.is_none() {
                ent.mesh = Some(MeshRef {
                    asset_path: infer_primitive_mesh_key(&ent.name),
                    ..Default::default()
                });
            }
        }
        unified.propagate_transforms();
        Ok(unified)
    }

    #[allow(clippy::too_many_arguments)]
    fn cook_scene_package_internal(
        &mut self,
        out_dir: &Path,
        unified_scene: &UnifiedScene,
        shader_bundle_override: Option<&PrecompiledShaderBundle>,
        title_key: Option<&[u8; 32]>,
        platform_target: PlatformTarget,
        tex_dim: u32,
        project_snapshot: &Value,
        key_source: &str,
        args_opt: Option<&Value>,
        audio_clips: &[CookableAudioClip],
        provenance: bool,
        validate_orm: bool,
        orm_checked_files: usize,
        shipped: Option<&crate::shipped::ShippedAssets>,
    ) -> Result<Value, String> {
        let t0 = Instant::now();
        let (albedo_rgba, normal_rgba, orm_rgba) = synthesize_pbr_textures(tex_dim);
        let bc7_albedo = compress_rgba_to_bc7_mode6(tex_dim, tex_dim, &albedo_rgba);
        let bc7_normal = compress_rgba_to_bc7_mode6(tex_dim, tex_dim, &normal_rgba);
        let bc7_orm = compress_rgba_to_bc7_mode6(tex_dim, tex_dim, &orm_rgba);

        let mut bc7_entries: Vec<(String, [u32; 2], Vec<u8>)> = vec![
            ("textures/albedo.bc7".into(), [tex_dim, tex_dim], bc7_albedo),
            ("textures/normal.bc7".into(), [tex_dim, tex_dim], bc7_normal),
            ("textures/orm.bc7".into(), [tex_dim, tex_dim], bc7_orm),
        ];
        let mut raw_total = (albedo_rgba.len() + normal_rgba.len() + orm_rgba.len()) as u64;

        if let Some(custom_textures) = project_snapshot.get("textures").and_then(Value::as_array) {
            for (idx, item) in custom_textures.iter().enumerate() {
                let raw_name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("custom");
                let w = (item.get("width").and_then(Value::as_u64).unwrap_or(16) as u32).max(4);
                let h = (item.get("height").and_then(Value::as_u64).unwrap_or(16) as u32).max(4);
                let w = (w / 4) * 4;
                let h = (h / 4) * 4;
                if let Some(arr) = item.get("rgba").and_then(Value::as_array) {
                    let expected = (w as usize) * (h as usize) * 4;
                    if arr.len() == expected {
                        let rgba: Vec<u8> = arr
                            .iter()
                            .map(|v| v.as_u64().unwrap_or(255).min(255) as u8)
                            .collect();
                        let encoded = compress_rgba_to_bc7_mode6(w, h, &rgba);
                        raw_total += rgba.len() as u64;
                        let entry_name = if raw_name.starts_with("textures/") && raw_name.ends_with(".bc7") {
                            raw_name.to_string()
                        } else {
                            format!("textures/custom_{idx}.bc7")
                        };
                        bc7_entries.push((entry_name, [w, h], encoded));
                    }
                }
            }
        }
        if let Some(assets) = shipped {
            bc7_entries.clear();
            raw_total = 0;
            for t in &assets.textures {
                raw_total += t.rgba.len() as u64;
                bc7_entries.push((
                    t.name.clone(),
                    [t.width, t.height],
                    compress_rgba_to_bc7_mode6(t.width, t.height, &t.rgba),
                ));
            }
        }
        let bc7_total: u64 = bc7_entries.iter().map(|(_, _, b)| b.len() as u64).sum();

        // Cook BC6H HDR sky panorama environment.
        let (env_w, env_h, env_rgb) = match shipped {
            Some(s) => s.environment.clone(),
            None => build_hdr_sky_panorama(project_snapshot),
        };
        let bc6h_env = compress_rgb_f32_to_bc6h_ufloat(env_w, env_h, &env_rgb);
        let bc6h_total = bc6h_env.len() as u64;
        let hdr_raw_total = (env_rgb.len() * std::mem::size_of::<f32>()) as u64;

        self.vram_uncompressed_bytes = raw_total;
        self.vram_bc7_bytes = bc7_total;
        let savings_ratio = raw_total as f64 / bc7_total.max(1) as f64;

        // Cook meshes from UnifiedScene entities, TerrainSystem, and snapshot meshes.
        let shipped_meshes = shipped.map(|s| {
            json!({"meshes": s.meshes.iter().map(|m| m.to_json()).collect::<Vec<_>>()})
        });
        let cooked_meshes = collect_cooked_meshes(
            unified_scene,
            self.terrain.as_ref(),
            shipped_meshes.as_ref().unwrap_or(project_snapshot),
        );
        let meshes_bytes = serde_json::to_vec(&cooked_meshes).map_err(|e| e.to_string())?;

        // Build or reuse PrecompiledShaderBundle (WGSL + SPIR-V + optional DXIL).
        let (shader_bundle, shader_targets) = if let Some(existing) = shader_bundle_override {
            let targets = collect_bundle_target_names(existing);
            (existing.clone(), targets)
        } else {
            compile_scene_shader_bundle(unified_scene)?
        };

        let aether_text = unified_scene.to_aether_text();
        let scene_json = serde_json::to_vec_pretty(&json!({
            "nodes": self.scene_nodes_json(),
            "foliage_count": self.foliage.len(),
            "gpu_particles": self.gpu_particles_count,
        }))
        .map_err(|e| e.to_string())?;
        let project_bytes =
            serde_json::to_vec_pretty(project_snapshot).map_err(|e| e.to_string())?;

        let mut texture_extents = serde_json::Map::new();
        for (name, ext, _) in &bc7_entries {
            texture_extents.insert(name.clone(), json!(ext));
        }

        let inner_manifest = serde_json::to_vec_pretty(&json!({
            "version": 1,
            "tex_dim": tex_dim,
            "env_extent": [env_w, env_h],
            "scene_entry": "scene.aether",
            "mesh_entry": "meshes/scene_meshes.json",
            "shader_bundle": aether_render::DEFAULT_SHADER_BUNDLE_ENTRY,
            "mesh_count": cooked_meshes.len(),
            "bc7_texture_count": bc7_entries.len(),
            "bc6h_texture_count": 1,
            "shader_entries": shader_bundle.entries.len(),
            "shader_targets": shader_targets,
            "texture_extents": Value::Object(texture_extents),
        }))
        .map_err(|e| e.to_string())?;

        let mut writer = ApakWriter::new();
        writer.add_entry("scene.aether", aether_text.as_bytes());
        writer.add_entry("manifest.json", &inner_manifest);
        writer.add_entry("meshes/scene_meshes.json", &meshes_bytes);
        for (name, _, data) in &bc7_entries {
            writer.add_entry(name, data);
        }
        writer.add_entry("textures/env_sky.bc6h", &bc6h_env);
        writer.add_shader_bundle(&shader_bundle);
        writer.add_entry("project.aether.json", &project_bytes);
        writer.add_entry("scene_graph.json", &scene_json);
        let mut cooked_audio_meta = Vec::with_capacity(audio_clips.len());
        let mut used_audio_entries = std::collections::HashSet::new();
        for (idx, clip) in audio_clips.iter().enumerate() {
            let cooked = cook_audio_bytes(
                &clip.name,
                clip.raw_bytes.as_deref(),
                &clip.ext,
                &clip.samples,
                clip.sample_rate,
                clip.channels,
            )?;
            let mut entry_name = cooked.entry_name.clone();
            if !used_audio_entries.insert(entry_name.clone()) {
                let stem = entry_name
                    .trim_start_matches("audio/")
                    .trim_end_matches(".wav");
                let ext_clean: String = clip
                    .ext
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .collect();
                let ext_candidate = if ext_clean.is_empty() {
                    format!("audio/{stem}_{}.wav", idx + 1)
                } else {
                    format!("audio/{stem}_{ext_clean}.wav")
                };
                if used_audio_entries.insert(ext_candidate.clone()) {
                    entry_name = ext_candidate;
                } else {
                    entry_name = format!("audio/{stem}_{}.wav", idx + 1);
                    used_audio_entries.insert(entry_name.clone());
                }
            }
            writer.add_audio_entry(&entry_name, &cooked.bytes);
            cooked_audio_meta.push(json!({
                "entry": entry_name,
                "sample_rate": cooked.sample_rate,
                "channels": cooked.channels,
                "frame_count": cooked.frame_count,
                "duration_secs": cooked.duration_secs,
                "lufs_estimated": cooked.lufs_estimated,
                "peak_dbfs": cooked.peak_dbfs,
                "used_ffmpeg": cooked.used_ffmpeg,
                "bytes": cooked.bytes.len(),
            }));
        }

        let provenance_manifest = if provenance {
            let mut prov_records: Vec<aether_render::asset_cook::ProvenanceAssetRecord> = Vec::new();
            let mut seen_paths = std::collections::HashSet::new();
            if let Some(in_dir_str) = args_opt.and_then(|a| a["input_dir"].as_str()) {
                let in_dir = PathBuf::from(in_dir_str);
                if in_dir.is_dir() {
                    let mut reg = aether_core::asset_meta::AssetRegistry::new();
                    let _ = reg.scan_root(&in_dir)?;
                    for (id, p, meta_opt) in reg.list_entries() {
                        let rel = p
                            .strip_prefix(&in_dir)
                            .unwrap_or(&p)
                            .to_string_lossy()
                            .replace('\\', "/");
                        if seen_paths.insert(rel.clone()) {
                            let kind = meta_opt.as_ref().map_or("asset", |m| m.kind.as_str());
                            let prov = meta_opt.as_ref().and_then(|m| m.ai_provenance.as_ref());
                            prov_records.push(
                                aether_render::asset_cook::ProvenanceAssetRecord::from_asset_meta(
                                    id, &rel, kind, prov,
                                )?,
                            );
                        }
                    }
                }
            }
            for clip in audio_clips {
                let rel = format!("audio/{}", clip.name);
                if seen_paths.insert(rel.clone()) {
                    let id = aether_core::asset_meta::AssetId::deterministic_from_path(&rel);
                    prov_records.push(
                        aether_render::asset_cook::ProvenanceAssetRecord::from_asset_meta(
                            id, &rel, "audio", None,
                        )?,
                    );
                }
            }
            if prov_records.is_empty() {
                let id = aether_core::asset_meta::AssetId::deterministic_from_path("scene_graph.json");
                prov_records.push(
                    aether_render::asset_cook::ProvenanceAssetRecord::from_asset_meta(
                        id,
                        "scene_graph.json",
                        "scene",
                        None,
                    )?,
                );
            }
            let manifest = aether_render::asset_cook::build_provenance_manifest(&prov_records)?;
            let pretty = manifest.to_json_pretty()?;
            let bytes = format!("{pretty}\n").into_bytes();
            writer.add_entry("provenance_manifest.json", &bytes);
            Some(bytes)
        } else {
            None
        };

        fs::create_dir_all(out_dir)
            .map_err(|e| format!("create package dir {}: {e}", out_dir.display()))?;
        let apak_path = out_dir.join("game.apak");

        let encrypted = title_key.is_some();
        let (apak_bytes_len, entry_count) = if let Some(key) = title_key {
            writer.write_encrypted(&apak_path, key)?;
            let disk_bytes = fs::read(&apak_path)
                .map_err(|e| format!("read back {}: {e}", apak_path.display()))?;
            let reader = ApakReader::open_encrypted(&disk_bytes, key)?;
            reader.verify_all()?;
            let decoded_bundle = reader
                .read_shader_bundle()?
                .ok_or_else(|| "missing shader bundle after encrypted cook".to_string())?;
            if decoded_bundle.entries.len() != shader_bundle.entries.len() {
                return Err("shader bundle round-trip entry count mismatch".to_string());
            }
            (disk_bytes.len(), reader.len())
        } else {
            writer
                .write_to_file(&apak_path)
                .map_err(|e| format!("write {}: {e}", apak_path.display()))?;
            let disk_bytes = fs::read(&apak_path)
                .map_err(|e| format!("read back {}: {e}", apak_path.display()))?;
            let reader = ApakReader::open(&disk_bytes)?;
            reader.verify_all()?;
            let _ = reader.read_shader_bundle()?;
            (disk_bytes.len(), reader.len())
        };

        let apak_version = if encrypted { 2 } else { 1 };
        let profile = platform_target.profile();
        let manifest = json!({
            "engine": "Aether Engine",
            "version": env!("CARGO_PKG_VERSION"),
            "apak_file": "game.apak",
            "apak_version": apak_version,
            "encrypted": encrypted,
            "key_env": if encrypted { Value::String("AETHER_PAK_KEY".into()) } else { Value::Null },
            "tex_dim": tex_dim,
            "env_extent": [env_w, env_h],
            "apak_bytes": apak_bytes_len,
            "apak_entries": entry_count,
            "mesh_count": cooked_meshes.len(),
            "bc7_texture_count": bc7_entries.len(),
            "bc6h_texture_count": 1,
            "shader_entries": shader_bundle.entries.len(),
            "shader_targets": shader_targets,
            "cooked_audio_count": cooked_audio_meta.len(),
            "cooked_audio": cooked_audio_meta,
            "vram_uncompressed_bytes": raw_total,
            "vram_bc7_bytes": bc7_total,
            "vram_bc6h_bytes": bc6h_total,
            "vram_hdr_uncompressed_bytes": hdr_raw_total,
            "vram_savings_ratio": savings_ratio,
            "entity_count": unified_scene.len().max(self.scene.len()),
            "foliage_count": self.foliage.len(),
            "gpu_particles": self.gpu_particles_count,
        });
        write_package_sidecars(out_dir, &manifest, &profile, encrypted)?;

        let mut files_written = vec![
            "game.apak",
            "aether_manifest.json",
            "platform_config.json",
            "run_game.bat",
            "run_game.sh",
        ];
        let provenance_manifest_path = if let Some(bytes) = provenance_manifest {
            let p = out_dir.join("provenance_manifest.json");
            fs::write(&p, &bytes).map_err(|e| format!("write {}: {e}", p.display()))?;
            files_written.push("provenance_manifest.json");
            Some(p.display().to_string())
        } else {
            None
        };

        self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;

        Ok(json!({
            "ok": true,
            "verified": true,
            "encrypted": encrypted,
            "apak_version": apak_version,
            "key_env": if encrypted { Value::String("AETHER_PAK_KEY".into()) } else { Value::Null },
            "key_source": key_source,
            "validate_orm": validate_orm,
            "provenance": provenance,
            "provenance_manifest_path": provenance_manifest_path,
            "orm_checked_files": orm_checked_files,
            "output_dir": out_dir.display().to_string(),
            "apak_path": apak_path.display().to_string(),
            "apak_bytes": apak_bytes_len,
            "apak_entries": entry_count,
            "mesh_count": cooked_meshes.len(),
            "bc7_texture_count": bc7_entries.len(),
            "bc6h_texture_count": 1,
            "shader_entries": shader_bundle.entries.len(),
            "shader_targets": shader_targets,
            "cooked_audio_count": cooked_audio_meta.len(),
            "vram_uncompressed_bytes": raw_total,
            "vram_bc7_bytes": bc7_total,
            "vram_bc6h_bytes": bc6h_total,
            "vram_savings_ratio": savings_ratio,
            "platform_target": profile.display_name,
            "files_written": files_written,
        }))
    }

    /// 12. `native_live_profiler`
    pub fn handle_live_profiler(
        &self,
        last_gpu_ms: Option<(f64, f64)>,
        point_lights: usize,
        platform_target: PlatformTarget,
        backend: &str,
        adapter: &str,
    ) -> Value {
        let (gpu_pbr_ms, gpu_total_ms) = last_gpu_ms.unwrap_or((0.0, 0.0));
        let vram_uncompressed_mb = self.vram_uncompressed_bytes as f64 / (1024.0 * 1024.0);
        let vram_bc7_mb = self.vram_bc7_bytes as f64 / (1024.0 * 1024.0);
        let vram_savings_ratio = if self.vram_bc7_bytes > 0 {
            self.vram_uncompressed_bytes as f64 / self.vram_bc7_bytes as f64
        } else {
            4.0
        };
        let bc7_savings_pct = ((1.0 - (1.0 / vram_savings_ratio.max(1.0))) * 100.0).clamp(0.0, 99.0);
        let meshlet_count = self.scene.len() * 64 + self.foliage.len() * 4;

        json!({
            "ok": true,
            "gpu_total_ms": gpu_total_ms,
            "gpu_pbr_ms": gpu_pbr_ms,
            "gpu_ms": gpu_total_ms,
            "cpu_tick_ms": self.last_cpu_tick_ms,
            "cpu_ms": self.last_cpu_tick_ms,
            "vram_uncompressed_mb": vram_uncompressed_mb,
            "vram_bc7_mb": vram_bc7_mb,
            "vram_mb": vram_bc7_mb.max(32.0),
            "vram_savings_ratio": vram_savings_ratio,
            "bc7_savings_pct": bc7_savings_pct,
            "entity_count": self.scene.len(),
            "foliage_count": self.foliage.len(),
            "gpu_particles": self.gpu_particles_count,
            "particle_count": self.gpu_particles_count,
            "meshlet_count": meshlet_count,
            "point_lights": point_lights,
            "platform_target": platform_target.profile().display_name,
            "backend": backend,
            "adapter": adapter,
        })
    }

    /// Wave 1: `native_water_system` — Gerstner ocean, spline rivers, and Archimedes buoyancy.
    pub fn handle_water_system(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("status");
        match action {
            "configure_ocean" => {
                let preset_str = args["preset"].as_str().unwrap_or("coastal");
                let preset = aether_core::SeaStatePreset::from_str_lossy(preset_str);
                self.water_world.ocean = Some(aether_core::OceanConfig::from_preset(preset));
                if args["add_default_river"].as_bool().unwrap_or(false) && self.water_world.rivers.is_empty() {
                    self.water_world.rivers.push(aether_core::RiverSpline::default_winding_river());
                }
                Ok(json!({
                    "ok": true,
                    "preset": preset.label(),
                    "band_count": self.water_world.ocean.as_ref().map_or(0, |o| o.bands.len()),
                    "river_count": self.water_world.rivers.len(),
                    "wgsl_bytes": aether_render::water_shader_wgsl().len(),
                }))
            }
            "add_river" => {
                self.water_world.rivers.push(aether_core::RiverSpline::default_winding_river());
                Ok(json!({ "ok": true, "river_count": self.water_world.rivers.len() }))
            }
            "sample" => {
                let x = args["x"].as_f64().unwrap_or(0.0) as f32;
                let z = args["z"].as_f64().unwrap_or(0.0) as f32;
                let t = args["time_s"].as_f64().unwrap_or(0.0) as f32;
                let s = self.water_world.sample(x, z, t);
                Ok(json!({
                    "ok": true,
                    "height": s.height,
                    "normal": s.normal,
                    "velocity": s.velocity,
                    "foam": s.foam,
                    "depth": s.depth,
                }))
            }
            "step_buoyancy" => {
                let steps = args["steps"].as_u64().unwrap_or(30).clamp(1, 600) as u32;
                let dt = args["dt"].as_f64().unwrap_or(1.0 / 60.0) as f32;
                let mut t = args["time_s"].as_f64().unwrap_or(0.0) as f32;
                for _ in 0..steps {
                    t += dt;
                    self.buoyancy_body.step(&self.water_world, t, dt);
                }
                Ok(json!({
                    "ok": true,
                    "steps": steps,
                    "position": self.buoyancy_body.position,
                    "velocity": self.buoyancy_body.velocity,
                    "submerged_fraction": self.buoyancy_body.submerged_fraction,
                }))
            }
            "status" => Ok(json!({
                "ok": true,
                "has_ocean": self.water_world.ocean.is_some(),
                "river_count": self.water_world.rivers.len(),
                "buoyancy_y": self.buoyancy_body.position[1],
                "submerged_fraction": self.buoyancy_body.submerged_fraction,
            })),
            other => Err(format!("unknown native_water_system action '{other}'")),
        }
    }

    /// Wave 1: `native_pcg_graph` — non-destructive PCG node graph evaluation and scene spawning.
    pub fn handle_pcg_graph(
        &mut self,
        args: &Value,
        unified_scene: Option<&mut UnifiedScene>,
    ) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("run_preset");
        if let Some(seed) = args["seed"].as_u64() {
            self.pcg_graph.seed = seed;
        }
        if let Some(preset) = args["preset"].as_str() {
            let seed = self.pcg_graph.seed;
            self.pcg_graph = match preset.trim().to_ascii_lowercase().as_str() {
                "highway" | "road" | "spline_highway" => aether_core::PcgGraph::preset_spline_highway(seed),
                "city" | "urban" | "city_district" => aether_core::PcgGraph::preset_city_district(seed),
                _ => aether_core::PcgGraph::preset_alpine_forest(seed),
            };
        }
        match action {
            "run_preset" | "evaluate_custom" => {
                let res = self.pcg_graph.evaluate(&aether_core::PcgContext::default())?;
                Ok(json!({
                    "ok": true,
                    "graph": self.pcg_graph.name,
                    "node_count": self.pcg_graph.nodes.len(),
                    "spawned_points": res.spawned.len(),
                    "eval_ms": res.eval_ms,
                    "deterministic_hash": format!("{:016x}", res.deterministic_hash),
                }))
            }
            "spawn_into_scene" => {
                let res = self.pcg_graph.evaluate(&aether_core::PcgContext::default())?;
                let cap = args["max_spawn"].as_u64().unwrap_or(128).min(512) as usize;
                let mut spawned_entities = 0usize;
                if let Some(scene) = unified_scene {
                    for (i, pt) in res.spawned.iter().take(cap).enumerate() {
                        let name = format!("PCG_{}_{i}", pt.asset_id);
                        let eid = scene.spawn(name);
                        if let Some(ent) = scene.get_mut(eid) {
                            ent.transform.translation = pt.position;
                            ent.transform.scale = pt.scale;
                            ent.mesh = Some(MeshRef {
                                asset_path: "primitive:cube".to_string(),
                                asset_id: Some(pt.asset_id.clone()),
                                ..Default::default()
                            });
                            spawned_entities += 1;
                        }
                    }
                    scene.propagate_transforms();
                }
                Ok(json!({
                    "ok": true,
                    "graph": self.pcg_graph.name,
                    "evaluated_points": res.spawned.len(),
                    "spawned_entities": spawned_entities,
                    "eval_ms": res.eval_ms,
                }))
            }
            "status" => Ok(json!({
                "ok": true,
                "graph": self.pcg_graph.name,
                "seed": self.pcg_graph.seed,
                "nodes": self.pcg_graph.nodes.len(),
                "edges": self.pcg_graph.edges.len(),
            })),
            other => Err(format!("unknown native_pcg_graph action '{other}'")),
        }
    }

    /// Wave 1: `native_world_partition` — Data Layers, OFPA actor manifests, velocity streaming, and HLOD bake.
    pub fn handle_world_partition(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("status");
        match action {
            "register_entity" => {
                let eid = parse_u32_id(args.get("entity_id")).unwrap_or(1);
                let pos = read_vec3_any(args, &["position"]).unwrap_or([0.0; 3]);
                let layer = args["data_layer"].as_str().unwrap_or("Base");
                let rec = self.streaming_partition.register_actor(eid, pos, layer, b"mcp_actor");
                Ok(json!({
                    "ok": true,
                    "entity_id": rec.entity_id,
                    "cell": [rec.cell.x, rec.cell.z],
                    "ofpa_path": rec.relative_path,
                    "content_hash": format!("{:016x}", rec.content_hash),
                }))
            }
            "stream_update" => {
                let pos = read_vec3_any(args, &["position"]).unwrap_or([0.0; 3]);
                let vel = read_vec3_any(args, &["velocity"]).unwrap_or([0.0; 3]);
                let look = args["lookahead_s"].as_f64().unwrap_or(0.5) as f32;
                let delta = self.streaming_partition.update_with_velocity(pos, vel, look);
                Ok(json!({
                    "ok": true,
                    "loaded_cells": self.streaming_partition.loaded_cell_count(),
                    "hlod_cells": self.streaming_partition.hlod_cell_count(),
                    "delta_loaded": delta.loaded_cells.len(),
                    "delta_hlod": delta.hlod_cells.len(),
                    "delta_unloaded": delta.unloaded_cells.len(),
                    "evicted_for_budget": delta.evicted_for_budget.len(),
                }))
            }
            "toggle_data_layer" => {
                let layer = args["data_layer"].as_str().unwrap_or("NightLighting");
                let st = match args["state"].as_str().unwrap_or("activated").to_ascii_lowercase().as_str() {
                    "unloaded" => aether_core::DataLayerState::Unloaded,
                    "loaded" | "loaded_runtime" => aether_core::DataLayerState::LoadedRuntime,
                    _ => aether_core::DataLayerState::Activated,
                };
                self.streaming_partition.set_data_layer_state(layer, st);
                Ok(json!({
                    "ok": true,
                    "data_layer": layer,
                    "active": self.streaming_partition.is_layer_active(layer),
                }))
            }
            "bake_hlod" => {
                let cx = args["cell_x"].as_i64().unwrap_or(0) as i32;
                let cz = args["cell_z"].as_i64().unwrap_or(0) as i32;
                let side = 12usize;
                let mut pos = Vec::new();
                let mut norm = Vec::new();
                let mut uv = Vec::new();
                let mut idx = Vec::new();
                for z in 0..=side {
                    for x in 0..=side {
                        pos.push([x as f32, 0.0, z as f32]);
                        norm.push([0.0, 1.0, 0.0]);
                        uv.push([x as f32 / side as f32, z as f32 / side as f32]);
                    }
                }
                let st = (side + 1) as u32;
                for z in 0..side as u32 {
                    for x in 0..side as u32 {
                        let i = z * st + x;
                        idx.extend_from_slice(&[i, i + st, i + 1, i + 1, i + st, i + st + 1]);
                    }
                }
                let cell = aether_core::CellCoord { x: cx, z: cz };
                let bundle = aether_core::HlodClusterBaker::bake_cell_hlod(
                    cell,
                    &[aether_core::HlodInputMesh { positions: pos, normals: norm, uvs: uv, indices: idx }],
                );
                let tiers: Vec<Value> = bundle
                    .tiers
                    .iter()
                    .map(|t| json!({ "level": t.level, "original_triangles": t.original_triangles, "reduced_triangles": t.reduced_triangles }))
                    .collect();
                let orig = bundle.total_original_triangles;
                self.streaming_partition.register_hlod_bundle(bundle);
                Ok(json!({
                    "ok": true,
                    "cell": [cx, cz],
                    "original_triangles": orig,
                    "tiers": tiers,
                }))
            }
            "status" => Ok(json!({
                "ok": true,
                "actors": self.streaming_partition.actor_count(),
                "loaded_cells": self.streaming_partition.loaded_cell_count(),
                "hlod_cells": self.streaming_partition.hlod_cell_count(),
                "data_layers": self.streaming_partition.data_layers.len(),
            })),
            other => Err(format!("unknown native_world_partition action '{other}'")),
        }
    }

    /// Wave 1: `native_substrate_material` — Substrate multi-lobe BSDF presets & Debug ViewModes.
    pub fn handle_substrate_material(
        &mut self,
        args: &Value,
        renderer: &mut Renderer,
    ) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("status");
        match action {
            "apply_preset" => {
                let preset = args["preset"].as_str().unwrap_or("clearcoat");
                self.substrate_material = aether_render::SubstrateMaterial::from_preset_name(preset);
                let gpu = self.substrate_material.pack_gpu();
                Ok(json!({
                    "ok": true,
                    "material": self.substrate_material.name,
                    "model": self.substrate_material.base.model.label(),
                    "gpu_slab_bytes": std::mem::size_of_val(&gpu),
                }))
            }
            "set_viewmode" => {
                let vm_str = args["viewmode"].as_str().unwrap_or("lit");
                let vm = aether_render::DebugViewMode::from_str_lossy(vm_str);
                renderer.set_debug_view_mode(vm);
                Ok(json!({
                    "ok": true,
                    "viewmode": vm.as_str(),
                    "shader_index": vm.shader_index(),
                }))
            }
            "compile_wgsl" => Ok(json!({
                "ok": true,
                "wgsl_bytes": aether_render::substrate_wgsl_library().len(),
                "material": self.substrate_material.name,
            })),
            "status" => Ok(json!({
                "ok": true,
                "material": self.substrate_material.name,
                "model": self.substrate_material.base.model.label(),
                "viewmode": renderer.debug_view_mode().as_str(),
            })),
            other => Err(format!("unknown native_substrate_material action '{other}'")),
        }
    }

    /// Wave 1: `native_niagara_vfx` — Niagara multi-emitter VFX presets & 2D/3D Eulerian fluid solver.
    pub fn handle_niagara_vfx(
        &mut self,
        args: &Value,
        renderer: &mut Renderer,
    ) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("status");
        match action {
            "load_preset" | "apply_gpu_particles" => {
                if let Some(preset) = args["preset"].as_str() {
                    self.vfx_system = aether_render::VfxSystem::from_preset_name(preset);
                }
                let cfg = self.vfx_system.to_gpu_particle_config();
                let apply = action == "apply_gpu_particles" || args["apply_gpu"].as_bool().unwrap_or(true);
                if apply {
                    self.gpu_particles_count = cfg.count;
                    renderer.configure_gpu_particles(Some(cfg));
                }
                Ok(json!({
                    "ok": true,
                    "system": self.vfx_system.name,
                    "emitters": self.vfx_system.emitters.len(),
                    "gpu_particles": cfg.count,
                    "applied_to_gpu": apply,
                }))
            }
            "step_fluid" => {
                let steps = args["steps"].as_u64().unwrap_or(10).clamp(1, 120) as u32;
                let dt = args["dt"].as_f64().unwrap_or(1.0 / 60.0) as f32;
                self.fluid_solver.inject_source([12.0, 3.0, 0.0], 2.8, 2.2, 2.8, [0.0, 1.4, 0.0]);
                for _ in 0..steps {
                    self.fluid_solver.step(dt);
                }
                let st = self.fluid_solver.stats();
                Ok(json!({
                    "ok": true,
                    "steps_executed": st.steps_executed,
                    "total_smoke": st.total_smoke,
                    "max_temperature": st.max_temperature,
                    "max_speed": st.max_speed,
                    "max_divergence": st.max_divergence,
                    "active_cells": st.active_cells,
                    "wgsl_bytes": aether_render::fluid_compute_wgsl().len(),
                }))
            }
            "status" => {
                let st = self.fluid_solver.stats();
                Ok(json!({
                    "ok": true,
                    "system": self.vfx_system.name,
                    "fluid_steps": st.steps_executed,
                    "active_fluid_cells": st.active_cells,
                }))
            }
            other => Err(format!("unknown native_niagara_vfx action '{other}'")),
        }
    }
}

fn resolve_package_dir(args: &Value) -> PathBuf {
    if let Some(dir) = args["output_dir"].as_str().filter(|s| !s.trim().is_empty()) {
        return PathBuf::from(dir);
    }
    if let Some(out_path) = args["output_path"].as_str().filter(|s| !s.trim().is_empty()) {
        let p = Path::new(out_path);
        if p.is_absolute() {
            return if p.extension().is_some() {
                p.parent().unwrap_or(p).to_path_buf()
            } else {
                p.to_path_buf()
            };
        }
    }
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("AetherEngine")
        .join("packaged-game")
}

fn parse_u32_id(val: Option<&Value>) -> Option<u32> {
    let v = val?;
    if let Some(n) = v.as_u64() {
        return Some(n as u32);
    }
    if let Some(s) = v.as_str() {
        return s.parse::<u32>().ok();
    }
    None
}

fn read_vec3_any(args: &Value, keys: &[&str]) -> Option<[f32; 3]> {
    for &k in keys {
        if let Some(arr) = args.get(k).and_then(Value::as_array) {
            if arr.len() >= 3 {
                return Some([
                    arr[0].as_f64()? as f32,
                    arr[1].as_f64()? as f32,
                    arr[2].as_f64()? as f32,
                ]);
            } else if arr.len() == 2 {
                return Some([arr[0].as_f64()? as f32, 0.0, arr[1].as_f64()? as f32]);
            }
        }
    }
    None
}

fn read_vec2_or_vec3_xz(args: &Value, keys: &[&str], default_y_for_2d: f32) -> Option<[f32; 3]> {
    for &k in keys {
        if let Some(arr) = args.get(k).and_then(Value::as_array) {
            if arr.len() >= 3 {
                return Some([
                    arr[0].as_f64()? as f32,
                    arr[1].as_f64()? as f32,
                    arr[2].as_f64()? as f32,
                ]);
            } else if arr.len() == 2 {
                return Some([
                    arr[0].as_f64()? as f32,
                    default_y_for_2d,
                    arr[1].as_f64()? as f32,
                ]);
            }
        }
    }
    None
}

fn euler_deg_to_quat(rot_deg: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::YXZ,
        rot_deg[1].to_radians(),
        rot_deg[0].to_radians(),
        rot_deg[2].to_radians(),
    )
}

fn parse_logic_node_kind(kind: &str, params: &Value) -> LogicNodeKind {
    match kind.to_ascii_lowercase().as_str() {
        "on_tick" | "ontick" => LogicNodeKind::OnTick,
        "on_begin_play" | "onbeginplay" => LogicNodeKind::OnBeginPlay,
        "on_input_action" | "oninputaction" => LogicNodeKind::OnInputAction(
            params["action_name"]
                .as_str()
                .or_else(|| params["input"].as_str())
                .unwrap_or("jump")
                .to_string(),
        ),
        "on_overlap" | "onoverlap" => {
            LogicNodeKind::OnOverlap(params["entity"].as_u64().unwrap_or(1) as u32)
        }
        "branch" => LogicNodeKind::Branch,
        "compare" => {
            let op = match params["op"].as_str().unwrap_or("gt") {
                "eq" => CompareOp::Eq,
                "ne" => CompareOp::Ne,
                "lt" => CompareOp::Lt,
                "le" => CompareOp::Le,
                "ge" => CompareOp::Ge,
                _ => CompareOp::Gt,
            };
            let rhs = params["rhs"].as_f64().unwrap_or(0.0) as f32;
            LogicNodeKind::Compare { op, rhs }
        }
        "math_op" | "mathop" => {
            let op = match params["op"].as_str().unwrap_or("add") {
                "sub" => MathOpKind::Sub,
                "mul" => MathOpKind::Mul,
                "div" => MathOpKind::Div,
                "min" => MathOpKind::Min,
                "max" => MathOpKind::Max,
                _ => MathOpKind::Add,
            };
            let rhs = params["rhs"].as_f64().unwrap_or(1.0) as f32;
            LogicNodeKind::MathOp { op, rhs }
        }
        "set_transform" | "settransform" => LogicNodeKind::SetTransform {
            entity: params["entity"].as_u64().unwrap_or(1) as u32,
            delta_pos: read_vec3_any(params, &["delta_pos", "pos"]).unwrap_or([0.0, 0.1, 0.0]),
        },
        "apply_impulse" | "applyimpulse" => LogicNodeKind::ApplyImpulse {
            entity: params["entity"].as_u64().unwrap_or(1) as u32,
            impulse: read_vec3_any(params, &["impulse"]).unwrap_or([0.0, 5.0, 0.0]),
        },
        "spawn_prefab" | "spawnprefab" => LogicNodeKind::SpawnPrefab {
            prefab: params["prefab"]
                .as_str()
                .unwrap_or("guard_tower")
                .to_string(),
            pos: read_vec3_any(params, &["pos", "position"]).unwrap_or([0.0, 0.0, 0.0]),
        },
        "play_sound" | "playsound" => LogicNodeKind::PlaySound {
            preset: params["preset"]
                .as_str()
                .or_else(|| params["sound"].as_str())
                .unwrap_or("chime")
                .to_string(),
        },
        "set_weather" | "setweather" => LogicNodeKind::SetWeather {
            preset: params["preset"].as_str().unwrap_or("rain").to_string(),
        },
        "set_var" | "setvar" => LogicNodeKind::SetVar(
            params["name"].as_str().unwrap_or("score").to_string(),
            params["value"].as_f64().unwrap_or(1.0) as f32,
        ),
        "get_var" | "getvar" => {
            LogicNodeKind::GetVar(params["name"].as_str().unwrap_or("score").to_string())
        }
        _ => LogicNodeKind::EmitEvent(
            params["event"]
                .as_str()
                .or_else(|| params["label"].as_str())
                .unwrap_or("bp_event")
                .to_string(),
        ),
    }
}

fn logic_action_to_json(action: &LogicAction) -> Value {
    match action {
        LogicAction::SetTransform { entity, delta_pos } => {
            json!({ "type": "SetTransform", "entity": entity, "delta_pos": delta_pos })
        }
        LogicAction::ApplyImpulse { entity, impulse } => {
            json!({ "type": "ApplyImpulse", "entity": entity, "impulse": impulse })
        }
        LogicAction::SpawnPrefab { prefab, pos } => {
            json!({ "type": "SpawnPrefab", "prefab": prefab, "pos": pos })
        }
        LogicAction::PlaySound { preset } => {
            json!({ "type": "PlaySound", "preset": preset })
        }
        LogicAction::SetWeather { preset } => {
            json!({ "type": "SetWeather", "preset": preset })
        }
        LogicAction::EmitEvent(name) => {
            json!({ "type": "EmitEvent", "name": name })
        }
    }
}

impl EditorState {
    /// Complete AAA Animation Editor MCP & Studio UI handler.
    pub fn handle_anim_editor(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("inspect");
        match action {
            "inspect" => Ok(self.anim_editor_inspect_json()),
            "load_preset" => {
                let preset = args["preset"].as_str().unwrap_or("biped_shooter");
                self.anim_editor.load_preset(preset)?;
                self.motion_matcher = None;
                Ok(self.anim_editor_inspect_json())
            }
            "create_clip" => {
                let name = args["name"].as_str().ok_or("create_clip requires 'name'")?;
                let dur = args["duration"].as_f64().unwrap_or(1.5) as f32;
                self.anim_editor.create_clip(name, dur)?;
                self.anim_editor.active_clip = name.to_string();
                Ok(self.anim_editor_inspect_json())
            }
            "set_keyframe" => {
                let clip = args["clip"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| self.anim_editor.active_clip.clone());
                let bone_str = args["bone"]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| args["bone_index"].as_u64().map(|n| n.to_string()))
                    .unwrap_or_else(|| "0".to_string());
                let bone_idx = self
                    .anim_editor
                    .find_bone(&bone_str)
                    .ok_or_else(|| format!("unknown bone '{bone_str}'"))?;
                let time = args["time"].as_f64().unwrap_or(0.0) as f32;
                let pos = read_vec3_any(args, &["pos", "position"]);
                let rot_deg = read_vec3_any(args, &["rot_deg", "rotation_deg", "rot"]);
                let scale = read_vec3_any(args, &["scale"]);
                let interp = match args["interp"]
                    .as_str()
                    .unwrap_or("cubic")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "step" => Interpolation::Step,
                    "linear" => Interpolation::Linear,
                    _ => Interpolation::CubicSpline,
                };
                self.anim_editor
                    .set_keyframe(&clip, bone_idx, time, pos, rot_deg, scale, interp)?;
                Ok(self.anim_editor_inspect_json())
            }
            "delete_keyframe" => {
                let clip = args["clip"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| self.anim_editor.active_clip.clone());
                let bone_str = args["bone"]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| args["bone_index"].as_u64().map(|n| n.to_string()))
                    .unwrap_or_else(|| "0".to_string());
                let bone_idx = self
                    .anim_editor
                    .find_bone(&bone_str)
                    .ok_or_else(|| format!("unknown bone '{bone_str}'"))?;
                let time = args["time"].as_f64().unwrap_or(0.0) as f32;
                let removed = self.anim_editor.delete_keyframe(&clip, bone_idx, time)?;
                let mut out = self.anim_editor_inspect_json();
                out["removed"] = json!(removed);
                Ok(out)
            }
            "mirror_pose" => {
                let clip = args["clip"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| self.anim_editor.active_clip.clone());
                let time = args["time"].as_f64().unwrap_or(0.0) as f32;
                let mirrored = self.anim_editor.mirror_pose_lr(&clip, time)?;
                let mut out = self.anim_editor_inspect_json();
                out["mirrored_pairs"] = json!(mirrored);
                Ok(out)
            }
            "add_notify" => {
                let clip = args["clip"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| self.anim_editor.active_clip.clone());
                let time = args["time"].as_f64().unwrap_or(0.0) as f32;
                let event = args["event"].as_str().unwrap_or("footstep");
                let payload = args["payload"].as_str().unwrap_or("");
                let id = self.anim_editor.add_notify(&clip, time, event, payload)?;
                let mut out = self.anim_editor_inspect_json();
                out["notify_id"] = json!(id);
                Ok(out)
            }
            "remove_notify" => {
                let clip = args["clip"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| self.anim_editor.active_clip.clone());
                let id = args["id"].as_u64().unwrap_or(0) as u32;
                let removed = self.anim_editor.remove_notify(&clip, id);
                let mut out = self.anim_editor_inspect_json();
                out["removed"] = json!(removed);
                Ok(out)
            }
            "add_state" => {
                let name = args["name"].as_str().ok_or("add_state requires 'name'")?;
                let clip = args["clip"]
                    .as_str()
                    .unwrap_or(&self.anim_editor.active_clip)
                    .to_string();
                let blend_space = args["blend_space"].as_str().map(str::to_string);
                let looping = args["looping"].as_bool().unwrap_or(true);
                let speed = args["speed"].as_f64().unwrap_or(1.0) as f32;
                self.anim_editor.add_state(aether_core::AnimStateNode {
                    name: name.to_string(),
                    clip_name: clip,
                    blend_space,
                    looping,
                    speed,
                    editor_pos: [120.0 + self.anim_editor.states.len() as f32 * 40.0, 90.0],
                });
                Ok(self.anim_editor_inspect_json())
            }
            "add_transition" => {
                let from = args["from"].as_str().ok_or("add_transition requires 'from'")?;
                let to = args["to"].as_str().ok_or("add_transition requires 'to'")?;
                let param = args["param"].as_str().unwrap_or("speed");
                let op = match args["op"].as_str().unwrap_or("gt") {
                    "lt" => CompareOp::Lt,
                    "le" => CompareOp::Le,
                    "ge" => CompareOp::Ge,
                    "eq" => CompareOp::Eq,
                    "ne" => CompareOp::Ne,
                    _ => CompareOp::Gt,
                };
                let threshold = args["threshold"].as_f64().unwrap_or(0.5) as f32;
                let duration_s = args["duration_s"].as_f64().unwrap_or(0.18) as f32;
                self.anim_editor.add_transition(aether_core::AnimEdge {
                    from: from.to_string(),
                    to: to.to_string(),
                    param: param.to_string(),
                    op,
                    threshold,
                    duration_s,
                    exit_time: args["exit_time"].as_f64().map(|v| v as f32),
                    inertialize: args["inertialize"].as_bool().unwrap_or(true),
                });
                Ok(self.anim_editor_inspect_json())
            }
            "set_param" => {
                if let Some(obj) = args["params"].as_object() {
                    for (k, v) in obj {
                        if let Some(f) = v.as_f64() {
                            self.anim_editor.set_param(k, f as f32);
                        }
                    }
                } else if let Some(name) = args["name"].as_str() {
                    let val = args["value"].as_f64().unwrap_or(0.0) as f32;
                    self.anim_editor.set_param(name, val);
                }
                let frame = self
                    .anim_editor
                    .evaluate(self.anim_editor.playback_time, 1.0 / 60.0);
                Ok(eval_frame_to_json(&frame))
            }
            "set_blendspace" => {
                let name = args["name"].as_str().unwrap_or("Locomotion2D").to_string();
                let param_x = args["param_x"].as_str().unwrap_or("strafe").to_string();
                let param_y = args["param_y"].as_str().unwrap_or("speed").to_string();
                let samples = args["samples"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|s| {
                                Some(aether_core::BlendSample2D {
                                    clip_name: s["clip"].as_str().or_else(|| s["clip_name"].as_str())?.to_string(),
                                    x: s["x"].as_f64().unwrap_or(0.0) as f32,
                                    y: s["y"].as_f64().unwrap_or(0.0) as f32,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                self.anim_editor.set_blend_space(aether_core::BlendSpace2D {
                    name,
                    param_x,
                    param_y,
                    samples,
                });
                Ok(self.anim_editor_inspect_json())
            }
            "set_ik" => {
                let name = args["name"].as_str().ok_or("set_ik requires 'name'")?;
                let enabled = args["enabled"].as_bool();
                let target = read_vec3_any(args, &["target"]);
                let weight = args["weight"].as_f64().map(|v| v as f32);
                self.anim_editor.set_ik_target(name, enabled, target, weight)?;
                Ok(self.anim_editor_inspect_json())
            }
            "set_facs" => {
                if let Some(arr_val) = args["facs_array"].as_array() {
                    let mut weights = Vec::with_capacity(arr_val.len());
                    for (idx, v) in arr_val.iter().enumerate() {
                        let w = v.as_f64().ok_or_else(|| {
                            format!("facs_array[{idx}] must be a finite number")
                        })?;
                        weights.push(w as f32);
                    }
                    self.anim_editor.set_facs_array(&weights)?;
                } else if let Some(map) = args["weights"].as_object() {
                    for (ch, v) in map {
                        if let Some(w) = v.as_f64() {
                            let _ = self.anim_editor.set_facs(ch, w as f32);
                        }
                    }
                } else if let Some(ch) = args["channel"].as_str() {
                    let w = args["weight"].as_f64().unwrap_or(0.0) as f32;
                    self.anim_editor.set_facs(ch, w)?;
                }
                let frame = self
                    .anim_editor
                    .evaluate(self.anim_editor.playback_time, 1.0 / 60.0);
                Ok(eval_frame_to_json(&frame))
            }
            "load_facs_track" => {
                let raw_json = if let Some(js) = args["json"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    js.to_string()
                } else if let Some(p) = args["path"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    fs::read_to_string(Path::new(p))
                        .map_err(|e| format!("failed to read FACS track '{p}': {e}"))?
                } else {
                    return Err("load_facs_track requires 'path' or 'json'".to_string());
                };
                let track = aether_core::FacsCurveTrack::from_worker_json(&raw_json)?;
                let duration_s = track.duration_s;
                let frame_count = track.frames.len();
                let word_count = track.words.len();
                let integrated_lufs = track.integrated_lufs;
                self.anim_editor.load_facs_track(track);
                let time_s = args["time_s"]
                    .as_f64()
                    .or_else(|| args["time"].as_f64())
                    .map(|v| v as f32)
                    .unwrap_or(self.anim_editor.playback_time);
                self.anim_editor.apply_facs_at(time_s);
                let frame = self.anim_editor.evaluate(time_s, 1.0 / 60.0);
                let mut out = eval_frame_to_json(&frame);
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("duration_s".into(), json!(duration_s));
                    obj.insert("facs_frames".into(), json!(frame_count));
                    obj.insert("words".into(), json!(word_count));
                    obj.insert("integrated_lufs".into(), json!(integrated_lufs));
                }
                Ok(out)
            }
            "retarget" => {
                let bones: Vec<String> = args["source_bones"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let mapping = self.anim_editor.retarget_from_bone_names(&bones);
                Ok(json!({
                    "ok": true,
                    "source_rig_detected": mapping.source_rig_detected,
                    "confidence": mapping.confidence,
                    "mapped_count": mapping.mapped_bones.len(),
                    "mapped_bones": mapping.mapped_bones.iter().map(|(src, dst, idx)| json!({
                        "source": src, "target": dst, "target_index": idx
                    })).collect::<Vec<_>>(),
                    "unmapped_bones": mapping.unmapped_bones,
                }))
            }
            "evaluate" => {
                if let Some(clip) = args["clip"].as_str() {
                    self.anim_editor.active_clip = clip.to_string();
                }
                if let Some(obj) = args["params"].as_object() {
                    for (k, v) in obj {
                        if let Some(f) = v.as_f64() {
                            self.anim_editor.set_param(k, f as f32);
                        }
                    }
                }
                let time_s = args["time_s"]
                    .as_f64()
                    .or_else(|| args["time"].as_f64())
                    .map(|v| v as f32)
                    .unwrap_or(self.anim_editor.playback_time);
                if self.anim_editor.facs_track.is_some() {
                    self.anim_editor.apply_facs_at(time_s);
                }
                let dt_s = args["dt_s"].as_f64().unwrap_or(1.0 / 60.0) as f32;
                let frame = self.anim_editor.evaluate(time_s, dt_s);
                Ok(eval_frame_to_json(&frame))
            }
            "motion_match" => self.handle_motion_matching(args),
            other => Err(format!(
                "unknown native_anim_editor action '{other}' (expected inspect|load_preset|create_clip|set_keyframe|delete_keyframe|mirror_pose|add_notify|remove_notify|add_state|add_transition|set_param|set_blendspace|set_ik|set_facs|load_facs_track|retarget|evaluate|motion_match)"
            )),
        }
    }

    pub fn handle_motion_matching(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("query");
        if action == "reset" {
            self.motion_matcher = None;
            return Ok(json!({
                "ok": true,
                "action": "reset",
                "matched": false,
                "entries": 0,
            }));
        }

        if args["empty_db"].as_bool() == Some(true) {
            return Ok(json!({
                "ok": true,
                "action": action,
                "empty_db": true,
                "matched": false,
                "clip": Value::Null,
                "clip_id": Value::Null,
                "frame_time": 0.0,
                "cost": Value::Null,
                "entries": 0,
                "bone_mask_applied": false,
            }));
        }

        let sample_dt = args["sample_dt"].as_f64().unwrap_or(0.05) as f32;
        if action == "build" || self.motion_matcher.is_none() {
            if self.anim_editor.clips.is_empty() || self.anim_editor.skeleton.joints.is_empty() {
                let _ = self.anim_editor.load_preset("biped_shooter");
            }
            let skel = &self.anim_editor.skeleton;
            let find_joint = |pat: &[&str], fallback: usize| -> usize {
                skel.joints
                    .iter()
                    .position(|j| {
                        let low = j.name.to_ascii_lowercase();
                        pat.iter().any(|p| low.contains(p))
                    })
                    .unwrap_or_else(|| fallback.min(skel.joints.len().saturating_sub(1)))
            };
            let root_j = find_joint(&["hips", "pelvis", "root"], 0);
            let lf_j = find_joint(&["foot_l", "leftfoot", "left_foot", "l_foot"], 1);
            let rf_j = find_joint(&["foot_r", "rightfoot", "right_foot", "r_foot"], 2);
            let mut db = aether_core::MotionDatabase::default();
            for (cid, clip) in self.anim_editor.clips.iter().enumerate() {
                db.build_from_clip(cid, clip, skel, root_j, lf_j, rf_j, sample_dt);
            }
            let mut matcher = aether_core::MotionMatcher::new(skel.joints.len().max(1), 0.12, db);
            if let Some(tw) = args["trajectory_weight"].as_f64() {
                matcher.trajectory_weight = (tw as f32).clamp(0.0, 100.0);
            }
            if let Some(pw) = args["pose_weight"].as_f64() {
                matcher.pose_weight = (pw as f32).clamp(0.0, 100.0);
            }
            self.motion_matcher = Some(matcher);
        }

        let Some(matcher) = self.motion_matcher.as_mut() else {
            return Ok(json!({
                "ok": true,
                "action": action,
                "matched": false,
                "entries": 0,
            }));
        };
        if let Some(tw) = args["trajectory_weight"].as_f64() {
            matcher.trajectory_weight = (tw as f32).clamp(0.0, 100.0);
        }
        if let Some(pw) = args["pose_weight"].as_f64() {
            matcher.pose_weight = (pw as f32).clamp(0.0, 100.0);
        }

        // Parse & clamp bone_mask cleanly, ignoring unknown bone names safely
        let mut bone_mask_applied: HashMap<String, f32> = HashMap::new();
        if let Some(obj) = args["bone_mask"].as_object() {
            for (bname, wval) in obj {
                if self.anim_editor.find_bone(bname).is_some() {
                    if let Some(w) = wval.as_f64() {
                        if w.is_finite() {
                            bone_mask_applied.insert(bname.clone(), (w as f32).clamp(0.0, 1.0));
                        }
                    }
                }
            }
        }

        let parse_v3 = |v: &Value, default: [f32; 3]| -> [f32; 3] {
            v.as_array()
                .map(|arr| {
                    let x = arr.first().and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                    let y = arr.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                    let z = arr.get(2).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                    if x.is_finite() && y.is_finite() && z.is_finite() {
                        [x, y, z]
                    } else {
                        default
                    }
                })
                .unwrap_or(default)
        };
        let des_vel = parse_v3(&args["desired_velocity"], [0.0, 0.0, 1.5]);
        let facing = parse_v3(&args["facing_dir"], [0.0, 0.0, 1.0]);
        let flen = (facing[0] * facing[0] + facing[2] * facing[2]).sqrt();
        let dir_xz = if flen > 1e-4 {
            [facing[0] / flen, facing[2] / flen]
        } else {
            [0.0, 1.0]
        };

        let query = aether_core::MotionFeature {
            clip_id: matcher.current_clip,
            frame_time: matcher.current_time,
            future_pos_xz: [
                [des_vel[0] * 0.2, des_vel[2] * 0.2],
                [des_vel[0] * 0.4, des_vel[2] * 0.4],
                [des_vel[0] * 0.6, des_vel[2] * 0.6],
            ],
            future_dir_xz: [dir_xz, dir_xz, dir_xz],
            left_foot_pos: [-0.12, 0.0, 0.05],
            right_foot_pos: [0.12, 0.0, -0.05],
            hip_velocity: des_vel,
        };

        let entries = matcher.db.entries.len();
        if entries == 0 {
            return Ok(json!({
                "ok": true,
                "action": action,
                "matched": false,
                "empty_db": true,
                "clip": Value::Null,
                "clip_id": Value::Null,
                "frame_time": 0.0,
                "cost": Value::Null,
                "entries": 0,
                "bone_mask_applied": !bone_mask_applied.is_empty(),
            }));
        }

        let best = matcher.db.search(
            &query,
            matcher.trajectory_weight,
            matcher.pose_weight,
            Some((matcher.current_clip, matcher.current_time)),
            matcher.continuity_bonus,
        );
        let dt_s = (args["dt_s"].as_f64().unwrap_or(1.0 / 60.0) as f32).clamp(0.0, 0.5);
        let poses = if action == "step" || action == "query" {
            matcher.step(&query, &self.anim_editor.skeleton, &self.anim_editor.clips, dt_s)
        } else {
            self.anim_editor
                .clips
                .get(matcher.current_clip)
                .map(|c| c.sample_clamped(&self.anim_editor.skeleton, matcher.current_time))
                .unwrap_or_else(|| self.anim_editor.skeleton.rest_poses())
        };
        let clip_name = self
            .anim_editor
            .clips
            .get(best.map_or(matcher.current_clip, |b| b.clip_id))
            .map(|c| c.name.as_str())
            .unwrap_or("");
        Ok(json!({
            "ok": true,
            "action": action,
            "matched": best.is_some(),
            "clip_id": best.map(|b| b.clip_id),
            "clip": clip_name,
            "frame_time": best.map_or(matcher.current_time, |b| b.frame_time),
            "cost": best.map(|b| b.cost),
            "current_clip": matcher.current_clip,
            "current_time": matcher.current_time,
            "entries": entries,
            "pose_joints": poses.len(),
            "bone_mask_applied": !bone_mask_applied.is_empty(),
            "bone_mask": bone_mask_applied,
        }))
    }

    pub fn anim_editor_inspect_json(&mut self) -> Value {
        let frame = self
            .anim_editor
            .evaluate(self.anim_editor.playback_time, 0.0);
        let active_clip = self.anim_editor.active_clip.clone();
        let active_dur = self
            .anim_editor
            .clips
            .iter()
            .find(|c| c.name == active_clip)
            .map(|c| c.duration)
            .unwrap_or(1.5);
        let bones: Vec<Value> = self
            .anim_editor
            .skeleton
            .joints
            .iter()
            .enumerate()
            .map(|(idx, j)| {
                json!({
                    "index": idx,
                    "name": j.name,
                    "parent": j.parent.map(|p| p as i64).unwrap_or(-1),
                    "bind_pos": j.rest_translation.to_array(),
                })
            })
            .collect();
        let clips: Vec<Value> = self
            .anim_editor
            .clips
            .iter()
            .map(|c| json!({ "name": c.name, "duration": c.duration, "channels": c.channels.len() }))
            .collect();
        let keyframes: Vec<Value> = self
            .anim_editor
            .clip_keyframe_summary(&active_clip)
            .into_iter()
            .map(|(bone_idx, bone_name, times, interp)| {
                json!({ "bone_index": bone_idx, "bone": bone_name, "times": times, "interp": interp })
            })
            .collect();
        let notifies: Vec<Value> = self
            .anim_editor
            .clip_notifies
            .get(&active_clip)
            .map(|list| {
                list.iter()
                    .map(|n| json!({ "id": n.id, "time": n.time, "event": n.event, "payload": n.payload }))
                    .collect()
            })
            .unwrap_or_default();
        let states: Vec<Value> = self
            .anim_editor
            .states
            .iter()
            .map(|s| {
                json!({
                    "name": s.name,
                    "clip": s.clip_name,
                    "blend_space": s.blend_space,
                    "looping": s.looping,
                    "speed": s.speed,
                    "editor_pos": s.editor_pos,
                })
            })
            .collect();
        let transitions: Vec<Value> = self
            .anim_editor
            .transitions
            .iter()
            .map(|t| {
                json!({
                    "from": t.from,
                    "to": t.to,
                    "param": t.param,
                    "threshold": t.threshold,
                    "duration_s": t.duration_s,
                    "inertialize": t.inertialize,
                })
            })
            .collect();
        let ik: Vec<Value> = self
            .anim_editor
            .ik_constraints
            .iter()
            .map(|c| json!({ "name": c.name, "enabled": c.enabled, "weight": c.weight, "target": c.target }))
            .collect();
        json!({
            "ok": true,
            "preset": self.anim_editor.preset_name,
            "valid_presets": aether_core::VALID_PRESETS,
            "active_state": self.anim_editor.active_state,
            "active_clip": active_clip,
            "duration": active_dur,
            "bone_count": bones.len(),
            "bones": bones,
            "clips": clips,
            "keyframes": keyframes,
            "notifies": notifies,
            "states": states,
            "transitions": transitions,
            "parameters": self.anim_editor.parameters,
            "ik_constraints": ik,
            "evaluated": eval_frame_to_json(&frame),
        })
    }
}

fn eval_frame_to_json(frame: &aether_core::EvaluatedAnimFrame) -> Value {
    json!({
        "ok": true,
        "preset": frame.preset,
        "active_state": frame.active_state,
        "active_clip": frame.active_clip,
        "time_s": frame.time_s,
        "duration_s": frame.duration_s,
        "blend_weights": frame.blend_weights.iter().map(|(c, w)| json!({ "clip": c, "weight": w })).collect::<Vec<_>>(),
        "fired_notifies": frame.fired_notifies.iter().map(|n| json!({ "id": n.id, "time": n.time, "event": n.event, "payload": n.payload })).collect::<Vec<_>>(),
        "joints": frame.joints.iter().map(|j| json!({
            "index": j.index,
            "name": j.name,
            "parent": j.parent.map(|p| p as i64).unwrap_or(-1),
            "world_pos": j.world_pos,
            "local_pos": j.local_pos,
            "local_rot_deg": j.local_rot_deg,
            "local_scale": j.local_scale,
        })).collect::<Vec<_>>(),
        "ik_targets": frame.ik_targets.iter().map(|(n, t, r)| json!({ "name": n, "target": t, "reached": r })).collect::<Vec<_>>(),
        "active_facs": frame.active_facs.iter().map(|(n, w)| json!({ "channel": n, "weight": w })).collect::<Vec<_>>(),
    })
}

struct CookTitleKey([u8; 32]);

impl CookTitleKey {
    fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl Drop for CookTitleKey {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            // SAFETY: `byte` is a valid aligned mutable reference to owned key memory.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        compiler_fence(Ordering::SeqCst);
    }
}

fn parse_title_key_hex(hex_str: &str) -> Result<CookTitleKey, String> {
    let trimmed = hex_str.trim();
    if trimmed.len() != 64 {
        return Err(format!(
            "invalid title key length: expected 64 hex chars (32 bytes), got {}",
            trimmed.len()
        ));
    }
    let hex_nibble = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let mut out = [0u8; 32];
    for (idx, chunk) in trimmed.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let hi = hex_nibble(chunk[0])
            .ok_or_else(|| format!("invalid hex char '{}' in title key", chunk[0] as char))?;
        let lo = hex_nibble(chunk[1])
            .ok_or_else(|| format!("invalid hex char '{}' in title key", chunk[1] as char))?;
        out[idx] = (hi << 4) | lo;
    }
    Ok(CookTitleKey(out))
}

fn synthesize_pbr_textures(tex_dim: u32) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let byte_len = (tex_dim * tex_dim * 4) as usize;
    let mut albedo_rgba = vec![0u8; byte_len];
    let mut normal_rgba = vec![0u8; byte_len];
    let mut orm_rgba = vec![0u8; byte_len];
    for y in 0..tex_dim {
        for x in 0..tex_dim {
            let i = ((y * tex_dim + x) * 4) as usize;
            let checker = ((x / 8) ^ (y / 8)) & 1;
            albedo_rgba[i] = if checker == 0 { 185 } else { 115 };
            albedo_rgba[i + 1] = if checker == 0 { 170 } else { 105 };
            albedo_rgba[i + 2] = if checker == 0 { 150 } else { 95 };
            albedo_rgba[i + 3] = 255;

            normal_rgba[i] = 128;
            normal_rgba[i + 1] = 128;
            normal_rgba[i + 2] = 255;
            normal_rgba[i + 3] = 255;

            orm_rgba[i] = 255;
            orm_rgba[i + 1] = 140;
            orm_rgba[i + 2] = 40;
            orm_rgba[i + 3] = 255;
        }
    }
    (albedo_rgba, normal_rgba, orm_rgba)
}

pub(crate) fn build_hdr_sky_panorama(project_snapshot: &Value) -> (u32, u32, Vec<f32>) {
    if let Some(hdr) = project_snapshot.get("hdr_env") {
        if let (Some(w), Some(h), Some(rgb_arr)) = (
            hdr.get("width").and_then(Value::as_u64),
            hdr.get("height").and_then(Value::as_u64),
            hdr.get("rgb").and_then(Value::as_array),
        ) {
            let w = ((w as u32).max(4) / 4) * 4;
            let h = ((h as u32).max(4) / 4) * 4;
            let expected = (w as usize) * (h as usize) * 3;
            if rgb_arr.len() == expected {
                let data: Vec<f32> = rgb_arr
                    .iter()
                    .map(|v| (v.as_f64().unwrap_or(0.5) as f32).clamp(0.0, 65000.0))
                    .collect();
                return (w, h, data);
            }
        }
    }

    let w = 16u32;
    let h = 8u32;
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        let v = y as f32 / (h - 1) as f32;
        let elevation = 1.0 - v;
        for _x in 0..w {
            let r = 0.22 + 1.45 * elevation.powf(1.6);
            let g = 0.34 + 1.55 * elevation.powf(1.3);
            let b = 0.55 + 2.15 * elevation.powf(1.1);
            rgb.push(r);
            rgb.push(g);
            rgb.push(b);
        }
    }
    (w, h, rgb)
}

fn infer_primitive_mesh_key(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.starts_with("primitive:") {
        return lower;
    }
    if lower.contains("orb") || lower.contains("sphere") {
        "primitive:orb".to_string()
    } else if lower.contains("crystal") {
        "primitive:crystal".to_string()
    } else if lower.contains("tower") {
        "primitive:tower".to_string()
    } else if lower.contains("spire") {
        "primitive:spire".to_string()
    } else if lower.contains("monolith") {
        "primitive:monolith".to_string()
    } else if lower.contains("plane") || lower.contains("floor") || lower.contains("ground") {
        "primitive:plane".to_string()
    } else {
        "primitive:cube".to_string()
    }
}

fn collect_cooked_meshes(
    scene: &UnifiedScene,
    terrain: Option<&TerrainSystem>,
    project_snapshot: &Value,
) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen_names = BTreeSet::new();

    if let Some(arr) = project_snapshot.get("meshes").and_then(Value::as_array) {
        for item in arr {
            if let Some(name) = item.get("name").and_then(Value::as_str) {
                if seen_names.insert(name.to_string()) {
                    out.push(item.clone());
                }
            }
        }
    }

    if let Some(t) = terrain {
        if seen_names.insert("terrain:heightfield".to_string()) {
            let w = t.width.max(2);
            let d = t.depth.max(2);
            let half = t.world_size * 0.5;
            let mut vertices = Vec::with_capacity((w * d) as usize);
            let mut texcoords = Vec::with_capacity((w * d) as usize);
            let mut tangents = Vec::with_capacity((w * d) as usize);
            for iz in 0..d {
                let vz = iz as f32 / (d - 1) as f32;
                let wz = vz * t.world_size - half;
                for ix in 0..w {
                    let vx = ix as f32 / (w - 1) as f32;
                    let wx = vx * t.world_size - half;
                    let hy = t.heights[(iz * w + ix) as usize];
                    vertices.push(json!({
                        "position": [wx, hy, wz],
                        "normal": [0.0, 1.0, 0.0],
                    }));
                    texcoords.push([vx, vz]);
                    tangents.push([1.0, 0.0, 0.0, 1.0]);
                }
            }
            let mut indices = Vec::with_capacity(((w - 1) * (d - 1) * 6) as usize);
            for iz in 0..(d - 1) {
                for ix in 0..(w - 1) {
                    let i0 = iz * w + ix;
                    let i1 = i0 + 1;
                    let i2 = i0 + w;
                    let i3 = i2 + 1;
                    indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
                }
            }
            out.push(json!({
                "name": "terrain:heightfield",
                "vertices": vertices,
                "indices": indices,
                "texcoords": texcoords,
                "tangents": tangents,
                "emission": [0.0, 0.0, 0.0],
            }));
        }
    }

    for ent in scene.entities.values() {
        let Some(mref) = &ent.mesh else {
            continue;
        };
        if !seen_names.insert(mref.asset_path.clone()) {
            continue;
        }
        let bmin = mref.bounds_min;
        let bmax = mref.bounds_max;
        let hx = ((bmax[0] - bmin[0]) * 0.5).max(0.05);
        let hy = ((bmax[1] - bmin[1]) * 0.5).max(0.05);
        let hz = ((bmax[2] - bmin[2]) * 0.5).max(0.05);
        let (vertices, indices, texcoords, tangents) = build_cooked_box([hx, hy, hz]);
        out.push(json!({
            "name": mref.asset_path,
            "vertices": vertices,
            "indices": indices,
            "texcoords": texcoords,
            "tangents": tangents,
            "emission": [0.0, 0.0, 0.0],
        }));
    }

    out
}

#[allow(clippy::type_complexity)]
fn build_cooked_box(he: [f32; 3]) -> (Vec<Value>, Vec<u32>, Vec<[f32; 2]>, Vec<[f32; 4]>) {
    let [hx, hy, hz] = he;
    let faces = [
        (
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]],
        ),
        (
            [0.0, 0.0, -1.0],
            [-1.0, 0.0, 0.0, 1.0],
            [[hx, -hy, -hz], [-hx, -hy, -hz], [-hx, hy, -hz], [hx, hy, -hz]],
        ),
        (
            [1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 1.0],
            [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]],
        ),
        (
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 1.0],
            [[-hx, -hy, -hz], [-hx, -hy, hz], [-hx, hy, hz], [-hx, hy, -hz]],
        ),
        (
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]],
        ),
        (
            [0.0, -1.0, 0.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz], [-hx, -hy, hz]],
        ),
    ];
    let face_uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    let mut texcoords = Vec::with_capacity(24);
    let mut tangents = Vec::with_capacity(24);
    for (fi, (n, t, corners)) in faces.into_iter().enumerate() {
        let base = (fi * 4) as u32;
        for (ci, pos) in corners.into_iter().enumerate() {
            vertices.push(json!({ "position": pos, "normal": n }));
            texcoords.push(face_uvs[ci]);
            tangents.push(t);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (vertices, indices, texcoords, tangents)
}

/// The shader bundle a cook of `scene` would pack.
///
/// Only materials with a node graph get a shader of their own. The player draws every material it
/// finds a shader for through the graph path, which reads nothing but the graph, so a plain
/// material must not have one or it loses its textures, metallic and roughness.
pub fn scene_shader_bundle(scene: &UnifiedScene) -> Result<PrecompiledShaderBundle, String> {
    let mut graphed = scene.clone();
    graphed.materials.retain(|_, m| !m.graph_nodes.is_empty());
    compile_scene_shader_bundle(&graphed).map(|(bundle, _)| bundle)
}

fn compile_scene_shader_bundle(
    scene: &UnifiedScene,
) -> Result<(PrecompiledShaderBundle, Vec<String>), String> {
    let has_dxc = find_windows_dxc_exe().is_some();
    let targets: Vec<MaterialCompileTarget> = if has_dxc {
        vec![
            MaterialCompileTarget::Wgsl,
            MaterialCompileTarget::SpirV,
            MaterialCompileTarget::Dxil,
        ]
    } else {
        vec![MaterialCompileTarget::Wgsl, MaterialCompileTarget::SpirV]
    };

    let mut bundle = PrecompiledShaderBundle::new();
    let mut compiled_names = BTreeSet::new();

    let default_pbr = MaterialGraph {
        name: "StandardPbr".to_string(),
        shading_model: MaterialShadingModel::StandardPbr,
        nodes: vec![
            MaterialNode {
                id: 1,
                kind: MaterialNodeKind::ConstVec3([0.85, 0.85, 0.85]),
            },
            MaterialNode {
                id: 2,
                kind: MaterialNodeKind::ConstFloat(0.45),
            },
            MaterialNode {
                id: 3,
                kind: MaterialNodeKind::MaterialOutput {
                    shading_model: MaterialShadingModel::StandardPbr,
                },
            },
        ],
        edges: vec![
            MaterialEdge {
                from_node: 1,
                from_pin: "value".to_string(),
                to_node: 3,
                to_pin: "base_color".to_string(),
            },
            MaterialEdge {
                from_node: 2,
                from_pin: "value".to_string(),
                to_node: 3,
                to_pin: "roughness".to_string(),
            },
        ],
        double_sided: false,
        alpha_blend: false,
    };

    let compiled_default = compile_with_dxc_fallback(&default_pbr, &targets)?;
    bundle.add_compiled_material(&compiled_default)?;
    compiled_names.insert("StandardPbr".to_string());

    for mat in scene.materials.values() {
        let graph = lower_cook_material_graph(mat);
        if !compiled_names.insert(graph.name.clone()) {
            continue;
        }
        if let Ok(compiled) = compile_with_dxc_fallback(&graph, &targets) {
            bundle.add_compiled_material(&compiled)?;
        }
    }

    let target_names = collect_bundle_target_names(&bundle);
    Ok((bundle, target_names))
}

fn compile_with_dxc_fallback(
    graph: &MaterialGraph,
    targets: &[MaterialCompileTarget],
) -> Result<aether_render::CompiledMaterial, String> {
    match compile_material_graph(graph, targets) {
        Ok(c) => Ok(c),
        Err(err) if targets.contains(&MaterialCompileTarget::Dxil) => {
            compile_material_graph(
                graph,
                &[MaterialCompileTarget::Wgsl, MaterialCompileTarget::SpirV],
            )
            .map_err(|e2| format!("material '{}' compile failed ({err}; fallback: {e2})", graph.name))
        }
        Err(err) => Err(format!("material '{}' compile failed: {err}", graph.name)),
    }
}

pub(crate) fn lower_cook_material_graph(mat: &MaterialGraphDef) -> MaterialGraph {
    let shading_model = match mat.shader_model {
        MaterialShaderModel::StandardPbr => MaterialShadingModel::StandardPbr,
        MaterialShaderModel::SubsurfaceSkin => MaterialShadingModel::SubsurfaceSkin,
        MaterialShaderModel::SubsurfaceFoliage => MaterialShadingModel::SubsurfaceFoliage,
        MaterialShaderModel::MarschnerHair => MaterialShadingModel::MarschnerHair,
        MaterialShaderModel::ClothSheen => MaterialShadingModel::ClothSheen,
        MaterialShaderModel::Clearcoat => MaterialShadingModel::Clearcoat,
        MaterialShaderModel::Water => MaterialShadingModel::Water,
    };
    let name = if mat.name.trim().is_empty() {
        format!("Material_{}", mat.id.0)
    } else {
        mat.name.clone()
    };

    if !mat.graph_nodes.is_empty() {
        let mut nodes = Vec::new();
        let mut node_ids = BTreeSet::new();
        let mut output_id: Option<u32> = None;
        for n in &mat.graph_nodes {
            if node_ids.contains(&n.id) {
                continue;
            }
            let kind = match n.kind.as_str() {
                "ConstFloat" | "float" => MaterialNodeKind::ConstFloat(
                    n.params
                        .get("value")
                        .or_else(|| n.params.get("v"))
                        .copied()
                        .unwrap_or(0.5),
                ),
                "ConstVec2" | "vec2" => MaterialNodeKind::ConstVec2([
                    n.params
                        .get("x")
                        .or_else(|| n.params.get("u"))
                        .copied()
                        .unwrap_or(0.0),
                    n.params
                        .get("y")
                        .or_else(|| n.params.get("v"))
                        .copied()
                        .unwrap_or(0.0),
                ]),
                "ConstVec3" | "vec3" => MaterialNodeKind::ConstVec3([
                    n.params
                        .get("x")
                        .or_else(|| n.params.get("r"))
                        .copied()
                        .unwrap_or(mat.base_color[0]),
                    n.params
                        .get("y")
                        .or_else(|| n.params.get("g"))
                        .copied()
                        .unwrap_or(mat.base_color[1]),
                    n.params
                        .get("z")
                        .or_else(|| n.params.get("b"))
                        .copied()
                        .unwrap_or(mat.base_color[2]),
                ]),
                "ConstVec4" | "vec4" => MaterialNodeKind::ConstVec4([
                    n.params
                        .get("x")
                        .or_else(|| n.params.get("r"))
                        .copied()
                        .unwrap_or(mat.base_color[0]),
                    n.params
                        .get("y")
                        .or_else(|| n.params.get("g"))
                        .copied()
                        .unwrap_or(mat.base_color[1]),
                    n.params
                        .get("z")
                        .or_else(|| n.params.get("b"))
                        .copied()
                        .unwrap_or(mat.base_color[2]),
                    n.params
                        .get("w")
                        .or_else(|| n.params.get("a"))
                        .copied()
                        .unwrap_or(mat.base_color[3]),
                ]),
                "InputUv" | "uv" => MaterialNodeKind::InputUv,
                "InputWorldPos" | "world_pos" => MaterialNodeKind::InputWorldPos,
                "InputWorldNormal" | "world_normal" => MaterialNodeKind::InputWorldNormal,
                "InputTangent" | "tangent" => MaterialNodeKind::InputTangent,
                "InputViewDir" | "view_dir" => MaterialNodeKind::InputViewDir,
                "InputTime" | "time" => MaterialNodeKind::InputTime,
                "Add" | "add" => MaterialNodeKind::Add,
                "Sub" | "sub" => MaterialNodeKind::Sub,
                "Mul" | "mul" => MaterialNodeKind::Mul,
                "Div" | "div" => MaterialNodeKind::Div,
                "Lerp" | "lerp" => MaterialNodeKind::Lerp,
                "Clamp" | "clamp" => MaterialNodeKind::Clamp {
                    min: *n.params.get("min").unwrap_or(&0.0),
                    max: *n.params.get("max").unwrap_or(&1.0),
                },
                "Fresnel" | "fresnel" => MaterialNodeKind::Fresnel {
                    power: *n.params.get("power").unwrap_or(&5.0),
                    f0: *n.params.get("f0").unwrap_or(&0.04),
                },
                "MaterialOutput" | "output" => {
                    if output_id.is_some() {
                        continue;
                    }
                    output_id = Some(n.id);
                    MaterialNodeKind::MaterialOutput { shading_model }
                }
                _ => continue,
            };
            node_ids.insert(n.id);
            nodes.push(MaterialNode { id: n.id, kind });
        }
        if !nodes.is_empty() {
            let resolved_output_id = match output_id {
                Some(id) => id,
                None => {
                    let mut id = 9999_u32;
                    while node_ids.contains(&id) {
                        id = id.saturating_add(1);
                    }
                    node_ids.insert(id);
                    nodes.push(MaterialNode {
                        id,
                        kind: MaterialNodeKind::MaterialOutput { shading_model },
                    });
                    id
                }
            };
            let mut edges: Vec<MaterialEdge> = mat
                .graph_edges
                .iter()
                .filter(|e| node_ids.contains(&e.from_node) && node_ids.contains(&e.to_node))
                .map(|e| MaterialEdge {
                    from_node: e.from_node,
                    from_pin: e.from_slot.clone(),
                    to_node: e.to_node,
                    to_pin: e.to_slot.clone(),
                })
                .collect();
            if mat.graph_edges.is_empty()
                && !edges
                    .iter()
                    .any(|e| e.to_node == resolved_output_id && e.to_pin == "base_color")
            {
                let mut synth_id = node_ids.iter().copied().max().unwrap_or(0).saturating_add(1);
                while node_ids.contains(&synth_id) {
                    synth_id = synth_id.saturating_add(1);
                }
                node_ids.insert(synth_id);
                nodes.push(MaterialNode {
                    id: synth_id,
                    kind: MaterialNodeKind::ConstVec3([
                        mat.base_color[0],
                        mat.base_color[1],
                        mat.base_color[2],
                    ]),
                });
                edges.push(MaterialEdge {
                    from_node: synth_id,
                    from_pin: "value".to_string(),
                    to_node: resolved_output_id,
                    to_pin: "base_color".to_string(),
                });
            }
            return MaterialGraph {
                name,
                shading_model,
                nodes,
                edges,
                double_sided: mat.double_sided,
                alpha_blend: mat.alpha_blend,
            };
        }
    }

    MaterialGraph {
        name,
        shading_model,
        nodes: vec![
            MaterialNode {
                id: 1,
                kind: MaterialNodeKind::ConstVec3([
                    mat.base_color[0],
                    mat.base_color[1],
                    mat.base_color[2],
                ]),
            },
            MaterialNode {
                id: 2,
                kind: MaterialNodeKind::ConstFloat(mat.roughness.clamp(0.04, 1.0)),
            },
            MaterialNode {
                id: 3,
                kind: MaterialNodeKind::MaterialOutput { shading_model },
            },
        ],
        edges: vec![
            MaterialEdge {
                from_node: 1,
                from_pin: "value".to_string(),
                to_node: 3,
                to_pin: "base_color".to_string(),
            },
            MaterialEdge {
                from_node: 2,
                from_pin: "value".to_string(),
                to_node: 3,
                to_pin: "roughness".to_string(),
            },
        ],
        double_sided: mat.double_sided,
        alpha_blend: mat.alpha_blend,
    }
}

fn collect_bundle_target_names(bundle: &PrecompiledShaderBundle) -> Vec<String> {
    let mut set = BTreeSet::new();
    for entry in &bundle.entries {
        set.insert(match entry.kind {
            aether_render::ShaderBytecodeKind::Wgsl => "wgsl".to_string(),
            aether_render::ShaderBytecodeKind::SpirV => "spirv".to_string(),
            aether_render::ShaderBytecodeKind::Dxil => "dxil".to_string(),
        });
    }
    set.into_iter().collect()
}

fn write_package_sidecars(
    out_dir: &Path,
    manifest: &Value,
    profile: &aether_render::PlatformProfile,
    encrypted: bool,
) -> Result<(), String> {
    let manifest_path = out_dir.join("aether_manifest.json");
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("write {}: {e}", manifest_path.display()))?;

    let platform_cfg = json!({
        "target": profile.display_name,
        "graphics_api": profile.graphics_api,
        "preferred_upscaler": profile.preferred_upscaler,
        "output_resolution": profile.output_resolution,
        "target_fps": profile.target_fps,
        "default_render_scale": profile.default_render_scale,
        "hardware_rt": profile.hardware_rt,
        "mesh_shaders": profile.mesh_shaders,
        "max_vram_mb": profile.max_vram_mb,
    });
    let platform_path = out_dir.join("platform_config.json");
    fs::write(
        &platform_path,
        serde_json::to_string_pretty(&platform_cfg).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("write {}: {e}", platform_path.display()))?;

    let bat_contents = if encrypted {
        "@echo off\r\nsetlocal\r\ncd /d \"%~dp0\"\r\necho Launching Aether Packaged Game (game.apak)...\r\naether-player.exe --pak game.apak --key-env AETHER_PAK_KEY %*\r\n"
    } else {
        "@echo off\r\nsetlocal\r\ncd /d \"%~dp0\"\r\necho Launching Aether Packaged Game (game.apak)...\r\naether-player.exe --pak game.apak %*\r\n"
    };
    let bat_path = out_dir.join("run_game.bat");
    fs::write(&bat_path, bat_contents)
        .map_err(|e| format!("write {}: {e}", bat_path.display()))?;

    let sh_contents = if encrypted {
        "#!/usr/bin/env bash\nset -e\ncd \"$(dirname \"$0\")\"\necho \"Launching Aether Packaged Game (game.apak)...\"\naether-player --pak game.apak --key-env AETHER_PAK_KEY \"$@\"\n"
    } else {
        "#!/usr/bin/env bash\nset -e\ncd \"$(dirname \"$0\")\"\necho \"Launching Aether Packaged Game (game.apak)...\"\naether-player --pak game.apak \"$@\"\n"
    };
    let sh_path = out_dir.join("run_game.sh");
    fs::write(&sh_path, sh_contents)
        .map_err(|e| format!("write {}: {e}", sh_path.display()))?;

    Ok(())
}

pub(crate) fn load_heightfield_samples(
    path: &Path,
    height_scale: f32,
    req_w: Option<u32>,
    req_d: Option<u32>,
) -> Result<(u32, u32, Vec<f32>), String> {
    if !path.is_file() {
        return Err(format!("heightfield file not found: {}", path.display()));
    }
    let bytes = fs::read(path).map_err(|e| format!("read heightfield {}: {e}", path.display()))?;
    if bytes.is_empty() {
        return Err(format!("empty heightfield file: {}", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    match ext.as_str() {
        "png" => {
            let mut decoder = png::Decoder::new(Cursor::new(&bytes));
            // Preserve 16-bit precision: do NOT apply STRIP_16.
            decoder.set_transformations(png::Transformations::EXPAND);
            let mut reader = decoder
                .read_info()
                .map_err(|e| format!("PNG heightfield header error ({}): {e}", path.display()))?;
            let (hf_w, hf_d, hf_bpp) = {
                let info = reader.info();
                let bpp = match info.color_type {
                    png::ColorType::Rgba => 8,
                    png::ColorType::Rgb => 6,
                    png::ColorType::GrayscaleAlpha => 4,
                    png::ColorType::Grayscale | png::ColorType::Indexed => 4,
                };
                (info.width, info.height, bpp)
            };
            let _ = crate::asset_import::validate_image_dimensions("PNG heightfield", hf_w, hf_d, hf_bpp)?;
            let out_buf_size = reader.output_buffer_size();
            if out_buf_size > crate::asset_import::MAX_DECODED_IMAGE_BYTES {
                return Err(format!(
                    "PNG heightfield output buffer size {out_buf_size} exceeds cap"
                ));
            }
            let mut buf = vec![0u8; out_buf_size];
            let info = reader
                .next_frame(&mut buf)
                .map_err(|e| format!("PNG heightfield decode error ({}): {e}", path.display()))?;
            buf.truncate(info.buffer_size());

            let w = info.width;
            let d = info.height;
            if w < 2 || d < 2 {
                return Err(format!(
                    "heightfield dimensions must be >= 2x2 (got {w}x{d})"
                ));
            }
            let pixel_count = (w as usize)
                .checked_mul(d as usize)
                .ok_or_else(|| "heightfield dimensions overflow".to_string())?;
            let mut heights = Vec::with_capacity(pixel_count);

            match info.bit_depth {
                png::BitDepth::Sixteen => match info.color_type {
                    png::ColorType::Grayscale => {
                        for px in buf.as_chunks::<2>().0 {
                            let v = u16::from_be_bytes(*px) as f32 / 65535.0;
                            heights.push(v * height_scale);
                        }
                    }
                    png::ColorType::GrayscaleAlpha => {
                        for px in buf.as_chunks::<4>().0 {
                            let v = u16::from_be_bytes([px[0], px[1]]) as f32 / 65535.0;
                            heights.push(v * height_scale);
                        }
                    }
                    png::ColorType::Rgb => {
                        for px in buf.as_chunks::<6>().0 {
                            let r = u16::from_be_bytes([px[0], px[1]]) as f32;
                            let g = u16::from_be_bytes([px[2], px[3]]) as f32;
                            let b = u16::from_be_bytes([px[4], px[5]]) as f32;
                            heights.push(((r + g + b) / (3.0 * 65535.0)) * height_scale);
                        }
                    }
                    png::ColorType::Rgba => {
                        for px in buf.as_chunks::<8>().0 {
                            let r = u16::from_be_bytes([px[0], px[1]]) as f32;
                            let g = u16::from_be_bytes([px[2], px[3]]) as f32;
                            let b = u16::from_be_bytes([px[4], px[5]]) as f32;
                            heights.push(((r + g + b) / (3.0 * 65535.0)) * height_scale);
                        }
                    }
                    other => {
                        return Err(format!("unsupported 16-bit PNG color type: {other:?}"));
                    }
                },
                png::BitDepth::Eight => match info.color_type {
                    png::ColorType::Grayscale => {
                        for &b in &buf {
                            heights.push((b as f32 / 255.0) * height_scale);
                        }
                    }
                    png::ColorType::GrayscaleAlpha => {
                        for px in buf.as_chunks::<2>().0 {
                            heights.push((px[0] as f32 / 255.0) * height_scale);
                        }
                    }
                    png::ColorType::Rgb => {
                        for px in buf.as_chunks::<3>().0 {
                            let avg = (px[0] as f32 + px[1] as f32 + px[2] as f32) / (3.0 * 255.0);
                            heights.push(avg * height_scale);
                        }
                    }
                    png::ColorType::Rgba => {
                        for px in buf.as_chunks::<4>().0 {
                            let avg = (px[0] as f32 + px[1] as f32 + px[2] as f32) / (3.0 * 255.0);
                            heights.push(avg * height_scale);
                        }
                    }
                    other => {
                        return Err(format!("unsupported 8-bit PNG color type: {other:?}"));
                    }
                },
                other => {
                    return Err(format!(
                        "unsupported PNG heightfield bit depth {other:?} (expected 8 or 16)"
                    ));
                }
            }

            if heights.len() != pixel_count {
                return Err(format!(
                    "PNG heightfield sample count {} != expected {}",
                    heights.len(),
                    pixel_count
                ));
            }
            Ok((w, d, heights))
        }
        "exr" => {
            use image::{codecs::openexr::OpenExrDecoder, ColorType, ImageDecoder};
            let decoder = OpenExrDecoder::with_alpha_preference(Cursor::new(&bytes), Some(true))
                .map_err(|e| format!("EXR heightfield decode error ({}): {e}", path.display()))?;
            let (w, d) = decoder.dimensions();
            if w < 2 || d < 2 {
                return Err(format!(
                    "EXR heightfield dimensions must be >= 2x2 (got {w}x{d})"
                ));
            }
            let ct = decoder.color_type();
            let bpp = match ct {
                ColorType::Rgba32F => 16,
                ColorType::Rgb32F => 12,
                other => return Err(format!("unsupported EXR heightfield color type: {other:?}")),
            };
            let _ = crate::asset_import::validate_image_dimensions("EXR heightfield", w, d, bpp)?;
            let total_bytes = usize::try_from(decoder.total_bytes())
                .map_err(|_| "EXR heightfield byte size overflows usize".to_string())?;
            if total_bytes > crate::asset_import::MAX_DECODED_IMAGE_BYTES {
                return Err(format!(
                    "EXR heightfield size {total_bytes} exceeds cap"
                ));
            }
            let mut raw = vec![0u8; total_bytes];
            decoder
                .read_image(&mut raw)
                .map_err(|e| format!("EXR heightfield read error ({}): {e}", path.display()))?;
            let pixel_count = (w as usize)
                .checked_mul(d as usize)
                .ok_or_else(|| "EXR heightfield dimensions overflow".to_string())?;
            let mut heights = Vec::with_capacity(pixel_count);
            match ct {
                ColorType::Rgba32F => {
                    for px in raw.as_chunks::<16>().0 {
                        let r = f32::from_le_bytes(px[0..4].try_into().unwrap());
                        if !r.is_finite() {
                            return Err("EXR heightfield contains non-finite f32 sample".into());
                        }
                        heights.push(r * height_scale);
                    }
                }
                ColorType::Rgb32F => {
                    for px in raw.as_chunks::<12>().0 {
                        let r = f32::from_le_bytes(px[0..4].try_into().unwrap());
                        if !r.is_finite() {
                            return Err("EXR heightfield contains non-finite f32 sample".into());
                        }
                        heights.push(r * height_scale);
                    }
                }
                other => {
                    return Err(format!("unsupported EXR heightfield color type: {other:?}"));
                }
            }
            if heights.len() != pixel_count {
                return Err(format!(
                    "EXR heightfield sample count {} != expected {}",
                    heights.len(),
                    pixel_count
                ));
            }
            Ok((w, d, heights))
        }
        "raw" | "r16" => {
            if !bytes.len().is_multiple_of(2) {
                return Err(format!(
                    "16-bit RAW heightfield '{}' has odd byte length {}",
                    path.display(),
                    bytes.len()
                ));
            }
            let samples = bytes.len() / 2;
            let (w, d) = match (req_w, req_d) {
                (Some(w), Some(d)) => {
                    if (w as usize).saturating_mul(d as usize) != samples {
                        return Err(format!(
                            "RAW heightfield byte length {} does not match {w}x{d}x2",
                            bytes.len()
                        ));
                    }
                    (w, d)
                }
                _ => {
                    let side = (samples as f64).sqrt().round() as u32;
                    if side < 2 || (side as usize) * (side as usize) != samples {
                        return Err(format!(
                            "RAW heightfield sample count {samples} is not a square >= 2x2; specify width and depth"
                        ));
                    }
                    (side, side)
                }
            };
            let heights = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| (u16::from_le_bytes(*c) as f32 / 65535.0) * height_scale)
                .collect();
            Ok((w, d, heights))
        }
        other => Err(format!(
            "unsupported heightfield format '.{other}' (supported: .png [8/16-bit], .exr, .raw/.r16)"
        )),
    }
}

pub(crate) fn load_splatmap_weights(
    path: &Path,
    expected_w: u32,
    expected_d: u32,
) -> Result<Vec<[f32; 4]>, String> {
    if !path.is_file() {
        return Err(format!("splatmap file not found: {}", path.display()));
    }
    let img = crate::asset_import::decode_image_file(path)?;
    if img.width != expected_w || img.height != expected_d {
        return Err(format!(
            "splatmap dimensions {}x{} do not match heightfield {}x{}",
            img.width, img.height, expected_w, expected_d
        ));
    }
    let expected_px = (expected_w as usize)
        .checked_mul(expected_d as usize)
        .ok_or_else(|| "splatmap dimensions overflow".to_string())?;
    let mut out = Vec::with_capacity(expected_px);
    for px in img.rgba.as_chunks::<4>().0 {
        let w = [
            px[0] as f32 / 255.0,
            px[1] as f32 / 255.0,
            px[2] as f32 / 255.0,
            px[3] as f32 / 255.0,
        ];
        let sum = w[0] + w[1] + w[2] + w[3];
        if !sum.is_finite() || sum <= 1e-6 {
            out.push([0.0, 1.0, 0.0, 0.0]);
        } else {
            out.push([w[0] / sum, w[1] / sum, w[2] / sum, w[3] / sum]);
        }
    }
    if out.len() != expected_px {
        return Err(format!(
            "splatmap decoded pixel count {} != expected {}",
            out.len(),
            expected_px
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_png16_gray(path: &Path, w: u32, d: u32, vals: &[u16]) {
        let file = fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, w, d);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Sixteen);
        let mut writer = encoder.write_header().unwrap();
        let mut bytes = Vec::with_capacity(vals.len() * 2);
        for &v in vals {
            bytes.extend_from_slice(&v.to_be_bytes());
        }
        writer.write_image_data(&bytes).unwrap();
    }

    fn write_png8_rgba(path: &Path, w: u32, d: u32, rgba: &[u8]) {
        let file = fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, w, d);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(rgba).unwrap();
    }

    #[test]
    fn import_heightfield_preserves_16bit_precision_and_normalizes_splatmap() {
        let dir = std::env::temp_dir().join(format!("aether_hf_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();

        let hf_path = dir.join("hf16.png");
        let vals = vec![
            0u16, 16384, 32768, 65535,
            1, 257, 258, 40000,
            1000, 2000, 3000, 4000,
            5000, 10000, 20000, 50000,
        ];
        write_png16_gray(&hf_path, 4, 4, &vals);

        let (w, d, heights) = load_heightfield_samples(&hf_path, 100.0, None, None).unwrap();
        assert_eq!((w, d), (4, 4));
        // Distinct 16-bit values 257 and 258 must NOT collapse (would collapse if STRIP_16 were enabled)
        assert!((heights[5] - heights[6]).abs() > 1e-4, "16-bit precision lost: {} vs {}", heights[5], heights[6]);

        // Mismatched splatmap rejected
        let bad_splat = dir.join("splat2x2.png");
        write_png8_rgba(&bad_splat, 2, 2, &[255; 16]);
        let err = load_splatmap_weights(&bad_splat, 4, 4).unwrap_err();
        assert!(err.contains("do not match"), "{err}");

        // All-zero and all-255 splatmaps produce finite normalized weights
        let zero_splat = dir.join("zero.png");
        write_png8_rgba(&zero_splat, 4, 4, &[0; 64]);
        let zw = load_splatmap_weights(&zero_splat, 4, 4).unwrap();
        assert_eq!(zw.len(), 16);
        assert_eq!(zw[0], [0.0, 1.0, 0.0, 0.0]);

        let sat_splat = dir.join("sat.png");
        write_png8_rgba(&sat_splat, 4, 4, &[255; 64]);
        let sw = load_splatmap_weights(&sat_splat, 4, 4).unwrap();
        assert_eq!(sw.len(), 16);
        for w_px in &sw {
            let sum: f32 = w_px.iter().sum();
            assert!((sum - 1.0).abs() < 1e-5);
            assert!(w_px.iter().all(|c| c.is_finite()));
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn handle_terrain_foliage_sculpt_rejects_overflow_and_non_finite_params_t5() {
        let mut editor = EditorState::default();
        let mut renderer = Renderer::stub(64, 64);
        let gen_res = editor
            .handle_terrain_foliage(&serde_json::json!({ "action": "generate", "width": 9, "depth": 9 }), &mut renderer)
            .expect("generate terrain");
        assert_eq!(gen_res["ok"], true);
        let baseline = editor.terrain.as_ref().unwrap().heights.clone();

        for bad_args in [
            serde_json::json!({ "action": "sculpt", "brush": "raise", "strength": 1.0e308 }),
            serde_json::json!({ "action": "sculpt", "brush": "raise", "x": 1.0e308 }),
            serde_json::json!({ "action": "sculpt", "brush": "flatten", "target_h": 1.0e308 }),
            serde_json::json!({ "action": "sculpt", "brush": "raise", "radius": -2.0 }),
            serde_json::json!({ "action": "sculpt", "brush": "raise", "strength": "NaN" }),
            serde_json::json!({ "action": "sculpt", "brush": "smooth", "strength": "Infinity" }),
        ] {
            let err = editor
                .handle_terrain_foliage(&bad_args, &mut renderer)
                .expect_err(&format!("expected Err for {bad_args}"));
            assert!(
                err.contains("non-finite") || err.contains("overflow") || err.contains("finite") || err.contains(">= 0.0"),
                "unexpected err: {err}"
            );
            let heights = &editor.terrain.as_ref().unwrap().heights;
            assert_eq!(heights, &baseline);
            assert!(heights.iter().all(|h| h.is_finite()));
        }
    }
}
