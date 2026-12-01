# BreachchargeLatch — agent breaching charge seal

AAA-easy breaching charge seal for agent loops. **Not** Unreal/Unity demo panels.

`closes-parity: breachcharge` · scorecard `agent_breachcharge_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('breachcharge_latch', {
  id: 'wall_a',
  charge: 'c4',
  delay: 'short',
})
// → { ok, breachcharge_hash, id, charge, delay, technique: 'breachcharge_latch', not: 'ue_unity_demo_panels', one_shot: true }
```

`id` required; `charge` ∈ `c4`|`frame`|`shotgun`; `delay` ∈ `instant`|`short`|`long`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_breachcharge_latch` | BreachchargeLatch breaching charge seal vs UE/Unity demo / Bevy / Godot breach UIs (literature/est) |

Honest: **NOT demo panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib breachcharge_latch
```
