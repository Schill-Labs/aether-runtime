# PeekLatch — agent lean/peek seal

Agent-first peek seal (`peek_latch`) → `peek_hash`. **Not** UE/Unity peek panels (dual-tag).

## Tool

```js
await aether.call('peek_latch', {
  id: 'peek1',
  side: 'left',     // left | right | up
  depth: 'shallow', // shallow | deep | blind
})
// → { ok, peek_hash, technique: 'peek_latch', not: 'ue_unity_peek_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_peek_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
