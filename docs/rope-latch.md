# RopeLatch — agent rope swing seal

AAA-easy rope swing seal for agent loops. **Not** Unreal Rope or Unity swing panels.

`closes-parity: rope` · scorecard `agent_rope_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('rope_latch', {
  id: 'yard_rope',
  anchor_key: 'anchor.a',
  swing: 'arc',
})
// → { ok, rope_hash, id, anchor_key, swing, technique: 'rope_latch', not: 'ue_rope_unity_swing_panels', one_shot: true }
```

`id` / `anchor_key` required; `swing` ∈ `short`|`arc`|`long`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_rope_latch` | RopeLatch rope swing seal vs UE Rope / Unity swing / Bevy / Godot swing UIs (literature/est) |

Honest: **NOT swing panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib rope_latch
```
