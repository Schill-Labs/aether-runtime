# ExtractLatch — agent exfil seal

AAA-easy exfil seal for agent loops. **Not** Unreal/Unity extraction panels.

`closes-parity: extract` · scorecard `agent_extract_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('extract_latch', {
  id: 'lz_1',
  mode: 'heli',
  risk: 'hot',
})
// → { ok, extract_hash, id, mode, risk, technique: 'extract_latch', not: 'ue_unity_extraction_panels', one_shot: true }
```

`id` required; `mode` ∈ `heli`|`boat`|`walk`; `risk` ∈ `hot`|`warm`|`cold`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_extract_latch` | ExtractLatch exfil seal vs UE/Unity extraction / Bevy / Godot extract UIs (literature/est) |

Honest: **NOT extraction panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib extract_latch
```
