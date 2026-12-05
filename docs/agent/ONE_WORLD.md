# One World Architecture (`UnifiedScene` + Single Deterministic Tick)

## 1. Authoritative World Owner

**Decision:** **`UnifiedScene`** (`crates/aether-core/src/world_doc.rs`) is the **single authoritative owner** of all world state: entities, hierarchy, transforms, tags, meshes, materials, lights, cameras, physics colliders and solid/trigger flags, greybox brushes, attached scripts and their live variables, logic graphs, navmesh bake configuration, game variables, declared player speed, and ground-plane configuration.

**Role of `ToolRuntime::world` (`crates/aether-agent/src/world.rs`):**
- Inside `aether-host`, `ToolRuntime::world` is a **synchronized 1:1 projection/view** of `UnifiedScene` where every non-root `UnifiedEntity` is projected with the exact same numeric ID (`runtime_id == entity_id.0 as i32`), name, tags, transform, and material preset.
- `ToolRuntime::world` is kept in `aether-agent` so standalone `aether-agent` unit tests and benchmarks continue to compile and pass without large diffs to `catalog.rs` or `dispatch.rs` (avoiding merge conflicts with concurrent stub-tool cleanup).

### Why `UnifiedScene` instead of `ToolRuntime::world`
1. `UnifiedScene` already owns the complete component model (`Transform` with full 3D translation/quaternion/scale, `MeshRef`, `MaterialGraphDef`, `LightDef`, `CameraDef`, `PhysicsComponentRef`, `NavAgentRef`, `AudioSourceRef`, `ScriptComponentRef`, `WeatherState`, `NarrativeState`, transactional `UndoStack`, and diffable `.aether` text serialization).
2. `aether-player`, `aether-studio`, the GPU renderer (`UnifiedBridge::sync_to_renderer`), the agent perception tools (`capture_frame`, `capture_buffers`, `query_screen`, `pick`), and `playtest_run` already read directly from `UnifiedScene`.
3. `ToolRuntime::world` only stores flat `(id, name, tags, x, y, z, yaw, scale)` and cannot represent greybox meshes, lights, colliders, scripts, or materials.

### Single-World Invariants
- Every tool that creates, moves, tags, or removes an entity (`spawn`, `set_transform`, `despawn`, `set_material`, `native_greybox`, `native_scene_graph`, scripts, logic graph) acts on `UnifiedScene` first and projects the result into `ToolRuntime::world` and `EditorState`.
- `observe`, `native_scene_graph(inspect)`, the GPU renderer, `capture_frame`, `query_screen`, and `playtest_run` all see the same entities with the same IDs.
- `native_load_aether` restores `UnifiedScene` and immediately hydrates `ToolRuntime::world`, `ToolRuntime::blackboard`, `ScriptVm`, `EditorState::blueprint`, `greybox_brushes` (+ GPU mesh cache), `ParryPhysicsWorld`, `point_lights`, and `rerecast_nav` so a fresh process after reload has the exact state and world hash of the live session that saved it.

---

## 2. Single Deterministic Tick (`aether_core::sim::step_sim_tick`)

`sim_step` (in `aether-host`), `playtest_run` / `playtest_replay` (in `aether-core::playtest` and `aether-host::agent_playtest`), and `aether-player` interactive/smoke playback all execute the **exact same function**: `aether_core::sim::step_sim_tick` driven by a fixed-timestep accumulator (`SimRuntimeState.accumulator`, `FIXED_DT = 1.0 / 60.0` s) that runs whole `FIXED_DT` ticks and carries any sub-tick remainder across calls (with `aether-player` interpolating render transforms between ticks using `accumulator / FIXED_DT`).

### Fixed Execution Order per Tick
1. **Input**: Resolve active player entity (possessed entity, explicit override, or `player` tag), capture held keys (`BTreeSet<String>`), movement axis, yaw, jump, control mode, and any timeline events. Ensure `ParryPhysicsWorld` is synchronized with `UnifiedScene`.
2. **Scripts and Logic Graph**:
   - Synchronize `UnifiedScene::scripts` with compiled bytecode VMs, preserving live variables across hot-reload and save/load.
   - Fire `LogicTrigger::BeginPlay` once per script (persisted via `begin_play_ran` so mid-game save/load does not reset state), then `LogicTrigger::Tick` and active `LogicTrigger::InputAction(key)` using `WorldScriptHost` bound directly to `&mut UnifiedScene`, `&mut ParryPhysicsWorld`, and `&mut SimRng`.
   - Execute `UnifiedScene::logic_graph` against the same shared `game_vars` and apply emitted `LogicAction`s directly to `UnifiedScene` and `ParryPhysicsWorld`.
   - Propagate transforms and collider solid-state changes immediately so Stage 3 sees script-opened doors on the same tick.
3. **Character Controller and Physics (Single `ParryPhysicsWorld`)**:
   - Step character movement using the scene's declared `player_speed` (never a hardcoded constant) and swept micro-step collision resolution (`<= 0.10 m` per micro-step) against `ParryPhysicsWorld` (`parry3d::query::contact` + downward floor support raycasts, never hardcoded `y = 0`).
   - Step dynamic rigid bodies (including bridged `enable_physics`/`impulse` spheres) in the same `ParryPhysicsWorld::step(dt)` and write updated transforms back to `UnifiedScene`.
   - `sim_step` steps **only** `ParryPhysicsWorld`; `ToolRuntime`'s legacy `SoaStore` sphere stepper is not stepped alongside it.
4. **Gameplay State**:
   - Apply explicit damage/heal/custom events and built-in spatial rules (fall-kill, hazards, health pickups, triggers; proximity goal win only when no scene scripts own win/lose rules).
   - Mirror win/lose/counter state into `UnifiedScene::game_vars`, propagate transforms, and advance deterministic tick/elapsed counters.
5. **Renderer and View Sync** (in `aether-host`):
   - Sync `UnifiedScene` to `ToolRuntime::world`, `ToolRuntime::blackboard`, `EditorState`, and the GPU renderer (`UnifiedBridge::sync_to_renderer`).

### Determinism Guarantees
- All entity, tag, variable, and input iterations use `BTreeMap` / `BTreeSet` / ascending `EntityId` order.
- A deterministic `SimRng` (SplitMix64) seeded from `seed` feeds script `rand()` / `rand_range(lo, hi)` calls.
- No wall-clock values or hash-map iteration order enter simulation state or world hashes.

---

## 3. Script World Bindings (`WorldScriptHost`)

Scripts and logic graphs share direct bindings to `UnifiedScene`, `ParryPhysicsWorld`, `SimInput`, `SimRng`, and `UnifiedScene::game_vars`:
- **Entity query:** `find_entity`, `count_tagged`, `nth_tagged`, `entity_exists`, `has_tag`, `add_tag`, `remove_tag`, `get_x`, `get_y`, `get_z`, `distance`, `distance_xz`, `overlap`, `nearest_tagged`
- **Input & timing & RNG:** `key_down`, `dt`, `rand`, `rand_range`
- **Player & health:** `get_player_speed`, `set_player_speed`, `get_health`, `set_health`, `damage`
- **Game variables:** `get_var`, `set_var` (typed `Bool` / `Number` / `Str` mirrored to `bb_get`)
- **World & collider mutation:** `despawn`, `deactivate`, `set_active`, `set_solid`, `is_solid`, `set_pos`, `move_entity`, `set_transform`, `move_toward`, `apply_impulse`
- **Outcome & events:** `set_win`, `set_lose`, `emit_event`, `play_sound`, `set_weather`, `spawn_prefab`

---

## 4. `.aether` Full Round-Trip Persistence

`UnifiedScene::to_aether_text` and `UnifiedScene::from_aether_text` persist:
- Entities, transforms, tags, materials, meshes, lights, cameras, `health` / `max_health`, and `physics` (including collider shape, half-extents, radius, mass, body type, and `is_trigger` solid/passable state).
- Canonical `# aether_runtime_v1 <json>` trailer containing:
  - `scripts` (`id`, `source`, `enabled`, live `vars`, `begin_play_ran`)
  - `logic_graph` (nodes, edges, default vars)
  - `game_vars` (typed `Bool` / `Number` / `Str`)
  - `point_lights` (position, optional spot direction/cone, color, intensity, radius, cast_shadows)
  - `greybox_brushes` (rebuilt into GPU mesh cache and `ParryPhysicsWorld` on load)
  - `nav_bake_config` (automatically re-baked into `RerecastNavMesh` on load)
  - `player_speed` and `ground_plane_y`
- All persisted fields participate in `UnifiedScene::deterministic_world_hash()`, so saving and loading in a fresh process preserves the exact world hash.
