---
name: aether-ecs
description: >
  Compose Aether entities from the agent SoA component catalog and skill
  snippets instead of hunting Bevy/Unity plugins. Use when spawning physics,
  anim, nav, or verify loops via aether tools / run_plan.
license: MIT
---

# Aether ECS (agent catalog)

**Not Bevy parity.** Bevy wins plugin culture. Aether’s wedge: one compact
`ecs_catalog` call → SoA field schemas + ordered tool recipes → `run_plan`.

## Boot

```js
await aether.call('list_catalog')           // ecs.components / ecs.skills ids
await aether.call('ecs_catalog', { compact: true })
await aether.call('ecs_catalog', { section: 'skills', id: 'knockable', compact: false })
```

Status: `shipping_not_winning` (`agent_ecs_catalog`) until measured compose win.

## Components (query via `has:`)

| id | kind | tools |
|----|------|-------|
| transform | bag | spawn, set_transform, editor_* |
| renderable | bag | spawn, set_material, load_gltf |
| rigidbody | soa | enable_physics, impulse, sim_step |
| animate | bag | play_anim, clip_graph_*, play_gltf_clip |

## Skills → run_plan

Replace `$last` with the prior spawn id.

- `knockable` — spawn orb → enable_physics → impulse
- `animated_prop` — crystal + material + idle_bob
- `patrol_mover` — drone + rebuild_nav + path_follow
- `verify_mutate` — undo_checkpoint → spawn → world_hash → undo → world_hash

```js
const { skills } = await aether.call('ecs_catalog', {
  section: 'skills', id: 'knockable', compact: false,
})
// resolve $last, then:
await aether.call('run_plan', { steps: skills[0].steps })
```

## Honesty

`ecs_ecosystem_maturity` still loses on the scorecard. Do not claim Bevy crate
ecosystem or Unity DOTS maturity.
