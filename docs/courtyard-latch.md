# CourtyardLatch — agent courtyard seal

Agent-first courtyard seal (`courtyard_latch`) → `courtyard_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('courtyard_latch', {
  id: 'c1',
  shape: 'l',        // square | l | u
  overwatch: 'roof', // roof | window | none
})
// → { ok, courtyard_hash, technique: 'courtyard_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_courtyard_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
