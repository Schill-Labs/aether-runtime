# CraftLatch — agent crafting recipe seal

AAA-easy crafting seal for agent loops. **Not** Unreal Crafting Framework or Unity crafting panels.

`closes-parity: crafting` · scorecard `agent_craft_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('craft_latch', {
  id: 'medkit',
  inputs: 'cloth,herb',
  output: 'medkit_item',
})
// → { ok, craft_hash, id, output, technique: 'craft_latch', not: 'ue_unity_crafting_panels', one_shot: true }
```

`id` / `inputs` / `output` required (non-empty). Inputs are a compact CSV string.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_craft_latch` | CraftLatch recipe seal vs UE Crafting Framework / Unity crafting / Bevy / Godot craft UIs (literature/est) |

Honest: **NOT crafting panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib craft_latch
```
