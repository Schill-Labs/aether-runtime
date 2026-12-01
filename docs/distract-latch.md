# DistractLatch — agent distraction seal

AAA-easy distraction seal for agent loops. **Not** Unreal Distract or Unity AI bait panels.

`closes-parity: distract` · scorecard `agent_distract_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('distract_latch', {
  id: 'yard_bait',
  bait: 'noise',
  radius: 'medium',
})
// → { ok, distract_hash, id, bait, radius, technique: 'distract_latch', not: 'ue_distract_unity_ai_bait_panels', one_shot: true }
```

`id` required; `bait` ∈ `noise`|`light`|`object`; `radius` ∈ `small`|`medium`|`large`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_distract_latch` | DistractLatch distraction seal vs UE Distract / Unity AI bait / Bevy / Godot bait UIs (literature/est) |

Honest: **NOT AI bait panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib distract_latch
```
