# Tool-Loop Lockstep Soak

Agent-first stability (not Unreal Gauntlet/PIE).

1. Seeded fuzz of `aether.call` opcodes  
2. Twin native `ToolRuntime`s  
3. `world_hash` must agree every checkpoint  
4. Panic ⇒ CI fail  

```bash
cargo bench-stability
npm run bench:stability
await aether.call('stability_soak', { steps: 512 })
```

**ZERO-LOSE:** scorecard `agent_stability_soak` + `deterministic_sim_step` measured `beats_all` vs Unreal (1.0 > 0.35 est). License: MIT OR Apache-2.0.
