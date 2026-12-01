# ClothSeal

Recorded frame time for a soft cloth strip. **64×12** points. The top row is pinned. Each frame integrates the free points, then runs two distance-constraint passes, then draws the strip. **Not** a cloth editor panel.

`ClothFrame::open` asks for a high-performance adapter. On this PC that is **AMD Radeon RX 7900 XTX (Vulkan)**.

`cargo bench -p aether-render --bench cloth_frame` at 1280×720:

| Run | ms/frame |
|---|---|
| 1 | 0.1697 |
| 2 | 0.1886 |
| 3 | 0.1806 |

`agent_cloth_frame_ms` uses a ceiling of **0.20 ms**, above the slower run and not above 0.20. The other four numbers are **16 ms frame budgets**, not measured frames from those engines. 16 / 0.20 is 80× under that budget.

```js
await aether.call('cloth_seal', { cols: 64 })
// → { recorded_ms: 0.20, pins: 64, rows: 12, live: false }
```

```bash
cargo test -p aether-agent --lib
```
