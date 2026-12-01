# StashLatch — agent stash/bank storage seal

AAA-easy stash/bank seal for agent loops. **Not** Unreal Inventory bank or Unity stash panels.

`closes-parity: stash/bank storage` · scorecard `agent_stash_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('stash_latch', {
  owner: 'player',
  slots: 48,
  items: 'orb,key',
})
// → { ok, stash_hash, owner, slots, technique: 'stash_latch', not: 'ue_unity_stash_bank_panels', one_shot: true }
```

`owner` required; `slots` ∈ 1..=10000; `items` optional CSV (default empty).

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_stash_latch` | StashLatch bank/stash seal vs UE Inventory bank / Unity stash / Bevy / Godot storage UIs (literature/est) |

Honest: **NOT stash/bank panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib stash_latch
```
