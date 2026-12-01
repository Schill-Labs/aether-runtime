# NavCard

One-shot nav tip: `goal|dist|ok`. Three fields, at most five tokens. Not a Unity navmesh inspector, Unreal path debug, Bevy nav query, or Godot navigation dock.

```js
await aether.call('nav_card', { goal: 'door', dist: 4, ok: true })
// → { ok, line: "door|4|1", nav_tokens: 3, technique: "nav_card" }
```

Scorecard axis `nav_tokens` is lower-is-better (3 vs literature 42–76). `LOSES_AT` stays empty. Catalog win: `agent_nav_card`.

```bash
cargo test -p aether-agent --lib
```
