# Agent tool parity — TS → Rust

Source of truth for schemas: `public/agent/tools.json` (76 tools, `aether.agent.v1`).  
Native dispatch: `crates/aether-agent` → `ToolRuntime::call`.  
Track A (browser) still ships the full surface; Track B implements the agent-loop minimum first.

Status legend: **done** = native handler · **stub** = accepted but incomplete · **missing** = Track A only.

| Tool | Rust | Notes |
|------|------|-------|
| ping | done | identity + entity count |
| observe | done | compact + full digest (camera/quality/accent on full) |
| spawn | done | prefab kinds; no mesh/spin yet |
| set_transform | done | |
| despawn | done | id or tag; frees physics/path/flow |
| clear | done | ai vs all props; clears instances + SoA + followers |
| world_hash | done | FNV-1a name-sorted (TS WorldHash parity) |
| undo_checkpoint | done | WorldSnap stack (incl. camera/quality/accent) |
| undo | done | |
| undo_status | done | |
| sim_pause | done | clock flag |
| sim_resume | done | |
| sim_step | done | clock + SoA physics + path/flow tick |
| bb_set / bb_get / bb_list | done | in-process map |
| list_catalog | done | wins_at/loses_at + scenes/prefabs/materials/clips/moods/tools |
| list_scenes | done | embedded demos + arena/vault |
| load_scene | done | SceneDoc apply + camera; no mesh/auto-nav yet |
| scorecard | done | Scorecard.ts axes; browser_zero_install=false on native |
| benchmark | done | observe/ping call latency; fill = entity registry (no GPU field) |
| plan | done | Offline regex compile (`planGoal` port); not an LLM |
| compose | done | Offline intent parser; deterministic RNG; no Three mesh |
| burst_spawn | done | CPU transform fill + `instances` counter; drawCalls=0 |
| set_mood | done | dusk/neon/storm/ember/crystal |
| set_camera | done | fly camera state on World |
| set_quality | done | ultra/high/balanced/fast/auto |
| optimize | done | fps→tier; no anim cull / draw counts on native |
| run_plan | done | explicit `steps`, or `plan(goal)` then execute |
| enable_physics | done | `aether-core::SoaStore` alloc |
| impulse | done | auto-enable + SoA impulse |
| sim_stats | done | soa_native backend + follower counts |
| pathfind | done | navmesh then grid A* (`GridNav`) |
| path_follow | done | PathFollower + sim_step advance |
| flow_build / flow_follow | done | FlowField Dijkstra + steer on sim_step |
| navmesh_path | done | portal-funnel NavMesh |
| build_navmesh / rebuild_nav | stub | grid prop blocks + **demo_arena** polys (no CollectTris/heightfield yet) |
| save_world / load_world | missing | |
| capture_frame / inject_key / inject_look | missing | playtest / pixels |
| sound / play_at / set_bus_gain | missing | audio |
| load_gltf / set_material / play_anim / play_gltf_clip / define_clip_graph / clip_graph_go | missing | assets |
| inspect_entity / query | missing | |
| set_control_mode / set_ssr / set_exposure | missing | |
| lockstep_tick / publish_replica / net_* | missing | net P2 |
| command_log / schedule_job / attach_script / list_scripts / attach_patrol | missing | |
| editor_* | missing | editor surface |
| enable_worker_physics | missing | browser worker only |

**Unblocks agent loops today:** `plan` / `run_plan` → `load_scene` / `compose` / `burst_spawn` → `rebuild_nav` / `path_follow` / `flow_*` → `enable_physics` / `impulse` → `sim_step` → `observe` / `world_hash` → `scorecard`; mood/camera/quality setters; closed-loop still `undo_checkpoint` → mutate → `undo`.

**Honest gaps:** `burst_spawn` is not a GPU instanced draw. `rebuild_nav` is demo_arena (not Recast heightfield). Plan branches that emit editor/net/query/audio still fail at execute until those land.

Bench: `cargo bench -p aether-agent --bench tool_dispatch`

License: ports are in-tree Aether (MIT OR Apache-2.0); no Rapier/Recast GPL — scorecard still loses_at full Recast until heightfield bake lands.
