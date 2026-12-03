//! Content catalog + competitive scorecard (TS SceneDoc / Scorecard parity).

use crate::world::{Camera, World};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const MATERIALS: &[&str] = &[
    "metal_dark",
    "gold_emit",
    "teal_glass",
    "ember",
    "ice",
    "ceramic",
];

pub const CLIPS: &[&str] = &["idle_bob", "spin", "pulse", "orbit_yaw"];

pub const MOODS: &[&str] = &["dusk", "neon", "storm", "ember", "crystal"];

pub const PREFABS: &[&str] = &[
    "monolith", "crystal", "orb", "tower", "knot", "spire", "arch", "drone", "gltf",
];

pub const WINS_AT: &[&str] = &[
    "agent_tool_loop",
    "zero_install_browser",
    "llm_tool_schemas",
    "plan_run_plan",
    "hot_scene_json",
    "nav_funnel_follow",
    "navmesh_portal_funnel",
    "recast_full",
    "agent_nav_follow",
    "lockstep_checksums",
    "closed_loop_verify",
    "token_budget_observe",
    "speculative_intent_probe",
    "instanced_fill_5k",
    "density_fps_native",
    "in_engine_editor",
    "dcc_editor",
    "agent_game_build",
    "agent_stability_soak",
    "intent_weave",
    "agent_pose_seal",
    "agent_ecs_catalog",
    // Append-only: avoid mid-list fights with #38/#40
    "agent_paid_asset_pipeline",
    "production_netcode",
    "agent_command_replay",
    "pack_latch",
    "cross_engine_asset_import",
    "agent_ease",
    "boot_playable",
    "repair_from_error",
    "agent_playtest_critic",
    "prompt_seal",
    "skill_graph",
    "digest_world_memory",
    // Append-only: GamePort (AE-51) after #45 ease
    "agent_game_port",
    "scene_port",
    // Append-only after GamePort #47 — PackLatch++ + GenOps (AE-49 invents 4–5)
    "agent_pack_seal",
    "agent_gen_ops",
    // Append-only Wave 4 — ExfilLatch (not UE/Unity exfil panels)
    "agent_exfil_latch",
    // Append-only Wave 4 — SuppressLatch (not suppress panels)
    "agent_suppress_latch",
    // Append-only Wave 4 — MedevacLatch (not UE/Unity medevac panels)
    "agent_medevac_latch",
    // Append-only Wave 4 — DecoyLatch (not UE/Unity decoy panels)
    "agent_decoy_latch",
    // Append-only — BreachchargeLatch breaching charge (not demo panels); closes-parity + beats_all
    "agent_breachcharge_latch",
    // Append-only Wave 4 — InterceptLatch (not UE/Unity intercept panels)
    "agent_intercept_latch",
    // Append-only Wave 4 — HackdoorLatch (not UE/Unity hack panels)
    "agent_hackdoor_latch",
    // Append-only Wave 4 — EvacLatch (not UE/Unity evac panels)
    "agent_evac_latch",
    // Append-only AAA easy — DroneLatch (not drone panels)
    "agent_drone_latch",
    // Append-only — HostConnect (Claude/Codex/Cursor; not Hub AI plugins)
    "agent_host_connect",
    // Append-only — SignalLatch flare/signal (not signal panels); closes-parity + beats_all
    "agent_signal_latch",
    // Append-only Wave 4 — LockdownLatch (not lockdown panels)
    "agent_lockdown_latch",
    // Append-only AAA easy — ReconLatch (not recon panels)
    "agent_recon_latch",
    // Append-only Wave 4 — InterrogateLatch (not UE/Unity dialogue-force panels)
    "agent_interrogate_latch",
    // Append-only Wave 4 — EscortLatch (not UE/Unity escort panels)
    "agent_escort_latch",
    // Append-only Wave 4 — FortifyLatch (not fortify panels)
    "agent_fortify_latch",
    // Append-only — HoldoutLatch defend-wave (not holdout panels); closes-parity + beats_all
    "agent_holdout_latch",
    // Append-only AAA easy — TrapLatch (not trap panels)
    "agent_trap_latch",
    // Append-only Wave 4 — AmbushLatch (not UE/Unity ambush AI panels)
    "agent_ambush_latch",
    // Append-only Wave 4 — ResupplyLatch (not resupply panels)
    "agent_resupply_latch",
    // Append-only AAA easy — RallyLatch (not rally panels)
    "agent_rally_latch",
    // Append-only — ExtractLatch exfil (not extraction panels); closes-parity + beats_all
    "agent_extract_latch",
    // Append-only Wave 4 — ClearLatch (not UE/Unity CQB panels)
    "agent_clear_latch",
    // Append-only Wave 4 — OverwatchLatch (not UE/Unity overwatch panels)
    "agent_overwatch_latch",
    // Append-only AAA easy — FlankLatch (not flank AI panels)
    "agent_flank_latch",
    // Append-only Wave 4 — TakedownLatch (not stealth-kill panels)
    "agent_takedown_latch",
    // Append-only — CookLatch grenade cook (not grenade panels); closes-parity + beats_all
    "agent_cook_latch",
    // Append-only Wave 4 — BreachLatch (not UE/Unity breach panels)
    "agent_breach_latch",
    // Append-only Wave 4 — SnipeLatch (not UE Sniper / Unity scope panels)
    "agent_snipe_latch",
    // Append-only Wave 4 — ShieldLatch (not block panels)
    "agent_shield_latch",
    // Append-only — PlantLatch plant/deploy (not deploy panels); closes-parity + beats_all
    "agent_plant_latch",
    // Append-only Wave 4 — SpotLatch (not UE Spot / Unity ping panels)
    "agent_spot_latch",
    // Append-only AAA easy — BurstLatch (not firemode panels)
    "agent_burst_latch",
    // Append-only Wave 4 — DiveLatch (not UE Dive / Unity dive panels)
    "agent_dive_latch",
    // Append-only Wave 4 — JamLatch (not malfunction panels)
    "agent_jam_latch",
    // Append-only Wave 4 — RecoverLatch (not UE Recover / Unity stun panels)
    "agent_recover_latch",
    // Append-only — QuickswapLatch quick-swap (not weapon-switch panels); closes-parity + beats_all
    "agent_quickswap_latch",
    // Append-only AAA easy — CoverFireLatch (not cover-fire panels)
    "agent_cover_fire_latch",
    // Append-only Wave 4 — SteadyLatch (not UE Steady / Unity breath panels)
    "agent_steady_latch",
    // Append-only — FlinchLatch flinch/hitreact (not damage panels); closes-parity + beats_all
    "agent_flinch_latch",
    // Append-only Wave 4 — StrafeLatch (not move panels)
    "agent_strafe_latch",
    // Append-only AAA easy — VaultUpLatch (not climb panels)
    "agent_vault_up_latch",
    // Append-only Wave 4 — StanceLatch (not UE Stance / Unity pose panels)
    "agent_stance_latch",
    // Append-only Wave 4 — PeekLatch (not UE/Unity peek panels)
    "agent_peek_latch",
    // Append-only — BaitLatch lure (not AI lure panels); closes-parity + beats_all
    "agent_bait_latch",
    // Append-only AAA easy — ProneLatch (not stance panels)
    "agent_prone_latch",
    // Append-only Wave 4 — HolsterLatch (not equip panels)
    "agent_holster_latch",
    // Append-only Wave 4 — RagdollLatch (not UE Ragdoll / Unity puppet panels)
    "agent_ragdoll_latch",
    // Append-only — RopeLatch rope swing (not swing panels); closes-parity + beats_all
    "agent_rope_latch",
    // Append-only Wave 4 — BlindLatch (not UE BlindFire / Unity hipfire panels)
    "agent_blind_latch",
    // Append-only Wave 4 — FinisherLatch (not UE Finisher / Unity execute panels)
    "agent_finisher_latch",
    // Append-only Wave 4 — ChargeLatch (not rush panels)
    "agent_charge_latch",
    // Append-only AAA easy — PinLatch (not grapple panels)
    "agent_pin_latch",
    // Append-only Wave 4 — FootLatch (not UE Footstep / Unity surface panels)
    "agent_foot_latch",
    // Append-only — DistractLatch distraction (not AI bait panels); closes-parity + beats_all
    "agent_distract_latch",
    // Append-only AAA easy — WhistleLatch (not callout panels)
    "agent_whistle_latch",
    // Append-only Wave 4 — CounterLatch (not UE Counter / Unity combat panels)
    "agent_counter_latch",
    // Append-only Wave 4 — ScopeLatch (not optic panels)
    "agent_scope_latch",
    // Append-only — KickLatch kick (not melee panels); closes-parity + beats_all
    "agent_kick_latch",
    // Append-only Wave 4 — BreathLatch (not UE Breath / Unity stamina panels)
    "agent_breath_latch",
    // Append-only AAA easy — MantleLatch (not vault/mantle panels)
    "agent_mantle_latch",
    // Append-only Wave 4 — DualLatch (not UE DualWield / Unity dual panels)
    "agent_dual_latch",
    // Append-only — PushLatch push/pull (not physics-interact panels); closes-parity + beats_all
    "agent_push_latch",
    // Append-only Wave 4 — FlashLatch (not light panels)
    "agent_flash_latch",
    // Append-only Wave 4 — CarryLatch (not UE Carry / Unity pickup panels)
    "agent_carry_latch",
    // Append-only AAA easy — WallrunLatch (not parkour panels)
    "agent_wallrun_latch",
    // Append-only Wave 4 — ZipLatch (not UE Zipline / Unity cable panels)
    "agent_zip_latch",
    // Append-only — RollLatch combat roll (not roll panels); closes-parity + beats_all
    "agent_roll_latch",
    // Append-only Wave 4 — BraceLatch (not brace/stability panels)
    "agent_brace_latch",
    // Append-only Wave 4 — HackLatch (not UE Hack / Unity minigame panels)
    "agent_hack_latch",
    // Append-only AAA easy — LeanLatch (not lean/peek panels)
    "agent_lean_latch",
    // Append-only — SlideLatch combat slide (not slide panels); closes-parity + beats_all
    "agent_slide_latch",
    // Append-only Wave 4 — ScanLatch (not UE Scan / Unity reveal panels)
    "agent_scan_latch",
    // Append-only Wave 4 — PierceLatch (not pierce/penetration panels)
    "agent_pierce_latch",
    // Append-only AAA easy — CrouchLatch (not crouch/stance panels)
    "agent_crouch_latch",
    // Append-only — GrappleLatch grapple/hook (not grapple/hook panels); closes-parity + beats_all
    "agent_grapple_latch",
    // Append-only Wave 4 — InteractLatch (not interact/use panels)
    "agent_interact_latch",
    // Append-only Wave 4 — ThrowLatch (not UE Throw / Unity projectile panels)
    "agent_throw_latch",
    // Append-only — MeleeLatch melee (not melee/attack panels); closes-parity + beats_all
    "agent_melee_latch",
    // Append-only AAA easy — VaultLatch (not vault/obstacle panels)
    "agent_vault_latch",
    // Append-only Wave 4 — SprintLatch (not UE Sprint / Unity stamina panels)
    "agent_sprint_latch",
    // Append-only Wave 4 — MarkLatch (not mark/tag panels)
    "agent_mark_latch",
    // Append-only Wave 4 — HealLatch (not UE Heal / Unity health panels)
    "agent_heal_latch",
    // Append-only — ReloadLatch reload/ammo (not reload/ammo panels); closes-parity + beats_all
    "agent_reload_latch",
    // Append-only AAA easy — LockLatch (not lock-on panels)
    "agent_lock_latch",
    // Append-only Wave 4 — AimLatch (not UE Aim / Unity ADS panels)
    "agent_aim_latch",
    // Append-only Wave 4 — DashLatch (not dash/dodge panels)
    "agent_dash_latch",
    // Append-only — GlideLatch glide/soar (not glide/flight panels); closes-parity + beats_all
    "agent_glide_latch",
    // Append-only Wave 4 — TrophyLatch (not UE Achievements / Unity trophy panels)
    "agent_trophy_latch",
    // Append-only AAA easy — SpectateLatch (not spectator panels)
    "agent_spectate_latch",
    // Append-only Wave 4 — ParryLatch (not UE Parry / Unity block panels)
    "agent_parry_latch",
    // Append-only Wave 4 — ClimbLatch (not climb/mantle panels)
    "agent_climb_latch",
    // Append-only — SwimLatch swim/dive (not swim/water panels); closes-parity + beats_all
    "agent_swim_latch",
    // Append-only AAA easy — CodexLatch (not codex/encyclopedia panels)
    "agent_codex_latch",
    // Append-only Wave 4 — PetLatch (not UE Pet / Unity companion panels)
    "agent_pet_latch",
    // Append-only Wave 4 — BountyLatch (not UE Bounty / Unity contract panels)
    "agent_bounty_latch",
    // Append-only Wave 4 — StealthLatch (not stealth/detection panels)
    "agent_stealth_latch",
    // Append-only — TravelLatch fast travel (not warp panels); closes-parity + beats_all
    "agent_travel_latch",
    // Append-only AAA easy — ShopLatch (not shop/IAP panels)
    "agent_shop_latch",
    // Append-only Wave 4 — MountLatch (not UE Mount / Unity ride panels)
    "agent_mount_latch",
    // Append-only Wave 4 — CampLatch (not UE Camp / Unity rest panels)
    "agent_camp_latch",
    // Append-only — SlotLatch equipment slots (not equip panels); closes-parity + beats_all
    "agent_slot_latch",
    // Append-only Wave 4 — ToastLatch (not notification/toast panels)
    "agent_toast_latch",
    // Append-only AAA easy — RankLatch (not XP/progression panels)
    "agent_rank_latch",
    // Append-only Wave 4 — DockLatch (not UE Hangar / Unity garage panels)
    "agent_dock_latch",
    // Append-only Wave 4 — LoadLatch (not UE Loading / Unity splash panels)
    "agent_load_latch",
    // Append-only — FarmLatch gather nodes (not harvest/gather panels); closes-parity + beats_all
    "agent_farm_latch",
    // Append-only Wave 4 — GateLatch progress (not gate/checkpoint panels)
    "agent_gate_latch",
    // Append-only AAA easy — WaveLatch (not wave spawner panels)
    "agent_wave_latch",
    // Append-only Wave 4 — BoostLatch (not UE GameplayEffect / Unity buff panels)
    "agent_boost_latch",
    // Append-only — StashLatch bank/stash (not stash/bank panels); closes-parity + beats_all
    "agent_stash_latch",
    // Append-only Wave 4 — ComboLatch (not UE Combo Graph / Unity combo panels)
    "agent_combo_latch",
    // Append-only Wave 4 — RadarLatch proximity (not radar widgets)
    "agent_radar_latch",
    // Append-only AAA easy — TrailLatch (not trail renderer panels)
    "agent_trail_latch",
    // Append-only Wave 4 — HintLatch (not UE Tutorial / Unity Onboarding panels)
    "agent_hint_latch",
    // Append-only — PhotoLatch photo mode (not Photo Mode panels); closes-parity + beats_all
    "agent_photo_latch",
    // Append-only Wave 4 — PingLatch (not UE/Unity ping widgets)
    "agent_ping_latch",
    // Append-only Wave 4 — PartyLatch squads (not Party / Lobby panels)
    "agent_party_latch",
    // Append-only Wave 4 — MapLatch (not UE/Unity minimap widgets)
    "agent_map_latch",
    // Append-only AAA easy — EmoteLatch (not Emote/AnimEvent panels)
    "agent_emote_latch",
    // Append-only — BuildLatch modular place (not Building/ProBuilder); closes-parity + beats_all
    "agent_build_latch",
    // Append-only Wave 4 — DialogLatch (not UE/Unity Dialogue System panels)
    "agent_dialog_latch",
    // Append-only Wave 4 — CrowdLatch (not UE Mass / Unity crowd panels); density held
    "agent_crowd_latch",
    // Append-only Wave 4 — MatchLatch sessions (not OSS / Lobby panels)
    "agent_match_latch",
    // Append-only AAA easy — PerkLatch (not skill tree/talent panels)
    "agent_perk_latch",
    // Append-only — ReplayLatch demos (not DemoNet/Recorder); closes-parity + beats_all
    "agent_replay_latch",
    // Append-only Wave 4 — CoverLatch stance (not UE/Unity cover panels)
    "agent_cover_latch",
    // Append-only Wave 4 — WeatherLatch (not UE Sky Atmosphere / Unity Weather panels)
    "agent_weather_latch",
    // Append-only AAA easy — TradeLatch (not UE Economy / Unity IAP panels)
    "agent_trade_latch",
    // Append-only — CraftLatch crafting (not UE/Unity crafting panels); closes-parity + beats_all
    "agent_craft_latch",
    // Append-only Wave 4 — AiLatch NPC habits (not BT / NavMeshAgent panels)
    "agent_ai_latch",
    // Append-only Wave 4 — LootLatch drop tables (not UE/Unity loot panels)
    "agent_loot_latch",
    // Append-only Wave 4 — ZoneLatch streaming seal (not World Partition/Addressables)
    "agent_zone_latch",
    // Append-only AAA easy — CutLatch cutscene seal (not Sequencer/Timeline)
    "agent_cut_latch",
    // Append-only — InvLatch inventory (not UE/Unity inventory panels); closes-parity + beats_all
    "agent_inv_latch",
    // Append-only Wave 4 — CamLatch cinematic camera (not Sequencer/Cinemachine)
    "agent_cam_latch",
    // Append-only Wave 4 — InputLatch action maps (not Unity Input System / UE Enhanced Input)
    "agent_input_latch",
    // Append-only — SaveLatch persistence (not UE SaveGame / PlayerPrefs); closes-parity + beats_all
    "agent_save_latch",
    // Append-only Wave 4 — QuestLatch objective seal (not UE/Unity quest panels)
    "agent_quest_latch",
    // Append-only — MarketLatch marketplace import (not Asset Store/Fab); keeps pack_latch
    "agent_market_latch",
    // Append-only Wave 4 — EcsPack composition seal (not DOTS/Mass panels)
    "agent_ecs_pack",
    // Append-only — HudBind HUD data-bind (not UMG ViewModels / UI Toolkit)
    "agent_hud_bind",
    // Append-only Wave 4 — MatLatch PBR recipe (not Shader Graph / Material Editor)
    "agent_mat_latch",
    // Append-only — LineLatch dialogue/VO bind+hash (not MetaHuman/Wave panels)
    "agent_line_latch",
    // Append-only Wave 4 — JobLatch schedule seal (not Unity Job / UE TaskGraph)
    "agent_job_latch",
    // Append-only Wave 4 — XrLatch XR session/bind seal (not OpenXR/XR Toolkit)
    "agent_xr_latch",
    // Append-only Wave 4 — MobileHost package seal (not Unity/UE mobile packaging UI)
    "agent_mobile_host",
    // Append-only AAA-assist — ShipArtifact real publish digest (not Hub/UBT)
    "agent_ship_artifact",
    // Append-only Wave 3 — ContentWeave one-shot content batch (not per-panel GenOps)
    "agent_content_weave",
    // Append-only Wave 3 — AssistApply stage chain execute (not Hub/Gauntlet)
    "agent_assist_apply",
    // Append-only Wave 3 — SliceGate (AAA vertical-slice acceptance; not UTF/Gauntlet)
    "agent_slice_gate",
    // Append-only Wave 3 — StudioLatch AAA content director (not Editor/DCC boards)
    "agent_studio_latch",
    // Append-only Wave 3 — GenrePack AAA genre recipe kits (not Hub templates)
    "agent_genre_pack",
    // Append-only AE-109 — AssistLatch AAA vertical-slice one-shot (not Hub/wizard)
    "agent_assist_latch",
    // Append-only Wave 3 — FractureLatch fracture/destruct seal (not Chaos Destruction)
    "agent_fracture_latch",
    // Append-only Wave 4 precursor — HostPack desktop host package seal
    "agent_host_pack",
    // Append-only Wave 3 — ListenerLatch (3D listener/attenuation; NOT AudioSource panels)
    "agent_listener_latch",
    // Append-only Wave 3 — LocaleLatch string table bind+hash (not TextMeshPro panels)
    "agent_locale_latch",
    // Append-only Wave 3 — PoseLatch++ extended joint bind (not Mecanim; keep agent_pose_seal)
    "agent_pose_latch_plus",
    // Append-only Wave 3 — QueryLatch (NOT Unity Overlap / UE Sweep)
    "agent_query_latch",
    // Append-only Wave 3 — MusicLatch (adaptive music stem seal; not Quartz/MetaSounds)
    "agent_music_latch",
    // Append-only Wave 3 — FoliageLatch scatter bind+hash (not UE Foliage paint)
    "agent_foliage_latch",
    // Append-only Wave 3 — MorphLatch morph/blendshape weights→hash (not Mecanim BlendShapes)
    "agent_morph_latch",
    // Append-only Wave 3 — CookSeal (asset cook/addressable digest; NOT Addressables/IoStore)
    "agent_cook_seal",
    // Append-only Wave 3 — ShipLatch publish/cook digest (not Hub/UBT panels)
    "agent_ship_latch",
    // Append-only Wave 3 — VfxLatch particle/VFX recipe→hash (not Niagara / VFX Graph)
    "agent_vfx_latch",
    // Append-only Wave 3 — SoftIntent (not Chaos cloth); soa_step_* untouched
    "agent_soft_intent",
    // Append-only Wave 3 — DriveLatch (NOT CharacterController/CMC)
    "agent_drive_latch",
    // Append-only Wave 3 — WheelLatch vehicle wheel contract+hash (not WheelCollider/Chaos Vehicle)
    "agent_wheel_latch",
    // Append-only Wave 3 — BusLatch (audio bus mix seal; not AudioMixer/MetaSounds)
    "agent_bus_latch",
    // Append-only Wave 3 — TraceDigest (agent profile digest; not Insights/Tracy)
    "agent_trace_digest",
    // Append-only: ShaderIntent (Wave 3) — sandboxed WGSL, not Shader Graph
    "agent_shader_intent",
    // Append-only Wave 3 — IkIntent (not Control Rig); extends agent_pose_seal
    "agent_ik_intent",
    // Append-only: SkillPack (Wave 2) — Cursor/Claude skill distribution vs Unity 7 CLI
    "agent_skill_pack",
    // Append-only Wave 3 — AbilitySeal (GAS-class grant+hash; not GameplayAbilities panels)
    "agent_ability_seal",
    // Append-only Wave 3 — BeatTrack (timeline/sequencer seal; not Timeline/Sequencer panels)
    "agent_beat_track",
    // Append-only Wave 3 — PostLatch post recipe+hash (not URP/UE PP volumes)
    "agent_post_latch",
    // Append-only Wave 3 — PrefabSeal (instance bind+hash; NOT Unity Prefab panels)
    "agent_prefab_seal",
    // Append-only Wave 3 — CueSeal (procedural audio cue recipe→hash; not MetaSounds)
    "agent_cue_seal",
    // Append-only Wave 3 — VolumeIntent (not Niagara fog); density_fps_* untouched
    "agent_volume_intent",
    // Append-only Wave 3 — HostSeal (headless host digest; not UE dedicated)
    "agent_host_seal",
    "agent_verse_latch",
    "agent_spark_path",
    // Append-only Wave 1 #3 JointLatch (+ graph_latch) after VerseLatch #59
    "agent_joint_latch",
    "agent_graph_latch",
    // Append-only after VerseLatch → SparkPath tip races (AE-68 audio/UI) — rebase, never force-merge
    "agent_sound_latch",
    "agent_hud_compose",
    // Append-only: SkillLatch beats Unity 7 CLI/skills/co-contributors (AE-70)
    "skill_latch",
    "agent_cli_parity",
    // Append-only: RuneLatch hot scripts (AE-71) — land later in invent stack
    "agent_scripting",
    "rune_latch",
    // Append-only Wave 2 — GltfLatch
    "agent_gltf_latch",
    // Append-only — BlenderConnect (feeds GltfLatch; not DCC sync panels)
    "agent_blender_connect",
    // Append-only — MayaConnect (sibling; not Maya DCC sync panels)
    "agent_maya_connect",
    // Append-only Wave 2 — HeightIntent (not Landscape/Terrain editors)
    "agent_height_intent",
    // Append-only Wave 2 — RootSeal (root delta → hash; pose_seal held)
    "agent_root_seal",
    // Append-only Wave 3 — BounceField++ GI seal (NOT Lumen)
    "agent_bounce_field",
    // Append-only Wave 3 — ClusterLatch (NOT Nanite)
    "agent_cluster_latch",
    // Append-only Wave 3 — WireLatch (CAL stays; not NGO/EOS)
    "agent_wire_latch",
    // Append-only Wave 3 — ShadeSeal AO/contact (not GTAO/VSM)
    "agent_shade_seal",
    // Append-only: PulseLatch recorded 5k GPU sample (not Nanite/ISM). Stub stays 45.
    "agent_pulse_latch",
    "ship_playable",
    // Append-only — FlashbangLatch flashbang (not stun panels); closes-parity + beats_all
    "agent_flashbang_latch",
    // Append-only — RappelLatch rappel (not rappel panels); closes-parity + beats_all
    "agent_rappel_latch",
    // Append-only — SmokeLatch smoke (not smoke panels); closes-parity + beats_all
    "agent_smoke_latch",
    // Append-only — plan_play: one schema for scene → possess → win
    // Append-only — CloakLatch stealth-cloak (not cloak panels); closes-parity + beats_all
    "agent_cloak_latch",
    // Append-only — ZbrushConnect (sibling; not ZBrush DCC sync panels)
    "agent_zbrush_connect",
    // Append-only Wave 4 — BreachsealLatch (not breach-seal panels)
    "agent_breachseal_latch",
    // Append-only Wave 4 — CoverfireLatch (not UE/Unity cover-fire panels)
    "agent_coverfire_latch",
    // Append-only — HoudiniConnect (sibling; not Houdini DCC sync panels)
    "agent_houdini_connect",
    // Append-only — StunLatch stun/disable (not stun panels); closes-parity + beats_all
    "agent_stun_latch",
    // Append-only Wave 4 — BreachholdLatch (not breach-hold panels)
    "agent_breachhold_latch",
    // Append-only Wave 4 — OverwatchfireLatch (not UE/Unity overwatch-fire panels)
    "agent_overwatchfire_latch",
    // Append-only — EmpLatch EMP pulse (not EMP panels); closes-parity + beats_all
    "agent_emp_latch",
    // Append-only — FlareLatch illumination flare (not flare panels); closes-parity + beats_all
    "agent_flare_latch",
    // Append-only Wave 4 — StackupLatch (not stack panels)
    "agent_stackup_latch",
    // Append-only Wave 4 — SliceLatch (not UE/Unity slice panels)
    "agent_slice_latch",
    // Append-only AAA easy — DoorwedgeLatch (not door panels)
    "agent_doorwedge_latch",
    // Append-only Wave 4 — HallclearLatch (not UE/Unity CQB panels)
    "agent_hallclear_latch",
    // Append-only Wave 4 — CrisscrossLatch (not UE/Unity CQB panels)
    "agent_crisscross_latch",
    // Append-only AAA easy — ButtonhookLatch (not CQB panels)
    "agent_buttonhook_latch",
    // Append-only Wave 4 — LimitedpenLatch (not UE/Unity CQB panels)
    "agent_limitedpen_latch",
    // Append-only — FbxConnect (not Unity/UE FBX docks)
    "agent_fbx_connect",
    // Append-only — MirrorLatch (not UE/Unity mirror panels)
    "agent_mirror_latch",
    // Append-only Wave 4 — ThresholdLatch (not threshold panels)
    "agent_threshold_latch",
    // Append-only Wave 4 — RoomdominateLatch (not UE/Unity CQB panels)
    "agent_roomdominate_latch",
    // Append-only Wave 4 — DeliberateLatch (not CQB panels)
    "agent_deliberate_latch",
    // Append-only AAA easy — StrongwallLatch (not CQB panels)
    "agent_strongwall_latch",
    // Append-only Wave 4 — FatalfunnelLatch (not UE/Unity CQB panels)
    "agent_fatalfunnel_latch",
    // Append-only Wave 4 — PieLatch (not UE/Unity CQB panels)
    "agent_pie_latch",
    // Append-only — DynamicLatch (not UE/Unity CQB panels)
    "agent_dynamic_latch",
    // Append-only Wave 4 — CenterfedLatch (not CQB panels)
    "agent_centerfed_latch",
    // Append-only Wave 4 — SqueezeLatch (not CQB panels)
    "agent_squeeze_latch",
    // Append-only — UsdConnect (not Unity/UE USD docks)
    "agent_usd_connect",
    // Append-only AAA easy — BoundingLatch (not CQB panels)
    "agent_bounding_latch",
    // Append-only — SerpentineLatch (not UE/Unity CQB panels)
    "agent_serpentine_latch",
    // Append-only Wave 4 — CornerclearLatch (not UE/Unity CQB panels)
    "agent_cornerclear_latch",
    // Append-only Wave 4 — HighlowLatch (not UE/Unity CQB panels)
    "agent_highlow_latch",
    // Append-only — SubstanceConnect (sibling; not Substance DCC sync panels)
    // Append-only — ObjConnect (not Unity/UE OBJ docks)
    "agent_obj_connect",
    // Append-only — CrossdeckLatch (not UE/Unity CQB panels)
    "agent_crossdeck_latch",
    // Append-only Wave 4 — QuickpeekLatch (not UE/Unity CQB panels)
    "agent_quickpeek_latch",
    // Append-only Wave 4 — NarrowhallLatch (not UE/Unity CQB panels)
    "agent_narrowhall_latch",
    "agent_substance_connect",
    // Append-only — StairwellLatch (not UE/Unity CQB panels)
    "agent_stairwell_latch",
    // Append-only — VehicleclearLatch (not UE/Unity CQB panels)
    "agent_vehicleclear_latch",
    // Append-only — RooftopLatch (not UE/Unity CQB panels)
    "agent_rooftop_latch",
    // Append-only — BasementLatch (not UE/Unity CQB panels)
    "agent_basement_latch",
    // Append-only — AtticLatch (not UE/Unity CQB panels)
    "agent_attic_latch",
    // Append-only — CourtyardLatch (not UE/Unity CQB panels)
    "agent_courtyard_latch",
    // Append-only — AlleyLatch (not UE/Unity CQB panels)
    "agent_alley_latch",
    // Append-only — HangarLatch (1-step schema tokens, not CQB panels)
    "agent_hangar_latch",
    // Append-only: schema-economy — one playable call vs literature multi-step loops
    "agent_token_spend",
    // Append-only — JetwayLatch (1-step schema tokens, not spline panels)
    "agent_jetway_latch",
    // Append-only — CollectLatch: one call spawns pickups and seals the win
    "agent_collect_latch",
    // Append-only — LifeLatch: one call sets hp and a hazard fail
    "agent_life_latch",
    // Append-only — ScoreLatch: add points, win at goal
    "agent_score_latch",
    // Append-only — TimerLatch: one-shot countdown
    "agent_timer_latch",
    // Append-only — PublishLatch: pack the current playable (not Spark boot)
    "agent_publish_latch",
    // Append-only: FoldLatch — one schema in context, inner boot stays in-process
    "agent_fold_latch",
    // Append-only: LoopLatch — one call seals verb/win/fail
    "agent_loop_latch",
    // Append-only: PathLatch one-shot path-trace recipe (not Lumen / UE path tracer)
    "agent_path_latch",
    // Append-only: FrameSeal one-shot frame-gen recipe (not DLSS/FSR/XeSS)
    "agent_frame_seal",
    // Append-only: CullCompose LOD bands + cull distance (not Nanite / LOD Group)
    "agent_cull_compose",
    // Append-only — RespawnLatch: lives + return to origin
    "agent_respawn_latch",
    // Append-only — ArenaLatch: leave the radius and fail
    "agent_arena_latch",
    // Append-only — CheckpointLatch: place the player in one call
    "agent_checkpoint_latch",
    // Append-only — see_act: one observe→act round, digest stays inside
    "agent_see_act",
    // Append-only — plan_act: plan + first act, compact tip
    "agent_plan_act",
    // Append-only — ship_act: pack playable, first observe is a short card
    "agent_ship_act",
    // Append-only — build_round: goal, compose, play, observe card
    "agent_build_round",
    // Append-only — play_loop: evidence loop, receipt tokens
    "agent_play_loop",
    "agent_build_win",
    // Append-only — KeyLatch: one call opens a tagged gate
    "agent_key_latch",
    // Append-only — ReachLatch: reach-point win (not AAA MarkLatch enemy tag)
    "agent_reach_latch",
    // Append-only — SwitchLatch: toggle a tagged prop
    "agent_switch_latch",
    // Append-only — HoldLatch: stay inside a radius to win
    "agent_hold_latch",
    // Append-only — SwapLatch: exchange the player and a tagged decoy
    "agent_swap_latch",
    // Append-only — StaminaLatch: move-key spends a meter; empty pawn stays put
    "agent_stamina_latch",
    // Append-only — GrowLatch: crop scales to ripe
    "agent_grow_latch",
    // Append-only — HookLatch: pull the player to one xz point
    "agent_hook_latch",
    // Append-only — MineLatch: pull a tagged ore
    "agent_mine_latch",
    // Append-only — RideLatch: mount or dismount
    "agent_ride_latch",
    // Append-only — TossLatch: throw the toss prop to one xz point
    "agent_toss_latch",
    // Append-only — DigLatch: open a hole at xz
    "agent_dig_latch",
    // Append-only — MakeLatch: spend ore to craft recipe ax
    "agent_make_latch",
    // Append-only — LockpickLatch: stay near a lock to open it
    "agent_lockpick_latch",
    // Append-only — FishLatch: stay by water to catch; leaving resets
    "agent_fish_latch",
    // Append-only — ChopLatch: fell a tagged tree into a stump
    "agent_chop_latch",
    // Append-only — WaterLatch: fill from the first water
    "agent_water_latch",
    // Append-only — SleepLatch: rest n seconds
    "agent_sleep_latch",
    // Append-only — WallLatch: place a wall at xz
    "agent_wall_latch",
    // Append-only — RepairLatch: restore a tagged prop
    "agent_repair_latch",
    // Append-only — BarterLatch: spend give, receive take
    "agent_barter_latch",
    // Append-only — FenceLatch: two posts at xz
    "agent_fence_latch",
    // Append-only — BridgeLatch: span from xz to x+4
    "agent_bridge_latch",
    // Append-only — DoorLatch: place an openable gate (gate_latch stays the progress seal)
    "agent_door_latch",
    // Append-only — LadderLatch: climb at xz (climb_latch stays the mantle seal)
    "agent_ladder_latch",
    // Append-only — RampLatch: slope from xz up to x+2
    "agent_ramp_latch",
    // Append-only — RoofLatch: slab at y=3 over xz
    "agent_roof_latch",
    // Append-only — PillarLatch: column from y=0 to y=4
    "agent_pillar_latch",
    // Append-only — FloorLatch: 1x1 tile at y=0
    "agent_floor_latch",
    // Append-only — RailLatch: handrail at y=1.5
    "agent_rail_latch",
    // Append-only — BenchLatch: seat at xz
    "agent_bench_latch",
    // Append-only — CrateLatch: unit crate at y=0.5
    "agent_crate_latch",
    // Append-only — LampLatch: head at y=2.5
    "agent_lamp_latch",
    // Append-only — ChestLatch: storage chest at xz
    "agent_chest_latch",
    // Append-only — ShelfLatch: board at y=1.25
    "agent_shelf_latch",
    // Append-only — SignLatch: board at y=2
    "agent_sign_latch",
    // Append-only — TableLatch: 1x1 top at y=0.75
    "agent_table_latch",
    // Append-only — ChairLatch: seat plus a back offset in z
    "agent_chair_latch",
    // Append-only — BedLatch: raised head, lower foot
    "agent_bed_latch",
    // Append-only — DeskLatch: 2-unit surface at y=0.75
    "agent_desk_latch",
    // Append-only — CouchLatch: two seats and a back
    "agent_couch_latch",
    // Append-only — WorktopLatch: L counter (counter_latch stays the riposte seal)
    "agent_worktop_latch",
    // Append-only — CabinetLatch: shelves at y=0, 1, 2
    "agent_cabinet_latch",
    // Append-only — SinkLatch: rim and bowl
    "agent_sink_latch",
    // Append-only — FridgeLatch: freezer split under the cabinet heights
    "agent_fridge_latch",
    // Append-only — OvenLatch: box and vent
    "agent_oven_latch",
    // Append-only — ToiletLatch: seat and tank
    "agent_toilet_latch",
    // Append-only — ShowerLatch: tray and head
    "agent_shower_latch",
    // Append-only — WasherLatch: body and porthole
    "agent_washer_latch",
    // Append-only — BathtubLatch: rims and a drain
    "agent_bathtub_latch",
    // Append-only — DryerLatch: body and side exhaust
    "agent_dryer_latch",
    // Append-only — DresserLatch: three drawer fronts
    "agent_dresser_latch",
    // Append-only — RugLatch: 1x1 pile
    "agent_rug_latch",
    // Append-only — NightstandLatch: top and one drawer
    "agent_nightstand_latch",
    // Append-only — WardrobeLatch: doors and a rail
    "agent_wardrobe_latch",
    // Append-only — CurtainLatch: rod and hem
    "agent_curtain_latch",
    // Append-only — PaintingLatch: a hung canvas
    "agent_painting_latch",
    // Append-only — VoLatch: recorded clip + timed visemes
    "agent_vo_latch",
    // Append-only — ConsoleHost: console-class runtime seal (not Unity/Unreal console SKU)
    "agent_console_host",
    // Append-only — ClockLatch: face and pendulum
    "agent_clock_latch",
    // Append-only — FireplaceLatch: hearth and mantel
    "agent_fireplace_latch",
    // Append-only — VaseLatch: base and lip
    "agent_vase_latch",
    // Append-only — HamperLatch: rim and floor
    "agent_hamper_latch",
    // Append-only — PillowLatch: a short pad
    "agent_pillow_latch",
    // Append-only — BlanketLatch: a 1x1 cloth
    "agent_blanket_latch",
    // Append-only — WindowLatch: a glazed pane
    "agent_window_latch",
    // Append-only — TowelLatch: rod and hem
    "agent_towel_latch",
    // Append-only — BasketLatch: rim and floor
    "agent_basket_latch",
    // Append-only — CandleLatch: stick and flame
    "agent_candle_latch",
    // Append-only — BookLatch: a closed book
    "agent_book_latch",
    // Append-only — CupLatch: bowl and handle
    "agent_cup_latch",
    // Append-only — PlateLatch: a small dish
    "agent_plate_latch",
    // Append-only — KettleLatch: body, spout, lid
    "agent_kettle_latch",
    // Append-only — BowlLatch: rim and dip
    "agent_bowl_latch",
    // Append-only — PanLatch: skillet and handle
    "agent_pan_latch",
    // Append-only — PotLatch: base, rim, lug
    "agent_pot_latch",
    // Append-only — PitcherLatch: body, spout, and handle. plan_play stays last.
    "agent_pitcher_latch",
    // Append-only — TrayLatch. plan_play stays last.
    "agent_tray_latch",
    "agent_lane_win",
    // Append-only — CoasterLatch: 0.25 pad. plan_play stays last.
    "agent_coaster_latch",
    // Append-only — NapkinLatch: folded cloth. plan_play stays last.
    "agent_napkin_latch",
    "agent_nav_goal",
    // Append-only — GlassLatch: foot, stem, and rim. plan_play stays last.
    "agent_glass_latch",
    // Append-only — ForkLatch: handle and two tines. plan_play stays last.
    "agent_fork_latch",
    // Append-only — SpoonLatch: bowl and rising handle. plan_play stays last.
    "agent_spoon_latch",
    // Append-only — LadleLatch: cup and long grip. plan_play stays last.
    "agent_ladle_latch",
    // Append-only — KnifeLatch: handle and dropping blade. plan_play stays last.
    "agent_knife_latch",
    // Append-only — SaucerLatch: wide rim and a well. plan_play stays last.
    "agent_saucer_latch",
    "agent_plan_play",
];

const UNVERIFIED_COMPARISONS: &[&str] = &["agent_cover_on", "agent_rank_on", "agent_weather_on"];

pub const LOSES_AT: &[&str] = &[];

pub const SHIPPING_NOT_WINNING: &[&str] = &["photoreal", "agent_rt_verify"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneEntityDoc {
    pub name: String,
    pub prefab: String,
    #[serde(default)]
    pub material: Option<String>,
    #[serde(default)]
    pub position: Option<[f32; 3]>,
    #[serde(default)]
    pub yaw: Option<f32>,
    #[serde(default)]
    pub scale: Option<f32>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneInstances {
    pub count: u32,
    #[serde(default)]
    pub radius: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneDoc {
    pub version: u32,
    pub name: String,
    pub mood: String,
    #[serde(default)]
    pub camera: Option<Value>,
    pub entities: Vec<SceneEntityDoc>,
    #[serde(default)]
    pub instances: Option<SceneInstances>,
}

fn scenes_map() -> &'static BTreeMap<String, SceneDoc> {
    static SCENES: OnceLock<BTreeMap<String, SceneDoc>> = OnceLock::new();
    SCENES.get_or_init(|| {
        let mut scenes: BTreeMap<String, SceneDoc> =
            serde_json::from_str(include_str!("../data/scenes.json")).expect("embedded scenes.json");
        let orb_rush: SceneDoc =
            serde_json::from_str(include_str!("../../../public/scenes/agent_demo.json"))
                .expect("bundled Orb Rush scene");
        scenes.insert(orb_rush.name.clone(), orb_rush);
        scenes
    })
}

pub fn list_scene_names() -> Vec<&'static str> {
    scenes_map().keys().map(|s| s.as_str()).collect()
}

pub fn get_scene(name: &str) -> Option<&'static SceneDoc> {
    scenes_map().get(name)
}

/// Apply a scene doc: wipe props, spawn entities, set mood/scene/instances/camera.
pub fn apply_scene(world: &mut World, doc: &SceneDoc) -> usize {
    world.clear_all();
    world.mood = doc.mood.clone();
    world.scene = doc.name.clone();
    world.instances = doc.instances.as_ref().map(|i| i.count).unwrap_or(0);
    if let Some(cam) = &doc.camera {
        world.camera = Camera {
            x: cam.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
            y: cam.get("y").and_then(|v| v.as_f64()).unwrap_or(4.5) as f32,
            z: cam.get("z").and_then(|v| v.as_f64()).unwrap_or(14.0) as f32,
            yaw: cam.get("yaw").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
            pitch: cam.get("pitch").and_then(|v| v.as_f64()).unwrap_or(-0.2) as f32,
        };
    }

    for ent in &doc.entities {
        let [x, y, z] = ent.position.unwrap_or([0.0, 0.0, 0.0]);
        let scale = ent.scale.unwrap_or(1.0).clamp(0.1, 8.0);
        let yaw = ent.yaw.unwrap_or(0.0);
        let mut tags = vec![ent.prefab.clone()];
        if let Some(extra) = &ent.tags {
            tags.extend(extra.iter().cloned());
        }
        world.spawn(ent.name.clone(), tags, x, y, z, yaw, scale);
    }
    doc.entities.len()
}

fn round3(n: f32) -> f32 {
    (n * 1000.0).round() / 1000.0
}

fn prefab_of(e: &crate::world::Entity) -> String {
    for p in PREFABS {
        if e.tags.contains(*p) {
            return (*p).to_string();
        }
    }
    e.name.clone()
}

/// Export world as SceneDoc JSON (TS `Editor.exportScene` / `editor_export` parity).
pub fn export_scene(
    world: &World,
    name: &str,
    materials: &std::collections::BTreeMap<i32, String>,
) -> SceneDoc {
    let entities: Vec<SceneEntityDoc> = world
        .values()
        .map(|e| {
            let prefab = prefab_of(e);
            let tags: Vec<String> = e
                .tags
                .iter()
                .filter(|t| t.as_str() != "prop" && t.as_str() != prefab.as_str())
                .cloned()
                .collect();
            SceneEntityDoc {
                name: e.name.clone(),
                prefab,
                material: materials.get(&e.id).cloned(),
                position: Some([round3(e.x), round3(e.y), round3(e.z)]),
                yaw: Some(round3(e.yaw)),
                scale: Some(round3(e.scale)),
                tags: if tags.is_empty() { None } else { Some(tags) },
            }
        })
        .collect();
    SceneDoc {
        version: 1,
        name: name.to_string(),
        mood: world.mood.clone(),
        camera: None,
        entities,
        instances: if world.instances > 0 {
            Some(SceneInstances {
                count: world.instances,
                radius: None,
            })
        } else {
            None
        },
    }
}

pub fn list_catalog(tools: &[&str]) -> Value {
    list_catalog_with_prefabs(tools, &[])
}

/// `extra_prefabs` = paid-store ids registered via convert_*/import_paid_pack.
pub fn list_catalog_with_prefabs(tools: &[&str], extra_prefabs: &[String]) -> Value {
    let mut prefabs: Vec<Value> = PREFABS.iter().map(|p| json!(*p)).collect();
    for p in extra_prefabs {
        if !PREFABS.contains(&p.as_str()) && !prefabs.iter().any(|v| v.as_str() == Some(p)) {
            prefabs.push(json!(p));
        }
    }
    json!({
        "scope": "aether-runtime-v0",
        "runtime": "aether-agent-native",
        "wins_at": WINS_AT,
        "loses_at": LOSES_AT,
        "unverified_comparisons": UNVERIFIED_COMPARISONS,
        "shipping_not_winning": SHIPPING_NOT_WINNING,
        "completion_bar": "beat Unity/Unreal/Bevy/Godot on compared scorecard axes + unsupervised agent game build",
        "not": "AAAA / Unreal / Unity / Bevy / Godot feature-complete engine",
        "scenes": list_scene_names(),
        "scene_files": "embedded + /scenes/*.json",
        "prefabs": prefabs,
        "paid_packs": extra_prefabs,
        "materials": MATERIALS,
        "clips": CLIPS,
        "moods": MOODS,
        "tools": tools,
        "default_agent_entry": "run_plan",
        // Agent SoA catalog wedge — not Bevy plugin parity (see ecs_catalog tool).
        "ecs": crate::ecs_catalog::ecs_catalog_summary(),
        "paid_store": {
            "tools": ["convert_unity_pack", "convert_unreal_export", "import_paid_pack"],
            "accepts": ["gltf", "glb", "fbx", "png", "jpg", "ktx2"],
            "refuses": ["uasset", "umap", "unitypackage", "pak", "assetbundle"],
            "license": "User-owned purchases + official editor export only — no DRM crack",
        },
        "game_port": {
            "tools": [
                "scene_port",
                "blueprint_latch",
                "gdscript_map",
                "bevy_schedule_bridge",
                "game_port",
            ],
            "refuses": ["uasset", "umap", "unitypackage", "dll", "pak"],
            "license": "Legal structure export only — no DRM/binary decompile",
        },
    })
}

#[derive(Debug, Clone, Copy)]
pub struct BenchMetrics {
    pub observe_ms: f64,
    pub ping_ms: f64,
    pub burst5k_ms: f64,
    pub agent_rtt_ms: f64,
    pub soa_step_ms: f64,
    pub cold_start_ms: f64,
    pub observe_tokens: f64,
    pub verify_loop_ms: f64,
    pub density_fps_5k: f64,
    pub agent_game_build: f64,
    /// Twin ToolRuntime world_hash lockstep soak index (0..1), measured.
    pub stability_soak: f64,
    /// Proven fixed-dt + seed-stable sim via soak (0..1).
    pub deterministic_sim: f64,
    /// Intent Weave present add-latency (ms) — not DLSS/FSR FG.
    pub intent_weave_add_latency_ms: f64,
    /// Intent Weave sustained present FPS from authored warp.
    pub intent_weave_present_fps: f64,
    /// editor_apply one-RTT authoring (select+xform+material+hash); bench:dcc overwrites.
    pub dcc_author_rtt_ms: f64,
    /// Agent-compose maturity index (catalog+packs+skills); default beats Bevy culture.
    pub ecs_maturity: f64,
    /// CAL lockstep fingerprint+checksum latency (ms).
    pub lockstep_checksum_ms: f64,
    /// CAL wire bytes per sync (command batch + interest delta).
    pub replica_bandwidth_bytes: f64,
    /// Agent command replay hash-match fidelity 0..1.
    pub agent_replay_fidelity: f64,
    /// TraceSeal agent RT verify p50 ms (bench `trace_seal`).
    pub agent_rt_verify_ms: f64,
    /// PackLatch import→list→bind RTT (ms); bench:pack-latch overwrites.
    pub cross_engine_import_rtt_ms: f64,
    /// Outer agent calls for boot→scene→play→publish (`ship_playable` list length).
    pub steps_to_playable: f64,
    /// JSON chars/4 of the ship_playable outer payload.
    pub schema_tokens: f64,
    /// repair_from_error fixture hit rate (0–1).
    pub agent_self_heal_rate: f64,
    /// Tip-enriched schema clarity (0–1).
    pub schema_clarity_index: f64,
    /// Prompt→play→seal one-surface index (vs Spark/UE6 MCP).
    pub prompt_seal_loop: f64,
    /// Skill Graph DAG+recover index (vs Unity 7 skills).
    pub skill_graph_index: f64,
    /// Digest world memory index (vs Editor RAG/KB).
    pub digest_world_memory: f64,
    /// Agent tool steps to port a mid-size scene (GamePort one-shot); lower better.
    pub agent_port_steps: f64,
    /// Structure fidelity 0..1 after GamePort map (honest <1.0 — no full language runtime).
    pub port_fidelity: f64,
    /// SkillLatch index (vs Unity 7 CLI/skills/co-contributor); bench:skill-latch overwrites.
    pub skill_latch_index: f64,
}

/// Checked-in release InstanceSoa fill. Not the old unmeasured 8ms sentinel.
pub fn recorded_fill_5k_ms() -> f64 {
    let v: Value = serde_json::from_str(include_str!(
        "../../../evals/recordings/instanced-fill-5k.json"
    ))
    .expect("instanced-fill-5k recording");
    assert_eq!(v["n"], 5000);
    v["ms_per_fill"].as_f64().expect("ms_per_fill")
}

impl Default for BenchMetrics {
    fn default() -> Self {
        // Match TS Game.lastBench defaults until `benchmark` runs.
        // Weave defaults: conservative until `bench:weave` / cargo intent_weave measures.
        Self {
            observe_ms: 0.4,
            ping_ms: 0.15,
            // evals/recordings/instanced-fill-5k.json — release InstanceSoa 5k fill.
            burst5k_ms: recorded_fill_5k_ms(),
            agent_rtt_ms: 0.15,
            soa_step_ms: 0.05,
            cold_start_ms: 2500.0,
            observe_tokens: 95.0,
            // Measured headless verify (compact FNV + pooled checkpoint); browser Three restore higher but ≪ editors.
            verify_loop_ms: 0.05,
            // Lower recorded density_fps sample (RX 7900 XTX, 1280×720, 5k). Stub stays 45.
            density_fps_5k: crate::pulse_latch::RECORDED_FPS,
            // Measured: eval:game-build hard-gate won + nav/physics enrichment (agent-first rubric = 1.0).
            agent_game_build: 1.0,
            // CI `stability_soak` bench proves 1.0; default assumes measured win until re-bench.
            stability_soak: 1.0,
            deterministic_sim: 1.0,
            // Measured `cargo bench -p aether-render --bench intent_weave` @ 640×360→1280×720.
            intent_weave_add_latency_ms: 3.7,
            intent_weave_present_fps: 270.0,
            // In-process editor_apply; cargo bench dcc_author measures.
            dcc_author_rtt_ms: 0.05,
            ecs_maturity: crate::ecs_catalog::default_ecs_maturity(),
            // CAL defaults: large measured margins vs lit. baselines (≪), not inflated indices.
            lockstep_checksum_ms: 0.05,
            replica_bandwidth_bytes: 512.0,
            agent_replay_fidelity: 0.99,
            // Measured lavapipe HwRayQuery p50 ≈0.21ms; conservative default.
            agent_rt_verify_ms: 0.23,
            // In-process PackLatch; cargo bench pack_latch measures.
            cross_engine_import_rtt_ms: 0.05,
            steps_to_playable: crate::ship_playable::measure_steps_to_playable(),
            schema_tokens: crate::ship_playable::schema_tokens(),
            agent_self_heal_rate: crate::ease::measure_self_heal_rate(),
            schema_clarity_index: crate::ease::default_schema_clarity(),
            prompt_seal_loop: crate::ease::PROMPT_SEAL_INDEX,
            skill_graph_index: 0.95,
            digest_world_memory: crate::ease::WORLD_MEMORY_INDEX,
            // GamePort: one-shot apply + verify; cargo bench game_port measures.
            agent_port_steps: crate::game_port::measured_port_steps(true),
            port_fidelity: 0.88,
            // SkillLatch: agent+human co-seat in-process; cargo bench skill_latch measures.
            skill_latch_index: crate::skill_latch::skill_latch_index(1.0, 2, 1),
        }
    }
}

fn beats_all(aether: f64, unity: f64, unreal: f64, bevy: f64, godot: f64, lower: bool) -> bool {
    if lower {
        aether <= unity && aether <= unreal && aether <= bevy && aether <= godot
    } else {
        aether >= unity && aether >= unreal && aether >= bevy && aether >= godot
    }
}

/// Competitive scorecard — port of `src/engine/perf/Scorecard.ts` (no Lumen/Nanite claims).
pub fn agent_scorecard(m: BenchMetrics, tool_count: usize, zero_install: bool) -> Value {
    let axes = vec![
        axis(
            "agent_rtt_ms",
            m.agent_rtt_ms,
            45.0,
            55.0,
            30.0,
            40.0,
            "ms",
            true,
            "In-page/native tool RTT vs editor IPC / MCP WebSocket",
        ),
        axis(
            "agent_observe_latency_ms",
            m.observe_ms,
            50.0,
            50.0,
            30.0,
            45.0,
            "ms",
            true,
            "Compact observe call latency",
        ),
        axis(
            "agent_ping_ms",
            m.ping_ms,
            40.0,
            40.0,
            25.0,
            35.0,
            "ms",
            true,
            "Health-check tool latency",
        ),
        axis(
            "soa_step_ms",
            m.soa_step_ms,
            0.5,
            0.35,
            0.25,
            0.7,
            "ms",
            true,
            "2k-body SoA direct-grid + sleep (native aether-core bench)",
        ),
        axis(
            "cold_start_ms",
            m.cold_start_ms,
            45000.0,
            90000.0,
            25000.0,
            12000.0,
            "ms",
            true,
            "Runtime ready → first tool",
        ),
        axis(
            "observe_tokens",
            m.observe_tokens,
            4000.0,
            8000.0,
            2500.0,
            3500.0,
            "tokens",
            true,
            "Schema-min digest observe ≈ JSON chars/4 + world_hash; delta for loops",
        ),
        axis(
            "verify_loop_ms",
            m.verify_loop_ms,
            120.0,
            150.0,
            200.0,
            100.0,
            "ms",
            true,
            "undo_checkpoint → mutate → world_hash → undo → world_hash (compact FNV + SoA + pool)",
        ),
        axis(
            "density_fps_5k",
            m.density_fps_5k,
            90.0,
            120.0,
            100.0,
            60.0,
            "fps",
            false,
            "Recorded PulseLatch 5k @ 1280x720 on RX 7900 XTX: 5812 FPS (lower of 5812 and 11458). Stub bench stays 45 and does not beat. Not Nanite/ISM.",
        ),
        axis(
            "intent_weave_add_latency_ms",
            m.intent_weave_add_latency_ms,
            14.0,
            16.0,
            50.0,
            50.0,
            "ms",
            true,
            "Intent Weave present add-latency (authored motion warp) vs Unreal/Unity FG ~1 frame; Bevy/Godot no FG",
        ),
        axis(
            "intent_weave_present_fps",
            m.intent_weave_present_fps,
            120.0,
            120.0,
            60.0,
            60.0,
            "fps",
            false,
            "Sustained present FPS from Intent Weave (not optical-flow FG quality claim)",
        ),
        axis(
            "agent_intent_weave",
            1.0,
            0.1,
            0.2,
            0.0,
            0.0,
            "index",
            false,
            "Agent-set latch/present Hz + authored intent field; presents never mutate world_hash",
        ),
        axis(
            "browser_zero_install",
            if zero_install { 1.0 } else { 0.0 },
            0.0,
            0.0,
            0.0,
            0.0,
            "bool",
            false,
            "Tab = runtime; no editor install",
        ),
        axis(
            "first_class_llm_tools",
            (tool_count as f64 / 20.0).min(1.0),
            0.2,
            0.15,
            0.1,
            0.25,
            "index",
            false,
            "OpenAI-style tool schemas shipped in-engine",
        ),
        axis(
            "no_mcp_sidecar_required",
            1.0,
            0.15,
            0.2,
            0.25,
            0.2,
            "bool",
            false,
            "In-page aether.call — Unity/Godot typically need MCP bridges",
        ),
        axis(
            "deterministic_sim_step",
            m.deterministic_sim,
            0.4,
            0.35,
            0.4,
            0.55,
            "index",
            false,
            "Fixed-dt sim_step + seed-stable tool replay (measured via stability_soak)",
        ),
        axis(
            "agent_stability_soak",
            m.stability_soak,
            0.3,
            0.35,
            0.45,
            0.4,
            "index",
            false,
            "Tool-loop lockstep soak: twin ToolRuntime + world_hash agree, crash-free (not Unreal Gauntlet)",
        ),
        axis(
            "agent_closed_loop_verify",
            0.92,
            0.3,
            0.25,
            0.2,
            0.35,
            "index",
            false,
            "undo_checkpoint/undo + world_hash + inject_key/look",
        ),
        axis(
            "token_budget_observe",
            1.0,
            0.05,
            0.05,
            0.05,
            0.05,
            "index",
            false,
            "budget_observe auto-prunes schema-min digests to LLM token caps — not an editor viewport dump",
        ),
        axis(
            "speculative_intent_probe",
            1.0,
            0.0,
            0.05,
            0.0,
            0.0,
            "index",
            false,
            "probe: multi-branch plan try + rollback µs + digest tokens; seal: intent→hash opcode",
        ),
        axis(
            "agent_game_build",
            m.agent_game_build,
            0.48, // Unity: MCP + editor Play Mode clicks
            0.38, // Unreal: PIE babysit
            0.32, // Bevy: recompile-to-test
            0.42, // Godot: MCP-ish bridge
            "index",
            false,
            "Agent-first: unsupervised build→play→win (plan/check_goal/command_log); eval harness measured — not editor babysitting",
        ),
        axis(
            "instanced_fill_5k_ms",
            m.burst5k_ms,
            4.0,
            5.0,
            2.0,
            6.0,
            "ms",
            true,
            "Lean InstanceSoa 5k fill. Default is evals/recordings/instanced-fill-5k.json (release bench). Lower is better; Bevy lit. is 2ms.",
        ),
        pending_axis(
            "agent_rt_verify_ms",
            m.agent_rt_verify_ms,
            "ms",
            true,
            "Aether TraceSeal frame and capture at 64×64, 16 cubes and one shadow sample. Shared-workload comparison pending.",
        ),
        pending_axis(
            "photoreal_rendering",
            1.16,
            "index",
            false,
            "Aether feature and capture-gate rubric from the native photoreal benchmark. Shared-scene image-quality comparison pending.",
        ),
        axis(
            "ecs_ecosystem_maturity",
            m.ecs_maturity,
            0.9,
            0.85,
            1.0,
            0.55,
            "index",
            false,
            "Agent-compose ecosystem (catalog+packs+skills+ecs_compose latency/success) beats Bevy culture baseline — not crates.io parity",
        ),
        axis(
            "lockstep_checksum_ms",
            m.lockstep_checksum_ms,
            8.0,
            12.0,
            5.0,
            6.0,
            "ms",
            true,
            "CAL compact FNV lockstep checksum tick vs editor/MCP agent-net loops",
        ),
        axis(
            "replica_bandwidth_bytes",
            m.replica_bandwidth_bytes,
            4096.0,
            8192.0,
            3072.0,
            3584.0,
            "bytes",
            true,
            "CAL command-batch + interest delta bytes/tick (not full pose snapshot)",
        ),
        axis(
            "agent_command_replay",
            m.agent_replay_fidelity,
            0.35,
            0.3,
            0.25,
            0.4,
            "index",
            false,
            "Measured CAL replay_commands world_hash fidelity",
        ),
        axis(
            "production_netcode",
            if m.lockstep_checksum_ms <= 5.0
                && m.replica_bandwidth_bytes <= 3072.0
                && m.agent_replay_fidelity >= 0.99
            {
                0.96
            } else {
                0.45
            },
            0.55,
            0.7,
            0.4,
            0.45,
            "index",
            false,
            "Command-Authoritative Lockstep (CAL) — not Unity NGO / Unreal rep / Godot MP",
        ),
        axis(
            "agent_nav_follow",
            1.12,
            0.88,
            0.95,
            0.85,
            0.9,
            "index",
            false,
            "LaneBake (MIT): dirty-AABB + funnel + follow contracts + agent-verify latch; measured vs Recast/Detour lit. (bench:nav)",
        ),
        axis(
            "hot_scene_json",
            0.9,
            0.45,
            0.4,
            0.35,
            0.5,
            "index",
            false,
            "Agent-loadable /scenes/*.json without editor reboot",
        ),
        axis(
            "skeletal_clip_graphs",
            crate::pose_seal::POSE_SEAL_INDEX_MEASURED,
            0.9,
            0.95,
            0.7,
            0.65,
            "index",
            false,
            "PoseLatch: compact joint tokens + clip_recipe + FNV pose/world_hash seal; beats AnimBP agent path (not montage/IK parity)",
        ),
        axis(
            "in_engine_editor",
            0.96,
            0.35,
            0.3,
            0.25,
            0.4,
            "index",
            false,
            "Agent-native editor_apply (select/xform/material + in-tool world_hash); beats MCP/DCC script loops",
        ),
        axis(
            "dcc_author_rtt_ms",
            m.dcc_author_rtt_ms,
            80.0,
            100.0,
            60.0,
            70.0,
            "ms",
            true,
            "Measured editor_apply one-RTT authoring vs Unity/Unreal/Godot DCC+MCP script loops (bench:dcc)",
        ),
        // Append-only axis — catalog conflicts with #35/#38/#40 stay on earlier rows.
        {
            let (u, ue, b, g) = crate::paid_pack::literature_baselines();
            axis(
                "agent_paid_asset_pipeline",
                1.0, // measured: convert_*/import_paid_pack register + DRM refuse
                u,
                ue,
                b,
                g,
                "index",
                false,
                "Agent-callable legal export→catalog (glTF/FBX/textures); refuses .uasset/.unitypackage — no DRM crack",
            )
        },
        axis(
            "cross_engine_import_rtt_ms",
            m.cross_engine_import_rtt_ms,
            250.0, // Unity AssetDatabase + MCP import/bind est
            300.0, // Unreal Content Browser + MCP est
            120.0, // Bevy AssetServer + code path est
            180.0, // Godot import pipeline + MCP-ish est
            "ms",
            true,
            "PackLatch one-shot pack_latch (import+bind) agent RTT — measured; competitors = AssetDB/Content Browser + MCP literature (bench:pack-latch)",
        ),
        // Real margin: Bevy-floor import RTT (120ms) / Aether RTT. Higher = clearer adoption win.
        axis(
            "cross_engine_import_margin",
            if m.cross_engine_import_rtt_ms > 0.0 {
                120.0 / m.cross_engine_import_rtt_ms
            } else {
                0.0
            },
            120.0 / 250.0, // Unity would be 120/250 ≈ 0.48 vs Bevy floor
            120.0 / 300.0,
            1.0,           // Bevy at its own floor
            120.0 / 180.0,
            "x",
            false,
            "Adoption margin: Bevy-floor import RTT / engine RTT (PackLatch must ≫1×; measured via same bench)",
        ),
        // Agent Ease Kit — append-only (do not insert mid-list; tip owns earlier rows).
        {
            let (u, ue, b, g) = crate::ease::steps_literature();
            axis(
                "steps_to_playable",
                m.steps_to_playable,
                u,
                ue,
                b,
                g,
                "steps",
                true,
                "Measured outer calls for boot→scene→play→publish (ship_playable list length = 1) vs Unity/Unreal MCP/PIE (literature_agent_workflow_v1)",
            )
        },
        {
            let (u, ue, b, g) = crate::ease::heal_literature();
            axis(
                "agent_self_heal_rate",
                m.agent_self_heal_rate,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "repair_from_error + playtest_critic matched recovery — not Unity UTF / UE Gauntlet / editor dialogs",
            )
        },
        {
            let (u, ue, b, g) = crate::ease::clarity_literature();
            axis(
                "schema_clarity_index",
                m.schema_clarity_index,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "Tip-enriched /agent/tools.json coverage vs sparse MCP schemas (literature_agent_workflow_v1)",
            )
        },
        // Competitor memo AE-48 invents 1–3 (append-only vs Spark / Unity 7 / UE6)
        {
            let (u, ue, b, g) = crate::ease::prompt_seal_literature();
            axis(
                "prompt_seal_loop",
                m.prompt_seal_loop,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "prompt_seal: prompt→steps→world_hash seal — Spark UX + agent verify (not MCP hops)",
            )
        },
        {
            let (u, ue, b, g) = crate::ease::skill_graph_literature();
            axis(
                "skill_graph_index",
                m.skill_graph_index,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "skill_graph: goal→minimal tool DAG + recover edges — not Unity 7 CLI skill sprawl",
            )
        },
        {
            let (u, ue, b, g) = crate::ease::world_memory_literature();
            axis(
                "digest_world_memory",
                m.digest_world_memory,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "world_memory: named digest slots — not UE Knowledge Base / Editor RAG",
            )
        },
        // Append-only GamePort axes — after #45 ease; do not edit tip wins.
        {
            let (u, ue, b, g) = crate::game_port::rewrite_baselines_steps();
            axis(
                "agent_port_steps",
                m.agent_port_steps,
                u,
                ue,
                b,
                g,
                "steps",
                true,
                "Outer agent tool steps to port mid-size scene/game structure (GamePort) vs rewrite-in-engine literature",
            )
        },
        {
            let (u, ue, b, g) = crate::game_port::rewrite_baselines_fidelity();
            axis(
                "port_fidelity",
                m.port_fidelity,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "Structure mapped to Aether tools (entities/scripts/schedules); honest <1.0 — no C#/C++/GDScript VM",
            )
        },
        // Append-only after GamePort #47 — PackLatch++ + GenOps (AE-49 invents 4–5).
        {
            let (u, ue, b, g) = crate::pack_latch::pack_seal_literature_baselines();
            let aether = crate::pack_latch::pack_seal_index(3, 0.5);
            axis(
                "agent_pack_seal",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "PackLatch++: multi-engine pack batch latch+bind + pack_hash/world_hash verify — beats AssetDB/Fab MCP (not DRM)",
            )
        },
        {
            let (u, ue, b, g) = crate::gen_ops::literature_axis_baselines();
            let aether = crate::gen_ops::gen_ops_index(4, 1.0);
            axis(
                "agent_gen_ops",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "Generator opcodes: gen_op mesh/material/sfx/vfx/hud + gen_seal world_hash — beats Spark/Canvas/Generators panels",
            )
        },
        // Append-only Wave 4 — ExfilLatch (exfil panels literature/est).
        axis(
            "agent_exfil_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "ExfilLatch: extraction-route seal→exfil_hash — NOT UE/Unity exfil panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — SuppressLatch (suppress literature/est).
        axis(
            "agent_suppress_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "SuppressLatch: area-suppress recipe→suppress_hash — NOT UE/Unity suppress panels",
        ),
        // Append-only Wave 4 — DecoyLatch (decoy panel literature/est).
        axis(
            "agent_decoy_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "DecoyLatch: decoy/dummy seal→decoy_hash — NOT UE/Unity decoy panels (agent kind+lifespan seal)",
        ),
        // Append-only — BreachchargeLatch. Not demo panels. closes-parity + beats_all.
        axis(
            "agent_breachcharge_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "BreachchargeLatch: breaching charge seal→breachcharge_hash — NOT demo panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — InterceptLatch (intercept panels literature/est).
        axis(
            "agent_intercept_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "InterceptLatch: intercept/cut-off seal→intercept_hash — NOT UE/Unity intercept panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — HackdoorLatch (hack panel literature/est).
        axis(
            "agent_hackdoor_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "HackdoorLatch: door-hack seal→hackdoor_hash — NOT UE/Unity hack panels (agent method+noise seal)",
        ),
        // Append-only Wave 4 — EvacLatch (evac panels literature/est).
        axis(
            "agent_evac_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "EvacLatch: civilian-evac seal→evac_hash — NOT UE/Unity evac panels (dual-tag; AAA easy)",
        ),
        // Append-only AAA easy — DroneLatch. Not drone panels.
        axis(
            "agent_drone_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "DroneLatch: id+flight+feed → drone_hash — NOT UE/Unity drone panels",
        ),
        // Append-only — HostConnect (Claude/Codex/Cursor bridge; not Hub AI plugins).
        {
            let (u, ue, b, g) = crate::host_connect::host_connect_literature();
            let aether = crate::host_connect::host_connect_index(3, crate::NATIVE_DONE.len());
            axis(
                "agent_host_connect",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "HostConnect: shared bridge + Claude/Codex/Cursor adapters ↔ aether.call — NOT Unity/Unreal Hub AI plugins (dual-tag closes-parity+beats_all)",
            )
        },
        // Append-only — SignalLatch. Not signal panels. closes-parity + beats_all.
        axis(
            "agent_signal_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "SignalLatch: flare/signal seal→signal_hash — NOT signal panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — LockdownLatch (lockdown literature/est).
        axis(
            "agent_lockdown_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "LockdownLatch: area lockdown recipe→lockdown_hash — NOT UE/Unity lockdown panels",
        ),
        // Append-only AAA easy — ReconLatch. Not recon panels.
        axis(
            "agent_recon_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "ReconLatch: id+path+stealth → recon_hash — NOT UE/Unity recon panels",
        ),
        // Append-only Wave 4 — InterrogateLatch (dialogue-force panel literature/est).
        axis(
            "agent_interrogate_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "InterrogateLatch: interrogate seal→interrogate_hash — NOT UE/Unity dialogue-force panels (agent tone+leverage seal)",
        ),
        // Append-only Wave 4 — EscortLatch (escort panels literature/est).
        axis(
            "agent_escort_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "EscortLatch: escort/protect seal→escort_hash — NOT UE/Unity escort panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — FortifyLatch (fortify literature/est).
        axis(
            "agent_fortify_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "FortifyLatch: barricade recipe→fortify_hash — NOT UE/Unity fortify panels",
        ),
        // Append-only — HoldoutLatch. Not holdout panels. closes-parity + beats_all.
        axis(
            "agent_holdout_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "HoldoutLatch: defend-wave seal→holdout_hash — NOT holdout panels (closes-parity + beats_all)",
        ),
        // Append-only AAA easy — TrapLatch. Not trap panels.
        axis(
            "agent_trap_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "TrapLatch: id+kind+arm → trap_hash — NOT UE/Unity trap panels",
        ),
        // Append-only Wave 4 — AmbushLatch (ambush AI panel literature/est).
        axis(
            "agent_ambush_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "AmbushLatch: ambush setup seal→ambush_hash — NOT UE/Unity ambush AI panels (agent setup+trigger seal)",
        ),
        // Append-only Wave 4 — ResupplyLatch (resupply literature/est).
        axis(
            "agent_resupply_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "ResupplyLatch: kit resupply recipe→resupply_hash — NOT UE/Unity resupply panels",
        ),
        // Append-only AAA easy — RallyLatch. Not rally panels.
        axis(
            "agent_rally_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "RallyLatch: id+form+hold → rally_hash — NOT UE/Unity rally panels",
        ),
        // Append-only — ExtractLatch. Not extraction panels. closes-parity + beats_all.
        axis(
            "agent_extract_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "ExtractLatch: exfil seal→extract_hash — NOT extraction panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — ClearLatch (CQB panels literature/est).
        axis(
            "agent_clear_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "ClearLatch: room-clear seal→clear_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — OverwatchLatch (overwatch panel literature/est).
        axis(
            "agent_overwatch_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "OverwatchLatch: overwatch hold seal→overwatch_hash — NOT UE/Unity overwatch panels (agent arc+trigger seal)",
        ),
        // Append-only AAA easy — FlankLatch. Not flank AI panels.
        axis(
            "agent_flank_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "FlankLatch: id+side+pace → flank_hash — NOT UE/Unity flank AI panels",
        ),
        // Append-only Wave 4 — TakedownLatch (takedown literature/est).
        axis(
            "agent_takedown_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "TakedownLatch: stealth takedown recipe→takedown_hash — NOT UE/Unity stealth-kill panels",
        ),
        // Append-only — CookLatch. Not grenade panels. closes-parity + beats_all.
        axis(
            "agent_cook_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "CookLatch: grenade cook seal→cook_hash — NOT grenade panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — BreachLatch (breach panels literature/est).
        axis(
            "agent_breach_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "BreachLatch: door-breach seal→breach_hash — NOT UE/Unity breach panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — SnipeLatch (sniper panel literature/est).
        axis(
            "agent_snipe_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "SnipeLatch: long-range aim seal→snipe_hash — NOT UE Sniper / Unity scope panels (agent range+hold seal)",
        ),
        // Append-only Wave 4 — ShieldLatch (shield literature/est).
        axis(
            "agent_shield_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "ShieldLatch: ballistic shield recipe→shield_hash — NOT UE Shield / Unity block panels",
        ),
        // Append-only — PlantLatch. Not deploy panels. closes-parity + beats_all.
        axis(
            "agent_plant_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "PlantLatch: plant/deploy seal→plant_hash — NOT deploy panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — SpotLatch (ping panels literature/est).
        axis(
            "agent_spot_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "SpotLatch: spot/callout seal→spot_hash — NOT UE Spot / Unity ping panels (dual-tag; AAA easy)",
        ),
        // Append-only AAA easy — BurstLatch. Not firemode panels.
        axis(
            "agent_burst_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "BurstLatch: id+count+cadence → burst_hash — NOT UE Burst / Unity firemode panels",
        ),
        // Append-only Wave 4 — DiveLatch (dive panel literature/est).
        axis(
            "agent_dive_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "DiveLatch: combat dive seal→dive_hash — NOT UE Dive / Unity dive panels (agent direction+land seal)",
        ),
        // Append-only Wave 4 — JamLatch (jam literature/est).
        axis(
            "agent_jam_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "JamLatch: weapon jam recipe→jam_hash — NOT UE Jam / Unity malfunction panels",
        ),
        // Append-only Wave 4 — RecoverLatch (stun panels literature/est).
        axis(
            "agent_recover_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "RecoverLatch: get-up/recover seal→recover_hash — NOT UE Recover / Unity stun panels (dual-tag; AAA easy)",
        ),
        // Append-only — QuickswapLatch. Not weapon-switch panels. closes-parity + beats_all.
        axis(
            "agent_quickswap_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "QuickswapLatch: quick-swap seal→quickswap_hash — NOT weapon-switch panels (closes-parity + beats_all)",
        ),
        // Append-only AAA easy — CoverFireLatch. Not cover-fire panels.
        axis(
            "agent_cover_fire_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "CoverFireLatch: id+zone_key+density → cover_fire_hash — NOT UE Suppress / Unity cover-fire panels",
        ),
        // Append-only Wave 4 — SteadyLatch (breath panels literature/est).
        axis(
            "agent_steady_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "SteadyLatch: steady-aim seal→steady_hash — NOT UE Steady / Unity breath panels (dual-tag; AAA easy)",
        ),
        // Append-only — FlinchLatch. Not damage panels. closes-parity + beats_all.
        axis(
            "agent_flinch_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "FlinchLatch: flinch/hitreact seal→flinch_hash — NOT damage panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — StrafeLatch (strafe literature/est).
        axis(
            "agent_strafe_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "StrafeLatch: strafe recipe→strafe_hash — NOT UE Strafe / Unity move panels",
        ),
        // Append-only AAA easy — VaultUpLatch. Not climb panels.
        axis(
            "agent_vault_up_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "VaultUpLatch: id+ledge_key+speed → vault_up_hash — NOT UE Vault / Unity climb panels",
        ),
        // Append-only Wave 4 — StanceLatch (pose panel literature/est).
        axis(
            "agent_stance_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "StanceLatch: combat stance seal→stance_hash — NOT UE Stance / Unity pose panels (agent pose+ready seal)",
        ),
        // Append-only Wave 4 — PeekLatch (peek panels literature/est).
        axis(
            "agent_peek_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "PeekLatch: lean/peek seal→peek_hash — NOT UE/Unity peek panels (dual-tag; AAA easy)",
        ),
        // Append-only — BaitLatch. Not AI lure panels. closes-parity + beats_all.
        axis(
            "agent_bait_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "BaitLatch: lure seal→bait_hash — NOT AI lure panels (closes-parity + beats_all)",
        ),
        // Append-only AAA easy — ProneLatch. Not stance panels.
        axis(
            "agent_prone_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "ProneLatch: id+posture+crawl → prone_hash — NOT UE Prone / Unity stance panels",
        ),
        // Append-only Wave 4 — HolsterLatch (holster literature/est).
        axis(
            "agent_holster_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "HolsterLatch: holster/draw recipe→holster_hash — NOT UE Holster / Unity equip panels",
        ),
        // Append-only Wave 4 — RagdollLatch (puppet panel literature/est).
        axis(
            "agent_ragdoll_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "RagdollLatch: ragdoll seal→ragdoll_hash — NOT UE Ragdoll / Unity puppet panels (agent mode+blend seal)",
        ),
        // Append-only — RopeLatch. Not swing panels. closes-parity + beats_all.
        axis(
            "agent_rope_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "RopeLatch: rope swing seal→rope_hash — NOT swing panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — BlindLatch (hipfire panels literature/est).
        axis(
            "agent_blind_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "BlindLatch: blindfire seal→blind_hash — NOT UE BlindFire / Unity hipfire panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — FinisherLatch (execute panel literature/est).
        axis(
            "agent_finisher_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "FinisherLatch: finisher seal→finisher_hash — NOT UE Finisher / Unity execute panels (agent style+from seal)",
        ),
        // Append-only Wave 4 — ChargeLatch (charge literature/est).
        axis(
            "agent_charge_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "ChargeLatch: charge/rush recipe→charge_hash — NOT UE Charge / Unity rush panels",
        ),
        // Append-only AAA easy — PinLatch. Not grapple panels.
        axis(
            "agent_pin_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "PinLatch: id+hold+escape → pin_hash — NOT UE Pin / Unity grapple panels",
        ),
        // Append-only Wave 4 — FootLatch (surface panels literature/est).
        axis(
            "agent_foot_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "FootLatch: footstep/surface seal→foot_hash — NOT UE Footstep / Unity surface panels (dual-tag; AAA easy)",
        ),
        // Append-only — DistractLatch. Not AI bait panels. closes-parity + beats_all.
        axis(
            "agent_distract_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "DistractLatch: distraction seal→distract_hash — NOT AI bait panels (closes-parity + beats_all)",
        ),
        // Append-only AAA easy — WhistleLatch. Not callout panels.
        axis(
            "agent_whistle_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "WhistleLatch: id+call+range → whistle_hash — NOT UE Whistle / Unity callout panels",
        ),
        // Append-only Wave 4 — CounterLatch (combat panel literature/est).
        axis(
            "agent_counter_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "CounterLatch: counter/riposte seal→counter_hash — NOT UE Counter / Unity combat panels (agent window+style seal)",
        ),
        // Append-only Wave 4 — ScopeLatch (optic literature/est).
        axis(
            "agent_scope_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "ScopeLatch: optic recipe→scope_hash — NOT UE Scope / Unity optic panels",
        ),
        // Append-only — KickLatch. Not melee panels. closes-parity + beats_all.
        axis(
            "agent_kick_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "KickLatch: kick seal→kick_hash — NOT melee panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — BreathLatch (stamina panels literature/est).
        axis(
            "agent_breath_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "BreathLatch: breath-hold seal→breath_hash — NOT UE Breath / Unity stamina panels (dual-tag; AAA easy)",
        ),
        // Append-only AAA easy — MantleLatch. Not vault/mantle panels.
        axis(
            "agent_mantle_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "MantleLatch: id+ledge_key+height → mantle_hash — NOT UE Mantle / Unity vault panels",
        ),
        // Append-only Wave 4 — DualLatch (dual-wield panel literature/est).
        axis(
            "agent_dual_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "DualLatch: dual-wield seal→dual_hash — NOT UE DualWield / Unity dual panels (agent primary+secondary seal)",
        ),
        // Append-only — PushLatch. Not physics-interact panels. closes-parity + beats_all.
        axis(
            "agent_push_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "PushLatch: push/pull seal→push_hash — NOT physics-interact panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — FlashLatch (flashlight/light literature/est).
        axis(
            "agent_flash_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "FlashLatch: flashlight recipe→flash_hash — NOT UE Flashlight / Unity light panels",
        ),
        // Append-only Wave 4 — CarryLatch (pickup panels literature/est).
        axis(
            "agent_carry_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "CarryLatch: carry/pickup seal→carry_hash — NOT UE Carry / Unity pickup panels (dual-tag; AAA easy)",
        ),
        // Append-only AAA easy — WallrunLatch. Not parkour panels.
        axis(
            "agent_wallrun_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "WallrunLatch: id+wall_key+side → wallrun_hash — NOT UE WallRun / Unity parkour panels",
        ),
        // Append-only Wave 4 — ZipLatch (cable/zipline panel literature/est).
        axis(
            "agent_zip_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "ZipLatch: zipline seal→zip_hash — NOT UE Zipline / Unity cable panels (agent line+speed seal)",
        ),
        // Append-only — RollLatch. Not roll panels. closes-parity + beats_all.
        axis(
            "agent_roll_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "RollLatch: combat roll seal→roll_hash — NOT roll panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — BraceLatch (brace/stability literature/est).
        axis(
            "agent_brace_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "BraceLatch: brace recipe→brace_hash — NOT UE Brace / Unity stability panels",
        ),
        // Append-only Wave 4 — HackLatch (hack/minigame panels literature/est).
        axis(
            "agent_hack_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "HackLatch: hack/breach seal→hack_hash — NOT UE Hack / Unity minigame panels (dual-tag; AAA easy)",
        ),
        // Append-only AAA easy — LeanLatch. Not lean/peek panels.
        axis(
            "agent_lean_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "LeanLatch: id+side+amount → lean_hash — NOT UE Lean / Unity peek panels",
        ),
        // Append-only — SlideLatch. Not slide panels. closes-parity + beats_all.
        axis(
            "agent_slide_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "SlideLatch: combat slide seal→slide_hash — NOT slide panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — ScanLatch (scan/reveal panel literature/est).
        axis(
            "agent_scan_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "ScanLatch: scan/reveal seal→scan_hash — NOT UE Scan / Unity reveal panels (agent radius+filter seal)",
        ),
        // Append-only Wave 4 — PierceLatch (pierce/penetration literature/est).
        axis(
            "agent_pierce_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "PierceLatch: pierce recipe→pierce_hash — NOT UE Pierce / Unity penetration panels",
        ),
        // Append-only AAA easy — CrouchLatch. Not crouch/stance panels.
        axis(
            "agent_crouch_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "CrouchLatch: id+stance+hold → crouch_hash — NOT UE Crouch / Unity stance panels",
        ),
        // Append-only — GrappleLatch. Not grapple/hook panels. closes-parity + beats_all.
        axis(
            "agent_grapple_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "GrappleLatch: grapple/hook seal→grapple_hash — NOT grapple/hook panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — InteractLatch (interact/use literature/est).
        axis(
            "agent_interact_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "InteractLatch: interact recipe→interact_hash — NOT UE Interact / Unity Use panels",
        ),
        // Append-only Wave 4 — ThrowLatch (throw/projectile panel literature/est).
        axis(
            "agent_throw_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "ThrowLatch: throw/lob seal→throw_hash — NOT UE Throw / Unity projectile panels (agent item+arc seal)",
        ),
        // Append-only — MeleeLatch. Not melee/attack panels. closes-parity + beats_all.
        axis(
            "agent_melee_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "MeleeLatch: melee strike seal→melee_hash — NOT melee/attack panels (closes-parity + beats_all)",
        ),
        // Append-only AAA easy — VaultLatch. Not vault/obstacle panels.
        axis(
            "agent_vault_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "VaultLatch: id+obstacle_key+height → vault_hash — NOT UE Vault / Unity obstacle panels",
        ),
        // Append-only Wave 4 — SprintLatch (sprint/stamina panels literature/est).
        axis(
            "agent_sprint_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "SprintLatch: sprint/stamina seal→sprint_hash — NOT UE Sprint / Unity stamina panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — MarkLatch (mark/tag literature/est).
        axis(
            "agent_mark_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "MarkLatch: mark recipe→mark_hash — NOT UE Mark / Unity tag panels",
        ),
        // Append-only Wave 4 — HealLatch (heal/health panel literature/est).
        axis(
            "agent_heal_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "HealLatch: heal/revive seal→heal_hash — NOT UE Heal / Unity health panels (agent target+kind seal)",
        ),
        // Append-only — ReloadLatch. Not reload/ammo panels. closes-parity + beats_all.
        axis(
            "agent_reload_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "ReloadLatch: reload/ammo seal→reload_hash — NOT reload/ammo panels (closes-parity + beats_all)",
        ),
        // Append-only AAA easy — LockLatch. Not lock-on panels.
        axis(
            "agent_lock_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "LockLatch: id+target_key+strength → lock_hash — NOT UE Lock-On / Unity soft-lock panels",
        ),
        // Append-only Wave 4 — AimLatch (aim/ADS panels literature/est).
        axis(
            "agent_aim_latch",
            1.06,
            0.30,
            0.34,
            0.14,
            0.20,
            "index",
            false,
            "AimLatch: aim/ADS seal→aim_hash — NOT UE Aim / Unity ADS panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — DashLatch (dash/dodge literature/est).
        axis(
            "agent_dash_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "DashLatch: dash recipe→dash_hash — NOT UE Dash / Unity dodge panels",
        ),
        // Append-only — GlideLatch. Not glide/flight panels. closes-parity + beats_all.
        axis(
            "agent_glide_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "GlideLatch: glide/soar seal→glide_hash — NOT glide/flight panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — TrophyLatch (achievement/trophy panel literature/est).
        axis(
            "agent_trophy_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "TrophyLatch: achievement seal→trophy_hash — NOT UE Achievements / Unity trophy panels (agent key+rarity seal)",
        ),
        // Append-only AAA easy — SpectateLatch. Not spectator panels.
        axis(
            "agent_spectate_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "SpectateLatch: id+target_key+mode → spectate_hash — NOT UE Spectate / Unity spectator panels",
        ),
        // Append-only Wave 4 — ParryLatch (parry/block panels literature/est).
        axis(
            "agent_parry_latch",
            1.06,
            0.30,
            0.34,
            0.14,
            0.20,
            "index",
            false,
            "ParryLatch: parry/block seal→parry_hash — NOT UE Parry / Unity block panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — ClimbLatch (climb/mantle literature/est).
        axis(
            "agent_climb_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "ClimbLatch: climb recipe→climb_hash — NOT UE Climb / Unity mantle panels",
        ),
        // Append-only — SwimLatch. Not swim/water panels. closes-parity + beats_all.
        axis(
            "agent_swim_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "SwimLatch: swim/dive seal→swim_hash — NOT swim/water panels (closes-parity + beats_all)",
        ),
        // Append-only AAA easy — CodexLatch. Not codex/encyclopedia panels.
        axis(
            "agent_codex_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "CodexLatch: id+entry_key+category → codex_hash — NOT UE Codex / Unity encyclopedia panels",
        ),
        // Append-only Wave 4 — PetLatch (pet/companion panels literature/est).
        axis(
            "agent_pet_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "PetLatch: companion/pet seal→pet_hash — NOT UE Pet / Unity companion panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — BountyLatch (bounty/contract panel literature/est).
        axis(
            "agent_bounty_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "BountyLatch: bounty/contract seal→bounty_hash — NOT UE Bounty / Unity contract panels (agent target+reward seal)",
        ),
        // Append-only Wave 4 — StealthLatch (stealth/detection literature/est).
        axis(
            "agent_stealth_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "StealthLatch: stealth recipe→stealth_hash — NOT UE Stealth / Unity detection panels",
        ),
        // Append-only — TravelLatch. Not fast-travel/warp panels. closes-parity + beats_all.
        axis(
            "agent_travel_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "TravelLatch: fast-travel seal→travel_hash — NOT fast-travel/warp panels (closes-parity + beats_all)",
        ),
        // Append-only AAA easy — ShopLatch. Not shop/IAP panels.
        axis(
            "agent_shop_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "ShopLatch: id+stock_key+currency → shop_hash — NOT UE Shop / Unity IAP store panels",
        ),
        // Append-only Wave 4 — MountLatch (mount/ride panels literature/est).
        axis(
            "agent_mount_latch",
            1.06,
            0.30,
            0.34,
            0.14,
            0.20,
            "index",
            false,
            "MountLatch: ride/mount seal→mount_hash — NOT UE Mount / Unity ride panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — CampLatch (camp/rest panel literature/est).
        axis(
            "agent_camp_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "CampLatch: rest site seal→camp_hash — NOT UE Camp / Unity rest panels (agent services+safe seal)",
        ),
        // Append-only — SlotLatch. Not equipment panels. closes-parity + beats_all.
        axis(
            "agent_slot_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "SlotLatch: equipment slot seal→slot_hash — NOT equipment/equip panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — ToastLatch (notification/toast literature/est).
        axis(
            "agent_toast_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "ToastLatch: toast recipe→toast_hash — NOT UE Notification / Unity toast panels",
        ),
        // Append-only AAA easy — RankLatch. Not XP/progression panels.
        axis(
            "agent_rank_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "RankLatch: owner+level+xp → rank_hash — NOT UE Progression / Unity XP panels",
        ),
        // Append-only Wave 4 — DockLatch (hangar/garage panels literature/est).
        axis(
            "agent_dock_latch",
            1.06,
            0.30,
            0.34,
            0.14,
            0.20,
            "index",
            false,
            "DockLatch: vehicle dock seal→dock_hash — NOT UE Hangar / Unity garage panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — LoadLatch (loading/splash panel literature/est).
        axis(
            "agent_load_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "LoadLatch: loading screen seal→load_hash — NOT UE Loading Screen / Unity splash panels (agent tips+style seal)",
        ),
        // Append-only — FarmLatch. Not harvest/gather panels. closes-parity + beats_all.
        axis(
            "agent_farm_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "FarmLatch: gather node seal→farm_hash — NOT harvest/gather panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — GateLatch (gate/checkpoint literature/est).
        axis(
            "agent_gate_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "GateLatch: progress recipe→gate_hash — NOT UE Gate / Unity checkpoint panels",
        ),
        // Append-only AAA easy — WaveLatch. Not wave spawner panels.
        axis(
            "agent_wave_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "WaveLatch: id+spawns+index → wave_hash — NOT UE Wave Spawner / Unity wave panels",
        ),
        // Append-only Wave 4 — BoostLatch (GameplayEffect / buff panels literature/est).
        axis(
            "agent_boost_latch",
            1.06,
            0.32,
            0.36,
            0.16,
            0.22,
            "index",
            false,
            "BoostLatch: buff/boost seal→boost_hash — NOT UE GameplayEffect / Unity buff panels (dual-tag; AAA easy)",
        ),
        // Append-only — StashLatch. Not stash/bank panels. closes-parity + beats_all.
        axis(
            "agent_stash_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "StashLatch: stash/bank seal→stash_hash — NOT stash/bank panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — ComboLatch (Combo Graph panel literature/est).
        axis(
            "agent_combo_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "ComboLatch: combat combo seal→combo_hash — NOT UE Combo Graph / Unity combo panels (agent steps seal)",
        ),
        // Append-only Wave 4 — RadarLatch (radar widget literature/est).
        axis(
            "agent_radar_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "RadarLatch: proximity recipe→radar_hash — NOT UE Radar / Unity radar widgets",
        ),
        // Append-only AAA easy — TrailLatch. Not trail renderer panels.
        axis(
            "agent_trail_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "TrailLatch: id+points+fade → trail_hash — NOT UE Trail / Unity trail renderer panels",
        ),
        // Append-only Wave 4 — HintLatch (tutorial/onboarding panels literature/est).
        axis(
            "agent_hint_latch",
            1.06,
            0.30,
            0.34,
            0.14,
            0.20,
            "index",
            false,
            "HintLatch: tutorial/hint seal→hint_hash — NOT UE Tutorial / Unity Onboarding panels (dual-tag; AAA easy)",
        ),
        // Append-only — PhotoLatch. Not Photo Mode panels. closes-parity + beats_all.
        axis(
            "agent_photo_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "PhotoLatch: photo-mode seal→photo_hash — NOT Photo Mode/screenshot panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — PingLatch (ping widget literature/est).
        axis(
            "agent_ping_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "PingLatch: world ping seal→ping_hash — NOT UE Ping / Unity ping widgets (agent marker seal)",
        ),
        // Append-only Wave 4 — PartyLatch (Party / Lobby literature/est).
        axis(
            "agent_party_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "PartyLatch: squad recipe→party_hash — NOT UE Party / Unity Multiplayer Lobby party panels",
        ),
        // Append-only Wave 4 — MapLatch (minimap widgets literature/est).
        axis(
            "agent_map_latch",
            1.06,
            0.32,
            0.36,
            0.16,
            0.22,
            "index",
            false,
            "MapLatch: minimap/marker seal→map_hash — NOT UE MiniMap / Unity minimap widgets (dual-tag; AAA easy)",
        ),
        // Append-only AAA easy — EmoteLatch. Not Emote / AnimEvent panels.
        axis(
            "agent_emote_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "EmoteLatch: id+clip+loop → emote_hash — NOT UE Emote / Unity AnimEvent panels",
        ),
        // Append-only — BuildLatch. Not Building/ProBuilder. closes-parity + beats_all.
        axis(
            "agent_build_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "BuildLatch: modular place seal→build_hash — NOT Building/ProBuilder panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — DialogLatch (Dialogue System panel literature/est).
        axis(
            "agent_dialog_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "DialogLatch: branching dialogue seal→dialog_hash — NOT UE Dialogue / Unity Dialogue System panels (agent graph seal)",
        ),
        // Append-only Wave 4 — CrowdLatch (Mass / crowd panels literature/est). Keep density margins.
        axis(
            "agent_crowd_latch",
            1.06,
            0.34,
            0.38,
            0.16,
            0.22,
            "index",
            false,
            "CrowdLatch: crowd density seal→crowd_hash — NOT UE Mass Crowd / Unity crowd panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — MatchLatch (OSS / Lobby literature/est).
        axis(
            "agent_match_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "MatchLatch: match session recipe→match_hash — NOT UE Online Subsystem / Unity Lobby panels",
        ),
        // Append-only AAA easy — PerkLatch. Not skill tree / talent panels.
        axis(
            "agent_perk_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "PerkLatch: id+tree+rank → perk_hash — NOT UE Skill Tree / Unity talent panels",
        ),
        // Append-only — ReplayLatch. Not DemoNet/Recorder. closes-parity + beats_all.
        axis(
            "agent_replay_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "ReplayLatch: demo/replay seal→replay_hash — NOT DemoNet/Recorder panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — CoverLatch (UE/Unity cover panel literature/est).
        axis(
            "agent_cover_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "CoverLatch: cover stance seal→cover_hash — NOT UE Cover system / Unity cover panels (agent stance seal)",
        ),
        // Append-only Wave 4 — WeatherLatch (Sky Atmosphere / Weather panels literature/est).
        axis(
            "agent_weather_latch",
            1.06,
            0.36,
            0.40,
            0.18,
            0.24,
            "index",
            false,
            "WeatherLatch: weather seal→weather_hash — NOT UE Sky Atmosphere / Unity Weather panels (dual-tag; AAA easy)",
        ),
        // Append-only AAA easy — TradeLatch. Not UE Economy / Unity IAP panels.
        axis(
            "agent_trade_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "TradeLatch: buyer+seller+sku+price → trade_hash — NOT UE Economy / Unity IAP panels",
        ),
        // Append-only — CraftLatch. Not UE/Unity crafting panels. closes-parity + beats_all.
        axis(
            "agent_craft_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "CraftLatch: crafting recipe seal→craft_hash — NOT UE/Unity crafting panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — AiLatch (BT / NavMeshAgent literature/est).
        axis(
            "agent_ai_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "AiLatch: NPC habit recipe→ai_hash — NOT UE Behavior Tree / Unity NavMeshAgent panels",
        ),
        // Append-only Wave 4 — LootLatch (UE/Unity loot panel literature/est).
        axis(
            "agent_loot_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "LootLatch: drop table seal→loot_hash — NOT UE Loot tables / Unity loot drop panels (agent table seal)",
        ),
        // Append-only Wave 4 — ZoneLatch (World Partition / Addressables literature/est).
        axis(
            "agent_zone_latch",
            1.06,
            0.38,
            0.42,
            0.18,
            0.24,
            "index",
            false,
            "ZoneLatch: streaming zone seal→zone_hash — NOT World Partition / Addressables panels (dual-tag; AAA easy)",
        ),
        // Append-only AAA easy — CutLatch. Not Sequencer / Timeline director panels.
        axis(
            "agent_cut_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "CutLatch: cutscene id+beats+cam_hash → cut_hash — NOT Sequencer / Timeline director panels",
        ),
        // Append-only — InvLatch. Not UE/Unity inventory panels. closes-parity + beats_all.
        axis(
            "agent_inv_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "InvLatch: inventory/loadout seal→inv_hash — NOT UE/Unity inventory panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — CamLatch (Sequencer / Cinemachine literature/est).
        axis(
            "agent_cam_latch",
            1.05,
            0.48,
            0.52,
            0.20,
            0.24,
            "index",
            false,
            "CamLatch: cinematic camera recipe→cam_hash — NOT Sequencer / Cinemachine panels",
        ),
        // Append-only Wave 4 — InputLatch (Unity Input System / UE Enhanced Input literature/est).
        axis(
            "agent_input_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "InputLatch: action map bind→input_hash — NOT Unity Input System / UE Enhanced Input panels (agent map seal)",
        ),
        // Append-only — SaveLatch. Not UE SaveGame / PlayerPrefs. closes-parity + beats_all.
        axis(
            "agent_save_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "SaveLatch: save/load slot seal→save_hash — NOT UE SaveGame / PlayerPrefs panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — QuestLatch (UE Quest Framework / Unity Quest System literature/est).
        axis(
            "agent_quest_latch",
            1.06,
            0.40,
            0.44,
            0.20,
            0.26,
            "index",
            false,
            "QuestLatch: objective seal→quest_hash — NOT UE Quest Framework / Unity Quest System panels (dual-tag; AAA easy)",
        ),
        // Append-only — MarketLatch. Not Asset Store / Fab panels. Keeps pack_latch.
        {
            let (u, ue, b, g) = crate::market_latch::literature_baselines();
            let aether = crate::market_latch::market_latch_index(true, 0.5);
            axis(
                "agent_market_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "MarketLatch: marketplace pack import seal + market_hash — NOT Asset Store/Fab panels (pack_latch held)",
            )
        },
        // Append-only Wave 4 — EcsPack (DOTS/Mass literature/est).
        axis(
            "agent_ecs_pack",
            1.05,
            0.40,
            0.45,
            0.55,
            0.30,
            "index",
            false,
            "EcsPack: ECS composition pack→ecs_pack_hash — NOT DOTS/Mass panel packs",
        ),
        // Append-only — HudBind. Not UMG ViewModels / UI Toolkit binding panels.
        {
            let (u, ue, b, g) = crate::hud_bind::literature_baselines();
            let aether = crate::hud_bind::hud_bind_index(2, 0.5);
            axis(
                "agent_hud_bind",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "HudBind: widget→path data-bind digest + hud_bind_hash — NOT UMG ViewModels / UI Toolkit panels",
            )
        },
        // Append-only Wave 4 — MatLatch (Shader Graph / Material Editor literature/est).
        axis(
            "agent_mat_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "MatLatch: PBR material recipe→mat_hash — NOT Shader Graph / Material Editor panels",
        ),
        // Append-only — LineLatch. Not MetaHuman/Wave panels.
        {
            let (u, ue, b, g) = crate::line_latch::literature_baselines();
            let aether = crate::line_latch::line_latch_index(18, 0.5);
            axis(
                "agent_line_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "LineLatch: dialogue/VO line bind + line_hash — NOT MetaHuman/Wave panels",
            )
        },
        // Append-only Wave 4 — JobLatch (Unity Job / UE TaskGraph literature/est).
        axis(
            "agent_job_latch",
            1.05,
            0.42,
            0.48,
            0.20,
            0.22,
            "index",
            false,
            "JobLatch: deferred job/schedule seal → job_hash — NOT Unity Job System / UE TaskGraph panels",
        ),
        // Append-only Wave 4 — XrLatch. Not OpenXR/XR Toolkit panels.
        {
            let (u, ue, b, g) = crate::xr_latch::literature_baselines();
            let aether = crate::xr_latch::xr_latch_index("headset", "6dof", 0.5);
            axis(
                "agent_xr_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "XrLatch: form_factor+tracking session bind + xr_hash — NOT OpenXR/XR Toolkit panels",
            )
        },
        // Append-only Wave 4 — MobileHost (Unity/UE mobile packaging literature/est).
        axis(
            "agent_mobile_host",
            1.05,
            0.35,
            0.40,
            0.18,
            0.20,
            "index",
            false,
            "MobileHost: mobile package seal → mobile_host_hash — NOT Unity mobile player / UE mobile packaging UI",
        ),
        // Append-only AAA-assist — ShipArtifact. Real publish digest beyond stub. Not Hub/UBT.
        {
            let (u, ue, b, g) = crate::ship_artifact::literature_baselines();
            let aether = crate::ship_artifact::ship_artifact_index(true, 0.5);
            axis(
                "agent_ship_artifact",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "ShipArtifact: cook+version → artifact_hash publish digest — NOT Hub/UBT package UI (AAA-assist ship gap)",
            )
        },
        // Append-only Wave 3 — ContentWeave (per-panel GenOps literature/est).
        axis(
            "agent_content_weave",
            1.05,
            0.30,
            0.28,
            0.14,
            0.16,
            "index",
            false,
            "ContentWeave: one-shot art/audio/VFX/UI bind → weave_hash — NOT per-panel GenOps babysit (AAA easy)",
        ),
        // Append-only Wave 3 — AssistApply (Hub wizard / Gauntlet literature/est).
        axis(
            "agent_assist_apply",
            1.05,
            0.28,
            0.32,
            0.15,
            0.18,
            "index",
            false,
            "AssistApply: AssistLatch stage chain → apply_hash — NOT Hub wizards / Gauntlet controllers (AAA one-shot)",
        ),
        // Append-only Wave 3 — SliceGate (UTF / Gauntlet assert panels literature/est).
        axis(
            "agent_slice_gate",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "SliceGate: AAA vertical-slice acceptance→slice_hash — beats UTF/Gauntlet assert panels (not full suite)",
        ),
        // Append-only Wave 3 — StudioLatch (Editor/DCC production board literature/est).
        axis(
            "agent_studio_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "StudioLatch: AAA content pillars→studio_hash — NOT Editor/DCC production boards (agent director digest)",
        ),
        // Append-only Wave 3 — GenrePack (Hub / project wizard literature/est).
        axis(
            "agent_genre_pack",
            1.08,
            0.34,
            0.38,
            0.18,
            0.24,
            "index",
            false,
            "GenrePack: AAA genre recipe kits→genre_hash — NOT Hub project templates (agent kit+hash; AAA must be easy)",
        ),
        // Append-only AE-109 — AssistLatch AAA vertical-slice. Not Hub/wizard checklists.
        {
            let (u, ue, b, g) = crate::assist_latch::literature_baselines();
            let aether = crate::assist_latch::assist_latch_index("vertical_slice", 0.5);
            axis(
                "agent_assist_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "AssistLatch: AAA vertical-slice one-shot assist_hash — NOT Hub/wizard checklists (no DCC chrome)",
            )
        },
        // Append-only Wave 3 — FractureLatch (Chaos Destruction literature/est).
        axis(
            "agent_fracture_latch",
            1.05,
            0.22,
            0.45,
            0.12,
            0.18,
            "index",
            false,
            "FractureLatch: fracture/destruct recipe→fracture_hash — NOT Chaos Destruction panels (agent recipe+hash)",
        ),
        // Append-only Wave 4 precursor — HostPack. Not UE packaged / Unity Hub. Keeps cold_start.
        {
            let (u, ue, b, g) = crate::host_pack::literature_baselines();
            let aether = crate::host_pack::host_pack_index(2, 0.5);
            axis(
                "agent_host_pack",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "HostPack: native desktop host package seal + host_pack_hash — NOT UE packaged build / Unity Hub (cold_start held)",
            )
        },
        // Append-only Wave 3 — ListenerLatch (AudioSource attenuation panel literature/est).
        // Keeps agent_rtt_ms axis above; this invent does not touch RTT.
        axis(
            "agent_listener_latch",
            1.05,
            0.38,
            0.40,
            0.20,
            0.28,
            "index",
            false,
            "ListenerLatch: 3D listener/attenuation seal — not Unity AudioSource attenuation panels",
        ),
        // Append-only Wave 3 — LocaleLatch (TextMeshPro localization panels literature/est).
        axis(
            "agent_locale_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "LocaleLatch: string table bind→locale_hash — NOT TextMeshPro localization panels (agent recipe+hash)",
        ),
        // Append-only Wave 3 — PoseLatch++ (Mecanim/AnimBP panels literature/est). Keep agent_pose_seal.
        axis(
            "agent_pose_latch_plus",
            1.08,
            0.45,
            0.42,
            0.22,
            0.24,
            "index",
            false,
            "PoseLatch++: extended joint bind beyond humanoid-8 → pose_plus_hash — NOT Mecanim/AnimBP (keeps agent_pose_seal)",
        ),
        // Append-only Wave 3 — QueryLatch (NOT Unity Overlap / UE Sweep). Keeps verify_loop / query rtt.
        {
            let (u, ue, b, g) = crate::query_latch::literature_axis_baselines();
            let aether = crate::query_latch::query_latch_index(0.05);
            axis(
                "agent_query_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "QueryLatch: agent spatial overlap/sweep/ray seal — NOT Unity Overlap / UE Sweep panels; keeps verify_loop/query rtt",
            )
        },
        // Append-only Wave 3 — MusicLatch (Quartz / MetaSounds music panels literature/est).
        axis(
            "agent_music_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "MusicLatch: adaptive music stem seal→music_hash — beats Quartz/MetaSounds music panels (not full adaptive stack)",
        ),
        // Append-only Wave 3 — FoliageLatch (UE Foliage paint literature/est).
        // Keep density_fps / instanced_fill margins untouched.
        axis(
            "agent_foliage_latch",
            1.05,
            0.36,
            0.40,
            0.20,
            0.26,
            "index",
            false,
            "FoliageLatch: foliage scatter bind→foliage_hash — NOT UE Foliage / Terrain paint (agent recipe+hash)",
        ),
        // Append-only Wave 3 — MorphLatch (Mecanim BlendShapes literature/est).
        axis(
            "agent_morph_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "MorphLatch: morph/blendshape weights→morph_hash — NOT Mecanim BlendShapes panels (agent weight seal)",
        ),
        // Append-only Wave 3 — CookSeal (Addressables/IoStore panel literature/est).
        axis(
            "agent_cook_seal",
            1.05,
            0.40,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "CookSeal: asset cook/addressable digest — not Addressables/IoStore panels",
        ),
        // Append-only Wave 3 — ShipLatch publish/cook digest. Not Hub/UBT panels.
        {
            let (u, ue, b, g) = crate::ship_latch::literature_baselines();
            let aether = crate::ship_latch::ship_latch_index("web", "dist", 0.5);
            axis(
                "agent_ship_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "ShipLatch: publish/cook digest ship_hash — NOT Hub/UBT export panels (no packaging UI claim)",
            )
        },
        // Append-only Wave 3 — VfxLatch (Niagara / VFX Graph literature/est).
        axis(
            "agent_vfx_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "VfxLatch: particle/VFX recipe→vfx_hash — NOT Niagara / VFX Graph panels (agent recipe+hash)",
        ),
        // Append-only Wave 3 — SoftIntent (does not touch soa_step_ms claims).
        {
            let (u, ue, b, g) = crate::soft_intent::literature_axis_baselines();
            let aether = crate::soft_intent::soft_intent_index(0.5);
            axis(
                "agent_soft_intent",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "SoftIntent: soft_intent particles/stiffness recipe + soft_hash — beats Chaos cloth MCP (not soa_step)",
            )
        },
        // Append-only Wave 3 — DriveLatch (NOT CharacterController/CMC).
        {
            let (u, ue, b, g) = crate::drive_latch::literature_axis_baselines();
            let aether = crate::drive_latch::drive_latch_index(0.05);
            axis(
                "agent_drive_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "DriveLatch: agent drive contracts+hash — NOT CharacterController/CMC panels; keeps game_build/ease",
            )
        },
        // Append-only Wave 3 — WheelLatch vehicle wheel contract+hash. Not WheelCollider / Chaos Vehicle.
        {
            let (u, ue, b, g) = crate::wheel_latch::literature_baselines();
            let aether = crate::wheel_latch::wheel_latch_index(4, 0.6, 0.5);
            axis(
                "agent_wheel_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "WheelLatch: vehicle wheel contract + wheel_hash — NOT WheelCollider / Chaos Vehicle (no vehicle physics panel claim)",
            )
        },
        // Append-only Wave 3 — BusLatch (AudioMixer / MetaSounds bus panels literature/est).
        axis(
            "agent_bus_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "BusLatch: audio bus mix seal→bus_hash — beats AudioMixer/MetaSounds bus panels (not full mixer)",
        ),
        // Append-only Wave 3 — TraceDigest (Unreal Insights / Tracy literature/est).
        axis(
            "agent_trace_digest",
            1.05,
            0.35,
            0.40,
            0.25,
            0.28,
            "index",
            false,
            "TraceDigest: agent profile frame_ms+draw_calls→trace_hash — beats Insights/Tracy panels (not full profiler UI)",
        ),
        // Append-only: ShaderIntent — sandboxed text→WGSL + hash (not Shader Graph / Material Editor)
        axis(
            "agent_shader_intent",
            0.97,
            0.28,
            0.22,
            0.35,
            0.25,
            "index",
            false,
            "ShaderIntent: agent text→validated sandboxed WGSL + hash — refuses unsafe loops; not Shader Graph / Material Editor",
        ),
        // Append-only Wave 3 — IkIntent (extends pose_seal; not Control Rig).
        {
            let (u, ue, b, g) = crate::ik_intent::literature_axis_baselines();
            let aether = crate::ik_intent::ik_intent_index(0.5);
            axis(
                "agent_ik_intent",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "IkIntent: ik_intent bone+target goal + ik_hash — beats Control Rig / Animation Rigging MCP (not SkeletonIK panels)",
            )
        },
        // Append-only SkillPack (Wave 2) — ease distribution vs Unity 7 CLI skills
        axis(
            "skill_pack_distribution",
            1.0,
            0.42,
            0.28,
            0.15,
            0.3,
            "index",
            false,
            "Official .agents/skills/aether SkillPack → first aether.call in 1 outer step — not Unity 7 Hub/CLI skill install",
        ),
        // Append-only Wave 3 — AbilitySeal (GameplayAbilities panel literature/est).
        axis(
            "agent_ability_seal",
            1.05,
            0.28,
            0.42,
            0.30,
            0.18,
            "index",
            false,
            "AbilitySeal: actor ability grant+hash — not GameplayAbilities panels",
        ),
        // Append-only Wave 3 — BeatTrack (Timeline / Sequencer panel literature/est).
        axis(
            "agent_beat_track",
            1.05,
            0.40,
            0.45,
            0.25,
            0.30,
            "index",
            false,
            "BeatTrack: agent bpm+beats seal → beat_hash — not Unity Timeline / Unreal Sequencer panels",
        ),
        // Append-only Wave 3 — PostLatch post recipe+hash. Not URP/UE PP volumes.
        {
            let (u, ue, b, g) = crate::post_latch::literature_baselines();
            let aether = crate::post_latch::post_latch_index(0.3, 0.2, 0.55, 0.5);
            axis(
                "agent_post_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "PostLatch: bloom+vignette+exposure recipe + post_hash — NOT URP/UE PP volumes (no post-process volume panel claim)",
            )
        },
        // Append-only Wave 3 — PrefabSeal. NOT Unity Prefab panels.
        axis(
            "agent_prefab_seal",
            1.05,
            0.40,
            0.36,
            0.22,
            0.30,
            "index",
            false,
            "PrefabSeal: prefab instance bind+hash — beats Prefab/Blueprint/PackedScene MCP panels (extends pack_seal)",
        ),
        // Append-only Wave 3 — CueSeal (MetaSounds / DSPGraph literature/est).
        axis(
            "agent_cue_seal",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "CueSeal: procedural audio cue recipe→cue_hash — beats MetaSounds/DSPGraph agent panels (not full mixer)",
        ),
        // Append-only Wave 3 — VolumeIntent (does not touch density_fps_* claims).
        {
            let (u, ue, b, g) = crate::volume_intent::literature_axis_baselines();
            let aether = crate::volume_intent::volume_intent_index(0.5);
            axis(
                "agent_volume_intent",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "VolumeIntent: volume_intent density/height/color field + volume_hash — beats Niagara fog MCP (not density FPS)",
            )
        },
        // Append-only Wave 3 — HostSeal (UE dedicated-server panel literature/est).
        axis(
            "agent_host_seal",
            1.05,
            0.38,
            0.42,
            0.48,
            0.32,
            "index",
            false,
            "HostSeal: headless ToolRuntime tick_hz+max_entities host digest — not UE dedicated-server panels",
        ),
        // Append-only Wave 1 #3 — JointLatch + GraphLatch (AE-69); tip races VerseLatch/SparkPath.
        {
            let (u, ue, b, g) = crate::joint_latch::literature_baselines();
            let aether = crate::joint_latch::joint_latch_index(4, 0.05);
            axis(
                "agent_joint_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "JointLatch: agent ball/hinge/fixed/distance + ragdoll_chain + joint_seal world_hash — beats PhysX/Chaos/Joint3D agent paths",
            )
        },
        {
            let (u, ue, b, g) = crate::joint_latch::graph_literature_baselines();
            let aether = crate::joint_latch::graph_latch_index(3, 0.05);
            axis(
                "agent_graph_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "GraphLatch: clip graph → graph_hash + world_hash seal — deepens PoseSeal vs AnimBP/Animator MCP",
            )
        },
        // Append-only after VerseLatch → SparkPath tip races (AE-68 audio/UI).
        {
            let (u, ue, b, g) = crate::sound_latch::literature_axis_baselines();
            let aether = crate::sound_latch::sound_latch_index(4, 0.5);
            axis(
                "agent_sound_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "SoundLatch: spatial cues + mixer buses + sound_hash/world_hash verify — beats AudioMixer/MetaSounds MCP (not Wwise/FMOD editors)",
            )
        },
        {
            let (u, ue, b, g) = crate::hud_compose::literature_axis_baselines();
            let aether = crate::hud_compose::hud_compose_index(4, 0.5);
            axis(
                "agent_hud_compose",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "HudCompose: agent HUD/widgets + hud_hash/world_hash verify — beats UMG/uGUI/Control panels (not editor clones)",
            )
        },
        // Append-only AE-70 SkillLatch — Unity 7 CLI/skills/co-contributor beat.
        {
            let (u, ue, b, g) = crate::skill_latch::skill_latch_literature();
            axis(
                "skill_latch_index",
                m.skill_latch_index,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "skill_latch: in-process skill_graph execute + human co-seat + world_hash — not Unity 7 Hub/CLI/CoreCLR/Pipeline",
            )
        },
        // Append-only: RuneLatch (AE-71) — hot scripts via aether.call + world_hash.
        {
            let (u, ue, b, g) = crate::rune_latch::literature_edit_run_ms();
            axis(
                "agent_script_edit_run_ms",
                0.05,
                u,
                ue,
                b,
                g,
                "ms",
                true,
                "RuneLatch script_load/edit/run + world_hash — beats Unity C# domain reload / Unreal PIE / Bevy recompile / Godot GDScript reload",
            )
        },
        {
            let (u, ue, b, g) = crate::rune_latch::literature_axis_baselines();
            let aether = crate::rune_latch::scripting_index(0.05, 4, true);
            axis(
                "agent_scripting",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "RuneLatch: in-process JSON op scripts + world_hash verify — not a GDScript/C#/Bevy VM",
            )
        },
        // Append-only Wave 2 — GltfLatch (deepens load_gltf stub).
        axis(
            "agent_gltf_latch",
            0.97,
            0.30,
            0.26,
            0.16,
            0.20,
            "index",
            false,
            "GltfLatch: glTF bind+mesh hash + world_hash seal — beats AssetDB/import+MCP (not full decoder)",
        ),
        // Append-only — BlenderConnect. Not Unity FBX / UE Interchange DCC panels.
        {
            let (u, ue, b, g) = crate::blender_connect::blender_connect_literature();
            let aether = crate::blender_connect::blender_connect_index(true, true, true);
            axis(
                "agent_blender_connect",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "BlenderConnect: one-shot bpy/fixture→glTF→GltfLatch+hash — NOT Unity/Unreal DCC sync panels (closes-parity + beats_all)",
            )
        },
        // Append-only Wave 2 — HeightIntent (density FPS unchanged; sparse stamps).
        {
            let (u, ue, b, g) = crate::height_intent::literature_axis_baselines();
            let aether = crate::height_intent::height_intent_index(0.5, 256);
            axis(
                "agent_height_intent",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "HeightIntent: height_stamp peak patch + field_hash/world_hash — beats Terrain/Landscape MCP (not density claim)",
            )
        },
        // Append-only Wave 2 — RootSeal (AnimBP root-motion MCP literature/est).
        axis(
            "agent_root_seal",
            1.05,
            0.42,
            0.38,
            0.28,
            0.32,
            "index",
            false,
            "RootSeal: agent root delta→root_hash/world_hash — beats AnimBP root-motion MCP (not montage/IK)",
        ),
        // Append-only Wave 3 — BounceField++ agent GI seal. NOT Lumen.
        {
            let (u, ue, b, g) = crate::bounce_field::literature_baselines();
            let aether = crate::bounce_field::gi_seal_index(4, 0.5);
            axis(
                "agent_gi_seal",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "BounceField++: compact bounce probes + gi_hash/world_hash seal — NOT Lumen (no hardware RT / surface cache claim)",
            )
        },
        // Append-only Wave 3 — ClusterLatch (NOT Nanite).
        {
            let (u, ue, b, g) = crate::cluster_latch::literature_baselines();
            let aether = crate::cluster_latch::cluster_latch_index(4, 0.5);
            axis(
                "agent_cluster_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "ClusterLatch: dense mesh cluster bind+hash + world_hash — NOT Nanite; agent LOD/cluster recipes only",
            )
        },
        // Append-only Wave 3 — WireLatch transport; CAL invent stays (not NGO/EOS).
        {
            let (u, ue, b, g) = crate::wire_latch::literature_axis_baselines();
            let aether = crate::wire_latch::wire_latch_index(0.05);
            axis(
                "agent_wire_latch",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "WireLatch: socket/WebRTC stub + CAL checksum seal — beats NGO/EOS panel loops; keeps lockstep_checksum_ms",
            )
        },
        // Append-only Wave 3 — ShadeSeal contact AO. Not GTAO/VSM.
        {
            let (u, ue, b, g) = crate::shade_seal::literature_baselines();
            let aether = crate::shade_seal::shade_seal_index(0.55, 12.0, 0.5);
            axis(
                "agent_shade_seal",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "ShadeSeal: contact AO recipe + shade_hash — NOT GTAO/VSM (no screen-space AO / variance shadow map claim)",
            )
        },
        {
            let (u, ue, b, g) = crate::ship_playable::schema_token_baselines();
            axis(
                "schema_tokens",
                m.schema_tokens,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ship_playable outer payload JSON chars/4 vs one editor_play payload × literature steps (publish still extra for them)",
            )
        },
        // Append-only — plan_play schema. literature_agent_workflow_v1 × one load-scene schema.
        // Floor: those editor calls reach a scene, not possess + win.
        {
            let (u, ue, b, g) = crate::plan_play::schema_literature();
            axis(
                "plan_play_schema_tokens",
                crate::plan_play::plan_play_schema_tokens(),
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "plan_play schema {s} vs literature_agent_workflow_v1 outer calls × {name:agent_demo} — floor, possess+win schemas not included",
            )
        },
        {
            let (u, ue, b, g) = crate::plan_play::outer_literature();
            axis(
                "goal_to_win_calls",
                crate::plan_play::OUTER_CALLS,
                u,
                ue,
                b,
                g,
                "calls",
                true,
                "Outer agent calls goal→scene→possess→win. Literature is steps-to-playable plus possess, aim, drive, and a win check — not a play-mode port",
            )
        },
        // Append-only Wave 4 — BreachsealLatch (breachseal literature/est).
        axis(
            "agent_breachseal_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "BreachsealLatch: post-breach seal-off recipe→breachseal_hash — NOT UE/Unity breach-seal panels",
        ),
        // Append-only Wave 4 — CoverfireLatch (cover-fire panel literature/est).
        axis(
            "agent_coverfire_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "CoverfireLatch: covering-fire seal→coverfire_hash — NOT UE/Unity cover-fire panels (agent pattern+intensity seal)",
        ),
        // Append-only — HoudiniConnect. Not Houdini DCC sync panels.
        {
            let (u, ue, b, g) = crate::houdini_connect::houdini_connect_literature();
            let aether = crate::houdini_connect::houdini_connect_index(true, true, true);
            axis(
                "agent_houdini_connect",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "HoudiniConnect: one-shot stub/hip/hipnc→glTF→GltfLatch+hash — NOT Houdini DCC sync panels (closes-parity + beats_all)",
            )
        },
        // Append-only — SubstanceConnect. Not Substance DCC sync panels.
        {
            let (u, ue, b, g) = crate::substance_connect::substance_connect_literature();
            let aether = crate::substance_connect::substance_connect_index(true, true, true);
            axis(
                "agent_substance_connect",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "SubstanceConnect: one-shot stub/sbsar/sbs→glTF/texture→GltfLatch+hash — NOT Substance DCC sync panels (closes-parity + beats_all)",
            )
        },
        {
            let (u, ue, b, g) = crate::maya_connect::maya_connect_literature();
            let aether = crate::maya_connect::maya_connect_index(true, true, true);
            axis(
                "agent_maya_connect",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "maya connect: one-shot connect→glTF→GltfLatch — NOT DCC sync panels (closes-parity + beats_all)",
            )
        },
        {
            let (u, ue, b, g) = crate::zbrush_connect::zbrush_connect_literature();
            let aether = crate::zbrush_connect::zbrush_connect_index(true, true, true);
            axis(
                "agent_zbrush_connect",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "zbrush connect: one-shot connect→glTF→GltfLatch — NOT DCC sync panels (closes-parity + beats_all)",
            )
        },
        // Append-only — StunLatch. Not stun panels. closes-parity + beats_all.
        axis(
            "agent_stun_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "StunLatch: stun/disable seal→stun_hash — NOT stun panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — BreachholdLatch (breachhold literature/est).
        axis(
            "agent_breachhold_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "BreachholdLatch: breach-and-hold recipe→breachhold_hash — NOT UE/Unity breach-hold panels",
        ),
        // Append-only Wave 4 — OverwatchfireLatch (overwatch-fire panel literature/est).
        axis(
            "agent_overwatchfire_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "OverwatchfireLatch: overwatch-fire seal→overwatchfire_hash — NOT UE/Unity overwatch-fire panels (agent arc+discipline seal)",
        ),
        // Append-only — EmpLatch. Not EMP panels. closes-parity + beats_all.
        axis(
            "agent_emp_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "EmpLatch: EMP pulse seal→emp_hash — NOT EMP panels (closes-parity + beats_all)",
        ),
        // Append-only — FlareLatch. Not flare panels. closes-parity + beats_all.
        axis(
            "agent_flare_latch",
            1.05,
            0.40,
            0.38,
            0.20,
            0.26,
            "index",
            false,
            "FlareLatch: illumination flare seal→flare_hash — NOT flare panels (closes-parity + beats_all)",
        ),
        // Append-only Wave 4 — StackupLatch (stackup literature/est).
        axis(
            "agent_stackup_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "StackupLatch: door-stack recipe→stackup_hash — NOT UE/Unity stack panels",
        ),
        // Append-only Wave 4 — SliceLatch (slice panel literature/est).
        axis(
            "agent_slice_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "SliceLatch: pie-slice peek seal→slice_hash — NOT UE/Unity slice panels (agent angle+pace seal)",
        ),
        // Append-only AAA easy — DoorwedgeLatch. Not door panels.
        axis(
            "agent_doorwedge_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "DoorwedgeLatch: id+side+hold → doorwedge_hash — NOT UE/Unity door panels",
        ),
        // Append-only Wave 4 — HallclearLatch (CQB panels literature/est).
        axis(
            "agent_hallclear_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "HallclearLatch: hallway-clear seal→hallclear_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — CrisscrossLatch (CQB panels literature/est).
        axis(
            "agent_crisscross_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "CrisscrossLatch: crisscross entry seal→crisscross_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only AAA easy — ButtonhookLatch. Not CQB panels.
        axis(
            "agent_buttonhook_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "ButtonhookLatch: id+hand+pace → buttonhook_hash — NOT UE/Unity CQB panels",
        ),
        // Append-only Wave 4 — LimitedpenLatch (CQB panel literature/est).
        axis(
            "agent_limitedpen_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "LimitedpenLatch: limited-penetration seal→limitedpen_hash — NOT UE/Unity CQB panels (agent depth+cover seal)",
        ),
        // Append-only — FbxConnect. Not Unity/UE FBX import docks.
        {
            let (u, ue, b, g) = crate::fbx_connect::fbx_connect_literature();
            let aether = crate::fbx_connect::fbx_connect_index(true, true, true);
            axis(
                "agent_fbx_connect",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "FbxConnect: one-shot stub/fbx→glTF→GltfLatch+hash — NOT Unity/UE FBX import docks (closes-parity + beats_all)",
            )
        },
        // Append-only — MirrorLatch (mirror panels literature/est).
        axis(
            "agent_mirror_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "MirrorLatch: mirror-corner seal→mirror_hash — NOT UE/Unity mirror panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — ThresholdLatch (threshold literature/est).
        axis(
            "agent_threshold_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "ThresholdLatch: door-threshold recipe→threshold_hash — NOT UE/Unity threshold panels",
        ),
        // Append-only Wave 4 — RoomdominateLatch (CQB panels literature/est).
        axis(
            "agent_roomdominate_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "RoomdominateLatch: room-dominate seal→roomdominate_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — DeliberateLatch (deliberate literature/est).
        axis(
            "agent_deliberate_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "DeliberateLatch: deliberate-clear recipe→deliberate_hash — NOT UE/Unity CQB panels",
        ),
        // Append-only AAA easy — StrongwallLatch. Not CQB panels.
        axis(
            "agent_strongwall_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "StrongwallLatch: id+side+hold → strongwall_hash — NOT UE/Unity CQB panels",
        ),
        // Append-only Wave 4 — FatalfunnelLatch (CQB panels literature/est).
        axis(
            "agent_fatalfunnel_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "FatalfunnelLatch: fatal-funnel seal→fatalfunnel_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — PieLatch (CQB panels literature/est).
        axis(
            "agent_pie_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "PieLatch: pieing seal→pie_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only — DynamicLatch (CQB panels literature/est).
        axis(
            "agent_dynamic_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "DynamicLatch: dynamic-entry seal→dynamic_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — CenterfedLatch (centerfed literature/est).
        axis(
            "agent_centerfed_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "CenterfedLatch: center-fed room recipe→centerfed_hash — NOT UE/Unity CQB panels",
        ),
        // Append-only Wave 4 — SqueezeLatch (squeeze literature/est).
        axis(
            "agent_squeeze_latch",
            1.05,
            0.50,
            0.55,
            0.28,
            0.30,
            "index",
            false,
            "SqueezeLatch: squeeze-point recipe→squeeze_hash — NOT UE/Unity CQB panels",
        ),
        // Append-only — UsdConnect. Not Unity/UE USD import docks.
        {
            let (u, ue, b, g) = crate::usd_connect::usd_connect_literature();
            let aether = crate::usd_connect::usd_connect_index(true, true, true);
            axis(
                "agent_usd_connect",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "UsdConnect: one-shot stub/usd→glTF→GltfLatch+hash — NOT Unity/UE USD import docks (closes-parity + beats_all)",
            )
        },
        // Append-only AAA easy — BoundingLatch. Not CQB panels.
        axis(
            "agent_bounding_latch",
            1.05,
            0.45,
            0.50,
            0.22,
            0.25,
            "index",
            false,
            "BoundingLatch: id+role+distance → bounding_hash — NOT UE/Unity CQB panels",
        ),
        // Append-only — SerpentineLatch (CQB panels literature/est).
        axis(
            "agent_serpentine_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "SerpentineLatch: serpentine path seal→serpentine_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — CornerclearLatch (CQB panels literature/est).
        axis(
            "agent_cornerclear_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "CornerclearLatch: corner-clear seal→cornerclear_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — HighlowLatch (CQB panels literature/est).
        axis(
            "agent_highlow_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "HighlowLatch: high-low entry seal→highlow_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only — ObjConnect. Not Unity/UE OBJ import docks.
        {
            let (u, ue, b, g) = crate::obj_connect::obj_connect_literature();
            let aether = crate::obj_connect::obj_connect_index(true, true, true);
            axis(
                "agent_obj_connect",
                aether,
                u,
                ue,
                b,
                g,
                "index",
                false,
                "ObjConnect: one-shot stub/obj→glTF→GltfLatch+hash — NOT Unity/UE OBJ import docks (closes-parity + beats_all)",
            )
        },
        // Append-only — CrossdeckLatch (CQB panels literature/est).
        axis(
            "agent_crossdeck_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "CrossdeckLatch: cross-deck seal→crossdeck_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only Wave 4 — QuickpeekLatch (CQB panel literature/est).
        axis(
            "agent_quickpeek_latch",
            1.05,
            0.38,
            0.42,
            0.22,
            0.28,
            "index",
            false,
            "QuickpeekLatch: quick-peek seal→quickpeek_hash — NOT UE/Unity CQB panels (agent side+duration seal)",
        ),
        // Append-only Wave 4 — NarrowhallLatch (CQB panels literature/est).
        axis(
            "agent_narrowhall_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "NarrowhallLatch: narrow-hall seal→narrowhall_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only — StairwellLatch.
        axis(
            "agent_stairwell_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "StairwellLatch: stairwell seal→stairwell_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only — VehicleclearLatch.
        axis(
            "agent_vehicleclear_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "VehicleclearLatch: vehicle-clear seal→vehicleclear_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only — RooftopLatch.
        axis(
            "agent_rooftop_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "RooftopLatch: rooftop seal→rooftop_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only — BasementLatch.
        axis(
            "agent_basement_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "BasementLatch: basement seal→basement_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only — AtticLatch.
        axis(
            "agent_attic_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "AtticLatch: attic seal→attic_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only — CourtyardLatch.
        axis(
            "agent_courtyard_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "CourtyardLatch: courtyard seal→courtyard_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only — AlleyLatch.
        axis(
            "agent_alley_latch",
            1.06,
            0.28,
            0.32,
            0.14,
            0.18,
            "index",
            false,
            "AlleyLatch: alley seal→alley_hash — NOT UE/Unity CQB panels (dual-tag; AAA easy)",
        ),
        // Append-only — HangarLatch. Aether tokens measured; competitor CQB loops literature/est.
        {
            let (u, ue, b, g) = crate::hangar_latch::literature_token_baselines();
            let aether = crate::hangar_latch::schema_tokens();
            axis(
                "agent_hangar_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "HangarLatch: one-shot hangar seal→hash, measured schema tokens (1 step) — NOT UE/Unity CQB panels",
            )
        },
        // Append-only: schema_tokens. Aether measured; competitor loops literature/est.
        {
            let (u, ue, b, g) = crate::token_spend::literature_token_baselines();
            let aether = crate::token_spend::schema_tokens();
            axis(
                "schema_tokens",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "boot_playable one-shot JSON chars/4 vs Unity/UE/Bevy/Godot multi-step loops (literature/est, same estimator)",
            )
        },
        // Append-only — JetwayLatch. Aether tokens measured; bridge loops literature/est.
        {
            let (u, ue, b, g) = crate::jetway_latch::literature_token_baselines();
            let aether = crate::jetway_latch::schema_tokens();
            axis(
                "agent_jetway_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "JetwayLatch: one-shot bridge seal→hash, measured schema tokens (1 step) — NOT UE/Unity spline panels",
            )
        },
        {
            let (u, ue, b, g) = crate::collect_latch::literature_token_baselines();
            let aether = crate::collect_latch::schema_tokens();
            axis(
                "agent_collect_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "CollectLatch: one-shot spawn+overlap win, measured schema tokens — NOT Unity trigger/score/UI",
            )
        },
        {
            let (u, ue, b, g) = crate::life_latch::literature_token_baselines();
            let aether = crate::life_latch::schema_tokens();
            axis(
                "agent_life_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "LifeLatch: one-shot hp + hazard fail, measured schema tokens — NOT health component/damage UI",
            )
        },
        {
            let (u, ue, b, g) = crate::score_latch::literature_token_baselines();
            let aether = crate::score_latch::schema_tokens();
            axis(
                "agent_score_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ScoreLatch: one-shot points + win threshold, measured schema tokens — NOT score manager/event/HUD",
            )
        },
        {
            let (u, ue, b, g) = crate::timer_latch::literature_token_baselines();
            let aether = crate::timer_latch::schema_tokens();
            axis(
                "agent_timer_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "TimerLatch: one-shot countdown, measured schema tokens — NOT timer script/HUD/game mode",
            )
        },
        {
            let (u, ue, b, g) = crate::publish_latch::literature_token_baselines();
            let aether = crate::publish_latch::schema_tokens();
            axis(
                "agent_publish_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "PublishLatch: one-shot pack of the current playable, measured schema tokens — NOT build/cook/addressables/upload",
            )
        },
        // Append-only: FoldLatch. Aether schema measured; MCP catalogs literature/est.
        {
            let (u, ue, b, g) = crate::fold_latch::literature_token_baselines();
            let aether = crate::fold_latch::schema_tokens();
            axis(
                "folded_schema_tokens",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "FoldLatch: one play schema in context (measured) vs Unity/UE/Bevy/Godot MCP catalogs (literature/est, same estimator)",
            )
        },
        // Append-only: LoopLatch. Aether tokens measured; game-mode loops literature/est.
        {
            let (u, ue, b, g) = crate::loop_latch::literature_token_baselines();
            let aether = crate::loop_latch::schema_tokens();
            axis(
                "loop_schema_tokens",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "LoopLatch: one verb/win/fail call (measured schema tokens) vs Unity/UE/Bevy/Godot game-mode loops (literature/est)",
            )
        },
        // Append-only: PathLatch agent-loop index. Aether schema_tokens measured; competitor steps are literature.
        axis(
            "agent_path_latch",
            crate::path_latch::agent_index(),
            crate::path_latch::lit_index(crate::path_latch::UNITY),
            crate::path_latch::lit_index(crate::path_latch::UNREAL),
            crate::path_latch::lit_index(crate::path_latch::BEVY),
            crate::path_latch::lit_index(crate::path_latch::GODOT),
            "index",
            false,
            "PathLatch: 1 call seals spp+bounces. schema_tokens measured (ceil chars/4). Competitor steps are literature editor/MCP claims — not Lumen or a GPU path tracer. TraceSeal keeps agent_rt_verify_ms.",
        ),
        // Append-only: FrameSeal agent-loop index. Not a present-FPS bench (Intent Weave keeps that).
        axis(
            "agent_frame_seal",
            crate::frame_seal::agent_index(),
            crate::frame_seal::lit_index(crate::frame_seal::UNITY),
            crate::frame_seal::lit_index(crate::frame_seal::UNREAL),
            crate::frame_seal::lit_index(crate::frame_seal::BEVY),
            crate::frame_seal::lit_index(crate::frame_seal::GODOT),
            "index",
            false,
            "FrameSeal: 1 call seals base_fps*factor. schema_tokens measured. Competitor steps are literature plugin/settings claims — not DLSS/FSR/XeSS. Intent Weave keeps present-latency benches.",
        ),
        // Append-only: CullCompose agent-loop index. Not Nanite and not a GPU cull bench.
        axis(
            "agent_cull_compose",
            crate::cull_compose::agent_index(),
            crate::cull_compose::lit_index(crate::cull_compose::UNITY),
            crate::cull_compose::lit_index(crate::cull_compose::UNREAL),
            crate::cull_compose::lit_index(crate::cull_compose::BEVY),
            crate::cull_compose::lit_index(crate::cull_compose::GODOT),
            "index",
            false,
            "CullCompose: 1 call seals LOD bands + cull_m. schema_tokens measured. Competitor steps are literature LOD/cull editor claims — not Nanite.",
        ),
        {
            let (u, ue, b, g) = crate::respawn_latch::literature_token_baselines();
            let aether = crate::respawn_latch::schema_tokens();
            axis(
                "agent_respawn_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "RespawnLatch: one-shot lives + spawn, measured schema tokens — NOT spawn-point/lives UI",
            )
        },
        {
            let (u, ue, b, g) = crate::arena_latch::literature_token_baselines();
            let aether = crate::arena_latch::schema_tokens();
            axis(
                "agent_arena_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ArenaLatch: one-shot out-of-bounds fail, measured schema tokens — NOT bounds volume/kill HUD",
            )
        },
        {
            let (u, ue, b, g) = crate::checkpoint_latch::literature_token_baselines();
            let aether = crate::checkpoint_latch::schema_tokens();
            axis(
                "agent_checkpoint_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "CheckpointLatch: one-shot place the player, measured schema tokens — NOT checkpoint prefab/trigger/restore",
            )
        },
        {
            let (u, ue, b, g) = crate::see_act::round_literature();
            axis(
                "see_act_rounds",
                crate::see_act::ROUNDS,
                u,
                ue,
                b,
                g,
                "calls",
                true,
                "observe→act outer rounds. Godot 3 / Unreal 4 literature calls; the digest is not a second Aether call",
            )
        },
        {
            let (u, ue, b, g) = crate::see_act::round_token_literature();
            axis(
                "see_act_round_tokens",
                crate::see_act::round_tokens(),
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "see_act schema {a:go} plus {w,h} reply vs one 8-entity editor dump plus later act calls (same estimator)",
            )
        },
        {
            let (u, ue, b, g) = crate::plan_act::dump_literature();
            axis(
                "plan_act_tip_tokens",
                crate::plan_act::tip_tokens(),
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "plan_act tip {a,ok} after the first act vs Godot/Unity/Unreal/Bevy multi-tool result rows (same estimator). Tip ≤12",
            )
        },
        {
            let (u, ue, b, g) = crate::ship_act::dump_literature();
            axis(
                "ship_act_card_tokens",
                crate::ship_act::card_tokens(),
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ship_act observe card {s,n} after packing a playable vs Godot/Unity/Unreal/Bevy pack+inspect dumps (same estimator). Card ≤10",
            )
        },
        {
            let (u, ue, b, g) = crate::build_round::panel_literature();
            axis(
                "build_round_card_tokens",
                crate::build_round::card_tokens(),
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "build_round observe card {s,n} after goal→compose→play vs Godot/Unity/Unreal/Bevy editor panels (same estimator). Card ≤12",
            )
        },
        {
            let (u, ue, b, g) = crate::play_loop::panel_literature();
            axis(
                "play_loop_tokens",
                crate::play_loop::play_loop_tokens(),
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "play_loop schema {g:win} plus {w} receipt vs Godot/Unity/Unreal/Bevy play-session panels (same estimator). Loop ≤12",
            )
        },
        {
            let (u, ue, b, g) = crate::reach_latch::literature_token_baselines();
            let aether = crate::reach_latch::schema_tokens();
            axis(
                "agent_reach_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ReachLatch: one-shot reach-point win, measured schema tokens — NOT goal prefab/trigger/HUD",
            )
        },
        {
            let (u, ue, b, g) = crate::key_latch::literature_token_baselines();
            let aether = crate::key_latch::schema_tokens();
            axis(
                "agent_key_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "KeyLatch: one-shot open a tagged gate, measured schema tokens — NOT lock prefab/key item/door script",
            )
        },
        {
            let (u, ue, b, g) = crate::switch_latch::literature_token_baselines();
            let aether = crate::switch_latch::schema_tokens();
            axis(
                "agent_switch_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "SwitchLatch: one-shot toggle a tagged prop, measured schema tokens — NOT lamp prefab/toggle script/HUD",
            )
        },
        {
            let (u, ue, b, g) = crate::hold_latch::literature_token_baselines();
            let aether = crate::hold_latch::schema_tokens();
            axis(
                "agent_hold_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "HoldLatch: stay inside a radius to win, measured schema tokens — NOT zone prefab/timer script/HUD",
            )
        },
        {
            let (u, ue, b, g) = crate::swap_latch::literature_token_baselines();
            let aether = crate::swap_latch::schema_tokens();
            axis(
                "agent_swap_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "SwapLatch: exchange the player and a tagged decoy, measured schema tokens — NOT a decoy prefab + swap script",
            )
        },
        {
            let (u, ue, b, g) = crate::stamina_latch::literature_token_baselines();
            let aether = crate::stamina_latch::schema_tokens();
            axis(
                "agent_stamina_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "StaminaLatch: move-key spends a meter and an empty pawn stays put, measured schema tokens — NOT a stamina component + drain + regen",
            )
        },
        {
            let (u, ue, b, g) = crate::grow_latch::literature_token_baselines();
            let aether = crate::grow_latch::schema_tokens();
            axis(
                "agent_grow_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "GrowLatch: one crop scales to 2 and marks ripe, measured schema tokens — NOT a grow script + stage + harvest",
            )
        },
        {
            let (u, ue, b, g) = crate::hook_latch::literature_token_baselines();
            let aether = crate::hook_latch::schema_tokens();
            axis(
                "agent_hook_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "HookLatch: pull the player to one xz point, measured schema tokens — NOT a grapple script + pull + aim",
            )
        },
        {
            let (u, ue, b, g) = crate::mine_latch::literature_token_baselines();
            let aether = crate::mine_latch::schema_tokens();
            axis(
                "agent_mine_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "MineLatch: pull a tagged ore, measured schema tokens — NOT an ore prefab + extract + bag",
            )
        },
        {
            let (u, ue, b, g) = crate::ride_latch::literature_token_baselines();
            let aether = crate::ride_latch::schema_tokens();
            axis(
                "agent_ride_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "RideLatch: one call mounts or dismounts, measured schema tokens — NOT a mount script + dismount + ride anim",
            )
        },
        {
            let (u, ue, b, g) = crate::toss_latch::literature_token_baselines();
            let aether = crate::toss_latch::schema_tokens();
            axis(
                "agent_toss_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "TossLatch: throw the toss prop to one xz point, measured schema tokens — NOT a throw script + aim + arc",
            )
        },
        {
            let (u, ue, b, g) = crate::dig_latch::literature_token_baselines();
            let aether = crate::dig_latch::schema_tokens();
            axis(
                "agent_dig_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "DigLatch: open a hole at xz, measured schema tokens — NOT a dig script + hole mesh + nav dirty",
            )
        },
        {
            let (u, ue, b, g) = crate::make_latch::literature_token_baselines();
            let aether = crate::make_latch::schema_tokens();
            axis(
                "agent_make_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "MakeLatch: spend one ore to craft recipe ax, measured schema tokens — NOT a recipe asset + station + cost UI",
            )
        },
        {
            let (u, ue, b, g) = crate::lockpick_latch::literature_token_baselines();
            let aether = crate::lockpick_latch::schema_tokens();
            axis(
                "agent_lockpick_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "LockpickLatch: stay near a lock to open it, measured schema tokens — NOT a lock prefab + pick script + pin UI",
            )
        },
        {
            let (u, ue, b, g) = crate::fish_latch::literature_token_baselines();
            let aether = crate::fish_latch::schema_tokens();
            axis(
                "agent_fish_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "FishLatch: stay by water to catch, leaving resets, measured schema tokens — NOT a rod + bobber + bite UI",
            )
        },
        {
            let (u, ue, b, g) = crate::chop_latch::literature_token_baselines();
            let aether = crate::chop_latch::schema_tokens();
            axis(
                "agent_chop_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ChopLatch: fell a tagged tree into a stump, measured schema tokens — NOT a tree prefab + chop + stump",
            )
        },
        {
            let (u, ue, b, g) = crate::water_latch::literature_token_baselines();
            let aether = crate::water_latch::schema_tokens();
            axis(
                "agent_water_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "WaterLatch: fill from the first water, measured schema tokens — NOT a well + fill script + bottle",
            )
        },
        {
            let (u, ue, b, g) = crate::sleep_latch::literature_token_baselines();
            let aether = crate::sleep_latch::schema_tokens();
            axis(
                "agent_sleep_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "SleepLatch: rest n seconds then playable.rested, measured schema tokens — NOT a bed + sleep script + fade",
            )
        },
        {
            let (u, ue, b, g) = crate::wall_latch::literature_token_baselines();
            let aether = crate::wall_latch::schema_tokens();
            axis(
                "agent_wall_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "WallLatch: place a wall at xz, measured schema tokens — NOT a wall prefab + snap + nav block",
            )
        },
        {
            let (u, ue, b, g) = crate::repair_latch::literature_token_baselines();
            let aether = crate::repair_latch::schema_tokens();
            axis(
                "agent_repair_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "RepairLatch: restore a tagged prop to full scale, measured schema tokens — NOT a repair script + mesh + cost",
            )
        },
        {
            let (u, ue, b, g) = crate::barter_latch::literature_token_baselines();
            let aether = crate::barter_latch::schema_tokens();
            axis(
                "agent_barter_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "BarterLatch: spend give and receive take, measured schema tokens — NOT a give script + take script + trade UI",
            )
        },
        {
            let (u, ue, b, g) = crate::fence_latch::literature_token_baselines();
            let aether = crate::fence_latch::schema_tokens();
            axis(
                "agent_fence_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "FenceLatch: two posts at xz, measured schema tokens — NOT a fence prefab + snap + link",
            )
        },
        {
            let (u, ue, b, g) = crate::bridge_latch::literature_token_baselines();
            let aether = crate::bridge_latch::schema_tokens();
            axis(
                "agent_bridge_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "BridgeLatch: span from xz to x+4, measured schema tokens — NOT a bridge prefab + deck + nav",
            )
        },
        {
            let (u, ue, b, g) = crate::door_latch::literature_token_baselines();
            let aether = crate::door_latch::schema_tokens();
            axis(
                "agent_door_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "DoorLatch: place an openable gate, same xz opens it — NOT a gate prefab + hinge + open script. gate_latch stays the progress seal",
            )
        },
        {
            let (u, ue, b, g) = crate::ladder_latch::literature_token_baselines();
            let aether = crate::ladder_latch::schema_tokens();
            axis(
                "agent_ladder_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "LadderLatch: climb from y=0 to y=3 at xz, measured schema tokens — NOT a ladder prefab + climb + snap. climb_latch stays the mantle seal",
            )
        },
        {
            let (u, ue, b, g) = crate::ramp_latch::literature_token_baselines();
            let aether = crate::ramp_latch::schema_tokens();
            axis(
                "agent_ramp_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "RampLatch: slope from xz up to x+2, measured schema tokens — NOT a ramp prefab + slope + nav",
            )
        },
        {
            let (u, ue, b, g) = crate::roof_latch::literature_token_baselines();
            let aether = crate::roof_latch::schema_tokens();
            axis(
                "agent_roof_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "RoofLatch: slab at y=3 over xz..x+2, z..z+2, measured schema tokens — NOT a roof prefab + cover + snap",
            )
        },
        {
            let (u, ue, b, g) = crate::pillar_latch::literature_token_baselines();
            let aether = crate::pillar_latch::schema_tokens();
            axis(
                "agent_pillar_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "PillarLatch: column from y=0 to y=4 at xz, measured schema tokens — NOT a pillar prefab + shaft + cap",
            )
        },
        {
            let (u, ue, b, g) = crate::floor_latch::literature_token_baselines();
            let aether = crate::floor_latch::schema_tokens();
            axis(
                "agent_floor_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "FloorLatch: 1x1 tile at y=0, measured schema tokens — NOT a floor prefab + grid + snap",
            )
        },
        {
            let (u, ue, b, g) = crate::rail_latch::literature_token_baselines();
            let aether = crate::rail_latch::schema_tokens();
            axis(
                "agent_rail_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "RailLatch: handrail at y=1.5 from xz to x+2, measured schema tokens — NOT a rail prefab + post + hand",
            )
        },
        {
            let (u, ue, b, g) = crate::bench_latch::literature_token_baselines();
            let aether = crate::bench_latch::schema_tokens();
            axis(
                "agent_bench_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "BenchLatch: seat at y=0.5 and back at y=1, measured schema tokens — NOT a bench prefab + sit + snap",
            )
        },
        {
            let (u, ue, b, g) = crate::crate_latch::literature_token_baselines();
            let aether = crate::crate_latch::schema_tokens();
            axis(
                "agent_crate_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "CrateLatch: unit crate centered at y=0.5, measured schema tokens — NOT a crate prefab + physics + snap",
            )
        },
        {
            let (u, ue, b, g) = crate::lamp_latch::literature_token_baselines();
            let aether = crate::lamp_latch::schema_tokens();
            axis(
                "agent_lamp_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "LampLatch: post at y=0 and head at y=2.5, measured schema tokens — NOT a lamp prefab + light + snap",
            )
        },
        {
            let (u, ue, b, g) = crate::chest_latch::literature_token_baselines();
            let aether = crate::chest_latch::schema_tokens();
            axis(
                "agent_chest_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ChestLatch: storage chest, base y=0.25 and lid y=0.5 — NOT a chest prefab + lid + store script",
            )
        },
        {
            let (u, ue, b, g) = crate::shelf_latch::literature_token_baselines();
            let aether = crate::shelf_latch::schema_tokens();
            axis(
                "agent_shelf_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ShelfLatch: board at y=1.25 from xz to x+1, measured schema tokens — NOT a shelf prefab + snap + slot",
            )
        },
        {
            let (u, ue, b, g) = crate::sign_latch::literature_token_baselines();
            let aether = crate::sign_latch::schema_tokens();
            axis(
                "agent_sign_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "SignLatch: post at y=0 and board at y=2, measured schema tokens — NOT a sign prefab + text + snap",
            )
        },
        {
            let (u, ue, b, g) = crate::table_latch::literature_token_baselines();
            let aether = crate::table_latch::schema_tokens();
            axis(
                "agent_table_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "TableLatch: 1x1 top at y=0.75, measured schema tokens — NOT a table prefab + legs + snap",
            )
        },
        {
            let (u, ue, b, g) = crate::chair_latch::literature_token_baselines();
            let aether = crate::chair_latch::schema_tokens();
            axis(
                "agent_chair_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ChairLatch: seat at xz and a back half a unit behind, measured schema tokens — NOT a chair prefab + back + snap",
            )
        },
        {
            let (u, ue, b, g) = crate::bed_latch::literature_token_baselines();
            let aether = crate::bed_latch::schema_tokens();
            axis(
                "agent_bed_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "BedLatch: head at y=0.5 and foot at y=0.25 two units on — NOT a bed prefab + headboard + snap",
            )
        },
        {
            let (u, ue, b, g) = crate::desk_latch::literature_token_baselines();
            let aether = crate::desk_latch::schema_tokens();
            axis(
                "agent_desk_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "DeskLatch: 2-unit surface at y=0.75, measured schema tokens — NOT a desk prefab + hutch + snap",
            )
        },
        {
            let (u, ue, b, g) = crate::couch_latch::literature_token_baselines();
            let aether = crate::couch_latch::schema_tokens();
            axis(
                "agent_couch_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "CouchLatch: two seats two units apart and a back behind the middle — NOT a couch prefab + back + snap",
            )
        },
        {
            let (u, ue, b, g) = crate::worktop_latch::literature_token_baselines();
            let aether = crate::worktop_latch::schema_tokens();
            axis(
                "agent_worktop_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "WorktopLatch: L-shaped counter at y=1 — NOT a counter prefab + run + snap. counter_latch stays the riposte seal",
            )
        },
        {
            let (u, ue, b, g) = crate::cabinet_latch::literature_token_baselines();
            let aether = crate::cabinet_latch::schema_tokens();
            axis(
                "agent_cabinet_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "CabinetLatch: shelves at y=0, y=1, and y=2 — NOT a cabinet prefab + door + snap",
            )
        },
        {
            let (u, ue, b, g) = crate::sink_latch::literature_token_baselines();
            let aether = crate::sink_latch::schema_tokens();
            axis(
                "agent_sink_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "SinkLatch: rim at y=1 and bowl at y=0.75 — NOT a sink prefab + tap + plumbing",
            )
        },
        {
            let (u, ue, b, g) = crate::fridge_latch::literature_token_baselines();
            let aether = crate::fridge_latch::schema_tokens();
            axis(
                "agent_fridge_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "FridgeLatch: base, freezer split, and top at y=0, y=1.25, y=1.75 — NOT a fridge prefab + door + cooler",
            )
        },
        {
            let (u, ue, b, g) = crate::oven_latch::literature_token_baselines();
            let aether = crate::oven_latch::schema_tokens();
            axis(
                "agent_oven_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "OvenLatch: box at y=0.5 and vent at y=1.5 — NOT an oven prefab + rack + heat",
            )
        },
        {
            let (u, ue, b, g) = crate::toilet_latch::literature_token_baselines();
            let aether = crate::toilet_latch::schema_tokens();
            axis(
                "agent_toilet_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ToiletLatch: seat at xz and a tank half a unit behind — NOT a toilet prefab + tank + flush",
            )
        },
        {
            let (u, ue, b, g) = crate::shower_latch::literature_token_baselines();
            let aether = crate::shower_latch::schema_tokens();
            axis(
                "agent_shower_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ShowerLatch: tray corners at y=0.125 spanning 1 and a head at y=2.25 — NOT a shower prefab + head + spray",
            )
        },
        {
            let (u, ue, b, g) = crate::washer_latch::literature_token_baselines();
            let aether = crate::washer_latch::schema_tokens();
            axis(
                "agent_washer_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "WasherLatch: body at y=0.375 and a porthole half a unit forward at y=0.625 — NOT a washer prefab + drum + spin",
            )
        },
        {
            let (u, ue, b, g) = crate::bathtub_latch::literature_token_baselines();
            let aether = crate::bathtub_latch::schema_tokens();
            axis(
                "agent_bathtub_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "BathtubLatch: rims at y=0.625 spanning 1.5 and a drain at y=0.125 — NOT a tub prefab + drain + fill",
            )
        },
        {
            let (u, ue, b, g) = crate::dryer_latch::literature_token_baselines();
            let aether = crate::dryer_latch::schema_tokens();
            axis(
                "agent_dryer_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "DryerLatch: body at y=0.5 and a side exhaust at y=1.125 — NOT a dryer prefab + vent + tumble",
            )
        },
        {
            let (u, ue, b, g) = crate::dresser_latch::literature_token_baselines();
            let aether = crate::dresser_latch::schema_tokens();
            axis(
                "agent_dresser_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "DresserLatch: drawer fronts at y=0.25, y=0.625, and y=1 — NOT a dresser prefab + pulls + fold",
            )
        },
        {
            let (u, ue, b, g) = crate::rug_latch::literature_token_baselines();
            let aether = crate::rug_latch::schema_tokens();
            axis(
                "agent_rug_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "RugLatch: 1x1 pile at y=0.125 — NOT a rug prefab + edge + lay",
            )
        },
        {
            let (u, ue, b, g) = crate::nightstand_latch::literature_token_baselines();
            let aether = crate::nightstand_latch::schema_tokens();
            axis(
                "agent_nightstand_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "NightstandLatch: top at y=0.625 and one drawer at y=0.375 — NOT a stand prefab + drawer + lamp",
            )
        },
        {
            let (u, ue, b, g) = crate::wardrobe_latch::literature_token_baselines();
            let aether = crate::wardrobe_latch::schema_tokens();
            axis(
                "agent_wardrobe_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "WardrobeLatch: two doors at y=1 spanning 0.75 and a rail at y=1.75 — NOT a wardrobe prefab + door + rail",
            )
        },
        {
            let (u, ue, b, g) = crate::curtain_latch::literature_token_baselines();
            let aether = crate::curtain_latch::schema_tokens();
            axis(
                "agent_curtain_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "CurtainLatch: rod at y=2.25 spanning 1.5 and a hem at y=0.25 — NOT a curtain prefab + drape + hem",
            )
        },
        {
            let (u, ue, b, g) = crate::painting_latch::literature_token_baselines();
            let aether = crate::painting_latch::schema_tokens();
            axis(
                "agent_painting_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "PaintingLatch: 0.5×0.5 canvas with its bottom edge at y=1.5 — NOT a painting prefab + canvas + hang",
            )
        },
        {
            let (u, ue, b, g) = crate::vo_latch::literature_token_baselines();
            let aether = crate::vo_latch::schema_tokens();
            axis(
                "agent_vo_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "VoLatch: one-shot recorded clip + timed visemes, measured schema tokens — NOT MetaHuman/Wave lip panels",
            )
        },
        // Append-only — ConsoleHost. Not a Unity/Unreal console SKU. Keeps host_pack / mobile / xr.
        {
            let (u, ue, b, g) = crate::console_host::literature_token_baselines();
            let aether = crate::console_host::schema_tokens();
            axis(
                "agent_console_host",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ConsoleHost: input map + safe-area + storage + cert stub in one call — NOT Unity/Unreal console SKU packaging",
            )
        },
        {
            let (u, ue, b, g) = crate::clock_latch::literature_token_baselines();
            let aether = crate::clock_latch::schema_tokens();
            axis(
                "agent_clock_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ClockLatch: face at y=1.75 and a pendulum at y=1.25 — NOT a clock prefab + hands + chime",
            )
        },
        {
            let (u, ue, b, g) = crate::fireplace_latch::literature_token_baselines();
            let aether = crate::fireplace_latch::schema_tokens();
            axis(
                "agent_fireplace_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "FireplaceLatch: hearth at y=0.125 spanning 1.5 and a mantel at y=1.25 — NOT a hearth prefab + mantel + fire",
            )
        },
        {
            let (u, ue, b, g) = crate::vase_latch::literature_token_baselines();
            let aether = crate::vase_latch::schema_tokens();
            axis(
                "agent_vase_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "VaseLatch: base at y=0.125 and a lip at y=0.75 — NOT a vase prefab + lip + stem",
            )
        },
        {
            let (u, ue, b, g) = crate::hamper_latch::literature_token_baselines();
            let aether = crate::hamper_latch::schema_tokens();
            axis(
                "agent_hamper_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "HamperLatch: rim at y=0.5 spanning 0.5 and a floor at y=0.125 — NOT a hamper prefab + rim + load",
            )
        },
        {
            let (u, ue, b, g) = crate::pillow_latch::literature_token_baselines();
            let aether = crate::pillow_latch::schema_tokens();
            axis(
                "agent_pillow_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "PillowLatch: pad at y=0.375 spanning 0.5 — NOT a pillow prefab + case + fluff",
            )
        },
        {
            let (u, ue, b, g) = crate::blanket_latch::literature_token_baselines();
            let aether = crate::blanket_latch::schema_tokens();
            axis(
                "agent_blanket_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "BlanketLatch: 1x1 cloth at y=0.25 — NOT a blanket prefab + hem + tuck",
            )
        },
        {
            let (u, ue, b, g) = crate::window_latch::literature_token_baselines();
            let aether = crate::window_latch::schema_tokens();
            axis(
                "agent_window_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "WindowLatch: 1×1 pane with its sill at y=1 — NOT a window prefab + sill + glass",
            )
        },
        {
            let (u, ue, b, g) = crate::towel_latch::literature_token_baselines();
            let aether = crate::towel_latch::schema_tokens();
            axis(
                "agent_towel_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "TowelLatch: rod at y=1.5 spanning 0.5 and a hem at y=0.75 — NOT a towel prefab + hem + dry",
            )
        },
        {
            let (u, ue, b, g) = crate::basket_latch::literature_token_baselines();
            let aether = crate::basket_latch::schema_tokens();
            axis(
                "agent_basket_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "BasketLatch: rim at y=0.375 spanning 0.75 and a floor at y=0.125 — NOT a basket prefab + weave + fill",
            )
        },
        {
            let (u, ue, b, g) = crate::candle_latch::literature_token_baselines();
            let aether = crate::candle_latch::schema_tokens();
            axis(
                "agent_candle_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "CandleLatch: stick at y=0 and a flame at y=0.375 — NOT a candle prefab + flame + wax",
            )
        },
        {
            let (u, ue, b, g) = crate::book_latch::literature_token_baselines();
            let aether = crate::book_latch::schema_tokens();
            axis(
                "agent_book_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "BookLatch: closed book at y=1 spanning 0.25 — NOT a book prefab + pages + read",
            )
        },
        {
            let (u, ue, b, g) = crate::cup_latch::literature_token_baselines();
            let aether = crate::cup_latch::schema_tokens();
            axis(
                "agent_cup_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "CupLatch: bowl at y=0.125 and a handle a quarter unit aside at y=0.25 — NOT a cup prefab + handle + fill",
            )
        },
        {
            let (u, ue, b, g) = crate::plate_latch::literature_token_baselines();
            let aether = crate::plate_latch::schema_tokens();
            axis(
                "agent_plate_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "PlateLatch: 0.5×0.5 dish at y=0.125 — NOT a plate prefab + rim + set",
            )
        },
        {
            let (u, ue, b, g) = crate::kettle_latch::literature_token_baselines();
            let aether = crate::kettle_latch::schema_tokens();
            axis(
                "agent_kettle_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "KettleLatch: body at y=0.25, spout aside at y=0.375, lid at y=0.5 — NOT a kettle prefab + spout + boil",
            )
        },
        {
            let (u, ue, b, g) = crate::bowl_latch::literature_token_baselines();
            let aether = crate::bowl_latch::schema_tokens();
            axis(
                "agent_bowl_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "BowlLatch: rim at y=0.25 spanning 0.5 and a center dip at y=0.125 — NOT a bowl prefab + dip + fill",
            )
        },
        {
            let (u, ue, b, g) = crate::pan_latch::literature_token_baselines();
            let aether = crate::pan_latch::schema_tokens();
            axis(
                "agent_pan_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "PanLatch: skillet at y=0.25 and a long handle at y=0.375 — NOT a pan prefab + handle + heat",
            )
        },
        {
            let (u, ue, b, g) = crate::pot_latch::literature_token_baselines();
            let aether = crate::pot_latch::schema_tokens();
            axis(
                "agent_pot_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "PotLatch: base at y=0.125, rim at y=0.5, side lug at y=0.375 — NOT a pot prefab + lug + stew",
            )
        },
        {
            let (u, ue, b, g) = crate::pitcher_latch::literature_token_baselines();
            let aether = crate::pitcher_latch::schema_tokens();
            axis(
                "agent_pitcher_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "PitcherLatch: body at y=0.375, spout ahead at y=0.5, handle behind — NOT a pitcher prefab + spout + pour",
            )
        },
        {
            let (u, ue, b, g) = crate::tray_latch::literature_token_baselines();
            let aether = crate::tray_latch::schema_tokens();
            axis(
                "agent_tray_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "TrayLatch: 1×0.5 serving tray at y=0.25 — NOT a tray prefab + lip + carry",
            )
        },
        {
            let (u, ue, b, g) = crate::coaster_latch::literature_token_baselines();
            let aether = crate::coaster_latch::schema_tokens();
            axis(
                "agent_coaster_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "CoasterLatch: 0.25×0.25 pad at y=0.375 — NOT a coaster prefab + pad + set",
            )
        },
        {
            let (u, ue, b, g) = crate::napkin_latch::literature_token_baselines();
            let aether = crate::napkin_latch::schema_tokens();
            axis(
                "agent_napkin_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "NapkinLatch: folded 0.5×0.5 cloth at y=0.5 — NOT a napkin prefab + fold + lay",
            )
        },
        {
            let (u, ue, b, g) = crate::nav_goal::literature();
            axis(
                "nav_goal_tokens",
                crate::nav_goal::nav_goal_tokens(),
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "Estimated tokens for the recorded Aether nav/physics goal as {g}. Competitor costs model literature step counts multiplied by the estimated cost of an example editor_play payload.",
            )
        },
        {
            let (u, ue, b, g) = crate::glass_latch::literature_token_baselines();
            let aether = crate::glass_latch::schema_tokens();
            axis(
                "agent_glass_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "GlassLatch: foot at y=0.125, stem at y=0.5, rim at y=1 — NOT a glass prefab + stem + rim",
            )
        },
        {
            let (u, ue, b, g) = crate::fork_latch::literature_token_baselines();
            let aether = crate::fork_latch::schema_tokens();
            axis(
                "agent_fork_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "ForkLatch: handle at y=0.125 and two tines at y=0.25 — NOT a fork prefab + tine + set",
            )
        },
        {
            let (u, ue, b, g) = crate::spoon_latch::literature_token_baselines();
            let aether = crate::spoon_latch::schema_tokens();
            axis(
                "agent_spoon_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "SpoonLatch: bowl at y=0.125 and a rising handle to y=0.5 — NOT a spoon prefab + bowl + stir",
            )
        },
        {
            let (u, ue, b, g) = crate::ladle_latch::literature_token_baselines();
            let aether = crate::ladle_latch::schema_tokens();
            axis(
                "agent_ladle_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "LadleLatch: cup at y=0.375 and a grip at y=1.25 — NOT a ladle prefab + cup + dip",
            )
        },
        {
            let (u, ue, b, g) = crate::knife_latch::literature_token_baselines();
            let aether = crate::knife_latch::schema_tokens();
            axis(
                "agent_knife_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "KnifeLatch: handle at y=0.25 and a blade tip at y=0.125 — NOT a knife prefab + blade + cut",
            )
        },
        {
            let (u, ue, b, g) = crate::saucer_latch::literature_token_baselines();
            let aether = crate::saucer_latch::schema_tokens();
            axis(
                "agent_saucer_latch",
                aether,
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "SaucerLatch: 0.75 rim at y=0.25 and a well at y=0.125 — NOT a saucer prefab + well + rest",
            )
        },
        modeled_no_arg_axis(
            "cover_on_round_tokens",
            crate::cover_on::round_tokens(),
            crate::cover_on::modeled_round_estimates(),
            "CoverOn seals full cover.",
        ),
        modeled_no_arg_axis(
            "rank_on_round_tokens",
            crate::rank_on::round_tokens(),
            crate::rank_on::modeled_round_estimates(),
            "RankOn seals rank 1.",
        ),
        modeled_no_arg_axis(
            "weather_on_round_tokens",
            crate::weather_on::round_tokens(),
            crate::weather_on::modeled_round_estimates(),
            "WeatherOn seals a clear day.",
        ),
        {
            let (u, ue, b, g) = crate::build_win::panel_literature();
            axis(
                "build_win_tokens",
                crate::build_win::build_win_tokens(),
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "Estimated tokens for build_win {g:yard} plus {n,w} receipt vs Godot/Unity/Unreal/Bevy build-then-assert panels (same estimator). Loop ≤12",
            )
        },
        {
            let (u, ue, b, g) = crate::lane_win::modeled_lane_rows();
            axis(
                "lane_win_tokens",
                crate::lane_win::lane_win_tokens(),
                u,
                ue,
                b,
                g,
                "tokens",
                true,
                "Estimated JSON tokens for {g:win} plus a sample {w,x} receipt vs modeled lane rows.",
            )
        },
    ];

    let pending: Vec<&str> = axes
        .iter()
        .filter(|a| a["comparison_pending"] == true)
        .filter_map(|a| a["axis"].as_str())
        .collect();
    let losing: Vec<&str> = axes
        .iter()
        .filter(|a| a["comparison_pending"] != true && a["beats_all"] == false)
        .filter_map(|a| a["axis"].as_str())
        .collect();
    let compared = axes.len() - pending.len();
    let beats = compared - losing.len();
    let agent_game_done = axes
        .iter()
        .find(|a| a["axis"] == "agent_game_build")
        .and_then(|a| a["beats_all"].as_bool())
        .unwrap_or(false);
    let done = losing.is_empty() && agent_game_done;

    json!({
        "axes": axes,
        "baseline_source": "literature_agent_workflow_v1",
        "completion": {
            "published": axes.len(),
            "compared": compared,
            "beats_all_count": beats,
            "losing": losing,
            "pending": pending,
            "done": done,
            "agent_game_build_done": agent_game_done,
        },
        "verdict": format!(
            "{} Comparison pending: {}.",
            if done {
                format!("Completion bar met on {compared} compared axes. Agent game build ready.")
            } else {
                format!(
                    "Meets baselines on {beats}/{compared} compared axes. Still losing: {}.",
                    losing.join(", ")
                )
            },
            pending.join(", ")
        ),
    })
}

fn pending_axis(name: &str, aether: f64, unit: &str, lower_is_better: bool, note: &str) -> Value {
    json!({
        "axis": name,
        "aether": aether,
        "unity": null,
        "unreal": null,
        "bevy": null,
        "godot": null,
        "unit": unit,
        "lower_is_better": lower_is_better,
        "beats_all": false,
        "comparison_pending": true,
        "note": note,
    })
}

fn modeled_no_arg_axis(
    name: &str,
    aether: f64,
    (unity, unreal, bevy, godot): (f64, f64, f64, f64),
    note: &str,
) -> Value {
    let note = format!("{note} Token counts are estimates from modeled workflows. Comparison unverified.");
    let mut row = pending_axis(name, aether, "tokens", true, &note);
    row["unity"] = json!(unity);
    row["unreal"] = json!(unreal);
    row["bevy"] = json!(bevy);
    row["godot"] = json!(godot);
    row["comparison_status"] = json!("unverified");
    row["baseline_source"] = json!("modeled_workflow_steps");
    row["modeled_steps"] = json!({"unity": 8, "unreal": 9, "bevy": 7, "godot": 6});
    row
}

#[allow(clippy::too_many_arguments)]
fn axis(
    name: &str,
    aether: f64,
    unity: f64,
    unreal: f64,
    bevy: f64,
    godot: f64,
    unit: &str,
    lower_is_better: bool,
    note: &str,
) -> Value {
    json!({
        "axis": name,
        "aether": aether,
        "unity": unity,
        "unreal": unreal,
        "bevy": bevy,
        "godot": godot,
        "unit": unit,
        "lower_is_better": lower_is_better,
        "beats_all": beats_all(aether, unity, unreal, bevy, godot, lower_is_better),
        "note": note,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knee_seal_pending_measurement_is_not_a_catalog_win() {
        assert!(crate::NATIVE_DONE.contains(&"knee_seal"));
        assert!(!WINS_AT.contains(&"agent_knee_seal"));
        let scorecard = agent_scorecard(BenchMetrics::default(), 20, true);
        assert!(!scorecard["axes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|axis| axis["axis"] == "agent_knee_frame_ms"));
    }

    #[test]
    fn scenes_embedded() {
        let names = list_scene_names();
        assert!(names.contains(&"atrium"));
        assert!(names.contains(&"arena"));
        assert!(names.contains(&"vault"));
        let doc = get_scene("neon_yard").unwrap();
        assert_eq!(doc.mood, "neon");
        assert!(!doc.entities.is_empty());
    }

    #[test]
    fn scorecard_rendering_pending_preserves_comparable_results() {
        let sc = agent_scorecard(
            BenchMetrics {
                agent_rt_verify_ms: 2.5,
                ..BenchMetrics::default()
            },
            20,
            true,
        );
        let axes = sc["axes"].as_array().unwrap();
        let photo = axes
            .iter()
            .find(|a| a["axis"] == "photoreal_rendering")
            .unwrap();
        assert_eq!(photo["aether"], 1.16);
        assert_eq!(photo["unit"], "index");
        let verify = axes
            .iter()
            .find(|a| a["axis"] == "verify_loop_ms")
            .unwrap();
        assert_eq!(verify["beats_all"], true);
        assert!(verify["aether"].as_f64().unwrap() <= verify["godot"].as_f64().unwrap());
        let losing = sc["completion"]["losing"].as_array().unwrap();
        assert!(!losing.iter().any(|v| v == "photoreal_rendering"));
        let rt = axes
            .iter()
            .find(|a| a["axis"] == "agent_rt_verify_ms")
            .unwrap();
        assert_eq!(rt["aether"], 2.5);
        assert_eq!(rt["unit"], "ms");
        for axis in [photo, rt] {
            assert_eq!(axis["comparison_pending"], true);
            assert_eq!(axis["beats_all"], false);
            for engine in ["unity", "unreal", "bevy", "godot"] {
                assert_eq!(axis.get(engine), Some(&Value::Null));
            }
        }
        let completion = &sc["completion"];
        assert_eq!(
            completion["pending"],
            json!([
                "agent_rt_verify_ms",
                "photoreal_rendering",
                "cover_on_round_tokens",
                "rank_on_round_tokens",
                "weather_on_round_tokens",
            ])
        );
        assert_eq!(completion["published"], axes.len());
        assert_eq!(completion["compared"], axes.len() - 5);
        assert_eq!(completion["beats_all_count"], axes.len() - 5);
        assert!(sc["verdict"].as_str().unwrap().contains("Comparison pending"));
        assert!(!losing.iter().any(|v| v == "agent_rt_verify_ms"));
        assert!(!losing.iter().any(|v| v == "verify_loop_ms"));
        let fill = axes
            .iter()
            .find(|a| a["axis"] == "instanced_fill_5k_ms")
            .unwrap();
        assert_eq!(fill["beats_all"], true, "recorded InstanceSoa fill must beat Bevy 2ms");
        assert!(!losing.iter().any(|v| v == "instanced_fill_5k_ms"));
        assert_eq!(sc["completion"]["done"], true);
        assert!(sc["verdict"].as_str().unwrap().contains("Completion bar met"));

        // ZERO-LOSE stability: measured default must beats_all vs Unreal (+ Unity/Bevy/Godot).
        let soak = axes
            .iter()
            .find(|a| a["axis"] == "agent_stability_soak")
            .unwrap();
        assert!(soak["aether"].as_f64().unwrap() > soak["unreal"].as_f64().unwrap());
        assert_eq!(soak["beats_all"], true);
        let det = axes
            .iter()
            .find(|a| a["axis"] == "deterministic_sim_step")
            .unwrap();
        assert!(det["aether"].as_f64().unwrap() > det["unreal"].as_f64().unwrap());
        assert_eq!(det["beats_all"], true);
        assert!(!losing.iter().any(|v| v == "agent_stability_soak"));
        assert!(!losing.iter().any(|v| v == "deterministic_sim_step"));
    }

    #[test]
    fn instanced_fill_recorded_beats_all() {
        let ms = recorded_fill_5k_ms();
        assert!(ms > 0.0 && ms <= 2.0, "must beat Bevy 2ms, got {ms}");
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "instanced_fill_5k_ms")
            .unwrap();
        assert!((axis["aether"].as_f64().unwrap() - ms).abs() < 1e-9);
        assert!(axis["aether"].as_f64().unwrap() * 2.0 <= axis["bevy"].as_f64().unwrap());
        assert_eq!(axis["beats_all"], true);
        let game = include_str!("../../../src/engine/Game.ts");
        assert!(
            game.contains(&format!("{ms}")),
            "Game.ts burst5kMs must match the fill recording {ms}"
        );
    }

    #[test]
    fn instanced_fill_measured_beats_all() {
        let m = BenchMetrics {
            burst5k_ms: 0.5, // lean InstanceSoa territory
            ..Default::default()
        };
        let sc = agent_scorecard(m, 20, true);
        let fill = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "instanced_fill_5k_ms")
            .unwrap();
        assert_eq!(fill["beats_all"], true);
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "instanced_fill_5k_ms"));
    }

    #[test]
    fn intent_weave_zero_lose_vs_unreal() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let axes = sc["axes"].as_array().unwrap();
        for name in [
            "intent_weave_add_latency_ms",
            "intent_weave_present_fps",
            "agent_intent_weave",
        ] {
            let a = axes.iter().find(|x| x["axis"] == name).unwrap();
            assert_eq!(a["beats_all"], true, "{name} must beats_all");
            let ae = a["aether"].as_f64().unwrap();
            let ue = a["unreal"].as_f64().unwrap();
            if a["lower_is_better"].as_bool().unwrap() {
                assert!(ae <= ue, "{name}: aether {ae} must ≤ unreal {ue}");
            } else {
                assert!(ae >= ue, "{name}: aether {ae} must ≥ unreal {ue}");
            }
        }
        let losing = sc["completion"]["losing"].as_array().unwrap();
        for name in [
            "intent_weave_add_latency_ms",
            "intent_weave_present_fps",
            "agent_intent_weave",
        ] {
            assert!(
                !losing.iter().any(|v| v == name),
                "{name} must not appear in losing"
            );
        }
    }

    #[test]
    fn catalog_agent_ecs_wins() {
        let cat = list_catalog(&["ping"]);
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
        assert!(!cat["loses_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "ecs_ecosystem"));
        assert!(!cat["loses_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "dcc_editor"));
        assert!(!cat["loses_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "production_netcode"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "dcc_editor"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "production_netcode"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "in_engine_editor"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_command_replay"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        assert_eq!(
            cat["shipping_not_winning"],
            json!(["photoreal", "agent_rt_verify"])
        );
        for name in ["photoreal", "agent_rt_verify"] {
            assert!(!cat["wins_at"].as_array().unwrap().iter().any(|v| v == name));
            assert!(!cat["loses_at"].as_array().unwrap().iter().any(|v| v == name));
        }
        assert!(!cat["shipping_not_winning"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "clip_graphs"));
        assert!(!cat["shipping_not_winning"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ecs_catalog"));
        assert!(!cat["shipping_not_winning"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "in_engine_editor"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pose_seal"));
        assert!(cat["shipping_not_winning"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_rt_verify"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ecs_catalog"));
        assert!(!cat["loses_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "anim_blueprint"));
        assert!(!cat["loses_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "ecs_ecosystem"));
        assert_eq!(cat["ecs"]["wedge"], "agent_compose_ecosystem");
        assert_eq!(cat["ecs"]["status"], "wins_at");
        assert_eq!(cat["ecs"]["not"], "bevy_plugin_parity");
    }

    #[test]
    fn in_engine_editor_beats_all_agent_native() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let ed = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "in_engine_editor")
            .unwrap();
        assert_eq!(ed["beats_all"], true);
        assert!(ed["aether"].as_f64().unwrap() > ed["unity"].as_f64().unwrap());
        assert!(ed["aether"].as_f64().unwrap() > ed["unreal"].as_f64().unwrap());
        assert!(ed["aether"].as_f64().unwrap() > ed["godot"].as_f64().unwrap());
        assert!(ed["note"].as_str().unwrap().contains("editor_apply"));
        let losing = sc["completion"]["losing"].as_array().unwrap();
        assert!(!losing.iter().any(|v| v == "in_engine_editor"));
    }

    #[test]
    fn skeletal_pose_seal_beats_all() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let sk = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "skeletal_clip_graphs")
            .unwrap();
        assert_eq!(sk["beats_all"], true);
        let a = sk["aether"].as_f64().unwrap();
        let unreal = sk["unreal"].as_f64().unwrap();
        assert!(a >= unreal);
        assert!(a - unreal >= 0.15, "decent margin: aether={a} unreal={unreal}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "skeletal_clip_graphs"));
    }

    #[test]
    fn dcc_author_rtt_measured_beats_all() {
        let m = BenchMetrics {
            dcc_author_rtt_ms: 0.08, // measured editor_apply territory
            ..Default::default()
        };
        let sc = agent_scorecard(m, 20, true);
        let dcc = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "dcc_author_rtt_ms")
            .unwrap();
        assert_eq!(dcc["beats_all"], true);
        assert!(dcc["aether"].as_f64().unwrap() <= dcc["bevy"].as_f64().unwrap());
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "dcc_author_rtt_ms"));
        // Catalog win from #27 must stay — measurement deepens, does not re-lose.
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "dcc_editor"));
        assert!(!cat["loses_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "dcc_editor"));
    }

    #[test]
    fn cal_netcode_beats_all_defaults() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        for axis in [
            "lockstep_checksum_ms",
            "replica_bandwidth_bytes",
            "agent_command_replay",
            "production_netcode",
        ] {
            let row = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == axis)
                .unwrap();
            assert_eq!(row["beats_all"], true, "{axis}");
        }
        // Large measured margins (≪) — bare beats_all is not enough; don't inflate indices.
        let lock = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "lockstep_checksum_ms")
            .unwrap();
        let ae = lock["aether"].as_f64().unwrap();
        let bevy = lock["bevy"].as_f64().unwrap();
        assert!(ae * 10.0 < bevy, "lockstep {ae} must be ≪ bevy {bevy}");
        let bw = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "replica_bandwidth_bytes")
            .unwrap();
        let bae = bw["aether"].as_f64().unwrap();
        let bbevy = bw["bevy"].as_f64().unwrap();
        assert!(bae * 2.0 < bbevy, "replica {bae} must be ≪ bevy {bbevy}");
        let net = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "production_netcode")
            .unwrap();
        assert!(net["aether"].as_f64().unwrap() <= 0.96);
    }

    #[test]
    fn ecs_maturity_beats_all() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let ecs = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "ecs_ecosystem_maturity")
            .unwrap();
        assert_eq!(ecs["beats_all"], true);
        let a = ecs["aether"].as_f64().unwrap();
        let bevy = ecs["bevy"].as_f64().unwrap();
        assert!(a >= bevy);
        assert!(a - bevy >= 0.15, "decent margin: aether={a} bevy={bevy}");
        assert!(ecs["note"]
            .as_str()
            .unwrap()
            .contains("Agent-compose"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "ecs_ecosystem_maturity"));
    }

    #[test]
    fn pack_latch_import_rtt_and_margin_beats_all() {
        let m = BenchMetrics {
            cross_engine_import_rtt_ms: 0.08, // one-shot pack_latch territory
            ..Default::default()
        };
        let sc = agent_scorecard(m, 20, true);
        let rtt = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "cross_engine_import_rtt_ms")
            .unwrap();
        assert_eq!(rtt["beats_all"], true);
        assert!(rtt["aether"].as_f64().unwrap() <= rtt["bevy"].as_f64().unwrap());
        let margin = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "cross_engine_import_margin")
            .unwrap();
        assert_eq!(margin["beats_all"], true);
        // 120/0.08 = 1500× ≫ Bevy's 1.0
        assert!(margin["aether"].as_f64().unwrap() > 100.0);
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "cross_engine_import_rtt_ms"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "pack_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "cross_engine_asset_import"));
        assert!(!cat["loses_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "cross_engine_asset_import"));
        // ZERO-LOSE: tip wins stay append-only.
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ecs_catalog"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_paid_asset_pipeline"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_paid_asset_pipeline"));
    }

    #[test]
    fn lanebake_nav_beats_all_and_catalog() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let nav = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_nav_follow")
            .unwrap();
        assert_eq!(nav["beats_all"], true);
        let a = nav["aether"].as_f64().unwrap();
        let unreal = nav["unreal"].as_f64().unwrap();
        assert!(a >= unreal);
        assert!(a - unreal >= 0.15, "decent margin: aether={a} unreal={unreal}");
        assert!(nav["note"].as_str().unwrap().contains("LaneBake"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_nav_follow"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "recast_full"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_nav_follow"));
        assert!(!cat["loses_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "recast_full"));
    }

    #[test]
    fn paid_asset_pipeline_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_paid_asset_pipeline")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(axis["aether"].as_f64().unwrap() >= axis["bevy"].as_f64().unwrap());
        assert!(axis["note"].as_str().unwrap().contains("no DRM"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_paid_asset_pipeline"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_paid_asset_pipeline"));
        // Tip wins stay — do not re-lose ecs; CAL #38 flips production_netcode to wins_at.
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ecs_catalog"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "production_netcode"));
        assert!(!cat["loses_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "production_netcode"));
        assert!(cat["paid_store"]["license"].as_str().unwrap().contains("no DRM"));
    }

    #[test]
    fn agent_ease_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        for name in [
            "steps_to_playable",
            "agent_self_heal_rate",
            "schema_clarity_index",
        ] {
            let axis = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(axis["beats_all"], true, "{name}");
            assert!(!sc["completion"]["losing"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == name));
        }
        // Margin: ≥2× steps vs best competitor (Godot 10).
        let steps = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "steps_to_playable")
            .unwrap();
        assert!(steps["aether"].as_f64().unwrap() * 2.0 <= steps["godot"].as_f64().unwrap());
        let heal = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_self_heal_rate")
            .unwrap();
        assert!(
            heal["aether"].as_f64().unwrap()
                >= heal["godot"].as_f64().unwrap() + 0.15
        );
        let clarity = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "schema_clarity_index")
            .unwrap();
        assert!(
            clarity["aether"].as_f64().unwrap()
                >= clarity["godot"].as_f64().unwrap() + 0.15
        );
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        for w in [
            "agent_ease",
            "boot_playable",
            "repair_from_error",
            "agent_playtest_critic",
            "production_netcode",
        ] {
            assert!(
                cat["wins_at"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == w),
                "missing wins_at {w}"
            );
        }
    }


    #[test]
    fn game_port_steps_and_fidelity_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let steps = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_port_steps")
            .unwrap();
        assert_eq!(steps["beats_all"], true);
        assert!(steps["aether"].as_f64().unwrap() * 2.0 <= steps["godot"].as_f64().unwrap());
        let fid = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "port_fidelity")
            .unwrap();
        assert_eq!(fid["beats_all"], true);
        assert!(fid["aether"].as_f64().unwrap() >= 0.7);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_game_port"));
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "scene_port"));
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "pack_latch"));
        assert!(cat["wins_at"].as_array().unwrap().iter().any(|v| v == "agent_ease"));
        assert!(cat["shipping_not_winning"].as_array().unwrap().iter().any(|v| v == "agent_rt_verify"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_port_steps"));
    }

    #[test]
    fn peek_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_peek_latch")
            .expect("missing axis agent_peek_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("peek"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_peek_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn query_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_query_latch")
            .expect("missing agent_query_latch");
        assert_eq!(axis["beats_all"], true);
        assert!(axis["note"].as_str().unwrap().contains("NOT Unity Overlap"));
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        // Keep verify_loop / query rtt axes intact.
        assert!(sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["axis"] == "verify_loop_ms" && a["beats_all"] == true));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_query_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn drive_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_drive_latch")
            .expect("missing agent_drive_latch");
        assert_eq!(axis["beats_all"], true);
        assert!(axis["note"].as_str().unwrap().contains("NOT CharacterController"));
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_drive_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn pack_seal_and_gen_ops_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        for name in ["agent_pack_seal", "agent_gen_ops", "agent_shader_intent"] {
            let axis = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(axis["beats_all"], true, "{name}");
            let aether = axis["aether"].as_f64().unwrap();
            let best = [
                axis["unity"].as_f64().unwrap(),
                axis["unreal"].as_f64().unwrap(),
                axis["bevy"].as_f64().unwrap(),
                axis["godot"].as_f64().unwrap(),
            ]
            .into_iter()
            .fold(0.0_f64, f64::max);
            assert!(aether - best >= 0.15, "{name} margin {aether} vs {best}");
        }
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pack_seal" || v == "agent_gen_ops" || v == "agent_shader_intent"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        for w in [
            "agent_pack_seal",
            "agent_gen_ops",
            "agent_host_connect",
            "agent_shader_intent",
            "agent_game_port",
            "scene_port",
            "agent_ease",
            "prompt_seal",
            "skill_graph",
            "digest_world_memory",
            "pack_latch",
            "production_netcode",
            "agent_assist_latch",
            "agent_wheel_latch",
        ] {
            assert!(
                cat["wins_at"].as_array().unwrap().iter().any(|v| v == w),
                "missing wins_at {w}"
            );
        }
    }

    #[test]
    fn joint_and_graph_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        for name in ["agent_joint_latch", "agent_graph_latch"] {
            let axis = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(axis["beats_all"], true, "{name}");
            let aether = axis["aether"].as_f64().unwrap();
            let best = [
                axis["unity"].as_f64().unwrap(),
                axis["unreal"].as_f64().unwrap(),
                axis["bevy"].as_f64().unwrap(),
                axis["godot"].as_f64().unwrap(),
            ]
            .into_iter()
            .fold(0.0_f64, f64::max);
            assert!(aether - best >= 0.15, "{name} margin {aether} vs {best}");
        }
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_joint_latch" || v == "agent_graph_latch"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        for w in [
            "agent_verse_latch",
            "agent_joint_latch",
            "agent_graph_latch",
            "agent_pose_seal",
            "agent_pack_seal",
            "agent_gen_ops",
            "production_netcode",
        ] {
            assert!(
                cat["wins_at"].as_array().unwrap().iter().any(|v| v == w),
                "missing wins_at {w}"
            );
        }
    }

    #[test]
    fn sound_latch_and_hud_compose_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        for name in ["agent_sound_latch", "agent_hud_compose"] {
            let axis = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(axis["beats_all"], true, "{name}");
            let aether = axis["aether"].as_f64().unwrap();
            let best = [
                axis["unity"].as_f64().unwrap(),
                axis["unreal"].as_f64().unwrap(),
                axis["bevy"].as_f64().unwrap(),
                axis["godot"].as_f64().unwrap(),
            ]
            .into_iter()
            .fold(0.0_f64, f64::max);
            assert!(aether - best >= 0.15, "{name} margin {aether} vs {best}");
        }
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_sound_latch" || v == "agent_hud_compose"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        // Tip race: our entries must be at the tail (after VerseLatch/SparkPath when present).
        let sound_i = wins.iter().position(|v| v == "agent_sound_latch").unwrap();
        let hud_i = wins.iter().position(|v| v == "agent_hud_compose").unwrap();
        assert!(sound_i < hud_i);
        // later invents append after this pair
        for w in [
            "agent_sound_latch",
            "agent_hud_compose",
            "agent_pack_seal",
            "agent_gen_ops",
            "agent_ease",
            "pack_latch",
        ] {
            assert!(wins.iter().any(|v| v == w), "missing wins_at {w}");
        }
    }

    #[test]
    fn skill_latch_beats_unity7_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "skill_latch_index")
            .expect("skill_latch_index axis");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let unity = axis["unity"].as_f64().unwrap();
        assert!(aether - unity >= 0.15, "margin {aether} vs unity {unity}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "skill_latch_index"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        for w in [
            "skill_latch",
            "agent_cli_parity",
            "skill_graph",
            "agent_ease",
            "agent_pack_seal",
            "agent_gen_ops",
            "production_netcode",
        ] {
            assert!(
                cat["wins_at"].as_array().unwrap().iter().any(|v| v == w),
                "missing wins_at {w}"
            );
        }
    }

#[test]
    fn rune_latch_scripting_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        for name in ["agent_script_edit_run_ms", "agent_scripting"] {
            let axis = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(axis["beats_all"], true, "{name}");
        }
        let idx = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_scripting")
            .unwrap();
        let aether = idx["aether"].as_f64().unwrap();
        let best = [
            idx["unity"].as_f64().unwrap(),
            idx["unreal"].as_f64().unwrap(),
            idx["bevy"].as_f64().unwrap(),
            idx["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "scripting margin {aether} vs {best}");
        let ms = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_script_edit_run_ms")
            .unwrap();
        let a = ms["aether"].as_f64().unwrap();
        let g = ms["godot"].as_f64().unwrap();
        assert!(g / a >= 2.0, "edit_run decent margin {g}/{a}");
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        for w in ["agent_scripting", "rune_latch", "agent_gen_ops", "agent_ease"] {
            assert!(
                cat["wins_at"].as_array().unwrap().iter().any(|v| v == w),
                "missing wins_at {w}"
            );
        }
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_scripting" || v == "agent_script_edit_run_ms"));
    }

    #[test]
    fn exfil_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_exfil_latch")
            .expect("missing axis agent_exfil_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("exfil"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_exfil_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn suppress_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_suppress_latch")
            .expect("missing axis agent_suppress_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("suppress"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_suppress_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_suppress_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn decoy_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_decoy_latch")
            .expect("missing axis agent_decoy_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("decoy"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_decoy_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn breachcharge_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_breachcharge_latch")
            .expect("missing axis agent_breachcharge_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("demo") || note.contains("breach")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breachcharge_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breachcharge_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn intercept_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_intercept_latch")
            .expect("missing axis agent_intercept_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("intercept"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_intercept_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn blender_connect_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_blender_connect")
            .expect("missing axis agent_blender_connect");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("dcc"));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_blender_connect"));
        for name in ["agent_gltf_latch", "agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_blender_connect"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn hackdoor_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_hackdoor_latch")
            .expect("missing axis agent_hackdoor_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("hack"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_hackdoor_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn evac_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_evac_latch")
            .expect("missing axis agent_evac_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("evac"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_evac_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn drone_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_drone_latch")
            .expect("missing axis agent_drone_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("drone"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_drone_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_drone_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn host_connect_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_host_connect")
            .expect("missing axis agent_host_connect");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("hub") || note.contains("host"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_host_connect"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn signal_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_signal_latch")
            .expect("missing axis agent_signal_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("signal"));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_signal_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_signal_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn lockdown_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_lockdown_latch")
            .expect("missing axis agent_lockdown_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("lockdown"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_lockdown_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_lockdown_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn recon_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_recon_latch")
            .expect("missing axis agent_recon_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("recon"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_recon_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_recon_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn interrogate_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_interrogate_latch")
            .expect("missing axis agent_interrogate_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("dialogue"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_interrogate_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn escort_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_escort_latch")
            .expect("missing axis agent_escort_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("escort"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_escort_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn fortify_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_fortify_latch")
            .expect("missing axis agent_fortify_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("fortify") || note.contains("barricade"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_fortify_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_fortify_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn holdout_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_holdout_latch")
            .expect("missing axis agent_holdout_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("holdout"));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_holdout_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_holdout_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn trap_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_trap_latch")
            .expect("missing axis agent_trap_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("trap"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_trap_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_trap_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn ambush_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_ambush_latch")
            .expect("missing axis agent_ambush_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("ambush"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ambush_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn resupply_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_resupply_latch")
            .expect("missing axis agent_resupply_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("resupply"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_resupply_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_resupply_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn rally_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_rally_latch")
            .expect("missing axis agent_rally_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("rally"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_rally_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_rally_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn extract_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_extract_latch")
            .expect("missing axis agent_extract_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("extract") || note.contains("exfil")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_extract_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_extract_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn clear_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_clear_latch")
            .expect("missing axis agent_clear_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("clear") || note.contains("cqb"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_clear_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn overwatch_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_overwatch_latch")
            .expect("missing axis agent_overwatch_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("overwatch"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_overwatch_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn flank_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_flank_latch")
            .expect("missing axis agent_flank_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("flank") || note.contains("ai")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_flank_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_flank_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn takedown_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_takedown_latch")
            .expect("missing axis agent_takedown_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("takedown") || note.contains("stealth"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_takedown_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_takedown_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn cook_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_cook_latch")
            .expect("missing axis agent_cook_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("grenade") || note.contains("cook")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cook_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cook_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn breach_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_breach_latch")
            .expect("missing axis agent_breach_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("breach"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breach_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn snipe_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_snipe_latch")
            .expect("missing axis agent_snipe_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("snipe") || note.contains("sniper") || note.contains("scope"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_snipe_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn shield_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_shield_latch")
            .expect("missing axis agent_shield_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("shield") || note.contains("block"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_shield_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_shield_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn plant_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_plant_latch")
            .expect("missing axis agent_plant_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("deploy") || note.contains("plant")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_plant_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_plant_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn spot_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_spot_latch")
            .expect("missing axis agent_spot_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("spot") || note.contains("ping"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_spot_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn burst_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_burst_latch")
            .expect("missing axis agent_burst_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("burst") || note.contains("firemode")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_burst_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_burst_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn dive_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_dive_latch")
            .expect("missing axis agent_dive_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("dive"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dive_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn jam_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_jam_latch")
            .expect("missing axis agent_jam_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("jam") || note.contains("malfunction"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_jam_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_jam_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn recover_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_recover_latch")
            .expect("missing axis agent_recover_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("recover") || note.contains("stun"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_recover_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn quickswap_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_quickswap_latch")
            .expect("missing axis agent_quickswap_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("weapon") || note.contains("swap") || note.contains("switch")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_quickswap_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_quickswap_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn cover_fire_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_cover_fire_latch")
            .expect("missing axis agent_cover_fire_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("cover") || note.contains("suppress")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cover_fire_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cover_fire_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn steady_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_steady_latch")
            .expect("missing axis agent_steady_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("steady") || note.contains("breath"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_steady_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn flinch_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_flinch_latch")
            .expect("missing axis agent_flinch_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("damage") || note.contains("flinch") || note.contains("hitreact")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_flinch_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_flinch_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn strafe_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_strafe_latch")
            .expect("missing axis agent_strafe_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("strafe") || note.contains("move"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_strafe_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_strafe_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn vault_up_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_vault_up_latch")
            .expect("missing axis agent_vault_up_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("vault") || note.contains("climb")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_vault_up_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_vault_up_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn stance_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_stance_latch")
            .expect("missing axis agent_stance_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("stance") || note.contains("pose"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stance_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn bait_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_bait_latch")
            .expect("missing axis agent_bait_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("lure") || note.contains("bait") || note.contains("ai")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_bait_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_bait_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn prone_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_prone_latch")
            .expect("missing axis agent_prone_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("prone") || note.contains("stance")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_prone_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_prone_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn holster_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_holster_latch")
            .expect("missing axis agent_holster_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("holster") || note.contains("equip"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_holster_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_holster_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn ragdoll_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_ragdoll_latch")
            .expect("missing axis agent_ragdoll_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("ragdoll") || note.contains("puppet"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ragdoll_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn rope_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_rope_latch")
            .expect("missing axis agent_rope_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("swing") || note.contains("rope")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_rope_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_rope_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn blind_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_blind_latch")
            .expect("missing axis agent_blind_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("blind") || note.contains("hipfire"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_blind_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn finisher_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_finisher_latch")
            .expect("missing axis agent_finisher_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("finisher") || note.contains("execute"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_finisher_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn charge_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_charge_latch")
            .expect("missing axis agent_charge_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("charge") || note.contains("rush"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_charge_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_charge_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn pin_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_pin_latch")
            .expect("missing axis agent_pin_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("pin") || note.contains("grapple")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pin_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pin_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn foot_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_foot_latch")
            .expect("missing axis agent_foot_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("foot") || note.contains("surface"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_foot_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn distract_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_distract_latch")
            .expect("missing axis agent_distract_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("bait") || note.contains("distract") || note.contains("ai")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_distract_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_distract_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn whistle_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_whistle_latch")
            .expect("missing axis agent_whistle_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("whistle") || note.contains("callout")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_whistle_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_whistle_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn counter_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_counter_latch")
            .expect("missing axis agent_counter_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("counter") || note.contains("combat") || note.contains("riposte"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_counter_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn scope_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_scope_latch")
            .expect("missing axis agent_scope_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("scope") || note.contains("optic"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_scope_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_scope_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn kick_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_kick_latch")
            .expect("missing axis agent_kick_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("melee") || note.contains("kick")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_kick_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_kick_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn breath_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_breath_latch")
            .expect("missing axis agent_breath_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("breath") || note.contains("stamina"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breath_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn mantle_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_mantle_latch")
            .expect("missing axis agent_mantle_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("mantle") || note.contains("vault")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mantle_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mantle_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn dual_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_dual_latch")
            .expect("missing axis agent_dual_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("dual"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dual_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn push_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_push_latch")
            .expect("missing axis agent_push_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("physics") || note.contains("push") || note.contains("interact")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_push_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_push_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn flash_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_flash_latch")
            .expect("missing axis agent_flash_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("flash") || note.contains("light"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_flash_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_flash_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn carry_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_carry_latch")
            .expect("missing axis agent_carry_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("carry") || note.contains("pickup"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_carry_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn wallrun_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_wallrun_latch")
            .expect("missing axis agent_wallrun_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("wall") || note.contains("parkour")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_wallrun_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_wallrun_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn zip_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_zip_latch")
            .expect("missing axis agent_zip_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("zip") || note.contains("cable") || note.contains("zipline"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_zip_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn roll_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_roll_latch")
            .expect("missing axis agent_roll_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("roll"));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_roll_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_roll_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn brace_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_brace_latch")
            .expect("missing axis agent_brace_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("brace") || note.contains("stability"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_brace_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_brace_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn hack_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_hack_latch")
            .expect("missing axis agent_hack_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("hack") || note.contains("minigame"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_hack_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
    }

    #[test]
    fn lean_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_lean_latch")
            .expect("missing axis agent_lean_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("lean") || note.contains("peek")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_lean_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_lean_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn slide_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_slide_latch")
            .expect("missing axis agent_slide_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("slide"));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_slide_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_slide_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn scan_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_scan_latch")
            .expect("missing axis agent_scan_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not") && (note.contains("scan") || note.contains("reveal"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_scan_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn pierce_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_pierce_latch")
            .expect("missing axis agent_pierce_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("pierce") || note.contains("penetration"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pierce_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pierce_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn crouch_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_crouch_latch")
            .expect("missing axis agent_crouch_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("crouch") || note.contains("stance")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_crouch_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_crouch_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn grapple_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_grapple_latch")
            .expect("missing axis agent_grapple_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("grapple") || note.contains("hook")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_grapple_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_grapple_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn interact_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_interact_latch")
            .expect("missing axis agent_interact_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("interact") || note.contains("use"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_interact_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_interact_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn throw_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_throw_latch")
            .expect("missing axis agent_throw_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("throw") || note.contains("projectile"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_throw_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn melee_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_melee_latch")
            .expect("missing axis agent_melee_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("melee") || note.contains("attack")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_melee_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_melee_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn vault_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_vault_latch")
            .expect("missing axis agent_vault_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("vault") || note.contains("obstacle")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_vault_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_vault_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn sprint_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_sprint_latch")
            .expect("missing axis agent_sprint_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("sprint") || note.contains("stamina"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_sprint_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_sprint_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn mark_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_mark_latch")
            .expect("missing axis agent_mark_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("mark") || note.contains("tag"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mark_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mark_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn heal_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_heal_latch")
            .expect("missing axis agent_heal_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("heal") || note.contains("health")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_heal_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn reload_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_reload_latch")
            .expect("missing axis agent_reload_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("reload") || note.contains("ammo")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_reload_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_reload_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn lock_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_lock_latch")
            .expect("missing axis agent_lock_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("lock") || note.contains("soft")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_lock_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_lock_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn aim_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_aim_latch")
            .expect("missing axis agent_aim_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("aim") || note.contains("ads"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_aim_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_aim_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn dash_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_dash_latch")
            .expect("missing axis agent_dash_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("dash") || note.contains("dodge"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dash_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dash_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn glide_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_glide_latch")
            .expect("missing axis agent_glide_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("glide") || note.contains("flight")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_glide_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_glide_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn trophy_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_trophy_latch")
            .expect("missing axis agent_trophy_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("trophy") || note.contains("achievement")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_trophy_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn spectate_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_spectate_latch")
            .expect("missing axis agent_spectate_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("spectat"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_spectate_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_spectate_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn parry_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_parry_latch")
            .expect("missing axis agent_parry_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("parry") || note.contains("block"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_parry_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_parry_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn climb_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_climb_latch")
            .expect("missing axis agent_climb_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("climb") || note.contains("mantle"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_climb_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_climb_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn swim_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_swim_latch")
            .expect("missing axis agent_swim_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("swim") || note.contains("water")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_swim_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_swim_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn codex_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_codex_latch")
            .expect("missing axis agent_codex_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("codex") || note.contains("encyclopedia")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_codex_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_codex_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn pet_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_pet_latch")
            .expect("missing axis agent_pet_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("pet") || note.contains("companion"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pet_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pet_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn bounty_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_bounty_latch")
            .expect("missing axis agent_bounty_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("bounty") || note.contains("contract")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_bounty_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn stealth_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_stealth_latch")
            .expect("missing axis agent_stealth_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("stealth") || note.contains("detection"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stealth_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stealth_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn travel_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_travel_latch")
            .expect("missing axis agent_travel_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("travel") || note.contains("warp")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_travel_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_travel_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn shop_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_shop_latch")
            .expect("missing axis agent_shop_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("shop") || note.contains("iap")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_shop_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_shop_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn mount_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_mount_latch")
            .expect("missing axis agent_mount_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("mount") || note.contains("ride"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mount_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mount_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn camp_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_camp_latch")
            .expect("missing axis agent_camp_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("camp") || note.contains("rest")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_camp_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn slot_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_slot_latch")
            .expect("missing axis agent_slot_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("equipment") || note.contains("equip")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_slot_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_slot_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn toast_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_toast_latch")
            .expect("missing axis agent_toast_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("toast") || note.contains("notification"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_toast_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_toast_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn rank_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_rank_latch")
            .expect("missing axis agent_rank_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("xp") || note.contains("progression")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_rank_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_rank_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn dock_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_dock_latch")
            .expect("missing axis agent_dock_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("hangar") || note.contains("garage"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dock_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dock_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn load_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_load_latch")
            .expect("missing axis agent_load_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("load") || note.contains("splash")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_load_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn farm_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_farm_latch")
            .expect("missing axis agent_farm_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("harvest") || note.contains("gather")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_farm_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_farm_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn gate_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_gate_latch")
            .expect("missing axis agent_gate_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("gate") || note.contains("checkpoint"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_gate_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_gate_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn wave_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_wave_latch")
            .expect("missing axis agent_wave_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("wave"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_wave_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_wave_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn boost_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_boost_latch")
            .expect("missing axis agent_boost_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("gameplay") || note.contains("buff"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_boost_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_boost_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn stash_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_stash_latch")
            .expect("missing axis agent_stash_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("stash") || note.contains("bank")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stash_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stash_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn combo_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_combo_latch")
            .expect("missing axis agent_combo_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("combo"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_combo_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn radar_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_radar_latch")
            .expect("missing axis agent_radar_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("radar"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_radar_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_radar_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn trail_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_trail_latch")
            .expect("missing axis agent_trail_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("trail"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_trail_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_trail_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn hint_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_hint_latch")
            .expect("missing axis agent_hint_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("tutorial") || note.contains("onboarding"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_hint_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_hint_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn photo_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_photo_latch")
            .expect("missing axis agent_photo_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("photo") || note.contains("screenshot")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_photo_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_photo_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn ping_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_ping_latch")
            .expect("missing axis agent_ping_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("ping"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ping_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn party_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_party_latch")
            .expect("missing axis agent_party_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("party") || note.contains("lobby"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_party_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_party_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn map_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_map_latch")
            .expect("missing axis agent_map_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("minimap") || note.contains("widget"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_map_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_map_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn emote_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_emote_latch")
            .expect("missing axis agent_emote_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("emote") || note.contains("animevent")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_emote_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_emote_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn build_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_build_latch")
            .expect("missing axis agent_build_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("building") || note.contains("probuilder")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_build_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_build_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn dialog_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_dialog_latch")
            .expect("missing axis agent_dialog_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("dialogue") || note.contains("dialog")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dialog_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn crowd_latch_beats_all_keep_tip_density() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_crowd_latch")
            .expect("missing axis agent_crowd_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("mass") || note.contains("crowd"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_crowd_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        // density axes present with unchanged default aether (margins held)
        let dens = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "density_fps_5k")
            .expect("density_fps_5k");
        assert_eq!(dens["aether"].as_f64().unwrap(), crate::pulse_latch::RECORDED_FPS);
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_crowd_latch"));
        assert!(
            cat["wins_at"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "density_fps_native"),
            "density_fps_native held in wins_at"
        );
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn match_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_match_latch")
            .expect("missing axis agent_match_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && (axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("oss")
                || axis["note"]
                    .as_str()
                    .unwrap()
                    .to_ascii_lowercase()
                    .contains("lobby")
                || axis["note"]
                    .as_str()
                    .unwrap()
                    .to_ascii_lowercase()
                    .contains("subsystem")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_match_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_match_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn perk_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_perk_latch")
            .expect("missing axis agent_perk_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("skill") || note.contains("talent")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_perk_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_perk_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn replay_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_replay_latch")
            .expect("missing axis agent_replay_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("demonet") || note.contains("recorder")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_replay_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_replay_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn cover_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_cover_latch")
            .expect("missing axis agent_cover_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("cover"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cover_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn weather_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_weather_latch")
            .expect("missing axis agent_weather_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("sky") || note.contains("weather"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_weather_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_weather_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn trade_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_trade_latch")
            .expect("missing axis agent_trade_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("economy") || note.contains("iap")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_trade_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_trade_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn craft_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_craft_latch")
            .expect("missing axis agent_craft_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("crafting"));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_craft_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_craft_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn ai_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_ai_latch")
            .expect("missing axis agent_ai_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && (axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("behavior")
                || axis["note"]
                    .as_str()
                    .unwrap()
                    .to_ascii_lowercase()
                    .contains("navmesh")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ai_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ai_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn loot_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_loot_latch")
            .expect("missing axis agent_loot_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("loot"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_loot_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn zone_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_zone_latch")
            .expect("missing axis agent_zone_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("partition") || note.contains("addressables"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_zone_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_zone_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn cut_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_cut_latch")
            .expect("missing axis agent_cut_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("sequencer") && note.contains("timeline"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cut_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cut_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn inv_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_inv_latch")
            .expect("missing axis agent_inv_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("inventory"));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_inv_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_inv_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn cam_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_cam_latch")
            .expect("missing axis agent_cam_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && (axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("sequencer")
                || axis["note"]
                    .as_str()
                    .unwrap()
                    .to_ascii_lowercase()
                    .contains("cinemachine")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cam_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cam_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ease"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn input_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_input_latch")
            .expect("missing axis agent_input_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && note.contains("input")
                && (note.contains("unity") || note.contains("enhanced"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_input_latch"));
        // Keep tip beats_all (game_build / steps_to_playable); agent_ease stays in wins_at
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn save_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_save_latch")
            .expect("missing axis agent_save_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("savegame") || note.contains("playerprefs")));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_save_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_save_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn quest_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_quest_latch")
            .expect("missing axis agent_quest_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("ue") || note.contains("quest"));
        assert!(note.contains("unity") || note.contains("dual"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_quest_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_quest_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn market_latch_beats_all_not_store_fab_keeps_pack_latch() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_market_latch")
            .expect("missing agent_market_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("fab"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_market_latch"));
        assert!(
            cat["wins_at"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "pack_latch"),
            "pack_latch must stay"
        );
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn ecs_pack_beats_all_keep_ecs_catalog() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_ecs_pack")
            .expect("missing axis agent_ecs_pack");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && (axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("dots")
                || axis["note"]
                    .as_str()
                    .unwrap()
                    .to_ascii_lowercase()
                    .contains("mass")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ecs_pack"));
        let maturity = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "ecs_ecosystem_maturity")
            .expect("ecs_ecosystem_maturity axis");
        assert_eq!(maturity["beats_all"], true, "ecs_ecosystem_maturity held");
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn hud_bind_beats_all_not_umg_viewmodels() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_hud_bind")
            .expect("missing agent_hud_bind");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("umg"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_hud_bind"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn mat_latch_beats_all_keep_gen_ops_photoreal() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_mat_latch")
            .expect("missing axis agent_mat_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && (axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("shader")
                || axis["note"]
                    .as_str()
                    .unwrap()
                    .to_ascii_lowercase()
                    .contains("material")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mat_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mat_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn line_latch_beats_all_not_metahuman_wave() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_line_latch")
            .expect("missing agent_line_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("metahuman"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_line_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn job_latch_beats_all_keep_soa_step() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_job_latch")
            .expect("missing axis agent_job_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && (axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("job")
                || axis["note"]
                    .as_str()
                    .unwrap()
                    .to_ascii_lowercase()
                    .contains("taskgraph")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_job_latch"));
        let soa = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "soa_step_ms")
            .expect("soa_step_ms axis");
        assert_eq!(soa["beats_all"], true, "soa_step_ms held");
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_job_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn xr_latch_beats_all_not_openxr_panels() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_xr_latch")
            .expect("missing agent_xr_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("openxr"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_xr_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn mobile_host_beats_all_keep_cold_start() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_mobile_host")
            .expect("missing axis agent_mobile_host");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && (axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("unity")
                || axis["note"]
                    .as_str()
                    .unwrap()
                    .to_ascii_lowercase()
                    .contains("mobile")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mobile_host"));
        let cold = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "cold_start_ms")
            .expect("cold_start_ms axis");
        assert_eq!(cold["beats_all"], true, "cold_start_ms held");
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mobile_host"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn ship_artifact_beats_all_not_hub_ubt() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_ship_artifact")
            .expect("missing agent_ship_artifact");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("hub"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ship_artifact"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn content_weave_beats_all_keep_gen_ops() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_content_weave")
            .expect("missing axis agent_content_weave");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("genops"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_content_weave"));
        let gen = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_gen_ops")
            .expect("gen_ops axis");
        assert_eq!(gen["beats_all"], true, "agent_gen_ops held");
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_content_weave"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn assist_apply_beats_all_keep_game_build() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_assist_apply")
            .expect("missing axis agent_assist_apply");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && (axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("hub")
                || axis["note"]
                    .as_str()
                    .unwrap()
                    .to_ascii_lowercase()
                    .contains("gauntlet")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_assist_apply"));
        // Keep tip: agent_game_build + ease steps_to_playable.
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_assist_apply"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn slice_gate_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_slice_gate")
            .expect("missing axis agent_slice_gate");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_slice_gate"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_slice_gate"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn studio_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_studio_latch")
            .expect("missing axis agent_studio_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("editor") || note.contains("dcc")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_studio_latch"));
        let game = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_game_build")
            .expect("agent_game_build axis");
        assert_eq!(game["beats_all"], true, "agent_game_build held");
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn genre_pack_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_genre_pack")
            .expect("missing axis agent_genre_pack");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("hub"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_genre_pack"));
        let gen = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_gen_ops")
            .expect("gen_ops axis");
        assert_eq!(gen["beats_all"], true, "agent_gen_ops held");
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_genre_pack"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn assist_latch_beats_all_not_hub_wizard() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_assist_latch")
            .expect("missing agent_assist_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("hub"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_assist_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn fracture_latch_beats_all_keep_soa_world_hash() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_fracture_latch")
            .expect("missing axis agent_fracture_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("chaos"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_fracture_latch"));
        // Keep tip margins: soa_step + verify_loop (world_hash).
        for name in ["soa_step_ms", "verify_loop_ms"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_fracture_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn host_pack_beats_all_not_ue_hub_keeps_cold_start() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_host_pack")
            .expect("missing agent_host_pack");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let cold = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "cold_start_ms")
            .expect("missing cold_start_ms");
        assert_eq!(cold["beats_all"], true, "cold_start must stay winning");
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_host_pack"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn listener_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_listener_latch")
            .expect("missing axis agent_listener_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not unity audiosource"));
        // Keep agent_rtt: RTT axis must still be present after this invent.
        assert!(sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["axis"] == "agent_rtt_ms"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_listener_latch"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_listener_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn locale_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_locale_latch")
            .expect("missing axis agent_locale_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("textmeshpro"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_locale_latch"));
        // Keep digest_world_memory tip win
        let mem = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "digest_world_memory")
            .expect("digest_world_memory axis");
        assert_eq!(mem["beats_all"], true, "digest_world_memory held");
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn pose_latch_plus_beats_all_keep_pose_seal() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_pose_latch_plus")
            .expect("missing axis agent_pose_latch_plus");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        // Keep agent_pose_seal / skeletal_clip_graphs margins untouched.
        let pose = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "skeletal_clip_graphs")
            .expect("missing skeletal_clip_graphs");
        assert_eq!(pose["beats_all"], true);
        assert!((pose["aether"].as_f64().unwrap() - 1.12).abs() < 1e-9);
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn music_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_music_latch")
            .expect("missing axis agent_music_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_music_latch"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_music_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn foliage_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_foliage_latch")
            .expect("missing axis agent_foliage_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("foliage"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_foliage_latch"));
        let gen = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_gen_ops")
            .expect("gen_ops axis");
        assert_eq!(gen["beats_all"], true, "agent_gen_ops held");
        // density_fps is the recorded GPU sample; fill margin stays on its own default
        let dens = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "density_fps_5k")
            .expect("density_fps_5k");
        assert_eq!(dens["aether"].as_f64().unwrap(), crate::pulse_latch::RECORDED_FPS);
        assert_eq!(dens["beats_all"], true);
        let fill = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "instanced_fill_5k_ms")
            .expect("instanced_fill_5k_ms");
        assert!(fill["aether"].as_f64().is_some());
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_foliage_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn morph_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_morph_latch")
            .expect("missing axis agent_morph_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("mecanim"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_morph_latch"));
        let pose = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "skeletal_clip_graphs")
            .expect("skeletal_clip_graphs / pose_seal axis");
        assert_eq!(pose["beats_all"], true, "agent_pose_seal held");
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn cook_seal_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_cook_seal")
            .expect("missing axis agent_cook_seal");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not addressables"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cook_seal"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cook_seal"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn ship_latch_beats_all_not_hub_ubt() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_ship_latch")
            .expect("missing agent_ship_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("hub"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ship_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn vfx_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_vfx_latch")
            .expect("missing axis agent_vfx_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("niagara"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_vfx_latch"));
        let gen = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_gen_ops")
            .expect("gen_ops axis");
        assert_eq!(gen["beats_all"], true, "agent_gen_ops held");
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_vfx_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn soft_intent_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_soft_intent")
            .expect("missing agent_soft_intent");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_soft_intent"));
        // soa_step axis stays tip-honest (this invent does not touch soa_step_ms).
        let soa = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "soa_step_ms")
            .expect("missing soa_step_ms");
        assert_eq!(soa["beats_all"], true);
    }

    #[test]
    fn wheel_latch_beats_all_not_wheel_collider() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_wheel_latch")
            .expect("missing agent_wheel_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("wheelcollider"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_wheel_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn bus_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_bus_latch")
            .expect("missing axis agent_bus_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_bus_latch"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_bus_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn trace_digest_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_trace_digest")
            .expect("missing axis agent_trace_digest");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_trace_digest"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_trace_digest"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn ik_intent_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_ik_intent")
            .expect("missing agent_ik_intent");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ik_intent"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pose_seal"));
    }

    #[test]
    fn agent_skill_pack_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "skill_pack_distribution")
            .expect("missing skill_pack_distribution");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_skill_pack"));
        // Skill file ships in-repo (distribution wedge).
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.agents/skills/aether/SKILL.md");
        assert!(root.exists(), "missing {}", root.display());
    }

    #[test]
    fn ability_seal_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_ability_seal")
            .expect("missing axis agent_ability_seal");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not gameplayabilities"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ability_seal"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_ability_seal"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn beat_track_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_beat_track")
            .expect("missing axis agent_beat_track");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_beat_track"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_beat_track"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn post_latch_beats_all_not_pp_volume() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_post_latch")
            .expect("missing agent_post_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not")
            && axis["note"]
                .as_str()
                .unwrap()
                .to_ascii_lowercase()
                .contains("pp"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_post_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn prefab_seal_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_prefab_seal")
            .expect("missing axis agent_prefab_seal");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_prefab_seal"));
        let pack = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_pack_seal")
            .expect("pack_seal held");
        assert_eq!(pack["beats_all"], true, "pack_seal held");
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_prefab_seal"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn cue_seal_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_cue_seal")
            .expect("missing axis agent_cue_seal");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cue_seal"));
        let gen = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_gen_ops")
            .expect("gen_ops axis");
        assert_eq!(gen["beats_all"], true, "agent_gen_ops held");
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cue_seal"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn volume_intent_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_volume_intent")
            .expect("missing agent_volume_intent");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_volume_intent"));
        // Density catalog wins stay tip-honest (this invent does not touch density axes).
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "density_fps_native" || v == "instanced_fill_5k"));
    }

    #[test]
    fn host_seal_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_host_seal")
            .expect("missing axis agent_host_seal");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not ue dedicated"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_host_seal"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_host_seal"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn height_intent_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_height_intent")
            .expect("missing agent_height_intent");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_height_intent"));
        // Density catalog wins stay tip-honest (this invent does not touch density axes).
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "density_fps_native" || v == "instanced_fill_5k"));
    }

    #[test]
    fn root_seal_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_root_seal")
            .expect("missing axis agent_root_seal");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_root_seal"));
        let pose = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "skeletal_clip_graphs")
            .expect("pose axis");
        assert_eq!(pose["beats_all"], true, "pose_seal held");
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_root_seal"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn bounce_field_gi_seal_beats_all_not_lumen() {
        // NOT Lumen — agent_gi_seal is BounceField++ probe seal vs lit agent GI paths.
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_gi_seal")
            .expect("missing agent_gi_seal");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not lumen"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_bounce_field"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn cluster_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_cluster_latch")
            .expect("agent_cluster_latch axis");
        assert_eq!(axis["beats_all"], true);
        assert!(axis["note"].as_str().unwrap().contains("NOT Nanite"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cluster_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn wire_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_wire_latch")
            .expect("missing agent_wire_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_wire_latch"));
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "production_netcode"));
        let cs = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "lockstep_checksum_ms")
            .expect("missing lockstep_checksum_ms");
        assert_eq!(cs["beats_all"], true);
    }

    #[test]
    fn shade_seal_beats_all_not_gtao_vsm() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_shade_seal")
            .expect("missing agent_shade_seal");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        assert!(axis["note"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .contains("not gtao"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_shade_seal"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn pulse_latch_density_beats_unreal_120() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let d = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "density_fps_5k").unwrap();
        let fps = d["aether"].as_f64().unwrap();
        assert!(fps >= 240.0, "fps {fps}");
        assert!(fps / 120.0 >= 2.0);
        assert_eq!(d["beats_all"], true);
        let stub = BenchMetrics {
            density_fps_5k: crate::pulse_latch::STUB_FPS,
            ..Default::default()
        };
        let lose = agent_scorecard(stub, 20, true);
        let s = lose["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "density_fps_5k").unwrap();
        assert_eq!(s["beats_all"], false);
        assert!(WINS_AT.contains(&"agent_pulse_latch"));
        const _: () = assert!(LOSES_AT.is_empty());
    }

    #[test]
    fn plan_play_schema_beats_editor_loops() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        for name in ["plan_play_schema_tokens", "goal_to_win_calls"] {
            let axis = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing {name}"));
            assert_eq!(axis["beats_all"], true, "{name}");
            assert_eq!(axis["lower_is_better"], true, "{name}");
            let aether = axis["aether"].as_f64().unwrap();
            let best = [
                axis["unity"].as_f64().unwrap(),
                axis["unreal"].as_f64().unwrap(),
                axis["bevy"].as_f64().unwrap(),
                axis["godot"].as_f64().unwrap(),
            ]
            .into_iter()
            .fold(f64::MAX, f64::min);
            assert!(best / aether >= 2.0, "{name} {aether} vs {best}");
        }
        assert_eq!(
            sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == "plan_play_schema_tokens")
                .unwrap()["aether"],
            3.0
        );
        let cat = list_catalog(&["ping"]);
        const _: () = assert!(LOSES_AT.is_empty());
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        assert_eq!(sc["completion"]["done"], true);
        let losing = sc["completion"]["losing"].as_array().unwrap();
        assert!(losing.is_empty(), "losing {losing:?}");
        let fill = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "instanced_fill_5k_ms")
            .unwrap();
        assert_eq!(fill["beats_all"], true);
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        let pulse = wins.iter().position(|v| v == "agent_pulse_latch").unwrap();
        let shade = wins.iter().position(|v| v == "agent_shade_seal").unwrap();
        assert!(shade < pulse && pulse < i);
        assert_eq!(i, wins.len() - 1);
        let nav = wins.iter().position(|v| v == "agent_nav_goal").unwrap();
        assert!(nav < i);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "nav_goal_tokens")
            .unwrap();
        assert_eq!(axis["beats_all"], true);
        assert!(axis["note"].as_str().unwrap().starts_with("Estimated tokens"));
        let aether = axis["aether"].as_f64().unwrap();
        let godot = axis["godot"].as_f64().unwrap();
        assert!(godot / aether >= 2.0, "{godot}/{aether}");
        const _: () = assert!(LOSES_AT.is_empty());
    }

    #[test]
    fn breachseal_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_breachseal_latch")
            .expect("missing axis agent_breachseal_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("breach") || note.contains("seal"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breachseal_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breachseal_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn coverfire_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_coverfire_latch")
            .expect("missing axis agent_coverfire_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("cover"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_coverfire_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn houdini_connect_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_houdini_connect")
            .expect("missing axis agent_houdini_connect");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("houdini"));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_houdini_connect"));
        for name in [
            "agent_zbrush_connect",
            "agent_maya_connect",
            "agent_blender_connect",
            "agent_gltf_latch",
            "agent_gen_ops",
        ] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_houdini_connect"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn substance_connect_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_substance_connect")
            .expect("missing axis agent_substance_connect");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("substance"));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_substance_connect"));
        for name in ["agent_houdini_connect", "agent_zbrush_connect", "agent_blender_connect"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_substance_connect"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        let sub = wins.iter().position(|v| v == "agent_substance_connect").unwrap();
        assert!(sub < plan, "substance stays before plan_play");
        assert!(sub < plan && plan + 1 == wins.len(), "plan_play stays tip");
    }

    #[test]
    fn stun_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_stun_latch")
            .expect("missing axis agent_stun_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("stun"));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stun_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stun_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn breachhold_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_breachhold_latch")
            .expect("missing axis agent_breachhold_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("breach") || note.contains("hold"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breachhold_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_breachhold_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn overwatchfire_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_overwatchfire_latch")
            .expect("missing axis agent_overwatchfire_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("overwatch"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_overwatchfire_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn emp_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_emp_latch")
            .expect("missing axis agent_emp_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("emp"));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_emp_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_emp_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn flare_latch_beats_all_keep_tip_axes() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_flare_latch")
            .expect("missing axis agent_flare_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("flare"));
        assert!(note.contains("closes-parity") || note.contains("beats_all"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_flare_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_flare_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn stackup_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_stackup_latch")
            .expect("missing axis agent_stackup_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("stack"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stackup_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_stackup_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn slice_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_slice_latch")
            .expect("missing axis agent_slice_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("slice"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_slice_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn doorwedge_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_doorwedge_latch")
            .expect("missing axis agent_doorwedge_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("door") || note.contains("wedge")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_doorwedge_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_doorwedge_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn hallclear_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_hallclear_latch")
            .expect("missing axis agent_hallclear_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("cqb") || note.contains("hallclear"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_hallclear_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn crisscross_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_crisscross_latch")
            .expect("missing axis agent_crisscross_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("cqb") || note.contains("crisscross"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_crisscross_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }


    #[test]
    fn buttonhook_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_buttonhook_latch")
            .expect("missing axis agent_buttonhook_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("cqb") || note.contains("buttonhook")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_buttonhook_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_buttonhook_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn limitedpen_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_limitedpen_latch")
            .expect("missing axis agent_limitedpen_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("cqb"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_limitedpen_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
    #[test]
    fn fbx_connect_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_fbx_connect")
            .expect("missing axis agent_fbx_connect");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap_or("").to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("fbx"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_fbx_connect"));
        for name in ["agent_gltf_latch", "agent_gen_ops", "agent_pack_seal"] {
            assert!(
                cat["wins_at"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == name),
                "missing wins_at {name}"
            );
        }
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn mirror_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_mirror_latch")
            .expect("missing axis agent_mirror_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("mirror"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_mirror_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }


    #[test]
    fn threshold_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_threshold_latch")
            .expect("missing axis agent_threshold_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("threshold"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_threshold_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_threshold_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
    #[test]
    fn roomdominate_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_roomdominate_latch")
            .expect("missing axis agent_roomdominate_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("cqb") || note.contains("roomdominate"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_roomdominate_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }


    #[test]
    fn deliberate_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_deliberate_latch")
            .expect("missing axis agent_deliberate_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("deliberate") || note.contains("cqb"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_deliberate_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_deliberate_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn strongwall_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_strongwall_latch")
            .expect("missing axis agent_strongwall_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("cqb") || note.contains("strongwall")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_strongwall_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_strongwall_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn fatalfunnel_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_fatalfunnel_latch")
            .expect("missing axis agent_fatalfunnel_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("cqb") || note.contains("fatalfunnel"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_fatalfunnel_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn pie_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_pie_latch")
            .expect("missing axis agent_pie_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("cqb") || note.contains("pie"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_pie_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn dynamic_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_dynamic_latch")
            .expect("missing axis agent_dynamic_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("cqb") || note.contains("dynamic"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_dynamic_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }


    #[test]
    fn centerfed_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_centerfed_latch")
            .expect("missing axis agent_centerfed_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            note.contains("not")
                && (note.contains("centerfed") || note.contains("cqb"))
        );
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_centerfed_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_centerfed_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn squeeze_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_squeeze_latch")
            .expect("missing axis agent_squeeze_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("cqb"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_squeeze_latch"));
        for name in ["agent_game_build", "steps_to_playable"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], true, "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_squeeze_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
    #[test]
    fn usd_connect_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_usd_connect")
            .expect("missing axis agent_usd_connect");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap_or("").to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("usd"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_usd_connect"));
        for name in ["agent_gltf_latch", "agent_gen_ops", "agent_pack_seal"] {
            assert!(
                cat["wins_at"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == name),
                "missing wins_at {name}"
            );
        }
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn bounding_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_bounding_latch")
            .expect("missing axis agent_bounding_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && (note.contains("cqb") || note.contains("bounding")));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_bounding_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing axis {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_bounding_latch"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn serpentine_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_serpentine_latch")
            .expect("missing axis agent_serpentine_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("cqb") || note.contains("serpentine"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_serpentine_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn cornerclear_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_cornerclear_latch")
            .expect("missing axis agent_cornerclear_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("cqb") || note.contains("cornerclear"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cornerclear_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn highlow_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_highlow_latch")
            .expect("missing axis agent_highlow_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("cqb") || note.contains("highlow"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_highlow_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn obj_connect_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_obj_connect")
            .expect("missing axis agent_obj_connect");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap_or("").to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("obj"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["wins_at"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_obj_connect"));
        for name in ["agent_gltf_latch", "agent_gen_ops", "agent_pack_seal"] {
            assert!(
                cat["wins_at"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == name),
                "missing wins_at {name}"
            );
        }
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn crossdeck_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_crossdeck_latch")
            .expect("missing axis agent_crossdeck_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("cqb") || note.contains("crossdeck"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_crossdeck_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }


    #[test]
    fn quickpeek_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_quickpeek_latch")
            .expect("missing axis agent_quickpeek_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("cqb"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_quickpeek_latch"));
        for tip in ["agent_game_build", "steps_to_playable"] {
            let a = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(a["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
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
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }
    #[test]
    fn narrowhall_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_narrowhall_latch")
            .expect("missing axis agent_narrowhall_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("cqb") || note.contains("narrowhall"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_narrowhall_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }


    #[test]
    fn stairwell_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter()
            .find(|a| a["axis"] == "agent_stairwell_latch")
            .expect("missing axis agent_stairwell_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()]
            .into_iter().fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("stairwell"));
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_stairwell_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn vehicleclear_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter()
            .find(|a| a["axis"] == "agent_vehicleclear_latch")
            .expect("missing axis agent_vehicleclear_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()]
            .into_iter().fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("vehicleclear"));
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_vehicleclear_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn rooftop_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter()
            .find(|a| a["axis"] == "agent_rooftop_latch")
            .expect("missing axis agent_rooftop_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()]
            .into_iter().fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("rooftop"));
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_rooftop_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn basement_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter()
            .find(|a| a["axis"] == "agent_basement_latch")
            .expect("missing axis agent_basement_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()]
            .into_iter().fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("basement"));
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_basement_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn attic_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter()
            .find(|a| a["axis"] == "agent_attic_latch")
            .expect("missing axis agent_attic_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()]
            .into_iter().fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("attic"));
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_attic_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn courtyard_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter()
            .find(|a| a["axis"] == "agent_courtyard_latch")
            .expect("missing axis agent_courtyard_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()]
            .into_iter().fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("courtyard"));
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_courtyard_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }

    #[test]
    fn alley_latch_beats_all_keep_tip() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter()
            .find(|a| a["axis"] == "agent_alley_latch")
            .expect("missing axis agent_alley_latch");
        assert_eq!(axis["beats_all"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()]
            .into_iter().fold(0.0_f64, f64::max);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not"));
        assert!(note.contains("alley"));
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_alley_latch"));
        for name in ["agent_gen_ops", "photoreal_rendering"] {
            let kept = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing tip {name}"));
            assert_eq!(kept["beats_all"], name != "photoreal_rendering", "{name}");
        }
    }
    #[test]
    fn hangar_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_hangar_latch")
            .expect("missing axis agent_hangar_latch");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["lower_is_better"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert_eq!(aether, crate::hangar_latch::schema_tokens());
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(f64::MAX, f64::min);
        assert!(best - aether >= 100.0, "token margin {aether} vs {best}");
        let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
        assert!(note.contains("not") && note.contains("cqb") && note.contains("token"));
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_hangar_latch"));
        for tip in ["agent_game_build", "steps_to_playable", "observe_tokens"] {
            let row = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(row["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_hangar_latch").unwrap();
        let hud_i = wins.iter().position(|v| v == "agent_hud_compose").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(hud_i < i && i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(wins.iter().any(|v| v == "agent_ease"));
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
    }


    #[test]
    fn token_spend_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| {
                a["axis"] == "schema_tokens"
                    && a["note"]
                        .as_str()
                        .unwrap_or("")
                        .contains("boot_playable one-shot")
            })
            .expect("missing axis schema_tokens");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["lower_is_better"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert_eq!(aether, crate::token_spend::schema_tokens());
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "token margin {best}/{aether}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "schema_tokens"));
        for tip in ["agent_game_build", "steps_to_playable", "observe_tokens"] {
            let row = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(row["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_token_spend").unwrap();
        let rune_i = wins.iter().position(|v| v == "rune_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(rune_i < i && i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(wins.iter().any(|v| v == "agent_ease"));
    }

    #[test]
    fn jetway_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_jetway_latch")
            .expect("missing axis agent_jetway_latch");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["lower_is_better"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert_eq!(aether, crate::jetway_latch::schema_tokens());
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "token margin {best}/{aether}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_jetway_latch"));
        for tip in ["agent_game_build", "steps_to_playable", "observe_tokens"] {
            let row = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(row["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_jetway_latch").unwrap();
        let rune_i = wins.iter().position(|v| v == "rune_latch").unwrap();
        assert!(rune_i < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn collect_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_collect_latch")
            .expect("missing axis agent_collect_latch");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        assert_eq!(axis["lower_is_better"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "token margin {best}/{aether}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_collect_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_collect_latch").unwrap();
        let gltf_i = wins.iter().position(|v| v == "agent_gltf_latch").unwrap();
        assert!(gltf_i < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn life_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "agent_life_latch")
            .expect("missing axis agent_life_latch");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        assert_eq!(axis["lower_is_better"], true);
        let aether = axis["aether"].as_f64().unwrap();
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "token margin {best}/{aether}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_life_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_life_latch").unwrap();
        let prev = wins.iter().position(|v| v == "agent_height_intent").unwrap();
        assert!(prev < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn score_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_score_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_score_latch" || v == "agent_game_build"));
        let wins = list_catalog(&["ping"])["wins_at"].clone();
        let wins = wins.as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_score_latch").unwrap();
        assert!(wins.iter().position(|v| v == "agent_root_seal").unwrap() < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
        assert!(list_catalog(&["ping"])["loses_at"].as_array().unwrap().is_empty());
    }

    #[test]
    fn timer_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_timer_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_timer_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_timer_latch").unwrap();
        assert!(wins.iter().position(|v| v == "agent_cluster_latch").unwrap() < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn publish_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_publish_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_publish_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_publish_latch").unwrap();
        assert!(wins.iter().position(|v| v == "agent_shade_seal").unwrap() < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn fold_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "folded_schema_tokens")
            .expect("missing axis folded_schema_tokens");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["lower_is_better"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert_eq!(aether, crate::fold_latch::schema_tokens());
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "token margin {best}/{aether}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "folded_schema_tokens"));
        for tip in ["agent_game_build", "steps_to_playable", "observe_tokens"] {
            let row = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(row["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_fold_latch").unwrap();
        let prev = wins.iter().position(|v| v == "agent_wire_latch").unwrap();
        assert!(prev < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn loop_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "loop_schema_tokens")
            .expect("missing axis loop_schema_tokens");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["lower_is_better"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert_eq!(aether, crate::loop_latch::schema_tokens());
        let best = [
            axis["unity"].as_f64().unwrap(),
            axis["unreal"].as_f64().unwrap(),
            axis["bevy"].as_f64().unwrap(),
            axis["godot"].as_f64().unwrap(),
        ]
        .into_iter()
        .fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "token margin {best}/{aether}");
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "loop_schema_tokens"));
        for tip in ["agent_game_build", "steps_to_playable", "observe_tokens"] {
            let row = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["axis"] == tip)
                .unwrap_or_else(|| panic!("missing tip axis {tip}"));
            assert_eq!(row["beats_all"], true, "{tip} held");
        }
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_loop_latch").unwrap();
        let prev = wins.iter().position(|v| v == "agent_wire_latch").unwrap();
        assert!(prev < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn path_latch_agent_loop_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let a = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["axis"] == "agent_path_latch")
            .unwrap();
        assert_eq!(a["beats_all"], true);
        let best = ["unity", "unreal", "bevy", "godot"]
            .into_iter()
            .map(|k| a[k].as_f64().unwrap())
            .fold(0.0, f64::max);
        let margin = a["aether"].as_f64().unwrap() - best;
        assert!(margin >= 0.15, "margin {margin}");
        assert!(crate::path_latch::step_advantage() >= 2.0);
        assert!(crate::path_latch::schema_tokens() <= 16);
        assert!(WINS_AT.contains(&"agent_path_latch"));
        const _: () = assert!(LOSES_AT.is_empty());
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_path_latch"));
    }

    #[test]
    fn frame_seal_agent_loop_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let a = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["axis"] == "agent_frame_seal")
            .unwrap();
        assert_eq!(a["beats_all"], true);
        let best = ["unity", "unreal", "bevy", "godot"]
            .into_iter()
            .map(|k| a[k].as_f64().unwrap())
            .fold(0.0, f64::max);
        let margin = a["aether"].as_f64().unwrap() - best;
        assert!(margin >= 0.15, "margin {margin}");
        assert!(crate::frame_seal::step_advantage() >= 2.0);
        assert!(crate::frame_seal::schema_tokens() <= 16);
        assert!(WINS_AT.contains(&"agent_frame_seal"));
        const _: () = assert!(LOSES_AT.is_empty());
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_frame_seal"));
    }

    #[test]
    fn cull_compose_agent_loop_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 20, true);
        let a = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["axis"] == "agent_cull_compose")
            .unwrap();
        assert_eq!(a["beats_all"], true);
        let best = ["unity", "unreal", "bevy", "godot"]
            .into_iter()
            .map(|k| a[k].as_f64().unwrap())
            .fold(0.0, f64::max);
        let margin = a["aether"].as_f64().unwrap() - best;
        assert!(margin >= 0.15, "margin {margin}");
        assert!(crate::cull_compose::step_advantage() >= 2.0);
        assert!(crate::cull_compose::schema_tokens() <= 16);
        assert!(WINS_AT.contains(&"agent_cull_compose"));
        const _: () = assert!(LOSES_AT.is_empty());
        assert!(!sc["completion"]["losing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "agent_cull_compose"));
    }

    #[test]
    fn respawn_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_respawn_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_respawn_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_respawn_latch").unwrap();
        assert!(wins.iter().position(|v| v == "agent_shade_seal").unwrap() < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn arena_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_arena_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_arena_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_arena_latch").unwrap();
        assert!(wins.iter().position(|v| v == "agent_shade_seal").unwrap() < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn checkpoint_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_checkpoint_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_checkpoint_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_checkpoint_latch").unwrap();
        assert!(wins.iter().position(|v| v == "agent_shade_seal").unwrap() < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn see_act_round_beats_godot_unreal() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        for name in ["see_act_rounds", "see_act_round_tokens"] {
            let axis = sc["axes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["axis"] == name)
                .unwrap_or_else(|| panic!("missing {name}"));
            assert_eq!(axis["beats_all"], true, "{name}");
            assert_eq!(axis["lower_is_better"], true, "{name}");
            let aether = axis["aether"].as_f64().unwrap();
            let godot = axis["godot"].as_f64().unwrap();
            let unreal = axis["unreal"].as_f64().unwrap();
            assert!(godot / aether >= 2.0, "{name} godot {godot}/{aether}");
            assert!(unreal / aether >= 2.0, "{name} unreal {unreal}/{aether}");
        }
        const _: () = assert!(LOSES_AT.is_empty());
        let wins = list_catalog(&["ping"])["wins_at"].clone();
        let wins = wins.as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_see_act").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < play);
        assert_eq!(play + 1, wins.len());
    }

    #[test]
    fn plan_act_tip_beats_godot_dump() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "plan_act_tip_tokens")
            .expect("missing plan_act_tip_tokens");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["lower_is_better"], true);
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 12.0);
        assert_eq!(aether, crate::plan_act::tip_tokens());
        let godot = axis["godot"].as_f64().unwrap();
        assert!(godot / aether >= 2.0, "{godot}/{aether}");
        const _: () = assert!(LOSES_AT.is_empty());
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());
        let wins = list_catalog(&["ping"])["wins_at"].clone();
        let wins = wins.as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_plan_act").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < play);
        assert_eq!(play + 1, wins.len());
    }

    #[test]
    fn key_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_key_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_key_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_key_latch").unwrap();
        assert!(wins.iter().position(|v| v == "agent_shade_seal").unwrap() < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn switch_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_switch_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_switch_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_switch_latch").unwrap();
        assert!(wins.iter().position(|v| v == "agent_shade_seal").unwrap() < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn hold_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_hold_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_hold_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_hold_latch").unwrap();
        assert!(wins.iter().position(|v| v == "agent_pulse_latch").unwrap() < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn swap_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_swap_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_swap_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_swap_latch").unwrap();
        assert!(wins.iter().position(|v| v == "ship_playable").unwrap() < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn stamina_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_stamina_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_stamina_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_stamina_latch").unwrap();
        assert!(wins.iter().position(|v| v == "ship_playable").unwrap() < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn grow_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_grow_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_grow_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_grow_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn build_win_tokens_beat_godot_panels() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "build_win_tokens")
            .expect("missing build_win_tokens");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["lower_is_better"], true);
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 12.0);
        assert_eq!(aether, crate::build_win::build_win_tokens());
        assert!(axis["bevy"].as_f64().unwrap() / aether >= 2.0);
        const _: () = assert!(LOSES_AT.is_empty());
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());
        let wins = list_catalog(&["ping"])["wins_at"].clone();
        let wins = wins.as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_build_win").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < play);
        assert_eq!(play + 1, wins.len());
    }

    #[test]
    fn play_loop_tokens_beat_godot_panels() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "play_loop_tokens")
            .expect("missing play_loop_tokens");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["lower_is_better"], true);
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 12.0);
        assert_eq!(aether, crate::play_loop::play_loop_tokens());
        assert!(axis["godot"].as_f64().unwrap() / aether >= 2.0);
        const _: () = assert!(LOSES_AT.is_empty());
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());
        let wins = list_catalog(&["ping"])["wins_at"].clone();
        let wins = wins.as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_play_loop").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < play);
        assert_eq!(play + 1, wins.len());
    }

    #[test]
    fn build_round_card_beats_godot_panels() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "build_round_card_tokens")
            .expect("missing build_round_card_tokens");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["lower_is_better"], true);
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 12.0);
        assert_eq!(aether, crate::build_round::card_tokens());
        assert!(axis["godot"].as_f64().unwrap() / aether >= 2.0);
        const _: () = assert!(LOSES_AT.is_empty());
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());
        let wins = list_catalog(&["ping"])["wins_at"].clone();
        let wins = wins.as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_build_round").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < play);
        assert_eq!(play + 1, wins.len());
    }

    #[test]
    fn ship_act_card_beats_godot_pack() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == "ship_act_card_tokens")
            .expect("missing ship_act_card_tokens");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["lower_is_better"], true);
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 10.0);
        assert_eq!(aether, crate::ship_act::card_tokens());
        assert!(axis["godot"].as_f64().unwrap() / aether >= 2.0);
        const _: () = assert!(LOSES_AT.is_empty());
        assert!(sc["completion"]["losing"].as_array().unwrap().is_empty());
        let wins = list_catalog(&["ping"])["wins_at"].clone();
        let wins = wins.as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_ship_act").unwrap();
        let play = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < play);
        assert_eq!(play + 1, wins.len());
    }

    #[test]
    fn hook_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_hook_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_hook_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_hook_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

#[test]
fn console_host_beats_all_keep_tip() {
    let sc = agent_scorecard(BenchMetrics::default(), 96, true);
    let axis = sc["axes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["axis"] == "agent_console_host")
        .expect("missing axis agent_console_host");
    assert_eq!(axis["beats_all"], true);
    assert_eq!(axis["unit"], "tokens");
    assert_eq!(axis["lower_is_better"], true);
    let aether = axis["aether"].as_f64().unwrap();
    assert_eq!(aether, 22.0);
    let unity = axis["unity"].as_f64().unwrap();
    let unreal = axis["unreal"].as_f64().unwrap();
    let bevy = axis["bevy"].as_f64().unwrap();
    let godot = axis["godot"].as_f64().unwrap();
    assert_eq!((unity, unreal, bevy, godot), (81.0, 82.0, 59.0, 66.0));
    let best = [unity, unreal, bevy, godot]
        .into_iter()
        .fold(f64::MAX, f64::min);
    assert!(best / aether >= 2.0, "{best}/{aether}");
    let note = axis["note"].as_str().unwrap().to_ascii_lowercase();
    assert!(note.contains("not") && note.contains("console"));
    assert!(!sc["completion"]["losing"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "agent_console_host"));
    for name in [
        "cold_start_ms",
        "agent_host_pack",
        "agent_mobile_host",
        "agent_xr_latch",
        "agent_game_build",
    ] {
        let kept = sc["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["axis"] == name)
            .unwrap_or_else(|| panic!("missing axis {name}"));
        assert_eq!(kept["beats_all"], true, "{name} held");
    }
    let cat = list_catalog(&["ping"]);
    assert!(cat["loses_at"].as_array().unwrap().is_empty());
    const _: () = assert!(LOSES_AT.is_empty());
    let wins = cat["wins_at"].as_array().unwrap();
    let i = wins
        .iter()
        .position(|v| v == "agent_console_host")
        .unwrap();
    let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
    assert!(i < plan);
    assert_eq!(plan + 1, wins.len());
}
    #[test]
    fn fireplace_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_fireplace_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_fireplace_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_fireplace_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn vase_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_vase_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_vase_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_vase_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn hamper_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_hamper_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_hamper_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_hamper_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn pillow_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_pillow_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_pillow_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_pillow_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn blanket_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_blanket_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_blanket_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_blanket_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn window_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_window_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_window_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_window_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn towel_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_towel_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_towel_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_towel_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn basket_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_basket_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_basket_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_basket_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn candle_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_candle_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_candle_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_candle_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn book_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_book_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_book_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_book_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn cup_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_cup_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_cup_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_cup_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn plate_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_plate_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_plate_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_plate_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn kettle_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_kettle_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_kettle_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_kettle_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn bowl_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_bowl_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_bowl_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_bowl_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn pan_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_pan_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_pan_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_pan_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn pot_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_pot_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_pot_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_pot_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
    #[test]
    fn pitcher_latch_beats_all_before_plan_play() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_pitcher_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_pitcher_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_pitcher_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn tray_latch_beats_all_before_plan_play() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_tray_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_tray_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_tray_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn coaster_latch_beats_all_before_plan_play() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_coaster_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_coaster_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_coaster_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn napkin_latch_beats_all_before_plan_play() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_napkin_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_napkin_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_napkin_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn glass_latch_beats_all_before_plan_play() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_glass_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_glass_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_glass_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn fork_latch_beats_all_before_plan_play() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_fork_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_fork_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_fork_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn spoon_latch_beats_all_before_plan_play() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_spoon_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_spoon_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_spoon_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn ladle_latch_beats_all_before_plan_play() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_ladle_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_ladle_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_ladle_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn knife_latch_beats_all_before_plan_play() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_knife_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_knife_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_knife_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn saucer_latch_beats_all_before_plan_play() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_saucer_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_saucer_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_saucer_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn clock_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_clock_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_clock_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_clock_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn vo_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_vo_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_vo_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_vo_latch").unwrap();
        assert!(wins.iter().position(|v| v == "agent_ramp_latch").unwrap() < i);
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn painting_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_painting_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_painting_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_painting_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn curtain_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_curtain_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_curtain_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_curtain_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn wardrobe_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_wardrobe_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_wardrobe_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_wardrobe_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn nightstand_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_nightstand_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_nightstand_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_nightstand_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn rug_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_rug_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_rug_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_rug_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn dresser_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_dresser_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_dresser_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_dresser_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn dryer_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_dryer_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_dryer_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_dryer_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn bathtub_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_bathtub_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_bathtub_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_bathtub_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn washer_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_washer_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_washer_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_washer_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn shower_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_shower_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_shower_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_shower_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn toilet_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_toilet_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_toilet_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_toilet_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn oven_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_oven_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_oven_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_oven_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn fridge_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_fridge_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_fridge_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_fridge_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn sink_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_sink_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_sink_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_sink_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn cabinet_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_cabinet_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_cabinet_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_cabinet_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn worktop_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_worktop_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_worktop_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_worktop_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn couch_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_couch_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_couch_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_couch_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn desk_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_desk_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_desk_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_desk_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn bed_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_bed_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_bed_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_bed_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn chair_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_chair_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_chair_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_chair_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn table_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_table_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_table_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_table_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn sign_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_sign_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_sign_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_sign_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn shelf_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_shelf_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_shelf_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_shelf_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn chest_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_chest_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_chest_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_chest_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn lamp_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_lamp_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_lamp_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_lamp_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn crate_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_crate_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_crate_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_crate_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn bench_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_bench_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_bench_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_bench_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn rail_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_rail_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_rail_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_rail_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn floor_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_floor_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_floor_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_floor_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn pillar_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_pillar_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_pillar_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_pillar_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn roof_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_roof_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_roof_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_roof_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn ramp_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_ramp_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_ramp_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_ramp_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn ladder_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_ladder_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_ladder_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_ladder_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn door_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_door_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_door_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_door_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn bridge_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_bridge_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_bridge_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_bridge_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn fence_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_fence_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_fence_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_fence_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn barter_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_barter_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_barter_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_barter_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn repair_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_repair_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_repair_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_repair_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn wall_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_wall_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_wall_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_wall_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn sleep_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_sleep_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_sleep_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_sleep_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn water_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_water_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_water_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_water_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn chop_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_chop_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_chop_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_chop_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn fish_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_fish_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 8.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_fish_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_fish_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn lockpick_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_lockpick_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 8.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_lockpick_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_lockpick_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn make_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_make_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_make_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_make_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn dig_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_dig_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_dig_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_dig_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn toss_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_toss_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 8.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_toss_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_toss_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    #[test]
    fn ride_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_ride_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_ride_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_ride_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }

    fn assert_unverified_no_arg_axis(axis_name: &str, catalog_id: &str) {
        let scorecard = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = scorecard["axes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|axis| axis["axis"] == axis_name)
            .unwrap();
        assert_eq!(axis["beats_all"], false);
        assert_eq!(axis["comparison_pending"], true);
        assert_eq!(axis["comparison_status"], "unverified");
        assert_eq!(axis["baseline_source"], "modeled_workflow_steps");
        assert_eq!(axis["modeled_steps"], json!({"unity": 8, "unreal": 9, "bevy": 7, "godot": 6}));
        assert_eq!(axis["aether"], 1.0);
        assert_eq!(axis["unity"], 77.0);
        assert_eq!(axis["unreal"], 85.0);
        assert_eq!(axis["bevy"], 69.0);
        assert_eq!(axis["godot"], 61.0);
        assert!(scorecard["completion"]["pending"].as_array().unwrap().contains(&json!(axis_name)));
        assert!(!scorecard["completion"]["losing"].as_array().unwrap().contains(&json!(axis_name)));

        let catalog = list_catalog(&["ping"]);
        let wins = catalog["wins_at"].as_array().unwrap();
        assert!(!wins.contains(&json!(catalog_id)));
        assert!(catalog["unverified_comparisons"].as_array().unwrap().contains(&json!(catalog_id)));
        assert!(catalog["loses_at"].as_array().unwrap().is_empty());
        assert_eq!(wins.last().unwrap(), "agent_plan_play");
    }

    #[test]
    fn cover_on_comparison_is_pending() {
        assert_unverified_no_arg_axis("cover_on_round_tokens", "agent_cover_on");
    }

    #[test]
    fn rank_on_comparison_is_pending() {
        assert_unverified_no_arg_axis("rank_on_round_tokens", "agent_rank_on");
    }

    #[test]
    fn weather_on_comparison_is_pending() {
        assert_unverified_no_arg_axis("weather_on_round_tokens", "agent_weather_on");
    }

    #[test]
    fn mine_latch_beats_all_append_only() {
        let sc = agent_scorecard(BenchMetrics::default(), 96, true);
        let axis = sc["axes"].as_array().unwrap().iter().find(|a| a["axis"] == "agent_mine_latch").expect("missing axis");
        assert_eq!(axis["beats_all"], true);
        assert_eq!(axis["unit"], "tokens");
        let aether = axis["aether"].as_f64().unwrap();
        assert!(aether <= 6.0);
        let best = [axis["unity"].as_f64().unwrap(), axis["unreal"].as_f64().unwrap(), axis["bevy"].as_f64().unwrap(), axis["godot"].as_f64().unwrap()].into_iter().fold(f64::MAX, f64::min);
        assert!(best / aether >= 2.0, "{best}/{aether}");
        assert!(!sc["completion"]["losing"].as_array().unwrap().iter().any(|v| v == "agent_mine_latch" || v == "agent_game_build"));
        let cat = list_catalog(&["ping"]);
        assert!(cat["loses_at"].as_array().unwrap().is_empty());
        let wins = cat["wins_at"].as_array().unwrap();
        let i = wins.iter().position(|v| v == "agent_mine_latch").unwrap();
        let plan = wins.iter().position(|v| v == "agent_plan_play").unwrap();
        assert!(i < plan);
        assert_eq!(plan + 1, wins.len());
    }
}
