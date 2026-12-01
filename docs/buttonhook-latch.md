# ButtonhookLatch

Agent buttonhook entry seal. **NOT UE/Unity CQB panels** — `id` + hand + pace → FNV `buttonhook_hash`. AAA-easy buttonhook without CQB panels. Keeps tip `beats_all`. `LOSES_AT` stays `[]`.

Append-only catalog win `agent_buttonhook_latch`; scorecard axis `agent_buttonhook_latch` (dual-tag).

## Tool

```js
await aether.call('buttonhook_latch', {
  id: 'b1',
  hand: 'left',
  pace: 'flow',
})
// → { ok, buttonhook_hash, id, hand, pace, technique: 'buttonhook_latch',
//     not: 'ue_unity_cqb_panels', one_shot: true }
```

| Field | Values |
|-------|--------|
| `hand` | `left` \| `right` |
| `pace` | `slow` \| `flow` \| `dynamic` |

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_buttonhook_latch` | ButtonhookLatch entry seal vs UE/Unity CQB panels / Bevy / Godot + MCP literature |

Honest note: **NOT CQB panels**.

```bash
cargo test -p aether-agent --lib buttonhook_latch
```
