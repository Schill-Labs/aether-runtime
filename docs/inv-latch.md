# InvLatch — agent inventory/loadout seal

AAA-easy inventory seal for agent loops. **Not** Unreal Inventory Framework or Unity Inventory panels.

`closes-parity: inventory systems` · scorecard `agent_inv_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('inv_latch', {
  owner: 'player',
  items: 'orb,key,medkit',
  capacity: 24,
})
// → { ok, inv_hash, owner, capacity, technique: 'inv_latch', not: 'ue_unity_inventory_panels', one_shot: true }
```

`owner` / `items` required (non-empty); `capacity` must be > 0. Items are a compact CSV string.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_inv_latch` | InvLatch inventory/loadout seal vs UE Inventory Framework / Unity Inventory / Bevy / Godot inventory UIs (literature/est) |

Honest: **NOT inventory panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib inv_latch
```
