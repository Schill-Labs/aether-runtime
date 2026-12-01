# ExfilLatch — agent extraction-route seal

Agent-first exfil seal (`exfil_latch`) → `exfil_hash`. **Not** UE/Unity exfil panels (dual-tag).

## Tool

```js
await aether.call('exfil_latch', {
  id: 'lz1',
  route: 'roof',  // roof | sewer | street
  cover: 'smoke', // none | smoke | dark
})
// → { ok, exfil_hash, technique: 'exfil_latch', not: 'ue_unity_exfil_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_exfil_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
