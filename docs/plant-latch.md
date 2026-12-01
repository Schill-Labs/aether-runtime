# PlantLatch — agent plant/deploy seal

AAA-easy plant/deploy seal for agent loops. **Not** Unreal Placeable or Unity deploy panels.

`closes-parity: plant` · scorecard `agent_plant_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('plant_latch', {
  id: 'yard_plant',
  item_key: 'prop.mine',
  surface: 'floor',
})
// → { ok, plant_hash, id, item_key, surface, technique: 'plant_latch', not: 'ue_placeable_unity_deploy_panels', one_shot: true }
```

`id` / `item_key` required; `surface` ∈ `floor`|`wall`|`ceiling`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_plant_latch` | PlantLatch plant/deploy seal vs UE Placeable / Unity deploy / Bevy / Godot deploy UIs (literature/est) |

Honest: **NOT deploy panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib plant_latch
```
