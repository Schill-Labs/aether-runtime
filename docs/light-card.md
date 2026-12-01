# LightCard

One-shot light tip: `lux|n`. Two fields, at most five tokens. Not a Unity light probe, Unreal light widget, Bevy light query, or Godot light dock.

```js
await aether.call('light_card', { lux: 40, n: 2 })
// → { ok, line: "40|2", light_tokens: 2, technique: "light_card" }
```

Scorecard axis `light_tokens` is lower-is-better (2 vs literature 24–46). `LOSES_AT` stays empty. Catalog win: `agent_light_card`.

```bash
cargo test -p aether-agent --lib
```
