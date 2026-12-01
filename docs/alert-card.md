# AlertCard

One-shot alert tip: `level|msg`. Two fields, at most five tokens. The message is a short ident, not a sentence. Not a Unity toast inspector, Unreal notification, Bevy log dump, or Godot popup.

```js
await aether.call('alert_card', { level: 2, msg: 'low' })
// → { ok, line: "2|low", alert_tokens: 2, technique: "alert_card" }
```

Scorecard axis `alert_tokens` is lower-is-better (2 vs literature 26–44). `LOSES_AT` stays empty. Catalog win: `agent_alert_card`.

```bash
cargo test -p aether-agent --lib
```
