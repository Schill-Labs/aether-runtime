# CrossdeckLatch — agent cross-deck seal

Agent-first cross-deck seal (`crossdeck_latch`) → `crossdeck_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('crossdeck_latch', {
  id: 'x1',
  span: 'mid',   // short | mid | long
  pace: 'flow',  // slow | flow | rush
})
// → { ok, crossdeck_hash, technique: 'crossdeck_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_crossdeck_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
