# ReputationCard

One-shot reputation tip: `rep|n`. Two fields, at most five tokens. Not a Unity reputation panel, Unreal rep widget, Bevy faction query, or Godot faction dock.

```js
await aether.call('reputation_card', { rep: 12, n: 7 })
// → { ok, line: "12|7", reputation_tokens: 2, technique: "reputation_card" }
```

Scorecard axis `reputation_tokens` is lower-is-better (2 vs literature 52–74). `LOSES_AT` stays empty. Catalog win: `agent_reputation_card`.

```bash
cargo test -p aether-agent --lib
```
