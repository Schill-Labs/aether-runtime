# CoverLatch

Agent take-cover seal. **NOT UE/Unity cover panels** — `id` + stance + exposure → FNV `cover_hash`. AAA-easy cover without cover panels. Keeps tip `beats_all`. `LOSES_AT` stays `[]`.

Append-only catalog win `agent_cover_latch`; scorecard axis `agent_cover_latch` (dual-tag).

## Tool

```js
await aether.call('cover_latch', {
  id: 'c1',
  stance: 'crouch',
  exposure: 'half',
})
// → { ok, cover_hash, id, stance, exposure, technique: 'cover_latch',
//     not: 'ue_unity_cover_panels', one_shot: true }
```

| Field | Values |
|-------|--------|
| `stance` | `crouch` \| `prone` \| `stand` |
| `exposure` | `full` \| `half` \| `blind` |

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_cover_latch` | CoverLatch take-cover seal vs UE/Unity cover panels / Bevy / Godot + MCP literature |

Honest note: **NOT cover panels**.

```bash
cargo test -p aether-agent --lib cover_latch
```
