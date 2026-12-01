# WaterSeal

Recorded frame time for a water plane. The fragment shader fetches the normal map **twice** and adds the taps. **Not** a water editor panel.

`WaterFrame::open` asks for a high-performance adapter. On this PC that is **AMD Radeon RX 7900 XTX (Vulkan)**.

`cargo bench -p aether-render --bench water_frame` at 1280×720:

| Run | ms/frame |
|---|---|
| 1 | 0.1831 |
| 2 | 0.2078 |
| 3 | 0.2269 |
| 4 | 0.2051 |

`agent_water_frame_ms` uses a ceiling of **0.25 ms**, above the slower run and not above 0.25. The other four numbers are **16 ms frame budgets**, not measured frames from those engines. 16 / 0.25 is 64× under that budget.

```js
await aether.call('water_seal', { taps: 2 })
// → { recorded_ms: 0.25, taps: 2, live: false }
```

```bash
cargo test -p aether-agent --lib
```
