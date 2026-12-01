# FuelCard

One-shot fuel tip: `fuel|n`. Two fields, at most five tokens. Not a Unity fuel gauge, Unreal fuel widget, Bevy fuel query, or Godot gauge dock.

```js
await aether.call('fuel_card', { fuel: 40, n: 8 })
// → { ok, line: "40|8", fuel_tokens: 2, technique: "fuel_card" }
```

Scorecard axis `fuel_tokens` is lower-is-better (2 vs literature 24–46). `LOSES_AT` stays empty. Catalog win: `agent_fuel_card`.

```bash
cargo test -p aether-agent --lib
```
