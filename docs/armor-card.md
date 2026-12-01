# ArmorCard

One-shot armor tip: `arm|n`. Two fields, at most five tokens. Not a Unity armor bar, Unreal armor widget, Bevy armor query, or Godot bar dock.

```js
await aether.call('armor_card', { arm: 50, n: 3 })
// → { ok, line: "50|3", armor_tokens: 2, technique: "armor_card" }
```

Scorecard axis `armor_tokens` is lower-is-better (2 vs literature 34–58). `LOSES_AT` stays empty. Catalog win: `agent_armor_card`.

```bash
cargo test -p aether-agent --lib
```
