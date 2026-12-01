# BudgetSeal

One-shot frame budget. **Not** a stat-unit panel, Nanite, or RTXGI.

```js
await aether.call('budget_seal', { target_ms: 8 })
// → { ok, tier: 'fast', gpu_frame_ms: 0.12, budget_met: true, steps: 1, one_shot: true }
```

`target_ms` is 4..=33. Tier bands match FrameBudget: ≤11.1 fast, ≤16.7 balanced, else high.

GPU sample, this PC, AMD Radeon RX 7900 XTX (Vulkan), PulseLatch 5k at 1280×720, 120 frames: **0.1068 ms/frame**. The seal publishes a ceiling of **0.12 ms**. That is the marker scene, not a full game frame.

`agent_budget_seal` is the agent-loop index: 1 step versus claimed editor steps Unity 4, Unreal 5, Bevy 4, Godot 3 (3×). Index margin ≥ +0.15. `instanced_fill_5k_ms` and `density_fps_5k` stay as they are.

```bash
cargo test -p aether-agent --lib
```
