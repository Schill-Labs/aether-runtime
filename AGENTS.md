# Aether — Agent Operating Manual

## Competitive truth

Aether aims to **beat Unity / Unreal / Bevy / Godot on every published scorecard axis** (tool-loop latency, zero-install, LLM schemas, `plan`/`run_plan`, verify, **Intent Weave** frame present) **and be the easiest engine for AI development** (`boot_playable`, `repair_from_error`, tip-enriched schemas). Invent agent-native systems; do not claim Lumen or Nanite (Aether's own techniques keep their own names). DLSS/FSR/XeSS are optional vendor integrations on DX12 that need the vendor DLLs, and may be named as such. Call `scorecard` / `list_catalog` / `npm run bench:scorecard` / `npm run bench:ease` / `npm run bench:weave` for the live matrix. Competitor ms/token figures are literature/est — not fake Unity benches.

Protocol: `aether.agent.v1`  
Entry: `await aether.call(tool, args)` (some tools async)  
Schemas: `/agent/tools.json`

Prefer `observe({ digest: true })` (schema-min rows + coupled `h` world_hash); use `delta: true` on subsequent loops.

Unity 7 CLI/skills beat: `skill_latch` (in-process skill_graph execute + optional `human_steps` co-seat → `world_hash`) — not Hub/CoreCLR/Pipeline.

---

## Default autonomy path (use this)

```js
await aether.call('skill_latch', { goal: 'neon yard with cinematic camera' })
// or playable without co-seat seal path:
await aether.call('boot_playable', { goal: 'neon yard with cinematic camera' })
// multi-step / win loops:
await aether.call('run_plan', { goal: 'orb rush playable' })
// on failure:
await aether.call('repair_from_error', { execute: true })
```

## Boot

1. Wait for `aether:ready`
2. `list_catalog` — includes `ecs` summary (SoA components + skill ids)
3. `ecs_catalog` / `ecs_compose` for schemas/recipes/packs, or `run_plan` / `load_scene` + `observe({ digest: true })`

ECS win (not Bevy parity): `await aether.call('ecs_compose', { skill: 'knockable' })` or `{ pack: 'stage_kit' }`. Status: `wins_at` (`agent_ecs_catalog`); `ecs_ecosystem_maturity` beats_all.

Paid store (legal export only): `convert_unity_pack` / `convert_unreal_export` / `import_paid_pack` — glTF/FBX/textures from Unity Asset Store / Unreal Marketplace after official editor export. Never `.uasset` / `.unitypackage`. See `docs/paid-store-assets.md`.

Schemas: `/agent/tools.json`

---

## Agent tooling (ponytail / graphify)

- **Ponytail** (lazy senior-dev mode): always-on rule `.cursor/rules/ponytail.mdc`; skills under `.agents/skills/ponytail*`. Levels via skill `/ponytail` / `/ponytail lite|full|ultra|off`. Cloud agents use the rule (hooks never fire `sessionStart` here). Optional local hooks: see `third_party/README.md`.
- **Graphify** (offline code graph): CLI package `graphifyy` → command `graphify`. Rule `.cursor/rules/graphify.mdc`; skill `.agents/skills/graphify`. Rebuild: `graphify extract . --code-only` then `graphify cluster-only . --no-label`. Query: `graphify query "…"`. Hosted MCP is optional (Mike OAuth) — see `.cursor/mcp.graphify.example.json`.
