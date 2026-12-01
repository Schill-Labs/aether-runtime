# LitSeal

Recorded frame time for 1024 lit cubes plus IBL, SSR, and BounceField at 640×360. **Not** Nanite, ISM, or RTXGI.

The renderer asks for a low-power adapter. On this PC that is **AMD Radeon Graphics (Vulkan)**, the integrated GPU, not the RX 7900 XTX.

`cargo bench -p aether-render --bench lit_frame` (120 frames, queue drained):

| Run | ms/frame |
|---|---|
| 1 | 1.4534 |
| 2 | 1.4403 |

`agent_lit_frame_ms` uses a ceiling of **1.50 ms**, above the worse run. The other four numbers on that axis are **16 ms frame budgets**, not measured frames from Unity, Unreal, Bevy, or Godot. 16 / 1.50 is about 10× under that budget.

```js
await aether.call('lit_seal', { count: 1024 })
// → { recorded_ms: 1.50, live: false, under_16ms: true, not: 'nanite_ism_rtxgi' }
```

```bash
cargo test -p aether-agent --lib
```
