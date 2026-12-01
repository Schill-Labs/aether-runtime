# BasementLatch — agent basement seal

Agent-first basement seal (`basement_latch`) → `basement_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('basement_latch', {
  id: 'b1',
  layout: 'rooms', // open | rooms | tunnel
  threat: 'clear', // clear | hold | hostile
})
// → { ok, basement_hash, technique: 'basement_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_basement_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
