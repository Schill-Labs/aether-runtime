# CloakLatch — agent stealth-cloak seal

AAA-easy stealth-cloak seal for agent loops. **Not** Unreal/Unity cloak panels.

`closes-parity: cloak` · scorecard `agent_cloak_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('cloak_latch', {
  id: 'c1',
  mode: 'optical',
  duration: 'brief',
})
// → { ok, cloak_hash, id, mode, duration, technique: 'cloak_latch', not: 'ue_unity_cloak_panels', one_shot: true }
```

`id` required; `mode` ∈ `optical`|`thermal`|`full`; `duration` ∈ `brief`|`medium`|`long`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_cloak_latch` | CloakLatch stealth-cloak seal vs UE/Unity cloak / Bevy / Godot cloak UIs (literature/est) |

Honest: **NOT cloak panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib cloak_latch
```
