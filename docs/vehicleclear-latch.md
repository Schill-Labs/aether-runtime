# VehicleclearLatch — agent vehicle-clear seal

Agent-first vehicle-clear seal (`vehicleclear_latch`) → `vehicleclear_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('vehicleclear_latch', {
  id: 'v1',
  vehicle: 'van', // car | van | bus | truck
  approach: 'near', // near | far | rear
})
// → { ok, vehicleclear_hash, technique: 'vehicleclear_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_vehicleclear_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
