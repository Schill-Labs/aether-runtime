# StunLatch — agent stun/disable seal

AAA-easy stun/disable seal for agent loops. **Not** Unreal/Unity stun panels.

`closes-parity: stun` · scorecard `agent_stun_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('stun_latch', {
  id: 's1',
  method: 'taser',
  duration: 'brief',
})
// → { ok, stun_hash, id, method, duration, technique: 'stun_latch', not: 'ue_unity_stun_panels', one_shot: true }
```

`id` required; `method` ∈ `baton`|`taser`|`gas`; `duration` ∈ `brief`|`medium`|`long`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_stun_latch` | StunLatch stun/disable seal vs UE/Unity stun / Bevy / Godot stun UIs (literature/est) |

Honest: **NOT stun panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib stun_latch
```
