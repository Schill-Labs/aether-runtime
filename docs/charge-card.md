# ChargeCard

One-shot charge tip: `chg|n`. Two fields, at most five tokens. Not a Unity charge bar, Unreal charge widget, Bevy charge query, or Godot bar dock.

```js
await aether.call('charge_card', { chg: 5, n: 2 })
// → { ok, line: "5|2", charge_tokens: 2, technique: "charge_card" }
```

Scorecard axis `charge_tokens` is lower-is-better (2 vs literature 32–56). `LOSES_AT` stays empty. Catalog win: `agent_charge_card`.

```bash
cargo test -p aether-agent --lib
```
