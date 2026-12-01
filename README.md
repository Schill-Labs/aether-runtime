# Aether Runtime

**The 3D runtime built for coding agents.** Open a tab. Call tools. Ship worlds — without installing Unreal, Unity, or waiting on Live Coding.

```js
await aether.call('run_plan', { goal: 'neon yard with cinematic camera' })
await aether.call('observe', { digest: true })
```

## Why this exists

Pros keep saying the same things (2024–2026):

- **Unreal** — editor waits + weak AI validation ([UE forums](https://forums.unrealengine.com/), [“Unreal isn’t ready for AI”](https://cra.mr/unreal-engine-isnt-ready-for-ai/))
- **Unity / Godot** — agents need MCP bridges; scenes/editor clicks still block autonomy
- **Bevy** — no official editor, compile-time iteration tax

Aether’s product bet: **agent-native + zero-install + sub-ms tool loop**. See [`COMPETITIVE.md`](./COMPETITIVE.md).

## Sellable loop (demo this)

```bash
npm install
npm run dev   # http://localhost:3847
```

1. Wait for `aether:ready`
2. `await aether.call('list_catalog')` — wins_at / loses_at / `ecs` summary honesty
3. `await aether.call('ecs_compose', { skill: 'knockable' })` — agent ECS compose (wins_at; not Bevy parity)
4. `await aether.call('run_plan', { goal: '4000 neon crowd' })`
5. `await aether.call('benchmark')` + `scorecard`

Schemas: `/agent/tools.json` · Agent manual: [`AGENTS.md`](./AGENTS.md)

## Agent-speed features

| Capability | Tool |
|------------|------|
| Schema-min world digest | `observe({ digest: true })` · delta: `{ digest:true, delta:true }` |
| Offline goal → tool batch | `plan` / `run_plan` |
| Deterministic clock | `sim_pause` / `sim_step` |
| Closed-loop verify | `undo_checkpoint` / `undo` · `world_hash` · `inject_key` |
| Hot scenes | `list_scenes` / `load_scene` (+ `/scenes/*.json`) |
| Agent ECS compose ecosystem | `ecs_catalog` / `ecs_compose` / packs (`wins_at`) |
| Nav | **LaneBake** (MIT): dirty-AABB heightfield → watershed → funnel + follow contracts (`bench:nav`) |
| Net foundation | lockstep + delta replica + predict/interp |
| Editor for agents | `editor_*` select/translate/material/export + `world_hash` (not a DCC) |

## AAA rendering target

Aether targets photorealistic AAA games and AI-assisted development. Unreal is the visual quality and real-time performance benchmark. Open **Photoreal studio** in the app, type `Open the photoreal studio`, or call `load_scene` with `photoreal_studio` to inspect the textured scene. The rendering benchmarks document the hardware, matched assets, camera, timing scope and image error for each comparison. [Rendering benchmarks](docs/rendering-benchmarks.md)

## Benches

See [rendering benchmarks](docs/rendering-benchmarks.md) for real browser frame timings, GPU captures, and graphics SDK targets. See [engine competitors](docs/engine-competitors.md) for the dated release and feature comparison.

```bash
npm run bench:scorecard   # RTT / soa / cold / tokens / verify / density
npm run bench:soa
npm run bench:navmesh
npm run bench:nav            # LaneBake vs Recast/Detour literature
npm run bench:nav:native     # cargo lane_bake
npm run bench:raster
npm run bench:agent          # JS RTT p50/p99 + observe tokens
npm run bench:tool-runtime   # native ToolRuntime JSON (cargo bench-agent)
npm run bench:stability      # twin ToolRuntime world_hash lockstep soak (crash-free gate)
npm run bench:agent-loop     # agent + verify + tool-runtime + stability
npm run bench:verify
npm run bench:cold
npm run bench:density
npm run eval:game-build      # hard-gate + nav/physics enrichment
npm run ci:eval-game-build   # CI wrapper → evals/recordings/*
cargo test --workspace
cargo bench -p aether-core --bench soa_step       # Rust SoA (glam)
cargo bench-agent                            # tool_dispatch p50/p99 JSON
cargo bench-stability                        # crash-free + hash lockstep CI gate
cargo bench -p aether-render --bench frame_smoke     # clear + PBR smoke
cargo bench -p aether-render --bench pbr_instances   # 1/256/1k/4k GGX instances
cargo bench -p aether-render --bench density_fps -- --json  # 5k GPU density FPS
```

Completion: beat Unity/Unreal/Bevy/Godot on every published `scorecard` axis + unsupervised agent game build. No fake Lumen/Nanite. Competitor latency/token numbers are **literature/est**.

Rust foundation (Track B): `crates/aether-{core,agent,render,host}` — SoA + native tool dispatch + wgpu GGX MR PBR + lean 5k density FPS (stub fallback). MSRV **1.87**: [`docs/msrv.md`](./docs/msrv.md). PBR: [`docs/pbr.md`](./docs/pbr.md). Parity: [`docs/tool-parity.md`](./docs/tool-parity.md).

## License

- **Historical OSS snapshots:** dual **MIT OR Apache-2.0** — [`LICENSE-MIT`](./LICENSE-MIT), [`LICENSE-APACHE`](./LICENSE-APACHE). Those grants on published commits/tags are irrevocable.
- **Company product (new work / hosted SaaS):** commercial terms stub — [`COMMERCIAL.md`](./COMMERCIAL.md). Private distribution map — [`COMPANY.md`](./COMPANY.md). Lawyer review required before charging.
