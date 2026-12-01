# Aether — Agent Operating Manual

## Competitive truth

Aether aims to **beat Unreal/Bevy on agent-native axes** (tool-loop latency, zero-install, LLM schemas, `plan`/`run_plan`). It does **not** currently beat them on photoreal rendering, ECS ecosystem, or shipping toolchain. Call `scorecard` / `list_catalog` for the live matrix.

Protocol: `aether.agent.v1`  
Entry: `await aether.call(tool, args)` (some tools async)  
Schemas: `/agent/tools.json`

---

## Default autonomy path (use this)

```js
await aether.call('run_plan', { goal: 'neon yard with cinematic camera' })
```

## Boot

1. Wait for `aether:ready`
2. `list_catalog`
3. `run_plan` or `load_scene` + `observe`

Schemas: `/agent/tools.json`
