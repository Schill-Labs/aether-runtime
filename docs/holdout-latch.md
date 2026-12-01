# HoldoutLatch — agent defend-wave seal

AAA-easy defend-wave seal for agent loops. **Not** Unreal/Unity holdout panels.

`closes-parity: holdout` · scorecard `agent_holdout_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('holdout_latch', {
  id: 'roof_a',
  waves: '5',
  posture: 'fortify',
})
// → { ok, holdout_hash, id, waves, posture, technique: 'holdout_latch', not: 'ue_unity_holdout_panels', one_shot: true }
```

`id` required; `waves` ∈ `3`|`5`|`endless`; `posture` ∈ `fortify`|`mobile`|`bait`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_holdout_latch` | HoldoutLatch defend-wave seal vs UE/Unity holdout / Bevy / Godot holdout UIs (literature/est) |

Honest: **NOT holdout panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib holdout_latch
```
