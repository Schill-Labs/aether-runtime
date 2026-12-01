# AlleyLatch — agent alley seal

Agent-first alley seal (`alley_latch`) → `alley_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('alley_latch', {
  id: 'a1',
  length: 'mid', // short | mid | long
  cover: 'dumpster', // dumpster | door | open
})
// → { ok, alley_hash, technique: 'alley_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_alley_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
