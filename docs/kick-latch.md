# KickLatch — agent kick seal

AAA-easy kick seal for agent loops. **Not** Unreal Kick or Unity melee panels.

`closes-parity: kick` · scorecard `agent_kick_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('kick_latch', {
  id: 'yard_kick',
  style: 'front',
  power: 'normal',
})
// → { ok, kick_hash, id, style, power, technique: 'kick_latch', not: 'ue_kick_unity_melee_panels', one_shot: true }
```

`id` required; `style` ∈ `front`|`side`|`round`; `power` ∈ `light`|`normal`|`heavy`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_kick_latch` | KickLatch kick seal vs UE Kick / Unity melee / Bevy / Godot melee UIs (literature/est) |

Honest: **NOT melee panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib kick_latch
```
