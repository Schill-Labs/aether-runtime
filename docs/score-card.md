# ScoreCard

One-shot score tip: `score|goal`. Two fields, at most five tokens. Not a Unity scoreboard inspector, Unreal widget, Bevy UI query, or Godot label dump.

```js
await aether.call('score_card', { score: 12, goal: 20 })
// → { ok, line: "12|20", score_tokens: 2, technique: "score_card" }
```

Scorecard axis `score_tokens` is lower-is-better (2 vs literature 24–40). `LOSES_AT` stays empty. Catalog win: `agent_score_card`.

```bash
cargo test -p aether-agent --lib
```
