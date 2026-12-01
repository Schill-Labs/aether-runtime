# AtticLatch — agent attic seal

Agent-first attic seal (`attic_latch`) → `attic_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('attic_latch', {
  id: 'a1',
  access: 'hatch',  // hatch | stair | ladder
  light: 'dark',    // dark | dim | day
})
// → { ok, attic_hash, technique: 'attic_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_attic_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
