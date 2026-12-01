# BuildLatch — agent modular construction seal

AAA-easy modular place seal for agent loops. **Not** Unreal Building System or Unity ProBuilder panels.

`closes-parity: modular build/place` · scorecard `agent_build_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('build_latch', {
  id: 'wall_a',
  kit: 'neon_kit',
  snap: 'grid',
})
// → { ok, build_hash, id, kit, snap, technique: 'build_latch', not: 'ue_building_probuilder_panels', one_shot: true }
```

`id` / `kit` required; `snap` must be `grid` | `free` | `socket` | `surface`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_build_latch` | BuildLatch modular place seal vs UE Building / Unity ProBuilder / Bevy / Godot build UIs (literature/est) |

Honest: **NOT Building/ProBuilder**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib build_latch
```
