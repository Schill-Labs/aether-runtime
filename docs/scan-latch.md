# ScanLatch — agent area-scan seal

Agent-first scan seal (`scan_latch`) → `scan_hash`. **Not** UE/Unity scan panels (dual-tag).

## Tool

```js
await aether.call('scan_latch', {
  id: 'scan1',
  sensor: 'thermal', // thermal | radar | optic
  sweep: 'wide',     // narrow | wide | 360
})
// → { ok, scan_hash, technique: 'scan_latch', not: 'ue_unity_scan_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_scan_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
