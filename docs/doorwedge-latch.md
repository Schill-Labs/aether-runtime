# DoorwedgeLatch

Agent door-wedge seal. **NOT UE/Unity door panels** — `id` + side + hold → FNV `doorwedge_hash`. AAA-easy doorwedge without door panels. Keeps tip `beats_all`. `LOSES_AT` stays `[]`.

Append-only catalog win `agent_doorwedge_latch`; scorecard axis `agent_doorwedge_latch` (dual-tag).

## Tool

```js
await aether.call('doorwedge_latch', {
  id: 'd1',
  side: 'hinge',
  hold: 'hard',
})
// → { ok, doorwedge_hash, id, side, hold, technique: 'doorwedge_latch',
//     not: 'ue_unity_door_panels', one_shot: true }
```

| Field | Values |
|-------|--------|
| `side` | `hinge` \| `latch` \| `both` |
| `hold` | `soft` \| `hard` \| `kick` |

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_doorwedge_latch` | DoorwedgeLatch door-wedge seal vs UE/Unity door panels / Bevy / Godot + MCP literature |

Honest note: **NOT door panels**.

```bash
cargo test -p aether-agent --lib doorwedge_latch
```
