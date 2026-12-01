# StrongwallLatch

Agent strong-wall seal. **NOT UE/Unity CQB panels** — `id` + side + hold → FNV `strongwall_hash`. AAA-easy strongwall without CQB panels. Keeps tip `beats_all`. `LOSES_AT` stays `[]`.

Append-only catalog win `agent_strongwall_latch`; scorecard axis `agent_strongwall_latch` (dual-tag).

## Tool

```js
await aether.call('strongwall_latch', {
  id: 's1',
  side: 'left',
  hold: 'firm',
})
// → { ok, strongwall_hash, id, side, hold, technique: 'strongwall_latch',
//     not: 'ue_unity_cqb_panels', one_shot: true }
```

| Field | Values |
|-------|--------|
| `side` | `left` \| `right` \| `center` |
| `hold` | `brief` \| `firm` \| `long` |

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_strongwall_latch` | StrongwallLatch strong-wall seal vs UE/Unity CQB panels / Bevy / Godot + MCP literature |

Honest note: **NOT CQB panels**.

```bash
cargo test -p aether-agent --lib strongwall_latch
```
