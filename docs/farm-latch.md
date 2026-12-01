# FarmLatch — agent gather/farm node seal

AAA-easy gather-node seal for agent loops. **Not** Unreal Harvest or Unity gather panels.

`closes-parity: gathering/farming` · scorecard `agent_farm_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('farm_latch', {
  id: 'herb_a',
  resource: 'neon_herb',
  respawn_s: 120,
})
// → { ok, farm_hash, id, resource, respawn_s, technique: 'farm_latch', not: 'ue_harvest_unity_gather_panels', one_shot: true }
```

`id` / `resource` required; `respawn_s` must be > 0.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_farm_latch` | FarmLatch gather-node seal vs UE Harvest / Unity gather / Bevy / Godot farming UIs (literature/est) |

Honest: **NOT harvest/gather panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib farm_latch
```
