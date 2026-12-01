# WindCard

One-shot wind tip: `wind|n`. Two fields, at most five tokens. Not a Unity wind zone, Unreal wind widget, Bevy wind query, or Godot area dock.

```js
await aether.call('wind_card', { wind: 12, n: 3 })
// → { ok, line: "12|3", wind_tokens: 2, technique: "wind_card" }
```

Scorecard axis `wind_tokens` is lower-is-better (2 vs literature 40–68). `LOSES_AT` stays empty. Catalog win: `agent_wind_card`.

```bash
cargo test -p aether-agent --lib
```
