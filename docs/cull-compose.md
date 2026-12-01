# CullCompose

One-shot LOD bands + cull distance. Not Nanite, not a Unity LOD Group panel, not a Godot visibility-range dock.

```js
await aether.call('cull_compose', { id: 'hero', lods: '0:40,1:90,2:180', cull_m: 400 })
// → { ok, cull_hash, lod_count, steps: 1, schema_tokens,
//     technique: 'cull_compose', not: 'nanite_lod_group', one_shot: true }
```

`lods` is `band:meters` (bands 0,1,2,…, distances strictly increasing, 1..=4). `cull_m` must sit past the last band.

## Scorecard

`agent_cull_compose` ∈ `WINS_AT`. Measured schema tokens and steps = 1 versus literature LOD/cull editor steps (Unity 6, Unreal 6, Bevy 5, Godot 4). Step advantage ≥ 2×. Index margin ≥ +0.15. `LOSES_AT` stays `[]`.

```bash
cargo test -p aether-agent --lib cull_compose
```
