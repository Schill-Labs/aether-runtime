# LoadCard

One-shot load tip: `pct|state`. Two fields, at most five tokens. Not a Unity loading inspector, Unreal load widget, Bevy asset query, or Godot progress dock.

```js
await aether.call('load_card', { pct: 80, state: 'ready' })
// → { ok, line: "80|ready", load_tokens: 2, technique: "load_card" }
```

Scorecard axis `load_tokens` is lower-is-better (2 vs literature 28–50). `LOSES_AT` stays empty. Catalog win: `agent_load_card`.

```bash
cargo test -p aether-agent --lib
```
