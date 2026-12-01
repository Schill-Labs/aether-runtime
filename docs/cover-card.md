# CoverCard

One-shot cover tip: `cover|ok`. Two fields, at most five tokens. Not a Unity cover volume, Unreal cover details, Bevy cover query, or Godot area dock.

```js
await aether.call('cover_card', { cover: 'low', ok: true })
// → { ok, line: "low|1", cover_tokens: 2, technique: "cover_card" }
```

Scorecard axis `cover_tokens` is lower-is-better (2 vs literature 34–62). `LOSES_AT` stays empty. Catalog win: `agent_cover_card`.

```bash
cargo test -p aether-agent --lib
```
