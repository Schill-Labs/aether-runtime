# FailCard

One-shot failure line for agents: `e|code|step`. Three fields, at most five tokens. Not a Unity console stack, Unreal message log, Bevy panic dump, or Godot error dock.

```js
await aether.call('fail_card', { code: 'nav', step: 2 })
// → { ok: false, line: "e|nav|2", fail_tokens: 3, technique: "fail_card" }
```

Scorecard axis `fail_tokens` is lower-is-better (3 vs literature 60–110). `LOSES_AT` stays empty. Catalog win: `agent_fail_card`.

```bash
cargo test -p aether-agent --lib
```
