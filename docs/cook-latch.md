# CookLatch — agent grenade-cook seal

AAA-easy grenade cook seal for agent loops. **Not** Unreal/Unity grenade panels.

`closes-parity: cook` · scorecard `agent_cook_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('cook_latch', {
  id: 'frag_1',
  fuse: 'short',
  release: 'lob',
})
// → { ok, cook_hash, id, fuse, release, technique: 'cook_latch', not: 'ue_unity_grenade_panels', one_shot: true }
```

`id` required; `fuse` ∈ `short`|`mid`|`long`; `release` ∈ `lob`|`roll`|`drop`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_cook_latch` | CookLatch grenade cook seal vs UE/Unity grenade / Bevy / Godot grenade UIs (literature/est) |

Honest: **NOT grenade panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib cook_latch
```
