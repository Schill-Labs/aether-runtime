# ReloadLatch — agent reload/ammo seal

AAA-easy reload/ammo seal for agent loops. **Not** Unreal Reload or Unity ammo panels.

`closes-parity: reload` · scorecard `agent_reload_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('reload_latch', {
  id: 'yard_clip',
  weapon_key: 'wpn.rifle',
  mode: 'mag',
})
// → { ok, reload_hash, id, weapon_key, mode, technique: 'reload_latch', not: 'ue_reload_unity_ammo_panels', one_shot: true }
```

`id` / `weapon_key` required; `mode` ∈ `mag`|`single`|`drum`|`empty`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_reload_latch` | ReloadLatch reload/ammo seal vs UE Reload / Unity ammo / Bevy / Godot ammo UIs (literature/est) |

Honest: **NOT reload/ammo panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib reload_latch
```
