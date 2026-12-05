# Parity: script (WP1, one gameplay script runtime in the player)

Branch `wp/script`. Every scripted entity in a scene now runs through one runtime
(`GameplayRuntime`, `crates/aether-core/src/script_api/gameplay.rs`) driven by `step_sim_tick`, which
the shipped player calls every frame (`crates/aether-player/src/scene_runtime.rs`,
`RuntimeState::step_with_input`).

## Status per id

| id | status | evidence |
| --- | --- | --- |
| `game.luau_runtime` | real | Shared-state Luau engine `script_luau/mod.rs` (`Engine`, `Session`, `tick_batch`, `event_batch`); live world `script_api/sim_world.rs` (`impl ScriptWorld for SimScriptWorld`, line 587); stages in `sim.rs` (lines 1243, 1408, 1707). Tests: `gameplay_runtime.rs` (all 17), `aether-player/tests/player_scripts.rs`, 15 existing `script_luau::tests`. Errors carry `file:line` and park only the failing script (`script_errors_are_located_parked_and_never_fail_the_tick`, `runaway_script_is_stopped_by_the_budget_without_hurting_neighbours`). Hot reload: `editing_a_script_file_hot_reloads_it_and_keeps_state`, `script_missing_at_start_attaches_once_the_file_appears`. |
| `game.timers` | real, not persisted | Tick-based timers with repeat and cancel, die with their owner: `timers_fire_in_ticks_repeat_cancel_and_die_with_their_owner`. Left: timers are not stored in `PersistedSimState` (`world_doc.rs`, not owned here), so a loaded save restarts scripts and timers. |
| `game.spawning_pooling` | real | `SimScriptWorld::spawn`, pool free lists (`pooled` tag or `enable_pooling`), `flush_despawns` (sim_world.rs:495). Tests: `spawned_prefab_gets_its_script_this_tick_and_pooled_prefabs_are_recycled`, `unpooled_prefab_is_deleted_on_despawn`, `legacy_spawn_prefab_actions_are_no_longer_dropped`, `systems_spawn_and_despawn_through_the_same_world_as_scripts`. |
| `game.triggers_overlap` | real, no filters | `physics_events.rs` computes begin/end pairs from `ParryPhysicsWorld` bodies; `dispatch_overlaps` (sim_world.rs:538) delivers `overlap_begin`/`overlap_end` to both entities. Test: `overlap_begin_and_end_come_from_the_physics_world_to_both_sides`. Left: collision channels and layer filters. |
| `game.object_lifecycle` | real | `on_start` once, `on_tick` each frame, `on_destroy` while the entity is still readable, then removal: `lifecycle_start_once_tick_every_frame_destroy_on_despawn`. |
| `game.delegates_events` | real | Ordered delivery, payloads, bounded cascades (8 rounds per tick, remainder carries): `events_reach_listeners_in_entity_order_with_payloads_and_cascades_are_bounded`. |
| `game.script_vm` | partial | The legacy `scene.scripts` VM is kept as deprecated and still runs; its `SpawnPrefab` actions now spawn (`legacy_spawn_prefab_actions_are_no_longer_dropped`). Left: no overlap or named-event dispatch to VM scripts, VM not removed. |
| `req.typed_scripting` | partial | Typed API generated from the live bindings: `docs/scripting/API.md`, `assets/scripting/aether.d.luau`, checked by `script_api::generate::tests::checked_in_api_matches_all_runtime_bindings`. Left: no debugger or language server. |

System registration hook: `GameplayRuntime::register_system` (gameplay.rs:325), four phases, documented in
`docs/scripting/SYSTEMS.md`; test `systems_run_in_phase_then_order_then_registration_order_around_scripts`.

## Measured numbers

Release build, a busy shared machine (other cargo jobs running), 10,000 scripted entities through the real
`step_sim_tick`. Reproduce:

```text
cargo run --release -p aether-core --example script_throughput --offline --locked
```

| case | result |
| --- | --- |
| counter script (one table increment per tick) | 8.88 ms/frame mean, p95 15.4 ms, 887 ns per script tick (old per-entity-state design: 4763 ns) |
| first tick, attach plus `on_start` for 10,000 scripts | 406 ms |
| shared Luau heap, 10,000 instances | 21.1 MiB |
| mover (`get_transform` + `set_transform` each tick) | 112.8 ms/frame mean, 11.3 us per script tick: over the 16.7 ms budget, see below |
| spawn churn, 500 spawners, unpooled | 12.9 ms/frame, 32,500 spawned, 0 reused |
| spawn churn, 500 spawners, pooled | 11.2 ms/frame, 1,000 spawned, 31,500 reused |
| hot reload of one file shared by 10,000 instances | 337.9 ms, state kept for all 10,000 |
| hot reload of one file (single instance, debug test) | 546 us, state kept |

Not met: transform get/set passes through the generic `Value` map in `script_api/bindings.rs` and costs
about 11 us per call pair. Ten thousand movers per frame do not fit in 16.7 ms. A direct vector/quaternion
path in the Luau marshalling is the fix and is not done.

## Other gaps

- Packaging `.luau` files into paks is the cook step (WP9). Routes today: a script folder
  (`AETHER_SCRIPTS_DIR`, default the scene folder) or `RuntimeState::add_script_source`.
- Studio play-in-editor (`aether-studio/src/pie.rs`) still runs its own VM, not `GameplayRuntime`.
- `ParryPhysicsWorld::set_entity_position` scans all bodies, so moving many physics-bearing entities scales
  with body count. `find_entity` and `entities_with_tag` are linear.
- `input_action` reads the local player's input for any entity.
