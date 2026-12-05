//! Compact agent protocol + in-process tool dispatch — parity target for `/agent/tools.json`.

mod assets;
mod bounce_field;
mod catalog;
mod compose;
mod dispatch;
mod ease;
mod game_port;
mod ecs_catalog;
mod hash;
mod height_intent;
mod jobs;
mod net;
mod observe;
mod paid_pack;
mod pack_latch;
mod cluster_latch;
mod verse_latch;
mod spark_path;
mod gltf_latch;
mod blender_connect;
mod maya_connect;
mod gen_ops;
mod saucer_latch;
mod knife_latch;
mod ladle_latch;
mod spoon_latch;
mod fork_latch;
mod glass_latch;
mod napkin_latch;
mod coaster_latch;
mod tray_latch;
mod pitcher_latch;
mod pot_latch;
mod pan_latch;
mod bowl_latch;
mod kettle_latch;
mod plate_latch;
mod cup_latch;
mod book_latch;
mod candle_latch;
mod basket_latch;
mod towel_latch;
mod window_latch;
mod blanket_latch;
mod pillow_latch;
mod hamper_latch;
mod vase_latch;
mod fireplace_latch;
mod clock_latch;
mod painting_latch;
mod curtain_latch;
mod wardrobe_latch;
mod nightstand_latch;
mod rug_latch;
mod dresser_latch;
mod dryer_latch;
mod bathtub_latch;
mod washer_latch;
mod shower_latch;
mod toilet_latch;
mod oven_latch;
mod fridge_latch;
mod sink_latch;
mod cabinet_latch;
mod worktop_latch;
mod couch_latch;
mod desk_latch;
mod bed_latch;
mod chair_latch;
mod table_latch;
mod sign_latch;
mod shelf_latch;
mod chest_latch;
mod lamp_latch;
mod crate_latch;
mod bench_latch;
mod rail_latch;
mod floor_latch;
mod pillar_latch;
mod roof_latch;
mod ramp_latch;
mod ladder_latch;
mod door_latch;
mod bridge_latch;
mod fence_latch;
mod barter_latch;
mod repair_latch;
mod wall_latch;
mod sleep_latch;
mod water_latch;
mod chop_latch;
mod fish_latch;
mod lockpick_latch;
mod make_latch;
mod dig_latch;
mod toss_latch;
mod ride_latch;
mod mine_latch;
mod hook_latch;
mod grow_latch;
mod stamina_latch;
mod swap_latch;
mod hold_latch;
mod switch_latch;
mod key_latch;
mod reach_latch;
mod build_round;
mod ship_act;
mod plan_act;
mod see_act;
mod checkpoint_latch;
mod arena_latch;
mod respawn_latch;
mod loop_latch;
mod fold_latch;
mod publish_latch;
mod timer_latch;
mod score_latch;
mod life_latch;
mod collect_latch;
mod quest_latch;
mod obj_connect;
mod usd_connect;
mod fbx_connect;
mod houdini_connect;
mod substance_connect;
mod zbrush_connect;
mod host_connect;
mod joint_latch;
mod sound_latch;
mod hud_compose;
mod skill_latch;
mod ship_playable;
mod rune_latch;
mod patrol;
mod build_win;
mod plan;
mod plan_play;
mod play;
mod playtest_critic;
pub mod spatial;
mod pose_seal;
mod probe;
mod root_seal;
mod scripts;
mod stability;
mod undo;
mod world;

pub use assets::{AssetStore, AudioBus, ClipBlend, ClipEdge, ClipGraph, ClipNode};
pub use catalog::{
    export_scene, get_scene, list_catalog, list_scene_names, BenchMetrics, SceneDoc,
};
pub use ecs_catalog::{
    bind_last, ecs_catalog, ecs_catalog_summary,
    resolve_compose_target, skill_steps, COMPONENTS as ECS_COMPONENTS, PACKS as ECS_PACKS,
    SKILLS as ECS_SKILLS,
};
pub use compose::compose;
pub use dispatch::ToolRuntime;
pub use ease::{
    boot_playable_json, measure_self_heal_rate, repair_json, skill_graph_from_steps,
    STEPS_TO_PLAYABLE_MEASURED,
};
pub use hash::{fnv_digest, world_hash, world_hash_into, world_hash_into_motion, HashScratch, quant_centi};
pub use bounce_field::BounceField;
pub use pack_latch::{PackLatch, FORMATS as PACK_LATCH_FORMATS};
pub use hold_latch::HoldLatch;
pub use switch_latch::SwitchLatch;
pub use arena_latch::ArenaLatch;
pub use respawn_latch::RespawnLatch;
pub use loop_latch::LoopLatch;
pub use fold_latch::FoldLatch;
pub use timer_latch::TimerLatch;
pub use score_latch::ScoreLatch;
pub use life_latch::LifeLatch;
pub use collect_latch::CollectLatch;
pub use quest_latch::QuestLatch;
pub use obj_connect::{ObjConnect, FIXTURE_GLTF_URL as OBJ_FIXTURE_GLTF_URL};
pub use usd_connect::{UsdConnect, FIXTURE_GLTF_URL as USD_FIXTURE_GLTF_URL};
pub use fbx_connect::{FbxConnect, FIXTURE_GLTF_URL as FBX_FIXTURE_GLTF_URL};
pub use houdini_connect::{HoudiniConnect, FIXTURE_GLTF_URL as HOUDINI_FIXTURE_GLTF_URL};
pub use substance_connect::{SubstanceConnect, FIXTURE_GLTF_URL as SUBSTANCE_FIXTURE_GLTF_URL};
pub use zbrush_connect::{ZbrushConnect, FIXTURE_GLTF_URL as ZBRUSH_FIXTURE_GLTF_URL};
pub use cluster_latch::ClusterLatch;
pub use verse_latch::VerseLatch;
pub use spark_path::spark_path;
pub use gltf_latch::GltfLatch;
pub use blender_connect::{BlenderConnect, FIXTURE_GLTF_URL};
pub use maya_connect::{MayaConnect, FIXTURE_GLTF_URL as MAYA_FIXTURE_GLTF_URL};
pub use gen_ops::{GenStore, OPS as GEN_OPS};
pub use host_connect::{
    adapters_catalog, export_schemas, format_host_result, parse_host_call, HostConnect, HostKind,
};
pub use joint_latch::{JointStore, KINDS as JOINT_KINDS};
pub use sound_latch::{SoundStore, CUES as SOUND_CUES};
pub use hud_compose::{HudStore, WIDGETS as HUD_WIDGETS};
pub use skill_latch::skill_latch_plan;
pub use rune_latch::{RuneLatch, RUNE_OPS};
pub use height_intent::HeightIntent;
pub use pose_seal::PoseSkeleton;
pub use root_seal::RootSeal;
pub use net::{DeltaCodec, InterpBuffer, Lockstep, NetState, PredictionClock, ReplicaBus};
pub use plan::plan_goal;
pub use probe::{budget_observe, estimate_tokens, ProbeArgs, ProbeBranch, SealArgs};
pub use playtest_critic::{
    merge_vlm_inspection_into_report, playtest_critic, run_unified_playtest_critic,
    run_unified_playtest_critic_with_options, PlaytestCriticOptions, PlaytestCriticReport,
    PlaytestCriticRequest, PlaytestIssue, PlaytestRepairStep, PlaytestSeverity, VisualIssueFlag,
    VlmInspectionSummary, PLAYTEST_LIT_STEPS,
};
pub use spatial::*;
pub use stability::{ci_soak, lockstep_soak, SoakReport, FIXED_DT};
pub use undo::{UndoEntry, UndoStack};
pub use world::{Camera, Entity, World, WorldSnap};

use schemars::{schema_for, JsonSchema};
use serde::{Deserialize, Serialize};

pub const PROTOCOL: &str = "aether.agent.v1";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ObserveArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// Schema-min digest: short keys + entity rows + coupled world_hash.
    #[serde(default)]
    pub digest: bool,
    /// With digest: upserts/removes vs last digest.
    #[serde(default)]
    pub delta: bool,
    #[serde(default)]
    pub compact: bool,
}

fn default_limit() -> u32 {
    16
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpawnArgs {
    pub kind: SpawnKind,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default)]
    pub z: f32,
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default)]
    pub yaw: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default = "default_true")]
    pub spin: bool,
}

fn default_scale() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpawnKind {
    Monolith,
    Crystal,
    Orb,
    Tower,
    Knot,
    Spire,
    Arch,
    Drone,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SetTransformArgs {
    pub id: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UndoCheckpointArgs {
    #[serde(default = "default_checkpoint")]
    pub label: String,
}

fn default_checkpoint() -> String {
    "checkpoint".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SimPauseArgs {
    #[serde(default = "default_true")]
    pub paused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SimStepArgs {
    #[serde(default = "default_step")]
    pub seconds: f32,
}

fn default_step() -> f32 {
    1.0 / 60.0
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanStep {
    pub tool: String,
    #[serde(default)]
    pub args: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunPlanArgs {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<PlanStep>>,
}

/// Emit JSON Schema for a core tool arg — smoke for schema parity.
pub fn observe_schema_json() -> String {
    let schema = schema_for!(ObserveArgs);
    serde_json::to_string_pretty(&schema).expect("schema serialize")
}

pub fn spawn_schema_json() -> String {
    let schema = schema_for!(SpawnArgs);
    serde_json::to_string_pretty(&schema).expect("schema serialize")
}

/// Tools implemented on the native `ToolRuntime` path.
pub const NATIVE_DONE: &[&str] = &[
    "ping",
    "observe",
    "spawn",
    "set_transform",
    "despawn",
    "clear",
    "world_hash",
    "undo_checkpoint",
    "undo",
    "undo_status",
    "sim_pause",
    "sim_resume",
    "sim_step",
    "bb_set",
    "bb_get",
    "bb_list",
    "list_catalog",
    "ecs_catalog",
    "ecs_compose",
    "list_scenes",
    "load_scene",
    "benchmark", // helper for scorecard metrics; fill = InstanceSoa
    "plan",      // offline regex compile (TS planGoal)
    "compose",   // offline intent parser
    "burst_spawn", // lean InstanceSoa fill; no GPU InstancedField
    "set_mood",
    "set_camera",
    "set_quality",
    "optimize",
    "save_world",
    "load_world",
    "inject_key",
    "inject_look",
    "editor_enable",
    "editor_select",
    "editor_pick",
    "editor_translate",
    "editor_rotate",
    "editor_scale",
    "editor_material",
    "editor_apply",
    "editor_export",
    "run_plan", // explicit steps, or plan(goal) then execute
    "set_bus_gain",
    "set_material",
    "play_anim",
    "load_gltf", // stub: entity + optional stub:// clips; no decoder
    "gltf_latch", // GltfLatch: mesh digest + optional spawn bind
    "gltf_seal",  // GltfLatch: mesh_hash + world_hash verify
    "blender_connect", // BlenderConnect: seal|export|invoke|verify (not DCC panels)
    "blender_export",  // one-shot bpy/fixture → glTF → GltfLatch + hash verify
    "maya_connect", // MayaConnect: seal|export|invoke|verify (not Maya DCC panels)
    "maya_export",  // one-shot stub/ma/mb → glTF → GltfLatch + hash verify
    "import_asset",  // PackLatch: cross-engine latch (glTF/FBX/export recipes)
    "list_imported",
    "bind_prefab",
    "pack_latch", // one-shot import+bind (adoption bar vs AssetDB+MCP)
    "pack_seal",  // PackLatch++ multi-engine batch + pack/world_hash verify
    "cluster_latch", // ClusterLatch dense mesh cluster bind+hash (NOT Nanite)
    "gen_op",     // generator opcodes (mesh/material/sfx/vfx/hud)
    "gen_seal",   // gen digest + world_hash closed-loop
    "saucer_latch", // SaucerLatch: 0.75 rim and a well
    "knife_latch", // KnifeLatch: handle and dropping blade
    "ladle_latch", // LadleLatch: cup and long grip
    "spoon_latch", // SpoonLatch: bowl and rising handle
    "fork_latch", // ForkLatch: handle and two tines
    "glass_latch", // GlassLatch: foot, stem, and rim
    "napkin_latch", // NapkinLatch: 0.5 cloth at y=0.5
    "coaster_latch", // CoasterLatch: 0.25 pad at y=0.375
    "tray_latch", // TrayLatch: 1x0.5 at y=0.25
    "pitcher_latch", // PitcherLatch: body y=0.375, spout and handle at y=0.5
    "pot_latch", // PotLatch: base y=0.125, rim y=0.5, lug y=0.375
    "pan_latch", // PanLatch: skillet y=0.25, handle y=0.375 span 0.75
    "bowl_latch", // BowlLatch: rim y=0.25 span 0.5, dip y=0.125
    "kettle_latch", // KettleLatch: body y=0.25, spout y=0.375, lid y=0.5
    "plate_latch", // PlateLatch: 0.5 dish at y=0.125
    "cup_latch", // CupLatch: bowl y=0.125, handle y=0.25 offset
    "book_latch", // BookLatch: closed book y=1 span 0.25
    "candle_latch", // CandleLatch: stick y=0, flame y=0.375
    "basket_latch", // BasketLatch: rim y=0.375 span 0.75, floor y=0.125
    "towel_latch", // TowelLatch: rod y=1.5 span 0.5, hem y=0.75
    "window_latch", // WindowLatch: 1x1 pane, sill y=1
    "blanket_latch", // BlanketLatch: 1x1 cloth at y=0.25
    "pillow_latch", // PillowLatch: pad y=0.375 span 0.5
    "hamper_latch", // HamperLatch: rim y=0.5 span 0.5, floor y=0.125
    "vase_latch", // VaseLatch: base y=0.125, lip y=0.75
    "fireplace_latch", // FireplaceLatch: hearth y=0.125 span 1.5, mantel y=1.25
    "clock_latch", // ClockLatch: face y=1.75, pendulum y=1.25
    "painting_latch", // PaintingLatch: 0.5 canvas, bottom edge y=1.5
    "curtain_latch", // CurtainLatch: rod y=2.25 span 1.5, hem y=0.25
    "wardrobe_latch", // WardrobeLatch: doors y=1 span 0.75, rail y=1.75
    "nightstand_latch", // NightstandLatch: top y=0.625, drawer y=0.375
    "rug_latch", // RugLatch: 1x1 pile at y=0.125
    "dresser_latch", // DresserLatch: drawers at y=0.25, 0.625, and 1
    "dryer_latch", // DryerLatch: body y=0.5, side exhaust y=1.125
    "bathtub_latch", // BathtubLatch: rims y=0.625 span 1.5, drain y=0.125
    "washer_latch", // WasherLatch: body y=0.375, porthole y=0.625 half a unit forward
    "shower_latch", // ShowerLatch: tray y=0.125 span 1, head y=2.25
    "toilet_latch", // ToiletLatch: seat at xz, tank half a unit behind
    "oven_latch", // OvenLatch: box y=0.5 and vent y=1.5
    "fridge_latch", // FridgeLatch: y=0, freezer split y=1.25, top y=1.75
    "sink_latch", // SinkLatch: rim y=1 and bowl y=0.75
    "cabinet_latch", // CabinetLatch: shelves at y=0, y=1, y=2
    "worktop_latch", // WorktopLatch: L counter at y=1 (counter_latch is the riposte seal)
    "couch_latch", // CouchLatch: two seats and a back behind the middle
    "desk_latch", // DeskLatch: 2-unit surface at y=0.75
    "bed_latch", // BedLatch: head y=0.5, foot y=0.25 two units on
    "chair_latch", // ChairLatch: seat at xz, back half a unit behind
    "table_latch", // TableLatch: 1x1 top at y=0.75
    "sign_latch", // SignLatch: post y=0 and board y=2
    "shelf_latch", // ShelfLatch: board at y=1.25 from xz to x+1
    "chest_latch", // ChestLatch: base y=0.25 and lid y=0.5
    "lamp_latch", // LampLatch: post at y=0, head at y=2.5
    "crate_latch", // CrateLatch: unit crate centered at y=0.5
    "bench_latch", // BenchLatch: seat y=0.5 and back y=1 at xz
    "rail_latch", // RailLatch: handrail at y=1.5 from xz to x+2
    "floor_latch", // FloorLatch: 1x1 tile at y=0
    "pillar_latch", // PillarLatch: column from y=0 to y=4 at xz
    "roof_latch", // RoofLatch: slab at y=3 over xz..x+2, z..z+2
    "ramp_latch", // RampLatch: slope from xz up to x+2
    "ladder_latch", // LadderLatch: climb from y=0 to y=3 at xz
    "door_latch", // DoorLatch: place a gate, same xz opens it (gate_latch is the progress seal)
    "bridge_latch", // BridgeLatch: span from xz to x+4
    "fence_latch", // FenceLatch: two posts at xz and xz+2
    "barter_latch", // BarterLatch: spend give, receive take (trade_latch stays the seal)
    "repair_latch", // RepairLatch: restore a tagged prop to full scale
    "wall_latch", // WallLatch: place a wall at xz (build_latch stays the place seal)
    "sleep_latch", // SleepLatch: rest n seconds, then playable.rested
    "water_latch", // WaterLatch: fill from the first water
    "chop_latch", // ChopLatch: fell a tagged tree into a stump
    "fish_latch", // FishLatch: stay by water to catch; leaving resets
    "lockpick_latch", // LockpickLatch: stay near a lock to open it
    "make_latch", // MakeLatch: spend one ore to craft recipe ax
    "dig_latch", // DigLatch: open a hole at xz
    "toss_latch", // TossLatch: throw the toss prop to one xz point
    "ride_latch", // RideLatch: mount or dismount; sim_step keeps the seat
    "mine_latch", // MineLatch: pull a tagged ore off the ground
    "hook_latch", // HookLatch: pull the player to one xz point
    "grow_latch", // GrowLatch: crop scales to 2 and marks ripe
    "stamina_latch", // StaminaLatch: move-key spends a meter; empty pawn stays put
    "swap_latch", // SwapLatch: exchange player and a tagged decoy (not prefab/script)
    "hold_latch", // HoldLatch: stay inside a radius to win (not zone prefab/HUD)
    "switch_latch", // SwitchLatch: toggle a tagged prop (not lamp prefab/HUD)
    "key_latch", // KeyLatch: open a tagged gate (not lock prefab + key item)
    "reach_latch", // ReachLatch: reach-point win (not goal prefab + trigger + HUD)
    "play_loop", // evidence loop inside; receipt is {w}
    "build_round", // goal → compose → play → observe card
    "ship_act", // pack playable, reply is the observe card {s,n}
    "plan_act", // plan, run first act, reply is a compact tip
    "checkpoint_latch", // CheckpointLatch: place the player (not prefab+trigger+restore)
    "arena_latch", // ArenaLatch: leave the radius and fail (not bounds volume/HUD)
    "respawn_latch", // RespawnLatch: lives + return to spawn (not spawn-point UI)
    "loop_latch", // LoopLatch: verb+win+fail → playable loop (not an editor game-mode)
    "fold_schema", // FoldLatch: one schema in context → playable (not an MCP tool catalog)
    "publish_latch", // PublishLatch: pack the current playable (not build/cook/upload)
    "timer_latch", // TimerLatch: countdown, playable.timeup (not timer script/HUD)
    "score_latch", // ScoreLatch: add points, win at goal (not score manager/HUD)
    "life_latch", // LifeLatch: hp + hazard overlap fail (not health component/UI)
    "collect_latch", // CollectLatch: spawn pickups + overlap win (not trigger/score/UI)
    "quest_latch", // QuestLatch: QuestGraph quests/objectives in the dispatcher (not attached to the scene)
    "obj_connect", // ObjConnect: seal|export|invoke|verify (not Unity/UE OBJ docks)
    "obj_export",  // one-shot stub/obj → glTF → GltfLatch + hash verify
    "usd_connect", // UsdConnect: seal|export|invoke|verify (not Unity/UE USD docks)
    "usd_export",  // one-shot stub/usd → glTF → GltfLatch + hash verify
    "fbx_connect", // FbxConnect: seal|export|invoke|verify (not Unity/UE FBX docks)
    "fbx_export",  // one-shot stub/fbx → glTF → GltfLatch + hash verify
    "houdini_connect", // HoudiniConnect: seal|export|invoke|verify (not Houdini DCC panels)
    "houdini_export",  // one-shot stub/hip/hipnc → glTF → GltfLatch + hash verify
    "substance_connect", // SubstanceConnect: seal|export|invoke|verify (not Substance DCC panels)
    "substance_export",  // one-shot stub/sbsar/sbs → glTF/texture → GltfLatch + hash verify
    "zbrush_connect", // ZbrushConnect: seal|export|invoke|verify (not ZBrush DCC panels)
    "zbrush_export",  // one-shot stub/ztl/goz → glTF → GltfLatch + hash verify
    "bounce_bake", // BounceField++ agent GI probe seal — NOT Lumen
    "sound_op",   // SoundLatch: spatial cue + mixer bus (not Wwise/FMOD panels)
    "sound_seal", // sound digest + bus/listener → world_hash
    "hud_op",     // HudCompose: widget state (not UMG/uGUI)
    "hud_seal",   // hud digest → world_hash
    "height_stamp", // HeightIntent: sparse heightfield stamp+seal (not Landscape)
    "play_gltf_clip",
    "define_clip_graph",
    "clip_graph_go",
    "clip_graph_define",
    "clip_play",
    "clip_blend",
    "skeleton_bind",
    "clip_recipe",
    "pose_seal",
    "root_seal", // RootSeal: locomotion root delta → hash (not AnimBP root motion)
    "lockstep_tick",
    "publish_replica", // CAL recovery delta (in-process bus)
    "net_sync",        // CAL production: command batch + checksum + interest delta
    "replay_commands", // CAL agent command replay + fidelity
    "net_etas_probe",  // real ETAS server + clients: do replicated poses converge
    "net_predict",
    "net_interp_push",
    "net_interp_sample",
    "query",
    "inspect_entity",
    "enable_physics",
    "impulse",
    "joint_latch",  // JointLatch: ball/hinge/fixed/distance + ragdoll_chain
    "joint_break",
    "joint_limit",
    "joint_seal",   // joint digest + world_hash
    "graph_latch",  // clip graph → graph_hash + world_hash
    "sim_stats",
    "pathfind",
    "path_follow",
    "flow_build",
    "flow_follow",
    "navmesh_path",
    "build_navmesh",
    "rebuild_nav",
    "set_control_mode",
    "command_log",
    "check_goal", // Aether-native tag-proximity win (not Unity triggers)
    "budget_observe", // token-budget auto-prune digest
    "probe",          // speculative plan branches + rollback cost
    "seal",           // intent → execute → hash → budget digest (closed loop)
    // complementary playable enrichment (AE-20) — does not replace #17 control/log/goal
    "possess",
    "attach_script",
    "list_scripts",
    "script_batch",
    "attach_patrol",
    "patrol_route",
    "schedule_job",
    "stability_soak", // invention: twin ToolRuntime world_hash lockstep soak
    "set_weave",      // Intent Weave latch/present Hz (not DLSS/FSR FG)
    "weave_stats",    // weave add-latency + present FPS
    // Paid store legal-export pipeline (append-only; sibling to cross-engine bridge)
    "convert_unity_pack",
    "convert_unreal_export",
    "import_paid_pack",
    // Agent Ease Kit (append-only)
    "boot_playable",
    "repair_from_error",
    "playtest_critic",
    "prompt_seal",
    "skill_graph",
    "world_memory",
    // GamePort — structure port (scenes/Blueprints/GDScript/Bevy) not assets alone
    "scene_port",
    "blueprint_latch",
    "gdscript_map",
    "bevy_schedule_bridge",
    "game_port",
    // HostConnect — Claude / Codex / Cursor bridge (not Unity/Unreal Hub AI plugins)
    "host_connect",
    // SkillLatch — Unity 7 CLI/skills/co-contributor beat (append-only)
    "skill_latch",
    // RuneLatch — agent hot scripts (load/edit/run + world_hash; not GDScript/C#/Bevy recompile)
    "script_load",
    "script_edit",
    "script_run",
    "script_list",
    "ship_playable",
    // plan_play — one schema for scene → possess → win (not play-mode / PIE)
    // see_act — observe stays inside; one round, reply is {w,h}
    "see_act",
    "plan_play",
    "build_win", // compose + win; receipt is {n,w}
    "lane_win", // play + stop position; receipt is {w,x}
    // M3.1 Semantic Spatial Placement API (physics/BVH/NavMesh-backed)
    "place_on_ground",
    "snap_against_wall",
    "fill_room_layout",
    "keep_walkable_clearance",
    "frame_camera_on_actor",
    "audit_overlaps",
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn observe_roundtrip() {
        let a = ObserveArgs {
            tag: Some("prop".into()),
            limit: 8,
            digest: true,
            delta: false,
            compact: true,
        };
        let v = serde_json::to_value(&a).unwrap();
        let b: ObserveArgs = serde_json::from_value(v).unwrap();
        assert!(b.compact);
        assert!(b.digest);
        assert_eq!(b.limit, 8);
    }

    #[test]
    fn schemas_nonempty() {
        assert!(observe_schema_json().contains("ObserveArgs"));
        assert!(spawn_schema_json().contains("SpawnKind"));
    }

    #[test]
    fn dispatch_spawn_observe_hash_undo() {
        let mut rt = ToolRuntime::new();
        let sp = rt
            .call(
                "spawn",
                json!({ "kind": "monolith", "x": 1.0, "z": 2.0 }),
            )
            .unwrap();
        assert_eq!(sp["id"], 1);

        let obs = rt
            .call("observe", json!({ "compact": true, "limit": 8 }))
            .unwrap();
        assert_eq!(obs["n"], 1);
        assert_eq!(obs["objects"][0]["name"], "monolith");

        let dig = rt
            .call("observe", json!({ "digest": true, "limit": 8 }))
            .unwrap();
        assert_eq!(dig["v"], 1);
        assert_eq!(dig["n"], 1);
        assert!(dig["h"].as_str().unwrap().len() >= 8);
        assert_eq!(dig["e"][0][1], "monolith");
        let h_from_digest = dig["h"].clone();

        let delta = rt
            .call("observe", json!({ "digest": true, "delta": true, "limit": 8 }))
            .unwrap();
        assert_eq!(delta["d"], 2);
        assert_eq!(delta["h"], h_from_digest);
        assert!(delta["u"].as_array().unwrap().is_empty());
        assert!(delta["r"].as_array().unwrap().is_empty());

        let h1 = rt.call("world_hash", json!({})).unwrap();
        assert_eq!(h1["hash"], h_from_digest);
        rt.call("undo_checkpoint", json!({ "label": "pre" })).unwrap();
        rt.call(
            "set_transform",
            json!({ "id": 1, "x": 9.0 }),
        )
        .unwrap();
        let h2 = rt.call("world_hash", json!({})).unwrap();
        assert_ne!(h1["hash"], h2["hash"]);
        let dig2 = rt
            .call("observe", json!({ "digest": true, "delta": true, "limit": 8 }))
            .unwrap();
        assert_eq!(dig2["h"], h2["hash"]);
        assert_eq!(dig2["u"].as_array().unwrap().len(), 1);
        rt.call("undo", json!({})).unwrap();
        let h3 = rt.call("world_hash", json!({})).unwrap();
        assert_eq!(h1["hash"], h3["hash"]);
    }

    #[test]
    fn sim_clock_and_run_steps() {
        let mut rt = ToolRuntime::new();
        rt.call("sim_pause", json!({ "paused": true })).unwrap();
        let step = rt
            .call("sim_step", json!({ "seconds": 0.1 }))
            .unwrap();
        assert!((step["elapsed"].as_f64().unwrap() - 0.1).abs() < 1e-6);

        let results = rt
            .run_steps(&[
                PlanStep {
                    tool: "spawn".into(),
                    args: json!({ "kind": "orb", "y": 1.0 }),
                },
                PlanStep {
                    tool: "ping".into(),
                    args: json!({}),
                },
            ])
            .unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[1]["ok"], true);
    }

    #[test]
    fn plan_compose_burst_mood_camera_optimize() {
        let mut rt = ToolRuntime::new();
        let planned = rt
            .call("plan", json!({ "goal": "neon yard with cinematic camera" }))
            .unwrap();
        let tools: Vec<&str> = planned["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["tool"].as_str().unwrap())
            .collect();
        assert!(tools.contains(&"load_scene"));
        assert!(tools.contains(&"set_camera"));

        let run = rt
            .call(
                "run_plan",
                json!({ "goal": "neon yard with cinematic camera" }),
            )
            .unwrap();
        assert!(run["executed"].as_u64().unwrap() >= 3);
        assert_eq!(rt.world.scene, "neon_yard");

        let composed = rt
            .call("compose", json!({ "prompt": "12 golden monoliths" }))
            .unwrap();
        assert_eq!(composed["spawned"], 12);

        assert!(rt
            .call("compose", json!({ "prompt": "" }))
            .unwrap_err()
            .contains("prompt required"));

        let mood = rt
            .call("set_mood", json!({ "mood": "neon" }))
            .unwrap();
        assert_eq!(mood["mood"], "neon");
        assert!(rt
            .call("set_mood", json!({ "mood": "bogus" }))
            .unwrap_err()
            .contains("unknown mood"));

        let cam = rt
            .call(
                "set_camera",
                json!({ "x": 1.0, "y": 2.0, "z": 3.0, "yaw": 0.5, "pitch": -0.1 }),
            )
            .unwrap();
        assert_eq!(cam["x"], 1.0);

        let burst = rt
            .call("burst_spawn", json!({ "count": 500, "radius": 12 }))
            .unwrap();
        assert_eq!(burst["count"], 500);
        assert_eq!(burst["drawCalls"], 0);
        assert_eq!(burst["backend"], "instance_soa");
        assert_eq!(rt.world.instances, 500);

        rt.call("set_quality", json!({ "tier": "fast" })).unwrap();
        let opt = rt.call("optimize", json!({})).unwrap();
        assert!(opt["tier"].is_string());
        assert_eq!(opt["culled_anims"], 0);
    }

    #[test]
    fn blender_export_feeds_gltf_latch() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "blender_export",
                json!({
                    "source": "file://hero.blend",
                    "scene": "Scene",
                    "format": "gltf",
                    "latch": true,
                    "verify": true,
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "blender_connect");
        assert_eq!(out["not"], "unity_unreal_dcc_sync_panels");
        assert_eq!(out["feeds"], "gltf_latch");
        assert_eq!(out["latched"], true);
        assert_eq!(out["verified"], true);
        assert!(out["mesh_hash"].as_str().unwrap().len() >= 8);
        assert!(out["world_hash"].as_str().unwrap().len() >= 8);
        assert_eq!(out["gltf_url"], FIXTURE_GLTF_URL);
        assert!(out["beats_unity_fbx"].as_bool().unwrap());
        let seal = rt
            .call(
                "blender_connect",
                json!({ "op": "seal", "id": "hero", "source": "blend", "mode": "export" }),
            )
            .unwrap();
        assert_eq!(seal["ok"], true);
    }

    #[test]
    fn maya_export_feeds_gltf_latch() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "maya_export",
                json!({
                    "source": "stub://hero",
                    "latch": true,
                    "verify": true,
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "maya_connect");
        assert_eq!(out["not"], "maya_dcc_sync_panels");
        assert_eq!(out["feeds"], "gltf_latch");
        assert_eq!(out["latched"], true);
        assert_eq!(out["verified"], true);
        assert_eq!(out["steps"], 1);
        assert!(out["mesh_hash"].as_str().unwrap().len() >= 8);
        assert!(out["world_hash"].as_str().unwrap().len() >= 8);
        assert!(out["gltf_url"].as_str().unwrap().contains("maya_connect"));
        assert!(out["beats_maya_unity_fbx"].as_bool().unwrap());
        let seal = rt
            .call(
                "maya_connect",
                json!({ "op": "seal", "id": "hero", "source": "ma", "mode": "export" }),
            )
            .unwrap();
        assert_eq!(seal["ok"], true);
    }

    #[test]
    fn skill_latch_beats_unity7_cli() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "skill_latch",
                json!({
                    "goal": "neon yard",
                    "human_steps": [{ "tool": "set_mood", "args": { "name": "neon" } }],
                }),
            )
            .unwrap();
        assert_eq!(out["invention"], "skill_latch");
        assert_eq!(out["outer_steps"], 1.0);
        assert_eq!(out["beats_unity7"], true);
        assert_eq!(out["executed_ok"], true);
        assert!(out["skill_latch_index"].as_f64().unwrap() >= 0.90);
        assert!(out["steps_vs_unity7_cli"]["reduction"].as_f64().unwrap() >= 2.0);
        assert!(out["world_hash"].as_str().unwrap().len() >= 8);
        assert_eq!(out["human_nodes"], 1);
    }

    #[test]
    fn rune_latch_load_edit_run_world_hash() {
        let mut rt = ToolRuntime::new();
        let load = rt
            .call(
                "script_load",
                json!({
                    "name": "nudge",
                    "ops": [
                        { "tool": "spawn", "args": { "kind": "orb", "x": 2.0 } },
                        { "tool": "set_transform", "args": { "id": "$last", "yaw": 1.0 } }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(load["technique"], "rune_latch");
        let _ = rt
            .call(
                "script_edit",
                json!({
                    "name": "nudge",
                    "append": [{ "tool": "set_mood", "args": { "mood": "neon" } }]
                }),
            )
            .unwrap();
        let run = rt.call("script_run", json!({ "name": "nudge" })).unwrap();
        assert_eq!(run["beats_all"], true);
        assert!(run["agent_scripting"].as_f64().unwrap() >= 0.90);
        let h = run["world_hash"].as_str().unwrap().to_string();
        assert!(h.len() > 4);
        let wh = rt.call("world_hash", json!({})).unwrap();
        assert_eq!(wh["hash"], h);
        // Fresh world → same script → expect_hash closed loop
        let _ = rt.call("clear", json!({ "all": true })).unwrap();
        let _ = rt
            .call(
                "script_load",
                json!({
                    "name": "nudge",
                    "ops": [
                        { "tool": "spawn", "args": { "kind": "orb", "x": 2.0 } },
                        { "tool": "set_transform", "args": { "id": "$last", "yaw": 1.0 } },
                        { "tool": "set_mood", "args": { "mood": "neon" } }
                    ]
                }),
            )
            .unwrap();
        let first = rt.call("script_run", json!({ "name": "nudge" })).unwrap();
        let expect = first["world_hash"].as_str().unwrap().to_string();
        let _ = rt.call("clear", json!({ "all": true })).unwrap();
        let _ = rt
            .call(
                "script_load",
                json!({
                    "name": "nudge",
                    "ops": [
                        { "tool": "spawn", "args": { "kind": "orb", "x": 2.0 } },
                        { "tool": "set_transform", "args": { "id": "$last", "yaw": 1.0 } },
                        { "tool": "set_mood", "args": { "mood": "neon" } }
                    ]
                }),
            )
            .unwrap();
        let sealed = rt
            .call(
                "script_run",
                json!({ "name": "nudge", "expect_hash": expect }),
            )
            .unwrap();
        assert_eq!(sealed["verified"], true);
        let listed = rt.call("script_list", json!({})).unwrap();
        assert_eq!(listed["invention"], "RuneLatch");
        assert!(!listed["scripts"].as_array().unwrap().is_empty());
    }


    #[test]
    fn root_seal_delta_hash() {
        let mut rt = ToolRuntime::new();
        let id = rt
            .call("spawn", json!({ "kind": "orb", "x": 0.0, "z": 0.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap() as i32;
        let out = rt
            .call(
                "root_seal",
                json!({ "id": id, "dx": 1.0, "dz": 0.5, "dyaw": 0.1 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "root_seal");
        assert_eq!(out["not"], "anim_blueprint_root_motion");
        assert!(out["root_hash"].as_str().unwrap().len() >= 8);
        assert!(out["world_hash"].as_str().unwrap().len() >= 8);
    }



    #[test]
    fn sound_latch_and_hud_compose_seal() {
        let mut rt = ToolRuntime::new();
        let sound = rt
            .call(
                "sound_seal",
                json!({
                    "ops": [
                        { "cue": "blip", "bus": "sfx", "x": 1.0, "z": 2.0, "gain": 0.7 },
                        { "cue": "chime", "bus": "ui" },
                        { "cue": "whoosh", "bus": "ambience", "rolloff": 1.5 },
                        { "cue": "hit", "bus": "sfx", "x": -2.0 }
                    ],
                    "listener_y": 1.6
                }),
            )
            .unwrap();
        assert_eq!(sound["technique"], "sound_latch");
        assert!(sound["cues"].as_u64().unwrap() >= 4);
        assert_eq!(sound["beats_unity_audiomixer"], true);
        assert!(sound["sound_latch_index"].as_f64().unwrap() >= 0.90);
        assert!(sound["world_hash"].as_str().unwrap().len() >= 8);

        let hud = rt
            .call(
                "hud_seal",
                json!({
                    "ops": [
                        { "widget": "health", "value": 0.9 },
                        { "widget": "score", "value": 42.0 },
                        { "widget": "crosshair" },
                        { "widget": "meter", "value": 0.3 }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(hud["technique"], "hud_compose");
        assert!(hud["widgets"].as_u64().unwrap() >= 4);
        assert_eq!(hud["beats_unity_ugui"], true);
        assert!(hud["hud_compose_index"].as_f64().unwrap() >= 0.90);
        assert!(hud["world_hash"].as_str().unwrap().len() >= 8);
    }

    #[test]
    fn bounce_bake_gi_seal_not_lumen() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "bounce_bake",
                json!({
                    "probes": [[0, 100, 0, 80], [200, 100, 0, 40], { "x": 50, "y": 80, "z": -30, "e": 60 }]
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "lumen");
        assert_eq!(out["technique"], "bounce_field");
        assert!(out["gi_hash"].as_str().unwrap().len() >= 8);
        assert!(out["agent_gi_seal"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["beats_lumen_agent_path"], true);
        assert!(out["honesty"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not lumen"));
    }

    #[test]
    fn editor_select_transform_export() {
        let mut rt = ToolRuntime::new();
        let sp = rt
            .call(
                "spawn",
                json!({ "kind": "monolith", "x": 1.0, "y": 0.0, "z": 2.0, "yaw": 0.1 }),
            )
            .unwrap();
        let id = sp["id"].as_i64().unwrap() as i32;

        assert!(rt
            .call("editor_translate", json!({ "dx": 1.0 }))
            .unwrap_err()
            .contains("nothing selected"));

        let en = rt
            .call("editor_enable", json!({ "enabled": true }))
            .unwrap();
        assert_eq!(en["enabled"], true);

        let sel = rt.call("editor_select", json!({ "id": id })).unwrap();
        assert_eq!(sel["selected"], id);
        assert!(sel.get("world_hash").and_then(|v| v.as_str()).is_some());
        assert!(rt.editor_enabled);
        let h0 = sel["world_hash"].as_str().unwrap().to_string();

        let moved = rt
            .call(
                "editor_translate",
                json!({ "dx": 1.0, "dy": 0.5, "dz": -1.0 }),
            )
            .unwrap();
        assert_eq!(moved["ok"], true);
        assert_ne!(moved["world_hash"], h0);
        rt.call("editor_rotate", json!({ "dyaw": 0.2 })).unwrap();
        rt.call("editor_scale", json!({ "factor": 2.0 })).unwrap();
        let mat = rt
            .call("editor_material", json!({ "material": "gold_emit" }))
            .unwrap();
        assert_eq!(mat["material"], "gold_emit");
        assert_ne!(mat["world_hash"], moved["world_hash"]);

        let e = rt.world.get(id).unwrap();
        assert!((e.x - 2.0).abs() < 1e-5);
        assert!((e.y - 0.5).abs() < 1e-5);
        assert!((e.z - 1.0).abs() < 1e-5);
        assert!((e.yaw - 0.3).abs() < 1e-5);
        assert!((e.scale - 2.0).abs() < 1e-5);

        let doc = rt
            .call("editor_export", json!({ "name": "agent_export" }))
            .unwrap();
        assert_eq!(doc["version"], 1);
        assert_eq!(doc["name"], "agent_export");
        assert_eq!(doc["entities"].as_array().unwrap().len(), 1);
        assert_eq!(doc["entities"][0]["prefab"], "monolith");
        assert_eq!(doc["entities"][0]["position"][0], 2.0);
        assert_eq!(doc["entities"][0]["material"], "gold_emit");

        let cleared = rt.call("editor_select", json!({ "id": null })).unwrap();
        assert!(cleared["selected"].is_null());
        assert!(rt
            .call("editor_scale", json!({ "factor": 1.1 }))
            .unwrap_err()
            .contains("nothing selected"));
    }

    #[test]
    fn editor_closed_loop_undo_hash() {
        let mut rt = ToolRuntime::new();
        let sp = rt
            .call(
                "spawn",
                json!({ "kind": "orb", "x": 0.0, "y": 1.0, "z": 0.0 }),
            )
            .unwrap();
        let id = sp["id"].as_i64().unwrap() as i32;

        rt.call("undo_checkpoint", json!({ "label": "editor_loop" }))
            .unwrap();
        let before = rt.call("world_hash", json!({})).unwrap();
        let h_before = before["hash"].as_str().unwrap().to_string();

        rt.call("editor_select", json!({ "id": id })).unwrap();
        let after_move = rt
            .call("editor_translate", json!({ "dx": 2.0, "dy": 0.0, "dz": 0.0 }))
            .unwrap();
        assert_ne!(after_move["world_hash"], h_before);
        rt.call("editor_material", json!({ "material": "ice" }))
            .unwrap();
        let mid = rt.call("world_hash", json!({})).unwrap();
        assert_ne!(mid["hash"], h_before);

        rt.call("undo", json!({})).unwrap();
        let restored = rt.call("world_hash", json!({})).unwrap();
        assert_eq!(restored["hash"], h_before);
        let doc = rt.call("editor_export", json!({ "name": "chk" })).unwrap();
        assert!(doc["entities"][0]["material"].is_null());
        let _ = id;
    }

    #[test]
    fn editor_apply_one_shot_hash() {
        let mut rt = ToolRuntime::new();
        let sp = rt
            .call(
                "spawn",
                json!({ "kind": "orb", "x": 0.0, "y": 0.0, "z": 0.0 }),
            )
            .unwrap();
        let id = sp["id"].as_i64().unwrap() as i32;
        let before = rt.call("world_hash", json!({})).unwrap();
        let applied = rt
            .call(
                "editor_apply",
                json!({
                    "id": id,
                    "dx": 3.0,
                    "dyaw": 0.5,
                    "factor": 2.0,
                    "material": "teal_glass",
                    "export": "apply_out"
                }),
            )
            .unwrap();
        assert_eq!(applied["ok"], true);
        assert_eq!(applied["selected"], id);
        assert_eq!(applied["material"], "teal_glass");
        assert_ne!(applied["world_hash"], before["hash"]);
        assert_eq!(applied["export"]["name"], "apply_out");
        assert_eq!(applied["export"]["entities"][0]["material"], "teal_glass");
        let e = rt.world.get(id).unwrap();
        assert!((e.x - 3.0).abs() < 1e-5);
        assert!((e.yaw - 0.5).abs() < 1e-5);
        assert!((e.scale - 2.0).abs() < 1e-5);
    }

    #[test]
    fn net_lockstep_replica_predict_interp() {
        let mut rt = ToolRuntime::new();
        rt.call(
            "spawn",
            json!({ "kind": "orb", "x": 1.0, "y": 0.0, "z": 2.0 }),
        )
        .unwrap();

        let tick1 = rt
            .call(
                "lockstep_tick",
                json!({ "actions": { "kind": "heartbeat" } }),
            )
            .unwrap();
        assert_eq!(tick1["tick"], 1);
        assert_eq!(tick1["peerId"], "peer-native");
        assert!(tick1["checksum"].as_u64().is_some());

        let pub1 = rt
            .call("publish_replica", json!({ "radius": 40 }))
            .unwrap();
        assert_eq!(pub1["published"], 1);
        assert_eq!(pub1["transport"], "in_process");
        assert_eq!(pub1["protocol"], "cal");
        assert!(pub1["delta_bytes"].as_u64().unwrap() > 0);
        assert_eq!(pub1["upserts"], 1);

        let sync = rt.call("net_sync", json!({ "radius": 40 })).unwrap();
        assert_eq!(sync["ok"], true);
        assert_eq!(sync["protocol"], "cal");
        assert!(sync["checksum_ms"].as_f64().unwrap() >= 0.0);
        assert!(sync["bandwidth_bytes"].as_u64().unwrap() > 0);
        let probe = rt
            .call("net_etas_probe", json!({ "clients": 2, "ticks": 120 }))
            .unwrap();
        assert_eq!(probe["protocol"], "etas");
        assert!(probe["max_error_m"].as_f64().unwrap() < 0.01);
        assert!(
            sync["bandwidth_bytes"].as_u64().unwrap()
                <= sync["snapshot_bytes"].as_u64().unwrap()
                    + sync["command_bytes"].as_u64().unwrap()
        );

        rt.call("undo_checkpoint", json!({ "label": "cal" })).unwrap();
        rt.call(
            "set_transform",
            json!({ "id": 1, "x": 9.0, "y": 0.0, "z": 9.0 }),
        )
        .unwrap();
        let expect = rt.call("world_hash", json!({})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();
        rt.call("undo", json!({})).unwrap();
        let replay = rt
            .call(
                "replay_commands",
                json!({
                    "steps": [{ "tool": "set_transform", "args": { "id": 1, "x": 9.0, "y": 0.0, "z": 9.0 } }],
                    "expect_hash": expect,
                    "keep": true,
                }),
            )
            .unwrap();
        assert_eq!(replay["fidelity"], 1.0);
        assert_eq!(replay["matched"], true);

        let pred = rt.call("net_predict", json!({ "id": 1 })).unwrap();
        assert_eq!(pred["ok"], true);
        assert!(pred["pose"].is_object());

        rt.call("sim_step", json!({ "seconds": 0.05 })).unwrap();
        rt.call(
            "net_interp_push",
            json!({ "id": 1, "x": 2.0, "y": 0.0, "z": 3.0, "t": 0.05 }),
        )
        .unwrap();
        rt.call("sim_step", json!({ "seconds": 0.1 })).unwrap();
        let sample = rt.call("net_interp_sample", json!({ "id": 1 })).unwrap();
        assert_eq!(sample["ok"], true);
        assert!(sample["pose"].is_object());

        // Publish with moved entity → delta upsert (seq advanced by prior net_sync)
        rt.call(
            "set_transform",
            json!({ "id": 1, "x": 5.0 }),
        )
        .unwrap();
        let pub2 = rt.call("publish_replica", json!({})).unwrap();
        assert!(pub2["seq"].as_u64().unwrap() >= 2);
        assert_eq!(pub2["upserts"], 1);
    }

    #[test]
    fn query_and_inspect_entity() {
        let mut rt = ToolRuntime::new();
        let a = rt
            .call("spawn", json!({ "kind": "orb", "x": 0.0, "z": 0.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap() as i32;
        let b = rt
            .call("spawn", json!({ "kind": "tower", "x": 3.0, "z": 0.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap() as i32;
        rt.call(
            "play_anim",
            json!({ "id": a, "clip": "spin", "speed": 1.0 }),
        )
        .unwrap();

        let q = rt
            .call("query", json!({ "tag": "prop", "limit": 8 }))
            .unwrap();
        assert!(q.as_array().unwrap().len() >= 2);

        let near = rt
            .call(
                "query",
                json!({ "near": { "x": 0.0, "y": 0.0, "z": 0.0, "radius": 1.0 }, "limit": 8 }),
            )
            .unwrap();
        let near_ids: Vec<i64> = near
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_i64().unwrap())
            .collect();
        assert!(near_ids.contains(&(a as i64)));
        assert!(!near_ids.contains(&(b as i64)));

        let anim = rt
            .call("query", json!({ "has": ["animate"], "limit": 8 }))
            .unwrap();
        assert_eq!(anim.as_array().unwrap().len(), 1);
        assert_eq!(anim[0]["id"], a);

        let miss = rt.call("inspect_entity", json!({ "id": 99999 })).unwrap();
        assert_eq!(miss["ok"], false);

        let insp = rt
            .call("inspect_entity", json!({ "id": a, "radius": 4.0 }))
            .unwrap();
        assert_eq!(insp["ok"], true);
        assert_eq!(insp["id"], a);
        assert_eq!(insp["components"]["animate"]["clip"], "spin");
        assert!(insp["nearby"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_i64() == Some(b as i64)));

        let plan = rt
            .call("run_plan", json!({ "goal": "physics knock impulse" }))
            .unwrap();
        let steps = plan["plan"]["steps"].as_array().unwrap();
        assert!(steps.iter().any(|s| s["tool"] == "query"));
        let results = plan["results"].as_array().unwrap();
        assert_eq!(results.len(), steps.len());
        let qi = steps.iter().position(|s| s["tool"] == "query").unwrap();
        assert!(results[qi]["result"].is_array());
    }

    #[test]
    fn nav_and_physics_tools() {
        let mut rt = ToolRuntime::new();
        let sp = rt
            .call(
                "spawn",
                json!({ "kind": "drone", "x": -4.0, "y": 1.0, "z": -4.0 }),
            )
            .unwrap();
        let id = sp["id"].as_i64().unwrap() as i32;

        let rebuild = rt.call("rebuild_nav", json!({})).unwrap();
        assert!(rebuild["navmesh_polys"].as_u64().unwrap() >= 1);
        assert_eq!(rebuild["bake"]["invention"], "lanebake_v1");
        let mesh = rt
            .call(
                "navmesh_path",
                json!({ "fx": -10.0, "fz": -10.0, "tx": 10.0, "tz": 10.0 }),
            )
            .unwrap();
        assert!(mesh["length"].as_u64().unwrap() >= 2);

        let pf = rt
            .call(
                "pathfind",
                json!({ "fx": -4.0, "fz": -4.0, "tx": 4.0, "tz": 4.0 }),
            )
            .unwrap();
        assert!(pf["length"].as_u64().unwrap() >= 2);

        let follow = rt
            .call(
                "path_follow",
                json!({ "id": id, "fx": -4.0, "fz": -4.0, "tx": 4.0, "tz": 4.0, "speed": 8.0 }),
            )
            .unwrap();
        assert_eq!(follow["ok"], true);

        let flow = rt
            .call("flow_build", json!({ "x": 2.0, "z": 2.0 }))
            .unwrap();
        assert_eq!(flow["ok"], true);
        let ff = rt
            .call("flow_follow", json!({ "ids": [id], "speed": 5.0 }))
            .unwrap();
        assert!(ff["following"].as_u64().unwrap() >= 1);

        rt.call("enable_physics", json!({ "id": id, "radius": 0.5 }))
            .unwrap();
        rt.call("impulse", json!({ "id": id, "y": 4.0, "x": 1.0 }))
            .unwrap();
        let step = rt
            .call("sim_step", json!({ "seconds": 0.05 }))
            .unwrap();
        assert!(step["physics"].as_u64().unwrap() >= 1);

        let stats = rt.call("sim_stats", json!({})).unwrap();
        assert_eq!(stats["physics_backend"], "soa_native");
        assert!(stats["soa_slots"].as_u64().unwrap() >= 1);

        let build = rt.call("build_navmesh", json!({})).unwrap();
        assert!(build["polys"].as_u64().unwrap() >= 1);
    }

    #[test]
    fn budget_observe_probe_seal() {
        let mut rt = ToolRuntime::new();
        for i in 0..80 {
            rt.call(
                "spawn",
                json!({ "kind": "orb", "x": i as f32, "z": (i % 7) as f32 }),
            )
            .unwrap();
        }
        let dig = rt
            .call("budget_observe", json!({ "token_budget": 160 }))
            .unwrap();
        assert!(dig["tokens_est"].as_u64().unwrap() <= 160);
        assert!(dig["pruned"].as_u64().unwrap() > 0);
        assert_eq!(dig["v"], 1);
        assert!(dig["h"].as_str().unwrap().len() >= 8);
        assert!(dig["e"].as_array().is_some());

        let base_n = rt.world.size();
        let probed = rt
            .call(
                "probe",
                json!({
                    "token_budget": 256,
                    "branches": [
                        {
                            "id": "a",
                            "steps": [{ "tool": "spawn", "args": { "kind": "crystal", "x": 99.0 } }]
                        },
                        {
                            "id": "b",
                            "steps": [{ "tool": "spawn", "args": { "kind": "tower", "x": -99.0 } }]
                        }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(probed["probed"], 2);
        assert_eq!(probed["committed"], false);
        assert_eq!(rt.world.size(), base_n);
        assert!(probed["accounting"]["rollback_us"].as_u64().is_some());
        let ha = probed["branches"][0]["hash"].as_str().unwrap().to_string();
        let hb = probed["branches"][1]["hash"].as_str().unwrap().to_string();
        assert_ne!(ha, hb);

        let committed = rt
            .call(
                "probe",
                json!({
                    "commit": "b",
                    "branches": [
                        {
                            "id": "a",
                            "steps": [{ "tool": "spawn", "args": { "kind": "crystal", "x": 1.0 } }]
                        },
                        {
                            "id": "b",
                            "steps": [{ "tool": "spawn", "args": { "kind": "tower", "x": 2.0 } }]
                        }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(committed["committed"], true);
        assert_eq!(committed["commit"], "b");
        assert_eq!(rt.world.size(), base_n + 1);
        assert!(rt.world.values().any(|e| e.name == "tower"));

        let before = rt.world.size();
        let sealed = rt
            .call(
                "seal",
                json!({
                    "steps": [{ "tool": "spawn", "args": { "kind": "spire", "x": 3.0 } }],
                    "token_budget": 256,
                    "expect_hash": "deadbeef",
                    "on_fail": "rollback"
                }),
            )
            .unwrap();
        assert_eq!(sealed["ok"], false);
        assert_eq!(sealed["rolled_back"], true);
        assert_eq!(rt.world.size(), before);
        assert!(sealed["cost"]["tokens_est"].as_u64().unwrap() > 0);
    }

    #[test]
    fn scripts_patrol_possess_jobs() {
        let mut rt = ToolRuntime::new();
        let id = rt
            .call("spawn", json!({ "kind": "drone", "x": 0.0, "z": 0.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap() as i32;

        let scripts = rt.call("list_scripts", json!({})).unwrap();
        assert!(scripts["scripts"].as_array().unwrap().len() >= 4);
        rt.call(
            "attach_script",
            json!({ "id": id, "name": "spin_y" }),
        )
        .unwrap();
        let yaw0 = rt.world.get(id).unwrap().yaw;
        rt.call("sim_step", json!({ "seconds": 0.1 })).unwrap();
        assert!(rt.world.get(id).unwrap().yaw > yaw0);

        let batch = rt
            .call(
                "script_batch",
                json!({ "ids": [id], "name": "bob" }),
            )
            .unwrap();
        assert_eq!(batch["n"], 1);

        rt.call("rebuild_nav", json!({})).unwrap();
        let patrol = rt
            .call(
                "attach_patrol",
                json!({ "id": id, "ax": 4.0, "az": 0.0, "bx": -4.0, "bz": 0.0, "wait": 0.0 }),
            )
            .unwrap();
        assert_eq!(patrol["ok"], true);
        for _ in 0..30 {
            rt.call("sim_step", json!({ "seconds": 0.05 })).unwrap();
        }
        let e = rt.world.get(id).unwrap();
        assert!(e.x.abs() > 0.2, "patrol should move entity");

        let poss = rt.call("possess", json!({ "id": id })).unwrap();
        assert_eq!(poss["possessed"], id);
        assert_eq!(poss["mode"], "character");

        let job = rt
            .call(
                "schedule_job",
                json!({ "tool": "ping", "delay": 0, "name": "deferred_ping" }),
            )
            .unwrap();
        assert!(job["id"].as_u64().unwrap() >= 1);
        let step = rt.call("sim_step", json!({ "seconds": 1.0 / 60.0 })).unwrap();
        assert_eq!(step["jobs_ran"].as_array().unwrap().len(), 1);

        // #17 tools still work
        rt.call("set_control_mode", json!({ "mode": "fly" })).unwrap();
        let log = rt.call("command_log", json!({ "limit": 8 })).unwrap();
        assert!(log["size"].as_u64().unwrap() >= 1);
    }
    #[test]
    fn houdini_export_feeds_gltf_latch() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "houdini_export",
                json!({
                    "source": "stub://fx",
                    "latch": true,
                    "verify": true,
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "houdini_connect");
        assert_eq!(out["not"], "houdini_dcc_sync_panels");
        assert_eq!(out["feeds"], "gltf_latch");
        assert_eq!(out["latched"], true);
        assert_eq!(out["verified"], true);
        assert_eq!(out["steps"], 1);
        assert!(out["mesh_hash"].as_str().unwrap().len() >= 8);
        assert!(out["world_hash"].as_str().unwrap().len() >= 8);
        assert!(out["gltf_url"].as_str().unwrap().contains("houdini_connect"));
        assert!(out["beats_houdini_unity_fbx"].as_bool().unwrap());
        let seal = rt
            .call(
                "houdini_connect",
                json!({ "op": "seal", "id": "fx", "source": "hip", "mode": "export" }),
            )
            .unwrap();
        assert_eq!(seal["ok"], true);
    }

    #[test]
    fn substance_export_feeds_gltf_latch() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "substance_export",
                json!({
                    "source": "stub://mat",
                    "latch": true,
                    "verify": true,
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "substance_connect");
        assert_eq!(out["not"], "substance_dcc_sync_panels");
        assert_eq!(out["feeds"], "gltf_latch");
        assert_eq!(out["latched"], true);
        assert_eq!(out["verified"], true);
        assert_eq!(out["steps"], 1);
        assert!(out["mesh_hash"].as_str().unwrap().len() >= 8);
        assert!(out["world_hash"].as_str().unwrap().len() >= 8);
        assert!(out["gltf_url"].as_str().unwrap().contains("substance_connect"));
        assert!(out["beats_substance_unity"].as_bool().unwrap());
        let seal = rt
            .call(
                "substance_connect",
                json!({ "op": "seal", "id": "mat", "source": "sbsar", "mode": "export" }),
            )
            .unwrap();
        assert_eq!(seal["ok"], true);
    }

    #[test]
    fn fbx_export_feeds_gltf_latch() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "fbx_export",
                json!({ "source": "stub://hero", "latch": true, "verify": true }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "fbx_connect");
        assert_eq!(out["not"], "unity_ue_fbx_import_docks");
        assert_eq!(out["feeds"], "gltf_latch");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["latched"], true);
        assert_eq!(out["verified"], true);
        assert!(out["mesh_hash"].as_str().unwrap().len() >= 8);
        assert!(out["gltf_url"].as_str().unwrap().contains("fbx_connect"));
        assert!(out["beats_unity_fbx"].as_bool().unwrap());
        let seal = rt
            .call(
                "fbx_connect",
                json!({ "op": "seal", "id": "hero", "source": "fbx", "mode": "export" }),
            )
            .unwrap();
        assert_eq!(seal["ok"], true);
    }

    #[test]
    fn usd_export_feeds_gltf_latch() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "usd_export",
                json!({ "source": "stub://hero", "latch": true, "verify": true }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "usd_connect");
        assert_eq!(out["not"], "unity_ue_usd_import_docks");
        assert_eq!(out["feeds"], "gltf_latch");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["latched"], true);
        assert_eq!(out["verified"], true);
        assert!(out["mesh_hash"].as_str().unwrap().len() >= 8);
        assert!(out["gltf_url"].as_str().unwrap().contains("usd_connect"));
        assert!(out["beats_unity_usd"].as_bool().unwrap());
        let seal = rt
            .call(
                "usd_connect",
                json!({ "op": "seal", "id": "hero", "source": "usd", "mode": "export" }),
            )
            .unwrap();
        assert_eq!(seal["ok"], true);
    }
    #[test]
    fn obj_export_feeds_gltf_latch() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "obj_export",
                json!({ "source": "stub://prop", "latch": true, "verify": true }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "obj_connect");
        assert_eq!(out["not"], "unity_ue_obj_import_docks");
        assert_eq!(out["feeds"], "gltf_latch");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["latched"], true);
        assert_eq!(out["verified"], true);
        assert!(out["mesh_hash"].as_str().unwrap().len() >= 8);
        assert!(out["gltf_url"].as_str().unwrap().contains("obj_connect"));
        assert!(out["beats_unity_obj"].as_bool().unwrap());
        let seal = rt
            .call(
                "obj_connect",
                json!({ "op": "seal", "id": "prop", "source": "obj", "mode": "export" }),
            )
            .unwrap();
        assert_eq!(seal["ok"], true);
    }
    #[test]
    fn quest_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "quest_latch",
                json!({
                    "id": "neon_intro",
                    "objectives": "reach_yard,collect_orb",
                    "state": "active"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "quest_latch");
        assert!(out["quest_hash"].as_str().unwrap().len() >= 8);
    }

    #[test]
    fn collect_latch_overlap_sets_won() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "collect_latch",
                json!({"id": "c1", "tag": "orb", "need": 1}),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 8);
        assert_eq!(out["not"], "unity_trigger_score_ui");
        rt.call(
            "spawn",
            json!({"kind": "monolith", "tag": "player", "x": 4.0, "y": 0.0, "z": 0.0}),
        )
        .unwrap();
        rt.call("sim_step", json!({"seconds": 0.016})).unwrap();
        let won = rt.call("bb_get", json!({"key": "playable.won"})).unwrap();
        assert_eq!(won["value"], true);
    }

    #[test]
    fn life_latch_overlap_sets_lost() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call("life_latch", json!({"id": "p1", "hp": 1, "hurt": "hazard"}))
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 9);
        assert_eq!(out["not"], "health_component_damage_ui");
        rt.call(
            "spawn",
            json!({"kind": "monolith", "tag": "player", "x": 6.0, "y": 0.0, "z": 0.0}),
        )
        .unwrap();
        rt.call("sim_step", json!({"seconds": 0.016})).unwrap();
        let lost = rt.call("bb_get", json!({"key": "playable.lost"})).unwrap();
        assert_eq!(lost["value"], true);
    }

    #[test]
    fn score_latch_reaches_goal() {
        let mut rt = ToolRuntime::new();
        let first = rt
            .call("score_latch", json!({"id": "s1", "goal": 2, "add": 1}))
            .unwrap();
        assert_eq!(first["won"], false);
        assert_eq!(first["steps"], 1);
        let second = rt
            .call("score_latch", json!({"id": "s1", "goal": 2, "add": 1}))
            .unwrap();
        assert_eq!(second["won"], true);
        assert_eq!(second["points"], 2);
        let won = rt.call("bb_get", json!({"key": "playable.won"})).unwrap();
        assert_eq!(won["value"], true);
    }

    #[test]
    fn timer_latch_sim_hits_zero() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("timer_latch", json!({"id": "t1", "secs": 1})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["done"], false);
        rt.call("sim_step", json!({"seconds": 1.0})).unwrap();
        let flag = rt.call("bb_get", json!({"key": "playable.timeup"})).unwrap();
        assert_eq!(flag["value"], true);
    }

    #[test]
    fn publish_latch_packs_world() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call("publish_latch", json!({"id": "pub", "name": "orb_rush"}))
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 8);
        assert_eq!(out["package"]["publishable"], true);
        assert_eq!(out["not"], "build_cook_addressables_upload");
    }

    #[test]
    fn fold_schema_one_shot_playable() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call("fold_schema", json!({ "g": "neon yard" }))
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "fold_latch");
        assert_eq!(out["not"], "mcp_tool_catalog");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["schema_tokens"], 25);
        assert_eq!(out["template_only"], true);
        assert!(out.get("playable").is_none());
        assert!(out["world_hash"].as_str().unwrap().len() >= 8);
        assert!(out["entity_count"].as_u64().unwrap() > 0);
        assert!(rt.call("fold_schema", json!({ "g": "  " })).is_err());
    }

    #[test]
    fn loop_latch_one_shot_playable() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "loop_latch",
                json!({ "v": "move", "w": "orb", "f": "void" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "loop_latch");
        assert_eq!(out["not"], "editor_gamemode_loop");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["schema_tokens"], 9);
        assert!(out.get("playable").is_none());
        assert_eq!(out["won"], true);
        assert_eq!(out["loop_hash"].as_str().unwrap().len(), 8);
        let won = rt
            .call("check_goal", json!({ "radius": 2.5 }))
            .unwrap();
        assert_eq!(won["won"], true);
        assert!(rt
            .call("loop_latch", json!({ "v": "fly", "w": "orb", "f": "void" }))
            .is_err());
    }

    #[test]
    fn respawn_latch_then_out_of_lives() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("respawn_latch", json!({"id": "r1", "lives": 1})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["spawned"], true);
        rt.call("despawn", json!({"tag": "player"})).unwrap();
        rt.call("sim_step", json!({"seconds": 0.016})).unwrap();
        rt.call("despawn", json!({"tag": "player"})).unwrap();
        rt.call("sim_step", json!({"seconds": 0.016})).unwrap();
        let lost = rt.call("bb_get", json!({"key": "playable.lost"})).unwrap();
        assert_eq!(lost["value"], true);
    }

    #[test]
    fn arena_latch_out_of_bounds() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("arena_latch", json!({"id": "a1", "radius": 12})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        rt.call("spawn", json!({"kind": "monolith", "tag": "player", "x": 20.0})).unwrap();
        rt.call("sim_step", json!({"seconds": 0.016})).unwrap();
        let lost = rt.call("bb_get", json!({"key": "playable.lost"})).unwrap();
        assert_eq!(lost["value"], true);
    }

    #[test]
    fn checkpoint_latch_places_player() {
        let mut rt = ToolRuntime::new();
        rt.call("spawn", json!({"kind": "monolith", "tag": "player", "x": 9.0, "z": 9.0})).unwrap();
        let out = rt
            .call("checkpoint_latch", json!({"id": "k1", "x": 0, "z": 4}))
            .unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["z"], 4);
        assert_eq!(out["spawned"], false);
        assert_eq!(out["not"], "checkpoint_prefab_trigger_restore");
    }


    #[test]
    fn see_act_drops_the_observe_round() {
        use crate::probe::estimate_tokens;
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "observe act" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "see_act");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let act = rt.call("see_act", json!({ "a": "go" })).unwrap();
        assert_eq!(act.as_object().unwrap().len(), 2);
        assert_eq!(act["w"], 1);
        assert_eq!(act["h"].as_str().unwrap().len(), 8);
        let digest = rt
            .call("observe", json!({ "digest": true, "limit": 16 }))
            .unwrap();
        assert!(
            estimate_tokens(&act) * 2 < estimate_tokens(&digest),
            "reply should be under half the digest"
        );
        assert!(rt.call("see_act", json!({ "a": "wait" })).is_err());
    }

    #[test]
    fn plan_act_runs_first_act_and_tips() {
        use crate::probe::estimate_tokens;
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "plan act neon yard" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "plan_act");

        let tip = rt.call("plan_act", json!({ "g": "neon yard" })).unwrap();
        assert_eq!(tip["a"], "load_scene");
        assert_eq!(tip["ok"], 1);
        assert_eq!(tip.as_object().unwrap().len(), 2);
        assert!(estimate_tokens(&tip) <= 12);
        assert_eq!(rt.world.scene, "neon_yard");
    }

    #[test]
    fn ship_act_card_is_scene_and_count() {
        use crate::probe::estimate_tokens;
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "ship act" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "ship_act");

        let card = rt.call("ship_act", json!({ "g": "aaa" })).unwrap();
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["s"], "demo");
        assert!(card["n"].as_u64().unwrap() > 0);
        assert!(estimate_tokens(&card) <= 10);
        assert_eq!(rt.world.scene, "agent_demo");
        let digest = rt
            .call("observe", json!({ "digest": true, "limit": 16 }))
            .unwrap();
        assert!(estimate_tokens(&card) * 2 < estimate_tokens(&digest));
    }

    #[test]
    fn build_round_composes_plays_and_cards() {
        use crate::probe::estimate_tokens;
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "build round" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "build_round");

        let card = rt.call("build_round", json!({ "g": "yard" })).unwrap();
        assert_eq!(card["s"], "yard");
        assert_eq!(card["n"], 12);
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert!(estimate_tokens(&card) <= 12);
        assert!(rt.elapsed > 0.0);
        let digest = rt
            .call("observe", json!({ "digest": true, "limit": 16 }))
            .unwrap();
        assert!(estimate_tokens(&card) * 2 < estimate_tokens(&digest));
    }

    #[test]
    fn reach_latch_reach_point_win() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call("reach_latch", json!({"id": "m1", "x": 4, "z": 0, "r": 2}))
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "reach_latch");
        assert_eq!(out["not"], "goal_prefab_trigger_hud");
        assert_eq!(out["steps"], 1);
        assert!(rt.call("reach_latch", json!({"id": "", "x": 4, "z": 0, "r": 2})).is_err());
    }
    #[test]
    fn key_latch_opens_gate() {
        let mut rt = ToolRuntime::new();
        rt.call("spawn", json!({"kind": "monolith", "tag": "door", "x": 2.0})).unwrap();
        let out = rt.call("key_latch", json!({"id": "k1", "gate": "door"})).unwrap();
        assert_eq!(out["opened"], 1);
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 7);
        assert_eq!(out["not"], "lock_prefab_key_item_script");
        assert!(rt.call("key_latch", json!({"id": "k1", "gate": "door"})).is_err());
    }

    #[test]
    fn switch_latch_flips_prop() {
        let mut rt = ToolRuntime::new();
        rt.call("spawn", json!({"kind": "monolith", "tag": "lamp", "y": 0.0})).unwrap();
        let up = rt.call("switch_latch", json!({"id": "sw", "tag": "lamp"})).unwrap();
        assert_eq!(up["on"], true);
        assert_eq!(up["y"].as_f64(), Some(3.0));
        assert_eq!(up["schema_tokens"], 6);
        let down = rt.call("switch_latch", json!({"id": "sw", "tag": "lamp"})).unwrap();
        assert_eq!(down["on"], false);
    }

    #[test]
    fn hold_latch_stay_wins() {
        let mut rt = ToolRuntime::new();
        rt.call("spawn", json!({"kind": "monolith", "tag": "player"})).unwrap();
        let out = rt.call("hold_latch", json!({"id": "h1", "r": 4, "secs": 1})).unwrap();
        assert_eq!(out["steps"], 1);
        rt.call("sim_step", json!({"seconds": 0.4})).unwrap();
        let early = rt.call("bb_get", json!({"key": "playable.won"})).unwrap();
        assert!(early["value"].is_null());
        rt.call("sim_step", json!({"seconds": 0.7})).unwrap();
        let won = rt.call("bb_get", json!({"key": "playable.won"})).unwrap();
        assert_eq!(won["value"], true);
    }

    #[test]
    fn swap_latch_exchanges_places() {
        let mut rt = ToolRuntime::new();
        let decoy = rt
            .call("spawn", json!({"kind": "monolith", "tag": "decoy", "x": 8.0, "z": 1.0}))
            .unwrap();
        let player = rt
            .call("spawn", json!({"kind": "orb", "tag": "player", "x": 0.0, "z": 3.0}))
            .unwrap();
        let out = rt.call("swap_latch", json!({"id": "s1", "tag": "decoy"})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 7);
        assert_eq!(out["decoy_id"], decoy["id"]);
        let seen_d = rt.call("inspect_entity", json!({"id": decoy["id"]})).unwrap();
        let seen_p = rt.call("inspect_entity", json!({"id": player["id"]})).unwrap();
        assert_eq!(seen_d["position"]["x"].as_f64(), Some(0.0));
        assert_eq!(seen_d["position"]["z"].as_f64(), Some(3.0));
        assert_eq!(seen_p["position"]["x"].as_f64(), Some(8.0));
        assert_eq!(seen_p["position"]["z"].as_f64(), Some(1.0));
    }

    #[test]
    fn stamina_latch_blocks_when_empty() {
        let mut rt = ToolRuntime::new();
        let player = rt
            .call("spawn", json!({"kind": "orb", "tag": "player"}))
            .unwrap();
        rt.call("set_control_mode", json!({"mode": "character"})).unwrap();
        let out = rt.call("stamina_latch", json!({"id": "st", "n": 3})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 5);
        rt.call("stamina_latch", json!({"id": "st", "n": 1})).unwrap();
        rt.call("inject_key", json!({"code": "KeyW", "down": true})).unwrap();
        rt.call("sim_step", json!({"seconds": 0.4})).unwrap();
        rt.call("sim_step", json!({"seconds": 0.6})).unwrap();
        let spent = rt.call("inspect_entity", json!({"id": player["id"]})).unwrap();
        let far = xz(&spent);
        assert!(far > 7.0, "moved {far}");
        rt.call("sim_step", json!({"seconds": 0.5})).unwrap();
        let held = rt.call("inspect_entity", json!({"id": player["id"]})).unwrap();
        assert!((xz(&held) - far).abs() < 0.05, "blocked");
        rt.call("inject_key", json!({"code": "KeyW", "down": false})).unwrap();
        rt.call("sim_step", json!({"seconds": 0.4})).unwrap();
        rt.call("inject_key", json!({"code": "KeyW", "down": true})).unwrap();
        rt.call("sim_step", json!({"seconds": 0.4})).unwrap();
        let again = rt.call("inspect_entity", json!({"id": player["id"]})).unwrap();
        assert!(xz(&again) > far + 2.0, "resumed {}", xz(&again));
    }

    fn xz(v: &serde_json::Value) -> f64 {
        let x = v["position"]["x"].as_f64().unwrap_or(0.0);
        let z = v["position"]["z"].as_f64().unwrap_or(0.0);
        (x * x + z * z).sqrt()
    }

    #[test]
    fn grow_latch_ripens() {
        let mut rt = ToolRuntime::new();
        let crop = rt
            .call("spawn", json!({"kind": "monolith", "tag": "crop", "scale": 1.0}))
            .unwrap();
        let out = rt.call("grow_latch", json!({"id": "g1", "tag": "crop"})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["ripe"], false);
        rt.call("sim_step", json!({"seconds": 0.4})).unwrap();
        let mid = rt.call("inspect_entity", json!({"id": crop["id"]})).unwrap();
        let mid_s = mid["scale"].as_f64().unwrap();
        assert!(mid_s > 1.2 && mid_s < 2.0, "growing {mid_s}");
        rt.call("sim_step", json!({"seconds": 0.7})).unwrap();
        let ripe = rt.call("inspect_entity", json!({"id": crop["id"]})).unwrap();
        assert_eq!(ripe["scale"].as_f64(), Some(2.0));
        assert!(ripe["tags"].as_array().unwrap().iter().any(|t| t == "ripe"));
        let bb = rt.call("bb_get", json!({"key": "playable.ripe"})).unwrap();
        assert_eq!(bb["value"], true);
        rt.call("sim_step", json!({"seconds": 1.0})).unwrap();
        let held = rt.call("inspect_entity", json!({"id": crop["id"]})).unwrap();
        assert_eq!(held["scale"].as_f64(), Some(2.0));
    }

    #[test]
    fn hook_latch_pulls_player() {
        let mut rt = ToolRuntime::new();
        let player = rt
            .call("spawn", json!({"kind": "orb", "tag": "player"}))
            .unwrap();
        let out = rt.call("hook_latch", json!({"id": "h1", "x": 6, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["hooked"], false);
        rt.call("sim_step", json!({"seconds": 0.5})).unwrap();
        let mid = rt.call("inspect_entity", json!({"id": player["id"]})).unwrap();
        assert_eq!(mid["position"]["x"].as_f64(), Some(4.0));
        rt.call("sim_step", json!({"seconds": 0.3})).unwrap();
        let end = rt.call("inspect_entity", json!({"id": player["id"]})).unwrap();
        assert_eq!(end["position"]["x"].as_f64(), Some(6.0));
        assert_eq!(end["position"]["z"].as_f64(), Some(0.0));
        let bb = rt.call("bb_get", json!({"key": "playable.hooked"})).unwrap();
        assert_eq!(bb["value"], true);
        rt.call("sim_step", json!({"seconds": 1.0})).unwrap();
        let held = rt.call("inspect_entity", json!({"id": player["id"]})).unwrap();
        assert_eq!(held["position"]["x"].as_f64(), Some(6.0));
    }

    #[test]
    fn mine_latch_pulls_ore() {
        let mut rt = ToolRuntime::new();
        let ore = rt.call("spawn", json!({"kind": "monolith", "tag": "ore", "x": 1.0})).unwrap();
        let out = rt.call("mine_latch", json!({"id": "m", "tag": "ore"})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["ore_id"], ore["id"]);
        let gone = rt.call("inspect_entity", json!({"id": ore["id"]})).unwrap();
        assert_eq!(gone["ok"], false);
        let bb = rt.call("bb_get", json!({"key": "playable.mined"})).unwrap();
        assert_eq!(bb["value"], "ore");
    }

    #[test]
    fn ride_latch_mounts_and_steps_off() {
        let mut rt = ToolRuntime::new();
        let horse = rt
            .call("spawn", json!({"kind": "monolith", "tag": "horse", "x": 4.0}))
            .unwrap();
        let player = rt.call("spawn", json!({"kind": "orb", "tag": "player"})).unwrap();
        let on = rt.call("ride_latch", json!({"id": "r1", "tag": "horse"})).unwrap();
        assert_eq!(on["steps"], 1);
        assert_eq!(on["schema_tokens"], 7);
        assert_eq!(on["mounted"], true);
        rt.call("set_transform", json!({"id": horse["id"], "x": 7.0})).unwrap();
        rt.call("sim_step", json!({"seconds": 0.1})).unwrap();
        let seat = rt.call("inspect_entity", json!({"id": player["id"]})).unwrap();
        assert_eq!(seat["position"]["x"].as_f64(), Some(7.0));
        assert_eq!(seat["position"]["y"].as_f64(), Some(1.0));
        let off = rt.call("ride_latch", json!({"id": "r1", "tag": "horse"})).unwrap();
        assert_eq!(off["mounted"], false);
        let ground = rt.call("inspect_entity", json!({"id": player["id"]})).unwrap();
        assert_eq!(ground["position"]["x"].as_f64(), Some(8.5));
        assert_eq!(ground["position"]["y"].as_f64(), Some(0.0));
        rt.call("sim_step", json!({"seconds": 0.2})).unwrap();
        let stayed = rt.call("inspect_entity", json!({"id": player["id"]})).unwrap();
        assert_eq!(stayed["position"]["x"].as_f64(), Some(8.5));
        let bb = rt.call("bb_get", json!({"key": "playable.mounted"})).unwrap();
        assert_eq!(bb["value"], false);
    }

    #[test]
    fn toss_latch_lands_on_point() {
        let mut rt = ToolRuntime::new();
        let rock = rt
            .call("spawn", json!({"kind": "orb", "tag": "toss"}))
            .unwrap();
        let out = rt.call("toss_latch", json!({"id": "t", "x": 8, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["tossed"], false);
        assert_eq!(out["prop_id"], rock["id"]);
        rt.call("sim_step", json!({"seconds": 0.5})).unwrap();
        let mid = rt.call("inspect_entity", json!({"id": rock["id"]})).unwrap();
        assert_eq!(mid["position"]["x"].as_f64(), Some(4.0));
        rt.call("sim_step", json!({"seconds": 0.6})).unwrap();
        let end = rt.call("inspect_entity", json!({"id": rock["id"]})).unwrap();
        assert_eq!(end["position"]["x"].as_f64(), Some(8.0));
        assert_eq!(end["position"]["z"].as_f64(), Some(0.0));
        let bb = rt.call("bb_get", json!({"key": "playable.tossed"})).unwrap();
        assert_eq!(bb["value"], true);
        rt.call("sim_step", json!({"seconds": 1.0})).unwrap();
        let held = rt.call("inspect_entity", json!({"id": rock["id"]})).unwrap();
        assert_eq!(held["position"]["x"].as_f64(), Some(8.0));
    }

    #[test]
    fn dig_latch_opens_hole() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("dig_latch", json!({"id": "d", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let seen = rt.call("inspect_entity", json!({"id": out["hole_id"]})).unwrap();
        assert_eq!(seen["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(seen["position"]["y"].as_f64(), Some(-1.0));
        assert_eq!(seen["position"]["z"].as_f64(), Some(0.0));
        assert!(seen["tags"].as_array().unwrap().iter().any(|t| t == "hole"));
        let bb = rt.call("bb_get", json!({"key": "playable.dug"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn make_latch_crafts_ax() {
        let mut rt = ToolRuntime::new();
        let ore = rt.call("spawn", json!({"kind": "monolith", "tag": "ore"})).unwrap();
        let out = rt.call("make_latch", json!({"id": "c", "recipe": "ax"})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["spent"], ore["id"]);
        let gone = rt.call("inspect_entity", json!({"id": ore["id"]})).unwrap();
        assert_eq!(gone["ok"], false);
        let ax = rt.call("inspect_entity", json!({"id": out["item_id"]})).unwrap();
        assert!(ax["tags"].as_array().unwrap().iter().any(|t| t == "ax"));
        let bb = rt.call("bb_get", json!({"key": "playable.crafted"})).unwrap();
        assert_eq!(bb["value"], "ax");
    }

    #[test]
    fn lockpick_latch_opens_when_near() {
        let mut rt = ToolRuntime::new();
        let lock = rt.call("spawn", json!({"kind": "monolith", "tag": "lock"})).unwrap();
        let player = rt.call("spawn", json!({"kind": "orb", "tag": "player"})).unwrap();
        let out = rt.call("lockpick_latch", json!({"id": "k", "n": 2})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 4);
        assert_eq!(out["open"], false);
        rt.call("sim_step", json!({"seconds": 0.5})).unwrap();
        let mid = rt.call("inspect_entity", json!({"id": lock["id"]})).unwrap();
        assert!(!mid["tags"].as_array().unwrap().iter().any(|t| t == "open"));
        rt.call("set_transform", json!({"id": player["id"], "x": 8.0})).unwrap();
        rt.call("sim_step", json!({"seconds": 1.0})).unwrap();
        let away = rt.call("inspect_entity", json!({"id": lock["id"]})).unwrap();
        assert!(!away["tags"].as_array().unwrap().iter().any(|t| t == "open"));
        rt.call("set_transform", json!({"id": player["id"], "x": 0.0})).unwrap();
        rt.call("sim_step", json!({"seconds": 1.6})).unwrap();
        let open = rt.call("inspect_entity", json!({"id": lock["id"]})).unwrap();
        assert!(open["tags"].as_array().unwrap().iter().any(|t| t == "open"));
        let bb = rt.call("bb_get", json!({"key": "playable.unlocked"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn fish_latch_resets_when_you_leave() {
        let mut rt = ToolRuntime::new();
        let water = rt.call("spawn", json!({"kind": "orb", "tag": "water"})).unwrap();
        let player = rt.call("spawn", json!({"kind": "monolith", "tag": "player"})).unwrap();
        let out = rt.call("fish_latch", json!({"id": "f", "n": 2})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 4);
        assert_eq!(out["caught"], false);
        rt.call("sim_step", json!({"seconds": 0.5})).unwrap();
        rt.call("set_transform", json!({"id": player["id"], "x": 8.0})).unwrap();
        rt.call("sim_step", json!({"seconds": 0.5})).unwrap();
        rt.call("set_transform", json!({"id": player["id"], "x": 0.0})).unwrap();
        rt.call("sim_step", json!({"seconds": 0.5})).unwrap();
        let early = rt.call("inspect_entity", json!({"id": water["id"]})).unwrap();
        assert!(!early["tags"].as_array().unwrap().iter().any(|t| t == "caught"));
        rt.call("sim_step", json!({"seconds": 1.6})).unwrap();
        let caught = rt.call("inspect_entity", json!({"id": water["id"]})).unwrap();
        assert!(caught["tags"].as_array().unwrap().iter().any(|t| t == "caught"));
        let bb = rt.call("bb_get", json!({"key": "playable.caught"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn chop_latch_fells_tree() {
        let mut rt = ToolRuntime::new();
        let tree = rt
            .call("spawn", json!({"kind": "monolith", "tag": "tree", "x": 4.0, "y": 2.0, "z": 1.0}))
            .unwrap();
        let out = rt.call("chop_latch", json!({"id": "k", "tag": "tree"})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["tree_id"], tree["id"]);
        let gone = rt.call("inspect_entity", json!({"id": tree["id"]})).unwrap();
        assert_eq!(gone["ok"], false);
        let stump = rt.call("inspect_entity", json!({"id": out["stump_id"]})).unwrap();
        assert_eq!(stump["position"]["x"].as_f64(), Some(4.0));
        assert_eq!(stump["position"]["y"].as_f64(), Some(0.0));
        assert_eq!(stump["position"]["z"].as_f64(), Some(1.0));
        assert!(stump["tags"].as_array().unwrap().iter().any(|t| t == "stump"));
        let bb = rt.call("bb_get", json!({"key": "playable.chopped"})).unwrap();
        assert_eq!(bb["value"], "tree");
    }

    #[test]
    fn water_latch_fills() {
        let mut rt = ToolRuntime::new();
        let source = rt.call("spawn", json!({"kind": "orb", "tag": "water"})).unwrap();
        let out = rt.call("water_latch", json!({"id": "w"})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 3);
        assert_eq!(out["source_id"], source["id"]);
        assert_eq!(out["filled"], true);
        let bb = rt.call("bb_get", json!({"key": "playable.filled"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn sleep_latch_rests() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("sleep_latch", json!({"n": 1})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 2);
        assert_eq!(out["rested"], false);
        rt.call("sim_step", json!({"seconds": 0.4})).unwrap();
        let mid = rt.call("bb_get", json!({"key": "playable.rested"})).unwrap();
        assert!(mid["value"].is_null());
        rt.call("sim_step", json!({"seconds": 0.7})).unwrap();
        let bb = rt.call("bb_get", json!({"key": "playable.rested"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn wall_latch_places_wall() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("wall_latch", json!({"id": "b", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let seen = rt.call("inspect_entity", json!({"id": out["wall_id"]})).unwrap();
        assert_eq!(seen["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(seen["position"]["y"].as_f64(), Some(1.0));
        assert_eq!(seen["position"]["z"].as_f64(), Some(0.0));
        assert!(seen["tags"].as_array().unwrap().iter().any(|t| t == "wall"));
        let bb = rt.call("bb_get", json!({"key": "playable.built"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn repair_latch_restores_scale() {
        let mut rt = ToolRuntime::new();
        let wall = rt
            .call("spawn", json!({"kind": "monolith", "tag": "wall", "scale": 0.4}))
            .unwrap();
        let out = rt.call("repair_latch", json!({"id": "r", "tag": "wall"})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["target_id"], wall["id"]);
        let seen = rt.call("inspect_entity", json!({"id": wall["id"]})).unwrap();
        assert_eq!(seen["scale"].as_f64(), Some(1.0));
        assert!(seen["tags"].as_array().unwrap().iter().any(|t| t == "repaired"));
        let bb = rt.call("bb_get", json!({"key": "playable.repaired"})).unwrap();
        assert_eq!(bb["value"], "wall");
    }

    #[test]
    fn barter_latch_swaps_items() {
        let mut rt = ToolRuntime::new();
        let item = rt
            .call("spawn", json!({"kind": "orb", "tag": "a", "x": 3.0, "z": 2.0}))
            .unwrap();
        let out = rt
            .call("barter_latch", json!({"id": "t", "give": "a", "take": "b"}))
            .unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 8);
        assert_eq!(out["spent"], item["id"]);
        let gone = rt.call("inspect_entity", json!({"id": item["id"]})).unwrap();
        assert_eq!(gone["ok"], false);
        let got = rt.call("inspect_entity", json!({"id": out["got"]})).unwrap();
        assert_eq!(got["position"]["x"].as_f64(), Some(3.0));
        assert_eq!(got["position"]["z"].as_f64(), Some(2.0));
        assert!(got["tags"].as_array().unwrap().iter().any(|t| t == "b"));
        let bb = rt.call("bb_get", json!({"key": "playable.traded"})).unwrap();
        assert_eq!(bb["value"]["give"], "a");
        assert_eq!(bb["value"]["take"], "b");
    }

    #[test]
    fn fence_latch_places_posts() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("fence_latch", json!({"id": "f", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let a = rt.call("inspect_entity", json!({"id": out["post_a"]})).unwrap();
        let b = rt.call("inspect_entity", json!({"id": out["post_b"]})).unwrap();
        assert_eq!(a["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(b["position"]["x"].as_f64(), Some(4.0));
        assert_eq!(a["position"]["y"].as_f64(), Some(0.5));
        assert!(a["tags"].as_array().unwrap().iter().any(|t| t == "fence"));
        let bb = rt.call("bb_get", json!({"key": "playable.fenced"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn bridge_latch_places_span() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("bridge_latch", json!({"id": "b", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["span"].as_f64(), Some(4.0));
        let a = rt.call("inspect_entity", json!({"id": out["end_a"]})).unwrap();
        let b = rt.call("inspect_entity", json!({"id": out["end_b"]})).unwrap();
        assert_eq!(a["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(b["position"]["x"].as_f64(), Some(6.0));
        assert_eq!(a["position"]["y"].as_f64(), Some(0.5));
        assert!(a["tags"].as_array().unwrap().iter().any(|t| t == "bridge"));
        let bb = rt.call("bb_get", json!({"key": "playable.bridged"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn door_latch_places_then_opens() {
        let mut rt = ToolRuntime::new();
        let placed = rt.call("door_latch", json!({"id": "g", "x": 2, "z": 0})).unwrap();
        assert_eq!(placed["opened"], false);
        assert_eq!(placed["schema_tokens"], 6);
        let shut = rt.call("inspect_entity", json!({"id": placed["entity"]})).unwrap();
        assert_eq!(shut["position"]["y"].as_f64(), Some(1.0));
        assert!(shut["tags"].as_array().unwrap().iter().any(|t| t == "gate"));
        let opened = rt.call("door_latch", json!({"id": "g", "x": 2, "z": 0})).unwrap();
        assert_eq!(opened["opened"], true);
        let open = rt.call("inspect_entity", json!({"id": opened["entity"]})).unwrap();
        assert_eq!(open["position"]["y"].as_f64(), Some(0.0));
        assert!(open["tags"].as_array().unwrap().iter().any(|t| t == "open"));
        assert!(rt.call("door_latch", json!({"id": "g", "x": 2, "z": 0})).is_err());
        let gated = rt.call("bb_get", json!({"key": "playable.gated"})).unwrap();
        let flag = rt.call("bb_get", json!({"key": "playable.opened"})).unwrap();
        assert_eq!(gated["value"], true);
        assert_eq!(flag["value"], true);
    }

    #[test]
    fn ladder_latch_places_climb() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("ladder_latch", json!({"id": "l", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let base = rt.call("inspect_entity", json!({"id": out["base"]})).unwrap();
        let top = rt.call("inspect_entity", json!({"id": out["top"]})).unwrap();
        assert_eq!(base["position"]["y"].as_f64(), Some(0.0));
        assert_eq!(top["position"]["y"].as_f64(), Some(3.0));
        assert_eq!(base["position"]["x"].as_f64(), Some(2.0));
        assert!(base["tags"].as_array().unwrap().iter().any(|t| t == "ladder"));
        let bb = rt.call("bb_get", json!({"key": "playable.laddered"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn ramp_latch_places_slope() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("ramp_latch", json!({"id": "r", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["rise"].as_f64(), Some(1.0));
        let foot = rt.call("inspect_entity", json!({"id": out["foot"]})).unwrap();
        let head = rt.call("inspect_entity", json!({"id": out["head"]})).unwrap();
        assert_eq!(foot["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(foot["position"]["y"].as_f64(), Some(0.0));
        assert_eq!(head["position"]["x"].as_f64(), Some(4.0));
        assert_eq!(head["position"]["y"].as_f64(), Some(1.0));
        assert!(foot["tags"].as_array().unwrap().iter().any(|t| t == "ramp"));
        let bb = rt.call("bb_get", json!({"key": "playable.ramped"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn roof_latch_places_slab() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("roof_latch", json!({"id": "o", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let corners = out["corners"].as_array().unwrap();
        assert_eq!(corners.len(), 4);
        let first = rt.call("inspect_entity", json!({"id": corners[0]})).unwrap();
        let last = rt.call("inspect_entity", json!({"id": corners[3]})).unwrap();
        assert_eq!(first["position"]["y"].as_f64(), Some(3.0));
        assert_eq!(first["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(last["position"]["x"].as_f64(), Some(4.0));
        assert_eq!(last["position"]["z"].as_f64(), Some(2.0));
        assert!(first["tags"].as_array().unwrap().iter().any(|t| t == "roof"));
        let bb = rt.call("bb_get", json!({"key": "playable.roofed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn pillar_latch_places_column() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("pillar_latch", json!({"id": "p", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let base = rt.call("inspect_entity", json!({"id": out["base"]})).unwrap();
        let cap = rt.call("inspect_entity", json!({"id": out["cap"]})).unwrap();
        assert_eq!(base["position"]["y"].as_f64(), Some(0.0));
        assert_eq!(cap["position"]["y"].as_f64(), Some(4.0));
        assert_eq!(base["position"]["x"].as_f64(), Some(2.0));
        assert!(base["tags"].as_array().unwrap().iter().any(|t| t == "pillar"));
        let bb = rt.call("bb_get", json!({"key": "playable.pillared"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn floor_latch_places_tile() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("floor_latch", json!({"id": "f", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["span"].as_f64(), Some(1.0));
        let corners = out["corners"].as_array().unwrap();
        assert_eq!(corners.len(), 4);
        let first = rt.call("inspect_entity", json!({"id": corners[0]})).unwrap();
        let last = rt.call("inspect_entity", json!({"id": corners[3]})).unwrap();
        assert_eq!(first["position"]["y"].as_f64(), Some(0.0));
        assert_eq!(first["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(last["position"]["x"].as_f64(), Some(3.0));
        assert_eq!(last["position"]["z"].as_f64(), Some(1.0));
        assert!(first["tags"].as_array().unwrap().iter().any(|t| t == "floor"));
        let bb = rt.call("bb_get", json!({"key": "playable.floored"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn rail_latch_places_handrail() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("rail_latch", json!({"id": "a", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let a = rt.call("inspect_entity", json!({"id": out["end_a"]})).unwrap();
        let b = rt.call("inspect_entity", json!({"id": out["end_b"]})).unwrap();
        assert_eq!(a["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(a["position"]["y"].as_f64(), Some(1.5));
        assert_eq!(b["position"]["x"].as_f64(), Some(4.0));
        assert_eq!(b["position"]["y"].as_f64(), Some(1.5));
        assert!(a["tags"].as_array().unwrap().iter().any(|t| t == "rail"));
        let bb = rt.call("bb_get", json!({"key": "playable.railed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn bench_latch_places_seat() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("bench_latch", json!({"id": "s", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let seat = rt.call("inspect_entity", json!({"id": out["seat"]})).unwrap();
        let back = rt.call("inspect_entity", json!({"id": out["back"]})).unwrap();
        assert_eq!(seat["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(back["position"]["y"].as_f64(), Some(1.0));
        assert_eq!(seat["position"]["x"].as_f64(), Some(2.0));
        assert!(seat["tags"].as_array().unwrap().iter().any(|t| t == "bench"));
        let bb = rt.call("bb_get", json!({"key": "playable.seated"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn crate_latch_places_box() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("crate_latch", json!({"id": "c", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let box_e = rt.call("inspect_entity", json!({"id": out["crate"]})).unwrap();
        assert_eq!(box_e["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(box_e["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(box_e["position"]["z"].as_f64(), Some(0.0));
        assert_eq!(box_e["scale"].as_f64(), Some(1.0));
        assert!(box_e["tags"].as_array().unwrap().iter().any(|t| t == "crate"));
        let bb = rt.call("bb_get", json!({"key": "playable.crated"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn lamp_latch_places_light() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("lamp_latch", json!({"id": "m", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let post = rt.call("inspect_entity", json!({"id": out["post"]})).unwrap();
        let head = rt.call("inspect_entity", json!({"id": out["head"]})).unwrap();
        assert_eq!(post["position"]["y"].as_f64(), Some(0.0));
        assert_eq!(head["position"]["y"].as_f64(), Some(2.5));
        assert_eq!(post["position"]["x"].as_f64(), Some(2.0));
        assert!(post["tags"].as_array().unwrap().iter().any(|t| t == "lamp"));
        let bb = rt.call("bb_get", json!({"key": "playable.lit"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn chest_latch_places_store() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("chest_latch", json!({"id": "h", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let base = rt.call("inspect_entity", json!({"id": out["base"]})).unwrap();
        let lid = rt.call("inspect_entity", json!({"id": out["lid"]})).unwrap();
        assert_eq!(base["position"]["y"].as_f64(), Some(0.25));
        assert_eq!(lid["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(base["position"]["x"].as_f64(), Some(2.0));
        assert!(base["tags"].as_array().unwrap().iter().any(|t| t == "chest"));
        let bb = rt.call("bb_get", json!({"key": "playable.stored"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn shelf_latch_places_board() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("shelf_latch", json!({"id": "e", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let a = rt.call("inspect_entity", json!({"id": out["end_a"]})).unwrap();
        let b = rt.call("inspect_entity", json!({"id": out["end_b"]})).unwrap();
        assert_eq!(a["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(a["position"]["y"].as_f64(), Some(1.25));
        assert_eq!(b["position"]["x"].as_f64(), Some(3.0));
        assert_eq!(b["position"]["y"].as_f64(), Some(1.25));
        assert!(a["tags"].as_array().unwrap().iter().any(|t| t == "shelf"));
        let bb = rt.call("bb_get", json!({"key": "playable.shelved"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn sign_latch_places_board() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("sign_latch", json!({"id": "n", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let post = rt.call("inspect_entity", json!({"id": out["post"]})).unwrap();
        let board = rt.call("inspect_entity", json!({"id": out["board"]})).unwrap();
        assert_eq!(post["position"]["y"].as_f64(), Some(0.0));
        assert_eq!(board["position"]["y"].as_f64(), Some(2.0));
        assert_eq!(post["position"]["x"].as_f64(), Some(2.0));
        assert!(post["tags"].as_array().unwrap().iter().any(|t| t == "sign"));
        let bb = rt.call("bb_get", json!({"key": "playable.signed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn table_latch_places_top() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("table_latch", json!({"id": "t", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let corners = out["corners"].as_array().unwrap();
        assert_eq!(corners.len(), 4);
        let first = rt.call("inspect_entity", json!({"id": corners[0]})).unwrap();
        let last = rt.call("inspect_entity", json!({"id": corners[3]})).unwrap();
        assert_eq!(first["position"]["y"].as_f64(), Some(0.75));
        assert_eq!(first["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(last["position"]["x"].as_f64(), Some(3.0));
        assert_eq!(last["position"]["z"].as_f64(), Some(1.0));
        assert!(first["tags"].as_array().unwrap().iter().any(|t| t == "table"));
        let bb = rt.call("bb_get", json!({"key": "playable.tabled"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn chair_latch_places_seat() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("chair_latch", json!({"id": "i", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let seat = rt.call("inspect_entity", json!({"id": out["seat"]})).unwrap();
        let back = rt.call("inspect_entity", json!({"id": out["back"]})).unwrap();
        assert_eq!(seat["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(seat["position"]["z"].as_f64(), Some(0.0));
        assert_eq!(back["position"]["y"].as_f64(), Some(1.0));
        assert_eq!(back["position"]["z"].as_f64(), Some(0.5));
        assert!(seat["tags"].as_array().unwrap().iter().any(|t| t == "chair"));
        let bb = rt.call("bb_get", json!({"key": "playable.chaired"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn bed_latch_places_mattress() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("bed_latch", json!({"id": "d", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let head = rt.call("inspect_entity", json!({"id": out["head"]})).unwrap();
        let foot = rt.call("inspect_entity", json!({"id": out["foot"]})).unwrap();
        assert_eq!(head["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(head["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(foot["position"]["x"].as_f64(), Some(4.0));
        assert_eq!(foot["position"]["y"].as_f64(), Some(0.25));
        assert!(head["tags"].as_array().unwrap().iter().any(|t| t == "bed"));
        let bb = rt.call("bb_get", json!({"key": "playable.bedded"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn desk_latch_places_surface() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("desk_latch", json!({"id": "k", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["span"].as_f64(), Some(2.0));
        let a = rt.call("inspect_entity", json!({"id": out["end_a"]})).unwrap();
        let b = rt.call("inspect_entity", json!({"id": out["end_b"]})).unwrap();
        assert_eq!(a["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(a["position"]["y"].as_f64(), Some(0.75));
        assert_eq!(b["position"]["x"].as_f64(), Some(4.0));
        assert_eq!(b["position"]["y"].as_f64(), Some(0.75));
        assert!(a["tags"].as_array().unwrap().iter().any(|t| t == "desk"));
        let bb = rt.call("bb_get", json!({"key": "playable.desked"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn couch_latch_places_seats() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("couch_latch", json!({"id": "u", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let a = rt.call("inspect_entity", json!({"id": out["seat_a"]})).unwrap();
        let b = rt.call("inspect_entity", json!({"id": out["seat_b"]})).unwrap();
        let back = rt.call("inspect_entity", json!({"id": out["back"]})).unwrap();
        assert_eq!(a["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(a["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(b["position"]["x"].as_f64(), Some(4.0));
        assert_eq!(back["position"]["x"].as_f64(), Some(3.0));
        assert_eq!(back["position"]["y"].as_f64(), Some(1.0));
        assert_eq!(back["position"]["z"].as_f64(), Some(0.5));
        assert!(a["tags"].as_array().unwrap().iter().any(|t| t == "couch"));
        let bb = rt.call("bb_get", json!({"key": "playable.couched"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn worktop_latch_places_ell() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("worktop_latch", json!({"id": "o", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let corner = rt.call("inspect_entity", json!({"id": out["corner"]})).unwrap();
        let run = rt.call("inspect_entity", json!({"id": out["run"]})).unwrap();
        let arm = rt.call("inspect_entity", json!({"id": out["arm"]})).unwrap();
        assert_eq!(corner["position"]["y"].as_f64(), Some(1.0));
        assert_eq!(corner["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(run["position"]["x"].as_f64(), Some(3.5));
        assert_eq!(arm["position"]["z"].as_f64(), Some(1.0));
        assert!(corner["tags"].as_array().unwrap().iter().any(|t| t == "worktop"));
        let bb = rt.call("bb_get", json!({"key": "playable.countered"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn cabinet_latch_places_shelves() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("cabinet_latch", json!({"id": "v", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let shelves = out["shelves"].as_array().unwrap();
        assert_eq!(shelves.len(), 3);
        let base = rt.call("inspect_entity", json!({"id": shelves[0]})).unwrap();
        let top = rt.call("inspect_entity", json!({"id": shelves[2]})).unwrap();
        assert_eq!(base["position"]["y"].as_f64(), Some(0.0));
        assert_eq!(top["position"]["y"].as_f64(), Some(2.0));
        assert_eq!(base["position"]["x"].as_f64(), Some(2.0));
        assert!(base["tags"].as_array().unwrap().iter().any(|t| t == "cabinet"));
        let bb = rt.call("bb_get", json!({"key": "playable.cabineted"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn sink_latch_places_basin() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("sink_latch", json!({"id": "q", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let rim = rt.call("inspect_entity", json!({"id": out["rim"]})).unwrap();
        let bowl = rt.call("inspect_entity", json!({"id": out["bowl"]})).unwrap();
        assert_eq!(rim["position"]["y"].as_f64(), Some(1.0));
        assert_eq!(bowl["position"]["y"].as_f64(), Some(0.75));
        assert_eq!(rim["position"]["x"].as_f64(), Some(2.0));
        assert!(rim["tags"].as_array().unwrap().iter().any(|t| t == "sink"));
        let bb = rt.call("bb_get", json!({"key": "playable.sinked"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn fridge_latch_places_box() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("fridge_latch", json!({"id": "g", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let parts = out["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 3);
        let base = rt.call("inspect_entity", json!({"id": parts[0]})).unwrap();
        let top = rt.call("inspect_entity", json!({"id": parts[2]})).unwrap();
        assert_eq!(base["position"]["y"].as_f64(), Some(0.0));
        assert_eq!(top["position"]["y"].as_f64(), Some(1.75));
        assert_eq!(base["position"]["x"].as_f64(), Some(2.0));
        assert!(base["tags"].as_array().unwrap().iter().any(|t| t == "fridge"));
        let bb = rt.call("bb_get", json!({"key": "playable.fridged"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn oven_latch_places_box() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("oven_latch", json!({"id": "w", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let box_e = rt.call("inspect_entity", json!({"id": out["box"]})).unwrap();
        let vent = rt.call("inspect_entity", json!({"id": out["vent"]})).unwrap();
        assert_eq!(box_e["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(vent["position"]["y"].as_f64(), Some(1.5));
        assert_eq!(box_e["position"]["x"].as_f64(), Some(2.0));
        assert!(box_e["tags"].as_array().unwrap().iter().any(|t| t == "oven"));
        let bb = rt.call("bb_get", json!({"key": "playable.heated"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn toilet_latch_places_seat() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("toilet_latch", json!({"id": "y", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let seat = rt.call("inspect_entity", json!({"id": out["seat"]})).unwrap();
        let tank = rt.call("inspect_entity", json!({"id": out["tank"]})).unwrap();
        assert_eq!(seat["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(seat["position"]["z"].as_f64(), Some(0.0));
        assert_eq!(tank["position"]["y"].as_f64(), Some(0.75));
        assert_eq!(tank["position"]["z"].as_f64(), Some(0.5));
        assert!(seat["tags"].as_array().unwrap().iter().any(|t| t == "toilet"));
        let bb = rt.call("bb_get", json!({"key": "playable.flushed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn shower_latch_places_stall() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("shower_latch", json!({"id": "h", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let head = rt.call("inspect_entity", json!({"id": out["head"]})).unwrap();
        assert_eq!(head["position"]["y"].as_f64(), Some(2.25));
        assert_eq!(head["position"]["x"].as_f64(), Some(2.5));
        assert!(head["tags"].as_array().unwrap().iter().any(|t| t == "shower"));
        let bb = rt.call("bb_get", json!({"key": "playable.rinsed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn washer_latch_places_drum() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("washer_latch", json!({"id": "w", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let body = rt.call("inspect_entity", json!({"id": out["body"]})).unwrap();
        let port = rt.call("inspect_entity", json!({"id": out["port"]})).unwrap();
        assert_eq!(body["position"]["y"].as_f64(), Some(0.375));
        assert_eq!(port["position"]["y"].as_f64(), Some(0.625));
        assert_eq!(port["position"]["z"].as_f64(), Some(0.5));
        assert!(body["tags"].as_array().unwrap().iter().any(|t| t == "washer"));
        let bb = rt.call("bb_get", json!({"key": "playable.washed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn bathtub_latch_places_basin() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("bathtub_latch", json!({"id": "b", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let near = rt.call("inspect_entity", json!({"id": out["near"]})).unwrap();
        let far = rt.call("inspect_entity", json!({"id": out["far"]})).unwrap();
        let drain = rt.call("inspect_entity", json!({"id": out["drain"]})).unwrap();
        assert_eq!(near["position"]["y"].as_f64(), Some(0.625));
        assert_eq!(far["position"]["x"].as_f64(), Some(3.5));
        assert_eq!(drain["position"]["y"].as_f64(), Some(0.125));
        assert!(near["tags"].as_array().unwrap().iter().any(|t| t == "bathtub"));
        let bb = rt.call("bb_get", json!({"key": "playable.bathed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn dryer_latch_places_box() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("dryer_latch", json!({"id": "d", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let body = rt.call("inspect_entity", json!({"id": out["body"]})).unwrap();
        let vent = rt.call("inspect_entity", json!({"id": out["vent"]})).unwrap();
        assert_eq!(body["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(vent["position"]["y"].as_f64(), Some(1.125));
        assert_eq!(vent["position"]["x"].as_f64(), Some(2.5));
        assert!(body["tags"].as_array().unwrap().iter().any(|t| t == "dryer"));
        let bb = rt.call("bb_get", json!({"key": "playable.tumbled"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn dresser_latch_places_drawers() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("dresser_latch", json!({"id": "r", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let drawers = out["drawers"].as_array().unwrap();
        assert_eq!(drawers.len(), 3);
        let low = rt.call("inspect_entity", json!({"id": drawers[0]})).unwrap();
        let top = rt.call("inspect_entity", json!({"id": drawers[2]})).unwrap();
        assert_eq!(low["position"]["y"].as_f64(), Some(0.25));
        assert_eq!(top["position"]["y"].as_f64(), Some(1.0));
        assert!(low["tags"].as_array().unwrap().iter().any(|t| t == "dresser"));
        let bb = rt.call("bb_get", json!({"key": "playable.folded"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn rug_latch_places_pile() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("rug_latch", json!({"id": "u", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let corners = out["corners"].as_array().unwrap();
        assert_eq!(corners.len(), 4);
        let a = rt.call("inspect_entity", json!({"id": corners[0]})).unwrap();
        let d = rt.call("inspect_entity", json!({"id": corners[3]})).unwrap();
        assert_eq!(a["position"]["y"].as_f64(), Some(0.125));
        assert_eq!(d["position"]["x"].as_f64(), Some(3.0));
        assert_eq!(d["position"]["z"].as_f64(), Some(1.0));
        assert!(a["tags"].as_array().unwrap().iter().any(|t| t == "rug"));
        let bb = rt.call("bb_get", json!({"key": "playable.spread"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn nightstand_latch_places_top() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("nightstand_latch", json!({"id": "n", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let top = rt.call("inspect_entity", json!({"id": out["top"]})).unwrap();
        let drawer = rt.call("inspect_entity", json!({"id": out["drawer"]})).unwrap();
        assert_eq!(top["position"]["y"].as_f64(), Some(0.625));
        assert_eq!(drawer["position"]["y"].as_f64(), Some(0.375));
        assert!(top["tags"].as_array().unwrap().iter().any(|t| t == "nightstand"));
        let bb = rt.call("bb_get", json!({"key": "playable.bedside"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn wardrobe_latch_places_doors() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("wardrobe_latch", json!({"id": "a", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let left = rt.call("inspect_entity", json!({"id": out["left"]})).unwrap();
        let rail = rt.call("inspect_entity", json!({"id": out["rail"]})).unwrap();
        assert_eq!(left["position"]["y"].as_f64(), Some(1.0));
        assert_eq!(rail["position"]["y"].as_f64(), Some(1.75));
        assert_eq!(rail["position"]["x"].as_f64(), Some(2.375));
        assert!(left["tags"].as_array().unwrap().iter().any(|t| t == "wardrobe"));
        let bb = rt.call("bb_get", json!({"key": "playable.hung"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn curtain_latch_places_rod() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("curtain_latch", json!({"id": "c", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let hem = rt.call("inspect_entity", json!({"id": out["hem"]})).unwrap();
        assert_eq!(hem["position"]["y"].as_f64(), Some(0.25));
        assert_eq!(hem["position"]["x"].as_f64(), Some(2.75));
        assert!(hem["tags"].as_array().unwrap().iter().any(|t| t == "curtain"));
        let bb = rt.call("bb_get", json!({"key": "playable.drawn"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn painting_latch_places_canvas() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("painting_latch", json!({"id": "p", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let corners = out["corners"].as_array().unwrap();
        assert_eq!(corners.len(), 4);
        let bl = rt.call("inspect_entity", json!({"id": corners[0]})).unwrap();
        let tr = rt.call("inspect_entity", json!({"id": corners[3]})).unwrap();
        assert_eq!(bl["position"]["y"].as_f64(), Some(1.5));
        assert_eq!(tr["position"]["y"].as_f64(), Some(2.0));
        assert_eq!(tr["position"]["x"].as_f64(), Some(2.5));
        assert!(bl["tags"].as_array().unwrap().iter().any(|t| t == "painting"));
        let bb = rt.call("bb_get", json!({"key": "playable.framed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn clock_latch_places_face() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("clock_latch", json!({"id": "k", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let face = rt.call("inspect_entity", json!({"id": out["face"]})).unwrap();
        let pendulum = rt.call("inspect_entity", json!({"id": out["pendulum"]})).unwrap();
        assert_eq!(face["position"]["y"].as_f64(), Some(1.75));
        assert_eq!(pendulum["position"]["y"].as_f64(), Some(1.25));
        assert!(face["tags"].as_array().unwrap().iter().any(|t| t == "clock"));
        let bb = rt.call("bb_get", json!({"key": "playable.chimed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn fireplace_latch_places_hearth() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("fireplace_latch", json!({"id": "f", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let mantel = rt.call("inspect_entity", json!({"id": out["mantel"]})).unwrap();
        let right = rt.call("inspect_entity", json!({"id": out["right"]})).unwrap();
        assert_eq!(mantel["position"]["y"].as_f64(), Some(1.25));
        assert_eq!(mantel["position"]["x"].as_f64(), Some(2.75));
        assert_eq!(right["position"]["x"].as_f64(), Some(3.5));
        assert!(mantel["tags"].as_array().unwrap().iter().any(|t| t == "fireplace"));
        let bb = rt.call("bb_get", json!({"key": "playable.kindled"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn vase_latch_places_lip() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("vase_latch", json!({"id": "v", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let base = rt.call("inspect_entity", json!({"id": out["base"]})).unwrap();
        let lip = rt.call("inspect_entity", json!({"id": out["lip"]})).unwrap();
        assert_eq!(base["position"]["y"].as_f64(), Some(0.125));
        assert_eq!(lip["position"]["y"].as_f64(), Some(0.75));
        assert!(lip["tags"].as_array().unwrap().iter().any(|t| t == "vase"));
        let bb = rt.call("bb_get", json!({"key": "playable.arranged"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn hamper_latch_places_rim() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("hamper_latch", json!({"id": "m", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let floor = rt.call("inspect_entity", json!({"id": out["floor"]})).unwrap();
        let right = rt.call("inspect_entity", json!({"id": out["right"]})).unwrap();
        assert_eq!(floor["position"]["y"].as_f64(), Some(0.125));
        assert_eq!(floor["position"]["x"].as_f64(), Some(2.25));
        assert_eq!(right["position"]["x"].as_f64(), Some(2.5));
        assert!(floor["tags"].as_array().unwrap().iter().any(|t| t == "hamper"));
        let bb = rt.call("bb_get", json!({"key": "playable.heaped"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn pillow_latch_places_pad() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("pillow_latch", json!({"id": "o", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let right = rt.call("inspect_entity", json!({"id": out["right"]})).unwrap();
        assert_eq!(right["position"]["y"].as_f64(), Some(0.375));
        assert_eq!(right["position"]["x"].as_f64(), Some(2.5));
        assert!(right["tags"].as_array().unwrap().iter().any(|t| t == "pillow"));
        let bb = rt.call("bb_get", json!({"key": "playable.fluffed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn blanket_latch_places_cloth() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("blanket_latch", json!({"id": "k", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let corners = out["corners"].as_array().unwrap();
        assert_eq!(corners.len(), 4);
        let far = rt.call("inspect_entity", json!({"id": corners[3]})).unwrap();
        assert_eq!(far["position"]["y"].as_f64(), Some(0.25));
        assert_eq!(far["position"]["x"].as_f64(), Some(3.0));
        assert_eq!(far["position"]["z"].as_f64(), Some(1.0));
        assert!(far["tags"].as_array().unwrap().iter().any(|t| t == "blanket"));
        let bb = rt.call("bb_get", json!({"key": "playable.tucked"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn window_latch_places_pane() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("window_latch", json!({"id": "w", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let corners = out["corners"].as_array().unwrap();
        assert_eq!(corners.len(), 4);
        let top = rt.call("inspect_entity", json!({"id": corners[3]})).unwrap();
        assert_eq!(top["position"]["y"].as_f64(), Some(2.0));
        assert_eq!(top["position"]["x"].as_f64(), Some(3.0));
        assert!(top["tags"].as_array().unwrap().iter().any(|t| t == "window"));
        let bb = rt.call("bb_get", json!({"key": "playable.glazed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn towel_latch_places_rod() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("towel_latch", json!({"id": "t", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let hem = rt.call("inspect_entity", json!({"id": out["hem"]})).unwrap();
        assert_eq!(hem["position"]["y"].as_f64(), Some(0.75));
        assert_eq!(hem["position"]["x"].as_f64(), Some(2.25));
        assert!(hem["tags"].as_array().unwrap().iter().any(|t| t == "towel"));
        let bb = rt.call("bb_get", json!({"key": "playable.dried"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn basket_latch_places_rim() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("basket_latch", json!({"id": "q", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let floor = rt.call("inspect_entity", json!({"id": out["floor"]})).unwrap();
        let right = rt.call("inspect_entity", json!({"id": out["right"]})).unwrap();
        assert_eq!(floor["position"]["y"].as_f64(), Some(0.125));
        assert_eq!(right["position"]["x"].as_f64(), Some(2.75));
        assert!(floor["tags"].as_array().unwrap().iter().any(|t| t == "basket"));
        let bb = rt.call("bb_get", json!({"key": "playable.gathered"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn candle_latch_places_flame() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("candle_latch", json!({"id": "e", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let flame = rt.call("inspect_entity", json!({"id": out["flame"]})).unwrap();
        assert_eq!(flame["position"]["y"].as_f64(), Some(0.375));
        assert_eq!(flame["position"]["x"].as_f64(), Some(2.0));
        assert!(flame["tags"].as_array().unwrap().iter().any(|t| t == "candle"));
        let bb = rt.call("bb_get", json!({"key": "playable.waxed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn book_latch_places_cover() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("book_latch", json!({"id": "j", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let edge = rt.call("inspect_entity", json!({"id": out["edge"]})).unwrap();
        assert_eq!(edge["position"]["y"].as_f64(), Some(1.0));
        assert_eq!(edge["position"]["x"].as_f64(), Some(2.25));
        assert!(edge["tags"].as_array().unwrap().iter().any(|t| t == "book"));
        let bb = rt.call("bb_get", json!({"key": "playable.read"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn cup_latch_places_bowl() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("cup_latch", json!({"id": "u", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let handle = rt.call("inspect_entity", json!({"id": out["handle"]})).unwrap();
        assert_eq!(handle["position"]["y"].as_f64(), Some(0.25));
        assert_eq!(handle["position"]["x"].as_f64(), Some(2.25));
        assert!(handle["tags"].as_array().unwrap().iter().any(|t| t == "cup"));
        let bb = rt.call("bb_get", json!({"key": "playable.sipped"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn plate_latch_places_dish() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("plate_latch", json!({"id": "p", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let far = rt.call("inspect_entity", json!({"id": out["corners"][3]})).unwrap();
        assert_eq!(far["position"]["y"].as_f64(), Some(0.125));
        assert_eq!(far["position"]["x"].as_f64(), Some(2.5));
        assert_eq!(far["position"]["z"].as_f64(), Some(0.5));
        assert!(far["tags"].as_array().unwrap().iter().any(|t| t == "plate"));
        let bb = rt.call("bb_get", json!({"key": "playable.served"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn kettle_latch_places_body() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("kettle_latch", json!({"id": "k", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let spout = rt.call("inspect_entity", json!({"id": out["spout"]})).unwrap();
        let lid = rt.call("inspect_entity", json!({"id": out["lid"]})).unwrap();
        assert_eq!(spout["position"]["y"].as_f64(), Some(0.375));
        assert_eq!(spout["position"]["x"].as_f64(), Some(2.25));
        assert_eq!(lid["position"]["y"].as_f64(), Some(0.5));
        assert!(lid["tags"].as_array().unwrap().iter().any(|t| t == "kettle"));
        let bb = rt.call("bb_get", json!({"key": "playable.boiled"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn bowl_latch_places_rim() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("bowl_latch", json!({"id": "s", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let dip = rt.call("inspect_entity", json!({"id": out["dip"]})).unwrap();
        let right = rt.call("inspect_entity", json!({"id": out["right"]})).unwrap();
        assert_eq!(dip["position"]["y"].as_f64(), Some(0.125));
        assert_eq!(dip["position"]["x"].as_f64(), Some(2.25));
        assert_eq!(right["position"]["x"].as_f64(), Some(2.5));
        assert!(dip["tags"].as_array().unwrap().iter().any(|t| t == "bowl"));
        let bb = rt.call("bb_get", json!({"key": "playable.scooped"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn pan_latch_places_skillet() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("pan_latch", json!({"id": "n", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let handle = rt.call("inspect_entity", json!({"id": out["handle"]})).unwrap();
        assert_eq!(handle["position"]["y"].as_f64(), Some(0.375));
        assert_eq!(handle["position"]["x"].as_f64(), Some(2.75));
        assert!(handle["tags"].as_array().unwrap().iter().any(|t| t == "pan"));
        let bb = rt.call("bb_get", json!({"key": "playable.seared"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn pot_latch_places_rim() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("pot_latch", json!({"id": "o", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let rim = rt.call("inspect_entity", json!({"id": out["rim"]})).unwrap();
        let lug = rt.call("inspect_entity", json!({"id": out["lug"]})).unwrap();
        assert_eq!(rim["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(lug["position"]["y"].as_f64(), Some(0.375));
        assert_eq!(lug["position"]["x"].as_f64(), Some(2.25));
        assert!(rim["tags"].as_array().unwrap().iter().any(|t| t == "pot"));
        let bb = rt.call("bb_get", json!({"key": "playable.stewed"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn pitcher_latch_places_body() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("pitcher_latch", json!({"id": "i", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let spout = rt.call("inspect_entity", json!({"id": out["spout"]})).unwrap();
        let handle = rt.call("inspect_entity", json!({"id": out["handle"]})).unwrap();
        assert_eq!(spout["position"]["x"].as_f64(), Some(2.375));
        assert_eq!(spout["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(handle["position"]["x"].as_f64(), Some(1.75));
        assert!(spout["tags"].as_array().unwrap().iter().any(|t| t == "pitcher"));
        let bb = rt.call("bb_get", json!({"key": "playable.poured"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn tray_latch_places_board() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("tray_latch", json!({"id": "r", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let far = rt.call("inspect_entity", json!({"id": out["corners"][3]})).unwrap();
        assert_eq!(far["position"]["y"].as_f64(), Some(0.25));
        assert_eq!(far["position"]["x"].as_f64(), Some(3.0));
        assert_eq!(far["position"]["z"].as_f64(), Some(0.5));
        assert!(far["tags"].as_array().unwrap().iter().any(|t| t == "tray"));
        let bb = rt.call("bb_get", json!({"key": "playable.carried"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn coaster_latch_places_pad() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("coaster_latch", json!({"id": "c", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let far = rt.call("inspect_entity", json!({"id": out["corners"][3]})).unwrap();
        assert_eq!(far["position"]["y"].as_f64(), Some(0.375));
        assert_eq!(far["position"]["x"].as_f64(), Some(2.25));
        assert_eq!(far["position"]["z"].as_f64(), Some(0.25));
        assert!(far["tags"].as_array().unwrap().iter().any(|t| t == "coaster"));
        let bb = rt.call("bb_get", json!({"key": "playable.padded"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn napkin_latch_places_cloth() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("napkin_latch", json!({"id": "n", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let far = rt.call("inspect_entity", json!({"id": out["corners"][3]})).unwrap();
        assert_eq!(far["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(far["position"]["x"].as_f64(), Some(2.5));
        assert_eq!(far["position"]["z"].as_f64(), Some(0.5));
        assert!(far["tags"].as_array().unwrap().iter().any(|t| t == "napkin"));
        let bb = rt.call("bb_get", json!({"key": "playable.laid"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn glass_latch_places_stem() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("glass_latch", json!({"id": "g", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let rim = rt.call("inspect_entity", json!({"id": out["parts"][2]})).unwrap();
        assert_eq!(rim["position"]["y"].as_f64(), Some(1.0));
        assert_eq!(rim["position"]["x"].as_f64(), Some(2.0));
        assert_eq!(rim["position"]["z"].as_f64(), Some(0.0));
        assert!(rim["tags"].as_array().unwrap().iter().any(|t| t == "glass"));
        let bb = rt.call("bb_get", json!({"key": "playable.clinked"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn fork_latch_places_tines() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("fork_latch", json!({"id": "f", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let tip = rt.call("inspect_entity", json!({"id": out["parts"][3]})).unwrap();
        assert_eq!(tip["position"]["y"].as_f64(), Some(0.25));
        assert_eq!(tip["position"]["x"].as_f64(), Some(2.75));
        assert_eq!(tip["position"]["z"].as_f64(), Some(0.125));
        assert!(tip["tags"].as_array().unwrap().iter().any(|t| t == "fork"));
        let bb = rt.call("bb_get", json!({"key": "playable.tined"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn spoon_latch_places_handle() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("spoon_latch", json!({"id": "s", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let tip = rt.call("inspect_entity", json!({"id": out["parts"][2]})).unwrap();
        assert_eq!(tip["position"]["y"].as_f64(), Some(0.5));
        assert_eq!(tip["position"]["x"].as_f64(), Some(2.75));
        assert_eq!(tip["position"]["z"].as_f64(), Some(0.0));
        assert!(tip["tags"].as_array().unwrap().iter().any(|t| t == "spoon"));
        let bb = rt.call("bb_get", json!({"key": "playable.stirred"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn ladle_latch_places_grip() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("ladle_latch", json!({"id": "l", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let grip = rt.call("inspect_entity", json!({"id": out["parts"][2]})).unwrap();
        assert_eq!(grip["position"]["y"].as_f64(), Some(1.25));
        assert_eq!(grip["position"]["x"].as_f64(), Some(3.25));
        assert_eq!(grip["position"]["z"].as_f64(), Some(0.0));
        assert!(grip["tags"].as_array().unwrap().iter().any(|t| t == "ladle"));
        let bb = rt.call("bb_get", json!({"key": "playable.ladled"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn knife_latch_places_blade() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("knife_latch", json!({"id": "k", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let tip = rt.call("inspect_entity", json!({"id": out["parts"][2]})).unwrap();
        assert_eq!(tip["position"]["y"].as_f64(), Some(0.125));
        assert_eq!(tip["position"]["x"].as_f64(), Some(3.0));
        assert_eq!(tip["position"]["z"].as_f64(), Some(0.0));
        assert!(tip["tags"].as_array().unwrap().iter().any(|t| t == "knife"));
        let bb = rt.call("bb_get", json!({"key": "playable.pared"})).unwrap();
        assert_eq!(bb["value"], true);
    }

    #[test]
    fn saucer_latch_places_well() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("saucer_latch", json!({"id": "a", "x": 2, "z": 0})).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        let well = rt.call("inspect_entity", json!({"id": out["parts"][4]})).unwrap();
        assert_eq!(well["position"]["y"].as_f64(), Some(0.125));
        assert_eq!(well["position"]["x"].as_f64(), Some(2.375));
        assert_eq!(well["position"]["z"].as_f64(), Some(0.375));
        assert!(well["tags"].as_array().unwrap().iter().any(|t| t == "saucer"));
        let bb = rt.call("bb_get", json!({"key": "playable.welled"})).unwrap();
        assert_eq!(bb["value"], true);
    }

}

#[cfg(test)]
mod joint_latch_tools {
    use super::*;
    use serde_json::json;

    #[test]
    fn joint_seal_and_ragdoll_change_world_hash() {
        let mut rt = ToolRuntime::new();
        let a = rt
            .call("spawn", json!({ "kind": "orb", "x": 0.0, "y": 1.0, "z": 0.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let b = rt
            .call("spawn", json!({ "kind": "orb", "x": 2.0, "y": 1.0, "z": 0.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let c = rt
            .call("spawn", json!({ "kind": "orb", "x": 4.0, "y": 1.0, "z": 0.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let d = rt
            .call("spawn", json!({ "kind": "orb", "x": 6.0, "y": 1.0, "z": 0.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let h0 = rt.call("world_hash", json!({})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();
        let seal = rt
            .call(
                "joint_seal",
                json!({
                    "joints": [
                        { "a": a, "b": b, "kind": "distance", "rest": 2.0 },
                        { "a": b, "b": c, "kind": "ball", "rest": 2.0 },
                        { "a": c, "b": d, "kind": "hinge", "rest": 2.0 },
                        { "a": a, "b": d, "kind": "fixed", "rest": 0.0 }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(seal["ok"], true);
        assert!(seal["joint_latch_index"].as_f64().unwrap() >= 0.9);
        assert_eq!(seal["beats_unity_joints"], true);
        let h1 = seal["world_hash"].as_str().unwrap().to_string();
        assert_ne!(h0, h1, "joint_seal must fold into world_hash");

        let chain = rt
            .call(
                "joint_latch",
                json!({ "recipe": "ragdoll_chain", "bodies": [a, b, c], "rest": 0.9 }),
            )
            .unwrap();
        assert_eq!(chain["recipe"], "ragdoll_chain");
        assert_eq!(chain["joints"].as_array().unwrap().len(), 2);

        rt.call("impulse", json!({ "id": a, "x": 3.0, "y": 1.0 })).unwrap();
        rt.call("sim_step", json!({ "dt": 0.016, "steps": 3 })).unwrap();
        let h2 = rt.call("world_hash", json!({})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();
        assert_ne!(h1, h2);

        let br = rt
            .call("joint_break", json!({ "id": chain["joints"][0] }))
            .unwrap();
        assert_eq!(br["broken"], true);
    }

    #[test]
    fn graph_latch_seals_clip_graph() {
        let mut rt = ToolRuntime::new();
        let stub = rt
            .call("load_gltf", json!({ "url": "stub://idle,walk,run" }))
            .unwrap();
        let id = stub["id"].as_i64().unwrap();
        rt.call(
            "clip_graph_define",
            json!({
                "id": id,
                "nodes": [
                    { "name": "idle", "clip": "idle" },
                    { "name": "loco", "blend": { "a": "walk", "b": "run", "param": "speed" } }
                ],
                "edges": [{ "from": "idle", "to": "loco" }],
                "start": "idle"
            }),
        )
        .unwrap();
        let latch = rt.call("graph_latch", json!({ "id": id })).unwrap();
        assert_eq!(latch["ok"], true);
        assert!(latch["graph_hash"].as_str().unwrap().len() >= 8);
        assert_eq!(latch["beats_unreal_animbp"], true);
        let h = rt.call("world_hash", json!({})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(h, latch["world_hash"]);
    }

    #[test]
    fn plan_play_wins_in_one_call() {
        use crate::probe::estimate_tokens;
        let mut rt = ToolRuntime::new();
        let planned = rt
            .call("plan", json!({ "goal": "orb rush playable full game" }))
            .unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "plan_play");
        assert_eq!(planned["steps"][0]["args"]["s"], "demo");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let run = rt
            .call("run_plan", json!({ "goal": "plan play neon" }))
            .unwrap();
        assert_eq!(run["executed"], 1);
        assert_eq!(rt.world.scene, "neon_yard");
        let body = &run["results"][0]["result"];
        assert_eq!(body["w"], 1);
        assert_eq!(body.as_object().unwrap().len(), 3);
        assert_eq!(
            rt.call("check_goal", json!({ "radius": 2.5 })).unwrap()["won"],
            true
        );

        let demo = ToolRuntime::new()
            .call("plan_play", json!({ "s": "demo" }))
            .unwrap();
        assert_eq!(demo["w"], 1);
        assert_eq!(demo["h"].as_str().unwrap().len(), 8);
        assert!(ToolRuntime::new()
            .call("plan_play", json!({ "s": "hangar" }))
            .is_err());
    }

    #[test]
    fn build_win_receipt_is_spawn_and_win() {
        use crate::probe::estimate_tokens;
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "build win" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "build_win");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        rt.call("inject_key", json!({ "code": "KeyS", "down": true }))
            .unwrap();
        let held = rt.injected_keys().clone();
        let card = rt.call("build_win", json!({ "g": "yard" })).unwrap();
        assert_eq!(rt.injected_keys(), &held);
        assert_eq!(card.as_object().unwrap().len(), 2);
        assert_eq!(card["n"], 12);
        assert_eq!(card["w"], 1);
        assert_eq!(estimate_tokens(&card), 4);
        assert!(rt.world.size() > 12);
    }
}

#[cfg(test)]
mod observe_digest_sizes {
    use super::*;
    use serde_json::json;

    #[test]
    fn digest_beats_compact_and_delta_idle_is_tiny() {
        let mut rt = ToolRuntime::new();
        for i in 0..16i32 {
            let _ = rt.call(
                "spawn",
                json!({ "kind": "orb", "x": (i as f32) * 0.1, "z": -(i as f32) * 0.05 }),
            );
        }
        let compact = rt
            .call("observe", json!({ "compact": true, "limit": 16 }))
            .unwrap();
        let digest = rt
            .call("observe", json!({ "digest": true, "limit": 16 }))
            .unwrap();
        let delta = rt
            .call(
                "observe",
                json!({ "digest": true, "delta": true, "limit": 16 }),
            )
            .unwrap();
        let cb = compact.to_string().len();
        let db = digest.to_string().len();
        let xb = delta.to_string().len();
        assert!(db < cb, "digest {db} should be < compact {cb}");
        assert!(xb < db, "delta idle {xb} should be < digest {db}");
        assert_eq!(digest["h"], delta["h"]);
        assert!(delta["u"].as_array().unwrap().is_empty());
        let digest_tokens = (db as f64 / 4.0).ceil();
        assert!(digest_tokens <= 2500.0, "beats bevy literature baseline");
    }
}
