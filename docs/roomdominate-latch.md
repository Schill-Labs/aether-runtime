# RoomdominateLatch — agent room-dominate seal

Agent-first room-dominate seal (`roomdominate_latch`) → `roomdominate_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('roomdominate_latch', {
  id: 'r1',
  corners: 'all', // near | far | all
  pace: 'flow',   // slow | flow | dynamic
})
// → { ok, roomdominate_hash, technique: 'roomdominate_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_roomdominate_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
