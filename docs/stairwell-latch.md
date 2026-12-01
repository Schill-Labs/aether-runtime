# StairwellLatch — agent stairwell seal

Agent-first stairwell seal (`stairwell_latch`) → `stairwell_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('stairwell_latch', {
  id: 's1',
  direction: 'up', // up | down | both
  cover: 'rail', // open | rail | solid
})
// → { ok, stairwell_hash, technique: 'stairwell_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_stairwell_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
