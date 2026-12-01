# ObjectiveCard

One-shot objective tip: `name|pct`. Two fields, at most five tokens. Not a Unity objective tracker, Unreal quest widget, Bevy objective query, or Godot mission list.

```js
await aether.call('objective_card', { name: 'door', pct: 80 })
// → { ok, line: "door|80", objective_tokens: 2, technique: "objective_card" }
```

Scorecard axis `objective_tokens` is lower-is-better (2 vs literature 36–64). `LOSES_AT` stays empty. Catalog win: `agent_objective_card`.

```bash
cargo test -p aether-agent --lib
```
