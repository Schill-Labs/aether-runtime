# Aether — Agent Operating Manual

## Competitive truth

Aether aims to **beat Unity / Unreal / Bevy / Godot on every published scorecard axis** (tool-loop latency, zero-install, LLM schemas, `plan`/`run_plan`, verify). Invent agent-native systems; do not claim Lumen/Nanite. Call `scorecard` / `list_catalog` / `npm run bench:scorecard` / `npm run bench:agent-loop` for the live matrix. Competitor ms/token figures are literature/est — not fake Unity benches.

Protocol: `aether.agent.v1`  
Entry: `await aether.call(tool, args)` (some tools async)  
Schemas: `/agent/tools.json`

Prefer `observe({ digest: true })` (schema-min rows + coupled `h` world_hash); use `delta: true` on subsequent loops.

---

## Default autonomy path (use this)

```js
await aether.call('run_plan', { goal: 'neon yard with cinematic camera' })
```

## Boot

1. Wait for `aether:ready`
2. `list_catalog`
3. `run_plan` or `load_scene` + `observe({ digest: true })`

Schemas: `/agent/tools.json`

---

## Agent tooling (ponytail / graphify)

- **Ponytail** (lazy senior-dev mode): always-on rule `.cursor/rules/ponytail.mdc`; skills under `.agents/skills/ponytail*`. Levels via skill `/ponytail` / `/ponytail lite|full|ultra|off`. Cloud agents use the rule (hooks never fire `sessionStart` here). Optional local hooks: see `third_party/README.md`.
- **Graphify** (offline code graph): CLI package `graphifyy` → command `graphify`. Rule `.cursor/rules/graphify.mdc`; skill `.agents/skills/graphify`. Rebuild: `graphify extract . --code-only` then `graphify cluster-only . --no-label`. Query: `graphify query "…"`. Hosted MCP is optional (Mike OAuth) — see `.cursor/mcp.graphify.example.json`.
