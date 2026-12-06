# Agent tool inventory

Scope: every tool name an agent can call through the Aether agent surface, taken before any removal. Classes are assigned by reading the handler code, not the name or description. Machine-readable list: `tool_inventory.json` (fields: tool, class, module, handler, note, surface; `removed_in_this_change` marks tools deleted from `crates/aether-agent`).

## How the surface was enumerated

- `aether-agent`: the `ToolRuntime::dispatch` match in `crates/aether-agent/src/dispatch.rs` (lines 1219-5254) has 499 arms carrying 501 names (two arms are aliases). 498 distinct names are listed in the `NATIVE_DONE` array in `lib.rs`; the other three (`spark_path`, `verse_latch`, `verse_seal`) are dispatchable in process but are not in `NATIVE_DONE`, so the MCP schema list does not expose them. `NATIVE_DONE` has one duplicated entry.
- `aether-host`: `McpDispatcher::build()` in `crates/aether-host/src/mcp_schemas.rs` registers 163 names explicitly, then appends every `NATIVE_DONE` name with an empty open schema. 29 of the 163 are also agent tools (11 are handled by the host itself, 18 forwarded to `ToolRuntime`). That leaves 134 host-only tools.
- Total distinct names: 501 + 134 = 635.
- The 134 host-only tools were classified by a separate read of `crates/aether-host/src/app.rs` and the modules it calls; the 501 agent tools were classified from `dispatch.rs` plus the module each arm calls. Method for the agent tools: an arm that (directly or through its helper methods) reads or writes none of the runtime state (world, assets, undo, physics, nav, scripts, jobs, blackboard, joints, net) and only validates arguments and returns a hash/echo was classed `stub`; competitor-comparison tools were classed `scorecard`; the rest were read or sampled and classed `real` or `partial`. About 90 of the `partial` and `real` agent tools were classified from the shared pattern of their module (same template), not from an individual line-by-line read; spot checks covered the household-object latches, the `*_connect` bridges, and the ticked gameplay latches.
- `unknown`: 0. Where unsure, the tool was classed `partial` and kept.

## Totals

| Class | All | aether-agent | aether-host |
|---|---|---|---|
| real | 218 | 125 | 93 |
| partial | 177 | 137 | 40 |
| stub | 238 | 237 | 1 |
| scorecard | 2 | 2 | 0 |
| unknown | 0 | 0 | 0 |
| total | 635 | 501 | 134 |

After the removal in this change, 239 aether-agent tools (237 stub, 2 scorecard) no longer exist, leaving 396 distinct names. Of those, 393 are exposed through the MCP schema list (`spark_path`, `verse_latch` and `verse_seal` are dispatchable in process but not in `NATIVE_DONE`). The host tests that asserted at least 550 tools now assert at least 390 (393 are exposed).

## Added later: quest, flag and Director tools (12, aether-host, real)

Handled by `crates/aether-host/src/quest_tools.rs` over `aether_core::quest_world`. They act on the session's own quest world and a simulated query world (listed players on flat ground among box occluders). They do not read scene entities, and their state is not covered by `unified_undo`, `world_hash` or project files; `quest_save`/`quest_restore` persist it. Behaviour tests: `crates/aether-host/tests/quest_tools_tests.rs`.

| Tool | What it does |
|---|---|
| `quest_load` | loads quest packs and Director tuning (inline or project-relative files) into the session quest world, validated together |
| `quest_reload` | re-reads watched definition files; takes a change only when all of it is valid |
| `quest_inspect` | quest instances, objective progress, players, definition of one quest |
| `quest_advance` | applies gameplay events to a simulated world and advances quests and Director; not scene entities |
| `quest_control` | start/complete objective/skip step/fail/reset on a quest instance |
| `world_flags` | typed flags and counters: read, write, replication delta |
| `director_inspect` | Director groups, tension, events, tracked agents |
| `director_control` | request an encounter, set tier, difficulty or tension |
| `quest_save` | writes flags, quests and Director state to a .questsave file inside the project folder |
| `quest_restore` | restores a quest_save file (project-relative) into the loaded definitions |
| `quest_snapshot` | whole live quest world, with definitions and edit schema on request |
| `quest_edit` | one live edit to flags, quests, Director or definitions; optional save of definitions to files |

The totals above this section were taken before these twelve were added; with them the distinct exposed names go from 393 to 405.

## Real tools by area

Area is assigned from the tool name; a tool appears once. `real` means the result depends on engine state, not that the feature is complete.

### scene / gameplay / state (86)

`arena_latch`, `attach_patrol`, `attach_script`, `bb_get`, `bb_list`, `bb_set`, `burst_spawn`, `clear`, `collect_latch`, `compose`, `despawn`, `editor_apply`, `editor_enable`, `editor_export`, `editor_material`, `editor_pick`, `editor_rotate`, `editor_scale`, `editor_select`, `editor_translate`, `fill_room_layout`, `fish_latch`, `frame_camera_on_actor`, `gltf_latch`, `gltf_seal`, `grow_latch`, `hold_latch`, `hook_latch`, `inject_key`, `inject_look`, `key_latch`, `life_latch`, `list_scripts`, `load_scene`, `load_world`, `lockpick_latch`, `lockstep_tick`, `narrative_choose`, `narrative_get_state`, `narrative_load_story`, `native_input_profile`, `native_narrative`, `native_quest`, `native_script`, `native_sequencer`, `native_terrain_foliage`, `net_interp_push`, `net_interp_sample`, `net_predict`, `net_sync`, `patrol_route`, `place_on_ground`, `possess`, `publish_replica`, `respawn_latch`, `ride_latch`, `root_seal`, `run_plan`, `save_world`, `schedule_job`, `script_batch`, `script_edit`, `script_list`, `script_load`, `script_run`, `set_control_mode`, `set_material`, `set_transform`, `sim_pause`, `sim_resume`, `sim_step`, `sleep_latch`, `snap_against_wall`, `spawn`, `stamina_latch`, `swap_latch`, `switch_latch`, `timer_latch`, `toss_latch`, `undo`, `undo_checkpoint`, `undo_status`, `unified_redo`, `unified_undo`, `verse_latch`, `verse_seal`

### assets / build-export (33)

`bind_prefab`, `convert_unity_pack`, `convert_unreal_export`, `gen_op`, `import_asset`, `import_paid_pack`, `list_imported`, `load_aether_scene`, `load_gltf`, `native_ai_accounts`, `native_ai_agent_chat`, `native_ai_chat_session`, `native_ai_generate_asset`, `native_ai_orchestrate_asset`, `native_ai_poll_asset`, `native_asset_meta`, `native_cook_and_package`, `native_crash_test`, `native_import_asset`, `native_import_pack`, `native_license`, `native_load_aether`, `native_load_project`, `native_load_template`, `native_plugins_reload`, `native_port_game`, `native_port_project`, `native_save_aether`, `native_save_project`, `native_save_slot`, `native_set_platform_target`, `pack_latch`, `save_aether_scene`

### render (32)

`capture_diagnostic`, `compile_material_graph`, `native_capture_png`, `native_fly_camera`, `native_framegen_benchmark`, `native_generate_lod`, `native_gizmo`, `native_gizmo_drag`, `native_gpu_particles`, `native_greybox`, `native_hot_reload`, `native_import_ptex`, `native_load_sponza`, `native_material_graph`, `native_pack_atlas`, `native_profile_gpu`, `native_render_config`, `native_render_frame`, `native_set_atmosphere`, `native_set_cinematic_post`, `native_set_gizmo`, `native_set_graphics_preset`, `native_set_point_lights`, `native_set_render_scale`, `native_set_spot_lights`, `native_set_weather`, `native_ultra_render_config`, `native_visbuffer_config`, `native_vr_render_stereo`, `set_camera`, `set_mood`, `set_quality`

### physics (17)

`build_navmesh`, `enable_physics`, `flow_build`, `flow_follow`, `impulse`, `joint_break`, `joint_latch`, `joint_limit`, `native_nav_bake`, `native_navmesh_carve`, `native_physics_step`, `native_raycast`, `navmesh_path`, `path_follow`, `pathfind`, `rebuild_nav`, `sim_stats`

### animation (12)

`clip_blend`, `clip_graph_define`, `clip_graph_go`, `clip_play`, `clip_recipe`, `define_clip_graph`, `native_anim_editor`, `native_motion_matching`, `play_anim`, `play_gltf_clip`, `skeleton_bind`, `upload_skinning_frame`

### audio (10)

`native_audio_device`, `native_audio_import`, `native_audio_load`, `native_audio_mix`, `native_audio_play`, `native_audio_stop`, `native_import_audio`, `native_locale`, `native_play_audio`, `native_vo_generate`

### testing / verification (16)

`audit_overlaps`, `begin_tx`, `check_goal`, `command_log`, `commit`, `hot_reload_status`, `keep_walkable_clearance`, `ping`, `playtest_critic`, `probe`, `replay_commands`, `rollback`, `seal`, `stability_soak`, `world_hash`, `world_memory`

### perception (12)

`budget_observe`, `inspect_entity`, `native_asset_registry`, `native_engine_introspect`, `native_graphics_capabilities`, `native_meshlet_streaming_stats`, `native_pick_object`, `native_plugins_list`, `native_render_status`, `native_scene_graph`, `observe`, `query`

## Partial tools and what is missing

| Tool | Surface | Missing |
|---|---|---|
| `list_catalog` | agent | lists tools/scenes/prefabs (the competitor claim keys were removed) |
| `ecs_catalog` | agent | static catalog of skills/packs; not ECS introspection |
| `ecs_compose` | agent | runs canned skill step lists via real tools |
| `list_scenes` | agent | names of embedded scenes |
| `quest_latch` | agent | wraps a real `aether_core::narrative::QuestGraph` (add_quest, advance, add_edge, deterministic hash), but the graph lives in the dispatcher and is not attached to the scene. Initially misclassified as stub; restored. The dispatch arm exposes only `seal` (id, objectives, state) |
| `benchmark` | agent | real timings of in-process calls (the scorecard key was removed) |
| `optimize` | agent | sets quality tier from fps only; no cull/draw counts |
| `joint_seal` | agent | hash of joint+world state |
| `graph_latch` | agent | hash of joint graph state |
| `plan` | agent | keyword template step list from goal text |
| `plan_play` | agent | keyword template then possess/sim; win depends on template |
| `build_win` | agent | keyword template compose+drive; receipt only |
| `lane_win` | agent | play_loop wrapper; receipt only |
| `set_weave` | agent | stores weave config values only |
| `weave_stats` | agent | echoes config plus constant latency/fps |
| `set_bus_gain` | agent | stores gain value only |
| `cluster_latch` | agent | hashes triangle counts; no clustering |
| `spark_path` | agent | boot template plus package stub; margin vs constant; dispatchable but not listed in NATIVE_DONE |
| `pack_seal` | agent | hash of imported pack state |
| `gen_seal` | agent | hash of generated state |
| `saucer_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `knife_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `ladle_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `spoon_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `fork_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `glass_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `napkin_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `coaster_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `tray_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `pitcher_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `pot_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `pan_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `bowl_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `kettle_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `plate_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `cup_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `book_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `candle_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `basket_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `towel_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `window_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `blanket_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `pillow_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `hamper_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `vase_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `fireplace_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `clock_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `painting_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `curtain_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `wardrobe_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `nightstand_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `rug_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `dresser_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `dryer_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `bathtub_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `washer_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `shower_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `toilet_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `oven_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `fridge_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `sink_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `cabinet_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `worktop_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `couch_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `desk_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `bed_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `chair_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `table_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `sign_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `shelf_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `chest_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `lamp_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `crate_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `bench_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `rail_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `floor_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `pillar_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `roof_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `ramp_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `ladder_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `door_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `bridge_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `fence_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `barter_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `repair_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `wall_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `water_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `chop_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `make_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `dig_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `mine_latch` | agent | spawns fixed-offset marker entities and sets a blackboard flag; no prefab/mesh |
| `play_loop` | agent | template compose + sim + check |
| `build_round` | agent | template compose + sim + observe card |
| `ship_act` | agent | ship_playable wrapper |
| `plan_act` | agent | plan template then first step |
| `see_act` | agent | observe then template act |
| `checkpoint_latch` | agent | one-shot world edit from fixed recipe; headline claim larger than effect |
| `loop_latch` | agent | one-shot world edit from fixed recipe; headline claim larger than effect |
| `fold_schema` | agent | template boot steps; returns literal playable:true |
| `publish_latch` | agent | one-shot world edit from fixed recipe; headline claim larger than effect |
| `score_latch` | agent | one-shot world edit from fixed recipe; headline claim larger than effect |
| `reach_latch` | agent | one-shot world edit from fixed recipe; headline claim larger than effect |
| `obj_connect` | agent | exports world to glTF-like bytes+hash; external DCC not invoked |
| `obj_export` | agent | exports world to glTF-like bytes+hash; external DCC not invoked |
| `usd_connect` | agent | exports world to glTF-like bytes+hash; external DCC not invoked |
| `usd_export` | agent | exports world to glTF-like bytes+hash; external DCC not invoked |
| `fbx_connect` | agent | exports world to glTF-like bytes+hash; external DCC not invoked |
| `fbx_export` | agent | exports world to glTF-like bytes+hash; external DCC not invoked |
| `houdini_connect` | agent | exports world to glTF-like bytes+hash; external DCC not invoked |
| `houdini_export` | agent | exports world to glTF-like bytes+hash; external DCC not invoked |
| `substance_connect` | agent | exports world to glTF-like bytes+hash; external DCC not invoked |
| `substance_export` | agent | exports world to glTF-like bytes+hash; external DCC not invoked |
| `zbrush_connect` | agent | exports world to glTF-like bytes+hash; external DCC not invoked |
| `zbrush_export` | agent | exports world to glTF-like bytes+hash; external DCC not invoked |
| `blender_connect` | agent | exports world to glTF-like bytes+hash; does not run Blender |
| `blender_export` | agent | exports world to glTF-like bytes+hash |
| `maya_connect` | agent | exports world to glTF-like bytes+hash; does not run Maya |
| `maya_export` | agent | exports world to glTF-like bytes+hash |
| `host_connect` | agent | pure envelope translator for Claude/OpenAI/MCP tool calls; no engine state |
| `bounce_bake` | agent | hashes probe list; no GI computed |
| `height_stamp` | agent | writes heightfield samples in memory, not terrain |
| `sound_op` | agent | stores sound cue records; no audio output |
| `sound_seal` | agent | hash of stored cues |
| `hud_op` | agent | stores HUD widget records; no UI render |
| `hud_seal` | agent | hash of stored widgets |
| `pose_seal` | agent | hash of pose state |
| `boot_playable` | agent | keyword template scene boot; returned literal playable:true; host overrides it |
| `ship_playable` | agent | template boot+publish; claims playable |
| `repair_from_error` | agent | matches error text to canned recipes |
| `prompt_seal` | agent | keyword template steps then seal; not generation |
| `skill_graph` | agent | graph built from keyword template; index is a formula |
| `skill_latch` | agent | runs template skill graph; output carries competitor constant and playable:true |
| `scene_port` | agent | text-level structure map |
| `blueprint_latch` | agent | text-level structure map |
| `gdscript_map` | agent | text-level structure map |
| `bevy_schedule_bridge` | agent | text-level structure map |
| `game_port` | agent | maps foreign scene text to tool steps; text-level only |
| `native_list_tools` | host | hardcoded name list, not from registry; count real |
| `native_list_providers` | host | static catalog; availability is cargo feature flags, not detection |
| `native_spawn_particles` | host | real GPU particles but fixed fire-embers emitter only |
| `native_solve_ik_and_motion` | host | pure math on args; no entity or skeleton touched |
| `native_blueprint_graph` | host | real graph exec; actions returned, never applied to world |
| `native_water_system` | host | samples own ocean model; not rendered or tied to scene |
| `native_pcg_graph` | host | 3 preset graphs only; spawns cube entities |
| `native_world_partition` | host | bookkeeping; bake_hlod uses hardcoded grid not scene mesh |
| `native_substrate_material` | host | only set_viewmode hits renderer; presets bind to nothing |
| `native_niagara_vfx` | host | preset to GPU particles real; fluid solver never rendered |
| `native_chaos_destruction` | host | real standalone sims; spawn_shards adds cubes only |
| `native_metahuman_creator` | host | DNA struct; spawn_into_scene makes a scaled cube |
| `native_hair_groom` | host | strand sim on own state; pack_gpu only counts bytes |
| `native_control_rig` | host | standalone rig IK; not bound to scene skeleton |
| `native_cinematics_mrq` | host | MRQ renders procedural sphere/ground, not engine scene |
| `native_metasounds_dsp` | host | offline render returns peak/rms only; not played |
| `native_gameplay_systems` | host | GAS/StateTree/crowd sims standalone; no entities |
| `native_etas_network` | host | protocol logic in memory; no sockets or entities |
| `native_starter_vault` | host | spawned meshes all primitive:cube with scale |
| `native_platform_export` | host | preflight and stages scripts/manifest; no real build |
| `native_character_ai` | host | demo sim with hardcoded obstacle and target; no scene actors |
| `native_physics_advanced` | host | standalone joints/vehicle/fracture demo; not scene bodies |
| `native_audio_acoustics` | host | DSP self-test on synthesized 440Hz tone; no scene audio |
| `native_netcode_sim` | host | local loopback; fake server ack offset; no network |
| `native_ui_hud` | host | layout quads returned in JSON; never drawn in frame |
| `native_live_profiler` | host | last GPU ms real; meshlet_count and vram floor are formulas |
| `native_agent_build_game` | host | keyword switch to 4 canned biomes; real scene changes |
| `native_shooter_step` | host | real ballistics/squad sim on own state; not scene entities |
| `native_fire_weapon` | host | spawns projectiles in shooter sim only |
| `native_survival_step` | host | vitals/wildlife sim on own state; not scene entities |
| `native_survival_build` | host | building pieces in survival sim; not scene entities |
| `native_human_ai_step` | host | hardcoded shelter/cover/campfire positions; sim only |
| `native_generate_pbr_building` | host | builds meshes; uploads to renderer only if upload_gpu |
| `native_spawn_photoreal_item` | host | synthesizes textures, returns byte sizes; spawns nothing |
| `native_vr_configure` | host | real config; OpenXR falls back to mock session |
| `native_vr_step` | host | VR pose/gaze math on supplied inputs; no headset |
| `native_export_standalone` | host | encrypt flag only sets header byte; no encryption |
| `native_vtex_config` | host | configures real VT but cooks solid-color demo UDIM tiles |
| `native_vtex_bind_udim` | host | records tile id in a set; binds no texture |
| `native_behavior_tree` | host | ticks tree supplied in args; no world binding |

## Stub and scorecard tools (removed from aether-agent in this change)

Stub (237): `capture_frame`, `sound`, `play_at`, `query_latch`, `drive_latch`, `prefab_seal`, `stairwell_latch`, `vehicleclear_latch`, `rooftop_latch`, `basement_latch`, `attic_latch`, `courtyard_latch`, `alley_latch`, `exfil_latch`, `console_host`, `vo_latch`, `cull_compose`, `frame_seal`, `path_latch`, `jetway_latch`, `hangar_latch`, `narrowhall_latch`, `quickpeek_latch`, `crossdeck_latch`, `highlow_latch`, `cornerclear_latch`, `serpentine_latch`, `bounding_latch`, `squeeze_latch`, `centerfed_latch`, `dynamic_latch`, `pie_latch`, `fatalfunnel_latch`, `strongwall_latch`, `deliberate_latch`, `roomdominate_latch`, `threshold_latch`, `mirror_latch`, `limitedpen_latch`, `buttonhook_latch`, `crisscross_latch`, `hallclear_latch`, `doorwedge_latch`, `slice_latch`, `stackup_latch`, `flare_latch`, `emp_latch`, `overwatchfire_latch`, `breachhold_latch`, `stun_latch`, `coverfire_latch`, `breachseal_latch`, `cloak_latch`, `medevac_latch`, `flashbang_latch`, `rappel_latch`, `smoke_latch`, `suppress_latch`, `decoy_latch`, `breachcharge_latch`, `intercept_latch`, `hackdoor_latch`, `evac_latch`, `drone_latch`, `signal_latch`, `lockdown_latch`, `recon_latch`, `interrogate_latch`, `escort_latch`, `fortify_latch`, `holdout_latch`, `trap_latch`, `ambush_latch`, `resupply_latch`, `rally_latch`, `extract_latch`, `clear_latch`, `overwatch_latch`, `flank_latch`, `takedown_latch`, `cook_latch`, `breach_latch`, `snipe_latch`, `shield_latch`, `plant_latch`, `spot_latch`, `burst_latch`, `dive_latch`, `jam_latch`, `recover_latch`, `quickswap_latch`, `cover_fire_latch`, `steady_latch`, `flinch_latch`, `strafe_latch`, `vault_up_latch`, `stance_latch`, `peek_latch`, `bait_latch`, `prone_latch`, `holster_latch`, `ragdoll_latch`, `rope_latch`, `blind_latch`, `finisher_latch`, `charge_latch`, `pin_latch`, `foot_latch`, `distract_latch`, `whistle_latch`, `counter_latch`, `scope_latch`, `kick_latch`, `breath_latch`, `mantle_latch`, `dual_latch`, `push_latch`, `flash_latch`, `carry_latch`, `wallrun_latch`, `zip_latch`, `roll_latch`, `brace_latch`, `hack_latch`, `lean_latch`, `slide_latch`, `scan_latch`, `pierce_latch`, `crouch_latch`, `grapple_latch`, `interact_latch`, `throw_latch`, `melee_latch`, `vault_latch`, `sprint_latch`, `mark_latch`, `heal_latch`, `reload_latch`, `lock_latch`, `aim_latch`, `dash_latch`, `glide_latch`, `trophy_latch`, `spectate_latch`, `parry_latch`, `climb_latch`, `swim_latch`, `codex_latch`, `pet_latch`, `bounty_latch`, `stealth_latch`, `travel_latch`, `shop_latch`, `mount_latch`, `camp_latch`, `slot_latch`, `toast_latch`, `rank_latch`, `dock_latch`, `load_latch`, `farm_latch`, `gate_latch`, `wave_latch`, `boost_latch`, `stash_latch`, `combo_latch`, `radar_latch`, `trail_latch`, `hint_latch`, `photo_latch`, `ping_latch`, `party_latch`, `map_latch`, `emote_latch`, `build_latch`, `dialog_latch`, `crowd_latch`, `match_latch`, `perk_latch`, `replay_latch`, `cover_latch`, `weather_latch`, `trade_latch`, `craft_latch`, `ai_latch`, `loot_latch`, `zone_latch`, `cut_latch`, `inv_latch`, `cam_latch`, `input_latch`, `save_latch`, `market_latch`, `ecs_pack`, `hud_bind`, `mat_latch`, `line_latch`, `job_latch`, `xr_latch`, `mobile_host`, `ship_artifact`, `content_weave`, `assist_apply`, `slice_gate`, `studio_latch`, `genre_pack`, `assist_latch`, `fracture_latch`, `host_pack`, `locale_latch`, `pose_latch_plus`, `music_latch`, `foliage_latch`, `morph_latch`, `ship_latch`, `vfx_latch`, `soft_intent`, `wheel_latch`, `bus_latch`, `trace_digest`, `shader_intent`, `ik_intent`, `beat_track`, `post_latch`, `cue_seal`, `volume_intent`, `shade_seal`, `cover_on`, `rank_on`, `weather_on`, `listener_latch`, `cook_seal`, `ability_seal`, `host_seal`, `wire_latch`, `knee_seal`, `pulse_latch`

Scorecard (2): `scorecard` (competitor axes from constants in `catalog.rs`), `ease_measure` (literature baselines for Unity/Unreal/Bevy/Godot in `ease.rs`).

One host-level stub remains because it is outside the removal scope: `native_insights_profiler` (`capture_frame` calls `record_synthetic_frame`; the profile is generated, not measured).

## Editor commands (`ed_*`, added after the first inventory)

60 host tools, not counted in the totals above. Each is generated from the command registry, so a command cannot exist without a tool and a schema. All 48 scene, selection and history commands come from `crates/aether-editor`; 12 file and content commands come from `crates/aether-host/src/editor_commands.rs`. All act on the same document and undo history as Aether Studio.

Tests: `crates/aether-host/tests/editor_tools.rs` (every command is a tool with matching required arguments; a level built, rendered, saved and reopened through the tools), `crates/aether-editor/tests/editor.rs` (undo/redo of every edit command), `crates/aether-host/tests/editor_content.rs` (import, reimport, placement).

`ed_spawn`, `ed_delete`, `ed_duplicate`, `ed_copy`, `ed_cut`, `ed_paste`, `ed_group`, `ed_ungroup`, `ed_set_parent`, `ed_rename`, `ed_set_visible`, `ed_set`, `ed_add_component`, `ed_remove_component`, `ed_translate`, `ed_rotate`, `ed_scale`, `ed_align_to_grid`, `ed_arrange_grid`, `ed_scatter`, `ed_material_create`, `ed_material_assign`, `ed_material_set`, `ed_material_delete`, `ed_prefab_create`, `ed_prefab_spawn`, `ed_prefab_revert`, `ed_prefab_apply`, `ed_weather_set`, `ed_camera_from_view`, `ed_camera_activate`, `ed_select`, `ed_select_all`, `ed_select_none`, `ed_select_children`, `ed_pick`, `ed_select_box`, `ed_snap_set`, `ed_view_set`, `ed_view_focus`, `ed_view_from_camera`, `ed_undo`, `ed_redo`, `ed_history`, `ed_get`, `ed_find`, `ed_scene_info`, `ed_batch`, `ed_scene_new`, `ed_scene_open`, `ed_scene_save`, `ed_project_open`, `ed_asset_import`, `ed_asset_search`, `ed_asset_reimport`, `ed_asset_place`, `ed_asset_texture`, `ed_asset_environment`, `ed_game_export`, `ed_commands`

Paths given to `ed_scene_open`, `ed_scene_save`, `ed_project_open`, `ed_asset_import` (`source`) and `ed_game_export` must be relative to the project root; absolute paths, drive letters and `..` are refused. The Studio window is not limited this way. The older `native_*` file tools still accept any path.

### One undo history

Use `ed_undo`, `ed_redo` and `ed_history`. Deprecated: `unified_undo` and `unified_redo` (and `HostCore::undo`/`redo`, which call them). They undo only `begin_tx`/`commit` transactions and are kept because only they restore a transaction's lights, sky and mesh state. What they change in the scene is recorded in the editor history, so `ed_undo` reverses it. `undo` restores runtime world checkpoints and does not touch the editor history.

Not exposed: play-in-editor (it stays behind Studio's play boundary until the one-world runtime lands), and the older `native_*` scene tools still use their own transaction history.

## What an agent cannot do today

- Take a screenshot and receive it. `native_capture_png` renders offscreen on the GPU and returns size, sha256 and quality metrics, plus a file path if `path` is passed; the MCP result carries no image bytes. Raw bytes come only from the HTTP route `/frame.png` or files written by `capture_diagnostic`. The agent-crate tool `capture_frame` returned `ok:false` with no image (removed).
- Read depth or object IDs per pixel. `capture_diagnostic` mode `depth` writes an 8-bit visualised PNG, not float depth. There is no object-ID buffer export; `native_pick_object` reads one pixel at a time.
- Query what is on screen. There is no visible-entity list, frustum query or screen-space bounds query. Status reports meshlet cull counts only.
- Run a scripted playtest with assertions. `playtest_critic` checks navmesh/physics/character-controller reachability and returns pass/fail; there is no input-script replay with arbitrary assertions, and `check_goal` evaluates only blackboard flags set by the latches.
- Generate a game from a goal. `plan`, `boot_playable`, `ship_playable`, `prompt_seal`, `skill_graph`, `skill_latch`, `native_agent_build_game` map goal keywords to fixed step lists or four canned scenes; there is no generation.
- Author real art or audio. No tool produces meshes, textures or sound from a description; `native_generate_pbr_building` and `native_vtex_config` produce procedural or solid-colour data; `sound_op`/`hud_op` store records with no output.
- Hear or see results of audio and UI tools: audio cues in the agent crate are records only; `native_ui_hud` returns layout quads that are never drawn.
- Invoke external DCC tools: the `*_connect`/`*_export` tools write glTF-like bytes and a hash; none launches Blender, Maya, Houdini, Substance or ZBrush.
- Measure against other engines: no tool measures Unity, Unreal, Bevy or Godot; every competitor number in the source was typed in.
- Build and export a shippable binary through the agent crate: `native_platform_export` stages scripts and a manifest; `native_export_standalone` with `encrypt` only writes a header byte.
- Simulate shooter, survival, AI, GAS and similar systems on actual scene entities: those host tools run on their own internal state.

## Generated inventory (current)

`tool_inventory.json` is now generated by `crates/aether-host/tests/tool_inventory.rs` from the registered tool surface (`tools/list`), not edited by hand. Regenerate with `AETHER_WRITE_INVENTORY=1 cargo test -p aether-host --test tool_inventory -- --test-threads=1`. The test fails when the file differs from the code.

- The set of tools, the handler arm (without a line number, so unrelated edits to `app.rs` do not change the file) comes from code. `class`, `module` and `note` of a tool come from the audit above; the six agent pipeline tools (`asset_inspect`, `asset_validate`, `asset_fix`, `asset_plan`, `asset_gameready`, `asset_cook`) are generated as `real`.
- A tool the audit never read has class `unaudited`. The test fails if an `unaudited` or `stub` tool is a pipeline tool (name has asset, cook, import, pack, ship, vault, pak, generate, convert, bake, lod, greybox, export).
- A tool the audit listed that is no longer registered has class `removed`. The 237 stubs removed earlier, including `cook_latch`, `build_latch`, `ship_latch`, `vault_latch`, `cook_seal` and `ship_artifact`, are in that class; a test fails if any of them is registered again.
- Still `stub` and not pipeline tools: `capture_frame` (returns ok:false, no image) and `native_insights_profiler` (synthetic frames).
