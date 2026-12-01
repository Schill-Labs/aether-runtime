# StanceCard

One-shot stance tip: `stance|ok`. Two fields, at most five tokens. Not a Unity animator inspector, Unreal stance details, Bevy pose query, or Godot animation dock.

```js
await aether.call('stance_card', { stance: 'crouch', ok: true })
// → { ok, line: "crouch|1", stance_tokens: 2, technique: "stance_card" }
```

Scorecard axis `stance_tokens` is lower-is-better (2 vs literature 28–46). `LOSES_AT` stays empty. Catalog win: `agent_stance_card`.

```bash
cargo test -p aether-agent --lib
```
