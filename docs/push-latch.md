# PushLatch — agent push/pull seal

AAA-easy push/pull seal for agent loops. **Not** Unreal Push or Unity physics-interact panels.

`closes-parity: push/pull` · scorecard `agent_push_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('push_latch', {
  id: 'yard_push',
  target_key: 'prop.crate',
  force: 'shove',
})
// → { ok, push_hash, id, target_key, force, technique: 'push_latch', not: 'ue_push_unity_physics_interact_panels', one_shot: true }
```

`id` / `target_key` required; `force` ∈ `nudge`|`shove`|`heave`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_push_latch` | PushLatch push/pull seal vs UE Push / Unity physics interact / Bevy / Godot interact UIs (literature/est) |

Honest: **NOT physics-interact panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib push_latch
```
