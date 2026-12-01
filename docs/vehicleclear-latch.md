# VehicleclearLatch

Agent vehicle-clear seal. **NOT UE/Unity CQB panels** — `id` + vehicle + approach → FNV `vehicleclear_hash`. AAA-easy vehicleclear without CQB panels. Keeps tip `beats_all`. `LOSES_AT` stays `[]`.

Append-only catalog win `agent_vehicleclear_latch`; scorecard axis `agent_vehicleclear_latch` (dual-tag).

## Tool

```js
await aether.call('vehicleclear_latch', {
  id: 'v1',
  vehicle: 'van',
  approach: 'near',
})
// → { ok, vehicleclear_hash, id, vehicle, approach, technique: 'vehicleclear_latch',
//     not: 'ue_unity_cqb_panels', one_shot: true }
```

| Field | Values |
|-------|--------|
| `vehicle` | `car` \| `van` \| `bus` \| `truck` |
| `approach` | `near` \| `far` \| `rear` |

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_vehicleclear_latch` | VehicleclearLatch vehicle-clear seal vs UE/Unity CQB panels / Bevy / Godot + MCP literature |

Honest note: **NOT CQB panels**.

```bash
cargo test -p aether-agent --lib vehicleclear_latch
```
