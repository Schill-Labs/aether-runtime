# SkySeal

One-shot sky recipe. **Not** Sky Atmosphere or a skybox material editor.

```js
await aether.call('sky_seal', { id: 'noon', pitch: 48, turb: 2.5 })
// → { ok, sky_hash, steps: 1, schema_tokens, one_shot: true, not: 'sky_atmosphere_skybox' }
```

`pitch` −89..=90, `turb` 1..=10. `agent_sky_seal` ∈ `WINS_AT`. Measured schema tokens and steps = 1. Literature sky-editor steps (claimed): Unity 6, Unreal 7, Bevy 8, Godot 5. `LOSES_AT` stays `[]`.

```bash
cargo test -p aether-agent --lib
```
