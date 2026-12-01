# BloomSeal

Recorded frame time for a bloom chain. A 1280×720 scene, a luminance threshold, then a **5-tap** horizontal blur and a **5-tap** vertical blur at half resolution. **Not** a bloom volume panel.

`BloomFrame::open` asks for a high-performance adapter. On this PC that is **AMD Radeon RX 7900 XTX (Vulkan)**.

`cargo bench -p aether-render --bench bloom_frame`:

| Run | ms/frame |
|---|---|
| 1 | 0.1241 |
| 2 | 0.1484 |
| 3 | 0.1275 |

`agent_bloom_frame_ms` uses a ceiling of **0.18 ms**, above the slower run and not above 0.30. The other four numbers are **16 ms frame budgets**, not measured frames from those engines. 16 / 0.18 is about 89× under that budget.

```js
await aether.call('bloom_seal', { taps: 5 })
// → { recorded_ms: 0.18, threshold: 0.65, half_res: true, live: false }
```

```bash
cargo test -p aether-agent --lib
```
