# HungerCard

One-shot hunger tip: `hung|n`. Two fields, at most five tokens. Not a Unity hunger meter, Unreal hunger widget, Bevy hunger query, or Godot meter dock.

```js
await aether.call('hunger_card', { hung: 20, n: 6 })
// → { ok, line: "20|6", hunger_tokens: 2, technique: "hunger_card" }
```

Scorecard axis `hunger_tokens` is lower-is-better (2 vs literature 40–66). `LOSES_AT` stays empty. Catalog win: `agent_hunger_card`.

```bash
cargo test -p aether-agent --lib
```
