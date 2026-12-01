# SkinSeal

Recorded frame time for a GPU skinning batch. **64** characters, **30** bones each, two influences. Bone palettes are written every frame and applied in the vertex shader. **Not** an Animation Blueprint or a skeletal-mesh panel.

`SkinFrame::open` asks for a high-performance adapter. On this PC that is **AMD Radeon RX 7900 XTX (Vulkan)**.

`cargo bench -p aether-render --bench skin_frame`:

| Run | ms/frame |
|---|---|
| 1 | 0.1050 |
| 2 | 0.0894 |

`agent_skin_frame_ms` uses a ceiling of **0.12 ms**, above the slower run. The other four numbers are **16 ms frame budgets**, not measured frames from those engines. 16 / 0.12 is about 133× under that budget.

```js
await aether.call('skin_seal', { chars: 64 })
// → { recorded_ms: 0.12, bones: 30, influences: 2, live: false }
```

```bash
cargo test -p aether-agent --lib
```
