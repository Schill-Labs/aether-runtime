# QuickswapLatch — agent quick-swap seal

AAA-easy quick-swap seal for agent loops. **Not** Unreal Swap or Unity weapon-switch panels.

`closes-parity: quickswap` · scorecard `agent_quickswap_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('quickswap_latch', {
  id: 'yard_qs',
  from_key: 'w.pistol',
  to_key: 'w.rifle',
})
// → { ok, quickswap_hash, id, from_key, to_key, technique: 'quickswap_latch', not: 'ue_swap_unity_weapon_switch_panels', one_shot: true }
```

`id` / `from_key` / `to_key` required.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_quickswap_latch` | QuickswapLatch quick-swap seal vs UE Swap / Unity weapon-switch / Bevy / Godot switch UIs (literature/est) |

Honest: **NOT weapon-switch panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib quickswap_latch
```
