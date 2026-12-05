# Implementing ScriptWorld

Implement `aether_core::script_api::ScriptWorld` on the simulation's script-facing world adapter. The
adapter runs on the simulation thread and borrows the active world for one script call. Entities use
the canonical 64-bit `EntityId`, and transforms use the document's local TRS. Use deterministic
iteration and dispatch order for the same initial state and simulation inputs.

| Methods | Runtime behavior |
| --- | --- |
| `entity_exists`, `find_entity`, `entities_with_tag` | Check liveness, return the lowest live ID with the exact name, and return live tag matches in ascending ID order. Treat a stale ID as missing. |
| `transform`, `set_transform`, `translate` | Read and write local TRS, with XYZW quaternion order. Call `validate_transform` before writing. Reject non-finite components and degenerate rotations. Normalize the quaternion if required by the underlying representation. Translation adds to the current local translation. |
| `read_field`, `write_field` | Expose only registered script-visible component fields. Resolve component and field names exactly. Return a `WorldError` for missing entities, missing fields, or type mismatches. Preserve integer and entity identity without lossy numeric conversion. Writes must validate before mutation. |
| `spawn`, `despawn` | Resolve an existing prefab or entity definition by ID and validate TRS. Return a live ID on successful spawn. Do not reuse stale handles for unrelated entities. Despawn removes subscriptions, timers, and pending deliveries for the ID. A hook can despawn its own entity, so the runtime must defer script instance disposal until the active hook returns. |
| `raycast`, `overlap` | Query simulation collision geometry. A ray uses a finite origin, a nonzero direction normalized by the adapter, and a finite, nonnegative length. Return the nearest hit with world-space position, normal, and distance, breaking ties by entity ID. A spherical overlap uses a finite center and finite, nonnegative radius and returns unique IDs in ascending order. |
| `listen`, `emit` | Register exact-name subscriptions per live recipient. Repeated registrations are idempotent. Queue one delivery per subscribed live entity in ascending ID order. Use a bounded queue and fail atomically if a broadcast would overflow. Keep events FIFO and drain a bounded snapshot before calling hooks so emissions during delivery wait for the next pump. Skip stale recipients. |
| `set_timer`, `cancel_timer` | Schedule in positive simulation ticks relative to the current tick. Deliver directly to the timer owner using the requested event name and a timer ID as the integer payload. Fire once or repeat on the same tick interval. Order simultaneously due timers by ascending ID. Only the owner can cancel a timer. Bound active timers so all of them can fit into an empty delivery queue if due together. If other deliveries would fill the queue, apply backpressure before advancing the timer clock. |
| `clear_script_schedule` | Remove the entity's script subscriptions, timers, and pending script deliveries. This operation is idempotent and must accept a stale ID. The backend calls it on detachment or failed startup. |
| `game_var`, `set_game_var` | Store typed values in the current simulation session. Missing reads are nil and writing nil removes a key. Keep game variables separate from script-local state and visual graph-local numeric variables. |
| `input_action` | Return the named action value from the current simulation input snapshot for the entity. Inactive or unbound actions return zero. |
| `log` | Route the message to engine diagnostics with the emitting entity. Bound the retained output. |
| `random` | Consume the world-owned seeded stream and return a finite value in `[0, 1)`. Include the state of that stream in any snapshot used for replay. |
| `apply_impulse`, `play_sound`, `set_weather` | Apply a finite impulse to a live entity or resolve and send the named sound or weather preset through the simulation. These are also existing LogicGraph actions. |

`WorldError` is returned to the calling script. Keep world resources bounded independently of any
VM's heap limit, including pending deliveries, timers, variables, structural operations, and logs.
Script calls are synchronous. A later script error does not roll back completed world operations.

The runtime owns simulation tick scheduling, the delivery queue, and lifecycle reconciliation. Attach
scripts to live entities, start them after attachment, and pass the simulation delta to their tick
hooks. Deliver events to the addressed instance. On externally initiated removal run its destroy
hook while the entity is still available, then release the instance and entity. For self-despawn the
destroy hook runs after the active call and must tolerate the entity no longer being available.
Discard a delivery snapshot before replacing instances at a tick boundary so an event that has been
dequeued for a detached script cannot be delivered to a different script on the same entity.

Load sources with `ScriptProject::from_directory` and construct one `LuauRuntime` per simulation.
Call `attach` and `start` for each scripted entity. Use `tick_all` or `tick` for the current
simulation step, `event` for each world-owned delivery, and `destroy` for a live entity's
detachment. Pass script watcher updates to `reload_file` with the new source and project-relative
path. A reload error leaves the previous code in service. Use `LogicGraph::compile_bytecode` with a
`ScriptVm` and `ScriptWorldHost` for graph-driven entities.

Luau charges the instruction limit at VM interrupt checkpoints across the active callback and any
required modules it executes. Native library operations may run between checkpoints. A memory error
with no Lua traceback reports the hook's definition line. Deterministic replay depends on a
deterministic `ScriptWorld` and scripts that avoid depending on traversal order of tables with
reference-valued keys.

`script_api::test_world::TestWorld` provides deterministic sphere queries, an explicit tick/pump
sequence, and definition catalogs for tests. It is a fixture for the contract and uses simple
spherical collision geometry.

## The live implementation

`aether_core::script_api::SimScriptWorld` implements this contract over `UnifiedScene`,
`ParryPhysicsWorld` and `SimRuntimeState`. The player, the host and playtests all reach it through
`sim::step_sim_tick`; `GameplayRuntime` (`script_api/gameplay.rs`) owns the `LuauRuntime`, attaches
scripts to entities, and drives the lifecycle. Where it makes a choice the contract leaves open:

- `despawn` is deferred. The entity reads as missing to scripts immediately, `on_destroy` runs while
  its data is still readable, and the entity, its children and its physics bodies are removed (or
  returned to the pool) when the runtime next settles. A hook calling `despawn` on itself finishes
  normally.
- `raycast` skips non-solid bodies and reports entity id `0` for geometry with no entity. `overlap`
  considers entity bodies and the player's virtual box.
- `emit` queues deliveries in ascending subscriber id order. At most 8 delivery rounds run per tick.
- Timers count simulation ticks of the script world (one per `step_sim_tick`).
- `input_action` reads the local player's input for every entity.
- `read_field` and `write_field` expose `health.current`, `health.max`, `entity.visible`,
  `entity.name`, `light.intensity`, `audio.volume`, `audio.pitch`, `audio.looping` and
  `vars.<name>`.
- Timers, listeners and queued events are not part of `PersistedSimState`: loading a saved game
  re-attaches scripts and runs `on_start` again.

Systems written in Rust use the same world through `SystemContext::world()`; see `SYSTEMS.md`.
