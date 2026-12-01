# HpCard

One-shot health tip: `hp|max`. Two fields, at most five tokens. Not a Unity health inspector, Unreal attribute panel, Bevy stat query, or Godot progress bar.

```js
await aether.call('hp_card', { hp: 80, max: 100 })
// → { ok, line: "80|100", hp_tokens: 2, technique: "hp_card" }
```

Scorecard axis `hp_tokens` is lower-is-better (2 vs literature 30–48). `LOSES_AT` stays empty. Catalog win: `agent_hp_card`.

```bash
cargo test -p aether-agent --lib
```
