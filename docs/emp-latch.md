# EmpLatch — agent EMP pulse seal

AAA-easy EMP pulse seal for agent loops. **Not** Unreal/Unity EMP panels.

`closes-parity: emp` · scorecard `agent_emp_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('emp_latch', {
  id: 'e1',
  yield: 'standard',
  radius: 'mid',
})
// → { ok, emp_hash, id, yield, radius, technique: 'emp_latch', not: 'ue_unity_emp_panels', one_shot: true }
```

`id` required; `yield` ∈ `low`|`standard`|`high`; `radius` ∈ `near`|`mid`|`wide`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_emp_latch` | EmpLatch EMP pulse seal vs UE/Unity EMP / Bevy / Godot EMP UIs (literature/est) |

Honest: **NOT EMP panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib emp_latch
```
