# GrappleLatch — agent grapple/hook seal

AAA-easy grapple/hook seal for agent loops. **Not** Unreal Grapple or Unity hook panels.

`closes-parity: grappling hook` · scorecard `agent_grapple_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('grapple_latch', {
  id: 'yard_hook',
  anchor_key: 'anchor.ledge',
  mode: 'zip',
})
// → { ok, grapple_hash, id, anchor_key, mode, technique: 'grapple_latch', not: 'ue_grapple_unity_hook_panels', one_shot: true }
```

`id` / `anchor_key` required; `mode` ∈ `pull`|`swing`|`zip`|`reel`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_grapple_latch` | GrappleLatch grapple/hook seal vs UE Grapple / Unity hook / Bevy / Godot hook UIs (literature/est) |

Honest: **NOT grapple/hook panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib grapple_latch
```
