# Why Aether sells (research-backed)

Zero-install / native runtime for coding agents (`aether.agent.v1`, in-page or in-process tools, no MCP sidecar required).

**Market goal:** best + fastest engine worldwide. Invent agent-native systems; do not cargo-cult Unreal/Unity. Benchmark everything. AI agents are #1.

**Completion bar:** beat Unity / Unreal / Bevy / Godot on **every published scorecard axis**, plus unsupervised agent game build (eval + recorded run). Live matrix: `scorecard` / `list_catalog` / `npm run bench:scorecard`.

**Honest limits:** do not claim Lumen / Nanite / full Recast / photoreal parity. Prefer `loses_at` and `shipping_not_winning` over fake wins.

**Rust track:** custom SoA + `glam` + `serde`/`schemars` + in-process `ToolRuntime` + **wgpu GGX MR PBR mesh/GPU instancing** + offscreen readback (no IBL/SSR/Lumen/Nanite). MSRV 1.87: [`docs/msrv.md`](./docs/msrv.md). PBR: [`docs/pbr.md`](./docs/pbr.md). Tool parity: [`docs/tool-parity.md`](./docs/tool-parity.md). Browser Three.js remains the interactive delivery surface. Free-stack: Project store `docs/free-stack-research.md`.

## Published measurable axes (subset)

| Axis | Bench | Lower better? |
|------|-------|---------------|
| `agent_rtt_ms` | `bench:agent` / native `tool_dispatch` | yes |
| `soa_step_ms` | `bench:soa` / `aether-core` soa_step | yes |
| `cold_start_ms` | `bench:cold` | yes |
| `observe_tokens` | `bench:agent` (chars/4) | yes |
| `verify_loop_ms` | `bench:verify` | yes |
| `density_fps_5k` | `bench:density` (CPU proxy) / browser `benchmark` | no |

Full axis list + methodology: Project store `docs/completion-bar.md`. Competitor numbers: `literature_agent_workflow_v1` until shared harness exists.
