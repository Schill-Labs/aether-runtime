# ThirstCard

One-shot thirst tip: `thirst|n`. Two fields, at most five tokens. Not a Unity thirst meter, Unreal thirst widget, Bevy thirst query, or Godot meter dock.

```js
await aether.call('thirst_card', { thirst: 15, n: 4 })
// → { ok, line: "15|4", thirst_tokens: 2, technique: "thirst_card" }
```

Scorecard axis `thirst_tokens` is lower-is-better (2 vs literature 22–44). `LOSES_AT` stays empty. Catalog win: `agent_thirst_card`.

```bash
cargo test -p aether-agent --lib
```
