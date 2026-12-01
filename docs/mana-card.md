# ManaCard

One-shot mana tip: `mp|n`. Two fields, at most five tokens. Not a Unity mana bar, Unreal mana widget, Bevy mana query, or Godot bar dock.

```js
await aether.call('mana_card', { mp: 30, n: 9 })
// → { ok, line: "30|9", mana_tokens: 2, technique: "mana_card" }
```

Scorecard axis `mana_tokens` is lower-is-better (2 vs literature 20–42). `LOSES_AT` stays empty. Catalog win: `agent_mana_card`.

```bash
cargo test -p aether-agent --lib
```
