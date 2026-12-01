# DepthCard

One-shot depth tip: `depth|n`. Two fields, at most five tokens. Not a Unity depth volume, Unreal water widget, Bevy depth query, or Godot area dock.

```js
await aether.call('depth_card', { depth: 30, n: 5 })
// → { ok, line: "30|5", depth_tokens: 2, technique: "depth_card" }
```

Scorecard axis `depth_tokens` is lower-is-better (2 vs literature 44–76). `LOSES_AT` stays empty. Catalog win: `agent_depth_card`.

```bash
cargo test -p aether-agent --lib
```
