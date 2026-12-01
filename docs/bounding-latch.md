# BoundingLatch

Agent bounding-overwatch seal. **NOT UE/Unity CQB panels** — `id` + role + distance → FNV `bounding_hash`. AAA-easy bounding without CQB panels. Keeps tip `beats_all`. `LOSES_AT` stays `[]`.

Append-only catalog win `agent_bounding_latch`; scorecard axis `agent_bounding_latch` (dual-tag).

## Tool

```js
await aether.call('bounding_latch', {
  id: 'b1',
  role: 'leapfrog',
  distance: 'mid',
})
// → { ok, bounding_hash, id, role, distance, technique: 'bounding_latch',
//     not: 'ue_unity_cqb_panels', one_shot: true }
```

| Field | Values |
|-------|--------|
| `role` | `bound` \| `cover` \| `leapfrog` |
| `distance` | `short` \| `mid` \| `long` |

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_bounding_latch` | BoundingLatch bounding-overwatch seal vs UE/Unity CQB panels / Bevy / Godot + MCP literature |

Honest note: **NOT CQB panels**.

```bash
cargo test -p aether-agent --lib bounding_latch
```
