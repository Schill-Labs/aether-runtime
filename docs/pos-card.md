# PosCard

One-shot position tip: `x|y|z`. Three fields, at most five tokens. Not a Unity transform inspector, Unreal details, Bevy transform query, or Godot Node3D dock.

```js
await aether.call('pos_card', { x: 1, y: 2, z: 3 })
// → { ok, line: "1|2|3", pos_tokens: 3, technique: "pos_card" }
```

Scorecard axis `pos_tokens` is lower-is-better (3 vs literature 30–52). `LOSES_AT` stays empty. Catalog win: `agent_pos_card`.

```bash
cargo test -p aether-agent --lib
```
