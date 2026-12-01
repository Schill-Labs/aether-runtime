# FrameSeal

One-shot frame-gen **recipe** seal. Not DLSS, FSR, or XeSS. Intent Weave keeps present-latency benches. `present_fps_authored` is `base_fps * factor`, not a GPU measurement.

```js
await aether.call('frame_seal', { id: 'cam', base_fps: 60, factor: 2 })
// → { ok, frame_hash, present_fps_authored: 120, authored: true, steps: 1,
//     schema_tokens, technique: 'frame_seal', not: 'dlss_fsr_xess', one_shot: true }
```

`base_fps` ∈ {24,30,60,120}, `factor` ∈ {2,3,4}.

## Scorecard

`agent_frame_seal` ∈ `WINS_AT`. Measured schema tokens and steps = 1 versus literature plugin/settings steps (Unity 6, Unreal 7, Bevy 10, Godot 5). Step advantage ≥ 2×. Index margin ≥ +0.15. `LOSES_AT` stays `[]`.

```bash
cargo test -p aether-agent --lib frame_seal
```
