# WinCard

One-shot win line for agents: `won|score|time_s`. Three fields, at most five tokens. Not a Unity game-over inspector, Unreal widget, Bevy UI query, or Godot label dump.

```js
await aether.call('win_card', { won: true, score: 12, time_s: 90 })
// → { ok, line: "1|12|90", win_tokens: 3, technique: "win_card" }
```

Scorecard axis `win_tokens` is lower-is-better (3 vs literature 36–64). `LOSES_AT` stays empty. Catalog win: `agent_win_card`.

```bash
cargo test -p aether-agent --lib
```
