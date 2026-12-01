# CornerclearLatch — agent corner-clear seal

Agent-first corner-clear seal (`cornerclear_latch`) → `cornerclear_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('cornerclear_latch', {
  id: 'c1',
  hand: 'left',     // left | right
  depth: 'shallow', // shallow | deep | blind
})
// → { ok, cornerclear_hash, technique: 'cornerclear_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_cornerclear_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
