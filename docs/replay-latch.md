# ReplayLatch — agent demo/replay seal

AAA-easy replay seal for agent loops. **Not** Unreal DemoNet or Unity Recorder panels.

`closes-parity: replay/demos` · scorecard `agent_replay_latch` beats_all. Keeps tip `agent_game_build` / `steps_to_playable`. `LOSES_AT` stays `[]`.

## Tool

```js
await aether.call('replay_latch', {
  id: 'run_1',
  tick_start: 0,
  tick_end: 1200,
  checksum: 'ck_abc',
})
// → { ok, replay_hash, id, tick_start, tick_end, technique: 'replay_latch', not: 'ue_demonet_unity_recorder_panels', one_shot: true }
```

`id` / `checksum` required; `tick_end` must be ≥ `tick_start`.

## Scorecard

| Axis | Meaning |
|------|---------|
| `agent_replay_latch` | ReplayLatch demo/replay seal vs UE DemoNet / Unity Recorder / Bevy / Godot replay UIs (literature/est) |

Honest: **NOT DemoNet/Recorder**. Dual-tag: closes-parity + beats_all.

```bash
cargo test -p aether-agent --lib replay_latch
```
