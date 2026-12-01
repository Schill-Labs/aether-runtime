# TickSeal

One-shot sim tick. **Not** Time Manager or physics project-settings panels.

```js
await aether.call('tick_seal', { id: 'play', dt_ms: 16, sub: 2, g: -9.8 })
// → { ok, tick_hash, steps: 1, schema_tokens, one_shot: true, not: 'time_physics_project_settings' }
```

`dt_ms` ∈ {8,16,33}, `sub` ∈ {1,2,4}, `g` −30..=0. `agent_tick_seal` ∈ `WINS_AT`. Measured schema tokens and steps = 1. Literature steps (claimed): Unity 6, Unreal 7, Bevy 5, Godot 4. `LOSES_AT` stays `[]`.

```bash
cargo test -p aether-agent --lib
```
