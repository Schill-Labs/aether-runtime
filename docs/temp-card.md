# TempCard

One-shot temperature tip: `temp|n`. Two fields, at most five tokens. Not a Unity temperature inspector, Unreal temp widget, Bevy climate query, or Godot meter dock.

```js
await aether.call('temp_card', { temp: 22, n: 3 })
// → { ok, line: "22|3", temp_tokens: 2, technique: "temp_card" }
```

Scorecard axis `temp_tokens` is lower-is-better (2 vs literature 36–64). `LOSES_AT` stays empty. Catalog win: `agent_temp_card`.

```bash
cargo test -p aether-agent --lib
```
