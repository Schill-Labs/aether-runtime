# DistractLatch

Agent distraction seal. **NOT UE/Unity distract panels** — `id` + bait + range → FNV `distract_hash`. AAA-easy distract without distract panels. Keeps tip `beats_all`. `LOSES_AT` stays `[]`.

Append-only catalog win `agent_distract_latch`; scorecard axis `agent_distract_latch` (dual-tag).

## Tool

```js
await aether.call('distract_latch', {
  id: 'd1',
  bait: 'noise',
  range: 'mid',
})
// → { ok, distract_hash, id, bait, range, technique: 'distract_latch',
//     not: 'ue_unity_distract_panels', one_shot: true }
```

| Field | Values |
|-------|--------|
| `bait` | `noise` \| `light` \| `object` |
| `range` | `near` \| `mid` \| `far` |

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_distract_latch` | DistractLatch distraction seal vs UE/Unity distract panels / Bevy / Godot + MCP literature |

Honest note: **NOT distract panels**.

```bash
cargo test -p aether-agent --lib distract_latch
```
