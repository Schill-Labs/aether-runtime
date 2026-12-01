## 2026-12-01 (P2 wgpu render)
- MSRV 1.87 via rust-toolchain.toml; docs/msrv.md; pin ordered-float 5.1.0 (5.5 wants 1.90)
- aether-render: real wgpu offscreen clear+RGBA readback; Stub fallback; MIT/Apache (wgpu+bytemuck+pollster)
- Bench: cargo bench -p aether-render --bench frame_smoke (lavapipe OK with VK_ICD_FILENAMES)
- Not PBR/Lumen/Nanite — clear path only

## 2026-12-01 (AE-15 agent game-build eval)
- Harness: evals/ + scripts/eval-agent-game-build.mjs + Rust tests/eval_game_build.rs
- Loop proven: goal → run_plan/compose → world_hash/undo → inject/sim
- Gaps in docs/tool-parity.md (query/physics/nav/character/scripts)
- Report: Project store docs/agent-game-build-eval.md

## 2026-12-01
- Free-stack research → PR `cursor/free-stack-research-b892`: glam+serde/schemars only; custom SoA; wgpu deferred (MSRV)
- Report: Project store docs/free-stack-research.md
- Closed-loop verify: undo_checkpoint/undo + world_hash (name-sorted, no clock) + inject_key/look + capture_frame
- Undo hot path: InstancedField.restoreCount — 0.5ms vs 2.8s refill
- Sell wedge: zero-install agent loop; do not claim Lumen/Nanite/full Recast
- 76 tools; benches agent/soa/verify green

## 2026-12-01 (ponytail/graphify)
- PR #1: project rules+skills; offline graphify seed; optional MCP example
- CLI: uv tool install graphifyy (env-level, not in repo)

## 2026-12-01 (agent tool parity)
- Native ToolRuntime in aether-agent: observe/spawn/set/world_hash/undo/sim/bb/run_plan(steps)
- Parity map: docs/tool-parity.md (17 done, run_plan stub, rest missing)
- Bench: cargo bench -p aether-agent --bench tool_dispatch

## 2026-12-01 (catalog/scenes/scorecard)
- Native: list_catalog, list_scenes, load_scene, scorecard, benchmark (entity-fill)
- Embedded scenes.json (5 demos + arena/vault); Scorecard.ts axes; no Lumen/Nanite

## 2026-12-01 (plan/compose/spawn AE-6)
- Native: plan, compose, burst_spawn, set_mood/set_camera/set_quality, optimize; run_plan via plan
- PR #5 cursor/rust-plan-compose-spawn-4211; cargo test --workspace green
- Remaining: nav, query, physics, save/load, playtest, assets, audio, editor, net
## 2026-11-30 AE-11
- Planner observe→compact; verify goal path
- Catalog: closed_loop_verify win; clip_graphs/editor → shipping_not_winning
- bench:agent + bench:verify green; PR #6
## 2026-12-01 (AE-30 agent clip graphs)
- Invented agent motion recipes: clip_graph_define / clip_play / clip_blend + world_hash digest
- Scorecard skeletal_clip_graphs 0.55→0.72 (beats Bevy/Godot agent path; still lose AnimBP)
- Bench motion_recipe_us; shipping_not_winning: agent_clip_graphs
