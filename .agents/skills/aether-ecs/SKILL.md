---
name: aether-ecs
description: >
  Compose Aether entities from the agent SoA component catalog, skill
  recipes, and plugin packs via ecs_compose — not Bevy/Unity plugin hunting.
  Use when spawning physics, anim, nav, verify, or stage kits.
license: MIT
---

# Aether ECS (agent compose ecosystem)

**Not Bevy parity.** Bevy wins crates.io culture. Aether wins **agent-compose**:
`ecs_catalog` → `ecs_compose({ skill | pack })` with `$last` binding + measured
compose latency/success.

## Boot

```js
await aether.call('list_catalog')  // ecs.components / skills / packs
await aether.call('ecs_catalog', { compact: true })
await aether.call('ecs_compose', { skill: 'knockable' })
await aether.call('ecs_compose', { pack: 'stage_kit' })
```

Status: `wins_at` (`agent_ecs_catalog`). Axis `ecs_ecosystem_maturity` **beats_all**.

## Components (`has:`)

| id | kind | tools |
|----|------|-------|
| transform | bag | spawn, set_transform, editor_* |
| renderable | bag | spawn, set_material, load_gltf |
| rigidbody | soa | enable_physics, impulse, sim_step |
| animate | bag | play_anim, clip_graph_*, play_gltf_clip |
| nav_agent | bag | rebuild_nav, path_follow, flow_follow |
| verify_tag | bag | undo_checkpoint, undo, world_hash |

## Skills → ecs_compose

- `knockable` — spawn orb → enable_physics → impulse
- `animated_prop` — crystal + material + idle_bob
- `patrol_mover` — drone + rebuild_nav + path_follow
- `verify_mutate` — undo_checkpoint → spawn → world_hash → undo → world_hash
- `mood_pulse` — neon mood + gold spire
- `burst_field` — burst_spawn 64 + compact observe
- `pose_latch` — skeleton_bind + clip_recipe + pose_seal (PoseLatch)

## Plugin packs

- `physics_toys` → knockable
- `nav_agents` → patrol_mover
- `verify_kit` → verify_mutate
- `stage_kit` → mood_pulse + animated_prop + burst_field
- `motion_kit` → pose_latch + animated_prop

## Honesty

Do not claim Bevy crate ecosystem or Unity DOTS maturity. Claim **agent-compose**
maturity (catalog+packs+skills) only as far as the browser `scorecard` reports it; the native `ecs_compose_bench` and `bench:ecs-compose` were removed.
Target decent margin ≥+0.15 vs Bevy culture 1.0.
