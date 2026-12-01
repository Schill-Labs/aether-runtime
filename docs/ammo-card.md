# AmmoCard

One-shot ammo tip: `mag|reserve`. Two fields, at most five tokens. Not a Unity ammo inspector, Unreal weapon panel, Bevy gun query, or Godot ammo label.

```js
await aether.call('ammo_card', { mag: 12, reserve: 30 })
// → { ok, line: "12|30", ammo_tokens: 2, technique: "ammo_card" }
```

Scorecard axis `ammo_tokens` is lower-is-better (2 vs literature 22–36). `LOSES_AT` stays empty. Catalog win: `agent_ammo_card`.

```bash
cargo test -p aether-agent --lib
```
