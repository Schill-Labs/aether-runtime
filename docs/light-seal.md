# LightSeal

One-shot key light. **Not** a light-component inspector.

```js
await aether.call('light_seal', { id: 'key', kind: 'sun', lux: 80000, k: 5600 })
// → { ok, light_hash, steps: 1, schema_tokens, one_shot: true, not: 'light_component_inspector' }
```

`kind` sun|spot|point, `lux` 1..=100000, `k` kelvin 1000..=12000. `agent_light_seal` ∈ `WINS_AT`. Measured schema tokens and steps = 1. Literature steps (claimed): Unity 5, Unreal 6, Bevy 5, Godot 4. `LOSES_AT` stays `[]`.

```bash
cargo test -p aether-agent --lib
```
