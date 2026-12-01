# OxygenCard

One-shot oxygen tip: `o2|n`. Two fields, at most five tokens. Not a Unity oxygen meter, Unreal oxygen widget, Bevy oxygen query, or Godot meter dock.

```js
await aether.call('oxygen_card', { o2: 90, n: 4 })
// → { ok, line: "90|4", oxygen_tokens: 2, technique: "oxygen_card" }
```

Scorecard axis `oxygen_tokens` is lower-is-better (2 vs literature 26–48). `LOSES_AT` stays empty. Catalog win: `agent_oxygen_card`.

```bash
cargo test -p aether-agent --lib
```
