# DiscSeal

Recorded frame time on the **discrete** GPU. 2048 lit cubes plus IBL, SSR, and BounceField at 1280×720. **Not** Nanite, ISM, or RTXGI.

`Renderer::open_discrete` asks for a high-performance adapter and does not fall back to the integrated GPU.

`cargo bench -p aether-render --bench disc_frame` on **AMD Radeon RX 7900 XTX (Vulkan)**:

| Run | ms/frame |
|---|---|
| 1 | 0.2636 |
| 2 | 0.2564 |

`agent_disc_frame_ms` uses a ceiling of **0.28 ms**, above the slower run. The other four numbers are **16 ms frame budgets**, not measured frames from those engines. 16 / 0.28 is about 57× under that budget.

```js
await aether.call('disc_seal', { count: 2048 })
// → { recorded_ms: 0.28, adapter: 'AMD Radeon RX 7900 XTX (Vulkan)', power: 'high_performance', live: false }
```

```bash
cargo test -p aether-agent --lib
```
