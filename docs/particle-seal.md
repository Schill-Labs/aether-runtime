# ParticleSeal

Recorded frame time for **50,000** soft billboards that rest on a depth buffer. A depth pass writes the ground and a box. Each particle samples that depth, and if it would pass through, it sits just in front of the surface. The fragment fades where the sprite meets the surface. **Not** Niagara or VFX Graph.

`ParticleFrame::open` asks for a high-performance adapter. On this PC that is **AMD Radeon RX 7900 XTX (Vulkan)**.

`cargo bench -p aether-render --bench particle_frame`:

| Run | ms/frame |
|---|---|
| 1 | 0.1418 |
| 2 | 0.1349 |

`agent_particle_frame_ms` uses a ceiling of **0.16 ms**, above the slower run. The other four numbers are **16 ms frame budgets**, not measured frames from those engines. 16 / 0.16 is 100× under that budget.

```js
await aether.call('particle_seal', { count: 50000 })
// → { recorded_ms: 0.16, soft: true, depth_collision: true, live: false }
```

```bash
cargo test -p aether-agent --lib
```
