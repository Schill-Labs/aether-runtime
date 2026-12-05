# Registering game systems into the simulation tick

Game logic written in Rust (AI, abilities, audio, anything that is not a per-entity script) plugs
into the same fixed-step tick as Luau scripts through one registry. It runs in a defined slot,
in a defined order, against the same world scripts see, and it cannot crash the tick.

The registry lives in `SimRuntimeState::gameplay` (`aether_core::script_api::GameplayRuntime`).
Register before the first tick. In the player that is `RuntimeState::sim_state.gameplay`.

```rust
use aether_core::script_api::{SystemContext, SystemPhase};

runtime.sim_state.gameplay.register_system(
    "ai.perception",          // unique, shown in diagnostics
    SystemPhase::PreScripts,  // which slot of the tick
    0,                        // order inside the slot (ascending), ties by registration order
    |ctx: &mut SystemContext<'_>| {
        // read ctx.scene / ctx.parry, queue work through ctx.world()
        Ok(())                // Err("message") is reported, the tick continues
    },
)?;
```

A system is any `FnMut(&mut SystemContext) -> Result<(), String> + Send`, or a type that
implements `SimSystem`. Use a struct when the system owns state; the registry keeps it for the life
of the simulation. `unregister_system(name)` removes one and `system_order()` lists the schedule.

## The tick

`step_sim_tick` runs these stages in order, once per `FIXED_DT` (1/60 s):

| # | Stage | What runs |
| --- | --- | --- |
| 1 | Input and sync | Physics world rebuilt from the scene when marked dirty. |
| 2a | `SystemPhase::PreScripts` | Systems. Gather inputs for gameplay: perception, ability input, blackboard updates. |
| 2b | Scripts | New script components attach and `on_start` runs. Due timers fire. `on_tick(dt)` runs for every script in ascending entity id order. Queued events are delivered in rounds. Despawns requested so far run `on_destroy` and remove the entities. |
| 2c | `SystemPhase::PostScripts` | Systems. Act on decisions: behaviour trees, ability effects, movement requests. |
| 3 | Character controller and physics | The player sweep, then one `ParryPhysicsWorld::step`. |
| 3b | Overlaps | Trigger overlap begin and end events are produced from the physics world and delivered to scripts. |
| 3c | `SystemPhase::PostPhysics` | Systems. React to where things ended up: damage from contacts, stimuli, hit reactions. |
| 4 | Gameplay state | Damage and heal requests, fall kill, hazards, pickups, win and lose. |
| 5 | `SystemPhase::Late` | Systems. Bookkeeping and presentation hooks: audio mixing requests, UI model updates. |
| 6 | Propagate transforms | World matrices are rebuilt from local transforms. |

After each phase the runtime settles pending work: scripts of entities spawned by its systems
start, entities they despawned get `on_destroy` and are removed, and queued events are delivered
(within the per-tick delivery budget). Within one phase a spawn or despawn takes effect for the next
system only as far as the scene itself: the entity exists (or is marked dying) but its script
lifecycle has not run yet.

The order is the contract. It does not depend on wall-clock time, thread scheduling or hash
iteration, so a replay with the same seed and inputs produces the same world. Keep systems
deterministic too: draw randomness from `ctx.rt.rng`, not from the OS, and iterate scene maps in
their natural (ascending id) order.

## What a system can touch

```rust
pub struct SystemContext<'a> {
    pub scene: &'a mut UnifiedScene,
    pub parry: &'a mut ParryPhysicsWorld,
    pub rt: &'a mut SimRuntimeState,   // rng, events, outcome; `rt.gameplay` is empty while a system runs
    pub state: &'a mut GameplayState,  // timers, event queue, diagnostics, pools, this tick's actions
    pub input: &'a SimInput,
    pub dt: f32,
    pub phase: SystemPhase,
}
```

`ctx.world()` returns the same `ScriptWorld` implementation scripts use (`SimScriptWorld`). Use it
to spawn, despawn, emit events, set timers, raycast and overlap-test exactly as a script would, so
a system and a script can never disagree about the world:

```rust
use aether_core::script_api::{DefinitionKind, ScriptWorld, Value};

let mut world = ctx.world();
let bolt = world.spawn(DefinitionKind::Prefab, "bolt", transform)?;   // script starts this tick
world.emit("damage_dealt", Value::Integer(12))?;                      // scripts listening get it
world.despawn(old_bolt)?;                                             // on_destroy, then removed
```

Useful state on `ctx.state` (`GameplayState`):

- `emitted_this_tick()` returns the events scripts and systems emitted so far this tick, in order, so a
  Rust system can observe an event without being an entity. `send(entity, name, payload)` queues
  one for a single entity.
- `actions` collects `PlaySound` and `SetWeather` requests made by scripts. The host forwards them
  through `SimStepReport::emitted_actions`.
- `report(ScriptDiagnostic)` records a problem with a source location.
- `register_definition(name, template)` adds an entity template that scripts spawn with
  `aether.spawn_definition(name, transform)`.
- `enable_pooling(name)` recycles a prefab or definition through a free list.

## Failure behaviour

- A system that returns `Err` is reported (`ScriptDiagnostic` with `kind = "System"`, a
  `script_error` sim event, and stderr) and the tick continues with the next system.
- A script error parks only that script, never the tick (see `docs/scripting/API.md`).
- A panic inside a system is a bug and still unwinds. Return `Err` for recoverable problems.
- `SimStepReport::script_errors` counts problems per tick.

## Lifetime and cloning

- `SimRuntimeState::reset(seed)` clears world state (scripts, timers, events) and keeps the
  registered systems and the script folder.
- Cloning a `SimRuntimeState` keeps the registered systems (shared with the original) and starts
  with no script instances: they re-attach and run `on_start` on the first tick of the clone. Do
  not clone a state that must keep running scripts.
- Replacing the scene (`RuntimeState::replace_scene`) drops script instances so they re-attach to
  the new scene's entities.

## Rules for packages that build on this

1. Register through `gameplay.register_system`; do not add stages to `step_sim_tick`.
2. Put new per-entity data in components or in your own system state keyed by `EntityId`. Remove it
   when the entity goes: listen for the despawn by checking `ctx.scene.entities` each tick, or have
   scripts emit an event.
3. Prefer `ctx.world()` over reaching into `ctx.scene` for anything scripts can also do. It keeps
   physics bodies, pooling and script lifecycles consistent.
4. Choose an `order` with room on both sides (multiples of 10) so another package can slot in
   between.

## Systems registered by the engine

| Name | Phase | Order | What it does |
| --- | --- | --- | --- |
| `anim.authored` | `PostPhysics` | 50 | `aether_core::anim_runtime::AnimRuntime`. Ticks every authored character (animation graph plus skinned model) on worker threads, applies the yaw-only root motion delta to the entity transform, and emits `anim.notify` events (payload: entity, name, payload, source, kind). Register with `AnimRuntime::register(&mut gameplay)`. |
