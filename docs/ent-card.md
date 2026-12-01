# EntCard

One-shot entity tip for agents: `id|kind`. Two fields, at most five tokens. Not a Unity inspector, Unreal details panel, Bevy component query, or Godot node inspector.

```js
await aether.call('ent_card', { id: 7, kind: 'orb' })
// → { ok, line: "7|orb", ent_tokens: 2, technique: "ent_card" }
```

Scorecard axis `ent_tokens` is lower-is-better (2 vs literature 55–100). `LOSES_AT` stays empty. Catalog win: `agent_ent_card`.

```bash
cargo test -p aether-agent --lib
```
