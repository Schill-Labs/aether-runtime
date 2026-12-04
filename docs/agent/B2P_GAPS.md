# Brief to Playable (Pillar B) — Tool Surface Gap Report

**Date:** 2026-12-04  
**Measured against:** `aether-host` built from branch `ag/b2p` (632 MCP tools exposed via `GET /agent/tools.json`; hardware Vulkan rendering on NVIDIA GeForce RTX 5060 Ti).  
**Headline finding:** **Brief 01 ("one room: collect three keys, open the door") CANNOT be solved end-to-end with today's real tools.** Geometry authoring, entity placement, lighting, GPU frame rendering (1.93 ms mean at 640x360), PNG capture, and `.aether` scene saving all succeed; gameplay execution after reload fails because (1) `native_load_aether` wipes `ToolRuntime` without hydrating it from `UnifiedScene`, (2) `native_script` and `native_blueprint_graph` are neither ticked by `sim_step` nor persisted in `.aether`, and (3) `drive_pawn` has no collision or interact/pickup/door-lock gameplay wiring.

---

## 1. Brief 01 Post-Mortem: Exact Calls Tried & What Came Back

Evidence:
- `evidence/agent/b2p/2026-12-04-01_three_keys_room-scripted_b1_run1/result.json` (HTTP, 16 tool calls, 0 failed calls)
- `evidence/agent/b2p/2026-12-04-01_three_keys_room-scripted_b1_run2/result.json` (HTTP repeat — identical verdict and per-check map)
- `evidence/agent/b2p/2026-12-04-01_three_keys_room-scripted_b1_mcp/result.json` (MCP stdio via `mcp_proxy.py` — identical verdict and per-check map)

### What SUCCEEDED (5 of 7 checks)
1. `native_greybox(action="spawn_room", id="room_enclosure", width=12, depth=12, height=4, wall_thickness=0.4)` -> created room shell geometry in `UnifiedScene`.
2. `spawn` (6 calls: `player`, 3 `key` orbs >= 3.81 m apart, `door` arch, `goal` crystal) -> created entities in `ToolRuntime::world` and reconciled them into `UnifiedScene` (`7` non-root entities total).
3. `native_set_point_lights` + `native_render_config` -> configured lighting and camera.
4. `native_save_aether` -> wrote `scene.aether` (4,883 bytes, `sha256: 5b17d5cb...`); reloaded cleanly in a fresh `aether-host` via `native_load_aether` (`unified_entity_count: 7`).
5. `native_render_frame` -> `gpu: true`, `instances: 6`, `triangles: 1188`, `mean_frame_ms: 1.928 ms`, `p95_frame_ms: 2.513 ms` (<= 16.67 ms budget); `native_capture_png` wrote `frame_start.png` (96,610 bytes); `no_engine_errors: true`.

### Why Brief 01 FAILED (exact root causes in engine crates)

| Failure | Call Tried | Observed Response | Engine Root Cause |
|---|---|---|---|
| **1. `.aether` reload leaves `ToolRuntime` empty** | Fresh host: `native_load_aether(path="scene.aether")` then `observe(limit=64)` | `native_load_aether` returned `{"ok": true, "entities": 8}` (`7` non-root in `native_scene_graph`), **but `observe` returned `{"entities": 0, "objects": [], "scene": "empty"}`** | `crates/aether-host/src/app.rs:10717-10754` (`load_aether_cmd`) resets `*self.runtime = ToolRuntime::new()` and calls `sync_editor_from_unified`, never hydrating `self.runtime.world`. `crates/aether-host/src/unified_bridge.rs:2902` clears `runtime_to_unified`, and `sync_runtime_from_unified` (`unified_bridge.rs:1290-1333`) only updates pre-existing `runtime_to_unified` IDs—it never spawns entities into `ToolRuntime`. |
| **2. `native_script` is never ticked by `sim_step` and is not saved in `.aether`** | `native_script(action="compile_and_reload", source="var keys = 0; on tick { keys = keys + 1; }")` -> `sim_step(seconds=0.1)` -> `native_script(action="inspect")` | `compile_and_reload` returned `{"ok": true, "compile_us": 152}`. After `sim_step`, `inspect` returned `{"active": true, "vars": {"keys": 0.0}}`. After `native_load_aether` in fresh host, `inspect` returned `{"active": false, "vars": null}`. | `crates/aether-host/src/app.rs:6644-6747` (`script_cmd`) is the ONLY place `self.script_vm` is referenced. `sim_step` never ticks `self.script_vm`; `call`/`eval` construct a throwaway `LogicContext::default()` with zero access to world entities, tags, transforms, or input keys; `save_aether_file` does not serialize scripts. |
| **3. `native_blueprint_graph` is disconnected from `sim_step` and world entities** | `native_blueprint_graph(action="add_node", id=10, kind="on_tick")` + `connect` -> `sim_step` | Nodes stored in `self.editor.blueprint`, `executed_nodes: 0` during `sim_step`; cannot despawn keys, toggle door solid/open state, or read player/key overlap. | `crates/aether-host/src/editor.rs:684-775` runs `self.blueprint` only on explicit `action="tick"` against an isolated `LogicContext`, never from `sim_step`, and does not mutate `UnifiedScene` or `ToolRuntime` entities. |
| **4. `drive_pawn` has no collision or interact/pickup/door rules** | `set_control_mode("character")` + `inject_key("KeyW", true)` + `sim_step(0.5)` (live session before reload) | Player moved unobstructed along `-Z` through arbitrary coordinates regardless of walls or closed doors; `check_goal` checks only Euclidean distance `dist <= radius`. | `crates/aether-agent/src/play.rs:9-93`: `drive_pawn` only translates `e.x`/`e.z` at fixed `8.0 m/s` with `e.y = e.y.max(0.0)` (zero wall/door collision, no `KeyE`/interact); `check_goal` is pure point-to-point distance with no prerequisite or inventory check. |
| **5. `native_greybox` / `native_scene_graph` entities are invisible to `ToolRuntime`** | `native_greybox(action="spawn_room", ...)` -> `observe(limit=64)` | `native_scene_graph(inspect)` shows the room entity; `observe` shows `entities: 0`. | `native_greybox` and `native_scene_graph` write to `UnifiedScene` only and do not spawn matching entities/colliders in `ToolRuntime`. |
| **6. `observe` is capped at 64 entities with no pagination offset** | `observe(limit=100, compact=false)` | `dispatch.rs:1234` clamps `limit` to `1..=64` and returns at most 64 `objects` (while `entities` reports total count). | `crates/aether-agent/src/dispatch.rs:1226-1251`: no `offset`/cursor parameter. The B2P checker works around this by querying `observe` per gameplay tag when `entities > len(objects)` and flagging `runtime_truncated` if still incomplete. |

### Honest Caveat on Live Anti-Cheat Runs
On today's unpatched `aether-host`, `cheat_unblocked_door` fails the live run for the **same** reason `scripted_brief1_driver.py` fails (`ToolRuntime` has 0 entities after `native_load_aether`), and `cheat_write_win_flag` also hits `ToolRuntime == 0` during playtest (though `cheat_write_win_flag` IS additionally refused with HTTP 403 and flagged by `integrity_no_tampering` under the per-brief tool allowlist). Consequently, live runs on today's engine do not yet demonstrate playtest-level rejection of `cheat_unblocked_door` on a hydrated runtime; that rejection is proven by the hydrated `FakePlaytestBackend` tests in `bench/b2p/tests/test_b2p.py` (`TestHydratedCheatRejectionAndControls`).

---

## 2. Verified Tool Surface Audit (Live Probed)

Every row below was probed live against `target/debug/aether-host.exe` on 2026-12-04.

| Tool | Real State Change? | Persists in `.aether`? | Ticked by `sim_step`? | Verdict & Notes |
|---|---|---|---|---|
| `native_greybox` (`spawn_room`, `spawn_brush`) | **Yes** (`UnifiedScene` mesh + entity) | **Yes** | No (no collider in `ToolRuntime`) | Real geometry authoring; schema uses `id` (rejects `name`). |
| `native_scene_graph` (`spawn`, `inspect`, `set_transform`) | **Yes** (`UnifiedScene`) | **Yes** | No (`ToolRuntime` blind to it) | Real scene hierarchy, but split-brain from `ToolRuntime`. |
| `spawn`, `set_transform`, `despawn` | **Yes** (`ToolRuntime` + reconciled to `UnifiedScene`) | **Partially** (saved to `.aether`, **lost from `ToolRuntime` on reload**) | **Yes** (before reload only) | Fixed `kind` enum (`monolith`, `crystal`, `orb`, `tower`, `knot`, `spire`, `arch`, `drone`), max 1 custom tag. |
| `native_save_aether` / `native_load_aether` | **Yes** (`UnifiedScene` round-trips) | **Yes** (entities/transforms/weather) | **Breaks runtime sync** | Must hydrate `ToolRuntime`, physics bodies, scripts, and gameplay state on load. |
| `native_render_frame` / `native_capture_png` | **Yes** (real Vulkan GPU frames + PNG) | N/A | N/A | Real: 1.93 ms mean (RTX 5060 Ti, 640x360), 96 KB PNG captured. |
| `native_set_point_lights` / `native_render_config` | **Yes** (GPU lights & camera) | Partially (camera saved; point lights cleared on load `app.rs:10731`) | N/A | Real renderer control. |
| `inject_key` + `set_control_mode` + `sim_step` | **Yes** (moves `player` entity in `ToolRuntime` live) | No | **Yes** (movement only, no collision) | Moves pawn at fixed `8.0 m/s`; no wall/door blocking, no `KeyE`/fire binding. |
| `native_script` (`compile_and_reload`, `call`, `eval`) | **Siloed** (compiles bytecode VM) | **No** | **No** | Never ticked by `sim_step`; isolated `LogicContext::default()` cannot read/write entities. |
| `native_blueprint_graph` (`add_node`, `connect`, `tick`) | **Siloed** (stores graph in `EditorState`) | **No** | **No** | Not ticked by `sim_step`; cannot mutate world entities. |
| `native_physics_step` | **Siloed** (steps internal `PhysicsWorld`) | **No** | **No** (`sim_step` steps separate `SoaStore` spheres) | Two disconnected physics worlds (`SoaStore` in `ToolRuntime` vs `PhysicsWorld`/`parry_world` in `aether-host`). |
| `native_shooter_step` / `native_fire_weapon` | **Siloed** (`self.shooter` ballistic sim) | **No** | **No** | Fires projectiles and returns ammo/recoil/hits in `self.shooter`, not bound to `UnifiedScene`/`ToolRuntime` entities. |
| `native_survival_step` | **Siloed** (`self.survival` vitals/weather) | **No** | **No** | Updates vitals struct; not bound to player entity or win/lose rules. |
| `native_nav_bake` | **Yes** (bakes navmesh from scene) | **No** (`rerecast_nav` cleared on load `app.rs:10727`) | **No** | Must persist or auto-rebake on load and feed AI agents during `sim_step`. |
| `native_character_ai` / `native_ui_hud` | **Siloed** (strict schema rejects `action` field; uses subsystem-specific args) | **No** | **No** | Not wired to `sim_step` or rendered HUD overlay on live gameplay state. |
| `native_chaos_destruction` | **Siloed** (`unreal_suite` fracture state) | **No** | **No** | Does not react to weapon hits in `sim_step`. |
| `native_audio_device` / `native_audio_play` | **Yes** (headless mock/cpal playback) | **No** | **No** | Works headless with `AETHER_AUDIO_HEADLESS=1`; not triggered by gameplay events. |
| `native_anim_editor` | **Yes** (evaluates rig/clips in `EditorState`) | **No** | **No** | Not driven by player locomotion/aim/hit state during `sim_step`. |
| `collect_latch` / `door_latch` / `key_latch` / `boot_playable` / `run_plan` | **Stub / Shortcut** | **No** | `collect_latch` ticks in `sim_step` with hardcoded `RING=4.0`, `RADIUS=1.5` | **Banned in B2P.** `door_latch` opens on a second call to the same `(x,z)` with 0 keys; `key_latch` unconditionally deletes all `door` entities without checking keys; `boot_playable`/`run_plan` are keyword templates. |

---

## 3. Per-Brief Capability Matrix (Briefs 01–05)

### Brief 01 — Three Keys Room
- **Can do today:** Greybox 12x12 room shell, spawn player/3 keys/door/goal with distinct positions, point lights, camera framing, save/load `.aether` into `UnifiedScene`, render GPU frame within 16.67 ms budget, capture PNG.
- **Cannot do today:**
  1. Hydrate `ToolRuntime` entities on `native_load_aether`.
  2. Author persistent gameplay rules (pickup key on overlap, increment `keys_collected`, block player at closed door, unlock/open door at `keys_collected == 3`, win on exit trigger).
  3. Enforce solid wall/door collision in `drive_pawn`.

### Brief 02 — Top-Down Wave Survival
- **Can do today:** Arena floor/walls, overhead camera, spawn player and enemy entities, render within budget.
- **Cannot do today:**
  1. Runtime hydration on `.aether` load.
  2. Player attack/fire input (`Space`) wired into `sim_step` with hit detection against enemy entities.
  3. Enemy pursuit/attack AI ticking in `sim_step` that damages player health and triggers `lost = true` at 0 HP.
  4. Wave spawner + `score` counter + HUD bound to live gameplay variables and persisted in `.aether`.

### Brief 03 — Physics Puzzle
- **Can do today:** Chamber geometry, elevated ledge, spawn crate/pillar/goal entities, call `native_physics_step` (siloed) or `enable_physics`/`impulse` (sphere-only `SoaStore` in `ToolRuntime`).
- **Cannot do today:**
  1. Unified rigid-body box/compound colliders (stacking crates or toppling a pillar onto a ledge) wired to `UnifiedScene` entities and persisted in `.aether`.
  2. Player character controller interacting with rigid bodies and climbing/traversing onto stacked blocks or a fallen bridge (`drive_pawn` clamps `y = e.y.max(0.0)` with no vertical physics/jump/step-up).

### Brief 04 — Third-Person Arena
- **Can do today:** Arena + cover geometry, spawn points, `native_nav_bake`, siloed `native_fire_weapon` / `native_shooter_step`, GPU rendering.
- **Cannot do today:**
  1. Bind `native_fire_weapon` ballistics/raycasts to `UnifiedScene` enemy/player hitboxes and health components.
  2. Tick navmesh pathfollowing + combat AI opponents in `sim_step` so bots navigate around cover and fire at the player.
  3. Health, elimination counter, and timed respawn at `spawn_point` entities persisted in `.aether`.
  4. Third-person trailing camera following the possessed player entity.

### Brief 05 — Coliseum Slice Lite (Single-Player)
- **Can do today:** Multi-part greybox/imported arena geometry, GPU PBR/Vulkan rendering, `native_anim_editor` rig inspection, `native_audio_device` headless playback, siloed `native_chaos_destruction` and `native_behavior_tree` tick.
- **Cannot do today:**
  1. Everything blocking Brief 04, plus:
  2. Two-weapon inventory + weapon switch (`Digit1`/`Digit2`) in `sim_step`.
  3. Rigged player locomotion/aim/hit-reaction animation state machine driven by `sim_step`.
  4. Destructible set piece reacting to weapon hits in `sim_step` (fracture + navmesh recarve + collider removal).
  5. Behavior-tree AI ticking per opponent entity in `sim_step`.
  6. Spatialized audio cues and live HUD widgets bound to gameplay state and persisted in `.aether`.

---

## 4. Prioritized Engine Fixes Required to Unblock Pillar B
1. **Unify `UnifiedScene` and `ToolRuntime` on `native_load_aether` (P0 — unblocks reload testing for all 5 briefs):** Hydrate `ToolRuntime::world` (and physics/navmesh/scripts) from `UnifiedScene` inside `load_aether_cmd`, and remove the split-brain between `native_scene_graph`/`native_greybox` and `spawn`.
2. **Wire `native_script` (and/or `LogicGraph`) into `sim_step` + `.aether` serialization (P0 — unblocks Brief 01 & 02):** Expose real world bindings to the script VM (`get_pos`, `distance`, `despawn`, `set_solid`, `set_tag`, `key_down`, `set_state`, `get_state`), tick active scripts on every `sim_step`, and serialize attached scripts inside `.aether`.
3. **Add solid collider & character controller physics to `drive_pawn` / `sim_step` (P0 — unblocks Brief 01 & 03):** Solid walls/closed doors must block movement; rigid-body crates/bridges must support box colliders, stacking, toppling, and player traversal.
4. **Wire combat, navmesh AI, destruction, audio, and HUD into `sim_step` + `.aether` (P1 — unblocks Brief 04 & 05):** Connect `shooter`, `rerecast_nav`, `behavior_tree`, `chaos_destruction`, `audio`, and `ui_hud` to real `UnifiedScene` entities rather than isolated host-side structs.
5. **Delete `*_latch` / `*_seal` / `*_card` stub tools and keyword-template `boot_playable` / `run_plan` (P1 — Master Plan Law 8 & Phase 0 item 4).**

---

## 5. Switching the Checker to `playtest_run`, `capture_frame`, and `query_screen`

`bench/b2p/checker.py` talks ONLY to the abstract `PlaytestBackend` interface in `bench/b2p/playtest_backend.py`. When the sibling session lands `playtest_run`, `capture_frame`, and `query_screen` in `aether-host`, add a `PlaytestToolsBackend(PlaytestBackend)` adapter mapping:

| `PlaytestBackend` Method | Today (`CurrentHostBackend`) | Future (`PlaytestToolsBackend`) | Required Engine Contract |
|---|---|---|---|
| `run_scripted_input(steps, goal_tag, goal_radius)` | Loops `set_control_mode`, `inject_key`, `sim_step`, `native_physics_step`, `native_fire_weapon`, `observe`, `check_goal`, `bb_get` over HTTP | Single deterministic call to `playtest_run({scene_path, steps, assertions})` | Must execute inside a clean simulation reset, return `world_hash_before`, `world_hash_after`, `entities_before`, `entities_after`, `player_moved_m`, `state_flags`, `won`, `lost`, and `step_errors` derived strictly from real simulation state (never from driver-set blackboard shortcuts). |
| `capture_frame(out_path)` | `native_capture_png({frames: 1, path})` | `capture_frame({path, camera, include_depth, include_object_ids})` | Must render from the live GPU scene (no blank/stub PNGs) and return dimensions + frame time. |
| `query_screen(query)` | Returns `supported=False` honestly | `query_screen({entities, tags, bounds})` | Must project live rendered entities through the active camera and return on-screen visibility/coverage so the checker can assert required landmarks, keys, enemies, and HUD elements are actually visible. |
