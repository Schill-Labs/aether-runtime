# NarrowhallLatch — agent narrow-hall seal

Agent-first narrow-hall seal (`narrowhall_latch`) → `narrowhall_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('narrowhall_latch', {
  id: 'h1',
  width: 'tight', // tight | single | double
  pace: 'crawl',  // crawl | walk | bound
})
// → { ok, narrowhall_hash, technique: 'narrowhall_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_narrowhall_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
