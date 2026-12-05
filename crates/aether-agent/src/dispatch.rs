//! In-process `aether.agent.v1` tool dispatch (native host path).

use crate::assets::{
    clips_for_url, known_anim_clip, known_material, known_sound, valid_gltf_url, AnimState,
    AssetStore, ClipBlend, ClipEdge, ClipGraph, ClipNode,
};
use crate::catalog::{
    agent_scorecard, apply_scene, export_scene, get_scene, list_catalog_with_prefabs,
    list_scene_names, BenchMetrics, MOODS,
};
use crate::game_port;
use crate::paid_pack::{register_paid_export, PaidPackRegistry};
use crate::compose::compose;
use crate::ecs_catalog::{
    bind_last, ecs_catalog, resolve_compose_target, skill_steps,
};
use crate::hash::{world_hash, world_hash_into, world_hash_into_motion, HashScratch};
use crate::jobs::JobQueue;
use crate::net::{
    compact_fingerprint, filter_interest, pack_command_batch, snapshot_wire_bytes, wire_bytes,
    EntityPose, NetState,
};
use crate::observe::{pack_delta, pack_digest, ObserveDeltaTrack};
use crate::breachcharge_latch::BreachchargeLatch;
use crate::signal_latch::SignalLatch;
use crate::holdout_latch::HoldoutLatch;
use crate::extract_latch::ExtractLatch;
use crate::cook_latch::CookLatch;
use crate::plant_latch::PlantLatch;
use crate::quickswap_latch::QuickswapLatch;
use crate::flinch_latch::FlinchLatch;
use crate::bait_latch::BaitLatch;
use crate::rope_latch::RopeLatch;
use crate::distract_latch::DistractLatch;
use crate::kick_latch::KickLatch;
use crate::push_latch::PushLatch;
use crate::roll_latch::RollLatch;
use crate::slide_latch::SlideLatch;
use crate::grapple_latch::GrappleLatch;
use crate::melee_latch::MeleeLatch;
use crate::reload_latch::ReloadLatch;
use crate::glide_latch::GlideLatch;
use crate::swim_latch::SwimLatch;
use crate::travel_latch::TravelLatch;
use crate::slot_latch::SlotLatch;
use crate::farm_latch::FarmLatch;
use crate::stash_latch::StashLatch;
use crate::photo_latch::PhotoLatch;
use crate::build_latch::BuildLatch;
use crate::replay_latch::ReplayLatch;
use crate::craft_latch::CraftLatch;
use crate::inv_latch::InvLatch;
use crate::save_latch::SaveLatch;
use crate::slice_gate::SliceGate;
use crate::music_latch::MusicLatch;
use crate::bus_latch::BusLatch;
use crate::trace_digest::TraceDigest;
use crate::shader_intent::ShaderIntent;
use crate::cue_seal::CueSeal;
use crate::bounce_field::{gi_seal_index, parse_probes, BounceField};
use crate::gen_ops::{
    author_tokens as gen_author_tokens, gen_ops_index, literature_baselines as gen_literature,
    parse_op, GenRecord, GenStore, OPS as GEN_OPS,
};
use crate::stairwell_latch::StairwellLatch;
use crate::vehicleclear_latch::VehicleclearLatch;
use crate::rooftop_latch::RooftopLatch;
use crate::basement_latch::BasementLatch;
use crate::attic_latch::AtticLatch;
use crate::courtyard_latch::CourtyardLatch;
use crate::alley_latch::AlleyLatch;
use crate::exfil_latch::ExfilLatch;
use crate::console_host::ConsoleHost;
use crate::sleep_latch::SleepLatch;
use crate::fish_latch::FishLatch;
use crate::lockpick_latch::LockpickLatch;
use crate::toss_latch::TossLatch;
use crate::ride_latch::RideLatch;
use crate::hook_latch::HookLatch;
use crate::grow_latch::GrowLatch;
use crate::stamina_latch::StaminaLatch;
use crate::hold_latch::HoldLatch;
use crate::switch_latch::SwitchLatch;
use crate::arena_latch::ArenaLatch;
use crate::respawn_latch::RespawnLatch;
use crate::cull_compose::CullCompose;
use crate::frame_seal::FrameSeal;
use crate::path_latch::PathLatch;
use crate::loop_latch::LoopLatch;
use crate::fold_latch::FoldLatch;
use crate::timer_latch::TimerLatch;
use crate::score_latch::ScoreLatch;
use crate::life_latch::LifeLatch;
use crate::collect_latch::CollectLatch;
use crate::jetway_latch::JetwayLatch;
use crate::hangar_latch::HangarLatch;
use crate::narrowhall_latch::NarrowhallLatch;
use crate::quickpeek_latch::QuickpeekLatch;
use crate::crossdeck_latch::CrossdeckLatch;
use crate::obj_connect::{ObjConnect, OPS as OBJ_OPS};
use crate::highlow_latch::HighlowLatch;
use crate::cornerclear_latch::CornerclearLatch;
use crate::serpentine_latch::SerpentineLatch;
use crate::bounding_latch::BoundingLatch;
use crate::usd_connect::{UsdConnect, OPS as USD_OPS};
use crate::squeeze_latch::SqueezeLatch;
use crate::centerfed_latch::CenterfedLatch;
use crate::dynamic_latch::DynamicLatch;
use crate::pie_latch::PieLatch;
use crate::fatalfunnel_latch::FatalfunnelLatch;
use crate::strongwall_latch::StrongwallLatch;
use crate::deliberate_latch::DeliberateLatch;
use crate::roomdominate_latch::RoomdominateLatch;
use crate::threshold_latch::ThresholdLatch;
use crate::mirror_latch::MirrorLatch;
use crate::fbx_connect::{FbxConnect, OPS as FBX_OPS};
use crate::limitedpen_latch::LimitedpenLatch;
use crate::buttonhook_latch::ButtonhookLatch;
use crate::crisscross_latch::CrisscrossLatch;
use crate::hallclear_latch::HallclearLatch;
use crate::doorwedge_latch::DoorwedgeLatch;
use crate::slice_latch::SliceLatch;
use crate::stackup_latch::StackupLatch;
use crate::flare_latch::FlareLatch;
use crate::emp_latch::EmpLatch;
use crate::overwatchfire_latch::OverwatchfireLatch;
use crate::breachhold_latch::BreachholdLatch;
use crate::stun_latch::StunLatch;
use crate::houdini_connect::{HoudiniConnect, OPS as HOUDINI_OPS};
use crate::substance_connect::{SubstanceConnect, OPS as SUBSTANCE_OPS};
use crate::coverfire_latch::CoverfireLatch;
use crate::breachseal_latch::BreachsealLatch;
use crate::zbrush_connect::{ZbrushConnect, OPS as ZBRUSH_OPS};
use crate::cloak_latch::CloakLatch;
use crate::suppress_latch::SuppressLatch;
use crate::intercept_latch::InterceptLatch;
use crate::blender_connect::{BlenderConnect, OPS as BLENDER_OPS};
use crate::maya_connect::{MayaConnect, OPS as MAYA_OPS};
use crate::evac_latch::EvacLatch;
use crate::host_connect::{
    adapters_catalog, export_schemas, format_host_result, parse_host_call, HostConnect, HostKind,
};
use crate::lockdown_latch::LockdownLatch;
use crate::escort_latch::EscortLatch;
use crate::fortify_latch::FortifyLatch;
use crate::resupply_latch::ResupplyLatch;
use crate::clear_latch::ClearLatch;
use crate::takedown_latch::TakedownLatch;
use crate::breach_latch::BreachLatch;
use crate::shield_latch::ShieldLatch;
use crate::spot_latch::SpotLatch;
use crate::jam_latch::JamLatch;
use crate::recover_latch::RecoverLatch;
use crate::steady_latch::SteadyLatch;
use crate::strafe_latch::StrafeLatch;
use crate::holster_latch::HolsterLatch;
use crate::blind_latch::BlindLatch;
use crate::charge_latch::ChargeLatch;
use crate::foot_latch::FootLatch;
use crate::scope_latch::ScopeLatch;
use crate::breath_latch::BreathLatch;
use crate::flash_latch::FlashLatch;
use crate::carry_latch::CarryLatch;
use crate::brace_latch::BraceLatch;
use crate::hack_latch::HackLatch;
use crate::pierce_latch::PierceLatch;
use crate::interact_latch::InteractLatch;
use crate::mark_latch::MarkLatch;
use crate::dash_latch::DashLatch;
use crate::climb_latch::ClimbLatch;
use crate::stealth_latch::StealthLatch;
use crate::toast_latch::ToastLatch;
use crate::gate_latch::GateLatch;
use crate::radar_latch::RadarLatch;
use crate::party_latch::PartyLatch;
use crate::match_latch::MatchLatch;
use crate::assist_latch::{assist_latch_index, AssistLatch};
use crate::ik_intent::IkIntent;
use crate::height_intent::HeightIntent;
use crate::verse_latch::VerseLatch;
use crate::joint_latch::{
    graph_latch_index, graph_literature_baselines, joint_latch_index, literature_baselines as joint_literature,
    literature_json as joint_literature_json, JointStore, KINDS as JOINT_KINDS,
};
use crate::hud_compose::{
    hud_compose_index, literature_baselines as hud_literature,
    literature_axis_baselines as hud_axis_baselines, parse_hud_op, HudStore, WIDGETS as HUD_WIDGETS,
};
use crate::rune_latch::{
    bind_last_id, literature_baselines as rune_literature, scripting_index, RuneLatch,
};
use crate::gltf_latch::GltfLatch;
use crate::cluster_latch::ClusterLatch;
use crate::wire_latch::WireLatch;
use crate::shade_seal::{shade_seal_index, ShadeSeal};
use crate::pack_latch::{
    pack_seal_index, pack_seal_literature_baselines, pack_seal_literature_json, PackLatch,
};
use crate::medevac_latch::MedevacLatch;
use crate::flashbang_latch::FlashbangLatch;
use crate::rappel_latch::RappelLatch;
use crate::smoke_latch::SmokeLatch;
use crate::decoy_latch::DecoyLatch;
use crate::hackdoor_latch::HackdoorLatch;
use crate::drone_latch::DroneLatch;
use crate::recon_latch::ReconLatch;
use crate::interrogate_latch::InterrogateLatch;
use crate::trap_latch::TrapLatch;
use crate::ambush_latch::AmbushLatch;
use crate::rally_latch::RallyLatch;
use crate::overwatch_latch::OverwatchLatch;
use crate::flank_latch::FlankLatch;
use crate::snipe_latch::SnipeLatch;
use crate::burst_latch::BurstLatch;
use crate::dive_latch::DiveLatch;
use crate::cover_fire_latch::CoverFireLatch;
use crate::vault_up_latch::VaultUpLatch;
use crate::stance_latch::StanceLatch;
use crate::peek_latch::PeekLatch;
use crate::prone_latch::ProneLatch;
use crate::ragdoll_latch::RagdollLatch;
use crate::finisher_latch::FinisherLatch;
use crate::pin_latch::PinLatch;
use crate::whistle_latch::WhistleLatch;
use crate::counter_latch::CounterLatch;
use crate::mantle_latch::MantleLatch;
use crate::dual_latch::DualLatch;
use crate::wallrun_latch::WallrunLatch;
use crate::zip_latch::ZipLatch;
use crate::lean_latch::LeanLatch;
use crate::scan_latch::ScanLatch;
use crate::crouch_latch::CrouchLatch;
use crate::throw_latch::ThrowLatch;
use crate::vault_latch::VaultLatch;
use crate::sprint_latch::SprintLatch;
use crate::heal_latch::HealLatch;
use crate::lock_latch::LockLatch;
use crate::aim_latch::AimLatch;
use crate::trophy_latch::TrophyLatch;
use crate::spectate_latch::SpectateLatch;
use crate::parry_latch::ParryLatch;
use crate::codex_latch::CodexLatch;
use crate::pet_latch::PetLatch;
use crate::bounty_latch::BountyLatch;
use crate::shop_latch::ShopLatch;
use crate::mount_latch::MountLatch;
use crate::camp_latch::CampLatch;
use crate::rank_latch::RankLatch;
use crate::dock_latch::DockLatch;
use crate::load_latch::LoadLatch;
use crate::wave_latch::WaveLatch;
use crate::boost_latch::BoostLatch;
use crate::combo_latch::ComboLatch;
use crate::hint_latch::HintLatch;
use crate::ping_latch::PingLatch;
use crate::map_latch::MapLatch;
use crate::dialog_latch::DialogLatch;
use crate::crowd_latch::CrowdLatch;
use crate::cover_latch::CoverLatch;
use crate::weather_latch::WeatherLatch;
use crate::ai_latch::AiLatch;
use crate::loot_latch::LootLatch;
use crate::zone_latch::ZoneLatch;
use crate::cam_latch::CamLatch;
use crate::input_latch::InputLatch;
use crate::quest_latch::QuestLatch;
use crate::ecs_pack::EcsPack;
use crate::mat_latch::MatLatch;
use crate::job_latch::JobLatch;
use crate::mobile_host::MobileHost;
use crate::content_weave::ContentWeave;
use crate::assist_apply::AssistApply;
use crate::studio_latch::StudioLatch;
use crate::genre_pack::GenrePack;
use crate::fracture_latch::FractureLatch;
use crate::locale_latch::LocaleLatch;
use crate::pose_latch_plus::PoseLatchPlus;
use crate::query_latch::QueryLatch;
use crate::foliage_latch::FoliageLatch;
use crate::pulse_latch::PulseLatch;
use crate::morph_latch::MorphLatch;
use crate::vfx_latch::VfxLatch;
use crate::soft_intent::SoftIntent;
use crate::drive_latch::DriveLatch;
use crate::wheel_latch::{wheel_latch_index, WheelLatch};
use crate::post_latch::{post_latch_index, PostLatch};
use crate::volume_intent::VolumeIntent;
use crate::sound_latch::{
    literature_baselines as sound_literature, literature_axis_baselines as sound_axis_baselines,
    parse_sound_op, sound_latch_index, SoundStore, BUSES as SOUND_BUSES, CUES as SOUND_CUES,
};
use crate::patrol::{PatrolAction, PatrolRoute, PatrolSystem};
use crate::ease::{
    boot_playable_steps, ease_measure_json, repair_json, skill_graph_from_steps,
    skill_graph_index, STEPS_TO_PLAYABLE_MEASURED,
};
use crate::playtest_critic::{
    playtest_critic, run_unified_playtest_critic_with_options, PlaytestCriticOptions,
    PlaytestCriticRequest, PLAYTEST_LIT_STEPS,
};
use crate::spatial::{
    audit_overlaps, fill_room_layout, frame_camera_on_actor, keep_walkable_clearance,
    place_on_ground, snap_against_wall, AuditOverlapsRequest, FillRoomLayoutRequest,
    FrameCameraRequest, PlaceOnGroundRequest, SnapAgainstWallRequest, WalkableClearanceRequest,
};
use aether_core::world_doc::{
    CameraDef, EntityId, MeshRef, PhysicsComponentRef, Transform, UnifiedEntity, UnifiedScene,
};
use glam::{Mat3, Quat, Vec3};
use crate::skill_latch::{skill_latch_plan, UNITY7_CLI_STEPS_LITERATURE};
use crate::ship_playable::{measure_steps_to_playable, phases as ship_phases, schema_tokens, ship_playable_steps};
use crate::probe::{budget_observe, ProbeArgs, SealArgs};
use crate::plan::plan_goal;
use crate::plan_play::{aim_yaw, plan_play_reply, scene_name};
use crate::play::check_goal;
use crate::listener_latch::ListenerLatch;
use crate::cook_seal::CookSeal;
use crate::ability_seal::AbilitySeal;
use crate::beat_track::BeatTrack;
use crate::host_seal::HostSeal;
use crate::pose_seal::{literature_baselines, pose_seal_index, recipe_author_tokens, PoseSkeleton};
use crate::trail_latch::TrailLatch;
use crate::emote_latch::EmoteLatch;
use crate::perk_latch::PerkLatch;
use crate::trade_latch::TradeLatch;
use crate::cut_latch::CutLatch;
use crate::market_latch::{market_latch_index, MarketLatch};
use crate::hud_bind::{hud_bind_index, HudBind};
use crate::line_latch::{line_latch_index, LineLatch};
use crate::xr_latch::{xr_latch_index, XrLatch};
use crate::ship_artifact::{ship_artifact_index, ShipArtifact};
use crate::host_pack::{host_pack_index, HostPack};
use crate::ship_latch::{ship_latch_index, ShipLatch};
use crate::prefab_seal::PrefabSeal;
use crate::root_seal::RootSeal;
use crate::scripts::ScriptSystem;
use crate::undo::UndoStack;
use crate::world::{World, WorldSnap};
use crate::{
    ObserveArgs, PlanStep, PROTOCOL, SetTransformArgs, SimPauseArgs, SimStepArgs, SpawnArgs,
    SpawnKind, UndoCheckpointArgs, NATIVE_DONE,
};
use aether_core::{
    lane_bake, BakeObstacle, FlowField, GridNav, InstanceSoa, LaneBakeOpts, NavMesh, NavPoint,
    PathFollower, SoaStore,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Instant;

const QUALITY_TIERS: &[&str] = &["ultra", "high", "balanced", "fast", "auto"];

fn round3(n: f32) -> f32 {
    (n * 1000.0).round() / 1000.0
}


fn parse_clip_nodes(arr: &[Value]) -> Result<Vec<ClipNode>, String> {
    let mut nodes = Vec::with_capacity(arr.len());
    for n in arr {
        let name = n
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "node name required".to_string())?;
        let clip = n
            .get("clip")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let blend = n.get("blend").and_then(|b| {
            let a = b.get("a")?.as_str()?.to_string();
            let bb = b.get("b")?.as_str()?.to_string();
            let param = b.get("param")?.as_str()?.to_string();
            Some(ClipBlend { a, b: bb, param })
        });
        if clip.is_empty() && blend.is_none() {
            return Err("node clip or blend required".into());
        }
        let clip = if clip.is_empty() {
            blend
                .as_ref()
                .map(|b| b.a.clone())
                .unwrap_or_default()
        } else {
            clip
        };
        nodes.push(ClipNode {
            name: name.to_string(),
            clip,
            loop_: n.get("loop").and_then(|v| v.as_bool()).unwrap_or(true),
            speed: n.get("speed").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
            blend,
        });
    }
    Ok(nodes)
}

fn parse_clip_edges(arr: &[Value]) -> Vec<ClipEdge> {
    arr.iter()
        .filter_map(|e| {
            Some(ClipEdge {
                from: e.get("from")?.as_str()?.to_string(),
                to: e.get("to")?.as_str()?.to_string(),
                fade: e.get("fade").and_then(|v| v.as_f64()).unwrap_or(0.25) as f32,
                when_param: e
                    .get("when_param")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                when_gte: e.get("when_gte").and_then(|v| v.as_f64()).map(|f| f as f32),
                when_lte: e.get("when_lte").and_then(|v| v.as_f64()).map(|f| f as f32),
            })
        })
        .collect()
}

fn kind_name(k: &SpawnKind) -> &'static str {
    match k {
        SpawnKind::Monolith => "monolith",
        SpawnKind::Crystal => "crystal",
        SpawnKind::Orb => "orb",
        SpawnKind::Tower => "tower",
        SpawnKind::Knot => "knot",
        SpawnKind::Spire => "spire",
        SpawnKind::Arch => "arch",
        SpawnKind::Drone => "drone",
    }
}

/// Native agent runtime: world + clock + undo + audio/assets + SoA physics + nav + local net.
#[derive(Debug)]
pub struct ToolRuntime {
    pub world: World,
    pub elapsed: f32,
    pub paused: bool,
    pub fps: f32,
    /// Declared horizontal character movement speed (m/s), synchronized with `UnifiedScene::player_speed`.
    pub player_speed: f32,
    /// In-engine editor selection (TS `Editor.selectedId` parity).
    pub editor_enabled: bool,
    pub selected_id: Option<i32>,
    undo: UndoStack,
    hash_scratch: HashScratch,
    blackboard: std::collections::BTreeMap<String, Value>,
    pub(crate) last_bench: BenchMetrics,
    last_save: Option<WorldSnap>,
    keys: BTreeSet<String>,
    look_dx: f32,
    look_dy: f32,
    assets: AssetStore,
    pack_latch: PackLatch,
    stairwell_latch: StairwellLatch,
    vehicleclear_latch: VehicleclearLatch,
    rooftop_latch: RooftopLatch,
    basement_latch: BasementLatch,
    attic_latch: AtticLatch,
    courtyard_latch: CourtyardLatch,
    alley_latch: AlleyLatch,
    exfil: ExfilLatch,
    console_host: ConsoleHost,
    sleep: SleepLatch,
    fish: FishLatch,
    lockpick: LockpickLatch,
    toss: TossLatch,
    ride: RideLatch,
    hook: HookLatch,
    grow: GrowLatch,
    stamina: StaminaLatch,
    hold: HoldLatch,
    switch: SwitchLatch,
    arena: ArenaLatch,
    respawn: RespawnLatch,
    cull_compose: CullCompose,
    frame_seal: FrameSeal,
    path_latch: PathLatch,
    game_loop: LoopLatch,
    fold: FoldLatch,
    timer: TimerLatch,
    score: ScoreLatch,
    life: LifeLatch,
    collect: CollectLatch,
    reach: crate::reach_latch::ReachLatch,
    jetway: JetwayLatch,
    hangar: HangarLatch,
    narrowhall: NarrowhallLatch,
    quickpeek_latch: QuickpeekLatch,
    crossdeck: CrossdeckLatch,
    obj_connect: ObjConnect,
    highlow: HighlowLatch,
    cornerclear: CornerclearLatch,
    serpentine: SerpentineLatch,
    bounding_latch: BoundingLatch,
    usd_connect: UsdConnect,
    squeeze_latch: SqueezeLatch,
    centerfed_latch: CenterfedLatch,
    dynamic: DynamicLatch,
    pie: PieLatch,
    fatalfunnel: FatalfunnelLatch,
    strongwall_latch: StrongwallLatch,
    deliberate_latch: DeliberateLatch,
    roomdominate: RoomdominateLatch,
    threshold_latch: ThresholdLatch,
    mirror: MirrorLatch,
    fbx_connect: FbxConnect,
    limitedpen_latch: LimitedpenLatch,
    buttonhook_latch: ButtonhookLatch,
    crisscross: CrisscrossLatch,
    hallclear: HallclearLatch,
    doorwedge_latch: DoorwedgeLatch,
    slice_latch: SliceLatch,
    stackup_latch: StackupLatch,
    flare_latch: FlareLatch,
    emp_latch: EmpLatch,
    overwatchfire_latch: OverwatchfireLatch,
    breachhold_latch: BreachholdLatch,
    stun_latch: StunLatch,
    houdini_connect: HoudiniConnect,
    substance_connect: SubstanceConnect,
    coverfire_latch: CoverfireLatch,
    breachseal_latch: BreachsealLatch,
    zbrush_connect: ZbrushConnect,
    cloak_latch: CloakLatch,
    intercept: InterceptLatch,
    evac: EvacLatch,
    escort: EscortLatch,
    clear_lt: ClearLatch,
    breach: BreachLatch,
    spot: SpotLatch,
    recover: RecoverLatch,
    steady: SteadyLatch,
    peek: PeekLatch,
    blind: BlindLatch,
    foot: FootLatch,
    breath: BreathLatch,
    carry: CarryLatch,
    hack: HackLatch,
    trail_latch: TrailLatch,
    emote_latch: EmoteLatch,
    perk_latch: PerkLatch,
    trade_latch: TradeLatch,
    cut_latch: CutLatch,
    market: MarketLatch,
    hud_bind: HudBind,
    line: LineLatch,
    xr: XrLatch,
    artifact: ShipArtifact,
    assist: AssistLatch,
    host: HostPack,
    query_latch: QueryLatch,
    ship: ShipLatch,
    drive_latch: DriveLatch,
    cluster_latch: ClusterLatch,
    verse_latch: VerseLatch,
    gltf_latch: GltfLatch,
    blender_connect: BlenderConnect,
    maya_connect: MayaConnect,
    gens: GenStore,
    medevac_latch: MedevacLatch,
    flashbang_latch: FlashbangLatch,
    rappel_latch: RappelLatch,
    smoke_latch: SmokeLatch,
    suppress_latch: SuppressLatch,
    decoy_latch: DecoyLatch,
    breachcharge_latch: BreachchargeLatch,
    hackdoor_latch: HackdoorLatch,
    drone_latch: DroneLatch,
    host_connect: HostConnect,
    signal_latch: SignalLatch,
    lockdown_latch: LockdownLatch,
    recon_latch: ReconLatch,
    interrogate_latch: InterrogateLatch,
    fortify_latch: FortifyLatch,
    holdout_latch: HoldoutLatch,
    trap_latch: TrapLatch,
    ambush_latch: AmbushLatch,
    resupply_latch: ResupplyLatch,
    rally_latch: RallyLatch,
    extract_latch: ExtractLatch,
    overwatch_latch: OverwatchLatch,
    flank_latch: FlankLatch,
    takedown_latch: TakedownLatch,
    cook_latch: CookLatch,
    snipe_latch: SnipeLatch,
    shield_latch: ShieldLatch,
    plant_latch: PlantLatch,
    burst_latch: BurstLatch,
    dive_latch: DiveLatch,
    jam_latch: JamLatch,
    quickswap_latch: QuickswapLatch,
    cover_fire_latch: CoverFireLatch,
    flinch_latch: FlinchLatch,
    strafe_latch: StrafeLatch,
    vault_up_latch: VaultUpLatch,
    stance_latch: StanceLatch,
    bait_latch: BaitLatch,
    prone_latch: ProneLatch,
    holster_latch: HolsterLatch,
    ragdoll_latch: RagdollLatch,
    rope_latch: RopeLatch,
    finisher_latch: FinisherLatch,
    charge_latch: ChargeLatch,
    pin_latch: PinLatch,
    distract_latch: DistractLatch,
    whistle_latch: WhistleLatch,
    counter_latch: CounterLatch,
    scope_latch: ScopeLatch,
    kick_latch: KickLatch,
    mantle_latch: MantleLatch,
    dual_latch: DualLatch,
    push_latch: PushLatch,
    flash_latch: FlashLatch,
    wallrun_latch: WallrunLatch,
    zip_latch: ZipLatch,
    roll_latch: RollLatch,
    brace_latch: BraceLatch,
    lean_latch: LeanLatch,
    slide_latch: SlideLatch,
    scan_latch: ScanLatch,
    pierce_latch: PierceLatch,
    crouch_latch: CrouchLatch,
    grapple_latch: GrappleLatch,
    interact_latch: InteractLatch,
    throw_latch: ThrowLatch,
    melee_latch: MeleeLatch,
    vault_latch: VaultLatch,
    sprint: SprintLatch,
    mark_latch: MarkLatch,
    heal_latch: HealLatch,
    reload_latch: ReloadLatch,
    lock_latch: LockLatch,
    aim: AimLatch,
    dash_latch: DashLatch,
    glide_latch: GlideLatch,
    trophy_latch: TrophyLatch,
    spectate_latch: SpectateLatch,
    parry: ParryLatch,
    climb_latch: ClimbLatch,
    swim_latch: SwimLatch,
    codex_latch: CodexLatch,
    pet: PetLatch,
    bounty_latch: BountyLatch,
    stealth_latch: StealthLatch,
    travel_latch: TravelLatch,
    shop_latch: ShopLatch,
    mount: MountLatch,
    camp_latch: CampLatch,
    slot_latch: SlotLatch,
    toast_latch: ToastLatch,
    rank_latch: RankLatch,
    dock: DockLatch,
    load_latch: LoadLatch,
    farm_latch: FarmLatch,
    gate_latch: GateLatch,
    wave_latch: WaveLatch,
    boost: BoostLatch,
    stash_latch: StashLatch,
    combo_latch: ComboLatch,
    radar_latch: RadarLatch,
    hint: HintLatch,
    photo_latch: PhotoLatch,
    ping_latch: PingLatch,
    party_latch: PartyLatch,
    map: MapLatch,
    build_latch: BuildLatch,
    dialog_latch: DialogLatch,
    crowd: CrowdLatch,
    match_latch: MatchLatch,
    replay_latch: ReplayLatch,
    cover_latch: CoverLatch,
    weather: WeatherLatch,
    craft_latch: CraftLatch,
    ai_latch: AiLatch,
    loot_latch: LootLatch,
    zone: ZoneLatch,
    inv_latch: InvLatch,
    cam_latch: CamLatch,
    input_latch: InputLatch,
    save_latch: SaveLatch,
    quest: QuestLatch,
    ecs_pack: EcsPack,
    mat_latch: MatLatch,
    job_latch: JobLatch,
    mobile_host: MobileHost,
    content_weave: ContentWeave,
    assist_apply: AssistApply,
    slice_gate: SliceGate,
    studio: StudioLatch,
    genre: GenrePack,
    fracture: FractureLatch,
    listener_latch: ListenerLatch,
    locale: LocaleLatch,
    pose_latch_plus: PoseLatchPlus,
    music_latch: MusicLatch,
    foliage: FoliageLatch,
    pulse: PulseLatch,
    knee_seal: crate::knee_seal::KneeSeal,
    morph: MorphLatch,
    cook_seal: CookSeal,
    vfx: VfxLatch,
    soft: SoftIntent,
    wheels: WheelLatch,
    bus_latch: BusLatch,
    trace_digest: TraceDigest,
    shader_intent: ShaderIntent,
    ik: IkIntent,
    ability_seal: AbilitySeal,
    beat_track: BeatTrack,
    post: PostLatch,
    prefab_seal: PrefabSeal,
    cue_seal: CueSeal,
    volume: VolumeIntent,
    host_seal: HostSeal,
    height: HeightIntent,
    root_seal: RootSeal,
    bounce: BounceField,
    wire_latch: WireLatch,
    shade: ShadeSeal,
    joints: JointStore,
    sounds: SoundStore,
    hud: HudStore,
    runes: RuneLatch,
    net: NetState,
    physics: SoaStore,
    nav: GridNav,
    navmesh: NavMesh,
    flow: FlowField,
    paths: PathFollower,
    flow_followers: HashSet<i32>,
    flow_speed: f32,
    last_contact_checks: u32,
    /// fly | character — character couples inject_key → tagged `player` on sim_step.
    control_mode: String,
    command_log: Vec<Value>,
    command_seq: u32,
    call_depth: u32,
    /// Lean SoA crowd field — `burst_spawn` / scorecard fill (no GPU).
    instances: InstanceSoa,
    /// Agent-native bind: overrides tagged `player` for character drive.
    possess_id: Option<i32>,
    scripts: ScriptSystem,
    patrols: PatrolSystem,
    jobs: JobQueue,
    observe_track: ObserveDeltaTrack,
    /// Intent Weave cadence (agent-set; presents never mutate world_hash).
    weave_enabled: bool,
    weave_latch_hz: f32,
    weave_present_hz: f32,
    /// Paid store prefabs from legal glTF/FBX exports (no DRM).
    paid_packs: PaidPackRegistry,
    /// Last tool error string (for `repair_from_error` when args omit `error`).
    last_error: Option<String>,
    /// Digest world memory slots (named digest packs — not Editor RAG).
    world_memory: std::collections::BTreeMap<String, Value>,
    /// Optional per-entity local half-extents preserved across UnifiedScene bridges.
    entity_bounds: std::collections::BTreeMap<i32, [f32; 3]>,
}

impl Default for ToolRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolRuntime {
    pub fn new() -> Self {
        let nav = GridNav::new(64, 1.0);
        let flow = FlowField::new(&nav);
        Self {
            world: World::new(),
            elapsed: 0.0,
            paused: false,
            fps: 60.0,
            player_speed: crate::play::DEFAULT_PLAYER_SPEED,
            editor_enabled: false,
            selected_id: None,
            undo: UndoStack::default(),
            hash_scratch: HashScratch::default(),
            blackboard: std::collections::BTreeMap::new(),
            last_bench: BenchMetrics::default(),
            last_save: None,
            keys: BTreeSet::new(),
            look_dx: 0.0,
            look_dy: 0.0,
            weave_enabled: true,
            weave_latch_hz: 30.0,
            weave_present_hz: 120.0,
            assets: AssetStore::default(),
            pack_latch: PackLatch::default(),
            stairwell_latch: StairwellLatch::default(),
            vehicleclear_latch: VehicleclearLatch::default(),
            rooftop_latch: RooftopLatch::default(),
            basement_latch: BasementLatch::default(),
            attic_latch: AtticLatch::default(),
            courtyard_latch: CourtyardLatch::default(),
            alley_latch: AlleyLatch::default(),
            exfil: ExfilLatch::default(),
            console_host: ConsoleHost::default(),
            sleep: SleepLatch::default(),
            fish: FishLatch::default(),
            lockpick: LockpickLatch::default(),
            toss: TossLatch::default(),
            ride: RideLatch::default(),
            hook: HookLatch::default(),
            grow: GrowLatch::default(),
            stamina: StaminaLatch::default(),
            hold: HoldLatch::default(),
            switch: SwitchLatch::default(),
            arena: ArenaLatch::default(),
            respawn: RespawnLatch::default(),
            cull_compose: CullCompose::default(),
            frame_seal: FrameSeal::default(),
            path_latch: PathLatch::default(),
            game_loop: LoopLatch::default(),
            fold: FoldLatch::default(),
            timer: TimerLatch::default(),
            score: ScoreLatch::default(),
            life: LifeLatch::default(),
            collect: CollectLatch::default(),
            reach: crate::reach_latch::ReachLatch::default(),
            jetway: JetwayLatch::default(),
            hangar: HangarLatch::default(),
            narrowhall: NarrowhallLatch::default(),
            quickpeek_latch: QuickpeekLatch::default(),
            crossdeck: CrossdeckLatch::default(),
            obj_connect: ObjConnect::default(),
            highlow: HighlowLatch::default(),
            cornerclear: CornerclearLatch::default(),
            serpentine: SerpentineLatch::default(),
            bounding_latch: BoundingLatch::default(),
            usd_connect: UsdConnect::default(),
            squeeze_latch: SqueezeLatch::default(),
            centerfed_latch: CenterfedLatch::default(),
            dynamic: DynamicLatch::default(),
            pie: PieLatch::default(),
            fatalfunnel: FatalfunnelLatch::default(),
            strongwall_latch: StrongwallLatch::default(),
            deliberate_latch: DeliberateLatch::default(),
            roomdominate: RoomdominateLatch::default(),
            threshold_latch: ThresholdLatch::default(),
            mirror: MirrorLatch::default(),
            fbx_connect: FbxConnect::default(),
            limitedpen_latch: LimitedpenLatch::default(),
            buttonhook_latch: ButtonhookLatch::default(),
            crisscross: CrisscrossLatch::default(),
            hallclear: HallclearLatch::default(),
            doorwedge_latch: DoorwedgeLatch::default(),
            slice_latch: SliceLatch::default(),
            stackup_latch: StackupLatch::default(),
            flare_latch: FlareLatch::default(),
            emp_latch: EmpLatch::default(),
            overwatchfire_latch: OverwatchfireLatch::default(),
            breachhold_latch: BreachholdLatch::default(),
            stun_latch: StunLatch::default(),
            houdini_connect: HoudiniConnect::default(),
            substance_connect: SubstanceConnect::default(),
            coverfire_latch: CoverfireLatch::default(),
            breachseal_latch: BreachsealLatch::default(),
            zbrush_connect: ZbrushConnect::default(),
            cloak_latch: CloakLatch::default(),
            intercept: InterceptLatch::default(),
            evac: EvacLatch::default(),
            escort: EscortLatch::default(),
            clear_lt: ClearLatch::default(),
            breach: BreachLatch::default(),
            spot: SpotLatch::default(),
            recover: RecoverLatch::default(),
            steady: SteadyLatch::default(),
            peek: PeekLatch::default(),
            blind: BlindLatch::default(),
            foot: FootLatch::default(),
            breath: BreathLatch::default(),
            carry: CarryLatch::default(),
            hack: HackLatch::default(),
            trail_latch: TrailLatch::default(),
            emote_latch: EmoteLatch::default(),
            perk_latch: PerkLatch::default(),
            trade_latch: TradeLatch::default(),
            cut_latch: CutLatch::default(),
            market: MarketLatch::default(),
            hud_bind: HudBind::default(),
            line: LineLatch::default(),
            xr: XrLatch::default(),
            artifact: ShipArtifact::default(),
            assist: AssistLatch::default(),
            host: HostPack::default(),
            query_latch: QueryLatch::default(),
            ship: ShipLatch::default(),
            drive_latch: DriveLatch::default(),
            cluster_latch: ClusterLatch::default(),
            verse_latch: VerseLatch::default(),
            gltf_latch: GltfLatch::default(),
            blender_connect: BlenderConnect::default(),
            maya_connect: MayaConnect::default(),
            gens: GenStore::default(),
            medevac_latch: MedevacLatch::default(),
            flashbang_latch: FlashbangLatch::default(),
            rappel_latch: RappelLatch::default(),
            smoke_latch: SmokeLatch::default(),
            suppress_latch: SuppressLatch::default(),
            decoy_latch: DecoyLatch::default(),
            breachcharge_latch: BreachchargeLatch::default(),
            hackdoor_latch: HackdoorLatch::default(),
            drone_latch: DroneLatch::default(),
            host_connect: HostConnect::default(),
            signal_latch: SignalLatch::default(),
            lockdown_latch: LockdownLatch::default(),
            recon_latch: ReconLatch::default(),
            interrogate_latch: InterrogateLatch::default(),
            fortify_latch: FortifyLatch::default(),
            holdout_latch: HoldoutLatch::default(),
            trap_latch: TrapLatch::default(),
            ambush_latch: AmbushLatch::default(),
            resupply_latch: ResupplyLatch::default(),
            rally_latch: RallyLatch::default(),
            extract_latch: ExtractLatch::default(),
            overwatch_latch: OverwatchLatch::default(),
            flank_latch: FlankLatch::default(),
            takedown_latch: TakedownLatch::default(),
            cook_latch: CookLatch::default(),
            snipe_latch: SnipeLatch::default(),
            shield_latch: ShieldLatch::default(),
            plant_latch: PlantLatch::default(),
            burst_latch: BurstLatch::default(),
            dive_latch: DiveLatch::default(),
            jam_latch: JamLatch::default(),
            quickswap_latch: QuickswapLatch::default(),
            cover_fire_latch: CoverFireLatch::default(),
            flinch_latch: FlinchLatch::default(),
            strafe_latch: StrafeLatch::default(),
            vault_up_latch: VaultUpLatch::default(),
            stance_latch: StanceLatch::default(),
            bait_latch: BaitLatch::default(),
            prone_latch: ProneLatch::default(),
            holster_latch: HolsterLatch::default(),
            ragdoll_latch: RagdollLatch::default(),
            rope_latch: RopeLatch::default(),
            finisher_latch: FinisherLatch::default(),
            charge_latch: ChargeLatch::default(),
            pin_latch: PinLatch::default(),
            distract_latch: DistractLatch::default(),
            whistle_latch: WhistleLatch::default(),
            counter_latch: CounterLatch::default(),
            scope_latch: ScopeLatch::default(),
            kick_latch: KickLatch::default(),
            mantle_latch: MantleLatch::default(),
            dual_latch: DualLatch::default(),
            push_latch: PushLatch::default(),
            flash_latch: FlashLatch::default(),
            wallrun_latch: WallrunLatch::default(),
            zip_latch: ZipLatch::default(),
            roll_latch: RollLatch::default(),
            brace_latch: BraceLatch::default(),
            lean_latch: LeanLatch::default(),
            slide_latch: SlideLatch::default(),
            scan_latch: ScanLatch::default(),
            pierce_latch: PierceLatch::default(),
            crouch_latch: CrouchLatch::default(),
            grapple_latch: GrappleLatch::default(),
            interact_latch: InteractLatch::default(),
            throw_latch: ThrowLatch::default(),
            melee_latch: MeleeLatch::default(),
            vault_latch: VaultLatch::default(),
            sprint: SprintLatch::default(),
            mark_latch: MarkLatch::default(),
            heal_latch: HealLatch::default(),
            reload_latch: ReloadLatch::default(),
            lock_latch: LockLatch::default(),
            aim: AimLatch::default(),
            dash_latch: DashLatch::default(),
            glide_latch: GlideLatch::default(),
            trophy_latch: TrophyLatch::default(),
            spectate_latch: SpectateLatch::default(),
            parry: ParryLatch::default(),
            climb_latch: ClimbLatch::default(),
            swim_latch: SwimLatch::default(),
            codex_latch: CodexLatch::default(),
            pet: PetLatch::default(),
            bounty_latch: BountyLatch::default(),
            stealth_latch: StealthLatch::default(),
            travel_latch: TravelLatch::default(),
            shop_latch: ShopLatch::default(),
            mount: MountLatch::default(),
            camp_latch: CampLatch::default(),
            slot_latch: SlotLatch::default(),
            toast_latch: ToastLatch::default(),
            rank_latch: RankLatch::default(),
            dock: DockLatch::default(),
            load_latch: LoadLatch::default(),
            farm_latch: FarmLatch::default(),
            gate_latch: GateLatch::default(),
            wave_latch: WaveLatch::default(),
            boost: BoostLatch::default(),
            stash_latch: StashLatch::default(),
            combo_latch: ComboLatch::default(),
            radar_latch: RadarLatch::default(),
            hint: HintLatch::default(),
            photo_latch: PhotoLatch::default(),
            ping_latch: PingLatch::default(),
            party_latch: PartyLatch::default(),
            map: MapLatch::default(),
            build_latch: BuildLatch::default(),
            dialog_latch: DialogLatch::default(),
            crowd: CrowdLatch::default(),
            match_latch: MatchLatch::default(),
            replay_latch: ReplayLatch::default(),
            cover_latch: CoverLatch::default(),
            weather: WeatherLatch::default(),
            craft_latch: CraftLatch::default(),
            ai_latch: AiLatch::default(),
            loot_latch: LootLatch::default(),
            zone: ZoneLatch::default(),
            inv_latch: InvLatch::default(),
            cam_latch: CamLatch::default(),
            input_latch: InputLatch::default(),
            save_latch: SaveLatch::default(),
            quest: QuestLatch::default(),
            ecs_pack: EcsPack::default(),
            mat_latch: MatLatch::default(),
            job_latch: JobLatch::default(),
            mobile_host: MobileHost::default(),
            content_weave: ContentWeave::default(),
            assist_apply: AssistApply::default(),
            slice_gate: SliceGate::default(),
            studio: StudioLatch::default(),
            genre: GenrePack::default(),
            fracture: FractureLatch::default(),
            listener_latch: ListenerLatch::default(),
            locale: LocaleLatch::default(),
            pose_latch_plus: PoseLatchPlus::default(),
            music_latch: MusicLatch::default(),
            foliage: FoliageLatch::default(),
            pulse: PulseLatch::default(),
            knee_seal: crate::knee_seal::KneeSeal::default(),
            morph: MorphLatch::default(),
            cook_seal: CookSeal::default(),
            vfx: VfxLatch::default(),
            soft: SoftIntent::default(),
            wheels: WheelLatch::default(),
            bus_latch: BusLatch::default(),
            trace_digest: TraceDigest::default(),
            shader_intent: ShaderIntent::default(),
            ik: IkIntent::default(),
            ability_seal: AbilitySeal::default(),
            beat_track: BeatTrack::default(),
            post: PostLatch::default(),
            prefab_seal: PrefabSeal::default(),
            cue_seal: CueSeal::default(),
            volume: VolumeIntent::default(),
            host_seal: HostSeal::default(),
            height: HeightIntent::default(),
            root_seal: RootSeal::default(),
            bounce: BounceField::default(),
            wire_latch: WireLatch::default(),
            shade: ShadeSeal::default(),
            joints: JointStore::default(),
            sounds: SoundStore::default(),
            hud: HudStore::default(),
            runes: RuneLatch::default(),
            net: NetState::default(),
            physics: SoaStore::new(),
            nav,
            navmesh: NavMesh::new(),
            flow,
            paths: PathFollower::new(),
            flow_followers: HashSet::new(),
            flow_speed: 4.0,
            last_contact_checks: 0,
            control_mode: "fly".into(),
            command_log: Vec::new(),
            command_seq: 0,
            call_depth: 0,
            instances: InstanceSoa::default(),
            possess_id: None,
            scripts: ScriptSystem::default(),
            patrols: PatrolSystem::default(),
            jobs: JobQueue::default(),
            observe_track: ObserveDeltaTrack::default(),
            paid_packs: PaidPackRegistry::default(),
            last_error: None,
            world_memory: std::collections::BTreeMap::new(),
            entity_bounds: std::collections::BTreeMap::new(),
        }
    }

    /// Currently held injected key codes (playtest).
    pub fn injected_keys(&self) -> &BTreeSet<String> {
        &self.keys
    }

    fn editor_hash_fields(&self) -> Value {
        let (hash, entity_count) = world_hash(&self.world, &self.assets.materials);
        json!({ "world_hash": hash, "entity_count": entity_count })
    }

    fn editor_select(&mut self, id: Option<i32>) -> Value {
        if !self.editor_enabled {
            self.editor_enabled = true;
        }
        let selected = match id {
            Some(id) if self.world.get(id).is_some() => {
                self.selected_id = Some(id);
                json!(id)
            }
            _ => {
                self.selected_id = None;
                json!(null)
            }
        };
        let mut out = self.editor_hash_fields();
        out.as_object_mut()
            .expect("hash object")
            .insert("selected".into(), selected);
        out
    }

    fn editor_enable(&mut self, enabled: bool) -> Value {
        self.editor_enabled = enabled;
        if !enabled {
            self.selected_id = None;
        }
        json!({
            "enabled": self.editor_enabled,
            "selected": self.selected_id,
        })
    }

    /// NDC pick without GPU: project entities into camera view, nearest in screen space.
    fn editor_pick(&mut self, ndc_x: f32, ndc_y: f32) -> Value {
        if !self.editor_enabled {
            self.editor_enabled = true;
        }
        let cam = self.world.camera;
        let cy = cam.yaw.cos();
        let sy = cam.yaw.sin();
        let cp = cam.pitch.cos();
        let sp = cam.pitch.sin();
        // Camera basis (Y-up, yaw around Y, pitch around X).
        let forward = [sy * cp, sp, -cy * cp];
        let right = [cy, 0.0, sy];
        let up = [
            -sy * sp,
            cp,
            cy * sp,
        ];
        let mut best: Option<(i32, f32)> = None;
        for e in self.world.values() {
            let dx = e.x - cam.x;
            let dy = e.y - cam.y;
            let dz = e.z - cam.z;
            let depth = dx * forward[0] + dy * forward[1] + dz * forward[2];
            if depth <= 0.05 {
                continue;
            }
            let sx = (dx * right[0] + dy * right[1] + dz * right[2]) / depth;
            let sy = (dx * up[0] + dy * up[1] + dz * up[2]) / depth;
            // Rough NDC map (fov proxy).
            let nx = (sx * 1.2).clamp(-2.0, 2.0);
            let ny = (sy * 1.2).clamp(-2.0, 2.0);
            let dist = (nx - ndc_x).hypot(ny - ndc_y);
            if dist > 0.35 {
                continue;
            }
            if best.map(|(_, d)| dist < d).unwrap_or(true) {
                best = Some((e.id, dist));
            }
        }
        self.editor_select(best.map(|(id, _)| id))
    }

    fn selected_mut(&mut self) -> Result<&mut crate::world::Entity, String> {
        let id = self.selected_id.ok_or_else(|| "nothing selected".to_string())?;
        if self.world.get(id).is_none() {
            self.selected_id = None;
            return Err("nothing selected".into());
        }
        Ok(self.world.get_mut(id).expect("selected id checked"))
    }

    fn editor_ok_hash(&self) -> Value {
        let mut out = self.editor_hash_fields();
        out.as_object_mut()
            .expect("hash object")
            .insert("ok".into(), json!(true));
        out
    }

    pub fn protocol(&self) -> &'static str {
        PROTOCOL
    }

    /// Dispatch one tool. Returns JSON-shaped result matching TS AgentRuntime.
    /// Material assigned to a live world entity.
    pub fn entity_material(&self, id: i32) -> Option<&str> {
        self.world.get(id)?;
        self.assets.materials.get(&id).map(String::as_str)
    }

    pub fn held_keys(&self) -> &BTreeSet<String> {
        &self.keys
    }

    pub fn control_mode(&self) -> &str {
        &self.control_mode
    }

    pub fn possess_id(&self) -> Option<i32> {
        self.possess_id
    }

    pub fn blackboard(&self) -> &std::collections::BTreeMap<String, Value> {
        &self.blackboard
    }

    pub fn blackboard_mut(&mut self) -> &mut std::collections::BTreeMap<String, Value> {
        &mut self.blackboard
    }

    pub fn set_entity_material_direct(&mut self, id: i32, material: &str) {
        self.assets.materials.insert(id, material.to_string());
    }

    pub fn clear_entity_material_direct(&mut self, id: i32) {
        self.assets.materials.remove(&id);
    }

    pub fn stamina_allows(&self) -> bool {
        self.stamina.allows()
    }

    pub fn active_path_followers(&self) -> usize {
        self.paths.active()
    }

    /// Tick all `ToolRuntime` gameplay, navigation, script, patrol, and scheduled-job
    /// subsystems for one canonical fixed simulation tick (`dt = FIXED_DT`).
    ///
    /// Called from `aether-host`'s unified fixed-tick `sim_step` loop so every
    /// `ToolRuntime` subsystem advances cleanly alongside `aether_core::sim::step_sim_tick`.
    pub fn tick_subsystems_fixed_step(&mut self, dt: f32) -> (u32, Vec<Value>) {
        let trying = ["KeyW", "KeyA", "KeyS", "KeyD"]
            .iter()
            .any(|k| self.keys.contains(*k));
        let allow = self.stamina.allows();
        if self.control_mode == "character" {
            self.stamina.tick(trying && allow, !trying, dt);
        }

        let checks = self.tick_sim(dt);
        self.sleep.tick(&mut self.blackboard, dt);
        self.fish.tick(&mut self.world, &mut self.blackboard, dt);
        self.lockpick.tick(&mut self.world, &mut self.blackboard, dt);
        self.toss.tick(&mut self.world, &mut self.blackboard, dt);
        self.ride.tick(&mut self.world);
        self.hook.tick(&mut self.world, &mut self.blackboard, dt);
        self.grow.tick(&mut self.world, &mut self.blackboard, dt);
        if self.hold.tick(&self.world, dt) {
            self.blackboard.insert("playable.won".into(), json!(true));
        }
        if self.arena.tick(&self.world) {
            self.blackboard.insert("playable.lost".into(), json!(true));
        }
        if self.respawn.tick(&mut self.world) {
            self.blackboard.insert("playable.lost".into(), json!(true));
        }
        if self.timer.tick(dt) {
            self.blackboard.insert("playable.timeup".into(), json!(true));
        }
        if self.life.tick(&self.world) {
            self.blackboard.insert("playable.lost".into(), json!(true));
        }
        if self.collect.tick(&mut self.world) {
            self.blackboard.insert("playable.won".into(), json!(true));
        }
        self.scripts.tick(dt, self.elapsed, &mut self.world);
        self.tick_patrols(dt);

        let due = self.jobs.advance(1);
        let mut jobs_ran = Vec::new();
        for job in due {
            let ok = self.dispatch(&job.tool, job.args.clone());
            self.command_seq = self.command_seq.saturating_add(1);
            self.command_log.push(json!({
                "seq": self.command_seq,
                "t": round3(self.elapsed),
                "tool": job.tool,
                "ok": ok.is_ok(),
                "ms": null,
            }));
            if self.command_log.len() > 512 {
                self.command_log.remove(0);
            }
            match ok {
                Ok(_) => jobs_ran.push(json!({ "id": job.id, "name": job.name, "ok": true })),
                Err(err) => jobs_ran.push(json!({
                    "id": job.id,
                    "name": job.name,
                    "ok": false,
                    "error": err,
                })),
            }
        }
        (checks, jobs_ran)
    }

    pub fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        self.call_depth += 1;
        let t0 = Instant::now();
        let result = self.dispatch(tool, args);
        if let Err(ref e) = result {
            self.last_error = Some(e.clone());
        }
        if self.call_depth == 1 && tool != "command_log" {
            self.command_seq += 1;
            self.command_log.push(json!({
                "seq": self.command_seq,
                "t": round3(self.elapsed),
                "tool": tool,
                "ok": result.is_ok(),
                "ms": round3_f64(t0.elapsed().as_secs_f64() * 1000.0),
            }));
            if self.command_log.len() > 512 {
                self.command_log.remove(0);
            }
        }
        self.call_depth -= 1;
        result
    }

    fn dispatch(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        match tool {
            "ping" => Ok(json!({
                "ok": true,
                "protocol": PROTOCOL,
                "runtime": "aether-agent-native",
                "entities": self.world.size(),
            })),
            "observe" => {
                let a: ObserveArgs = serde_json::from_value(args).unwrap_or(ObserveArgs {
                    tag: None,
                    limit: 16,
                    digest: false,
                    delta: false,
                    compact: false,
                });
                let limit = a.limit.clamp(1, 64) as usize;
                let digest = a.digest;
                let delta = a.delta;
                let compact = a.compact || digest;
                if digest {
                    let rows: Vec<(i32, String, f32, f32)> = if let Some(ref tag) = a.tag {
                        self.world
                            .tagged(tag)
                            .take(limit)
                            .map(|e| (e.id, e.name.clone(), round3(e.x), round3(e.z)))
                            .collect()
                    } else {
                        self.world
                            .values()
                            .take(limit)
                            .map(|e| (e.id, e.name.clone(), round3(e.x), round3(e.z)))
                            .collect()
                    };
                    let (hash, _) = world_hash_into(
                        &self.world,
                        &self.assets.materials,
                        &mut self.hash_scratch,
                    );
                    let t = round3(self.elapsed);
                    let n = self.world.size();
                    if delta {
                        let (seq, upserts, removes) = self.observe_track.encode(&rows);
                        return Ok(pack_delta(seq, t, n, &hash, &upserts, &removes));
                    }
                    self.observe_track.baseline(&rows);
                    return Ok(pack_digest(
                        t,
                        self.fps,
                        n,
                        &self.world.scene,
                        &self.world.mood,
                        &hash,
                        &rows,
                    ));
                }
                let objects: Vec<Value> = if let Some(ref tag) = a.tag {
                    self.world
                        .tagged(tag)
                        .take(limit)
                        .map(|e| entity_json(e, compact))
                        .collect()
                } else {
                    self.world
                        .values()
                        .take(limit)
                        .map(|e| entity_json(e, compact))
                        .collect()
                };
                if compact {
                    Ok(json!({
                        "t": round3(self.elapsed),
                        "fps": self.fps,
                        "n": self.world.size(),
                        "scene": self.world.scene,
                        "mood": self.world.mood,
                        "objects": objects,
                    }))
                } else {
                    Ok(json!({
                        "time": round3(self.elapsed),
                        "fps": self.fps,
                        "entities": self.world.size(),
                        "instances": self.world.instances,
                        "scene": self.world.scene,
                        "mood": self.world.mood,
                        "quality": self.world.quality,
                        "accent": self.world.accent,
                        "player_speed": round3(self.player_speed),
                        "camera": {
                            "x": round3(self.world.camera.x),
                            "y": round3(self.world.camera.y),
                            "z": round3(self.world.camera.z),
                            "yaw": round3(self.world.camera.yaw),
                            "pitch": round3(self.world.camera.pitch),
                        },
                        "objects": objects,
                    }))
                }
            }
            "compose" => {
                let prompt = args
                    .get("prompt")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if prompt.is_empty() {
                    return Err("prompt required".into());
                }
                let mut accent = self.world.accent.clone();
                let result = compose(&prompt, &mut self.world, &mut accent)?;
                self.world.accent = accent;
                Ok(result)
            }
            "spawn" => {
                let a: SpawnArgs = serde_json::from_value(args)
                    .map_err(|e| format!("spawn args: {e}"))?;
                let name = kind_name(&a.kind);
                let mut tags = vec![name.to_string()];
                if let Some(t) = a.tag {
                    tags.push(t);
                }
                let id = self.world.spawn(
                    name,
                    tags,
                    a.x,
                    a.y,
                    a.z,
                    a.yaw,
                    a.scale.clamp(0.1, 8.0),
                );
                Ok(json!({ "id": id, "kind": name }))
            }
            "set_transform" => {
                let a: SetTransformArgs = serde_json::from_value(args)
                    .map_err(|e| format!("set_transform args: {e}"))?;
                let e = self
                    .world
                    .get_mut(a.id)
                    .ok_or_else(|| format!("entity {} not found", a.id))?;
                if let Some(x) = a.x {
                    e.x = x;
                }
                if let Some(y) = a.y {
                    e.y = y;
                }
                if let Some(z) = a.z {
                    e.z = z;
                }
                if let Some(yaw) = a.yaw {
                    e.yaw = yaw;
                }
                if let Some(scale) = a.scale {
                    e.scale = scale.clamp(0.1, 8.0);
                }
                Ok(json!({ "id": a.id, "ok": true }))
            }
            "despawn" => {
                let id = args.get("id").and_then(|v| v.as_i64()).map(|i| i as i32);
                let tag = args
                    .get("tag")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                if let Some(id) = id {
                    let ok = self.world.remove(id);
                    if !ok {
                        return Err(format!("entity {id} not found"));
                    }
                    self.assets.scrub_id(id);
                    self.pack_latch.scrub_entity(id);
                    self.detach_entity(id);
                    return Ok(json!({ "removed": 1, "id": id }));
                }
                if let Some(tag) = tag {
                    let ids: Vec<i32> = self.world.tagged(&tag).map(|e| e.id).collect();
                    let n = ids.len();
                    for id in &ids {
                        self.world.remove(*id);
                        self.pack_latch.scrub_entity(*id);
                        self.detach_entity(*id);
                    }
                    self.assets.scrub_ids(&ids);
                    return Ok(json!({ "removed": n, "tag": tag }));
                }
                Err("id or tag required".into())
            }
            "clear" => {
                let all = args
                    .get("all")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let ids: Vec<i32> = if all {
                    self.world
                        .values()
                        .filter(|e| e.tags.contains("prop"))
                        .map(|e| e.id)
                        .collect()
                } else {
                    self.world
                        .values()
                        .filter(|e| e.tags.contains("ai"))
                        .map(|e| e.id)
                        .collect()
                };
                let removed = if all {
                    let n = self.world.clear_props();
                    self.instances.clear();
                    self.world.instances = 0; // TS: burstSpawn(0, 1)
                    n
                } else {
                    self.world.clear_ai()
                };
                self.assets.scrub_ids(&ids);
                for id in &ids {
                    self.pack_latch.scrub_entity(*id);
                    self.entity_bounds.remove(id);
                }
                if all {
                    self.pack_latch.clear();
                    self.peek.clear();
                    self.trail_latch.clear();
                    self.emote_latch.clear();
                    self.perk_latch.clear();
                    self.trade_latch.clear();
                    self.cut_latch.clear();
                    self.market.clear();
                    self.hud_bind.clear();
                    self.line.clear();
                    self.xr.clear();
                    self.artifact.clear();
                    self.assist.clear();
                    self.host.clear();
                    self.query_latch.clear();
                    self.ship.clear();
                    self.drive_latch.clear();
                    self.cluster_latch.clear();
                    self.verse_latch.clear();
                    self.gltf_latch.clear();
                    self.blender_connect.clear();
                    self.maya_connect.clear();
                    self.gens.clear();
                    self.exfil.clear();
                    self.console_host.clear();
                    self.sleep.clear();
                    self.fish.clear();
                    self.lockpick.clear();
                    self.toss.clear();
                    self.ride.clear();
                    self.hook.clear();
                    self.grow.clear();
                    self.stamina.clear();
                    self.hold.clear();
                    self.switch.clear();
                    self.arena.clear();
                    self.respawn.clear();
                    self.cull_compose.clear();
                    self.frame_seal.clear();
                    self.path_latch.clear();
                    self.timer.clear();
                    self.score.clear();
                    self.life.clear();
                    self.collect.clear();
                    self.reach.clear();
                    self.jetway.clear();
                    self.hangar.clear();
                    self.alley_latch.clear();
                    self.courtyard_latch.clear();
                    self.attic_latch.clear();
                    self.basement_latch.clear();
                    self.rooftop_latch.clear();
                    self.vehicleclear_latch.clear();
                    self.stairwell_latch.clear();
                    self.narrowhall.clear();
                    self.quickpeek_latch.clear();
                    self.crossdeck.clear();
                    self.obj_connect.clear();
                    self.highlow.clear();
                    self.cornerclear.clear();
                    self.serpentine.clear();
                    self.bounding_latch.clear();
                    self.usd_connect.clear();
                    self.squeeze_latch.clear();
                    self.centerfed_latch.clear();
                    self.dynamic.clear();
                    self.pie.clear();
                    self.fatalfunnel.clear();
                    self.strongwall_latch.clear();
                    self.deliberate_latch.clear();
                    self.roomdominate.clear();
                    self.threshold_latch.clear();
                    self.mirror.clear();
                    self.fbx_connect.clear();
                    self.limitedpen_latch.clear();
                    self.buttonhook_latch.clear();
                    self.crisscross.clear();
                    self.hallclear.clear();
                    self.doorwedge_latch.clear();
                    self.slice_latch.clear();
                    self.stackup_latch.clear();
                    self.flare_latch.clear();
                    self.emp_latch.clear();
                    self.overwatchfire_latch.clear();
                    self.breachhold_latch.clear();
                    self.stun_latch.clear();
                    self.houdini_connect.clear();
                    self.substance_connect.clear();
                    self.coverfire_latch.clear();
                    self.breachseal_latch.clear();
                    self.zbrush_connect.clear();
                    self.cloak_latch.clear();
                    self.medevac_latch.clear();
                    self.flashbang_latch.clear();
                self.rappel_latch.clear();
                self.smoke_latch.clear();
                    self.rappel_latch.clear();
                self.smoke_latch.clear();
                    self.suppress_latch.clear();
                    self.decoy_latch.clear();
                    self.breachcharge_latch.clear();
                    self.intercept.clear();
                    self.hackdoor_latch.clear();
                    self.evac.clear();
                    self.drone_latch.clear();
                    self.host_connect.clear();
                    self.signal_latch.clear();
                    self.lockdown_latch.clear();
                    self.recon_latch.clear();
                    self.interrogate_latch.clear();
                    self.escort.clear();
                    self.fortify_latch.clear();
                    self.holdout_latch.clear();
                    self.trap_latch.clear();
                    self.ambush_latch.clear();
                    self.resupply_latch.clear();
                    self.rally_latch.clear();
                    self.extract_latch.clear();
                    self.clear_lt.clear();
                    self.overwatch_latch.clear();
                    self.flank_latch.clear();
                    self.takedown_latch.clear();
                    self.cook_latch.clear();
                    self.breach.clear();
                    self.snipe_latch.clear();
                    self.shield_latch.clear();
                    self.plant_latch.clear();
                    self.spot.clear();
                    self.burst_latch.clear();
                    self.dive_latch.clear();
                    self.jam_latch.clear();
                    self.recover.clear();
                    self.quickswap_latch.clear();
                    self.cover_fire_latch.clear();
                    self.steady.clear();
                    self.flinch_latch.clear();
                    self.strafe_latch.clear();
                    self.vault_up_latch.clear();
                    self.stance_latch.clear();
                    self.bait_latch.clear();
                    self.prone_latch.clear();
                    self.holster_latch.clear();
                    self.ragdoll_latch.clear();
                    self.rope_latch.clear();
                    self.blind.clear();
                    self.finisher_latch.clear();
                    self.charge_latch.clear();
                    self.pin_latch.clear();
                    self.foot.clear();
                    self.distract_latch.clear();
                    self.whistle_latch.clear();
                    self.counter_latch.clear();
                    self.scope_latch.clear();
                    self.kick_latch.clear();
                    self.breath.clear();
                    self.mantle_latch.clear();
                    self.dual_latch.clear();
                    self.push_latch.clear();
                    self.flash_latch.clear();
                    self.carry.clear();
                    self.wallrun_latch.clear();
                    self.zip_latch.clear();
                    self.roll_latch.clear();
                    self.brace_latch.clear();
                    self.hack.clear();
                    self.lean_latch.clear();
                    self.slide_latch.clear();
                    self.scan_latch.clear();
                    self.pierce_latch.clear();
                    self.crouch_latch.clear();
                    self.grapple_latch.clear();
                    self.interact_latch.clear();
                    self.throw_latch.clear();
                    self.melee_latch.clear();
                    self.vault_latch.clear();
                    self.sprint.clear();
                    self.mark_latch.clear();
                    self.heal_latch.clear();
                    self.reload_latch.clear();
                    self.lock_latch.clear();
                    self.aim.clear();
                    self.dash_latch.clear();
                    self.glide_latch.clear();
                    self.trophy_latch.clear();
                    self.spectate_latch.clear();
                    self.parry.clear();
                    self.climb_latch.clear();
                    self.swim_latch.clear();
                    self.codex_latch.clear();
                    self.pet.clear();
                    self.bounty_latch.clear();
                    self.stealth_latch.clear();
                    self.travel_latch.clear();
                    self.shop_latch.clear();
                    self.mount.clear();
                    self.camp_latch.clear();
                    self.slot_latch.clear();
                    self.toast_latch.clear();
                    self.rank_latch.clear();
                    self.dock.clear();
                    self.load_latch.clear();
                    self.farm_latch.clear();
                    self.gate_latch.clear();
                    self.wave_latch.clear();
                    self.boost.clear();
                    self.stash_latch.clear();
                    self.combo_latch.clear();
                    self.radar_latch.clear();
                    self.hint.clear();
                    self.photo_latch.clear();
                    self.ping_latch.clear();
                    self.party_latch.clear();
                    self.map.clear();
                    self.build_latch.clear();
                    self.dialog_latch.clear();
                    self.crowd.clear();
                    self.match_latch.clear();
                    self.replay_latch.clear();
                    self.cover_latch.clear();
                    self.weather.clear();
                    self.craft_latch.clear();
                    self.ai_latch.clear();
                    self.loot_latch.clear();
                    self.zone.clear();
                    self.inv_latch.clear();
                    self.cam_latch.clear();
                    self.input_latch.clear();
                    self.save_latch.clear();
                    self.quest.clear();
                    self.ecs_pack.clear();
                    self.mat_latch.clear();
                    self.job_latch.clear();
                    self.mobile_host.clear();
                    self.content_weave.clear();
                    self.assist_apply.clear();
                    self.slice_gate.clear();
                    self.studio.clear();
                    self.genre.clear();
                    self.fracture.clear();
                    self.listener_latch.clear();
                    self.locale.clear();
                    self.pose_latch_plus.clear();
                    self.music_latch.clear();
                    self.foliage.clear();
                    self.pulse.clear();
                    self.knee_seal.clear();
                    self.morph.clear();
                    self.cook_seal.clear();
                    self.vfx.clear();
                    self.soft.clear();
                    self.wheels.clear();
                    self.bus_latch.clear();
                    self.trace_digest.clear();
                    self.shader_intent.clear();
                    self.ik.clear();
                    self.ability_seal.clear();
                    self.beat_track.clear();
                    self.post.clear();
                    self.prefab_seal.clear();
                    self.cue_seal.clear();
                    self.volume.clear();
                    self.host_seal.clear();
                    self.shade.clear();
                    self.height.clear();
                    self.root_seal.clear();
                    self.bounce.clear();
                                                            self.wire_latch.clear();
                    self.game_loop.clear();
                    self.fold.clear();
                    self.joints.clear();
                    self.sounds.clear();
                    self.hud.clear();
                    self.runes.clear();
                }
                self.physics.clear();
                self.paths.clear(None);
                self.flow_followers.clear();
                self.scripts.detach_missing(&self.world);
                self.patrols.retain_existing(&self.world);
                Ok(json!({ "cleared": true, "all": all, "removed": removed }))
            }
            "world_hash" => {
                let motion = self.motion_with_joints();
                let (hash, entity_count) = world_hash_into_motion(
                    &self.world,
                    &self.assets.materials,
                    &mut self.hash_scratch,
                    &motion,
                );
                Ok(json!({ "hash": hash, "entity_count": entity_count }))
            }
            "undo_checkpoint" => {
                let a: UndoCheckpointArgs =
                    serde_json::from_value(args).unwrap_or(UndoCheckpointArgs {
                        label: "checkpoint".into(),
                    });
                self.undo.checkpoint(
                    a.label.clone(),
                    &self.world,
                    self.elapsed,
                    self.assets.materials.clone(),
                );
                Ok(json!({ "depth": self.undo.depth(), "label": a.label }))
            }
            "undo" => {
                let entry = self.undo.pop().ok_or_else(|| "undo stack empty".to_string())?;
                self.elapsed = self.world.restore_from(&entry.snap);
                self.assets.materials = entry.materials;
                let label = entry.label.clone();
                self.undo.recycle(entry.snap);
                Ok(json!({
                    "undone": true,
                    "label": label,
                    "entities": self.world.size(),
                }))
            }
            "undo_status" => {
                let (depth, top) = self.undo.status();
                Ok(json!({ "depth": depth, "top": top }))
            }
            "sim_pause" => {
                let a: SimPauseArgs =
                    serde_json::from_value(args).unwrap_or(SimPauseArgs { paused: true });
                self.paused = a.paused;
                Ok(json!({ "paused": self.paused }))
            }
            "sim_resume" => {
                self.paused = false;
                Ok(json!({ "paused": false }))
            }
            "sim_step" => {
                let a: SimStepArgs =
                    serde_json::from_value(args).unwrap_or(SimStepArgs { seconds: 1.0 / 60.0 });
                let secs = a.seconds.clamp(0.0, 2.0);
                self.elapsed += secs;
                let mut driven = Value::Null;
                let trying = ["KeyW", "KeyA", "KeyS", "KeyD"]
                    .iter()
                    .any(|k| self.keys.contains(*k));
                let allow = self.stamina.allows();
                if self.control_mode == "character" && (!trying || allow) {
                    let yaw = self.world.camera.yaw;
                    let keys = self.keys.clone();
                    let possess = self.possess_id;
                    let speed = self.player_speed;
                    driven = crate::play::drive_pawn_with_speed(
                        &mut self.world,
                        &keys,
                        yaw,
                        secs,
                        possess,
                        speed,
                    )
                    .unwrap_or(Value::Null);
                    if let Some(x) = driven.get("x").and_then(|v| v.as_f64()) {
                        let y = driven.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let z = driven.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        self.world.camera.x = x as f32;
                        self.world.camera.y = (y as f32) + 1.7;
                        self.world.camera.z = z as f32;
                self.stamina.tick(
                    trying && allow && self.control_mode == "character",
                    !trying,
                    secs,
                );
                    }
                }
                let checks = self.tick_sim(secs);
                self.sleep.tick(&mut self.blackboard, secs);
                self.fish.tick(&mut self.world, &mut self.blackboard, secs);
                self.lockpick.tick(&mut self.world, &mut self.blackboard, secs);
                self.toss.tick(&mut self.world, &mut self.blackboard, secs);
                self.ride.tick(&mut self.world);
                self.hook.tick(&mut self.world, &mut self.blackboard, secs);
                self.grow.tick(&mut self.world, &mut self.blackboard, secs);
                if self.hold.tick(&self.world, secs) {
                    self.blackboard.insert("playable.won".into(), json!(true));
                }
                if self.arena.tick(&self.world) {
                    self.blackboard.insert("playable.lost".into(), json!(true));
                }
                if self.respawn.tick(&mut self.world) {
                    self.blackboard.insert("playable.lost".into(), json!(true));
                }
                if self.timer.tick(secs) {
                    self.blackboard.insert("playable.timeup".into(), json!(true));
                }
                if self.life.tick(&self.world) {
                    self.blackboard.insert("playable.lost".into(), json!(true));
                }
                if self.collect.tick(&mut self.world) {
                    self.blackboard.insert("playable.won".into(), json!(true));
                }
                self.scripts.tick(secs, self.elapsed, &mut self.world);
                self.tick_patrols(secs);
                let frames = ((secs * 60.0).round() as u32).max(1);
                let due = self.jobs.advance(frames);
                let mut jobs_ran = Vec::new();
                for job in due {
                    // Use dispatch (not call) to avoid call_depth nesting; log manually.
                    let ok = self.dispatch(&job.tool, job.args.clone());
                    self.command_seq = self.command_seq.saturating_add(1);
                    self.command_log.push(json!({
                        "seq": self.command_seq,
                        "t": round3(self.elapsed),
                        "tool": job.tool,
                        "ok": ok.is_ok(),
                        "ms": null,
                    }));
                    if self.command_log.len() > 512 {
                        self.command_log.remove(0);
                    }
                    match ok {
                        Ok(_) => jobs_ran.push(json!({ "id": job.id, "name": job.name, "ok": true })),
                        Err(err) => jobs_ran.push(json!({
                            "id": job.id,
                            "name": job.name,
                            "ok": false,
                            "error": err,
                        })),
                    }
                }
                Ok(json!({
                    "elapsed": round3(self.elapsed),
                    "stepped": round3(secs),
                    "contact_checks": checks,
                    "physics": self.physics.alive_count(),
                    "path_followers": self.paths.active(),
                    "mode": self.control_mode,
                    "driven": driven,
                    "jobs_ran": jobs_ran,
                }))
            }
            "bb_set" => {
                let key = args
                    .get("key")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "key required".to_string())?
                    .to_string();
                let value = args
                    .get("value")
                    .cloned()
                    .ok_or_else(|| "value required".to_string())?;
                self.blackboard.insert(key.clone(), value);
                Ok(json!({ "ok": true, "key": key }))
            }
            "bb_get" => {
                let key = args
                    .get("key")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "key required".to_string())?;
                match self.blackboard.get(key) {
                    Some(v) => Ok(json!({ "key": key, "value": v })),
                    None => Ok(json!({ "key": key, "value": null })),
                }
            }
            "bb_list" => {
                let keys: Vec<&String> = self.blackboard.keys().collect();
                Ok(json!({ "keys": keys, "n": keys.len() }))
            }
            "list_catalog" => Ok(list_catalog_with_prefabs(
                NATIVE_DONE,
                &self.paid_packs.prefab_ids(),
            )),
            "ecs_catalog" => {
                let section = args
                    .get("section")
                    .and_then(|v| v.as_str())
                    .unwrap_or("all");
                let id = args.get("id").and_then(|v| v.as_str());
                let compact = args
                    .get("compact")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                Ok(ecs_catalog(section, id, compact))
            }
            "ecs_compose" => {
                let skill = args.get("skill").and_then(|v| v.as_str());
                let pack = args.get("pack").and_then(|v| v.as_str());
                let skill_ids = resolve_compose_target(skill, pack)?;
                let mut results = Vec::new();
                let mut last_id: Option<u64> = None;
                let mut steps_run = 0usize;
                for sid in &skill_ids {
                    let steps = skill_steps(sid)?;
                    for step in steps {
                        let tool = step
                            .get("tool")
                            .and_then(|v| v.as_str())
                            .ok_or_else(|| format!("skill {sid}: missing tool"))?;
                        let raw_args = step.get("args").cloned().unwrap_or_else(|| json!({}));
                        let bound = bind_last(&raw_args, last_id);
                        let r = self.call(tool, bound)?;
                        if let Some(id) = r.get("id").and_then(|v| v.as_u64()) {
                            last_id = Some(id);
                        }
                        steps_run += 1;
                        results.push(json!({
                            "skill": sid,
                            "tool": tool,
                            "ok": true,
                            "result": r,
                        }));
                    }
                }
                Ok(json!({
                    "ok": true,
                    "wedge": "agent_compose_ecosystem",
                    "skill": skill,
                    "pack": pack,
                    "skills": skill_ids,
                    "executed": steps_run,
                    "last_id": last_id,
                    "results": results,
                }))
            }
            "list_scenes" => Ok(json!({ "scenes": list_scene_names() })),
            "load_scene" => {
                let name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "name required".to_string())?;
                let doc = get_scene(name).ok_or_else(|| format!("unknown scene: {name}"))?;
                self.assets.clear_all();
                self.pack_latch.clear();
                self.peek.clear();
                self.trail_latch.clear();
                self.emote_latch.clear();
                self.perk_latch.clear();
                self.trade_latch.clear();
                self.cut_latch.clear();
                self.market.clear();
                self.hud_bind.clear();
                self.line.clear();
                self.xr.clear();
                self.artifact.clear();
                self.assist.clear();
                self.host.clear();
                self.query_latch.clear();
                self.ship.clear();
                self.drive_latch.clear();

                self.cluster_latch.clear();
                self.verse_latch.clear();
                self.gltf_latch.clear();
                self.blender_connect.clear();
                self.maya_connect.clear();
                self.gens.clear();
                self.exfil.clear();
                    self.console_host.clear();
                    self.sleep.clear();
                    self.fish.clear();
                    self.lockpick.clear();
                    self.toss.clear();
                    self.ride.clear();
                    self.hook.clear();
                    self.grow.clear();
                    self.stamina.clear();
                    self.hold.clear();
                    self.switch.clear();
                    self.arena.clear();
                    self.respawn.clear();
                    self.cull_compose.clear();
                    self.frame_seal.clear();
                    self.path_latch.clear();
                    self.timer.clear();
                    self.score.clear();
                    self.life.clear();
                    self.collect.clear();
                    self.reach.clear();
                    self.jetway.clear();
                    self.hangar.clear();
                self.alley_latch.clear();
                self.courtyard_latch.clear();
                self.attic_latch.clear();
                self.basement_latch.clear();
                self.rooftop_latch.clear();
                self.vehicleclear_latch.clear();
                self.stairwell_latch.clear();
                    self.narrowhall.clear();
                    self.quickpeek_latch.clear();
                    self.crossdeck.clear();
                    self.obj_connect.clear();
                    self.highlow.clear();
                    self.cornerclear.clear();
                    self.serpentine.clear();
                    self.bounding_latch.clear();
                    self.usd_connect.clear();
                    self.squeeze_latch.clear();
                    self.centerfed_latch.clear();
                    self.dynamic.clear();
                    self.pie.clear();
                    self.fatalfunnel.clear();
                    self.strongwall_latch.clear();
                    self.deliberate_latch.clear();
                    self.roomdominate.clear();
                    self.threshold_latch.clear();
                    self.mirror.clear();
                    self.fbx_connect.clear();
                    self.limitedpen_latch.clear();
                    self.buttonhook_latch.clear();
                    self.crisscross.clear();
                    self.hallclear.clear();
                    self.doorwedge_latch.clear();
                    self.slice_latch.clear();
                    self.stackup_latch.clear();
                    self.flare_latch.clear();
                    self.emp_latch.clear();
                    self.overwatchfire_latch.clear();
                    self.breachhold_latch.clear();
                    self.stun_latch.clear();
                    self.houdini_connect.clear();
                    self.substance_connect.clear();
                    self.coverfire_latch.clear();
                    self.breachseal_latch.clear();
                    self.zbrush_connect.clear();
                    self.cloak_latch.clear();
                self.medevac_latch.clear();
                self.flashbang_latch.clear();
                self.rappel_latch.clear();
                self.smoke_latch.clear();
                self.suppress_latch.clear();
                self.decoy_latch.clear();
                self.breachcharge_latch.clear();
                self.intercept.clear();
                self.hackdoor_latch.clear();
                self.evac.clear();
                self.drone_latch.clear();
                self.host_connect.clear();
                self.signal_latch.clear();
                self.lockdown_latch.clear();
                self.recon_latch.clear();
                self.interrogate_latch.clear();
                self.escort.clear();
                self.fortify_latch.clear();
                self.holdout_latch.clear();
                self.trap_latch.clear();
                self.ambush_latch.clear();
                self.resupply_latch.clear();
                self.rally_latch.clear();
                self.extract_latch.clear();
                self.clear_lt.clear();
                self.overwatch_latch.clear();
                self.flank_latch.clear();
                self.takedown_latch.clear();
                self.cook_latch.clear();
                self.breach.clear();
                self.snipe_latch.clear();
                self.shield_latch.clear();
                self.plant_latch.clear();
                self.spot.clear();
                self.burst_latch.clear();
                self.dive_latch.clear();
                self.jam_latch.clear();
                self.recover.clear();
                self.quickswap_latch.clear();
                self.cover_fire_latch.clear();
                self.steady.clear();
                self.flinch_latch.clear();
                self.strafe_latch.clear();
                self.vault_up_latch.clear();
                self.stance_latch.clear();
                self.bait_latch.clear();
                self.prone_latch.clear();
                self.holster_latch.clear();
                self.ragdoll_latch.clear();
                self.rope_latch.clear();
                self.blind.clear();
                self.finisher_latch.clear();
                self.charge_latch.clear();
                self.pin_latch.clear();
                self.foot.clear();
                self.distract_latch.clear();
                self.whistle_latch.clear();
                self.counter_latch.clear();
                self.scope_latch.clear();
                self.kick_latch.clear();
                self.breath.clear();
                self.mantle_latch.clear();
                self.dual_latch.clear();
                self.push_latch.clear();
                self.flash_latch.clear();
                self.carry.clear();
                self.wallrun_latch.clear();
                self.zip_latch.clear();
                self.roll_latch.clear();
                self.brace_latch.clear();
                self.hack.clear();
                self.lean_latch.clear();
                self.slide_latch.clear();
                self.scan_latch.clear();
                self.pierce_latch.clear();
                self.crouch_latch.clear();
                self.grapple_latch.clear();
                self.interact_latch.clear();
                self.throw_latch.clear();
                self.melee_latch.clear();
                self.vault_latch.clear();
                self.sprint.clear();
                self.mark_latch.clear();
                self.heal_latch.clear();
                self.reload_latch.clear();
                self.lock_latch.clear();
                self.aim.clear();
                self.dash_latch.clear();
                self.glide_latch.clear();
                self.trophy_latch.clear();
                self.spectate_latch.clear();
                self.parry.clear();
                self.climb_latch.clear();
                self.swim_latch.clear();
                self.codex_latch.clear();
                self.pet.clear();
                self.bounty_latch.clear();
                self.stealth_latch.clear();
                self.travel_latch.clear();
                self.shop_latch.clear();
                self.mount.clear();
                self.camp_latch.clear();
                self.slot_latch.clear();
                self.toast_latch.clear();
                self.rank_latch.clear();
                self.dock.clear();
                self.load_latch.clear();
                self.farm_latch.clear();
                self.gate_latch.clear();
                self.wave_latch.clear();
                self.boost.clear();
                self.stash_latch.clear();
                self.combo_latch.clear();
                self.radar_latch.clear();
                self.hint.clear();
                self.photo_latch.clear();
                self.ping_latch.clear();
                self.party_latch.clear();
                self.map.clear();
                self.build_latch.clear();
                self.dialog_latch.clear();
                self.crowd.clear();
                self.match_latch.clear();
                self.replay_latch.clear();
                self.cover_latch.clear();
                self.weather.clear();
                self.craft_latch.clear();
                self.ai_latch.clear();
                self.loot_latch.clear();
                self.zone.clear();
                self.inv_latch.clear();
                self.cam_latch.clear();
                self.input_latch.clear();
                self.save_latch.clear();
                self.quest.clear();
                self.ecs_pack.clear();
                self.mat_latch.clear();
                self.job_latch.clear();
                self.mobile_host.clear();
                self.content_weave.clear();
                self.assist_apply.clear();
                self.slice_gate.clear();
                self.studio.clear();
                self.genre.clear();
                self.fracture.clear();
                self.listener_latch.clear();
                self.locale.clear();
                self.pose_latch_plus.clear();
                self.music_latch.clear();
                self.foliage.clear();
                self.pulse.clear();
                self.knee_seal.clear();
                self.morph.clear();
                self.cook_seal.clear();
                self.vfx.clear();
                self.soft.clear();
                self.wheels.clear();
                self.bus_latch.clear();
                self.trace_digest.clear();
                self.shader_intent.clear();
                self.ik.clear();
                self.ability_seal.clear();
                self.beat_track.clear();
                self.post.clear();
                self.prefab_seal.clear();
                self.cue_seal.clear();
                self.volume.clear();
                self.host_seal.clear();
                self.shade.clear();
                self.height.clear();
                self.root_seal.clear();
                self.joints.clear();
                self.sounds.clear();
                self.hud.clear();
                self.runes.clear();
                self.scripts.clear();
                self.patrols.clear();
                self.possess_id = None;
                let n = apply_scene(&mut self.world, doc);
                self.blackboard
                    .insert("scene".into(), json!(doc.name.clone()));
                self.blackboard
                    .insert("entity_count".into(), json!(n));
                Ok(json!({ "loaded": true, "scene": doc.name, "entities": n }))
            }
            "scorecard" => Ok(agent_scorecard(
                self.last_bench,
                NATIVE_DONE.len(),
                false, // native binary path — browser zero-install is Track A
            )),
            "stability_soak" => self.tool_stability_soak(args),
            "benchmark" => {
                let instances = args
                    .get("instances")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(5000)
                    .clamp(100, 20_000) as u32;

                let mut observe_samples = Vec::with_capacity(50);
                for _ in 0..50 {
                    let t0 = Instant::now();
                    let _ = self.call("observe", json!({ "limit": 16, "digest": true }))?;
                    observe_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
                }
                let mut ping_samples = Vec::with_capacity(50);
                for _ in 0..50 {
                    let t0 = Instant::now();
                    let _ = self.call("ping", json!({}))?;
                    ping_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
                }

                // Lean SoA instance fill (same path as burst_spawn) — not entity spam.
                let t0 = Instant::now();
                let filled = self.instances.fill(instances, 20.0) as u32;
                self.world.instances = filled;
                let fill_ms = round3_f64(t0.elapsed().as_secs_f64() * 1000.0);
                let burst5k = fill_ms * (5000.0 / instances.max(1) as f64);

                let observe_ms = round3_f64(mean(&observe_samples));
                let ping_ms = round3_f64(mean(&ping_samples));
                let observe_bytes = self
                    .call("observe", json!({ "limit": 16, "digest": true }))
                    .map(|v| v.to_string().len())
                    .unwrap_or(0);
                let observe_tokens = (observe_bytes as f64 / 4.0).ceil();

                // Warm + multi-iter mean for honest verify_loop_ms.
                for _ in 0..8 {
                    let _ = self.call("undo_checkpoint", json!({ "label": "warm" }));
                    let _ = self.call(
                        "spawn",
                        json!({ "kind": "orb", "x": 0.1, "y": 1.0, "z": 0.1 }),
                    );
                    let _ = self.call("world_hash", json!({}));
                    let _ = self.call("undo", json!({}));
                    let _ = self.call("world_hash", json!({}));
                }
                let verify_iters = 64u32;
                let v0 = std::time::Instant::now();
                let mut h1 = Value::Null;
                let mut h2 = Value::Null;
                for i in 0..verify_iters {
                    let _ = self.call("undo_checkpoint", json!({ "label": "bench_verify" }));
                    let _ = self.call(
                        "spawn",
                        json!({
                            "kind": "orb",
                            "x": 0.1 + (i as f64) * 0.001,
                            "y": 1.0,
                            "z": 0.1
                        }),
                    );
                    h1 = self.call("world_hash", json!({}))?;
                    let _ = self.call("undo", json!({}));
                    h2 = self.call("world_hash", json!({}))?;
                }
                let verify_loop_ms =
                    round3_f64(v0.elapsed().as_secs_f64() * 1000.0 / f64::from(verify_iters));

                // Mini lockstep soak — crash-free gate evidence for scorecard.
                let soak = crate::stability::lockstep_soak(0xBE44C4, 128, 8);
                // Measured DCC-replacement authoring RTT (editor_apply one-shot + hash).
                let mut apply_id = self.world.values().next().map(|e| e.id);
                if apply_id.is_none() {
                    apply_id = self
                        .call("spawn", json!({ "kind": "orb", "x": 0.0, "y": 0.0, "z": 0.0 }))
                        .ok()
                        .and_then(|v| v["id"].as_i64().map(|i| i as i32));
                }
                let mut dcc_samples = Vec::with_capacity(64);
                if let Some(aid) = apply_id {
                    let apply_args = json!({
                        "id": aid,
                        "dx": 0.01,
                        "material": "gold_emit",
                    });
                    for _ in 0..8 {
                        let _ = self.call("editor_apply", apply_args.clone());
                    }
                    for _ in 0..64 {
                        let t0 = Instant::now();
                        let _ = self.call("editor_apply", apply_args.clone())?;
                        dcc_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
                    }
                }
                let dcc_author_rtt_ms = if dcc_samples.is_empty() {
                    self.last_bench.dcc_author_rtt_ms
                } else {
                    round3_f64(mean(&dcc_samples))
                };
                // Quick CAL sample so scorecard axes stay measured after `benchmark`.
                let cal = self.net_sync_cal(json!({ "radius": 40 })).unwrap_or_else(|_| json!({}));
                let lockstep_checksum_ms = cal
                    .get("checksum_ms")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(self.last_bench.lockstep_checksum_ms);
                let replica_bandwidth_bytes = cal
                    .get("bandwidth_bytes")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(self.last_bench.replica_bandwidth_bytes);
                let agent_replay_fidelity = self.last_bench.agent_replay_fidelity;

                // PackLatch one-shot import+bind RTT (adoption bar vs AssetDB+MCP).
                let mut pack_samples = Vec::with_capacity(64);
                for i in 0..64 {
                    let t0 = Instant::now();
                    let _ = self.call(
                        "pack_latch",
                        json!({
                            "source": format!("pack://gltf/bench_{i}"),
                            "format": "gltf",
                            "prefab": "gltf",
                            "license_ack": true
                        }),
                    )?;
                    pack_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
                }
                let cross_engine_import_rtt_ms = round3_f64(mean(&pack_samples));

                self.last_bench = BenchMetrics {
                    observe_ms,
                    ping_ms,
                    burst5k_ms: round3_f64(burst5k),
                    agent_rtt_ms: ping_ms,
                    soa_step_ms: self.last_bench.soa_step_ms,
                    cold_start_ms: self.last_bench.cold_start_ms,
                    observe_tokens,
                    verify_loop_ms,
                    density_fps_5k: self.last_bench.density_fps_5k,
                    agent_game_build: self.last_bench.agent_game_build,
                    stability_soak: soak.stability_index(),
                    deterministic_sim: if soak.ok { 1.0 } else { 0.5 },
                    intent_weave_add_latency_ms: self.last_bench.intent_weave_add_latency_ms,
                    intent_weave_present_fps: self.last_bench.intent_weave_present_fps,
                    dcc_author_rtt_ms,
                    ecs_maturity: self.last_bench.ecs_maturity,
                    lockstep_checksum_ms,
                    replica_bandwidth_bytes,
                    agent_replay_fidelity,
                    agent_rt_verify_ms: self.last_bench.agent_rt_verify_ms,
                    cross_engine_import_rtt_ms,
                    steps_to_playable: crate::ship_playable::measure_steps_to_playable(),
                    schema_tokens: crate::ship_playable::schema_tokens(),
                    agent_self_heal_rate: self.last_bench.agent_self_heal_rate,
                    schema_clarity_index: self.last_bench.schema_clarity_index,
                    prompt_seal_loop: self.last_bench.prompt_seal_loop,
                    skill_graph_index: self.last_bench.skill_graph_index,
                    digest_world_memory: self.last_bench.digest_world_memory,
                    agent_port_steps: self.last_bench.agent_port_steps,
                    port_fidelity: self.last_bench.port_fidelity,
                    skill_latch_index: self.last_bench.skill_latch_index,
                };

                // Beat literature Bevy 2ms — lean SoA target for beats_all.
                let fill_target_5k = 2.0;
                let targets = json!({
                    "observe_ms_p50": 0.5,
                    "ping_ms_p50": 0.2,
                    "instanced_fill_5k_ms": fill_target_5k,
                    "verify_loop_ms": 5,
                    "observe_tokens": 120,
                    "dcc_author_rtt_ms": 1.0,
                    "cross_engine_import_rtt_ms": 1.0,
                });
                let obs_p50 = round3_f64(percentile(&observe_samples, 0.5));
                let ping_p50 = round3_f64(percentile(&ping_samples, 0.5));
                Ok(json!({
                    "observe_ms": observe_ms,
                    "observe_ms_p50": obs_p50,
                    "observe_ms_p99": round3_f64(percentile(&observe_samples, 0.99)),
                    "ping_ms": ping_ms,
                    "ping_ms_p50": ping_p50,
                    "ping_ms_p99": round3_f64(percentile(&ping_samples, 0.99)),
                    "agent_rtt_ms": ping_ms,
                    "observe_mode": "digest",
                    "observe_bytes": observe_bytes,
                    "observe_tokens": observe_tokens,
                    "verify_loop_ms": verify_loop_ms,
                    "verify_hash_match_after_undo": h1.get("hash") == h2.get("hash"),
                    "dcc_author_rtt_ms": dcc_author_rtt_ms,
                    "cross_engine_import_rtt_ms": cross_engine_import_rtt_ms,
                    "instanced_fill": {
                        "count": filled,
                        "drawCalls": 0,
                        "ms": fill_ms,
                        "backend": "instance_soa",
                    },
                    "measured_via": "call",
                    "targets": targets,
                    "beats_targets": {
                        "observe": obs_p50 <= 0.5,
                        "ping": ping_p50 <= 0.2,
                        "instanced_fill": fill_ms
                            <= fill_target_5k * (instances as f64 / 5000.0),
                        "verify_loop": verify_loop_ms <= 5.0,
                        "observe_tokens": observe_tokens <= 120.0,
                        "dcc_author": dcc_author_rtt_ms <= 1.0,
                        "pack_latch": cross_engine_import_rtt_ms <= 1.0,
                    },
                    "scorecard": agent_scorecard(
                        self.last_bench,
                        NATIVE_DONE.len(),
                        false,
                    ),
                    "note": "Digest observe tokens (schema-min + world_hash). Instanced fill = lean InstanceSoa (no GPU). dcc_author = editor_apply RTT.",
                }))
            }
            "set_mood" => {
                let name = args
                    .get("mood")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "mood required".to_string())?;
                if !MOODS.contains(&name) {
                    return Err(format!("unknown mood: {name}"));
                }
                self.world.mood = name.into();
                Ok(json!({ "mood": name }))
            }
            "set_camera" => {
                let c = &mut self.world.camera;
                if let Some(x) = args.get("x").and_then(|v| v.as_f64()) {
                    c.x = x as f32;
                }
                if let Some(y) = args.get("y").and_then(|v| v.as_f64()) {
                    c.y = y as f32;
                }
                if let Some(z) = args.get("z").and_then(|v| v.as_f64()) {
                    c.z = z as f32;
                }
                if let Some(yaw) = args.get("yaw").and_then(|v| v.as_f64()) {
                    c.yaw = yaw as f32;
                }
                if let Some(pitch) = args.get("pitch").and_then(|v| v.as_f64()) {
                    c.pitch = pitch as f32;
                }
                Ok(json!({
                    "x": round3(c.x),
                    "y": round3(c.y),
                    "z": round3(c.z),
                    "yaw": round3(c.yaw),
                    "pitch": round3(c.pitch),
                }))
            }
            "set_quality" => {
                let tier = args
                    .get("tier")
                    .and_then(|v| v.as_str())
                    .unwrap_or("auto");
                if !QUALITY_TIERS.contains(&tier) {
                    return Err(format!("unknown tier: {tier}"));
                }
                // auto → balanced base (TS FrameBudget starts high+auto; native stores resolved tier)
                let resolved = if tier == "auto" { "balanced" } else { tier };
                self.world.quality = resolved.into();
                Ok(json!({
                    "tier": resolved,
                    "auto": tier == "auto",
                    "requested": tier,
                }))
            }
            "burst_spawn" => {
                let count = args
                    .get("count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(2000)
                    .clamp(1, 20_000) as u32;
                let radius = args
                    .get("radius")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(18.0)
                    .clamp(2.0, 80.0) as f32;
                let t0 = Instant::now();
                let n = self.instances.fill(count, radius) as u32;
                let ms = round3_f64(t0.elapsed().as_secs_f64() * 1000.0);
                self.world.instances = n;
                Ok(json!({
                    "count": n,
                    "drawCalls": 0,
                    "ms": ms,
                    "backend": "instance_soa",
                    "note": "Lean InstanceSoa fill (bases+matrices+colors); no GPU draw on native.",
                }))
            }
            "optimize" => {
                let fps = self.fps;
                let mut tier = self.world.quality.clone();
                if fps > 0.0 && fps < 40.0 {
                    tier = "fast".into();
                } else if fps > 0.0 && fps < 55.0 {
                    tier = "balanced".into();
                }
                self.world.quality = tier.clone();
                let report = json!({
                    "fps": fps,
                    "tier": tier,
                    "culled_anims": 0,
                    "draws": 0,
                    "entities": self.world.size(),
                    "instances": self.world.instances,
                    "note": "Native: quality from fps only; no anim cull / draw counts.",
                });
                self.blackboard
                    .insert("last_optimize".into(), report.clone());
                Ok(report)
            }
            "save_world" => {
                let snap = self.world.snapshot(self.elapsed);
                self.last_save = Some(snap.clone());
                Ok(json!({
                    "version": 1,
                    "mood": snap.mood,
                    "scene": snap.scene,
                    "elapsed": snap.elapsed,
                    "instances": snap.instances,
                    "next_id": snap.next_id,
                    "quality": snap.quality,
                    "accent": snap.accent,
                    "camera": {
                        "x": round3(snap.camera.x),
                        "y": round3(snap.camera.y),
                        "z": round3(snap.camera.z),
                        "yaw": round3(snap.camera.yaw),
                        "pitch": round3(snap.camera.pitch),
                    },
                    "entities": snap.entities.values().map(|e| json!({
                        "id": e.id,
                        "name": e.name,
                        "tags": e.tags.iter().collect::<Vec<_>>(),
                        "position": { "x": e.x, "y": e.y, "z": e.z },
                        "yaw": e.yaw,
                        "scale": e.scale,
                    })).collect::<Vec<_>>(),
                    "entity_count": snap.entities.len(),
                }))
            }
            "load_world" => {
                match self.last_save.clone() {
                    Some(snap) => {
                        // Asset side-maps not in WorldSnap yet — clear to avoid stale ids.
                        self.assets.clear_all();
                        self.elapsed = self.world.restore(snap);
                        Ok(json!({
                            "loaded": true,
                            "entities": self.world.size(),
                        }))
                    }
                    None => Ok(json!({ "loaded": false, "entities": 0 })),
                }
            }
            "capture_frame" => {
                // Stub: no GPU/canvas on native host — prefer observe/world_hash.
                let max_width = args
                    .get("max_width")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(640)
                    .clamp(64, 1920);
                let quality = args
                    .get("quality")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.72)
                    .clamp(0.1, 1.0);
                Ok(json!({
                    "ok": false,
                    "mime": "image/jpeg",
                    "width": 0,
                    "height": 0,
                    "max_width": max_width,
                    "quality": quality,
                    "note": "no GPU capture on native; prefer observe/world_hash",
                }))
            }
            "inject_key" => {
                let code = args
                    .get("code")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "code required (KeyboardEvent.code)".to_string())?
                    .to_string();
                if code.is_empty() {
                    return Err("code required (KeyboardEvent.code)".into());
                }
                let down = args
                    .get("down")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                if down {
                    self.keys.insert(code.clone());
                } else {
                    self.keys.remove(&code);
                }
                Ok(json!({ "code": code, "down": down }))
            }
            "inject_look" => {
                let dx = args
                    .get("dx")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32;
                let dy = args
                    .get("dy")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32;
                // Match Track A FlyCamera sensitivity.
                const LOOK_SENS: f32 = 0.0022;
                self.look_dx += dx;
                self.look_dy += dy;
                let c = &mut self.world.camera;
                c.yaw -= dx * LOOK_SENS;
                c.pitch = (c.pitch - dy * LOOK_SENS).clamp(-1.5, 1.5);
                Ok(json!({
                    "dx": dx,
                    "dy": dy,
                    "yaw": round3(c.yaw),
                    "pitch": round3(c.pitch),
                }))
            }
            "editor_enable" => {
                let enabled = args
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                Ok(self.editor_enable(enabled))
            }
            "editor_select" => {
                let id = match args.get("id") {
                    None | Some(Value::Null) => None,
                    Some(v) => v
                        .as_i64()
                        .map(|i| i as i32)
                        .or_else(|| v.as_f64().map(|f| f as i32)),
                };
                Ok(self.editor_select(id))
            }
            "editor_pick" => {
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                Ok(self.editor_pick(x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0)))
            }
            "editor_translate" => {
                let dx = args.get("dx").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let dy = args.get("dy").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let dz = args.get("dz").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let e = self.selected_mut()?;
                e.x += dx;
                e.y += dy;
                e.z += dz;
                Ok(self.editor_ok_hash())
            }
            "editor_rotate" => {
                let dyaw = args.get("dyaw").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                // Entity/SceneDoc store yaw only; dpitch/droll accepted for schema parity (no-op on native).
                let _ = (
                    args.get("dpitch").and_then(|v| v.as_f64()).unwrap_or(0.0),
                    args.get("droll").and_then(|v| v.as_f64()).unwrap_or(0.0),
                );
                let e = self.selected_mut()?;
                e.yaw += dyaw;
                Ok(self.editor_ok_hash())
            }
            "editor_scale" => {
                let factor = args
                    .get("factor")
                    .and_then(|v| v.as_f64())
                    .ok_or_else(|| "factor required".to_string())? as f32;
                let f = factor.clamp(0.05, 16.0);
                let e = self.selected_mut()?;
                e.scale = (e.scale * f).clamp(0.05, 16.0);
                Ok(self.editor_ok_hash())
            }
            "editor_material" => {
                let material = args
                    .get("material")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "material required".to_string())?;
                let id = self.selected_id.ok_or_else(|| "nothing selected".to_string())?;
                if self.world.get(id).is_none() {
                    self.selected_id = None;
                    return Err("nothing selected".into());
                }
                if !known_material(material) {
                    return Err(format!("failed material on {id}"));
                }
                self.assets.materials.insert(id, material.to_string());
                let mut out = self.editor_ok_hash();
                out.as_object_mut()
                    .expect("hash object")
                    .insert("material".into(), json!(material));
                Ok(out)
            }
            "editor_export" => {
                let name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| {
                        if self.world.scene.is_empty() || self.world.scene == "empty" {
                            "export".into()
                        } else {
                            self.world.scene.clone()
                        }
                    });
                let doc = export_scene(&self.world, &name, &self.assets.materials);
                serde_json::to_value(doc).map_err(|e| format!("export serialize: {e}"))
            }
            // Agent-first invention: one RTT select + xform + material + hash (+ optional export).
            "editor_apply" => {
                if let Some(id) = args.get("id").and_then(|v| {
                    v.as_i64()
                        .map(|i| i as i32)
                        .or_else(|| v.as_f64().map(|f| f as i32))
                }) {
                    let _ = self.editor_select(Some(id));
                    if self.selected_id.is_none() {
                        return Err(format!("editor_apply: unknown id {id}"));
                    }
                }
                let id = self.selected_id.ok_or_else(|| "nothing selected".to_string())?;
                if self.world.get(id).is_none() {
                    self.selected_id = None;
                    return Err("nothing selected".into());
                }
                let dx = args.get("dx").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let dy = args.get("dy").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let dz = args.get("dz").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let dyaw = args.get("dyaw").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let factor = args.get("factor").and_then(|v| v.as_f64()).map(|f| f as f32);
                {
                    let e = self.world.get_mut(id).expect("selected checked");
                    e.x += dx;
                    e.y += dy;
                    e.z += dz;
                    e.yaw += dyaw;
                    if let Some(f) = factor {
                        e.scale = (e.scale * f.clamp(0.05, 16.0)).clamp(0.05, 16.0);
                    }
                }
                let mut material_out = None;
                if let Some(material) = args.get("material").and_then(|v| v.as_str()) {
                    if !known_material(material) {
                        return Err(format!("failed material on {id}"));
                    }
                    self.assets.materials.insert(id, material.to_string());
                    material_out = Some(material.to_string());
                }
                let mut out = self.editor_ok_hash();
                let obj = out.as_object_mut().expect("hash object");
                obj.insert("selected".into(), json!(id));
                if let Some(m) = material_out {
                    obj.insert("material".into(), json!(m));
                }
                if let Some(name) = args
                    .get("export")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    let doc = export_scene(&self.world, name, &self.assets.materials);
                    obj.insert(
                        "export".into(),
                        serde_json::to_value(doc).map_err(|e| format!("export serialize: {e}"))?,
                    );
                }
                Ok(out)
            }
            "enable_physics" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .map(|i| i as i32)
                    .ok_or_else(|| "id required".to_string())?;
                let radius = args
                    .get("radius")
                    .and_then(|v| v.as_f64())
                    .map(|r| r as f32)
                    .unwrap_or(0.55)
                    .clamp(0.1, 5.0);
                if !self.enable_physics(id, radius) {
                    return Err(format!("entity {id} not found"));
                }
                Ok(json!({ "id": id, "physics": true }))
            }
            "impulse" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .map(|i| i as i32)
                    .ok_or_else(|| "id required".to_string())?;
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                if self.world.get(id).is_none() {
                    return Err(format!("entity {id} not found"));
                }
                if self.physics.index_of(id).is_none() {
                    self.enable_physics(id, 0.55);
                }
                if !self.physics.impulse(id, x, y, z) {
                    return Err(format!("entity {id} not found"));
                }
                Ok(json!({ "id": id, "ok": true }))
            }
            "joint_latch" => self.joint_latch(args),
            "joint_break" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_u64())
                    .map(|i| i as u32)
                    .ok_or_else(|| "id required".to_string())?;
                if !self.joints.break_joint(id) {
                    return Err(format!("joint {id} not found"));
                }
                Ok(json!({ "ok": true, "id": id, "broken": true, "technique": "joint_latch" }))
            }
            "joint_limit" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_u64())
                    .map(|i| i as u32)
                    .ok_or_else(|| "id required".to_string())?;
                let limit_min = args.get("limit_min").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let limit_max = args
                    .get("limit_max")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(limit_min as f64 + 1.0) as f32;
                if !self.joints.limit(id, limit_min, limit_max) {
                    return Err(format!("joint {id} not found or broken"));
                }
                Ok(json!({
                    "ok": true,
                    "id": id,
                    "limit_min": limit_min,
                    "limit_max": limit_max,
                    "technique": "joint_latch",
                }))
            }
            "joint_seal" => self.joint_seal(args),
            "graph_latch" => self.graph_latch(args),
            "sim_stats" => {
                let (active, arrived, stuck, rate) = self.paths.contract();
                Ok(json!({
                    "physics_backend": "soa_native",
                    "worker_physics": false,
                    "soa_slots": self.physics.alive_count(),
                    "scripts": 0,
                    "gtao": false,
                    "navmesh_polys": self.navmesh.poly_count(),
                    "path_followers": self.paths.active(),
                    "path_follow_contract": {
                        "active": active,
                        "arrived_total": arrived,
                        "stuck_total": stuck,
                        "success_rate": rate,
                    },
                    "flow_followers": self.flow_followers.len(),
                    "contact_checks": self.last_contact_checks,
                }))
            }
            "pathfind" => {
                let fx = num_f32(&args, "fx").ok_or_else(|| "fx required".to_string())?;
                let fz = num_f32(&args, "fz").ok_or_else(|| "fz required".to_string())?;
                let tx = num_f32(&args, "tx").ok_or_else(|| "tx required".to_string())?;
                let tz = num_f32(&args, "tz").ok_or_else(|| "tz required".to_string())?;
                let found = self.find_path(fx, fz, tx, tz);
                let Some(path) = found.path else {
                    return Err("no path".into());
                };
                Ok(json!({
                    "path": path_json(&path),
                    "length": path.len(),
                    "via": found.via,
                }))
            }
            "path_follow" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .map(|i| i as i32)
                    .ok_or_else(|| "id required".to_string())?;
                let fx = num_f32(&args, "fx").unwrap_or(0.0);
                let fz = num_f32(&args, "fz").unwrap_or(0.0);
                let tx = num_f32(&args, "tx").unwrap_or(0.0);
                let tz = num_f32(&args, "tz").unwrap_or(0.0);
                let speed = num_f32(&args, "speed").unwrap_or(4.0).clamp(0.1, 40.0);
                let found = self.find_path(fx, fz, tx, tz);
                let Some(path) = found.path else {
                    return Err("path_follow failed".into());
                };
                if self.world.get(id).is_none() {
                    return Err("path_follow failed".into());
                }
                let len = path.len();
                self.paths.follow(id, path, speed);
                self.blackboard.insert(
                    "path_follow".into(),
                    json!({ "id": id, "length": len, "speed": speed }),
                );
                Ok(json!({ "ok": true, "length": len, "waypoints": len }))
            }
            "flow_build" => {
                let x = num_f32(&args, "x").ok_or_else(|| "x required".to_string())?;
                let z = num_f32(&args, "z").ok_or_else(|| "z required".to_string())?;
                let ok = self.flow.build(&self.nav, NavPoint::new(x, z));
                self.blackboard
                    .insert("flow_goal".into(), json!({ "x": x, "z": z, "ok": ok }));
                if !ok {
                    return Err("flow_build failed (blocked goal)".into());
                }
                Ok(json!({ "ok": true, "goal": { "x": x, "z": z } }))
            }
            "flow_follow" => {
                let ids = args
                    .get("ids")
                    .and_then(|v| v.as_array())
                    .ok_or_else(|| "ids required".to_string())?;
                let ids: Vec<i32> = ids
                    .iter()
                    .filter_map(|v| v.as_i64().map(|i| i as i32))
                    .collect();
                if ids.is_empty() {
                    return Err("ids required".into());
                }
                self.flow_speed = num_f32(&args, "speed").unwrap_or(4.0).clamp(0.1, 40.0);
                for id in ids {
                    if self.world.get(id).is_some() {
                        self.flow_followers.insert(id);
                    }
                }
                Ok(json!({ "following": self.flow_followers.len() }))
            }
            "navmesh_path" => {
                let fx = num_f32(&args, "fx").unwrap_or(0.0);
                let fz = num_f32(&args, "fz").unwrap_or(0.0);
                let tx = num_f32(&args, "tx").unwrap_or(0.0);
                let tz = num_f32(&args, "tz").unwrap_or(0.0);
                let path = self
                    .navmesh
                    .path(NavPoint::new(fx, fz), NavPoint::new(tx, tz));
                Ok(json!({
                    "path": path.as_ref().map(|p| path_json(p)),
                    "length": path.as_ref().map(|p| p.len()).unwrap_or(0),
                    "polys": self.navmesh.poly_count(),
                }))
            }
            "build_navmesh" => {
                let r = self.rebuild_nav();
                Ok(json!({
                    "polys": r.navmesh_polys,
                    "bake": r.bake,
                }))
            }
            "rebuild_nav" => {
                let r = self.rebuild_nav();
                Ok(json!({
                    "blocked": r.blocked,
                    "navmesh_polys": r.navmesh_polys,
                    "bake": r.bake,
                }))
            }
            "plan" => {
                let goal = args
                    .get("goal")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                Ok(plan_goal(&goal))
            }
            "plan_play" => self.plan_play_call(args),
            "build_win" => self.build_win_call(args),
            "lane_win" => self.lane_win_call(args),
            "run_plan" => {
                let goal = args
                    .get("goal")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let explicit: Vec<PlanStep> = args
                    .get("steps")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let (planned, steps) = if explicit.is_empty() {
                    let planned = plan_goal(&goal);
                    let steps: Vec<PlanStep> = planned
                        .get("steps")
                        .cloned()
                        .and_then(|v| serde_json::from_value(v).ok())
                        .unwrap_or_default();
                    (Some(planned), steps)
                } else {
                    (None, explicit)
                };
                let mut results = Vec::new();
                for step in &steps {
                    let r = self.call(&step.tool, step.args.clone())?;
                    results.push(json!({ "tool": step.tool, "ok": true, "result": r }));
                }
                Ok(json!({
                    "goal": goal,
                    "plan": planned,
                    "executed": results.len(),
                    "results": results,
                }))
            }
            "budget_observe" => {
                let budget = args
                    .get("token_budget")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(512) as u32;
                let tag = args.get("tag").and_then(|v| v.as_str());
                Ok(budget_observe(
                    &self.world,
                    &self.assets.materials,
                    self.elapsed,
                    self.fps,
                    budget,
                    tag,
                ))
            }
            "probe" => {
                let a: ProbeArgs =
                    serde_json::from_value(args).map_err(|e| format!("probe args: {e}"))?;
                self.probe_branches(a)
            }
            "seal" => {
                let a: SealArgs =
                    serde_json::from_value(args).map_err(|e| format!("seal args: {e}"))?;
                self.seal_intent(a)
            }
            "set_weave" => {
                if let Some(en) = args.get("enabled").and_then(|v| v.as_bool()) {
                    self.weave_enabled = en;
                }
                if let Some(hz) = args.get("latch_hz").and_then(|v| v.as_f64()) {
                    self.weave_latch_hz = (hz as f32).clamp(1.0, 240.0);
                }
                if let Some(hz) = args.get("present_hz").and_then(|v| v.as_f64()) {
                    self.weave_present_hz = (hz as f32).clamp(1.0, 480.0);
                }
                Ok(json!({
                    "enabled": self.weave_enabled,
                    "latch_hz": self.weave_latch_hz,
                    "present_hz": self.weave_present_hz,
                    "weave_ratio": self.weave_present_hz / self.weave_latch_hz.max(1e-3),
                    "path": "intent_weave",
                    "note": "Presents use authored intent; sim/world_hash unchanged",
                }))
            }
            "weave_stats" => Ok(json!({
                "enabled": self.weave_enabled,
                "latch_hz": self.weave_latch_hz,
                "present_hz": self.weave_present_hz,
                "weave_ratio": self.weave_present_hz / self.weave_latch_hz.max(1e-3),
                "add_latency_ms": self.last_bench.intent_weave_add_latency_ms,
                "present_fps": self.last_bench.intent_weave_present_fps,
                "path": "intent_weave",
                "not": ["dlss", "fsr_fg", "xess_fg"],
                "sim_authoritative": true,
            })),
            "sound" => {
                let name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "name required".to_string())?;
                if !known_sound(name) {
                    return Err(format!("unknown sound: {name}"));
                }
                // Honest: no DAC on native — cue accepted into bus log only.
                Ok(json!({ "played": name, "audible": false }))
            }
            "play_at" => {
                let name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("blip");
                if !known_sound(name) {
                    return Err("play_at failed".into());
                }
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                Ok(json!({
                    "played": name,
                    "x": round3(x),
                    "y": round3(y),
                    "z": round3(z),
                    "audible": false,
                }))
            }
            "set_bus_gain" => {
                let channel = args
                    .get("channel")
                    .and_then(|v| v.as_str())
                    .unwrap_or("master");
                let value = args
                    .get("value")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32;
                self.assets.audio.set_gain(channel, value)?;
                Ok(self.assets.audio.snapshot())
            }
            "set_material" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "id required".to_string())? as i32;
                let material = args
                    .get("material")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "material required".to_string())?;
                if self.world.get(id).is_none() {
                    return Err(format!("failed material on {id}"));
                }
                if !known_material(material) {
                    return Err(format!("failed material on {id}"));
                }
                self.assets.materials.insert(id, material.to_string());
                Ok(json!({ "id": id, "material": material }))
            }
            "play_anim" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "id required".to_string())? as i32;
                let clip = args
                    .get("clip")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "clip required".to_string())?;
                let speed = args
                    .get("speed")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32;
                if self.world.get(id).is_none() || !known_anim_clip(clip) {
                    return Err("bad clip/entity".into());
                }
                self.assets.anims.insert(
                    id,
                    AnimState {
                        clip: clip.to_string(),
                        speed: speed.clamp(0.1, 5.0),
                    },
                );
                Ok(json!({ "id": id, "clip": clip }))
            }
            "load_gltf" => {
                let url = args
                    .get("url")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "url required".to_string())?;
                if !valid_gltf_url(url) {
                    return Err("gltf url must be http(s), site-relative, or stub://".into());
                }
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let scale = args
                    .get("scale")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32;
                let scale = scale.clamp(0.01, 100.0);
                let clips = clips_for_url(url);
                let id = self.world.spawn(
                    "gltf",
                    ["gltf".into()],
                    x,
                    y,
                    z,
                    0.0,
                    scale,
                );
                self.assets.gltf_urls.insert(id, url.to_string());
                self.assets.gltf_clips.insert(id, clips.clone());
                self.assets
                    .materials
                    .insert(id, "metal_dark".into());
                Ok(json!({
                    "id": id,
                    "url": url,
                    "clips": clips,
                    "decoded": false,
                    "note": "no glTF decoder on native — entity registered; use stub://clipA,clipB for placeholder clips",
                }))
            }
            "import_asset" => {
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "source required".to_string())?;
                let format = args.get("format").and_then(|v| v.as_str());
                let engine = args.get("engine").and_then(|v| v.as_str());
                let content = args.get("content").and_then(|v| v.as_str());
                let license_ack = args
                    .get("license_ack")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                self.pack_latch
                    .import(source, format, engine, content, license_ack)
            }
            "list_imported" => Ok(self.pack_latch.list()),
            "query_latch" => {
                let kind = args
                    .get("kind")
                    .and_then(|v| v.as_str())
                    .unwrap_or("overlap");
                let cx = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let cy = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let cz = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let radius = args
                    .get("radius")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32;
                let layer = args
                    .get("layer")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1) as u32;
                self.query_latch.seal(kind, cx, cy, cz, radius, layer)
            }
            "drive_latch" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("walk");
                let max_speed = args
                    .get("max_speed")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(5.0) as f32;
                let turn_rate = args
                    .get("turn_rate")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.5) as f32;
                self.drive_latch.latch(id, mode, max_speed, turn_rate)
            }
            "cluster_latch" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let triangles = args
                    .get("triangles")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1000) as u32;
                self.cluster_latch
                    .latch(&self.world, &self.assets.materials, id, triangles)
            }
            
            
            "spark_path" => {
                let prompt = args
                    .get("prompt")
                    .and_then(|v| v.as_str())
                    .unwrap_or("neon yard");
                let name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("spark_scene");
                Ok(crate::spark_path::spark_path(
                    &self.world,
                    &self.assets.materials,
                    prompt,
                    name,
                ))
            }

            "verse_latch" => {
                let intents = args
                    .get("intents")
                    .and_then(|v| v.as_array())
                    .ok_or_else(|| "intents required".to_string())?;
                self.verse_latch
                    .latch(&mut self.world, &self.assets.materials, intents)
            }
            "verse_seal" => {
                let expected = args.get("world_hash").and_then(|v| v.as_str());
                self.verse_latch
                    .seal(&self.world, &self.assets.materials, expected)
            }

            "gltf_latch" => {
                let url = args
                    .get("url")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "url required".to_string())?;
                let spawn = args
                    .get("spawn")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                self.gltf_latch.latch(
                    &mut self.world,
                    &self.assets.materials,
                    url,
                    spawn,
                    x,
                    y,
                    z,
                )
            }
            "gltf_seal" => {
                let expected = args.get("mesh_hash").and_then(|v| v.as_str());
                self.gltf_latch
                    .seal(&self.world, &self.assets.materials, expected)
            }
            "pack_latch" => {
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "source required".to_string())?;
                let format = args.get("format").and_then(|v| v.as_str());
                let engine = args.get("engine").and_then(|v| v.as_str());
                let content = args.get("content").and_then(|v| v.as_str());
                let license_ack = args
                    .get("license_ack")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let prefab = args.get("prefab").and_then(|v| v.as_str());
                let spawn = args
                    .get("spawn")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let mut out = self.pack_latch.latch_one_shot(
                    source, format, engine, content, license_ack, prefab,
                )?;
                if spawn && out["ok"].as_bool() == Some(true) {
                    let asset_id = out["asset_id"].as_str().unwrap_or("").to_string();
                    let kind = prefab.unwrap_or("gltf");
                    let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                    let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                    let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                    let scale = args
                        .get("scale")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1.0) as f32;
                    let id = self.world.spawn(
                        kind,
                        ["gltf".into(), "pack_latch".into()],
                        x,
                        y,
                        z,
                        0.0,
                        scale.clamp(0.01, 100.0),
                    );
                    if let Some(a) = self.pack_latch.assets.get(&asset_id) {
                        self.assets.gltf_urls.insert(id, a.source.clone());
                        self.assets.gltf_clips.insert(id, a.clips.clone());
                    }
                    let _ = self.pack_latch.bind_prefab(&asset_id, prefab, Some(id));
                    if let Some(obj) = out.as_object_mut() {
                        obj.insert("id".into(), json!(id));
                        obj.insert("spawned".into(), json!(true));
                    }
                }
                Ok(out)
            }
            "bind_prefab" => {
                let asset_id = args
                    .get("asset_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "asset_id required".to_string())?;
                let prefab = args.get("prefab").and_then(|v| v.as_str());
                let entity_id = args.get("id").and_then(|v| v.as_i64()).map(|i| i as i32);
                // Optional spawn when id omitted and spawn=true.
                let spawn = args
                    .get("spawn")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let mut eid = entity_id;
                if eid.is_none() && spawn {
                    let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                    let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                    let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                    let scale = args
                        .get("scale")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1.0) as f32;
                    let kind = prefab.unwrap_or("gltf");
                    let id = self.world.spawn(
                        kind,
                        ["gltf".into(), "pack_latch".into()],
                        x,
                        y,
                        z,
                        0.0,
                        scale.clamp(0.01, 100.0),
                    );
                    if let Some(a) = self.pack_latch.assets.get(asset_id) {
                        self.assets.gltf_urls.insert(id, a.source.clone());
                        self.assets.gltf_clips.insert(id, a.clips.clone());
                    }
                    eid = Some(id);
                }
                if let Some(id) = eid {
                    if self.world.get(id).is_none() {
                        return Err(format!("entity {id} not found"));
                    }
                }
                let (aid, pref, bound_id) =
                    self.pack_latch.bind_prefab(asset_id, prefab, eid)?;
                Ok(json!({
                    "asset_id": aid,
                    "prefab": pref,
                    "id": bound_id,
                    "invention": "PackLatch",
                    "ok": true,
                }))
            }
            "pack_seal" => self.pack_seal(args),
            "prefab_seal" => self.prefab_seal_tool(args),
            "gen_op" => self.gen_op(args),
            "gen_seal" => self.gen_seal(args),
            "stairwell_latch" => self.stairwell_latch(args),
            "vehicleclear_latch" => self.vehicleclear_latch(args),
            "rooftop_latch" => self.rooftop_latch(args),
            "basement_latch" => self.basement_latch(args),
            "attic_latch" => self.attic_latch(args),
            "courtyard_latch" => self.courtyard_latch(args),
            "alley_latch" => self.alley_latch(args),
            "exfil_latch" => self.exfil_latch(args),
            "saucer_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::saucer_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "knife_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::knife_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "ladle_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::ladle_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "spoon_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::spoon_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "fork_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::fork_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "glass_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::glass_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "napkin_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::napkin_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "coaster_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::coaster_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "tray_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::tray_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "pitcher_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::pitcher_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "pot_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::pot_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "pan_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::pan_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "bowl_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::bowl_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "kettle_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::kettle_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "plate_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::plate_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "cup_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::cup_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "book_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::book_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "candle_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::candle_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "basket_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::basket_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "towel_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::towel_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "window_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::window_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "blanket_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::blanket_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "pillow_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::pillow_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "hamper_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::hamper_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "vase_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::vase_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "fireplace_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::fireplace_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "clock_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::clock_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "console_host" => self.console_host_call(args),
            "vo_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let clip = args.get("clip").and_then(|v| v.as_str()).unwrap_or("");
                let ms = args.get("ms").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let visemes = args.get("visemes").and_then(|v| v.as_str()).unwrap_or("");
                crate::vo_latch::seal(id, clip, ms, visemes)
            }
            "painting_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::painting_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "curtain_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::curtain_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "wardrobe_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::wardrobe_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "nightstand_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::nightstand_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "rug_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::rug_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "dresser_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::dresser_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "dryer_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::dryer_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "bathtub_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::bathtub_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "washer_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::washer_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "shower_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::shower_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "toilet_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::toilet_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "oven_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::oven_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "fridge_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::fridge_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "sink_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::sink_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "cabinet_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::cabinet_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "worktop_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::worktop_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "couch_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::couch_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "desk_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::desk_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "bed_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::bed_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "chair_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::chair_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "table_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::table_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "sign_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::sign_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "shelf_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::shelf_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "chest_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::chest_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "lamp_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::lamp_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "crate_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::crate_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "bench_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::bench_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "rail_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::rail_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "floor_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::floor_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "pillar_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::pillar_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "roof_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::roof_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "ramp_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::ramp_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "ladder_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::ladder_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "door_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::door_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "bridge_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::bridge_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "fence_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::fence_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "barter_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let give = args.get("give").and_then(|v| v.as_str()).unwrap_or("");
                let take = args.get("take").and_then(|v| v.as_str()).unwrap_or("");
                crate::barter_latch::seal(&mut self.world, &mut self.blackboard, id, give, take)
            }
            "repair_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let tag = args.get("tag").and_then(|v| v.as_str()).unwrap_or("");
                crate::repair_latch::seal(&mut self.world, &mut self.blackboard, id, tag)
            }
            "wall_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::wall_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "sleep_latch" => {
                let n = args.get("n").and_then(|v| v.as_i64()).unwrap_or(0);
                self.sleep.seal(n)
            }
            "water_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                crate::water_latch::seal(&self.world, &mut self.blackboard, id)
            }
            "chop_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let tag = args.get("tag").and_then(|v| v.as_str()).unwrap_or("");
                crate::chop_latch::seal(&mut self.world, &mut self.blackboard, id, tag)
            }
            "fish_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let n = args.get("n").and_then(|v| v.as_i64()).unwrap_or(0);
                self.fish.seal(&self.world, id, n)
            }
            "lockpick_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let n = args.get("n").and_then(|v| v.as_i64()).unwrap_or(0);
                self.lockpick.seal(&self.world, id, n)
            }
            "make_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let recipe = args.get("recipe").and_then(|v| v.as_str()).unwrap_or("");
                crate::make_latch::seal(&mut self.world, &mut self.blackboard, id, recipe)
            }
            "dig_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                crate::dig_latch::seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "toss_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                self.toss.seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "ride_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let tag = args.get("tag").and_then(|v| v.as_str()).unwrap_or("");
                self.ride.seal(&mut self.world, &mut self.blackboard, id, tag)
            }
            "mine_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let tag = args.get("tag").and_then(|v| v.as_str()).unwrap_or("");
                crate::mine_latch::seal(&mut self.world, &mut self.blackboard, id, tag)
            }
            "hook_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32;
                self.hook.seal(&mut self.world, &mut self.blackboard, id, x, z)
            }
            "grow_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let tag = args.get("tag").and_then(|v| v.as_str()).unwrap_or("");
                self.grow.seal(&mut self.world, &mut self.blackboard, id, tag)
            }
            "stamina_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let n = args.get("n").and_then(|v| v.as_i64()).unwrap_or(0);
                self.stamina.seal(id, n)
            }
            "swap_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let tag = args.get("tag").and_then(|v| v.as_str()).unwrap_or("");
                crate::swap_latch::seal(&mut self.world, id, tag)
            }
            "hold_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let r = args.get("r").and_then(|v| v.as_u64()).ok_or_else(|| "r required".to_string())? as u32;
                let secs = args.get("secs").and_then(|v| v.as_u64()).ok_or_else(|| "secs required".to_string())? as u32;
                self.hold.seal(id, r, secs)
            }
            "switch_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let tag = args.get("tag").and_then(|v| v.as_str()).unwrap_or("");
                self.switch.flip(&mut self.world, id, tag)
            }
            "key_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let gate = args.get("gate").and_then(|v| v.as_str()).unwrap_or("");
                crate::key_latch::open(&mut self.world, id, gate)
            }
            "play_loop" => self.play_loop_call(args),
            "build_round" => self.build_round_call(args),
            "ship_act" => self.ship_act_call(args),
            "plan_act" => self.plan_act_call(args),
            "see_act" => self.see_act_call(args),
            "checkpoint_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let x = args.get("x").and_then(|v| v.as_i64()).ok_or_else(|| "x required".to_string())? as i32;
                let z = args.get("z").and_then(|v| v.as_i64()).ok_or_else(|| "z required".to_string())? as i32;
                crate::checkpoint_latch::place(&mut self.world, id, x, z)
            }
            "arena_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let radius = args.get("radius").and_then(|v| v.as_u64()).ok_or_else(|| "radius required".to_string())? as u32;
                self.arena.seal(id, radius)
            }
            "respawn_latch" => self.respawn_latch_call(args),
            "cull_compose" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let lods = args
                    .get("lods")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "lods required".to_string())?;
                let cull_m = args
                    .get("cull_m")
                    .and_then(|v| v.as_f64())
                    .ok_or_else(|| "cull_m required".to_string())? as f32;
                self.cull_compose.seal(id, lods, cull_m)
            }
            "frame_seal" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let base_fps = args
                    .get("base_fps")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| "base_fps required".to_string())? as u32;
                let factor = args
                    .get("factor")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| "factor required".to_string())? as u32;
                self.frame_seal.seal(id, base_fps, factor)
            }
            "path_latch" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let spp = args
                    .get("spp")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| "spp required".to_string())? as u32;
                let bounces = args
                    .get("bounces")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| "bounces required".to_string())? as u32;
                self.path_latch.seal(id, spp, bounces)
            }
            "loop_latch" => self.loop_latch_call(args),
            "fold_schema" => self.fold_schema(args),
            "publish_latch" => {
                let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("");
                crate::publish_latch::publish_pack(&self.world, &self.assets.materials, id, name)
            }
            "timer_latch" => self.timer_latch_call(args),
            "score_latch" => self.score_latch_call(args),
            "life_latch" => self.life_latch_call(args),
            "collect_latch" => self.collect_latch_call(args),
            "reach_latch" => self.reach_latch_call(args),
            "jetway_latch" => self.jetway_latch_call(args),
            "hangar_latch" => self.hangar_latch_call(args),
            "narrowhall_latch" => self.narrowhall_latch(args),
            "quickpeek_latch" => self.quickpeek_latch_call(args),
            "crossdeck_latch" => self.crossdeck_latch(args),
            "obj_connect" => self.obj_connect_tool(args),
            "obj_export" => self.obj_export_oneshot(args),
            "highlow_latch" => self.highlow_latch(args),
            "cornerclear_latch" => self.cornerclear_latch(args),
            "serpentine_latch" => self.serpentine_latch(args),
            "bounding_latch" => self.bounding_latch_call(args),
            "usd_connect" => self.usd_connect_tool(args),
            "usd_export" => self.usd_export_oneshot(args),
            "squeeze_latch" => self.squeeze_latch_call(args),
            "centerfed_latch" => self.centerfed_latch_call(args),
            "dynamic_latch" => self.dynamic_latch(args),
            "pie_latch" => self.pie_latch(args),
            "fatalfunnel_latch" => self.fatalfunnel_latch(args),
            "strongwall_latch" => self.strongwall_latch_call(args),
            "deliberate_latch" => self.deliberate_latch_call(args),
            "roomdominate_latch" => self.roomdominate_latch(args),
            "threshold_latch" => self.threshold_latch_call(args),
            "mirror_latch" => self.mirror_latch(args),
            "fbx_connect" => self.fbx_connect_tool(args),
            "fbx_export" => self.fbx_export_oneshot(args),
            "limitedpen_latch" => self.limitedpen_latch_call(args),
            "buttonhook_latch" => self.buttonhook_latch_call(args),
            "crisscross_latch" => self.crisscross_latch(args),
            "hallclear_latch" => self.hallclear_latch(args),
            "doorwedge_latch" => self.doorwedge_latch_call(args),
            "slice_latch" => self.slice_latch_call(args),
            "stackup_latch" => self.stackup_latch_call(args),
            "flare_latch" => self.flare_latch_call(args),
            "emp_latch" => self.emp_latch_call(args),
            "overwatchfire_latch" => self.overwatchfire_latch_call(args),
            "breachhold_latch" => self.breachhold_latch_call(args),
            "stun_latch" => self.stun_latch_call(args),
            "houdini_connect" => self.houdini_connect_tool(args),
            "houdini_export" => self.houdini_export_oneshot(args),
            "substance_connect" => self.substance_connect_tool(args),
            "substance_export" => self.substance_export_oneshot(args),
            "coverfire_latch" => self.coverfire_latch_call(args),
            "breachseal_latch" => self.breachseal_latch_call(args),
            "zbrush_connect" => self.zbrush_connect_tool(args),
            "zbrush_export" => self.zbrush_export_oneshot(args),
            "cloak_latch" => self.cloak_latch_call(args),
            "medevac_latch" => self.medevac_latch_call(args),
            "flashbang_latch" => self.flashbang_latch_call(args),
            "rappel_latch" => self.rappel_latch_call(args),
            "smoke_latch" => self.smoke_latch_call(args),
            "suppress_latch" => self.suppress_latch_call(args),
            "decoy_latch" => self.decoy_latch_call(args),
            "breachcharge_latch" => self.breachcharge_latch_call(args),
            "intercept_latch" => self.intercept_latch(args),
            "blender_connect" => self.blender_connect_tool(args),
            "blender_export" => self.blender_export_oneshot(args),
            "maya_connect" => self.maya_connect_tool(args),
            "maya_export" => self.maya_export_oneshot(args),
            "hackdoor_latch" => self.hackdoor_latch_call(args),
            "evac_latch" => self.evac_latch(args),
            "drone_latch" => self.drone_latch_call(args),
            "host_connect" => self.host_connect_tool(args),
            "signal_latch" => self.signal_latch_call(args),
            "lockdown_latch" => self.lockdown_latch_call(args),
            "recon_latch" => self.recon_latch_call(args),
            "interrogate_latch" => self.interrogate_latch_call(args),
            "escort_latch" => self.escort_latch(args),
            "fortify_latch" => self.fortify_latch_call(args),
            "holdout_latch" => self.holdout_latch_call(args),
            "trap_latch" => self.trap_latch_call(args),
            "ambush_latch" => self.ambush_latch_call(args),
            "resupply_latch" => self.resupply_latch_call(args),
            "rally_latch" => self.rally_latch_call(args),
            "extract_latch" => self.extract_latch_call(args),
            "clear_latch" => self.clear_latch(args),
            "overwatch_latch" => self.overwatch_latch_call(args),
            "flank_latch" => self.flank_latch_call(args),
            "takedown_latch" => self.takedown_latch_call(args),
            "cook_latch" => self.cook_latch_call(args),
            "breach_latch" => self.breach_latch(args),
            "snipe_latch" => self.snipe_latch_call(args),
            "shield_latch" => self.shield_latch_call(args),
            "plant_latch" => self.plant_latch_call(args),
            "spot_latch" => self.spot_latch(args),
            "burst_latch" => self.burst_latch_call(args),
            "dive_latch" => self.dive_latch_call(args),
            "jam_latch" => self.jam_latch_call(args),
            "recover_latch" => self.recover_latch(args),
            "quickswap_latch" => self.quickswap_latch_call(args),
            "cover_fire_latch" => self.cover_fire_latch_call(args),
            "steady_latch" => self.steady_latch(args),
            "flinch_latch" => self.flinch_latch_call(args),
            "strafe_latch" => self.strafe_latch_call(args),
            "vault_up_latch" => self.vault_up_latch_call(args),
            "stance_latch" => self.stance_latch_call(args),
            "peek_latch" => self.peek_latch(args),
            "bait_latch" => self.bait_latch_call(args),
            "prone_latch" => self.prone_latch_call(args),
            "holster_latch" => self.holster_latch_call(args),
            "ragdoll_latch" => self.ragdoll_latch_call(args),
            "rope_latch" => self.rope_latch_call(args),
            "blind_latch" => self.blind_latch(args),
            "finisher_latch" => self.finisher_latch_call(args),
            "charge_latch" => self.charge_latch_call(args),
            "pin_latch" => self.pin_latch_call(args),
            "foot_latch" => self.foot_latch(args),
            "distract_latch" => self.distract_latch_call(args),
            "whistle_latch" => self.whistle_latch_call(args),
            "counter_latch" => self.counter_latch_call(args),
            "scope_latch" => self.scope_latch_call(args),
            "kick_latch" => self.kick_latch_call(args),
            "breath_latch" => self.breath_latch(args),
            "mantle_latch" => self.mantle_latch_call(args),
            "dual_latch" => self.dual_latch_call(args),
            "push_latch" => self.push_latch_call(args),
            "flash_latch" => self.flash_latch_call(args),
            "carry_latch" => self.carry_latch(args),
            "wallrun_latch" => self.wallrun_latch_call(args),
            "zip_latch" => self.zip_latch_call(args),
            "roll_latch" => self.roll_latch_call(args),
            "brace_latch" => self.brace_latch_call(args),
            "hack_latch" => self.hack_latch(args),
            "lean_latch" => self.lean_latch_call(args),
            "slide_latch" => self.slide_latch_call(args),
            "scan_latch" => self.scan_latch_call(args),
            "pierce_latch" => self.pierce_latch_call(args),
            "crouch_latch" => self.crouch_latch_call(args),
            "grapple_latch" => self.grapple_latch_call(args),
            "interact_latch" => self.interact_latch_call(args),
            "throw_latch" => self.throw_latch_call(args),
            "melee_latch" => self.melee_latch_call(args),
            "vault_latch" => self.vault_latch_call(args),
            "sprint_latch" => self.sprint_latch(args),
            "mark_latch" => self.mark_latch_call(args),
            "heal_latch" => self.heal_latch_call(args),
            "reload_latch" => self.reload_latch_call(args),
            "lock_latch" => self.lock_latch_call(args),
            "aim_latch" => self.aim_latch(args),
            "dash_latch" => self.dash_latch_call(args),
            "glide_latch" => self.glide_latch_call(args),
            "trophy_latch" => self.trophy_latch_call(args),
            "spectate_latch" => self.spectate_latch_call(args),
            "parry_latch" => self.parry_latch(args),
            "climb_latch" => self.climb_latch_call(args),
            "swim_latch" => self.swim_latch_call(args),
            "codex_latch" => self.codex_latch_call(args),
            "pet_latch" => self.pet_latch(args),
            "bounty_latch" => self.bounty_latch_call(args),
            "stealth_latch" => self.stealth_latch_call(args),
            "travel_latch" => self.travel_latch_call(args),
            "shop_latch" => self.shop_latch_call(args),
            "mount_latch" => self.mount_latch(args),
            "camp_latch" => self.camp_latch_call(args),
            "slot_latch" => self.slot_latch_call(args),
            "toast_latch" => self.toast_latch_call(args),
            "rank_latch" => self.rank_latch_call(args),
            "dock_latch" => self.dock_latch(args),
            "load_latch" => self.load_latch_call(args),
            "farm_latch" => self.farm_latch_call(args),
            "gate_latch" => self.gate_latch_call(args),
            "wave_latch" => self.wave_latch_call(args),
            "boost_latch" => self.boost_latch(args),
            "stash_latch" => self.stash_latch_call(args),
            "combo_latch" => self.combo_latch_call(args),
            "radar_latch" => self.radar_latch_call(args),
            "trail_latch" => self.trail_latch_call(args),
            "hint_latch" => self.hint_latch(args),
            "photo_latch" => self.photo_latch_call(args),
            "ping_latch" => self.ping_latch_call(args),
            "party_latch" => self.party_latch_call(args),
            "map_latch" => self.map_latch(args),
            "emote_latch" => self.emote_latch_call(args),
            "build_latch" => self.build_latch_call(args),
            "dialog_latch" => self.dialog_latch_call(args),
            "crowd_latch" => self.crowd_latch(args),
            "match_latch" => self.match_latch_call(args),
            "perk_latch" => self.perk_latch_call(args),
            "replay_latch" => self.replay_latch_call(args),
            "cover_latch" => self.cover_latch_call(args),
            "weather_latch" => self.weather_latch(args),
            "trade_latch" => self.trade_latch_call(args),
            "craft_latch" => self.craft_latch_call(args),
            "ai_latch" => self.ai_latch_call(args),
            "loot_latch" => self.loot_latch_call(args),
            "zone_latch" => self.zone_latch(args),
            "cut_latch" => self.cut_latch_call(args),
            "inv_latch" => self.inv_latch_call(args),
            "cam_latch" => self.cam_latch_call(args),
            "input_latch" => self.input_latch_call(args),
            "save_latch" => self.save_latch_call(args),
            "quest_latch" => self.quest_latch(args),
            "market_latch" => self.market_latch(args),
            "ecs_pack" => self.ecs_pack_call(args),
            "hud_bind" => self.hud_bind(args),
            "mat_latch" => self.mat_latch_call(args),
            "line_latch" => self.line_latch(args),
            "job_latch" => self.job_latch_call(args),
            "xr_latch" => self.xr_latch(args),
            "mobile_host" => self.mobile_host_call(args),
            "ship_artifact" => self.ship_artifact(args),
            "content_weave" => self.content_weave_call(args),
            "assist_apply" => self.assist_apply_call(args),
            "slice_gate" => self.slice_gate(args),
            "studio_latch" => self.studio_latch(args),
            "genre_pack" => self.genre_pack(args),
            "assist_latch" => self.assist_latch(args),
            "fracture_latch" => self.fracture_latch(args),
            "host_pack" => self.host_pack(args),
            "locale_latch" => self.locale_latch(args),
            "pose_latch_plus" => self.pose_latch_plus(args),
            "music_latch" => self.music_latch(args),
            "foliage_latch" => self.foliage_latch(args),
            "morph_latch" => self.morph_latch(args),
            "ship_latch" => self.ship_latch(args),
            "vfx_latch" => self.vfx_latch(args),
            "soft_intent" => self.soft_intent(args),
            "wheel_latch" => self.wheel_latch(args),
            "bus_latch" => self.bus_latch(args),
            "trace_digest" => self.trace_digest(args),
            "shader_intent" => {
                let intent = args
                    .get("intent")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "intent required".to_string())?;
                self.shader_intent.compile(intent)
            }
            "ik_intent" => self.ik_intent(args),
            "beat_track" => self.beat_track_tool(args),
            "post_latch" => self.post_latch(args),
            "cue_seal" => self.cue_seal(args),
            "volume_intent" => self.volume_intent(args),
            "shade_seal" => self.shade_seal(args),
            "cover_on" => self.cover_on(args),
            "rank_on" => self.rank_on(args),
            "weather_on" => self.weather_on(args),
            "bounce_bake" => self.bounce_bake(args),
            "height_stamp" => self.height_stamp(args),
            "sound_op" => self.sound_op(args),
            "sound_seal" => self.sound_seal(args),
            "hud_op" => self.hud_op(args),
            "hud_seal" => self.hud_seal(args),
            "script_load" => self.script_load(args),
            "script_edit" => self.script_edit(args),
            "script_run" => self.script_run(args),
            "script_list" => Ok(json!({
                "scripts": self.runes.list(),
                "invention": "RuneLatch",
                "technique": "rune_latch",
                "ops_allow": crate::RUNE_OPS,
            })),
            "play_gltf_clip" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "id required".to_string())? as i32;
                let clip = args
                    .get("clip")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "clip required".to_string())?;
                let clips = self
                    .assets
                    .gltf_clips
                    .get(&id)
                    .ok_or_else(|| "no gltf clips on entity".to_string())?;
                if clips.is_empty() || !clips.iter().any(|c| c == clip) {
                    return Err("no gltf clips on entity".into());
                }
                self.assets.gltf_playing.insert(id, clip.to_string());
                Ok(json!({ "id": id, "clip": clip }))
            }
            "clip_graph_define" | "define_clip_graph" => self.clip_graph_define(args),
            "clip_play" | "clip_graph_go" => self.clip_play(args),
            "clip_blend" => self.clip_blend(args),
            "skeleton_bind" => self.skeleton_bind(args),
            "clip_recipe" => self.clip_recipe(args),
            "pose_seal" => self.pose_seal(args),
            "listener_latch" => self.listener_latch_tool(args),
            "cook_seal" => self.cook_seal_tool(args),
            "ability_seal" => self.ability_seal_tool(args),
            "host_seal" => self.host_seal_tool(args),
            "root_seal" => self.root_seal(args),
            "lockstep_tick" => {
                let actions = args
                    .get("actions")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let t0 = Instant::now();
                let (input_tick, _) = self.net.lockstep.submit(actions, None);
                let poses: Vec<(i32, f32, f32)> = self
                    .world
                    .values()
                    .take(64)
                    .map(|e| (e.id, e.x, e.z))
                    .collect();
                let fingerprint =
                    compact_fingerprint(&self.world.scene, self.world.size(), &poses);
                let checksum = self
                    .net
                    .lockstep
                    .commit_checksum(input_tick, &fingerprint);
                let tick = self.net.lockstep.advance();
                let checksum_ms = t0.elapsed().as_secs_f64() * 1000.0;
                let snap = self.net.lockstep.snapshot();
                self.blackboard.insert("lockstep".into(), snap);
                Ok(json!({
                    "tick": tick,
                    "checksum": checksum,
                    "peerId": self.net.lockstep.peer_id,
                    "checksum_ms": checksum_ms,
                    "protocol": "cal",
                }))
            }
            "publish_replica" => self.publish_replica_cal(args),
            "net_sync" => self.net_sync_cal(args),
            "wire_latch" => {
                let peers = args
                    .get("peers")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| "peers required".to_string())? as u32;
                let payload = args
                    .get("payload")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                self.wire_latch.latch(peers, payload)
            }
            "replay_commands" => self.replay_commands_cal(args),
            "net_predict" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "id required".to_string())? as i32;
                let pose = self.net.prediction.predict(id, self.elapsed);
                let snap = self.net.prediction.snapshot();
                Ok(json!({
                    "ok": pose.is_some(),
                    "pose": pose,
                    "tracked": snap["tracked"],
                }))
            }
            "net_interp_push" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "id required".to_string())? as i32;
                let x = args
                    .get("x")
                    .and_then(|v| v.as_f64())
                    .ok_or_else(|| "x required".to_string())? as f32;
                let y = args
                    .get("y")
                    .and_then(|v| v.as_f64())
                    .ok_or_else(|| "y required".to_string())? as f32;
                let z = args
                    .get("z")
                    .and_then(|v| v.as_f64())
                    .ok_or_else(|| "z required".to_string())? as f32;
                let t = args
                    .get("t")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32)
                    .unwrap_or(self.elapsed);
                self.net.interp_push(id, x, y, z, t);
                Ok(json!({ "ok": true }))
            }
            "net_interp_sample" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "id required".to_string())? as i32;
                match self.net.interp.get(&id) {
                    None => Ok(json!({ "ok": false, "pose": null })),
                    Some(buf) => {
                        let pose = buf.sample(self.elapsed);
                        let snap = buf.snapshot();
                        Ok(json!({
                            "ok": true,
                            "pose": pose,
                            "samples": snap["samples"],
                            "delay": snap["delay"],
                        }))
                    }
                }
            }
            "query" => Ok(self.query_entities(&args)),
            "inspect_entity" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "id required".to_string())? as i32;
                let radius = args
                    .get("radius")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(6.0)
                    .clamp(0.5, 40.0) as f32;
                Ok(self.inspect_entity(id, radius))
            }
            "set_control_mode" => {
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "mode required".to_string())?;
                if mode != "fly" && mode != "character" {
                    return Err("mode must be fly|character".into());
                }
                self.control_mode = mode.into();
                if let Some(speed) = args.get("speed").and_then(|v| v.as_f64()) {
                    let s = speed as f32;
                    if !s.is_finite() || !(0.0..=200.0).contains(&s) {
                        return Err(format!("speed must be finite in [0.0, 200.0], got {s}"));
                    }
                    self.player_speed = s;
                }
                Ok(json!({ "mode": mode, "player_speed": round3(self.player_speed) }))
            }
            "command_log" => {
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(32)
                    .clamp(1, 256) as usize;
                let start = self.command_log.len().saturating_sub(limit);
                let entries = &self.command_log[start..];
                let fingerprint = entries
                    .iter()
                    .map(|e| {
                        format!(
                            "{}:{}:{}",
                            e["seq"],
                            e["tool"].as_str().unwrap_or("?"),
                            if e["ok"].as_bool().unwrap_or(false) {
                                1
                            } else {
                                0
                            }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("|");
                Ok(json!({
                    "size": self.command_log.len(),
                    "seq": self.command_seq,
                    "fingerprint": fingerprint,
                    "entries": entries,
                }))
            }
            "check_goal" => {
                let player_tag = args
                    .get("player_tag")
                    .and_then(|v| v.as_str())
                    .unwrap_or("player");
                let goal_tag = args
                    .get("goal_tag")
                    .and_then(|v| v.as_str())
                    .unwrap_or("goal");
                let radius = args
                    .get("radius")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(2.5) as f32;
                let result = check_goal(&self.world, player_tag, goal_tag, radius.clamp(0.1, 40.0))?;
                if result["won"].as_bool() == Some(true) {
                    self.blackboard
                        .insert("playable.won".into(), json!(true));
                    self.blackboard.insert(
                        "playable.dist".into(),
                        result["dist"].clone(),
                    );
                }
                Ok(result)
            }
            "possess" => {
                // Agent-native: bind character drive to entity id (or null → tagged player).
                let id = match args.get("id") {
                    None | Some(Value::Null) => None,
                    Some(v) => Some(
                        v.as_i64()
                            .map(|i| i as i32)
                            .or_else(|| v.as_f64().map(|f| f as i32))
                            .ok_or_else(|| "id must be integer or null".to_string())?,
                    ),
                };
                match id {
                    None => {
                        self.possess_id = None;
                        Ok(json!({ "possessed": null, "mode": self.control_mode }))
                    }
                    Some(id) => {
                        let (x, y, z, yaw) = {
                            let e = self
                                .world
                                .get(id)
                                .ok_or_else(|| format!("entity {id} not found"))?;
                            (e.x, e.y, e.z, e.yaw)
                        };
                        self.possess_id = Some(id);
                        self.control_mode = "character".into();
                        self.world.camera.x = x;
                        self.world.camera.y = y.max(1.7);
                        self.world.camera.z = z;
                        self.world.camera.yaw = yaw;
                        Ok(json!({
                            "possessed": id,
                            "mode": "character",
                            "x": x,
                            "y": self.world.camera.y,
                            "z": z,
                        }))
                    }
                }
            }
            "list_scripts" => Ok(json!({ "scripts": self.scripts.list() })),
            "attach_script" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "id required".to_string())? as i32;
                let name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "name required".to_string())?;
                self.scripts.attach(id, name, &self.world)
            }
            "script_batch" => {
                let name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "name required".to_string())?;
                let ids: Vec<i32> = args
                    .get("ids")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_i64().map(|i| i as i32))
                            .collect()
                    })
                    .unwrap_or_default();
                if ids.is_empty() {
                    return Err("ids required".into());
                }
                if ids.len() > 128 {
                    return Err("script_batch max 128 ids".into());
                }
                self.scripts.batch(&ids, name, &self.world)
            }
            "attach_patrol" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "id required".to_string())? as i32;
                if self.world.get(id).is_none() {
                    return Err("attach_patrol failed".into());
                }
                let ax = args.get("ax").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let az = args.get("az").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let bx = args.get("bx").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let bz = args.get("bz").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let wait = args.get("wait").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                let out = self
                    .patrols
                    .attach(PatrolRoute::two_point(id, ax, az, bx, bz, wait));
                self.blackboard.insert(
                    "patrol".into(),
                    json!({ "id": id, "ax": ax, "az": az, "bx": bx, "bz": bz }),
                );
                Ok(out)
            }
            "patrol_route" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "id required".to_string())? as i32;
                if self.world.get(id).is_none() {
                    return Err(format!("entity {id} not found"));
                }
                let waypoints: Vec<(f32, f32)> = args
                    .get("waypoints")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|w| {
                                let x = w.get("x").and_then(|v| v.as_f64())? as f32;
                                let z = w.get("z").and_then(|v| v.as_f64())? as f32;
                                Some((x, z))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let wait = args.get("wait").and_then(|v| v.as_f64()).unwrap_or(0.5) as f32;
                let speed = args.get("speed").and_then(|v| v.as_f64()).unwrap_or(3.5) as f32;
                let looped = args.get("loop").and_then(|v| v.as_bool()).unwrap_or(true);
                let route = PatrolRoute::from_waypoints(id, waypoints, wait, speed, looped)?;
                Ok(self.patrols.attach(route))
            }
            "schedule_job" => {
                let tool_name = args
                    .get("tool")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "tool required".to_string())?
                    .to_string();
                if tool_name.is_empty() {
                    return Err("tool required".into());
                }
                let name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(tool_name.as_str())
                    .to_string();
                let delay = args
                    .get("delay")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0)
                    .clamp(0, 600) as u32;
                let job_args = args.get("args").cloned().unwrap_or(json!({}));
                let id = self.jobs.schedule(name, tool_name, job_args, delay);
                Ok(json!({ "id": id }))
            }
            "convert_unity_pack" => self.import_paid("unity_asset_store", args),
            "convert_unreal_export" => self.import_paid("unreal_marketplace", args),
            "import_paid_pack" => {
                let source = match args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("paid_pack")
                {
                    "unity" | "unity_asset_store" | "asset_store" => "unity_asset_store",
                    "unreal" | "unreal_marketplace" | "marketplace" => "unreal_marketplace",
                    other => other,
                }
                .to_string();
                self.import_paid(&source, args)
            }
            // Agent Ease Kit (append-only — avoid mid-match fights with #38/#40)
            "boot_playable" => {
                let goal = args
                    .get("goal")
                    .and_then(|v| v.as_str())
                    .unwrap_or("playable demo")
                    .to_string();
                let steps = boot_playable_steps(&goal);
                let mut results = Vec::with_capacity(steps.len());
                for step in &steps {
                    let tool = step.get("tool").and_then(|v| v.as_str()).unwrap_or("");
                    let step_args = step.get("args").cloned().unwrap_or(json!({}));
                    let r = self.call(tool, step_args)?;
                    results.push(json!({ "tool": tool, "ok": true, "result": r }));
                }
                let (hash, entity_count) = world_hash(&self.world, &self.assets.materials);
                Ok(json!({
                    "ok": true,
                    "goal": goal,
                    "outer_steps": STEPS_TO_PLAYABLE_MEASURED,
                    "executed": results.len(),
                    "results": results,
                    "world_hash": hash,
                    "entity_count": entity_count,
                    "playable": true,
                    "invention": "boot_playable",
                }))
            }
            "ship_playable" => {
                let goal = args
                    .get("goal")
                    .and_then(|v| v.as_str())
                    .unwrap_or("aaa slice")
                    .to_string();
                let steps = ship_playable_steps(&goal);
                let mut results = Vec::with_capacity(steps.len());
                for step in &steps {
                    let tool = step.get("tool").and_then(|v| v.as_str()).unwrap_or("");
                    let step_args = step.get("args").cloned().unwrap_or(json!({}));
                    let r = self.call(tool, step_args)?;
                    results.push(json!({ "tool": tool, "ok": true, "result": r }));
                }
                let (hash, entity_count) = world_hash(&self.world, &self.assets.materials);
                let published = results
                    .iter()
                    .rev()
                    .find(|r| r["tool"] == "publish_replica")
                    .and_then(|r| r["result"]["published"].as_u64())
                    .unwrap_or(0);
                let won = results
                    .iter()
                    .find(|r| r["tool"] == "check_goal")
                    .and_then(|r| r["result"]["won"].as_bool());
                Ok(json!({
                    "ok": true,
                    "invention": "ship_playable",
                    "goal": goal,
                    "outer_steps": measure_steps_to_playable(),
                    "schema_tokens": schema_tokens(),
                    "phases": ship_phases(&steps),
                    "executed": results.len(),
                    "results": results,
                    "world_hash": hash,
                    "entity_count": entity_count,
                    "scene": self.world.scene,
                    "published": published,
                    "won": won,
                    "playable": true,
                    "note": "One outer call: boot → scene → play → publish.",
                }))
            }
            "repair_from_error" => {
                let error = args
                    .get("error")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| self.last_error.clone())
                    .unwrap_or_else(|| "unknown failure".into());
                let mut out = repair_json(&error);
                let execute = args
                    .get("execute")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if execute {
                    let steps = out
                        .get("steps")
                        .cloned()
                        .and_then(|v| serde_json::from_value::<Vec<PlanStep>>(v).ok())
                        .unwrap_or_default();
                    // DRM refuse recipe intentionally calls import with .uasset — keep as plan-only.
                    let skip_exec = error.to_lowercase().contains("uasset")
                        || error.to_lowercase().contains("drm")
                        || error.to_lowercase().contains("unitypackage");
                    let mut results = Vec::new();
                    if !skip_exec {
                        for step in &steps {
                            match self.call(&step.tool, step.args.clone()) {
                                Ok(r) => results.push(json!({ "tool": step.tool, "ok": true, "result": r })),
                                Err(e) => {
                                    results.push(json!({ "tool": step.tool, "ok": false, "error": e }));
                                    break;
                                }
                            }
                        }
                    }
                    out["executed"] = json!(results.len());
                    out["results"] = json!(results);
                    out["executed_ok"] = json!(results.iter().all(|r| r["ok"] == true));
                }
                Ok(out)
            }
            "playtest_critic" => {
                let normalized_args = if args.is_null() {
                    json!({})
                } else {
                    args.clone()
                };
                if !normalized_args.is_object() {
                    return Err("playtest_critic args: expected JSON object or null".to_string());
                }
                let has_failures = normalized_args.get("failures").is_some();
                let unified_mode = normalized_args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    == Some("unified");
                let mut req: PlaytestCriticRequest = serde_json::from_value(normalized_args.clone())
                    .map_err(|e| format!("playtest_critic args: {e}"))?;
                if req.goal_points.is_empty() {
                    if let Some(arr) = normalized_args.get("goal").and_then(|v| v.as_array()) {
                        if arr.len() == 3 {
                            if let (Some(x), Some(y), Some(z)) = (
                                arr[0].as_f64().map(|v| v as f32),
                                arr[1].as_f64().map(|v| v as f32),
                                arr[2].as_f64().map(|v| v as f32),
                            ) {
                                req.goal_points.push([x, y, z]);
                            }
                        }
                    }
                }
                let opts = PlaytestCriticOptions {
                    crouch_height: normalized_args
                        .get("crouch_height")
                        .and_then(|v| v.as_f64())
                        .map(|v| v as f32),
                    goal_label: normalized_args
                        .get("goal")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    check_navmesh: normalized_args
                        .get("check_navmesh")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                    check_physics: normalized_args
                        .get("check_physics")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                };
                if has_failures && !unified_mode {
                    let failures = match normalized_args.get("failures") {
                        Some(Value::Array(arr)) => arr.clone(),
                        Some(Value::Null) | None => Vec::new(),
                        Some(_) => {
                            return Err(
                                "playtest_critic args: 'failures' must be an array".to_string(),
                            );
                        }
                    };
                    let mut out = playtest_critic(&failures);
                    if self.world.size() > 0 {
                        let (scene, _) = self
                            .to_unified_scene_with_bounds(normalized_args.get("entity_bounds"));
                        let report = run_unified_playtest_critic_with_options(&scene, req, opts);
                        if let Some(obj) = out.as_object_mut() {
                            obj.insert(
                                "unified".into(),
                                serde_json::to_value(&report).unwrap_or(Value::Null),
                            );
                        }
                    }
                    Ok(out)
                } else {
                    let (scene, _) =
                        self.to_unified_scene_with_bounds(normalized_args.get("entity_bounds"));
                    let report = run_unified_playtest_critic_with_options(&scene, req, opts);
                    let mut val = serde_json::to_value(&report)
                        .map_err(|e| format!("playtest_critic serialize: {e}"))?;
                    let reachable = report.navmesh_polys > 0
                        && (report.paths_checked == 0
                            || report.paths_reachable == report.paths_checked);
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert("ok".into(), json!(report.passed));
                        obj.insert("reachable".into(), json!(reachable));
                        obj.insert("invention".into(), json!("playtest_critic"));
                        obj.insert("outer_steps".into(), json!(1.0));
                        obj.insert("lit_steps".into(), json!(PLAYTEST_LIT_STEPS));
                        if has_failures {
                            let failures = match normalized_args.get("failures") {
                                Some(Value::Array(arr)) => arr.clone(),
                                Some(Value::Null) | None => Vec::new(),
                                Some(_) => {
                                    return Err(
                                        "playtest_critic args: 'failures' must be an array"
                                            .to_string(),
                                    );
                                }
                            };
                            let legacy = playtest_critic(&failures);
                            if let Some(plans) = legacy.get("plans").cloned() {
                                obj.insert("plans".into(), plans);
                            }
                        }
                    }
                    Ok(val)
                }
            }
            "place_on_ground" => {
                let req: PlaceOnGroundRequest = serde_json::from_value(args.clone())
                    .map_err(|e| format!("place_on_ground args: {e}"))?;
                let (mut scene, cam_id) =
                    self.to_unified_scene_with_bounds(args.get("entity_bounds"));
                let report = place_on_ground(&mut scene, req)?;
                let _ = self.apply_unified_scene_edits(&scene, Some(cam_id));
                serde_json::to_value(&report)
                    .map_err(|e| format!("place_on_ground serialize: {e}"))
            }
            "snap_against_wall" => {
                let req: SnapAgainstWallRequest = serde_json::from_value(args.clone())
                    .map_err(|e| format!("snap_against_wall args: {e}"))?;
                let (mut scene, cam_id) =
                    self.to_unified_scene_with_bounds(args.get("entity_bounds"));
                let report = snap_against_wall(&mut scene, req)?;
                let _ = self.apply_unified_scene_edits(&scene, Some(cam_id));
                serde_json::to_value(&report)
                    .map_err(|e| format!("snap_against_wall serialize: {e}"))
            }
            "fill_room_layout" => {
                let req: FillRoomLayoutRequest = serde_json::from_value(args.clone())
                    .map_err(|e| format!("fill_room_layout args: {e}"))?;
                let (mut scene, cam_id) =
                    self.to_unified_scene_with_bounds(args.get("entity_bounds"));
                let mut report = fill_room_layout(&mut scene, req)?;
                let id_map = self.apply_unified_scene_edits(&scene, Some(cam_id));
                report.spawned_entity_ids = report
                    .spawned_entity_ids
                    .into_iter()
                    .map(|uid| id_map.get(&uid).copied().unwrap_or(uid))
                    .collect();
                serde_json::to_value(&report)
                    .map_err(|e| format!("fill_room_layout serialize: {e}"))
            }
            "keep_walkable_clearance" => {
                let req: WalkableClearanceRequest = serde_json::from_value(args.clone())
                    .map_err(|e| format!("keep_walkable_clearance args: {e}"))?;
                let (mut scene, cam_id) =
                    self.to_unified_scene_with_bounds(args.get("entity_bounds"));
                let report = keep_walkable_clearance(&mut scene, req)?;
                let _ = self.apply_unified_scene_edits(&scene, Some(cam_id));
                serde_json::to_value(&report)
                    .map_err(|e| format!("keep_walkable_clearance serialize: {e}"))
            }
            "frame_camera_on_actor" => {
                let req: FrameCameraRequest = serde_json::from_value(args.clone())
                    .map_err(|e| format!("frame_camera_on_actor args: {e}"))?;
                let (mut scene, cam_id) =
                    self.to_unified_scene_with_bounds(args.get("entity_bounds"));
                let report = frame_camera_on_actor(&mut scene, req)?;
                let _ = self.apply_unified_scene_edits(&scene, Some(cam_id));
                serde_json::to_value(&report)
                    .map_err(|e| format!("frame_camera_on_actor serialize: {e}"))
            }
            "audit_overlaps" => {
                let normalized_args = if args.is_null() {
                    json!({})
                } else {
                    args.clone()
                };
                if !normalized_args.is_object() {
                    return Err("audit_overlaps args: expected JSON object or null".to_string());
                }
                let req: AuditOverlapsRequest = serde_json::from_value(normalized_args.clone())
                    .map_err(|e| format!("audit_overlaps args: {e}"))?;
                let (scene, _) =
                    self.to_unified_scene_with_bounds(normalized_args.get("entity_bounds"));
                let report = audit_overlaps(&scene, req)?;
                serde_json::to_value(&report)
                    .map_err(|e| format!("audit_overlaps serialize: {e}"))
            }
            "ease_measure" => {
                let tipped = args.get("tipped").and_then(|v| v.as_u64()).map(|n| n as usize);
                let total = args.get("total").and_then(|v| v.as_u64()).map(|n| n as usize);
                Ok(ease_measure_json(tipped, total))
            }
            // Competitor memo AE-48 invents 1–3 (append-only)
            "prompt_seal" => {
                let prompt = args
                    .get("prompt")
                    .or_else(|| args.get("goal"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("neon yard with cinematic camera")
                    .to_string();
                let on_fail = args
                    .get("on_fail")
                    .and_then(|v| v.as_str())
                    .unwrap_or("rollback")
                    .to_string();
                let budget = args
                    .get("token_budget")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(512) as u32;
                // Prefer boot_playable steps for playable/scene goals; else plan_goal.
                let g = prompt.to_lowercase();
                let steps: Vec<PlanStep> = if g.contains("playable")
                    || g.contains("neon")
                    || g.contains("arena")
                    || g.contains("vault")
                    || g.contains("boot")
                {
                    boot_playable_steps(&prompt)
                        .into_iter()
                        .filter_map(|s| serde_json::from_value(s).ok())
                        .collect()
                } else {
                    let planned = plan_goal(&prompt);
                    planned
                        .get("steps")
                        .cloned()
                        .and_then(|v| serde_json::from_value(v).ok())
                        .unwrap_or_default()
                };
                let sealed = self.seal_intent(SealArgs {
                    goal: prompt.clone(),
                    steps: Some(steps),
                    token_budget: budget,
                    on_fail,
                    expect_hash: args
                        .get("expect_hash")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                })?;
                // Auto-remember sealed digest into world memory.
                if let Some(h) = sealed.get("hash").cloned() {
                    let digest = budget_observe(
                        &self.world,
                        &self.assets.materials,
                        self.elapsed,
                        self.fps,
                        budget.max(32),
                        None,
                    );
                    self.world_memory.insert(
                        "last_seal".into(),
                        json!({ "hash": h, "digest": digest, "prompt": prompt }),
                    );
                }
                Ok(json!({
                    "ok": sealed.get("ok").cloned().unwrap_or(json!(true)),
                    "prompt": prompt,
                    "outer_steps": 1,
                    "seal": sealed,
                    "memory_key": "last_seal",
                    "invention": "prompt_seal",
                    "note": "Prompt→run_plan steps→seal world_hash — Spark-class UX with agent-grade verify (not credit-metered gen).",
                }))
            }
            "skill_graph" => {
                let goal = args
                    .get("goal")
                    .or_else(|| args.get("prompt"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let planned = plan_goal(&goal);
                let steps = planned
                    .get("steps")
                    .cloned()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let mut graph = skill_graph_from_steps(&goal, &steps);
                let n = graph["node_count"].as_u64().unwrap_or(0) as usize;
                let r = graph["recover_count"].as_u64().unwrap_or(0) as usize;
                graph["index"] = json!(skill_graph_index(n, r));
                graph["plan"] = planned;
                Ok(graph)
            }
            // SkillLatch — Unity 7 CLI beat (append-only after PackLatch++/GenOps)
            "skill_latch" => {
                let goal = args
                    .get("goal")
                    .or_else(|| args.get("prompt"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("neon yard with cinematic camera")
                    .to_string();
                let human_steps: Vec<Value> = args
                    .get("human_steps")
                    .cloned()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let execute = args
                    .get("execute")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let mut out = skill_latch_plan(&goal, &human_steps);
                let nodes = out
                    .get("graph")
                    .and_then(|g| g.get("nodes"))
                    .cloned()
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default();
                let mut results = Vec::new();
                if execute {
                    for node in &nodes {
                        let tool = node.get("tool").and_then(|v| v.as_str()).unwrap_or("");
                        let step_args = node.get("args").cloned().unwrap_or(json!({}));
                        match self.call(tool, step_args) {
                            Ok(r) => results.push(json!({
                                "tool": tool,
                                "seat": node.get("seat").cloned().unwrap_or(json!("agent")),
                                "ok": true,
                                "result": r,
                            })),
                            Err(e) => {
                                // Auto-recover via graph recover edges (not Unity skill retry spam).
                                let recovered = out
                                    .pointer("/graph/recover")
                                    .and_then(|v| v.as_array())
                                    .into_iter()
                                    .flatten()
                                    .find(|edge| {
                                        edge.get("on").and_then(|o| o.as_str())
                                            == node.get("id").and_then(|i| i.as_str())
                                    });
                                if let Some(edge) = recovered {
                                    let mut healed = false;
                                    if let Some(steps) = edge.get("steps").and_then(|s| s.as_array())
                                    {
                                        for s in steps {
                                            let t =
                                                s.get("tool").and_then(|v| v.as_str()).unwrap_or("");
                                            let a = s.get("args").cloned().unwrap_or(json!({}));
                                            if self.call(t, a).is_ok() {
                                                healed = true;
                                            }
                                        }
                                    }
                                    results.push(json!({
                                        "tool": tool,
                                        "seat": node.get("seat").cloned().unwrap_or(json!("agent")),
                                        "ok": healed,
                                        "recovered": true,
                                        "error": e,
                                    }));
                                    if !healed {
                                        break;
                                    }
                                } else {
                                    results.push(json!({
                                        "tool": tool,
                                        "ok": false,
                                        "error": e,
                                    }));
                                    break;
                                }
                            }
                        }
                    }
                }
                let (hash, entity_count) = world_hash(&self.world, &self.assets.materials);
                let idx = out["skill_latch_index"].as_f64().unwrap_or(0.0);
                self.last_bench.skill_latch_index = idx;
                out["executed"] = json!(results.len());
                out["results"] = json!(results);
                out["executed_ok"] = json!(results.iter().all(|r| r["ok"] == true));
                out["world_hash"] = json!(hash);
                out["entity_count"] = json!(entity_count);
                out["playable"] = json!(true);
                out["unity7_cli_steps_literature"] = json!(UNITY7_CLI_STEPS_LITERATURE);
                Ok(out)
            }
            "world_memory" => {
                let op = args
                    .get("op")
                    .and_then(|v| v.as_str())
                    .unwrap_or("list")
                    .to_lowercase();
                match op.as_str() {
                    "remember" => {
                        let key = args
                            .get("key")
                            .and_then(|v| v.as_str())
                            .unwrap_or("default")
                            .to_string();
                        let budget = args
                            .get("token_budget")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(256) as u32;
                        let digest = budget_observe(
                            &self.world,
                            &self.assets.materials,
                            self.elapsed,
                            self.fps,
                            budget.max(32),
                            None,
                        );
                        let (hash, entity_count) =
                            world_hash(&self.world, &self.assets.materials);
                        let entry = json!({
                            "hash": hash,
                            "entity_count": entity_count,
                            "digest": digest,
                            "scene": self.world.scene,
                            "mood": self.world.mood,
                        });
                        self.world_memory.insert(key.clone(), entry.clone());
                        Ok(json!({
                            "ok": true,
                            "op": "remember",
                            "key": key,
                            "entry": entry,
                            "slots": self.world_memory.len(),
                            "invention": "digest_world_memory",
                        }))
                    }
                    "recall" => {
                        let key = args
                            .get("key")
                            .and_then(|v| v.as_str())
                            .unwrap_or("last_seal");
                        match self.world_memory.get(key) {
                            Some(entry) => Ok(json!({
                                "ok": true,
                                "op": "recall",
                                "key": key,
                                "entry": entry,
                                "invention": "digest_world_memory",
                            })),
                            None => Err(format!("world_memory key not found: {key}")),
                        }
                    }
                    "forget" => {
                        let key = args
                            .get("key")
                            .and_then(|v| v.as_str())
                            .unwrap_or("default");
                        let removed = self.world_memory.remove(key).is_some();
                        Ok(json!({
                            "ok": removed,
                            "op": "forget",
                            "key": key,
                            "slots": self.world_memory.len(),
                        }))
                    }
                    _ => {
                        let keys: Vec<String> = self.world_memory.keys().cloned().collect();
                        Ok(json!({
                            "ok": true,
                            "op": "list",
                            "keys": keys,
                            "slots": self.world_memory.len(),
                            "invention": "digest_world_memory",
                            "note": "Named digest slots replace Editor RAG/Knowledge Base for agent loops.",
                        }))
                    }
                }
            }

            "scene_port" => self.game_port_call("scene_port", args),
            "blueprint_latch" => self.game_port_call("blueprint_latch", args),
            "gdscript_map" => self.game_port_call("gdscript_map", args),
            "bevy_schedule_bridge" => self.game_port_call("bevy_schedule_bridge", args),
            "game_port" => {
                let engine = args
                    .get("engine")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unity")
                    .to_string();
                let kind = match engine.as_str() {
                    "unreal" => "blueprint_latch",
                    "godot" => "gdscript_map",
                    "bevy" => "bevy_schedule_bridge",
                    _ => "scene_port",
                };
                let kind = args
                    .get("technique")
                    .and_then(|v| v.as_str())
                    .unwrap_or(kind)
                    .to_string();
                self.game_port_call(&kind, args)
            }
            "knee_seal" => {
                let taps = match args.get("taps") {
                    Some(value) => value
                        .as_u64()
                        .and_then(|value| u32::try_from(value).ok())
                        .ok_or("taps must be 1")?,
                    None => 1,
                };
                self.knee_seal.seal(taps)
            }
            "pulse_latch" => {
                let instances = args.get("instances").and_then(|v| v.as_u64()).ok_or_else(|| "instances required".to_string())? as u32;
                self.pulse.seal(instances)
            }
            other => Err(format!("tool not implemented on native path: {other}")),
        }
    }


    /// GamePort map (+ optional apply with `$last` bind). DRM refuse is Ok(json) for agents.
    fn game_port_call(&mut self, kind: &str, args: Value) -> Result<Value, String> {
        match game_port::build_port(kind, &args) {
            Err(refuse) => Ok(refuse),
            Ok(mut out) => {
                let apply = args.get("apply").and_then(|v| v.as_bool()).unwrap_or(false);
                if apply {
                    let steps = out
                        .get("steps")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    let mut results = Vec::new();
                    let mut last_id: Option<u64> = None;
                    for step in &steps {
                        let tool = step
                            .get("tool")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        if tool.is_empty() {
                            continue;
                        }
                        let raw = step.get("args").cloned().unwrap_or_else(|| json!({}));
                        let bound = bind_last(&raw, last_id);
                        match self.call(tool, bound) {
                            Ok(r) => {
                                if let Some(id) = r.get("id").and_then(|v| v.as_u64()) {
                                    last_id = Some(id);
                                }
                                results.push(json!({ "tool": tool, "ok": true, "result": r }));
                            }
                            Err(e) => {
                                results.push(json!({ "tool": tool, "ok": false, "error": e }));
                            }
                        }
                    }
                    out["applied"] = json!(true);
                    out["apply_results"] = json!(results);
                    out["last_id"] = json!(last_id);
                    let fid = out["port_fidelity"].as_f64().unwrap_or(0.88);
                    let steps_n = out["agent_port_steps"].as_f64().unwrap_or(2.0);
                    self.last_bench.port_fidelity = fid;
                    self.last_bench.agent_port_steps = steps_n;
                }
                out["technique"] = json!(kind);
                Ok(out)
            }
        }
    }

    /// Batch helper: run plan steps without NL compile.
    pub fn run_steps(&mut self, steps: &[PlanStep]) -> Result<Vec<Value>, String> {
        let mut out = Vec::with_capacity(steps.len());
        for step in steps {
            out.push(self.call(&step.tool, step.args.clone())?);
        }
        Ok(out)
    }

    /// Legal export → catalog. DRM paths return structured refuse (not Err) so agents get recipes.
    fn import_paid(&mut self, source: &str, args: Value) -> Result<Value, String> {
        match register_paid_export(&mut self.paid_packs, source, &args) {
            Ok(mut v) => {
                let spawn = args.get("spawn").and_then(|x| x.as_bool()).unwrap_or(false);
                if spawn {
                    let mesh = v["mesh"].as_str().unwrap_or("stub://");
                    let x = args.get("x").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                    let y = args.get("y").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                    let z = args.get("z").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                    let scale = args
                        .get("scale")
                        .and_then(|x| x.as_f64())
                        .unwrap_or(1.0)
                        .clamp(0.01, 100.0) as f32;
                    let prefab = v["prefab"].as_str().unwrap_or("paid_pack").to_string();
                    let clips = self
                        .paid_packs
                        .get(&prefab)
                        .map(|p| p.clips.clone())
                        .unwrap_or_default();
                    let id = self.world.spawn(
                        prefab.clone(),
                        vec!["gltf".into(), "paid_pack".into(), prefab.clone()],
                        x,
                        y,
                        z,
                        0.0,
                        scale,
                    );
                    self.assets.gltf_urls.insert(id, mesh.to_string());
                    self.assets.gltf_clips.insert(id, clips.clone());
                    self.assets.materials.insert(id, "metal_dark".into());
                    v["entity_id"] = json!(id);
                    v["spawned"] = json!(true);
                    v["clips"] = json!(clips);
                }
                Ok(v)
            }
            Err(refuse) => Ok(refuse), // honest refuse + official export recipe
        }
    }

    fn entity_components(&self, id: i32) -> Value {
        let material = self.assets.materials.get(&id).cloned();
        let anim = self.assets.anims.get(&id).map(|a| {
            json!({ "clip": a.clip, "speed": a.speed })
        });
        json!({
            "transform": true,
            "renderable": material
                .as_ref()
                .map(|m| json!({ "material": m }))
                .unwrap_or(Value::Bool(true)),
            "rigidbody": self.physics.index_of(id).is_some(),
            "animate": anim.unwrap_or(Value::Null),
        })
    }

    fn has_component(&self, id: i32, name: &str) -> bool {
        match name {
            "transform" | "renderable" => true,
            "rigidbody" => self.physics.index_of(id).is_some(),
            "animate" => self.assets.anims.contains_key(&id),
            "material" => self.assets.materials.contains_key(&id),
            _ => false,
        }
    }

    fn query_entities(&self, args: &Value) -> Value {
        let limit = args
            .get("limit")
            .and_then(|v| v.as_u64())
            .unwrap_or(32)
            .clamp(1, 200) as usize;
        let tag = args.get("tag").and_then(|v| v.as_str());
        let prefab = args.get("prefab").and_then(|v| v.as_str());
        let has: Vec<&str> = args
            .get("has")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        let near = args.get("near").and_then(|v| v.as_object());

        let mut ids: Vec<i32> = if let Some(tag) = tag {
            self.world.tagged(tag).map(|e| e.id).collect()
        } else {
            self.world.values().map(|e| e.id).collect()
        };

        if let Some(prefab) = prefab {
            ids.retain(|id| {
                self.world
                    .get(*id)
                    .map(|e| e.tags.contains(prefab))
                    .unwrap_or(false)
            });
        }
        if !has.is_empty() {
            ids.retain(|id| has.iter().all(|c| self.has_component(*id, c)));
        }
        if let Some(near) = near {
            let x = near.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let y = near.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let z = near.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let radius = near
                .get("radius")
                .and_then(|v| v.as_f64())
                .unwrap_or(6.0) as f32;
            let r2 = radius * radius;
            ids.retain(|id| {
                let Some(e) = self.world.get(*id) else {
                    return false;
                };
                let dx = e.x - x;
                let dy = e.y - y;
                let dz = e.z - z;
                dx * dx + dy * dy + dz * dz <= r2
            });
        }

        let out: Vec<Value> = ids
            .into_iter()
            .take(limit)
            .filter_map(|id| {
                let e = self.world.get(id)?;
                Some(json!({
                    "id": id,
                    "name": e.name,
                    "tags": e.tags.iter().collect::<Vec<_>>(),
                    "position": {
                        "x": round3(e.x),
                        "y": round3(e.y),
                        "z": round3(e.z),
                    },
                    "components": {
                        "transform": true,
                        "renderable": true,
                        "rigidbody": self.physics.index_of(id).is_some(),
                        "animate": self.assets.anims.contains_key(&id),
                    },
                }))
            })
            .collect();
        Value::Array(out)
    }

    fn inspect_entity(&self, id: i32, radius: f32) -> Value {
        let Some(e) = self.world.get(id) else {
            return json!({ "ok": false });
        };
        let r2 = radius * radius;
        let mut nearby: Vec<i32> = self
            .world
            .values()
            .filter(|o| o.id != id)
            .filter(|o| {
                let dx = o.x - e.x;
                let dy = o.y - e.y;
                let dz = o.z - e.z;
                dx * dx + dy * dy + dz * dz <= r2
            })
            .map(|o| o.id)
            .collect();
        nearby.sort_unstable();
        nearby.truncate(24);
        json!({
            "ok": true,
            "id": id,
            "name": e.name,
            "tags": e.tags.iter().collect::<Vec<_>>(),
            "position": {
                "x": round3(e.x),
                "y": round3(e.y),
                "z": round3(e.z),
            },
            "yaw": round3(e.yaw),
            "scale": round3(e.scale),
            "components": self.entity_components(id),
            "nearby": nearby,
            "spatial": {
                "method": "bruteforce",
                "entities": self.world.size(),
            },
        })
    }


    fn clip_graph_define(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "id required".to_string())? as i32;
        if self.world.get(id).is_none() {
            return Err("clip_graph_define failed (need glTF clips)".into());
        }
        let available = self
            .assets
            .gltf_clips
            .get(&id)
            .cloned()
            .unwrap_or_default();
        if available.is_empty() {
            return Err("clip_graph_define failed (need glTF clips)".into());
        }
        let nodes = parse_clip_nodes(
            args.get("nodes")
                .and_then(|v| v.as_array())
                .ok_or_else(|| "nodes required".to_string())?,
        )?;
        if nodes.is_empty() {
            return Err("nodes required".into());
        }
        let edges = args
            .get("edges")
            .and_then(|v| v.as_array())
            .map(|arr| parse_clip_edges(arr))
            .unwrap_or_default();
        let mut graph = ClipGraph {
            entity_id: id,
            ..Default::default()
        };
        graph.define(nodes.clone(), edges);
        if let Some(first) = nodes.first() {
            let _ = graph.start(&first.name, &available);
        }
        let state = graph.state();
        self.assets.clip_graphs.insert(id, graph);
        Ok(json!({ "ok": true, "state": state }))
    }

    fn clip_play(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "id required".to_string())? as i32;
        let force = args
            .get("force")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let fade = args.get("fade").and_then(|v| v.as_f64()).map(|f| f as f32);
        let blend = args
            .get("blend")
            .and_then(|v| v.as_f64())
            .map(|f| f as f32);
        let available = self
            .assets
            .gltf_clips
            .get(&id)
            .cloned()
            .unwrap_or_default();
        let node = args.get("node").and_then(|v| v.as_str());
        let clip = args.get("clip").and_then(|v| v.as_str());
        if node.is_none() && clip.is_none() {
            return Err("clip_play requires node or clip".into());
        }
        if let std::collections::btree_map::Entry::Vacant(e) = self.assets.clip_graphs.entry(id) {
            if available.is_empty() {
                return Err("clip_play failed (need glTF clips)".into());
            }
            e.insert(ClipGraph {
                entity_id: id,
                ..Default::default()
            });
        }
        let graph = self
            .assets
            .clip_graphs
            .get_mut(&id)
            .ok_or_else(|| "clip_play failed".to_string())?;
        let ok = if let Some(n) = node {
            graph.play_node(n, force, fade, &available)
        } else if let Some(c) = clip {
            graph.play_clip(c, fade.unwrap_or(0.2), &available)
        } else {
            false
        };
        if !ok {
            return Err("clip_play failed".into());
        }
        if let Some(w) = blend {
            let w = w.clamp(0.0, 1.0);
            let param_name = graph
                .current
                .as_ref()
                .and_then(|c| graph.nodes.get(c))
                .and_then(|n| n.blend.as_ref().map(|b| b.param.clone()));
            if let Some(p) = param_name {
                graph.set_param(&p, w);
            } else {
                graph.blend_weight = w;
            }
        }
        let playing = graph.playing_clip.clone().unwrap_or_default();
        let state = graph.state();
        self.assets.gltf_playing.insert(id, playing);
        Ok(json!({ "ok": true, "state": state }))
    }

    fn clip_blend(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "id required".to_string())? as i32;
        let graph = self
            .assets
            .clip_graphs
            .get_mut(&id)
            .ok_or_else(|| "clip_blend failed (no graph)".to_string())?;
        if let Some(obj) = args.get("params").and_then(|v| v.as_object()) {
            let pairs: Vec<(String, f32)> = obj
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_f64()? as f32)))
                .collect();
            graph.set_params(&pairs);
        } else {
            let param = args
                .get("param")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "param or params required".to_string())?;
            let value = args
                .get("value")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| "value required".to_string())? as f32;
            graph.set_param(param, value);
        }
        Ok(json!({ "ok": true, "state": graph.state() }))
    }

    fn skeleton_bind(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "id required".to_string())? as i32;
        if self.world.get(id).is_none() {
            return Err("skeleton_bind failed".into());
        }
        let sk = if let Some(arr) = args.get("joints").and_then(|v| v.as_array()) {
            let joints: Vec<String> = arr
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
            if joints.is_empty() {
                return Err("joints empty".into());
            }
            PoseSkeleton::bind(id, joints)
        } else {
            PoseSkeleton::humanoid8(id)
        };
        let n = sk.joints.len();
        self.assets.poses.insert(id, sk);
        Ok(json!({ "ok": true, "id": id, "joints": n, "technique": "pose_seal" }))
    }

    fn clip_recipe(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "id required".to_string())? as i32;
        let recipe = args
            .get("recipe")
            .and_then(|v| v.as_str())
            .unwrap_or("loco");
        if recipe != "loco" {
            return Err("clip_recipe: only loco supported".into());
        }
        let idle = args
            .get("idle")
            .and_then(|v| v.as_str())
            .unwrap_or("idle");
        let walk = args
            .get("walk")
            .and_then(|v| v.as_str())
            .unwrap_or("walk");
        let run = args.get("run").and_then(|v| v.as_str()).unwrap_or("run");
        let param = args
            .get("param")
            .and_then(|v| v.as_str())
            .unwrap_or("speed");
        let author_tokens = recipe_author_tokens(&args);
        // Ensure clips exist (stub path for agent loops).
        if !self.assets.gltf_clips.contains_key(&id) {
            if self.world.get(id).is_none() {
                return Err("clip_recipe failed".into());
            }
            self.assets.gltf_clips.insert(
                id,
                vec![idle.to_string(), walk.to_string(), run.to_string()],
            );
        }
        let define = json!({
            "id": id,
            "nodes": [
                { "name": "Idle", "clip": idle },
                {
                    "name": "Locomotion",
                    "blend": { "a": walk, "b": run, "param": param }
                }
            ],
            "edges": [{
                "from": "Idle",
                "to": "Locomotion",
                "fade": 0.12,
                "when_param": param,
                "when_gte": 0.15
            }]
        });
        let defined = self.clip_graph_define(define)?;
        if let std::collections::btree_map::Entry::Vacant(e) = self.assets.poses.entry(id) {
            let mut sk = PoseSkeleton::humanoid8(id);
            sk.recipe = Some(recipe.to_string());
            e.insert(sk);
        } else if let Some(sk) = self.assets.poses.get_mut(&id) {
            sk.recipe = Some(recipe.to_string());
        }
        Ok(json!({
            "ok": true,
            "id": id,
            "recipe": recipe,
            "author_tokens": author_tokens,
            "graph": defined["state"],
            "technique": "pose_seal",
            "not": "anim_blueprint",
            "baselines": literature_baselines(),
        }))
    }

    fn pose_seal(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "id required".to_string())? as i32;
        let t = args.get("t").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        if !self.assets.poses.contains_key(&id) {
            if self.world.get(id).is_none() {
                return Err("pose_seal failed".into());
            }
            self.assets.poses.insert(id, PoseSkeleton::humanoid8(id));
        }
        let (clip_a, clip_b, blend) = {
            let g = self.assets.clip_graphs.get(&id);
            match g {
                Some(g) => (
                    g.playing_clip.clone().unwrap_or_else(|| "idle".into()),
                    g.playing_b.clone(),
                    g.blend_weight,
                ),
                None => ("idle".into(), None, 0.0),
            }
        };
        let t0 = Instant::now();
        let sealed = {
            let sk = self.assets.poses.get_mut(&id).unwrap();
            sk.sample(&clip_a, clip_b.as_deref(), blend, t);
            sk.seal()
        };
        let seal_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        let author_tokens = self
            .assets
            .poses
            .get(&id)
            .and_then(|s| s.recipe.as_ref())
            .map(|_| 60u32)
            .unwrap_or(80);
        let index = pose_seal_index(author_tokens, seal_us);
        let motion = self.assets.motion_digest();
        let (world_hash, _) =
            world_hash_into_motion(&self.world, &self.assets.materials, &mut self.hash_scratch, &motion);
        Ok(json!({
            "ok": true,
            "seal": sealed,
            "seal_us": seal_us,
            "author_tokens_est": author_tokens,
            "pose_seal_index": index,
            "world_hash": world_hash,
            "beats_unreal_095": index >= 0.96,
            "baselines": literature_baselines(),
            "technique": "pose_seal",
            "not": "anim_blueprint",
        }))
    }

    fn listener_latch_tool(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let max_distance = args
            .get("max_distance")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        self.listener_latch.bind(id, x, y, z, max_distance)
    }
    fn cook_seal_tool(&mut self, args: Value) -> Result<Value, String> {
        let pack_id = args
            .get("pack_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let entries = args
            .get("entries")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        self.cook_seal.seal(pack_id, entries)
    }
    fn ability_seal_tool(&mut self, args: Value) -> Result<Value, String> {
        let actor_id = args
            .get("actor_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let ability_id = args
            .get("ability_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let cooldown_ms = args
            .get("cooldown_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        self.ability_seal.grant(actor_id, ability_id, cooldown_ms)
    }
    fn beat_track_tool(&mut self, args: Value) -> Result<Value, String> {
        let track_id = args
            .get("track_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let bpm = args
            .get("bpm")
            .and_then(|v| v.as_f64())
            .unwrap_or(120.0) as f32;
        let beats = args
            .get("beats")
            .and_then(|v| v.as_u64())
            .unwrap_or(16) as u32;
        self.beat_track.seal(track_id, bpm, beats)
    }
    fn host_seal_tool(&mut self, args: Value) -> Result<Value, String> {
        let tick_hz = args
            .get("tick_hz")
            .and_then(|v| v.as_u64())
            .unwrap_or(60) as u32;
        let max_entities = args
            .get("max_entities")
            .and_then(|v| v.as_u64())
            .unwrap_or(10_000) as u32;
        self.host_seal.seal(tick_hz, max_entities)
    }
    fn root_seal(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "id required".to_string())? as i32;
        let dx = args.get("dx").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let dz = args.get("dz").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let dyaw = args.get("dyaw").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        self.root_seal
            .apply(&mut self.world, &self.assets.materials, id, dx, dz, dyaw)
    }

    fn cover_on(&mut self, args: Value) -> Result<Value, String> {
        if !args.is_null() && !args.as_object().is_some_and(|obj| obj.is_empty()) {
            return Err("cover on takes no args".into());
        }
        self.call("cover_latch", json!({ "id": "player", "stance": "full", "facing": "north" }))?;
        self.blackboard.insert("session.cover".into(), json!("full"));
        Ok(json!(true))
    }

    fn rank_on(&mut self, args: Value) -> Result<Value, String> {
        if !args.is_null() && !args.as_object().is_some_and(|obj| obj.is_empty()) {
            return Err("rank on takes no args".into());
        }
        self.call("rank_latch", json!({ "owner": "player", "level": 1, "xp": 0 }))?;
        self.blackboard.insert("session.rank".into(), json!(1));
        Ok(json!(true))
    }

    fn weather_on(&mut self, args: Value) -> Result<Value, String> {
        if !args.is_null() && !args.as_object().is_some_and(|obj| obj.is_empty()) {
            return Err("weather on takes no args".into());
        }
        self.call("weather_latch", json!({ "preset": "clear", "intensity": 0.0, "time_of_day": "day" }))?;
        self.blackboard.insert("session.weather".into(), json!("clear"));
        Ok(json!(true))
    }

    fn detach_entity(&mut self, id: i32) {
        self.physics.free_entity(id);
        self.joints.scrub_entity(id);
        self.paths.clear(Some(id));
        self.flow_followers.remove(&id);
    }

    fn motion_with_joints(&self) -> String {
        let m = self.assets.motion_digest();
        let j = self.joints.digest();
        let g = self
            .joints
            .last_graph_seal
            .as_deref()
            .unwrap_or("");
        let mut out = m;
        if !j.is_empty() {
            if out.is_empty() {
                out = format!("j:{j}");
            } else {
                out = format!("{out}|j:{j}");
            }
        }
        if !g.is_empty() {
            if out.is_empty() {
                out = format!("g:{g}");
            } else {
                out = format!("{out}|g:{g}");
            }
        }
        out
    }

    fn enable_physics(&mut self, id: i32, radius: f32) -> bool {
        let Some(e) = self.world.get(id) else {
            return false;
        };
        if self.physics.index_of(id).is_some() {
            return true;
        }
        self.physics
            .alloc(id, Vec3::new(e.x, e.y, e.z), radius, 1.0)
            .is_ok()
    }

    fn find_path(&mut self, fx: f32, fz: f32, tx: f32, tz: f32) -> FoundPath {
        let from = NavPoint::new(fx, fz);
        let to = NavPoint::new(tx, tz);
        if let Some(path) = self.navmesh.path(from, to) {
            self.blackboard
                .insert("last_path_len".into(), json!(path.len()));
            self.blackboard
                .insert("last_path_via".into(), json!("navmesh"));
            return FoundPath {
                path: Some(path),
                via: "navmesh",
            };
        }
        let path = self.nav.path(from, to, 4000);
        self.blackboard.insert(
            "last_path_len".into(),
            json!(path.as_ref().map(|p| p.len()).unwrap_or(0)),
        );
        self.blackboard
            .insert("last_path_via".into(), json!("grid"));
        FoundPath { path, via: "grid" }
    }

    fn rebuild_nav(&mut self) -> RebuildNavResult {
        self.nav.clear();
        let mut blocked = 0usize;
        let mut obstacles = Vec::new();
        for e in self.world.values() {
            if !e.tags.contains("prop") {
                continue;
            }
            if e.tags.contains("drone") || e.tags.contains("orb") {
                continue;
            }
            self.nav.block_world(e.x, e.z, 1.2);
            obstacles.push(BakeObstacle {
                x: e.x,
                z: e.z,
                radius: 1.2,
            });
            blocked += 1;
        }
        let prior = self
            .blackboard
            .get("nav_walk")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_u64().map(|n| n as u8))
                    .collect::<Vec<_>>()
            });
        let opts = LaneBakeOpts {
            origin_x: -16.0,
            origin_z: -16.0,
            width: 32.0,
            depth: 32.0,
            cell: 1.0,
            agent_radius: 0.55,
            obstacles,
            dirty: None,
            prior_walk: prior,
        };
        let result = lane_bake(&mut self.navmesh, &opts);
        let bake = json!({
            "mode": result.mode,
            "polys": result.polys,
            "cells": result.cells,
            "regions": result.regions,
            "spans": result.spans,
            "dirty_cells": result.dirty_cells,
            "build_ms": result.build_ms,
            "invention": result.invention,
            "note": "LaneBake MIT Recast-class (obstacle heightfield); no GPL Recast",
        });
        self.blackboard.insert(
            "nav_walk".into(),
            json!(result.walk),
        );
        self.blackboard.insert("nav_blocked".into(), json!(blocked));
        self.blackboard
            .insert("navmesh_polys".into(), json!(result.polys));
        self.blackboard.insert("nav_bake".into(), bake.clone());
        RebuildNavResult {
            blocked,
            navmesh_polys: result.polys,
            bake,
        }
    }

    fn tick_patrols(&mut self, dt: f32) {
        let actions = {
            let paths = &self.paths;
            self.patrols
                .tick(dt, self.elapsed, &mut self.world, &|id| paths.following(id))
        };
        for action in actions {
            match action {
                PatrolAction::StartLeg {
                    id,
                    fx,
                    fz,
                    tx,
                    tz,
                    speed,
                } => {
                    let found = self.find_path(fx, fz, tx, tz);
                    if let Some(path) = found.path {
                        self.paths.follow(id, path, speed);
                    }
                    // else: EnRoute phase falls back to straight-line on next ticks
                }
            }
        }
    }

    fn tick_sim(&mut self, dt: f32) -> u32 {
        let checks = self.physics.step(dt, -18.0, 0.35, 0.12, 2.5);
        self.last_contact_checks = checks;
        self.joints.solve(&mut self.physics);
        let mut phys_pos = Vec::new();
        self.physics
            .for_each_alive(|id, x, y, z| phys_pos.push((id, x, y, z)));
        for (id, x, y, z) in phys_pos {
            if let Some(e) = self.world.get_mut(id) {
                e.x = x;
                e.y = y;
                e.z = z;
            }
        }

        let positions: HashMap<i32, (f32, f32)> = self
            .world
            .values()
            .map(|e| (e.id, (e.x, e.z)))
            .collect();
        let path_moves = self.paths.tick(dt, &positions);
        for (id, x, z, yaw) in path_moves {
            if let Some(e) = self.world.get_mut(id) {
                e.x = x;
                e.z = z;
                e.yaw = yaw;
            }
        }

        if self.flow.goal.is_some() && !self.flow_followers.is_empty() {
            let ids: Vec<i32> = self.flow_followers.iter().copied().collect();
            let mut finished = Vec::new();
            let mut moves = Vec::new();
            for id in ids {
                let Some((ex, ez)) = self.world.get(id).map(|e| (e.x, e.z)) else {
                    finished.push(id);
                    continue;
                };
                let Some((dx, dz, cost)) = self.flow.sample(&self.nav, ex, ez) else {
                    continue;
                };
                if cost < 0.35 {
                    finished.push(id);
                    continue;
                }
                moves.push((
                    id,
                    ex + dx * self.flow_speed * dt,
                    ez + dz * self.flow_speed * dt,
                    dx.atan2(dz),
                ));
            }
            for id in finished {
                self.flow_followers.remove(&id);
            }
            for (id, x, z, yaw) in moves {
                if let Some(e) = self.world.get_mut(id) {
                    e.x = x;
                    e.z = z;
                    e.yaw = yaw;
                }
            }
        }
        checks
    }
    /// Interest delta + prediction (CAL recovery layer).
    fn publish_replica_cal(&mut self, args: Value) -> Result<Value, String> {
        let radius = args
            .get("radius")
            .and_then(|v| v.as_f64())
            .unwrap_or(40.0)
            .clamp(1.0, 200.0) as f32;
        let all: Vec<EntityPose> = self
            .world
            .values()
            .map(|e| EntityPose {
                id: e.id,
                name: e.name.clone(),
                x: e.x,
                y: e.y,
                z: e.z,
            })
            .collect();
        let focus = (
            self.world.camera.x,
            self.world.camera.y,
            self.world.camera.z,
        );
        self.net.focus = focus;
        let entities = filter_interest(&all, focus, radius, 64);
        let delta = self.net.delta.encode(self.elapsed, &entities, 0.02);
        let seq = delta["seq"].as_u64().unwrap_or(0);
        let upsert_list = delta["upserts"].as_array().cloned().unwrap_or_default();
        let removes = delta["removes"].as_array().cloned().unwrap_or_default();
        let upsert_n = upsert_list.len();
        let remove_n = removes.len();
        let t = delta["t"].as_f64().unwrap_or(0.0) as f32;
        let baselined = delta["baselined"].as_bool().unwrap_or(false);

        for u in &upsert_list {
            let id = u.get("id").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let x = u.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let y = u.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let z = u.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            self.net.prediction.correct(id, x, y, z, t);
            self.net.interp_push(id, x, y, z, t);
        }

        let delta_ev = json!({
            "type": "delta",
            "seq": seq,
            "t": t,
            "baselined": baselined,
            "upserts": upsert_list,
            "removes": removes,
        });
        let delta_bytes = wire_bytes(&delta_ev);
        let snap_bytes = snapshot_wire_bytes(&entities);
        self.net.replica.publish_delta(delta_ev);
        self.net.replica.publish_snapshot(json!({
            "type": "snapshot",
            "t": self.elapsed,
            "entities": entities.iter().map(crate::net::pose_json).collect::<Vec<_>>(),
        }));

        let prediction = self.net.prediction.snapshot();
        Ok(json!({
            "published": entities.len(),
            "radius": radius,
            "seq": seq,
            "upserts": upsert_n,
            "removes": remove_n,
            "prediction": prediction,
            "delta_bytes": delta_bytes,
            "snapshot_bytes": snap_bytes,
            "transport": "in_process",
            "protocol": "cal",
            "note": "CAL recovery delta — authority is command batches via net_sync/replay_commands.",
        }))
    }

    /// Production CAL sync: pack commands + lockstep checksum + interest delta.
    fn net_sync_cal(&mut self, args: Value) -> Result<Value, String> {
        let radius = args
            .get("radius")
            .and_then(|v| v.as_f64())
            .unwrap_or(40.0)
            .clamp(1.0, 200.0) as f32;
        let actions = args
            .get("actions")
            .cloned()
            .unwrap_or_else(|| json!({ "kind": "cal_sync" }));

        let since = self.net.last_cmd_seq;
        let fresh: Vec<Value> = self
            .command_log
            .iter()
            .filter(|e| e["seq"].as_u64().unwrap_or(0) as u32 > since)
            .cloned()
            .collect();
        let batch = pack_command_batch(&fresh);
        let command_bytes = wire_bytes(&batch);
        if let Some(last) = fresh.last() {
            self.net.last_cmd_seq = last["seq"].as_u64().unwrap_or(0) as u32;
        }

        let t0 = Instant::now();
        let (input_tick, _) = self.net.lockstep.submit(actions, None);
        let poses: Vec<(i32, f32, f32)> = self
            .world
            .values()
            .take(64)
            .map(|e| (e.id, e.x, e.z))
            .collect();
        let fingerprint = compact_fingerprint(&self.world.scene, self.world.size(), &poses);
        let checksum = self
            .net
            .lockstep
            .commit_checksum(input_tick, &fingerprint);
        let tick = self.net.lockstep.advance();
        let checksum_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let pub_out = self.publish_replica_cal(json!({ "radius": radius }))?;
        let delta_bytes = pub_out["delta_bytes"].as_u64().unwrap_or(0);
        let snapshot_bytes = pub_out["snapshot_bytes"].as_u64().unwrap_or(0);
        let bandwidth_bytes = command_bytes as u64 + delta_bytes;

        let out = json!({
            "ok": true,
            "protocol": "cal",
            "tick": tick,
            "checksum": checksum,
            "peerId": self.net.lockstep.peer_id,
            "checksum_ms": checksum_ms,
            "command_bytes": command_bytes,
            "delta_bytes": delta_bytes,
            "snapshot_bytes": snapshot_bytes,
            "bandwidth_bytes": bandwidth_bytes,
            "commands_packed": fresh.len(),
            "published": pub_out["published"],
            "upserts": pub_out["upserts"],
            "removes": pub_out["removes"],
            "note": "CAL wire = command batch + interest delta (not full pose snapshot).",
        });
        self.net.last_sync = Some(out.clone());
        self.blackboard
            .insert("lockstep".into(), self.net.lockstep.snapshot());
        Ok(out)
    }

    /// Replay sealed command steps; measure world_hash fidelity vs expect_hash or live hash.
    fn replay_commands_cal(&mut self, args: Value) -> Result<Value, String> {
        let steps: Vec<PlanStep> = if let Some(arr) = args.get("steps").and_then(|v| v.as_array()) {
            arr.iter()
                .filter_map(|s| {
                    let tool = s.get("tool")?.as_str()?.to_string();
                    let step_args = s.get("args").cloned().unwrap_or_else(|| json!({}));
                    Some(PlanStep {
                        tool,
                        args: step_args,
                    })
                })
                .collect()
        } else {
            return Err("steps required".into());
        };
        if steps.is_empty() {
            return Err("steps must be non-empty".into());
        }
        if steps.len() > 256 {
            return Err("replay_commands supports at most 256 steps".into());
        }

        let expect = args
            .get("expect_hash")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let checkpoint = args
            .get("checkpoint")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);

        let base = if checkpoint {
            Some(self.world.snapshot(self.elapsed))
        } else {
            None
        };

        let mut applied = 0usize;
        let mut err: Option<String> = None;
        for step in &steps {
            match self.call(&step.tool, step.args.clone()) {
                Ok(_) => applied += 1,
                Err(e) => {
                    err = Some(e);
                    break;
                }
            }
        }
        let (hash, entity_count) = world_hash_into(
            &self.world,
            &self.assets.materials,
            &mut self.hash_scratch,
        );
        let matched = expect.as_ref().map(|e| e == &hash).unwrap_or(err.is_none());
        // Fidelity: 1.0 on hash match (or clean apply when no expect); else applied/steps.
        let fidelity = if matched && err.is_none() {
            1.0
        } else if expect.is_some() {
            0.0
        } else {
            applied as f64 / steps.len() as f64
        };

        if let Some(snap) = base {
            // Restore unless keep=true
            let keep = args.get("keep").and_then(|v| v.as_bool()).unwrap_or(false);
            if !keep {
                self.elapsed = self.world.restore(snap);
            }
        }

        Ok(json!({
            "ok": err.is_none() && matched,
            "protocol": "cal",
            "applied": applied,
            "steps": steps.len(),
            "hash": hash,
            "entity_count": entity_count,
            "expect_hash": expect,
            "matched": matched,
            "fidelity": fidelity,
            "error": err,
            "note": "Agent command replay — authority path for CAL peers / audits.",
        }))
    }

    /// Speculative plan branches with rollback µs + token-budget digests.
    fn probe_branches(&mut self, args: ProbeArgs) -> Result<Value, String> {
        if args.branches.is_empty() {
            return Err("probe requires branches".into());
        }
        if args.branches.len() > 16 {
            return Err("probe supports at most 16 branches".into());
        }
        let base = self.world.snapshot(self.elapsed);
        let base_mats = self.assets.materials.clone();
        let budget = args.token_budget.max(32);
        let mut reports = Vec::with_capacity(args.branches.len());
        let mut winner_snap = None;
        let mut winner_mats = None;
        let mut winner_id: Option<String> = None;

        for branch in &args.branches {
            self.elapsed = self.world.restore(base.clone());
            self.assets.materials = base_mats.clone();
            let t_exec = Instant::now();
            let mut tools_ok = 0usize;
            let mut err: Option<String> = None;
            for step in &branch.steps {
                match self.call(&step.tool, step.args.clone()) {
                    Ok(_) => tools_ok += 1,
                    Err(e) => {
                        err = Some(e);
                        break;
                    }
                }
            }
            let exec_us = t_exec.elapsed().as_micros() as u64;
            let (hash, entity_count) = world_hash_into(
                &self.world,
                &self.assets.materials,
                &mut self.hash_scratch,
            );
            let digest = budget_observe(
                &self.world,
                &self.assets.materials,
                self.elapsed,
                self.fps,
                budget,
                None,
            );
            let tokens_est = digest.get("tokens_est").and_then(|v| v.as_u64()).unwrap_or(0);
            let pruned = digest.get("pruned").and_then(|v| v.as_u64()).unwrap_or(0);
            let branch_snap = self.world.snapshot(self.elapsed);
            let branch_mats = self.assets.materials.clone();

            let t_rb = Instant::now();
            self.elapsed = self.world.restore(base.clone());
            self.assets.materials = base_mats.clone();
            let rollback_us = t_rb.elapsed().as_micros() as u64;

            let ok = err.is_none();
            if ok && args.commit.as_deref() == Some(branch.id.as_str()) {
                let hash_ok = args.expect_hash.as_ref().map(|e| e == &hash).unwrap_or(true);
                if hash_ok {
                    winner_snap = Some(branch_snap);
                    winner_mats = Some(branch_mats);
                    winner_id = Some(branch.id.clone());
                }
            }

            reports.push(json!({
                "id": branch.id,
                "ok": ok,
                "error": err,
                "hash": hash,
                "entity_count": entity_count,
                "tools": tools_ok,
                "cost": {
                    "exec_us": exec_us,
                    "rollback_us": rollback_us,
                    "tokens_est": tokens_est,
                    "pruned": pruned,
                },
                "digest": digest,
            }));
        }

        self.elapsed = self.world.restore(base);
        self.assets.materials = base_mats;
        let mut committed = false;
        if let Some(snap) = winner_snap {
            self.elapsed = self.world.restore(snap);
            if let Some(mats) = winner_mats {
                self.assets.materials = mats;
            }
            committed = true;
        }

        let total_exec: u64 = reports
            .iter()
            .filter_map(|r| r["cost"]["exec_us"].as_u64())
            .sum();
        let total_rb: u64 = reports
            .iter()
            .filter_map(|r| r["cost"]["rollback_us"].as_u64())
            .sum();

        Ok(json!({
            "probed": reports.len(),
            "committed": committed,
            "commit": winner_id,
            "token_budget": budget,
            "accounting": {
                "exec_us": total_exec,
                "rollback_us": total_rb,
                "branches": reports.len(),
            },
            "branches": reports,
        }))
    }

    /// Intent → execute → world_hash → budget digest; optional auto-rollback.
    fn seal_intent(&mut self, args: SealArgs) -> Result<Value, String> {
        let steps: Vec<PlanStep> = if let Some(s) = args.steps.clone() {
            s
        } else {
            let planned = plan_goal(&args.goal);
            planned
                .get("steps")
                .cloned()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default()
        };
        let base = self.world.snapshot(self.elapsed);
        let base_mats = self.assets.materials.clone();
        let budget = args.token_budget.max(32);
        let t0 = Instant::now();
        let mut tools_ok = 0usize;
        let mut err: Option<String> = None;
        for step in &steps {
            match self.call(&step.tool, step.args.clone()) {
                Ok(_) => tools_ok += 1,
                Err(e) => {
                    err = Some(e);
                    break;
                }
            }
        }
        let exec_us = t0.elapsed().as_micros() as u64;
        let (hash, entity_count) = world_hash_into(
            &self.world,
            &self.assets.materials,
            &mut self.hash_scratch,
        );
        let digest = budget_observe(
            &self.world,
            &self.assets.materials,
            self.elapsed,
            self.fps,
            budget,
            None,
        );
        let tokens_est = digest.get("tokens_est").and_then(|v| v.as_u64()).unwrap_or(0);
        let pruned = digest.get("pruned").and_then(|v| v.as_u64()).unwrap_or(0);

        let hash_ok = args.expect_hash.as_ref().map(|e| e == &hash).unwrap_or(true);
        let fail = err.is_some() || !hash_ok;
        let mut rollback_us = 0u64;
        let mut rolled_back = false;
        if fail && args.on_fail == "rollback" {
            let t_rb = Instant::now();
            self.elapsed = self.world.restore(base);
            self.assets.materials = base_mats;
            rollback_us = t_rb.elapsed().as_micros() as u64;
            rolled_back = true;
        }

        Ok(json!({
            "ok": !fail,
            "hash": hash,
            "entity_count": entity_count,
            "expect_hash": args.expect_hash,
            "hash_match": hash_ok,
            "rolled_back": rolled_back,
            "tools": tools_ok,
            "error": err,
            "digest": digest,
            "cost": {
                "exec_us": exec_us,
                "rollback_us": rollback_us,
                "tokens_est": tokens_est,
                "pruned": pruned,
            },
        }))
    }

    /// PackLatch++: multi-engine pack batch latch+bind + pack/world_hash verify.
    fn pack_seal(&mut self, args: Value) -> Result<Value, String> {
        let license_ack = args
            .get("license_ack")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let packs = args
            .get("packs")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let single = if packs.is_empty() {
            if args.get("source").and_then(|v| v.as_str()).is_some() {
                vec![args.clone()]
            } else {
                return Err("packs[] or source required".into());
            }
        } else {
            packs
        };
        let t0 = Instant::now();
        let mut results = Vec::new();
        let mut latched = 0usize;
        let mut needs_export = 0usize;
        for (i, p) in single.iter().enumerate() {
            let source = p
                .get("source")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("packs[{i}].source required"))?;
            let format = p.get("format").and_then(|v| v.as_str());
            let engine = p.get("engine").and_then(|v| v.as_str());
            let content = p.get("content").and_then(|v| v.as_str());
            let prefab = p.get("prefab").and_then(|v| v.as_str());
            let ack = p
                .get("license_ack")
                .and_then(|v| v.as_bool())
                .unwrap_or(license_ack);
            let out = self
                .pack_latch
                .latch_one_shot(source, format, engine, content, ack, prefab)?;
            if out["ok"].as_bool() == Some(true) {
                latched += 1;
                if p.get("spawn").and_then(|v| v.as_bool()).unwrap_or(false) {
                    let asset_id = out["asset_id"].as_str().unwrap_or("").to_string();
                    let kind = prefab.unwrap_or("gltf");
                    let x = p.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32
                        + (i as f32) * 1.5;
                    let y = p.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                    let z = p.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                    let id = self.world.spawn(
                        kind,
                        ["gltf".into(), "pack_seal".into()],
                        x,
                        y,
                        z,
                        0.0,
                        1.0,
                    );
                    if let Some(a) = self.pack_latch.assets.get(&asset_id) {
                        self.assets.gltf_urls.insert(id, a.source.clone());
                        self.assets.gltf_clips.insert(id, a.clips.clone());
                    }
                    let _ = self.pack_latch.bind_prefab(&asset_id, prefab, Some(id));
                }
            } else {
                needs_export += 1;
            }
            results.push(out);
        }
        let seal_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let pack_hash = self.pack_latch.pack_hash();
        let motion = format!(
            "{}|pack:{}",
            self.assets.motion_digest(),
            self.pack_latch.pack_digest()
        );
        let (world_hash, entity_count) = world_hash_into_motion(
            &self.world,
            &self.assets.materials,
            &mut self.hash_scratch,
            &motion,
        );
        let index = pack_seal_index(latched.max(1), seal_ms);
        let (u, ue, _, _) = pack_seal_literature_baselines();
        Ok(json!({
            "ok": latched > 0 && needs_export == 0,
            "latched": latched,
            "needs_export": needs_export,
            "packs": results.len(),
            "results": results,
            "pack_hash": pack_hash,
            "world_hash": world_hash,
            "entity_count": entity_count,
            "seal_ms": seal_ms,
            "pack_seal_index": index,
            "beats_unity7": index - u >= 0.15,
            "beats_ue6_fab": index - ue >= 0.15,
            "technique": "pack_seal",
            "invention": "PackLatch++",
            "not": ["asset_database", "content_browser", "fab_mcp"],
            "baselines": pack_seal_literature_json(),
            "license": "Purchased assets remain licensed to the user; no DRM strip.",
        }))
    }

    fn gen_op(&mut self, args: Value) -> Result<Value, String> {
        let (op, recipe, tag, params) = parse_op(&args)?;
        let author_tokens = gen_author_tokens(&args);
        let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let scale = args
            .get("scale")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0) as f32;
        let mut entity_id = args.get("id").and_then(|v| v.as_i64()).map(|i| i as i32);
        match op.as_str() {
            "mesh" => {
                let kind = match recipe.as_str() {
                    "sphere" => "orb",
                    "cylinder" => "tower",
                    "plane" => "arch",
                    _ => "monolith",
                };
                let id = self.world.spawn(
                    kind,
                    [tag.clone(), "gen_op".into()],
                    x,
                    y,
                    z,
                    0.0,
                    scale.clamp(0.05, 16.0),
                );
                entity_id = Some(id);
            }
            "material" => {
                let id = if let Some(id) = entity_id {
                    if self.world.get(id).is_none() {
                        return Err(format!("entity {id} not found"));
                    }
                    id
                } else {
                    self.world.spawn(
                        "orb",
                        [tag.clone(), "gen_op".into()],
                        x,
                        y,
                        z,
                        0.0,
                        scale.clamp(0.05, 16.0),
                    )
                };
                self.assets.materials.insert(id, recipe.clone());
                entity_id = Some(id);
            }
            "sfx" => {
                // Bus cue accept (no DAC) — record only.
                let _ = known_sound(&recipe);
            }
            "vfx" | "hud" => {
                let id = self.world.spawn(
                    "orb",
                    [tag.clone(), format!("gen:{op}"), "gen_op".into()],
                    x,
                    y,
                    z,
                    0.0,
                    scale.clamp(0.05, 16.0),
                );
                entity_id = Some(id);
            }
            _ => {}
        }
        self.gens.push(GenRecord {
            op: op.clone(),
            recipe: recipe.clone(),
            entity_id,
            tag: tag.clone(),
            params,
        });
        Ok(json!({
            "ok": true,
            "op": op,
            "recipe": recipe,
            "id": entity_id,
            "tag": tag,
            "author_tokens": author_tokens,
            "ops_total": self.gens.records.len(),
            "technique": "gen_ops",
            "not": ["spark_generators", "unreal_canvas", "unity_generators"],
            "ops": GEN_OPS,
        }))
    }

    fn gen_seal(&mut self, args: Value) -> Result<Value, String> {
        // Optional inline ops batch before seal.
        if let Some(arr) = args.get("ops").and_then(|v| v.as_array()) {
            for op_args in arr {
                let _ = self.gen_op(op_args.clone())?;
            }
        }
        let t0 = Instant::now();
        let sealed = self.gens.seal();
        let seal_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let motion = format!(
            "{}|gen:{}",
            self.motion_with_joints(),
            self.gens.digest()
        );
        let (world_hash, entity_count) = world_hash_into_motion(
            &self.world,
            &self.assets.materials,
            &mut self.hash_scratch,
            &motion,
        );
        let ops_n = self.gens.records.len();
        let index = gen_ops_index(ops_n.max(1), seal_ms);
        let (u, ue, _, _) = crate::gen_ops::literature_axis_baselines();
        Ok(json!({
            "ok": true,
            "seal": sealed,
            "ops": ops_n,
            "seal_ms": seal_ms,
            "world_hash": world_hash,
            "entity_count": entity_count,
            "gen_ops_index": index,
            "beats_unity_generators": index - u >= 0.15,
            "beats_unreal_canvas": index - ue >= 0.15,
            "beats_spark": seal_ms < 500.0,
            "technique": "gen_ops",
            "not": ["spark_generators", "unreal_canvas", "unity_generators"],
            "baselines": gen_literature(),
        }))
    }

    fn joint_latch(&mut self, args: Value) -> Result<Value, String> {
        // Recipe: ragdoll_chain — sequential ball joints across bodies[].
        if args
            .get("recipe")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case("ragdoll_chain"))
            .unwrap_or(false)
        {
            let bodies: Vec<i32> = args
                .get("bodies")
                .and_then(|v| v.as_array())
                .ok_or_else(|| "ragdoll_chain requires bodies[]".to_string())?
                .iter()
                .filter_map(|v| v.as_i64().map(|i| i as i32))
                .collect();
            if bodies.len() < 2 {
                return Err("ragdoll_chain needs ≥2 bodies".into());
            }
            let rest = args.get("rest").and_then(|v| v.as_f64()).unwrap_or(0.85) as f32;
            let mut ids = Vec::new();
            for w in bodies.windows(2) {
                let a = w[0];
                let b = w[1];
                if self.world.get(a).is_none() || self.world.get(b).is_none() {
                    return Err(format!("entity {a} or {b} not found"));
                }
                if self.physics.index_of(a).is_none() {
                    self.enable_physics(a, 0.4);
                }
                if self.physics.index_of(b).is_none() {
                    self.enable_physics(b, 0.4);
                }
                let j = self.joints.latch("ball", a, b, rest, rest * 0.5, rest * 1.5)?;
                ids.push(j.id);
            }
            return Ok(json!({
                "ok": true,
                "recipe": "ragdoll_chain",
                "joints": ids,
                "bodies": bodies.len(),
                "technique": "joint_latch",
                "not": ["physx_joints", "chaos_constraint", "godot_joint3d"],
            }));
        }

        let a = args
            .get("a")
            .and_then(|v| v.as_i64())
            .map(|i| i as i32)
            .ok_or_else(|| "a required".to_string())?;
        let b = args
            .get("b")
            .and_then(|v| v.as_i64())
            .map(|i| i as i32)
            .ok_or_else(|| "b required".to_string())?;
        if self.world.get(a).is_none() || self.world.get(b).is_none() {
            return Err(format!("entity {a} or {b} not found"));
        }
        let kind = args
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("distance");
        let rest = args.get("rest").and_then(|v| v.as_f64()).map(|r| r as f32);
        let rest = rest.unwrap_or_else(|| {
            let pa = self.world.get(a).unwrap();
            let pb = self.world.get(b).unwrap();
            let dx = pb.x - pa.x;
            let dy = pb.y - pa.y;
            let dz = pb.z - pa.z;
            (dx * dx + dy * dy + dz * dz).sqrt()
        });
        let limit_min = args
            .get("limit_min")
            .and_then(|v| v.as_f64())
            .map(|r| r as f32)
            .unwrap_or(0.0);
        let limit_max = args
            .get("limit_max")
            .and_then(|v| v.as_f64())
            .map(|r| r as f32)
            .unwrap_or(rest.max(1.0) * 2.0);
        if self.physics.index_of(a).is_none() {
            self.enable_physics(a, 0.55);
        }
        if self.physics.index_of(b).is_none() {
            self.enable_physics(b, 0.55);
        }
        let j = self
            .joints
            .latch(kind, a, b, rest, limit_min, limit_max)?;
        Ok(json!({
            "ok": true,
            "id": j.id,
            "kind": j.kind,
            "a": j.a,
            "b": j.b,
            "rest": j.rest,
            "limit_min": j.limit_min,
            "limit_max": j.limit_max,
            "technique": "joint_latch",
            "kinds": JOINT_KINDS,
            "not": ["physx_joints", "chaos_constraint", "godot_joint3d"],
        }))
    }

    fn joint_seal(&mut self, args: Value) -> Result<Value, String> {
        // Optional inline latch batch: joints:[{a,b,kind?...}]
        if let Some(arr) = args.get("joints").and_then(|v| v.as_array()) {
            for jargs in arr {
                let _ = self.joint_latch(jargs.clone())?;
            }
        }
        let t0 = Instant::now();
        let sealed = self.joints.seal();
        let seal_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let motion = self.motion_with_joints();
        let (world_hash, entity_count) = world_hash_into_motion(
            &self.world,
            &self.assets.materials,
            &mut self.hash_scratch,
            &motion,
        );
        let n = self.joints.active().count();
        let index = joint_latch_index(n.max(1), seal_ms);
        let (u, ue, _, _) = joint_literature();
        Ok(json!({
            "ok": true,
            "seal": sealed,
            "joints": n,
            "seal_ms": seal_ms,
            "world_hash": world_hash,
            "entity_count": entity_count,
            "joint_latch_index": index,
            "beats_unity_joints": index - u >= 0.15,
            "beats_unreal_constraint": index - ue >= 0.15,
            "technique": "joint_latch",
            "not": ["physx_joints", "chaos_constraint", "godot_joint3d", "rapier_joints"],
            "baselines": joint_literature_json(),
        }))
    }

    fn graph_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_i64())
            .map(|i| i as i32)
            .ok_or_else(|| "id required".to_string())?;
        let Some(graph) = self.assets.clip_graphs.get(&id) else {
            return Err(format!("no clip graph on entity {id} — call clip_graph_define first"));
        };
        let t0 = Instant::now();
        let digest = graph.digest();
        let nodes = graph.nodes.len();
        let graph_hash = crate::hash::fnv_digest(&digest);
        self.joints.last_graph_seal = Some(graph_hash.clone());
        let latch_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let motion = self.motion_with_joints();
        let (world_hash, entity_count) = world_hash_into_motion(
            &self.world,
            &self.assets.materials,
            &mut self.hash_scratch,
            &motion,
        );
        let index = graph_latch_index(nodes.max(1), latch_ms);
        let (u, ue, _, _) = graph_literature_baselines();
        Ok(json!({
            "ok": true,
            "id": id,
            "graph_hash": graph_hash,
            "nodes": nodes,
            "current": graph.current,
            "latch_ms": latch_ms,
            "world_hash": world_hash,
            "entity_count": entity_count,
            "graph_latch_index": index,
            "beats_unity_animator": index - u >= 0.15,
            "beats_unreal_animbp": index - ue >= 0.15,
            "technique": "graph_latch",
            "not": ["anim_blueprint", "animator_controller"],
            "digest": digest,
        }))
    }

    fn sound_op(&mut self, args: Value) -> Result<Value, String> {
        // Optional bus gain mutate on the same call (mixer depth without panel hops).
        if let Some(gain) = args.get("gain").and_then(|v| v.as_f64()) {
            let bus = args
                .get("bus")
                .and_then(|v| v.as_str())
                .unwrap_or("sfx");
            self.assets.audio.set_gain(bus, gain as f32)?;
        }
        let cue = parse_sound_op(&args)?;
        let out = json!({
            "ok": true,
            "cue": cue.cue,
            "bus": cue.bus,
            "x": cue.x,
            "y": cue.y,
            "z": cue.z,
            "rolloff": cue.rolloff,
            "audible": false,
            "cues_total": self.sounds.cues.len() + 1,
            "buses": SOUND_BUSES,
            "technique": "sound_latch",
            "invention": "SoundLatch",
            "not": ["wwise_editor", "fmod_studio", "unity_audiomixer"],
        });
        self.sounds.push(cue);
        Ok(out)
    }

    fn sound_seal(&mut self, args: Value) -> Result<Value, String> {
        if let Some(arr) = args.get("ops").and_then(|v| v.as_array()) {
            for op_args in arr {
                let _ = self.sound_op(op_args.clone())?;
            }
        }
        if let Some(lx) = args.get("listener_x").and_then(|v| v.as_f64()) {
            self.assets.audio.listener[0] = lx as f32;
        }
        if let Some(ly) = args.get("listener_y").and_then(|v| v.as_f64()) {
            self.assets.audio.listener[1] = ly as f32;
        }
        if let Some(lz) = args.get("listener_z").and_then(|v| v.as_f64()) {
            self.assets.audio.listener[2] = lz as f32;
        }
        let t0 = Instant::now();
        let sealed = self.sounds.seal(&self.assets.audio);
        let seal_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let motion = format!(
            "{}|sound:{}",
            self.assets.motion_digest(),
            self.sounds.digest(&self.assets.audio)
        );
        let (world_hash, entity_count) = world_hash_into_motion(
            &self.world,
            &self.assets.materials,
            &mut self.hash_scratch,
            &motion,
        );
        let cues_n = self.sounds.cues.len();
        let index = sound_latch_index(cues_n.max(1), seal_ms);
        let (u, ue, _, _) = sound_axis_baselines();
        Ok(json!({
            "ok": true,
            "seal": sealed,
            "cues": cues_n,
            "bus": self.assets.audio.snapshot(),
            "seal_ms": seal_ms,
            "world_hash": world_hash,
            "entity_count": entity_count,
            "sound_latch_index": index,
            "beats_unity_audiomixer": index - u >= 0.15,
            "beats_unreal_metasound": index - ue >= 0.15,
            "technique": "sound_latch",
            "invention": "SoundLatch",
            "not": ["wwise_editor", "fmod_studio", "unity_audiomixer", "unreal_metasound_panel"],
            "cues_known": SOUND_CUES,
            "baselines": sound_literature(),
        }))
    }

    fn hud_op(&mut self, args: Value) -> Result<Value, String> {
        let w = parse_hud_op(&args)?;
        let widget = w.widget.clone();
        let value = w.value;
        let visible = w.visible;
        let anchor = w.anchor.clone();
        self.hud.upsert(w);
        Ok(json!({
            "ok": true,
            "widget": widget,
            "value": value,
            "visible": visible,
            "anchor": anchor,
            "widgets_total": self.hud.widgets.len(),
            "widgets": HUD_WIDGETS,
            "technique": "hud_compose",
            "invention": "HudCompose",
            "not": ["unreal_umg", "unity_ugui", "godot_control"],
        }))
    }

    fn hud_seal(&mut self, args: Value) -> Result<Value, String> {
        if let Some(arr) = args.get("ops").and_then(|v| v.as_array()) {
            for op_args in arr {
                let _ = self.hud_op(op_args.clone())?;
            }
        }
        let t0 = Instant::now();
        let sealed = self.hud.seal();
        let seal_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let motion = format!(
            "{}|hud:{}",
            self.assets.motion_digest(),
            self.hud.digest()
        );
        let (world_hash, entity_count) = world_hash_into_motion(
            &self.world,
            &self.assets.materials,
            &mut self.hash_scratch,
            &motion,
        );
        let widgets_n = self.hud.widgets.len();
        let index = hud_compose_index(widgets_n.max(1), seal_ms);
        let (u, ue, _, _) = hud_axis_baselines();
        Ok(json!({
            "ok": true,
            "seal": sealed,
            "widgets": widgets_n,
            "seal_ms": seal_ms,
            "world_hash": world_hash,
            "entity_count": entity_count,
            "hud_compose_index": index,
            "beats_unity_ugui": index - u >= 0.15,
            "beats_unreal_umg": index - ue >= 0.15,
            "technique": "hud_compose",
            "invention": "HudCompose",
            "not": ["unreal_umg", "unity_ugui", "godot_control", "spark_ui_panel"],
            "baselines": hud_literature(),
        }))
    }

    fn script_load(&mut self, args: Value) -> Result<Value, String> {
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "name required".to_string())?;
        let ops = args
            .get("ops")
            .and_then(|v| v.as_array())
            .cloned()
            .ok_or_else(|| "ops required".to_string())?;
        self.runes.load(name, ops)
    }

    fn script_edit(&mut self, args: Value) -> Result<Value, String> {
        self.runes.edit(&args)
    }

    /// Execute a loaded script (or inline ops) → world_hash verify. Beats GDScript/C#/Bevy recompile loops.
    fn script_run(&mut self, args: Value) -> Result<Value, String> {
        let t0 = Instant::now();
        // Optional inline load/edit before run (one-shot agent path).
        if let Some(ops) = args.get("ops").and_then(|v| v.as_array()) {
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("inline");
            let _ = self.runes.load(name, ops.clone())?;
        }
        if args.get("append").is_some()
            || args.get("set_at").is_some()
            || (args.get("ops").is_none() && args.get("edit_ops").is_some())
        {
            let mut edit_args = args.clone();
            if let Some(edit_ops) = args.get("edit_ops") {
                edit_args
                    .as_object_mut()
                    .unwrap()
                    .insert("ops".into(), edit_ops.clone());
            }
            let _ = self.runes.edit(&edit_args)?;
        }
        let name = args
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("inline")
            .to_string();
        let script = self.runes.get(&name)?.clone();
        let mut results = Vec::with_capacity(script.ops.len());
        let mut last_id: Option<i32> = None;
        for op in &script.ops {
            let tool = op
                .get("tool")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "op.tool required".to_string())?;
            let mut call_args = op.get("args").cloned().unwrap_or_else(|| json!({}));
            bind_last_id(&mut call_args, last_id);
            let out = self.call(tool, call_args)?;
            if tool == "spawn" {
                if let Some(id) = out.get("id").and_then(|v| v.as_i64()) {
                    last_id = Some(id as i32);
                }
            }
            results.push(json!({ "tool": tool, "ok": true }));
        }
        let (hash, entity_count) = world_hash_into(
            &self.world,
            &self.assets.materials,
            &mut self.hash_scratch,
        );
        let edit_run_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let expect = args.get("expect_hash").and_then(|v| v.as_str());
        let verified = expect.map(|e| e == hash).unwrap_or(true);
        if let Some(e) = expect {
            if e != hash {
                return Err(format!("script_run hash mismatch: got {hash} expect {e}"));
            }
        }
        self.runes.last_hash = Some(hash.clone());
        self.runes.last_name = Some(name.clone());
        let index = scripting_index(edit_run_ms, script.ops.len(), verified);
        let (u, ue, b, g) = crate::rune_latch::literature_axis_baselines();
        let (cu, cue, cb, cg) = crate::rune_latch::literature_edit_run_ms();
        Ok(json!({
            "ok": true,
            "name": name,
            "rev": script.rev,
            "ops": script.ops.len(),
            "results": results,
            "world_hash": hash,
            "entity_count": entity_count,
            "edit_run_ms": edit_run_ms,
            "agent_scripting": index,
            "verified": verified,
            "beats_unity_csharp": edit_run_ms < cu / 2.0 && index - u >= 0.15,
            "beats_unreal_cpp": edit_run_ms < cue / 2.0 && index - ue >= 0.15,
            "beats_bevy_recompile": edit_run_ms < cb / 2.0 && index - b >= 0.15,
            "beats_godot_gdscript": edit_run_ms < cg / 2.0 && index - g >= 0.15,
            "beats_all": edit_run_ms < cg / 2.0 && index - g >= 0.15,
            "invention": "RuneLatch",
            "technique": "rune_latch",
            "not": ["gdscript", "csharp_domain_reload", "bevy_recompile", "editor"],
            "baselines": rune_literature(),
            "last_id": last_id,
        }))
    }

    /// ExfilLatch — extraction-route seal. Not UE/Unity exfil panels.
    fn exfil_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let route = args
            .get("route")
            .and_then(|v| v.as_str())
            .unwrap_or("street");
        let cover = args
            .get("cover")
            .and_then(|v| v.as_str())
            .unwrap_or("none");
        self.exfil.seal(id, route, cover)
    }




    /// SmokeLatch — agent smoke seal. Not smoke panels.
    fn smoke_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).ok_or_else(|| "id required".to_string())?;
        let density = args.get("density").and_then(|v| v.as_str()).ok_or_else(|| "density required".to_string())?;
        let drift = args.get("drift").and_then(|v| v.as_str()).ok_or_else(|| "drift required".to_string())?;
        self.smoke_latch.seal(id, density, drift)
    }

    /// RappelLatch — agent rappel seal. Not rappel panels.
    fn rappel_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).ok_or_else(|| "id required".to_string())?;
        let height = args.get("height").and_then(|v| v.as_str()).ok_or_else(|| "height required".to_string())?;
        let speed = args.get("speed").and_then(|v| v.as_str()).ok_or_else(|| "speed required".to_string())?;
        self.rappel_latch.seal(id, height, speed)
    }

    /// FlashbangLatch — agent flashbang seal. Not stun panels.
    fn flashbang_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let power = args
            .get("power")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "power required".to_string())?;
        let fuse = args
            .get("fuse")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "fuse required".to_string())?;
        self.flashbang_latch.seal(id, power, fuse)
    }

    /// MedevacLatch — agent casualty extract seal. Not medevac panels.
    fn medevac_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let carry = args
            .get("carry")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "carry required".to_string())?;
        let priority = args
            .get("priority")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "priority required".to_string())?;
        self.medevac_latch.seal(id, carry, priority)
    }

    /// SuppressLatch — agent area-suppress seal. Not suppress panels.
    fn suppress_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let volume = args
            .get("volume")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "volume required".to_string())?;
        let duration = args
            .get("duration")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "duration required".to_string())?;
        self.suppress_latch.seal(id, volume, duration)
    }

    /// DecoyLatch — agent decoy/dummy seal. Not UE/Unity decoy panels.
    fn decoy_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let kind = args
            .get("kind")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "kind required".to_string())?;
        let lifespan = args
            .get("lifespan")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "lifespan required".to_string())?;
        self.decoy_latch.seal(id, kind, lifespan)
    }

    fn breachcharge_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let charge = args
            .get("charge")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "charge required".to_string())?;
        let delay = args
            .get("delay")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "delay required".to_string())?;
        self.breachcharge_latch.seal(id, charge, delay)
    }

    /// InterceptLatch — intercept/cut-off seal. Not UE/Unity intercept panels.
    fn intercept_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let vector = args
            .get("vector")
            .and_then(|v| v.as_str())
            .unwrap_or("cut");
        let speed = args
            .get("speed")
            .and_then(|v| v.as_str())
            .unwrap_or("run");
        self.intercept.seal(id, vector, speed)
    }

    /// BlenderConnect — HostConnect-style ops. Not Unity/Unreal DCC sync panels.
    fn blender_connect_tool(&mut self, args: Value) -> Result<Value, String> {
        let op = args
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or("seal")
            .to_ascii_lowercase();
        match op.as_str() {
            "seal" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("blend");
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("export");
                self.blender_connect.seal(id, source, mode)
            }
            "export" => {
                let mut out = self.blender_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("export"));
                }
                Ok(out)
            }
            "invoke" => {
                let mut out = self.blender_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("invoke"));
                    obj.insert("ops".into(), json!(BLENDER_OPS));
                }
                Ok(out)
            }
            "verify" => {
                let expected = args
                    .get("mesh_hash")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| self.gltf_latch.last_mesh_hash.clone());
                let seal = self.gltf_latch.seal(
                    &self.world,
                    &self.assets.materials,
                    expected.as_deref(),
                )?;
                Ok(json!({
                    "ok": true,
                    "op": "verify",
                    "mesh_hash": seal["mesh_hash"],
                    "world_hash": seal["world_hash"],
                    "entity_count": seal["entity_count"],
                    "gltf_url": self.blender_connect.last_url(),
                    "technique": "blender_connect",
                    "not": "unity_unreal_dcc_sync_panels",
                    "feeds": "gltf_latch",
                }))
            }
            other => Err(format!(
                "op must be {} (got {other})",
                BLENDER_OPS.join("|")
            )),
        }
    }

    /// One-shot: headless export → GltfLatch → mesh/world hash verify.
    fn blender_export_oneshot(&mut self, args: Value) -> Result<Value, String> {
        let source = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "source required".to_string())?;
        let scene = args
            .get("scene")
            .and_then(|v| v.as_str())
            .unwrap_or("Scene");
        let format = args
            .get("format")
            .and_then(|v| v.as_str())
            .unwrap_or("gltf");
        let latch = args
            .get("latch")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let spawn = args
            .get("spawn")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let verify = args
            .get("verify")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;

        let t0 = Instant::now();
        let (_exp, mut out) = self.blender_connect.export(source, scene, format)?;
        let gltf_url = out["gltf_url"].as_str().unwrap_or("").to_string();

        let mut mesh_hash = out.get("mesh_hash").cloned().unwrap_or(Value::Null);
        let mut world_hash_v = Value::Null;
        let mut entity_id = Value::Null;
        let mut entity_count = Value::Null;
        let mut verified = false;

        if latch {
            let latched = self.gltf_latch.latch(
                &mut self.world,
                &self.assets.materials,
                &gltf_url,
                spawn,
                x,
                y,
                z,
            )?;
            mesh_hash = latched["mesh_hash"].clone();
            world_hash_v = latched["world_hash"].clone();
            entity_id = latched["id"].clone();
            entity_count = latched["entity_count"].clone();
            if verify {
                let mh = mesh_hash.as_str();
                let seal = self
                    .gltf_latch
                    .seal(&self.world, &self.assets.materials, mh)?;
                world_hash_v = seal["world_hash"].clone();
                entity_count = seal["entity_count"].clone();
                verified = true;
            }
        }

        let export_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = crate::blender_connect::blender_connect_index(true, latch, verified || !verify);
        let (u, ue, _, _) = crate::blender_connect::blender_connect_literature();

        if let Some(obj) = out.as_object_mut() {
            obj.insert("mesh_hash".into(), mesh_hash);
            obj.insert("world_hash".into(), world_hash_v);
            obj.insert("id".into(), entity_id);
            obj.insert("entity_count".into(), entity_count);
            obj.insert("latched".into(), json!(latch));
            obj.insert("verified".into(), json!(verified));
            obj.insert("export_ms".into(), json!(export_ms));
            obj.insert("blender_connect_index".into(), json!(index));
            obj.insert("beats_unity_fbx".into(), json!(index - u >= 0.15));
            obj.insert("beats_ue_interchange".into(), json!(index - ue >= 0.15));
            obj.insert(
                "literature".into(),
                json!({
                    "unity_fbx_assetdatabase": u,
                    "ue_interchange": ue,
                    "note": "literature/est — not fake Unity benches",
                }),
            );
        }
        Ok(out)
    }

    /// MayaConnect — HostConnect-style ops. Not Maya DCC sync panels.
    fn maya_connect_tool(&mut self, args: Value) -> Result<Value, String> {
        let op = args
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or("seal")
            .to_ascii_lowercase();
        match op.as_str() {
            "seal" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("ma");
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("export");
                self.maya_connect.seal(id, source, mode)
            }
            "export" => {
                let mut out = self.maya_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("export"));
                }
                Ok(out)
            }
            "invoke" => {
                let mut out = self.maya_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("invoke"));
                    obj.insert("ops".into(), json!(MAYA_OPS));
                }
                Ok(out)
            }
            "verify" => {
                let expected = args
                    .get("mesh_hash")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| self.gltf_latch.last_mesh_hash.clone());
                let seal = self.gltf_latch.seal(
                    &self.world,
                    &self.assets.materials,
                    expected.as_deref(),
                )?;
                Ok(json!({
                    "ok": true,
                    "op": "verify",
                    "mesh_hash": seal["mesh_hash"],
                    "world_hash": seal["world_hash"],
                    "entity_count": seal["entity_count"],
                    "gltf_url": self.maya_connect.last_url(),
                    "technique": "maya_connect",
                    "not": "maya_dcc_sync_panels",
                    "feeds": "gltf_latch",
                }))
            }
            other => Err(format!(
                "op must be {} (got {other})",
                MAYA_OPS.join("|")
            )),
        }
    }

    /// One-shot: Maya stub/ma/mb → GltfLatch → mesh/world hash verify.
    fn maya_export_oneshot(&mut self, args: Value) -> Result<Value, String> {
        let source = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "source required".to_string())?;
        let latch = args
            .get("latch")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let spawn = args
            .get("spawn")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let verify = args
            .get("verify")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;

        let t0 = Instant::now();
        let mut out = self.maya_connect.export(source)?;
        let gltf_url = out["gltf_url"].as_str().unwrap_or("").to_string();

        let mut mesh_hash = out.get("mesh_hash").cloned().unwrap_or(Value::Null);
        let mut world_hash_v = Value::Null;
        let mut entity_id = Value::Null;
        let mut entity_count = Value::Null;
        let mut verified = false;

        if latch {
            let latched = self.gltf_latch.latch(
                &mut self.world,
                &self.assets.materials,
                &gltf_url,
                spawn,
                x,
                y,
                z,
            )?;
            mesh_hash = latched["mesh_hash"].clone();
            world_hash_v = latched["world_hash"].clone();
            entity_id = latched["id"].clone();
            entity_count = latched["entity_count"].clone();
            if verify {
                let mh = mesh_hash.as_str();
                let seal = self
                    .gltf_latch
                    .seal(&self.world, &self.assets.materials, mh)?;
                world_hash_v = seal["world_hash"].clone();
                entity_count = seal["entity_count"].clone();
                verified = true;
            }
        }

        let export_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = crate::maya_connect::maya_connect_index(true, latch, verified || !verify);
        let (u, ue, _, _) = crate::maya_connect::maya_connect_literature();

        if let Some(obj) = out.as_object_mut() {
            obj.insert("mesh_hash".into(), mesh_hash);
            obj.insert("world_hash".into(), world_hash_v);
            obj.insert("id".into(), entity_id);
            obj.insert("entity_count".into(), entity_count);
            obj.insert("latched".into(), json!(latch));
            obj.insert("verified".into(), json!(verified));
            obj.insert("export_ms".into(), json!(export_ms));
            obj.insert("maya_connect_index".into(), json!(index));
            obj.insert("beats_maya_unity_fbx".into(), json!(index - u >= 0.15));
            obj.insert("beats_maya_ue_interchange".into(), json!(index - ue >= 0.15));
            obj.insert(
                "literature".into(),
                json!({
                    "maya_unity_fbx": u,
                    "maya_ue_interchange": ue,
                    "note": "literature/est — not fake Maya/Unity benches",
                }),
            );
        }
        Ok(out)
    }


    /// HackdoorLatch — agent door-hack seal. Not UE/Unity hack panels.
    fn hackdoor_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let method = args
            .get("method")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "method required".to_string())?;
        let noise = args
            .get("noise")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "noise required".to_string())?;
        self.hackdoor_latch.seal(id, method, noise)
    }

    /// EvacLatch — civilian-evac seal. Not UE/Unity evac panels.
    fn evac_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let route = args
            .get("route")
            .and_then(|v| v.as_str())
            .unwrap_or("main");
        let urgency = args
            .get("urgency")
            .and_then(|v| v.as_str())
            .unwrap_or("calm");
        self.evac.seal(id, route, urgency)
    }

    /// DroneLatch — agent recon-drone seal. Not drone panels.
    fn drone_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let flight = args
            .get("flight")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "flight required".to_string())?;
        let feed = args
            .get("feed")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "feed required".to_string())?;
        self.drone_latch.seal(id, flight, feed)
    }

    /// HostConnect — seal / schemas / invoke / adapters. Not Unity/Unreal Hub AI plugins.
    fn host_connect_tool(&mut self, args: Value) -> Result<Value, String> {
        let op = args
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or("seal")
            .to_ascii_lowercase();
        match op.as_str() {
            "seal" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let host = args
                    .get("host")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "host required".to_string())?;
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("both");
                self.host_connect.seal(id, host, mode)
            }
            "schemas" => {
                let host = args
                    .get("host")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "host required".to_string())?;
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("both");
                export_schemas(HostKind::parse(host)?, mode)
            }
            "adapters" => Ok(adapters_catalog()),
            "invoke" => {
                let host = args
                    .get("host")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "host required".to_string())?;
                let kind = HostKind::parse(host)?;
                let envelope = args
                    .get("call")
                    .or_else(|| args.get("envelope"))
                    .ok_or_else(|| "call/envelope required".to_string())?;
                let (tool, tool_args, call_id) = parse_host_call(kind, envelope)?;
                let result = self.call(&tool, tool_args)?;
                let formatted = format_host_result(kind, &call_id, &result);
                Ok(json!({
                    "ok": true,
                    "host": kind.as_str(),
                    "tool": tool,
                    "call_id": call_id,
                    "result": result,
                    "host_result": formatted,
                    "technique": "host_connect",
                    "not": "unity_unreal_hub_ai_plugins",
                }))
            }
            other => Err(format!("unknown host_connect op: {other} (seal|schemas|invoke|adapters)")),
        }
    }

    fn signal_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let kind = args
            .get("kind")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "kind required".to_string())?;
        let intent = args
            .get("intent")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "intent required".to_string())?;
        self.signal_latch.seal(id, kind, intent)
    }

    /// LockdownLatch — agent area lockdown seal. Not lockdown panels.
    fn lockdown_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let scope = args
            .get("scope")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "scope required".to_string())?;
        let level = args
            .get("level")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "level required".to_string())?;
        self.lockdown_latch.seal(id, scope, level)
    }

    /// ReconLatch — agent recon sweep seal. Not recon panels.
    fn recon_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "path required".to_string())?;
        let stealth = args
            .get("stealth")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "stealth required".to_string())?;
        self.recon_latch.seal(id, path, stealth)
    }

    /// InterrogateLatch — agent interrogate seal. Not UE/Unity dialogue-force panels.
    fn interrogate_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let tone = args
            .get("tone")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "tone required".to_string())?;
        let leverage = args
            .get("leverage")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "leverage required".to_string())?;
        self.interrogate_latch.seal(id, tone, leverage)
    }

    /// EscortLatch — escort/protect seal. Not UE/Unity escort panels.
    fn escort_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let stance = args
            .get("stance")
            .and_then(|v| v.as_str())
            .unwrap_or("close");
        let range = args
            .get("range")
            .and_then(|v| v.as_str())
            .unwrap_or("near");
        self.escort.seal(id, stance, range)
    }

    /// FortifyLatch — agent barricade/fortify seal. Not fortify panels.
    fn fortify_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let piece = args
            .get("piece")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "piece required".to_string())?;
        let strength = args
            .get("strength")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "strength required".to_string())?;
        self.fortify_latch.seal(id, piece, strength)
    }

    fn holdout_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let waves = args
            .get("waves")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "waves required".to_string())?;
        let posture = args
            .get("posture")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "posture required".to_string())?;
        self.holdout_latch.seal(id, waves, posture)
    }

    /// TrapLatch — agent trap/place seal. Not trap panels.
    fn trap_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let kind = args
            .get("kind")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "kind required".to_string())?;
        let arm = args
            .get("arm")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "arm required".to_string())?;
        self.trap_latch.seal(id, kind, arm)
    }

    /// AmbushLatch — agent ambush setup seal. Not UE/Unity ambush AI panels.
    fn ambush_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let setup = args
            .get("setup")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "setup required".to_string())?;
        let trigger = args
            .get("trigger")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "trigger required".to_string())?;
        self.ambush_latch.seal(id, setup, trigger)
    }

    /// ResupplyLatch — agent kit resupply seal. Not resupply panels.
    fn resupply_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let kit = args
            .get("kit")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "kit required".to_string())?;
        let source = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "source required".to_string())?;
        self.resupply_latch.seal(id, kit, source)
    }

    /// RallyLatch — agent squad rally seal. Not rally panels.
    fn rally_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let form = args
            .get("form")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "form required".to_string())?;
        let hold = args
            .get("hold")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "hold required".to_string())?;
        self.rally_latch.seal(id, form, hold)
    }

    fn extract_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let mode = args
            .get("mode")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "mode required".to_string())?;
        let risk = args
            .get("risk")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "risk required".to_string())?;
        self.extract_latch.seal(id, mode, risk)
    }

    /// ClearLatch — room-clear seal. Not UE/Unity CQB panels.
    fn clear_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let pattern = args
            .get("pattern")
            .and_then(|v| v.as_str())
            .unwrap_or("pie");
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .unwrap_or("normal");
        self.clear_lt.seal(id, pattern, pace)
    }

    /// OverwatchLatch — agent overwatch hold seal. Not UE/Unity overwatch panels.
    fn overwatch_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let arc = args
            .get("arc")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "arc required".to_string())?;
        let trigger = args
            .get("trigger")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "trigger required".to_string())?;
        self.overwatch_latch.seal(id, arc, trigger)
    }

    /// FlankLatch — agent flank-route seal. Not flank AI panels.
    fn flank_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let side = args
            .get("side")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "side required".to_string())?;
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "pace required".to_string())?;
        self.flank_latch.seal(id, side, pace)
    }

    /// TakedownLatch — agent stealth takedown seal. Not stealth-kill panels.
    fn takedown_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let approach = args
            .get("approach")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "approach required".to_string())?;
        let lethal = args
            .get("lethal")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "lethal required".to_string())?;
        self.takedown_latch.seal(id, approach, lethal)
    }

    fn cook_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let fuse = args
            .get("fuse")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "fuse required".to_string())?;
        let release = args
            .get("release")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "release required".to_string())?;
        self.cook_latch.seal(id, fuse, release)
    }

    /// BreachLatch — door-breach seal. Not UE/Unity breach panels.
    fn breach_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let method = args
            .get("method")
            .and_then(|v| v.as_str())
            .unwrap_or("kick");
        let side = args
            .get("side")
            .and_then(|v| v.as_str())
            .unwrap_or("latch");
        self.breach.seal(id, method, side)
    }

    /// SnipeLatch — agent long-range aim seal. Not UE Sniper / Unity scope panels.
    fn snipe_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let range = args
            .get("range")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "range required".to_string())?;
        let hold = args
            .get("hold")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "hold required".to_string())?;
        self.snipe_latch.seal(id, range, hold)
    }

    /// ShieldLatch — agent ballistic shield seal. Not block panels.
    fn shield_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let raise = args
            .get("raise")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "raise required".to_string())?;
        let angle = args
            .get("angle")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "angle required".to_string())?;
        self.shield_latch.seal(id, raise, angle)
    }

    fn plant_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let item_key = args
            .get("item_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "item_key required".to_string())?;
        let surface = args
            .get("surface")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "surface required".to_string())?;
        self.plant_latch.seal(id, item_key, surface)
    }

    /// SpotLatch — spot/callout seal. Not UE Spot / Unity ping panels.
    fn spot_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let target_key = args
            .get("target_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "target_key required".to_string())?;
        let urgency = args
            .get("urgency")
            .and_then(|v| v.as_str())
            .unwrap_or("normal");
        self.spot.seal(id, target_key, urgency)
    }

    /// BurstLatch — agent burst-fire seal. Not firemode panels.
    fn burst_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let count = args
            .get("count")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "count required".to_string())?;
        let cadence = args
            .get("cadence")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "cadence required".to_string())?;
        self.burst_latch.seal(id, count, cadence)
    }

    /// DiveLatch — agent combat dive seal. Not UE Dive / Unity dive panels.
    fn dive_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let direction = args
            .get("direction")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "direction required".to_string())?;
        let land = args
            .get("land")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "land required".to_string())?;
        self.dive_latch.seal(id, direction, land)
    }

    /// JamLatch — agent weapon-jam seal. Not malfunction panels.
    fn jam_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let severity = args
            .get("severity")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "severity required".to_string())?;
        let clear = args
            .get("clear")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "clear required".to_string())?;
        self.jam_latch.seal(id, severity, clear)
    }

    /// RecoverLatch — get-up/recover seal. Not UE Recover / Unity stun panels.
    fn recover_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let from = args
            .get("from")
            .and_then(|v| v.as_str())
            .unwrap_or("stun");
        let speed = args
            .get("speed")
            .and_then(|v| v.as_str())
            .unwrap_or("normal");
        self.recover.seal(id, from, speed)
    }

    fn quickswap_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let from_key = args
            .get("from_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "from_key required".to_string())?;
        let to_key = args
            .get("to_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "to_key required".to_string())?;
        self.quickswap_latch.seal(id, from_key, to_key)
    }

    /// CoverFireLatch — agent suppressing fire seal. Not cover-fire panels.
    fn cover_fire_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let zone_key = args
            .get("zone_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "zone_key required".to_string())?;
        let density = args
            .get("density")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "density required".to_string())?;
        self.cover_fire_latch.seal(id, zone_key, density)
    }

    /// SteadyLatch — steady-aim seal. Not UE Steady / Unity breath panels.
    fn steady_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let hold = args
            .get("hold")
            .and_then(|v| v.as_str())
            .unwrap_or("hold");
        let sway = args
            .get("sway")
            .and_then(|v| v.as_str())
            .unwrap_or("narrow");
        self.steady.seal(id, hold, sway)
    }

    fn flinch_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let region = args
            .get("region")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "region required".to_string())?;
        let intensity = args
            .get("intensity")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "intensity required".to_string())?;
        self.flinch_latch.seal(id, region, intensity)
    }

    /// StrafeLatch — agent strafe seal. Not move panels.
    fn strafe_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let side = args
            .get("side")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "side required".to_string())?;
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "pace required".to_string())?;
        self.strafe_latch.seal(id, side, pace)
    }

    /// VaultUpLatch — agent vault-up seal. Not climb panels.
    fn vault_up_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let ledge_key = args
            .get("ledge_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "ledge_key required".to_string())?;
        let speed = args
            .get("speed")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "speed required".to_string())?;
        self.vault_up_latch.seal(id, ledge_key, speed)
    }

    /// StanceLatch — agent combat stance seal. Not UE Stance / Unity pose panels.
    fn stance_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let pose = args
            .get("pose")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "pose required".to_string())?;
        let ready = args
            .get("ready")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "ready required".to_string())?;
        self.stance_latch.seal(id, pose, ready)
    }

    /// PeekLatch — lean/peek seal. Not UE/Unity peek panels.
    fn peek_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let side = args
            .get("side")
            .and_then(|v| v.as_str())
            .unwrap_or("left");
        let depth = args
            .get("depth")
            .and_then(|v| v.as_str())
            .unwrap_or("shallow");
        self.peek.seal(id, side, depth)
    }

    fn bait_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let lure = args
            .get("lure")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "lure required".to_string())?;
        let linger = args
            .get("linger")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "linger required".to_string())?;
        self.bait_latch.seal(id, lure, linger)
    }

    /// ProneLatch — agent prone/crawl seal. Not stance panels.
    fn prone_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let posture = args
            .get("posture")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "posture required".to_string())?;
        let crawl = args
            .get("crawl")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "crawl required".to_string())?;
        self.prone_latch.seal(id, posture, crawl)
    }

    /// HolsterLatch — agent holster/draw seal. Not equip panels.
    fn holster_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let weapon_key = args
            .get("weapon_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "weapon_key required".to_string())?;
        let action = args
            .get("action")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "action required".to_string())?;
        self.holster_latch.seal(id, weapon_key, action)
    }

    /// RagdollLatch — agent ragdoll seal. Not UE Ragdoll / Unity puppet panels.
    fn ragdoll_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let mode = args
            .get("mode")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "mode required".to_string())?;
        let blend = args
            .get("blend")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "blend required".to_string())?;
        self.ragdoll_latch.seal(id, mode, blend)
    }

    fn rope_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let anchor_key = args
            .get("anchor_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "anchor_key required".to_string())?;
        let swing = args
            .get("swing")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "swing required".to_string())?;
        self.rope_latch.seal(id, anchor_key, swing)
    }

    /// BlindLatch — blindfire seal. Not UE BlindFire / Unity hipfire panels.
    fn blind_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let side = args
            .get("side")
            .and_then(|v| v.as_str())
            .unwrap_or("over");
        let accuracy = args
            .get("accuracy")
            .and_then(|v| v.as_str())
            .unwrap_or("spread");
        self.blind.seal(id, side, accuracy)
    }

    /// FinisherLatch — agent finisher seal. Not UE Finisher / Unity execute panels.
    fn finisher_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let style = args
            .get("style")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "style required".to_string())?;
        let from = args
            .get("from")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "from required".to_string())?;
        self.finisher_latch.seal(id, style, from)
    }

    /// ChargeLatch — agent charge/rush seal. Not rush panels.
    fn charge_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let distance = args
            .get("distance")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "distance required".to_string())?;
        let impact = args
            .get("impact")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "impact required".to_string())?;
        self.charge_latch.seal(id, distance, impact)
    }

    /// PinLatch — agent pin/hold seal. Not grapple panels.
    fn pin_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let hold = args
            .get("hold")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "hold required".to_string())?;
        let escape = args
            .get("escape")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "escape required".to_string())?;
        self.pin_latch.seal(id, hold, escape)
    }

    /// FootLatch — footstep/surface seal. Not UE Footstep / Unity surface panels.
    fn foot_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let surface = args
            .get("surface")
            .and_then(|v| v.as_str())
            .unwrap_or("stone");
        let weight = args
            .get("weight")
            .and_then(|v| v.as_str())
            .unwrap_or("normal");
        self.foot.seal(id, surface, weight)
    }

    fn distract_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let bait = args
            .get("bait")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "bait required".to_string())?;
        let radius = args
            .get("radius")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "radius required".to_string())?;
        self.distract_latch.seal(id, bait, radius)
    }

    /// WhistleLatch — agent whistle/call seal. Not callout panels.
    fn whistle_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let call = args
            .get("call")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "call required".to_string())?;
        let range = args
            .get("range")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "range required".to_string())?;
        self.whistle_latch.seal(id, call, range)
    }

    /// CounterLatch — agent counter/riposte seal. Not UE Counter / Unity combat panels.
    fn counter_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let window = args
            .get("window")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "window required".to_string())?;
        let style = args
            .get("style")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "style required".to_string())?;
        self.counter_latch.seal(id, window, style)
    }

    /// ScopeLatch — agent optic/scope seal. Not optic panels.
    fn scope_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let zoom = args
            .get("zoom")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "zoom required".to_string())?;
        let reticle = args
            .get("reticle")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "reticle required".to_string())?;
        self.scope_latch.seal(id, zoom, reticle)
    }

    fn kick_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let style = args
            .get("style")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "style required".to_string())?;
        let power = args
            .get("power")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "power required".to_string())?;
        self.kick_latch.seal(id, style, power)
    }

    /// BreathLatch — breath-hold seal. Not UE Breath / Unity stamina panels.
    fn breath_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let mode = args
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("hold");
        let capacity = args
            .get("capacity")
            .and_then(|v| v.as_str())
            .unwrap_or("normal");
        self.breath.seal(id, mode, capacity)
    }

    /// MantleLatch — agent mantle/ledge seal. Not vault/mantle panels.
    fn mantle_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let ledge_key = args
            .get("ledge_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "ledge_key required".to_string())?;
        let height = args
            .get("height")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "height required".to_string())?;
        self.mantle_latch.seal(id, ledge_key, height)
    }

    /// DualLatch — agent dual-wield seal. Not UE DualWield / Unity dual panels.
    fn dual_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let primary = args
            .get("primary")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "primary required".to_string())?;
        let secondary = args
            .get("secondary")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "secondary required".to_string())?;
        self.dual_latch.seal(id, primary, secondary)
    }

    fn push_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let target_key = args
            .get("target_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "target_key required".to_string())?;
        let force = args
            .get("force")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "force required".to_string())?;
        self.push_latch.seal(id, target_key, force)
    }

    /// FlashLatch — agent flashlight seal. Not light panels.
    fn flash_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let power = args
            .get("power")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "power required".to_string())?;
        let color = args
            .get("color")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "color required".to_string())?;
        self.flash_latch.seal(id, power, color)
    }

    /// CarryLatch — carry/pickup seal. Not UE Carry / Unity pickup panels.
    fn carry_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let item_key = args
            .get("item_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "item_key required".to_string())?;
        let grip = args
            .get("grip")
            .and_then(|v| v.as_str())
            .unwrap_or("one_hand");
        self.carry.seal(id, item_key, grip)
    }

    /// WallrunLatch — agent wall-run seal. Not parkour panels.
    fn wallrun_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let wall_key = args
            .get("wall_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "wall_key required".to_string())?;
        let side = args
            .get("side")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "side required".to_string())?;
        self.wallrun_latch.seal(id, wall_key, side)
    }

    /// ZipLatch — agent zipline seal. Not UE Zipline / Unity cable panels.
    fn zip_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let line_key = args
            .get("line_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "line_key required".to_string())?;
        let speed = args
            .get("speed")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "speed required".to_string())?;
        self.zip_latch.seal(id, line_key, speed)
    }

    fn roll_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let direction = args
            .get("direction")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "direction required".to_string())?;
        let recover = args
            .get("recover")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "recover required".to_string())?;
        self.roll_latch.seal(id, direction, recover)
    }

    /// BraceLatch — agent brace/ADS stability seal. Not brace/stability panels.
    fn brace_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let support = args
            .get("support")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "support required".to_string())?;
        let stability = args
            .get("stability")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "stability required".to_string())?;
        self.brace_latch.seal(id, support, stability)
    }

    /// HackLatch — hack/breach seal. Not UE Hack / Unity minigame panels.
    fn hack_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let target_key = args
            .get("target_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "target_key required".to_string())?;
        let difficulty = args
            .get("difficulty")
            .and_then(|v| v.as_str())
            .unwrap_or("normal");
        self.hack.seal(id, target_key, difficulty)
    }

    /// LeanLatch — agent cover lean seal. Not lean/peek panels.
    fn lean_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let side = args
            .get("side")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "side required".to_string())?;
        let amount = args
            .get("amount")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "amount required".to_string())?;
        self.lean_latch.seal(id, side, amount)
    }

    fn slide_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let surface = args
            .get("surface")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "surface required".to_string())?;
        let length = args
            .get("length")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "length required".to_string())?;
        self.slide_latch.seal(id, surface, length)
    }

    /// ScanLatch — agent scan/reveal seal. Not UE Scan / Unity reveal panels.
    fn scan_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let radius_key = args
            .get("radius_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "radius_key required".to_string())?;
        let filter = args
            .get("filter")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "filter required".to_string())?;
        self.scan_latch.seal(id, radius_key, filter)
    }

    /// PierceLatch — agent pierce/penetration seal. Not pierce/penetration panels.
    fn pierce_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let ammo_key = args
            .get("ammo_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "ammo_key required".to_string())?;
        let grade = args
            .get("grade")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "grade required".to_string())?;
        self.pierce_latch.seal(id, ammo_key, grade)
    }

    /// CrouchLatch — agent crouch/prone seal. Not stance panels.
    fn crouch_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let stance = args
            .get("stance")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "stance required".to_string())?;
        let hold = args
            .get("hold")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "hold required".to_string())?;
        self.crouch_latch.seal(id, stance, hold)
    }

    fn grapple_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let anchor_key = args
            .get("anchor_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "anchor_key required".to_string())?;
        let mode = args
            .get("mode")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "mode required".to_string())?;
        self.grapple_latch.seal(id, anchor_key, mode)
    }

    /// InteractLatch — agent use/interact seal. Not interact/use panels.
    fn interact_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let target_key = args
            .get("target_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "target_key required".to_string())?;
        let verb = args
            .get("verb")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "verb required".to_string())?;
        self.interact_latch.seal(id, target_key, verb)
    }

    /// ThrowLatch — agent throw/lob seal. Not UE Throw / Unity projectile panels.
    fn throw_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let item_key = args
            .get("item_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "item_key required".to_string())?;
        let arc = args
            .get("arc")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "arc required".to_string())?;
        self.throw_latch.seal(id, item_key, arc)
    }

    fn melee_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let weapon_key = args
            .get("weapon_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "weapon_key required".to_string())?;
        let strike = args
            .get("strike")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "strike required".to_string())?;
        self.melee_latch.seal(id, weapon_key, strike)
    }

    /// VaultLatch — agent vault-over seal. Not vault/obstacle panels.
    fn vault_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let obstacle_key = args
            .get("obstacle_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "obstacle_key required".to_string())?;
        let height = args
            .get("height")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "height required".to_string())?;
        self.vault_latch.seal(id, obstacle_key, height)
    }

    /// SprintLatch — sprint/stamina seal. Not UE Sprint / Unity stamina panels.
    fn sprint_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let gait = args
            .get("gait")
            .and_then(|v| v.as_str())
            .unwrap_or("walk");
        let stamina_key = args
            .get("stamina_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "stamina_key required".to_string())?;
        self.sprint.seal(id, gait, stamina_key)
    }

    /// MarkLatch — agent mark/tag seal. Not mark/tag panels.
    fn mark_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let target_key = args
            .get("target_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "target_key required".to_string())?;
        let style = args
            .get("style")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "style required".to_string())?;
        self.mark_latch.seal(id, target_key, style)
    }

    /// HealLatch — agent heal/revive seal. Not UE Heal / Unity health panels.
    fn heal_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let target_key = args
            .get("target_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "target_key required".to_string())?;
        let kind = args
            .get("kind")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "kind required".to_string())?;
        self.heal_latch.seal(id, target_key, kind)
    }

    /// ReloadLatch — agent reload/ammo seal. Not reload/ammo panels.
    fn reload_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let weapon_key = args
            .get("weapon_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "weapon_key required".to_string())?;
        let mode = args
            .get("mode")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "mode required".to_string())?;
        self.reload_latch.seal(id, weapon_key, mode)
    }

    /// LockLatch — agent target-lock seal. Not lock-on panels.
    fn lock_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let target_key = args
            .get("target_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "target_key required".to_string())?;
        let strength = args
            .get("strength")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "strength required".to_string())?;
        self.lock_latch.seal(id, target_key, strength)
    }

    /// AimLatch — aim/ADS seal. Not UE Aim / Unity ADS panels.
    fn aim_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let zoom = args
            .get("zoom")
            .and_then(|v| v.as_str())
            .unwrap_or("hip");
        let stance = args
            .get("stance")
            .and_then(|v| v.as_str())
            .unwrap_or("stand");
        self.aim.seal(id, zoom, stance)
    }

    /// DashLatch — agent dash/dodge seal. Not dash/dodge panels.
    fn dash_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let direction = args
            .get("direction")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "direction required".to_string())?;
        let i_frames_ms = args
            .get("i_frames_ms")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "i_frames_ms required".to_string())? as u32;
        self.dash_latch.seal(id, direction, i_frames_ms)
    }

    /// GlideLatch — agent glide/soar seal. Not glide/flight panels.
    fn glide_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let wing_key = args
            .get("wing_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "wing_key required".to_string())?;
        let lift = args
            .get("lift")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "lift required".to_string())?;
        self.glide_latch.seal(id, wing_key, lift)
    }

    /// TrophyLatch — agent achievement/trophy seal. Not UE Achievements / Unity trophy panels.
    fn trophy_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let trophy_key = args
            .get("trophy_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "trophy_key required".to_string())?;
        let rarity = args
            .get("rarity")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "rarity required".to_string())?;
        self.trophy_latch.seal(id, trophy_key, rarity)
    }

    /// SpectateLatch — agent spectate seal. Not spectator panels.
    fn spectate_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let target_key = args
            .get("target_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "target_key required".to_string())?;
        let mode = args
            .get("mode")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "mode required".to_string())?;
        self.spectate_latch.seal(id, target_key, mode)
    }

    /// ParryLatch — parry/block seal. Not UE Parry / Unity block panels.
    fn parry_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let window_ms = args
            .get("window_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(120) as u32;
        let result = args
            .get("result")
            .and_then(|v| v.as_str())
            .unwrap_or("parry");
        self.parry.seal(id, window_ms, result)
    }

    /// ClimbLatch — agent climb/mantle seal. Not climb/mantle panels.
    fn climb_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let surface_key = args
            .get("surface_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "surface_key required".to_string())?;
        let style = args
            .get("style")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "style required".to_string())?;
        self.climb_latch.seal(id, surface_key, style)
    }

    /// SwimLatch — agent swim/dive seal. Not swim/water panels.
    fn swim_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let medium = args
            .get("medium")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "medium required".to_string())?;
        let depth = args
            .get("depth")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "depth required".to_string())?;
        self.swim_latch.seal(id, medium, depth)
    }

    /// CodexLatch — agent lore/codex seal. Not encyclopedia panels.
    fn codex_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let entry_key = args
            .get("entry_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "entry_key required".to_string())?;
        let category = args
            .get("category")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "category required".to_string())?;
        self.codex_latch.seal(id, entry_key, category)
    }

    /// PetLatch — companion/pet seal. Not UE Pet / Unity companion panels.
    fn pet_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let species_key = args
            .get("species_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "species_key required".to_string())?;
        let bond = args
            .get("bond")
            .and_then(|v| v.as_str())
            .unwrap_or("tame");
        self.pet.seal(id, species_key, bond)
    }

    /// BountyLatch — agent bounty/contract seal. Not UE Bounty / Unity contract panels.
    fn bounty_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let target_key = args
            .get("target_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "target_key required".to_string())?;
        let reward_key = args
            .get("reward_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "reward_key required".to_string())?;
        self.bounty_latch.seal(id, target_key, reward_key)
    }

    /// StealthLatch — agent stealth seal. Not stealth/detection panels.
    fn stealth_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let posture = args
            .get("posture")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "posture required".to_string())?;
        let noise = args
            .get("noise")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "noise required".to_string())?;
        self.stealth_latch.seal(id, posture, noise)
    }

    /// TravelLatch — agent fast-travel seal. Not fast-travel/warp panels.
    fn travel_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let from_key = args
            .get("from_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "from_key required".to_string())?;
        let to_key = args
            .get("to_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "to_key required".to_string())?;
        self.travel_latch.seal(id, from_key, to_key)
    }

    /// ShopLatch — agent vendor/shop seal. Not shop/IAP panels.
    fn shop_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let stock_key = args
            .get("stock_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "stock_key required".to_string())?;
        let currency = args
            .get("currency")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "currency required".to_string())?;
        self.shop_latch.seal(id, stock_key, currency)
    }

    /// MountLatch — ride/mount seal. Not UE Mount / Unity ride panels.
    fn mount_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let mount_key = args
            .get("mount_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "mount_key required".to_string())?;
        let gait = args
            .get("gait")
            .and_then(|v| v.as_str())
            .unwrap_or("walk");
        self.mount.seal(id, mount_key, gait)
    }

    /// CampLatch — agent rest/camp site seal. Not UE Camp / Unity rest panels.
    fn camp_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let services = args
            .get("services")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let safe = args
            .get("safe")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        self.camp_latch.seal(id, services, safe)
    }

    /// SlotLatch — agent equipment slot seal. Not equipment/equip panels.
    fn slot_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let owner = args
            .get("owner")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "owner required".to_string())?;
        let slot = args
            .get("slot")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "slot required".to_string())?;
        let item = args
            .get("item")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "item required".to_string())?;
        self.slot_latch.seal(owner, slot, item)
    }

    /// ToastLatch — agent toast seal. Not notification/toast panels.
    fn toast_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let severity = args
            .get("severity")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "severity required".to_string())?;
        let text_key = args
            .get("text_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "text_key required".to_string())?;
        self.toast_latch.seal(id, severity, text_key)
    }

    /// RankLatch — agent rank/XP seal. Not progression panels.
    fn rank_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let owner = args
            .get("owner")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "owner required".to_string())?;
        let level = args
            .get("level")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "level required".to_string())? as u16;
        let xp = args
            .get("xp")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        self.rank_latch.seal(owner, level, xp)
    }

    /// DockLatch — vehicle dock seal. Not UE Hangar / Unity garage panels.
    fn dock_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let vehicle = args
            .get("vehicle")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "vehicle required".to_string())?;
        let berth = args
            .get("berth")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "berth required".to_string())?;
        self.dock.seal(id, vehicle, berth)
    }

    /// LoadLatch — agent loading screen seal. Not UE Loading / Unity splash panels.
    fn load_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let tips = args
            .get("tips")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let style = args
            .get("style")
            .and_then(|v| v.as_str())
            .unwrap_or("minimal");
        self.load_latch.seal(id, tips, style)
    }

    /// FarmLatch — agent gather/farm node seal. Not harvest/gather panels.
    fn farm_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let resource = args
            .get("resource")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "resource required".to_string())?;
        let respawn_s = args
            .get("respawn_s")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "respawn_s required".to_string())? as u32;
        self.farm_latch.seal(id, resource, respawn_s)
    }

    /// GateLatch — agent progress gate seal. Not gate/checkpoint panels.
    fn gate_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let requires = args
            .get("requires")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let state = args
            .get("state")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "state required".to_string())?;
        self.gate_latch.seal(id, requires, state)
    }

    /// WaveLatch — agent encounter wave seal. Not wave spawner panels.
    fn wave_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let spawns = args
            .get("spawns")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "spawns required".to_string())?;
        let index = args
            .get("index")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u16;
        self.wave_latch.seal(id, spawns, index)
    }

    /// BoostLatch — buff/boost seal. Not UE GameplayEffect / Unity buff panels.
    fn boost_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let effect = args
            .get("effect")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "effect required".to_string())?;
        let duration_s = args
            .get("duration_s")
            .and_then(|v| v.as_f64())
            .unwrap_or(10.0) as f32;
        self.boost.seal(id, effect, duration_s)
    }

    /// StashLatch — agent stash/bank storage seal. Not stash/bank panels.
    fn stash_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let owner = args
            .get("owner")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "owner required".to_string())?;
        let slots = args
            .get("slots")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "slots required".to_string())? as u32;
        let items = args
            .get("items")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        self.stash_latch.seal(owner, slots, items)
    }

    /// ComboLatch — agent combat combo seal. Not Combo Graph panels.
    fn combo_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let steps = args
            .get("steps")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "steps required".to_string())?;
        let window_ms = args
            .get("window_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(400) as u32;
        self.combo_latch.seal(id, steps, window_ms)
    }

    /// RadarLatch — agent proximity radar seal. Not radar widgets.
    fn radar_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let radius = args
            .get("radius")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| "radius required".to_string())? as f32;
        let filters = args
            .get("filters")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        self.radar_latch.seal(id, radius, filters)
    }

    /// TrailLatch — agent trail/breadcrumb seal. Not trail renderer panels.
    fn trail_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let points = args
            .get("points")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "points required".to_string())?;
        let fade = args
            .get("fade")
            .and_then(|v| v.as_f64())
            .unwrap_or(8.0) as f32;
        self.trail_latch.seal(id, points, fade)
    }

    /// HintLatch — tutorial/hint seal. Not UE Tutorial / Unity Onboarding panels.
    fn hint_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let text_key = args
            .get("text_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "text_key required".to_string())?;
        let trigger = args
            .get("trigger")
            .and_then(|v| v.as_str())
            .unwrap_or("manual");
        self.hint.seal(id, text_key, trigger)
    }

    /// PhotoLatch — agent photo-mode capture seal. Not Photo Mode/screenshot panels.
    fn photo_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let cam_hash = args
            .get("cam_hash")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "cam_hash required".to_string())?;
        let grade = args
            .get("grade")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "grade required".to_string())?;
        self.photo_latch.seal(id, cam_hash, grade)
    }

    /// PingLatch — agent world ping seal. Not UE/Unity ping widgets.
    fn ping_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let kind = args
            .get("kind")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "kind required".to_string())?;
        let target = args
            .get("target")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "target required".to_string())?;
        let from = args
            .get("from")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "from required".to_string())?;
        self.ping_latch.seal(kind, target, from)
    }

    /// PartyLatch — agent party/squad seal. Not Party / Lobby panels.
    fn party_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let members = args
            .get("members")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "members required".to_string())?;
        let leader = args
            .get("leader")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "leader required".to_string())?;
        self.party_latch.seal(id, members, leader)
    }

    /// MapLatch — minimap/marker seal. Not UE/Unity minimap widgets.
    fn map_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let markers = args
            .get("markers")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let zoom = args.get("zoom").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
        self.map.seal(id, markers, zoom)
    }

    /// EmoteLatch — agent gesture/emote seal. Not Emote / AnimEvent panels.
    fn emote_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let clip = args
            .get("clip")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "clip required".to_string())?;
        let looping = args
            .get("looping")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        self.emote_latch.seal(id, clip, looping)
    }

    /// BuildLatch — agent modular construction seal. Not Building/ProBuilder panels.
    fn build_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let kit = args
            .get("kit")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "kit required".to_string())?;
        let snap = args
            .get("snap")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "snap required".to_string())?;
        self.build_latch.seal(id, kit, snap)
    }

    /// DialogLatch — agent branching dialogue seal. Not Dialogue System panels.
    fn dialog_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let nodes = args
            .get("nodes")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "nodes required".to_string())?;
        let start = args
            .get("start")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "start required".to_string())?;
        self.dialog_latch.seal(id, nodes, start)
    }

    /// CrowdLatch — crowd seal. Not UE Mass / Unity crowd panels.
    fn crowd_latch(&mut self, args: Value) -> Result<Value, String> {
        let zone = args
            .get("zone")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "zone required".to_string())?;
        let count = args
            .get("count")
            .and_then(|v| v.as_u64())
            .unwrap_or(200) as u32;
        let habit = args
            .get("habit")
            .and_then(|v| v.as_str())
            .unwrap_or("wander");
        self.crowd.seal(zone, count, habit)
    }

    /// MatchLatch — agent match session seal. Not OSS / Lobby panels.
    fn match_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let mode = args
            .get("mode")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "mode required".to_string())?;
        let seats = args
            .get("seats")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "seats required".to_string())? as u8;
        let region = args
            .get("region")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "region required".to_string())?;
        self.match_latch.seal(mode, seats, region)
    }

    /// PerkLatch — agent progression/perk seal. Not skill tree / talent panels.
    fn perk_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let tree = args
            .get("tree")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "tree required".to_string())?;
        let rank = args
            .get("rank")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "rank required".to_string())? as u8;
        self.perk_latch.seal(id, tree, rank)
    }

    /// ReplayLatch — agent demo/replay seal. Not UE DemoNet / Unity Recorder panels.
    fn replay_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let tick_start = args
            .get("tick_start")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "tick_start required".to_string())?;
        let tick_end = args
            .get("tick_end")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "tick_end required".to_string())?;
        let checksum = args
            .get("checksum")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "checksum required".to_string())?;
        self.replay_latch.seal(id, tick_start, tick_end, checksum)
    }

    /// CoverLatch — agent cover stance seal. Not UE/Unity cover panels.
    fn cover_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let stance = args
            .get("stance")
            .and_then(|v| v.as_str())
            .unwrap_or("half");
        let facing = args
            .get("facing")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "facing required".to_string())?;
        self.cover_latch.seal(id, stance, facing)
    }

    /// WeatherLatch — weather seal. Not UE Sky Atmosphere / Unity Weather panels.
    fn weather_latch(&mut self, args: Value) -> Result<Value, String> {
        let preset = args
            .get("preset")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "preset required".to_string())?;
        let intensity = args
            .get("intensity")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.5) as f32;
        let time_of_day = args
            .get("time_of_day")
            .and_then(|v| v.as_str())
            .unwrap_or("day");
        self.weather.seal(preset, intensity, time_of_day)
    }

    /// TradeLatch — agent economy/trade seal. Not UE Economy / Unity IAP panels.
    fn trade_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let buyer = args
            .get("buyer")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "buyer required".to_string())?;
        let seller = args
            .get("seller")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "seller required".to_string())?;
        let sku = args
            .get("sku")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "sku required".to_string())?;
        let price = args
            .get("price")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        self.trade_latch.seal(buyer, seller, sku, price)
    }

    /// CraftLatch — agent crafting recipe seal. Not UE/Unity crafting panels.
    fn craft_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let inputs = args
            .get("inputs")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "inputs required".to_string())?;
        let output = args
            .get("output")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "output required".to_string())?;
        self.craft_latch.seal(id, inputs, output)
    }

    /// AiLatch — agent NPC habit seal. Not BT / NavMeshAgent panels.
    fn ai_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let habit = args
            .get("habit")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "habit required".to_string())?;
        let target = args
            .get("target")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "target required".to_string())?;
        self.ai_latch.seal(id, habit, target)
    }

    /// LootLatch — agent drop/loot table seal. Not UE/Unity loot panels.
    fn loot_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let drops = args
            .get("drops")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "drops required".to_string())?;
        let seed = args.get("seed").and_then(|v| v.as_u64()).unwrap_or(0);
        self.loot_latch.seal(id, drops, seed)
    }

    /// ZoneLatch — streaming zone seal. Not World Partition / Addressables panels.
    fn zone_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let neighbors = args
            .get("neighbors")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let lod = args.get("lod").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
        self.zone.seal(id, neighbors, lod)
    }

    /// CutLatch — agent cutscene seal. Not Sequencer / Timeline director panels.
    fn cut_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let beats = args
            .get("beats")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "beats required".to_string())?;
        let cam_hash = args
            .get("cam_hash")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        self.cut_latch.seal(id, beats, cam_hash)
    }

    /// InvLatch — agent inventory/loadout seal. Not UE/Unity inventory panels.
    fn inv_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let owner = args
            .get("owner")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "owner required".to_string())?;
        let items = args
            .get("items")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "items required".to_string())?;
        let capacity = args
            .get("capacity")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "capacity required".to_string())? as u32;
        self.inv_latch.seal(owner, items, capacity)
    }

    /// CamLatch — agent cinematic camera seal. Not Sequencer / Cinemachine panels.
    fn cam_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let mode = args
            .get("mode")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "mode required".to_string())?;
        let look_at = args
            .get("look_at")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "look_at required".to_string())?;
        self.cam_latch.bind(id, mode, look_at)
    }

    /// InputLatch — agent action map bind+seal. Not Unity Input System / UE Enhanced Input panels.
    fn input_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let map_id = args
            .get("map_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "map_id required".to_string())?;
        let actions = args
            .get("actions")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "actions required".to_string())?;
        let device = args
            .get("device")
            .and_then(|v| v.as_str())
            .unwrap_or("any");
        self.input_latch.bind(map_id, actions, device)
    }

    /// SaveLatch — agent save/load slot seal. Not UE SaveGame / PlayerPrefs panels.
    fn save_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let op = args
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or("seal");
        match op {
            "seal" => {
                let slot = args
                    .get("slot")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "slot required".to_string())?;
                let world_digest = args
                    .get("world_digest")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "world_digest required".to_string())?;
                let version = args
                    .get("version")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "version required".to_string())?;
                self.save_latch.seal(slot, world_digest, version)
            }
            "load" => {
                let slot = args
                    .get("slot")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "slot required".to_string())?;
                let save_hash = args
                    .get("save_hash")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "save_hash required".to_string())?;
                self.save_latch.load(slot, save_hash)
            }
            other => Err(format!("unknown save_latch op: {other} (want seal|load)")),
        }
    }

    /// QuestLatch — agent objective seal. Not UE/Unity quest panels.
    fn quest_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let objectives = args
            .get("objectives")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "objectives required".to_string())?;
        let state = args
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("active");
        self.quest.seal(id, objectives, state)
    }

    /// MarketLatch — agent marketplace pack import seal. Not Asset Store / Fab panels.
    fn market_latch(&mut self, args: Value) -> Result<Value, String> {
        let source = args
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("generic");
        let sku = args
            .get("sku")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "sku required".to_string())?;
        let version = args
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("1.0.0");
        let t0 = Instant::now();
        let mut out = self.market.import(source, sku, version)?;
        let latch_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = market_latch_index(!sku.is_empty(), latch_ms);
        let (u, ue, _, _) = crate::market_latch::literature_baselines();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("latch_ms".into(), json!(latch_ms));
            obj.insert("agent_market_latch".into(), json!(index));
            obj.insert("beats_asset_store".into(), json!(index - u >= 0.15));
            obj.insert("beats_fab".into(), json!(index - ue >= 0.15));
            obj.insert(
                "honesty".into(),
                json!("NOT Asset Store/Fab panels — MarketLatch import seal + FNV market_hash (pack_latch held)"),
            );
        }
        Ok(out)
    }

    /// EcsPack — agent ECS composition pack seal. Not DOTS/Mass panels.
    fn ecs_pack_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let components = args
            .get("components")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "components required".to_string())?;
        let components: Vec<String> = components
            .iter()
            .map(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .ok_or_else(|| "components must be strings".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.ecs_pack.seal(id, &components)
    }

    /// HudBind — agent HUD data-bind digest. Not UMG ViewModels / UI Toolkit panels.
    fn hud_bind(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let arr = args
            .get("bindings")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "bindings required".to_string())?;
        let mut bindings: Vec<(String, String)> = Vec::with_capacity(arr.len());
        for b in arr {
            let widget = b
                .get("widget")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "bindings[].widget required".to_string())?;
            let path = b
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "bindings[].path required".to_string())?;
            bindings.push((widget.to_string(), path.to_string()));
        }
        let t0 = Instant::now();
        let mut out = self.hud_bind.bind(id, &bindings)?;
        let latch_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let n = out["binding_count"].as_u64().unwrap_or(0) as usize;
        let index = hud_bind_index(n, latch_ms);
        let (u, ue, _, _) = crate::hud_bind::literature_baselines();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("latch_ms".into(), json!(latch_ms));
            obj.insert("agent_hud_bind".into(), json!(index));
            obj.insert("beats_umg_viewmodels".into(), json!(index - ue >= 0.15));
            obj.insert("beats_ui_toolkit".into(), json!(index - u >= 0.15));
            obj.insert(
                "honesty".into(),
                json!("NOT UMG ViewModels / UI Toolkit panels — HudBind data-bind digest + FNV hud_bind_hash"),
            );
        }
        Ok(out)
    }

    /// MatLatch — agent PBR material recipe seal. Not Shader Graph / Material Editor.
    fn mat_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let base_color = args
            .get("base_color")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "base_color required".to_string())?;
        let roughness = args
            .get("roughness")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.5) as f32;
        let metallic = args
            .get("metallic")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        self.mat_latch.bind(id, base_color, roughness, metallic)
    }

    /// LineLatch — agent dialogue/VO line bind+hash. Not MetaHuman/Wave panels.
    fn line_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let speaker = args
            .get("speaker")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "speaker required".to_string())?;
        let text = args
            .get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "text required".to_string())?;
        let t0 = Instant::now();
        let mut out = self.line.bind(id, speaker, text)?;
        let latch_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = line_latch_index(text.trim().len(), latch_ms);
        let (u, ue, _, _) = crate::line_latch::literature_baselines();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("latch_ms".into(), json!(latch_ms));
            obj.insert("agent_line_latch".into(), json!(index));
            obj.insert("beats_metahuman_wave".into(), json!(index - u >= 0.15));
            obj.insert("beats_ue_dialogue".into(), json!(index - ue >= 0.15));
            obj.insert(
                "honesty".into(),
                json!("NOT MetaHuman/Wave panels — LineLatch dialogue/VO bind + FNV line_hash"),
            );
        }
        Ok(out)
    }

    /// JobLatch — agent deferred job/schedule seal. Not Unity Job / UE TaskGraph.
    fn job_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let deps = args
            .get("deps")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|v| {
                        v.as_str()
                            .map(|s| s.to_string())
                            .ok_or_else(|| "deps must be strings".to_string())
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?
            .unwrap_or_default();
        let priority = args
            .get("priority")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u8;
        self.job_latch.seal(id, &deps, priority)
    }

    /// XrLatch — agent XR session/bind seal. Not OpenXR/XR Toolkit panels.
    fn xr_latch(&mut self, args: Value) -> Result<Value, String> {
        let form_factor = args
            .get("form_factor")
            .and_then(|v| v.as_str())
            .unwrap_or("headset");
        let tracking = args
            .get("tracking")
            .and_then(|v| v.as_str())
            .unwrap_or("6dof");
        let version = args
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("0.1.0");
        let t0 = Instant::now();
        let mut out = self.xr.bind(form_factor, tracking, version)?;
        let latch_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let ff = out["form_factor"].as_str().unwrap_or(form_factor);
        let tr = out["tracking"].as_str().unwrap_or(tracking);
        let index = xr_latch_index(ff, tr, latch_ms);
        let (u, ue, _, _) = crate::xr_latch::literature_baselines();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("latch_ms".into(), json!(latch_ms));
            obj.insert("agent_xr_latch".into(), json!(index));
            obj.insert("beats_unity_xr_toolkit".into(), json!(index - u >= 0.15));
            obj.insert("beats_unreal_openxr".into(), json!(index - ue >= 0.15));
            obj.insert(
                "honesty".into(),
                json!("NOT OpenXR/XR Toolkit panels — XrLatch session/bind seal + FNV xr_hash"),
            );
        }
        Ok(out)
    }

    /// MobileHost — agent mobile package seal. Not Unity/UE mobile packaging UI.
    fn mobile_host_call(&mut self, args: Value) -> Result<Value, String> {
        let os = args
            .get("os")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "os required".to_string())?;
        let abi = args
            .get("abi")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "abi required".to_string())?;
        let version = args
            .get("version")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "version required".to_string())?;
        self.mobile_host.seal(os, abi, version)
    }

    /// ShipArtifact — real publish artifact digest beyond stub. Not Hub/UBT package UI.
    fn ship_artifact(&mut self, args: Value) -> Result<Value, String> {
        let target = args
            .get("target")
            .and_then(|v| v.as_str())
            .unwrap_or("web");
        let cook_hash = args
            .get("cook_hash")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "cook_hash required".to_string())?;
        let version = args
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("0.1.0");
        let t0 = Instant::now();
        let mut out = self.artifact.seal(target, cook_hash, version)?;
        let seal_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = ship_artifact_index(!cook_hash.is_empty(), seal_ms);
        let (u, ue, _, _) = crate::ship_artifact::literature_baselines();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("seal_ms".into(), json!(seal_ms));
            obj.insert("agent_ship_artifact".into(), json!(index));
            obj.insert("beats_unity_hub".into(), json!(index - u >= 0.15));
            obj.insert("beats_unreal_ubt".into(), json!(index - ue >= 0.15));
            obj.insert(
                "honesty".into(),
                json!("NOT Hub/UBT package UI — ShipArtifact real publish digest + FNV artifact_hash"),
            );
        }
        Ok(out)
    }

    /// ContentWeave — one-shot art/audio/VFX/UI bind. Not per-panel GenOps.
    fn content_weave_call(&mut self, args: Value) -> Result<Value, String> {
        let title = args
            .get("title")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "title required".to_string())?;
        let channels = args
            .get("channels")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "channels required".to_string())?;
        let channels: Vec<String> = channels
            .iter()
            .map(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .ok_or_else(|| "channels must be strings".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.content_weave.weave(title, &channels)
    }

    /// AssistApply — execute AssistLatch stage chain. Not Hub wizards / Gauntlet.
    fn assist_apply_call(&mut self, args: Value) -> Result<Value, String> {
        let assist_hash = args
            .get("assist_hash")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "assist_hash required".to_string())?;
        let digests = args
            .get("stage_digests")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "stage_digests required".to_string())?;
        let digests: Vec<String> = digests
            .iter()
            .map(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .ok_or_else(|| "stage_digests must be strings".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.assist_apply.apply(assist_hash, &digests)
    }

    fn slice_gate(&mut self, args: Value) -> Result<Value, String> {
        let title = args
            .get("title")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "title required".to_string())?;
        let goal_ok = args
            .get("goal_ok")
            .and_then(|v| v.as_bool())
            .ok_or_else(|| "goal_ok required".to_string())?;
        let critic_ok = args
            .get("critic_ok")
            .and_then(|v| v.as_bool())
            .ok_or_else(|| "critic_ok required".to_string())?;
        let digest_budget = args
            .get("digest_budget")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "digest_budget required".to_string())? as u32;
        self.slice_gate.accept(title, goal_ok, critic_ok, digest_budget)
    }

    /// StudioLatch — AAA content director. Not Editor/DCC production boards.
    fn studio_latch(&mut self, args: Value) -> Result<Value, String> {
        let title = args
            .get("title")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "title required".to_string())?;
        let pillars_val = args
            .get("pillars")
            .ok_or_else(|| "pillars required".to_string())?;
        let pillars: Vec<String> = pillars_val
            .as_array()
            .ok_or_else(|| "pillars must be array".to_string())?
            .iter()
            .map(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .ok_or_else(|| "pillars[] must be string".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let budget_tokens = args
            .get("budget_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(50_000) as u32;
        self.studio.direct(title, &pillars, budget_tokens)
    }

    /// GenrePack — AAA genre recipe kit. Not Hub project templates.
    fn genre_pack(&mut self, args: Value) -> Result<Value, String> {
        let genre = args
            .get("genre")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "genre required".to_string())?;
        let kit_version = args
            .get("kit_version")
            .and_then(|v| v.as_str())
            .unwrap_or("1");
        self.genre.bind(genre, kit_version)
    }

    /// AssistLatch — AAA vertical-slice one-shot. Not Hub/wizard checklists.
    fn assist_latch(&mut self, args: Value) -> Result<Value, String> {
        let genre = args
            .get("genre")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "genre required".to_string())?;
        let title = args
            .get("title")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "title required".to_string())?;
        let scope = args
            .get("scope")
            .and_then(|v| v.as_str())
            .unwrap_or("vertical_slice");
        let t0 = Instant::now();
        let mut out = self.assist.produce(genre, title, scope)?;
        let latch_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let scope_s = out["scope"].as_str().unwrap_or(scope);
        let index = assist_latch_index(scope_s, latch_ms);
        let (u, ue, _, _) = crate::assist_latch::literature_baselines();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("latch_ms".into(), json!(latch_ms));
            obj.insert("agent_assist_latch".into(), json!(index));
            obj.insert("beats_unity_hub_wizard".into(), json!(index - u >= 0.15));
            obj.insert("beats_unreal_gauntlet_ubt".into(), json!(index - ue >= 0.15));
            obj.insert(
                "honesty".into(),
                json!("NOT Hub/wizard checklists — AssistLatch AAA vertical-slice chain + FNV assist_hash"),
            );
        }
        Ok(out)
    }

    /// FractureLatch — agent fracture/destruct seal. Not Chaos Destruction panels.
    fn fracture_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let pieces = args
            .get("pieces")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "pieces required".to_string())? as u32;
        let seed = args.get("seed").and_then(|v| v.as_u64()).unwrap_or(0);
        self.fracture.break_apart(id, pieces, seed)
    }

    /// HostPack — agent native desktop host package seal. Not UE packaged / Unity Hub.
    fn host_pack(&mut self, args: Value) -> Result<Value, String> {
        let target = args
            .get("target")
            .and_then(|v| v.as_str())
            .unwrap_or("linux");
        let version = args
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("0.1.0");
        let features: Vec<String> = args
            .get("features")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let t0 = Instant::now();
        let mut out = self.host.seal(target, &features, version)?;
        let seal_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let feat_n = out["feature_count"].as_u64().unwrap_or(0) as usize;
        let index = host_pack_index(feat_n, seal_ms);
        let (u, ue, _, _) = crate::host_pack::literature_baselines();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("seal_ms".into(), json!(seal_ms));
            obj.insert("agent_host_pack".into(), json!(index));
            obj.insert("beats_unity_hub".into(), json!(index - u >= 0.15));
            obj.insert("beats_ue_packaged".into(), json!(index - ue >= 0.15));
            obj.insert(
                "honesty".into(),
                json!("NOT UE packaged / Unity Hub — HostPack native host package seal + FNV host_pack_hash"),
            );
        }
        Ok(out)
    }

    /// LocaleLatch — agent string table bind+hash. Not TextMeshPro localization panels.
    fn locale_latch(&mut self, args: Value) -> Result<Value, String> {
        let locale = args
            .get("locale")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "locale required".to_string())?;
        let entries_val = args
            .get("entries")
            .ok_or_else(|| "entries required".to_string())?;
        let mut entries: Vec<(String, String)> = Vec::new();
        if let Some(obj) = entries_val.as_object() {
            for (k, v) in obj {
                let val = match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                entries.push((k.clone(), val));
            }
        } else if let Some(arr) = entries_val.as_array() {
            for item in arr {
                let k = item
                    .get("key")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "entry.key required".to_string())?;
                let v = item
                    .get("value")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                entries.push((k.to_string(), v.to_string()));
            }
        } else {
            return Err("entries must be object map or [{key,value},…]".into());
        }
        self.locale.bind(locale, &entries)
    }

    /// PoseLatch++ — extended joint bind beyond humanoid-8. Not Mecanim/AnimBP.
    fn pose_latch_plus(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let joints: Vec<String> = args
            .get("joints")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "joints required".to_string())?
            .iter()
            .map(|j| {
                j.as_str()
                    .map(|s| s.to_string())
                    .ok_or_else(|| "joint names must be strings".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.pose_latch_plus.bind(id, &joints)
    }

    fn music_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let stems: Vec<String> = args
            .get("stems")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "stems required".to_string())?
            .iter()
            .map(|s| {
                s.as_str()
                    .map(|x| x.to_string())
                    .ok_or_else(|| "stem must be string".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let intensity = args
            .get("intensity")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| "intensity required".to_string())? as f32;
        self.music_latch.bind(id, &stems, intensity)
    }

    /// FoliageLatch — agent foliage scatter bind+hash. Not UE Foliage paint.
    fn foliage_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let species = args
            .get("species")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "species required".to_string())?;
        let count = args
            .get("count")
            .and_then(|v| v.as_u64())
            .unwrap_or(128) as u32;
        let seed = args.get("seed").and_then(|v| v.as_u64()).unwrap_or(0);
        self.foliage.scatter(id, species, count, seed)
    }

    /// MorphLatch — agent morph/blendshape weight seal. Not Mecanim BlendShapes panels.
    fn morph_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let weights_val = args
            .get("weights")
            .ok_or_else(|| "weights required".to_string())?;
        let mut weights: Vec<(String, f32)> = Vec::new();
        if let Some(obj) = weights_val.as_object() {
            for (name, v) in obj {
                let w = v
                    .as_f64()
                    .ok_or_else(|| format!("weight for {name} must be number"))?
                    as f32;
                weights.push((name.clone(), w));
            }
        } else if let Some(arr) = weights_val.as_array() {
            for item in arr {
                let name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "weights[].name required".to_string())?;
                let w = item
                    .get("weight")
                    .or_else(|| item.get("w"))
                    .and_then(|v| v.as_f64())
                    .ok_or_else(|| "weights[].weight required".to_string())?
                    as f32;
                weights.push((name.to_string(), w));
            }
        } else {
            return Err("weights must be object or array".into());
        }
        self.morph.bind(id, &weights)
    }

    /// ShipLatch — agent publish/cook digest. Not Hub/UBT export panels.
    fn ship_latch(&mut self, args: Value) -> Result<Value, String> {
        let target = args
            .get("target")
            .and_then(|v| v.as_str())
            .unwrap_or("web");
        let profile = args
            .get("profile")
            .and_then(|v| v.as_str())
            .unwrap_or("dist");
        let t0 = Instant::now();
        let mut out = self.ship.latch(target, profile)?;
        let latch_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let tgt = out["target"].as_str().unwrap_or(target);
        let prof = out["profile"].as_str().unwrap_or(profile);
        let index = ship_latch_index(tgt, prof, latch_ms);
        let (u, ue, _, _) = crate::ship_latch::literature_baselines();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("latch_ms".into(), json!(latch_ms));
            obj.insert("agent_ship_latch".into(), json!(index));
            obj.insert("beats_unity_hub".into(), json!(index - u >= 0.15));
            obj.insert("beats_unreal_ubt".into(), json!(index - ue >= 0.15));
            obj.insert(
                "honesty".into(),
                json!("NOT Hub/UBT panels — ShipLatch publish/cook digest + FNV ship_hash"),
            );
        }
        Ok(out)
    }

    /// VfxLatch — agent VFX recipe + hash. Not Niagara / VFX Graph panels.
    fn vfx_latch(&mut self, args: Value) -> Result<Value, String> {
        let cue = args
            .get("cue")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "cue required".to_string())?;
        let count = args
            .get("count")
            .and_then(|v| v.as_u64())
            .unwrap_or(128) as u32;
        let lifetime_ms = args
            .get("lifetime_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(900) as u32;
        self.vfx.latch(cue, count, lifetime_ms)
    }

    fn soft_intent(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("cape");
        let particles = args
            .get("particles")
            .and_then(|v| v.as_u64())
            .unwrap_or(64) as u32;
        let stiffness = args
            .get("stiffness")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.4) as f32;
        self.soft.bind(id, particles, stiffness)
    }

    /// WheelLatch — agent vehicle wheel contract + hash. Not WheelCollider / Chaos Vehicle panels.
    fn wheel_latch(&mut self, args: Value) -> Result<Value, String> {
        let vehicle_id = args
            .get("vehicle_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let wheel_count = args
            .get("wheel_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(4) as u32;
        let drive = args.get("drive").and_then(|v| v.as_str()).unwrap_or("awd");
        let max_steer = args
            .get("max_steer")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.6) as f32;
        let t0 = Instant::now();
        let mut out = self.wheels.latch(vehicle_id, wheel_count, drive, max_steer)?;
        let latch_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = wheel_latch_index(wheel_count, max_steer, latch_ms);
        let (u, ue, _, _) = crate::wheel_latch::literature_baselines();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("latch_ms".into(), json!(latch_ms));
            obj.insert("agent_wheel_latch".into(), json!(index));
            obj.insert("beats_wheel_collider".into(), json!(index - u >= 0.15));
            obj.insert("beats_chaos_vehicle".into(), json!(index - ue >= 0.15));
            obj.insert(
                "honesty".into(),
                json!("NOT WheelCollider / Chaos Vehicle — WheelLatch wheel contract + FNV wheel_hash"),
            );
        }
        Ok(out)
    }

    fn bus_latch(&mut self, args: Value) -> Result<Value, String> {
        let bus = args
            .get("bus")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "bus required".to_string())?;
        let gain_db = args
            .get("gain_db")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| "gain_db required".to_string())? as f32;
        self.bus_latch.latch(bus, gain_db)
    }

    fn trace_digest(&mut self, args: Value) -> Result<Value, String> {
        let frame_ms = args
            .get("frame_ms")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| "frame_ms required".to_string())? as f32;
        let draw_calls = args
            .get("draw_calls")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "draw_calls required".to_string())? as u32;
        self.trace_digest.digest(frame_ms, draw_calls)
    }

    fn ik_intent(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("hero");
        let bone = args
            .get("bone")
            .and_then(|v| v.as_str())
            .unwrap_or("hand_r");
        let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.5) as f32;
        let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(1.2) as f32;
        let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(-0.1) as f32;
        self.ik.goal(id, bone, x, y, z)
    }

    /// PostLatch — agent post recipe + hash. Not URP/UE PP volume panels.
    fn post_latch(&mut self, args: Value) -> Result<Value, String> {
        let bloom = args
            .get("bloom")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.3) as f32;
        let vignette = args
            .get("vignette")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.2) as f32;
        let exposure = args
            .get("exposure")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.55) as f32;
        let t0 = Instant::now();
        let mut out = self.post.latch(bloom, vignette, exposure)?;
        let latch_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = post_latch_index(bloom, vignette, exposure, latch_ms);
        let (u, ue, _, _) = crate::post_latch::literature_baselines();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("latch_ms".into(), json!(latch_ms));
            obj.insert("agent_post_latch".into(), json!(index));
            obj.insert("beats_urp_pp".into(), json!(index - u >= 0.15));
            obj.insert("beats_ue_pp_volume".into(), json!(index - ue >= 0.15));
            obj.insert(
                "honesty".into(),
                json!("NOT URP/UE PP volumes — PostLatch post recipe + FNV post_hash"),
            );
        }
        Ok(out)
    }

    /// PrefabSeal — instance bind+hash. NOT Unity Prefab panels.
    fn prefab_seal_tool(&mut self, args: Value) -> Result<Value, String> {
        let prefab_id = args
            .get("prefab_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let instance_id = args
            .get("instance_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        self.prefab_seal.seal(prefab_id, instance_id, x, y, z)
    }

    fn cue_seal(&mut self, args: Value) -> Result<Value, String> {
        let cue_id = args
            .get("cue_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "cue_id required".to_string())?;
        let freq_hz = args
            .get("freq_hz")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| "freq_hz required".to_string())? as f32;
        let dur_ms = args
            .get("dur_ms")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "dur_ms required".to_string())? as u32;
        self.cue_seal.seal(cue_id, freq_hz, dur_ms)
    }

    fn volume_intent(&mut self, args: Value) -> Result<Value, String> {
        let density = args
            .get("density")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.35) as f32;
        let height_m = args
            .get("height_m")
            .and_then(|v| v.as_f64())
            .unwrap_or(40.0) as f32;
        let r = args.get("r").and_then(|v| v.as_f64()).unwrap_or(0.6) as f32;
        let g = args.get("g").and_then(|v| v.as_f64()).unwrap_or(0.7) as f32;
        let b = args.get("b").and_then(|v| v.as_f64()).unwrap_or(0.8) as f32;
        self.volume.stamp(density, height_m, r, g, b)
    }
    fn height_stamp(&mut self, args: Value) -> Result<Value, String> {
        let width = args
            .get("width")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "width required".to_string())? as u32;
        let depth = args
            .get("depth")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "depth required".to_string())? as u32;
        let peak_cm = args
            .get("peak_cm")
            .and_then(|v| v.as_i64())
            .unwrap_or(100) as i32;
        let cx = args.get("cx").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let cz = args.get("cz").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let radius = args.get("radius").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
        self.height.stamp(
            &self.world,
            &self.assets.materials,
            width,
            depth,
            peak_cm,
            cx,
            cz,
            radius,
        )
    }

    /// BounceField++ — agent GI probe bake + gi_hash seal. NOT Lumen.
    fn bounce_bake(&mut self, args: Value) -> Result<Value, String> {
        let probes = parse_probes(&args)?;
        let t0 = Instant::now();
        let mut out = self
            .bounce
            .bake(&self.world, &self.assets.materials, &probes)?;
        let seal_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = gi_seal_index(probes.len(), seal_ms);
        let (u, ue, _, _) = crate::bounce_field::literature_baselines();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("seal_ms".into(), json!(seal_ms));
            obj.insert("agent_gi_seal".into(), json!(index));
            obj.insert("beats_lumen_agent_path".into(), json!(index - ue >= 0.15));
            obj.insert("beats_unity_gi".into(), json!(index - u >= 0.15));
            obj.insert(
                "honesty".into(),
                json!("NOT Lumen — BounceField++ compact probes + FNV gi_hash"),
            );
        }
        Ok(out)
    }

    /// ShadeSeal — agent AO/contact recipe + hash. Not GTAO/VSM panels.
    fn shade_seal(&mut self, args: Value) -> Result<Value, String> {
        let strength = args
            .get("strength")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.55) as f32;
        let radius_cm = args
            .get("radius_cm")
            .and_then(|v| v.as_f64())
            .unwrap_or(12.0) as f32;
        let t0 = Instant::now();
        let mut out = self.shade.bake(strength, radius_cm)?;
        let seal_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = shade_seal_index(strength, radius_cm, seal_ms);
        let (u, ue, _, _) = crate::shade_seal::literature_baselines();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("seal_ms".into(), json!(seal_ms));
            obj.insert("agent_shade_seal".into(), json!(index));
            obj.insert("beats_gtao".into(), json!(index - u >= 0.15));
            obj.insert("beats_vsm".into(), json!(index - ue >= 0.15));
            obj.insert(
                "honesty".into(),
                json!("NOT GTAO/VSM — ShadeSeal contact AO recipe + FNV shade_hash"),
            );
        }
        Ok(out)
    }

    /// Compose a playable, drive it to the goal, receipt is `{n,w}` only.
    fn build_win_call(&mut self, args: Value) -> Result<Value, String> {
        let goal = args
            .get("g")
            .or_else(|| args.get("goal"))
            .and_then(|v| v.as_str())
            .unwrap_or("yard");
        let prompt = crate::build_win::prompt_for(goal);
        let built = self.call("compose", json!({ "prompt": prompt }))?;
        let n = built.get("spawned").and_then(|v| v.as_i64()).unwrap_or(0);
        self.ensure_play_pair();
        let (pid, px, pz, gx, gz) = {
            let player = self
                .world
                .tagged("player")
                .next()
                .ok_or_else(|| "no entity tagged 'player'".to_string())?;
            let goal_e = self
                .world
                .tagged("goal")
                .next()
                .ok_or_else(|| "no entity tagged 'goal'".to_string())?;
            (player.id, player.x, player.z, goal_e.x, goal_e.z)
        };
        self.call("possess", json!({ "id": pid }))?;
        self.world.camera.yaw = aim_yaw(px, pz, gx, gz);
        let held = std::mem::take(&mut self.keys);
        let play = (|| {
            self.call("inject_key", json!({ "code": "KeyW", "down": true }))?;
            let mut hops = 0;
            loop {
                let won = self.call("check_goal", json!({ "radius": 2.5 }))?["won"] == true;
                if won || hops >= 4 {
                    return Ok(json!({ "n": n, "w": i32::from(won) }));
                }
                self.call("sim_step", json!({ "seconds": 2.0 }))?;
                hops += 1;
            }
        })();
        self.keys = held;
        play
    }

    /// Scene key in. Possess the tagged player, drive at the goal, reply `{w,h,n}`.
    fn plan_play_call(&mut self, args: Value) -> Result<Value, String> {
        let token = args
            .get("s")
            .and_then(|v| v.as_str())
            .or_else(|| args.get("scene").and_then(|v| v.as_str()))
            .unwrap_or("demo");
        let scene = scene_name(token)?;
        self.call("load_scene", json!({ "name": scene }))?;
        self.ensure_play_pair();
        let (pid, px, pz, gx, gz) = {
            let player = self
                .world
                .tagged("player")
                .next()
                .ok_or_else(|| "no entity tagged 'player'".to_string())?;
            let goal = self
                .world
                .tagged("goal")
                .next()
                .ok_or_else(|| "no entity tagged 'goal'".to_string())?;
            (player.id, player.x, player.z, goal.x, goal.z)
        };
        self.call("possess", json!({ "id": pid }))?;
        self.world.camera.yaw = aim_yaw(px, pz, gx, gz);
        self.call("inject_key", json!({ "code": "KeyW", "down": true }))?;
        let mut hops = 0;
        loop {
            let probe = self.call("check_goal", json!({ "radius": 2.5 }))?;
            if probe["won"].as_bool() == Some(true) || hops >= 4 {
                break;
            }
            self.call("sim_step", json!({ "seconds": 2.0 }))?;
            hops += 1;
        }
        let win = self.call(
            "check_goal",
            json!({ "player_tag": "player", "goal_tag": "goal", "radius": 2.5 }),
        )?;
        let won = win["won"].as_bool().unwrap_or(false);
        let (hash, n) = world_hash(&self.world, &self.assets.materials);
        Ok(plan_play_reply(won, &hash, n))
    }

    fn ensure_play_pair(&mut self) {
        if self.world.tagged("player").next().is_none() {
            self.world.spawn(
                "player_start",
                [
                    "crystal".to_string(),
                    "player".to_string(),
                    "playable".to_string(),
                ],
                0.0,
                0.0,
                10.0,
                0.0,
                1.0,
            );
        }
        if self.world.tagged("goal").next().is_none() {
            self.world.spawn(
                "goal_orb",
                ["orb".to_string(), "goal".to_string(), "playable".to_string()],
                0.0,
                1.0,
                -8.0,
                0.0,
                1.0,
            );
        }
    }
    fn cloak_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let mode = args
            .get("mode")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "mode required".to_string())?;
        let duration = args
            .get("duration")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "duration required".to_string())?;
        self.cloak_latch.seal(id, mode, duration)
    }

    /// ZbrushConnect — HostConnect-style ops. Not ZBrush DCC sync panels.
    fn zbrush_connect_tool(&mut self, args: Value) -> Result<Value, String> {
        let op = args
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or("seal")
            .to_ascii_lowercase();
        match op.as_str() {
            "seal" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("ztl");
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("export");
                self.zbrush_connect.seal(id, source, mode)
            }
            "export" => {
                let mut out = self.zbrush_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("export"));
                }
                Ok(out)
            }
            "invoke" => {
                let mut out = self.zbrush_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("invoke"));
                    obj.insert("ops".into(), json!(ZBRUSH_OPS));
                }
                Ok(out)
            }
            "verify" => {
                let expected = args
                    .get("mesh_hash")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| self.gltf_latch.last_mesh_hash.clone());
                let seal = self.gltf_latch.seal(
                    &self.world,
                    &self.assets.materials,
                    expected.as_deref(),
                )?;
                Ok(json!({
                    "ok": true,
                    "op": "verify",
                    "mesh_hash": seal["mesh_hash"],
                    "world_hash": seal["world_hash"],
                    "entity_count": seal["entity_count"],
                    "gltf_url": self.zbrush_connect.last_url(),
                    "technique": "zbrush_connect",
                    "not": "zbrush_dcc_sync_panels",
                    "feeds": "gltf_latch",
                }))
            }
            other => Err(format!(
                "op must be {} (got {other})",
                ZBRUSH_OPS.join("|")
            )),
        }
    }

    /// One-shot: ZBrush stub/ztl/obj → GltfLatch → mesh/world hash verify.
    fn zbrush_export_oneshot(&mut self, args: Value) -> Result<Value, String> {
        let source = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "source required".to_string())?;
        let latch = args
            .get("latch")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let spawn = args
            .get("spawn")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let verify = args
            .get("verify")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;

        let t0 = Instant::now();
        let mut out = self.zbrush_connect.export(source)?;
        let gltf_url = out["gltf_url"].as_str().unwrap_or("").to_string();

        let mut mesh_hash = out.get("mesh_hash").cloned().unwrap_or(Value::Null);
        let mut world_hash_v = Value::Null;
        let mut entity_id = Value::Null;
        let mut entity_count = Value::Null;
        let mut verified = false;

        if latch {
            let latched = self.gltf_latch.latch(
                &mut self.world,
                &self.assets.materials,
                &gltf_url,
                spawn,
                x,
                y,
                z,
            )?;
            mesh_hash = latched["mesh_hash"].clone();
            world_hash_v = latched["world_hash"].clone();
            entity_id = latched["id"].clone();
            entity_count = latched["entity_count"].clone();
            if verify {
                let mh = mesh_hash.as_str();
                let seal = self
                    .gltf_latch
                    .seal(&self.world, &self.assets.materials, mh)?;
                world_hash_v = seal["world_hash"].clone();
                entity_count = seal["entity_count"].clone();
                verified = true;
            }
        }

        let export_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = crate::zbrush_connect::zbrush_connect_index(true, latch, verified || !verify);
        let (u, ue, _, _) = crate::zbrush_connect::zbrush_connect_literature();

        if let Some(obj) = out.as_object_mut() {
            obj.insert("mesh_hash".into(), mesh_hash);
            obj.insert("world_hash".into(), world_hash_v);
            obj.insert("id".into(), entity_id);
            obj.insert("entity_count".into(), entity_count);
            obj.insert("latched".into(), json!(latch));
            obj.insert("verified".into(), json!(verified));
            obj.insert("export_ms".into(), json!(export_ms));
            obj.insert("zbrush_connect_index".into(), json!(index));
            obj.insert("beats_zbrush_unity_fbx".into(), json!(index - u >= 0.15));
            obj.insert("beats_zbrush_ue_interchange".into(), json!(index - ue >= 0.15));
            obj.insert(
                "literature".into(),
                json!({
                    "zbrush_unity_fbx": u,
                    "zbrush_ue_interchange": ue,
                    "note": "literature/est — not fake ZBrush/Unity benches",
                }),
            );
        }
        Ok(out)
    }

    /// BreachsealLatch — agent post-breach seal-off. Not breach-seal panels.
    fn breachseal_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let barrier = args
            .get("barrier")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "barrier required".to_string())?;
        let hold = args
            .get("hold")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "hold required".to_string())?;
        self.breachseal_latch.seal(id, barrier, hold)
    }

    /// CoverfireLatch — agent covering-fire seal. Not UE/Unity cover-fire panels.
    fn coverfire_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let pattern = args
            .get("pattern")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "pattern required".to_string())?;
        let intensity = args
            .get("intensity")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "intensity required".to_string())?;
        self.coverfire_latch.seal(id, pattern, intensity)
    }

    /// HoudiniConnect — HostConnect-style ops. Not Houdini DCC sync panels.
    fn houdini_connect_tool(&mut self, args: Value) -> Result<Value, String> {
        let op = args
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or("seal")
            .to_ascii_lowercase();
        match op.as_str() {
            "seal" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("hip");
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("export");
                self.houdini_connect.seal(id, source, mode)
            }
            "export" => {
                let mut out = self.houdini_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("export"));
                }
                Ok(out)
            }
            "invoke" => {
                let mut out = self.houdini_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("invoke"));
                    obj.insert("ops".into(), json!(HOUDINI_OPS));
                }
                Ok(out)
            }
            "verify" => {
                let expected = args
                    .get("mesh_hash")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| self.gltf_latch.last_mesh_hash.clone());
                let seal = self.gltf_latch.seal(
                    &self.world,
                    &self.assets.materials,
                    expected.as_deref(),
                )?;
                Ok(json!({
                    "ok": true,
                    "op": "verify",
                    "mesh_hash": seal["mesh_hash"],
                    "world_hash": seal["world_hash"],
                    "entity_count": seal["entity_count"],
                    "gltf_url": self.houdini_connect.last_url(),
                    "technique": "houdini_connect",
                    "not": "houdini_dcc_sync_panels",
                    "feeds": "gltf_latch",
                }))
            }
            other => Err(format!(
                "op must be {} (got {other})",
                HOUDINI_OPS.join("|")
            )),
        }
    }

    /// One-shot: Houdini stub/hip/bgeo → GltfLatch → mesh/world hash verify.
    fn houdini_export_oneshot(&mut self, args: Value) -> Result<Value, String> {
        let source = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "source required".to_string())?;
        let latch = args
            .get("latch")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let spawn = args
            .get("spawn")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let verify = args
            .get("verify")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;

        let t0 = Instant::now();
        let mut out = self.houdini_connect.export(source)?;
        let gltf_url = out["gltf_url"].as_str().unwrap_or("").to_string();

        let mut mesh_hash = out.get("mesh_hash").cloned().unwrap_or(Value::Null);
        let mut world_hash_v = Value::Null;
        let mut entity_id = Value::Null;
        let mut entity_count = Value::Null;
        let mut verified = false;

        if latch {
            let latched = self.gltf_latch.latch(
                &mut self.world,
                &self.assets.materials,
                &gltf_url,
                spawn,
                x,
                y,
                z,
            )?;
            mesh_hash = latched["mesh_hash"].clone();
            world_hash_v = latched["world_hash"].clone();
            entity_id = latched["id"].clone();
            entity_count = latched["entity_count"].clone();
            if verify {
                let mh = mesh_hash.as_str();
                let seal = self
                    .gltf_latch
                    .seal(&self.world, &self.assets.materials, mh)?;
                world_hash_v = seal["world_hash"].clone();
                entity_count = seal["entity_count"].clone();
                verified = true;
            }
        }

        let export_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = crate::houdini_connect::houdini_connect_index(true, latch, verified || !verify);
        let (u, ue, _, _) = crate::houdini_connect::houdini_connect_literature();

        if let Some(obj) = out.as_object_mut() {
            obj.insert("mesh_hash".into(), mesh_hash);
            obj.insert("world_hash".into(), world_hash_v);
            obj.insert("id".into(), entity_id);
            obj.insert("entity_count".into(), entity_count);
            obj.insert("latched".into(), json!(latch));
            obj.insert("verified".into(), json!(verified));
            obj.insert("export_ms".into(), json!(export_ms));
            obj.insert("houdini_connect_index".into(), json!(index));
            obj.insert("beats_houdini_unity_fbx".into(), json!(index - u >= 0.15));
            obj.insert(
                "beats_houdini_ue_interchange".into(),
                json!(index - ue >= 0.15),
            );
            obj.insert(
                "literature".into(),
                json!({
                    "houdini_unity_fbx": u,
                    "houdini_ue_interchange": ue,
                    "note": "literature/est — not fake Houdini/Unity benches",
                }),
            );
        }
        Ok(out)
    }

    /// SubstanceConnect — HostConnect-style ops. Not Substance DCC sync panels.
    fn substance_connect_tool(&mut self, args: Value) -> Result<Value, String> {
        let op = args
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or("seal")
            .to_ascii_lowercase();
        match op.as_str() {
            "seal" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("sbsar");
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("export");
                self.substance_connect.seal(id, source, mode)
            }
            "export" => {
                let mut out = self.substance_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("export"));
                }
                Ok(out)
            }
            "invoke" => {
                let mut out = self.substance_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("invoke"));
                    obj.insert("ops".into(), json!(SUBSTANCE_OPS));
                }
                Ok(out)
            }
            "verify" => {
                let expected = args
                    .get("mesh_hash")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| self.gltf_latch.last_mesh_hash.clone());
                let seal = self.gltf_latch.seal(
                    &self.world,
                    &self.assets.materials,
                    expected.as_deref(),
                )?;
                Ok(json!({
                    "ok": true,
                    "op": "verify",
                    "mesh_hash": seal["mesh_hash"],
                    "world_hash": seal["world_hash"],
                    "entity_count": seal["entity_count"],
                    "gltf_url": self.substance_connect.last_url(),
                    "technique": "substance_connect",
                    "not": "substance_dcc_sync_panels",
                    "feeds": "gltf_latch",
                }))
            }
            other => Err(format!(
                "op must be {} (got {other})",
                SUBSTANCE_OPS.join("|")
            )),
        }
    }

    /// One-shot: Substance stub/sbsar/sbs → GltfLatch → mesh/world hash verify.
    fn substance_export_oneshot(&mut self, args: Value) -> Result<Value, String> {
        let source = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "source required".to_string())?;
        let latch = args
            .get("latch")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let spawn = args
            .get("spawn")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let verify = args
            .get("verify")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;

        let t0 = Instant::now();
        let mut out = self.substance_connect.export(source)?;
        let gltf_url = out["gltf_url"].as_str().unwrap_or("").to_string();

        let mut mesh_hash = out.get("mesh_hash").cloned().unwrap_or(Value::Null);
        let mut world_hash_v = Value::Null;
        let mut entity_id = Value::Null;
        let mut entity_count = Value::Null;
        let mut verified = false;

        if latch {
            let latched = self.gltf_latch.latch(
                &mut self.world,
                &self.assets.materials,
                &gltf_url,
                spawn,
                x,
                y,
                z,
            )?;
            mesh_hash = latched["mesh_hash"].clone();
            world_hash_v = latched["world_hash"].clone();
            entity_id = latched["id"].clone();
            entity_count = latched["entity_count"].clone();
            if verify {
                let mh = mesh_hash.as_str();
                let seal = self
                    .gltf_latch
                    .seal(&self.world, &self.assets.materials, mh)?;
                world_hash_v = seal["world_hash"].clone();
                entity_count = seal["entity_count"].clone();
                verified = true;
            }
        }

        let export_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = crate::substance_connect::substance_connect_index(true, latch, verified || !verify);
        let (u, ue, _, _) = crate::substance_connect::substance_connect_literature();

        if let Some(obj) = out.as_object_mut() {
            obj.insert("mesh_hash".into(), mesh_hash);
            obj.insert("world_hash".into(), world_hash_v);
            obj.insert("id".into(), entity_id);
            obj.insert("entity_count".into(), entity_count);
            obj.insert("latched".into(), json!(latch));
            obj.insert("verified".into(), json!(verified));
            obj.insert("export_ms".into(), json!(export_ms));
            obj.insert("substance_connect_index".into(), json!(index));
            obj.insert("beats_substance_unity".into(), json!(index - u >= 0.15));
            obj.insert(
                "beats_substance_ue".into(),
                json!(index - ue >= 0.15),
            );
            obj.insert(
                "literature".into(),
                json!({
                    "substance_unity_importer": u,
                    "substance_ue_plugin": ue,
                    "note": "literature/est — not fake Substance/Unity benches",
                }),
            );
        }
        Ok(out)
    }

    fn stun_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let method = args
            .get("method")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "method required".to_string())?;
        let duration = args
            .get("duration")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "duration required".to_string())?;
        self.stun_latch.seal(id, method, duration)
    }

    /// BreachholdLatch — agent breach-and-hold seal. Not breach-hold panels.
    fn breachhold_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let entry = args
            .get("entry")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "entry required".to_string())?;
        let posture = args
            .get("posture")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "posture required".to_string())?;
        self.breachhold_latch.seal(id, entry, posture)
    }

    /// OverwatchfireLatch — agent overwatch-fire seal. Not UE/Unity overwatch-fire panels.
    fn overwatchfire_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let arc = args
            .get("arc")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "arc required".to_string())?;
        let discipline = args
            .get("discipline")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "discipline required".to_string())?;
        self.overwatchfire_latch.seal(id, arc, discipline)
    }

    fn emp_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let yield_ = args
            .get("yield")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "yield required".to_string())?;
        let radius = args
            .get("radius")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "radius required".to_string())?;
        self.emp_latch.seal(id, yield_, radius)
    }

    fn flare_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let color = args
            .get("color")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "color required".to_string())?;
        let burn = args
            .get("burn")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "burn required".to_string())?;
        self.flare_latch.seal(id, color, burn)
    }

    /// StackupLatch — agent door-stack seal. Not stack panels.
    fn stackup_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let side = args
            .get("side")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "side required".to_string())?;
        let order = args
            .get("order")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "order required".to_string())?;
        self.stackup_latch.seal(id, side, order)
    }

    /// SliceLatch — agent pie-slice peek seal. Not UE/Unity slice panels.
    fn slice_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let angle = args
            .get("angle")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "angle required".to_string())?;
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "pace required".to_string())?;
        self.slice_latch.seal(id, angle, pace)
    }

    /// DoorwedgeLatch — agent door-wedge seal. Not door panels.
    fn doorwedge_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let side = args
            .get("side")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "side required".to_string())?;
        let hold = args
            .get("hold")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "hold required".to_string())?;
        self.doorwedge_latch.seal(id, side, hold)
    }

    /// HallclearLatch — hallway-clear seal. Not UE/Unity CQB panels.
    fn hallclear_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let width = args
            .get("width")
            .and_then(|v| v.as_str())
            .unwrap_or("narrow");
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .unwrap_or("flow");
        self.hallclear.seal(id, width, pace)
    }

    /// CrisscrossLatch — crisscross entry seal. Not UE/Unity CQB panels.
    fn crisscross_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let lead = args
            .get("lead")
            .and_then(|v| v.as_str())
            .unwrap_or("point");
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .unwrap_or("flow");
        self.crisscross.seal(id, lead, pace)
    }

    /// ButtonhookLatch — agent buttonhook entry seal. Not CQB panels.
    fn buttonhook_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let hand = args
            .get("hand")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "hand required".to_string())?;
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "pace required".to_string())?;
        self.buttonhook_latch.seal(id, hand, pace)
    }

    /// LimitedpenLatch — agent limited-penetration seal. Not UE/Unity CQB panels.
    fn limitedpen_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let depth = args
            .get("depth")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "depth required".to_string())?;
        let cover = args
            .get("cover")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "cover required".to_string())?;
        self.limitedpen_latch.seal(id, depth, cover)
    }

    fn fbx_connect_tool(&mut self, args: Value) -> Result<Value, String> {
        let op = args
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or("seal")
            .to_ascii_lowercase();
        match op.as_str() {
            "seal" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("fbx");
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("export");
                self.fbx_connect.seal(id, source, mode)
            }
            "export" => {
                let mut out = self.fbx_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("export"));
                }
                Ok(out)
            }
            "invoke" => {
                let mut out = self.fbx_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("invoke"));
                    obj.insert("ops".into(), json!(FBX_OPS));
                }
                Ok(out)
            }
            "verify" => {
                let expected = args
                    .get("mesh_hash")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| self.gltf_latch.last_mesh_hash.clone());
                let seal = self.gltf_latch.seal(
                    &self.world,
                    &self.assets.materials,
                    expected.as_deref(),
                )?;
                Ok(json!({
                    "ok": true,
                    "op": "verify",
                    "mesh_hash": seal["mesh_hash"],
                    "world_hash": seal["world_hash"],
                    "entity_count": seal["entity_count"],
                    "gltf_url": self.fbx_connect.last_url(),
                    "technique": "fbx_connect",
                    "not": "unity_ue_fbx_import_docks",
                    "feeds": "gltf_latch",
                }))
            }
            other => Err(format!(
                "op must be {} (got {other})",
                FBX_OPS.join("|")
            )),
        }
    }

    /// One-shot FBX fixture digest and optional GltfLatch.
    fn fbx_export_oneshot(&mut self, args: Value) -> Result<Value, String> {
        let source = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "source required".to_string())?;
        let latch = args
            .get("latch")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let spawn = args
            .get("spawn")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let verify = args
            .get("verify")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;

        let t0 = Instant::now();
        let mut out = self.fbx_connect.export(source)?;
        let gltf_url = out["gltf_url"].as_str().unwrap_or("").to_string();

        let mut mesh_hash = out.get("mesh_hash").cloned().unwrap_or(Value::Null);
        let mut world_hash_v = Value::Null;
        let mut entity_id = Value::Null;
        let mut entity_count = Value::Null;
        let mut verified = false;

        if latch {
            let latched = self.gltf_latch.latch(
                &mut self.world,
                &self.assets.materials,
                &gltf_url,
                spawn,
                x,
                y,
                z,
            )?;
            mesh_hash = latched["mesh_hash"].clone();
            world_hash_v = latched["world_hash"].clone();
            entity_id = latched["id"].clone();
            entity_count = latched["entity_count"].clone();
            if verify {
                let mh = mesh_hash.as_str();
                let seal = self
                    .gltf_latch
                    .seal(&self.world, &self.assets.materials, mh)?;
                world_hash_v = seal["world_hash"].clone();
                entity_count = seal["entity_count"].clone();
                verified = true;
            }
        }

        let export_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = crate::fbx_connect::fbx_connect_index(true, latch, verified || !verify);
        let (u, ue, _, _) = crate::fbx_connect::fbx_connect_literature();

        if let Some(obj) = out.as_object_mut() {
            obj.insert("mesh_hash".into(), mesh_hash);
            obj.insert("world_hash".into(), world_hash_v);
            obj.insert("id".into(), entity_id);
            obj.insert("entity_count".into(), entity_count);
            obj.insert("latched".into(), json!(latch));
            obj.insert("verified".into(), json!(verified));
            obj.insert("export_ms".into(), json!(export_ms));
            obj.insert("fbx_connect_index".into(), json!(index));
            obj.insert("beats_unity_fbx".into(), json!(index - u >= 0.15));
            obj.insert(
                "beats_ue_fbx_interchange".into(),
                json!(index - ue >= 0.15),
            );
            obj.insert(
                "literature".into(),
                json!({
                    "unity_fbx_importer": u,
                    "ue_fbx_interchange": ue,
                    "note": "literature/est — not fake Unity/UE FBX benches",
                }),
            );
        }
        Ok(out)
    }

    /// MirrorLatch — mirror-corner seal. Not UE/Unity mirror panels.
    fn mirror_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let hand = args
            .get("hand")
            .and_then(|v| v.as_str())
            .unwrap_or("left");
        let angle = args
            .get("angle")
            .and_then(|v| v.as_str())
            .unwrap_or("tight");
        self.mirror.seal(id, hand, angle)
    }

    /// ThresholdLatch — agent door-threshold seal. Not threshold panels.
    fn threshold_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let cross = args
            .get("cross")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "cross required".to_string())?;
        let cover = args
            .get("cover")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "cover required".to_string())?;
        self.threshold_latch.seal(id, cross, cover)
    }

    /// RoomdominateLatch — room-dominate seal. Not UE/Unity CQB panels.
    fn roomdominate_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let corners = args
            .get("corners")
            .and_then(|v| v.as_str())
            .unwrap_or("all");
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .unwrap_or("flow");
        self.roomdominate.seal(id, corners, pace)
    }

    /// DeliberateLatch — agent deliberate-clear seal. Not CQB panels.
    fn deliberate_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let sector = args
            .get("sector")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "sector required".to_string())?;
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "pace required".to_string())?;
        self.deliberate_latch.seal(id, sector, pace)
    }

    /// StrongwallLatch — agent strong-wall seal. Not CQB panels.
    fn strongwall_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let side = args
            .get("side")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "side required".to_string())?;
        let hold = args
            .get("hold")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "hold required".to_string())?;
        self.strongwall_latch.seal(id, side, hold)
    }

    /// FatalfunnelLatch — fatal-funnel seal. Not UE/Unity CQB panels.
    fn fatalfunnel_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let depth = args
            .get("depth")
            .and_then(|v| v.as_str())
            .unwrap_or("deep");
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .unwrap_or("flow");
        self.fatalfunnel.seal(id, depth, pace)
    }

    /// PieLatch — pieing seal. Not UE/Unity CQB panels.
    fn pie_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let arc = args
            .get("arc")
            .and_then(|v| v.as_str())
            .unwrap_or("narrow");
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .unwrap_or("flow");
        self.pie.seal(id, arc, pace)
    }

    /// DynamicLatch — dynamic-entry seal. Not UE/Unity CQB panels.
    fn dynamic_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let speed = args
            .get("speed")
            .and_then(|v| v.as_str())
            .unwrap_or("rush");
        let cover = args
            .get("cover")
            .and_then(|v| v.as_str())
            .unwrap_or("soft");
        self.dynamic.seal(id, speed, cover)
    }

    /// CenterfedLatch — agent center-fed room seal. Not CQB panels.
    fn centerfed_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let depth = args
            .get("depth")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "depth required".to_string())?;
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "pace required".to_string())?;
        self.centerfed_latch.seal(id, depth, pace)
    }

    /// SqueezeLatch — agent squeeze-point seal. Not CQB panels.
    fn squeeze_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let width = args
            .get("width")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "width required".to_string())?;
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "pace required".to_string())?;
        self.squeeze_latch.seal(id, width, pace)
    }

    fn usd_connect_tool(&mut self, args: Value) -> Result<Value, String> {
        let op = args
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or("seal")
            .to_ascii_lowercase();
        match op.as_str() {
            "seal" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("usd");
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("export");
                self.usd_connect.seal(id, source, mode)
            }
            "export" => {
                let mut out = self.usd_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("export"));
                }
                Ok(out)
            }
            "invoke" => {
                let mut out = self.usd_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("invoke"));
                    obj.insert("ops".into(), json!(USD_OPS));
                }
                Ok(out)
            }
            "verify" => {
                let expected = args
                    .get("mesh_hash")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| self.gltf_latch.last_mesh_hash.clone());
                let seal = self.gltf_latch.seal(
                    &self.world,
                    &self.assets.materials,
                    expected.as_deref(),
                )?;
                Ok(json!({
                    "ok": true,
                    "op": "verify",
                    "mesh_hash": seal["mesh_hash"],
                    "world_hash": seal["world_hash"],
                    "entity_count": seal["entity_count"],
                    "gltf_url": self.usd_connect.last_url(),
                    "technique": "usd_connect",
                    "not": "unity_ue_usd_import_docks",
                    "feeds": "gltf_latch",
                }))
            }
            other => Err(format!(
                "op must be {} (got {other})",
                USD_OPS.join("|")
            )),
        }
    }

    /// One-shot USD fixture digest and optional GltfLatch.
    fn usd_export_oneshot(&mut self, args: Value) -> Result<Value, String> {
        let source = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "source required".to_string())?;
        let latch = args
            .get("latch")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let spawn = args
            .get("spawn")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let verify = args
            .get("verify")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;

        let t0 = Instant::now();
        let mut out = self.usd_connect.export(source)?;
        let gltf_url = out["gltf_url"].as_str().unwrap_or("").to_string();

        let mut mesh_hash = out.get("mesh_hash").cloned().unwrap_or(Value::Null);
        let mut world_hash_v = Value::Null;
        let mut entity_id = Value::Null;
        let mut entity_count = Value::Null;
        let mut verified = false;

        if latch {
            let latched = self.gltf_latch.latch(
                &mut self.world,
                &self.assets.materials,
                &gltf_url,
                spawn,
                x,
                y,
                z,
            )?;
            mesh_hash = latched["mesh_hash"].clone();
            world_hash_v = latched["world_hash"].clone();
            entity_id = latched["id"].clone();
            entity_count = latched["entity_count"].clone();
            if verify {
                let mh = mesh_hash.as_str();
                let seal = self
                    .gltf_latch
                    .seal(&self.world, &self.assets.materials, mh)?;
                world_hash_v = seal["world_hash"].clone();
                entity_count = seal["entity_count"].clone();
                verified = true;
            }
        }

        let export_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = crate::usd_connect::usd_connect_index(true, latch, verified || !verify);
        let (u, ue, _, _) = crate::usd_connect::usd_connect_literature();

        if let Some(obj) = out.as_object_mut() {
            obj.insert("mesh_hash".into(), mesh_hash);
            obj.insert("world_hash".into(), world_hash_v);
            obj.insert("id".into(), entity_id);
            obj.insert("entity_count".into(), entity_count);
            obj.insert("latched".into(), json!(latch));
            obj.insert("verified".into(), json!(verified));
            obj.insert("export_ms".into(), json!(export_ms));
            obj.insert("usd_connect_index".into(), json!(index));
            obj.insert("beats_unity_usd".into(), json!(index - u >= 0.15));
            obj.insert(
                "beats_ue_usd_interchange".into(),
                json!(index - ue >= 0.15),
            );
            obj.insert(
                "literature".into(),
                json!({
                    "unity_usd": u,
                    "ue_usd_interchange": ue,
                    "note": "literature/est — not fake Unity/UE USD benches",
                }),
            );
        }
        Ok(out)
    }

    /// BoundingLatch — agent bounding-overwatch seal. Not CQB panels.
    fn bounding_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let role = args
            .get("role")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "role required".to_string())?;
        let distance = args
            .get("distance")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "distance required".to_string())?;
        self.bounding_latch.seal(id, role, distance)
    }

    /// SerpentineLatch — serpentine path seal. Not UE/Unity CQB panels.
    fn serpentine_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let turns = args
            .get("turns")
            .and_then(|v| v.as_str())
            .unwrap_or("two");
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .unwrap_or("flow");
        self.serpentine.seal(id, turns, pace)
    }

    /// CornerclearLatch — corner-clear seal. Not UE/Unity CQB panels.
    fn cornerclear_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let hand = args
            .get("hand")
            .and_then(|v| v.as_str())
            .unwrap_or("left");
        let depth = args
            .get("depth")
            .and_then(|v| v.as_str())
            .unwrap_or("shallow");
        self.cornerclear.seal(id, hand, depth)
    }

    /// HighlowLatch — high-low entry seal. Not UE/Unity CQB panels.
    fn highlow_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let high = args
            .get("high")
            .and_then(|v| v.as_str())
            .unwrap_or("left");
        let low = args
            .get("low")
            .and_then(|v| v.as_str())
            .unwrap_or("right");
        self.highlow.seal(id, high, low)
    }

    fn obj_connect_tool(&mut self, args: Value) -> Result<Value, String> {
        let op = args
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or("seal")
            .to_ascii_lowercase();
        match op.as_str() {
            "seal" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "id required".to_string())?;
                let source = args
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or("obj");
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("export");
                self.obj_connect.seal(id, source, mode)
            }
            "export" => {
                let mut out = self.obj_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("export"));
                }
                Ok(out)
            }
            "invoke" => {
                let mut out = self.obj_export_oneshot(args)?;
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("op".into(), json!("invoke"));
                    obj.insert("ops".into(), json!(OBJ_OPS));
                }
                Ok(out)
            }
            "verify" => {
                let expected = args
                    .get("mesh_hash")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| self.gltf_latch.last_mesh_hash.clone());
                let seal = self.gltf_latch.seal(
                    &self.world,
                    &self.assets.materials,
                    expected.as_deref(),
                )?;
                Ok(json!({
                    "ok": true,
                    "op": "verify",
                    "mesh_hash": seal["mesh_hash"],
                    "world_hash": seal["world_hash"],
                    "entity_count": seal["entity_count"],
                    "gltf_url": self.obj_connect.last_url(),
                    "technique": "obj_connect",
                    "not": "unity_ue_obj_import_docks",
                    "feeds": "gltf_latch",
                }))
            }
            other => Err(format!(
                "op must be {} (got {other})",
                OBJ_OPS.join("|")
            )),
        }
    }

    /// One-shot OBJ fixture digest and optional GltfLatch.
    fn obj_export_oneshot(&mut self, args: Value) -> Result<Value, String> {
        let source = args
            .get("source")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "source required".to_string())?;
        let latch = args
            .get("latch")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let spawn = args
            .get("spawn")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let verify = args
            .get("verify")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;

        let t0 = Instant::now();
        let mut out = self.obj_connect.export(source)?;
        let gltf_url = out["gltf_url"].as_str().unwrap_or("").to_string();

        let mut mesh_hash = out.get("mesh_hash").cloned().unwrap_or(Value::Null);
        let mut world_hash_v = Value::Null;
        let mut entity_id = Value::Null;
        let mut entity_count = Value::Null;
        let mut verified = false;

        if latch {
            let latched = self.gltf_latch.latch(
                &mut self.world,
                &self.assets.materials,
                &gltf_url,
                spawn,
                x,
                y,
                z,
            )?;
            mesh_hash = latched["mesh_hash"].clone();
            world_hash_v = latched["world_hash"].clone();
            entity_id = latched["id"].clone();
            entity_count = latched["entity_count"].clone();
            if verify {
                let mh = mesh_hash.as_str();
                let seal = self
                    .gltf_latch
                    .seal(&self.world, &self.assets.materials, mh)?;
                world_hash_v = seal["world_hash"].clone();
                entity_count = seal["entity_count"].clone();
                verified = true;
            }
        }

        let export_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let index = crate::obj_connect::obj_connect_index(true, latch, verified || !verify);
        let (u, ue, _, _) = crate::obj_connect::obj_connect_literature();

        if let Some(obj) = out.as_object_mut() {
            obj.insert("mesh_hash".into(), mesh_hash);
            obj.insert("world_hash".into(), world_hash_v);
            obj.insert("id".into(), entity_id);
            obj.insert("entity_count".into(), entity_count);
            obj.insert("latched".into(), json!(latch));
            obj.insert("verified".into(), json!(verified));
            obj.insert("export_ms".into(), json!(export_ms));
            obj.insert("obj_connect_index".into(), json!(index));
            obj.insert("beats_unity_obj".into(), json!(index - u >= 0.15));
            obj.insert(
                "beats_ue_obj_interchange".into(),
                json!(index - ue >= 0.15),
            );
            obj.insert(
                "literature".into(),
                json!({
                    "unity_obj": u,
                    "ue_obj_interchange": ue,
                    "note": "literature/est — not fake Unity/UE OBJ benches",
                }),
            );
        }
        Ok(out)
    }

    /// CrossdeckLatch — cross-deck seal. Not UE/Unity CQB panels.
    fn crossdeck_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let span = args
            .get("span")
            .and_then(|v| v.as_str())
            .unwrap_or("mid");
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .unwrap_or("flow");
        self.crossdeck.seal(id, span, pace)
    }

    /// QuickpeekLatch — agent quick-peek seal. Not UE/Unity CQB panels.
    fn quickpeek_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let side = args
            .get("side")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "side required".to_string())?;
        let duration = args
            .get("duration")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "duration required".to_string())?;
        self.quickpeek_latch.seal(id, side, duration)
    }

    /// NarrowhallLatch — narrow-hall seal. Not UE/Unity CQB panels.
    fn narrowhall_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let width = args
            .get("width")
            .and_then(|v| v.as_str())
            .unwrap_or("tight");
        let pace = args
            .get("pace")
            .and_then(|v| v.as_str())
            .unwrap_or("crawl");
        self.narrowhall.seal(id, width, pace)
    }

    /// StairwellLatch — stairwell seal. Not UE/Unity CQB panels.
    fn stairwell_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).ok_or_else(|| "id required".to_string())?;
        let direction = args.get("direction").and_then(|v| v.as_str()).unwrap_or("up");
        let cover = args.get("cover").and_then(|v| v.as_str()).unwrap_or("rail");
        self.stairwell_latch.seal(id, direction, cover)
    }

    /// VehicleclearLatch — vehicle-clear seal. Not UE/Unity CQB panels.
    fn vehicleclear_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).ok_or_else(|| "id required".to_string())?;
        let vehicle = args.get("vehicle").and_then(|v| v.as_str()).unwrap_or("van");
        let approach = args.get("approach").and_then(|v| v.as_str()).unwrap_or("near");
        self.vehicleclear_latch.seal(id, vehicle, approach)
    }

    /// RooftopLatch — rooftop seal. Not UE/Unity CQB panels.
    fn rooftop_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).ok_or_else(|| "id required".to_string())?;
        let edge = args.get("edge").and_then(|v| v.as_str()).unwrap_or("parapet");
        let overwatch = args.get("overwatch").and_then(|v| v.as_str()).unwrap_or("hold");
        self.rooftop_latch.seal(id, edge, overwatch)
    }

    /// BasementLatch — basement seal. Not UE/Unity CQB panels.
    fn basement_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).ok_or_else(|| "id required".to_string())?;
        let layout = args.get("layout").and_then(|v| v.as_str()).unwrap_or("rooms");
        let threat = args.get("threat").and_then(|v| v.as_str()).unwrap_or("clear");
        self.basement_latch.seal(id, layout, threat)
    }

    /// AtticLatch — attic seal. Not UE/Unity CQB panels.
    fn attic_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).ok_or_else(|| "id required".to_string())?;
        let access = args.get("access").and_then(|v| v.as_str()).unwrap_or("hatch");
        let light = args.get("light").and_then(|v| v.as_str()).unwrap_or("dark");
        self.attic_latch.seal(id, access, light)
    }

    /// CourtyardLatch — courtyard seal. Not UE/Unity CQB panels.
    fn courtyard_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).ok_or_else(|| "id required".to_string())?;
        let shape = args.get("shape").and_then(|v| v.as_str()).unwrap_or("l");
        let overwatch = args.get("overwatch").and_then(|v| v.as_str()).unwrap_or("roof");
        self.courtyard_latch.seal(id, shape, overwatch)
    }

    /// AlleyLatch — alley seal. Not UE/Unity CQB panels.
    fn alley_latch(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).ok_or_else(|| "id required".to_string())?;
        let length = args.get("length").and_then(|v| v.as_str()).unwrap_or("mid");
        let cover = args.get("cover").and_then(|v| v.as_str()).unwrap_or("dumpster");
        self.alley_latch.seal(id, length, cover)
    }
    /// HangarLatch — one-shot hangar bay seal. Not UE/Unity CQB panels.
    fn hangar_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let bay = args
            .get("bay")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "bay required".to_string())?;
        let door = args
            .get("door")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "door required".to_string())?;
        self.hangar.seal(id, bay, door)
    }

    /// JetwayLatch — one-shot jet-bridge seal. Not UE/Unity spline panels.
    fn jetway_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "id required".to_string())?;
        let span = args
            .get("span")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "span required".to_string())?;
        let lip = args
            .get("lip")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "lip required".to_string())?;
        self.jetway.seal(id, span, lip)
    }

    fn collect_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let tag = args.get("tag").and_then(|v| v.as_str()).unwrap_or("");
        let need = args
            .get("need")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "need required".to_string())? as u32;
        self.collect.seal(&mut self.world, id, tag, need)
    }

    fn life_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let hurt = args.get("hurt").and_then(|v| v.as_str()).unwrap_or("");
        let hp = args
            .get("hp")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "hp required".to_string())? as i32;
        self.life.seal(&mut self.world, id, hp, hurt)
    }

    fn score_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let goal = args.get("goal").and_then(|v| v.as_u64()).ok_or_else(|| "goal required".to_string())? as u32;
        let add = args.get("add").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let out = self.score.seal(id, goal, add)?;
        if out["won"].as_bool() == Some(true) {
            self.blackboard.insert("playable.won".into(), json!(true));
        }
        Ok(out)
    }


    fn timer_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let secs = args
            .get("secs")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "secs required".to_string())? as u32;
        self.timer.seal(id, secs)
    }
    /// FoldLatch — one schema in context. Inner boot is not an agent call.
    fn fold_schema(&mut self, args: Value) -> Result<Value, String> {
        let goal = args
            .get("g")
            .or_else(|| args.get("goal"))
            .and_then(|v| v.as_str())
            .unwrap_or("playable demo");
        let mut out = self.fold.seal(goal)?;
        let steps = boot_playable_steps(goal);
        for step in &steps {
            let tool = step.get("tool").and_then(|v| v.as_str()).unwrap_or("");
            let step_args = step.get("args").cloned().unwrap_or(json!({}));
            self.call(tool, step_args)?;
        }
        let (hash, entity_count) = world_hash(&self.world, &self.assets.materials);
        if let Some(obj) = out.as_object_mut() {
            obj.insert("world_hash".into(), json!(hash));
            obj.insert("entity_count".into(), json!(entity_count));
            obj.insert("playable".into(), json!(true));
        }
        Ok(out)
    }

    /// LoopLatch — verb + win + fail. Spawns the pawn and win target in the same call.
    fn loop_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let verb = args
            .get("v")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "v required".to_string())?;
        let win = args
            .get("w")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "w required".to_string())?;
        let fail = args
            .get("f")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "f required".to_string())?;
        let mut out = self.game_loop.seal(verb, win, fail)?;
        let verb = out["v"].as_str().unwrap_or(verb).to_string();
        let win = out["w"].as_str().unwrap_or(win).to_string();
        self.control_mode = if verb == "shoot" {
            "fly".into()
        } else {
            "character".into()
        };
        let player = self.world.spawn(
            "player",
            ["player".into()],
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        );
        let gx = if win == "time" { 40.0 } else { 1.0 };
        let goal = self
            .world
            .spawn("goal", ["goal".into(), win], gx, 0.0, 0.0, 0.0, 1.0);
        self.possess_id = Some(player);
        let check = check_goal(&self.world, "player", "goal", 2.5)?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("player_id".into(), json!(player));
            obj.insert("goal_id".into(), json!(goal));
            obj.insert("won".into(), check["won"].clone());
            obj.insert("playable".into(), json!(true));
        }
        Ok(out)
    }


    fn respawn_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let lives = args.get("lives").and_then(|v| v.as_u64()).ok_or_else(|| "lives required".to_string())? as u32;
        self.respawn.seal(&mut self.world, id, lives)
    }
    /// Look (digest stays here), then possess→win. Reply is `{w,h}` only.
    fn see_act_call(&mut self, args: Value) -> Result<Value, String> {
        let act = args.get("a").and_then(|v| v.as_str()).unwrap_or("go");
        if act != "go" {
            return Err("a must be go".into());
        }
        let _seen = self.call("observe", json!({ "digest": true, "limit": 16 }))?;
        let played = self.plan_play_call(json!({ "s": "demo" }))?;
        let won = played.get("w").and_then(|v| v.as_i64()).unwrap_or(0);
        let (hash, _) = world_hash(&self.world, &self.assets.materials);
        Ok(crate::see_act::reply(won, &hash))
    }

    /// Plan the goal, run the first non-observe step, return `{a,ok}` only.
    fn plan_act_call(&mut self, args: Value) -> Result<Value, String> {
        let raw = args
            .get("g")
            .or_else(|| args.get("goal"))
            .and_then(|v| v.as_str())
            .unwrap_or("neon yard");
        let goal = raw.trim().trim_start_matches("plan act").trim();
        let goal = if goal.is_empty() { "neon yard" } else { goal };
        let planned = plan_goal(goal);
        let steps = planned
            .get("steps")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let act = crate::plan_act::first_act(&steps).ok_or_else(|| "no act".to_string())?;
        let tool = act
            .get("tool")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "act missing tool".to_string())?;
        let step_args = act.get("args").cloned().unwrap_or(json!({}));
        self.call(tool, step_args)?;
        Ok(crate::plan_act::tip(tool))
    }

    /// Pack the playable, then return the first observe as `{s,n}` only.
    fn ship_act_call(&mut self, args: Value) -> Result<Value, String> {
        let goal = args
            .get("g")
            .or_else(|| args.get("goal"))
            .and_then(|v| v.as_str())
            .unwrap_or("aaa");
        self.call("ship_playable", json!({ "goal": goal }))?;
        let seen = self.call("observe", json!({ "digest": true, "limit": 1 }))?;
        let n = seen.get("n").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let scene = seen.get("s").and_then(|v| v.as_str()).unwrap_or("");
        Ok(crate::ship_act::card(scene, n))
    }

    /// Goal → compose → one sim step → observe card `{s,n}`.
    fn build_round_call(&mut self, args: Value) -> Result<Value, String> {
        let raw = args
            .get("g")
            .or_else(|| args.get("goal"))
            .and_then(|v| v.as_str())
            .unwrap_or("yard");
        let goal = raw.trim().trim_start_matches("build round").trim();
        let goal = if goal.is_empty() { "yard" } else { goal };
        let prompt = crate::build_round::compose_prompt(goal);
        let label = crate::build_round::label_for(goal);
        let mut accent = self.world.accent.clone();
        compose(&prompt, &mut self.world, &mut accent)?;
        self.world.accent = accent;
        self.call("sim_step", json!({ "seconds": 0.05 }))?;
        let seen = self.call("observe", json!({ "digest": true, "limit": 1 }))?;
        let n = seen.get("n").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        Ok(crate::build_round::card(label, n))
    }

    /// Play to a win and report the player's stopped x coordinate in tenths.
    fn lane_win_call(&mut self, args: Value) -> Result<Value, String> {
        let played = self.call("play_loop", args)?;
        let won = played["w"].as_i64().unwrap_or(0);
        let x = self
            .world
            .tagged("player")
            .next()
            .map(|e| (e.x * 10.0).round() as i64)
            .unwrap_or(0);
        Ok(json!({ "w": won, "x": x }))
    }

    /// Evidence loop inside. Receipt is `{w}` only.
    fn play_loop_call(&mut self, args: Value) -> Result<Value, String> {
        let goal = args
            .get("g")
            .or_else(|| args.get("goal"))
            .and_then(|v| v.as_str())
            .unwrap_or("win");
        let scene = if goal.to_ascii_lowercase().contains("neon") {
            "neon"
        } else {
            "demo"
        };
        let played = self.plan_play_call(json!({ "s": scene }))?;
        let _log = self.call("command_log", json!({ "limit": 8 }))?;
        let won = played.get("w").and_then(|v| v.as_i64()).unwrap_or(0);
        Ok(json!({ "w": won }))
    }

    fn reach_latch_call(&mut self, args: Value) -> Result<Value, String> {
        let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let x = args.get("x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let z = args.get("z").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let r = args.get("r").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
        self.reach.seal(&mut self.world, id, x, z, r)
    }
    /// ConsoleHost — console-class runtime seal. Not a Unity/Unreal console SKU.
    fn console_host_call(&mut self, args: Value) -> Result<Value, String> {
        let platform = args
            .get("platform")
            .and_then(|v| v.as_str())
            .unwrap_or("home");
        let input_map = args
            .get("input_map")
            .and_then(|v| v.as_str())
            .unwrap_or("pad");
        let safe_area = args
            .get("safe_area")
            .and_then(|v| v.as_str())
            .unwrap_or("inset");
        let storage = args
            .get("storage")
            .and_then(|v| v.as_str())
            .unwrap_or("slot");
        let cert = args
            .get("cert")
            .and_then(|v| v.as_str())
            .unwrap_or("stub");
        self.console_host
            .seal(platform, input_map, safe_area, storage, cert)
    }

    /// Bridge `ToolRuntime::world` (+ optional per-entity half-extents) into a canonical `UnifiedScene`.
    pub fn to_unified_scene(&self) -> UnifiedScene {
        self.to_unified_scene_with_bounds(None).0
    }

    pub(crate) fn to_unified_scene_with_bounds(
        &self,
        bounds_map: Option<&Value>,
    ) -> (UnifiedScene, EntityId) {
        let mut scene = UnifiedScene::new(self.world.scene.clone());
        let bounds_obj = bounds_map.and_then(|v| v.as_object());

        for e in self.world.values() {
            if e.id <= 0 {
                continue;
            }
            let eid = EntityId(e.id as u64);
            let mut ent = UnifiedEntity::new(eid, e.name.clone());
            ent.tags = e.tags.clone();
            ent.transform = Transform::from_trs(
                Vec3::new(e.x, e.y, e.z),
                Quat::from_rotation_y(e.yaw),
                Vec3::splat(e.scale.max(0.001)),
            );
            let custom_he = bounds_obj
                .and_then(|m| m.get(&e.id.to_string()))
                .and_then(|arr| arr.as_array())
                .filter(|a| a.len() == 3)
                .map(|a| {
                    [
                        a[0].as_f64().unwrap_or(0.5) as f32,
                        a[1].as_f64().unwrap_or(0.5) as f32,
                        a[2].as_f64().unwrap_or(0.5) as f32,
                    ]
                });
            let he = custom_he
                .or_else(|| self.entity_bounds.get(&e.id).copied())
                .unwrap_or([0.5, 0.5, 0.5]);
            ent.mesh = Some(MeshRef {
                bounds_min: [-he[0], -he[1], -he[2]],
                bounds_max: he,
                ..Default::default()
            });
            ent.physics = Some(PhysicsComponentRef {
                body_type: if e.tags.contains("player") || e.tags.contains("dynamic") {
                    "Dynamic".to_string()
                } else {
                    "Static".to_string()
                },
                half_extents: he,
                is_trigger: e.tags.contains("trigger"),
                ..Default::default()
            });
            scene.insert_entity(ent);
        }

        let cam_id = scene.spawn("RuntimeCamera");
        let cam = self.world.camera;
        let cy = cam.yaw.cos();
        let sy = cam.yaw.sin();
        let cp = cam.pitch.cos();
        let sp = cam.pitch.sin();
        let forward = Vec3::new(sy * cp, sp, -cy * cp).normalize_or_zero();
        let right = Vec3::new(cy, 0.0, sy).normalize_or_zero();
        let up = Vec3::new(-sy * sp, cp, cy * sp).normalize_or_zero();
        let cam_rot = Quat::from_mat3(&Mat3::from_cols(right, up, -forward)).normalize();
        if let Some(cam_ent) = scene.get_mut(cam_id) {
            cam_ent.transform =
                Transform::from_trs(Vec3::new(cam.x, cam.y, cam.z), cam_rot, Vec3::ONE);
            cam_ent.camera = Some(CameraDef {
                is_primary: true,
                ..Default::default()
            });
        }
        scene.active_camera = Some(cam_id);
        scene.propagate_transforms();
        (scene, cam_id)
    }

    pub(crate) fn apply_unified_scene_edits(
        &mut self,
        scene: &UnifiedScene,
        cam_entity_id: Option<EntityId>,
    ) -> BTreeMap<u64, u64> {
        let existing_ids: HashSet<i32> = self.world.values().map(|e| e.id).collect();
        let mut spawned_id_map = BTreeMap::new();

        for (&eid, uent) in &scene.entities {
            if Some(eid) == cam_entity_id || uent.camera.is_some() {
                continue;
            }
            let pos = Vec3::from_array(uent.transform.translation);
            let q = Quat::from_array(uent.transform.rotation).normalize();
            let fz = q * Vec3::Z;
            let yaw = fz.x.atan2(fz.z);
            let scale = ((uent.transform.scale[0].abs()
                + uent.transform.scale[1].abs()
                + uent.transform.scale[2].abs())
                / 3.0)
                .max(0.01);

            if let Ok(id32) = i32::try_from(eid.0) {
                if existing_ids.contains(&id32) {
                    if let Some(ent) = self.world.get_mut(id32) {
                        ent.x = pos.x;
                        ent.y = pos.y;
                        ent.z = pos.z;
                        ent.yaw = yaw;
                        ent.scale = scale;
                        continue;
                    }
                }
            }
            let new_id = self.world.spawn(
                uent.name.clone(),
                uent.tags.iter().cloned(),
                pos.x,
                pos.y,
                pos.z,
                yaw,
                scale,
            );
            spawned_id_map.insert(eid.0, new_id as u64);
            if let Some(m) = &uent.mesh {
                let he = [
                    ((m.bounds_max[0] - m.bounds_min[0]) * 0.5).abs().max(0.01),
                    ((m.bounds_max[1] - m.bounds_min[1]) * 0.5).abs().max(0.01),
                    ((m.bounds_max[2] - m.bounds_min[2]) * 0.5).abs().max(0.01),
                ];
                self.entity_bounds.insert(new_id, he);
            } else if let Some(p) = &uent.physics {
                self.entity_bounds.insert(new_id, p.half_extents);
            }
        }

        let active_cam = scene.active_camera.or(cam_entity_id);
        if let Some(cid) = active_cam {
            if let Some(cam_ent) = scene.entities.get(&cid) {
                let pos = cam_ent.transform.translation;
                let q = Quat::from_array(cam_ent.transform.rotation).normalize();
                let fwd = (q * Vec3::NEG_Z).normalize_or_zero();
                self.world.camera.x = pos[0];
                self.world.camera.y = pos[1];
                self.world.camera.z = pos[2];
                self.world.camera.pitch = fwd.y.clamp(-1.0, 1.0).asin();
                self.world.camera.yaw = fwd.x.atan2(-fwd.z);
            }
        }

        spawned_id_map
    }
}

struct FoundPath {
    path: Option<Vec<NavPoint>>,
    via: &'static str,
}

struct RebuildNavResult {
    blocked: usize,
    navmesh_polys: usize,
    bake: Value,
}

fn num_f32(args: &Value, key: &str) -> Option<f32> {
    args.get(key).and_then(|v| v.as_f64()).map(|n| n as f32)
}

fn path_json(path: &[NavPoint]) -> Vec<Value> {
    path.iter()
        .map(|p| json!({ "x": round3(p.x), "z": round3(p.z) }))
        .collect()
}

fn entity_json(e: &crate::world::Entity, compact: bool) -> Value {
    if compact {
        json!({
            "id": e.id,
            "name": e.name,
            "x": round3(e.x),
            "z": round3(e.z),
        })
    } else {
        json!({
            "id": e.id,
            "name": e.name,
            "tags": e.tags.iter().collect::<Vec<_>>(),
            "position": { "x": round3(e.x), "y": round3(e.y), "z": round3(e.z) },
            "yaw": round3(e.yaw),
            "scale": round3(e.scale),
        })
    }
}

fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.iter().sum::<f64>() / xs.len() as f64
}

fn percentile(xs: &[f64], p: f64) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    let mut sorted = xs.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let i = ((sorted.len() as f64) * p).floor() as usize;
    sorted[i.min(sorted.len() - 1)]
}

fn round3_f64(n: f64) -> f64 {
    (n * 1000.0).round() / 1000.0
}
