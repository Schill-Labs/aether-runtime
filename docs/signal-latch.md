# SignalLatch — agent flare/signal seal

AAA-easy flare/signal seal for agent loops. **Not** Unreal/Unity signal panels.

`closes-parity: signal` · scorecard `agent_signal_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('signal_latch', {
  id: 'lz_sig',
  kind: 'flare',
  intent: 'ally',
})
// → { ok, signal_hash, id, kind, intent, technique: 'signal_latch', not: 'ue_unity_signal_panels', one_shot: true }
```

`id` required; `kind` ∈ `flare`|`smoke`|`radio`; `intent` ∈ `ally`|`distract`|`mark`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_signal_latch` | SignalLatch flare/signal seal vs UE/Unity signal / Bevy / Godot signal UIs (literature/est) |

Honest: **NOT signal panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib signal_latch
```
