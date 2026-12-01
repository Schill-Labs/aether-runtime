# Agent tool parity — TS → Rust

Source of truth for schemas: `public/agent/tools.json` (`aether.agent.v1`).  
Native dispatch: `crates/aether-agent` → `ToolRuntime::call`.  
Track A (browser) still ships the full surface; Track B implements the agent-loop minimum first.

Status legend: **done** = native handler · **stub** = accepted but incomplete · **missing** = Track A only.

| Tool | Rust | Notes |
|------|------|-------|
| ping | done | identity + entity count |
| observe | done | digest (schema-min + world_hash) + delta + compact + full |
| spawn | done | prefab kinds; no mesh/spin yet |
| set_transform | done | |
| despawn | done | id or tag; frees physics/path/flow |
| clear | done | ai vs all props; clears instances + SoA + followers |
| world_hash | done | Compact FNV-1a name-sorted + SoA centi pack (TS WorldHash parity) |
| undo_checkpoint | done | Pooled WorldSnap stack (incl. camera/quality/accent) |
| undo | done | |
| undo_status | done | |
| sim_pause | done | clock flag |
| sim_resume | done | |
| sim_step | done | clock + SoA physics + path/flow tick |
| bb_set / bb_get / bb_list | done | in-process map |
| list_catalog | done | wins_at/loses_at + scenes/prefabs/materials/clips/moods/tools + `ecs` summary |
| ecs_catalog | done | SoA schemas + skills + packs; wins_at (not Bevy parity) |
| ecs_compose | done | Apply skill/pack with `$last` bind; measured via bench:ecs-compose |
| list_scenes | done | embedded demos + arena/vault |
| load_scene | done | SceneDoc apply + camera; no mesh/auto-nav yet |
| scorecard | done | Scorecard.ts axes; browser_zero_install=false on native |
| benchmark | done | observe/ping call latency; fill = entity registry (no GPU field) |
| plan | done | Offline regex compile (`planGoal` port); not an LLM |
| compose | done | Offline intent parser; deterministic RNG; no Three mesh |
| burst_spawn | done | Lean `InstanceSoa` fill (bases+matrices+colors) + `instances` counter; drawCalls=0 |
| set_mood | done | dusk/neon/storm/ember/crystal |
| set_camera | done | fly camera state on World |
| set_quality | done | ultra/high/balanced/fast/auto |
| optimize | done | fps→tier; no anim cull / draw counts on native |
| save_world | done | in-memory WorldSnap (+ camera); no localStorage |
| load_world | done | restores last `save_world`; `{loaded:false}` if none |
| inject_key | done | holds KeyboardEvent.code set for playtest |
| inject_look | done | accumulates dx/dy; updates World.camera yaw/pitch |
| capture_frame | stub | no GPU/canvas — `{ok:false}` + note; prefer observe/world_hash |
| editor_enable | done | sticky-selection flag; clears selection when off |
| editor_select | done | selection + auto-enable; returns `world_hash` (closed-loop) |
| editor_pick | done | camera-view NDC nearest (no GPU raycast) |
| editor_translate | done | delta xyz on selected; returns `world_hash` |
| editor_rotate | done | dyaw on selected; dpitch/droll schema-accepted no-op (Entity yaw only); returns `world_hash` |
| editor_scale | done | multiply scale; clamp 0.05–16; returns `world_hash` |
| editor_material | done | material on sticky selection; feeds hash + export |
| editor_apply | done | **invention** — one-shot select/xform/material + `world_hash` (+ optional export) |
| editor_export | done | SceneDoc JSON with materials; animate still Track A only |
| run_plan | done | explicit `steps`, or `plan(goal)` then execute |
| pack_seal | done | **invention** PackLatch++ — multi-engine batch latch+bind + pack/world_hash |
| prefab_seal | done | **invention** PrefabSeal — instance bind+hash (NOT Unity Prefab panels; extends pack_seal) |
| gen_op / gen_seal | done | **invention** generator opcodes (mesh/material/sfx/vfx/hud) + seal |
| listener_latch | done | **invention** ListenerLatch — 3D listener/attenuation seal (not AudioSource panels) |
| cook_seal | done | **invention** CookSeal — asset cook/addressable digest (not Addressables/IoStore) |
| soft_intent | done | **invention** SoftIntent — agent soft-body/cloth recipe+hash (not Chaos cloth) |
| ik_intent | done | **invention** IkIntent — agent IK bone goal+seal (not Control Rig) |
| ability_seal | done | **invention** AbilitySeal — GAS-class grant+hash (not GameplayAbilities panels) |
| beat_track | done | **invention** BeatTrack — agent bpm+beats seal (not Timeline/Sequencer panels) |
| volume_intent | done | **invention** VolumeIntent — agent volume/fog field+seal (not Niagara fog) |
| host_seal | done | **invention** HostSeal — headless ToolRuntime host digest (not UE dedicated) |
| sound_op / sound_seal | done | **invention** SoundLatch — spatial cues + mixer buses + world_hash |
| hud_op / hud_seal | done | **invention** HudCompose — HUD/widgets + world_hash |
| height_stamp | done | **invention** HeightIntent — sparse heightfield stamp+seal (not Landscape/Terrain) |
| sound / play_at | done | cue accepted; `audible:false` (no DAC) |
| set_bus_gain | done | in-process gain snapshot |
| set_material / play_anim | done | component maps; no GPU/mesh |
| load_gltf | stub | registers entity; empty clips unless `stub://a,b`; no decoder |
| import_asset / list_imported / bind_prefab | done | **PackLatch** — cross-engine latch; `.uasset`/`.unitypackage` → needs_export recipes |
| pack_latch | done | **PackLatch** one-shot import+bind (adoption bar vs AssetDB+MCP) |
| play_gltf_clip | done | requires registered clips |
| clip_graph_define / define_clip_graph | done | motion recipe nodes + 1D blend + gated edges |
| clip_play / clip_graph_go | done | play node/clip; feeds world_hash motion digest |
| clip_blend | done | named params 0..1 |
| skeleton_bind | done | PoseSeal humanoid-8 joint tokens |
| clip_recipe | done | compact loco recipe (author tokens << AnimBP) |
| pose_seal | done | joint sample → FNV pose_hash + world_hash; beats AnimBP agent path |
| studio_latch | done | **StudioLatch** AAA content pillars → studio_hash (not Editor/DCC boards) |
| morph_latch | done | **MorphLatch** morph/blendshape weights → morph_hash (not Mecanim BlendShapes) |
| lockstep_tick | done | CAL compact FNV lockstep checksum (+ checksum_ms) |
| publish_replica | done | CAL recovery interest delta; in-process bus (bytes reported) |
| net_sync | done | **invention** — CAL production: command batch + checksum + interest delta |
| wire_latch | done | **invention** WireLatch — socket/WebRTC stub + CAL checksum (not NGO/EOS) |
| replay_commands | done | **invention** — sealed command replay + world_hash fidelity |
| net_predict | done | PredictionClock from last replica upserts |
| net_interp_push | done | delayed InterpBuffer push |
| net_interp_sample | done | delayed interpolate at `elapsed - delay` |
| budget_observe | done | **invention** — token-budget auto-prune schema-min digest (`e` rows + `h`; near-camera first) |
| probe | done | **invention** — speculative plan branches + rollback cost accounting |
| seal | done | **invention** — intent→execute→world_hash→budget digest; optional rollback |
| stability_soak | done | **invention** — twin ToolRuntime seeded fuzz + world_hash lockstep; crash-free CI gate |
| enable_physics | done | `aether-core::SoaStore` alloc |
| impulse | done | auto-enable + SoA impulse |
| sim_stats | done | soa_native backend + follower counts |
| pathfind | done | navmesh then grid A* (`GridNav`) |
| path_follow | done | PathFollower + sim_step advance |
| flow_build / flow_follow | done | FlowField Dijkstra + steer on sim_step |
| navmesh_path | done | portal-funnel NavMesh |
| build_navmesh / rebuild_nav | stub | grid prop blocks + **demo_arena** polys (no CollectTris/heightfield yet) |
| inspect_entity / query | done | bruteforce near (no SpatialHash); rigidbody from SoA |
| set_control_mode | done | fly\|character; character drives tagged `player` on `sim_step` (#17) |
| command_log | done | append-only seq/fingerprint for recorded agent runs (#17) |
| check_goal | done | **Invented** tag-proximity win (not Unity triggers) (#17) |
| possess | done | **agent-native** — bind character drive to entity id (overrides `player` tag) |
| attach_script / list_scripts | done | builtins: spin_y, bob, seek_origin, pulse_scale |
| script_batch | done | **agent-native** — attach one script to many ids |
| attach_patrol | done | A↔B via path_follow legs + straight-line fallback |
| patrol_route | done | **agent-native** — N waypoints + loop/wait/speed |
| schedule_job | done | defer tool N frames; fires inside `sim_step` |
| convert_unity_pack | done | Legal Unity Asset Store export → prefab catalog; refuses .unitypackage/AssetBundle |
| convert_unreal_export | done | Legal Unreal Marketplace export → catalog; refuses .uasset/.umap/.pak |
| import_paid_pack | done | Generic paid-store register (+ optional spawn); DRM → official export recipe |
| scene_port | done | **GamePort** Unity/Godot structure → spawn/script plan |
| blueprint_latch | done | Unreal Blueprint/level JSON → plan steps; DRM refuse |
| gdscript_map | done | Godot .tscn/GDScript map → attach_* |
| bevy_schedule_bridge | done | Bevy schedule → ecs_compose / physics / nav |
| game_port | done | One-shot GamePort router (+ optional apply) |
| set_ssr / set_exposure | missing | |
| enable_worker_physics | missing | browser worker only |

**Unblocks agent loops today:** `plan` / `run_plan` → `load_scene` / `compose` / `burst_spawn` → `rebuild_nav` / `path_follow` / `flow_*` → `enable_physics` / `impulse` → `sim_step` → `observe` / `budget_observe` / `query` / `inspect_entity` / `world_hash` / `probe` / `seal` → `scorecard` / `check_goal`; mood/camera/quality setters; audio/materials/anims + `stub://` clip graphs; **agent editor** `editor_enable` → `editor_select` / `editor_pick` → `editor_translate` / `editor_rotate` / `editor_scale` / `editor_material` / **`editor_apply`** → `editor_export` (mutate/`apply` return `world_hash`); scripts/patrol/possess/schedule_job; net foundation `publish_replica` → `net_predict` / `net_interp_*` + `lockstep_tick` (local only); closed-loop `undo_checkpoint` → mutate → `undo` / `world_hash` (materials restored), plus `save_world`/`load_world` and `inject_key`/`inject_look` (`capture_frame` stub only).

**Honest gaps:** `burst_spawn` is lean CPU InstanceSoa (not a GPU instanced draw on native). `load_gltf` has no decoder (entity + optional stub clips only). `publish_replica` has no BroadcastChannel/sockets. Agent-native editor (`editor_apply` + hash) **wins** `in_engine_editor` / catalog `dcc_editor` vs MCP/DCC script loops — not Blender feature parity. `rebuild_nav` is LaneBake heightfield (MIT; obstacle + triangle raster on TS).

## Full agent game-build (hard done-gate + enrichment)

Eval: `npm run eval:game-build` / `npm run ci:eval-game-build` · docs: [`docs/evals/agent-game-build.md`](./evals/agent-game-build.md) · Rust `cargo test -p aether-agent --test eval_game_build`.

**Hard gate:** `orb-rush-full-game` — `run_plan("orb rush…")` → `agent_demo` → `set_control_mode(character)` → `query` → `inject_key`+`sim_step` → **`check_goal` won** → `command_log` → `evals/recordings/orb-rush-full-game.json`.

**Nav/physics enrichment (AE-29):** `nav-physics-playable` — `rebuild_nav` → `pathfind` / `path_follow` → `enable_physics` / `impulse` → `world_hash` moves → `inject_key` → `evals/recordings/nav-physics-playable.json`.

**Scorecard (ZERO-LOSE):** hard-gate + enrichment → `agent_game_build` **beats_all** (agent-first rubric 1.0 vs Unity 0.48 / Unreal 0.38 / Bevy 0.32 / Godot 0.42). In `wins_at`; removed from `loses_at`.

**Also proven (smoke):** arena/compose author → `world_hash`/`undo` verify.

**Still enriching for richer games:**

| Need | Tools | Notes |
|------|-------|-------|
| Behavior hooks | `attach_script`, `list_scripts`, `script_batch`, `schedule_job`, `attach_patrol`, `patrol_route`, `possess` | **done** — complements #17 hard gate |
| Ship content | fuller `load_gltf` | Persist meshes beyond stub clips |
| Pixel verify | `capture_frame` (stub on native) | Prefer `world_hash` / `check_goal` |

Bench: `cargo bench -p aether-agent --bench tool_dispatch` · DCC authoring RTT: `cargo bench -p aether-agent --bench dcc_author` / `npm run bench:dcc` (measured `dcc_author_rtt_ms` beats_all; catalog `dcc_editor` stays `wins_at`). PackLatch: `npm run bench:pack-latch` / `cargo bench-pack-latch` — measured `cross_engine_import_rtt_ms` + `cross_engine_import_margin` (see [`docs/pack-latch.md`](./pack-latch.md)). GamePort: `npm run bench:game-port` / `cargo bench-game-port` — `agent_port_steps` + `port_fidelity` (see [`docs/game-porting.md`](./game-porting.md)).

License: ports are in-tree Aether (MIT OR Apache-2.0); no Rapier/Recast GPL. **LaneBake** wins `recast_full` / `agent_nav_follow` (`bench:nav`) — dirty-AABB heightfield + funnel + follow contracts vs Recast/Detour literature.
