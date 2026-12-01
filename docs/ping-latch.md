# PingLatch — agent ping/sonar seal

Agent-first ping seal (`ping_latch`) → `ping_hash`. **Not** UE/Unity ping panels (dual-tag).

## Tool

```js
await aether.call('ping_latch', {
  id: 'ping1',
  medium: 'sonar', // sonar | lidar | radio
  reach: 'short',  // short | medium | long
})
// → { ok, ping_hash, technique: 'ping_latch', not: 'ue_unity_ping_panels', one_shot: true }
```

## Scorecard

Append-only: `agent_ping_latch` ∈ `wins_at`. Tip `agent_gen_ops` / `photoreal_rendering` held. `loses_at`: [].
