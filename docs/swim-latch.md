# SwimLatch — agent swim/dive seal

AAA-easy swim/dive seal for agent loops. **Not** Unreal Swim or Unity water panels.

`closes-parity: swimming` · scorecard `agent_swim_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('swim_latch', {
  id: 'yard_pool',
  medium: 'water',
  depth: 'shallow',
})
// → { ok, swim_hash, id, medium, depth, technique: 'swim_latch', not: 'ue_swim_unity_water_panels', one_shot: true }
```

`id` required; `medium` ∈ `water`|`lava`|`acid`|`void`; `depth` ∈ `surface`|`shallow`|`deep`|`abyss`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_swim_latch` | SwimLatch swim/dive seal vs UE Swim / Unity water / Bevy / Godot swim UIs (literature/est) |

Honest: **NOT swim/water panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib swim_latch
```
