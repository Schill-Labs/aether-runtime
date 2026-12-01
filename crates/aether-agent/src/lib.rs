//! Compact agent protocol + in-process tool dispatch — parity target for `/agent/tools.json`.

mod ability_seal;
mod assets;
mod assist_latch;
mod cover_on;
mod rank_on;
mod weather_on;
mod bounce_field;
mod catalog;
mod compose;
mod dispatch;
mod ease;
mod game_port;
mod ecs_catalog;
mod beat_track;
mod hash;
mod listener_latch;
mod cook_seal;
mod host_seal;
mod height_intent;
mod jobs;
mod net;
mod observe;
mod paid_pack;
mod pack_latch;
mod exfil_latch;
mod intercept_latch;
mod evac_latch;
mod escort_latch;
mod clear_latch;
mod breach_latch;
mod spot_latch;
mod recover_latch;
mod steady_latch;
mod peek_latch;
mod blind_latch;
mod foot_latch;
mod breath_latch;
mod carry_latch;
mod hack_latch;
mod sprint_latch;
mod aim_latch;
mod parry_latch;
mod pet_latch;
mod mount_latch;
mod dock_latch;
mod boost_latch;
mod hint_latch;
mod map_latch;
mod crowd_latch;
mod weather_latch;
mod zone_latch;
mod quest_latch;
mod genre_pack;
mod query_latch;
mod foliage_latch;
mod pulse_latch;
mod drive_latch;
mod cluster_latch;
mod verse_latch;
mod spark_path;
mod gltf_latch;
mod blender_connect;
mod maya_connect;
mod stairwell_latch;
mod vehicleclear_latch;
mod rooftop_latch;
mod basement_latch;
mod attic_latch;
mod courtyard_latch;
mod alley_latch;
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
mod console_host;
mod vo_latch;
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
mod play_loop;
mod build_round;
mod ship_act;
mod plan_act;
mod see_act;
mod checkpoint_latch;
mod arena_latch;
mod respawn_latch;
mod cull_compose;
mod frame_seal;
mod path_latch;
mod loop_latch;
mod fold_latch;
mod publish_latch;
mod timer_latch;
mod score_latch;
mod life_latch;
mod collect_latch;
mod jetway_latch;
mod token_spend;
mod hangar_latch;
mod narrowhall_latch;
mod quickpeek_latch;
mod crossdeck_latch;
mod obj_connect;
mod highlow_latch;
mod cornerclear_latch;
mod serpentine_latch;
mod bounding_latch;
mod usd_connect;
mod squeeze_latch;
mod centerfed_latch;
mod dynamic_latch;
mod pie_latch;
mod fatalfunnel_latch;
mod strongwall_latch;
mod deliberate_latch;
mod roomdominate_latch;
mod threshold_latch;
mod mirror_latch;
mod fbx_connect;
mod limitedpen_latch;
mod buttonhook_latch;
mod crisscross_latch;
mod hallclear_latch;
mod doorwedge_latch;
mod slice_latch;
mod stackup_latch;
mod flare_latch;
mod emp_latch;
mod overwatchfire_latch;
mod breachhold_latch;
mod stun_latch;
mod houdini_connect;
mod substance_connect;
mod coverfire_latch;
mod breachseal_latch;
mod zbrush_connect;
mod cloak_latch;
mod medevac_latch;
mod flashbang_latch;
mod rappel_latch;
mod smoke_latch;
mod suppress_latch;
mod decoy_latch;
mod breachcharge_latch;
mod hackdoor_latch;
mod drone_latch;
mod host_connect;
mod signal_latch;
mod lockdown_latch;
mod recon_latch;
mod interrogate_latch;
mod fortify_latch;
mod holdout_latch;
mod trap_latch;
mod ambush_latch;
mod resupply_latch;
mod rally_latch;
mod extract_latch;
mod overwatch_latch;
mod flank_latch;
mod takedown_latch;
mod cook_latch;
mod snipe_latch;
mod shield_latch;
mod plant_latch;
mod burst_latch;
mod dive_latch;
mod jam_latch;
mod quickswap_latch;
mod cover_fire_latch;
mod flinch_latch;
mod strafe_latch;
mod vault_up_latch;
mod stance_latch;
mod bait_latch;
mod prone_latch;
mod holster_latch;
mod ragdoll_latch;
mod rope_latch;
mod finisher_latch;
mod charge_latch;
mod pin_latch;
mod distract_latch;
mod whistle_latch;
mod counter_latch;
mod scope_latch;
mod kick_latch;
mod mantle_latch;
mod dual_latch;
mod push_latch;
mod flash_latch;
mod wallrun_latch;
mod zip_latch;
mod roll_latch;
mod brace_latch;
mod lean_latch;
mod slide_latch;
mod scan_latch;
mod pierce_latch;
mod crouch_latch;
mod grapple_latch;
mod interact_latch;
mod throw_latch;
mod melee_latch;
mod vault_latch;
mod mark_latch;
mod heal_latch;
mod reload_latch;
mod lock_latch;
mod dash_latch;
mod glide_latch;
mod trophy_latch;
mod spectate_latch;
mod climb_latch;
mod swim_latch;
mod codex_latch;
mod bounty_latch;
mod stealth_latch;
mod travel_latch;
mod shop_latch;
mod camp_latch;
mod slot_latch;
mod toast_latch;
mod rank_latch;
mod load_latch;
mod farm_latch;
mod gate_latch;
mod wave_latch;
mod stash_latch;
mod combo_latch;
mod radar_latch;
mod photo_latch;
mod ping_latch;
mod party_latch;
mod build_latch;
mod dialog_latch;
mod match_latch;
mod replay_latch;
mod cover_latch;
mod craft_latch;
mod ai_latch;
mod loot_latch;
mod inv_latch;
mod cam_latch;
mod input_latch;
mod save_latch;
mod ecs_pack;
mod mat_latch;
mod job_latch;
mod mobile_host;
mod content_weave;
mod assist_apply;
mod slice_gate;
mod studio_latch;
mod fracture_latch;
mod locale_latch;
mod music_latch;
mod morph_latch;
mod vfx_latch;
mod bus_latch;
mod trace_digest;
mod shader_intent;
mod cue_seal;
mod joint_latch;
mod sound_latch;
mod hud_compose;
mod skill_latch;
mod ship_playable;
mod rune_latch;
mod patrol;
mod build_win;
mod lane_win;
mod plan;
mod plan_play;
mod nav_goal;
mod play;
mod pose_latch_plus;
mod ik_intent;
mod playtest_critic;
mod pose_seal;
mod wheel_latch;
mod post_latch;
mod prefab_seal;
mod probe;
mod root_seal;
mod scripts;
mod trail_latch;
mod emote_latch;
mod perk_latch;
mod trade_latch;
mod cut_latch;
mod market_latch;
mod hud_bind;
mod line_latch;
mod xr_latch;
mod ship_artifact;
mod host_pack;
mod ship_latch;
mod soft_intent;
mod shade_seal;
mod knee_seal;
mod stability;
mod undo;
mod volume_intent;
mod wire_latch;
mod world;

pub use assets::{AssetStore, AudioBus, ClipBlend, ClipEdge, ClipGraph, ClipNode};
pub use catalog::{
    agent_scorecard, export_scene, get_scene, list_catalog, list_scene_names, BenchMetrics, SceneDoc,
};
pub use ecs_catalog::{
    bind_last, default_ecs_maturity, ecs_catalog, ecs_catalog_summary, ecs_maturity_index,
    resolve_compose_target, skill_steps, COMPONENTS as ECS_COMPONENTS, PACKS as ECS_PACKS,
    SKILLS as ECS_SKILLS,
};
pub use compose::compose;
pub use dispatch::ToolRuntime;
pub use ease::{
    boot_playable_json, ease_measure_json, measure_self_heal_rate, repair_json,
    schema_clarity_index, skill_graph_from_steps, STEPS_TO_PLAYABLE_MEASURED,
};
pub use hash::{fnv_digest, world_hash, world_hash_into, world_hash_into_motion, HashScratch, quant_centi};
pub use bounce_field::{gi_seal_index, BounceField};
pub use pack_latch::{PackLatch, FORMATS as PACK_LATCH_FORMATS};
pub use stairwell_latch::StairwellLatch;
pub use vehicleclear_latch::VehicleclearLatch;
pub use rooftop_latch::RooftopLatch;
pub use basement_latch::BasementLatch;
pub use attic_latch::AtticLatch;
pub use courtyard_latch::CourtyardLatch;
pub use alley_latch::AlleyLatch;
pub use exfil_latch::ExfilLatch;
pub use console_host::ConsoleHost;
pub use hold_latch::HoldLatch;
pub use switch_latch::SwitchLatch;
pub use arena_latch::ArenaLatch;
pub use respawn_latch::RespawnLatch;
pub use cull_compose::CullCompose;
pub use frame_seal::FrameSeal;
pub use path_latch::PathLatch;
pub use loop_latch::LoopLatch;
pub use fold_latch::FoldLatch;
pub use timer_latch::TimerLatch;
pub use score_latch::ScoreLatch;
pub use life_latch::LifeLatch;
pub use collect_latch::CollectLatch;
pub use jetway_latch::JetwayLatch;
pub use hangar_latch::HangarLatch;
pub use narrowhall_latch::NarrowhallLatch;
pub use quickpeek_latch::QuickpeekLatch;
pub use crossdeck_latch::CrossdeckLatch;
pub use obj_connect::{ObjConnect, FIXTURE_GLTF_URL as OBJ_FIXTURE_GLTF_URL};
pub use highlow_latch::HighlowLatch;
pub use cornerclear_latch::CornerclearLatch;
pub use serpentine_latch::SerpentineLatch;
pub use bounding_latch::BoundingLatch;
pub use usd_connect::{UsdConnect, FIXTURE_GLTF_URL as USD_FIXTURE_GLTF_URL};
pub use squeeze_latch::SqueezeLatch;
pub use centerfed_latch::CenterfedLatch;
pub use dynamic_latch::DynamicLatch;
pub use pie_latch::PieLatch;
pub use fatalfunnel_latch::FatalfunnelLatch;
pub use strongwall_latch::StrongwallLatch;
pub use deliberate_latch::DeliberateLatch;
pub use roomdominate_latch::RoomdominateLatch;
pub use threshold_latch::ThresholdLatch;
pub use mirror_latch::MirrorLatch;
pub use fbx_connect::{FbxConnect, FIXTURE_GLTF_URL as FBX_FIXTURE_GLTF_URL};
pub use limitedpen_latch::LimitedpenLatch;
pub use buttonhook_latch::ButtonhookLatch;
pub use crisscross_latch::CrisscrossLatch;
pub use hallclear_latch::HallclearLatch;
pub use doorwedge_latch::DoorwedgeLatch;
pub use slice_latch::SliceLatch;
pub use stackup_latch::StackupLatch;
pub use flare_latch::FlareLatch;
pub use emp_latch::EmpLatch;
pub use overwatchfire_latch::OverwatchfireLatch;
pub use breachhold_latch::BreachholdLatch;
pub use stun_latch::StunLatch;
pub use houdini_connect::{HoudiniConnect, FIXTURE_GLTF_URL as HOUDINI_FIXTURE_GLTF_URL};
pub use substance_connect::{SubstanceConnect, FIXTURE_GLTF_URL as SUBSTANCE_FIXTURE_GLTF_URL};
pub use coverfire_latch::CoverfireLatch;
pub use breachseal_latch::BreachsealLatch;
pub use zbrush_connect::{ZbrushConnect, FIXTURE_GLTF_URL as ZBRUSH_FIXTURE_GLTF_URL};
pub use cloak_latch::CloakLatch;
pub use intercept_latch::InterceptLatch;
pub use evac_latch::EvacLatch;
pub use escort_latch::EscortLatch;
pub use clear_latch::ClearLatch;
pub use breach_latch::BreachLatch;
pub use spot_latch::SpotLatch;
pub use recover_latch::RecoverLatch;
pub use steady_latch::SteadyLatch;
pub use peek_latch::PeekLatch;
pub use blind_latch::BlindLatch;
pub use foot_latch::FootLatch;
pub use breath_latch::BreathLatch;
pub use carry_latch::CarryLatch;
pub use hack_latch::HackLatch;
pub use sprint_latch::SprintLatch;
pub use aim_latch::AimLatch;
pub use parry_latch::ParryLatch;
pub use pet_latch::PetLatch;
pub use mount_latch::MountLatch;
pub use dock_latch::DockLatch;
pub use boost_latch::BoostLatch;
pub use hint_latch::HintLatch;
pub use map_latch::MapLatch;
pub use crowd_latch::CrowdLatch;
pub use weather_latch::WeatherLatch;
pub use zone_latch::ZoneLatch;
pub use quest_latch::QuestLatch;
pub use genre_pack::GenrePack;
pub use query_latch::QueryLatch;
pub use foliage_latch::FoliageLatch;
pub use pulse_latch::{scorecard_fps, PulseLatch, RECORDED_FPS, STUB_FPS};
pub use drive_latch::DriveLatch;
pub use cluster_latch::ClusterLatch;
pub use verse_latch::VerseLatch;
pub use spark_path::spark_path;
pub use gltf_latch::GltfLatch;
pub use blender_connect::{BlenderConnect, FIXTURE_GLTF_URL};
pub use maya_connect::{MayaConnect, FIXTURE_GLTF_URL as MAYA_FIXTURE_GLTF_URL};
pub use gen_ops::{GenStore, OPS as GEN_OPS};
pub use medevac_latch::MedevacLatch;
pub use flashbang_latch::FlashbangLatch;
pub use rappel_latch::RappelLatch;
pub use smoke_latch::SmokeLatch;
pub use suppress_latch::SuppressLatch;
pub use decoy_latch::DecoyLatch;
pub use breachcharge_latch::BreachchargeLatch;
pub use hackdoor_latch::HackdoorLatch;
pub use drone_latch::DroneLatch;
pub use host_connect::{
    adapters_catalog, export_schemas, format_host_result, parse_host_call, HostConnect, HostKind,
};
pub use signal_latch::SignalLatch;
pub use lockdown_latch::LockdownLatch;
pub use recon_latch::ReconLatch;
pub use interrogate_latch::InterrogateLatch;
pub use fortify_latch::FortifyLatch;
pub use holdout_latch::HoldoutLatch;
pub use trap_latch::TrapLatch;
pub use ambush_latch::AmbushLatch;
pub use resupply_latch::ResupplyLatch;
pub use rally_latch::RallyLatch;
pub use extract_latch::ExtractLatch;
pub use overwatch_latch::OverwatchLatch;
pub use flank_latch::FlankLatch;
pub use takedown_latch::TakedownLatch;
pub use cook_latch::CookLatch;
pub use snipe_latch::SnipeLatch;
pub use shield_latch::ShieldLatch;
pub use plant_latch::PlantLatch;
pub use burst_latch::BurstLatch;
pub use dive_latch::DiveLatch;
pub use jam_latch::JamLatch;
pub use quickswap_latch::QuickswapLatch;
pub use cover_fire_latch::CoverFireLatch;
pub use flinch_latch::FlinchLatch;
pub use strafe_latch::StrafeLatch;
pub use vault_up_latch::VaultUpLatch;
pub use stance_latch::StanceLatch;
pub use bait_latch::BaitLatch;
pub use prone_latch::ProneLatch;
pub use holster_latch::HolsterLatch;
pub use ragdoll_latch::RagdollLatch;
pub use rope_latch::RopeLatch;
pub use finisher_latch::FinisherLatch;
pub use charge_latch::ChargeLatch;
pub use pin_latch::PinLatch;
pub use distract_latch::DistractLatch;
pub use whistle_latch::WhistleLatch;
pub use counter_latch::CounterLatch;
pub use scope_latch::ScopeLatch;
pub use kick_latch::KickLatch;
pub use mantle_latch::MantleLatch;
pub use dual_latch::DualLatch;
pub use push_latch::PushLatch;
pub use flash_latch::FlashLatch;
pub use wallrun_latch::WallrunLatch;
pub use zip_latch::ZipLatch;
pub use roll_latch::RollLatch;
pub use brace_latch::BraceLatch;
pub use lean_latch::LeanLatch;
pub use slide_latch::SlideLatch;
pub use scan_latch::ScanLatch;
pub use pierce_latch::PierceLatch;
pub use crouch_latch::CrouchLatch;
pub use grapple_latch::GrappleLatch;
pub use interact_latch::InteractLatch;
pub use throw_latch::ThrowLatch;
pub use melee_latch::MeleeLatch;
pub use vault_latch::VaultLatch;
pub use mark_latch::MarkLatch;
pub use heal_latch::HealLatch;
pub use reload_latch::ReloadLatch;
pub use lock_latch::LockLatch;
pub use dash_latch::DashLatch;
pub use glide_latch::GlideLatch;
pub use trophy_latch::TrophyLatch;
pub use spectate_latch::SpectateLatch;
pub use climb_latch::ClimbLatch;
pub use swim_latch::SwimLatch;
pub use codex_latch::CodexLatch;
pub use bounty_latch::BountyLatch;
pub use stealth_latch::StealthLatch;
pub use travel_latch::TravelLatch;
pub use shop_latch::ShopLatch;
pub use camp_latch::CampLatch;
pub use slot_latch::SlotLatch;
pub use toast_latch::ToastLatch;
pub use rank_latch::RankLatch;
pub use load_latch::LoadLatch;
pub use farm_latch::FarmLatch;
pub use gate_latch::GateLatch;
pub use wave_latch::WaveLatch;
pub use stash_latch::StashLatch;
pub use combo_latch::ComboLatch;
pub use radar_latch::RadarLatch;
pub use photo_latch::PhotoLatch;
pub use ping_latch::PingLatch;
pub use party_latch::PartyLatch;
pub use build_latch::BuildLatch;
pub use dialog_latch::DialogLatch;
pub use match_latch::MatchLatch;
pub use replay_latch::ReplayLatch;
pub use cover_latch::CoverLatch;
pub use craft_latch::CraftLatch;
pub use ai_latch::AiLatch;
pub use loot_latch::LootLatch;
pub use inv_latch::InvLatch;
pub use cam_latch::CamLatch;
pub use input_latch::InputLatch;
pub use save_latch::SaveLatch;
pub use ecs_pack::EcsPack;
pub use mat_latch::MatLatch;
pub use job_latch::JobLatch;
pub use mobile_host::MobileHost;
pub use content_weave::ContentWeave;
pub use assist_apply::AssistApply;
pub use slice_gate::SliceGate;
pub use studio_latch::StudioLatch;
pub use assist_latch::{assist_latch_index, AssistLatch};
pub use fracture_latch::FractureLatch;
pub use locale_latch::LocaleLatch;
pub use pose_latch_plus::PoseLatchPlus;
pub use music_latch::MusicLatch;
pub use morph_latch::MorphLatch;
pub use vfx_latch::VfxLatch;
pub use bus_latch::BusLatch;
pub use trace_digest::TraceDigest;
pub use shader_intent::ShaderIntent;
pub use ik_intent::IkIntent;
pub use cue_seal::CueSeal;
pub use wire_latch::WireLatch;
pub use joint_latch::{JointStore, KINDS as JOINT_KINDS};
pub use sound_latch::{SoundStore, CUES as SOUND_CUES};
pub use hud_compose::{HudStore, WIDGETS as HUD_WIDGETS};
pub use skill_latch::{
    skill_latch_index, skill_latch_literature, skill_latch_plan, UNITY7_CLI_STEPS_LITERATURE,
};
pub use rune_latch::{RuneLatch, RUNE_OPS, scripting_index};
pub use height_intent::HeightIntent;
pub use pose_seal::{pose_seal_index, PoseSkeleton, POSE_SEAL_INDEX_MEASURED};
pub use trail_latch::TrailLatch;
pub use emote_latch::EmoteLatch;
pub use perk_latch::PerkLatch;
pub use trade_latch::TradeLatch;
pub use cut_latch::CutLatch;
pub use market_latch::{market_latch_index, MarketLatch};
pub use hud_bind::{hud_bind_index, HudBind};
pub use line_latch::{line_latch_index, LineLatch};
pub use xr_latch::{xr_latch_index, XrLatch};
pub use ship_artifact::{ship_artifact_index, ShipArtifact};
pub use host_pack::{host_pack_index, HostPack};
pub use listener_latch::ListenerLatch;
pub use cook_seal::CookSeal;
pub use ship_latch::{ship_latch_index, ShipLatch};
pub use soft_intent::SoftIntent;
pub use wheel_latch::{wheel_latch_index, WheelLatch};
pub use ability_seal::AbilitySeal;
pub use beat_track::BeatTrack;
pub use post_latch::{post_latch_index, PostLatch};
pub use prefab_seal::PrefabSeal;
pub use volume_intent::VolumeIntent;
pub use host_seal::HostSeal;
pub use shade_seal::{shade_seal_index, ShadeSeal};
pub use knee_seal::KneeSeal;
pub use root_seal::RootSeal;
pub use net::{DeltaCodec, InterpBuffer, Lockstep, NetState, PredictionClock, ReplicaBus};
pub use plan::plan_goal;
pub use probe::{budget_observe, estimate_tokens, ProbeArgs, ProbeBranch, SealArgs};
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
    "scorecard",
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
    "capture_frame", // stub: no GPU; prefer observe/world_hash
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
    "sound",
    "play_at",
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
    "query_latch", // QueryLatch spatial overlap/sweep/ray seal (NOT Unity Overlap / UE Sweep)
    "drive_latch", // DriveLatch agent drive contracts+hash (NOT CharacterController/CMC)
    "prefab_seal", // PrefabSeal: instance bind+hash — not Unity Prefab panels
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
    "console_host", // ConsoleHost: console-class runtime seal (not Unity/Unreal console SKU)
    "vo_latch", // VoLatch: recorded clip + timed visemes (not MetaHuman/Wave lip panels)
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
    "cull_compose", // CullCompose: LOD bands + cull distance (not Nanite / LOD Group)
    "frame_seal", // FrameSeal: one-shot frame-gen recipe (not DLSS/FSR/XeSS)
    "path_latch", // PathLatch: one-shot path-trace recipe (not Lumen / UE path tracer)
    "loop_latch", // LoopLatch: verb+win+fail → playable loop (not an editor game-mode)
    "fold_schema", // FoldLatch: one schema in context → playable (not an MCP tool catalog)
    "publish_latch", // PublishLatch: pack the current playable (not build/cook/upload)
    "timer_latch", // TimerLatch: countdown, playable.timeup (not timer script/HUD)
    "score_latch", // ScoreLatch: add points, win at goal (not score manager/HUD)
    "life_latch", // LifeLatch: hp + hazard overlap fail (not health component/UI)
    "collect_latch", // CollectLatch: spawn pickups + overlap win (not trigger/score/UI)
    "jetway_latch", // JetwayLatch: one-shot jet-bridge seal (not spline panels)
    "hangar_latch", // HangarLatch: one-shot hangar bay seal (not CQB panels)
    "alley_latch", // AlleyLatch: alley seal (not UE/Unity CQB panels)
    "courtyard_latch", // CourtyardLatch: courtyard seal (not UE/Unity CQB panels)
    "attic_latch", // AtticLatch: attic seal (not UE/Unity CQB panels)
    "basement_latch", // BasementLatch: basement seal (not UE/Unity CQB panels)
    "rooftop_latch", // RooftopLatch: rooftop seal (not UE/Unity CQB panels)
    "vehicleclear_latch", // VehicleclearLatch: vehicle-clear seal (not UE/Unity CQB panels)
    "stairwell_latch", // StairwellLatch: stairwell seal (not UE/Unity CQB panels)
    "narrowhall_latch", // NarrowhallLatch: narrow-hall seal (not CQB panels)
    "quickpeek_latch", // QuickpeekLatch: quick-peek seal (not CQB panels)
    "crossdeck_latch", // CrossdeckLatch: cross-deck seal (not UE/Unity CQB panels)
    "obj_connect", // ObjConnect: seal|export|invoke|verify (not Unity/UE OBJ docks)
    "obj_export",  // one-shot stub/obj → glTF → GltfLatch + hash verify
    "highlow_latch", // HighlowLatch: high-low entry seal (not CQB panels)
    "cornerclear_latch", // CornerclearLatch: corner-clear seal (not CQB panels)
    "serpentine_latch", // SerpentineLatch: serpentine path seal (not UE/Unity CQB panels)
    "bounding_latch",  // BoundingLatch bounding-overwatch seal — not CQB panels
    "usd_connect", // UsdConnect: seal|export|invoke|verify (not Unity/UE USD docks)
    "usd_export",  // one-shot stub/usd → glTF → GltfLatch + hash verify
    "squeeze_latch", // SqueezeLatch: squeeze-point seal (not CQB panels)
    "centerfed_latch", // CenterfedLatch: center-fed room seal (not CQB panels)
    "dynamic_latch", // DynamicLatch: dynamic-entry seal (not UE/Unity CQB panels)
    "pie_latch", // PieLatch: pieing seal (not CQB panels)
    "fatalfunnel_latch", // FatalfunnelLatch: fatal-funnel seal (not CQB panels)
    "strongwall_latch",  // StrongwallLatch strong-wall seal — not CQB panels
    "deliberate_latch", // DeliberateLatch: deliberate-clear seal (not CQB panels)
    "roomdominate_latch", // RoomdominateLatch: room-dominate seal (not CQB panels)
    "threshold_latch", // ThresholdLatch: door-threshold seal (not threshold panels)
    "mirror_latch", // MirrorLatch: mirror-corner seal (not UE/Unity mirror panels)
    "fbx_connect", // FbxConnect: seal|export|invoke|verify (not Unity/UE FBX docks)
    "fbx_export",  // one-shot stub/fbx → glTF → GltfLatch + hash verify
    "limitedpen_latch", // LimitedpenLatch: limited-penetration seal (not CQB panels)
    "buttonhook_latch",  // ButtonhookLatch entry seal — not CQB panels
    "crisscross_latch", // CrisscrossLatch: crisscross entry seal (not CQB panels)
    "hallclear_latch", // HallclearLatch: hallway-clear seal (not CQB panels)
    "doorwedge_latch",  // DoorwedgeLatch door-wedge seal — not door panels
    "slice_latch", // SliceLatch: pie-slice peek seal (not slice panels)
    "stackup_latch", // StackupLatch: door-stack seal (not stack panels)
    "flare_latch", // FlareLatch: illumination flare seal (not flare panels)
    "emp_latch", // EmpLatch: EMP pulse seal (not EMP panels)
    "overwatchfire_latch", // OverwatchfireLatch: overwatch-fire seal (not overwatch-fire panels)
    "breachhold_latch", // BreachholdLatch: breach-and-hold seal (not breach-hold panels)
    "stun_latch", // StunLatch: stun/disable seal (not stun panels)
    "houdini_connect", // HoudiniConnect: seal|export|invoke|verify (not Houdini DCC panels)
    "houdini_export",  // one-shot stub/hip/hipnc → glTF → GltfLatch + hash verify
    "substance_connect", // SubstanceConnect: seal|export|invoke|verify (not Substance DCC panels)
    "substance_export",  // one-shot stub/sbsar/sbs → glTF/texture → GltfLatch + hash verify
    "coverfire_latch", // CoverfireLatch: covering-fire seal (not cover-fire panels)
    "breachseal_latch", // BreachsealLatch: post-breach seal-off (not breach-seal panels)
    "zbrush_connect", // ZbrushConnect: seal|export|invoke|verify (not ZBrush DCC panels)
    "zbrush_export",  // one-shot stub/ztl/goz → glTF → GltfLatch + hash verify
    "cloak_latch", // CloakLatch: stealth-cloak seal (not cloak panels)
    "smoke_latch", // SmokeLatch: smoke-screen seal (not smoke panels)
    "exfil_latch", // ExfilLatch: extraction-route seal (not exfil panels)
    "medevac_latch",  // MedevacLatch casualty extract — not medevac panels
    "flashbang_latch", // FlashbangLatch flashbang seal — not stun panels
    "rappel_latch", // RappelLatch rappel seal — not rappel panels
    "smoke_latch", // SmokeLatch smoke seal — not smoke panels
    "suppress_latch", // SuppressLatch: area-suppress seal (not suppress panels)
    "decoy_latch", // DecoyLatch: decoy/dummy seal (not decoy panels)
    "breachcharge_latch", // BreachchargeLatch: breaching charge seal (not demo panels)
    "intercept_latch", // InterceptLatch: intercept/cut-off seal (not intercept panels)
    "hackdoor_latch", // HackdoorLatch: door-hack seal (not hack panels)
    "evac_latch", // EvacLatch: civilian-evac seal (not evac panels)
    "drone_latch",  // DroneLatch recon-drone seal — not drone panels
    "signal_latch", // SignalLatch: flare/signal seal (not signal panels)
    "lockdown_latch", // LockdownLatch: area lockdown seal (not lockdown panels)
    "recon_latch",  // ReconLatch recon sweep seal — not recon panels
    "interrogate_latch", // InterrogateLatch: interrogate seal (not dialogue-force panels)
    "escort_latch", // EscortLatch: escort/protect seal (not escort panels)
    "fortify_latch", // FortifyLatch: barricade seal (not fortify panels)
    "holdout_latch", // HoldoutLatch: defend-wave seal (not holdout panels)
    "trap_latch",  // TrapLatch trap/place seal — not trap panels
    "ambush_latch", // AmbushLatch: ambush setup seal (not ambush AI panels)
    "resupply_latch", // ResupplyLatch: kit resupply seal (not resupply panels)
    "rally_latch",  // RallyLatch squad rally seal — not rally panels
    "extract_latch", // ExtractLatch: exfil seal (not extraction panels)
    "clear_latch", // ClearLatch: room clear seal (not CQB panels)
    "overwatch_latch", // OverwatchLatch: overwatch hold seal (not overwatch panels)
    "flank_latch",  // FlankLatch flank-route seal — not flank AI panels
    "takedown_latch", // TakedownLatch: stealth takedown seal (not stealth-kill panels)
    "cook_latch", // CookLatch: grenade cook seal (not grenade panels)
    "breach_latch", // BreachLatch: door breach seal (not breach panels)
    "snipe_latch", // SnipeLatch: long-range aim seal (not sniper panels)
    "shield_latch", // ShieldLatch: ballistic shield seal (not block panels)
    "plant_latch", // PlantLatch: plant/deploy seal (not deploy panels)
    "spot_latch", // SpotLatch: spot/callout seal (not ping panels)
    "burst_latch",  // BurstLatch burst-fire seal — not firemode panels
    "dive_latch", // DiveLatch: combat dive seal (not dive panels)
    "jam_latch", // JamLatch: weapon jam seal (not malfunction panels)
    "recover_latch", // RecoverLatch: get-up/recover seal (not stun panels)
    "quickswap_latch", // QuickswapLatch: quick-swap seal (not weapon-switch panels)
    "cover_fire_latch",  // CoverFireLatch suppress seal — not cover-fire panels
    "steady_latch", // SteadyLatch: steady-aim seal (not breath panels)
    "flinch_latch", // FlinchLatch: flinch/hitreact seal (not damage panels)
    "strafe_latch", // StrafeLatch: strafe seal (not move panels)
    "vault_up_latch",  // VaultUpLatch vault-up seal — not climb panels
    "stance_latch", // StanceLatch: combat stance seal (not pose panels)
    "peek_latch", // PeekLatch: lean/peek seal (not peek panels)
    "bait_latch", // BaitLatch: lure seal (not AI lure panels)
    "prone_latch",  // ProneLatch prone/crawl seal — not stance panels
    "holster_latch", // HolsterLatch: holster/draw seal (not equip panels)
    "ragdoll_latch", // RagdollLatch: ragdoll seal (not puppet panels)
    "rope_latch", // RopeLatch: rope swing seal (not swing panels)
    "blind_latch", // BlindLatch: blindfire seal (not hipfire panels)
    "finisher_latch", // FinisherLatch: finisher seal (not execute panels)
    "charge_latch", // ChargeLatch: charge/rush seal (not rush panels)
    "pin_latch",  // PinLatch pin/hold seal — not grapple panels
    "foot_latch", // FootLatch: footstep/surface seal (not surface panels)
    "distract_latch", // DistractLatch: distraction seal (not AI bait panels)
    "whistle_latch", // WhistleLatch whistle/call seal — not callout panels
    "counter_latch", // CounterLatch: counter/riposte seal (not combat panels)
    "scope_latch", // ScopeLatch: optic/scope seal (not optic panels)
    "kick_latch", // KickLatch: kick seal (not melee panels)
    "breath_latch", // BreathLatch: breath-hold seal (not stamina panels)
    "mantle_latch", // MantleLatch mantle/ledge seal — not vault/mantle panels
    "dual_latch", // DualLatch: dual-wield seal (not dual panels)
    "push_latch", // PushLatch: push/pull seal (not physics-interact panels)
    "flash_latch", // FlashLatch: flashlight seal (not light panels)
    "carry_latch", // CarryLatch: carry/pickup seal (not pickup panels)
    "wallrun_latch", // WallrunLatch wall-run seal — not parkour panels
    "zip_latch",  // ZipLatch: zipline seal (not cable panels)
    "roll_latch", // RollLatch: combat roll seal (not roll panels)
    "brace_latch", // BraceLatch: weapon brace seal (not stability panels)
    "hack_latch", // HackLatch: hack/breach seal (not minigame panels)
    "lean_latch", // LeanLatch cover lean seal — not lean/peek panels
    "slide_latch", // SlideLatch: combat slide seal (not slide panels)
    "scan_latch", // ScanLatch: scan/reveal seal (not reveal panels)
    "pierce_latch", // PierceLatch: pierce ammo seal (not penetration panels)
    "crouch_latch", // CrouchLatch crouch/prone seal — not stance panels
    "grapple_latch", // GrappleLatch: grapple/hook seal (not grapple/hook panels)
    "interact_latch", // InteractLatch: use/interact seal (not use panels)
    "throw_latch", // ThrowLatch: throw/lob seal (not projectile panels)
    "melee_latch", // MeleeLatch: melee strike seal (not melee/attack panels)
    "vault_latch", // VaultLatch vault-over seal — not vault/obstacle panels
    "sprint_latch", // SprintLatch: sprint/stamina seal (not stamina panels)
    "mark_latch", // MarkLatch: enemy mark/tag seal (not mark/tag panels)
    "heal_latch", // HealLatch: heal/revive seal (not health panels)
    "reload_latch", // ReloadLatch: reload/ammo seal (not reload/ammo panels)
    "lock_latch", // LockLatch target-lock seal — not lock-on panels
    "aim_latch",   // AimLatch: aim/ADS seal (not aim panels)
    "dash_latch", // DashLatch: dash/dodge seal (not dash/dodge panels)
    "glide_latch", // GlideLatch: glide/soar seal (not glide/flight panels)
    "trophy_latch", // TrophyLatch: achievement seal (not trophy panels)
    "spectate_latch", // SpectateLatch spectate seal — not spectator panels
    "parry_latch", // ParryLatch: parry/block seal (not combat panels)
    "climb_latch", // ClimbLatch: climb/mantle seal (not climb panels)
    "swim_latch", // SwimLatch: swim/dive seal (not swim/water panels)
    "codex_latch", // CodexLatch lore/codex seal — not encyclopedia panels
    "pet_latch",   // PetLatch: companion seal (not pet/companion panels)
    "bounty_latch", // BountyLatch: bounty/contract seal (not bounty panels)
    "stealth_latch", // StealthLatch: stealth seal (not stealth/detection panels)
    "travel_latch", // TravelLatch: fast-travel seal (not warp panels)
    "shop_latch", // ShopLatch vendor/shop seal — not shop/IAP panels
    "mount_latch", // MountLatch: ride/mount seal (not mount/ride panels)
    "camp_latch", // CampLatch: rest site seal (not camp/rest panels)
    "slot_latch", // SlotLatch: equipment slot seal (not equip panels)
    "toast_latch", // ToastLatch: toast seal (not notification/toast panels)
    "rank_latch", // RankLatch XP/rank seal — not progression panels
    "dock_latch",  // DockLatch: vehicle dock seal (not hangar/garage panels)
    "load_latch", // LoadLatch: loading screen seal (not splash panels)
    "farm_latch", // FarmLatch: gather node seal (not harvest/gather panels)
    "gate_latch", // GateLatch: progress gate seal (not checkpoint panels)
    "wave_latch", // WaveLatch encounter wave seal — not wave spawner panels
    "boost_latch", // BoostLatch: buff seal (not GameplayEffect/buff panels)
    "stash_latch", // StashLatch: stash/bank seal (not stash/bank panels)
    "combo_latch", // ComboLatch: combat combo seal (not Combo Graph panels)
    "radar_latch", // RadarLatch: proximity radar seal (not radar widgets)
    "trail_latch", // TrailLatch trail/breadcrumb seal — not trail renderer panels
    "hint_latch",  // HintLatch: tutorial/hint seal (not onboarding panels)
    "photo_latch", // PhotoLatch: photo-mode seal (not Photo Mode/screenshot panels)
    "ping_latch", // PingLatch: world ping seal (not UE/Unity ping widgets)
    "party_latch", // PartyLatch: squad seal (not Party / Lobby panels)
    "map_latch",   // MapLatch: minimap/marker seal (not minimap widgets)
    "emote_latch", // EmoteLatch gesture seal — not Emote/AnimEvent panels
    "build_latch", // BuildLatch: modular place seal (not Building/ProBuilder panels)
    "dialog_latch", // DialogLatch: branching dialogue seal (not Dialogue System panels)
    "crowd_latch", // CrowdLatch: crowd seal (not Mass/crowd panels)
    "match_latch", // MatchLatch: match session seal (not OSS / Lobby panels)
    "perk_latch", // PerkLatch progression seal — not skill tree/talent panels
    "replay_latch", // ReplayLatch: demo/replay seal (not DemoNet/Recorder panels)
    "cover_latch", // CoverLatch: cover stance seal (not UE/Unity cover panels)
    "weather_latch", // WeatherLatch: weather seal (not Sky/Weather panels)
    "trade_latch", // TradeLatch economy/trade seal — not UE Economy / Unity IAP
    "craft_latch", // CraftLatch: crafting recipe seal (not UE/Unity crafting panels)
    "ai_latch",   // AiLatch: NPC habit seal (not BT / NavMeshAgent panels)
    "loot_latch", // LootLatch: drop table seal (not UE/Unity loot panels)
    "zone_latch",  // ZoneLatch: streaming zone seal (not World Partition/Addressables)
    "cut_latch",  // CutLatch cutscene seal — not Sequencer/Timeline director panels
    "inv_latch",  // InvLatch: inventory/loadout seal (not UE/Unity inventory panels)
    "cam_latch",  // CamLatch: cinematic camera seal (not Sequencer/Cinemachine)
    "input_latch", // InputLatch: action map bind→hash (not Unity Input System / UE Enhanced Input)
    "save_latch", // SaveLatch: save/load slot seal (not UE SaveGame / PlayerPrefs)
    "quest_latch", // QuestLatch: objective seal (not UE/Unity quest panels)
    "market_latch", // MarketLatch marketplace import seal — not Asset Store/Fab panels
    "ecs_pack",   // EcsPack: ECS composition pack seal (not DOTS/Mass panels)
    "hud_bind",   // HudBind HUD data-bind digest — not UMG ViewModels / UI Toolkit
    "mat_latch",  // MatLatch: PBR material recipe seal (not Shader Graph / Material Editor)
    "line_latch", // LineLatch dialogue/VO bind+hash — not MetaHuman/Wave panels
    "job_latch",  // JobLatch: deferred job/schedule seal (not Unity Job / UE TaskGraph)
    "xr_latch",   // XrLatch XR session/bind seal — not OpenXR/XR Toolkit panels
    "mobile_host", // MobileHost: mobile package seal (not Unity/UE mobile packaging UI)
    "ship_artifact", // ShipArtifact publish digest beyond stub — not Hub/UBT
    "content_weave", // ContentWeave: one-shot art/audio/VFX/UI bind (not per-panel GenOps)
    "assist_apply", // AssistApply: execute AssistLatch stage chain (not Hub/Gauntlet)
    "slice_gate", // SliceGate: AAA vertical-slice acceptance (not UTF/Gauntlet panels)
    "studio_latch", // StudioLatch: AAA content director (not Editor/DCC boards)
    "genre_pack",  // GenrePack: AAA genre recipe kits (not Hub templates)
    "assist_latch", // AssistLatch AAA vertical-slice one-shot — not Hub/wizard checklists
    "fracture_latch", // FractureLatch: fracture/destruct seal (not Chaos Destruction)
    "host_pack",  // HostPack desktop host package seal — not UE packaged / Unity Hub
    "locale_latch", // LocaleLatch: string table bind+hash (not TextMeshPro panels)
    "pose_latch_plus", // PoseLatch++ extended joints beyond humanoid-8 (not Mecanim)
    "music_latch", // MusicLatch: adaptive music stem seal (not Quartz/MetaSounds)
    "foliage_latch", // FoliageLatch: scatter bind+hash (not UE Foliage paint)
    "pulse_latch", // PulseLatch: recorded 5k GPU FPS sample (not Nanite/ISM)
    "knee_seal", // KneeSeal: full-res highlight compress above 0.75 (not a curves panel). Measure pending.
    "morph_latch", // MorphLatch: morph/blendshape weights→hash (not Mecanim BlendShapes)
    "ship_latch", // ShipLatch publish/cook digest — not Hub/UBT panels
    "vfx_latch",  // VfxLatch: particle/VFX recipe→hash (not Niagara / VFX Graph)
    "soft_intent", // SoftIntent: soft-body/cloth recipe+hash (not Chaos cloth)
    "wheel_latch", // WheelLatch vehicle wheel contract+hash — not WheelCollider/Chaos Vehicle
    "bus_latch",  // BusLatch: audio bus mix seal (not AudioMixer/MetaSounds panels)
    "trace_digest", // TraceDigest: agent profile digest (not Insights/Tracy)
    "shader_intent", // sandboxed text→WGSL + hash (not Shader Graph)
    "ik_intent",  // IkIntent: bone goal+seal (not Control Rig)
    "beat_track", // BeatTrack: agent timeline/sequencer seal (not Timeline/Sequencer panels)
    "post_latch", // PostLatch post recipe+hash — not URP/UE PP volumes
    "cue_seal",   // CueSeal: procedural audio cue recipe→hash (not MetaSounds)
    "volume_intent", // VolumeIntent: volume/fog field+seal (not Niagara fog)
    "cover_on",
    "rank_on",
    "weather_on",
    "bounce_bake", // BounceField++ agent GI probe seal — NOT Lumen
    "wire_latch", // WireLatch: transport latch + CAL checksum (not NGO/EOS)
    "shade_seal", // ShadeSeal AO/contact recipe+hash — not GTAO/VSM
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
    "listener_latch", // ListenerLatch: 3D listener/attenuation seal (not AudioSource panels)
    "cook_seal", // CookSeal: asset cook/addressable digest (not Addressables/IoStore)
    "ability_seal", // AbilitySeal: GAS-class grant+hash (not GameplayAbilities panels)
    "host_seal", // HostSeal: headless ToolRuntime host digest (not UE dedicated panels)
    "root_seal", // RootSeal: locomotion root delta → hash (not AnimBP root motion)
    "lockstep_tick",
    "publish_replica", // CAL recovery delta (in-process bus)
    "net_sync",        // CAL production: command batch + checksum + interest delta
    "replay_commands", // CAL agent command replay + fidelity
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
    "ease_measure",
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
    fn cover_on_seals() {
        let mut rt = ToolRuntime::new();
        assert_eq!(rt.call("cover_on", serde_json::Value::Null).unwrap(), true);
        let commands = rt.call("command_log", json!({})).unwrap();
        assert_eq!(commands["size"], 1);
        assert_eq!(commands["entries"][0]["tool"], "cover_on");
        let after = rt.call("bb_get", json!({ "key": "session.cover" })).unwrap();
        assert_eq!(after["value"], "full");
        let seal = rt.call("cover_latch", json!({ "id": "player", "stance": "full", "facing": "north" })).unwrap();
        assert_eq!(seal["stance"], "full");
        assert_eq!(seal["cover_hash"], "a34d636d");
        assert!(rt.call("cover_on", json!({ "extra": true })).is_err());
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(!cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_cover_on"));
        assert!(cat["unverified_comparisons"].as_array().unwrap().iter().any(|v| v == "agent_cover_on"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn rank_on_seals() {
        let mut rt = ToolRuntime::new();
        assert_eq!(rt.call("rank_on", serde_json::Value::Null).unwrap(), true);
        let commands = rt.call("command_log", json!({})).unwrap();
        assert_eq!(commands["size"], 1);
        assert_eq!(commands["entries"][0]["tool"], "rank_on");
        let after = rt.call("bb_get", json!({ "key": "session.rank" })).unwrap();
        assert_eq!(after["value"], 1);
        let seal = rt.call("rank_latch", json!({ "owner": "player", "level": 1, "xp": 0 })).unwrap();
        assert_eq!(seal["level"], 1);
        assert_eq!(seal["rank_hash"], "5ba39eb7");
        assert!(rt.call("rank_on", json!({ "extra": true })).is_err());
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(!cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_rank_on"));
        assert!(cat["unverified_comparisons"].as_array().unwrap().iter().any(|v| v == "agent_rank_on"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn weather_on_seals() {
        let mut rt = ToolRuntime::new();
        assert_eq!(rt.call("weather_on", serde_json::Value::Null).unwrap(), true);
        let commands = rt.call("command_log", json!({})).unwrap();
        assert_eq!(commands["size"], 1);
        assert_eq!(commands["entries"][0]["tool"], "weather_on");
        let after = rt.call("bb_get", json!({ "key": "session.weather" })).unwrap();
        assert_eq!(after["value"], "clear");
        let seal = rt.call("weather_latch", json!({ "preset": "clear", "intensity": 0.0, "time_of_day": "day" })).unwrap();
        assert_eq!(seal["preset"], "clear");
        assert_eq!(seal["weather_hash"], "00064666");
        assert!(rt.call("weather_on", json!({ "extra": true })).is_err());
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(!cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_weather_on"));
        assert!(cat["unverified_comparisons"].as_array().unwrap().iter().any(|v| v == "agent_weather_on"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
    fn catalog_scenes_scorecard() {
        let mut rt = ToolRuntime::new();
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert_eq!(cat["scope"], "aether-runtime-v0");
        assert!(cat["wins_at"].as_array().unwrap().len() >= 5);
        assert!(cat["shipping_not_winning"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "photoreal"));
        assert!(!cat["loses_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "photoreal"));
        assert_eq!(cat["ecs"]["wedge"], "agent_compose_ecosystem");
        assert_eq!(cat["ecs"]["status"], "wins_at");
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ecs_catalog"));
        assert!(!cat["shipping_not_winning"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ecs_catalog"));

        let ecs = rt
            .call(
                "ecs_catalog",
                json!({ "section": "skills", "id": "knockable", "compact": false }),
            )
            .unwrap();
        assert_eq!(ecs["ok"], true);
        assert_eq!(ecs["skills"][0]["id"], "knockable");
        assert!(ecs["skills"][0]["steps"].as_array().unwrap().len() >= 2);

        let composed = rt
            .call("ecs_compose", json!({ "skill": "verify_mutate" }))
            .unwrap();
        assert_eq!(composed["ok"], true);
        assert!(composed["executed"].as_u64().unwrap() >= 5);

        let scenes = rt.call("list_scenes", json!({})).unwrap();
        let names = scenes["scenes"].as_array().unwrap();
        assert!(names.iter().any(|v| v == "atrium"));
        assert!(names.iter().any(|v| v == "arena"));

        let loaded = rt
            .call("load_scene", json!({ "name": "atrium" }))
            .unwrap();
        assert_eq!(loaded["loaded"], true);
        assert_eq!(loaded["entities"], 5);
        let obs = rt.call("observe", json!({ "compact": true })).unwrap();
        assert_eq!(obs["n"], 5);
        assert_eq!(obs["scene"], "atrium");
        assert_eq!(obs["mood"], "dusk");

        let sc = rt.call("scorecard", json!({})).unwrap();
        assert!(sc["verdict"].as_str().unwrap().contains("Completion bar met"));
        assert_eq!(sc["completion"]["done"], true);
        let photo = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "photoreal_rendering")
            .unwrap();
        assert_eq!(photo["aether"], 1.16);
        assert_eq!(photo["comparison_pending"], true);
        assert_eq!(photo["beats_all"], false);

        assert!(rt
            .call("load_scene", json!({ "name": "nope" }))
            .unwrap_err()
            .contains("unknown scene"));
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
    fn save_load_and_playtest_inject() {
        let mut rt = ToolRuntime::new();
        assert_eq!(
            rt.call("load_world", json!({})).unwrap()["loaded"],
            false
        );

        rt.call(
            "spawn",
            json!({ "kind": "orb", "x": 3.0, "z": -1.0 }),
        )
        .unwrap();
        let saved = rt.call("save_world", json!({})).unwrap();
        assert_eq!(saved["version"], 1);
        assert_eq!(saved["entity_count"], 1);

        rt.call("clear", json!({ "all": true })).unwrap();
        assert_eq!(rt.call("observe", json!({ "compact": true })).unwrap()["n"], 0);

        let loaded = rt.call("load_world", json!({})).unwrap();
        assert_eq!(loaded["loaded"], true);
        assert_eq!(loaded["entities"], 1);
        let obs = rt.call("observe", json!({ "compact": true })).unwrap();
        assert_eq!(obs["n"], 1);
        assert_eq!(obs["objects"][0]["name"], "orb");

        let key = rt
            .call("inject_key", json!({ "code": "KeyW", "down": true }))
            .unwrap();
        assert_eq!(key["code"], "KeyW");
        assert_eq!(key["down"], true);
        assert!(rt.injected_keys().contains("KeyW"));
        rt.call("inject_key", json!({ "code": "KeyW", "down": false }))
            .unwrap();
        assert!(!rt.injected_keys().contains("KeyW"));

        let look = rt
            .call("inject_look", json!({ "dx": 100.0, "dy": -50.0 }))
            .unwrap();
        assert_eq!(look["dx"], 100.0);
        // Camera default yaw 0.15 − 100 * 0.0022 = −0.07
        assert!((look["yaw"].as_f64().unwrap() + 0.07).abs() < 1e-3);

        let cap = rt.call("capture_frame", json!({ "max_width": 320 })).unwrap();
        assert_eq!(cap["ok"], false);
        assert_eq!(cap["max_width"], 320);
        assert!(cap["note"].as_str().unwrap().contains("observe"));
    }

    #[test]
    fn audio_and_asset_tools() {
        let mut rt = ToolRuntime::new();
        let snd = rt.call("sound", json!({ "name": "blip" })).unwrap();
        assert_eq!(snd["played"], "blip");
        assert_eq!(snd["audible"], false);

        let bus = rt
            .call("set_bus_gain", json!({ "channel": "sfx", "value": 0.4 }))
            .unwrap();
        assert!((bus["sfx"].as_f64().unwrap() - 0.4).abs() < 1e-6);

        let at = rt
            .call(
                "play_at",
                json!({ "name": "chime", "x": 1.0, "y": 2.0, "z": 3.0 }),
            )
            .unwrap();
        assert_eq!(at["played"], "chime");

        let sp = rt
            .call("spawn", json!({ "kind": "orb", "x": 0.0 }))
            .unwrap();
        let id = sp["id"].as_i64().unwrap();
        let mat = rt
            .call(
                "set_material",
                json!({ "id": id, "material": "gold_emit" }),
            )
            .unwrap();
        assert_eq!(mat["material"], "gold_emit");
        let anim = rt
            .call(
                "play_anim",
                json!({ "id": id, "clip": "spin", "speed": 1.5 }),
            )
            .unwrap();
        assert_eq!(anim["clip"], "spin");

        // Real URL: entity only, no clips.
        let gltf = rt
            .call(
                "load_gltf",
                json!({ "url": "/models/hero.glb", "y": 1.0 }),
            )
            .unwrap();
        assert_eq!(gltf["decoded"], false);
        assert!(gltf["clips"].as_array().unwrap().is_empty());
        assert!(rt
            .call(
                "play_gltf_clip",
                json!({ "id": gltf["id"], "clip": "idle" }),
            )
            .unwrap_err()
            .contains("no gltf clips"));

        // stub:// registers placeholder clips for graph authoring.
        let stub = rt
            .call(
                "load_gltf",
                json!({ "url": "stub://idle,walk" }),
            )
            .unwrap();
        let sid = stub["id"].as_i64().unwrap();
        assert_eq!(stub["clips"], json!(["idle", "walk"]));
        rt.call(
            "play_gltf_clip",
            json!({ "id": sid, "clip": "idle" }),
        )
        .unwrap();

        let graph = rt
            .call(
                "clip_graph_define",
                json!({
                    "id": sid,
                    "nodes": [
                        { "name": "Idle", "clip": "idle" },
                        { "name": "Walk", "clip": "walk" },
                        {
                            "name": "Locomotion",
                            "blend": { "a": "idle", "b": "walk", "param": "speed" }
                        }
                    ],
                    "edges": [
                        { "from": "Idle", "to": "Walk", "fade": 0.2 },
                        {
                            "from": "Idle",
                            "to": "Locomotion",
                            "fade": 0.15,
                            "when_param": "speed",
                            "when_gte": 0.3
                        }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(graph["ok"], true);
        assert_eq!(graph["state"]["current"], "Idle");

        let h0 = rt.call("world_hash", json!({})) .unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();
        let go = rt
            .call("clip_play", json!({ "id": sid, "node": "Walk" }))
            .unwrap();
        assert_eq!(go["state"]["current"], "Walk");
        let h1 = rt.call("world_hash", json!({})) .unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();
        assert_ne!(h0, h1, "clip_play must change world_hash");

        assert!(rt
            .call("clip_play", json!({ "id": sid, "node": "Idle" }))
            .unwrap_err()
            .contains("clip_play failed"));
        rt.call(
            "clip_play",
            json!({ "id": sid, "node": "Idle", "force": true }),
        )
        .unwrap();

        assert!(rt
            .call("clip_play", json!({ "id": sid, "node": "Locomotion" }))
            .unwrap_err()
            .contains("clip_play failed"));
        rt.call(
            "clip_blend",
            json!({ "id": sid, "param": "speed", "value": 0.5 }),
        )
        .unwrap();
        let loco = rt
            .call(
                "clip_play",
                json!({ "id": sid, "node": "Locomotion", "blend": 0.6 }),
            )
            .unwrap();
        assert_eq!(loco["state"]["current"], "Locomotion");

        // PoseSeal: compact recipe + joint seal beats AnimBP agent path.
        let stub2 = rt
            .call("load_gltf", json!({ "url": "stub://idle,walk,run" }))
            .unwrap();
        let pid = stub2["id"].as_i64().unwrap();
        let recipe = rt
            .call(
                "clip_recipe",
                json!({
                    "id": pid,
                    "recipe": "loco",
                    "idle": "idle",
                    "walk": "walk",
                    "run": "run",
                    "param": "speed"
                }),
            )
            .unwrap();
        assert_eq!(recipe["technique"], "pose_seal");
        assert!(recipe["author_tokens"].as_u64().unwrap() < 500);
        rt.call(
            "clip_blend",
            json!({ "id": pid, "param": "speed", "value": 0.7 }),
        )
        .unwrap();
        rt.call(
            "clip_play",
            json!({ "id": pid, "node": "Locomotion", "force": true }),
        )
        .unwrap();
        let seal = rt
            .call("pose_seal", json!({ "id": pid, "t": 0.33 }))
            .unwrap();
        assert_eq!(seal["ok"], true);
        assert!(seal["seal_us"].as_f64().unwrap() < 5_000.0);
        assert_eq!(seal["beats_unreal_095"], true);
        assert!(seal["pose_seal_index"].as_f64().unwrap() >= 0.96);
        assert!(seal["seal"]["pose_hash"].as_str().unwrap().len() == 8);
    }

    #[test]
    fn exfil_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "exfil_latch",
                json!({ "id": "lz1", "route": "roof", "cover": "smoke" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "exfil_latch");
        assert_eq!(out["not"], "ue_unity_exfil_panels");
        assert!(out["exfil_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_exfil_latch"));
    }
    #[test]
    fn decoy_latch_decoy_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "decoy_latch",
                json!({
                    "id": "d1",
                    "kind": "hologram",
                    "lifespan": "brief"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "decoy_latch");
        assert_eq!(out["not"], "ue_unity_decoy_panels");
        assert!(out["decoy_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_decoy_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn breachcharge_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "breachcharge_latch",
                json!({
                    "id": "wall_a",
                    "charge": "c4",
                    "delay": "short",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "breachcharge_latch");
        assert_eq!(out["not"], "ue_unity_demo_panels");
        assert_eq!(out["charge"], "c4");
        assert!(out["breachcharge_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breachcharge_latch"));
    }
    #[test]
    fn intercept_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "intercept_latch",
                json!({ "id": "route_b", "vector": "cut", "speed": "run" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "intercept_latch");
        assert_eq!(out["not"], "ue_unity_intercept_panels");
        assert!(out["intercept_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_intercept_latch"));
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_blender_connect"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_maya_connect"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn hackdoor_latch_hackdoor_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "hackdoor_latch",
                json!({
                    "id": "door_x",
                    "method": "spike",
                    "noise": "silent"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "hackdoor_latch");
        assert_eq!(out["not"], "ue_unity_hack_panels");
        assert!(out["hackdoor_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_hackdoor_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn evac_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "evac_latch",
                json!({ "id": "civ_1", "route": "alt", "urgency": "urgent" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "evac_latch");
        assert_eq!(out["not"], "ue_unity_evac_panels");
        assert!(out["evac_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_evac_latch"));
    }
    #[test]
    fn signal_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "signal_latch",
                json!({
                    "id": "lz_sig",
                    "kind": "flare",
                    "intent": "ally",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "signal_latch");
        assert_eq!(out["not"], "ue_unity_signal_panels");
        assert_eq!(out["kind"], "flare");
        assert!(out["signal_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_signal_latch"));
    }
    #[test]
    fn interrogate_latch_interrogate_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "interrogate_latch",
                json!({
                    "id": "captive_2",
                    "tone": "calm",
                    "leverage": "evidence"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "interrogate_latch");
        assert_eq!(out["not"], "ue_unity_dialogue_force_panels");
        assert!(out["interrogate_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_interrogate_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn escort_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "escort_latch",
                json!({ "id": "vip_1", "stance": "close", "range": "near" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "escort_latch");
        assert_eq!(out["not"], "ue_unity_escort_panels");
        assert!(out["escort_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_escort_latch"));
    }
    #[test]
    fn holdout_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "holdout_latch",
                json!({
                    "id": "roof_a",
                    "waves": "5",
                    "posture": "fortify",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "holdout_latch");
        assert_eq!(out["not"], "ue_unity_holdout_panels");
        assert_eq!(out["waves"], "5");
        assert!(out["holdout_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_holdout_latch"));
    }
    #[test]
    fn ambush_latch_ambush_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "ambush_latch",
                json!({
                    "id": "choke_1",
                    "setup": "L",
                    "trigger": "contact"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "ambush_latch");
        assert_eq!(out["not"], "ue_unity_ambush_ai_panels");
        assert!(out["ambush_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ambush_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn extract_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "extract_latch",
                json!({
                    "id": "lz_1",
                    "mode": "heli",
                    "risk": "hot",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "extract_latch");
        assert_eq!(out["not"], "ue_unity_extraction_panels");
        assert_eq!(out["mode"], "heli");
        assert!(out["extract_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_extract_latch"));
    }
    #[test]
    fn clear_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "clear_latch",
                json!({ "id": "room_b", "pattern": "pie", "pace": "normal" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "clear_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["clear_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_clear_latch"));
    }
    #[test]
    fn overwatch_latch_overwatch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "overwatch_latch",
                json!({
                    "id": "hall_ow",
                    "arc": "door",
                    "trigger": "sight"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "overwatch_latch");
        assert_eq!(out["not"], "ue_unity_overwatch_panels");
        assert!(out["overwatch_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_overwatch_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn cook_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "cook_latch",
                json!({
                    "id": "frag_1",
                    "fuse": "short",
                    "release": "lob",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "cook_latch");
        assert_eq!(out["not"], "ue_unity_grenade_panels");
        assert_eq!(out["fuse"], "short");
        assert!(out["cook_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cook_latch"));
    }
    #[test]
    fn breach_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "breach_latch",
                json!({ "id": "door_a", "method": "kick", "side": "latch" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "breach_latch");
        assert_eq!(out["not"], "ue_unity_breach_panels");
        assert!(out["breach_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breach_latch"));
    }
    #[test]
    fn snipe_latch_snipe_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "snipe_latch",
                json!({
                    "id": "yard_snipe",
                    "range": "long",
                    "hold": "brace"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "snipe_latch");
        assert_eq!(out["not"], "ue_sniper_unity_scope_panels");
        assert!(out["snipe_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_snipe_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn plant_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "plant_latch",
                json!({
                    "id": "yard_plant",
                    "item_key": "prop.mine",
                    "surface": "floor",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "plant_latch");
        assert_eq!(out["not"], "ue_placeable_unity_deploy_panels");
        assert_eq!(out["surface"], "floor");
        assert!(out["plant_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_plant_latch"));
    }
    #[test]
    fn spot_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "spot_latch",
                json!({ "id": "yard_spot", "target_key": "enemy.a", "urgency": "urgent" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "spot_latch");
        assert_eq!(out["not"], "ue_spot_unity_ping_panels");
        assert!(out["spot_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_spot_latch"));
    }
    #[test]
    fn dive_latch_dive_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "dive_latch",
                json!({
                    "id": "yard_dive",
                    "direction": "forward",
                    "land": "prone"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "dive_latch");
        assert_eq!(out["not"], "ue_dive_unity_dive_panels");
        assert!(out["dive_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dive_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn recover_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "recover_latch",
                json!({ "id": "yard_rec", "from": "stun", "speed": "fast" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "recover_latch");
        assert_eq!(out["not"], "ue_recover_unity_stun_panels");
        assert!(out["recover_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_recover_latch"));
    }
    #[test]
    fn quickswap_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "quickswap_latch",
                json!({
                    "id": "yard_qs",
                    "from_key": "w.pistol",
                    "to_key": "w.rifle",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "quickswap_latch");
        assert_eq!(out["not"], "ue_swap_unity_weapon_switch_panels");
        assert_eq!(out["from_key"], "w.pistol");
        assert!(out["quickswap_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_quickswap_latch"));
    }
    #[test]
    fn steady_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "steady_latch",
                json!({ "id": "yard_steady", "hold": "hold", "sway": "narrow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "steady_latch");
        assert_eq!(out["not"], "ue_steady_unity_breath_panels");
        assert!(out["steady_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_steady_latch"));
    }
    #[test]
    fn flinch_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "flinch_latch",
                json!({
                    "id": "yard_flinch",
                    "region": "torso",
                    "intensity": "medium",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "flinch_latch");
        assert_eq!(out["not"], "ue_hitreact_unity_damage_panels");
        assert_eq!(out["region"], "torso");
        assert!(out["flinch_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_flinch_latch"));
    }
    #[test]
    fn stance_latch_stance_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "stance_latch",
                json!({
                    "id": "yard_stance",
                    "pose": "aggressive",
                    "ready": "guard"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "stance_latch");
        assert_eq!(out["not"], "ue_stance_unity_pose_panels");
        assert!(out["stance_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stance_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn peek_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "peek_latch",
                json!({ "id": "peek1", "side": "left", "depth": "shallow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "peek_latch");
        assert_eq!(out["not"], "ue_unity_peek_panels");
        assert!(out["peek_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_peek_latch"));
    }
    #[test]
    fn bait_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "bait_latch",
                json!({
                    "id": "yard_bait",
                    "lure": "shiny",
                    "linger": "normal",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "bait_latch");
        assert_eq!(out["not"], "ue_bait_unity_ai_lure_panels");
        assert_eq!(out["lure"], "shiny");
        assert!(out["bait_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_bait_latch"));
    }
    #[test]
    fn ragdoll_latch_ragdoll_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "ragdoll_latch",
                json!({
                    "id": "yard_rag",
                    "mode": "full",
                    "blend": "smooth"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "ragdoll_latch");
        assert_eq!(out["not"], "ue_ragdoll_unity_puppet_panels");
        assert!(out["ragdoll_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ragdoll_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn rope_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "rope_latch",
                json!({
                    "id": "yard_rope",
                    "anchor_key": "anchor.a",
                    "swing": "arc",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "rope_latch");
        assert_eq!(out["not"], "ue_rope_unity_swing_panels");
        assert_eq!(out["swing"], "arc");
        assert!(out["rope_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_rope_latch"));
    }
    #[test]
    fn blind_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "blind_latch",
                json!({ "id": "yard_blind", "side": "over", "accuracy": "spread" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "blind_latch");
        assert_eq!(out["not"], "ue_blindfire_unity_hipfire_panels");
        assert!(out["blind_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_blind_latch"));
    }
    #[test]
    fn finisher_latch_finisher_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "finisher_latch",
                json!({
                    "id": "yard_fin",
                    "style": "stealth",
                    "from": "back"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "finisher_latch");
        assert_eq!(out["not"], "ue_finisher_unity_execute_panels");
        assert!(out["finisher_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_finisher_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn foot_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "foot_latch",
                json!({ "id": "yard_step", "surface": "stone", "weight": "normal" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "foot_latch");
        assert_eq!(out["not"], "ue_footstep_unity_surface_panels");
        assert!(out["foot_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_foot_latch"));
    }
    #[test]
    fn distract_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "distract_latch",
                json!({
                    "id": "yard_bait",
                    "bait": "noise",
                    "radius": "medium",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "distract_latch");
        assert_eq!(out["not"], "ue_distract_unity_ai_bait_panels");
        assert_eq!(out["bait"], "noise");
        assert!(out["distract_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_distract_latch"));
    }
    #[test]
    fn counter_latch_counter_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "counter_latch",
                json!({
                    "id": "yard_ctr",
                    "window": "normal",
                    "style": "riposte"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "counter_latch");
        assert_eq!(out["not"], "ue_counter_unity_combat_panels");
        assert!(out["counter_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_counter_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn kick_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "kick_latch",
                json!({
                    "id": "yard_kick",
                    "style": "front",
                    "power": "normal",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "kick_latch");
        assert_eq!(out["not"], "ue_kick_unity_melee_panels");
        assert_eq!(out["style"], "front");
        assert!(out["kick_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_kick_latch"));
    }
    #[test]
    fn breath_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "breath_latch",
                json!({ "id": "yard_dive", "mode": "hold", "capacity": "deep" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "breath_latch");
        assert_eq!(out["not"], "ue_breath_unity_stamina_panels");
        assert!(out["breath_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breath_latch"));
    }
    #[test]
    fn dual_latch_dual_wield_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "dual_latch",
                json!({
                    "id": "yard_dual",
                    "primary": "w.pistol",
                    "secondary": "w.knife"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "dual_latch");
        assert_eq!(out["not"], "ue_dualwield_unity_dual_panels");
        assert!(out["dual_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dual_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn push_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "push_latch",
                json!({
                    "id": "yard_push",
                    "target_key": "prop.crate",
                    "force": "shove",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "push_latch");
        assert_eq!(out["not"], "ue_push_unity_physics_interact_panels");
        assert_eq!(out["force"], "shove");
        assert!(out["push_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_push_latch"));
    }
    #[test]
    fn carry_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "carry_latch",
                json!({ "id": "yard_box", "item_key": "prop.crate", "grip": "two_hand" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "carry_latch");
        assert_eq!(out["not"], "ue_carry_unity_pickup_panels");
        assert!(out["carry_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_carry_latch"));
    }
    #[test]
    fn zip_latch_zipline_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "zip_latch",
                json!({
                    "id": "yard_zip",
                    "line_key": "line.a",
                    "speed": "normal"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "zip_latch");
        assert_eq!(out["not"], "ue_zipline_unity_cable_panels");
        assert!(out["zip_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_zip_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn roll_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "roll_latch",
                json!({
                    "id": "yard_roll",
                    "direction": "forward",
                    "recover": "fast",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "roll_latch");
        assert_eq!(out["not"], "ue_roll_unity_roll_panels");
        assert_eq!(out["direction"], "forward");
        assert!(out["roll_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_roll_latch"));
    }
    #[test]
    fn hack_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "hack_latch",
                json!({ "id": "yard_term", "target_key": "prop.term", "difficulty": "normal" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "hack_latch");
        assert_eq!(out["not"], "ue_hack_unity_minigame_panels");
        assert!(out["hack_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_hack_latch"));
    }
    #[test]
    fn slide_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "slide_latch",
                json!({
                    "id": "yard_knee",
                    "surface": "ground",
                    "length": "med",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "slide_latch");
        assert_eq!(out["not"], "ue_slide_unity_slide_panels");
        assert_eq!(out["surface"], "ground");
        assert!(out["slide_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_slide_latch"));
    }
    #[test]
    fn scan_latch_scan_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "scan_latch",
                json!({
                    "id": "yard_pulse",
                    "radius_key": "rad.near",
                    "filter": "enemy"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "scan_latch");
        assert_eq!(out["not"], "ue_scan_unity_reveal_panels");
        assert!(out["scan_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_scan_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn grapple_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "grapple_latch",
                json!({
                    "id": "yard_hook",
                    "anchor_key": "anchor.ledge",
                    "mode": "zip",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "grapple_latch");
        assert_eq!(out["not"], "ue_grapple_unity_hook_panels");
        assert_eq!(out["mode"], "zip");
        assert!(out["grapple_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_grapple_latch"));
    }
    #[test]
    fn throw_latch_throw_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "throw_latch",
                json!({
                    "id": "yard_nade",
                    "item_key": "item.grenade",
                    "arc": "lob"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "throw_latch");
        assert_eq!(out["not"], "ue_throw_unity_projectile_panels");
        assert!(out["throw_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_throw_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn melee_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "melee_latch",
                json!({
                    "id": "yard_slash",
                    "weapon_key": "wpn.blade",
                    "strike": "light",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "melee_latch");
        assert_eq!(out["not"], "ue_melee_unity_attack_panels");
        assert_eq!(out["strike"], "light");
        assert!(out["melee_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_melee_latch"));
    }
    #[test]
    fn heal_latch_heal_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "heal_latch",
                json!({
                    "id": "yard_med",
                    "target_key": "player.self",
                    "kind": "potion"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "heal_latch");
        assert_eq!(out["not"], "ue_heal_unity_health_panels");
        assert!(out["heal_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_heal_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn reload_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "reload_latch",
                json!({
                    "id": "yard_clip",
                    "weapon_key": "wpn.rifle",
                    "mode": "mag",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "reload_latch");
        assert_eq!(out["not"], "ue_reload_unity_ammo_panels");
        assert_eq!(out["mode"], "mag");
        assert!(out["reload_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_reload_latch"));
    }
    #[test]
    fn glide_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "glide_latch",
                json!({
                    "id": "yard_wings",
                    "wing_key": "wing.neon",
                    "lift": "soar",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "glide_latch");
        assert_eq!(out["not"], "ue_glide_unity_flight_panels");
        assert_eq!(out["lift"], "soar");
        assert!(out["glide_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_glide_latch"));
    }
    #[test]
    fn trophy_latch_achievement_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "trophy_latch",
                json!({
                    "id": "first_orb",
                    "trophy_key": "trophy.orb",
                    "rarity": "bronze"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "trophy_latch");
        assert_eq!(out["not"], "ue_achievements_unity_trophy_panels");
        assert!(out["trophy_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_trophy_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn swim_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "swim_latch",
                json!({
                    "id": "yard_pool",
                    "medium": "water",
                    "depth": "shallow",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "swim_latch");
        assert_eq!(out["not"], "ue_swim_unity_water_panels");
        assert_eq!(out["depth"], "shallow");
        assert!(out["swim_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_swim_latch"));
    }
    #[test]
    fn bounty_latch_contract_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "bounty_latch",
                json!({
                    "id": "orb_hunter",
                    "target_key": "npc.thief",
                    "reward_key": "reward.gem"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "bounty_latch");
        assert_eq!(out["not"], "ue_bounty_unity_contract_panels");
        assert!(out["bounty_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_bounty_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn travel_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "travel_latch",
                json!({
                    "id": "yard_hop",
                    "from_key": "zone.gate",
                    "to_key": "zone.neon",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "travel_latch");
        assert_eq!(out["not"], "ue_fast_travel_unity_warp_panels");
        assert_eq!(out["to_key"], "zone.neon");
        assert!(out["travel_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_travel_latch"));
    }
    #[test]
    fn camp_latch_rest_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "camp_latch",
                json!({ "id": "yard_rest", "services": "save,craft", "safe": true }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "camp_latch");
        assert_eq!(out["not"], "ue_camp_unity_rest_panels");
        assert!(out["camp_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_camp_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn slot_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "slot_latch",
                json!({
                    "owner": "player",
                    "slot": "weapon",
                    "item": "neon_blade",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "slot_latch");
        assert_eq!(out["not"], "ue_equipment_unity_equip_panels");
        assert_eq!(out["slot"], "weapon");
        assert!(out["slot_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_slot_latch"));
    }
    #[test]
    fn load_latch_screen_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "load_latch",
                json!({ "id": "boot", "tips": "tip_move,tip_ping", "style": "minimal" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "load_latch");
        assert_eq!(out["not"], "ue_loading_unity_splash_panels");
        assert!(out["load_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_load_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn farm_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "farm_latch",
                json!({
                    "id": "herb_a",
                    "resource": "neon_herb",
                    "respawn_s": 120,
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "farm_latch");
        assert_eq!(out["not"], "ue_harvest_unity_gather_panels");
        assert_eq!(out["respawn_s"], 120);
        assert!(out["farm_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_farm_latch"));
    }
    #[test]
    fn stash_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "stash_latch",
                json!({
                    "owner": "player",
                    "slots": 48,
                    "items": "orb,key",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "stash_latch");
        assert_eq!(out["not"], "ue_unity_stash_bank_panels");
        assert_eq!(out["slots"], 48);
        assert!(out["stash_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stash_latch"));
    }
    #[test]
    fn combo_latch_combat_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "combo_latch",
                json!({ "id": "light_3", "steps": "l,l,h", "window_ms": 400 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "combo_latch");
        assert_eq!(out["not"], "ue_combo_graph_unity_combo_panels");
        assert!(out["combo_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_combo_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn photo_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "photo_latch",
                json!({
                    "id": "shot_1",
                    "cam_hash": "cam_abc",
                    "grade": "neon",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "photo_latch");
        assert_eq!(out["not"], "ue_photo_mode_unity_screenshot_panels");
        assert_eq!(out["grade"], "neon");
        assert!(out["photo_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_photo_latch"));
    }
    #[test]
    fn ping_latch_marker_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "ping_latch",
                json!({ "kind": "loot", "target": "chest_a", "from": "player" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "ping_latch");
        assert_eq!(out["not"], "ue_unity_ping_widgets");
        assert!(out["ping_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ping_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn build_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "build_latch",
                json!({
                    "id": "wall_a",
                    "kit": "neon_kit",
                    "snap": "grid",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "build_latch");
        assert_eq!(out["not"], "ue_building_probuilder_panels");
        assert_eq!(out["snap"], "grid");
        assert!(out["build_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_build_latch"));
    }
    #[test]
    fn dialog_latch_graph_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "dialog_latch",
                json!({
                    "id": "intro",
                    "nodes": "greet,choice_a,choice_b,end",
                    "start": "greet"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "dialog_latch");
        assert_eq!(out["not"], "ue_unity_dialogue_panels");
        assert!(out["dialog_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dialog_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn replay_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "replay_latch",
                json!({
                    "id": "run_1",
                    "tick_start": 0,
                    "tick_end": 1200,
                    "checksum": "ck_abc",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "replay_latch");
        assert_eq!(out["not"], "ue_demonet_unity_recorder_panels");
        assert_eq!(out["tick_end"], 1200);
        assert!(out["replay_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_replay_latch"));
    }
    #[test]
    fn cover_latch_stance_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "cover_latch",
                json!({ "id": "crate_a", "stance": "half", "facing": "north" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "cover_latch");
        assert_eq!(out["not"], "ue_unity_cover_panels");
        assert!(out["cover_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cover_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn craft_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "craft_latch",
                json!({
                    "id": "medkit",
                    "inputs": "cloth,herb",
                    "output": "medkit_item",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "craft_latch");
        assert_eq!(out["not"], "ue_unity_crafting_panels");
        assert_eq!(out["output"], "medkit_item");
        assert!(out["craft_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_craft_latch"));
    }
    #[test]
    fn loot_latch_table_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "loot_latch",
                json!({ "id": "chest_a", "drops": "orb:0.5,key:0.1", "seed": 42 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "loot_latch");
        assert_eq!(out["not"], "ue_unity_loot_panels");
        assert!(out["loot_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_loot_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn inv_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "inv_latch",
                json!({
                    "owner": "player",
                    "items": "orb,key,medkit",
                    "capacity": 24,
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "inv_latch");
        assert_eq!(out["not"], "ue_unity_inventory_panels");
        assert_eq!(out["capacity"], 24);
        assert!(out["inv_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_inv_latch"));
    }
    #[test]
    fn input_latch_action_map() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "input_latch",
                json!({
                    "map_id": "player",
                    "actions": "move,jump,fire",
                    "device": "gamepad"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "input_latch");
        assert_eq!(out["not"], "unity_input_system_enhanced_input_panels");
        assert!(out["input_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_input_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn save_latch_seal_and_load() {
        let mut rt = ToolRuntime::new();
        let sealed = rt
            .call(
                "save_latch",
                json!({
                    "op": "seal",
                    "slot": "slot_0",
                    "world_digest": "wh_abc",
                    "version": "1",
                }),
            )
            .unwrap();
        assert_eq!(sealed["ok"], true);
        assert_eq!(sealed["technique"], "save_latch");
        assert_eq!(sealed["not"], "ue_savegame_playerprefs_panels");
        let sh = sealed["save_hash"].as_str().unwrap().to_string();
        assert!(sh.len() >= 8);
        let loaded = rt
            .call(
                "save_latch",
                json!({ "op": "load", "slot": "slot_0", "save_hash": sh }),
            )
            .unwrap();
        assert_eq!(loaded["ok"], true);
        assert_eq!(loaded["technique"], "save_latch");
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_save_latch"));
    }
    #[test]
    fn slice_gate_accept_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "slice_gate",
                json!({
                    "title": "Neon Yard",
                    "goal_ok": true,
                    "critic_ok": true,
                    "digest_budget": 4096
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "slice_gate");
        assert_eq!(out["not"], "utf_gauntlet_panels");
        assert_eq!(out["accepted"], true);
        assert_eq!(out["aaa_easy"], true);
        assert!(out["slice_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_slice_gate"));
    }
    #[test]
    fn studio_latch_aaa_director() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "studio_latch",
                json!({
                    "title": "Neon Yard",
                    "pillars": ["art", "audio", "vfx", "ui", "net", "levels"],
                    "budget_tokens": 50000
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "studio_latch");
        assert_eq!(out["not"], "editor_production_board");
        assert_eq!(out["aaa_easy"], true);
        assert!(out["studio_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_studio_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_game_build"));
    }
    #[test]
    fn music_latch_stem_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "music_latch",
                json!({ "id": "combat", "stems": ["drums", "bass"], "intensity": 0.7 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "music_latch");
        assert_eq!(out["not"], "quartz_metasounds");
        assert_eq!(out["stem_count"], 2);
        assert!(out["music_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_music_latch"));
    }
    #[test]
    fn morph_latch_weight_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "morph_latch",
                json!({ "id": "face", "weights": { "smile": 0.5, "blink": 1.0 } }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "morph_latch");
        assert_eq!(out["not"], "mecanim_blendshapes");
        assert!(out["morph_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_morph_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pose_seal"));
    }
    #[test]
    fn bus_latch_mix_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call("bus_latch", json!({ "bus": "sfx", "gain_db": -3.0 }))
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "bus_latch");
        assert_eq!(out["not"], "audio_mixer");
        assert!(out["bus_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_bus_latch"));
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
    fn cue_seal_recipe_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "cue_seal",
                json!({ "cue_id": "blip", "freq_hz": 880.0, "dur_ms": 120 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "cue_seal");
        assert_eq!(out["not"], "metasounds");
        assert!(out["cue_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cue_seal"));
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_root_seal"));
    }

    #[test]
    fn trace_digest_profile_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "trace_digest",
                json!({ "frame_ms": 8.3, "draw_calls": 420 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "trace_digest");
        assert_eq!(out["not"], "ue_insights");
        assert!(out["trace_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_trace_digest"));
    }

    #[test]
    fn vfx_latch_recipe_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "vfx_latch",
                json!({ "cue": "spark_burst", "count": 128, "lifetime_ms": 900 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "vfx_latch");
        assert_eq!(out["not"], "niagara");
        assert!(out["vfx_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_vfx_latch"));
    }

    #[test]
    fn foliage_latch_scatter_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "foliage_latch",
                json!({ "id": "grove", "species": "pine", "count": 128, "seed": 7 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "foliage_latch");
        assert_eq!(out["not"], "ue_foliage_paint");
        assert!(out["foliage_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_foliage_latch"));
    }

    #[test]
    fn pose_latch_plus_extended_joints_not_mecanim() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "pose_latch_plus",
                json!({
                    "id": "hero",
                    "joints": ["spine", "neck", "head", "jaw", "eye_L"]
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "pose_latch_plus");
        assert_eq!(out["not"], "mecanim");
        assert_eq!(out["joint_count"], 5);
        assert!(out["pose_plus_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pose_latch_plus"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pose_seal"));
    }

    #[test]
    fn locale_latch_string_table_bind() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "locale_latch",
                json!({
                    "locale": "en",
                    "entries": { "ui.start": "Start", "ui.quit": "Quit" }
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "locale_latch");
        assert_eq!(out["not"], "tmp_localization_panel");
        assert!(out["locale_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_locale_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "digest_world_memory"));
    }

    #[test]
    fn fracture_latch_recipe_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "fracture_latch",
                json!({ "id": "crate", "pieces": 8, "seed": 42 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "fracture_latch");
        assert_eq!(out["not"], "chaos_destruction");
        assert!(out["fracture_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_fracture_latch"));
    }

    #[test]
    fn genre_pack_bind_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "genre_pack",
                json!({ "genre": "action", "kit_version": "1" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "genre_pack");
        assert_eq!(out["not"], "hub_project_template");
        assert_eq!(out["aaa_easy"], true);
        assert!(out["genre_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_genre_pack"));
    }

    #[test]
    fn assist_apply_stage_chain() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "assist_apply",
                json!({
                    "assist_hash": "assist_abc",
                    "stage_digests": ["p1", "g1", "f1", "c1", "t1", "s1"],
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "assist_apply");
        assert_eq!(out["not"], "hub_wizard_gauntlet");
        assert_eq!(out["aaa_easy"], true);
        assert_eq!(out["stage_count"], 6);
        assert!(out["apply_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_assist_apply"));
    }

    #[test]
    fn content_weave_batch() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "content_weave",
                json!({
                    "title": "Neon Yard",
                    "channels": ["art", "audio", "vfx", "ui"],
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "content_weave");
        assert_eq!(out["not"], "per_panel_genops");
        assert_eq!(out["aaa_easy"], true);
        assert!(out["weave_hash"].as_str().unwrap().len() >= 8);
        assert_eq!(out["channels"].as_array().unwrap().len(), 4);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_content_weave"));
    }

    #[test]
    fn mobile_host_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "mobile_host",
                json!({ "os": "android", "abi": "arm64", "version": "0.1.0" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "mobile_host");
        assert_eq!(out["not"], "unity_mobile_ue_package");
        assert_eq!(out["os"], "android");
        assert!(out["mobile_host_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mobile_host"));
    }

    #[test]
    fn job_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "job_latch",
                json!({
                    "id": "frame_post",
                    "deps": ["physics", "anim"],
                    "priority": 3,
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "job_latch");
        assert_eq!(out["not"], "unity_job_ue_taskgraph");
        assert_eq!(out["dep_count"], 2);
        assert!(out["job_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_job_latch"));
    }

    #[test]
    fn mat_latch_bind() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "mat_latch",
                json!({
                    "id": "neon_metal",
                    "base_color": "#33ffcc",
                    "roughness": 0.25,
                    "metallic": 0.8,
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "mat_latch");
        assert_eq!(out["not"], "shader_graph_material_editor");
        assert!(out["mat_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mat_latch"));
    }

    #[test]
    fn ecs_pack_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "ecs_pack",
                json!({
                    "id": "combatant",
                    "components": ["Transform", "Velocity", "Health"],
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "ecs_pack");
        assert_eq!(out["not"], "dots_mass_panels");
        assert_eq!(out["component_count"], 3);
        assert!(out["ecs_pack_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ecs_pack"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ecs_catalog"));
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
        assert_eq!(out["not"], "ue_quest_unity_quest_panels");
        assert!(out["quest_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_quest_latch"));
    }

    #[test]
    fn cam_latch_bind() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "cam_latch",
                json!({
                    "id": "hero_orbit",
                    "mode": "orbit",
                    "look_at": "player",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "cam_latch");
        assert_eq!(out["not"], "sequencer_cinemachine_panels");
        assert_eq!(out["mode"], "orbit");
        assert!(out["cam_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cam_latch"));
    }

    #[test]
    fn zone_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "zone_latch",
                json!({ "id": "yard_a", "neighbors": "yard_b,alley", "lod": 1 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "zone_latch");
        assert_eq!(out["not"], "world_partition_addressables_panels");
        assert!(out["zone_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_zone_latch"));
    }

    #[test]
    fn ai_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "ai_latch",
                json!({
                    "id": "guard_1",
                    "habit": "patrol",
                    "target": "yard_loop",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "ai_latch");
        assert_eq!(out["not"], "ue_behavior_tree_navmeshagent_panels");
        assert_eq!(out["habit"], "patrol");
        assert!(out["ai_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ai_latch"));
    }

    #[test]
    fn weather_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "weather_latch",
                json!({ "preset": "rain", "intensity": 0.6, "time_of_day": "dusk" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "weather_latch");
        assert_eq!(out["not"], "ue_sky_unity_weather_panels");
        assert!(out["weather_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_weather_latch"));
    }

    #[test]
    fn crowd_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "crowd_latch",
                json!({ "zone": "plaza", "count": 200, "habit": "wander" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "crowd_latch");
        assert_eq!(out["not"], "ue_mass_unity_crowd_panels");
        assert!(out["crowd_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_crowd_latch"));
    }

    #[test]
    fn map_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "map_latch",
                json!({ "id": "world", "markers": "yard,orb,exit", "zoom": 2.0 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "map_latch");
        assert_eq!(out["not"], "ue_unity_minimap_widgets");
        assert!(out["map_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_map_latch"));
    }

    #[test]
    fn hint_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "hint_latch",
                json!({ "id": "move_hint", "text_key": "ui.move", "trigger": "enter" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "hint_latch");
        assert_eq!(out["not"], "ue_tutorial_unity_onboarding_panels");
        assert!(out["hint_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_hint_latch"));
    }

    #[test]
    fn boost_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "boost_latch",
                json!({ "id": "sprint", "effect": "speed", "duration_s": 12.0 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "boost_latch");
        assert_eq!(out["not"], "ue_gameplay_effect_unity_buff_panels");
        assert!(out["boost_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_boost_latch"));
    }

    #[test]
    fn dock_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "dock_latch",
                json!({ "id": "garage_1", "vehicle": "hover_bike", "berth": "b2" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "dock_latch");
        assert_eq!(out["not"], "ue_hangar_unity_garage_panels");
        assert!(out["dock_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dock_latch"));
    }

    #[test]
    fn mount_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "mount_latch",
                json!({ "id": "neon_bike", "mount_key": "mount.hover", "gait": "gallop" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "mount_latch");
        assert_eq!(out["not"], "ue_mount_unity_ride_panels");
        assert!(out["mount_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mount_latch"));
    }

    #[test]
    fn pet_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "pet_latch",
                json!({ "id": "neon_fox", "species_key": "pet.fox", "bond": "loyal" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "pet_latch");
        assert_eq!(out["not"], "ue_pet_unity_companion_panels");
        assert!(out["pet_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pet_latch"));
    }

    #[test]
    fn parry_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "parry_latch",
                json!({ "id": "yard_guard", "window_ms": 120, "result": "parry" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "parry_latch");
        assert_eq!(out["not"], "ue_parry_unity_block_panels");
        assert!(out["parry_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_parry_latch"));
    }

    #[test]
    fn aim_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "aim_latch",
                json!({ "id": "yard_rifle", "zoom": "ads", "stance": "crouch" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "aim_latch");
        assert_eq!(out["not"], "ue_aim_unity_ads_panels");
        assert!(out["aim_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_aim_latch"));
    }

    #[test]
    fn sprint_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "sprint_latch",
                json!({ "id": "yard_run", "gait": "sprint", "stamina_key": "stat.stamina" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "sprint_latch");
        assert_eq!(out["not"], "ue_sprint_unity_stamina_panels");
        assert!(out["sprint_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_sprint_latch"));
    }

    #[test]
    fn pack_seal_multi_engine_and_gen_ops() {
        let mut rt = ToolRuntime::new();
        let sealed = rt
            .call(
                "pack_seal",
                json!({
                    "license_ack": true,
                    "packs": [
                        { "source": "pack://gltf/hero", "format": "gltf", "spawn": true },
                        { "source": "pack://gltf/prop", "format": "glb", "engine": "godot", "spawn": true },
                        { "source": "a.fbx", "format": "fbx", "content": "; FBX\nModel::X {\n}\n", "spawn": true }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(sealed["technique"], "pack_seal");
        assert!(sealed["latched"].as_u64().unwrap() >= 3);
        assert_eq!(sealed["beats_unity7"], true);
        assert!(sealed["pack_seal_index"].as_f64().unwrap() >= 0.90);
        assert!(sealed["world_hash"].as_str().unwrap().len() >= 8);

        let gen = rt
            .call(
                "gen_seal",
                json!({
                    "ops": [
                        { "op": "mesh", "recipe": "box" },
                        { "op": "vfx", "recipe": "fountain" },
                        { "op": "sfx", "recipe": "blip" },
                        { "op": "hud", "recipe": "score" }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(gen["technique"], "gen_ops");
        assert!(gen["ops"].as_u64().unwrap() >= 4);
        assert_eq!(gen["beats_unity_generators"], true);
        assert!(gen["gen_ops_index"].as_f64().unwrap() >= 0.90);
        assert!(gen["world_hash"].as_str().unwrap().len() >= 8);

        let soft = rt
            .call(
                "soft_intent",
                json!({
                    "id": "cape",
                    "particles": 64,
                    "stiffness": 0.4
                }),
            )
            .unwrap();
        assert_eq!(soft["technique"], "soft_intent");
        assert_eq!(soft["ok"], true);
        assert_eq!(soft["not"], "chaos_cloth");
        assert!(soft["soft_hash"].as_str().unwrap().len() >= 8);
        assert!(soft["soft_intent_index"].as_f64().unwrap() >= 0.90);

        let sh = rt
            .call("shader_intent", json!({ "intent": "teal glass fresnel" }))
            .unwrap();
        assert_eq!(sh["ok"], true);
        assert_eq!(sh["sandboxed"], true);
        assert_eq!(sh["not"], "shader_graph");
        assert!(rt
            .call("shader_intent", json!({ "intent": "while true glow" }))
            .unwrap_err()
            .contains("refused"));

        let ik = rt
            .call(
                "ik_intent",
                json!({
                    "id": "hero",
                    "bone": "hand_r",
                    "x": 0.5,
                    "y": 1.2,
                    "z": -0.1
                }),
            )
            .unwrap();
        assert_eq!(ik["technique"], "ik_intent");
        assert_eq!(ik["ok"], true);
        assert_eq!(ik["not"], "control_rig");
        assert!(ik["ik_hash"].as_str().unwrap().len() >= 8);
        assert!(ik["ik_intent_index"].as_f64().unwrap() >= 0.90);

        let vol = rt
            .call(
                "volume_intent",
                json!({
                    "density": 0.35,
                    "height_m": 40.0,
                    "r": 0.6,
                    "g": 0.7,
                    "b": 0.8
                }),
            )
            .unwrap();
        assert_eq!(vol["technique"], "volume_intent");
        assert_eq!(vol["ok"], true);
        assert_eq!(vol["not"], "niagara_fog");
        assert!(vol["volume_hash"].as_str().unwrap().len() >= 8);
        assert!(vol["volume_intent_index"].as_f64().unwrap() >= 0.90);

        let ht = rt
            .call(
                "height_stamp",
                json!({
                    "width": 16,
                    "depth": 16,
                    "peak_cm": 120,
                    "cx": 8,
                    "cz": 8,
                    "radius": 4
                }),
            )
            .unwrap();
        assert_eq!(ht["technique"], "height_intent");
        assert_eq!(ht["ok"], true);
        assert!(ht["field_hash"].as_str().unwrap().len() >= 8);
        assert!(ht["height_intent_index"].as_f64().unwrap() >= 0.90);

        let wl = rt
            .call("wire_latch", json!({ "peers": 2, "payload": "tick:1" }))
            .unwrap();
        assert_eq!(wl["technique"], "wire_latch");
        assert_eq!(wl["ok"], true);
        assert_eq!(wl["cal"], true);
        assert_eq!(wl["not"], "ngo_eos_panel");
        assert!(wl["checksum"].as_str().unwrap().len() >= 8);
        assert!(wl["wire_latch_index"].as_f64().unwrap() >= 0.90);
    }



    #[test]
    fn smoke_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "smoke_latch",
                json!({ "id": "t1", "density": "thick", "drift": "light" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_smoke_panels");
        assert_eq!(out["technique"], "smoke_latch");
        assert!(out["smoke_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT.iter().any(|v| *v == "agent_smoke_latch"));
    }

    #[test]
    fn rappel_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "rappel_latch",
                json!({ "id": "r1", "height": "mid", "speed": "controlled" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_rappel_panels");
        assert_eq!(out["technique"], "rappel_latch");
        assert!(out["rappel_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT.iter().any(|v| *v == "agent_rappel_latch"));
    }

    #[test]
    fn flashbang_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "flashbang_latch",
                json!({ "id": "fb1", "power": "standard", "fuse": "short" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_stun_panels");
        assert_eq!(out["technique"], "flashbang_latch");
        assert!(out["flashbang_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_flashbang_latch"));
    }

    #[test]
    fn medevac_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "medevac_latch",
                json!({ "id": "cas_2", "carry": "litter", "priority": "urgent" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_medevac_panels");
        assert_eq!(out["technique"], "medevac_latch");
        assert!(out["medevac_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_medevac_latch"));
    }

    #[test]
    fn suppress_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "suppress_latch",
                json!({ "id": "alley", "volume": "lane", "duration": "sustained" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "suppress_latch");
        assert_eq!(out["not"], "ue_unity_suppress_panels");
        assert_eq!(out["volume"], "lane");
        assert!(out["suppress_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_suppress_latch"));
    }

    #[test]
    fn drone_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "drone_latch",
                json!({ "id": "uav_1", "flight": "orbit", "feed": "thermal" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_drone_panels");
        assert_eq!(out["technique"], "drone_latch");
        assert!(out["drone_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_drone_latch"));
    }

    #[test]
    fn lockdown_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "lockdown_latch",
                json!({ "id": "wing_c", "scope": "floor", "level": "hard" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "lockdown_latch");
        assert_eq!(out["not"], "ue_unity_lockdown_panels");
        assert_eq!(out["scope"], "floor");
        assert!(out["lockdown_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_lockdown_latch"));
    }

    #[test]
    fn recon_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "recon_latch",
                json!({ "id": "sector_a", "path": "loop", "stealth": "ghost" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_recon_panels");
        assert_eq!(out["technique"], "recon_latch");
        assert!(out["recon_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_recon_latch"));
    }

    #[test]
    fn fortify_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "fortify_latch",
                json!({ "id": "window_1", "piece": "board", "strength": "medium" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "fortify_latch");
        assert_eq!(out["not"], "ue_unity_fortify_panels");
        assert_eq!(out["piece"], "board");
        assert!(out["fortify_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_fortify_latch"));
    }

    #[test]
    fn trap_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "trap_latch",
                json!({ "id": "door_trap", "kind": "claymore", "arm": "trip" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_trap_panels");
        assert_eq!(out["technique"], "trap_latch");
        assert!(out["trap_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_trap_latch"));
    }

    #[test]
    fn resupply_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "resupply_latch",
                json!({ "id": "box_2", "kit": "ammo", "source": "crate" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "resupply_latch");
        assert_eq!(out["not"], "ue_unity_resupply_panels");
        assert_eq!(out["kit"], "ammo");
        assert!(out["resupply_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_resupply_latch"));
    }

    #[test]
    fn rally_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "rally_latch",
                json!({ "id": "point_r", "form": "tight", "hold": "hold" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_rally_panels");
        assert_eq!(out["technique"], "rally_latch");
        assert!(out["rally_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_rally_latch"));
    }

    #[test]
    fn flank_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "flank_latch",
                json!({ "id": "yard_flank", "side": "left", "pace": "jog" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_flank_ai_panels");
        assert_eq!(out["technique"], "flank_latch");
        assert!(out["flank_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_flank_latch"));
    }

    #[test]
    fn takedown_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "takedown_latch",
                json!({ "id": "guard_3", "approach": "rear", "lethal": "nonlethal" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "takedown_latch");
        assert_eq!(out["not"], "ue_unity_stealth_kill_panels");
        assert_eq!(out["approach"], "rear");
        assert!(out["takedown_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_takedown_latch"));
    }

    #[test]
    fn shield_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "shield_latch",
                json!({ "id": "yard_shield", "raise": "up", "angle": "front" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "shield_latch");
        assert_eq!(out["not"], "ue_shield_unity_block_panels");
        assert_eq!(out["raise"], "up");
        assert!(out["shield_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_shield_latch"));
    }

    #[test]
    fn burst_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "burst_latch",
                json!({ "id": "yard_burst", "count": "3", "cadence": "tight" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_burst_unity_firemode_panels");
        assert_eq!(out["technique"], "burst_latch");
        assert!(out["burst_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_burst_latch"));
    }

    #[test]
    fn jam_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "jam_latch",
                json!({ "id": "yard_jam", "severity": "soft", "clear": "rack" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "jam_latch");
        assert_eq!(out["not"], "ue_jam_unity_malfunction_panels");
        assert_eq!(out["clear"], "rack");
        assert!(out["jam_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_jam_latch"));
    }

    #[test]
    fn cover_fire_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "cover_fire_latch",
                json!({ "id": "yard_cf", "zone_key": "zone.a", "density": "heavy" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_suppress_unity_cover_fire_panels");
        assert_eq!(out["technique"], "cover_fire_latch");
        assert!(out["cover_fire_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_cover_fire_latch"));
    }

    #[test]
    fn strafe_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "strafe_latch",
                json!({ "id": "yard_strafe", "side": "left", "pace": "run" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "strafe_latch");
        assert_eq!(out["not"], "ue_strafe_unity_move_panels");
        assert_eq!(out["side"], "left");
        assert!(out["strafe_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_strafe_latch"));
    }

    #[test]
    fn vault_up_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "vault_up_latch",
                json!({ "id": "yard_vu", "ledge_key": "ledge.b", "speed": "fast" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_vault_unity_climb_panels");
        assert_eq!(out["technique"], "vault_up_latch");
        assert!(out["vault_up_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_vault_up_latch"));
    }

    #[test]
    fn prone_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "prone_latch",
                json!({ "id": "yard_prone", "posture": "down", "crawl": "slow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_prone_unity_stance_panels");
        assert_eq!(out["technique"], "prone_latch");
        assert!(out["prone_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_prone_latch"));
    }

    #[test]
    fn holster_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "holster_latch",
                json!({ "id": "yard_holster", "weapon_key": "w.rifle", "action": "draw" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "holster_latch");
        assert_eq!(out["not"], "ue_holster_unity_equip_panels");
        assert_eq!(out["action"], "draw");
        assert!(out["holster_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_holster_latch"));
    }

    #[test]
    fn charge_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "charge_latch",
                json!({ "id": "yard_rush", "distance": "medium", "impact": "hard" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "charge_latch");
        assert_eq!(out["not"], "ue_charge_unity_rush_panels");
        assert_eq!(out["distance"], "medium");
        assert!(out["charge_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_charge_latch"));
    }

    #[test]
    fn pin_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "pin_latch",
                json!({ "id": "yard_pin", "hold": "ground", "escape": "timing" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_pin_unity_grapple_panels");
        assert_eq!(out["technique"], "pin_latch");
        assert!(out["pin_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_pin_latch"));
    }

    #[test]
    fn whistle_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "whistle_latch",
                json!({ "id": "yard_call", "call": "short", "range": "mid" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_whistle_unity_callout_panels");
        assert_eq!(out["technique"], "whistle_latch");
        assert!(out["whistle_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_whistle_latch"));
    }

    #[test]
    fn scope_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "scope_latch",
                json!({ "id": "yard_scope", "zoom": "4x", "reticle": "dot" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "scope_latch");
        assert_eq!(out["not"], "ue_scope_unity_optic_panels");
        assert_eq!(out["zoom"], "4x");
        assert!(out["scope_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_scope_latch"));
    }

    #[test]
    fn mantle_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "mantle_latch",
                json!({ "id": "yard_mantle", "ledge_key": "ledge.a", "height": "mid" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_mantle_unity_vault_panels");
        assert_eq!(out["technique"], "mantle_latch");
        assert!(out["mantle_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_mantle_latch"));
    }

    #[test]
    fn flash_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "flash_latch",
                json!({ "id": "yard_flash", "power": "high", "color": "white" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "flash_latch");
        assert_eq!(out["not"], "ue_flashlight_unity_light_panels");
        assert_eq!(out["power"], "high");
        assert!(out["flash_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_flash_latch"));
    }

    #[test]
    fn wallrun_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "wallrun_latch",
                json!({ "id": "yard_wr", "wall_key": "prop.wall", "side": "left" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_wallrun_unity_parkour_panels");
        assert_eq!(out["technique"], "wallrun_latch");
        assert!(out["wallrun_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_wallrun_latch"));
    }

    #[test]
    fn brace_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "brace_latch",
                json!({ "id": "yard_rest", "support": "wall", "stability": "steady" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "brace_latch");
        assert_eq!(out["not"], "ue_brace_unity_stability_panels");
        assert_eq!(out["support"], "wall");
        assert!(out["brace_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_brace_latch"));
    }

    #[test]
    fn lean_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "lean_latch",
                json!({ "id": "yard_peek", "side": "left", "amount": "peek" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_lean_unity_peek_panels");
        assert_eq!(out["technique"], "lean_latch");
        assert!(out["lean_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_lean_latch"));
    }

    #[test]
    fn pierce_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "pierce_latch",
                json!({ "id": "yard_ap", "ammo_key": "ammo.rifle", "grade": "ap" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "pierce_latch");
        assert_eq!(out["not"], "ue_pierce_unity_penetration_panels");
        assert_eq!(out["grade"], "ap");
        assert!(out["pierce_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pierce_latch"));
    }

    #[test]
    fn crouch_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "crouch_latch",
                json!({ "id": "yard_duck", "stance": "crouch", "hold": "toggle" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_crouch_unity_stance_panels");
        assert_eq!(out["technique"], "crouch_latch");
        assert!(out["crouch_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_crouch_latch"));
    }

    #[test]
    fn interact_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "interact_latch",
                json!({ "id": "yard_door", "target_key": "prop.door", "verb": "open" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "interact_latch");
        assert_eq!(out["not"], "ue_interact_unity_use_panels");
        assert_eq!(out["verb"], "open");
        assert!(out["interact_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_interact_latch"));
    }

    #[test]
    fn vault_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "vault_latch",
                json!({ "id": "yard_fence", "obstacle_key": "obs.fence", "height": "mid" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_vault_unity_obstacle_panels");
        assert_eq!(out["technique"], "vault_latch");
        assert!(out["vault_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_vault_latch"));
    }

    #[test]
    fn mark_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "mark_latch",
                json!({ "id": "yard_tag", "target_key": "npc.thief", "style": "enemy" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "mark_latch");
        assert_eq!(out["not"], "ue_mark_unity_tag_panels");
        assert_eq!(out["style"], "enemy");
        assert!(out["mark_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mark_latch"));
    }

    #[test]
    fn lock_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "lock_latch",
                json!({ "id": "yard_focus", "target_key": "npc.boss", "strength": "hard" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_lockon_unity_softlock_panels");
        assert_eq!(out["technique"], "lock_latch");
        assert!(out["lock_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_lock_latch"));
    }

    #[test]
    fn dash_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "dash_latch",
                json!({ "id": "yard_roll", "direction": "forward", "i_frames_ms": 200 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "dash_latch");
        assert_eq!(out["not"], "ue_dash_unity_dodge_panels");
        assert_eq!(out["direction"], "forward");
        assert!(out["dash_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dash_latch"));
    }

    #[test]
    fn spectate_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "spectate_latch",
                json!({ "id": "yard_cam", "target_key": "player.1", "mode": "follow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_spectate_unity_spectator_panels");
        assert_eq!(out["technique"], "spectate_latch");
        assert!(out["spectate_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_spectate_latch"));
    }

    #[test]
    fn climb_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "climb_latch",
                json!({ "id": "yard_wall", "surface_key": "surf.brick", "style": "mantle" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "climb_latch");
        assert_eq!(out["not"], "ue_climb_unity_mantle_panels");
        assert_eq!(out["style"], "mantle");
        assert!(out["climb_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_climb_latch"));
    }

    #[test]
    fn codex_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "codex_latch",
                json!({ "id": "orb_myth", "entry_key": "lore.orb", "category": "lore" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_codex_unity_encyclopedia_panels");
        assert_eq!(out["technique"], "codex_latch");
        assert!(out["codex_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_codex_latch"));
    }

    #[test]
    fn stealth_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "stealth_latch",
                json!({ "id": "yard_sneak", "posture": "crouch", "noise": "soft" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "stealth_latch");
        assert_eq!(out["not"], "ue_stealth_unity_detection_panels");
        assert_eq!(out["posture"], "crouch");
        assert!(out["stealth_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stealth_latch"));
    }

    #[test]
    fn shop_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "shop_latch",
                json!({ "id": "yard_vendor", "stock_key": "stock.orb", "currency": "gold" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_shop_unity_iap_store_panels");
        assert_eq!(out["technique"], "shop_latch");
        assert!(out["shop_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_shop_latch"));
    }

    #[test]
    fn toast_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "toast_latch",
                json!({ "id": "got_orb", "severity": "success", "text_key": "ui.orb" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "toast_latch");
        assert_eq!(out["not"], "ue_notification_unity_toast_panels");
        assert_eq!(out["severity"], "success");
        assert!(out["toast_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_toast_latch"));
    }

    #[test]
    fn rank_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "rank_latch",
                json!({ "owner": "player", "level": 5, "xp": 1200 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_progression_unity_xp_panels");
        assert_eq!(out["technique"], "rank_latch");
        assert!(out["rank_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_rank_latch"));
    }

    #[test]
    fn gate_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "gate_latch",
                json!({ "id": "yard_exit", "requires": "orb_collected", "state": "locked" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "gate_latch");
        assert_eq!(out["not"], "ue_gate_unity_checkpoint_panels");
        assert_eq!(out["state"], "locked");
        assert!(out["gate_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_gate_latch"));
    }

    #[test]
    fn wave_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "wave_latch",
                json!({ "id": "yard_rush", "spawns": "grunt:4,elite:1", "index": 3 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_wave_spawner_unity_wave_panels");
        assert_eq!(out["technique"], "wave_latch");
        assert!(out["wave_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_wave_latch"));
    }

    #[test]
    fn radar_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "radar_latch",
                json!({ "id": "combat", "radius": 50.0, "filters": "enemy,ally" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "radar_latch");
        assert_eq!(out["not"], "ue_unity_radar_widgets");
        assert!((out["radius"].as_f64().unwrap() - 50.0).abs() < 1e-5);
        assert!(out["radar_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_radar_latch"));
    }

    #[test]
    fn trail_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "trail_latch",
                json!({ "id": "footprints", "points": "a,b,c", "fade": 8.0 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_trail_unity_trail_renderer_panels");
        assert_eq!(out["technique"], "trail_latch");
        assert!(out["trail_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_trail_latch"));
    }

    #[test]
    fn party_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "party_latch",
                json!({ "id": "squad_1", "members": "p1,p2,p3", "leader": "p1" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "party_latch");
        assert_eq!(out["not"], "ue_party_unity_lobby_party_panels");
        assert_eq!(out["leader"], "p1");
        assert!(out["party_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_party_latch"));
    }

    #[test]
    fn emote_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "emote_latch",
                json!({ "id": "wave", "clip": "wave_clip", "looping": false }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_emote_unity_anim_event_panels");
        assert_eq!(out["technique"], "emote_latch");
        assert!(out["emote_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_emote_latch"));
    }

    #[test]
    fn match_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "match_latch",
                json!({ "mode": "duo", "seats": 2, "region": "us-east" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "match_latch");
        assert_eq!(out["not"], "ue_oss_unity_lobby_panels");
        assert_eq!(out["mode"], "duo");
        assert_eq!(out["seats"], 2);
        assert!(out["match_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_match_latch"));
    }

    #[test]
    fn perk_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "perk_latch",
                json!({ "id": "dash_boost", "tree": "mobility", "rank": 2 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_skill_tree_unity_talent_panels");
        assert_eq!(out["technique"], "perk_latch");
        assert!(out["perk_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_perk_latch"));
    }

    #[test]
    fn trade_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "trade_latch",
                json!({
                    "buyer": "player",
                    "seller": "vendor_a",
                    "sku": "neon_key",
                    "price": 50
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_economy_unity_iap_panels");
        assert_eq!(out["technique"], "trade_latch");
        assert!(out["trade_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_trade_latch"));
    }

    #[test]
    fn cut_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "cut_latch",
                json!({
                    "id": "intro",
                    "beats": "fade_in,line_1,orbit",
                    "cam_hash": "cam_abc"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "sequencer_timeline_director_panels");
        assert_eq!(out["technique"], "cut_latch");
        assert!(out["cut_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_cut_latch"));
    }

    #[test]
    fn market_latch_import_not_store_fab() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "market_latch",
                json!({
                    "source": "synty",
                    "sku": "polygon_city",
                    "version": "1.2.0"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "asset_store_fab_panels");
        assert_eq!(out["technique"], "market_latch");
        assert!(out["market_hash"].as_str().unwrap().len() >= 8);
        assert!(out["agent_market_latch"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["beats_asset_store"], true);
        assert!(out["honesty"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && out["honesty"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("fab"));
        // pack_latch still lives
        let pl = rt
            .call(
                "pack_latch",
                json!({
                    "source": "pack://gltf/hero",
                    "format": "gltf",
                    "license_ack": true
                }),
            )
            .unwrap();
        assert_eq!(pl["ok"], true);
        assert_eq!(pl["invention"], "PackLatch");
    }

    #[test]
    fn hud_bind_digest_not_umg_viewmodels() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "hud_bind",
                json!({
                    "id": "hud_main",
                    "bindings": [
                        { "widget": "hp", "path": "player.health" },
                        { "widget": "score", "path": "run.score" }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "umg_uitoolkit_viewmodels");
        assert_eq!(out["technique"], "hud_bind");
        assert!(out["hud_bind_hash"].as_str().unwrap().len() >= 8);
        assert!(out["agent_hud_bind"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["beats_umg_viewmodels"], true);
        assert!(out["honesty"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && out["honesty"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("umg"));
    }

    #[test]
    fn line_latch_bind_not_metahuman_wave() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "line_latch",
                json!({
                    "id": "intro_1",
                    "speaker": "hero",
                    "text": "We start at dawn."
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "metahuman_wave_panels");
        assert_eq!(out["technique"], "line_latch");
        assert!(out["line_hash"].as_str().unwrap().len() >= 8);
        assert!(out["agent_line_latch"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["beats_metahuman_wave"], true);
        assert!(out["honesty"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && out["honesty"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("metahuman"));
    }

    #[test]
    fn xr_latch_bind_not_openxr_panels() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "xr_latch",
                json!({
                    "form_factor": "headset",
                    "tracking": "6dof",
                    "version": "0.1.0"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "openxr_toolkit_panels");
        assert_eq!(out["technique"], "xr_latch");
        assert!(out["xr_hash"].as_str().unwrap().len() >= 8);
        assert!(out["agent_xr_latch"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["beats_unity_xr_toolkit"], true);
        assert!(out["honesty"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && out["honesty"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("openxr"));
    }

    #[test]
    fn ship_artifact_publish_digest_not_hub_ubt() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "ship_artifact",
                json!({
                    "target": "web",
                    "cook_hash": "cook_abc",
                    "version": "0.1.0"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "hub_ubt_package_ui");
        assert_eq!(out["technique"], "ship_artifact");
        assert_eq!(out["aaa_easy"], true);
        assert!(out["artifact_hash"].as_str().unwrap().len() >= 8);
        assert!(out["agent_ship_artifact"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["beats_unity_hub"], true);
        assert!(out["honesty"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && out["honesty"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("hub"));
    }

    #[test]
    fn assist_latch_aaa_vertical_slice_not_hub_wizard() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "assist_latch",
                json!({
                    "genre": "action",
                    "title": "Neon Yard",
                    "scope": "vertical_slice"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["aaa_easy"], true);
        assert_eq!(out["technique"], "assist_latch");
        assert_eq!(out["not"], "editor_checklist_hub_wizard");
        assert_eq!(out["stages"].as_array().unwrap().len(), 6);
        assert!(out["assist_hash"].as_str().unwrap().len() >= 8);
        assert!(out["agent_assist_latch"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["beats_unity_hub_wizard"], true);
        assert!(out["honesty"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && out["honesty"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("hub"));
    }

    #[test]
    fn host_pack_seal_not_ue_hub() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "host_pack",
                json!({
                    "target": "linux",
                    "features": ["vulkan", "headless"],
                    "version": "0.1.0"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_packaged_unity_hub");
        assert_eq!(out["technique"], "host_pack");
        assert!(out["host_pack_hash"].as_str().unwrap().len() >= 8);
        assert!(out["agent_host_pack"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["beats_unity_hub"], true);
        assert!(out["honesty"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && out["honesty"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("hub"));
    }

    #[test]
    fn listener_latch_attenuation_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "listener_latch",
                json!({ "id": "ear", "x": 0.0, "y": 1.6, "z": 0.0, "max_distance": 48.0 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "listener_latch");
        assert_eq!(out["not"], "unity_audiosource_atten");
        assert_eq!(out["one_shot"], true);
        assert!(out["listener_hash"].as_str().unwrap().len() >= 8);
        let bad = rt.call("listener_latch", json!({ "id": "", "max_distance": 10.0 }));
        assert!(bad.is_err());
        let bad_d = rt.call(
            "listener_latch",
            json!({ "id": "ear", "max_distance": 0.0 }),
        );
        assert!(bad_d.is_err());
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_listener_latch"));
    }

    #[test]
    fn cook_seal_addressable_digest() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call("cook_seal", json!({ "pack_id": "core_pack", "entries": 42 }))
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "cook_seal");
        assert_eq!(out["not"], "addressables");
        assert_eq!(out["one_shot"], true);
        assert!(out["cook_hash"].as_str().unwrap().len() >= 8);
        let bad = rt.call("cook_seal", json!({ "pack_id": "", "entries": 1 }));
        assert!(bad.is_err());
        let bad_n = rt.call("cook_seal", json!({ "pack_id": "x", "entries": 0 }));
        assert!(bad_n.is_err());
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cook_seal"));
    }

    #[test]
    fn ship_latch_publish_cook_not_hub_ubt() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call("ship_latch", json!({ "target": "web", "profile": "dist" }))
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ubt_hub");
        assert_eq!(out["technique"], "ship_latch");
        assert!(out["ship_hash"].as_str().unwrap().len() >= 8);
        assert!(out["agent_ship_latch"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["beats_unity_hub"], true);
        assert!(out["honesty"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && out["honesty"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("hub"));
    }

    #[test]
    fn wheel_latch_contract_hash_not_wheel_collider() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "wheel_latch",
                json!({ "vehicle_id": "kart", "wheel_count": 4, "drive": "awd", "max_steer": 0.6 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "wheel_collider");
        assert_eq!(out["technique"], "wheel_latch");
        assert!(out["wheel_hash"].as_str().unwrap().len() >= 8);
        assert!(out["agent_wheel_latch"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["beats_wheel_collider"], true);
        assert!(out["honesty"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && out["honesty"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("wheelcollider"));
    }

    #[test]
    fn ability_seal_grant_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "ability_seal",
                json!({ "actor_id": "hero", "ability_id": "dash", "cooldown_ms": 800 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "ability_seal");
        assert_eq!(out["not"], "gameplay_abilities");
        assert_eq!(out["one_shot"], true);
        assert!(out["ability_hash"].as_str().unwrap().len() >= 8);
        let bad = rt.call(
            "ability_seal",
            json!({ "actor_id": "", "ability_id": "dash" }),
        );
        assert!(bad.is_err());
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ability_seal"));
    }

    #[test]
    fn beat_track_sequencer_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "beat_track",
                json!({ "track_id": "intro", "bpm": 120.0, "beats": 16 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "beat_track");
        assert_eq!(out["not"], "sequencer");
        assert!(out["beat_hash"].as_str().unwrap().len() >= 8);
        let bad = rt.call("beat_track", json!({ "track_id": "", "bpm": 120.0, "beats": 16 }));
        assert!(bad.is_err());
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_beat_track"));
    }

    #[test]
    fn post_latch_recipe_hash_not_pp_volume() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "post_latch",
                json!({ "bloom": 0.3, "vignette": 0.2, "exposure": 0.55 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "pp_volume");
        assert_eq!(out["technique"], "post_latch");
        assert!(out["post_hash"].as_str().unwrap().len() >= 8);
        assert!(out["agent_post_latch"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["beats_urp_pp"], true);
        assert!(out["honesty"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && out["honesty"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("pp"));
    }

    #[test]
    fn prefab_seal_instance_bind_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "prefab_seal",
                json!({
                    "prefab_id": "crate_v1",
                    "instance_id": "c0",
                    "x": 1.0,
                    "y": 0.0,
                    "z": 2.0
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "prefab_seal");
        assert_eq!(out["not"], "unity_prefab");
        assert!(out["prefab_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_prefab_seal"));
    }

    #[test]
    fn host_seal_headless_digest() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "host_seal",
                json!({ "tick_hz": 60, "max_entities": 10_000 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "host_seal");
        assert_eq!(out["not"], "ue_dedicated");
        assert_eq!(out["headless"], true);
        assert!(out["host_hash"].as_str().unwrap().len() >= 8);
        let bad = rt.call("host_seal", json!({ "tick_hz": 0, "max_entities": 100 }));
        assert!(bad.is_err());
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_host_seal"));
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
    fn shade_seal_ao_contact_not_gtao_vsm() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "shade_seal",
                json!({ "strength": 0.55, "radius_cm": 12.0 }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "gtao_vsm");
        assert_eq!(out["technique"], "shade_seal");
        assert!(out["shade_hash"].as_str().unwrap().len() >= 8);
        assert!(out["agent_shade_seal"].as_f64().unwrap() >= 0.90);
        assert_eq!(out["beats_gtao"], true);
        assert!(out["honesty"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not gtao"));
    }

    #[test]
    fn paid_store_register_and_refuse_drm() {
        let mut rt = ToolRuntime::new();
        let ok = rt
            .call(
                "convert_unity_pack",
                json!({
                    "prefab": "Store Tree",
                    "mesh": "/exports/tree.glb",
                    "textures": ["/exports/albedo.png"],
                }),
            )
            .unwrap();
        assert_eq!(ok["ok"], true);
        assert_eq!(ok["prefab"], "store_tree");
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["prefabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "store_tree"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_paid_asset_pipeline"));
        let bad = rt
            .call(
                "convert_unreal_export",
                json!({ "mesh": "/Content/Hero.uasset" }),
            )
            .unwrap();
        assert_eq!(bad["ok"], false);
        assert_eq!(bad["error"], "drm_or_editor_format");
        assert!(bad["recipe"]["official_export"].as_array().unwrap().len() >= 3);
        let sc = rt.call("scorecard", json!({})).unwrap();
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_paid_asset_pipeline")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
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
    fn breachseal_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "breachseal_latch",
                json!({ "id": "door1", "barrier": "foam", "hold": "secure" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "breachseal_latch");
        assert_eq!(out["not"], "ue_unity_breach_seal_panels");
        assert_eq!(out["barrier"], "foam");
        assert!(out["breachseal_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breachseal_latch"));
    }

    #[test]
    fn coverfire_latch_coverfire_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "coverfire_latch",
                json!({
                    "id": "lane_a",
                    "pattern": "sweep",
                    "intensity": "heavy"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "coverfire_latch");
        assert_eq!(out["not"], "ue_unity_cover_fire_panels");
        assert!(out["coverfire_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_coverfire_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_houdini_connect"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_substance_connect"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn stun_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "stun_latch",
                json!({
                    "id": "s1",
                    "method": "taser",
                    "duration": "brief",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "stun_latch");
        assert_eq!(out["not"], "ue_unity_stun_panels");
        assert_eq!(out["method"], "taser");
        assert!(out["stun_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stun_latch"));
    }
    #[test]
    fn breachhold_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "breachhold_latch",
                json!({ "id": "room1", "entry": "door", "posture": "stack" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "breachhold_latch");
        assert_eq!(out["not"], "ue_unity_breach_hold_panels");
        assert_eq!(out["entry"], "door");
        assert!(out["breachhold_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breachhold_latch"));
    }

    #[test]
    fn overwatchfire_latch_overwatchfire_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "overwatchfire_latch",
                json!({
                    "id": "ow1",
                    "arc": "sector",
                    "discipline": "hold"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "overwatchfire_latch");
        assert_eq!(out["not"], "ue_unity_overwatch_fire_panels");
        assert!(out["overwatchfire_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_overwatchfire_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn emp_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "emp_latch",
                json!({
                    "id": "e1",
                    "yield": "standard",
                    "radius": "mid",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "emp_latch");
        assert_eq!(out["not"], "ue_unity_emp_panels");
        assert_eq!(out["yield"], "standard");
        assert!(out["emp_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_emp_latch"));
    }
    #[test]
    fn flare_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "flare_latch",
                json!({
                    "id": "f1",
                    "color": "red",
                    "burn": "short",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "flare_latch");
        assert_eq!(out["not"], "ue_unity_flare_panels");
        assert_eq!(out["color"], "red");
        assert!(out["flare_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_flare_latch"));
    }
    #[test]
    fn stackup_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "stackup_latch",
                json!({ "id": "door1", "side": "left", "order": "tight" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "stackup_latch");
        assert_eq!(out["not"], "ue_unity_stack_panels");
        assert_eq!(out["side"], "left");
        assert!(out["stackup_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stackup_latch"));
    }

    #[test]
    fn slice_latch_slice_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "slice_latch",
                json!({
                    "id": "corner",
                    "angle": "narrow",
                    "pace": "slow"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "slice_latch");
        assert_eq!(out["not"], "ue_unity_slice_panels");
        assert!(out["slice_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_slice_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn doorwedge_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "doorwedge_latch",
                json!({ "id": "d1", "side": "hinge", "hold": "hard" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_door_panels");
        assert_eq!(out["technique"], "doorwedge_latch");
        assert!(out["doorwedge_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_doorwedge_latch"));
    }

    #[test]
    fn hallclear_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "hallclear_latch",
                json!({ "id": "hall1", "width": "narrow", "pace": "flow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "hallclear_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["hallclear_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_hallclear_latch"));
    }
    #[test]

    #[test]
    fn stairwell_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("stairwell_latch", json!({ "id": "s1", "direction": "up", "cover": "rail" })).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "stairwell_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["stairwell_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_stairwell_latch"));
    }

    #[test]
    fn vehicleclear_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("vehicleclear_latch", json!({ "id": "v1", "vehicle": "van", "approach": "near" })).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "vehicleclear_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["vehicleclear_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_vehicleclear_latch"));
    }

    #[test]
    fn rooftop_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("rooftop_latch", json!({ "id": "r1", "edge": "parapet", "overwatch": "hold" })).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "rooftop_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["rooftop_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_rooftop_latch"));
    }

    #[test]
    fn basement_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("basement_latch", json!({ "id": "b1", "layout": "rooms", "threat": "clear" })).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "basement_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["basement_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_basement_latch"));
    }

    #[test]
    fn attic_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("attic_latch", json!({ "id": "a1", "access": "hatch", "light": "dark" })).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "attic_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["attic_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_attic_latch"));
    }

    #[test]
    fn courtyard_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("courtyard_latch", json!({ "id": "c1", "shape": "l", "overwatch": "roof" })).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "courtyard_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["courtyard_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_courtyard_latch"));
    }

    #[test]
    fn alley_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt.call("alley_latch", json!({ "id": "a1", "length": "mid", "cover": "dumpster" })).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "alley_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["alley_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_alley_latch"));
    }
    fn crisscross_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "crisscross_latch",
                json!({ "id": "x1", "lead": "point", "pace": "flow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "crisscross_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["crisscross_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_crisscross_latch"));
    }
    #[test]
    fn buttonhook_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "buttonhook_latch",
                json!({ "id": "b1", "hand": "left", "pace": "flow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert_eq!(out["technique"], "buttonhook_latch");
        assert!(out["buttonhook_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_buttonhook_latch"));
    }

    #[test]
    fn limitedpen_latch_limitedpen_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "limitedpen_latch",
                json!({
                    "id": "l1",
                    "depth": "two",
                    "cover": "hard"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "limitedpen_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["limitedpen_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_limitedpen_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_fbx_connect"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
    #[test]
    fn mirror_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "mirror_latch",
                json!({ "id": "m1", "hand": "left", "angle": "tight" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "mirror_latch");
        assert_eq!(out["not"], "ue_unity_mirror_panels");
        assert!(out["mirror_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mirror_latch"));
    }
    #[test]
    fn threshold_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "threshold_latch",
                json!({ "id": "t1", "cross": "step", "cover": "hard" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "threshold_latch");
        assert_eq!(out["not"], "ue_unity_threshold_panels");
        assert_eq!(out["cross"], "step");
        assert!(out["threshold_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_threshold_latch"));
    }

    #[test]
    fn roomdominate_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "roomdominate_latch",
                json!({ "id": "r1", "corners": "all", "pace": "flow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "roomdominate_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["roomdominate_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_roomdominate_latch"));
    }
    #[test]
    fn deliberate_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "deliberate_latch",
                json!({ "id": "d1", "sector": "near", "pace": "walk" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "deliberate_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert_eq!(out["sector"], "near");
        assert!(out["deliberate_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_deliberate_latch"));
    }

    #[test]
    fn strongwall_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "strongwall_latch",
                json!({ "id": "s1", "side": "left", "hold": "firm" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert_eq!(out["technique"], "strongwall_latch");
        assert!(out["strongwall_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_strongwall_latch"));
    }

    #[test]
    fn fatalfunnel_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "fatalfunnel_latch",
                json!({ "id": "f1", "depth": "deep", "pace": "flow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "fatalfunnel_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["fatalfunnel_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_fatalfunnel_latch"));
    }
    #[test]
    fn pie_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "pie_latch",
                json!({ "id": "p1", "arc": "narrow", "pace": "slow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "pie_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["pie_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pie_latch"));
    }
    #[test]
    fn dynamic_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "dynamic_latch",
                json!({ "id": "d1", "speed": "rush", "cover": "soft" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "dynamic_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["dynamic_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dynamic_latch"));
    }
    #[test]
    fn centerfed_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "centerfed_latch",
                json!({ "id": "c1", "depth": "mid", "pace": "flow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "centerfed_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert_eq!(out["depth"], "mid");
        assert!(out["centerfed_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_centerfed_latch"));
    }

    #[test]
    fn squeeze_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "squeeze_latch",
                json!({ "id": "s1", "width": "tight", "pace": "flow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "squeeze_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert_eq!(out["width"], "tight");
        assert!(out["squeeze_hash"].as_str().unwrap().len() == 8);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_squeeze_latch"));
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_usd_connect"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
    #[test]
    fn bounding_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "bounding_latch",
                json!({ "id": "b1", "role": "leapfrog", "distance": "mid" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert_eq!(out["technique"], "bounding_latch");
        assert!(out["bounding_hash"].as_str().unwrap().len() >= 8);
        assert!(crate::catalog::WINS_AT
            .iter()
            .any(|v| *v == "agent_bounding_latch"));
    }

    #[test]
    fn serpentine_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "serpentine_latch",
                json!({ "id": "s1", "turns": "two", "pace": "flow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "serpentine_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["serpentine_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_serpentine_latch"));
    }
    #[test]
    fn cornerclear_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "cornerclear_latch",
                json!({ "id": "c1", "hand": "left", "depth": "shallow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "cornerclear_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["cornerclear_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cornerclear_latch"));
    }
    #[test]
    fn highlow_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "highlow_latch",
                json!({ "id": "h1", "high": "left", "low": "right" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "highlow_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["highlow_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_highlow_latch"));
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_obj_connect"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
    #[test]
    fn crossdeck_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "crossdeck_latch",
                json!({ "id": "x1", "span": "mid", "pace": "flow" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "crossdeck_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["crossdeck_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_crossdeck_latch"));
    }
    #[test]
    fn quickpeek_latch_quickpeek_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "quickpeek_latch",
                json!({
                    "id": "q1",
                    "side": "left",
                    "duration": "flash"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "quickpeek_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["quickpeek_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_quickpeek_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
    }
    #[test]
    fn narrowhall_latch_seal_hash() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "narrowhall_latch",
                json!({ "id": "h1", "width": "tight", "pace": "crawl" }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "narrowhall_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert!(out["narrowhall_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_narrowhall_latch"));
    }
    #[test]
    fn hangar_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "hangar_latch",
                json!({
                    "id": "h1",
                    "bay": "one",
                    "door": "ajar"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "hangar_latch");
        assert_eq!(out["not"], "ue_unity_cqb_panels");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 10);
        assert_eq!(out["hangar_hash"].as_str().unwrap().len(), 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_hangar_latch"));
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_ease"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn jetway_latch_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "jetway_latch",
                json!({
                    "id": "j1",
                    "span": "flex",
                    "lip": "docked"
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "jetway_latch");
        assert_eq!(out["not"], "ue_unity_spline_panels");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 10);
        assert_eq!(out["jetway_hash"].as_str().unwrap().len(), 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_jetway_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_collect_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_life_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_score_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_timer_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_publish_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        assert_eq!(out["playable"], true);
        assert!(out["world_hash"].as_str().unwrap().len() >= 8);
        assert!(out["entity_count"].as_u64().unwrap() > 0);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_fold_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        assert_eq!(out["playable"], true);
        assert_eq!(out["won"], true);
        assert_eq!(out["loop_hash"].as_str().unwrap().len(), 8);
        let won = rt
            .call("check_goal", json!({ "radius": 2.5 }))
            .unwrap();
        assert_eq!(won["won"], true);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_loop_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_respawn_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_arena_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_checkpoint_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_see_act"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_plan_act"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_ship_act"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_build_round"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn play_loop_receipt_is_win_bit() {
        use crate::probe::estimate_tokens;
        let mut rt = ToolRuntime::new();
        let planned = rt.call("plan", json!({ "goal": "play loop" })).unwrap();
        assert_eq!(planned["steps"].as_array().unwrap().len(), 1);
        assert_eq!(planned["steps"][0]["tool"], "play_loop");
        assert_eq!(estimate_tokens(&planned["steps"][0]["args"]), 3);

        let bit = rt.call("play_loop", json!({ "g": "win" })).unwrap();
        assert_eq!(bit.as_object().unwrap().len(), 1);
        assert_eq!(bit["w"], 1);
        assert_eq!(estimate_tokens(&bit), 2);
        let log = rt.call("command_log", json!({ "limit": 8 })).unwrap();
        assert!(log["size"].as_u64().unwrap() >= 1);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_play_loop"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_reach_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_key_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_switch_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_hold_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_swap_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_stamina_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_grow_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_hook_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_mine_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_ride_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_toss_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_dig_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_make_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_lockpick_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_fish_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_chop_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_water_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_sleep_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_wall_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_repair_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_barter_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_fence_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_bridge_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_door_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_ladder_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_ramp_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_roof_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_pillar_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_floor_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_rail_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_bench_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_crate_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_lamp_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_chest_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_shelf_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_sign_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_table_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_chair_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_bed_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_desk_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_couch_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_worktop_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_cabinet_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_sink_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_fridge_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_oven_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_toilet_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_shower_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_washer_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_bathtub_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_dryer_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_dresser_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_rug_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_nightstand_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_wardrobe_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_curtain_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_painting_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn vo_latch_seals_clip() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "vo_latch",
                json!({"id": "v1", "clip": "dawn", "ms": 800, "visemes": "AA:0,PP:400"}),
            )
            .unwrap();
        assert_eq!(out["visemes"], 2);
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 15);
        assert_eq!(out["not"], "metahuman_wave_lipsync");
        assert!(rt
            .call("vo_latch", json!({"id": "v1", "clip": "dawn", "ms": 800, "visemes": "NOPE:0,PP:1"}))
            .is_err());
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_vo_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn console_host_seal() {
        let mut rt = ToolRuntime::new();
        let out = rt
            .call(
                "console_host",
                json!({
                    "platform": "home",
                    "input_map": "pad",
                    "safe_area": "inset",
                    "storage": "slot",
                    "cert": "stub",
                }),
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["technique"], "console_host");
        assert_eq!(out["not"], "unity_unreal_console_sku");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 22);
        assert!(out["console_host_hash"].as_str().unwrap().len() >= 8);
        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_console_host").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_clock_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_fireplace_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_vase_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_hamper_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_pillow_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_blanket_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_window_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_towel_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_basket_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_candle_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_book_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_cup_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_plate_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_kettle_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_bowl_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_pan_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_pot_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_pitcher_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_tray_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_coaster_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_napkin_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_glass_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_fork_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_spoon_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_ladle_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_knife_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_saucer_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = ToolRuntime::new().call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_plan_play"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
        let cat = rt.call("list_catalog", json!({})).unwrap();
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_build_win"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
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
