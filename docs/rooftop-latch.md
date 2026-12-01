# RooftopLatch — agent rooftop seal

Agent-first rooftop seal (`rooftop_latch`) → `rooftop_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('rooftop_latch', {
  id: 'r1',
  edge: 'parapet',    // parapet | open | skylight
  overwatch: 'hold',  // hold | scan | bound
})
// → { ok, rooftop_hash, technique: 'rooftop_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_rooftop_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
