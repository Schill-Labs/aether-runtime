# RageCard

One-shot rage tip: `rage|ok`. Two fields, at most five tokens. Not a Unity rage meter, Unreal fury widget, Bevy rage query, or Godot meter dock.

```js
await aether.call('rage_card', { rage: 'high', ok: true })
// → { ok, line: "high|1", rage_tokens: 2, technique: "rage_card" }
```

Scorecard axis `rage_tokens` is lower-is-better (2 vs literature 26–48). `LOSES_AT` stays empty. Catalog win: `agent_rage_card`.

```bash
cargo test -p aether-agent --lib
```
