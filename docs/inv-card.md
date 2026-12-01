# InvCard

One-shot inventory tip: `slot|item|n`. Three fields, at most five tokens. Not a Unity inventory inspector, Unreal item panel, Bevy inventory query, or Godot item list.

```js
await aether.call('inv_card', { slot: 1, item: 'potion', n: 2 })
// → { ok, line: "1|potion|2", inv_tokens: 3, technique: "inv_card" }
```

Scorecard axis `inv_tokens` is lower-is-better (3 vs literature 50–90). `LOSES_AT` stays empty. Catalog win: `agent_inv_card`.

```bash
cargo test -p aether-agent --lib
```
