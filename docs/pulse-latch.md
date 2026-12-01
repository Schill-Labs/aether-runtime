# PulseLatch density

Recorded 5k marker FPS. **Not** Nanite or ISM. A stub/no-GPU bench stays at 45 and does not beat.

`cargo bench -p aether-render --bench density_fps -- --json` on AMD Radeon RX 7900 XTX (Vulkan), 1280×720, 5000 quads:

| Window | FPS |
|---|---|
| 60 frames | 5812 |
| 240 frames | 11458 |

Scorecard `density_fps_5k` uses the **lower** sample, **5812**, versus Unreal 120 (≥2× bar is 240).

```js
await aether.call('pulse_latch', { instances: 5000 })
// → { ok, recorded_fps: 5812, live: false, source: 'recorded_bench', beats_unreal_120: true }
```

`live: false` — this call seals the recorded bench. It does not re-time the GPU.

```bash
cargo test -p aether-agent --lib
```
