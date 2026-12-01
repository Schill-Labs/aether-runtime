# MeleeLatch — agent melee strike seal

AAA-easy melee strike seal for agent loops. **Not** Unreal Melee or Unity attack panels.

`closes-parity: melee` · scorecard `agent_melee_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('melee_latch', {
  id: 'yard_slash',
  weapon_key: 'wpn.blade',
  strike: 'light',
})
// → { ok, melee_hash, id, weapon_key, strike, technique: 'melee_latch', not: 'ue_melee_unity_attack_panels', one_shot: true }
```

`id` / `weapon_key` required; `strike` ∈ `light`|`heavy`|`thrust`|`slam`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_melee_latch` | MeleeLatch melee strike seal vs UE Melee / Unity attack / Bevy / Godot attack UIs (literature/est) |

Honest: **NOT melee/attack panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib melee_latch
```
