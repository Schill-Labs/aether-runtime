# JamLatch

Agent radio/sensor jam seal. **NOT UE/Unity jam panels** — `id` + band + radius → FNV `jam_hash`. AAA-easy jam without jam panels. Keeps tip `beats_all`. `LOSES_AT` stays `[]`.

Append-only catalog win `agent_jam_latch`; scorecard axis `agent_jam_latch` (dual-tag).

## Tool

```js
await aether.call('jam_latch', {
  id: 'j1',
  band: 'radio',
  radius: 'mid',
})
// → { ok, jam_hash, id, band, radius, technique: 'jam_latch',
//     not: 'ue_unity_jam_panels', one_shot: true }
```

| Field | Values |
|-------|--------|
| `band` | `radio` \| `gps` \| `sensor` |
| `radius` | `near` \| `mid` \| `wide` |

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_jam_latch` | JamLatch radio/sensor jam seal vs UE/Unity jam panels / Bevy / Godot + MCP literature |

Honest note: **NOT jam panels**.

```bash
cargo test -p aether-agent --lib jam_latch
```
