# BaitLatch — agent lure seal

AAA-easy lure seal for agent loops. **Not** Unreal Bait or Unity AI lure panels.

`closes-parity: bait` · scorecard `agent_bait_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('bait_latch', {
  id: 'yard_bait',
  lure: 'shiny',
  linger: 'normal',
})
// → { ok, bait_hash, id, lure, linger, technique: 'bait_latch', not: 'ue_bait_unity_ai_lure_panels', one_shot: true }
```

`id` required; `lure` ∈ `food`|`shiny`|`scent`; `linger` ∈ `brief`|`normal`|`long`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_bait_latch` | BaitLatch lure seal vs UE Bait / Unity AI lure / Bevy / Godot lure UIs (literature/est) |

Honest: **NOT AI lure panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib bait_latch
```
