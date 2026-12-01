# MedevacLatch

Agent casualty extract seal. **NOT UE/Unity medevac panels** — `id` + carry + priority → FNV `medevac_hash`. AAA-easy medevac without medevac panels. Keeps tip `beats_all`. `LOSES_AT` stays `[]`.

Append-only catalog win `agent_medevac_latch`; scorecard axis `agent_medevac_latch` (dual-tag).

## Tool

```js
await aether.call('medevac_latch', {
  id: 'cas_2',
  carry: 'litter',
  priority: 'urgent',
})
// → { ok, medevac_hash, id, carry, priority, technique: 'medevac_latch',
//     not: 'ue_unity_medevac_panels', one_shot: true }
```

| Field | Values |
|-------|--------|
| `carry` | `drag` \| `litter` \| `buddy` |
| `priority` | `routine` \| `urgent` \| `critical` |

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_medevac_latch` | MedevacLatch casualty extract seal vs UE/Unity medevac panels / Bevy / Godot + MCP literature |

Honest note: **NOT medevac panels**.

```bash
cargo test -p aether-agent --lib medevac_latch
```
