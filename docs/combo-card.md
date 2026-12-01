# ComboCard

One-shot combo tip: `hits|n`. Two fields, at most five tokens. Not a Unity combo inspector, Unreal combo widget, Bevy hit query, or Godot counter dock.

```js
await aether.call('combo_card', { hits: 3, n: 5 })
// → { ok, line: "3|5", combo_tokens: 2, technique: "combo_card" }
```

Scorecard axis `combo_tokens` is lower-is-better (2 vs literature 36–60). `LOSES_AT` stays empty. Catalog win: `agent_combo_card`.

```bash
cargo test -p aether-agent --lib
```
