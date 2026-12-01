# MirrorLatch — agent mirror-corner seal

Agent-first mirror-corner seal (`mirror_latch`) → `mirror_hash`. **Not** UE/Unity mirror panels (dual-tag).

## Tool

```js
await aether.call('mirror_latch', {
  id: 'm1',
  hand: 'left',   // left | right
  angle: 'tight', // tight | wide | check
})
// → { ok, mirror_hash, technique: 'mirror_latch', not: 'ue_unity_mirror_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_mirror_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
