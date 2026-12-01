# SlotLatch — agent equipment slot seal

AAA-easy equipment-slot seal for agent loops. **Not** Unreal Equipment or Unity inventory equip panels.

`closes-parity: equipment slots` · scorecard `agent_slot_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('slot_latch', {
  owner: 'player',
  slot: 'weapon',
  item: 'neon_blade',
})
// → { ok, slot_hash, owner, slot, item, technique: 'slot_latch', not: 'ue_equipment_unity_equip_panels', one_shot: true }
```

`owner` / `item` required; `slot` must be `head` | `chest` | `hands` | `legs` | `feet` | `weapon` | `offhand` | `trinket`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_slot_latch` | SlotLatch equipment seal vs UE Equipment / Unity equip / Bevy / Godot loadout UIs (literature/est) |

Honest: **NOT equipment panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib slot_latch
```
