# NoiseCard

One-shot noise tip: `noise|n`. Two fields, at most five tokens. Not a Unity noise meter, Unreal noise widget, Bevy audio query, or Godot meter dock.

```js
await aether.call('noise_card', { noise: 8, n: 2 })
// → { ok, line: "8|2", noise_tokens: 2, technique: "noise_card" }
```

Scorecard axis `noise_tokens` is lower-is-better (2 vs literature 42–72). `LOSES_AT` stays empty. Catalog win: `agent_noise_card`.

```bash
cargo test -p aether-agent --lib
```
