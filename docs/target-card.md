# TargetCard

One-shot target tip: `id|dist`. Two fields, at most five tokens. Not a Unity target inspector, Unreal lock-on widget, Bevy target query, or Godot aim dock.

```js
await aether.call('target_card', { id: 7, dist: 4 })
// → { ok, line: "7|4", target_tokens: 2, technique: "target_card" }
```

Scorecard axis `target_tokens` is lower-is-better (2 vs literature 34–58). `LOSES_AT` stays empty. Catalog win: `agent_target_card`.

```bash
cargo test -p aether-agent --lib
```
