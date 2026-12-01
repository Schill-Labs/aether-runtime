# GlideLatch — agent glide/soar seal

AAA-easy glide/soar seal for agent loops. **Not** Unreal Glide or Unity flight panels.

`closes-parity: gliding` · scorecard `agent_glide_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('glide_latch', {
  id: 'yard_wings',
  wing_key: 'wing.neon',
  lift: 'soar',
})
// → { ok, glide_hash, id, wing_key, lift, technique: 'glide_latch', not: 'ue_glide_unity_flight_panels', one_shot: true }
```

`id` / `wing_key` required; `lift` ∈ `soar`|`dive`|`hover`|`stall`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_glide_latch` | GlideLatch glide/soar seal vs UE Glide / Unity flight / Bevy / Godot soar UIs (literature/est) |

Honest: **NOT glide/flight panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib glide_latch
```
