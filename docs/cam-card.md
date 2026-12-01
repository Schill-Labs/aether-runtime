# CamCard

One-shot camera tip for agents: `x|z|yaw`. Three fields, at most five tokens. Not a Unity camera inspector, Unreal camera details, Bevy camera query, or Godot Camera3D dock.

```js
await aether.call('cam_card', { x: 0, z: 4, yaw: 90 })
// → { ok, line: "0|4|90", cam_tokens: 3, technique: "cam_card" }
```

Scorecard axis `cam_tokens` is lower-is-better (3 vs literature 40–70). `LOSES_AT` stays empty. Catalog win: `agent_cam_card`.

```bash
cargo test -p aether-agent --lib
```
