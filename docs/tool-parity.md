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
| despawn | done | id or tag |
| clear | done | ai vs all props; all clears instances |
| world_hash | done | FNV-1a name-sorted (TS WorldHash parity) |
| undo_checkpoint | done | WorldSnap stack (incl. camera/quality/accent) |
| undo | done | |
| undo_status | done | |
| sim_pause | done | clock flag |
| sim_resume | done | |
| sim_step | done | advances elapsed only (no SoA couple yet) |
| bb_set / bb_get / bb_list | done | in-process map |
| list_catalog | done | wins_at/loses_at + scenes/prefabs/materials/clips/moods/tools |
| list_scenes | done | embedded demos + arena/vault |
| load_scene | done | SceneDoc apply + camera; no mesh/nav/physics yet |
| scorecard | done | Scorecard.ts axes; browser_zero_install=false on native |
| benchmark | done | observe/ping call latency; fill = entity registry (no GPU field) |
| plan | done | Offline regex compile (`planGoal` port); not an LLM |
| compose | done | Offline intent parser; deterministic RNG; no Three mesh |
| burst_spawn | done | CPU transform fill + `instances` counter; drawCalls=0 |
| set_mood | done | dusk/neon/storm/ember/crystal |
| set_camera | done | fly camera state on World |
| set_quality | done | ultra/high/balanced/fast/auto |
| optimize | done | fps→tier; no anim cull / draw counts on native |
| save_world | done | in-memory WorldSnap (+ camera); no localStorage |
| load_world | done | restores last `save_world`; `{loaded:false}` if none |
| inject_key | done | holds KeyboardEvent.code set for playtest |
| inject_look | done | accumulates dx/dy; updates World.camera yaw/pitch |
| capture_frame | stub | no GPU/canvas — `{ok:false}` + note; prefer observe/world_hash |
| editor_select | done | selection + auto-enable; no wire outline (no mesh) |
| editor_translate | done | delta xyz on selected |
| editor_rotate | done | dyaw on selected; dpitch/droll schema-accepted no-op (Entity yaw only) |
| editor_scale | done | multiply scale; clamp 0.05–16 |
| editor_export | done | SceneDoc JSON; no material/animate components yet |
| run_plan | done | explicit `steps`, or `plan(goal)` then execute |
| sound / play_at | done | cue accepted; `audible:false` (no DAC) |
| set_bus_gain | done | in-process gain snapshot |
| set_material / play_anim | done | component maps; no GPU/mesh |
| load_gltf | stub | registers entity; empty clips unless `stub://a,b`; no decoder |
| play_gltf_clip | done | requires registered clips |
| define_clip_graph / clip_graph_go | done | state machine over clip names (no skeletal playback) |
| lockstep_tick | done | local ledger + FNV checksum; no peer sync |
| publish_replica | done | interest + delta codec; **in-process bus only** (no BroadcastChannel/sockets) |
| net_predict | done | PredictionClock from last replica upserts |
| net_interp_push | done | delayed InterpBuffer push |
| net_interp_sample | done | delayed interpolate at `elapsed - delay` |
| enable_physics / impulse / sim_stats | missing | couple to `aether-core` SoaStore |
| pathfind / path_follow / flow_* / navmesh_* / rebuild_nav | missing | nav P2 |
| inspect_entity / query | done | bruteforce near (no SpatialHash); rigidbody=false until #11 |
| set_control_mode / set_ssr / set_exposure | missing | |
| command_log / schedule_job / attach_script / list_scripts / attach_patrol | missing | |
| editor_enable / editor_pick | missing | enable flag partly via select; pick needs camera raycast |
| enable_worker_physics | missing | |

**Unblocks agent loops today:** `plan` / `run_plan` → `load_scene` / `compose` / `burst_spawn` → `observe` / `query` / `inspect_entity` / `world_hash` → `scorecard`; mood/camera/quality setters; audio/materials/anims + `stub://` clip graphs; editor select/transform/export; net foundation `publish_replica` → `net_predict` / `net_interp_*` + `lockstep_tick` (local only); closed-loop `undo_checkpoint` → mutate → `undo` / `world_hash`, plus `save_world`/`load_world` and `inject_key`/`inject_look` (`capture_frame` stub only).

**Honest gaps:** `plan` branches that emit nav/physics/`editor_pick` still fail at `run_plan` execute until those land (#11 for nav/physics). `burst_spawn` is not a GPU instanced draw. `load_gltf` has no decoder (entity + optional stub clips only). `publish_replica` has no BroadcastChannel/sockets.

## Full agent game-build (eval gaps)

Eval harness: `npm run eval:game-build` · fixtures under `evals/fixtures/` · Rust loop `cargo test -p aether-agent --test eval_game_build`.

**Proven today (playable criteria subset):** `plan` / `run_plan` → `load_scene` / `compose` → `observe` → `undo_checkpoint` / `world_hash` / `undo` → `inject_key` / `inject_look` / `sim_step` → `scorecard`. Scene fixture: `agent_demo` (+ `arena` / compose yard).

**Still missing for “fully build a playable game” without human babysitting** (schema exists on Track A; native Track B = missing unless noted):

| Need | Tools | Why the eval cares |
|------|-------|--------------------|
| Target selection | `query`, `inspect_entity` | Bind impulses / patrols / scripts without guessing ids |
| Character play | `set_control_mode` | Fly → grounded FPS so inject_key is real locomotion |
| Physics interact | `enable_physics`, `impulse`, `sim_stats` | Knockables / fall / win conditions |
| Nav + AI movers | `rebuild_nav`, `pathfind`, `path_follow`, `attach_patrol`, `flow_*`, `navmesh_*` | Guards, chase, rally — gameplay loops |
| Behavior hooks | `attach_script`, `list_scripts`, `schedule_job` | Non-trivial entity logic beyond clips |
| Audit / replay | `command_log` | Prove agent trajectory for hillclimb |
| Ship content | `editor_export` (+ fuller `load_gltf`) | Persist agent-authored SceneDoc / meshes |
| Pixel verify | `capture_frame` (stub on native) | Optional; prefer `world_hash` |

Until the table lands on native, the game-build eval **passes the closed-loop authoring+verify wedge** and **fails honest “full game”** claims that need nav/physics/character/query. Track A browser still exposes those tools for in-tab agents.

Bench: `cargo bench -p aether-agent --bench tool_dispatch`
