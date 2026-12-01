# ShadowSeal

Recorded frame time for a **9-tap PCF** depth shadow. A 2048² shadow map, then a color pass that samples it nine times. 64 boxes and a ground plane at 1280×720. **Not** variance shadow maps, contact-hardening shadows, or ray-traced shadows.

`ShadowFrame::open` asks for a high-performance adapter. On this PC that is **AMD Radeon RX 7900 XTX (Vulkan)**.

`cargo bench -p aether-render --bench shadow_frame`:

| Run | ms/frame |
|---|---|
| 1 | 0.1307 |
| 2 | 0.1254 |

`agent_shadow_frame_ms` uses a ceiling of **0.15 ms**, above the slower run. The other four numbers are **16 ms frame budgets**, not measured frames from those engines. 16 / 0.15 is about 107× under that budget.

```js
await aether.call('shadow_seal', { map: 2048 })
// → { recorded_ms: 0.15, taps: 9, technique: 'pcf9', live: false }
```

```bash
cargo test -p aether-agent --lib
```
