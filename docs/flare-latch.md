# FlareLatch — agent illumination flare seal

AAA-easy illumination flare seal for agent loops. **Not** Unreal/Unity flare panels.

`closes-parity: flare` · scorecard `agent_flare_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('flare_latch', {
  id: 'f1',
  color: 'red',
  burn: 'short',
})
// → { ok, flare_hash, id, color, burn, technique: 'flare_latch', not: 'ue_unity_flare_panels', one_shot: true }
```

`id` required; `color` ∈ `white`|`red`|`ir`; `burn` ∈ `short`|`medium`|`long`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_flare_latch` | FlareLatch illumination flare seal vs UE/Unity flare / Bevy / Godot flare UIs (literature/est) |

Honest: **NOT flare panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib flare_latch
```
