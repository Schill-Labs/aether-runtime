# AoSeal

Recorded frame time for a screen-space AO sample. The scene depth is 1280×720. The AO pass is **half resolution** and reads the center depth plus **four** neighbor taps. **Not** GTAO or an AO volume panel.

`AoFrame::open` asks for a high-performance adapter. On this PC that is **AMD Radeon RX 7900 XTX (Vulkan)**.

`cargo bench -p aether-render --bench ao_frame`:

| Run | ms/frame |
|---|---|
| 1 | 0.1793 |
| 2 | 0.1134 |
| 3 | 0.0926 |

`agent_ao_frame_ms` uses a ceiling of **0.22 ms**, above the slower run and not above 0.35. The other four numbers are **16 ms frame budgets**, not measured frames from those engines. 16 / 0.22 is about 73× under that budget.

```js
await aether.call('ao_seal', { taps: 4 })
// → { recorded_ms: 0.22, half_res: true, taps: 4, live: false }
```

```bash
cargo test -p aether-agent --lib
```
