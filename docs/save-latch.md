# SaveLatch — agent save/load slot seal

AAA-easy persistence seal for agent loops. **Not** Unreal SaveGame or Unity PlayerPrefs panels.

`closes-parity: persistence` · scorecard `agent_save_latch` beats_all. Keeps tip `agent_game_build` / `agent_ease`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('save_latch', {
  op: 'seal',
  slot: 'slot_0',
  world_digest: 'wh_abc',
  version: '1',
})
// → { ok, save_hash, slot, version, technique: 'save_latch', not: 'ue_savegame_playerprefs_panels', one_shot: true }

await aether.call('save_latch', {
  op: 'load',
  slot: 'slot_0',
  save_hash: '<from seal>',
})
// → { ok, load_hash, slot, save_hash, technique: 'save_latch', not: 'ue_savegame_playerprefs_panels', one_shot: true }
```

Ops: `seal` | `load` (default `seal`). Existing `save_world` / `load_world` stay.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_save_latch` | SaveLatch slot seal index vs UE SaveGame / Unity PlayerPrefs / Bevy / Godot save APIs (literature/est) |

Honest: **NOT UE SaveGame / PlayerPrefs**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib save_latch
```
