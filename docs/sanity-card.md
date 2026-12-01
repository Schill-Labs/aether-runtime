# SanityCard

One-shot sanity tip: `san|n`. Two fields, at most five tokens. Not a Unity sanity meter, Unreal sanity widget, Bevy sanity query, or Godot meter dock.

```js
await aether.call('sanity_card', { san: 80, n: 2 })
// → { ok, line: "80|2", sanity_tokens: 2, technique: "sanity_card" }
```

Scorecard axis `sanity_tokens` is lower-is-better (2 vs literature 48–70). `LOSES_AT` stays empty. Catalog win: `agent_sanity_card`.

```bash
cargo test -p aether-agent --lib
```
