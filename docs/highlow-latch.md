# HighlowLatch — agent high-low entry seal

Agent-first high-low entry seal (`highlow_latch`) → `highlow_hash`. **Not** UE/Unity CQB panels (dual-tag).

## Tool

```js
await aether.call('highlow_latch', {
  id: 'h1',
  high: 'left',  // left | right
  low: 'right',  // left | right
})
// → { ok, highlow_hash, technique: 'highlow_latch', not: 'ue_unity_cqb_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_highlow_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
