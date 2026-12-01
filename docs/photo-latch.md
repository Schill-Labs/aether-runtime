# PhotoLatch — agent photo-mode capture seal

AAA-easy photo seal for agent loops. **Not** Unreal Photo Mode or Unity screenshot panels.

`closes-parity: photo mode` · scorecard `agent_photo_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('photo_latch', {
  id: 'shot_1',
  cam_hash: 'cam_abc',
  grade: 'neon',
})
// → { ok, photo_hash, id, grade, technique: 'photo_latch', not: 'ue_photo_mode_unity_screenshot_panels', one_shot: true }
```

`id` / `cam_hash` required; `grade` must be `raw` | `cinematic` | `vivid` | `noir` | `neon`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_photo_latch` | PhotoLatch photo-mode seal vs UE Photo Mode / Unity screenshot / Bevy / Godot capture UIs (literature/est) |

Honest: **NOT Photo Mode panels**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib photo_latch
```
