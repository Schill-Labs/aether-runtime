//! Dense SoA body store — agent-arena layout wins (not Bevy ECS).
//!
//! Invented hot path:
//! - Direct 2D grid buckets (no spatial-hash collisions / pointer chasing)
//! - Counting-sort body order for cache-local neighbor scans
//! - Cache-line (64-byte) aligned 64-body SoA chunks + per-chunk `u64` awake bitmasks
//! - AVX2 8-wide aligned integrate + threshold-gated `rayon` chunk parallelism
//! - Sleep settled ground bodies; wake on impulse only
//!
//! Plus lean 64-byte aligned `InstanceSoa` fill for agent `burst_spawn` / scorecard.

pub mod acoustics;
pub mod anim_editor;
pub mod anim_graph_data;
pub mod animation;
pub mod asset_meta;
pub mod import_preset;
pub mod audio;
pub mod audio_device;
pub mod bench_support;
pub mod building;
pub mod chaos_physics;
pub mod character_ai;
pub mod cinematics;
pub mod control_rig;
pub mod creature_ai;
pub mod defs;
pub mod etas_net;
pub mod etas_session;
pub mod first_person_rig;
pub mod game_audio;
pub mod game_input;
pub mod image_diff;
pub mod forest;
pub mod gameplay_systems;
pub mod grasp_affordance;
pub mod greybox;
pub mod hair_groom;
pub mod jiggle;
pub mod human_ai;
pub mod insights_profiler;
pub mod large_world;
pub mod inventory;
pub mod metahuman;
pub mod metasounds;
pub mod mixamo;
pub mod morph;
pub mod motion;
pub mod narrative;
pub mod nav;
pub mod net_crypto;
pub mod net_replication;
pub mod net_sim;
pub mod open_terrain;
pub mod pcg;
pub mod physics;
pub mod physics_ext;
pub mod physics_parry;
pub mod platform_export;
pub mod player_controller;
pub mod playtest;
pub mod plugin_abi;
pub mod profiler;
pub mod quest_world; // QUEST HOOK: flags, quests, encounter Director
pub mod save_game;
pub mod scene;
pub mod script_api;
pub mod script_luau;
pub mod scripting;
pub mod sequencer;
pub mod shooter;
pub mod sim;
pub mod skinned_primitives;
pub mod smart_anim;
pub mod starter_vault;
pub mod survival;
pub mod vehicles;
pub mod ui_font;
pub mod ui_runtime;
pub mod ui_widgets;
pub mod vr;
pub mod water;
pub mod weather;
pub mod weather_fronts; // WEATHER HOOK
pub mod world_doc;
pub mod world_partition;
pub mod world_stream;

use glam::Vec3;
use rayon::prelude::*;

pub use acoustics::{
    decode_ima_adpcm, encode_ima_adpcm, AcousticHit, AcousticRaycaster, AcousticTraceResult,
    AcousticWorld, AudioMixer, DirectivityPattern, EarlyReflectionTap, HrtfSpatializer, MixerBus,
    PhysicsAcousticRaycaster, ReverbZone, DEFAULT_ACOUSTIC_ABSORPTION,
};
pub use anim_editor::*;
pub use anim_graph_data::{
    AimOffsetDef, AnimGraphDef, AnimGraphRuntime, AnimLayerDef, AnimStateDef,
    AnimTransitionCondition, AnimTransitionDef, BlendSpace2DDef, BlendSpaceSample2D, FootIkDef,
    InertialPoseBlender, JointInertialState, RagdollBlendDef,
};
pub use animation::{
    evaluate_batch_par, morph_and_skin_vertices, morph_and_skin_vertices_par, skin_vertices,
    skin_vertices_par, AnimChannel, AnimRuntimeInstance, AnimationClip, AnimationPlayer,
    ChannelValues, GpuPoseOutput, Interpolation, Joint, JointPose, RootMotionDelta, Skeleton,
    SkinnedVertex,
};
pub use morph::{
    evaluate_morph_targets, match_facs_channel, morph_target_rig_from_set, ActiveMorphTarget,
    DenseMorphDeltas, FacsMorphMapping, MorphDeltaStorage, MorphEvalOutput, MorphTargetSet,
    MorphWeightTrack, NamedMorphTarget, PackedMorphDelta, PackedMorphFrameGpu, PackedMorphMeshGpu,
    PackedMorphVertexRange, SparseMorphDelta, MORPH_DELTA_EPSILON_SQ, MORPH_WEIGHT_EPSILON,
    PACKED_MORPH_FLAG_HAS_NORMAL, PACKED_MORPH_FLAG_HAS_TANGENT,
};
pub use asset_meta::{
    AiProvenance, AssetId, AssetMeta, AssetRegistry, ASSET_META_EXT, ASSET_META_SCHEMA_VERSION,
};
pub use import_preset::derived_key;
pub use audio::{
    decode_audio_bytes, decode_wav, encode_wav, synth_sfx, AudioAsset, AudioEngine, AudioFormat,
    AudioListener, AudioSource, SfxPreset,
};
pub use audio_device::{
    enumerate_output_devices, AudioBackendKind, AudioDeviceConfig, AudioEndpointInfo,
    AudioOutputDevice, AudioRenderStats,
};
pub use building::{
    canonicalize_corner, canonicalize_edge, BuildCluster, BuildingError, BuildingPieceInstance,
    BuildingTickReport, BuildingWorld, CornerSide, DamageOutcome, DebrisEvent, EdgeAxis, EdgeSide,
    GhostPreviewResult, PieceState, PlaceRequest, PlacedStationInstance, PlacementReason,
    ShelterReport, SocketKey, StabilityInfo, TerrainSample, WeatherDamageReport,
};
pub use character_ai::{
    extract_root_motion, lock_feet_to_ground, AiPerception, AnimStateMachine, AnimTransition,
    BehaviorTree, Blackboard, BtNode, BtStatus, Consideration, LayerMask, MorphTarget,
    MorphTargetRig, PerceivedTarget, ResponseCurve, SensorConfig, UnifiedAiAgent,
    UnifiedAiController, UtilityAction, UtilitySelector, FACS_CHANNELS,
};
pub use first_person_rig::{
    evaluate_socket_world, CameraViewMode, FirstPersonCameraSplit, FirstPersonRigInput,
    FirstPersonRigOutput, FullBodyFirstPersonRig, MountedDeviceBeam, SocketDef, WeaponActionState,
    WeaponRigDef,
};
pub use player_controller::{
    LadderVolume, PlayerControlInput, PlayerController, PlayerControllerConfig, PlayerStance,
    PlayerStepOutput, PlayerWorldQuery, SimplePlayerWorld, WorldBoxCollider,
};
pub use defs::{
    BuildingPieceDefinition, BuildingTierDefinition, DefCounts, DefFile, DefKind, DefRegistry,
    DefReloadOutcome, DefSummary, DefValidationError, ExplainRecord, ItemCategory, ItemDefinition,
    ItemStackSpec, LatticeSocketKind, LootEntry, LootTableDefinition, ModifierOp, RecipeDefinition,
    RecordSource, SkillDefinition, SkillEffect, StationDefinition, TunableDefinition, TunableValue,
    DEF_SCHEMA_VERSION,
};
pub use greybox::{
    build_greybox_mesh, export_greybox_glb, merge_greybox_meshes, register_greybox_in_parry,
    snap_vec3, subtract_aabb_cutout, DoorwayCut, GreyboxBrush, GreyboxMesh, GreyboxShape, WallSide,
};
pub use human_ai::{
    apply_human_pose_overrides, HumanAgent, HumanAttention, HumanAutonomySystem,
    HumanBehaviorState, HumanPhysiology, HumanPoseDriver, SocialCallout, SocialCalloutKind,
    SoundStimulus, SoundStimulusKind,
};
pub use motion::{
    solve_biped_foot_ik, solve_fabrik, solve_hand_weapon_ik, solve_two_bone_ik, ClothGrid,
    FootIkRigConfig, HandWeaponIkTarget, Inertializer, MotionDatabase, MotionFeature, MotionMatch,
    MotionMatcher, PhysicalHitReaction, TwoBoneIkResult, VerletChain,
};
pub use narrative::{
    DialogueChoiceSnapshot, DialogueRunner, DialogueStepSnapshot, ImportedStory, InkImporter,
    NarrativeEffect, NarrativeState, NarrativeValue, QuestGraph, QuestNode, QuestStatus,
    YarnImporter,
};
pub use nav::{
    lane_bake, path_stretch, simulate_follow, BakeObstacle, CompactCell, CompactHeightfield,
    CompactSpan, DirtyAabb, DynamicObstacle3D, FlowField, GridNav, Heightfield, LaneBakeOpts,
    LaneBakeResult, NavLink3D, NavMesh, NavMesh3D, NavPath3D, NavPoint, NavPoly3D, NavTile3D,
    ObstacleShape3D, OffMeshLink, PathFollower, PathFollower3D, RecastConfig, RerecastNavConfig,
    RerecastNavMesh, SolidSpan,
};
pub use sequencer::{
    AudioCue, CameraKeyframe, EventCue, Sequencer, SequencerFrame, TransformKeyframe,
    TransformTrack, WeatherCue,
};
pub use plugin_abi::{
    plugin_caps, AetherHostApiV1, AetherPlugin, AetherPluginDescriptor, PluginInfo, PluginRegistry,
    AETHER_PLUGIN_ABI_VERSION,
};
pub use physics::{
    BodyType, Collider, ConvexHullEntry, PhysicsWorld, RaycastHit, RigidBody, TriMeshEntry,
    TriggerEvent, TriggerKind,
};
pub use physics_ext::{
    ccd_sweep_sphere, ccd_sweep_sphere_aabb, fracture_box_mesh, gjk_intersects,
    CharacterCollisionWorld, CharacterController, CharacterStance, ConvexHullCollider, CoverInfo,
    FractureShard, JointBody, JointConstraint, JointKind, JointSolver, ObstacleAabb,
    ParkourAction, RagdollBoneBinding, RagdollMode, RagdollRig, TriMeshCollider, TriRayHit,
    VehicleRig, WheelState,
};
pub use physics_parry::{
    decompose_convex_hulls_vhacd, filter_valid_triangles, ParryBodyState, ParryConvexHull,
    ParryPhysicsWorld, ParryRayHit, ParryStepStats, ParryVhacdParams,
};
pub use save_game::{
    compute_payload_sha256, delete_save_slot, list_save_slots, load_save_slot_verified,
    migrate_save_schema, save_slot_path, validate_slot_id, write_save_slot_atomic, InputProfile,
    SaveGameFile, SaveGamePayload, SaveSlotHeader, SAVE_FILE_EXT, SAVE_SCHEMA_VERSION,
};
pub use scene::{
    apply_colorblind_filter, Anchor, ColorblindMode, CompareOp, DialogueChoiceSpec,
    DialogueNodeSpec, DialogueTree, DualSenseHaptics, EditorCommand, EntityNode, FocusDir,
    GamepadKind, HudDocument, HudWidgetKind, HudWidgetSpec, InputBinding, InputContext,
    InputSource, InputSystem, InventoryLayoutSpec, InventorySlotState, LocaleTable, LogicAction,
    LogicContext, LogicEdge, LogicGraph, LogicNode, LogicNodeKind, LogicTrigger, MathOpKind,
    MenuItemKind, MenuItemSpec, MenuScreenSpec, ObjectPool, PrefabDef, PrefabNodeSpec,
    PrefabOverride, SceneGraph, UiActivationResult, UiLayoutEngine, UiNode, UiNodeKind, UiQuad,
    UndoStack,
};
pub use shooter::{
    ActiveProjectile, ArmorPlate, BallisticCollider, BallisticHit, BallisticSim, CoverNode,
    FireMode, HitRegTimeline, HitZone, HitboxCapsule, HitboxRig, LagCompHit, PlayerSnapshot,
    ProjectileSpec, RecoilSpring, SquadOrder, SuppressionState, SurfaceMaterial, TacticalAgent,
    TacticalSandbox, TacticalSquadAi, WeaponAttachments, WeaponInstance, WeaponSpec,
};
pub use survival::{
    ActiveCraft, ChunkDelta, ClothingLoadout, CraftingQueue, CraftingRecipe, HeatSource,
    InventoryGrid, ItemDef, ItemInstance, ResourceKind, ResourceNode, SurvivalWorld,
    ThermalCondition, VitalRules, VitalStats, WeatherSnapshot, WildlifeAgent, WildlifeSpecies,
    WildlifeState,
};
pub use vr::{
    compute_atw_reprojection, compute_stereo_eyes, compute_teleport_arc,
    solve_two_handed_vr_weapon, VrControllerState, VrEyeGaze, VrEyePose, VrFov, VrHandSide,
    VrHandSkeleton, VrHapticPulse, VrHeadsetPreset, VrHeadsetSpec, VrPose6D, VrSession,
    VrTeleportArc, VrTwoHandWeaponPose, VR_HAND_JOINT_COUNT,
};
pub use weather::{
    kelvin_to_rgb, LightningEvent, SolarState, TimeOfDay, WeatherPreset, WeatherProfile,
    WeatherSystem, WindField3D,
};
pub use chaos_physics::{
    ChaosVehicleSim, ChaosVehicleTelemetry, ChaosWheelState, ClothConstraint, ClusterBond,
    DestructionStats, PacejkaTireCurve, SoftBodySim, StructuralMaterialPreset, VehiclePreset,
    VoronoiCell, VoronoiDestructible, XpbdClothSim,
};
pub use control_rig::{
    ControlRig, ControlRigJoint, ControlRigPreset, ControlRigSolveReport, MotionClipTag,
    MotionDatabaseEntry, MotionMatchQueryResult, MotionMatchingRig, RigEffector,
};
pub use hair_groom::{HairGroomConfig, HairGroomPreset, HairGroomSim, HairStrand};
pub use jiggle::{
    BoneWorld, JiggleCollider, JiggleConfig, JiggleDiagnostic, JiggleDocument, JigglePreset,
    JiggleReport, JiggleSim, JiggleStep, StepStatus,
};
pub use metahuman::{
    CharacterArchetype, CharacterDna, FacialExpressionPreset, HumanoidBone, SynthesizedCharacter,
};
pub use cinematics::{
    AudioTrackCue, CameraCutSegment, CineCameraKeyframe, CineCameraSample, CineCameraTrack,
    CineLensConfig, CinematicSequence, EvaluatedCinematicFrame, FacsTrackCue, VfxTrackCue,
};
pub use etas_net::{
    capsule_hit_test_mm, clamp_view_time, face_ij_to_hilbert, hilbert_to_face_ij, judge_input_time,
    was_void_before, ClaimedTime, EchoClockWindow, EtasCellId, EtasClientAction, EtasCustodian,
    EtasCustodyLedger, EtasCustodyMove, EtasDecisionKey, EtasDecisionLog, EtasDecisionRecord,
    EtasEntityHandoff, EtasEpoch, EtasInputPacket, EtasMoveOutcome,
    EtasServerEngine, EtasShardCandidate, EtasShardId, EtasShardMachine, EtasTimeline,
    EtasTimingConfig, EtasVerdict, EtasZoneEntry, EtasZoneTable, EventTime, LocalTime, Nanos,
    PosMm, ProcTime, TrajectorySegment, VelMmS, ViewTime, WireTime, WorldTime,
    ETAS_HEARTBEAT_NS, ETAS_JUDGING_WINDOW_NS, ETAS_LEAD_SLACK_NS, ETAS_PROTOCOL_VERSION,
    ETAS_REWIND_CAP_NS, ETAS_WORLD_SHARD_ID,
};
pub use gameplay_systems::{
    AbilityActivationReport, AbilitySystemComponent, ActiveGameplayEffect, AttributeModifier,
    AttributeSet, GameplayAbility, GameplayEffect, GameplayTag, MassCrowdStats, MassCrowdWorld,
    StateTreeExecutionReport, StateTreeGraph, StateTreeNode, StateTreeNodeKind, StateTreeStatus,
};
pub use insights_profiler::{
    FrameInsightRecord, GpuPassTiming, InsightsProfiler, InsightsSummary, ProfilerScopeSample,
    VramCategoryBudget, MAX_INSIGHT_FRAMES,
};
pub use inventory::{
    ContainerKind, CraftOutcome, InventoryComponent, InventoryError, InventoryStore, ItemStack,
    QueuedCraft, StationCraftQueue,
};
pub use metasounds::{
    BiquadMode, MetaSoundBuffer, MetaSoundEdge, MetaSoundGraph, MetaSoundNode, MetaSoundNodeKind,
    OscWaveform,
};
pub use platform_export::{
    fnv1a64, ExportConfig, ExportTargetPlatform, ExportedArtifact, PlatformExportReport,
    PlatformExporter, PreflightCheck,
};
pub use starter_vault::{
    builtin_material_presets, generate_genre_template, generate_mesh, GenreTemplateBlueprint,
    GenreTemplateKind, ProceduralMeshKind, StarterContentVault, TemplateEntityBlueprint,
    VaultMaterialPreset, VaultMeshData,
};
pub use pcg::{
    PcgBiome, PcgContext, PcgEdge, PcgEvalResult, PcgGraph, PcgHeightfield, PcgNode, PcgNodeKind,
    PcgPoint, PcgSpline,
};
pub use water::{
    BuoyancyBody, BuoyancyPontoon, OceanConfig, OceanWaveBand, RiverControlPoint, RiverSpline,
    SeaStatePreset, WaterSample, WaterWorld,
};
pub use world_partition::{
    decimate_mesh_lod, CellCoord, CellHlodBundle, CellStreamState, DataLayerDesc, DataLayerState,
    DecimatedMesh, HlodClusterBaker, HlodInputMesh, HlodTier, OfpaActorRecord, PartitionDelta,
    StreamingPartitionDelta, StreamingWorldPartition, WorldPartition,
};
pub use grasp_affordance::*;
pub use mixamo::*;
pub use skinned_primitives::*;
pub use smart_anim::*;
pub use world_doc::SmartAnimComponent;

pub const MAX_BODIES: usize = 4096;
pub const MAX_INSTANCES: usize = 20_000;

const SOA_CHUNK_LEN: usize = 64;
const NUM_CHUNKS: usize = MAX_BODIES / SOA_CHUNK_LEN;
const PARALLEL_BODY_THRESHOLD: u32 = 512;
const PARALLEL_CHUNK_THRESHOLD: usize = 8;
const PARALLEL_INSTANCE_THRESHOLD: usize = 1024;

/// Covers world ≈ [-40, 40] at default cell=2.5 (agent yards / arenas).
const GRID: i32 = 32;
const GRID_U: usize = 32;
const GRID_CELLS: usize = GRID_U * GRID_U;
const GRID_ORIGIN: i32 = 16;
const SLEEP_SPEED_SQ: f32 = 0.16; // |v| < 0.4 (matches TS ground snap)
const WAKE_SEP: f32 = 1e-4;

/// 64-byte cache-line aligned SoA chunk holding 64 bodies with zero false sharing across chunks.
#[repr(C, align(64))]
#[derive(Clone, Debug)]
struct SoaChunk {
    px: [f32; SOA_CHUNK_LEN],
    py: [f32; SOA_CHUNK_LEN],
    pz: [f32; SOA_CHUNK_LEN],
    vx: [f32; SOA_CHUNK_LEN],
    vy: [f32; SOA_CHUNK_LEN],
    vz: [f32; SOA_CHUNK_LEN],
    radius: [f32; SOA_CHUNK_LEN],
    inv_mass: [f32; SOA_CHUNK_LEN],
    entity_id: [i32; SOA_CHUNK_LEN],
    cell: [u16; SOA_CHUNK_LEN],
    alive: [u8; SOA_CHUNK_LEN],
    sleep: [u8; SOA_CHUNK_LEN],
}

impl Default for SoaChunk {
    fn default() -> Self {
        Self {
            px: [0.0; SOA_CHUNK_LEN],
            py: [0.0; SOA_CHUNK_LEN],
            pz: [0.0; SOA_CHUNK_LEN],
            vx: [0.0; SOA_CHUNK_LEN],
            vy: [0.0; SOA_CHUNK_LEN],
            vz: [0.0; SOA_CHUNK_LEN],
            radius: [0.0; SOA_CHUNK_LEN],
            inv_mass: [0.0; SOA_CHUNK_LEN],
            entity_id: [0; SOA_CHUNK_LEN],
            cell: [0; SOA_CHUNK_LEN],
            alive: [0; SOA_CHUNK_LEN],
            sleep: [0; SOA_CHUNK_LEN],
        }
    }
}

#[derive(Clone, Debug)]
pub struct SoaStore {
    chunks: Vec<SoaChunk>,
    alive_masks: Vec<u64>,
    awake_masks: Vec<u64>,
    cell_dirty_masks: Vec<u64>,
    last_inv_cell: f32,
    count: usize,
    free: Vec<usize>,
    /// Counting-sort scratch
    cell_start: Vec<u32>,
    cell_counts: Vec<u32>,
    sorted: Vec<u32>,
    /// Awake dynamic indices for the current step
    awake_list: Vec<u32>,
}

impl Default for SoaStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SoaStore {
    pub fn new() -> Self {
        Self {
            chunks: vec![SoaChunk::default(); NUM_CHUNKS],
            alive_masks: vec![0; NUM_CHUNKS],
            awake_masks: vec![0; NUM_CHUNKS],
            cell_dirty_masks: vec![0; NUM_CHUNKS],
            last_inv_cell: f32::NAN,
            count: 0,
            free: Vec::new(),
            cell_start: vec![0; GRID_CELLS + 1],
            cell_counts: vec![0; GRID_CELLS],
            sorted: vec![0; MAX_BODIES],
            awake_list: Vec::with_capacity(MAX_BODIES),
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn clear(&mut self) {
        let used_chunks = self.count.div_ceil(SOA_CHUNK_LEN).min(NUM_CHUNKS);
        for ci in 0..used_chunks {
            self.chunks[ci].alive.fill(0);
            self.chunks[ci].sleep.fill(0);
            self.alive_masks[ci] = 0;
            self.awake_masks[ci] = 0;
            self.cell_dirty_masks[ci] = 0;
        }
        self.count = 0;
        self.free.clear();
    }

    pub fn index_of(&self, entity_id: i32) -> Option<usize> {
        let used_chunks = self.count.div_ceil(SOA_CHUNK_LEN).min(NUM_CHUNKS);
        for ci in 0..used_chunks {
            let mut mask = self.alive_masks[ci];
            while mask != 0 {
                let lane = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                if self.chunks[ci].entity_id[lane] == entity_id {
                    return Some((ci << 6) | lane);
                }
            }
        }
        None
    }

    pub fn free_entity(&mut self, entity_id: i32) {
        if let Some(i) = self.index_of(entity_id) {
            let ci = i >> 6;
            let lane = i & 63;
            let bit = 1u64 << lane;
            self.chunks[ci].alive[lane] = 0;
            self.chunks[ci].sleep[lane] = 0;
            self.alive_masks[ci] &= !bit;
            self.awake_masks[ci] &= !bit;
            self.cell_dirty_masks[ci] &= !bit;
            self.free.push(i);
        }
    }

    pub fn alloc(
        &mut self,
        entity_id: i32,
        pos: Vec3,
        radius: f32,
        mass: f32,
    ) -> Result<usize, &'static str> {
        let i = if let Some(slot) = self.free.pop() {
            slot
        } else {
            if self.count >= MAX_BODIES {
                return Err("SoaStore full");
            }
            let slot = self.count;
            self.count += 1;
            slot
        };
        let ci = i >> 6;
        let lane = i & 63;
        let bit = 1u64 << lane;
        let im = if mass > 0.0 { 1.0 / mass } else { 0.0 };

        let chunk = &mut self.chunks[ci];
        chunk.alive[lane] = 1;
        chunk.sleep[lane] = 0;
        chunk.entity_id[lane] = entity_id;
        chunk.px[lane] = pos.x;
        chunk.py[lane] = pos.y;
        chunk.pz[lane] = pos.z;
        chunk.vx[lane] = 0.0;
        chunk.vy[lane] = 0.0;
        chunk.vz[lane] = 0.0;
        chunk.radius[lane] = radius;
        chunk.inv_mass[lane] = im;
        if self.last_inv_cell.is_finite() {
            chunk.cell[lane] = pack_cell(pos.x, pos.z, self.last_inv_cell);
        }

        self.alive_masks[ci] |= bit;
        self.cell_dirty_masks[ci] |= bit;
        if im > 0.0 {
            self.awake_masks[ci] |= bit;
        } else {
            self.awake_masks[ci] &= !bit;
        }
        Ok(i)
    }

    pub fn impulse(&mut self, entity_id: i32, ix: f32, iy: f32, iz: f32) -> bool {
        let Some(i) = self.index_of(entity_id) else {
            return false;
        };
        let ci = i >> 6;
        let lane = i & 63;
        let im = self.chunks[ci].inv_mass[lane];
        if im == 0.0 {
            return false;
        }
        self.chunks[ci].sleep[lane] = 0;
        self.chunks[ci].vx[lane] += ix * im;
        self.chunks[ci].vy[lane] += iy * im;
        self.chunks[ci].vz[lane] += iz * im;
        self.awake_masks[ci] |= 1u64 << lane;
        true
    }

    pub fn pos(&self, i: usize) -> Vec3 {
        let chunk = &self.chunks[i >> 6];
        let lane = i & 63;
        Vec3::new(chunk.px[lane], chunk.py[lane], chunk.pz[lane])
    }

    pub fn pos_of(&self, entity_id: i32) -> Option<Vec3> {
        self.index_of(entity_id).map(|i| self.pos(i))
    }

    pub fn inv_mass_of(&self, entity_id: i32) -> Option<f32> {
        self.index_of(entity_id)
            .map(|i| self.chunks[i >> 6].inv_mass[i & 63])
    }

    /// Wake + write position (joint constraint corrections).
    pub fn correct(&mut self, entity_id: i32, x: f32, y: f32, z: f32) -> bool {
        let Some(i) = self.index_of(entity_id) else {
            return false;
        };
        let ci = i >> 6;
        let lane = i & 63;
        let bit = 1u64 << lane;
        let chunk = &mut self.chunks[ci];
        chunk.sleep[lane] = 0;
        chunk.px[lane] = x;
        chunk.py[lane] = y;
        chunk.pz[lane] = z;
        self.cell_dirty_masks[ci] |= bit;
        if chunk.inv_mass[lane] > 0.0 {
            self.awake_masks[ci] |= bit;
        }
        true
    }

    /// Visit alive bodies as (entity_id, x, y, z).
    pub fn for_each_alive(&self, mut f: impl FnMut(i32, f32, f32, f32)) {
        let used_chunks = self.count.div_ceil(SOA_CHUNK_LEN).min(NUM_CHUNKS);
        for ci in 0..used_chunks {
            let chunk = &self.chunks[ci];
            let mut mask = self.alive_masks[ci];
            while mask != 0 {
                let lane = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                f(
                    chunk.entity_id[lane],
                    chunk.px[lane],
                    chunk.py[lane],
                    chunk.pz[lane],
                );
            }
        }
    }

    pub fn alive_count(&self) -> usize {
        let used_chunks = self.count.div_ceil(SOA_CHUNK_LEN).min(NUM_CHUNKS);
        self.alive_masks[..used_chunks]
            .iter()
            .map(|m| m.count_ones() as usize)
            .sum()
    }

    /// Gravity + integrate + ground + direct-grid broadphase. Returns narrowphase checks.
    pub fn step(
        &mut self,
        dt: f32,
        gravity: f32,
        bounce: f32,
        damping: f32,
        cell: f32,
    ) -> u32 {
        crate::profile_scope!("SoaStore::step", "physics");
        let n = self.count;
        if n == 0 {
            return 0;
        }
        let inv_cell = 1.0 / cell;

        let awake = self.integrate(n, dt, gravity, bounce, damping, inv_cell);
        if awake == 0 {
            return 0;
        }
        self.build_grid(n);
        self.solve_contacts(n)
    }

    /// Returns count of awake dynamic bodies after integrate.
    #[inline(always)]
    fn integrate(
        &mut self,
        n: usize,
        dt: f32,
        gravity: f32,
        bounce: f32,
        damping: f32,
        inv_cell: f32,
    ) -> u32 {
        crate::profile_scope!("SoaStore::integrate", "physics");
        let num_chunks = n.div_ceil(SOA_CHUNK_LEN).min(NUM_CHUNKS);
        if self.last_inv_cell != inv_cell {
            for ci in 0..num_chunks {
                self.cell_dirty_masks[ci] |= self.alive_masks[ci];
            }
            self.last_inv_cell = inv_cell;
        }

        let mut active_chunks = 0usize;
        let mut awake_estimate = 0u32;
        for ci in 0..num_chunks {
            let aw = self.awake_masks[ci];
            if aw != 0 || self.cell_dirty_masks[ci] != 0 {
                active_chunks += 1;
                awake_estimate += aw.count_ones();
            }
        }

        if awake_estimate == 0 && active_chunks == 0 {
            self.awake_list.clear();
            return 0;
        }

        let damp = 1.0 - damping;
        #[cfg(target_arch = "x86_64")]
        let use_avx2 = is_x86_feature_detected!("avx2");
        #[cfg(not(target_arch = "x86_64"))]
        let use_avx2 = false;

        if awake_estimate >= PARALLEL_BODY_THRESHOLD && active_chunks >= PARALLEL_CHUNK_THRESHOLD {
            self.chunks[..num_chunks]
                .par_iter_mut()
                .zip(self.awake_masks[..num_chunks].par_iter_mut())
                .zip(self.cell_dirty_masks[..num_chunks].par_iter_mut())
                .for_each(|((chunk, awake_mask), dirty_mask)| {
                    if *awake_mask == 0 && *dirty_mask == 0 {
                        return;
                    }
                    integrate_chunk_dispatch(
                        chunk,
                        awake_mask,
                        dirty_mask,
                        dt,
                        gravity,
                        bounce,
                        damp,
                        inv_cell,
                        use_avx2,
                    );
                });
        } else {
            for ci in 0..num_chunks {
                let awake_mask = &mut self.awake_masks[ci];
                let dirty_mask = &mut self.cell_dirty_masks[ci];
                if *awake_mask == 0 && *dirty_mask == 0 {
                    continue;
                }
                integrate_chunk_dispatch(
                    &mut self.chunks[ci],
                    awake_mask,
                    dirty_mask,
                    dt,
                    gravity,
                    bounce,
                    damp,
                    inv_cell,
                    use_avx2,
                );
            }
        }

        // Deterministic ascending-index awake_list build from per-chunk bitmasks.
        self.awake_list.clear();
        for ci in 0..num_chunks {
            let mut m = self.awake_masks[ci];
            let base = (ci << 6) as u32;
            while m != 0 {
                let lane = m.trailing_zeros();
                m &= m - 1;
                self.awake_list.push(base | lane);
            }
        }
        self.awake_list.len() as u32
    }

    fn build_grid(&mut self, n: usize) {
        crate::profile_scope!("SoaStore::build_grid", "physics");
        self.cell_counts.fill(0);
        let num_chunks = n.div_ceil(SOA_CHUNK_LEN).min(NUM_CHUNKS);
        for ci in 0..num_chunks {
            let chunk = &self.chunks[ci];
            let mut mask = self.alive_masks[ci];
            while mask != 0 {
                let lane = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let c = chunk.cell[lane] as usize;
                self.cell_counts[c] += 1;
            }
        }
        let mut sum = 0u32;
        for c in 0..GRID_CELLS {
            self.cell_start[c] = sum;
            sum += self.cell_counts[c];
        }
        self.cell_start[GRID_CELLS] = sum;
        // reuse cell_counts as write cursors
        self.cell_counts.fill(0);
        for ci in 0..num_chunks {
            let chunk = &self.chunks[ci];
            let mut mask = self.alive_masks[ci];
            let base = (ci << 6) as u32;
            while mask != 0 {
                let lane = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                let c = chunk.cell[lane] as usize;
                let slot = self.cell_start[c] + self.cell_counts[c];
                self.cell_counts[c] += 1;
                self.sorted[slot as usize] = base | (lane as u32);
            }
        }
    }

    fn solve_contacts(&mut self, _n: usize) -> u32 {
        crate::profile_scope!("SoaStore::solve_contacts", "physics");
        let mut checks = 0u32;
        let awake_n = self.awake_list.len();
        for ai in 0..awake_n {
            let i = self.awake_list[ai] as usize;
            let ci = i >> 6;
            let li = i & 63;
            let base = self.chunks[ci].cell[li] as i32;
            let gx = base % GRID;
            let gz = base / GRID;
            let ri = self.chunks[ci].radius[li];
            let pix = self.chunks[ci].px[li];
            let piy = self.chunks[ci].py[li];
            let piz = self.chunks[ci].pz[li];
            for oz in -1..=1 {
                let nz = gz + oz;
                if (nz as u32) >= GRID as u32 {
                    continue;
                }
                for ox in -1..=1 {
                    let nx = gx + ox;
                    if (nx as u32) >= GRID as u32 {
                        continue;
                    }
                    let cell_idx = (nz as usize) * GRID_U + nx as usize;
                    let a = self.cell_start[cell_idx] as usize;
                    let b = self.cell_start[cell_idx + 1] as usize;
                    for s in a..b {
                        let j = unsafe { *self.sorted.get_unchecked(s) as usize };
                        let cj = j >> 6;
                        let lj = j & 63;
                        let j_awake = (self.awake_masks[cj] & (1u64 << lj)) != 0;
                        if j_awake && j <= i {
                            continue;
                        }
                        checks += 1;
                        let dx = pix - self.chunks[cj].px[lj];
                        let dz = piz - self.chunks[cj].pz[lj];
                        let rr = ri + self.chunks[cj].radius[lj];
                        let dist_xz_sq = dx * dx + dz * dz;
                        if dist_xz_sq >= rr * rr {
                            continue;
                        }
                        let dy = piy - self.chunks[cj].py[lj];
                        if dy.abs() >= rr {
                            continue;
                        }
                        let dist = dist_xz_sq.sqrt().max(1e-4);
                        let sep = (rr - dist) * 0.5;
                        if sep <= WAKE_SEP {
                            continue;
                        }
                        let scale = sep / dist;
                        let sx = dx * scale;
                        let sz = dz * scale;
                        // Positional soft-sep must not wake sleepers (avoids gravity micro-jitter).
                        self.chunks[ci].px[li] += sx;
                        self.chunks[ci].pz[li] += sz;
                        if self.chunks[cj].inv_mass[lj] > 0.0 {
                            self.chunks[cj].px[lj] -= sx;
                            self.chunks[cj].pz[lj] -= sz;
                            if self.chunks[cj].sleep[lj] != 0 {
                                self.cell_dirty_masks[cj] |= 1u64 << lj;
                            }
                        }
                    }
                }
            }
        }
        checks
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn integrate_chunk_dispatch(
    chunk: &mut SoaChunk,
    awake_mask: &mut u64,
    dirty_mask: &mut u64,
    dt: f32,
    gravity: f32,
    bounce: f32,
    damp: f32,
    inv_cell: f32,
    use_avx2: bool,
) {
    // Re-pack cells for any dirty non-awake lanes (static or sleeping nudged bodies).
    let mut non_awake_dirty = *dirty_mask & !*awake_mask;
    while non_awake_dirty != 0 {
        let lane = non_awake_dirty.trailing_zeros() as usize;
        non_awake_dirty &= non_awake_dirty - 1;
        chunk.cell[lane] = pack_cell(chunk.px[lane], chunk.pz[lane], inv_cell);
    }
    *dirty_mask = 0;

    if *awake_mask == 0 {
        return;
    }

    #[cfg(target_arch = "x86_64")]
    if use_avx2 {
        // Safety: AVX2 detected; SoaChunk fields are 64-byte aligned, length 64.
        unsafe {
            integrate_chunk_avx2(chunk, awake_mask, dt, gravity, bounce, damp, inv_cell);
        }
        return;
    }
    let _ = use_avx2;
    integrate_chunk_scalar(chunk, awake_mask, dt, gravity, bounce, damp, inv_cell);
}

#[inline(always)]
fn integrate_chunk_scalar(
    chunk: &mut SoaChunk,
    awake_mask: &mut u64,
    dt: f32,
    gravity: f32,
    bounce: f32,
    damp: f32,
    inv_cell: f32,
) {
    let mut m = *awake_mask;
    let mut next_awake = 0u64;
    while m != 0 {
        let lane = m.trailing_zeros() as usize;
        m &= m - 1;
        chunk.vy[lane] += gravity * dt;
        chunk.px[lane] += chunk.vx[lane] * dt;
        chunk.py[lane] += chunk.vy[lane] * dt;
        chunk.pz[lane] += chunk.vz[lane] * dt;
        let r = chunk.radius[lane];
        let mut stayed_awake = true;
        if chunk.py[lane] < r {
            chunk.py[lane] = r;
            if chunk.vy[lane] < 0.0 {
                chunk.vy[lane] *= -bounce;
            }
            chunk.vx[lane] *= damp;
            chunk.vz[lane] *= damp;
            if chunk.vy[lane].abs() < 0.4 {
                chunk.vy[lane] = 0.0;
            }
            let spd = chunk.vx[lane] * chunk.vx[lane]
                + chunk.vy[lane] * chunk.vy[lane]
                + chunk.vz[lane] * chunk.vz[lane];
            if spd < SLEEP_SPEED_SQ {
                chunk.vx[lane] = 0.0;
                chunk.vy[lane] = 0.0;
                chunk.vz[lane] = 0.0;
                chunk.sleep[lane] = 1;
                stayed_awake = false;
            }
        }
        chunk.cell[lane] = pack_cell(chunk.px[lane], chunk.pz[lane], inv_cell);
        if stayed_awake {
            next_awake |= 1u64 << lane;
        }
    }
    *awake_mask = next_awake;
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn integrate_chunk_avx2(
    chunk: &mut SoaChunk,
    awake_mask: &mut u64,
    dt: f32,
    gravity: f32,
    bounce: f32,
    damp: f32,
    inv_cell: f32,
) {
    use std::arch::x86_64::*;
    let v_dt = _mm256_set1_ps(dt);
    let v_gdt = _mm256_set1_ps(gravity * dt);
    let mut next_awake = 0u64;

    for block in 0..8 {
        let base = block * 8;
        let byte_mask = ((*awake_mask >> base) & 0xFF) as u8;
        if byte_mask == 0 {
            continue;
        }
        if byte_mask == 0xFF {
            let px = _mm256_load_ps(chunk.px.as_ptr().add(base));
            let py = _mm256_load_ps(chunk.py.as_ptr().add(base));
            let pz = _mm256_load_ps(chunk.pz.as_ptr().add(base));
            let vx = _mm256_load_ps(chunk.vx.as_ptr().add(base));
            let mut vy = _mm256_load_ps(chunk.vy.as_ptr().add(base));
            let vz = _mm256_load_ps(chunk.vz.as_ptr().add(base));
            vy = _mm256_add_ps(vy, v_gdt);
            let npx = _mm256_add_ps(_mm256_mul_ps(vx, v_dt), px);
            let npy = _mm256_add_ps(_mm256_mul_ps(vy, v_dt), py);
            let npz = _mm256_add_ps(_mm256_mul_ps(vz, v_dt), pz);
            _mm256_store_ps(chunk.px.as_mut_ptr().add(base), npx);
            _mm256_store_ps(chunk.py.as_mut_ptr().add(base), npy);
            _mm256_store_ps(chunk.pz.as_mut_ptr().add(base), npz);
            _mm256_store_ps(chunk.vy.as_mut_ptr().add(base), vy);
            for lane_off in 0..8 {
                let lane = base + lane_off;
                let r = chunk.radius[lane];
                let mut stayed_awake = true;
                if chunk.py[lane] < r {
                    chunk.py[lane] = r;
                    if chunk.vy[lane] < 0.0 {
                        chunk.vy[lane] *= -bounce;
                    }
                    chunk.vx[lane] *= damp;
                    chunk.vz[lane] *= damp;
                    if chunk.vy[lane].abs() < 0.4 {
                        chunk.vy[lane] = 0.0;
                    }
                    let spd = chunk.vx[lane] * chunk.vx[lane]
                        + chunk.vy[lane] * chunk.vy[lane]
                        + chunk.vz[lane] * chunk.vz[lane];
                    if spd < SLEEP_SPEED_SQ {
                        chunk.vx[lane] = 0.0;
                        chunk.vy[lane] = 0.0;
                        chunk.vz[lane] = 0.0;
                        chunk.sleep[lane] = 1;
                        stayed_awake = false;
                    }
                }
                chunk.cell[lane] = pack_cell(chunk.px[lane], chunk.pz[lane], inv_cell);
                if stayed_awake {
                    next_awake |= 1u64 << lane;
                }
            }
        } else {
            let mut bm = byte_mask;
            while bm != 0 {
                let lane_off = bm.trailing_zeros() as usize;
                bm &= bm - 1;
                let lane = base + lane_off;
                chunk.vy[lane] += gravity * dt;
                chunk.px[lane] += chunk.vx[lane] * dt;
                chunk.py[lane] += chunk.vy[lane] * dt;
                chunk.pz[lane] += chunk.vz[lane] * dt;
                let r = chunk.radius[lane];
                let mut stayed_awake = true;
                if chunk.py[lane] < r {
                    chunk.py[lane] = r;
                    if chunk.vy[lane] < 0.0 {
                        chunk.vy[lane] *= -bounce;
                    }
                    chunk.vx[lane] *= damp;
                    chunk.vz[lane] *= damp;
                    if chunk.vy[lane].abs() < 0.4 {
                        chunk.vy[lane] = 0.0;
                    }
                    let spd = chunk.vx[lane] * chunk.vx[lane]
                        + chunk.vy[lane] * chunk.vy[lane]
                        + chunk.vz[lane] * chunk.vz[lane];
                    if spd < SLEEP_SPEED_SQ {
                        chunk.vx[lane] = 0.0;
                        chunk.vy[lane] = 0.0;
                        chunk.vz[lane] = 0.0;
                        chunk.sleep[lane] = 1;
                        stayed_awake = false;
                    }
                }
                chunk.cell[lane] = pack_cell(chunk.px[lane], chunk.pz[lane], inv_cell);
                if stayed_awake {
                    next_awake |= 1u64 << lane;
                }
            }
        }
    }
    *awake_mask = next_awake;
}

#[inline(always)]
fn pack_cell(x: f32, z: f32, inv_cell: f32) -> u16 {
    let cx = (x * inv_cell).floor() as i32;
    let cz = (z * inv_cell).floor() as i32;
    cell_index(cx, cz).unwrap_or(0) as u16
}

#[inline(always)]
fn cell_index(cx: i32, cz: i32) -> Option<usize> {
    let gx = cx + GRID_ORIGIN;
    let gz = cz + GRID_ORIGIN;
    if (gx as u32) >= GRID as u32 || (gz as u32) >= GRID as u32 {
        return None;
    }
    Some((gz as usize) * GRID_U + gx as usize)
}

#[repr(C, align(64))]
#[derive(Clone, Copy, Debug, Default)]
struct AlignedMat4([f32; 16]);

const _: () = assert!(std::mem::size_of::<AlignedMat4>() == 64);

/// Agent burst crowd — dense SoA bases + 64-byte aligned TRS matrices (column-major 4×4).
/// No entity registry, no GPU; mirrors browser `InstancedField` layout for parity benches.
#[derive(Clone, Debug)]
pub struct InstanceSoa {
    capacity: usize,
    count: usize,
    px: Vec<f32>,
    py: Vec<f32>,
    pz: Vec<f32>,
    scale: Vec<f32>,
    yaw: Vec<f32>,
    phase: Vec<f32>,
    speed: Vec<f32>,
    /// count × 16 column-major matrices (64-byte aligned per matrix)
    mat: Vec<AlignedMat4>,
    /// count × 3 RGB
    color: Vec<f32>,
}

impl Default for InstanceSoa {
    fn default() -> Self {
        Self::with_capacity(MAX_INSTANCES)
    }
}

impl InstanceSoa {
    pub fn with_capacity(capacity: usize) -> Self {
        let capacity = capacity.clamp(1, MAX_INSTANCES);
        Self {
            capacity,
            count: 0,
            px: vec![0.0; capacity],
            py: vec![0.0; capacity],
            pz: vec![0.0; capacity],
            scale: vec![0.0; capacity],
            yaw: vec![0.0; capacity],
            phase: vec![0.0; capacity],
            speed: vec![0.0; capacity],
            mat: vec![AlignedMat4::default(); capacity],
            color: vec![0.0; capacity * 3],
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn clear(&mut self) {
        self.count = 0;
    }

    /// Pack N instances in a ring. Writes SoA bases + matrices + warm-band colors.
    pub fn fill(&mut self, n: u32, radius: f32) -> usize {
        let count = (n as usize).min(self.capacity);
        self.count = count;
        if count == 0 {
            return 0;
        }
        let radius = radius.clamp(2.0, 80.0);
        let inv = 1.0 / count as f32;
        let two_pi = std::f32::consts::TAU;

        if count >= PARALLEL_INSTANCE_THRESHOLD {
            const CHUNK: usize = 64;
            self.px[..count]
                .par_chunks_mut(CHUNK)
                .zip(self.py[..count].par_chunks_mut(CHUNK))
                .zip(self.pz[..count].par_chunks_mut(CHUNK))
                .zip(self.scale[..count].par_chunks_mut(CHUNK))
                .zip(self.yaw[..count].par_chunks_mut(CHUNK))
                .zip(self.phase[..count].par_chunks_mut(CHUNK))
                .zip(self.speed[..count].par_chunks_mut(CHUNK))
                .zip(self.mat[..count].par_chunks_mut(CHUNK))
                .zip(self.color[..count * 3].par_chunks_mut(CHUNK * 3))
                .enumerate()
                .for_each(
                    |(ci, ((((((((px, py), pz), scale), yaw), phase), speed), mat), color))| {
                        let base = ci * CHUNK;
                        for j in 0..px.len() {
                            let i = base + j;
                            fill_instance_slot(
                                i,
                                inv,
                                two_pi,
                                radius,
                                &mut px[j],
                                &mut py[j],
                                &mut pz[j],
                                &mut scale[j],
                                &mut yaw[j],
                                &mut phase[j],
                                &mut speed[j],
                                &mut mat[j].0,
                                &mut color[j * 3..j * 3 + 3],
                            );
                        }
                    },
                );
        } else {
            for i in 0..count {
                let c = i * 3;
                fill_instance_slot(
                    i,
                    inv,
                    two_pi,
                    radius,
                    &mut self.px[i],
                    &mut self.py[i],
                    &mut self.pz[i],
                    &mut self.scale[i],
                    &mut self.yaw[i],
                    &mut self.phase[i],
                    &mut self.speed[i],
                    &mut self.mat[i].0,
                    &mut self.color[c..c + 3],
                );
            }
        }
        count
    }

    pub fn matrix_slice(&self) -> &[f32] {
        // Safety: `AlignedMat4` is `#[repr(C, align(64))]` wrapping `[f32; 16]` with size 64.
        unsafe { std::slice::from_raw_parts(self.mat.as_ptr() as *const f32, self.count * 16) }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn fill_instance_slot(
    i: usize,
    inv: f32,
    two_pi: f32,
    radius: f32,
    px: &mut f32,
    py: &mut f32,
    pz: &mut f32,
    scale: &mut f32,
    yaw: &mut f32,
    phase: &mut f32,
    speed: &mut f32,
    mat: &mut [f32; 16],
    color: &mut [f32],
) {
    let a = i as f32 * inv * two_pi;
    let r = radius * (0.35 + ((i.wrapping_mul(417)) % 100) as f32 * 0.01);
    let x = a.cos() * r;
    let z = a.sin() * r;
    let y = 0.6 + ((i.wrapping_mul(91)) % 40) as f32 * 0.05;
    let s = 0.55 + ((i.wrapping_mul(53)) % 50) as f32 * 0.0125;
    *px = x;
    *py = y;
    *pz = z;
    *scale = s;
    *yaw = a;
    *phase = ((i.wrapping_mul(19)) % 100) as f32 * 0.0625;
    *speed = 0.6 + ((i.wrapping_mul(7)) % 40) as f32 * 0.025;

    let cy = a.cos();
    let sy = a.sin();
    // Y-rotation × uniform scale (column-major)
    mat[0] = s * cy;
    mat[1] = 0.0;
    mat[2] = -s * sy;
    mat[3] = 0.0;
    mat[4] = 0.0;
    mat[5] = s;
    mat[6] = 0.0;
    mat[7] = 0.0;
    mat[8] = s * sy;
    mat[9] = 0.0;
    mat[10] = s * cy;
    mat[11] = 0.0;
    mat[12] = x;
    mat[13] = y;
    mat[14] = z;
    mat[15] = 1.0;

    // Cheap warm-band RGB (matches TS HSL band ~0.08–0.16 hue)
    let t = i as f32 * inv;
    color[0] = 0.55 + t * 0.25;
    color[1] = 0.42 + t * 0.08;
    color[2] = 0.28;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alloc_and_step() {
        let mut s = SoaStore::new();
        s.alloc(1, Vec3::new(0.0, 2.0, 0.0), 0.5, 1.0).unwrap();
        s.alloc(2, Vec3::new(1.0, 2.0, 0.0), 0.5, 1.0).unwrap();
        let _ = s.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5);
        assert!(s.pos(0).y <= 2.0);
        assert_eq!(s.count(), 2);
    }

    #[test]
    fn impulse_wakes() {
        let mut s = SoaStore::new();
        s.alloc(7, Vec3::new(0.0, 0.5, 0.0), 0.5, 1.0).unwrap();
        for _ in 0..30 {
            let _ = s.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5);
        }
        assert!(s.impulse(7, 0.0, 5.0, 0.0));
        assert_eq!(s.chunks[0].sleep[0], 0);
        assert_ne!(s.awake_masks[0] & 1, 0);
    }

    #[test]
    fn instance_fill_5k() {
        let mut field = InstanceSoa::default();
        assert_eq!(field.fill(5000, 20.0), 5000);
        assert_eq!(field.count(), 5000);
        assert_eq!(field.matrix_slice().len(), 5000 * 16);
        assert!(field.mat[0].0[15].abs() > 0.0);
        field.clear();
        assert_eq!(field.count(), 0);
    }

    #[test]
    fn cache_line_alignment_64_bytes() {
        let s = SoaStore::new();
        assert_eq!(s.chunks.as_ptr() as usize % 64, 0);
        assert_eq!(s.chunks[0].px.as_ptr() as usize % 64, 0);
        assert_eq!(s.chunks[0].py.as_ptr() as usize % 64, 0);
        assert_eq!(s.chunks[0].pz.as_ptr() as usize % 64, 0);
        assert_eq!(s.chunks[0].vx.as_ptr() as usize % 64, 0);
        assert_eq!(s.chunks[0].vy.as_ptr() as usize % 64, 0);
        assert_eq!(s.chunks[0].vz.as_ptr() as usize % 64, 0);
        assert_eq!(s.chunks[0].alive.as_ptr() as usize % 64, 0);

        let mut field = InstanceSoa::default();
        field.fill(2048, 25.0);
        assert_eq!(field.matrix_slice().as_ptr() as usize % 64, 0);
    }

    #[test]
    fn parallel_soa_step_and_instance_fill_determinism() {
        let mut s1 = SoaStore::new();
        let mut s2 = SoaStore::new();
        for i in 0..1024 {
            let x = ((i as f32 * 0.23) % 30.0) - 15.0;
            let z = ((i as f32 * 0.37) % 30.0) - 15.0;
            let y = 1.5 + ((i as f32 * 0.11) % 4.0);
            s1.alloc(i + 1, Vec3::new(x, y, z), 0.4, 1.0).unwrap();
            s2.alloc(i + 1, Vec3::new(x, y, z), 0.4, 1.0).unwrap();
        }
        for _ in 0..10 {
            let c1 = s1.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5);
            let c2 = s2.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5);
            assert_eq!(c1, c2);
        }
        for i in 0..1024 {
            assert_eq!(s1.pos(i), s2.pos(i));
        }

        // Parallel vs scalar SoaStore step equivalence
        let mut s_scalar = s1.clone();
        let mut s_par = s1.clone();
        let _ = s_par.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5);
        // Run scalar chunk integration manually on s_scalar and compare against s_par
        let num_chunks = s_scalar.count.div_ceil(SOA_CHUNK_LEN).min(NUM_CHUNKS);
        let damp = 1.0 - 0.12;
        let inv_cell = 1.0 / 2.5;
        for ci in 0..num_chunks {
            let aw = &mut s_scalar.awake_masks[ci];
            if *aw != 0 {
                integrate_chunk_scalar(
                    &mut s_scalar.chunks[ci],
                    aw,
                    1.0 / 60.0,
                    -18.0,
                    0.35,
                    damp,
                    inv_cell,
                );
            }
        }
        s_scalar.awake_list.clear();
        for ci in 0..num_chunks {
            let mut m = s_scalar.awake_masks[ci];
            let base = (ci << 6) as u32;
            while m != 0 {
                let lane = m.trailing_zeros();
                m &= m - 1;
                s_scalar.awake_list.push(base | lane);
            }
        }
        s_scalar.build_grid(s_scalar.count);
        let _ = s_scalar.solve_contacts(s_scalar.count);
        for i in 0..1024 {
            let p_par = s_par.pos(i);
            let p_sca = s_scalar.pos(i);
            assert!((p_par - p_sca).length() < 1e-5, "idx {i}: {p_par:?} vs {p_sca:?}");
        }

        // Parallel vs scalar InstanceSoa equivalence
        let mut f1 = InstanceSoa::default();
        f1.fill(1500, 30.0);
        let mut scalar_mat = [0.0_f32; 16];
        let mut scalar_col = [0.0_f32; 3];
        let (mut px, mut py, mut pz, mut sc, mut yw, mut ph, mut sp) =
            (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        let inv = 1.0 / 1500.0;
        let two_pi = std::f32::consts::TAU;
        for idx in [0usize, 511, 1024, 1499] {
            fill_instance_slot(
                idx,
                inv,
                two_pi,
                30.0,
                &mut px,
                &mut py,
                &mut pz,
                &mut sc,
                &mut yw,
                &mut ph,
                &mut sp,
                &mut scalar_mat,
                &mut scalar_col,
            );
            assert_eq!(&f1.matrix_slice()[idx * 16..(idx + 1) * 16], &scalar_mat);
        }
    }

    #[test]
    fn solve_contacts_collides_with_static_and_sleeping_at_lower_indices() {
        // Case A: Static body at idx 0, dynamic awake body at idx 1
        let mut s_static = SoaStore::new();
        s_static.alloc(1, Vec3::new(0.0, 0.5, 0.0), 0.5, 0.0).unwrap();
        s_static.alloc(2, Vec3::new(0.3, 0.5, 0.0), 0.5, 1.0).unwrap();
        let checks_a = s_static.step(1.0 / 60.0, 0.0, 0.0, 0.0, 2.5);
        assert!(checks_a >= 1, "expected >= 1 contact check against static idx 0, got {checks_a}");
        assert!(
            s_static.pos(1).x > 0.3,
            "expected dynamic idx 1 to separate from static idx 0, got {:?}",
            s_static.pos(1)
        );
        assert!(
            (s_static.pos(0).x - 0.0).abs() < 1e-6,
            "static idx 0 must remain stationary, got {:?}",
            s_static.pos(0)
        );

        // Case B: Sleeping dynamic body at idx 0, awake dynamic body at idx 1
        let mut s_sleep = SoaStore::new();
        s_sleep.alloc(1, Vec3::new(0.0, 0.5, 0.0), 0.5, 1.0).unwrap();
        // Force idx 0 into sleeping state cleanly
        s_sleep.chunks[0].sleep[0] = 1;
        s_sleep.awake_masks[0] &= !1u64;
        s_sleep.alloc(2, Vec3::new(0.3, 0.5, 0.0), 0.5, 1.0).unwrap();
        let checks_b = s_sleep.step(1.0 / 60.0, 0.0, 0.0, 0.0, 2.5);
        assert!(checks_b >= 1, "expected >= 1 contact check against sleeping idx 0, got {checks_b}");
        assert!(
            s_sleep.pos(1).x > 0.3 && s_sleep.pos(0).x < 0.0,
            "expected sleeping idx 0 and awake idx 1 to separate, got p0={:?} p1={:?}",
            s_sleep.pos(0),
            s_sleep.pos(1)
        );
    }
}
