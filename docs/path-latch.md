# PathLatch

One-shot path-trace **recipe** seal. Not Unreal Path Tracer, HDRP ray tracing, or Lumen. TraceSeal keeps `agent_rt_verify_ms`.

```js
await aether.call('path_latch', { id: 'hero', spp: 32, bounces: 3 })
// → { ok, path_hash, steps: 1, schema_tokens, step_advantage, one_shot: true,
//     technique: 'path_latch', not: 'ue_path_tracer_hdrp_lumen' }
```

`spp` 1..=128, `bounces` 1..=6.

## Scorecard

`agent_path_latch` ∈ `WINS_AT`. Index from measured `schema_tokens` (ceil of schema chars / 4) and steps = 1, versus literature editor/MCP steps (Unity 8, Unreal 9, Bevy 12, Godot 7). Step advantage ≥ 2×. Index margin ≥ +0.15. `LOSES_AT` stays `[]`.

```bash
cargo test -p aether-agent --lib path_latch
```
