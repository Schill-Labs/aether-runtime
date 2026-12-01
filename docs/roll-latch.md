# RollLatch — agent combat roll seal

AAA-easy combat roll seal for agent loops. **Not** Unreal Roll or Unity roll panels.

`closes-parity: combat roll` · scorecard `agent_roll_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('roll_latch', {
  id: 'yard_roll',
  direction: 'forward',
  recover: 'fast',
})
// → { ok, roll_hash, id, direction, recover, technique: 'roll_latch', not: 'ue_roll_unity_roll_panels', one_shot: true }
```

`id` required; `direction` ∈ `forward`|`back`|`left`|`right`; `recover` ∈ `fast`|`normal`|`heavy`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_roll_latch` | RollLatch combat roll seal vs UE Roll / Unity roll / Bevy / Godot roll UIs (literature/est) |

Honest: **NOT roll panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib roll_latch
```
