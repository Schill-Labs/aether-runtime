# StaminaCard

One-shot stamina tip: `cur|max`. Two fields, at most five tokens. Not a Unity stamina inspector, Unreal attribute, Bevy stat query, or Godot progress bar.

```js
await aether.call('stamina_card', { cur: 40, max: 100 })
// → { ok, line: "40|100", stamina_tokens: 2, technique: "stamina_card" }
```

Scorecard axis `stamina_tokens` is lower-is-better (2 vs literature 24–42). `LOSES_AT` stays empty. Catalog win: `agent_stamina_card`.

```bash
cargo test -p aether-agent --lib
```
