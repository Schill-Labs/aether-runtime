# HeatCard

One-shot heat tip: `heat|n`. Two fields, at most five tokens. Not a Unity heat gauge, Unreal heat widget, Bevy heat query, or Godot gauge dock.

```js
await aether.call('heat_card', { heat: 70, n: 2 })
// → { ok, line: "70|2", heat_tokens: 2, technique: "heat_card" }
```

Scorecard axis `heat_tokens` is lower-is-better (2 vs literature 28–52). `LOSES_AT` stays empty. Catalog win: `agent_heat_card`.

```bash
cargo test -p aether-agent --lib
```
