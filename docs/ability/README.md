# Aether Gameplay Ability Framework (`aether-ability`)

`crates/aether-ability` is a pure-Rust, data-driven, deterministic gameplay ability framework modeled on AAA production systems (Unreal Engine's Gameplay Ability System, Lyra, Overwatch's ECS/Statescript, Frostbite's simulation/presentation split, and GGPO-style rollback state machines).

- **Crate:** `crates/aether-ability`
- **Sample content pack:** `crates/aether-ability/data/fantasy_combat.json`
- **Runnable example:** `crates/aether-ability/examples/combat_sim.rs`
- **JSON Schema (Draft-07):** `docs/ability/ability_pack.schema.json` (generated from Rust types; regenerate with `AETHER_WRITE_SCHEMAS=1 cargo test -p aether-ability --test validation_and_schema`)
- **Diagnostic codes:** `AE-ABL-0001` through `AE-ABL-0016` in `crates/aether-diag` / `docs/diag/codes.json`

---

## 1. AAA Practices Adopted

| Practice | Industry Reference | How `aether-ability` Adopts It |
|---|---|---|
| **Hierarchical ref-counted tags** | Unreal Engine GAS (`FGameplayTag`, `FGameplayTagCountContainer`), Tranek `GASDocumentation` | `GameplayTag`, `GameplayTagContainer`, `TagCountMap`, `TagRequirements`, and composable `TagQuery`. Overlapping sources (buffs, abilities, cooldowns, loose tags) increment/decrement exact counts so parent tags remain active until every child source releases them. |
| **Ordered modifier evaluation channels** | Unreal Engine GAS (`FAggregator`, `EGameplayModEvaluationChannel::Channel0..9`) | `evaluate_channels` evaluates channels `0..=9` strictly in order; within each channel, `Override` supersedes `((v + sum(Add)) * prod(Multiply)) / prod(Divide)` with deterministic `(priority, effect_handle, modifier_index)` tie-breaking. |
| **Phantom vital-pool protection** | Unreal *Lyra Starter Game* (`PreAttributeChange` / `PreAttributeBaseChange`) | Topological evaluation (`compute_attribute_eval_order`) computes dynamic bounds (`MaxHealth`) before dependent pools (`Health`) and derived ratios (`HealthPercent`). When `clamp_base` is enabled, expiring a `MaxHealth` buff clamps `Health.base` alongside `Health.current` so damage is never eaten by hidden over-capped base HP. |
| **Snapshot vs live attribute capture & pure-code executions** | Unreal GAS (`FGameplayEffectAttributeCaptureDefinition`, `UGameplayEffectExecutionCalculation`) | `AttributeCaptureDef { source, attribute, snapshot, use_base }` freezes stats at application time when `snapshot: true` (projectiles/DoTs) or reads live values on every tick/recalc when `snapshot: false` (auras). Multi-stat combat formulas (armor mitigation, crit rolls, shield absorption) live in a pure-Rust `ExecutionRegistry`. |
| **Rich stacking & periodic semantics** | Unreal GAS (`EGameplayEffectStackingType`, `StackDurationRefreshPolicy`, `StackExpirationPolicy`, `bExecutePeriodicEffectOnApplication`) | Supports `AggregateBySource` and `AggregateByTarget`, stack caps, `overflow_effects` + `deny_overflow_application`, `RefreshOnApplication` / `ExtendByDuration { max_duration_ticks }` / `NeverRefresh`, `ResetOnApplication` / `NeverReset` period timers, and `ClearEntireStack` vs `RemoveSingleStackAndRefresh` decay. |
| **Modular ability sets & input tag bindings** | Unreal *Lyra* (`ULyraAbilitySet`, Enhanced Input tag mapping) | `AbilitySetDef` bundles attribute sets, granted abilities, and initial tags for one-call archetype spawning (`spawn_actor_from_set`); `AbilityDef::input_binding` decouples logical inputs (`Input.Skill1`) from concrete ability ids. |
| **Declarative latent tasks & presentation decoupling** | Blizzard *Overwatch* (GDC: Timothy Ford *Gameplay Architecture*, Dan Reed *Networking Scripted Weapons and Abilities*), EA *Frostbite* simulation/presentation split | Abilities run declarative steps (`Commit`, `ApplyEffects`, `WaitTicks`, `WaitForTag`, `WaitForEvent`, `EmitCue`). Animation montage release frames enter the simulation strictly as abstract gameplay events (`SendGameplayEvent`), while VFX/SFX leave as `AbilityEvent::GameplayCue` records—zero visual state drives simulation. |
| **Fixed-tick deterministic rollback & state hashing** | GGPO rollback netcode, Overwatch deterministic reconciliation, Aether ETAS (`net_replication::world_hash`) | Zero wall-clock time (`Tick = u64`), zero `HashMap` iteration (`BTreeMap`/`BTreeSet` everywhere), zero `libm` transcendentals in curves, explicit seedable `AbilityRng` (Xoshiro256**), canonical SHA-256 `state_hash()` (`AETHER_ABILITY_STATE_V1`), and validated `AbilitySnapshot` save/restore. |

---

## 2. Architecture Overview

```text
  AbilityPack (JSON) ──▶ load_pack_from_str / validate_pack ──▶ aether-diag Report (AE-ABL-0001..0016)
                                     │
                                     ▼
                           ValidatedAbilityPack + ExecutionRegistry
                                     │
                                     ▼
  &[AbilityCommand] + &mut AbilityRng ──▶ AbilitySystem::step() ──▶ Vec<AbilityEvent>
                                     │
                     ┌───────────────┼───────────────┐
                     ▼               ▼               ▼
              state_hash()      snapshot()       restore()
             (SHA-256 [u8;32])  (serde JSON)   (validated atomic)
```

### Fixed-Tick Step Order (`AbilitySystem::step`)
Every call to `step(commands, rng)` increments `self.tick += 1` and executes in strict deterministic order:
1. Execute incoming `AbilityCommand`s in slice order.
2. Retry buffered `queued_activations` whose transient blockers already cleared.
3. Advance latent ability tasks (`WaitTicks` countdowns, `WaitForTag` / `WaitForEvent` timeouts).
4. Expire simple cooldowns and advance active effects (periodic execution ticks before same-tick expiration, then stack decay or full removal).
5. Re-evaluate actors holding non-periodic effects with live (`snapshot: false`) cross-actor captures.
6. Retry `queued_activations` a second time so buffered abilities fire on the exact tick a cooldown or blocking ability clears.
7. Drain and return all `AbilityEvent` records emitted during the tick.

---

## 3. Core Systems Reference

### 3.1 Gameplay Tags (`tags.rs`)
- **Syntax:** Dot-delimited ASCII segments `[A-Za-z0-9_-]+`, max 128 bytes (e.g., `Combat.Damage.Fire`).
- **Matching:** `a.matches(b)` is hierarchical (`Combat.Damage.Fire` matches `Combat.Damage` and `Combat`, never `Combat.DamageFire`). `matches_exact` checks exact equality.
- **Tag counts:** `TagCountMap` stores positive reference counts per exact tag; `count_matching(parent)` sums counts across `parent` and all descendants.
- **Rules & queries:** `TagRequirements` (`require_tags`, `blocked_tags`, optional `TagQuery`, optional `exact`) and `TagQuery` (`all`, `any`, `none`, `and`, `or`, `not`).

### 3.2 Attributes (`attributes.rs`)
- **Base vs Current:** Instant and periodic effects mutate `base`; non-periodic duration/infinite effects feed into the ordered channel aggregator to compute `current`.
- **Channels (`0..=9`):** Named conventions `CHANNEL_BASE = 0`, `CHANNEL_GEAR = 1`, `CHANNEL_BUFF = 2`, `CHANNEL_DEBUFF = 3`, `CHANNEL_FINAL = 9`. Within each channel:
  - Any `Override` modifier wins (highest `priority`, tie-broken by latest `effect_handle`, then `modifier_index`).
  - Otherwise `((v + sum(Add)) * product(Multiply)) / product(Divide)`.
- **Derived attributes:** `Linear`, `Ratio`, `Product`, `Min`, `Max`, and `Clamp`. Dependency cycles across derived formulas and `min_attribute`/`max_attribute` clamps are rejected at pack load with `AE-ABL-0011`.
- **Change events:** `AttributeChangeEvent` records `tick`, `actor`, `attribute`, `old_base`, `new_base`, `old_current`, `new_current`, `source_actor`, and `source_effect`.

### 3.3 Gameplay Effects & Executions (`effects.rs`)
- **Duration policies:** `instant`, `has_duration { duration_ticks }`, `infinite`.
- **Periodic:** `period_ticks` + `execute_on_application`. Periodic effects mutate base values and invoke `executions` per tick (not continuously aggregated).
- **Magnitude sources:**
  - `scalable_float { value, curve? }` (samples `curve` at effect `level`).
  - `attribute_based { capture, coefficient, pre_multiply_add, post_multiply_add, curve? }`.
  - `set_by_caller { key, default }`.
- **Curves:** Piecewise `linear` or `step` interpolation using elementary IEEE-754 arithmetic only (no `libm` drift across platforms).
- **Ongoing tag inhibition:** When `ongoing_tag_requirements` become unmet while an effect is active, its modifiers and `granted_tags` are suspended without destroying the effect; they resume automatically when requirements are met again.
- **Pure-Rust `ExecutionRegistry`:** Implement `ExecutionCalculation` (`id`, `execute(&ExecutionContext, &mut AbilityRng) -> ExecutionOutput`) and register on `ExecutionRegistry`. Built-ins included via `ExecutionRegistry::with_builtins()`:
  - `builtin.damage_mitigated` — Attack/SpellPower scaling, seeded crit roll, armor mitigation `armor / (armor + armor_k)`, shield absorption before health deduction.
  - `builtin.heal` — Base + SpellPower scaling + optional crit heal.
  - `builtin.shield_grant` — Base + SpellPower scaling into `Combat.Shield`.

### 3.4 Abilities (`abilities.rs`)
- **Instancing policies:**
  - `non_instanced`: Stateless single-tick execution; cannot include latent wait tasks (`AE-ABL-0015`).
  - `instanced_per_actor`: At most one active instance per `(actor, ability_id)`.
  - `instanced_per_execution`: Concurrent independent instances per activation.
- **Lifecycle:** `activate_ability` / `activate_by_input` → (optional latent tasks) → `commit_ability` (automatic on activation unless an explicit `commit` step exists) → `end_ability` or `cancel_ability`.
- **Tag interactions:** `ability_tags`, `cancel_abilities_with_tag`, `block_abilities_with_tag`, `activation_owned_tags`, `activation_required_tags`, `activation_blocked_tags`, `source_*`, `target_*`, and `cancel_on_tags` (e.g., `Status.Stunned` automatically cancels an active cast).
- **Input queueing:** `queue_window_ticks > 0` buffers activations rejected by transient blockers (`OnCooldown`, `AlreadyActive`, `BlockedByActiveAbility`) and fires them automatically the moment blockers clear within the window.
- **Latent tasks:** `wait_ticks`, `wait_for_tag` (`added`/`removed`, optional timeout), `wait_for_event` (abstract montage/event hook triggered via `SendGameplayEvent`, optional `cancel_on_timeout`).

---

## 4. Data Format & Validation Codes (`loader.rs`)

Ability packs are strict JSON (`#[serde(deny_unknown_fields)]`) conforming to `docs/ability/ability_pack.schema.json`. Loading via `load_pack_from_str` / `load_pack_from_path` collects all findings into an `aether_diag::Report`:

| Code | Severity | Meaning |
|---|---|---|
| `AE-ABL-0001` | Error | Ability pack JSON could not be parsed. |
| `AE-ABL-0002` | Error | Unsupported `schema_version` (expected `1`). |
| `AE-ABL-0003` | Error | Identifier is empty or fails `^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$`. |
| `AE-ABL-0004` | Error | Duplicate tag, curve, attribute set, attribute, effect, ability, or ability set id. |
| `AE-ABL-0005` | Error | Malformed hierarchical gameplay tag syntax. |
| `AE-ABL-0006` | Error | Reference to an undeclared attribute or attribute set. |
| `AE-ABL-0007` | Error | Reference to an undeclared gameplay effect. |
| `AE-ABL-0008` | Error | Reference to an undeclared gameplay ability (e.g. in `ability_sets`). |
| `AE-ABL-0009` | Error | Effect references an execution id not registered in `ExecutionRegistry`. |
| `AE-ABL-0010` | Error | Non-finite attribute values or invalid `min`/`max` bounds. |
| `AE-ABL-0011` | Error | Cyclic dependency across derived formulas or dynamic attribute clamps. |
| `AE-ABL-0012` | Error | Invalid duration, period, `ticks_per_second`, or stacking configuration. |
| `AE-ABL-0013` | Error | Curve table is empty, non-finite, or has non-monotonic `x` keys. |
| `AE-ABL-0014` | Error | Modifier channel `> 9`, unknown curve, empty `set_by_caller` key, or non-finite scalar. |
| `AE-ABL-0015` | Error | Invalid ability cost effect policy, cooldown duration, zero-tick wait, or `non_instanced` latent task. |
| `AE-ABL-0016` | Error | Tag used in a strict pack (`strict_tags: true` with non-empty `tags`) is not declared in `pack.tags`. |

---

## 5. Sample Pack (`data/fantasy_combat.json`)

The bundled sample pack demonstrates a complete fantasy combat archetype set:
- **`ability.fireball`** (`Input.Skill1`, `instanced_per_actor`): Emits `Cue.Spell.Fireball.Cast`, suspends on `Montage.Fireball.Release` (cancelled on `Status.Stunned` / `Status.Silenced` or 30-tick timeout), commits `cost.fireball` (-25 Mana) + `cd.fireball` (60-tick cooldown effect), and applies `effect.fireball_impact` (mitigated damage + crit + shield absorption) and `effect.ignite_dot` (stacking source-aggregated burn DoT).
- **`ability.rejuvenation`** (`Input.Skill2`, `non_instanced`): Inline 20 Mana cost, 30-tick simple cooldown, applies `effect.rejuvenation_hot` (`execute_on_application: true`, `aggregate_by_target`, `extend_by_duration` capped at 90 ticks, `remove_single_stack_and_refresh` decay).
- **`ability.arcane_shield`** (`Input.Skill3`, `non_instanced`): Grants `Combat.Shield` via `builtin.shield_grant` and a 120-tick +25 Armor buff (`Buff.ArcaneShield`).
- **`ability.venom_strike`** (`Input.Primary`): Applies `effect.crippling_poison` (cap 3 per source, period reset on application, triggers `effect.poison_overflow_burst` instant damage on 4th stack).
- **`ability.stun_slam`** (`Input.Skill4`): 3-tick `WaitTicks` windup followed by 30-tick `Status.Stunned` (interrupts enemy casts via `cancel_on_tags`).
- **`ability.cleanse`**: Instant dispel stripping all active effects matching `Effect.Debuff`.
- **Archetypes:** `Archetype.FireMage` and `Archetype.BattleKnight` (`ability_sets`).

---

## 6. Known Limitations & Integration Roadmap

- **Standalone pure-Rust runtime:** `aether-ability` is intentionally decoupled from `aether-core` / `aether-host` / `aether-server` so builds stay lean and simulation remains deterministic without rendering, audio, or OS time dependencies.
- **Spatial targeting resolution is caller-supplied:** `TargetingData::Location` and `TargetingData::Direction` accept pre-resolved `affected_actors` / `hit_actors` from the engine's physics or spatial query layer (`parry3d` / ECS) rather than coupling this crate to physics.
- **No dynamic scripting VM inside effects:** Custom execution calculations are pure-Rust traits registered in `ExecutionRegistry` for determinism and speed; future Luau bindings can wrap `ExecutionCalculation` with bounded instruction budgets.
- **Legacy `aether_core::gameplay_systems` untouched:** Existing prototype GAS structs in `crates/aether-core/src/gameplay_systems.rs` remain intact to avoid breaking existing callers; host/server/ECS integration can migrate incrementally via thin adapter hooks.
- **Netcode delta compression:** `AbilitySnapshot` provides full rollback-safe snapshots and `state_hash()` matches `aether_core::net_replication::world_hash()` conventions (`sha2::Sha256`); bandwidth-optimized per-field delta replication over ETAS is a follow-up integration task.
