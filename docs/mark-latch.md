# MarkLatch — agent target-mark seal

Agent-first mark seal (`mark_latch`) → `mark_hash`. **Not** UE/Unity mark panels (dual-tag).

## Tool

```js
await aether.call('mark_latch', {
  id: 't1',
  kind: 'laser',     // laser | paint | ping
  priority: 'high',  // low | normal | high
})
// → { ok, mark_hash, technique: 'mark_latch', not: 'ue_unity_mark_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_mark_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
