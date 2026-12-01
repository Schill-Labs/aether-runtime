# Aether — Agent Operating Manual

## Competitive truth

Aether aims to **beat Unity / Unreal / Bevy / Godot on every published scorecard axis** (tool-loop latency, zero-install, LLM schemas, `plan`/`run_plan`, verify). Invent agent-native systems; do not claim Lumen/Nanite. Call `scorecard` / `list_catalog` / `npm run bench:scorecard` / `npm run bench:agent-loop` for the live matrix. Competitor ms/token figures are literature/est.

Protocol: `aether.agent.v1`  
Entry: `await aether.call(tool, args)` (some tools async)  
Schemas: `/agent/tools.json`

---

## Default autonomy path (use this)

```js
await aether.call('boot_playable', { goal: 'neon yard with cinematic camera' })
// multi-step / win loops:
await aether.call('run_plan', { goal: 'orb rush playable' })
// on failure:
await aether.call('repair_from_error', { execute: true })
```

`boot_playable` is the fewest-step path to a playable scene. `run_plan` compiles multi-step sequences. **Prefer these over inventing spam loops.**

---

## Boot

1. Wait for `aether:ready`
2. `list_catalog` — scenes, materials, clips, wins_at/loses_at, `ecs` summary
2b. `ecs_catalog` / `ecs_compose` — SoA schemas + skills + packs (agent-compose win; not Bevy parity)
3. `run_plan` or `load_scene` + `observe`
4. Never scrape DOM; never invent tools

---

## Efficiency (non-negotiable)

| Do | Don't |
|----|-------|
| `run_plan` / `plan` first | Random tool spam |
| `burst_spawn` for crowds | `spawn` × N |
| `load_scene` for known layouts | Rebuild atrium manually |
| `query` before `impulse` | Guess entity ids |
| `set_quality: auto` under load | Stay on ultra while fps dies |
| `undo_checkpoint` before mutations | Blind `clear` / irreversible wipes |
| `world_hash` after edits | Screenshot every step (`capture_frame` is last resort) |

---

## Tool map

**Meta:** `ping` `list_catalog` `plan` `run_plan` `scorecard` `benchmark` `optimize` `command_log` `schedule_job`  
**Sense:** `observe` (`digest:true` schema-min + hash; `delta:true` for loops) `query` `inspect_entity` `world_hash` `capture_frame`  
**Clock:** `sim_pause` `sim_resume` `sim_step`  
**Playtest:** `inject_key` `inject_look`  
**Memory:** `bb_set` `bb_get` `bb_list`  
**Content:** `list_scenes` `load_scene` `compose` `spawn` `burst_spawn` `load_gltf` `despawn` `clear`  
**Refine:** `set_transform` `set_material` `play_anim` `play_gltf_clip` `clip_recipe` `pose_seal` `clip_graph_define` `clip_play` `clip_blend` `set_mood` `set_camera` `set_quality` `set_ssr` `set_exposure` `set_control_mode`  
**Sim/Nav:** `enable_physics` `impulse` `sound` `pathfind` `path_follow` `attach_patrol` `flow_build` `flow_follow` `build_navmesh` `navmesh_path` `rebuild_nav` `lockstep_tick`  
**Net (CAL):** `lockstep_tick` `net_sync` `replay_commands` `publish_replica` `net_predict` `net_interp_push` `net_interp_sample`  
**Audio:** `sound` `play_at` `set_bus_gain` · **SoundLatch** `sound_op` `sound_seal`  
**HUD:** **HudCompose** `hud_op` `hud_seal`  
**Editor:** `editor_enable` `editor_select` `editor_pick` `editor_translate` `editor_rotate` `editor_scale` `editor_material` `editor_export` (mutate returns `world_hash`; not a DCC suite)  
**Persist:** `save_world` `load_world` `undo_checkpoint` `undo` `undo_status`

**Scenes:** builtin `atrium` `neon_yard` `ember_field` `storm_bridge` `crystal_garden` + hot JSON under `/scenes/` (`arena`, `vault`)

---

## Still missing vs Unreal/Bevy

Full Recast/Detour (detail meshes, tiled nav) · production netcode · DCC-class editor · Nanite-class geometry · Lumen-class GI.

Path: dominate agent loops → WASM sim core → asset pipeline → close fidelity gaps without lying about them.
