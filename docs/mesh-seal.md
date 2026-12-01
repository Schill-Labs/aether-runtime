# MeshSeal

One indexed triangle grid. **1,048,576** triangles at 1280×720. Not instanced. **Not** Nanite or ISM.

`MeshBudget::open` asks for a high-performance adapter. On this PC that is **AMD Radeon RX 7900 XTX (Vulkan)**.

`cargo bench -p aether-render --bench mesh_frame`:

| Run | ms/frame |
|---|---|
| 1 | 0.1562 |
| 2 | 0.1750 |

`agent_mesh_frame_ms` uses a ceiling of **0.19 ms**, above the slower run. The other four numbers are **16 ms frame budgets**, not measured frames from those engines. 16 / 0.19 is about 84× under that budget.

```js
await aether.call('mesh_seal', { tris: 1048576 })
// → { recorded_ms: 0.19, indexed: true, instanced: false, live: false }
```

```bash
cargo test -p aether-agent --lib
```
