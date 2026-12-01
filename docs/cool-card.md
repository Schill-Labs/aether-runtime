# CoolCard

One-shot cooldown tip: `cd|sec`. Two fields, at most five tokens. Not a Unity cooldown inspector, Unreal cooldown widget, Bevy timer query, or Godot timer dock.

```js
await aether.call('cool_card', { cd: 'dash', sec: 3 })
// → { ok, line: "dash|3", cool_tokens: 2, technique: "cool_card" }
```

Scorecard axis `cool_tokens` is lower-is-better (2 vs literature 22–44). `LOSES_AT` stays empty. Catalog win: `agent_cool_card`.

```bash
cargo test -p aether-agent --lib
```
