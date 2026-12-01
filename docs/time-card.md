# TimeCard

One-shot timer tip: `t|limit`. Two fields, at most five tokens. Not a Unity timer inspector, Unreal widget, Bevy clock query, or Godot timer dock.

```js
await aether.call('time_card', { t: 30, limit: 90 })
// → { ok, line: "30|90", time_tokens: 2, technique: "time_card" }
```

Scorecard axis `time_tokens` is lower-is-better (2 vs literature 20–34). `LOSES_AT` stays empty. Catalog win: `agent_time_card`.

```bash
cargo test -p aether-agent --lib
```
