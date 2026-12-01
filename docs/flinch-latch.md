# FlinchLatch — agent flinch/hitreact seal

AAA-easy flinch/hitreact seal for agent loops. **Not** Unreal HitReact or Unity damage panels.

`closes-parity: flinch` · scorecard `agent_flinch_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('flinch_latch', {
  id: 'yard_flinch',
  region: 'torso',
  intensity: 'medium',
})
// → { ok, flinch_hash, id, region, intensity, technique: 'flinch_latch', not: 'ue_hitreact_unity_damage_panels', one_shot: true }
```

`id` required; `region` ∈ `head`|`torso`|`limb`; `intensity` ∈ `light`|`medium`|`heavy`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_flinch_latch` | FlinchLatch flinch/hitreact seal vs UE HitReact / Unity damage / Bevy / Godot damage UIs (literature/est) |

Honest: **NOT damage panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib flinch_latch
```
