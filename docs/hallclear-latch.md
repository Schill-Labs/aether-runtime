# HallclearLatch — agent hallway-clear seal

Agent-first hallway-clear seal (`hallclear_latch`) → `hallclear_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('hallclear_latch', {
  id: 'hall1',
  width: 'narrow', // narrow | wide | t
  pace: 'flow',    // slow | flow | dynamic
})
// → { ok, hallclear_hash, technique: 'hallclear_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_hallclear_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
