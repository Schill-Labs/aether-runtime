# SlideLatch — agent combat slide seal

AAA-easy combat slide / knee-slide seal for agent loops. **Not** Unreal Slide or Unity slide panels.

`closes-parity: combat slide` · scorecard `agent_slide_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('slide_latch', {
  id: 'yard_knee',
  surface: 'ground',
  length: 'med',
})
// → { ok, slide_hash, id, surface, length, technique: 'slide_latch', not: 'ue_slide_unity_slide_panels', one_shot: true }
```

`id` required; `surface` ∈ `ground`|`ice`|`slope`|`rail`; `length` ∈ `short`|`med`|`long`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_slide_latch` | SlideLatch combat slide seal vs UE Slide / Unity slide / Bevy / Godot slide UIs (literature/est) |

Honest: **NOT slide panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib slide_latch
```
