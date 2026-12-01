# Agent tool parity — TS → Rust

Source of truth for schemas: `public/agent/tools.json` (76 tools, `aether.agent.v1`).  
Native dispatch: `crates/aether-agent` → `ToolRuntime::call`.  
Track A (browser) still ships the full surface; Track B implements the agent-loop minimum first.

Status legend: **done** = native handler · **stub** = accepted but incomplete · **missing** = Track A only.

| Tool | Rust | Notes |
|------|------|-------|
| ping | done | identity + entity count |
| observe | done | compact + full digest |
| spawn | done | prefab kinds; no mesh/spin yet |
| set_transform | done | |
| despawn | done | id or tag |
| clear | done | ai vs all props |
| world_hash | done | FNV-1a name-sorted (TS WorldHash parity) |
| undo_checkpoint | done | WorldSnap stack |
| undo | done | |
| undo_status | done | |
| sim_pause | done | clock flag |
| sim_resume | done | |
| sim_step | done | advances elapsed only (no SoA couple yet) |
| bb_set / bb_get / bb_list | done | in-process map |
| list_catalog | done | wins_at/loses_at + scenes/prefabs/materials/clips/moods/tools |
| list_scenes | done | embedded demos + arena/vault |
| load_scene | done | SceneDoc apply; no mesh/nav/physics yet |
| scorecard | done | Scorecard.ts axes; browser_zero_install=false on native |
| benchmark | done | observe/ping call latency; fill = entity registry (no GPU field) |
| run_plan | stub | executes explicit `steps`; no NL compile |
| plan | missing | NL → steps (Track A) |
| compose | missing | intent parser |
| burst_spawn | missing | GPU instances |
| set_mood / set_camera / set_quality | missing | render/host |
| optimize | missing | fps/quality/nav tune |
| enable_physics / impulse / sim_stats | missing | couple to `aether-core` SoaStore |
| pathfind / path_follow / flow_* / navmesh_* / rebuild_nav | missing | nav P2 |
| save_world / load_world | missing | |
| capture_frame / inject_key / inject_look | missing | playtest / pixels |
| sound / play_at / set_bus_gain | missing | audio |
| load_gltf / set_material / play_anim / play_gltf_clip / define_clip_graph / clip_graph_go | missing | assets |
| inspect_entity / query | missing | |
| set_control_mode / set_ssr / set_exposure | missing | |
| lockstep_tick / publish_replica / net_* | missing | net P2 |
| command_log / schedule_job / attach_script / list_scripts / attach_patrol | missing | |
| editor_* | missing | editor surface |
| enable_worker_physics | missing | |

**Unblocks agent loops today:** `list_catalog` → `list_scenes` / `load_scene` → `observe` / `world_hash` → `scorecard` (+ `benchmark`); closed-loop still `undo_checkpoint` → mutate → `undo`.

Bench: `cargo bench -p aether-agent --bench tool_dispatch`
