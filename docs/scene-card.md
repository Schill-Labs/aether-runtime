# SceneCard

One-shot scene tip for agents: `name|count`. Two fields, at most five tokens. Not a Unity hierarchy, Unreal outliner, Bevy world query, or Godot scene tree.

```js
await aether.call('scene_card', { name: 'neon', n: 3 })
// → { ok, line: "neon|3", scene_tokens: 2, technique: "scene_card" }
```

Scorecard axis `scene_tokens` is lower-is-better (2 vs literature 80–140). `LOSES_AT` stays empty. Catalog win: `agent_scene_card`.

```bash
cargo test -p aether-agent --lib
```
