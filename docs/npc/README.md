# Aether NPC Behavior (`crates/aether-npc`)

Pure-Rust, deterministic AAA NPC decision-making and sensory perception crate:

- **Behavior Trees (`bt`)** with typed-key **Blackboards (`blackboard`)**, Unreal-style observer aborts, generic action/condition registry, and deterministic execution traces/hashes.
- **Utility AI (`utility`)** implementing Dave Mark's Infinite Axis Utility System (IAUS) with response curves, compensation factor, inertia/commitment hysteresis, seeded weighted random selection, and full debug score breakdowns.
- **Multi-Sense Perception (`perception`)** covering sight (central & peripheral cones, range hysteresis, abstract `RaycastProvider` line-of-sight), hearing (loudness + linear/inverse-square falloff), damage, touch, team affiliation, stimulus aging/forgetting, last-known position memory, and tiered awareness (`unaware` / `suspicious` / `alerted`).
- **Versioned JSON Formats & `aether-diag` Validation (`format`)** with coded `AE-NPC-*` diagnostics and debugger text dumps.

Sample assets live in [`docs/npc/samples/`](./samples/):

- [`guard_behavior_tree.json`](./samples/guard_behavior_tree.json)
- [`guard_utility_set.json`](./samples/guard_utility_set.json)
- [`npc_profile.json`](./samples/npc_profile.json)

---

## Relationship to Existing Engine AI Code

`aether-npc` is intentionally a standalone, lean workspace crate (`serde`, `serde_json`, `aether-diag` only — no GPU, physics, or audio crates) so games, headless servers, editors, and test harnesses can drive thousands of NPCs deterministically without pulling in heavy subsystems:

| Existing module | Role | How `aether-npc` complements it |
|---|---|---|
| `aether-core::character_ai` | Early prototype coupling FACS morphs, skeletal state machine, and minimal `HashMap` BT/Utility/Perception | `aether-npc` replaces the prototype's non-deterministic maps and stateless leaves with flat-arena BTs, observer aborts, typed blackboards, commitment/inertia, weighted random, damage/touch senses, JSON validation, and traces. |
| `aether-core::creature_ai` | Domain-specific creature pack locomotion, sector carving, and weather-coupled senses | `aether-npc` provides general-purpose human/stealth/combat NPC decision-making; `creature_ai` can remain specialized or adopt `aether-npc` traits via adapters. |
| `aether-core::nav` (`rerecast` / `polyanya`) | Navmesh pathfinding and local avoidance | Movement leaf actions in `ActionRegistry<C>` read `perception.last_known_pos` from `Blackboard` and drive `nav` path followers on the game context `C`. |
| `aether-core::quest_world` | Host-authoritative quest flags and encounter Director | `quest_world` explicitly leaves NPC memory and brain logic to the AI system (`docs/quests/README.md`). `aether-npc` fills that runtime role cleanly. |
| `aether-agent` | MCP / LLM agent protocol and playable latches | `aether-agent` drives tool-level engine automation; `aether-npc` drives in-world game NPC brains. |

---

## AAA Practice Adopted

1. **Unreal Engine 5 Behavior Trees — Observer Aborts & Immutable Shared Assets**
   - *Source:* Epic Games UE5 Behavior Tree documentation (`UBehaviorTreeComponent`, `EBTFlowAbortMode`: `None`, `Self`, `LowerPriority`, `Both`; `UBTDecorator_Blackboard`, `UBTDecorator_Cooldown`).
   - *Adopted in `aether-npc`:* Tree topology compiles once into a flat pre-order arena (`BehaviorTree`) shared across any number of lightweight per-NPC `BtInstance` runtimes. Left-to-right sibling order defines strict priority (`NodeId(0..N)`). Guards (`BlackboardGuard`, `Condition`) carry explicit `AbortMode::{None, SelfBranch, LowerPriority, Both}` so higher-priority branches preempt lower-priority running tasks (`LowerPriority`) and active branches self-terminate immediately when preconditions turn false (`SelfBranch`), falling through to lower-priority branches on the same tick with zero dead frames. Cooldown timers persist across aborts. Stacked leading guards and cooldowns are validated together before preempting so a branch on cooldown never spuriously cancels a running patrol.
2. **BehaviorTree.CPP — Deterministic Tick Flow & Cascading `halt()` / `on_abort` Semantics**
   - *Source:* Davide Faconti, *BehaviorTree.CPP* v3/v4 architecture (`ParallelNode` M-of-N thresholds and explicit `halt()` propagation).
   - *Adopted in `aether-npc`:* Rather than wall-clock threads or event delegates that can reorder across runs, execution is strictly tick-driven with explicit `dt`. `Parallel` supports `N` children with `RequireAll`, `RequireOne`, and `Threshold { success_threshold, failure_threshold }`. Whenever a parallel node reaches a terminal policy outcome, a `Timeout` expires, or an observer abort triggers, `abort_subtree` recursively unwinds active descendants and invokes `ActionHandler::on_abort` cleanly on every interrupted running leaf. `Repeater` executes at most one completed iteration per tick to guarantee bounded $O(|V|)$ per-tick work even for infinite repeaters.
3. **Dave Mark's Infinite Axis Utility System (IAUS)**
   - *Source:* Dave Mark & Mike Lewis, *Building a Better Centaur: AI at Massive Scale* (GDC AI Summit 2015, *Guild Wars 2*) and Dave Mark, *Behavioral Mathematics for Game AI* (2009 / GDC 2010).
   - *Adopted in `aether-npc`:* Each action combines normalized `[0, 1]` consideration curves (`Linear`, `Quadratic`, `Logistic`, `PiecewiseLinear`) multiplicatively so any `0.0` axis acts as a hard veto. To eliminate the multi-axis product penalty ($0.8^3 = 0.512 < 0.65$), `apply_compensation` applies Dave Mark's compensation factor:
     $$\text{mod} = 1 - \frac{1}{n}, \quad \text{makeup} = (1 - P) \cdot \text{mod}, \quad S = P + \text{makeup} \cdot P$$
     To prevent frame-to-frame flip-flopping, actions support additive `inertia_bonus` (applied only when active and non-vetoed) and `min_commitment_secs` (with optional `commitment_override_margin` for emergency interrupts), plus seeded `WeightedRandom` selection (`top_k`, `temperature`, `min_score`) using a reproducible SplitMix64 `DeterministicRng`.
4. **Unreal AI Perception & AAA Stealth Detection Ladders**
   - *Source:* Epic Games UE5 `UAIPerceptionComponent` (`UAISense_Sight`, `UAISense_Hearing`, `UAISense_Damage`, `UAISense_Touch`, `FAISenseAffiliationFilter`, `LoseSightRadius`, `MaxAge`) and stealth detection gauge architectures documented in *Splinter Cell* / *The Last of Us* GDC AI talks.
   - *Adopted in `aether-npc`:* Binary sense hits feed a continuous `[0, 1]` awareness gauge per entity with central vs. peripheral vision cones, `range` vs. `lose_sight_range` hysteresis, distance falloff, per-sense `max_age_secs`, configurable `decay_delay_secs` and `decay_rate_per_sec`, `Alerted` drop hysteresis (`alerted_drop_threshold`), last-known position memory retained after LOS breaks, and an abstract `RaycastProvider` trait decoupled from any physics backend.

---

## Core API Walkthrough

### 1. Blackboard (`aether_npc::blackboard`)

- Deterministic `BTreeMap` storage (never `HashMap`), rejecting `NaN` / infinite `f32` and `Vec3` values.
- Supports both compile-time typed keys (`TypedKey<T>`) for Rust code and JSON-declared schemas (`BlackboardKeyDecl`) enforced at write time.
- Tracks global and per-key mutation revisions (`revision()`, `changed_keys_since(rev)`).

```rust
use aether_npc::{Blackboard, TypedKey, Vec3};

const TARGET_POS: TypedKey<Vec3> = TypedKey::new("perception.last_known_pos");
const ALERTED: TypedKey<bool> = TypedKey::new("guard.alerted");

let mut bb = Blackboard::new();
bb.declare_typed(TARGET_POS, None)?;
bb.declare_typed(ALERTED, Some(false))?;
bb.set_typed(ALERTED, true)?;
```

### 2. Behavior Trees (`aether_npc::bt`)

| Node | Kind | Semantics |
|---|---|---|
| `Sequence` | Composite | Runs children left-to-right, resuming running child across ticks; earlier `LowerPriority` guards abort subsequent running steps if invalidated. |
| `Selector` | Composite | Runs children left-to-right until one succeeds; checks left siblings for `LowerPriority`/`Both` preemption before resuming a running child. |
| `Parallel` | Composite | Ticks all unfinished children per tick under `RequireAll`, `RequireOne`, or `Threshold`; aborts remaining running children on terminal result. |
| `Inverter` | Decorator | Flips `Success <-> Failure`; passes `Running` through. |
| `Repeater` | Decorator | Repeats `Some(n)` times or indefinitely (`None`), advancing at most one completed iteration per tick. |
| `Cooldown` | Decorator | Locks re-entry for `duration_secs` of simulation time (`OnSuccess` or `OnFinish`); timer persists across aborts. |
| `Timeout` | Decorator | Aborts a still-running child and returns `Failure` once elapsed time reaches `duration_secs`. |
| `Condition` | Decorator | Calls a registered `ConditionHandler<C>` predicate with `AbortMode`. |
| `BlackboardGuard` | Decorator | Evaluates a data-driven `BlackboardCondition` (`is_set`, `is_unset`, `is_true`, `is_false`, `eq`, `ne`, `lt`, `le`, `gt`, `ge`) with `AbortMode`. |
| `Action` | Leaf | Dispatches to `ActionRegistry<C>` with full `on_enter`, `tick`, `on_abort`, `on_exit` lifecycle hooks. |
| `CheckBlackboard` / `CheckCondition` | Leaf | Instant condition leaves without a child. |
| `Wait` | Leaf | Stays `Running` for `duration_secs` of simulation time, then returns `Success`. |

### 3. Utility AI (`aether_npc::utility`)

- Response curves: `Linear`, `Quadratic`, `Logistic`, `PiecewiseLinear`.
- Selection policies: `HighestScore` (ties broken deterministically by `weight` desc then `id` asc) and `WeightedRandom { top_k, temperature, min_score }` driven by `DeterministicRng`.
- `UtilityBrain::select(&mut self, &bb, dt)` returns a full `UtilityDecision` containing every consideration's raw input, normalized input, curve output, final score, raw product, compensation factor, compensated score, inertia applied, effective score, cooldown flag, and veto reason.

### 4. Perception (`aether_npc::perception`)

- Implement `RaycastProvider` for your physics world (or use `ClearRaycast` / `AabbRaycastWorld` for headless sims and tests).
- Call `perception.update(&input, &team_matrix, &raycaster, dt)` then `perception.sync_to_blackboard(observer_pos, &mut bb)`.
- Canonical blackboard keys written by `sync_to_blackboard`:
  - `perception.awareness_level` (`string`: `"unaware"` | `"suspicious"` | `"alerted"`)
  - `perception.awareness` (`float`: `0.0..=1.0`)
  - `perception.has_target` (`bool`)
  - `perception.target_visible` (`bool`)
  - `perception.target_entity` (`entity`, cleared when no target)
  - `perception.last_known_pos` (`vec3`, cleared when no target)
  - `perception.target_distance` (`float`)
  - `perception.heard_sound` (`bool`)
  - `perception.took_damage` (`bool`)
  - `perception.touched` (`bool`)

---

## JSON Data Formats & Diagnostics (`AE-NPC-*`)

All assets enforce `#[serde(deny_unknown_fields)]` and explicit schema identifiers:

- Behavior Tree: `"schema": "aether.npc.bt.v1"` (`parse_behavior_tree_json`, `compile_behavior_tree_json_with_registry`)
- Utility Set: `"schema": "aether.npc.utility.v1"` (`parse_utility_set_json`, `load_utility_set_json`)
- Perception Config: `"schema": "aether.npc.perception.v1"` (`parse_perception_json`, `load_perception_config_json`)
- Combined NPC Profile: `"schema": "aether.npc.profile.v1"` (`parse_npc_profile_json`)

Validation returns an `aether_diag::Report` using the registered `AE-NPC-*` catalog block in `crates/aether-diag/src/codes.rs`:

| Code | Severity | Meaning |
|---|---|---|
| `AE-NPC-0001` | error | JSON parse error |
| `AE-NPC-0002` | error | Unsupported or missing schema version |
| `AE-NPC-0101` | error | Empty composite (`sequence`/`selector`/`parallel` with no children) |
| `AE-NPC-0102` | error | Invalid parallel threshold (`0` or `> child count`) |
| `AE-NPC-0103` | error | Non-finite or non-positive duration (`cooldown`/`timeout`/`wait`) |
| `AE-NPC-0104` | error | Repeater `count` is `0` |
| `AE-NPC-0105` | error | Empty asset name, blackboard key, action name, or predicate name |
| `AE-NPC-0106` | error | Action or condition not found in `ActionRegistry` |
| `AE-NPC-0107` | error | Blackboard default or condition type mismatch / non-finite value |
| `AE-NPC-0108` | warning | Duplicate explicit behavior tree node name |
| `AE-NPC-0201` | error | Duplicate utility action id |
| `AE-NPC-0202` | error | Invalid weight, inertia, commitment, cooldown, `top_k`, `temperature`, or `min_score` |
| `AE-NPC-0203` | error | Consideration `min >= max` or non-finite bounds |
| `AE-NPC-0204` | error | Invalid response curve parameters or unsorted/out-of-range piecewise points |
| `AE-NPC-0205` | error | Utility action set has zero actions |
| `AE-NPC-0301` | error | Invalid perception sight/hearing/damage/touch/awareness parameters |

---

## Debugger & Tooling Dumps

Every major runtime exposes deterministic plain-text inspection and hashing for editor panels, headless verification, and regression tests:

- `BehaviorTree::dump_text()` and `BehaviorTree::dump_text_with_state(&instance)`
- `BtInstance::set_tracing(true)` -> `BtTrace::dump_text()`, `BtTrace::hash()`, `BtTrace::hash_hex()` (64-bit FNV-1a)
- `UtilityDecision::dump_text()`
- `PerceptionSystem::dump_text()`
- `Blackboard::dump_text()`

---

## Known Limits & Deliberate Scope Boundaries

- **No physics or navmesh coupling inside `aether-npc`:** Line-of-sight uses the abstract `RaycastProvider` trait and movement is implemented via registered actions so the crate stays pure-Rust and zero-overhead. Wiring `parry3d` raycasts and `aether-core::nav` followers belongs in the game/host integration layer.
- **No Environment Query System (EQS) or tactical cover generator yet:** Spatial cover/flank scoring is intentionally out of scope here; EQS queries can write candidate positions onto the `Blackboard` for `aether-npc` to consume.
- **No shared squad blackboard or sub-tree file includes yet:** Each `BtInstance` owns its local `Blackboard`; squad callouts/alert sharing can be bridged by copying squad keys in the host simulation loop before ticking each NPC.
- **No automatic hot-reload or MCP/host commands wired in this branch:** Host MCP tool proposals (`npc_validate`, `npc_step`, `npc_trace`, `npc_utility_eval`, `npc_perception_step`) are documented for lead integration without touching `crates/aether-host`.
- **Snapshot serialization of live `BtInstance` runtime state:** Definitions (`BehaviorTreeAsset`, `UtilitySetAsset`, `PerceptionAsset`, `NpcProfileAsset`) and debugger outputs (`BtTrace`, `UtilityDecision`, `TargetMemory`) are fully `Serialize`/`Deserialize`; full mid-tick `BtInstance` save/load serialization is deferred until the save-game schema adopts `aether-npc`.
