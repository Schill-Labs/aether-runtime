# BaitLatch

Agent bait/lure seal. **NOT UE/Unity bait panels** — `id` + lure + pull → FNV `bait_hash`. AAA-easy bait without bait panels. Keeps tip `beats_all`. `LOSES_AT` stays `[]`.

Append-only catalog win `agent_bait_latch`; scorecard axis `agent_bait_latch` (dual-tag).

## Tool

```js
await aether.call('bait_latch', {
  id: 'b1',
  lure: 'loot',
  pull: 'soft',
})
// → { ok, bait_hash, id, lure, pull, technique: 'bait_latch',
//     not: 'ue_unity_bait_panels', one_shot: true }
```

| Field | Values |
|-------|--------|
| `lure` | `loot` \| `distress` \| `idle` |
| `pull` | `soft` \| `strong` \| `forced` |

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_bait_latch` | BaitLatch bait/lure seal vs UE/Unity bait panels / Bevy / Godot + MCP literature |

Honest note: **NOT bait panels**.

```bash
cargo test -p aether-agent --lib bait_latch
```
