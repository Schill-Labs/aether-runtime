# PingCard

One-shot map ping: `x|z`. Two fields, at most five tokens. Not a Unity minimap inspector, Unreal ping widget, Bevy marker query, or Godot map dock.

```js
await aether.call('ping_card', { x: 1, z: 4 })
// → { ok, line: "1|4", ping_tokens: 2, technique: "ping_card" }
```

Scorecard axis `ping_tokens` is lower-is-better (2 vs literature 30–54). `LOSES_AT` stays empty. Catalog win: `agent_ping_card`.

```bash
cargo test -p aether-agent --lib
```
