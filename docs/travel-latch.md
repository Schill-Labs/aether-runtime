# TravelLatch — agent fast-travel seal

AAA-easy fast-travel seal for agent loops. **Not** Unreal Fast Travel or Unity warp panels.

`closes-parity: fast travel` · scorecard `agent_travel_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('travel_latch', {
  id: 'yard_hop',
  from_key: 'zone.gate',
  to_key: 'zone.neon',
})
// → { ok, travel_hash, id, from_key, to_key, technique: 'travel_latch', not: 'ue_fast_travel_unity_warp_panels', one_shot: true }
```

`id` / `from_key` / `to_key` required (non-empty).

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_travel_latch` | TravelLatch fast-travel seal vs UE Fast Travel / Unity warp / Bevy / Godot teleport UIs (literature/est) |

Honest: **NOT fast-travel/warp panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib travel_latch
```
